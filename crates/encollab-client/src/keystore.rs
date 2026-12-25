use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

use encollab_crypto::{
    aead_decrypt, aead_encrypt, derive_key_from_passphrase, from_cbor, to_cbor, CryptoError,
    DeviceKeypair, DeviceSecretBytes, EncryptedEnvelope, HybridKemPublicKey, MerkleRoot,
    PukSecretPayload, ServerRole, UserId,
};

#[derive(Clone, Serialize, Deserialize)]
pub struct KeystorePlaintext {
    pub user_id: UserId,
    pub display_name: String,
    pub server_role: ServerRole,
    pub server_url: String,
    pub server_ca_pem: String,
    /// Optional pinned server TLS leaf certificate PEM (used when bootstrapping without an out-of-band CA).
    #[serde(default)]
    pub server_cert_pem: Option<String>,
    pub client_cert_pem: String,
    pub client_key_pem: String,
    pub device_secrets: DeviceSecretBytes,
    pub puks: BTreeMap<u32, PukSecretPayload>,
    pub pinned_merkle_root: Option<MerkleRoot>,
    pub local_api_token: String,
    #[serde(default)]
    pub paper_kem_pub: Option<HybridKemPublicKey>,
}

#[derive(Serialize, Deserialize)]
struct EncryptedKeystoreFile {
    version: u16,
    #[serde(with = "serde_bytes")]
    salt: Vec<u8>, // 16 bytes
    envelope: EncryptedEnvelope,
}

impl KeystorePlaintext {
    pub fn device_keypair(&self) -> Result<DeviceKeypair, CryptoError> {
        DeviceKeypair::from_secret_bytes(&self.device_secrets)
    }

    pub fn current_puk_gen(&self) -> u32 {
        self.puks.keys().copied().max().unwrap_or(1)
    }

    pub fn current_puk(&self) -> Option<&PukSecretPayload> {
        self.puks.get(&self.current_puk_gen())
    }

    pub fn save_encrypted(
        &self,
        path: &Path,
        passphrase: &str,
    ) -> Result<([u8; 16], encollab_crypto::SymKey), anyhow::Error> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut salt = [0u8; 16];
        OsRng.fill_bytes(&mut salt);
        let key = derive_key_from_passphrase(passphrase.as_bytes(), &salt)?;
        self.save_with_derived_key(path, &salt, &key)?;
        Ok((salt, key))
    }

    pub fn save_with_derived_key(
        &self,
        path: &Path,
        salt: &[u8; 16],
        key: &encollab_crypto::SymKey,
    ) -> Result<(), anyhow::Error> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut pt = to_cbor(self)?;
        let envelope = aead_encrypt(key, b"encollab-v1-local-keystore", &pt)?;
        pt.zeroize();

        let file = EncryptedKeystoreFile {
            version: 1,
            salt: salt.to_vec(),
            envelope,
        };
        let bytes = to_cbor(&file)?;
        fs::write(path, bytes)?;
        Ok(())
    }

    pub fn load_encrypted(
        path: &Path,
        passphrase: &str,
    ) -> Result<(Self, [u8; 16], encollab_crypto::SymKey), anyhow::Error> {
        let bytes = fs::read(path)?;
        let file: EncryptedKeystoreFile = from_cbor(&bytes)?;
        let salt: [u8; 16] = file
            .salt
            .as_slice()
            .try_into()
            .map_err(|_| anyhow::anyhow!("invalid keystore salt length"))?;
        let key = derive_key_from_passphrase(passphrase.as_bytes(), &salt)?;
        let mut pt = aead_decrypt(&key, b"encollab-v1-local-keystore", &file.envelope)?;
        let ks: Self = from_cbor(&pt)?;
        pt.zeroize();
        Ok((ks, salt, key))
    }

    pub fn load_with_derived_key(
        path: &Path,
        key: &encollab_crypto::SymKey,
    ) -> Result<(Self, [u8; 16]), anyhow::Error> {
        let bytes = fs::read(path)?;
        let file: EncryptedKeystoreFile = from_cbor(&bytes)?;
        let salt: [u8; 16] = file
            .salt
            .as_slice()
            .try_into()
            .map_err(|_| anyhow::anyhow!("invalid keystore salt length"))?;
        let mut pt = aead_decrypt(key, b"encollab-v1-local-keystore", &file.envelope)?;
        let ks: Self = from_cbor(&pt)?;
        pt.zeroize();
        Ok((ks, salt))
    }
}

#[derive(Serialize, Deserialize, Zeroize)]
struct AutoUnlockFile {
    version: u16,
    #[serde(with = "serde_bytes")]
    key_bytes: Vec<u8>,
}

pub fn save_autounlock_key(
    path: &Path,
    key: &encollab_crypto::SymKey,
) -> Result<(), anyhow::Error> {
    let mut rec = AutoUnlockFile {
        version: 1,
        key_bytes: key.as_bytes().to_vec(),
    };
    let bytes = to_cbor(&rec)?;
    rec.zeroize();
    fs::write(path, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn load_autounlock_key(path: &Path) -> Result<encollab_crypto::SymKey, anyhow::Error> {
    let bytes = fs::read(path)?;
    let mut rec: AutoUnlockFile = from_cbor(&bytes)?;
    let arr: [u8; 32] = rec
        .key_bytes
        .as_slice()
        .try_into()
        .map_err(|_| anyhow::anyhow!("invalid autounlock key length"))?;
    rec.zeroize();
    Ok(encollab_crypto::SymKey::from_bytes(arr))
}
