//! Input requests of 2026-07-28 servers (SEP-2322): `tools/call`, `prompts/get` and `resources/read`
//! can answer with an `InputRequiredResult` instead of a result. Its requests go to the same
//! [`StudioClient`](super::StudioClient) handlers as the requests of older servers, then the call is
//! sent again with the answers.
//!
//! rmcp's `RunningService::call_tool` and its siblings do the same, but they are not used: the
//! session only keeps the [`Peer`](rmcp::service::Peer), they give the handlers a token that nothing
//! cancels (an open dialog could not be closed), and they hide the request id and progress token of
//! each round, which cancelling and progress events need.

use std::time::Duration;

use rmcp::{
    model::{
        ElicitRequestParams, ElicitationAction, GetPromptRequestParams, GetPromptResponse,
        GetPromptResult, InputRequest, InputRequiredResult, InputResponses, NumberOrString,
        ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult,
        DEFAULT_MRTR_MAX_ROUNDS,
    },
    service::RequestContext,
    ClientHandler, ErrorData as McpError, RoleClient, ServiceError,
};
use serde::Serialize;

use super::{refused, LiveSession};
use crate::db::{DbError, DbResult};

/// What the next round of a call carries.
pub(super) struct Retry {
    pub input_responses: Option<InputResponses>,
    pub request_state: Option<String>,
}

/// The rounds of one call. Nothing is shared between calls.
pub(super) struct Rounds<'a> {
    session: &'a LiveSession,
    /// Input required results received so far.
    received: usize,
}

fn service_error(error: ServiceError) -> DbError {
    DbError::Connection(error.to_string())
}

fn handler_error(error: McpError) -> DbError {
    service_error(ServiceError::McpError(error))
}

fn response(result: &impl Serialize) -> DbResult<serde_json::Value> {
    serde_json::to_value(result).map_err(|e| DbError::Connection(e.to_string()))
}

impl<'a> Rounds<'a> {
    pub(super) fn new(session: &'a LiveSession) -> Self {
        Self {
            session,
            received: 0,
        }
    }

    /// Answers what the server asks for, one request after the other. Ends with an error when the
    /// server asked too often, the user declined, or the session ended. Dropping the future closes
    /// the open dialog.
    pub(super) async fn answer(&mut self, asked: InputRequiredResult) -> DbResult<Retry> {
        self.received += 1;
        if self.received >= DEFAULT_MRTR_MAX_ROUNDS {
            return Err(DbError::Connection(format!(
                "the server still asks for input after {DEFAULT_MRTR_MAX_ROUNDS} rounds; \
                 the call was stopped"
            )));
        }
        tokio::select! {
            // Checked first: the end of a session also withdraws its dialogs, and that must not
            // read as the user's refusal.
            biased;
            () = self.session.gone.cancelled() => {
                Err(DbError::Connection("the server disconnected".into()))
            }
            retry = self.fulfill(asked) => retry,
        }
    }

    async fn fulfill(&self, asked: InputRequiredResult) -> DbResult<Retry> {
        let requests = asked.input_requests.unwrap_or_default();
        if requests.is_empty() {
            // The server only wants to be asked again, so give it time (as rmcp does).
            let millis = 50 << (self.received - 1).min(3);
            tokio::time::sleep(Duration::from_millis(millis.min(250))).await;
        }
        let mut responses = InputResponses::new();
        for (key, request) in requests {
            let answer = self.fulfill_one(&key, request).await?;
            responses.insert(key, answer);
        }
        Ok(Retry {
            input_responses: (!responses.is_empty()).then_some(responses),
            request_state: asked.request_state,
        })
    }

    async fn fulfill_one(&self, key: &str, request: InputRequest) -> DbResult<serde_json::Value> {
        let client = &self.session.client;
        let context = RequestContext::<RoleClient>::new(
            NumberOrString::String(key.into()),
            self.session.peer.clone(),
        );
        match request {
            InputRequest::CreateMessage(request) => response(
                &client
                    .create_message(request.params, context)
                    .await
                    .map_err(handler_error)?,
            ),
            InputRequest::Elicitation(request) => {
                // A URL request is declined without a dialog, so the server gets that answer.
                let dialog = matches!(
                    request.params,
                    ElicitRequestParams::FormElicitationParams { .. }
                );
                let result = client
                    .create_elicitation(request.params, context)
                    .await
                    .map_err(handler_error)?;
                match result.action {
                    ElicitationAction::Decline if dialog => Err(handler_error(refused(
                        "User declined the elicitation request",
                    ))),
                    ElicitationAction::Cancel => Err(handler_error(refused(
                        "User cancelled the elicitation request",
                    ))),
                    _ => response(&result),
                }
            }
            InputRequest::ListRoots(_) => {
                response(&client.list_roots(context).await.map_err(handler_error)?)
            }
            _ => Err(DbError::Connection(
                "the server asked for input of an unknown kind".into(),
            )),
        }
    }
}

impl LiveSession {
    /// `prompts/get` with all its rounds.
    pub(crate) async fn get_prompt_rounds(
        &self,
        mut params: GetPromptRequestParams,
    ) -> DbResult<GetPromptResult> {
        let mut rounds = Rounds::new(self);
        loop {
            let reply = self.peer.get_prompt_once(params.clone()).await;
            match reply.map_err(service_error)? {
                GetPromptResponse::Complete(result) => return Ok(result),
                GetPromptResponse::InputRequired(asked) => {
                    let retry = rounds.answer(asked).await?;
                    params.input_responses = retry.input_responses;
                    params.request_state = retry.request_state;
                }
                _ => return Err(service_error(ServiceError::UnexpectedResponse)),
            }
        }
    }

    /// `resources/read` with all its rounds.
    pub(crate) async fn read_resource_rounds(
        &self,
        mut params: ReadResourceRequestParams,
    ) -> DbResult<ReadResourceResult> {
        let mut rounds = Rounds::new(self);
        loop {
            let reply = self.peer.read_resource_once(params.clone()).await;
            match reply.map_err(service_error)? {
                ReadResourceResponse::Complete(result) => return Ok(result),
                ReadResourceResponse::InputRequired(asked) => {
                    let retry = rounds.answer(asked).await?;
                    params.input_responses = retry.input_responses;
                    params.request_state = retry.request_state;
                }
                _ => return Err(service_error(ServiceError::UnexpectedResponse)),
            }
        }
    }
}
