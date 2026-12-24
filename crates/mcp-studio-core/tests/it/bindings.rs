use std::{env, fs, path::PathBuf};

use mcp_studio_core::bindings::typescript_bindings;
use rmcp::model::ProtocolVersion;

fn bindings_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../src/app/core/bindings.ts")
}

#[test]
fn checked_in_bindings_are_up_to_date() {
    let expected = typescript_bindings();
    let path = bindings_path();
    if env::var_os("UPDATE_BINDINGS").is_some() {
        fs::write(&path, &expected).unwrap();
        return;
    }
    let actual = fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(
        actual.replace("\r\n", "\n"),
        expected,
        "bindings.ts is stale, run `pnpm bindings`"
    );
}

/// The server form lists the versions by hand; it must offer exactly what rmcp knows.
#[test]
fn the_server_form_offers_every_known_protocol_version() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../src/app/features/servers/server-form.model.ts"
    );
    let model = std::fs::read_to_string(path).unwrap();
    let list = model
        .split_once("PROTOCOL_VERSIONS: readonly string[] = [")
        .and_then(|(_, rest)| rest.split_once(']'))
        .expect("the list")
        .0;
    let offered: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
    let known: Vec<&str> = ProtocolVersion::KNOWN_VERSIONS
        .iter()
        .rev()
        .map(ProtocolVersion::as_str)
        .collect();
    assert_eq!(offered, known);
}
