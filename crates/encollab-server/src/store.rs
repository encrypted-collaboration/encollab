mod storage;
mod history;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use rand_core::{OsRng, RngCore};
use rusqlite::{params, Connection, OptionalExtension};
use thiserror::Error;

use encollab_crypto::tls::{cert_pem_leaf_hash, ClusterCa};
use encollab_crypto::{
    from_cbor, generate_invite_code, to_cbor, verify_invite_challenge_tag,
    verify_invite_challenge_tag_bound, ConsistencyProof, DeviceId, Hash32, InclusionProof,
    InviteOprfServerKey, MerkleLog, MerkleRoot, SealedBox, ServerRole, SignedTeamLink,
    SignedUserLink, TeamId, TeamRole, UserId, VerifiedTeamState, VerifiedUserState,
};
use encollab_proto::{
    git_ref_sig_input, hlc_too_far_ahead, snapshot_sig_input, AdminTeamSummary, AdminUserSummary,
    GitCasRefRequest, GitCasRefResponse, InboxMessage, SignedEncryptedEvent, SignedGitRefHead,
    SnapshotRecord, SpaceId, UserTeamMembership, GIT_REF_DOMAIN, SNAPSHOT_DOMAIN,
};

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("crypto error: {0}")]
    Crypto(#[from] encollab_crypto::CryptoError),
    #[error("unauthorized: {0}")]
    Unauthorized(String),
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("bad request: {0}")]
    BadRequest(String),
    #[error("conflict: {0}")]
    Conflict(String),
}

pub type StoreResult<T> = Result<T, StoreError>;

#[derive(Clone, Debug)]
pub struct InviteRecord {
    pub invite_id: String,
    pub target_role: ServerRole,
    pub remaining_uses: i64,
    pub expires_at_ms: Option<i64>,
    pub disabled: bool,
    pub created_at_ms: i64,
}

struct PendingChallenge {
    created_at_ms: i64,
}

pub struct ServerStore {
    conn: Mutex<Connection>,
    blobs_dir: PathBuf,
    merkle: Mutex<MerkleLog>,
    signing_keys: Mutex<HashMap<(UserId, DeviceId), (String, encollab_crypto::HybridSignPublicKey)>>,
    oprf_key: InviteOprfServerKey,
    ca: ClusterCa,
    server_cert_pem: String,
    server_key_pem: String,
    server_leaf_cert_hash: [u8; 32],
    pair_rooms: Mutex<HashMap<String, PairRoom>>,
    challenges: Mutex<HashMap<[u8; 32], PendingChallenge>>,
}

impl ServerStore {
    pub fn open(data_dir: &Path, dns_names: &[String]) -> StoreResult<Arc<Self>> {
        fs::create_dir_all(data_dir)?;
        let blobs_dir = data_dir.join("blobs");
        fs::create_dir_all(&blobs_dir)?;

        let db_path = data_dir.join("server.sqlite");
        let conn = Connection::open(db_path)?;
        conn.execute_batch(
            "PRAGMA auto_vacuum = INCREMENTAL;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = FULL;
             PRAGMA foreign_keys = ON;",
        )?;
        init_schema(&conn)?;
        storage::init(&conn)?;

        let (oprf_key, ca, server_cert_pem, server_key_pem) =
            load_or_init_secrets(&conn, dns_names)?;

        // Rebuild in-memory MerkleLog from persisted leaf hashes.
        let mut stmt =
            conn.prepare("SELECT leaf_hash FROM merkle_leaves ORDER BY leaf_index ASC")?;
        let leaf_hashes: Vec<Hash32> = stmt
            .query_map([], |row| {
                let bytes: Vec<u8> = row.get(0)?;
                Ok(bytes)
            })?
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .map(|b| {
                let arr: [u8; 32] = b.try_into().expect("32-byte merkle leaf hash");
                Hash32(arr)
            })
            .collect();
        drop(stmt);

        let server_leaf_cert_hash = cert_pem_leaf_hash(&server_cert_pem)?;
        Ok(Arc::new(Self {
            conn: Mutex::new(conn),
            blobs_dir,
            signing_keys: Mutex::new(HashMap::new()),
            merkle: Mutex::new(MerkleLog::from_leaf_hashes(leaf_hashes)),
            oprf_key,
            ca,
            server_cert_pem,
            server_key_pem,
            server_leaf_cert_hash,
            pair_rooms: Mutex::new(HashMap::new()),
            challenges: Mutex::new(HashMap::new()),
        }))
    }

    pub fn ca_cert_pem(&self) -> &str {
        &self.ca.ca_cert_pem
    }

    pub fn server_cert_pem(&self) -> &str {
        &self.server_cert_pem
    }

    pub fn server_key_pem(&self) -> &str {
        &self.server_key_pem
    }

    // ========================================================================
    // Root CLI: Invite Management (Zero plaintext stored!)
    // ========================================================================

    pub fn admin_create_invite(
        &self,
        target_role: ServerRole,
        uses: u32,
        expires_hours: Option<u64>,
    ) -> StoreResult<(String, String)> {
        let code = generate_invite_code();
        let verifier = self.oprf_key.compute_verifier_at_generation(&code)?;
        let invite_id = uuid::Uuid::new_v4().to_string();
        let now = Utc::now().timestamp_millis();
        let expires_at = expires_hours.map(|h| now + (h as i64) * 3_600_000);

        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO invites (invite_id, verifier_key, target_role, remaining_uses, expires_at_ms, disabled, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6)",
            params![
                invite_id,
                &verifier[..],
                role_to_str(target_role),
                uses as i64,
                expires_at,
                now
            ],
        )?;
        Ok((invite_id, code))
    }

    pub fn admin_list_invites(&self) -> StoreResult<Vec<InviteRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT invite_id, target_role, remaining_uses, expires_at_ms, disabled, created_at_ms
             FROM invites ORDER BY created_at_ms DESC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let role_s: String = r.get(1)?;
                Ok(InviteRecord {
                    invite_id: r.get(0)?,
                    target_role: str_to_role(&role_s),
                    remaining_uses: r.get(2)?,
                    expires_at_ms: r.get(3)?,
                    disabled: r.get::<_, i64>(4)? != 0,
                    created_at_ms: r.get(5)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn admin_disable_invites(&self, invite_id: Option<&str>) -> StoreResult<usize> {
        let conn = self.conn.lock().unwrap();
        let affected = match invite_id {
            Some(id) => conn.execute(
                "UPDATE invites SET disabled = 1 WHERE invite_id = ?1",
                params![id],
            )?,
            None => conn.execute("UPDATE invites SET disabled = 1 WHERE disabled = 0", [])?,
        };
        Ok(affected)
    }

    pub fn admin_delete_invite(&self, invite_id: &str) -> StoreResult<usize> {
        let conn = self.conn.lock().unwrap();
        Ok(conn.execute("DELETE FROM invites WHERE invite_id = ?1", params![invite_id])?)
    }

    pub fn admin_delete_expired_invites(&self) -> StoreResult<usize> {
        let conn = self.conn.lock().unwrap();
        // Match registration's strict expiry check. NULL means never expires.
        Ok(conn.execute(
            "DELETE FROM invites WHERE expires_at_ms < ?1",
            params![Utc::now().timestamp_millis()],
        )?)
    }

    // ========================================================================
    // OPRF Blind Eval & User Registration
    // ========================================================================

    pub fn oprf_blind_eval(&self, blinded_element: &[u8]) -> StoreResult<(Vec<u8>, Vec<u8>)> {
        let eval = self.oprf_key.blind_evaluate(blinded_element)?;
        let mut nonce = [0u8; 32];
        OsRng.fill_bytes(&mut nonce);
        let now = Utc::now().timestamp_millis();
        let mut ch = self.challenges.lock().unwrap();
        // Prune expired challenges (>5 min)
        ch.retain(|_, v| now - v.created_at_ms < 300_000);
        ch.insert(nonce, PendingChallenge { created_at_ms: now });
        Ok((eval, nonce.to_vec()))
    }

    pub fn register_user(
        &self,
        challenge_nonce: &[u8],
        invite_proof_tag: &[u8],
        link1: SignedUserLink,
    ) -> StoreResult<(
        UserId,
        DeviceId,
        ServerRole,
        String,
        String,
        MerkleRoot,
        u64,
    )> {
        let (csr, _) = encollab_crypto::tls::generate_client_mtls_csr()?;
        self.register_user_with_binding(challenge_nonce, invite_proof_tag, link1, false, &csr)
    }

    pub fn register_user_with_binding(
        &self,
        challenge_nonce: &[u8],
        invite_proof_tag: &[u8],
        link1: SignedUserLink,
        tls_cert_bound: bool,
        client_csr_pem: &str,
    ) -> StoreResult<(
        UserId,
        DeviceId,
        ServerRole,
        String,
        String,
        MerkleRoot,
        u64,
    )> {
        let nonce_arr: [u8; 32] = challenge_nonce
            .try_into()
            .map_err(|_| StoreError::BadRequest("invalid challenge_nonce length".into()))?;
        let tag_arr: [u8; 32] = invite_proof_tag
            .try_into()
            .map_err(|_| StoreError::BadRequest("invalid invite_proof_tag length".into()))?;

        // Consume challenge nonce (single use)
        let now = Utc::now().timestamp_millis();
        {
            let mut ch = self.challenges.lock().unwrap();
            let pending = ch.remove(&nonce_arr).ok_or_else(|| {
                StoreError::Unauthorized("invalid or expired challenge nonce".into())
            })?;
            if now - pending.created_at_ms > 300_000 {
                return Err(StoreError::Unauthorized("challenge nonce expired".into()));
            }
        }

        // Verify Link 1 cryptographically
        let verified_user = VerifiedUserState::verify_chain(None, &[link1.clone()])?;
        let user_id = verified_user.user_id;
        let (&device_id, _) = verified_user
            .active_devices
            .iter()
            .next()
            .ok_or_else(|| StoreError::BadRequest("missing eldest device".into()))?;

        let conn = self.conn.lock().unwrap();

        // Check active invites in constant-time against verifier_key
        let mut stmt = conn.prepare(
            "SELECT invite_id, verifier_key, target_role, remaining_uses, expires_at_ms
             FROM invites WHERE disabled = 0 AND remaining_uses > 0",
        )?;
        let candidates: Vec<(String, Vec<u8>, String, i64, Option<i64>)> = stmt
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut matched: Option<(String, ServerRole)> = None;
        for (iid, vbytes, role_s, _rem, exp) in candidates {
            if let Some(exp_ms) = exp {
                if now > exp_ms {
                    continue;
                }
            }
            if let Ok(v_arr) = <[u8; 32]>::try_from(vbytes.as_slice()) {
                let ok = if tls_cert_bound {
                    verify_invite_challenge_tag_bound(
                        &v_arr,
                        &nonce_arr,
                        link1.link_hash.as_bytes(),
                        device_id.as_bytes(),
                        &self.server_leaf_cert_hash,
                        &tag_arr,
                    )
                } else {
                    verify_invite_challenge_tag(
                        &v_arr,
                        &nonce_arr,
                        link1.link_hash.as_bytes(),
                        device_id.as_bytes(),
                        &tag_arr,
                    )
                };
                if ok {
                    matched = Some((iid, str_to_role(&role_s)));
                    break;
                }
            }
        }

        let (matched_invite_id, server_role) = matched
            .ok_or_else(|| StoreError::Unauthorized("invalid or expired invite code".into()))?;

        // Ensure user doesn't already exist
        let exists: Option<String> = conn
            .query_row(
                "SELECT user_id FROM users WHERE user_id = ?1",
                params![user_id.encode()],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_some() {
            return Err(StoreError::Conflict("user already registered".into()));
        }

        // Decrement invite remaining_uses
        conn.execute(
            "UPDATE invites SET remaining_uses = remaining_uses - 1 WHERE invite_id = ?1",
            params![matched_invite_id],
        )?;

        let link_bytes = to_cbor(&link1)?;
        let (merkle_root, leaf_idx) =
            self.append_merkle_leaf_locked(&conn, link1.link_hash.as_bytes())?;

        conn.execute(
            "INSERT INTO users (user_id, server_role, created_at_ms, bytes_used, sigchain_head_seq, sigchain_head_hash, deleted)
             VALUES (?1, ?2, ?3, ?4, 1, ?5, 0)",
            params![
                user_id.encode(),
                role_to_str(server_role),
                now,
                link_bytes.len() as i64,
                link1.link_hash.to_hex()
            ],
        )?;
        conn.execute(
            "INSERT INTO devices (device_id, user_id, revoked) VALUES (?1, ?2, 0)",
            params![device_id.encode(), user_id.encode()],
        )?;
        conn.execute(
            "INSERT INTO sigchain_links (entity_kind, entity_id, seq, link_hash, raw_link, merkle_leaf_index)
             VALUES ('user', ?1, 1, ?2, ?3, ?4)",
            params![user_id.encode(), link1.link_hash.to_hex(), link_bytes, leaf_idx as i64],
        )?;

        let cert_pem = self
            .ca
            .issue_device_cert_from_csr(&user_id, &device_id, client_csr_pem)?;
        Ok((
            user_id,
            device_id,
            server_role,
            cert_pem,
            String::new(),
            merkle_root,
            leaf_idx,
        ))
    }

    /// Unauthenticated account recovery using a ProvisionDevice link signed by the user's
    /// registered 24-word Backup Paper Key (`UserLinkSigner::PaperKey`).
    pub fn recover_user_with_paper_key(
        &self,
        user_id: &UserId,
        link: SignedUserLink,
        new_device_id: DeviceId,
        client_csr_pem: &str,
        tls_leaf_hash: Option<Hash32>,
    ) -> StoreResult<(ServerRole, MerkleRoot, u64, String, String)> {
        if let Some(bound) = tls_leaf_hash {
            if bound.as_bytes() != &self.server_leaf_cert_hash {
                return Err(StoreError::Unauthorized(
                    "recovery request is not bound to this server certificate".into(),
                ));
            }
        }
        let body = link.decode_body()?;
        if !matches!(body.signer, encollab_crypto::UserLinkSigner::PaperKey) {
            return Err(StoreError::Forbidden(
                "recovery link must be signed by PaperKey".into(),
            ));
        }
        if !matches!(
            body.payload,
            encollab_crypto::UserLinkPayload::ProvisionDevice { .. }
        ) {
            return Err(StoreError::BadRequest(
                "recovery link must be ProvisionDevice".into(),
            ));
        }

        let conn = self.conn.lock().unwrap();
        let role_s: String = conn
            .query_row(
                "SELECT server_role FROM users WHERE user_id = ?1 AND deleted = 0",
                params![user_id.encode()],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound("user not found".into()))?;
        let mut links = load_user_links_locked(&conn, user_id)?;
        links.push(link.clone());
        let verified = VerifiedUserState::verify_chain(Some(user_id), &links)?;
        if !verified.active_devices.contains_key(&new_device_id) {
            return Err(StoreError::BadRequest(
                "recovered device not active after chain verification".into(),
            ));
        }

        let link_bytes = to_cbor(&link)?;
        let (merkle_root, leaf_idx) =
            self.append_merkle_leaf_locked(&conn, link.link_hash.as_bytes())?;

        conn.execute(
            "INSERT INTO sigchain_links (entity_kind, entity_id, seq, link_hash, raw_link, merkle_leaf_index)
             VALUES ('user', ?1, ?2, ?3, ?4, ?5)",
            params![
                user_id.encode(),
                verified.head_seq as i64,
                link.link_hash.to_hex(),
                link_bytes,
                leaf_idx as i64
            ],
        )?;
        conn.execute(
            "UPDATE users SET sigchain_head_seq = ?1, sigchain_head_hash = ?2, bytes_used = bytes_used + ?3
             WHERE user_id = ?4",
            params![
                verified.head_seq as i64,
                verified.head_hash.to_hex(),
                link_bytes.len() as i64,
                user_id.encode()
            ],
        )?;
        conn.execute(
            "INSERT OR IGNORE INTO devices (device_id, user_id, revoked) VALUES (?1, ?2, 0)",
            params![new_device_id.encode(), user_id.encode()],
        )?;
        let cert_pem =
            self.ca
                .issue_device_cert_from_csr(user_id, &new_device_id, client_csr_pem)?;
        Ok((
            str_to_role(&role_s),
            merkle_root,
            leaf_idx,
            cert_pem,
            String::new(),
        ))
    }

    // ========================================================================
    // Identity & Auth Helpers
    // ========================================================================

    pub fn verify_active_device(
        &self,
        user_id: &UserId,
        device_id: &DeviceId,
    ) -> StoreResult<ServerRole> {
        let conn = self.conn.lock().unwrap();
        let row: Option<(String, i64, i64)> = conn
            .query_row(
                "SELECT u.server_role, u.deleted, d.revoked
                 FROM users u JOIN devices d ON d.user_id = u.user_id
                 WHERE u.user_id = ?1 AND d.device_id = ?2",
                params![user_id.encode(), device_id.encode()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        match row {
            Some((role_s, deleted, revoked)) if deleted == 0 && revoked == 0 => {
                Ok(str_to_role(&role_s))
            }
            _ => Err(StoreError::Unauthorized(
                "user or device revoked/deleted".into(),
            )),
        }
    }

    // ========================================================================
    // User SigChain Operations (Multi-device Provision / Revoke)
    // ========================================================================

    pub fn get_user_sigchain(
        &self,
        user_id: &UserId,
    ) -> StoreResult<(
        ServerRole,
        Vec<SignedUserLink>,
        MerkleRoot,
        Vec<u64>,
        Vec<InclusionProof>,
    )> {
        let conn = self.conn.lock().unwrap();
        let role_s: String = conn
            .query_row(
                "SELECT server_role FROM users WHERE user_id = ?1 AND deleted = 0",
                params![user_id.encode()],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound("user not found".into()))?;
        let links = load_user_links_locked(&conn, user_id)?;
        let leaf_indices = load_leaf_indices_locked(&conn, "user", &user_id.encode())?;
        let (root, proofs) = self.inclusion_proofs_locked(&leaf_indices)?;
        Ok((str_to_role(&role_s), links, root, leaf_indices, proofs))
    }

    pub fn commit_user_link(
        &self,
        caller_user_id: &UserId,
        target_user_id: &UserId,
        link: SignedUserLink,
        issue_cert_for_device: Option<DeviceId>,
        client_csr_pem: Option<&str>,
    ) -> StoreResult<(MerkleRoot, u64, Option<(String, String)>)> {
        if caller_user_id != target_user_id {
            return Err(StoreError::Forbidden(
                "cannot mutate another user's sigchain".into(),
            ));
        }
        let conn = self.conn.lock().unwrap();
        let mut links = load_user_links_locked(&conn, target_user_id)?;
        links.push(link.clone());
        let verified = VerifiedUserState::verify_chain(Some(target_user_id), &links)?;

        let link_bytes = to_cbor(&link)?;
        let (merkle_root, leaf_idx) =
            self.append_merkle_leaf_locked(&conn, link.link_hash.as_bytes())?;

        conn.execute(
            "INSERT INTO sigchain_links (entity_kind, entity_id, seq, link_hash, raw_link, merkle_leaf_index)
             VALUES ('user', ?1, ?2, ?3, ?4, ?5)",
            params![
                target_user_id.encode(),
                verified.head_seq as i64,
                link.link_hash.to_hex(),
                link_bytes,
                leaf_idx as i64
            ],
        )?;
        conn.execute(
            "UPDATE users SET sigchain_head_seq = ?1, sigchain_head_hash = ?2, bytes_used = bytes_used + ?3
             WHERE user_id = ?4",
            params![
                verified.head_seq as i64,
                verified.head_hash.to_hex(),
                link_bytes.len() as i64,
                target_user_id.encode()
            ],
        )?;

        // Sync active & revoked devices table
        for did in verified.active_devices.keys() {
            conn.execute(
                "INSERT OR IGNORE INTO devices (device_id, user_id, revoked) VALUES (?1, ?2, 0)",
                params![did.encode(), target_user_id.encode()],
            )?;
        }
        for did in &verified.revoked_devices {
            conn.execute(
                "UPDATE devices SET revoked = 1 WHERE device_id = ?1 AND user_id = ?2",
                params![did.encode(), target_user_id.encode()],
            )?;
        }

        let issued_cert = if let Some(new_did) = issue_cert_for_device {
            if !verified.active_devices.contains_key(&new_did) {
                return Err(StoreError::BadRequest(
                    "requested cert for non-active device".into(),
                ));
            }
            let csr = client_csr_pem.ok_or_else(|| {
                StoreError::BadRequest("client CSR required to issue a device certificate".into())
            })?;
            let cert_pem = self
                .ca
                .issue_device_cert_from_csr(target_user_id, &new_did, csr)?;
            Some((cert_pem, String::new()))
        } else {
            None
        };

        Ok((merkle_root, leaf_idx, issued_cert))
    }

    // ========================================================================
    // Owner Admin RPCs (Strict Zero-Knowledge: IDs, Timestamps, Bytes Only)
    // ========================================================================

    pub fn admin_list_users(&self) -> StoreResult<Vec<AdminUserSummary>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT u.user_id, u.server_role, u.created_at_ms, u.bytes_used,
                    (SELECT COUNT(*) FROM devices d WHERE d.user_id = u.user_id AND d.revoked = 0)
             FROM users u WHERE u.deleted = 0 ORDER BY u.created_at_ms ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let uid_s: String = r.get(0)?;
                let role_s: String = r.get(1)?;
                Ok((
                    uid_s,
                    role_s,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for (uid_s, role_s, created_at_ms, bytes_used, active_devices) in rows {
            out.push(AdminUserSummary {
                user_id: UserId::decode(&uid_s)?,
                server_role: str_to_role(&role_s),
                created_at_ms,
                bytes_used: bytes_used.max(0) as u64,
                active_devices: active_devices.max(0) as u32,
            });
        }
        Ok(out)
    }

    pub fn admin_list_teams(&self) -> StoreResult<Vec<AdminTeamSummary>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT t.team_id, t.created_at_ms, t.bytes_used, t.current_epoch,
                    (SELECT COUNT(*) FROM team_members tm WHERE tm.team_id = t.team_id)
             FROM teams t WHERE t.deleted = 0 ORDER BY t.created_at_ms ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for (tid_s, created_at_ms, bytes_used, current_epoch, member_count) in rows {
            out.push(AdminTeamSummary {
                team_id: TeamId::decode(&tid_s)?,
                created_at_ms,
                bytes_used: bytes_used.max(0) as u64,
                member_count: member_count.max(0) as u32,
                current_epoch: current_epoch.max(1) as u32,
            });
        }
        Ok(out)
    }

    pub fn admin_set_user_role(&self, target: &UserId, new_role: ServerRole) -> StoreResult<()> {
        let conn = self.conn.lock().unwrap();
        let n = conn.execute(
            "UPDATE users SET server_role = ?1 WHERE user_id = ?2 AND deleted = 0",
            params![role_to_str(new_role), target.encode()],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound("user not found".into()));
        }
        Ok(())
    }

    pub fn admin_delete_user(&self, target: &UserId) -> StoreResult<()> {
        let conn = self.conn.lock().unwrap();
        let n = conn.execute(
            "UPDATE users SET deleted = 1 WHERE user_id = ?1",
            params![target.encode()],
        )?;
        conn.execute(
            "UPDATE devices SET revoked = 1 WHERE user_id = ?1",
            params![target.encode()],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound("user not found".into()));
        }
        Ok(())
    }

    pub fn admin_delete_team(&self, target: &TeamId) -> StoreResult<()> {
        let conn = self.conn.lock().unwrap();
        let n = conn.execute(
            "UPDATE teams SET deleted = 1 WHERE team_id = ?1",
            params![target.encode()],
        )?;
        conn.execute(
            "DELETE FROM team_members WHERE team_id = ?1",
            params![target.encode()],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound("team not found".into()));
        }
        Ok(())
    }

    // ========================================================================
    // Teams & Team SigChain
    // ========================================================================

    pub fn create_team(
        &self,
        creator_user_id: &UserId,
        creator_role: ServerRole,
        link1: SignedTeamLink,
    ) -> StoreResult<(TeamId, MerkleRoot, u64)> {
        if !matches!(creator_role, ServerRole::Super | ServerRole::Owner) {
            return Err(StoreError::Forbidden(
                "only super or owner users may create teams".into(),
            ));
        }
        let body = link1.decode_body()?;
        if &body.author_user_id != creator_user_id {
            return Err(StoreError::Forbidden(
                "team link 1 author must match authenticated user".into(),
            ));
        }

        let conn = self.conn.lock().unwrap();
        let user_states = load_user_states_for_ids_locked(&conn, &[body.author_user_id])?;
        let verified = VerifiedTeamState::verify_chain(None, &[link1.clone()], |uid, did| {
            user_states.get(uid).and_then(|u| u.device_sign_key(did))
        })?;
        let team_id = verified.team_id;

        let link_bytes = to_cbor(&link1)?;
        let now = Utc::now().timestamp_millis();
        let (merkle_root, leaf_idx) =
            self.append_merkle_leaf_locked(&conn, link1.link_hash.as_bytes())?;

        conn.execute(
            "INSERT INTO teams (team_id, created_by_user_id, created_at_ms, bytes_used, sigchain_head_seq, sigchain_head_hash, current_epoch, event_seq_counter, issue_seq_counter, deleted)
             VALUES (?1, ?2, ?3, ?4, 1, ?5, 1, 0, 0, 0)",
            params![
                team_id.encode(),
                creator_user_id.encode(),
                now,
                link_bytes.len() as i64,
                link1.link_hash.to_hex()
            ],
        )?;
        conn.execute(
            "INSERT INTO team_members (team_id, user_id, role, added_at_ms) VALUES (?1, ?2, 'admin', ?3)",
            params![team_id.encode(), creator_user_id.encode(), now],
        )?;
        conn.execute(
            "INSERT INTO sigchain_links (entity_kind, entity_id, seq, link_hash, raw_link, merkle_leaf_index)
             VALUES ('team', ?1, 1, ?2, ?3, ?4)",
            params![team_id.encode(), link1.link_hash.to_hex(), link_bytes, leaf_idx as i64],
        )?;

        Ok((team_id, merkle_root, leaf_idx))
    }

    /// Commits a new Team SigChain link (AddMember / ChangeRole / RemoveMember / RotateKey).
    /// Returns `(merkle_root, leaf_idx, new_seq, removed_users)`.
    pub fn commit_team_link(
        &self,
        caller_user_id: &UserId,
        team_id: &TeamId,
        link: SignedTeamLink,
    ) -> StoreResult<(MerkleRoot, u64, u64, Vec<UserId>)> {
        let body = link.decode_body()?;
        if &body.author_user_id != caller_user_id {
            return Err(StoreError::Forbidden(
                "team link author must match authenticated user".into(),
            ));
        }

        let conn = self.conn.lock().unwrap();
        let existing_links = load_team_links_locked(&conn, team_id)?;
        if existing_links.is_empty() {
            return Err(StoreError::NotFound("team not found".into()));
        }

        // Collect all user_ids referenced as authors in existing + new link
        let mut author_ids = Vec::new();
        for l in &existing_links {
            author_ids.push(l.decode_body()?.author_user_id);
        }
        author_ids.push(body.author_user_id);
        let user_states = load_user_states_for_ids_locked(&conn, &author_ids)?;

        let prev_state =
            VerifiedTeamState::verify_chain(Some(team_id), &existing_links, |uid, did| {
                user_states.get(uid).and_then(|u| u.device_sign_key(did))
            })?;

        let mut all_links = existing_links;
        all_links.push(link.clone());
        let next_state = VerifiedTeamState::verify_chain(Some(team_id), &all_links, |uid, did| {
            user_states.get(uid).and_then(|u| u.device_sign_key(did))
        })?;

        let removed_users: Vec<UserId> = prev_state
            .members
            .keys()
            .filter(|uid| !next_state.members.contains_key(*uid))
            .copied()
            .collect();

        let link_bytes = to_cbor(&link)?;
        let now = Utc::now().timestamp_millis();
        let (merkle_root, leaf_idx) =
            self.append_merkle_leaf_locked(&conn, link.link_hash.as_bytes())?;

        conn.execute(
            "INSERT INTO sigchain_links (entity_kind, entity_id, seq, link_hash, raw_link, merkle_leaf_index)
             VALUES ('team', ?1, ?2, ?3, ?4, ?5)",
            params![
                team_id.encode(),
                next_state.head_seq as i64,
                link.link_hash.to_hex(),
                link_bytes,
                leaf_idx as i64
            ],
        )?;
        conn.execute(
            "UPDATE teams SET sigchain_head_seq = ?1, sigchain_head_hash = ?2, current_epoch = ?3, bytes_used = bytes_used + ?4
             WHERE team_id = ?5",
            params![
                next_state.head_seq as i64,
                next_state.head_hash.to_hex(),
                next_state.current_ptk_gen as i64,
                link_bytes.len() as i64,
                team_id.encode()
            ],
        )?;

        // Rebuild team_members index to match verified SigChain exactly
        conn.execute(
            "DELETE FROM team_members WHERE team_id = ?1",
            params![team_id.encode()],
        )?;
        for (uid, role) in &next_state.members {
            conn.execute(
                "INSERT INTO team_members (team_id, user_id, role, added_at_ms) VALUES (?1, ?2, ?3, ?4)",
                params![team_id.encode(), uid.encode(), team_role_to_str(*role), now],
            )?;
        }

        Ok((merkle_root, leaf_idx, next_state.head_seq, removed_users))
    }

    pub fn get_team_sigchain(
        &self,
        caller_user_id: &UserId,
        caller_server_role: ServerRole,
        team_id: &TeamId,
    ) -> StoreResult<(
        Vec<SignedTeamLink>,
        MerkleRoot,
        Vec<u64>,
        Vec<InclusionProof>,
    )> {
        let conn = self.conn.lock().unwrap();
        let deleted: Option<i64> = conn
            .query_row(
                "SELECT deleted FROM teams WHERE team_id = ?1",
                params![team_id.encode()],
                |r| r.get(0),
            )
            .optional()?;
        if deleted != Some(0) {
            return Err(StoreError::NotFound("team not found".into()));
        }
        if caller_server_role != ServerRole::Owner
            && get_team_member_role_locked(&conn, team_id, caller_user_id)?.is_none()
        {
            return Err(StoreError::Forbidden("not a member of this team".into()));
        }
        let links = load_team_links_locked(&conn, team_id)?;
        let leaf_indices = load_leaf_indices_locked(&conn, "team", &team_id.encode())?;
        let (root, proofs) = self.inclusion_proofs_locked(&leaf_indices)?;
        Ok((links, root, leaf_indices, proofs))
    }

    pub fn list_user_teams(&self, user_id: &UserId) -> StoreResult<Vec<UserTeamMembership>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT tm.team_id, tm.role, t.current_epoch
             FROM team_members tm JOIN teams t ON t.team_id = tm.team_id
             WHERE tm.user_id = ?1 AND t.deleted = 0",
        )?;
        let rows = stmt
            .query_map(params![user_id.encode()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::new();
        for (tid_s, role_s, epoch) in rows {
            out.push(UserTeamMembership {
                team_id: TeamId::decode(&tid_s)?,
                role: str_to_team_role(&role_s),
                current_epoch: epoch as u32,
            });
        }
        Ok(out)
    }

    pub fn check_space_access(
        &self,
        caller: &UserId,
        space_id: &SpaceId,
        require_write: bool,
    ) -> StoreResult<()> {
        let conn = self.conn.lock().unwrap();
        check_space_access_locked(&conn, caller, space_id, require_write)
    }

    // ========================================================================
    // Event Log, Issue Sequence Allocator & Snapshots
    // ========================================================================

    pub fn ephemeral_checkpoint(&self, user: &UserId, device: &DeviceId, team: TeamId)
        -> StoreResult<((u64, String), String)> {
        let conn = self.conn.lock().unwrap();
        check_space_access_locked(&conn, user, &SpaceId::Team(team), true)?;
        let hash = conn.query_row(
            "SELECT u.sigchain_head_hash FROM users u JOIN devices d ON d.user_id=u.user_id
             WHERE u.user_id=?1 AND d.device_id=?2 AND d.revoked=0 AND u.deleted=0",
            params![user.encode(), device.encode()], |r| r.get(0))?;
        Ok((Self::team_checkpoint(&conn, team)?, hash))
    }

    fn team_checkpoint(conn: &Connection, id: TeamId) -> StoreResult<(u64, String)> {
        Ok(conn.query_row(
            "SELECT sigchain_head_seq, sigchain_head_hash FROM teams WHERE team_id=?1 AND deleted=0",
            params![id.encode()], |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }

    // Sample after registering the subscription. Concurrent appends may also
    // arrive as frames, but there is no gap between the snapshot and the stream.
    pub fn space_checkpoint(&self, caller: &UserId, space: SpaceId)
        -> StoreResult<encollab_proto::RealtimeServerFrame> {
        let conn = self.conn.lock().unwrap();
        check_space_access_locked(&conn, caller, &space, false)?;
        let (seq, hash) = conn.query_row(
            "SELECT seq, event_hash FROM space_events WHERE space_id=?1 ORDER BY seq DESC LIMIT 1",
            params![space.as_str_id()], |r| Ok((r.get(0)?, r.get(1)?)),
        ).optional()?.unwrap_or((0, Hash32::ZERO.to_hex()));
        let team_head = match space {
            SpaceId::Team(id) => Some(Self::team_checkpoint(&conn, id)?),
            SpaceId::Personal(_) => None,
        };
        Ok(encollab_proto::RealtimeServerFrame::SpaceReady { space_id:space, seq, hash, team_head })
    }

    pub fn append_events(
        &self, caller: &UserId, caller_device: &DeviceId, space_id: &SpaceId,
        events: Vec<SignedEncryptedEvent>,
    ) -> StoreResult<(Vec<SignedEncryptedEvent>, u64)> {
        let (events, seq, ..) = self.append_for_delivery(caller, caller_device, space_id, events)?;
        Ok((events, seq))
    }

    pub fn append_for_delivery(
        &self,
        caller: &UserId,
        caller_device: &DeviceId,
        space_id: &SpaceId,
        mut events: Vec<SignedEncryptedEvent>,
    ) -> StoreResult<(Vec<SignedEncryptedEvent>, u64, String, Option<String>)> {
        let mut db = self.conn.lock().unwrap();
        let conn = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        check_space_access_locked(&conn, caller, space_id, true)?;

        let space_key = space_id.as_str_id();
        let mut head_seq: u64 = conn
            .query_row(
                "SELECT COALESCE(MAX(seq), 0) FROM space_events WHERE space_id = ?1",
                params![space_key],
                |r| r.get::<_, i64>(0),
            )?
            .max(0) as u64;

        let now = Utc::now().timestamp_millis();
        let mut total_bytes: i64 = 0;

        let previous_hash = if head_seq == 0 { Hash32::ZERO.to_hex() } else {
            conn.query_row("SELECT event_hash FROM space_events WHERE space_id=?1 AND seq=?2",
                params![space_key, head_seq], |r| r.get(0))?
        };
        let team_hash = match space_id {
            SpaceId::Team(id) => Some(Self::team_checkpoint(&conn, *id)?.1),
            SpaceId::Personal(_) => None,
        };

        // This also covers databases created before counter enforcement. Use
        // the per-author index, not a scan of the entire encrypted log.
        let previous: Option<Vec<u8>> = conn.query_row(
            "SELECT raw_event FROM space_events WHERE space_id = ?1 AND author_device_id = ?2
             ORDER BY seq DESC LIMIT 1",
            params![space_key, caller_device.encode()], |r| r.get(0),
        ).optional()?;
        let mut last_counter = match previous {
            Some(raw) => from_cbor::<SignedEncryptedEvent>(&raw)?.header.author_seq,
            None => 0,
        };
        for ev in &mut events {
            if &ev.header.space_id != space_id {
                return Err(StoreError::BadRequest("event space_id mismatch".into()));
            }
            if &ev.header.author_user_id != caller || &ev.header.author_device_id != caller_device {
                return Err(StoreError::Forbidden(
                    "event author does not match authenticated mTLS identity".into(),
                ));
            }
            self.verify_event_locked(&conn, space_id, ev)?;
            if ev.header.author_seq <= last_counter {
                return Err(StoreError::Conflict("author counter already used; sync and retry".into()));
            }
            last_counter = ev.header.author_seq;
            head_seq += 1;
            ev.seq = head_seq;
            let raw = to_cbor(ev)?;
            total_bytes += raw.len() as i64;
            conn.execute(
                "INSERT INTO space_events (space_id, seq, epoch, author_device_id, event_hash, raw_event, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    space_key,
                    ev.seq as i64,
                    ev.header.epoch as i64,
                    ev.header.author_device_id.encode(),
                    ev.event_hash.to_hex(),
                    raw,
                    now
                ],
            )?;
        }

        add_space_bytes_locked(&conn, space_id, total_bytes)?;
        conn.commit()?;
        Ok((events, head_seq, previous_hash, team_hash))
    }

    pub fn fetch_events(
        &self,
        caller: &UserId,
        space_id: &SpaceId,
        after_seq: u64,
        limit: u32,
    ) -> StoreResult<(Vec<SignedEncryptedEvent>, u64, Hash32)> {
        let conn = self.conn.lock().unwrap();
        check_space_access_locked(&conn, caller, space_id, false)?;

        let space_key = space_id.as_str_id();
        let head_seq: u64 = conn
            .query_row(
                "SELECT COALESCE(MAX(seq), 0) FROM space_events WHERE space_id = ?1",
                params![space_key],
                |r| r.get::<_, i64>(0),
            )?
            .max(0) as u64;
        let head_event_hash = if head_seq == 0 {
            Hash32::ZERO
        } else {
            let hash: String = conn.query_row(
                "SELECT event_hash FROM space_events WHERE space_id=?1 AND seq=?2",
                params![space_key, head_seq], |r| r.get(0))?;
            Hash32::from_hex(&hash)?
        };

        let capped = limit.clamp(1, 500) as i64;
        let mut stmt = conn.prepare(
            "SELECT raw_event FROM space_events WHERE space_id = ?1 AND seq > ?2 ORDER BY seq ASC LIMIT ?3",
        )?;
        let raws: Vec<Vec<u8>> = stmt
            .query_map(params![space_key, after_seq as i64, capped], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);
        drop(conn);
        let mut events = Vec::with_capacity(raws.len());
        for raw in raws {
            events.push(from_cbor(&raw)?);
        }
        Ok((events, head_seq, head_event_hash))
    }

    pub fn allocate_issue_seq(&self, caller: &UserId, team_id: &TeamId) -> StoreResult<u64> {
        let conn = self.conn.lock().unwrap();
        check_space_access_locked(&conn, caller, &SpaceId::Team(*team_id), true)?;
        conn.execute(
            "UPDATE teams SET issue_seq_counter = issue_seq_counter + 1 WHERE team_id = ?1",
            params![team_id.encode()],
        )?;
        let seq: i64 = conn.query_row(
            "SELECT issue_seq_counter FROM teams WHERE team_id = ?1",
            params![team_id.encode()],
            |r| r.get(0),
        )?;
        Ok(seq as u64)
    }

    pub fn allocate_pr_seq(&self, caller: &UserId, team_id: &TeamId) -> StoreResult<u64> {
        let conn = self.conn.lock().unwrap();
        check_space_access_locked(&conn, caller, &SpaceId::Team(*team_id), true)?;
        conn.execute(
            "UPDATE teams SET pr_seq_counter = pr_seq_counter + 1 WHERE team_id = ?1",
            params![team_id.encode()],
        )?;
        let seq: i64 = conn.query_row(
            "SELECT pr_seq_counter FROM teams WHERE team_id = ?1",
            params![team_id.encode()],
            |r| r.get(0),
        )?;
        Ok(seq as u64)
    }

    pub fn save_snapshot(&self, caller: &UserId, rec: SnapshotRecord) -> StoreResult<()> {
        let mut db = self.conn.lock().unwrap();
        let conn = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        check_space_access_locked(&conn, caller, &rec.space_id, true)?;
        self.verify_snapshot_locked(&conn, &rec)?;
        let raw = to_cbor(&rec)?;
        let now = Utc::now().timestamp_millis();
        conn.execute(
            "INSERT INTO space_snapshots (space_id, up_to_seq, epoch, raw_record, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                rec.space_id.as_str_id(),
                rec.up_to_seq as i64,
                rec.epoch as i64,
                raw,
                now
            ],
        )?;
        conn.execute(
            "DELETE FROM managed_packs WHERE space=? AND hash=?",
            params![rec.space_id.as_str_id(), rec.blob_hash.to_hex()],
        )?;
        conn.commit()?;
        Ok(())
    }

    pub fn get_latest_snapshot(
        &self,
        caller: &UserId,
        space_id: &SpaceId,
    ) -> StoreResult<Option<SnapshotRecord>> {
        let conn = self.conn.lock().unwrap();
        check_space_access_locked(&conn, caller, space_id, false)?;
        let raw: Option<Vec<u8>> = conn
            .query_row(
                "SELECT raw_record FROM space_snapshots WHERE space_id = ?1 ORDER BY up_to_seq DESC LIMIT 1",
                params![space_id.as_str_id()],
                |r| r.get(0),
            )
            .optional()?;
        match raw {
            Some(bytes) => Ok(Some(from_cbor(&bytes)?)),
            None => Ok(None),
        }
    }

    // ========================================================================
    // Content-Addressed Encrypted Blob Store
    // ========================================================================

    pub fn put_blob(
        &self,
        caller: &UserId,
        space_id: &SpaceId,
        expected_hash: &Hash32,
        data: &[u8],
    ) -> StoreResult<()> {
        self.put_typed_blob(caller, space_id, expected_hash, data, false, false, false)
    }

    pub(crate) fn put_typed_blob(
        &self,
        caller: &UserId,
        space_id: &SpaceId,
        expected_hash: &Hash32,
        data: &[u8],
        git: bool,
        file: bool,
        snapshot: bool,
    ) -> StoreResult<()> {
        let actual = Hash32(*blake3::hash(data).as_bytes());
        if &actual != expected_hash {
            return Err(StoreError::BadRequest("blob content hash mismatch".into()));
        }

        self.check_space_access(caller, space_id, true)?;
        let hex_hash = expected_hash.to_hex();
        let path = self.blob_path(&hex_hash);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        // Stage outside the SQLite lock. Never expose an incomplete blob.
        struct Staged(PathBuf);
        impl Drop for Staged {
            fn drop(&mut self) {
                let _ = fs::remove_file(&self.0);
            }
        }
        let staged = if path.exists() {
            None
        } else {
            let tmp = Staged(path.with_extension(uuid::Uuid::new_v4().to_string()));
            fs::write(&tmp.0, data)?;
            Some(tmp)
        };
        let mut db = self.conn.lock().unwrap();
        let conn = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        check_space_access_locked(&conn, caller, space_id, true)?;
        let inserted = conn.execute(
            "INSERT OR IGNORE INTO blobs (blob_hash, space_id, size_bytes, created_at_ms)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                hex_hash,
                space_id.as_str_id(),
                data.len() as i64,
                Utc::now().timestamp_millis()
            ],
        )?;
        if inserted > 0 {
            add_space_bytes_locked(&conn, space_id, data.len() as i64)?;
        }
        if (file || snapshot) && inserted > 0 {
            conn.execute(
                "INSERT INTO file_objects VALUES(?,?,?)",
                params![space_id.as_str_id(), hex_hash, snapshot],
            )?;
        } else if !file && !snapshot {
            conn.execute(
                "DELETE FROM file_objects WHERE space=? AND hash=?",
                params![space_id.as_str_id(), hex_hash],
            )?;
        }
        if git && inserted > 0 && matches!(space_id, SpaceId::Team(_)) {
            conn.execute(
                "INSERT INTO managed_packs(space,hash,retired) VALUES(?,?,?)",
                params![
                    space_id.as_str_id(),
                    hex_hash,
                    Utc::now().timestamp_millis()
                ],
            )?;
        } else if !git {
            // A general blob is never eligible for Git collection.
            conn.execute(
                "DELETE FROM managed_packs WHERE space=? AND hash=?",
                params![space_id.as_str_id(), hex_hash],
            )?;
        }
        if !path.exists() {
            if let Some(tmp) = staged.as_ref() {
                fs::rename(&tmp.0, &path)?;
            } else {
                fs::write(&path, data)?;
            }
        }
        conn.commit()?;
        Ok(())
    }

    pub fn get_blob(
        &self,
        caller: &UserId,
        space_id: &SpaceId,
        hash: &Hash32,
    ) -> StoreResult<Vec<u8>> {
        let conn = self.conn.lock().unwrap();
        check_space_access_locked(&conn, caller, space_id, false)?;

        let hex_hash = hash.to_hex();
        let exists: Option<i64> = conn
            .query_row(
                "SELECT size_bytes FROM blobs WHERE blob_hash = ?1 AND space_id = ?2",
                params![hex_hash, space_id.as_str_id()],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(StoreError::NotFound("blob not found in space".into()));
        }
        drop(conn);
        let path = self.blob_path(&hex_hash);
        Ok(fs::read(path)?)
    }

    fn blob_path(&self, hex_hash: &str) -> PathBuf {
        self.blobs_dir
            .join(&hex_hash[0..2])
            .join(&hex_hash[2..4])
            .join(hex_hash)
    }

    // ========================================================================
    // Git Atomic CAS Refs
    // ========================================================================

    pub fn git_cas_update_ref(
        &self,
        caller: &UserId,
        caller_device: &DeviceId,
        req: GitCasRefRequest,
    ) -> StoreResult<(GitCasRefResponse, String)> {
        let mut db = self.conn.lock().unwrap();
        let conn = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let team_id = req.new_head.team_id;
        check_space_access_locked(&conn, caller, &SpaceId::Team(team_id), true)?;

        if &req.new_head.author_user_id != caller || &req.new_head.author_device_id != caller_device
        {
            return Err(StoreError::Forbidden(
                "git ref author does not match mTLS identity".into(),
            ));
        }

        let current_ver: u64 = conn
            .query_row(
                "SELECT version FROM git_refs WHERE team_id = ?1 AND repo_id_hash = ?2 AND ref_name_hash = ?3",
                params![
                    team_id.encode(),
                    req.new_head.repo_id_hash.to_hex(),
                    req.new_head.ref_name_hash.to_hex()
                ],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(0) as u64;

        if current_ver != req.expected_version {
            return Ok((GitCasRefResponse {
                accepted: false,
                current_version: current_ver,
            }, String::new()));
        }
        if req.new_head.version != current_ver + 1 {
            return Err(StoreError::BadRequest(
                "new_head.version must be expected_version + 1".into(),
            ));
        }
        self.verify_git_ref_locked(&conn, &req.new_head)?;
        let team_hash = Self::team_checkpoint(&conn, team_id)?.1;

        let raw = to_cbor(&req.new_head)?;
        conn.execute(
            "INSERT INTO git_refs (team_id, repo_id_hash, ref_name_hash, version, raw_head, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(team_id, repo_id_hash, ref_name_hash)
             DO UPDATE SET version = excluded.version, raw_head = excluded.raw_head, updated_at_ms = excluded.updated_at_ms",
            params![
                team_id.encode(),
                req.new_head.repo_id_hash.to_hex(),
                req.new_head.ref_name_hash.to_hex(),
                req.new_head.version as i64,
                raw,
                Utc::now().timestamp_millis()
            ],
        )?;
        if let Some(chain) = &req.pack_chain {
            storage::replace_chain(&conn, &req.new_head, chain)?;
        }
        conn.commit()?;
        Ok((
            GitCasRefResponse {
                accepted: true,
                current_version: req.new_head.version,
            },
            team_hash,
        ))
    }

    pub fn git_list_refs(
        &self,
        caller: &UserId,
        team_id: &TeamId,
    ) -> StoreResult<encollab_proto::GitRefsResponse> {
        let conn = self.conn.lock().unwrap();
        check_space_access_locked(&conn, caller, &SpaceId::Team(*team_id), false)?;
        let (team_seq, team_hash): (u64, String) = conn.query_row(
            "SELECT sigchain_head_seq, sigchain_head_hash FROM teams WHERE team_id = ?1 AND deleted = 0",
            params![team_id.encode()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let mut stmt = conn.prepare("SELECT raw_head FROM git_refs WHERE team_id = ?1")?;
        let raws: Vec<Vec<u8>> = stmt
            .query_map(params![team_id.encode()], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(raws.len());
        for raw in raws {
            out.push(from_cbor(&raw)?);
        }
        Ok(encollab_proto::GitRefsResponse { team_seq, team_hash, refs: out })
    }

    // ========================================================================
    // Sealed Inbox (Contact Requests / Direct Calendar Invites)
    // ========================================================================

    pub fn direct_send(&self, uid: UserId, did: DeviceId, req: &encollab_proto::DirectSend)
        -> StoreResult<(encollab_proto::DirectReceipt, bool)> {
        let msg = &req.record;
        let attachment = &req.attachment;
        let raw = to_cbor(msg)?;
        if msg.sender != uid || msg.device != did || raw.len() > 128 * 1024 ||
            (msg.profile && attachment.is_some()) {
            return Err(StoreError::BadRequest("invalid direct message".into()));
        }
        let data = match attachment { Some(file) => to_cbor(&file)?, None => Vec::new() };
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let sender = uid.encode();
        let recipient = msg.recipient.encode();
        // The transport may retry an identical POST after losing its response.
        // Sealed records are randomized, so independent sends of the same text
        // have different digests. A retry must not bill or fan out twice.
        let digest = blake3::hash(&raw);
        let prior = tx.query_row(
            "SELECT id, previous FROM direct_receipts WHERE digest=?1",
            params![digest.as_bytes().as_slice()],
            |r| Ok(encollab_proto::DirectReceipt { id:r.get(0)?, previous:r.get(1)? })
        ).optional()?;
        if let Some(receipt) = prior { return Ok((receipt, false)); }

        // Validate the two verified key versions atomically with the append.
        // A rotation racing a send must never commit under a stale recipient key.
        for (user, expected) in [(&sender, req.sender_head), (&recipient, req.recipient_head)] {
            let actual: String = tx.query_row(
                "SELECT sigchain_head_hash FROM users WHERE user_id=? AND deleted=0",
                [user], |r| r.get(0)).optional()?
                .ok_or_else(|| StoreError::NotFound("unknown participant".into()))?;
            if actual != expected.to_hex() {
                return Err(StoreError::Conflict("direct key version changed".into()));
            }
        }
        if !tx.query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE user_id=? AND device_id=? AND revoked=0)",
            params![sender,did.encode()], |r| r.get::<_,bool>(0))? {
            return Err(StoreError::Unauthorized("device revoked".into()));
        }
        let previous: u64 = if msg.profile { 0 } else {
            tx.query_row("SELECT max(
                coalesce((SELECT max(id) FROM direct WHERE sender=?1 AND recipient=?2 AND profile=0),0),
                coalesce((SELECT max(id) FROM direct WHERE sender=?2 AND recipient=?1 AND profile=0),0))",
                params![sender,recipient], |r| r.get(0))?
        };
        let mut delta = (raw.len() + data.len()) as i64;
        if msg.profile {
            delta -= tx.query_row("SELECT length(record) FROM direct WHERE sender=? AND recipient=? AND profile=1",
                params![sender, recipient], |r| r.get::<_,i64>(0)).optional()?.unwrap_or(0);
            tx.execute("DELETE FROM direct WHERE sender=? AND recipient=? AND profile=1", params![sender, recipient])?;
        }
        tx.execute("INSERT INTO direct(sender,recipient,profile,record,attachment) VALUES(?,?,?,?,?)",
            params![sender, recipient, msg.profile, raw, data])?;
        let id = tx.last_insert_rowid();
        add_space_bytes_locked(&tx, &SpaceId::Personal(uid), delta)?;
        tx.execute("INSERT INTO direct_receipts(id, previous, digest) VALUES(?,?,?)",
            params![id, previous, digest.as_bytes().as_slice()])?;
        // Keep receipts for persistent messages through arbitrarily long
        // outages. Profile updates still get the rolling 4096-record window.
        tx.execute("DELETE FROM direct_receipts WHERE id=?1 AND NOT EXISTS
            (SELECT 1 FROM direct WHERE id=?1 AND profile=0)", [id - 4096])?;
        tx.commit()?;
        Ok((encollab_proto::DirectReceipt { id: id as u64, previous }, true))
    }

    // Return only this user's conversations, without loading message bodies.
    pub fn direct_peers(&self, uid: UserId) -> StoreResult<Vec<(String, u64, u64)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT CASE WHEN sender=?1 THEN recipient ELSE sender END AS peer,
            max(id), max(CASE WHEN recipient=?1 THEN id ELSE 0 END)
            FROM direct WHERE profile=0 AND (sender=?1 OR recipient=?1)
            GROUP BY peer ORDER BY max(id) DESC")?;
        let peers = stmt.query_map([uid.encode()], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?
            .collect::<Result<Vec<_>,_>>()?;
        Ok(peers)
    }

    pub fn direct_profiles(&self, uid: UserId, peers: &[UserId])
        -> StoreResult<Vec<(u64, encollab_proto::DirectHistoryRecord)>> {
        if peers.is_empty() { return Ok(Vec::new()); }
        let marks = vec!["?"; peers.len()].join(",");
        let sql = format!("SELECT d.id,d.record,u.sigchain_head_hash FROM direct d
            JOIN users u ON u.user_id=d.sender
            WHERE d.recipient=? AND d.profile=1 AND d.sender IN ({marks}) AND u.deleted=0");
        let ids = std::iter::once(uid.encode()).chain(peers.iter().map(|p| p.encode()));
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(rusqlite::params_from_iter(ids))?;
        let mut profiles = Vec::new();
        while let Some(row) = rows.next()? {
            let m: encollab_proto::DirectRecord = from_cbor(&row.get::<_,Vec<u8>>(1)?)?;
            profiles.push((row.get(0)?, encollab_proto::DirectHistoryRecord {
                sender: m.sender, device: m.device, recipient: m.recipient, sealed: m.incoming,
                profile: m.profile, sender_head: Hash32::from_hex(&row.get::<_,String>(2)?)?,
            }));
        }
        Ok(profiles)
    }

    pub fn direct_read(&self, uid: UserId, q: encollab_proto::DirectQuery)
        -> StoreResult<Vec<(u64, encollab_proto::DirectRecord, Option<encollab_crypto::EncryptedEnvelope>, Hash32)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT id,record,CASE WHEN ?5 IS NOT NULL THEN attachment END,
            (SELECT sigchain_head_hash FROM users WHERE user_id=direct.sender)
            FROM direct WHERE profile=?3 AND id>?4 AND (?5 IS NULL OR id=?5)
              AND ((sender=?2 AND recipient=?1) OR (?3=0 AND sender=?1 AND recipient=?2))
            ORDER BY id LIMIT 32")?;
        let mut rows = stmt.query(params![uid.encode(), q.peer.encode(), q.profile, q.after, q.attachment])?;
        let mut messages = Vec::new();
        while let Some(row) = rows.next()? {
            let file: Option<Vec<u8>> = row.get(2)?;
            messages.push((row.get(0)?, from_cbor(&row.get::<_,Vec<u8>>(1)?)?,
                file.filter(|b| !b.is_empty()).map(|b| from_cbor(&b)).transpose()?,
                Hash32::from_hex(&row.get::<_,String>(3)?)?));
        }
        Ok(messages)
    }

    pub fn inbox_send(&self, recipient: &UserId, sealed: &SealedBox) -> StoreResult<u64> {
        let mut db = self.conn.lock().unwrap();
        let conn = db.transaction()?;
        let exists: Option<i64> = conn
            .query_row(
                "SELECT deleted FROM users WHERE user_id = ?1",
                params![recipient.encode()],
                |r| r.get(0),
            )
            .optional()?;
        if exists != Some(0) {
            return Err(StoreError::NotFound("recipient user not found".into()));
        }
        let raw = to_cbor(sealed)?;
        let now = Utc::now().timestamp_millis();
        conn.execute(
            "INSERT INTO inbox (recipient_user_id, raw_sealed, created_at_ms) VALUES (?1, ?2, ?3)",
            params![recipient.encode(), raw, now],
        )?;
        let msg_id = conn.last_insert_rowid() as u64;
        add_space_bytes_locked(&conn, &SpaceId::Personal(*recipient), raw.len() as i64)?;
        conn.commit()?;
        Ok(msg_id)
    }

    pub fn inbox_pull(&self, recipient: &UserId) -> StoreResult<Vec<InboxMessage>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT msg_id, raw_sealed, created_at_ms FROM inbox WHERE recipient_user_id = ?1 ORDER BY msg_id ASC",
        )?;
        let rows = stmt
            .query_map(params![recipient.encode()], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Vec<u8>>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for (id, raw, created_at_ms) in rows {
            out.push(InboxMessage {
                msg_id: id as u64,
                created_at_ms,
                sealed: from_cbor(&raw)?,
            });
        }
        Ok(out)
    }

    pub fn inbox_ack_delete(&self, recipient: &UserId, msg_id: u64) -> StoreResult<()> {
        let mut db = self.conn.lock().unwrap();
        let tx = db.transaction()?;
        let size: Option<i64> = tx.query_row("DELETE FROM inbox WHERE msg_id=? AND recipient_user_id=? RETURNING length(raw_sealed)",
            params![msg_id,recipient.encode()],|r|r.get(0)).optional()?;
        if let Some(n) = size {
            add_space_bytes_locked(&tx, &SpaceId::Personal(*recipient), -n)?;
        }
        tx.commit()?;
        Ok(())
    }

    // ========================================================================
    // Merkle Transparency Log Queries
    // ========================================================================

    pub fn merkle_root(&self) -> MerkleRoot {
        self.merkle.lock().unwrap().root()
    }

    pub fn merkle_proofs(
        &self,
        leaf_index: Option<u64>,
        from_size: Option<u64>,
    ) -> StoreResult<(MerkleRoot, Option<InclusionProof>, Option<ConsistencyProof>)> {
        let log = self.merkle.lock().unwrap();
        let root = log.root();
        let inclusion = match leaf_index {
            Some(idx) if root.tree_size > 0 => Some(log.inclusion_proof(idx, root.tree_size)?),
            _ => None,
        };
        let consistency = match from_size {
            Some(m) if m > 0 && m <= root.tree_size => {
                Some(log.consistency_proof(m, root.tree_size)?)
            }
            _ => None,
        };
        Ok((root, inclusion, consistency))
    }

    fn inclusion_proofs_locked(
        &self,
        leaf_indices: &[u64],
    ) -> StoreResult<(MerkleRoot, Vec<InclusionProof>)> {
        let log = self.merkle.lock().unwrap();
        let root = log.root();
        let mut proofs = Vec::with_capacity(leaf_indices.len());
        for idx in leaf_indices {
            proofs.push(log.inclusion_proof(*idx, root.tree_size)?);
        }
        Ok((root, proofs))
    }

    fn author_sign_key_locked(
        &self,
        conn: &Connection,
        user_id: &UserId,
        device_id: &DeviceId,
    ) -> StoreResult<encollab_crypto::HybridSignPublicKey> {
        let head: String = conn.query_row(
            "SELECT u.sigchain_head_hash FROM users u JOIN devices d ON d.user_id=u.user_id
             WHERE u.user_id=?1 AND d.device_id=?2 AND d.revoked=0 AND u.deleted=0",
            params![user_id.encode(), device_id.encode()], |r| r.get(0))
            .optional()?.ok_or_else(|| StoreError::Forbidden("author device is not active".into()))?;
        let id = (*user_id, *device_id);
        if let Some((_,pk)) = self.signing_keys.lock().unwrap().get(&id).filter(|(h,_)| h==&head) {
            return Ok(pk.clone());
        }
        let links = load_user_links_locked(conn,user_id)?;
        let state = VerifiedUserState::verify_chain(Some(user_id), &links)?;
        let pk = state.device_sign_key(device_id).cloned()
            .ok_or_else(|| StoreError::Forbidden("author device is not active".into()))?;
        if state.head_hash.to_hex() == head {
            let mut cache = self.signing_keys.lock().unwrap();
            if cache.len() >= 2048 { cache.clear(); }
            cache.insert(id,(head,pk.clone()));
        }
        Ok(pk)
    }

    fn current_team_head_locked(conn: &Connection, team_id: &TeamId) -> StoreResult<(u64, u32)> {
        let (seq, epoch): (i64, i64) = conn.query_row(
            "SELECT sigchain_head_seq, current_epoch FROM teams WHERE team_id = ?1 AND deleted = 0",
            params![team_id.encode()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok((seq.max(0) as u64, epoch.max(1) as u32))
    }

    fn verify_event_locked(
        &self,
        conn: &Connection,
        space_id: &SpaceId,
        ev: &SignedEncryptedEvent,
    ) -> StoreResult<()> {
        let now = Utc::now().timestamp_millis();
        if hlc_too_far_ahead(&ev.header.hlc, now) {
            return Err(StoreError::BadRequest(
                "event HLC is too far in the future".into(),
            ));
        }
        let pk = self.author_sign_key_locked(
            conn,
            &ev.header.author_user_id,
            &ev.header.author_device_id,
        )?;
        ev.verify_signature_only(&pk)
            .map_err(|e| StoreError::BadRequest(format!("event signature rejected: {e}")))?;
        if let SpaceId::Team(team_id) = space_id {
            if ev.header.team_link_seq == 0 {
                return Err(StoreError::BadRequest(
                    "new team events must name a Team SigChain sequence".into(),
                ));
            }
            let (head_seq, epoch) = Self::current_team_head_locked(conn, team_id)?;
            if ev.header.team_link_seq != head_seq {
                return Err(StoreError::BadRequest(
                    "team event must be authorized at the current Team SigChain head".into(),
                ));
            }
            if ev.header.epoch != epoch {
                return Err(StoreError::BadRequest(
                    "team event epoch must match the current PTK generation".into(),
                ));
            }
        }
        Ok(())
    }

    fn verify_snapshot_locked(&self, conn: &Connection, rec: &SnapshotRecord) -> StoreResult<()> {
        let pk = self.author_sign_key_locked(conn, &rec.author_user_id, &rec.author_device_id)?;
        let sig_input = snapshot_sig_input(
            &rec.space_id,
            rec.up_to_seq,
            rec.epoch,
            rec.team_link_seq,
            &rec.blob_hash,
        );
        pk.verify(SNAPSHOT_DOMAIN, &sig_input, &rec.signature)
            .map_err(|e| StoreError::BadRequest(format!("snapshot signature rejected: {e}")))?;
        if let SpaceId::Team(team_id) = rec.space_id {
            if rec.team_link_seq == 0 {
                return Err(StoreError::BadRequest(
                    "new team snapshots must name a Team SigChain sequence".into(),
                ));
            }
            let (head_seq, epoch) = Self::current_team_head_locked(conn, &team_id)?;
            if rec.team_link_seq != head_seq || rec.epoch != epoch {
                return Err(StoreError::BadRequest(
                    "snapshot must be authorized at the current team head and epoch".into(),
                ));
            }
        }
        Ok(())
    }

    fn verify_git_ref_locked(&self, conn: &Connection, head: &SignedGitRefHead) -> StoreResult<()> {
        let pk = self.author_sign_key_locked(conn, &head.author_user_id, &head.author_device_id)?;
        let state_cbor = to_cbor(&head.encrypted_ref_state)?;
        let sig_input = git_ref_sig_input(
            &head.team_id,
            &head.repo_id_hash,
            &head.ref_name_hash,
            head.version,
            head.epoch,
            head.team_link_seq,
            head.author_seq,
            &state_cbor,
        );
        pk.verify(GIT_REF_DOMAIN, &sig_input, &head.signature)
            .map_err(|e| StoreError::BadRequest(format!("git ref signature rejected: {e}")))?;
        if head.team_link_seq == 0 {
            return Err(StoreError::BadRequest(
                "new git refs must name a Team SigChain sequence".into(),
            ));
        }
        let (team_seq, epoch) = Self::current_team_head_locked(conn, &head.team_id)?;
        if head.team_link_seq != team_seq || head.epoch != epoch {
            return Err(StoreError::BadRequest(
                "git ref must be authorized at the current team head and epoch".into(),
            ));
        }
        Ok(())
    }

    fn append_merkle_leaf_locked(
        &self,
        conn: &Connection,
        entry_bytes: &[u8],
    ) -> StoreResult<(MerkleRoot, u64)> {
        let mut log = self.merkle.lock().unwrap();
        let leaf_idx = log.append(entry_bytes);
        let leaf_hash = encollab_crypto::merkle::hash_leaf(entry_bytes);
        conn.execute(
            "INSERT INTO merkle_leaves (leaf_index, leaf_hash) VALUES (?1, ?2)",
            params![leaf_idx as i64, &leaf_hash.as_bytes()[..]],
        )?;
        Ok((log.root(), leaf_idx))
    }
}

// ============================================================================
// Schema & Helpers
// ============================================================================

fn init_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS server_secrets (
            key TEXT PRIMARY KEY,
            val BLOB NOT NULL
        );
        CREATE TABLE IF NOT EXISTS invites (
            invite_id TEXT PRIMARY KEY,
            verifier_key BLOB NOT NULL,
            target_role TEXT NOT NULL,
            remaining_uses INTEGER NOT NULL,
            expires_at_ms INTEGER,
            disabled INTEGER NOT NULL DEFAULT 0,
            created_at_ms INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS users (
            user_id TEXT PRIMARY KEY,
            server_role TEXT NOT NULL,
            created_at_ms INTEGER NOT NULL,
            bytes_used INTEGER NOT NULL DEFAULT 0,
            sigchain_head_seq INTEGER NOT NULL,
            sigchain_head_hash TEXT NOT NULL,
            deleted INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS devices (
            device_id TEXT PRIMARY KEY,
            user_id TEXT NOT NULL,
            revoked INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS teams (
            team_id TEXT PRIMARY KEY,
            created_by_user_id TEXT NOT NULL,
            created_at_ms INTEGER NOT NULL,
            bytes_used INTEGER NOT NULL DEFAULT 0,
            sigchain_head_seq INTEGER NOT NULL,
            sigchain_head_hash TEXT NOT NULL,
            current_epoch INTEGER NOT NULL DEFAULT 1,
            event_seq_counter INTEGER NOT NULL DEFAULT 0,
            issue_seq_counter INTEGER NOT NULL DEFAULT 0,
            pr_seq_counter INTEGER NOT NULL DEFAULT 0,
            deleted INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS team_members (
            team_id TEXT NOT NULL,
            user_id TEXT NOT NULL,
            role TEXT NOT NULL,
            added_at_ms INTEGER NOT NULL,
            PRIMARY KEY (team_id, user_id)
        );
        CREATE TABLE IF NOT EXISTS sigchain_links (
            entity_kind TEXT NOT NULL,
            entity_id TEXT NOT NULL,
            seq INTEGER NOT NULL,
            link_hash TEXT NOT NULL,
            raw_link BLOB NOT NULL,
            merkle_leaf_index INTEGER NOT NULL,
            PRIMARY KEY (entity_kind, entity_id, seq)
        );
        CREATE TABLE IF NOT EXISTS merkle_leaves (
            leaf_index INTEGER PRIMARY KEY,
            leaf_hash BLOB NOT NULL
        );
        CREATE TABLE IF NOT EXISTS space_events (
            space_id TEXT NOT NULL,
            seq INTEGER NOT NULL,
            epoch INTEGER NOT NULL,
            author_device_id TEXT NOT NULL,
            event_hash TEXT NOT NULL,
            raw_event BLOB NOT NULL,
            created_at_ms INTEGER NOT NULL,
            PRIMARY KEY (space_id, seq)
        );
        CREATE INDEX IF NOT EXISTS space_events_by_device ON space_events(space_id, author_device_id, seq);
        CREATE TABLE IF NOT EXISTS space_snapshots (
            space_id TEXT NOT NULL,
            up_to_seq INTEGER NOT NULL,
            epoch INTEGER NOT NULL,
            raw_record BLOB NOT NULL,
            created_at_ms INTEGER NOT NULL,
            PRIMARY KEY (space_id, up_to_seq)
        );
        CREATE TABLE IF NOT EXISTS blobs (
            blob_hash TEXT NOT NULL,
            space_id TEXT NOT NULL,
            size_bytes INTEGER NOT NULL,
            created_at_ms INTEGER NOT NULL,
            PRIMARY KEY (blob_hash, space_id)
        );
        CREATE TABLE IF NOT EXISTS git_refs (
            team_id TEXT NOT NULL,
            repo_id_hash TEXT NOT NULL,
            ref_name_hash TEXT NOT NULL,
            version INTEGER NOT NULL,
            raw_head BLOB NOT NULL,
            updated_at_ms INTEGER NOT NULL,
            PRIMARY KEY (team_id, repo_id_hash, ref_name_hash)
        );
        CREATE TABLE IF NOT EXISTS direct_receipts (
            id INTEGER PRIMARY KEY, previous INTEGER NOT NULL, digest BLOB NOT NULL UNIQUE
        );
        CREATE TABLE IF NOT EXISTS direct (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    sender TEXT NOT NULL, recipient TEXT NOT NULL, profile INTEGER NOT NULL,
    record BLOB NOT NULL, attachment BLOB NOT NULL
);
CREATE INDEX IF NOT EXISTS direct_incoming ON direct(recipient, profile, sender, id);
CREATE INDEX IF NOT EXISTS direct_pair ON direct(sender, recipient, profile, id);

CREATE TABLE IF NOT EXISTS inbox (
            msg_id INTEGER PRIMARY KEY AUTOINCREMENT,
            recipient_user_id TEXT NOT NULL,
            raw_sealed BLOB NOT NULL,
            created_at_ms INTEGER NOT NULL
        );",
    )?;
    let _ = conn.execute(
        "ALTER TABLE teams ADD COLUMN pr_seq_counter INTEGER NOT NULL DEFAULT 0",
        [],
    );
    Ok(())
}

fn load_or_init_secrets(
    conn: &Connection,
    dns_names: &[String],
) -> StoreResult<(InviteOprfServerKey, ClusterCa, String, String)> {
    let get_secret = |k: &str| -> rusqlite::Result<Option<Vec<u8>>> {
        conn.query_row(
            "SELECT val FROM server_secrets WHERE key = ?1",
            params![k],
            |r| r.get(0),
        )
        .optional()
    };

    let oprf_key = match get_secret("oprf_key")? {
        Some(b) => {
            let arr: [u8; 32] = b
                .try_into()
                .map_err(|_| StoreError::BadRequest("corrupt oprf_key".into()))?;
            InviteOprfServerKey::from_bytes(arr)
        }
        None => {
            let k = InviteOprfServerKey::generate();
            conn.execute(
                "INSERT INTO server_secrets (key, val) VALUES ('oprf_key', ?1)",
                params![&k.to_bytes()[..]],
            )?;
            k
        }
    };

    let ca = match (get_secret("ca_cert_pem")?, get_secret("ca_key_pem")?) {
        (Some(c), Some(k)) => ClusterCa {
            ca_cert_pem: String::from_utf8_lossy(&c).into_owned(),
            ca_key_pem: String::from_utf8_lossy(&k).into_owned(),
        },
        _ => {
            let ca = ClusterCa::generate()?;
            conn.execute(
                "INSERT INTO server_secrets (key, val) VALUES ('ca_cert_pem', ?1)",
                params![ca.ca_cert_pem.as_bytes()],
            )?;
            conn.execute(
                "INSERT INTO server_secrets (key, val) VALUES ('ca_key_pem', ?1)",
                params![ca.ca_key_pem.as_bytes()],
            )?;
            ca
        }
    };

    let (server_cert_pem, server_key_pem) = match (
        get_secret("server_cert_pem")?,
        get_secret("server_key_pem")?,
    ) {
        (Some(c), Some(k)) => (
            String::from_utf8_lossy(&c).into_owned(),
            String::from_utf8_lossy(&k).into_owned(),
        ),
        _ => {
            let issued = ca.issue_server_cert(dns_names)?;
            conn.execute(
                "INSERT INTO server_secrets (key, val) VALUES ('server_cert_pem', ?1)",
                params![issued.cert_pem.as_bytes()],
            )?;
            conn.execute(
                "INSERT INTO server_secrets (key, val) VALUES ('server_key_pem', ?1)",
                params![issued.key_pem.as_bytes()],
            )?;
            (issued.cert_pem, issued.key_pem)
        }
    };

    Ok((oprf_key, ca, server_cert_pem, server_key_pem))
}

fn load_leaf_indices_locked(
    conn: &Connection,
    entity_kind: &str,
    entity_id: &str,
) -> StoreResult<Vec<u64>> {
    let mut stmt = conn.prepare(
        "SELECT merkle_leaf_index FROM sigchain_links WHERE entity_kind = ?1 AND entity_id = ?2 ORDER BY seq ASC",
    )?;
    let rows: Vec<i64> = stmt
        .query_map(params![entity_kind, entity_id], |r| r.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows.into_iter().map(|v| v.max(0) as u64).collect())
}

fn load_user_links_locked(conn: &Connection, user_id: &UserId) -> StoreResult<Vec<SignedUserLink>> {
    let mut stmt = conn.prepare(
        "SELECT raw_link FROM sigchain_links WHERE entity_kind = 'user' AND entity_id = ?1 ORDER BY seq ASC",
    )?;
    let raws: Vec<Vec<u8>> = stmt
        .query_map(params![user_id.encode()], |r| r.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut links = Vec::with_capacity(raws.len());
    for raw in raws {
        links.push(from_cbor(&raw)?);
    }
    Ok(links)
}

fn load_team_links_locked(conn: &Connection, team_id: &TeamId) -> StoreResult<Vec<SignedTeamLink>> {
    let mut stmt = conn.prepare(
        "SELECT raw_link FROM sigchain_links WHERE entity_kind = 'team' AND entity_id = ?1 ORDER BY seq ASC",
    )?;
    let raws: Vec<Vec<u8>> = stmt
        .query_map(params![team_id.encode()], |r| r.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut links = Vec::with_capacity(raws.len());
    for raw in raws {
        links.push(from_cbor(&raw)?);
    }
    Ok(links)
}

fn load_user_states_for_ids_locked(
    conn: &Connection,
    user_ids: &[UserId],
) -> StoreResult<BTreeMap<UserId, VerifiedUserState>> {
    let mut map = BTreeMap::new();
    for uid in user_ids {
        if map.contains_key(uid) {
            continue;
        }
        let links = load_user_links_locked(conn, uid)?;
        if !links.is_empty() {
            let st = VerifiedUserState::verify_chain(Some(uid), &links)?;
            map.insert(*uid, st);
        }
    }
    Ok(map)
}

fn get_team_member_role_locked(
    conn: &Connection,
    team_id: &TeamId,
    user_id: &UserId,
) -> StoreResult<Option<TeamRole>> {
    let role_s: Option<String> = conn
        .query_row(
            "SELECT tm.role FROM team_members tm JOIN teams t ON t.team_id = tm.team_id
             WHERE tm.team_id = ?1 AND tm.user_id = ?2 AND t.deleted = 0",
            params![team_id.encode(), user_id.encode()],
            |r| r.get(0),
        )
        .optional()?;
    Ok(role_s.map(|s| str_to_team_role(&s)))
}

fn check_space_access_locked(
    conn: &Connection,
    caller: &UserId,
    space_id: &SpaceId,
    require_write: bool,
) -> StoreResult<()> {
    match space_id {
        SpaceId::Personal(owner) => {
            if owner != caller {
                return Err(StoreError::Forbidden(
                    "cannot access another user's personal workspace".into(),
                ));
            }
            Ok(())
        }
        SpaceId::Team(team_id) => match get_team_member_role_locked(conn, team_id, caller)? {
            None => Err(StoreError::Forbidden("not a member of this team".into())),
            Some(role) => {
                if require_write && !role.can_write() {
                    return Err(StoreError::Forbidden(
                        "view-only member cannot write to team".into(),
                    ));
                }
                Ok(())
            }
        },
    }
}

fn add_space_bytes_locked(conn: &Connection, space_id: &SpaceId, delta: i64) -> StoreResult<()> {
    if delta > 0 {
        let id = space_id.as_str_id();
        let over: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM quotas q WHERE q.space=?1
            AND q.bytes < ?2 + coalesce((SELECT bytes_used FROM users WHERE user_id=?1),
                                      (SELECT bytes_used FROM teams WHERE team_id=?1),0))",
            params![id, delta],
            |r| r.get(0),
        )?;
        if over {
            return Err(StoreError::Forbidden("storage quota exceeded".into()));
        }
    }
    match space_id {
        SpaceId::Personal(uid) => {
            conn.execute(
                "UPDATE users SET bytes_used = bytes_used + ?1 WHERE user_id = ?2",
                params![delta, uid.encode()],
            )?;
        }
        SpaceId::Team(tid) => {
            conn.execute(
                "UPDATE teams SET bytes_used = bytes_used + ?1 WHERE team_id = ?2",
                params![delta, tid.encode()],
            )?;
        }
    }
    Ok(())
}

fn role_to_str(r: ServerRole) -> &'static str {
    match r {
        ServerRole::Ordinary => "ordinary",
        ServerRole::Super => "super",
        ServerRole::Owner => "owner",
    }
}

fn str_to_role(s: &str) -> ServerRole {
    match s {
        "owner" => ServerRole::Owner,
        "super" => ServerRole::Super,
        _ => ServerRole::Ordinary,
    }
}

fn team_role_to_str(r: TeamRole) -> &'static str {
    match r {
        TeamRole::ViewOnly => "view_only",
        TeamRole::Write => "write",
        TeamRole::Admin => "admin",
    }
}

fn str_to_team_role(s: &str) -> TeamRole {
    match s {
        "admin" => TeamRole::Admin,
        "write" => TeamRole::Write,
        _ => TeamRole::ViewOnly,
    }
}

// A QR capability is short-lived and single use. No private key material
// passes through the relay, only the public request and sealed response.
struct PairRoom {
    owner: (UserId, DeviceId),
    created: std::time::Instant,
    request: Option<String>,
    approval: Option<String>,
}

impl ServerStore {
    pub fn pairing_relay(&self, who: Option<(UserId, DeviceId)>, op: &str, token: String, value: String) -> StoreResult<String> {
        if op == "certificate" { return Ok(self.server_cert_pem.clone()); }
        let invalid = || StoreError::BadRequest("QR pairing expired or invalid".into());
        if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) { return Err(invalid()); }
        let mut rooms = self.pair_rooms.lock().unwrap();
        rooms.retain(|_, r| r.created.elapsed().as_secs() < 180);
        if op == "create" {
            let owner = who.ok_or_else(invalid)?;
            rooms.retain(|_, r| r.owner != owner);
            if rooms.len() >= 256 || rooms.contains_key(&token) { return Err(invalid()); }
            rooms.insert(token, PairRoom { owner, created: std::time::Instant::now(), request: None, approval: None });
            return Ok(self.server_cert_pem.clone());
        }
        let room = rooms.get_mut(&token).ok_or_else(invalid)?;
        match op {
            "claim" if room.request.is_none() && !value.is_empty() && value.len() <= 65536 => {
                room.request = Some(value);
                Ok(String::new())
            }
            "peek" if who == Some(room.owner) && room.approval.is_none() => Ok(room.request.clone().unwrap_or_default()),
            "approve" if who == Some(room.owner) && room.request.is_some() && room.approval.is_none() => {
                room.approval = Some(value);
                Ok(String::new())
            }
            "receive" => {
                if let Some(bundle) = room.approval.take() {
                    rooms.remove(&token);
                    return Ok(bundle);
                }
                Ok(String::new())
            }
            _ => Err(invalid()),
        }
    }
}
