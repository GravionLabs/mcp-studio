//! Exports one recorded session as a JSON file, with secrets masked, and imports such a file.
//!
//! The file holds the messages and what they say about the server and the client. It never holds
//! the definition of the server: no environment values, headers, command line or paths.
//!
//! Masking works on the parsed messages. In the text they hold, a secret of the server is also found
//! where it is escaped as in JSON, once or more. See [`MaskedCounts`] for what is masked.
//!
//! The user adds own [`MaskingRules`] for arguments and results. They are applied after the masking
//! of secrets, which has no switch, so they can only mask more.
//!
//! An imported session belongs to no server. It gets an id of its own, and nothing of the file is
//! used as an id in the database.

use std::{
    borrow::Cow,
    collections::BTreeMap,
    io::{Read, Write},
    path::Path,
};

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use specta::Type;

use crate::{
    db::{new_id, now_ms, Db, DbError, DbResult},
    environments::Environments,
    message_store::describe,
    oauth::credential_key,
    placeholders::{placeholders_in, resolve_str},
    recording::Direction,
    registry::{Registry, ServerDefinition},
    secrets::{reference_name, Redactor, SecretStore, MASK},
    settings::Settings,
    tokens::TokenSource,
};

const FORMAT: &str = "mcp-studio-session";
const VERSION: u32 = 1;
/// A larger file is not imported.
const MAX_FILE_BYTES: u64 = 200_000_000;
/// The latest time a `Date` of the frontend can hold.
const MAX_TIME_MS: i64 = 8_640_000_000_000_000;

const CLIENT_INFO_META: &str = "io.modelcontextprotocol/clientInfo";
const SERVER_INFO_META: &str = "io.modelcontextprotocol/serverInfo";
const PROTOCOL_VERSION_META: &str = "io.modelcontextprotocol/protocolVersion";

/// The setting that remembers the [`MaskingRules`] of the last export.
const RULES_SETTING: &str = "session_export_masking";
/// How large a compiled pattern may become.
const PATTERN_SIZE_LIMIT: usize = 1 << 20;
/// How much of the masked message a preview shows.
const SAMPLE_CHARS: usize = 4000;

/// Stands for [`MASK`] while the running text around an already masked value is searched, so that
/// the value is not counted twice.
const MASKED: &str = "\u{e000}masked\u{e000}";

/// A recorded or imported session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub id: String,
    /// `studio`, `proxy`, `imported` or `mock` (a client of a mock).
    pub origin: String,
    #[specta(type = u32)]
    pub started_at: i64,
    /// Empty while the session is still being recorded.
    #[specta(type = Option<u32>)]
    pub ended_at: Option<i64>,
    #[specta(type = u32)]
    pub messages: i64,
    /// Name of the server: the registered one, or the one the imported file names. For a session of
    /// a mock, the name of the mock.
    pub server_name: String,
    /// Name of the file of an imported session.
    pub file_name: Option<String>,
}

/// How many places of an exported file are masked, by what gave them away.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MaskedCounts {
    /// Values of secrets the server uses, including those masked when the message was recorded.
    pub secrets: u32,
    /// `Authorization`, `Cookie` and API key headers.
    pub headers: u32,
    pub bearer_tokens: u32,
    /// Values under keys named like a secret, such as `password` or `apiKey`.
    pub named_values: u32,
}

/// What the user wants masked besides the secrets. An empty entry is no rule.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MaskingRules {
    /// Regular expressions of the crate `regex`; what they match is masked.
    pub patterns: Vec<String>,
    /// JSON pointers into the arguments of a request or the result of a response, with `*` for
    /// every key or index of one level.
    pub paths: Vec<String>,
}

/// What one pattern or path of [`MaskingRules`] does.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RuleCheck {
    /// The places of the file it masks.
    pub hits: u32,
    /// Why it cannot be used.
    pub error: Option<String>,
}

/// What an export would write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionExportPreview {
    pub masked: MaskedCounts,
    #[specta(type = u32)]
    pub messages: i64,
    /// The id of the newest message counted; [`export`] writes no newer one.
    #[specta(type = u32)]
    pub last_message_id: i64,
    /// The session is still being recorded.
    pub open: bool,
    /// One per pattern of the rules, in their order.
    pub patterns: Vec<RuleCheck>,
    /// One per path of the rules, in their order.
    pub paths: Vec<RuleCheck>,
    /// One message as it would be written, masked, and cut off when long: the first one a rule
    /// hits, else the first with arguments or a result.
    pub sample: Option<String>,
}

type SummaryRow = (
    String,
    String,
    i64,
    Option<i64>,
    i64,
    String,
    Option<String>,
);

/// The sessions of a server, or without one all sessions, also the imported ones and those of mocks; newest
/// first.
pub async fn sessions(db: &Db, server_id: Option<&str>) -> DbResult<Vec<SessionSummary>> {
    let rows: Vec<SummaryRow> = sqlx::query_as(
        "SELECT s.id, s.origin, s.started_at, s.ended_at, \
         (SELECT COUNT(*) FROM messages m WHERE m.session_id = s.id), \
         COALESCE(v.name, k.name, s.imported_server, ''), s.imported_file \
         FROM sessions s LEFT JOIN servers v ON v.id = s.server_id \
         LEFT JOIN mocks k ON k.id = s.mock_id \
         WHERE ?1 IS NULL OR s.server_id = ?1 \
         ORDER BY s.started_at DESC, s.rowid DESC",
    )
    .bind(server_id)
    .fetch_all(db.pool())
    .await?;
    Ok(rows.into_iter().map(summary).collect())
}

fn summary(row: SummaryRow) -> SessionSummary {
    let (id, origin, started_at, ended_at, messages, server_name, file_name) = row;
    SessionSummary {
        id,
        origin,
        started_at,
        ended_at,
        messages,
        server_name,
        file_name,
    }
}

/// Removes one imported session with its messages. A recorded session is not removed this way.
pub async fn remove_imported(db: &Db, session_id: &str) -> DbResult<()> {
    let removed = sqlx::query("DELETE FROM sessions WHERE id = ? AND origin = 'imported'")
        .bind(session_id)
        .execute(db.pool())
        .await?
        .rows_affected();
    if removed == 0 {
        return Err(DbError::NotFound(format!("imported session {session_id}")));
    }
    Ok(())
}

/// What an exported file holds, as far as it is stored again.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionFile {
    server: FileServer,
    protocol_version: Option<String>,
    started_at: i64,
    ended_at: Option<i64>,
    messages: Vec<FileMessage>,
}

#[derive(Deserialize)]
struct FileServer {
    name: String,
    info: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileMessage {
    direction: Direction,
    ts: i64,
    bytes: u32,
    tokens: Option<u32>,
    token_source: Option<TokenSource>,
    message: Value,
}

/// Stores the session of the file at `path` as a new imported session, as a whole or not at all.
pub async fn import(db: &Db, path: &Path) -> DbResult<SessionSummary> {
    let file_name = path
        .file_name()
        .ok_or_else(|| DbError::Invalid("the path names no file".into()))?
        .to_string_lossy()
        .into_owned();
    let owned = path.to_owned();
    // Reading and parsing a large file takes a while.
    let file = tokio::task::spawn_blocking(move || read_file(&owned))
        .await
        .map_err(|e| DbError::Invalid(e.to_string()))??;

    let id = new_id();
    let last = file.messages.iter().map(|m| m.ts).max();
    // An imported session is over, so that retention can remove it.
    let ended_at = file
        .ended_at
        .or(last)
        .unwrap_or(file.started_at)
        .min(now_ms());
    let count = file.messages.len() as i64;
    let mut tx = db.pool().begin().await?;
    sqlx::query(
        "INSERT INTO sessions (id, origin, started_at, ended_at, protocol_version, server_info, \
         imported_file, imported_server) VALUES (?, 'imported', ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(file.started_at)
    .bind(ended_at)
    .bind(&file.protocol_version)
    .bind(file.server.info.map(|info| info.to_string()))
    .bind(&file_name)
    .bind(&file.server.name)
    .execute(&mut *tx)
    .await?;
    for message in file.messages {
        let (jsonrpc_id, method, is_error) = describe(&message.message);
        sqlx::query(
            "INSERT INTO messages (session_id, direction, jsonrpc_id, method, payload, bytes, \
             is_error, tokens, token_source, ts) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(match message.direction {
            Direction::Out => "out",
            Direction::In => "in",
        })
        .bind(jsonrpc_id)
        .bind(method)
        .bind(message.message.to_string())
        .bind(i64::from(message.bytes))
        .bind(is_error)
        .bind(message.tokens.map(i64::from))
        .bind(message.token_source.map(TokenSource::as_str))
        .bind(message.ts)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;

    Ok(SessionSummary {
        id,
        origin: "imported".into(),
        started_at: file.started_at,
        ended_at: Some(ended_at),
        messages: count,
        server_name: file.server.name,
        file_name: Some(file_name),
    })
}

/// Why a file is not imported.
pub(crate) fn refused(reason: impl std::fmt::Display) -> DbError {
    DbError::Invalid(format!("not imported: {reason}"))
}

/// The content of a file to import, which has at most 200 MB.
pub(crate) fn read_limited(path: &Path) -> DbResult<Vec<u8>> {
    let unreadable = |e: std::io::Error| refused(format!("the file cannot be read: {e}"));
    let too_large = || refused("the file is larger than 200 MB");

    let file = std::fs::File::open(path).map_err(unreadable)?;
    let size = file.metadata().map_err(unreadable)?.len();
    if size > MAX_FILE_BYTES {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(size as usize);
    // The file can grow while it is read.
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(too_large());
    }
    Ok(bytes)
}

/// The JSON of a file that names this `format` and `version`.
pub(crate) fn parse_file(bytes: &[u8], format: &str, version: u32) -> DbResult<Value> {
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|e| refused(format!("the file is not valid JSON: {e}")))?;
    if value["format"] != format {
        return Err(refused(format!(
            "the file has another format, not \"{format}\""
        )));
    }
    match value["version"].as_u64() {
        Some(found) if found == u64::from(version) => Ok(value),
        Some(found) if found > u64::from(version) => Err(refused(format!(
            "the file has the newer version {found}, this app reads version {version}"
        ))),
        _ => Err(refused(format!(
            "the file does not name the version {version}"
        ))),
    }
}

/// Reads and checks a session file. Every refusal names its reason.
fn read_file(path: &Path) -> DbResult<SessionFile> {
    let value = parse_file(&read_limited(path)?, FORMAT, VERSION)?;
    let file: SessionFile = serde_json::from_value(value)
        .map_err(|e| refused(format!("the file is not a complete session: {e}")))?;
    let times = file.messages.iter().map(|m| m.ts);
    if times
        .chain([file.started_at])
        .chain(file.ended_at)
        .any(|time| !(0..=MAX_TIME_MS).contains(&time))
    {
        return Err(refused("the file holds a time out of range"));
    }
    Ok(file)
}

/// The rules of the last export; none before the first.
pub async fn remembered_rules(db: &Db) -> DbResult<MaskingRules> {
    let stored = Settings::new(db.clone()).get(RULES_SETTING).await?;
    stored.map_or_else(
        || Ok(MaskingRules::default()),
        |text| serde_json::from_str(&text).map_err(|e| DbError::Invalid(e.to_string())),
    )
}

async fn remember_rules(db: &Db, rules: &MaskingRules) -> DbResult<()> {
    let filled = |entries: &[String]| -> Vec<String> {
        entries.iter().filter(|e| !e.is_empty()).cloned().collect()
    };
    let rules = MaskingRules {
        patterns: filled(&rules.patterns),
        paths: filled(&rules.paths),
    };
    let text = serde_json::to_string(&rules).map_err(|e| DbError::Invalid(e.to_string()))?;
    Settings::new(db.clone()).set(RULES_SETTING, &text).await
}

/// What [`export`] would mask in the session as it is stored now. Writes nothing. A rule that cannot
/// be used says why, and the others are applied.
pub async fn preview(
    db: &Db,
    secrets: &dyn SecretStore,
    session_id: &str,
    rules: &MaskingRules,
) -> DbResult<SessionExportPreview> {
    let mut own = OwnRules::new(rules);
    let document = document(db, secrets, session_id, None, &mut own).await?;
    Ok(SessionExportPreview {
        masked: document.masked,
        messages: document.messages,
        last_message_id: document.last_message_id,
        open: document.open,
        patterns: own.pattern_checks,
        paths: own.path_checks,
        sample: document.sample,
    })
}

/// Writes the session to `path`, completely or not at all, and remembers `rules` for the next export.
/// A rule that cannot be used stops it. `last_message_id` limits the file to the messages a
/// [`preview`] counted.
pub async fn export(
    db: &Db,
    secrets: &dyn SecretStore,
    session_id: &str,
    last_message_id: Option<i64>,
    path: &Path,
    rules: &MaskingRules,
) -> DbResult<MaskedCounts> {
    let mut own = OwnRules::new(rules);
    if let Some(error) = own.first_error() {
        return Err(DbError::Invalid(format!("nothing exported: {error}")));
    }
    let document = document(db, secrets, session_id, last_message_id, &mut own).await?;
    let text = serde_json::to_string_pretty(&document.value)
        .map_err(|e| DbError::Invalid(e.to_string()))?;
    remember_rules(db, rules).await?;
    write_atomically(path, &text)
        .map_err(|e| DbError::Invalid(format!("could not write {}: {e}", path.display())))?;
    Ok(document.masked)
}

/// Writes a temporary file next to `path` and renames it over `path`.
pub(crate) fn write_atomically(path: &Path, content: &str) -> std::io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::other("the path names no file"))?;
    let temporary = path.with_file_name(format!(".{}.{}.tmp", name.to_string_lossy(), new_id()));
    let written = std::fs::File::create_new(&temporary)
        .and_then(|mut file| {
            file.write_all(content.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&temporary, path));
    if written.is_err() {
        // The failure to report is the one of writing, not of this clean-up.
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

struct Document {
    value: Value,
    masked: MaskedCounts,
    messages: i64,
    last_message_id: i64,
    open: bool,
    sample: Option<String>,
}

type SessionRow = (
    Option<String>,
    String,
    i64,
    Option<i64>,
    Option<String>,
    Option<String>,
);

type MessageRow = (i64, String, i64, i64, Option<i64>, Option<String>, String);

async fn document(
    db: &Db,
    secrets: &dyn SecretStore,
    session_id: &str,
    up_to: Option<i64>,
    own: &mut OwnRules,
) -> DbResult<Document> {
    let row: Option<SessionRow> = sqlx::query_as(
        "SELECT server_id, origin, started_at, ended_at, protocol_version, server_info \
         FROM sessions WHERE id = ?",
    )
    .bind(session_id)
    .fetch_optional(db.pool())
    .await?;
    let (server_id, origin, started_at, ended_at, protocol_version, server_info) =
        row.ok_or_else(|| DbError::NotFound(format!("session {session_id}")))?;
    let server_id = server_id.ok_or_else(|| {
        let what = if origin == "mock" {
            "a session of a mock"
        } else {
            "an imported session"
        };
        DbError::Invalid(format!("{what} cannot be exported"))
    })?;
    let server = Registry::new(db.clone()).get(&server_id).await?;
    let mut masker = Masker::new(known_secrets(db, secrets, &server).await?);

    let up_to = up_to.unwrap_or(i64::MAX);
    let rows: Vec<MessageRow> = sqlx::query_as(
        "SELECT id, direction, ts, bytes, tokens, token_source, payload FROM messages \
         WHERE session_id = ? AND id <= ? ORDER BY id",
    )
    .bind(session_id)
    .bind(up_to)
    .fetch_all(db.pool())
    .await?;
    let newer: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM messages WHERE session_id = ? AND id > ?)",
    )
    .bind(session_id)
    .bind(up_to)
    .fetch_one(db.pool())
    .await?;
    // A file that lacks messages is not the whole session, even when the session has ended since.
    let open = ended_at.is_none() || newer;

    let mut said = Said::default();
    let mut messages = Vec::with_capacity(rows.len());
    let (mut hit, mut fallback) = (None, None);
    let last_message_id = rows.last().map_or(0, |row| row.0);
    for (id, direction, ts, bytes, tokens, token_source, payload) in rows {
        // Keeping the text instead would leave the values under secret keys in it.
        let mut payload: Value = parse_masked(&payload).map_err(|e| {
            DbError::Invalid(format!(
                "message {id} cannot be read, nothing exported: {e}"
            ))
        })?;
        said.read(&payload);
        masker.mask(&mut payload);
        let before = own.hits;
        let applies = own.message(&mut payload);
        if hit.is_none() && own.hits > before {
            hit = Some(sample_of(&payload));
        } else if fallback.is_none() && applies {
            fallback = Some(sample_of(&payload));
        }
        messages.push(json!({
            "direction": direction,
            "ts": ts,
            "bytes": bytes,
            "tokens": tokens,
            "tokenSource": token_source,
            "message": payload,
        }));
    }

    let stored_info = server_info.and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let mut header = json!({
        "server": {
            "name": server.input.name,
            "info": stored_info.or(said.server_info),
        },
        "protocolVersion": protocol_version.or(said.protocol_version),
        "clientInfo": said.client_info,
    });
    masker.mask(&mut header);
    own.header(&mut header, said.server_info_in_meta);

    let count = messages.len() as i64;
    let mut value = Map::new();
    value.insert("format".into(), FORMAT.into());
    value.insert("version".into(), VERSION.into());
    value.insert("exportedAt".into(), now_ms().into());
    if let Value::Object(header) = header {
        value.extend(header);
    }
    value.insert("origin".into(), origin.into());
    value.insert("startedAt".into(), started_at.into());
    value.insert("endedAt".into(), json!(if open { None } else { ended_at }));
    value.insert("open".into(), open.into());
    value.insert("messages".into(), Value::Array(messages));
    Ok(Document {
        value: Value::Object(value),
        masked: masker.counts,
        messages: count,
        last_message_id,
        open,
        sample: hit.or(fallback),
    })
}

/// A message as a preview shows it.
fn sample_of(message: &Value) -> String {
    let text = format!("{message:#}");
    match text.char_indices().nth(SAMPLE_CHARS) {
        Some((end, _)) => format!("{}\n…", &text[..end]),
        None => text,
    }
}

/// One level of a path.
enum Step {
    /// `*`: every key or index.
    Every,
    /// A key, or an index of a list.
    Name(String),
}

fn pattern_of(text: &str) -> Result<Regex, String> {
    RegexBuilder::new(text)
        .size_limit(PATTERN_SIZE_LIMIT)
        .build()
        .map_err(|e| format!("the pattern \"{text}\" is not valid: {e}"))
}

/// The steps of a JSON pointer (RFC 6901).
fn steps_of(path: &str) -> Result<Vec<Step>, String> {
    let invalid = |why: &str| format!("the path \"{path}\" is not valid: {why}");
    let tokens = path
        .strip_prefix('/')
        .ok_or_else(|| invalid("a JSON pointer starts with \"/\""))?;
    tokens
        .split('/')
        .map(|token| {
            if token == "*" {
                return Ok(Step::Every);
            }
            let mut parts = token.split('~');
            let mut name = parts.next().unwrap_or_default().to_owned();
            for part in parts {
                let (c, rest) = match part.split_at_checked(1) {
                    Some(("0", rest)) => ('~', rest),
                    Some(("1", rest)) => ('/', rest),
                    _ => return Err(invalid("\"~\" is written as \"~0\", \"/\" as \"~1\"")),
                };
                name.push(c);
                name.push_str(rest);
            }
            Ok(Step::Name(name))
        })
        .collect()
}

/// Masks what `steps` lead to in `value`, and returns how many places that are.
fn mask_at(value: &mut Value, steps: &[Step]) -> u32 {
    let Some((step, rest)) = steps.split_first() else {
        *value = MASK.into();
        return 1;
    };
    match (value, step) {
        (Value::Object(map), Step::Every) => map.values_mut().map(|v| mask_at(v, rest)).sum(),
        (Value::Array(items), Step::Every) => items.iter_mut().map(|v| mask_at(v, rest)).sum(),
        (Value::Object(map), Step::Name(name)) => map.get_mut(name).map_or(0, |v| mask_at(v, rest)),
        // `01` and `+1` are no indices.
        (Value::Array(items), Step::Name(name)) => name
            .parse::<usize>()
            .ok()
            .filter(|index| index.to_string() == *name)
            .and_then(|index| items.get_mut(index))
            .map_or(0, |v| mask_at(v, rest)),
        _ => 0,
    }
}

/// Like [`mask_at`], for a `value` that was at the keys of `place` in what `steps` start at. A path
/// that ends above `value` masks the whole of it.
fn mask_below(value: &mut Value, place: &[&str], steps: &[Step]) -> u32 {
    let leads_here = place.iter().zip(steps).all(|(key, step)| match step {
        Step::Every => true,
        Step::Name(name) => name == key,
    });
    if !leads_here {
        return 0;
    }
    mask_at(value, steps.get(place.len()..).unwrap_or_default())
}

/// [`MaskingRules`] ready to apply, with what each of them does.
struct OwnRules {
    patterns: Vec<Option<Regex>>,
    paths: Vec<Option<Vec<Step>>>,
    pattern_checks: Vec<RuleCheck>,
    path_checks: Vec<RuleCheck>,
    /// The sum of all hits.
    hits: u32,
}

/// Compiles the entries of a list of rules; an empty one is skipped.
fn compile<T>(
    entries: &[String],
    build: impl Fn(&str) -> Result<T, String>,
) -> (Vec<Option<T>>, Vec<RuleCheck>) {
    entries
        .iter()
        .map(|entry| {
            let built = (!entry.is_empty()).then(|| build(entry)).transpose();
            let check = RuleCheck {
                hits: 0,
                error: built.as_ref().err().cloned(),
            };
            (built.ok().flatten(), check)
        })
        .unzip()
}

impl OwnRules {
    fn new(rules: &MaskingRules) -> Self {
        let (patterns, pattern_checks) = compile(&rules.patterns, pattern_of);
        let (paths, path_checks) = compile(&rules.paths, steps_of);
        Self {
            patterns,
            paths,
            pattern_checks,
            path_checks,
            hits: 0,
        }
    }

    fn first_error(&self) -> Option<&str> {
        self.pattern_checks
            .iter()
            .chain(&self.path_checks)
            .find_map(|check| check.error.as_deref())
    }

    /// Masks the arguments of a request and the result of a response, also in a batch. Returns
    /// whether the message has either.
    fn message(&mut self, message: &mut Value) -> bool {
        if let Value::Array(batch) = message {
            return batch
                .iter_mut()
                .fold(false, |any, message| self.message(message) | any);
        }
        let request = message.get("method").is_some();
        let part = match message.get("result") {
            Some(_) => message.get_mut("result"),
            None if request => message.pointer_mut("/params/arguments"),
            None => None,
        };
        let Some(part) = part else {
            return false;
        };
        self.paths(part);
        self.patterns(part);
        true
    }

    /// Masks what the header of the file repeats from the messages: the patterns apply to all names
    /// and infos, the paths to the server info as part of the result it came with. That is
    /// `serverInfo`, and with `info_in_meta` its place in `_meta` too.
    fn header(&mut self, header: &mut Value, info_in_meta: bool) {
        if let Some(info) = header
            .pointer_mut("/server/info")
            .filter(|info| !info.is_null())
        {
            for (steps, check) in self.paths.iter().zip(&mut self.path_checks) {
                let Some(steps) = steps else { continue };
                let mut hits = mask_below(info, &["serverInfo"], steps);
                // `/*` leads to both places, but the header has the info only once.
                if hits == 0 && info_in_meta {
                    hits = mask_below(info, &["_meta", SERVER_INFO_META], steps);
                }
                check.hits += hits;
                self.hits += hits;
            }
        }
        for pointer in ["/server/name", "/server/info", "/clientInfo"] {
            if let Some(value) = header.pointer_mut(pointer) {
                self.patterns(value);
            }
        }
    }

    fn paths(&mut self, value: &mut Value) {
        for (steps, check) in self.paths.iter().zip(&mut self.path_checks) {
            if let Some(steps) = steps {
                let hits = mask_at(value, steps);
                check.hits += hits;
                self.hits += hits;
            }
        }
    }

    /// Masks the matches in text, numbers and keys at any depth.
    fn patterns(&mut self, value: &mut Value) {
        match value {
            Value::String(text) => {
                if let Some(masked) = self.matches(text) {
                    *text = masked;
                }
            }
            Value::Number(number) => {
                if self.matches(&number.to_string()).is_some() {
                    *value = MASK.into();
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|item| self.patterns(item)),
            Value::Object(map) => {
                for (mut key, mut value) in std::mem::take(map) {
                    self.patterns(&mut value);
                    if let Some(masked) = self.matches(&key) {
                        key = masked;
                    }
                    // Two keys can become the same one; neither value is dropped.
                    while map.contains_key(&key) {
                        key.push('_');
                    }
                    map.insert(key, value);
                }
            }
            Value::Null | Value::Bool(_) => {}
        }
    }

    /// `text` with the matches of all patterns masked, or `None` without any. All of them search the
    /// same text, so that one does not hide from another what it looks for.
    fn matches(&mut self, text: &str) -> Option<String> {
        let mut found = Vec::new();
        for (pattern, check) in self.patterns.iter().zip(&mut self.pattern_checks) {
            let Some(pattern) = pattern else { continue };
            for hit in pattern.find_iter(text).filter(|hit| !hit.is_empty()) {
                found.push((hit.start(), hit.end()));
                check.hits += 1;
                self.hits += 1;
            }
        }
        (!found.is_empty()).then(|| mask_ranges(text, found))
    }
}

/// Parses JSON in which secrets may have been masked as text: the recorder replaces a numeric secret
/// with a bare mask, which is not JSON until it is quoted.
fn parse_masked(text: &str) -> serde_json::Result<Value> {
    serde_json::from_str(text).or_else(|error| match quote_bare_masks(text) {
        Cow::Owned(repaired) => serde_json::from_str(&repaired),
        Cow::Borrowed(_) => Err(error),
    })
}

/// Quotes every number that is masked in part or as a whole. Only looks between brackets, so that
/// a quotation mark in the prose around a document does not count.
fn quote_bare_masks(text: &str) -> Cow<'_, str> {
    if !text.contains(MASK) {
        return Cow::Borrowed(text);
    }
    let delimiter = |c: char| c.is_whitespace() || "{}[]:,\"".contains(c);
    let mut out = String::with_capacity(text.len());
    let (mut copied, mut end, mut depth) = (0, 0, 0_usize);
    let (mut in_string, mut escaped) = (false, false);
    for (at, c) in text.char_indices() {
        if in_string {
            // A string of JSON ends on its line.
            in_string = c != '\n' && (escaped || c != '"');
            escaped = !escaped && c == '\\';
            continue;
        }
        match c {
            '{' | '[' => depth += 1,
            '}' | ']' => depth = depth.saturating_sub(1),
            '"' => in_string = depth > 0,
            c if depth > 0 && at >= end && !delimiter(c) => {
                end = text[at..].find(delimiter).map_or(text.len(), |n| at + n);
                if text[at..end].contains(MASK) {
                    out.push_str(&text[copied..at]);
                    out.push('"');
                    out.push_str(MASK);
                    out.push('"');
                    copied = end;
                }
            }
            _ => {}
        }
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[copied..]);
    Cow::Owned(out)
}

/// What the messages of a session say about its two ends. A proxy recording does not store all of
/// it with the session.
#[derive(Default)]
struct Said {
    client_info: Option<Value>,
    server_info: Option<Value>,
    /// Whether a result carried the server info in its `_meta`.
    server_info_in_meta: bool,
    protocol_version: Option<String>,
}

impl Said {
    fn read(&mut self, message: &Value) {
        let params = &message["params"];
        let result = &message["result"];
        let object = |value: &Value| value.is_object().then(|| value.clone());
        if self.client_info.is_none() {
            let sent = (message["method"] == "initialize").then(|| &params["clientInfo"]);
            self.client_info = sent
                .and_then(object)
                .or_else(|| object(&params["_meta"][CLIENT_INFO_META]));
        }
        let in_meta = object(&result["_meta"][SERVER_INFO_META]);
        self.server_info_in_meta |= in_meta.is_some();
        if self.server_info.is_none() {
            self.server_info = object(&result["serverInfo"]).or(in_meta);
        }
        // The answer to `initialize` names the agreed version; without one, each request does.
        if let Some(version) = result["protocolVersion"]
            .as_str()
            .or_else(|| params["_meta"][PROTOCOL_VERSION_META].as_str())
        {
            self.protocol_version = Some(version.to_owned());
        }
    }
}

/// Masks `values` as an exported session is masked. `known` are the values of secrets that are
/// masked wherever they stand, see [`known_secrets`].
pub(crate) fn mask_values(known: Vec<String>, values: &mut [Value]) {
    let mut masker = Masker::new(known);
    values.iter_mut().for_each(|value| masker.mask(value));
}

/// The values of all secrets the server uses now. Fails when one cannot be read, because the file
/// could then hold it.
pub(crate) async fn known_secrets(
    db: &Db,
    store: &dyn SecretStore,
    server: &ServerDefinition,
) -> DbResult<Vec<String>> {
    let input = &server.input;
    let read = |name: &str| {
        store.get(name).map_err(|e| {
            DbError::Invalid(format!(
                "could not read the secret \"{name}\", nothing exported: {e}"
            ))
        })
    };
    let missing = |secret: &str| {
        DbError::NotFound(match store.missing_hint(secret) {
            Some(hint) => format!("secret \"{secret}\" is not set, nothing exported: {hint}"),
            None => format!("secret \"{secret}\" is missing from the keyring, nothing exported"),
        })
    };
    let mut values = Vec::new();
    // A value written into a definition under a name like a secret is one too.
    let literal = |name: &str, value: &str, values: &mut Vec<String>| {
        if (is_header(name) || named_like_secret(name)) && value.len() >= 4 {
            values.push(value.to_owned());
        }
    };

    // Which environment a session was opened with is not recorded, so all of them count. A secret
    // that is not set in one of them has no value to mask.
    let mut environments = Vec::new();
    for environment in Environments::new(db.clone()).list().await? {
        let mut variables = BTreeMap::new();
        for (name, value) in environment.input.variables {
            match reference_name(&value) {
                Some(secret) => {
                    if let Some(secret) = read(secret)? {
                        values.push(secret.clone());
                        variables.insert(name, secret);
                    }
                }
                None => {
                    literal(&name, &value, &mut values);
                    variables.insert(name, value);
                }
            }
        }
        environments.push(variables);
    }
    for (name, value) in input.env.iter().chain(&input.headers) {
        if placeholders_in(value).is_empty() {
            match reference_name(value) {
                Some(secret) => values.push(read(secret)?.ok_or_else(|| missing(secret))?),
                None => literal(name, value, &mut values),
            }
            continue;
        }
        // As when connecting: the variables first, then the reference they make up.
        let (mut found, mut unset) = (false, None);
        for variables in &environments {
            let Ok(resolved) = resolve_str(value, variables) else {
                continue;
            };
            match reference_name(&resolved) {
                Some(secret) => match read(secret)? {
                    Some(secret) => {
                        values.push(secret);
                        found = true;
                    }
                    None => unset = Some(secret.to_owned()),
                },
                None => literal(name, &resolved, &mut values),
            }
        }
        if let Some(secret) = reference_name(value).filter(|_| !found) {
            return Err(missing(unset.as_deref().unwrap_or(secret)));
        }
    }
    if input.oauth {
        if let Some(stored) = read(&credential_key(&server.id))? {
            let stored: Value = serde_json::from_str(&stored).map_err(|_| {
                DbError::Invalid(
                    "the stored sign-in of the server cannot be read, nothing exported".into(),
                )
            })?;
            named_strings(&stored, &mut values);
        }
    }
    // `Bearer abc` also shows up as `abc` alone.
    let bare: Vec<String> = values
        .iter()
        .filter_map(|v| v.split_once(' '))
        .filter(|(scheme, _)| {
            ["bearer", "basic", "token"].contains(&scheme.to_ascii_lowercase().as_str())
        })
        .map(|(_, rest)| rest.trim().to_owned())
        .collect();
    values.extend(bare);
    Ok(values)
}

/// The strings under keys named like a secret, at any depth.
fn named_strings(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                match value {
                    Value::String(text) if named_like_secret(key) => found.push(text.clone()),
                    _ => named_strings(value, found),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| named_strings(item, found)),
        _ => {}
    }
}

/// Lower case without separators: `X-API-Key`, `x_api_key` and `xApiKey` are one name.
fn normalized(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn is_header(name: &str) -> bool {
    /// How the headers for API keys end, such as `X-Goog-Api-Key`, `Ocp-Apim-Subscription-Key`,
    /// `X-Functions-Key` and `X-Auth-Token`. Without a hyphen, such a name is mostly a field.
    const KEYS: [&str; 6] = [
        "apikey",
        "authkey",
        "accesskey",
        "functionskey",
        "subscriptionkey",
        "token",
    ];
    let plain = normalized(name);
    matches!(
        plain.as_str(),
        "authorization" | "proxyauthorization" | "cookie" | "cookies" | "setcookie" | "xapikey"
    ) || name.eq_ignore_ascii_case("apikey")
        || (name.contains('-')
            && plain != "progresstoken"
            && KEYS.iter().any(|end| plain.ends_with(end)))
}

/// Whether the key of an object names a header. `apiKey` is a header in a list or a line of
/// headers, but as a key it is the usual spelling of a field.
fn is_header_key(name: &str) -> bool {
    is_header(name) && name != "apiKey"
}

fn named_like_secret(name: &str) -> bool {
    let name = normalized(name);
    // The progress token only links notifications to their request.
    if name == "progresstoken" {
        return false;
    }
    [
        "password",
        "passwords",
        "passwd",
        "passphrase",
        "secret",
        "secrets",
        "secretkey",
        "accesskey",
        "privatekey",
        "apikey",
        "apikeys",
        "token",
    ]
    .iter()
    .any(|end| name.ends_with(end))
}

/// `…Tokens` is mostly a count (`maxTokens`), so only text under such a name is a secret.
fn named_like_token_list(name: &str) -> bool {
    normalized(name).ends_with("tokens")
}

struct Masker {
    known: Redactor,
    counts: MaskedCounts,
}

#[derive(Clone, Copy)]
enum Kind {
    Header,
    Named,
}

/// The fields of a schema that hold values of the parameter it describes (`example` in OpenAPI).
const SCHEMA_VALUES: [&str; 5] = ["default", "const", "example", "examples", "enum"];

/// What a value is, as far as JSON schemas matter. `Some`: it belongs to the schema of a parameter
/// named like a header or a secret, at any depth.
#[derive(Clone, Copy)]
enum Place {
    /// Not a schema: what stands under a name is its value.
    Data,
    /// A schema or a list of schemas: the keys are keywords.
    Schema(Option<Kind>),
    /// The keys name parameters, and what stands under them describes them.
    Parameters(Option<Kind>),
}

impl Place {
    /// The place of what stands under `key`. Under a keyword that holds no schemas, such as
    /// `default`, and under an unknown one stands data.
    fn under(self, key: &str) -> Self {
        match self {
            Self::Parameters(kind) => Self::Schema(kind),
            Self::Schema(kind) if is_schema(key) || holds_schemas(key) => Self::Schema(kind),
            Self::Schema(kind) if holds_parameters(key) => Self::Parameters(kind),
            Self::Data if is_schema(key) => Self::Schema(None),
            Self::Data | Self::Schema(_) => Self::Data,
        }
    }

    /// Whether `key` holds a list in which a value does not belong to the name before it.
    fn lists_names(self, key: &str) -> bool {
        matches!(self, Self::Schema(_)) && matches!(key, "required" | "enum")
    }
}

impl Masker {
    fn new(known: Vec<String>) -> Self {
        Self {
            known: Redactor::new(known),
            counts: MaskedCounts::default(),
        }
    }

    fn mask(&mut self, value: &mut Value) {
        self.walk(value, Place::Data);
    }

    fn walk(&mut self, value: &mut Value, place: Place) {
        match value {
            // Text or a number where the schema of a secret belongs does not describe it.
            Value::String(_) | Value::Number(_)
                if holds_something(value)
                    && let Place::Schema(Some(kind)) | Place::Parameters(Some(kind)) = place =>
            {
                self.count(kind);
                *value = MASK.into();
            }
            Value::String(text) => self.text(text, place),
            Value::Number(number) => {
                let number = number.to_string();
                if self.known.secrets().contains(&number) {
                    self.counts.secrets += 1;
                    *value = MASK.into();
                }
            }
            // Headers as `[name, value, …]`, also as one such pair per header.
            Value::Array(items) => {
                let mut after_header = false;
                for item in items {
                    let header = item.as_str().is_some_and(is_header);
                    if after_header && holds_something(item) {
                        self.counts.headers += 1;
                        *item = MASK.into();
                    } else {
                        self.walk(item, place);
                    }
                    // Judged before masking: in a list of names, the next item is still a value.
                    after_header = header;
                }
            }
            Value::Object(map) => self.object(map, place),
            Value::Null | Value::Bool(_) => {}
        }
    }

    fn object(&mut self, map: &mut Map<String, Value>, place: Place) {
        let names = header_names(map);
        let entries = std::mem::take(map);
        for (mut key, mut value) in entries {
            let own = kind_of(&key, &value).or_else(|| kind_of_pair(&names, &key, &value));
            let kind = match place {
                Place::Schema(of_schema) if SCHEMA_VALUES.contains(&key.as_str()) => {
                    of_schema.filter(|_| holds_something(&value))
                }
                Place::Parameters(outer) => own.or(outer.filter(|_| holds_something(&value))),
                Place::Data | Place::Schema(_) => own,
            };
            match (kind, &mut value) {
                (Some(kind), Value::Object(schema)) if matches!(place, Place::Parameters(_)) => {
                    self.object(schema, Place::Schema(Some(kind)));
                }
                (Some(kind), value) => {
                    self.count(kind);
                    *value = MASK.into();
                }
                (None, Value::Array(items)) if place.lists_names(&key) => {
                    for item in items {
                        self.walk(item, Place::Data);
                    }
                }
                (None, value) => self.walk(value, place.under(&key)),
            }
            // A secret can be a key too.
            key = redact(&key, self.known.secrets());
            self.counts.secrets += key.matches(MASK).count() as u32;
            // Two keys can become the same one; neither value is dropped.
            while map.contains_key(&key) {
                key.push('_');
            }
            map.insert(key, value);
        }
    }

    fn text(&mut self, text: &mut String, place: Place) {
        // Known secrets first: one may itself be a JSON document.
        let redacted = redact(text, self.known.secrets());
        // JSON inside a string, such as the text of a tool result.
        if redacted.trim_start().starts_with(['{', '[']) {
            if let Ok(mut inner) = parse_masked(&redacted) {
                let before = inner.clone();
                self.walk(&mut inner, place);
                *text = if inner == before {
                    redacted
                } else {
                    inner.to_string()
                };
                return;
            }
        }
        let shaped = self.embedded(&redacted, place).unwrap_or(redacted);
        let (redacted, headers) = mask_header_lines(&shaped);
        let (redacted, named) = mask_named_values(&redacted);
        let (redacted, bearer) = mask_bearer_tokens(&redacted);
        // Every other mask in the text stands for a known secret, masked now or when recorded.
        let all = redacted.matches(MASK).count() as u32;
        self.counts.headers += headers;
        self.counts.named_values += named;
        self.counts.bearer_tokens += bearer;
        self.counts.secrets += all.saturating_sub(headers + named + bearer);
        *text = redacted.replace(MASKED, MASK);
    }

    /// Masks what the passes over the text do not see in the JSON documents that stand in it: lists
    /// of headers, `name` and `value` pairs, header values that are not text, and secrets that are
    /// numbers. What is counted here is left as [`MASKED`], a secret as [`MASK`], which
    /// [`Self::text`] counts. `None` when there is nothing of this kind.
    fn embedded(&mut self, text: &str, place: Place) -> Option<String> {
        let source = quote_bare_masks(text);
        let mut out = String::new();
        let (mut copied, mut end) = (0, 0);
        for (at, _) in source.match_indices(['{', '[']) {
            if at < end {
                continue;
            }
            let mut documents = serde_json::Deserializer::from_str(&source[at..]).into_iter();
            let Some(Ok(mut document)) = documents.next() else {
                continue;
            };
            end = at + documents.byte_offset();
            if self.shapes(&mut document, place) {
                out.push_str(&source[copied..at]);
                out.push_str(&document.to_string());
                copied = end;
            }
        }
        (copied > 0).then(|| out + &source[copied..])
    }

    /// The part of [`Self::walk`] that needs the structure of a document. Returns whether anything
    /// was masked. The passes over the text mask an object under a secret or header name as a whole,
    /// also in a schema, so whose schema it is does not matter here.
    fn shapes(&mut self, value: &mut Value, place: Place) -> bool {
        let mut changed = false;
        match value {
            Value::String(text) => {
                if let Some(masked) = self.embedded(text, place) {
                    *text = masked;
                    changed = true;
                }
            }
            Value::Array(items) => {
                let mut after_header = false;
                for item in items {
                    let header = item.as_str().is_some_and(is_header);
                    if after_header && holds_something(item) {
                        self.counts.headers += 1;
                        *item = MASKED.into();
                        changed = true;
                    } else {
                        changed |= self.shapes(item, place);
                    }
                    after_header = header;
                }
            }
            Value::Object(map) => {
                let names = header_names(map);
                for (key, value) in map {
                    let paired = kind_of_pair(&names, key, value);
                    // A header in a text value is left to the passes over the text.
                    let describes = matches!(place, Place::Parameters(_));
                    let listed = (value.is_array() || value.is_object() && !describes)
                        && is_header_key(key)
                        && holds_something(value);
                    let kind = paired.or(listed.then_some(Kind::Header));
                    match kind {
                        Some(kind) => {
                            self.count(kind);
                            *value = MASKED.into();
                            changed = true;
                        }
                        None => match value {
                            Value::Array(items) if place.lists_names(key) => {
                                for item in items {
                                    changed |= self.shapes(item, Place::Data);
                                }
                            }
                            value => changed |= self.shapes(value, place.under(key)),
                        },
                    }
                }
            }
            // Written in another way than the secret, such as `1.50` for `1.5`.
            Value::Number(number) => {
                if self.known.secrets().contains(&number.to_string()) {
                    *value = MASK.into();
                    changed = true;
                }
            }
            Value::Null | Value::Bool(_) => {}
        }
        changed
    }

    fn count(&mut self, kind: Kind) {
        match kind {
            Kind::Header => self.counts.headers += 1,
            Kind::Named => self.counts.named_values += 1,
        }
    }
}

/// The names of `{"name": "Authorization", "value": "..."}`, or `values` with a list of them. .NET
/// and AWS write the fields as `Name` and `Value`.
fn header_names(map: &Map<String, Value>) -> Vec<String> {
    map.iter()
        .filter(|(field, _)| is_one_of(field, &["name", "key", "header"]))
        .filter_map(|(_, name)| Some(name.as_str()?.to_owned()))
        .collect()
}

/// What `value` is when `field` holds the value for one of the `names` next to it.
fn kind_of_pair(names: &[String], field: &str, value: &Value) -> Option<Kind> {
    is_one_of(field, &["value", "values"])
        .then(|| names.iter().find_map(|name| kind_of(name, value)))
        .flatten()
}

fn is_one_of(field: &str, names: &[&str]) -> bool {
    names.iter().any(|name| field.eq_ignore_ascii_case(name))
}

fn is_schema(key: &str) -> bool {
    matches!(key, "inputSchema" | "outputSchema" | "requestedSchema")
}

/// The keywords of a schema with one or more schemas for the same value or for parts of it.
fn holds_schemas(key: &str) -> bool {
    matches!(
        key,
        "anyOf"
            | "oneOf"
            | "allOf"
            | "not"
            | "if"
            | "then"
            | "else"
            | "items"
            | "prefixItems"
            | "additionalItems"
            | "unevaluatedItems"
            | "contains"
            | "additionalProperties"
            | "unevaluatedProperties"
            | "propertyNames"
            | "contentSchema"
    )
}

/// The keywords of a schema with a schema for each name.
fn holds_parameters(key: &str) -> bool {
    matches!(
        key,
        "properties"
            | "patternProperties"
            | "dependentSchemas"
            | "dependencies"
            | "$defs"
            | "definitions"
    )
}

fn holds_something(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(_) => false,
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
        Value::Number(_) => true,
    }
}

/// Whether the value under `name` is to be masked as a whole.
fn kind_of(name: &str, value: &Value) -> Option<Kind> {
    if !holds_something(value) {
        None
    } else if is_header_key(name) {
        Some(Kind::Header)
    } else if named_like_secret(name)
        || (named_like_token_list(name)
            && (value.is_string()
                || value
                    .as_array()
                    .is_some_and(|items| items.iter().any(Value::is_string))))
    {
        Some(Kind::Named)
    } else {
        None
    }
}

/// A character of a text and the bytes it is written with there.
struct Written {
    c: char,
    start: usize,
    end: usize,
}

/// Masks every one of `secrets` in `text`, as it is and escaped as in JSON, once or more. Does not
/// need the JSON around it to be complete.
fn redact(text: &str, secrets: &[String]) -> String {
    /// A text can be made to need one more round for every few of its characters.
    const ROUNDS: usize = 16;

    let mut found: Vec<(usize, usize)> = Vec::new();
    for secret in secrets {
        found.extend(
            text.match_indices(secret)
                .map(|(at, _)| (at, at + secret.len())),
        );
    }
    if text.contains('\\') && !secrets.is_empty() {
        let mut written: Vec<Written> = text
            .char_indices()
            .map(|(start, c)| Written {
                c,
                start,
                end: start + c.len_utf8(),
            })
            .collect();
        for _ in 0..ROUNDS {
            let Some(next) = unescaped(&written) else {
                break;
            };
            written = next;
            let plain: String = written.iter().map(|w| w.c).collect();
            // Where each character starts in `plain`.
            let starts: Vec<usize> = plain.char_indices().map(|(at, _)| at).collect();
            for secret in secrets {
                for (at, _) in plain.match_indices(secret) {
                    let first = starts.partition_point(|start| *start < at);
                    let after = starts.partition_point(|start| *start < at + secret.len());
                    found.push((written[first].start, written[after - 1].end));
                }
            }
        }
    }
    mask_ranges(text, found)
}

/// `text` with every one of the byte ranges masked; ranges that overlap become one mask.
fn mask_ranges(text: &str, mut found: Vec<(usize, usize)>) -> String {
    found.sort_unstable();

    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (start, end) in found {
        // One secret can hold another one, and is found again in each round.
        if start >= copied {
            out.push_str(&text[copied..start]);
            out.push_str(MASK);
        }
        copied = copied.max(end);
    }
    out.push_str(&text[copied..]);
    out
}

/// Resolves the escapes of a JSON string once; what is not an escape stays. `None` without any.
fn unescaped(text: &[Written]) -> Option<Vec<Written>> {
    let unit = |at: usize| -> Option<u32> {
        let escape = text.get(at..at + 6)?;
        if escape[0].c != '\\' || escape[1].c != 'u' {
            return None;
        }
        escape[2..]
            .iter()
            .try_fold(0, |unit, w| Some(unit * 16 + w.c.to_digit(16)?))
    };
    let escape = |at: usize| -> Option<(char, usize)> {
        if text[at].c != '\\' {
            return None;
        }
        let c = match text.get(at + 1)?.c {
            c @ ('"' | '\'' | '\\' | '/') => c,
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'b' => '\u{8}',
            'f' => '\u{c}',
            'u' => {
                let first = unit(at)?;
                if let Some(c) = char::from_u32(first) {
                    return Some((c, 6));
                }
                // Two halves make up a character beyond U+FFFF.
                let second = unit(at + 6)?;
                let both = char::decode_utf16([first as u16, second as u16]).next()?;
                return both.ok().map(|c| (c, 12));
            }
            _ => return None,
        };
        Some((c, 2))
    };
    let mut out = Vec::with_capacity(text.len());
    let (mut at, mut changed) = (0, false);
    while at < text.len() {
        let (c, length) = escape(at).unwrap_or((text[at].c, 1));
        changed |= length > 1;
        out.push(Written {
            c,
            start: text[at].start,
            end: text[at + length - 1].end,
        });
        at += length;
    }
    changed.then_some(out)
}

/// The quote `text` starts with, and the number of backslashes that escape it: text such as a log
/// line holds JSON that is escaped once or more.
fn opening_quote(text: &str) -> Option<(usize, char)> {
    let rest = text.trim_start_matches('\\');
    let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    Some((text.len() - rest.len(), quote))
}

/// Where the string that starts at `from` and was opened by `opening` ends on its line: the length
/// of its content. A quote escaped more deeply than the opening one belongs to the content.
/// `closes` judges what follows the quote.
fn quoted_length(
    text: &str,
    from: usize,
    (depth, quote): (usize, char),
    closes: impl Fn(Option<char>) -> bool,
) -> Option<usize> {
    let mut backslashes = 0;
    for (at, c) in text[from..].char_indices() {
        if c == '\r' || c == '\n' {
            break;
        }
        if c == quote
            && backslashes % (2 * depth + 2) == depth
            && closes(text[from + at + 1..].chars().next())
        {
            return Some(at - depth);
        }
        backslashes = if c == '\\' { backslashes + 1 } else { 0 };
    }
    None
}

/// Whether a quote that `next` follows ends the text around a header.
fn ends_quoted(next: Option<char>) -> bool {
    next.is_none_or(|c| c.is_whitespace() || "}],)\\".contains(c))
}

/// The list or object `text` starts with, and its length. `None` when it is cut off or escaped, so
/// that its end is not known.
fn nested_value(text: &str) -> Option<(Value, usize)> {
    let mut values = serde_json::Deserializer::from_str(text).into_iter();
    let value = values.next()?.ok()?;
    Some((value, values.byte_offset()))
}

fn line_length(text: &str) -> usize {
    text.find(['\r', '\n']).unwrap_or(text.len())
}

/// How many characters after a backslash belong to its escape when they are letters or digits, so
/// that they are not taken for the start of a word: `n` in `\nCookie`, `u000a` in `\u000aCookie`.
fn escape_length(after: &str) -> usize {
    match after.as_bytes() {
        [b'n' | b'r' | b't' | b'b' | b'f', ..] => 1,
        [b'u', hex @ ..] if hex.len() >= 4 && hex[..4].iter().all(u8::is_ascii_hexdigit) => 5,
        _ => 0,
    }
}

/// Whether a word can start at the end of `head`: after a letter or a digit only when that belongs
/// to an escape.
fn at_word_start(head: &str) -> bool {
    let before = head.trim_end_matches(|c: char| c.is_ascii_alphanumeric());
    let word = &head[before.len()..];
    word.is_empty() || before.ends_with('\\') && escape_length(word) == word.len()
}

/// Whether the last quote in `text[from..]` that is escaped with `depth` backslashes opens a string
/// which goes on to the end of `text`. `None` when there is no quote that tells.
fn string_is_open(text: &str, from: usize, depth: usize) -> Option<bool> {
    for (at, c) in text[from..].char_indices().rev() {
        if c == '\r' || c == '\n' {
            return Some(false);
        }
        if c != '"' {
            continue;
        }
        let head = &text[..from + at];
        let before = head.trim_end_matches('\\');
        let backslashes = head.len() - before.len();
        if backslashes < depth {
            return Some(false);
        }
        if backslashes % (2 * depth + 2) == depth {
            return Some(
                before
                    .chars()
                    .next_back()
                    .is_none_or(|c| c.is_whitespace() || ":,[{(=\"".contains(c)),
            );
        }
    }
    None
}

/// Where the first line break that is escaped with `depth` backslashes stands after `from`, on the
/// same line of the text itself.
fn escaped_line_length(text: &str, from: usize, depth: usize) -> Option<usize> {
    let mut backslashes = 0;
    for (at, c) in text[from..].char_indices() {
        if c == '\r' || c == '\n' {
            break;
        }
        if backslashes % (2 * depth) == depth {
            let rest = &text.as_bytes()[from + at..];
            let unit = rest.get(..5).unwrap_or_default();
            if matches!(c, 'n' | 'r')
                || unit.eq_ignore_ascii_case(b"u000a")
                || unit.eq_ignore_ascii_case(b"u000d")
            {
                return Some(at - depth);
            }
        }
        backslashes = if c == '\\' { backslashes + 1 } else { 0 };
    }
    None
}

/// Masks what follows `Authorization:`, `Cookie:` or an API key header in running text. Where it
/// is not clear that the value ends earlier, the rest of the line is masked, and the rest of the text
/// for a list or an object.
fn mask_header_lines(text: &str) -> (String, u32) {
    // Markdown around a name, as in `**Cookie**: …`.
    const MARKS: [char; 3] = ['*', '_', '`'];
    let mut out = String::with_capacity(text.len());
    let (mut copied, mut count) = (0, 0);
    // Up to where the text was searched for the string around a header, and the depth of the one
    // that is open there.
    let (mut searched, mut open) = (0, None);
    for (colon, _) in text.match_indices(':') {
        if colon < copied {
            continue;
        }
        let head = text[..colon].trim_end_matches([' ', '\t']);
        let before =
            head.trim_end_matches(|c| matches!(c, '"' | '\'' | '\\') || MARKS.contains(&c));
        let start = before
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .map_or(0, |at| {
                at + before[at..].chars().next().map_or(1, char::len_utf8)
            });
        // What stands before the header and the Markdown that opens in front of its name.
        let lead = before[..start].trim_end_matches(MARKS);
        // In JSON that is escaped here, the header can follow an escaped line break or tab.
        let word = if lead.len() < start {
            lead.trim_end_matches(|c: char| c.is_ascii_alphanumeric())
                .len()
        } else {
            start
        };
        let backslashes = word - before[..word].trim_end_matches('\\').len();
        let escape = if backslashes > 0 {
            escape_length(&before[word..])
        } else {
            0
        };
        let (lead, start) = if lead.len() < start {
            (lead, start)
        } else {
            (&before[..start + escape], start + escape)
        };
        // `"Authorization": "…"` is a field of a document; its value ends with its own quote.
        let field = head[before.len()..].contains(['"', '\'']);
        let name = &before[start..];
        let name = if field {
            name
        } else {
            name.trim_start_matches('_')
        };
        if !is_header(name) || field && !is_header_key(name) {
            continue;
        }
        let rest = &text[colon + 1..];
        let rest = if field {
            rest.trim_start()
        } else {
            rest.trim_start_matches([' ', '\t'])
        };
        let mut from = text.len() - rest.len();
        if field && rest.starts_with(['{', '[']) {
            let length = match nested_value(rest) {
                Some((value, _)) if !holds_something(&value) => continue,
                Some((_, length)) => length,
                None => rest.len(),
            };
            out.push_str(&text[copied..from]);
            out.push_str(&format!("\"{MASK}\""));
            copied = from + length;
            count += 1;
            continue;
        }
        let own = opening_quote(rest).filter(|_| field);
        let length = if let Some(own) = own {
            from += own.0 + 1;
            quoted_length(text, from, own, |_| true)
        } else if escape > 0 && !field {
            // The string around the header is escaped once less than what stands in it.
            let depth = backslashes - 1;
            let inside =
                string_is_open(lead, searched, depth).unwrap_or_else(|| open == Some(depth));
            (searched, open) = (lead.len(), inside.then_some(depth));
            inside
                .then(|| {
                    let string = quoted_length(text, from, (depth, '"'), ends_quoted);
                    let line = escaped_line_length(text, from, backslashes);
                    string.into_iter().chain(line).min()
                })
                .flatten()
        } else {
            // A quote around the whole header, as in `-H "Cookie: …"`, ends the value.
            let outer = lead.chars().next_back();
            outer
                .filter(|c| !field && matches!(c, '"' | '\''))
                .and_then(|quote| {
                    let escapes = &lead[..lead.len() - 1];
                    let depth = escapes.len() - escapes.trim_end_matches('\\').len();
                    quoted_length(text, from, (depth, quote), ends_quoted)
                })
        }
        .unwrap_or_else(|| line_length(&text[from..]));
        if length == 0 || &text[from..from + length] == MASKED {
            continue;
        }
        out.push_str(&text[copied..from]);
        out.push_str(MASK);
        copied = from + length;
        count += 1;
    }
    out.push_str(&text[copied..]);
    (out, count)
}

/// Masks the value of every `"<name like a secret>": <value>` in running text, such as JSON after
/// a few words, in a fenced block or one document per line.
fn mask_named_values(text: &str) -> (String, u32) {
    let mut out = String::with_capacity(text.len());
    let (mut copied, mut count) = (0, 0);
    for (colon, _) in text.match_indices(':') {
        if colon < copied {
            continue;
        }
        let head = text[..colon].trim_end();
        let Some(quote) = head.chars().next_back().filter(|c| matches!(c, '"' | '\'')) else {
            continue;
        };
        let head = head[..head.len() - 1].trim_end_matches('\\');
        let before =
            head.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || "-_.".contains(c));
        let name = &head[before.len()..];
        // Header names are masked by `mask_header_lines`.
        if !before.ends_with(quote)
            || is_header_key(name)
            || !(named_like_secret(name) || named_like_token_list(name))
        {
            continue;
        }
        let mut from = text.len() - text[colon + 1..].trim_start().len();
        let rest = &text[from..];
        let (length, replacement) = if let Some(own) = opening_quote(rest) {
            from += own.0 + 1;
            let length = quoted_length(text, from, own, |_| true)
                .unwrap_or_else(|| line_length(&text[from..]));
            (length, MASK.to_owned())
        } else if rest.starts_with(['{', '[']) {
            let length = match nested_value(rest) {
                Some((value, _)) if kind_of(name, &value).is_none() => continue,
                Some((_, length)) => length,
                // An object under `…Tokens` is not masked as a whole; its keys are looked at.
                None if rest.starts_with('{') && !named_like_secret(name) => continue,
                None => rest.len(),
            };
            (length, format!("\"{MASK}\""))
        } else {
            let end = |c: char| c.is_whitespace() || ",}]".contains(c);
            let length = if rest.starts_with(MASK) {
                MASK.len()
            } else {
                rest.find(end).unwrap_or(rest.len())
            };
            // A number under `…Tokens` is a count.
            if matches!(&rest[..length], "null" | "true" | "false") || !named_like_secret(name) {
                continue;
            }
            (length, MASK.to_owned())
        };
        if length == 0 || [MASK, MASKED].contains(&&text[from..from + length]) {
            continue;
        }
        out.push_str(&text[copied..from]);
        out.push_str(&replacement);
        copied = from + length;
        count += 1;
    }
    out.push_str(&text[copied..]);
    (out, count)
}

/// Masks the token of every `Bearer <token>`.
fn mask_bearer_tokens(text: &str) -> (String, u32) {
    const SCHEME: &str = "bearer ";
    // Words that follow "bearer" in descriptions.
    const PROSE: [&str; 6] = [
        "token",
        "tokens",
        "auth",
        "authentication",
        "authorization",
        "scheme",
    ];
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let (mut copied, mut count) = (0, 0);
    for (at, _) in lower.match_indices(SCHEME) {
        if at < copied || !at_word_start(&lower[..at]) {
            continue;
        }
        let rest = &text[at + SCHEME.len()..];
        let from = text.len() - rest.trim_start_matches(' ').len();
        let value = &text[from..];
        let length = if value.starts_with(MASK) {
            MASK.len()
        } else {
            value
                .find(|c: char| !(c.is_ascii_alphanumeric() || "._~+/=-|:%".contains(c)))
                .unwrap_or(value.len())
        };
        let token = value[..length].trim_end_matches(['.', ':']);
        let word = token.to_ascii_lowercase();
        if token.is_empty()
            || PROSE.contains(&word.as_str())
            // The parameters of a `WWW-Authenticate` challenge.
            || word.starts_with("realm=")
            || word.starts_with("error=")
        {
            continue;
        }
        out.push_str(&text[copied..from]);
        out.push_str(MASK);
        copied = from + token.len();
        count += 1;
    }
    out.push_str(&text[copied..]);
    (out, count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        environments::EnvironmentInput,
        events::NullSink,
        message_store::{
            cleanup, query_messages, MessageFilter, MessageWriter, RetentionPolicy, SessionOwner,
        },
        recording::RecordedMessage,
        registry::{ServerInput, TransportKind},
        secrets::MemoryStore,
    };
    use std::sync::Arc;

    struct Fixture {
        db: Db,
        store: MemoryStore,
        server_id: String,
        directory: tempfile::TempDir,
    }

    fn input() -> ServerInput {
        ServerInput {
            name: "Weather".into(),
            transport: TransportKind::Stdio,
            command: Some("/home/someone/bin/weather".into()),
            args: vec!["--verbose".into()],
            env: BTreeMap::from([
                ("API_KEY".into(), "keyring:env-key".into()),
                ("REGION".into(), "region-of-the-user".into()),
            ]),
            cwd: Some("/home/someone/project".into()),
            url: None,
            headers: BTreeMap::new(),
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

    async fn fixture_with(input: ServerInput) -> Fixture {
        let db = Db::open_in_memory().await.unwrap();
        let store = MemoryStore::default();
        store.set("env-key", "s3cr3t-env-value").unwrap();
        let server = Registry::new(db.clone()).create(input).await.unwrap();
        sqlx::query(
            "INSERT INTO sessions (id, server_id, origin, started_at, ended_at) \
             VALUES ('sess', ?, 'studio', 1000, 2000)",
        )
        .bind(&server.id)
        .execute(db.pool())
        .await
        .unwrap();
        Fixture {
            db,
            store,
            server_id: server.id,
            directory: tempfile::tempdir().unwrap(),
        }
    }

    async fn fixture() -> Fixture {
        fixture_with(input()).await
    }

    impl Fixture {
        async fn record(&self, direction: &str, payload: &Value) -> i64 {
            sqlx::query_scalar(
                "INSERT INTO messages (session_id, direction, payload, bytes, tokens, token_source, ts) \
                 VALUES ('sess', ?, ?, 42, 7, 'estimate', 1500) RETURNING id",
            )
            .bind(direction)
            .bind(payload.to_string())
            .fetch_one(self.db.pool())
            .await
            .unwrap()
        }

        async fn export(&self) -> (String, MaskedCounts) {
            let path = self.directory.path().join("session.json");
            let masked = export(
                &self.db,
                &self.store,
                "sess",
                None,
                &path,
                &MaskingRules::default(),
            )
            .await
            .unwrap();
            (std::fs::read_to_string(path).unwrap(), masked)
        }

        /// The exported message of the only one recorded.
        async fn mask(&self, payload: Value) -> (Value, MaskedCounts) {
            self.record("out", &payload).await;
            let (text, masked) = self.export().await;
            let file: Value = serde_json::from_str(&text).unwrap();
            (file["messages"][0]["message"].clone(), masked)
        }
    }

    #[tokio::test]
    async fn the_file_has_a_fixed_structure() {
        let f = fixture().await;
        f.record(
            "out",
            &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "clientInfo": {"name": "studio", "version": "1"}}}),
        )
        .await;
        f.record(
            "in",
            &json!({"jsonrpc": "2.0", "id": 1, "result": {
                "protocolVersion": "2025-06-18", "serverInfo": {"name": "weather", "version": "2"}}}),
        )
        .await;

        let (text, masked) = f.export().await;

        let exported_at = serde_json::from_str::<Value>(&text).unwrap()["exportedAt"].clone();
        let expected = r#"{
  "format": "mcp-studio-session",
  "version": 1,
  "exportedAt": 0,
  "server": {
    "name": "Weather",
    "info": {
      "name": "weather",
      "version": "2"
    }
  },
  "protocolVersion": "2025-06-18",
  "clientInfo": {
    "name": "studio",
    "version": "1"
  },
  "origin": "studio",
  "startedAt": 1000,
  "endedAt": 2000,
  "open": false,
  "messages": [
    {
      "direction": "out",
      "ts": 1500,
      "bytes": 42,
      "tokens": 7,
      "tokenSource": "estimate",
      "message": {
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
          "clientInfo": {
            "name": "studio",
            "version": "1"
          }
        }
      }
    },
    {
      "direction": "in",
      "ts": 1500,
      "bytes": 42,
      "tokens": 7,
      "tokenSource": "estimate",
      "message": {
        "jsonrpc": "2.0",
        "id": 1,
        "result": {
          "protocolVersion": "2025-06-18",
          "serverInfo": {
            "name": "weather",
            "version": "2"
          }
        }
      }
    }
  ]
}"#;
        assert_eq!(
            text,
            expected.replace(
                "\"exportedAt\": 0",
                &format!("\"exportedAt\": {exported_at}")
            )
        );
        assert_eq!(masked, MaskedCounts::default());
    }

    #[tokio::test]
    async fn the_file_holds_nothing_of_the_server_definition() {
        let f = fixture().await;
        f.record("out", &json!({"method": "ping"})).await;

        let (text, _) = f.export().await;

        for hidden in [
            "/home/someone",
            "--verbose",
            "region-of-the-user",
            "s3cr3t-env-value",
            "env-key",
        ] {
            assert!(!text.contains(hidden), "{hidden}");
        }
    }

    #[tokio::test]
    async fn secrets_of_the_server_are_masked() {
        let mut input = input();
        input.transport = TransportKind::Http;
        input.url = Some("http://localhost/mcp".into());
        input.headers = BTreeMap::from([
            ("X-Custom".into(), "keyring:header".into()),
            ("X-Other".into(), "keyring:env-key".into()),
        ]);
        let f = fixture_with(input).await;
        // Escaped in the stored text, so a plain replacement would miss it.
        f.store.set("header", "Bearer quo\"ted\\value").unwrap();
        Environments::new(f.db.clone())
            .create(EnvironmentInput {
                name: "Staging".into(),
                variables: BTreeMap::from([
                    ("HOST".into(), "keyring:environment".into()),
                    ("UNSET".into(), "keyring:nowhere".into()),
                ]),
            })
            .await
            .unwrap();
        f.store.set("environment", "from-the-environment").unwrap();

        let (message, masked) = f
            .mask(json!({
                "text": "a s3cr3t-env-value b from-the-environment",
                "header": "quo\"ted\\value",
                "s3cr3t-env-value": 1,
                "recorded": MASK,
            }))
            .await;

        assert_eq!(
            message,
            json!({
                "text": format!("a {MASK} b {MASK}"),
                "header": MASK,
                MASK: 1,
                "recorded": MASK,
            })
        );
        assert_eq!(masked.secrets, 5);
    }

    #[tokio::test]
    async fn secrets_in_the_environment_of_a_server_are_masked() {
        let f = fixture().await;

        let (message, masked) = f.mask(json!({"text": "s3cr3t-env-value"})).await;

        assert_eq!(message["text"], MASK);
        assert_eq!(masked.secrets, 1);
    }

    #[tokio::test]
    async fn a_secret_is_found_whatever_its_shape() {
        let mut input = input();
        input.env = BTreeMap::from([
            ("KEY_FILE".into(), "keyring:document".into()),
            ("PIN".into(), "keyring:number".into()),
            ("DB_PASSWORD".into(), "written-in-the-definition".into()),
        ]);
        let f = fixture_with(input).await;
        f.store.set("document", r#"{"key":"k"}"#).unwrap();
        f.store.set("number", "90817263").unwrap();

        let (message, masked) = f
            .mask(json!({
                "file": r#"{"key":"k"}"#,
                "pin": 90817263,
                "literal": "written-in-the-definition",
            }))
            .await;

        assert_eq!(message, json!({"file": MASK, "pin": MASK, "literal": MASK}));
        assert_eq!(masked.secrets, 3);
    }

    #[tokio::test]
    async fn oauth_tokens_of_the_server_are_masked() {
        let mut input = input();
        input.transport = TransportKind::Http;
        input.url = Some("http://localhost/mcp".into());
        input.oauth = true;
        let f = fixture_with(input).await;
        f.store
            .set(
                &credential_key(&f.server_id),
                r#"{"client_id":"app","token_response":{"access_token":"the-access","refresh_token":"the-refresh"}}"#,
            )
            .unwrap();

        let (message, masked) = f.mask(json!({"text": "the-access the-refresh app"})).await;

        assert_eq!(message["text"], format!("{MASK} {MASK} app"));
        assert_eq!(masked.secrets, 2);
    }

    #[tokio::test]
    async fn authorization_headers_are_masked() {
        let f = fixture().await;
        let (message, masked) = f
            .mask(json!({
                "headers": {"Authorization": "Basic dXNlcg==", "proxy-authorization": "x"},
                "list": [{"name": "authorization", "value": "abc"}],
                "text": "curl -H \"Authorization: Basic dXNlcg==\" http://x\nAuthorization: Digest a=1, b=2\nnext",
            }))
            .await;

        assert_eq!(
            message,
            json!({
                "headers": {"Authorization": MASK, "proxy-authorization": MASK},
                "list": [{"name": "authorization", "value": MASK}],
                "text": format!("curl -H \"Authorization: {MASK}\" http://x\nAuthorization: {MASK}\nnext"),
            })
        );
        assert_eq!(masked.headers, 5);
        assert_eq!(masked.secrets, 0);
    }

    #[tokio::test]
    async fn cookie_headers_are_masked() {
        let f = fixture().await;
        let (message, masked) = f
            .mask(json!({
                "Cookie": "sid=1",
                "Set-Cookie": ["a=1", "b=2"],
                "text": "Cookie: sid=1; theme=dark\r\nAccept: */*",
            }))
            .await;

        assert_eq!(
            message,
            json!({
                "Cookie": MASK,
                "Set-Cookie": MASK,
                "text": format!("Cookie: {MASK}\r\nAccept: */*"),
            })
        );
        assert_eq!(masked.headers, 3);
    }

    #[tokio::test]
    async fn api_key_headers_are_masked() {
        let f = fixture().await;
        let (message, masked) = f
            .mask(json!({
                "X-API-Key": "k1",
                "api-key": "k2",
                "text": "{'x-goog-api-key': 'k3'} X-Api-Key: k4",
                "apikey": "k5",
                "line": "Accept: */*\napikey: k6\nApiKey: k7",
                "rawHeaders": ["apikey", "k8", "Accept", "*/*", "apiKey", "k9"],
                "headers": {"Ocp-Apim-Subscription-Key": "k10", "X-Functions-Key": "k11"},
                "azure": "Ocp-Apim-Subscription-Key: k12\nX-Auth-Token: k13",
                "json": r#"Result: {"apikey": "k14", "raw": ["apikey", "k15"]}"#,
            }))
            .await;

        assert_eq!(
            message,
            json!({
                "X-API-Key": MASK,
                "api-key": MASK,
                "text": format!("{{'x-goog-api-key': '{MASK}'}} X-Api-Key: {MASK}"),
                "apikey": MASK,
                "line": format!("Accept: */*\napikey: {MASK}\nApiKey: {MASK}"),
                "rawHeaders": ["apikey", MASK, "Accept", "*/*", "apiKey", MASK],
                "headers": {"Ocp-Apim-Subscription-Key": MASK, "X-Functions-Key": MASK},
                "azure": format!("Ocp-Apim-Subscription-Key: {MASK}\nX-Auth-Token: {MASK}"),
                "json": format!(r#"Result: {{"apikey":"{MASK}","raw":["apikey","{MASK}"]}}"#),
            })
        );
        assert_eq!(
            masked,
            MaskedCounts {
                headers: 15,
                ..MaskedCounts::default()
            }
        );
    }

    #[tokio::test]
    async fn lists_of_names_in_a_schema_are_kept() {
        let f = fixture().await;
        let schema = json!({"inputSchema": {
            "properties": {"auth": {"enum": ["apiKey", "oauth"]}},
            "required": ["apiKey", "city"],
        }});
        let payload = json!({"tool": schema, "text": format!("Tool: {schema}")});

        let (message, masked) = f.mask(payload.clone()).await;

        assert_eq!(message, payload);
        assert_eq!(masked, MaskedCounts::default());
    }

    #[tokio::test]
    async fn a_list_or_object_that_is_cut_off_is_masked_to_the_end_of_the_text() {
        for (text, expected, headers) in [
            (
                "Result: {\n  \"secrets\": {\n    \"db\": \"LEAK\",\n    \"mail\": \"LEAK2\"\n  … truncated",
                "Result: {\n  \"secrets\": \"[M]\"",
                0,
            ),
            (
                "{\n  \"secrets\": [\n    \"LEAK\",\n    \"LEAK2",
                "{\n  \"secrets\": \"[M]\"",
                0,
            ),
            (
                "{\n  \"Set-Cookie\": [\n    \"sid=LEAK\",\n    \"b=LEAK2\"\n … truncated",
                "{\n  \"Set-Cookie\": \"[M]\"",
                1,
            ),
            // Only the document around the list is cut off.
            (
                "{\n  \"Set-Cookie\": [\n    \"sid=LEAK\"\n  ],\n  \"Cookie\": [],\n  \"a\": 1,\n … truncated",
                "{\n  \"Set-Cookie\": \"[M]\",\n  \"Cookie\": [],\n  \"a\": 1,\n … truncated",
                1,
            ),
            (
                "{\n  \"tokens\": {\n    \"input\": 5,\n    \"access_token\": \"LEAK\",\n … truncated",
                "{\n  \"tokens\": {\n    \"input\": 5,\n    \"access_token\": \"[M]\",\n … truncated",
                0,
            ),
        ] {
            let f = fixture().await;
            let (message, masked) = f.mask(json!({"text": text})).await;

            assert_eq!(message["text"], expected.replace("[M]", MASK), "{text}");
            assert_eq!(
                masked,
                MaskedCounts {
                    headers,
                    named_values: 1 - headers,
                    ..MaskedCounts::default()
                },
                "{text}"
            );
        }
    }

    #[tokio::test]
    async fn bearer_tokens_are_masked() {
        let f = fixture().await;
        let (message, masked) = f
            .mask(json!({
                "text": "send Bearer eyJh.eyJz.c2ln, then bearer abc123.",
                "prose": "Uses a bearer token",
                "challenge": "Bearer realm=\"mcp\"",
            }))
            .await;

        assert_eq!(
            message,
            json!({
                "text": format!("send Bearer {MASK}, then bearer {MASK}."),
                "prose": "Uses a bearer token",
                "challenge": "Bearer realm=\"mcp\"",
            })
        );
        assert_eq!(masked.bearer_tokens, 2);
        assert_eq!(masked.secrets, 0);
    }

    #[tokio::test]
    async fn values_under_secret_names_are_masked_at_any_depth() {
        for name in [
            "password",
            "Password",
            "db_passwd",
            "token",
            "access_token",
            "refreshToken",
            "tokens",
            "api_key",
            "apiKey",
            "API-KEY",
            "secret",
            "clientSecret",
            "client_secret",
        ] {
            let f = fixture().await;
            let value = if name == "tokens" {
                json!(["abc"])
            } else {
                json!("abc")
            };
            let (message, masked) = f
                .mask(json!({"params": {"arguments": [{"deep": {name: value}}]}}))
                .await;

            assert_eq!(
                message["params"]["arguments"][0]["deep"][name], MASK,
                "{name}"
            );
            assert_eq!(masked.named_values + masked.headers, 1, "{name}");
        }
    }

    #[tokio::test]
    async fn secret_names_are_masked_in_json_inside_text_and_for_every_type() {
        let f = fixture().await;
        let (message, masked) = f
            .mask(json!({
                "text": r#"{"user":"a","password":"p"}"#,
                "pin": {"password": 1234},
                "nested": {"secret": {"a": "b"}},
                "empty": {"token": "", "secret": null},
            }))
            .await;

        assert_eq!(
            message,
            json!({
                "text": format!(r#"{{"user":"a","password":"{MASK}"}}"#),
                "pin": {"password": MASK},
                "nested": {"secret": MASK},
                "empty": {"token": "", "secret": null},
            })
        );
        assert_eq!(masked.named_values, 3);
    }

    #[tokio::test]
    async fn a_parameter_named_like_a_secret_keeps_its_description_in_a_schema() {
        let f = fixture().await;
        let (message, masked) = f
            .mask(json!({"result": {"tools": [{"inputSchema": {"properties": {
                "password": {"type": "string", "default": "hunter2"}}}}]}}))
            .await;

        assert_eq!(
            message["result"]["tools"][0]["inputSchema"]["properties"]["password"],
            json!({"type": "string", "default": MASK})
        );
        assert_eq!(
            masked,
            MaskedCounts {
                named_values: 1,
                ..MaskedCounts::default()
            }
        );
    }

    #[tokio::test]
    async fn every_value_in_a_schema_is_counted_once_and_by_its_kind() {
        let f = fixture().await;
        let (message, masked) = f
            .mask(json!({"inputSchema": {"properties": {
                "X-Api-Key": {"enum": ["LEAK"], "description": "not s3cr3t-env-value"},
                "password": {"default": "LEAK", "examples": ["LEAK"], "const": ""},
            }}}))
            .await;

        assert_eq!(
            message["inputSchema"]["properties"],
            json!({
                "X-Api-Key": {"enum": MASK, "description": format!("not {MASK}")},
                "password": {"default": MASK, "examples": MASK, "const": ""},
            })
        );
        assert_eq!(
            masked,
            MaskedCounts {
                secrets: 1,
                headers: 1,
                named_values: 2,
                bearer_tokens: 0,
            }
        );
    }

    #[tokio::test]
    async fn the_values_a_schema_holds_are_masked_like_any_data() {
        for field in ["default", "const", "example", "x-sample"] {
            for (name, headers) in [("password", 0), ("Authorization", 1)] {
                for key in ["inputSchema", "outputSchema", "requestedSchema"] {
                    let f = fixture().await;
                    let (message, masked) = f
                        .mask(json!({key: {field: {"deep": [{name: {"a": "LEAK"}}]}}}))
                        .await;

                    assert_eq!(
                        message,
                        json!({key: {field: {"deep": [{name: MASK}]}}}),
                        "{field} {name}"
                    );
                    assert_eq!(
                        masked,
                        MaskedCounts {
                            headers,
                            named_values: 1 - headers,
                            ..MaskedCounts::default()
                        },
                        "{field} {name}"
                    );
                }
            }
        }
    }

    #[tokio::test]
    async fn lists_of_values_in_a_schema_are_masked_like_any_data() {
        let f = fixture().await;
        let (message, masked) = f
            .mask(json!({"inputSchema": {"properties": {"login": {
                "examples": [{"password": {"a": "LEAK"}}],
                "enum": [{"Cookie": {"a": "LEAK"}}, ["Cookie", "sid=LEAK"]],
                "default": {"required": ["Cookie", "sid=LEAK"]},
            }}}}))
            .await;

        assert_eq!(
            message["inputSchema"]["properties"]["login"],
            json!({
                "examples": [{"password": MASK}],
                "enum": [{"Cookie": MASK}, ["Cookie", MASK]],
                "default": {"required": ["Cookie", MASK]},
            })
        );
        assert_eq!((masked.headers, masked.named_values), (3, 1));
    }

    #[tokio::test]
    async fn values_at_any_depth_of_the_schema_of_a_secret_are_masked() {
        for (name, headers) in [("password", 0), ("Authorization", 1)] {
            for (schema, expected) in [
                (
                    json!({"anyOf": [{"default": "LEAK"}, {"type": "null"}]}),
                    json!({"anyOf": [{"default": MASK}, {"type": "null"}]}),
                ),
                (
                    json!({"oneOf": [{"type": "string", "const": "LEAK"}]}),
                    json!({"oneOf": [{"type": "string", "const": MASK}]}),
                ),
                (
                    json!({"allOf": [{"anyOf": [{"enum": ["LEAK"]}]}]}),
                    json!({"allOf": [{"anyOf": [{"enum": MASK}]}]}),
                ),
                (
                    json!({"type": "array", "items": {"examples": ["LEAK"]}}),
                    json!({"type": "array", "items": {"examples": MASK}}),
                ),
                (
                    json!({"properties": {"value": {"title": "Value", "default": 1234}}}),
                    json!({"properties": {"value": {"title": "Value", "default": MASK}}}),
                ),
                (json!({"items": ["LEAK"]}), json!({"items": [MASK]})),
            ] {
                let f = fixture().await;
                let (message, masked) = f
                    .mask(json!({"inputSchema": {"properties": {name: schema}}}))
                    .await;

                assert_eq!(
                    message["inputSchema"]["properties"][name], expected,
                    "{name}"
                );
                assert_eq!(
                    masked,
                    MaskedCounts {
                        headers,
                        named_values: 1 - headers,
                        ..MaskedCounts::default()
                    },
                    "{name} {expected}"
                );
            }
        }
    }

    #[tokio::test]
    async fn parameters_named_like_a_keyword_are_described_too() {
        let f = fixture().await;
        let payload = json!({"inputSchema": {
            "properties": {
                "default": {"properties": {"password": {"type": "string"}}},
                "enum": {"anyOf": [{"properties": {"token": {"description": "of the user"}}}]},
            },
            "$defs": {"Login": {"properties": {"api_key": {"type": "string"}}}},
        }});

        let (message, masked) = f.mask(payload.clone()).await;

        assert_eq!(message, payload);
        assert_eq!(masked, MaskedCounts::default());
    }

    #[tokio::test]
    async fn values_of_a_schema_in_running_text_are_masked() {
        for schema in [
            json!({"default": {"password": {"a": "LEAK"}}}),
            json!({"default": {"Authorization": {"a": "LEAK"}}}),
            json!({"default": {"required": ["Cookie", "sid=LEAK"]}}),
            json!({"enum": [["Cookie", "sid=LEAK"]]}),
            json!({"properties": {"password": {"anyOf": [{"default": "LEAK"}]}}}),
            json!({"properties": {"Cookie": {"items": {"default": "LEAK"}}}}),
        ] {
            let f = fixture().await;
            let text = format!("Tool: {}", json!({"inputSchema": schema}));
            let (message, masked) = f.mask(json!({"text": text})).await;

            assert!(!message.to_string().contains("LEAK"), "{message}");
            assert_eq!(masked.headers + masked.named_values, 1, "{message}");
        }
    }

    #[tokio::test]
    async fn an_escaped_secret_is_masked_in_running_text() {
        let pem = "-----BEGIN\nLEAKKEY\nEND";
        let quoted = r#"LEAK"a\b\"#;
        let umlaut = "LEAK-ä-😀/+";
        let once = |secret: &str| json!({ "x": secret }).to_string();
        let twice = |secret: &str| json!({ "body": once(secret) }).to_string();
        for (secret, text, expected) in [
            (
                pem,
                format!("Result: {}", once(pem)),
                r#"Result: {"x":"[M]"}"#,
            ),
            (
                pem,
                format!("Result: {}", twice(pem)),
                r#"Result: {"body":"{\"x\":\"[M]\"}"}"#,
            ),
            (
                pem,
                format!("Result: {}", json!({ pem: 1 })),
                r#"Result: {"[M]":1}"#,
            ),
            (
                quoted,
                format!("Result: {}", once(quoted)),
                r#"Result: {"x":"[M]"}"#,
            ),
            (
                quoted,
                format!("Result: {}", twice(quoted)),
                r#"Result: {"body":"{\"x\":\"[M]\"}"}"#,
            ),
            (
                umlaut,
                r#"Result: {"x": "LEAK-\u00e4-\uD83D\uDE00\/\u002B"}"#.into(),
                r#"Result: {"x": "[M]"}"#,
            ),
            // Not JSON: cut off, and a stray backslash before it.
            (
                pem,
                r#"C:\dir {"x": "-----BEGIN\nLEAKKEY\nEND and"#.into(),
                r#"C:\dir {"x": "[M] and"#,
            ),
            (
                "1.5",
                r#"Result: {"x": 15e-1}"#.into(),
                r#"Result: {"x":"[M]"}"#,
            ),
        ] {
            let f = fixture().await;
            f.store.set("env-key", secret).unwrap();
            let (message, masked) = f.mask(json!({"t": text})).await;

            assert_eq!(message["t"], expected.replace("[M]", MASK), "{text}");
            assert_eq!(
                masked,
                MaskedCounts {
                    secrets: 1,
                    ..MaskedCounts::default()
                },
                "{text}"
            );
        }
    }

    #[tokio::test]
    async fn a_secret_next_to_a_header_in_running_text_is_counted_too() {
        let f = fixture().await;
        let (message, masked) = f
            .mask(json!({
                "t": r#"Result: {"a": "s3cr3t-env-value", "raw": ["Cookie", "sid=LEAK"]}"#,
                "json": r#"{"s3cr3t-env-value": 1}"#,
            }))
            .await;

        assert_eq!(
            message,
            json!({
                "t": format!(r#"Result: {{"a":"{MASK}","raw":["Cookie","{MASK}"]}}"#),
                "json": format!(r#"{{"{MASK}": 1}}"#),
            })
        );
        assert_eq!((masked.secrets, masked.headers), (2, 1));
    }

    #[tokio::test]
    async fn headers_and_bearer_tokens_after_an_escape_are_masked_in_running_text() {
        let raw = "GET /\r\nAuthorization: Basic LEAK\r\nCookie: a=\"LEAK\"; b=LEAK\r\nAccept: */*";
        let once = json!({ "raw": raw, "status": 200 }).to_string();
        let twice = json!({ "body": once }).to_string();
        let thrice = json!({ "log": twice }).to_string();
        let masked_raw = raw
            .replace("Basic LEAK", MASK)
            .replace("a=\"LEAK\"; b=LEAK", MASK);
        let masked_once = json!({ "raw": masked_raw, "status": 200 }).to_string();
        let masked_twice = json!({ "body": masked_once }).to_string();
        let masked_thrice = json!({ "log": masked_twice }).to_string();
        for (text, expected, headers, bearer_tokens) in [
            (once.clone(), masked_once.clone(), 2, 0),
            (twice, masked_twice, 2, 0),
            (thrice, masked_thrice, 2, 0),
            // Two documents on one line, the second one cut off.
            (
                format!(r#"{once} {{"raw":"x\nCookie: LEAK\ny"#),
                format!(r#"{masked_once} {{"raw":"x\nCookie: [M]\ny"#),
                3,
                0,
            ),
            (
                r#"{"raw":"a\nCookie: LEAK"}"#.into(),
                r#"{"raw":"a\nCookie: [M]"}"#.into(),
                1,
                0,
            ),
            (
                r#"{"raw":"\tCookie: LEAK"}"#.into(),
                r#"{"raw":"\tCookie: [M]"}"#.into(),
                1,
                0,
            ),
            (
                r#"{"raw":"a\u000D\u000aCookie: LEAK\u000d\u000Ab"}"#.into(),
                r#"{"raw":"a\u000D\u000aCookie: [M]\u000d\u000Ab"}"#.into(),
                1,
                0,
            ),
            // Not in a string that is known to end: the rest of the line.
            (
                r"a\nCookie: LEAK\nLEAK".into(),
                r"a\nCookie: [M]".into(),
                1,
                0,
            ),
            // Without a value.
            (
                r#"{"raw":"a\nCookie:\r\nb"}"#.into(),
                r#"{"raw":"a\nCookie:\r\nb"}"#.into(),
                0,
                0,
            ),
            (
                r#"{"raw":"use\nBearer LEAK"}"#.into(),
                r#"{"raw":"use\nBearer [M]"}"#.into(),
                0,
                1,
            ),
            (
                r#"{"raw":"use\r\nBearer LEAK\r\n\tbearer LEAK"}"#.into(),
                r#"{"raw":"use\r\nBearer [M]\r\n\tbearer [M]"}"#.into(),
                0,
                2,
            ),
            (
                r#"{"raw":"{\"x\":\"a\\nBearer LEAK\\u000aBearer LEAK\"}"}"#.into(),
                r#"{"raw":"{\"x\":\"a\\nBearer [M]\\u000aBearer [M]\"}"}"#.into(),
                0,
                2,
            ),
            // Not a word of its own.
            (
                r#"{"raw":"a\nforbearer of"}"#.into(),
                r#"{"raw":"a\nforbearer of"}"#.into(),
                0,
                0,
            ),
        ] {
            let f = fixture().await;
            let (message, masked) = f.mask(json!({"t": format!("Request: {text}")})).await;

            assert_eq!(
                message["t"],
                format!("Request: {}", expected.replace("[M]", MASK)),
                "{text}"
            );
            assert_eq!(
                masked,
                MaskedCounts {
                    headers,
                    bearer_tokens,
                    ..MaskedCounts::default()
                },
                "{text}"
            );
        }
    }

    #[test]
    fn text_that_unescapes_without_end_is_read_in_a_few_rounds() {
        let text = format!("\\{}", "u005c".repeat(200_000));

        assert_eq!(redact(&text, &["LEAK".into()]), text);
    }

    #[tokio::test]
    async fn header_pairs_are_masked_however_their_fields_are_capitalized() {
        let f = fixture().await;
        let (message, masked) = f
            .mask(json!({
                "net": {"Name": "Authorization", "Value": "Basic LEAK"},
                "list": {"KEY": "Cookie", "Values": ["sid=LEAK"]},
                "text": r#"Result: {"Name": "Authorization", "Value": "Basic LEAK"}"#,
            }))
            .await;

        assert_eq!(
            message,
            json!({
                "net": {"Name": "Authorization", "Value": MASK},
                "list": {"KEY": "Cookie", "Values": MASK},
                "text": format!(r#"Result: {{"Name":"Authorization","Value":"{MASK}"}}"#),
            })
        );
        assert_eq!(
            masked,
            MaskedCounts {
                headers: 3,
                ..MaskedCounts::default()
            }
        );
    }

    #[tokio::test]
    async fn headers_held_in_arrays_are_masked() {
        let f = fixture().await;
        let (message, masked) = f
            .mask(json!({
                "rawHeaders": ["Accept", "*/*", "Authorization", "Basic LEAK", "Cookie", "sid=LEAK"],
                "headers": [["Authorization", "Basic LEAK"], ["Accept", "*/*"]],
                "list": [{"name": "Authorization", "values": ["Basic LEAK"]}],
            }))
            .await;

        assert_eq!(
            message,
            json!({
                "rawHeaders": ["Accept", "*/*", "Authorization", MASK, "Cookie", MASK],
                "headers": [["Authorization", MASK], ["Accept", "*/*"]],
                "list": [{"name": "Authorization", "values": MASK}],
            })
        );
        assert_eq!(masked.headers, 4);
    }

    #[tokio::test]
    async fn headers_in_json_inside_running_text_are_masked() {
        for (text, expected) in [
            (
                r#"Result: {"name": "Authorization", "value": "Basic LEAK"}"#,
                r#"Result: {"name":"Authorization","value":"[M]"}"#,
            ),
            (
                r#"Result: {"rawHeaders": ["Cookie", "sid=LEAK"]} done"#,
                r#"Result: {"rawHeaders":["Cookie","[M]"]} done"#,
            ),
            (
                r#"say "[x]: [["Authorization", "Basic LEAK"]]"#,
                r#"say "[x]: [["Authorization","[M]"]]"#,
            ),
            (
                "Result: {\n  \"Set-Cookie\": [\n    \"sid=LEAK\"\n  ]\n}",
                r#"Result: {"Set-Cookie":"[M]"}"#,
            ),
            (
                r#"a {"body": "b [\"Cookie\", \"sid=LEAK\"]"}"#,
                r#"a {"body":"b [\"Cookie\",\"[M]\"]"}"#,
            ),
        ] {
            let f = fixture().await;
            let (message, masked) = f.mask(json!({"text": text})).await;

            assert_eq!(message["text"], expected.replace("[M]", MASK), "{text}");
            assert_eq!(
                masked,
                MaskedCounts {
                    headers: 1,
                    ..MaskedCounts::default()
                },
                "{text}"
            );
        }
    }

    #[tokio::test]
    async fn the_item_after_a_header_name_is_masked_in_a_list_of_any_length() {
        let f = fixture().await;
        let (message, masked) = f
            .mask(json!({
                "odd": ["GET", "Authorization", "Basic LEAK"],
                "names": ["Authorization", "Cookie", "sid=LEAK"],
            }))
            .await;

        assert_eq!(
            message,
            json!({
                "odd": ["GET", "Authorization", MASK],
                "names": ["Authorization", MASK, MASK],
            })
        );
        assert_eq!(masked.headers, 3);
    }

    #[tokio::test]
    async fn a_session_of_a_mock_is_listed_with_its_name_and_not_exported() {
        let f = fixture().await;
        sqlx::raw_sql(
            "INSERT INTO mocks (id, name, name_key, created_at) VALUES ('m', 'Shop', 'shop', 1);
             INSERT INTO sessions (id, mock_id, origin, started_at) VALUES ('of-mock', 'm', 'mock', 9000);",
        )
        .execute(f.db.pool())
        .await
        .unwrap();

        let all = sessions(&f.db, None).await.unwrap();
        let listed = all.iter().find(|s| s.id == "of-mock").unwrap();
        assert_eq!(
            (listed.origin.as_str(), listed.server_name.as_str()),
            ("mock", "Shop")
        );
        // The export dialog offers the sessions of a server.
        let of_server = sessions(&f.db, Some(&f.server_id)).await.unwrap();
        assert!(of_server.iter().all(|s| s.id != "of-mock"));
        let refused = preview(&f.db, &f.store, "of-mock", &MaskingRules::default()).await;
        assert!(refused
            .unwrap_err()
            .to_string()
            .contains("a session of a mock cannot be exported"));
    }

    #[tokio::test]
    async fn a_numeric_secret_masked_when_recorded_does_not_stop_the_export() {
        let mut input = input();
        input.env = BTreeMap::from([("PIN".into(), "keyring:number".into())]);
        let f = fixture_with(input).await;
        f.store.set("number", "90817263").unwrap();
        let writer = MessageWriter::spawn(
            f.db.clone(),
            "sess".into(),
            SessionOwner::server(&f.server_id, "S"),
            Redactor::new(["90817263".to_owned()]),
            Arc::new(NullSink),
        );
        writer.recorder().record(RecordedMessage::new(
            Direction::Out,
            1500,
            json!({
                "pin": 90817263,
                "longer": [-1908172634.5, "\"90817263", 1],
                "text": "Result: {\"pin\": 90817263, \"name\": \"Cookie\", \"value\": \"LEAK\"}",
                "whole": "{\"pin\": 90817263}",
            }),
        ));
        writer.finish().await;

        let (text, _) = f.export().await;
        let file: Value = serde_json::from_str(&text).unwrap();
        let message = &file["messages"][0]["message"];

        assert_eq!(message["pin"], MASK);
        assert_eq!(message["longer"], json!([MASK, format!("\"{MASK}"), 1]));
        assert_eq!(message["whole"], format!("{{\"pin\": {MASK}}}"));
        assert!(
            !text.contains("90817263") && !text.contains("LEAK"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn a_secret_whose_name_holds_a_variable_is_masked_for_every_environment() {
        let mut input = input();
        input.env = BTreeMap::from([("API_KEY".into(), "keyring:{{stage}}-key".into())]);
        let f = fixture_with(input).await;
        f.store.set("prod-key", "value-of-prod").unwrap();
        f.store.set("test-key", "value-of-test").unwrap();
        for stage in ["prod", "test", "unset"] {
            Environments::new(f.db.clone())
                .create(EnvironmentInput {
                    name: stage.into(),
                    variables: BTreeMap::from([("stage".into(), stage.into())]),
                })
                .await
                .unwrap();
        }

        let (message, masked) = f.mask(json!({"text": "value-of-prod value-of-test"})).await;

        assert_eq!(message["text"], format!("{MASK} {MASK}"));
        assert_eq!(masked.secrets, 2);

        f.store.delete("prod-key").unwrap();
        f.store.delete("test-key").unwrap();
        let error = preview(&f.db, &f.store, "sess", &MaskingRules::default())
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("-key\" is missing"), "{error}");
    }

    #[tokio::test]
    async fn a_header_value_with_quotes_is_masked_to_its_end() {
        for (text, expected) in [
            (
                r#"curl -H "Authorization: Digest username=\"u\", response=\"LEAK\"" http://x"#,
                r#"curl -H "Authorization: [M]" http://x"#,
            ),
            (r#"Set-Cookie: "x"; sid=LEAK"#, "Set-Cookie: [M]"),
            (r#"-H "Cookie: a="b"; sid=LEAK""#, r#"-H "Cookie: [M]""#),
            (
                r#"log: {\"Authorization\": \"Basic LEAK\", \"a\": 1}"#,
                r#"log: {\"Authorization\": \"[M]\", \"a\": 1}"#,
            ),
            (
                r#"log: {"Cookie" : "a=\"LEAK\"", "a": 1}"#,
                r#"log: {"Cookie" : "[M]", "a": 1}"#,
            ),
        ] {
            let f = fixture().await;
            let (message, masked) = f.mask(json!({"text": text})).await;

            assert_eq!(message["text"], expected.replace("[M]", MASK), "{text}");
            assert_eq!((masked.headers, masked.secrets), (1, 0), "{text}");
        }
    }

    #[tokio::test]
    async fn headers_with_a_name_in_markdown_are_masked() {
        for (text, expected) in [
            ("**Authorization**: Basic LEAK", "**Authorization**: [M]"),
            (
                "- **Cookie**: sid=LEAK; b=LEAK\nok",
                "- **Cookie**: [M]\nok",
            ),
            ("**X-API-Key**: LEAK", "**X-API-Key**: [M]"),
            ("**X-API-Key:** LEAK", "**X-API-Key:[M]"),
            (
                "Send `Authorization`: Basic LEAK",
                "Send `Authorization`: [M]",
            ),
            ("`Cookie` : sid=LEAK", "`Cookie` : [M]"),
            ("* `X-API-Key`: `LEAK`", "* `X-API-Key`: [M]"),
            ("*Cookie*: sid=LEAK", "*Cookie*: [M]"),
            ("_apikey_: LEAK", "_apikey_: [M]"),
            ("__Set-Cookie__: sid=LEAK", "__Set-Cookie__: [M]"),
            ("_**`Cookie`**_: sid=LEAK", "_**`Cookie`**_: [M]"),
            (r"\*\*Cookie\*\*: sid=LEAK", r"\*\*Cookie\*\*: [M]"),
            (
                r#"say "**Cookie**: sid=LEAK" twice"#,
                r#"say "**Cookie**: [M]" twice"#,
            ),
            // In escaped JSON the value ends with its line or its string.
            (
                r#"Result: {"text":"a\n**Cookie**: sid=LEAK\nb","c":1}"#,
                r#"Result: {"text":"a\n**Cookie**: [M]\nb","c":1}"#,
            ),
            (
                r#"Result: {"text":"a\u000a`X-API-Key`: LEAK","c":1}"#,
                r#"Result: {"text":"a\u000a`X-API-Key`: [M]","c":1}"#,
            ),
            (
                r#"Result: {"text":"a\n_Cookie_: sid=LEAK","c":1}"#,
                r#"Result: {"text":"a\n_Cookie_: [M]","c":1}"#,
            ),
        ] {
            let f = fixture().await;
            let (message, masked) = f.mask(json!({"text": text})).await;

            assert_eq!(message["text"], expected.replace("[M]", MASK), "{text}");
            assert_eq!(
                masked,
                MaskedCounts {
                    headers: 1,
                    ..MaskedCounts::default()
                },
                "{text}"
            );
        }
    }

    #[tokio::test]
    async fn markdown_around_other_names_is_kept() {
        for text in ["**Accept**: */*", "`status`: 200", "**Cookie**:", "**: x"] {
            let f = fixture().await;
            let (message, masked) = f.mask(json!({"text": text})).await;

            assert_eq!(message["text"], text);
            assert_eq!(masked, MaskedCounts::default(), "{text}");
        }
    }

    #[tokio::test]
    async fn a_header_written_into_the_definition_is_a_secret_wherever_it_shows_up() {
        let mut input = input();
        input.transport = TransportKind::Http;
        input.url = Some("http://localhost/mcp".into());
        input.headers = BTreeMap::from([
            ("Authorization".into(), "Bearer sk-literal-LEAK".into()),
            ("Cookie".into(), "sid-LEAK".into()),
        ]);
        let f = fixture_with(input).await;

        let (message, masked) = f
            .mask(json!({"text": "you sent sk-literal-LEAK and sid-LEAK"}))
            .await;

        assert_eq!(message["text"], format!("you sent {MASK} and {MASK}"));
        assert_eq!(masked.secrets, 2);
    }

    #[tokio::test]
    async fn a_header_or_variable_built_from_a_plain_variable_is_a_secret() {
        let mut http = input();
        http.transport = TransportKind::Http;
        http.url = Some("http://localhost/mcp".into());
        http.headers = BTreeMap::from([
            ("Authorization".into(), "Bearer {{github_pat}}".into()),
            ("X-Region".into(), "{{region}}".into()),
        ]);
        let mut stdio = input();
        stdio.env = BTreeMap::from([
            ("DB_PASSWORD".into(), "{{github_pat}}".into()),
            ("REGION".into(), "{{region}}".into()),
        ]);
        for input in [http, stdio] {
            let f = fixture_with(input).await;
            for stage in ["prod", "test"] {
                Environments::new(f.db.clone())
                    .create(EnvironmentInput {
                        name: stage.into(),
                        variables: BTreeMap::from([
                            ("github_pat".into(), format!("ghp-{stage}-LEAK")),
                            ("region".into(), "westeurope".into()),
                        ]),
                    })
                    .await
                    .unwrap();
            }

            let (message, masked) = f
                .mask(json!({"text": "you sent ghp-prod-LEAK ghp-test-LEAK to westeurope"}))
                .await;

            assert_eq!(
                message["text"],
                format!("you sent {MASK} {MASK} to westeurope")
            );
            assert_eq!(masked.secrets, 2);
        }
    }

    #[tokio::test]
    async fn values_under_secret_names_are_masked_in_running_text() {
        for (text, expected, count) in [
            (
                r#"Result: {"password": "LEAK", "user": "a"}"#,
                r#"Result: {"password": "[M]", "user": "a"}"#,
                1,
            ),
            (
                "```json\n{\n  \"apiKey\": \"LEAK\"\n}\n```",
                "```json\n{\n  \"apiKey\": \"[M]\"\n}\n```",
                1,
            ),
            (
                "{\"token\":\"LEAK\"}\n{\"token\":1234}",
                "{\"token\":\"[M]\"}\n{\"token\":[M]}",
                2,
            ),
            (
                r#"got {"secret": {"a": "LEAK"}} back"#,
                r#"got {"secret": "[M]"} back"#,
                1,
            ),
            (r#"cut: {"secret": ["LEAK","#, r#"cut: {"secret": "[M]""#, 1),
            (
                r#"log {\"password\": \"LE\\\"AK\"}"#,
                r#"log {\"password\": \"[M]\"}"#,
                1,
            ),
            ("{'password': 'LEAK'} sent", "{'password': '[M]'} sent", 1),
            (
                r#"usage {"maxTokens": 100, "progressToken": "p", "password": null}"#,
                r#"usage {"maxTokens": 100, "progressToken": "p", "password": null}"#,
                0,
            ),
        ] {
            let f = fixture().await;
            let (message, masked) = f.mask(json!({"text": text})).await;

            assert_eq!(message["text"], expected.replace("[M]", MASK), "{text}");
            assert_eq!((masked.named_values, masked.secrets), (count, 0), "{text}");
        }
    }

    #[tokio::test]
    async fn token_counts_are_not_masked() {
        let f = fixture().await;
        let counts = json!({
            "maxTokens": 100,
            "max_tokens": 100,
            "inputTokens": 5,
            "usage": {"total_tokens": 9},
            "_meta": {"progressToken": "p-1"},
        });

        let (message, masked) = f.mask(counts.clone()).await;

        assert_eq!(message, counts);
        assert_eq!(masked, MaskedCounts::default());
    }

    #[tokio::test]
    async fn what_the_messages_say_about_the_two_ends_is_masked() {
        let f = fixture().await;
        f.record(
            "out",
            &json!({"method": "server/discover", "params": {"_meta": {
                CLIENT_INFO_META: {"name": "c", "apiKey": "abc"},
                PROTOCOL_VERSION_META: "2026-07-28"}}}),
        )
        .await;
        f.record(
            "in",
            &json!({"result": {"_meta": {SERVER_INFO_META: {"name": "s3cr3t-env-value"}}}}),
        )
        .await;

        let (text, _) = f.export().await;
        let file: Value = serde_json::from_str(&text).unwrap();

        assert_eq!(file["clientInfo"], json!({"name": "c", "apiKey": MASK}));
        assert_eq!(file["server"]["info"], json!({"name": MASK}));
        assert_eq!(file["protocolVersion"], "2026-07-28");
    }

    struct BrokenStore;

    impl SecretStore for BrokenStore {
        fn get(&self, _name: &str) -> DbResult<Option<String>> {
            Err(DbError::Invalid("keyring: the keyring is locked".into()))
        }
        fn set(&self, _name: &str, _value: &str) -> DbResult<()> {
            unreachable!()
        }
        fn delete(&self, _name: &str) -> DbResult<()> {
            unreachable!()
        }
    }

    #[tokio::test]
    async fn nothing_is_exported_when_a_secret_cannot_be_read() {
        let f = fixture().await;
        let path = f.directory.path().join("session.json");

        let error = export(
            &f.db,
            &BrokenStore,
            "sess",
            None,
            &path,
            &MaskingRules::default(),
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(error.contains("the keyring is locked"), "{error}");
        assert!(!path.exists());

        f.store.delete("env-key").unwrap();
        let error = preview(&f.db, &f.store, "sess", &MaskingRules::default())
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("env-key"), "{error}");
    }

    #[tokio::test]
    async fn a_preview_writes_nothing_and_counts_what_the_export_masks() {
        let f = fixture().await;
        let id = f.record("out", &json!({"password": "p"})).await;

        let preview = preview(&f.db, &f.store, "sess", &MaskingRules::default())
            .await
            .unwrap();

        assert_eq!(preview.masked.named_values, 1);
        assert_eq!(
            (preview.messages, preview.last_message_id, preview.open),
            (1, id, false)
        );
        assert_eq!(std::fs::read_dir(f.directory.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn an_open_session_exports_what_is_stored_and_says_so() {
        let f = fixture().await;
        sqlx::query("UPDATE sessions SET ended_at = NULL")
            .execute(f.db.pool())
            .await
            .unwrap();
        f.record("out", &json!({"method": "ping"})).await;

        let (text, _) = f.export().await;
        let file: Value = serde_json::from_str(&text).unwrap();

        assert_eq!(file["open"], true);
        assert_eq!(file["endedAt"], Value::Null);
        assert_eq!(file["messages"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn messages_recorded_after_the_preview_are_left_out_and_the_file_says_so() {
        let f = fixture().await;
        let first = f.record("out", &json!({"method": "ping"})).await;
        f.record("out", &json!({"method": "tools/list"})).await;
        let path = f.directory.path().join("session.json");

        export(
            &f.db,
            &f.store,
            "sess",
            Some(first),
            &path,
            &MaskingRules::default(),
        )
        .await
        .unwrap();
        let file: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();

        assert_eq!(file["messages"].as_array().unwrap().len(), 1);
        assert_eq!(file["open"], true);
    }

    #[tokio::test]
    async fn a_file_that_cannot_be_written_leaves_nothing_behind() {
        let f = fixture().await;
        // A directory with something in it cannot be replaced by the rename.
        let path = f.directory.path().join("taken");
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("kept"), "kept").unwrap();

        assert!(export(
            &f.db,
            &f.store,
            "sess",
            None,
            &path,
            &MaskingRules::default()
        )
        .await
        .is_err());

        assert_eq!(std::fs::read_dir(f.directory.path()).unwrap().count(), 1);
        assert_eq!(std::fs::read_to_string(path.join("kept")).unwrap(), "kept");
    }

    #[tokio::test]
    async fn the_sessions_of_a_server_are_listed_newest_first() {
        let f = fixture().await;
        f.record("out", &json!({"method": "ping"})).await;
        sqlx::query(
            "INSERT INTO sessions (id, server_id, origin, started_at) VALUES ('later', ?, 'proxy', 5000)",
        )
        .bind(&f.server_id)
        .execute(f.db.pool())
        .await
        .unwrap();

        let listed = sessions(&f.db, Some(&f.server_id)).await.unwrap();

        assert_eq!(
            listed,
            [
                SessionSummary {
                    id: "later".into(),
                    origin: "proxy".into(),
                    started_at: 5000,
                    ended_at: None,
                    messages: 0,
                    server_name: "Weather".into(),
                    file_name: None,
                },
                SessionSummary {
                    id: "sess".into(),
                    origin: "studio".into(),
                    started_at: 1000,
                    ended_at: Some(2000),
                    messages: 1,
                    server_name: "Weather".into(),
                    file_name: None,
                },
            ]
        );
        assert!(sessions(&f.db, Some("other")).await.unwrap().is_empty());
    }

    type StoredMessage = (
        String,
        Option<String>,
        Option<String>,
        String,
        i64,
        bool,
        Option<i64>,
        Option<String>,
        i64,
    );

    async fn stored(db: &Db, session_id: &str) -> Vec<StoredMessage> {
        sqlx::query_as(
            "SELECT direction, jsonrpc_id, method, payload, bytes, is_error, tokens, \
             token_source, ts FROM messages WHERE session_id = ? ORDER BY id",
        )
        .bind(session_id)
        .fetch_all(db.pool())
        .await
        .unwrap()
    }

    /// Session, message and server rows.
    async fn rows(db: &Db) -> (i64, i64, i64) {
        sqlx::query_as(
            "SELECT (SELECT COUNT(*) FROM sessions), (SELECT COUNT(*) FROM messages), \
             (SELECT COUNT(*) FROM servers)",
        )
        .fetch_one(db.pool())
        .await
        .unwrap()
    }

    fn file(messages: Value) -> Value {
        json!({
            "format": FORMAT, "version": 1, "server": {"name": "Elsewhere"},
            "startedAt": 1000, "endedAt": null, "messages": messages,
        })
    }

    fn write(directory: &tempfile::TempDir, content: &str) -> std::path::PathBuf {
        let path = directory.path().join("given.json");
        std::fs::write(&path, content).unwrap();
        path
    }

    #[tokio::test]
    async fn an_exported_session_is_imported_with_the_same_messages() {
        let f = fixture().await;
        let writer = MessageWriter::spawn(
            f.db.clone(),
            "sess".into(),
            SessionOwner::server(&f.server_id, "S"),
            Redactor::default(),
            Arc::new(NullSink),
        );
        for (direction, ts, payload) in [
            (
                Direction::Out,
                1100,
                json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "a"}}),
            ),
            (
                Direction::In,
                1200,
                json!({"jsonrpc": "2.0", "id": 1, "result": {"isError": true, "content": []}}),
            ),
            (
                Direction::In,
                1300,
                json!({"jsonrpc": "2.0", "method": "notifications/message", "params": {"z": 1.5, "a": "ä <b>"}}),
            ),
        ] {
            writer
                .recorder()
                .record(RecordedMessage::new(direction, ts, payload));
        }
        writer.finish().await;
        sqlx::query("UPDATE messages SET tokens = 99, token_source = 'exact' WHERE id = 1")
            .execute(f.db.pool())
            .await
            .unwrap();
        let path = f.directory.path().join("weather.json");
        export(
            &f.db,
            &f.store,
            "sess",
            None,
            &path,
            &MaskingRules::default(),
        )
        .await
        .unwrap();

        // Into another database, which knows no server.
        let other = Db::open_in_memory().await.unwrap();
        let imported = import(&other, &path).await.unwrap();

        let original = stored(&f.db, "sess").await;
        assert_eq!(original.len(), 3);
        assert_eq!(stored(&other, &imported.id).await, original);
        assert_eq!(
            sessions(&other, None).await.unwrap(),
            std::slice::from_ref(&imported)
        );
        assert_eq!(
            imported,
            SessionSummary {
                id: imported.id.clone(),
                origin: "imported".into(),
                started_at: 1000,
                ended_at: Some(2000),
                messages: 3,
                server_name: "Weather".into(),
                file_name: Some("weather.json".into()),
            }
        );
        let records = query_messages(
            &other,
            &MessageFilter {
                session_id: Some(imported.id),
                ..MessageFilter::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(records.len(), 3);
        assert_eq!(records[0].server_id, "");
        assert_eq!(records[1].duration_ms, Some(100));
    }

    #[tokio::test]
    async fn a_refused_file_names_the_reason_and_stores_nothing() {
        let f = fixture().await;
        let good = json!({"direction": "out", "ts": 1, "bytes": 2, "message": {}});
        let with = |key: &str, value: Value| {
            let mut file = file(json!([good]));
            file[key] = value;
            file.to_string()
        };
        for (content, reason) in [
            (with("format", json!("other")), "another format"),
            ("[]".into(), "another format"),
            (with("version", json!(2)), "newer version 2"),
            (with("version", json!("1")), "does not name the version"),
            ("{\"format\": ".into(), "not valid JSON"),
            (file(json!([good])).to_string() + "x", "not valid JSON"),
            (
                // The second message is broken, the first one fine.
                file(json!([good, {"direction": "up", "ts": 1, "bytes": 2, "message": {}}]))
                    .to_string(),
                "not a complete session",
            ),
            (with("messages", Value::Null), "not a complete session"),
            (with("startedAt", json!(-1)), "time out of range"),
            (with("endedAt", json!(i64::MAX)), "time out of range"),
        ] {
            let path = write(&f.directory, &content);

            let error = import(&f.db, &path).await.unwrap_err().to_string();

            assert!(error.contains(reason), "{content}: {error}");
            assert_eq!(rows(&f.db).await, (1, 0, 1), "{content}");
        }
        let missing = f.directory.path().join("missing.json");
        let error = import(&f.db, &missing).await.unwrap_err().to_string();
        assert!(error.contains("cannot be read"), "{error}");
    }

    #[tokio::test]
    async fn a_file_of_more_than_200_mb_is_refused() {
        let f = fixture().await;
        let path = write(&f.directory, "");
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_len(MAX_FILE_BYTES + 1).unwrap();

        let error = import(&f.db, &path).await.unwrap_err().to_string();

        assert!(error.contains("larger than 200 MB"), "{error}");
        assert_eq!(rows(&f.db).await, (1, 0, 1));
    }

    #[tokio::test]
    async fn a_failure_while_storing_leaves_no_part_of_the_session() {
        let f = fixture().await;
        sqlx::query(
            "CREATE TRIGGER fail BEFORE INSERT ON messages WHEN new.ts = 2 \
             BEGIN SELECT RAISE(ABORT, 'disk full'); END",
        )
        .execute(f.db.pool())
        .await
        .unwrap();
        let content = file(json!([
            {"direction": "out", "ts": 1, "bytes": 2, "message": {}},
            {"direction": "in", "ts": 2, "bytes": 2, "message": {}},
        ]));
        let path = write(&f.directory, &content.to_string());

        assert!(import(&f.db, &path).await.is_err());

        assert_eq!(rows(&f.db).await, (1, 0, 1));
    }

    #[tokio::test]
    async fn every_import_is_a_session_of_its_own_and_ids_of_the_file_are_not_used() {
        let f = fixture().await;
        let kept = f.record("out", &json!({"method": "ping"})).await;
        let before = stored(&f.db, "sess").await;
        let mut content = file(json!([{
            "id": kept, "sessionId": "sess", "direction": "in", "ts": 5, "bytes": 2,
            "message": {"id": 1},
        }]));
        content["id"] = "sess".into();
        content["sessionId"] = "sess".into();
        let path = write(&f.directory, &content.to_string());

        let first = import(&f.db, &path).await.unwrap();
        let second = import(&f.db, &path).await.unwrap();

        assert_ne!(first.id, second.id);
        assert!(first.id != "sess" && second.id != "sess");
        assert_eq!(rows(&f.db).await, (3, 3, 1));
        assert_eq!(stored(&f.db, "sess").await, before);
        assert_eq!(stored(&f.db, &first.id).await.len(), 1);
        assert_eq!(stored(&f.db, &second.id).await.len(), 1);
    }

    #[tokio::test]
    async fn imported_sessions_are_listed_and_removed_one_by_one() {
        let f = fixture().await;
        f.record("out", &json!({"method": "ping"})).await;
        let content = file(json!([{"direction": "out", "ts": 5, "bytes": 2, "message": {}}]));
        let path = write(&f.directory, &content.to_string());
        let first = import(&f.db, &path).await.unwrap();
        let second = import(&f.db, &path).await.unwrap();

        let ids = |list: Vec<SessionSummary>| list.into_iter().map(|s| s.id).collect::<Vec<_>>();
        assert_eq!(
            ids(sessions(&f.db, None).await.unwrap()),
            [second.id.clone(), first.id.clone(), "sess".into()]
        );
        // They belong to no server, so no export of a server offers them.
        assert_eq!(
            ids(sessions(&f.db, Some(&f.server_id)).await.unwrap()),
            ["sess"]
        );
        let error = preview(&f.db, &f.store, &first.id, &MaskingRules::default())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("imported session"), "{error}");

        remove_imported(&f.db, &first.id).await.unwrap();

        assert_eq!(
            ids(sessions(&f.db, None).await.unwrap()),
            [second.id.clone(), "sess".into()]
        );
        assert_eq!(rows(&f.db).await, (2, 2, 1));
        assert!(remove_imported(&f.db, &first.id).await.is_err());
        assert!(remove_imported(&f.db, "sess").await.is_err());
        assert_eq!(rows(&f.db).await, (2, 2, 1));
    }

    #[tokio::test]
    async fn retention_applies_to_imported_messages_as_to_the_others() {
        let f = fixture().await;
        let now = now_ms();
        let old = file(json!([{"direction": "out", "ts": 5, "bytes": 2, "message": {}}]));
        let mut new = file(json!([
            {"direction": "out", "ts": now, "bytes": 2, "message": {"n": 1}},
            {"direction": "in", "ts": now, "bytes": 2, "message": {"n": 2}},
        ]));
        new["startedAt"] = now.into();
        let old = import(&f.db, &write(&f.directory, &old.to_string()))
            .await
            .unwrap();
        let new = import(&f.db, &write(&f.directory, &new.to_string()))
            .await
            .unwrap();
        sqlx::query("UPDATE sessions SET ended_at = NULL WHERE id = 'sess'")
            .execute(f.db.pool())
            .await
            .unwrap();

        // By age: the old message and its empty session are removed.
        cleanup(&f.db, RetentionPolicy::default()).await.unwrap();
        assert!(stored(&f.db, &old.id).await.is_empty());
        assert_eq!(stored(&f.db, &new.id).await.len(), 2);
        assert_eq!(rows(&f.db).await, (2, 2, 1));

        // By count: the oldest beyond the limit.
        let policy = RetentionPolicy {
            max_messages: 1,
            ..RetentionPolicy::default()
        };
        cleanup(&f.db, policy).await.unwrap();
        assert_eq!(stored(&f.db, &new.id).await.len(), 1);
    }

    fn rules(patterns: &[&str], paths: &[&str]) -> MaskingRules {
        let owned = |list: &[&str]| list.iter().map(|&s| s.to_owned()).collect();
        MaskingRules {
            patterns: owned(patterns),
            paths: owned(paths),
        }
    }

    fn hits(checks: &[RuleCheck]) -> Vec<u32> {
        checks.iter().map(|check| check.hits).collect()
    }

    impl Fixture {
        /// The exported file under `rules`, parsed.
        async fn export_with(&self, rules: &MaskingRules) -> (String, Value) {
            let path = self.directory.path().join("session.json");
            export(&self.db, &self.store, "sess", None, &path, rules)
                .await
                .unwrap();
            let text = std::fs::read_to_string(path).unwrap();
            let file = serde_json::from_str(&text).unwrap();
            (text, file)
        }

        async fn preview_with(&self, rules: &MaskingRules) -> SessionExportPreview {
            preview(&self.db, &self.store, "sess", rules).await.unwrap()
        }
    }

    #[tokio::test]
    async fn patterns_are_masked_in_arguments_and_results_only() {
        let f = fixture().await;
        f.record(
            "out",
            &json!({"method": "tools/call", "params": {"name": "find-acme",
                "arguments": {"who": "acme and acme", "acme": 1, "port": 8443}}}),
        )
        .await;
        f.record(
            "in",
            &json!({"result": {"content": [{"type": "text", "text": "{\"host\":\"db.acme\"}"}]}}),
        )
        .await;
        let rules = rules(&["acme", "^8443$", ""], &[]);

        let preview = f.preview_with(&rules).await;
        let (_, file) = f.export_with(&rules).await;

        assert_eq!(hits(&preview.patterns), [4, 1, 0]);
        let request = &file["messages"][0]["message"]["params"];
        assert_eq!(request["name"], "find-acme");
        assert_eq!(
            request["arguments"],
            json!({"who": format!("{MASK} and {MASK}"), MASK: 1, "port": MASK})
        );
        assert_eq!(
            file["messages"][1]["message"]["result"]["content"][0]["text"],
            format!("{{\"host\":\"db.{MASK}\"}}")
        );
        assert!(preview.sample.unwrap().contains(MASK));
    }

    #[tokio::test]
    async fn a_pattern_does_not_hide_from_another_what_it_looks_for() {
        let f = fixture().await;
        f.record("in", &json!({"result": "Acme Corp", "id": 1}))
            .await;

        let (_, file) = f
            .export_with(&rules(&["Acme", "Acme Corp", "x*"], &[]))
            .await;

        assert_eq!(file["messages"][0]["message"]["result"], MASK);
    }

    #[tokio::test]
    async fn paths_apply_to_the_arguments_of_a_request() {
        let f = fixture().await;
        f.record(
            "out",
            &json!({"method": "tools/call", "params": {"name": "n", "arguments":
                {"customers": [{"name": "Ada", "id": 1}, {"name": "Bo"}], "a/b~c": "x", "kept": "k"}}}),
        )
        .await;
        let rules = rules(
            &[],
            &[
                "/customers/*/name",
                "/a~1b~0c",
                "/customers/01",
                "/no/such",
                "/name",
            ],
        );

        let preview = f.preview_with(&rules).await;
        let (_, file) = f.export_with(&rules).await;

        assert_eq!(hits(&preview.paths), [2, 1, 0, 0, 0]);
        let params = &file["messages"][0]["message"]["params"];
        assert_eq!(params["name"], "n");
        assert_eq!(
            params["arguments"],
            json!({"customers": [{"name": MASK, "id": 1}, {"name": MASK}], "a/b~c": MASK, "kept": "k"})
        );
    }

    #[tokio::test]
    async fn paths_apply_to_the_result_of_a_response_also_in_a_batch() {
        let f = fixture().await;
        f.record(
            "in",
            &json!([{"id": 1, "result": {"rows": [1, 2], "one": {"a": true}}},
                    {"id": 2, "error": {"message": "rows"}}]),
        )
        .await;

        let (_, file) = f.export_with(&rules(&[], &["/rows/1", "/*/a"])).await;

        let message = &file["messages"][0]["message"];
        assert_eq!(
            message[0]["result"],
            json!({"rows": [1, MASK], "one": {"a": MASK}})
        );
        assert_eq!(message[1]["error"]["message"], "rows");
    }

    #[tokio::test]
    async fn what_the_header_repeats_of_the_messages_is_masked_too() {
        let f = fixture().await;
        f.record(
            "in",
            &json!({"id": 1, "result": {"serverInfo": {"name": "internal-host", "title": "secret place"}}}),
        )
        .await;

        let (text, file) = f
            .export_with(&rules(
                &["internal-host", "Weather"],
                &["/serverInfo/title"],
            ))
            .await;

        assert!(!text.contains("internal-host"), "{text}");
        assert!(!text.contains("secret place"), "{text}");
        assert_eq!(file["server"]["name"], MASK);
    }

    #[tokio::test]
    async fn paths_apply_to_the_server_info_of_meta_in_the_header() {
        let f = fixture().await;
        f.record(
            "in",
            &json!({"id": 1, "result": {"_meta": {SERVER_INFO_META:
                {"name": "n", "title": "secret place"}}}}),
        )
        .await;

        for path in [
            "/_meta/io.modelcontextprotocol~1serverInfo/title",
            "/*/*/title",
            "/serverInfo/title",
        ] {
            let (_, file) = f.export_with(&rules(&[], &[path])).await;

            assert_eq!(file["server"]["info"]["title"], MASK, "{path}");
            assert_eq!(file["server"]["info"]["name"], "n", "{path}");
        }
        for path in ["/_meta", "/*"] {
            let (text, file) = f.export_with(&rules(&[], &[path])).await;
            let preview = f.preview_with(&rules(&[], &[path])).await;

            assert!(!text.contains("secret place"), "{path}: {text}");
            assert_eq!(file["server"]["info"], MASK, "{path}");
            assert_eq!(hits(&preview.paths), [2], "{path}");
        }
    }

    #[tokio::test]
    async fn paths_do_not_apply_to_a_server_info_that_is_not_there() {
        let f = fixture().await;
        f.record("in", &json!({"id": 1, "result": {}})).await;
        let rules = rules(&[], &["/*", "/serverInfo"]);

        let preview = f.preview_with(&rules).await;
        let (_, file) = f.export_with(&rules).await;

        assert_eq!(hits(&preview.paths), [0, 0]);
        assert_eq!(file["server"]["info"], Value::Null);
    }

    #[tokio::test]
    async fn an_invalid_rule_is_named_at_its_place_and_stops_the_export() {
        let f = fixture().await;
        f.record("in", &json!({"id": 1, "result": "acme"})).await;
        let invalid = rules(
            &["acme", "(", "(a)\\1", "a{1000}{1000}{1000}"],
            &["no-slash", "/a~2", "/ok"],
        );
        let path = f.directory.path().join("session.json");

        let preview = f.preview_with(&invalid).await;
        let error = export(&f.db, &f.store, "sess", None, &path, &invalid)
            .await
            .unwrap_err()
            .to_string();

        let failed = |checks: &[RuleCheck]| -> Vec<bool> {
            checks.iter().map(|check| check.error.is_some()).collect()
        };
        assert_eq!(failed(&preview.patterns), [false, true, true, true]);
        assert_eq!(failed(&preview.paths), [true, true, false]);
        assert_eq!(hits(&preview.patterns), [1, 0, 0, 0]);
        assert!(error.contains("the pattern \"(\""), "{error}");
        assert!(!path.exists());
        assert_eq!(
            remembered_rules(&f.db).await.unwrap(),
            MaskingRules::default()
        );
    }

    #[tokio::test]
    async fn the_rules_are_remembered_and_not_written_into_the_file() {
        let f = fixture().await;
        f.record("in", &json!({"id": 1, "result": {"a": "customer-77"}}))
            .await;
        assert_eq!(
            remembered_rules(&f.db).await.unwrap(),
            MaskingRules::default()
        );

        let (text, _) = f
            .export_with(&rules(&["customer-[0-9]+", ""], &["/never-there", ""]))
            .await;

        assert_eq!(
            remembered_rules(&f.db).await.unwrap(),
            rules(&["customer-[0-9]+"], &["/never-there"])
        );
        assert!(!text.contains("customer-"), "{text}");
        assert!(!text.contains("never-there"), "{text}");

        f.export_with(&MaskingRules::default()).await;
        assert_eq!(
            remembered_rules(&f.db).await.unwrap(),
            MaskingRules::default()
        );
    }

    #[tokio::test]
    async fn the_masking_of_secrets_stays_whatever_the_rules_are() {
        let f = fixture().await;
        f.record(
            "in",
            &json!({"id": 1, "result": {"text": "key s3cr3t-env-value", "password": "hunter22"}}),
        )
        .await;

        // The first one would cut the secret apart if it came before the masking of secrets.
        for rules in [
            MaskingRules::default(),
            rules(&["env"], &[]),
            rules(&["nothing"], &[]),
        ] {
            let (text, _) = f.export_with(&rules).await;
            let preview = f.preview_with(&rules).await;

            assert!(!text.contains("s3cr3t"), "{text}");
            assert!(!text.contains("hunter22"), "{text}");
            assert_eq!(preview.masked.secrets, 1);
            assert_eq!(preview.masked.named_values, 1);
        }
    }

    #[tokio::test]
    async fn a_long_sample_is_cut_off_and_a_session_without_values_has_none() {
        let f = fixture().await;
        f.record("out", &json!({"method": "ping"})).await;
        assert_eq!(f.preview_with(&MaskingRules::default()).await.sample, None);

        f.record("in", &json!({"id": 1, "result": "ä".repeat(SAMPLE_CHARS)}))
            .await;
        let sample = f
            .preview_with(&MaskingRules::default())
            .await
            .sample
            .unwrap();

        assert_eq!(sample.chars().count(), SAMPLE_CHARS + 2);
        assert!(sample.ends_with('…'));
    }
}
