use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::{Buf, Bytes};
use http_body_util::{BodyExt, Full, Limited};
use hyper::http::{header, Method, Request, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tracing::{info, debug, trace};

use encollab_crypto::tls::{
    build_client_tls_config_with_trust, parse_certs_pem, quic_client_tls_config, ServerTrust,
};
use encollab_crypto::{from_cbor, to_cbor};

const QUIC_ATTEMPT_TIMEOUT: Duration = Duration::from_secs(2);

/// Negotiated HTTP transport for the current keep-alive connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpTransport {
    Http3,
    Http2,
    Http1,
}

#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    #[error("crypto/tls error: {0}")]
    Crypto(#[from] encollab_crypto::CryptoError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("http error: {0}")]
    Http(String),
    #[error("server returned status {0}: {1}")]
    ServerStatus(u16, String),
}

pub type TransportResult<T> = Result<T, TransportError>;

enum CachedSender {
    H3(H3Sender),
    H2(hyper::client::conn::http2::SendRequest<Full<Bytes>>),
    H1(hyper::client::conn::http1::SendRequest<Full<Bytes>>),
}

struct H3Sender {
    send: h3::client::SendRequest<h3_quinn::OpenStreams, Bytes>,
    _endpoint: quinn::Endpoint,
}

impl CachedSender {
    fn is_closed(&self) -> bool {
        match self {
            Self::H3(_) => false,
            Self::H2(sender) => sender.is_closed(),
            Self::H1(sender) => sender.is_closed(),
        }
    }

    fn transport(&self) -> HttpTransport {
        match self {
            Self::H3(_) => HttpTransport::Http3,
            Self::H2(_) => HttpTransport::Http2,
            Self::H1(_) => HttpTransport::Http1,
        }
    }
}

/// PQ-hybrid TLS 1.3 + mTLS HTTP client pinning the server's Cluster CA.
/// HTTP requests reuse one keep-alive TLS connection instead of reconnecting.
#[derive(Clone)]
pub struct MtlsClient {
    base_url: String,
    host: String,
    port: u16,
    tls_connector: TlsConnector,
    conn: Arc<tokio::sync::Mutex<Option<CachedSender>>>,
    requests: Arc<std::sync::atomic::AtomicU64>,
    last_transport: Arc<Mutex<Option<HttpTransport>>>,
    force_tcp: bool,
}

impl MtlsClient {
    fn parse_host_port(server_url: &str) -> TransportResult<(String, String, u16)> {
        let uri: Uri = server_url
            .parse()
            .map_err(|e| TransportError::Http(format!("invalid server url: {e}")))?;
        let host = uri
            .host()
            .ok_or_else(|| TransportError::Http("server url missing host".into()))?
            .trim_matches(|c| c == '[' || c == ']')
            .to_string();
        let port = uri.port_u16().unwrap_or(8443);
        Ok((server_url.trim_end_matches('/').to_string(), host, port))
    }

    fn from_parts(base_url: String, host: String, port: u16, tls_connector: TlsConnector) -> Self {
        Self {
            base_url,
            host,
            port,
            tls_connector,
            conn: Arc::new(tokio::sync::Mutex::new(None)),
            requests: Default::default(),
            last_transport: Arc::new(Mutex::new(None)),
            force_tcp: false,
        }
    }

    /// Skip QUIC and use TCP HTTP/2 (or HTTP/1.1). Used by tests that assert TCP fallback.
    #[doc(hidden)]
    pub fn with_tcp_only(mut self) -> Self {
        self.force_tcp = true;
        self
    }

    /// Last successfully negotiated HTTP transport, if a connection has been opened.
    pub fn active_transport(&self) -> Option<HttpTransport> {
        *self.last_transport.lock().unwrap()
    }

    pub fn new(
        server_url: &str,
        ca_cert_pem: &str,
        client_cert_and_key: Option<(&str, &str)>,
    ) -> TransportResult<Self> {
        let (base_url, host, port) = Self::parse_host_port(server_url)?;
        let tls_cfg = build_client_tls_config_with_trust(
            ServerTrust::CaPem(ca_cert_pem),
            client_cert_and_key,
        )?;
        Ok(Self::from_parts(
            base_url,
            host,
            port,
            TlsConnector::from(tls_cfg),
        ))
    }

    /// Connect pinning the exact server TLS leaf certificate PEM (no CA file required).
    pub fn new_pinned_leaf(
        server_url: &str,
        leaf_cert_pem: &str,
        client_cert_and_key: Option<(&str, &str)>,
    ) -> TransportResult<Self> {
        let (base_url, host, port) = Self::parse_host_port(server_url)?;
        let certs = parse_certs_pem(leaf_cert_pem)?;
        let leaf = certs
            .first()
            .ok_or_else(|| TransportError::Http("empty pinned server cert PEM".into()))?;
        let tls_cfg = build_client_tls_config_with_trust(
            ServerTrust::PinnedLeafCertDer(leaf.as_ref()),
            client_cert_and_key,
        )?;
        Ok(Self::from_parts(
            base_url,
            host,
            port,
            TlsConnector::from(tls_cfg),
        ))
    }

    /// Connect using pinned leaf certificate when available, otherwise falling back to CA PEM.
    pub fn new_auto(
        server_url: &str,
        ca_cert_pem: &str,
        pinned_leaf_cert_pem: Option<&str>,
        client_cert_and_key: Option<(&str, &str)>,
    ) -> TransportResult<Self> {
        if let Some(leaf_pem) = pinned_leaf_cert_pem.filter(|s| !s.trim().is_empty()) {
            Self::new_pinned_leaf(server_url, leaf_pem, client_cert_and_key)
        } else {
            Self::new(server_url, ca_cert_pem, client_cert_and_key)
        }
    }

    /// Connect in bootstrap capture mode (no out-of-band CA required).
    /// Returns `(client, captured_leaf_der_slot)` so the caller can channel-bind
    /// the RFC 9497 OPRF invite proof to the exact server TLS certificate hash
    /// and then pin that certificate in the keystore.
    pub fn new_bootstrap(server_url: &str) -> TransportResult<(Self, Arc<Mutex<Option<Vec<u8>>>>)> {
        let (base_url, host, port) = Self::parse_host_port(server_url)?;
        let slot: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
        let tls_cfg =
            build_client_tls_config_with_trust(ServerTrust::BootstrapCapture(slot.clone()), None)?;
        Ok((
            Self::from_parts(base_url, host, port, TlsConnector::from(tls_cfg)),
            slot,
        ))
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub async fn post_cbor<Req: serde::Serialize, Resp: for<'de> serde::Deserialize<'de>>(
        &self,
        path: &str,
        req_body: &Req,
    ) -> TransportResult<Resp> {
        let bytes = to_cbor(req_body)?;
        let resp_bytes = self
            .send_raw(Method::POST, path, "application/cbor", Bytes::from(bytes))
            .await?;
        Ok(from_cbor(&resp_bytes)?)
    }

    pub async fn post_cbor_empty<Req: serde::Serialize>(
        &self,
        path: &str,
        req_body: &Req,
    ) -> TransportResult<()> {
        let bytes = to_cbor(req_body)?;
        let _ = self
            .send_raw(Method::POST, path, "application/cbor", Bytes::from(bytes))
            .await?;
        Ok(())
    }

    pub async fn get_cbor<Resp: for<'de> serde::Deserialize<'de>>(
        &self,
        path: &str,
    ) -> TransportResult<Resp> {
        let resp_bytes = self
            .send_raw(Method::GET, path, "application/cbor", Bytes::new())
            .await?;
        Ok(from_cbor(&resp_bytes)?)
    }

    pub async fn delete_empty(&self, path: &str) -> TransportResult<()> {
        let _ = self
            .send_raw(Method::DELETE, path, "application/cbor", Bytes::new())
            .await?;
        Ok(())
    }

    pub async fn put_bytes(&self, path: &str, data: impl Into<Bytes>) -> TransportResult<()> {
        let _ = self
            .send_raw(
                Method::PUT,
                path,
                "application/octet-stream",
                data.into(),
            )
            .await?;
        Ok(())
    }

    /// Older servers have no version endpoint. Keep diagnostics off the login path.
    pub(crate) async fn server_version(&self) -> Option<String> {
        let bytes = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            self.get_bytes_limited("/v1/version", 128),
        )
        .await
        .ok()?
        .ok()?;
        let version = String::from_utf8(bytes).ok()?;
        (!version.is_empty()
            && version.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b)))
        .then_some(version)
    }

    pub async fn get_bytes(&self, path: &str) -> TransportResult<Vec<u8>> {
        let bytes = self
            .send_raw(Method::GET, path, "application/octet-stream", Bytes::new())
            .await?;
        Ok(bytes.to_vec())
    }

    /// Limit untrusted response bodies when the caller knows the maximum blob size.
    pub(crate) async fn get_bytes_limited(
        &self,
        path: &str,
        max_bytes: usize,
    ) -> TransportResult<Vec<u8>> {
        let bytes = self
            .send_raw_with_limit(
                Method::GET,
                path,
                "application/octet-stream",
                Bytes::new(),
                Some(max_bytes),
            )
            .await?;
        Ok(bytes.to_vec())
    }

    async fn drop_connection(&self) {
        *self.conn.lock().await = None;
    }

    fn connect_target(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    async fn resolve_addrs(&self) -> TransportResult<Vec<SocketAddr>> {
        let target = self.connect_target();
        let addrs: Vec<SocketAddr> = tokio::net::lookup_host(&target)
            .await
            .map_err(|e| TransportError::Http(format!("resolve {target}: {e}")))?
            .collect();
        if addrs.is_empty() {
            return Err(TransportError::Http(format!("no addresses for {target}")));
        }
        Ok(addrs)
    }

    async fn connect_quic(&self) -> TransportResult<CachedSender> {
        let tls_cfg = quic_client_tls_config(self.tls_connector.config());
        let quic_crypto = quinn::crypto::rustls::QuicClientConfig::try_from(tls_cfg)
            .map_err(|e| TransportError::Http(format!("quic client tls: {e}")))?;
        let client_config = quinn::ClientConfig::new(Arc::new(quic_crypto));

        let mut endpoint = match quinn::Endpoint::client("[::]:0".parse().unwrap()) {
            Ok(ep) => ep,
            Err(_) => quinn::Endpoint::client("0.0.0.0:0".parse().unwrap())
                .map_err(|e| TransportError::Http(format!("quic endpoint: {e}")))?,
        };
        endpoint.set_default_client_config(client_config);

        let server_name = self.host.clone();
        let mut last_err = TransportError::Http("quic unavailable".into());
        for addr in self.resolve_addrs().await? {
            debug!("Trying to connect via quic to {}", addr);
            let connecting = match endpoint.connect(addr, &server_name) {
                Ok(c) => c,
                Err(e) => {
                    info!("Failure to connect via quic to {}: {}", addr, e);
                    last_err = TransportError::Http(format!("quic connect {addr}: {e}"));
                    continue;
                }
            };
            match tokio::time::timeout(QUIC_ATTEMPT_TIMEOUT, connecting).await {
                Ok(Ok(conn)) => {
                    let quinn_conn = h3_quinn::Connection::new(conn);
                    let (mut driver, send) = h3::client::new(quinn_conn)
                        .await
                        .map_err(|e| TransportError::Http(format!("h3 handshake: {e}")))?;
                    tokio::spawn(async move {
                        let _ = std::future::poll_fn(|cx| driver.poll_close(cx)).await;
                    });
                    trace!("opened persistent h3 connection to {}", addr);
                    return Ok(CachedSender::H3(H3Sender {
                        send,
                        _endpoint: endpoint,
                    }));
                }
                Ok(Err(e)) => {
                    info!("Failure in quic handshake to {}: {}", addr, e);
                    last_err = TransportError::Http(format!("quic handshake {addr}: {e}"));
                }
                Err(_) => {
                    info!("Timeout in quic handshake to {}", addr);
                    last_err = TransportError::Http(format!("quic handshake {addr} timed out"));
                }
            }
        }
        Err(last_err)
    }

    async fn connect_tcp(&self) -> TransportResult<CachedSender> {
        let addr = self.connect_target();
        let tcp = TcpStream::connect(&addr).await?;
        let _ = tcp.set_nodelay(true);
        let server_name = ServerName::try_from(self.host.clone())
            .map_err(|e| TransportError::Http(format!("invalid TLS server name: {e}")))?;
        let tls_stream = self.tls_connector.connect(server_name, tcp).await?;

        let alpn_h2 = tls_stream
            .get_ref()
            .1
            .alpn_protocol()
            .map(|p| p == b"h2")
            .unwrap_or(false);

        let io = TokioIo::new(tls_stream);
        if alpn_h2 {
            // Grow HTTP/2 flow-control windows to the actual bandwidth-delay
            // product instead of stalling a multiplexed transfer on small windows.
            let (sender, conn) =
                hyper::client::conn::http2::Builder::new(hyper_util::rt::TokioExecutor::new())
                    .adaptive_window(true)
                    .handshake(io)
                    .await
                    .map_err(|e| TransportError::Http(format!("h2 handshake: {e}")))?;
            tokio::spawn(async move {
                let _ = conn.await;
            });
            trace!("opened persistent h2 connection");
            Ok(CachedSender::H2(sender))
        } else {
            let (sender, conn) = hyper::client::conn::http1::handshake(io)
                .await
                .map_err(|e| TransportError::Http(format!("h1 handshake: {e}")))?;
            tokio::spawn(async move {
                let _ = conn.await;
            });
            trace!("opened persistent h1 connection");
            Ok(CachedSender::H1(sender))
        }
    }

    async fn connect_sender(&self) -> TransportResult<CachedSender> {
        if !self.force_tcp {
            match self.connect_quic().await {
                Ok(sender) => {
                    *self.last_transport.lock().unwrap() = Some(HttpTransport::Http3);
                    return Ok(sender);
                }
                Err(e) => {
                    debug!("QUIC/HTTP/3 unavailable, falling back to TCP HTTP/2: {e}");
                }
            }
        }
        let sender = tokio::time::timeout(Duration::from_secs(5), self.connect_tcp()).await
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut,"server connection timed out"))??;
        *self.last_transport.lock().unwrap() = Some(sender.transport());
        Ok(sender)
    }

    fn build_request(
        &self,
        method: Method,
        path: &str,
        content_type: &str,
        body: Bytes,
    ) -> TransportResult<Request<Full<Bytes>>> {
        Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, self.connect_target())
            .header(header::CONTENT_TYPE, content_type)
            .body(Full::new(body))
            .map_err(|e| TransportError::Http(e.to_string()))
    }

    /// HTTP attempts on this client, including retries. WebSocket frames are excluded.
    pub fn request_count(&self) -> u64 {
        self.requests.load(std::sync::atomic::Ordering::Relaxed)
    }

    async fn send_raw_once(
        &self,
        method: Method,
        path: &str,
        content_type: &str,
        body: Bytes,
        max_response_bytes: Option<usize>,
    ) -> TransportResult<Bytes> {
        self.requests
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut guard = self.conn.lock().await;
        if guard.as_ref().map(CachedSender::is_closed).unwrap_or(true) {
            *guard = Some(self.connect_sender().await?);
        }
        match guard.as_mut().expect("connection just opened") {
            CachedSender::H3(session) => {
                let mut sender = session.send.clone();
                drop(guard);
                self.send_h3(
                    &mut sender,
                    method,
                    path,
                    content_type,
                    body,
                    max_response_bytes,
                )
                .await
            }
            CachedSender::H2(sender) => {
                let req = self.build_request(method, path, content_type, body)?;
                let mut sender = sender.clone();
                drop(guard);
                sender
                    .ready()
                    .await
                    .map_err(|e| TransportError::Http(format!("h2 ready: {e}")))?;
                let resp = sender
                    .send_request(req)
                    .await
                    .map_err(|e| TransportError::Http(format!("h2 send: {e}")))?;
                Self::collect_response(resp, max_response_bytes).await
            }
            CachedSender::H1(sender) => {
                let req = self.build_request(method, path, content_type, body)?;
                // HTTP/1.1 cannot multiplex: keep the connection lock until the
                // entire response has been consumed, including by concurrent callers.
                sender
                    .ready()
                    .await
                    .map_err(|e| TransportError::Http(format!("h1 ready: {e}")))?;
                let resp = sender
                    .send_request(req)
                    .await
                    .map_err(|e| TransportError::Http(format!("h1 send: {e}")))?;
                let result = Self::collect_response(resp, max_response_bytes).await;
                drop(guard);
                result
            }
        }
    }

    async fn send_h3(
        &self,
        sender: &mut h3::client::SendRequest<h3_quinn::OpenStreams, Bytes>,
        method: Method,
        path: &str,
        content_type: &str,
        body: Bytes,
        max_response_bytes: Option<usize>,
    ) -> TransportResult<Bytes> {
        let uri = format!("https://{}{}", self.connect_target(), path);
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::CONTENT_TYPE, content_type)
            .body(())
            .map_err(|e| TransportError::Http(e.to_string()))?;
        let mut stream = sender
            .send_request(req)
            .await
            .map_err(|e| TransportError::Http(format!("h3 send: {e}")))?;
        if !body.is_empty() {
            stream
                .send_data(body)
                .await
                .map_err(|e| TransportError::Http(format!("h3 body: {e}")))?;
        }
        stream
            .finish()
            .await
            .map_err(|e| TransportError::Http(format!("h3 finish: {e}")))?;
        let resp = stream
            .recv_response()
            .await
            .map_err(|e| TransportError::Http(format!("h3 response: {e}")))?;
        let status = resp.status();
        let mut collected = Vec::new();
        while let Some(mut chunk) = stream
            .recv_data()
            .await
            .map_err(|e| TransportError::Http(format!("h3 body read: {e}")))?
        {
            if let Some(max_bytes) = max_response_bytes {
                if collected.len().saturating_add(chunk.remaining()) > max_bytes {
                    return Err(TransportError::Http("body read: response too large".into()));
                }
            }
            collected.extend_from_slice(chunk.chunk());
            chunk.advance(chunk.remaining());
        }

        if !status.is_success() {
            let msg = String::from_utf8_lossy(&collected).into_owned();
            return Err(TransportError::ServerStatus(status.as_u16(), msg));
        }
        if status == StatusCode::NO_CONTENT {
            return Ok(Bytes::new());
        }
        Ok(Bytes::from(collected))
    }

    async fn collect_response(
        resp: hyper::Response<hyper::body::Incoming>,
        max_response_bytes: Option<usize>,
    ) -> TransportResult<Bytes> {
        let status = resp.status();
        let body = resp.into_body();
        let collected = if let Some(max_bytes) = max_response_bytes {
            Limited::new(body, max_bytes)
                .collect()
                .await
                .map_err(|e| TransportError::Http(format!("body read: {e}")))?
                .to_bytes()
        } else {
            body.collect()
                .await
                .map_err(|e| TransportError::Http(format!("body read: {e}")))?
                .to_bytes()
        };

        if !status.is_success() {
            let msg = String::from_utf8_lossy(&collected).into_owned();
            return Err(TransportError::ServerStatus(status.as_u16(), msg));
        }

        if status == StatusCode::NO_CONTENT {
            return Ok(Bytes::new());
        }

        Ok(collected)
    }

    async fn send_raw(
        &self,
        method: Method,
        path: &str,
        content_type: &str,
        body: Bytes,
    ) -> TransportResult<Bytes> {
        self.send_raw_with_limit(method, path, content_type, body, None)
            .await
    }

    async fn send_raw_with_limit(
        &self,
        method: Method,
        path: &str,
        content_type: &str,
        body: Bytes,
        max_response_bytes: Option<usize>,
    ) -> TransportResult<Bytes> {
        debug!("Sending request to server {} {}", method, path);
        // Bound stale keep-alive requests after a network change. Large
        // transfers and long polls retain their original time budget.
        let request = self.send_raw_once(method.clone(),path,content_type,body.clone(),max_response_bytes);
        let result = if path.starts_with("/v1/direct/") || path == "/v1/sync/append" || path.ends_with("/sigchain")
            || path.ends_with("/refs") || path == "/v1/sync/issue_seq"
            || path == "/v1/sync/fetch" || (method == Method::PUT && body.len() <= 2 * 1024 * 1024) {
            tokio::time::timeout(Duration::from_secs(15), request).await.unwrap_or_else(|_| {
                Err(TransportError::Io(std::io::Error::new(std::io::ErrorKind::TimedOut,"server request timed out")))
            })
        } else { request.await };
        match result {
            Ok(bytes) => {
                trace!("Request to server completed {}", path);
                Ok(bytes)
            }
            Err(TransportError::ServerStatus(code, msg)) => {
                Err(TransportError::ServerStatus(code, msg))
            }
            // An append may already have committed. Reconcile by event hash
            // before retrying, otherwise a lost ACK looks like a CAS failure.
            Err(first) if path == "/v1/sync/append" || matches!(first, TransportError::Io(_)) => {
                self.drop_connection().await;
                Err(first)
            }
            Err(first) => {
                debug!(
                    "retrying {} {} after connection error: {}",
                    method, path, first
                );
                self.drop_connection().await;
                let bytes = self
                    .send_raw_once(method, path, content_type, body, max_response_bytes)
                    .await?;
                trace!("Request to server completed {}", path);
                Ok(bytes)
            }
        }
    }

    pub fn tls_config_arc(&self) -> Arc<rustls::ClientConfig> {
        self.tls_connector.config().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use encollab_server::{spawn_server, ServerStore};

    #[tokio::test]
    async fn quic_first_then_tcp_http2_fallback() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let store = ServerStore::open(
            tmp.path(),
            &["localhost".into(), "127.0.0.1".into(), "::1".into()],
        )?;
        let ca = store.ca_cert_pem().to_string();
        let running = spawn_server("127.0.0.1:0".parse()?, store).await?;
        let url = format!("https://127.0.0.1:{}", running.local_addr.port());

        let client = MtlsClient::new(&url, &ca, None)?;
        assert_eq!(client.get_bytes("/v1/health").await?, b"ok");
        // An unauthenticated connection can check health but cannot read the version.
        assert_eq!(client.server_version().await, None);
        assert_eq!(client.active_transport(), Some(HttpTransport::Http3));

        let tcp = MtlsClient::new(&url, &ca, None)?.with_tcp_only();
        assert_eq!(tcp.get_bytes("/v1/health").await?, b"ok");
        assert_eq!(tcp.server_version().await, None);
        assert_eq!(tcp.active_transport(), Some(HttpTransport::Http2));
        Ok(())
    }
}
