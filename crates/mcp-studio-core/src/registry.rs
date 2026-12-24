//! Server registry: CRUD for MCP server definitions.

use std::collections::BTreeMap;

use rmcp::model::ProtocolVersion;
use serde::{Deserialize, Serialize};
use specta::Type;
use sqlx::FromRow;

use crate::db::{new_id, now_ms, Db, DbError, DbResult};

/// How a server is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum TransportKind {
    Stdio,
    Http,
}

impl TransportKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Stdio => "stdio",
            Self::Http => "http",
        }
    }
}

/// What the user edits: everything except identity and timestamps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ServerInput {
    pub name: String,
    pub transport: TransportKind,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub cwd: Option<String>,
    pub url: Option<String>,
    pub headers: BTreeMap<String, String>,
    pub tags: Vec<String>,
    /// The server needs OAuth 2.1 sign-in (Streamable HTTP only).
    #[serde(default)]
    pub oauth: bool,
    /// Client ID registered by hand with the authorization server. Needed where dynamic client
    /// registration is not offered (Microsoft Entra ID); without it the app registers itself.
    #[serde(default)]
    pub oauth_client_id: Option<String>,
    /// Space-separated scopes to request. Empty: whatever the server advertises.
    #[serde(default)]
    pub oauth_scopes: Option<String>,
    /// Fixed port for the loopback redirect (`http://localhost:<port>/callback`), for authorization
    /// servers that match the registered redirect URI exactly. Empty: any free port.
    #[serde(default)]
    pub oauth_callback_port: Option<u16>,
    /// Take the token from the user's Azure login (Azure CLI or Azure Developer CLI) instead of an
    /// OAuth sign-in. For servers behind Microsoft Entra ID (Streamable HTTP only). `oauth_scopes`
    /// overrides the scope the server advertises.
    #[serde(default)]
    pub azure_credentials: bool,
    /// Folders offered to the server as its roots: absolute paths or `file://` URIs.
    #[serde(default)]
    pub roots: Vec<String>,
    /// The protocol version to connect with, one of the versions rmcp knows. Empty: automatic (the
    /// newest, with the fallback to `initialize`).
    #[serde(default)]
    pub protocol_version: Option<String>,
}

/// The version of this name, when this app knows it.
pub fn known_protocol_version(version: &str) -> Option<ProtocolVersion> {
    ProtocolVersion::KNOWN_VERSIONS
        .iter()
        .find(|known| known.as_str() == version)
        .cloned()
}

/// A stored server definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ServerDefinition {
    pub id: String,
    #[serde(flatten)]
    pub input: ServerInput,
    /// Unix milliseconds. Exported to TypeScript as `number` (specta forbids `i64`).
    #[specta(type = u32)]
    pub created_at: i64,
    #[specta(type = u32)]
    pub updated_at: i64,
}

impl ServerInput {
    /// Trims text fields and checks the rules for the chosen transport.
    pub fn normalized(mut self) -> DbResult<Self> {
        self.name = self.name.trim().to_owned();
        if self.name.is_empty() {
            return Err(DbError::Invalid("name is required".into()));
        }
        self.command = clean(self.command);
        self.cwd = clean(self.cwd);
        self.url = clean(self.url);
        self.tags = self
            .tags
            .into_iter()
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
            .collect();
        if self
            .env
            .keys()
            .chain(self.headers.keys())
            .any(|k| k.trim().is_empty())
        {
            return Err(DbError::Invalid(
                "environment and header names must not be empty".into(),
            ));
        }
        match self.transport {
            TransportKind::Stdio => {
                if self.command.is_none() {
                    return Err(DbError::Invalid(
                        "a command is required for stdio servers".into(),
                    ));
                }
                self.url = None;
                self.headers.clear();
                self.oauth = false;
                self.oauth_client_id = None;
                self.oauth_scopes = None;
                self.oauth_callback_port = None;
                self.azure_credentials = false;
            }
            TransportKind::Http => {
                let raw = self
                    .url
                    .as_deref()
                    .ok_or_else(|| DbError::Invalid("a URL is required for HTTP servers".into()))?;
                let parsed = url::Url::parse(raw)
                    .map_err(|e| DbError::Invalid(format!("invalid URL: {e}")))?;
                if !matches!(parsed.scheme(), "http" | "https") {
                    return Err(DbError::Invalid(
                        "URL must start with http:// or https://".into(),
                    ));
                }
                self.command = None;
                self.args.clear();
                self.env.clear();
                self.cwd = None;
            }
        }
        self.protocol_version = clean(self.protocol_version);
        if let Some(version) = &self.protocol_version {
            if known_protocol_version(version).is_none() {
                return Err(DbError::Invalid(format!(
                    "unknown protocol version \"{version}\""
                )));
            }
        }
        self.roots = normalize_roots(self.roots)?;
        self.oauth_client_id = clean(self.oauth_client_id);
        self.oauth_scopes = clean(self.oauth_scopes);
        if self.oauth && self.azure_credentials {
            return Err(DbError::Invalid(
                "OAuth sign-in and Azure credentials cannot be combined".into(),
            ));
        }
        if !self.oauth {
            self.oauth_client_id = None;
            self.oauth_callback_port = None;
            if !self.azure_credentials {
                self.oauth_scopes = None;
            }
        }
        if self.oauth_callback_port == Some(0) {
            self.oauth_callback_port = None;
        }
        Ok(self)
    }
}

/// A root as the server sees it: its `file://` URI and a name for people.
pub fn root_uri(root: &str) -> Option<(String, String)> {
    let url = if root.starts_with("file://") {
        url::Url::parse(root).ok()?
    } else {
        url::Url::from_file_path(root).ok()?
    };
    let name = url
        .to_file_path()
        .ok()
        .and_then(|path| path.file_name().map(|n| n.to_string_lossy().into_owned()))
        .or_else(|| {
            url.path_segments()
                .and_then(|mut segments| segments.rfind(|s| !s.is_empty()))
                .map(str::to_owned)
        })
        .unwrap_or_default();
    Some((url.to_string(), name))
}

fn normalize_roots(roots: Vec<String>) -> DbResult<Vec<String>> {
    let mut clean: Vec<String> = Vec::new();
    for root in roots {
        let root = root.trim().to_owned();
        if root.is_empty() || clean.contains(&root) {
            continue;
        }
        if root_uri(&root).is_none() {
            return Err(DbError::Invalid(format!(
                "root \"{root}\" must be an absolute folder path or a file:// URI"
            )));
        }
        clean.push(root);
    }
    Ok(clean)
}

fn clean(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

#[derive(FromRow)]
struct Row {
    id: String,
    name: String,
    transport: String,
    command: Option<String>,
    args: String,
    env: String,
    cwd: Option<String>,
    url: Option<String>,
    headers: String,
    tags: String,
    oauth: bool,
    oauth_client_id: Option<String>,
    oauth_scopes: Option<String>,
    oauth_callback_port: Option<u16>,
    azure_credentials: bool,
    roots: String,
    protocol_version: Option<String>,
    created_at: i64,
    updated_at: i64,
}

impl TryFrom<Row> for ServerDefinition {
    type Error = DbError;

    fn try_from(row: Row) -> DbResult<Self> {
        let id = row.id.clone();
        let json = |e: serde_json::Error| DbError::Invalid(format!("corrupt server row {id}: {e}"));
        Ok(Self {
            id: row.id.clone(),
            input: ServerInput {
                name: row.name.clone(),
                transport: if row.transport == "http" {
                    TransportKind::Http
                } else {
                    TransportKind::Stdio
                },
                command: row.command.clone(),
                args: serde_json::from_str(&row.args).map_err(json)?,
                env: serde_json::from_str(&row.env).map_err(json)?,
                cwd: row.cwd.clone(),
                url: row.url.clone(),
                headers: serde_json::from_str(&row.headers).map_err(json)?,
                tags: serde_json::from_str(&row.tags).map_err(json)?,
                oauth: row.oauth,
                oauth_client_id: row.oauth_client_id.clone(),
                oauth_scopes: row.oauth_scopes.clone(),
                oauth_callback_port: row.oauth_callback_port,
                azure_credentials: row.azure_credentials,
                roots: serde_json::from_str(&row.roots).map_err(json)?,
                // Not checked here: a version this app no longer knows must not break the list.
                protocol_version: row.protocol_version.clone(),
            },
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

const SELECT_ALL: &str =
    "SELECT id, name, transport, command, args, env, cwd, url, headers, tags, \
     oauth, oauth_client_id, oauth_scopes, oauth_callback_port, azure_credentials, roots, protocol_version, created_at, updated_at FROM servers ORDER BY name COLLATE NOCASE";
const SELECT_ONE: &str =
    "SELECT id, name, transport, command, args, env, cwd, url, headers, tags, \
     oauth, oauth_client_id, oauth_scopes, oauth_callback_port, azure_credentials, roots, protocol_version, created_at, updated_at FROM servers WHERE id = ?";

/// Access to stored server definitions.
#[derive(Clone, Debug)]
pub struct Registry {
    db: Db,
}

impl Registry {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub async fn list(&self) -> DbResult<Vec<ServerDefinition>> {
        let rows: Vec<Row> = sqlx::query_as(SELECT_ALL).fetch_all(self.db.pool()).await?;
        rows.into_iter().map(ServerDefinition::try_from).collect()
    }

    pub async fn get(&self, id: &str) -> DbResult<ServerDefinition> {
        let row: Option<Row> = sqlx::query_as(SELECT_ONE)
            .bind(id)
            .fetch_optional(self.db.pool())
            .await?;
        row.ok_or_else(|| DbError::NotFound(format!("server {id}")))?
            .try_into()
    }

    pub async fn create(&self, input: ServerInput) -> DbResult<ServerDefinition> {
        let input = input.normalized()?;
        self.ensure_unique_name(&input.name, None).await?;
        let id = new_id();
        let now = now_ms();
        sqlx::query(
            "INSERT INTO servers (id, name, transport, command, args, env, cwd, url, headers, tags, oauth, \
             oauth_client_id, oauth_scopes, oauth_callback_port, azure_credentials, roots, protocol_version, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(&input.name)
        .bind(input.transport.as_str())
        .bind(&input.command)
        .bind(serde_json::to_string(&input.args).unwrap_or_default())
        .bind(serde_json::to_string(&input.env).unwrap_or_default())
        .bind(&input.cwd)
        .bind(&input.url)
        .bind(serde_json::to_string(&input.headers).unwrap_or_default())
        .bind(serde_json::to_string(&input.tags).unwrap_or_default())
        .bind(input.oauth)
        .bind(&input.oauth_client_id)
        .bind(&input.oauth_scopes)
        .bind(input.oauth_callback_port)
        .bind(input.azure_credentials)
        .bind(serde_json::to_string(&input.roots).unwrap_or_default())
        .bind(&input.protocol_version)
        .bind(now)
        .bind(now)
        .execute(self.db.pool())
        .await?;
        self.get(&id).await
    }

    pub async fn update(&self, id: &str, input: ServerInput) -> DbResult<ServerDefinition> {
        let input = input.normalized()?;
        self.ensure_unique_name(&input.name, Some(id)).await?;
        let result = sqlx::query(
            "UPDATE servers SET name = ?, transport = ?, command = ?, args = ?, env = ?, cwd = ?, url = ?, \
             headers = ?, tags = ?, oauth = ?, \
             oauth_client_id = ?, oauth_scopes = ?, oauth_callback_port = ?, azure_credentials = ?, roots = ?, protocol_version = ?, updated_at = ? WHERE id = ?",
        )
        .bind(&input.name)
        .bind(input.transport.as_str())
        .bind(&input.command)
        .bind(serde_json::to_string(&input.args).unwrap_or_default())
        .bind(serde_json::to_string(&input.env).unwrap_or_default())
        .bind(&input.cwd)
        .bind(&input.url)
        .bind(serde_json::to_string(&input.headers).unwrap_or_default())
        .bind(serde_json::to_string(&input.tags).unwrap_or_default())
        .bind(input.oauth)
        .bind(&input.oauth_client_id)
        .bind(&input.oauth_scopes)
        .bind(input.oauth_callback_port)
        .bind(input.azure_credentials)
        .bind(serde_json::to_string(&input.roots).unwrap_or_default())
        .bind(&input.protocol_version)
        .bind(now_ms())
        .bind(id)
        .execute(self.db.pool())
        .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound(format!("server {id}")));
        }
        self.get(id).await
    }

    pub async fn delete(&self, id: &str) -> DbResult<()> {
        let result = sqlx::query("DELETE FROM servers WHERE id = ?")
            .bind(id)
            .execute(self.db.pool())
            .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound(format!("server {id}")));
        }
        Ok(())
    }

    async fn ensure_unique_name(&self, name: &str, except: Option<&str>) -> DbResult<()> {
        let existing: Option<String> =
            sqlx::query_scalar("SELECT id FROM servers WHERE name = ? COLLATE NOCASE AND id != ?")
                .bind(name)
                .bind(except.unwrap_or(""))
                .fetch_optional(self.db.pool())
                .await?;
        match existing {
            Some(_) => Err(DbError::Invalid(format!(
                "a server named \"{name}\" already exists"
            ))),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn stdio(name: &str) -> ServerInput {
        ServerInput {
            name: name.into(),
            transport: TransportKind::Stdio,
            command: Some("npx".into()),
            args: vec!["-y".into(), "server-everything".into()],
            env: BTreeMap::from([("DEBUG".into(), "1".into())]),
            cwd: None,
            url: None,
            headers: BTreeMap::new(),
            tags: vec!["dev".into()],
            oauth: false,
            oauth_client_id: None,
            oauth_scopes: None,
            oauth_callback_port: None,
            azure_credentials: false,
            roots: vec![],
            protocol_version: None,
        }
    }

    fn http(name: &str, url: &str) -> ServerInput {
        ServerInput {
            name: name.into(),
            transport: TransportKind::Http,
            command: None,
            args: vec![],
            env: BTreeMap::new(),
            cwd: None,
            url: Some(url.into()),
            headers: BTreeMap::from([("Authorization".into(), "keyring:x".into())]),
            tags: vec![],
            oauth: false,
            oauth_client_id: None,
            oauth_scopes: None,
            oauth_callback_port: None,
            azure_credentials: false,
            roots: vec![],
            protocol_version: None,
        }
    }

    async fn registry() -> Registry {
        Registry::new(Db::open_in_memory().await.unwrap())
    }

    #[tokio::test]
    async fn create_and_get_roundtrip() {
        let registry = registry().await;
        let created = registry.create(stdio("Everything")).await.unwrap();
        assert_eq!(registry.get(&created.id).await.unwrap(), created);
        assert_eq!(created.input.args, vec!["-y", "server-everything"]);
        assert_eq!(created.input.env["DEBUG"], "1");
        assert!(created.created_at > 0);
    }

    #[tokio::test]
    async fn list_is_sorted_case_insensitively() {
        let registry = registry().await;
        for name in ["beta", "Alpha", "charlie"] {
            registry.create(stdio(name)).await.unwrap();
        }
        let names: Vec<_> = registry
            .list()
            .await
            .unwrap()
            .into_iter()
            .map(|s| s.input.name)
            .collect();
        assert_eq!(names, ["Alpha", "beta", "charlie"]);
    }

    #[tokio::test]
    async fn update_changes_fields_and_bumps_timestamp() {
        let registry = registry().await;
        let created = registry.create(stdio("One")).await.unwrap();
        let updated = registry
            .update(&created.id, http("One", "https://example.com/mcp"))
            .await
            .unwrap();
        assert_eq!(updated.input.transport, TransportKind::Http);
        assert_eq!(updated.input.command, None);
        assert!(updated.input.args.is_empty());
        assert!(updated.updated_at >= created.updated_at);
        assert_eq!(updated.created_at, created.created_at);
    }

    #[tokio::test]
    async fn oauth_client_settings_are_trimmed_stored_and_dropped_without_oauth() {
        let registry = registry().await;
        let mut remote = http("Entra", "https://mcp.dev.azure.com/org");
        remote.oauth = true;
        remote.oauth_client_id = Some("  app-id ".into());
        remote.oauth_scopes = Some("  ".into());
        remote.oauth_callback_port = Some(3118);
        let created = registry.create(remote.clone()).await.unwrap().input;
        assert_eq!(created.oauth_client_id.as_deref(), Some("app-id"));
        assert_eq!(created.oauth_scopes, None);
        assert_eq!(created.oauth_callback_port, Some(3118));

        remote.oauth = false;
        remote.name = "other".into();
        let plain = registry.create(remote).await.unwrap().input;
        assert_eq!(plain.oauth_client_id, None);
        assert_eq!(plain.oauth_callback_port, None);
    }

    #[tokio::test]
    async fn oauth_flag_is_stored_for_http_servers_and_dropped_for_stdio() {
        let registry = registry().await;
        let mut remote = http("Remote", "https://example.com/mcp");
        remote.oauth = true;
        let created = registry.create(remote).await.unwrap();
        assert!(created.input.oauth);
        assert!(registry.get(&created.id).await.unwrap().input.oauth);

        let mut local = stdio("Local");
        local.oauth = true;
        assert!(!registry.create(local).await.unwrap().input.oauth);
    }

    #[tokio::test]
    async fn delete_removes_and_reports_missing() {
        let registry = registry().await;
        let created = registry.create(stdio("Gone")).await.unwrap();
        registry.delete(&created.id).await.unwrap();
        assert!(matches!(
            registry.get(&created.id).await,
            Err(DbError::NotFound(_))
        ));
        assert!(matches!(
            registry.delete(&created.id).await,
            Err(DbError::NotFound(_))
        ));
        assert!(matches!(
            registry.update("nope", stdio("x")).await,
            Err(DbError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn names_must_be_unique_ignoring_case() {
        let registry = registry().await;
        let first = registry.create(stdio("Server")).await.unwrap();
        assert!(matches!(
            registry.create(stdio("server")).await,
            Err(DbError::Invalid(_))
        ));
        // Renaming a server to its own name (or case variant) is fine.
        registry.update(&first.id, stdio("SERVER")).await.unwrap();
    }

    #[tokio::test]
    async fn validation_rejects_bad_input() {
        let registry = registry().await;
        assert!(registry.create(stdio("   ")).await.is_err());
        let mut no_command = stdio("a");
        no_command.command = Some("  ".into());
        assert!(registry.create(no_command).await.is_err());
        assert!(registry.create(http("b", "not a url")).await.is_err());
        assert!(registry
            .create(http("c", "ftp://example.com"))
            .await
            .is_err());
        let mut bad_header = http("d", "http://localhost:3000/mcp");
        bad_header.headers.insert(" ".into(), "v".into());
        assert!(registry.create(bad_header).await.is_err());
    }

    #[test]
    fn normalization_trims_and_drops_irrelevant_fields() {
        let mut input = stdio("  spaced  ");
        input.tags = vec![" a ".into(), "".into()];
        input.url = Some("http://ignored".into());
        input.headers.insert("X".into(), "y".into());
        let normalized = input.normalized().unwrap();
        assert_eq!(normalized.name, "spaced");
        assert_eq!(normalized.tags, vec!["a"]);
        assert_eq!(normalized.url, None);
        assert!(normalized.headers.is_empty());
    }

    #[tokio::test]
    async fn roots_are_cleaned_stored_and_read_back() {
        let registry = registry().await;
        let mut input = stdio("With roots");
        input.roots = vec![
            "  file:///work/app ".into(),
            "".into(),
            "file:///work/app".into(),
            "file:///work/lib".into(),
        ];
        let created = registry.create(input).await.unwrap();
        assert_eq!(
            created.input.roots,
            ["file:///work/app", "file:///work/lib"]
        );
        assert_eq!(registry.get(&created.id).await.unwrap(), created);
    }

    #[test]
    fn a_root_must_be_an_absolute_path_or_a_file_uri() {
        for bad in ["relative/dir", "https://example.com/x", "work"] {
            let mut input = stdio("r");
            input.roots = vec![bad.into()];
            assert!(input.normalized().is_err(), "{bad}");
        }
    }

    #[test]
    fn a_root_becomes_a_uri_with_the_folder_name() {
        let (uri, name) = root_uri("file:///work/my%20app/").unwrap();
        assert_eq!(uri, "file:///work/my%20app/");
        assert_eq!(name, "my app");
        #[cfg(unix)]
        assert_eq!(
            root_uri("/work/app").unwrap(),
            ("file:///work/app".into(), "app".into())
        );
    }

    #[tokio::test]
    async fn create_and_update_reject_an_unknown_protocol_version() {
        let registry = registry().await;
        let mut input = stdio("Pinned");
        input.protocol_version = Some("2025-01-01".into());
        let error = registry.create(input.clone()).await.unwrap_err();
        assert!(error.to_string().contains("2025-01-01"), "{error}");
        assert!(registry.list().await.unwrap().is_empty());

        input.protocol_version = Some(" 2025-06-18 ".into());
        let created = registry.create(input.clone()).await.unwrap();
        assert_eq!(
            created.input.protocol_version.as_deref(),
            Some("2025-06-18")
        );

        input.protocol_version = Some("latest".into());
        assert!(registry.update(&created.id, input.clone()).await.is_err());
        input.protocol_version = Some("".into());
        let updated = registry.update(&created.id, input).await.unwrap();
        assert_eq!(updated.input.protocol_version, None);
    }

    #[tokio::test]
    async fn a_stored_version_that_is_no_longer_known_does_not_break_the_list() {
        let registry = registry().await;
        let created = registry.create(stdio("Old")).await.unwrap();
        sqlx::query("UPDATE servers SET protocol_version = '1999-01-01'")
            .execute(registry.db.pool())
            .await
            .unwrap();
        let listed = registry.list().await.unwrap();
        assert_eq!(listed[0].id, created.id);
        assert_eq!(
            listed[0].input.protocol_version.as_deref(),
            Some("1999-01-01")
        );
    }

    #[tokio::test]
    async fn an_existing_database_migrates_with_every_server_on_automatic() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("studio.db");
        let pool = sqlx::SqlitePool::connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(true),
        )
        .await
        .unwrap();
        sqlx::migrate!("./migrations")
            .run_to(11, &pool)
            .await
            .unwrap();
        for id in ["a", "b"] {
            sqlx::query(
                "INSERT INTO servers (id, name, transport, command, created_at, updated_at) \
                 VALUES (?, ?, 'stdio', 'npx', 1, 1)",
            )
            .bind(id)
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        }
        pool.close().await;

        let servers = Registry::new(Db::open(&path).await.unwrap())
            .list()
            .await
            .unwrap();
        assert_eq!(servers.len(), 2);
        assert!(servers.iter().all(|s| s.input.protocol_version.is_none()));
    }
}
