use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use axum::Extension;
use hyper::body::Incoming;
use hyper::Request;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder as ConnBuilder;
use hyper_util::service::TowerToHyperService;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tower::ServiceExt;
use tracing::{error, info, warn};

use encollab_crypto::tls::{build_server_tls_config, extract_identity_from_cert_der};

use crate::api::{build_router, AppState, PeerCertIdentity};
use crate::realtime::RealtimeHub;
use crate::store::ServerStore;

pub struct RunningServer {
    pub local_addr: SocketAddr,
    pub store: Arc<ServerStore>,
    pub hub: Arc<RealtimeHub>,
    connections_accepted: Arc<AtomicU64>,
    shutdown_tx: tokio::sync::oneshot::Sender<()>,
}

impl RunningServer {
    pub fn connections_accepted(&self) -> u64 {
        self.connections_accepted.load(Ordering::SeqCst)
    }

    pub fn shutdown(self) {
        let _ = self.shutdown_tx.send(());
    }
}

/// Start the PQ-hybrid TLS 1.3 + mTLS server on `bind_addr` (pass port 0 for ephemeral test port).
pub async fn spawn_server(
    bind_addr: SocketAddr,
    store: Arc<ServerStore>,
) -> anyhow::Result<RunningServer> {
    let tls_cfg = build_server_tls_config(
        store.ca_cert_pem(),
        store.server_cert_pem(),
        store.server_key_pem(),
    )?;
    let acceptor = TlsAcceptor::from(tls_cfg);
    let listener = TcpListener::bind(bind_addr).await?;
    let local_addr = listener.local_addr()?;

    let hub = Arc::new(RealtimeHub::new());
    let state = AppState {
        store: store.clone(),
        hub: hub.clone(),
    };
    let router = build_router(state);

    let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let connections_accepted = Arc::new(AtomicU64::new(0));
    let connections_accepted_loop = connections_accepted.clone();

    info!(
        "encollab-server listening on https://{} (TLS 1.3 PQ-hybrid + mTLS)",
        local_addr
    );

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => {
                    info!("encollab-server shutting down");
                    break;
                }
                accept_res = listener.accept() => {
                    let (stream, remote_addr) = match accept_res {
                        Ok(pair) => pair,
                        Err(e) => {
                            warn!("TCP accept error: {}", e);
                            continue;
                        }
                    };
                    connections_accepted_loop.fetch_add(1, Ordering::SeqCst);
                    let acceptor = acceptor.clone();
                    let router = router.clone();
                    tokio::spawn(async move {
                        let _ = stream.set_nodelay(true);
                        let tls_stream = match acceptor.accept(stream).await {
                            Ok(s) => s,
                            Err(e) => {
                                warn!("TLS handshake failed from {}: {}", remote_addr, e);
                                return;
                            }
                        };
                        let peer_id = tls_stream
                            .get_ref()
                            .1
                            .peer_certificates()
                            .and_then(|certs| certs.first())
                            .and_then(|cert| extract_identity_from_cert_der(cert.as_ref()).ok());

                        let svc = router.layer(Extension(PeerCertIdentity(peer_id)));
                        let hyper_svc = TowerToHyperService::new(svc.map_request(|req: Request<Incoming>| {
                            req.map(axum::body::Body::new)
                        }));

                        let io = TokioIo::new(tls_stream);
                        let mut builder = ConnBuilder::new(TokioExecutor::new());
                        // Let upload streams grow their receive windows on high-BDP links.
                        builder.http2().adaptive_window(true);
                        if let Err(e) = builder.serve_connection_with_upgrades(io, hyper_svc)
                            .await
                        {
                            let msg = e.to_string();
                            if !msg.contains("connection closed") && !msg.contains("reset") {
                                error!("connection error from {}: {}", remote_addr, msg);
                            }
                        }
                    });
                }
            }
        }
    });

    Ok(RunningServer {
        local_addr,
        store,
        hub,
        connections_accepted,
        shutdown_tx,
    })
}
