use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use axum::extract::State;
use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tower::ServiceExt;

use encollab_crypto::UserId;
use encollab_proto::SpaceId;

use crate::engine::ClientEngine;
use crate::realtime_client::RealtimeHandle;
use crate::web_ui::{build_web_ui_router_with_state, WebAssets, WebUiState};

#[derive(Clone)]
struct ManagedState {
    data_dir: PathBuf,
    default_server_url: Option<String>,
    ca_cert_pem: Option<String>,
    assets: WebAssets,
    inner: Arc<RwLock<Option<(ClientEngine, Router, Arc<RwLock<Option<RealtimeHandle>>>)>>>,
    session: Arc<AtomicU64>,
}

impl ManagedState {
    async fn activate(&self, engine: ClientEngine) {
        let rt_slot: Arc<RwLock<Option<RealtimeHandle>>> = Arc::new(RwLock::new(None));
        let router = build_web_ui_router_with_state(WebUiState {
            engine: engine.clone(),
            realtime: rt_slot.clone(),
            assets: self.assets.clone(),
            require_auth: true,
        });
        *self.inner.write().unwrap() = Some((engine.clone(), router, rt_slot.clone()));
        let session_gen = self.session.fetch_add(1, Ordering::SeqCst) + 1;
        let session = self.session.clone();
        engine.spawn_reminder_loop(move || session.load(Ordering::SeqCst) == session_gen);

        // Connect live PQ-hybrid mTLS WebSocket and perform initial background sync so unlock returns immediately!
        tokio::spawn(async move {
            let personal = SpaceId::Personal(engine.user_id());
            let teams = engine.list_my_teams().await.unwrap_or_default();

            if let Ok(h) = RealtimeHandle::connect(engine.clone()).await {
                h.subscribe_space(personal);
                for m in &teams {
                    h.watch_team(&engine, m.team_id).await;
                }
                *rt_slot.write().unwrap() = Some(h);
            }

            if let Ok((applied, _)) = engine.sync_space(personal).await {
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
        });
    }
}

#[derive(Serialize)]
struct SetupStatus {
    unlocked: bool,
    has_keystore: bool,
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

pub async fn serve_managed_web_ui(
    data_dir: PathBuf,
    bind_addr: SocketAddr,
    default_server_url: Option<String>,
    ca_cert_pem: Option<String>,
    initial_passphrase: Option<String>,
    web_dir: Option<PathBuf>,
) -> anyhow::Result<()> {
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
    };

    if let Some(pass) = initial_passphrase {
        if data_dir.join("keystore.enc").exists() {
            let engine = ClientEngine::open_existing(&data_dir, &pass)?;
            state.activate(engine).await;
        }
    } else if data_dir.join("keystore.enc").exists() && data_dir.join("autounlock.key").exists() {
        match ClientEngine::open_autounlock(&data_dir) {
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
        .route("/setup/pair/request", post(setup_pair_request))
        .route("/setup/pair/complete", post(setup_pair_complete))
        .route("/favicon.svg", get(serve_favicon))
        .fallback(dispatch_to_unlocked_or_onboarding)
        .with_state(state);

    let listener = TcpListener::bind(bind_addr).await?;
    println!(
        "encollab-client Web UI & Git Smart HTTP bridge listening on http://{} (web_dir={:?})",
        listener.local_addr()?,
        web_dir
    );
    axum::serve(listener, app).await?;
    Ok(())
}

async fn serve_favicon(State(st): State<ManagedState>) -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "image/svg+xml")],
        st.assets.load("favicon.svg"),
    )
}

async fn setup_status(State(st): State<ManagedState>) -> Json<SetupStatus> {
    let unlocked = st.inner.read().unwrap().is_some();
    let has_keystore = st.data_dir.join("keystore.enc").exists();
    Json(SetupStatus {
        unlocked,
        has_keystore,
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
    Json(req): Json<UnlockReq>,
) -> Result<Response, (StatusCode, String)> {
    let engine = ClientEngine::open_existing(&st.data_dir, &req.passphrase)
        .map_err(|e| (StatusCode::UNAUTHORIZED, format!("Unlock failed: {e}")))?;
    if let Some(rem) = req.remember_unlocked {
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
    Json(req): Json<RegisterReq>,
) -> Result<Response, (StatusCode, String)> {
    let (engine, paper_key) = ClientEngine::register_with_invite_opt_ca(
        &st.data_dir,
        &req.server_url,
        st.ca_cert_pem.as_deref(),
        &req.invite_code,
        &req.display_name,
        &req.passphrase,
    )
    .await
    .map_err(|e| (StatusCode::BAD_REQUEST, format!("Registration failed: {e}")))?;

    let token = engine.local_api_token();
    let resp = RegisterResp {
        user_id: engine.user_id().encode(),
        device_id: engine.device_id().encode(),
        server_role: format!("{:?}", engine.server_role()),
        paper_key,
    };
    st.activate(engine).await;
    Ok((
        StatusCode::OK,
        [(header::SET_COOKIE, session_cookie_header(&token))],
        Json(resp),
    )
        .into_response())
}

async fn setup_lock(State(st): State<ManagedState>) -> Response {
    st.session.fetch_add(1, Ordering::SeqCst);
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
            axum::http::HeaderValue::from_static("encollab_session=; Path=/; Max-Age=0; HttpOnly; SameSite=Strict"),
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
    let uid = UserId::decode(&req.user_id).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let engine = ClientEngine::recover_with_paper_key_opt_ca(
        &st.data_dir,
        &req.server_url,
        st.ca_cert_pem.as_deref(),
        uid,
        &req.paper_key,
        &req.display_name,
        &req.passphrase,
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
    .map_err(|e| (StatusCode::BAD_REQUEST, format!("Pairing request failed: {e}")))?;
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
    let engine = ClientEngine::complete_pairing_request_opt_ca(
        &st.data_dir,
        &req.server_url,
        st.ca_cert_pem.as_deref(),
        &req.approval_b64,
        &req.passphrase,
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
        (
            [(
                header::CONTENT_SECURITY_POLICY,
                "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'",
            )],
            Html(st.assets.load("onboarding.html")),
        )
            .into_response()
    }
}
