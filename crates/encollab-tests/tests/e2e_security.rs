use std::net::SocketAddr;
use std::path::Path;

use tempfile::TempDir;

use encollab_client::ClientEngine;
use encollab_crypto::{ServerRole, TeamRole};
use encollab_proto::{
    CalendarInviteDetails, EventPayload, HlcTimestamp, IssueScalarField, RsvpStatus,
    SignedEncryptedEvent, SpaceId,
};
use encollab_server::{spawn_server, spawn_server_on, ServerStore};

/// Recursively scan every byte on the server's data directory to guarantee ZERO plaintext leakage.
fn assert_no_plaintext_on_server(server_dir: &Path, sentinels: &[&str]) {
    let mut stack = vec![server_dir.to_path_buf()];
    while let Some(path) = stack.pop() {
        if path.is_dir() {
            for entry in std::fs::read_dir(&path).unwrap() {
                stack.push(entry.unwrap().path());
            }
        } else if path.is_file() {
            let bytes = std::fs::read(&path).unwrap();
            for s in sentinels {
                let needle = s.as_bytes();
                assert!(
                    !bytes.windows(needle.len()).any(|w| w == needle),
                    "ZERO-PLAINTEXT VIOLATION: sentinel {:?} found in server file {:?}",
                    s,
                    path
                );
            }
        }
    }
}

#[tokio::test]
async fn direct_delivery_billing_and_retries() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();

    // Generate OPRF invites (plaintext never stored on server!)
    let (_inv_owner_id, inv_owner_code) =
        store.admin_create_invite(ServerRole::Owner, 1, Some(1))?;
    let (_inv_ord_id, inv_ord_code) =
        store.admin_create_invite(ServerRole::Ordinary, 2, Some(1))?;

    // Verify invite plaintexts are NOT present in server DB immediately after creation!
    assert_no_plaintext_on_server(&server_dir, &[&inv_owner_code, &inv_ord_code]);

    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store.clone()).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    // Register Alice (Owner) and Bob (Ordinary) via OPRF over PQ-hybrid TLS 1.3
    let (alice, alice_paper) = ClientEngine::register_with_invite(
        &tmp.path().join("alice"),
        &server_url,
        &ca_pem,
        &inv_owner_code,
        "AliceDisplayNameSentinel",
        "alice-pass",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    assert_eq!(alice_paper.split_whitespace().count(), 24);
    assert_eq!(alice.server_role(), ServerRole::Owner);

    let (bob, _bob_paper) = ClientEngine::register_with_invite(
        &tmp.path().join("bob"),
        &server_url,
        &ca_pem,
        &inv_ord_code,
        "BobDisplayNameSentinel",
        "bob-pass",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    assert_eq!(bob.server_role(), ServerRole::Ordinary);

    // No team or shared space is needed. Only the sender pays, including file bytes.
    let usage = |users: Vec<encollab_proto::AdminUserSummary>, uid| {
        users.into_iter().find(|u| u.user_id == uid).unwrap().bytes_used
    };
    let before_a = usage(alice.admin_list_users().await?, alice.user_id());
    let before_b = usage(alice.admin_list_users().await?, bob.user_id());
    let data = b"PrivateAttachmentSentinel\0\xff".to_vec();
    let bob_live = encollab_client::RealtimeHandle::connect(bob.clone()).await?;
    let mut alerts = bob.subscribe_ui_events();
    let id = alice.send_direct(bob.user_id(), false, "PrivateChatSentinel".into(),
        "PrivateNameSentinel".into(), Some(data.clone())).await?;
    let alert = tokio::time::timeout(std::time::Duration::from_secs(5), alerts.recv()).await??;
    assert_eq!(alert.kind, "chat_message");
    assert!(alert.payload.unwrap().contains("PrivateChatSentinel"));
    assert_eq!(store.direct_peers(bob.user_id())?, vec![(alice.user_id().encode(),id,id)]);
    assert_eq!(store.direct_peers(alice.user_id())?, vec![(bob.user_id().encode(),id,0)]);
    let query = |peer, attachment| encollab_proto::DirectQuery { peer, profile:false, after:0, attachment };
    let received = bob.read_direct(query(alice.user_id(),None)).await?;
    assert_eq!(received.len(),1);
    assert_eq!(received[0].2.text,"PrivateChatSentinel");
    assert!(received[0].3.is_none());
    assert_eq!(bob.read_direct(query(alice.user_id(),Some(id))).await?[0].3.as_ref(),Some(&data));
    assert_eq!(alice.read_direct(query(bob.user_id(),Some(id))).await?[0].3.as_ref(),Some(&data));
    assert!(bob.read_direct(query(bob.user_id(),Some(id))).await?.is_empty());
    assert!(usage(alice.admin_list_users().await?,alice.user_id()) > before_a + data.len() as u64);
    assert_eq!(usage(alice.admin_list_users().await?,bob.user_id()),before_b);
    for status in ["OldProfileSentinel","NewProfileSentinel"] {
        alice.send_direct(bob.user_id(), true, status.into(), String::new(), None).await?;
    }
    let profiles = bob.read_direct(encollab_proto::DirectQuery {
        profile:true, ..query(alice.user_id(),None)
    }).await?;
    assert_eq!(profiles.len(),1);
    assert_eq!(profiles[0].2.text,"NewProfileSentinel");
    let batch: Vec<(u64, encollab_proto::DirectHistoryRecord)> = bob.transport.post_cbor(
        "/v1/direct/profiles", &vec![alice.user_id(), bob.user_id()]).await?;
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].0, profiles[0].0);
    assert_eq!(batch[0].1.sender, alice.user_id());
    assert_eq!(batch[0].1.recipient, bob.user_id());
    assert_eq!(bob.read_direct(query(alice.user_id(),None)).await?.len(),1);
    assert_no_plaintext_on_server(&server_dir,&["PrivateAttachmentSentinel","PrivateChatSentinel",
        "PrivateNameSentinel","OldProfileSentinel","NewProfileSentinel"]);

    let update = tokio::time::timeout(std::time::Duration::from_secs(5),alerts.recv()).await??;
    assert_eq!(update.kind,"profile_changed");
    assert_eq!(update.space_id,alice.user_id().encode());
    let second = tokio::time::timeout(std::time::Duration::from_secs(5),alerts.recv()).await??;
    assert!(second.payload.unwrap().contains("NewProfileSentinel"));
    let alice_live = encollab_client::RealtimeHandle::connect(alice.clone()).await?;
    let mut alice_alerts = alice.subscribe_ui_events();
    // Both participants have verified the other user's chain. A reaction must
    // cost a single POST, even with the live echo going to the sender too.
    bob.fetch_and_verify_user(&bob.user_id()).await?;
    let a_count = alice.transport.request_count();
    let b_count = bob.transport.request_count();
    use encollab_client::engine::DirectAction;
    bob.send_direct_action(alice.user_id(),false,String::new(),String::new(),None,
        Some(DirectAction::React {target:id,emoji:"👍".into(),added:true})).await?;
    let reaction = tokio::time::timeout(std::time::Duration::from_secs(5),alice_alerts.recv()).await??;
    let echo = tokio::time::timeout(std::time::Duration::from_secs(5),alerts.recv()).await??;
    assert_eq!(reaction.kind, "chat_message");
    assert_eq!(echo.kind, "direct_changed");
    let data = reaction.payload.unwrap();
    assert!(data.contains("Reacted 👍") && data.contains("\"row\""));
    assert!(!data.contains("\"key\""));
    assert_eq!(alice.transport.request_count(), a_count);
    assert_eq!(bob.transport.request_count(), b_count + 1);
    let history = alice.read_direct(query(bob.user_id(),None)).await?;
    assert!(matches!(&history[1].2.action,Some(DirectAction::React {target,added:true,..}) if *target == id));

    let (_, record, _, _) = store.direct_read(bob.user_id(), query(alice.user_id(),None))?.pop().unwrap();
    let retry = encollab_proto::DirectSend {
        record, attachment:None,
        sender_head:bob.fetch_and_verify_user(&bob.user_id()).await?.head_hash,
        recipient_head:bob.fetch_and_verify_user(&alice.user_id()).await?.head_hash,
    };
    let prior_usage = usage(alice.admin_list_users().await?,bob.user_id());
    let receipt: encollab_proto::DirectReceipt = bob.transport.post_cbor("/v1/direct/send",&retry).await?;
    assert_eq!((receipt.previous,receipt.id),(id,history[1].0));
    assert_eq!(usage(alice.admin_list_users().await?,bob.user_id()),prior_usage);

    bob.send_direct_action(alice.user_id(),false,String::new(),String::new(),None,
        Some(DirectAction::React {target:id,emoji:"👍".into(),added:false})).await?;
    let removal = tokio::time::timeout(std::time::Duration::from_secs(5),alice_alerts.recv()).await??;
    assert_eq!(removal.kind, "direct_changed");
    assert!(removal.payload.unwrap().contains("\"added\":false"));
    alice_live.close();
    bob_live.close();

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_full_e2e_collaboration_and_zero_plaintext_server() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();

    // Generate OPRF invites (plaintext never stored on server!)
    let (_inv_owner_id, inv_owner_code) =
        store.admin_create_invite(ServerRole::Owner, 1, Some(1))?;
    let (_inv_ord_id, inv_ord_code) =
        store.admin_create_invite(ServerRole::Ordinary, 2, Some(1))?;

    // Verify invite plaintexts are NOT present in server DB immediately after creation!
    assert_no_plaintext_on_server(&server_dir, &[&inv_owner_code, &inv_ord_code]);

    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store.clone()).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    // Register Alice (Owner) and Bob (Ordinary) via OPRF over PQ-hybrid TLS 1.3
    let (alice, alice_paper) = ClientEngine::register_with_invite(
        &tmp.path().join("alice"),
        &server_url,
        &ca_pem,
        &inv_owner_code,
        "AliceDisplayNameSentinel",
        "alice-pass",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    assert_eq!(alice_paper.split_whitespace().count(), 24);
    assert_eq!(alice.server_role(), ServerRole::Owner);

    let (bob, _bob_paper) = ClientEngine::register_with_invite(
        &tmp.path().join("bob"),
        &server_url,
        &ca_pem,
        &inv_ord_code,
        "BobDisplayNameSentinel",
        "bob-pass",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    assert_eq!(bob.server_role(), ServerRole::Ordinary);

    let token = "a".repeat(64);
    let relay = |who, op: &str, data: &str| store.pairing_relay(who,op,token.clone(),data.into());
    let owner = Some((alice.user_id(),alice.device_id()));
    assert!(relay(None,"create","").is_err());
    relay(owner,"create","")?;
    relay(None,"claim","one")?;
    assert!(relay(None,"claim","two").is_err());
    assert!(relay(Some((bob.user_id(),bob.device_id())),"peek","").is_err());
    assert_eq!(relay(owner,"peek","")?,"one");
    assert!(relay(None,"approve","fake").is_err());
    relay(owner,"approve","sealed")?;
    assert_eq!(relay(None,"receive","")?,"sealed");
    assert!(relay(None,"receive","").is_err());

    // Reusing single-use owner invite MUST fail
    assert!(ClientEngine::register_with_invite(
        &tmp.path().join("eve"),
        &server_url,
        &ca_pem,
        &inv_owner_code,
        "Eve",
        "eve-pass",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await
    .is_err());

    // Owner Admin: list users (IDs, timestamps, bytes only) & promote Bob to Super
    let admin_users = alice.admin_list_users().await?;
    assert_eq!(admin_users.len(), 2);
    // Ordinary user CANNOT call owner admin endpoints
    assert!(bob.admin_list_users().await.is_err());
    alice
        .admin_set_user_role(bob.user_id(), ServerRole::Super)
        .await?;

    // Sealed anonymous contact request Alice -> Bob
    alice
        .send_contact_request(bob.user_id(), "ContactNoteSentinel", false, None)
        .await?;
    let inbox = bob.pull_inbox().await?;
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].display_name, "AliceDisplayNameSentinel");
    assert_eq!(inbox[0].note, "ContactNoteSentinel");

    // Alice creates team & adds Bob as Write
    let team_id = alice
        .create_team("SecretProjectOmega", "Top secret team desc", "OMG")
        .await?;
    alice
        .add_team_member(&team_id, bob.user_id(), TeamRole::Write)
        .await?;

    // Persistent Chat + Calendar Invite embedded in message
    let invite_uid = uuid::Uuid::new_v4().to_string();
    let cal_invite = CalendarInviteDetails {
        invite_uid: invite_uid.clone(),
        title: "ConfidentialMeetingTitle".into(),
        start_ms: 1_800_000_000_000,
        end_ms: 1_800_003_600_000,
        timezone: "UTC".into(),
        rrule: None,
        reminder_minutes: 30,
        location: "Encrypted Room 9".into(),
        description: "Discuss #/me/folder/plan.md".into(),
        organizer_user_id: alice.user_id(),
        source_space_id: SpaceId::Team(team_id),
    };
    alice
        .upsert_calendar_event(
            SpaceId::Team(team_id),
            Some(invite_uid.clone()),
            Some(invite_uid.clone()),
            &cal_invite.title,
            cal_invite.start_ms,
            cal_invite.end_ms,
            &cal_invite.timezone,
            None,
            30,
            &cal_invite.location,
            &cal_invite.description,
        )
        .await?;
    alice
        .send_chat_message(
            SpaceId::Team(team_id),
            "general",
            "TopSecretChatSentinel please review",
            None,
            Some(cal_invite.clone()),
        )
        .await?;

    // Bob syncs team, receives chat + invite, accepts invite -> auto-added to Bob's personal calendar + RSVP sent!
    let (applied, rejected) = bob.sync_space(SpaceId::Team(team_id)).await?;
    let alerts = bob.db.list_security_alerts()?;
    assert!(
        applied >= 4,
        "expected >=4 applied, got applied={} rejected={} alerts={:?}",
        applied,
        rejected,
        alerts
    );
    assert_eq!(rejected, 0);
    let bob_msgs = bob
        .db
        .list_messages(&SpaceId::Team(team_id), "general", 50)?;
    assert_eq!(bob_msgs.len(), 1);
    assert!(bob_msgs[0].body_md.contains("TopSecretChatSentinel"));
    bob.respond_to_calendar_invite(&cal_invite, RsvpStatus::Accepted, true)
        .await?;

    // Merged calendar on Bob shows BOTH team event and accepted personal copy
    let merged = bob.db.list_merged_calendar_events(&[])?;
    assert!(merged
        .iter()
        .any(|e| e.space_id == bob.user_id().encode() && e.title == "ConfidentialMeetingTitle"));
    assert!(merged
        .iter()
        .any(|e| e.space_id == team_id.encode() && e.title == "ConfidentialMeetingTitle"));

    // Task Tracker: Create issue + simultaneous concurrent edits (LWW fields + CRDT description + FTS5 search)
    let (issue_id, issue_key) = alice
        .create_issue(
            team_id,
            "LaunchRocketIssue",
            "Backlog",
            "High",
            Some(bob.user_id()),
            "Initial spec.",
            vec!["backend".into()],
            vec![("sprint".into(), "Q4".into())],
        )
        .await?;
    assert_eq!(issue_key, "OMG-1");
    bob.sync_space(SpaceId::Team(team_id)).await?;

    // Concurrent edits BEFORE syncing with each other:
    // Alice sets status="In Progress" + appends CRDT text; Bob adds tag="urgent" + appends CRDT text!
    alice
        .update_issue_field(
            team_id,
            &issue_id,
            IssueScalarField::Status("In Progress".into()),
        )
        .await?;
    alice
        .edit_issue_description_crdt(team_id, &issue_id, 13, " [AliceNote]")
        .await?;
    bob.set_issue_tag(team_id, &issue_id, "urgent", true)
        .await?;
    bob.edit_issue_description_crdt(team_id, &issue_id, 13, " [BobNote]")
        .await?;

    // Both sync -> BOTH clients MUST converge to identical state with both CRDT edits preserved!
    alice.sync_space(SpaceId::Team(team_id)).await?;
    bob.sync_space(SpaceId::Team(team_id)).await?;

    let a_issue = alice.db.list_issues(&SpaceId::Team(team_id))?.remove(0);
    let b_issue = bob.db.list_issues(&SpaceId::Team(team_id))?.remove(0);
    assert_eq!(a_issue.status, "In Progress");
    assert_eq!(b_issue.status, "In Progress");
    assert_eq!(a_issue.tags, vec!["backend", "urgent"]);
    assert_eq!(b_issue.tags, vec!["backend", "urgent"]);
    assert_eq!(a_issue.description_md, b_issue.description_md);
    assert!(a_issue.description_md.contains("[AliceNote]"));
    assert!(a_issue.description_md.contains("[BobNote]"));

    // FTS5 full-text search across title, description, tags, custom fields
    let hits = bob
        .db
        .search_issues(&SpaceId::Team(team_id), "LaunchRocketIssue")?;
    assert_eq!(hits.len(), 1);
    let tag_hits = bob.db.search_issues(&SpaceId::Team(team_id), "urgent")?;
    assert_eq!(tag_hits.len(), 1);

    // Chunked Encrypted Files + Live Markdown CRDT Doc + Conflict-Copy Handling
    let v1 = alice
        .upload_file(
            SpaceId::Team(team_id),
            "docs/secret.txt",
            "text/plain",
            b"SuperSecretFileBody",
            None,
            false,
        )
        .await?;
    bob.sync_space(SpaceId::Team(team_id)).await?;
    let (mime, downloaded) = bob
        .download_file(SpaceId::Team(team_id), "docs/secret.txt")
        .await?;
    assert_eq!(mime, "text/plain");
    assert_eq!(downloaded, b"SuperSecretFileBody");

    // Concurrent binary file save without matching parent -> conflict copy preserved!
    alice
        .upload_file(
            SpaceId::Team(team_id),
            "docs/secret.txt",
            "text/plain",
            b"AliceV2",
            Some(v1.clone()),
            false,
        )
        .await?;
    bob.upload_file(
        SpaceId::Team(team_id),
        "docs/secret.txt",
        "text/plain",
        b"BobConflictingV2",
        Some(v1),
        false,
    )
    .await?;
    alice.sync_space(SpaceId::Team(team_id)).await?;
    let files = alice.db.list_files(&SpaceId::Team(team_id))?;
    assert!(files.iter().any(|f| f.path == "docs/secret.txt"));
    assert!(files.iter().any(|f| f.path.contains(".conflict-")));

    // Live Markdown CRDT Doc
    alice
        .upload_file(
            SpaceId::Team(team_id),
            "docs/live.md",
            "text/markdown",
            b"# SecretMarkdownCRDT\n",
            None,
            true,
        )
        .await?;
    bob.sync_space(SpaceId::Team(team_id)).await?;
    bob.edit_live_doc(SpaceId::Team(team_id), "docs/live.md", 21, 0, "Bob line!\n")
        .await?;
    alice.sync_space(SpaceId::Team(team_id)).await?;
    let (_, md_rendered) = alice
        .db
        .get_live_doc(&SpaceId::Team(team_id), "docs/live.md")?
        .unwrap();
    assert!(md_rendered.contains("SecretMarkdownCRDT"));
    assert!(md_rendered.contains("Bob line!"));

    let space = SpaceId::Team(team_id);
    assert_eq!(alice.download_file(space, "docs/live.md").await?.1, md_rendered.as_bytes());
    for (path, live, text) in [
        ("docs/plain.md", false, "# Updated 🦀\n"),
        ("docs/rich.rdoc", true, "<p>café 🌕</p>"),
    ] {
        let version = alice.upload_file(space, path, "text/plain", b"old", None, live).await?;
        bob.sync_space(space).await?;
        for content in [text, ""] {
            bob.replace_live_doc_crdt(space, path, content).await?;
            alice.sync_space(space).await?;
            let entry = alice.db.list_files(&space)?.into_iter().find(|f| f.path == path).unwrap();
            assert_eq!(entry.total_size, content.len() as u64);
            let (mime, bytes) = alice.download_file(space, path).await?;
            assert_eq!(mime, "text/plain");
            assert_eq!(bytes, content.as_bytes());
        }
        alice.upload_file(space, path, "text/plain", b"replacement", Some(version), false).await?;
        assert_eq!(alice.download_file(space, path).await?.1, b"replacement");
    }

    // Encrypted Git Repo + Pack Push + CAS Conflict + Commit->Issue Link Indexing
    alice
        .create_git_repo(team_id, "SecretRepoName", "Encrypted core repo")
        .await?;
    let cas1 = alice
        .push_encrypted_git_pack(
            team_id,
            "SecretRepoName",
            "refs/heads/main",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            b"PACK_BYTES_SENTINEL_V1",
            &["Implement feature for OMG-1".into()],
            0,
        )
        .await?;
    assert!(cas1.accepted);
    // Stale CAS expected_version=0 MUST be rejected!
    let cas_conflict = bob
        .push_encrypted_git_pack(
            team_id,
            "SecretRepoName",
            "refs/heads/main",
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            b"CONFLICT_PACK",
            &[],
            0,
        )
        .await?;
    assert!(!cas_conflict.accepted);

    // Bob fetches, verifies signature, decrypts git ref & pack
    let refs = bob.fetch_decrypted_git_refs(team_id).await?;
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].1.repo_name, "SecretRepoName");
    let dec_pack = bob
        .fetch_decrypted_git_pack(
            team_id,
            refs[0].0.epoch,
            &refs[0].1.target_oid,
            &refs[0].1.pack_blobs[0],
        )
        .await?;
    assert_eq!(dec_pack, b"PACK_BYTES_SENTINEL_V1");
    bob.sync_space(SpaceId::Team(team_id)).await?;
    let git_links = bob
        .db
        .list_git_links_for_issue(&SpaceId::Team(team_id), "OMG-1")?;
    assert_eq!(git_links.len(), 1);

    // CRITICAL THREAT MODEL AUDIT: Zero plaintext anywhere in server storage!
    running.shutdown();
    assert_no_plaintext_on_server(
        &server_dir,
        &[
            &inv_owner_code,
            &inv_ord_code,
            "AliceDisplayNameSentinel",
            "BobDisplayNameSentinel",
            "ContactNoteSentinel",
            "SecretProjectOmega",
            "TopSecretChatSentinel",
            "ConfidentialMeetingTitle",
            "LaunchRocketIssue",
            "SuperSecretFileBody",
            "SecretMarkdownCRDT",
            "SecretRepoName",
            "PACK_BYTES_SENTINEL_V1",
        ],
    );

    Ok(())
}

#[tokio::test]
async fn test_post_removal_confidentiality_and_byzantine_view_only_rejection() -> anyhow::Result<()>
{
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv_owner) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let (_, inv_users) = store.admin_create_invite(ServerRole::Ordinary, 2, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store.clone()).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("alice"),
        &server_url,
        &ca_pem,
        &inv_owner,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (bob, _) = ClientEngine::register_with_invite(
        &tmp.path().join("bob"),
        &server_url,
        &ca_pem,
        &inv_users,
        "Bob",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (carol, _) = ClientEngine::register_with_invite(
        &tmp.path().join("carol"),
        &server_url,
        &ca_pem,
        &inv_users,
        "Carol",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;

    let team_id = alice.create_team("SecurityTeam", "", "SEC").await?;
    alice
        .add_team_member(&team_id, bob.user_id(), TeamRole::Write)
        .await?;
    alice
        .add_team_member(&team_id, carol.user_id(), TeamRole::ViewOnly)
        .await?;

    // 1. Carol (ViewOnly) CANNOT write via server API
    carol.sync_space(SpaceId::Team(team_id)).await?;
    assert!(carol
        .send_chat_message(
            SpaceId::Team(team_id),
            "general",
            "Unauthorized write",
            None,
            None
        )
        .await
        .is_err());

    // 2. Even if a BYZANTINE/MALICIOUS SERVER bypasses server ACLs and feeds Alice a valid
    //    signed event authored by Carol (ViewOnly), Alice MUST cryptographically reject it!
    let (epoch1, ptk1) = carol.get_space_current_key(SpaceId::Team(team_id)).await?;
    let (carol_team, _) = carol.refresh_team(&team_id).await?;
    let forged_by_view_only = SignedEncryptedEvent::create_signed(
        SpaceId::Team(team_id),
        epoch1,
        &ptk1,
        HlcTimestamp::now(&carol.device_id(), None),
        carol.user_id(),
        &carol.device,
        vec![],
        carol_team.head_seq,
        1,
        &EventPayload::ChatMessage {
            channel_id: "general".into(),
            message_id: "evil-1".into(),
            body_md: "Sneaky view-only injection".into(),
            reply_to: None,
            calendar_invite: None,
        },
    )?;
    assert!(alice
        .verify_and_apply_event(&forged_by_view_only)
        .await
        .is_err());

    // 3. Epoch 1 secret readable by Bob BEFORE removal
    alice
        .send_chat_message(
            SpaceId::Team(team_id),
            "general",
            "BeforeKickSecret",
            None,
            None,
        )
        .await?;
    bob.sync_space(SpaceId::Team(team_id)).await?;
    assert!(bob
        .db
        .list_messages(&SpaceId::Team(team_id), "general", 50)?
        .iter()
        .any(|m| m.body_md == "BeforeKickSecret"));

    // 4. Alice removes Bob -> rotates PTK_1 -> PTK_2!
    let new_epoch = alice.remove_team_member(&team_id, bob.user_id()).await?;
    assert_eq!(new_epoch, 2);

    // Carol has no realtime connection here. Concurrent Git reads must catch
    // up to the new team head even when no refs have been pushed yet.
    let (first, second) = tokio::join!(
        carol.fetch_decrypted_git_refs(team_id),
        carol.fetch_decrypted_git_refs(team_id)
    );
    assert!(first?.is_empty() && second?.is_empty());
    assert_eq!(carol.get_space_current_key(SpaceId::Team(team_id)).await?.0, new_epoch);
    assert!(bob.fetch_decrypted_git_refs(team_id).await.is_err());

    // Bob is immediately blocked by server from fetching new events
    assert!(bob.sync_space(SpaceId::Team(team_id)).await.is_err());

    // Alice writes Epoch-2 message
    alice
        .send_chat_message(
            SpaceId::Team(team_id),
            "general",
            "PostRemovalTopSecret",
            None,
            None,
        )
        .await?;

    // 5. Simulate FULL SERVER COMPROMISE: hand Bob the raw epoch-2 ciphertext event directly!
    let (raw_events, _, _) =
        store.fetch_events(&alice.user_id(), &SpaceId::Team(team_id), 0, 100)?;
    let epoch2_ev = raw_events
        .iter()
        .find(|e| e.header.epoch == 2)
        .expect("epoch 2 event must exist");

    // Bob tries decrypting epoch-2 event with his cached PTK_1 -> MUST FAIL!
    let alice_state = alice.fetch_and_verify_user(&alice.user_id()).await?;
    let alice_pk = alice_state.device_sign_key(&alice.device_id()).unwrap();
    assert!(epoch2_ev.verify_and_decrypt(alice_pk, &ptk1).is_err());

    // Carol (remaining ViewOnly member) CAN decrypt Epoch-2 message!
    carol.sync_space(SpaceId::Team(team_id)).await?;
    assert!(carol
        .db
        .list_messages(&SpaceId::Team(team_id), "general", 50)?
        .iter()
        .any(|m| m.body_md == "PostRemovalTopSecret"));

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_multi_device_provisioning_and_revocation() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice_dev1, _) = ClientEngine::register_with_invite(
        &tmp.path().join("alice_dev1"),
        &server_url,
        &ca_pem,
        &inv,
        "Alice",
        "pass1",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let team_id = alice_dev1.create_team("MultiDevTeam", "", "MD").await?;

    // Provision Device 2 onto Alice's SigChain
    let alice_dev2 = alice_dev1
        .provision_new_device(&tmp.path().join("alice_dev2"), "pass2", "http://127.0.0.1:8080/".to_string())
        .await?;
    assert_eq!(alice_dev1.user_id(), alice_dev2.user_id());
    assert_ne!(alice_dev1.device_id(), alice_dev2.device_id());

    // Device 2 can sync & post signed messages
    alice_dev2.sync_space(SpaceId::Team(team_id)).await?;
    alice_dev2
        .send_chat_message(
            SpaceId::Team(team_id),
            "general",
            "Hello from Device 2!",
            None,
            None,
        )
        .await?;
    alice_dev1.sync_space(SpaceId::Team(team_id)).await?;
    assert!(alice_dev1
        .db
        .list_messages(&SpaceId::Team(team_id), "general", 50)?
        .iter()
        .any(|m| m.body_md == "Hello from Device 2!"));

    let invite = alice_dev1.admin_create_invite(ServerRole::Ordinary, 1, None).await?.invite_code;
    let (bob, _) = ClientEngine::register_with_invite(
        &tmp.path().join("bob"), &server_url, &ca_pem, &invite, "Bob", "pass",
        "http://127.0.0.1:8080/".into()).await?;
    bob.send_direct(alice_dev1.user_id(),false,"before".into(),String::new(),None).await?;

    // Revoke Device 2 -> PUK rotates 1 -> 2, server rejects Device 2 mTLS immediately!
    let new_puk_gen = alice_dev1.revoke_device(alice_dev2.device_id()).await?;
    assert_eq!(new_puk_gen, 2);
    assert!(alice_dev2.list_my_teams().await.is_err());
    // A cached recipient head is now stale. Refresh and re-seal once; only
    // the accepted attempt should appear in the conversation.
    bob.send_direct(alice_dev1.user_id(),false,"after".into(),String::new(),None).await?;
    let history = alice_dev1.read_direct(encollab_proto::DirectQuery {
        peer:bob.user_id(),profile:false,after:0,attachment:None
    }).await?;
    assert_eq!(history.len(),2);
    assert_eq!(history[1].2.text,"after");

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_git_smart_http_bridge_real_git_push_and_clone() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv_owner) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let (_, inv_bob) = store.admin_create_invite(ServerRole::Ordinary, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store.clone()).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("alice"),
        &server_url,
        &ca_pem,
        &inv_owner,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (bob, _) = ClientEngine::register_with_invite(
        &tmp.path().join("bob"),
        &server_url,
        &ca_pem,
        &inv_bob,
        "Bob",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;

    let team_id = alice.create_team("GitTeam", "", "GIT").await?;
    alice
        .add_team_member(&team_id, bob.user_id(), TeamRole::Write)
        .await?;
    alice
        .create_git_repo(team_id, "top-secret-repo", "")
        .await?;

    // Start Alice's and Bob's local Web UI + Git Smart HTTP bridges on ephemeral localhost ports
    let alice_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let alice_http_addr = alice_listener.local_addr()?;
    let alice_app = encollab_client::build_web_ui_router(alice.clone());
    let alice_srv = tokio::spawn(async move {
        let _ = axum::serve(alice_listener, alice_app).await;
    });

    let bob_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let bob_http_addr = bob_listener.local_addr()?;
    let bob_app = encollab_client::build_web_ui_router(bob.clone());
    let bob_srv = tokio::spawn(async move {
        let _ = axum::serve(bob_listener, bob_app).await;
    });

    async fn run_git(dir: &Path, args: &[&str]) -> anyhow::Result<()> {
        let out = tokio::process::Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .await?;
        if !out.status.success() {
            anyhow::bail!(
                "git {:?} failed:\nstdout: {}\nstderr: {}",
                args,
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        Ok(())
    }

    // Alice creates a real git repository, commits a secret file, and pushes via standard `git push`!
    let work_alice = tmp.path().join("work_alice");
    std::fs::create_dir_all(&work_alice)?;
    run_git(&work_alice, &["init", "-b", "main"]).await?;
    run_git(&work_alice, &["config", "user.name", "anon-alice"]).await?;
    run_git(
        &work_alice,
        &["config", "user.email", "anon@encollab.invalid"],
    )
    .await?;
    std::fs::write(
        work_alice.join("secret.rs"),
        "fn main() { println!(\"GitSentinelCode99\"); }\n",
    )?;
    run_git(&work_alice, &["add", "secret.rs"]).await?;
    run_git(
        &work_alice,
        &["commit", "-m", "Initial commit fixing GIT-42"],
    )
    .await?;

    let alice_remote = format!(
        "http://{}/git/{}/top-secret-repo.git",
        alice_http_addr,
        team_id.encode()
    );
    run_git(&work_alice, &["remote", "add", "origin", &alice_remote]).await?;
    run_git(&work_alice, &["push", "-u", "origin", "main"]).await?;

    // Push a second commit with a nested subdirectory to test multi-pack hydration & tree browsing!
    std::fs::create_dir_all(work_alice.join("src"))?;
    std::fs::write(
        work_alice.join("src/nested.rs"),
        "pub fn answer() -> u32 { 42 }\n",
    )?;
    run_git(&work_alice, &["add", "src/nested.rs"]).await?;
    run_git(&work_alice, &["commit", "-m", "Add nested src module"]).await?;
    run_git(&work_alice, &["push", "origin", "main"]).await?;

    // Verify Web UI tree/blob/commit/diff browsing on Bob's client!
    let root_tree =
        encollab_client::git_http::browse_tree(&bob, team_id, "top-secret-repo", "HEAD", None)
            .await?;
    assert!(root_tree
        .iter()
        .any(|e| e.name == "secret.rs" && e.kind == "blob"));
    assert!(root_tree
        .iter()
        .any(|e| e.name == "src" && e.kind == "tree"));
    let sub_tree = encollab_client::git_http::browse_tree(
        &bob,
        team_id,
        "top-secret-repo",
        "HEAD",
        Some("src"),
    )
    .await?;
    assert!(sub_tree
        .iter()
        .any(|e| e.name == "nested.rs" && e.kind == "blob"));
    let blob_txt = encollab_client::git_http::browse_blob(
        &bob,
        team_id,
        "top-secret-repo",
        "HEAD",
        "src/nested.rs",
    )
    .await?;
    assert!(blob_txt.contains("pub fn answer()"));
    let commits =
        encollab_client::git_http::browse_commits(&bob, team_id, "top-secret-repo", None).await?;
    assert_eq!(commits.len(), 2);
    let diff =
        encollab_client::git_http::browse_diff(&bob, team_id, "top-secret-repo", &commits[0].oid)
            .await?;
    assert!(diff.contains("pub fn answer()"));

    // Bob clones via standard `git clone` against Bob's local Git Smart HTTP bridge!
    let work_bob = tmp.path().join("work_bob");
    let bob_remote = format!(
        "http://{}/git/{}/top-secret-repo.git",
        bob_http_addr,
        team_id.encode()
    );
    run_git(
        tmp.path(),
        &["clone", &bob_remote, work_bob.to_str().unwrap()],
    )
    .await?;

    let cloned_content = std::fs::read_to_string(work_bob.join("secret.rs"))?;
    assert!(cloned_content.contains("GitSentinelCode99"));

    let team = team_id.encode();
    let heads = alice.fetch_decrypted_git_refs(team_id).await?;
    assert_eq!(heads[0].1.pack_blobs.len(), 2);
    let db = rusqlite::Connection::open(server_dir.join("server.sqlite"))?;
    let usage = || {
        db.query_row(
            "SELECT bytes_used FROM teams WHERE team_id=?",
            [&team],
            |r| r.get::<_, u64>(0),
        )
    };
    let before = usage()?;
    store.set_storage_quota(&team, before)?;
    let bytes = b"abc";
    let hash = encollab_crypto::Hash32::from_hex(
        "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85",
    )?;
    let space = SpaceId::Team(team_id);
    assert!(store
        .put_blob(&alice.user_id(), &space, &hash, bytes)
        .is_err());
    assert!(store.get_blob(&bob.user_id(), &space, &hash).is_err());
    assert_eq!(usage()?, before);
    store.set_storage_quota(&team, 0)?;
    store.put_blob(&alice.user_id(), &space, &hash, bytes)?;
    for i in 3..=17 {
        run_git(
            &work_alice,
            &["commit", "--allow-empty", "-m", &format!("commit {i}")],
        )
        .await?;
        run_git(&work_alice, &["push", "origin", "main"]).await?;
    }
    let heads = alice.fetch_decrypted_git_refs(team_id).await?;
    assert_eq!(heads[0].1.pack_blobs.len(), 1);
    assert_eq!(store.cleanup_packs(false)?["eligible_packs"], 0);
    db.execute(
        "UPDATE managed_packs SET retired=0 WHERE retired IS NOT NULL",
        [],
    )?;
    let preview = store.cleanup_packs(false)?;
    assert_eq!(preview["eligible_packs"], 16);
    let before = usage()?;
    let report = store.storage_report()?;
    assert!(report["managed_git_bytes"].as_u64().unwrap() > 0);
    assert_eq!(store.cleanup_packs(true)?["eligible_packs"], 16);
    assert_eq!(
        usage()? + preview["logical_bytes"].as_u64().unwrap(),
        before
    );
    assert_eq!(store.cleanup_packs(true)?["eligible_packs"], 0);
    assert_eq!(store.get_blob(&bob.user_id(), &space, &hash)?, bytes);
    bob.sync_space(space).await?;
    let repo_action = |op: &str| {
        format!(r#"{{"op":"{op}","kind":"git","space":"{team}","name":"top-secret-repo"}}"#)
    };
    assert!(storage_action(&bob, &repo_action("pin")).await?);
    assert!(!storage_action(&bob, &repo_action("clear")).await?);
    assert!(storage_action(&bob, &repo_action("rebuild")).await?);
    assert!(storage_action(&bob, &repo_action("unpin")).await?);
    assert!(storage_action(&bob, &repo_action("clear")).await?);
    let action = encollab_proto::StorageAdmin::Report;
    alice
        .transport
        .post_cbor_empty("/v1/admin/storage", &action)
        .await?;
    assert!(bob
        .transport
        .post_cbor_empty("/v1/admin/storage", &action)
        .await
        .is_err());
    run_git(tmp.path(), &["clone", &bob_remote, "after-gc"]).await?;
    let fresh = tmp.path().join("after-gc");
    run_git(&fresh, &["fsck", "--full"]).await?;
    run_git(&fresh, &["rev-parse", "--verify", "HEAD~16"]).await?;
    assert!(fresh.join("src/nested.rs").is_file());

    // Verify zero plaintext code, commit message, or repo name leaked to server disk!
    alice_srv.abort();
    bob_srv.abort();
    running.shutdown();
    assert_no_plaintext_on_server(
        &server_dir,
        &[
            "top-secret-repo",
            "GitSentinelCode99",
            "Initial commit fixing GIT-42",
        ],
    );

    Ok(())
}

#[tokio::test]
async fn test_realtime_ws_event_push_and_ephemeral_chat_eviction() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv_owner) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let (_, inv_bob) = store.admin_create_invite(ServerRole::Ordinary, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("alice"),
        &server_url,
        &ca_pem,
        &inv_owner,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (bob, _) = ClientEngine::register_with_invite(
        &tmp.path().join("bob"),
        &server_url,
        &ca_pem,
        &inv_bob,
        "Bob",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;

    let team_id = alice.create_team("RealtimeTeam", "", "RT").await?;
    alice
        .add_team_member(&team_id, bob.user_id(), TeamRole::Write)
        .await?;
    alice
        .upload_file(
            SpaceId::Team(team_id),
            "cached.bin",
            "application/octet-stream",
            b"Previously downloaded file",
            None,
            false,
        )
        .await?;
    bob.sync_space(SpaceId::Team(team_id)).await?;
    assert_eq!(
        bob.download_file(SpaceId::Team(team_id), "cached.bin")
            .await?
            .1,
        b"Previously downloaded file"
    );

    // Both connect live PQ-hybrid mTLS WebSockets
    let rt_alice = encollab_client::RealtimeHandle::connect(alice.clone()).await?;
    let rt_bob = encollab_client::RealtimeHandle::connect(bob.clone()).await?;

    rt_alice.subscribe_space(SpaceId::Team(team_id));
    rt_bob.subscribe_space(SpaceId::Team(team_id));
    rt_alice
        .join_ephemeral_room(&alice, team_id, "war-room")
        .await?;
    rt_bob
        .join_ephemeral_room(&bob, team_id, "war-room")
        .await?;
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;

    // 1. Live persistent chat push (Bob receives WITHOUT polling sync_space!)
    alice
        .send_chat_message(
            SpaceId::Team(team_id),
            "general",
            "LivePushSentinel777",
            None,
            None,
        )
        .await?;

    let mut got_live = false;
    for _ in 0..30 {
        if bob
            .db
            .list_messages(&SpaceId::Team(team_id), "general", 50)?
            .iter()
            .any(|m| m.body_md == "LivePushSentinel777")
        {
            got_live = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        got_live,
        "Bob should receive persistent chat message live via mTLS WebSocket"
    );

    // 2. RAM-only Ephemeral Chat broadcast (NEVER stored on server OR client SQLite!)
    rt_alice
        .send_ephemeral_message(&alice, team_id, "war-room", "NeverStoredEphemeralSecret888")
        .await?;

    let mut got_eph = false;
    for _ in 0..30 {
        if bob
            .list_ephemeral_in_ram(team_id, "war-room")
            .iter()
            .any(|m| m.body == "NeverStoredEphemeralSecret888")
        {
            got_eph = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        got_eph,
        "Bob should receive decrypted ephemeral message live in RAM"
    );

    // 3. Removing Bob immediately evicts his live WebSocket & wipes his ephemeral room RAM!
    alice.remove_team_member(&team_id, bob.user_id()).await?;
    let mut evicted = false;
    for _ in 0..30 {
        if rt_bob.was_team_revoked(&team_id) {
            evicted = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        evicted,
        "Bob's live WebSocket must receive immediate TeamAccessRevoked"
    );
    assert!(
        bob.list_ephemeral_in_ram(team_id, "war-room").is_empty(),
        "Bob's ephemeral RAM buffer must be wiped upon revocation"
    );

    assert!(
        bob.download_file(SpaceId::Team(team_id), "cached.bin")
            .await
            .is_err(),
        "live revocation must evict the team's cached file chunks"
    );
    assert!(!tmp
        .path()
        .join("bob")
        .join("file-chunk-cache")
        .join(team_id.encode())
        .exists());

    rt_alice.close();
    rt_bob.close();
    running.shutdown();

    // Ephemeral message must NEVER exist on server disk OR either client's disk!
    assert_no_plaintext_on_server(
        &server_dir,
        &["NeverStoredEphemeralSecret888", "LivePushSentinel777"],
    );
    assert_no_plaintext_on_server(
        &tmp.path().join("alice"),
        &["NeverStoredEphemeralSecret888"],
    );
    assert_no_plaintext_on_server(&tmp.path().join("bob"), &["NeverStoredEphemeralSecret888"]);

    Ok(())
}

#[tokio::test]
async fn test_web_ui_xss_sandbox_headers_on_uploaded_html_svg() -> anyhow::Result<()> {
    use axum::body::Body;
    use axum::http::{header, Request, StatusCode};
    use tower::ServiceExt;

    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("alice"),
        &server_url,
        &ca_pem,
        &inv,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let team_id = alice.create_team("WebSecTeam", "", "WS").await?;
    alice
        .upload_file(
            SpaceId::Team(team_id),
            "evil.svg",
            "image/svg+xml",
            b"<svg onload=alert(1)></svg>",
            None,
            false,
        )
        .await?;

    alice
        .upload_file(
            SpaceId::Team(team_id),
            "spec.pdf",
            "application/pdf",
            b"%PDF-1.4\n",
            None,
            false,
        )
        .await?;

    alice
        .upload_file(
            SpaceId::Team(team_id),
            "clip.mp4",
            "video/mp4",
            b"fake-mp4-bytes-for-preview",
            None,
            false,
        )
        .await?;

    let app = encollab_client::build_web_ui_router(alice);
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/spaces/{}/file_raw?path=evil.svg",
                    team_id.encode()
                ))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(resp.status(), StatusCode::OK);
    // SVG MUST NOT be served inline as image/svg+xml; must force attachment + sandbox CSP + nosniff!
    assert_eq!(
        resp.headers().get(header::CONTENT_TYPE).unwrap(),
        "application/octet-stream"
    );
    assert_eq!(
        resp.headers().get(header::CONTENT_DISPOSITION).unwrap(),
        "attachment"
    );
    assert_eq!(
        resp.headers().get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
        "nosniff"
    );
    assert_eq!(
        resp.headers().get(header::CONTENT_SECURITY_POLICY).unwrap(),
        "sandbox; default-src 'none'"
    );

    // PDF files serve inline with application/pdf + nosniff
    let pdf_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/spaces/{}/file_raw?path=spec.pdf",
                    team_id.encode()
                ))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(pdf_resp.status(), StatusCode::OK);
    assert_eq!(
        pdf_resp.headers().get(header::CONTENT_TYPE).unwrap(),
        "application/pdf"
    );
    assert_eq!(
        pdf_resp.headers().get(header::CONTENT_DISPOSITION).unwrap(),
        "inline"
    );
    assert_eq!(
        pdf_resp
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .unwrap(),
        "nosniff"
    );
    assert_eq!(
        pdf_resp
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .unwrap(),
        "frame-ancestors 'self'"
    );

    // Video files serve inline so the files UI can play them in place.
    let video_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/spaces/{}/file_raw?path=clip.mp4",
                    team_id.encode()
                ))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(video_resp.status(), StatusCode::OK);
    assert_eq!(
        video_resp.headers().get(header::CONTENT_TYPE).unwrap(),
        "video/mp4"
    );
    assert_eq!(
        video_resp
            .headers()
            .get(header::CONTENT_DISPOSITION)
            .unwrap(),
        "inline"
    );
    assert_eq!(
        video_resp
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .unwrap(),
        "nosniff"
    );
    assert_eq!(
        video_resp.headers().get(header::ACCEPT_RANGES).unwrap(),
        "bytes"
    );

    let range_resp = app
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/spaces/{}/file_raw?path=clip.mp4",
                    team_id.encode()
                ))
                .header(header::RANGE, "bytes=0-3")
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(range_resp.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        range_resp.headers().get(header::CONTENT_RANGE).unwrap(),
        "bytes 0-3/26"
    );
    let range_bytes = axum::body::to_bytes(range_resp.into_body(), 16).await?;
    assert_eq!(range_bytes.as_ref(), b"fake");

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_merkle_rollback_and_equivocation_detection() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("alice"),
        &server_url,
        &ca_pem,
        &inv,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let _tid = alice.create_team("AuditTeam", "", "AUD").await?;
    let real_root = alice.pinned_merkle_root().unwrap();
    assert!(real_root.tree_size >= 2);

    // 1. Simulate a Byzantine server rolling back tree_size -> client MUST reject & log SecurityAlert!
    let rolled_back = encollab_crypto::MerkleRoot {
        tree_size: real_root.tree_size - 1,
        root_hash: real_root.root_hash,
    };
    assert!(alice.verify_merkle_consistency(&rolled_back).await.is_err());

    // 2. Simulate a Byzantine server equivocating (different root_hash at same tree_size)!
    let mut bad_hash = *real_root.root_hash.as_bytes();
    bad_hash[0] ^= 0xFF;
    let equivocated = encollab_crypto::MerkleRoot {
        tree_size: real_root.tree_size,
        root_hash: encollab_crypto::Hash32::from_bytes(bad_hash),
    };
    assert!(alice.verify_merkle_consistency(&equivocated).await.is_err());

    let alerts = alice.db.list_security_alerts()?;
    assert!(alerts.iter().any(|a| a.message.contains("ROLLBACK")));
    assert!(alerts.iter().any(|a| a.message.contains("EQUIVOCATION")));

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_snapshot_compaction_and_fast_joiner_restore() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv_owner) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let (_, inv_carol) = store.admin_create_invite(ServerRole::Ordinary, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store.clone()).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("alice"),
        &server_url,
        &ca_pem,
        &inv_owner,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (carol, _) = ClientEngine::register_with_invite(
        &tmp.path().join("carol"),
        &server_url,
        &ca_pem,
        &inv_carol,
        "Carol",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;

    let team_id = alice.create_team("SnapTeam", "desc", "SNP").await?;
    alice
        .add_team_member(&team_id, carol.user_id(), TeamRole::Write)
        .await?;

    // Populate rich workspace state before snapshot
    alice
        .send_chat_message(SpaceId::Team(team_id), "general", "PreSnapMsg", None, None)
        .await?;
    let (_iid, ikey) = alice
        .create_issue(
            team_id,
            "SnapIssue",
            "In Progress",
            "High",
            None,
            "Snapshot CRDT body",
            vec!["perf".into()],
            vec![("quarter".into(), "Q1".into())],
        )
        .await?;
    assert_eq!(ikey, "SNP-1");
    alice
        .upload_file(
            SpaceId::Team(team_id),
            "notes.md",
            "text/markdown",
            b"# SnapDoc\n",
            None,
            true,
        )
        .await?;

    // Upload signed encrypted compaction snapshot
    let snap_seq = alice
        .create_and_upload_snapshot(SpaceId::Team(team_id))
        .await?;
    assert!(snap_seq >= 5);

    // Add a tail event AFTER the snapshot
    alice
        .send_chat_message(
            SpaceId::Team(team_id),
            "general",
            "PostSnapTailMsg",
            None,
            None,
        )
        .await?;

    // Compaction is opt-in. Test an offline reader crossing an erasure
    // boundary, a replaced version, a stale preview and a deleted file.
    let space = SpaceId::Team(team_id);
    let (gone, _) = alice
        .create_issue(
            team_id,
            "DeletedSentinel",
            "Open",
            "High",
            None,
            "hidden",
            vec![],
            vec![],
        )
        .await?;
    alice.delete_issue_in_space(space, &gone).await?;
    let msg = alice
        .send_chat_message(space, "general", "MessageSentinel", None, None)
        .await?;
    alice.delete_chat_message(space, "general", &msg).await?;
    let v = alice
        .upload_file(
            space,
            "archive.bin",
            "application/octet-stream",
            b"old",
            None,
            false,
        )
        .await?;
    let record = alice.db.get_file_record(&space, "archive.bin")?.unwrap();
    let chunks = encollab_client::local_db::decode_chunks_json(&record.chunks_json)?;
    let old = chunks[0].blob_hash;
    let other = SpaceId::Personal(alice.user_id());
    let ciphertext = store.get_blob(&alice.user_id(), &space, &old)?;
    store.put_blob(&alice.user_id(), &other, &old, &ciphertext)?;
    alice
        .upload_file(
            space,
            "archive.bin",
            "application/octet-stream",
            b"new",
            Some(v),
            false,
        )
        .await?;
    alice
        .upload_file(
            space,
            "dead.bin",
            "application/octet-stream",
            b"gone",
            None,
            false,
        )
        .await?;
    alice.delete_file(space, "dead.bin").await?;
    let sql = rusqlite::Connection::open(server_dir.join("server.sqlite"))?;
    let count = || sql.query_row("SELECT count(*) FROM blobs", [], |r| r.get::<_, u64>(0));
    let before = count()?;
    let early = alice.clean_history(space, 30, true, None).await?;
    assert_eq!(early["events"], 0);
    assert_eq!(early["chunks"], 0);
    sql.execute_batch(
        "UPDATE space_events SET created_at_ms=0;
        UPDATE blobs SET created_at_ms=0; UPDATE space_snapshots SET created_at_ms=0;",
    )?;
    let files = alice.clean_history(space, 30, false, None).await?;
    assert_eq!(files["chunks"], 2);
    assert_eq!(files["events"], 0);
    assert_eq!(files["snapshots"], 0);
    let preview = alice.clean_history(space, 30, true, None).await?;
    assert_eq!(preview["events"], 2);
    assert_eq!(preview["snapshots"], 1);
    assert_eq!(before, count()?);
    alice
        .send_chat_message(space, "general", "after preview", None, None)
        .await?;
    assert!(alice
        .clean_history(space, 30, true, preview["token"].as_str())
        .await
        .is_err());
    assert_eq!(before, count()?);
    let preview = alice.clean_history(space, 30, true, None).await?;
    let done = alice
        .clean_history(space, 30, true, preview["token"].as_str())
        .await?;
    assert_eq!(done["applied"], true);
    assert_eq!(before, count()? + 3);
    assert!(store.get_blob(&alice.user_id(), &space, &old).is_err());
    assert_eq!(store.get_blob(&alice.user_id(), &other, &old)?, ciphertext);
    assert!(store
        .get_latest_snapshot(&alice.user_id(), &space)?
        .is_none());
    assert!(storage_action(&alice, r#"{"op":"compact"}"#).await?);
    let local = rusqlite::Connection::open(alice.data_dir.join("local.sqlite"))?;
    assert_eq!(
        local.query_row("SELECT title FROM issues WHERE issue_id=?", [&gone], |r| {
            r.get::<_, String>(0)
        })?,
        ""
    );
    assert_eq!(
        local.query_row(
            "SELECT body_md FROM chat_messages WHERE message_id=?",
            [&msg],
            |r| r.get::<_, String>(0)
        )?,
        ""
    );
    assert_eq!(
        alice.clean_history(space, 30, true, None).await?["chunks"],
        0
    );

    // A forged approval must fail before advancing the reader's cursor.
    let proof: Vec<u8> = sql.query_row("SELECT proof FROM erasures", [], |r| r.get(0))?;
    let mut invalid: encollab_proto::SignedErasure = encollab_crypto::from_cbor(&proof)?;
    invalid.plan.days += 1;
    sql.execute(
        "UPDATE erasures SET proof=?",
        [encollab_crypto::to_cbor(&invalid)?],
    )?;
    assert!(carol.sync_space(space).await.is_err());
    assert_eq!(carol.db.get_sync_cursor(&space)?, 0);
    sql.execute("UPDATE erasures SET proof=?", [proof])?;

    // Carol joins cold: snapshots are a cache, so sync_space replays the signed event log.
    let (replayed, rejected) = carol.sync_space(SpaceId::Team(team_id)).await?;
    assert_eq!(rejected, 0);
    assert!(
        replayed >= 1,
        "cold join must replay signed events rather than trust snapshot state"
    );

    let msgs = carol
        .db
        .list_messages(&SpaceId::Team(team_id), "general", 50)?;
    assert!(msgs.iter().any(|m| m.body_md == "PreSnapMsg"));
    assert!(msgs.iter().any(|m| m.body_md == "PostSnapTailMsg"));
    let issues = carol
        .db
        .search_issues(&SpaceId::Team(team_id), "SnapIssue")?;
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].status, "In Progress");
    assert_eq!(issues[0].tags, vec!["perf"]);
    let (_, md) = carol
        .db
        .get_live_doc(&SpaceId::Team(team_id), "notes.md")?
        .unwrap();
    assert!(md.contains("SnapDoc"));
    assert_eq!(carol.download_file(space, "archive.bin").await?.1, b"new");
    assert!(carol.download_file(space, "dead.bin").await.is_err());
    assert!(carol
        .db
        .search_issues(&space, "DeletedSentinel")?
        .is_empty());
    assert!(!msgs.iter().any(|m| m.body_md == "MessageSentinel"));
    assert!(msgs.iter().any(|m| m.body_md == "after preview"));
    assert!(carol.clean_history(space, 30, true, None).await.is_err());
    alice
        .send_chat_message(space, "general", "after cleanup", None, None)
        .await?;
    assert_eq!(carol.sync_space(space).await?.1, 0);

    running.shutdown();
    assert_no_plaintext_on_server(
        &server_dir,
        &["PreSnapMsg", "PostSnapTailMsg", "SnapIssue", "SnapDoc"],
    );
    Ok(())
}

#[tokio::test]
async fn test_concurrent_convergence_three_way_fuzz() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv_owner) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let (_, inv_peers) = store.admin_create_invite(ServerRole::Ordinary, 2, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("a"),
        &server_url,
        &ca_pem,
        &inv_owner,
        "A",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (bob, _) = ClientEngine::register_with_invite(
        &tmp.path().join("b"),
        &server_url,
        &ca_pem,
        &inv_peers,
        "B",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (carol, _) = ClientEngine::register_with_invite(
        &tmp.path().join("c"),
        &server_url,
        &ca_pem,
        &inv_peers,
        "C",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;

    let team_id = alice.create_team("FuzzTeam", "", "FZ").await?;
    alice
        .add_team_member(&team_id, bob.user_id(), TeamRole::Write)
        .await?;
    alice
        .add_team_member(&team_id, carol.user_id(), TeamRole::Write)
        .await?;

    let (iid, _) = alice
        .create_issue(
            team_id,
            "BaseTitle",
            "Backlog",
            "Low",
            None,
            "Root:",
            vec![],
            vec![],
        )
        .await?;
    bob.sync_space(SpaceId::Team(team_id)).await?;
    carol.sync_space(SpaceId::Team(team_id)).await?;

    // Partitioned concurrent burst across all 3 peers WITHOUT syncing between writes!
    for round in 0..5u32 {
        alice
            .update_issue_field(
                team_id,
                &iid,
                IssueScalarField::Status("In Progress".into()),
            )
            .await?;
        bob.update_issue_field(team_id, &iid, IssueScalarField::Status("Review".into()))
            .await?;
        carol
            .update_issue_field(team_id, &iid, IssueScalarField::Priority("High".into()))
            .await?;
        alice
            .set_issue_tag(team_id, &iid, &format!("a{round}"), true)
            .await?;
        bob.set_issue_tag(team_id, &iid, &format!("b{round}"), true)
            .await?;
        carol
            .set_issue_custom_field(team_id, &iid, "round", Some(format!("r{round}")))
            .await?;
        alice
            .edit_issue_description_crdt(team_id, &iid, 5, &format!(" A{round}"))
            .await?;
        bob.edit_issue_description_crdt(team_id, &iid, 5, &format!(" B{round}"))
            .await?;
        carol
            .edit_issue_description_crdt(team_id, &iid, 5, &format!(" C{round}"))
            .await?;
    }

    // Sync all 3 clients -> every field, tag, custom field, and CRDT description MUST converge identically!
    alice.sync_space(SpaceId::Team(team_id)).await?;
    bob.sync_space(SpaceId::Team(team_id)).await?;
    carol.sync_space(SpaceId::Team(team_id)).await?;

    let ia = alice.db.get_issue(&SpaceId::Team(team_id), &iid)?.unwrap();
    let ib = bob.db.get_issue(&SpaceId::Team(team_id), &iid)?.unwrap();
    let ic = carol.db.get_issue(&SpaceId::Team(team_id), &iid)?.unwrap();

    assert_eq!(ia.status, ib.status);
    assert_eq!(ib.status, ic.status);
    assert_eq!(ia.priority, "High");
    assert_eq!(ib.priority, "High");
    assert_eq!(ic.priority, "High");
    assert_eq!(ia.tags, ib.tags);
    assert_eq!(ib.tags, ic.tags);
    assert_eq!(ia.tags.len(), 10);
    assert_eq!(ia.custom_fields, ib.custom_fields);
    assert_eq!(ib.custom_fields, ic.custom_fields);
    assert_eq!(ia.description_md, ib.description_md);
    assert_eq!(ib.description_md, ic.description_md);
    assert!(
        ia.description_md.contains("A4")
            && ia.description_md.contains("B4")
            && ia.description_md.contains("C4"),
        "unexpected converged description_md: {:?}",
        ia.description_md
    );

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_local_api_csrf_auth_enforcement() -> anyhow::Result<()> {
    use axum::body::Body;
    use axum::http::{header, Request, StatusCode};
    use tower::ServiceExt;

    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("a"),
        &server_url,
        &ca_pem,
        &inv,
        "A",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let token = alice.local_api_token();
    let app = encollab_client::web_ui::build_web_ui_router_with_state(
        encollab_client::web_ui::WebUiState {
            engine: alice,
            realtime: Default::default(),
            assets: Default::default(),
            require_auth: true,
        },
    );

    // Unauthenticated call MUST be rejected with 401
    let r1 = app
        .clone()
        .oneshot(Request::builder().uri("/api/me").body(Body::empty())?)
        .await?;
    assert_eq!(r1.status(), StatusCode::UNAUTHORIZED);

    // Favicon is a public static asset and must match the website lock icon.
    let favicon = app
        .clone()
        .oneshot(Request::builder().uri("/favicon.svg").body(Body::empty())?)
        .await?;
    assert_eq!(favicon.status(), StatusCode::OK);
    assert_eq!(
        favicon.headers().get(header::CONTENT_TYPE).unwrap(),
        "image/svg+xml"
    );
    let favicon_body = axum::body::to_bytes(favicon.into_body(), 16 * 1024).await?;
    let favicon_svg = std::str::from_utf8(&favicon_body)?;
    assert!(favicon_svg.contains("aria-label=\"encollab\""));
    assert!(favicon_svg.contains("#1d4ed8"));

    // Valid HttpOnly session cookie MUST succeed
    let r2 = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/me")
                .header(header::COOKIE, format!("encollab_session={token}"))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(r2.status(), StatusCode::OK);

    // An authenticated local session can read its remote server version over mTLS.
    let version = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/server-version")
                .header(header::COOKIE, format!("encollab_session={token}"))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(version.status(), StatusCode::OK);
    let body = axum::body::to_bytes(version.into_body(), 256).await?;
    assert_eq!(std::str::from_utf8(&body)?, format!("{:?}", env!("CARGO_PKG_VERSION")));

    // Valid Bearer token MUST succeed
    let r3 = app
        .oneshot(
            Request::builder()
                .uri("/api/me")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(r3.status(), StatusCode::OK);

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_strict_csp_on_local_ui_and_api_responses() -> anyhow::Result<()> {
    use axum::body::Body;
    use axum::http::{header, Request, StatusCode};
    use tower::ServiceExt;

    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("a"),
        &server_url,
        &ca_pem,
        &inv,
        "A",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let token = alice.local_api_token();
    let app = encollab_client::web_ui::build_web_ui_router_with_state(
        encollab_client::web_ui::WebUiState {
            engine: alice,
            realtime: Default::default(),
            assets: Default::default(),
            require_auth: true,
        },
    );

    let expected = encollab_client::web_ui::STRICT_CSP;
    assert!(!expected.contains("unsafe-inline"));
    assert!(!expected.contains("unsafe-eval"));

    for uri in [
        "/",
        "/assets/app.css",
        "/assets/app.js",
        "/assets/csp.js",
        "/favicon.svg",
    ] {
        let resp = app
            .clone()
            .oneshot(Request::builder().uri(uri).body(Body::empty())?)
            .await?;
        assert_eq!(resp.status(), StatusCode::OK, "{uri}");
        assert_eq!(
            resp.headers().get(header::CONTENT_SECURITY_POLICY).unwrap(),
            expected,
            "{uri}"
        );
    }

    let unauth = app
        .clone()
        .oneshot(Request::builder().uri("/api/me").body(Body::empty())?)
        .await?;
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        unauth
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .unwrap(),
        expected
    );

    let me = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/me")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(me.status(), StatusCode::OK);
    assert_eq!(
        me.headers().get(header::CONTENT_SECURITY_POLICY).unwrap(),
        expected
    );

    let missing = app
        .oneshot(
            Request::builder()
                .uri("/api/does-not-exist")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        missing
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .unwrap(),
        expected
    );

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_issue_advanced_search_delete_and_spaced_image_preview() -> anyhow::Result<()> {
    use axum::body::Body;
    use axum::http::{header, Request, StatusCode};
    use encollab_client::local_db::IssueSearchFilter;
    use tower::ServiceExt;

    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv_a) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let (_, inv_b) = store.admin_create_invite(ServerRole::Ordinary, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("a"),
        &server_url,
        &ca_pem,
        &inv_a,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (bob, _) = ClientEngine::register_with_invite(
        &tmp.path().join("b"),
        &server_url,
        &ca_pem,
        &inv_b,
        "Bob",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let team_id = alice.create_team("FilterTeam", "", "FLT").await?;
    alice
        .add_team_member(&team_id, bob.user_id(), TeamRole::Write)
        .await?;

    let (id1, _) = alice
        .create_issue(
            team_id,
            "FirstBug",
            "Backlog",
            "High",
            Some(bob.user_id()),
            "Alpha",
            vec!["ui".into()],
            vec![],
        )
        .await?;
    let (id2, _) = alice
        .create_issue(
            team_id,
            "SecondBug",
            "Done",
            "Low",
            None,
            "Beta",
            vec!["api".into()],
            vec![],
        )
        .await?;

    let space = SpaceId::Team(team_id);
    // Filter by assignee = Bob
    let bob_hits = alice.db.advanced_search_issues(
        &space,
        &IssueSearchFilter {
            assignee_id: Some(bob.user_id().encode()),
            ..Default::default()
        },
    )?;
    assert_eq!(bob_hits.len(), 1);
    assert_eq!(bob_hits[0].issue_id, id1);

    // Filter by unassigned + date range
    let now = chrono::Utc::now().timestamp_millis();
    let unass_hits = alice.db.advanced_search_issues(
        &space,
        &IssueSearchFilter {
            assignee_id: Some("unassigned".into()),
            from_ms: Some(now - 60_000),
            to_ms: Some(now + 60_000),
            ..Default::default()
        },
    )?;
    assert_eq!(unass_hits.len(), 1);
    assert_eq!(unass_hits[0].issue_id, id2);

    // Delete issue id1 -> hidden from list, search, and synced to Bob
    alice.delete_issue_in_space(space, &id1).await?;
    assert!(alice.db.get_issue(&space, &id1)?.is_none());
    assert_eq!(alice.db.list_issues(&space)?.len(), 1);
    bob.sync_space(space).await?;
    assert!(bob.db.get_issue(&space, &id1)?.is_none());

    // Upload image with spaces in filename under docs/ and verify inline preview works
    alice
        .upload_file(
            space,
            "docs/my diagram.png",
            "application/octet-stream",
            b"\x89PNG\r\n\x1a\n",
            None,
            false,
        )
        .await?;
    let app = encollab_client::build_web_ui_router(alice);
    let resp = app
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/spaces/{}/file_raw?path=docs/my%20diagram.png",
                    team_id.encode()
                ))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers().get(header::CONTENT_TYPE).unwrap(),
        "image/png"
    );
    assert_eq!(
        resp.headers().get(header::CONTENT_DISPOSITION).unwrap(),
        "inline"
    );

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_git_branches_pull_requests_approvals_and_merge() -> anyhow::Result<()> {
    use encollab_proto::{PrReviewVerdict, PrState};

    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv_a) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let (_, inv_b) = store.admin_create_invite(ServerRole::Ordinary, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("a"),
        &server_url,
        &ca_pem,
        &inv_a,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (bob, _) = ClientEngine::register_with_invite(
        &tmp.path().join("b"),
        &server_url,
        &ca_pem,
        &inv_b,
        "Bob",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let team_id = alice.create_team("PrTeam", "", "PRJ").await?;
    alice
        .add_team_member(&team_id, bob.user_id(), TeamRole::Write)
        .await?;
    alice.create_git_repo(team_id, "app", "").await?;

    let alice_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let alice_addr = alice_listener.local_addr()?;
    let alice_app = encollab_client::build_web_ui_router(alice.clone());
    let alice_srv = tokio::spawn(async move {
        let _ = axum::serve(alice_listener, alice_app).await;
    });

    async fn run_git(dir: &Path, args: &[&str]) -> anyhow::Result<()> {
        let out = tokio::process::Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .await?;
        if !out.status.success() {
            anyhow::bail!(
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        }
        Ok(())
    }

    let work = tmp.path().join("work");
    std::fs::create_dir_all(&work)?;
    run_git(&work, &["init", "-b", "main"]).await?;
    run_git(&work, &["config", "user.name", "anon"]).await?;
    run_git(&work, &["config", "user.email", "anon@encollab.invalid"]).await?;
    std::fs::write(work.join("README.md"), "# Base\n")?;
    run_git(&work, &["add", "README.md"]).await?;
    run_git(&work, &["commit", "-m", "Base commit"]).await?;
    let remote = format!("http://{}/git/{}/app.git", alice_addr, team_id.encode());
    run_git(&work, &["remote", "add", "origin", &remote]).await?;
    run_git(&work, &["push", "-u", "origin", "main"]).await?;

    // Push a feature branch
    run_git(&work, &["checkout", "-b", "feature/login"]).await?;
    std::fs::write(work.join("auth.rs"), "pub fn login() -> bool { true }\n")?;
    run_git(&work, &["add", "auth.rs"]).await?;
    run_git(&work, &["commit", "-m", "Add login module"]).await?;
    run_git(&work, &["push", "-u", "origin", "feature/login"]).await?;

    // Verify branches & compare diff on Bob's client!
    let branches = encollab_client::git_http::browse_branches(&bob, team_id, "app").await?;
    assert!(branches.iter().any(|b| b.name == "main"));
    assert!(branches.iter().any(|b| b.name == "feature/login"));

    let cmp = encollab_client::git_http::compare_git_branches(
        &bob,
        team_id,
        "app",
        "main",
        "feature/login",
    )
    .await?;
    assert_eq!(cmp.commits_ahead.len(), 1);
    assert!(cmp.diff.contains("pub fn login()"));

    // Create Pull Request, Bob approves, Alice merges!
    let (pr_id, pr_key) = bob
        .create_pull_request(
            team_id,
            "app",
            "FeatureLoginPRSentinel",
            "Adds login",
            "feature/login",
            "main",
        )
        .await?;
    assert_eq!(pr_key, "PR-1");

    let feat_oid = cmp.commits_ahead[0].oid.clone();
    // While PR is open, `find_prs_for_commit` finds PR-1 for the feature commit!
    let open_prs =
        encollab_client::git_http::find_prs_for_commit(&bob, team_id, "app", &feat_oid).await?;
    assert_eq!(open_prs.len(), 1);
    assert_eq!(open_prs[0].pr_key, "PR-1");

    alice.sync_space(SpaceId::Team(team_id)).await?;
    alice
        .review_pull_request(team_id, &pr_id, PrReviewVerdict::Approved, "LGTM!")
        .await?;

    let merge_oid = encollab_client::git_http::merge_git_branches(
        &alice,
        team_id,
        "app",
        "feature/login",
        "main",
        &pr_key,
        "FeatureLoginPRSentinel",
    )
    .await?;
    alice
        .set_pull_request_state(team_id, &pr_id, PrState::Merged, Some(merge_oid))
        .await?;

    bob.sync_space(SpaceId::Team(team_id)).await?;
    let pr_bob = bob
        .db
        .get_pull_request(&SpaceId::Team(team_id), "PR-1")?
        .unwrap();
    assert_eq!(pr_bob.state, PrState::Merged);
    assert_eq!(pr_bob.approvals_count, 1);

    // After PR is merged, `find_prs_for_commit` STILL finds PR-1 for the feature commit!
    let merged_prs =
        encollab_client::git_http::find_prs_for_commit(&bob, team_id, "app", &feat_oid).await?;
    assert!(merged_prs.iter().any(|p| p.pr_key == "PR-1"));

    // `main` now contains `auth.rs`!
    let main_blob =
        encollab_client::git_http::browse_blob(&bob, team_id, "app", "main", "auth.rs").await?;
    assert!(main_blob.contains("pub fn login()"));

    // Verify commit pagination (offset/limit/has_more)
    let page1 =
        encollab_client::git_http::browse_commits_paged(&bob, team_id, "app", Some("main"), 0, 2)
            .await?;
    assert_eq!(page1.total, 3);
    assert_eq!(page1.commits.len(), 2);
    assert!(page1.has_more);
    let page2 =
        encollab_client::git_http::browse_commits_paged(&bob, team_id, "app", Some("main"), 2, 2)
            .await?;
    assert_eq!(page2.commits.len(), 1);
    assert!(!page2.has_more);

    alice_srv.abort();
    running.shutdown();
    assert_no_plaintext_on_server(
        &server_dir,
        &["FeatureLoginPRSentinel", "feature/login", "pub fn login()"],
    );
    Ok(())
}

#[tokio::test]
async fn test_paper_key_full_recovery_and_interactive_device_pairing() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store.clone()).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    // 1. Alice registers and saves her 24-word Paper Key
    let (alice1, paper_phrase) = ClientEngine::register_with_invite(
        &tmp.path().join("alice1"),
        &server_url,
        &ca_pem,
        &inv,
        "Alice",
        "pass1",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let team_id = alice1.create_team("RecoveryTeam", "", "REC").await?;
    alice1
        .send_chat_message(
            SpaceId::Team(team_id),
            "general",
            "PreRecoverySecret111",
            None,
            None,
        )
        .await?;

    let space = SpaceId::Team(team_id);
    alice1.upload_file(space, "before.txt", "text/plain", b"before", None, false).await?;
    alice1.upsert_calendar_event(
        space, None, None, "BeforePairing", 1_800_000_000_000, 1_800_003_600_000,
        "UTC", None, -1, "", "",
    ).await?;

    alice1.publish_event(SpaceId::Personal(alice1.user_id()), EventPayload::ChannelNotifications {
        target_space: space, channel_id: "general".into(), mode: encollab_proto::ChannelNotificationMode::Mentions,
    }).await?;

    // 2. Interactive 2-step pairing for Device 2
    let dev2_dir = tmp.path().join("alice2");
    let (req_b64, sas2) =
        ClientEngine::create_pairing_request(&dev2_dir, &server_url, &ca_pem, alice1.user_id())
            .await?;
    let (sas1, approval_b64) = alice1.approve_pairing_request(&req_b64).await?;
    assert_eq!(sas1, sas2);
    let alice2 = ClientEngine::complete_pairing_request(
        &dev2_dir,
        &server_url,
        &ca_pem,
        &approval_b64,
        "pass2",
        "http://127.0.0.1:8080/".to_string(),
    )?;
    let live = encollab_client::RealtimeHandle::connect(alice2.clone()).await?;
    let mut changes = alice2.subscribe_ui_events();
    alice1.send_direct(alice1.user_id(),true,"Available".into(),"avatar".into(),None).await?;
    let change = tokio::time::timeout(std::time::Duration::from_secs(5),changes.recv()).await??;
    assert_eq!(change.kind,"profile_changed");
    let profiles = alice2.read_direct(encollab_proto::DirectQuery {
        peer: alice1.user_id(), profile:true, after:0, attachment:None
    }).await?;
    assert_eq!(profiles[0].2.name,"avatar");
    live.close();
    alice2.sync_space(SpaceId::Personal(alice2.user_id())).await?;
    assert_eq!(alice2.db.notification_mode(space, "general")?, encollab_proto::ChannelNotificationMode::Mentions);
    // Deliver the newest frame before initial HTTP sync, exactly as a fast
    // live subscription can do. Concurrent local sends need distinct counters.
    let (a, b) = tokio::join!(
        alice1.send_chat_message(space, "general", "late-a", None, None),
        alice1.send_chat_message(space, "general", "late-b", None, None),
    );
    a?;
    b?;
    let (history, head, _) = store.fetch_events(&alice1.user_id(), &space, 0, 100)?;
    let latest = history.last().unwrap();
    assert_eq!(latest.seq, head);
    assert_eq!(latest.header.author_seq, history[history.len()-2].header.author_seq + 1);
    let (fresh, payload) = alice2.verify_and_apply_event_with_payload(latest).await?;
    assert!(fresh && matches!(payload, Some(EventPayload::ChatMessage { .. })));
    let (sync1, sync2, duplicate) = tokio::join!(
        alice2.sync_space(space),
        alice2.sync_space(space),
        alice2.verify_and_apply_event(latest),
    );
    assert_eq!(sync1?.1 + sync2?.1, 0);
    assert!(!duplicate?);
    assert_eq!(alice2.db.get_sync_cursor(&space)?, head);
    assert!(alice2.db.list_files(&space)?.iter().any(|f| f.path == "before.txt"));
    assert!(alice2.db.list_merged_calendar_events(&[])?.iter().any(|e| e.title == "BeforePairing"));
    assert!(alice2.db.list_security_alerts()?.iter().all(|a| !a.message.contains("author counter")));

    // A different signed event with a reused author counter remains invalid.
    let (epoch, key) = alice1.get_space_current_key(space).await?;
    let reused = SignedEncryptedEvent::create_signed(
        space, epoch, &key, HlcTimestamp::now(&alice1.device_id(), None), alice1.user_id(),
        &alice1.device, vec![], latest.header.team_link_seq, latest.header.author_seq,
        &EventPayload::ChatMessage {
            channel_id: "general".into(), message_id: "reused-counter".into(),
            body_md: "invalid".into(), reply_to: None, calendar_invite: None,
        },
    )?;
    assert!(alice2.verify_and_apply_event(&reused).await.unwrap_err()
        .to_string().contains("author counter regression"));
    assert!(alice2
        .db
        .list_messages(&SpaceId::Team(team_id), "general", 20)?
        .iter()
        .any(|m| m.body_md == "PreRecoverySecret111"));

    // 3. Revoke Device 2 (rotates PUK 1 -> 2 and updates Paper Key backup box!)
    let new_puk_gen = alice1.revoke_device(alice2.device_id()).await?;
    assert_eq!(new_puk_gen, 2);

    // 4. Simulate total device loss: recover on a brand-new Device 3 using ONLY UserID + 24 words!
    let alice_recovered = ClientEngine::recover_with_paper_key(
        &tmp.path().join("alice_recovered"),
        &server_url,
        &ca_pem,
        alice1.user_id(),
        &paper_phrase,
        "AliceRecovered",
        "pass3",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    alice_recovered.sync_space(SpaceId::Team(team_id)).await?;
    assert!(alice_recovered
        .db
        .list_messages(&SpaceId::Team(team_id), "general", 20)?
        .iter()
        .any(|m| m.body_md == "PreRecoverySecret111"));

    // Recovered device can also post new encrypted messages!
    alice_recovered
        .send_chat_message(
            SpaceId::Team(team_id),
            "general",
            "PostRecoveryMsg222",
            None,
            None,
        )
        .await?;
    alice1.sync_space(SpaceId::Team(team_id)).await?;
    assert!(alice1
        .db
        .list_messages(&SpaceId::Team(team_id), "general", 20)?
        .iter()
        .any(|m| m.body_md == "PostRecoveryMsg222"));

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_chat_edit_delete_reactions_pins_and_author_enforcement() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv_a) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let (_, inv_b) = store.admin_create_invite(ServerRole::Ordinary, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("a"),
        &server_url,
        &ca_pem,
        &inv_a,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (bob, _) = ClientEngine::register_with_invite(
        &tmp.path().join("b"),
        &server_url,
        &ca_pem,
        &inv_b,
        "Bob",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let team_id = alice.create_team("ChatTeam", "", "CH").await?;
    alice
        .add_team_member(&team_id, bob.user_id(), TeamRole::Write)
        .await?;
    let space = SpaceId::Team(team_id);

    let mid = alice
        .send_chat_message(space, "general", "Original text", None, None)
        .await?;
    let mid_reply = bob
        .send_chat_message(space, "general", "Reply text", Some(mid.clone()), None)
        .await?;

    // Alice edits her message, pins it, and both react
    alice
        .edit_chat_message(space, "general", &mid, "Edited text")
        .await?;
    alice.pin_chat_message(space, "general", &mid, true).await?;
    alice
        .react_chat_message(space, "general", &mid, "🚀", true)
        .await?;
    bob.sync_space(space).await?;
    bob.react_chat_message(space, "general", &mid, "🚀", true)
        .await?;

    // Bob tries to edit or delete Alice's message -> reducer MUST ignore unauthorized non-author edit/delete!
    bob.edit_chat_message(space, "general", &mid, "Hacked by Bob")
        .await?;
    bob.delete_chat_message(space, "general", &mid).await?;
    alice.sync_space(space).await?;

    let msgs = alice.db.list_messages(&space, "general", 50)?;
    let m1 = msgs
        .iter()
        .find(|m| m.message_id == mid)
        .expect("Alice msg must NOT be deleted by Bob");
    assert_eq!(m1.body_md, "Edited text");
    assert!(m1.edited);
    assert!(m1.pinned);
    assert_eq!(m1.reactions[0].0, "🚀");
    assert_eq!(m1.reactions[0].1.len(), 2);

    // Bob deletes his own reply
    bob.delete_chat_message(space, "general", &mid_reply)
        .await?;
    alice.sync_space(space).await?;
    assert!(!alice
        .db
        .list_messages(&space, "general", 50)?
        .iter()
        .any(|m| m.message_id == mid_reply));

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_trusted_endpoint_autounlock_lifecycle() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let client_dir = tmp.path().join("alice");
    let (alice, _) = ClientEngine::register_with_invite(
        &client_dir,
        &server_url,
        &ca_pem,
        &inv,
        "Alice",
        "strong-pass",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    assert!(!alice.is_autounlock_enabled());
    assert!(ClientEngine::open_autounlock(&client_dir, "http://127.0.0.1:8080/".to_string()).is_err());

    // Enable trusted-endpoint auto-unlock -> opens with zero passphrase / zero Argon2id delay!
    alice.enable_autounlock()?;
    assert!(alice.is_autounlock_enabled());
    let alice_fast = ClientEngine::open_autounlock(&client_dir, "http://127.0.0.1:8080/".to_string())?;
    assert_eq!(alice_fast.user_id(), alice.user_id());

    // Disable auto-unlock -> deletes keyfile; open_autounlock fails again
    alice_fast.disable_autounlock()?;
    assert!(!alice_fast.is_autounlock_enabled());
    assert!(ClientEngine::open_autounlock(&client_dir, "http://127.0.0.1:8080/".to_string()).is_err());

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn channel_alerts_are_private_and_keep_live_rows() -> anyhow::Result<()> {
    use encollab_proto::ChannelNotificationMode::*;
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv_a) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let (_, inv_b) = store.admin_create_invite(ServerRole::Ordinary, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("a"),
        &server_url,
        &ca_pem,
        &inv_a,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (bob, _) = ClientEngine::register_with_invite(
        &tmp.path().join("b"),
        &server_url,
        &ca_pem,
        &inv_b,
        "Bob",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let team_id = alice.create_team("ThreadTeam", "", "TH").await?;
    alice
        .add_team_member(&team_id, bob.user_id(), TeamRole::Write)
        .await?;
    let space = SpaceId::Team(team_id);


    let personal = SpaceId::Personal(bob.user_id());
    let pref = |mode| EventPayload::ChannelNotifications {
        target_space: space, channel_id: "general".into(), mode,
    };
    assert!(bob.publish_event(space, pref(Never)).await.is_err());
    bob.sync_space(space).await?;
    let mine = bob.send_chat_message(space, "general", "mine", None, None).await?;
    let theirs = alice.send_chat_message(space, "general", "theirs", None, None).await?;
    bob.sync_space(space).await?;
    let rt = encollab_client::RealtimeHandle::connect(bob.clone()).await?;
    rt.subscribe_space(space);
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;
    let mut events = bob.subscribe_ui_events();
    while events.try_recv().is_ok() {}
    macro_rules! expect {
        ($kind:literal, $part:expr) => {{
            let event = tokio::time::timeout(std::time::Duration::from_secs(5), events.recv()).await??;
            assert_eq!(event.kind, $kind, "{event:?}");
            assert!(event.payload.as_deref().unwrap_or("").contains($part), "{event:?}");
        }};
    }
    assert_eq!(bob.db.notification_mode(space, "general")?, All);
    alice.send_thread_reply(space, "general", &theirs, "all threads", false).await?;
    expect!("chat_message", "all threads");
    bob.publish_event(personal, pref(Messages)).await?;
    expect!("space_change", "channel_notifications");
    alice.send_thread_reply(space, "general", &theirs, "unrelated", false).await?;
    expect!("space_change", "unrelated");
    alice.send_thread_reply(space, "general", &mine, "to me", false).await?;
    expect!("chat_message", "to me");
    alice.send_chat_message(space, "general", "channel post", None, None).await?;
    expect!("chat_message", "channel post");
    let mention = format!("{} @[Robert](user:{})", "x".repeat(180), bob.user_id().encode());
    alice.send_thread_reply(space, "general", &theirs, &mention, false).await?;
    expect!("chat_message", "Robert");
    bob.publish_event(personal, pref(Mentions)).await?;
    expect!("space_change", "channel_notifications");
    alice.send_thread_reply(space, "general", &mine, "no mention", false).await?;
    expect!("space_change", "no mention");
    alice.send_chat_message(space, "general", &mention, None, None).await?;
    expect!("chat_message", "Robert");
    alice.send_chat_message(space, "general", &format!("@[Bob](user:{})", alice.user_id().encode()), None, None).await?;
    expect!("space_change", "Bob");
    bob.publish_event(personal, pref(Never)).await?;
    expect!("space_change", "channel_notifications");
    let warm = bob.transport.request_count();
    alice.send_chat_message(space, "general", &mention, None, None).await?;
    expect!("space_change", "Robert");
    alice.react_chat_message(space, "general", &mine, "👍", true).await?;
    expect!("space_change", "👍");
    alice.send_chat_message(space, "other", "still enabled", None, None).await?;
    expect!("chat_message", "still enabled");
    assert_eq!(bob.transport.request_count(), warm);
    assert_eq!(bob.db.notification_mode(personal, "general")?, All);
    assert_eq!(alice.db.notification_mode(space, "general")?, All);
    assert!(bob.db.list_channels(&space)?.iter().any(|c|
        c.channel_id == "general" && c.notification_mode == Never));
    rt.close();
    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_threaded_chat_replies_and_custom_emoji_reactions() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv_a) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let (_, inv_b) = store.admin_create_invite(ServerRole::Ordinary, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("a"),
        &server_url,
        &ca_pem,
        &inv_a,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (bob, _) = ClientEngine::register_with_invite(
        &tmp.path().join("b"),
        &server_url,
        &ca_pem,
        &inv_b,
        "Bob",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let team_id = alice.create_team("ThreadTeam", "", "TH").await?;
    alice
        .add_team_member(&team_id, bob.user_id(), TeamRole::Write)
        .await?;
    let space = SpaceId::Team(team_id);

    let root_id = alice
        .send_chat_message(space, "general", "Thread root topic", None, None)
        .await?;
    let r_quiet = bob
        .send_thread_reply(space, "general", &root_id, "Quiet thread reply", false)
        .await?;
    let r_loud = bob
        .send_thread_reply(space, "general", &root_id, "Alert main channel reply", true)
        .await?;

    // Any custom emoji reaction works on both root message and thread replies
    alice
        .react_chat_message(space, "general", &root_id, "🦀", true)
        .await?;
    alice
        .react_chat_message(space, "general", &r_quiet, "🫶", true)
        .await?;

    alice.sync_space(space).await?;
    bob.sync_space(space).await?;

    let msgs = alice.db.list_messages(&space, "general", 50)?;
    let root = msgs.iter().find(|m| m.message_id == root_id).unwrap();
    assert_eq!(
        root.reactions,
        vec![("🦀".to_string(), vec![alice.user_id().encode()])]
    );

    let quiet = msgs.iter().find(|m| m.message_id == r_quiet).unwrap();
    assert_eq!(quiet.reply_to.as_deref(), Some(root_id.as_str()));
    assert!(!quiet.also_in_channel);
    assert_eq!(
        quiet.reactions,
        vec![("🫶".to_string(), vec![alice.user_id().encode()])]
    );

    let loud = msgs.iter().find(|m| m.message_id == r_loud).unwrap();
    assert_eq!(loud.reply_to.as_deref(), Some(root_id.as_str()));
    assert!(loud.also_in_channel);

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_issue_directional_links_and_git_autoclose() -> anyhow::Result<()> {
    use encollab_proto::{IssueLinkRelation, IssueLinkTarget};

    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv_a) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let (_, inv_b) = store.admin_create_invite(ServerRole::Ordinary, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("a"),
        &server_url,
        &ca_pem,
        &inv_a,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (bob, _) = ClientEngine::register_with_invite(
        &tmp.path().join("b"),
        &server_url,
        &ca_pem,
        &inv_b,
        "Bob",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let team_id = alice.create_team("LinkTeam", "", "ENG").await?;
    alice
        .add_team_member(&team_id, bob.user_id(), TeamRole::Write)
        .await?;
    let space = SpaceId::Team(team_id);

    let (id1, k1) = alice
        .create_issue(
            team_id,
            "Parent Epic",
            "In Progress",
            "High",
            None,
            "# Details\n- Item",
            vec![],
            vec![],
        )
        .await?;
    let (id2, k2) = alice
        .create_issue(
            team_id,
            "Child Task",
            "Backlog",
            "Medium",
            None,
            "",
            vec![],
            vec![],
        )
        .await?;
    let (id3, _k3) = alice
        .create_issue(
            team_id,
            "Ref Task",
            "Backlog",
            "Low",
            None,
            "",
            vec![],
            vec![],
        )
        .await?;
    assert_eq!(k1, "ENG-1");
    assert_eq!(k2, "ENG-2");

    alice
        .upload_file(
            space,
            "docs/spec.md",
            "text/markdown",
            b"# Spec\n",
            None,
            true,
        )
        .await?;
    let ev_id = alice
        .upsert_calendar_event(
            space,
            None,
            None,
            "Launch Review",
            1_700_000_000_000,
            1_700_003_600_000,
            "UTC",
            None,
            30,
            "",
            "",
        )
        .await?;

    // 1. Directional Parent -> Child link & Undirectional References links (to Issue, File, Calendar)
    alice
        .add_issue_link_in_space(
            space,
            &id1,
            IssueLinkRelation::Parent,
            IssueLinkTarget::Issue {
                issue_id: id2.clone(),
            },
        )
        .await?;
    alice
        .add_issue_link_in_space(
            space,
            &id2,
            IssueLinkRelation::References,
            IssueLinkTarget::Issue {
                issue_id: id3.clone(),
            },
        )
        .await?;
    alice
        .add_issue_link_in_space(
            space,
            &id1,
            IssueLinkRelation::References,
            IssueLinkTarget::File {
                path: "docs/spec.md".into(),
            },
        )
        .await?;
    let cal_lid = alice
        .add_issue_link_in_space(
            space,
            &id1,
            IssueLinkRelation::References,
            IssueLinkTarget::CalendarEvent {
                event_id: ev_id.clone(),
            },
        )
        .await?;

    bob.sync_space(space).await?;
    let links_1 = bob.db.list_issue_links(&space, &id1)?;
    assert!(links_1
        .iter()
        .any(|l| l.relation == "parent_of" && l.target_label == "ENG-2"));
    assert!(links_1.iter().any(|l| l.relation == "references"
        && l.target_kind == "file"
        && l.target_label == "docs/spec.md"));
    assert!(links_1.iter().any(|l| l.relation == "references"
        && l.target_kind == "calendar_event"
        && l.target_label == "Launch Review"));

    let links_2 = bob.db.list_issue_links(&space, &id2)?;
    assert!(links_2
        .iter()
        .any(|l| l.relation == "child_of" && l.target_label == "ENG-1"));
    assert!(links_2
        .iter()
        .any(|l| l.relation == "references" && l.target_label == "ENG-3"));

    let links_3 = bob.db.list_issue_links(&space, &id3)?;
    assert!(links_3
        .iter()
        .any(|l| l.relation == "references" && l.target_label == "ENG-2"));

    // Remove calendar link and verify sync
    alice.remove_issue_link_in_space(space, &cal_lid).await?;
    bob.sync_space(space).await?;
    assert!(!bob
        .db
        .list_issue_links(&space, &id1)?
        .iter()
        .any(|l| l.link_id == cal_lid));

    // 2. Git commit auto-linking & `fixes`/`closes` auto-moving to Done ONLY when landing on main/master!
    alice.create_git_repo(team_id, "svc", "").await?;
    let alice_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let alice_addr = alice_listener.local_addr()?;
    let alice_app = encollab_client::build_web_ui_router(alice.clone());
    let alice_srv = tokio::spawn(async move {
        let _ = axum::serve(alice_listener, alice_app).await;
    });

    async fn run_git(dir: &Path, args: &[&str]) -> anyhow::Result<()> {
        let out = tokio::process::Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .await?;
        if !out.status.success() {
            anyhow::bail!(
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        }
        Ok(())
    }

    let work = tmp.path().join("work_links");
    std::fs::create_dir_all(&work)?;
    run_git(&work, &["init", "-b", "main"]).await?;
    run_git(&work, &["config", "user.name", "anon"]).await?;
    run_git(&work, &["config", "user.email", "anon@encollab.invalid"]).await?;
    std::fs::write(work.join("README.md"), "# Svc\n")?;
    run_git(&work, &["add", "README.md"]).await?;
    run_git(&work, &["commit", "-m", "init"]).await?;
    let remote = format!("http://{}/git/{}/svc.git", alice_addr, team_id.encode());
    run_git(&work, &["remote", "add", "origin", &remote]).await?;
    run_git(&work, &["push", "-u", "origin", "main"]).await?;

    // Push `fixes eng-2` onto feature branch -> ENG-2 MUST be auto-linked, NOT closed yet!
    run_git(&work, &["checkout", "-b", "feat/work"]).await?;
    std::fs::write(work.join("lib.rs"), "pub fn f() {}\n")?;
    run_git(&work, &["add", "lib.rs"]).await?;
    run_git(&work, &["commit", "-m", "wip: fixes eng-2 and refs ENG-1"]).await?;
    run_git(&work, &["push", "-u", "origin", "feat/work"]).await?;

    alice.sync_space(space).await?;
    assert_eq!(alice.db.get_issue(&space, &id2)?.unwrap().status, "Backlog");
    assert!(!alice
        .db
        .list_git_links_for_issue(&space, "ENG-2")?
        .is_empty());
    assert!(!alice
        .db
        .list_git_links_for_issue(&space, "ENG-1")?
        .is_empty());

    // Merge / push `Closes ENG-2` + `fix eng-1` to `main` -> BOTH ENG-1 and ENG-2 auto-move to Done!
    run_git(&work, &["checkout", "main"]).await?;
    run_git(
        &work,
        &[
            "merge",
            "--no-ff",
            "feat/work",
            "-m",
            "Merge feat/work; fix ENG-1",
        ],
    )
    .await?;
    run_git(&work, &["push", "origin", "main"]).await?;

    bob.sync_space(space).await?;
    assert_eq!(bob.db.get_issue(&space, &id1)?.unwrap().status, "Done");
    assert_eq!(bob.db.get_issue(&space, &id2)?.unwrap().status, "Done");
    assert_eq!(bob.db.get_issue(&space, &id3)?.unwrap().status, "Backlog");

    alice_srv.abort();
    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_ca_less_oprf_registration_unlocked_and_owner_invite_ui_api() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let (_, inv_owner) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store.clone()).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    // 1. Alice registers as Owner WITHOUT any server CA file AND WITHOUT a local passphrase (unlocked)!
    let alice_dir = tmp.path().join("alice");
    let (alice, _) = ClientEngine::register_with_invite_opt_ca(
        &alice_dir,
        &server_url,
        None,
        &inv_owner,
        "Alice",
        "",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    assert!(alice.is_autounlock_enabled());
    assert!(alice.ks.read().unwrap().server_cert_pem.is_some());
    let alice_reopened = ClientEngine::open_autounlock(&alice_dir, "http://127.0.0.1:8080/".to_string())?;
    assert_eq!(alice_reopened.user_id(), alice.user_id());

    // 2. Owner manages invites via API (NO server shell access!)
    let initial_invites = alice_reopened.admin_list_invites().await?;
    assert_eq!(initial_invites.len(), 1);

    // Owner MUST NOT be able to create Owner invites via API
    assert!(alice_reopened
        .admin_create_invite(ServerRole::Owner, 1, Some(24))
        .await
        .is_err());
    // Direct HTTP test against server endpoint enforcing 403 for owner role
    assert!(alice_reopened
        .transport
        .post_cbor::<_, encollab_proto::CreateInviteResponse>(
            "/v1/admin/invites",
            &encollab_proto::CreateInviteRequest {
                target_role: ServerRole::Owner,
                uses: 1,
                expires_hours: None,
            },
        )
        .await
        .is_err());

    // Creating Ordinary and Super invites works!
    let bob_inv = alice_reopened
        .admin_create_invite(ServerRole::Ordinary, 1, Some(24))
        .await?;
    let temp_inv = alice_reopened
        .admin_create_invite(ServerRole::Super, 2, None)
        .await?;
    let list_after = alice_reopened.admin_list_invites().await?;
    assert_eq!(list_after.len(), 3);

    // Disabling invite blocks registration with it
    alice_reopened
        .admin_disable_invite(&temp_inv.invite_id)
        .await?;
    assert!(ClientEngine::register_with_invite_opt_ca(
        &tmp.path().join("blocked"),
        &server_url,
        None,
        &temp_inv.invite_code,
        "Blocked",
        "",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await
    .is_err());

    // 3. Bob registers CA-less + passphrase-less with Owner's UI-created invite!
    let bob_dir = tmp.path().join("bob");
    let (bob, _) = ClientEngine::register_with_invite_opt_ca(
        &bob_dir,
        &server_url,
        None,
        &bob_inv.invite_code,
        "Bob",
        "",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    assert_eq!(bob.server_role(), ServerRole::Ordinary);
    assert!(bob.is_autounlock_enabled());
    // Ordinary user CANNOT list or create invites
    assert!(bob.admin_list_invites().await.is_err());
    assert!(bob
        .admin_create_invite(ServerRole::Ordinary, 1, None)
        .await
        .is_err());

    // Only owners may delete records. Cleanup is based on expiry, independently
    // of the disabled flag, remaining uses or the client clock.
    let active = alice_reopened
        .admin_create_invite(ServerRole::Ordinary, 1, Some(24))
        .await?;
    let (expired, _) = store.admin_create_invite(ServerRole::Ordinary, 1, Some(0))?;
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    assert!(bob.admin_delete_invite(&active.invite_id).await.is_err());
    assert!(bob.admin_delete_expired_invites().await.is_err());
    assert!(store.admin_list_invites()?.iter().any(|i| i.invite_id == expired));

    alice_reopened.admin_delete_expired_invites().await?;
    let kept = store.admin_list_invites()?;
    assert_eq!(kept.len(), 4);
    assert!(!kept.iter().any(|i| i.invite_id == expired));
    assert!(kept.iter().any(|i| i.invite_id == active.invite_id));
    assert!(kept.iter().any(|i| i.invite_id == temp_inv.invite_id && i.disabled));
    assert!(kept.iter().any(|i| i.invite_id == bob_inv.invite_id && i.remaining_uses == 0));

    alice_reopened.admin_delete_invite(&active.invite_id).await?;
    alice_reopened.admin_delete_invite(&temp_inv.invite_id).await?;
    alice_reopened.admin_delete_invite(&bob_inv.invite_id).await?;
    let remaining = alice_reopened.admin_list_invites().await?;
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].invite_id, initial_invites[0].invite_id);
    assert!(ClientEngine::register_with_invite_opt_ca(
        &tmp.path().join("deleted-invite"),
        &server_url,
        None,
        &active.invite_code,
        "Deleted",
        "",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await
    .is_err());

    // 4. Channel binding MITM resistance: OPRF proof computed for a MITM cert MUST fail against real server cert!
    let real_cert_hash = encollab_crypto::tls::cert_pem_leaf_hash(store.server_cert_pem())?;
    let mitm_cert_hash = [0xAAu8; 32];
    let (mitm_inv_id, mitm_code) = store.admin_create_invite(ServerRole::Ordinary, 1, None)?;
    let _ = mitm_inv_id;
    let dev = encollab_crypto::DeviceKeypair::generate()?;
    let paper = encollab_crypto::PaperKey::generate()?;
    let (_, puk1_pub) = encollab_crypto::PukSecretPayload::generate(1)?;
    let (_, link1) = encollab_crypto::SignedUserLink::create_eldest(
        &dev,
        paper.sign.public.clone(),
        puk1_pub,
        0,
    )?;
    let (oprf_st, blinded) = encollab_crypto::client_blind_invite(&mitm_code)?;
    let (eval, nonce) = store.oprf_blind_eval(&blinded)?;
    let mitm_tag = oprf_st.finalize_proof_bound(
        &mitm_code,
        &eval,
        &nonce,
        link1.link_hash.as_bytes(),
        dev.device_id().as_bytes(),
        &mitm_cert_hash,
    )?;
    let (csr_mitm, _) = encollab_crypto::tls::generate_client_mtls_csr()?;
    assert!(store
        .register_user_with_binding(&nonce, &mitm_tag, link1.clone(), true, &csr_mitm)
        .is_err());
    // Even stripping tls_cert_bound=false MUST fail!
    let (_, nonce2) = store.oprf_blind_eval(&blinded)?;
    assert!(store
        .register_user_with_binding(&nonce2, &mitm_tag, link1, false, &csr_mitm)
        .is_err());
    // Matching real cert hash succeeds
    let (oprf_st2, blinded2) = encollab_crypto::client_blind_invite(&mitm_code)?;
    let (eval2, nonce3) = store.oprf_blind_eval(&blinded2)?;
    let dev2 = encollab_crypto::DeviceKeypair::generate()?;
    let paper2 = encollab_crypto::PaperKey::generate()?;
    let (_, puk2_pub) = encollab_crypto::PukSecretPayload::generate(1)?;
    let (_, link_ok) = encollab_crypto::SignedUserLink::create_eldest(
        &dev2,
        paper2.sign.public.clone(),
        puk2_pub,
        0,
    )?;
    let ok_tag = oprf_st2.finalize_proof_bound(
        &mitm_code,
        &eval2,
        &nonce3,
        link_ok.link_hash.as_bytes(),
        dev2.device_id().as_bytes(),
        &real_cert_hash,
    )?;
    let (csr_ok, _) = encollab_crypto::tls::generate_client_mtls_csr()?;
    assert!(store
        .register_user_with_binding(&nonce3, &ok_tag, link_ok, true, &csr_ok)
        .is_ok());

    // 5. Device pairing works with ZERO CA file & empty passphrase!
    let team_id = alice_reopened.create_team("NoCaTeam", "", "NCA").await?;
    alice_reopened
        .send_chat_message(SpaceId::Team(team_id), "general", "NoCaMsg", None, None)
        .await?;
    let dev2_dir = tmp.path().join("alice_dev2");
    let (req_b64, sas2) = ClientEngine::create_pairing_request_opt_ca(
        &dev2_dir,
        &server_url,
        None,
        alice_reopened.user_id(),
    )
    .await?;
    let (sas1, app_b64) = alice_reopened.approve_pairing_request(&req_b64).await?;
    assert_eq!(sas1, sas2);
    let alice2 =
        ClientEngine::complete_pairing_request_opt_ca(&dev2_dir, &server_url, None, &app_b64, "", "http://127.0.0.1:8080/".to_string())?;
    assert!(alice2.is_autounlock_enabled());
    alice2.sync_space(SpaceId::Team(team_id)).await?;
    assert!(alice2
        .db
        .list_messages(&SpaceId::Team(team_id), "general", 10)?
        .iter()
        .any(|m| m.body_md == "NoCaMsg"));

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_newly_added_member_auto_syncs_team_name_files_and_calendar() -> anyhow::Result<()> {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let (_, inv_owner) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let (_, inv_bob) = store.admin_create_invite(ServerRole::Ordinary, 1, None)?;
    let (_, inv_carol) = store.admin_create_invite(ServerRole::Ordinary, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite_opt_ca(
        &tmp.path().join("a"),
        &server_url,
        None,
        &inv_owner,
        "Alice",
        "",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (bob, _) = ClientEngine::register_with_invite_opt_ca(
        &tmp.path().join("b"),
        &server_url,
        None,
        &inv_bob,
        "Bob",
        "",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (carol, _) = ClientEngine::register_with_invite_opt_ca(
        &tmp.path().join("c"),
        &server_url,
        None,
        &inv_carol,
        "Carol",
        "",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;

    // Owner creates team, file, and calendar event BEFORE adding Bob & Carol
    let team_id = alice.create_team("AlphaTeam", "Desc", "ALP").await?;
    let space = SpaceId::Team(team_id);
    alice
        .upload_file(
            space,
            "docs/welcome.md",
            "text/markdown",
            b"# Welcome\n",
            None,
            true,
        )
        .await?;
    alice
        .upsert_calendar_event(
            space,
            None,
            None,
            "Kickoff",
            1_700_000_000_000,
            1_700_003_600_000,
            "UTC",
            None,
            30,
            "",
            "",
        )
        .await?;

    // 1. Live push test: Bob connects WebSocket BEFORE being added
    let rt_bob = encollab_client::realtime_client::RealtimeHandle::connect(bob.clone()).await?;
    alice
        .add_team_member(&team_id, bob.user_id(), TeamRole::Write)
        .await?;

    let mut synced_live = false;
    for _ in 0..40 {
        if bob.db.get_workspace(&space)?.map(|w| w.name).as_deref() == Some("AlphaTeam")
            && bob
                .db
                .list_files(&space)?
                .iter()
                .any(|f| f.path == "docs/welcome.md")
            && bob
                .db
                .list_merged_calendar_events(&[])?
                .iter()
                .any(|e| e.title == "Kickoff")
        {
            synced_live = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        synced_live,
        "Online Bob must auto-sync team name, files, and calendar immediately when added"
    );

    // 2. Cold discovery test: Carol has NO WebSocket. GET /api/teams returns local cache
    // immediately and discovers/syncs the new team in the background.
    alice
        .add_team_member(&team_id, carol.user_id(), TeamRole::Write)
        .await?;
    let carol_app = encollab_client::build_web_ui_router(carol.clone());
    let resp = carol_app
        .clone()
        .oneshot(Request::builder().uri("/api/teams").body(Body::empty())?)
        .await?;
    assert_eq!(resp.status(), StatusCode::OK);
    let mut discovered = false;
    for _ in 0..40 {
        if carol.db.get_workspace(&space)?.map(|w| w.name).as_deref() == Some("AlphaTeam")
            && carol
                .db
                .list_files(&space)?
                .iter()
                .any(|f| f.path == "docs/welcome.md")
            && carol
                .db
                .list_merged_calendar_events(&[])?
                .iter()
                .any(|e| e.title == "Kickoff")
        {
            discovered = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        discovered,
        "GET /api/teams must discover and sync the new team in the background"
    );
    let resp = carol_app
        .oneshot(Request::builder().uri("/api/teams").body(Body::empty())?)
        .await?;
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), 1024 * 1024).await?;
    let body_str = String::from_utf8_lossy(&body);
    assert!(
        body_str.contains("\"name\":\"AlphaTeam\""),
        "unexpected /api/teams body: {body_str}"
    );

    rt_bob.close();
    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_added_member_gets_live_ephemeral_without_opening_channel() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let (_, inv_owner) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let (_, inv_bob) = store.admin_create_invite(ServerRole::Ordinary, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite_opt_ca(
        &tmp.path().join("a"),
        &server_url,
        None,
        &inv_owner,
        "Alice",
        "",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (bob, _) = ClientEngine::register_with_invite_opt_ca(
        &tmp.path().join("b"),
        &server_url,
        None,
        &inv_bob,
        "Bob",
        "",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;

    let team_id = alice.create_team("LiveTeam", "", "LIV").await?;
    let rt_alice = encollab_client::RealtimeHandle::connect(alice.clone()).await?;
    let rt_bob = encollab_client::RealtimeHandle::connect(bob.clone()).await?;
    rt_alice.watch_team(&alice, team_id).await;

    alice
        .add_team_member(&team_id, bob.user_id(), TeamRole::Write)
        .await?;

    let mut bob_ready = false;
    for _ in 0..40 {
        if bob
            .db
            .get_workspace(&SpaceId::Team(team_id))?
            .map(|w| w.name)
            .as_deref()
            == Some("LiveTeam")
        {
            bob_ready = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        bob_ready,
        "Bob must auto-sync the new team over the live socket"
    );

    // Membership handling should already have joined #general. Do not open the channel in the UI.
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;
    rt_alice
        .send_ephemeral_message(&alice, team_id, "general", "LiveEphAfterAdd999")
        .await?;

    let mut got_eph = false;
    for _ in 0..40 {
        if bob
            .list_ephemeral_in_ram(team_id, "general")
            .iter()
            .any(|m| m.body == "LiveEphAfterAdd999")
        {
            got_eph = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        got_eph,
        "Bob should receive ephemeral chat immediately after being added, without refreshing or opening the channel"
    );

    rt_alice.close();
    rt_bob.close();
    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_view_only_ephemeral_and_demotion_and_promotion() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv_owner) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let (_, inv_users) = store.admin_create_invite(ServerRole::Ordinary, 2, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store.clone()).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("alice"),
        &server_url,
        &ca_pem,
        &inv_owner,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (bob, _) = ClientEngine::register_with_invite(
        &tmp.path().join("bob"),
        &server_url,
        &ca_pem,
        &inv_users,
        "Bob",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (carol, _) = ClientEngine::register_with_invite(
        &tmp.path().join("carol"),
        &server_url,
        &ca_pem,
        &inv_users,
        "Carol",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;

    let team_id = alice.create_team("RoleTeam", "", "ROL").await?;
    alice
        .add_team_member(&team_id, bob.user_id(), TeamRole::Write)
        .await?;
    alice
        .add_team_member(&team_id, carol.user_id(), TeamRole::ViewOnly)
        .await?;

    alice.sync_space(SpaceId::Team(team_id)).await?;
    bob.sync_space(SpaceId::Team(team_id)).await?;
    carol.sync_space(SpaceId::Team(team_id)).await?;

    // View-only ephemeral injection is rejected by honest clients.
    let (epoch, ptk) = carol.get_space_current_key(SpaceId::Team(team_id)).await?;
    let (_room_hash, envelope, signature) =
        carol.encrypt_ephemeral_frame(team_id, "general", epoch, &ptk, "view-only ephemeral")?;
    assert!(alice
        .accept_ephemeral_broadcast(
            team_id,
            epoch,
            carol.user_id(),
            carol.device_id(),
            &envelope,
            &signature,
        )
        .await
        .is_err());

    // Promotion without PTK rotation authorizes later writes at the new team sequence.
    alice
        .change_team_member_role(&team_id, carol.user_id(), TeamRole::Write)
        .await?;
    carol.sync_space(SpaceId::Team(team_id)).await?;
    carol
        .send_chat_message(
            SpaceId::Team(team_id),
            "general",
            "PromotedCarolWrite",
            None,
            None,
        )
        .await?;
    alice.sync_space(SpaceId::Team(team_id)).await?;
    assert!(alice
        .db
        .list_messages(&SpaceId::Team(team_id), "general", 50)?
        .iter()
        .any(|m| m.body_md == "PromotedCarolWrite"));

    // Demotion: Bob writes, then is demoted. A later event claiming the old team sequence is rejected.
    bob.send_chat_message(
        SpaceId::Team(team_id),
        "general",
        "BobBeforeDemote",
        None,
        None,
    )
    .await?;
    alice.sync_space(SpaceId::Team(team_id)).await?;
    let (bob_team_before, _) = bob.refresh_team(&team_id).await?;
    let old_seq = bob_team_before.head_seq;
    let (old_epoch, old_ptk) = bob.get_space_current_key(SpaceId::Team(team_id)).await?;
    alice
        .change_team_member_role(&team_id, bob.user_id(), TeamRole::ViewOnly)
        .await?;
    alice.sync_space(SpaceId::Team(team_id)).await?;
    let forged_after_demote = SignedEncryptedEvent::create_signed(
        SpaceId::Team(team_id),
        old_epoch,
        &old_ptk,
        HlcTimestamp::now(&bob.device_id(), None),
        bob.user_id(),
        &bob.device,
        vec![],
        old_seq,
        99,
        &EventPayload::ChatMessage {
            channel_id: "general".into(),
            message_id: "demote-forge".into(),
            body_md: "post-demotion old-seq write".into(),
            reply_to: None,
            calendar_invite: None,
        },
    )?;
    assert!(alice
        .verify_and_apply_event(&forged_after_demote)
        .await
        .is_err());

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_event_log_and_sigchain_rollback_detection() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv_owner) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store.clone()).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("alice"),
        &server_url,
        &ca_pem,
        &inv_owner,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let team_id = alice.create_team("RollbackTeam", "", "RBK").await?;
    alice
        .send_chat_message(SpaceId::Team(team_id), "general", "KeepMe", None, None)
        .await?;
    alice
        .send_chat_message(SpaceId::Team(team_id), "general", "DropMe", None, None)
        .await?;
    alice.sync_space(SpaceId::Team(team_id)).await?;

    let db_path = server_dir.join("server.sqlite");
    {
        let conn = rusqlite::Connection::open(&db_path)?;
        conn.execute(
            "DELETE FROM space_events WHERE space_id = ?1 AND seq = (SELECT MAX(seq) FROM space_events WHERE space_id = ?1)",
            rusqlite::params![SpaceId::Team(team_id).as_str_id()],
        )?;
    }
    assert!(
        alice.sync_space(SpaceId::Team(team_id)).await.is_err(),
        "client must reject a shortened event log after pinning the head"
    );

    {
        let conn = rusqlite::Connection::open(&db_path)?;
        conn.execute(
            "DELETE FROM sigchain_links WHERE entity_kind = 'team' AND entity_id = ?1 AND seq = (SELECT MAX(seq) FROM sigchain_links WHERE entity_kind = 'team' AND entity_id = ?1)",
            rusqlite::params![team_id.encode()],
        )?;
    }
    assert!(
        alice.refresh_team(&team_id).await.is_err(),
        "client must reject a truncated team SigChain after pinning the head"
    );

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_live_calendar_event_then_sync_is_not_author_counter_regression() -> anyhow::Result<()>
{
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv_owner) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let (_, inv_bob) = store.admin_create_invite(ServerRole::Ordinary, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("alice"),
        &server_url,
        &ca_pem,
        &inv_owner,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (bob, _) = ClientEngine::register_with_invite(
        &tmp.path().join("bob"),
        &server_url,
        &ca_pem,
        &inv_bob,
        "Bob",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;

    let team_id = alice.create_team("CalendarReplayTeam", "", "CR").await?;
    alice
        .add_team_member(&team_id, bob.user_id(), TeamRole::Write)
        .await?;
    bob.sync_space(SpaceId::Team(team_id)).await?;

    let rt_alice = encollab_client::RealtimeHandle::connect(alice.clone()).await?;
    let rt_bob = encollab_client::RealtimeHandle::connect(bob.clone()).await?;
    rt_alice.subscribe_space(SpaceId::Team(team_id));
    rt_bob.subscribe_space(SpaceId::Team(team_id));
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;

    let space = SpaceId::Team(team_id);
    let mut updates = bob.subscribe_ui_events();
    let start = bob.db.get_sync_cursor(&space)?;
    let requests = bob.transport.request_count();
    alice
        .upsert_calendar_event(
            SpaceId::Team(team_id),
            None,
            None,
            "LiveCalendarReplay",
            1_800_000_000_000,
            1_800_003_600_000,
            "UTC",
            None,
            -1,
            "",
            "",
        )
        .await?;

    let mut got_live = false;
    for _ in 0..40 {
        if bob
            .db
            .list_merged_calendar_events(&[])?
            .iter()
            .any(|e| e.title == "LiveCalendarReplay")
        {
            got_live = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        got_live,
        "Bob should receive the team calendar event live via mTLS WebSocket"
    );

    // A real mTLS session, warm verified keys, no HTTP reads for any delta.
    assert_eq!(bob.db.get_sync_cursor(&space)?, start + 1);
    assert_eq!(bob.transport.request_count(), requests);
    assert!(bob.fetch_decrypted_git_refs(team_id).await?.is_empty());
    let warm = bob.transport.request_count();
    alice.upload_file(space, "a.bin", "application/octet-stream", b"abc", None, false).await?;
    alice.replace_live_doc_crdt(space, "notes.md", "hello").await?;
    let id = alice.send_chat_message(space, "general", "push", None, None).await?;
    alice.react_chat_message(space, "general", &id, "👍", true).await?;
    alice.create_issue(team_id, "push", "Backlog", "medium", None, "", vec![], vec![]).await?;
    alice.create_git_repo(team_id, "demo", "").await?;
    alice.create_pull_request(team_id, "demo", "update", "", "test", "main").await?;
    let oid = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    assert!(alice.push_encrypted_git_pack(team_id, "demo", "refs/heads/main",
        oid, b"opaque", &[], 0).await?.accepted);
    for expected in ["calendar", "files", "files", "message", "message", "issue", "repo", "pr", "git_ref"] {
        let update = tokio::time::timeout(std::time::Duration::from_secs(5), updates.recv()).await??;
        assert!(matches!(update.kind.as_str(), "space_change" | "chat_message"), "{update:?}");
        let data = update.payload.unwrap();
        assert!(!data.contains("wrapped_fek") && !data.contains("pack_blobs"));
        assert!(data.contains(&format!(r#""type":"{expected}""#)), "{data}");
    }
    assert_eq!(bob.db.get_sync_cursor(&space)?, start + 8);
    assert_eq!(bob.fetch_decrypted_git_refs(team_id).await?[0].1.target_oid, oid);
    assert_eq!(bob.transport.request_count(), warm);
    assert!(updates.try_recv().is_err());
    // A lost stream must expire its ref snapshot and recover the log gap
    // on resubscription even if the server has nothing more to broadcast.
    rt_bob.close();
    tokio::task::yield_now().await;
    alice.send_chat_message(space, "general", "while offline", None, None).await?;
    let next_oid = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    assert!(alice.push_encrypted_git_pack(team_id, "demo", "refs/heads/main",
        next_oid, b"new", &[], 1).await?.accepted);
    let rt_bob = encollab_client::RealtimeHandle::connect(bob.clone()).await?;
    rt_bob.subscribe_space(space);
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while bob.db.get_sync_cursor(&space).unwrap() < start + 9 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }).await?;
    assert_eq!(bob.fetch_decrypted_git_refs(team_id).await?[0].1.target_oid, next_oid);
    assert!(bob.db.list_messages(&space, "general", 20)?.iter().any(|m| m.body_md == "while offline"));
    let (_applied, rejected) = bob.sync_space(SpaceId::Team(team_id)).await?;
    let alerts = bob.db.list_security_alerts()?;
    assert_eq!(
        rejected, 0,
        "re-sync after live calendar apply rejected events: {alerts:?}"
    );
    assert!(
        alerts
            .iter()
            .all(|a| !a.message.contains("author counter regression")),
        "live calendar apply + sync recorded false regression alerts: {alerts:?}"
    );

    rt_alice.close();
    rt_bob.close();
    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_local_api_raw_file_upload_streams_past_default_body_limit() -> anyhow::Result<()> {
    use axum::body::Body;
    use axum::http::{header, Request, StatusCode};
    use tower::ServiceExt;

    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("alice"),
        &server_url,
        &ca_pem,
        &inv,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let space = SpaceId::Personal(alice.user_id());
    let app = encollab_client::build_web_ui_router(alice.clone());

    // Exceed Axum's default 2 MiB buffered-body limit and the transfer window.
    // Distinct chunk contents and a short tail detect reordered or missing chunks.
    const MIB: usize = 1024 * 1024;
    let payload: Vec<u8> = (0..17 * MIB + 37)
        .map(|i| (i / MIB) as u8 ^ (i % 251) as u8)
        .collect();
    let upload = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("/api/spaces/{}/files", space.as_str_id()))
                .header(header::CONTENT_TYPE, "application/octet-stream")
                .header("x-encollab-path", "docs/large%20stream.bin")
                .body(Body::from(payload.clone()))?,
        )
        .await?;
    assert_eq!(upload.status(), StatusCode::OK);
    let upload_body = axum::body::to_bytes(upload.into_body(), 16 * 1024).await?;
    let upload_text = String::from_utf8(upload_body.to_vec())?;
    assert!(upload_text.contains("version_id"), "{upload_text}");

    let path = "docs/large stream.bin";
    let rec = alice.db.get_file_record(&space, path)?.unwrap();
    let chunks = encollab_client::local_db::decode_chunks_json(&rec.chunks_json)?;
    assert_eq!(chunks.len(), 18);
    assert_eq!(chunks.last().unwrap().plaintext_len, 37);

    let data_dir = tmp.path().join("alice");
    let cache_dir = data_dir.join("file-chunk-cache");
    let hash = chunks[0].blob_hash.to_hex();
    let cached_blob = cache_dir.join(space.as_str_id()).join(&hash);
    let blobs = server_dir.join("blobs");
    let hidden_blobs = server_dir.join("blobs-hidden");
    let blob_path = blobs
        .join(&hash[..2])
        .join(&hash[2..4])
        .join(&hash);
    let ciphertext = std::fs::read(&blob_path)?;
    assert_eq!(std::fs::read(&cached_blob)?, ciphertext);

    // Uploaded ciphertext is cached and persists across ClientEngine opens.
    std::fs::rename(&blobs, &hidden_blobs)?;
    let upload_reader = ClientEngine::open_existing(
        &data_dir,
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )?;
    assert_eq!(upload_reader.download_file(space, path).await?.1, payload);
    drop(upload_reader);
    std::fs::rename(&hidden_blobs, &blobs)?;

    // Force a cold read. Corrupt a server blob and make sure the client fails
    // rather than caching unauthenticated data.
    std::fs::remove_dir_all(&cache_dir)?;
    let reader = ClientEngine::open_existing(
        &data_dir,
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )?;
    let mut corrupt = ciphertext.clone();
    corrupt[0] ^= 0x80;
    std::fs::write(&blob_path, &corrupt)?;
    let err = reader.download_file(space, path).await.unwrap_err();
    assert!(err.to_string().contains("blob integrity mismatch"), "{err}");
    std::fs::write(&blob_path, &ciphertext)?;

    let (mime, downloaded) = reader.download_file(space, path).await?;
    assert_eq!(mime, "application/octet-stream");
    assert_eq!(downloaded, payload);

    // A corrupted local cache entry must be detected, evicted and refetched.
    std::fs::write(&cached_blob, &corrupt)?;
    assert_eq!(reader.download_file(space, path).await?.1, payload);
    assert_eq!(std::fs::read(&cached_blob)?, ciphertext);
    drop(reader);

    // Make server blobs unavailable while leaving metadata intact. A client
    // reopened with an empty cache fails; one reopened with the disk cache works.
    std::fs::rename(&blobs, &hidden_blobs)?;
    let hidden_cache = data_dir.join("file-chunk-cache-hidden");
    std::fs::rename(&cache_dir, &hidden_cache)?;
    let cold_reader = ClientEngine::open_existing(
        &data_dir,
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )?;
    assert!(cold_reader.download_file(space, path).await.is_err());
    drop(cold_reader);
    std::fs::rename(&hidden_cache, &cache_dir)?;

    let reader = ClientEngine::open_existing(
        &data_dir,
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )?;
    let preview = encollab_client::build_web_ui_router(reader.clone())
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/spaces/{}/file_raw?path=docs%2Flarge%20stream.bin",
                    space.as_str_id()
                ))
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(preview.status(), StatusCode::OK);
    assert_eq!(
        preview.headers().get(header::CACHE_CONTROL).unwrap(),
        "no-store"
    );
    let preview_bytes = axum::body::to_bytes(preview.into_body(), payload.len()).await?;
    assert_eq!(preview_bytes.as_ref(), payload.as_slice());
    std::fs::rename(&hidden_blobs, &blobs)?;

    // A replacement at the same virtual path must resolve its new manifest.
    let replacement = b"new file version";
    alice
        .upload_file(
            space,
            path,
            "application/octet-stream",
            replacement,
            Some(rec.version_id),
            false,
        )
        .await?;
    assert_eq!(reader.download_file(space, path).await?.1, replacement);

    // An empty file still has a valid authenticated empty chunk.
    alice
        .upload_file(space, "empty.bin", "application/octet-stream", &[], None, false)
        .await?;
    assert!(reader.download_file(space, "empty.bin").await?.1.is_empty());

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_mtls_http_reuses_connection_and_calendar_returns_local_first() -> anyhow::Result<()> {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("alice"),
        &server_url,
        &ca_pem,
        &inv,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;

    let after_register = running.connections_accepted();
    alice.list_my_teams().await?;
    alice.list_my_teams().await?;
    alice.list_my_teams().await?;
    let after_reuse = running.connections_accepted();
    assert!(
        after_reuse <= after_register + 1,
        "HTTP RPCs should reuse one TLS connection, accepted {after_register} -> {after_reuse}"
    );

    let team_id = alice.create_team("SpeedTeam", "Desc", "SPD").await?;
    let space = SpaceId::Team(team_id);
    alice
        .upsert_calendar_event(
            space,
            None,
            None,
            "Standup",
            1_700_000_000_000,
            1_700_003_600_000,
            "UTC",
            None,
            30,
            "",
            "",
        )
        .await?;

    let app = encollab_client::build_web_ui_router(alice.clone());
    let started = std::time::Instant::now();
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/calendar/merged")
                .body(Body::empty())?,
        )
        .await?;
    let elapsed = started.elapsed();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = axum::body::to_bytes(resp.into_body(), 1024 * 1024).await?;
    let body_str = String::from_utf8_lossy(&body);
    assert!(
        body_str.contains("Standup"),
        "unexpected calendar body: {body_str}"
    );
    assert!(
        elapsed < std::time::Duration::from_millis(250),
        "calendar GET should return local events immediately, took {elapsed:?}"
    );

    let teams = app
        .oneshot(Request::builder().uri("/api/teams").body(Body::empty())?)
        .await?;
    assert_eq!(teams.status(), StatusCode::OK);
    let teams_body = axum::body::to_bytes(teams.into_body(), 1024 * 1024).await?;
    let teams_str = String::from_utf8_lossy(&teams_body);
    assert!(
        teams_str.contains("SpeedTeam"),
        "unexpected /api/teams body: {teams_str}"
    );

    running.shutdown();
    Ok(())
}

async fn wait_for_team_members_refresh(engine: &ClientEngine, team_id: encollab_crypto::TeamId) {
    let started = std::time::Instant::now();
    let mut saw_inflight = false;
    loop {
        let inflight = engine.team_members_refresh_in_flight(&team_id);
        if inflight {
            saw_inflight = true;
        } else if saw_inflight {
            return;
        } else if started.elapsed() >= std::time::Duration::from_millis(400) {
            // Refresh never appeared in-flight: it finished before we observed it,
            // or a concurrent caller coalesced this request.
            return;
        }
        if started.elapsed() >= std::time::Duration::from_secs(3) {
            panic!("background team members refresh did not finish");
        }
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
}

fn drain_ui_events(
    rx: &mut tokio::sync::broadcast::Receiver<encollab_client::engine::UiPushEvent>,
) -> Vec<encollab_client::engine::UiPushEvent> {
    let mut out = Vec::new();
    loop {
        match rx.try_recv() {
            Ok(ev) => out.push(ev),
            Err(tokio::sync::broadcast::error::TryRecvError::Empty) => break,
            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::TryRecvError::Closed) => break,
        }
    }
    out
}

fn membership_or_event_notes(
    events: &[encollab_client::engine::UiPushEvent],
    team_id: &str,
) -> Vec<String> {
    events
        .iter()
        .filter(|ev| {
            ev.space_id == team_id && (ev.kind == "membership_changed" || ev.kind == "event")
        })
        .map(|ev| ev.kind.clone())
        .collect()
}

#[tokio::test]
async fn test_team_members_refresh_notifies_only_when_membership_or_epoch_changes(
) -> anyhow::Result<()> {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let (_, inv_owner) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let (_, inv_bob) = store.admin_create_invite(ServerRole::Ordinary, 1, None)?;
    let (_, inv_carol) = store.admin_create_invite(ServerRole::Ordinary, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite_opt_ca(
        &tmp.path().join("alice"),
        &server_url,
        None,
        &inv_owner,
        "Alice",
        "",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (bob, _) = ClientEngine::register_with_invite_opt_ca(
        &tmp.path().join("bob"),
        &server_url,
        None,
        &inv_bob,
        "Bob",
        "",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (carol, _) = ClientEngine::register_with_invite_opt_ca(
        &tmp.path().join("carol"),
        &server_url,
        None,
        &inv_carol,
        "Carol",
        "",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;

    let team_id = alice.create_team("NotifyTeam", "", "NTF").await?;
    alice
        .add_team_member(&team_id, bob.user_id(), TeamRole::Write)
        .await?;
    let team_str = team_id.encode();
    let members_uri = format!("/api/teams/{team_str}/members");
    let space_members_uri = format!("/api/spaces/{team_str}/members");

    // Populate Bob's cache with a cold fetch (no background notify on this path).
    let bob_app = encollab_client::build_web_ui_router(bob.clone());
    let cold = bob_app
        .clone()
        .oneshot(Request::builder().uri(&members_uri).body(Body::empty())?)
        .await?;
    assert_eq!(cold.status(), StatusCode::OK);

    let mut ui_rx = bob.subscribe_ui_events();

    // Cache hit + unchanged remote state must not emit a UI notification.
    let cached = bob_app
        .clone()
        .oneshot(Request::builder().uri(&members_uri).body(Body::empty())?)
        .await?;
    assert_eq!(cached.status(), StatusCode::OK);
    wait_for_team_members_refresh(&bob, team_id).await;
    let unchanged = drain_ui_events(&mut ui_rx);
    assert!(
        membership_or_event_notes(&unchanged, &team_str).is_empty(),
        "unchanged team members refresh must not notify UI, got {unchanged:?}"
    );

    let space_cached = bob_app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&space_members_uri)
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(space_cached.status(), StatusCode::OK);
    wait_for_team_members_refresh(&bob, team_id).await;
    let space_unchanged = drain_ui_events(&mut ui_rx);
    assert!(
        membership_or_event_notes(&space_unchanged, &team_str).is_empty(),
        "unchanged space members refresh must not notify UI, got {space_unchanged:?}"
    );

    // Concurrent members fetches for the same team should share one background refresh.
    let first = bob_app
        .clone()
        .oneshot(Request::builder().uri(&members_uri).body(Body::empty())?);
    let second = bob_app.clone().oneshot(
        Request::builder()
            .uri(&space_members_uri)
            .body(Body::empty())?,
    );
    let (first, second) = tokio::join!(first, second);
    assert_eq!(first?.status(), StatusCode::OK);
    assert_eq!(second?.status(), StatusCode::OK);
    wait_for_team_members_refresh(&bob, team_id).await;
    let concurrent = drain_ui_events(&mut ui_rx);
    assert!(
        membership_or_event_notes(&concurrent, &team_str).is_empty(),
        "coalesced unchanged refreshes must not notify UI, got {concurrent:?}"
    );

    // Membership change: Alice adds Carol. Bob's cached snapshot is stale.
    alice
        .add_team_member(&team_id, carol.user_id(), TeamRole::Write)
        .await?;
    let stale = bob_app
        .clone()
        .oneshot(Request::builder().uri(&members_uri).body(Body::empty())?)
        .await?;
    assert_eq!(stale.status(), StatusCode::OK);
    wait_for_team_members_refresh(&bob, team_id).await;
    let after_add = drain_ui_events(&mut ui_rx);
    assert!(
        after_add
            .iter()
            .any(|ev| ev.kind == "membership_changed" && ev.space_id == team_str),
        "changed membership must emit membership_changed, got {after_add:?}"
    );
    assert!(
        after_add.iter().all(|ev| ev.kind != "event"),
        "members refresh must not emit generic event notifications, got {after_add:?}"
    );

    // Follow-up fetch after the cache caught up must stay quiet.
    let caught_up = bob_app
        .clone()
        .oneshot(Request::builder().uri(&members_uri).body(Body::empty())?)
        .await?;
    assert_eq!(caught_up.status(), StatusCode::OK);
    wait_for_team_members_refresh(&bob, team_id).await;
    let after_catch_up = drain_ui_events(&mut ui_rx);
    assert!(
        membership_or_event_notes(&after_catch_up, &team_str).is_empty(),
        "post-change unchanged refresh must not notify UI, got {after_catch_up:?}"
    );

    // Epoch change: removing Carol rotates the team PTK.
    alice.remove_team_member(&team_id, carol.user_id()).await?;
    let stale_epoch = bob_app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&space_members_uri)
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(stale_epoch.status(), StatusCode::OK);
    wait_for_team_members_refresh(&bob, team_id).await;
    let after_remove = drain_ui_events(&mut ui_rx);
    assert!(
        after_remove
            .iter()
            .any(|ev| ev.kind == "membership_changed" && ev.space_id == team_str),
        "changed epoch/membership must emit membership_changed, got {after_remove:?}"
    );

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn test_repo_create_replay_concurrency_and_counter_recovery() -> anyhow::Result<()>
{
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv_owner) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let (_, inv_bob) = store.admin_create_invite(ServerRole::Ordinary, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store.clone()).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("alice"),
        &server_url,
        &ca_pem,
        &inv_owner,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (bob, _) = ClientEngine::register_with_invite(
        &tmp.path().join("bob"),
        &server_url,
        &ca_pem,
        &inv_bob,
        "Bob",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;

    let team_id = alice.create_team("RepoRaceTeam", "", "CR").await?;
    alice
        .add_team_member(&team_id, bob.user_id(), TeamRole::Write)
        .await?;
    bob.sync_space(SpaceId::Team(team_id)).await?;

    let space = SpaceId::Team(team_id);
    let (_, before, _) = store.fetch_events(&alice.user_id(), &space, 0, 1)?;
    let (a, b) = tokio::join!(
        alice.create_git_repo(team_id, "backend", "first"),
        alice.create_git_repo(team_id, "backend", "double submit"),
    );
    let id = a?;
    assert_eq!(id, b?);
    let (events, after, _) = store.fetch_events(&alice.user_id(), &space, before, 10)?;
    assert_eq!(after, before + 1);
    assert_eq!(events.len(), 1);
    assert!(!alice.verify_and_apply_event(&events[0]).await?);
    assert!(store.append_events(&alice.user_id(), &alice.device_id(), &space, events).is_err());

    // Bob hasn't seen Alice's create yet. Both replicas must converge on one row.
    bob.create_git_repo(team_id, "backend", "other device").await?;
    for engine in [&alice, &bob] {
        assert_eq!(engine.sync_space(space).await?.1, 0);
        assert_eq!(engine.db.list_git_repos(&space)?.len(), 1);
    }
    assert_eq!(alice.db.list_git_repos(&space)?[0].repo_id, bob.db.list_git_repos(&space)?[0].repo_id);

    // Interrupt the local commit after the server has accepted the append.
    // Retrying must recover the original repo, not append another create.
    let db = rusqlite::Connection::open(tmp.path().join("alice/local.sqlite"))?;
    db.execute_batch("CREATE TRIGGER fail_projection BEFORE INSERT ON git_repos
                      BEGIN SELECT RAISE(ABORT, 'interrupted projection'); END;")?;
    let (_, start, _) = store.fetch_events(&alice.user_id(), &space, 0, 1)?;
    assert!(alice.create_git_repo(team_id, "recovered", "").await.is_err());
    assert!(alice.sync_space(space).await.is_err());
    assert_eq!(alice.db.get_sync_cursor(&space)?, start);
    db.execute_batch("DROP TRIGGER fail_projection;")?;
    alice.create_git_repo(team_id, "recovered", "").await?;
    let (_, end, _) = store.fetch_events(&alice.user_id(), &space, 0, 1)?;
    assert_eq!(end, start + 1);
    assert_eq!(alice.db.list_git_repos(&space)?.len(), 2);

    let (chat, file, repo, sync) = tokio::join!(
        alice.send_chat_message(space, "general", "concurrent", None, None),
        alice.upload_file(space, "race.md", "text/markdown", b"hello", None, true),
        alice.create_git_repo(team_id, "third", ""),
        alice.sync_space(space),
    );
    chat?;
    file?;
    repo?;
    assert_eq!(sync?.1, 0);
    let (tail, _, _) = store.fetch_events(&alice.user_id(), &space, end, 100)?;
    assert!(tail.len() >= 4);
    for pair in tail.windows(2) {
        assert_eq!(pair[0].header.author_seq + 1, pair[1].header.author_seq);
    }
    for engine in [&alice, &bob] {
        assert_eq!(engine.sync_space(space).await?.1, 0);
        assert_eq!(engine.db.list_git_repos(&space)?.len(), 3);
        assert!(engine.db.list_security_alerts()?.iter().all(|a| !a.message.contains("author counter")));
    }
    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn accepted_contacts_follow_pairing_and_personal_replay() -> anyhow::Result<()> {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;
    use encollab_client::web_ui::build_web_ui_router;

    let dir = TempDir::new()?;
    let root = dir.path();
    let store = ServerStore::open(&root.join("server"), &["localhost".into()])?;
    let ca = store.ca_cert_pem().to_string();
    let (_, invite) = store.admin_create_invite(ServerRole::Ordinary, 2, None)?;
    let running = spawn_server("127.0.0.1:0".parse()?, store.clone()).await?;
    let server = format!("https://localhost:{}", running.local_addr.port());
    let local = "http://127.0.0.1:8080/";
    let (alice, _) = ClientEngine::register_with_invite(&root.join("alice"), &server,
        &ca, &invite, "AliceContactSentinel", "pass", local.into()).await?;
    let (bob, _) = ClientEngine::register_with_invite(&root.join("bob"), &server,
        &ca, &invite, "BobContactSentinel", "pass", local.into()).await?;
    let earlier = bob.provision_new_device(&root.join("earlier"), "pass", local.into()).await?;
    alice.send_contact_request(bob.user_id(), "private note", false, None).await?;
    bob.pull_inbox().await?;
    assert!(!bob.db.get_contact(&alice.user_id())?.unwrap().accepted);

    let accept = Request::post("/api/contacts/accept").header("content-type","application/json")
        .body(Body::from(format!(r#"{{"target_user_id":"{}","display_name":"AliceContactSentinel"}}"#,
            alice.user_id().encode())))?;
    assert!(build_web_ui_router(bob.clone()).oneshot(accept).await?.status().is_success());
    alice.pull_inbox().await?;
    assert!(alice.db.get_contact(&bob.user_id())?.unwrap().accepted);

    // Also cover contacts saved before the upgrade and an unaccepted request.
    let legacy = encollab_crypto::UserId([4;32]);
    let pending = encollab_crypto::UserId([5;32]);
    bob.db.upsert_contact(&legacy, "LegacyContactSentinel", true, "Accepted")?;
    bob.db.upsert_contact(&pending, "Pending", false, "request")?;
    let new_dir = root.join("new");
    let (request, _) = ClientEngine::create_pairing_request(&new_dir, &server, &ca, bob.user_id()).await?;
    let (_, approval) = bob.approve_pairing_request(&request).await?;
    let linked = ClientEngine::complete_pairing_request(&new_dir, &server, &ca, &approval,
        "pass", local.into())?;
    // The new device can send a DM before its first background sync.
    assert_eq!(linked.db.get_contact(&legacy)?.unwrap().display_name, "LegacyContactSentinel");
    assert!(linked.db.get_contact(&pending)?.is_none());
    let dm = Request::post("/api/direct").header("content-type","application/json")
        .body(Body::from(format!(r#"{{"peer":"{}","profile":false,"text":"hello","name":""}}"#,
            alice.user_id().encode())))?;
    assert!(build_web_ui_router(linked.clone()).oneshot(dm).await?.status().is_success());

    let space = SpaceId::Personal(bob.user_id());
    bob.sync_accepted_contacts().await?;
    let (_, head, _) = store.fetch_events(&bob.user_id(), &space, 0, 100)?;
    for device in [&earlier, &linked] {
        assert_eq!(device.sync_space(space).await?.1, 0);
        device.sync_accepted_contacts().await?;
        let contact = device.db.get_contact(&alice.user_id())?.unwrap();
        assert!(contact.accepted);
        assert_eq!(contact.display_name, "AliceContactSentinel");
        assert!(device.db.get_contact(&legacy)?.unwrap().accepted);
        assert!(device.db.get_contact(&pending)?.is_none());
        assert_eq!(device.db.list_contacts()?.len(), 3);
    }
    assert_eq!(store.fetch_events(&bob.user_id(), &space, 0, 100)?.1, head);
    assert_no_plaintext_on_server(&root.join("server"), &["AliceContactSentinel","LegacyContactSentinel"]);
    Ok(())
}

#[tokio::test]
async fn dual_stack_quic_first_and_tcp_http2() -> anyhow::Result<()> {
    use encollab_client::{HttpTransport, MtlsClient};

    let tmp = TempDir::new()?;
    let store = ServerStore::open(
        &tmp.path().join("server"),
        &[
            "localhost".to_string(),
            "127.0.0.1".to_string(),
            "::1".to_string(),
        ],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let running = spawn_server("[::]:0".parse::<SocketAddr>()?, store).await?;
    let port = running.local_addr.port();

    assert!(
        running.listen_addrs.iter().any(|a| a.is_ipv4()),
        "dual-stack default must listen on IPv4, got {:?}",
        running.listen_addrs
    );
    assert!(
        running.listen_addrs.iter().any(|a| a.is_ipv6()),
        "dual-stack default must listen on IPv6, got {:?}",
        running.listen_addrs
    );

    let v4 = MtlsClient::new(&format!("https://127.0.0.1:{port}"), &ca_pem, None)?;
    let health_v4 = v4.get_bytes("/v1/health").await?;
    assert_eq!(health_v4, b"ok");
    assert_eq!(v4.active_transport(), Some(HttpTransport::Http3));

    let v6 = MtlsClient::new(&format!("https://[::1]:{port}"), &ca_pem, None)?;
    let health_v6 = v6.get_bytes("/v1/health").await?;
    assert_eq!(health_v6, b"ok");
    assert_eq!(v6.active_transport(), Some(HttpTransport::Http3));

    let tcp = MtlsClient::new(&format!("https://127.0.0.1:{port}"), &ca_pem, None)?.with_tcp_only();
    let health_tcp = tcp.get_bytes("/v1/health").await?;
    assert_eq!(health_tcp, b"ok");
    assert_eq!(tcp.active_transport(), Some(HttpTransport::Http2));

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn explicit_ipv4_and_ipv6_bind_listens_on_both() -> anyhow::Result<()> {
    use encollab_client::MtlsClient;

    let tmp = TempDir::new()?;
    let store = ServerStore::open(
        &tmp.path().join("server"),
        &[
            "localhost".to_string(),
            "127.0.0.1".to_string(),
            "::1".to_string(),
        ],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let running = spawn_server_on(
        &[
            "0.0.0.0:0".parse::<SocketAddr>()?,
            "[::]:0".parse::<SocketAddr>()?,
        ],
        store,
    )
    .await?;
    let port = running.local_addr.port();

    assert!(
        running.listen_addrs.iter().any(|a| a.is_ipv4() && a.port() == port),
        "explicit dual bind must listen on IPv4, got {:?}",
        running.listen_addrs
    );
    assert!(
        running.listen_addrs.iter().any(|a| a.is_ipv6() && a.port() == port),
        "explicit dual bind must listen on IPv6, got {:?}",
        running.listen_addrs
    );

    let v4 = MtlsClient::new(&format!("https://127.0.0.1:{port}"), &ca_pem, None)?;
    assert_eq!(v4.get_bytes("/v1/health").await?, b"ok");
    let v6 = MtlsClient::new(&format!("https://[::1]:{port}"), &ca_pem, None)?;
    assert_eq!(v6.get_bytes("/v1/health").await?, b"ok");

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn offline_recovery() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, inv_owner) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let (_, inv_bob) = store.admin_create_invite(ServerRole::Ordinary, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());

    let (mut alice, _) = ClientEngine::register_with_invite(
        &tmp.path().join("alice"),
        &server_url,
        &ca_pem,
        &inv_owner,
        "Alice",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;
    let (bob, _) = ClientEngine::register_with_invite(
        &tmp.path().join("bob"),
        &server_url,
        &ca_pem,
        &inv_bob,
        "Bob",
        "p",
        "http://127.0.0.1:8080/".to_string(),
    )
    .await?;

    let team_id = alice.create_team("GitTeam", "", "GIT").await?;
    alice
        .add_team_member(&team_id, bob.user_id(), TeamRole::Write)
        .await?;
    alice
        .create_git_repo(team_id, "top-secret-repo", "")
        .await?;

    let space = SpaceId::Team(team_id);
    let dir = tmp.path().join("alice");
    let cursor = alice.db.get_sync_cursor(&space)?;
    let offline = || {
        encollab_client::MtlsClient::new("https://127.0.0.1:0", &ca_pem, None)
            .map(|c| std::sync::Arc::new(c.with_tcp_only()))
    };
    alice.transport = offline()?;
    alice.edit_live_doc(space, "doc", 0, 0, "local").await?;
    let bytes = vec![42; 2_100_000];
    alice
        .upload_file(
            space,
            "offline.bin",
            "application/octet-stream",
            &bytes,
            None,
            false,
        )
        .await?;
    assert_eq!(alice.db.get_sync_cursor(&space)?, cursor);
    assert_eq!(alice.pending_count()?, 2);
    drop(alice);
    // The disposable download cache is not the durable upload queue.
    std::fs::rename(dir.join("file-chunk-cache"),dir.join("old-cache"))?;
    let mut alice = ClientEngine::open_existing(&dir, "p", String::new())?;
    alice.transport = offline()?;
    assert_eq!(alice.download_file(space, "offline.bin").await?.1, bytes);
    assert_eq!(
        alice.edit_live_doc(space, "doc", 5, 0, " edits").await?,
        "local edits"
    );
    let alice_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let alice_http_addr = alice_listener.local_addr()?;
    let alice_app = encollab_client::build_web_ui_router(alice.clone());
    let alice_srv = tokio::spawn(async move {
        let _ = axum::serve(alice_listener, alice_app).await;
    });

    async fn run_git(dir: &Path, args: &[&str]) -> anyhow::Result<()> {
        let out = tokio::process::Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .await?;
        if !out.status.success() {
            anyhow::bail!(
                "git {:?} failed:\nstdout: {}\nstderr: {}",
                args,
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        Ok(())
    }

    // Alice creates a real git repository, commits a secret file, and pushes via standard `git push`!
    let work_alice = tmp.path().join("work_alice");
    std::fs::create_dir_all(&work_alice)?;
    run_git(&work_alice, &["init", "-b", "main"]).await?;
    run_git(&work_alice, &["config", "user.name", "anon-alice"]).await?;
    run_git(
        &work_alice,
        &["config", "user.email", "anon@encollab.invalid"],
    )
    .await?;
    std::fs::write(
        work_alice.join("secret.rs"),
        "fn main() { println!(\"GitSentinelCode99\"); }\n",
    )?;
    run_git(&work_alice, &["add", "secret.rs"]).await?;
    run_git(
        &work_alice,
        &["commit", "-m", "Offline commit"],
    )
    .await?;

    let alice_remote = format!(
        "http://{}/git/{}/top-secret-repo.git",
        alice_http_addr,
        team_id.encode()
    );
    run_git(&work_alice, &["remote", "add", "origin", &alice_remote]).await?;
    run_git(&work_alice, &["push", "-u", "origin", "main"]).await?;

    assert_eq!(alice.pending_count()?, 4);
    assert!(
        !storage_action(
            &alice,
            &format!(
                r#"{{"op":"clear","kind":"git","space":"{}","name":"top-secret-repo"}}"#,
                team_id.encode()
            )
        )
        .await?
    );
    assert!(storage_action(&alice, r#"{"op":"compact"}"#).await?);
    assert!(storage_action(&alice, r#"{"op":"clear_downloads"}"#).await?);
    assert_eq!(alice.pending_count()?, 4);
    alice_srv.abort();
    let _ = alice_srv.await;
    drop(alice);
    let alice = ClientEngine::open_existing(&dir, "p", String::new())?;
    // Simulate a successful append whose reply never reached the client.
    let queued: Vec<u8> = rusqlite::Connection::open(dir.join("local.sqlite"))?.query_row(
        "SELECT event FROM outbox ORDER BY counter LIMIT 1",
        [],
        |row| row.get(0),
    )?;
    let _: encollab_proto::AppendEventsResponse = alice
        .transport
        .post_cbor(
            "/v1/sync/append",
            &encollab_proto::AppendEventsRequest {
                space_id: space,
                events: vec![encollab_crypto::from_cbor(&queued)?],
            },
        )
        .await?;
    drop(alice);
    let alice = ClientEngine::open_existing(&dir, "p", String::new())?;
    alice.spawn_reminder_loop(|| true);
    tokio::time::timeout(std::time::Duration::from_secs(60), async {
        while alice.pending_count().unwrap() != 0 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }).await?;
    assert_eq!(alice.pending_count()?, 0);
    alice.retry_outbox().await?;
    assert_eq!(alice.db.get_sync_cursor(&space)?, cursor + 3);
    bob.sync_space(space).await?;
    assert_eq!(
        bob.db.get_live_doc(&space, "doc")?.unwrap().1,
        "local edits"
    );
    assert_eq!(bob.download_file(space, "offline.bin").await?.1, bytes);
    let file_action = |op: &str| {
        format!(
            r#"{{"op":"{op}","kind":"file","space":"{}","name":"offline.bin"}}"#,
            team_id.encode()
        )
    };
    assert!(storage_action(&bob, &file_action("pin")).await?);
    assert!(storage_action(&bob, r#"{"op":"settings","cache_mib":0,"dm_days":30}"#).await?);
    assert!(storage_action(&bob, r#"{"op":"clear_downloads"}"#).await?);
    {
        let mut reopened = ClientEngine::open_existing(&bob.data_dir, "p", String::new())?;
        reopened.transport = offline()?;
        assert_eq!(reopened.storage_report()?["cache_mib"], 0);
        assert_eq!(reopened.storage_report()?["dm_days"], 30);
        assert_eq!(reopened.download_file(space, "offline.bin").await?.1, bytes);
    }
    let cache = bob.data_dir.join("file-chunk-cache").join(team_id.encode());
    assert!(cache.read_dir()?.count() > 0);
    assert!(storage_action(&bob, &file_action("unpin")).await?);
    assert_eq!(cache.read_dir()?.count(), 0);
    let refs = bob.fetch_decrypted_git_refs(team_id).await?;
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].0.version, 1);
    assert_eq!(refs[0].1.ref_name, "refs/heads/main");
    Ok(())
}

#[tokio::test]
async fn offline_direct_restart_and_lost_receipt() -> anyhow::Result<()> {
    use encollab_client::{engine::DirectAction, MtlsClient};
    use encollab_crypto::from_cbor;
    use encollab_proto::{DirectQuery, DirectReceipt, DirectSend};
    let tmp = TempDir::new()?;
    let server_dir = tmp.path().join("server");
    let store = ServerStore::open(&server_dir, &["localhost".into(), "127.0.0.1".into()])?;
    let ca = store.ca_cert_pem().to_string();
    let (_, invite) = store.admin_create_invite(ServerRole::Owner, 2, None)?;
    let running = spawn_server("127.0.0.1:0".parse()?, store).await?;
    let url = format!("https://localhost:{}", running.local_addr.port());
    let dir = tmp.path().join("alice");
    let (mut alice, _) =
        ClientEngine::register_with_invite(&dir, &url, &ca, &invite, "Alice", "p", String::new())
            .await?;
    let (bob, _) = ClientEngine::register_with_invite(
        &tmp.path().join("bob"),
        &url,
        &ca,
        &invite,
        "Bob",
        "p",
        String::new(),
    )
    .await?;
    let a = alice.user_id();
    let b = bob.user_id();
    let history = |peer, attachment| DirectQuery {
        peer,
        attachment,
        after: 0,
        profile: false,
    };
    bob.send_direct(a, false, "short page".into(), String::new(), None)
        .await?;
    assert_eq!(alice.read_direct(history(b, None)).await?.len(), 1);
    alice.fetch_and_verify_user(&a).await?;
    let online = alice.transport.clone();
    let offline =
        std::sync::Arc::new(MtlsClient::new("https://127.0.0.1:0", &ca, None)?.with_tcp_only());
    alice.transport = offline.clone();
    let data = b"OfflineAttachmentSentinel".to_vec();
    let local = alice
        .send_direct(
            b,
            false,
            "OfflineDirectSentinel".into(),
            "file".into(),
            Some(data.clone()),
        )
        .await?;
    assert_eq!(alice.pending_count()?, 1);
    assert!(local >= 1 << 52);
    drop(alice);

    let mut alice = ClientEngine::open_existing(&dir, "p", String::new())?;
    alice.transport = offline;
    let rows = alice.read_direct(history(b, None)).await?;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].2.text, "short page");
    assert_eq!(rows[1].0, local);
    assert_eq!(rows[1].2.text, "OfflineDirectSentinel");
    assert_eq!(
        alice.read_direct(history(b, Some(local))).await?[0]
            .3
            .as_ref(),
        Some(&data)
    );
    alice
        .send_direct_action(
            b,
            false,
            "edit".into(),
            String::new(),
            None,
            Some(DirectAction::Edit { target: local }),
        )
        .await?;
    alice
        .send_direct_action(
            b,
            false,
            "reply".into(),
            String::new(),
            None,
            Some(DirectAction::Reply {
                target: local,
                also: false,
            }),
        )
        .await?;
    assert_eq!(alice.pending_count()?, 3);
    rusqlite::Connection::open(dir.join("local.sqlite"))?
        .execute("UPDATE dm_age SET saved=0", [])?;
    assert!(storage_action(&alice, r#"{"op":"settings","cache_mib":5,"dm_days":1}"#).await?);
    assert_eq!(alice.read_direct(history(b, None)).await?.len(), 4);
    drop(alice);

    // Deliver the saved request without recording its response on the sender.
    let (req, file): (Vec<u8>, Vec<u8>) = rusqlite::Connection::open(dir.join("local.sqlite"))?
        .query_row(
            "SELECT request,file FROM dm_local WHERE server_id IS NULL ORDER BY local_id LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
    let mut req: DirectSend = from_cbor(&req)?;
    req.attachment = Some(from_cbor(&file)?);
    let receipt: DirectReceipt = online.post_cbor("/v1/direct/send", &req).await?;
    let alice = ClientEngine::open_existing(&dir, "p", String::new())?;
    alice.retry_outbox().await?;
    alice.retry_outbox().await?;
    assert_eq!(alice.pending_count()?, 0);
    assert!(storage_action(&alice, r#"{"op":"compact"}"#).await?);
    let cached: u64 = rusqlite::Connection::open(dir.join("local.sqlite"))?.query_row(
        "SELECT count(*) FROM dm_local",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(cached, 3);
    let received = bob.read_direct(history(a, None)).await?;
    assert_eq!(received.len(), 4);
    assert_eq!(received[1].0, receipt.id);
    assert_eq!(received[1].2.text, "OfflineDirectSentinel");
    assert!(matches!(received[2].2.action,Some(DirectAction::Edit{target}) if target==receipt.id));
    assert!(
        matches!(received[3].2.action,Some(DirectAction::Reply{target,..}) if target==receipt.id)
    );
    assert_eq!(
        bob.read_direct(history(a, Some(receipt.id))).await?[0]
            .3
            .as_ref(),
        Some(&data)
    );
    assert_no_plaintext_on_server(
        &server_dir,
        &["OfflineDirectSentinel", "OfflineAttachmentSentinel"],
    );
    running.shutdown();
    Ok(())
}

async fn storage_action(client: &ClientEngine, body: &str) -> anyhow::Result<bool> {
    use tower::ServiceExt;
    let response = encollab_client::build_web_ui_router(client.clone())
        .oneshot(
            axum::http::Request::post("/api/storage")
                .header("content-type", "application/json")
                .body(axum::body::Body::from(body.to_owned()))?,
        )
        .await?;
    Ok(response.status().is_success())
}

async fn append_fixture(
    root: &Path,
) -> anyhow::Result<(
    ClientEngine,
    encollab_server::RunningServer,
    std::sync::Arc<ServerStore>,
)> {
    let server_dir = root.join("server");
    let store = ServerStore::open(
        &server_dir,
        &["localhost".to_string(), "127.0.0.1".to_string()],
    )?;
    let ca_pem = store.ca_cert_pem().to_string();
    let (_, invite) = store.admin_create_invite(ServerRole::Owner, 1, None)?;
    let running = spawn_server("127.0.0.1:0".parse::<SocketAddr>()?, store.clone()).await?;
    let server_url = format!("https://localhost:{}", running.local_addr.port());
    let dir = root.join("alice");
    let (alice, _) = ClientEngine::register_with_invite(
        &dir,
        &server_url,
        &ca_pem,
        &invite,
        "Alice",
        "p",
        String::new(),
    )
    .await?;
    let space = SpaceId::Personal(alice.user_id());
    alice
        .send_chat_message(space, "general", "before drop", None, None)
        .await?;
    Ok((alice, running, store))
}

#[tokio::test]
async fn legacy_append_committed_before_crash() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let (mut alice, running, store) = append_fixture(tmp.path()).await?;
    let dir = tmp.path().join("alice");
    let space = SpaceId::Personal(alice.user_id());
    let ca_pem = store.ca_cert_pem().to_string();
    rusqlite::Connection::open(dir.join("local.sqlite"))?.execute(
        "INSERT OR IGNORE INTO pending_appends(space_id) VALUES (?1)",
        [space.as_str_id()],
    )?;
    let (epoch, key) = alice.get_space_current_key(space).await?;
    let counter = alice
        .db
        .get_author_seq(&space, &alice.device_id().encode())?
        + 1;
    let committed = SignedEncryptedEvent::create_signed(
        space,
        epoch,
        &key,
        HlcTimestamp::now(&alice.device_id(), None),
        alice.user_id(),
        &alice.device,
        vec![],
        0,
        counter,
        &EventPayload::ChatMessage {
            channel_id: "general".into(),
            message_id: "before-crash".into(),
            body_md: "server committed, client crashed".into(),
            reply_to: None,
            calendar_invite: None,
        },
    )?;
    store.append_events(
        &alice.user_id(),
        &alice.device_id(),
        &space,
        vec![committed],
    )?;
    alice.transport = std::sync::Arc::new(
        encollab_client::MtlsClient::new("https://127.0.0.1:0", &ca_pem, None)?.with_tcp_only(),
    );
    alice
        .send_chat_message(space, "general", "after leftover pending", None, None)
        .await?;
    assert_eq!(alice.pending_count()?, 1);
    assert!(alice
        .db
        .list_messages(&space, "general", 20)?
        .iter()
        .any(|m| m.body_md == "after leftover pending"));
    drop(alice);
    let alice = ClientEngine::open_existing(&dir, "p", String::new())?;
    assert_eq!(alice.sync_space(space).await?.1, 0);
    assert_eq!(alice.sync_space(space).await?, (0, 0));
    assert_eq!(alice.pending_count()?, 0);
    let (tail, _, _) = store.fetch_events(&alice.user_id(), &space, 0, 10)?;
    assert_eq!(tail.last().unwrap().header.author_seq, counter + 1);
    assert_eq!(alice.db.list_messages(&space, "general", 20)?.len(), 3);

    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn legacy_append_marker_cleared_after_sync() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let (alice, running, _store) = append_fixture(tmp.path()).await?;
    let dir = tmp.path().join("alice");
    let space = SpaceId::Personal(alice.user_id());
    rusqlite::Connection::open(dir.join("local.sqlite"))?.execute(
        "INSERT OR IGNORE INTO pending_appends(space_id) VALUES (?1)",
        [space.as_str_id()],
    )?;
    alice.sync_space(space).await?;
    let n: i64 = rusqlite::Connection::open(dir.join("local.sqlite"))?.query_row(
        "SELECT count(*) FROM pending_appends WHERE space_id=?",
        [space.as_str_id()],
        |r| r.get(0),
    )?;
    assert_eq!(n, 0);
    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn interrupted_append_survives_offline_restart() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let (alice, running, store) = append_fixture(tmp.path()).await?;
    let dir = tmp.path().join("alice");
    let space = SpaceId::Personal(alice.user_id());
    let ca_pem = store.ca_cert_pem().to_string();
    let db = rusqlite::Connection::open(dir.join("local.sqlite"))?;
    let before = alice.db.get_sync_cursor(&space)?;
    // Exercise both sides of the network boundary. A failed reservation
    // must prevent transmission. A failed projection must retain the bytes.
    db.execute_batch(
        "CREATE TRIGGER fail_stage BEFORE INSERT ON outbox
        BEGIN SELECT RAISE(ABORT,'stage interrupted'); END;",
    )?;
    assert!(alice
        .send_chat_message(space, "general", "not staged", None, None)
        .await
        .is_err());
    assert_eq!(
        store.fetch_events(&alice.user_id(), &space, 0, 1)?.1,
        before
    );
    db.execute_batch(
        "DROP TRIGGER fail_stage;
        CREATE TRIGGER fail_local BEFORE INSERT ON chat_messages
        BEGIN SELECT RAISE(ABORT,'projection interrupted'); END;",
    )?;
    assert!(alice
        .send_chat_message(space, "general", "committed", None, None)
        .await
        .is_err());
    db.execute_batch("DROP TRIGGER fail_local;")?;
    let (events, head, _) = store.fetch_events(&alice.user_id(), &space, before, 10)?;
    assert_eq!(head, before + 1);
    let bytes: Vec<u8> = db.query_row("SELECT event FROM outbox WHERE projected=0", [], |r| {
        r.get(0)
    })?;
    let staged: SignedEncryptedEvent = encollab_crypto::from_cbor(&bytes)?;
    assert_eq!(events[0].event_hash, staged.event_hash);
    assert_eq!(alice.db.get_sync_cursor(&space)?, before);
    drop(alice);
    let mut alice = ClientEngine::open_existing(&dir, "p", String::new())?;
    alice.transport = std::sync::Arc::new(
        encollab_client::MtlsClient::new("https://127.0.0.1:0", &ca_pem, None)?.with_tcp_only(),
    );
    alice
        .send_chat_message(space, "general", "next offline", None, None)
        .await?;
    alice
        .send_chat_message(space, "general", "last offline", None, None)
        .await?;
    assert_eq!(alice.pending_count()?, 3);
    assert_eq!(alice.db.list_messages(&space, "general", 20)?.len(), 4);
    drop(alice);

    let alice = ClientEngine::open_existing(&dir, "p", String::new())?;
    alice.retry_outbox().await?;
    assert_eq!(alice.pending_count()?, 0);
    assert_eq!(alice.sync_space(space).await?, (0, 0));
    let (events, head, _) = store.fetch_events(&alice.user_id(), &space, before, 10)?;
    assert_eq!(head, before + 3);
    assert_eq!(events[0].event_hash, staged.event_hash);
    for (offset, ev) in events.iter().enumerate() {
        assert_eq!(
            ev.header.author_seq,
            staged.header.author_seq + offset as u64
        );
    }
    assert_eq!(alice.db.list_messages(&space, "general", 20)?.len(), 4);
    assert!(alice.db.list_security_alerts()?.is_empty());

    // A normal server rejection cannot trap later edits behind it.
    store.set_storage_quota(&alice.user_id().encode(), 1)?;
    assert!(alice
        .send_chat_message(space, "general", "quota denied", None, None)
        .await
        .is_err());
    assert_eq!(alice.pending_count()?, 0);
    store.set_storage_quota(&alice.user_id().encode(), 0)?;
    alice
        .send_chat_message(space, "general", "after quota", None, None)
        .await?;
    assert_eq!(
        store.fetch_events(&alice.user_id(), &space, 0, 1)?.1,
        head + 1
    );
    running.shutdown();
    Ok(())
}

#[tokio::test]
async fn interrupted_append_retries_original_bytes_when_server_never_received_them(
) -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let (mut alice, running, store) = append_fixture(tmp.path()).await?;
    let space = SpaceId::Personal(alice.user_id());
    let before = alice.db.get_sync_cursor(&space)?;
    let dir = tmp.path().join("alice");
    let db = rusqlite::Connection::open(dir.join("local.sqlite"))?;
    // The network fails, then the process loses the local projection transaction.
    alice.transport = std::sync::Arc::new(
        encollab_client::MtlsClient::new("https://127.0.0.1:0", store.ca_cert_pem(), None)?
            .with_tcp_only(),
    );
    db.execute_batch(
        "CREATE TRIGGER interrupt BEFORE INSERT ON chat_messages
        BEGIN SELECT RAISE(ABORT,'interrupted'); END;",
    )?;
    assert!(alice
        .send_chat_message(space, "general", "unsent", None, None)
        .await
        .is_err());
    db.execute_batch("DROP TRIGGER interrupt;")?;
    assert_eq!(
        store.fetch_events(&alice.user_id(), &space, 0, 1)?.1,
        before
    );
    let bytes: Vec<u8> = db.query_row("SELECT event FROM outbox WHERE projected=0", [], |r| {
        r.get(0)
    })?;
    drop(alice);
    let alice = ClientEngine::open_existing(&dir, "p", String::new())?;
    alice.retry_outbox().await?;
    alice.retry_outbox().await?;
    assert_eq!(alice.pending_count()?, 0);
    let (mut events, head, _) = store.fetch_events(&alice.user_id(), &space, before, 10)?;
    assert_eq!(head, before + 1);
    events[0].seq = 0;
    assert_eq!(encollab_crypto::to_cbor(&events[0])?, bytes);
    assert_eq!(alice.db.list_messages(&space, "general", 20)?.len(), 2);
    running.shutdown();
    Ok(())
}
