//! `sample`, `elicit` and `roots` for a 2026-07-28 client, compared with an older one.

#![allow(deprecated)]

use mcp_studio_testserver::TestServer;
use rmcp::{
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ClientCapabilities, ClientConfig,
        CreateMessageRequestParams, CreateMessageResult, ElicitRequestParams, ElicitResult,
        ElicitationAction, InputRequest, ListRootsResult, ProtocolVersion, Root, SamplingMessage,
    },
    service::{ClientLifecycleMode, ClientServiceExt, RequestContext, RunningService},
    ClientHandler, ErrorData, RoleClient, ServiceExt,
};
use serde_json::{json, Value};

#[derive(Clone)]
struct Client {
    action: ElicitationAction,
    roots: Vec<&'static str>,
}

fn capable() -> Client {
    Client {
        action: ElicitationAction::Accept,
        roots: vec!["file:///one", "file:///two"],
    }
}

impl ClientHandler for Client {
    fn get_info(&self) -> ClientConfig {
        let mut info = ClientConfig::default();
        info.capabilities = ClientCapabilities::builder()
            .enable_sampling()
            .enable_elicitation()
            .enable_roots()
            .build();
        info
    }

    async fn create_message(
        &self,
        params: CreateMessageRequestParams,
        _context: RequestContext<RoleClient>,
    ) -> Result<CreateMessageResult, ErrorData> {
        let asked = serde_json::to_value(&params).expect("params");
        let text = format!(
            "{} / {}",
            asked["systemPrompt"].as_str().unwrap_or_default(),
            asked["messages"][0]["content"]["text"]
                .as_str()
                .unwrap_or_default()
        );
        Ok(CreateMessageResult::new(
            SamplingMessage::assistant_text(text),
            "a-model".to_owned(),
        ))
    }

    async fn create_elicitation(
        &self,
        request: ElicitRequestParams,
        _context: RequestContext<RoleClient>,
    ) -> Result<ElicitResult, ErrorData> {
        let ElicitRequestParams::FormElicitationParams { message, .. } = request else {
            return Err(ErrorData::invalid_params("not a form", None));
        };
        let mut result = ElicitResult::new(self.action.clone());
        if self.action == ElicitationAction::Accept {
            result.content = Some(json!({ "answer": message }));
        }
        Ok(result)
    }

    async fn list_roots(
        &self,
        _context: RequestContext<RoleClient>,
    ) -> Result<ListRootsResult, ErrorData> {
        Ok(ListRootsResult::new(
            self.roots.iter().map(|uri| Root::new(*uri)).collect(),
        ))
    }
}

async fn connect(client: Client, version: ProtocolVersion) -> RunningService<RoleClient, Client> {
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        let server = TestServer::new().serve(server_io).await.expect("serve");
        server.waiting().await.expect("server");
    });
    let lifecycle = if version == ProtocolVersion::V_2026_07_28 {
        ClientLifecycleMode::Discover {
            preferred_versions: vec![version.clone()],
        }
    } else {
        ClientLifecycleMode::Initialize
    };
    let running = client
        .serve_with_lifecycle(client_io, lifecycle)
        .await
        .expect("connect");
    let negotiated = running
        .peer_info()
        .expect("server info")
        .protocol_version
        .clone();
    assert_eq!(
        negotiated == ProtocolVersion::V_2026_07_28,
        version == ProtocolVersion::V_2026_07_28
    );
    running
}

fn params(tool: &'static str) -> CallToolRequestParams {
    let arguments = match tool {
        "sample" => json!({ "prompt": "Say hi" }),
        "elicit" => json!({ "question": "Name?" }),
        _ => json!({}),
    };
    CallToolRequestParams::new(tool).with_arguments(arguments.as_object().cloned().expect("object"))
}

fn text(result: &CallToolResult) -> String {
    serde_json::to_value(&result.content).expect("content")[0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// Calls the tool as both kinds of client: (2026-07-28, older).
async fn both(client: Client, tool: &'static str) -> (CallToolResult, CallToolResult) {
    let new = connect(client.clone(), ProtocolVersion::V_2026_07_28).await;
    let old = connect(client, ProtocolVersion::V_2025_11_25).await;
    (
        new.call_tool(params(tool)).await.expect("2026-07-28 call"),
        old.call_tool(params(tool)).await.expect("legacy call"),
    )
}

async fn assert_same(client: Client, tool: &'static str, expected: &str) {
    let (new, old) = both(client, tool).await;
    assert_eq!(text(&old), expected);
    assert_eq!(new.content, old.content);
    assert_eq!(new.is_error, old.is_error);
}

#[tokio::test]
async fn a_2026_07_28_client_gets_the_results_of_a_legacy_client() {
    assert_same(
        capable(),
        "sample",
        "a-model said: You answer briefly. / Say hi",
    )
    .await;
    assert_same(capable(), "elicit", r#"accept: {"answer":"Name?"}"#).await;
    assert_same(capable(), "roots", "file:///one\nfile:///two").await;
}

#[tokio::test]
async fn declined_cancelled_and_empty_answers_are_the_same_too() {
    for (action, expected) in [
        (ElicitationAction::Decline, "decline"),
        (ElicitationAction::Cancel, "cancel"),
    ] {
        let client = Client {
            action,
            ..capable()
        };
        assert_same(client, "elicit", expected).await;
    }
    let client = Client {
        roots: vec![],
        ..capable()
    };
    assert_same(client, "roots", "").await;
}

#[tokio::test]
async fn a_2026_07_28_client_is_asked_in_the_result_until_it_answers() {
    let client = connect(capable(), ProtocolVersion::V_2026_07_28).await;
    for tool in ["sample", "elicit", "roots"] {
        let unrelated = [("other".to_owned(), json!({}))].into();
        for responses in [None, Some(unrelated)] {
            let mut params = params(tool);
            params.input_responses = responses;
            let response = client.call_tool_once(params).await.expect("call");
            let CallToolResponse::InputRequired(required) = response else {
                panic!("{tool}: {response:?}");
            };
            let requests: Vec<InputRequest> = required
                .input_requests
                .expect("requests")
                .into_values()
                .collect();
            assert!(
                matches!(
                    (tool, requests.as_slice()),
                    ("sample", [InputRequest::CreateMessage(_)])
                        | ("elicit", [InputRequest::Elicitation(_)])
                        | ("roots", [InputRequest::ListRoots(_)])
                ),
                "{tool}: {requests:?}"
            );
        }
    }
}

#[tokio::test]
async fn a_malformed_answer_is_a_tool_error() {
    let client = connect(capable(), ProtocolVersion::V_2026_07_28).await;
    for (tool, prefix) in [
        ("sample", "sampling failed: "),
        ("elicit", "elicitation failed: "),
        ("roots", "roots failed: "),
    ] {
        let mut params = params(tool);
        params.input_responses = Some([("input".to_owned(), Value::from(1))].into());
        let response = client.call_tool_once(params).await.expect("call");
        let CallToolResponse::Complete(result) = response else {
            panic!("{tool}: {response:?}");
        };
        assert_eq!(result.is_error, Some(true));
        assert!(text(&result).starts_with(prefix), "{}", text(&result));
        assert!(text(&result).contains("invalid type"), "{}", text(&result));
    }
}
