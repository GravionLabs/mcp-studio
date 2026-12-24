//! What `run` and `test` print: text for people, or one JSON object for scripts.
//!
//! Every value is masked before it is written, and before it is escaped or written as JSON, which
//! would turn a secret into another text.

use mcp_studio_core::{
    compare::{CaseResult, VariantResult},
    flow_runs::{FlowRun, RunStatus, StepStatus},
    secrets::Redactor,
};
use serde::Serialize;
use serde_json::{json, Value};

use crate::common::masked;

/// The version of the JSON shape of `run`. Raise it when a field changes its meaning or goes away.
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

/// A finished run of a suite.
pub struct Tested<'a> {
    pub suite: &'a str,
    pub server: &'a str,
    pub model: &'a str,
    pub result: &'a VariantResult,
}

/// The lines to print: one per case and the totals as text, or one JSON object.
pub fn lines(tested: &Tested<'_>, format: Format, redactor: &Redactor) -> Vec<String> {
    match format {
        Format::Text => text(tested.result, redactor),
        Format::Json => vec![masked(&object(tested), redactor).to_string()],
    }
}

fn text(result: &VariantResult, redactor: &Redactor) -> Vec<String> {
    let mut lines: Vec<String> = result
        .results
        .iter()
        .enumerate()
        .map(|(index, case)| case_line(index + 1, case, redactor))
        .collect();
    lines.push(format!("{}/{} passed", result.passed, result.total));
    lines.push(format!(
        "tokens: {} input, {} output",
        result.input_tokens, result.output_tokens
    ));
    lines
}

fn case_line(number: usize, case: &CaseResult, redactor: &Redactor) -> String {
    let verdict = if case.passed { "pass" } else { "fail" };
    // `{:?}` keeps a text with line breaks on one line.
    let did = match (&case.error, &case.called_tool) {
        (Some(error), _) => format!("error: {}", redactor.redact(error)),
        (None, Some(tool)) => format!("the model called the tool {}", redactor.redact(tool)),
        (None, None) if case.answer.is_empty() => {
            "the model called no tool and said nothing".into()
        }
        (None, None) => format!(
            "the model called no tool and answered {:?}",
            redactor.redact(&case.answer)
        ),
    };
    let line = format!(
        "{verdict} {number} {:?}: expected that {}; {did}",
        redactor.redact(&case.input),
        redactor.redact(&case.expectation.describe()),
    );
    line.replace(|c: char| c.is_control(), " ")
}

fn object(tested: &Tested<'_>) -> Value {
    let result = tested.result;
    let cases: Vec<Value> = result
        .results
        .iter()
        .enumerate()
        .map(|(index, case)| {
            json!({
                "number": index + 1,
                "input": case.input,
                "expectation": case.expectation,
                "passed": case.passed,
                "calledTool": case.called_tool,
                "answer": case.answer,
                "inputTokens": case.input_tokens,
                "outputTokens": case.output_tokens,
                "error": case.error,
            })
        })
        .collect();
    json!({
        "version": 1,
        "suite": tested.suite,
        "server": tested.server,
        "model": tested.model,
        "passed": result.passed,
        "total": result.total,
        "inputTokens": result.input_tokens,
        "outputTokens": result.output_tokens,
        "cases": cases,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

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
