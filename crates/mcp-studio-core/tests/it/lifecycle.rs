//! How a connection starts: `server/discover`, and the fallback to `initialize`.

use crate::support::{command, server_binary, server_command, wait_until};
use std::{
    collections::BTreeMap,
    process::Stdio,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use axum::{http::StatusCode, response::IntoResponse, routing::post, Json, Router};
use mcp_studio_core::{
    db::Db,
    environments::Environments,
    events::{CollectingSink, ConnectionState},
    registry::{Registry, ServerInput, TransportKind},
    secrets::{MemoryStore, SecretStore},
    session::SessionManager,
};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, BufReader};

struct Harness {
    db: Db,
    registry: Registry,
    sink: Arc<CollectingSink>,
    manager: Arc<SessionManager>,
}

async fn harness() -> Harness {
    let db = Db::open_in_memory().await.unwrap();
    let registry = Registry::new(db.clone());
    let sink = Arc::new(CollectingSink::default());
    let manager = SessionManager::new(
        db.clone(),
        registry.clone(),
        Environments::new(db.clone()),
        Arc::new(MemoryStore::default()) as Arc<dyn SecretStore>,
        sink.clone(),
    );
    Harness {
        db,
        registry,
        sink,
        manager,
    }
}

fn input(transport: TransportKind) -> ServerInput {
    ServerInput {
        name: "lifecycle".into(),
        transport,
        command: None,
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
    }
}

fn stdio(command: &str, args: &[&str]) -> ServerInput {
    let mut input = input(TransportKind::Stdio);
    input.command = Some(command.into());
    input.args = args.iter().map(|a| (*a).to_owned()).collect();
    input
}

/// A stdio server in `sh`; `script` sees every message in `$line` and its id in `$id`.
fn shell(script: &str) -> ServerInput {
    let script = format!(
        "while IFS= read -r line; do id=$(printf '%s' \"$line\" | sed -n 's/.*\"id\":\\([0-9]*\\).*/\\1/p'); {script}; done"
    );
    stdio("sh", &["-c", &script])
}

/// Answers `initialize` with the version of 2025-06-18.
const HANDSHAKE: &str = r#"case "$line" in *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"old","version":"1"}}}\n' "$id";; esac"#;

fn http(url: String) -> ServerInput {
    let mut input = input(TransportKind::Http);
    input.url = Some(url);
    input
}

/// What the fake HTTP server does with a request.
#[derive(Clone, Copy)]
enum Reply {
    /// The result of the handshake.
    Initialize,
    /// The result of the discovery, without `serverInfo`.
    Discover,
    UnknownMethod,
    ServerError,
    Never,
}

/// Set when a request that was never answered is given up by the client.
struct Dropped(Arc<AtomicBool>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// A Streamable HTTP server that answers `server/discover` and `initialize` as told. `discover` gets
/// the number of earlier probes. The flag tells whether the client ended an unanswered request.
async fn fake(discover: fn(usize) -> Reply, initialize: Reply) -> (String, Arc<AtomicBool>) {
    let probes = Arc::new(AtomicUsize::new(0));
    let dropped = Arc::new(AtomicBool::new(false));
    let flag = dropped.clone();
    let answer = move |Json(message): Json<Value>| {
        let probes = probes.clone();
        let flag = flag.clone();
        async move {
            let Some(id) = message.get("id").cloned() else {
                return StatusCode::ACCEPTED.into_response();
            };
            let reply = match message["method"].as_str() {
                Some("server/discover") => discover(probes.fetch_add(1, Ordering::SeqCst)),
                _ => initialize,
            };
            let body = match reply {
                Reply::Initialize => json!({ "result": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "serverInfo": { "name": "old", "version": "1" },
                }}),
                Reply::Discover => json!({ "result": {
                    "resultType": "complete",
                    "supportedVersions": ["2026-07-28"],
                    "capabilities": {},
                    "ttlMs": 0,
                    "cacheScope": "private",
                }}),
                Reply::UnknownMethod => {
                    json!({ "error": { "code": -32601, "message": "unknown method" } })
                }
                Reply::ServerError => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                Reply::Never => {
                    let _dropped = Dropped(flag);
                    std::future::pending::<()>().await;
                    unreachable!()
                }
            };
            let mut body = body;
            body["jsonrpc"] = json!("2.0");
            body["id"] = id;
            Json(body).into_response()
        }
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let router = Router::new().route("/mcp", post(answer));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (url, dropped)
}

/// What a connected session stored, and the requests it sent, in order.
struct Recorded {
    version: String,
    server_info: String,
    capabilities: String,
    sent: Vec<String>,
}

/// Connects, disconnects (which ends the recording) and reads what was stored.
async fn connect(h: &Harness, server: ServerInput) -> Recorded {
    let server = h.registry.create(server).await.unwrap();
    let session = h.manager.connect(&server.id, None).await.expect("connect");
    h.manager.disconnect(&server.id).await.unwrap();
    let states: Vec<_> = h
        .sink
        .statuses
        .lock()
        .unwrap()
        .iter()
        .map(|s| s.state)
        .collect();
    assert_eq!(
        states,
        [
            ConnectionState::Connecting,
            ConnectionState::Connected,
            ConnectionState::Disconnected
        ]
    );
    let (version, server_info, capabilities): (String, String, String) = sqlx::query_as(
        "SELECT protocol_version, server_info, capabilities FROM sessions \
         WHERE id = ? AND ended_at IS NOT NULL",
    )
    .bind(&session.session_id)
    .fetch_one(h.db.pool())
    .await
    .unwrap();
    let sent = sent(h).await;
    Recorded {
        version,
        server_info,
        capabilities,
        sent,
    }
}

/// What connecting sent. The read of the tool definitions runs beside it and is left out.
async fn sent(h: &Harness) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT method FROM messages WHERE direction = 'out' AND method IS NOT NULL \
         AND method <> 'tools/list' ORDER BY rowid",
    )
    .fetch_all(h.db.pool())
    .await
    .unwrap()
}

/// No session is left open, and there is exactly one.
async fn one_ended_session(h: &Harness) {
    let (all, open): (i64, i64) =
        sqlx::query_as("SELECT COUNT(*), COUNT(*) - COUNT(ended_at) FROM sessions")
            .fetch_one(h.db.pool())
            .await
            .unwrap();
    assert_eq!((all, open), (1, 0));
}

#[tokio::test]
async fn a_current_server_over_stdio_is_discovered_without_a_handshake() {
    let h = harness().await;
    let recorded = connect(&h, stdio(&server_command(), &[])).await;
    assert_eq!(recorded.version, "2026-07-28");
    assert!(recorded.capabilities.contains("tools"));
    assert_eq!(recorded.sent, ["server/discover"]);
}

#[tokio::test]
async fn a_current_server_over_http_is_discovered_without_a_handshake() {
    let h = harness().await;
    let mut child = command(server_binary())
        .args(["--http", "0"])
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let line = lines.next_line().await.unwrap().unwrap();
    let url = line.trim_start_matches("listening on ").to_owned();
    let recorded = connect(&h, http(url)).await;
    assert_eq!(recorded.version, "2026-07-28");
    assert_eq!(recorded.sent, ["server/discover"]);
}

#[tokio::test]
async fn a_server_without_discover_gets_the_handshake() {
    let h = harness().await;
    let recorded = connect(&h, stdio(&server_command(), &["--legacy"])).await;
    assert_eq!(recorded.version, "2025-11-25");
    assert!(recorded.server_info.contains("name"));
    assert_eq!(
        recorded.sent,
        ["server/discover", "initialize", "notifications/initialized"]
    );
}

#[tokio::test]
async fn a_stdio_server_that_ignores_the_probe_gets_the_handshake_on_the_same_process() {
    let h = harness().await;
    let starts = tempfile::tempdir().unwrap();
    let marker = starts.path().join("starts");
    let mut input = shell(HANDSHAKE);
    input.args[1] = format!("echo . >> '{}'; {}", marker.display(), input.args[1]);
    let started = Instant::now();
    let recorded = connect(&h, input).await;
    assert!(started.elapsed() < Duration::from_secs(8), "rmcp waits 10s");
    assert_eq!(recorded.version, "2025-06-18");
    assert_eq!(
        recorded.sent,
        ["server/discover", "initialize", "notifications/initialized"]
    );
    assert_eq!(std::fs::read_to_string(marker).unwrap().lines().count(), 1);
}

#[tokio::test]
async fn a_server_that_exits_on_the_probe_is_started_again_for_the_handshake() {
    let h = harness().await;
    let script = format!(r#"case "$line" in *server/discover*) exit 1;; esac; {HANDSHAKE}"#);
    let recorded = connect(&h, shell(&script)).await;
    assert_eq!(recorded.version, "2025-06-18");
    assert_eq!(
        recorded.sent,
        ["server/discover", "initialize", "notifications/initialized"]
    );
    one_ended_session(&h).await;
}

#[tokio::test]
async fn an_http_server_without_discover_gets_the_handshake() {
    let h = harness().await;
    let (url, _) = fake(|_| Reply::UnknownMethod, Reply::Initialize).await;
    let recorded = connect(&h, http(url)).await;
    assert_eq!(recorded.version, "2025-06-18");
    assert_eq!(
        recorded.sent,
        ["server/discover", "initialize", "notifications/initialized"]
    );
}

#[tokio::test]
async fn an_http_server_that_fails_on_the_probe_gets_the_handshake() {
    let h = harness().await;
    let (url, _) = fake(|_| Reply::ServerError, Reply::Initialize).await;
    let recorded = connect(&h, http(url)).await;
    assert_eq!(recorded.version, "2025-06-18");
    one_ended_session(&h).await;
}

#[tokio::test]
async fn an_http_server_that_ignores_the_probe_gets_the_handshake_and_the_probe_is_ended() {
    let h = harness().await;
    let (url, dropped) = fake(|_| Reply::Never, Reply::Initialize).await;
    let started = Instant::now();
    let recorded = connect(&h, http(url)).await;
    assert!(started.elapsed() < Duration::from_secs(8), "rmcp waits 10s");
    assert_eq!(recorded.version, "2025-06-18");
    assert_eq!(
        recorded.sent,
        ["server/discover", "initialize", "notifications/initialized"]
    );
    wait_until("the unanswered probe to be ended", async || {
        dropped.load(Ordering::SeqCst)
    })
    .await;
}

#[tokio::test]
async fn a_slow_server_without_a_handshake_is_discovered_in_the_end() {
    let h = harness().await;
    h.manager.set_connect_timeout(Duration::from_secs(4));
    let (url, _) = fake(
        |earlier| match earlier {
            0 => Reply::Never,
            _ => Reply::Discover,
        },
        Reply::UnknownMethod,
    )
    .await;
    let recorded = connect(&h, http(url)).await;
    assert_eq!(recorded.version, "2026-07-28");
    assert_eq!(recorded.server_info, "null");
}

/// Connects to a server that stays silent, with a timeout of two seconds.
async fn times_out(h: &Harness, server: ServerInput) {
    h.manager.set_connect_timeout(Duration::from_secs(2));
    let server = h.registry.create(server).await.unwrap();
    let started = Instant::now();
    let error = h
        .manager
        .connect(&server.id, None)
        .await
        .err()
        .expect("must fail")
        .to_string();
    assert!(started.elapsed() < Duration::from_secs(5), "{error}");
    assert!(
        error.contains("did not answer initialize within 2 seconds"),
        "{error}"
    );
    let states: Vec<_> = h
        .sink
        .statuses
        .lock()
        .unwrap()
        .iter()
        .map(|s| s.state)
        .collect();
    assert_eq!(
        states,
        [ConnectionState::Connecting, ConnectionState::Error]
    );
    one_ended_session(h).await;
}

#[tokio::test]
async fn a_silent_stdio_server_fails_within_the_connect_timeout() {
    let h = harness().await;
    times_out(&h, shell(":")).await;
    assert_eq!(sent(&h).await, ["server/discover", "initialize"]);
}

#[tokio::test]
async fn a_silent_http_server_fails_within_the_connect_timeout() {
    let h = harness().await;
    let (url, dropped) = fake(|_| Reply::Never, Reply::Never).await;
    times_out(&h, http(url)).await;
    wait_until("the open requests to be ended", async || {
        dropped.load(Ordering::SeqCst)
    })
    .await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_cancelled_connect_ends_the_process() {
    let h = harness().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pid");
    let script = format!("echo $$ > '{}'; exec sleep 60", file.display());
    let server = h
        .registry
        .create(stdio("sh", &["-c", &script]))
        .await
        .unwrap();
    let connecting = tokio::time::timeout(
        Duration::from_millis(500),
        h.manager.connect(&server.id, None),
    )
    .await;
    assert!(connecting.is_err(), "still probing");
    let pid = std::fs::read_to_string(file).unwrap().trim().to_owned();
    wait_until("the process to end", async || {
        !std::process::Command::new("kill")
            .args(["-0", &pid])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    })
    .await;
}

#[tokio::test]
async fn headers_are_not_sent_to_the_target_of_a_cross_origin_redirect() {
    let h = harness().await;
    let hits = Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    let target = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let location = format!("http://{}/mcp", target.local_addr().unwrap());
    let router = Router::new().route(
        "/mcp",
        post(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            std::future::ready(StatusCode::OK)
        }),
    );
    tokio::spawn(async move { axum::serve(target, router).await.unwrap() });
    let origin = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", origin.local_addr().unwrap());
    let router = Router::new().route(
        "/mcp",
        post(move || {
            std::future::ready((
                StatusCode::TEMPORARY_REDIRECT,
                [(axum::http::header::LOCATION, location.clone())],
            ))
        }),
    );
    tokio::spawn(async move { axum::serve(origin, router).await.unwrap() });

    let mut input = http(url);
    input.headers = BTreeMap::from([("X-Key".into(), "value".into())]);
    let server = h.registry.create(input).await.unwrap();
    assert!(h.manager.connect(&server.id, None).await.is_err());
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

fn pinned(mut server: ServerInput, version: &str) -> ServerInput {
    server.protocol_version = Some(version.into());
    server
}

/// The error of a connection that must fail.
async fn refused(h: &Harness, id: &str) -> String {
    h.manager
        .connect(id, None)
        .await
        .err()
        .expect("must fail")
        .to_string()
}

#[tokio::test]
async fn a_server_pinned_to_an_older_version_gets_only_the_handshake_with_it() {
    let h = harness().await;
    let server = pinned(stdio(&server_command(), &[]), "2025-06-18");
    let recorded = connect(&h, server).await;
    assert_eq!(recorded.version, "2025-06-18");
    assert_eq!(recorded.sent, ["initialize", "notifications/initialized"]);
    let payload: String =
        sqlx::query_scalar("SELECT payload FROM messages WHERE method = 'initialize'")
            .fetch_one(h.db.pool())
            .await
            .unwrap();
    let payload: Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(payload["params"]["protocolVersion"], "2025-06-18");
}

#[tokio::test]
async fn a_server_pinned_to_the_newest_version_is_only_discovered() {
    let h = harness().await;
    let server = pinned(stdio(&server_command(), &[]), "2026-07-28");
    let recorded = connect(&h, server).await;
    assert_eq!(recorded.version, "2026-07-28");
    assert_eq!(recorded.sent, ["server/discover"]);
}

#[tokio::test]
async fn a_server_pinned_to_the_newest_version_without_discover_fails_without_a_fallback() {
    let h = harness().await;
    let server = pinned(stdio(&server_command(), &["--legacy"]), "2026-07-28");
    let server = h.registry.create(server).await.unwrap();
    let error = refused(&h, &server.id).await;
    assert!(error.contains("protocol version 2026-07-28"), "{error}");
    assert_eq!(sent(&h).await, ["server/discover"]);
    one_ended_session(&h).await;
}

#[tokio::test]
async fn a_silent_server_pinned_to_a_version_is_tried_once_and_the_error_names_it() {
    let h = harness().await;
    h.manager.set_connect_timeout(Duration::from_secs(2));
    let server = h
        .registry
        .create(pinned(shell(":"), "2026-07-28"))
        .await
        .unwrap();
    let error = refused(&h, &server.id).await;
    assert!(
        error.contains("did not answer discover within 2 seconds (protocol version 2026-07-28)"),
        "{error}"
    );
    assert_eq!(sent(&h).await, ["server/discover"]);
    one_ended_session(&h).await;
}

#[tokio::test]
async fn an_answer_with_another_version_connects_and_the_details_show_both() {
    let h = harness().await;
    let server = h
        .registry
        .create(pinned(shell(HANDSHAKE), "2025-03-26"))
        .await
        .unwrap();
    h.manager.connect(&server.id, None).await.expect("connect");
    // An edit after connecting does not change what this connection asked for.
    h.registry
        .update(&server.id, shell(HANDSHAKE))
        .await
        .unwrap();
    let details = h.manager.details(&server.id).unwrap();
    assert_eq!(details.protocol_version, "2025-06-18");
    assert_eq!(
        details.requested_protocol_version.as_deref(),
        Some("2025-03-26")
    );
    h.manager.disconnect(&server.id).await.unwrap();
}

#[tokio::test]
async fn a_stored_version_that_is_not_known_is_reported_on_connect() {
    let h = harness().await;
    let server = h
        .registry
        .create(stdio(&server_command(), &[]))
        .await
        .unwrap();
    sqlx::query("UPDATE servers SET protocol_version = '1999-01-01'")
        .execute(h.db.pool())
        .await
        .unwrap();
    let error = refused(&h, &server.id).await;
    assert!(
        error.contains("does not know protocol version \"1999-01-01\""),
        "{error}"
    );
    assert!(sent(&h).await.is_empty());
}
