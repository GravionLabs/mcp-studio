//! The baseline of a server: its tool, resource, and prompt definitions saved to a file, and the
//! comparison of two baselines.
//!
//! The file is made to be committed: it is sorted, pretty printed, and holds no time and no path,
//! so an unchanged server gives the same bytes again. A file with calls also holds their responses,
//! which can differ from run to run.
//!
//! A change is judged by the set of values a schema accepts. The client writes the arguments, so for
//! an input schema a smaller set breaks it. The client reads the result, so for an output schema a
//! larger set breaks it. What the rules do not understand is [`Impact::Unknown`], never compatible.
//!
//! A baseline can also hold calls with their responses, see [`calls`].

pub mod calls;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use rmcp::{service::Peer, RoleClient};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use specta::Type;

use crate::{
    db::{DbError, DbResult},
    explorer::{
        self, PromptInfo, ResourceInfo, ResourceTemplateInfo, ServerDetails, ToolInfo, ToolUi,
    },
    metering::context_cost,
    model::JsonValue,
    tokens::TokenSource,
};
use calls::{BaselineCall, CallRunner, ConfirmedCalls, ResponseValues};

pub const FORMAT: &str = "mcp-studio-baseline";
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BaselineServer {
    pub name: String,
    pub version: String,
}

/// The content of a baseline file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Baseline {
    pub format: String,
    pub version: u32,
    pub server: BaselineServer,
    pub protocol_version: String,
    pub tools: Vec<ToolInfo>,
    pub resources: Vec<ResourceInfo>,
    pub resource_templates: Vec<ResourceTemplateInfo>,
    pub prompts: Vec<PromptInfo>,
    /// Left out of the file when there are none, as are the paths below; see [`FileContent`].
    #[serde(default)]
    pub calls: Vec<BaselineCall>,
    /// JSON pointers that are not compared in the response of any call.
    #[serde(default)]
    pub ignore: Vec<String>,
}

/// A [`Baseline`] as it is written to its file: what it does not hold is left out, so that a
/// baseline without calls has the bytes it had before there were calls.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FileContent<'a> {
    format: &'a str,
    version: u32,
    server: &'a BaselineServer,
    protocol_version: &'a str,
    tools: Vec<FileTool<'a>>,
    resources: &'a [ResourceInfo],
    resource_templates: &'a [ResourceTemplateInfo],
    prompts: &'a [PromptInfo],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    calls: &'a [BaselineCall],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    ignore: &'a [String],
}

/// A [`ToolInfo`] as it is written to the file: a tool without a UI has no `ui`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FileTool<'a> {
    name: &'a str,
    title: &'a Option<String>,
    description: &'a Option<String>,
    input_schema: &'a JsonValue,
    output_schema: &'a Option<JsonValue>,
    annotations: &'a Option<JsonValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ui: &'a Option<ToolUi>,
}

impl<'a> From<&'a ToolInfo> for FileTool<'a> {
    fn from(tool: &'a ToolInfo) -> Self {
        // Destructured, so that a new field cannot be forgotten here.
        let ToolInfo {
            name,
            title,
            description,
            input_schema,
            output_schema,
            annotations,
            ui,
        } = tool;
        Self {
            name,
            title,
            description,
            input_schema,
            output_schema,
            annotations,
            ui,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ChangeKind {
    Added,
    Removed,
    Changed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ChangeSubject {
    Server,
    Tool,
    Resource,
    ResourceTemplate,
    Prompt,
    Call,
}

/// Whether a change breaks clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum Impact {
    Breaking,
    Compatible,
    /// The rules do not understand the change: please check.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub kind: ChangeKind,
    pub subject: ChangeSubject,
    /// Name of the tool or prompt, URI of the resource, URI template of the template, name of the
    /// call.
    pub name: String,
    /// Where in the definition, for example `inputSchema.properties.query.type`. Empty for the
    /// definition as a whole. For a call, a JSON pointer into the response, where `*` stands for
    /// the elements of a list.
    pub path: String,
    pub impact: Impact,
    pub message: String,
    /// The two sides of a change in the response of a call.
    pub values: Option<ResponseValues>,
}

/// The tokens of one tool definition; `None` where the tool does not exist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ToolTokens {
    pub name: String,
    pub before: Option<u32>,
    pub after: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub changes: Vec<Change>,
    /// Sorted by name.
    pub tools: Vec<ToolTokens>,
    pub tokens_before: u32,
    pub tokens_after: u32,
    pub token_source: TokenSource,
}

/// A comparison together with both sides, so that a view can show what differs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BaselineComparison {
    pub before: Baseline,
    pub after: Baseline,
    pub comparison: Comparison,
    /// Names of the calls of the baseline that were not run.
    pub calls_not_run: Vec<String>,
}

impl BaselineComparison {
    /// Compares a server (`after`) with a baseline (`before`).
    pub fn new(before: Baseline, after: Baseline) -> Self {
        let comparison = compare(&before, &after);
        Self {
            before,
            after,
            comparison,
            calls_not_run: vec![],
        }
    }

    /// Compares the definitions of the connected server with `before`, and runs the confirmed calls.
    pub async fn run(
        runner: &CallRunner<'_>,
        before: Baseline,
        confirmed: Option<&ConfirmedCalls>,
    ) -> DbResult<Self> {
        let after = Baseline::capture(&runner.sessions.peer(runner.server_id)?).await?;
        let (changes, not_run) = runner.compare(&before, confirmed).await?;
        let mut result = Self::new(before, after);
        result.comparison.changes.extend(changes);
        result.calls_not_run = not_run;
        Ok(result)
    }
}

impl Baseline {
    pub fn new(
        details: &ServerDetails,
        tools: Vec<ToolInfo>,
        resources: Vec<ResourceInfo>,
        resource_templates: Vec<ResourceTemplateInfo>,
        prompts: Vec<PromptInfo>,
    ) -> Self {
        Self {
            format: FORMAT.into(),
            version: VERSION,
            server: BaselineServer {
                name: details.name.clone(),
                version: details.version.clone(),
            },
            protocol_version: details.protocol_version.clone(),
            tools,
            resources,
            resource_templates,
            prompts,
            calls: vec![],
            ignore: vec![],
        }
        .normalized()
    }

    /// Reads the definitions of a connected server. A list that fails fails the whole baseline, so
    /// a missing answer never looks like a removal.
    pub async fn capture(peer: &Peer<RoleClient>) -> DbResult<Self> {
        Ok(Self::new(
            &explorer::details(peer)?,
            explorer::list_tools(peer).await?,
            explorer::list_resources(peer).await?,
            explorer::list_resource_templates(peer).await?,
            explorer::list_prompts(peer).await?,
        ))
    }

    fn normalized(mut self) -> Self {
        for tool in &mut self.tools {
            tool.input_schema = canonical_schema(&tool.input_schema.0);
            tool.output_schema = tool.output_schema.as_ref().map(|s| canonical_schema(&s.0));
            tool.annotations = tool
                .annotations
                .as_ref()
                .map(|a| JsonValue(sort_keys(&a.0)));
        }
        sort_by_key_then_content(&mut self.tools, |t| (t.name.clone(), String::new()));
        sort_by_key_then_content(&mut self.resources, |r| (r.name.clone(), r.uri.clone()));
        sort_by_key_then_content(&mut self.resource_templates, |t| {
            (t.name.clone(), t.uri_template.clone())
        });
        sort_by_key_then_content(&mut self.prompts, |p| (p.name.clone(), String::new()));
        for call in &mut self.calls {
            call.arguments = JsonValue(sort_keys(&call.arguments.0));
            call.response = JsonValue(sort_keys(&call.response.0));
        }
        sort_by_key_then_content(&mut self.calls, |c| (c.tool.clone(), c.name.clone()));
        self
    }

    /// The text of the baseline file.
    pub fn to_file_text(&self) -> DbResult<String> {
        // Destructured, so that a new field cannot be forgotten here.
        let Self {
            format,
            version,
            server,
            protocol_version,
            tools,
            resources,
            resource_templates,
            prompts,
            calls,
            ignore,
        } = self;
        let content = FileContent {
            format,
            version: *version,
            server,
            protocol_version,
            tools: tools.iter().map(FileTool::from).collect(),
            resources,
            resource_templates,
            prompts,
            calls,
            ignore,
        };
        let text = serde_json::to_string_pretty(&content)
            .map_err(|e| DbError::Invalid(format!("cannot write the baseline: {e}")))?;
        Ok(text + "\n")
    }

    /// Reads the text of a baseline file.
    pub fn parse(text: &str) -> DbResult<Self> {
        let invalid = |e: serde_json::Error| DbError::Invalid(format!("not a baseline file: {e}"));
        let value: Value = serde_json::from_str(text).map_err(invalid)?;
        let format = &value["format"];
        if format.as_str() != Some(FORMAT) {
            return Err(DbError::Invalid(format!(
                "unknown baseline format {format}, expected \"{FORMAT}\""
            )));
        }
        let version = &value["version"];
        if version.as_u64() != Some(u64::from(VERSION)) {
            return Err(DbError::Invalid(format!(
                "unsupported baseline version {version}, this program reads version {VERSION}"
            )));
        }
        let baseline: Self = serde_json::from_value(value).map_err(invalid)?;
        calls::check_pointers(&baseline.ignore)?;
        for call in &baseline.calls {
            calls::check_pointers(&call.ignore)?;
        }
        Ok(baseline.normalized())
    }

    pub fn read(path: &Path) -> DbResult<Self> {
        let text = std::fs::read_to_string(path).map_err(|e| file_error("read", path, &e))?;
        Self::parse(&text)
    }

    /// Writes the file through a temporary file beside it, so an interrupted write leaves the
    /// earlier baseline as it was.
    pub fn write(&self, path: &Path) -> DbResult<()> {
        let text = self.to_file_text()?;
        let mut temp = path.as_os_str().to_owned();
        temp.push(format!(".{}.tmp", uuid::Uuid::new_v4()));
        let temp = std::path::PathBuf::from(temp);
        std::fs::write(&temp, text)
            .and_then(|()| std::fs::rename(&temp, path))
            .map_err(|e| {
                let _ = std::fs::remove_file(&temp);
                file_error("write", path, &e)
            })
    }
}

fn file_error(action: &str, path: &Path, error: &std::io::Error) -> DbError {
    DbError::Invalid(format!(
        "cannot {action} the baseline {}: {error}",
        path.display()
    ))
}

fn sort_by_key_then_content<T: Serialize>(items: &mut [T], key: impl Fn(&T) -> (String, String)) {
    items.sort_by_cached_key(|item| (key(item), serde_json::to_string(item).unwrap_or_default()));
}

fn sort_keys(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted: BTreeMap<_, _> = map.iter().collect();
            Value::Object(
                sorted
                    .into_iter()
                    .map(|(k, v)| (k.clone(), sort_keys(v)))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(sort_keys).collect()),
        other => other.clone(),
    }
}

/// Sorts the keys of a schema, and the lists whose order means nothing (`required`, `type`,
/// `enum`). Values such as `default` keep their order.
fn canonical_schema(schema: &Value) -> JsonValue {
    fn order_sets(schema: &mut Value) {
        let Value::Object(map) = schema else { return };
        for (key, value) in map {
            match (key.as_str(), value) {
                ("required" | "type" | "enum", Value::Array(items)) => {
                    items.sort_by_cached_key(Value::to_string);
                }
                (
                    "properties" | "patternProperties" | "$defs" | "definitions",
                    Value::Object(m),
                ) => {
                    m.values_mut().for_each(order_sets);
                }
                ("allOf" | "anyOf" | "oneOf" | "prefixItems" | "items", Value::Array(items)) => {
                    items.iter_mut().for_each(order_sets);
                }
                ("items" | "additionalProperties" | "not", value) => order_sets(value),
                _ => {}
            }
        }
    }
    let mut sorted = sort_keys(schema);
    order_sets(&mut sorted);
    JsonValue(sorted)
}

/// Compares a server (`after`) with a baseline (`before`).
pub fn compare(before: &Baseline, after: &Baseline) -> Comparison {
    let mut changes = Changes::default();
    compare_server(before, after, &mut changes);
    compare_lists(
        &mut changes,
        ChangeSubject::Tool,
        &before.tools,
        &after.tools,
        |t| &t.name,
        compare_tool,
    );
    compare_lists(
        &mut changes,
        ChangeSubject::Resource,
        &before.resources,
        &after.resources,
        |r| &r.uri,
        compare_resource,
    );
    compare_lists(
        &mut changes,
        ChangeSubject::ResourceTemplate,
        &before.resource_templates,
        &after.resource_templates,
        |t| &t.uri_template,
        compare_template,
    );
    compare_lists(
        &mut changes,
        ChangeSubject::Prompt,
        &before.prompts,
        &after.prompts,
        |p| &p.name,
        compare_prompt,
    );

    let tokens_of = |tools: &[ToolInfo]| {
        let cost = context_cost(tools, None);
        let mut per_tool = BTreeMap::<String, u32>::new();
        for tool in cost.tools {
            *per_tool.entry(tool.name).or_default() += tool.tokens;
        }
        (per_tool, cost.tokens)
    };
    let (old, tokens_before) = tokens_of(&before.tools);
    let (new, tokens_after) = tokens_of(&after.tools);
    let names: BTreeSet<_> = old.keys().chain(new.keys()).collect();
    Comparison {
        changes: changes.list,
        tools: names
            .into_iter()
            .map(|name| ToolTokens {
                name: name.clone(),
                before: old.get(name).copied(),
                after: new.get(name).copied(),
            })
            .collect(),
        tokens_before,
        tokens_after,
        token_source: TokenSource::Estimate,
    }
}

/// Collects the changes; `subject` and `name` say which definition is being compared.
#[derive(Default)]
struct Changes {
    list: Vec<Change>,
    subject: Option<ChangeSubject>,
    name: String,
}

impl Changes {
    fn push(&mut self, kind: ChangeKind, path: &str, impact: Impact, message: impl Into<String>) {
        self.list.push(Change {
            kind,
            subject: self.subject.unwrap_or(ChangeSubject::Server),
            name: self.name.clone(),
            path: path.into(),
            impact,
            message: message.into(),
            values: None,
        });
    }

    fn changed(&mut self, path: &str, impact: Impact, message: impl Into<String>) {
        self.push(ChangeKind::Changed, path, impact, message);
    }

    /// Title and description do not break a call, but models choose by them.
    fn text<T: PartialEq>(&mut self, path: &str, before: &T, after: &T) {
        if before != after {
            let field = path.rsplit('.').next().unwrap_or(path);
            self.changed(path, Impact::Compatible, format!("{field} changed"));
        }
    }
}

fn compare_server(before: &Baseline, after: &Baseline, changes: &mut Changes) {
    changes.subject = Some(ChangeSubject::Server);
    changes.name = after.server.name.clone();
    changes.text("name", &before.server.name, &after.server.name);
    changes.text("version", &before.server.version, &after.server.version);
    if before.protocol_version != after.protocol_version {
        changes.changed(
            "protocolVersion",
            Impact::Unknown,
            format!(
                "protocol version changed from {} to {}",
                before.protocol_version, after.protocol_version
            ),
        );
    }
}

fn compare_lists<T: PartialEq>(
    changes: &mut Changes,
    subject: ChangeSubject,
    before: &[T],
    after: &[T],
    key: fn(&T) -> &String,
    compare_one: fn(&T, &T, &mut Changes),
) {
    fn group<T>(items: &[T], key: fn(&T) -> &String) -> BTreeMap<&String, Vec<&T>> {
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for item in items {
            groups.entry(key(item)).or_default().push(item);
        }
        groups
    }
    let old = group(before, key);
    let new = group(after, key);
    let names: BTreeSet<_> = old.keys().chain(new.keys()).copied().collect();
    changes.subject = Some(subject);
    for name in names {
        changes.name = name.clone();
        match (old.get(name), new.get(name)) {
            (Some(_), None) => {
                changes.push(ChangeKind::Removed, "", Impact::Breaking, "removed");
            }
            (None, Some(_)) => {
                changes.push(ChangeKind::Added, "", Impact::Compatible, "added");
            }
            (Some(a), Some(b)) if a.len() == 1 && b.len() == 1 => {
                compare_one(a[0], b[0], changes);
            }
            (Some(a), Some(b)) if a != b => changes.changed(
                "",
                Impact::Unknown,
                "listed more than once and changed, please check",
            ),
            _ => {}
        }
    }
}

fn compare_tool(before: &ToolInfo, after: &ToolInfo, changes: &mut Changes) {
    changes.text("title", &before.title, &after.title);
    changes.text("description", &before.description, &after.description);
    changes.text("annotations", &before.annotations, &after.annotations);
    compare_schema(
        changes,
        Direction::Input,
        "inputSchema",
        &before.input_schema.0,
        &after.input_schema.0,
    );
    match (&before.output_schema, &after.output_schema) {
        (Some(a), Some(b)) => {
            compare_schema(changes, Direction::Output, "outputSchema", &a.0, &b.0);
        }
        (Some(_), None) => changes.push(
            ChangeKind::Removed,
            "outputSchema",
            Impact::Breaking,
            "output schema removed",
        ),
        (None, Some(_)) => changes.push(
            ChangeKind::Added,
            "outputSchema",
            Impact::Compatible,
            "output schema added",
        ),
        (None, None) => {}
    }
}

fn mime_type(changes: &mut Changes, before: &Option<String>, after: &Option<String>) {
    if before != after {
        let impact = if before.is_none() {
            Impact::Compatible
        } else {
            Impact::Unknown
        };
        changes.changed("mimeType", impact, "MIME type changed");
    }
}

fn compare_resource(before: &ResourceInfo, after: &ResourceInfo, changes: &mut Changes) {
    changes.text("name", &before.name, &after.name);
    changes.text("title", &before.title, &after.title);
    changes.text("description", &before.description, &after.description);
    mime_type(changes, &before.mime_type, &after.mime_type);
}

fn compare_template(
    before: &ResourceTemplateInfo,
    after: &ResourceTemplateInfo,
    changes: &mut Changes,
) {
    changes.text("name", &before.name, &after.name);
    changes.text("title", &before.title, &after.title);
    changes.text("description", &before.description, &after.description);
    mime_type(changes, &before.mime_type, &after.mime_type);
}

fn compare_prompt(before: &PromptInfo, after: &PromptInfo, changes: &mut Changes) {
    changes.text("title", &before.title, &after.title);
    changes.text("description", &before.description, &after.description);
    let old: BTreeMap<_, _> = before.arguments.iter().map(|a| (&a.name, a)).collect();
    let new: BTreeMap<_, _> = after.arguments.iter().map(|a| (&a.name, a)).collect();
    let names: BTreeSet<_> = old.keys().chain(new.keys()).copied().collect();
    for name in names {
        let path = format!("arguments.{name}");
        match (old.get(name), new.get(name)) {
            (Some(_), None) => changes.push(
                ChangeKind::Removed,
                &path,
                Impact::Breaking,
                format!("argument \"{name}\" removed"),
            ),
            (None, Some(b)) => {
                let (impact, kind) = if b.required {
                    (Impact::Breaking, "required")
                } else {
                    (Impact::Compatible, "optional")
                };
                changes.push(
                    ChangeKind::Added,
                    &path,
                    impact,
                    format!("{kind} argument \"{name}\" added"),
                );
            }
            (Some(a), Some(b)) => {
                changes.text(
                    &format!("{path}.description"),
                    &a.description,
                    &b.description,
                );
                if a.required != b.required {
                    let (impact, now) = if b.required {
                        (Impact::Breaking, "required")
                    } else {
                        (Impact::Compatible, "optional")
                    };
                    changes.changed(&path, impact, format!("argument \"{name}\" became {now}"));
                }
            }
            (None, None) => {}
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Direction {
    Input,
    Output,
}

impl Direction {
    /// The schema accepts fewer values than before.
    fn narrowed(self) -> Impact {
        match self {
            Self::Input => Impact::Breaking,
            Self::Output => Impact::Compatible,
        }
    }

    /// The schema accepts more values than before.
    fn widened(self) -> Impact {
        match self {
            Self::Input => Impact::Compatible,
            Self::Output => Impact::Breaking,
        }
    }
}

/// Keywords that say nothing about which values are valid.
const ANNOTATIONS: [&str; 5] = ["title", "description", "$comment", "examples", "deprecated"];

fn compare_schema(changes: &mut Changes, dir: Direction, path: &str, old: &Value, new: &Value) {
    if old == new {
        return;
    }
    // `true` and a missing schema accept everything, like `{}`.
    let as_map = |v: &Value| match v {
        Value::Object(map) => Some(map.clone()),
        Value::Bool(true) | Value::Null => Some(Map::new()),
        _ => None,
    };
    match (as_map(old), as_map(new)) {
        (Some(a), Some(b)) => compare_keywords(changes, dir, path, &a, &b),
        // `false` accepts nothing.
        (Some(_), None) if *new == json!(false) => {
            changes.changed(path, dir.narrowed(), "no value is accepted anymore");
        }
        (None, Some(_)) if *old == json!(false) => {
            changes.changed(path, dir.widened(), "values are accepted now");
        }
        _ => unknown(changes, path),
    }
}

fn unknown(changes: &mut Changes, path: &str) {
    changes.changed(path, Impact::Unknown, "unknown, please check");
}

fn compare_keywords(
    changes: &mut Changes,
    dir: Direction,
    path: &str,
    old: &Map<String, Value>,
    new: &Map<String, Value>,
) {
    let keys: BTreeSet<&str> = old.keys().chain(new.keys()).map(String::as_str).collect();
    for key in keys {
        let (a, b) = (old.get(key), new.get(key));
        if a == b {
            continue;
        }
        let at = format!("{path}.{key}");
        match key {
            _ if ANNOTATIONS.contains(&key) => changes.text(&at, &a, &b),
            "type" => compare_sets(changes, dir, &at, "type", types(a), types(b)),
            "enum" => compare_sets(changes, dir, &at, "enum", values(a), values(b)),
            "const" => compare_sets(
                changes,
                dir,
                &at,
                "const",
                Ok(a.map(|v| vec![v.clone()])),
                Ok(b.map(|v| vec![v.clone()])),
            ),
            "maximum" | "exclusiveMaximum" | "maxLength" | "maxItems" | "maxProperties" => {
                compare_bound(changes, dir, &at, key, a, b, true);
            }
            "minimum" | "exclusiveMinimum" | "minLength" | "minItems" | "minProperties" => {
                compare_bound(changes, dir, &at, key, a, b, false);
            }
            "required" => compare_required(changes, dir, &at, a, b),
            "properties" => compare_properties(changes, dir, &at, old, new),
            "additionalProperties" | "items" => compare_subschema(changes, dir, &at, key, a, b),
            _ => unknown(changes, &at),
        }
    }
}

/// The values a keyword allows; `None` when it does not restrict them, `Err` when it is malformed.
type Allowed = Result<Option<Vec<Value>>, ()>;

fn types(value: Option<&Value>) -> Allowed {
    let Some(value) = value else { return Ok(None) };
    let names = match value {
        Value::Array(items) => items.iter().collect(),
        other => vec![other],
    };
    let mut set = vec![];
    for name in names {
        match name.as_str().ok_or(())? {
            // Every integer is a number.
            "number" => set.extend([json!("integer"), json!("number")]),
            other => set.push(json!(other)),
        }
    }
    Ok(Some(set))
}

fn values(value: Option<&Value>) -> Allowed {
    match value {
        None => Ok(None),
        Some(Value::Array(items)) => Ok(Some(items.clone())),
        Some(_) => Err(()),
    }
}

fn compare_sets(
    changes: &mut Changes,
    dir: Direction,
    path: &str,
    keyword: &str,
    old: Allowed,
    new: Allowed,
) {
    let (Ok(old), Ok(new)) = (old, new) else {
        return unknown(changes, path);
    };
    let within = |a: &Option<Vec<Value>>, b: &Option<Vec<Value>>| match (a, b) {
        (_, None) => true,
        (None, Some(_)) => false,
        (Some(a), Some(b)) => a.iter().all(|v| b.contains(v)),
    };
    let (impact, what) = match (within(&new, &old), within(&old, &new)) {
        (true, true) => return,
        (true, false) => (dir.narrowed(), "narrowed"),
        (false, true) => (dir.widened(), "widened"),
        // Some values are gone and others are new: breaking in both directions.
        (false, false) => (Impact::Breaking, "replaced"),
    };
    changes.changed(path, impact, format!("{keyword} {what}"));
}

fn compare_bound(
    changes: &mut Changes,
    dir: Direction,
    path: &str,
    keyword: &str,
    old: Option<&Value>,
    new: Option<&Value>,
    upper: bool,
) {
    // A missing lower bound on a length or count is 0.
    let absent = match keyword {
        "minLength" | "minItems" | "minProperties" => 0.0,
        _ if upper => f64::INFINITY,
        _ => f64::NEG_INFINITY,
    };
    let number = |v: Option<&Value>| v.map_or(Some(absent), Value::as_f64);
    let (Some(old), Some(new)) = (number(old), number(new)) else {
        return unknown(changes, path);
    };
    if old == new {
        return;
    }
    let (impact, what) = if new < old {
        let impact = if upper { dir.narrowed() } else { dir.widened() };
        (impact, "lowered")
    } else {
        let impact = if upper { dir.widened() } else { dir.narrowed() };
        (impact, "raised")
    };
    changes.changed(path, impact, format!("{keyword} {what}"));
}

fn compare_required(
    changes: &mut Changes,
    dir: Direction,
    path: &str,
    old: Option<&Value>,
    new: Option<&Value>,
) {
    let names = |v: Option<&Value>| -> Option<BTreeSet<String>> {
        match v {
            None => Some(BTreeSet::new()),
            Some(v) => v
                .as_array()?
                .iter()
                .map(|n| n.as_str().map(str::to_owned))
                .collect(),
        }
    };
    let (Some(old), Some(new)) = (names(old), names(new)) else {
        return unknown(changes, path);
    };
    for name in new.difference(&old) {
        let message = format!("\"{name}\" became required");
        changes.changed(path, dir.narrowed(), message);
    }
    for name in old.difference(&new) {
        let message = format!("\"{name}\" is no longer required");
        changes.changed(path, dir.widened(), message);
    }
}

fn compare_properties(
    changes: &mut Changes,
    dir: Direction,
    path: &str,
    old_schema: &Map<String, Value>,
    new_schema: &Map<String, Value>,
) {
    let empty = Map::new();
    let properties = |schema: &Map<String, Value>| match schema.get("properties") {
        None => Some(empty.clone()),
        Some(value) => value.as_object().cloned(),
    };
    let (Some(old), Some(new)) = (properties(old_schema), properties(new_schema)) else {
        return unknown(changes, path);
    };
    let names: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    for name in names {
        let at = format!("{path}.{name}");
        match (old.get(name), new.get(name)) {
            (Some(a), Some(b)) => compare_schema(changes, dir, &at, a, b),
            (Some(_), None) => changes.push(
                ChangeKind::Removed,
                &at,
                Impact::Breaking,
                format!("property \"{name}\" removed"),
            ),
            (None, Some(added)) => {
                // Whether it is required is judged by `required`.
                let impact = match old_schema.get("additionalProperties") {
                    // `false` forbids the property instead of offering it.
                    _ if *added == json!(false) => dir.narrowed(),
                    // A closed result promised that there are no other properties.
                    Some(Value::Bool(false)) => dir.widened(),
                    // The name had to match another schema before.
                    Some(Value::Object(other)) if !other.is_empty() => Impact::Unknown,
                    _ => Impact::Compatible,
                };
                let message = format!("property \"{name}\" added");
                changes.push(ChangeKind::Added, &at, impact, message);
            }
            (None, None) => {}
        }
    }
}

/// `additionalProperties` and `items`: a missing one accepts everything.
fn compare_subschema(
    changes: &mut Changes,
    dir: Direction,
    path: &str,
    keyword: &str,
    old: Option<&Value>,
    new: Option<&Value>,
) {
    let open = json!({});
    let old = old.unwrap_or(&open);
    let new = new.unwrap_or(&open);
    // A schema that appears or disappears as a whole.
    let restricts = |v: &Value| match v {
        Value::Object(map) => !map.keys().all(|k| ANNOTATIONS.contains(&k.as_str())),
        other => *other != json!(true),
    };
    let understood = |v: &Value| match v {
        Value::Object(map) => ![
            "$ref",
            "$dynamicRef",
            "oneOf",
            "anyOf",
            "allOf",
            "not",
            "if",
        ]
        .iter()
        .any(|k| map.contains_key(*k)),
        Value::Bool(_) => true,
        _ => false,
    };
    match (restricts(old), restricts(new)) {
        (false, true) if understood(new) => {
            changes.changed(path, dir.narrowed(), format!("{keyword} now restricted"));
        }
        (true, false) if understood(old) => {
            changes.changed(
                path,
                dir.widened(),
                format!("{keyword} no longer restricted"),
            );
        }
        (true, true) | (false, false) => compare_schema(changes, dir, path, old, new),
        _ => unknown(changes, path),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn tool(name: &str, input: Value) -> ToolInfo {
        ToolInfo {
            name: name.into(),
            title: None,
            description: Some("Does it".into()),
            input_schema: JsonValue(input),
            output_schema: None,
            annotations: None,
            ui: None,
        }
    }

    fn details() -> ServerDetails {
        ServerDetails {
            protocol_version: "2025-11-25".into(),
            requested_protocol_version: None,
            name: "srv".into(),
            version: "1.0.0".into(),
            instructions: None,
            capabilities: JsonValue(json!({})),
            has_tools: true,
            has_resources: true,
            has_prompts: true,
            can_subscribe: false,
            has_completions: false,
            has_logging: false,
        }
    }

    fn baseline(tools: Vec<ToolInfo>) -> Baseline {
        Baseline::new(&details(), tools, vec![], vec![], vec![])
    }

    fn resource(uri: &str) -> ResourceInfo {
        ResourceInfo {
            uri: uri.into(),
            name: "r".into(),
            title: None,
            description: None,
            mime_type: None,
        }
    }

    fn template(uri: &str) -> ResourceTemplateInfo {
        ResourceTemplateInfo {
            uri_template: uri.into(),
            name: "t".into(),
            title: None,
            description: None,
            mime_type: None,
        }
    }

    fn prompt(arguments: &[(&str, bool)]) -> PromptInfo {
        PromptInfo {
            name: "p".into(),
            title: None,
            description: None,
            arguments: arguments
                .iter()
                .map(|(name, required)| explorer::PromptArgumentInfo {
                    name: (*name).into(),
                    description: None,
                    required: *required,
                })
                .collect(),
        }
    }

    fn prompts(prompts: Vec<PromptInfo>) -> Baseline {
        Baseline::new(&details(), vec![], vec![], vec![], prompts)
    }

    /// An object schema with one property `p`.
    fn object(p: Value) -> Value {
        json!({"type": "object", "properties": {"p": p}})
    }

    fn input(old: Value, new: Value) -> Vec<Change> {
        compare(
            &baseline(vec![tool("t", old)]),
            &baseline(vec![tool("t", new)]),
        )
        .changes
    }

    fn output(old: Value, new: Value) -> Vec<Change> {
        let with = |schema: Value| {
            let mut t = tool("t", json!({"type": "object"}));
            t.output_schema = Some(JsonValue(schema));
            baseline(vec![t])
        };
        compare(&with(old), &with(new)).changes
    }

    fn impacts(changes: &[Change]) -> Vec<Impact> {
        changes.iter().map(|c| c.impact).collect()
    }

    /// The change is found at the top, in a nested object, and in the items of an array.
    #[track_caller]
    fn assert_everywhere(old: Value, new: Value, expected: Impact) {
        let array = |s: &Value| json!({"type": "array", "items": s});
        for (old, new) in [
            (object(old.clone()), object(new.clone())),
            (object(object(old.clone())), object(object(new.clone()))),
            (object(array(&old)), object(array(&new))),
            (
                object(array(&object(old.clone()))),
                object(array(&object(new.clone()))),
            ),
        ] {
            let changes = input(old.clone(), new.clone());
            assert_eq!(impacts(&changes), [expected], "{old} -> {new}: {changes:?}");
        }
    }

    #[test]
    fn the_file_has_its_format_and_sorted_definitions() {
        let baseline = Baseline::new(
            &details(),
            vec![tool("b", json!({})), tool("a", json!({}))],
            vec![resource("x:2"), resource("x:1")],
            vec![template("x:{b}"), template("x:{a}")],
            vec![prompt(&[])],
        );
        let text = baseline.to_file_text().unwrap();
        let file: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(file["format"], "mcp-studio-baseline");
        assert_eq!(file["version"], 1);
        assert_eq!(file["server"], json!({"name": "srv", "version": "1.0.0"}));
        assert_eq!(file["protocolVersion"], "2025-11-25");
        assert_eq!(file["tools"][0]["name"], "a");
        assert_eq!(file["resources"][0]["uri"], "x:1");
        assert_eq!(file["resourceTemplates"][0]["uriTemplate"], "x:{a}");
        assert_eq!(file["prompts"][0]["name"], "p");
        assert!(text.ends_with("}\n") && text.lines().count() > 20);
    }

    #[test]
    fn an_unchanged_server_gives_the_same_bytes() {
        let one = tool(
            "a",
            json!({"type": "object", "required": ["x", "y"], "properties":
                {"x": {"enum": ["1", "2"]}, "y": {"type": ["string", "null"]}}}),
        );
        let other = tool(
            "a",
            json!({"properties": {"y": {"type": ["null", "string"]}, "x": {"enum": ["2", "1"]}},
                "required": ["y", "x"], "type": "object"}),
        );
        let b = tool("b", json!({}));
        let first = baseline(vec![one, b.clone()]);
        let second = baseline(vec![b, other]);
        assert_eq!(
            first.to_file_text().unwrap(),
            second.to_file_text().unwrap()
        );
        assert_eq!(compare(&first, &second).changes, []);
    }

    #[test]
    fn the_order_of_a_default_value_is_kept() {
        let schema = canonical_schema(&object(json!({"default": {"required": ["b", "a"]}})));
        assert_eq!(
            schema.0["properties"]["p"]["default"]["required"],
            json!(["b", "a"])
        );
    }

    #[test]
    fn a_written_file_is_read_back_and_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("baseline.json");
        baseline(vec![]).write(&path).unwrap();
        let next = baseline(vec![tool("a", object(json!({"type": "string"})))]);
        next.write(&path).unwrap();
        assert_eq!(Baseline::read(&path).unwrap(), next);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_failed_write_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        // A directory cannot be replaced by a file.
        let path = dir.path().join("taken");
        std::fs::create_dir_all(path.join("child")).unwrap();
        let error = baseline(vec![]).write(&path).unwrap_err().to_string();
        assert!(error.contains("cannot write the baseline"), "{error}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn only_a_tool_with_a_ui_has_it_in_the_file() {
        let plain = tool("a", json!({"type": "object"}));
        let text = baseline(vec![plain.clone()]).to_file_text().unwrap();
        // The tool as it was written before there was `ui`.
        assert!(text.contains("\"annotations\": null\n    }"), "{text}");
        assert!(!text.contains("\"ui\""), "{text}");

        let mut with_ui = plain;
        with_ui.ui = ToolUi::from_meta(
            json!({"ui": {"resourceUri": "ui://a"}})
                .as_object()
                .unwrap(),
        );
        let written = baseline(vec![with_ui.clone()]);
        let read = Baseline::parse(&written.to_file_text().unwrap()).unwrap();
        assert_eq!(read.tools[0].ui, with_ui.ui);
    }

    #[test]
    fn a_baseline_without_calls_keeps_its_bytes() {
        // As written before baselines could hold calls.
        let text = r#"{
  "format": "mcp-studio-baseline",
  "version": 1,
  "server": {
    "name": "srv",
    "version": "1.0.0"
  },
  "protocolVersion": "2025-11-25",
  "tools": [],
  "resources": [],
  "resourceTemplates": [],
  "prompts": []
}
"#;
        assert_eq!(Baseline::parse(text).unwrap().to_file_text().unwrap(), text);
        assert_eq!(baseline(vec![]).to_file_text().unwrap(), text);
    }

    #[test]
    fn a_wrong_path_to_ignore_refuses_the_file() {
        let mut saved = baseline(vec![]);
        saved.ignore = vec!["content".into()];
        let error = Baseline::parse(&saved.to_file_text().unwrap()).unwrap_err();
        assert!(error.to_string().contains("\"content\""), "{error}");
    }

    #[test]
    fn an_unknown_format_is_refused_by_name() {
        let error = Baseline::parse(r#"{"format": "other-thing", "version": 1}"#)
            .unwrap_err()
            .to_string();
        assert!(error.contains("format \"other-thing\""), "{error}");
    }

    #[test]
    fn a_newer_version_is_refused_by_name() {
        let error = Baseline::parse(r#"{"format": "mcp-studio-baseline", "version": 2}"#)
            .unwrap_err()
            .to_string();
        assert!(error.contains("version 2"), "{error}");
    }

    #[test]
    fn a_file_without_its_lists_is_refused() {
        for text in [
            "",
            "[]",
            r#"{"format": "mcp-studio-baseline", "version": 1}"#,
        ] {
            assert!(Baseline::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_removed_tool_is_breaking() {
        let changes = compare(&baseline(vec![tool("t", json!({}))]), &baseline(vec![])).changes;
        assert_eq!(impacts(&changes), [Impact::Breaking]);
        assert_eq!(changes[0].kind, ChangeKind::Removed);
        assert_eq!(changes[0].name, "t");
    }

    #[test]
    fn a_removed_resource_or_template_is_breaking() {
        let full = Baseline::new(
            &details(),
            vec![],
            vec![resource("x:1")],
            vec![template("x:{a}")],
            vec![],
        );
        let changes = compare(&full, &baseline(vec![])).changes;
        assert_eq!(impacts(&changes), [Impact::Breaking, Impact::Breaking]);
        let added = compare(&baseline(vec![]), &full).changes;
        assert_eq!(impacts(&added), [Impact::Compatible, Impact::Compatible]);
    }

    #[test]
    fn a_removed_prompt_is_breaking() {
        let changes = compare(&prompts(vec![prompt(&[])]), &prompts(vec![])).changes;
        assert_eq!(impacts(&changes), [Impact::Breaking]);
    }

    #[test]
    fn a_new_required_field_is_breaking() {
        let new = json!({"type": "object", "properties": {"n": {}}, "required": ["n"]});
        for (old, new) in [
            (json!({"type": "object"}), new.clone()),
            (object(json!({"type": "object"})), object(new.clone())),
            (
                object(json!({"type": "array", "items": {"type": "object"}})),
                object(json!({"type": "array", "items": new})),
            ),
        ] {
            let changes = input(old, new);
            // The added property is listed too; the requirement is what breaks.
            assert_eq!(impacts(&changes), [Impact::Compatible, Impact::Breaking]);
            assert_eq!(changes[1].message, "\"n\" became required");
        }
    }

    #[test]
    fn a_new_required_prompt_argument_is_breaking() {
        for (old, new) in [
            (vec![], vec![("a", true)]),
            (vec![("a", false)], vec![("a", true)]),
            (vec![("a", false)], vec![]),
        ] {
            let changes =
                compare(&prompts(vec![prompt(&old)]), &prompts(vec![prompt(&new)])).changes;
            assert_eq!(impacts(&changes), [Impact::Breaking], "{old:?} {new:?}");
        }
        for (old, new) in [
            (vec![], vec![("a", false)]),
            (vec![("a", true)], vec![("a", false)]),
        ] {
            let changes =
                compare(&prompts(vec![prompt(&old)]), &prompts(vec![prompt(&new)])).changes;
            assert_eq!(impacts(&changes), [Impact::Compatible], "{old:?} {new:?}");
        }
    }

    #[test]
    fn a_removed_property_is_breaking() {
        assert_everywhere(
            json!({"type": "object", "properties": {"n": {}}}),
            json!({"type": "object"}),
            Impact::Breaking,
        );
    }

    #[test]
    fn a_narrowed_type_is_breaking() {
        for (old, new) in [
            (
                json!({"type": ["string", "null"]}),
                json!({"type": "string"}),
            ),
            (json!({"type": "number"}), json!({"type": "integer"})),
            (json!({"type": "string"}), json!({"type": "integer"})),
            (json!({}), json!({"type": "string"})),
        ] {
            assert_everywhere(old, new, Impact::Breaking);
        }
    }

    #[test]
    fn a_narrowed_enum_is_breaking() {
        assert_everywhere(
            json!({"enum": ["a", "b"]}),
            json!({"enum": ["a"]}),
            Impact::Breaking,
        );
        assert_everywhere(json!({}), json!({"enum": ["a"]}), Impact::Breaking);
        assert_everywhere(json!({}), json!({"const": "a"}), Impact::Breaking);
    }

    #[test]
    fn a_lowered_maximum_is_breaking() {
        for key in [
            "maximum",
            "exclusiveMaximum",
            "maxLength",
            "maxItems",
            "maxProperties",
        ] {
            assert_everywhere(json!({key: 9}), json!({key: 5}), Impact::Breaking);
            assert_everywhere(json!({}), json!({key: 5}), Impact::Breaking);
            assert_everywhere(json!({key: 5}), json!({key: 9}), Impact::Compatible);
        }
    }

    #[test]
    fn a_raised_minimum_is_breaking() {
        for key in [
            "minimum",
            "exclusiveMinimum",
            "minLength",
            "minItems",
            "minProperties",
        ] {
            assert_everywhere(json!({key: 1}), json!({key: 5}), Impact::Breaking);
            assert_everywhere(json!({}), json!({key: 5}), Impact::Breaking);
            assert_everywhere(json!({key: 5}), json!({key: 1}), Impact::Compatible);
        }
    }

    #[test]
    fn closing_additional_properties_is_breaking() {
        assert_everywhere(
            json!({"type": "object"}),
            json!({"type": "object", "additionalProperties": false}),
            Impact::Breaking,
        );
        assert_everywhere(
            json!({"additionalProperties": {"type": "string"}}),
            json!({"additionalProperties": false}),
            Impact::Breaking,
        );
    }

    #[test]
    fn a_new_tool_is_compatible() {
        let changes = compare(&baseline(vec![]), &baseline(vec![tool("t", json!({}))])).changes;
        assert_eq!(impacts(&changes), [Impact::Compatible]);
        assert_eq!(changes[0].kind, ChangeKind::Added);
    }

    #[test]
    fn a_new_optional_field_is_compatible() {
        for field in [
            json!({"type": "string"}),
            json!({"anyOf": [{"type": "string"}, {"type": "null"}]}),
        ] {
            assert_everywhere(
                json!({"type": "object"}),
                json!({"type": "object", "properties": {"n": field}}),
                Impact::Compatible,
            );
        }
    }

    #[test]
    fn a_new_property_that_is_forbidden_is_breaking() {
        assert_everywhere(
            json!({"type": "object"}),
            json!({"type": "object", "properties": {"n": false}}),
            Impact::Breaking,
        );
    }

    #[test]
    fn a_widened_type_or_enum_is_compatible() {
        assert_everywhere(
            json!({"type": "integer"}),
            json!({"type": "number"}),
            Impact::Compatible,
        );
        assert_everywhere(json!({"type": "string"}), json!({}), Impact::Compatible);
        assert_everywhere(
            json!({"enum": ["a"]}),
            json!({"enum": ["a", "b"]}),
            Impact::Compatible,
        );
    }

    #[test]
    fn a_changed_description_or_title_is_listed_as_compatible() {
        for key in ["description", "title"] {
            assert_everywhere(json!({key: "a"}), json!({key: "b"}), Impact::Compatible);
        }
        let old = tool("t", json!({}));
        let mut new = old.clone();
        new.title = Some("T".into());
        new.description = Some("Does something else".into());
        let changes = compare(&baseline(vec![old]), &baseline(vec![new])).changes;
        assert_eq!(impacts(&changes), [Impact::Compatible, Impact::Compatible]);
        assert_eq!(changes[1].path, "description");
        assert_eq!(changes[1].message, "description changed");
    }

    #[test]
    fn for_the_output_the_direction_is_reversed() {
        let both = json!({"type": "object", "properties": {"a": {}, "b": {}}, "required": ["a"]});
        let removed = json!({"type": "object", "properties": {"a": {}}, "required": ["a"]});
        let optional = json!({"type": "object", "properties": {"a": {}, "b": {}}});
        for new in [removed, optional.clone()] {
            assert_eq!(impacts(&output(both.clone(), new)), [Impact::Breaking]);
        }
        assert_eq!(impacts(&output(optional, both)), [Impact::Compatible]);
        for (old, new, expected) in [
            (
                json!({"type": "string"}),
                json!({"type": ["string", "null"]}),
                Impact::Breaking,
            ),
            (
                json!({"type": ["string", "null"]}),
                json!({"type": "string"}),
                Impact::Compatible,
            ),
            (
                json!({"maximum": 5}),
                json!({"maximum": 9}),
                Impact::Breaking,
            ),
            (
                json!({"additionalProperties": false}),
                json!({}),
                Impact::Breaking,
            ),
            (
                json!({"additionalProperties": false}),
                json!({"additionalProperties": false, "properties": {"n": {}}}),
                Impact::Breaking,
            ),
        ] {
            assert_eq!(impacts(&output(old, new)), [expected]);
        }
    }

    #[test]
    fn a_removed_output_schema_is_breaking() {
        let mut with = tool("t", json!({}));
        with.output_schema = Some(JsonValue(json!({"type": "object"})));
        let with = baseline(vec![with]);
        let without = baseline(vec![tool("t", json!({}))]);
        assert_eq!(
            impacts(&compare(&with, &without).changes),
            [Impact::Breaking]
        );
        assert_eq!(
            impacts(&compare(&without, &with).changes),
            [Impact::Compatible]
        );
    }

    #[test]
    fn what_the_rules_do_not_understand_is_unknown() {
        let a = json!({"type": "string"});
        let b = json!({"type": "integer"});
        for (old, new) in [
            (json!({"$ref": "#/$defs/a"}), json!({"$ref": "#/$defs/b"})),
            (json!({"oneOf": [a]}), json!({"oneOf": [a, b]})),
            (json!({"anyOf": [a, b]}), json!({"anyOf": [a]})),
            (json!({}), json!({"$ref": "#/$defs/a"})),
            (json!({"pattern": "a"}), json!({"pattern": "b"})),
            (json!({"type": 1}), json!({"type": 2})),
            (json!({"items": [a]}), json!({"items": [b]})),
        ] {
            assert_everywhere(old.clone(), new.clone(), Impact::Unknown);
            let changes = output(old, new);
            assert_eq!(impacts(&changes), [Impact::Unknown]);
            assert_eq!(changes[0].message, "unknown, please check");
        }
        for keyword in ["items", "additionalProperties"] {
            let changes = input(json!({}), json!({keyword: {"$ref": "#/$defs/a"}}));
            assert_eq!(impacts(&changes), [Impact::Unknown]);
        }
    }

    #[test]
    fn a_changed_definition_behind_a_ref_is_unknown() {
        let schema = |t: &str| json!({"$ref": "#/$defs/a", "$defs": {"a": {"type": t}}});
        assert_eq!(
            impacts(&input(schema("string"), schema("integer"))),
            [Impact::Unknown]
        );
    }

    #[test]
    fn a_name_listed_twice_is_unknown_when_it_changes() {
        let twice = |d: Value| baseline(vec![tool("t", json!({})), tool("t", d)]);
        let same = twice(json!({"type": "object"}));
        assert_eq!(compare(&same, &same.clone()).changes, []);
        let changes = compare(&same, &twice(json!({"type": "string"}))).changes;
        assert_eq!(impacts(&changes), [Impact::Unknown]);
    }

    #[test]
    fn the_server_and_resource_details_are_compared() {
        let mut old = baseline(vec![]);
        old.resources = vec![resource("x:1")];
        old.resources[0].mime_type = Some("text/plain".into());
        let mut new = old.clone();
        new.server.version = "2.0.0".into();
        new.protocol_version = "2026-07-28".into();
        new.resources[0].mime_type = Some("application/json".into());
        assert_eq!(
            impacts(&compare(&old, &new).changes),
            [Impact::Compatible, Impact::Unknown, Impact::Unknown]
        );
    }

    #[test]
    fn tokens_are_given_per_tool_and_for_the_server() {
        let kept = tool("kept", json!({}));
        let mut grown = kept.clone();
        grown.description = Some("A much longer description of what this tool does".into());
        let before = [kept, tool("gone", json!({}))];
        let after = [grown, tool("new", json!({}))];
        let comparison = compare(&baseline(before.to_vec()), &baseline(after.to_vec()));
        let cost = |t: &ToolInfo| context_cost(std::slice::from_ref(t), None).tokens;
        let row = |name: &str, before, after| ToolTokens {
            name: name.into(),
            before,
            after,
        };
        assert_eq!(
            comparison.tools,
            [
                row("gone", Some(cost(&before[1])), None),
                row("kept", Some(cost(&before[0])), Some(cost(&after[0]))),
                row("new", None, Some(cost(&after[1]))),
            ]
        );
        assert_eq!(
            comparison.tokens_before,
            cost(&before[0]) + cost(&before[1])
        );
        assert_eq!(comparison.tokens_after, cost(&after[0]) + cost(&after[1]));
        assert!(comparison.tokens_after > comparison.tokens_before);
    }

    #[test]
    fn a_comparison_carries_both_sides() {
        let before = baseline(vec![tool("gone", json!({}))]);
        let after = baseline(vec![tool("new", json!({}))]);
        let result = BaselineComparison::new(before.clone(), after.clone());
        assert_eq!(result.comparison, compare(&before, &after));
        assert_eq!((result.before, result.after), (before, after));
    }
}
