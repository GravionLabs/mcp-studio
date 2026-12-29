//! The client of the MCP Registry against a local fake registry.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    body::Body,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use mcp_studio_core::{
    db::Db,
    mcp_registry::{
        https_link, load_address, save_address, McpRegistryClient, McpRegistryError,
        McpRegistryPackage, McpRegistryRemote, BASE_URL,
    },
    settings::Settings,
};
use serde_json::{json, Value};

type Queries = Arc<Mutex<Vec<HashMap<String, String>>>>;

async fn serve(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    base
}

/// Answers every list request with `status` and `body`.
async fn answering(status: StatusCode, body: impl Into<String>) -> McpRegistryClient {
    let body: String = body.into();
    let router = Router::new().route("/v0.1/servers", get(move || async move { (status, body) }));
    McpRegistryClient::new(&serve(router).await)
}

fn entry(name: &str) -> Value {
    json!({ "server": { "name": name, "description": "d", "version": "1.0.0" } })
}

async fn two_pages(
    State(queries): State<Queries>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let second = query.get("cursor").map(String::as_str) == Some("io.a/one:1.0.0 &x");
    queries.lock().unwrap().push(query);
    let body = if second {
        json!({ "servers": [entry("io.a/two")], "metadata": { "count": 1 } })
    } else {
        json!({
            "servers": [entry("io.a/one")],
            "metadata": { "count": 1, "nextCursor": "io.a/one:1.0.0 &x" }
        })
    };
    body.to_string().into_response()
}

#[tokio::test]
async fn follows_the_cursor_with_the_same_filter_until_there_is_none() {
    let queries = Queries::default();
    let router = Router::new()
        .route("/v0.1/servers", get(two_pages))
        .with_state(queries.clone());
    let client = McpRegistryClient::new(&serve(router).await);
    let search = Some("a b&c=#");

    let first = client.list(search, None).await.unwrap();
    assert_eq!(first.servers[0].name, "io.a/one");
    let cursor = first.next_cursor.expect("a second page");
    let second = client.list(search, Some(&cursor)).await.unwrap();
    assert_eq!(second.servers[0].name, "io.a/two");
    assert_eq!(second.next_cursor, None);

    let queries = queries.lock().unwrap();
    assert_eq!(queries.len(), 2);
    for query in queries.iter() {
        assert_eq!(query["version"], "latest");
        assert_eq!(query["limit"], "50");
        assert_eq!(query["search"], "a b&c=#");
    }
    assert!(!queries[0].contains_key("cursor"));
    assert_eq!(queries[1]["cursor"], cursor);
}

#[tokio::test]
async fn leaves_out_an_empty_search() {
    let queries = Queries::default();
    let router = Router::new()
        .route("/v0.1/servers", get(two_pages))
        .with_state(queries.clone());
    let client = McpRegistryClient::new(&serve(router).await);

    client.list(Some(""), None).await.unwrap();

    assert!(!queries.lock().unwrap()[0].contains_key("search"));
}

#[tokio::test]
async fn reads_the_details_of_an_entry() {
    let body = json!({ "servers": [{
        "server": {
            "name": "io.a/full", "title": "Full", "description": "Everything", "version": "2.1.0",
            "icons": [{ "src": "https://example.com/icon.png" }],
            "repository": { "url": "https://github.com/a/full", "source": "github" },
            "packages": [{ "registryType": "npm", "identifier": "@a/full", "version": "2.1.0",
                           "transport": { "type": "stdio" } }],
            "remotes": [{ "type": "streamable-http", "url": "https://a.example/mcp" }]
        },
        "_meta": { "io.modelcontextprotocol.registry/official": {
            "status": "deprecated", "statusMessage": "Use io.a/new" } }
    }] });
    let client = answering(StatusCode::OK, body.to_string()).await;

    let mut server = client.list(None, None).await.unwrap().servers.remove(0);

    // What it holds is covered by the tests of `mcp_registry.rs`.
    assert!(server.packages[0].draft.take().is_some());
    assert!(server.remotes[0].draft.take().is_some());
    assert_eq!(server.title.as_deref(), Some("Full"));
    assert_eq!(server.description, "Everything");
    assert_eq!(server.version, "2.1.0");
    assert_eq!(
        server.packages,
        [McpRegistryPackage {
            registry_type: "npm".into(),
            identifier: "@a/full".into(),
            version: Some("2.1.0".into()),
            transport: Some("stdio".into()),
            draft: None,
            blocked: None,
        }]
    );
    assert_eq!(
        server.remotes,
        [McpRegistryRemote {
            transport: "streamable-http".into(),
            url: "https://a.example/mcp".into(),
            draft: None,
            blocked: None,
        }]
    );
    assert_eq!(
        server.repository_url.as_deref(),
        Some("https://github.com/a/full")
    );
    assert!(server.deprecated);
    assert_eq!(server.status_message.as_deref(), Some("Use io.a/new"));
}

#[tokio::test]
async fn unknown_fields_and_missing_parts_do_not_break_the_list() {
    let body = json!({
        "servers": [
            { "server": { "name": "io.a/bare", "future": { "x": 1 } }, "extra": true },
            { "server": { "name": "io.a/odd", "title": 7, "packages": "none", "remotes": null,
                          "repository": {}, "version": ["1"] }, "_meta": {} },
            { "server": { "description": "no name" } },
            { "nothing": "here" },
            42
        ],
        "metadata": { "nextCursor": "" },
        "future": []
    });
    let client = answering(StatusCode::OK, body.to_string()).await;

    let page = client.list(None, None).await.unwrap();

    let names: Vec<_> = page.servers.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["io.a/bare", "io.a/odd"]);
    for server in &page.servers {
        assert!(server.packages.is_empty() && server.remotes.is_empty());
        assert_eq!(server.title, None);
        assert!(!server.deprecated);
    }
    assert_eq!(page.next_cursor, None);
}

#[tokio::test]
async fn a_null_list_is_an_empty_page() {
    let client = answering(StatusCode::OK, r#"{"servers":null}"#).await;

    assert!(client.list(None, None).await.unwrap().servers.is_empty());
}

#[tokio::test]
async fn reports_an_http_error() {
    let client = answering(StatusCode::SERVICE_UNAVAILABLE, "down").await;

    assert_eq!(
        client.list(None, None).await,
        Err(McpRegistryError::Status(503))
    );
}

#[tokio::test]
async fn reports_an_answer_that_is_no_json_or_no_list() {
    let html = answering(StatusCode::OK, "<html>").await;
    assert_eq!(html.list(None, None).await, Err(McpRegistryError::NotJson));

    let other = answering(StatusCode::OK, r#"{"error":"x"}"#).await;
    assert_eq!(
        other.list(None, None).await,
        Err(McpRegistryError::NotAList)
    );
}

#[tokio::test]
async fn reports_an_answer_larger_than_10_mb() {
    let large = "x".repeat(10 * 1024 * 1024 + 1);
    let client = answering(StatusCode::OK, large).await;
    assert_eq!(
        client.list(None, None).await,
        Err(McpRegistryError::TooLarge)
    );

    // Without a declared length the limit holds while the body arrives.
    let router = Router::new().route(
        "/v0.1/servers",
        get(|| async {
            let chunks = (0..11).map(|_| Ok::<_, std::io::Error>(vec![b'x'; 1024 * 1024]));
            Body::from_stream(futures_util::stream::iter(chunks))
        }),
    );
    let streamed = McpRegistryClient::new(&serve(router).await);
    assert_eq!(
        streamed.list(None, None).await,
        Err(McpRegistryError::TooLarge)
    );
}

#[tokio::test]
async fn reports_a_timeout() {
    let router = Router::new().route("/v0.1/servers", get(std::future::pending::<&'static str>));
    let client = McpRegistryClient::with_timeout(&serve(router).await, Duration::from_secs(1));

    assert_eq!(
        client.list(None, None).await,
        Err(McpRegistryError::Timeout(1))
    );
    assert_eq!(
        McpRegistryError::Timeout(10).to_string(),
        "no answer within 10 seconds"
    );
}

#[tokio::test]
async fn reports_no_connection() {
    // A port that was just free and has no listener.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let client = McpRegistryClient::new(&format!("http://127.0.0.1:{port}"));

    assert_eq!(
        client.list(None, None).await,
        Err(McpRegistryError::Connection)
    );
}

#[tokio::test]
async fn the_stored_address_is_asked_after_a_restart_and_saving_sends_no_request() {
    let queries = Queries::default();
    let router = Router::new()
        .route("/company/v0.1/servers", get(two_pages))
        .with_state(queries.clone());
    let address = format!("{}/company/", serve(router).await);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("studio.db");

    let settings = Settings::new(Db::open(&path).await.unwrap());
    assert_eq!(load_address(&settings).await.unwrap(), BASE_URL);
    save_address(&settings, &address).await.unwrap();
    assert!(queries.lock().unwrap().is_empty());
    drop(settings);

    let settings = Settings::new(Db::open(&path).await.unwrap());
    let stored = load_address(&settings).await.unwrap();
    assert_eq!(stored, address.trim_end_matches('/'));
    McpRegistryClient::new(&stored)
        .list(None, None)
        .await
        .unwrap();
    assert_eq!(queries.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn an_empty_address_brings_the_official_one_back_and_a_refused_one_changes_nothing() {
    let settings = Settings::new(Db::open_in_memory().await.unwrap());
    save_address(&settings, "https://registry.example/")
        .await
        .unwrap();

    assert!(save_address(&settings, "https://u:p@other.example")
        .await
        .is_err());
    assert_eq!(
        load_address(&settings).await.unwrap(),
        "https://registry.example"
    );

    assert_eq!(save_address(&settings, "  ").await.unwrap(), BASE_URL);
    assert_eq!(load_address(&settings).await.unwrap(), BASE_URL);
}

#[test]
fn only_https_links_are_opened() {
    assert!(https_link("https://github.com/a/b").is_ok());
    for link in [
        "http://github.com/a/b",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "github.com/a/b",
        "",
    ] {
        assert!(https_link(link).is_err(), "{link}");
    }
}
