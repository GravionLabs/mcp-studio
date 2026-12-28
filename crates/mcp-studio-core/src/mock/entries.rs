//! The recorded entries of a mock: listed without their payloads, read, edited and deleted one by
//! one.
//!
//! An entry is named by the id of its mock and its `position`. An edit is one statement, and
//! [`super::answer`] chooses and reads a response in one transaction, so a request gets the entry as
//! it was before the edit or after it.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use specta::Type;

use super::{matching_params, target_key};
use crate::db::{Db, DbError, DbResult};

/// An entry, as it is listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MockEntry {
    /// Names the entry within its mock. Positions have gaps where entries were deleted.
    #[specta(type = u32)]
    pub position: i64,
    pub method: String,
    /// The tool, resource or prompt the request asks for; empty for methods that name none.
    pub name: Option<String>,
    #[specta(type = u32)]
    pub duration_ms: i64,
}

/// Request and response of an entry as JSON text, so that numbers keep their digits in the webview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MockPayloads {
    pub params: String,
    /// An object with either `result` or `error`.
    pub response: String,
}

/// What the list reads of an entry: the members of its params that can name a target, as text.
#[derive(sqlx::FromRow)]
struct Row {
    position: i64,
    method: String,
    duration_ms: i64,
    name: Option<String>,
    uri: Option<String>,
}

/// An edit in the form it is stored in.
#[derive(Debug, PartialEq)]
struct Checked {
    params: String,
    result: Option<String>,
    error: Option<String>,
}

fn not_found(mock_id: &str, position: i64) -> DbError {
    DbError::NotFound(format!("entry {position} of mock {mock_id}"))
}

/// `payloads` as they are stored, or why they cannot be.
fn checked(payloads: &MockPayloads) -> Result<Checked, String> {
    let params: Value = serde_json::from_str(&payloads.params)
        .map_err(|e| format!("the parameters are not valid JSON: {e}"))?;
    let response: Value = serde_json::from_str(&payloads.response)
        .map_err(|e| format!("the response is not valid JSON: {e}"))?;
    let Value::Object(mut response) = response else {
        return Err("the response must be an object with either \"result\" or \"error\"".into());
    };
    // `null` is a result, so the members count and not their values.
    let result = response.remove("result");
    let error = response.remove("error");
    match (&result, &error) {
        (Some(_), Some(_)) => {
            return Err("the response has both \"result\" and \"error\", keep one of them".into())
        }
        (None, None) => return Err("the response needs either \"result\" or \"error\"".into()),
        _ => {}
    }
    if let Some(other) = response.keys().next() {
        return Err(format!(
            "the response can only have \"result\" or \"error\", not \"{other}\""
        ));
    }
    Ok(Checked {
        params: matching_params(Some(&params)),
        result: result.map(|result| result.to_string()),
        error: error.map(|error| error.to_string()),
    })
}

/// The entries of a mock in the order they were recorded, without their payloads.
pub async fn list(db: &Db, mock_id: &str) -> DbResult<Vec<MockEntry>> {
    // SQLite picks the names, so that large params stay in the database.
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT position, method, duration_ms, \
         CASE json_type(params, '$.name') WHEN 'text' THEN json_extract(params, '$.name') END AS name, \
         CASE json_type(params, '$.uri') WHEN 'text' THEN json_extract(params, '$.uri') END AS uri \
         FROM mock_responses WHERE mock_id = ? ORDER BY position",
    )
    .bind(mock_id)
    .fetch_all(db.pool())
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| MockEntry {
            position: row.position,
            name: match target_key(&row.method) {
                Some("name") => row.name,
                Some("uri") => row.uri,
                _ => None,
            },
            method: row.method,
            duration_ms: row.duration_ms,
        })
        .collect())
}

/// Request and response of one entry, pretty printed.
pub async fn read(db: &Db, mock_id: &str, position: i64) -> DbResult<MockPayloads> {
    let row: Option<(String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT params, result, error FROM mock_responses WHERE mock_id = ? AND position = ?",
    )
    .bind(mock_id)
    .bind(position)
    .fetch_optional(db.pool())
    .await?;
    let (params, result, error) = row.ok_or_else(|| not_found(mock_id, position))?;
    let corrupt = |e: serde_json::Error| DbError::Invalid(format!("corrupt mock response: {e}"));
    let parsed = |text: &str| serde_json::from_str::<Value>(text).map_err(corrupt);
    let response = match error {
        Some(error) => json!({"error": parsed(&error)?}),
        None => json!({"result": parsed(&result.unwrap_or_default())?}),
    };
    Ok(MockPayloads {
        params: serde_json::to_string_pretty(&parsed(&params)?).map_err(corrupt)?,
        response: serde_json::to_string_pretty(&response).map_err(corrupt)?,
    })
}

/// Replaces request and response of an entry, as a whole or not at all. The next request of every
/// client is answered with it.
pub async fn save(db: &Db, mock_id: &str, position: i64, payloads: &MockPayloads) -> DbResult<()> {
    let Checked {
        params,
        result,
        error,
    } = checked(payloads).map_err(DbError::Invalid)?;
    let changed = sqlx::query(
        "UPDATE mock_responses SET params = ?, result = ?, error = ? \
         WHERE mock_id = ? AND position = ?",
    )
    .bind(params)
    .bind(result)
    .bind(error)
    .bind(mock_id)
    .bind(position)
    .execute(db.pool())
    .await?
    .rows_affected();
    if changed == 0 {
        return Err(not_found(mock_id, position));
    }
    Ok(())
}

/// Deletes an entry. The others keep their positions.
pub async fn remove(db: &Db, mock_id: &str, position: i64) -> DbResult<()> {
    let removed = sqlx::query("DELETE FROM mock_responses WHERE mock_id = ? AND position = ?")
        .bind(mock_id)
        .bind(position)
        .execute(db.pool())
        .await?
        .rows_affected();
    if removed == 0 {
        return Err(not_found(mock_id, position));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stores the mock `m` with entries of (method, params, result), each 5 ms longer than the last.
    async fn fill(db: &Db, entries: &[(&str, Value, Value)]) {
        sqlx::query("INSERT INTO mocks (id, name, name_key, created_at) VALUES ('m', 'm', 'm', 1)")
            .execute(db.pool())
            .await
            .unwrap();
        for (position, (method, params, result)) in (0_i64..).zip(entries) {
            sqlx::query(
                "INSERT INTO mock_responses (mock_id, position, method, params, result, \
                 duration_ms) VALUES ('m', ?, ?, ?, ?, ?)",
            )
            .bind(position)
            .bind(method)
            .bind(params.to_string())
            .bind(result.to_string())
            .bind(position * 5)
            .execute(db.pool())
            .await
            .unwrap();
        }
    }

    async fn mock_with(entries: &[(&str, Value, Value)]) -> Db {
        let db = Db::open_in_memory().await.unwrap();
        fill(&db, entries).await;
        db
    }

    fn payloads(params: &str, response: &str) -> MockPayloads {
        MockPayloads {
            params: params.into(),
            response: response.into(),
        }
    }

    async fn ask(db: &Db, params: &str) -> Value {
        let params: Value = serde_json::from_str(params).unwrap();
        let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params});
        let answer = super::super::answer(db, "m", &message).await.unwrap();
        answer.message.unwrap()
    }

    #[tokio::test]
    async fn entries_are_listed_with_the_tool_resource_or_prompt_they_ask_for() {
        let db = mock_with(&[
            ("tools/call", json!({"name": "add", "uri": "x"}), json!(1)),
            ("resources/read", json!({"uri": "file:///ä"}), json!(1)),
            ("prompts/get", json!({"name": "hello"}), json!(1)),
            // A name that is no text, or of a method that names no target, is none.
            ("tools/call", json!({"name": 7}), json!(1)),
            ("tools/call", json!([]), json!(1)),
            ("logging/x", json!({"name": "n", "uri": "u"}), json!(1)),
        ])
        .await;

        let listed: Vec<_> = list(&db, "m")
            .await
            .unwrap()
            .into_iter()
            .map(|e| (e.position, e.method, e.name, e.duration_ms))
            .collect();
        let entry = |position, method: &str, name: Option<&str>, duration| {
            (
                position,
                method.to_owned(),
                name.map(str::to_owned),
                duration,
            )
        };
        assert_eq!(
            listed,
            [
                entry(0, "tools/call", Some("add"), 0),
                entry(1, "resources/read", Some("file:///ä"), 5),
                entry(2, "prompts/get", Some("hello"), 10),
                entry(3, "tools/call", None, 15),
                entry(4, "tools/call", None, 20),
                entry(5, "logging/x", None, 25),
            ]
        );
        assert_eq!(list(&db, "other").await.unwrap(), []);
    }

    #[tokio::test]
    async fn an_edited_entry_matches_whatever_the_order_of_its_keys() {
        let db = mock_with(&[("tools/call", json!({"name": "add"}), json!("old"))]).await;
        let edit = payloads(
            r#"{"name":"sum","_meta":{"p":1},"arguments":{"b":2,"a":{"y":1,"x":2}}}"#,
            r#"{"result":"new"}"#,
        );
        save(&db, "m", 0, &edit).await.unwrap();

        let reordered = r#"{"arguments":{"a":{"x":2,"y":1},"b":2},"name":"sum"}"#;
        assert_eq!(ask(&db, reordered).await["result"], "new");
        assert_eq!(ask(&db, r#"{"name":"add"}"#).await["error"]["code"], -32602);
        assert_eq!(
            list(&db, "m").await.unwrap()[0].name.as_deref(),
            Some("sum")
        );
    }

    #[tokio::test]
    async fn a_result_can_become_an_error_and_a_null_result() {
        let db = mock_with(&[("tools/call", json!({}), json!({"n": 1}))]).await;
        assert_eq!(
            read(&db, "m", 0).await.unwrap(),
            payloads("{}", "{\n  \"result\": {\n    \"n\": 1\n  }\n}")
        );

        let error = payloads("{}", r#"{"error":{"code":-1,"message":"no"}}"#);
        save(&db, "m", 0, &error).await.unwrap();
        let answer = ask(&db, "{}").await;
        assert_eq!(answer["error"], json!({"code": -1, "message": "no"}));
        assert_eq!(answer.get("result"), None);

        let null = payloads("{}", "{\n  \"result\": null\n}");
        save(&db, "m", 0, &null).await.unwrap();
        assert_eq!(read(&db, "m", 0).await.unwrap(), null);
    }

    #[tokio::test]
    async fn a_refused_edit_names_its_reason_and_changes_nothing() {
        let db = mock_with(&[("tools/call", json!({"name": "add"}), json!("old"))]).await;
        let before = read(&db, "m", 0).await.unwrap();
        let result = r#"{"result":1}"#;
        for (params, response, reason) in [
            ("{", result, "the parameters are not valid JSON"),
            ("", result, "the parameters are not valid JSON"),
            ("{}", "{\"result\":}", "the response is not valid JSON"),
            ("{}", "[1]", "must be an object"),
            ("{}", "{}", "needs either"),
            ("{}", r#"{"result":null,"error":{}}"#, "has both"),
            ("{}", r#"{"result":1,"id":1}"#, "not \"id\""),
        ] {
            let refused = save(&db, "m", 0, &payloads(params, response)).await;
            let Err(DbError::Invalid(message)) = refused else {
                panic!("{params} {response}: {refused:?}");
            };
            assert!(message.contains(reason), "{message}");
        }
        assert_eq!(read(&db, "m", 0).await.unwrap(), before);
    }

    #[tokio::test]
    async fn after_an_edit_the_first_of_two_equal_requests_answers() {
        let db = mock_with(&[
            ("tools/call", json!({"name": "a"}), json!("first")),
            ("tools/call", json!({"name": "b"}), json!("second")),
        ])
        .await;
        let edit = payloads(r#"{"name":"b"}"#, r#"{"result":"edited"}"#);
        save(&db, "m", 0, &edit).await.unwrap();
        assert_eq!(ask(&db, r#"{"name":"b"}"#).await["result"], "edited");
    }

    #[tokio::test]
    async fn a_deleted_entry_is_gone_and_the_others_keep_their_positions() {
        let db = mock_with(&[
            ("tools/call", json!({"name": "a"}), json!("a")),
            ("tools/call", json!({"name": "b"}), json!("b")),
            ("tools/call", json!({"name": "c"}), json!("c")),
        ])
        .await;
        remove(&db, "m", 1).await.unwrap();

        let positions: Vec<i64> = list(&db, "m")
            .await
            .unwrap()
            .iter()
            .map(|entry| entry.position)
            .collect();
        assert_eq!(positions, [0, 2]);
        assert_eq!(ask(&db, r#"{"name":"b"}"#).await["error"]["code"], -32602);
        assert_eq!(ask(&db, r#"{"name":"c"}"#).await["result"], "c");

        let edit = payloads("{}", r#"{"result":1}"#);
        for gone in [
            remove(&db, "m", 1).await,
            save(&db, "m", 1, &edit).await,
            read(&db, "m", 1).await.map(|_| ()),
        ] {
            assert!(matches!(gone, Err(DbError::NotFound(_))), "{gone:?}");
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_request_during_edits_gets_the_old_or_the_new_entry() {
        // A file, because the database in memory has one connection and runs nothing at once.
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("mock.db")).await.unwrap();
        fill(&db, &[("tools/call", json!({"name": "a"}), json!("a"))]).await;

        let editor = tokio::spawn({
            let db = db.clone();
            async move {
                for _ in 0..100 {
                    for name in ["b", "a"] {
                        let edit = payloads(
                            &json!({"name": name}).to_string(),
                            &json!({"result": name}).to_string(),
                        );
                        save(&db, "m", 0, &edit).await.unwrap();
                    }
                }
            }
        });
        loop {
            let done = editor.is_finished();
            let answer = ask(&db, r#"{"name":"a"}"#).await;
            let whole = answer["result"] == "a" || answer["error"]["code"] == -32602;
            assert!(whole, "{answer}");
            if done {
                break;
            }
        }
        editor.await.unwrap();
    }
}
