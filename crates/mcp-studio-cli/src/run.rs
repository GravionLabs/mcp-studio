//! `mcp-studio-cli run`: runs a flow file against the servers of a config file.
//!
//! Everything is kept in an in-memory database, so nothing is written to disk. What can be checked
//! before the first step (files, server names, inputs, secrets) ends the program with exit code 2;
//! after that the status of the run decides.

use std::{
    collections::{BTreeMap, HashMap},
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{Arc, OnceLock, Weak},
    time::Duration,
};

use async_trait::async_trait;
use mcp_studio_core::{
    client_requests::ClientRequests,
    client_requests::{ClientAnswer, ClientRequest, ClientRequestDone, ClientRequestKind},
    db::{new_id, Db},
    environments::Environments,
    events::{
        EventSink, ListChangedEvent, LogEvent, MessageRecord, ProgressEvent, ResourceUpdatedEvent,
        StatusEvent,
    },
    explorer::ToolInfo,
    flow::{referenced_servers, validate_available, Flow, StepKind, ToolCatalog},
    flow_live::{ConfiguredModels, FixedConfirmer, NoObserver, SessionTools},
    flow_run::{Decision, FlowEngine, RunInputs, RunRequest, ToolOutcome, ToolRunner},
    flow_runs::{FlowRun, RunStatus},
    flow_yaml,
    llm::{ProviderSettings, OPENAI_KEY_NAME},
    registry::{Registry, TransportKind},
    secrets::{self, EnvStore, Redactor, SecretStore},
    session::{self, SessionManager},
};
use mcp_studio_llm::ProviderKind;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::{processes::Descendants, servers};

const AFTER_HELP: &str = "\
Secrets:
  A `keyring:<name>` value in the servers file is read from the environment variable
  MCP_STUDIO_SECRET_<NAME> (upper case, other characters as `_`). The model keys may also come
  from ANTHROPIC_API_KEY and OPENAI_API_KEY. The servers do not inherit MCP_STUDIO_SECRET_*.

Exit codes:
  0  the run succeeded
  1  the run failed or was cancelled (a step failed, a tool call was denied, Ctrl-C, --timeout)
  2  usage or configuration error: unreadable file, invalid YAML or flow, unknown server,
     missing secret, wrong --input";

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
}

fn key_value(text: &str) -> Result<(String, String), String> {
    match text.split_once('=') {
        Some((key, value)) if !key.is_empty() => Ok((key.to_owned(), value.to_owned())),
        _ => Err("expected key=value".into()),
    }
}

/// Runs the command and returns the exit code.
pub fn main(args: RunArgs) -> ExitCode {
    let secrets = take_secrets();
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

fn usage_error(message: &str) -> ExitCode {
    complain(&format!("error: {message}"));
    ExitCode::from(2)
}

// A closed pipe must not turn into a panic, so write errors are ignored.
fn say(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

fn complain(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// The secret variables of this process. The prefixed ones are removed from the environment so that
/// a server only gets the secrets its definition names. Call before any thread is started.
fn take_secrets() -> Arc<dyn SecretStore> {
    let mut variables = HashMap::new();
    for (name, value) in std::env::vars_os() {
        let (Ok(name), Ok(value)) = (name.into_string(), value.into_string()) else {
            continue;
        };
        if name.starts_with(secrets::ENV_PREFIX) {
            std::env::remove_var(&name);
        }
        variables.insert(name, value);
    }
    Arc::new(EnvStore::new(move |name| variables.get(name).cloned()))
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

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("could not read {}: {e}", path.display()))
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
        &servers_file,
    )?;

    let db = Db::open_in_memory().await.map_err(|e| e.to_string())?;
    let registry = Registry::new(db.clone());
    let mut secret_values = Vec::new();
    let mut http_servers = Vec::new();
    for definition in &definitions {
        let name = definition.name.clone();
        if definition.transport == TransportKind::Http {
            http_servers.push(name.clone());
        }
        let server = registry
            .create(definition.clone())
            .await
            .map_err(|e| format!("the server {name:?} cannot be used: {e}"))?;
        // Finds missing secrets and undefined variables before anything is started.
        let prepared = session::prepare(&server, &BTreeMap::new(), secrets.as_ref())
            .map_err(|e| format!("the server {name:?} cannot be used: {e}"))?;
        secret_values.extend(prepared.redactor.secrets().iter().cloned());
    }
    secret_values.extend(model_keys(&flow, secrets.as_ref())?);

    for secret in servers::clear_secrets(&definitions) {
        complain(&format!(
            "warning: {servers_file} has a secret in clear text: {} of server {:?}",
            secret.key, secret.server
        ));
        // Very short values are words like `none`; masking them would garble the output.
        if secret.value.len() >= 4 {
            secret_values.push(secret.value);
        }
    }
    // `Authorization: Bearer <token>` also protects the token on its own.
    let tokens: Vec<String> = secret_values
        .iter()
        .filter_map(|value| {
            value
                .strip_prefix("Bearer ")
                .or_else(|| value.strip_prefix("Basic "))
                .map(str::to_owned)
        })
        .collect();
    secret_values.extend(tokens);

    let sink = Arc::new(Unattended::default());
    let sessions = SessionManager::new(
        db.clone(),
        registry.clone(),
        Environments::new(db.clone()),
        secrets,
        sink.clone(),
    );
    let _ = sink.requests.set(Arc::downgrade(sessions.requests()));

    Ok(Prepared {
        flow,
        inputs,
        sessions,
        registry,
        db,
        redactor: Redactor::new(secret_values),
        http_servers,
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

/// Declines what servers ask the user: there is nobody to ask, and a waiting request would hang the
/// run.
#[derive(Default)]
struct Unattended {
    requests: OnceLock<Weak<ClientRequests>>,
}

impl EventSink for Unattended {
    fn status(&self, _: StatusEvent) {}
    fn message(&self, _: MessageRecord) {}
    fn log(&self, _: LogEvent) {}
    fn list_changed(&self, _: ListChangedEvent) {}
    fn progress(&self, _: ProgressEvent) {}
    fn resource_updated(&self, _: ResourceUpdatedEvent) {}
    fn client_request_done(&self, _: ClientRequestDone) {}

    fn client_request(&self, request: ClientRequest) {
        let answer = match request.kind {
            ClientRequestKind::Sampling => ClientAnswer::Reject,
            ClientRequestKind::Elicitation => ClientAnswer::Decline,
        };
        if let Some(requests) = self.requests.get().and_then(Weak::upgrade) {
            complain("warning: declined a question a server asked: there is nobody to ask");
            let _ = requests.answer(&request.id, answer);
        }
    }
}

/// The session tools, noting the processes a server starts while it connects.
struct Watched {
    tools: SessionTools,
    descendants: Arc<Descendants>,
    http_servers: Vec<String>,
}

#[async_trait]
impl ToolRunner for Watched {
    async fn list_tools(&self, server: &str) -> Result<Vec<ToolInfo>, String> {
        // A connection that times out ends the server at once; what it started can only be found
        // before that.
        let listing = self.tools.list_tools(server);
        tokio::pin!(listing);
        let mut ticks = tokio::time::interval(Duration::from_millis(250));
        let listed = loop {
            tokio::select! {
                listed = &mut listing => break listed,
                _ = ticks.tick() => self.descendants.note(),
            }
        };
        self.descendants.note();
        listed.map_err(|error| {
            let refused = ["401", "Auth", "Entra"]
                .iter()
                .any(|sign| error.contains(sign));
            if refused && self.http_servers.iter().any(|name| name == server) {
                format!("{error} (the command line cannot sign in to a server with OAuth or the Azure login)")
            } else {
                error
            }
        })
    }

    async fn call_tool(
        &self,
        server: &str,
        tool: &str,
        arguments: Value,
        cancel: &CancellationToken,
    ) -> Result<ToolOutcome, String> {
        self.tools.call_tool(server, tool, arguments, cancel).await
    }
}

/// Waits for Ctrl-C (or, on Unix, `SIGTERM`). The handlers are installed when this is called.
fn interrupted() -> std::io::Result<impl std::future::Future<Output = ()>> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut interrupt = signal(SignalKind::interrupt())?;
        let mut terminate = signal(SignalKind::terminate())?;
        Ok(async move {
            tokio::select! {
                _ = interrupt.recv() => {}
                _ = terminate.recv() => {}
            }
        })
    }
    #[cfg(not(unix))]
    {
        Ok(async {
            let _ = tokio::signal::ctrl_c().await;
        })
    }
}

/// Runs `work`, then disconnects every server and ends what they started, whether `work` returned or
/// panicked. `None` after a panic.
async fn then_disconnect<T: Send + 'static>(
    work: impl std::future::Future<Output = T> + Send + 'static,
    sessions: &SessionManager,
    descendants: &Descendants,
) -> Option<T> {
    let result = tokio::spawn(work).await.ok();
    descendants.note();
    sessions.disconnect_all().await;
    descendants.kill();
    result
}

async fn run(args: RunArgs, secrets: Arc<dyn SecretStore>) -> Result<RunStatus, String> {
    let interrupted = interrupted().map_err(|e| format!("could not listen for Ctrl-C: {e}"))?;
    let prepared = prepare(&args, secrets.clone()).await?;

    let descendants = Arc::new(Descendants::default());
    // A release build aborts on a panic, so nothing after it runs.
    #[cfg(panic = "abort")]
    {
        let descendants = descendants.clone();
        let report = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            report(info);
            descendants.kill();
        }));
    }

    let cancel = CancellationToken::new();
    let timed_out = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watcher = tokio::spawn({
        let cancel = cancel.clone();
        let descendants = descendants.clone();
        let timed_out = timed_out.clone();
        let timeout = args.timeout;
        async move {
            let deadline = async {
                match timeout {
                    Some(seconds) => tokio::time::sleep(Duration::from_secs(seconds)).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = interrupted => {}
                () = deadline => timed_out.store(true, std::sync::atomic::Ordering::SeqCst),
            }
            descendants.note();
            cancel.cancel();
        }
    });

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
    let finished = then_disconnect(
        async move { engine.run(request, cancel).await },
        &prepared.sessions,
        &descendants,
    )
    .await;
    watcher.abort();

    let run = match finished {
        Some(Ok(run)) => run,
        Some(Err(error)) => {
            complain(&format!(
                "error: {}",
                prepared.redactor.redact(&error.to_string())
            ));
            return Ok(RunStatus::Failed);
        }
        None => {
            complain("error: the run stopped unexpectedly");
            return Ok(RunStatus::Failed);
        }
    };

    let denied = run.calls.iter().any(|call| call.denied);
    let status = final_status(run.status, denied);
    report(&run, status, &prepared.redactor);
    if denied {
        complain("error: a tool call was denied: run again with --allow-tools to allow tool calls");
    }
    if status == RunStatus::Cancelled && timed_out.load(std::sync::atomic::Ordering::SeqCst) {
        complain(&format!(
            "error: the run took longer than {} seconds (--timeout)",
            args.timeout.unwrap_or_default()
        ));
    }
    Ok(status)
}

/// A model that is told "no" may carry on; the run has still not done what the flow asks.
fn final_status(status: RunStatus, denied: bool) -> RunStatus {
    match status {
        RunStatus::Succeeded if denied => RunStatus::Failed,
        status => status,
    }
}

/// Prints the steps, the outputs and the final status, and the error of the run.
fn report(run: &FlowRun, status: RunStatus, redactor: &Redactor) {
    for step in &run.steps {
        let duration = step.ended_at.map_or(0, |ended| ended - step.started_at);
        say(&format!(
            "step {} {} ({duration} ms)",
            step.step_id,
            step.status.as_str()
        ));
    }
    if let Some(Value::Object(outputs)) = run.outputs.as_ref().map(|outputs| &outputs.0) {
        for (name, value) in outputs {
            // Masked before it is written as JSON, which would escape a secret into another text.
            let text = match masked(value, redactor) {
                Value::String(text) => text,
                other => other.to_string(),
            };
            say(&redactor.redact(&format!("output {name}: {text}")));
        }
    }
    say(&format!("status: {}", status.as_str()));
    if let Some(error) = &run.error {
        complain(&format!("error: {}", redactor.redact(error)));
    }
}

fn masked(value: &Value, redactor: &Redactor) -> Value {
    match value {
        Value::String(text) => Value::String(redactor.redact(text)),
        Value::Array(items) => items.iter().map(|item| masked(item, redactor)).collect(),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (redactor.redact(key), masked(value, redactor)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use mcp_studio_core::{events::NullSink, registry::ServerInput};
    use serde_json::json;

    use super::*;

    fn testserver() -> String {
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "-p", "mcp-studio-testserver"])
            .status()
            .expect("cargo build");
        assert!(status.success());
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/debug")
            .join(format!(
                "mcp-studio-testserver{}",
                std::env::consts::EXE_SUFFIX
            ))
            .to_string_lossy()
            .into_owned()
    }

    #[tokio::test]
    async fn servers_are_disconnected_when_the_work_panics() {
        let db = Db::open_in_memory().await.unwrap();
        let registry = Registry::new(db.clone());
        let server = registry
            .create(ServerInput {
                name: "test".into(),
                transport: TransportKind::Stdio,
                command: Some(testserver()),
                args: vec![],
                env: BTreeMap::new(),
                cwd: None,
                url: None,
                headers: BTreeMap::new(),
                tags: vec![],
                oauth: false,
                oauth_client_id: None,
                oauth_scopes: None,
                oauth_callback_port: None,
                azure_credentials: false,
                roots: vec![],
                protocol_version: None,
            })
            .await
            .unwrap();
        let sessions = SessionManager::new(
            db.clone(),
            registry,
            Environments::new(db),
            Arc::new(EnvStore::new(|_| None)),
            Arc::new(NullSink),
        );
        sessions.connect(&server.id, None).await.unwrap();

        let result = then_disconnect(
            async { panic!("a step panicked") },
            &sessions,
            &Descendants::default(),
        )
        .await;

        assert_eq!(result, None::<()>);
        assert!(sessions.session(&server.id).is_none());
    }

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

    #[test]
    fn secrets_are_masked_inside_structured_outputs() {
        let redactor = Redactor::new(["a\"b".to_owned()]);
        let value = json!({ "list": ["x a\"b y"], "n": 1 });
        assert_eq!(
            masked(&value, &redactor),
            json!({ "list": [format!("x {} y", secrets::MASK)], "n": 1 })
        );
    }
}
