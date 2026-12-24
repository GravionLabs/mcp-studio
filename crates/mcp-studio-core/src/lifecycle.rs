//! How a connection starts: `server/discover` (2026-07-28), and the `initialize` handshake for a
//! server that is older. [`connect`] makes up to three attempts, each on its own transport:
//!
//! 1. Probe with `server/discover`; a server that rejects it gets `initialize` on the same
//!    transport. A stdio server that does not answer the probe within [`probe_wait`] does too, so
//!    its process is not started again. A Streamable HTTP client cannot send anything while the
//!    probe is open, so there the attempt is given up instead.
//! 2. Only `initialize`, for a server that did not survive the probe.
//! 3. Only `server/discover`, for a server that was slow to answer the probe and has no handshake.
//!
//! That is the automatic choice. A server pinned to a version gets one attempt without a fallback:
//! `initialize` for a version that has the handshake, `server/discover` for a newer one.
//!
//! rmcp's own probe wait is 10 seconds and cannot be set, hence [`ProbeTransport`].

use std::{
    collections::HashMap,
    future::Future,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::stream::BoxStream;
use http::{HeaderName, HeaderValue};
use rmcp::{
    model::{
        ClientRequest, ErrorCode, JsonRpcMessage, ProtocolVersion, RequestId, ServerJsonRpcMessage,
    },
    service::{ClientInitializeError, RunningService, RxJsonRpcMessage, Service, TxJsonRpcMessage},
    transport::{
        streamable_http_client::{
            StreamableHttpClient, StreamableHttpError, StreamableHttpPostResponse,
            StreamableHttpResponseLimits,
        },
        Transport,
    },
    ClientLifecycleMode, ClientServiceExt, ErrorData, RoleClient,
};
use sse_stream::{Error as SseError, Sse};
use tokio::time::Instant;
use tokio_util::sync::{CancellationToken, DropGuard};

use crate::db::{DbError, DbResult};

/// The longest wait for an answer to the probe before the handshake is tried.
const PROBE_WAIT: Duration = Duration::from_secs(3);

/// The probe wait, at most half of the connect timeout so that the fallback has time too.
fn probe_wait(timeout: Duration) -> Duration {
    PROBE_WAIT.min(timeout / 2)
}

/// Whether a silent probe can be answered in the server's place on the same transport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SilentProbe {
    /// stdio: `initialize` can be written while the probe is unanswered.
    SameTransport,
    /// Streamable HTTP: the open probe request blocks everything behind it.
    NewTransport,
}

/// What the current attempt is waiting for, for error messages and the choice of the next one.
#[derive(Debug, Default, Clone, Copy)]
struct Progress {
    initialize_sent: bool,
    probe_answered: bool,
    probe_ignored: bool,
}

impl Progress {
    fn step(self) -> &'static str {
        if self.initialize_sent {
            "initialize"
        } else {
            "discover"
        }
    }
}

type SharedProgress = Arc<Mutex<Progress>>;

fn update(progress: &SharedProgress, change: impl FnOnce(&mut Progress)) {
    change(&mut progress.lock().unwrap());
}

fn read(progress: &SharedProgress) -> Progress {
    *progress.lock().unwrap()
}

/// Watches the probe. With a `wait`, an unanswered probe is rejected in the server's place, which
/// makes rmcp send `initialize`; the server's late answer is then dropped.
struct ProbeTransport<T> {
    inner: T,
    progress: SharedProgress,
    wait: Option<Duration>,
    probe: Option<RequestId>,
    deadline: Option<Instant>,
    abandoned: Option<RequestId>,
}

impl<T: Transport<RoleClient>> Transport<RoleClient> for ProbeTransport<T> {
    type Error = T::Error;

    fn send(
        &mut self,
        item: TxJsonRpcMessage<RoleClient>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send + 'static {
        if let JsonRpcMessage::Request(request) = &item {
            match request.request {
                ClientRequest::DiscoverRequest(_) => {
                    self.probe = Some(request.id.clone());
                    self.deadline = self.wait.map(|wait| Instant::now() + wait);
                }
                ClientRequest::InitializeRequest(_) => {
                    self.deadline = None;
                    update(&self.progress, |p| p.initialize_sent = true);
                }
                _ => {}
            }
        }
        self.inner.send(item)
    }

    async fn receive(&mut self) -> Option<RxJsonRpcMessage<RoleClient>> {
        loop {
            let message = match self.deadline {
                Some(deadline) => {
                    tokio::select! {
                        message = self.inner.receive() => message,
                        () = tokio::time::sleep_until(deadline) => {
                            self.deadline = None;
                            self.abandoned = self.probe.take();
                            update(&self.progress, |p| p.probe_ignored = true);
                            let error = ErrorData::new(
                                ErrorCode::METHOD_NOT_FOUND,
                                "server/discover was not answered",
                                None,
                            );
                            return Some(ServerJsonRpcMessage::error(error, self.abandoned.clone()));
                        }
                    }
                }
                None => self.inner.receive().await,
            }?;
            let id = match &message {
                JsonRpcMessage::Response(response) => Some(&response.id),
                JsonRpcMessage::Error(error) => error.id.as_ref(),
                _ => None,
            };
            if id.is_some() && id == self.abandoned.as_ref() {
                continue;
            }
            if id.is_some() && id == self.probe.as_ref() {
                self.deadline = None;
                update(&self.progress, |p| p.probe_answered = true);
            }
            return Some(message);
        }
    }

    fn close(&mut self) -> impl Future<Output = Result<(), Self::Error>> + Send {
        self.inner.close()
    }
}

/// An HTTP client whose open requests end when the token is cancelled. rmcp's worker does not stop
/// a probe or handshake that is in flight when its transport is dropped.
#[derive(Clone)]
pub(crate) struct Cancellable<C> {
    inner: C,
    cancelled: CancellationToken,
}

impl<C> Cancellable<C> {
    /// The client and the guard that ends its requests when dropped; disarm it once connected.
    pub(crate) fn new(inner: C) -> (Self, DropGuard) {
        let cancelled = CancellationToken::new();
        let guard = cancelled.clone().drop_guard();
        (Self { inner, cancelled }, guard)
    }
}

type Headers = HashMap<HeaderName, HeaderValue>;
type EventStream = BoxStream<'static, Result<Sse, SseError>>;

async fn unless_cancelled<T, E: std::error::Error + Send + Sync + 'static>(
    token: &CancellationToken,
    request: impl Future<Output = Result<T, StreamableHttpError<E>>>,
) -> Result<T, StreamableHttpError<E>> {
    tokio::select! {
        result = request => result,
        () = token.cancelled() => Err(StreamableHttpError::TransportChannelClosed),
    }
}

impl<C: StreamableHttpClient + Sync> StreamableHttpClient for Cancellable<C> {
    type Error = C::Error;

    async fn post_message(
        &self,
        uri: Arc<str>,
        message: rmcp::model::ClientJsonRpcMessage,
        session_id: Option<Arc<str>>,
        auth_header: Option<String>,
        custom_headers: Headers,
    ) -> Result<StreamableHttpPostResponse, StreamableHttpError<Self::Error>> {
        let request =
            self.inner
                .post_message(uri, message, session_id, auth_header, custom_headers);
        unless_cancelled(&self.cancelled, request).await
    }

    async fn post_message_with_max_sse_event_size(
        &self,
        uri: Arc<str>,
        message: rmcp::model::ClientJsonRpcMessage,
        session_id: Option<Arc<str>>,
        auth_header: Option<String>,
        custom_headers: Headers,
        max_sse_event_size: usize,
    ) -> Result<StreamableHttpPostResponse, StreamableHttpError<Self::Error>> {
        let request = self.inner.post_message_with_max_sse_event_size(
            uri,
            message,
            session_id,
            auth_header,
            custom_headers,
            max_sse_event_size,
        );
        unless_cancelled(&self.cancelled, request).await
    }

    async fn post_message_with_response_limits(
        &self,
        uri: Arc<str>,
        message: rmcp::model::ClientJsonRpcMessage,
        session_id: Option<Arc<str>>,
        auth_header: Option<String>,
        custom_headers: Headers,
        limits: StreamableHttpResponseLimits,
    ) -> Result<StreamableHttpPostResponse, StreamableHttpError<Self::Error>> {
        let request = self.inner.post_message_with_response_limits(
            uri,
            message,
            session_id,
            auth_header,
            custom_headers,
            limits,
        );
        unless_cancelled(&self.cancelled, request).await
    }

    async fn delete_session(
        &self,
        uri: Arc<str>,
        session_id: Arc<str>,
        auth_header: Option<String>,
        custom_headers: Headers,
    ) -> Result<(), StreamableHttpError<Self::Error>> {
        self.inner
            .delete_session(uri, session_id, auth_header, custom_headers)
            .await
    }

    async fn get_stream(
        &self,
        uri: Arc<str>,
        session_id: Option<Arc<str>>,
        last_event_id: Option<String>,
        auth_header: Option<String>,
        custom_headers: Headers,
    ) -> Result<EventStream, StreamableHttpError<Self::Error>> {
        self.inner
            .get_stream(uri, session_id, last_event_id, auth_header, custom_headers)
            .await
    }

    async fn get_stream_with_max_sse_event_size(
        &self,
        uri: Arc<str>,
        session_id: Option<Arc<str>>,
        last_event_id: Option<String>,
        auth_header: Option<String>,
        custom_headers: Headers,
        max_sse_event_size: usize,
    ) -> Result<EventStream, StreamableHttpError<Self::Error>> {
        self.inner
            .get_stream_with_max_sse_event_size(
                uri,
                session_id,
                last_event_id,
                auth_header,
                custom_headers,
                max_sse_event_size,
            )
            .await
    }
}

/// A new transport for one attempt, with the guard that ends its open requests (HTTP only).
pub(crate) type Opened<T> = DbResult<(T, Option<DropGuard>)>;

/// Why an attempt did not connect.
enum Failed {
    /// The transport could not be opened; no other attempt would do better.
    Open(DbError),
    Serve(DbError),
}

struct Attempts<S, F> {
    service: S,
    open: F,
    silent: SilentProbe,
    wait: Duration,
    progress: SharedProgress,
    /// The version the user chose; none is automatic.
    pinned: Option<ProtocolVersion>,
}

impl<S, F, T> Attempts<S, F>
where
    S: Service<RoleClient> + Clone,
    F: FnMut() -> Opened<T>,
    T: Transport<RoleClient> + 'static,
{
    async fn attempt(
        &mut self,
        lifecycle: ClientLifecycleMode,
    ) -> Result<RunningService<RoleClient, S>, Failed> {
        update(&self.progress, |p| {
            p.initialize_sent = false;
            p.probe_answered = false;
        });
        let probing = matches!(lifecycle, ClientLifecycleMode::Auto { .. });
        let (inner, guard) = (self.open)().map_err(Failed::Open)?;
        let transport = ProbeTransport {
            inner,
            progress: self.progress.clone(),
            wait: (probing && self.silent == SilentProbe::SameTransport).then_some(self.wait),
            probe: None,
            deadline: None,
            abandoned: None,
        };
        let serve = self
            .service
            .clone()
            .serve_with_lifecycle(transport, lifecycle);
        tokio::pin!(serve);
        let served: Result<_, ClientInitializeError> =
            if probing && self.silent == SilentProbe::NewTransport {
                tokio::select! {
                    served = &mut serve => served,
                    () = tokio::time::sleep(self.wait) => {
                        let now = read(&self.progress);
                        if now.probe_answered || now.initialize_sent {
                            serve.await
                        } else {
                            update(&self.progress, |p| p.probe_ignored = true);
                            return Err(Failed::Serve(DbError::Connection(
                                "discover failed: not answered".into(),
                            )));
                        }
                    }
                }
            } else {
                serve.await
            };
        match served {
            Ok(running) => {
                if let Some(guard) = guard {
                    guard.disarm();
                }
                Ok(running)
            }
            Err(error) => Err(Failed::Serve(DbError::Connection(format!(
                "{} failed: {error}",
                read(&self.progress).step()
            )))),
        }
    }

    async fn run(&mut self) -> DbResult<RunningService<RoleClient, S>> {
        if let Some(version) = self.pinned.clone() {
            return self.run_pinned(version).await;
        }
        let auto = ClientLifecycleMode::Auto {
            preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            legacy_version: Some(ProtocolVersion::LATEST_WITH_INITIALIZE),
        };
        match self.attempt(auto).await {
            Ok(running) => return Ok(running),
            Err(Failed::Open(error)) => return Err(error),
            Err(Failed::Serve(_)) => {}
        }
        let error = match self.attempt(ClientLifecycleMode::Initialize).await {
            Ok(running) => return Ok(running),
            Err(Failed::Open(error)) => return Err(error),
            Err(Failed::Serve(error)) => error,
        };
        if read(&self.progress).probe_ignored {
            let discover = ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            };
            if let Ok(running) = self.attempt(discover).await {
                return Ok(running);
            }
        }
        Err(error)
    }

    /// The only attempt for a chosen version.
    async fn run_pinned(
        &mut self,
        version: ProtocolVersion,
    ) -> DbResult<RunningService<RoleClient, S>> {
        // The handshake offers the version of the service's `ClientConfig`.
        let lifecycle = if version.has_initialize() {
            ClientLifecycleMode::Initialize
        } else {
            ClientLifecycleMode::Discover {
                preferred_versions: vec![version.clone()],
            }
        };
        match self.attempt(lifecycle).await {
            Ok(running) => Ok(running),
            Err(Failed::Open(error)) => Err(error),
            Err(Failed::Serve(error)) => Err(DbError::Connection(format!(
                "protocol version {version}: {error}"
            ))),
        }
    }
}

/// Connects `service` within `timeout`, which covers every attempt. With a `pinned` version there is
/// one attempt, and `service` offers that version in its handshake. Dropping the future ends the
/// child process or the open HTTP request.
pub(crate) async fn connect<S, F, T>(
    service: S,
    timeout: Duration,
    silent: SilentProbe,
    pinned: Option<ProtocolVersion>,
    open: F,
) -> DbResult<RunningService<RoleClient, S>>
where
    S: Service<RoleClient> + Clone,
    F: FnMut() -> Opened<T>,
    T: Transport<RoleClient> + 'static,
{
    let progress = SharedProgress::default();
    let mut attempts = Attempts {
        service,
        open,
        silent,
        wait: probe_wait(timeout),
        progress: progress.clone(),
        pinned: pinned.clone(),
    };
    match tokio::time::timeout(timeout, attempts.run()).await {
        Ok(result) => result,
        Err(_) => {
            let progress = read(&progress);
            let before = if progress.probe_ignored && progress.initialize_sent {
                " (server/discover was not answered either)"
            } else {
                ""
            };
            let version = pinned.map_or_else(String::new, |v| format!(" (protocol version {v})"));
            Err(DbError::Connection(format!(
                "the server did not answer {} within {} seconds{before}{version}",
                progress.step(),
                timeout.as_secs().max(1)
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_probe_wait_leaves_time_for_the_fallback() {
        assert_eq!(probe_wait(Duration::from_secs(30)), PROBE_WAIT);
        assert_eq!(probe_wait(Duration::from_secs(2)), Duration::from_secs(1));
    }
}
