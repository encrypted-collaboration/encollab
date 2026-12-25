use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::aead::{aead_decrypt, aead_encrypt, EncryptedEnvelope, SymKey};
use crate::error::{CryptoError, Result};
use crate::hybrid::{
    open_box, seal_box, DeviceKeypair, DevicePublicBundle, HybridKemKeypair, HybridKemPublicKey,
    HybridSignKeypair, HybridSignPublicKey, HybridSignature, SealedBox,
};
use crate::ids::{DeviceId, Hash32, TeamId, UserId};

pub const USER_SIGCHAIN_DOMAIN: &str = "encollab-v1-user-sigchain-link";
pub const TEAM_SIGCHAIN_DOMAIN: &str = "encollab-v1-team-sigchain-link";
pub const DEVICE_PROVISION_COUNTERSIG_DOMAIN: &str = "encollab-v1-device-countersig";

pub fn to_cbor<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    ciborium::into_writer(value, &mut buf)
        .map_err(|e| CryptoError::Serialization(e.to_string()))?;
    Ok(buf)
}

pub fn from_cbor<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T> {
    ciborium::from_reader(bytes).map_err(|e| CryptoError::Serialization(e.to_string()))
}

// ============================================================================
// Roles & Key Boxes
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerRole {
    Ordinary,
    Super,
    Owner,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamRole {
    ViewOnly,
    Write,
    Admin,
}

impl TeamRole {
    pub fn can_write(self) -> bool {
        matches!(self, TeamRole::Write | TeamRole::Admin)
    }

    pub fn is_admin(self) -> bool {
        matches!(self, TeamRole::Admin)
    }
}

/// Encrypted Per-User Key (PUK) generation secret material (32-byte vault symkey + KEM secret bytes)
/// wrapped to a specific authorized device's KEM public key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceKeyBox {
    pub target_device_id: DeviceId,
    pub puk_gen: u32,
    pub sealed: SealedBox,
}

/// Encrypted Per-Team Key (PTK) generation 32-byte secret wrapped to a member's PUK KEM public key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberKeyBox {
    pub target_user_id: UserId,
    pub target_puk_gen: u32,
    pub ptk_gen: u32,
    pub sealed: SealedBox,
}

/// Plaintext payload inside a `DeviceKeyBox` or reverse-chained PUK wrapper.
#[derive(Clone, Serialize, Deserialize)]
pub struct PukSecretPayload {
    pub puk_gen: u32,
    #[serde(with = "serde_bytes")]
    pub vault_sym_key: Vec<u8>, // 32 bytes
    pub kem_secret: crate::hybrid::HybridKemSecretBytes,
}

impl PukSecretPayload {
    pub fn generate(puk_gen: u32) -> Result<(Self, HybridKemPublicKey)> {
        let kem = HybridKemKeypair::generate()?;
        let sym = SymKey::random();
        let pub_kem = kem.public.clone();
        Ok((
            Self {
                puk_gen,
                vault_sym_key: sym.as_bytes().to_vec(),
                kem_secret: kem.export_secret_bytes(),
            },
            pub_kem,
        ))
    }

    pub fn vault_key(&self) -> Result<SymKey> {
        let arr: [u8; 32] = self
            .vault_sym_key
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::InvalidKey("invalid PUK vault key length".into()))?;
        Ok(SymKey::from_bytes(arr))
    }

    pub fn kem_keypair(&self) -> Result<HybridKemKeypair> {
        HybridKemKeypair::from_secret_bytes(&self.kem_secret)
    }
}

pub fn wrap_puk_for_device(
    user_id: &UserId,
    target_device_id: DeviceId,
    target_device_kem: &HybridKemPublicKey,
    puk: &PukSecretPayload,
) -> Result<DeviceKeyBox> {
    let pt = to_cbor(puk)?;
    let aad = format!("puk-box:{}:{}:{}", user_id, target_device_id, puk.puk_gen);
    let sealed = seal_box(target_device_kem, aad.as_bytes(), &pt)?;
    Ok(DeviceKeyBox {
        target_device_id,
        puk_gen: puk.puk_gen,
        sealed,
    })
}

pub fn unwrap_puk_for_device(
    user_id: &UserId,
    device: &DeviceKeypair,
    key_box: &DeviceKeyBox,
) -> Result<PukSecretPayload> {
    let aad = format!(
        "puk-box:{}:{}:{}",
        user_id, key_box.target_device_id, key_box.puk_gen
    );
    let pt = open_box(&device.kem, aad.as_bytes(), &key_box.sealed)?;
    from_cbor(&pt)
}

pub fn wrap_prev_puk(
    user_id: &UserId,
    new_puk: &PukSecretPayload,
    prev_puk: &PukSecretPayload,
) -> Result<EncryptedEnvelope> {
    let new_key = new_puk.vault_key()?.derive_subkey("encollab-v1-puk-chain");
    let aad = format!(
        "puk-chain:{}:{}->{}",
        user_id, new_puk.puk_gen, prev_puk.puk_gen
    );
    let pt = to_cbor(prev_puk)?;
    aead_encrypt(&new_key, aad.as_bytes(), &pt)
}

pub fn unwrap_prev_puk(
    user_id: &UserId,
    new_puk: &PukSecretPayload,
    prev_puk_gen: u32,
    env: &EncryptedEnvelope,
) -> Result<PukSecretPayload> {
    let new_key = new_puk.vault_key()?.derive_subkey("encollab-v1-puk-chain");
    let aad = format!(
        "puk-chain:{}:{}->{}",
        user_id, new_puk.puk_gen, prev_puk_gen
    );
    let pt = aead_decrypt(&new_key, aad.as_bytes(), env)?;
    from_cbor(&pt)
}

pub fn wrap_ptk_for_member(
    team_id: &TeamId,
    target_user_id: UserId,
    target_puk_gen: u32,
    target_puk_kem: &HybridKemPublicKey,
    ptk_gen: u32,
    ptk: &SymKey,
) -> Result<MemberKeyBox> {
    let aad = format!(
        "ptk-box:{}:{}:{}:{}",
        team_id, target_user_id, target_puk_gen, ptk_gen
    );
    let sealed = seal_box(target_puk_kem, aad.as_bytes(), ptk.as_bytes())?;
    Ok(MemberKeyBox {
        target_user_id,
        target_puk_gen,
        ptk_gen,
        sealed,
    })
}

pub fn unwrap_ptk_for_member(
    team_id: &TeamId,
    puk: &PukSecretPayload,
    key_box: &MemberKeyBox,
) -> Result<SymKey> {
    let kem = puk.kem_keypair()?;
    let aad = format!(
        "ptk-box:{}:{}:{}:{}",
        team_id, key_box.target_user_id, key_box.target_puk_gen, key_box.ptk_gen
    );
    let pt = open_box(&kem, aad.as_bytes(), &key_box.sealed)?;
    let arr: [u8; 32] = pt
        .try_into()
        .map_err(|_| CryptoError::InvalidKey("invalid PTK length".into()))?;
    Ok(SymKey::from_bytes(arr))
}

pub fn wrap_prev_ptk(
    team_id: &TeamId,
    new_ptk_gen: u32,
    new_ptk: &SymKey,
    prev_ptk_gen: u32,
    prev_ptk: &SymKey,
) -> Result<EncryptedEnvelope> {
    let wrap_key = new_ptk.derive_subkey("encollab-v1-ptk-chain");
    let aad = format!("ptk-chain:{}:{}->{}", team_id, new_ptk_gen, prev_ptk_gen);
    aead_encrypt(&wrap_key, aad.as_bytes(), prev_ptk.as_bytes())
}

pub fn unwrap_prev_ptk(
    team_id: &TeamId,
    new_ptk_gen: u32,
    new_ptk: &SymKey,
    prev_ptk_gen: u32,
    env: &EncryptedEnvelope,
) -> Result<SymKey> {
    let wrap_key = new_ptk.derive_subkey("encollab-v1-ptk-chain");
    let aad = format!("ptk-chain:{}:{}->{}", team_id, new_ptk_gen, prev_ptk_gen);
    let pt = aead_decrypt(&wrap_key, aad.as_bytes(), env)?;
    let arr: [u8; 32] = pt
        .try_into()
        .map_err(|_| CryptoError::InvalidKey("invalid unwrapped PTK length".into()))?;
    Ok(SymKey::from_bytes(arr))
}

// ============================================================================
// User SigChain
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UserLinkSigner {
    Device(DeviceId),
    PaperKey,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UserLinkPayload {
    Eldest {
        eldest_device: DevicePublicBundle,
        paper_key_pub: HybridSignPublicKey,
        puk_gen: u32,
        puk_kem_pub: HybridKemPublicKey,
    },
    ProvisionDevice {
        new_device: DevicePublicBundle,
        new_device_countersig: HybridSignature,
        puk_box_for_new_device: DeviceKeyBox,
    },
    RevokeDevice {
        target_device_id: DeviceId,
        new_puk_gen: u32,
        new_puk_kem_pub: HybridKemPublicKey,
        puk_boxes: Vec<DeviceKeyBox>,
        wrapped_prev_puk: EncryptedEnvelope,
    },
    UpdateProfile {
        profile_blob_hash: Hash32,
    },
    BackupPukForPaper {
        puk_gen: u32,
        sealed: SealedBox,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserSigChainBody {
    pub seq: u64,
    pub prev_hash: Hash32,
    pub timestamp_ms: i64,
    pub signer: UserLinkSigner,
    pub payload: UserLinkPayload,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedUserLink {
    #[serde(with = "serde_bytes")]
    pub body_cbor: Vec<u8>,
    pub signature: HybridSignature,
    pub link_hash: Hash32,
}

impl SignedUserLink {
    pub fn decode_body(&self) -> Result<UserSigChainBody> {
        from_cbor(&self.body_cbor)
    }

    pub fn create_eldest(
        eldest_device: &DeviceKeypair,
        paper_key_pub: HybridSignPublicKey,
        puk_kem_pub: HybridKemPublicKey,
        timestamp_ms: i64,
    ) -> Result<(UserId, Self)> {
        let body = UserSigChainBody {
            seq: 1,
            prev_hash: Hash32::ZERO,
            timestamp_ms,
            signer: UserLinkSigner::Device(eldest_device.device_id()),
            payload: UserLinkPayload::Eldest {
                eldest_device: eldest_device.public_bundle(),
                paper_key_pub,
                puk_gen: 1,
                puk_kem_pub,
            },
        };
        let body_cbor = to_cbor(&body)?;
        let user_id = UserId::derive_from_bytes(&body_cbor);
        let signature = eldest_device.sign.sign(USER_SIGCHAIN_DOMAIN, &body_cbor)?;
        let link_hash = Hash32::hash_domain(USER_SIGCHAIN_DOMAIN, &body_cbor);
        Ok((
            user_id,
            Self {
                body_cbor,
                signature,
                link_hash,
            },
        ))
    }

    pub fn sign_next(body: UserSigChainBody, signing_key: &HybridSignKeypair) -> Result<Self> {
        let body_cbor = to_cbor(&body)?;
        let signature = signing_key.sign(USER_SIGCHAIN_DOMAIN, &body_cbor)?;
        let link_hash = Hash32::hash_domain(USER_SIGCHAIN_DOMAIN, &body_cbor);
        Ok(Self {
            body_cbor,
            signature,
            link_hash,
        })
    }
}

/// Verified state produced by replaying a User's SigChain from Link 1.
#[derive(Clone, Debug)]
pub struct VerifiedUserState {
    pub user_id: UserId,
    pub head_seq: u64,
    pub head_hash: Hash32,
    pub paper_key_pub: HybridSignPublicKey,
    pub active_devices: BTreeMap<DeviceId, DevicePublicBundle>,
    pub revoked_devices: BTreeSet<DeviceId>,
    pub current_puk_gen: u32,
    pub puk_kem_pubs: BTreeMap<u32, HybridKemPublicKey>,
    pub device_puk_boxes: Vec<DeviceKeyBox>,
    pub paper_puk_boxes: BTreeMap<u32, SealedBox>,
    pub wrapped_prev_puks: BTreeMap<u32, EncryptedEnvelope>,
    pub profile_blob_hash: Option<Hash32>,
}

impl VerifiedUserState {
    pub fn verify_chain(
        expected_user_id: Option<&UserId>,
        links: &[SignedUserLink],
    ) -> Result<Self> {
        if links.is_empty() {
            return Err(CryptoError::SigChain("empty user sigchain".into()));
        }

        let mut state: Option<Self> = None;

        for (idx, link) in links.iter().enumerate() {
            let expected_seq = (idx as u64) + 1;
            let computed_hash = Hash32::hash_domain(USER_SIGCHAIN_DOMAIN, &link.body_cbor);
            if computed_hash != link.link_hash {
                return Err(CryptoError::SigChain(format!(
                    "user link {} hash mismatch",
                    expected_seq
                )));
            }

            let body = link.decode_body()?;
            if body.seq != expected_seq {
                return Err(CryptoError::SigChain(format!(
                    "expected seq {}, got {}",
                    expected_seq, body.seq
                )));
            }

            if expected_seq == 1 {
                if body.prev_hash != Hash32::ZERO {
                    return Err(CryptoError::SigChain(
                        "link 1 prev_hash must be zero".into(),
                    ));
                }
                let derived_uid = UserId::derive_from_bytes(&link.body_cbor);
                if let Some(exp) = expected_user_id {
                    if &derived_uid != exp {
                        return Err(CryptoError::SigChain(
                            "derived user_id does not match expected user_id".into(),
                        ));
                    }
                }
                let (eldest_device, paper_key_pub, puk_gen, puk_kem_pub) = match body.payload {
                    UserLinkPayload::Eldest {
                        eldest_device,
                        paper_key_pub,
                        puk_gen,
                        puk_kem_pub,
                    } => (eldest_device, paper_key_pub, puk_gen, puk_kem_pub),
                    _ => {
                        return Err(CryptoError::SigChain(
                            "link 1 must be Eldest payload".into(),
                        ))
                    }
                };
                if puk_gen != 1 {
                    return Err(CryptoError::SigChain("eldest puk_gen must be 1".into()));
                }
                let eldest_id = eldest_device.device_id();
                if body.signer != UserLinkSigner::Device(eldest_id) {
                    return Err(CryptoError::SigChain(
                        "link 1 signer must be eldest device".into(),
                    ));
                }
                eldest_device.sign.verify(
                    USER_SIGCHAIN_DOMAIN,
                    &link.body_cbor,
                    &link.signature,
                )?;

                let mut active_devices = BTreeMap::new();
                active_devices.insert(eldest_id, eldest_device);
                let mut puk_kem_pubs = BTreeMap::new();
                puk_kem_pubs.insert(1, puk_kem_pub);

                state = Some(Self {
                    user_id: derived_uid,
                    head_seq: 1,
                    head_hash: link.link_hash,
                    paper_key_pub,
                    active_devices,
                    revoked_devices: BTreeSet::new(),
                    current_puk_gen: 1,
                    puk_kem_pubs,
                    device_puk_boxes: Vec::new(),
                    paper_puk_boxes: BTreeMap::new(),
                    wrapped_prev_puks: BTreeMap::new(),
                    profile_blob_hash: None,
                });
            } else {
                let st = state.as_mut().unwrap();
                if body.prev_hash != st.head_hash {
                    return Err(CryptoError::SigChain(format!(
                        "user link {} prev_hash broken",
                        expected_seq
                    )));
                }
                // Verify signer is currently authorized (active device OR paper key).
                let signer_pk = match &body.signer {
                    UserLinkSigner::Device(did) => {
                        st.active_devices.get(did).map(|d| &d.sign).ok_or_else(|| {
                            CryptoError::SigChain(format!(
                                "user link {} signed by unauthorized/revoked device {}",
                                expected_seq, did
                            ))
                        })?
                    }
                    UserLinkSigner::PaperKey => &st.paper_key_pub,
                };
                signer_pk.verify(USER_SIGCHAIN_DOMAIN, &link.body_cbor, &link.signature)?;

                match body.payload {
                    UserLinkPayload::Eldest { .. } => {
                        return Err(CryptoError::SigChain("duplicate Eldest link".into()));
                    }
                    UserLinkPayload::ProvisionDevice {
                        new_device,
                        new_device_countersig,
                        puk_box_for_new_device,
                    } => {
                        let new_id = new_device.device_id();
                        if st.active_devices.contains_key(&new_id)
                            || st.revoked_devices.contains(&new_id)
                        {
                            return Err(CryptoError::SigChain("device already seen".into()));
                        }
                        // Verify new device countersignature over (user_id, seq, prev_hash, new_device_id).
                        let mut cs_msg = Vec::new();
                        cs_msg.extend_from_slice(st.user_id.as_bytes());
                        cs_msg.extend_from_slice(&body.seq.to_be_bytes());
                        cs_msg.extend_from_slice(body.prev_hash.as_bytes());
                        cs_msg.extend_from_slice(new_id.as_bytes());
                        new_device.sign.verify(
                            DEVICE_PROVISION_COUNTERSIG_DOMAIN,
                            &cs_msg,
                            &new_device_countersig,
                        )?;
                        st.active_devices.insert(new_id, new_device);
                        st.device_puk_boxes.push(puk_box_for_new_device);
                    }
                    UserLinkPayload::RevokeDevice {
                        target_device_id,
                        new_puk_gen,
                        new_puk_kem_pub,
                        puk_boxes,
                        wrapped_prev_puk,
                    } => {
                        if !st.active_devices.contains_key(&target_device_id) {
                            return Err(CryptoError::SigChain(
                                "cannot revoke non-active device".into(),
                            ));
                        }
                        if new_puk_gen != st.current_puk_gen + 1 {
                            return Err(CryptoError::SigChain(
                                "revoke device must increment puk_gen by 1".into(),
                            ));
                        }
                        st.active_devices.remove(&target_device_id);
                        st.revoked_devices.insert(target_device_id);
                        st.current_puk_gen = new_puk_gen;
                        st.puk_kem_pubs.insert(new_puk_gen, new_puk_kem_pub);
                        st.device_puk_boxes.extend(puk_boxes);
                        st.wrapped_prev_puks.insert(new_puk_gen, wrapped_prev_puk);
                    }
                    UserLinkPayload::UpdateProfile { profile_blob_hash } => {
                        st.profile_blob_hash = Some(profile_blob_hash);
                    }
                    UserLinkPayload::BackupPukForPaper { puk_gen, sealed } => {
                        st.paper_puk_boxes.insert(puk_gen, sealed);
                    }
                }
                st.head_seq = body.seq;
                st.head_hash = link.link_hash;
            }
        }

        state.ok_or_else(|| CryptoError::SigChain("failed to build user state".into()))
    }

    pub fn current_puk_kem_pub(&self) -> Option<&HybridKemPublicKey> {
        self.puk_kem_pubs.get(&self.current_puk_gen)
    }

    pub fn device_sign_key(&self, device_id: &DeviceId) -> Option<&HybridSignPublicKey> {
        self.active_devices.get(device_id).map(|b| &b.sign)
    }
}

// ============================================================================
// Team SigChain
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TeamLinkPayload {
    Create {
        ptk_gen: u32,
        key_boxes: Vec<MemberKeyBox>,
        /// Optional encrypted team metadata envelope (name/description/issue prefix) encrypted under PTK_1.
        encrypted_meta: Option<EncryptedEnvelope>,
    },
    AddMember {
        target_user_id: UserId,
        role: TeamRole,
        key_boxes: Vec<MemberKeyBox>,
    },
    ChangeRole {
        target_user_id: UserId,
        new_role: TeamRole,
        rotated_ptk_gen: Option<u32>,
        key_boxes: Vec<MemberKeyBox>,
        wrapped_prev_ptk: Option<EncryptedEnvelope>,
    },
    RemoveMember {
        target_user_id: UserId,
        new_ptk_gen: u32,
        key_boxes: Vec<MemberKeyBox>,
        wrapped_prev_ptk: EncryptedEnvelope,
    },
    RotateKey {
        new_ptk_gen: u32,
        key_boxes: Vec<MemberKeyBox>,
        wrapped_prev_ptk: EncryptedEnvelope,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamSigChainBody {
    pub seq: u64,
    pub prev_hash: Hash32,
    pub timestamp_ms: i64,
    pub author_user_id: UserId,
    pub author_device_id: DeviceId,
    pub payload: TeamLinkPayload,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedTeamLink {
    #[serde(with = "serde_bytes")]
    pub body_cbor: Vec<u8>,
    pub signature: HybridSignature,
    pub link_hash: Hash32,
}

impl SignedTeamLink {
    pub fn decode_body(&self) -> Result<TeamSigChainBody> {
        from_cbor(&self.body_cbor)
    }

    pub fn create_genesis(
        creator_user_id: UserId,
        creator_device: &DeviceKeypair,
        creator_puk_gen: u32,
        creator_puk_kem: &HybridKemPublicKey,
        encrypted_meta: Option<EncryptedEnvelope>,
        timestamp_ms: i64,
    ) -> Result<(TeamId, SymKey, Self)> {
        let ptk_1 = SymKey::random();
        // We compute TeamId from a deterministic pre-link genesis seed or link body without key box?
        // To avoid circularity between TeamId and key_box AAD, we bind Link-1 key box AAD to
        // (creator_user_id, creator_device_id, timestamp_ms, ptk_gen=1) OR two-pass? Even cleaner:
        // include a random 32-byte team_salt in TeamId derivation, or bind genesis box with zero TeamId!
        // Let's keep TeamId = BLAKE3("encollab-v1-team-id", link_1.body_cbor) and use TeamId([0;32]) in
        // Link 1's genesis box AAD (deterministic and unambiguous since seq==1).
        let genesis_box = wrap_ptk_for_member(
            &TeamId::from_bytes([0u8; 32]),
            creator_user_id,
            creator_puk_gen,
            creator_puk_kem,
            1,
            &ptk_1,
        )?;
        let body = TeamSigChainBody {
            seq: 1,
            prev_hash: Hash32::ZERO,
            timestamp_ms,
            author_user_id: creator_user_id,
            author_device_id: creator_device.device_id(),
            payload: TeamLinkPayload::Create {
                ptk_gen: 1,
                key_boxes: vec![genesis_box],
                encrypted_meta,
            },
        };
        let body_cbor = to_cbor(&body)?;
        let team_id = TeamId::derive_from_bytes(&body_cbor);
        let signature = creator_device.sign.sign(TEAM_SIGCHAIN_DOMAIN, &body_cbor)?;
        let link_hash = Hash32::hash_domain(TEAM_SIGCHAIN_DOMAIN, &body_cbor);
        Ok((
            team_id,
            ptk_1,
            Self {
                body_cbor,
                signature,
                link_hash,
            },
        ))
    }

    pub fn sign_next(body: TeamSigChainBody, author_device: &DeviceKeypair) -> Result<Self> {
        let body_cbor = to_cbor(&body)?;
        let signature = author_device.sign.sign(TEAM_SIGCHAIN_DOMAIN, &body_cbor)?;
        let link_hash = Hash32::hash_domain(TEAM_SIGCHAIN_DOMAIN, &body_cbor);
        Ok(Self {
            body_cbor,
            signature,
            link_hash,
        })
    }
}

/// Verified state produced by replaying a Team's SigChain from Link 1.
#[derive(Clone, Debug)]
pub struct VerifiedTeamState {
    pub team_id: TeamId,
    pub head_seq: u64,
    pub head_hash: Hash32,
    pub current_ptk_gen: u32,
    pub members: BTreeMap<UserId, TeamRole>,
    /// Role snapshots keyed by PTK epoch so historical events can be verified even after role changes.
    pub roles_by_epoch: BTreeMap<u32, BTreeMap<UserId, TeamRole>>,
    /// Role snapshots keyed by Team SigChain sequence. Used to authorize writes after promotions
    /// and demotions that share a PTK epoch.
    pub roles_by_seq: BTreeMap<u64, BTreeMap<UserId, TeamRole>>,
    /// PTK generation that was current at each Team SigChain sequence.
    pub ptk_gen_by_seq: BTreeMap<u64, u32>,
    /// Key boxes indexed by `(ptk_gen, user_id)`.
    pub key_boxes: BTreeMap<(u32, UserId), (bool, MemberKeyBox)>, // (is_genesis_aad, box)
    /// Reverse key chain: `new_ptk_gen -> Enc(PTK_{new}, PTK_{new-1})`.
    pub wrapped_prev_ptks: BTreeMap<u32, EncryptedEnvelope>,
    pub encrypted_meta: Option<EncryptedEnvelope>,
}

impl VerifiedTeamState {
    /// Verify a Team SigChain using a resolver for user device signing keys.
    /// `resolve_device_key(user_id, device_id)` returns the verified `HybridSignPublicKey`
    /// from that user's verified User SigChain.
    pub fn verify_chain<'a, F>(
        expected_team_id: Option<&TeamId>,
        links: &[SignedTeamLink],
        mut resolve_device_key: F,
    ) -> Result<Self>
    where
        F: FnMut(&UserId, &DeviceId) -> Option<&'a HybridSignPublicKey>,
    {
        if links.is_empty() {
            return Err(CryptoError::SigChain("empty team sigchain".into()));
        }

        let mut state: Option<Self> = None;

        for (idx, link) in links.iter().enumerate() {
            let expected_seq = (idx as u64) + 1;
            let computed_hash = Hash32::hash_domain(TEAM_SIGCHAIN_DOMAIN, &link.body_cbor);
            if computed_hash != link.link_hash {
                return Err(CryptoError::SigChain(format!(
                    "team link {} hash mismatch",
                    expected_seq
                )));
            }

            let body = link.decode_body()?;
            if body.seq != expected_seq {
                return Err(CryptoError::SigChain(format!(
                    "expected team seq {}, got {}",
                    expected_seq, body.seq
                )));
            }

            let author_pk = resolve_device_key(&body.author_user_id, &body.author_device_id)
                .ok_or_else(|| {
                    CryptoError::SigChain(format!(
                        "team link {} signed by unknown/revoked device {} of user {}",
                        expected_seq, body.author_device_id, body.author_user_id
                    ))
                })?;
            author_pk.verify(TEAM_SIGCHAIN_DOMAIN, &link.body_cbor, &link.signature)?;

            if expected_seq == 1 {
                if body.prev_hash != Hash32::ZERO {
                    return Err(CryptoError::SigChain(
                        "team link 1 prev_hash must be zero".into(),
                    ));
                }
                let derived_tid = TeamId::derive_from_bytes(&link.body_cbor);
                if let Some(exp) = expected_team_id {
                    if &derived_tid != exp {
                        return Err(CryptoError::SigChain(
                            "derived team_id does not match expected team_id".into(),
                        ));
                    }
                }
                let (ptk_gen, key_boxes, encrypted_meta) = match body.payload {
                    TeamLinkPayload::Create {
                        ptk_gen,
                        key_boxes,
                        encrypted_meta,
                    } => (ptk_gen, key_boxes, encrypted_meta),
                    _ => {
                        return Err(CryptoError::SigChain(
                            "team link 1 must be Create payload".into(),
                        ))
                    }
                };
                if ptk_gen != 1 {
                    return Err(CryptoError::SigChain("genesis ptk_gen must be 1".into()));
                }
                let mut members = BTreeMap::new();
                members.insert(body.author_user_id, TeamRole::Admin);
                let mut roles_by_epoch = BTreeMap::new();
                roles_by_epoch.insert(1, members.clone());
                let mut roles_by_seq = BTreeMap::new();
                roles_by_seq.insert(1, members.clone());
                let mut ptk_gen_by_seq = BTreeMap::new();
                ptk_gen_by_seq.insert(1, 1);

                let mut box_map = BTreeMap::new();
                for kb in key_boxes {
                    box_map.insert((kb.ptk_gen, kb.target_user_id), (true, kb));
                }

                state = Some(Self {
                    team_id: derived_tid,
                    head_seq: 1,
                    head_hash: link.link_hash,
                    current_ptk_gen: 1,
                    members,
                    roles_by_epoch,
                    roles_by_seq,
                    ptk_gen_by_seq,
                    key_boxes: box_map,
                    wrapped_prev_ptks: BTreeMap::new(),
                    encrypted_meta,
                });
            } else {
                let st = state.as_mut().unwrap();
                if body.prev_hash != st.head_hash {
                    return Err(CryptoError::SigChain(format!(
                        "team link {} prev_hash broken",
                        expected_seq
                    )));
                }
                // Only an active Admin may mutate Team SigChain!
                match st.members.get(&body.author_user_id) {
                    Some(TeamRole::Admin) => {}
                    _ => {
                        return Err(CryptoError::SigChain(format!(
                            "team link {} author {} is not an active Admin",
                            expected_seq, body.author_user_id
                        )));
                    }
                }

                match body.payload {
                    TeamLinkPayload::Create { .. } => {
                        return Err(CryptoError::SigChain("duplicate team Create link".into()));
                    }
                    TeamLinkPayload::AddMember {
                        target_user_id,
                        role,
                        key_boxes,
                    } => {
                        if st.members.contains_key(&target_user_id) {
                            return Err(CryptoError::SigChain("member already in team".into()));
                        }
                        st.members.insert(target_user_id, role);
                        st.roles_by_epoch
                            .entry(st.current_ptk_gen)
                            .or_default()
                            .insert(target_user_id, role);
                        st.roles_by_seq.insert(expected_seq, st.members.clone());
                        st.ptk_gen_by_seq.insert(expected_seq, st.current_ptk_gen);
                        for kb in key_boxes {
                            st.key_boxes
                                .insert((kb.ptk_gen, kb.target_user_id), (false, kb));
                        }
                    }
                    TeamLinkPayload::ChangeRole {
                        target_user_id,
                        new_role,
                        rotated_ptk_gen,
                        key_boxes,
                        wrapped_prev_ptk,
                    } => {
                        if !st.members.contains_key(&target_user_id) {
                            return Err(CryptoError::SigChain(
                                "target is not a team member".into(),
                            ));
                        }
                        st.members.insert(target_user_id, new_role);
                        if let Some(new_gen) = rotated_ptk_gen {
                            if new_gen != st.current_ptk_gen + 1 {
                                return Err(CryptoError::SigChain(
                                    "rotated_ptk_gen must increment by 1".into(),
                                ));
                            }
                            let wrapped = wrapped_prev_ptk.ok_or_else(|| {
                                CryptoError::SigChain("missing wrapped_prev_ptk".into())
                            })?;
                            st.current_ptk_gen = new_gen;
                            st.wrapped_prev_ptks.insert(new_gen, wrapped);
                        }
                        // Keep the epoch map aligned with the generation that is current after
                        // this link. Authorization for new writes uses roles_by_seq, so a
                        // promotion without rotation cannot rewrite an earlier sequence.
                        st.roles_by_epoch
                            .insert(st.current_ptk_gen, st.members.clone());
                        st.roles_by_seq.insert(expected_seq, st.members.clone());
                        st.ptk_gen_by_seq.insert(expected_seq, st.current_ptk_gen);
                        for kb in key_boxes {
                            st.key_boxes
                                .insert((kb.ptk_gen, kb.target_user_id), (false, kb));
                        }
                    }
                    TeamLinkPayload::RemoveMember {
                        target_user_id,
                        new_ptk_gen,
                        key_boxes,
                        wrapped_prev_ptk,
                    } => {
                        if !st.members.contains_key(&target_user_id) {
                            return Err(CryptoError::SigChain("cannot remove non-member".into()));
                        }
                        if new_ptk_gen != st.current_ptk_gen + 1 {
                            return Err(CryptoError::SigChain(
                                "member removal MUST rotate PTK generation by +1".into(),
                            ));
                        }
                        // Ensure the removed member does NOT receive a key box for the new epoch!
                        if key_boxes
                            .iter()
                            .any(|kb| kb.target_user_id == target_user_id)
                        {
                            return Err(CryptoError::SigChain(
                                "removed member must not receive new PTK key box".into(),
                            ));
                        }
                        st.members.remove(&target_user_id);
                        st.current_ptk_gen = new_ptk_gen;
                        st.roles_by_epoch
                            .insert(st.current_ptk_gen, st.members.clone());
                        st.roles_by_seq.insert(expected_seq, st.members.clone());
                        st.ptk_gen_by_seq.insert(expected_seq, st.current_ptk_gen);
                        st.wrapped_prev_ptks.insert(new_ptk_gen, wrapped_prev_ptk);
                        for kb in key_boxes {
                            st.key_boxes
                                .insert((kb.ptk_gen, kb.target_user_id), (false, kb));
                        }
                    }
                    TeamLinkPayload::RotateKey {
                        new_ptk_gen,
                        key_boxes,
                        wrapped_prev_ptk,
                    } => {
                        if new_ptk_gen != st.current_ptk_gen + 1 {
                            return Err(CryptoError::SigChain(
                                "RotateKey must increment ptk_gen by 1".into(),
                            ));
                        }
                        st.current_ptk_gen = new_ptk_gen;
                        st.roles_by_epoch
                            .insert(st.current_ptk_gen, st.members.clone());
                        st.roles_by_seq.insert(expected_seq, st.members.clone());
                        st.ptk_gen_by_seq.insert(expected_seq, st.current_ptk_gen);
                        st.wrapped_prev_ptks.insert(new_ptk_gen, wrapped_prev_ptk);
                        for kb in key_boxes {
                            st.key_boxes
                                .insert((kb.ptk_gen, kb.target_user_id), (false, kb));
                        }
                    }
                }
                st.head_seq = body.seq;
                st.head_hash = link.link_hash;
            }
        }

        state.ok_or_else(|| CryptoError::SigChain("failed to build team state".into()))
    }

    /// Check if `user_id` had write or admin permission at `epoch`.
    /// Legacy events that lack a Team SigChain sequence still use this check.
    pub fn can_user_write_at_epoch(&self, user_id: &UserId, epoch: u32) -> bool {
        self.roles_by_epoch
            .get(&epoch)
            .and_then(|m| m.get(user_id))
            .map(|r| r.can_write())
            .unwrap_or(false)
    }

    /// Check if `user_id` had write or admin permission at Team SigChain sequence `seq`.
    pub fn can_user_write_at_seq(&self, user_id: &UserId, seq: u64) -> bool {
        if seq == 0 || seq > self.head_seq {
            return false;
        }
        self.roles_by_seq
            .get(&seq)
            .and_then(|m| m.get(user_id))
            .map(|r| r.can_write())
            .unwrap_or(false)
    }

    /// PTK generation that was current at Team SigChain sequence `seq`.
    pub fn ptk_gen_at_seq(&self, seq: u64) -> Option<u32> {
        self.ptk_gen_by_seq.get(&seq).copied()
    }

    /// Authorize a team write.
    ///
    /// `team_link_seq == 0` is the legacy rule: fall back to the epoch role map.
    /// New writes must name a sequence at or before the verified head, use the PTK
    /// generation that was current at that sequence, and come from a writer at that sequence.
    pub fn authorize_write_at(&self, user_id: &UserId, epoch: u32, team_link_seq: u64) -> bool {
        if team_link_seq == 0 {
            return self.can_user_write_at_epoch(user_id, epoch);
        }
        match self.ptk_gen_at_seq(team_link_seq) {
            Some(gen) if gen == epoch => self.can_user_write_at_seq(user_id, team_link_seq),
            _ => false,
        }
    }

    /// Recover all PTK generations accessible to `user_id` using their PUK secrets (by puk_gen).
    /// Unwraps the highest epoch key box available and walks the reverse PTK chain down to epoch 1.
    pub fn recover_ptk_ring(
        &self,
        user_id: &UserId,
        user_puks: &BTreeMap<u32, PukSecretPayload>,
    ) -> Result<BTreeMap<u32, SymKey>> {
        let mut ring = BTreeMap::new();

        // First unwrap any direct key boxes addressed to this user.
        for ((ptk_gen, uid), (is_genesis_aad, kb)) in &self.key_boxes {
            if uid != user_id {
                continue;
            }
            if let Some(puk) = user_puks.get(&kb.target_puk_gen) {
                let aad_tid = if *is_genesis_aad {
                    TeamId::from_bytes([0u8; 32])
                } else {
                    self.team_id
                };
                if let Ok(ptk) = unwrap_ptk_for_member(&aad_tid, puk, kb) {
                    ring.insert(*ptk_gen, ptk);
                }
            }
        }

        // Walk downward from highest unwrapped epoch via reverse seed chain.
        if let Some(&max_gen) = ring.keys().next_back() {
            for g in (2..=max_gen).rev() {
                if !ring.contains_key(&(g - 1)) {
                    if let (Some(curr), Some(env)) = (ring.get(&g), self.wrapped_prev_ptks.get(&g))
                    {
                        let prev = unwrap_prev_ptk(&self.team_id, g, curr, g - 1, env)?;
                        ring.insert(g - 1, prev);
                    }
                }
            }
        }

        Ok(ring)
    }
}
