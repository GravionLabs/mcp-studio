//! Proxy mode end to end: a real MCP client talks to the reference server through MCP Studio.

use crate::support::{command, proxy_binary, server_command, wait_for_row};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use mcp_studio_core::{
    db::Db,
    environments::Environments,
    events::CollectingSink,
    mock,
    proxy::{discovery_path, Discovery, ProxyService},
    registry::{Registry, ServerInput, TransportKind},
    secrets::{MemoryStore, SecretStore},
};
use rmcp::{
    model::{CallToolRequestParams, ClientConfig},
    transport::{ConfigureCommandExt, TokioChildProcess},
    ServiceExt,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
};

struct Harness {
    db: Db,
    proxy: ProxyService,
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
    let proxy = ProxyService::start(
        db.clone(),
        registry,
        Environments::new(db.clone()),
        Arc::new(MemoryStore::default()) as Arc<dyn SecretStore>,
        Arc::new(CollectingSink::default()),
        &discovery,
    )
    .await
    .unwrap();
    Harness {
        db,
        proxy,
        discovery,
        server_name,
        _dir: dir,
    }
}

fn read_discovery(path: &PathBuf) -> Discovery {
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
    let sessions = || async {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM sessions")
            .fetch_one(h.db.pool())
            .await
            .unwrap()
    };
    let sessions_before = sessions().await;

    let client = client_of(["--mock", "my \"shop\""]).await;
    let tools = client.list_tools(None).await.unwrap();
    let sum = client.call_tool(add()).await.unwrap();
    client.cancel().await.ok();

    assert_eq!(tools, recorded_tools);
    assert_eq!(sum, recorded_sum);
    assert_eq!(sessions().await, sessions_before, "a mock records nothing");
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
