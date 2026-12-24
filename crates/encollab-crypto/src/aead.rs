use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::error::{CryptoError, Result};

/// Cryptographic protocol suite version 1:
/// X25519+ML-KEM-768, Ed25519+ML-DSA-65, XChaCha20-Poly1305, BLAKE3.
pub const SUITE_VERSION_V1: u16 = 1;

/// A 256-bit symmetric key that is zeroized on drop.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct SymKey(pub [u8; 32]);

impl SymKey {
    pub fn random() -> Self {
        let mut bytes = [0u8; 32];
        OsRng.fill_bytes(&mut bytes);
        Self(bytes)
    }

    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Derive a domain-separated 32-byte subkey using BLAKE3 derive_key mode.
    pub fn derive_subkey(&self, context: &str) -> Self {
        let derived = blake3::derive_key(context, &self.0);
        Self(derived)
    }

    /// Derive a subkey bound to an additional input (e.g., team_id, epoch, path).
    pub fn derive_subkey_with_salt(&self, context: &str, salt: &[u8]) -> Self {
        let mut buf = Vec::with_capacity(32 + salt.len());
        buf.extend_from_slice(&self.0);
        buf.extend_from_slice(salt);
        let derived = blake3::derive_key(context, &buf);
        buf.zeroize();
        Self(derived)
    }
}

impl std::fmt::Debug for SymKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SymKey([REDACTED])")
    }
}

/// Authenticated encrypted envelope with explicit suite version and 192-bit nonce.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncryptedEnvelope {
    pub suite_version: u16,
    #[serde(with = "serde_bytes")]
    pub nonce: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub ciphertext: Vec<u8>,
}

/// Encrypt plaintext with XChaCha20-Poly1305 and bind AAD (plus suite version).
pub fn aead_encrypt(key: &SymKey, aad: &[u8], plaintext: &[u8]) -> Result<EncryptedEnvelope> {
    let cipher = XChaCha20Poly1305::new(key.as_bytes().into());
    let mut nonce_bytes = [0u8; 24];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = XNonce::from_slice(&nonce_bytes);

    let full_aad = build_versioned_aad(SUITE_VERSION_V1, aad);
    let ciphertext = cipher
        .encrypt(
            nonce,
            Payload {
                msg: plaintext,
                aad: &full_aad,
            },
        )
        .map_err(|_| CryptoError::EncryptFailed)?;

    Ok(EncryptedEnvelope {
        suite_version: SUITE_VERSION_V1,
        nonce: nonce_bytes.to_vec(),
        ciphertext,
    })
}

/// Decrypt an `EncryptedEnvelope` verifying suite version and AAD.
pub fn aead_decrypt(key: &SymKey, aad: &[u8], env: &EncryptedEnvelope) -> Result<Vec<u8>> {
    if env.suite_version != SUITE_VERSION_V1 {
        return Err(CryptoError::UnsupportedSuite(env.suite_version));
    }
    if env.nonce.len() != 24 {
        return Err(CryptoError::DecryptFailed);
    }
    let cipher = XChaCha20Poly1305::new(key.as_bytes().into());
    let nonce = XNonce::from_slice(&env.nonce);
    let full_aad = build_versioned_aad(env.suite_version, aad);
    cipher
        .decrypt(
            nonce,
            Payload {
                msg: &env.ciphertext,
                aad: &full_aad,
            },
        )
        .map_err(|_| CryptoError::DecryptFailed)
}

fn build_versioned_aad(suite: u16, aad: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + aad.len());
    out.extend_from_slice(&suite.to_be_bytes());
    out.extend_from_slice(aad);
    out
}

/// Derive a 256-bit local keystore encryption key from a user passphrase and 16-byte salt via Argon2id.
pub fn derive_key_from_passphrase(passphrase: &[u8], salt: &[u8; 16]) -> Result<SymKey> {
    // 64 MiB memory, 3 iterations, 1 lane — strong interactive unlock profile.
    let params = Params::new(65536, 3, 1, Some(32))
        .map_err(|e| CryptoError::KeyGen(format!("argon2 params: {e}")))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = [0u8; 32];
    argon2
        .hash_password_into(passphrase, salt, &mut out)
        .map_err(|e| CryptoError::KeyGen(format!("argon2 hash: {e}")))?;
    Ok(SymKey(out))
}
