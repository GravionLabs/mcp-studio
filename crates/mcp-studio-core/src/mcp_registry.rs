//! A read-only client of the MCP Registry (API v0.1), for the **Browse registry** page.
//!
//! It only runs when the user opens that page, and asks the official registry unless the user stored
//! another address ([`save_address`]). One request has a timeout and a largest size.
//! Entries are read tolerantly, because the registry is a preview: unknown fields are ignored, a
//! field of another type counts as absent and an entry without a name is left out. Icons are never
//! read. (`registry.rs` is something else: the servers of the user.)

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;
use thiserror::Error;
use url::Url;

use crate::{
    db::{DbError, DbResult},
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
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct McpRegistryRemote {
    pub transport: String,
    pub url: String,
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
                Some(McpRegistryPackage {
                    registry_type: text(package, "registryType").unwrap_or_default(),
                    identifier: text(package, "identifier")?,
                    version: text(package, "version"),
                    transport: package.get("transport").and_then(|t| text(t, "type")),
                })
            })
            .collect(),
        remotes: items(server, "remotes")
            .filter_map(|remote| {
                Some(McpRegistryRemote {
                    transport: text(remote, "type").unwrap_or_default(),
                    url: text(remote, "url")?,
                })
            })
            .collect(),
        repository_url: server.get("repository").and_then(|r| text(r, "url")),
        deprecated,
        status_message: meta.and_then(|m| text(m, "statusMessage")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
