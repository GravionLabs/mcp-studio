//! What `run` prints about a finished run: text for people, or one JSON object for scripts.
//!
//! Both forms are built here from the stored run, and every value of the run is masked before it is
//! written.

use mcp_studio_core::{
    flow_runs::{FlowRun, RunStatus, StepStatus},
    secrets::Redactor,
};
use serde::Serialize;
use serde_json::Value;

/// The version of the JSON shape. Raise it when a field changes its meaning or goes away.
const VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Format {
    Text,
    Json,
}

/// The JSON object of `--format json`, documented in the README ("Run flows in CI").
#[derive(Debug, Serialize)]
pub struct Report {
    version: u32,
    status: RunStatus,
    error: Option<String>,
    outputs: Option<Value>,
    steps: Vec<Step>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Step {
    id: String,
    status: StepStatus,
    duration_ms: Option<i64>,
    error: Option<String>,
    output: Option<Value>,
}

impl Report {
    /// The report of a stored run. `status` is the one the program ends with, which is not the one
    /// of the run when a tool call was denied.
    pub fn new(run: &FlowRun, status: RunStatus, redactor: &Redactor) -> Self {
        Self {
            version: VERSION,
            status,
            error: run.error.as_deref().map(|error| redactor.redact(error)),
            outputs: run
                .outputs
                .as_ref()
                .map(|outputs| masked(&outputs.0, redactor)),
            steps: run
                .steps
                .iter()
                .map(|step| Step {
                    id: redactor.redact(&step.step_id),
                    status: step.status,
                    duration_ms: step.ended_at.map(|ended| ended - step.started_at),
                    error: step.error.as_deref().map(|error| redactor.redact(error)),
                    output: step
                        .output
                        .as_ref()
                        .map(|output| masked(&output.0, redactor)),
                })
                .collect(),
        }
    }

    /// A model that is told "no" may carry on, and the run has no error of its own then. A script
    /// reads why it failed all the same.
    pub fn explain_denial(&mut self) {
        self.error
            .get_or_insert_with(|| "a tool call was denied".into());
    }

    /// A run that ended without a stored result.
    pub fn without_run(error: String) -> Self {
        Self {
            version: VERSION,
            status: RunStatus::Failed,
            error: Some(error),
            outputs: None,
            steps: Vec::new(),
        }
    }

    pub fn to_json(&self) -> String {
        // Text keys and JSON values only, so it cannot fail.
        serde_json::to_string(self).expect("a report is JSON")
    }

    /// The steps, the outputs and the final status. The error is not among them: it goes to stderr.
    pub fn to_text(&self, redactor: &Redactor) -> Vec<String> {
        let mut lines: Vec<String> = self
            .steps
            .iter()
            .map(|step| {
                format!(
                    "step {} {} ({} ms)",
                    step.id,
                    step.status.as_str(),
                    step.duration_ms.unwrap_or(0)
                )
            })
            .collect();
        if let Some(Value::Object(outputs)) = &self.outputs {
            for (name, value) in outputs {
                let text = match value {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                lines.push(redactor.redact(&format!("output {name}: {text}")));
            }
        }
        lines.push(format!("status: {}", self.status.as_str()));
        lines
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

/// Masks every text of `value`, and every number that shows a secret. This happens before the value
/// is written as JSON, which would escape a secret into another text.
fn masked(value: &Value, redactor: &Redactor) -> Value {
    match value {
        Value::String(text) => Value::String(redactor.redact(text)),
        Value::Number(number) => {
            let text = number.to_string();
            let redacted = redactor.redact(&text);
            if redacted == text {
                value.clone()
            } else {
                Value::String(redacted)
            }
        }
        Value::Array(items) => items.iter().map(|item| masked(item, redactor)).collect(),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (redactor.redact(key), masked(value, redactor)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The secrets and how each of them looks inside a JSON text, which a server or the engine may have
/// written into a value.
pub fn redactor(secrets: Vec<String>) -> Redactor {
    let escaped: Vec<String> = secrets
        .iter()
        .filter_map(|secret| {
            let quoted = Value::String(secret.clone()).to_string();
            let inner = &quoted[1..quoted.len() - 1];
            (inner != secret).then(|| inner.to_owned())
        })
        .collect();
    Redactor::new(secrets.into_iter().chain(escaped))
}

#[cfg(test)]
mod tests {
    use mcp_studio_core::secrets::MASK;
    use serde_json::json;

    use super::*;

    #[test]
    fn secrets_are_masked_inside_structured_outputs() {
        let redactor = redactor(vec!["a\"b".to_owned(), "4711".to_owned()]);
        let value = json!({ "list": ["x a\"b y"], "n": 1, "pin": 4711, "a\"b": true });
        assert_eq!(
            masked(&value, &redactor),
            json!({ "list": [format!("x {MASK} y")], "n": 1, "pin": MASK, MASK: true })
        );
    }

    #[test]
    fn a_secret_written_as_json_inside_a_text_is_masked() {
        let redactor = redactor(vec!["a\"b\\c".to_owned()]);
        let text = json!({ "token": "a\"b\\c" }).to_string();
        assert_eq!(redactor.redact(&text), format!("{{\"token\":\"{MASK}\"}}"));
    }

    #[test]
    fn a_denial_explains_a_run_that_has_no_error_of_its_own() {
        let mut report = Report::without_run("it broke".into());
        report.explain_denial();
        assert_eq!(report.error(), Some("it broke"));

        report.error = None;
        report.explain_denial();
        assert_eq!(report.error(), Some("a tool call was denied"));
    }

    #[test]
    fn a_run_without_a_result_is_a_failed_report_without_steps() {
        let report: Value =
            serde_json::from_str(&Report::without_run("it broke".into()).to_json()).unwrap();
        assert_eq!(
            report,
            json!({
                "version": 1, "status": "failed", "error": "it broke",
                "outputs": null, "steps": []
            })
        );
    }
}
