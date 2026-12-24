//! What a flow run needs to reach real servers and models, without a user interface: the tools of
//! the registered MCP servers, the configured model providers, and the stand-ins of a headless run
//! for the questions to the user and the progress events.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::{
    db::new_id,
    explorer::{self, ToolInfo},
    flow_run::{
        ConfirmRequest, Confirmer, Decision, ModelResolver, RunEvent, RunObserver, ToolOutcome,
        ToolRunner,
    },
    llm::{LlmError, LlmProvider, ProviderSettings},
    model::JsonValue,
    registry::Registry,
    secrets::SecretStore,
    session::{SessionManager, ToolCallRequest},
};

/// Calls the tools of the servers registered in MCP Studio, connecting them when needed.
pub struct SessionTools {
    pub sessions: Arc<SessionManager>,
    pub registry: Registry,
    /// The environment used when a server has to be connected.
    pub environment_id: Option<String>,
}

impl SessionTools {
    /// The id of the server with this name, connected.
    async fn connected(&self, name: &str) -> Result<String, String> {
        let servers = self.registry.list().await.map_err(|e| e.to_string())?;
        let server = servers
            .iter()
            .find(|s| s.input.name == name)
            .ok_or_else(|| format!("there is no server named {name:?}"))?;
        self.sessions
            .connect(&server.id, self.environment_id.as_deref())
            .await
            .map_err(|e| format!("could not connect to {name:?}: {e}"))?;
        Ok(server.id.clone())
    }
}

#[async_trait]
impl ToolRunner for SessionTools {
    async fn list_tools(&self, server: &str) -> Result<Vec<ToolInfo>, String> {
        let id = self.connected(server).await?;
        let peer = self.sessions.peer(&id).map_err(|e| e.to_string())?;
        explorer::list_tools(&peer).await.map_err(|e| e.to_string())
    }

    async fn call_tool(
        &self,
        server: &str,
        tool: &str,
        arguments: Value,
        cancel: &CancellationToken,
    ) -> Result<ToolOutcome, String> {
        let server_id = self.connected(server).await?;
        let call_id = new_id();
        // Tell the server to stop when the run is cancelled, even if the engine has already
        // stopped waiting for the answer.
        let canceller = {
            let sessions = self.sessions.clone();
            let call_id = call_id.clone();
            let cancel = cancel.clone();
            tokio::spawn(async move {
                cancel.cancelled().await;
                sessions.cancel_call(&call_id);
            })
        };
        let result = self
            .sessions
            .call_tool(ToolCallRequest {
                server_id,
                tool_name: tool.to_owned(),
                arguments: JsonValue(arguments),
                // Placeholders were filled in by the flow; no environment is applied on top.
                environment_id: None,
                call_id,
            })
            .await;
        canceller.abort();
        match result {
            Ok(done) if done.cancelled => Err("the call was cancelled".into()),
            Ok(done) => Ok(ToolOutcome {
                result: done.result.0,
                is_error: done.is_error,
            }),
            Err(error) => Err(error.to_string()),
        }
    }
}

/// Creates the provider for a model name and returns it with the name to send to it. The providers
/// live in `mcp-studio-llm`, which depends on this crate, so the caller passes its `resolve` in.
pub type ResolveModel = fn(
    &ProviderSettings,
    &dyn SecretStore,
    &str,
) -> Result<(Arc<dyn LlmProvider>, String), LlmError>;

/// Picks the model provider with the settings and keys that were current when the run started.
pub struct ConfiguredModels {
    pub settings: ProviderSettings,
    pub secrets: Arc<dyn SecretStore>,
    pub resolver: ResolveModel,
}

impl ModelResolver for ConfiguredModels {
    fn resolve(&self, model: &str) -> Result<(Arc<dyn LlmProvider>, String), LlmError> {
        (self.resolver)(&self.settings, self.secrets.as_ref(), model)
    }
}

/// Answers every question with the same decision, for runs with nobody to ask.
pub struct FixedConfirmer(pub Decision);

#[async_trait]
impl Confirmer for FixedConfirmer {
    async fn confirm(&self, _request: &ConfirmRequest) -> Decision {
        self.0
    }
}

/// Ignores the progress of a run.
pub struct NoObserver;

impl RunObserver for NoObserver {
    fn event(&self, _event: RunEvent) {}
}
