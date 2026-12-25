//! Checks the result of a tool call against the `outputSchema` the tool declares.
//!
//! Nothing is fetched: a `$ref` to anything outside the schema itself is reported as not resolvable,
//! and a schema that cannot be used is a finding, never a failed call.

use std::error::Error;

use jsonschema::{Retrieve, Uri};
use rmcp::model::CallToolResult;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;

/// How many violations are listed; a large result can break a schema once per element.
const MAX_VIOLATIONS: usize = 100;
/// Characters of a message that are kept; messages quote the value that is wrong.
const MAX_MESSAGE_CHARS: usize = 300;

/// The outcome of checking a tool result against the `outputSchema` of the tool.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum OutputCheck {
    /// The tool declares no schema, reported an error, or the call was cancelled.
    #[default]
    NotChecked,
    Valid,
    Violations {
        violations: Vec<OutputViolation>,
    },
}

/// One way the result breaks the schema, or why the schema cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OutputViolation {
    /// JSON pointer into `structuredContent`; empty for the whole value.
    pub pointer: String,
    pub message: String,
}

/// Refuses every schema that is not part of the document, over the network or from a file.
struct NoRetrieval;

impl Retrieve for NoRetrieval {
    fn retrieve(&self, _uri: &Uri<String>) -> Result<Value, Box<dyn Error + Send + Sync>> {
        Err("not resolvable, because MCP Studio does not fetch schemas".into())
    }
}

/// Checks `structuredContent` of `result` against `schema`, the `outputSchema` of the tool.
pub fn check(schema: Option<&Value>, result: &CallToolResult) -> OutputCheck {
    let Some(schema) = schema else {
        return OutputCheck::NotChecked;
    };
    if result.is_error == Some(true) {
        return OutputCheck::NotChecked;
    }
    CompiledSchema::new(schema).check(result)
}

/// Checks the `structuredContent` of a call that did not report an error against `schema`.
pub fn check_content(schema: &Value, content: Option<&Value>) -> OutputCheck {
    CompiledSchema::new(schema).check_content(content)
}

/// An `outputSchema` that was compiled once, to check any number of results against it.
pub struct CompiledSchema(Result<jsonschema::Validator, String>);

impl CompiledSchema {
    /// A schema that cannot be used is not an error here; every check reports it as a finding.
    pub fn new(schema: &Value) -> Self {
        Self(
            jsonschema::options()
                .with_retriever(NoRetrieval)
                .build(schema)
                .map_err(|error| format!("the output schema of the tool cannot be used: {error}")),
        )
    }

    /// Checks `structuredContent` of `result`; a result that reports an error is not checked.
    pub fn check(&self, result: &CallToolResult) -> OutputCheck {
        if result.is_error == Some(true) {
            return OutputCheck::NotChecked;
        }
        self.check_content(result.structured_content.as_ref())
    }

    fn check_content(&self, content: Option<&Value>) -> OutputCheck {
        match &self.0 {
            Ok(validator) => violations_of(validator, content),
            Err(message) => one_violation(message.clone()),
        }
    }
}

fn violations_of(validator: &jsonschema::Validator, content: Option<&Value>) -> OutputCheck {
    let Some(content) = content else {
        return one_violation(
            "the tool declares an output schema, but the result has no structuredContent".into(),
        );
    };
    let mut errors = validator.iter_errors(content);
    let mut violations: Vec<_> = errors
        .by_ref()
        .take(MAX_VIOLATIONS)
        .map(|error| violation(error.instance_path().to_string(), error.to_string()))
        .collect();
    if errors.next().is_some() {
        violations.push(violation(
            String::new(),
            format!("more than {MAX_VIOLATIONS} violations; the others are not listed"),
        ));
    }
    if violations.is_empty() {
        OutputCheck::Valid
    } else {
        OutputCheck::Violations { violations }
    }
}

fn one_violation(message: String) -> OutputCheck {
    OutputCheck::Violations {
        violations: vec![violation(String::new(), message)],
    }
}

fn violation(pointer: String, mut message: String) -> OutputViolation {
    if let Some((end, _)) = message.char_indices().nth(MAX_MESSAGE_CHARS) {
        message.truncate(end);
        message.push('…');
    }
    OutputViolation { pointer, message }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn schema() -> Value {
        json!({
            "type": "object",
            "properties": { "sum": { "type": "integer" }, "unit": { "type": "string" } },
            "required": ["sum"],
            "additionalProperties": false
        })
    }

    fn structured(value: Value) -> CallToolResult {
        CallToolResult::structured(value)
    }

    fn violations(check: OutputCheck) -> Vec<OutputViolation> {
        match check {
            OutputCheck::Violations { violations } => violations,
            other => panic!("expected violations, got {other:?}"),
        }
    }

    fn only_violation(schema: &Value, value: Value) -> OutputViolation {
        let mut found = violations(check(Some(schema), &structured(value)));
        assert_eq!(found.len(), 1, "{found:?}");
        found.remove(0)
    }

    #[test]
    fn a_matching_result_is_valid() {
        let result = structured(json!({ "sum": 5, "unit": "m" }));
        assert_eq!(check(Some(&schema()), &result), OutputCheck::Valid);
    }

    #[test]
    fn a_wrong_type_is_reported_with_its_pointer() {
        let found = only_violation(&schema(), json!({ "sum": "five" }));
        assert_eq!(found.pointer, "/sum");
        assert!(found.message.contains("integer"), "{}", found.message);
    }

    #[test]
    fn a_missing_required_field_is_reported() {
        let found = only_violation(&schema(), json!({}));
        assert_eq!(found.pointer, "");
        assert!(found.message.contains("\"sum\""), "{}", found.message);
    }

    #[test]
    fn a_forbidden_additional_property_is_reported() {
        let found = only_violation(&schema(), json!({ "sum": 1, "extra": true }));
        assert!(found.message.contains("extra"), "{}", found.message);
    }

    #[test]
    fn missing_structured_content_is_a_violation() {
        let result = CallToolResult::success(vec![]);
        let found = violations(check(Some(&schema()), &result));
        assert_eq!(found.len(), 1);
        assert!(found[0].message.contains("no structuredContent"));
    }

    #[test]
    fn errors_and_tools_without_a_schema_are_not_checked() {
        let mut failed = structured(json!({ "sum": "five" }));
        failed.is_error = Some(true);
        assert_eq!(check(Some(&schema()), &failed), OutputCheck::NotChecked);
        let result = structured(json!({ "sum": "five" }));
        assert_eq!(check(None, &result), OutputCheck::NotChecked);
    }

    #[test]
    fn an_invalid_schema_is_one_finding() {
        for broken in [
            json!({ "type": "nope" }),
            json!({ "$ref": "#/$defs/missing" }),
            json!({ "$schema": "https://example.com/unknown", "type": "object" }),
        ] {
            let found = only_violation(&broken, json!({}));
            assert!(
                found
                    .message
                    .contains("output schema of the tool cannot be used"),
                "{}",
                found.message
            );
        }
    }

    #[test]
    fn remote_and_file_references_are_not_resolved() {
        // A listener that would see a fetch.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let remote = format!("http://{}/schema.json", listener.local_addr().unwrap());
        for reference in [remote.as_str(), "file:///etc/hosts", "other.json"] {
            let schema = json!({ "properties": { "a": { "$ref": reference } } });
            let found = only_violation(&schema, json!({ "a": 1 }));
            assert!(found.message.contains(reference), "{}", found.message);
            assert!(
                found.message.contains("not resolvable") || reference == "other.json",
                "{}",
                found.message
            );
        }
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn a_self_referencing_schema_ends() {
        let schema = json!({ "allOf": [{ "$ref": "#" }] });
        assert_eq!(
            check(Some(&schema), &structured(json!({}))),
            OutputCheck::Valid
        );
    }

    #[test]
    fn long_lists_and_long_messages_are_cut() {
        let schema = json!({ "type": "array", "items": { "type": "integer" } });
        let many = vec!["x"; MAX_VIOLATIONS + 5];
        let found = violations(check(Some(&schema), &structured(json!(many))));
        assert_eq!(found.len(), MAX_VIOLATIONS + 1);
        assert!(found[MAX_VIOLATIONS].message.contains("not listed"));

        let found = only_violation(&json!({ "type": "integer" }), json!("ü".repeat(1000)));
        assert_eq!(found.message.chars().count(), MAX_MESSAGE_CHARS + 1);
    }
}
