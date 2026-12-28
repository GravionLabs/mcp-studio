//! SQLite storage: connection pool, migrations, and small helpers.

use std::{path::Path, str::FromStr, time::Duration};

use sqlx::{
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
    SqlitePool,
};

/// Errors from the storage layer.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("database error: {0}")]
    Sql(#[from] sqlx::Error),
    #[error("migration error: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("{0}")]
    Connection(String),
    /// There is no connection, or it was lost before the server answered.
    #[error("{0}")]
    ConnectionLost(String),
}

pub type DbResult<T> = Result<T, DbError>;

/// Handle to the app database. Cheap to clone.
#[derive(Clone, Debug)]
pub struct Db {
    pool: SqlitePool,
}

impl Db {
    /// Opens (creating if needed) the database file and applies pending migrations.
    pub async fn open(path: &Path) -> DbResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await?;
        Self::migrate(pool).await
    }

    /// Opens a private in-memory database (used by tests).
    pub async fn open_in_memory() -> DbResult<Self> {
        let options = SqliteConnectOptions::from_str("sqlite::memory:")?.foreign_keys(true);
        // One connection: every connection to `:memory:` would otherwise be its own database.
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await?;
        Self::migrate(pool).await
    }

    async fn migrate(pool: SqlitePool) -> DbResult<Self> {
        sqlx::migrate!("./migrations").run(&pool).await?;
        Ok(Self { pool })
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }
}

/// Current time in unix milliseconds.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// A fresh random id.
pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every row of `table` as text, in the order of `rowid`, with the columns it had before the
    /// migration.
    async fn dump(pool: &SqlitePool, table: &str, columns: &str) -> Vec<String> {
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT json_array(rowid, {columns}) FROM {table} ORDER BY rowid"
        )))
        .fetch_all(pool)
        .await
        .unwrap()
    }

    const TABLES: [(&str, &str); 4] = [
        ("servers", "id, name"),
        (
            "sessions",
            "id, server_id, origin, started_at, ended_at, protocol_version, server_info, capabilities",
        ),
        (
            "messages",
            "id, session_id, span_id, direction, jsonrpc_id, method, payload, bytes, tokens, token_source, ts, is_error",
        ),
        ("spans", "id, trace_id, parent_id, kind, name"),
    ];

    async fn contents(pool: &SqlitePool) -> Vec<Vec<String>> {
        let mut all = Vec::new();
        for (table, columns) in TABLES {
            all.push(dump(pool, table, columns).await);
        }
        all
    }

    /// A database as the version before imported sessions left it, with rows in every table that
    /// the rebuild could lose.
    async fn filled_before_imports() -> SqlitePool {
        let options = SqliteConnectOptions::from_str("sqlite::memory:")
            .unwrap()
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::migrate!("./migrations")
            .run_to(14, &pool)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO servers (id, name, transport, created_at, updated_at) \
               VALUES ('a', 'A', 'stdio', 1, 1), ('b', 'B', 'http', 1, 1);
             INSERT INTO sessions VALUES \
               ('s1', 'a', 'studio', 10, 20, '2025-06-18', '{}', '{}'), \
               ('s2', 'b', 'proxy', 30, NULL, NULL, NULL, NULL);
             INSERT INTO spans (id, trace_id, kind, name, started_at) \
               VALUES ('root', 's1', 'session', 'A', 10);
             INSERT INTO spans (id, trace_id, parent_id, kind, name, started_at) \
               VALUES ('call', 's1', 'root', 'tool', 'echo', 11);
             INSERT INTO messages (session_id, span_id, direction, jsonrpc_id, method, payload, bytes, tokens, token_source, ts, is_error) VALUES \
               ('s1', 'call', 'out', '1', 'tools/call', '{}', 2, 1, 'estimate', 11, 0), \
               ('s1', 'call', 'in', '1', NULL, '{}', 2, 1, 'exact', 12, 1), \
               ('s2', NULL, 'out', NULL, 'ping', '{}', 2, NULL, NULL, 31, 0), \
               ('s2', NULL, 'out', NULL, 'gone', '{}', 2, NULL, NULL, 32, 0);
             DELETE FROM messages WHERE method = 'gone';",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    /// A database as the version before the sessions of mocks left it: also with an imported session
    /// and a mock.
    async fn filled_before_mock_sessions() -> SqlitePool {
        let pool = filled_before_imports().await;
        sqlx::migrate!("./migrations")
            .run_to(16, &pool)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO sessions (id, origin, started_at, ended_at, imported_file, imported_server) \
               VALUES ('s3', 'imported', 50, 60, 'given.json', 'Theirs');
             INSERT INTO messages (session_id, direction, payload, bytes, ts) \
               VALUES ('s3', 'out', '{}', 2, 51), ('s3', 'in', '{}', 2, 52);
             DELETE FROM messages WHERE ts = 52;
             INSERT INTO mocks (id, name, name_key, created_at) VALUES ('m', 'M', 'm', 1);
             INSERT INTO mock_responses (mock_id, position, method, params, result, duration_ms) \
               VALUES ('m', 0, 'tools/list', '{}', '{}', 1);",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    /// [`contents`], with what the migrations 15 and 16 added.
    async fn contents_with_mocks(pool: &SqlitePool) -> Vec<Vec<String>> {
        let mut all = contents(pool).await;
        for (table, columns) in [
            ("sessions", "id, imported_file, imported_server"),
            ("mocks", "id, name, name_key, created_at"),
            (
                "mock_responses",
                "mock_id, position, method, params, result",
            ),
        ] {
            all.push(dump(pool, table, columns).await);
        }
        all
    }

    #[tokio::test]
    async fn the_migration_for_mock_sessions_keeps_every_row() {
        let pool = filled_before_mock_sessions().await;
        let before = contents_with_mocks(&pool).await;
        assert_eq!(
            before.iter().map(Vec::len).collect::<Vec<_>>(),
            [2, 3, 4, 2, 3, 1, 1]
        );

        let db = Db::migrate(pool).await.unwrap();

        assert_eq!(contents_with_mocks(db.pool()).await, before);
        let broken: Vec<String> =
            sqlx::query_scalar("SELECT \"table\" FROM pragma_foreign_key_check")
                .fetch_all(db.pool())
                .await
                .unwrap();
        assert!(broken.is_empty(), "{broken:?}");
        // The id of the deleted message is not given out again.
        let (id, mark): (i64, Option<String>) = sqlx::query_as(
            "INSERT INTO messages (session_id, direction, payload, bytes, ts) \
             VALUES ('s3', 'in', '{}', 2, 53) RETURNING id, mark",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!((id, mark), (7, None));

        // A session belongs to a server, to a mock, or to a file.
        for (origin, server, mock, allowed) in [
            ("mock", None, Some("m"), true),
            ("mock", None, None, false),
            ("mock", Some("b"), Some("m"), false),
            ("mock", None, Some("missing"), false),
            ("studio", Some("b"), None, true),
            ("proxy", Some("b"), Some("m"), false),
            ("proxy", None, None, false),
            ("imported", None, None, true),
            ("imported", None, Some("m"), false),
        ] {
            let inserted = sqlx::query(
                "INSERT INTO sessions (id, server_id, mock_id, origin, started_at) \
                 VALUES (?, ?, ?, ?, 0)",
            )
            .bind(new_id())
            .bind(server)
            .bind(mock)
            .bind(origin)
            .execute(db.pool())
            .await;
            assert_eq!(inserted.is_ok(), allowed, "{origin} {server:?} {mock:?}");
        }
    }

    #[tokio::test]
    async fn an_interrupted_migration_for_mock_sessions_changes_nothing() {
        let pool = filled_before_mock_sessions().await;
        let before = contents_with_mocks(&pool).await;

        interrupt(&pool, 17).await;

        assert_eq!(contents_with_mocks(&pool).await, before);
        // A later start applies it.
        let db = Db::migrate(pool).await.unwrap();
        assert_eq!(contents_with_mocks(db.pool()).await, before);
    }

    #[tokio::test]
    async fn a_mock_made_before_the_options_answers_as_before() {
        let pool = filled_before_mock_sessions().await;
        sqlx::migrate!("./migrations")
            .run_to(17, &pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO mock_responses (mock_id, position, method, params, result, duration_ms) \
             VALUES ('m', 1, 'tools/call', '{\"name\":\"a\"}', '{\"text\":\"a\"}', 5000)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let before = contents_with_mocks(&pool).await;

        let db = Db::migrate(pool).await.unwrap();

        assert_eq!(contents_with_mocks(db.pool()).await, before);
        let ask = async |params: serde_json::Value| {
            let request = serde_json::json!(
                {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params}
            );
            crate::mock::answer(&db, "m", &request).await.unwrap()
        };
        let matched = ask(serde_json::json!({"name": "a"})).await;
        assert_eq!(matched.message.unwrap()["result"]["text"], "a");
        assert_eq!(matched.wait, Duration::ZERO);
        let unmatched = ask(serde_json::json!({"name": "a", "arguments": {"b": 1}})).await;
        assert_eq!(unmatched.message.unwrap()["error"]["code"], -32602);
    }

    /// Runs all of a migration in a transaction that is never committed.
    async fn interrupt(pool: &SqlitePool, version: i64) {
        let migrator = sqlx::migrate!("./migrations");
        let migration = migrator.iter().find(|m| m.version == version).unwrap();
        assert!(!migration.no_tx, "the migration must run in a transaction");
        let mut tx = pool.begin().await.unwrap();
        sqlx::raw_sql(migration.sql.clone())
            .execute(&mut *tx)
            .await
            .unwrap();
        drop(tx);
    }

    #[tokio::test]
    async fn the_migration_for_imported_sessions_keeps_every_row() {
        let pool = filled_before_imports().await;
        let before = contents(&pool).await;
        assert_eq!(
            before.iter().map(Vec::len).collect::<Vec<_>>(),
            [2, 2, 3, 2]
        );

        let db = Db::migrate(pool).await.unwrap();

        assert_eq!(contents(db.pool()).await, before);
        let broken: Vec<String> =
            sqlx::query_scalar("SELECT \"table\" FROM pragma_foreign_key_check")
                .fetch_all(db.pool())
                .await
                .unwrap();
        assert!(broken.is_empty(), "{broken:?}");
        let indexes: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM sqlite_master WHERE type = 'index' \
             AND tbl_name IN ('sessions', 'messages') AND sql IS NOT NULL ORDER BY name",
        )
        .fetch_all(db.pool())
        .await
        .unwrap();
        assert_eq!(
            indexes,
            [
                "messages_errors",
                "messages_method",
                "messages_session",
                "sessions_mock",
                "sessions_server"
            ]
        );

        // The id of the deleted message is not given out again.
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO messages (session_id, direction, payload, bytes, ts) \
             VALUES ('s2', 'in', '{}', 2, 40) RETURNING id",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(id, 5);

        // The messages still go with their session, and the session with its server.
        sqlx::query("DELETE FROM servers WHERE id = 'a'")
            .execute(db.pool())
            .await
            .unwrap();
        assert_eq!(dump(db.pool(), "sessions", "id").await.len(), 1);
        assert_eq!(dump(db.pool(), "messages", "id").await.len(), 2);

        // Only an imported session is without a server.
        for (origin, server, allowed) in [
            ("imported", None, true),
            ("imported", Some("b"), false),
            ("studio", None, false),
            ("other", Some("b"), false),
        ] {
            let inserted = sqlx::query(
                "INSERT INTO sessions (id, server_id, origin, started_at) VALUES (?, ?, ?, 0)",
            )
            .bind(new_id())
            .bind(server)
            .bind(origin)
            .execute(db.pool())
            .await;
            assert_eq!(inserted.is_ok(), allowed, "{origin} {server:?}");
        }
    }

    #[tokio::test]
    async fn an_interrupted_migration_for_imported_sessions_changes_nothing() {
        let pool = filled_before_imports().await;
        let before = contents(&pool).await;

        interrupt(&pool, 15).await;

        assert_eq!(contents(&pool).await, before);
        // A later start applies it.
        let db = Db::migrate(pool).await.unwrap();
        assert_eq!(contents(db.pool()).await, before);
    }

    async fn table_names(db: &Db) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE '\\_%' ESCAPE '\\' \
             AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .fetch_all(db.pool())
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn migrations_create_all_tables() {
        let db = Db::open_in_memory().await.unwrap();
        let tables = table_names(&db).await;
        for expected in [
            "collections",
            "environments",
            "flows",
            "messages",
            "prices",
            "requests",
            "servers",
            "sessions",
            "spans",
        ] {
            assert!(
                tables.iter().any(|t| t == expected),
                "missing {expected}: {tables:?}"
            );
        }
    }

    #[tokio::test]
    async fn foreign_keys_are_enforced() {
        let db = Db::open_in_memory().await.unwrap();
        let result = sqlx::query(
            "INSERT INTO sessions (id, server_id, origin, started_at) VALUES ('s', 'missing', 'studio', 0)",
        )
        .execute(db.pool())
        .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn check_constraints_reject_bad_values() {
        let db = Db::open_in_memory().await.unwrap();
        let result = sqlx::query(
            "INSERT INTO servers (id, name, transport, created_at, updated_at) VALUES ('a', 'n', 'carrier-pigeon', 0, 0)",
        )
        .execute(db.pool())
        .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn file_database_persists_and_migrations_are_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/studio.sqlite");
        {
            let db = Db::open(&path).await.unwrap();
            sqlx::query("INSERT INTO environments (id, name) VALUES ('e', 'dev')")
                .execute(db.pool())
                .await
                .unwrap();
        }
        let db = Db::open(&path).await.unwrap();
        let name: String = sqlx::query_scalar("SELECT name FROM environments WHERE id = 'e'")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(name, "dev");
    }

    #[test]
    fn ids_are_unique_and_clock_moves_forward() {
        assert_ne!(new_id(), new_id());
        assert!(now_ms() > 1_700_000_000_000);
    }
}
