//! The tool definitions of each server: what the user has seen last, and what changed since.
//!
//! A definition is the whole tool as the server lists it, as JSON with sorted keys, so the order of
//! tools and keys does not count. The first read of a server is taken as seen. A tool that later
//! differs stays pending until the user confirms it, also when the server goes back to the old
//! definition in between.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use specta::Type;
use sqlx::SqliteConnection;

use crate::{
    db::{Db, DbError, DbResult},
    model::JsonValue,
};

/// Tool name to normalized definition.
pub type Definitions = BTreeMap<String, String>;

/// What the user still has to see: the new definition per tool, `None` for a removed one.
type Pending = BTreeMap<String, Option<String>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum ToolChangeKind {
    Added,
    Removed,
    Changed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ToolChange {
    pub name: String,
    pub kind: ToolChangeKind,
    pub before: Option<JsonValue>,
    pub after: Option<JsonValue>,
}

/// The changed tool definitions of one server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DefinitionChanges {
    pub server_id: String,
    pub tools: Vec<ToolChange>,
    /// Stands for exactly the definitions in `tools`; hand it back to mark them as seen.
    pub shown: String,
}

fn sorted(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let ordered: BTreeMap<String, Value> = map.into_iter().collect();
            Value::Object(ordered.into_iter().map(|(k, v)| (k, sorted(v))).collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sorted).collect()),
        other => other,
    }
}

/// Normalizes listed tools. Tools that share a name are kept together, so none of them can change
/// unnoticed.
pub fn normalize(tools: impl IntoIterator<Item = Value>) -> Definitions {
    let mut by_name: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for tool in tools {
        let name = tool["name"].as_str().unwrap_or_default().to_owned();
        by_name
            .entry(name)
            .or_default()
            .push(sorted(tool).to_string());
    }
    by_name
        .into_iter()
        .map(|(name, mut all)| {
            all.sort();
            let definition = if all.len() == 1 {
                all.remove(0)
            } else {
                format!("[{}]", all.join(","))
            };
            (name, definition)
        })
        .collect()
}

fn sha256(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn to_json(value: &impl Serialize) -> DbResult<String> {
    serde_json::to_string(value).map_err(|e| DbError::Invalid(e.to_string()))
}

fn from_json<T: serde::de::DeserializeOwned>(text: &str) -> DbResult<T> {
    serde_json::from_str(text).map_err(|e| DbError::Invalid(e.to_string()))
}

/// Adds every tool that differs between `seen` and `latest` to `pending`.
fn add_differences(pending: &mut Pending, seen: &Definitions, latest: &Definitions) {
    let names: BTreeSet<&String> = seen.keys().chain(latest.keys()).collect();
    for name in names {
        if seen.get(name) != latest.get(name) {
            pending.insert(name.clone(), latest.get(name).cloned());
        }
    }
}

async fn seen_of(conn: &mut SqliteConnection, server_id: &str) -> DbResult<Definitions> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT name, definition FROM tool_definitions WHERE server_id = ?")
            .bind(server_id)
            .fetch_all(conn)
            .await?;
    Ok(rows.into_iter().collect())
}

async fn store_seen(
    conn: &mut SqliteConnection,
    server_id: &str,
    name: &str,
    definition: Option<&String>,
) -> DbResult<()> {
    let query = match definition {
        Some(definition) => sqlx::query(
            "INSERT OR REPLACE INTO tool_definitions (server_id, name, definition, sha256) \
             VALUES (?, ?, ?, ?)",
        )
        .bind(server_id)
        .bind(name)
        .bind(definition)
        .bind(sha256(definition)),
        None => sqlx::query("DELETE FROM tool_definitions WHERE server_id = ? AND name = ?")
            .bind(server_id)
            .bind(name),
    };
    query.execute(conn).await?;
    Ok(())
}

async fn store_read(
    conn: &mut SqliteConnection,
    server_id: &str,
    latest: &str,
    pending: &Pending,
) -> DbResult<()> {
    sqlx::query(
        "INSERT OR REPLACE INTO tool_definition_reads (server_id, latest, pending) VALUES (?, ?, ?)",
    )
    .bind(server_id)
    .bind(latest)
    .bind(to_json(pending)?)
    .execute(conn)
    .await?;
    Ok(())
}

/// Takes the write lock of the database at the start. A transaction that reads first and writes later
/// fails with "database is locked", whatever the busy timeout, when another connection wrote in
/// between.
const WRITE: &str = "BEGIN IMMEDIATE";

/// Stores the tool definitions. Clones share one lock, so writes never interleave.
#[derive(Clone)]
pub struct ToolDefinitions {
    db: Db,
    writing: Arc<tokio::sync::Mutex<()>>,
}

impl ToolDefinitions {
    pub fn new(db: Db) -> Self {
        Self {
            db,
            writing: Arc::default(),
        }
    }

    /// Takes over a complete read of the tools of a server. Returns whether the pending changes are
    /// different now.
    pub async fn record(&self, server_id: &str, latest: &Definitions) -> DbResult<bool> {
        let _writing = self.writing.lock().await;
        let mut tx = self.db.pool().begin_with(WRITE).await?;
        let stored: Option<String> =
            sqlx::query_scalar("SELECT pending FROM tool_definition_reads WHERE server_id = ?")
                .bind(server_id)
                .fetch_optional(&mut *tx)
                .await?;
        let (before, pending) = match stored {
            None => {
                for (name, definition) in latest {
                    store_seen(&mut tx, server_id, name, Some(definition)).await?;
                }
                (Pending::new(), Pending::new())
            }
            Some(stored) => {
                let before: Pending = from_json(&stored)?;
                let mut pending = before.clone();
                add_differences(&mut pending, &seen_of(&mut tx, server_id).await?, latest);
                (before, pending)
            }
        };
        store_read(&mut tx, server_id, &to_json(latest)?, &pending).await?;
        tx.commit().await?;
        Ok(before != pending)
    }

    /// [`Self::record`] in a task of its own: dropping the returned future neither leaves the
    /// transaction half way nor loses `on_change`, which runs after the commit if the pending changes
    /// are different now.
    pub async fn record_detached(
        &self,
        server_id: String,
        latest: Definitions,
        on_change: impl FnOnce() + Send + 'static,
    ) -> DbResult<()> {
        let store = self.clone();
        tokio::spawn(async move {
            if store.record(&server_id, &latest).await? {
                on_change();
            }
            Ok(())
        })
        .await
        .map_err(|e| DbError::Connection(e.to_string()))?
    }

    /// Marks the definitions of `shown` (see [`DefinitionChanges::shown`]) as seen. What the server
    /// said since they were shown stays pending.
    pub async fn mark_seen(&self, server_id: &str, shown: &str) -> DbResult<()> {
        let shown: Pending = from_json(shown)?;
        let _writing = self.writing.lock().await;
        let mut tx = self.db.pool().begin_with(WRITE).await?;
        let (latest_text, pending): (String, String) =
            sqlx::query_as("SELECT latest, pending FROM tool_definition_reads WHERE server_id = ?")
                .bind(server_id)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or_else(|| {
                    DbError::NotFound(format!("tool definitions of server {server_id}"))
                })?;
        for (name, definition) in &shown {
            store_seen(&mut tx, server_id, name, definition.as_ref()).await?;
        }
        let seen = seen_of(&mut tx, server_id).await?;
        let mut pending: Pending = from_json(&pending)?;
        pending.retain(|name, definition| seen.get(name) != definition.as_ref());
        add_differences(&mut pending, &seen, &from_json(&latest_text)?);
        store_read(&mut tx, server_id, &latest_text, &pending).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Per server other than `server_id`: its name, and the names of the tools its last read found.
    /// Ordered by server name. A server whose tools were never read is not listed.
    pub async fn offered_by_others(&self, server_id: &str) -> DbResult<Vec<(String, Vec<String>)>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT servers.name, reads.latest FROM tool_definition_reads AS reads \
             JOIN servers ON servers.id = reads.server_id \
             WHERE reads.server_id <> ? ORDER BY servers.name, servers.id",
        )
        .bind(server_id)
        .fetch_all(self.db.pool())
        .await?;
        rows.into_iter()
            .map(|(server, latest)| {
                let latest: Definitions = from_json(&latest)?;
                Ok((server, latest.into_keys().collect()))
            })
            .collect()
    }

    /// The servers with changes the user has not seen.
    pub async fn changes(&self) -> DbResult<Vec<DefinitionChanges>> {
        let _writing = self.writing.lock().await;
        let mut conn = self.db.pool().acquire().await?;
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT server_id, pending FROM tool_definition_reads WHERE pending <> '{}' \
             ORDER BY server_id",
        )
        .fetch_all(&mut *conn)
        .await?;
        let mut all = Vec::new();
        for (server_id, shown) in rows {
            let seen = seen_of(&mut conn, &server_id).await?;
            let pending: Pending = from_json(&shown)?;
            let parse = |text: Option<&String>| -> DbResult<Option<JsonValue>> {
                text.map(|t| from_json(t).map(JsonValue)).transpose()
            };
            let mut tools = Vec::new();
            for (name, after) in &pending {
                let before = seen.get(name);
                tools.push(ToolChange {
                    name: name.clone(),
                    kind: match (before, after) {
                        (None, _) => ToolChangeKind::Added,
                        (_, None) => ToolChangeKind::Removed,
                        _ => ToolChangeKind::Changed,
                    },
                    before: parse(before)?,
                    after: parse(after.as_ref())?,
                });
            }
            all.push(DefinitionChanges {
                server_id,
                tools,
                shown,
            });
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::atomic::{AtomicBool, Ordering},
        time::Duration,
    };

    use serde_json::json;

    use super::*;

    async fn setup() -> (Db, ToolDefinitions) {
        let db = Db::open_in_memory().await.unwrap();
        add_server(&db, "s").await;
        (db.clone(), ToolDefinitions::new(db))
    }

    async fn add_server(db: &Db, id: &str) {
        sqlx::query(
            "INSERT INTO servers (id, name, transport, created_at, updated_at) VALUES (?, ?, 'stdio', 0, 0)",
        )
        .bind(id)
        .bind(id)
        .execute(db.pool())
        .await
        .unwrap();
    }

    fn tools(list: &[(&str, &str)]) -> Definitions {
        normalize(
            list.iter()
                .map(|(name, description)| json!({"name": name, "description": description})),
        )
    }

    async fn kinds(store: &ToolDefinitions) -> Vec<(String, ToolChangeKind)> {
        store
            .changes()
            .await
            .unwrap()
            .into_iter()
            .flat_map(|c| c.tools)
            .map(|t| (t.name, t.kind))
            .collect()
    }

    async fn shown(store: &ToolDefinitions) -> String {
        store.changes().await.unwrap().remove(0).shown
    }

    #[test]
    fn the_order_of_tools_and_keys_does_not_count() {
        let a: Value = serde_json::from_str(r#"{"name":"a","x":{"k":1,"l":2}}"#).unwrap();
        let reordered: Value = serde_json::from_str(r#"{"x":{"l":2,"k":1},"name":"a"}"#).unwrap();
        let b = json!({"name": "b"});
        assert_eq!(normalize([a, b.clone()]), normalize([b, reordered.clone()]));
        assert_eq!(
            normalize([reordered])["a"],
            r#"{"name":"a","x":{"k":1,"l":2}}"#
        );
    }

    #[test]
    fn a_change_of_one_of_two_tools_with_one_name_counts() {
        assert_ne!(
            tools(&[("a", "1"), ("a", "2")]),
            tools(&[("a", "3"), ("a", "2")])
        );
        assert_eq!(
            tools(&[("a", "1"), ("a", "2")]),
            tools(&[("a", "2"), ("a", "1")])
        );
    }

    #[tokio::test]
    async fn the_first_read_is_seen_and_stored_with_its_hash() {
        let (db, store) = setup().await;
        assert!(!store.record("s", &tools(&[("a", "1")])).await.unwrap());
        assert!(store.changes().await.unwrap().is_empty());
        let (definition, hash): (String, String) =
            sqlx::query_as("SELECT definition, sha256 FROM tool_definitions")
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(definition, r#"{"description":"1","name":"a"}"#);
        assert_eq!(hash, sha256(&definition));
        // Known value of SHA-256("abc").
        assert!(sha256("abc").starts_with("ba7816bf8f01cfea"));
    }

    #[tokio::test]
    async fn a_first_read_without_tools_makes_a_later_tool_a_change() {
        let (_db, store) = setup().await;
        store.record("s", &Definitions::new()).await.unwrap();
        assert!(store.record("s", &tools(&[("a", "1")])).await.unwrap());
        assert_eq!(kinds(&store).await, [("a".into(), ToolChangeKind::Added)]);
    }

    #[tokio::test]
    async fn seen_stores_what_was_shown_not_what_arrived_meanwhile() {
        let (_db, store) = setup().await;
        store.record("s", &tools(&[("a", "1")])).await.unwrap();
        store.record("s", &tools(&[("a", "2")])).await.unwrap();
        let old = shown(&store).await;
        store
            .record("s", &tools(&[("a", "3"), ("b", "1")]))
            .await
            .unwrap();
        store.mark_seen("s", &old).await.unwrap();

        let changes = store.changes().await.unwrap().remove(0);
        assert_eq!(
            changes.tools[0].before.as_ref().unwrap().0["description"],
            "2"
        );
        assert_eq!(
            changes.tools[0].after.as_ref().unwrap().0["description"],
            "3"
        );
        assert_eq!(changes.tools[1].kind, ToolChangeKind::Added);
        store.mark_seen("s", &changes.shown).await.unwrap();
        // Confirming again changes nothing.
        store.mark_seen("s", &changes.shown).await.unwrap();
        assert!(store.changes().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_change_that_is_taken_back_stays_until_seen() {
        let (_db, store) = setup().await;
        let original = tools(&[("a", "1")]);
        store.record("s", &original).await.unwrap();
        store
            .record("s", &tools(&[("a", "2"), ("b", "1")]))
            .await
            .unwrap();
        assert!(!store.record("s", &original).await.unwrap());
        assert_eq!(
            kinds(&store).await,
            [
                ("a".into(), ToolChangeKind::Changed),
                ("b".into(), ToolChangeKind::Added)
            ]
        );
        // The user saw "2" and "b"; the server says "1" without "b" now, which is a change again.
        store.mark_seen("s", &shown(&store).await).await.unwrap();
        assert_eq!(
            kinds(&store).await,
            [
                ("a".into(), ToolChangeKind::Changed),
                ("b".into(), ToolChangeKind::Removed)
            ]
        );
    }

    #[tokio::test]
    async fn the_notice_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("studio.sqlite");
        {
            let db = Db::open(&path).await.unwrap();
            add_server(&db, "s").await;
            let store = ToolDefinitions::new(db.clone());
            store.record("s", &tools(&[("a", "1")])).await.unwrap();
            store.record("s", &tools(&[("a", "2")])).await.unwrap();
            db.pool().close().await;
        }
        let store = ToolDefinitions::new(Db::open(&path).await.unwrap());
        assert_eq!(kinds(&store).await, [("a".into(), ToolChangeKind::Changed)]);
        store.mark_seen("s", &shown(&store).await).await.unwrap();
        assert!(store.changes().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn concurrent_reads_leave_one_consistent_set() {
        let (_db, store) = setup().await;
        let first = tools(&[("a", "1"), ("b", "1")]);
        let second = tools(&[("a", "2"), ("c", "2")]);
        let (x, y) = tokio::join!(store.record("s", &first), store.record("s", &second));
        x.unwrap();
        y.unwrap();
        let mut conn = store.db.pool().acquire().await.unwrap();
        let seen = seen_of(&mut conn, "s").await.unwrap();
        assert!(seen == first || seen == second, "{seen:?}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_writer_on_another_connection_does_not_fail_a_write() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("studio.sqlite")).await.unwrap();
        add_server(&db, "s").await;
        let store = ToolDefinitions::new(db.clone());
        store.record("s", &tools(&[("a", "0")])).await.unwrap();

        let done = Arc::new(AtomicBool::new(false));
        let writer = tokio::spawn({
            let (db, done) = (db.clone(), done.clone());
            async move {
                while !done.load(Ordering::Relaxed) {
                    sqlx::query("UPDATE servers SET updated_at = updated_at + 1")
                        .execute(db.pool())
                        .await
                        .unwrap();
                }
            }
        });
        for round in 1..=300 {
            let read = tools(&[("a", &round.to_string())]);
            store.record("s", &read).await.unwrap();
            store.mark_seen("s", &shown(&store).await).await.unwrap();
        }
        done.store(true, Ordering::Relaxed);
        writer.await.unwrap();
    }

    #[tokio::test]
    async fn a_dropped_read_still_reports_its_change() {
        let (_db, store) = setup().await;
        store.record("s", &tools(&[("a", "1")])).await.unwrap();
        let (report, reported) = tokio::sync::oneshot::channel();

        let writing = store.writing.lock().await;
        let read = store.record_detached("s".into(), tools(&[("a", "2")]), || {
            report.send(()).unwrap();
        });
        // Polled once, then dropped, as when the session closes while the read is being stored.
        assert!(tokio::time::timeout(Duration::ZERO, read).await.is_err());
        drop(writing);

        reported.await.unwrap();
        assert_eq!(kinds(&store).await, [("a".into(), ToolChangeKind::Changed)]);
    }

    #[tokio::test]
    async fn removing_a_server_removes_its_rows() {
        let (db, store) = setup().await;
        store.record("s", &tools(&[("a", "1")])).await.unwrap();
        sqlx::query("DELETE FROM servers WHERE id = 's'")
            .execute(db.pool())
            .await
            .unwrap();
        let rows: i64 = sqlx::query_scalar(
            "SELECT (SELECT COUNT(*) FROM tool_definitions) + (SELECT COUNT(*) FROM tool_definition_reads)",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(rows, 0);
        // A read that was under way while the server was removed stores nothing.
        assert!(store.record("s", &tools(&[("a", "1")])).await.is_err());
    }

    #[tokio::test]
    async fn an_existing_database_gets_the_new_tables() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("studio.sqlite");
        {
            // The database as the version before this migration left it.
            let db = Db::open(&path).await.unwrap();
            add_server(&db, "s").await;
            for statement in [
                "DROP TABLE tool_definitions",
                "DROP TABLE tool_definition_reads",
                "DELETE FROM _sqlx_migrations WHERE version = 13",
            ] {
                sqlx::query(statement).execute(db.pool()).await.unwrap();
            }
            db.pool().close().await;
        }
        let store = ToolDefinitions::new(Db::open(&path).await.unwrap());
        store.record("s", &tools(&[("a", "1")])).await.unwrap();
    }
}
