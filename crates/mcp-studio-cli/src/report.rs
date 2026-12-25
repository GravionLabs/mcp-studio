//! What `run` and `test` print: text for people, or one JSON object for scripts. With `--junit`
//! they and `compare` also write a JUnit XML report, which CI systems show as tests.
//!
//! Every value is masked before it is written, and before it is escaped or written as JSON, which
//! would turn a secret into another text.

use std::{
    fs::File,
    io::Write,
    path::{Path, PathBuf},
};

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

    /// The JUnit report of a flow run: one test case per step.
    pub fn to_junit(&self, flow: &str, redactor: &Redactor) -> String {
        let mut cases: Vec<JunitCase> = self
            .steps
            .iter()
            .map(|step| {
                let why = || {
                    let status = step.status.as_str();
                    step.error
                        .clone()
                        .unwrap_or_else(|| format!("the step is {status}"))
                };
                JunitCase {
                    name: step.id.clone(),
                    duration_ms: step.duration_ms,
                    outcome: match step.status {
                        StepStatus::Succeeded => Outcome::Passed,
                        StepStatus::Skipped => Outcome::Skipped,
                        StepStatus::Failed => Outcome::Failure(why()),
                        StepStatus::Running | StepStatus::Cancelled => Outcome::Error(why()),
                    },
                }
            })
            .collect();
        // A run can fail although no step did, and a CI system would show only passed tests.
        let explained = cases
            .iter()
            .any(|case| matches!(case.outcome, Outcome::Failure(_) | Outcome::Error(_)));
        if self.status != RunStatus::Succeeded && !explained {
            let why = self
                .error
                .clone()
                .unwrap_or_else(|| format!("the run is {}", self.status.as_str()));
            cases.push(JunitCase::run_error(why));
        }
        junit(flow, &cases, redactor)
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
    let line = format!(
        "{verdict} {number} {:?}: {}",
        redactor.redact(&case.input),
        verdict_of(case, redactor),
    );
    line.replace(|c: char| c.is_control(), " ")
}

/// What was expected of a case and what the model did.
fn verdict_of(case: &CaseResult, redactor: &Redactor) -> String {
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
    format!(
        "expected that {}; {did}",
        redactor.redact(&case.expectation.describe())
    )
}

/// The JUnit report of a suite run: one test case per case of the suite.
pub fn suite_junit(suite: &str, result: &VariantResult, redactor: &Redactor) -> String {
    let cases: Vec<JunitCase> = result
        .results
        .iter()
        .map(|case| JunitCase {
            name: case.input.clone(),
            duration_ms: None,
            outcome: if case.passed {
                Outcome::Passed
            } else if case.error.is_some() {
                Outcome::Error(verdict_of(case, redactor))
            } else {
                Outcome::Failure(verdict_of(case, redactor))
            },
        })
        .collect();
    junit(suite, &cases, redactor)
}

/// The JUnit report of a suite that ended before its cases had a result.
pub fn failed_suite_junit(suite: &str, error: &str, redactor: &Redactor) -> String {
    junit(suite, &[JunitCase::run_error(error.to_owned())], redactor)
}

/// The JUnit report of a comparison: a test case per name, failed where there is a reason.
pub fn comparison_junit(
    server: &str,
    cases: Vec<(String, Option<String>)>,
    redactor: &Redactor,
) -> String {
    let cases: Vec<JunitCase> = cases
        .into_iter()
        .map(|(name, why)| JunitCase {
            name,
            duration_ms: None,
            outcome: why.map_or(Outcome::Passed, Outcome::Failure),
        })
        .collect();
    junit(server, &cases, redactor)
}

/// The most characters of the name of a test case.
const NAME_LENGTH: usize = 80;

struct JunitCase {
    name: String,
    duration_ms: Option<i64>,
    outcome: Outcome,
}

impl JunitCase {
    /// An error of the whole run, which no step or case shows.
    fn run_error(why: String) -> Self {
        Self {
            name: "run".into(),
            duration_ms: None,
            outcome: Outcome::Error(why),
        }
    }
}

enum Outcome {
    Passed,
    Skipped,
    Failure(String),
    Error(String),
}

fn junit(suite: &str, cases: &[JunitCase], redactor: &Redactor) -> String {
    let count = |wanted: fn(&Outcome) -> bool| cases.iter().filter(|c| wanted(&c.outcome)).count();
    let suite = xml_text(&masked_line(suite, redactor));
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <testsuite name=\"{suite}\" tests=\"{}\" failures=\"{}\" errors=\"{}\" skipped=\"{}\">\n",
        cases.len(),
        count(|o| matches!(o, Outcome::Failure(_))),
        count(|o| matches!(o, Outcome::Error(_))),
        count(|o| matches!(o, Outcome::Skipped)),
    );
    for case in cases {
        // Masked before it is cut, which would leave the start of a secret.
        let name = xml_text(&shortened(&masked_line(&case.name, redactor)));
        let time = case.duration_ms.map_or_else(String::new, |ms| {
            format!(" time=\"{}.{:03}\"", ms / 1000, ms % 1000)
        });
        xml.push_str(&format!(
            "  <testcase classname=\"{suite}\" name=\"{name}\"{time}"
        ));
        let problem = |tag: &str, why: &str| {
            let why = xml_text(&masked_line(why, redactor));
            format!(">\n    <{tag} message=\"{why}\">{why}</{tag}>\n  </testcase>\n")
        };
        xml.push_str(&match &case.outcome {
            Outcome::Passed => "/>\n".to_owned(),
            Outcome::Skipped => ">\n    <skipped/>\n  </testcase>\n".to_owned(),
            Outcome::Failure(why) => problem("failure", why),
            Outcome::Error(why) => problem("error", why),
        });
    }
    xml.push_str("</testsuite>\n");
    xml
}

/// `text` masked, on one line and without characters XML 1.0 cannot hold. It is masked again after
/// those are gone, which may have joined the parts of a secret.
fn masked_line(text: &str, redactor: &Redactor) -> String {
    let line: String = redactor
        .redact(text)
        .chars()
        .filter_map(|c| match c {
            '\t' | '\n' | '\r' => Some(' '),
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => None,
            c => Some(c),
        })
        .collect();
    redactor.redact(&line)
}

fn shortened(name: &str) -> String {
    match name.char_indices().nth(NAME_LENGTH) {
        Some((end, _)) => format!("{}…", &name[..end]),
        None => name.to_owned(),
    }
}

fn xml_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The file of `--junit`. It is created before the run, so that a path that cannot be written ends
/// the program before anything runs.
pub struct JunitFile {
    path: PathBuf,
    file: File,
}

impl JunitFile {
    pub fn create(path: &Path) -> Result<Self, String> {
        let file = File::create(path).map_err(|e| unwritable(path, &e))?;
        Ok(Self {
            path: path.to_owned(),
            file,
        })
    }

    pub fn write(mut self, xml: &str) -> Result<(), String> {
        self.file
            .write_all(xml.as_bytes())
            .map_err(|e| unwritable(&self.path, &e))
    }
}

fn unwritable(path: &Path, error: &std::io::Error) -> String {
    format!(
        "could not write the JUnit report {}: {error}",
        path.display()
    )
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

    fn finished(status: RunStatus, steps: Vec<(&str, StepStatus, Option<i64>)>) -> Report {
        Report {
            version: VERSION,
            status,
            error: None,
            outputs: None,
            steps: steps
                .into_iter()
                .map(|(id, status, duration_ms)| Step {
                    id: id.into(),
                    status,
                    duration_ms,
                    error: None,
                    output: None,
                })
                .collect(),
        }
    }

    /// The name of every test case with the tag inside it.
    fn cases_of(xml: &str) -> Vec<(String, Option<String>)> {
        let document = roxmltree::Document::parse(xml).expect("XML");
        document
            .descendants()
            .filter(|node| node.has_tag_name("testcase"))
            .map(|case| {
                let inside = case.children().find(roxmltree::Node::is_element);
                (
                    case.attribute("name").expect("a name").to_owned(),
                    inside.map(|node| node.tag_name().name().to_owned()),
                )
            })
            .collect()
    }

    fn case(name: &str, tag: Option<&str>) -> (String, Option<String>) {
        (name.into(), tag.map(str::to_owned))
    }

    #[test]
    fn a_step_has_its_outcome_and_duration_in_junit() {
        let report = finished(
            RunStatus::Cancelled,
            vec![
                ("a", StepStatus::Succeeded, Some(1_005)),
                ("b", StepStatus::Skipped, None),
                ("c", StepStatus::Cancelled, Some(7)),
            ],
        );
        let xml = report.to_junit("flow", &Redactor::new(Vec::new()));
        assert_eq!(
            cases_of(&xml),
            [
                case("a", None),
                case("b", Some("skipped")),
                case("c", Some("error"))
            ]
        );
        assert!(xml.contains("name=\"a\" time=\"1.005\""), "{xml}");
        assert!(xml.contains("name=\"c\" time=\"0.007\""), "{xml}");
        assert!(xml.contains("errors=\"1\" skipped=\"1\""), "{xml}");
    }

    #[test]
    fn a_run_that_failed_without_a_failed_step_has_an_errored_case() {
        let redactor = Redactor::new(Vec::new());
        let mut report = finished(
            RunStatus::Failed,
            vec![("ask", StepStatus::Succeeded, Some(1))],
        );
        report.explain_denial();
        let xml = report.to_junit("flow", &redactor);
        assert_eq!(
            cases_of(&xml),
            [case("ask", None), case("run", Some("error"))]
        );
        assert!(xml.contains("a tool call was denied"), "{xml}");

        let without = Report::without_run("it broke".into()).to_junit("flow", &redactor);
        assert_eq!(cases_of(&without), [case("run", Some("error"))]);
        assert!(without.contains("it broke"), "{without}");
    }

    #[test]
    fn junit_text_is_masked_also_after_cutting_and_cleaning() {
        let redactor = Redactor::new(vec!["hunter22".to_owned()]);
        // One secret crosses the end of the name, the other is split by a control character.
        for input in [
            format!("{}hunter22", "x".repeat(NAME_LENGTH - 4)),
            "hunt\u{1}er22".to_owned(),
        ] {
            let xml = failed_suite_junit(&input, &input, &redactor);
            assert!(!xml.contains("hunt"), "{xml}");
            let name = shortened(&masked_line(&input, &redactor));
            assert!(!name.contains("hunt"), "{name}");
        }
    }

    #[test]
    fn a_long_name_is_cut_at_a_character() {
        let long = "ä".repeat(NAME_LENGTH + 1);
        assert_eq!(shortened(&long), format!("{}…", "ä".repeat(NAME_LENGTH)));
        assert_eq!(shortened(&long[2..]), &long[2..]);
    }

    #[test]
    fn a_report_that_cannot_be_written_names_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.xml");
        std::fs::write(&path, "").unwrap();
        let file = JunitFile {
            path: path.clone(),
            // A handle that refuses to write, as a full disk does.
            file: File::open(&path).unwrap(),
        };
        let error = file.write("<testsuite/>").unwrap_err();
        assert!(error.contains("report.xml"), "{error}");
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
