//! The calls of a baseline: saved requests that are run when the baseline is saved and again when a
//! server is compared with it, and the comparison of the two responses.
//!
//! Every call is a real tool call, so it runs only when the user selected it. Arguments are stored
//! as saved, with their `{{variables}}`; responses are masked like every file that can be shared.

use std::{
    collections::{hash_map::DefaultHasher, BTreeSet},
    hash::{Hash, Hasher},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;

use super::{sort_keys, Baseline, Change, ChangeKind, ChangeSubject, Impact};
use crate::{
    collections::{Collections, SavedRequest},
    db::{new_id, DbError, DbResult},
    explorer::ToolInfo,
    model::JsonValue,
    placeholders::{placeholders_in, resolve_json},
    session::{SessionManager, ToolCallRequest},
};

/// How long one call of a baseline may take.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(60);

/// One call of a baseline with the response it had when the baseline was saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BaselineCall {
    /// The name of the saved request the call was taken from.
    pub name: String,
    pub tool: String,
    /// As saved: `{{variables}}` are not resolved.
    pub arguments: JsonValue,
    /// Compare values, not only the structure.
    #[serde(default)]
    pub exact: bool,
    /// JSON pointers into the response that are not compared; `*` stands for one level.
    #[serde(default)]
    pub ignore: Vec<String>,
    /// The tool reported an error, or the server refused the call.
    #[serde(default)]
    pub failed: bool,
    /// The masked `CallToolResult`; null when the server refused the call.
    pub response: JsonValue,
}

/// A saved request that can become a call of a baseline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CallOffer {
    pub request_id: String,
    pub name: String,
    pub tool: String,
    pub arguments: JsonValue,
    /// The server says the tool has `readOnlyHint: true`.
    pub read_only: bool,
}

/// A request the user selected to save with a baseline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SaveCall {
    pub request_id: String,
    pub exact: bool,
    pub ignore: Vec<String>,
}

/// A call of a baseline file, for the user to confirm before it runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlannedCall {
    pub index: u32,
    pub name: String,
    pub tool: String,
    pub arguments: JsonValue,
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CallPlan {
    /// Identifies the content of the file, so that only the calls the user saw are run.
    pub revision: String,
    pub calls: Vec<PlannedCall>,
}

/// The calls of a [`CallPlan`] the user confirmed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmedCalls {
    pub revision: String,
    pub indices: Vec<u32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SaveReport {
    pub calls: u32,
    /// Calls that failed and are stored as failing.
    pub failed: u32,
}

/// The two sides of a change in a response; missing where the field does not exist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ResponseValues {
    pub before: Option<JsonValue>,
    pub after: Option<JsonValue>,
}

/// What a call answered now.
pub(super) struct Answer {
    failed: bool,
    response: Value,
    /// Why the server refused the call, masked.
    error: Option<String>,
}

/// Runs the calls of one baseline for a connected server.
pub struct CallRunner<'a> {
    pub sessions: &'a SessionManager,
    pub server_id: &'a str,
    pub environment_id: Option<&'a str>,
    pub timeout: Duration,
}

impl CallRunner<'_> {
    /// The `tools/call` requests of the collections that belong to the server.
    pub async fn offers(&self, collections: &Collections) -> DbResult<Vec<CallOffer>> {
        let requests = tool_requests(collections, self.server_id).await?;
        if requests.is_empty() {
            return Ok(vec![]);
        }
        let tools = self.sessions.list_tools(self.server_id).await?;
        Ok(requests
            .into_iter()
            .map(|(request, tool)| CallOffer {
                request_id: request.id,
                name: request.input.name,
                read_only: read_only(&tools, &tool),
                tool,
                arguments: request.input.arguments,
            })
            .collect())
    }

    /// The definitions of the server together with the selected calls, run one after the other.
    /// Nothing is called when one of the requests cannot be saved.
    pub async fn baseline(
        &self,
        collections: &Collections,
        selected: &[SaveCall],
        ignore: Vec<String>,
    ) -> DbResult<Baseline> {
        check_pointers(&ignore)?;
        let requests = tool_requests(collections, self.server_id).await?;
        let mut calls = vec![];
        let mut seen = BTreeSet::new();
        for save in selected {
            if !seen.insert(&save.request_id) {
                continue;
            }
            check_pointers(&save.ignore)?;
            let (request, tool) = requests
                .iter()
                .find(|(r, _)| r.id == save.request_id)
                .ok_or_else(|| DbError::NotFound(format!("request {}", save.request_id)))?;
            calls.push(BaselineCall {
                name: request.input.name.clone(),
                tool: tool.clone(),
                arguments: request.input.arguments.clone(),
                exact: save.exact,
                ignore: save.ignore.clone(),
                failed: false,
                response: JsonValue::default(),
            });
        }
        let mut baseline = Baseline::capture(&self.sessions.peer(self.server_id)?).await?;
        baseline.calls = self.record(calls).await?;
        baseline.ignore = ignore;
        Ok(baseline.normalized())
    }

    /// Runs the calls one after the other and returns them with the responses they have now.
    /// Nothing is called when one of them cannot be saved.
    pub async fn record(&self, mut calls: Vec<BaselineCall>) -> DbResult<Vec<BaselineCall>> {
        self.check_variables(&calls).await?;
        self.refuse_secrets(&calls).await?;
        for call in &mut calls {
            let answer = self.run(call).await?.ok_or_else(|| {
                DbError::Invalid(format!(
                    "the call \"{}\" took longer than {} seconds, no baseline saved",
                    call.name,
                    self.timeout.as_secs()
                ))
            })?;
            call.failed = answer.failed;
            call.response = JsonValue(answer.response);
        }
        Ok(calls)
    }

    /// Runs every call of `before`. For each it returns the tool and what differs from the stored
    /// response, in the order of the calls. `mask` hides what the caller knows to be secret and
    /// this crate does not; the stored and the new response both pass through it, so that a masked
    /// value is not reported as changed.
    pub async fn compare_each(
        &self,
        before: &Baseline,
        mask: impl Fn(&Value) -> Value,
    ) -> DbResult<Vec<(String, Vec<Change>)>> {
        self.check_variables(&before.calls).await?;
        let mut results = vec![];
        for call in &before.calls {
            let mut stored = call.clone();
            stored.response.0 = mask(&call.response.0);
            let mut answer = self.answer(call).await?;
            answer.response = mask(&answer.response);
            let mut changes = vec![];
            compare_call(&stored, &answer, &before.ignore, &mut changes);
            results.push((call.tool.clone(), changes));
        }
        Ok(results)
    }

    /// Runs the confirmed calls of `before` and compares their responses. Returns the changes and
    /// the names of the calls that were not run.
    pub(super) async fn compare(
        &self,
        before: &Baseline,
        confirmed: Option<&ConfirmedCalls>,
    ) -> DbResult<(Vec<Change>, Vec<String>)> {
        let mut selected = BTreeSet::new();
        if let Some(confirmed) = confirmed {
            if confirmed.revision != revision(before)? {
                return Err(DbError::Invalid(
                    "the baseline file changed since its calls were listed, compare again".into(),
                ));
            }
            selected.extend(confirmed.indices.iter().map(|&i| i as usize));
        }
        let calls: Vec<_> = selected
            .iter()
            .filter_map(|&i| before.calls.get(i))
            .cloned()
            .collect();
        self.check_variables(&calls).await?;

        let mut changes = vec![];
        for call in &calls {
            self.run_and_compare(call, &before.ignore, &mut changes)
                .await?;
        }
        let not_run = before
            .calls
            .iter()
            .enumerate()
            .filter(|(i, _)| !selected.contains(i))
            .map(|(_, call)| call.name.clone())
            .collect();
        Ok((changes, not_run))
    }

    async fn run_and_compare(
        &self,
        call: &BaselineCall,
        ignore_in_all: &[String],
        changes: &mut Vec<Change>,
    ) -> DbResult<()> {
        let answer = self.answer(call).await?;
        compare_call(call, &answer, ignore_in_all, changes);
        Ok(())
    }

    /// One call; taking longer than the timeout is a failure too.
    async fn answer(&self, call: &BaselineCall) -> DbResult<Answer> {
        Ok(self.run(call).await?.unwrap_or_else(|| Answer {
            failed: true,
            response: Value::Null,
            error: Some(format!(
                "no answer within {} seconds",
                self.timeout.as_secs()
            )),
        }))
    }

    /// A variable the environment lacks, or a secret missing from the keyring, is a mistake of
    /// the setup, not a failing tool.
    async fn check_variables(&self, calls: &[BaselineCall]) -> DbResult<()> {
        // Without calls nothing needs the environment.
        if calls.is_empty() {
            return Ok(());
        }
        let variables = self
            .sessions
            .variables(self.server_id, self.environment_id)
            .await?;
        for call in calls {
            resolve_json(&call.arguments.0, &variables)?;
        }
        Ok(())
    }

    /// Arguments are stored as they are, so one that holds a secret cannot be stored.
    async fn refuse_secrets(&self, calls: &[BaselineCall]) -> DbResult<()> {
        for call in calls {
            let plain = without_placeholders(&call.arguments.0);
            let mut masked = [plain.clone()];
            self.sessions
                .mask_for_file(self.server_id, &mut masked)
                .await?;
            if masked[0] != plain {
                return Err(DbError::Invalid(format!(
                    "the arguments of \"{}\" hold a secret; put it in an environment variable and \
                     write {{{{name}}}} instead",
                    call.name
                )));
            }
        }
        Ok(())
    }

    /// One call; `None` when it took longer than the timeout. A lost connection says nothing
    /// about the tool, so it is an error and not an answer.
    async fn run(&self, call: &BaselineCall) -> DbResult<Option<Answer>> {
        // Fails here when an earlier call cost the connection.
        self.sessions.peer(self.server_id).map_err(|error| {
            DbError::Connection(format!(
                "the call \"{}\" was not run, the server is not connected: {error}",
                call.name
            ))
        })?;
        let call_id = new_id();
        let request = ToolCallRequest {
            server_id: self.server_id.to_owned(),
            tool_name: call.tool.clone(),
            arguments: call.arguments.clone(),
            environment_id: self.environment_id.map(str::to_owned),
            call_id: call_id.clone(),
        };
        let running = self.sessions.call_tool(request);
        tokio::pin!(running);
        let outcome = match tokio::time::timeout(self.timeout, &mut running).await {
            Ok(outcome) => outcome,
            Err(_) => {
                // Tells the server to stop, and lets the call end in the history.
                if self.sessions.cancel_call(&call_id) {
                    let _ = running.await;
                }
                return Ok(None);
            }
        };
        let lost = matches!(outcome, Err(DbError::ConnectionLost(_)));
        let (failed, response, error) = match outcome {
            Ok(done) if done.cancelled => return Ok(None),
            Ok(done) => (done.is_error, done.result.0, None),
            Err(error) => (true, Value::Null, Some(error.to_string())),
        };
        let mut masked = [response, error.map_or(Value::Null, Value::String)];
        self.sessions
            .mask_for_file(self.server_id, &mut masked)
            .await?;
        let [response, error] = masked;
        if lost {
            return Err(DbError::ConnectionLost(format!(
                "the connection was lost in the call \"{}\": {}",
                call.name,
                error.as_str().unwrap_or_default()
            )));
        }
        Ok(Some(Answer {
            failed,
            response: sort_keys(&response),
            error: error.as_str().map(str::to_owned),
        }))
    }
}

async fn tool_requests(
    collections: &Collections,
    server_id: &str,
) -> DbResult<Vec<(SavedRequest, String)>> {
    Ok(collections
        .tree()
        .await?
        .requests
        .into_iter()
        .filter(|r| r.input.server_id == server_id && r.input.method == "tools/call")
        .filter_map(|r| r.input.tool_name.clone().map(|tool| (r, tool)))
        .collect())
}

/// Every tool of this name is marked as read-only.
fn read_only(tools: &[ToolInfo], name: &str) -> bool {
    let mut named = tools.iter().filter(|t| t.name == name).peekable();
    named.peek().is_some()
        && named.all(|t| {
            t.annotations
                .as_ref()
                .is_some_and(|a| a.0["readOnlyHint"] == true)
        })
}

/// The calls of a baseline, to be confirmed against the tools the server lists now.
pub fn plan(before: &Baseline, tools: &[ToolInfo]) -> DbResult<CallPlan> {
    Ok(CallPlan {
        revision: revision(before)?,
        calls: before
            .calls
            .iter()
            .zip(0..)
            .map(|(call, index)| PlannedCall {
                index,
                name: call.name.clone(),
                tool: call.tool.clone(),
                arguments: call.arguments.clone(),
                read_only: read_only(tools, &call.tool),
            })
            .collect(),
    })
}

fn revision(baseline: &Baseline) -> DbResult<String> {
    let mut hasher = DefaultHasher::new();
    baseline.to_file_text()?.hash(&mut hasher);
    Ok(format!("{:016x}", hasher.finish()))
}

fn without_placeholders(value: &Value) -> Value {
    match value {
        Value::String(text) => {
            let empty = placeholders_in(text)
                .into_iter()
                .map(|name| (name, String::new()))
                .collect();
            // Every name has a value, so this cannot fail.
            crate::placeholders::resolve_str(text, &empty)
                .map_or_else(|_| value.clone(), Value::String)
        }
        Value::Array(items) => Value::Array(items.iter().map(without_placeholders).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), without_placeholders(v)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// A path to ignore is a JSON pointer below the top of the response.
pub(super) fn check_pointers(pointers: &[String]) -> DbResult<()> {
    match pointers.iter().find(|p| !p.starts_with('/')) {
        Some(wrong) => Err(DbError::Invalid(format!(
            "\"{wrong}\" is not a JSON pointer to ignore, it has to start with \"/\""
        ))),
        None => Ok(()),
    }
}

fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

/// The paths of a response that are not compared. They are checked while comparing, so that the
/// other elements of a list keep their positions.
struct Ignored<'a>(Vec<Vec<&'a str>>);

impl<'a> Ignored<'a> {
    fn new(pointers: impl Iterator<Item = &'a String>) -> Self {
        Self(pointers.map(|p| p.split('/').skip(1).collect()).collect())
    }

    fn covers(&self, at: &[String]) -> bool {
        self.0.iter().any(|pattern| {
            pattern.len() == at.len() && pattern.iter().zip(at).all(|(p, s)| *p == "*" || p == s)
        })
    }
}

fn pointer(at: &[String]) -> String {
    at.iter().map(|segment| format!("/{segment}")).collect()
}

fn child(at: &[String], segment: String) -> Vec<String> {
    let mut at = at.to_vec();
    at.push(segment);
    at
}

/// A value of a response with where it was found.
struct Found<'v> {
    at: Vec<String>,
    value: &'v Value,
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

struct Differences<'a> {
    call: &'a str,
    list: &'a mut Vec<Change>,
    ignored: Ignored<'a>,
}

impl Differences<'_> {
    fn push(
        &mut self,
        kind: ChangeKind,
        path: &str,
        impact: Impact,
        message: impl Into<String>,
        before: Option<&Value>,
        after: Option<&Value>,
    ) {
        self.list.push(Change {
            kind,
            subject: ChangeSubject::Call,
            name: self.call.to_owned(),
            path: path.to_owned(),
            impact,
            message: message.into(),
            values: Some(ResponseValues {
                before: before.cloned().map(JsonValue),
                after: after.cloned().map(JsonValue),
            }),
        });
    }

    fn missing(&mut self, path: &str, before: &Value) {
        let kind = ChangeKind::Removed;
        self.push(
            kind,
            path,
            Impact::Breaking,
            "field missing",
            Some(before),
            None,
        );
    }

    fn added(&mut self, path: &str, after: &Value) {
        let kind = ChangeKind::Added;
        self.push(
            kind,
            path,
            Impact::Compatible,
            "field added",
            None,
            Some(after),
        );
    }

    fn type_changed(&mut self, path: &str, before: &Value, after: &Value, types: (&str, &str)) {
        let message = format!("type changed from {} to {}", types.0, types.1);
        let kind = ChangeKind::Changed;
        self.push(
            kind,
            path,
            Impact::Breaking,
            message,
            Some(before),
            Some(after),
        );
    }

    fn exact(&mut self, at: &mut Vec<String>, before: &Value, after: &Value) {
        match (before, after) {
            (Value::Object(a), Value::Object(b)) => {
                let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
                for key in keys {
                    self.exact_child(at, escape(key), a.get(key), b.get(key));
                }
            }
            (Value::Array(a), Value::Array(b)) => {
                for i in 0..a.len().max(b.len()) {
                    self.exact_child(at, i.to_string(), a.get(i), b.get(i));
                }
            }
            (a, b) if a == b => {}
            (a, b) if type_name(a) != type_name(b) => {
                self.type_changed(&pointer(at), a, b, (type_name(a), type_name(b)));
            }
            (a, b) => self.push(
                ChangeKind::Changed,
                &pointer(at),
                Impact::Breaking,
                "value changed",
                Some(a),
                Some(b),
            ),
        }
    }

    fn exact_child(
        &mut self,
        at: &mut Vec<String>,
        segment: String,
        before: Option<&Value>,
        after: Option<&Value>,
    ) {
        at.push(segment);
        if !self.ignored.covers(at) {
            match (before, after) {
                (Some(a), Some(b)) => self.exact(at, a, b),
                (Some(a), None) => self.missing(&pointer(at), a),
                (None, Some(b)) => self.added(&pointer(at), b),
                (None, None) => {}
            }
        }
        at.pop();
    }

    /// The values of `key` in the objects, and whether one of the objects lacks it.
    fn field<'v>(&self, objects: &[&Found<'v>], key: &str) -> (Vec<Found<'v>>, bool) {
        let mut values = vec![];
        let mut lacking = false;
        for object in objects {
            let at = child(&object.at, escape(key));
            if self.ignored.covers(&at) {
                continue;
            }
            match object.value.get(key) {
                Some(value) => values.push(Found { at, value }),
                None => lacking = true,
            }
        }
        (values, lacking)
    }

    fn elements<'v>(&self, values: &[Found<'v>]) -> Vec<Found<'v>> {
        values
            .iter()
            .filter_map(|found| Some((found, found.value.as_array()?)))
            .flat_map(|(found, items)| {
                items.iter().enumerate().map(|(i, value)| Found {
                    at: child(&found.at, i.to_string()),
                    value,
                })
            })
            .filter(|element| !self.ignored.covers(&element.at))
            .collect()
    }

    /// Compares the shapes of all values found at one path. The elements of a list are one path,
    /// `*`, so that the number and the order of results do not count.
    fn structure(&mut self, path: &str, before: &[Found<'_>], after: &[Found<'_>]) {
        let types = |values: &[Found<'_>]| -> BTreeSet<&'static str> {
            values.iter().map(|v| type_name(v.value)).collect()
        };
        let (old, new) = (types(before), types(after));
        if let Some(unknown) = after.iter().find(|v| !old.contains(type_name(v.value))) {
            let join = |set: &BTreeSet<&str>| set.iter().copied().collect::<Vec<_>>().join(" or ");
            self.type_changed(
                path,
                before[0].value,
                unknown.value,
                (&join(&old), &join(&new)),
            );
        }

        let old_objects: Vec<_> = before.iter().filter(|v| v.value.is_object()).collect();
        let new_objects: Vec<_> = after.iter().filter(|v| v.value.is_object()).collect();
        if !old_objects.is_empty() && !new_objects.is_empty() {
            let keys: BTreeSet<&String> = old_objects
                .iter()
                .chain(&new_objects)
                .filter_map(|v| v.value.as_object())
                .flat_map(|map| map.keys())
                .collect();
            for key in keys {
                let at = format!("{path}/{}", escape(key));
                let (a, optional) = self.field(&old_objects, key);
                let (b, lacking) = self.field(&new_objects, key);
                match (a.first(), b.first()) {
                    (Some(first), Some(_)) => {
                        // A field every object had is one a client relies on.
                        if lacking && !optional {
                            self.missing(&at, first.value);
                        }
                        self.structure(&at, &a, &b);
                    }
                    (Some(first), None) if lacking => self.missing(&at, first.value),
                    (None, Some(first)) if optional => self.added(&at, first.value),
                    _ => {}
                }
            }
        }

        let (a, b) = (self.elements(before), self.elements(after));
        if !a.is_empty() && !b.is_empty() {
            self.structure(&format!("{path}/*"), &a, &b);
        }
    }
}

/// What differs between the stored response of a call and the one it has now.
pub(super) fn compare_call(
    call: &BaselineCall,
    now: &Answer,
    ignore_in_all: &[String],
    changes: &mut Vec<Change>,
) {
    let mut found = Differences {
        call: &call.name,
        list: changes,
        ignored: Ignored::new(call.ignore.iter().chain(ignore_in_all)),
    };
    let after = now
        .error
        .as_ref()
        .map_or_else(|| now.response.clone(), |e| Value::String(e.clone()));
    if now.failed != call.failed {
        let (impact, message) = if now.failed {
            (Impact::Breaking, "the call fails now")
        } else {
            (Impact::Compatible, "the call succeeds now")
        };
        let kind = ChangeKind::Changed;
        found.push(
            kind,
            "",
            impact,
            message,
            Some(&call.response.0),
            Some(&after),
        );
        return;
    }
    // A refused call has no response to compare.
    if call.response.0.is_null() || now.response.is_null() {
        return;
    }
    if call.exact {
        found.exact(&mut vec![], &call.response.0, &now.response);
    } else {
        let top = |value| [Found { at: vec![], value }];
        found.structure("", &top(&call.response.0), &top(&now.response));
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn call(response: Value, exact: bool, ignore: &[&str]) -> BaselineCall {
        BaselineCall {
            name: "c".into(),
            tool: "t".into(),
            arguments: JsonValue(json!({})),
            exact,
            ignore: ignore.iter().map(|p| (*p).to_owned()).collect(),
            failed: false,
            response: JsonValue(response),
        }
    }

    fn differences(
        call: &BaselineCall,
        failed: bool,
        response: Value,
        all: &[&str],
    ) -> Vec<(String, String, Impact)> {
        let now = Answer {
            failed,
            response,
            error: None,
        };
        let all: Vec<String> = all.iter().map(|p| (*p).to_owned()).collect();
        let mut changes = vec![];
        compare_call(call, &now, &all, &mut changes);
        changes
            .into_iter()
            .map(|c| (c.path, c.message, c.impact))
            .collect()
    }

    fn row(path: &str, message: &str, impact: Impact) -> (String, String, Impact) {
        (path.into(), message.into(), impact)
    }

    #[test]
    fn by_default_only_the_structure_is_compared() {
        let before = call(
            json!({"a": 1, "gone": "x", "list": [{"n": 1, "old": 2}, {"n": 2}], "t": "s"}),
            false,
            &[],
        );
        let now = json!({"a": 2, "new": true, "list": [{"n": 9}], "t": 5});
        assert_eq!(
            differences(&before, false, now, &[]),
            [
                row("/gone", "field missing", Impact::Breaking),
                row("/list/*/old", "field missing", Impact::Breaking),
                row("/new", "field added", Impact::Compatible),
                row("/t", "type changed from string to number", Impact::Breaking),
            ]
        );
    }

    #[test]
    fn the_number_and_order_of_list_elements_are_not_structure() {
        let before = call(json!({"l": [1, null, 3], "e": []}), false, &[]);
        let now = json!({"l": [7], "e": ["now"]});
        assert_eq!(differences(&before, false, now, &[]), []);
        let now = json!({"l": ["7"], "e": []});
        assert_eq!(
            differences(&before, false, now, &[]),
            [row(
                "/l/*",
                "type changed from null or number to string",
                Impact::Breaking
            )]
        );
    }

    #[test]
    fn a_field_some_elements_lack_now_is_missing() {
        let before = call(
            json!({"l": [{"id": 1, "name": "a"}, {"id": 2, "name": "b"}]}),
            false,
            &[],
        );
        let now = json!({"l": [{"id": 1, "name": "a"}, {"id": 2}]});
        assert_eq!(
            differences(&before, false, now, &[]),
            [row("/l/*/name", "field missing", Impact::Breaking)]
        );
    }

    #[test]
    fn a_field_that_was_optional_may_be_lacking() {
        let before = call(
            json!({"l": [{"id": 1, "name": "a"}, {"id": 2}]}),
            false,
            &[],
        );
        let now = json!({"l": [{"id": 3}, {"id": 4, "name": "d"}, {"id": 5}]});
        assert_eq!(differences(&before, false, now, &[]), []);
    }

    #[test]
    fn an_ignored_field_of_one_element_does_not_make_it_optional() {
        let before = json!({"l": [{"id": 1, "v": 1}, {"id": 2, "v": 2}]});
        let before = call(before, false, &["/l/1/v"]);
        let now = json!({"l": [{"id": 1}, {"id": 2}]});
        assert_eq!(
            differences(&before, false, now, &[]),
            [row("/l/*/v", "field missing", Impact::Breaking)]
        );
        let now = json!({"l": [{"id": 1, "v": 1}, {"id": 2}]});
        assert_eq!(differences(&before, false, now, &[]), []);
    }

    #[test]
    fn an_ignored_element_keeps_the_positions_of_the_others() {
        let before = call(json!({"l": ["a", "b", "c"]}), true, &["/l/0"]);
        assert_eq!(
            differences(&before, false, json!({"l": ["z", "b", "X"]}), &[]),
            [row("/l/2", "value changed", Impact::Breaking)]
        );
    }

    #[test]
    fn exact_values_can_be_asked_for() {
        let before = call(json!({"a": 1, "l": [1, 2]}), true, &[]);
        assert_eq!(
            differences(&before, false, json!({"a": 2, "l": [1]}), &[]),
            [
                row("/a", "value changed", Impact::Breaking),
                row("/l/1", "field missing", Impact::Breaking),
            ]
        );
        assert_eq!(
            differences(&before, false, json!({"a": 1, "l": [1, 2, 3]}), &[]),
            [row("/l/2", "field added", Impact::Compatible)]
        );
    }

    #[test]
    fn ignored_paths_apply_to_one_call_or_to_all() {
        let before = json!({"at": 1, "l": [{"id": 1, "v": 1}, {"id": 2, "v": 2}], "a/b": 1, "d": {"e": {"f": 1}}});
        let now = json!({"at": 2, "l": [{"id": 8, "v": 1}, {"id": 9, "v": 2}], "a/b": 2, "d": {"e": {"f": 2}}});
        let own = call(before.clone(), true, &["/at", "/l/*/id", "/a~1b"]);
        // `*` is one level: `/d/*` covers `/d/e` with all below it, `/*/f` covers nothing here.
        assert_eq!(differences(&own, false, now.clone(), &["/d/*"]), []);
        assert_eq!(
            differences(&own, false, now.clone(), &["/*/f"]),
            [row("/d/e/f", "value changed", Impact::Breaking)]
        );
        let none = call(before, true, &[]);
        assert_eq!(
            differences(&none, false, now, &["/at", "/l/*/id", "/a~1b", "/d"]),
            []
        );
    }

    #[test]
    fn an_ignored_field_may_be_missing_or_new() {
        let before = call(json!({"a": 1}), false, &["/a", "/b"]);
        assert_eq!(differences(&before, false, json!({"b": 2}), &[]), []);
    }

    #[test]
    fn a_call_that_fails_now_is_breaking() {
        let ok = call(json!({"a": 1}), false, &[]);
        assert_eq!(
            differences(&ok, true, json!({"isError": true}), &[]),
            [row("", "the call fails now", Impact::Breaking)]
        );
        let mut failed = ok.clone();
        failed.failed = true;
        assert_eq!(differences(&failed, true, json!({"a": 1}), &[]), []);
        assert_eq!(differences(&failed, true, Value::Null, &[]), []);
        assert_eq!(
            differences(&failed, false, json!({"a": 1}), &[]),
            [row("", "the call succeeds now", Impact::Compatible)]
        );
    }

    #[test]
    fn placeholders_are_not_taken_for_secrets() {
        assert_eq!(
            without_placeholders(&json!({"token": "{{t}}", "h": ["Bearer {{ t }}"]})),
            json!({"token": "", "h": ["Bearer "]})
        );
    }

    #[test]
    fn only_a_tool_with_the_read_only_hint_is_read_only() {
        let tool = |name: &str, annotations: Option<Value>| ToolInfo {
            name: name.into(),
            title: None,
            description: None,
            input_schema: JsonValue(json!({})),
            output_schema: None,
            annotations: annotations.map(JsonValue),
            ui: None,
        };
        let tools = [
            tool("reads", Some(json!({"readOnlyHint": true}))),
            tool("writes", Some(json!({"readOnlyHint": false}))),
            tool("silent", None),
        ];
        for (name, expected) in [
            ("reads", true),
            ("writes", false),
            ("silent", false),
            ("gone", false),
        ] {
            assert_eq!(read_only(&tools, name), expected, "{name}");
        }
    }

    #[test]
    fn a_pointer_to_ignore_starts_with_a_slash() {
        assert!(check_pointers(&["/a".into()]).is_ok());
        for wrong in ["", "a", "a/b"] {
            assert!(check_pointers(&[wrong.into()]).is_err(), "{wrong}");
        }
    }
}
