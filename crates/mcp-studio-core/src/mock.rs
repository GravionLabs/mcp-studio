//! Mocks: the answered requests of a session, copied and answered again without the real server.
//!
//! [`create`] copies them, [`answer`] answers one JSON-RPC message or a batch from the copy. It
//! knows no transport; the HTTP endpoint is in [`crate::http_proxy`], stdio in [`crate::proxy`]. Both
//! record what [`exchange`] makes of a request and its answer.
//!
//! A request matches a recorded one when method and `params` are equal as JSON. The order of keys
//! and `params._meta` do not count, and no `params` is the same as empty ones. When a request was
//! recorded more than once, the first recorded response is the answer. `ping` is always answered,
//! and a notification needs no answer. Stored payloads have secrets masked, so a request that
//! carries such a secret does not match its recording.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use specta::Type;

use crate::{
    db::{new_id, now_ms, Db, DbError, DbResult},
    message_store::SessionOwner,
    recording::{Direction, MessageMark, RecordedMessage},
};

pub const PARSE_ERROR: i32 = -32700;
pub const INTERNAL_ERROR: i32 = -32603;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const INVALID_REQUEST: i32 = -32600;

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

struct Recorded {
    method: String,
    params: String,
    result: Option<String>,
    error: Option<String>,
    duration_ms: i64,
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

/// Copies the answered requests of a session into a new mock. The session is only read; one that is
/// still recorded gives the messages stored so far.
pub async fn create(db: &Db, session_id: &str, name: &str) -> DbResult<Mock> {
    let name = name.trim();
    if name.is_empty() {
        return Err(DbError::Invalid("enter a name for the mock".into()));
    }
    // A client removes these segments from the address.
    if name == "." || name == ".." {
        return Err(DbError::Invalid(format!(
            "\"{name}\" cannot be part of an address, choose another name"
        )));
    }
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

    let id = new_id();
    let mut tx = db.pool().begin().await?;
    sqlx::query("INSERT INTO mocks (id, name, name_key, created_at) VALUES (?, ?, ?, ?)")
        .bind(&id)
        .bind(name)
        .bind(name.to_lowercase())
        .bind(now_ms())
        .execute(&mut *tx)
        .await
        .map_err(|error| match &error {
            sqlx::Error::Database(e) if e.is_unique_violation() => {
                DbError::Invalid(format!("there is already a mock named \"{name}\""))
            }
            _ => error.into(),
        })?;
    for (position, response) in (0_i64..).zip(recorded) {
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
    tx.commit().await?;
    list(db)
        .await?
        .into_iter()
        .find(|mock| mock.id == id)
        .ok_or_else(|| DbError::NotFound(format!("mock {name}")))
}

/// All mocks by name, without their address.
pub async fn list(db: &Db) -> DbResult<Vec<Mock>> {
    let rows: Vec<(String, String, i64, i64)> = sqlx::query_as(
        "SELECT m.id, m.name, m.created_at, \
         (SELECT COUNT(*) FROM mock_responses r WHERE r.mock_id = m.id) \
         FROM mocks m ORDER BY m.name_key",
    )
    .fetch_all(db.pool())
    .await?;
    let mut mocks = Vec::with_capacity(rows.len());
    for (id, name, created_at, responses) in rows {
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
    let mut marks = Vec::new();
    for message in messages_of(message) {
        let (answer, mark) = answer_one(db, mock_id, message).await?;
        answers.extend(answer);
        marks.push(mark);
    }
    let message = if is_batch {
        (!answers.is_empty()).then_some(Value::Array(answers))
    } else {
        answers.pop()
    };
    Ok(Answer { message, marks })
}

/// What is recorded of a message received at `received` and its answer, sent now: the single
/// messages of both, those of the client with their marks.
pub fn exchange(
    received: i64,
    message: &Value,
    marks: &[Option<MessageMark>],
    answer: Option<&Value>,
) -> Vec<RecordedMessage> {
    let marks = marks.iter().copied().chain(std::iter::repeat(None));
    let requests = messages_of(message)
        .iter()
        .zip(marks)
        .map(|(message, mark)| RecordedMessage {
            mark,
            ..RecordedMessage::new(Direction::Out, received, message.clone())
        });
    let sent = now_ms();
    let answers = answer
        .into_iter()
        .flat_map(messages_of)
        .map(|answer| RecordedMessage::new(Direction::In, sent, answer.clone()));
    requests.chain(answers).collect()
}

/// The answer to one message, and the mark of that message.
async fn answer_one(
    db: &Db,
    mock_id: &str,
    message: &Value,
) -> DbResult<(Option<Value>, Option<MessageMark>)> {
    let id = message.get("id");
    let method = message.get("method").and_then(Value::as_str);
    let Some(method) = method else {
        if message.get("result").is_some() || message.get("error").is_some() {
            return Ok((None, None));
        }
        let refusal = error_response(
            id.unwrap_or(&Value::Null),
            INVALID_REQUEST,
            "not a JSON-RPC message",
        );
        return Ok((Some(refusal), None));
    };
    let Some(id) = id else {
        return Ok((None, None));
    };
    if method == "ping" {
        let pong = json!({"jsonrpc": "2.0", "id": id, "result": {}});
        return Ok((Some(pong), None));
    }
    let params = message.get("params");
    let found: Option<(Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT result, error FROM mock_responses \
         WHERE mock_id = ? AND method = ? AND params = ? ORDER BY position LIMIT 1",
    )
    .bind(mock_id)
    .bind(method)
    .bind(matching_params(params))
    .fetch_optional(db.pool())
    .await?;
    if let Some((result, error)) = found {
        let (member, text) = match error {
            Some(error) => ("error", error),
            None => ("result", result.unwrap_or_default()),
        };
        let recorded: Value = serde_json::from_str(&text)
            .map_err(|e| DbError::Invalid(format!("corrupt mock response: {e}")))?;
        let mut response = json!({"jsonrpc": "2.0", "id": id});
        response[member] = recorded;
        return Ok((Some(response), None));
    }
    let refusal = no_match(db, mock_id, id, method, params).await?;
    Ok((Some(refusal), Some(MessageMark::NoMatch)))
}

/// The error for a request the mock holds no recorded response for.
async fn no_match(
    db: &Db,
    mock_id: &str,
    id: &Value,
    method: &str,
    params: Option<&Value>,
) -> DbResult<Value> {
    let known: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM mock_responses WHERE mock_id = ? AND method = ?)",
    )
    .bind(mock_id)
    .bind(method)
    .fetch_one(db.pool())
    .await?;
    if !known {
        return Ok(error_response(
            id,
            METHOD_NOT_FOUND,
            &format!("the mock holds no recorded {method}"),
        ));
    }
    let target = |key: &str| params.and_then(|p| p[key].as_str());
    let what = match method {
        "tools/call" => target("name").map(|name| format!(" of the tool \"{name}\"")),
        "resources/read" => target("uri").map(|uri| format!(" of the resource \"{uri}\"")),
        "prompts/get" => target("name").map(|name| format!(" of the prompt \"{name}\"")),
        _ => None,
    };
    Ok(error_response(
        id,
        INVALID_PARAMS,
        &format!(
            "the mock holds no recorded {method}{} with these params",
            what.unwrap_or_default()
        ),
    ))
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

        let recorded = exchange(50, &batch, &answer.marks, answer.message.as_ref());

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
            let recorded = exchange(1, &message, &[], None);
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
}
