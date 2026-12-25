//! A tiny deterministic MCP server for tests: `echo`, `add`, `sleep` and `fail` tools, `measure` and
//! `measure_wrong` with an `outputSchema` (one keeps it, one breaks it), and tools that
//! ask the client for something: `sample` (sampling), `elicit` (elicitation) and `roots` (roots).
//! Those three ask with a request to the client, or, from protocol 2026-07-28 on, with an
//! `InputRequiredResult` that the client answers by calling the tool again. With `--suspicious` it also
//! offers the tools of [`SUSPICIOUS_TOOLS`] for the security rules of the lint.

// Sampling and roots are deprecated in the MCP spec (SEP-2577), but servers still use them.
#![allow(deprecated)]

pub mod oauth;
mod suspicious;

pub use suspicious::SUSPICIOUS_TOOLS;

use std::{
    future::Future,
    sync::{Arc, Mutex},
};

use rmcp::{
    handler::server::{
        router::tool::ToolRouter,
        tool::{schema_for_type, InputResponses},
        wrapper::Parameters,
    },
    model::{
        CallToolResponse, CallToolResult, CompleteRequestParams, CompleteResult, CompletionInfo,
        ContentBlock, CreateMessageRequest, CreateMessageRequestParams, CreateMessageResult,
        DiscoverRequestMethod, DiscoverResult, ElicitRequest, ElicitRequestParams, ElicitResult,
        ElicitationAction, ElicitationSchema, GetPromptRequestParams, GetPromptResponse,
        GetPromptResult, InputRequest, InputRequiredResult, ListPromptsResult,
        ListResourceTemplatesResult, ListResourcesResult, ListRootsRequest, ListRootsResult,
        LoggingLevel, PaginatedRequestParams, Prompt, PromptArgument, PromptMessage,
        ProtocolVersion, ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult,
        Resource, ResourceContents, ResourceTemplate, ResourceUpdatedNotificationParam, Role,
        SamplingMessage, ServerCapabilities, ServerConfig, SetLevelRequestParams,
        SubscribeRequestParams, UnsubscribeRequestParams,
    },
    schemars,
    service::{MaybeSendFuture, RequestContext, RoleServer},
    tool, tool_handler, tool_router, ErrorData as McpError, ServerHandler,
};
use serde::{de::DeserializeOwned, Deserialize};

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct EchoRequest {
    #[schemars(description = "Text to echo back")]
    pub message: String,
}

/// What `measure` and `measure_wrong` promise to return.
#[derive(Debug, schemars::JsonSchema)]
#[allow(dead_code)]
pub struct Measurement {
    pub value: i64,
    pub unit: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct AddRequest {
    pub a: i64,
    pub b: i64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SleepRequest {
    #[schemars(description = "Milliseconds to wait")]
    pub ms: u64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SampleRequest {
    #[schemars(description = "What to ask the client's model")]
    pub prompt: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ElicitToolRequest {
    #[schemars(description = "What to ask the user")]
    pub question: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct TouchRequest {
    #[schemars(description = "URI of the resource that changed")]
    pub uri: String,
}

/// The key of the input request a tool sends to a 2026-07-28 client.
const INPUT_KEY: &str = "input";

/// Whether the client of this request takes input requests in results instead of requests of the
/// server.
fn answers_in_retry(context: &RequestContext<RoleServer>) -> bool {
    context
        .protocol_version()
        .is_some_and(|version| version >= ProtocolVersion::V_2026_07_28)
}

/// The client's response to the input request, or `None` if this call does not carry one yet.
fn input_response<T: DeserializeOwned>(
    responses: Option<rmcp::model::InputResponses>,
) -> Result<Option<T>, serde_json::Error> {
    responses
        .and_then(|mut responses| responses.remove(INPUT_KEY))
        .map(serde_json::from_value)
        .transpose()
}

fn ask(request: InputRequest) -> CallToolResponse {
    InputRequiredResult::from_input_requests([(INPUT_KEY.to_owned(), request)].into()).into()
}

fn answered(text: String) -> CallToolResponse {
    CallToolResult::success(vec![ContentBlock::text(text)]).into()
}

/// Names the completions of the test server offer.
const NAMES: [&str; 4] = ["alice", "alex", "bob", "carol"];

#[derive(Debug, Clone)]
pub struct TestServer {
    tool_router: ToolRouter<Self>,
    /// The resources the client subscribed to.
    subscriptions: Arc<Mutex<Vec<String>>>,
    /// The level the client set, as MCP names it.
    level: Arc<Mutex<String>>,
    /// Only knows the `initialize` handshake: `server/discover` is an unknown method.
    legacy: bool,
}

impl TestServer {
    pub fn new() -> Self {
        Self {
            tool_router: Self::tool_router(),
            subscriptions: Arc::default(),
            level: Arc::new(Mutex::new("none".to_owned())),
            legacy: false,
        }
    }

    /// A server from before `server/discover` (before 2026-07-28).
    pub fn legacy() -> Self {
        Self {
            legacy: true,
            ..Self::new()
        }
    }

    /// Also offers the tools of [`SUSPICIOUS_TOOLS`], as the `--suspicious` flag says.
    pub fn with_suspicious(mut self, suspicious: bool) -> Self {
        if suspicious {
            suspicious::add_tools(&mut self.tool_router);
        }
        self
    }

    /// [`Self::legacy`] or [`Self::new`], as the `--legacy` flag says.
    pub fn with_legacy(legacy: bool) -> Self {
        if legacy {
            Self::legacy()
        } else {
            Self::new()
        }
    }
}

impl Default for TestServer {
    fn default() -> Self {
        Self::new()
    }
}

#[tool_router]
impl TestServer {
    #[tool(description = "Echo the message back")]
    fn echo(&self, Parameters(EchoRequest { message }): Parameters<EchoRequest>) -> String {
        message
    }

    #[tool(description = "Add two integers")]
    fn add(&self, Parameters(AddRequest { a, b }): Parameters<AddRequest>) -> String {
        (a + b).to_string()
    }

    #[tool(
        description = "Return a measurement that matches the output schema",
        output_schema = schema_for_type::<Measurement>()
    )]
    fn measure(&self) -> CallToolResult {
        CallToolResult::structured(serde_json::json!({"value": 21, "unit": "C"}))
    }

    #[tool(
        description = "Return a measurement that breaks the output schema",
        output_schema = schema_for_type::<Measurement>()
    )]
    fn measure_wrong(&self) -> CallToolResult {
        CallToolResult::structured(serde_json::json!({"value": "warm"}))
    }

    #[tool(description = "Wait for the given number of milliseconds, then answer \"done\"")]
    async fn sleep(&self, Parameters(SleepRequest { ms }): Parameters<SleepRequest>) -> String {
        tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
        "done".to_owned()
    }

    #[tool(description = "Ask the client for a model answer (sampling) and return its text")]
    async fn sample(
        &self,
        Parameters(SampleRequest { prompt }): Parameters<SampleRequest>,
        InputResponses(responses): InputResponses,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, String> {
        let request =
            CreateMessageRequestParams::new(vec![SamplingMessage::user_text(prompt)], 256)
                .with_system_prompt("You answer briefly.");
        let answer: CreateMessageResult = if answers_in_retry(&context) {
            match input_response(responses).map_err(|e| format!("sampling failed: {e}"))? {
                Some(answer) => answer,
                None => {
                    return Ok(ask(InputRequest::CreateMessage(CreateMessageRequest::new(
                        request,
                    ))))
                }
            }
        } else {
            context
                .peer
                .create_message(request)
                .await
                .map_err(|e| format!("sampling failed: {e}"))?
        };
        let text = serde_json::to_value(&answer.message.content)
            .ok()
            .and_then(|content| {
                content
                    .get("text")
                    .and_then(|t| t.as_str())
                    .map(str::to_owned)
            })
            .unwrap_or_default();
        Ok(answered(format!("{} said: {text}", answer.model)))
    }

    #[tool(
        description = "Ask the user a question (elicitation); answers accept, decline or cancel"
    )]
    async fn elicit(
        &self,
        Parameters(ElicitToolRequest { question }): Parameters<ElicitToolRequest>,
        InputResponses(responses): InputResponses,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, String> {
        let schema = ElicitationSchema::builder()
            .required_string("answer")
            .build()
            .map_err(|e| e.to_string())?;
        let request = ElicitRequestParams::FormElicitationParams {
            meta: None,
            message: question,
            requested_schema: schema,
        };
        let result: ElicitResult = if answers_in_retry(&context) {
            match input_response(responses).map_err(|e| format!("elicitation failed: {e}"))? {
                Some(result) => result,
                None => return Ok(ask(InputRequest::Elicitation(ElicitRequest::new(request)))),
            }
        } else {
            context
                .peer
                .create_elicitation(request)
                .await
                .map_err(|e| format!("elicitation failed: {e}"))?
        };
        Ok(answered(match result.action {
            ElicitationAction::Accept => {
                format!("accept: {}", result.content.unwrap_or_default())
            }
            ElicitationAction::Decline => "decline".to_owned(),
            _ => "cancel".to_owned(),
        }))
    }

    #[tool(description = "List the roots the client offers, one URI per line")]
    async fn roots(
        &self,
        InputResponses(responses): InputResponses,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, String> {
        let roots: ListRootsResult = if answers_in_retry(&context) {
            match input_response(responses).map_err(|e| format!("roots failed: {e}"))? {
                Some(roots) => roots,
                None => {
                    return Ok(ask(InputRequest::ListRoots(ListRootsRequest::default())));
                }
            }
        } else {
            context
                .peer
                .list_roots()
                .await
                .map_err(|e| format!("roots failed: {e}"))?
        };
        Ok(answered(
            roots
                .roots
                .iter()
                .map(|r| r.uri.clone())
                .collect::<Vec<_>>()
                .join("\n"),
        ))
    }

    #[tool(description = "Tell the client that a resource changed (only if it is subscribed to)")]
    async fn touch(
        &self,
        Parameters(TouchRequest { uri }): Parameters<TouchRequest>,
        context: RequestContext<RoleServer>,
    ) -> Result<String, String> {
        if !self.subscriptions.lock().unwrap().contains(&uri) {
            return Ok("not subscribed".to_owned());
        }
        context
            .peer
            .notify_resource_updated(ResourceUpdatedNotificationParam::new(uri))
            .await
            .map_err(|e| e.to_string())?;
        Ok("notified".to_owned())
    }

    #[tool(description = "The log level the client set, or \"none\"")]
    fn log_level(&self) -> String {
        self.level.lock().unwrap().clone()
    }

    #[tool(description = "Always fails with a tool error")]
    fn fail(&self) -> Result<String, String> {
        Err("intentional failure".to_owned())
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for TestServer {
    async fn discover(
        &self,
        _context: RequestContext<RoleServer>,
    ) -> Result<DiscoverResult, McpError> {
        if self.legacy {
            return Err(McpError::method_not_found::<DiscoverRequestMethod>());
        }
        Ok(DiscoverResult::from_server_info(
            self.supported_protocol_versions().into_owned(),
            self.get_info(),
        ))
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .enable_prompts()
                .enable_resources_subscribe()
                .enable_completions()
                .enable_logging()
                .build(),
        )
        .with_instructions("MCP Studio reference server")
    }

    fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListResourcesResult, McpError>> + MaybeSendFuture + '_ {
        let resources = vec![Resource::new("test://greeting", "greeting")
            .with_description("A friendly greeting")
            .with_mime_type("text/plain")];
        std::future::ready(Ok(ListResourcesResult::with_all_items(resources)))
    }

    fn list_resource_templates(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListResourceTemplatesResult, McpError>> + MaybeSendFuture + '_
    {
        let templates =
            vec![ResourceTemplate::new("test://users/{name}", "user")
                .with_description("A user by name")];
        std::future::ready(Ok(ListResourceTemplatesResult::with_all_items(templates)))
    }

    fn subscribe(
        &self,
        request: SubscribeRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<(), McpError>> + MaybeSendFuture + '_ {
        let mut subscriptions = self.subscriptions.lock().unwrap();
        if !subscriptions.contains(&request.uri) {
            subscriptions.push(request.uri);
        }
        std::future::ready(Ok(()))
    }

    fn unsubscribe(
        &self,
        request: UnsubscribeRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<(), McpError>> + MaybeSendFuture + '_ {
        self.subscriptions
            .lock()
            .unwrap()
            .retain(|u| *u != request.uri);
        std::future::ready(Ok(()))
    }

    /// Completes the `name` argument of the `greet` prompt and of the `user` template from `NAMES`.
    fn complete(
        &self,
        request: CompleteRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<CompleteResult, McpError>> + MaybeSendFuture + '_ {
        let values: Vec<String> = if request.argument.name == "name" {
            NAMES
                .iter()
                .filter(|n| n.starts_with(&request.argument.value))
                .map(|n| (*n).to_owned())
                .collect()
        } else {
            vec![]
        };
        let result = CompletionInfo::new(values)
            .map(CompleteResult::new)
            .map_err(|e| McpError::internal_error(e, None));
        std::future::ready(result)
    }

    fn set_level(
        &self,
        request: SetLevelRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<(), McpError>> + MaybeSendFuture + '_ {
        let name = match request.level {
            LoggingLevel::Debug => "debug",
            LoggingLevel::Info => "info",
            LoggingLevel::Notice => "notice",
            LoggingLevel::Warning => "warning",
            LoggingLevel::Error => "error",
            LoggingLevel::Critical => "critical",
            LoggingLevel::Alert => "alert",
            _ => "emergency",
        };
        *self.level.lock().unwrap() = name.to_owned();
        std::future::ready(Ok(()))
    }

    fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ReadResourceResponse, McpError>> + MaybeSendFuture + '_ {
        let result = match request.uri.as_str() {
            "test://greeting" => Ok(ReadResourceResult::new(vec![ResourceContents::text(
                "Hello from MCP Studio",
                request.uri.clone(),
            )
            .with_mime_type("text/plain")])
            .into()),
            other => Err(McpError::invalid_params(
                format!("unknown resource {other}"),
                None,
            )),
        };
        std::future::ready(result)
    }

    fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListPromptsResult, McpError>> + MaybeSendFuture + '_ {
        let prompt = Prompt::new(
            "greet",
            Some("Greets someone"),
            Some(vec![PromptArgument::new("name").with_required(true)]),
        );
        std::future::ready(Ok(ListPromptsResult::with_all_items(vec![prompt])))
    }

    fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<GetPromptResponse, McpError>> + MaybeSendFuture + '_ {
        let result = if request.name == "greet" {
            let name = request
                .arguments
                .as_ref()
                .and_then(|a| a.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("world")
                .to_owned();
            Ok(GetPromptResult::new(vec![PromptMessage::new_text(
                Role::User,
                format!("Hello, {name}!"),
            )])
            .with_description("A greeting")
            .into())
        } else {
            Err(McpError::invalid_params(
                format!("unknown prompt {}", request.name),
                None,
            ))
        };
        std::future::ready(result)
    }
}
