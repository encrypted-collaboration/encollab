use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use axum::extract::State;
use axum::http::{header, StatusCode, HeaderMap};
use axum::middleware;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tower::ServiceExt;

use encollab_crypto::UserId;
use encollab_proto::SpaceId;

use crate::engine::{keystore_has_no_passphrase, ClientEngine};
use crate::realtime_client::RealtimeHandle;
use crate::web_ui::{build_web_ui_router_with_state, csp_middleware, WebAssets, WebUiState};

#[derive(Clone)]
struct PendingPaperKey {
    user_id: String,
    server_role: String,
    paper_key: String,
}

#[derive(Clone)]
struct ManagedState {
    data_dir: PathBuf,
    default_server_url: Option<String>,
    ca_cert_pem: Option<String>,
    assets: WebAssets,
    inner: Arc<RwLock<Option<(ClientEngine, Router, Arc<RwLock<Option<RealtimeHandle>>>)>>>,
    session: Arc<AtomicU64>,
    pending_paper: Arc<RwLock<Option<PendingPaperKey>>>,
}

impl ManagedState {
    async fn activate(&self, engine: ClientEngine) {
        let session_gen = self.session.fetch_add(1, Ordering::SeqCst) + 1;
        #[cfg(target_os = "android")]
        let mut changes = ANDROID_ACTIVE.subscribe();
        #[cfg(target_os = "android")]
        let engine = {
            let mut engine = engine;
            engine.android_session = Some((self.session.clone(), session_gen));
            android_event("unlocked", "");
            ANDROID_ACTIVE.send_modify(|_| {});
            engine
        };
        let rt_slot: Arc<RwLock<Option<RealtimeHandle>>> = Arc::new(RwLock::new(None));
        let router = build_web_ui_router_with_state(WebUiState {
            engine: engine.clone(),
            realtime: rt_slot.clone(),
            assets: self.assets.clone(),
            require_auth: true,
        });
        *self.inner.write().unwrap() = Some((engine.clone(), router, rt_slot.clone()));
        let self_session = self.session.clone();
        let (live, generation) = (rt_slot.clone(), self.session.clone());
        let session = self.session.clone();
        engine.spawn_reminder_loop(move || session.load(Ordering::SeqCst) == session_gen);

        let connect = move || {
            let engine = engine.clone();
            let rt_slot = rt_slot.clone();
            let session = self_session.clone();
            async move {
                let personal = SpaceId::Personal(engine.user_id());
                let mut teams = engine.cached_my_teams().unwrap_or_default();
                if let Ok(fresh) = engine.list_my_teams().await {
                    if fresh.len() != teams.len()
                        || fresh
                            .iter()
                            .any(|m| !teams.iter().any(|c| c.team_id == m.team_id))
                    {
                        engine.notify_ui("membership_changed", &engine.user_id().encode());
                    }
                    teams = fresh;
                }

                let connection = RealtimeHandle::connect(engine.clone());
                let connection = tokio::time::timeout(std::time::Duration::from_secs(30), connection)
                    .await.ok().and_then(Result::ok);
                if let Some(h) = connection {
                    let mut slot = rt_slot.write().unwrap();
                    if session.load(Ordering::SeqCst) != session_gen {
                        h.close();
                        return;
                    }
                    *slot = Some(h.clone());
                    drop(slot);
                    // The local UI WebSocket can outlive the server connection.
                    engine.notify_ui("direct_resync", &engine.user_id().encode());
                }
                let handle = rt_slot.read().unwrap().clone();
                if let Some(h) = handle {
                    h.subscribe_space(personal);
                    for m in &teams {
                        h.watch_team(&engine, m.team_id).await;
                    }
                }

                if let Ok((applied, rejected)) = engine.sync_space(personal).await {
                    if rejected == 0 {
                        if let Err(e) = engine.sync_accepted_contacts().await {
                            tracing::warn!("Could not publish accepted contacts: {e}");
                        }
                    }
                    if applied > 0 {
                        engine.notify_ui("event", &personal.as_str_id());
                    }
                }
                for m in teams {
                    let space = SpaceId::Team(m.team_id);
                    if let Ok((applied, _)) = engine.sync_space(space).await {
                        let handle = rt_slot.read().unwrap().clone();
                        if let Some(h) = handle {
                            h.watch_team(&engine, m.team_id).await;
                        }
                        if applied > 0 {
                            engine.notify_ui("membership_changed", &m.team_id.encode());
                        }
                    }
                }
            }
        };
        #[cfg(not(target_os = "android"))]
        tokio::spawn(async move {
            use std::time::Duration;
            let mut retry = 2;
            while generation.load(Ordering::SeqCst) == session_gen {
                connect().await;
                while generation.load(Ordering::SeqCst) == session_gen
                    && live.read().unwrap().as_ref().is_some_and(RealtimeHandle::connected) {
                    retry = 2;
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
                if let Some(h) = live.write().unwrap().take() { h.close(); }
                if generation.load(Ordering::SeqCst) != session_gen { break; }
                tokio::time::sleep(Duration::from_secs(retry)).await;
                retry = (retry * 2).min(60);
            }
        });
        #[cfg(target_os = "android")]
        tokio::spawn(async move {
            use std::time::Duration;
            let mut retry = 2;
            'reconnect: loop {
                if let Some(h) = live.write().unwrap().take() { h.close(); }
                if generation.load(Ordering::SeqCst) != session_gen { break; }
                if !*changes.borrow_and_update() {
                    if changes.changed().await.is_err() { break; }
                    continue;
                }
                tokio::select! {
                    _ = changes.changed() => continue,
                    _ = connect() => {}
                }
                while live.read().unwrap().as_ref().is_some_and(RealtimeHandle::connected) {
                    retry = 2;
                    tokio::select! {
                        _ = changes.changed() => continue 'reconnect,
                        _ = tokio::time::sleep(Duration::from_secs(5)) => {}
                    }
                }
                if changes.has_changed().unwrap_or(true) { continue; }
                tokio::select! {
                    _ = changes.changed() => retry = 2,
                    _ = tokio::time::sleep(Duration::from_secs(retry)) => retry = (retry * 2).min(60),
                }
            }
        });
    }
}

#[derive(Serialize)]
struct SetupStatus {
    unlocked: bool,
    has_keystore: bool,
    needs_passphrase: bool,
    autounlock_enabled: bool,
    paper_key_pending: bool,
    paper_key: Option<String>,
    paper_user_id: Option<String>,
    paper_role: Option<String>,
    default_server_url: Option<String>,
    version: String,
}

#[derive(Deserialize)]
struct UnlockReq {
    passphrase: String,
    #[serde(default)]
    remember_unlocked: Option<bool>,
}

#[derive(Deserialize)]
struct RegisterReq {
    server_url: String,
    invite_code: String,
    display_name: String,
    #[serde(default)]
    passphrase: String,
}

#[derive(Serialize)]
struct RegisterResp {
    user_id: String,
    device_id: String,
    server_role: String,
    paper_key: String,
}

fn ui_url(addr: SocketAddr) -> String {
    let host = if addr.ip().is_unspecified() {
        "127.0.0.1".to_string()
    } else {
        addr.ip().to_string()
    };
    format!("http://{host}:{}", addr.port())
}

fn browser_open_supported() -> bool {
    if cfg!(target_os = "android") {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some()
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

pub fn open_browser(url: &str) {
    if !browser_open_supported() {
        tracing::info!("Skipping browser open (no graphical display)");
        return;
    }
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let result = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let result = std::process::Command::new("xdg-open").arg(url).spawn();
    if let Err(e) = result {
        tracing::warn!("Could not open the browser automatically: {e}");
    }
}

async fn probe_existing_ui(bind_addr: SocketAddr) -> bool {
    let connect_addr = if bind_addr.ip().is_unspecified() {
        SocketAddr::from(([127, 0, 0, 1], bind_addr.port()))
    } else {
        bind_addr
    };
    let Ok(mut stream) = tokio::net::TcpStream::connect(connect_addr).await else {
        return false;
    };
    let req =
        format!("GET /setup/status HTTP/1.1\r\nHost: {connect_addr}\r\nConnection: close\r\n\r\n");
    if stream.write_all(req.as_bytes()).await.is_err() {
        return false;
    }
    let mut buf = vec![0u8; 2048];
    let Ok(n) = stream.read(&mut buf).await else {
        return false;
    };
    let body = String::from_utf8_lossy(&buf[..n]);
    body.contains("\"has_keystore\"") && body.contains("\"version\"")
}

fn unlock_engine(data_dir: &PathBuf, passphrase: &str, url: String) -> anyhow::Result<ClientEngine> {
    if !passphrase.is_empty() {
        return ClientEngine::open_existing(data_dir, passphrase, url);
    }
    if data_dir.join("autounlock.key").exists() {
        return ClientEngine::open_autounlock(data_dir, url);
    }
    ClientEngine::open_existing(data_dir, passphrase, url)
}

fn unlock_error_message(err: impl std::fmt::Display) -> String {
    let raw = err.to_string();
    if raw.to_lowercase().contains("aead") || raw.to_lowercase().contains("decrypt") {
        "Could not unlock this device. Check the passphrase, or recover with your 24-word paper key.".into()
    } else {
        format!("Could not unlock this device: {raw}")
    }
}

pub async fn serve_managed_web_ui(
    data_dir: PathBuf,
    bind_addr: SocketAddr,
    default_server_url: Option<String>,
    ca_cert_pem: Option<String>,
    initial_passphrase: Option<String>,
    web_dir: Option<PathBuf>,
    open_browser_on_start: bool,
) -> anyhow::Result<()> {
    let app = managed_router(
        data_dir, bind_addr, default_server_url, ca_cert_pem, initial_passphrase, web_dir.clone(),
    ).await?;
    let url = ui_url(bind_addr);
    let listener = match TcpListener::bind(bind_addr).await {
        Ok(listener) => listener,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            if probe_existing_ui(bind_addr).await {
                println!("encollab-client is already running at {url}");
                if open_browser_on_start {
                    open_browser(&url);
                }
                return Ok(());
            }
            return Err(e.into());
        }
        Err(e) => return Err(e.into()),
    };
    let local_addr = listener.local_addr()?;
    let url = ui_url(local_addr);
    println!(
        "encollab-client Web UI & Git Smart HTTP bridge listening on {url} (web_dir={web_dir:?})"
    );
    println!("Open {url}");
    if open_browser_on_start {
        open_browser(&url);
    }
    axum::serve(listener, app).await?;
    Ok(())
}

async fn serve_favicon(State(st): State<ManagedState>) -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "image/svg+xml")],
        st.assets.load("favicon.svg"),
    )
}

async fn serve_onboarding_css(State(st): State<ManagedState>) -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        st.assets.load("onboarding.css"),
    )
}

async fn serve_onboarding_js(State(st): State<ManagedState>) -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        st.assets.load("onboarding.js"),
    )
}

async fn setup_status(State(st): State<ManagedState>) -> Json<SetupStatus> {
    let unlocked = st.inner.read().unwrap().is_some();
    let has_keystore = st.data_dir.join("keystore.enc").exists();
    let pending = st.pending_paper.read().unwrap().clone();
    Json(SetupStatus {
        unlocked,
        has_keystore,
        needs_passphrase: has_keystore && !keystore_has_no_passphrase(&st.data_dir),
        autounlock_enabled: st.data_dir.join("autounlock.key").exists(),
        paper_key_pending: pending.is_some(),
        paper_key: pending.as_ref().map(|p| p.paper_key.clone()),
        paper_user_id: pending.as_ref().map(|p| p.user_id.clone()),
        paper_role: pending.as_ref().map(|p| p.server_role.clone()),
        default_server_url: st.default_server_url.clone(),
        version: crate::web_ui::APP_VERSION.to_string(),
    })
}

fn session_cookie_header(token: &str) -> axum::http::HeaderValue {
    axum::http::HeaderValue::from_str(&format!(
        "encollab_session={token}; Path=/; HttpOnly; SameSite=Strict"
    ))
    .unwrap()
}

async fn setup_unlock(
    State(st): State<ManagedState>,
    headers: HeaderMap,
    Json(req): Json<UnlockReq>,
) -> Result<Response, (StatusCode, String)> {
    let host = headers.get(header::HOST).unwrap().to_str().unwrap();
    let url = "http://".to_string() + host + "/";
    let engine = unlock_engine(&st.data_dir, &req.passphrase, url)
        .map_err(|e| (StatusCode::UNAUTHORIZED, unlock_error_message(e)))?;
    if keystore_has_no_passphrase(&st.data_dir) {
        let _ = engine.enable_autounlock();
    } else if let Some(rem) = req.remember_unlocked {
        if rem {
            let _ = engine.enable_autounlock();
        } else {
            let _ = engine.disable_autounlock();
        }
    }
    let token = engine.local_api_token();
    st.activate(engine).await;
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, session_cookie_header(&token))],
    )
        .into_response())
}

async fn setup_register(
    State(st): State<ManagedState>,
    headers: HeaderMap,
    Json(req): Json<RegisterReq>,
) -> Result<Response, (StatusCode, String)> {
    let host = headers.get(header::HOST).unwrap().to_str().unwrap();
    let url = "http://".to_string() + host + "/";
    let (engine, paper_key) = ClientEngine::register_with_invite_opt_ca(
        &st.data_dir,
        &req.server_url,
        st.ca_cert_pem.as_deref(),
        &req.invite_code,
        &req.display_name,
        &req.passphrase,
        url,
    )
    .await
    .map_err(|e| (StatusCode::BAD_REQUEST, format!("Registration failed: {e}")))?;

    let token = engine.local_api_token();
    let resp = RegisterResp {
        user_id: engine.user_id().encode(),
        device_id: engine.device_id().encode(),
        server_role: format!("{:?}", engine.server_role()),
        paper_key: paper_key.clone(),
    };
    *st.pending_paper.write().unwrap() = Some(PendingPaperKey {
        user_id: resp.user_id.clone(),
        server_role: resp.server_role.clone(),
        paper_key,
    });
    st.activate(engine).await;
    Ok((
        StatusCode::OK,
        [(header::SET_COOKIE, session_cookie_header(&token))],
        Json(resp),
    )
        .into_response())
}

async fn setup_paper_key_ack(State(st): State<ManagedState>) -> StatusCode {
    *st.pending_paper.write().unwrap() = None;
    StatusCode::NO_CONTENT
}

async fn setup_lock(State(st): State<ManagedState>) -> Response {
    st.session.fetch_add(1, Ordering::SeqCst);
    #[cfg(target_os = "android")]
    {
        ANDROID_ACTIVE.send_modify(|_| {});
        android_event("locked", "");
    }
    let old = st.inner.write().unwrap().take();
    if let Some((_, _, rt_slot)) = old {
        if let Some(rt) = rt_slot.write().unwrap().take() {
            rt.close();
        }
    }
    (
        StatusCode::NO_CONTENT,
        [(
            header::SET_COOKIE,
            axum::http::HeaderValue::from_static(
                "encollab_session=; Path=/; Max-Age=0; HttpOnly; SameSite=Strict",
            ),
        )],
    )
        .into_response()
}

#[derive(Deserialize)]
struct RecoverReq {
    server_url: String,
    user_id: String,
    paper_key: String,
    display_name: String,
    #[serde(default)]
    passphrase: String,
}

async fn setup_recover(
    State(st): State<ManagedState>,
    headers: HeaderMap,
    Json(req): Json<RecoverReq>,
) -> Result<Response, (StatusCode, String)> {
    let host = headers.get(header::HOST).unwrap().to_str().unwrap();
    let url = "http://".to_string() + host + "/";
    let uid = UserId::decode(&req.user_id).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let engine = ClientEngine::recover_with_paper_key_opt_ca(
        &st.data_dir,
        &req.server_url,
        st.ca_cert_pem.as_deref(),
        uid,
        &req.paper_key,
        &req.display_name,
        &req.passphrase,
        url,
    )
    .await
    .map_err(|e| (StatusCode::BAD_REQUEST, format!("Recovery failed: {e}")))?;
    let token = engine.local_api_token();
    let uid_s = engine.user_id().encode();
    let did_s = engine.device_id().encode();
    st.activate(engine).await;
    Ok((
        StatusCode::OK,
        [(header::SET_COOKIE, session_cookie_header(&token))],
        Json(serde_json::json!({ "user_id": uid_s, "device_id": did_s })),
    )
        .into_response())
}

#[derive(Deserialize)]
struct PairRequestReq {
    server_url: String,
    user_id: String,
}

async fn setup_pair_request(
    State(st): State<ManagedState>,
    Json(req): Json<PairRequestReq>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let uid = UserId::decode(&req.user_id).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let (request_b64, sas_code) = ClientEngine::create_pairing_request_opt_ca(
        &st.data_dir,
        &req.server_url,
        st.ca_cert_pem.as_deref(),
        uid,
    )
    .await
    .map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            format!("Pairing request failed: {e}"),
        )
    })?;
    Ok(Json(
        serde_json::json!({ "request_b64": request_b64, "sas_code": sas_code }),
    ))
}

#[derive(Deserialize)]
struct PairCompleteReq {
    server_url: String,
    approval_b64: String,
    #[serde(default)]
    passphrase: String,
}

async fn setup_pair_complete(
    State(st): State<ManagedState>,
    headers: HeaderMap,
    Json(req): Json<PairCompleteReq>,
) -> Result<Response, (StatusCode, String)> {
    let host = headers.get(header::HOST).unwrap().to_str().unwrap();
    let url = "http://".to_string() + host + "/";
    let engine = ClientEngine::complete_pairing_request_opt_ca(
        &st.data_dir,
        &req.server_url,
        st.ca_cert_pem.as_deref(),
        &req.approval_b64,
        &req.passphrase,
        url,
    )
    .map_err(|e| (StatusCode::BAD_REQUEST, format!("Pairing failed: {e}")))?;
    let token = engine.local_api_token();
    let uid_s = engine.user_id().encode();
    let did_s = engine.device_id().encode();
    st.activate(engine).await;
    Ok((
        StatusCode::OK,
        [(header::SET_COOKIE, session_cookie_header(&token))],
        Json(serde_json::json!({ "user_id": uid_s, "device_id": did_s })),
    )
        .into_response())
}

async fn dispatch_to_unlocked_or_onboarding(
    State(st): State<ManagedState>,
    req: axum::extract::Request,
) -> Response {
    let paper_pending = st.pending_paper.read().unwrap().is_some();
    if paper_pending {
        return Html(st.assets.load("onboarding.html")).into_response();
    }
    let maybe = st
        .inner
        .read()
        .unwrap()
        .as_ref()
        .map(|(e, r, _)| (e.local_api_token(), r.clone()));
    if let Some((token, router)) = maybe {
        let is_root = req.uri().path() == "/";
        let mut resp = match router.oneshot(req).await {
            Ok(resp) => resp,
            Err(infallible) => match infallible {},
        };
        if is_root {
            resp.headers_mut()
                .append(header::SET_COOKIE, session_cookie_header(&token));
        }
        resp
    } else {
        Html(st.assets.load("onboarding.html")).into_response()
    }
}

async fn managed_router(
    data_dir: PathBuf,
    bind_addr: SocketAddr,
    default_server_url: Option<String>,
    ca_cert_pem: Option<String>,
    initial_passphrase: Option<String>,
    web_dir: Option<PathBuf>,
) -> anyhow::Result<Router> {
    std::fs::create_dir_all(&data_dir)?;
    let state = ManagedState {
        data_dir: data_dir.clone(),
        default_server_url,
        ca_cert_pem,
        assets: WebAssets {
            web_dir: web_dir.clone(),
        },
        inner: Arc::new(RwLock::new(None)),
        session: Arc::new(AtomicU64::new(0)),
        pending_paper: Arc::new(RwLock::new(None)),
    };
    let url = ui_url(bind_addr);

    if let Some(pass) = initial_passphrase {
        if data_dir.join("keystore.enc").exists() {
            let engine = ClientEngine::open_existing(&data_dir, &pass, url.clone())?;
            state.activate(engine).await;
        }
    } else if data_dir.join("keystore.enc").exists() && data_dir.join("autounlock.key").exists() {
        match ClientEngine::open_autounlock(&data_dir, url.clone()) {
            Ok(engine) => {
                tracing::info!("Auto-unlocked keystore from trusted endpoint keyfile");
                state.activate(engine).await;
            }
            Err(e) => {
                tracing::warn!("Failed auto-unlock (falling back to passphrase prompt): {e}");
            }
        }
    }

    let app = Router::new()
        .route("/setup/status", get(setup_status))
        .route("/setup/unlock", post(setup_unlock))
        .route("/setup/lock", post(setup_lock))
        .route("/setup/register", post(setup_register))
        .route("/setup/recover", post(setup_recover))
        .route("/setup/pair/scan", post(scan_pair_qr))
        .route("/setup/pair/qr", post(join_qr))
        .route("/setup/pair/request", post(setup_pair_request))
        .route("/setup/pair/complete", post(setup_pair_complete))
        .route("/setup/paper-key-ack", post(setup_paper_key_ack))
        .route("/favicon.svg", get(serve_favicon))
        .route("/assets/onboarding.css", get(serve_onboarding_css))
        .route("/assets/onboarding.js", get(serve_onboarding_js))
        .fallback(dispatch_to_unlocked_or_onboarding)
        .layer(middleware::from_fn(csp_middleware))
        .with_state(state);

    Ok(app)
}

/// Used by the embedded Android runtime. Protect even pre-login and fallback routes.
#[cfg(any(target_os = "android", test))]
pub async fn android_router(
    data_dir: PathBuf,
    addr: SocketAddr,
    secret: String,
) -> anyhow::Result<Router> {
    anyhow::ensure!(addr.ip().is_loopback() && addr.port() != 0);
    anyhow::ensure!(secret.len() == 64 && secret.bytes().all(|b| b.is_ascii_hexdigit()));
    let host = addr.to_string();
    let cookie = format!("encollab_android={secret}");
    let app = managed_router(data_dir, addr, None, None, None, None).await?;
    Ok(app.layer(middleware::from_fn(
        move |req: axum::extract::Request, next: middleware::Next| {
            let headers = req.headers();
            let allowed = headers.get(header::HOST).and_then(|v| v.to_str().ok())
                == Some(host.as_str())
                && headers.get_all(header::COOKIE).iter()
                    .filter_map(|v| v.to_str().ok())
                    .flat_map(|v| v.split(';'))
                    .any(|part| part.trim() == cookie.as_str());
            async move {
                if !allowed {
                    return StatusCode::FORBIDDEN.into_response();
                }
                let mut response = next.run(req).await;
                response.headers_mut().insert(header::CACHE_CONTROL,
                    header::HeaderValue::from_static("no-store"));
                response
            }
        },
    )))
}

#[cfg(test)]
mod android_tests {
    use super::*;

    #[tokio::test]
    async fn android_requires_process_cookie_before_setup_and_dispatch() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let addr = "127.0.0.1:41234".parse()?;
        let secret = "ab".repeat(32);
        let app = android_router(dir.clone(), addr, secret.clone()).await?;
        for path in ["/", "/setup/status", "/api/ws", "/assets/onboarding.js"] {
            for (host, token, permitted) in [
                ("127.0.0.1:41234", "", false),
                ("127.0.0.1:41234", "wrong", false),
                ("other.invalid", secret.as_str(), false),
                ("127.0.0.1:41234", secret.as_str(), true),
            ] {
                let req = axum::http::Request::builder().uri(path)
                    .header(header::HOST, host)
                    .header(header::COOKIE, format!("other=1; encollab_android={token}"))
                    .body(axum::body::Body::empty())?;
                let res = app.clone().oneshot(req).await.unwrap();
                assert_eq!(res.status() == StatusCode::OK, permitted, "{path}");
            }
        }
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}

#[cfg(target_os = "android")]
pub static ANDROID_ACTIVE: std::sync::LazyLock<tokio::sync::watch::Sender<bool>> =
    std::sync::LazyLock::new(|| tokio::sync::watch::channel(false).0);

#[cfg(target_os = "android")]
pub static ANDROID_CALLBACK: std::sync::OnceLock<Box<dyn Fn(&str, &str) + Send + Sync>> =
    std::sync::OnceLock::new();

#[cfg(target_os = "android")]
pub(crate) fn android_event(kind: &str, route: &str) {
    if let Some(callback) = ANDROID_CALLBACK.get() { callback(kind, route); }
}

#[derive(Deserialize, serde::Serialize)]
struct PairCode {
    version: String,
    user_id: String,
    server_url: String,
    token: String,
    pin: String,
    expires: i64,
}

impl PairCode {
    fn validate(&self) -> anyhow::Result<UserId> {
        let uri: axum::http::Uri = self.server_url.parse()?;
        anyhow::ensure!(self.version == "encollab-1" && uri.scheme_str() == Some("https")
            && uri.host().is_some() && uri.path() == "/" && uri.query().is_none()
            && !self.server_url.contains('@') && self.token.len() == 64 && self.pin.len() == 64,
            "Invalid pairing QR");
        let now = chrono::Utc::now().timestamp();
        anyhow::ensure!(self.expires > now && self.expires <= now + 210, "QR expired or clock incorrect");
        Ok(UserId::decode(&self.user_id)?)
    }
}

#[derive(Deserialize)]
struct ScanSize { width: usize, height: usize }

async fn scan_pair_qr(axum::extract::Query(size): axum::extract::Query<ScanSize>, pixels: axum::body::Bytes)
    -> Result<Json<PairCode>, (StatusCode,String)> {
    let (w,h) = (size.width,size.height);
    let bad = || (StatusCode::BAD_REQUEST, "Select a clear image of a valid pairing QR".to_string());
    if !(32..=1280).contains(&w) || !(32..=1280).contains(&h) || w*h != pixels.len() { return Err(bad()); }
    let code = tokio::task::spawn_blocking(move || {
        let mut image = rqrr::PreparedImage::prepare_from_greyscale(w,h,|x,y| pixels[y*w+x]);
        image.detect_grids().into_iter().find_map(|grid| {
            let (_, raw) = grid.decode().ok()?;
            serde_json::from_str::<PairCode>(&raw).ok()
        })
    }).await.map_err(|_| bad())?.ok_or_else(bad)?;
    code.validate().map_err(|e| (StatusCode::BAD_REQUEST,e.to_string()))?;
    Ok(Json(code))
}

#[derive(Deserialize)]
struct JoinQr { code: PairCode, start: bool }

async fn join_qr(State(st): State<ManagedState>, Json(input): Json<JoinQr>)
    -> Result<Json<serde_json::Value>,(StatusCode,String)> {
    join_qr_inner(st,input).await.map(Json).map_err(|e| (StatusCode::BAD_REQUEST,e.to_string()))
}

async fn join_qr_inner(st: ManagedState, input: JoinQr) -> anyhow::Result<serde_json::Value> {
    use crate::transport::MtlsClient;
    let code = input.code;
    let uid = code.validate()?;
    let route = "/v1/auth/qr";
    // Never send the token over the unauthenticated bootstrap connection.
    let bootstrap = match st.ca_cert_pem.as_deref().filter(|s| !s.is_empty()) {
        Some(ca) => MtlsClient::new(&code.server_url, ca, None)?,
        None => MtlsClient::new_bootstrap(&code.server_url)?.0,
    };
    let pem: String = bootstrap.post_cbor(route, &("certificate","","")).await?;
    anyhow::ensure!(blake3::hash(pem.as_bytes()).to_hex().to_string() == code.pin, "QR server certificate mismatch");
    let client = MtlsClient::new_pinned_leaf(&code.server_url,&pem,None)?;
    if input.start {
        let (request, sas) = ClientEngine::pairing_request_with_pin(&st.data_dir,&code.server_url,None,uid,Some(&pem)).await?;
        let _: String = client.post_cbor(route, &("claim",&code.token,&request)).await?;
        Ok(serde_json::json!({"request":request,"sas":sas}))
    } else {
        let approval: String = client.post_cbor(route, &("receive",&code.token,"")).await?;
        Ok(serde_json::json!({"approval":approval}))
    }
}

#[cfg(test)]
#[tokio::test]
async fn pairing_image_roundtrip_and_expiry() {
    let raw = serde_json::json!({
        "version":"encollab-1", "user_id":UserId([7;32]).encode(),
        "token":"a".repeat(64), "pin":"b".repeat(64), "server_url":"https://localhost:8443",
        "expires":chrono::Utc::now().timestamp()+180,
    });
    let qr = qrcode::QrCode::new(raw.to_string()).unwrap();
    let w = (qr.width()+8)*6;
    let mut pixels = vec![255u8;w*w];
    for y in 24..w-24 {
        for x in 24..w-24 {
            if qr[(x/6-4,y/6-4)] == qrcode::Color::Dark { pixels[y*w+x] = 0; }
        }
    }
    let Json(mut code) = scan_pair_qr(axum::extract::Query(ScanSize {width:w,height:w}),pixels.into()).await.unwrap();
    assert_eq!(code.user_id,UserId([7;32]).encode());
    code.expires = chrono::Utc::now().timestamp()-1;
    assert!(code.validate().is_err());
}

#[cfg(test)]
#[tokio::test]
async fn qr_pairing_through_both_local_routers() -> anyhow::Result<()> {
    use axum::body::{to_bytes, Body};
    use encollab_server::{ServerStore, spawn_server};
    use serde_json::{json, Value};
    use tower::ServiceExt;

    async fn post_json(app: &Router, path: &str, data: Value) -> anyhow::Result<Value> {
        let request = axum::http::Request::builder().method("POST").uri(path)
            .header("host","127.0.0.1:8080").header("content-type","application/json")
            .body(Body::from(data.to_string()))?;
        let res = app.clone().oneshot(request).await.unwrap();
        let status = res.status();
        let body = to_bytes(res.into_body(), 2_000_000).await?;
        anyhow::ensure!(status.is_success(), "{path}: {}",String::from_utf8_lossy(&body));
        Ok(serde_json::from_slice(&body)?)
    }

    let dir = tempfile::tempdir()?;
    let store = ServerStore::open(&dir.path().join("server"), &["localhost".into()])?;
    let (_, invite) = store.admin_create_invite(encollab_crypto::ServerRole::Owner,1,None)?;
    let running = spawn_server("127.0.0.1:0".parse()?,store).await?;
    let server = format!("https://localhost:{}",running.local_addr.port());
    let (engine,_) = ClientEngine::register_with_invite_opt_ca(
        &dir.path().join("one"),&server,None,&invite,"Alice","pass","http://127.0.0.1:8080/".into()
    ).await?;
    let expected = engine.user_id();
    let old = crate::web_ui::build_web_ui_router(engine);
    let fresh = dir.path().join("two");
    let new = managed_router(fresh.clone(),"127.0.0.1:8080".parse()?,None,None,None,None).await?;
    let route = "/api/devices/pair/qr";
    let qr = post_json(&old,route,json!({"op":"create"})).await?;
    let size = qr["size"].as_u64().unwrap() as usize;
    let w = (size+8)*6;
    let mut pixels = vec![255u8; w*w];
    for y in 24..w-24 {
        for x in 24..w-24 {
            if qr["cells"][(y/6-4)*size+x/6-4] == true { pixels[y*w+x] = 0; }
        }
    }
    let scan = axum::http::Request::builder().method("POST")
        .uri(format!("/setup/pair/scan?width={w}&height={w}")).body(Body::from(pixels))?;
    let res = new.clone().oneshot(scan).await.unwrap();
    let code: Value = serde_json::from_slice(&to_bytes(res.into_body(),10000).await?)?;
    assert_eq!(code["server_url"], server);
    let mut wrong = code.clone();
    wrong["pin"] = json!("0".repeat(64));
    assert!(post_json(&new,"/setup/pair/qr",json!({"code":wrong,"start":true})).await.is_err());
    let claim = post_json(&new,"/setup/pair/qr",json!({"code":code,"start":true})).await?;
    let peek = post_json(&old,route,json!({"op":"peek","token":qr["token"]})).await?;
    assert_eq!(claim["sas"],peek["sas"]);
    assert_eq!(claim["request"],peek["request"]);
    let approved = post_json(&old,route,json!({"op":"approve","token":qr["token"],"request":peek["request"]})).await?;
    assert_eq!(approved["approved"],true);
    let bundle = post_json(&new,"/setup/pair/qr",json!({"code":code,"start":false})).await?;
    post_json(&new,"/setup/pair/complete",json!({"approval_b64":bundle["approval"],"server_url":server,"passphrase":"pass2"})).await?;
    let linked = ClientEngine::open_existing(&fresh,"pass2","http://127.0.0.1:8080/".into())?;
    assert_eq!(linked.user_id(),expected);
    assert!(linked.admin_list_users().await?.iter().any(|u| u.user_id==expected && u.active_devices==2));
    Ok(())
}
