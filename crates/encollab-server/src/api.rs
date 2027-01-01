use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Extension, Router};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;

use encollab_crypto::{from_cbor, to_cbor, DeviceId, Hash32, ServerRole, TeamId, UserId};
use encollab_proto::{
    AdminInviteSummary, AllocateIssueSeqRequest, AllocateIssueSeqResponse, AppendEventsRequest,
    AppendEventsResponse, CommitTeamLinkRequest, CommitTeamLinkResponse, CommitUserLinkRequest,
    CommitUserLinkResponse, CreateInviteRequest, CreateInviteResponse, CreateTeamRequest,
    CreateTeamResponse, FetchEventsRequest, FetchEventsResponse, GitCasRefRequest,
    InboxSendRequest, MerkleProofResponse, OprfEvalRequest, OprfEvalResponse, RealtimeClientFrame,
    RealtimeServerFrame, RegisterRequest, RegisterResponse, SetUserRoleRequest, SnapshotRecord,
    SpaceId, TeamSigChainResponse, UploadSnapshotRequest, UserSigChainResponse,
};

use crate::realtime::RealtimeHub;
use crate::store::{ServerStore, StoreError};

/// Verified mTLS identity attached to each HTTP request by the PQ-hybrid TLS acceptor.
#[derive(Clone, Debug, Default)]
pub struct PeerCertIdentity(pub Option<(UserId, DeviceId)>);

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<ServerStore>,
    pub hub: Arc<RealtimeHub>,
}

pub struct ApiError(pub StoreError);

impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> Self {
        Self(e)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match &self.0 {
            StoreError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            StoreError::Forbidden(_) => StatusCode::FORBIDDEN,
            StoreError::NotFound(_) => StatusCode::NOT_FOUND,
            StoreError::BadRequest(_) | StoreError::Crypto(_) => StatusCode::BAD_REQUEST,
            StoreError::Conflict(_) => StatusCode::CONFLICT,
            StoreError::Db(_) | StoreError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (status, self.0.to_string()).into_response()
    }
}

fn cbor_resp<T: serde::Serialize>(val: &T) -> Result<Response, ApiError> {
    let bytes = to_cbor(val).map_err(StoreError::Crypto)?;
    Ok((
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/cbor")],
        bytes,
    )
        .into_response())
}

fn decode_cbor<T: for<'de> serde::Deserialize<'de>>(body: &Bytes) -> Result<T, ApiError> {
    from_cbor(body).map_err(|e| ApiError(StoreError::BadRequest(e.to_string())))
}

fn require_auth(
    state: &AppState,
    peer: &PeerCertIdentity,
) -> Result<(UserId, DeviceId, ServerRole), ApiError> {
    let (uid, did) = peer.0.ok_or_else(|| {
        ApiError(StoreError::Unauthorized(
            "mTLS client certificate required".into(),
        ))
    })?;
    let role = state.store.verify_active_device(&uid, &did)?;
    Ok((uid, did, role))
}

fn parse_space_id(s: &str) -> Result<SpaceId, ApiError> {
    if s.starts_with("t1") {
        Ok(SpaceId::Team(
            TeamId::decode(s).map_err(StoreError::Crypto)?,
        ))
    } else if s.starts_with("u1") {
        Ok(SpaceId::Personal(
            UserId::decode(s).map_err(StoreError::Crypto)?,
        ))
    } else {
        Err(ApiError(StoreError::BadRequest(format!(
            "invalid space_id: {s}"
        ))))
    }
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/v1/health", get(|| async { "ok" }))
        .route("/v1/version", get(server_version))
        .route("/v1/ca.pem", get(get_ca_pem))
        // Unauthenticated PQ-hybrid TLS invite registration & paper-key recovery
        .route("/v1/auth/oprf_eval", post(auth_oprf_eval))
        .route("/v1/auth/qr", post(pairing_relay))
        .route("/v1/auth/register", post(auth_register))
        .route("/v1/auth/sigchain/{user_id}", get(auth_sigchain_get))
        .route("/v1/auth/recover", post(auth_recover))
        // User SigChain & memberships
        .route("/v1/user/sigchain/commit", post(user_sigchain_commit))
        .route("/v1/user/{user_id}/sigchain", get(user_sigchain_get))
        .route("/v1/user/me/teams", get(user_my_teams))
        // Owner-only zero-knowledge administration
        .route("/v1/admin/users", get(admin_list_users))
        .route("/v1/admin/teams", get(admin_list_teams))
        .route("/v1/admin/storage", post(admin_storage))
        .route("/v1/admin/role", post(admin_set_role))
        .route("/v1/admin/user/{user_id}", delete(admin_delete_user))
        .route("/v1/admin/team/{team_id}", delete(admin_delete_team))
        .route(
            "/v1/admin/invites",
            get(admin_list_invites).post(admin_create_invite),
        )
        .route(
            "/v1/admin/invites/{invite_id}",
            delete(admin_disable_invite),
        )
        .route(
            "/v1/admin/invites/by-id/{invite_id}",
            delete(admin_delete_invite),
        )
        .route(
            "/v1/admin/invites/bulk/expired",
            delete(admin_delete_expired_invites),
        )
        // Teams
        .route("/v1/team/create", post(team_create))
        .route("/v1/team/sigchain/commit", post(team_sigchain_commit))
        .route("/v1/team/{team_id}/sigchain", get(team_sigchain_get))
        // Encrypted event log, issue sequence, snapshots
        .route("/v1/sync/append", post(sync_append))
        .route("/v1/sync/history", post(sync_history))
        .route("/v1/sync/fetch", post(sync_fetch))
        .route("/v1/sync/issue_seq", post(sync_issue_seq))
        .route("/v1/sync/pr_seq", post(sync_pr_seq))
        .route("/v1/sync/snapshot", post(sync_upload_snapshot))
        .route("/v1/sync/snapshot/{space_id}", get(sync_get_snapshot))
        // Content-addressed encrypted blobs
        .route("/v1/blob/{space_id}/{hash}", put(blob_put).get(blob_get))
        // Encrypted Git CAS refs
        .route("/v1/git/cas_ref", post(git_cas_ref))
        .route("/v1/git/{team_id}/refs", get(git_list_refs))
        // Sealed Inbox (Contact Requests / Direct Calendar Invites)
        .route("/v1/direct/send", post(direct_send).layer(axum::extract::DefaultBodyLimit::max(12*1024*1024)))
        .route("/v1/direct/peers", get(direct_peers))
        .route("/v1/direct/profiles", post(direct_profiles))
        .route("/v1/direct/read", post(direct_read))
        .route("/v1/inbox/send", post(inbox_send))
        .route("/v1/inbox/pull", get(inbox_pull))
        .route("/v1/inbox/ack/{msg_id}", post(inbox_ack))
        // Merkle transparency proofs
        .route("/v1/merkle/root", get(merkle_root))
        .route("/v1/merkle/proof", get(merkle_proof))
        // Realtime push + RAM-only ephemeral chat WebSocket over mTLS
        .route("/v1/ws", get(ws_handler))
        .with_state(state)
}

async fn server_version(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
) -> Result<&'static str, ApiError> {
    require_auth(&state, &peer)?;
    Ok(env!("CARGO_PKG_VERSION"))
}

async fn get_ca_pem(State(state): State<AppState>) -> impl IntoResponse {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/x-pem-file")],
        state.store.ca_cert_pem().to_string(),
    )
}

async fn auth_oprf_eval(State(state): State<AppState>, body: Bytes) -> Result<Response, ApiError> {
    let req: OprfEvalRequest = decode_cbor(&body)?;
    let (eval, nonce) = state.store.oprf_blind_eval(&req.blinded_element)?;
    cbor_resp(&OprfEvalResponse {
        evaluation_element: eval,
        challenge_nonce: nonce,
    })
}

async fn auth_register(State(state): State<AppState>, body: Bytes) -> Result<Response, ApiError> {
    let req: RegisterRequest = decode_cbor(&body)?;
    let (user_id, device_id, server_role, cert_pem, key_pem, merkle_root, leaf_idx) =
        state.store.register_user_with_binding(
            &req.challenge_nonce,
            &req.invite_proof_tag,
            req.link1,
            req.tls_cert_bound,
            &req.client_csr_pem,
        )?;
    cbor_resp(&RegisterResponse {
        user_id,
        device_id,
        server_role,
        client_cert_pem: cert_pem,
        client_key_pem: key_pem,
        merkle_root,
        merkle_leaf_index: leaf_idx,
        server_cert_pem: Some(state.store.server_cert_pem().to_string()),
        server_ca_pem: Some(state.store.ca_cert_pem().to_string()),
    })
}

async fn auth_sigchain_get(
    State(state): State<AppState>,
    Path(user_id_str): Path<String>,
) -> Result<Response, ApiError> {
    let target = UserId::decode(&user_id_str).map_err(StoreError::Crypto)?;
    let (server_role, links, merkle_root, leaf_indices, inclusion_proofs) =
        state.store.get_user_sigchain(&target)?;
    cbor_resp(&UserSigChainResponse {
        user_id: target,
        server_role,
        links,
        merkle_root,
        leaf_indices,
        inclusion_proofs,
    })
}

async fn auth_recover(State(state): State<AppState>, body: Bytes) -> Result<Response, ApiError> {
    let req: CommitUserLinkRequest = decode_cbor(&body)?;
    let device_id = req
        .issue_cert_for_device
        .ok_or_else(|| ApiError(StoreError::BadRequest("missing device_id".into())))?;
    let csr = req.client_csr_pem.clone().unwrap_or_default();
    let (server_role, merkle_root, merkle_leaf_index, cert_pem, key_pem) = state
        .store
        .recover_user_with_paper_key(&req.user_id, req.link, device_id, &csr, req.tls_leaf_hash)?;
    cbor_resp(&RegisterResponse {
        user_id: req.user_id,
        device_id,
        server_role,
        client_cert_pem: cert_pem,
        client_key_pem: key_pem,
        merkle_root,
        merkle_leaf_index,
        server_cert_pem: Some(state.store.server_cert_pem().to_string()),
        server_ca_pem: Some(state.store.ca_cert_pem().to_string()),
    })
}

async fn user_sigchain_commit(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let (uid, _did, _role) = require_auth(&state, &peer)?;
    let req: CommitUserLinkRequest = decode_cbor(&body)?;
    let (merkle_root, leaf_idx, issued) = state.store.commit_user_link(
        &uid,
        &req.user_id,
        req.link,
        req.issue_cert_for_device,
        req.client_csr_pem.as_deref(),
    )?;
    let (issued_cert_pem, issued_key_pem) = match issued {
        Some((c, k)) => (Some(c), Some(k)),
        None => (None, None),
    };
    cbor_resp(&CommitUserLinkResponse {
        merkle_root,
        merkle_leaf_index: leaf_idx,
        issued_cert_pem,
        issued_key_pem,
    })
}

async fn user_sigchain_get(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    Path(user_id_str): Path<String>,
) -> Result<Response, ApiError> {
    let _ = require_auth(&state, &peer)?;
    let target = UserId::decode(&user_id_str).map_err(StoreError::Crypto)?;
    let (server_role, links, merkle_root, leaf_indices, inclusion_proofs) =
        state.store.get_user_sigchain(&target)?;
    cbor_resp(&UserSigChainResponse {
        user_id: target,
        server_role,
        links,
        merkle_root,
        leaf_indices,
        inclusion_proofs,
    })
}

async fn user_my_teams(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
) -> Result<Response, ApiError> {
    let (uid, _, _) = require_auth(&state, &peer)?;
    let teams = state.store.list_user_teams(&uid)?;
    cbor_resp(&teams)
}

async fn admin_list_users(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
) -> Result<Response, ApiError> {
    let (_, _, role) = require_auth(&state, &peer)?;
    if role != ServerRole::Owner {
        return Err(ApiError(StoreError::Forbidden(
            "owner role required".into(),
        )));
    }
    let users = state.store.admin_list_users()?;
    cbor_resp(&users)
}

async fn admin_list_teams(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
) -> Result<Response, ApiError> {
    let (_, _, role) = require_auth(&state, &peer)?;
    if role != ServerRole::Owner {
        return Err(ApiError(StoreError::Forbidden(
            "owner role required".into(),
        )));
    }
    let teams = state.store.admin_list_teams()?;
    cbor_resp(&teams)
}

async fn admin_set_role(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let (_, _, role) = require_auth(&state, &peer)?;
    if role != ServerRole::Owner {
        return Err(ApiError(StoreError::Forbidden(
            "owner role required".into(),
        )));
    }
    let req: SetUserRoleRequest = decode_cbor(&body)?;
    state
        .store
        .admin_set_user_role(&req.target_user_id, req.new_role)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn admin_delete_user(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    Path(uid_str): Path<String>,
) -> Result<Response, ApiError> {
    let (_, _, role) = require_auth(&state, &peer)?;
    if role != ServerRole::Owner {
        return Err(ApiError(StoreError::Forbidden(
            "owner role required".into(),
        )));
    }
    let target = UserId::decode(&uid_str).map_err(StoreError::Crypto)?;
    state.store.admin_delete_user(&target)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn admin_delete_team(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    Path(tid_str): Path<String>,
) -> Result<Response, ApiError> {
    let (_, _, role) = require_auth(&state, &peer)?;
    if role != ServerRole::Owner {
        return Err(ApiError(StoreError::Forbidden(
            "owner role required".into(),
        )));
    }
    let target = TeamId::decode(&tid_str).map_err(StoreError::Crypto)?;
    state.store.admin_delete_team(&target)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

fn require_owner(state: &AppState, peer: &PeerCertIdentity) -> Result<(), ApiError> {
    let (_, _, role) = require_auth(state, peer)?;
    if role != ServerRole::Owner {
        return Err(ApiError(StoreError::Forbidden("owner role required".into())));
    }
    Ok(())
}

async fn admin_list_invites(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
) -> Result<Response, ApiError> {
    require_owner(&state, &peer)?;
    let invites: Vec<AdminInviteSummary> = state
        .store
        .admin_list_invites()?
        .into_iter()
        .map(|i| AdminInviteSummary {
            invite_id: i.invite_id,
            target_role: i.target_role,
            remaining_uses: i.remaining_uses,
            expires_at_ms: i.expires_at_ms,
            disabled: i.disabled,
            created_at_ms: i.created_at_ms,
        })
        .collect();
    cbor_resp(&invites)
}

async fn admin_create_invite(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    body: Bytes,
) -> Result<Response, ApiError> {
    require_owner(&state, &peer)?;
    let req: CreateInviteRequest = decode_cbor(&body)?;
    if req.target_role == ServerRole::Owner {
        return Err(ApiError(StoreError::Forbidden(
            "cannot create owner invites via the UI/API; use the server CLI".into(),
        )));
    }
    if req.uses == 0 {
        return Err(ApiError(StoreError::BadRequest(
            "uses must be at least 1".into(),
        )));
    }
    let (invite_id, invite_code) =
        state
            .store
            .admin_create_invite(req.target_role, req.uses, req.expires_hours)?;
    let expires_at_ms = req
        .expires_hours
        .map(|h| chrono::Utc::now().timestamp_millis() + (h as i64) * 3_600_000);
    cbor_resp(&CreateInviteResponse {
        invite_id,
        invite_code,
        target_role: req.target_role,
        remaining_uses: req.uses,
        expires_at_ms,
    })
}

async fn admin_disable_invite(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    Path(invite_id): Path<String>,
) -> Result<Response, ApiError> {
    require_owner(&state, &peer)?;
    state.store.admin_disable_invites(Some(&invite_id))?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn admin_delete_invite(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    Path(invite_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    require_owner(&state, &peer)?;
    state.store.admin_delete_invite(&invite_id)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn admin_delete_expired_invites(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
) -> Result<StatusCode, ApiError> {
    require_owner(&state, &peer)?;
    state.store.admin_delete_expired_invites()?;
    Ok(StatusCode::NO_CONTENT)
}

async fn team_create(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let (uid, _, role) = require_auth(&state, &peer)?;
    let req: CreateTeamRequest = decode_cbor(&body)?;
    let (team_id, merkle_root, leaf_idx) = state.store.create_team(&uid, role, req.link1)?;
    cbor_resp(&CreateTeamResponse {
        team_id,
        merkle_root,
        merkle_leaf_index: leaf_idx,
    })
}

async fn team_sigchain_commit(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let (uid, _, _) = require_auth(&state, &peer)?;
    let req: CommitTeamLinkRequest = decode_cbor(&body)?;
    let mut added_users = Vec::new();
    if let Ok(link_body) = req.link.decode_body() {
        if let encollab_crypto::TeamLinkPayload::AddMember { target_user_id, .. } =
            link_body.payload
        {
            added_users.push(target_user_id);
        }
    }
    let _ordered = state.hub.order_space(SpaceId::Team(req.team_id)).await;
    let (merkle_root, leaf_idx, new_seq, removed_users) =
        state.store.commit_team_link(&uid, &req.team_id, req.link)?;
    // Immediately notify existing members, newly added members, and evict removed members
    state.hub.notify_team_sigchain_update_with_added(
        req.team_id,
        new_seq,
        &removed_users,
        &added_users,
    );
    cbor_resp(&CommitTeamLinkResponse {
        merkle_root,
        merkle_leaf_index: leaf_idx,
    })
}

async fn team_sigchain_get(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    Path(tid_str): Path<String>,
) -> Result<Response, ApiError> {
    let (uid, _, role) = require_auth(&state, &peer)?;
    let team_id = TeamId::decode(&tid_str).map_err(StoreError::Crypto)?;
    let (links, merkle_root, leaf_indices, inclusion_proofs) =
        state.store.get_team_sigchain(&uid, role, &team_id)?;
    cbor_resp(&TeamSigChainResponse {
        team_id,
        links,
        merkle_root,
        leaf_indices,
        inclusion_proofs,
    })
}

async fn sync_append(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let (uid, did, _) = require_auth(&state, &peer)?;
    let req: AppendEventsRequest = decode_cbor(&body)?;
    let _ordered = state.hub.order_space(req.space_id).await;
    let (committed, head_seq, mut previous_hash, team_hash) = state
        .store
        .append_for_delivery(&uid, &did, &req.space_id, req.events)?;
    let assigned_seqs: Vec<u64> = committed.iter().map(|e| e.seq).collect();
    let predecessor = previous_hash.clone();
    for ev in committed {
        let next = ev.event_hash.to_hex();
        state.hub.broadcast_space(req.space_id, RealtimeServerFrame::NewEvent {
            event: ev, previous_hash, team_hash: team_hash.clone(),
        });
        previous_hash = next;
    }
    cbor_resp(&AppendEventsResponse {
        predecessor,
        assigned_seqs,
        head_seq,
    })
}

async fn sync_fetch(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let (uid, _, _) = require_auth(&state, &peer)?;
    let req: FetchEventsRequest = decode_cbor(&body)?;
    let (events, head_seq, head_event_hash) =
        state
            .store
            .fetch_events(&uid, &req.space_id, req.after_seq, req.limit)?;
    let erasures = state.store.erasure_proofs(&req, &events)?;
    cbor_resp(&FetchEventsResponse {
        erasures,
        events,
        head_seq,
        head_event_hash,
    })
}

async fn sync_issue_seq(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let (uid, _, _) = require_auth(&state, &peer)?;
    let req: AllocateIssueSeqRequest = decode_cbor(&body)?;
    let issue_number = state.store.allocate_issue_seq(&uid, &req.team_id)?;
    cbor_resp(&AllocateIssueSeqResponse { issue_number })
}

async fn sync_pr_seq(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let (uid, _, _) = require_auth(&state, &peer)?;
    let req: AllocateIssueSeqRequest = decode_cbor(&body)?;
    let issue_number = state.store.allocate_pr_seq(&uid, &req.team_id)?;
    cbor_resp(&AllocateIssueSeqResponse { issue_number })
}

async fn sync_upload_snapshot(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let (uid, did, _) = require_auth(&state, &peer)?;
    let req: UploadSnapshotRequest = decode_cbor(&body)?;
    if req.author_user_id != uid || req.author_device_id != did {
        return Err(ApiError(StoreError::Forbidden(
            "snapshot author mismatch".into(),
        )));
    }
    state.store.save_snapshot(
        &uid,
        SnapshotRecord {
            space_id: req.space_id,
            up_to_seq: req.up_to_seq,
            epoch: req.epoch,
            author_user_id: req.author_user_id,
            author_device_id: req.author_device_id,
            blob_hash: req.blob_hash,
            signature: req.signature,
            team_link_seq: req.team_link_seq,
        },
    )?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn sync_get_snapshot(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    Path(space_str): Path<String>,
) -> Result<Response, ApiError> {
    let (uid, _, _) = require_auth(&state, &peer)?;
    let space_id = parse_space_id(&space_str)?;
    let snap = state.store.get_latest_snapshot(&uid, &space_id)?;
    cbor_resp(&snap)
}

#[derive(Default, Deserialize)]
struct BlobUpload {
    #[serde(default)]
    git: bool,
    #[serde(default)]
    file: bool,
    #[serde(default)]
    snapshot: bool,
}

async fn blob_put(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    Path((space_str, hash_hex)): Path<(String, String)>,
    Query(upload): Query<BlobUpload>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let (uid, _, _) = require_auth(&state, &peer)?;
    let space_id = parse_space_id(&space_str)?;
    let hash = Hash32::from_hex(&hash_hex).map_err(StoreError::Crypto)?;
    tokio::task::spawn_blocking(move || {
        state.store.put_typed_blob(
            &uid,
            &space_id,
            &hash,
            &body,
            upload.git,
            upload.file && !upload.git,
            upload.snapshot && !upload.git,
        )
    })
    .await
    .map_err(|err| StoreError::Io(std::io::Error::other(err)))??;
    Ok(StatusCode::CREATED.into_response())
}

async fn blob_get(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    Path((space_str, hash_hex)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let (uid, _, _) = require_auth(&state, &peer)?;
    let space_id = parse_space_id(&space_str)?;
    let hash = Hash32::from_hex(&hash_hex).map_err(StoreError::Crypto)?;
    let data = tokio::task::spawn_blocking(move || state.store.get_blob(&uid, &space_id, &hash))
        .await
        .map_err(|err| StoreError::Io(std::io::Error::other(err)))??;
    Ok((
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/octet-stream")],
        data,
    )
        .into_response())
}

async fn git_cas_ref(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let (uid, did, _) = require_auth(&state, &peer)?;
    let req: GitCasRefRequest = decode_cbor(&body)?;
    let _ordered = state.hub.order_space(SpaceId::Team(req.new_head.team_id)).await;
    let head = Box::new(req.new_head.clone());
    let (resp, team_hash) = state.store.git_cas_update_ref(&uid, &did, req)?;
    if resp.accepted {
        state.hub.broadcast_space(SpaceId::Team(head.team_id),
            RealtimeServerFrame::GitRefChanged { head, team_hash });
    }
    cbor_resp(&resp)
}

async fn git_list_refs(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    Path(tid_str): Path<String>,
) -> Result<Response, ApiError> {
    let (uid, _, _) = require_auth(&state, &peer)?;
    let team_id = TeamId::decode(&tid_str).map_err(StoreError::Crypto)?;
    let refs = state.store.git_list_refs(&uid, &team_id)?;
    cbor_resp(&refs)
}

async fn inbox_send(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let _ = require_auth(&state, &peer)?;
    let req: InboxSendRequest = decode_cbor(&body)?;
    let msg_id = state
        .store
        .inbox_send(&req.recipient_user_id, &req.sealed)?;
    state.hub.notify_inbox(&req.recipient_user_id, msg_id);
    cbor_resp(&msg_id)
}

async fn inbox_pull(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
) -> Result<Response, ApiError> {
    let (uid, _, _) = require_auth(&state, &peer)?;
    let msgs = state.store.inbox_pull(&uid)?;
    cbor_resp(&msgs)
}

async fn inbox_ack(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    Path(msg_id): Path<u64>,
) -> Result<Response, ApiError> {
    let (uid, _, _) = require_auth(&state, &peer)?;
    state.store.inbox_ack_delete(&uid, msg_id)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn merkle_root(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
) -> Result<Response, ApiError> {
    let _ = require_auth(&state, &peer)?;
    let root = state.store.merkle_root();
    cbor_resp(&root)
}

#[derive(Deserialize)]
struct MerkleProofQuery {
    leaf_index: Option<u64>,
    from_size: Option<u64>,
}

async fn merkle_proof(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    Query(q): Query<MerkleProofQuery>,
) -> Result<Response, ApiError> {
    let _ = require_auth(&state, &peer)?;
    let (root, inclusion, consistency) = state.store.merkle_proofs(q.leaf_index, q.from_size)?;
    cbor_resp(&MerkleProofResponse {
        root,
        inclusion,
        consistency,
    })
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
) -> Result<Response, ApiError> {
    let (uid, did, _) = require_auth(&state, &peer)?;
    Ok(ws.on_upgrade(move |socket| handle_ws(socket, state, uid, did)))
}

async fn handle_ws(socket: WebSocket, state: AppState, user_id: UserId, device_id: DeviceId) {
    let (conn_id, mut rx, overflow) = state.hub.register(user_id, device_id);
    let (mut ws_tx, mut ws_rx) = socket.split();

    let store = state.store.clone();
    let mut send_task = tokio::spawn(async move {
        while let Some((bytes, _budget)) = rx.recv().await {
            // Long-lived sockets may outlast device authorization.
            if store.verify_active_device(&user_id, &device_id).is_err() {
                break;
            }
            if ws_tx.send(Message::Binary(bytes.into())).await.is_err() { break; }
        }
    });

    loop {
        let msg = tokio::select! {
            biased;
            _ = overflow.notified() => break,
            _ = &mut send_task => break,
            next = ws_rx.next() => match next { Some(Ok(msg)) => msg, _ => break },
        };
        if let Message::Binary(data) = msg {
            if let Ok(frame) = from_cbor::<RealtimeClientFrame>(&data) {
                match frame {
                    RealtimeClientFrame::SubscribeSpace { space_id } => {
                        let _ordered = state.hub.order_space(space_id).await;
                        if state
                            .store
                            .check_space_access(&user_id, &space_id, false)
                            .is_ok()
                        {
                            state.hub.subscribe_space(conn_id, space_id);
                            if let Ok(frame) = state.store.space_checkpoint(&user_id, space_id) {
                                state.hub.send_checkpoint(conn_id, frame);
                            } else {
                                state.hub.unsubscribe_space(conn_id, space_id);
                            }
                        }
                    }
                    RealtimeClientFrame::UnsubscribeSpace { space_id } => {
                        state.hub.unsubscribe_space(conn_id, space_id);
                    }
                    RealtimeClientFrame::JoinEphemeralRoom { team_id, room_hash } => {
                        if state
                            .store
                            .check_space_access(&user_id, &SpaceId::Team(team_id), false)
                            .is_ok()
                        {
                            state.hub.join_ephemeral(conn_id, team_id, room_hash);
                        }
                    }
                    RealtimeClientFrame::LeaveEphemeralRoom { team_id, room_hash } => {
                        state.hub.leave_ephemeral(conn_id, team_id, room_hash);
                    }
                    RealtimeClientFrame::EphemeralMessage {
                        team_id,
                        room_hash,
                        epoch,
                        sender_user_id,
                        sender_device_id,
                        envelope,
                        signature,
                    } => {
                        if sender_user_id != user_id || sender_device_id != device_id { continue; }
                        let _ordered = state.hub.order_space(SpaceId::Team(team_id)).await;
                        if let Ok((team_head, sender_hash)) =
                            state.store.ephemeral_checkpoint(&user_id, &device_id, team_id)
                        {
                            // NEVER stored on disk — pure RAM relay!
                            state.hub.broadcast_ephemeral(
                                team_id,
                                room_hash,
                                RealtimeServerFrame::EphemeralBroadcast {
                                    team_head, sender_hash,
                                    team_id,
                                    room_hash,
                                    epoch,
                                    sender_user_id,
                                    sender_device_id,
                                    envelope,
                                    signature,
                                },
                            );
                        }
                    }
                    RealtimeClientFrame::Ping => {}
                }
            }
        }
    }

    state.hub.unregister(conn_id);
    send_task.abort();
}

async fn direct_send(State(state): State<AppState>, Extension(peer): Extension<PeerCertIdentity>, body: Bytes)
    -> Result<Response, ApiError> {
    let (uid, did, _) = require_auth(&state, &peer)?;
    let req: encollab_proto::DirectSend = decode_cbor(&body)?;
    let (receipt, inserted) = state.store.direct_send(uid, did, &req)?;
    if inserted {
        state.hub.notify_direct(&req.record, req.sender_head, receipt);
    }
    cbor_resp(&receipt)
}

async fn direct_peers(State(state): State<AppState>, Extension(peer): Extension<PeerCertIdentity>)
    -> Result<Response, ApiError> {
    let (uid, _, _) = require_auth(&state, &peer)?;
    cbor_resp(&state.store.direct_peers(uid)?)
}

async fn direct_profiles(State(state): State<AppState>, Extension(peer): Extension<PeerCertIdentity>, body: Bytes)
    -> Result<Response, ApiError> {
    let (uid, _, _) = require_auth(&state, &peer)?;
    let peers: Vec<UserId> = decode_cbor(&body)?;
    if peers.len()>64 { return Err(ApiError(StoreError::BadRequest("too many profiles".into()))); }
    cbor_resp(&state.store.direct_profiles(uid, &peers)?)
}

async fn direct_read(State(state): State<AppState>, Extension(peer): Extension<PeerCertIdentity>, body: Bytes)
    -> Result<Response, ApiError> {
    let (uid, _, _) = require_auth(&state, &peer)?;
    let rows = state.store.direct_read(uid, decode_cbor(&body)?)?;
    let page: Vec<_> = rows.into_iter().map(|(id,m,file,sender_head)| {
        let sealed = if m.recipient == uid { m.incoming } else { m.outgoing };
        (id, encollab_proto::DirectHistoryRecord {
            sender:m.sender, recipient:m.recipient, device:m.device, profile:m.profile, sealed, sender_head,
        }, file)
    }).collect();
    cbor_resp(&page)
}

async fn pairing_relay(State(state): State<AppState>, Extension(peer): Extension<PeerCertIdentity>, body: Bytes)
    -> Result<Response, ApiError> {
    let (op, token, value): (String,String,String) = decode_cbor(&body)?;
    let owner = if matches!(op.as_str(), "create" | "peek" | "approve") {
        let (uid,did,_) = require_auth(&state,&peer)?;
        Some((uid,did))
    } else { None };
    cbor_resp(&state.store.pairing_relay(owner,&op,token,value)?)
}

async fn admin_storage(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    body: Bytes,
) -> Result<Response, ApiError> {
    use encollab_proto::StorageAdmin;
    let (_, _, role) = require_auth(&state, &peer)?;
    if role != ServerRole::Owner {
        return Err(ApiError(StoreError::Forbidden(
            "owner role required".into(),
        )));
    }
    let action: StorageAdmin = decode_cbor(&body)?;
    let result = tokio::task::spawn_blocking(move || {
        let store = state.store;
        match action {
            StorageAdmin::Report => store.storage_report(),
            StorageAdmin::Preview => store.cleanup_packs(false),
            StorageAdmin::Collect => store.cleanup_packs(true),
            StorageAdmin::Quota { space, bytes } => {
                store.set_storage_quota(&space, bytes)?;
                Ok(serde_json::json!({"saved":true}))
            }
            StorageAdmin::Policy {
                grace_days,
                warn_bytes,
            } => {
                store.storage_policy(Some(grace_days), Some(warn_bytes))?;
                Ok(serde_json::json!({"saved":true}))
            }
        }
    })
    .await
    .map_err(|e| StoreError::Io(std::io::Error::other(e)))??;
    cbor_resp(&result)
}

async fn sync_history(
    State(state): State<AppState>,
    Extension(peer): Extension<PeerCertIdentity>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let (uid, did, _) = require_auth(&state, &peer)?;
    let req = decode_cbor(&body)?;
    let report = tokio::task::spawn_blocking(move || state.store.history(uid, did, req))
        .await
        .map_err(|e| StoreError::Io(std::io::Error::other(e)))??;
    cbor_resp(&report)
}
