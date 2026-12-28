//! Mocks: the answered requests of a session, copied and answered again without the real server.
//!
//! [`create`] copies them, [`answer`] answers one JSON-RPC message or a batch from the copy. It
//! knows no transport; the HTTP endpoint is in [`crate::http_proxy`], stdio in [`crate::proxy`]. Both
//! record what [`record_requests`] and [`record_answers`] make of a request and its answer.
//! [`export`] writes a mock to a file, [`import`] makes a new one of it. [`entries`] lists, edits and
//! deletes the recorded responses of a mock.
//!
//! A request matches a recorded one when method and `params` are equal as JSON. The order of keys
//! and `params._meta` do not count, and no `params` is the same as empty ones. When a request was
//! recorded more than once, the first recorded response is the answer. [`MockOptions`] say what a
//! request without a match gets, and whether the transport waits as long as recorded before it sends
//! an answer. `ping` is always answered, and a notification needs no answer. Stored payloads have secrets masked, so a request that
//! carries such a secret does not match its recording.

pub mod entries;

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use specta::Type;
use sqlx::SqliteConnection;

use crate::{
    db::{new_id, now_ms, Db, DbError, DbResult},
    message_store::SessionOwner,
    mock_file::{self, FileResponse, MockFile},
    recording::{Direction, MessageMark, RecordedMessage},
    session_file::{read_limited, refused, write_atomically},
};

pub const PARSE_ERROR: i32 = -32700;
pub const INTERNAL_ERROR: i32 = -32603;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const INVALID_REQUEST: i32 = -32600;
/// The longest an answer waits, however long the recorded one took.
const MAX_WAIT: Duration = Duration::from_secs(60);

/// A mock, as it is listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Mock {
    pub id: String,
    pub name: String,
    /// Where a client reaches it; filled by the endpoint that serves it.
    pub url: String,
    #[specta(type = u32)]
    pub created_at: i64,
    /// The recorded responses it holds.
    #[specta(type = u32)]
    pub responses: i64,
    /// The handshakes it can answer with a result.
    pub handshakes: Vec<MockHandshake>,
    pub options: MockOptions,
}

/// How a mock answers. The default is what a mock did before it had options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MockOptions {
    pub unmatched: Unmatched,
    /// Whether an answer takes as long as recorded, at most 60 seconds.
    pub latency: bool,
}

/// What a request gets that matches no recorded one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum Unmatched {
    #[default]
    Error,
    /// The first recorded response of the same tool, resource or prompt; the error without one.
    FirstResponse,
}

impl Unmatched {
    /// The value stored in `mocks.unmatched`.
    fn as_str(self) -> &'static str {
        match self {
            Unmatched::Error => "error",
            Unmatched::FirstResponse => "first_response",
        }
    }
}

impl MockOptions {
    fn stored(unmatched: &str, latency: bool) -> Self {
        let unmatched = match unmatched {
            "first_response" => Unmatched::FirstResponse,
            _ => Unmatched::Error,
        };
        Self { unmatched, latency }
    }
}

/// One recorded `initialize` or `server/discover`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MockHandshake {
    pub method: String,
    /// The `protocolVersion` an `initialize` asked for.
    pub protocol_version: Option<String>,
    /// Name and version of the client that sent `initialize`.
    pub client: Option<String>,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
struct Recorded {
    method: String,
    params: String,
    result: Option<String>,
    error: Option<String>,
    duration_ms: i64,
}

impl Recorded {
    fn into_file(self) -> serde_json::Result<FileResponse> {
        let parsed = |text: Option<String>| text.map(|t| serde_json::from_str(&t)).transpose();
        Ok(FileResponse {
            method: self.method,
            params: serde_json::from_str(&self.params)?,
            result: parsed(self.result)?,
            error: parsed(self.error)?,
            duration_ms: self.duration_ms,
        })
    }

    /// The file can be written by hand, so its `params` are brought into the form that is matched.
    fn from_file(response: FileResponse) -> Self {
        Self {
            method: response.method,
            params: matching_params(Some(&response.params)),
            result: response.result.map(|result| result.to_string()),
            error: response.error.map(|error| error.to_string()),
            duration_ms: response.duration_ms,
        }
    }
}

/// `value` with the keys of every object sorted, so that equal JSON has equal text.
fn sorted(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            Value::Object(
                keys.into_iter()
                    .map(|key| (key.clone(), sorted(&map[key])))
                    .collect::<Map<_, _>>(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
        other => other.clone(),
    }
}

/// The text two requests share when their `params` match.
fn matching_params(params: Option<&Value>) -> String {
    let mut params = match params {
        None | Some(Value::Null) => json!({}),
        Some(params) => params.clone(),
    };
    if let Some(map) = params.as_object_mut() {
        map.remove("_meta");
    }
    sorted(&params).to_string()
}

/// The answered requests of the messages (direction and payload, in the order they were recorded),
/// in the order of their responses. A response belongs to the latest open request with its id.
fn answered(messages: impl IntoIterator<Item = (String, String, i64)>) -> Vec<Recorded> {
    let mut open: HashMap<String, (String, String, i64)> = HashMap::new();
    let mut answered = Vec::new();
    for (direction, payload, ts) in messages {
        let Ok(payload) = serde_json::from_str::<Value>(&payload) else {
            continue;
        };
        let Some(id) = payload.get("id").map(Value::to_string) else {
            continue;
        };
        let method = payload.get("method").and_then(Value::as_str);
        match (direction.as_str(), method) {
            // `out` is always the client, also for the proxies.
            ("out", Some(method)) => {
                let params = matching_params(payload.get("params"));
                open.insert(id, (method.to_owned(), params, ts));
            }
            ("in", None) => {
                let error = payload.get("error").map(Value::to_string);
                let result = match error {
                    Some(_) => None,
                    None => payload.get("result").map(Value::to_string),
                };
                if result.is_none() && error.is_none() {
                    continue;
                }
                if let Some((method, params, sent)) = open.remove(&id) {
                    answered.push(Recorded {
                        method,
                        params,
                        result,
                        error,
                        duration_ms: (ts - sent).max(0),
                    });
                }
            }
            _ => {}
        }
    }
    answered
}

/// `name` as a mock can have it, or why it cannot.
fn checked_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("enter a name for the mock".into());
    }
    // A client removes these segments from the address.
    if name == "." || name == ".." {
        return Err(format!(
            "\"{name}\" cannot be part of an address, choose another name"
        ));
    }
    Ok(name)
}

/// `name`, or with the first number from 2 on that makes it free. `taken` holds names in lowercase.
fn free_name(name: &str, taken: &HashSet<String>) -> String {
    let mut free = name.to_owned();
    let mut number = 2_u32;
    while taken.contains(&free.to_lowercase()) {
        free = format!("{name} {number}");
        number += 1;
    }
    free
}

/// Copies the answered requests of a session into a new mock. The session is only read; one that is
/// still recorded gives the messages stored so far.
pub async fn create(db: &Db, session_id: &str, name: &str) -> DbResult<Mock> {
    let name = checked_name(name).map_err(DbError::Invalid)?;
    let known: Option<String> = sqlx::query_scalar("SELECT id FROM sessions WHERE id = ?")
        .bind(session_id)
        .fetch_optional(db.pool())
        .await?;
    if known.is_none() {
        return Err(DbError::NotFound(format!("session {session_id}")));
    }
    let messages: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT direction, payload, ts FROM messages WHERE session_id = ? ORDER BY id",
    )
    .bind(session_id)
    .fetch_all(db.pool())
    .await?;
    let recorded = answered(messages);
    if recorded.is_empty() {
        return Err(DbError::Invalid(
            "the session holds no answered request, so there is nothing to serve".into(),
        ));
    }

    let mut tx = db.pool().begin().await?;
    let id = insert(&mut tx, name, MockOptions::default(), recorded).await?;
    tx.commit().await?;
    get(db, &id).await
}

/// Stores a new mock and returns its id. The caller commits, so that it is stored as a whole.
async fn insert(
    tx: &mut SqliteConnection,
    name: &str,
    options: MockOptions,
    responses: Vec<Recorded>,
) -> DbResult<String> {
    let id = new_id();
    sqlx::query(
        "INSERT INTO mocks (id, name, name_key, created_at, unmatched, latency) \
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(name)
    .bind(name.to_lowercase())
    .bind(now_ms())
    .bind(options.unmatched.as_str())
    .bind(options.latency)
    .execute(&mut *tx)
    .await
    .map_err(|error| match &error {
        sqlx::Error::Database(e) if e.is_unique_violation() => {
            DbError::Invalid(format!("there is already a mock named \"{name}\""))
        }
        _ => error.into(),
    })?;
    for (position, response) in (0_i64..).zip(responses) {
        sqlx::query(
            "INSERT INTO mock_responses (mock_id, position, method, params, result, error, \
             duration_ms) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(position)
        .bind(response.method)
        .bind(response.params)
        .bind(response.result)
        .bind(response.error)
        .bind(response.duration_ms)
        .execute(&mut *tx)
        .await?;
    }
    Ok(id)
}

/// A mock as it is listed, without its address.
async fn get(db: &Db, id: &str) -> DbResult<Mock> {
    list(db)
        .await?
        .into_iter()
        .find(|mock| mock.id == id)
        .ok_or_else(|| DbError::NotFound(format!("mock {id}")))
}

/// Writes a mock with its options and responses to `path`, completely or not at all, with secrets
/// masked as in an exported session.
pub async fn export(db: &Db, id: &str, path: &Path) -> DbResult<()> {
    // One transaction, so that a mock removed meanwhile is not written without its responses.
    let mut tx = db.pool().begin().await?;
    let mock: Option<(String, String, bool)> =
        sqlx::query_as("SELECT name, unmatched, latency FROM mocks WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let (name, unmatched, latency) = mock.ok_or_else(|| DbError::NotFound(format!("mock {id}")))?;
    let responses: Vec<Recorded> = sqlx::query_as(
        "SELECT method, params, result, error, duration_ms FROM mock_responses \
         WHERE mock_id = ? ORDER BY position",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;

    let options = MockOptions::stored(&unmatched, latency);
    let path = path.to_owned();
    // Masking and writing many responses takes a while.
    tokio::task::spawn_blocking(move || {
        let responses = responses
            .into_iter()
            .map(Recorded::into_file)
            .collect::<serde_json::Result<Vec<_>>>()
            .map_err(|e| DbError::Invalid(format!("corrupt mock response: {e}")))?;
        let text = mock_file::to_text(MockFile {
            name,
            options,
            responses,
        })?;
        write_atomically(&path, &text)
            .map_err(|e| DbError::Invalid(format!("could not write {}: {e}", path.display())))
    })
    .await
    .map_err(|e| DbError::Invalid(e.to_string()))?
}

/// Stores the mock of the file at `path` as a new one, as a whole or not at all. When its name is
/// taken, the new mock gets a free one.
pub async fn import(db: &Db, path: &Path) -> DbResult<Mock> {
    let path = path.to_owned();
    // Reading and parsing a large file takes a while.
    let (name, options, responses) = tokio::task::spawn_blocking(move || {
        let file = mock_file::from_text(&read_limited(&path)?)?;
        let name = checked_name(&file.name)
            .map_err(|e| refused(format!("the mock cannot have its name: {e}")))?
            .to_owned();
        let responses: Vec<Recorded> = file
            .responses
            .into_iter()
            .map(Recorded::from_file)
            .collect();
        Ok::<_, DbError>((name, file.options, responses))
    })
    .await
    .map_err(|e| DbError::Invalid(e.to_string()))??;

    // Locked before the names are read, so that none is taken until the mock is stored.
    let mut tx = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    let taken: Vec<String> = sqlx::query_scalar("SELECT name_key FROM mocks")
        .fetch_all(&mut *tx)
        .await?;
    let name = free_name(&name, &taken.into_iter().collect());
    let id = insert(&mut tx, &name, options, responses).await?;
    tx.commit().await?;
    get(db, &id).await
}

/// All mocks by name, without their address.
pub async fn list(db: &Db) -> DbResult<Vec<Mock>> {
    let rows: Vec<(String, String, i64, i64, String, bool)> = sqlx::query_as(
        "SELECT m.id, m.name, m.created_at, \
         (SELECT COUNT(*) FROM mock_responses r WHERE r.mock_id = m.id), m.unmatched, m.latency \
         FROM mocks m ORDER BY m.name_key",
    )
    .fetch_all(db.pool())
    .await?;
    let mut mocks = Vec::with_capacity(rows.len());
    for (id, name, created_at, responses, unmatched, latency) in rows {
        let recorded: Vec<(String, String)> = sqlx::query_as(
            "SELECT method, params FROM mock_responses \
             WHERE mock_id = ? AND method IN ('initialize', 'server/discover') AND error IS NULL \
             ORDER BY position",
        )
        .bind(&id)
        .fetch_all(db.pool())
        .await?;
        let mut handshakes = Vec::new();
        for (method, params) in recorded {
            let handshake = handshake(method, &params);
            if !handshakes.contains(&handshake) {
                handshakes.push(handshake);
            }
        }
        mocks.push(Mock {
            id,
            name,
            url: String::new(),
            created_at,
            responses,
            handshakes,
            options: MockOptions::stored(&unmatched, latency),
        });
    }
    Ok(mocks)
}

fn handshake(method: String, params: &str) -> MockHandshake {
    let params: Value = serde_json::from_str(params).unwrap_or_default();
    let info = &params["clientInfo"];
    let client = info["name"].as_str().map(|name| {
        let version = info["version"].as_str().unwrap_or_default();
        format!("{name} {version}").trim_end().to_owned()
    });
    MockHandshake {
        method,
        protocol_version: params["protocolVersion"].as_str().map(str::to_owned),
        client,
    }
}

/// Changes the options of a mock; they apply to the next request of every client.
pub async fn set_options(db: &Db, id: &str, options: MockOptions) -> DbResult<()> {
    let changed = sqlx::query("UPDATE mocks SET unmatched = ?, latency = ? WHERE id = ?")
        .bind(options.unmatched.as_str())
        .bind(options.latency)
        .bind(id)
        .execute(db.pool())
        .await?
        .rows_affected();
    if changed == 0 {
        return Err(DbError::NotFound(format!("mock {id}")));
    }
    Ok(())
}

/// Removes a mock with its responses, and with the sessions of its clients and their messages.
pub async fn remove(db: &Db, id: &str) -> DbResult<()> {
    let removed = sqlx::query("DELETE FROM mocks WHERE id = ?")
        .bind(id)
        .execute(db.pool())
        .await?
        .rows_affected();
    if removed == 0 {
        return Err(DbError::NotFound(format!("mock {id}")));
    }
    Ok(())
}

/// The mock with this name, without regard to case, as the owner of the sessions of its clients.
pub async fn find(db: &Db, name: &str) -> DbResult<Option<SessionOwner>> {
    let found: Option<(String, String)> =
        sqlx::query_as("SELECT id, name FROM mocks WHERE name_key = ?")
            .bind(name.to_lowercase())
            .fetch_optional(db.pool())
            .await?;
    Ok(found.map(|(id, name)| SessionOwner::mock(&id, &name)))
}

/// A JSON-RPC error response.
pub fn error_response(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// What a mock says to a message of a client.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// The message for the wire; `None` when nothing asked for an answer (a notification, or a
    /// response).
    pub message: Option<Value>,
    /// How long the transport waits before it sends the message; for a batch the longest wait of its
    /// answers.
    pub wait: Duration,
    /// One per message of [`messages_of`], in their order.
    pub marks: Vec<Option<MessageMark>>,
}

/// The single messages of what a client sent: those of a batch, or the message itself.
pub fn messages_of(message: &Value) -> &[Value] {
    match message {
        Value::Array(messages) if !messages.is_empty() => messages,
        single => std::slice::from_ref(single),
    }
}

/// The answer of a mock to a message of a client, or to a batch of them.
pub async fn answer(db: &Db, mock_id: &str, message: &Value) -> DbResult<Answer> {
    let is_batch = message.as_array().is_some_and(|batch| !batch.is_empty());
    let mut answers = Vec::new();
    let mut wait = Duration::ZERO;
    let mut marks = Vec::new();
    for message in messages_of(message) {
        let one = answer_one(db, mock_id, message).await?;
        answers.extend(one.message);
        wait = wait.max(one.wait);
        marks.push(one.mark);
    }
    let message = if is_batch {
        (!answers.is_empty()).then_some(Value::Array(answers))
    } else {
        answers.pop()
    };
    Ok(Answer {
        message,
        wait,
        marks,
    })
}

/// What is recorded of a message of a client received at `received`: its single messages with their
/// marks.
pub fn record_requests(
    received: i64,
    message: &Value,
    marks: &[Option<MessageMark>],
) -> Vec<RecordedMessage> {
    let marks = marks.iter().copied().chain(std::iter::repeat(None));
    messages_of(message)
        .iter()
        .zip(marks)
        .map(|(message, mark)| RecordedMessage {
            mark,
            ..RecordedMessage::new(Direction::Out, received, message.clone())
        })
        .collect()
}

/// What is recorded of an answer sent now: its single messages.
pub fn record_answers(answer: &Value) -> Vec<RecordedMessage> {
    let sent = now_ms();
    messages_of(answer)
        .iter()
        .map(|answer| RecordedMessage::new(Direction::In, sent, answer.clone()))
        .collect()
}

/// The answer to a single message.
struct Single {
    message: Option<Value>,
    wait: Duration,
    mark: Option<MessageMark>,
}

impl Single {
    /// An answer that comes from no recording.
    fn own(message: Option<Value>) -> Self {
        Self {
            message,
            wait: Duration::ZERO,
            mark: None,
        }
    }
}

/// A recorded response a request may be answered with, without its payload, which can be large.
#[derive(Debug, PartialEq)]
struct Candidate {
    position: i64,
    /// As [`matching_params`] writes them.
    params: String,
    duration_ms: i64,
}

#[derive(Debug, PartialEq)]
enum Reply<'a> {
    Recorded(&'a Candidate),
    Refused { code: i32, message: String },
}

#[derive(Debug, PartialEq)]
struct Choice<'a> {
    reply: Reply<'a>,
    wait: Duration,
    mark: Option<MessageMark>,
}

/// The member of the params that names the tool, resource or prompt; `None` for the methods that
/// name none.
fn target_key(method: &str) -> Option<&'static str> {
    match method {
        "tools/call" | "prompts/get" => Some("name"),
        "resources/read" => Some("uri"),
        _ => None,
    }
}

/// The tool, resource or prompt a request asks for.
fn target<'a>(method: &str, params: &'a Value) -> Option<&'a str> {
    params[target_key(method)?].as_str()
}

/// What a request gets, from the `recorded` responses of its method in the order of their recording.
fn choose<'a>(
    method: &str,
    params: Option<&Value>,
    recorded: &'a [Candidate],
    options: MockOptions,
) -> Choice<'a> {
    let wanted = matching_params(params);
    let target_wanted = params.and_then(|params| target(method, params));
    let first_of_target = || {
        let wanted = target_wanted?;
        recorded.iter().find(|candidate| {
            serde_json::from_str::<Value>(&candidate.params)
                .is_ok_and(|params| target(method, &params) == Some(wanted))
        })
    };
    let exact = recorded.iter().find(|candidate| candidate.params == wanted);
    let (found, mark) = match (exact, options.unmatched) {
        (Some(exact), _) => (Some(exact), None),
        (None, Unmatched::Error) => (None, Some(MessageMark::NoMatch)),
        (None, Unmatched::FirstResponse) => match first_of_target() {
            Some(first) => (Some(first), Some(MessageMark::NoMatchFallback)),
            None => (None, Some(MessageMark::NoMatch)),
        },
    };
    if let Some(found) = found {
        let wait = if options.latency {
            let recorded = u64::try_from(found.duration_ms).unwrap_or_default();
            Duration::from_millis(recorded).min(MAX_WAIT)
        } else {
            Duration::ZERO
        };
        return Choice {
            reply: Reply::Recorded(found),
            wait,
            mark,
        };
    }
    let (code, message) = if recorded.is_empty() {
        (
            METHOD_NOT_FOUND,
            format!("the mock holds no recorded {method}"),
        )
    } else {
        let what = match (method, target_wanted) {
            ("tools/call", Some(name)) => format!(" of the tool \"{name}\""),
            ("resources/read", Some(uri)) => format!(" of the resource \"{uri}\""),
            ("prompts/get", Some(name)) => format!(" of the prompt \"{name}\""),
            _ => String::new(),
        };
        (
            INVALID_PARAMS,
            format!("the mock holds no recorded {method}{what} with these params"),
        )
    };
    Choice {
        reply: Reply::Refused { code, message },
        wait: Duration::ZERO,
        mark,
    }
}

async fn answer_one(db: &Db, mock_id: &str, message: &Value) -> DbResult<Single> {
    let id = message.get("id");
    let method = message.get("method").and_then(Value::as_str);
    let Some(method) = method else {
        if message.get("result").is_some() || message.get("error").is_some() {
            return Ok(Single::own(None));
        }
        return Ok(Single::own(Some(error_response(
            id.unwrap_or(&Value::Null),
            INVALID_REQUEST,
            "not a JSON-RPC message",
        ))));
    };
    let Some(id) = id else {
        return Ok(Single::own(None));
    };
    if method == "ping" {
        let pong = json!({"jsonrpc": "2.0", "id": id, "result": {}});
        return Ok(Single::own(Some(pong)));
    }

    // One transaction, so that the options, the choice and its payload belong together. The options
    // are read for every request: a change applies to the next one.
    let mut tx = db.pool().begin().await?;
    let options: Option<(String, bool)> =
        sqlx::query_as("SELECT unmatched, latency FROM mocks WHERE id = ?")
            .bind(mock_id)
            .fetch_optional(&mut *tx)
            .await?;
    let options = options
        .map(|(unmatched, latency)| MockOptions::stored(&unmatched, latency))
        .unwrap_or_default();
    let recorded: Vec<Candidate> = sqlx::query_as(
        "SELECT position, params, duration_ms FROM mock_responses \
         WHERE mock_id = ? AND method = ? ORDER BY position",
    )
    .bind(mock_id)
    .bind(method)
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|(position, params, duration_ms)| Candidate {
        position,
        params,
        duration_ms,
    })
    .collect();
    let Choice { reply, wait, mark } = choose(method, message.get("params"), &recorded, options);
    let message = match reply {
        Reply::Refused { code, message } => error_response(id, code, &message),
        Reply::Recorded(candidate) => {
            let (result, error): (Option<String>, Option<String>) = sqlx::query_as(
                "SELECT result, error FROM mock_responses WHERE mock_id = ? AND position = ?",
            )
            .bind(mock_id)
            .bind(candidate.position)
            .fetch_one(&mut *tx)
            .await?;
            let (member, text) = match error {
                Some(error) => ("error", error),
                None => ("result", result.unwrap_or_default()),
            };
            let payload: Value = serde_json::from_str(&text)
                .map_err(|e| DbError::Invalid(format!("corrupt mock response: {e}")))?;
            let mut response = json!({"jsonrpc": "2.0", "id": id});
            response[member] = payload;
            response
        }
    };
    tx.commit().await?;
    Ok(Single {
        message: Some(message),
        wait,
        mark,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database with the session `s` of `origin` that holds `messages`.
    async fn recorded(origin: &str, messages: &[(&str, Value)]) -> Db {
        let db = Db::open_in_memory().await.unwrap();
        sqlx::query(
            "INSERT INTO servers (id, name, transport, created_at, updated_at) \
             VALUES ('v', 'V', 'stdio', 1, 1)",
        )
        .execute(db.pool())
        .await
        .unwrap();
        // An imported session belongs to no server.
        sqlx::query(
            "INSERT INTO sessions (id, server_id, origin, started_at, ended_at) \
             VALUES ('s', CASE ?1 WHEN 'imported' THEN NULL ELSE 'v' END, ?1, 1, 2)",
        )
        .bind(origin)
        .execute(db.pool())
        .await
        .unwrap();
        for (ts, (direction, payload)) in (100_i64..).step_by(5).zip(messages) {
            sqlx::query(
                "INSERT INTO messages (session_id, direction, payload, bytes, ts) \
                 VALUES ('s', ?, ?, 1, ?)",
            )
            .bind(direction)
            .bind(payload.to_string())
            .bind(ts)
            .execute(db.pool())
            .await
            .unwrap();
        }
        db
    }

    fn request(id: u32, method: &str, params: Value) -> (&'static str, Value) {
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        ("out", message)
    }

    fn result(id: u32, text: &str) -> (&'static str, Value) {
        let message = json!({"jsonrpc": "2.0", "id": id, "result": {"text": text}});
        ("in", message)
    }

    fn call(name: &str, arguments: Value) -> Value {
        json!({"name": name, "arguments": arguments})
    }

    async fn ask(db: &Db, mock: &Mock, method: &str, params: Value) -> Value {
        let message = json!({"jsonrpc": "2.0", "id": "mine", "method": method, "params": params});
        answer(db, &mock.id, &message)
            .await
            .unwrap()
            .message
            .unwrap()
    }

    async fn one_call() -> (Db, Mock) {
        let params = json!({"name": "add", "arguments": {"a": 1, "b": 2}, "_meta": {"p": 1}});
        let db = recorded(
            "studio",
            &[request(1, "tools/call", params), result(1, "3")],
        )
        .await;
        let mock = create(&db, "s", "Sum").await.unwrap();
        (db, mock)
    }

    #[tokio::test]
    async fn a_request_matches_regardless_of_key_order_and_meta() {
        let (db, mock) = one_call().await;
        let params: Value = serde_json::from_str(
            r#"{"_meta":{"other":true},"arguments":{"b":2,"a":1},"name":"add"}"#,
        )
        .unwrap();
        let response = ask(&db, &mock, "tools/call", params).await;
        assert_eq!(
            response,
            json!({"jsonrpc": "2.0", "id": "mine", "result": {"text": "3"}})
        );
    }

    #[tokio::test]
    async fn no_params_match_empty_ones() {
        let db = recorded(
            "proxy",
            &[
                (
                    "out",
                    json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
                ),
                result(1, "page"),
            ],
        )
        .await;
        let mock = create(&db, "s", "m").await.unwrap();
        let response = ask(&db, &mock, "tools/list", json!({"_meta": {}})).await;
        assert_eq!(response["result"]["text"], "page");
    }

    #[tokio::test]
    async fn the_first_response_of_a_repeated_request_is_used_every_time() {
        let add = || call("now", json!({}));
        let db = recorded(
            "imported",
            &[
                request(1, "tools/call", add()),
                request(2, "tools/call", add()),
                result(2, "first response"),
                result(1, "second response"),
                request(3, "tools/call", add()),
                result(3, "third response"),
            ],
        )
        .await;
        let mock = create(&db, "s", "m").await.unwrap();
        for _ in 0..2 {
            let response = ask(&db, &mock, "tools/call", add()).await;
            assert_eq!(response["result"]["text"], "first response");
        }
    }

    #[tokio::test]
    async fn a_recorded_error_is_answered_and_an_unanswered_request_is_not_recorded() {
        let error = json!({"code": -32000, "message": "boom", "data": {"at": 1}});
        let db = recorded(
            "studio",
            &[
                request(1, "tools/call", call("broken", json!({}))),
                ("in", json!({"jsonrpc": "2.0", "id": 1, "error": error})),
                request(2, "tools/call", call("lost", json!({}))),
                request(3, "prompts/get", json!({"name": "never"})),
                // A request of the server with the id of an open request of the client, and the
                // client's answer to it, are not the answer of the server.
                (
                    "in",
                    json!({"jsonrpc": "2.0", "id": 2, "method": "roots/list"}),
                ),
                (
                    "out",
                    json!({"jsonrpc": "2.0", "id": 2, "result": {"roots": []}}),
                ),
            ],
        )
        .await;
        let mock = create(&db, "s", "m").await.unwrap();
        assert_eq!(mock.responses, 1);

        let broken = ask(&db, &mock, "tools/call", call("broken", json!({}))).await;
        assert_eq!(broken["error"], error);
        assert!(broken.get("result").is_none());

        let lost = ask(&db, &mock, "tools/call", call("lost", json!({}))).await;
        assert_eq!(lost["error"]["code"], -32602);
        let never = ask(&db, &mock, "prompts/get", json!({"name": "never"})).await;
        assert_eq!(never["error"]["code"], -32601);
    }

    #[tokio::test]
    async fn an_unknown_method_and_unmatched_params_get_their_own_error() {
        let db = recorded(
            "studio",
            &[
                request(1, "tools/call", call("add", json!({"a": 1}))),
                result(1, "1"),
                request(2, "resources/read", json!({"uri": "file:///a"})),
                result(2, "a"),
                request(3, "prompts/get", json!({"name": "hello"})),
                result(3, "hi"),
                request(4, "tools/list", json!({})),
                result(4, "page"),
            ],
        )
        .await;
        let mock = create(&db, "s", "m").await.unwrap();

        let unknown = ask(&db, &mock, "completion/complete", json!({})).await;
        assert_eq!(unknown["error"]["code"], -32601);
        assert_eq!(unknown["id"], "mine");

        for (method, params, named) in [
            (
                "tools/call",
                call("add", json!({"a": 2})),
                "tools/call of the tool \"add\"",
            ),
            (
                "resources/read",
                json!({"uri": "file:///b"}),
                "resources/read of the resource \"file:///b\"",
            ),
            (
                "prompts/get",
                json!({"name": "bye"}),
                "prompts/get of the prompt \"bye\"",
            ),
            ("tools/list", json!({"cursor": "2"}), "tools/list with"),
        ] {
            let response = ask(&db, &mock, method, params).await;
            assert_eq!(response["error"]["code"], -32602, "{response}");
            let message = response["error"]["message"].as_str().unwrap();
            assert!(message.contains(named), "{message}");
        }
    }

    #[tokio::test]
    async fn ping_is_answered_and_messages_without_a_request_get_no_answer() {
        let (db, mock) = one_call().await;
        let response = ask(&db, &mock, "ping", Value::Null).await;
        assert_eq!(response["result"], json!({}));
        for silent in [
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "method": "ping"}),
            json!({"jsonrpc": "2.0", "id": 4, "result": {}}),
        ] {
            assert_eq!(answer(&db, &mock.id, &silent).await.unwrap().message, None);
        }
        let invalid = answer(&db, &mock.id, &json!(7)).await.unwrap();
        assert_eq!(invalid.message.unwrap()["error"]["code"], -32600);
        assert_eq!(invalid.marks, [None]);
    }

    #[tokio::test]
    async fn only_requests_without_a_recorded_response_are_recorded_with_a_mark() {
        let (db, mock) = one_call().await;
        let message = |id: u32, method: &str, params: Value| request(id, method, params).1;
        let notification = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        let batch = json!([
            message(1, "tools/call", call("add", json!({"a": 1, "b": 2}))),
            message(2, "tools/call", call("add", json!({"a": 9}))),
            notification,
            message(3, "prompts/list", json!({})),
            message(4, "ping", json!({})),
        ]);
        let answer = answer(&db, &mock.id, &batch).await.unwrap();

        let mut recorded = record_requests(50, &batch, &answer.marks);
        recorded.extend(record_answers(&answer.message.unwrap()));

        let no_match = Some(MessageMark::NoMatch);
        assert_eq!(
            recorded
                .iter()
                .map(|m| (m.direction, m.payload["id"].as_u64(), m.mark))
                .collect::<Vec<_>>(),
            [
                (Direction::Out, Some(1), None),
                (Direction::Out, Some(2), no_match),
                (Direction::Out, None, None),
                (Direction::Out, Some(3), no_match),
                (Direction::Out, Some(4), None),
                (Direction::In, Some(1), None),
                (Direction::In, Some(2), None),
                (Direction::In, Some(3), None),
                (Direction::In, Some(4), None),
            ]
        );
        assert!(recorded[..5].iter().all(|m| m.ts == 50));
    }

    #[test]
    fn an_empty_batch_and_text_are_recorded_as_one_message() {
        for message in [json!([]), json!("{broken")] {
            let recorded = record_requests(1, &message, &[]);
            assert_eq!(recorded.len(), 1);
            assert_eq!(recorded[0].payload, message);
        }
    }

    #[tokio::test]
    async fn removing_a_mock_removes_its_sessions_and_their_messages() {
        let (db, mock) = one_call().await;
        let other = create(&db, "s", "other").await.unwrap();
        for (session, mock) in [("gone", &mock), ("kept", &other)] {
            let owner = SessionOwner::mock(&mock.id, &mock.name);
            crate::message_store::start_client_session(&db, session, &owner)
                .await
                .unwrap();
            sqlx::query(
                "INSERT INTO messages (session_id, direction, payload, bytes, ts) \
                 VALUES (?, 'out', '{}', 2, 1)",
            )
            .bind(session)
            .execute(db.pool())
            .await
            .unwrap();
        }

        remove(&db, &mock.id).await.unwrap();

        let sessions: Vec<String> = sqlx::query_scalar("SELECT id FROM sessions ORDER BY id")
            .fetch_all(db.pool())
            .await
            .unwrap();
        assert_eq!(sessions, ["kept", "s"]);
        let messages: Vec<String> =
            sqlx::query_scalar("SELECT session_id FROM messages ORDER BY id")
                .fetch_all(db.pool())
                .await
                .unwrap();
        assert_eq!(messages, ["s", "s", "kept"]);
    }

    #[tokio::test]
    async fn a_mock_of_every_origin_stays_after_retention_removed_the_session() {
        for origin in ["studio", "proxy", "imported"] {
            let db = recorded(
                origin,
                &[
                    request(1, "tools/call", json!({"name": "a"})),
                    result(1, "kept"),
                ],
            )
            .await;
            let mock = create(&db, "s", origin).await.unwrap();

            let policy = crate::message_store::RetentionPolicy {
                max_age_days: 1,
                max_messages: 1,
            };
            crate::storage::apply_policy(&db, policy).await.unwrap();
            let left: i64 = sqlx::query_scalar(
                "SELECT (SELECT COUNT(*) FROM sessions) + (SELECT COUNT(*) FROM messages)",
            )
            .fetch_one(db.pool())
            .await
            .unwrap();
            assert_eq!(left, 0, "{origin}");

            let response = ask(&db, &mock, "tools/call", json!({"name": "a"})).await;
            assert_eq!(response["result"]["text"], "kept", "{origin}");
        }
    }

    #[tokio::test]
    async fn the_duration_of_a_response_is_stored() {
        let (db, _) = one_call().await;
        let duration: i64 = sqlx::query_scalar("SELECT duration_ms FROM mock_responses")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(duration, 5);
    }

    #[tokio::test]
    async fn empty_and_used_names_and_sessions_without_answers_are_refused() {
        let (db, _) = one_call().await;
        let refused = |result: DbResult<Mock>| result.unwrap_err().to_string();

        for name in ["", "   "] {
            let message = refused(create(&db, "s", name).await);
            assert!(message.contains("enter a name"), "{message}");
        }
        for name in [".", ".."] {
            let message = refused(create(&db, "s", name).await);
            assert!(message.contains("address"), "{message}");
        }
        for name in ["Sum", "sUM", " sum "] {
            let message = refused(create(&db, "s", name).await);
            assert!(message.contains("already a mock named"), "{message}");
        }
        create(&db, "s", "Äpfel").await.unwrap();
        let message = refused(create(&db, "s", "äPFEL").await);
        assert!(message.contains("already a mock named"), "{message}");

        let message = refused(create(&db, "gone", "x").await);
        assert!(message.contains("not found"), "{message}");

        sqlx::query("DELETE FROM messages WHERE direction = 'in'")
            .execute(db.pool())
            .await
            .unwrap();
        let message = refused(create(&db, "s", "x").await);
        assert!(message.contains("no answered request"), "{message}");

        // A refused creation leaves nothing behind.
        assert_eq!(list(&db).await.unwrap().len(), 2);
        let orphans: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM mock_responses WHERE mock_id NOT IN (SELECT id FROM mocks)",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(orphans, 0);
    }

    #[tokio::test]
    async fn a_failed_creation_leaves_no_mock() {
        let db = recorded(
            "studio",
            &[request(1, "tools/list", json!({})), result(1, "page")],
        )
        .await;
        sqlx::query(
            "CREATE TRIGGER fail BEFORE INSERT ON mock_responses \
             BEGIN SELECT RAISE(ABORT, 'full'); END",
        )
        .execute(db.pool())
        .await
        .unwrap();
        assert!(create(&db, "s", "m").await.is_err());
        assert_eq!(list(&db).await.unwrap(), []);
    }

    #[tokio::test]
    async fn mocks_are_listed_with_their_handshake_and_removed_with_their_responses() {
        let params = json!({
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "claude", "version": "2"}
        });
        let db = recorded(
            "proxy",
            &[
                request(1, "initialize", params),
                result(1, "hello"),
                request(2, "server/discover", json!({"_meta": {}})),
                result(2, "found"),
                // A probe that was answered with an error is no handshake the mock holds.
                request(3, "server/discover", json!({"other": true})),
                (
                    "in",
                    json!({"jsonrpc": "2.0", "id": 3, "error": {"code": -32601}}),
                ),
            ],
        )
        .await;
        create(&db, "s", "b").await.unwrap();
        let first = create(&db, "s", "A").await.unwrap();

        let mocks = list(&db).await.unwrap();
        assert_eq!(
            mocks.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
            ["A", "b"]
        );
        assert_eq!(
            first.handshakes,
            [
                MockHandshake {
                    method: "initialize".into(),
                    protocol_version: Some("2025-06-18".into()),
                    client: Some("claude 2".into()),
                },
                MockHandshake {
                    method: "server/discover".into(),
                    protocol_version: None,
                    client: None,
                },
            ]
        );
        assert_eq!(
            find(&db, "a").await.unwrap(),
            Some(SessionOwner::mock(&first.id, "A"))
        );

        remove(&db, &first.id).await.unwrap();
        assert!(matches!(
            remove(&db, &first.id).await,
            Err(DbError::NotFound(_))
        ));
        assert_eq!(find(&db, "a").await.unwrap(), None);
        let responses: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mock_responses")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(responses, 3);
    }

    fn candidate(position: i64, params: &Value, duration_ms: i64) -> Candidate {
        Candidate {
            position,
            params: matching_params(Some(params)),
            duration_ms,
        }
    }

    const FIRST: MockOptions = MockOptions {
        unmatched: Unmatched::FirstResponse,
        latency: false,
    };

    #[test]
    fn the_fallback_is_the_first_recorded_response_of_the_same_target() {
        let calls = [
            candidate(0, &call("sub", json!({"a": 1})), 0),
            candidate(1, &call("add", json!({"a": 1})), 0),
            candidate(2, &call("add", json!({"a": 2})), 0),
        ];
        let fallback = Some(MessageMark::NoMatchFallback);
        let chosen = |arguments: Value| {
            let choice = choose("tools/call", Some(&call("add", arguments)), &calls, FIRST);
            (choice.reply, choice.mark)
        };
        assert_eq!(
            chosen(json!({"a": 2})),
            (Reply::Recorded(&calls[2]), None),
            "an exact match comes first"
        );
        assert_eq!(
            chosen(json!({"a": 9})),
            (Reply::Recorded(&calls[1]), fallback)
        );

        for (method, asked, stored) in [
            (
                "resources/read",
                json!({"uri": "file:///a", "x": 1}),
                json!({"uri": "file:///a"}),
            ),
            (
                "prompts/get",
                json!({"name": "hi", "arguments": {"to": "b"}}),
                json!({"name": "hi", "arguments": {"to": "a"}}),
            ),
        ] {
            let recorded = [candidate(0, &stored, 0)];
            let choice = choose(method, Some(&asked), &recorded, FIRST);
            assert_eq!(choice.reply, Reply::Recorded(&recorded[0]), "{method}");
            assert_eq!(choice.mark, fallback, "{method}");
        }
    }

    #[test]
    fn without_a_response_of_the_same_target_the_fallback_is_the_error() {
        for (method, asked, stored) in [
            (
                "tools/call",
                Some(call("sub", json!({}))),
                call("add", json!({})),
            ),
            (
                "resources/read",
                Some(json!({"uri": "file:///b"})),
                json!({"uri": "file:///a"}),
            ),
            (
                "prompts/get",
                Some(json!({"name": "bye"})),
                json!({"name": "hi"}),
            ),
            // Neither names a tool, which does not make them the same tool.
            ("tools/call", None, json!({"arguments": {}})),
            // Only the three methods above have a fallback.
            (
                "tools/list",
                Some(json!({"cursor": "2"})),
                json!({"cursor": "1"}),
            ),
            (
                "initialize",
                Some(json!({"protocolVersion": "2"})),
                json!({"protocolVersion": "1"}),
            ),
        ] {
            let recorded = [candidate(0, &stored, 0)];
            let choice = choose(method, asked.as_ref(), &recorded, FIRST);
            assert!(
                matches!(choice.reply, Reply::Refused { code: -32602, .. }),
                "{method}: {choice:?}"
            );
            assert_eq!(choice.mark, Some(MessageMark::NoMatch), "{method}");
        }
        let nothing = choose("tools/call", Some(&call("a", json!({}))), &[], FIRST);
        assert!(matches!(nothing.reply, Reply::Refused { code: -32601, .. }));
    }

    #[test]
    fn an_answer_waits_as_long_as_recorded_up_to_a_minute_when_latency_is_on() {
        let wait = |duration_ms: i64, latency: bool, arguments: Value| {
            let recorded = [candidate(0, &call("a", json!({})), duration_ms)];
            let options = MockOptions { latency, ..FIRST };
            choose(
                "tools/call",
                Some(&call("a", arguments)),
                &recorded,
                options,
            )
            .wait
            .as_millis()
        };
        assert_eq!(wait(1_500, true, json!({})), 1_500);
        assert_eq!(wait(1_500, true, json!({"other": 1})), 1_500, "fallback");
        assert_eq!(wait(60_001, true, json!({})), 60_000);
        assert_eq!(wait(0, true, json!({})), 0);
        assert_eq!(wait(1_500, false, json!({})), 0);
        let unmatched = MockOptions {
            unmatched: Unmatched::Error,
            latency: true,
        };
        let recorded = [candidate(0, &call("a", json!({})), 1_500)];
        let refused = choose("tools/call", None, &recorded, unmatched);
        assert_eq!(refused.wait, Duration::ZERO);
    }

    #[tokio::test]
    async fn options_are_stored_per_mock_and_a_batch_waits_for_its_slowest_answer() {
        let (db, mock) = one_call().await;
        let other = create(&db, "s", "other").await.unwrap();
        assert_eq!(mock.options, MockOptions::default());
        let options = MockOptions {
            latency: true,
            ..FIRST
        };
        set_options(&db, &mock.id, options).await.unwrap();
        let stored: Vec<_> = list(&db).await.unwrap();
        assert_eq!(
            stored
                .iter()
                .map(|m| (m.name.as_str(), m.options))
                .collect::<Vec<_>>(),
            [("other", MockOptions::default()), ("Sum", options)]
        );

        let batch = json!([
            request(1, "ping", json!({})).1,
            request(2, "tools/call", call("add", json!({"a": 9}))).1,
        ]);
        let slow = answer(&db, &mock.id, &batch).await.unwrap();
        assert_eq!(slow.wait, Duration::from_millis(5));
        assert_eq!(slow.marks, [None, Some(MessageMark::NoMatchFallback)]);
        assert_eq!(slow.message.unwrap()[1]["result"]["text"], "3");
        let at_once = answer(&db, &other.id, &batch).await.unwrap();
        assert_eq!(at_once.wait, Duration::ZERO);

        assert!(matches!(
            set_options(&db, "gone", options).await,
            Err(DbError::NotFound(_))
        ));
    }

    /// Everything stored of the mocks but their ids and times.
    async fn stored(db: &Db) -> Vec<(String, String, bool, Vec<Recorded>)> {
        let mocks: Vec<(String, String, String, bool)> =
            sqlx::query_as("SELECT id, name, unmatched, latency FROM mocks ORDER BY name_key")
                .fetch_all(db.pool())
                .await
                .unwrap();
        let mut all = Vec::new();
        for (id, name, unmatched, latency) in mocks {
            let responses = sqlx::query_as(
                "SELECT method, params, result, error, duration_ms FROM mock_responses \
                 WHERE mock_id = ? ORDER BY position",
            )
            .bind(id)
            .fetch_all(db.pool())
            .await
            .unwrap();
            all.push((name, unmatched, latency, responses));
        }
        all
    }

    #[test]
    fn a_taken_name_gets_the_first_free_number() {
        let free = |name: &str, taken: &[&str]| {
            free_name(name, &taken.iter().map(|&name| name.to_owned()).collect())
        };
        assert_eq!(free("Shop", &[]), "Shop");
        assert_eq!(free("Shop", &["shop 2"]), "Shop");
        assert_eq!(free("Shop", &["shop"]), "Shop 2");
        assert_eq!(free("ÄPFEL", &["äpfel", "äpfel 2", "äpfel 4"]), "ÄPFEL 3");
        assert_eq!(free("Shop 2", &["shop", "shop 2"]), "Shop 2 2");
    }

    #[tokio::test]
    async fn an_exported_mock_is_imported_as_the_same_mock() {
        let db = recorded(
            "studio",
            &[
                request(1, "tools/call", json!({"name": "b", "_meta": {"p": 1}})),
                (
                    "in",
                    json!({"jsonrpc": "2.0", "id": 1, "result": {"z": 0.1, "a": null}}),
                ),
                request(2, "tools/call", call("broken", json!({}))),
                (
                    "in",
                    json!({"jsonrpc": "2.0", "id": 2, "error": {"code": -1, "message": "x"}}),
                ),
            ],
        )
        .await;
        let mock = create(&db, "s", "Shop").await.unwrap();
        let options = MockOptions {
            latency: true,
            ..FIRST
        };
        set_options(&db, &mock.id, options).await.unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("shop.json");
        export(&db, &mock.id, &path).await.unwrap();
        let original = stored(&db).await;
        assert_eq!(original[0].3.len(), 2);

        let other = Db::open_in_memory().await.unwrap();
        let imported = import(&other, &path).await.unwrap();

        assert_eq!(stored(&other).await, original);
        assert_eq!(imported.name, "Shop");
        assert_eq!(imported.options, options);

        // The name is taken now; the mock that has it stays as it is.
        let second = import(&other, &path).await.unwrap();
        assert_eq!(second.name, "Shop 2");
        let both = stored(&other).await;
        assert_eq!(both.len(), 2);
        assert_eq!(both[0], original[0]);
        assert_eq!(both[1].3, original[0].3);
    }

    /// The text of a file with one response for `params`.
    fn file_text(name: &str, params: &Value) -> String {
        json!({
            "format": "mcp-studio-mock", "version": 1, "name": name,
            "options": {"unmatched": "error", "latency": false},
            "responses": [
                {"method": "tools/call", "params": params, "result": {"text": "hi"}, "durationMs": 1},
            ],
        })
        .to_string()
    }

    #[tokio::test]
    async fn an_import_matches_requests_however_its_params_are_written() {
        let db = Db::open_in_memory().await.unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("given.json");
        let params = json!({"name": "a", "arguments": {"b": 1, "a": 2}, "_meta": {"p": 1}});
        std::fs::write(&path, file_text("m", &params)).unwrap();

        let mock = import(&db, &path).await.unwrap();

        let asked = call("a", json!({"a": 2, "b": 1}));
        let response = ask(&db, &mock, "tools/call", asked).await;
        assert_eq!(response["result"]["text"], "hi");
    }

    #[tokio::test]
    async fn a_refused_file_stores_no_mock() {
        let db = Db::open_in_memory().await.unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("given.json");
        for (text, reason) in [
            ("{\"format\": ".to_owned(), "not valid JSON"),
            (file_text(" ", &json!({})), "enter a name"),
            (file_text("..", &json!({})), "address"),
        ] {
            std::fs::write(&path, &text).unwrap();
            let error = import(&db, &path).await.unwrap_err().to_string();
            assert!(error.contains("not imported: "), "{error}");
            assert!(error.contains(reason), "{text}: {error}");
        }
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(200_000_001).unwrap();
        let error = import(&db, &path).await.unwrap_err().to_string();
        assert!(error.contains("larger than 200 MB"), "{error}");
        let missing = directory.path().join("missing.json");
        let error = import(&db, &missing).await.unwrap_err().to_string();
        assert!(error.contains("cannot be read"), "{error}");

        assert_eq!(stored(&db).await, []);
    }

    #[tokio::test]
    async fn a_failure_while_storing_leaves_no_part_of_an_imported_mock() {
        let (db, mock) = one_call().await;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sum.json");
        export(&db, &mock.id, &path).await.unwrap();
        let before = stored(&db).await;
        sqlx::query(
            "CREATE TRIGGER fail BEFORE INSERT ON mock_responses \
             BEGIN SELECT RAISE(ABORT, 'full'); END",
        )
        .execute(db.pool())
        .await
        .unwrap();

        assert!(import(&db, &path).await.is_err());

        assert_eq!(stored(&db).await, before);
    }

    #[tokio::test]
    async fn a_failed_export_leaves_what_is_at_the_path() {
        let (db, mock) = one_call().await;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("kept.json");
        std::fs::write(&path, "kept").unwrap();

        let error = export(&db, "gone", &path).await.unwrap_err();
        assert!(matches!(error, DbError::NotFound(_)), "{error}");
        sqlx::query("UPDATE mock_responses SET result = '{broken'")
            .execute(db.pool())
            .await
            .unwrap();
        let error = export(&db, &mock.id, &path).await.unwrap_err().to_string();
        assert!(error.contains("corrupt mock response"), "{error}");

        assert_eq!(std::fs::read_to_string(&path).unwrap(), "kept");
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn an_export_that_cannot_be_written_leaves_no_temporary_file() {
        let (db, mock) = one_call().await;
        let directory = tempfile::tempdir().unwrap();
        // A folder with something in it cannot be replaced by a file.
        let path = directory.path().join("folder");
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("kept"), "").unwrap();

        let error = export(&db, &mock.id, &path).await.unwrap_err().to_string();

        assert!(error.contains("could not write"), "{error}");
        assert!(path.join("kept").exists());
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    }
}
