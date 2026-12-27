//! The hint rules: a tool whose name says that it writes or deletes, but whose annotations do not.
//!
//! Clients use `readOnlyHint` and `destructiveHint` to decide whether to ask the user. Only the name
//! is read: a description often mentions what a tool does not do, or what another tool does.

use serde_json::Value;

use super::{finding, words, LintFinding, LintRule, Severity};
use crate::explorer::ToolInfo;

/// Verbs for writing and deleting. They match whole words of a name only, so `list_deleted_items`,
/// `updated_since` and `get_created_at` do not match.
const WRITE_VERBS: &[&str] = &[
    "create", "delete", "destroy", "drop", "edit", "erase", "insert", "purge", "remove", "send",
    "update", "write",
];

/// Checks the annotations of one tool against its name.
pub(super) fn check(tool: &ToolInfo, out: &mut Vec<LintFinding>) {
    let Some(verb) = words(&tool.name)
        .into_iter()
        .find(|w| WRITE_VERBS.contains(&w.as_str()))
    else {
        return;
    };
    let annotations = tool.annotations.as_ref().map(|a| &a.0);
    let hint = |key: &str| {
        annotations
            .and_then(|a| a.get(key))
            .and_then(Value::as_bool)
    };
    let (read_only, destructive) = (hint("readOnlyHint"), hint("destructiveHint"));
    let (rule, severity, message) = if read_only == Some(true) {
        (
            LintRule::ContradictoryHint,
            Severity::Error,
            format!(
                "the name says \"{verb}\", but readOnlyHint is true; a client may run it without asking the user"
            ),
        )
    } else if read_only.is_none() && destructive.is_none() {
        (
            LintRule::MissingHint,
            Severity::Info,
            format!(
                "the name says \"{verb}\", but neither readOnlyHint nor destructiveHint is set; set them so that a client knows whether to ask the user"
            ),
        )
    } else {
        return;
    };
    out.push(finding(Some(&tool.name), rule, severity, message));
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{lint::lint_tools, model::JsonValue};

    fn tool(name: &str, annotations: Option<Value>) -> ToolInfo {
        ToolInfo {
            name: name.into(),
            title: None,
            description: Some("Does its work on one item of the repository".into()),
            input_schema: JsonValue(json!({ "type": "object" })),
            output_schema: None,
            annotations: annotations.map(JsonValue),
            ui: None,
        }
    }

    fn found(name: &str, annotations: Option<Value>) -> Vec<(LintRule, Severity)> {
        lint_tools(&[tool(name, annotations)])
            .findings
            .iter()
            .filter(|f| matches!(f.rule, LintRule::ContradictoryHint | LintRule::MissingHint))
            .map(|f| (f.rule, f.severity))
            .collect()
    }

    #[test]
    fn a_read_only_hint_on_a_writing_tool_is_an_error() {
        for name in [
            "delete_issue",
            "remove-label",
            "dropTable",
            "write_file",
            "repo_create",
            "bulkUpdateItems",
            "send",
            "files.Delete",
        ] {
            assert_eq!(
                found(name, Some(json!({ "readOnlyHint": true }))),
                [(LintRule::ContradictoryHint, Severity::Error)],
                "{name}"
            );
        }
        // A destructive hint beside it does not take the contradiction back.
        assert_eq!(
            found(
                "delete_issue",
                Some(json!({ "readOnlyHint": true, "destructiveHint": true }))
            ),
            [(LintRule::ContradictoryHint, Severity::Error)]
        );
    }

    #[test]
    fn a_writing_tool_without_either_hint_is_reported_as_info() {
        for annotations in [
            None,
            Some(json!({})),
            Some(Value::Null),
            Some(json!({ "idempotentHint": true })),
            // Not a boolean is not a hint.
            Some(json!({ "readOnlyHint": "true", "destructiveHint": null })),
        ] {
            assert_eq!(
                found("delete_issue", annotations.clone()),
                [(LintRule::MissingHint, Severity::Info)],
                "{annotations:?}"
            );
        }
    }

    #[test]
    fn one_hint_that_does_not_contradict_the_name_is_enough() {
        for annotations in [
            json!({ "readOnlyHint": false }),
            json!({ "destructiveHint": true }),
            json!({ "destructiveHint": false }),
        ] {
            assert_eq!(found("delete_issue", Some(annotations)), []);
        }
    }

    #[test]
    fn verbs_match_whole_words_of_the_name_only() {
        for name in [
            "list_deleted_items",
            "updated_since",
            "get_created_at",
            "list-deleted-items",
            "updatedSince",
            "getCreatedAt",
            "dropdown_options",
            "get_sender",
            "list_issues",
        ] {
            assert_eq!(found(name, None), [], "{name}");
            assert_eq!(
                found(name, Some(json!({ "readOnlyHint": true }))),
                [],
                "{name}"
            );
        }
    }

    #[test]
    fn the_message_names_the_verb_and_both_rules_are_about_security() {
        let report = lint_tools(&[tool("issue_delete", None)]);
        assert!(report.findings[0].message.contains("\"delete\""));
        assert!(LintRule::MissingHint.is_security());
        assert!(LintRule::ContradictoryHint.is_security());
    }
}
