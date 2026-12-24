use thiserror::Error;

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("invalid identifier encoding: {0}")]
    InvalidId(String),

    #[error("key generation failed: {0}")]
    KeyGen(String),

    #[error("invalid key material: {0}")]
    InvalidKey(String),

    #[error("encapsulation failed: {0}")]
    Encapsulation(String),

    #[error("decapsulation failed: {0}")]
    Decapsulation(String),

    #[error("signature generation failed: {0}")]
    Signing(String),

    #[error("signature verification failed: {0}")]
    Verification(String),

    #[error("AEAD encryption failed")]
    EncryptFailed,

    #[error("AEAD decryption failed (tampered ciphertext, wrong key, or AAD mismatch)")]
    DecryptFailed,

    #[error("serialization error: {0}")]
    Serialization(String),

    #[error("unsupported crypto suite version: {0}")]
    UnsupportedSuite(u16),

    #[error("sigchain verification failed: {0}")]
    SigChain(String),

    #[error("OPRF error: {0}")]
    Oprf(String),

    #[error("merkle proof verification failed: {0}")]
    Merkle(String),

    #[error("TLS/certificate error: {0}")]
    Tls(String),

    #[error("mnemonic error: {0}")]
    Mnemonic(String),
}

pub type Result<T> = std::result::Result<T, CryptoError>;
