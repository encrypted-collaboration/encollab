use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Instant;

use axum::body::Body;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{FromRef, Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use tokio::net::TcpListener;
use tracing::{debug, trace};

use encollab_crypto::{DeviceId, ServerRole, TeamId, TeamRole, UserId};
use encollab_proto::{
    extract_closing_issue_keys, extract_issue_keys, CalendarInviteDetails, IssueLinkRelation,
    IssueLinkTarget, IssueScalarField, PrReviewVerdict, PrState, RsvpStatus, SpaceId,
};

use crate::engine::{ClientEngine, EphemeralMessageView};
use crate::git_http::{
    download_blob, browse_blob, browse_branches, browse_commits_paged, browse_diff, browse_tree,
    compare_git_branches, create_git_branch, find_prs_for_commit, git_info_refs, git_receive_pack,
    git_upload_pack, merge_git_branches,
};
use crate::realtime_client::RealtimeHandle;

// Compile-time embedded fallback assets so release builds stay a single standalone binary.
const EMBED_INDEX_HTML: &str = include_str!("../../../web/index.html");
const EMBED_ONBOARDING_HTML: &str = include_str!("../../../web/onboarding.html");
const EMBED_APP_CSS: &str = include_str!("../../../web/app.css");
const EMBED_APP_JS: &str = include_str!(concat!(env!("OUT_DIR"), "/web/app.js"));
const EMBED_SHEET_JS: &str = include_str!(concat!(env!("OUT_DIR"), "/web/sheet.js"));
const EMBED_CSP_JS: &str = include_str!(concat!(env!("OUT_DIR"), "/web/csp.js"));
const EMBED_ONBOARDING_CSS: &str = include_str!("../../../web/onboarding.css");
const EMBED_ONBOARDING_JS: &str = include_str!(concat!(env!("OUT_DIR"), "/web/onboarding.js"));
const EMBED_FAVICON_SVG: &str = include_str!("../../../web/favicon.svg");

/// Strict CSP for HTML, static assets, API, Git, setup, and error responses.
/// File preview/download handlers may set a stricter policy; middleware leaves those intact.
pub const STRICT_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'";

/// Workspace crate version from Cargo.toml, injected into the served Web UI.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

fn inject_app_version(contents: String) -> String {
    contents.replace("{{ENCOLLAB_VERSION}}", APP_VERSION)
}

const PRE_COMMIT_HOOK: &str = r#"#!/bin/sh
# encollab PII guard pre-commit hook — blocks commits using real email addresses
email=$(git config user.email)
case "$email" in
  *@encollab.invalid|*@users.noreply.*)
    exit 0
    ;;
  *)
    echo "ERROR: Refusing commit with non-pseudonymous git user.email: '$email'"
    echo "Run: git config user.name 'anon' && git config user.email '<your-id>@encollab.invalid'"
    exit 1
    ;;
esac
"#;

/// Loads web assets live from `web_dir` during dev (zero Rust rebuilds!)
/// or falls back to compile-time embedded strings for single-binary releases.
#[derive(Clone, Default)]
pub struct WebAssets {
    pub web_dir: Option<PathBuf>,
}

impl WebAssets {
    pub fn load(&self, filename: &str) -> String {
        let contents = if let Some(dir) = &self.web_dir {
            std::fs::read_to_string(dir.join(filename)).ok()
        } else {
            None
        }
        .unwrap_or_else(|| match filename {
            "index.html" => EMBED_INDEX_HTML.to_string(),
            "onboarding.html" => EMBED_ONBOARDING_HTML.to_string(),
            "app.css" => EMBED_APP_CSS.to_string(),
            "app.js" => EMBED_APP_JS.to_string(),
            "sheet.js" => EMBED_SHEET_JS.to_string(),
            "csp.js" => EMBED_CSP_JS.to_string(),
            "onboarding.css" => EMBED_ONBOARDING_CSS.to_string(),
            "onboarding.js" => EMBED_ONBOARDING_JS.to_string(),
            "favicon.svg" => EMBED_FAVICON_SVG.to_string(),
            _ => String::new(),
        });
        if filename.ends_with(".html") {
            inject_app_version(contents)
        } else {
            contents
        }
    }
}

#[derive(Clone)]
pub struct WebUiState {
    pub engine: ClientEngine,
    pub realtime: std::sync::Arc<std::sync::RwLock<Option<RealtimeHandle>>>,
    pub assets: WebAssets,
    pub require_auth: bool,
}

impl WebUiState {
    pub fn get_realtime(&self) -> Option<RealtimeHandle> {
        self.realtime.read().unwrap().clone()
    }
}

impl FromRef<WebUiState> for ClientEngine {
    fn from_ref(st: &WebUiState) -> ClientEngine {
        st.engine.clone()
    }
}

pub fn build_web_ui_router(engine: ClientEngine) -> Router {
    build_web_ui_router_with_state(WebUiState {
        engine,
        realtime: Default::default(),
        assets: WebAssets::default(),
        require_auth: false,
    })
}

pub fn build_web_ui_router_with_state(state: WebUiState) -> Router {
    let api_router = Router::new()
        .route("/api/ws", get(api_local_ws))
        .route("/api/spaces/{space_id}/git/{repo}/download", get(api_git_download))
        .route("/api/direct/peers", get(direct_peers))
        .route("/api/direct/profiles", post(direct_profiles))
        .route("/api/direct", get(direct_history).post(send_direct).layer(axum::extract::DefaultBodyLimit::max(12*1024*1024)))
        .route("/api/devices/pair/qr", post(pair_qr))
        .route("/api/storage/history", post(api_history))
        .route("/api/storage", get(api_storage).post(api_storage_change))
        .route("/api/me", get(api_me))
        .route("/api/server-version", get(api_server_version))
        .route("/api/devices", get(api_devices))
        .route("/api/devices/pair/approve", post(api_pair_approve))
        .route("/api/devices/{device_id}/revoke", post(api_revoke_device))
        .route("/api/security/autounlock", post(api_set_autounlock))
        .route("/api/teams", get(api_list_teams).post(api_create_team))
        .route("/api/teams/{team_id}/members", get(api_team_members))
        .route("/api/spaces/{space_id}/members", get(api_space_members))
        .route(
            "/api/spaces/{space_id}/workspace",
            get(api_get_workspace).post(api_update_workspace),
        )
        .route(
            "/api/teams/{team_id}/members/add",
            post(api_add_team_member),
        )
        .route(
            "/api/teams/{team_id}/members/role",
            post(api_change_team_member_role),
        )
        .route(
            "/api/teams/{team_id}/members/remove",
            post(api_remove_team_member),
        )
        .route("/api/contacts", get(api_list_contacts))
        .route("/api/contacts/request", post(api_send_contact_request))
        .route("/api/contacts/accept", post(api_accept_contact_request))
        .route("/api/contacts/ignore", post(api_ignore_contact_request))
        .route("/api/contacts/delete", post(api_delete_contact_request))
        .route("/api/inbox/pull", post(api_pull_inbox))
        .route("/api/alerts", get(api_alerts))
        .route("/api/clearalerts", post(clear_api_alerts))
        .route("/api/sync/{space_id}", post(api_sync_space))
        .route("/api/spaces/{space_id}/snapshot", post(api_create_snapshot))
        // Chat, Channels & Ephemeral WebRTC Call Signaling
        .route(
            "/api/spaces/{space_id}/channels",
            get(api_list_channels).post(api_create_channel),
        )
        .route("/api/spaces/{space_id}/channel_notifications", post(api_channel_notifications))
        .route(
            "/api/spaces/{space_id}/messages",
            get(api_list_messages).post(api_send_message),
        )
        .route(
            "/api/spaces/{space_id}/messages/search",
            get(api_search_messages),
        )
        .route(
            "/api/spaces/{space_id}/messages/pinned",
            get(api_list_pinned_messages),
        )
        .route(
            "/api/spaces/{space_id}/messages/{message_id}",
            delete(api_delete_message),
        )
        .route(
            "/api/spaces/{space_id}/messages/{message_id}/edit",
            post(api_edit_message),
        )
        .route(
            "/api/spaces/{space_id}/messages/{message_id}/react",
            post(api_react_message),
        )
        .route(
            "/api/spaces/{space_id}/messages/{message_id}/pin",
            post(api_pin_message),
        )
        .route(
            "/api/spaces/{space_id}/ephemeral",
            get(api_list_ephemeral)
                .post(api_send_ephemeral)
                .delete(api_wipe_ephemeral),
        )
        .route("/api/spaces/{space_id}/call/key", get(api_call_sframe_key))
        .route("/api/spaces/{space_id}/call/signal", post(api_call_signal))
        // Task Tracker
        .route(
            "/api/spaces/{space_id}/issues",
            get(api_list_issues).post(api_create_issue),
        )
        .route("/api/spaces/{space_id}/issues/bulk", post(api_bulk_issues))
        .route(
            "/api/spaces/{space_id}/issues/{issue_id}",
            get(api_get_issue_detail).delete(api_delete_issue),
        )
        .route(
            "/api/spaces/{space_id}/issues/{issue_id}/field",
            post(api_update_issue_field),
        )
        .route(
            "/api/spaces/{space_id}/issues/{issue_id}/tag",
            post(api_toggle_issue_tag),
        )
        .route(
            "/api/spaces/{space_id}/issues/{issue_id}/custom_field",
            post(api_set_issue_custom_field),
        )
        .route(
            "/api/spaces/{space_id}/issues/{issue_id}/comment",
            post(api_add_issue_comment),
        )
        .route(
            "/api/spaces/{space_id}/issues/{issue_id}/description",
            post(api_save_issue_description),
        )
        .route(
            "/api/spaces/{space_id}/issues/{issue_id}/links",
            post(api_add_issue_link),
        )
        .route(
            "/api/spaces/{space_id}/issues/{issue_id}/links/{link_id}",
            delete(api_remove_issue_link),
        )
        .route(
            "/api/spaces/{space_id}/issue-views",
            get(api_list_issue_views).post(api_upsert_issue_view),
        )
        .route(
            "/api/spaces/{space_id}/issue-views/{view_id}",
            delete(api_delete_issue_view),
        )
        // Calendar
        .route("/api/calendar/merged", get(api_merged_calendar))
        .route("/api/spaces/{space_id}/calendar", post(api_upsert_calendar))
        .route(
            "/api/spaces/{space_id}/calendar/{event_id}",
            delete(api_delete_calendar),
        )
        .route("/api/calendar/rsvp", post(api_rsvp_invite))
        // Files & Live Docs (Markdown, Rich Docs, Spreadsheets, Presentations)
        .route(
            "/api/spaces/{space_id}/files",
            get(api_list_files)
                .post(api_upload_file)
                .put(api_upload_file)
                .delete(api_delete_file),
        )
        .route(
            "/api/spaces/{space_id}/live_doc",
            get(api_get_live_doc).post(api_create_live_doc),
        )
        .route(
            "/api/spaces/{space_id}/live_doc/save",
            post(api_save_live_doc),
        )
        .route(
            "/api/spaces/{space_id}/live_doc/presence",
            post(api_live_doc_presence).delete(api_leave_live_doc_presence),
        )
        .route(
            "/api/spaces/{space_id}/file_download",
            get(api_download_file),
        )
        .route("/api/spaces/{space_id}/file_raw", get(api_preview_image))
        // Git Hosting & Repo Browser
        .route("/api/git/pre-commit-hook", get(api_git_pre_commit_hook))
        .route("/api/refs/all", get(api_refs_all))
        .route(
            "/api/spaces/{space_id}/git/repos",
            get(api_list_git_repos).post(api_create_git_repo),
        )
        .route(
            "/api/spaces/{space_id}/git/{repo}/branches",
            get(api_git_branches).post(api_git_create_branch),
        )
        .route(
            "/api/spaces/{space_id}/git/{repo}/compare",
            get(api_git_compare),
        )
        .route(
            "/api/spaces/{space_id}/git/{repo}/commits",
            get(api_git_commits),
        )
        .route("/api/spaces/{space_id}/git/{repo}/browse", get(api_git_browse))
        .route("/api/spaces/{space_id}/git/{repo}/tree", get(api_git_tree))
        .route("/api/spaces/{space_id}/git/{repo}/blob", get(api_git_blob))
        .route("/api/spaces/{space_id}/git/{repo}/diff", get(api_git_diff))
        .route(
            "/api/spaces/{space_id}/git/{repo}/commit_prs",
            get(api_git_commit_prs),
        )
        // Pull Requests & Approvals
        .route(
            "/api/spaces/{space_id}/prs",
            get(api_list_prs).post(api_create_pr),
        )
        .route("/api/spaces/{space_id}/prs/{pr_id}", get(api_get_pr_detail))
        .route(
            "/api/spaces/{space_id}/prs/{pr_id}/review",
            post(api_review_pr),
        )
        .route(
            "/api/spaces/{space_id}/prs/{pr_id}/merge",
            post(api_merge_pr),
        )
        .route(
            "/api/spaces/{space_id}/prs/{pr_id}/close",
            post(api_close_pr),
        )
        // Owner Admin endpoints
        .route("/api/admin/users", get(api_admin_users))
        .route("/api/admin/teams", get(api_admin_teams))
        .route("/api/admin/storage", post(api_admin_storage))
        .route("/api/admin/role", post(api_admin_set_role))
        .route("/api/admin/user/{user_id}", delete(api_admin_delete_user))
        .route("/api/admin/team/{team_id}", delete(api_admin_delete_team))
        .route(
            "/api/admin/invites",
            get(api_admin_invites).post(api_admin_create_invite),
        )
        .route(
            "/api/admin/invites/{invite_id}",
            delete(api_admin_disable_invite),
        )
        .route(
            "/api/admin/invites/by-id/{invite_id}",
            delete(api_admin_delete_invite),
        )
        .route(
            "/api/admin/invites/bulk/expired",
            delete(api_admin_delete_expired_invites),
        )
        // Local Git Smart HTTP Bridge (works with native host git CLI & IDEs!)
        .route("/git/{team_id}/{repo}/info/refs", get(git_info_refs))
        .route(
            "/git/{team_id}/{repo}/git-upload-pack",
            post(git_upload_pack),
        )
        .route(
            "/git/{team_id}/{repo}/git-receive-pack",
            post(git_receive_pack),
        )
        .layer(middleware::from_fn_with_state(
            state.clone(),
            local_auth_middleware,
        ));

    Router::new()
        .route("/", get(serve_index))
        .route("/assets/app.css", get(serve_css))
        .route("/assets/app.js", get(serve_js))
        .route("/assets/sheet.js", get(serve_sheet_js))
        .route("/assets/csp.js", get(serve_csp_js))
        .route("/assets/onboarding.css", get(serve_onboarding_css))
        .route("/assets/onboarding.js", get(serve_onboarding_js))
        .route("/favicon.svg", get(serve_favicon))
        .merge(api_router)
        .layer(middleware::from_fn(csp_middleware))
        .with_state(state)
}

pub async fn csp_middleware(req: Request, next: Next) -> Response {
    let mut resp = next.run(req).await;
    if !resp.headers().contains_key(header::CONTENT_SECURITY_POLICY) {
        resp.headers_mut().insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(STRICT_CSP),
        );
    }
    resp
}

async fn local_auth_middleware(State(st): State<WebUiState>, req: Request, next: Next) -> Response {
    debug!("{} started", req.uri());
    let now = Instant::now();
    if !st.require_auth {
        return next.run(req).await;
    }
    let expected = st.engine.local_api_token();
    let mut authorized = false;

    // 1. Check HttpOnly SameSite=Strict session cookie
    if let Some(cookie_hdr) = req
        .headers()
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
    {
        for part in cookie_hdr.split(';') {
            if let Some(val) = part.trim().strip_prefix("encollab_session=") {
                if val.as_bytes().ct_eq(expected.as_bytes()).into() {
                    authorized = true;
                    break;
                }
            }
        }
    }

    // 2. Check Authorization: Bearer <token> or Basic base64(user:<token>) for Git CLI
    if !authorized {
        if let Some(auth_hdr) = req
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
        {
            if let Some(bearer) = auth_hdr.strip_prefix("Bearer ") {
                if bearer.trim().as_bytes().ct_eq(expected.as_bytes()).into() {
                    authorized = true;
                }
            } else if let Some(b64) = auth_hdr.strip_prefix("Basic ") {
                use base64::Engine as _;
                if let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(b64.trim()) {
                    if let Ok(s) = String::from_utf8(raw) {
                        let pass = s.split_once(':').map(|(_, p)| p).unwrap_or(&s);
                        if pass.as_bytes().ct_eq(expected.as_bytes()).into() {
                            authorized = true;
                        }
                    }
                }
            }
        }
    }

    if !authorized {
        let is_git = req.uri().path().starts_with("/git/");
        let mut resp = (StatusCode::UNAUTHORIZED, "Local session auth required").into_response();
        if is_git {
            resp.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                HeaderValue::from_static("Basic realm=\"encollab-git\""),
            );
        }
        return resp;
    }
    let resp = next.run(req).await;
    trace!(
        "{} completed in {} ms",
        resp.status(),
        now.elapsed().as_millis()
    );
    resp
}

pub async fn serve_web_ui(engine: ClientEngine, bind_addr: SocketAddr) -> anyhow::Result<()> {
    engine.spawn_reminder_loop(|| true);
    let app = build_web_ui_router(engine);
    let listener = TcpListener::bind(bind_addr).await?;
    println!(
        "encollab-client Web UI & Git HTTP bridge listening on http://{}",
        listener.local_addr()?
    );
    axum::serve(listener, app).await?;
    Ok(())
}

fn parse_space(s: &str) -> Result<SpaceId, (StatusCode, String)> {
    if s.starts_with("t1") {
        TeamId::decode(s)
            .map(SpaceId::Team)
            .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))
    } else {
        UserId::decode(s)
            .map(SpaceId::Personal)
            .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))
    }
}

fn internal_err(e: impl std::fmt::Display) -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
}

async fn serve_index(State(st): State<WebUiState>) -> impl IntoResponse {
    Html(st.assets.load("index.html"))
}

async fn serve_css(State(st): State<WebUiState>) -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        st.assets.load("app.css"),
    )
}

async fn serve_js(State(st): State<WebUiState>) -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        st.assets.load("app.js"),
    )
}

async fn serve_sheet_js(State(st): State<WebUiState>) -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        st.assets.load("sheet.js"),
    )
}

async fn serve_csp_js(State(st): State<WebUiState>) -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        st.assets.load("csp.js"),
    )
}

async fn serve_onboarding_css(State(st): State<WebUiState>) -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        st.assets.load("onboarding.css"),
    )
}

async fn serve_onboarding_js(State(st): State<WebUiState>) -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        st.assets.load("onboarding.js"),
    )
}

async fn serve_favicon(State(st): State<WebUiState>) -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "image/svg+xml")],
        st.assets.load("favicon.svg"),
    )
}

async fn api_local_ws(ws: WebSocketUpgrade, State(st): State<WebUiState>) -> Response {
    ws.on_upgrade(move |socket| handle_local_ws(socket, st.engine))
}

async fn handle_local_ws(socket: WebSocket, engine: ClientEngine) {
    let mut rx = engine.subscribe_ui_events();
    let (mut ws_tx, mut ws_rx) = socket.split();

    let send_task = tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(2));
        let mut previous = (0,false);
        loop {
            let ev = tokio::select! {
                event = rx.recv() => match event { Ok(ev) => ev, Err(_) => break },
                _ = tick.tick() => {
                    let Ok(count) = engine.pending_count() else { continue };
                    let attention = engine.outbox_attention.load(std::sync::atomic::Ordering::Relaxed);
                    if (count,attention) != previous {
                        previous = (count,attention);
                        let msg = serde_json::json!({"kind":"outbox","payload":count,"attention":attention});
                        if ws_tx.send(Message::Text(msg.to_string().into())).await.is_err() { break; }
                    }
                    continue;
                }
            };
            let locked = ev.kind == "locked";
            // Embed an already encoded JSON payload directly, avoiding a second
            // escaping pass and a second JSON.parse in every open browser.
            #[derive(Serialize)]
            struct Frame<'a> {
                kind: &'a str,
                space_id: &'a str,
                payload: &'a serde_json::value::RawValue,
            }
            let encoded = match ev.payload.as_deref().and_then(|p| serde_json::from_str(p).ok()) {
                Some(payload) => serde_json::to_string(&Frame {
                    kind: &ev.kind, space_id: &ev.space_id, payload,
                }),
                None => serde_json::to_string(&ev),
            };
            if let Ok(txt) = encoded {
                debug!("websocket send {}", ev.kind);
                if ws_tx.send(Message::Text(txt.into())).await.is_err() || locked {
                    break;
                }
            }
        }
    });

    // A lagged broadcast receiver must close the socket so the browser
    // reconnects and reloads its snapshot instead of going silently stale.
    let mut sender = send_task;
    tokio::select! {
        _ = &mut sender => {}
        _ = async { while let Some(Ok(_)) = ws_rx.next().await {} } => sender.abort(),
    }
}

#[derive(Serialize)]
struct MeInfo {
    user_id: String,
    device_id: String,
    display_name: String,
    server_role: ServerRole,
    git_token: String,
    version: String,
}

async fn api_server_version(State(st): State<WebUiState>) -> Json<Option<String>> {
    Json(st.engine.transport.server_version().await)
}

async fn api_me(State(st): State<WebUiState>) -> Json<MeInfo> {
    Json(MeInfo {
        user_id: st.engine.user_id().encode(),
        device_id: st.engine.device_id().encode(),
        display_name: st.engine.display_name(),
        server_role: st.engine.server_role(),
        git_token: st.engine.local_api_token(),
        version: APP_VERSION.to_string(),
    })
}

#[derive(Serialize)]
struct DevicesResp {
    current_device_id: String,
    current_puk_gen: u32,
    active_devices: Vec<String>,
    revoked_devices: Vec<String>,
    merkle_tree_size: u64,
    merkle_root_hex: String,
    autounlock_enabled: bool,
    passphrase_required: bool,
}

async fn api_devices(
    State(st): State<WebUiState>,
) -> Result<Json<DevicesResp>, (StatusCode, String)> {
    let uid = st.engine.user_id();
    let ustate = st
        .engine
        .fetch_and_verify_user(&uid)
        .await
        .map_err(internal_err)?;
    let mr = st.engine.pinned_merkle_root();
    Ok(Json(DevicesResp {
        current_device_id: st.engine.device_id().encode(),
        current_puk_gen: ustate.current_puk_gen,
        active_devices: ustate.active_devices.keys().map(|d| d.encode()).collect(),
        revoked_devices: ustate.revoked_devices.iter().map(|d| d.encode()).collect(),
        merkle_tree_size: mr.as_ref().map(|r| r.tree_size).unwrap_or(0),
        merkle_root_hex: mr.map(|r| r.root_hash.to_hex()).unwrap_or_default(),
        autounlock_enabled: st.engine.is_autounlock_enabled(),
        passphrase_required: !crate::engine::keystore_has_no_passphrase(&st.engine.data_dir),
    }))
}

#[derive(Deserialize)]
struct SetAutoUnlockBody {
    enabled: bool,
}

async fn api_set_autounlock(
    State(st): State<WebUiState>,
    Json(body): Json<SetAutoUnlockBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    if body.enabled {
        st.engine.enable_autounlock().map_err(internal_err)?;
    } else {
        st.engine.disable_autounlock().map_err(internal_err)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn api_revoke_device(
    State(st): State<WebUiState>,
    Path(did_str): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let did = DeviceId::decode(&did_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let new_puk_gen = st.engine.revoke_device(did).await.map_err(internal_err)?;
    Ok(Json(serde_json::json!({ "new_puk_gen": new_puk_gen })))
}

#[derive(Deserialize)]
struct PairApproveBody {
    request_b64: String,
}

async fn api_pair_approve(
    State(st): State<WebUiState>,
    Json(body): Json<PairApproveBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (sas_code, approval_b64) = st
        .engine
        .approve_pairing_request(&body.request_b64)
        .await
        .map_err(internal_err)?;
    Ok(Json(
        serde_json::json!({ "sas_code": sas_code, "approval_b64": approval_b64 }),
    ))
}

async fn api_get_workspace(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
) -> Result<Json<Option<crate::local_db::WorkspaceView>>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    Ok(Json(
        st.engine.db.get_workspace(&space).map_err(internal_err)?,
    ))
}

#[derive(Deserialize)]
struct UpdateWorkspaceBody {
    name: String,
    description: String,
    issue_prefix: String,
    kanban_columns: Vec<String>,
    issue_fields: Option<Vec<String>>,
}

async fn api_update_workspace(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Json(body): Json<UpdateWorkspaceBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    st.engine
        .publish_event(
            space,
            encollab_proto::EventPayload::WorkspaceMetaUpdate {
                name: body.name,
                description: body.description,
                issue_prefix: body.issue_prefix.to_uppercase(),
                kanban_columns: body.kanban_columns,
                issue_fields: body.issue_fields,
            },
        )
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn api_create_snapshot(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let up_to_seq = st
        .engine
        .create_and_upload_snapshot(space)
        .await
        .map_err(internal_err)?;
    Ok(Json(serde_json::json!({ "up_to_seq": up_to_seq })))
}

async fn api_call_sframe_key(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Query(q): Query<EphQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    use base64::Engine as _;
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let room = q.room.unwrap_or_else(|| "general".into());
    if let Some(rt) = st.get_realtime() {
        let engine = st.engine.clone();
        let name = room.clone();
        tokio::spawn(async move {
            let _ = rt.join_ephemeral_room(&engine, tid, &name).await;
        });
    }
    let (epoch, key) = st
        .engine
        .derive_sframe_room_key(tid, &room)
        .await
        .map_err(internal_err)?;
    Ok(Json(serde_json::json!({
        "epoch": epoch,
        "room": room,
        "sframe_key_b64": base64::engine::general_purpose::STANDARD.encode(key),
    })))
}

#[derive(Deserialize)]
struct CallSignalBody {
    room: String,
    signal: serde_json::Value,
}

async fn api_call_signal(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Json(body): Json<CallSignalBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    if let Some(rt) = st.get_realtime() {
        let _ = rt.join_ephemeral_room(&st.engine, tid, &body.room).await;
        let payload = format!(
            "::webrtc::{}",
            serde_json::to_string(&body.signal).unwrap_or_default()
        );
        rt.send_ephemeral_message(&st.engine, tid, &body.room, &payload)
            .await
            .map_err(internal_err)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
pub(crate) struct TeamListItem {
    team_id: String,
    role: TeamRole,
    current_epoch: u32,
    name: Option<String>,
}

pub(crate) fn team_list_from_cache(engine: &ClientEngine) -> Result<Vec<TeamListItem>, (StatusCode, String)> {
    let memberships = engine.cached_my_teams().map_err(internal_err)?;
    let mut out = Vec::new();
    for m in memberships {
        let space = SpaceId::Team(m.team_id);
        let name = engine
            .db
            .get_workspace(&space)
            .ok()
            .flatten()
            .map(|w| w.name);
        out.push(TeamListItem {
            team_id: m.team_id.encode(),
            role: m.role,
            current_epoch: m.current_epoch,
            name,
        });
    }
    Ok(out)
}

fn spawn_teams_refresh(st: WebUiState) {
    if !st.engine.try_begin_teams_refresh() {
        return;
    }
    tokio::spawn(async move {
        let previous: Vec<String> = st
            .engine
            .cached_my_teams()
            .unwrap_or_default()
            .into_iter()
            .map(|m| m.team_id.encode())
            .collect();
        match st.engine.list_my_teams().await {
            Ok(memberships) => {
                let mut changed = memberships.len() != previous.len();
                for m in &memberships {
                    if !previous.iter().any(|id| id == &m.team_id.encode()) {
                        changed = true;
                    }
                    let space = SpaceId::Team(m.team_id);
                    if st.engine.is_live(space) { continue; }
                    let cursor = st.engine.db.get_sync_cursor(&space).unwrap_or(0);
                    let has_ws = st.engine.db.get_workspace(&space).ok().flatten().is_some();
                    if cursor == 0 || !has_ws {
                        if let Err(e) = st.engine.sync_space(space).await {
                            tracing::warn!("auto-sync failed for team {}: {}", m.team_id, e);
                        } else {
                            changed = true;
                        }
                    } else {
                        st.engine.spawn_sync_notify(space);
                    }
                    if let Some(rt) = st.get_realtime() {
                        rt.watch_team(&st.engine, m.team_id).await;
                    }
                }
                if changed {
                    st.engine
                        .notify_ui("membership_changed", &st.engine.user_id().encode());
                }
            }
            Err(e) => tracing::warn!("background team refresh failed: {}", e),
        }
        st.engine.end_teams_refresh();
    });
}

fn spawn_known_space_syncs(engine: &ClientEngine) {
    engine.spawn_sync_notify(SpaceId::Personal(engine.user_id()));
    if let Ok(teams) = engine.cached_my_teams() {
        for m in teams {
            engine.spawn_sync_notify(SpaceId::Team(m.team_id));
        }
    }
}

async fn api_list_teams(
    State(st): State<WebUiState>,
) -> Result<Json<Vec<TeamListItem>>, (StatusCode, String)> {
    let out = team_list_from_cache(&st.engine)?;
    if !st.engine.is_live(SpaceId::Personal(st.engine.user_id())) { spawn_teams_refresh(st); }
    Ok(Json(out))
}

#[derive(Deserialize)]
struct CreateTeamBody {
    name: String,
    description: String,
    issue_prefix: String,
}

async fn api_create_team(
    State(st): State<WebUiState>,
    Json(body): Json<CreateTeamBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let tid = st
        .engine
        .create_team(&body.name, &body.description, &body.issue_prefix)
        .await
        .map_err(internal_err)?;
    if let Some(rt) = st.get_realtime() {
        rt.watch_team(&st.engine, tid).await;
    }
    st.engine.notify_ui("membership_changed", &tid.encode());
    Ok(Json(serde_json::json!({ "team_id": tid.encode() })))
}

#[derive(Serialize)]
struct TeamMemberInfo {
    user_id: String,
    role: TeamRole,
}

#[derive(Serialize)]
struct TeamMembersResp {
    current_epoch: u32,
    members: Vec<TeamMemberInfo>,
}

/// True when a background team refresh produced a different epoch or membership
/// set than the cached snapshot that was already returned to the UI.
fn cached_team_members_changed(
    cached_epoch: u32,
    cached: &[(UserId, TeamRole)],
    refreshed_epoch: u32,
    refreshed: &BTreeMap<UserId, TeamRole>,
) -> bool {
    if refreshed_epoch != cached_epoch {
        return true;
    }
    if cached.len() != refreshed.len() {
        return true;
    }
    let cached_map: BTreeMap<UserId, TeamRole> = cached.iter().copied().collect();
    cached_map.len() != cached.len() || cached_map != *refreshed
}

/// Refresh cached team members in the background. Notify the UI only when the
/// refreshed epoch or `(user_id, role)` set differs from the snapshot already
/// returned. Concurrent refreshes for the same team are coalesced.
fn spawn_cached_team_members_refresh(
    engine: ClientEngine,
    tid: TeamId,
    cached_epoch: u32,
    cached: Vec<(UserId, TeamRole)>,
) {
    if engine.is_live(SpaceId::Team(tid)) || !engine.try_begin_team_members_refresh(&tid) {
        return;
    }
    tokio::spawn(async move {
        match engine.refresh_team(&tid).await {
            Ok((verified, _)) => {
                if cached_team_members_changed(
                    cached_epoch,
                    &cached,
                    verified.current_ptk_gen,
                    &verified.members,
                ) {
                    engine.notify_ui("membership_changed", &tid.encode());
                }
            }
            Err(e) => tracing::warn!(
                "background team members refresh failed for {}: {}",
                tid.encode(),
                e
            ),
        }
        engine.end_team_members_refresh(&tid);
    });
}

async fn api_team_members(
    State(st): State<WebUiState>,
    Path(team_str): Path<String>,
) -> Result<Json<TeamMembersResp>, (StatusCode, String)> {
    let tid = TeamId::decode(&team_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    if let Some((epoch, cached)) = st.engine.cached_team_members(&tid).map_err(internal_err)? {
        spawn_cached_team_members_refresh(st.engine.clone(), tid, epoch, cached.clone());
        let members = cached
            .into_iter()
            .map(|(u, role)| TeamMemberInfo {
                user_id: u.encode(),
                role,
            })
            .collect();
        return Ok(Json(TeamMembersResp {
            current_epoch: epoch,
            members,
        }));
    }
    let (verified, _) = st.engine.refresh_team(&tid).await.map_err(internal_err)?;
    let members = verified
        .members
        .into_iter()
        .map(|(u, role)| TeamMemberInfo {
            user_id: u.encode(),
            role,
        })
        .collect();
    Ok(Json(TeamMembersResp {
        current_epoch: verified.current_ptk_gen,
        members,
    }))
}

#[derive(Serialize)]
struct SpaceMemberItem {
    user_id: String,
    display_name: String,
    role: String,
}

async fn api_space_members(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
) -> Result<Json<Vec<SpaceMemberItem>>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let contacts = st.engine.db.list_contacts().map_err(internal_err)?;
    let name_for = |uid: &str| -> String {
        if uid == st.engine.user_id().encode() {
            format!("{} (you)", st.engine.display_name())
        } else {
            contacts
                .iter()
                .find(|c| c.user_id == uid)
                .map(|c| c.display_name.clone())
                .unwrap_or_else(|| format!("{}...", &uid[..uid.len().min(12)]))
        }
    };
    let out = match space {
        SpaceId::Personal(uid) => vec![SpaceMemberItem {
            user_id: uid.encode(),
            display_name: name_for(&uid.encode()),
            role: "owner".into(),
        }],
        SpaceId::Team(tid) => {
            let members = if let Some((epoch, cached)) =
                st.engine.cached_team_members(&tid).map_err(internal_err)?
            {
                spawn_cached_team_members_refresh(st.engine.clone(), tid, epoch, cached.clone());
                cached
            } else {
                let (verified, _) = st.engine.refresh_team(&tid).await.map_err(internal_err)?;
                verified.members.into_iter().collect()
            };
            members
                .into_iter()
                .map(|(u, r)| {
                    let us = u.encode();
                    SpaceMemberItem {
                        display_name: name_for(&us),
                        user_id: us,
                        role: format!("{r:?}").to_lowercase(),
                    }
                })
                .collect()
        }
    };
    Ok(Json(out))
}

#[derive(Deserialize)]
struct AddMemberBody {
    user_id: String,
    role: TeamRole,
}

async fn api_add_team_member(
    State(st): State<WebUiState>,
    Path(team_str): Path<String>,
    Json(body): Json<AddMemberBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let tid = TeamId::decode(&team_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let uid =
        UserId::decode(&body.user_id).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    st.engine
        .add_team_member(&tid, uid, body.role)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct RemoveMemberBody {
    user_id: String,
}

async fn api_remove_team_member(
    State(st): State<WebUiState>,
    Path(team_str): Path<String>,
    Json(body): Json<RemoveMemberBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let tid = TeamId::decode(&team_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let uid =
        UserId::decode(&body.user_id).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let new_epoch = st
        .engine
        .remove_team_member(&tid, uid)
        .await
        .map_err(internal_err)?;
    Ok(Json(serde_json::json!({ "new_epoch": new_epoch })))
}

async fn api_change_team_member_role(
    State(st): State<WebUiState>,
    Path(team_str): Path<String>,
    Json(body): Json<AddMemberBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let tid = TeamId::decode(&team_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let uid =
        UserId::decode(&body.user_id).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    st.engine
        .change_team_member_role(&tid, uid, body.role)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct AcceptContactBody {
    target_user_id: String,
    display_name: String,
}

async fn api_accept_contact_request(
    State(st): State<WebUiState>,
    Json(body): Json<AcceptContactBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let uid = UserId::decode(&body.target_user_id)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    st.engine
        .db
        .upsert_contact(&uid, &body.display_name, true, "Accepted")
        .map_err(internal_err)?;
    st.engine.sync_accepted_contacts().await.map_err(internal_err)?;
    st.engine
        .send_contact_request(uid, "Accepted your contact request", true, None)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn api_list_contacts(
    State(st): State<WebUiState>,
) -> Result<Json<Vec<crate::local_db::ContactView>>, (StatusCode, String)> {
    Ok(Json(st.engine.db.list_contacts().map_err(internal_err)?))
}

#[derive(Deserialize)]
struct ContactTargetBody {
    target_user_id: String,
}

fn pending_contact_target(
    st: &WebUiState,
    target_user_id: &str,
) -> Result<UserId, (StatusCode, String)> {
    let uid =
        UserId::decode(target_user_id).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    if uid == st.engine.user_id() {
        return Err((
            StatusCode::BAD_REQUEST,
            "cannot ignore or delete your own contact entry".into(),
        ));
    }
    let contact = st
        .engine
        .db
        .get_contact(&uid)
        .map_err(internal_err)?
        .ok_or((StatusCode::NOT_FOUND, "contact request not found".into()))?;
    if contact.accepted {
        return Err((
            StatusCode::BAD_REQUEST,
            "only a pending contact request can be ignored or deleted".into(),
        ));
    }
    Ok(uid)
}

async fn api_ignore_contact_request(
    State(st): State<WebUiState>,
    Json(body): Json<ContactTargetBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let uid = pending_contact_target(&st, &body.target_user_id)?;
    let updated = st
        .engine
        .db
        .ignore_pending_contact(&uid)
        .map_err(internal_err)?;
    if !updated {
        return Err((StatusCode::NOT_FOUND, "contact request not found".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn api_delete_contact_request(
    State(st): State<WebUiState>,
    Json(body): Json<ContactTargetBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let uid = pending_contact_target(&st, &body.target_user_id)?;
    let deleted = st
        .engine
        .db
        .delete_pending_contact(&uid)
        .map_err(internal_err)?;
    if !deleted {
        return Err((StatusCode::NOT_FOUND, "contact request not found".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ContactReqBody {
    target_user_id: String,
    note: String,
}

async fn api_send_contact_request(
    State(st): State<WebUiState>,
    Json(body): Json<ContactReqBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let uid = UserId::decode(&body.target_user_id)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    st.engine
        .send_contact_request(uid, &body.note, false, None)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn api_pull_inbox(State(st): State<WebUiState>) -> Result<Json<usize>, (StatusCode, String)> {
    let msgs = st.engine.pull_inbox().await.map_err(internal_err)?;
    Ok(Json(msgs.len()))
}

async fn api_alerts(
    State(st): State<WebUiState>,
) -> Result<Json<Vec<crate::local_db::SecurityAlert>>, (StatusCode, String)> {
    Ok(Json(
        st.engine.db.list_security_alerts().map_err(internal_err)?,
    ))
}

async fn clear_api_alerts(
    State(st): State<WebUiState>,
) -> Result<StatusCode, (StatusCode, String)> {
    st.engine.db.clear_security_alerts().map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn api_sync_space(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let (applied, rejected) = st.engine.sync_space(space).await.map_err(internal_err)?;
    Ok(Json(
        serde_json::json!({ "applied": applied, "rejected": rejected }),
    ))
}

async fn api_list_channels(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
) -> Result<Json<Vec<crate::local_db::ChannelView>>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let channels = st.engine.db.list_channels(&space).map_err(internal_err)?;
    st.engine.spawn_sync_notify(space);
    Ok(Json(channels))
}

#[derive(Deserialize)]
struct ChannelNotificationsBody {
    channel_id: String,
    mode: encollab_proto::ChannelNotificationMode,
}

async fn api_channel_notifications(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Json(body): Json<ChannelNotificationsBody>,
) -> Result<Json<encollab_proto::ChannelNotificationMode>, (StatusCode, String)> {
    let target_space = parse_space(&space_str)?;
    let personal = SpaceId::Personal(st.engine.user_id());
    if body.channel_id.is_empty() || matches!(target_space, SpaceId::Personal(_) if target_space != personal) {
        return Err((StatusCode::BAD_REQUEST, "invalid channel or space".into()));
    }
    st.engine.publish_event(personal, encollab_proto::EventPayload::ChannelNotifications {
        target_space, channel_id: body.channel_id.clone(), mode: body.mode,
    }).await.map_err(internal_err)?;
    st.engine.db.notification_mode(target_space, &body.channel_id).map(Json).map_err(internal_err)
}

#[derive(Deserialize)]
struct CreateChannelBody {
    channel_id: String,
    name: String,
    topic: String,
}

async fn api_create_channel(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Json(body): Json<CreateChannelBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    st.engine
        .create_channel(space, &body.channel_id, &body.name, &body.topic)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ChannelQuery {
    channel: Option<String>,
}

async fn api_list_messages(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Query(q): Query<ChannelQuery>,
) -> Result<Json<Vec<crate::local_db::ChatMessageView>>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let ch = q.channel.unwrap_or_else(|| "general".into());
    let messages = st
        .engine
        .db
        .list_messages(&space, &ch, 200)
        .map_err(internal_err)?;
    st.engine.spawn_sync_notify(space);
    Ok(Json(messages))
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
}

async fn api_search_messages(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Query(q): Query<SearchQuery>,
) -> Result<Json<Vec<crate::local_db::ChatMessageView>>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    Ok(Json(
        st.engine
            .db
            .search_messages(&space, &q.q, 100)
            .map_err(internal_err)?,
    ))
}

#[derive(Deserialize)]
struct SendMsgBody {
    channel_id: String,
    body_md: String,
    reply_to: Option<String>,
    also_send_to_channel: Option<bool>,
    calendar_invite: Option<CalendarInviteDetails>,
}

async fn api_send_message(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Json(body): Json<SendMsgBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let mid = match (body.reply_to, body.calendar_invite) {
        (Some(parent_id), None) => st
            .engine
            .send_thread_reply(
                space,
                &body.channel_id,
                &parent_id,
                &body.body_md,
                body.also_send_to_channel.unwrap_or(false),
            )
            .await
            .map_err(internal_err)?,
        (reply_to, cal) => st
            .engine
            .send_chat_message(space, &body.channel_id, &body.body_md, reply_to, cal)
            .await
            .map_err(internal_err)?,
    };
    Ok(Json(serde_json::json!({ "message_id": mid })))
}

async fn api_list_pinned_messages(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Query(q): Query<ChannelQuery>,
) -> Result<Json<Vec<crate::local_db::ChatMessageView>>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let ch = q.channel.unwrap_or_else(|| "general".into());
    Ok(Json(
        st.engine
            .db
            .list_pinned_messages(&space, &ch)
            .map_err(internal_err)?,
    ))
}

#[derive(Deserialize)]
struct EditMsgBody {
    channel_id: String,
    body_md: String,
}

async fn api_edit_message(
    State(st): State<WebUiState>,
    Path((space_str, message_id)): Path<(String, String)>,
    Json(body): Json<EditMsgBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    st.engine
        .edit_chat_message(space, &body.channel_id, &message_id, &body.body_md)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn api_delete_message(
    State(st): State<WebUiState>,
    Path((space_str, message_id)): Path<(String, String)>,
    Query(q): Query<ChannelQuery>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let ch = q.channel.unwrap_or_else(|| "general".into());
    st.engine
        .delete_chat_message(space, &ch, &message_id)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ReactMsgBody {
    channel_id: String,
    emoji: String,
    added: bool,
}

async fn api_react_message(
    State(st): State<WebUiState>,
    Path((space_str, message_id)): Path<(String, String)>,
    Json(body): Json<ReactMsgBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    st.engine
        .react_chat_message(
            space,
            &body.channel_id,
            &message_id,
            &body.emoji,
            body.added,
        )
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct PinMsgBody {
    channel_id: String,
    pinned: bool,
}

async fn api_pin_message(
    State(st): State<WebUiState>,
    Path((space_str, message_id)): Path<(String, String)>,
    Json(body): Json<PinMsgBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    st.engine
        .pin_chat_message(space, &body.channel_id, &message_id, body.pinned)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct EphQuery {
    room: Option<String>,
}

async fn api_list_ephemeral(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Query(q): Query<EphQuery>,
) -> Result<Json<Vec<EphemeralMessageView>>, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let room = q.room.unwrap_or_else(|| "general".into());
    if let Some(rt) = st.get_realtime() {
        let _ = rt.join_ephemeral_room(&st.engine, tid, &room).await;
    }
    Ok(Json(st.engine.list_ephemeral_in_ram(tid, &room)))
}

#[derive(Deserialize)]
struct SendEphBody {
    room: String,
    body: String,
}

async fn api_send_ephemeral(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Json(body): Json<SendEphBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    if let Some(rt) = st.get_realtime() {
        let _ = rt.join_ephemeral_room(&st.engine, tid, &body.room).await;
        rt.send_ephemeral_message(&st.engine, tid, &body.room, &body.body)
            .await
            .map_err(internal_err)?;
    } else {
        st.engine.record_ephemeral_in_ram(EphemeralMessageView {
            team_id: tid.encode(),
            room_name: body.room,
            sender_user_id: st.engine.user_id().encode(),
            body: body.body,
            timestamp_ms: chrono::Utc::now().timestamp_millis(),
        });
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn api_wipe_ephemeral(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Query(q): Query<EphQuery>,
) -> Result<StatusCode, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let room = q.room.unwrap_or_else(|| "general".into());
    st.engine.wipe_ephemeral_room(tid, &room);
    Ok(StatusCode::NO_CONTENT)
}

async fn api_list_issue_views(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
) -> Result<Json<Vec<crate::local_db::SavedIssueView>>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let views = st
        .engine
        .db
        .list_issue_views(&space)
        .map_err(internal_err)?;
    st.engine.spawn_sync_notify(space);
    Ok(Json(views))
}

#[derive(Deserialize)]
struct UpsertIssueViewBody {
    view_id: Option<String>,
    name: String,
    filter: serde_json::Value,
    list: serde_json::Value,
}

async fn api_upsert_issue_view(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Json(body): Json<UpsertIssueViewBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let view_id = st
        .engine
        .upsert_issue_view(space, body.view_id, &body.name, &body.filter, &body.list)
        .await
        .map_err(internal_err)?;
    Ok(Json(serde_json::json!({ "view_id": view_id })))
}

async fn api_delete_issue_view(
    State(st): State<WebUiState>,
    Path((space_str, view_id)): Path<(String, String)>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    st.engine
        .delete_issue_view(space, &view_id)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn api_list_issues(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Query(filter): Query<crate::local_db::IssueSearchFilter>,
) -> Result<Json<Vec<crate::local_db::IssueView>>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let issues = st
        .engine
        .db
        .advanced_search_issues(&space, &filter)
        .map_err(internal_err)?;
    st.engine.spawn_sync_notify(space);
    Ok(Json(issues))
}

async fn api_delete_issue(
    State(st): State<WebUiState>,
    Path((space_str, issue_id)): Path<(String, String)>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    st.engine
        .delete_issue_in_space(space, &issue_id)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum BulkIssueAction {
    SetStatus { status: String },
    SetPriority { priority: String },
    SetAssignee { assignee_id: Option<String> },
    AddTag { tag: String },
    RemoveTag { tag: String },
    Delete,
}

#[derive(Deserialize)]
struct BulkIssuesBody {
    issue_ids: Vec<String>,
    #[serde(flatten)]
    op: BulkIssueAction,
}

async fn api_bulk_issues(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Json(body): Json<BulkIssuesBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let mut updated = 0usize;
    for iid in &body.issue_ids {
        match &body.op {
            BulkIssueAction::SetStatus { status } => {
                st.engine
                    .update_issue_field_in_space(
                        space,
                        iid,
                        IssueScalarField::Status(status.clone()),
                    )
                    .await
                    .map_err(internal_err)?;
            }
            BulkIssueAction::SetPriority { priority } => {
                st.engine
                    .update_issue_field_in_space(
                        space,
                        iid,
                        IssueScalarField::Priority(priority.clone()),
                    )
                    .await
                    .map_err(internal_err)?;
            }
            BulkIssueAction::SetAssignee { assignee_id } => {
                let uid = assignee_id
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(UserId::decode)
                    .transpose()
                    .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
                st.engine
                    .update_issue_field_in_space(space, iid, IssueScalarField::Assignee(uid))
                    .await
                    .map_err(internal_err)?;
            }
            BulkIssueAction::AddTag { tag } => {
                st.engine
                    .set_issue_tag_in_space(space, iid, tag, true)
                    .await
                    .map_err(internal_err)?;
            }
            BulkIssueAction::RemoveTag { tag } => {
                st.engine
                    .set_issue_tag_in_space(space, iid, tag, false)
                    .await
                    .map_err(internal_err)?;
            }
            BulkIssueAction::Delete => {
                st.engine
                    .delete_issue_in_space(space, iid)
                    .await
                    .map_err(internal_err)?;
            }
        }
        updated += 1;
    }
    Ok(Json(serde_json::json!({ "updated": updated })))
}

#[derive(Serialize)]
struct IssueDetailResp {
    issue: crate::local_db::IssueView,
    comments: Vec<crate::local_db::IssueCommentView>,
    activity: Vec<crate::local_db::IssueActivityView>,
    git_links: Vec<(String, String, String)>,
    links: Vec<crate::local_db::IssueLinkView>,
    referencing_prs: Vec<crate::local_db::PullRequestView>,
}

async fn api_get_issue_detail(
    State(st): State<WebUiState>,
    Path((space_str, issue_id)): Path<(String, String)>,
) -> Result<Json<IssueDetailResp>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let issue = match st
        .engine
        .db
        .get_issue(&space, &issue_id)
        .map_err(internal_err)?
    {
        Some(v) => v,
        None => st
            .engine
            .db
            .get_issue_by_key(&space, &issue_id)
            .map_err(internal_err)?
            .ok_or_else(|| (StatusCode::NOT_FOUND, "issue not found".into()))?,
    };
    let comments = st
        .engine
        .db
        .list_issue_comments(&space, &issue.issue_id)
        .map_err(internal_err)?;
    let activity = st
        .engine
        .db
        .get_issue_activity(&space, &issue.issue_id)
        .map_err(internal_err)?;
    let git_links = st
        .engine
        .db
        .list_git_links_for_issue(&space, &issue.issue_key)
        .map_err(internal_err)?;
    let links = st
        .engine
        .db
        .list_issue_links(&space, &issue.issue_id)
        .map_err(internal_err)?;
    let all_prs = st
        .engine
        .db
        .list_pull_requests(&space, None)
        .map_err(internal_err)?;
    let referencing_prs = all_prs
        .into_iter()
        .filter(|pr| {
            let text = format!("{}\n{}", pr.title, pr.description_md);
            extract_issue_keys(&text)
                .into_iter()
                .chain(extract_closing_issue_keys(&text))
                .any(|k| k.eq_ignore_ascii_case(&issue.issue_key))
        })
        .collect();
    Ok(Json(IssueDetailResp {
        issue,
        comments,
        activity,
        git_links,
        links,
        referencing_prs,
    }))
}

#[derive(Deserialize)]
struct CreateIssueBody {
    title: String,
    status: String,
    priority: String,
    assignee_id: Option<String>,
    description_md: String,
    tags: Vec<String>,
    custom_fields: Vec<(String, String)>,
}

async fn api_create_issue(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Json(body): Json<CreateIssueBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let assignee = body
        .assignee_id
        .as_deref()
        .map(UserId::decode)
        .transpose()
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let (id, key) = st
        .engine
        .create_issue_in_space(
            space,
            &body.title,
            &body.status,
            &body.priority,
            assignee,
            &body.description_md,
            body.tags,
            body.custom_fields,
        )
        .await
        .map_err(internal_err)?;
    Ok(Json(
        serde_json::json!({ "issue_id": id, "issue_key": key }),
    ))
}

async fn api_update_issue_field(
    State(st): State<WebUiState>,
    Path((space_str, issue_id)): Path<(String, String)>,
    Json(field): Json<IssueScalarField>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    st.engine
        .update_issue_field_in_space(space, &issue_id, field)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ToggleTagBody {
    tag: String,
    added: bool,
}

async fn api_toggle_issue_tag(
    State(st): State<WebUiState>,
    Path((space_str, issue_id)): Path<(String, String)>,
    Json(body): Json<ToggleTagBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    st.engine
        .set_issue_tag_in_space(space, &issue_id, &body.tag, body.added)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct CustomFieldBody {
    key: String,
    value: Option<String>,
}

async fn api_set_issue_custom_field(
    State(st): State<WebUiState>,
    Path((space_str, issue_id)): Path<(String, String)>,
    Json(body): Json<CustomFieldBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    st.engine
        .set_issue_custom_field_in_space(space, &issue_id, &body.key, body.value)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct CommentBody {
    body_md: String,
}

async fn api_add_issue_comment(
    State(st): State<WebUiState>,
    Path((space_str, issue_id)): Path<(String, String)>,
    Json(body): Json<CommentBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    st.engine
        .add_issue_comment_in_space(space, &issue_id, &body.body_md)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct AddIssueLinkBody {
    /// "parent_of" | "child_of" | "blocks" | "blocked_by" | "references"
    relation: String,
    target_kind: String, // "issue" | "git_commit" | "file" | "calendar_event"
    target_id: String,   // issue_id/key, commit_oid, file path, or calendar event_id
    repo_name: Option<String>,
    ref_name: Option<String>,
}

async fn api_add_issue_link(
    State(st): State<WebUiState>,
    Path((space_str, issue_id)): Path<(String, String)>,
    Json(body): Json<AddIssueLinkBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let mut source_id = issue_id.clone();
    let (rel, target) = match body.relation.as_str() {
        "child_of" => {
            if body.target_kind != "issue" {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "child_of only applies to issues".into(),
                ));
            }
            let target_issue = st
                .engine
                .db
                .get_issue(&space, &body.target_id)
                .map_err(internal_err)?
                .or_else(|| {
                    st.engine
                        .db
                        .get_issue_by_key(&space, &body.target_id)
                        .ok()
                        .flatten()
                })
                .ok_or_else(|| (StatusCode::NOT_FOUND, "target issue not found".into()))?;
            source_id = target_issue.issue_id;
            (
                IssueLinkRelation::Parent,
                IssueLinkTarget::Issue { issue_id },
            )
        }
        "blocked_by" => {
            if body.target_kind != "issue" {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "blocked_by only applies to issues".into(),
                ));
            }
            let target_issue = st
                .engine
                .db
                .get_issue(&space, &body.target_id)
                .map_err(internal_err)?
                .or_else(|| {
                    st.engine
                        .db
                        .get_issue_by_key(&space, &body.target_id)
                        .ok()
                        .flatten()
                })
                .ok_or_else(|| (StatusCode::NOT_FOUND, "target issue not found".into()))?;
            source_id = target_issue.issue_id;
            (
                IssueLinkRelation::Blocks,
                IssueLinkTarget::Issue { issue_id },
            )
        }
        other => {
            let rel = match other {
                "parent" | "parent_of" => IssueLinkRelation::Parent,
                "blocks" => IssueLinkRelation::Blocks,
                _ => IssueLinkRelation::References,
            };
            let target = match body.target_kind.as_str() {
                "issue" => {
                    let target_issue = st
                        .engine
                        .db
                        .get_issue(&space, &body.target_id)
                        .map_err(internal_err)?
                        .or_else(|| {
                            st.engine
                                .db
                                .get_issue_by_key(&space, &body.target_id)
                                .ok()
                                .flatten()
                        })
                        .ok_or_else(|| (StatusCode::NOT_FOUND, "target issue not found".into()))?;
                    IssueLinkTarget::Issue {
                        issue_id: target_issue.issue_id,
                    }
                }
                "git_commit" => IssueLinkTarget::GitCommit {
                    repo_name: body.repo_name.unwrap_or_default(),
                    ref_name: body.ref_name.unwrap_or_else(|| "HEAD".into()),
                    commit_oid: body.target_id,
                },
                "file" => IssueLinkTarget::File {
                    path: body.target_id,
                },
                "calendar_event" => IssueLinkTarget::CalendarEvent {
                    event_id: body.target_id,
                },
                _ => return Err((StatusCode::BAD_REQUEST, "unsupported target_kind".into())),
            };
            (rel, target)
        }
    };
    let link_id = st
        .engine
        .add_issue_link_in_space(space, &source_id, rel, target)
        .await
        .map_err(internal_err)?;
    Ok(Json(serde_json::json!({ "link_id": link_id })))
}

async fn api_remove_issue_link(
    State(st): State<WebUiState>,
    Path((space_str, _issue_id, link_id)): Path<(String, String, String)>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    st.engine
        .remove_issue_link_in_space(space, &link_id)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct SaveDescBody {
    content: String,
}

async fn api_save_issue_description(
    State(st): State<WebUiState>,
    Path((space_str, issue_id)): Path<(String, String)>,
    Json(body): Json<SaveDescBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    st.engine
        .replace_issue_description_crdt_in_space(space, &issue_id, &body.content)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn api_merged_calendar(
    State(st): State<WebUiState>,
) -> Result<Json<Vec<crate::local_db::CalendarEventView>>, (StatusCode, String)> {
    let events = st
        .engine
        .db
        .list_merged_calendar_events(&[])
        .map_err(internal_err)?;
    if !st.engine.is_live(SpaceId::Personal(st.engine.user_id())) {
        spawn_teams_refresh(st.clone());
    }
    spawn_known_space_syncs(&st.engine);
    Ok(Json(events))
}

#[derive(Deserialize)]
struct UpsertCalBody {
    event_id: Option<String>,
    invite_uid: Option<String>,
    title: String,
    start_ms: i64,
    end_ms: i64,
    timezone: String,
    rrule: Option<String>,
    #[serde(default = "encollab_proto::default_reminder_minutes")]
    reminder_minutes: i32,
    location: String,
    description: String,
}

async fn api_upsert_calendar(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Json(body): Json<UpsertCalBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let eid = st
        .engine
        .upsert_calendar_event(
            space,
            body.event_id,
            body.invite_uid,
            &body.title,
            body.start_ms,
            body.end_ms,
            &body.timezone,
            body.rrule,
            body.reminder_minutes,
            &body.location,
            &body.description,
        )
        .await
        .map_err(internal_err)?;
    Ok(Json(serde_json::json!({ "event_id": eid })))
}

async fn api_delete_calendar(
    State(st): State<WebUiState>,
    Path((space_str, event_id)): Path<(String, String)>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    st.engine
        .delete_calendar_event(space, &event_id)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct RsvpBody {
    invite: CalendarInviteDetails,
    status: RsvpStatus,
    notify_source: bool,
}

async fn api_rsvp_invite(
    State(st): State<WebUiState>,
    Json(body): Json<RsvpBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    st.engine
        .respond_to_calendar_invite(&body.invite, body.status, body.notify_source)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn api_list_files(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
) -> Result<Json<Vec<crate::local_db::FileEntryView>>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let files = st.engine.db.list_files(&space).map_err(internal_err)?;
    st.engine.spawn_sync_notify(space);
    Ok(Json(files))
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

fn editor_origin(headers: &HeaderMap) -> String {
    header_str(headers, "x-encollab-editor")
        .filter(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        .unwrap_or_default()
        .to_owned()
}

async fn api_upload_file(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let encoded_path = header_str(&headers, "x-encollab-path").ok_or((
        StatusCode::BAD_REQUEST,
        "missing X-Encollab-Path header".into(),
    ))?;
    let path = urlencoding::decode(encoded_path)
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                format!("invalid X-Encollab-Path: {e}"),
            )
        })?
        .into_owned();
    if path.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "empty upload path".into()));
    }
    let mime_type = header_str(&headers, header::CONTENT_TYPE.as_str())
        .filter(|s| !s.is_empty() && *s != "application/json")
        .unwrap_or("application/octet-stream")
        .to_string();
    let parent_version_id = header_str(&headers, "x-encollab-parent-version")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let upload = st.engine.upload_file_from_stream(
            space,
            &path,
            &mime_type,
            body.into_data_stream(),
            parent_version_id,
        );
    let ver = crate::engine::EDITOR_SAVE.scope((editor_origin(&headers), None), upload)
        .await
        .map_err(internal_err)?;
    Ok(Json(serde_json::json!({ "version_id": ver })))
}

#[derive(Deserialize)]
struct PathQuery {
    path: String,
}

async fn api_delete_file(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Query(q): Query<PathQuery>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    st.engine
        .delete_file(space, &q.path)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct LiveDocBody {
    path: String,
    content: String,
}

async fn api_get_live_doc(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Query(q): Query<PathQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let content = match st
        .engine
        .db
        .get_live_doc(&space, &q.path)
        .map_err(internal_err)?
    {
        Some((_, md)) => md,
        None => {
            // Fall back to downloading plain .md file if not yet CRDT-initialized
            match st.engine.download_file(space, &q.path).await {
                Ok((_, bytes)) => String::from_utf8_lossy(&bytes).into_owned(),
                Err(_) => String::new(),
            }
        }
    };
    Ok(Json(
        serde_json::json!({ "path": q.path, "content": content }),
    ))
}

async fn api_create_live_doc(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Json(body): Json<LiveDocBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let ver = st
        .engine
        .upload_file(
            space,
            &body.path,
            "text/markdown",
            body.content.as_bytes(),
            None,
            true,
        )
        .await
        .map_err(internal_err)?;
    Ok(Json(serde_json::json!({ "version_id": ver })))
}

async fn api_save_live_doc(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    headers: HeaderMap,
    Json(body): Json<LiveDocBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let save = st.engine.replace_live_doc_crdt(space, &body.path, &body.content);
    crate::engine::EDITOR_SAVE.scope((editor_origin(&headers), Some(body.content.clone())), save)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

fn live_doc_presence_room(path: &str) -> String {
    format!("doc-presence:{path}")
}

fn sanitize_live_doc_cursor(cursor: &serde_json::Value) -> Option<serde_json::Value> {
    let obj = cursor.as_object()?;
    let kind = obj.get("kind")?.as_str()?;
    if !matches!(kind, "md" | "rdoc" | "sheet" | "deck") {
        return None;
    }
    let mut out = serde_json::Map::new();
    out.insert("kind".into(), serde_json::Value::String(kind.to_string()));
    for key in ["offset", "end", "row", "col", "slide"] {
        if let Some(n) = obj.get(key).and_then(|v| v.as_u64()) {
            if n <= 1_000_000 {
                out.insert(key.into(), serde_json::Value::from(n));
            }
        }
    }
    if let Some(field) = obj.get("field").and_then(|v| v.as_str()) {
        if matches!(field, "title" | "body" | "editor" | "preview") {
            out.insert("field".into(), serde_json::Value::String(field.to_string()));
        }
    }
    Some(serde_json::Value::Object(out))
}

#[derive(Deserialize)]
struct LiveDocPresenceBody {
    path: String,
    #[serde(default)]
    cursor: Option<serde_json::Value>,
}

async fn api_live_doc_presence(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Json(body): Json<LiveDocPresenceBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let SpaceId::Team(tid) = space else {
        return Ok(StatusCode::NO_CONTENT);
    };
    if body.path.is_empty() || body.path.len() > 1024 {
        return Err((StatusCode::BAD_REQUEST, "invalid live doc path".into()));
    }
    let room = live_doc_presence_room(&body.path);
    if let Some(rt) = st.get_realtime() {
        rt.join_ephemeral_room(&st.engine, tid, &room)
            .await
            .map_err(internal_err)?;
        if let Some(cursor) = body.cursor.as_ref().and_then(sanitize_live_doc_cursor) {
            let payload = format!(
                "::cursor::{}",
                serde_json::to_string(&cursor).unwrap_or_else(|_| "{}".into())
            );
            rt.send_ephemeral_message(&st.engine, tid, &room, &payload)
                .await
                .map_err(internal_err)?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn api_leave_live_doc_presence(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Query(q): Query<PathQuery>,
) -> Result<StatusCode, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let SpaceId::Team(tid) = space else {
        return Ok(StatusCode::NO_CONTENT);
    };
    if q.path.is_empty() || q.path.len() > 1024 {
        return Err((StatusCode::BAD_REQUEST, "invalid live doc path".into()));
    }
    if let Some(rt) = st.get_realtime() {
        let _ = rt
            .leave_ephemeral_room(&st.engine, tid, &live_doc_presence_room(&q.path))
            .await;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn api_download_file(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Query(q): Query<PathQuery>,
) -> Result<Response, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let (mime, size, chunks) = st
        .engine
        .download_stream(space, &q.path)
        .await
        .map_err(internal_err)?;
    let filename = q.path.rsplit('/').next().unwrap_or("download");
    let disp = format!("attachment; filename=\"{}\"", filename.replace('"', "_"));
    Ok((
        StatusCode::OK,
        [
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (
                header::CONTENT_TYPE,
                HeaderValue::from_str(&mime)
                    .unwrap_or(HeaderValue::from_static("application/octet-stream")),
            ),
            (
                header::CONTENT_DISPOSITION,
                HeaderValue::from_str(&disp).unwrap_or(HeaderValue::from_static("attachment")),
            ),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
            (
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static("sandbox; default-src 'none'"),
            ),
        ],
        [(header::CONTENT_LENGTH, size.to_string())],
        Body::from_stream(chunks),
    )
        .into_response())
}

fn inline_preview_mime<'a>(mime: &'a str, path: &str) -> &'a str {
    match mime {
        "image/png" | "image/jpeg" | "image/webp" | "image/gif" | "application/pdf"
        | "video/mp4" | "video/webm" | "video/ogg" | "video/quicktime" => mime,
        "application/octet-stream" | "" => {
            let lower = path.to_ascii_lowercase();
            if lower.ends_with(".png") {
                "image/png"
            } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
                "image/jpeg"
            } else if lower.ends_with(".webp") {
                "image/webp"
            } else if lower.ends_with(".gif") {
                "image/gif"
            } else if lower.ends_with(".pdf") {
                "application/pdf"
            } else if lower.ends_with(".mp4") || lower.ends_with(".m4v") {
                "video/mp4"
            } else if lower.ends_with(".webm") {
                "video/webm"
            } else if lower.ends_with(".ogv") {
                "video/ogg"
            } else if lower.ends_with(".mov") {
                "video/quicktime"
            } else {
                "application/octet-stream"
            }
        }
        _ => "application/octet-stream",
    }
}

fn is_safe_inline_preview(mime: &str) -> bool {
    matches!(
        mime,
        "image/png"
            | "image/jpeg"
            | "image/webp"
            | "image/gif"
            | "application/pdf"
            | "video/mp4"
            | "video/webm"
            | "video/ogg"
            | "video/quicktime"
    )
}

enum PreviewByteRange {
    Full,
    Slice { start: u64, end: u64 },
    Unsatisfiable,
}

fn parse_preview_byte_range(header: &str, size: u64) -> PreviewByteRange {
    let Some(spec) = header.trim().strip_prefix("bytes=") else {
        return PreviewByteRange::Full;
    };
    if spec.contains(',') {
        return PreviewByteRange::Full;
    }
    let Some((start_s, end_s)) = spec.split_once('-') else {
        return PreviewByteRange::Full;
    };
    if size == 0 {
        return PreviewByteRange::Unsatisfiable;
    }
    if start_s.is_empty() {
        let Ok(suffix) = end_s.parse::<u64>() else {
            return PreviewByteRange::Full;
        };
        if suffix == 0 {
            return PreviewByteRange::Unsatisfiable;
        }
        let start = size.saturating_sub(suffix);
        return PreviewByteRange::Slice {
            start,
            end: size - 1,
        };
    }
    let Ok(start) = start_s.parse::<u64>() else {
        return PreviewByteRange::Full;
    };
    let end = if end_s.is_empty() {
        size - 1
    } else {
        match end_s.parse::<u64>() {
            Ok(v) => v,
            Err(_) => return PreviewByteRange::Full,
        }
    };
    if start >= size || start > end {
        return PreviewByteRange::Unsatisfiable;
    }
    PreviewByteRange::Slice {
        start,
        end: end.min(size - 1),
    }
}

fn slice_download_stream(
    chunks: impl futures_util::Stream<Item = anyhow::Result<bytes::Bytes>> + Send + 'static,
    start: u64,
    end_inclusive: u64,
) -> impl futures_util::Stream<Item = anyhow::Result<bytes::Bytes>> + Send + 'static {
    let mut pos = 0u64;
    let end_exclusive = end_inclusive.saturating_add(1);
    chunks.filter_map(move |item| {
        futures_util::future::ready(match item {
            Err(err) => Some(Err(err)),
            Ok(chunk) => {
                let chunk_start = pos;
                let chunk_len = chunk.len() as u64;
                pos = pos.saturating_add(chunk_len);
                let chunk_end = chunk_start.saturating_add(chunk_len);
                if chunk.is_empty() || chunk_end <= start || chunk_start >= end_exclusive {
                    None
                } else {
                    let from = start.saturating_sub(chunk_start) as usize;
                    let to = (end_exclusive.min(chunk_end) - chunk_start) as usize;
                    Some(Ok(chunk.slice(from..to)))
                }
            }
        })
    })
}

fn preview_headers(
    mime: &str,
    disp: &str,
    csp: &'static str,
    content_length: u64,
    content_range: Option<String>,
) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(mime).unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(disp).unwrap_or(HeaderValue::from_static("attachment")),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(csp),
    );
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&content_length.to_string())
            .unwrap_or(HeaderValue::from_static("0")),
    );
    if let Some(range) = content_range {
        if let Ok(value) = HeaderValue::from_str(&range) {
            headers.insert(header::CONTENT_RANGE, value);
        }
    }
    headers
}

async fn api_preview_image(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Query(q): Query<PathQuery>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let (mime, size, chunks) = st
        .engine
        .download_stream(space, &q.path)
        .await
        .map_err(internal_err)?;
    let effective_mime = inline_preview_mime(&mime, &q.path);
    let safe_inline = is_safe_inline_preview(effective_mime);
    let disp = if safe_inline { "inline" } else { "attachment" };
    let csp = if effective_mime == "application/pdf" {
        "frame-ancestors 'self'"
    } else {
        "sandbox; default-src 'none'"
    };
    let range = header_str(&headers, header::RANGE.as_str())
        .map(|value| parse_preview_byte_range(value, size))
        .unwrap_or(PreviewByteRange::Full);
    match range {
        PreviewByteRange::Unsatisfiable => Ok((
            StatusCode::RANGE_NOT_SATISFIABLE,
            preview_headers(
                effective_mime,
                disp,
                csp,
                0,
                Some(format!("bytes */{size}")),
            ),
        )
            .into_response()),
        PreviewByteRange::Slice { start, end } => Ok((
            StatusCode::PARTIAL_CONTENT,
            preview_headers(
                effective_mime,
                disp,
                csp,
                end - start + 1,
                Some(format!("bytes {start}-{end}/{size}")),
            ),
            Body::from_stream(slice_download_stream(chunks, start, end)),
        )
            .into_response()),
        PreviewByteRange::Full => Ok((
            StatusCode::OK,
            preview_headers(effective_mime, disp, csp, size, None),
            Body::from_stream(chunks),
        )
            .into_response()),
    }
}

async fn api_git_pre_commit_hook() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/x-shellscript"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"pre-commit\"",
            ),
        ],
        PRE_COMMIT_HOOK,
    )
}

async fn api_list_git_repos(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
) -> Result<Json<Vec<crate::local_db::GitRepoView>>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    let repos = st.engine.db.list_git_repos(&space).map_err(internal_err)?;
    st.engine.spawn_sync_notify(space);
    Ok(Json(repos))
}

#[derive(Deserialize)]
struct CreateRepoBody {
    repo_name: String,
    description: String,
}

async fn api_create_git_repo(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Json(body): Json<CreateRepoBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let id = st
        .engine
        .create_git_repo(tid, &body.repo_name, &body.description)
        .await
        .map_err(internal_err)?;
    Ok(Json(serde_json::json!({ "repo_id": id })))
}

#[derive(Deserialize)]
struct CommitsQuery {
    r#ref: Option<String>,
    offset: Option<usize>,
    limit: Option<usize>,
}

async fn api_git_commits(
    State(st): State<WebUiState>,
    Path((space_str, repo)): Path<(String, String)>,
    Query(q): Query<CommitsQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let paged = q.offset.is_some() || q.limit.is_some();
    let page = browse_commits_paged(
        &st.engine,
        tid,
        &repo,
        q.r#ref.as_deref(),
        q.offset.unwrap_or(0),
        q.limit.unwrap_or(20),
    )
    .await
    .map_err(internal_err)?;
    if paged {
        Ok(Json(serde_json::to_value(page).map_err(internal_err)?))
    } else {
        Ok(Json(
            serde_json::to_value(page.commits).map_err(internal_err)?,
        ))
    }
}

async fn api_git_branches(
    State(st): State<WebUiState>,
    Path((space_str, repo)): Path<(String, String)>,
) -> Result<Json<Vec<crate::git_http::GitBranchInfo>>, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(
        browse_branches(&st.engine, tid, &repo)
            .await
            .map_err(internal_err)?,
    ))
}

#[derive(Deserialize)]
struct OidQuery {
    oid: String,
}

async fn api_git_commit_prs(
    State(st): State<WebUiState>,
    Path((space_str, repo)): Path<(String, String)>,
    Query(q): Query<OidQuery>,
) -> Result<Json<Vec<crate::local_db::PullRequestView>>, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(
        find_prs_for_commit(&st.engine, tid, &repo, &q.oid)
            .await
            .map_err(internal_err)?,
    ))
}

#[derive(Deserialize)]
struct CreateBranchBody {
    name: String,
    from_ref: String,
}

async fn api_git_create_branch(
    State(st): State<WebUiState>,
    Path((space_str, repo)): Path<(String, String)>,
    Json(body): Json<CreateBranchBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let oid = create_git_branch(&st.engine, tid, &repo, &body.name, &body.from_ref)
        .await
        .map_err(internal_err)?;
    Ok(Json(serde_json::json!({ "oid": oid })))
}

#[derive(Deserialize)]
struct CompareQuery {
    base: String,
    head: String,
}

async fn api_git_compare(
    State(st): State<WebUiState>,
    Path((space_str, repo)): Path<(String, String)>,
    Query(q): Query<CompareQuery>,
) -> Result<Json<crate::git_http::GitCompareSummary>, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(
        compare_git_branches(&st.engine, tid, &repo, &q.base, &q.head)
            .await
            .map_err(internal_err)?,
    ))
}

#[derive(Deserialize)]
struct PrListQuery {
    repo: Option<String>,
}

async fn api_list_prs(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Query(q): Query<PrListQuery>,
) -> Result<Json<Vec<crate::local_db::PullRequestView>>, (StatusCode, String)> {
    let space = parse_space(&space_str)?;
    Ok(Json(
        st.engine
            .db
            .list_pull_requests(&space, q.repo.as_deref())
            .map_err(internal_err)?,
    ))
}

#[derive(Deserialize)]
struct CreatePrBody {
    repo_name: String,
    title: String,
    description_md: String,
    source_branch: String,
    target_branch: String,
}

async fn api_create_pr(
    State(st): State<WebUiState>,
    Path(space_str): Path<String>,
    Json(body): Json<CreatePrBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let (pr_id, pr_key) = st
        .engine
        .create_pull_request(
            tid,
            &body.repo_name,
            &body.title,
            &body.description_md,
            &body.source_branch,
            &body.target_branch,
        )
        .await
        .map_err(internal_err)?;
    Ok(Json(
        serde_json::json!({ "pr_id": pr_id, "pr_key": pr_key }),
    ))
}

#[derive(Serialize)]
struct PrDetailResp {
    pr: crate::local_db::PullRequestView,
    reviews: Vec<crate::local_db::PrReviewView>,
    compare: Option<crate::git_http::GitCompareSummary>,
}

async fn api_get_pr_detail(
    State(st): State<WebUiState>,
    Path((space_str, pr_id)): Path<(String, String)>,
) -> Result<Json<PrDetailResp>, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let space = SpaceId::Team(tid);
    let pr = st
        .engine
        .db
        .get_pull_request(&space, &pr_id)
        .map_err(internal_err)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, "pull request not found".into()))?;
    let reviews = st
        .engine
        .db
        .list_pr_reviews(&space, &pr.pr_id)
        .map_err(internal_err)?;
    let compare = compare_git_branches(
        &st.engine,
        tid,
        &pr.repo_name,
        &pr.target_branch,
        &pr.source_branch,
    )
    .await
    .ok();
    Ok(Json(PrDetailResp {
        pr,
        reviews,
        compare,
    }))
}

#[derive(Deserialize)]
struct ReviewPrBody {
    verdict: PrReviewVerdict,
    body_md: String,
}

async fn api_review_pr(
    State(st): State<WebUiState>,
    Path((space_str, pr_id)): Path<(String, String)>,
    Json(body): Json<ReviewPrBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let pr = st
        .engine
        .db
        .get_pull_request(&SpaceId::Team(tid), &pr_id)
        .map_err(internal_err)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, "pull request not found".into()))?;
    let rid = st
        .engine
        .review_pull_request(tid, &pr.pr_id, body.verdict, &body.body_md)
        .await
        .map_err(internal_err)?;
    Ok(Json(serde_json::json!({ "review_id": rid })))
}

async fn api_merge_pr(
    State(st): State<WebUiState>,
    Path((space_str, pr_id)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let space = SpaceId::Team(tid);
    let pr = st
        .engine
        .db
        .get_pull_request(&space, &pr_id)
        .map_err(internal_err)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, "pull request not found".into()))?;
    if pr.state != PrState::Open {
        return Err((StatusCode::BAD_REQUEST, "pull request is not open".into()));
    }
    let merge_oid = merge_git_branches(
        &st.engine,
        tid,
        &pr.repo_name,
        &pr.source_branch,
        &pr.target_branch,
        &pr.pr_key,
        &pr.title,
    )
    .await
    .map_err(internal_err)?;
    st.engine
        .set_pull_request_state(tid, &pr.pr_id, PrState::Merged, Some(merge_oid.clone()))
        .await
        .map_err(internal_err)?;
    Ok(Json(serde_json::json!({ "merged_commit_oid": merge_oid })))
}

async fn api_close_pr(
    State(st): State<WebUiState>,
    Path((space_str, pr_id)): Path<(String, String)>,
) -> Result<StatusCode, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let pr = st
        .engine
        .db
        .get_pull_request(&SpaceId::Team(tid), &pr_id)
        .map_err(internal_err)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, "pull request not found".into()))?;
    st.engine
        .set_pull_request_state(tid, &pr.pr_id, PrState::Closed, None)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
struct RefItem {
    kind: String, // "issue" | "pr"
    space_id: String,
    key: String,
    title: String,
    status: String,
    repo_name: Option<String>,
}

async fn api_refs_all(
    State(st): State<WebUiState>,
) -> Result<Json<Vec<RefItem>>, (StatusCode, String)> {
    let mut spaces = vec![SpaceId::Personal(st.engine.user_id())];
    if let Ok(teams) = st.engine.cached_my_teams() {
        for t in teams {
            spaces.push(SpaceId::Team(t.team_id));
        }
    }
    if !st.engine.is_live(SpaceId::Personal(st.engine.user_id())) {
        spawn_teams_refresh(st.clone());
    }
    let mut out = Vec::new();
    for sp in spaces {
        let sp_str = sp.as_str_id();
        for (key, title, status, repo_name) in st.engine.db.reference_summaries(&sp).map_err(internal_err)? {
            out.push(RefItem {
                kind: if repo_name.is_some() { "pr" } else { "issue" }.to_string(),
                space_id: sp_str.clone(), key, title, status, repo_name,
            });
        }
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
struct BrowseQuery {
    branch: Option<String>,
    folder: Option<String>,
    blob: Option<String>,
}

async fn api_git_browse(
    State(st): State<WebUiState>,
    Path((space_str, repo)): Path<(String, String)>,
    Query(q): Query<BrowseQuery>,
) -> Result<Json<crate::git_http::GitBrowsePage>, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    crate::git_http::browse_page(&st.engine, tid, &repo, q.branch.as_deref(),
        q.folder.as_deref(), q.blob.as_deref()).await.map(Json).map_err(internal_err)
}

#[derive(Deserialize)]
struct TreeQuery {
    r#ref: Option<String>,
    path: Option<String>,
}

async fn api_git_tree(
    State(st): State<WebUiState>,
    Path((space_str, repo)): Path<(String, String)>,
    Query(q): Query<TreeQuery>,
) -> Result<Json<Vec<crate::git_http::GitTreeEntry>>, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let r = q.r#ref.unwrap_or_else(|| "HEAD".into());
    Ok(Json(
        browse_tree(&st.engine, tid, &repo, &r, q.path.as_deref())
            .await
            .map_err(internal_err)?,
    ))
}

#[derive(Deserialize)]
struct BlobQuery {
    r#ref: Option<String>,
    path: String,
}

async fn api_git_blob(
    State(st): State<WebUiState>,
    Path((space_str, repo)): Path<(String, String)>,
    Query(q): Query<BlobQuery>,
) -> Result<String, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let r = q.r#ref.unwrap_or_else(|| "HEAD".into());
    browse_blob(&st.engine, tid, &repo, &r, &q.path)
        .await
        .map_err(internal_err)
}

#[derive(Deserialize)]
struct DiffQuery {
    oid: String,
}

async fn api_git_diff(
    State(st): State<WebUiState>,
    Path((space_str, repo)): Path<(String, String)>,
    Query(q): Query<DiffQuery>,
) -> Result<String, (StatusCode, String)> {
    let tid = TeamId::decode(&space_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    browse_diff(&st.engine, tid, &repo, &q.oid)
        .await
        .map_err(internal_err)
}

async fn api_admin_users(
    State(st): State<WebUiState>,
) -> Result<Json<Vec<encollab_proto::AdminUserSummary>>, (StatusCode, String)> {
    Ok(Json(
        st.engine.admin_list_users().await.map_err(internal_err)?,
    ))
}

async fn api_admin_teams(
    State(st): State<WebUiState>,
) -> Result<Json<Vec<encollab_proto::AdminTeamSummary>>, (StatusCode, String)> {
    Ok(Json(
        st.engine.admin_list_teams().await.map_err(internal_err)?,
    ))
}

#[derive(Deserialize)]
struct SetRoleBody {
    target_user_id: String,
    new_role: ServerRole,
}

async fn api_admin_set_role(
    State(st): State<WebUiState>,
    Json(body): Json<SetRoleBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let uid = UserId::decode(&body.target_user_id)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    st.engine
        .admin_set_user_role(uid, body.new_role)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn api_admin_delete_user(
    State(st): State<WebUiState>,
    Path(uid_str): Path<String>,
) -> Result<StatusCode, (StatusCode, String)> {
    let uid = UserId::decode(&uid_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    st.engine
        .admin_delete_user(uid)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn api_admin_delete_team(
    State(st): State<WebUiState>,
    Path(tid_str): Path<String>,
) -> Result<StatusCode, (StatusCode, String)> {
    let tid = TeamId::decode(&tid_str).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    st.engine
        .admin_delete_team(tid)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn api_admin_invites(
    State(st): State<WebUiState>,
) -> Result<Json<Vec<encollab_proto::AdminInviteSummary>>, (StatusCode, String)> {
    Ok(Json(
        st.engine.admin_list_invites().await.map_err(internal_err)?,
    ))
}

#[derive(Deserialize)]
struct CreateInviteBody {
    target_role: ServerRole,
    #[serde(default = "default_invite_uses")]
    uses: u32,
    expires_hours: Option<u64>,
}

fn default_invite_uses() -> u32 {
    1
}

async fn api_admin_create_invite(
    State(st): State<WebUiState>,
    Json(body): Json<CreateInviteBody>,
) -> Result<Json<encollab_proto::CreateInviteResponse>, (StatusCode, String)> {
    if body.target_role == ServerRole::Owner {
        return Err((
            StatusCode::FORBIDDEN,
            "cannot create owner invites via the UI; use the server CLI".into(),
        ));
    }
    Ok(Json(
        st.engine
            .admin_create_invite(body.target_role, body.uses.max(1), body.expires_hours)
            .await
            .map_err(internal_err)?,
    ))
}

async fn api_admin_delete_invite(
    State(st): State<WebUiState>,
    Path(invite_id): Path<String>,
) -> Result<StatusCode, (StatusCode, String)> {
    st.engine.admin_delete_invite(&invite_id).await.map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn api_admin_delete_expired_invites(
    State(st): State<WebUiState>,
) -> Result<StatusCode, (StatusCode, String)> {
    st.engine.admin_delete_expired_invites().await.map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn api_admin_disable_invite(
    State(st): State<WebUiState>,
    Path(invite_id): Path<String>,
) -> Result<StatusCode, (StatusCode, String)> {
    st.engine
        .admin_disable_invite(&invite_id)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::cached_team_members_changed;
    use encollab_crypto::{TeamRole, UserId};
    use std::collections::BTreeMap;

    fn uid(label: &[u8]) -> UserId {
        UserId::derive_from_bytes(label)
    }

    fn members(pairs: &[(UserId, TeamRole)]) -> BTreeMap<UserId, TeamRole> {
        pairs.iter().copied().collect()
    }

    #[test]
    fn cached_team_members_unchanged_when_epoch_and_roles_match() {
        let alice = uid(b"alice");
        let bob = uid(b"bob");
        let cached = vec![(alice, TeamRole::Admin), (bob, TeamRole::Write)];
        let refreshed = members(&cached);
        assert!(!cached_team_members_changed(3, &cached, 3, &refreshed));
        // Cache order from SQLite is by encoded user id; comparison must ignore order.
        let reversed = vec![(bob, TeamRole::Write), (alice, TeamRole::Admin)];
        assert!(!cached_team_members_changed(3, &reversed, 3, &refreshed));
    }

    #[test]
    fn cached_team_members_changed_when_epoch_advances() {
        let alice = uid(b"alice");
        let cached = vec![(alice, TeamRole::Admin)];
        let refreshed = members(&cached);
        assert!(cached_team_members_changed(1, &cached, 2, &refreshed));
    }

    #[test]
    fn cached_team_members_changed_when_membership_or_role_changes() {
        let alice = uid(b"alice");
        let bob = uid(b"bob");
        let carol = uid(b"carol");
        let cached = vec![(alice, TeamRole::Admin), (bob, TeamRole::Write)];

        let added = members(&[
            (alice, TeamRole::Admin),
            (bob, TeamRole::Write),
            (carol, TeamRole::ViewOnly),
        ]);
        assert!(cached_team_members_changed(1, &cached, 1, &added));

        let removed = members(&[(alice, TeamRole::Admin)]);
        assert!(cached_team_members_changed(1, &cached, 1, &removed));

        let role_changed = members(&[(alice, TeamRole::Admin), (bob, TeamRole::ViewOnly)]);
        assert!(cached_team_members_changed(1, &cached, 1, &role_changed));
    }
}

async fn api_git_download(
    State(st): State<WebUiState>, Path((space, repo)): Path<(String, String)>, Query(q): Query<BlobQuery>,
) -> Result<Response, (StatusCode, String)> {
    let team = TeamId::decode(&space).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let bytes = download_blob(&st.engine, team, &repo, q.r#ref.unwrap_or_default(), &q.path).await.map_err(internal_err)?;
    let name = urlencoding::encode(q.path.rsplit('/').next().unwrap_or("file"));
    Ok(([
        (header::CONTENT_TYPE, "application/octet-stream"),
        (header::CONTENT_DISPOSITION, &format!("attachment; filename*=UTF-8''{name}")),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CACHE_CONTROL, "no-store"),
    ], bytes).into_response())
}

#[derive(Deserialize)]
struct DirectParams {
    #[serde(default)]
    local: bool,
    #[serde(default)]
    remote: bool,
    peer: String,
    #[serde(default)]
    profile: bool,
    #[serde(default)]
    after: u64,
    attachment: Option<u64>,
}

async fn direct_peers(State(st): State<WebUiState>)
    -> Result<Json<Vec<(String,u64,u64)>>, (StatusCode,String)> {
    match st.engine.transport.get_cbor("/v1/direct/peers").await.map_err(anyhow::Error::from) {
        Ok(rows) => Ok(Json(rows)),
        Err(e) if crate::engine::outbox::unavailable(&e) => {
            // Discover cached conversations without claiming complete cursors.
            let db = st.engine.db.conn.lock().unwrap();
            let mut stmt = db.prepare("SELECT DISTINCT peer FROM dm_local").map_err(internal_err)?;
            let rows = stmt.query_map([],|r|Ok((r.get(0)?,0,0))).map_err(internal_err)?;
            Ok(Json(rows.collect::<Result<Vec<_>,_>>().map_err(internal_err)?))
        }
        Err(e) => Err(internal_err(e)),
    }
}

async fn direct_profiles(State(st): State<WebUiState>, Json(ids): Json<Vec<String>>)
    -> Result<Json<Vec<serde_json::Value>>, (StatusCode,String)> {
    let peers = ids.iter().map(|s| UserId::decode(s)).collect::<Result<Vec<_>,_>>().map_err(internal_err)?;
    Ok(Json(st.engine.read_profiles(peers).await.map_err(internal_err)?))
}

async fn direct_history(State(st): State<WebUiState>, Query(q): Query<DirectParams>)
    -> Result<Response, (StatusCode, String)> {
    let peer = UserId::decode(&q.peer).map_err(internal_err)?;
    let query = encollab_proto::DirectQuery {
        peer, profile: q.profile, after: q.after, attachment: q.attachment,
    };
    let rows = if q.local && !q.profile && q.attachment.is_none() {
        st.engine.local_direct(peer)
    } else if q.remote {
        st.engine.read_direct_online(&query).await
    } else {
        st.engine.read_direct(query).await
    }.map_err(internal_err)?;
    let mut messages = Vec::new();
    for (id, sender, body, file) in rows {
        if let Some(bytes) = file {
            return Ok(([(header::CONTENT_TYPE, "application/octet-stream"), (header::CACHE_CONTROL, "no-store"),
                (header::CONTENT_DISPOSITION, "attachment"), (header::X_CONTENT_TYPE_OPTIONS, "nosniff")], bytes).into_response());
        }
        messages.push(body.ui_row(id, sender));
    }
    if q.attachment.is_some() { return Err((StatusCode::NOT_FOUND, "file unavailable".into())); }
    Ok(Json(messages).into_response())
}

#[derive(Deserialize)]
struct DirectPost {
    #[serde(default)]
    receipt: bool,
    peer: String,
    profile: bool,
    text: String,
    name: String,
    file: Option<String>,
    action: Option<crate::engine::DirectAction>,
}

async fn send_direct(State(st): State<WebUiState>, headers: HeaderMap, body: bytes::Bytes)
    -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    // File requests have a big-endian metadata length, JSON metadata, then raw bytes.
    let (p, data): (DirectPost, Option<bytes::Bytes>) = if header_str(&headers, "content-type") == Some("application/octet-stream") {
        let bad = || (StatusCode::BAD_REQUEST, "invalid direct attachment".to_string());
        let n = u32::from_be_bytes(body.get(..4).ok_or_else(bad)?.try_into().unwrap()) as usize;
        if n > 128*1024 || body.len() < 4+n || body.len()-4-n > 8*1024*1024 { return Err(bad()); }
        (serde_json::from_slice(&body[4..4+n]).map_err(|_| bad())?, Some(body.slice(4+n..)))
    } else {
        use base64::Engine as _;
        if !header_str(&headers,"content-type").is_some_and(|v| v.split(';').next()==Some("application/json")) {
            return Err((StatusCode::UNSUPPORTED_MEDIA_TYPE,"expected JSON".into()));
        }
        let mut p: DirectPost = serde_json::from_slice(&body).map_err(|e| (StatusCode::BAD_REQUEST,e.to_string()))?;
        let data = p.file.take().map(|s| base64::engine::general_purpose::STANDARD.decode(s)).transpose().map_err(internal_err)?;
        (p,data.map(bytes::Bytes::from))
    };
    let peer = UserId::decode(&p.peer).map_err(internal_err)?;
    if peer != st.engine.user_id() && !st.engine.db.list_contacts().map_err(internal_err)?.iter()
        .any(|c| c.accepted && c.user_id == p.peer) {
        return Err((StatusCode::FORBIDDEN, "accept contact first".into()));
    }
    if (p.profile && (p.text.chars().count()>120 || p.name.len()>32768 || data.is_some())) ||
        (!p.profile && (p.text.len()>16000 || p.name.len()>512 || data.as_ref().is_some_and(|b| b.len()>8*1024*1024))) {
        return Err((StatusCode::BAD_REQUEST, "message or file too large".into()));
    }
    let (receipt, body) = st.engine.send_direct_receipt(peer, p.profile, p.text, p.name, data, p.action)
        .await.map_err(internal_err)?;
    if !p.receipt { return Ok(Json(serde_json::json!(receipt.id))); }
    Ok(Json(serde_json::json!({"previous":receipt.previous, "row":body.ui_row(receipt.id, st.engine.user_id())})))
}

#[derive(Deserialize)]
struct QrAction {
    op: String,
    #[serde(default)]
    token: String,
    #[serde(default)]
    request: String,
}

async fn pair_qr(State(st): State<WebUiState>, Json(q): Json<QrAction>)
    -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    use base64::Engine as _;
    use rand_core::{OsRng, RngCore};
    let transport = &st.engine.transport;
    let route = "/v1/auth/qr";
    if q.op == "create" {
        let mut random = [0;32];
        OsRng.fill_bytes(&mut random);
        let token = hex::encode(random);
        let pem: String = transport.post_cbor(route, &("create",&token,"")).await.map_err(internal_err)?;
        let data = serde_json::json!({
            "version":"encollab-1","token":token,"user_id":st.engine.user_id().encode(),
            "server_url":st.engine.ks.read().unwrap().server_url.clone(),
            "pin":blake3::hash(pem.as_bytes()).to_hex().to_string(),
            "expires":chrono::Utc::now().timestamp()+180,
        });
        let code = qrcode::QrCode::new(data.to_string().as_bytes()).map_err(internal_err)?;
        let cells: Vec<bool> = code.to_colors().iter().map(|c| *c == qrcode::Color::Dark).collect();
        return Ok(Json(serde_json::json!({"token":token,"size":code.width(),"cells":cells})));
    }
    let request: String = transport.post_cbor(route, &("peek",&q.token,"")).await.map_err(internal_err)?;
    if q.op == "approve" {
        if request.is_empty() || request != q.request {
            return Err((StatusCode::BAD_REQUEST, "pairing request changed".into()));
        }
        let (_, bundle) = st.engine.approve_pairing_request(&request).await.map_err(internal_err)?;
        let result: Result<String,_> = transport.post_cbor(route, &("approve",&q.token,&bundle)).await;
        if result.is_err() {
            return Ok(Json(serde_json::json!({"manual":bundle})));
        }
        return Ok(Json(serde_json::json!({"approved":true})));
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(&request).map_err(internal_err)?;
    let sas = encollab_crypto::Hash32::hash_domain("encollab-v1-pair-sas", &bytes).to_hex()[..8].to_uppercase();
    Ok(Json(serde_json::json!({"request":request,"sas":sas})))
}

async fn api_storage(
    State(st): State<WebUiState>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let engine = st.engine.clone();
    Ok(Json(
        tokio::task::spawn_blocking(move || engine.storage_report())
            .await
            .map_err(internal_err)?
            .map_err(internal_err)?,
    ))
}
async fn api_storage_change(
    State(st): State<WebUiState>,
    Json(action): Json<crate::engine::storage::StorageAction>,
) -> Result<StatusCode, (StatusCode, String)> {
    st.engine
        .change_storage(action)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn api_admin_storage(
    State(st): State<WebUiState>,
    Json(action): Json<encollab_proto::StorageAdmin>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    Ok(Json(
        st.engine
            .transport
            .post_cbor("/v1/admin/storage", &action)
            .await
            .map_err(internal_err)?,
    ))
}

#[derive(serde::Deserialize)]
struct HistoryAction {
    space: String,
    days: u32,
    history: bool,
    confirmation: Option<String>,
}

async fn api_history(
    State(st): State<WebUiState>,
    Json(action): Json<HistoryAction>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let space = crate::engine::storage::space(&action.space).map_err(internal_err)?;
    Ok(Json(
        st.engine
            .clean_history(
                space,
                action.days,
                action.history,
                action.confirmation.as_deref(),
            )
            .await
            .map_err(internal_err)?,
    ))
}
