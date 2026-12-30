use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::http::{header, Method, Request, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tracing::{debug, trace};

use encollab_crypto::tls::{build_client_tls_config_with_trust, parse_certs_pem, ServerTrust};
use encollab_crypto::{from_cbor, to_cbor};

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
    H2(hyper::client::conn::http2::SendRequest<Full<Bytes>>),
    H1(hyper::client::conn::http1::SendRequest<Full<Bytes>>),
}

impl CachedSender {
    fn is_closed(&self) -> bool {
        match self {
            Self::H2(sender) => sender.is_closed(),
            Self::H1(sender) => sender.is_closed(),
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
}

impl MtlsClient {
    fn parse_host_port(server_url: &str) -> TransportResult<(String, String, u16)> {
        let uri: Uri = server_url
            .parse()
            .map_err(|e| TransportError::Http(format!("invalid server url: {e}")))?;
        let host = uri
            .host()
            .ok_or_else(|| TransportError::Http("server url missing host".into()))?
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
        }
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

    async fn connect_sender(&self) -> TransportResult<CachedSender> {
        let addr = format!("{}:{}", self.host, self.port);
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
            let (sender, conn) = hyper::client::conn::http2::Builder::new(
                hyper_util::rt::TokioExecutor::new(),
            )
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
            .header(header::HOST, format!("{}:{}", self.host, self.port))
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
        self.requests.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let req = self.build_request(method, path, content_type, body)?;
        let mut guard = self.conn.lock().await;
        if guard.as_ref().map(CachedSender::is_closed).unwrap_or(true) {
            *guard = Some(self.connect_sender().await?);
        }
        match guard.as_mut().expect("connection just opened") {
            CachedSender::H2(sender) => {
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
        match self
            .send_raw_once(
                method.clone(),
                path,
                content_type,
                body.clone(),
                max_response_bytes,
            )
            .await
        {
            Ok(bytes) => {
                trace!("Request to server completed {}", path);
                Ok(bytes)
            }
            Err(TransportError::ServerStatus(code, msg)) => {
                Err(TransportError::ServerStatus(code, msg))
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
