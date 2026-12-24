//! The servers of a `--servers` file: which of them the flow needs, and what stands in the way of
//! using one from the command line.

use mcp_studio_core::{
    client_import::{looks_secret, parse_config, ImportCandidate},
    registry::{ServerInput, TransportKind},
    secrets::reference_name,
};
use serde_json::Value;

/// The definitions of the servers named in `wanted`, read from the text of a client config.
/// `referrer` (what names the servers, for example `the flow`) and `file` are only used in errors.
pub fn select(
    json: &str,
    wanted: &[String],
    referrer: &str,
    file: &str,
) -> Result<Vec<ServerInput>, String> {
    let candidates = parse_config(json, &[]).map_err(|e| format!("{file}: {e}"))?;
    // `parse_config` accepted the text, so it is JSON.
    let root: Value = serde_json::from_str(json).map_err(|e| format!("{file}: {e}"))?;

    let missing: Vec<String> = wanted
        .iter()
        .filter(|name| !candidates.iter().any(|c| c.input.name == **name))
        .map(|name| format!("{name:?}"))
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "{referrer} names a server that {file} does not define: {}",
            missing.join(", ")
        ));
    }

    wanted
        .iter()
        .map(|name| {
            let found: Vec<&ImportCandidate> = candidates
                .iter()
                .filter(|c| c.input.name == *name)
                .collect();
            let first = found[0];
            if found.iter().any(|other| other.input != first.input) {
                return Err(format!(
                    "{file} defines the server {name:?} more than once, in different ways"
                ));
            }
            if let Some(reason) = &first.unsupported {
                return Err(format!("the server {name:?} cannot be used: {reason}"));
            }
            if first.input.transport == TransportKind::Http && needs_browser(&root, name) {
                return Err(format!(
                    "the server {name:?} cannot be used: it signs in with OAuth or the Azure \
                     login, which needs a browser; the command line does not support it"
                ));
            }
            Ok(first.input.clone())
        })
        .collect()
}

/// Whether an entry of this name asks for a sign-in.
fn needs_browser(root: &Value, name: &str) -> bool {
    let projects = root
        .get("projects")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|projects| projects.values());
    std::iter::once(root)
        .chain(projects)
        .filter_map(|scope| scope.get("mcpServers")?.get(name))
        .any(|entry| {
            ["oauth", "azureCredentials"].iter().any(|key| {
                !matches!(
                    entry.get(key),
                    None | Some(Value::Null | Value::Bool(false))
                )
            })
        })
}

/// A secret that is written out in the file.
pub struct ClearSecret {
    pub server: String,
    pub key: String,
    pub value: String,
}

/// The environment variables and headers that look like secrets and are not references.
pub fn clear_secrets(servers: &[ServerInput]) -> Vec<ClearSecret> {
    servers
        .iter()
        .flat_map(|server| {
            server
                .env
                .iter()
                .chain(server.headers.iter())
                .filter(|(key, value)| {
                    looks_secret(key) && !value.is_empty() && reference_name(value).is_none()
                })
                .map(|(key, value)| ClearSecret {
                    server: server.name.clone(),
                    key: key.clone(),
                    value: value.clone(),
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn select_one(json: &str, name: &str) -> Result<Vec<ServerInput>, String> {
        select(json, &[name.to_owned()], "the flow", "servers.json")
    }

    #[test]
    fn only_the_wanted_servers_are_read_and_others_may_be_broken() {
        let json = r#"{"mcpServers": {
            "good": {"command": "run-me"},
            "broken": {"foo": 1},
            "old": {"type": "sse", "url": "https://example.com/sse"}
        }}"#;
        let found = select_one(json, "good").unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].command.as_deref(), Some("run-me"));
        assert!(select_one(json, "broken")
            .unwrap_err()
            .contains("\"broken\""));
        assert!(select_one(json, "old").unwrap_err().contains("SSE"));
    }

    #[test]
    fn servers_that_need_a_browser_are_rejected() {
        for extra in [r#""oauth": {}"#, r#""azureCredentials": true"#] {
            let json = format!(
                r#"{{"mcpServers": {{"r": {{"url": "https://example.com/mcp", {extra}}}}}}}"#
            );
            let error = select_one(&json, "r").unwrap_err();
            assert!(error.contains("needs a browser"), "{error}");
        }
        let plain = r#"{"mcpServers": {"r": {"url": "https://example.com/mcp", "oauth": false}}}"#;
        assert!(select_one(plain, "r").is_ok());
    }

    #[test]
    fn a_name_defined_twice_differently_is_ambiguous() {
        let json = r#"{"mcpServers": {"a": {"command": "one"}},
            "projects": {"/p": {"mcpServers": {"a": {"command": "two"}}}}}"#;
        assert!(select_one(json, "a")
            .unwrap_err()
            .contains("more than once"));
    }

    #[test]
    fn clear_text_secrets_are_found_but_references_are_not() {
        let json = r#"{"mcpServers": {"a": {"command": "x", "env": {
            "API_KEY": "clear", "TOKEN": "keyring:t", "PASSWORD": "", "LOG_LEVEL": "info"}}}}"#;
        let found = clear_secrets(&select_one(json, "a").unwrap());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].key, "API_KEY");
    }
}
