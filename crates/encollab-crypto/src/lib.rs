pub mod aead;
pub mod error;
pub mod hybrid;
pub mod ids;
pub mod merkle;
pub mod oprf;
pub mod sigchain;
pub mod tls;

pub use aead::{
    aead_decrypt, aead_encrypt, derive_key_from_passphrase, EncryptedEnvelope, SymKey,
    SUITE_VERSION_V1,
};
pub use error::{CryptoError, Result};
pub use hybrid::{
    open_box, seal_box, DeviceKeypair, DevicePublicBundle, DeviceSecretBytes, HybridKemCiphertext,
    HybridKemKeypair, HybridKemPublicKey, HybridSignKeypair, HybridSignPublicKey, HybridSignature,
    PaperKey, SealedBox,
};
pub use ids::{DeviceId, Hash32, TeamId, UserId};
pub use merkle::{
    verify_consistency, verify_inclusion, ConsistencyProof, InclusionProof, MerkleLog, MerkleRoot,
};
pub use oprf::{
    client_blind_invite, generate_invite_code, verify_invite_challenge_tag,
    verify_invite_challenge_tag_bound, BlindedInviteRequest, BlindedInviteResponse,
    InviteOprfClientState, InviteOprfServerKey,
};
pub use sigchain::{
    from_cbor, to_cbor, unwrap_prev_ptk, unwrap_prev_puk, unwrap_ptk_for_member,
    unwrap_puk_for_device, wrap_prev_ptk, wrap_prev_puk, wrap_ptk_for_member, wrap_puk_for_device,
    DeviceKeyBox, MemberKeyBox, PukSecretPayload, ServerRole, SignedTeamLink, SignedUserLink,
    TeamLinkPayload, TeamRole, TeamSigChainBody, UserLinkPayload, UserLinkSigner, UserSigChainBody,
    VerifiedTeamState, VerifiedUserState, DEVICE_PROVISION_COUNTERSIG_DOMAIN,
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn test_bech32m_ids_roundtrip() {
        let uid = UserId::derive_from_bytes(b"user-link-1");
        let encoded = uid.encode();
        assert!(encoded.starts_with("u1"));
        assert!(encoded.len() < 70, "compact URL-safe ID");
        assert_eq!(UserId::decode(&encoded).unwrap(), uid);
        assert!(TeamId::decode(&encoded).is_err(), "wrong HRP must fail");

        let tid = TeamId::derive_from_bytes(b"team-link-1");
        assert!(tid.encode().starts_with("t1"));
        assert_eq!(TeamId::decode(&tid.encode()).unwrap(), tid);
    }

    #[test]
    fn test_pq_hybrid_kem_and_sealed_box() {
        let kp = HybridKemKeypair::generate().unwrap();
        let boxed = seal_box(&kp.public, b"aad-context", b"top secret payload").unwrap();
        let opened = open_box(&kp, b"aad-context", &boxed).unwrap();
        assert_eq!(opened, b"top secret payload");

        // Wrong AAD must fail
        assert!(open_box(&kp, b"wrong-aad", &boxed).is_err());

        // Tampered ciphertext must fail
        let mut tampered = boxed.clone();
        tampered.envelope.ciphertext[0] ^= 0xFF;
        assert!(open_box(&kp, b"aad-context", &tampered).is_err());

        // Wrong recipient must fail
        let other = HybridKemKeypair::generate().unwrap();
        assert!(open_box(&other, b"aad-context", &boxed).is_err());
    }

    #[test]
    fn test_pq_hybrid_signatures_require_both() {
        let kp = HybridSignKeypair::generate().unwrap();
        let sig = kp.sign("test-domain", b"hello world").unwrap();
        kp.public
            .verify("test-domain", b"hello world", &sig)
            .unwrap();

        // Wrong domain fails
        assert!(kp
            .public
            .verify("other-domain", b"hello world", &sig)
            .is_err());

        // Corrupting Ed25519 half alone fails
        let mut bad_ed = sig.clone();
        bad_ed.ed25519_sig[0] ^= 1;
        assert!(kp
            .public
            .verify("test-domain", b"hello world", &bad_ed)
            .is_err());

        // Corrupting ML-DSA-65 half alone fails
        let mut bad_pq = sig.clone();
        bad_pq.ml_dsa_65_sig[10] ^= 1;
        assert!(kp
            .public
            .verify("test-domain", b"hello world", &bad_pq)
            .is_err());
    }

    #[test]
    fn test_paper_key_deterministic_recovery() {
        let pk1 = PaperKey::generate().unwrap();
        let phrase = pk1.phrase();
        assert_eq!(phrase.split_whitespace().count(), 24);
        let pk2 = PaperKey::from_phrase(&phrase).unwrap();
        assert_eq!(pk1.sign.public, pk2.sign.public);
        let sig = pk2.sign.sign("recovery", b"recover").unwrap();
        pk1.sign
            .public
            .verify("recovery", b"recover", &sig)
            .unwrap();
    }

    #[test]
    fn test_oprf_invite_flow_and_replay_resistance() {
        let server_key = InviteOprfServerKey::generate();
        let invite_code = generate_invite_code();
        let verifier = server_key
            .compute_verifier_at_generation(&invite_code)
            .unwrap();

        // Client blinds invite code
        let (client_state, blinded) = client_blind_invite(&invite_code).unwrap();
        // Server evaluates blindly
        let eval = server_key.blind_evaluate(&blinded).unwrap();
        let nonce = [7u8; 32];
        let link1_hash = [1u8; 32];
        let device_id = [2u8; 32];

        let tag = client_state
            .finalize_proof(&invite_code, &eval, &nonce, &link1_hash, &device_id)
            .unwrap();

        assert!(verify_invite_challenge_tag(
            &verifier,
            &nonce,
            &link1_hash,
            &device_id,
            &tag
        ));

        // Replaying with different device_id or link1_hash MUST fail
        let other_device = [9u8; 32];
        assert!(!verify_invite_challenge_tag(
            &verifier,
            &nonce,
            &link1_hash,
            &other_device,
            &tag
        ));

        // Wrong invite code MUST fail
        let (bad_state, bad_blinded) = client_blind_invite("WRONG-CODE").unwrap();
        let bad_eval = server_key.blind_evaluate(&bad_blinded).unwrap();
        let bad_tag = bad_state
            .finalize_proof("WRONG-CODE", &bad_eval, &nonce, &link1_hash, &device_id)
            .unwrap();
        assert!(!verify_invite_challenge_tag(
            &verifier,
            &nonce,
            &link1_hash,
            &device_id,
            &bad_tag
        ));
    }

    #[test]
    fn test_merkle_inclusion_and_consistency_and_tamper_detection() {
        let mut log = MerkleLog::new();
        let mut roots = Vec::new();
        for i in 0..17u64 {
            let entry = format!("sigchain-link-{}", i);
            log.append(entry.as_bytes());
            roots.push(log.root());
        }

        // Verify inclusion for every leaf against latest root
        let latest = log.root();
        for i in 0..17u64 {
            let entry = format!("sigchain-link-{}", i);
            let proof = log.inclusion_proof(i, latest.tree_size).unwrap();
            verify_inclusion(entry.as_bytes(), &proof, &latest.root_hash).unwrap();
            assert!(verify_inclusion(b"tampered-entry", &proof, &latest.root_hash).is_err());
        }

        // Verify consistency across all pairs of historical sizes
        for m in 1..=17u64 {
            for n in m..=17u64 {
                let cproof = log.consistency_proof(m, n).unwrap();
                verify_consistency(&roots[(m - 1) as usize], &roots[(n - 1) as usize], &cproof)
                    .unwrap();
            }
        }

        // Simulate a malicious server that rewrites leaf #2 -> consistency proof must fail!
        let mut forked = MerkleLog::new();
        for i in 0..17u64 {
            let entry = if i == 2 {
                "EVIL-REWRITTEN-LINK".to_string()
            } else {
                format!("sigchain-link-{}", i)
            };
            forked.append(entry.as_bytes());
        }
        let evil_root = forked.root();
        let fake_proof = forked.consistency_proof(5, 17).unwrap();
        assert!(verify_consistency(&roots[4], &evil_root, &fake_proof).is_err());
    }

    #[test]
    fn test_foks_sigchain_team_removal_rotates_ptk_and_blocks_removed_user() {
        // Create Alice (Admin) and Bob (Write)
        let alice_dev = DeviceKeypair::generate().unwrap();
        let alice_paper = PaperKey::generate().unwrap();
        let (alice_puk1, alice_puk1_pub) = PukSecretPayload::generate(1).unwrap();
        let (alice_uid, alice_link1) = SignedUserLink::create_eldest(
            &alice_dev,
            alice_paper.sign.public.clone(),
            alice_puk1_pub.clone(),
            1000,
        )
        .unwrap();
        let alice_state =
            VerifiedUserState::verify_chain(Some(&alice_uid), &[alice_link1]).unwrap();

        let bob_dev = DeviceKeypair::generate().unwrap();
        let bob_paper = PaperKey::generate().unwrap();
        let (bob_puk1, bob_puk1_pub) = PukSecretPayload::generate(1).unwrap();
        let (bob_uid, bob_link1) = SignedUserLink::create_eldest(
            &bob_dev,
            bob_paper.sign.public.clone(),
            bob_puk1_pub.clone(),
            1001,
        )
        .unwrap();
        let bob_state = VerifiedUserState::verify_chain(Some(&bob_uid), &[bob_link1]).unwrap();

        let mut users = BTreeMap::new();
        users.insert(alice_uid, alice_state);
        users.insert(bob_uid, bob_state);

        // Alice creates team (PTK_1)
        let (team_id, ptk_1, team_link1) =
            SignedTeamLink::create_genesis(alice_uid, &alice_dev, 1, &alice_puk1_pub, None, 2000)
                .unwrap();

        // Alice adds Bob as Write (gives Bob PTK_1)
        let bob_box_1 =
            wrap_ptk_for_member(&team_id, bob_uid, 1, &bob_puk1_pub, 1, &ptk_1).unwrap();
        let team_link2 = SignedTeamLink::sign_next(
            TeamSigChainBody {
                seq: 2,
                prev_hash: team_link1.link_hash,
                timestamp_ms: 2001,
                author_user_id: alice_uid,
                author_device_id: alice_dev.device_id(),
                payload: TeamLinkPayload::AddMember {
                    target_user_id: bob_uid,
                    role: TeamRole::Write,
                    key_boxes: vec![bob_box_1],
                },
            },
            &alice_dev,
        )
        .unwrap();

        // Alice removes Bob and rotates to PTK_2
        let ptk_2 = SymKey::random();
        let alice_box_2 =
            wrap_ptk_for_member(&team_id, alice_uid, 1, &alice_puk1_pub, 2, &ptk_2).unwrap();
        let wrapped_ptk1 = wrap_prev_ptk(&team_id, 2, &ptk_2, 1, &ptk_1).unwrap();
        let team_link3 = SignedTeamLink::sign_next(
            TeamSigChainBody {
                seq: 3,
                prev_hash: team_link2.link_hash,
                timestamp_ms: 2002,
                author_user_id: alice_uid,
                author_device_id: alice_dev.device_id(),
                payload: TeamLinkPayload::RemoveMember {
                    target_user_id: bob_uid,
                    new_ptk_gen: 2,
                    key_boxes: vec![alice_box_2],
                    wrapped_prev_ptk: wrapped_ptk1,
                },
            },
            &alice_dev,
        )
        .unwrap();

        let verified_team = VerifiedTeamState::verify_chain(
            Some(&team_id),
            &[team_link1, team_link2, team_link3],
            |uid, did| users.get(uid).and_then(|u| u.device_sign_key(did)),
        )
        .unwrap();

        assert_eq!(verified_team.current_ptk_gen, 2);
        assert!(verified_team.can_user_write_at_epoch(&bob_uid, 1));
        assert!(!verified_team.can_user_write_at_epoch(&bob_uid, 2));
        assert!(verified_team.can_user_write_at_seq(&bob_uid, 2));
        assert!(!verified_team.can_user_write_at_seq(&bob_uid, 3));
        assert!(verified_team.authorize_write_at(&bob_uid, 1, 2));
        assert!(!verified_team.authorize_write_at(&bob_uid, 1, 3));
        assert!(!verified_team.authorize_write_at(&bob_uid, 2, 2));

        // Alice recovers both PTK_1 (via reverse chain) and PTK_2
        let mut alice_puks = BTreeMap::new();
        alice_puks.insert(1, alice_puk1);
        let alice_ring = verified_team
            .recover_ptk_ring(&alice_uid, &alice_puks)
            .unwrap();
        assert_eq!(alice_ring.get(&1).unwrap().as_bytes(), ptk_1.as_bytes());
        assert_eq!(alice_ring.get(&2).unwrap().as_bytes(), ptk_2.as_bytes());

        // Bob ONLY has PTK_1 and CANNOT recover PTK_2!
        let mut bob_puks = BTreeMap::new();
        bob_puks.insert(1, bob_puk1);
        let bob_ring = verified_team.recover_ptk_ring(&bob_uid, &bob_puks).unwrap();
        assert!(bob_ring.contains_key(&1));
        assert!(!bob_ring.contains_key(&2));

        // New message encrypted under PTK_2 cannot be decrypted by Bob
        let new_secret = aead_encrypt(&ptk_2, b"epoch-2-msg", b"post-removal secret").unwrap();
        assert!(aead_decrypt(bob_ring.get(&1).unwrap(), b"epoch-2-msg", &new_secret).is_err());
        assert_eq!(
            aead_decrypt(alice_ring.get(&2).unwrap(), b"epoch-2-msg", &new_secret).unwrap(),
            b"post-removal secret"
        );
    }

    #[test]
    fn test_mtls_pq_cert_identity_roundtrip() {
        let ca = tls::ClusterCa::generate().unwrap();
        let uid = UserId::derive_from_bytes(b"alice");
        let did = DeviceId::derive_from_bytes(b"alice-laptop");
        let issued = ca.issue_device_cert(&uid, &did).unwrap();
        let certs = tls::parse_certs_pem(&issued.cert_pem).unwrap();
        let (parsed_uid, parsed_did) =
            tls::extract_identity_from_cert_der(certs[0].as_ref()).unwrap();
        assert_eq!(parsed_uid, uid);
        assert_eq!(parsed_did, did);

        let (csr_pem, _key_pem) = tls::generate_client_mtls_csr().unwrap();
        let cert_pem = ca.issue_device_cert_from_csr(&uid, &did, &csr_pem).unwrap();
        let csr_certs = tls::parse_certs_pem(&cert_pem).unwrap();
        let (csr_uid, csr_did) =
            tls::extract_identity_from_cert_der(csr_certs[0].as_ref()).unwrap();
        assert_eq!(csr_uid, uid);
        assert_eq!(csr_did, did);
    }
}
