//! Input requests of 2026-07-28 servers: `tools/call`, `prompts/get` and `resources/read` against
//! the test server.

use crate::support::{server_command, wait_for_row, wait_until};
use std::{collections::BTreeMap, sync::Arc};

use mcp_studio_core::{
    client_requests::{ClientAnswer, ClientRequest, ClientRequestKind},
    db::{new_id, Db, DbResult},
    environments::Environments,
    events::CollectingSink,
    explorer,
    history::HistoryFilter,
    model::JsonValue,
    registry::{Registry, ServerInput, TransportKind},
    secrets::{MemoryStore, SecretStore},
    session::{LiveSession, SessionManager, ToolCallRequest, ToolCallResult},
};
use serde_json::json;
use tokio::task::JoinHandle;

const ROOT: &str = if cfg!(windows) {
    "file:///C:/work/app"
} else {
    "file:///work/app"
};

struct Harness {
    db: Db,
    sink: Arc<CollectingSink>,
    manager: Arc<SessionManager>,
    session: Arc<LiveSession>,
}

/// A connection to the test server, which negotiates 2026-07-28.
async fn connected() -> Harness {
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
    let server = registry
        .create(ServerInput {
            name: "test".into(),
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
            roots: vec![ROOT.into()],
            protocol_version: None,
        })
        .await
        .unwrap();
    let session = manager.connect(&server.id, None).await.unwrap();
    let details = explorer::details(&session.peer).unwrap();
    assert_eq!(details.protocol_version, "2026-07-28");
    Harness {
        db,
        sink,
        manager,
        session,
    }
}

impl Harness {
    fn call(
        &self,
        call_id: &str,
        tool: &str,
        arguments: serde_json::Value,
    ) -> JoinHandle<DbResult<ToolCallResult>> {
        let manager = self.manager.clone();
        let request = ToolCallRequest {
            server_id: self.session.server_id.clone(),
            tool_name: tool.into(),
            arguments: JsonValue(arguments),
            environment_id: None,
            call_id: call_id.into(),
        };
        tokio::spawn(async move { manager.call_tool(request).await })
    }

    /// Waits until `count` questions wait for the user.
    async fn questions(&self, count: usize) -> Vec<ClientRequest> {
        wait_until("the server to ask", async || {
            self.manager.requests().pending(None).len() == count
        })
        .await;
        self.manager.requests().pending(None)
    }

    fn answer(&self, request: &ClientRequest, answer: ClientAnswer) {
        self.manager
            .requests()
            .answer(&request.id, answer)
            .expect("answer");
    }

    fn asked(&self) -> usize {
        self.sink.client_requests.lock().unwrap().len()
    }

    fn assert_nothing_waits(&self) {
        assert!(self.manager.requests().pending(None).is_empty());
        assert_eq!(
            self.sink.client_requests_done.lock().unwrap().len(),
            self.asked()
        );
    }

    /// Waits until the number of recorded requests of `method` is `expected`, after a later request
    /// was recorded, so that no further one is still on its way.
    async fn assert_rounds(&self, method: &str, expected: i64) {
        self.call(&new_id(), "echo", json!({"text": "after"}))
            .await
            .unwrap()
            .unwrap();
        wait_for_row(
            self.db.pool(),
            "the later call to be recorded",
            "SELECT EXISTS(SELECT 1 FROM messages WHERE direction = 'out' AND payload LIKE '%\"after\"%')",
        )
        .await;
        let sent: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM messages WHERE direction = 'out' AND method = ? \
             AND payload NOT LIKE '%\"after\"%'",
        )
        .bind(method)
        .fetch_one(self.db.pool())
        .await
        .unwrap();
        assert_eq!(sent, expected, "{method}");
    }
}

fn text(result: &ToolCallResult) -> &str {
    result.result.0["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
}

fn accept(answer: &str) -> ClientAnswer {
    ClientAnswer::Accept {
        content: JsonValue(json!({ "answer": answer })),
    }
}

fn respond(text: &str) -> ClientAnswer {
    ClientAnswer::Respond {
        text: text.into(),
        model: None,
    }
}

#[tokio::test]
async fn sample_elicit_and_roots_return_their_results_after_one_question_each() {
    let h = connected().await;

    let call = h.call("c1", "sample", json!({"prompt": "Say hi"}));
    let request = h.questions(1).await.remove(0);
    assert_eq!(request.kind, ClientRequestKind::Sampling);
    assert_eq!(request.params.0["messages"][0]["content"]["text"], "Say hi");
    h.answer(&request, respond("hi there"));
    let result = call.await.unwrap().unwrap();
    assert_eq!(text(&result), "mcp-studio-manual said: hi there");
    assert_eq!(result.call_id, "c1");
    assert_eq!(h.asked(), 1);

    let call = h.call("c2", "elicit", json!({"question": "Your name?"}));
    let request = h.questions(1).await.remove(0);
    assert_eq!(request.kind, ClientRequestKind::Elicitation);
    assert_eq!(request.params.0["message"], "Your name?");
    h.answer(&request, accept("Ada"));
    let result = call.await.unwrap().unwrap();
    assert_eq!(text(&result), r#"accept: {"answer":"Ada"}"#);
    assert_eq!(h.asked(), 2);

    let result = h.call("c3", "roots", json!({})).await.unwrap().unwrap();
    assert_eq!(text(&result), ROOT);
    assert_eq!(h.asked(), 2);
    h.assert_nothing_waits();

    // Two rounds per call, and one history entry per call.
    h.assert_rounds("tools/call", 6).await;
    let history = h
        .manager
        .history()
        .list(&HistoryFilter::default())
        .await
        .unwrap();
    assert_eq!(history.len(), 4, "three calls and the echo");
    h.manager.disconnect_all().await;
}

#[tokio::test]
async fn a_refused_question_ends_the_call_without_another_round() {
    let h = connected().await;
    for (tool, arguments, answer, message) in [
        (
            "elicit",
            json!({"question": "?"}),
            ClientAnswer::Decline,
            "User declined the elicitation request",
        ),
        (
            "elicit",
            json!({"question": "?"}),
            ClientAnswer::Cancel,
            "User cancelled the elicitation request",
        ),
        (
            "sample",
            json!({"prompt": "x"}),
            ClientAnswer::Reject,
            "User rejected sampling request",
        ),
    ] {
        let call = h.call("c", tool, arguments);
        let request = h.questions(1).await.remove(0);
        h.answer(&request, answer);
        let error = call.await.unwrap().unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
        h.assert_nothing_waits();
    }
    h.assert_rounds("tools/call", 3).await;
    h.manager.disconnect_all().await;
}

#[tokio::test]
async fn cancelling_a_call_closes_its_open_question() {
    let h = connected().await;
    let call = h.call("c", "elicit", json!({"question": "?"}));
    let request = h.questions(1).await.remove(0);
    assert!(h.manager.cancel_call("c"));
    let result = call.await.unwrap().unwrap();
    assert!(result.cancelled);
    h.assert_nothing_waits();
    assert!(h
        .manager
        .requests()
        .answer(&request.id, accept("late"))
        .is_err());
    assert!(!h.manager.cancel_call("c"), "finished calls are unknown");
    h.assert_rounds("tools/call", 1).await;
    h.manager.disconnect_all().await;
}

#[tokio::test]
async fn a_disconnect_ends_a_call_that_waits_for_the_user() {
    let h = connected().await;
    let call = h.call("c", "elicit", json!({"question": "?"}));
    h.questions(1).await;
    h.manager.disconnect(&h.session.server_id).await.unwrap();
    let error = call.await.unwrap().unwrap_err().to_string();
    assert!(error.contains("the server disconnected"), "{error}");
    h.assert_nothing_waits();
}

#[tokio::test]
async fn two_calls_keep_their_own_answers() {
    let h = connected().await;
    let first = h.call("first", "elicit", json!({"question": "first?"}));
    let second = h.call("second", "elicit", json!({"question": "second?"}));
    let mut requests = h.questions(2).await;
    requests.sort_by_key(|r| r.params.0["message"] != "second?");
    for request in &requests {
        let message = request.params.0["message"].as_str().unwrap();
        h.answer(request, accept(message));
    }
    let first = first.await.unwrap().unwrap();
    let second = second.await.unwrap().unwrap();
    assert_eq!(text(&first), r#"accept: {"answer":"first?"}"#);
    assert_eq!(text(&second), r#"accept: {"answer":"second?"}"#);
    h.manager.disconnect_all().await;
}

#[tokio::test]
async fn a_server_that_keeps_asking_is_stopped() {
    let h = connected().await;
    let limit = "the server still asks for input after 10 rounds";

    let error = h.call("c", "insist", json!({})).await.unwrap().unwrap_err();
    assert!(error.to_string().contains(limit), "{error}");
    let error = explorer::read_resource(&h.session, "test://insist")
        .await
        .unwrap_err();
    assert!(error.to_string().contains(limit), "{error}");

    h.assert_rounds("tools/call", 10).await;
    h.assert_rounds("resources/read", 10).await;
    h.manager.disconnect_all().await;
}

#[tokio::test]
async fn a_prompt_asks_one_question_after_the_other() {
    let h = connected().await;
    let prompt = {
        let session = h.session.clone();
        tokio::spawn(
            async move { explorer::get_prompt(&session, "interview", &BTreeMap::new()).await },
        )
    };
    let request = h.questions(1).await.remove(0);
    h.answer(&request, accept("Ada"));
    let prompt = prompt.await.unwrap().unwrap();
    assert_eq!(
        prompt.0["messages"][0]["content"]["text"],
        "Hello, Ada! 1 root(s)."
    );
    assert_eq!(h.asked(), 1);
    h.assert_rounds("prompts/get", 2).await;
    h.manager.disconnect_all().await;
}

#[tokio::test]
async fn a_declined_question_of_a_prompt_is_an_error() {
    let h = connected().await;
    let prompt = {
        let (manager, id) = (h.manager.clone(), h.session.server_id.clone());
        tokio::spawn(async move { manager.get_prompt(&id, "interview", &BTreeMap::new()).await })
    };
    let request = h.questions(1).await.remove(0);
    h.answer(&request, ClientAnswer::Decline);
    let error = prompt.await.unwrap().unwrap_err().to_string();
    assert!(error.contains("User declined"), "{error}");
    h.assert_rounds("prompts/get", 1).await;
    h.manager.disconnect_all().await;
}

#[tokio::test]
async fn a_resource_that_only_gives_a_state_is_read_again() {
    let h = connected().await;
    let resource = h
        .manager
        .read_resource(&h.session.server_id, "test://wait")
        .await
        .unwrap();
    assert_eq!(resource.0["contents"][0]["text"], "Done waiting");
    assert_eq!(h.asked(), 0);
    h.assert_rounds("resources/read", 2).await;
    h.manager.disconnect_all().await;
}

#[tokio::test]
async fn a_url_question_is_declined_without_a_dialog_and_the_call_goes_on() {
    let h = connected().await;
    let resource = explorer::read_resource(&h.session, "test://url")
        .await
        .unwrap();
    assert_eq!(resource.0["contents"][0]["text"], "decline");
    assert_eq!(h.asked(), 0);
    h.manager.disconnect_all().await;
}
