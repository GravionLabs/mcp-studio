//! A flow run without the app: live MCP servers, a fixed answer for every confirmation.

use std::{collections::BTreeMap, sync::Arc};

use mcp_studio_core::{
    db::Db,
    environments::Environments,
    events::CollectingSink,
    flow::{Flow, Step, StepKind, FLOW_VERSION},
    flow_live::{ConfiguredModels, FixedConfirmer, NoObserver, SessionTools},
    flow_run::{Decision, FlowEngine, ModelResolver, RunRequest, ToolRunner},
    flow_runs::{FlowRun, RunStatus},
    llm::{LlmError, LlmErrorKind, ProviderSettings},
    model::JsonValue,
    registry::{Registry, ServerInput, TransportKind},
    secrets::{MemoryStore, SecretStore},
    session::SessionManager,
};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::support::server_command;

/// Settings and keys are those of the run; the answer shows what reached the resolver.
fn models() -> ConfiguredModels {
    let secrets = Arc::new(MemoryStore::default());
    secrets.set("key", "from-the-store").unwrap();
    ConfiguredModels {
        settings: ProviderSettings {
            ollama_url: "http://ollama.test".into(),
            ..ProviderSettings::default()
        },
        secrets,
        resolver: |settings, secrets, model| {
            Err(LlmError::new(
                LlmErrorKind::Other,
                format!(
                    "{model} {} {}",
                    settings.ollama_url,
                    secrets.get("key").unwrap().unwrap_or_default()
                ),
            ))
        },
    }
}

/// The tools of a database whose registry has the reference server as `test`.
async fn session_tools(db: &Db) -> Arc<SessionTools> {
    let registry = Registry::new(db.clone());
    registry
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
            roots: vec![],
            protocol_version: None,
        })
        .await
        .unwrap();
    let sessions = SessionManager::new(
        db.clone(),
        registry.clone(),
        Environments::new(db.clone()),
        Arc::new(MemoryStore::default()) as Arc<dyn SecretStore>,
        Arc::new(CollectingSink::default()),
    );
    Arc::new(SessionTools {
        sessions,
        registry,
        environment_id: None,
    })
}

/// Runs a flow that echoes `hello` through the reference server.
async fn run_echo(decision: Decision) -> FlowRun {
    let db = Db::open_in_memory().await.unwrap();
    let engine = FlowEngine::new(
        db.clone(),
        session_tools(&db).await,
        Arc::new(models()),
        Arc::new(FixedConfirmer(decision)),
        Arc::new(NoObserver),
    );
    let step = |id: &str, kind| Step {
        id: id.into(),
        kind,
    };
    let flow = Flow {
        version: FLOW_VERSION,
        name: "echo".into(),
        steps: vec![
            step(
                "say",
                StepKind::Tool {
                    server: "test".into(),
                    tool: "echo".into(),
                    check_output: false,
                    arguments: BTreeMap::from([("message".into(), JsonValue(json!("hello")))]),
                },
            ),
            step(
                "out",
                StepKind::Output {
                    outputs: BTreeMap::from([("said".into(), "{{ steps.say.result }}".into())]),
                },
            ),
        ],
    };
    engine
        .run(
            RunRequest {
                run_id: "run".into(),
                flow_id: None,
                flow,
                inputs: Default::default(),
                replay_of: None,
            },
            CancellationToken::new(),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn a_flow_calls_a_real_server_without_the_app() {
    let run = run_echo(Decision::Allow).await;
    assert_eq!(run.status, RunStatus::Succeeded, "{:?}", run.error);
    assert_eq!(run.outputs.unwrap().0, json!({ "said": "hello" }));
}

#[tokio::test]
async fn a_fixed_deny_fails_the_tool_step() {
    let run = run_echo(Decision::Deny).await;
    assert_eq!(run.status, RunStatus::Failed);
    assert_eq!(
        run.error.as_deref(),
        Some("step `say` failed: the tool call was not allowed")
    );
    assert!(run.calls[0].denied && run.calls[0].result.is_none());
}

#[tokio::test]
async fn a_server_that_is_not_registered_is_named() {
    let db = Db::open_in_memory().await.unwrap();
    let error = session_tools(&db)
        .await
        .list_tools("nowhere")
        .await
        .unwrap_err();
    assert_eq!(error, "there is no server named \"nowhere\"");
}

#[test]
fn the_resolver_gets_the_settings_and_keys_of_the_run() {
    let error = models().resolve("ollama:llama").map(|_| ()).unwrap_err();
    assert_eq!(
        error.message,
        "ollama:llama http://ollama.test from-the-store"
    );
}
