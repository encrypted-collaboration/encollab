use serde::{Deserialize, Serialize};

use encollab_crypto::{
    BlindedInviteRequest, BlindedInviteResponse, ConsistencyProof, DeviceId, DevicePublicBundle,
    EncryptedEnvelope, Hash32, HybridSignature, InclusionProof, MerkleRoot, SealedBox, ServerRole,
    SignedTeamLink, SignedUserLink, TeamId, TeamRole, UserId,
};

use crate::events::{SignedEncryptedEvent, SignedGitRefHead, SpaceId};

// ============================================================================
// Auth / Registration / Multi-Device RPCs
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RegisterRequest {
    pub challenge_nonce: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub invite_proof_tag: Vec<u8>, // 32 bytes
    pub link1: SignedUserLink,
    /// When true, `invite_proof_tag` is channel-bound to the server's TLS leaf certificate BLAKE3 hash.
    #[serde(default)]
    pub tls_cert_bound: bool,
    /// Client-generated mTLS CSR. The server certifies this public key and never sees the private key.
    #[serde(default)]
    pub client_csr_pem: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RegisterResponse {
    pub user_id: UserId,
    pub device_id: DeviceId,
    pub server_role: ServerRole,
    pub client_cert_pem: String,
    pub client_key_pem: String,
    pub merkle_root: MerkleRoot,
    pub merkle_leaf_index: u64,
    #[serde(default)]
    pub server_cert_pem: Option<String>,
    #[serde(default)]
    pub server_ca_pem: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CommitUserLinkRequest {
    pub user_id: UserId,
    pub link: SignedUserLink,
    /// When provisioning a new device, request an mTLS cert for the newly added device_id.
    pub issue_cert_for_device: Option<DeviceId>,
    /// Client-generated mTLS CSR for a newly provisioned or recovered device.
    #[serde(default)]
    pub client_csr_pem: Option<String>,
    /// Captured server TLS leaf hash for CA-less recovery binding.
    #[serde(default)]
    pub tls_leaf_hash: Option<Hash32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CommitUserLinkResponse {
    pub merkle_root: MerkleRoot,
    pub merkle_leaf_index: u64,
    pub issued_cert_pem: Option<String>,
    pub issued_key_pem: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UserSigChainResponse {
    pub user_id: UserId,
    pub server_role: ServerRole,
    pub links: Vec<SignedUserLink>,
    pub merkle_root: MerkleRoot,
    #[serde(default)]
    pub leaf_indices: Vec<u64>,
    #[serde(default)]
    pub inclusion_proofs: Vec<InclusionProof>,
}

// ============================================================================
// Owner Admin RPCs (Zero-Knowledge Metadata Only)
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AdminUserSummary {
    pub user_id: UserId,
    pub server_role: ServerRole,
    pub created_at_ms: i64,
    pub bytes_used: u64,
    pub active_devices: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AdminTeamSummary {
    pub team_id: TeamId,
    pub created_at_ms: i64,
    pub bytes_used: u64,
    pub member_count: u32,
    pub current_epoch: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetUserRoleRequest {
    pub target_user_id: UserId,
    pub new_role: ServerRole,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AdminInviteSummary {
    pub invite_id: String,
    pub target_role: ServerRole,
    pub remaining_uses: i64,
    pub expires_at_ms: Option<i64>,
    pub disabled: bool,
    pub created_at_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CreateInviteRequest {
    pub target_role: ServerRole,
    pub uses: u32,
    pub expires_hours: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CreateInviteResponse {
    pub invite_id: String,
    pub invite_code: String,
    pub target_role: ServerRole,
    pub remaining_uses: u32,
    pub expires_at_ms: Option<i64>,
}

// ============================================================================
// Team RPCs
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CreateTeamRequest {
    pub link1: SignedTeamLink,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CreateTeamResponse {
    pub team_id: TeamId,
    pub merkle_root: MerkleRoot,
    pub merkle_leaf_index: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CommitTeamLinkRequest {
    pub team_id: TeamId,
    pub link: SignedTeamLink,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CommitTeamLinkResponse {
    pub merkle_root: MerkleRoot,
    pub merkle_leaf_index: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TeamSigChainResponse {
    pub team_id: TeamId,
    pub links: Vec<SignedTeamLink>,
    pub merkle_root: MerkleRoot,
    #[serde(default)]
    pub leaf_indices: Vec<u64>,
    #[serde(default)]
    pub inclusion_proofs: Vec<InclusionProof>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UserTeamMembership {
    pub team_id: TeamId,
    pub role: TeamRole,
    pub current_epoch: u32,
}

// ============================================================================
// Event Sync, Snapshots & Realtime Stream
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppendEventsRequest {
    pub space_id: SpaceId,
    pub events: Vec<SignedEncryptedEvent>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppendEventsResponse {
    pub predecessor: String,
    pub assigned_seqs: Vec<u64>,
    pub head_seq: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FetchEventsRequest {
    #[serde(default)]
    pub accept_erased: bool,
    pub space_id: SpaceId,
    pub after_seq: u64,
    pub limit: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FetchEventsResponse {
    #[serde(default)]
    pub erasures: Vec<SignedErasure>,
    pub events: Vec<SignedEncryptedEvent>,
    pub head_seq: u64,
    /// Hash of the event at `head_seq`, or zero when the log is empty.
    #[serde(default)]
    pub head_event_hash: Hash32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AllocateIssueSeqRequest {
    pub team_id: TeamId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AllocateIssueSeqResponse {
    pub issue_number: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UploadSnapshotRequest {
    pub space_id: SpaceId,
    pub up_to_seq: u64,
    pub epoch: u32,
    pub author_user_id: UserId,
    pub author_device_id: DeviceId,
    pub blob_hash: Hash32,
    pub signature: HybridSignature,
    #[serde(default)]
    pub team_link_seq: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SnapshotRecord {
    pub space_id: SpaceId,
    pub up_to_seq: u64,
    pub epoch: u32,
    pub author_user_id: UserId,
    pub author_device_id: DeviceId,
    pub blob_hash: Hash32,
    pub signature: HybridSignature,
    #[serde(default)]
    pub team_link_seq: u64,
}

// ============================================================================
// Sealed Inbox (Contact Requests & Direct Invites)
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InboxSendRequest {
    pub recipient_user_id: UserId,
    pub sealed: SealedBox,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InboxMessage {
    pub msg_id: u64,
    pub created_at_ms: i64,
    pub sealed: SealedBox,
}

// ============================================================================
// Ephemeral Chat & Realtime Push Frames (WebSocket over PQ-hybrid mTLS)
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RealtimeClientFrame {
    SubscribeSpace {
        space_id: SpaceId,
    },
    UnsubscribeSpace {
        space_id: SpaceId,
    },
    JoinEphemeralRoom {
        team_id: TeamId,
        room_hash: Hash32,
    },
    LeaveEphemeralRoom {
        team_id: TeamId,
        room_hash: Hash32,
    },
    EphemeralMessage {
        team_id: TeamId,
        room_hash: Hash32,
        epoch: u32,
        sender_user_id: UserId,
        sender_device_id: DeviceId,
        envelope: EncryptedEnvelope,
        signature: HybridSignature,
    },
    Ping,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RealtimeServerFrame {
    SpaceReady {
        space_id: SpaceId,
        seq: u64,
        hash: String,
        team_head: Option<(u64, String)>,
    },
    GitRefChanged {
        head: Box<SignedGitRefHead>,
        team_hash: String,
    },
    NewEvent {
        previous_hash: String,
        team_hash: Option<String>,
        event: SignedEncryptedEvent,
    },
    TeamMembershipChanged {
        team_id: TeamId,
        new_sigchain_seq: u64,
    },
    TeamAccessRevoked {
        team_id: TeamId,
    },
    DirectDelivery {
        delivery: Box<DirectDelivery>,
    },
    NewInboxMessage {
        msg_id: u64,
    },
    EphemeralBroadcast {
        team_head: (u64, String),
        sender_hash: String,
        team_id: TeamId,
        room_hash: Hash32,
        epoch: u32,
        sender_user_id: UserId,
        sender_device_id: DeviceId,
        envelope: EncryptedEnvelope,
        signature: HybridSignature,
    },
    EphemeralPresence {
        team_id: TeamId,
        room_hash: Hash32,
        active_users: Vec<UserId>,
    },
    Pong,
}

// ============================================================================
// Git CAS Refs & Merkle Proofs
// ============================================================================

/// The head and refs are read under one store lock. The head is a cache
/// validator only. Clients must independently verify the team chain.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GitRefsResponse {
    pub team_seq: u64,
    pub team_hash: String,
    pub refs: Vec<SignedGitRefHead>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GitCasRefRequest {
    pub expected_version: u64,
    pub new_head: SignedGitRefHead,
    /// Opaque pack hashes for reachability accounting. Legacy clients omit this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack_chain: Option<Vec<Hash32>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GitCasRefResponse {
    pub accepted: bool,
    pub current_version: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MerkleProofResponse {
    pub root: MerkleRoot,
    pub inclusion: Option<InclusionProof>,
    pub consistency: Option<ConsistencyProof>,
}

// Re-export OPRF wire structs for convenience.
pub type OprfEvalRequest = BlindedInviteRequest;
pub type OprfEvalResponse = BlindedInviteResponse;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceProvisionBundle {
    pub user_id: UserId,
    pub new_device: DevicePublicBundle,
    pub sas_code: String,
}

/// Separate from space events. Only the two participants have a sealed copy.
#[derive(Serialize, Deserialize)]
pub struct DirectRecord {
    pub sender: UserId,
    pub device: DeviceId,
    pub recipient: UserId,
    pub profile: bool,
    pub outgoing: SealedBox,
    pub incoming: SealedBox,
}

#[derive(Serialize, Deserialize)]
pub struct DirectQuery {
    pub peer: UserId,
    pub profile: bool,
    pub after: u64,
    pub attachment: Option<u64>,
}

/// The predecessor belongs to this conversation. IDs themselves are global.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct DirectReceipt {
    pub id: u64,
    pub previous: u64,
}

/// History returns only the caller's sealed copy. Never cache attachments with pages.
#[derive(Serialize, Deserialize)]
pub struct DirectHistoryRecord {
    /// Current head at read time, used only to invalidate a cached verified signer.
    pub sender_head: Hash32,
    pub sender: UserId,
    pub device: DeviceId,
    pub recipient: UserId,
    pub profile: bool,
    pub sealed: SealedBox,
}

/// One participant's sealed copy. Attachment ciphertext stays on the server.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DirectDelivery {
    pub receipt: DirectReceipt,
    pub sender: UserId,
    pub device: DeviceId,
    pub recipient: UserId,
    pub profile: bool,
    pub sender_head: Hash32,
    pub sealed: SealedBox,
}

#[derive(Serialize, Deserialize)]
pub struct DirectSend {
    pub record: DirectRecord,
    pub attachment: Option<EncryptedEnvelope>,
    pub sender_head: Hash32,
    pub recipient_head: Hash32,
}

/// Owner-only storage operations. Byte values use zero for unlimited/disabled.
#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum StorageAdmin {
    Report,
    Quota { space: String, bytes: u64 },
    Policy { grace_days: u32, warn_bytes: u64 },
    Preview,
    Collect,
}

pub const ERASE_DOMAIN: &str = "encollab-v1-history-erasure";

/// A separate authorization for replacing encrypted bodies with signed headers.
/// Neither entity identifiers nor plaintext are disclosed.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Erasure {
    pub space: SpaceId,
    pub user: UserId,
    pub device: DeviceId,
    pub team_seq: u64,
    pub head: u64,
    pub through: u64,
    pub days: u32,
    pub events: Vec<(u64, Hash32)>,
    pub files: Vec<Hash32>,
    pub snapshots: Vec<Hash32>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignedErasure {
    pub plan: Erasure,
    pub signature: HybridSignature,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum HistoryRequest {
    Inspect { space: SpaceId, days: u32 },
    Preview(Erasure),
    Apply(SignedErasure),
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct HistoryReport {
    pub head: u64,
    pub through: u64,
    pub snapshots: Vec<Hash32>,
    pub eligible_files: Vec<Hash32>,
    pub chunks: u64,
    pub bytes: u64,
    pub events: u64,
    pub bodies: u64,
}
