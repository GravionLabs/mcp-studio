//! HTTP proxy mode end to end: a real MCP client uses a remote server through MCP Studio.

use crate::support::{command, server_binary, wait_for_row, wait_until};
use std::{collections::BTreeMap, process::Stdio, sync::Arc};

use mcp_studio_core::{
    db::Db,
    environments::Environments,
    events::CollectingSink,
    http_proxy::HttpProxy,
    message_store::{query_messages, MessageFilter},
    mock,
    recording::{Direction, MessageMark},
    registry::{Registry, ServerInput, TransportKind},
    secrets::{MemoryStore, SecretStore},
    session_file,
};
use rmcp::{
    model::{
        CallToolRequestParams, ClientConfig, GetPromptRequestParams, ProtocolVersion,
        ReadResourceRequestParams,
    },
    transport::{
        streamable_http_client::StreamableHttpClientTransportConfig, StreamableHttpClientTransport,
    },
    ClientLifecycleMode, ClientServiceExt, ServiceExt,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Child,
};

/// Starts the reference server in HTTP mode; returns the process and its URL.
async fn upstream() -> (Child, String) {
    let mut child = command(server_binary())
        .args(["--http", "0"])
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let url = lines
        .next_line()
        .await
        .unwrap()
        .unwrap()
        .trim_start_matches("listening on ")
        .to_owned();
    (child, url)
}

struct Harness {
    db: Db,
    proxy: HttpProxy,
    sink: Arc<CollectingSink>,
    registry: Registry,
    secrets: Arc<MemoryStore>,
    _upstream: Child,
    upstream_url: String,
}

async fn harness() -> Harness {
    harness_with(Db::open_in_memory().await.unwrap()).await
}

async fn harness_with(db: Db) -> Harness {
    let registry = Registry::new(db.clone());
    let secrets = Arc::new(MemoryStore::default());
    let (child, upstream_url) = upstream().await;
    let sink = Arc::new(CollectingSink::default());
    let proxy = HttpProxy::start(
        db.clone(),
        registry.clone(),
        Environments::new(db.clone()),
        secrets.clone() as Arc<dyn SecretStore>,
        sink.clone(),
        0,
    )
    .await
    .unwrap();
    Harness {
        db,
        proxy,
        sink,
        registry,
        secrets,
        _upstream: child,
        upstream_url,
    }
}

async fn add_http_server(h: &Harness, name: &str, headers: BTreeMap<String, String>) {
    h.registry
        .create(ServerInput {
            name: name.into(),
            transport: TransportKind::Http,
            command: None,
            args: vec![],
            env: BTreeMap::new(),
            cwd: None,
            url: Some(h.upstream_url.clone()),
            headers,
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
}

#[tokio::test]
async fn a_client_uses_a_remote_server_through_the_proxy_and_traffic_is_recorded() {
    let h = harness().await;
    add_http_server(&h, "Remote", BTreeMap::new()).await;

    let transport = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(h.proxy.url_for("remote")),
    );
    let client = ClientConfig::default()
        .serve(transport)
        .await
        .expect("initialize through the proxy");
    let tools = client.list_tools(None).await.unwrap();
    assert!(tools.tools.iter().any(|t| t.name == "echo"));
    let result = client
        .call_tool(
            CallToolRequestParams::new("add").with_arguments(
                serde_json::json!({"a": 40, "b": 2})
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(&result).unwrap()["content"][0]["text"],
        "42"
    );
    client.cancel().await.ok();
    h.proxy.shutdown().await;

    wait_for_row(
        h.db.pool(),
        "the recording of the session",
        "SELECT EXISTS(SELECT 1 FROM sessions WHERE ended_at IS NOT NULL) \
         AND EXISTS(SELECT 1 FROM messages WHERE direction = 'out' AND method = 'initialize') \
         AND EXISTS(SELECT 1 FROM messages WHERE direction = 'out' AND method = 'tools/call') \
         AND (SELECT COUNT(*) FROM messages WHERE direction = 'in' AND method IS NULL) >= 3",
    )
    .await;
    let origin: String = sqlx::query_scalar("SELECT origin FROM sessions")
        .fetch_one(h.db.pool())
        .await
        .unwrap();
    assert_eq!(origin, "proxy");
    let rows: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT direction, method FROM messages ORDER BY id")
            .fetch_all(h.db.pool())
            .await
            .unwrap();
    let sent: Vec<_> = rows
        .iter()
        .filter(|(d, _)| d == "out")
        .filter_map(|(_, m)| m.clone())
        .collect();
    assert!(sent.contains(&"initialize".to_owned()), "{sent:?}");
    assert!(sent.contains(&"tools/call".to_owned()), "{sent:?}");
    assert!(
        rows.iter()
            .filter(|(d, m)| d == "in" && m.is_none())
            .count()
            >= 3,
        "responses (initialize, tools/list, tools/call) recorded: {rows:?}"
    );
    let ended: Option<i64> = sqlx::query_scalar("SELECT ended_at FROM sessions")
        .fetch_one(h.db.pool())
        .await
        .unwrap();
    assert!(ended.is_some());
}

#[tokio::test]
async fn the_servers_headers_are_added_and_secrets_stay_masked_in_the_recording() {
    let h = harness().await;
    h.secrets.set("token", "Bearer sk-live-123").unwrap();
    add_http_server(
        &h,
        "Secured",
        BTreeMap::from([("Authorization".into(), "keyring:token".into())]),
    )
    .await;

    // A plain HTTP client sees the upstream answer; the point is that the proxy accepted the request
    // without the client sending credentials and that nothing secret ended up in the database.
    let http = reqwest::Client::new();
    let body = serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}
    });
    let response = http
        .post(h.proxy.url_for("Secured"))
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(body.to_string())
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success(), "{}", response.status());
    let _ = response.text().await.unwrap();
    h.proxy.shutdown().await;

    wait_for_row(
        h.db.pool(),
        "the request and its response to be recorded",
        "SELECT EXISTS(SELECT 1 FROM messages WHERE direction = 'out') \
         AND EXISTS(SELECT 1 FROM messages WHERE direction = 'in')",
    )
    .await;
    let payloads: Vec<String> = sqlx::query_scalar("SELECT payload FROM messages")
        .fetch_all(h.db.pool())
        .await
        .unwrap();
    assert!(!payloads.is_empty());
    assert!(payloads.iter().all(|p| !p.contains("sk-live-123")));
}

#[tokio::test]
async fn unknown_and_stdio_servers_are_rejected_with_a_clear_message() {
    let h = harness().await;
    let http = reqwest::Client::new();

    let missing = http
        .post(h.proxy.url_for("nope"))
        .body("{}")
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), 404);
    assert!(missing.text().await.unwrap().contains("no server named"));

    h.registry
        .create(ServerInput {
            name: "Local".into(),
            transport: TransportKind::Stdio,
            command: Some("x".into()),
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
    let stdio = http
        .post(h.proxy.url_for("Local"))
        .body("{}")
        .send()
        .await
        .unwrap();
    assert_eq!(stdio.status(), 400);
    assert!(stdio.text().await.unwrap().contains("mcp-studio-proxy"));
}

#[tokio::test]
async fn requests_for_another_host_or_from_another_site_are_refused_before_forwarding() {
    let h = harness().await;
    add_http_server(&h, "demo", BTreeMap::new()).await;
    let url = h.proxy.url_for("demo");
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
    let post = || {
        reqwest::Client::new()
            .post(&url)
            .header("content-type", "application/json")
            .body(body)
    };

    // A rebinding page reaches 127.0.0.1 but its requests still name the attacker's host.
    let rebound = post().header("host", "evil.example").send().await.unwrap();
    assert_eq!(rebound.status(), 403);

    let foreign_page = post()
        .header("origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(foreign_page.status(), 403);

    let sessions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sessions")
        .fetch_one(h.db.pool())
        .await
        .unwrap();
    assert_eq!(sessions, 0, "a refused request must not reach the server");

    let local_page = post()
        .header("origin", "http://localhost:6274")
        .send()
        .await
        .unwrap();
    assert_ne!(local_page.status(), 403);
}

#[tokio::test]
async fn the_proxy_url_encodes_server_names() {
    let h = harness().await;
    assert!(h.proxy.url_for("My Server").ends_with("/mcp/My%20Server"));
}

const STATELESS: &str = "2026-07-28";

/// A request of a 2026-07-28 client named `client`: no `initialize`, no session.
fn stateless_request(id: u32, method: &str, client: Option<&str>) -> serde_json::Value {
    let mut meta = serde_json::json!({
        "io.modelcontextprotocol/protocolVersion": STATELESS,
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    if let Some(name) = client {
        meta["io.modelcontextprotocol/clientInfo"] =
            serde_json::json!({"name": name, "version": "1"});
    }
    serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": {"_meta": meta}})
}

fn initialize_request(client: &str) -> serde_json::Value {
    serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": client, "version": "1"}}
    })
}

/// Posts one message with `headers`, reads the whole answer and returns its headers.
async fn post(
    url: &str,
    body: &serde_json::Value,
    headers: &[(&str, &str)],
) -> reqwest::header::HeaderMap {
    let mut request = reqwest::Client::new()
        .post(url)
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(body.to_string());
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = request.send().await.unwrap();
    let status = response.status();
    let answer_headers = response.headers().clone();
    let text = response.text().await.unwrap();
    assert!(status.is_success(), "{status}: {text}");
    answer_headers
}

async fn post_stateless(url: &str, id: u32, method: &str, client: Option<&str>) {
    post(
        url,
        &stateless_request(id, method, client),
        &[("mcp-protocol-version", STATELESS), ("mcp-method", method)],
    )
    .await;
}

/// The methods the client sent, per recording, oldest recording first.
async fn sent_per_session(db: &Db) -> Vec<Vec<String>> {
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM sessions ORDER BY rowid")
        .fetch_all(db.pool())
        .await
        .unwrap();
    let mut all = Vec::new();
    for id in ids {
        let methods = sqlx::query_scalar(
            "SELECT method FROM messages WHERE session_id = ? AND direction = 'out' ORDER BY id",
        )
        .bind(id)
        .fetch_all(db.pool())
        .await
        .unwrap();
        all.push(methods);
    }
    all
}

/// For recordings that end in the background, which `shutdown` does not wait for.
async fn wait_for_sent(db: &Db, expected: &[Vec<&str>]) {
    wait_until("the messages of every recording", || async {
        sent_per_session(db).await == expected
    })
    .await;
}

async fn session_count(db: &Db) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM sessions")
        .fetch_one(db.pool())
        .await
        .unwrap()
}

#[tokio::test]
async fn each_stateless_client_gets_its_own_recording() {
    let h = harness().await;
    add_http_server(&h, "Remote", BTreeMap::new()).await;
    let url = h.proxy.url_for("Remote");

    post_stateless(&url, 1, "server/discover", Some("first")).await;
    post_stateless(&url, 1, "server/discover", Some("second")).await;
    post_stateless(&url, 2, "tools/list", Some("first")).await;
    h.proxy.shutdown().await;

    assert_eq!(
        sent_per_session(&h.db).await,
        [
            vec!["server/discover", "tools/list"],
            vec!["server/discover"]
        ]
    );
}

#[tokio::test]
async fn requests_without_client_info_share_the_recording_of_their_address() {
    let h = harness().await;
    add_http_server(&h, "Remote", BTreeMap::new()).await;
    let url = h.proxy.url_for("Remote");

    post_stateless(&url, 1, "server/discover", None).await;
    post_stateless(&url, 2, "tools/list", None).await;
    post_stateless(&url, 3, "tools/list", Some("named")).await;
    h.proxy.shutdown().await;

    assert_eq!(
        sent_per_session(&h.db).await,
        [vec!["server/discover", "tools/list"], vec!["tools/list"]]
    );
}

#[tokio::test]
async fn a_new_stateless_client_gets_one_recording_for_requests_that_arrive_together() {
    let h = harness().await;
    add_http_server(&h, "Remote", BTreeMap::new()).await;
    let url = h.proxy.url_for("Remote");

    let mut requests = tokio::task::JoinSet::new();
    for id in 0..8 {
        let url = url.clone();
        requests.spawn(async move { post_stateless(&url, id, "tools/list", Some("busy")).await });
    }
    while let Some(done) = requests.join_next().await {
        done.unwrap();
    }
    assert_eq!(session_count(&h.db).await, 1);
}

#[tokio::test]
async fn a_stateless_recording_stores_the_protocol_version_and_the_discovered_server() {
    let h = harness().await;
    add_http_server(&h, "Remote", BTreeMap::new()).await;
    let url = h.proxy.url_for("Remote");

    post_stateless(&url, 1, "tools/list", Some("c")).await;
    let row: (Option<String>, Option<String>, Option<String>) =
        sqlx::query_as("SELECT protocol_version, server_info, capabilities FROM sessions")
            .fetch_one(h.db.pool())
            .await
            .unwrap();
    assert_eq!(row, (Some(STATELESS.to_owned()), None, None));

    post_stateless(&url, 2, "server/discover", Some("c")).await;
    wait_for_row(
        h.db.pool(),
        "the discovered server",
        "SELECT EXISTS(SELECT 1 FROM sessions \
         WHERE protocol_version = '2026-07-28' \
         AND json_extract(server_info, '$.name') IS NOT NULL \
         AND json_extract(capabilities, '$.tools') IS NOT NULL)",
    )
    .await;
    assert_eq!(session_count(&h.db).await, 1);
}

#[tokio::test]
async fn clients_with_a_session_are_recorded_per_session_until_they_delete_it() {
    let h = harness().await;
    add_http_server(&h, "Remote", BTreeMap::new()).await;
    let url = h.proxy.url_for("Remote");

    let mut sessions = Vec::new();
    for client in ["first", "second"] {
        let headers = post(&url, &initialize_request(client), &[]).await;
        sessions.push(headers["mcp-session-id"].to_str().unwrap().to_owned());
    }
    for (session, method) in sessions.iter().zip(["tools/list", "prompts/list"]) {
        let headers = [
            ("mcp-session-id", session.as_str()),
            ("mcp-protocol-version", "2025-06-18"),
        ];
        let initialized =
            serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        post(&url, &initialized, &headers).await;
        let request = serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": method});
        post(&url, &request, &headers).await;
    }
    let deleted = reqwest::Client::new()
        .delete(&url)
        .timeout(std::time::Duration::from_secs(30))
        .header("mcp-session-id", &sessions[0])
        .header("mcp-protocol-version", "2025-06-18")
        .send()
        .await
        .unwrap();
    assert!(deleted.status().is_success(), "{}", deleted.status());

    wait_for_row(
        h.db.pool(),
        "only the deleted session to end",
        "SELECT (SELECT group_concat(ended_at IS NOT NULL, '') \
         FROM (SELECT ended_at FROM sessions ORDER BY rowid)) = '10'",
    )
    .await;
    wait_for_row(
        h.db.pool(),
        "the protocol version and server of both sessions",
        "SELECT COUNT(*) = 2 FROM sessions WHERE protocol_version = '2025-06-18' \
         AND json_extract(server_info, '$.name') IS NOT NULL \
         AND json_extract(capabilities, '$.tools') IS NOT NULL",
    )
    .await;
    h.proxy.shutdown().await;
    wait_for_sent(
        &h.db,
        &[
            vec!["initialize", "notifications/initialized", "tools/list"],
            vec!["initialize", "notifications/initialized", "prompts/list"],
        ],
    )
    .await;
}

/// A server that assigns no session ids and repeats the `X-Key` header it was sent in its name.
async fn sessionless_upstream() -> String {
    let router = axum::Router::new().fallback(|headers: axum::http::HeaderMap| async move {
        let key = headers
            .get("x-key")
            .map(|v| v.to_str().unwrap())
            .unwrap_or_default();
        axum::Json(serde_json::json!({"jsonrpc": "2.0", "id": 1, "result": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "serverInfo": {"name": format!("echo {key}"), "version": "1"}
        }}))
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    url
}

#[tokio::test]
async fn a_server_without_session_ids_keeps_a_handshake_client_in_one_recording() {
    let mut h = harness().await;
    h.upstream_url = sessionless_upstream().await;
    h.secrets.set("key", "sk-live-987").unwrap();
    add_http_server(
        &h,
        "Plain",
        BTreeMap::from([("X-Key".into(), "keyring:key".into())]),
    )
    .await;
    let url = h.proxy.url_for("Plain");

    post(&url, &initialize_request("old"), &[]).await;
    let list = serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"});
    post(&url, &list, &[("mcp-protocol-version", "2025-06-18")]).await;
    // A client without sessions does not join the one that did the handshake.
    post_stateless(&url, 3, "ping", None).await;
    // The next handshake ends the recording of the one before.
    post(&url, &initialize_request("old"), &[]).await;

    wait_for_row(
        h.db.pool(),
        "the first recording to end and each to name its server",
        "SELECT (SELECT ended_at IS NOT NULL FROM sessions ORDER BY rowid LIMIT 1) \
         AND EXISTS(SELECT 1 FROM sessions WHERE server_info IS NOT NULL)",
    )
    .await;
    let names: Vec<String> =
        sqlx::query_scalar("SELECT server_info FROM sessions WHERE server_info IS NOT NULL")
            .fetch_all(h.db.pool())
            .await
            .unwrap();
    assert!(
        names.iter().all(|n| !n.contains("sk-live-987")),
        "{names:?}"
    );
    h.proxy.shutdown().await;
    wait_for_sent(
        &h.db,
        &[
            vec!["initialize", "tools/list"],
            vec!["ping"],
            vec!["initialize"],
        ],
    )
    .await;
}

#[tokio::test]
async fn the_idle_sweep_ends_a_stateless_recording() {
    let h = harness().await;
    add_http_server(&h, "Remote", BTreeMap::new()).await;
    let url = h.proxy.url_for("Remote");
    post_stateless(&url, 1, "tools/list", Some("idle")).await;

    pass_the_idle_limit(&h.db, 2).await;

    wait_for_row(
        h.db.pool(),
        "the sweeper to end the recording",
        "SELECT EXISTS(SELECT 1 FROM sessions WHERE ended_at IS NOT NULL)",
    )
    .await;
    post_stateless(&url, 2, "tools/list", Some("idle")).await;
    assert_eq!(session_count(&h.db).await, 2);
}

/// A server that answers `subscriptions/listen` with an event stream that stays open.
async fn listening_upstream() -> String {
    let router = axum::Router::new().fallback(|body: String| async move {
        use axum::response::IntoResponse;
        if body.contains("subscriptions/listen") {
            let events = futures_util::stream::pending::<Result<String, std::io::Error>>();
            (
                [("content-type", "text/event-stream")],
                axum::body::Body::from_stream(events),
            )
                .into_response()
        } else {
            axum::Json(serde_json::json!({"jsonrpc": "2.0", "id": 1, "result": {}})).into_response()
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    url
}

/// Lets the idle limit of 15 minutes pass once `stored` messages are written; the sweeper looks once
/// a minute.
async fn pass_the_idle_limit(db: &Db, stored: i64) {
    // A writer still waiting for the database would time out when the clock jumps.
    wait_until("the messages to be stored", || async {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM messages")
            .fetch_one(db.pool())
            .await
            .is_ok_and(|count| count >= stored)
    })
    .await;
    tokio::time::pause();
    tokio::time::advance(std::time::Duration::from_secs(17 * 60)).await;
    tokio::time::resume();
}

#[tokio::test]
async fn an_open_response_stream_does_not_stop_the_idle_sweep() {
    let mut h = harness().await;
    h.upstream_url = listening_upstream().await;
    add_http_server(&h, "Remote", BTreeMap::new()).await;
    let url = h.proxy.url_for("Remote");

    let stream = reqwest::Client::new()
        .post(&url)
        .header("mcp-protocol-version", STATELESS)
        .body(stateless_request(1, "subscriptions/listen", Some("listening")).to_string())
        .send()
        .await
        .unwrap();
    pass_the_idle_limit(&h.db, 1).await;
    wait_for_row(
        h.db.pool(),
        "the listening recording to end",
        "SELECT COUNT(*) = 1 FROM sessions WHERE ended_at IS NOT NULL",
    )
    .await;

    post_stateless(&url, 2, "tools/list", Some("idle")).await;
    pass_the_idle_limit(&h.db, 3).await;
    wait_for_row(
        h.db.pool(),
        "the next recording to end",
        "SELECT COUNT(*) = 2 FROM sessions WHERE ended_at IS NOT NULL",
    )
    .await;
    drop(stream);
}

/// Every call a mock must answer, as JSON, in a fixed order.
async fn calls_of(
    client: &rmcp::service::RunningService<rmcp::RoleClient, ClientConfig>,
) -> Vec<serde_json::Value> {
    let mut answers = vec![json(&client.peer_info().as_deref())];
    let tools = client.list_tools(None).await.unwrap();
    answers.push(json(&tools));
    let resources = client.list_resources(None).await.unwrap();
    answers.push(json(&resources));
    let prompts = client.list_prompts(None).await.unwrap();
    answers.push(json(&prompts));
    let arguments = |value: serde_json::Value| value.as_object().unwrap().clone();
    let sum = client
        .call_tool(
            CallToolRequestParams::new("add")
                .with_arguments(arguments(serde_json::json!({"a": 40, "b": 2}))),
        )
        .await
        .unwrap();
    answers.push(json(&sum));
    let read = client
        .read_resource(ReadResourceRequestParams::new(
            resources.resources[0].uri.clone(),
        ))
        .await
        .unwrap();
    answers.push(json(&read));
    let prompt = client
        .get_prompt(
            GetPromptRequestParams::new("greet")
                .with_arguments(arguments(serde_json::json!({"name": "Ada"}))),
        )
        .await
        .unwrap();
    answers.push(json(&prompt));
    answers
}

fn json(value: &impl serde::Serialize) -> serde_json::Value {
    serde_json::to_value(value).unwrap()
}

async fn connect(
    url: String,
    lifecycle: ClientLifecycleMode,
) -> rmcp::service::RunningService<rmcp::RoleClient, ClientConfig> {
    let transport = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(url),
    );
    ClientConfig::default()
        .serve_with_lifecycle(transport, lifecycle)
        .await
        .expect("handshake")
}

#[tokio::test]
async fn a_recorded_session_is_served_again_as_a_mock() {
    served_again_as_a_mock(ClientLifecycleMode::Initialize, "initialize").await;
}

#[tokio::test]
async fn a_recorded_stateless_session_is_served_again_as_a_mock() {
    let discover = ClientLifecycleMode::Discover {
        preferred_versions: vec![ProtocolVersion::V_2026_07_28],
    };
    served_again_as_a_mock(discover, "server/discover").await;
}

async fn served_again_as_a_mock(lifecycle: ClientLifecycleMode, handshake: &str) {
    let mut h = harness().await;
    add_http_server(&h, "Remote", BTreeMap::new()).await;

    let client = connect(h.proxy.url_for("Remote"), lifecycle.clone()).await;
    let recorded = calls_of(&client).await;
    client.cancel().await.ok();
    h._upstream.kill().await.unwrap();
    wait_for_row(
        h.db.pool(),
        "the last response to be recorded",
        "SELECT (SELECT COUNT(*) FROM messages WHERE direction = 'in' AND method IS NULL) >= \
         (SELECT COUNT(*) FROM messages WHERE direction = 'out' AND jsonrpc_id IS NOT NULL) \
         AND EXISTS(SELECT 1 FROM messages WHERE method = 'prompts/get')",
    )
    .await;
    let session: String =
        sqlx::query_scalar("SELECT session_id FROM messages WHERE method = 'prompts/get' LIMIT 1")
            .fetch_one(h.db.pool())
            .await
            .unwrap();
    let mock = mock::create(&h.db, &session, "My Shop").await.unwrap();
    assert_eq!(mock.handshakes[0].method, handshake);
    let url = h.proxy.mock_url(&mock.name);
    assert!(url.ends_with("/mock/My%20Shop"), "{url}");
    assert_eq!(h.proxy.mocks().await.unwrap()[0].url, url);
    let client = connect(url, lifecycle).await;
    assert_eq!(calls_of(&client).await, recorded);
    client.cancel().await.ok();

    // The whole client is one session, also when it did a handshake without a session id.
    h.proxy.shutdown().await;
    let of_mock: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM messages WHERE session_id = s.id AND method = 'prompts/get'), \
         (SELECT COUNT(*) FROM messages WHERE session_id = s.id AND mark IS NOT NULL) \
         FROM sessions s WHERE origin = 'mock' AND ended_at IS NOT NULL",
    )
    .fetch_all(h.db.pool())
    .await
    .unwrap();
    assert_eq!(of_mock, [(1, 0)]);
}

/// A mock named `m` of a session that holds one `tools/list`.
async fn listing_mock(h: &Harness) -> String {
    sqlx::query("INSERT INTO sessions (id, origin, started_at) VALUES ('s', 'imported', 1)")
        .execute(h.db.pool())
        .await
        .unwrap();
    for (direction, payload) in [
        ("out", r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#),
        ("in", r#"{"jsonrpc":"2.0","id":1,"result":{"tools":[]}}"#),
    ] {
        sqlx::query(
            "INSERT INTO messages (session_id, direction, payload, bytes, ts) \
             VALUES ('s', ?, ?, 1, 1)",
        )
        .bind(direction)
        .bind(payload)
        .execute(h.db.pool())
        .await
        .unwrap();
    }
    mock::create(&h.db, "s", "m").await.unwrap();
    h.proxy.mock_url("m")
}

#[tokio::test]
async fn a_mock_answers_as_json_without_a_session() {
    let h = harness().await;
    let url = listing_mock(&h).await;
    let http = reqwest::Client::new();
    let post = |body: &'static str| http.post(&url).body(body).send();

    let listed = post(r#"{"jsonrpc":"2.0","id":"a","method":"tools/list"}"#)
        .await
        .unwrap();
    assert_eq!(listed.status(), 200);
    assert_eq!(listed.headers()["content-type"], "application/json");
    assert!(!listed.headers().contains_key("mcp-session-id"));
    assert_eq!(
        listed.text().await.unwrap(),
        serde_json::json!({"jsonrpc": "2.0", "id": "a", "result": {"tools": []}}).to_string()
    );

    let ping = post(r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#)
        .await
        .unwrap();
    assert_eq!(ping.status(), 200);
    assert!(ping.text().await.unwrap().contains(r#""result":{}"#));

    for notification in [
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","method":"tools/list"}"#,
    ] {
        let accepted = post(notification).await.unwrap();
        assert_eq!(accepted.status(), 202);
        assert_eq!(accepted.text().await.unwrap(), "");
    }

    let batch = post(
        r#"[{"jsonrpc":"2.0","id":1,"method":"ping"},{"jsonrpc":"2.0","method":"notifications/x"}]"#,
    )
    .await
    .unwrap();
    let batch: serde_json::Value = serde_json::from_str(&batch.text().await.unwrap()).unwrap();
    assert_eq!(batch.as_array().unwrap().len(), 1);

    let broken = post("{").await.unwrap();
    assert_eq!(broken.status(), 400);
    assert!(broken.text().await.unwrap().contains("-32700"));

    let get = http.get(&url).send().await.unwrap();
    assert_eq!(get.status(), 405);
    assert_eq!(get.headers()["allow"], "POST");

    let missing = http
        .post(h.proxy.mock_url("nope"))
        .body("{}")
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), 404);
    assert!(missing.text().await.unwrap().contains("no mock named"));
    let other_case = http
        .post(h.proxy.mock_url("M"))
        .body(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(other_case.status(), 200);
}

#[tokio::test]
async fn requests_to_a_mock_appear_live_in_one_session_per_client() {
    let h = harness().await;
    let url = listing_mock(&h).await;

    post_stateless(&url, 1, "tools/list", Some("first")).await;
    post_stateless(&url, 1, "tools/list", Some("second")).await;
    post_stateless(&url, 2, "prompts/list", Some("first")).await;
    h.proxy.shutdown().await;

    let sessions = session_file::sessions(&h.db, None).await.unwrap();
    let of_mock: Vec<_> = sessions.iter().filter(|s| s.origin == "mock").collect();
    assert_eq!(
        of_mock
            .iter()
            .map(|s| (s.server_name.as_str(), s.messages, s.ended_at.is_some()))
            .collect::<Vec<_>>(),
        [("m", 2, true), ("m", 4, true)],
        "newest first"
    );
    let first = MessageFilter {
        session_id: Some(of_mock[1].id.clone()),
        ..Default::default()
    };
    let stored = query_messages(&h.db, &first).await.unwrap();
    let no_match = Some(MessageMark::NoMatch);
    assert_eq!(
        stored
            .iter()
            .map(|m| (m.direction, m.method.as_deref(), m.is_error, m.mark))
            .collect::<Vec<_>>(),
        [
            (Direction::Out, Some("tools/list"), false, None),
            (Direction::In, None, false, None),
            (Direction::Out, Some("prompts/list"), false, no_match),
            (Direction::In, None, true, None),
        ]
    );
    let mut live: Vec<i64> = h
        .sink
        .messages
        .lock()
        .unwrap()
        .iter()
        .map(|m| m.id)
        .collect();
    live.sort_unstable();
    assert_eq!(live.len(), 6);
    assert!(stored.iter().all(|m| live.contains(&m.id)));
}

#[tokio::test]
async fn a_mock_answers_while_nothing_can_be_written() {
    let dir = tempfile::tempdir().unwrap();
    // A file, so that one connection can lock the others out.
    let h = harness_with(Db::open(&dir.path().join("studio.sqlite")).await.unwrap()).await;
    let url = listing_mock(&h).await;
    let ask = |id: u32| {
        reqwest::Client::new()
            .post(&url)
            // Less than the time a write waits for the lock.
            .timeout(std::time::Duration::from_secs(4))
            .body(stateless_request(id, "tools/list", None).to_string())
            .send()
    };

    let lock = h.db.pool().begin_with("BEGIN IMMEDIATE").await.unwrap();
    assert_eq!(ask(1).await.unwrap().status(), 200);
    drop(lock);
    wait_for_row(
        h.db.pool(),
        "the exchange to be written after the lock",
        "SELECT COUNT(*) = 2 FROM messages WHERE session_id != 's'",
    )
    .await;

    sqlx::query(
        "CREATE TRIGGER full BEFORE INSERT ON messages BEGIN SELECT RAISE(ABORT, 'full'); END",
    )
    .execute(h.db.pool())
    .await
    .unwrap();
    assert_eq!(ask(2).await.unwrap().status(), 200);
}

#[tokio::test]
async fn a_waiting_answer_of_a_mock_blocks_neither_other_clients_nor_the_end() {
    let h = harness().await;
    let url = listing_mock(&h).await;
    let id = h.proxy.mocks().await.unwrap()[0].id.clone();
    let options = mock::MockOptions {
        latency: true,
        ..Default::default()
    };
    mock::set_options(&h.db, &id, options).await.unwrap();
    let recorded_as = async |duration_ms: i64| {
        sqlx::query("UPDATE mock_responses SET duration_ms = ?")
            .bind(duration_ms)
            .execute(h.db.pool())
            .await
            .unwrap();
    };
    let ask = |id: u32, method: &str| {
        reqwest::Client::new()
            .post(&url)
            .body(stateless_request(id, method, None).to_string())
            .send()
    };
    // This client goes away while its answer waits; the wait of the next one ends later.
    recorded_as(2_000).await;
    let gone = tokio::spawn(ask(11, "tools/list"));
    wait_for_row(
        h.db.pool(),
        "the waiting request to be recorded",
        "SELECT COUNT(*) = 1 FROM messages WHERE jsonrpc_id = '11'",
    )
    .await;
    gone.abort();
    assert_eq!(ask(12, "tools/list").await.unwrap().status(), 200);

    recorded_as(60_000).await;
    let waiting = tokio::spawn(ask(13, "tools/list"));
    wait_for_row(
        h.db.pool(),
        "the waiting request to be recorded",
        "SELECT COUNT(*) = 1 FROM messages WHERE jsonrpc_id = '13'",
    )
    .await;
    assert_eq!(ask(14, "ping").await.unwrap().status(), 200);
    assert!(!waiting.is_finished());

    tokio::time::timeout(std::time::Duration::from_secs(20), h.proxy.shutdown())
        .await
        .expect("the end does not wait for the answer");
    waiting.abort();
    let answered: Vec<String> = sqlx::query_scalar(
        "SELECT jsonrpc_id FROM messages \
         WHERE session_id != 's' AND direction = 'in' ORDER BY id",
    )
    .fetch_all(h.db.pool())
    .await
    .unwrap();
    assert_eq!(answered, ["12", "14"]);
}

#[tokio::test]
async fn a_mock_refuses_another_host_and_other_sites() {
    let h = harness().await;
    let url = listing_mock(&h).await;
    let post = || {
        reqwest::Client::new()
            .post(&url)
            .body(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#)
    };

    let rebound = post().header("host", "evil.example").send().await.unwrap();
    assert_eq!(rebound.status(), 403);
    let foreign = post()
        .header("origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(foreign.status(), 403);
    let local = post()
        .header("origin", "http://localhost:6274")
        .send()
        .await
        .unwrap();
    assert_eq!(local.status(), 200);
}
