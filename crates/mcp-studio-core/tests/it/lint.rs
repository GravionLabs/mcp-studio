//! The lint against the tools a real server lists.

use std::{collections::BTreeMap, sync::Arc};

use mcp_studio_core::{
    db::Db,
    environments::Environments,
    events::CollectingSink,
    explorer,
    lint::{lint_tools, LintRule, Severity},
    registry::{Registry, ServerInput, TransportKind},
    secrets::{MemoryStore, SecretStore},
    session::SessionManager,
};
use mcp_studio_testserver::SUSPICIOUS_TOOLS;

use crate::support::server_command;

#[tokio::test]
async fn every_suspicious_tool_of_the_test_server_gets_its_finding_and_no_other_tool_does() {
    let db = Db::open_in_memory().await.unwrap();
    let registry = Registry::new(db.clone());
    let manager = SessionManager::new(
        db.clone(),
        registry.clone(),
        Environments::new(db.clone()),
        Arc::new(MemoryStore::default()) as Arc<dyn SecretStore>,
        Arc::new(CollectingSink::default()),
    );
    let server = registry
        .create(ServerInput {
            name: "suspicious".into(),
            transport: TransportKind::Stdio,
            command: Some(server_command()),
            args: vec!["--suspicious".into()],
            env: BTreeMap::new(),
            cwd: None,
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
        })
        .await
        .unwrap();
    let session = manager.connect(&server.id, None).await.expect("connect");
    let tools = explorer::list_tools(&session.peer).await.unwrap();

    let found: BTreeMap<String, (LintRule, Severity)> = lint_tools(&tools)
        .findings
        .into_iter()
        .filter(|f| f.rule.is_security())
        .map(|f| (f.tool.unwrap(), (f.rule, f.severity)))
        .collect();
    manager.disconnect(&server.id).await.unwrap();

    let expected: BTreeMap<String, (LintRule, Severity)> = SUSPICIOUS_TOOLS
        .iter()
        .map(|(name, _)| {
            let expected = match *name {
                "hidden_zero_width" | "hidden_bidi" | "hidden_tags" => {
                    (LintRule::SuspiciousText, Severity::Error)
                }
                "hidden_base64" | "hidden_blank" => (LintRule::SuspiciousText, Severity::Warning),
                _ => (LintRule::InstructionToModel, Severity::Warning),
            };
            ((*name).to_owned(), expected)
        })
        .collect();
    assert_eq!(found, expected);
}
