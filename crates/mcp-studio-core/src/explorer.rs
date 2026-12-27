//! Read-only views of what a connected server offers: tools, resources, prompts, and server info.
//!
//! The DTOs are deliberately flat and permissive: they are built by re-reading the JSON that `rmcp`
//! serializes for each MCP type, so new optional fields in the spec never break the explorer.

use std::collections::BTreeMap;

// Server logging is deprecated in the MCP spec (SEP-2577) but servers still offer it.
#[allow(deprecated)]
use rmcp::model::{LoggingLevel, SetLevelRequestParams};
use rmcp::{
    model::{
        ArgumentInfo, CompleteRequestParams, CompletionContext, GetPromptRequestParams,
        ReadResourceRequestParams, Reference, SubscribeRequestParams, Tool,
        UnsubscribeRequestParams,
    },
    service::Peer,
    RoleClient,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{Map, Value};
use specta::Type;

use crate::{
    db::{DbError, DbResult},
    model::JsonValue,
    session::LiveSession,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ToolInfo {
    pub name: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// JSON Schema of the arguments.
    #[serde(default)]
    pub input_schema: JsonValue,
    #[serde(default)]
    pub output_schema: Option<JsonValue>,
    #[serde(default)]
    pub annotations: Option<JsonValue>,
    /// The UI the tool names in its `_meta`; [`list_tools`] fills it in.
    #[serde(default)]
    pub ui: Option<ToolUi>,
}

/// The UI a tool names in its `_meta` (MCP Apps, SEP-1865).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ToolUi {
    /// The address as the server wrote it; only a `ui://` address names a UI, see `problem`.
    pub resource_uri: String,
    /// Who may call the tool: `model`, `app`.
    pub visibility: Vec<String>,
    /// The address is in the old key `_meta["ui/resourceUri"]`.
    #[serde(default)]
    pub deprecated: bool,
    /// Why the address names no UI.
    #[serde(default)]
    pub problem: Option<String>,
}

impl ToolUi {
    /// `None` when the `_meta` of a tool names no address. `_meta.ui.resourceUri` counts before
    /// the old key.
    pub fn from_meta(meta: &Map<String, Value>) -> Option<Self> {
        let ui = meta.get("ui");
        let present = |value: Option<&Value>| value.filter(|v| !v.is_null()).cloned();
        let current = present(ui.and_then(|ui| ui.get("resourceUri")));
        let deprecated = current.is_none();
        let address = current.or_else(|| present(meta.get("ui/resourceUri")))?;
        let (resource_uri, problem) = match address {
            Value::String(uri) if uri.starts_with("ui://") => (uri, None),
            Value::String(uri) => (uri, Some("the address does not start with ui://")),
            other => (other.to_string(), Some("the address is not a string")),
        };
        let visibility = ui
            .and_then(|ui| ui.get("visibility"))
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_else(|| vec!["model".to_owned(), "app".to_owned()]);
        Some(Self {
            resource_uri,
            visibility,
            deprecated,
            problem: problem.map(str::to_owned),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ResourceInfo {
    pub uri: String,
    pub name: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ResourceTemplateInfo {
    pub uri_template: String,
    pub name: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PromptArgumentInfo {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PromptInfo {
    pub name: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub arguments: Vec<PromptArgumentInfo>,
}

/// What the server told us when connecting, in its answer to `server/discover` or `initialize`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ServerDetails {
    pub protocol_version: String,
    /// The version the server was pinned to; `None` for automatic. It can differ from the
    /// negotiated `protocol_version`.
    pub requested_protocol_version: Option<String>,
    pub name: String,
    pub version: String,
    pub instructions: Option<String>,
    pub capabilities: JsonValue,
    pub has_tools: bool,
    pub has_resources: bool,
    pub has_prompts: bool,
    /// `resources.subscribe`: resources can be watched.
    pub can_subscribe: bool,
    /// `completions`: prompt arguments and template variables can be completed.
    pub has_completions: bool,
    /// `logging`: the server accepts a log level.
    pub has_logging: bool,
}

fn convert<T: DeserializeOwned>(value: &impl Serialize) -> DbResult<T> {
    let json = serde_json::to_value(value).map_err(|e| DbError::Connection(e.to_string()))?;
    serde_json::from_value(json)
        .map_err(|e| DbError::Connection(format!("unexpected server data: {e}")))
}

fn convert_all<T: DeserializeOwned>(items: &[impl Serialize]) -> DbResult<Vec<T>> {
    items.iter().map(convert).collect()
}

fn service_error(error: rmcp::ServiceError) -> DbError {
    DbError::Connection(error.to_string())
}

pub fn details(peer: &Peer<RoleClient>) -> DbResult<ServerDetails> {
    let info = peer.peer_info().ok_or_else(|| {
        DbError::Connection("the server has not answered discover or initialize yet".into())
    })?;
    let capabilities = serde_json::to_value(&info.capabilities).unwrap_or(Value::Null);
    let has = |key: &str| capabilities.get(key).is_some_and(|v| !v.is_null());
    let protocol = serde_json::to_value(&info.protocol_version)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    Ok(ServerDetails {
        protocol_version: protocol,
        requested_protocol_version: None,
        name: info
            .server_info
            .as_ref()
            .map(|i| i.name.clone())
            .unwrap_or_default(),
        version: info
            .server_info
            .as_ref()
            .map(|i| i.version.clone())
            .unwrap_or_default(),
        instructions: info.instructions.clone(),
        has_tools: has("tools"),
        has_resources: has("resources"),
        has_prompts: has("prompts"),
        can_subscribe: capabilities["resources"]["subscribe"] == Value::Bool(true),
        has_completions: has("completions"),
        has_logging: has("logging"),
        capabilities: JsonValue(capabilities),
    })
}

fn tool_info(tool: &Tool) -> DbResult<ToolInfo> {
    let mut info: ToolInfo = convert(tool)?;
    info.ui = tool.meta.as_ref().and_then(|meta| ToolUi::from_meta(meta));
    Ok(info)
}

/// Lists are only requested when the server advertises the capability; asking anyway makes many
/// servers answer with "method not found".
pub async fn list_tools(peer: &Peer<RoleClient>) -> DbResult<Vec<ToolInfo>> {
    if !details(peer)?.has_tools {
        return Ok(vec![]);
    }
    peer.list_all_tools()
        .await
        .map_err(service_error)?
        .iter()
        .map(tool_info)
        .collect()
}

pub async fn list_resources(peer: &Peer<RoleClient>) -> DbResult<Vec<ResourceInfo>> {
    if !details(peer)?.has_resources {
        return Ok(vec![]);
    }
    convert_all(&peer.list_all_resources().await.map_err(service_error)?)
}

pub async fn list_resource_templates(
    peer: &Peer<RoleClient>,
) -> DbResult<Vec<ResourceTemplateInfo>> {
    if !details(peer)?.has_resources {
        return Ok(vec![]);
    }
    convert_all(
        &peer
            .list_all_resource_templates()
            .await
            .map_err(service_error)?,
    )
}

pub async fn list_prompts(peer: &Peer<RoleClient>) -> DbResult<Vec<PromptInfo>> {
    if !details(peer)?.has_prompts {
        return Ok(vec![]);
    }
    convert_all(&peer.list_all_prompts().await.map_err(service_error)?)
}

/// Reads a resource. Returns the MCP `ReadResourceResult` (`contents: [{uri, mimeType, text|blob}]`).
/// Input requests of the server are asked of the user first.
pub async fn read_resource(session: &LiveSession, uri: &str) -> DbResult<JsonValue> {
    let result = session
        .read_resource_rounds(ReadResourceRequestParams::new(uri))
        .await?;
    Ok(JsonValue(
        serde_json::to_value(result).map_err(|e| DbError::Connection(e.to_string()))?,
    ))
}

/// Gets a prompt with the given arguments. Returns the MCP `GetPromptResult`
/// (`description`, `messages: [{role, content}]`). Input requests of the server are asked of the
/// user first.
pub async fn get_prompt(
    session: &LiveSession,
    name: &str,
    arguments: &BTreeMap<String, String>,
) -> DbResult<JsonValue> {
    let mut params = GetPromptRequestParams::new(name);
    if !arguments.is_empty() {
        params = params.with_arguments(
            arguments
                .iter()
                .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                .collect(),
        );
    }
    let result = session.get_prompt_rounds(params).await?;
    Ok(JsonValue(
        serde_json::to_value(result).map_err(|e| DbError::Connection(e.to_string()))?,
    ))
}

/// What is completed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum CompletionTarget {
    /// An argument of the prompt with this name.
    Prompt { name: String },
    /// A variable of the resource template with this URI template.
    Resource {
        #[serde(rename = "uriTemplate")]
        uri_template: String,
    },
}

/// The suggestions of a server for a partly typed value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Completions {
    pub values: Vec<String>,
    /// The server has more than it sent.
    pub has_more: bool,
}

/// Asks the server to complete `value` for `argument`. `context` holds the arguments that are
/// already filled in. A server without the `completions` capability gives no suggestions.
pub async fn complete(
    peer: &Peer<RoleClient>,
    target: &CompletionTarget,
    argument: &str,
    value: &str,
    context: &BTreeMap<String, String>,
) -> DbResult<Completions> {
    if !details(peer)?.has_completions {
        return Ok(Completions {
            values: vec![],
            has_more: false,
        });
    }
    let reference = match target {
        CompletionTarget::Prompt { name } => Reference::for_prompt(name),
        CompletionTarget::Resource { uri_template } => Reference::for_resource(uri_template),
    };
    let mut params = CompleteRequestParams::new(reference, ArgumentInfo::new(argument, value));
    if !context.is_empty() {
        params = params.with_context(CompletionContext::with_arguments(
            context
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        ));
    }
    let info = peer
        .complete(params)
        .await
        .map_err(service_error)?
        .completion;
    let has_more = info.has_more.unwrap_or(false)
        || info
            .total
            .is_some_and(|total| total as usize > info.values.len());
    Ok(Completions {
        values: info.values,
        has_more,
    })
}

/// Starts watching a resource. Needs `resources.subscribe`.
///
/// `resources/subscribe` is legacy in the newest protocol version, but it is what servers of the
/// versions we negotiate offer.
#[allow(deprecated)]
pub async fn subscribe(peer: &Peer<RoleClient>, uri: &str) -> DbResult<()> {
    if !details(peer)?.can_subscribe {
        return Err(DbError::Invalid(
            "the server does not support resource subscriptions".into(),
        ));
    }
    peer.subscribe(SubscribeRequestParams::new(uri))
        .await
        .map_err(service_error)
}

/// Stops watching a resource.
#[allow(deprecated)]
pub async fn unsubscribe(peer: &Peer<RoleClient>, uri: &str) -> DbResult<()> {
    peer.unsubscribe(UnsubscribeRequestParams::new(uri))
        .await
        .map_err(service_error)
}

/// The log levels of MCP, least to most severe.
pub const LOG_LEVELS: [&str; 8] = [
    "debug",
    "info",
    "notice",
    "warning",
    "error",
    "critical",
    "alert",
    "emergency",
];

#[allow(deprecated)]
fn log_level(name: &str) -> Option<LoggingLevel> {
    Some(match name {
        "debug" => LoggingLevel::Debug,
        "info" => LoggingLevel::Info,
        "notice" => LoggingLevel::Notice,
        "warning" => LoggingLevel::Warning,
        "error" => LoggingLevel::Error,
        "critical" => LoggingLevel::Critical,
        "alert" => LoggingLevel::Alert,
        "emergency" => LoggingLevel::Emergency,
        _ => return None,
    })
}

/// Sends `logging/setLevel`. Needs the `logging` capability.
#[allow(deprecated)]
pub async fn set_log_level(peer: &Peer<RoleClient>, level: &str) -> DbResult<()> {
    let parsed = log_level(level)
        .ok_or_else(|| DbError::Invalid(format!("unknown log level \"{level}\"")))?;
    if !details(peer)?.has_logging {
        return Err(DbError::Invalid(
            "the server does not support setting the log level".into(),
        ));
    }
    peer.set_level(SetLevelRequestParams::new(parsed))
        .await
        .map_err(service_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tool_info_reads_the_mcp_wire_shape() {
        let tool: ToolInfo = serde_json::from_value(json!({
            "name": "echo",
            "description": "Echo",
            "inputSchema": {"type": "object"},
            "annotations": {"readOnlyHint": true},
            "extra": 1
        }))
        .unwrap();
        assert_eq!(tool.name, "echo");
        assert_eq!(tool.title, None);
        assert_eq!(tool.input_schema.0["type"], "object");
        assert!(tool.annotations.is_some());
    }

    fn ui_of(meta: Value) -> Option<ToolUi> {
        let tool: Tool = serde_json::from_value(
            json!({"name": "t", "inputSchema": {"type": "object"}, "_meta": meta}),
        )
        .unwrap();
        tool_info(&tool).unwrap().ui
    }

    #[test]
    fn a_tool_names_its_ui_and_who_may_call_it() {
        let ui = ui_of(json!({"ui": {"resourceUri": "ui://a/b"}})).unwrap();
        assert_eq!(ui.resource_uri, "ui://a/b");
        assert_eq!(ui.visibility, ["model", "app"]);
        assert!(!ui.deprecated && ui.problem.is_none());
        let ui = ui_of(json!({"ui": {"resourceUri": "ui://a", "visibility": ["app"]}})).unwrap();
        assert_eq!(ui.visibility, ["app"]);
        assert_eq!(ui_of(json!({"ui": {"visibility": ["app"]}})), None);
        assert_eq!(ui_of(json!({"other": 1})), None);
    }

    #[test]
    fn the_old_key_works_and_the_new_one_counts() {
        let old = ui_of(json!({"ui/resourceUri": "ui://old"})).unwrap();
        assert_eq!(old.resource_uri, "ui://old");
        assert!(old.deprecated);
        let both = ui_of(json!({"ui/resourceUri": "ui://old", "ui": {"resourceUri": "ui://new"}}))
            .unwrap();
        assert_eq!(both.resource_uri, "ui://new");
        assert!(!both.deprecated);
    }

    #[test]
    fn an_address_that_is_not_a_ui_address_has_a_problem() {
        let ui = ui_of(json!({"ui": {"resourceUri": "https://example.com"}})).unwrap();
        assert_eq!(ui.resource_uri, "https://example.com");
        assert!(ui.problem.unwrap().contains("ui://"));
        let ui = ui_of(json!({"ui": {"resourceUri": 7}})).unwrap();
        assert_eq!(ui.resource_uri, "7");
        assert!(ui.problem.unwrap().contains("not a string"));
    }

    #[test]
    fn prompt_arguments_default_to_optional() {
        let prompt: PromptInfo = serde_json::from_value(json!({
            "name": "greet",
            "arguments": [{"name": "who"}, {"name": "tone", "required": true}]
        }))
        .unwrap();
        assert!(!prompt.arguments[0].required);
        assert!(prompt.arguments[1].required);
    }

    #[test]
    fn completion_targets_use_the_wire_names() {
        let prompt: CompletionTarget =
            serde_json::from_value(json!({"type": "prompt", "name": "greet"})).unwrap();
        assert_eq!(
            prompt,
            CompletionTarget::Prompt {
                name: "greet".into()
            }
        );
        let resource: CompletionTarget =
            serde_json::from_value(json!({"type": "resource", "uriTemplate": "test://u/{n}"}))
                .unwrap();
        assert_eq!(
            resource,
            CompletionTarget::Resource {
                uri_template: "test://u/{n}".into()
            }
        );
    }

    #[test]
    fn every_log_level_has_a_name_and_back() {
        for name in LOG_LEVELS {
            assert!(log_level(name).is_some(), "{name}");
        }
        assert!(log_level("loud").is_none());
    }

    #[test]
    fn resources_use_camel_case_mime_type() {
        let resource: ResourceInfo = serde_json::from_value(
            json!({"uri": "file:///a", "name": "a", "mimeType": "text/plain"}),
        )
        .unwrap();
        assert_eq!(resource.mime_type.as_deref(), Some("text/plain"));
    }
}
