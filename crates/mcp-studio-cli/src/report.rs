//! How the results of a test suite are printed. Every secret is masked before a text is escaped or
//! written as JSON, which would turn it into another text.

use mcp_studio_core::{
    compare::{CaseResult, VariantResult},
    secrets::Redactor,
};
use serde_json::{json, Value};

use crate::common::masked;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Format {
    Text,
    Json,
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
