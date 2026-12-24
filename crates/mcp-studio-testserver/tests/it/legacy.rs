//! `--legacy`: a server from before `server/discover`, in each of its modes.

use std::{process::Stdio, time::Duration};

use serde_json::{json, Value};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdout, Command},
    time::timeout,
};

const METHOD_NOT_FOUND: i64 = -32601;

/// Starts the server program; it ends when the returned `Child` is dropped.
fn start(args: &[&str]) -> (Child, Lines<BufReader<ChildStdout>>) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_mcp-studio-testserver"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("start the test server");
    let lines = BufReader::new(child.stdout.take().expect("stdout")).lines();
    (child, lines)
}

async fn line(lines: &mut Lines<BufReader<ChildStdout>>) -> String {
    timeout(Duration::from_secs(30), lines.next_line())
        .await
        .expect("the server to print a line")
        .expect("read")
        .expect("a line")
}

fn discover() -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": {"_meta": {
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
        "io.modelcontextprotocol/clientCapabilities": {},
    }}})
}

fn initialize() -> Value {
    json!({"jsonrpc": "2.0", "id": 2, "method": "initialize", "params": {
        "protocolVersion": "2025-11-25",
        "capabilities": {},
        "clientInfo": {"name": "test", "version": "1"},
    }})
}

fn assert_initialized(response: &Value) {
    assert_eq!(
        response["result"]["protocolVersion"], "2025-11-25",
        "{response}"
    );
}

#[tokio::test]
async fn over_stdio_discover_is_unknown_and_initialize_works() {
    let (mut child, mut lines) = start(&["--legacy"]);
    let mut stdin = child.stdin.take().expect("stdin");
    let mut answers = Vec::new();
    for request in [discover(), initialize()] {
        stdin
            .write_all(format!("{request}\n").as_bytes())
            .await
            .expect("write");
        answers.push(serde_json::from_str::<Value>(&line(&mut lines).await).expect("json"));
    }
    assert_eq!(
        answers[0]["error"]["code"], METHOD_NOT_FOUND,
        "{}",
        answers[0]
    );
    assert_initialized(&answers[1]);
}

/// Posts a message to the MCP endpoint and returns the answer, from JSON or from an event stream.
async fn post(url: &str, token: Option<&str>, message: &Value) -> Value {
    let mut request = reqwest::Client::new()
        .post(url)
        .timeout(Duration::from_secs(30))
        .header("accept", "application/json, text/event-stream")
        .json(message);
    if message["method"] == "server/discover" {
        request = request
            .header("mcp-protocol-version", "2026-07-28")
            .header("mcp-method", "server/discover");
    }
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let body = request
        .send()
        .await
        .expect("send")
        .text()
        .await
        .expect("body");
    std::iter::once(body.as_str())
        .chain(body.lines().filter_map(|l| l.strip_prefix("data:")))
        .find_map(|text| serde_json::from_str(text.trim()).ok())
        .unwrap_or_else(|| panic!("no JSON in {body:?}"))
}

async fn url(lines: &mut Lines<BufReader<ChildStdout>>) -> String {
    let printed = line(lines).await;
    printed
        .strip_prefix("listening on ")
        .expect("the address")
        .to_owned()
}

#[tokio::test]
async fn over_http_discover_is_unknown_and_initialize_works() {
    let (_child, mut lines) = start(&["--http", "0", "--legacy"]);
    let url = url(&mut lines).await;
    let response = post(&url, None, &discover()).await;
    assert_eq!(response["error"]["code"], METHOD_NOT_FOUND, "{response}");
    assert_initialized(&post(&url, None, &initialize()).await);
}

#[tokio::test]
async fn behind_oauth_discover_is_unknown_and_initialize_works() {
    let (_child, mut lines) = start(&["--oauth", "0", "--legacy"]);
    let url = url(&mut lines).await;
    let issue = url.replace("/mcp", "/_issue");
    let issued: Value = reqwest::Client::new()
        .post(issue)
        .send()
        .await
        .expect("issue")
        .json()
        .await
        .expect("json");
    let token = issued["token"].as_str();
    let response = post(&url, token, &discover()).await;
    assert_eq!(response["error"]["code"], METHOD_NOT_FOUND, "{response}");
    assert_initialized(&post(&url, token, &initialize()).await);
}
