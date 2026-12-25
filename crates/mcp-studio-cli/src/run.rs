//! `mcp-studio-cli run`: runs a flow file against the servers of a config file.
//!
//! Everything is kept in an in-memory database, so nothing but the `--junit` report is written to
//! disk. What can be checked before the first step (files, server names, inputs, secrets, whether
//! the report can be created) ends the program with exit code 2; after that the status of the run
//! decides, unless the report cannot be written (exit code 2). With `--format json` stdout holds the report of the run
//! and nothing else (see [`crate::report`]).

use std::{collections::BTreeMap, path::PathBuf, process::ExitCode, sync::Arc};

use mcp_studio_core::{
    db::{new_id, Db},
    flow::{referenced_servers, validate_available, Flow, StepKind, ToolCatalog},
    flow_live::{ConfiguredModels, FixedConfirmer, NoObserver, SessionTools},
    flow_run::{Decision, FlowEngine, RunInputs, RunRequest},
    flow_runs::RunStatus,
    flow_yaml,
    llm::{ProviderSettings, OPENAI_KEY_NAME},
    registry::Registry,
    secrets::{Redactor, SecretStore},
    session::SessionManager,
};
use mcp_studio_llm::ProviderKind;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::{
    common::{self, complain, read, say, usage_error, Watched},
    processes::Descendants,
    report::{Format, JunitFile, Report},
    servers,
};

const AFTER_HELP: &str = "\
Secrets:
  A `keyring:<name>` value in the servers file is read from the environment variable
  MCP_STUDIO_SECRET_<NAME> (upper case, other characters as `_`). The model keys may also come
  from ANTHROPIC_API_KEY and OPENAI_API_KEY. The servers do not inherit MCP_STUDIO_SECRET_*.

JSON output:
  With --format json a run that started prints one JSON object on stdout, described in the README
  (\"Run flows in CI\"); warnings and errors go to stderr. After exit code 2 stdout is empty.

Exit codes:
  0  the run succeeded
  1  the run failed or was cancelled (a step failed, a tool call was denied, Ctrl-C, --timeout)
  2  usage or configuration error: unreadable file, invalid YAML or flow, unknown server,
     missing secret, wrong --input, a --junit file that cannot be written";

/// Run a flow file against the servers of a config file.
#[derive(Debug, clap::Args)]
#[command(after_help = AFTER_HELP)]
pub struct RunArgs {
    /// The flow, a YAML file
    #[arg(value_name = "FLOW.YAML")]
    flow: PathBuf,

    /// The servers the flow names, a client config in the `mcpServers` JSON format
    #[arg(long, value_name = "FILE")]
    servers: PathBuf,

    /// A value for an input of the flow; repeat for more. Values of inputs that are not strings are
    /// read as JSON
    #[arg(long = "input", value_name = "KEY=VALUE", value_parser = key_value)]
    inputs: Vec<(String, String)>,

    /// Allow every tool call; without it each one is denied and the run fails
    #[arg(long)]
    allow_tools: bool,

    /// Cancel the run after this many seconds
    #[arg(long, value_name = "SECONDS", value_parser = clap::value_parser!(u64).range(1..))]
    timeout: Option<u64>,

    /// How the run is printed: lines of text, or one JSON object
    #[arg(long, value_enum, default_value_t = Format::Text)]
    format: Format,

    /// Also write a JUnit XML report to this file, one test case per step
    #[arg(long, value_name = "FILE")]
    junit: Option<PathBuf>,
}

fn key_value(text: &str) -> Result<(String, String), String> {
    match text.split_once('=') {
        Some((key, value)) if !key.is_empty() => Ok((key.to_owned(), value.to_owned())),
        _ => Err("expected key=value".into()),
    }
}

/// Runs the command and returns the exit code.
pub fn main(args: RunArgs) -> ExitCode {
    let secrets = common::take_secrets();
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => return usage_error(&format!("could not start: {error}")),
    };
    match runtime.block_on(run(args, secrets)) {
        Ok(RunStatus::Succeeded) => ExitCode::SUCCESS,
        Ok(_) => ExitCode::from(1),
        Err(message) => usage_error(&message),
    }
}

/// What can be known before anything runs.
struct Prepared {
    flow: Flow,
    inputs: RunInputs,
    sessions: Arc<SessionManager>,
    registry: Registry,
    db: Db,
    redactor: Redactor,
    http_servers: Vec<String>,
}

async fn prepare(args: &RunArgs, secrets: Arc<dyn SecretStore>) -> Result<Prepared, String> {
    let file = args.flow.display();
    let flow = flow_yaml::from_yaml(&read(&args.flow)?).map_err(|e| format!("{file}: {e}"))?;

    // With an empty catalog the tools are left to the run; the servers it lacks are the ones used.
    let validation = validate_available(&flow, &ToolCatalog::new());
    if !validation.issues.is_empty() {
        let list: Vec<String> = validation
            .issues
            .iter()
            .map(|issue| match &issue.step_id {
                Some(step) => format!("step `{step}`: {}", issue.message),
                None => issue.message.clone(),
            })
            .collect();
        return Err(format!(
            "{file}: the flow is not valid: {}",
            list.join("; ")
        ));
    }
    let inputs = inputs_for(&flow, &args.inputs)?;

    let servers_file = args.servers.display().to_string();
    let definitions = servers::select(
        &read(&args.servers)?,
        &referenced_servers(&flow),
        "the flow",
        &servers_file,
    )?;

    let mut registered = common::register(&definitions, &servers_file, secrets.clone()).await?;
    let keys = model_keys(&flow, secrets.as_ref())?;
    registered.secret_values.extend(keys);

    Ok(Prepared {
        flow,
        inputs,
        redactor: common::redactor(registered.secret_values),
        sessions: registered.sessions,
        registry: registered.registry,
        db: registered.db,
        http_servers: registered.http_servers,
    })
}

/// The `--input` values with the types the flow declares.
fn inputs_for(flow: &Flow, given: &[(String, String)]) -> Result<RunInputs, String> {
    let declared: BTreeMap<_, _> = flow
        .steps
        .iter()
        .filter_map(|step| match &step.kind {
            StepKind::Input { inputs } => Some(inputs),
            _ => None,
        })
        .flatten()
        .collect();
    let mut inputs = RunInputs::new();
    for (name, text) in given {
        let Some(declaration) = declared.get(name) else {
            return Err(format!("the flow has no input `{name}`"));
        };
        let kind = declaration.kind.as_str();
        let value = match kind {
            "string" => Some(Value::String(text.clone())),
            _ => serde_json::from_str::<Value>(text)
                .ok()
                .filter(|value| match kind {
                    "number" => value.is_number(),
                    "integer" => value.is_i64() || value.is_u64(),
                    "boolean" => value.is_boolean(),
                    "array" => value.is_array(),
                    "object" => value.is_object(),
                    _ => true,
                }),
        };
        let value = value.ok_or_else(|| format!("the input `{name}` must be of type {kind}"))?;
        if inputs.insert(name.clone(), value).is_some() {
            return Err(format!("the input `{name}` is given more than once"));
        }
    }
    if let Some(name) = declared.keys().find(|name| !inputs.contains_key(**name)) {
        return Err(format!(
            "the input `{name}` has no value: add --input {name}=<value>"
        ));
    }
    Ok(inputs)
}

/// Checks that every model of the flow has its key, and returns the keys for masking.
fn model_keys(flow: &Flow, secrets: &dyn SecretStore) -> Result<Vec<String>, String> {
    let mut keys = Vec::new();
    for step in &flow.steps {
        let StepKind::Llm { model, .. } = &step.kind else {
            continue;
        };
        let fail = |message: String| format!("step `{}`: {message}", step.id);
        mcp_studio_llm::resolve(&ProviderSettings::default(), secrets, model)
            .map_err(|e| fail(e.message))?;
        let name = match mcp_studio_llm::split_model(model).0 {
            ProviderKind::Anthropic => mcp_studio_core::tokens::ANTHROPIC_KEY_NAME,
            ProviderKind::OpenAi => OPENAI_KEY_NAME,
            ProviderKind::Ollama => continue,
        };
        // The command line always reaches OpenAI itself, which needs a key.
        let key = secrets
            .get(name)
            .map_err(|e| fail(e.to_string()))?
            .ok_or_else(|| {
                let hint = secrets.missing_hint(name).unwrap_or_default();
                fail(format!("the key for {model:?} is missing: {hint}"))
            })?;
        keys.push(key);
    }
    Ok(keys)
}

async fn run(args: RunArgs, secrets: Arc<dyn SecretStore>) -> Result<RunStatus, String> {
    let interrupted =
        common::interrupted().map_err(|e| format!("could not listen for Ctrl-C: {e}"))?;
    let prepared = prepare(&args, secrets.clone()).await?;
    let junit = args.junit.as_deref().map(JunitFile::create).transpose()?;
    let flow_name = prepared.flow.name.clone();

    let descendants = Arc::new(Descendants::default());
    common::kill_on_panic(&descendants);
    let cancel = CancellationToken::new();
    let watcher = common::watch(interrupted, args.timeout, &cancel, &descendants);

    let engine = FlowEngine::new(
        prepared.db,
        Arc::new(Watched {
            tools: SessionTools {
                sessions: prepared.sessions.clone(),
                registry: prepared.registry,
                environment_id: None,
            },
            descendants: descendants.clone(),
            http_servers: prepared.http_servers,
        }),
        Arc::new(ConfiguredModels {
            settings: ProviderSettings::default(),
            secrets,
            resolver: |settings, secrets, model| {
                mcp_studio_llm::resolve(settings, secrets, model)
                    .map(|resolved| (resolved.provider, resolved.model))
            },
        }),
        Arc::new(FixedConfirmer(if args.allow_tools {
            Decision::Allow
        } else {
            Decision::Deny
        })),
        Arc::new(NoObserver),
    );
    let request = RunRequest {
        run_id: new_id(),
        flow_id: None,
        flow: prepared.flow,
        inputs: prepared.inputs,
        replay_of: None,
    };
    let finished = common::then_disconnect(
        async move { engine.run(request, cancel).await },
        &prepared.sessions,
        &descendants,
    )
    .await;
    let timed_out = watcher.stop();

    let run = match finished {
        Some(Ok(run)) => Ok(run),
        Some(Err(error)) => Err(prepared.redactor.redact(&error.to_string())),
        None => Err("the run stopped unexpectedly".to_owned()),
    };
    let run = match run {
        Ok(run) => run,
        Err(error) => {
            let report = Report::without_run(error);
            print(&report, args.format, &prepared.redactor);
            if let Some(junit) = junit {
                junit.write(&report.to_junit(&flow_name, &prepared.redactor))?;
            }
            return Ok(RunStatus::Failed);
        }
    };

    let denied = run.calls.iter().any(|call| call.denied);
    let status = final_status(run.status, denied);
    let mut report = Report::new(&run, status, &prepared.redactor);
    // In text mode the hint below says it.
    if denied && args.format == Format::Json {
        report.explain_denial();
    }
    print(&report, args.format, &prepared.redactor);
    if denied {
        complain("error: a tool call was denied: run again with --allow-tools to allow tool calls");
    }
    if status == RunStatus::Cancelled && timed_out {
        complain(&format!(
            "error: the run took longer than {} seconds (--timeout)",
            args.timeout.unwrap_or_default()
        ));
    }
    if let Some(junit) = junit {
        if denied {
            report.explain_denial();
        }
        junit.write(&report.to_junit(&flow_name, &prepared.redactor))?;
    }
    Ok(status)
}

/// Writes the report to stdout. In text mode the error of the run goes to stderr; the JSON holds it.
fn print(report: &Report, format: Format, redactor: &Redactor) {
    match format {
        Format::Json => say(&report.to_json()),
        Format::Text => {
            for line in report.to_text(redactor) {
                say(&line);
            }
            if let Some(error) = report.error() {
                complain(&format!("error: {error}"));
            }
        }
    }
}

/// A model that is told "no" may carry on; the run has still not done what the flow asks.
fn final_status(status: RunStatus, denied: bool) -> RunStatus {
    match status {
        RunStatus::Succeeded if denied => RunStatus::Failed,
        status => status,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_denied_call_fails_a_run_that_carried_on() {
        assert_eq!(final_status(RunStatus::Succeeded, true), RunStatus::Failed);
        assert_eq!(
            final_status(RunStatus::Succeeded, false),
            RunStatus::Succeeded
        );
        assert_eq!(
            final_status(RunStatus::Cancelled, true),
            RunStatus::Cancelled
        );
    }
}
