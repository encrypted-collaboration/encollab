use rand_core::OsRng;
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use voprf::{BlindedElement, EvaluationElement, OprfClient, OprfServer, Ristretto255};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::error::{CryptoError, Result};

/// Server-held secret OPRF key (RFC 9497 Ristretto255-SHA512).
/// Used to verify invite codes without ever storing plaintext invite codes.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct InviteOprfServerKey {
    seed: [u8; 32],
}

impl InviteOprfServerKey {
    pub fn generate() -> Self {
        let mut seed = [0u8; 32];
        rand_core::RngCore::fill_bytes(&mut OsRng, &mut seed);
        Self { seed }
    }

    pub fn from_bytes(seed: [u8; 32]) -> Self {
        Self { seed }
    }

    pub fn to_bytes(&self) -> [u8; 32] {
        self.seed
    }

    fn server(&self) -> Result<OprfServer<Ristretto255>> {
        OprfServer::<Ristretto255>::new_from_seed(&self.seed, b"encollab-v1-invite-oprf")
            .map_err(|e| CryptoError::Oprf(format!("server init: {e}")))
    }

    /// Evaluate an invite code locally at CLI generation time to produce the
    /// stored verifier hash (caller immediately zeroizes the plaintext invite code).
    pub fn compute_verifier_at_generation(&self, invite_code: &str) -> Result<[u8; 32]> {
        let server = self.server()?;
        let output = server
            .evaluate(invite_code.as_bytes())
            .map_err(|e| CryptoError::Oprf(format!("direct eval: {e}")))?;
        Ok(derive_invite_verifier_key(&output))
    }

    /// Blindly evaluate a client's blinded invite code without seeing the plaintext.
    pub fn blind_evaluate(&self, blinded_bytes: &[u8]) -> Result<Vec<u8>> {
        let server = self.server()?;
        let blinded = BlindedElement::<Ristretto255>::deserialize(blinded_bytes)
            .map_err(|e| CryptoError::Oprf(format!("invalid blinded element: {e}")))?;
        let evaluated = server.blind_evaluate(&blinded);
        Ok(evaluated.serialize().to_vec())
    }
}

/// Client state held across the two-step OPRF invite exchange.
pub struct InviteOprfClientState {
    client: OprfClient<Ristretto255>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BlindedInviteRequest {
    #[serde(with = "serde_bytes")]
    pub blinded_element: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BlindedInviteResponse {
    #[serde(with = "serde_bytes")]
    pub evaluation_element: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub challenge_nonce: Vec<u8>, // 32 bytes
}

/// Step 1 (client): Blind the plaintext invite code before sending to server.
pub fn client_blind_invite(invite_code: &str) -> Result<(InviteOprfClientState, Vec<u8>)> {
    let mut rng = OsRng;
    let res = OprfClient::<Ristretto255>::blind(invite_code.as_bytes(), &mut rng)
        .map_err(|e| CryptoError::Oprf(format!("blind: {e}")))?;
    Ok((
        InviteOprfClientState { client: res.state },
        res.message.serialize().to_vec(),
    ))
}

impl InviteOprfClientState {
    /// Step 2 (client): Unblind the server evaluation and produce a replay-resistant
    /// MAC proof bound to `(challenge_nonce, link1_hash, device_pubkey_bytes)`.
    pub fn finalize_proof(
        self,
        invite_code: &str,
        evaluation_bytes: &[u8],
        challenge_nonce: &[u8],
        link1_hash: &[u8; 32],
        device_id_bytes: &[u8; 32],
    ) -> Result<[u8; 32]> {
        let eval = EvaluationElement::<Ristretto255>::deserialize(evaluation_bytes)
            .map_err(|e| CryptoError::Oprf(format!("invalid eval element: {e}")))?;
        let output = self
            .client
            .finalize(invite_code.as_bytes(), &eval)
            .map_err(|e| CryptoError::Oprf(format!("finalize: {e}")))?;
        let verifier_key = derive_invite_verifier_key(&output);
        Ok(compute_invite_challenge_tag(
            &verifier_key,
            challenge_nonce,
            link1_hash,
            device_id_bytes,
        ))
    }

    /// Step 2 (client, CA-less TLS channel binding): Unblind the server evaluation and bind
    /// the MAC proof directly to the BLAKE3 hash of the server's TLS leaf certificate DER.
    /// Prevents active MITM attackers from forwarding or hijacking an invite registration
    /// even when the client has no pre-shared server CA certificate.
    pub fn finalize_proof_bound(
        self,
        invite_code: &str,
        evaluation_bytes: &[u8],
        challenge_nonce: &[u8],
        link1_hash: &[u8; 32],
        device_id_bytes: &[u8; 32],
        server_cert_hash: &[u8; 32],
    ) -> Result<[u8; 32]> {
        let eval = EvaluationElement::<Ristretto255>::deserialize(evaluation_bytes)
            .map_err(|e| CryptoError::Oprf(format!("invalid eval element: {e}")))?;
        let output = self
            .client
            .finalize(invite_code.as_bytes(), &eval)
            .map_err(|e| CryptoError::Oprf(format!("finalize: {e}")))?;
        let verifier_key = derive_invite_verifier_key(&output);
        Ok(compute_invite_challenge_tag_bound(
            &verifier_key,
            challenge_nonce,
            link1_hash,
            device_id_bytes,
            server_cert_hash,
        ))
    }
}

/// Constant-time verification on the server against a stored verifier key.
pub fn verify_invite_challenge_tag(
    stored_verifier_key: &[u8; 32],
    challenge_nonce: &[u8],
    link1_hash: &[u8; 32],
    device_id_bytes: &[u8; 32],
    provided_tag: &[u8; 32],
) -> bool {
    let expected = compute_invite_challenge_tag(
        stored_verifier_key,
        challenge_nonce,
        link1_hash,
        device_id_bytes,
    );
    expected.ct_eq(provided_tag).into()
}

/// Constant-time verification bound to the server's TLS leaf certificate DER hash.
pub fn verify_invite_challenge_tag_bound(
    stored_verifier_key: &[u8; 32],
    challenge_nonce: &[u8],
    link1_hash: &[u8; 32],
    device_id_bytes: &[u8; 32],
    server_cert_hash: &[u8; 32],
    provided_tag: &[u8; 32],
) -> bool {
    let expected = compute_invite_challenge_tag_bound(
        stored_verifier_key,
        challenge_nonce,
        link1_hash,
        device_id_bytes,
        server_cert_hash,
    );
    expected.ct_eq(provided_tag).into()
}

fn derive_invite_verifier_key(oprf_output: &[u8]) -> [u8; 32] {
    blake3::derive_key("encollab-v1-invite-verifier-key", oprf_output)
}

fn compute_invite_challenge_tag(
    verifier_key: &[u8; 32],
    challenge_nonce: &[u8],
    link1_hash: &[u8; 32],
    device_id_bytes: &[u8; 32],
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new_keyed(verifier_key);
    hasher.update(b"encollab-v1-invite-proof");
    hasher.update(challenge_nonce);
    hasher.update(link1_hash);
    hasher.update(device_id_bytes);
    *hasher.finalize().as_bytes()
}

fn compute_invite_challenge_tag_bound(
    verifier_key: &[u8; 32],
    challenge_nonce: &[u8],
    link1_hash: &[u8; 32],
    device_id_bytes: &[u8; 32],
    server_cert_hash: &[u8; 32],
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new_keyed(verifier_key);
    hasher.update(b"encollab-v1-invite-proof-v2-tls-bound");
    hasher.update(challenge_nonce);
    hasher.update(link1_hash);
    hasher.update(device_id_bytes);
    hasher.update(server_cert_hash);
    *hasher.finalize().as_bytes()
}

/// Generate a high-entropy human-typeable invite code (128 bits formatted as 8x4 Crockford-like groups).
pub fn generate_invite_code() -> String {
    const ALPHABET: &[u8] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ"; // 32 unambiguous chars (5 bits each)
    let mut rand_bytes = [0u8; 26]; // 26 * 5 = 130 bits
    rand_core::RngCore::fill_bytes(&mut OsRng, &mut rand_bytes);
    let mut out = String::with_capacity(32);
    for (i, b) in rand_bytes.iter().enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push('-');
        }
        out.push(ALPHABET[(b & 31) as usize] as char);
    }
    out
}
