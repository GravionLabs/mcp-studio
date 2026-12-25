//! What the commands share: output, secrets, the servers of a run, and how a run is interrupted and
//! cleaned up.

use std::{
    collections::{BTreeMap, HashMap},
    future::Future,
    io::Write,
    path::Path,
    process::ExitCode,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock, Weak,
    },
    time::Duration,
};

use async_trait::async_trait;
use mcp_studio_core::{
    client_requests::{
        ClientAnswer, ClientRequest, ClientRequestDone, ClientRequestKind, ClientRequests,
    },
    db::Db,
    environments::Environments,
    events::{
        EventSink, ListChangedEvent, LogEvent, MessageRecord, ProgressEvent, ResourceUpdatedEvent,
        StatusEvent, ToolDefinitionsEvent,
    },
    explorer::ToolInfo,
    flow_live::SessionTools,
    flow_run::{ToolOutcome, ToolRunner},
    llm::OPENAI_KEY_NAME,
    registry::{Registry, ServerInput, TransportKind},
    secrets::{self, EnvStore, Redactor, SecretStore},
    session::{self, SessionManager},
    tokens::ANTHROPIC_KEY_NAME,
};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::{processes::Descendants, servers};

pub fn usage_error(message: &str) -> ExitCode {
    complain(&format!("error: {message}"));
    ExitCode::from(2)
}

// A closed pipe must not turn into a panic, so write errors are ignored.
pub fn say(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

pub fn complain(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// The secret variables of this process. The prefixed ones are removed from the environment so that
/// a server only gets the secrets its definition names. Call before any thread is started.
pub fn take_secrets() -> Arc<dyn SecretStore> {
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

pub fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("could not read {}: {e}", path.display()))
}

/// The servers of a run, registered in an in-memory database and ready to be connected.
pub struct Registered {
    pub sessions: Arc<SessionManager>,
    pub registry: Registry,
    pub db: Db,
    /// What must not be printed; see [`redactor`].
    pub secret_values: Vec<String>,
    pub http_servers: Vec<String>,
}

/// Registers `definitions`. Missing secrets and undefined variables are errors, and secrets written
/// out in `servers_file` are warned about.
pub async fn register(
    definitions: &[ServerInput],
    servers_file: &str,
    secrets: Arc<dyn SecretStore>,
) -> Result<Registered, String> {
    let db = Db::open_in_memory().await.map_err(|e| e.to_string())?;
    let registry = Registry::new(db.clone());
    let mut secret_values = Vec::new();
    let mut http_servers = Vec::new();
    for definition in definitions {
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

    // Servers inherit the model keys under their plain names, also when no model is asked.
    for name in [ANTHROPIC_KEY_NAME, OPENAI_KEY_NAME] {
        if let Ok(Some(key)) = secrets.get(name) {
            if key.len() >= 4 {
                secret_values.push(key);
            }
        }
    }

    for secret in servers::clear_secrets(definitions) {
        complain(&format!(
            "warning: {servers_file} has a secret in clear text: {} of server {:?}",
            secret.key, secret.server
        ));
        // Very short values are words like `none`; masking them would garble the output.
        if secret.value.len() >= 4 {
            secret_values.push(secret.value);
        }
    }

    let sink = Arc::new(Unattended::default());
    let sessions = SessionManager::new(
        db.clone(),
        registry.clone(),
        Environments::new(db.clone()),
        secrets,
        sink.clone(),
    );
    let _ = sink.requests.set(Arc::downgrade(sessions.requests()));

    Ok(Registered {
        sessions,
        registry,
        db,
        secret_values,
        http_servers,
    })
}

/// Masks `values` and how each of them looks inside a JSON text, which a server or the engine may
/// have written into a value. `Authorization: Bearer <token>` also protects the token on its own.
pub fn redactor(mut values: Vec<String>) -> Redactor {
    let tokens: Vec<String> = values
        .iter()
        .filter_map(|value| {
            value
                .strip_prefix("Bearer ")
                .or_else(|| value.strip_prefix("Basic "))
                .map(str::to_owned)
        })
        .collect();
    values.extend(tokens);
    let escaped: Vec<String> = values
        .iter()
        .filter_map(|secret| {
            let quoted = Value::String(secret.clone()).to_string();
            let inner = &quoted[1..quoted.len() - 1];
            (inner != secret).then(|| inner.to_owned())
        })
        .collect();
    values.extend(escaped);
    Redactor::new(values)
}

/// Masks every text of `value`, keys included, and every number that shows a secret. This happens
/// before the value is written as JSON, which would escape a secret into another text.
pub fn masked(value: &Value, redactor: &Redactor) -> Value {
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
    fn tool_definitions(&self, _: ToolDefinitionsEvent) {}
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

/// Runs `work` and meanwhile keeps noting what the servers started. Looking for that can take
/// seconds on a busy machine, so it has a thread of its own: done in turns with `work`, it held
/// `work` up until its database gave up.
pub async fn noting<T>(descendants: &Arc<Descendants>, work: impl Future<Output = T>) -> T {
    let watching = async {
        loop {
            let descendants = descendants.clone();
            // A failed look is made up for by the next one.
            let _ = tokio::task::spawn_blocking(move || descendants.note()).await;
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    };
    tokio::select! {
        result = work => result,
        result = watching => result,
    }
}

/// The session tools, noting the processes a server starts while it connects.
pub struct Watched {
    pub tools: SessionTools,
    pub descendants: Arc<Descendants>,
    pub http_servers: Vec<String>,
}

#[async_trait]
impl ToolRunner for Watched {
    async fn list_tools(&self, server: &str) -> Result<Vec<ToolInfo>, String> {
        // A connection that times out ends the server at once; what it started can only be found
        // before that.
        let listed = noting(&self.descendants, self.tools.list_tools(server)).await;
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

/// A release build aborts on a panic, so nothing after it runs: what the servers started is ended
/// by the panic hook.
pub fn kill_on_panic(descendants: &Arc<Descendants>) {
    #[cfg(panic = "abort")]
    {
        let descendants = descendants.clone();
        let report = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            report(info);
            descendants.kill();
        }));
    }
    #[cfg(not(panic = "abort"))]
    let _ = descendants;
}

/// Cancels a run on Ctrl-C or after its timeout, until it is stopped.
pub struct Watcher {
    task: tokio::task::JoinHandle<()>,
    timed_out: Arc<AtomicBool>,
}

impl Watcher {
    /// Ends the watching; whether the timeout is what cancelled the run.
    pub fn stop(self) -> bool {
        self.task.abort();
        self.timed_out.load(Ordering::SeqCst)
    }
}

pub fn watch(
    interrupted: impl std::future::Future<Output = ()> + Send + 'static,
    timeout: Option<u64>,
    cancel: &CancellationToken,
    descendants: &Arc<Descendants>,
) -> Watcher {
    let cancel = cancel.clone();
    let descendants = descendants.clone();
    let timed_out = Arc::new(AtomicBool::new(false));
    let flag = timed_out.clone();
    let task = tokio::spawn(async move {
        let deadline = async {
            match timeout {
                Some(seconds) => tokio::time::sleep(Duration::from_secs(seconds)).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = interrupted => {}
            () = deadline => flag.store(true, Ordering::SeqCst),
        }
        descendants.note();
        cancel.cancel();
    });
    Watcher { task, timed_out }
}

/// Waits for Ctrl-C (or, on Unix, `SIGTERM`). The handlers are installed when this is called.
pub fn interrupted() -> std::io::Result<impl std::future::Future<Output = ()>> {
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
pub async fn then_disconnect<T: Send + 'static>(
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

#[cfg(test)]
mod tests {
    use mcp_studio_core::{events::NullSink, secrets::MASK};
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
}
