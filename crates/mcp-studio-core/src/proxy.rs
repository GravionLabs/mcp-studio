//! Proxy mode: record what a real MCP client (Claude Code, Claude Desktop, an IDE) does.
//!
//! The client is configured to start `mcp-studio-proxy --server <name>` instead of the real server.
//! That small program connects to the [`ProxyService`] inside the running app over a loopback TCP
//! connection secured with a token from `proxy.json`. The app starts the real server, records every
//! JSON-RPC message that passes in either direction, and forwards the bytes unchanged.
//!
//! With `--mock <name>` the app starts no server: the answers come from [`crate::mock`], and each
//! connection is recorded as a session of the mock.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::{stream::FuturesUnordered, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    task::JoinHandle,
};

use crate::{
    db::{new_id, now_ms, Db, DbError, DbResult},
    environments::Environments,
    events::{EventSink, LogEvent, LogSource},
    message_store::{end_session, start_client_session, MessageWriter, SessionOwner},
    mock,
    recording::{Direction, RecordedMessage, Recorder},
    registry::{Registry, ServerDefinition, TransportKind},
    secrets::{Redactor, SecretStore},
    session::{build_command, prepare, Prepared},
};

/// Longest single JSON-RPC line we accept (images can be large).
const MAX_LINE_BYTES: usize = 64 * 1024 * 1024;

/// Contents of `proxy.json`, read by the `mcp-studio-proxy` program.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Discovery {
    pub port: u16,
    pub token: String,
    pub version: String,
}

/// First line the proxy program sends; it declares the same line in its `main.rs`.
#[derive(Debug, Serialize, Deserialize)]
pub struct Hello {
    pub token: String,
    /// Server id or name; unused when `mock` is set.
    #[serde(default)]
    pub server: String,
    /// Name of a mock to answer from instead of a server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mock: Option<String>,
}

/// Answer to [`Hello`].
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Reply {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

struct Inner {
    db: Db,
    registry: Registry,
    environments: Environments,
    secrets: Arc<dyn SecretStore>,
    sink: Arc<dyn EventSink>,
    token: String,
    environment: Mutex<Option<String>>,
}

/// The app side of proxy mode.
#[derive(Clone)]
pub struct ProxyService {
    inner: Arc<Inner>,
    port: u16,
}

impl ProxyService {
    /// Starts listening on a loopback port and writes the discovery file.
    pub async fn start(
        db: Db,
        registry: Registry,
        environments: Environments,
        secrets: Arc<dyn SecretStore>,
        sink: Arc<dyn EventSink>,
        discovery_file: &Path,
    ) -> DbResult<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        let token = format!("{}{}", new_id().replace('-', ""), new_id().replace('-', ""));
        write_discovery(
            discovery_file,
            &Discovery {
                port,
                token: token.clone(),
                version: env!("CARGO_PKG_VERSION").into(),
            },
        )?;
        let service = Self {
            inner: Arc::new(Inner {
                db,
                registry,
                environments,
                secrets,
                sink,
                token,
                environment: Mutex::new(None),
            }),
            port,
        };
        let acceptor = service.clone();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let handler = acceptor.clone();
                tokio::spawn(async move {
                    let _ = handler.handle(stream).await;
                });
            }
        });
        Ok(service)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The environment whose variables new proxy sessions use.
    pub fn set_environment(&self, id: Option<String>) {
        *self.inner.environment.lock().unwrap() = id;
    }

    async fn handle(&self, stream: TcpStream) -> DbResult<()> {
        let (read_half, mut write_half) = stream.into_split();
        let mut reader = BufReader::new(read_half);
        let mut line = String::new();
        // The hello is small; refuse anything absurd before authenticating.
        let read = (&mut reader).take(64 * 1024).read_line(&mut line).await?;
        if read == 0 {
            return Ok(());
        }
        let hello: Hello = match serde_json::from_str(line.trim()) {
            Ok(hello) => hello,
            Err(_) => return reject(&mut write_half, "malformed hello").await,
        };
        if !constant_time_eq(hello.token.as_bytes(), self.inner.token.as_bytes()) {
            return reject(&mut write_half, "invalid token").await;
        }
        if let Some(name) = &hello.mock {
            let owner = match mock::find(&self.inner.db, name).await {
                Ok(Some(owner)) => owner,
                Ok(None) => {
                    let message = format!("no mock named \"{name}\" in MCP Studio");
                    return reject(&mut write_half, &message).await;
                }
                Err(error) => return reject(&mut write_half, &error.to_string()).await,
            };
            write_half.write_all(b"{\"ok\":true}\n").await?;
            let id = owner.id.clone();
            let (recorder, recording) =
                record_mock(self.inner.db.clone(), owner, self.inner.sink.clone());
            let served = serve_mock(&self.inner.db, &id, reader, &mut write_half, &recorder).await;
            drop(recorder);
            // The client is not kept waiting for the last writes.
            drop(write_half);
            let _ = recording.await;
            return Ok(served?);
        }
        let server = match self.find_server(&hello.server).await {
            Ok(server) => server,
            Err(error) => return reject(&mut write_half, &error.to_string()).await,
        };
        if server.input.transport != TransportKind::Stdio {
            return reject(
                &mut write_half,
                &format!(
                    "\"{}\" is an HTTP server; point the client at its HTTP proxy URL instead",
                    server.input.name
                ),
            )
            .await;
        }
        let prepared = match self.prepare(&server).await {
            Ok(prepared) => prepared,
            Err(error) => return reject(&mut write_half, &error.to_string()).await,
        };
        let mut child = match build_command(&prepared)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
        {
            Ok(child) => child,
            Err(error) => {
                return reject(
                    &mut write_half,
                    &format!("could not start \"{}\": {error}", prepared.command),
                )
                .await
            }
        };
        write_half.write_all(b"{\"ok\":true}\n").await?;

        let session_id = new_id();
        let owner = SessionOwner::server(&server.id, &server.input.name);
        start_client_session(&self.inner.db, &session_id, &owner).await?;
        let writer = MessageWriter::spawn(
            self.inner.db.clone(),
            session_id.clone(),
            owner,
            prepared.redactor.clone(),
            self.inner.sink.clone(),
        );
        let recorder = writer.recorder();

        let mut child_stdin = child.stdin.take().expect("piped");
        let child_stdout = child.stdout.take().expect("piped");
        let child_stderr = child.stderr.take().expect("piped");

        let log_sink = self.inner.sink.clone();
        let server_id = server.id.clone();
        let redactor = prepared.redactor.clone();
        let stderr_task = tokio::spawn(async move {
            let mut lines = BufReader::new(child_stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                log_sink.log(LogEvent {
                    server_id: server_id.clone(),
                    source: LogSource::Stderr,
                    level: "info".into(),
                    line: redactor.redact(&line),
                    ts: now_ms(),
                });
            }
        });

        // Client -> server (recorded as "out": the client is the party that sends).
        let out_recorder = recorder.clone();
        let to_server = tokio::spawn(async move {
            let _ = pump(reader, &mut child_stdin, out_recorder, Direction::Out).await;
            let _ = child_stdin.shutdown().await;
        });
        // Server -> client.
        let in_recorder = recorder.clone();
        let mut client_out = write_half;
        let to_client = tokio::spawn(async move {
            let _ = pump(
                BufReader::new(child_stdout),
                &mut client_out,
                in_recorder,
                Direction::In,
            )
            .await;
            let _ = client_out.shutdown().await;
        });

        // Either side ending ends the session.
        tokio::select! {
            _ = to_client => {}
            _ = child.wait() => {}
        }
        to_server.abort();
        let _ = child.kill().await;
        let _ = stderr_task.await;
        drop(recorder);
        writer.finish().await;
        end_session(&self.inner.db, &session_id).await?;
        Ok(())
    }

    async fn find_server(&self, key: &str) -> DbResult<ServerDefinition> {
        if let Ok(server) = self.inner.registry.get(key).await {
            return Ok(server);
        }
        self.inner
            .registry
            .list()
            .await?
            .into_iter()
            .find(|s| s.input.name.eq_ignore_ascii_case(key))
            .ok_or_else(|| DbError::NotFound(format!("no server named \"{key}\" in MCP Studio")))
    }

    async fn prepare(&self, server: &ServerDefinition) -> DbResult<Prepared> {
        let environment = self.inner.environment.lock().unwrap().clone();
        let variables: BTreeMap<String, String> = match environment {
            Some(id) => self.inner.environments.get(&id).await?.input.variables,
            None => BTreeMap::new(),
        };
        prepare(server, &variables, self.inner.secrets.as_ref())
    }
}

async fn reject<W: AsyncWrite + Unpin>(writer: &mut W, message: &str) -> DbResult<()> {
    let reply = serde_json::to_string(&Reply {
        ok: false,
        error: Some(message.to_owned()),
    })
    .unwrap_or_default();
    writer.write_all(reply.as_bytes()).await?;
    writer.write_all(b"\n").await?;
    Ok(())
}

/// Reads the next line into `line`, with its line break; `false` at the end of the input.
async fn next_line<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    line: &mut Vec<u8>,
) -> std::io::Result<bool> {
    line.clear();
    reader
        .take(MAX_LINE_BYTES as u64 + 1)
        .read_until(b'\n', line)
        .await?;
    if line.len() > MAX_LINE_BYTES {
        return Err(std::io::Error::other("message too large"));
    }
    Ok(!line.is_empty())
}

/// Records one connection to a mock as a session, until the recorder is dropped. The writes happen in
/// the returned task, so that a slow or failing one never delays or fails an answer.
fn record_mock(
    db: Db,
    owner: SessionOwner,
    sink: Arc<dyn EventSink>,
) -> (impl Recorder, JoinHandle<()>) {
    let (tx, mut messages) = mpsc::unbounded_channel();
    let recording = tokio::spawn(async move {
        let session_id = new_id();
        if let Err(error) = start_client_session(&db, &session_id, &owner).await {
            eprintln!(
                "mcp-studio: failed to record the mock \"{}\": {error}",
                owner.name
            );
            return;
        }
        let writer = MessageWriter::spawn(
            db.clone(),
            session_id.clone(),
            owner,
            // The mock knows no secret: those of the recorded server are masked in its responses.
            Redactor::default(),
            sink,
        );
        let recorder = writer.recorder();
        while let Some(message) = messages.recv().await {
            recorder.record(message);
        }
        drop(recorder);
        writer.finish().await;
        let _ = end_session(&db, &session_id).await;
    });
    let recorder = move |message: RecordedMessage| {
        // Without a session nothing is recorded.
        let _ = tx.send(message);
    };
    (recorder, recording)
}

/// Answers newline-delimited messages from a mock until the client ends its input or goes away.
/// Other messages are read and answered while an answer waits; one that still waits at the end is
/// dropped.
async fn serve_mock<R, W>(
    db: &Db,
    mock_id: &str,
    mut reader: BufReader<R>,
    writer: &mut W,
    recorder: &dyn Recorder,
) -> std::io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut waiting = FuturesUnordered::new();
    let mut line = Vec::new();
    loop {
        let more = {
            // Started once per line: a read that is started again would lose what it has read.
            let read = next_line(&mut reader, &mut line);
            tokio::pin!(read);
            loop {
                tokio::select! {
                    more = &mut read => break more?,
                    Some(answer) = waiting.next() => send_answer(writer, recorder, &answer).await?,
                }
            }
        };
        if !more {
            return Ok(());
        }
        let received = now_ms();
        let text = line.trim_ascii();
        if text.is_empty() {
            continue;
        }
        let null = serde_json::Value::Null;
        let unmarked = |message| mock::Answer {
            message: Some(message),
            wait: Duration::ZERO,
            marks: Vec::new(),
        };
        let (message, answer) = match serde_json::from_slice::<serde_json::Value>(text) {
            Ok(message) => {
                let answer = match mock::answer(db, mock_id, &message).await {
                    Ok(answer) => answer,
                    Err(error) => unmarked(mock::error_response(
                        message.get("id").unwrap_or(&null),
                        mock::INTERNAL_ERROR,
                        &error.to_string(),
                    )),
                };
                (message, answer)
            }
            Err(_) => (
                serde_json::Value::String(String::from_utf8_lossy(text).into_owned()),
                unmarked(mock::error_response(
                    &null,
                    mock::PARSE_ERROR,
                    "invalid JSON",
                )),
            ),
        };
        for request in mock::record_requests(received, &message, &answer.marks) {
            recorder.record(request);
        }
        match answer.message {
            None => {}
            Some(message) if answer.wait.is_zero() => {
                send_answer(writer, recorder, &message).await?;
            }
            Some(message) => waiting.push(async move {
                tokio::time::sleep(answer.wait).await;
                message
            }),
        }
    }
}

/// Records an answer of a mock and writes it as one line.
async fn send_answer<W: AsyncWrite + Unpin>(
    writer: &mut W,
    recorder: &dyn Recorder,
    answer: &serde_json::Value,
) -> std::io::Result<()> {
    for answer in mock::record_answers(answer) {
        recorder.record(answer);
    }
    writer.write_all(format!("{answer}\n").as_bytes()).await?;
    writer.flush().await
}

/// Copies newline-delimited messages, recording each one. Bytes are forwarded exactly as read.
async fn pump<R, W>(
    mut reader: BufReader<R>,
    writer: &mut W,
    recorder: Arc<dyn Recorder>,
    direction: Direction,
) -> std::io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut line = Vec::new();
    while next_line(&mut reader, &mut line).await? {
        writer.write_all(&line).await?;
        writer.flush().await?;
        let trimmed = line.trim_ascii();
        if trimmed.is_empty() {
            continue;
        }
        let payload = serde_json::from_slice(trimmed).unwrap_or_else(|_| {
            serde_json::Value::String(String::from_utf8_lossy(trimmed).into_owned())
        });
        recorder.record(RecordedMessage::new(direction, now_ms(), payload));
    }
    Ok(())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Writes `proxy.json` (readable only by the current user on Unix).
pub fn write_discovery(path: &Path, discovery: &Discovery) -> DbResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json =
        serde_json::to_string_pretty(discovery).map_err(|e| DbError::Invalid(e.to_string()))?;
    std::fs::write(path, json)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// What the UI needs to help the user configure a client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ProxyInfo {
    /// Loopback port the stdio proxy program connects to.
    pub control_port: u16,
    /// Absolute path of the `mcp-studio-proxy` program, if it was found.
    pub proxy_binary: Option<String>,
    pub discovery_file: String,
    /// Port of the local HTTP proxy for HTTP servers (`http://127.0.0.1:<port>/mcp/<server>`).
    pub http_port: u16,
}

/// Finds the `mcp-studio-proxy` program: `MCP_STUDIO_PROXY_BIN`, then next to the running
/// executable (where bundled sidecars are installed, and where `cargo build` puts it in development).
pub fn locate_proxy_binary() -> Option<PathBuf> {
    locate_sidecar("mcp-studio-proxy", "MCP_STUDIO_PROXY_BIN")
}

/// Finds the reference server `mcp-studio-testserver` that ships with the app, the same way.
/// `MCP_STUDIO_DEMO_SERVER_BIN` overrides the location.
pub fn locate_demo_server() -> Option<PathBuf> {
    locate_sidecar("mcp-studio-testserver", "MCP_STUDIO_DEMO_SERVER_BIN")
}

fn locate_sidecar(name: &str, override_var: &str) -> Option<PathBuf> {
    locate_sidecar_with(
        name,
        std::env::var_os(override_var).map(PathBuf::from),
        std::env::current_exe().ok(),
    )
}

fn locate_sidecar_with(
    name: &str,
    override_path: Option<PathBuf>,
    current_exe: Option<PathBuf>,
) -> Option<PathBuf> {
    if let Some(path) = override_path.filter(|p| p.is_file()) {
        return Some(path);
    }
    let dir = current_exe?.parent()?.to_path_buf();
    let name = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    // Test binaries live in `deps/`; the real program is one level up.
    [dir.join(&name), dir.join("..").join(&name)]
        .into_iter()
        .find(|p| p.is_file())
        .map(|p| p.canonicalize().unwrap_or(p))
}

impl ProxyService {
    pub fn info(&self, discovery_file: &Path, http_port: u16) -> ProxyInfo {
        ProxyInfo {
            control_port: self.port,
            proxy_binary: locate_proxy_binary().map(|p| p.to_string_lossy().into_owned()),
            discovery_file: discovery_file.to_string_lossy().into_owned(),
            http_port,
        }
    }
}

/// Default location of `proxy.json` for a given app data directory.
pub fn discovery_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("proxy.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_compare_matches_equality() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
        assert!(constant_time_eq(b"", b""));
    }

    #[test]
    fn discovery_file_roundtrips_and_is_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = discovery_path(&dir.path().join("nested"));
        let info = Discovery {
            port: 4242,
            token: "t".into(),
            version: "1".into(),
        };
        write_discovery(&path, &info).unwrap();
        let read: Discovery =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(read, info);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn locates_the_proxy_next_to_the_executable_or_via_override() {
        let dir = tempfile::tempdir().unwrap();
        let name = if cfg!(windows) {
            "mcp-studio-proxy.exe"
        } else {
            "mcp-studio-proxy"
        };
        let program = dir.path().join(name);
        std::fs::write(&program, "").unwrap();
        let app = dir.path().join("mcp-studio");
        assert_eq!(
            locate_sidecar_with("mcp-studio-proxy", None, Some(app.clone()))
                .map(|p| p.file_name().unwrap().to_owned()),
            Some(name.into())
        );
        let nested = dir.path().join("deps").join("test-binary");
        std::fs::create_dir_all(nested.parent().unwrap()).unwrap();
        assert!(
            locate_sidecar_with("mcp-studio-proxy", None, Some(nested)).is_some(),
            "found one level up"
        );
        assert!(locate_sidecar_with(
            "mcp-studio-proxy",
            Some(dir.path().join("missing")),
            Some(dir.path().join("x/y"))
        )
        .is_none());
        assert_eq!(
            locate_sidecar_with("mcp-studio-proxy", Some(program.clone()), None),
            Some(program)
        );
    }

    #[test]
    fn the_demo_server_is_found_next_to_the_app_and_not_mistaken_for_the_proxy() {
        let dir = tempfile::tempdir().unwrap();
        let name = if cfg!(windows) {
            "mcp-studio-testserver.exe"
        } else {
            "mcp-studio-testserver"
        };
        std::fs::write(dir.path().join(name), "").unwrap();
        let app = dir.path().join("mcp-studio");
        assert_eq!(
            locate_sidecar_with("mcp-studio-testserver", None, Some(app.clone()))
                .map(|p| p.file_name().unwrap().to_owned()),
            Some(name.into())
        );
        assert!(locate_sidecar_with("mcp-studio-proxy", None, Some(app)).is_none());
    }

    #[test]
    fn a_hello_is_read_with_and_without_a_mock() {
        let read = |line: &str| serde_json::from_str::<Hello>(line).unwrap();

        let server = read(r#"{"token":"t","server":"Shop"}"#);
        assert_eq!((server.server.as_str(), server.mock), ("Shop", None));

        let mock = read(r#"{"token":"t","mock":"Shop"}"#);
        assert_eq!(
            (mock.server.as_str(), mock.mock.as_deref()),
            ("", Some("Shop"))
        );
    }

    /// A mock that holds one `tools/list`.
    async fn listing_mock() -> (Db, String) {
        let db = Db::open_in_memory().await.unwrap();
        sqlx::raw_sql(
            r#"INSERT INTO sessions (id, origin, started_at) VALUES ('s', 'imported', 1);
            INSERT INTO messages (session_id, direction, payload, bytes, ts) VALUES
            ('s', 'out', '{"jsonrpc":"2.0","id":1,"method":"tools/list"}', 1, 1),
            ('s', 'in', '{"jsonrpc":"2.0","id":1,"result":{"tools":[]}}', 1, 1);"#,
        )
        .execute(db.pool())
        .await
        .unwrap();
        let id = mock::create(&db, "s", "m").await.unwrap().id;
        (db, id)
    }

    fn unrecorded(_: RecordedMessage) {}

    /// The lines a mock writes for the whole input of a client.
    async fn mock_output(db: &Db, id: &str, input: &str) -> Vec<serde_json::Value> {
        let mut output = Vec::new();
        serve_mock(
            db,
            id,
            BufReader::new(input.as_bytes()),
            &mut output,
            &unrecorded,
        )
        .await
        .unwrap();
        String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[tokio::test]
    async fn a_mock_writes_one_line_per_answer_and_ends_with_the_input() {
        let (db, id) = listing_mock().await;
        // A notification and an empty line get no answer; the last line has no line break.
        let input = concat!(
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/list"}"#,
            "\r\n\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "\n{broken\n",
            r#"[{"jsonrpc":"2.0","id":8,"method":"ping"},{"jsonrpc":"2.0","method":"x"}]"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":9,"method":"ping"}"#,
        );
        assert_eq!(
            mock_output(&db, &id, input).await,
            [
                serde_json::json!({"jsonrpc": "2.0", "id": 7, "result": {"tools": []}}),
                serde_json::json!({"jsonrpc": "2.0", "id": null,
                    "error": {"code": -32700, "message": "invalid JSON"}}),
                serde_json::json!([{"jsonrpc": "2.0", "id": 8, "result": {}}]),
                serde_json::json!({"jsonrpc": "2.0", "id": 9, "result": {}}),
            ]
        );
        assert!(mock_output(&db, &id, "").await.is_empty());
    }

    #[tokio::test]
    async fn a_mock_that_cannot_be_read_answers_with_an_error_and_goes_on() {
        let (db, id) = listing_mock().await;
        sqlx::query("UPDATE mock_responses SET result = '{'")
            .execute(db.pool())
            .await
            .unwrap();
        let input = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
        );
        let output = mock_output(&db, &id, input).await;
        assert_eq!(output[0]["id"], 1);
        assert_eq!(output[0]["error"]["code"], -32603);
        assert_eq!(output[1]["id"], 2);
    }

    #[tokio::test]
    async fn a_mock_ends_when_the_client_goes_away_or_a_line_is_too_long() {
        let (db, id) = listing_mock().await;
        let (client, app) = tokio::io::duplex(1024);
        let (read, mut write) = tokio::io::split(app);
        drop(client);
        serve_mock(&db, &id, BufReader::new(read), &mut write, &unrecorded)
            .await
            .unwrap();

        // The client no longer reads the answers, but its input goes on.
        let (client, mut write) = tokio::io::duplex(1024);
        drop(client);
        let (mut input, read) = tokio::io::duplex(1024);
        input
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n")
            .await
            .unwrap();
        let gone = serve_mock(&db, &id, BufReader::new(read), &mut write, &unrecorded).await;
        assert_eq!(gone.unwrap_err().kind(), std::io::ErrorKind::BrokenPipe);

        let endless = BufReader::with_capacity(1 << 20, tokio::io::repeat(b'x'));
        let too_long = serve_mock(&db, &id, endless, &mut tokio::io::sink(), &unrecorded).await;
        assert_eq!(too_long.unwrap_err().to_string(), "message too large");
    }

    /// [`listing_mock`] whose `tools/list` took `duration_ms`, with latency on.
    async fn slow_mock(duration_ms: i64) -> (Db, String) {
        let (db, id) = listing_mock().await;
        sqlx::query("UPDATE mock_responses SET duration_ms = ?")
            .bind(duration_ms)
            .execute(db.pool())
            .await
            .unwrap();
        let options = mock::MockOptions {
            latency: true,
            ..Default::default()
        };
        mock::set_options(&db, &id, options).await.unwrap();
        (db, id)
    }

    const LIST: &str = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n";
    const PING: &str = "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n";

    #[tokio::test]
    async fn a_mock_with_latency_answers_other_requests_while_an_answer_waits() {
        let (db, id) = slow_mock(90_000).await;
        tokio::time::pause();
        // The clock moves only with `advance`: a running blocking task keeps it from jumping ahead
        // while the test waits for the database.
        let (release, held) = std::sync::mpsc::channel::<()>();
        let hold = tokio::task::spawn_blocking(move || held.recv());

        let (client, app) = tokio::io::duplex(1024);
        let serving = tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(app);
            serve_mock(&db, &id, BufReader::new(read), &mut write, &unrecorded).await
        });
        let (read, mut write) = tokio::io::split(client);
        let mut answers = BufReader::new(read).lines();
        // The ping arrives in two parts, and the wait ends between them.
        let (start, rest) = PING.split_at(10);
        write
            .write_all(format!("{LIST}{PING}{start}").as_bytes())
            .await
            .unwrap();
        let first = answers.next_line().await.unwrap().unwrap();
        assert!(first.contains(r#""id":2"#), "{first}");

        tokio::time::advance(Duration::from_secs(59)).await;
        for _ in 0..100 {
            tokio::task::yield_now().await;
        }
        let early = futures_util::FutureExt::now_or_never(answers.next_line());
        assert!(early.is_none(), "{early:?}");

        tokio::time::advance(Duration::from_secs(2)).await;
        let second = answers.next_line().await.unwrap().unwrap();
        assert!(second.contains(r#""tools":[]"#), "{second}");
        write.write_all(rest.as_bytes()).await.unwrap();
        let third = answers.next_line().await.unwrap().unwrap();
        assert!(third.contains(r#""id":2"#), "{third}");

        write.shutdown().await.unwrap();
        serving.await.unwrap().unwrap();
        drop(release);
        let _ = hold.await;
    }

    #[tokio::test]
    async fn a_waiting_answer_is_dropped_when_the_client_ends() {
        let (db, id) = slow_mock(60_000).await;
        let (tx, recorded) = std::sync::mpsc::channel();
        let recorder = move |message: RecordedMessage| tx.send(message.direction).unwrap();
        let mut output = Vec::new();
        let serving = serve_mock(
            &db,
            &id,
            BufReader::new(LIST.as_bytes()),
            &mut output,
            &recorder,
        );
        tokio::time::timeout(Duration::from_secs(30), serving)
            .await
            .expect("the end does not wait for the answer")
            .unwrap();
        assert!(output.is_empty());
        assert_eq!(
            recorded.try_iter().collect::<Vec<_>>(),
            [Direction::Out],
            "the request alone is recorded"
        );
    }

    #[test]
    fn reply_omits_the_error_when_ok() {
        assert_eq!(
            serde_json::to_string(&Reply {
                ok: true,
                error: None
            })
            .unwrap(),
            r#"{"ok":true}"#
        );
    }
}
