//! Proxy mode end to end: a real MCP client talks to the reference server through MCP Studio.

use crate::support::{command, proxy_binary, server_command, wait_for_row};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use mcp_studio_core::{
    db::Db,
    environments::Environments,
    events::CollectingSink,
    message_store::{query_messages, MessageFilter},
    mock::{
        self,
        entries::{self, MockPayloads},
        MockOptions, Unmatched,
    },
    proxy::{discovery_path, Discovery, ProxyService},
    recording::{Direction, MessageMark},
    registry::{Registry, ServerInput, TransportKind},
    secrets::{MemoryStore, SecretStore},
    session_file,
};
use rmcp::{
    model::{CallToolRequestParams, ClientConfig},
    transport::{ConfigureCommandExt, TokioChildProcess},
    ServiceExt,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines},
    net::{
        tcp::{OwnedReadHalf, OwnedWriteHalf},
        TcpStream,
    },
};

struct Harness {
    db: Db,
    proxy: ProxyService,
    sink: Arc<CollectingSink>,
    discovery: PathBuf,
    server_name: String,
    _dir: tempfile::TempDir,
}

async fn harness() -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open_in_memory().await.unwrap();
    let registry = Registry::new(db.clone());
    let server_name = "Reference".to_owned();
    registry
        .create(ServerInput {
            name: server_name.clone(),
            transport: TransportKind::Stdio,
            command: Some(server_command()),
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
    let discovery = discovery_path(dir.path());
    let sink = Arc::new(CollectingSink::default());
    let proxy = ProxyService::start(
        db.clone(),
        registry,
        Environments::new(db.clone()),
        Arc::new(MemoryStore::default()) as Arc<dyn SecretStore>,
        sink.clone(),
        &discovery,
    )
    .await
    .unwrap();
    Harness {
        db,
        proxy,
        sink,
        discovery,
        server_name,
        _dir: dir,
    }
}

fn read_discovery(path: &Path) -> Discovery {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

async fn handshake(
    port: u16,
    token: &str,
    server: &str,
) -> (
    BufReader<tokio::net::tcp::OwnedReadHalf>,
    tokio::net::tcp::OwnedWriteHalf,
    String,
) {
    let stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let (read, mut write) = stream.into_split();
    let hello = serde_json::json!({"token": token, "server": server}).to_string() + "\n";
    write.write_all(hello.as_bytes()).await.unwrap();
    let mut reader = BufReader::new(read);
    let mut reply = String::new();
    reader.read_line(&mut reply).await.unwrap();
    (reader, write, reply)
}

#[tokio::test]
async fn rejects_wrong_tokens_and_unknown_servers() {
    let h = harness().await;
    let info = read_discovery(&h.discovery);
    assert_eq!(info.port, h.proxy.port());

    let (_, _, reply) = handshake(info.port, "wrong", &h.server_name).await;
    assert!(reply.contains("invalid token"), "{reply}");

    let (_, _, reply) = handshake(info.port, &info.token, "No such server").await;
    assert!(reply.contains("no server named"), "{reply}");
}

#[tokio::test]
async fn a_client_can_use_a_server_through_the_proxy_and_everything_is_recorded() {
    let h = harness().await;
    let info = read_discovery(&h.discovery);
    let (reader, writer, reply) = handshake(info.port, &info.token, &h.server_name).await;
    assert_eq!(reply.trim(), r#"{"ok":true}"#);

    let client = ClientConfig::default()
        .serve((reader, writer))
        .await
        .expect("initialize through proxy");
    let tools = client.list_tools(None).await.unwrap();
    assert!(tools.tools.iter().any(|t| t.name == "echo"));
    let result = client
        .call_tool(
            CallToolRequestParams::new("add").with_arguments(
                serde_json::json!({"a": 20, "b": 22})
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

    wait_for_row(
        h.db.pool(),
        "the session to be closed",
        "SELECT EXISTS(SELECT 1 FROM sessions WHERE ended_at IS NOT NULL)",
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
    let methods = |direction: &str| -> Vec<String> {
        rows.iter()
            .filter(|(d, _)| d == direction)
            .filter_map(|(_, m)| m.clone())
            .collect()
    };
    assert!(methods("out").contains(&"initialize".to_owned()));
    assert!(methods("out").contains(&"tools/call".to_owned()));
    assert!(
        rows.iter().any(|(d, m)| d == "in" && m.is_none()),
        "responses recorded"
    );
    let ended: Option<i64> = sqlx::query_scalar("SELECT ended_at FROM sessions")
        .fetch_one(h.db.pool())
        .await
        .unwrap();
    assert!(ended.is_some(), "session is closed when the client leaves");
}

#[tokio::test]
async fn the_proxy_program_bridges_stdio_to_the_app() {
    let h = harness().await;
    let transport = TokioChildProcess::new(command(proxy_binary()).configure(|cmd| {
        cmd.args(["--server", "reference", "--discovery"])
            .arg(&h.discovery);
    }))
    .unwrap();
    let client = ClientConfig::default()
        .serve(transport)
        .await
        .expect("initialize via proxy program");
    let tools = client.list_tools(None).await.unwrap();
    assert!(tools.tools.iter().any(|t| t.name == "fail"));
    client.cancel().await.ok();

    wait_for_row(
        h.db.pool(),
        "the tools/list request to be recorded",
        "SELECT EXISTS(SELECT 1 FROM messages WHERE method = 'tools/list')",
    )
    .await;
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE method = 'tools/list'")
            .fetch_one(h.db.pool())
            .await
            .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn the_proxy_program_connects_a_client_to_a_mock_without_a_server() {
    let h = harness().await;
    let client_of = |target: [&'static str; 2]| {
        let transport = TokioChildProcess::new(command(proxy_binary()).configure(|cmd| {
            cmd.args(target).arg("--discovery").arg(&h.discovery);
        }))
        .unwrap();
        async move {
            ClientConfig::default()
                .serve(transport)
                .await
                .expect("handshake")
        }
    };
    let add = || {
        let arguments = serde_json::json!({"a": 20, "b": 22});
        CallToolRequestParams::new("add").with_arguments(arguments.as_object().unwrap().clone())
    };

    let client = client_of(["--server", "Reference"]).await;
    let recorded_tools = client.list_tools(None).await.unwrap();
    let recorded_sum = client.call_tool(add()).await.unwrap();
    client.cancel().await.ok();
    wait_for_row(
        h.db.pool(),
        "the session to be closed",
        "SELECT EXISTS(SELECT 1 FROM sessions WHERE ended_at IS NOT NULL)",
    )
    .await;
    let session: String = sqlx::query_scalar("SELECT id FROM sessions")
        .fetch_one(h.db.pool())
        .await
        .unwrap();
    mock::create(&h.db, &session, "My \"Shop\"").await.unwrap();
    // Without a definition there is no server that could be started.
    let registry = Registry::new(h.db.clone());
    let server = registry.list().await.unwrap().remove(0);
    registry.delete(&server.id).await.unwrap();
    h.sink.messages.lock().unwrap().clear();

    let client = client_of(["--mock", "my \"shop\""]).await;
    let tools = client.list_tools(None).await.unwrap();
    let sum = client.call_tool(add()).await.unwrap();
    client.list_prompts(None).await.unwrap_err();
    client.cancel().await.ok();

    assert_eq!(tools, recorded_tools);
    assert_eq!(sum, recorded_sum);
    wait_for_row(
        h.db.pool(),
        "the session of the mock to be closed",
        "SELECT EXISTS(SELECT 1 FROM sessions WHERE origin = 'mock' AND ended_at IS NOT NULL)",
    )
    .await;
    let sessions = session_file::sessions(&h.db, None).await.unwrap();
    assert_eq!(
        sessions
            .iter()
            .map(|s| s.server_name.as_str())
            .collect::<Vec<_>>(),
        ["My \"Shop\""],
        "one session, named after the mock"
    );
    let live = h.sink.messages.lock().unwrap();
    assert!(live.iter().all(|m| m.session_id == sessions[0].id));
    let requests: Vec<_> = live
        .iter()
        .filter(|m| m.direction == Direction::Out && m.jsonrpc_id.is_some())
        .map(|m| (m.method.as_deref().unwrap(), m.mark))
        .collect();
    assert_eq!(
        requests,
        [
            ("initialize", None),
            ("tools/list", None),
            ("tools/call", None),
            ("prompts/list", Some(MessageMark::NoMatch)),
        ]
    );
    let answers = live.iter().filter(|m| m.direction == Direction::In).count();
    assert_eq!(answers, 4);
}

#[tokio::test]
async fn a_mock_answers_over_stdio_without_a_session_to_record_into() {
    let h = harness().await;
    sqlx::raw_sql(
        "INSERT INTO mocks (id, name, name_key, created_at) VALUES ('m', 'm', 'm', 1);
         CREATE TRIGGER full BEFORE INSERT ON sessions BEGIN SELECT RAISE(ABORT, 'full'); END;",
    )
    .execute(h.db.pool())
    .await
    .unwrap();
    let info = read_discovery(&h.discovery);
    let stream = TcpStream::connect(("127.0.0.1", info.port)).await.unwrap();
    let (read, mut write) = stream.into_split();
    let hello = serde_json::json!({"token": info.token, "mock": "m"});
    let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
    write
        .write_all(format!("{hello}\n{ping}\n{ping}\n").as_bytes())
        .await
        .unwrap();
    write.shutdown().await.unwrap();

    let mut output = String::new();
    BufReader::new(read)
        .read_to_string(&mut output)
        .await
        .unwrap();
    assert_eq!(output.lines().count(), 3, "{output}");
}

/// A client of a mock over one connection, as the proxy program makes it.
struct MockClient {
    lines: Lines<BufReader<OwnedReadHalf>>,
    write: OwnedWriteHalf,
}

impl MockClient {
    async fn connect(discovery: &Path, mock: &str) -> Self {
        let info = read_discovery(discovery);
        let stream = TcpStream::connect(("127.0.0.1", info.port)).await.unwrap();
        let (read, write) = stream.into_split();
        let mut client = Self {
            lines: BufReader::new(read).lines(),
            write,
        };
        let hello = serde_json::json!({"token": info.token, "mock": mock});
        client.exchange(&hello).await;
        client
    }

    /// Sends a line and returns the next one.
    async fn exchange(&mut self, message: &serde_json::Value) -> String {
        let line = format!("{message}\n");
        self.write.write_all(line.as_bytes()).await.unwrap();
        self.lines.next_line().await.unwrap().unwrap()
    }

    /// The response to a `tools/call` with these params.
    async fn call(&mut self, params: &serde_json::Value) -> serde_json::Value {
        let request = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": params});
        serde_json::from_str(&self.exchange(&request).await).unwrap()
    }
}

#[tokio::test]
async fn a_changed_option_applies_to_the_next_request_of_a_connected_client() {
    let h = harness().await;
    sqlx::raw_sql(
        r#"INSERT INTO mocks (id, name, name_key, created_at) VALUES ('m', 'm', 'm', 1);
        INSERT INTO mock_responses (mock_id, position, method, params, result, duration_ms)
        VALUES ('m', 0, 'tools/call', '{"name":"add"}', '{"sum":3}', 0);"#,
    )
    .execute(h.db.pool())
    .await
    .unwrap();
    let mut client = MockClient::connect(&h.discovery, "m").await;
    let params = serde_json::json!({"name": "add", "arguments": {"a": 1}});
    let mut ask = async || client.call(&params).await;
    let set = |unmatched| {
        let options = MockOptions {
            unmatched,
            latency: false,
        };
        mock::set_options(&h.db, "m", options)
    };

    assert_eq!(ask().await["error"]["code"], -32602);
    set(Unmatched::FirstResponse).await.unwrap();
    assert_eq!(ask().await["result"]["sum"], 3);
    set(Unmatched::Error).await.unwrap();
    assert_eq!(ask().await["error"]["code"], -32602);

    wait_for_row(
        h.db.pool(),
        "the exchanges to be stored",
        "SELECT COUNT(*) = 6 FROM messages",
    )
    .await;
    let stored = query_messages(&h.db, &MessageFilter::default())
        .await
        .unwrap();
    let marks: Vec<_> = stored
        .iter()
        .filter(|m| m.direction == Direction::Out)
        .map(|m| m.mark)
        .collect();
    assert_eq!(
        marks,
        [
            Some(MessageMark::NoMatch),
            Some(MessageMark::NoMatchFallback),
            Some(MessageMark::NoMatch)
        ]
    );
}

#[tokio::test]
async fn an_edited_and_a_deleted_entry_apply_to_the_next_request_of_a_connected_client() {
    let h = harness().await;
    sqlx::raw_sql(
        r#"INSERT INTO mocks (id, name, name_key, created_at) VALUES ('m', 'm', 'm', 1);
        INSERT INTO mock_responses (mock_id, position, method, params, result, duration_ms)
        VALUES ('m', 0, 'tools/call', '{"name":"add"}', '{"sum":3}', 0),
               ('m', 1, 'tools/call', '{"name":"other"}', '{}', 0);"#,
    )
    .execute(h.db.pool())
    .await
    .unwrap();
    let mut client = MockClient::connect(&h.discovery, "m").await;
    let add = serde_json::json!({"name": "add"});
    assert_eq!(client.call(&add).await["result"]["sum"], 3);

    let edit = MockPayloads {
        params: add.to_string(),
        response: r#"{"result": {"sum": 4}}"#.into(),
    };
    entries::save(&h.db, "m", 0, &edit).await.unwrap();
    assert_eq!(client.call(&add).await["result"]["sum"], 4);

    entries::remove(&h.db, "m", 0).await.unwrap();
    assert_eq!(client.call(&add).await["error"]["code"], -32602);
}

#[tokio::test]
async fn the_proxy_program_refuses_an_unknown_mock_and_an_unclear_target() {
    let h = harness().await;
    for (args, message) in [
        (vec!["--mock", "No such"], "no mock named \"No such\""),
        (
            vec!["--mock", "a", "--server", "Reference"],
            "--server and --mock cannot be used together",
        ),
        (vec![], "--server <id-or-name> or --mock <name> is required"),
    ] {
        let output = command(proxy_binary())
            .args(args)
            .arg("--discovery")
            .arg(&h.discovery)
            .output()
            .await
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains(message), "{stderr}");
    }
}

#[tokio::test]
async fn the_help_of_the_proxy_program_names_both_targets() {
    let output = command(proxy_binary())
        .arg("--help")
        .output()
        .await
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8_lossy(&output.stderr);
    assert!(help.contains("--server <id-or-name>"), "{help}");
    assert!(help.contains("--mock <name>"), "{help}");
}

#[tokio::test]
async fn the_proxy_program_explains_when_the_app_is_not_running() {
    let dir = tempfile::tempdir().unwrap();
    let output = command(proxy_binary())
        .args(["--server", "x", "--discovery"])
        .arg(dir.path().join("proxy.json"))
        .output()
        .await
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("does not seem to be running"), "{stderr}");
    let mut sink = Vec::new();
    let _ = tokio::io::empty().read_to_end(&mut sink).await;
}
