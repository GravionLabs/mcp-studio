//! Connects the flow engine to the webview: the questions to the user and the progress events.
//! The connected MCP servers and the model providers come from `mcp_studio_core::flow_live`.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use mcp_studio_core::{
    db::new_id,
    flow_run::{ConfirmEvent, ConfirmRequest, Confirmer, Decision, RunEvent, RunObserver},
};
use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;

/// Questions that wait for the user's answer from the webview.
#[derive(Default)]
pub struct Confirmations {
    waiting: Mutex<HashMap<String, oneshot::Sender<Decision>>>,
}

impl Confirmations {
    /// Delivers an answer. Returns whether the question was still waiting.
    pub fn answer(&self, id: &str, decision: Decision) -> bool {
        match self.waiting.lock().unwrap().remove(id) {
            Some(sender) => sender.send(decision).is_ok(),
            None => false,
        }
    }
}

/// Removes a question that was dropped without an answer (the run was cancelled).
struct Waiting<'a> {
    confirmations: &'a Confirmations,
    id: String,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.confirmations.waiting.lock().unwrap().remove(&self.id);
    }
}

pub struct AskInWebview {
    pub app: AppHandle,
    pub confirmations: Arc<Confirmations>,
}

#[async_trait]
impl Confirmer for AskInWebview {
    async fn confirm(&self, request: &ConfirmRequest) -> Decision {
        let id = new_id();
        let (sender, receiver) = oneshot::channel();
        self.confirmations
            .waiting
            .lock()
            .unwrap()
            .insert(id.clone(), sender);
        let _waiting = Waiting {
            confirmations: &self.confirmations,
            id: id.clone(),
        };
        let event = ConfirmEvent {
            id,
            request: request.clone(),
        };
        if self.app.emit("flow://confirm", event).is_err() {
            return Decision::Deny;
        }
        // No answer (the window closed) means no.
        receiver.await.unwrap_or(Decision::Deny)
    }
}

/// Sends the progress of a run to the webview.
pub struct EmitProgress {
    pub app: AppHandle,
}

impl RunObserver for EmitProgress {
    fn event(&self, event: RunEvent) {
        let _ = self.app.emit("flow://event", event);
    }
}
