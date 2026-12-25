//! HTTP proxy mode: a local Streamable HTTP endpoint per server that forwards to the real server
//! (with its configured headers) and records every JSON-RPC message in both directions.
//!
//! A client is configured with `http://127.0.0.1:<port>/mcp/<server name or id>` and needs no
//! credentials; MCP Studio adds the server's headers, so secrets stay in the OS keyring. Servers that
//! use OAuth sign-in or the Azure login are reached with the token of that sign-in (refreshed when
//! needed); a server nobody signed in to answers with a message that says where to sign in.
//!
//! Because the endpoint adds credentials, it only answers requests that were addressed to it as a
//! loopback host and that do not come from a web page of another site: a page that points its own
//! domain at 127.0.0.1 (DNS rebinding) would otherwise use the server with the user's credentials.
//!
//! The same endpoint serves the mocks of [`crate::mock`] at `/mock/<name>`, with the same checks of
//! `Host` and `Origin`. A mock takes `POST` only, answers with JSON and assigns no session id;
//! nothing about these requests is recorded.
//!
//! What goes into one recording: a client with a session (`initialize`, `Mcp-Session-Id`) has one per
//! session. A stateless client (2026-07-28) has neither, so it has one per client info and peer
//! address. A recording ends on `DELETE` or after 15 minutes without a request.

use std::{
    collections::{hash_map::Entry, HashMap},
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    body::{Body, Bytes},
    extract::{ConnectInfo, Path, Request, State},
    http::{header, uri::Authority, HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri},
    response::Response,
    routing::any,
    Router,
};
#[allow(deprecated)]
use azure_core::credentials::TokenCredential;
use futures_util::StreamExt;
use tokio::{net::TcpListener, time::Instant};

use crate::{
    azure_auth::{self, TokenCache},
    db::{new_id, now_ms, Db, DbError, DbResult},
    environments::Environments,
    events::EventSink,
    message_store::MessageWriter,
    mock::{self, Mock},
    oauth::{KeyringCredentialStore, TokenSource},
    recording::{Direction, RecordedMessage, Recorder},
    registry::{Registry, ServerDefinition, TransportKind},
    secrets::{Redactor, SecretStore},
    session::{prepare, Prepared},
};

/// Default port; if taken, an ephemeral one is used.
pub const DEFAULT_PORT: u16 = 38465;
const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;
const SESSION_IDLE: Duration = Duration::from_secs(15 * 60);
const SESSION_ID_HEADER: &str = "mcp-session-id";
const PROTOCOL_VERSION_HEADER: &str = "mcp-protocol-version";
/// The first protocol version without `initialize` and sessions.
const FIRST_STATELESS_VERSION: &str = "2026-07-28";
const PROTOCOL_VERSION_META: &str = "io.modelcontextprotocol/protocolVersion";
const CLIENT_INFO_META: &str = "io.modelcontextprotocol/clientInfo";
const SERVER_INFO_META: &str = "io.modelcontextprotocol/serverInfo";

/// Connection headers that must not be forwarded.
const HOP_BY_HOP: [&str; 9] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "host",
];

/// Which requests of a server share a recording.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum ClientKey {
    /// An `initialize` that is not answered yet; holds the id of its own recording, so that two
    /// clients that connect at the same time stay apart.
    Initializing(String),
    /// The `Mcp-Session-Id` the server assigned.
    Session(String),
    /// A client that sent `initialize` to a server that assigns no session id.
    Handshake(IpAddr),
    /// A client without a session, by peer address and, when it names itself, client name and
    /// version.
    Stateless(IpAddr, Option<(String, String)>),
}

/// (server id, client)
type RecordingKey = (String, ClientKey);

/// What a request says about who sent it.
struct RequestFacts {
    is_initialize: bool,
    session: Option<String>,
    protocol_version: Option<String>,
    client_info: Option<(String, String)>,
    peer: IpAddr,
}

impl RequestFacts {
    fn read(headers: &HeaderMap, messages: &[serde_json::Value], peer: IpAddr) -> Self {
        let meta = |name: &str| {
            messages
                .iter()
                .find_map(|m| m["params"]["_meta"].get(name))
                .cloned()
        };
        let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_owned();
        Self {
            is_initialize: messages.iter().any(|m| m["method"] == "initialize"),
            session: header_text(headers, SESSION_ID_HEADER),
            protocol_version: header_text(headers, PROTOCOL_VERSION_HEADER)
                .or_else(|| meta(PROTOCOL_VERSION_META)?.as_str().map(str::to_owned)),
            client_info: meta(CLIENT_INFO_META)
                .filter(serde_json::Value::is_object)
                .map(|info| (text(&info["name"]), text(&info["version"]))),
            peer,
        }
    }

    /// Whether the request can be one of a client that did the `initialize` handshake.
    fn may_follow_a_handshake(&self) -> bool {
        self.client_info.is_none()
            && self
                .protocol_version
                .as_deref()
                .is_none_or(|version| version < FIRST_STATELESS_VERSION)
    }
}

struct ProxySession {
    session_id: String,
    writer: Option<MessageWriter>,
    recorder: Arc<dyn Recorder>,
    /// As stored in the database.
    protocol_version: Option<String>,
    last_used: Instant,
}

struct Inner {
    db: Db,
    registry: Registry,
    environments: Environments,
    secrets: Arc<dyn SecretStore>,
    sink: Arc<dyn EventSink>,
    client: reqwest::Client,
    /// The port the endpoint listens on; a request's `Host` must name it.
    port: u16,
    environment: Mutex<Option<String>>,
    /// The open recordings. The lock is held while a recording is created, so that requests that
    /// arrive together get the same one.
    sessions: tokio::sync::Mutex<HashMap<RecordingKey, ProxySession>>,
    /// Token sources of the servers that sign in with OAuth, by server id and URL.
    oauth: tokio::sync::Mutex<HashMap<String, Arc<TokenSource>>>,
    /// Token caches of the servers that sign in with the Azure login, by server id, URL and scopes.
    azure: tokio::sync::Mutex<HashMap<String, Arc<TokenCache>>>,
    /// Replaces the Azure developer tools as the token source (tests).
    azure_credential: Mutex<Option<Arc<dyn TokenCredential>>>,
}

/// The local HTTP endpoint. Cheap to clone.
#[derive(Clone)]
pub struct HttpProxy {
    inner: Arc<Inner>,
    addr: SocketAddr,
}

impl HttpProxy {
    /// Starts the endpoint on loopback, preferring `preferred_port`.
    pub async fn start(
        db: Db,
        registry: Registry,
        environments: Environments,
        secrets: Arc<dyn SecretStore>,
        sink: Arc<dyn EventSink>,
        preferred_port: u16,
    ) -> DbResult<Self> {
        let listener = match TcpListener::bind(("127.0.0.1", preferred_port)).await {
            Ok(listener) => listener,
            Err(_) => TcpListener::bind(("127.0.0.1", 0)).await?,
        };
        let addr = listener.local_addr()?;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| DbError::Connection(e.to_string()))?;
        let inner = Arc::new(Inner {
            db,
            registry,
            environments,
            secrets,
            sink,
            client,
            port: addr.port(),
            environment: Mutex::new(None),
            sessions: Default::default(),
            oauth: Default::default(),
            azure: Default::default(),
            azure_credential: Mutex::new(None),
        });
        let router = Router::new()
            .route("/mcp/{server}", any(forward))
            .route("/mock/{name}", any(serve_mock))
            .with_state(inner.clone());
        tokio::spawn(async move {
            let service = router.into_make_service_with_connect_info::<SocketAddr>();
            let _ = axum::serve(listener, service).await;
        });
        let proxy = Self { inner, addr };
        proxy.spawn_sweeper();
        Ok(proxy)
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    /// URL a client should use for a server.
    pub fn url_for(&self, server_name: &str) -> String {
        format!(
            "http://127.0.0.1:{}/mcp/{}",
            self.port(),
            urlencode(server_name)
        )
    }

    /// URL a client should use for a mock.
    pub fn mock_url(&self, name: &str) -> String {
        format!("http://127.0.0.1:{}/mock/{}", self.port(), urlencode(name))
    }

    /// All mocks with their address.
    pub async fn mocks(&self) -> DbResult<Vec<Mock>> {
        let mut mocks = mock::list(&self.inner.db).await?;
        for mock in &mut mocks {
            mock.url = self.mock_url(&mock.name);
        }
        Ok(mocks)
    }

    /// Replaces the Azure developer tools as the token source for servers that use the Azure login
    /// (tests).
    pub fn set_azure_credential(&self, credential: Arc<dyn TokenCredential>) {
        *self.inner.azure_credential.lock().unwrap() = Some(credential);
    }

    pub fn set_environment(&self, id: Option<String>) {
        *self.inner.environment.lock().unwrap() = id;
    }

    /// Ends all sessions (app shutdown).
    pub async fn shutdown(&self) {
        let sessions: Vec<ProxySession> = self
            .inner
            .sessions
            .lock()
            .await
            .drain()
            .map(|(_, s)| s)
            .collect();
        for session in sessions {
            end(&self.inner.db, session).await;
        }
    }

    fn spawn_sweeper(&self) {
        let inner = Arc::downgrade(&self.inner);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                let Some(inner) = inner.upgrade() else { break };
                let expired: Vec<ProxySession> = {
                    let mut all = inner.sessions.lock().await;
                    let keys: Vec<_> = all
                        .iter()
                        .filter(|(_, s)| s.last_used.elapsed() > SESSION_IDLE)
                        .map(|(k, _)| k.clone())
                        .collect();
                    keys.into_iter().filter_map(|k| all.remove(&k)).collect()
                };
                for session in expired {
                    // Not awaited: it may wait for a response stream of that recording that is
                    // still open, and the other recordings must still end.
                    let db = inner.db.clone();
                    tokio::spawn(async move { end(&db, session).await });
                }
            }
        });
    }
}

async fn end(db: &Db, session: ProxySession) {
    let _ = sqlx::query("UPDATE sessions SET ended_at = ? WHERE id = ?")
        .bind(now_ms())
        .bind(&session.session_id)
        .execute(db.pool())
        .await;
    drop(session.recorder);
    if let Some(writer) = session.writer {
        writer.finish().await;
    }
}

fn urlencode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Body::from(message.into()))
        .expect("static response")
}

fn is_loopback(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Refuses requests that were not addressed to this endpoint as a loopback host, and requests a
/// browser sends for a page of another site. Clients that are not browsers send no `Origin`.
fn check_local(headers: &HeaderMap, uri: &Uri, port: u16) -> Result<(), String> {
    let authority = match headers.get(header::HOST) {
        Some(value) => value
            .to_str()
            .ok()
            .and_then(|text| text.parse::<Authority>().ok()),
        // HTTP/2 carries the host in the request target instead.
        None => uri.authority().cloned(),
    };
    let addressed_here = authority
        .as_ref()
        .is_some_and(|a| is_loopback(a.host()) && a.port_u16() == Some(port));
    if !addressed_here {
        return Err(format!(
            "this endpoint only answers requests to 127.0.0.1:{port} or localhost:{port}"
        ));
    }
    if let Some(origin) = headers.get(header::ORIGIN) {
        let local_page = origin
            .to_str()
            .ok()
            .and_then(|text| text.parse::<Uri>().ok())
            .is_some_and(|uri| uri.host().is_some_and(is_loopback));
        if !local_page {
            return Err("requests from web pages of other sites are not allowed".to_owned());
        }
    }
    Ok(())
}

async fn forward(
    State(inner): State<Arc<Inner>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(key): Path<String>,
    request: Request,
) -> Response {
    if let Err(message) = check_local(request.headers(), request.uri(), inner.port) {
        return error(StatusCode::FORBIDDEN, message);
    }
    match handle(&inner, &key, peer.ip(), request).await {
        Ok(response) => response,
        Err((status, message)) => error(status, message),
    }
}

async fn serve_mock(
    State(inner): State<Arc<Inner>>,
    Path(name): Path<String>,
    request: Request,
) -> Response {
    if let Err(message) = check_local(request.headers(), request.uri(), inner.port) {
        return error(StatusCode::FORBIDDEN, message);
    }
    match handle_mock(&inner, &name, request).await {
        Ok(response) => response,
        Err((status, message)) => error(status, message),
    }
}

async fn handle_mock(
    inner: &Inner,
    name: &str,
    request: Request,
) -> Result<Response, (StatusCode, String)> {
    let internal = |e: DbError| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    let id = mock::find(&inner.db, name)
        .await
        .map_err(internal)?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                format!("no mock named \"{name}\" in MCP Studio"),
            )
        })?;
    // There is no stream to open and no session to end.
    if request.method() != Method::POST {
        let mut response = error(StatusCode::METHOD_NOT_ALLOWED, "a mock takes POST only");
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("POST"));
        return Ok(response);
    }
    let body = read_body(request.into_body()).await?;
    let json = |status: StatusCode, value: &serde_json::Value| {
        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(value.to_string()))
            .expect("response")
    };
    let Ok(message) = serde_json::from_slice::<serde_json::Value>(&body) else {
        let value = mock::error_response(&serde_json::Value::Null, -32700, "invalid JSON");
        return Ok(json(StatusCode::BAD_REQUEST, &value));
    };
    let (batch, messages) = match message {
        serde_json::Value::Array(items) if !items.is_empty() => (true, items),
        other => (false, vec![other]),
    };
    let mut answers = Vec::new();
    for message in &messages {
        if let Some(answer) = mock::answer(&inner.db, &id, message)
            .await
            .map_err(internal)?
        {
            answers.push(answer);
        }
    }
    Ok(match answers.len() {
        0 => Response::builder()
            .status(StatusCode::ACCEPTED)
            .body(Body::empty())
            .expect("static response"),
        _ if batch => json(StatusCode::OK, &serde_json::Value::Array(answers)),
        _ => json(StatusCode::OK, &answers[0]),
    })
}

async fn read_body(body: Body) -> Result<Bytes, (StatusCode, String)> {
    axum::body::to_bytes(body, MAX_BODY_BYTES)
        .await
        .map_err(|_| {
            (
                StatusCode::PAYLOAD_TOO_LARGE,
                "request body too large".to_owned(),
            )
        })
}

async fn handle(
    inner: &Arc<Inner>,
    key: &str,
    peer: IpAddr,
    request: Request,
) -> Result<Response, (StatusCode, String)> {
    let server = find_server(inner, key)
        .await
        .map_err(|e| (StatusCode::NOT_FOUND, e.to_string()))?;
    if server.input.transport != TransportKind::Http {
        return Err((
            StatusCode::BAD_REQUEST,
            format!(
                "\"{}\" is a stdio server; use the mcp-studio-proxy program for it",
                server.input.name
            ),
        ));
    }
    let prepared = prepare_server(inner, &server)
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    let signer = Signer::for_server(inner, &server, &prepared).await?;

    let (parts, body) = request.into_parts();
    let body = read_body(body).await?;

    let messages = json_messages(&body);
    let facts = RequestFacts::read(&parts.headers, &messages, peer);
    let (session_id, recorder) = session_recorder(inner, &server, &prepared, &facts).await?;
    // The answers to these describe the server.
    let describing: Vec<serde_json::Value> = messages
        .iter()
        .filter(|m| m["method"] == "initialize" || m["method"] == "server/discover")
        .filter_map(|m| m.get("id").cloned())
        .collect();

    if parts.method == Method::POST {
        for message in messages {
            recorder.record(recorded(Direction::Out, message));
        }
    }

    let method = reqwest::Method::from_bytes(parts.method.as_str().as_bytes()).map_err(|_| {
        (
            StatusCode::METHOD_NOT_ALLOWED,
            "unsupported method".to_owned(),
        )
    })?;
    let upstream = Upstream {
        method,
        client_headers: &parts.headers,
        body: &body,
    };
    let mut response = upstream
        .send(inner, &prepared, signer.token(inner).await?)
        .await?;
    // A token the server no longer accepts is replaced once; the request is repeated.
    if response.status() == reqwest::StatusCode::UNAUTHORIZED && signer.rejected().await {
        response = upstream
            .send(inner, &prepared, signer.token(inner).await?)
            .await?;
    }

    let status =
        StatusCode::from_u16(response.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut headers = HeaderMap::new();
    for (name, value) in response.headers() {
        if is_hop_by_hop(name) || name == header::CONTENT_LENGTH {
            continue;
        }
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_str().as_bytes()),
            HeaderValue::from_bytes(value.as_bytes()),
        ) {
            headers.append(name, value);
        }
    }

    // The upstream tells us the session id in the answer to `initialize`: re-key the recording.
    let upstream_session = header_text(&headers, SESSION_ID_HEADER);
    let new_client = match upstream_session {
        Some(id) => Some(ClientKey::Session(id)),
        None => facts.is_initialize.then_some(ClientKey::Handshake(peer)),
    };
    if let Some(client) = new_client {
        rekey(inner, &session_id, (server.id.clone(), client)).await;
    }
    if parts.method == Method::DELETE {
        let session = {
            let mut all = inner.sessions.lock().await;
            key_of(&all, &session_id).and_then(|key| all.remove(&key))
        };
        if let Some(session) = session {
            // Not awaited: this request still holds the recorder the writer waits for.
            let db = inner.db.clone();
            tokio::spawn(async move { end(&db, session).await });
        }
    }

    let is_sse =
        header_text(&headers, "content-type").is_some_and(|t| t.starts_with("text/event-stream"));
    let recorder: Arc<dyn Recorder> = if describing.is_empty() {
        recorder
    } else {
        Arc::new(ServerDescription {
            inner: recorder,
            ids: describing,
            db: inner.db.clone(),
            session_id,
            redactor: prepared.redactor.clone(),
        })
    };
    let tap = Tap::new(recorder, is_sse);
    let stream = response.bytes_stream().map(move |chunk| {
        chunk
            .inspect(|bytes| tap.push(bytes))
            .map_err(std::io::Error::other)
    });
    let mut out = Response::builder().status(status);
    *out.headers_mut().expect("builder") = headers;
    out.body(Body::from_stream(stream))
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))
}

/// What signs the requests to a server with the token of the user.
enum Signer {
    /// The server needs nothing beyond its configured headers.
    None,
    /// The server uses OAuth sign-in. Holds the cache key and the name of the server.
    Oauth(Arc<TokenSource>, String, String),
    /// The server uses the Azure login.
    Azure(Arc<TokenCache>),
}

impl Signer {
    async fn for_server(
        inner: &Inner,
        server: &ServerDefinition,
        prepared: &Prepared,
    ) -> Result<Self, (StatusCode, String)> {
        let input = &server.input;
        let url_key = format!("{}|{}", server.id, prepared.url);
        if input.oauth {
            let scopes_configured = input.oauth_scopes.is_some();
            // A source opened before scopes were added or removed is not reused.
            let url_key = format!("{url_key}|{scopes_configured}");
            let mut all = inner.oauth.lock().await;
            if let Some(source) = all.get(&url_key) {
                return Ok(Self::Oauth(source.clone(), url_key, input.name.clone()));
            }
            let store = KeyringCredentialStore::new(inner.secrets.clone(), &server.id);
            return match TokenSource::open(&prepared.url, store, scopes_configured).await {
                Ok(source) => {
                    let source = Arc::new(source);
                    all.insert(url_key.clone(), source.clone());
                    Ok(Self::Oauth(source, url_key, input.name.clone()))
                }
                Err(error) => Err(sign_in_needed(&input.name, &error)),
            };
        }
        if input.azure_credentials {
            let scopes = input.oauth_scopes.clone().unwrap_or_default();
            let key = format!("{url_key}|{scopes}");
            let mut all = inner.azure.lock().await;
            if let Some(tokens) = all.get(&key) {
                return Ok(Self::Azure(tokens.clone()));
            }
            let scopes = azure_auth::resolve_scopes(
                &inner.client,
                &prepared.url,
                input.oauth_scopes.as_deref(),
            )
            .await
            .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
            let credential = inner.azure_credential.lock().unwrap().clone();
            let credential = match credential {
                Some(credential) => credential,
                None => azure_auth::developer_tools()
                    .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?,
            };
            let tokens = Arc::new(TokenCache::new(credential, scopes));
            all.insert(key, tokens.clone());
            return Ok(Self::Azure(tokens));
        }
        Ok(Self::None)
    }

    /// The token to send, or `None` when the server needs none.
    async fn token(&self, inner: &Inner) -> Result<Option<String>, (StatusCode, String)> {
        match self {
            Self::None => Ok(None),
            Self::Oauth(source, key, name) => match source.token().await {
                Ok(token) => Ok(Some(token)),
                Err(error) => {
                    // The sign-in ended or was replaced: the next request starts from the store.
                    inner.oauth.lock().await.remove(key);
                    Err(sign_in_needed(name, &error))
                }
            },
            Self::Azure(tokens) => tokens
                .token()
                .await
                .map(Some)
                .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string())),
        }
    }

    /// The server rejected the token. Returns whether a new one will be fetched, so that the
    /// request is worth repeating.
    async fn rejected(&self) -> bool {
        match self {
            Self::Azure(tokens) => {
                tokens.invalidate().await;
                true
            }
            // Refreshing is decided by the expiry the server announced.
            Self::Oauth(..) | Self::None => false,
        }
    }
}

/// The message for a client whose server has no sign-in yet.
fn sign_in_needed(server_name: &str, error: &DbError) -> (StatusCode, String) {
    (
        StatusCode::BAD_GATEWAY,
        format!(
            "Sign in to \"{server_name}\" in MCP Studio first: open the server there and choose Sign in. ({error})"
        ),
    )
}

/// One request to the real server, made from what the client sent.
struct Upstream<'a> {
    method: reqwest::Method,
    client_headers: &'a HeaderMap,
    body: &'a Bytes,
}

impl Upstream<'_> {
    async fn send(
        &self,
        inner: &Inner,
        prepared: &Prepared,
        token: Option<String>,
    ) -> Result<reqwest::Response, (StatusCode, String)> {
        let mut upstream = inner.client.request(self.method.clone(), &prepared.url);
        for (name, value) in self.client_headers {
            // The credentials of the user replace whatever the client sent.
            let signed = token.is_some() && name == header::AUTHORIZATION;
            if !is_hop_by_hop(name) && name != header::CONTENT_LENGTH && !signed {
                upstream = upstream.header(name.as_str(), value.as_bytes());
            }
        }
        // The server's own headers (e.g. Authorization from the keyring) win over the client's.
        for (name, value) in &prepared.headers {
            upstream = upstream.header(name.as_str(), value.as_str());
        }
        if let Some(token) = token {
            upstream = upstream.bearer_auth(token);
        }
        if !self.body.is_empty() {
            upstream = upstream.body(self.body.to_vec());
        }
        upstream
            .send()
            .await
            .map_err(|e| (StatusCode::BAD_GATEWAY, format!("upstream error: {e}")))
    }
}

fn header_text(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

fn is_hop_by_hop(name: &reqwest::header::HeaderName) -> bool {
    HOP_BY_HOP.contains(&name.as_str())
}

fn recorded(direction: Direction, payload: serde_json::Value) -> RecordedMessage {
    RecordedMessage {
        direction,
        ts: now_ms(),
        bytes: payload.to_string().len(),
        payload,
    }
}

/// JSON-RPC messages in a request body (a single message or a batch).
fn json_messages(body: &[u8]) -> Vec<serde_json::Value> {
    match serde_json::from_slice::<serde_json::Value>(body) {
        Ok(serde_json::Value::Array(items)) => items,
        Ok(value @ serde_json::Value::Object(_)) => vec![value],
        _ => vec![],
    }
}

async fn find_server(inner: &Inner, key: &str) -> DbResult<ServerDefinition> {
    if let Ok(server) = inner.registry.get(key).await {
        return Ok(server);
    }
    inner
        .registry
        .list()
        .await?
        .into_iter()
        .find(|s| s.input.name.eq_ignore_ascii_case(key))
        .ok_or_else(|| DbError::NotFound(format!("no server named \"{key}\" in MCP Studio")))
}

async fn prepare_server(inner: &Inner, server: &ServerDefinition) -> DbResult<Prepared> {
    let environment = inner.environment.lock().unwrap().clone();
    let variables = match environment {
        Some(id) => inner.environments.get(&id).await?.input.variables,
        None => Default::default(),
    };
    prepare(server, &variables, inner.secrets.as_ref())
}

/// The id and recorder of the recording this request belongs to, creating it when needed.
async fn session_recorder(
    inner: &Inner,
    server: &ServerDefinition,
    prepared: &Prepared,
    facts: &RequestFacts,
) -> Result<(String, Arc<dyn Recorder>), (StatusCode, String)> {
    let internal = |e: sqlx::Error| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    let mut all = inner.sessions.lock().await;
    let session_id = new_id();
    let client = if facts.is_initialize {
        // A new `initialize` always starts a new recording.
        ClientKey::Initializing(session_id.clone())
    } else if let Some(id) = &facts.session {
        ClientKey::Session(id.clone())
    } else if facts.may_follow_a_handshake()
        && all.contains_key(&(server.id.clone(), ClientKey::Handshake(facts.peer)))
    {
        ClientKey::Handshake(facts.peer)
    } else {
        ClientKey::Stateless(facts.peer, facts.client_info.clone())
    };
    let session = match all.entry((server.id.clone(), client)) {
        Entry::Occupied(entry) => entry.into_mut(),
        Entry::Vacant(entry) => {
            sqlx::query(
                "INSERT INTO sessions (id, server_id, origin, started_at) VALUES (?, ?, 'proxy', ?)",
            )
            .bind(&session_id)
            .bind(&server.id)
            .bind(now_ms())
            .execute(inner.db.pool())
            .await
            .map_err(internal)?;
            let writer = MessageWriter::spawn(
                inner.db.clone(),
                session_id.clone(),
                server.id.clone(),
                prepared.redactor.clone(),
                inner.sink.clone(),
            );
            entry.insert(ProxySession {
                session_id,
                recorder: writer.recorder(),
                writer: Some(writer),
                protocol_version: None,
                last_used: Instant::now(),
            })
        }
    };
    session.last_used = Instant::now();
    let version = facts
        .protocol_version
        .as_deref()
        .map(|v| prepared.redactor.redact(v));
    if version.is_some() && version != session.protocol_version {
        sqlx::query("UPDATE sessions SET protocol_version = ? WHERE id = ?")
            .bind(&version)
            .bind(&session.session_id)
            .execute(inner.db.pool())
            .await
            .map_err(internal)?;
        session.protocol_version = version;
    }
    Ok((session.session_id.clone(), session.recorder.clone()))
}

fn key_of(all: &HashMap<RecordingKey, ProxySession>, session_id: &str) -> Option<RecordingKey> {
    all.iter()
        .find(|(_, s)| s.session_id == session_id)
        .map(|(k, _)| k.clone())
}

/// Moves a recording to the key its client will be known by, ending one that had that key.
async fn rekey(inner: &Inner, session_id: &str, to: RecordingKey) {
    let mut all = inner.sessions.lock().await;
    let Some(from) = key_of(&all, session_id) else {
        return;
    };
    // A stateless client stays one: its recording is never handed to a session.
    if from == to || matches!(from.1, ClientKey::Stateless(..)) {
        return;
    }
    let Some(session) = all.remove(&from) else {
        return;
    };
    if let Some(previous) = all.insert(to, session) {
        // Not awaited: it may wait for a response stream of that recording that is still open.
        let db = inner.db.clone();
        tokio::spawn(async move { end(&db, previous).await });
    }
}

/// Records the answers to `initialize` and `server/discover` and stores what they say about the
/// server with the recording.
struct ServerDescription {
    inner: Arc<dyn Recorder>,
    /// JSON-RPC ids of those requests.
    ids: Vec<serde_json::Value>,
    db: Db,
    session_id: String,
    redactor: Redactor,
}

impl Recorder for ServerDescription {
    fn record(&self, message: RecordedMessage) {
        let payload = &message.payload;
        if payload.get("id").is_some_and(|id| self.ids.contains(id)) {
            let result = &payload["result"];
            let stored = |value: Option<&serde_json::Value>| {
                value
                    .filter(|v| v.is_object())
                    .map(|v| self.redactor.redact(&v.to_string()))
            };
            // `initialize` names the server in the result, `server/discover` in its `_meta`.
            let server_info = stored(
                result
                    .get("serverInfo")
                    .or_else(|| result["_meta"].get(SERVER_INFO_META)),
            );
            let capabilities = stored(result.get("capabilities"));
            if server_info.is_some() || capabilities.is_some() {
                let (db, session_id) = (self.db.clone(), self.session_id.clone());
                // `record` must not block, and a JSON answer is recorded from a `drop`.
                if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                    runtime.spawn(async move {
                        let _ = sqlx::query(
                            "UPDATE sessions SET server_info = COALESCE(?, server_info), \
                             capabilities = COALESCE(?, capabilities) WHERE id = ?",
                        )
                        .bind(server_info)
                        .bind(capabilities)
                        .bind(session_id)
                        .execute(db.pool())
                        .await;
                    });
                }
            }
        }
        self.inner.record(message);
    }
}

/// Watches response bytes and records the JSON-RPC messages inside.
struct Tap {
    recorder: Arc<dyn Recorder>,
    sse: bool,
    buffer: Mutex<Vec<u8>>,
}

impl Tap {
    fn new(recorder: Arc<dyn Recorder>, sse: bool) -> Arc<Self> {
        Arc::new(Self {
            recorder,
            sse,
            buffer: Mutex::new(Vec::new()),
        })
    }

    fn push(&self, chunk: &Bytes) {
        let mut buffer = self.buffer.lock().unwrap();
        buffer.extend_from_slice(chunk);
        if self.sse {
            self.drain_events(&mut buffer);
        }
    }

    /// Records every complete SSE event (`data:` lines up to a blank line).
    fn drain_events(&self, buffer: &mut Vec<u8>) {
        loop {
            let text = String::from_utf8_lossy(buffer).into_owned();
            let Some(end) = text.find("\n\n").or_else(|| text.find("\r\n\r\n")) else {
                return;
            };
            let event = &text[..end];
            let data: Vec<&str> = event
                .lines()
                .filter_map(|line| line.strip_prefix("data:"))
                .map(|d| d.strip_prefix(' ').unwrap_or(d))
                .collect();
            if !data.is_empty() {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(&data.join("\n")) {
                    self.recorder.record(recorded(Direction::In, value));
                }
            }
            let consumed = text[..end].len()
                + if text[end..].starts_with("\r\n\r\n") {
                    4
                } else {
                    2
                };
            buffer.drain(..consumed.min(buffer.len()));
        }
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        // Plain JSON answers are recorded once the whole body has passed through.
        if !self.sse {
            let buffer = self.buffer.lock().unwrap();
            if !buffer.is_empty() {
                for message in json_messages(&buffer) {
                    self.recorder.record(recorded(Direction::In, message));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    struct Collect(StdMutex<Vec<RecordedMessage>>);
    impl Recorder for Collect {
        fn record(&self, message: RecordedMessage) {
            self.0.lock().unwrap().push(message);
        }
    }

    fn local(host: Option<&str>, origin: Option<&str>) -> Result<(), String> {
        let mut headers = HeaderMap::new();
        if let Some(host) = host {
            headers.insert(header::HOST, host.parse().unwrap());
        }
        if let Some(origin) = origin {
            headers.insert(header::ORIGIN, origin.parse().unwrap());
        }
        check_local(&headers, &Uri::from_static("/mcp/demo"), 38465)
    }

    #[test]
    fn requests_to_a_loopback_host_and_this_port_are_accepted() {
        assert!(local(Some("127.0.0.1:38465"), None).is_ok());
        assert!(local(Some("localhost:38465"), None).is_ok());
        assert!(local(Some("LOCALHOST:38465"), None).is_ok());
        assert!(local(Some("[::1]:38465"), None).is_ok());
    }

    #[test]
    fn requests_to_another_host_or_port_are_refused() {
        // DNS rebinding: the browser connects to 127.0.0.1 but still names the attacker's host.
        assert!(local(Some("evil.example:38465"), None).is_err());
        assert!(local(Some("127.0.0.1.evil.example:38465"), None).is_err());
        assert!(local(Some("127.0.0.1:1"), None).is_err());
        assert!(local(Some("127.0.0.1"), None).is_err());
        assert!(local(None, None).is_err());
    }

    #[test]
    fn the_host_of_an_http2_request_comes_from_the_request_target() {
        let uri = Uri::from_static("http://127.0.0.1:38465/mcp/demo");
        assert!(check_local(&HeaderMap::new(), &uri, 38465).is_ok());
        let uri = Uri::from_static("http://evil.example:38465/mcp/demo");
        assert!(check_local(&HeaderMap::new(), &uri, 38465).is_err());
    }

    #[test]
    fn only_local_pages_may_call_from_a_browser() {
        let host = Some("127.0.0.1:38465");
        assert!(local(host, Some("http://localhost:6274")).is_ok());
        assert!(local(host, Some("http://127.0.0.1:5173")).is_ok());
        assert!(local(host, Some("http://[::1]:5173")).is_ok());
        assert!(local(host, Some("https://evil.example")).is_err());
        assert!(local(host, Some("http://localhost.evil.example")).is_err());
        assert!(local(host, Some("null")).is_err());
    }

    #[test]
    fn parses_single_and_batch_messages() {
        assert_eq!(json_messages(br#"{"id":1}"#).len(), 1);
        assert_eq!(json_messages(br#"[{"id":1},{"id":2}]"#).len(), 2);
        assert!(json_messages(b"garbage").is_empty());
        assert!(json_messages(b"").is_empty());
        assert!(json_messages(b"42").is_empty());
    }

    #[test]
    fn sse_events_are_recorded_even_when_split_across_chunks() {
        let collect = Arc::new(Collect(StdMutex::default()));
        let tap = Tap::new(collect.clone(), true);
        tap.push(&Bytes::from_static(
            b"event: message\ndata: {\"id\":1,\"res",
        ));
        assert!(collect.0.lock().unwrap().is_empty());
        tap.push(&Bytes::from_static(
            b"ult\":{}}\n\ndata: {\"id\":2}\r\n\r\n: keepalive\n\n",
        ));
        let recorded = collect.0.lock().unwrap();
        assert_eq!(recorded.len(), 2);
        assert_eq!(recorded[0].payload["id"], 1);
        assert_eq!(recorded[1].payload["id"], 2);
        assert!(recorded.iter().all(|m| m.direction == Direction::In));
    }

    #[test]
    fn json_bodies_are_recorded_when_the_stream_ends() {
        let collect = Arc::new(Collect(StdMutex::default()));
        let tap = Tap::new(collect.clone(), false);
        tap.push(&Bytes::from_static(b"{\"id\":7,"));
        tap.push(&Bytes::from_static(b"\"result\":{}}"));
        assert!(collect.0.lock().unwrap().is_empty());
        drop(tap);
        assert_eq!(collect.0.lock().unwrap().len(), 1);
    }

    #[test]
    fn url_encoding_keeps_unreserved_characters() {
        assert_eq!(urlencode("My Server/1"), "My%20Server%2F1");
        assert_eq!(urlencode("a-b_c.d~e"), "a-b_c.d~e");
    }

    #[test]
    fn hop_by_hop_headers_are_recognized() {
        assert!(is_hop_by_hop(&reqwest::header::HeaderName::from_static(
            "connection"
        )));
        assert!(!is_hop_by_hop(&reqwest::header::HeaderName::from_static(
            "mcp-session-id"
        )));
    }
}
