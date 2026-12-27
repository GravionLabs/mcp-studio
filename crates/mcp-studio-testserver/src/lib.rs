//! A tiny deterministic MCP server for tests: `echo`, `add`, `sleep` and `fail` tools, `measure` and
//! `measure_wrong` with an `outputSchema` (one keeps it, one breaks it), and tools that
//! ask the client for something: `sample` (sampling), `elicit` (elicitation) and `roots` (roots).
//! Those three ask with a request to the client, or, from protocol 2026-07-28 on, with an
//! `InputRequiredResult` that the client answers by calling the tool again. For 2026-07-28 clients
//! there are also `insist`, a tool that asks forever, and a prompt and resources that are not
//! listed: the prompt [`INTERVIEW_PROMPT`] (asks for two inputs at once), [`WAIT_RESOURCE`] (first
//! answers with only a request state), [`URL_RESOURCE`] (asks for a URL elicitation) and
//! [`INSIST_RESOURCE`] (asks forever). The tool `dashboard` names the UI [`DASHBOARD_RESOURCE`],
//! which is not listed either. With `--suspicious` it also
//! offers the tools of [`SUSPICIOUS_TOOLS`] for the security rules of the lint.

// Sampling and roots are deprecated in the MCP spec (SEP-2577), but servers still use them.
#![allow(deprecated)]

pub mod oauth;
mod suspicious;

pub use suspicious::SUSPICIOUS_TOOLS;

use std::{
    collections::HashMap,
    future::Future,
    path::PathBuf,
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
        ListToolsResult, LoggingLevel, MetaObject, PaginatedRequestParams, Prompt, PromptArgument,
        PromptMessage, ProtocolVersion, ReadResourceRequestParams, ReadResourceResponse,
        ReadResourceResult, Resource, ResourceContents, ResourceTemplate,
        ResourceUpdatedNotificationParam, Role, SamplingMessage, ServerCapabilities, ServerConfig,
        SetLevelRequestParams, SubscribeRequestParams, Tool, UnsubscribeRequestParams,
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

/// The UI of the `dashboard` tool (MCP Apps). It is read but not listed.
pub const DASHBOARD_RESOURCE: &str = "ui://mcp-studio/dashboard";

fn dashboard_meta() -> MetaObject {
    let mut meta = MetaObject::new();
    meta.0.insert(
        "ui".to_owned(),
        serde_json::json!({ "resourceUri": DASHBOARD_RESOURCE }),
    );
    meta
}

/// The prompt that asks for the name of the user and the roots before it answers.
pub const INTERVIEW_PROMPT: &str = "interview";
/// The resource that wants to be read a second time, with the request state it gave.
pub const WAIT_RESOURCE: &str = "test://wait";
/// The resource that asks for the roots again and again.
pub const INSIST_RESOURCE: &str = "test://insist";

/// The resource that asks the user to visit a URL and returns what the client answered.
pub const URL_RESOURCE: &str = "test://url";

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

/// The two questions of [`INTERVIEW_PROMPT`], then the prompt made of the answers.
fn interview(
    responses: Option<rmcp::model::InputResponses>,
) -> Result<GetPromptResponse, McpError> {
    let invalid = |e: serde_json::Error| McpError::invalid_params(e.to_string(), None);
    let Some(mut responses) = responses else {
        let schema = ElicitationSchema::builder()
            .required_string("answer")
            .build()
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        let name = ElicitRequestParams::FormElicitationParams {
            meta: None,
            message: "Your name?".to_owned(),
            requested_schema: schema,
        };
        let requests = [
            (
                "name".to_owned(),
                InputRequest::Elicitation(ElicitRequest::new(name)),
            ),
            (
                "roots".to_owned(),
                InputRequest::ListRoots(ListRootsRequest::default()),
            ),
        ];
        return Ok(InputRequiredResult::from_input_requests(requests.into()).into());
    };
    let name: ElicitResult =
        serde_json::from_value(responses.remove("name").unwrap_or_default()).map_err(invalid)?;
    let roots: ListRootsResult =
        serde_json::from_value(responses.remove("roots").unwrap_or_default()).map_err(invalid)?;
    let name = name.content.unwrap_or_default();
    Ok(GetPromptResult::new(vec![PromptMessage::new_text(
        Role::User,
        format!(
            "Hello, {}! {} root(s).",
            name["answer"].as_str().unwrap_or_default(),
            roots.roots.len()
        ),
    )])
    .into())
}

/// The URL elicitation of [`URL_RESOURCE`], then the action the client answered with.
fn url_question(responses: Option<rmcp::model::InputResponses>) -> ReadResourceResponse {
    let Some(answer) = responses.and_then(|mut r| r.remove(INPUT_KEY)) else {
        let request = ElicitRequestParams::UrlElicitationParams {
            meta: None,
            message: "Sign in".to_owned(),
            url: "https://example.com/sign-in".to_owned(),
            elicitation_id: "1".to_owned(),
        };
        return InputRequiredResult::from_input_requests(
            [(
                INPUT_KEY.to_owned(),
                InputRequest::Elicitation(ElicitRequest::new(request)),
            )]
            .into(),
        )
        .into();
    };
    let action = answer["action"].as_str().unwrap_or_default().to_owned();
    ReadResourceResult::new(vec![ResourceContents::text(action, URL_RESOURCE)]).into()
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
    /// A file that changes what `tools/list` answers, read on every list (see [`ToolChanges`]).
    tool_changes: Option<PathBuf>,
}

/// The content of the `--tools <file>` file of a test.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ToolChanges {
    /// Tool name to new description.
    describe: HashMap<String, String>,
    /// Tool name to a property that is added to its input schema.
    property: HashMap<String, String>,
    remove: Vec<String>,
    /// Names of tools to add.
    add: Vec<String>,
    /// `tools/list` answers with an error.
    fail: bool,
    /// `tools/list` never answers.
    hang: bool,
}

/// The tool that only exists with `--tools`: it sends `notifications/tools/list_changed`.
const RELOAD_TOOL: &str = "reload_tools";

impl TestServer {
    pub fn new() -> Self {
        let mut tool_router = Self::tool_router();
        tool_router.remove_route(RELOAD_TOOL);
        Self {
            tool_router,
            tool_changes: None,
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

    /// Lets `file` change the listed tools and offers `reload_tools`.
    pub fn with_tool_changes(mut self, file: PathBuf) -> Self {
        self.tool_router = Self::tool_router();
        self.tool_changes = Some(file);
        self
    }

    /// The tools as `tools/list` answers them.
    async fn listed_tools(&self) -> Result<Vec<Tool>, McpError> {
        let mut tools = self.tool_router.list_all();
        let Some(file) = &self.tool_changes else {
            return Ok(tools);
        };
        let changes: ToolChanges = std::fs::read(file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        if changes.hang {
            std::future::pending::<()>().await;
        }
        if changes.fail {
            return Err(McpError::internal_error("no tools today", None));
        }
        tools.retain(|tool| !changes.remove.iter().any(|n| *n == tool.name));
        for tool in &mut tools {
            if let Some(description) = changes.describe.get(tool.name.as_ref()) {
                tool.description = Some(description.clone().into());
            }
            if let Some(property) = changes.property.get(tool.name.as_ref()) {
                let mut schema = (*tool.input_schema).clone();
                schema.insert(
                    "properties".to_owned(),
                    serde_json::json!({ property: { "type": "string" } }),
                );
                tool.input_schema = Arc::new(schema);
            }
        }
        for name in changes.add {
            tools.push(Tool::new(name, "Added by the test", serde_json::Map::new()));
        }
        Ok(tools)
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

    #[tool(description = "Ask for the roots again and again (2026-07-28 only)")]
    async fn insist(
        &self,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, String> {
        if !answers_in_retry(&context) {
            return Err("insist needs protocol 2026-07-28".to_owned());
        }
        Ok(ask(InputRequest::ListRoots(ListRootsRequest::default())))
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

    #[tool(description = "Tell the client that the tools changed")]
    async fn reload_tools(&self, context: RequestContext<RoleServer>) -> Result<String, String> {
        context
            .peer
            .notify_tool_list_changed()
            .await
            .map_err(|e| e.to_string())?;
        Ok("notified".to_owned())
    }

    #[tool(
        description = "Show the dashboard of the server",
        meta = dashboard_meta()
    )]
    fn dashboard(&self) -> String {
        "dashboard".to_owned()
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

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(self.listed_tools().await?))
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
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ReadResourceResponse, McpError>> + MaybeSendFuture + '_ {
        let result = match request.uri.as_str() {
            INSIST_RESOURCE if answers_in_retry(&context) => {
                Ok(InputRequiredResult::from_input_requests(
                    [(
                        INPUT_KEY.to_owned(),
                        InputRequest::ListRoots(ListRootsRequest::default()),
                    )]
                    .into(),
                )
                .into())
            }
            URL_RESOURCE if answers_in_retry(&context) => Ok(url_question(request.input_responses)),
            WAIT_RESOURCE if answers_in_retry(&context) => {
                Ok(match request.request_state.as_deref() {
                    Some("waited") => ReadResourceResult::new(vec![ResourceContents::text(
                        "Done waiting",
                        WAIT_RESOURCE,
                    )])
                    .into(),
                    _ => InputRequiredResult::from_request_state("waited").into(),
                })
            }
            DASHBOARD_RESOURCE => Ok(ReadResourceResult::new(vec![ResourceContents::text(
                "<!doctype html><title>Dashboard</title><p>MCP Studio reference server</p>",
                DASHBOARD_RESOURCE,
            )
            .with_mime_type("text/html;profile=mcp-app")])
            .into()),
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
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<GetPromptResponse, McpError>> + MaybeSendFuture + '_ {
        let result = if request.name == INTERVIEW_PROMPT && answers_in_retry(&context) {
            interview(request.input_responses)
        } else if request.name == "greet" {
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
