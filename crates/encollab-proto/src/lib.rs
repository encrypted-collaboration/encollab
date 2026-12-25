pub mod events;
pub mod links;
pub mod rpc;

pub use events::*;
pub use links::*;
pub use rpc::*;

#[cfg(test)]
mod tests {
    use super::*;
    use encollab_crypto::{DeviceKeypair, SymKey, TeamId, UserId};

    #[test]
    fn test_signed_event_roundtrip_and_tamper_rejection() {
        let uid = UserId::derive_from_bytes(b"alice");
        let tid = TeamId::derive_from_bytes(b"team-alpha");
        let dev = DeviceKeypair::generate().unwrap();
        let ptk = SymKey::random();
        let hlc = HlcTimestamp::now(&dev.device_id(), None);

        let payload = EventPayload::ChatMessage {
            channel_id: "general".into(),
            message_id: "msg-1".into(),
            body_md: "Check out #/me/folder/spec.md and ENG-42".into(),
            reply_to: None,
            calendar_invite: None,
        };

        let ev = SignedEncryptedEvent::create_signed(
            SpaceId::Team(tid),
            1,
            &ptk,
            hlc,
            uid,
            &dev,
            vec![],
            0,
            1,
            &payload,
        )
        .unwrap();

        let dec = ev.verify_and_decrypt(&dev.sign.public, &ptk).unwrap();
        assert_eq!(dec, payload);

        // Tampering ciphertext must fail
        let mut tampered = ev.clone();
        tampered.envelope.ciphertext[0] ^= 0xAA;
        assert!(tampered.verify_and_decrypt(&dev.sign.public, &ptk).is_err());

        // Wrong epoch key must fail
        let other_ptk = SymKey::random();
        assert!(ev.verify_and_decrypt(&dev.sign.public, &other_ptk).is_err());
    }

    #[test]
    fn test_universal_links_and_issue_extraction() {
        let tid = TeamId::derive_from_bytes(b"team-1");
        let link = UniversalLink::TeamFolder {
            team_id: tid,
            path: "docs/my spec.md".into(),
        };
        let href = link.format_href();
        assert_eq!(UniversalLink::parse(&href).unwrap(), link);

        let issue_link = UniversalLink::TeamIssue {
            team_id: tid,
            issue_key: "ENG-123".into(),
        };
        assert_eq!(
            UniversalLink::parse(&issue_link.format_href()).unwrap(),
            issue_link
        );

        let keys = extract_issue_keys(&format!(
            "Fix bug in ENG-42 and see {} plus SEC-9",
            issue_link.format_href()
        ));
        assert_eq!(keys, vec!["ENG-42", "ENG-123", "SEC-9"]);
    }
}
