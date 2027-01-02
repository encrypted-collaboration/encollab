use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use chrono::Utc;
use rand_core::{OsRng, RngCore};
use yrs::updates::decoder::Decode;
use yrs::{Doc, GetString, ReadTxn, StateVector, Text, Transact, Update};

mod projection;
mod history;
mod direct;
pub(crate) mod outbox;
pub(crate) mod storage;
use outbox::unavailable;

// Scoped to one local HTTP write. Never included in the signed event or replay.
tokio::task_local! {
    pub(crate) static EDITOR_SAVE: (String, Option<String>);
}
use crate::managed_ui::open_browser;
use encollab_crypto::{
    aead_decrypt, aead_encrypt, client_blind_invite, from_cbor, open_box, seal_box, to_cbor,
    unwrap_prev_puk, verify_consistency, verify_inclusion, wrap_prev_ptk, wrap_prev_puk,
    wrap_ptk_for_member, wrap_puk_for_device, DeviceId, DeviceKeypair, DevicePublicBundle,
    DeviceSecretBytes, EncryptedEnvelope, Hash32, HybridSignature, InclusionProof, MerkleRoot,
    PaperKey, PukSecretPayload, SealedBox, ServerRole, SignedTeamLink, SignedUserLink, SymKey,
    TeamId, TeamLinkPayload, TeamRole, TeamSigChainBody, UserId, UserLinkPayload, UserLinkSigner,
    UserSigChainBody, VerifiedTeamState, VerifiedUserState, DEVICE_PROVISION_COUNTERSIG_DOMAIN,
};
use encollab_proto::{
    extract_closing_issue_keys, extract_issue_keys, git_ref_sig_input, hlc_too_far_ahead,
    snapshot_sig_input, AdminInviteSummary, AdminTeamSummary, AdminUserSummary,
    AllocateIssueSeqRequest, AllocateIssueSeqResponse, AppendEventsRequest, AppendEventsResponse,
    CalendarInviteDetails, CommitTeamLinkRequest, CommitTeamLinkResponse, CommitUserLinkRequest,
    CommitUserLinkResponse, CreateInviteRequest, CreateInviteResponse, CreateTeamRequest,
    CreateTeamResponse, EncryptedPackRef, EventPayload, FetchEventsRequest, FetchEventsResponse,
    FileChunkRef, GitCasRefRequest, GitCasRefResponse, GitRefPlaintextState, HlcTimestamp,
    InboxMessage, InboxSendRequest, IssueLinkRelation, IssueLinkTarget, IssueScalarField,
    MerkleProofResponse, OprfEvalRequest, OprfEvalResponse, PrReviewVerdict, PrState,
    RegisterRequest, RegisterResponse, RsvpStatus, SealedContactRequestBody, SetUserRoleRequest,
    SignedEncryptedEvent, SignedGitRefHead, SnapshotRecord, SpaceId, TeamSigChainResponse,
    UploadSnapshotRequest, UserSigChainResponse, UserTeamMembership, GIT_REF_DOMAIN,
    SNAPSHOT_DOMAIN,
};

use crate::file_cache::{ChunkKey, FileChunkCache};
use crate::keystore::KeystorePlaintext;
use crate::local_db::{decode_chunks_json, LocalDb};
use crate::transport::MtlsClient;
use futures_util::{stream, StreamExt, TryStreamExt};

const FILE_CHUNK_SIZE: usize = 1024 * 1024; // 1 MiB chunks
const FILE_CHUNKS_IN_FLIGHT: usize = 16;
const FILE_CHUNK_TAG_SIZE: usize = 16; // XChaCha20-Poly1305 authentication tag
const CONTACT_SIG_DOMAIN: &str = "encollab-v1-contact-request";
const EPHEMERAL_SIG_DOMAIN: &str = "encollab-v1-ephemeral-msg";

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct EphemeralMessageView {
    pub team_id: String,
    pub room_name: String,
    pub sender_user_id: String,
    pub body: String,
    pub timestamp_ms: i64,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct UiPushEvent {
    pub kind: String,
    pub space_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payload: Option<String>,
}

impl UiPushEvent {
    pub(crate) fn native_route(&self) -> Option<String> {
        match self.kind.as_str() {
            "chat_message" => {
                let mut route = self.chat_route()?;
                let payload: serde_json::Value = serde_json::from_str(self.payload.as_deref()?).ok()?;
                if let Some(parent) = payload["parent_message_id"].as_str().filter(|s| !s.is_empty()) {
                    route.push_str("/thread/");
                    route.push_str(&urlencoding::encode(parent));
                }
                Some(route)
            }
            "issue_due" => {
                let data: serde_json::Value = serde_json::from_str(self.payload.as_deref()?).ok()?;
                Some(format!("/#/{}/issue/{}", urlencoding::encode(&self.space_id),
                    urlencoding::encode(data["issue_id"].as_str()?)))
            }
            "alert" | "inbox" | "calendar_reminder" | "team_revoked" => Some(String::new()),
            _ => None,
        }
    }

    fn chat_route(&self) -> Option<String> {
        if self.kind != "chat_message" || self.space_id.is_empty() {
            return None;
        }
        let data: serde_json::Value = serde_json::from_str(self.payload.as_deref()?).ok()?;
        if let Some(peer) = data["direct_peer"].as_str() {
            return Some(format!("/#/me/chat/dm-{}",urlencoding::encode(peer)));
        }
        let channel = data.get("channel_id")?.as_str()?;
        Some(format!(
            "/#/{}/chat/{}",
            urlencoding::encode(&self.space_id),
            urlencoding::encode(channel)
        ))
    }
}

type GitRows = Vec<(SignedGitRefHead, GitRefPlaintextState)>;

#[derive(Default)]
struct LiveSpace {
    // A dropped/aborted websocket task automatically expires its snapshots.
    connection: std::sync::Weak<()>,
    refs: Option<(Hash32, GitRows)>,
}

#[derive(Clone)]
pub struct ClientEngine {
    pub data_dir: PathBuf,
    keystore_path: PathBuf,
    keystore_salt: [u8; 16],
    keystore_key: Arc<SymKey>,
    pub ks: Arc<RwLock<KeystorePlaintext>>,
    pub device: Arc<DeviceKeypair>,
    pub transport: Arc<MtlsClient>,
    pub db: Arc<LocalDb>,
    hlc_last: Arc<Mutex<Option<HlcTimestamp>>>,
    /// Cached verified User SigChains
    user_cache: Arc<RwLock<HashMap<UserId, VerifiedUserState>>>,
    // Only locally verified chains are eligible for the direct fast path.
    direct_verified: Arc<Mutex<HashMap<UserId, (Hash32, Instant)>>>,
    /// Cached verified Team SigChains & recovered PTK rings
    team_cache: Arc<RwLock<HashMap<TeamId, (VerifiedTeamState, BTreeMap<u32, SymKey>)>>>,
    team_refresh: Arc<Mutex<HashMap<TeamId, Arc<tokio::sync::Mutex<()>>>>>,
    /// RAM-only ring buffer for NEVER-STORED ephemeral chat messages
    ephemeral_buf: Arc<Mutex<HashMap<(TeamId, String), VecDeque<EphemeralMessageView>>>>,
    /// Persistent content-addressed ciphertext cache shared by engine clones.
    file_chunk_cache: Arc<Mutex<FileChunkCache>>,
    /// Broadcast channel for live local Web UI updates over `/api/ws`
    ui_tx: tokio::sync::broadcast::Sender<UiPushEvent>,
    pub(crate) account_feed: Option<crate::managed_ui::AccountFeed>,
    /// Notifications waiting for a WebSocket subscriber (maximum 5).
    ui_pending: Arc<Mutex<VecDeque<UiPushEvent>>>,
    /// Browser fallback configuration for notifications.
    ui_browser: Arc<Mutex<Option<String>>>,
    /// Prevent repeated browser launches during notification bursts.
    ui_browser_last_launch: Arc<Mutex<Option<Instant>>>,
    /// Spaces currently being synced in the background.
    sync_inflight: Arc<Mutex<HashSet<String>>>,
    // All engine clones share one writer per space. The UI's sync_inflight
    // debounce alone cannot coordinate startup, realtime and local sends.
    pub(crate) outbox_attention: Arc<AtomicBool>,
    dm_writer: Arc<tokio::sync::Mutex<()>>,
    pub(crate) git_writer: Arc<tokio::sync::Mutex<()>>,
    event_writers: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    live_spaces: Arc<Mutex<HashMap<String, LiveSpace>>>,
    git_readers: Arc<Mutex<HashMap<TeamId, Arc<tokio::sync::Mutex<()>>>>>,
    /// Last completed background sync time per space, in unix ms.
    last_sync_ms: Arc<Mutex<HashMap<String, i64>>>,
    teams_refresh_inflight: Arc<AtomicBool>,
    /// Teams whose member list is currently being refreshed in the background.
    team_members_refresh_inflight: Arc<Mutex<HashSet<TeamId>>>,
}

// Doc::new() uses UTF-8 byte offsets. Keep common runs on character
// boundaries so a small edit leaves unchanged Yrs item identities intact.
fn changed_span(old: &str, new: &str) -> (usize, usize, usize) {
    let prefix: usize = old.chars().zip(new.chars()).take_while(|(a,b)| a == b)
        .map(|(c,_)| c.len_utf8()).sum();
    let suffix: usize = old[prefix..].chars().rev().zip(new[prefix..].chars().rev())
        .take_while(|(a,b)| a == b).map(|(c,_)| c.len_utf8()).sum();
    (prefix, old.len()-suffix, new.len()-suffix)
}

#[test]
fn incremental_utf8_boundaries() {
    for (old,new) in [("🌱hé!", "🌱hê!"), ("aa","aaa"), ("xy",""), ("", "Ω"), ("same","same")] {
        let (start,end,until) = changed_span(old,new);
        assert_eq!(format!("{}{}{}", &old[..start], &new[start..until], &old[end..]), new);
    }
}

fn team_role_str(role: TeamRole) -> &'static str {
    match role {
        TeamRole::ViewOnly => "view_only",
        TeamRole::Write => "write",
        TeamRole::Admin => "admin",
    }
}

fn parse_team_role(role: &str) -> TeamRole {
    match role {
        "write" => TeamRole::Write,
        "admin" => TeamRole::Admin,
        _ => TeamRole::ViewOnly,
    }
}

/// Use the caller-supplied prefix when present; otherwise take the first three
/// ASCII letters of the team name, uppercased.
pub fn default_issue_prefix(name: &str, issue_prefix: &str) -> String {
    let trimmed = issue_prefix.trim();
    if !trimmed.is_empty() {
        return trimmed.to_uppercase();
    }
    let letters: String = name
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .take(3)
        .collect::<String>()
        .to_uppercase();
    if letters.is_empty() {
        "TEAM".into()
    } else {
        letters
    }
}

fn save_keystore_with_optional_passphrase(
    data_dir: &Path,
    keystore_path: &Path,
    ks: &KeystorePlaintext,
    passphrase: &str,
) -> anyhow::Result<([u8; 16], SymKey)> {
    if passphrase.is_empty() {
        let mut salt = [0u8; 16];
        OsRng.fill_bytes(&mut salt);
        let key = SymKey::random();
        ks.save_with_derived_key(keystore_path, &salt, &key)?;
        crate::keystore::save_autounlock_key(&data_dir.join("autounlock.key"), &key)?;
        std::fs::write(data_dir.join("nopassphrase"), b"1")?;
        Ok((salt, key))
    } else {
        let saved = ks.save_encrypted(keystore_path, passphrase)?;
        let marker = data_dir.join("nopassphrase");
        if marker.exists() {
            let _ = std::fs::remove_file(marker);
        }
        Ok(saved)
    }
}

/// True when this data dir was created without a local keystore passphrase.
pub fn keystore_has_no_passphrase(data_dir: &Path) -> bool {
    data_dir.join("nopassphrase").exists()
}

impl ClientEngine {
    /// Register a brand-new user via RFC 9497 OPRF invite code over PQ-hybrid TLS 1.3
    /// using an explicit out-of-band server CA certificate.
    pub async fn register_with_invite(
        data_dir: &Path,
        server_url: &str,
        ca_cert_pem: &str,
        invite_code: &str,
        display_name: &str,
        passphrase: &str,
        url: String,
    ) -> anyhow::Result<(Self, String)> {
        Self::register_with_invite_opt_ca(
            data_dir,
            server_url,
            Some(ca_cert_pem),
            invite_code,
            display_name,
            passphrase,
            url,
        )
        .await
    }

    /// Register a brand-new user via RFC 9497 OPRF invite code over PQ-hybrid TLS 1.3.
    /// When `ca_cert_pem` is `None`, NO out-of-band server CA file is required: the client
    /// captures the server's TLS leaf certificate during `oprf_eval`, channel-binds the
    /// OPRF invite proof tag directly to the leaf certificate's BLAKE3 hash (preventing
    /// active MITM invite hijacking), and pins that exact certificate in the keystore.
    /// Passing an empty `passphrase` stores a local `0600` keyfile so the client stays unlocked.
    pub async fn register_with_invite_opt_ca(
        data_dir: &Path,
        server_url: &str,
        ca_cert_pem: Option<&str>,
        invite_code: &str,
        display_name: &str,
        passphrase: &str,
        url: String,
    ) -> anyhow::Result<(Self, String)> {
        std::fs::create_dir_all(data_dir)?;
        let (anon_client, cap_slot) = match ca_cert_pem.filter(|s| !s.trim().is_empty()) {
            Some(pem) => (MtlsClient::new(server_url, pem, None)?, None),
            None => {
                let (c, slot) = MtlsClient::new_bootstrap(server_url)?;
                (c, Some(slot))
            }
        };

        // Generate PQ-hybrid device keypair, 24-word backup paper key, and PUK_1
        let device = DeviceKeypair::generate()?;
        let paper = PaperKey::generate()?;
        let paper_phrase = paper.phrase();
        let (puk1, puk1_pub) = PukSecretPayload::generate(1)?;
        let now = Utc::now().timestamp_millis();

        let (user_id, link1) =
            SignedUserLink::create_eldest(&device, paper.sign.public.clone(), puk1_pub, now)?;

        // Step 1: OPRF blind invite code -> server never sees plaintext invite code
        let (oprf_state, blinded) = client_blind_invite(invite_code)?;
        let eval_resp: OprfEvalResponse = anon_client
            .post_cbor(
                "/v1/auth/oprf_eval",
                &OprfEvalRequest {
                    blinded_element: blinded,
                },
            )
            .await?;

        // Step 2: Unblind & bind proof tag to (challenge_nonce, link1_hash, device_id[, tls_leaf_hash])
        let (reg_client, pinned_leaf_pem, proof_tag, tls_cert_bound) = match cap_slot {
            Some(slot) => {
                let leaf_der =
                    slot.lock().unwrap().clone().ok_or_else(|| {
                        anyhow::anyhow!("failed to capture server TLS certificate")
                    })?;
                let leaf_hash = *blake3::hash(&leaf_der).as_bytes();
                let leaf_pem = encollab_crypto::tls::cert_der_to_pem(&leaf_der);
                let tag = oprf_state.finalize_proof_bound(
                    invite_code,
                    &eval_resp.evaluation_element,
                    &eval_resp.challenge_nonce,
                    link1.link_hash.as_bytes(),
                    device.device_id().as_bytes(),
                    &leaf_hash,
                )?;
                let pinned = MtlsClient::new_pinned_leaf(server_url, &leaf_pem, None)?;
                (pinned, Some(leaf_pem), tag, true)
            }
            None => {
                let tag = oprf_state.finalize_proof(
                    invite_code,
                    &eval_resp.evaluation_element,
                    &eval_resp.challenge_nonce,
                    link1.link_hash.as_bytes(),
                    device.device_id().as_bytes(),
                )?;
                (anon_client, None, tag, false)
            }
        };

        let link1_hash = link1.link_hash;
        let (client_csr_pem, client_key_pem) = encollab_crypto::tls::generate_client_mtls_csr()?;
        let reg_resp: RegisterResponse = reg_client
            .post_cbor(
                "/v1/auth/register",
                &RegisterRequest {
                    challenge_nonce: eval_resp.challenge_nonce,
                    invite_proof_tag: proof_tag.to_vec(),
                    link1,
                    tls_cert_bound,
                    client_csr_pem,
                },
            )
            .await?;

        assert_eq!(reg_resp.user_id, user_id);

        let mut puks = BTreeMap::new();
        puks.insert(1, puk1.clone());

        let mut token_bytes = [0u8; 24];
        OsRng.fill_bytes(&mut token_bytes);
        let local_api_token = hex::encode(token_bytes);

        let server_ca_pem = ca_cert_pem
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .or(reg_resp.server_ca_pem.clone())
            .unwrap_or_default();

        let ks = KeystorePlaintext {
            user_id,
            display_name: display_name.to_string(),
            server_role: reg_resp.server_role,
            server_url: server_url.to_string(),
            server_ca_pem,
            server_cert_pem: pinned_leaf_pem,
            client_cert_pem: reg_resp.client_cert_pem,
            client_key_pem,
            device_secrets: device.export_secret_bytes(),
            puks,
            pinned_merkle_root: Some(reg_resp.merkle_root),
            local_api_token,
            paper_kem_pub: Some(paper.kem.public.clone()),
        };

        let keystore_path = data_dir.join("keystore.enc");
        let (salt, ks_key) =
            save_keystore_with_optional_passphrase(data_dir, &keystore_path, &ks, passphrase)?;

        let engine = Self::from_keystore(data_dir, keystore_path, salt, ks_key, ks, url)?;
        // Record Link 2 wrapping PUK_1 to the 24-word Backup Paper Key KEM so recovery
        // restores full decryption access to all history.
        let paper_aad = format!("paper-puk:{}:1", user_id);
        let paper_sealed = seal_box(&paper.kem.public, paper_aad.as_bytes(), &to_cbor(&puk1)?)?;
        let link2 = SignedUserLink::sign_next(
            UserSigChainBody {
                seq: 2,
                prev_hash: link1_hash,
                timestamp_ms: Utc::now().timestamp_millis(),
                signer: UserLinkSigner::Device(device.device_id()),
                payload: UserLinkPayload::BackupPukForPaper {
                    puk_gen: 1,
                    sealed: paper_sealed,
                },
            },
            &device.sign,
        )?;
        let commit2: CommitUserLinkResponse = engine
            .transport
            .post_cbor(
                "/v1/user/sigchain/commit",
                &CommitUserLinkRequest {
                    user_id,
                    link: link2,
                    issue_cert_for_device: None,
                    client_csr_pem: None,
                    tls_leaf_hash: None,
                },
            )
            .await?;
        engine
            .verify_merkle_consistency(&commit2.merkle_root)
            .await?;

        // Record own contact entry so display name resolves locally
        engine
            .db
            .upsert_contact(&user_id, display_name, true, "Me")?;
        Ok((engine, paper_phrase))
    }

    pub fn open_existing(data_dir: &Path, passphrase: &str, url: String) -> anyhow::Result<Self> {
        let keystore_path = data_dir.join("keystore.enc");
        let (ks, salt, ks_key) = KeystorePlaintext::load_encrypted(&keystore_path, passphrase)?;
        Self::from_keystore(data_dir, keystore_path, salt, ks_key, ks, url)
    }

    pub fn open_autounlock(data_dir: &Path, url: String) -> anyhow::Result<Self> {
        let keystore_path = data_dir.join("keystore.enc");
        let auto_path = data_dir.join("autounlock.key");
        let ks_key = crate::keystore::load_autounlock_key(&auto_path)?;
        let (ks, salt) = KeystorePlaintext::load_with_derived_key(&keystore_path, &ks_key)?;
        Self::from_keystore(data_dir, keystore_path, salt, ks_key, ks, url)
    }

    pub fn is_autounlock_enabled(&self) -> bool {
        self.data_dir.join("autounlock.key").exists()
    }

    pub fn enable_autounlock(&self) -> anyhow::Result<()> {
        crate::keystore::save_autounlock_key(
            &self.data_dir.join("autounlock.key"),
            &self.keystore_key,
        )
    }

    pub fn disable_autounlock(&self) -> anyhow::Result<()> {
        if keystore_has_no_passphrase(&self.data_dir) {
            anyhow::bail!("this device has no passphrase, so auto-unlock must stay enabled");
        }
        let p = self.data_dir.join("autounlock.key");
        if p.exists() {
            std::fs::remove_file(p)?;
        }
        Ok(())
    }

    fn from_keystore(
        data_dir: &Path,
        keystore_path: PathBuf,
        keystore_salt: [u8; 16],
        keystore_key: SymKey,
        ks: KeystorePlaintext,
        url: String,
    ) -> anyhow::Result<Self> {
        let device = Arc::new(ks.device_keypair()?);
        let transport = Arc::new(MtlsClient::new_auto(
            &ks.server_url,
            &ks.server_ca_pem,
            ks.server_cert_pem.as_deref(),
            Some((&ks.client_cert_pem, &ks.client_key_pem)),
        )?);
        let db = Arc::new(LocalDb::open(&data_dir.join("local.sqlite"))?);
        let (limit, pins) = storage::cache_config(&db)?;
        let (ui_tx, _) = tokio::sync::broadcast::channel(256);
        Ok(Self {
            data_dir: data_dir.to_path_buf(),
            keystore_path,
            keystore_salt,
            keystore_key: Arc::new(keystore_key),
            ks: Arc::new(RwLock::new(ks)),
            device,
            transport,
            db,
            hlc_last: Arc::new(Mutex::new(None)),
            user_cache: Arc::new(RwLock::new(HashMap::new())),
            direct_verified: Arc::new(Mutex::new(HashMap::new())),
            team_refresh: Arc::new(Mutex::new(HashMap::new())),
            team_cache: Arc::new(RwLock::new(HashMap::new())),
            ephemeral_buf: Arc::new(Mutex::new(HashMap::new())),
            file_chunk_cache: Arc::new(Mutex::new(FileChunkCache::open(
                data_dir,
                FILE_CHUNK_SIZE + FILE_CHUNK_TAG_SIZE,
                limit,
                pins,
            ))),
            ui_tx,
            account_feed: None,
            ui_pending: Arc::new(Mutex::new(VecDeque::new())),
            ui_browser: Arc::new(Mutex::new(Some(url))),
            ui_browser_last_launch: Arc::new(Mutex::new(None)),
            live_spaces: Default::default(),
            git_readers: Default::default(),
            outbox_attention: Default::default(),
            dm_writer: Default::default(),
            git_writer: Default::default(),
            event_writers: Arc::new(Mutex::new(HashMap::new())),
            sync_inflight: Arc::new(Mutex::new(HashSet::new())),
            last_sync_ms: Arc::new(Mutex::new(HashMap::new())),
            teams_refresh_inflight: Arc::new(AtomicBool::new(false)),
            team_members_refresh_inflight: Arc::new(Mutex::new(HashSet::new())),
        })
    }

    pub(crate) fn close_windows(&self) {
        let _ = self.ui_tx.send(UiPushEvent {
            kind: "locked".into(), space_id: String::new(), payload: None,
        });
    }

    pub fn subscribe_ui_events(&self) -> tokio::sync::broadcast::Receiver<UiPushEvent> {
        // Serialize subscription and queue flushing with notification delivery.
        let mut pending = self.ui_pending.lock().unwrap();
        let rx = self.ui_tx.subscribe();

        // Flush queued notifications to the newly connected subscriber.
        while let Some(mut event) = pending.pop_front() {
            // The browser loads current state on connection. An old queued
            // alert must not undo edits or resurrect a deleted message.
            if event.kind == "chat_message" {
                if let Ok(mut data) = serde_json::from_str::<serde_json::Value>(
                    event.payload.as_deref().unwrap_or_default()
                ) {
                    if matches!(data["type"].as_str(), Some("message" | "ephemeral")) {
                        data["notification_only"] = serde_json::json!(true);
                        data["row"] = serde_json::Value::Null;
                        event.payload = Some(data.to_string());
                    }
                }
            }
            let _ = self.ui_tx.send(event);
        }

        rx
    }

    fn maybe_open_notification_browser(&self, event: &UiPushEvent) {
        // Do nothing if a browser WebSocket is already receiving events.
        if self.ui_tx.receiver_count() > 0 {
            return;
        }

        let config = self.ui_browser.lock().unwrap().clone();
        let Some(mut url) = config else {
            return;
        };

        let mut last = self.ui_browser_last_launch.lock().unwrap();
        if last
            .map(|t| t.elapsed() < Duration::from_secs(3))
            .unwrap_or(false)
        {
            return;
        }

        *last = Some(Instant::now());
        drop(last);

        if let Some(route) = event.chat_route() {
            url.truncate(url.trim_end_matches('/').len());
            url.push_str(&route);
        }
        open_browser(&url);
    }

    pub fn notify_ui(&self, kind: &str, space_id: &str) {
        self.notify_ui_payload(kind, space_id, None);
    }

    pub fn notify_ui_payload(&self, kind: &str, space_id: &str, payload: Option<String>) {
        let event = UiPushEvent {
            kind: kind.to_string(),
            space_id: space_id.to_string(),
            payload,
        };

        let delivered = if let Some(feed) = &self.account_feed {
            if !feed.current() { return; }
            feed.publish(&event, self.ui_tx.receiver_count() > 0)
        } else {
            false
        };

        if matches!(kind, "space_change" | "profile_changed" | "direct_changed" | "direct_sent" | "direct_resync" | "contacts_changed" | "doc_presence") {
            // Invalidation hints must never launch the browser or evict queued alerts.
            let _ = self.ui_tx.send(event);
            return;
        }

        // Other accounts' windows have their own lightweight notification feed.
        if delivered && self.ui_tx.receiver_count() == 0 { return; }
        // Serialize notification delivery with subscription and queue flushing.
        {
            let mut pending = self.ui_pending.lock().unwrap();

            if self.ui_tx.receiver_count() == 0 {
                // Keep the five most recent notifications.
                if pending.len() >= 5 {
                    pending.pop_front();
                }
                pending.push_back(event.clone());
            } else {
                let _ = self.ui_tx.send(event);
                return;
            }
        }

        // Launch the browser outside the queue lock.
        #[cfg(not(target_os = "android"))]
        self.maybe_open_notification_browser(&event);
    }

    pub fn user_id(&self) -> UserId {
        self.ks.read().unwrap().user_id
    }

    pub fn device_id(&self) -> DeviceId {
        self.device.device_id()
    }

    pub fn server_role(&self) -> ServerRole {
        self.ks.read().unwrap().server_role
    }

    pub fn display_name(&self) -> String {
        self.ks.read().unwrap().display_name.clone()
    }

    pub fn local_api_token(&self) -> String {
        self.ks.read().unwrap().local_api_token.clone()
    }

    pub fn pinned_merkle_root(&self) -> Option<MerkleRoot> {
        self.ks.read().unwrap().pinned_merkle_root.clone()
    }

    /// Derive a 32-byte SFrame media encryption key for a team's ephemeral WebRTC call room.
    pub async fn derive_sframe_room_key(
        &self,
        team_id: TeamId,
        room_name: &str,
    ) -> anyhow::Result<(u32, [u8; 32])> {
        let (epoch, ptk) = self.get_space_current_key(SpaceId::Team(team_id)).await?;
        let sframe_key =
            ptk.derive_subkey_with_salt("encollab-v1-webrtc-sframe-key", room_name.as_bytes());
        Ok((epoch, *sframe_key.as_bytes()))
    }

    fn next_hlc(&self) -> HlcTimestamp {
        let mut guard = self.hlc_last.lock().unwrap();
        let ts = HlcTimestamp::now(&self.device.device_id(), *guard);
        *guard = Some(ts);
        ts
    }

    fn persist_keystore(&self) -> anyhow::Result<()> {
        let ks = self.ks.read().unwrap().clone();
        ks.save_with_derived_key(&self.keystore_path, &self.keystore_salt, &self.keystore_key)?;
        Ok(())
    }

    // ========================================================================
    // Merkle Transparency Log Consistency Verification (Anti-Rollback)
    // ========================================================================

    pub async fn verify_merkle_consistency(
        &self,
        observed_root: &MerkleRoot,
    ) -> anyhow::Result<()> {
        let pinned = self.ks.read().unwrap().pinned_merkle_root.clone();
        if let Some(prev) = pinned {
            if observed_root.tree_size < prev.tree_size {
                let msg = format!(
                    "SERVER ROLLBACK DETECTED: merkle tree shrank from {} to {}",
                    prev.tree_size, observed_root.tree_size
                );
                let _ = self.db.record_security_alert("merkle", &msg);
                anyhow::bail!(msg);
            }
            if observed_root.tree_size == prev.tree_size
                && observed_root.root_hash != prev.root_hash
            {
                let msg = "SERVER EQUIVOCATION DETECTED: merkle root changed at same tree_size";
                let _ = self.db.record_security_alert("merkle", msg);
                anyhow::bail!(msg);
            }
            if observed_root.tree_size > prev.tree_size {
                let proof_resp: MerkleProofResponse = self
                    .transport
                    .get_cbor(&format!("/v1/merkle/proof?from_size={}", prev.tree_size))
                    .await?;
                let cproof = proof_resp
                    .consistency
                    .ok_or_else(|| anyhow::anyhow!("server omitted merkle consistency proof"))?;
                if let Err(e) = verify_consistency(&prev, &proof_resp.root, &cproof) {
                    let msg = format!("MERKLE CONSISTENCY FAILURE: {e}");
                    let _ = self.db.record_security_alert("merkle", &msg);
                    anyhow::bail!(msg);
                }
                if proof_resp.root.tree_size != observed_root.tree_size
                    || proof_resp.root.root_hash != observed_root.root_hash
                {
                    let msg =
                        "MERKLE ROOT MISMATCH: consistency proof root does not equal observed root";
                    let _ = self.db.record_security_alert("merkle", msg);
                    anyhow::bail!(msg);
                }
                self.ks.write().unwrap().pinned_merkle_root = Some(observed_root.clone());
                self.persist_keystore()?;
                return Ok(());
            }
        } else {
            self.ks.write().unwrap().pinned_merkle_root = Some(observed_root.clone());
            self.persist_keystore()?;
        }
        Ok(())
    }

    fn verify_sigchain_inclusion(
        &self,
        link_hashes: &[Hash32],
        leaf_indices: &[u64],
        proofs: &[InclusionProof],
        root: &MerkleRoot,
    ) -> anyhow::Result<()> {
        if link_hashes.len() != leaf_indices.len() || link_hashes.len() != proofs.len() {
            anyhow::bail!("sigchain response omitted Merkle inclusion proofs");
        }
        for (i, link_hash) in link_hashes.iter().enumerate() {
            if proofs[i].leaf_index != leaf_indices[i] || proofs[i].tree_size != root.tree_size {
                anyhow::bail!("inclusion proof does not match returned leaf index or tree size");
            }
            verify_inclusion(link_hash.as_bytes(), &proofs[i], &root.root_hash)?;
        }
        Ok(())
    }

    fn pin_or_check_sigchain_head(
        &self,
        entity_kind: &str,
        entity_id: &str,
        head_seq: u64,
        head_hash: &Hash32,
    ) -> anyhow::Result<()> {
        if let Some((pinned_seq, pinned_hash)) =
            self.db.get_sigchain_head(entity_kind, entity_id)?
        {
            if head_seq < pinned_seq {
                let msg = format!(
                    "SIGCHAIN ROLLBACK: {entity_kind} {entity_id} shrank from seq {pinned_seq} to {head_seq}"
                );
                let _ = self.db.record_security_alert(entity_id, &msg);
                anyhow::bail!(msg);
            }
            if head_seq == pinned_seq && head_hash.to_hex() != pinned_hash {
                let msg = format!(
                    "SIGCHAIN EQUIVOCATION: {entity_kind} {entity_id} head hash changed at seq {head_seq}"
                );
                let _ = self.db.record_security_alert(entity_id, &msg);
                anyhow::bail!(msg);
            }
        }
        self.db
            .pin_sigchain_head(entity_kind, entity_id, head_seq, &head_hash.to_hex())?;
        Ok(())
    }

    fn current_team_link_seq(&self, space_id: SpaceId) -> u64 {
        match space_id {
            SpaceId::Personal(_) => 0,
            SpaceId::Team(tid) => self
                .team_cache
                .read()
                .unwrap()
                .get(&tid)
                .map(|(st, _)| st.head_seq)
                .unwrap_or(0),
        }
    }

    fn next_author_seq(&self, space_id: SpaceId, queued: u64, legacy: bool) -> anyhow::Result<u64> {
        let last = self
            .db
            .get_author_seq(&space_id, &self.device_id().encode())?;
        // An older client may have submitted one write without recording
        // its signed bytes. Until replay resolves it, reserve that slot too.
        let step = if legacy && queued == 0 { 2 } else { 1 };
        last.max(queued).checked_add(step).ok_or_else(|| anyhow::anyhow!("author counter overflow"))
    }

    // ========================================================================
    // Multi-Device Provisioning & Device Revocation
    // ========================================================================

    /// Provision a second device onto this user's SigChain (returns the new device's ClientEngine).
    pub async fn provision_new_device(
        &self,
        new_device_dir: &Path,
        new_passphrase: &str,
        url: String,
    ) -> anyhow::Result<Self> {
        let uid = self.user_id();
        let state = self.fetch_and_verify_user(&uid).await?;
        let new_dev = DeviceKeypair::generate()?;
        let new_dev_id = new_dev.device_id();
        let next_seq = state.head_seq + 1;
        let (client_csr_pem, new_client_key_pem) =
            encollab_crypto::tls::generate_client_mtls_csr()?;

        // New device countersigns (user_id, seq, prev_hash, new_device_id)
        let mut cs_msg = Vec::new();
        cs_msg.extend_from_slice(uid.as_bytes());
        cs_msg.extend_from_slice(&next_seq.to_be_bytes());
        cs_msg.extend_from_slice(state.head_hash.as_bytes());
        cs_msg.extend_from_slice(new_dev_id.as_bytes());
        let countersig = new_dev
            .sign
            .sign(DEVICE_PROVISION_COUNTERSIG_DOMAIN, &cs_msg)?;

        let current_puk = self
            .ks
            .read()
            .unwrap()
            .current_puk()
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("missing current PUK"))?;
        let puk_box = wrap_puk_for_device(&uid, new_dev_id, &new_dev.kem.public, &current_puk)?;

        let link = SignedUserLink::sign_next(
            UserSigChainBody {
                seq: next_seq,
                prev_hash: state.head_hash,
                timestamp_ms: Utc::now().timestamp_millis(),
                signer: UserLinkSigner::Device(self.device_id()),
                payload: UserLinkPayload::ProvisionDevice {
                    new_device: new_dev.public_bundle(),
                    new_device_countersig: countersig,
                    puk_box_for_new_device: puk_box,
                },
            },
            &self.device.sign,
        )?;

        let resp: CommitUserLinkResponse = self
            .transport
            .post_cbor(
                "/v1/user/sigchain/commit",
                &CommitUserLinkRequest {
                    user_id: uid,
                    link,
                    issue_cert_for_device: Some(new_dev_id),
                    client_csr_pem: Some(client_csr_pem),
                    tls_leaf_hash: None,
                },
            )
            .await?;
        self.verify_merkle_consistency(&resp.merkle_root).await?;

        let cert_pem = resp
            .issued_cert_pem
            .ok_or_else(|| anyhow::anyhow!("server did not issue cert for provisioned device"))?;
        let key_pem = new_client_key_pem;

        let ks_old = self.ks.read().unwrap().clone();
        let mut token_bytes = [0u8; 24];
        OsRng.fill_bytes(&mut token_bytes);

        let new_ks = KeystorePlaintext {
            user_id: uid,
            display_name: ks_old.display_name,
            server_role: ks_old.server_role,
            server_url: ks_old.server_url,
            server_ca_pem: ks_old.server_ca_pem,
            server_cert_pem: ks_old.server_cert_pem,
            client_cert_pem: cert_pem,
            client_key_pem: key_pem,
            device_secrets: new_dev.export_secret_bytes(),
            puks: ks_old.puks,
            pinned_merkle_root: Some(resp.merkle_root),
            local_api_token: hex::encode(token_bytes),
            paper_kem_pub: ks_old.paper_kem_pub,
        };
        std::fs::create_dir_all(new_device_dir)?;
        let ks_path = new_device_dir.join("keystore.enc");
        let (salt, ks_key) = save_keystore_with_optional_passphrase(
            new_device_dir,
            &ks_path,
            &new_ks,
            new_passphrase,
        )?;
        let engine = Self::from_keystore(new_device_dir, ks_path, salt, ks_key, new_ks, url)?;
        engine.db.upsert_contact(&uid, &engine.display_name(), true, "Me")?;
        engine.db.restore_contacts(uid, &self.db.accepted_contacts(uid, false)?)?;
        Ok(engine)
    }

    /// Recover full account access on a brand-new device using UserID + 24-word Backup Paper Key.
    pub async fn recover_with_paper_key(
        data_dir: &Path,
        server_url: &str,
        ca_cert_pem: &str,
        user_id: UserId,
        paper_phrase: &str,
        display_name: &str,
        passphrase: &str,
        url: String,
    ) -> anyhow::Result<Self> {
        Self::recover_with_paper_key_opt_ca(
            data_dir,
            server_url,
            Some(ca_cert_pem),
            user_id,
            paper_phrase,
            display_name,
            passphrase,
            url,
        )
        .await
    }

    pub async fn recover_with_paper_key_opt_ca(
        data_dir: &Path,
        server_url: &str,
        ca_cert_pem: Option<&str>,
        user_id: UserId,
        paper_phrase: &str,
        display_name: &str,
        passphrase: &str,
        url: String,
    ) -> anyhow::Result<Self> {
        std::fs::create_dir_all(data_dir)?;
        let (anon_client, cap_slot) = match ca_cert_pem.filter(|s| !s.trim().is_empty()) {
            Some(pem) => (MtlsClient::new(server_url, pem, None)?, None),
            None => {
                let (c, slot) = MtlsClient::new_bootstrap(server_url)?;
                (c, Some(slot))
            }
        };
        let paper = PaperKey::from_phrase(paper_phrase)?;

        let sig_resp: UserSigChainResponse = anon_client
            .get_cbor(&format!("/v1/auth/sigchain/{}", user_id.encode()))
            .await?;
        let pinned_leaf_pem = match cap_slot {
            Some(slot) => {
                let leaf_der =
                    slot.lock().unwrap().clone().ok_or_else(|| {
                        anyhow::anyhow!("failed to capture server TLS certificate")
                    })?;
                Some(encollab_crypto::tls::cert_der_to_pem(&leaf_der))
            }
            None => None,
        };
        if sig_resp.links.len() != sig_resp.leaf_indices.len()
            || sig_resp.links.len() != sig_resp.inclusion_proofs.len()
        {
            anyhow::bail!("recovery sigchain omitted Merkle inclusion proofs");
        }
        for (i, link) in sig_resp.links.iter().enumerate() {
            verify_inclusion(
                link.link_hash.as_bytes(),
                &sig_resp.inclusion_proofs[i],
                &sig_resp.merkle_root.root_hash,
            )?;
        }
        let state = VerifiedUserState::verify_chain(Some(&user_id), &sig_resp.links)?;
        if state.paper_key_pub != paper.sign.public {
            anyhow::bail!("24-word Backup Paper Key does not match this UserID's SigChain");
        }

        // Unwrap PUKs backed up to the Paper Key + walk reverse chain downward
        let mut puks: BTreeMap<u32, PukSecretPayload> = BTreeMap::new();
        for (&puk_gen, boxed) in &state.paper_puk_boxes {
            let aad = format!("paper-puk:{}:{}", user_id, puk_gen);
            if let Ok(pt) = open_box(&paper.kem, aad.as_bytes(), boxed) {
                if let Ok(puk) = from_cbor::<PukSecretPayload>(&pt) {
                    puks.insert(puk_gen, puk);
                }
            }
        }
        if let Some(&max_g) = puks.keys().next_back() {
            for g in (2..=max_g).rev() {
                if !puks.contains_key(&(g - 1)) {
                    if let (Some(cur), Some(env)) = (puks.get(&g), state.wrapped_prev_puks.get(&g))
                    {
                        let prev = unwrap_prev_puk(&user_id, cur, g - 1, env)?;
                        puks.insert(g - 1, prev);
                    }
                }
            }
        }
        let current_puk = puks
            .get(&state.current_puk_gen)
            .or_else(|| puks.values().next_back())
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("no PUK backup box found for paper key"))?;

        let new_dev = DeviceKeypair::generate()?;
        let new_dev_id = new_dev.device_id();
        let next_seq = state.head_seq + 1;
        let (client_csr_pem, client_key_pem) = encollab_crypto::tls::generate_client_mtls_csr()?;
        let tls_leaf_hash = pinned_leaf_pem
            .as_deref()
            .map(encollab_crypto::tls::cert_pem_leaf_hash)
            .transpose()?
            .map(Hash32);

        let mut cs_msg = Vec::new();
        cs_msg.extend_from_slice(user_id.as_bytes());
        cs_msg.extend_from_slice(&next_seq.to_be_bytes());
        cs_msg.extend_from_slice(state.head_hash.as_bytes());
        cs_msg.extend_from_slice(new_dev_id.as_bytes());
        let countersig = new_dev
            .sign
            .sign(DEVICE_PROVISION_COUNTERSIG_DOMAIN, &cs_msg)?;
        let puk_box = wrap_puk_for_device(&user_id, new_dev_id, &new_dev.kem.public, &current_puk)?;

        let link = SignedUserLink::sign_next(
            UserSigChainBody {
                seq: next_seq,
                prev_hash: state.head_hash,
                timestamp_ms: Utc::now().timestamp_millis(),
                signer: UserLinkSigner::PaperKey,
                payload: UserLinkPayload::ProvisionDevice {
                    new_device: new_dev.public_bundle(),
                    new_device_countersig: countersig,
                    puk_box_for_new_device: puk_box,
                },
            },
            &paper.sign,
        )?;

        let reg_resp: RegisterResponse = anon_client
            .post_cbor(
                "/v1/auth/recover",
                &CommitUserLinkRequest {
                    user_id,
                    link,
                    issue_cert_for_device: Some(new_dev_id),
                    client_csr_pem: Some(client_csr_pem),
                    tls_leaf_hash,
                },
            )
            .await?;

        let mut token_bytes = [0u8; 24];
        OsRng.fill_bytes(&mut token_bytes);
        let server_ca_pem = ca_cert_pem
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .or(reg_resp.server_ca_pem.clone())
            .unwrap_or_default();
        let ks = KeystorePlaintext {
            user_id,
            display_name: display_name.to_string(),
            server_role: reg_resp.server_role,
            server_url: server_url.to_string(),
            server_ca_pem,
            server_cert_pem: pinned_leaf_pem,
            client_cert_pem: reg_resp.client_cert_pem,
            client_key_pem,
            device_secrets: new_dev.export_secret_bytes(),
            puks,
            pinned_merkle_root: Some(reg_resp.merkle_root),
            local_api_token: hex::encode(token_bytes),
            paper_kem_pub: Some(paper.kem.public),
        };

        let keystore_path = data_dir.join("keystore.enc");
        let (salt, ks_key) =
            save_keystore_with_optional_passphrase(data_dir, &keystore_path, &ks, passphrase)?;
        let engine = Self::from_keystore(data_dir, keystore_path, salt, ks_key, ks, url)?;
        engine
            .db
            .upsert_contact(&user_id, display_name, true, "Me")?;
        Ok(engine)
    }

    // --- Two-Step Interactive Device Pairing (New Device <-> Existing Device) ---

    /// Step 1 (on new/unlinked device): Generate pending DeviceKeypair, countersign, and return `(request_b64, sas_code)`.
    pub async fn create_pairing_request(
        data_dir: &Path,
        server_url: &str,
        ca_cert_pem: &str,
        user_id: UserId,
    ) -> anyhow::Result<(String, String)> {
        Self::create_pairing_request_opt_ca(data_dir, server_url, Some(ca_cert_pem), user_id).await
    }

    pub async fn create_pairing_request_opt_ca(
        data_dir: &Path,
        server_url: &str,
        ca_cert_pem: Option<&str>,
        user_id: UserId,
    ) -> anyhow::Result<(String, String)> {
        Self::pairing_request_with_pin(data_dir,server_url,ca_cert_pem,user_id,None).await
    }

    pub(crate) async fn pairing_request_with_pin(
        data_dir: &Path, server_url: &str, ca_cert_pem: Option<&str>, user_id: UserId, pin: Option<&str>,
    ) -> anyhow::Result<(String,String)> {
        use base64::Engine as _;
        std::fs::create_dir_all(data_dir)?;
        let (anon_client, cap_slot) = if let Some(pem) = pin {
            (MtlsClient::new_pinned_leaf(server_url,pem,None)?,None)
        } else { match ca_cert_pem.filter(|s| !s.trim().is_empty()) {
            Some(pem) => (MtlsClient::new(server_url, pem, None)?, None),
            None => {
                let (c, slot) = MtlsClient::new_bootstrap(server_url)?;
                (c, Some(slot))
            }
        }};
        let sig_resp: UserSigChainResponse = anon_client
            .get_cbor(&format!("/v1/auth/sigchain/{}", user_id.encode()))
            .await?;
        if sig_resp.links.len() != sig_resp.inclusion_proofs.len() {
            anyhow::bail!("pairing sigchain omitted Merkle inclusion proofs");
        }
        for (i, link) in sig_resp.links.iter().enumerate() {
            verify_inclusion(
                link.link_hash.as_bytes(),
                &sig_resp.inclusion_proofs[i],
                &sig_resp.merkle_root.root_hash,
            )?;
        }
        let pinned_leaf_pem = match cap_slot {
            Some(slot) => {
                let leaf_der =
                    slot.lock().unwrap().clone().ok_or_else(|| {
                        anyhow::anyhow!("failed to capture server TLS certificate")
                    })?;
                Some(encollab_crypto::tls::cert_der_to_pem(&leaf_der))
            }
            None => pin.map(str::to_owned),
        };
        let tls_leaf_hash = pinned_leaf_pem
            .as_deref()
            .map(encollab_crypto::tls::cert_pem_leaf_hash)
            .transpose()?
            .map(Hash32);
        let state = VerifiedUserState::verify_chain(Some(&user_id), &sig_resp.links)?;

        let new_dev = DeviceKeypair::generate()?;
        let new_dev_id = new_dev.device_id();
        let next_seq = state.head_seq + 1;
        let (client_csr_pem, client_key_pem) = encollab_crypto::tls::generate_client_mtls_csr()?;

        let mut cs_msg = Vec::new();
        cs_msg.extend_from_slice(user_id.as_bytes());
        cs_msg.extend_from_slice(&next_seq.to_be_bytes());
        cs_msg.extend_from_slice(state.head_hash.as_bytes());
        cs_msg.extend_from_slice(new_dev_id.as_bytes());
        let countersig = new_dev
            .sign
            .sign(DEVICE_PROVISION_COUNTERSIG_DOMAIN, &cs_msg)?;

        let pending = PendingPairingSecrets {
            user_id,
            device_secrets: new_dev.export_secret_bytes(),
            client_key_pem,
            server_cert_pem: pinned_leaf_pem,
        };
        std::fs::write(data_dir.join("pending_pair.cbor"), to_cbor(&pending)?)?;

        let req = PairingRequestWire {
            user_id,
            seq: next_seq,
            prev_hash: state.head_hash,
            new_device: new_dev.public_bundle(),
            countersig,
            client_csr_pem,
            tls_leaf_hash,
        };
        let req_bytes = to_cbor(&req)?;
        let sas_hash = Hash32::hash_domain("encollab-v1-pair-sas", &req_bytes);
        let sas_code = sas_hash.to_hex()[..8].to_uppercase();
        let req_b64 = base64::engine::general_purpose::STANDARD.encode(&req_bytes);
        Ok((req_b64, sas_code))
    }

    /// Step 2 (on existing unlocked device): Verify Pairing Request, commit ProvisionDevice to server,
    /// and seal credentials + PUK ring to the new device's PQ-hybrid KEM key.
    pub async fn approve_pairing_request(
        &self,
        request_b64: &str,
    ) -> anyhow::Result<(String, String)> {
        use base64::Engine as _;
        let req_bytes = base64::engine::general_purpose::STANDARD.decode(request_b64.trim())?;
        let sas_hash = Hash32::hash_domain("encollab-v1-pair-sas", &req_bytes);
        let sas_code = sas_hash.to_hex()[..8].to_uppercase();

        let req: PairingRequestWire = from_cbor(&req_bytes)?;
        if req.user_id != self.user_id() {
            anyhow::bail!("pairing request belongs to a different UserID");
        }
        let state = self.fetch_and_verify_user(&self.user_id()).await?;
        if req.seq != state.head_seq + 1 || req.prev_hash != state.head_hash {
            anyhow::bail!("pairing request is stale; regenerate on new device");
        }
        let new_dev_id = req.new_device.device_id();
        let current_puk = self
            .ks
            .read()
            .unwrap()
            .current_puk()
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("missing current PUK"))?;
        let puk_box = wrap_puk_for_device(
            &self.user_id(),
            new_dev_id,
            &req.new_device.kem,
            &current_puk,
        )?;

        let link = SignedUserLink::sign_next(
            UserSigChainBody {
                seq: req.seq,
                prev_hash: req.prev_hash,
                timestamp_ms: Utc::now().timestamp_millis(),
                signer: UserLinkSigner::Device(self.device_id()),
                payload: UserLinkPayload::ProvisionDevice {
                    new_device: req.new_device.clone(),
                    new_device_countersig: req.countersig,
                    puk_box_for_new_device: puk_box,
                },
            },
            &self.device.sign,
        )?;

        let resp: CommitUserLinkResponse = self
            .transport
            .post_cbor(
                "/v1/user/sigchain/commit",
                &CommitUserLinkRequest {
                    user_id: self.user_id(),
                    link,
                    issue_cert_for_device: Some(new_dev_id),
                    client_csr_pem: Some(req.client_csr_pem.clone()),
                    tls_leaf_hash: req.tls_leaf_hash,
                },
            )
            .await?;
        self.verify_merkle_consistency(&resp.merkle_root).await?;

        let cert_pem = resp
            .issued_cert_pem
            .ok_or_else(|| anyhow::anyhow!("server omitted device certificate"))?;

        let ks_cur = self.ks.read().unwrap().clone();
        let secret_payload = PairingApprovalSecret {
            contacts: self.db.accepted_contacts(ks_cur.user_id, false)?,
            user_id: ks_cur.user_id,
            display_name: ks_cur.display_name,
            server_role: ks_cur.server_role,
            client_cert_pem: cert_pem,
            client_key_pem: String::new(),
            puks: ks_cur.puks,
            merkle_root: resp.merkle_root,
            paper_kem_pub: ks_cur.paper_kem_pub,
            server_ca_pem: ks_cur.server_ca_pem,
            server_cert_pem: ks_cur.server_cert_pem,
        };
        let sealed = seal_box(
            &req.new_device.kem,
            b"encollab-v1-pair-approval",
            &to_cbor(&secret_payload)?,
        )?;
        let approval_b64 = base64::engine::general_purpose::STANDARD.encode(to_cbor(&sealed)?);
        Ok((sas_code, approval_b64))
    }

    /// Step 3 (on new device): Open sealed Pairing Approval Bundle and initialize keystore.
    pub fn complete_pairing_request(
        data_dir: &Path,
        server_url: &str,
        ca_cert_pem: &str,
        approval_b64: &str,
        passphrase: &str,
        url: String,
    ) -> anyhow::Result<Self> {
        Self::complete_pairing_request_opt_ca(
            data_dir,
            server_url,
            Some(ca_cert_pem),
            approval_b64,
            passphrase,
            url,
        )
    }

    pub fn complete_pairing_request_opt_ca(
        data_dir: &Path,
        server_url: &str,
        ca_cert_pem: Option<&str>,
        approval_b64: &str,
        passphrase: &str,
        url: String,
    ) -> anyhow::Result<Self> {
        use base64::Engine as _;
        let pending_path = data_dir.join("pending_pair.cbor");
        let pending: PendingPairingSecrets = from_cbor(&std::fs::read(&pending_path)?)?;
        let new_dev = DeviceKeypair::from_secret_bytes(&pending.device_secrets)?;

        let sealed_bytes = base64::engine::general_purpose::STANDARD.decode(approval_b64.trim())?;
        let sealed: SealedBox = from_cbor(&sealed_bytes)?;
        let pt = open_box(&new_dev.kem, b"encollab-v1-pair-approval", &sealed)?;
        let payload: PairingApprovalSecret = from_cbor(&pt)?;
        if payload.user_id != pending.user_id {
            anyhow::bail!("approval UserID mismatch");
        }

        let mut token_bytes = [0u8; 24];
        OsRng.fill_bytes(&mut token_bytes);
        let server_ca_pem = ca_cert_pem
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or(payload.server_ca_pem);
        let ks = KeystorePlaintext {
            user_id: payload.user_id,
            display_name: payload.display_name.clone(),
            server_role: payload.server_role,
            server_url: server_url.to_string(),
            server_ca_pem,
            server_cert_pem: pending.server_cert_pem.clone().or(payload.server_cert_pem),
            client_cert_pem: payload.client_cert_pem,
            client_key_pem: if pending.client_key_pem.is_empty() {
                payload.client_key_pem
            } else {
                pending.client_key_pem.clone()
            },
            device_secrets: pending.device_secrets,
            puks: payload.puks,
            pinned_merkle_root: Some(payload.merkle_root),
            local_api_token: hex::encode(token_bytes),
            paper_kem_pub: payload.paper_kem_pub,
        };
        let keystore_path = data_dir.join("keystore.enc");
        let (salt, ks_key) =
            save_keystore_with_optional_passphrase(data_dir, &keystore_path, &ks, passphrase)?;
        let _ = std::fs::remove_file(&pending_path);
        let engine = Self::from_keystore(data_dir, keystore_path, salt, ks_key, ks, url)?;
        engine
            .db
            .upsert_contact(&payload.user_id, &payload.display_name, true, "Me")?;
        engine.db.restore_contacts(payload.user_id, &payload.contacts)?;
        Ok(engine)
    }

    /// Revoke another device on this user's SigChain and rotate PUK_g -> PUK_{g+1}.
    pub async fn revoke_device(&self, target_device_id: DeviceId) -> anyhow::Result<u32> {
        let uid = self.user_id();
        let state = self.fetch_and_verify_user(&uid).await?;
        let prev_puk = self
            .ks
            .read()
            .unwrap()
            .current_puk()
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("missing current PUK"))?;
        let new_gen = state.current_puk_gen + 1;
        let (new_puk, new_puk_pub) = PukSecretPayload::generate(new_gen)?;

        let mut boxes = Vec::new();
        for (did, bundle) in &state.active_devices {
            if *did == target_device_id {
                continue;
            }
            boxes.push(wrap_puk_for_device(&uid, *did, &bundle.kem, &new_puk)?);
        }
        let wrapped_prev = wrap_prev_puk(&uid, &new_puk, &prev_puk)?;

        let link = SignedUserLink::sign_next(
            UserSigChainBody {
                seq: state.head_seq + 1,
                prev_hash: state.head_hash,
                timestamp_ms: Utc::now().timestamp_millis(),
                signer: UserLinkSigner::Device(self.device_id()),
                payload: UserLinkPayload::RevokeDevice {
                    target_device_id,
                    new_puk_gen: new_gen,
                    new_puk_kem_pub: new_puk_pub,
                    puk_boxes: boxes,
                    wrapped_prev_puk: wrapped_prev,
                },
            },
            &self.device.sign,
        )?;

        let resp: CommitUserLinkResponse = self
            .transport
            .post_cbor(
                "/v1/user/sigchain/commit",
                &CommitUserLinkRequest {
                    user_id: uid,
                    link,
                    issue_cert_for_device: None,
                    client_csr_pem: None,
                    tls_leaf_hash: None,
                },
            )
            .await?;
        self.verify_merkle_consistency(&resp.merkle_root).await?;

        let paper_pub_opt = self.ks.read().unwrap().paper_kem_pub.clone();
        if let Some(paper_kem_pub) = paper_pub_opt {
            let st_after = self.fetch_and_verify_user(&uid).await?;
            let aad = format!("paper-puk:{}:{}", uid, new_gen);
            let sealed = seal_box(&paper_kem_pub, aad.as_bytes(), &to_cbor(&new_puk)?)?;
            let backup_link = SignedUserLink::sign_next(
                UserSigChainBody {
                    seq: st_after.head_seq + 1,
                    prev_hash: st_after.head_hash,
                    timestamp_ms: Utc::now().timestamp_millis(),
                    signer: UserLinkSigner::Device(self.device_id()),
                    payload: UserLinkPayload::BackupPukForPaper {
                        puk_gen: new_gen,
                        sealed,
                    },
                },
                &self.device.sign,
            )?;
            let r2: CommitUserLinkResponse = self
                .transport
                .post_cbor(
                    "/v1/user/sigchain/commit",
                    &CommitUserLinkRequest {
                        user_id: uid,
                        link: backup_link,
                        issue_cert_for_device: None,
                        client_csr_pem: None,
                        tls_leaf_hash: None,
                    },
                )
                .await?;
            self.verify_merkle_consistency(&r2.merkle_root).await?;
        }

        self.ks.write().unwrap().puks.insert(new_gen, new_puk);
        self.persist_keystore()?;
        Ok(new_gen)
    }

    // ========================================================================
    // User & Team SigChain Resolution + Team Management
    // ========================================================================

    pub async fn fetch_and_verify_user(
        &self,
        user_id: &UserId,
    ) -> anyhow::Result<VerifiedUserState> {
        let resp: UserSigChainResponse = self
            .transport
            .get_cbor(&format!("/v1/user/{}/sigchain", user_id.encode()))
            .await?;
        self.verify_merkle_consistency(&resp.merkle_root).await?;
        let link_hashes: Vec<Hash32> = resp.links.iter().map(|l| l.link_hash).collect();
        self.verify_sigchain_inclusion(
            &link_hashes,
            &resp.leaf_indices,
            &resp.inclusion_proofs,
            &resp.merkle_root,
        )?;
        let verified = VerifiedUserState::verify_chain(Some(user_id), &resp.links)?;
        self.pin_or_check_sigchain_head(
            "user",
            &user_id.encode(),
            verified.head_seq,
            &verified.head_hash,
        )?;
        self.user_cache
            .write()
            .unwrap()
            .insert(*user_id, verified.clone());
        self.direct_verified.lock().unwrap().insert(*user_id, (verified.head_hash, Instant::now()));
        Ok(verified)
    }

    pub async fn list_my_teams(&self) -> anyhow::Result<Vec<UserTeamMembership>> {
        let teams: Vec<UserTeamMembership> = self.transport.get_cbor("/v1/user/me/teams").await?;
        let _ = self.store_my_teams(&teams).await;
        Ok(teams)
    }

    pub fn cached_my_teams(&self) -> anyhow::Result<Vec<UserTeamMembership>> {
        let mut out = Vec::new();
        for (team_id, role, current_epoch) in self.db.list_team_memberships()? {
            let Ok(tid) = TeamId::decode(&team_id) else {
                continue;
            };
            out.push(UserTeamMembership {
                team_id: tid,
                role: parse_team_role(&role),
                current_epoch,
            });
        }
        Ok(out)
    }

    async fn store_my_teams(&self, teams: &[UserTeamMembership]) -> anyhow::Result<()> {
        let rows: Vec<(String, String, u32)> = teams
            .iter()
            .map(|m| {
                (
                    m.team_id.encode(),
                    team_role_str(m.role).to_string(),
                    m.current_epoch,
                )
            })
            .collect();
        // Reconcile the file cache even if the realtime revocation was missed.
        let active: HashSet<TeamId> = teams.iter().map(|m| m.team_id).collect();
        let previous = self.cached_my_teams()?;
        self.db.replace_team_memberships(&rows)?;
        self.team_cache.write().unwrap().retain(|id,_| active.contains(id));
        let cache = Arc::clone(&self.file_chunk_cache);
        let _ = tokio::task::spawn_blocking(move || {
            let mut cache = cache.lock().unwrap();
            for team in previous {
                if !active.contains(&team.team_id) {
                    cache.invalidate_space(SpaceId::Team(team.team_id));
                }
            }
            cache.retain_teams(&active);
        })
        .await;
        Ok(())
    }

    pub fn cached_team_members(
        &self,
        team_id: &TeamId,
    ) -> anyhow::Result<Option<(u32, Vec<(UserId, TeamRole)>)>> {
        let Some((epoch, rows)) = self.db.list_cached_team_members(&team_id.encode())? else {
            return Ok(None);
        };
        let mut members = Vec::new();
        for (uid, role) in rows {
            let Ok(user_id) = UserId::decode(&uid) else {
                continue;
            };
            members.push((user_id, parse_team_role(&role)));
        }
        Ok(Some((epoch, members)))
    }

    pub fn try_begin_teams_refresh(&self) -> bool {
        self.teams_refresh_inflight
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    pub fn end_teams_refresh(&self) {
        self.teams_refresh_inflight.store(false, Ordering::SeqCst);
    }

    /// Returns true if this caller should start a background members refresh for `team_id`.
    pub fn try_begin_team_members_refresh(&self, team_id: &TeamId) -> bool {
        self.team_members_refresh_inflight
            .lock()
            .unwrap()
            .insert(*team_id)
    }

    pub fn end_team_members_refresh(&self, team_id: &TeamId) {
        self.team_members_refresh_inflight
            .lock()
            .unwrap()
            .remove(team_id);
    }

    pub fn team_members_refresh_in_flight(&self, team_id: &TeamId) -> bool {
        self.team_members_refresh_inflight
            .lock()
            .unwrap()
            .contains(team_id)
    }

    /// Sync `space_id` in the background and notify the local UI when new events apply.
    pub fn spawn_sync_notify(&self, space_id: SpaceId) {
        if self.is_live(space_id) { return; }
        let key = space_id.as_str_id();
        {
            let now = Utc::now().timestamp_millis();
            let last = self.last_sync_ms.lock().unwrap();
            if last.get(&key).copied().unwrap_or(0) + 1500 > now {
                return;
            }
        }
        {
            let mut inflight = self.sync_inflight.lock().unwrap();
            if !inflight.insert(key.clone()) {
                return;
            }
        }
        let engine = self.clone();
        tokio::spawn(async move {
            let result = engine.sync_space(space_id).await;
            engine.sync_inflight.lock().unwrap().remove(&key);
            engine
                .last_sync_ms
                .lock()
                .unwrap()
                .insert(key, Utc::now().timestamp_millis());
            match result {
                Ok((applied, _)) if applied > 0 => {
                    engine.notify_ui("event", &space_id.as_str_id());
                }
                Ok(_) => {}
                Err(e) => {
                    tracing::warn!("background sync failed for {}: {}", space_id.as_str_id(), e)
                }
            }
        });
    }

    pub async fn create_team(
        &self,
        name: &str,
        description: &str,
        issue_prefix: &str,
    ) -> anyhow::Result<TeamId> {
        let uid = self.user_id();
        let (puk_gen, puk_pub) = {
            let ks = self.ks.read().unwrap();
            let g = ks.current_puk_gen();
            let p = ks
                .puks
                .get(&g)
                .ok_or_else(|| anyhow::anyhow!("missing current puk"))?
                .kem_keypair()?
                .public;
            (g, p)
        };

        let (team_id, _ptk_1, link1) = SignedTeamLink::create_genesis(
            uid,
            &self.device,
            puk_gen,
            &puk_pub,
            None,
            Utc::now().timestamp_millis(),
        )?;

        let resp: CreateTeamResponse = self
            .transport
            .post_cbor("/v1/team/create", &CreateTeamRequest { link1 })
            .await?;
        assert_eq!(resp.team_id, team_id);
        self.verify_merkle_consistency(&resp.merkle_root).await?;

        // Refresh cache and publish initial encrypted workspace metadata + #general channel
        self.refresh_team(&team_id).await?;
        let space = SpaceId::Team(team_id);
        self.publish_event(
            space,
            EventPayload::WorkspaceMetaUpdate {
                name: name.to_string(),
                description: description.to_string(),
                issue_prefix: default_issue_prefix(name, issue_prefix),
                issue_fields: None,
                kanban_columns: vec![
                    "Backlog".into(),
                    "In Progress".into(),
                    "Review".into(),
                    "Done".into(),
                ],
            },
        )
        .await?;
        self.publish_event(
            space,
            EventPayload::ChannelCreate {
                channel_id: "general".into(),
                name: "general".into(),
                topic: "Team discussion".into(),
            },
        )
        .await?;

        let epoch = self
            .team_cache
            .read()
            .unwrap()
            .get(&team_id)
            .map(|(state, _)| state.current_ptk_gen)
            .unwrap_or(1);
        let _ = self
            .db
            .upsert_team_membership(&team_id.encode(), "admin", epoch);

        Ok(team_id)
    }

    fn team_refresh_lock(&self, team_id: TeamId) -> Arc<tokio::sync::Mutex<()>> {
        self.team_refresh.lock().unwrap().entry(team_id).or_default().clone()
    }

    pub async fn refresh_team(
        &self,
        team_id: &TeamId,
    ) -> anyhow::Result<(VerifiedTeamState, BTreeMap<u32, SymKey>)> {
        let lock = self.team_refresh_lock(*team_id);
        let _guard = lock.lock().await;
        self.refresh_team_locked(team_id).await
    }

    async fn refresh_team_locked(
        &self,
        team_id: &TeamId,
    ) -> anyhow::Result<(VerifiedTeamState, BTreeMap<u32, SymKey>)> {
        let resp: TeamSigChainResponse = self
            .transport
            .get_cbor(&format!("/v1/team/{}/sigchain", team_id.encode()))
            .await?;
        self.verify_merkle_consistency(&resp.merkle_root).await?;
        let link_hashes: Vec<Hash32> = resp.links.iter().map(|l| l.link_hash).collect();
        self.verify_sigchain_inclusion(
            &link_hashes,
            &resp.leaf_indices,
            &resp.inclusion_proofs,
            &resp.merkle_root,
        )?;

        // Fetch & verify all user sigchains referenced as link authors
        for link in &resp.links {
            let body = link.decode_body()?;
            if !self
                .user_cache
                .read()
                .unwrap()
                .contains_key(&body.author_user_id)
            {
                self.fetch_and_verify_user(&body.author_user_id).await?;
            }
        }

        let verified = {
            let ucache = self.user_cache.read().unwrap();
            VerifiedTeamState::verify_chain(Some(team_id), &resp.links, |uid, did| {
                ucache.get(uid).and_then(|u| u.device_sign_key(did))
            })?
        };
        self.pin_or_check_sigchain_head(
            "team",
            &team_id.encode(),
            verified.head_seq,
            &verified.head_hash,
        )?;

        let my_uid = self.user_id();
        let my_puks = self.ks.read().unwrap().puks.clone();
        let ring = verified.recover_ptk_ring(&my_uid, &my_puks)?;
        if self.current_team_link_seq(SpaceId::Team(*team_id)) != verified.head_seq {
            self.remember_keys(*team_id, &verified, &ring)?;
        }
        self.team_cache
            .write()
            .unwrap()
            .insert(*team_id, (verified.clone(), ring.clone()));
        let members: Vec<(String, String)> = verified
            .members
            .iter()
            .map(|(uid, role)| (uid.encode(), team_role_str(*role).to_string()))
            .collect();
        let _ = self.db.store_cached_team_members(
            &team_id.encode(),
            verified.current_ptk_gen,
            &members,
        );
        Ok((verified, ring))
    }

    pub async fn add_team_member(
        &self,
        team_id: &TeamId,
        target_user_id: UserId,
        role: TeamRole,
    ) -> anyhow::Result<()> {
        let (team_state, ring) = self.refresh_team(team_id).await?;
        let target_user = self.fetch_and_verify_user(&target_user_id).await?;
        let target_puk_pub = target_user
            .current_puk_kem_pub()
            .ok_or_else(|| anyhow::anyhow!("target user has no active PUK"))?;

        let cur_ptk = ring
            .get(&team_state.current_ptk_gen)
            .ok_or_else(|| anyhow::anyhow!("missing current PTK"))?;
        let kb = wrap_ptk_for_member(
            team_id,
            target_user_id,
            target_user.current_puk_gen,
            target_puk_pub,
            team_state.current_ptk_gen,
            cur_ptk,
        )?;

        let link = SignedTeamLink::sign_next(
            TeamSigChainBody {
                seq: team_state.head_seq + 1,
                prev_hash: team_state.head_hash,
                timestamp_ms: Utc::now().timestamp_millis(),
                author_user_id: self.user_id(),
                author_device_id: self.device_id(),
                payload: TeamLinkPayload::AddMember {
                    target_user_id,
                    role,
                    key_boxes: vec![kb],
                },
            },
            &self.device,
        )?;

        let resp: CommitTeamLinkResponse = self
            .transport
            .post_cbor(
                "/v1/team/sigchain/commit",
                &CommitTeamLinkRequest {
                    team_id: *team_id,
                    link,
                },
            )
            .await?;
        self.verify_merkle_consistency(&resp.merkle_root).await?;
        self.refresh_team(team_id).await?;
        Ok(())
    }

    /// Remove a member from a team and atomically rotate PTK_g -> PTK_{g+1} so the
    /// removed member cannot decrypt any future data even with full server access.
    pub async fn remove_team_member(
        &self,
        team_id: &TeamId,
        target_user_id: UserId,
    ) -> anyhow::Result<u32> {
        let (team_state, ring) = self.refresh_team(team_id).await?;
        let prev_gen = team_state.current_ptk_gen;
        let prev_ptk = ring
            .get(&prev_gen)
            .ok_or_else(|| anyhow::anyhow!("missing previous PTK"))?;
        let new_gen = prev_gen + 1;
        let new_ptk = SymKey::random();

        let mut boxes = Vec::new();
        for &member_uid in team_state.members.keys() {
            if member_uid == target_user_id {
                continue;
            }
            let ustate = self.fetch_and_verify_user(&member_uid).await?;
            let puk_pub = ustate
                .current_puk_kem_pub()
                .ok_or_else(|| anyhow::anyhow!("member missing PUK"))?;
            boxes.push(wrap_ptk_for_member(
                team_id,
                member_uid,
                ustate.current_puk_gen,
                puk_pub,
                new_gen,
                &new_ptk,
            )?);
        }
        let wrapped_prev = wrap_prev_ptk(team_id, new_gen, &new_ptk, prev_gen, prev_ptk)?;

        let link = SignedTeamLink::sign_next(
            TeamSigChainBody {
                seq: team_state.head_seq + 1,
                prev_hash: team_state.head_hash,
                timestamp_ms: Utc::now().timestamp_millis(),
                author_user_id: self.user_id(),
                author_device_id: self.device_id(),
                payload: TeamLinkPayload::RemoveMember {
                    target_user_id,
                    new_ptk_gen: new_gen,
                    key_boxes: boxes,
                    wrapped_prev_ptk: wrapped_prev,
                },
            },
            &self.device,
        )?;

        let resp: CommitTeamLinkResponse = self
            .transport
            .post_cbor(
                "/v1/team/sigchain/commit",
                &CommitTeamLinkRequest {
                    team_id: *team_id,
                    link,
                },
            )
            .await?;
        self.verify_merkle_consistency(&resp.merkle_root).await?;
        self.refresh_team(team_id).await?;
        Ok(new_gen)
    }

    pub async fn change_team_member_role(
        &self,
        team_id: &TeamId,
        target_user_id: UserId,
        new_role: TeamRole,
    ) -> anyhow::Result<()> {
        let (team_state, ring) = self.refresh_team(team_id).await?;
        let old_role = team_state
            .members
            .get(&target_user_id)
            .copied()
            .ok_or_else(|| anyhow::anyhow!("target is not a team member"))?;
        let demoting = new_role < old_role;

        let (rotated_ptk_gen, key_boxes, wrapped_prev_ptk) = if demoting {
            let prev_gen = team_state.current_ptk_gen;
            let prev_ptk = ring
                .get(&prev_gen)
                .ok_or_else(|| anyhow::anyhow!("missing PTK"))?;
            let new_gen = prev_gen + 1;
            let new_ptk = SymKey::random();
            let mut boxes = Vec::new();
            for &member_uid in team_state.members.keys() {
                let ustate = self.fetch_and_verify_user(&member_uid).await?;
                let puk_pub = ustate.current_puk_kem_pub().unwrap();
                boxes.push(wrap_ptk_for_member(
                    team_id,
                    member_uid,
                    ustate.current_puk_gen,
                    puk_pub,
                    new_gen,
                    &new_ptk,
                )?);
            }
            let wrapped = wrap_prev_ptk(team_id, new_gen, &new_ptk, prev_gen, prev_ptk)?;
            (Some(new_gen), boxes, Some(wrapped))
        } else {
            (None, vec![], None)
        };

        let link = SignedTeamLink::sign_next(
            TeamSigChainBody {
                seq: team_state.head_seq + 1,
                prev_hash: team_state.head_hash,
                timestamp_ms: Utc::now().timestamp_millis(),
                author_user_id: self.user_id(),
                author_device_id: self.device_id(),
                payload: TeamLinkPayload::ChangeRole {
                    target_user_id,
                    new_role,
                    rotated_ptk_gen,
                    key_boxes,
                    wrapped_prev_ptk,
                },
            },
            &self.device,
        )?;

        let resp: CommitTeamLinkResponse = self
            .transport
            .post_cbor(
                "/v1/team/sigchain/commit",
                &CommitTeamLinkRequest {
                    team_id: *team_id,
                    link,
                },
            )
            .await?;
        self.verify_merkle_consistency(&resp.merkle_root).await?;
        self.refresh_team(team_id).await?;
        Ok(())
    }

    // ========================================================================
    // Event Publishing & Cryptographically Verified Sync
    // ========================================================================

    pub async fn get_space_current_key(&self, space_id: SpaceId) -> anyhow::Result<(u32, SymKey)> {
        match space_id {
            SpaceId::Personal(uid) => {
                if uid != self.user_id() {
                    anyhow::bail!("cannot access another user's personal key");
                }
                let ks = self.ks.read().unwrap();
                let g = ks.current_puk_gen();
                let key = ks
                    .puks
                    .get(&g)
                    .ok_or_else(|| anyhow::anyhow!("missing personal PUK"))?
                    .vault_key()?;
                Ok((g, key))
            }
            SpaceId::Team(tid) => {
                if !self.team_cache.read().unwrap().contains_key(&tid) {
                    if let Err(e) = self.refresh_team(&tid).await {
                        if !unavailable(&e) { return Err(e); }
                        let keys = self.offline_keys(tid)?;
                        anyhow::ensure!(keys.ring.contains_key(&keys.epoch), "missing current team key");
                        return Ok((keys.epoch, SymKey(keys.ring[&keys.epoch])));
                    }
                }
                let guard = self.team_cache.read().unwrap();
                let (st, ring) = guard
                    .get(&tid)
                    .ok_or_else(|| anyhow::anyhow!("team not loaded"))?;
                let g = st.current_ptk_gen;
                let key = ring
                    .get(&g)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("no PTK for epoch {g} (removed?)"))?;
                Ok((g, key))
            }
        }
    }

    pub async fn get_space_key_for_epoch(
        &self,
        space_id: SpaceId,
        epoch: u32,
    ) -> anyhow::Result<SymKey> {
        match space_id {
            SpaceId::Personal(_) => {
                let ks = self.ks.read().unwrap();
                let key = ks
                    .puks
                    .get(&epoch)
                    .ok_or_else(|| anyhow::anyhow!("missing personal PUK epoch {epoch}"))?
                    .vault_key()?;
                Ok(key)
            }
            SpaceId::Team(tid) => {
                if !self.team_cache.read().unwrap().contains_key(&tid) {
                    if let Err(e) = self.refresh_team(&tid).await {
                        if !unavailable(&e) { return Err(e); }
                        let keys = self.offline_keys(tid)?;
                        anyhow::ensure!(keys.ring.contains_key(&keys.epoch), "missing current team key");
                        return keys.ring.get(&epoch).copied().map(SymKey).ok_or_else(|| anyhow::anyhow!("missing offline key"));
                    }
                }
                let guard = self.team_cache.read().unwrap();
                let (_, ring) = guard
                    .get(&tid)
                    .ok_or_else(|| anyhow::anyhow!("team not loaded"))?;
                ring.get(&epoch)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("missing PTK for epoch {epoch}"))
            }
        }
    }

    async fn event_writer(&self, space: SpaceId) -> tokio::sync::OwnedMutexGuard<()> {
        let writer = self.event_writers.lock().unwrap()
            .entry(space.as_str_id()).or_default().clone();
        writer.lock_owned().await
    }

    pub async fn publish_event(
        &self,
        space_id: SpaceId,
        payload: EventPayload,
    ) -> anyhow::Result<u64> {
        // Hold through append and local application so two sends cannot sign
        // different events with the same next_author_seq.
        if matches!(&payload, EventPayload::ContactsAccepted { .. } | EventPayload::ChannelNotifications { .. }) {
            anyhow::ensure!(space_id == SpaceId::Personal(self.user_id()), "private event requires personal space");
        }
        if matches!(&payload, EventPayload::IssueViewUpsert { .. } | EventPayload::IssueViewDelete { .. }) {
            anyhow::ensure!(matches!(space_id, SpaceId::Team(_)), "team issue views require a team space");
        }
        let _writer = self.event_writer(space_id).await;
        self.reconcile_pending(space_id).await?;
        self.publish_locked(space_id, payload).await
    }

    async fn publish_locked(
        &self,
        space_id: SpaceId,
        payload: EventPayload,
    ) -> anyhow::Result<u64> {
        let legacy = self.db.pending_append(&space_id)?;
        let queued_counter = self.queued_counter(space_id)?;
        let mut queue = legacy || queued_counter > 0;
        if let EventPayload::FileUpsert { version_id, .. } = &payload {
            queue |= self.has_chunks(version_id)?;
        }
        if let SpaceId::Team(tid) = space_id {
            if !queue && !self.is_live(space_id) {
                if let Err(e) = self.refresh_team(&tid).await {
                    if !unavailable(&e) {
                        return Err(e);
                    }
                    queue = true;
                }
            }
        }
        let (epoch, key, team_link_seq) = match space_id {
            SpaceId::Team(id) if queue => {
                let keys = self.offline_keys(id)?;
                anyhow::ensure!(keys.writable, "no team write permission");
                let key = keys
                    .ring
                    .get(&keys.epoch)
                    .ok_or_else(|| anyhow::anyhow!("missing offline key"))?;
                (keys.epoch, SymKey(*key), keys.seq)
            }
            _ => {
                let (epoch, key) = self.get_space_current_key(space_id).await?;
                (epoch, key, self.current_team_link_seq(space_id))
            }
        };
        let hlc = self.next_hlc();
        let author_seq = self.next_author_seq(space_id, queued_counter, legacy)?;
        let ev = SignedEncryptedEvent::create_signed(
            space_id,
            epoch,
            &key,
            hlc,
            self.user_id(),
            &self.device,
            vec![],
            team_link_seq,
            author_seq,
            &payload,
        )?;
        let response = if queue {
            None
        } else {
            self.stage_append(&ev, &payload)?;
            match self
                .transport
                .post_cbor::<_, AppendEventsResponse>(
                    "/v1/sync/append",
                    &AppendEventsRequest {
                        space_id,
                        events: vec![ev.clone()],
                    },
                )
                .await
                .map_err(anyhow::Error::from)
            {
                Ok(resp) => Some(resp),
                Err(e) if unavailable(&e) => None,
                Err(e) => {
                    // A definitive rejection of this first attempt must not
                    // poison the queue. Keep ambiguous results for replay.
                    if matches!(e.downcast_ref::<crate::transport::TransportError>(),
                        Some(crate::transport::TransportError::ServerStatus(400..=499, _))) {
                        self.discard_rejected_append(&ev)?;
                    }
                    return Err(e);
                }
            }
        };
        let seq = if let Some(resp) = &response {
            let [seq] = resp.assigned_seqs.as_slice() else {
                anyhow::bail!("expected one assigned event sequence");
            };
            let seq = *seq;
            anyhow::ensure!(seq > 0, "invalid assigned event sequence");
            // The ACK can beat the stream. Recover missed peers before applying
            // our own write and require the same predecessor on either path.
            let cursor = self.db.get_sync_cursor(&space_id)?;
            if seq > cursor.saturating_add(1) {
                let (count, _) = self.replay_locked(space_id, cursor, Some(seq - 1)).await?;
                if count > 0 {
                    self.notify_ui("event", &space_id.as_str_id());
                }
            }
            anyhow::ensure!(
                self.predecessor_matches(space_id, seq - 1, &resp.predecessor)?,
                "append predecessor mismatch"
            );
            anyhow::ensure!(
                seq == self.db.get_sync_cursor(&space_id)?.saturating_add(1)
                    && seq <= resp.head_seq,
                "invalid append position"
            );
            seq
        } else {
            0
        }; // Local only. Server sequences start at one.
        let queued = if seq == 0 {
            if let SpaceId::Team(id) = space_id {
                anyhow::ensure!(self.offline_keys(id)?.writable, "no team write permission");
            }
            Some(to_cbor(&ev)?)
        } else {
            None
        };
        self.db.apply_event(
            &space_id,
            seq,
            epoch,
            hlc,
            &self.user_id(),
            &ev.event_hash,
            &payload,
            &self.device_id().encode(),
            author_seq,
            seq != 0,
            queued.as_deref(),
        )?;
        if EDITOR_SAVE
            .try_with(|save| {
                self.push_projection_with_origin(
                    space_id,
                    &payload,
                    self.user_id(),
                    hlc.wall_ms,
                    Some(save),
                );
            })
            .is_err()
        {
            self.push_projection(space_id, &payload, self.user_id(), hlc.wall_ms);
        }
        Ok(seq)
    }

    /// Build, encrypt (under current epoch key), sign (PQ-hybrid), and upload a compaction snapshot
    /// for `space_id` so new joiners can fast-sync without replaying years of log history.
    pub async fn create_and_upload_snapshot(&self, space_id: SpaceId) -> anyhow::Result<u64> {
        // Ensure our local cursor is caught up before exporting
        let _ = self.sync_space(space_id).await?;
        let _writer = self.event_writer(space_id).await;
        anyhow::ensure!(self.queued_counter(space_id)? == 0, "cannot snapshot pending changes");
        let (up_to_seq, cbor_pt) = self.db.export_space_snapshot_cbor(&space_id)?;
        if let SpaceId::Team(tid) = space_id {
            self.refresh_team(&tid).await?;
        }
        let (epoch, root_key) = self.get_space_current_key(space_id).await?;
        let team_link_seq = self.current_team_link_seq(space_id);
        let snap_key = root_key.derive_subkey("encollab-v1-snapshot");
        let aad = format!("snapshot:{}:{}:{}", space_id.as_str_id(), epoch, up_to_seq);
        let env = aead_encrypt(&snap_key, aad.as_bytes(), &cbor_pt)?;
        let env_bytes = to_cbor(&env)?;
        let blob_hash = Hash32(*blake3::hash(&env_bytes).as_bytes());

        self.transport
            .put_bytes(
                &format!("/v1/blob/{}/{}?snapshot=true", space_id.as_str_id(), blob_hash.to_hex()),
                env_bytes,
            )
            .await?;

        let sig_input = snapshot_sig_input(&space_id, up_to_seq, epoch, team_link_seq, &blob_hash);
        let signature = self.device.sign.sign(SNAPSHOT_DOMAIN, &sig_input)?;

        self.transport
            .post_cbor_empty(
                "/v1/sync/snapshot",
                &UploadSnapshotRequest {
                    space_id,
                    up_to_seq,
                    epoch,
                    author_user_id: self.user_id(),
                    author_device_id: self.device_id(),
                    blob_hash,
                    signature,
                    team_link_seq,
                },
            )
            .await?;
        Ok(up_to_seq)
    }

    /// Fetch, cryptographically verify (author User SigChain + Team write role + PQ-hybrid signature
    /// + blob hash), decrypt, and restore the latest snapshot for `space_id`.
    pub async fn restore_from_latest_snapshot(
        &self,
        space_id: SpaceId,
    ) -> anyhow::Result<Option<u64>> {
        if let SpaceId::Team(tid) = space_id {
            self.refresh_team(&tid).await?;
        }
        let snap_opt: Option<SnapshotRecord> = self
            .transport
            .get_cbor(&format!("/v1/sync/snapshot/{}", space_id.as_str_id()))
            .await?;
        let Some(rec) = snap_opt else {
            return Ok(None);
        };
        if rec.space_id != space_id {
            anyhow::bail!("snapshot space_id mismatch");
        }
        // Verify author's User SigChain device key
        let author_state = self.fetch_and_verify_user(&rec.author_user_id).await?;
        let author_pk = author_state
            .device_sign_key(&rec.author_device_id)
            .ok_or_else(|| anyhow::anyhow!("snapshot author device not active"))?;
        // Verify write authorization at rec.epoch
        match space_id {
            SpaceId::Personal(owner) => {
                if owner != rec.author_user_id {
                    anyhow::bail!("unauthorized personal snapshot author");
                }
            }
            SpaceId::Team(tid) => {
                let can_write = self
                    .team_cache
                    .read()
                    .unwrap()
                    .get(&tid)
                    .map(|(st, _)| {
                        st.authorize_write_at(&rec.author_user_id, rec.epoch, rec.team_link_seq)
                    })
                    .unwrap_or(false);
                if !can_write {
                    anyhow::bail!(
                        "snapshot author lacks write/admin role at team seq {}",
                        rec.team_link_seq
                    );
                }
            }
        }
        let sig_input = snapshot_sig_input(
            &rec.space_id,
            rec.up_to_seq,
            rec.epoch,
            rec.team_link_seq,
            &rec.blob_hash,
        );
        author_pk.verify(SNAPSHOT_DOMAIN, &sig_input, &rec.signature)?;

        let env_bytes = self
            .transport
            .get_bytes(&format!(
                "/v1/blob/{}/{}",
                space_id.as_str_id(),
                rec.blob_hash.to_hex()
            ))
            .await?;
        let actual_hash = Hash32(*blake3::hash(&env_bytes).as_bytes());
        if actual_hash != rec.blob_hash {
            anyhow::bail!("snapshot blob hash mismatch");
        }
        let env: EncryptedEnvelope = from_cbor(&env_bytes)?;
        let root_key = self.get_space_key_for_epoch(space_id, rec.epoch).await?;
        let snap_key = root_key.derive_subkey("encollab-v1-snapshot");
        let aad = format!(
            "snapshot:{}:{}:{}",
            space_id.as_str_id(),
            rec.epoch,
            rec.up_to_seq
        );
        let _pt = aead_decrypt(&snap_key, aad.as_bytes(), &env)?;
        // Snapshots are a cache only. Authoritative state comes from replaying signed events.
        Ok(None)
    }

    /// Fetch, cryptographically verify (signature + Team SigChain write-role at epoch),
    /// decrypt, and apply all new events for `space_id` into local SQLite.
    /// Returns `(applied_count, rejected_count)`.
    pub async fn sync_space(&self, space_id: SpaceId) -> anyhow::Result<(usize, usize)> {
        let _writer = self.event_writer(space_id).await;
        if let SpaceId::Team(tid) = space_id {
            self.refresh_team(&tid).await?;
        }

        let cursor = self.db.get_sync_cursor(&space_id)?;
        // Snapshots do not advance the verified cursor. Replay only missing events.
        let result = self.replay_locked(space_id, cursor, None).await?;
        if result.1 == 0 { self.drain_locked(space_id).await?; }
        Ok(result)
    }

    // HTTP recovery is serialized with live commits and local appends.
    // Pin the requested boundary, never a later racing head.
    async fn replay_locked(
        &self,
        space_id: SpaceId,
        mut cursor: u64,
        through: Option<u64>,
    ) -> anyhow::Result<(usize, usize)> {
        let mut applied = 0;
        let mut rejected = 0;
        loop {
            let limit = through.map_or(200, |end| (end - cursor).min(200) as u32);
            let resp: FetchEventsResponse = self.transport.post_cbor(
                "/v1/sync/fetch",
                &FetchEventsRequest { space_id, after_seq: cursor, limit, accept_erased: true },
            ).await?;
            self.check_event_log_head(&space_id, resp.head_seq, &resp.head_event_hash, false)?;
            anyhow::ensure!(resp.head_seq >= through.unwrap_or(cursor), "event log behind requested sequence");
            anyhow::ensure!(!resp.events.is_empty() || cursor == resp.head_seq, "incomplete event page");
            self.verify_erasures(space_id, &resp).await?;
            let mut last_hash = None;
            for ev in resp.events {
                if ev.seq == resp.head_seq {
                    anyhow::ensure!(ev.event_hash == resp.head_event_hash, "event log head mismatch");
                }
                last_hash = Some(ev.event_hash);
                anyhow::ensure!(
                    ev.header.space_id == space_id && cursor.checked_add(1) == Some(ev.seq)
                        && ev.seq <= through.unwrap_or(resp.head_seq),
                    "noncontiguous event page after {cursor}"
                );
                let erased = ev.envelope.ciphertext.is_empty();
                match self.apply_checked(&ev, false, erased).await {
                    Err(e) if erased => return Err(e),
                    Ok((true, _)) => applied += 1,
                    Ok((false, _)) => {}
                    // Storage failures are retryable. Never skip an event whose
                    // local transaction rolled back, or label it an invalid signature.
                    Err(e) if e.is::<rusqlite::Error>() || e.is::<crate::transport::TransportError>() => return Err(e),
                    Err(e) => {
                        rejected += 1;
                        self.db.record_security_alert(
                            &space_id.as_str_id(),
                            &format!("Rejected invalid/unauthorized event seq={}: {}", ev.seq, e),
                        )?;
                    }
                }
                cursor = ev.seq;
            }
            self.db.set_sync_cursor(&space_id, cursor)?;
            if through == Some(cursor) {
                if let Some(hash) = last_hash {
                    self.check_event_log_head(&space_id, cursor, &hash, true)?;
                }
                break;
            }
            if cursor == resp.head_seq {
                // Pin only a head we actually reached, never a later racing append.
                self.check_event_log_head(&space_id, cursor, &resp.head_event_hash, true)?;
                if rejected == 0 {
                    self.db.conn.lock().unwrap().execute(
                        "DELETE FROM pending_appends WHERE space_id=?", [space_id.as_str_id()],
                    )?;
                }
                break;
            }
        }
        Ok((applied, rejected))
    }

    fn check_event_log_head(
        &self,
        space_id: &SpaceId,
        head_seq: u64,
        head_event_hash: &Hash32,
        pin: bool,
    ) -> anyhow::Result<()> {
        if let Some((pinned_seq, pinned_hash)) = self.db.get_event_log_head(space_id)? {
            if head_seq < pinned_seq {
                let msg = format!(
                    "EVENT LOG ROLLBACK: space {} shrank from seq {pinned_seq} to {head_seq}",
                    space_id.as_str_id()
                );
                let _ = self.db.record_security_alert(&space_id.as_str_id(), &msg);
                anyhow::bail!(msg);
            }
            if head_seq == pinned_seq && head_event_hash.to_hex() != pinned_hash {
                let msg = format!(
                    "EVENT LOG EQUIVOCATION: space {} head hash changed at seq {head_seq}",
                    space_id.as_str_id()
                );
                let _ = self.db.record_security_alert(&space_id.as_str_id(), &msg);
                anyhow::bail!(msg);
            }
        }
        if pin && head_seq > 0 {
            self.db
                .pin_event_log_head(space_id, head_seq, &head_event_hash.to_hex())?;
        }
        Ok(())
    }

    pub(crate) fn is_live(&self, space: SpaceId) -> bool {
        self.live_spaces.lock().unwrap().get(&space.as_str_id())
            .is_some_and(|s| s.connection.strong_count() > 0)
    }

    pub(crate) fn forget_live(&self, space: SpaceId) {
        self.live_spaces.lock().unwrap().remove(&space.as_str_id());
    }

    fn matches_team(&self, team: TeamId, seq: u64, hash: &str) -> bool {
        self.team_cache.read().unwrap().get(&team).is_some_and(|(st, _)|
            st.head_seq == seq && st.head_hash.to_hex() == hash)
    }

    pub(crate) async fn space_ready(&self, space: SpaceId, seq: u64, hash: String,
        team_head: Option<(u64, String)>, connection: &Arc<()>) -> anyhow::Result<()> {
        let _writer = self.event_writer(space).await;
        let cursor = self.db.get_sync_cursor(&space)?;
        if let SpaceId::Team(id) = space {
            let (n, h) = team_head.ok_or_else(|| anyhow::anyhow!("missing team checkpoint"))?;
            if !self.matches_team(id, n, &h) {
                self.refresh_team(&id).await?;
                anyhow::ensure!(self.matches_team(id, n, &h)
                    || self.current_team_link_seq(space) > n, "team checkpoint mismatch");
            }
        }
        let pinned = self.db.get_event_log_head(&space)?;
        // The checkpoint can race a local HTTP commit. Confirm apparent
        // rollbacks and gaps against the ordered log before trusting the stream.
        if seq != cursor || (cursor > 0 && pinned != Some((seq, hash))) {
            let (count, _) = self.replay_locked(space, cursor, None).await?;
            if count > 0 { self.notify_ui("event", &space.as_str_id()); }
        }
        let mut spaces = self.live_spaces.lock().unwrap();
        let slot = spaces.entry(space.as_str_id()).or_default();
        let weak = Arc::downgrade(connection);
        if !slot.connection.ptr_eq(&weak) {
            *slot = LiveSpace { connection:weak, refs:None };
        }
        Ok(())
    }

    fn predecessor_matches(&self, space: SpaceId, cursor: u64, previous: &str) -> anyhow::Result<bool> {
        let prior = self.db.get_event_log_head(&space)?;
        Ok(if cursor == 0 {
            previous == Hash32::ZERO.to_hex() && prior.is_none()
        } else {
            prior.as_ref().is_some_and(|(n,h)| *n == cursor && h == previous)
        })
    }

    pub(crate) async fn receive_committed(&self, ev: &SignedEncryptedEvent,
        previous: &str, team_hash: Option<&str>) -> anyhow::Result<(bool, Option<EventPayload>)> {
        let space = ev.header.space_id;
        let _writer = self.event_writer(space).await;
        let cursor = self.db.get_sync_cursor(&space)?;
        if ev.seq <= cursor {
            anyhow::ensure!(self.db.applied_at(space, ev.seq, &ev.event_hash)?,
                "conflicting event at sequence {}", ev.seq);
            return Ok((false, None));
        }
        let continuous = cursor.checked_add(1) == Some(ev.seq)
            && self.predecessor_matches(space, cursor, previous)?;
        if !continuous {
            // Never advance from the server-assigned sequence alone. Recover
            // through the normal log, including verified state for missed rows.
            if let SpaceId::Team(id) = space { self.refresh_team(&id).await?; }
            let (count, _) = self.replay_locked(space, cursor, None).await?;
            if count > 0 { self.notify_ui("event", &space.as_str_id()); }
            anyhow::ensure!(self.db.applied_at(space, ev.seq, &ev.event_hash)?,
                "live event disagrees with ordered log");
            return Ok((false, None));
        }
        if let SpaceId::Team(id) = space {
            let hash = team_hash.ok_or_else(|| anyhow::anyhow!("missing team head"))?;
            let n = ev.header.team_link_seq;
            if !self.matches_team(id, n, hash) {
                self.refresh_team(&id).await?;
                anyhow::ensure!(self.matches_team(id, n, hash), "team head mismatch");
            }
        }
        self.check_event_log_head(&space, ev.seq, &ev.event_hash, false)?;
        anyhow::ensure!(!self.db.has_applied_event(&ev.event_hash)?, "event replay at new sequence");
        self.apply_verified_locked(ev, true).await
    }

    /// Core client-side security gate: verifies author's User SigChain device key AND
    /// author's Team SigChain `write`/`admin` role at `ev.header.epoch` BEFORE decrypting!
    pub async fn verify_and_apply_event(&self, ev: &SignedEncryptedEvent) -> anyhow::Result<bool> {
        Ok(self.verify_and_apply_event_with_payload(ev).await?.0)
    }

    pub async fn verify_and_apply_event_with_payload(
        &self,
        ev: &SignedEncryptedEvent,
    ) -> anyhow::Result<(bool, Option<EventPayload>)> {
        let space_id = ev.header.space_id;
        let _writer = self.event_writer(space_id).await;
        if self.db.has_applied_event(&ev.event_hash)? {
            return Ok((false, None));
        }
        let cursor = self.db.get_sync_cursor(&space_id)?;
        if ev.seq > cursor.saturating_add(1) {
            self.replay_locked(space_id, cursor, Some(ev.seq - 1)).await?;
        }
        if let SpaceId::Team(id) = space_id { self.refresh_team(&id).await?; }
        self.apply_verified_locked(ev, false).await
    }

    async fn apply_verified_locked(
        &self,
        ev: &SignedEncryptedEvent,
        live: bool,
    ) -> anyhow::Result<(bool, Option<EventPayload>)> {
        self.apply_checked(ev,live,false).await
    }

    async fn apply_checked(&self, ev:&SignedEncryptedEvent, live:bool, erased:bool)
        -> anyhow::Result<(bool, Option<EventPayload>)> {
        let space_id = ev.header.space_id;
        let author_uid = ev.header.author_user_id;
        let author_did = ev.header.author_device_id;

        if hlc_too_far_ahead(&ev.header.hlc, chrono::Utc::now().timestamp_millis()) {
            anyhow::bail!("event HLC is too far in the future");
        }
        if self.db.has_applied_event(&ev.event_hash)? {
            anyhow::ensure!(self.db.applied_at(space_id, ev.seq, &ev.event_hash)?, "event moved in log");
            return Ok((false, None));
        }
        if let SpaceId::Team(tid) = space_id {
            if !live && (self.current_team_link_seq(space_id) == 0
                || ev.header.team_link_seq > self.current_team_link_seq(space_id)) {
                self.refresh_team(&tid).await?;
            }
        }

        // 1. Resolve and verify author's User SigChain (re-fetch if device not yet cached)
        let mut author_sign_pk = {
            let uc = self.user_cache.read().unwrap();
            uc.get(&author_uid)
                .and_then(|u| u.device_sign_key(&author_did))
                .cloned()
        };
        if author_sign_pk.is_none() {
            self.fetch_and_verify_user(&author_uid).await?;
            author_sign_pk = {
                let uc = self.user_cache.read().unwrap();
                uc.get(&author_uid)
                    .and_then(|u| u.device_sign_key(&author_did))
                    .cloned()
            };
        }
        let author_sign_pk = author_sign_pk.ok_or_else(|| {
            anyhow::anyhow!("author device {} not active in user sigchain", author_did)
        })?;

        // 2. Verify write authorization for space at epoch
        match space_id {
            SpaceId::Personal(owner) => {
                if owner != author_uid {
                    anyhow::bail!("unauthorized author for personal space");
                }
            }
            SpaceId::Team(tid) => {
                let pinned_head = self.db.get_event_log_head(&space_id)?;
                let is_new_after_pin = match pinned_head {
                    Some((pinned_seq, _)) => ev.seq == 0 || ev.seq > pinned_seq,
                    None => false,
                };
                let (can_write, current_seq, current_epoch) = {
                    let tc = self.team_cache.read().unwrap();
                    match tc.get(&tid) {
                        Some((st, _)) => (
                            st.authorize_write_at(
                                &author_uid,
                                ev.header.epoch,
                                ev.header.team_link_seq,
                            ),
                            st.head_seq,
                            st.current_ptk_gen,
                        ),
                        None => (false, 0, 0),
                    }
                };
                if ev.header.team_link_seq == 0 {
                    if is_new_after_pin {
                        anyhow::bail!("legacy team event rejected after event-log head was pinned");
                    }
                } else if is_new_after_pin
                    && (ev.header.team_link_seq != current_seq || ev.header.epoch != current_epoch)
                {
                    anyhow::bail!(
                        "new team event must use the current Team SigChain head and epoch"
                    );
                }
                if !can_write {
                    anyhow::bail!(
                        "author {} lacks write/admin role in team {} at team seq {}",
                        author_uid,
                        tid,
                        ev.header.team_link_seq
                    );
                }
            }
        }

        // 3. Verify PQ-hybrid signature + AAD + decrypt payload
        let payload = if erased {
            ev.verify_header(&author_sign_pk)?;
            EventPayload::Erased
        } else {
            let epoch_key = self.get_space_key_for_epoch(space_id, ev.header.epoch).await?;
            ev.verify_and_decrypt(&author_sign_pk, &epoch_key)?
        };

        // 4. Advance local HLC & apply deterministically to local SQLite
        {
            let mut hlc_guard = self.hlc_last.lock().unwrap();
            *hlc_guard = Some(HlcTimestamp::observe(
                *hlc_guard,
                ev.header.hlc,
                &self.device.device_id(),
            ));
        }

        let applied = self.db.apply_event(
            &space_id,
            ev.seq,
            ev.header.epoch,
            ev.header.hlc,
            &author_uid,
            &ev.event_hash,
            &payload,
            &author_did.encode(),
            ev.header.author_seq,
            live,
            None,
        )?;
        if applied && !live && matches!(&payload, EventPayload::ChannelNotifications { .. }) {
            self.push_projection(space_id, &payload, author_uid, ev.header.hlc.wall_ms);
        }
        if applied && !live && matches!(&payload, EventPayload::ContactsAccepted { .. }) {
            self.notify_ui("contacts_changed", &space_id.as_str_id());
        }
        Ok((applied, Some(payload)))
    }

    /// Verify an inbound ephemeral frame: signature, current write role, and current epoch.
    pub async fn accept_ephemeral_broadcast(
        &self,
        team_id: TeamId,
        epoch: u32,
        sender_user_id: UserId,
        sender_device_id: DeviceId,
        envelope: &EncryptedEnvelope,
        signature: &HybridSignature,
    ) -> anyhow::Result<()> {
        self.refresh_team(&team_id).await?;
        let user_st = self.fetch_and_verify_user(&sender_user_id).await?;
        self.check_ephemeral(team_id, epoch, sender_user_id, sender_device_id, envelope, signature, &user_st)
    }

    pub(crate) async fn accept_ephemeral_at(&self, team: &(u64, String), sender_hash: &str,
        id: TeamId, epoch: u32, sender: UserId, device: DeviceId, envelope: &EncryptedEnvelope,
        signature: &HybridSignature) -> anyhow::Result<()> {
        if !self.matches_team(id, team.0, &team.1) { self.refresh_team(&id).await?; }
        anyhow::ensure!(self.matches_team(id, team.0, &team.1), "stale room membership");
        let cached = self.user_cache.read().unwrap().get(&sender)
            .filter(|u| u.head_hash.to_hex() == sender_hash).cloned();
        let user = match cached {
            Some(u) => u,
            None => self.fetch_and_verify_user(&sender).await?,
        };
        anyhow::ensure!(user.head_hash.to_hex() == sender_hash, "stale room sender");
        self.check_ephemeral(id, epoch, sender, device, envelope, signature, &user)
    }

    fn check_ephemeral(&self, team_id: TeamId, epoch: u32, sender_user_id: UserId,
        sender_device_id: DeviceId, envelope: &EncryptedEnvelope, signature: &HybridSignature,
        user_st: &VerifiedUserState) -> anyhow::Result<()> {
        let pk = user_st
            .device_sign_key(&sender_device_id)
            .ok_or_else(|| anyhow::anyhow!("ephemeral sender device not active"))?;
        let env_cbor = to_cbor(envelope)?;
        pk.verify(EPHEMERAL_SIG_DOMAIN, &env_cbor, signature)?;
        let (can_write, current_epoch) = {
            let tc = self.team_cache.read().unwrap();
            match tc.get(&team_id) {
                Some((st, _)) => (
                    st.can_user_write_at_seq(&sender_user_id, st.head_seq),
                    st.current_ptk_gen,
                ),
                None => (false, 0),
            }
        };
        if !can_write {
            anyhow::bail!("ephemeral sender lacks write/admin role at the current team head");
        }
        if epoch != current_epoch {
            anyhow::bail!("ephemeral frame epoch does not match the current PTK generation");
        }
        Ok(())
    }

    // ========================================================================
    // Contacts & Sealed Inbox
    // ========================================================================

    /// Publish local acceptances once, including those saved before contact sync existed.
    pub async fn sync_accepted_contacts(&self) -> anyhow::Result<()> {
        let owner = self.user_id();
        let space = SpaceId::Personal(owner);
        let _writer = self.event_writer(space).await;
        self.reconcile_pending(space).await?;
        let contacts = self.db.accepted_contacts(owner, true)?;
        for batch in contacts.chunks(128) {
            self.publish_locked(space, EventPayload::ContactsAccepted {
                contacts: batch.to_vec(),
            }).await?;
        }
        Ok(())
    }

    pub async fn send_contact_request(
        &self,
        recipient_user_id: UserId,
        note: &str,
        is_acceptance: bool,
        calendar_invite: Option<CalendarInviteDetails>,
    ) -> anyhow::Result<u64> {
        let recip_state = self.fetch_and_verify_user(&recipient_user_id).await?;
        let recip_puk = recip_state
            .current_puk_kem_pub()
            .ok_or_else(|| anyhow::anyhow!("recipient missing PUK"))?;

        let ts = Utc::now().timestamp_millis();
        let display_name = self.display_name();
        let sign_input = format!(
            "{}:{}:{}:{}:{}:{}",
            self.user_id(),
            self.device_id(),
            display_name,
            note,
            ts,
            is_acceptance
        );
        let signature = self
            .device
            .sign
            .sign(CONTACT_SIG_DOMAIN, sign_input.as_bytes())?;

        let body = SealedContactRequestBody {
            sender_user_id: self.user_id(),
            sender_device_id: self.device_id(),
            display_name,
            note: note.to_string(),
            timestamp_ms: ts,
            is_acceptance,
            calendar_invite,
            signature,
        };
        let pt = to_cbor(&body)?;
        let aad = format!("inbox:{}", recipient_user_id);
        let sealed = seal_box(recip_puk, aad.as_bytes(), &pt)?;

        let msg_id: u64 = self
            .transport
            .post_cbor(
                "/v1/inbox/send",
                &InboxSendRequest {
                    recipient_user_id,
                    sealed,
                },
            )
            .await?;
        Ok(msg_id)
    }

    pub async fn pull_inbox(&self) -> anyhow::Result<Vec<SealedContactRequestBody>> {
        let msgs: Vec<InboxMessage> = self.transport.get_cbor("/v1/inbox/pull").await?;
        let my_uid = self.user_id();
        let aad = format!("inbox:{}", my_uid);
        let puks = self.ks.read().unwrap().puks.clone();

        let mut decrypted = Vec::new();
        for msg in msgs {
            // Try opening with any PUK generation we hold
            let mut opened_opt = None;
            for puk in puks.values().rev() {
                if let Ok(kem) = puk.kem_keypair() {
                    if let Ok(pt) = open_box(&kem, aad.as_bytes(), &msg.sealed) {
                        opened_opt = Some(pt);
                        break;
                    }
                }
            }
            if let Some(pt) = opened_opt {
                if let Ok(body) = from_cbor::<SealedContactRequestBody>(&pt) {
                    // Verify sender signature against their User SigChain
                    if let Ok(sender_state) = self.fetch_and_verify_user(&body.sender_user_id).await
                    {
                        if let Some(pk) = sender_state.device_sign_key(&body.sender_device_id) {
                            let sign_input = format!(
                                "{}:{}:{}:{}:{}:{}",
                                body.sender_user_id,
                                body.sender_device_id,
                                body.display_name,
                                body.note,
                                body.timestamp_ms,
                                body.is_acceptance
                            );
                            if pk
                                .verify(CONTACT_SIG_DOMAIN, sign_input.as_bytes(), &body.signature)
                                .is_ok()
                            {
                                self.db.upsert_contact(
                                    &body.sender_user_id,
                                    &body.display_name,
                                    body.is_acceptance,
                                    &body.note,
                                )?;
                                if body.is_acceptance {
                                    self.sync_accepted_contacts().await?;
                                }
                                decrypted.push(body);
                            }
                        }
                    }
                }
            }
            let _ = self
                .transport
                .post_cbor_empty(&format!("/v1/inbox/ack/{}", msg.msg_id), &())
                .await;
        }
        Ok(decrypted)
    }

    // ========================================================================
    // Chat (Persistent & Ephemeral)
    // ========================================================================

    pub async fn send_chat_message(
        &self,
        space_id: SpaceId,
        channel_id: &str,
        body_md: &str,
        reply_to: Option<String>,
        calendar_invite: Option<CalendarInviteDetails>,
    ) -> anyhow::Result<String> {
        let message_id = uuid::Uuid::new_v4().to_string();
        self.publish_event(
            space_id,
            EventPayload::ChatMessage {
                channel_id: channel_id.to_string(),
                message_id: message_id.clone(),
                body_md: body_md.to_string(),
                reply_to,
                calendar_invite,
            },
        )
        .await?;
        Ok(message_id)
    }

    pub async fn send_thread_reply(
        &self,
        space_id: SpaceId,
        channel_id: &str,
        parent_message_id: &str,
        body_md: &str,
        also_send_to_channel: bool,
    ) -> anyhow::Result<String> {
        let message_id = uuid::Uuid::new_v4().to_string();
        self.publish_event(
            space_id,
            EventPayload::ChatThreadReply {
                channel_id: channel_id.to_string(),
                message_id: message_id.clone(),
                parent_message_id: parent_message_id.to_string(),
                body_md: body_md.to_string(),
                also_send_to_channel,
            },
        )
        .await?;
        Ok(message_id)
    }

    pub async fn edit_chat_message(
        &self,
        space_id: SpaceId,
        channel_id: &str,
        message_id: &str,
        new_body_md: &str,
    ) -> anyhow::Result<()> {
        self.publish_event(
            space_id,
            EventPayload::ChatMessageEdit {
                channel_id: channel_id.to_string(),
                message_id: message_id.to_string(),
                new_body_md: new_body_md.to_string(),
            },
        )
        .await?;
        Ok(())
    }

    pub async fn delete_chat_message(
        &self,
        space_id: SpaceId,
        channel_id: &str,
        message_id: &str,
    ) -> anyhow::Result<()> {
        self.publish_event(
            space_id,
            EventPayload::ChatMessageDelete {
                channel_id: channel_id.to_string(),
                message_id: message_id.to_string(),
            },
        )
        .await?;
        Ok(())
    }

    pub async fn react_chat_message(
        &self,
        space_id: SpaceId,
        channel_id: &str,
        message_id: &str,
        emoji: &str,
        added: bool,
    ) -> anyhow::Result<()> {
        self.publish_event(
            space_id,
            EventPayload::ChatReaction {
                channel_id: channel_id.to_string(),
                message_id: message_id.to_string(),
                emoji: emoji.to_string(),
                added,
            },
        )
        .await?;
        Ok(())
    }

    pub async fn pin_chat_message(
        &self,
        space_id: SpaceId,
        channel_id: &str,
        message_id: &str,
        pinned: bool,
    ) -> anyhow::Result<()> {
        self.publish_event(
            space_id,
            EventPayload::ChannelPin {
                channel_id: channel_id.to_string(),
                message_id: message_id.to_string(),
                pinned,
            },
        )
        .await?;
        Ok(())
    }

    pub fn encrypt_ephemeral_frame(
        &self,
        team_id: TeamId,
        room_name: &str,
        epoch: u32,
        ptk: &SymKey,
        plaintext_body: &str,
    ) -> anyhow::Result<(Hash32, EncryptedEnvelope, encollab_crypto::HybridSignature)> {
        let room_key =
            ptk.derive_subkey_with_salt("encollab-v1-ephemeral-room", room_name.as_bytes());
        let room_hash = Hash32::hash_domain("encollab-v1-room-hash", room_key.as_bytes());
        let aad = format!("eph:{}:{}:{}", team_id, room_hash, epoch);
        let env = aead_encrypt(&room_key, aad.as_bytes(), plaintext_body.as_bytes())?;
        let env_cbor = to_cbor(&env)?;
        let sig = self.device.sign.sign(EPHEMERAL_SIG_DOMAIN, &env_cbor)?;
        Ok((room_hash, env, sig))
    }

    pub fn record_ephemeral_in_ram(&self, msg: EphemeralMessageView) {
        let tid = match TeamId::decode(&msg.team_id) {
            Ok(t) => t,
            Err(_) => return,
        };
        let tid_str = msg.team_id.clone();
        let notify = msg.sender_user_id != self.user_id().encode() && msg.sender_user_id != "reminder"
            && self.channel_alert(SpaceId::Team(tid), &msg.room_name, &msg.body, None, false);
        let data = serde_json::json!({
            "type":"ephemeral", "row":msg, "channel_id":msg.room_name,
            "author_id":msg.sender_user_id, "timestamp_ms":msg.timestamp_ms,
            "snippet":msg.body.chars().take(140).collect::<String>(), "is_ephemeral":true,
        });
        let mut buf = self.ephemeral_buf.lock().unwrap();
        let q = buf.entry((tid, msg.room_name.clone())).or_default();
        q.push_back(msg);
        while q.len() > 200 {
            q.pop_front();
        }
        drop(buf);
        self.notify_ui_payload(if notify { "chat_message" } else { "space_change" },
            &tid_str, Some(data.to_string()));
    }

    pub async fn create_channel(
        &self,
        space_id: SpaceId,
        channel_id: &str,
        name: &str,
        topic: &str,
    ) -> anyhow::Result<()> {
        self.publish_event(
            space_id,
            EventPayload::ChannelCreate {
                channel_id: channel_id.to_string(),
                name: name.to_string(),
                topic: topic.to_string(),
            },
        )
        .await?;
        Ok(())
    }

    pub fn list_ephemeral_in_ram(
        &self,
        team_id: TeamId,
        room_name: &str,
    ) -> Vec<EphemeralMessageView> {
        self.ephemeral_buf
            .lock()
            .unwrap()
            .get(&(team_id, room_name.to_string()))
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn wipe_ephemeral_room(&self, team_id: TeamId, room_name: &str) {
        self.ephemeral_buf
            .lock()
            .unwrap()
            .remove(&(team_id, room_name.to_string()));
    }

    // ========================================================================
    // Task Tracker (CRDT Description + LWW Fields + FTS5)
    // ========================================================================

    pub async fn create_issue(
        &self,
        team_id: TeamId,
        title: &str,
        status: &str,
        priority: &str,
        assignee_id: Option<UserId>,
        description_md: &str,
        tags: Vec<String>,
        custom_fields: Vec<(String, String)>,
    ) -> anyhow::Result<(String, String)> {
        self.create_issue_in_space(
            SpaceId::Team(team_id),
            title,
            status,
            priority,
            assignee_id,
            description_md,
            tags,
            custom_fields,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_issue_in_space(
        &self,
        space: SpaceId,
        title: &str,
        status: &str,
        priority: &str,
        assignee_id: Option<UserId>,
        description_md: &str,
        tags: Vec<String>,
        custom_fields: Vec<(String, String)>,
    ) -> anyhow::Result<(String, String)> {
        let (prefix, issue_num) = match space {
            SpaceId::Team(team_id) => {
                let seq_resp = self
                    .transport
                    .post_cbor::<_,AllocateIssueSeqResponse>("/v1/sync/issue_seq", &AllocateIssueSeqRequest { team_id })
                    .await.map_err(anyhow::Error::from);
                let pfx = self
                    .db
                    .get_workspace(&space)?
                    .map(|w| w.issue_prefix)
                    .filter(|p| !p.is_empty())
                    .unwrap_or_else(|| "TASK".into());
                (pfx, match seq_resp {
                    Ok(resp) => resp.issue_number,
                    // Keep a stable numeric key for offline cross-references.
                    Err(e) if unavailable(&e) => (1u64 << 52) | (OsRng.next_u64() >> 12),
                    Err(e) => return Err(e),
                })
            }
            SpaceId::Personal(_) => {
                let next = (self.db.list_issues(&space)?.len() as u64) + 1;
                ("ME".to_string(), next)
            }
        };
        let issue_key = format!("{}-{}", prefix, issue_num);
        let issue_id = uuid::Uuid::new_v4().to_string();

        self.publish_event(
            space,
            EventPayload::IssueCreate {
                issue_id: issue_id.clone(),
                issue_key: issue_key.clone(),
                title: title.to_string(),
                status: status.to_string(),
                priority: priority.to_string(),
                reporter_id: self.user_id(),
                assignee_id,
                initial_description_md: description_md.to_string(),
                tags,
                custom_fields,
            },
        )
        .await?;
        Ok((issue_id, issue_key))
    }

    pub async fn update_issue_field(
        &self,
        team_id: TeamId,
        issue_id: &str,
        field: IssueScalarField,
    ) -> anyhow::Result<()> {
        self.update_issue_field_in_space(SpaceId::Team(team_id), issue_id, field)
            .await
    }

    pub async fn update_issue_field_in_space(
        &self,
        space: SpaceId,
        issue_id: &str,
        field: IssueScalarField,
    ) -> anyhow::Result<()> {
        self.publish_event(
            space,
            EventPayload::IssueSetField {
                issue_id: issue_id.to_string(),
                field,
            },
        )
        .await?;
        Ok(())
    }

    pub async fn delete_issue_in_space(
        &self,
        space: SpaceId,
        issue_id: &str,
    ) -> anyhow::Result<()> {
        self.publish_event(
            space,
            EventPayload::IssueDelete {
                issue_id: issue_id.to_string(),
            },
        )
        .await?;
        Ok(())
    }

    pub async fn upsert_issue_view(
        &self,
        space: SpaceId,
        view_id: Option<String>,
        name: &str,
        filter: &serde_json::Value,
        list: &serde_json::Value,
    ) -> anyhow::Result<String> {
        anyhow::ensure!(matches!(space, SpaceId::Team(_)), "team issue views require a team space");
        let name = name.trim();
        anyhow::ensure!(!name.is_empty() && name.len() <= 80, "enter a view name");
        anyhow::ensure!(filter.is_object() && list.is_object(), "invalid issue view");
        let view_id = match view_id.filter(|id| !id.is_empty()) {
            Some(id) => id,
            None => self
                .db
                .issue_view_id_by_name(&space, name)?
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        };
        self.publish_event(
            space,
            EventPayload::IssueViewUpsert {
                view_id: view_id.clone(),
                name: name.to_string(),
                filter_json: serde_json::to_string(filter)?,
                list_json: serde_json::to_string(list)?,
            },
        )
        .await?;
        Ok(view_id)
    }

    pub async fn delete_issue_view(&self, space: SpaceId, view_id: &str) -> anyhow::Result<()> {
        anyhow::ensure!(matches!(space, SpaceId::Team(_)), "team issue views require a team space");
        self.publish_event(
            space,
            EventPayload::IssueViewDelete {
                view_id: view_id.to_string(),
            },
        )
        .await?;
        Ok(())
    }

    pub async fn set_issue_tag_in_space(
        &self,
        space: SpaceId,
        issue_id: &str,
        tag: &str,
        added: bool,
    ) -> anyhow::Result<()> {
        self.publish_event(
            space,
            EventPayload::IssueTagOp {
                issue_id: issue_id.to_string(),
                tag: tag.to_string(),
                added,
            },
        )
        .await?;
        Ok(())
    }

    pub async fn set_issue_custom_field_in_space(
        &self,
        space: SpaceId,
        issue_id: &str,
        key: &str,
        value: Option<String>,
    ) -> anyhow::Result<()> {
        self.publish_event(
            space,
            EventPayload::IssueCustomFieldSet {
                issue_id: issue_id.to_string(),
                key: key.to_string(),
                value,
            },
        )
        .await?;
        Ok(())
    }

    pub async fn add_issue_comment_in_space(
        &self,
        space: SpaceId,
        issue_id: &str,
        body_md: &str,
    ) -> anyhow::Result<String> {
        let comment_id = uuid::Uuid::new_v4().to_string();
        self.publish_event(
            space,
            EventPayload::IssueComment {
                issue_id: issue_id.to_string(),
                comment_id: comment_id.clone(),
                body_md: body_md.to_string(),
            },
        )
        .await?;
        Ok(comment_id)
    }

    pub async fn add_issue_link_in_space(
        &self,
        space: SpaceId,
        source_issue_id: &str,
        relation: IssueLinkRelation,
        target: IssueLinkTarget,
    ) -> anyhow::Result<String> {
        let link_id = uuid::Uuid::new_v4().to_string();
        self.publish_event(
            space,
            EventPayload::IssueLinkUpsert {
                link_id: link_id.clone(),
                source_issue_id: source_issue_id.to_string(),
                relation,
                target,
            },
        )
        .await?;
        Ok(link_id)
    }

    pub async fn remove_issue_link_in_space(
        &self,
        space: SpaceId,
        link_id: &str,
    ) -> anyhow::Result<()> {
        self.publish_event(
            space,
            EventPayload::IssueLinkRemove {
                link_id: link_id.to_string(),
            },
        )
        .await?;
        Ok(())
    }

    pub async fn replace_issue_description_crdt_in_space(
        &self,
        space: SpaceId,
        issue_id: &str,
        new_content: &str,
    ) -> anyhow::Result<()> {
        let cur_state = self
            .db
            .get_issue_crdt_state(&space, issue_id)?
            .unwrap_or_default();
        let doc = Doc::new();
        let text = doc.get_or_insert_text("content");
        if !cur_state.is_empty() {
            let mut txn = doc.transact_mut();
            let u = Update::decode_v1(&cur_state)
                .map_err(|e| anyhow::anyhow!("decode yrs state: {e}"))?;
            txn.apply_update(u)
                .map_err(|e| anyhow::anyhow!("apply yrs state: {e}"))?;
        }
        let sv_before = doc.transact().state_vector();
        {
            let mut txn = doc.transact_mut();
            let old = text.get_string(&txn);
            if !cur_state.is_empty() && old == new_content { return Ok(()); }
            let (start, end, until) = changed_span(&old, new_content);
            let pos = u32::try_from(start)?;
            if end > start {
                text.remove_range(&mut txn, pos, u32::try_from(end - start)?);
            }
            if until > start {
                text.insert(&mut txn, pos, &new_content[start..until]);
            }
        }
        let delta = doc.transact().encode_state_as_update_v1(&sv_before);
        self.publish_event(
            space,
            EventPayload::IssueDescriptionCrdt {
                issue_id: issue_id.to_string(),
                yrs_update: delta,
            },
        )
        .await?;
        Ok(())
    }

    pub async fn delete_calendar_event(
        &self,
        space_id: SpaceId,
        event_id: &str,
    ) -> anyhow::Result<()> {
        self.publish_event(
            space_id,
            EventPayload::CalendarEventDelete {
                event_id: event_id.to_string(),
            },
        )
        .await?;
        Ok(())
    }

    pub async fn delete_file(&self, space_id: SpaceId, path: &str) -> anyhow::Result<()> {
        self.publish_event(
            space_id,
            EventPayload::FileDelete {
                path: path.to_string(),
            },
        )
        .await?;
        Ok(())
    }

    pub async fn replace_live_doc_crdt(
        &self,
        space_id: SpaceId,
        doc_path: &str,
        new_content: &str,
    ) -> anyhow::Result<()> {
        let cur_state = self
            .db
            .get_live_doc(&space_id, doc_path)?
            .map(|(s, _)| s)
            .unwrap_or_default();
        let doc = Doc::new();
        let text = doc.get_or_insert_text("content");
        if !cur_state.is_empty() {
            let mut txn = doc.transact_mut();
            let u = Update::decode_v1(&cur_state)
                .map_err(|e| anyhow::anyhow!("decode live doc: {e}"))?;
            txn.apply_update(u)
                .map_err(|e| anyhow::anyhow!("apply live doc: {e}"))?;
        }
        let sv_before = doc.transact().state_vector();
        {
            let mut txn = doc.transact_mut();
            let old = text.get_string(&txn);
            if !cur_state.is_empty() && old == new_content { return Ok(()); }
            let (start, end, until) = changed_span(&old, new_content);
            let pos = u32::try_from(start)?;
            if end > start {
                text.remove_range(&mut txn, pos, u32::try_from(end - start)?);
            }
            if until > start {
                text.insert(&mut txn, pos, &new_content[start..until]);
            }
        }
        let delta = doc.transact().encode_state_as_update_v1(&sv_before);
        self.publish_event(
            space_id,
            EventPayload::LiveDocCrdtUpdate {
                doc_path: doc_path.to_string(),
                yrs_update: delta,
            },
        )
        .await?;
        Ok(())
    }

    pub async fn set_issue_tag(
        &self,
        team_id: TeamId,
        issue_id: &str,
        tag: &str,
        added: bool,
    ) -> anyhow::Result<()> {
        self.publish_event(
            SpaceId::Team(team_id),
            EventPayload::IssueTagOp {
                issue_id: issue_id.to_string(),
                tag: tag.to_string(),
                added,
            },
        )
        .await?;
        Ok(())
    }

    pub async fn set_issue_custom_field(
        &self,
        team_id: TeamId,
        issue_id: &str,
        key: &str,
        value: Option<String>,
    ) -> anyhow::Result<()> {
        self.publish_event(
            SpaceId::Team(team_id),
            EventPayload::IssueCustomFieldSet {
                issue_id: issue_id.to_string(),
                key: key.to_string(),
                value,
            },
        )
        .await?;
        Ok(())
    }

    /// Apply a collaborative CRDT edit to an issue description (appending or inserting at offset).
    pub async fn edit_issue_description_crdt(
        &self,
        team_id: TeamId,
        issue_id: &str,
        insert_pos: u32,
        insert_text: &str,
    ) -> anyhow::Result<()> {
        let space = SpaceId::Team(team_id);
        let cur_state = self
            .db
            .get_issue_crdt_state(&space, issue_id)?
            .unwrap_or_default();
        let doc = Doc::new();
        let text = doc.get_or_insert_text("content");
        if !cur_state.is_empty() {
            let mut txn = doc.transact_mut();
            let u = Update::decode_v1(&cur_state)
                .map_err(|e| anyhow::anyhow!("decode yrs state: {e}"))?;
            txn.apply_update(u)
                .map_err(|e| anyhow::anyhow!("apply yrs update: {e}"))?;
        }
        let sv_before = doc.transact().state_vector();
        {
            let mut txn = doc.transact_mut();
            let clamped = insert_pos.min(text.len(&txn));
            text.insert(&mut txn, clamped, insert_text);
        }
        let delta = doc.transact().encode_state_as_update_v1(&sv_before);
        self.publish_event(
            space,
            EventPayload::IssueDescriptionCrdt {
                issue_id: issue_id.to_string(),
                yrs_update: delta,
            },
        )
        .await?;
        Ok(())
    }

    // ========================================================================
    // Calendar & Calendar Invites
    // ========================================================================

    #[allow(clippy::too_many_arguments)]
    pub async fn upsert_calendar_event(
        &self,
        space_id: SpaceId,
        event_id: Option<String>,
        invite_uid: Option<String>,
        title: &str,
        start_ms: i64,
        end_ms: i64,
        timezone: &str,
        rrule: Option<String>,
        reminder_minutes: i32,
        location: &str,
        description: &str,
    ) -> anyhow::Result<String> {
        let eid = event_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        self.publish_event(
            space_id,
            EventPayload::CalendarEventUpsert {
                event_id: eid.clone(),
                invite_uid,
                title: title.to_string(),
                start_ms,
                end_ms,
                timezone: timezone.to_string(),
                rrule,
                reminder_minutes: crate::reminders::normalize_reminder_minutes(reminder_minutes),
                location: location.to_string(),
                description: description.to_string(),
                organizer_id: self.user_id(),
            },
        )
        .await?;
        Ok(eid)
    }

    pub fn spawn_reminder_loop<F>(&self, still_active: F)
    where
        F: Fn() -> bool + Send + 'static,
    {
        let engine = self.clone();
        tokio::spawn(async move {
            let mut maintenance: Option<tokio::task::JoinHandle<()>> = None;
            let mut next_maintenance = Instant::now();
            let mut retry: Option<tokio::task::JoinHandle<()>> = None;
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(5));
            loop {
                tick.tick().await;
                if !still_active() {
                    if let Some(task) = retry {
                        task.abort();
                    }
                    if let Some(task) = maintenance {
                        task.abort();
                    }
                    break;
                }
                if Instant::now() >= next_maintenance
                    && maintenance.as_ref().is_none_or(|t| t.is_finished())
                {
                    next_maintenance = Instant::now() + Duration::from_secs(3600);
                    let client = engine.clone();
                    maintenance = Some(tokio::spawn(async move {
                        if let Err(e) = client.maintain_storage().await {
                            tracing::warn!("local storage maintenance: {e}");
                        }
                    }));
                }
                if retry.as_ref().is_none_or(|task| task.is_finished()) {
                    let client = engine.clone();
                    retry = Some(tokio::spawn(async move {
                        match client.retry_outbox().await {
                            Ok(()) => client.outbox_attention.store(false, Ordering::Relaxed),
                            Err(e) if unavailable(&e) => tracing::debug!("outbox pending: {e}"),
                            Err(e) => {
                                client.outbox_attention.store(true, Ordering::Relaxed);
                                tracing::warn!("outbox needs attention: {e}");
                            }
                        }
                    }));
                }
                let now = chrono::Utc::now().timestamp_millis();
                match engine.db.claim_due_issues(&engine.user_id().encode(), now) {
                    Ok(rows) => for (space, id, key, deadline) in rows {
                        let payload = serde_json::json!({
                            "issue_id": id, "title": "Issue due", "body": format!("{key} is due"),
                            "occurrence_start_ms": deadline,
                        });
                        engine.notify_ui_payload("issue_due", &space, Some(payload.to_string()));
                    },
                    Err(e) => tracing::warn!("issue reminder check failed: {e}"),
                }
                if let Err(e) = engine.fire_due_calendar_reminders() {
                    tracing::warn!("calendar reminder check failed: {e}");
                }
            }
        });
    }

    pub fn fire_due_calendar_reminders(&self) -> anyhow::Result<usize> {
        let now = chrono::Utc::now().timestamp_millis();
        let events = self.db.reminder_candidates(now)?;
        let mut fired = 0;
        for due in crate::reminders::due_reminders(&events, now) {
            if self.db.reminder_already_fired(&due.fire_key)? {
                continue;
            }
            self.db.mark_reminder_fired(&due.fire_key, now)?;
            let body = crate::reminders::reminder_body(
                &due.title,
                due.reminder_minutes,
                due.occurrence_start_ms,
                now,
            );
            if encollab_crypto::TeamId::decode(&due.space_id).is_ok() {
                self.record_ephemeral_in_ram(EphemeralMessageView {
                    team_id: due.space_id.clone(),
                    room_name: "general".into(),
                    sender_user_id: "reminder".into(),
                    body: body.clone(),
                    timestamp_ms: now,
                });
            }
            let payload = serde_json::json!({
                "event_id": due.event_id,
                "title": due.title,
                "body": body,
                "occurrence_start_ms": due.occurrence_start_ms,
                "reminder_minutes": due.reminder_minutes,
                "is_ephemeral": true,
            });
            self.notify_ui_payload(
                "calendar_reminder",
                &due.space_id,
                Some(payload.to_string()),
            );
            fired += 1;
        }
        Ok(fired)
    }

    /// Accept (or tentative/decline) a CalendarInvite: auto-adds to personal calendar on Accept/Tentative
    /// and optionally sends an E2EE RSVP back to the source space.
    pub async fn respond_to_calendar_invite(
        &self,
        invite: &CalendarInviteDetails,
        status: RsvpStatus,
        notify_source: bool,
    ) -> anyhow::Result<()> {
        if matches!(status, RsvpStatus::Accepted | RsvpStatus::Tentative) {
            let personal = SpaceId::Personal(self.user_id());
            self.publish_event(
                personal,
                EventPayload::CalendarEventUpsert {
                    event_id: invite.invite_uid.clone(),
                    invite_uid: Some(invite.invite_uid.clone()),
                    title: invite.title.clone(),
                    start_ms: invite.start_ms,
                    end_ms: invite.end_ms,
                    timezone: invite.timezone.clone(),
                    rrule: invite.rrule.clone(),
                    reminder_minutes: invite.reminder_minutes,
                    location: invite.location.clone(),
                    description: invite.description.clone(),
                    organizer_id: invite.organizer_user_id,
                },
            )
            .await?;
        }
        if notify_source {
            let _ = self
                .publish_event(
                    invite.source_space_id,
                    EventPayload::CalendarRsvp {
                        event_id: invite.invite_uid.clone(),
                        invite_uid: Some(invite.invite_uid.clone()),
                        responder_id: self.user_id(),
                        status,
                    },
                )
                .await;
        }
        Ok(())
    }

    // ========================================================================
    // Chunked Encrypted Files & Live Collaborative Markdown Docs
    // ========================================================================

    async fn put_encrypted_file_chunk(
        &self,
        space_id: SpaceId,
        version_id: &str,
        fek: &SymKey,
        idx: usize,
        chunk: &[u8],
    ) -> anyhow::Result<FileChunkRef> {
        let chunk_aad = format!("chunk:{}:{}:{}", space_id.as_str_id(), version_id, idx);
        let env = aead_encrypt(fek, chunk_aad.as_bytes(), chunk)?;
        let ct = bytes::Bytes::from(env.ciphertext);
        let blob_hash = Hash32(*blake3::hash(&ct).as_bytes());
        let generation = self.file_cache_generation().await;
        let mut stage = self.has_chunks(version_id)? || self.queued_counter(space_id)? > 0;
        if !stage {
            if let Err(err) = self.transport.put_bytes(
                &format!("/v1/blob/{}/{}?file=true", space_id.as_str_id(), blob_hash.to_hex()), ct.clone()
            ).await {
                let e = anyhow::Error::from(err);
                if !unavailable(&e) { return Err(e); }
                stage = true;
            }
        }
        if stage {
            self.db.conn.lock().unwrap().execute("INSERT INTO outbox_chunks VALUES(?,?,?)",
                rusqlite::params![blob_hash.to_hex(),version_id,ct.as_ref()])?;
        }
        let ciphertext_len = ct.len() as u64;
        self.cache_file_chunk(generation, (space_id, blob_hash), ct)
            .await;
        Ok(FileChunkRef {
            blob_hash,
            ciphertext_len,
            plaintext_len: chunk.len() as u64,
            nonce: env.nonce,
        })
    }

    async fn begin_file_upload(
        &self,
        space_id: SpaceId,
        virtual_path: &str,
    ) -> anyhow::Result<(SymKey, String, EncryptedEnvelope)> {
        let (_epoch, space_key) = self.get_space_current_key(space_id).await?;
        let file_wrap_key = space_key.derive_subkey("encollab-v1-file-wrap");
        // Unique random FEK per file version (prevents cross-team/cross-epoch equality leakage)
        let fek = SymKey::random();
        let version_id = uuid::Uuid::new_v4().to_string();
        let fek_aad = format!(
            "fek:{}:{}:{}",
            space_id.as_str_id(),
            virtual_path,
            version_id
        );
        let wrapped_fek = aead_encrypt(&file_wrap_key, fek_aad.as_bytes(), fek.as_bytes())?;
        Ok((fek, version_id, wrapped_fek))
    }

    async fn finish_file_upload(
        &self,
        space_id: SpaceId,
        virtual_path: &str,
        mime_type: &str,
        version_id: String,
        parent_version_id: Option<String>,
        wrapped_fek: EncryptedEnvelope,
        chunks: Vec<FileChunkRef>,
        total_size: u64,
        is_live_doc: bool,
        live_doc_bytes: Option<&[u8]>,
    ) -> anyhow::Result<String> {
        self.publish_event(
            space_id,
            EventPayload::FileUpsert {
                path: virtual_path.to_string(),
                version_id: version_id.clone(),
                parent_version_id,
                mime_type: mime_type.to_string(),
                total_size,
                wrapped_fek,
                chunks,
                is_live_doc,
            },
        )
        .await?;

        if is_live_doc {
            if let Some(bytes) = live_doc_bytes {
                if let Ok(text_str) = std::str::from_utf8(bytes) {
                    let doc = Doc::new();
                    let text = doc.get_or_insert_text("content");
                    let update = {
                        let mut txn = doc.transact_mut();
                        text.insert(&mut txn, 0, text_str);
                        txn.encode_state_as_update_v1(&StateVector::default())
                    };
                    self.publish_event(
                        space_id,
                        EventPayload::LiveDocCrdtUpdate {
                            doc_path: virtual_path.to_string(),
                            yrs_update: update,
                        },
                    )
                    .await?;
                }
            }
        }

        Ok(version_id)
    }

    pub async fn upload_file(
        &self,
        space_id: SpaceId,
        virtual_path: &str,
        mime_type: &str,
        bytes: &[u8],
        parent_version_id: Option<String>,
        is_live_doc: bool,
    ) -> anyhow::Result<String> {
        let (fek, version_id, wrapped_fek) = self.begin_file_upload(space_id, virtual_path).await?;
        let _staging = outbox::Staging(self.db.clone(), version_id.clone());

        let chunks = if bytes.is_empty() {
            vec![
                self.put_encrypted_file_chunk(space_id, &version_id, &fek, 0, &[])
                    .await?,
            ]
        } else {
            let version = &version_id;
            let key = &fek;
            // Stream owned indices, not borrowed slices. All chunk borrows then
            // originate from the same outer bytes slice, which keeps the async
            // handler future Send without a higher-ranked closure lifetime.
            stream::iter(0..bytes.len().div_ceil(FILE_CHUNK_SIZE))
                .map(|idx| {
                    let start = idx * FILE_CHUNK_SIZE;
                    let end = (start + FILE_CHUNK_SIZE).min(bytes.len());
                    self.put_encrypted_file_chunk(space_id, version, key, idx, &bytes[start..end])
                })
                .buffered(FILE_CHUNKS_IN_FLIGHT)
                .try_collect::<Vec<_>>()
                .await?
        };

        self.finish_file_upload(
            space_id,
            virtual_path,
            mime_type,
            version_id,
            parent_version_id,
            wrapped_fek,
            chunks,
            bytes.len() as u64,
            is_live_doc,
            Some(bytes),
        )
        .await
    }

    /// Encrypt and upload a file as 1 MiB chunks while the plaintext stream is still arriving.
    pub async fn upload_file_from_stream<S, E>(
        &self,
        space_id: SpaceId,
        virtual_path: &str,
        mime_type: &str,
        stream: S,
        parent_version_id: Option<String>,
    ) -> anyhow::Result<String>
    where
        S: futures_util::Stream<Item = Result<bytes::Bytes, E>> + Unpin,
        E: std::fmt::Display,
    {
        let (fek, version_id, wrapped_fek) = self.begin_file_upload(space_id, virtual_path).await?;
        let _staging = outbox::Staging(self.db.clone(), version_id.clone());
        // Assemble chunks lazily and poll the upload futures concurrently with the
        // incoming stream. Buffered preserves chunk indices while bounding memory.
        let input = stream::try_unfold(
            (stream.fuse(), bytes::Bytes::new()),
            |(mut stream, mut remainder)| async move {
                let mut chunk = Vec::with_capacity(FILE_CHUNK_SIZE);
                while chunk.len() < FILE_CHUNK_SIZE {
                    if remainder.is_empty() {
                        match stream.next().await {
                            Some(item) => {
                                remainder = item
                                    .map_err(|e| anyhow::anyhow!("upload stream error: {e}"))?;
                            }
                            None => break,
                        }
                    }
                    let take = (FILE_CHUNK_SIZE - chunk.len()).min(remainder.len());
                    chunk.extend_from_slice(&remainder.split_to(take));
                }
                if chunk.is_empty() {
                    Ok::<_, anyhow::Error>(None)
                } else {
                    Ok(Some((chunk, (stream, remainder))))
                }
            },
        );
        let version = &version_id;
        let key = &fek;
        let mut chunks = input
            .enumerate()
            .map(|(idx, chunk)| async move {
                let chunk = chunk?;
                self.put_encrypted_file_chunk(space_id, version, key, idx, &chunk)
                    .await
            })
            .buffered(FILE_CHUNKS_IN_FLIGHT)
            .try_collect::<Vec<_>>()
            .await?;
        if chunks.is_empty() {
            chunks.push(
                self.put_encrypted_file_chunk(space_id, &version_id, &fek, 0, &[])
                    .await?,
            );
        }
        let total_size = chunks.iter().try_fold(0u64, |size, chunk| {
            size.checked_add(chunk.plaintext_len)
                .ok_or_else(|| anyhow::anyhow!("upload size overflow"))
        })?;

        self.finish_file_upload(
            space_id,
            virtual_path,
            mime_type,
            version_id,
            parent_version_id,
            wrapped_fek,
            chunks,
            total_size,
            false,
            None,
        )
        .await
    }

    // Keep synchronous filesystem operations and cache locking off async workers.
    async fn file_cache_generation(&self) -> Option<u64> {
        let cache = Arc::clone(&self.file_chunk_cache);
        tokio::task::spawn_blocking(move || cache.lock().unwrap().generation())
            .await
            .ok()
    }

    async fn cached_file_chunk(&self, key: ChunkKey) -> Option<Vec<u8>> {
        let cache = Arc::clone(&self.file_chunk_cache);
        tokio::task::spawn_blocking(move || FileChunkCache::read(&cache, key))
            .await
            .ok()
            .flatten()
    }

    async fn cache_file_chunk(&self, generation: Option<u64>, key: ChunkKey, ciphertext: bytes::Bytes) {
        let Some(generation) = generation else { return };
        let cache = Arc::clone(&self.file_chunk_cache);
        let _ = tokio::task::spawn_blocking(move || {
            FileChunkCache::write(&cache, generation, key, &ciphertext);
        })
        .await;
    }

    /// Drop previously cached ciphertext when the realtime server reports lost access.
    pub(crate) async fn invalidate_file_cache(&self, space_id: SpaceId) {
        if let SpaceId::Team(id) = space_id {
            self.team_cache.write().unwrap().remove(&id);
            if let Err(e) = self.db.conn.lock().unwrap().execute("DELETE FROM offline_keys WHERE team=?", [id.encode()]) {
                tracing::error!("failed to clear revoked team keys: {e}");
            }
        }
        let cache = Arc::clone(&self.file_chunk_cache);
        let _ = tokio::task::spawn_blocking(move || {
            cache.lock().unwrap().invalidate_space(space_id);
        })
        .await;
    }

    pub async fn download_file(
        &self,
        space_id: SpaceId,
        virtual_path: &str,
    ) -> anyhow::Result<(String, Vec<u8>)> {
        let (mime, size, mut chunks) = self.download_stream(space_id, virtual_path).await?;
        let mut out = Vec::new();
        out.try_reserve_exact(usize::try_from(size)?)?;
        while let Some(chunk) = chunks.try_next().await? {
            out.extend_from_slice(&chunk);
        }
        Ok((mime, out))
    }

    pub(crate) async fn download_stream(&self, space_id: SpaceId, virtual_path: &str)
        -> anyhow::Result<(String,u64,stream::BoxStream<'static,anyhow::Result<bytes::Bytes>>)> {
        let (rec, live_text) = self
            .db
            .file_for_download(&space_id, virtual_path)?
            .ok_or_else(|| anyhow::anyhow!("file not found: {virtual_path}"))?;
        let space_key = self.get_space_key_for_epoch(space_id, rec.epoch).await?;
        let file_wrap_key = space_key.derive_subkey("encollab-v1-file-wrap");
        let wrapped_fek: EncryptedEnvelope = from_cbor(&rec.wrapped_fek_cbor)?;
        let fek_aad = format!(
            "fek:{}:{}:{}",
            space_id.as_str_id(),
            rec.path,
            rec.version_id
        );
        // If conflict copy renamed path, fall back to original path? Wait: if conflict copy happened,
        // original path was used in fek_aad! Let's check stripped conflict suffix if needed.
        let fek_bytes = match aead_decrypt(&file_wrap_key, fek_aad.as_bytes(), &wrapped_fek) {
            Ok(b) => b,
            Err(_) => {
                let orig_path = rec.path.split(".conflict-").next().unwrap_or(&rec.path);
                let orig_aad = format!(
                    "fek:{}:{}:{}",
                    space_id.as_str_id(),
                    orig_path,
                    rec.version_id
                );
                aead_decrypt(&file_wrap_key, orig_aad.as_bytes(), &wrapped_fek)?
            }
        };
        let fek_arr: [u8; 32] = fek_bytes
            .try_into()
            .map_err(|_| anyhow::anyhow!("invalid FEK length"))?;
        let fek = SymKey::from_bytes(fek_arr);

        // Keep manifest access/key checks, but never re-download the original
        // chunks for a document whose signed edits have already been merged.
        if let Some(text) = live_text {
            return Ok((rec.mime_type, text.len() as u64,
                stream::once(async move { Ok(bytes::Bytes::from(text)) }).boxed()));
        }
        let chunks = decode_chunks_json(&rec.chunks_json)?;
        // A signed manifest supplies lengths as well as hashes. Bound per-chunk
        // network reads and check the total before allocating the result buffer.
        let total_size = chunks.iter().try_fold(0u64, |size, ch| {
            if ch.plaintext_len > FILE_CHUNK_SIZE as u64
                || ch.ciphertext_len != ch.plaintext_len + FILE_CHUNK_TAG_SIZE as u64
            {
                anyhow::bail!("invalid file chunk length");
            }
            size.checked_add(ch.plaintext_len)
                .ok_or_else(|| anyhow::anyhow!("download size overflow"))
        })?;
        if total_size != rec.total_size {
            anyhow::bail!("file manifest size mismatch");
        }
        let generation = self.file_cache_generation().await;
        let engine = self.clone();
        let version = Arc::new(rec.version_id);
        let key = Arc::new(fek);
        let results = stream::iter(chunks.into_iter().enumerate())
            .map(move |(idx, ch)| {
                let engine = engine.clone();
                let version = version.clone();
                let key = key.clone();
                async move {
                    let cache_key = (space_id, ch.blob_hash);
                    // The disk cache verifies the ciphertext hash before returning a hit.
                    let cached = match engine.cached_file_chunk(cache_key).await {
                        Some(bytes) => Some(bytes),
                        None => engine.staged_chunk(ch.blob_hash)?,
                    };
                    let (ct, cache_miss) = match cached {
                        Some(ct) => (ct, false),
                        None => {
                            let ct = engine
                                .transport
                                .get_bytes_limited(
                                    &format!(
                                        "/v1/blob/{}/{}",
                                        space_id.as_str_id(),
                                        ch.blob_hash.to_hex()
                                    ),
                                    FILE_CHUNK_SIZE + FILE_CHUNK_TAG_SIZE,
                                )
                                .await?;
                            // The signed manifest is authoritative; reject tampered bytes
                            // before they enter the shared cache.
                            let actual = Hash32(*blake3::hash(&ct).as_bytes());
                            if actual != ch.blob_hash {
                                anyhow::bail!("blob integrity mismatch for chunk {idx}");
                            }
                            (ct, true)
                        }
                    };
                    if ct.len() as u64 != ch.ciphertext_len {
                        anyhow::bail!("ciphertext length mismatch for chunk {idx}");
                    }
                    let chunk_aad = format!("chunk:{}:{}:{}", space_id.as_str_id(), version, idx);
                    let env = EncryptedEnvelope {
                        suite_version: encollab_crypto::SUITE_VERSION_V1,
                        nonce: ch.nonce,
                        ciphertext: ct,
                    };
                    let pt = aead_decrypt(&key, chunk_aad.as_bytes(), &env)?;
                    if pt.len() as u64 != ch.plaintext_len {
                        anyhow::bail!("plaintext length mismatch for chunk {idx}");
                    }
                    if cache_miss {
                        engine.cache_file_chunk(generation, cache_key, env.ciphertext.into())
                            .await;
                    }
                    Ok::<_, anyhow::Error>(bytes::Bytes::from(pt))
                }
            }).buffered(FILE_CHUNKS_IN_FLIGHT).boxed();
        Ok((rec.mime_type, total_size, results))
    }

    pub async fn edit_live_doc(
        &self,
        space_id: SpaceId,
        doc_path: &str,
        insert_pos: u32,
        delete_len: u32,
        insert_text: &str,
    ) -> anyhow::Result<String> {
        let cur_state = self
            .db
            .get_live_doc(&space_id, doc_path)?
            .map(|(s, _)| s)
            .unwrap_or_default();
        let doc = Doc::new();
        let text = doc.get_or_insert_text("content");
        if !cur_state.is_empty() {
            let mut txn = doc.transact_mut();
            let u = Update::decode_v1(&cur_state)
                .map_err(|e| anyhow::anyhow!("decode live doc yrs: {e}"))?;
            txn.apply_update(u)
                .map_err(|e| anyhow::anyhow!("apply live doc yrs: {e}"))?;
        }
        let sv_before = doc.transact().state_vector();
        {
            let mut txn = doc.transact_mut();
            let len = text.len(&txn);
            let pos = insert_pos.min(len);
            if delete_len > 0 && pos < len {
                text.remove_range(&mut txn, pos, delete_len.min(len - pos));
            }
            if !insert_text.is_empty() {
                text.insert(&mut txn, pos, insert_text);
            }
        }
        let delta = doc.transact().encode_state_as_update_v1(&sv_before);
        self.publish_event(
            space_id,
            EventPayload::LiveDocCrdtUpdate {
                doc_path: doc_path.to_string(),
                yrs_update: delta,
            },
        )
        .await?;
        let rendered = self
            .db
            .get_live_doc(&space_id, doc_path)?
            .map(|(_, r)| r)
            .unwrap_or_default();
        Ok(rendered)
    }

    // ========================================================================
    // Encrypted Git Repositories (CAS Refs + Encrypted Pack Blobs)
    // ========================================================================

    pub async fn create_git_repo(
        &self,
        team_id: TeamId,
        repo_name: &str,
        description: &str,
    ) -> anyhow::Result<String> {
        let space = SpaceId::Team(team_id);
        let _writer = self.event_writer(space).await;
        self.reconcile_pending(space).await?;
        let repo_name = repo_name.trim().trim_end_matches(".git");
        anyhow::ensure!(!repo_name.is_empty(), "empty repository name");
        if let Some(repo) = self.db.list_git_repos(&space)?.into_iter().find(|r| r.repo_name == repo_name) {
            return Ok(repo.repo_id);
        }
        let repo_id = uuid::Uuid::new_v4().to_string();
        self.publish_locked(
            space,
            EventPayload::GitRepoCreate {
                repo_id: repo_id.clone(),
                repo_name: repo_name.to_string(),
                description: description.to_string(),
                default_branch: "refs/heads/main".into(),
            },
        )
        .await?;
        Ok(repo_id)
    }

    pub async fn create_pull_request(
        &self,
        team_id: TeamId,
        repo_name: &str,
        title: &str,
        description_md: &str,
        source_branch: &str,
        target_branch: &str,
    ) -> anyhow::Result<(String, String)> {
        let seq_resp: AllocateIssueSeqResponse = self
            .transport
            .post_cbor("/v1/sync/pr_seq", &AllocateIssueSeqRequest { team_id })
            .await?;
        let pr_number = seq_resp.issue_number;
        let pr_key = format!("PR-{pr_number}");
        let pr_id = uuid::Uuid::new_v4().to_string();
        self.publish_event(
            SpaceId::Team(team_id),
            EventPayload::PullRequestCreate {
                pr_id: pr_id.clone(),
                pr_number,
                pr_key: pr_key.clone(),
                repo_name: repo_name.to_string(),
                title: title.to_string(),
                description_md: description_md.to_string(),
                source_branch: source_branch.to_string(),
                target_branch: target_branch.to_string(),
            },
        )
        .await?;
        Ok((pr_id, pr_key))
    }

    pub async fn review_pull_request(
        &self,
        team_id: TeamId,
        pr_id: &str,
        verdict: PrReviewVerdict,
        body_md: &str,
    ) -> anyhow::Result<String> {
        let review_id = uuid::Uuid::new_v4().to_string();
        self.publish_event(
            SpaceId::Team(team_id),
            EventPayload::PullRequestReview {
                pr_id: pr_id.to_string(),
                review_id: review_id.clone(),
                verdict,
                body_md: body_md.to_string(),
            },
        )
        .await?;
        Ok(review_id)
    }

    pub async fn set_pull_request_state(
        &self,
        team_id: TeamId,
        pr_id: &str,
        state: PrState,
        merged_commit_oid: Option<String>,
    ) -> anyhow::Result<()> {
        self.publish_event(
            SpaceId::Team(team_id),
            EventPayload::PullRequestSetState {
                pr_id: pr_id.to_string(),
                state,
                merged_commit_oid,
            },
        )
        .await?;
        Ok(())
    }

    /// Encrypt a git packfile + update a signed CAS ref head on the server.
    /// Zero plaintext repo names, branch names, or commit contents touch the server.
    pub async fn push_encrypted_git_pack(
        &self,
        team_id: TeamId,
        repo_name: &str,
        ref_name: &str,
        target_oid: &str,
        pack_bytes: &[u8],
        commit_messages: &[String],
        expected_version: u64,
    ) -> anyhow::Result<GitCasRefResponse> {
        let entries: Vec<(String, String)> = commit_messages
            .iter()
            .map(|m| (target_oid.to_string(), m.clone()))
            .collect();
        self.push_encrypted_git_pack_with_commits(
            team_id,
            repo_name,
            ref_name,
            target_oid,
            pack_bytes,
            &entries,
            expected_version,
        )
        .await
    }

    pub async fn push_encrypted_git_pack_with_commits(
        &self,
        team_id: TeamId,
        repo_name: &str,
        ref_name: &str,
        target_oid: &str,
        pack_bytes: &[u8],
        commit_entries: &[(String, String)],
        expected_version: u64,
    ) -> anyhow::Result<GitCasRefResponse> {
        self.publish_pack(
            team_id,
            repo_name,
            ref_name,
            target_oid,
            pack_bytes,
            commit_entries,
            expected_version,
            None,
        )
        .await
    }

    pub(crate) async fn publish_pack(
        &self,
        team_id: TeamId,
        repo_name: &str,
        ref_name: &str,
        target_oid: &str,
        pack_bytes: &[u8],
        commit_entries: &[(String, String)],
        expected_version: u64,
        base_epoch: Option<u32>,
    ) -> anyhow::Result<GitCasRefResponse> {
        self.refresh_team(&team_id).await?;
        let (epoch, ptk) = self.get_space_current_key(SpaceId::Team(team_id)).await?;
        anyhow::ensure!(
            base_epoch.is_none_or(|e| e == epoch),
            "team epoch changed during packing, retry"
        );
        let git_wrap_key = ptk.derive_subkey("encollab-v1-git-wrap");
        let git_name_key = self
            .get_space_key_for_epoch(SpaceId::Team(team_id), 1)
            .await?
            .derive_subkey("encollab-v1-git-name-hash");

        // Encrypt pack with fresh random pack key (AAD bound to team_id so historical packs remain valid across pushes)
        let pack_key = SymKey::random();
        let pack_aad = format!("git-pack:{}", team_id);
        let pack_env = aead_encrypt(&pack_key, pack_aad.as_bytes(), pack_bytes)?;
        let pack_cbor = to_cbor(&pack_env)?;
        let blob_hash = Hash32(*blake3::hash(&pack_cbor).as_bytes());

        self.transport
            .put_bytes(
                &format!(
                    "/v1/blob/{}/{}?git=true",
                    team_id.encode(),
                    blob_hash.to_hex()
                ),
                pack_cbor.clone(),
            )
            .await?;

        let wrapped_pack_key = aead_encrypt(
            &git_wrap_key,
            format!("git-pack-key:{}:{}", team_id, blob_hash).as_bytes(),
            pack_key.as_bytes(),
        )?;

        let repo_id_hash =
            Hash32(*blake3::keyed_hash(git_name_key.as_bytes(), repo_name.as_bytes()).as_bytes());
        let ref_name_hash =
            Hash32(*blake3::keyed_hash(git_name_key.as_bytes(), ref_name.as_bytes()).as_bytes());

        // Incremental packs depend on the verified predecessor chain.
        let refs = self.fetch_decrypted_git_refs(team_id).await?;
        let floor = refs.iter()
            .filter(|(head, _)| head.author_device_id == self.device_id())
            .map(|(head, _)| head.author_seq)
            .max()
            .unwrap_or(0);
        let mut pack_blobs = if base_epoch.is_some() {
            let (head, state) = refs
                .into_iter()
                .find(|(_, s)| s.repo_name == repo_name && s.ref_name == ref_name)
                .ok_or_else(|| anyhow::anyhow!("missing Git base"))?;
            anyhow::ensure!(
                head.version == expected_version && head.epoch == epoch,
                "Git base changed"
            );
            state.pack_blobs
        } else {
            Vec::new()
        };

        pack_blobs.push(EncryptedPackRef {
            blob_hash,
            size_bytes: pack_cbor.len() as u64,
            wrapped_pack_key,
        });

        let ref_state = GitRefPlaintextState {
            repo_name: repo_name.to_string(),
            ref_name: ref_name.to_string(),
            target_oid: target_oid.to_string(),
            pack_blobs,
        };
        let ref_pt = to_cbor(&ref_state)?;
        let ref_aad = format!("git-ref:{}:{}:{}", team_id, epoch, expected_version + 1);
        let encrypted_ref_state = aead_encrypt(&git_wrap_key, ref_aad.as_bytes(), &ref_pt)?;

        let team_link_seq = self.current_team_link_seq(SpaceId::Team(team_id));
        let author_seq = self.db.reserve_git_counter(
            &SpaceId::Team(team_id), &self.device_id().encode(), floor,
        )?;
        let state_cbor = to_cbor(&encrypted_ref_state)?;
        let sig_input = git_ref_sig_input(
            &team_id,
            &repo_id_hash,
            &ref_name_hash,
            expected_version + 1,
            epoch,
            team_link_seq,
            author_seq,
            &state_cbor,
        );
        let signature = self.device.sign.sign(GIT_REF_DOMAIN, &sig_input)?;

        let head = SignedGitRefHead {
            team_id,
            repo_id_hash,
            ref_name_hash,
            version: expected_version + 1,
            epoch,
            author_user_id: self.user_id(),
            author_device_id: self.device_id(),
            encrypted_ref_state,
            signature,
            team_link_seq,
            author_seq,
        };

        let resp: GitCasRefResponse = self
            .transport
            .post_cbor(
                "/v1/git/cas_ref",
                &GitCasRefRequest {
                    expected_version,
                    new_head: head,
                    pack_chain: Some(ref_state.pack_blobs.iter().map(|p| p.blob_hash).collect()),
                },
            )
            .await?;

        // The HTTP reply may win the race with our own stream echo.
        self.invalidate_refs(team_id);
        if resp.accepted {
            let space = SpaceId::Team(team_id);
            // Index any issue references per-commit inside the encrypted event log
            let mut closing_keys = Vec::new();
            for (commit_oid, msg) in commit_entries {
                let mut issue_keys = extract_issue_keys(msg);
                for ck in extract_closing_issue_keys(msg) {
                    if !issue_keys.contains(&ck) {
                        issue_keys.push(ck.clone());
                    }
                    if !closing_keys.contains(&ck) {
                        closing_keys.push(ck);
                    }
                }
                if !issue_keys.is_empty() {
                    let _ = self
                        .publish_event(
                            space,
                            EventPayload::GitRefMetadata {
                                repo_id: repo_name.to_string(),
                                ref_name: ref_name.to_string(),
                                commit_oid: commit_oid.clone(),
                                referenced_issues: issue_keys,
                            },
                        )
                        .await;
                }
            }

            // Auto-move referenced issues to "Done" when a closing commit lands on main/master
            let is_default_branch = matches!(
                ref_name,
                "refs/heads/main" | "refs/heads/master" | "main" | "master"
            );
            if is_default_branch && !closing_keys.is_empty() {
                let _ = self.sync_space(space).await;
                let cols = self
                    .db
                    .get_workspace(&space)?
                    .map(|w| w.kanban_columns)
                    .filter(|c| !c.is_empty())
                    .unwrap_or_else(|| {
                        vec![
                            "Backlog".into(),
                            "In Progress".into(),
                            "Review".into(),
                            "Done".into(),
                        ]
                    });
                if let Some(done_col) = cols.into_iter().find(|c| c.eq_ignore_ascii_case("done")) {
                    for key in closing_keys {
                        if let Ok(Some(issue)) = self.db.get_issue_by_key(&space, &key) {
                            if !issue.status.eq_ignore_ascii_case(&done_col) {
                                let _ = self
                                    .update_issue_field_in_space(
                                        space,
                                        &issue.issue_id,
                                        IssueScalarField::Status(done_col.clone()),
                                    )
                                    .await;
                            }
                        }
                    }
                }
            }
        }

        Ok(resp)
    }

    async fn git_reader(&self, team: TeamId) -> tokio::sync::OwnedMutexGuard<()> {
        let lock = self.git_readers.lock().unwrap().entry(team).or_default().clone();
        lock.lock_owned().await
    }

    pub(crate) fn invalidate_refs(&self, team: TeamId) {
        if let Some(slot) = self.live_spaces.lock().unwrap().get_mut(&team.encode()) {
            slot.refs = None;
        }
    }

    pub(crate) async fn receive_git_head(&self, h: SignedGitRefHead, hash: &str)
        -> anyhow::Result<()> {
        let id = h.team_id;
        let _reader = self.git_reader(id).await;
        if !self.matches_team(id, h.team_link_seq, hash) {
            self.refresh_team(&id).await?;
        }
        let (verified, ring) = self.team_cache.read().unwrap().get(&id).cloned()
            .ok_or_else(|| anyhow::anyhow!("unverified team"))?;
        anyhow::ensure!(verified.head_hash.to_hex() == hash && verified.head_seq == h.team_link_seq
            && verified.current_ptk_gen == h.epoch, "Git team checkpoint mismatch");
        let mut rows = self.verify_git_rows(id, vec![h], &verified, &ring).await?;
        let (head, state) = rows.pop().ok_or_else(|| anyhow::anyhow!("unverified Git ref"))?;
        let data = serde_json::json!({"type":"git_ref","repo":state.repo_name,
            "ref_name":state.ref_name,"oid":state.target_oid,"version":head.version});
        // A single delta cannot stand in for an initial list of all branches.
        // Only update a complete, live snapshot for the same verified team.
        if let Some(slot) = self.live_spaces.lock().unwrap().get_mut(&id.encode()) {
            if let Some((checkpoint, refs)) = &mut slot.refs {
                if *checkpoint == verified.head_hash {
                    let index = refs.iter().position(|(old, _)| old.repo_id_hash == head.repo_id_hash
                        && old.ref_name_hash == head.ref_name_hash);
                    if let Some(i) = index {
                        let old = &refs[i].0;
                        if old.version > head.version { return Ok(()); }
                        if old.version == head.version {
                            anyhow::ensure!(old == &head, "conflicting Git ref version");
                            return Ok(());
                        }
                        refs[i] = (head, state);
                    } else {
                        refs.push((head, state));
                    }
                }
            }
        }
        self.notify_ui_payload("space_change", &id.encode(), Some(data.to_string()));
        Ok(())
    }

    pub async fn fetch_decrypted_git_refs(
        &self,
        team_id: TeamId,
    ) -> anyhow::Result<Vec<(SignedGitRefHead, GitRefPlaintextState)>> {
        let _reader = self.git_reader(team_id).await;
        let cached_head = self.team_cache.read().unwrap().get(&team_id).map(|(t, _)| t.head_hash);
        let connection = {
            let spaces = self.live_spaces.lock().unwrap();
            let slot = spaces.get(&team_id.encode()).filter(|s| s.connection.strong_count() > 0);
            if let Some((hash, rows)) = slot.and_then(|s| s.refs.as_ref()) {
                if Some(*hash) == cached_head { return Ok(rows.clone()); }
            }
            slot.map(|s| s.connection.clone())
        };
        // A live membership notification can race the HTTP reply. Only reuse
        // independently verified state matching the exact head read with the refs.
        let url = format!("/v1/git/{}/refs", team_id.encode());
        let lock = self.team_refresh_lock(team_id);
        let mut attempts = 0;
        let (heads, verified, ring) = loop {
            let reply: encollab_proto::GitRefsResponse = self.transport.get_cbor(&url).await?;
            let _guard = lock.lock().await;
            let cached = self.team_cache.read().unwrap().get(&team_id).cloned();
            let (team, ring) = match cached {
                Some(pair) if pair.0.head_seq >= reply.team_seq => pair,
                _ => self.refresh_team_locked(&team_id).await?,
            };
            if team.head_seq > reply.team_seq && attempts == 0 {
                attempts += 1;
                continue;
            }
            anyhow::ensure!(team.head_seq == reply.team_seq && team.head_hash.to_hex() == reply.team_hash,
                "Git refs do not match the verified team head");
            anyhow::ensure!(reply.refs.iter().all(|h| h.team_id == team_id && h.team_link_seq <= team.head_seq),
                "Git ref belongs to another team or requires a newer team chain");
            break (reply.refs, team, ring);
        };

        let rows = self.verify_git_rows(team_id, heads, &verified, &ring).await?;
        if let Some(conn) = connection {
            if let Some(slot) = self.live_spaces.lock().unwrap().get_mut(&team_id.encode()) {
                if slot.connection.ptr_eq(&conn) && conn.strong_count() > 0 {
                    slot.refs = Some((verified.head_hash, rows.clone()));
                }
            }
        }
        Ok(rows)
    }

    async fn verify_git_rows(&self, team_id: TeamId, heads: Vec<SignedGitRefHead>,
        verified: &VerifiedTeamState, ring: &BTreeMap<u32, SymKey>) -> anyhow::Result<GitRows> {
        let mut out = Vec::new();
        for h in heads {
            // Verify author's User SigChain + Team SigChain write role at h.epoch!
            if !self
                .user_cache
                .read()
                .unwrap()
                .get(&h.author_user_id)
                .is_some_and(|u| u.device_sign_key(&h.author_device_id).is_some())
            {
                self.fetch_and_verify_user(&h.author_user_id).await?;
            }
            let author_pk = self
                .user_cache
                .read()
                .unwrap()
                .get(&h.author_user_id)
                .and_then(|u| u.device_sign_key(&h.author_device_id))
                .cloned();
            let can_write = verified.authorize_write_at(&h.author_user_id, h.epoch, h.team_link_seq);
            let Some(pk) = author_pk else { continue };
            if !can_write {
                continue;
            }

            let state_cbor = to_cbor(&h.encrypted_ref_state)?;
            let sig_input = git_ref_sig_input(
                &h.team_id,
                &h.repo_id_hash,
                &h.ref_name_hash,
                h.version,
                h.epoch,
                h.team_link_seq,
                h.author_seq,
                &state_cbor,
            );
            if pk.verify(GIT_REF_DOMAIN, &sig_input, &h.signature).is_err() {
                continue;
            }

            let ptk = ring.get(&h.epoch)
                .ok_or_else(|| anyhow::anyhow!("missing PTK for epoch {}", h.epoch))?;
            let git_wrap_key = ptk.derive_subkey("encollab-v1-git-wrap");
            let ref_aad = format!("git-ref:{}:{}:{}", team_id, h.epoch, h.version);
            let pt = aead_decrypt(&git_wrap_key, ref_aad.as_bytes(), &h.encrypted_ref_state)?;
            let state: GitRefPlaintextState = from_cbor(&pt)?;
            out.push((h, state));
        }
        Ok(out)
    }

    pub async fn fetch_decrypted_git_pack(
        &self,
        team_id: TeamId,
        epoch: u32,
        target_oid: &str,
        pack_ref: &EncryptedPackRef,
    ) -> anyhow::Result<Vec<u8>> {
        let ptk = self
            .get_space_key_for_epoch(SpaceId::Team(team_id), epoch)
            .await?;
        let git_wrap_key = ptk.derive_subkey("encollab-v1-git-wrap");
        let pack_key_bytes = aead_decrypt(
            &git_wrap_key,
            format!("git-pack-key:{}:{}", team_id, pack_ref.blob_hash).as_bytes(),
            &pack_ref.wrapped_pack_key,
        )?;
        let arr: [u8; 32] = pack_key_bytes
            .try_into()
            .map_err(|_| anyhow::anyhow!("invalid pack key length"))?;
        let pack_key = SymKey::from_bytes(arr);

        let pack_cbor = self
            .transport
            .get_bytes(&format!(
                "/v1/blob/{}/{}",
                team_id.encode(),
                pack_ref.blob_hash.to_hex()
            ))
            .await?;
        let actual = Hash32(*blake3::hash(&pack_cbor).as_bytes());
        if actual != pack_ref.blob_hash {
            anyhow::bail!("git pack blob integrity mismatch");
        }
        let pack_env: EncryptedEnvelope = from_cbor(&pack_cbor)?;
        let pack_aad = format!("git-pack:{}", team_id);
        match aead_decrypt(&pack_key, pack_aad.as_bytes(), &pack_env) {
            Ok(pt) => Ok(pt),
            Err(_) => {
                // Backward compatibility for packs created before AAD decoupling from mutable target_oid
                let legacy_aad = format!("git-pack:{}:{}:{}", team_id, epoch, target_oid);
                Ok(aead_decrypt(&pack_key, legacy_aad.as_bytes(), &pack_env)?)
            }
        }
    }

    // ========================================================================
    // Owner Admin RPC Wrappers
    // ========================================================================

    pub async fn admin_list_users(&self) -> anyhow::Result<Vec<AdminUserSummary>> {
        Ok(self.transport.get_cbor("/v1/admin/users").await?)
    }

    pub async fn admin_list_teams(&self) -> anyhow::Result<Vec<AdminTeamSummary>> {
        Ok(self.transport.get_cbor("/v1/admin/teams").await?)
    }

    pub async fn admin_set_user_role(
        &self,
        target_user_id: UserId,
        new_role: ServerRole,
    ) -> anyhow::Result<()> {
        self.transport
            .post_cbor_empty(
                "/v1/admin/role",
                &SetUserRoleRequest {
                    target_user_id,
                    new_role,
                },
            )
            .await?;
        Ok(())
    }

    pub async fn admin_delete_user(&self, target_user_id: UserId) -> anyhow::Result<()> {
        self.transport
            .delete_empty(&format!("/v1/admin/user/{}", target_user_id.encode()))
            .await?;
        Ok(())
    }

    pub async fn admin_delete_team(&self, target_team_id: TeamId) -> anyhow::Result<()> {
        self.transport
            .delete_empty(&format!("/v1/admin/team/{}", target_team_id.encode()))
            .await?;
        Ok(())
    }

    pub async fn admin_list_invites(&self) -> anyhow::Result<Vec<AdminInviteSummary>> {
        Ok(self.transport.get_cbor("/v1/admin/invites").await?)
    }

    pub async fn admin_create_invite(
        &self,
        target_role: ServerRole,
        uses: u32,
        expires_hours: Option<u64>,
    ) -> anyhow::Result<CreateInviteResponse> {
        if target_role == ServerRole::Owner {
            anyhow::bail!("cannot create owner invites via the UI/API; use the server CLI");
        }
        Ok(self
            .transport
            .post_cbor(
                "/v1/admin/invites",
                &CreateInviteRequest {
                    target_role,
                    uses,
                    expires_hours,
                },
            )
            .await?)
    }

    pub async fn admin_delete_expired_invites(&self) -> anyhow::Result<()> {
        self.transport.delete_empty("/v1/admin/invites/bulk/expired").await?;
        Ok(())
    }

    pub async fn admin_delete_invite(&self, invite_id: &str) -> anyhow::Result<()> {
        let invite_id = uuid::Uuid::parse_str(invite_id)?;
        self.transport
            .delete_empty(&format!("/v1/admin/invites/by-id/{invite_id}"))
            .await?;
        Ok(())
    }

    pub async fn admin_disable_invite(&self, invite_id: &str) -> anyhow::Result<()> {
        let invite_id = uuid::Uuid::parse_str(invite_id)?;
        self.transport
            .delete_empty(&format!("/v1/admin/invites/{invite_id}"))
            .await?;
        Ok(())
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct PendingPairingSecrets {
    user_id: UserId,
    device_secrets: DeviceSecretBytes,
    #[serde(default)]
    client_key_pem: String,
    #[serde(default)]
    server_cert_pem: Option<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct PairingRequestWire {
    user_id: UserId,
    seq: u64,
    prev_hash: Hash32,
    new_device: DevicePublicBundle,
    countersig: HybridSignature,
    #[serde(default)]
    client_csr_pem: String,
    #[serde(default)]
    tls_leaf_hash: Option<Hash32>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct PairingApprovalSecret {
    #[serde(default)]
    contacts: Vec<(UserId, String)>,
    user_id: UserId,
    display_name: String,
    server_role: ServerRole,
    client_cert_pem: String,
    client_key_pem: String,
    puks: BTreeMap<u32, PukSecretPayload>,
    merkle_root: MerkleRoot,
    paper_kem_pub: Option<encollab_crypto::HybridKemPublicKey>,
    #[serde(default)]
    server_ca_pem: String,
    #[serde(default)]
    server_cert_pem: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::{default_issue_prefix, UiPushEvent};

    #[test]
    fn native_alerts_ignore_sync_and_malformed_chat() {
        let mut event = UiPushEvent { kind: String::new(), space_id: "team".into(), payload: None };
        for kind in ["chat_message", "event", "membership_changed", "ephemeral", "webrtc_signal", "doc_presence"] {
            event.kind = kind.into();
            assert!(event.native_route().is_none());
        }
        for kind in ["inbox", "alert", "calendar_reminder", "team_revoked"] {
            event.kind = kind.into();
            assert_eq!(event.native_route().as_deref(), Some(""));
        }
        event.kind = "chat_message".into();
        event.payload = Some(r#"{"channel_id":"a/b","snippet":"private"}"#.into());
        assert_eq!(event.native_route().as_deref(), Some("/#/team/chat/a%2Fb"));
        event.payload = Some(r#"{"channel_id":"a/b","parent_message_id":"reply 1"}"#.into());
        assert_eq!(event.native_route().as_deref(), Some("/#/team/chat/a%2Fb/thread/reply%201"));
    }

    #[test]
    fn notification_route_uses_chat_space_and_channel() {
        let mut event = UiPushEvent {
            kind: "chat_message".into(),
            space_id: "team2".into(),
            payload: Some(r#"{"channel_id":"ops/dev","is_ephemeral":true}"#.into()),
        };
        assert_eq!(event.chat_route().as_deref(), Some("/#/team2/chat/ops%2Fdev"));
        event.kind = "event".into();
        assert_eq!(event.chat_route(), None);
        event.kind = "chat_message".into();
        event.payload = None;
        assert_eq!(event.chat_route(), None);
    }

    #[test]
    fn default_issue_prefix_uses_first_three_letters() {
        assert_eq!(default_issue_prefix("Platform", ""), "PLA");
        assert_eq!(default_issue_prefix("QA", "  "), "QA");
        assert_eq!(default_issue_prefix("Team 42", ""), "TEA");
        assert_eq!(default_issue_prefix("Ops", "eng"), "ENG");
        assert_eq!(default_issue_prefix("!!!", ""), "TEAM");
    }
}

const DIRECT_DOMAIN: &str = "encollab-v1-direct";

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DirectAction {
    React { target: u64, emoji: String, added: bool },
    Edit { target: u64 },
    Delete { target: u64 },
    Pin { target: u64, pinned: bool },
    Reply { target: u64, also: bool },
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct DirectBody {
    pub text: String,
    pub name: String, // filename, or a resized JPEG for a profile
    pub timestamp: i64,
    key: Option<[u8; 32]>,
    // Omit this field for old message signatures and ordinary messages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<DirectAction>,
}

impl ClientEngine {
    pub async fn send_direct(&self, peer: UserId, profile: bool, text: String, name: String, file: Option<Vec<u8>>) -> anyhow::Result<u64> {
        self.send_direct_action(peer, profile, text, name, file, None).await
    }

    pub async fn send_direct_action(&self, peer: UserId, profile: bool, text: String, name: String,
        file: Option<Vec<u8>>, action: Option<DirectAction>) -> anyhow::Result<u64> {
        Ok(self.send_direct_receipt(peer, profile, text, name, file.map(bytes::Bytes::from), action).await?.0.id)
    }

    async fn direct_user(&self, uid: UserId, expected: Option<Hash32>, force: bool)
        -> anyhow::Result<VerifiedUserState> {
        if !force {
            let version = self.direct_verified.lock().unwrap().get(&uid).copied();
            if let Some((hash, at)) = version {
                if at.elapsed() < Duration::from_secs(300) && expected.is_none_or(|h| h == hash) {
                    let cache = self.user_cache.read().unwrap();
                    if let Some(user) = cache.get(&uid).filter(|u| u.head_hash == hash) {
                        if self.db.get_sigchain_head("user", &uid.encode())? ==
                            Some((user.head_seq, hash.to_hex())) {
                            return Ok(user.clone());
                        }
                    }
                }
            }
        }
        self.fetch_and_verify_user(&uid).await
    }

    pub(crate) async fn send_direct_receipt(&self, peer: UserId, profile: bool, text: String,
        name: String, file: Option<bytes::Bytes>, action: Option<DirectAction>)
        -> anyhow::Result<(encollab_proto::DirectReceipt, DirectBody)> {
        if let Some(DirectAction::React { emoji, .. }) = &action {
            anyhow::ensure!(!emoji.is_empty() && emoji.len() <= 128, "invalid reaction");
        }
        anyhow::ensure!(action.is_none() || !profile, "invalid profile action");
        let key = file.as_ref().map(|_| SymKey::random());
        let attachment = match (key.as_ref(), file) {
            (Some(k), Some(data)) => Some(aead_encrypt(k, DIRECT_DOMAIN.as_bytes(), &data)?),
            _ => None,
        };
        let body = DirectBody { text, name, action, timestamp: Utc::now().timestamp_millis(), key: key.map(|k| *k.as_bytes()) };
        if !profile {
            return self.submit_dm(peer, body, attachment).await;
        }
        let receipt = self.deliver_dm(peer, true, &body, None, None).await?;
        Ok((receipt, body))
    }

    // Both live and historical records must authenticate exactly the same fields.
    fn open_direct(&self, author: &VerifiedUserState, device: DeviceId, recipient: UserId,
                   profile: bool, sealed: &SealedBox) -> anyhow::Result<DirectBody> {
        let aad = to_cbor(&(DIRECT_DOMAIN, author.user_id, device, recipient, profile))?;
        let pk = author.device_sign_key(&device).ok_or_else(|| anyhow::anyhow!("unknown sender device"))?;
        let raw = self.ks.read().unwrap().puks.values().rev()
            .find_map(|puk| open_box(&puk.kem_keypair().ok()?, &aad, sealed).ok())
            .ok_or_else(|| anyhow::anyhow!("cannot open direct message"))?;
        let (body, sig): (DirectBody, HybridSignature) = from_cbor(&raw)?;
        pk.verify(DIRECT_DOMAIN, &to_cbor(&(&aad, &body))?, &sig)?;
        Ok(body)
    }

    pub(crate) async fn verify_direct_delivery(&self, d: &encollab_proto::DirectDelivery)
        -> anyhow::Result<DirectBody> {
        let me = self.user_id();
        anyhow::ensure!(d.recipient == me || (!d.profile && d.sender == me), "wrong direct participants");
        anyhow::ensure!(d.receipt.id > d.receipt.previous, "invalid direct cursor");
        let author = self.direct_user(d.sender, Some(d.sender_head), false).await?;
        let body = self.open_direct(&author, d.device, d.recipient, d.profile, &d.sealed)?;
        if !d.profile {
            let peer = if d.sender == me { d.recipient } else { d.sender };
            self.cache_dm(peer,d.receipt.id,d.sender,&body)?;
        }
        Ok(body)
    }

    pub(crate) async fn read_profiles(&self, peers: Vec<UserId>) -> anyhow::Result<Vec<serde_json::Value>> {
        anyhow::ensure!(peers.len()<=64, "too many profiles");
        let rows: Vec<(u64,encollab_proto::DirectHistoryRecord)> =
            self.transport.post_cbor("/v1/direct/profiles",&peers).await?;
        let mut result = Vec::new();
        let mut expected: HashSet<_> = peers.into_iter().collect();
        for (id,m) in rows {
            anyhow::ensure!(m.profile && m.recipient==self.user_id() && expected.remove(&m.sender), "unexpected profile");
            if let Ok(author) = self.direct_user(m.sender,Some(m.sender_head),false).await {
                if let Ok(body) = self.open_direct(&author,m.device,m.recipient,true,&m.sealed) {
                    result.push(body.ui_row(id,m.sender));
                }
            }
        }
        Ok(result)
    }

    pub async fn read_direct(&self, q: encollab_proto::DirectQuery)
        -> anyhow::Result<Vec<(u64, UserId, DirectBody, Option<Vec<u8>>)>> {
        if let Some(id) = q.attachment.filter(|id| !q.profile && *id >= direct::LOCAL) {
            return self.local_attachment(q.peer,id);
        }
        match self.read_direct_online(&q).await {
            Err(e) if !q.profile && q.attachment.is_none() && unavailable(&e) =>
                Ok(self.local_direct(q.peer)?.into_iter().filter(|row| row.0 > q.after).take(32).collect()),
            result => result,
        }
    }

    pub(crate) async fn read_direct_online(&self, q: &encollab_proto::DirectQuery)
        -> anyhow::Result<Vec<(u64, UserId, DirectBody, Option<Vec<u8>>)>> {
        type Page = Vec<(u64, encollab_proto::DirectHistoryRecord, Option<EncryptedEnvelope>)>;
        let me = self.user_id();
        let cacheable = !q.profile && q.attachment.is_none();
        let cached = if cacheable {
            self.db.history_page(&me.encode(), &q.peer.encode(), q.after)?
                .and_then(|raw| from_cbor::<Page>(&raw).ok()).filter(|rows| rows.len()==32)
        } else { None };
        let miss = cached.is_none();
        let rows: Page = match cached {
            Some(page) => page,
            None => self.transport.post_cbor("/v1/direct/read", &q).await?,
        };
        // Partial pages may grow. Never persist their tail as a complete page.
        let mut fill = if cacheable && miss && rows.len()==32 && rows.iter().all(|r| r.2.is_none()) {
            Some(to_cbor(&rows)?)
        } else { None };
        let mut cursor = q.after;
        let mut authors = HashMap::new();
        let mut messages = Vec::new();
        for (id, m, file) in rows {
            anyhow::ensure!(m.profile == q.profile && id > q.after && q.attachment.is_none_or(|a| a == id), "unexpected record");
            anyhow::ensure!(id > cursor, "unordered direct history");
            cursor = id;
            anyhow::ensure!((m.sender == q.peer && m.recipient == me)
                || (!q.profile && m.sender == me && m.recipient == q.peer), "wrong participants");
            let sealed = &m.sealed;
            if !authors.contains_key(&m.sender) {
                authors.insert(m.sender, self.direct_user(m.sender, miss.then_some(m.sender_head), false).await?);
            }
            // An unreadable or revoked-device entry must not block later messages.
            let verified = self.open_direct(&authors[&m.sender], m.device, m.recipient, m.profile, sealed);
            if verified.is_err() { fill = None; }
            let body = match verified {
                Ok(body) => body,
                Err(e) if q.profile || q.attachment.is_some() => return Err(e),
                Err(_) => DirectBody { text: "[Message could not be verified]".into(),
                    name: String::new(), timestamp: 0, key: None, action: None },
            };
            let bytes = match (body.key, file) {
                (Some(key), Some(data)) => Some(aead_decrypt(&SymKey::from_bytes(key), DIRECT_DOMAIN.as_bytes(), &data)?),
                _ => None,
            };
            if !q.profile { self.cache_dm(q.peer,id,m.sender,&body)?; }
            messages.push((id, m.sender, body, bytes));
        }
        if let Some(raw) = fill {
            let _ = self.db.cache_history_page(&me.encode(), &q.peer.encode(), q.after, &raw);
        }
        Ok(messages)
    }
}

// Never serialize the attachment decryption key into a UI response or push.
impl DirectBody {
    pub(crate) fn ui_row(&self, id: u64, sender: UserId) -> serde_json::Value {
        serde_json::json!({"id":id,"sender":sender.encode(),"text":self.text,"name":self.name,
            "timestamp":self.timestamp,"action":self.action,"pending":id >= direct::LOCAL})
    }
}
