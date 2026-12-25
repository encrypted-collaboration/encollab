use bip39::{Language, Mnemonic};
use ed25519_dalek::{
    Signature as Ed25519Sig, Signer as _, SigningKey, Verifier as _, VerifyingKey,
};
use fips203::ml_kem_768;
use fips203::traits::{Decaps, Encaps, KeyGen as KemKeyGen, SerDes as KemSerDes};
use fips204::ml_dsa_65;
use fips204::traits::{
    KeyGen as DsaKeyGen, SerDes as DsaSerDes, Signer as DsaSigner, Verifier as DsaVerifier,
};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use x25519_dalek::{PublicKey as X25519Pub, StaticSecret as X25519Sec};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::aead::{aead_decrypt, aead_encrypt, EncryptedEnvelope, SymKey, SUITE_VERSION_V1};
use crate::error::{CryptoError, Result};
use crate::ids::DeviceId;

// ============================================================================
// Hybrid KEM: X25519 + ML-KEM-768 (FIPS 203)
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HybridKemPublicKey {
    #[serde(with = "serde_bytes")]
    pub x25519: Vec<u8>, // 32 bytes
    #[serde(with = "serde_bytes")]
    pub ml_kem_768: Vec<u8>, // 1184 bytes
}

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct HybridKemSecretKey {
    x25519: [u8; 32],
    ml_kem_768: Vec<u8>, // 2400 bytes
}

#[derive(Clone)]
pub struct HybridKemKeypair {
    pub public: HybridKemPublicKey,
    secret: HybridKemSecretKey,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HybridKemCiphertext {
    #[serde(with = "serde_bytes")]
    pub x25519_ephemeral_pk: Vec<u8>, // 32 bytes
    #[serde(with = "serde_bytes")]
    pub ml_kem_768_ct: Vec<u8>, // 1088 bytes
}

/// Serializable secret key export (for encrypted local keystore storage only).
#[derive(Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct HybridKemSecretBytes {
    #[serde(with = "serde_bytes")]
    pub x25519: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub ml_kem_768_ek: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub ml_kem_768: Vec<u8>,
}

impl HybridKemKeypair {
    pub fn generate() -> Result<Self> {
        let mut x_seed = [0u8; 32];
        OsRng.fill_bytes(&mut x_seed);
        let x_sec = X25519Sec::from(x_seed);
        let x_pub = X25519Pub::from(&x_sec);
        x_seed.zeroize();

        let (ek, dk) = ml_kem_768::KG::try_keygen()
            .map_err(|e| CryptoError::KeyGen(format!("ml-kem-768 keygen: {e}")))?;

        Ok(Self {
            public: HybridKemPublicKey {
                x25519: x_pub.as_bytes().to_vec(),
                ml_kem_768: ek.into_bytes().to_vec(),
            },
            secret: HybridKemSecretKey {
                x25519: x_sec.to_bytes(),
                ml_kem_768: dk.into_bytes().to_vec(),
            },
        })
    }

    pub fn from_seed(master_seed: &[u8; 32]) -> Result<Self> {
        let mut x_seed = blake3::derive_key("encollab-v1-paper-x25519", master_seed);
        let mut kem_d = blake3::derive_key("encollab-v1-paper-mlkem-d", master_seed);
        let mut kem_z = blake3::derive_key("encollab-v1-paper-mlkem-z", master_seed);

        let x_sec = X25519Sec::from(x_seed);
        let x_pub = X25519Pub::from(&x_sec);
        let (ek, dk) = ml_kem_768::KG::keygen_from_seed(kem_d, kem_z);

        x_seed.zeroize();
        kem_d.zeroize();
        kem_z.zeroize();

        Ok(Self {
            public: HybridKemPublicKey {
                x25519: x_pub.as_bytes().to_vec(),
                ml_kem_768: ek.into_bytes().to_vec(),
            },
            secret: HybridKemSecretKey {
                x25519: x_sec.to_bytes(),
                ml_kem_768: dk.into_bytes().to_vec(),
            },
        })
    }

    pub fn from_secret_bytes(bytes: &HybridKemSecretBytes) -> Result<Self> {
        let x_arr: [u8; 32] = bytes
            .x25519
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::InvalidKey("invalid x25519 secret length".into()))?;
        let x_sec = X25519Sec::from(x_arr);
        let x_pub = X25519Pub::from(&x_sec);

        let dk_arr: [u8; ml_kem_768::DK_LEN] = bytes
            .ml_kem_768
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::InvalidKey("invalid ml-kem-768 dk length".into()))?;
        let _dk = ml_kem_768::DecapsKey::try_from_bytes(dk_arr)
            .map_err(|e| CryptoError::InvalidKey(format!("ml-kem-768 dk parse: {e}")))?;
        let ek_arr: [u8; ml_kem_768::EK_LEN] = bytes
            .ml_kem_768_ek
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::InvalidKey("invalid ml-kem-768 ek length".into()))?;
        let _ek = ml_kem_768::EncapsKey::try_from_bytes(ek_arr)
            .map_err(|e| CryptoError::InvalidKey(format!("ml-kem-768 ek parse: {e}")))?;

        Ok(Self {
            public: HybridKemPublicKey {
                x25519: x_pub.as_bytes().to_vec(),
                ml_kem_768: bytes.ml_kem_768_ek.clone(),
            },
            secret: HybridKemSecretKey {
                x25519: x_sec.to_bytes(),
                ml_kem_768: bytes.ml_kem_768.clone(),
            },
        })
    }

    pub fn export_secret_bytes(&self) -> HybridKemSecretBytes {
        HybridKemSecretBytes {
            x25519: self.secret.x25519.to_vec(),
            ml_kem_768_ek: self.public.ml_kem_768.clone(),
            ml_kem_768: self.secret.ml_kem_768.clone(),
        }
    }

    pub fn decapsulate(&self, ct: &HybridKemCiphertext) -> Result<SymKey> {
        let eph_arr: [u8; 32] = ct
            .x25519_ephemeral_pk
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::Decapsulation("invalid x25519 ephemeral pk".into()))?;
        let eph_pub = X25519Pub::from(eph_arr);
        let x_sec = X25519Sec::from(self.secret.x25519);
        let ss_x = x_sec.diffie_hellman(&eph_pub);

        let dk_arr: [u8; ml_kem_768::DK_LEN] = self
            .secret
            .ml_kem_768
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::InvalidKey("invalid ml-kem-768 dk".into()))?;
        let dk = ml_kem_768::DecapsKey::try_from_bytes(dk_arr)
            .map_err(|e| CryptoError::Decapsulation(format!("dk parse: {e}")))?;

        let ct_arr: [u8; ml_kem_768::CT_LEN] = ct
            .ml_kem_768_ct
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::Decapsulation("invalid ml-kem-768 ct length".into()))?;
        let kem_ct = ml_kem_768::CipherText::try_from_bytes(ct_arr)
            .map_err(|e| CryptoError::Decapsulation(format!("ct parse: {e}")))?;

        let ss_pq = dk
            .try_decaps(&kem_ct)
            .map_err(|e| CryptoError::Decapsulation(format!("ml-kem decaps: {e}")))?;

        Ok(combine_hybrid_kem_secret(
            ss_x.as_bytes(),
            &ss_pq.into_bytes(),
            &ct.x25519_ephemeral_pk,
            &ct.ml_kem_768_ct,
            &self.public.x25519,
            &self.public.ml_kem_768,
        ))
    }
}

impl HybridKemPublicKey {
    pub fn encapsulate(&self) -> Result<(SymKey, HybridKemCiphertext)> {
        let recip_x_arr: [u8; 32] = self
            .x25519
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::InvalidKey("invalid x25519 public key length".into()))?;
        let recip_x_pub = X25519Pub::from(recip_x_arr);

        let mut eph_seed = [0u8; 32];
        OsRng.fill_bytes(&mut eph_seed);
        let eph_sec = X25519Sec::from(eph_seed);
        let eph_pub = X25519Pub::from(&eph_sec);
        eph_seed.zeroize();
        let ss_x = eph_sec.diffie_hellman(&recip_x_pub);

        let ek_arr: [u8; ml_kem_768::EK_LEN] = self
            .ml_kem_768
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::InvalidKey("invalid ml-kem-768 ek length".into()))?;
        let ek = ml_kem_768::EncapsKey::try_from_bytes(ek_arr)
            .map_err(|e| CryptoError::Encapsulation(format!("ek parse: {e}")))?;
        let (ss_pq, kem_ct) = ek
            .try_encaps()
            .map_err(|e| CryptoError::Encapsulation(format!("ml-kem encaps: {e}")))?;

        let ct = HybridKemCiphertext {
            x25519_ephemeral_pk: eph_pub.as_bytes().to_vec(),
            ml_kem_768_ct: kem_ct.into_bytes().to_vec(),
        };

        let shared = combine_hybrid_kem_secret(
            ss_x.as_bytes(),
            &ss_pq.into_bytes(),
            &ct.x25519_ephemeral_pk,
            &ct.ml_kem_768_ct,
            &self.x25519,
            &self.ml_kem_768,
        );

        Ok((shared, ct))
    }
}

/// Combiner following X-Wing / IETF hybrid KEM combiner best practices:
/// binds both shared secrets, ciphertexts, and recipient public keys under a domain tag.
fn combine_hybrid_kem_secret(
    ss_x: &[u8],
    ss_pq: &[u8],
    ct_x: &[u8],
    ct_pq: &[u8],
    pk_x: &[u8],
    pk_pq: &[u8],
) -> SymKey {
    let mut hasher = blake3::Hasher::new_derive_key("encollab-v1-hybrid-kem-x25519-mlkem768");
    hasher.update(ss_x);
    hasher.update(ss_pq);
    hasher.update(ct_x);
    hasher.update(ct_pq);
    hasher.update(pk_x);
    hasher.update(pk_pq);
    let mut out = [0u8; 32];
    hasher.finalize_xof().fill(&mut out);
    SymKey::from_bytes(out)
}

/// Anonymous PQ-hybrid sealed box (KEM + XChaCha20-Poly1305).
/// Used for PTK/PUK key wrapping and anonymous contact requests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealedBox {
    pub suite_version: u16,
    pub kem_ct: HybridKemCiphertext,
    pub envelope: EncryptedEnvelope,
}

pub fn seal_box(recipient: &HybridKemPublicKey, aad: &[u8], plaintext: &[u8]) -> Result<SealedBox> {
    let (shared, kem_ct) = recipient.encapsulate()?;
    let envelope = aead_encrypt(&shared, aad, plaintext)?;
    Ok(SealedBox {
        suite_version: SUITE_VERSION_V1,
        kem_ct,
        envelope,
    })
}

pub fn open_box(recipient: &HybridKemKeypair, aad: &[u8], boxed: &SealedBox) -> Result<Vec<u8>> {
    if boxed.suite_version != SUITE_VERSION_V1 {
        return Err(CryptoError::UnsupportedSuite(boxed.suite_version));
    }
    let shared = recipient.decapsulate(&boxed.kem_ct)?;
    aead_decrypt(&shared, aad, &boxed.envelope)
}

// ============================================================================
// Hybrid Signatures: Ed25519 + ML-DSA-65 (FIPS 204)
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HybridSignPublicKey {
    #[serde(with = "serde_bytes")]
    pub ed25519: Vec<u8>, // 32 bytes
    #[serde(with = "serde_bytes")]
    pub ml_dsa_65: Vec<u8>, // 1952 bytes
}

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
struct HybridSignSecretKey {
    ed25519: [u8; 32],
    ml_dsa_65: Vec<u8>, // 4032 bytes
}

#[derive(Clone)]
pub struct HybridSignKeypair {
    pub public: HybridSignPublicKey,
    secret: HybridSignSecretKey,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HybridSignature {
    pub suite_version: u16,
    #[serde(with = "serde_bytes")]
    pub ed25519_sig: Vec<u8>, // 64 bytes
    #[serde(with = "serde_bytes")]
    pub ml_dsa_65_sig: Vec<u8>, // 3309 bytes
}

#[derive(Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct HybridSignSecretBytes {
    #[serde(with = "serde_bytes")]
    pub ed25519: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub ml_dsa_65: Vec<u8>,
}

impl HybridSignKeypair {
    pub fn generate() -> Result<Self> {
        let mut ed_seed = [0u8; 32];
        OsRng.fill_bytes(&mut ed_seed);
        let ed_sk = SigningKey::from_bytes(&ed_seed);
        let ed_pk = ed_sk.verifying_key();
        ed_seed.zeroize();

        let (pq_pk, pq_sk) = ml_dsa_65::try_keygen()
            .map_err(|e| CryptoError::KeyGen(format!("ml-dsa-65 keygen: {e}")))?;

        Ok(Self {
            public: HybridSignPublicKey {
                ed25519: ed_pk.to_bytes().to_vec(),
                ml_dsa_65: pq_pk.into_bytes().to_vec(),
            },
            secret: HybridSignSecretKey {
                ed25519: ed_sk.to_bytes(),
                ml_dsa_65: pq_sk.into_bytes().to_vec(),
            },
        })
    }

    /// Deterministically derive a hybrid signing keypair from a 32-byte master seed
    /// (used for 24-word BIP-39 Backup Paper Keys).
    pub fn from_seed(master_seed: &[u8; 32]) -> Result<Self> {
        let mut ed_seed = blake3::derive_key("encollab-v1-paper-ed25519", master_seed);
        let mut pq_seed = blake3::derive_key("encollab-v1-paper-mldsa65", master_seed);

        let ed_sk = SigningKey::from_bytes(&ed_seed);
        let ed_pk = ed_sk.verifying_key();
        let (pq_pk, pq_sk) = ml_dsa_65::KG::keygen_from_seed(&pq_seed);

        ed_seed.zeroize();
        pq_seed.zeroize();

        Ok(Self {
            public: HybridSignPublicKey {
                ed25519: ed_pk.to_bytes().to_vec(),
                ml_dsa_65: pq_pk.into_bytes().to_vec(),
            },
            secret: HybridSignSecretKey {
                ed25519: ed_sk.to_bytes(),
                ml_dsa_65: pq_sk.into_bytes().to_vec(),
            },
        })
    }

    pub fn from_secret_bytes(bytes: &HybridSignSecretBytes) -> Result<Self> {
        let ed_arr: [u8; 32] = bytes
            .ed25519
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::InvalidKey("invalid ed25519 sk length".into()))?;
        let ed_sk = SigningKey::from_bytes(&ed_arr);
        let ed_pk = ed_sk.verifying_key();

        let pq_arr: [u8; ml_dsa_65::SK_LEN] = bytes
            .ml_dsa_65
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::InvalidKey("invalid ml-dsa-65 sk length".into()))?;
        let pq_sk = ml_dsa_65::PrivateKey::try_from_bytes(pq_arr)
            .map_err(|e| CryptoError::InvalidKey(format!("ml-dsa-65 sk parse: {e}")))?;
        let pq_pk = pq_sk.get_public_key();

        Ok(Self {
            public: HybridSignPublicKey {
                ed25519: ed_pk.to_bytes().to_vec(),
                ml_dsa_65: pq_pk.into_bytes().to_vec(),
            },
            secret: HybridSignSecretKey {
                ed25519: ed_sk.to_bytes(),
                ml_dsa_65: bytes.ml_dsa_65.clone(),
            },
        })
    }

    pub fn export_secret_bytes(&self) -> HybridSignSecretBytes {
        HybridSignSecretBytes {
            ed25519: self.secret.ed25519.to_vec(),
            ml_dsa_65: self.secret.ml_dsa_65.clone(),
        }
    }

    /// Sign a message with domain separation using BOTH Ed25519 and ML-DSA-65.
    pub fn sign(&self, domain: &str, message: &[u8]) -> Result<HybridSignature> {
        let digest = domain_message_digest(domain, message);

        let ed_sk = SigningKey::from_bytes(&self.secret.ed25519);
        let ed_sig = ed_sk.sign(&digest);

        let pq_arr: [u8; ml_dsa_65::SK_LEN] = self
            .secret
            .ml_dsa_65
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::InvalidKey("invalid ml-dsa-65 sk".into()))?;
        let pq_sk = ml_dsa_65::PrivateKey::try_from_bytes(pq_arr)
            .map_err(|e| CryptoError::Signing(format!("ml-dsa-65 sk parse: {e}")))?;
        let pq_sig = pq_sk
            .try_sign(&digest, domain.as_bytes())
            .map_err(|e| CryptoError::Signing(format!("ml-dsa-65 sign: {e}")))?;

        Ok(HybridSignature {
            suite_version: SUITE_VERSION_V1,
            ed25519_sig: ed_sig.to_bytes().to_vec(),
            ml_dsa_65_sig: pq_sig.to_vec(),
        })
    }
}

impl HybridSignPublicKey {
    /// Verify a hybrid signature. Succeeds ONLY if BOTH Ed25519 AND ML-DSA-65 verify.
    pub fn verify(&self, domain: &str, message: &[u8], sig: &HybridSignature) -> Result<()> {
        if sig.suite_version != SUITE_VERSION_V1 {
            return Err(CryptoError::UnsupportedSuite(sig.suite_version));
        }
        let digest = domain_message_digest(domain, message);

        let ed_pk_arr: [u8; 32] = self
            .ed25519
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::InvalidKey("invalid ed25519 pk".into()))?;
        let ed_pk = VerifyingKey::from_bytes(&ed_pk_arr)
            .map_err(|e| CryptoError::InvalidKey(format!("ed25519 pk: {e}")))?;
        let ed_sig_arr: [u8; 64] = sig
            .ed25519_sig
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::Verification("invalid ed25519 sig length".into()))?;
        let ed_sig = Ed25519Sig::from_bytes(&ed_sig_arr);
        ed_pk
            .verify(&digest, &ed_sig)
            .map_err(|_| CryptoError::Verification("ed25519 signature invalid".into()))?;

        let pq_pk_arr: [u8; ml_dsa_65::PK_LEN] = self
            .ml_dsa_65
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::InvalidKey("invalid ml-dsa-65 pk".into()))?;
        let pq_pk = ml_dsa_65::PublicKey::try_from_bytes(pq_pk_arr)
            .map_err(|e| CryptoError::InvalidKey(format!("ml-dsa-65 pk: {e}")))?;
        let pq_sig_arr: [u8; ml_dsa_65::SIG_LEN] = sig
            .ml_dsa_65_sig
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::Verification("invalid ml-dsa-65 sig length".into()))?;
        if !pq_pk.verify(&digest, &pq_sig_arr, domain.as_bytes()) {
            return Err(CryptoError::Verification(
                "ml-dsa-65 signature invalid".into(),
            ));
        }

        Ok(())
    }
}

fn domain_message_digest(domain: &str, message: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"encollab-v1-sig:");
    hasher.update(domain.as_bytes());
    hasher.update(&[0u8]);
    hasher.update(message);
    *hasher.finalize().as_bytes()
}

// ============================================================================
// Device Key Bundle & 24-Word Backup Paper Key
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevicePublicBundle {
    pub sign: HybridSignPublicKey,
    pub kem: HybridKemPublicKey,
}

impl DevicePublicBundle {
    pub fn device_id(&self) -> DeviceId {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&self.sign.ed25519);
        bytes.extend_from_slice(&self.sign.ml_dsa_65);
        bytes.extend_from_slice(&self.kem.x25519);
        bytes.extend_from_slice(&self.kem.ml_kem_768);
        DeviceId::derive_from_bytes(&bytes)
    }
}

#[derive(Clone)]
pub struct DeviceKeypair {
    pub sign: HybridSignKeypair,
    pub kem: HybridKemKeypair,
}

#[derive(Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct DeviceSecretBytes {
    pub sign: HybridSignSecretBytes,
    pub kem: HybridKemSecretBytes,
}

impl DeviceKeypair {
    pub fn generate() -> Result<Self> {
        Ok(Self {
            sign: HybridSignKeypair::generate()?,
            kem: HybridKemKeypair::generate()?,
        })
    }

    pub fn public_bundle(&self) -> DevicePublicBundle {
        DevicePublicBundle {
            sign: self.sign.public.clone(),
            kem: self.kem.public.clone(),
        }
    }

    pub fn device_id(&self) -> DeviceId {
        self.public_bundle().device_id()
    }

    pub fn export_secret_bytes(&self) -> DeviceSecretBytes {
        DeviceSecretBytes {
            sign: self.sign.export_secret_bytes(),
            kem: self.kem.export_secret_bytes(),
        }
    }

    pub fn from_secret_bytes(bytes: &DeviceSecretBytes) -> Result<Self> {
        Ok(Self {
            sign: HybridSignKeypair::from_secret_bytes(&bytes.sign)?,
            kem: HybridKemKeypair::from_secret_bytes(&bytes.kem)?,
        })
    }
}

/// 24-word BIP-39 backup paper key for FOKS-style account recovery.
pub struct PaperKey {
    mnemonic: Mnemonic,
    pub sign: HybridSignKeypair,
    pub kem: HybridKemKeypair,
}

impl PaperKey {
    pub fn generate() -> Result<Self> {
        let mut entropy = [0u8; 32];
        OsRng.fill_bytes(&mut entropy);
        let mnemonic = Mnemonic::from_entropy_in(Language::English, &entropy)
            .map_err(|e| CryptoError::Mnemonic(e.to_string()))?;
        let sign = HybridSignKeypair::from_seed(&entropy)?;
        let kem = HybridKemKeypair::from_seed(&entropy)?;
        entropy.zeroize();
        Ok(Self {
            mnemonic,
            sign,
            kem,
        })
    }

    pub fn from_phrase(phrase: &str) -> Result<Self> {
        let mnemonic = Mnemonic::parse_in_normalized(Language::English, phrase)
            .map_err(|e| CryptoError::Mnemonic(e.to_string()))?;
        let mut entropy_vec = mnemonic.to_entropy();
        let mut entropy: [u8; 32] = entropy_vec
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::Mnemonic("expected 24-word (256-bit) mnemonic".into()))?;
        entropy_vec.zeroize();
        let sign = HybridSignKeypair::from_seed(&entropy)?;
        let kem = HybridKemKeypair::from_seed(&entropy)?;
        entropy.zeroize();
        Ok(Self {
            mnemonic,
            sign,
            kem,
        })
    }

    pub fn phrase(&self) -> String {
        self.mnemonic.to_string()
    }
}
