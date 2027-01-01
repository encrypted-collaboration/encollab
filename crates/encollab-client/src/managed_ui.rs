use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddr;
use serde_json::{json, Value};
use tokio::sync::broadcast;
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

#[derive(Clone, Default)]
struct RemoteStatus {
    // None while the first remote check is still in flight.
    connected: Option<bool>,
    version: RemoteVersion,
}

#[derive(Clone, Default, PartialEq, Eq)]
enum RemoteVersion {
    #[default]
    Checking,
    Known(String),
    Unknown,
    Unavailable,
}

impl RemoteStatus {
    fn version_fields(&self) -> (Value, &'static str) {
        match &self.version {
            RemoteVersion::Checking => (Value::Null, "checking"),
            RemoteVersion::Known(version) => (json!(version), "known"),
            RemoteVersion::Unknown => (Value::Null, "unknown"),
            RemoteVersion::Unavailable => (Value::Null, "unavailable"),
        }
    }
}

#[derive(Clone)]
struct ManagedState {
    base: String,
    url: String,
    events: broadcast::Sender<String>,
    setup: Arc<tokio::sync::Mutex<()>>,
    data_dir: PathBuf,
    default_server_url: Option<String>,
    ca_cert_pem: Option<String>,
    assets: WebAssets,
    inner: Arc<RwLock<Option<(ClientEngine, Router, Arc<RwLock<Option<RealtimeHandle>>>)>>>,
    session: Arc<AtomicU64>,
    pending_paper: Arc<RwLock<Option<PendingPaperKey>>>,
    remote: Arc<RwLock<RemoteStatus>>,
}

impl ManagedState {
    fn set_connected(&self, connected: Option<bool>) {
        let mut remote = self.remote.write().unwrap();
        if remote.connected == connected { return; }
        remote.connected = connected;
        drop(remote);
        self.changed();
    }

    fn apply_version(&self, version: Option<String>, reachable: bool) {
        let mut remote = self.remote.write().unwrap();
        let next = match version {
            Some(value) => RemoteVersion::Known(value),
            None if reachable => match &remote.version {
                RemoteVersion::Known(value) => RemoteVersion::Known(value.clone()),
                _ => RemoteVersion::Unknown,
            },
            None if remote.connected.is_none() => RemoteVersion::Checking,
            None => match &remote.version {
                RemoteVersion::Known(value) => RemoteVersion::Known(value.clone()),
                RemoteVersion::Unknown => RemoteVersion::Unknown,
                _ => RemoteVersion::Unavailable,
            },
        };
        let changed = remote.version != next;
        remote.version = next;
        drop(remote);
        if changed { self.changed(); }
    }

    fn remote_snapshot(&self, live: bool) -> RemoteStatus {
        let mut remote = self.remote.read().unwrap().clone();
        if live { remote.connected = Some(true); }
        else if remote.connected == Some(true) { remote.connected = Some(false); }
        remote
    }
}

impl ManagedState {
    async fn activate(&self, mut engine: ClientEngine) {
        let session_gen = self.session.fetch_add(1, Ordering::SeqCst) + 1;
        *self.remote.write().unwrap() = RemoteStatus::default();
        engine.account_feed = Some(AccountFeed {
            base: self.base.clone(), events: self.events.clone(), recent: Default::default(),
            generation: self.session.clone(), session: session_gen,
        });
        #[cfg(target_os = "android")]
        let mut changes = ANDROID_ACTIVE.subscribe();
        #[cfg(target_os = "android")]
        android_event("unlocked", &self.base);
        let rt_slot: Arc<RwLock<Option<RealtimeHandle>>> = Arc::new(RwLock::new(None));
        let router = build_web_ui_router_with_state(WebUiState {
            engine: engine.clone(),
            realtime: rt_slot.clone(),
            assets: self.assets.clone(),
            require_auth: true,
        });
        *self.inner.write().unwrap() = Some((engine.clone(), router, rt_slot.clone()));
        self.changed();
        let self_session = self.session.clone();
        let (live, generation) = (rt_slot.clone(), self.session.clone());
        let session = self.session.clone();
        engine.spawn_reminder_loop(move || session.load(Ordering::SeqCst) == session_gen);

        let monitor = engine.clone();
        let status = self.clone();
        let version_status = status.clone();
        let version_engine = engine.clone();
        let version_session = self.session.clone();
        tokio::spawn(async move {
            use std::time::Duration;
            while version_session.load(Ordering::SeqCst) == session_gen {
                let live = version_status.inner.read().unwrap().as_ref()
                    .and_then(|(_, _, slot)| slot.read().unwrap().clone())
                    .is_some_and(|handle| handle.connected());
                let version = version_engine.transport.server_version().await;
                if version_session.load(Ordering::SeqCst) != session_gen { break; }
                version_status.apply_version(version.clone(), live || version.is_some());
                tokio::time::sleep(Duration::from_secs(8)).await;
            }
        });
        let connect = move || {
            let engine = engine.clone();
            let rt_slot = rt_slot.clone();
            let session = self_session.clone();
            let status = status.clone();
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
                    status.set_connected(Some(true));
                    // The local UI WebSocket can outlive the server connection.
                    engine.notify_ui("direct_resync", &engine.user_id().encode());
                } else {
                    status.set_connected(Some(false));
                }
                let handle = rt_slot.read().unwrap().clone();
                if let Some(h) = handle {
                    h.subscribe_space(personal);
                    for m in &teams {
                        h.subscribe_space(SpaceId::Team(m.team_id));
                    }
                }

                // Give the ordered subscription a single bounded grace period across all spaces.
                if rt_slot.read().unwrap().is_some() {
                    for _ in 0..40 {
                        if engine.is_live(personal) && teams.iter().all(|m| engine.is_live(SpaceId::Team(m.team_id))) { break; }
                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    }
                }
                let result = if engine.is_live(personal) { Ok((0, 0)) } else { engine.sync_space(personal).await };
                if let Ok((applied, rejected)) = result {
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
                    if engine.is_live(space) { continue; }
                    if let Ok((applied, _)) = engine.sync_space(space).await {
                        if applied > 0 {
                            engine.notify_ui("membership_changed", &m.team_id.encode());
                        }
                    }
                }
            }
        };
        let link = self.clone();
        #[cfg(not(target_os = "android"))]
        tokio::spawn(async move {
            use std::time::Duration;
            let mut retry = 2;
            while generation.load(Ordering::SeqCst) == session_gen {
                connect().await;
                while generation.load(Ordering::SeqCst) == session_gen
                    && live.read().unwrap().as_ref().is_some_and(RealtimeHandle::connected) {
                    retry = 2;
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                if let Some(h) = live.write().unwrap().take() {
                    h.close();
                    link.set_connected(Some(false));
                    monitor.notify_ui("direct_offline", &monitor.user_id().encode());
                } else if generation.load(Ordering::SeqCst) == session_gen {
                    link.set_connected(Some(false));
                }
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
                if let Some(h) = live.write().unwrap().take() {
                    h.close();
                    link.set_connected(Some(false));
                    monitor.notify_ui("direct_offline", &monitor.user_id().encode());
                }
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
                        _ = tokio::time::sleep(Duration::from_secs(1)) => {}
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

fn session_cookie_header(token: &str, base: &str) -> axum::http::HeaderValue {
    axum::http::HeaderValue::from_str(&format!(
        "encollab_session={token}; Path={base}/; HttpOnly; SameSite=Strict"
    ))
    .unwrap()
}

async fn setup_unlock(
    State(st): State<ManagedState>,
    Json(req): Json<UnlockReq>,
) -> Result<Response, (StatusCode, String)> {
    let url = st.url.clone();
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
        [(header::SET_COOKIE, session_cookie_header(&token, &st.base))],
    )
        .into_response())
}

async fn setup_register(
    State(st): State<ManagedState>,
    Json(req): Json<RegisterReq>,
) -> Result<Response, (StatusCode, String)> {
    let url = st.url.clone();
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
        [(header::SET_COOKIE, session_cookie_header(&token, &st.base))],
        Json(resp),
    )
        .into_response())
}

async fn setup_paper_key_ack(State(st): State<ManagedState>) -> StatusCode {
    *st.pending_paper.write().unwrap() = None;
    st.changed();
    StatusCode::NO_CONTENT
}

async fn setup_lock(State(st): State<ManagedState>) -> Response {
    st.session.fetch_add(1, Ordering::SeqCst);
    #[cfg(target_os = "android")]
    {
        ANDROID_ACTIVE.send_modify(|_| {});
        android_event("locked", &st.base);
    }
    let old = st.inner.write().unwrap().take();
    *st.remote.write().unwrap() = RemoteStatus::default();
    if let Some((engine, _, rt_slot)) = old {
        engine.close_windows();
        st.changed();
        if let Some(rt) = rt_slot.write().unwrap().take() {
            rt.close();
        }
    }
    (
        StatusCode::NO_CONTENT,
        [(
            header::SET_COOKIE,
            axum::http::HeaderValue::from_str(&format!(
                "encollab_session=; Path={}/; Max-Age=0; HttpOnly; SameSite=Strict", st.base,
            )).unwrap(),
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
    Json(req): Json<RecoverReq>,
) -> Result<Response, (StatusCode, String)> {
    let url = st.url.clone();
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
        [(header::SET_COOKIE, session_cookie_header(&token, &st.base))],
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
    Json(req): Json<PairCompleteReq>,
) -> Result<Response, (StatusCode, String)> {
    let url = st.url.clone();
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
        [(header::SET_COOKIE, session_cookie_header(&token, &st.base))],
        Json(serde_json::json!({ "user_id": uid_s, "device_id": did_s })),
    )
        .into_response())
}

async fn dispatch_to_unlocked_or_onboarding(
    State(st): State<ManagedState>,
    req: axum::extract::Request,
) -> Response {
    let paper_pending = st.pending_paper.read().unwrap().is_some();
    let protected = req.uri().path().starts_with("/api/") || req.uri().path().starts_with("/git/");
    let maybe = st
        .inner
        .read()
        .unwrap()
        .as_ref()
        .filter(|_| !paper_pending)
        .map(|(e, r, _)| (e.local_api_token(), r.clone()));
    if let Some((token, router)) = maybe {
        let is_root = req.uri().path() == "/";
        let mut resp = match router.oneshot(req).await {
            Ok(resp) => resp,
            Err(infallible) => match infallible {},
        };
        if is_root {
            resp.headers_mut()
                .append(header::SET_COOKIE, session_cookie_header(&token, &st.base));
        }
        resp
    } else if protected {
        StatusCode::UNAUTHORIZED.into_response()
    } else {
        Html(st.assets.load("onboarding.html")).into_response()
    }
}

// The original account keeps its directory, browser URL and Git remotes. A
// second account has an opaque local path independent of user and server IDs.
#[derive(Clone)]
struct Accounts {
    root: PathBuf,
    addr: SocketAddr,
    entries: Arc<RwLock<BTreeMap<String, (ManagedState, Router)>>>,
    events: broadcast::Sender<String>,
    secret: String,
    assets: WebAssets,
}

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Clone)]
pub(crate) struct AccountFeed {
    pub base: String,
    generation: Arc<AtomicU64>,
    session: u64,
    events: broadcast::Sender<String>,
    recent: Arc<std::sync::Mutex<VecDeque<Value>>>,
}

impl AccountFeed {
    // Send only the committed calendar projection to merged views. Do not
    // put calendar data in the activity history or notification queue.
    pub(crate) fn calendar(&self, space: &str, row: &Value) {
        if self.current() && self.events.receiver_count() > 0 {
            let _ = self.events.send(json!({"base":self.base,"space":space,"calendar":row}).to_string());
        }
    }

    pub(crate) fn refresh(&self) {
        if self.current() {
            let _ = self.events.send(json!({"refresh":true}).to_string());
        }
    }

    pub fn current(&self) -> bool {
        self.generation.load(Ordering::SeqCst) == self.session
    }

    // Never duplicate file projections, message bodies or keys on the shared feed.
    pub fn publish(&self, ev: &crate::engine::UiPushEvent, viewing: bool) -> bool {
        if !self.current() { return false; }
        let refresh = matches!(ev.kind.as_str(), "membership_changed" | "team_revoked" | "event");
        let refreshed = refresh && self.events.send(json!({"refresh":true}).to_string()).is_ok();
        let Some(route) = ev.native_route() else { return refreshed };
        let route = if route.is_empty() { "/" } else { &route };
        #[cfg(target_os = "android")]
        android_event(&ev.kind, &format!("{}{route}",self.base));
        let item = json!({"id":uuid::Uuid::new_v4().to_string(), "base":self.base,
            "kind":ev.kind, "space":ev.space_id, "route":route,
            "time":chrono::Utc::now().timestamp_millis(), "viewing":viewing});
        let mut recent = self.recent.lock().unwrap();
        if !self.current() { return false; }
        recent.push_front(item.clone());
        recent.truncate(30);
        self.events.send(item.to_string()).is_ok()
    }
}

impl ManagedState {
    fn changed(&self) {
        let _ = self.events.send(json!({"refresh":true}).to_string());
    }
}

impl Accounts {
    fn authorized(&self, headers: &HeaderMap) -> bool {
        let cookie = format!("encollab_accounts={}", self.secret);
        headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';')).any(|p| p.trim() == cookie)
    }
}

async fn account_list(State(hub): State<Accounts>, headers: HeaderMap) -> Response {
    if !hub.authorized(&headers) || !headers.contains_key("x-encollab-accounts") {
        return StatusCode::FORBIDDEN.into_response();
    }
    let entries = hub.entries.read().unwrap();
    let mut rows = Vec::new();
    let mut cookies = HeaderMap::new();
    for (base, (st, _)) in entries.iter() {
        let pending = st.pending_paper.read().unwrap().is_some();
        let inner = st.inner.read().unwrap();
        if let Some((engine, _, _)) = inner.as_ref().filter(|_| !pending) {
            cookies.append(header::SET_COOKIE, session_cookie_header(&engine.local_api_token(), base));
            let teams = crate::web_ui::team_list_from_cache(engine).unwrap_or_default();
            let recent = engine.account_feed.as_ref().map(|feed| feed.recent.lock().unwrap().clone());
            let live = inner.as_ref().and_then(|(_, _, slot)| slot.read().unwrap().clone())
                .is_some_and(|handle| handle.connected());
            let remote = st.remote_snapshot(live);
            let (server_version, server_version_state) = remote.version_fields();
            rows.push(json!({"base":base,"unlocked":true,"name":engine.display_name(),
                "user":engine.user_id().encode(),"server":engine.ks.read().unwrap().server_url,
                "teams":teams,"recent":recent,"connected":remote.connected,
                "server_version":server_version,"server_version_state":server_version_state}));
        } else if pending || st.data_dir.join("keystore.enc").exists() || base.is_empty() {
            rows.push(json!({"base":base,"unlocked":false,"pending":pending}));
        }
    }
    cookies.insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    (cookies, Json(rows)).into_response()
}

async fn account_action(State(hub): State<Accounts>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    if !hub.authorized(&headers) || !headers.contains_key("x-encollab-accounts") {
        return StatusCode::FORBIDDEN.into_response();
    }
    match body["action"].as_str() {
        Some("add") => {
            let id = uuid::Uuid::new_v4().simple().to_string();
            let base = format!("/a/{id}");
            let dir = hub.root.join("accounts").join(id);
            if std::fs::create_dir(&dir).is_err() ||
                hub.load(base.clone(), dir, None, None, None).await.is_err() {
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
            Json(json!({"base":base})).into_response()
        }
        Some("remove") => {
            // Keep the local files for recovery. Never remove the original data directory.
            let Some(base) = body["base"].as_str().filter(|s| !s.is_empty()) else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            let entry = hub.entries.read().unwrap().get(base).cloned();
            let Some((st, _)) = entry else { return StatusCode::NOT_FOUND.into_response() };
            let _guard = st.setup.lock().await;
            if st.pending_paper.read().unwrap().is_some() { return StatusCode::CONFLICT.into_response(); }
            if std::fs::write(st.data_dir.join("removed"), b"").is_err() {
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
            hub.entries.write().unwrap().remove(base);
            let response = setup_lock(State(st.clone())).await;
            st.changed();
            response
        }
        _ => StatusCode::BAD_REQUEST.into_response(),
    }
}

// Fan out inside the local daemon. A query must not start a team refresh or
// trigger a server sync for every account and workspace.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", tag = "view")]
enum AccountQuery {
    Search { text: String },
    Agenda,
}

fn account_rows(engine: &ClientEngine, query: &AccountQuery) -> anyhow::Result<Value> {
    let mut spaces = vec![SpaceId::Personal(engine.user_id())];
    spaces.extend(engine.cached_my_teams()?.into_iter().map(|t| SpaceId::Team(t.team_id)));
    let AccountQuery::Search { text } = query else {
        let ids: Vec<String> = spaces.iter().map(|s| s.as_str_id()).collect();
        let mut events = engine.db.list_merged_calendar_events(&[])?;
        events.retain(|event| ids.contains(&event.space_id));
        return Ok(json!(events));
    };
    let needle = text.trim().to_lowercase();
    // Treat the user's words as a literal FTS phrase, including punctuation.
    let phrase = format!("\"{}\"", needle.replace('"', "\"\""));
    let mut rows = Vec::new();
    for space in spaces {
        let id = space.as_str_id();
        let mut add = |kind: &str, key: &str, title: String| {
            if rows.len() < 200 && (kind == "chat" || title.to_lowercase().contains(&needle)) {
                rows.push(json!({"space":id, "kind":kind, "key":key, "title":title}));
            }
        };
        for (key,title,_,repo) in engine.db.reference_summaries(&space)? {
            add(if repo.is_some() { "pr" } else { "issue" }, &key, format!("{key} · {title}"));
        }
        for file in engine.db.list_files(&space)? {
            add("folder", &file.path, file.path.clone());
        }
        for msg in engine.db.search_messages(&space, &phrase, 50)? {
            add("chat", &msg.channel_id, format!("#{} · {}", msg.channel_id,
                msg.body_md.chars().take(160).collect::<String>()));
        }
        if rows.len() >= 200 { break; }
    }
    Ok(Value::Array(rows))
}

async fn account_query(State(hub): State<Accounts>, headers: HeaderMap, Json(query): Json<AccountQuery>) -> Response {
    if !hub.authorized(&headers) || !headers.contains_key("x-encollab-accounts") {
        return StatusCode::FORBIDDEN.into_response();
    }
    if let AccountQuery::Search { text } = &query {
        if text.trim().is_empty() || text.len() > 1024 { return StatusCode::BAD_REQUEST.into_response(); }
    }
    let engines: Vec<_> = hub.entries.read().unwrap().values().filter_map(|(st, _)| {
        if st.pending_paper.read().unwrap().is_some() { return None; }
        st.inner.read().unwrap().as_ref().map(|(e, _, _)| e.clone())
    }).collect();
    let result = tokio::task::spawn_blocking(move || {
        let mut out = BTreeMap::new();
        for engine in &engines {
            if let Some(feed) = &engine.account_feed {
                out.insert(feed.base.clone(), account_rows(engine, &query).unwrap_or(Value::Null));
            }
        }
        for engine in &engines {
            if let Some(feed) = &engine.account_feed {
                if !feed.current() { out.remove(&feed.base); }
            }
        }
        out
    }).await;
    match result {
        Ok(rows) => ([(header::CACHE_CONTROL, "no-store")], Json(rows)).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn account_socket(State(hub): State<Accounts>, headers: HeaderMap,
    ws: axum::extract::ws::WebSocketUpgrade) -> Response {
    use axum::extract::ws::Message;
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    if !hub.authorized(&headers) || origin != Some(format!("http://{host}").as_str()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut events = hub.events.subscribe();
    ws.on_upgrade(move |mut socket| async move {
        loop {
            tokio::select! {
                event = events.recv() => {
                    let Ok(data) = event else { break };
                    if socket.send(Message::Text(data.into())).await.is_err() { break; }
                }
                packet = socket.recv() => {
                    if !matches!(packet, Some(Ok(Message::Ping(_) | Message::Pong(_)))) { break; }
                }
            }
        }
    })
}

async fn dispatch_account(State(hub): State<Accounts>, mut req: axum::extract::Request) -> Response {
    let path = req.uri().path();
    let base = if let Some(rest) = path.strip_prefix("/a/") {
        let Some((id, _)) = rest.split_once('/') else { return StatusCode::NOT_FOUND.into_response() };
        if !valid_id(id) { return StatusCode::NOT_FOUND.into_response(); }
        format!("/a/{id}")
    } else { String::new() };
    let entry = hub.entries.read().unwrap().get(&base).cloned();
    let Some((st, app)) = entry else {
        if !base.is_empty() && path == format!("{base}/") && req.method() == "GET" {
            return axum::response::Redirect::to("/").into_response();
        }
        return StatusCode::NOT_FOUND.into_response();
    };
    if !base.is_empty() {
        let target = &req.uri().path_and_query().unwrap().as_str()[base.len()..];
        if target.starts_with("//") { return StatusCode::BAD_REQUEST.into_response(); }
        let Ok(uri) = target.parse::<axum::http::Uri>() else { return StatusCode::BAD_REQUEST.into_response() };
        *req.uri_mut() = uri;
    }
    let path = req.uri().path().to_owned();
    let _guard = if path.starts_with("/setup/") && req.method() == "POST" {
        let guard = st.setup.lock().await;
        if !base.is_empty() && st.data_dir.join("removed").exists() { return StatusCode::NOT_FOUND.into_response(); }
        if matches!(path.as_str(), "/setup/register"|"/setup/recover"|"/setup/pair/complete")
            && st.data_dir.join("keystore.enc").exists() {
            return StatusCode::CONFLICT.into_response();
        }
        if path == "/setup/unlock" && st.inner.read().unwrap().is_some() {
            return StatusCode::NO_CONTENT.into_response();
        }
        Some(guard)
    } else { None };
    let mut response = app.oneshot(req).await.unwrap();
    if path == "/" {
        response.headers_mut().append(header::SET_COOKIE, header::HeaderValue::from_str(
            &format!("encollab_accounts={}; Path=/; HttpOnly; SameSite=Strict",hub.secret)).unwrap());
        response.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    }
    response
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
    let hub = Accounts {
        root: data_dir.clone(), addr: bind_addr,
        entries: Default::default(), events: broadcast::channel(128).0,
        secret: uuid::Uuid::new_v4().simple().to_string(), assets: WebAssets { web_dir },
    };
    hub.load(String::new(), data_dir.clone(), default_server_url, ca_cert_pem, initial_passphrase).await?;
    let profiles = data_dir.join("accounts");
    std::fs::create_dir_all(&profiles)?;
    for entry in std::fs::read_dir(profiles)? {
        let entry = entry?;
        let id = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type()?.is_dir() && valid_id(&id) && entry.path().join("keystore.enc").is_file()
            && !entry.path().join("removed").exists() {
            hub.load(format!("/a/{id}"), entry.path(), None, None, None).await?;
        }
    }
    Ok(Router::new()
        .route("/_accounts", get(account_list).post(account_action))
        .route("/_accounts/query", post(account_query))
        .route("/_accounts/ws", get(account_socket))
        .fallback(dispatch_account)
        .with_state(hub))
}

impl Accounts {
    async fn load(&self, base: String, data_dir: PathBuf, default_server_url: Option<String>,
        ca_cert_pem: Option<String>, initial_passphrase: Option<String>) -> anyhow::Result<()> {
        let url = format!("{}{base}", ui_url(self.addr));
        let state = ManagedState {
            base: base.clone(), url: url.clone(), events: self.events.clone(), setup: Default::default(),
            data_dir: data_dir.clone(),
            default_server_url,
            ca_cert_pem,
            assets: self.assets.clone(),
            inner: Arc::new(RwLock::new(None)),
            session: Arc::new(AtomicU64::new(0)),
            pending_paper: Arc::new(RwLock::new(None)),
            remote: Arc::new(RwLock::new(RemoteStatus::default())),
        };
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
            .with_state(state.clone());
        self.entries.write().unwrap().insert(base, (state, app));
        Ok(())
    }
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
                let expected = if !permitted { StatusCode::FORBIDDEN }
                    else if path == "/api/ws" { StatusCode::UNAUTHORIZED } else { StatusCode::OK };
                assert_eq!(res.status(), expected, "{path}");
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

#[cfg(test)]
#[tokio::test]
async fn concurrent_accounts_have_separate_sessions_and_locks() -> anyhow::Result<()> {
    use axum::body::{Body, to_bytes};
    use encollab_server::{spawn_server, ServerStore};

    async fn call(app: &Router, path: &str, cookie: &str, body: Option<Value>) -> Response {
        let req = axum::http::Request::builder().uri(path).method(if body.is_some() { "POST" } else { "GET" })
            .header("host", "127.0.0.1:8080").header("cookie", cookie)
            .header("x-encollab-accounts","1").header("content-type","application/json")
            .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default())).unwrap();
        app.clone().oneshot(req).await.unwrap()
    }
    async fn value(res: Response) -> Value {
        let status = res.status();
        let body = to_bytes(res.into_body(), 2_000_000).await.unwrap();
        assert!(status.is_success(), "{status}: {}", String::from_utf8_lossy(&body));
        serde_json::from_slice(&body).unwrap()
    }
    fn cookie(res: &Response) -> String {
        res.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().into()
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("client");
    let addr = "127.0.0.1:8080".parse()?;
    let app = managed_router(root.clone(),addr,None,None,None,None).await?;
    let session = cookie(&call(&app,"/","",None).await);
    assert_eq!(call(&app,"/_accounts","",None).await.status(), StatusCode::FORBIDDEN);
    let created = value(call(&app,"/_accounts",&session,Some(json!({"action":"add"}))).await).await;
    let other = created["base"].as_str().unwrap();
    let mut tokens = Vec::new();
    let mut servers = Vec::new();
    for (base, name) in [("", "Alice"), (other, "Bob")] {
        let store = ServerStore::open(&dir.path().join(name), &["localhost".into()])?;
        let (_, invite) = store.admin_create_invite(encollab_crypto::ServerRole::Owner,1,None)?;
        let running = spawn_server("127.0.0.1:0".parse()?,store).await?;
        let server = format!("https://localhost:{}",running.local_addr.port());
        servers.push(running);
        let res = call(&app,&format!("{base}/setup/register"),"",Some(json!({
            "server_url":server,"invite_code":invite,"display_name":name
        }))).await;
        assert!(res.status().is_success());
        let token = cookie(&res);
        assert!(res.headers()["set-cookie"].to_str()?.contains(&format!("Path={base}/;")));
        assert!(call(&app,&format!("{base}/setup/paper-key-ack"),&token,Some(json!({}))).await.status().is_success());
        let me = value(call(&app,&format!("{base}/api/me"),&token,None).await).await;
        assert_eq!(me["display_name"],name);
        tokens.push(token);
    }
    let directory = call(&app,"/_accounts",&session,None).await;
    assert_eq!(directory.headers().get_all("set-cookie").iter().count(), 2);
    let rows = value(directory).await;
    assert_eq!(rows.as_array().unwrap().len(),2);
    assert_ne!(rows[0]["server"],rows[1]["server"]);
    let version = env!("CARGO_PKG_VERSION");
    for _ in 0..40 {
        let rows = value(call(&app,"/_accounts",&session,None).await).await;
        if rows.as_array().unwrap().iter().all(|row| row["connected"]==true && row["server_version"]==version) { break; }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    let rows = value(call(&app,"/_accounts",&session,None).await).await;
    assert_eq!(rows[0]["connected"], true);
    assert_eq!(rows[1]["connected"], true);
    assert_eq!(rows[0]["server_version"], version);
    assert_eq!(rows[1]["server_version"], version);
    for body in [json!({"view":"search","text":"notes"}), json!({"view":"agenda"})] {
        let results = value(call(&app,"/_accounts/query",&session,Some(body)).await).await;
        assert!(results[""].is_array() && results[other].is_array(), "{results}");
    }
    assert_eq!(call(&app,"/api/me",&tokens[1],None).await.status(),StatusCode::UNAUTHORIZED);
    assert_eq!(call(&app,&format!("{other}/api/me"),&tokens[0],None).await.status(),StatusCode::UNAUTHORIZED);
    call(&app,"/setup/lock",&tokens[0],Some(json!({}))).await;
    assert_eq!(call(&app,"/api/me",&tokens[0],None).await.status(), StatusCode::UNAUTHORIZED);
    let remaining = value(call(&app,&format!("{other}/api/me"),&tokens[1],None).await).await;
    assert_eq!(remaining["display_name"],"Bob");
    let rows = value(call(&app,"/_accounts",&session,None).await).await;
    let results = value(call(&app,"/_accounts/query",&session,Some(json!({"view":"agenda"}))).await).await;
    assert!(results.get("").is_none() && results[other].is_array());
    assert_eq!(rows[0]["unlocked"],false);
    assert!(rows[0].get("connected").is_none() && rows[0].get("server_version").is_none());
    assert_eq!(rows[1]["unlocked"],true);
    assert!(call(&app,"/_accounts",&session,Some(json!({"action":"remove","base":other}))).await.status().is_success());
    assert_eq!(call(&app,&format!("{other}/api/me"),&tokens[1],None).await.status(),StatusCode::NOT_FOUND);
    let folder = root.join("accounts").join(other.trim_start_matches("/a/"));
    assert!(folder.join("keystore.enc").is_file());
    drop(app);
    let reopened = managed_router(root.clone(),addr,None,None,None,None).await?;
    assert_eq!(call(&reopened,&format!("{other}/api/me"),&tokens[1],None).await.status(),StatusCode::NOT_FOUND);
    assert!(call(&reopened,"/api/me",&tokens[0],None).await.status().is_success());
    drop(reopened);
    std::fs::remove_file(folder.join("removed"))?;
    let restored = managed_router(root,addr,None,None,None,None).await?;
    let me = value(call(&restored,&format!("{other}/api/me"),&tokens[1],None).await).await;
    assert_eq!(me["display_name"],"Bob");
    Ok(())
}

#[cfg(test)]
#[test]
fn account_activity_is_bounded_scoped_and_excludes_message_contents() {
    use crate::engine::UiPushEvent;
    let (events, mut rx) = broadcast::channel(64);
    let feed = AccountFeed {
        base: "/a/second".into(), generation: Arc::new(AtomicU64::new(1)), session: 1,
        events, recent: Default::default(),
    };
    let row = json!({"type":"calendar","id":"e1","row":{"title":"Work"}});
    feed.calendar("t1team", &row);
    let change: Value = serde_json::from_str(&rx.try_recv().unwrap()).unwrap();
    assert_eq!(change, json!({"base":"/a/second","space":"t1team","calendar":row}));
    assert!(feed.recent.lock().unwrap().is_empty());
    let mut ev = UiPushEvent {
        kind: "space_change".into(), space_id: "t1team".into(),
        payload: Some(json!({"type":"message", "channel_id":"general",
            "snippet":"private message","parent_message_id":"reply"}).to_string()),
    };
    assert!(!feed.publish(&ev, false));
    assert!(rx.try_recv().is_err());
    ev.kind = "chat_message".into();
    for _ in 0..32 { assert!(feed.publish(&ev, false)); }
    let packet = rx.try_recv().unwrap();
    assert!(!packet.contains("private message"));
    let item: Value = serde_json::from_str(&packet).unwrap();
    assert_eq!(item["base"], feed.base);
    assert_eq!(item["route"], "/#/t1team/chat/general/thread/reply");
    assert_eq!(feed.recent.lock().unwrap().len(), 30);
    feed.generation.fetch_add(1, Ordering::SeqCst);
    let mut after_lock = feed.events.subscribe();
    feed.calendar("t1team", &row);
    assert!(!feed.publish(&ev, false));
    assert!(after_lock.try_recv().is_err());
}
