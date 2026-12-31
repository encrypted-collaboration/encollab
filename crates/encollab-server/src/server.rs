use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use axum::Extension;
use hyper::body::Incoming;
use hyper::Request;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder as ConnBuilder;
use hyper_util::service::TowerToHyperService;
use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio_rustls::TlsAcceptor;
use tower::ServiceExt;
use tracing::{error, info, warn};

use encollab_crypto::tls::{
    build_server_quic_tls_config, build_server_tls_config, extract_identity_from_cert_der,
};

use crate::api::{build_router, AppState, PeerCertIdentity};
use crate::http3::serve_quic_endpoint;
use crate::realtime::RealtimeHub;
use crate::store::ServerStore;

pub struct RunningServer {
    pub local_addr: SocketAddr,
    pub listen_addrs: Vec<SocketAddr>,
    pub store: Arc<ServerStore>,
    pub hub: Arc<RealtimeHub>,
    connections_accepted: Arc<AtomicU64>,
    shutdown_tx: watch::Sender<bool>,
}

impl RunningServer {
    pub fn connections_accepted(&self) -> u64 {
        self.connections_accepted.load(Ordering::SeqCst)
    }

    pub fn shutdown(self) {
        let _ = self.shutdown_tx.send(true);
    }
}

fn bind_targets(bind_addr: SocketAddr) -> Vec<SocketAddr> {
    if bind_addr.ip().is_unspecified() {
        let port = bind_addr.port();
        if bind_addr.is_ipv6() {
            vec![
                SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)),
                SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)),
            ]
        } else {
            vec![
                SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)),
                SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)),
            ]
        }
    } else {
        vec![bind_addr]
    }
}

fn collect_bind_targets(bind_addrs: &[SocketAddr]) -> Vec<SocketAddr> {
    let mut targets = Vec::new();
    for bind_addr in bind_addrs {
        for target in bind_targets(*bind_addr) {
            if !targets.contains(&target) {
                targets.push(target);
            }
        }
    }
    targets
}

fn bind_tcp_listener(addr: SocketAddr) -> std::io::Result<TcpListener> {
    let domain = if addr.is_ipv4() {
        Domain::IPV4
    } else {
        Domain::IPV6
    };
    let socket = Socket::new(domain, Type::STREAM, Some(Protocol::TCP))?;
    socket.set_reuse_address(true)?;
    if addr.is_ipv6() {
        socket.set_only_v6(true)?;
    }
    socket.set_nonblocking(true)?;
    socket.bind(&addr.into())?;
    socket.listen(1024)?;
    TcpListener::from_std(socket.into())
}

fn bind_udp_socket(addr: SocketAddr) -> std::io::Result<std::net::UdpSocket> {
    let domain = if addr.is_ipv4() {
        Domain::IPV4
    } else {
        Domain::IPV6
    };
    let socket = Socket::new(domain, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    if addr.is_ipv6() {
        socket.set_only_v6(true)?;
    }
    socket.set_nonblocking(true)?;
    socket.bind(&addr.into())?;
    Ok(socket.into())
}

fn quinn_server_config(tls_cfg: Arc<rustls::ServerConfig>) -> anyhow::Result<quinn::ServerConfig> {
    let quic = quinn::crypto::rustls::QuicServerConfig::try_from(tls_cfg)
        .map_err(|e| anyhow::anyhow!("quic server tls: {e}"))?;
    Ok(quinn::ServerConfig::with_crypto(Arc::new(quic)))
}

/// Start the PQ-hybrid TLS 1.3 + mTLS server on `bind_addr` (pass port 0 for ephemeral test port).
/// Unspecified addresses (`0.0.0.0` or `[::]`) listen on both IPv4 and IPv6. TCP serves HTTP/2
/// (and HTTP/1.1 for WebSockets); UDP on the same port serves QUIC/HTTP/3.
pub async fn spawn_server(
    bind_addr: SocketAddr,
    store: Arc<ServerStore>,
) -> anyhow::Result<RunningServer> {
    spawn_server_on(&[bind_addr], store).await
}

/// Start the server on one or more bind addresses, for example `0.0.0.0:443` and `[::]:443`.
pub async fn spawn_server_on(
    bind_addrs: &[SocketAddr],
    store: Arc<ServerStore>,
) -> anyhow::Result<RunningServer> {
    if bind_addrs.is_empty() {
        anyhow::bail!("at least one bind address is required");
    }
    let tls_cfg = build_server_tls_config(
        store.ca_cert_pem(),
        store.server_cert_pem(),
        store.server_key_pem(),
    )?;
    let quic_tls_cfg = build_server_quic_tls_config(
        store.ca_cert_pem(),
        store.server_cert_pem(),
        store.server_key_pem(),
    )?;
    let acceptor = TlsAcceptor::from(tls_cfg);
    let quic_server_config = quinn_server_config(quic_tls_cfg)?;

    let mut targets = collect_bind_targets(bind_addrs);
    let mut tcp_listeners = Vec::new();
    let mut listen_addrs = Vec::new();
    let mut bound_port = bind_addrs
        .iter()
        .map(SocketAddr::port)
        .find(|port| *port != 0)
        .unwrap_or(0);
    let allow_partial =
        targets.len() > 1 || bind_addrs.iter().any(|addr| addr.ip().is_unspecified());

    for mut target in targets.drain(..) {
        if target.port() == 0 && bound_port != 0 {
            target.set_port(bound_port);
        }
        match bind_tcp_listener(target) {
            Ok(listener) => {
                let local = listener.local_addr()?;
                if bound_port == 0 {
                    bound_port = local.port();
                }
                listen_addrs.push(local);
                tcp_listeners.push(listener);
            }
            Err(e) if allow_partial => {
                warn!(
                    "skipping {} listener on {}: {}",
                    if target.is_ipv6() { "IPv6" } else { "IPv4" },
                    target,
                    e
                );
            }
            Err(e) => return Err(e.into()),
        }
    }

    if tcp_listeners.is_empty() {
        anyhow::bail!("failed to bind any TCP listen address for {bind_addrs:?}");
    }

    let local_addr = listen_addrs[0];

    let hub = Arc::new(RealtimeHub::new());
    let state = AppState {
        store: store.clone(),
        hub: hub.clone(),
    };
    let router = build_router(state);

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let connections_accepted = Arc::new(AtomicU64::new(0));

    info!(
        "encollab-server listening on https://{} (TLS 1.3 PQ-hybrid + mTLS; TCP HTTP/2 + QUIC/HTTP/3)",
        local_addr
    );
    for addr in &listen_addrs {
        info!("  TCP/UDP listen {}", addr);
    }

    for listener in tcp_listeners {
        let acceptor = acceptor.clone();
        let router = router.clone();
        let connections_accepted_loop = connections_accepted.clone();
        let mut shutdown_rx = shutdown_rx.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    changed = shutdown_rx.changed() => {
                        if changed.is_err() || *shutdown_rx.borrow() {
                            info!("encollab-server TCP listener shutting down");
                            break;
                        }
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
    }

    for addr in &listen_addrs {
        match bind_udp_socket(*addr) {
            Ok(udp) => {
                match quinn::Endpoint::new(
                    quinn::EndpointConfig::default(),
                    Some(quic_server_config.clone()),
                    udp,
                    Arc::new(quinn::TokioRuntime),
                ) {
                    Ok(endpoint) => {
                        let router = router.clone();
                        let connections_accepted = connections_accepted.clone();
                        let shutdown_rx = shutdown_rx.clone();
                        tokio::spawn(serve_quic_endpoint(
                            endpoint,
                            router,
                            connections_accepted,
                            shutdown_rx,
                        ));
                    }
                    Err(e) => {
                        warn!("QUIC endpoint failed on {}: {}", addr, e);
                    }
                }
            }
            Err(e) => {
                warn!("UDP/QUIC bind failed on {}: {}", addr, e);
            }
        }
    }

    Ok(RunningServer {
        local_addr,
        listen_addrs,
        store,
        hub,
        connections_accepted,
        shutdown_tx,
    })
}
