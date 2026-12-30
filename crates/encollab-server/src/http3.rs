use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use axum::body::Body;
use axum::Extension;
use bytes::{Buf, Bytes};
use h3::server::RequestStream;
use http_body::{Body as HttpBody, Frame};
use http_body_util::BodyExt;
use hyper::Request;
use quinn::Connection;
use tokio::sync::watch;
use tower::ServiceExt;
use tracing::{debug, error, warn};

use encollab_crypto::tls::extract_identity_from_cert_der;

use crate::api::PeerCertIdentity;

struct H3IncomingBody<S> {
    stream: RequestStream<S, Bytes>,
}

impl<S> HttpBody for H3IncomingBody<S>
where
    S: h3::quic::RecvStream,
{
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        match self.stream.poll_recv_data(cx) {
            Poll::Ready(Ok(Some(mut buf))) => {
                let chunk = buf.copy_to_bytes(buf.remaining());
                Poll::Ready(Some(Ok(Frame::data(chunk))))
            }
            Poll::Ready(Ok(None)) => Poll::Ready(None),
            Poll::Ready(Err(e)) => Poll::Ready(Some(Err(io::Error::other(e.to_string())))),
            Poll::Pending => Poll::Pending,
        }
    }
}

fn peer_identity_from_quic(
    conn: &Connection,
) -> Option<(encollab_crypto::UserId, encollab_crypto::DeviceId)> {
    let identity = conn.peer_identity()?;
    let certs = identity
        .downcast::<Vec<rustls::pki_types::CertificateDer<'static>>>()
        .ok()?;
    let leaf = certs.first()?;
    extract_identity_from_cert_der(leaf.as_ref()).ok()
}

pub async fn serve_quic_endpoint(
    endpoint: quinn::Endpoint,
    router: axum::Router,
    connections_accepted: Arc<std::sync::atomic::AtomicU64>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    loop {
        tokio::select! {
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    endpoint.close(0u32.into(), b"shutdown");
                    break;
                }
            }
            incoming = endpoint.accept() => {
                let Some(incoming) = incoming else { break; };
                connections_accepted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let router = router.clone();
                tokio::spawn(async move {
                    let conn = match incoming.await {
                        Ok(c) => c,
                        Err(e) => {
                            warn!("QUIC handshake failed: {}", e);
                            return;
                        }
                    };
                    if let Err(e) = serve_h3_connection(conn, router).await {
                        let msg = e.to_string();
                        if !msg.contains("closed") && !msg.contains("reset") {
                            error!("HTTP/3 connection error: {}", msg);
                        }
                    }
                });
            }
        }
    }
}

async fn serve_h3_connection(conn: Connection, router: axum::Router) -> anyhow::Result<()> {
    let remote_addr = conn.remote_address();
    let peer_id = peer_identity_from_quic(&conn);
    let mut h3_conn = h3::server::Connection::new(h3_quinn::Connection::new(conn)).await?;

    loop {
        match h3_conn.accept().await {
            Ok(Some(resolver)) => {
                let router = router.clone();
                let peer_id = peer_id.clone();
                tokio::spawn(async move {
                    if let Err(e) = handle_h3_request(resolver, router, peer_id).await {
                        let msg = e.to_string();
                        if !msg.contains("closed") && !msg.contains("reset") {
                            warn!("HTTP/3 request error from {}: {}", remote_addr, msg);
                        }
                    }
                });
            }
            Ok(None) => break,
            Err(e) => {
                let msg = e.to_string();
                if msg.contains("closed") || msg.contains("reset") || msg.contains("H3_NO_ERROR") {
                    debug!("HTTP/3 connection closed from {}: {}", remote_addr, msg);
                } else {
                    warn!("HTTP/3 accept error from {}: {}", remote_addr, msg);
                }
                break;
            }
        }
    }
    Ok(())
}

async fn handle_h3_request<C>(
    resolver: h3::server::RequestResolver<C, Bytes>,
    router: axum::Router,
    peer_id: Option<(encollab_crypto::UserId, encollab_crypto::DeviceId)>,
) -> anyhow::Result<()>
where
    C: h3::quic::Connection<Bytes>,
    C::BidiStream: h3::quic::BidiStream<Bytes>,
    <C::BidiStream as h3::quic::BidiStream<Bytes>>::SendStream: Send + 'static,
    <C::BidiStream as h3::quic::BidiStream<Bytes>>::RecvStream: Send + 'static,
{
    let (req, stream) = resolver.resolve_request().await?;
    let (mut send, recv) = stream.split();
    let (parts, _) = req.into_parts();
    let body = Body::new(H3IncomingBody { stream: recv });
    let mut request = Request::from_parts(parts, body);
    request
        .extensions_mut()
        .insert(PeerCertIdentity(peer_id.clone()));

    let svc = router.layer(Extension(PeerCertIdentity(peer_id)));
    let response = svc.oneshot(request).await.unwrap_or_else(|e| match e {});

    let (parts, mut body) = response.into_parts();
    let resp = hyper::Response::from_parts(parts, ());
    send.send_response(resp).await?;

    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|e| anyhow::anyhow!("response body: {e}"))?;
        if let Ok(data) = frame.into_data() {
            if !data.is_empty() {
                send.send_data(data).await?;
            }
        }
    }
    send.finish().await?;
    Ok(())
}
