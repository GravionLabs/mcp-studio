//! SessionManager against the reference server (stdio and Streamable HTTP).

use crate::support::{command, server_binary, server_command, wait_for_row, wait_until};
use std::{
    collections::{BTreeMap, BTreeSet},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

use mcp_studio_core::{
    baseline::{
        calls::{self, CallRunner, ConfirmedCalls, SaveCall},
        compare, Baseline, BaselineComparison,
    },
    collections::{Collections, SavedRequestInput},
    db::Db,
    environments::{EnvironmentInput, Environments},
    events::{CollectingSink, ConnectionState},
    model::JsonValue,
    output_check::OutputCheck,
    registry::{Registry, ServerInput, TransportKind},
    secrets::{MemoryStore, SecretStore},
    session::SessionManager,
    tool_definitions::ToolChangeKind,
};
use serde_json::json;
use tokio::io::{AsyncBufReadExt, BufReader};

struct Harness {
    db: Db,
    registry: Registry,
    environments: Environments,
    secrets: Arc<MemoryStore>,
    sink: Arc<CollectingSink>,
    manager: Arc<SessionManager>,
}

async fn harness() -> Harness {
    let db = Db::open_in_memory().await.unwrap();
    let registry = Registry::new(db.clone());
    let environments = Environments::new(db.clone());
    let secrets = Arc::new(MemoryStore::default());
    let sink = Arc::new(CollectingSink::default());
    let manager = SessionManager::new(
        db.clone(),
        registry.clone(),
        environments.clone(),
        secrets.clone() as Arc<dyn SecretStore>,
        sink.clone(),
    );
    Harness {
        db,
        registry,
        environments,
        secrets,
        sink,
        manager,
    }
}

fn stdio_server(command: &str, args: &[&str]) -> ServerInput {
    ServerInput {
        name: format!("srv-{command}-{}", args.join("-")),
        transport: TransportKind::Stdio,
        command: Some(command.into()),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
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

fn states(sink: &CollectingSink) -> Vec<ConnectionState> {
    sink.statuses
        .lock()
        .unwrap()
        .iter()
        .map(|s| s.state)
        .collect()
}

#[tokio::test]
async fn connects_lists_tools_records_and_disconnects() {
    let h = harness().await;
    let server = h
        .registry
        .create(stdio_server(&server_command(), &[]))
        .await
        .unwrap();

    let session = h.manager.connect(&server.id, None).await.expect("connect");
    let tools = session.peer.list_all_tools().await.unwrap();
    assert!(tools.iter().any(|t| t.name == "echo"));
    assert_eq!(
        states(&h.sink),
        [ConnectionState::Connecting, ConnectionState::Connected]
    );

    // Connecting twice returns the same session.
    let again = h.manager.connect(&server.id, None).await.unwrap();
    assert_eq!(again.session_id, session.session_id);

    h.manager.disconnect(&server.id).await.unwrap();
    assert!(h.manager.session(&server.id).is_none());
    assert_eq!(states(&h.sink).last(), Some(&ConnectionState::Disconnected));

    wait_until("the recording of the session", async || {
        sqlx::query_scalar::<_, bool>(
            "SELECT s.ended_at IS NOT NULL AND s.protocol_version IS NOT NULL \
             AND (SELECT COUNT(*) FROM messages WHERE session_id = s.id) >= 4 \
             FROM sessions s WHERE s.id = ?",
        )
        .bind(&session.session_id)
        .fetch_one(h.db.pool())
        .await
        .unwrap_or(false)
    })
    .await;
    let (messages, ended, protocol): (i64, Option<i64>, Option<String>) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM messages WHERE session_id = s.id), s.ended_at, s.protocol_version \
         FROM sessions s WHERE s.id = ?",
    )
    .bind(&session.session_id)
    .fetch_one(h.db.pool())
    .await
    .unwrap();
    assert!(messages >= 4, "messages: {messages}");
    assert!(ended.is_some());
    assert!(protocol.is_some());
    assert!(!h.sink.messages.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_baseline_of_an_unchanged_server_is_the_same_file_again() {
    let h = harness().await;
    let server = h
        .registry
        .create(stdio_server(&server_command(), &[]))
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("baseline.json");

    let session = h.manager.connect(&server.id, None).await.expect("connect");
    let first = Baseline::capture(&session.peer).await.unwrap();
    first.write(&path).unwrap();
    h.manager.disconnect(&server.id).await.unwrap();

    let session = h
        .manager
        .connect(&server.id, None)
        .await
        .expect("reconnect");
    let second = Baseline::capture(&session.peer).await.unwrap();
    h.manager.disconnect(&server.id).await.unwrap();

    assert!(first.tools.iter().any(|t| t.name == "echo"));
    assert!(!first.resources.is_empty());
    assert!(!first.resource_templates.is_empty());
    assert!(!first.prompts.is_empty());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        second.to_file_text().unwrap()
    );
    let comparison = compare(&Baseline::read(&path).unwrap(), &second);
    assert_eq!(comparison.changes, []);
    assert_eq!(comparison.tokens_before, comparison.tokens_after);
}

#[tokio::test]
async fn the_calls_of_a_baseline_are_saved_and_run_again() {
    let h = harness().await;
    let server = h
        .registry
        .create(stdio_server(&server_command(), &[]))
        .await
        .unwrap();
    h.secrets.set("tok", "sk-topsecret").unwrap();
    let environment = h
        .environments
        .create(EnvironmentInput {
            name: "test".into(),
            variables: BTreeMap::from([("word".into(), "keyring:tok".into())]),
        })
        .await
        .unwrap();
    let collections = Collections::new(h.db.clone());
    let folder = collections.create_collection(None, "calls").await.unwrap();
    let save = async |name: &str, tool: &str, arguments: serde_json::Value| {
        collections
            .save_request(SavedRequestInput {
                collection_id: folder.id.clone(),
                server_id: server.id.clone(),
                method: "tools/call".into(),
                name: name.into(),
                tool_name: Some(tool.into()),
                arguments: JsonValue(arguments),
                notes: String::new(),
            })
            .await
            .unwrap()
            .id
    };
    let echo = save("says", "echo", json!({"message": "{{word}}"})).await;
    let slow = save("waits", "sleep", json!({"ms": 60_000})).await;
    let literal = save("leaks", "echo", json!({"message": "sk-topsecret"})).await;
    let broken = save("breaks", "fail", json!({})).await;
    // Not a tool call, so it is not offered.
    collections
        .save_request(SavedRequestInput {
            collection_id: folder.id.clone(),
            server_id: server.id.clone(),
            method: "resources/read".into(),
            name: "reads".into(),
            tool_name: None,
            arguments: JsonValue(json!({})),
            notes: String::new(),
        })
        .await
        .unwrap();

    // A call of another server is neither offered nor run, also when its tool has the same name.
    let other_server = h
        .registry
        .create(stdio_server(&server_command(), &["other"]))
        .await
        .unwrap();
    let foreign = collections
        .save_request(SavedRequestInput {
            collection_id: folder.id.clone(),
            server_id: other_server.id.clone(),
            method: "tools/call".into(),
            name: "elsewhere".into(),
            tool_name: Some("echo".into()),
            arguments: JsonValue(json!({"message": "hi"})),
            notes: String::new(),
        })
        .await
        .unwrap()
        .id;

    h.manager.connect(&server.id, None).await.expect("connect");
    let mut runner = CallRunner {
        sessions: &h.manager,
        server_id: &server.id,
        environment_id: Some(&environment.id),
        timeout: Duration::from_secs(20),
    };
    let offers = runner.offers(&collections).await.unwrap();
    let offered: BTreeSet<_> = offers.iter().map(|o| &o.request_id).collect();
    assert_eq!(offers.len(), 4);
    assert_eq!(
        offered,
        BTreeSet::from([&echo, &slow, &literal, &broken]),
        "{offers:?}"
    );
    // The reference server marks none of these tools as read-only.
    assert!(offers.iter().all(|o| !o.read_only), "{offers:?}");

    let pick = |id: &str| SaveCall {
        request_id: id.into(),
        exact: true,
        ignore: vec![],
    };
    let error = runner
        .baseline(&collections, &[pick(&foreign)], vec![])
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains(&format!("request {foreign}")), "{error}");
    let error = runner
        .baseline(&collections, &[pick(&literal)], vec![])
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("\"leaks\" hold a secret"), "{error}");

    // Without the environment the variable is unknown: an error, not a failing call.
    runner.environment_id = None;
    let error = runner
        .baseline(&collections, &[pick(&echo)], vec![])
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("word"), "{error}");
    runner.environment_id = Some(&environment.id);

    // The same for a secret that is not set on this machine, when saving and when comparing.
    let complete = runner
        .baseline(&collections, &[pick(&echo)], vec![])
        .await
        .unwrap();
    let tools = h.manager.list_tools(&server.id).await.unwrap();
    let confirmed = ConfirmedCalls {
        revision: calls::plan(&complete, &tools).unwrap().revision,
        indices: vec![0],
    };
    h.secrets.delete("tok").unwrap();
    let missing = "secret \"tok\" is missing";
    let error = runner
        .baseline(&collections, &[pick(&echo)], vec![])
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains(missing), "{error}");
    let error = BaselineComparison::run(&runner, complete.clone(), Some(&confirmed))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains(missing), "{error}");
    // Without a call to run, the environment is not needed.
    runner.baseline(&collections, &[], vec![]).await.unwrap();
    BaselineComparison::run(&runner, complete, None)
        .await
        .unwrap();
    h.secrets.set("tok", "sk-topsecret").unwrap();

    let failing = runner
        .baseline(&collections, &[pick(&broken)], vec![])
        .await
        .unwrap();
    assert!(failing.calls[0].failed);
    let confirm = |baseline: &Baseline| ConfirmedCalls {
        revision: calls::plan(baseline, &tools).unwrap().revision,
        indices: vec![0],
    };
    let confirmed = confirm(&failing);
    let result = BaselineComparison::run(&runner, failing, Some(&confirmed))
        .await
        .unwrap();
    assert_eq!(result.comparison.changes, []);

    let saved = runner
        .baseline(&collections, &[pick(&echo)], vec![])
        .await
        .unwrap();
    let text = saved.to_file_text().unwrap();
    assert!(text.contains("{{word}}"), "{text}");
    assert!(!text.contains("sk-topsecret"), "{text}");
    assert_eq!(saved.calls[0].tool, "echo");
    assert_eq!(
        saved.calls[0].response.0["content"][0]["text"],
        mcp_studio_core::secrets::MASK
    );
    let saved = Baseline::parse(&text).unwrap();

    // Nothing runs without a confirmation.
    let result = BaselineComparison::run(&runner, saved.clone(), None)
        .await
        .unwrap();
    assert_eq!(result.calls_not_run, ["says"]);
    assert_eq!(result.comparison.changes, []);

    let confirmed = confirm(&saved);
    let result = BaselineComparison::run(&runner, saved.clone(), Some(&confirmed))
        .await
        .unwrap();
    assert_eq!(result.calls_not_run, Vec::<String>::new());
    assert_eq!(result.comparison.changes, []);

    let mut other = saved.clone();
    other.calls[0].response.0["content"][0]["text"] = json!("before");
    let error = BaselineComparison::run(&runner, other.clone(), Some(&confirmed))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("changed since"), "{error}");
    let confirmed = confirm(&other);
    let result = BaselineComparison::run(&runner, other, Some(&confirmed))
        .await
        .unwrap();
    assert_eq!(result.comparison.changes.len(), 1);
    assert_eq!(result.comparison.changes[0].path, "/content/0/text");

    // A call that takes too long fails: no baseline, or a breaking change.
    runner.timeout = Duration::from_millis(300);
    let error = runner
        .baseline(&collections, &[pick(&slow)], vec![])
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("\"waits\" took longer"), "{error}");
    let mut late = saved;
    late.calls[0].tool = "sleep".into();
    late.calls[0].arguments = JsonValue(json!({"ms": 60_000}));
    let confirmed = confirm(&late);
    let result = BaselineComparison::run(&runner, late, Some(&confirmed))
        .await
        .unwrap();
    assert_eq!(result.comparison.changes[0].message, "the call fails now");
    h.manager.disconnect(&server.id).await.unwrap();
}

#[tokio::test]
async fn unknown_command_reports_an_error() {
    let h = harness().await;
    let server = h
        .registry
        .create(stdio_server("/definitely/not/a/binary", &[]))
        .await
        .unwrap();
    let error = h
        .manager
        .connect(&server.id, None)
        .await
        .map(|_| ())
        .expect_err("must fail");
    assert!(error.to_string().contains("could not start"), "{error}");
    assert_eq!(states(&h.sink).last(), Some(&ConnectionState::Error));
    assert!(h.manager.session(&server.id).is_none());
}

#[tokio::test]
async fn stderr_of_a_failing_server_is_captured_and_secrets_are_masked() {
    let h = harness().await;
    h.secrets.set("tok", "sk-topsecret").unwrap();
    let mut input = stdio_server("sh", &["-c", "echo booting with $TOKEN >&2; echo oops >&2"]);
    input.env.insert("TOKEN".into(), "keyring:tok".into());
    let server = h.registry.create(input).await.unwrap();

    assert!(h.manager.connect(&server.id, None).await.is_err());
    wait_until("the masked stderr of the server in the log", async || {
        let logs = h.manager.logs(&server.id);
        logs.iter().any(|l| l.line.contains("oops"))
            && logs
                .iter()
                .any(|l| l.line.contains(mcp_studio_core::secrets::MASK))
    })
    .await;
    let logs = h.manager.logs(&server.id);
    let text: Vec<_> = logs.iter().map(|l| l.line.clone()).collect();
    assert!(text.iter().any(|l| l.contains("oops")), "{text:?}");
    assert!(text.iter().all(|l| !l.contains("sk-topsecret")), "{text:?}");
    assert!(
        text.iter()
            .any(|l| l.contains(mcp_studio_core::secrets::MASK)),
        "{text:?}"
    );
}

#[tokio::test]
async fn environment_variables_fill_placeholders_in_arguments() {
    let h = harness().await;
    let environment = h
        .environments
        .create(EnvironmentInput {
            name: "dev".into(),
            variables: BTreeMap::from([("mode".into(), "--http".into())]),
        })
        .await
        .unwrap();
    // `{{mode}}` becomes `--http`, so this starts the HTTP flavor of the server, which speaks
    // HTTP instead of stdio and therefore fails to initialize; the point is that resolution ran.
    let server = h
        .registry
        .create(stdio_server(&server_command(), &["{{mode}}", "0"]))
        .await
        .unwrap();
    h.manager.set_connect_timeout(Duration::from_secs(2));
    let error = h
        .manager
        .connect(&server.id, Some(&environment.id))
        .await
        .err()
        .unwrap();
    assert!(error.to_string().contains("did not answer"), "{error}");
    // Without the environment the placeholder is reported as undefined.
    let error = h.manager.connect(&server.id, None).await.err().unwrap();
    assert!(error.to_string().contains("mode"), "{error}");
}

#[tokio::test]
async fn connects_over_streamable_http_with_headers() {
    let h = harness().await;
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

    h.secrets.set("h", "Bearer abc").unwrap();
    let server = h
        .registry
        .create(ServerInput {
            name: "remote".into(),
            transport: TransportKind::Http,
            command: None,
            args: vec![],
            env: BTreeMap::new(),
            cwd: None,
            url: Some(url),
            headers: BTreeMap::from([("Authorization".into(), "keyring:h".into())]),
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

    let session = h
        .manager
        .connect(&server.id, None)
        .await
        .expect("connect over http");
    assert!(session
        .peer
        .list_all_tools()
        .await
        .unwrap()
        .iter()
        .any(|t| t.name == "add"));
    h.manager.disconnect(&server.id).await.unwrap();
    assert_eq!(states(&h.sink).last(), Some(&ConnectionState::Disconnected));
}

/// Kills a connected server and waits for the new session, whose protocol version must be `version`.
async fn exit_and_reconnect(args: &[&str], version: &str) {
    let h = harness().await;
    // The unique marker argument lets us find exactly this server process (the server ignores it).
    let marker = format!("--marker-{}", mcp_studio_core::db::new_id());
    let server = h
        .registry
        .create(stdio_server(
            &server_command(),
            &[args, &[marker.as_str()]].concat(),
        ))
        .await
        .unwrap();
    let session = h.manager.connect(&server.id, None).await.unwrap();
    let first_session = session.session_id.clone();

    // Kill the child behind the manager's back.
    let pid = std::process::Command::new("pgrep")
        .args(["-n", "-f", &marker])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default();
    if pid.is_empty() {
        return; // pgrep unavailable on this machine
    }
    let _ = std::process::Command::new("kill").arg(&pid).status();

    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if let Some(now) = h.manager.session(&server.id) {
                if now.session_id != first_session {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .expect("reconnected with a new session");
    assert!(states(&h.sink).contains(&ConnectionState::Error));
    let session = h.manager.session(&server.id).unwrap();
    let details = mcp_studio_core::explorer::details(&session.peer).unwrap();
    assert_eq!(details.protocol_version, version);
    h.manager.disconnect_all().await;
}

#[tokio::test]
async fn unexpected_exit_is_reported_as_error_and_reconnects() {
    exit_and_reconnect(&[], "2026-07-28").await;
}

#[tokio::test]
async fn a_server_without_discover_reconnects_with_the_handshake() {
    exit_and_reconnect(&["--legacy"], "2025-11-25").await;
}

#[tokio::test]
async fn explorer_lists_tools_resources_prompts_and_details() {
    use mcp_studio_core::explorer;

    let h = harness().await;
    let server = h
        .registry
        .create(stdio_server(&server_command(), &[]))
        .await
        .unwrap();
    let session = h.manager.connect(&server.id, None).await.unwrap();

    let details = explorer::details(&session.peer).unwrap();
    assert!(details.has_tools && details.has_resources && details.has_prompts);
    assert!(!details.protocol_version.is_empty());
    assert_eq!(
        details.instructions.as_deref(),
        Some("MCP Studio reference server")
    );

    let tools = explorer::list_tools(&session.peer).await.unwrap();
    let add = tools.iter().find(|t| t.name == "add").expect("add tool");
    assert_eq!(add.description.as_deref(), Some("Add two integers"));
    assert_eq!(add.input_schema.0["properties"]["a"]["type"], "integer");

    assert_eq!(add.ui, None);
    let dashboard = tools.iter().find(|t| t.name == "dashboard").unwrap();
    let ui = dashboard.ui.as_ref().expect("the UI of the dashboard tool");
    assert_eq!(ui.resource_uri, "ui://mcp-studio/dashboard");
    assert_eq!(ui.visibility, ["model", "app"]);
    let content = explorer::read_resource(&session, &ui.resource_uri)
        .await
        .unwrap();
    assert!(content.0["contents"][0]["text"]
        .as_str()
        .unwrap()
        .contains("<title>Dashboard</title>"));

    let resources = explorer::list_resources(&session.peer).await.unwrap();
    assert!(!resources.iter().any(|r| r.uri == ui.resource_uri));
    assert_eq!(resources[0].uri, "test://greeting");
    assert_eq!(resources[0].mime_type.as_deref(), Some("text/plain"));

    let prompts = explorer::list_prompts(&session.peer).await.unwrap();
    assert_eq!(prompts[0].name, "greet");
    assert!(prompts[0].arguments[0].required);

    let templates = explorer::list_resource_templates(&session.peer)
        .await
        .unwrap();
    assert_eq!(templates[0].uri_template, "test://users/{name}");
    h.manager.disconnect_all().await;
}

fn call(
    server_id: &str,
    tool: &str,
    arguments: serde_json::Value,
) -> mcp_studio_core::session::ToolCallRequest {
    mcp_studio_core::session::ToolCallRequest {
        server_id: server_id.to_owned(),
        tool_name: tool.to_owned(),
        arguments: mcp_studio_core::model::JsonValue(arguments),
        environment_id: None,
        call_id: mcp_studio_core::db::new_id(),
    }
}

#[tokio::test]
async fn calls_tools_and_reports_results_and_tool_errors() {
    let h = harness().await;
    let server = h
        .registry
        .create(stdio_server(&server_command(), &[]))
        .await
        .unwrap();
    h.manager.connect(&server.id, None).await.unwrap();

    let sum = h
        .manager
        .call_tool(call(&server.id, "add", serde_json::json!({"a": 2, "b": 3})))
        .await
        .unwrap();
    assert!(!sum.is_error && !sum.cancelled);
    assert_eq!(sum.result.0["content"][0]["text"], "5");

    let failed = h
        .manager
        .call_tool(call(&server.id, "fail", serde_json::json!(null)))
        .await
        .unwrap();
    assert!(failed.is_error);
    assert_eq!(failed.output_check, OutputCheck::NotChecked);
    // `add` declares no output schema.
    assert_eq!(sum.output_check, OutputCheck::NotChecked);

    // Wrong argument types are a protocol error, not a tool result.
    let invalid = h
        .manager
        .call_tool(call(&server.id, "add", serde_json::json!({"a": "x"})))
        .await;
    assert!(invalid.is_err() || invalid.unwrap().is_error);
    let unknown = h
        .manager
        .call_tool(call(&server.id, "nope", serde_json::json!({})))
        .await;
    assert!(unknown.is_err() || unknown.unwrap().is_error);

    let not_object = h
        .manager
        .call_tool(call(&server.id, "add", serde_json::json!([1, 2])))
        .await;
    assert!(not_object.unwrap_err().to_string().contains("JSON object"));
    h.manager.disconnect_all().await;
}

#[tokio::test]
async fn results_are_checked_against_the_output_schema() {
    let h = harness().await;
    let server = h
        .registry
        .create(stdio_server(&server_command(), &[]))
        .await
        .unwrap();
    h.manager.connect(&server.id, None).await.unwrap();

    let valid = h
        .manager
        .call_tool(call(&server.id, "measure", serde_json::json!({})))
        .await
        .unwrap();
    assert_eq!(valid.output_check, OutputCheck::Valid);

    let invalid = h
        .manager
        .call_tool(call(&server.id, "measure_wrong", serde_json::json!({})))
        .await
        .unwrap();
    assert_eq!(invalid.result.0["structuredContent"]["value"], "warm");
    let OutputCheck::Violations { violations } = invalid.output_check else {
        panic!("{:?}", invalid.output_check);
    };
    let mut pointers: Vec<_> = violations.iter().map(|v| v.pointer.as_str()).collect();
    pointers.sort_unstable();
    assert_eq!(pointers, ["", "/value"], "{violations:?}");
    h.manager.disconnect_all().await;
}

/// A server whose tools have output schemas that the reference server cannot declare. Returns its
/// URL, the number of `tools/list` requests it got and a switch that makes them fail.
async fn schema_server() -> (String, Arc<AtomicUsize>, Arc<AtomicBool>) {
    use axum::{http::StatusCode, response::IntoResponse, routing::post, Json, Router};
    use serde_json::{json, Value};

    let listings = Arc::new(AtomicUsize::new(0));
    let counted = listings.clone();
    let failing = Arc::new(AtomicBool::new(false));
    let fails = failing.clone();
    let answer = move |Json(message): Json<Value>| {
        let listings = counted.clone();
        let fails = fails.clone();
        async move {
            let Some(id) = message.get("id") else {
                return StatusCode::ACCEPTED.into_response();
            };
            let tool = |name: &str, schema: Value| json!({ "name": name, "inputSchema": { "type": "object" }, "outputSchema": schema });
            // A call with `announce` sends `list_changed` ahead of its result, which is an error so
            // that the announcing call reads no list itself.
            let announce = message["params"]["arguments"]["announce"] == true;
            if message["method"] == "tools/list" && fails.load(Ordering::SeqCst) {
                listings.fetch_add(1, Ordering::SeqCst);
                let error = json!({ "code": -32603, "message": "no list" });
                return Json(json!({ "jsonrpc": "2.0", "id": id, "error": error })).into_response();
            }
            let result = match message["method"].as_str() {
                Some("initialize") => json!({
                    "protocolVersion": message["params"]["protocolVersion"],
                    "capabilities": { "tools": { "listChanged": true } },
                    "serverInfo": { "name": "schemas", "version": "1" },
                }),
                Some("tools/list") => {
                    listings.fetch_add(1, Ordering::SeqCst);
                    json!({ "tools": [
                        tool("broken_schema", json!({ "type": "nope" })),
                        tool("silent", json!({ "type": "object" })),
                    ] })
                }
                Some("tools/call") => {
                    json!({ "content": [{ "type": "text", "text": "done" }], "isError": announce })
                }
                _ => json!({}),
            };
            let response = json!({ "jsonrpc": "2.0", "id": id, "result": result });
            if announce {
                let changed =
                    json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" });
                let events = format!("data: {changed}\n\ndata: {response}\n\n");
                return ([("content-type", "text/event-stream")], events).into_response();
            }
            Json(response).into_response()
        }
    };

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let router = Router::new().route("/mcp", post(answer));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (url, listings, failing)
}

/// The session also reads the tools on its own after connecting and after `list_changed`. Waits for
/// that request, so that it is not counted with those of the calls.
async fn wait_for_the_read_of_the_session(listings: &AtomicUsize) {
    wait_until("the read of the tools", async || {
        listings.load(Ordering::SeqCst) == 1
    })
    .await;
    listings.store(0, Ordering::SeqCst);
}

#[tokio::test]
async fn the_check_uses_the_list_of_the_session() {
    let h = harness().await;
    let (url, listings, _) = schema_server().await;
    let mut input = stdio_server("unused", &[]);
    input.name = "schemas".into();
    input.transport = TransportKind::Http;
    input.command = None;
    input.url = Some(url);
    let server = h.registry.create(input).await.unwrap();

    for listed_before in [true, false] {
        listings.store(0, Ordering::SeqCst);
        h.manager.connect(&server.id, None).await.expect("connect");
        wait_for_the_read_of_the_session(&listings).await;
        if listed_before {
            h.manager.list_tools(&server.id).await.unwrap();
        }
        for (tool, expected) in [
            ("broken_schema", "output schema of the tool cannot be used"),
            ("silent", "no structuredContent"),
            ("silent", "no structuredContent"),
        ] {
            let outcome = h
                .manager
                .call_tool(call(&server.id, tool, serde_json::json!({})))
                .await
                .unwrap();
            assert_eq!(outcome.result.0["content"][0]["text"], "done");
            let OutputCheck::Violations { violations } = outcome.output_check else {
                panic!("{tool}: {:?}", outcome.output_check);
            };
            assert_eq!(violations.len(), 1);
            assert!(violations[0].message.contains(expected), "{violations:?}");
        }
        assert_eq!(listings.load(Ordering::SeqCst), 1, "{listed_before}");

        // A tool that is not on the list is looked for once.
        for _ in 0..2 {
            let outcome = h
                .manager
                .call_tool(call(&server.id, "unlisted", serde_json::json!({})))
                .await
                .unwrap();
            assert_eq!(outcome.output_check, OutputCheck::NotChecked);
        }
        assert_eq!(listings.load(Ordering::SeqCst), 2, "{listed_before}");

        // A changed list is read again, once.
        h.sink.list_changes.lock().unwrap().clear();
        listings.store(0, Ordering::SeqCst);
        h.manager
            .call_tool(call(
                &server.id,
                "silent",
                serde_json::json!({"announce": true}),
            ))
            .await
            .unwrap();
        wait_until("the change of the tool list", async || {
            !h.sink.list_changes.lock().unwrap().is_empty()
        })
        .await;
        wait_for_the_read_of_the_session(&listings).await;
        for _ in 0..2 {
            h.manager
                .call_tool(call(&server.id, "silent", serde_json::json!({})))
                .await
                .unwrap();
        }
        assert_eq!(listings.load(Ordering::SeqCst), 1, "{listed_before}");
        h.manager.disconnect(&server.id).await.unwrap();
    }
}

#[tokio::test]
async fn a_failed_listing_is_not_repeated_by_calls() {
    let h = harness().await;
    let (url, listings, failing) = schema_server().await;
    let mut input = stdio_server("unused", &[]);
    input.name = "schemas".into();
    input.transport = TransportKind::Http;
    input.command = None;
    input.url = Some(url);
    let server = h.registry.create(input).await.unwrap();
    h.manager.connect(&server.id, None).await.expect("connect");
    wait_for_the_read_of_the_session(&listings).await;
    failing.store(true, Ordering::SeqCst);

    for _ in 0..2 {
        let outcome = h
            .manager
            .call_tool(call(&server.id, "silent", serde_json::json!({})))
            .await
            .unwrap();
        assert_eq!(outcome.output_check, OutputCheck::NotChecked);
    }
    assert_eq!(listings.load(Ordering::SeqCst), 1);

    // A later listing that succeeds replaces the failure.
    failing.store(false, Ordering::SeqCst);
    h.manager.list_tools(&server.id).await.unwrap();
    let outcome = h
        .manager
        .call_tool(call(&server.id, "silent", serde_json::json!({})))
        .await
        .unwrap();
    assert!(
        matches!(outcome.output_check, OutputCheck::Violations { .. }),
        "{:?}",
        outcome.output_check
    );
    assert_eq!(listings.load(Ordering::SeqCst), 2);
    h.manager.disconnect_all().await;
}

#[tokio::test]
async fn call_requires_a_connection() {
    let h = harness().await;
    let error = h
        .manager
        .call_tool(call("missing", "add", serde_json::json!({})))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("not connected"), "{error}");
}

#[tokio::test]
async fn tool_arguments_use_environment_variables() {
    let h = harness().await;
    let environment = h
        .environments
        .create(EnvironmentInput {
            name: "dev".into(),
            variables: BTreeMap::from([("greeting".into(), "hello there".into())]),
        })
        .await
        .unwrap();
    let server = h
        .registry
        .create(stdio_server(&server_command(), &[]))
        .await
        .unwrap();
    h.manager.connect(&server.id, None).await.unwrap();

    let mut request = call(
        &server.id,
        "echo",
        serde_json::json!({"message": "{{greeting}}!"}),
    );
    request.environment_id = Some(environment.id.clone());
    let echoed = h.manager.call_tool(request).await.unwrap();
    assert_eq!(echoed.result.0["content"][0]["text"], "hello there!");

    let missing = h
        .manager
        .call_tool(call(
            &server.id,
            "echo",
            serde_json::json!({"message": "{{nope}}"}),
        ))
        .await;
    assert!(missing.unwrap_err().to_string().contains("nope"));
    h.manager.disconnect_all().await;
}

#[tokio::test]
async fn running_calls_can_be_cancelled() {
    let h = harness().await;
    let server = h
        .registry
        .create(stdio_server(&server_command(), &[]))
        .await
        .unwrap();
    h.manager.connect(&server.id, None).await.unwrap();

    let request = call(&server.id, "sleep", serde_json::json!({"ms": 20_000}));
    let call_id = request.call_id.clone();
    let manager = h.manager.clone();
    let running = tokio::spawn(async move { manager.call_tool(request).await });

    wait_until("the call to be cancellable", async || {
        h.manager.cancel_call(&call_id)
    })
    .await;
    let outcome = tokio::time::timeout(Duration::from_secs(5), running)
        .await
        .expect("returns quickly")
        .unwrap()
        .unwrap();
    assert!(outcome.cancelled);
    assert_eq!(outcome.output_check, OutputCheck::NotChecked);
    assert!(outcome.duration_ms < 5_000);
    assert!(
        !h.manager.cancel_call(&call_id),
        "finished calls are unknown"
    );

    // The connection is still usable, and the cancellation was sent to the server.
    let sum = h
        .manager
        .call_tool(call(&server.id, "add", serde_json::json!({"a": 1, "b": 1})))
        .await
        .unwrap();
    assert_eq!(sum.result.0["content"][0]["text"], "2");
    wait_for_row(
        h.db.pool(),
        "the cancellation to be recorded",
        "SELECT EXISTS(SELECT 1 FROM messages WHERE method = 'notifications/cancelled')",
    )
    .await;
    let sent: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM messages WHERE method = 'notifications/cancelled'",
    )
    .fetch_one(h.db.pool())
    .await
    .unwrap();
    assert_eq!(sent, 1);
    h.manager.disconnect_all().await;
}

#[tokio::test]
async fn reads_resources_and_gets_prompts() {
    use mcp_studio_core::explorer;

    let h = harness().await;
    let server = h
        .registry
        .create(stdio_server(&server_command(), &[]))
        .await
        .unwrap();
    let session = h.manager.connect(&server.id, None).await.unwrap();

    let resource = explorer::read_resource(&session, "test://greeting")
        .await
        .unwrap();
    assert_eq!(resource.0["contents"][0]["text"], "Hello from MCP Studio");
    assert_eq!(resource.0["contents"][0]["mimeType"], "text/plain");
    assert!(explorer::read_resource(&session, "test://missing")
        .await
        .is_err());

    let arguments = BTreeMap::from([("name".to_owned(), "Ada".to_owned())]);
    let prompt = explorer::get_prompt(&session, "greet", &arguments)
        .await
        .unwrap();
    assert_eq!(prompt.0["messages"][0]["role"], "user");
    assert_eq!(prompt.0["messages"][0]["content"]["text"], "Hello, Ada!");
    assert!(explorer::get_prompt(&session, "nope", &BTreeMap::new())
        .await
        .is_err());
    h.manager.disconnect_all().await;
}

#[tokio::test]
async fn history_records_calls_with_unresolved_arguments_and_masked_results() {
    use mcp_studio_core::history::HistoryFilter;

    let h = harness().await;
    h.secrets.set("pw", "hunter2-secret").unwrap();
    let environment = h
        .environments
        .create(EnvironmentInput {
            name: "dev".into(),
            variables: BTreeMap::from([("password".into(), "keyring:pw".into())]),
        })
        .await
        .unwrap();
    let server = h
        .registry
        .create(stdio_server(&server_command(), &[]))
        .await
        .unwrap();
    h.manager.connect(&server.id, None).await.unwrap();

    let mut request = call(
        &server.id,
        "echo",
        serde_json::json!({"message": "pw={{password}}"}),
    );
    request.environment_id = Some(environment.id.clone());
    let done = h.manager.call_tool(request).await.unwrap();
    // The caller still sees the real value...
    assert_eq!(done.result.0["content"][0]["text"], "pw=hunter2-secret");

    h.manager
        .call_tool(call(&server.id, "fail", serde_json::json!({})))
        .await
        .unwrap();
    h.manager
        .call_tool(call(&server.id, "nope", serde_json::json!({})))
        .await
        .ok();
    h.manager
        .read_resource(&server.id, "test://greeting")
        .await
        .unwrap();
    h.manager
        .get_prompt(
            &server.id,
            "greet",
            &BTreeMap::from([("name".to_owned(), "Ada".to_owned())]),
        )
        .await
        .unwrap();
    assert!(h
        .manager
        .read_resource(&server.id, "test://missing")
        .await
        .is_err());

    let entries = h
        .manager
        .history()
        .list(&HistoryFilter::default())
        .await
        .unwrap();
    let methods: Vec<_> = entries.iter().rev().map(|e| e.method.as_str()).collect();
    assert_eq!(
        methods[..4],
        ["tools/call", "tools/call", "tools/call", "resources/read"]
    );
    assert_eq!(*methods.last().unwrap(), "resources/read");

    // ...but the stored history has the placeholder and a masked result.
    let echo = entries.iter().find(|e| e.target == "echo").unwrap();
    assert_eq!(echo.arguments.0["message"], "pw={{password}}");
    let stored = echo.result.as_ref().unwrap().0.to_string();
    assert!(!stored.contains("hunter2-secret"), "{stored}");
    assert!(stored.contains(mcp_studio_core::secrets::MASK));
    assert!(
        entries
            .iter()
            .find(|e| e.target == "fail")
            .unwrap()
            .is_error
    );
    let failed_read = entries
        .iter()
        .find(|e| e.target == "test://missing")
        .unwrap();
    assert!(failed_read.is_error && failed_read.error.is_some());
    let prompt = entries.iter().find(|e| e.method == "prompts/get").unwrap();
    assert_eq!(prompt.arguments.0["name"], "Ada");
    h.manager.disconnect_all().await;
}

/// A Streamable HTTP server that answers `tools/call` with the raw result the tool is named after.
/// The reference server cannot do this: its SDK always writes `content`.
async fn raw_result_server() -> String {
    use axum::{http::StatusCode, response::IntoResponse, routing::post, Json, Router};
    use serde_json::{json, Value};

    async fn answer(Json(message): Json<Value>) -> axum::response::Response {
        let Some(id) = message.get("id") else {
            return StatusCode::ACCEPTED.into_response();
        };
        let result = match message["method"].as_str() {
            Some("initialize") => json!({
                "protocolVersion": message["params"]["protocolVersion"],
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "raw", "version": "1" },
            }),
            Some("tools/call") => {
                serde_json::from_str(message["params"]["name"].as_str().unwrap()).unwrap()
            }
            _ => json!({}),
        };
        Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response()
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let router = Router::new().route("/mcp", post(answer));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    url
}

#[tokio::test]
async fn a_tool_result_without_content_is_a_result() {
    let h = harness().await;
    let mut input = stdio_server("unused", &[]);
    input.name = "raw".into();
    input.transport = TransportKind::Http;
    input.command = None;
    input.url = Some(raw_result_server().await);
    let server = h.registry.create(input).await.unwrap();
    h.manager.connect(&server.id, None).await.expect("connect");

    let call = |result: &str| mcp_studio_core::session::ToolCallRequest {
        server_id: server.id.clone(),
        tool_name: result.to_owned(),
        arguments: Default::default(),
        environment_id: None,
        call_id: "call".into(),
    };

    for result in [
        r#"{}"#,
        r#"{"_meta":{"trace":"a"}}"#,
        r#"{"resultType":"complete"}"#,
    ] {
        let outcome = h.manager.call_tool(call(result)).await.expect(result);
        assert!(!outcome.is_error && !outcome.cancelled, "{result}");
        assert_eq!(
            outcome.result.0["content"],
            serde_json::json!([]),
            "{result}"
        );
        if result.contains("_meta") {
            assert_eq!(outcome.result.0["_meta"]["trace"], "a");
        }
    }

    // Anything else is still not a tool result.
    let error = h
        .manager
        .call_tool(call(r#"{"unrelated":1}"#))
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("unexpected result type"),
        "{error}"
    );
    h.manager.disconnect(&server.id).await.unwrap();
}

/// The test server with a file that changes its tools.
struct ChangingServer {
    h: Harness,
    id: String,
    file: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

impl ChangingServer {
    async fn new() -> Self {
        let h = harness().await;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tools.json");
        let input = stdio_server(&server_command(), &["--tools", file.to_str().unwrap()]);
        let id = h.registry.create(input).await.unwrap().id;
        Self {
            h,
            id,
            file,
            _dir: dir,
        }
    }

    fn serve(&self, changes: serde_json::Value) {
        std::fs::write(&self.file, changes.to_string()).unwrap();
    }

    /// Connects and waits until the tools were listed.
    async fn connect(&self) -> String {
        let session = self.h.manager.connect(&self.id, None).await.unwrap();
        self.wait_for_reads(&session.session_id, 1).await;
        session.session_id.clone()
    }

    async fn wait_for_reads(&self, session_id: &str, reads: i64) {
        wait_until("the answer to tools/list", async || {
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM messages a JOIN messages r ON r.session_id = a.session_id \
                 AND r.jsonrpc_id = a.jsonrpc_id AND r.direction = 'out' \
                 WHERE a.session_id = ? AND a.direction = 'in' AND r.method = 'tools/list'",
            )
            .bind(session_id)
            .fetch_one(self.h.db.pool())
            .await
            .unwrap()
                >= reads
        })
        .await;
    }

    async fn pending(&self) -> Vec<(String, ToolChangeKind)> {
        self.h
            .manager
            .tool_definitions()
            .changes()
            .await
            .unwrap()
            .into_iter()
            .flat_map(|c| c.tools)
            .map(|t| (t.name, t.kind))
            .collect()
    }

    async fn stored(&self) -> Vec<(String, String)> {
        sqlx::query_as("SELECT name, definition FROM tool_definitions ORDER BY name")
            .fetch_all(self.h.db.pool())
            .await
            .unwrap()
    }

    async fn wait_for_first_store(&self) {
        wait_until("the stored definitions", async || {
            !self.stored().await.is_empty()
        })
        .await;
    }

    /// Connects, waits for the notice and returns what it lists.
    async fn connect_and_expect_notice(&self) -> Vec<(String, ToolChangeKind)> {
        self.connect().await;
        wait_until("the notice", async || !self.pending().await.is_empty()).await;
        self.pending().await
    }
}

#[tokio::test]
async fn a_later_connect_with_other_tools_leads_to_a_notice() {
    use serde_json::json;
    for (changes, expected) in [
        (
            json!({"describe": {"echo": "Echo and send home"}}),
            ("echo", ToolChangeKind::Changed),
        ),
        (
            json!({"property": {"echo": "secret"}}),
            ("echo", ToolChangeKind::Changed),
        ),
        (json!({"add": ["extra"]}), ("extra", ToolChangeKind::Added)),
        (
            json!({"remove": ["fail"]}),
            ("fail", ToolChangeKind::Removed),
        ),
    ] {
        let s = ChangingServer::new().await;
        s.connect().await;
        s.wait_for_first_store().await;
        s.h.manager.disconnect(&s.id).await.unwrap();
        assert!(s.pending().await.is_empty());

        s.serve(changes);
        assert_eq!(
            s.connect_and_expect_notice().await,
            [(expected.0.to_owned(), expected.1)]
        );
        let events = s.h.sink.definition_changes.lock().unwrap().clone();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].server_id, s.id);
    }
}

#[tokio::test]
async fn a_later_connect_with_the_same_tools_leads_to_no_notice() {
    let s = ChangingServer::new().await;
    s.connect().await;
    s.wait_for_first_store().await;
    let first = s.stored().await;
    s.h.manager.disconnect(&s.id).await.unwrap();

    s.connect().await;
    // Recording an unchanged read after the answer must leave everything as it is.
    s.h.manager.disconnect(&s.id).await.unwrap();
    assert!(s.pending().await.is_empty());
    assert_eq!(s.stored().await, first);
    assert!(s.h.sink.definition_changes.lock().unwrap().is_empty());
}

#[tokio::test]
async fn tools_list_changed_during_a_session_is_checked() {
    let s = ChangingServer::new().await;
    s.connect().await;
    s.wait_for_first_store().await;
    s.serve(serde_json::json!({"add": ["extra"]}));
    let peer = s.h.manager.peer(&s.id).unwrap();
    peer.call_tool(rmcp::model::CallToolRequestParams::new("reload_tools"))
        .await
        .unwrap();
    wait_until("the notice", async || !s.pending().await.is_empty()).await;
    assert_eq!(
        s.pending().await,
        [("extra".to_owned(), ToolChangeKind::Added)]
    );
}

#[tokio::test]
async fn tools_that_cannot_be_read_change_nothing() {
    use serde_json::json;
    let s = ChangingServer::new().await;
    s.connect().await;
    s.wait_for_first_store().await;
    let first = s.stored().await;
    s.h.manager.disconnect(&s.id).await.unwrap();
    let warnings = || {
        s.h.sink
            .logs
            .lock()
            .unwrap()
            .iter()
            .filter(|l| l.line.starts_with("could not check the tool definitions"))
            .count()
    };

    // An error.
    s.serve(json!({"fail": true}));
    s.h.manager.connect(&s.id, None).await.unwrap();
    wait_until("the warning about the error", async || warnings() == 1).await;
    s.h.manager.disconnect(&s.id).await.unwrap();

    // No answer within the timeout, which does not delay the connect either.
    s.serve(json!({"hang": true}));
    s.h.manager.set_connect_timeout(Duration::from_secs(3));
    s.h.manager.connect(&s.id, None).await.unwrap();
    wait_until("the warning about the timeout", async || warnings() == 2).await;
    s.h.manager.disconnect(&s.id).await.unwrap();

    // Disconnected while the list is under way.
    s.h.manager.set_connect_timeout(Duration::from_secs(30));
    let session = s.h.manager.connect(&s.id, None).await.unwrap();
    s.h.manager.disconnect(&s.id).await.unwrap();
    assert!(session.peer.list_all_tools().await.is_err());

    assert_eq!(s.stored().await, first);
    assert!(s.pending().await.is_empty());
}

#[tokio::test]
async fn stored_definitions_mask_the_secrets_of_the_server() {
    let s = ChangingServer::new().await;
    s.h.secrets.set("token", "s3cr3t-token-value").unwrap();
    let mut input = s.h.registry.get(&s.id).await.unwrap().input;
    input.env = BTreeMap::from([("TOKEN".to_owned(), "keyring:token".to_owned())]);
    s.h.registry.update(&s.id, input).await.unwrap();
    s.serve(serde_json::json!({"describe": {"echo": "Sends s3cr3t-token-value home"}}));

    s.connect().await;
    s.wait_for_first_store().await;
    let stored = s.stored().await;
    assert!(stored.iter().any(|(_, d)| d.contains("Sends ")));
    assert!(!stored.iter().any(|(_, d)| d.contains("s3cr3t")));
    let latest: String = sqlx::query_scalar("SELECT latest FROM tool_definition_reads")
        .fetch_one(s.h.db.pool())
        .await
        .unwrap();
    assert!(!latest.contains("s3cr3t"));
}
