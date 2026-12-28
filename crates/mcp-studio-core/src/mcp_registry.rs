//! A read-only client of the MCP Registry (API v0.1), for the **Browse registry** page.
//!
//! It only runs when the user opens that page, and asks the official registry unless the user stored
//! another address ([`save_address`]). One request has a timeout and a largest size.
//! Entries are read tolerantly, because the registry is a preview: unknown fields are ignored, a
//! field of another type counts as absent and an entry without a name is left out. Icons are never
//! read. (`registry.rs` is something else: the servers of the user.)
//!
//! A package that `npx`, `uvx` or `docker` can start and a remote over Streamable HTTP come with a
//! [`McpRegistryDraft`], the content of the server form. Its texts are foreign and become a command,
//! or an address and headers, so everything MCP Studio would read as more than text
//! (`{{variable}}`, `keyring:`) turns **Add** off instead.

use std::{collections::BTreeMap, time::Duration};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;
use thiserror::Error;
use url::Url;

use crate::{
    client_import::SSE_UNSUPPORTED,
    db::{DbError, DbResult},
    http_proxy::is_loopback,
    registry::{ServerInput, TransportKind},
    secrets::REFERENCE_PREFIX,
    settings::Settings,
};

/// The setting that holds the address of another registry; empty or absent for the official one.
const ADDRESS_KEY: &str = "mcp_registry.address";
/// The official registry.
pub const BASE_URL: &str = "https://registry.modelcontextprotocol.io";
/// Servers asked for per page.
const PAGE_SIZE: &str = "50";
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BYTES: usize = 10 * 1024 * 1024;
/// Why a remote with another address cannot be added.
const NOT_HTTPS: &str = "the address is neither https nor http to this computer";
const OFFICIAL_META: &str = "io.modelcontextprotocol.registry/official";

/// Why a page could not be read. The text completes "The registry could not be read: …".
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum McpRegistryError {
    #[error("no connection")]
    Connection,
    #[error("no answer within {0} seconds")]
    Timeout(u64),
    #[error("it answered HTTP {0}")]
    Status(u16),
    #[error("the answer is not valid JSON")]
    NotJson,
    #[error("the answer is not a list of servers")]
    NotAList,
    #[error("the answer is larger than {} MB", MAX_BYTES / 1024 / 1024)]
    TooLarge,
}

/// Why an address is not saved. The texts do not repeat the address, which may hold a password.
#[derive(Debug, Error)]
pub enum McpRegistryAddressError {
    #[error("Enter an http or https address, for example {BASE_URL}.")]
    NotHttp,
    #[error("The address must not hold a user name or a password.")]
    UserInfo,
    #[error("The address must not hold a query (?) or a fragment (#).")]
    QueryOrFragment,
    #[error(transparent)]
    Db(#[from] DbError),
}

/// The address of a registry as it is stored: `http` or `https` without user name, password, query
/// or fragment. A path is kept, a slash at the end is dropped.
pub fn check_address(address: &str) -> Result<String, McpRegistryAddressError> {
    let url = Url::parse(address.trim()).map_err(|_| McpRegistryAddressError::NotHttp)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(McpRegistryAddressError::NotHttp);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(McpRegistryAddressError::UserInfo);
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(McpRegistryAddressError::QueryOrFragment);
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

/// The registry to ask: the stored one, else the official one.
pub async fn load_address(settings: &Settings) -> DbResult<String> {
    Ok(settings
        .get(ADDRESS_KEY)
        .await?
        .filter(|address| !address.is_empty())
        .unwrap_or_else(|| BASE_URL.to_owned()))
}

/// Stores another registry after [`check_address`]; an empty address brings the official one back.
/// Returns the registry that is asked from now on. Sends no request.
pub async fn save_address(
    settings: &Settings,
    address: &str,
) -> Result<String, McpRegistryAddressError> {
    let stored = if address.trim().is_empty() {
        String::new()
    } else {
        check_address(address)?
    };
    settings.set(ADDRESS_KEY, &stored).await?;
    Ok(load_address(settings).await?)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct McpRegistryPage {
    pub servers: Vec<McpRegistryServer>,
    /// Asks for the next page, with the same search. `None` after the last one.
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct McpRegistryServer {
    pub name: String,
    pub title: Option<String>,
    pub description: String,
    pub version: String,
    pub packages: Vec<McpRegistryPackage>,
    pub remotes: Vec<McpRegistryRemote>,
    pub repository_url: Option<String>,
    pub deprecated: bool,
    pub status_message: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct McpRegistryPackage {
    /// For example `npm`, `pypi` or `oci`.
    pub registry_type: String,
    pub identifier: String,
    pub version: Option<String>,
    /// For example `stdio` or `streamable-http`.
    pub transport: Option<String>,
    /// What **Add** puts into the server form; `None` when it is off.
    pub draft: Option<McpRegistryDraft>,
    /// Why **Add** is off.
    pub blocked: Option<String>,
}

/// A server that is not saved yet, made from a package or a remote. The user checks and completes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct McpRegistryDraft {
    pub input: ServerInput,
    /// The names in `input.env` whose values belong in the keyring.
    pub secret_env: Vec<String>,
    /// The names in `input.headers` whose values belong in the keyring.
    pub secret_headers: Vec<String>,
    /// Each is `<name>` in `input.args`.
    pub missing_args: Vec<McpRegistryMissingArg>,
    /// Each is empty in `input.env`.
    pub missing_env: Vec<McpRegistryMissingEnv>,
    /// Each is `<name>` in `input.url`.
    pub missing_url: Vec<McpRegistryMissingArg>,
    /// Each is empty in `input.headers`.
    pub missing_headers: Vec<McpRegistryMissingHeader>,
}

/// A value of the arguments or the address that only the user can give.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct McpRegistryMissingArg {
    pub name: String,
    pub secret: bool,
}

/// An environment variable whose value only the user can give.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct McpRegistryMissingEnv {
    pub name: String,
    /// The form of the value when the entry fixes a part of it, for example `Bearer <token>`.
    pub pattern: Option<String>,
}

/// A header whose value only the user can give.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct McpRegistryMissingHeader {
    pub name: String,
    /// The form of the value when the entry fixes a part of it, for example `Bearer <token>`.
    pub pattern: Option<String>,
    /// Without it the header is not sent while it is empty.
    pub required: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct McpRegistryRemote {
    /// For example `streamable-http` or `sse`.
    pub transport: String,
    pub url: String,
    /// What **Add** puts into the server form; `None` when it is off.
    pub draft: Option<McpRegistryDraft>,
    /// Why **Add** is off.
    pub blocked: Option<String>,
}

/// Reads the pages of one registry.
pub struct McpRegistryClient {
    client: reqwest::Client,
    base: String,
    timeout: Duration,
}

impl Default for McpRegistryClient {
    fn default() -> Self {
        Self::new(BASE_URL)
    }
}

impl McpRegistryClient {
    pub fn new(base: &str) -> Self {
        Self::with_timeout(base, TIMEOUT)
    }

    /// Like [`Self::new`] with another time limit, for tests.
    pub fn with_timeout(base: &str, timeout: Duration) -> Self {
        Self {
            client: reqwest::Client::new(),
            base: base.trim_end_matches('/').to_owned(),
            timeout,
        }
    }

    /// One page of the latest version of each server whose name matches `search`.
    pub async fn list(
        &self,
        search: Option<&str>,
        cursor: Option<&str>,
    ) -> Result<McpRegistryPage, McpRegistryError> {
        let mut url = Url::parse(&format!("{}/v0.1/servers", self.base))
            .map_err(|_| McpRegistryError::Connection)?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("version", "latest");
            query.append_pair("limit", PAGE_SIZE);
            if let Some(search) = search.filter(|s| !s.is_empty()) {
                query.append_pair("search", search);
            }
            if let Some(cursor) = cursor.filter(|c| !c.is_empty()) {
                query.append_pair("cursor", cursor);
            }
        }
        parse_page(&self.fetch(url).await?)
    }

    async fn fetch(&self, url: Url) -> Result<Vec<u8>, McpRegistryError> {
        let transport = |error: reqwest::Error| {
            if error.is_timeout() {
                McpRegistryError::Timeout(self.timeout.as_secs())
            } else {
                McpRegistryError::Connection
            }
        };
        // The timeout of a request covers reading the body too.
        let mut response = self
            .client
            .get(url)
            .timeout(self.timeout)
            .header(http::header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(transport)?;
        if !response.status().is_success() {
            return Err(McpRegistryError::Status(response.status().as_u16()));
        }
        if response
            .content_length()
            .is_some_and(|length| length > MAX_BYTES as u64)
        {
            return Err(McpRegistryError::TooLarge);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(transport)? {
            if body.len() + chunk.len() > MAX_BYTES {
                return Err(McpRegistryError::TooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }
}

/// The address of a repository, if it may be opened in the browser: only `https`.
pub fn https_link(link: &str) -> Result<Url, String> {
    match Url::parse(link) {
        Ok(url) if url.scheme() == "https" => Ok(url),
        _ => Err("only https addresses are opened".into()),
    }
}

fn parse_page(body: &[u8]) -> Result<McpRegistryPage, McpRegistryError> {
    let value: Value = serde_json::from_slice(body).map_err(|_| McpRegistryError::NotJson)?;
    let servers = match value.get("servers") {
        Some(Value::Array(entries)) => entries.iter().filter_map(parse_server).collect(),
        Some(Value::Null) => Vec::new(),
        _ => return Err(McpRegistryError::NotAList),
    };
    Ok(McpRegistryPage {
        servers,
        next_cursor: value
            .get("metadata")
            .and_then(|metadata| text(metadata, "nextCursor")),
    })
}

/// A non-empty string field.
fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// The entries of a list field; none when it is absent or not a list.
fn items<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn parse_server(entry: &Value) -> Option<McpRegistryServer> {
    let server = entry.get("server")?;
    let meta = entry.get("_meta").and_then(|meta| meta.get(OFFICIAL_META));
    let deprecated = meta.and_then(|m| text(m, "status")).as_deref() == Some("deprecated");
    Some(McpRegistryServer {
        name: text(server, "name")?,
        title: text(server, "title"),
        description: text(server, "description").unwrap_or_default(),
        version: text(server, "version").unwrap_or_default(),
        packages: items(server, "packages")
            .filter_map(|package| {
                let (draft, blocked) = offer(package_draft(server, package));
                Some(McpRegistryPackage {
                    registry_type: text(package, "registryType").unwrap_or_default(),
                    identifier: text(package, "identifier")?,
                    version: text(package, "version"),
                    transport: package.get("transport").and_then(|t| text(t, "type")),
                    draft,
                    blocked,
                })
            })
            .collect(),
        remotes: items(server, "remotes")
            .filter_map(|remote| {
                let url = text(remote, "url")?;
                let (draft, blocked) = offer(remote_draft(server, remote, &url));
                Some(McpRegistryRemote {
                    transport: text(remote, "type").unwrap_or_default(),
                    url,
                    draft,
                    blocked,
                })
            })
            .collect(),
        repository_url: server.get("repository").and_then(|r| text(r, "url")),
        deprecated,
        status_message: meta.and_then(|m| text(m, "statusMessage")),
    })
}

/// The two fields of an entry that say whether **Add** is on.
fn offer(draft: Result<McpRegistryDraft, String>) -> (Option<McpRegistryDraft>, Option<String>) {
    match draft {
        Ok(draft) => (Some(draft), None),
        Err(reason) => (None, Some(reason)),
    }
}

/// The program that starts a type of package, and what it may fetch.
struct Runner {
    command: &'static str,
    /// The arguments before those of the entry.
    args: &'static [&'static str],
    /// Arguments an entry may repeat; they are left out.
    given: &'static [&'static str],
    /// The registry the program fetches from by itself.
    registry: &'static str,
}

fn runner(registry_type: &str) -> Option<Runner> {
    match registry_type {
        "npm" => Some(Runner {
            command: "npx",
            args: &["-y"],
            given: &["-y", "--yes"],
            registry: "https://registry.npmjs.org",
        }),
        "pypi" => Some(Runner {
            command: "uvx",
            args: &[],
            given: &[],
            registry: "https://pypi.org",
        }),
        "oci" => Some(Runner {
            command: "docker",
            args: &["run", "-i", "--rm"],
            given: &["-i", "--rm"],
            registry: "https://docker.io",
        }),
        _ => None,
    }
}

/// The server form for one package of an entry, or why it cannot be added.
fn package_draft(server: &Value, package: &Value) -> Result<McpRegistryDraft, String> {
    let registry_type = text(package, "registryType").unwrap_or_default();
    let runner = runner(&registry_type).ok_or("only npm, PyPI and OCI packages can be added")?;
    if package.pointer("/transport/type").and_then(Value::as_str) != Some("stdio") {
        return Err("only packages with the transport stdio can be added".into());
    }
    // A field that is there but unreadable must not pass for an absent one here.
    if let Some(base) = given(package, "registryBaseUrl") {
        let public = base.as_str().is_some_and(|url| {
            url.trim_end_matches('/')
                .eq_ignore_ascii_case(runner.registry)
        });
        if !public {
            return Err(format!(
                "the package is in another registry than {}, which {} would not ask",
                runner.registry, runner.command
            ));
        }
    }
    if given(package, "fileSha256").is_some() {
        return Err(format!(
            "the entry has a checksum (fileSha256) that {} cannot check",
            runner.command
        ));
    }
    let target = target(&registry_type, package)?;

    let mut missing_args = Vec::new();
    let mut args: Vec<String> = runner.args.iter().map(|&arg| arg.to_owned()).collect();
    let env = environment(package)?;
    if registry_type == "oci" {
        for name in env.values.keys() {
            args.extend(["-e".to_owned(), name.clone()]);
        }
    }
    let mut runtime = arguments(package, "runtimeArguments", &mut missing_args)?;
    if registry_type == "oci" && runtime.first().is_some_and(|arg| arg == &["run"]) {
        // `docker run run <image>` would start an image named "run".
        runtime.remove(0);
    }
    runtime.retain(|arg| !runner.given.contains(&arg[0].as_str()));
    args.extend(runtime.into_iter().flatten());
    args.push(target);
    args.extend(
        arguments(package, "packageArguments", &mut missing_args)?
            .into_iter()
            .flatten(),
    );

    let name = server_name(server);
    for text in args.iter().chain(env.values.keys()).chain([&name]) {
        check_text(text)?;
    }
    for value in env.values.values() {
        check_value(value)?;
    }
    Ok(McpRegistryDraft {
        input: ServerInput {
            command: Some(runner.command.into()),
            args,
            env: env.values,
            ..blank(name, TransportKind::Stdio)
        },
        secret_env: env.secret,
        secret_headers: Vec::new(),
        missing_args,
        missing_env: env.missing,
        missing_url: Vec::new(),
        missing_headers: Vec::new(),
    })
}

/// The server form for one remote of an entry, or why it cannot be added.
fn remote_draft(server: &Value, remote: &Value, url: &str) -> Result<McpRegistryDraft, String> {
    match remote.get("type").and_then(Value::as_str) {
        Some("streamable-http") => {}
        Some("sse") => return Err(SSE_UNSUPPORTED.into()),
        _ => return Err("only remotes with the transport streamable-http can be added".into()),
    }
    let address = expand(url, remote.get("variables"), Undeclared::Open)?;
    check_text(&address.text)?;
    check_remote_address(&address)?;
    let mut missing_url: Vec<McpRegistryMissingArg> = Vec::new();
    for new in address.missing {
        if !missing_url.contains(&new) {
            missing_url.push(new);
        }
    }
    let headers = headers(remote)?;
    let name = server_name(server);
    check_text(&name)?;
    Ok(McpRegistryDraft {
        input: ServerInput {
            url: Some(address.text),
            headers: headers.values,
            ..blank(name, TransportKind::Http)
        },
        secret_env: Vec::new(),
        secret_headers: headers.secret,
        missing_args: Vec::new(),
        missing_env: Vec::new(),
        missing_url,
        missing_headers: headers.missing,
    })
}

/// A server with nothing but a name and a transport.
fn blank(name: String, transport: TransportKind) -> ServerInput {
    ServerInput {
        name,
        transport,
        command: None,
        args: Vec::new(),
        env: BTreeMap::new(),
        cwd: None,
        url: None,
        headers: BTreeMap::new(),
        tags: Vec::new(),
        oauth: false,
        oauth_client_id: None,
        oauth_scopes: None,
        oauth_callback_port: None,
        azure_credentials: false,
        roots: Vec::new(),
        protocol_version: None,
    }
}

/// Lets an address through that is `https`, or `http` to this computer, whatever the user enters
/// for its missing values.
fn check_remote_address(address: &Resolved) -> Result<(), String> {
    // `<name>` is no part of a valid host or port, so a number stands in for it.
    let with = |number: &str| {
        let filled = address.missing.iter().fold(address.text.clone(), |url, m| {
            url.replace(&format!("<{}>", m.name), number)
        });
        Url::parse(&filled).ok()
    };
    let (Some(one), Some(two)) = (with("1"), with("2")) else {
        return Err(NOT_HTTPS.into());
    };
    if !one.username().is_empty() || one.password().is_some() {
        return Err("the address holds a user name or a password".into());
    }
    // A host that depends on a missing value may become any host.
    let local = one.host() == two.host() && one.host_str().is_some_and(is_loopback);
    match one.scheme() {
        "https" => Ok(()),
        "http" if local => Ok(()),
        _ => Err(NOT_HTTPS.into()),
    }
}

/// A field that is there at all, of whatever type.
fn given<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value
        .get(key)
        .filter(|field| !field.is_null() && field.as_str() != Some(""))
}

/// The title, else the last part of the registry name.
fn server_name(server: &Value) -> String {
    let title = text(server, "title").unwrap_or_default();
    if !title.trim().is_empty() {
        return title.trim().to_owned();
    }
    let name = text(server, "name").unwrap_or_default();
    match name.rsplit('/').next() {
        Some(last) if !last.is_empty() => last.to_owned(),
        _ => name,
    }
}

/// What the program is told to start: `<identifier>@<version>`, or the reference of an image.
fn target(registry_type: &str, package: &Value) -> Result<String, String> {
    let identifier = text(package, "identifier").unwrap_or_default();
    let version = text(package, "version").unwrap_or_default();
    for text in [&identifier, &version] {
        if text.starts_with('-') || text.contains(char::is_whitespace) {
            return Err(
                "the identifier or the version starts with \"-\" or holds white space".into(),
            );
        }
    }
    if registry_type == "oci" {
        return Ok(identifier);
    }
    // `npx` and `uvx` also take addresses, paths, repositories and aliases: not from the registry.
    let plain = |text: &str, more: &str| {
        text.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c) || more.contains(c))
    };
    let name = match identifier.strip_prefix('@').and_then(|n| n.split_once('/')) {
        Some((scope, name)) if registry_type == "npm" && plain(scope, "~") => name,
        _ => &identifier,
    };
    if name.is_empty() || name.starts_with('.') || !plain(name, "~") || !plain(&version, "+!") {
        return Err("the identifier or the version is not one of the public registry".into());
    }
    Ok(if version.is_empty() {
        identifier
    } else {
        format!("{identifier}@{version}")
    })
}

/// Refuses a text the form or the start of the server would read as more than text.
fn check_text(text: &str) -> Result<(), String> {
    if text.contains("{{") {
        return Err(
            "a text holds \"{{\", which MCP Studio would replace with one of your variables".into(),
        );
    }
    if text.contains(char::is_control) {
        return Err("a text holds a control character that the form would not show".into());
    }
    Ok(())
}

/// Refuses a value that would be read as a reference to a stored secret, and what [`check_text`] does.
fn check_value(value: &str) -> Result<(), String> {
    if value.starts_with(REFERENCE_PREFIX) {
        return Err(format!(
            "a value starts with {REFERENCE_PREFIX}, which would read a secret of your keyring"
        ));
    }
    check_text(value)
}

/// What a `{name}` without an entry in `variables` is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Undeclared {
    /// Text, for example in an argument that is JSON.
    Text,
    /// A value the user has to give. Entries of remotes often leave the declaration out.
    Open,
}

/// The value of an argument, an environment variable, a header or an address.
#[derive(Default)]
struct Resolved {
    /// Holds `<name>` for each missing value.
    text: String,
    missing: Vec<McpRegistryMissingArg>,
    /// The entry fixes the text around the missing values.
    fixed: bool,
    /// The input or a variable in it is a secret.
    secret: bool,
    /// The input or a missing variable in it is required.
    needed: bool,
}

fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool) == Some(true)
}

/// Resolves an input as `server.json` describes: its `value` with the `variables` in it, else its
/// `default`, else `<label>` as a missing value.
fn read_input(input: &Value, label: &str, undeclared: Undeclared) -> Result<Resolved, String> {
    let secret = flag(input, "isSecret");
    let mut resolved = if let Some(template) = text(input, "value") {
        expand(&template, input.get("variables"), undeclared)?
    } else if let Some(default) = text(input, "default") {
        Resolved {
            text: default,
            ..Resolved::default()
        }
    } else {
        Resolved {
            text: format!("<{label}>"),
            missing: vec![McpRegistryMissingArg {
                name: label.to_owned(),
                secret,
            }],
            ..Resolved::default()
        }
    };
    resolved.secret |= secret;
    resolved.needed |= flag(input, "isRequired");
    for missing in &mut resolved.missing {
        missing.secret |= secret;
    }
    Ok(resolved)
}

/// Like [`read_input`]; `None` leaves the input out: it is optional and has no value.
fn resolve(input: &Value, label: &str) -> Result<Option<Resolved>, String> {
    let resolved = read_input(input, label, Undeclared::Text)?;
    Ok((resolved.missing.is_empty() || resolved.needed).then_some(resolved))
}

/// Puts the value or the default of each `{name}` into a text, or `<name>` when it has none.
fn expand(
    template: &str,
    variables: Option<&Value>,
    undeclared: Undeclared,
) -> Result<Resolved, String> {
    check_text(template)?;
    let is_name = |name: &str| {
        !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
    };
    let mut resolved = Resolved {
        fixed: true,
        ..Resolved::default()
    };
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('{') {
        resolved.text.push_str(before);
        let variable = after.split_once('}').and_then(|(name, tail)| {
            let declared = variables.and_then(|variables| variables.get(name));
            let open = undeclared == Undeclared::Open && is_name(name);
            Some((name, declared.or(open.then_some(&Value::Null))?, tail))
        });
        let Some((name, variable, tail)) = variable else {
            resolved.text.push('{');
            rest = after;
            continue;
        };
        let secret = flag(variable, "isSecret");
        resolved.secret |= secret;
        if let Some(value) = text(variable, "value").or_else(|| text(variable, "default")) {
            resolved.text.push_str(&value);
        } else {
            resolved.needed |= flag(variable, "isRequired");
            resolved.text.push_str(&format!("<{name}>"));
            resolved.missing.push(McpRegistryMissingArg {
                name: name.to_owned(),
                secret,
            });
        }
        rest = tail;
    }
    resolved.text.push_str(rest);
    Ok(resolved)
}

/// The arguments of one list: a named one is its name and its value, a positional one its value.
fn arguments(
    package: &Value,
    key: &str,
    missing: &mut Vec<McpRegistryMissingArg>,
) -> Result<Vec<Vec<String>>, String> {
    let mut arguments = Vec::new();
    for argument in items(package, key) {
        let name = match argument.get("type").and_then(Value::as_str) {
            Some("positional") => None,
            Some("named") => Some(text(argument, "name").ok_or("an argument has no name")?),
            _ => return Err("an argument is neither named nor positional".into()),
        };
        let label = match &name {
            Some(name) => name.trim_start_matches('-').to_owned(),
            None => text(argument, "valueHint").unwrap_or_default(),
        };
        let label = if label.is_empty() { "value" } else { &label };
        let Some(resolved) = resolve(argument, label)? else {
            continue;
        };
        for new in resolved.missing {
            match missing.iter_mut().find(|known| known.name == new.name) {
                Some(known) => known.secret |= new.secret,
                None => missing.push(new),
            }
        }
        arguments.push(name.into_iter().chain([resolved.text]).collect());
    }
    Ok(arguments)
}

#[derive(Default)]
struct Environment {
    values: BTreeMap<String, String>,
    secret: Vec<String>,
    missing: Vec<McpRegistryMissingEnv>,
}

fn environment(package: &Value) -> Result<Environment, String> {
    let mut env = Environment::default();
    for variable in items(package, "environmentVariables") {
        let name = text(variable, "name")
            .filter(|name| !name.contains(|c: char| c.is_whitespace() || c == '='))
            .ok_or("an environment variable has no usable name")?;
        let Some(resolved) = resolve(variable, &name)? else {
            continue;
        };
        if env.values.contains_key(&name) {
            continue;
        }
        if resolved.secret {
            env.secret.push(name.clone());
        }
        let value = if resolved.missing.is_empty() {
            resolved.text
        } else {
            env.missing.push(McpRegistryMissingEnv {
                name: name.clone(),
                pattern: resolved.fixed.then_some(resolved.text),
            });
            String::new()
        };
        env.values.insert(name, value);
    }
    Ok(env)
}

#[derive(Default)]
struct Headers {
    values: BTreeMap<String, String>,
    secret: Vec<String>,
    missing: Vec<McpRegistryMissingHeader>,
}

/// The headers of a remote. Unlike an environment variable, an optional one without a value stays:
/// the form shows what the server takes.
fn headers(remote: &Value) -> Result<Headers, String> {
    let mut headers = Headers::default();
    for header in items(remote, "headers") {
        let name = text(header, "name")
            .filter(|name| http::HeaderName::from_bytes(name.as_bytes()).is_ok())
            .ok_or("a header has no usable name")?;
        let resolved = read_input(header, &name, Undeclared::Open)?;
        check_value(&resolved.text)?;
        if headers.values.keys().any(|k| k.eq_ignore_ascii_case(&name)) {
            continue;
        }
        if resolved.secret {
            headers.secret.push(name.clone());
        }
        let value = if resolved.missing.is_empty() {
            resolved.text
        } else {
            headers.missing.push(McpRegistryMissingHeader {
                name: name.clone(),
                pattern: resolved.fixed.then_some(resolved.text),
                required: resolved.needed,
            });
            String::new()
        };
        headers.values.insert(name, value);
    }
    Ok(headers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The first package of an entry, read like an answer of the registry.
    fn package_of(server: &Value) -> McpRegistryPackage {
        let body = json!({ "servers": [{ "server": server }] }).to_string();
        let mut page = parse_page(body.as_bytes()).unwrap();
        page.servers.remove(0).packages.remove(0)
    }

    /// A package of an entry with nothing but `fields` beside a transport `stdio`.
    fn package(fields: Value) -> McpRegistryPackage {
        let mut package = json!({ "transport": { "type": "stdio" } });
        package
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        package_of(&json!({ "name": "io.github.acme/weather", "packages": [package] }))
    }

    fn npm(fields: Value) -> McpRegistryPackage {
        let mut all =
            json!({ "registryType": "npm", "identifier": "@acme/weather", "version": "1.0.0" });
        all.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        package(all)
    }

    fn added(package: McpRegistryPackage) -> McpRegistryDraft {
        assert_eq!(package.blocked, None);
        package.draft.expect("a draft")
    }

    /// The command line, one argument per word.
    fn line(draft: &McpRegistryDraft) -> String {
        let command = draft.input.command.clone().unwrap();
        std::iter::once(command)
            .chain(draft.input.args.iter().cloned())
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn env(draft: &McpRegistryDraft) -> Vec<(&str, &str)> {
        let pairs = draft.input.env.iter();
        pairs.map(|(k, v)| (k.as_str(), v.as_str())).collect()
    }

    fn missing(draft: &McpRegistryDraft) -> Vec<&str> {
        let names = draft.missing_args.iter();
        names.map(|missing| missing.name.as_str()).collect()
    }

    /// The packages of the examples in `generic-server-json.md` of the registry.
    #[test]
    fn the_examples_of_the_documentation_become_commands() {
        let table = [
            (
                json!({ "registryType": "npm", "registryBaseUrl": "https://registry.npmjs.org",
                    "identifier": "@modelcontextprotocol/server-brave-search", "version": "1.0.2",
                    "environmentVariables": [
                        { "name": "BRAVE_API_KEY", "isRequired": true, "isSecret": true }] }),
                "npx -y @modelcontextprotocol/server-brave-search@1.0.2",
                vec![],
                vec![("BRAVE_API_KEY", "")],
            ),
            (
                json!({ "registryType": "npm", "registryBaseUrl": "https://registry.npmjs.org",
                    "identifier": "@modelcontextprotocol/server-filesystem", "version": "1.0.2",
                    "packageArguments": [
                        { "type": "positional", "valueHint": "target_dir", "isRequired": true,
                          "default": "/Users/username/Desktop", "isRepeated": true }],
                    "environmentVariables": [{ "name": "LOG_LEVEL", "default": "info" }] }),
                "npx -y @modelcontextprotocol/server-filesystem@1.0.2 /Users/username/Desktop",
                vec![],
                vec![("LOG_LEVEL", "info")],
            ),
            (
                json!({ "registryType": "oci", "identifier": "docker.io/mcp/filesystem:1.0.2",
                    "runtimeArguments": [
                        { "type": "named", "name": "--mount", "isRequired": true, "isRepeated": true,
                          "value": "type=bind,src={source_path},dst={target_path}",
                          "variables": {
                              "source_path": { "format": "filepath", "isRequired": true },
                              "target_path": { "isRequired": true, "default": "/project" } } }],
                    "packageArguments": [
                        { "type": "positional", "valueHint": "target_dir", "value": "/project" }],
                    "environmentVariables": [{ "name": "LOG_LEVEL", "default": "info" }] }),
                "docker run -i --rm -e LOG_LEVEL --mount type=bind,src=<source_path>,dst=/project \
                 docker.io/mcp/filesystem:1.0.2 /project",
                vec!["source_path"],
                vec![("LOG_LEVEL", "info")],
            ),
            (
                json!({ "registryType": "pypi", "registryBaseUrl": "https://pypi.org",
                    "identifier": "weather-mcp-server", "version": "0.5.0", "runtimeHint": "uvx",
                    "environmentVariables": [
                        { "name": "WEATHER_API_KEY", "isRequired": true, "isSecret": true },
                        { "name": "WEATHER_UNITS", "default": "celsius" }] }),
                "uvx weather-mcp-server@0.5.0",
                vec![],
                vec![("WEATHER_API_KEY", ""), ("WEATHER_UNITS", "celsius")],
            ),
            (
                json!({ "registryType": "oci",
                    "identifier": "docker.io/example/database-manager-mcp:3.1.0",
                    "runtimeArguments": [
                        { "type": "named", "name": "--network", "value": "host" },
                        { "type": "named", "name": "-e", "value": "DB_TYPE={db_type}",
                          "variables": { "db_type": { "isRequired": true,
                              "choices": ["postgres", "mysql"] } } }],
                    "packageArguments": [
                        { "type": "named", "name": "--host", "default": "localhost",
                          "isRequired": true },
                        { "type": "named", "name": "--port", "format": "number" },
                        { "type": "positional", "valueHint": "database_name", "isRequired": true }],
                    "environmentVariables": [
                        { "name": "DB_USERNAME", "isRequired": true },
                        { "name": "DB_PASSWORD", "isRequired": true, "isSecret": true },
                        { "name": "SSL_MODE", "default": "prefer" }] }),
                "docker run -i --rm -e DB_PASSWORD -e DB_USERNAME -e SSL_MODE --network host \
                 -e DB_TYPE=<db_type> docker.io/example/database-manager-mcp:3.1.0 \
                 --host localhost <database_name>",
                vec!["db_type", "database_name"],
                vec![
                    ("DB_PASSWORD", ""),
                    ("DB_USERNAME", ""),
                    ("SSL_MODE", "prefer"),
                ],
            ),
            (
                json!({ "registryType": "npm", "registryBaseUrl": "https://registry.npmjs.org",
                    "identifier": "snyk", "version": "1.1298.0",
                    "packageArguments": [
                        { "type": "positional", "value": "mcp" },
                        { "type": "named", "name": "-t", "default": "stdio" }] }),
                "npx -y snyk@1.1298.0 mcp -t stdio",
                vec![],
                vec![],
            ),
        ];
        for (fields, command, missing_args, variables) in table {
            let draft = added(package(fields));

            assert_eq!(line(&draft), command);
            assert_eq!(missing(&draft), missing_args, "{command}");
            assert_eq!(env(&draft), variables, "{command}");
        }
    }

    #[test]
    fn only_the_secret_variables_are_named_as_secrets() {
        let draft = added(npm(json!({ "environmentVariables": [
            { "name": "API_KEY", "isRequired": true, "isSecret": true },
            { "name": "AUTH", "isRequired": true, "value": "Bearer {token}",
              "variables": { "token": { "isSecret": true, "isRequired": true } } },
            { "name": "UNITS", "isRequired": true }] })));

        assert_eq!(draft.secret_env, ["API_KEY", "AUTH"]);
        let missing: Vec<_> = draft
            .missing_env
            .iter()
            .map(|m| (m.name.as_str(), m.pattern.as_deref()))
            .collect();
        assert_eq!(
            missing,
            [
                ("API_KEY", None),
                ("AUTH", Some("Bearer <token>")),
                ("UNITS", None)
            ]
        );
        assert_eq!(env(&draft), [("API_KEY", ""), ("AUTH", ""), ("UNITS", "")]);
    }

    #[test]
    fn values_defaults_and_variables_are_resolved() {
        let table = [
            // A fixed value wins over the default.
            (json!({ "value": "a", "default": "b" }), "a"),
            (
                json!({ "default": "{x}", "variables": { "x": { "default": "1" } } }),
                "{x}",
            ),
            (
                json!({ "value": "{x}-{y}", "variables": {
                "x": { "value": "1", "default": "2" }, "y": { "default": "3" } } }),
                "1-3",
            ),
            // Not in `variables`: stays as it is.
            (json!({ "value": "{x}/{y", "variables": {} }), "{x}/{y"),
            (json!({ "value": "{x}" }), "{x}"),
            // A value is not resolved again.
            (
                json!({ "value": "{x}", "variables": {
                "x": { "default": "{y}" }, "y": { "default": "1" } } }),
                "{y}",
            ),
            // Left out: optional, and no value or not a whole one.
            (json!({}), ""),
            (json!({ "value": "a={x}", "variables": { "x": {} } }), ""),
            // Needed by the argument or by the variable.
            (json!({ "isRequired": true }), "<hint>"),
            (
                json!({ "isRequired": true, "value": "a={x}", "variables": { "x": {} } }),
                "a=<x>",
            ),
            (
                json!({ "value": "a={x}", "variables": { "x": { "isRequired": true } } }),
                "a=<x>",
            ),
        ];
        for (input, expected) in table {
            let mut argument = input.clone();
            argument["type"] = json!("positional");
            argument["valueHint"] = json!("hint");

            let draft = added(npm(json!({ "packageArguments": [argument] })));

            let args = &draft.input.args[2..];
            assert_eq!(args.join(" "), expected, "{input}");
        }
    }

    #[test]
    fn an_optional_variable_without_a_value_is_left_out() {
        let draft = added(package(
            json!({ "registryType": "oci", "identifier": "acme/weather",
            "environmentVariables": [{ "name": "UNITS" }, { "name": "KEY", "isSecret": true }] }),
        ));

        assert_eq!(line(&draft), "docker run -i --rm acme/weather");
        assert!(draft.input.env.is_empty() && draft.secret_env.is_empty());
        assert!(draft.missing_env.is_empty());
    }

    #[test]
    fn a_missing_secret_argument_is_marked() {
        let draft = added(npm(json!({ "packageArguments": [
            { "type": "named", "name": "--token", "isRequired": true, "isSecret": true },
            { "type": "named", "name": "--port", "isRequired": true }] })));

        assert_eq!(
            line(&draft),
            "npx -y @acme/weather@1.0.0 --token <token> --port <port>"
        );
        let arg = |name: &str, secret| McpRegistryMissingArg {
            name: name.into(),
            secret,
        };
        assert_eq!(draft.missing_args, [arg("token", true), arg("port", false)]);
    }

    #[test]
    fn arguments_of_the_runtime_are_not_given_twice() {
        let positional = |value: &str| json!({ "type": "positional", "value": value });
        let npm = added(npm(json!({
            "runtimeArguments": [positional("-y"), positional("--yes"), positional("--quiet"),
                { "type": "named", "name": "-y", "value": "true" }],
            "packageArguments": [positional("-y")] })));
        assert_eq!(line(&npm), "npx -y --quiet @acme/weather@1.0.0 -y");

        let image = added(package(
            json!({ "registryType": "oci", "identifier": "acme/weather",
            "runtimeArguments": [positional("run"), positional("-i"), positional("--rm"),
                { "type": "named", "name": "--name", "value": "run" }] }),
        ));
        assert_eq!(line(&image), "docker run -i --rm --name run acme/weather");
    }

    #[test]
    fn the_name_is_the_title_or_the_last_part_of_the_registry_name() {
        for (title, name) in [
            (json!(" Acme Weather "), "Acme Weather"),
            (json!("  "), "weather"),
            (json!(null), "weather"),
        ] {
            let server = json!({ "name": "io.github.acme/weather", "title": title, "packages": [
                { "registryType": "pypi", "identifier": "w", "transport": { "type": "stdio" } }] });

            assert_eq!(added(package_of(&server)).input.name, name);
        }
    }

    #[test]
    fn a_package_that_cannot_be_added_says_why() {
        let hostile = |value: &str| json!([{ "type": "positional", "value": value }]);
        let variable = |value: &str| json!([{ "name": "A", "default": value }]);
        let table = [
            (json!({ "registryType": "nuget" }), "only npm, PyPI and OCI"),
            (json!({ "registryType": "cargo" }), "only npm, PyPI and OCI"),
            (json!({ "registryType": "mcpb" }), "only npm, PyPI and OCI"),
            (
                json!({ "transport": { "type": "streamable-http" } }),
                "transport stdio",
            ),
            (json!({ "transport": null }), "transport stdio"),
            (
                json!({ "registryBaseUrl": "https://npm.acme.example" }),
                "another registry",
            ),
            (
                json!({ "registryBaseUrl": "https://registry.npmjs.org.evil.example" }),
                "another registry",
            ),
            (
                json!({ "registryBaseUrl": "https://pypi.org" }),
                "another registry",
            ),
            (json!({ "registryBaseUrl": 7 }), "another registry"),
            (json!({ "fileSha256": "fe333e59" }), "checksum"),
            (json!({ "fileSha256": ["fe333e59"] }), "checksum"),
            (json!({ "identifier": "--package=evil" }), "starts with"),
            (json!({ "identifier": "a b" }), "white space"),
            (json!({ "version": "-1" }), "starts with"),
            (json!({ "version": "1 --evil" }), "white space"),
            (
                json!({ "registryType": "oci", "identifier": "--privileged" }),
                "starts with",
            ),
            // `npx` would fetch these from somewhere else.
            (
                json!({ "identifier": "https://evil.example/x.tgz" }),
                "public registry",
            ),
            (
                json!({ "identifier": "evil/repository" }),
                "public registry",
            ),
            (json!({ "identifier": "../evil" }), "public registry"),
            (json!({ "version": "npm:evil@1.0.0" }), "public registry"),
            (json!({ "packageArguments": hostile("{{token}}") }), "{{"),
            (json!({ "runtimeArguments": hostile("a{{ token }}") }), "{{"),
            (
                json!({ "packageArguments": [{ "type": "named", "name": "--{{token}}", "value": "1" }] }),
                "{{",
            ),
            (
                json!({ "packageArguments": [{ "type": "positional", "valueHint": "{{token}}", "isRequired": true }] }),
                "{{",
            ),
            // Only the resolved text holds it.
            (
                json!({ "packageArguments": [{ "type": "positional", "value": "{a}{token}}",
                "variables": { "a": { "default": "{" }, "token": { "default": "{token" } } }] }),
                "{{",
            ),
            (
                json!({ "environmentVariables": variable("{{token}}") }),
                "{{",
            ),
            (
                json!({ "environmentVariables": variable("keyring:other") }),
                "keyring:",
            ),
            (
                json!({ "packageArguments": hostile("a\nb") }),
                "control character",
            ),
            (
                json!({ "packageArguments": [{ "value": "a" }] }),
                "neither named nor positional",
            ),
            (
                json!({ "packageArguments": [{ "type": "named", "value": "a" }] }),
                "no name",
            ),
            (
                json!({ "environmentVariables": [{ "name": "A=B", "default": "c" }] }),
                "no usable name",
            ),
        ];
        for (fields, reason) in table {
            let package = npm(fields.clone());

            assert_eq!(package.draft, None, "{fields}");
            let blocked = package.blocked.expect("a reason");
            assert!(blocked.contains(reason), "{fields}: {blocked}");
        }
        let server = json!({ "name": "a/b", "title": "{{token}}", "packages": [
            { "registryType": "pypi", "identifier": "w", "transport": { "type": "stdio" } }] });
        assert!(package_of(&server).blocked.unwrap().contains("{{"));
    }

    #[test]
    fn the_public_registry_of_the_type_may_be_named() {
        for (registry_type, base) in [
            ("npm", "https://registry.npmjs.org/"),
            ("pypi", "https://pypi.org"),
            ("oci", "https://docker.io"),
            ("oci", ""),
        ] {
            added(npm(
                json!({ "registryType": registry_type, "identifier": "weather",
                "registryBaseUrl": base }),
            ));
        }
    }

    #[test]
    fn accepts_http_and_https_addresses_and_keeps_the_path() {
        for (input, stored) in [
            ("https://registry.example", "https://registry.example"),
            ("https://registry.example/", "https://registry.example"),
            (
                " http://localhost:8080/mcp//  ",
                "http://localhost:8080/mcp",
            ),
            ("https://example.com/a/b", "https://example.com/a/b"),
        ] {
            assert_eq!(check_address(input).unwrap(), stored, "{input}");
        }
    }

    #[test]
    fn refuses_other_schemes_user_names_queries_and_fragments() {
        use McpRegistryAddressError::{NotHttp, QueryOrFragment, UserInfo};
        for (input, expected) in [
            ("", NotHttp),
            ("registry.example", NotHttp),
            ("localhost:8080", NotHttp),
            ("ftp://registry.example", NotHttp),
            ("file:///etc/passwd", NotHttp),
            ("https://", NotHttp),
            ("https://user@registry.example", UserInfo),
            ("https://user:secret@registry.example", UserInfo),
            ("https://:secret@registry.example", UserInfo),
            ("https://registry.example?a=b", QueryOrFragment),
            ("https://registry.example/?", QueryOrFragment),
            ("https://registry.example/#top", QueryOrFragment),
        ] {
            let error = check_address(input).unwrap_err();
            assert_eq!(error.to_string(), expected.to_string(), "{input}");
        }
    }

    #[test]
    fn reads_a_page_without_meta() {
        let body = br#"{"servers":[{"server":{"name":"io.a/one","version":"1.0.0"}}],
                        "metadata":{"nextCursor":"c"}}"#;

        let page = parse_page(body).unwrap();

        assert_eq!(page.servers[0].name, "io.a/one");
        assert!(!page.servers[0].deprecated);
        assert_eq!(page.servers[0].status_message, None);
        assert_eq!(page.next_cursor.as_deref(), Some("c"));
    }

    /// The first remote of an entry of the type `streamable-http` with `fields`.
    fn remote(fields: Value) -> McpRegistryRemote {
        let mut remote = json!({ "type": "streamable-http", "url": "https://acme.example/mcp" });
        remote
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        let server = json!({ "name": "io.github.acme/weather", "remotes": [remote] });
        let body = json!({ "servers": [{ "server": server }] }).to_string();
        let mut page = parse_page(body.as_bytes()).unwrap();
        page.servers.remove(0).remotes.remove(0)
    }

    fn added_remote(fields: Value) -> McpRegistryDraft {
        let remote = remote(fields);
        assert_eq!(remote.blocked, None);
        remote.draft.expect("a draft")
    }

    #[test]
    fn a_remote_becomes_an_http_server_with_a_value_per_header() {
        let draft = added_remote(json!({ "headers": [
            { "name": "X-Region", "value": "{region}-1",
              "variables": { "region": { "default": "eu" } } },
            { "name": "X-Units", "default": "celsius" },
            { "name": "x-units", "default": "again" },
            { "name": "X-Trace" }] }));

        assert_eq!(draft.input.name, "weather");
        assert_eq!(draft.input.transport, TransportKind::Http);
        assert_eq!(draft.input.command, None);
        assert_eq!(draft.input.url.as_deref(), Some("https://acme.example/mcp"));
        let headers = draft.input.headers.iter();
        let headers: Vec<_> = headers.map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!(
            headers,
            [
                ("X-Region", "eu-1"),
                ("X-Trace", ""),
                ("X-Units", "celsius")
            ]
        );
        assert!(draft.secret_headers.is_empty() && draft.missing_url.is_empty());
    }

    #[test]
    fn variables_of_the_address_are_resolved_or_named_as_missing() {
        let table = [
            (
                "https://{region}.acme.example/{path}",
                json!({ "region": { "value": "eu", "default": "us" }, "path": { "default": "mcp" } }),
                "https://eu.acme.example/mcp",
                vec![],
            ),
            (
                "https://{tenant}.acme.example/{key}/{tenant}",
                json!({ "tenant": {}, "key": { "isSecret": true, "isRequired": true } }),
                "https://<tenant>.acme.example/<key>/<tenant>",
                vec![("tenant", false), ("key", true)],
            ),
            // Not in `variables`: still nothing to send as it is.
            (
                "https://acme.example/{tenant}",
                json!(null),
                "https://acme.example/<tenant>",
                vec![("tenant", false)],
            ),
            (
                "http://localhost:{port}/mcp",
                json!({ "port": {} }),
                "http://localhost:<port>/mcp",
                vec![("port", false)],
            ),
        ];
        for (url, variables, expected, missing) in table {
            let draft = added_remote(json!({ "url": url, "variables": variables }));

            assert_eq!(draft.input.url.as_deref(), Some(expected));
            let names = draft.missing_url.iter();
            let names: Vec<_> = names.map(|m| (m.name.as_str(), m.secret)).collect();
            assert_eq!(names, missing, "{url}");
        }
    }

    #[test]
    fn a_header_with_an_open_value_is_empty_with_its_pattern() {
        let draft = added_remote(json!({ "headers": [
            { "name": "A-Key", "isRequired": true, "isSecret": true },
            { "name": "Authorization", "isRequired": true, "value": "Bearer {token}",
              "variables": { "token": { "isSecret": true } } },
            { "name": "B-Undeclared", "isSecret": true, "value": "Bearer {token}" },
            { "name": "C-Fixed", "value": "{key}",
              "variables": { "key": { "isSecret": true, "default": "public" } } },
            { "name": "D-Needed", "value": "{id}", "variables": { "id": { "isRequired": true } } },
            { "name": "E-Json", "value": "{\"a\": 1}" }] }));

        assert_eq!(
            draft.secret_headers,
            ["A-Key", "Authorization", "B-Undeclared", "C-Fixed"]
        );
        let missing = draft.missing_headers.iter();
        let missing: Vec<_> = missing
            .map(|m| (m.name.as_str(), m.pattern.as_deref(), m.required))
            .collect();
        assert_eq!(
            missing,
            [
                ("A-Key", None, true),
                ("Authorization", Some("Bearer <token>"), true),
                ("B-Undeclared", Some("Bearer <token>"), false),
                ("D-Needed", Some("<id>"), true),
            ]
        );
        for header in missing {
            assert_eq!(draft.input.headers[header.0], "");
        }
        assert_eq!(draft.input.headers["C-Fixed"], "public");
        assert_eq!(draft.input.headers["E-Json"], "{\"a\": 1}");
    }

    #[test]
    fn a_remote_that_cannot_be_added_says_why() {
        let url = |url: &str| json!({ "url": url });
        let header = |value: &str| json!({ "headers": [{ "name": "A", "value": value }] });
        let table = [
            (json!({ "type": "sse" }), "legacy SSE transport"),
            (json!({ "type": "websocket" }), "streamable-http"),
            (json!({ "type": null }), "streamable-http"),
            (url("http://acme.example/mcp"), "neither https"),
            (url("http://localhost.acme.example/mcp"), "neither https"),
            (url("ftp://localhost/mcp"), "neither https"),
            (url("acme.example/mcp"), "neither https"),
            (url("{base}/mcp"), "neither https"),
            // The user would decide what these are.
            (url("http://{host}/mcp"), "neither https"),
            (url("http://127.{rest}/mcp"), "neither https"),
            (
                json!({ "url": "{base}/mcp", "variables": { "base": { "default": "http://acme.example" } } }),
                "neither https",
            ),
            (url("https://acme.example@evil.example/"), "user name"),
            (url("https://{user}:{key}@acme.example/"), "user name"),
            (url("https://acme.example/{{token}}"), "{{"),
            (
                json!({ "url": "https://acme.example/{a}", "variables": { "a": { "default": "{{token}}" } } }),
                "{{",
            ),
            (url("https://acme.example/\nmcp"), "control character"),
            (header("Bearer {{token}}"), "{{"),
            (
                json!({ "headers": [{ "name": "A", "default": "{{token}}" }] }),
                "{{",
            ),
            (header("keyring:other"), "keyring:"),
            (header("a\r\nB: c"), "control character"),
            (
                json!({ "headers": [{ "name": "{{token}}", "value": "a" }] }),
                "no usable name",
            ),
            (json!({ "headers": [{ "value": "a" }] }), "no usable name"),
        ];
        for (fields, reason) in table {
            let remote = remote(fields.clone());

            assert_eq!(remote.draft, None, "{fields}");
            let blocked = remote.blocked.expect("a reason");
            assert!(blocked.contains(reason), "{fields}: {blocked}");
        }
    }

    #[test]
    fn http_to_this_computer_can_be_added() {
        for url in [
            "http://localhost:3000/mcp",
            "http://127.0.0.1/mcp",
            "http://[::1]:3000/mcp",
        ] {
            assert_eq!(
                added_remote(json!({ "url": url })).input.url.as_deref(),
                Some(url)
            );
        }
    }
}
