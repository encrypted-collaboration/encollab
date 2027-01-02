use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

use encollab_crypto::{
    aead_decrypt, aead_encrypt, from_cbor, to_cbor, CryptoError, DeviceId, DeviceKeypair,
    EncryptedEnvelope, Hash32, HybridSignPublicKey, HybridSignature, SymKey, TeamId, UserId,
};

pub const SIGNED_EVENT_DOMAIN: &str = "encollab-v1-signed-event";
pub const SNAPSHOT_DOMAIN: &str = "encollab-v1-signed-snapshot";
pub const GIT_REF_DOMAIN: &str = "encollab-v1-git-ref";

/// Hybrid Logical Clock timestamp for deterministic LWW conflict resolution across offline/online peers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HlcTimestamp {
    pub wall_ms: i64,
    pub logical: u32,
    pub node_id: u32, // deterministic hash prefix of DeviceId
}

impl HlcTimestamp {
    pub fn now(device_id: &DeviceId, last: Option<HlcTimestamp>) -> Self {
        let wall = chrono::Utc::now().timestamp_millis();
        let b = device_id.as_bytes();
        let node_id = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        match last {
            Some(prev) if prev.wall_ms >= wall => Self {
                wall_ms: prev.wall_ms,
                logical: prev.logical.saturating_add(1),
                node_id,
            },
            _ => Self {
                wall_ms: wall,
                logical: 0,
                node_id,
            },
        }
    }

    pub fn observe(
        local_last: Option<HlcTimestamp>,
        remote: HlcTimestamp,
        device_id: &DeviceId,
    ) -> Self {
        let wall = chrono::Utc::now().timestamp_millis();
        let b = device_id.as_bytes();
        let node_id = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        let max_wall = wall
            .max(remote.wall_ms)
            .max(local_last.map(|l| l.wall_ms).unwrap_or(i64::MIN));
        let logical =
            if Some(max_wall) == local_last.map(|l| l.wall_ms) && max_wall == remote.wall_ms {
                local_last
                    .unwrap()
                    .logical
                    .max(remote.logical)
                    .saturating_add(1)
            } else if Some(max_wall) == local_last.map(|l| l.wall_ms) {
                local_last.unwrap().logical.saturating_add(1)
            } else if max_wall == remote.wall_ms {
                remote.logical.saturating_add(1)
            } else {
                0
            };
        Self {
            wall_ms: max_wall,
            logical,
            node_id,
        }
    }
}

impl Ord for HlcTimestamp {
    fn cmp(&self, other: &Self) -> Ordering {
        self.wall_ms
            .cmp(&other.wall_ms)
            .then_with(|| self.logical.cmp(&other.logical))
            .then_with(|| self.node_id.cmp(&other.node_id))
    }
}

impl PartialOrd for HlcTimestamp {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Identifies either a Team workspace or a User's personal encrypted workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum SpaceId {
    Team(TeamId),
    Personal(UserId),
}

impl SpaceId {
    pub fn as_str_id(&self) -> String {
        match self {
            SpaceId::Team(t) => t.encode(),
            SpaceId::Personal(u) => u.encode(),
        }
    }
}

/// Maximum allowed HLC clock skew into the future (15 minutes).
pub const HLC_MAX_FUTURE_MS: i64 = 15 * 60 * 1000;

pub fn hlc_too_far_ahead(hlc: &HlcTimestamp, now_ms: i64) -> bool {
    hlc.wall_ms > now_ms.saturating_add(HLC_MAX_FUTURE_MS)
}

/// Metadata header of a signed encrypted event (visible to server for routing/verification,
/// containing ZERO plaintext user/team/content metadata).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedEventHeader {
    pub space_id: SpaceId,
    pub epoch: u32,
    pub hlc: HlcTimestamp,
    pub author_user_id: UserId,
    pub author_device_id: DeviceId,
    /// Optional causal parent event hashes (for DAG/anti-rollback gossip).
    pub parent_hashes: Vec<Hash32>,
    /// BLAKE3 hash of the encrypted envelope (binds signature to exact ciphertext).
    pub envelope_hash: Hash32,
    /// Team SigChain sequence that authorized this write. `0` is the legacy rule.
    #[serde(default)]
    pub team_link_seq: u64,
    /// Per-device monotonic counter signed into the header so gaps are visible.
    #[serde(default)]
    pub author_seq: u64,
}

/// Wire format stored on the untrusted server and fanned out over mTLS.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedEncryptedEvent {
    /// Server-assigned monotonic sequence number within `space_id` (0 before commit).
    pub seq: u64,
    pub header: SignedEventHeader,
    pub envelope: EncryptedEnvelope,
    /// PQ-hybrid signature by `author_device_id` over `CBOR(header)`.
    pub signature: HybridSignature,
    /// Canonical hash of `(header, envelope)`.
    pub event_hash: Hash32,
}

impl SignedEncryptedEvent {
    pub fn create_signed(
        space_id: SpaceId,
        epoch: u32,
        epoch_root_key: &SymKey,
        hlc: HlcTimestamp,
        author_user_id: UserId,
        author_device: &DeviceKeypair,
        parent_hashes: Vec<Hash32>,
        team_link_seq: u64,
        author_seq: u64,
        payload: &EventPayload,
    ) -> Result<Self, CryptoError> {
        let event_key = epoch_root_key.derive_subkey("encollab-v1-event-log");
        let plaintext = to_cbor(payload)?;
        let aad = event_aad(
            &space_id,
            epoch,
            &author_user_id,
            &author_device.device_id(),
        );
        let envelope = aead_encrypt(&event_key, &aad, &plaintext)?;
        let env_cbor = to_cbor(&envelope)?;
        let envelope_hash = Hash32::hash_domain("encollab-v1-event-env", &env_cbor);

        let header = SignedEventHeader {
            space_id,
            epoch,
            hlc,
            author_user_id,
            author_device_id: author_device.device_id(),
            parent_hashes,
            envelope_hash,
            team_link_seq,
            author_seq,
        };
        let header_cbor = to_cbor(&header)?;
        let signature = author_device.sign.sign(SIGNED_EVENT_DOMAIN, &header_cbor)?;
        let event_hash = Hash32::hash_domain(SIGNED_EVENT_DOMAIN, &header_cbor);

        Ok(Self {
            seq: 0,
            header,
            envelope,
            signature,
            event_hash,
        })
    }

    /// Cryptographically verify the event's hash, signature, and envelope binding
    /// against the author's verified device signing key, then decrypt the payload.
    pub fn verify_and_decrypt(
        &self,
        author_device_sign_pk: &HybridSignPublicKey,
        epoch_root_key: &SymKey,
    ) -> Result<EventPayload, CryptoError> {
        let env_cbor = to_cbor(&self.envelope)?;
        let computed_env_hash = Hash32::hash_domain("encollab-v1-event-env", &env_cbor);
        if computed_env_hash != self.header.envelope_hash {
            return Err(CryptoError::Verification(
                "event envelope_hash mismatch".into(),
            ));
        }

        let header_cbor = to_cbor(&self.header)?;
        let computed_event_hash = Hash32::hash_domain(SIGNED_EVENT_DOMAIN, &header_cbor);
        if computed_event_hash != self.event_hash {
            return Err(CryptoError::Verification("event_hash mismatch".into()));
        }

        author_device_sign_pk.verify(SIGNED_EVENT_DOMAIN, &header_cbor, &self.signature)?;

        let event_key = epoch_root_key.derive_subkey("encollab-v1-event-log");
        let aad = event_aad(
            &self.header.space_id,
            self.header.epoch,
            &self.header.author_user_id,
            &self.header.author_device_id,
        );
        let plaintext = aead_decrypt(&event_key, &aad, &self.envelope)?;
        from_cbor(&plaintext)
    }

    /// Verify header/envelope hashes and the author signature without decrypting.
    pub fn verify_signature_only(
        &self,
        author_device_sign_pk: &HybridSignPublicKey,
    ) -> Result<(), CryptoError> {
        let env_cbor = to_cbor(&self.envelope)?;
        let computed_env_hash = Hash32::hash_domain("encollab-v1-event-env", &env_cbor);
        if computed_env_hash != self.header.envelope_hash {
            return Err(CryptoError::Verification(
                "event envelope_hash mismatch".into(),
            ));
        }
        self.verify_header(author_device_sign_pk)
    }

    pub fn verify_header(&self, author_device_sign_pk: &HybridSignPublicKey) -> Result<(), CryptoError> {
        let header_cbor = to_cbor(&self.header)?;
        let computed_event_hash = Hash32::hash_domain(SIGNED_EVENT_DOMAIN, &header_cbor);
        if computed_event_hash != self.event_hash {
            return Err(CryptoError::Verification("event_hash mismatch".into()));
        }
        author_device_sign_pk.verify(SIGNED_EVENT_DOMAIN, &header_cbor, &self.signature)?;
        Ok(())
    }
}

pub fn snapshot_sig_input(
    space_id: &SpaceId,
    up_to_seq: u64,
    epoch: u32,
    team_link_seq: u64,
    blob_hash: &Hash32,
) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(space_id.as_str_id().as_bytes());
    out.extend_from_slice(&up_to_seq.to_be_bytes());
    out.extend_from_slice(&epoch.to_be_bytes());
    out.extend_from_slice(&team_link_seq.to_be_bytes());
    out.extend_from_slice(blob_hash.as_bytes());
    out
}

pub fn git_ref_sig_input(
    team_id: &TeamId,
    repo_id_hash: &Hash32,
    ref_name_hash: &Hash32,
    version: u64,
    epoch: u32,
    team_link_seq: u64,
    author_seq: u64,
    encrypted_ref_state_cbor: &[u8],
) -> Vec<u8> {
    let mut sig_input = Vec::new();
    sig_input.extend_from_slice(team_id.as_bytes());
    sig_input.extend_from_slice(repo_id_hash.as_bytes());
    sig_input.extend_from_slice(ref_name_hash.as_bytes());
    sig_input.extend_from_slice(&version.to_be_bytes());
    sig_input.extend_from_slice(&epoch.to_be_bytes());
    sig_input.extend_from_slice(&team_link_seq.to_be_bytes());
    sig_input.extend_from_slice(&author_seq.to_be_bytes());
    sig_input.extend_from_slice(encrypted_ref_state_cbor);
    sig_input
}

fn event_aad(
    space_id: &SpaceId,
    epoch: u32,
    author_user_id: &UserId,
    author_device_id: &DeviceId,
) -> Vec<u8> {
    format!(
        "event:{}:{}:{}:{}",
        space_id.as_str_id(),
        epoch,
        author_user_id,
        author_device_id
    )
    .into_bytes()
}

// ============================================================================
// Decrypted Event Payloads (All Collaboration Features)
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChunkRef {
    pub blob_hash: Hash32,
    pub ciphertext_len: u64,
    pub plaintext_len: u64,
    #[serde(with = "serde_bytes")]
    pub nonce: Vec<u8>,
}

pub fn default_reminder_minutes() -> i32 {
    30
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarInviteDetails {
    pub invite_uid: String,
    pub title: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub timezone: String,
    pub rrule: Option<String>,
    #[serde(default = "default_reminder_minutes")]
    pub reminder_minutes: i32,
    pub location: String,
    pub description: String,
    pub organizer_user_id: UserId,
    pub source_space_id: SpaceId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RsvpStatus {
    Accepted,
    Tentative,
    Declined,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrState {
    Open,
    Merged,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrReviewVerdict {
    Approved,
    ChangesRequested,
    Commented,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueLinkRelation {
    /// Directional: source is parent of target (inverse rendered as Child of)
    Parent,
    /// Directional: source blocks target (inverse rendered as Blocked by)
    Blocks,
    /// Undirectional (symmetric): References
    References,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IssueLinkTarget {
    Issue {
        issue_id: String,
    },
    GitCommit {
        repo_name: String,
        ref_name: String,
        commit_oid: String,
    },
    File {
        path: String,
    },
    CalendarEvent {
        event_id: String,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelNotificationMode {
    #[default]
    All,
    Messages,
    Mentions,
    Never,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventPayload {
    /// Local replay marker for an independently authorized erasure.
    #[serde(skip)]
    Erased,
    /// Encrypted in the owner's personal log, even for team channels.
    ChannelNotifications {
        target_space: SpaceId,
        channel_id: String,
        mode: ChannelNotificationMode,
    },
    // Private address book. Never valid in a team space.
    ContactsAccepted {
        contacts: Vec<(UserId, String)>,
    },

    // --- Workspace / Team Metadata ---
    WorkspaceMetaUpdate {
        name: String,
        description: String,
        issue_prefix: String,
        kanban_columns: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        issue_fields: Option<Vec<String>>,
    },

    // --- Chat ---
    ChannelCreate {
        channel_id: String,
        name: String,
        topic: String,
    },
    ChatMessage {
        channel_id: String,
        message_id: String,
        body_md: String,
        reply_to: Option<String>,
        /// Optional embedded calendar invite payload.
        calendar_invite: Option<CalendarInviteDetails>,
    },
    ChatThreadReply {
        channel_id: String,
        message_id: String,
        parent_message_id: String,
        body_md: String,
        also_send_to_channel: bool,
    },
    ChatMessageEdit {
        channel_id: String,
        message_id: String,
        new_body_md: String,
    },
    ChatMessageDelete {
        channel_id: String,
        message_id: String,
    },
    ChatReaction {
        channel_id: String,
        message_id: String,
        emoji: String,
        added: bool,
    },
    ChannelPin {
        channel_id: String,
        message_id: String,
        pinned: bool,
    },

    // --- Task Tracker (CRDT / per-field LWW) ---
    IssueCreate {
        issue_id: String,
        issue_key: String, // e.g., "ENG-123"
        title: String,
        status: String,
        priority: String,
        reporter_id: UserId,
        assignee_id: Option<UserId>,
        initial_description_md: String,
        tags: Vec<String>,
        custom_fields: Vec<(String, String)>,
    },
    IssueSetField {
        issue_id: String,
        field: IssueScalarField,
    },
    IssueTagOp {
        issue_id: String,
        tag: String,
        added: bool,
    },
    IssueCustomFieldSet {
        issue_id: String,
        key: String,
        value: Option<String>, // None = delete
    },
    IssueDescriptionCrdt {
        issue_id: String,
        #[serde(with = "serde_bytes")]
        yrs_update: Vec<u8>,
    },
    IssueComment {
        issue_id: String,
        comment_id: String,
        body_md: String,
    },
    IssueDelete {
        issue_id: String,
    },
    /// Named issue filter view shared with every member of a team space.
    IssueViewUpsert {
        view_id: String,
        name: String,
        filter_json: String,
        list_json: String,
    },
    IssueViewDelete {
        view_id: String,
    },

    // --- Calendar ---
    CalendarEventUpsert {
        event_id: String,
        invite_uid: Option<String>,
        title: String,
        start_ms: i64,
        end_ms: i64,
        timezone: String,
        rrule: Option<String>,
        #[serde(default = "default_reminder_minutes")]
        reminder_minutes: i32,
        location: String,
        description: String,
        organizer_id: UserId,
    },
    CalendarEventDelete {
        event_id: String,
    },
    CalendarRsvp {
        event_id: String,
        invite_uid: Option<String>,
        responder_id: UserId,
        status: RsvpStatus,
    },

    // --- Files & Live Collaborative Docs ---
    FileUpsert {
        path: String, // normalized virtual path e.g. "docs/architecture.md"
        version_id: String,
        parent_version_id: Option<String>,
        mime_type: String,
        total_size: u64,
        /// Per-file random 256-bit FEK encrypted under team's `file_wrap_key`.
        wrapped_fek: EncryptedEnvelope,
        chunks: Vec<FileChunkRef>,
        is_live_doc: bool,
    },
    FileDelete {
        path: String,
    },
    LiveDocCrdtUpdate {
        doc_path: String,
        #[serde(with = "serde_bytes")]
        yrs_update: Vec<u8>,
    },

    // --- Git Metadata (plaintext repo names & commit->issue index live strictly in E2EE log) ---
    GitRepoCreate {
        repo_id: String,
        repo_name: String,
        description: String,
        default_branch: String,
    },
    GitRefMetadata {
        repo_id: String,
        ref_name: String,
        commit_oid: String,
        referenced_issues: Vec<String>,
    },

    // --- Pull Requests & Approvals (E2EE inside team event log) ---
    PullRequestCreate {
        pr_id: String,
        pr_number: u64,
        pr_key: String, // e.g. "PR-1"
        repo_name: String,
        title: String,
        description_md: String,
        source_branch: String,
        target_branch: String,
    },
    PullRequestSetState {
        pr_id: String,
        state: PrState,
        merged_commit_oid: Option<String>,
    },
    PullRequestReview {
        pr_id: String,
        review_id: String,
        verdict: PrReviewVerdict,
        body_md: String,
    },

    // --- Directional & Undirectional Issue Links ---
    IssueLinkUpsert {
        link_id: String,
        source_issue_id: String,
        relation: IssueLinkRelation,
        target: IssueLinkTarget,
    },
    IssueLinkRemove {
        link_id: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "field", content = "value", rename_all = "snake_case")]
pub enum IssueScalarField {
    Title(String),
    Status(String),
    Priority(String),
    Assignee(Option<UserId>),
}

/// Encrypted Contact Request placed inside an anonymous SealedBox in recipient's inbox.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealedContactRequestBody {
    pub sender_user_id: UserId,
    pub sender_device_id: DeviceId,
    pub display_name: String,
    pub note: String,
    pub timestamp_ms: i64,
    pub is_acceptance: bool,
    /// Optional direct calendar invite delivered to personal inbox.
    pub calendar_invite: Option<CalendarInviteDetails>,
    pub signature: HybridSignature,
}

/// Signed Git reference head stored in server CAS table (repo & ref names hashed with team git_name_key).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedGitRefHead {
    pub team_id: TeamId,
    pub repo_id_hash: Hash32,
    pub ref_name_hash: Hash32,
    pub version: u64,
    pub epoch: u32,
    pub author_user_id: UserId,
    pub author_device_id: DeviceId,
    /// Encrypted payload containing `{ ref_name, target_oid, pack_refs: [(blob_hash, wrapped_pack_key, size)] }`.
    pub encrypted_ref_state: EncryptedEnvelope,
    pub signature: HybridSignature,
    /// Team SigChain sequence that authorized this ref update. `0` is the legacy rule.
    #[serde(default)]
    pub team_link_seq: u64,
    /// Per-device monotonic counter signed into the ref head.
    #[serde(default)]
    pub author_seq: u64,
}

/// Decrypted Git ref state inside `SignedGitRefHead::encrypted_ref_state`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitRefPlaintextState {
    pub repo_name: String,
    pub ref_name: String,
    pub target_oid: String,
    pub pack_blobs: Vec<EncryptedPackRef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncryptedPackRef {
    pub blob_hash: Hash32,
    pub size_bytes: u64,
    pub wrapped_pack_key: EncryptedEnvelope,
}
