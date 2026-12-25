//! `mcp-studio-cli compare`: compares a server with a baseline file, or with `--write` renews it.
//!
//! What can be checked before the server is started (files, server name, secrets, whether the
//! `--junit` report can be created) ends the program with exit code 2, as does everything that
//! keeps the comparison from being made. Otherwise the changes and `--fail-on` decide.

use std::{
    collections::BTreeSet, io::ErrorKind, path::PathBuf, process::ExitCode, sync::Arc,
    time::Duration,
};

use mcp_studio_core::{
    baseline::{
        calls::{CallRunner, CALL_TIMEOUT},
        Baseline, BaselineComparison, Change, ChangeSubject, Impact,
    },
    client_import::parse_config,
    flow_live::SessionTools,
    flow_run::ToolRunner,
    secrets::{Redactor, SecretStore},
    session::SessionManager,
};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::{
    common::{self, masked, read, say, usage_error, Registered, Watched},
    processes::Descendants,
    report::{self, Format, JunitFile},
    servers,
};

const AFTER_HELP: &str = "\
Calls:
  A baseline can hold tool calls. They run only with --allow-tools; without it they are skipped
  and the output says how many. A call with a {{variable}} cannot run from the command line.

Writing:
  --write saves what the server offers now to the baseline file, which may not exist yet. The
  calls of an existing file are kept: with --allow-tools they run and their new responses are
  stored, without it they stay as they are.

Secrets:
  A `keyring:<name>` value in the servers file is read from the environment variable
  MCP_STUDIO_SECRET_<NAME>.

Exit codes:
  0  no change that counts (see --fail-on), or with --write the file was written
  1  at least one change that counts
  2  the comparison could not be made: usage error, unreadable or invalid file, unknown server,
     missing secret, a server that cannot be connected, Ctrl-C, --timeout, a --junit file that
     cannot be written";

/// Compare a server with a baseline file.
#[derive(Debug, clap::Args)]
#[command(after_help = AFTER_HELP)]
pub struct CompareArgs {
    /// The baseline, a JSON file saved by the app or with --write
    #[arg(value_name = "BASELINE")]
    baseline: PathBuf,

    /// The server, in a client config in the `mcpServers` JSON format
    #[arg(long, value_name = "FILE")]
    servers: PathBuf,

    /// The name of the server in that file; needed when it defines more than one
    #[arg(long, value_name = "NAME")]
    server: Option<String>,

    /// Which changes end with exit code 1: breaking ones, also those that cannot be judged, or all
    #[arg(long, value_enum, default_value_t = FailOn::Breaking)]
    fail_on: FailOn,

    /// Run the tool calls of the baseline
    #[arg(long)]
    allow_tools: bool,

    /// How the result is printed: lines of text, or one JSON object
    #[arg(long, value_enum, default_value_t = Format::Text)]
    format: Format,

    /// Also write a JUnit XML report to this file, one test case per tool
    #[arg(long, value_name = "FILE")]
    junit: Option<PathBuf>,

    /// Write the baseline of the server instead of comparing
    #[arg(long, conflicts_with_all = ["fail_on", "format", "junit"])]
    write: bool,

    /// Give up after this many seconds
    #[arg(long, value_name = "SECONDS", value_parser = clap::value_parser!(u64).range(1..))]
    timeout: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum FailOn {
    Breaking,
    Unknown,
    Any,
}

impl FailOn {
    fn counts(self, change: &Change) -> bool {
        match self {
            Self::Breaking => change.impact == Impact::Breaking,
            Self::Unknown => change.impact != Impact::Compatible,
            Self::Any => true,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Breaking => "breaking",
            Self::Unknown => "unknown",
            Self::Any => "any",
        }
    }
}

/// Runs the command and returns the exit code.
pub fn main(args: CompareArgs) -> ExitCode {
    let secrets = common::take_secrets();
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => return usage_error(&format!("could not start: {error}")),
    };
    match runtime.block_on(run(args, secrets)) {
        Ok(false) => ExitCode::SUCCESS,
        Ok(true) => ExitCode::from(1),
        Err(message) => usage_error(&message),
    }
}

/// The baseline file; `None` when `--write` is to create it.
fn read_baseline(args: &CompareArgs) -> Result<Option<Baseline>, String> {
    let file = args.baseline.display();
    let text = match std::fs::read_to_string(&args.baseline) {
        Ok(text) => text,
        Err(error) if args.write && error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("could not read {file}: {error}")),
    };
    Baseline::parse(&text)
        .map(Some)
        .map_err(|e| format!("{file}: {e}"))
}

/// The server `--server` names, or else the only one of the file.
fn server_name(args: &CompareArgs, json: &str) -> Result<String, String> {
    if let Some(name) = &args.server {
        return Ok(name.clone());
    }
    let file = args.servers.display();
    let names: BTreeSet<String> = parse_config(json, &[])
        .map_err(|e| format!("{file}: {e}"))?
        .into_iter()
        .map(|candidate| candidate.input.name)
        .collect();
    match names.len() {
        1 => Ok(names.into_iter().next().unwrap_or_default()),
        0 => Err(format!("{file} defines no server")),
        _ => Err(format!(
            "{file} defines more than one server: name one with --server ({})",
            names.into_iter().collect::<Vec<_>>().join(", ")
        )),
    }
}

/// What the server was found to be.
enum Outcome {
    Compared {
        comparison: Box<BaselineComparison>,
        /// The changes in the responses of the calls, with the tool of each call.
        calls: Vec<(String, Vec<Change>)>,
    },
    Renewed(Box<Baseline>),
}

/// What the comparison needs of the servers file and the baseline.
struct Task {
    server: String,
    before: Option<Baseline>,
    write: bool,
    allow_tools: bool,
    /// What the program knows to be secret.
    redactor: Redactor,
}

/// Connects the server, and compares it or reads its new baseline.
async fn examine(
    task: Task,
    tools: Watched,
    sessions: Arc<SessionManager>,
) -> Result<Outcome, String> {
    // Connects, and adds the hint about sign-ins to a refusal.
    tools.list_tools(&task.server).await?;
    let id = tools
        .tools
        .registry
        .list()
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|server| server.input.name == task.server)
        .ok_or_else(|| format!("the server {:?} is not registered", task.server))?
        .id;
    let runner = CallRunner {
        sessions: &sessions,
        server_id: &id,
        environment_id: None,
        timeout: CALL_TIMEOUT,
    };
    let peer = sessions.peer(&id).map_err(|e| e.to_string())?;
    let mut now = Baseline::capture(&peer).await.map_err(|e| e.to_string())?;

    if task.write {
        if let Some(before) = task.before {
            now.calls = if task.allow_tools {
                runner
                    .record(before.calls)
                    .await
                    .map_err(|e| e.to_string())?
            } else {
                before.calls
            };
            now.ignore = before.ignore;
        }
        return Ok(Outcome::Renewed(Box::new(now)));
    }

    let before = task.before.ok_or("there is no baseline to compare with")?;
    let calls = if task.allow_tools {
        runner
            // Masked as `--write` masks what it stores.
            .compare_each(&before, |response| masked(response, &task.redactor))
            .await
            .map_err(|e| e.to_string())?
    } else {
        Vec::new()
    };
    let calls_not_run = if task.allow_tools {
        Vec::new()
    } else {
        before.calls.iter().map(|call| call.name.clone()).collect()
    };
    let mut comparison = BaselineComparison::new(before, now);
    comparison
        .comparison
        .changes
        .extend(calls.iter().flat_map(|(_, changes)| changes.clone()));
    comparison.calls_not_run = calls_not_run;
    Ok(Outcome::Compared {
        comparison: Box::new(comparison),
        calls,
    })
}

/// Whether a change that counts was found.
async fn run(args: CompareArgs, secrets: Arc<dyn SecretStore>) -> Result<bool, String> {
    let interrupted =
        common::interrupted().map_err(|e| format!("could not listen for Ctrl-C: {e}"))?;
    let before = read_baseline(&args)?;
    let servers_file = args.servers.display().to_string();
    let json = read(&args.servers)?;
    let server = server_name(&args, &json)?;
    let definitions = servers::select(
        &json,
        std::slice::from_ref(&server),
        "--server",
        &servers_file,
    )?;
    let Registered {
        sessions,
        registry,
        secret_values,
        http_servers,
        ..
    } = common::register(&definitions, &servers_file, secrets).await?;
    let redactor = common::redactor(secret_values);
    let junit = args.junit.as_deref().map(JunitFile::create).transpose()?;

    let descendants = Arc::new(Descendants::default());
    common::kill_on_panic(&descendants);
    let cancel = CancellationToken::new();
    let watcher = common::watch(interrupted, args.timeout, &cancel, &descendants);

    let tools = Watched {
        tools: SessionTools {
            sessions: sessions.clone(),
            registry,
            environment_id: None,
        },
        descendants: descendants.clone(),
        http_servers,
    };
    let task = Task {
        server: server.clone(),
        before,
        write: args.write,
        allow_tools: args.allow_tools,
        redactor: redactor.clone(),
    };
    let work = {
        let (sessions, descendants, cancel) =
            (sessions.clone(), descendants.clone(), cancel.clone());
        async move {
            let examined = examine(task, tools, sessions);
            tokio::pin!(examined);
            // A server that dies ends at once; what it started can only be found before that.
            let mut ticks = tokio::time::interval(Duration::from_millis(250));
            loop {
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => break Err("the run was cancelled".to_owned()),
                    outcome = &mut examined => break outcome,
                    _ = ticks.tick() => descendants.note(),
                }
            }
        }
    };
    let finished = common::then_disconnect(work, &sessions, &descendants).await;
    let timed_out = watcher.stop();

    let finished = finished.unwrap_or_else(|| Err("the run stopped unexpectedly".to_owned()));
    let outcome = match finished {
        Ok(outcome) => outcome,
        Err(error) => {
            let error = if timed_out && cancel.is_cancelled() {
                format!(
                    "the run took longer than {} seconds (--timeout)",
                    args.timeout.unwrap_or_default()
                )
            } else {
                redactor.redact(&error)
            };
            if let Some(junit) = junit {
                junit.write(&report::failed_suite_junit(&server, &error, &redactor))?;
            }
            return Err(error);
        }
    };

    match outcome {
        Outcome::Renewed(baseline) => {
            write_baseline(&args, *baseline, &redactor)?;
            Ok(false)
        }
        Outcome::Compared { comparison, calls } => {
            print(&args, &server, &comparison, &redactor);
            if let Some(junit) = junit {
                let cases = cases(&comparison, &calls, args.fail_on);
                junit.write(&report::comparison_junit(&server, cases, &redactor))?;
            }
            Ok(comparison
                .comparison
                .changes
                .iter()
                .any(|change| args.fail_on.counts(change)))
        }
    }
}

fn write_baseline(
    args: &CompareArgs,
    mut baseline: Baseline,
    redactor: &Redactor,
) -> Result<(), String> {
    if args.allow_tools {
        // Also masks what the program knows to be secret and the core does not.
        for call in &mut baseline.calls {
            call.response.0 = masked(&call.response.0, redactor);
        }
    }
    baseline.write(&args.baseline).map_err(|e| e.to_string())?;
    say(&format!("wrote {}", args.baseline.display()));
    let calls = baseline.calls.len();
    if calls > 0 && args.allow_tools {
        let failed = baseline.calls.iter().filter(|call| call.failed).count();
        say(&format!("calls run: {calls}, of them failing: {failed}"));
    } else if calls > 0 {
        say(&format!(
            "calls skipped: {calls}, their stored responses are kept (--allow-tools runs them)"
        ));
    }
    Ok(())
}

fn word(value: impl serde::Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// A change as one line, without the values of a response.
fn describe(change: &Change) -> String {
    let path = if change.path.is_empty() {
        String::new()
    } else {
        format!(" {}", change.path)
    };
    format!(
        "{} {} {}{path}: {}",
        word(change.impact),
        word(change.subject),
        change.name,
        change.message
    )
}

fn print(args: &CompareArgs, server: &str, result: &BaselineComparison, redactor: &Redactor) {
    let changes = &result.comparison.changes;
    let skipped = result.calls_not_run.len();
    if args.format == Format::Json {
        let object = json!({
            "version": 1,
            "server": server,
            "failOn": args.fail_on.as_str(),
            "failed": changes.iter().any(|change| args.fail_on.counts(change)),
            "changes": changes,
            "callsSkipped": skipped,
        });
        say(&masked(&object, redactor).to_string());
        return;
    }
    for change in changes {
        // A server chooses the names, which must not break the line.
        say(&redactor
            .redact(&describe(change))
            .replace(|c: char| c.is_control(), " "));
    }
    let count = |impact| changes.iter().filter(|c| c.impact == impact).count();
    say(&format!(
        "changes: {} breaking, {} unknown, {} compatible",
        count(Impact::Breaking),
        count(Impact::Unknown),
        count(Impact::Compatible)
    ));
    if skipped > 0 {
        say(&format!(
            "calls skipped: {skipped} (--allow-tools runs them)"
        ));
    }
}

/// The test cases of `--junit`: every tool, failed by its changes and those of its calls, and every
/// other definition with a change that counts, so that a failed run never shows passed tests only.
fn cases(
    result: &BaselineComparison,
    calls: &[(String, Vec<Change>)],
    fail_on: FailOn,
) -> Vec<(String, Option<String>)> {
    let changes = &result.comparison.changes;
    let tools: BTreeSet<&str> = result
        .comparison
        .tools
        .iter()
        .map(|tool| tool.name.as_str())
        .chain(calls.iter().map(|(tool, _)| tool.as_str()))
        .collect();
    let why = |found: Vec<&Change>| {
        let lines: Vec<String> = found
            .into_iter()
            .filter(|change| fail_on.counts(change))
            .map(describe)
            .collect();
        (!lines.is_empty()).then(|| lines.join("; "))
    };
    let mut cases: Vec<(String, Option<String>)> = tools
        .into_iter()
        .map(|tool| {
            let found = changes
                .iter()
                .filter(|c| c.subject == ChangeSubject::Tool && c.name == tool)
                .chain(
                    calls
                        .iter()
                        .filter(|(called, _)| called == tool)
                        .flat_map(|(_, changes)| changes),
                )
                .collect();
            (tool.to_owned(), why(found))
        })
        .collect();
    let others = changes.iter().filter(|c| {
        !matches!(c.subject, ChangeSubject::Tool | ChangeSubject::Call) && fail_on.counts(c)
    });
    for change in others {
        let name = format!("{} {}", word(change.subject), change.name);
        cases.push((name, why(vec![change])));
    }
    cases
}
