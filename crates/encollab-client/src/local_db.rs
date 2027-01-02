use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use yrs::updates::decoder::Decode;
use yrs::{Doc, GetString, ReadTxn, StateVector, Text, Transact, Update};

use encollab_crypto::{Hash32, UserId};
use encollab_proto::{
    CalendarInviteDetails, ChannelNotificationMode, EventPayload, FileChunkRef, HlcTimestamp, IssueLinkRelation,
    IssueLinkTarget, IssueScalarField, PrReviewVerdict, PrState, RsvpStatus, SpaceId,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkspaceView {
    pub space_id: String,
    pub name: String,
    pub description: String,
    pub issue_prefix: String,
    pub kanban_columns: Vec<String>,
    pub issue_fields: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedIssueView {
    pub view_id: String,
    pub name: String,
    pub filter: serde_json::Value,
    pub list: serde_json::Value,
    pub author_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ContactView {
    pub user_id: String,
    pub display_name: String,
    pub accepted: bool,
    pub note: String,
    pub updated_at_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChannelView {
    pub space_id: String,
    pub channel_id: String,
    pub name: String,
    pub topic: String,
    pub notification_mode: ChannelNotificationMode,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatMessageView {
    pub space_id: String,
    pub channel_id: String,
    pub message_id: String,
    pub author_id: String,
    pub body_md: String,
    pub reply_to: Option<String>,
    pub calendar_invite: Option<CalendarInviteDetails>,
    pub timestamp_ms: i64,
    pub edited: bool,
    pub pinned: bool,
    pub also_in_channel: bool,
    pub reactions: Vec<(String, Vec<String>)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IssueView {
    pub space_id: String,
    pub issue_id: String,
    pub issue_key: String,
    pub title: String,
    pub description_md: String,
    pub status: String,
    pub priority: String,
    pub reporter_id: String,
    pub assignee_id: Option<String>,
    pub tags: Vec<String>,
    pub custom_fields: Vec<(String, String)>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct IssueSearchFilter {
    pub q: Option<String>,
    pub status: Option<String>,
    pub priority: Option<String>,
    pub assignee_id: Option<String>,
    pub reporter_id: Option<String>,
    pub tag: Option<String>,
    pub from_ms: Option<i64>,
    pub to_ms: Option<i64>,
    pub date_field: Option<String>, // "created" | "updated"
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IssueCommentView {
    pub comment_id: String,
    pub author_id: String,
    pub body_md: String,
    pub timestamp_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IssueActivityView {
    pub author_id: String,
    pub summary: String,
    pub timestamp_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IssueLinkView {
    pub link_id: String,
    pub direction: String,
    pub relation: String,
    pub target_kind: String,
    pub target_id: String,
    pub target_label: String,
    pub target_sublabel: String,
    pub target_meta_json: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CalendarEventView {
    pub space_id: String,
    pub event_id: String,
    pub invite_uid: Option<String>,
    pub title: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub timezone: String,
    pub rrule: Option<String>,
    #[serde(default = "encollab_proto::default_reminder_minutes")]
    pub reminder_minutes: i32,
    pub location: String,
    pub description: String,
    pub organizer_id: String,
    pub rsvps: Vec<(String, RsvpStatus)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileEntryView {
    pub space_id: String,
    pub path: String,
    pub version_id: String,
    pub mime_type: String,
    pub total_size: u64,
    pub is_live_doc: bool,
    pub updated_at_ms: i64,
    pub author_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoredFileRecord {
    pub space_id: String,
    pub path: String,
    pub version_id: String,
    pub mime_type: String,
    pub total_size: u64,
    pub wrapped_fek_cbor: Vec<u8>,
    pub chunks_json: String,
    pub epoch: u32,
    pub is_live_doc: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GitRepoView {
    pub space_id: String,
    pub repo_id: String,
    pub repo_name: String,
    pub description: String,
    pub default_branch: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PullRequestView {
    pub space_id: String,
    pub pr_id: String,
    pub pr_number: u64,
    pub pr_key: String,
    pub repo_name: String,
    pub title: String,
    pub description_md: String,
    pub source_branch: String,
    pub target_branch: String,
    pub author_id: String,
    pub state: PrState,
    pub merged_commit_oid: Option<String>,
    pub approvals_count: u32,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrReviewView {
    pub review_id: String,
    pub pr_id: String,
    pub reviewer_id: String,
    pub verdict: PrReviewVerdict,
    pub body_md: String,
    pub timestamp_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SecurityAlert {
    pub id: i64,
    pub space_id: String,
    pub message: String,
    pub created_at_ms: i64,
}

pub struct LocalDb {
    pub(crate) conn: Mutex<Connection>,
}

impl LocalDb {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA auto_vacuum = INCREMENTAL; PRAGMA journal_mode = WAL;
             PRAGMA synchronous = FULL;
             PRAGMA foreign_keys = ON;",
        )?;
        init_local_schema(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub(crate) fn history_page(&self, owner: &str, peer: &str, cursor: u64) -> rusqlite::Result<Option<Vec<u8>>> {
        self.conn.lock().unwrap().query_row(
            "SELECT page FROM sealed_history WHERE owner=? AND peer=? AND cursor=?",
            params![owner,peer,cursor], |r| r.get(0)).optional()
    }

    pub(crate) fn cache_history_page(&self, owner: &str, peer: &str, cursor: u64, data: &[u8]) -> rusqlite::Result<()> {
        let db = self.conn.lock().unwrap();
        db.execute("INSERT OR REPLACE INTO sealed_history VALUES(?,?,?,?)", params![owner,peer,cursor,data])?;
        db.execute("DELETE FROM sealed_history WHERE rowid <= (SELECT max(rowid)-512 FROM sealed_history)", [])?;
        Ok(())
    }

    pub fn get_sync_cursor(&self, space_id: &SpaceId) -> rusqlite::Result<u64> {
        let conn = self.conn.lock().unwrap();
        let seq: Option<i64> = conn
            .query_row(
                "SELECT last_seq FROM sync_cursors WHERE space_id = ?1",
                params![space_id.as_str_id()],
                |r| r.get(0),
            )
            .optional()?;
        Ok(seq.unwrap_or(0).max(0) as u64)
    }

    pub fn set_sync_cursor(&self, space_id: &SpaceId, seq: u64) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO sync_cursors (space_id, last_seq) VALUES (?1, ?2)
             ON CONFLICT(space_id) DO UPDATE SET last_seq = MAX(last_seq, excluded.last_seq)",
            params![space_id.as_str_id(), seq as i64],
        )?;
        Ok(())
    }

    pub fn get_sigchain_head(
        &self,
        entity_kind: &str,
        entity_id: &str,
    ) -> rusqlite::Result<Option<(u64, String)>> {
        let conn = self.conn.lock().unwrap();
        let row: Option<(i64, String)> = conn
            .query_row(
                "SELECT head_seq, head_hash FROM sigchain_heads WHERE entity_kind = ?1 AND entity_id = ?2",
                params![entity_kind, entity_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(row.map(|(seq, hash)| (seq.max(0) as u64, hash)))
    }

    pub fn pin_sigchain_head(
        &self,
        entity_kind: &str,
        entity_id: &str,
        head_seq: u64,
        head_hash: &str,
    ) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO sigchain_heads (entity_kind, entity_id, head_seq, head_hash)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(entity_kind, entity_id) DO UPDATE SET
                head_seq = excluded.head_seq,
                head_hash = excluded.head_hash",
            params![entity_kind, entity_id, head_seq as i64, head_hash],
        )?;
        Ok(())
    }

    pub fn get_event_log_head(
        &self,
        space_id: &SpaceId,
    ) -> rusqlite::Result<Option<(u64, String)>> {
        let conn = self.conn.lock().unwrap();
        let row: Option<(i64, String)> = conn
            .query_row(
                "SELECT head_seq, head_hash FROM event_log_heads WHERE space_id = ?1",
                params![space_id.as_str_id()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(row.map(|(seq, hash)| (seq.max(0) as u64, hash)))
    }

    pub fn pin_event_log_head(
        &self,
        space_id: &SpaceId,
        head_seq: u64,
        head_hash: &str,
    ) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO event_log_heads (space_id, head_seq, head_hash) VALUES (?1, ?2, ?3)
             ON CONFLICT(space_id) DO UPDATE SET
                head_seq = excluded.head_seq,
                head_hash = excluded.head_hash",
            params![space_id.as_str_id(), head_seq as i64, head_hash],
        )?;
        Ok(())
    }

    pub fn get_author_seq(&self, space_id: &SpaceId, device_id: &str) -> rusqlite::Result<u64> {
        let conn = self.conn.lock().unwrap();
        let seq: Option<i64> = conn
            .query_row(
                "SELECT last_seq FROM author_seqs WHERE space_id = ?1 AND device_id = ?2",
                params![space_id.as_str_id(), device_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(seq.unwrap_or(0).max(0) as u64)
    }

    /// Ref heads use CAS versions, not positions in the event log. Reserve a
    /// distinct counter even if a push is cancelled or loses its CAS.
    pub(crate) fn reserve_git_counter(&self, space: &SpaceId, device: &str, floor: u64) -> rusqlite::Result<u64> {
        self.conn.lock().unwrap().query_row(
            "INSERT INTO git_author_seqs (space_id, device_id, last_seq) VALUES (?1, ?2, ?3 + 1)
             ON CONFLICT(space_id, device_id) DO UPDATE SET last_seq = MAX(last_seq, ?3) + 1
             RETURNING last_seq",
            params![space.as_str_id(), device, floor], |r| r.get(0),
        )
    }

    pub(crate) fn pending_append(&self, space: &SpaceId) -> rusqlite::Result<bool> {
        self.conn.lock().unwrap().query_row(
            "SELECT EXISTS(SELECT 1 FROM pending_appends WHERE space_id = ?1)",
            params![space.as_str_id()], |r| r.get(0),
        )
    }

    pub(crate) fn applied_at(&self, space: SpaceId, seq: u64, hash: &Hash32) -> rusqlite::Result<bool> {
        self.conn.lock().unwrap().query_row(
            "SELECT EXISTS(SELECT 1 FROM applied_events WHERE space_id=?1 AND seq=?2 AND event_hash=?3)",
            params![space.as_str_id(), seq, hash.to_hex()], |r| r.get(0))
    }

    pub fn has_applied_event(&self, event_hash: &Hash32) -> rusqlite::Result<bool> {
        let conn = self.conn.lock().unwrap();
        let found: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM applied_events WHERE event_hash = ?1",
                params![event_hash.to_hex()],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    pub fn record_security_alert(&self, space_id: &str, message: &str) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO security_alerts (space_id, message, created_at_ms) VALUES (?1, ?2, ?3)",
            params![space_id, message, chrono::Utc::now().timestamp_millis()],
        )?;
        Ok(())
    }

    pub fn list_security_alerts(&self) -> rusqlite::Result<Vec<SecurityAlert>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, space_id, message, created_at_ms FROM security_alerts ORDER BY id DESC LIMIT 100",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(SecurityAlert {
                    id: r.get(0)?,
                    space_id: r.get(1)?,
                    message: r.get(2)?,
                    created_at_ms: r.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn clear_security_alerts(&self) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM security_alerts", ())?;
        Ok(())
    }

    pub fn upsert_contact(
        &self,
        user_id: &UserId,
        display_name: &str,
        accepted: bool,
        note: &str,
    ) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO contacts (user_id, display_name, accepted, ignored, note, updated_at_ms)
             VALUES (?1, ?2, ?3, 0, ?4, ?5)
             ON CONFLICT(user_id) DO UPDATE SET
                display_name = excluded.display_name,
                accepted = MAX(accepted, excluded.accepted),
                ignored = 0,
                note = excluded.note,
                updated_at_ms = excluded.updated_at_ms",
            params![
                user_id.encode(),
                display_name,
                if accepted { 1 } else { 0 },
                note,
                chrono::Utc::now().timestamp_millis()
            ],
        )?;
        Ok(())
    }

    pub(crate) fn accepted_contacts(&self, owner: UserId, unsynced_only: bool)
        -> anyhow::Result<Vec<(UserId, String)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT user_id, display_name FROM contacts
             WHERE accepted=1 AND ignored=0 AND user_id<>?1
               AND (?2=0 OR acceptance_synced=0) ORDER BY user_id"
        )?;
        let mut rows = stmt.query(params![owner.encode(), unsynced_only])?;
        let mut contacts = Vec::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            contacts.push((UserId::decode(&id)?, row.get(1)?));
        }
        Ok(contacts)
    }

    pub(crate) fn restore_contacts(&self, owner: UserId, contacts: &[(UserId, String)])
        -> rusqlite::Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        merge_contacts(&tx, owner, contacts, false, chrono::Utc::now().timestamp_millis())?;
        tx.commit()
    }

    pub fn list_contacts(&self) -> rusqlite::Result<Vec<ContactView>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT user_id, display_name, accepted, note, updated_at_ms FROM contacts WHERE ignored = 0 ORDER BY display_name ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ContactView {
                    user_id: r.get(0)?,
                    display_name: r.get(1)?,
                    accepted: r.get::<_, i64>(2)? != 0,
                    note: r.get(3)?,
                    updated_at_ms: r.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_contact(&self, user_id: &UserId) -> rusqlite::Result<Option<ContactView>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT user_id, display_name, accepted, note, updated_at_ms FROM contacts WHERE user_id = ?1",
            params![user_id.encode()],
            |r| {
                Ok(ContactView {
                    user_id: r.get(0)?,
                    display_name: r.get(1)?,
                    accepted: r.get::<_, i64>(2)? != 0,
                    note: r.get(3)?,
                    updated_at_ms: r.get(4)?,
                })
            },
        )
        .optional()
    }

    /// Dismiss a pending incoming contact request without accepting it.
    pub fn ignore_pending_contact(&self, user_id: &UserId) -> rusqlite::Result<bool> {
        let conn = self.conn.lock().unwrap();
        let n = conn.execute(
            "UPDATE contacts SET ignored = 1, updated_at_ms = ?2 WHERE user_id = ?1 AND accepted = 0",
            params![user_id.encode(), chrono::Utc::now().timestamp_millis()],
        )?;
        Ok(n > 0)
    }

    /// Remove a pending contact request from the local contacts table.
    pub fn delete_pending_contact(&self, user_id: &UserId) -> rusqlite::Result<bool> {
        let conn = self.conn.lock().unwrap();
        let n = conn.execute(
            "DELETE FROM contacts WHERE user_id = ?1 AND accepted = 0",
            params![user_id.encode()],
        )?;
        Ok(n > 0)
    }

    /// Deterministically apply a cryptographically verified & decrypted event to local SQLite.
    /// Idempotent on `event_hash`.
    pub(crate) fn apply_event(
        &self,
        space_id: &SpaceId,
        seq: u64,
        epoch: u32,
        hlc: HlcTimestamp,
        author_id: &UserId,
        event_hash: &Hash32,
        payload: &EventPayload,
        device: &str,
        counter: u64,
        advance_live: bool,
        queued: Option<&[u8]>,
    ) -> anyhow::Result<bool> {
        // A replay marker must never survive a failed projection or counter write.
        let mut db = self.conn.lock().unwrap();
        let conn = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let space_key = space_id.as_str_id();
        let ev_hex = event_hash.to_hex();

        // Project offline work atomically with its retry record. Only verified
        // delivery may advance the log, replay markers and device counters.
        let project = if let Some(bytes) = queued {
            let version = match payload {
                EventPayload::FileUpsert {version_id, ..} => Some(version_id),
                _ => None,
            };
            // On transport failure the exact signed event is already durable.
            // Transition to projected in the same transaction as the UI rows.
            conn.execute(
                "INSERT INTO outbox(space,hash,counter,event,version,projected) VALUES(?,?,?,?,?,1)
                 ON CONFLICT(hash) DO UPDATE SET projected=1 WHERE projected=0",
                params![space_key, ev_hex, counter, bytes, version],
            )? != 0
        } else {
            let inserted = conn.execute(
                "INSERT OR IGNORE INTO applied_events (event_hash, space_id, seq) VALUES (?1, ?2, ?3)",
                params![ev_hex, space_key, seq as i64],
            )?;
            if inserted == 0 {
                conn.commit()?;
                return Ok(false);
            }
            if counter > 0 {
                let last: u64 = conn.query_row(
                    "SELECT last_seq FROM author_seqs WHERE space_id = ?1 AND device_id = ?2",
                    params![space_key, device], |r| r.get(0),
                ).optional()?.unwrap_or(0);
                anyhow::ensure!(counter > last,
                    "author counter regression for device {} user {} ({} <= {})",
                    device, author_id, counter, last);
                if last > 0 && counter > last + 1 {
                    let message = format!("author counter gap for device {}: expected {}, got {}", device, last + 1, counter);
                    conn.execute(
                        "INSERT INTO security_alerts (space_id, message, created_at_ms) VALUES (?1, ?2, ?3)",
                        params![space_key, message, chrono::Utc::now().timestamp_millis()],
                    )?;
                }
                conn.execute(
                    "INSERT INTO author_seqs (space_id, device_id, last_seq) VALUES (?1, ?2, ?3)
                     ON CONFLICT(space_id, device_id) DO UPDATE SET last_seq = excluded.last_seq",
                    params![space_key, device, counter],
                )?;
            }

            let receipt: Option<(bool, Option<String>)> = conn.query_row(
                "DELETE FROM outbox WHERE hash=? RETURNING projected,version",
                [&ev_hex], |r| Ok((r.get(0)?, r.get(1)?)),
            ).optional()?;
            if let Some((_, Some(version))) = &receipt {
                conn.execute("DELETE FROM outbox_chunks WHERE version=?", [version])?;
            }
            !matches!(receipt, Some((true, _)))
        };

        match payload {
            _ if !project => {}
            EventPayload::Erased => {}
            EventPayload::ChannelNotifications { target_space, channel_id, mode } => {
                anyhow::ensure!(*space_id == SpaceId::Personal(*author_id),
                    "notification preferences require the owner's personal space");
                let target = target_space.as_str_id();
                if lww_accept(&conn, &format!("channel-notifications:{target}"), channel_id, hlc, &ev_hex)? {
                    conn.execute(
                        "INSERT INTO channel_notifications(space_id, channel_id, mode_json)
                         VALUES (?1, ?2, ?3) ON CONFLICT(space_id, channel_id)
                         DO UPDATE SET mode_json=excluded.mode_json",
                        params![target, channel_id, serde_json::to_string(mode)?],
                    )?;
                }
            }
            EventPayload::ContactsAccepted { contacts } => {
                anyhow::ensure!(*space_id == SpaceId::Personal(*author_id),
                    "contact acceptance requires the owner's personal space");
                merge_contacts(&conn, *author_id, contacts, true, hlc.wall_ms)?;
            }
            EventPayload::WorkspaceMetaUpdate {
                name,
                description,
                issue_prefix,
                kanban_columns,
                issue_fields,
            } => {
                if lww_accept(&conn, &format!("ws:{space_key}"), "meta", hlc, &ev_hex)? {
                    let cols_json = serde_json::to_string(kanban_columns)?;
                    conn.execute(
                        "INSERT INTO workspaces (space_id, name, description, issue_prefix, kanban_columns_json, issue_fields_json)
                         VALUES (?1, ?2, ?3, ?4, ?5, COALESCE(?6, '[]'))
                         ON CONFLICT(space_id) DO UPDATE SET
                            name = excluded.name,
                            description = excluded.description,
                            issue_prefix = excluded.issue_prefix,
                            kanban_columns_json = excluded.kanban_columns_json,
                            issue_fields_json = COALESCE(?6, workspaces.issue_fields_json)",
                        params![space_key, name, description, issue_prefix, cols_json,
                            issue_fields.as_ref().map(serde_json::to_string).transpose()?],
                    )?;
                }
            }
            EventPayload::ChannelCreate {
                channel_id,
                name,
                topic,
            } => {
                conn.execute(
                    "INSERT INTO channels (space_id, channel_id, name, topic)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(space_id, channel_id) DO UPDATE SET name = excluded.name, topic = excluded.topic",
                    params![space_key, channel_id, name, topic],
                )?;
            }
            EventPayload::ChatMessage {
                channel_id,
                message_id,
                body_md,
                reply_to,
                calendar_invite,
            } => {
                let invite_json = calendar_invite
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?;
                conn.execute(
                    "INSERT OR IGNORE INTO chat_messages
                     (space_id, channel_id, message_id, author_id, body_md, reply_to, calendar_invite_json, wall_ms, logical, node_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        space_key,
                        channel_id,
                        message_id,
                        author_id.encode(),
                        body_md,
                        reply_to,
                        invite_json,
                        hlc.wall_ms,
                        hlc.logical as i64,
                        hlc.node_id as i64
                    ],
                )?;
                conn.execute(
                    "INSERT INTO chat_fts (space_id, channel_id, message_id, body_md) VALUES (?1, ?2, ?3, ?4)",
                    params![space_key, channel_id, message_id, body_md],
                )?;
            }
            EventPayload::ChatThreadReply {
                channel_id,
                message_id,
                parent_message_id,
                body_md,
                also_send_to_channel,
            } => {
                conn.execute(
                    "INSERT OR IGNORE INTO chat_messages
                     (space_id, channel_id, message_id, author_id, body_md, reply_to, calendar_invite_json, wall_ms, logical, node_id, also_in_channel)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7, ?8, ?9, ?10)",
                    params![
                        space_key,
                        channel_id,
                        message_id,
                        author_id.encode(),
                        body_md,
                        parent_message_id,
                        hlc.wall_ms,
                        hlc.logical as i64,
                        hlc.node_id as i64,
                        if *also_send_to_channel { 1 } else { 0 }
                    ],
                )?;
                conn.execute(
                    "INSERT INTO chat_fts (space_id, channel_id, message_id, body_md) VALUES (?1, ?2, ?3, ?4)",
                    params![space_key, channel_id, message_id, body_md],
                )?;
            }
            EventPayload::ChatMessageEdit {
                channel_id,
                message_id,
                new_body_md,
            } => {
                let orig_author: Option<String> = conn
                    .query_row(
                        "SELECT author_id FROM chat_messages WHERE space_id = ?1 AND message_id = ?2",
                        params![space_key, message_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if orig_author.as_deref() == Some(author_id.encode().as_str()) {
                    let ent = format!("chat:{space_key}:{message_id}");
                    if lww_accept(&conn, &ent, "body", hlc, &ev_hex)? {
                        conn.execute(
                            "UPDATE chat_messages SET body_md = ?1, edited_at_ms = ?2 WHERE space_id = ?3 AND message_id = ?4",
                            params![new_body_md, hlc.wall_ms, space_key, message_id],
                        )?;
                        conn.execute(
                            "DELETE FROM chat_fts WHERE space_id = ?1 AND message_id = ?2",
                            params![space_key, message_id],
                        )?;
                        conn.execute(
                            "INSERT INTO chat_fts (space_id, channel_id, message_id, body_md) VALUES (?1, ?2, ?3, ?4)",
                            params![space_key, channel_id, message_id, new_body_md],
                        )?;
                    }
                }
            }
            EventPayload::ChatMessageDelete {
                channel_id: _,
                message_id,
            } => {
                let orig_author: Option<String> = conn
                    .query_row(
                        "SELECT author_id FROM chat_messages WHERE space_id = ?1 AND message_id = ?2",
                        params![space_key, message_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if orig_author.as_deref() == Some(author_id.encode().as_str()) {
                    conn.execute(
                        "UPDATE chat_messages SET deleted = 1 WHERE space_id = ?1 AND message_id = ?2",
                        params![space_key, message_id],
                    )?;
                    conn.execute(
                        "DELETE FROM chat_fts WHERE space_id = ?1 AND message_id = ?2",
                        params![space_key, message_id],
                    )?;
                }
            }
            EventPayload::ChatReaction {
                channel_id: _,
                message_id,
                emoji,
                added,
            } => {
                let ent = format!("chat:{space_key}:{message_id}");
                let field = format!("react:{}:{}", author_id.encode(), emoji);
                if lww_accept(&conn, &ent, &field, hlc, &ev_hex)? {
                    if *added {
                        conn.execute(
                            "INSERT OR REPLACE INTO chat_reactions (space_id, message_id, user_id, emoji) VALUES (?1, ?2, ?3, ?4)",
                            params![space_key, message_id, author_id.encode(), emoji],
                        )?;
                    } else {
                        conn.execute(
                            "DELETE FROM chat_reactions WHERE space_id = ?1 AND message_id = ?2 AND user_id = ?3 AND emoji = ?4",
                            params![space_key, message_id, author_id.encode(), emoji],
                        )?;
                    }
                }
            }
            EventPayload::ChannelPin {
                channel_id: _,
                message_id,
                pinned,
            } => {
                let ent = format!("chat:{space_key}:{message_id}");
                if lww_accept(&conn, &ent, "pinned", hlc, &ev_hex)? {
                    conn.execute(
                        "UPDATE chat_messages SET pinned = ?1 WHERE space_id = ?2 AND message_id = ?3",
                        params![if *pinned { 1 } else { 0 }, space_key, message_id],
                    )?;
                }
            }
            EventPayload::IssueCreate {
                issue_id,
                issue_key,
                title,
                status,
                priority,
                reporter_id,
                assignee_id,
                initial_description_md,
                tags,
                custom_fields,
            } => {
                // Initialize yrs CRDT state deterministically (client_id=1) so every peer
                // starts from identical CRDT item IDs before applying concurrent deltas.
                let doc = Doc::with_client_id(1);
                let state_bytes = {
                    let text = doc.get_or_insert_text("content");
                    let mut txn = doc.transact_mut();
                    if !initial_description_md.is_empty() {
                        text.insert(&mut txn, 0, initial_description_md);
                    }
                    txn.encode_state_as_update_v1(&StateVector::default())
                };

                conn.execute(
                    "INSERT OR IGNORE INTO issues
                     (space_id, issue_id, issue_key, title, description_md, description_crdt, status, priority, reporter_id, assignee_id, created_at_ms, updated_at_ms, deleted)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11, 0)",
                    params![
                        space_key,
                        issue_id,
                        issue_key,
                        title,
                        initial_description_md,
                        state_bytes,
                        status,
                        priority,
                        reporter_id.encode(),
                        assignee_id.map(|u| u.encode()),
                        hlc.wall_ms
                    ],
                )?;
                let ent = format!("issue:{space_key}:{issue_id}");
                lww_accept(&conn, &ent, "title", hlc, &ev_hex)?;
                lww_accept(&conn, &ent, "status", hlc, &ev_hex)?;
                lww_accept(&conn, &ent, "priority", hlc, &ev_hex)?;
                lww_accept(&conn, &ent, "assignee", hlc, &ev_hex)?;

                for tag in tags {
                    if lww_accept(&conn, &ent, &format!("tag:{tag}"), hlc, &ev_hex)? {
                        conn.execute(
                            "INSERT OR REPLACE INTO issue_tags (space_id, issue_id, tag) VALUES (?1, ?2, ?3)",
                            params![space_key, issue_id, tag],
                        )?;
                    }
                }
                for (k, v) in custom_fields {
                    if lww_accept(&conn, &ent, &format!("cf:{k}"), hlc, &ev_hex)? {
                        conn.execute(
                            "INSERT OR REPLACE INTO issue_custom_fields (space_id, issue_id, field_name, field_value)
                             VALUES (?1, ?2, ?3, ?4)",
                            params![space_key, issue_id, k, v],
                        )?;
                    }
                }
                record_activity(
                    &conn,
                    &space_key,
                    issue_id,
                    &author_id.encode(),
                    &format!("Created issue {issue_key}: {title}"),
                    hlc.wall_ms,
                )?;
                reindex_issue_fts(&conn, &space_key, issue_id)?;
            }
            EventPayload::IssueSetField { issue_id, field } => {
                let ent = format!("issue:{space_key}:{issue_id}");
                let (field_name, summary) = match field {
                    IssueScalarField::Title(v) => ("title", format!("Set title to \"{v}\"")),
                    IssueScalarField::Status(v) => ("status", format!("Changed status to {v}")),
                    IssueScalarField::Priority(v) => {
                        ("priority", format!("Changed priority to {v}"))
                    }
                    IssueScalarField::Assignee(v) => (
                        "assignee",
                        match v {
                            Some(u) => format!("Assigned to {u}"),
                            None => "Unassigned issue".to_string(),
                        },
                    ),
                };
                // Always log activity so concurrent conflicting edits are never silently lost!
                record_activity(
                    &conn,
                    &space_key,
                    issue_id,
                    &author_id.encode(),
                    &summary,
                    hlc.wall_ms,
                )?;

                if lww_accept(&conn, &ent, field_name, hlc, &ev_hex)? {
                    match field {
                        IssueScalarField::Title(v) => {
                            conn.execute(
                                "UPDATE issues SET title = ?1, updated_at_ms = MAX(updated_at_ms, ?2)
                                 WHERE space_id = ?3 AND issue_id = ?4",
                                params![v, hlc.wall_ms, space_key, issue_id],
                            )?;
                        }
                        IssueScalarField::Status(v) => {
                            conn.execute(
                                "UPDATE issues SET status = ?1, updated_at_ms = MAX(updated_at_ms, ?2)
                                 WHERE space_id = ?3 AND issue_id = ?4",
                                params![v, hlc.wall_ms, space_key, issue_id],
                            )?;
                        }
                        IssueScalarField::Priority(v) => {
                            conn.execute(
                                "UPDATE issues SET priority = ?1, updated_at_ms = MAX(updated_at_ms, ?2)
                                 WHERE space_id = ?3 AND issue_id = ?4",
                                params![v, hlc.wall_ms, space_key, issue_id],
                            )?;
                        }
                        IssueScalarField::Assignee(v) => {
                            conn.execute(
                                "UPDATE issues SET assignee_id = ?1, updated_at_ms = MAX(updated_at_ms, ?2)
                                 WHERE space_id = ?3 AND issue_id = ?4",
                                params![v.map(|u| u.encode()), hlc.wall_ms, space_key, issue_id],
                            )?;
                        }
                    }
                    reindex_issue_fts(&conn, &space_key, issue_id)?;
                }
            }
            EventPayload::IssueTagOp {
                issue_id,
                tag,
                added,
            } => {
                let ent = format!("issue:{space_key}:{issue_id}");
                if lww_accept(&conn, &ent, &format!("tag:{tag}"), hlc, &ev_hex)? {
                    if *added {
                        conn.execute(
                            "INSERT OR REPLACE INTO issue_tags (space_id, issue_id, tag) VALUES (?1, ?2, ?3)",
                            params![space_key, issue_id, tag],
                        )?;
                    } else {
                        conn.execute(
                            "DELETE FROM issue_tags WHERE space_id = ?1 AND issue_id = ?2 AND tag = ?3",
                            params![space_key, issue_id, tag],
                        )?;
                    }
                    reindex_issue_fts(&conn, &space_key, issue_id)?;
                }
                record_activity(
                    &conn,
                    &space_key,
                    issue_id,
                    &author_id.encode(),
                    &format!("{} tag #{tag}", if *added { "Added" } else { "Removed" }),
                    hlc.wall_ms,
                )?;
            }
            EventPayload::IssueCustomFieldSet {
                issue_id,
                key,
                value,
            } => {
                let ent = format!("issue:{space_key}:{issue_id}");
                if lww_accept(&conn, &ent, &format!("cf:{key}"), hlc, &ev_hex)? {
                    match value {
                        Some(v) => {
                            conn.execute(
                                "INSERT OR REPLACE INTO issue_custom_fields (space_id, issue_id, field_name, field_value)
                                 VALUES (?1, ?2, ?3, ?4)",
                                params![space_key, issue_id, key, v],
                            )?;
                        }
                        None => {
                            conn.execute(
                                "DELETE FROM issue_custom_fields WHERE space_id = ?1 AND issue_id = ?2 AND field_name = ?3",
                                params![space_key, issue_id, key],
                            )?;
                        }
                    }
                    conn.execute(
                        "UPDATE issues SET updated_at_ms = MAX(updated_at_ms, ?1)
                         WHERE space_id = ?2 AND issue_id = ?3",
                        params![hlc.wall_ms, space_key, issue_id],
                    )?;
                    reindex_issue_fts(&conn, &space_key, issue_id)?;
                }
            }
            EventPayload::IssueDescriptionCrdt {
                issue_id,
                yrs_update,
            } => {
                let existing: Option<Vec<u8>> = conn
                    .query_row(
                        "SELECT description_crdt FROM issues WHERE space_id = ?1 AND issue_id = ?2",
                        params![space_key, issue_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(cur_state) = existing {
                    let (merged_state, rendered) = merge_yrs_text(&cur_state, yrs_update)?;
                    conn.execute(
                        "UPDATE issues SET description_crdt = ?1, description_md = ?2, updated_at_ms = MAX(updated_at_ms, ?3)
                         WHERE space_id = ?4 AND issue_id = ?5",
                        params![merged_state, rendered, hlc.wall_ms, space_key, issue_id],
                    )?;
                    reindex_issue_fts(&conn, &space_key, issue_id)?;
                }
            }
            EventPayload::IssueComment {
                issue_id,
                comment_id,
                body_md,
            } => {
                conn.execute(
                    "INSERT OR IGNORE INTO issue_comments (space_id, issue_id, comment_id, author_id, body_md, timestamp_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![space_key, issue_id, comment_id, author_id.encode(), body_md, hlc.wall_ms],
                )?;
                reindex_issue_fts(&conn, &space_key, issue_id)?;
            }
            EventPayload::IssueDelete { issue_id } => {
                conn.execute(
                    "UPDATE issues SET deleted = 1, updated_at_ms = MAX(updated_at_ms, ?1)
                     WHERE space_id = ?2 AND issue_id = ?3",
                    params![hlc.wall_ms, space_key, issue_id],
                )?;
                conn.execute(
                    "DELETE FROM issues_fts WHERE space_id = ?1 AND issue_id = ?2",
                    params![space_key, issue_id],
                )?;
                record_activity(
                    &conn,
                    &space_key,
                    issue_id,
                    &author_id.encode(),
                    "Deleted issue",
                    hlc.wall_ms,
                )?;
            }
            EventPayload::IssueViewUpsert {
                view_id,
                name,
                filter_json,
                list_json,
            } => {
                anyhow::ensure!(
                    matches!(space_id, SpaceId::Team(_)),
                    "team issue views require a team space"
                );
                anyhow::ensure!(!view_id.is_empty() && view_id.len() <= 80, "invalid view id");
                anyhow::ensure!(!name.trim().is_empty() && name.len() <= 80, "invalid view name");
                anyhow::ensure!(
                    filter_json.len() <= 65536 && list_json.len() <= 65536,
                    "issue view is too large"
                );
                serde_json::from_str::<serde_json::Value>(filter_json)?;
                serde_json::from_str::<serde_json::Value>(list_json)?;
                let ent = format!("issue-view:{space_key}:{view_id}");
                if lww_accept(&conn, &ent, "view", hlc, &ev_hex)? {
                    conn.execute(
                        "INSERT INTO issue_views
                         (space_id, view_id, name, filter_json, list_json, author_id, deleted)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0)
                         ON CONFLICT(space_id, view_id) DO UPDATE SET
                            name = excluded.name,
                            filter_json = excluded.filter_json,
                            list_json = excluded.list_json,
                            author_id = excluded.author_id,
                            deleted = 0",
                        params![
                            space_key,
                            view_id,
                            name.trim(),
                            filter_json,
                            list_json,
                            author_id.encode()
                        ],
                    )?;
                }
            }
            EventPayload::IssueViewDelete { view_id } => {
                anyhow::ensure!(
                    matches!(space_id, SpaceId::Team(_)),
                    "team issue views require a team space"
                );
                let ent = format!("issue-view:{space_key}:{view_id}");
                if lww_accept(&conn, &ent, "view", hlc, &ev_hex)? {
                    conn.execute(
                        "UPDATE issue_views SET deleted = 1 WHERE space_id = ?1 AND view_id = ?2",
                        params![space_key, view_id],
                    )?;
                }
            }
            EventPayload::CalendarEventUpsert {
                event_id,
                invite_uid,
                title,
                start_ms,
                end_ms,
                timezone,
                rrule,
                reminder_minutes,
                location,
                description,
                organizer_id,
            } => {
                let ent = format!("cal:{space_key}:{event_id}");
                if lww_accept(&conn, &ent, "event", hlc, &ev_hex)? {
                    conn.execute(
                        "INSERT INTO calendar_events
                         (space_id, event_id, invite_uid, title, start_ms, end_ms, timezone, rrule, reminder_minutes, location, description, organizer_id, deleted)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 0)
                         ON CONFLICT(space_id, event_id) DO UPDATE SET
                            invite_uid = excluded.invite_uid,
                            title = excluded.title,
                            start_ms = excluded.start_ms,
                            end_ms = excluded.end_ms,
                            timezone = excluded.timezone,
                            rrule = excluded.rrule,
                            reminder_minutes = excluded.reminder_minutes,
                            location = excluded.location,
                            description = excluded.description,
                            deleted = 0",
                        params![
                            space_key,
                            event_id,
                            invite_uid,
                            title,
                            start_ms,
                            end_ms,
                            timezone,
                            rrule,
                            reminder_minutes,
                            location,
                            description,
                            organizer_id.encode()
                        ],
                    )?;
                }
            }
            EventPayload::CalendarEventDelete { event_id } => {
                let ent = format!("cal:{space_key}:{event_id}");
                if lww_accept(&conn, &ent, "event", hlc, &ev_hex)? {
                    conn.execute(
                        "UPDATE calendar_events SET deleted = 1 WHERE space_id = ?1 AND event_id = ?2",
                        params![space_key, event_id],
                    )?;
                }
            }
            EventPayload::CalendarRsvp {
                event_id,
                invite_uid: _,
                responder_id,
                status,
            } => {
                let ent = format!("cal:{space_key}:{event_id}");
                let field = format!("rsvp:{}", responder_id.encode());
                if lww_accept(&conn, &ent, &field, hlc, &ev_hex)? {
                    let st_s = match status {
                        RsvpStatus::Accepted => "accepted",
                        RsvpStatus::Tentative => "tentative",
                        RsvpStatus::Declined => "declined",
                    };
                    conn.execute(
                        "INSERT INTO calendar_rsvps (space_id, event_id, user_id, status)
                         VALUES (?1, ?2, ?3, ?4)
                         ON CONFLICT(space_id, event_id, user_id) DO UPDATE SET status = excluded.status",
                        params![space_key, event_id, responder_id.encode(), st_s],
                    )?;
                }
            }
            EventPayload::FileUpsert {
                path,
                version_id,
                parent_version_id,
                mime_type,
                total_size,
                wrapped_fek,
                chunks,
                is_live_doc,
            } => {
                let existing: Option<(String, i64)> = conn
                    .query_row(
                        "SELECT version_id, deleted FROM files WHERE space_id = ?1 AND path = ?2",
                        params![space_key, path],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;

                // Concurrent non-live binary file conflict detection -> preserve conflict copy!
                let effective_path = match existing {
                    Some((cur_ver, 0))
                        if !*is_live_doc
                            && parent_version_id.as_deref() != Some(cur_ver.as_str())
                            && cur_ver != *version_id =>
                    {
                        let short_author = &author_id.encode()[..10];
                        format!("{path}.conflict-{short_author}-{}.bak", hlc.wall_ms)
                    }
                    _ => path.clone(),
                };

                let fek_cbor = encollab_crypto::to_cbor(wrapped_fek)?;
                let chunks_json = serde_json::to_string(chunks)?;
                conn.execute(
                    "INSERT INTO files
                     (space_id, path, version_id, mime_type, total_size, wrapped_fek_cbor, chunks_json, epoch, is_live_doc, updated_at_ms, author_id, deleted)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0)
                     ON CONFLICT(space_id, path) DO UPDATE SET
                        version_id = excluded.version_id,
                        mime_type = excluded.mime_type,
                        total_size = excluded.total_size,
                        wrapped_fek_cbor = excluded.wrapped_fek_cbor,
                        chunks_json = excluded.chunks_json,
                        epoch = excluded.epoch,
                        is_live_doc = excluded.is_live_doc,
                        updated_at_ms = excluded.updated_at_ms,
                        author_id = excluded.author_id,
                        deleted = 0",
                    params![
                        space_key,
                        effective_path,
                        version_id,
                        mime_type,
                        *total_size as i64,
                        fek_cbor,
                        chunks_json,
                        epoch as i64,
                        if *is_live_doc { 1 } else { 0 },
                        hlc.wall_ms,
                        author_id.encode()
                    ],
                )?;
                // A replacement manifest starts a new document. Never let old
                // edits shadow a new upload or clear the original on conflict.
                conn.execute(
                    "DELETE FROM live_doc_crdt WHERE space_id = ?1 AND doc_path = ?2",
                    params![space_key, effective_path],
                )?;
            }
            EventPayload::FileDelete { path } => {
                conn.execute(
                    "DELETE FROM offline_pins WHERE space=? AND kind='file' AND name=?",
                    params![space_key, path],
                )?;
                conn.execute(
                    "DELETE FROM live_doc_crdt WHERE space_id = ?1 AND doc_path = ?2",
                    params![space_key, path],
                )?;
                conn.execute(
                    "UPDATE files SET deleted = 1 WHERE space_id = ?1 AND path = ?2",
                    params![space_key, path],
                )?;
            }
            EventPayload::LiveDocCrdtUpdate {
                doc_path,
                yrs_update,
            } => {
                let existing: Option<Vec<u8>> = conn
                    .query_row(
                        "SELECT crdt_state FROM live_doc_crdt WHERE space_id = ?1 AND doc_path = ?2",
                        params![space_key, doc_path],
                        |r| r.get(0),
                    )
                    .optional()?;
                let cur_state = existing.unwrap_or_default();
                let (merged_state, rendered) = merge_yrs_text(&cur_state, yrs_update)?;
                conn.execute(
                    "INSERT INTO live_doc_crdt (space_id, doc_path, crdt_state, rendered_md, updated_at_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(space_id, doc_path) DO UPDATE SET
                        crdt_state = excluded.crdt_state,
                        rendered_md = excluded.rendered_md,
                        updated_at_ms = excluded.updated_at_ms",
                    params![space_key, doc_path, merged_state, rendered, hlc.wall_ms],
                )?;
            }
            EventPayload::GitRepoCreate {
                repo_id,
                repo_name,
                description,
                default_branch,
            } => {
                conn.execute(
                    "INSERT INTO git_repos (space_id, repo_id, repo_name, description, default_branch)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(space_id, repo_id) DO UPDATE SET
                        repo_name = excluded.repo_name,
                        description = excluded.description,
                        default_branch = excluded.default_branch",
                    params![space_key, repo_id, repo_name, description, default_branch],
                )?;
            }
            EventPayload::GitRefMetadata {
                repo_id,
                ref_name,
                commit_oid,
                referenced_issues,
            } => {
                for issue_key in referenced_issues {
                    conn.execute(
                        "INSERT OR IGNORE INTO git_issue_links (space_id, repo_id, ref_name, commit_oid, issue_key)
                         VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![space_key, repo_id, ref_name, commit_oid, issue_key],
                    )?;
                }
            }
            EventPayload::PullRequestCreate {
                pr_id,
                pr_number,
                pr_key,
                repo_name,
                title,
                description_md,
                source_branch,
                target_branch,
            } => {
                conn.execute(
                    "INSERT OR IGNORE INTO pull_requests
                     (space_id, pr_id, pr_number, pr_key, repo_name, title, description_md, source_branch, target_branch, author_id, state, merged_commit_oid, created_at_ms, updated_at_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'open', NULL, ?11, ?11)",
                    params![
                        space_key,
                        pr_id,
                        *pr_number as i64,
                        pr_key,
                        repo_name,
                        title,
                        description_md,
                        source_branch,
                        target_branch,
                        author_id.encode(),
                        hlc.wall_ms
                    ],
                )?;
            }
            EventPayload::PullRequestSetState {
                pr_id,
                state: new_state,
                merged_commit_oid,
            } => {
                let ent = format!("pr:{space_key}:{pr_id}");
                if lww_accept(&conn, &ent, "state", hlc, &ev_hex)? {
                    let st_s = pr_state_to_str(*new_state);
                    conn.execute(
                        "UPDATE pull_requests SET state = ?1, merged_commit_oid = COALESCE(?2, merged_commit_oid), updated_at_ms = MAX(updated_at_ms, ?3)
                         WHERE space_id = ?4 AND pr_id = ?5",
                        params![st_s, merged_commit_oid, hlc.wall_ms, space_key, pr_id],
                    )?;
                }
            }
            EventPayload::PullRequestReview {
                pr_id,
                review_id,
                verdict,
                body_md,
            } => {
                let v_s = pr_verdict_to_str(*verdict);
                conn.execute(
                    "INSERT OR IGNORE INTO pull_request_reviews (space_id, pr_id, review_id, reviewer_id, verdict, body_md, timestamp_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![space_key, pr_id, review_id, author_id.encode(), v_s, body_md, hlc.wall_ms],
                )?;
                conn.execute(
                    "UPDATE pull_requests SET updated_at_ms = MAX(updated_at_ms, ?1) WHERE space_id = ?2 AND pr_id = ?3",
                    params![hlc.wall_ms, space_key, pr_id],
                )?;
            }
            EventPayload::IssueLinkUpsert {
                link_id,
                source_issue_id,
                relation,
                target,
            } => {
                let rel_s = match relation {
                    IssueLinkRelation::Parent => "parent",
                    IssueLinkRelation::Blocks => "blocks",
                    IssueLinkRelation::References => "references",
                };
                let (tkind, tid, tmeta) = match target {
                    IssueLinkTarget::Issue { issue_id } => {
                        ("issue", issue_id.clone(), "{}".to_string())
                    }
                    IssueLinkTarget::GitCommit {
                        repo_name,
                        ref_name,
                        commit_oid,
                    } => (
                        "git_commit",
                        commit_oid.clone(),
                        serde_json::json!({
                            "repo_name": repo_name,
                            "ref_name": ref_name,
                            "commit_oid": commit_oid,
                        })
                        .to_string(),
                    ),
                    IssueLinkTarget::File { path } => ("file", path.clone(), "{}".to_string()),
                    IssueLinkTarget::CalendarEvent { event_id } => {
                        ("calendar_event", event_id.clone(), "{}".to_string())
                    }
                };
                conn.execute(
                    "INSERT OR REPLACE INTO issue_links
                     (space_id, link_id, source_issue_id, relation, target_kind, target_id, target_meta_json, author_id, created_at_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        space_key,
                        link_id,
                        source_issue_id,
                        rel_s,
                        tkind,
                        tid,
                        tmeta,
                        author_id.encode(),
                        hlc.wall_ms
                    ],
                )?;
                let target_desc = match target {
                    IssueLinkTarget::Issue { issue_id } => issue_id.clone(),
                    IssueLinkTarget::GitCommit {
                        repo_name,
                        commit_oid,
                        ..
                    } => {
                        format!(
                            "{repo_name}@{}",
                            &commit_oid.chars().take(10).collect::<String>()
                        )
                    }
                    IssueLinkTarget::File { path } => path.clone(),
                    IssueLinkTarget::CalendarEvent { event_id } => event_id.clone(),
                };
                record_activity(
                    &conn,
                    &space_key,
                    source_issue_id,
                    &author_id.encode(),
                    &format!("linked ({rel_s}) -> {tkind}: {target_desc}"),
                    hlc.wall_ms,
                )?;
            }
            EventPayload::IssueLinkRemove { link_id } => {
                conn.execute(
                    "DELETE FROM issue_links WHERE space_id = ?1 AND link_id = ?2",
                    params![space_key, link_id],
                )?;
            }
        }

        if advance_live {
            // The engine checked the predecessor while holding the space writer.
            // Roll back the projection too if a concurrent writer moved the cursor.
            let cursor: u64 = conn.query_row(
                "SELECT last_seq FROM sync_cursors WHERE space_id=?1", params![space_key],
                |r| r.get(0),
            ).optional()?.unwrap_or(0);
            anyhow::ensure!(cursor.checked_add(1) == Some(seq), "live cursor moved");
            conn.execute("INSERT OR REPLACE INTO sync_cursors(space_id,last_seq) VALUES(?1,?2)",
                params![space_key, seq])?;
            conn.execute("INSERT OR REPLACE INTO event_log_heads(space_id,head_seq,head_hash) VALUES(?1,?2,?3)",
                params![space_key, seq, ev_hex])?;
        }
        conn.commit()?;
        Ok(true)
    }

    // ========================================================================
    // Query APIs (for Web UI & Tests)
    // ========================================================================

    pub fn list_issue_views(&self, space_id: &SpaceId) -> anyhow::Result<Vec<SavedIssueView>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT view_id, name, filter_json, list_json, author_id
             FROM issue_views WHERE space_id = ?1 AND deleted = 0
             ORDER BY name COLLATE NOCASE, view_id",
        )?;
        let rows = stmt.query_map(params![space_id.as_str_id()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (view_id, name, filter_json, list_json, author_id) = row?;
            out.push(SavedIssueView {
                view_id,
                name,
                filter: serde_json::from_str(&filter_json).unwrap_or(serde_json::json!({})),
                list: serde_json::from_str(&list_json).unwrap_or(serde_json::json!({})),
                author_id,
            });
        }
        Ok(out)
    }

    pub fn issue_view_id_by_name(
        &self,
        space_id: &SpaceId,
        name: &str,
    ) -> rusqlite::Result<Option<String>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT view_id FROM issue_views
             WHERE space_id = ?1 AND deleted = 0 AND name = ?2
             ORDER BY view_id LIMIT 1",
            params![space_id.as_str_id(), name],
            |r| r.get(0),
        )
        .optional()
    }

    pub fn get_workspace(&self, space_id: &SpaceId) -> rusqlite::Result<Option<WorkspaceView>> {
        let conn = self.conn.lock().unwrap();
        let row: Option<(String, String, String, String, String)> = conn
            .query_row(
                "SELECT name, description, issue_prefix, kanban_columns_json, issue_fields_json FROM workspaces WHERE space_id = ?1",
                params![space_id.as_str_id()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        Ok(
            row.map(|(name, description, issue_prefix, cols, fields)| WorkspaceView {
                space_id: space_id.as_str_id(),
                name,
                description,
                issue_prefix,
                kanban_columns: serde_json::from_str(&cols).unwrap_or_default(),
                issue_fields: serde_json::from_str(&fields).unwrap_or_default(),
            }),
        )
    }

    pub fn replace_team_memberships(
        &self,
        memberships: &[(String, String, u32)],
    ) -> rusqlite::Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM team_memberships", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO team_memberships (team_id, role, current_epoch) VALUES (?1, ?2, ?3)",
            )?;
            for (team_id, role, epoch) in memberships {
                stmt.execute(params![team_id, role, *epoch as i64])?;
            }
        }
        tx.execute("DELETE FROM offline_pins WHERE space LIKE 't1%' AND space NOT IN (SELECT team_id FROM team_memberships)", [])?;
        tx.execute(
            "DELETE FROM offline_keys WHERE team NOT IN (SELECT team_id FROM team_memberships)",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn upsert_team_membership(
        &self,
        team_id: &str,
        role: &str,
        current_epoch: u32,
    ) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO team_memberships (team_id, role, current_epoch) VALUES (?1, ?2, ?3)
             ON CONFLICT(team_id) DO UPDATE SET role = excluded.role, current_epoch = excluded.current_epoch",
            params![team_id, role, current_epoch as i64],
        )?;
        Ok(())
    }

    pub fn list_team_memberships(&self) -> rusqlite::Result<Vec<(String, String, u32)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT team_id, role, current_epoch FROM team_memberships ORDER BY team_id ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)? as u32,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn store_cached_team_members(
        &self,
        team_id: &str,
        current_epoch: u32,
        members: &[(String, String)],
    ) -> rusqlite::Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM cached_team_members WHERE team_id = ?1",
            params![team_id],
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO cached_team_members (team_id, user_id, role, current_epoch)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (user_id, role) in members {
                stmt.execute(params![team_id, user_id, role, current_epoch as i64])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn list_cached_team_members(
        &self,
        team_id: &str,
    ) -> rusqlite::Result<Option<(u32, Vec<(String, String)>)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT user_id, role, current_epoch FROM cached_team_members WHERE team_id = ?1 ORDER BY user_id ASC",
        )?;
        let rows: Vec<(String, String, u32)> = stmt
            .query_map(params![team_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)? as u32,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        if rows.is_empty() {
            return Ok(None);
        }
        let epoch = rows[0].2;
        Ok(Some((
            epoch,
            rows.into_iter().map(|(uid, role, _)| (uid, role)).collect(),
        )))
    }

    fn decode_notification_mode(raw: Option<String>) -> rusqlite::Result<ChannelNotificationMode> {
        match raw {
            None => Ok(ChannelNotificationMode::All),
            Some(json) => serde_json::from_str(&json).map_err(|e|
                rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))),
        }
    }

    pub fn notification_mode(&self, space: SpaceId, channel: &str) -> rusqlite::Result<ChannelNotificationMode> {
        let raw = self.conn.lock().unwrap().query_row(
            "SELECT mode_json FROM channel_notifications WHERE space_id=?1 AND channel_id=?2",
            params![space.as_str_id(), channel], |r| r.get(0),
        ).optional()?;
        Self::decode_notification_mode(raw)
    }

    pub(crate) fn is_my_message(&self, space: SpaceId, channel: &str, id: &str, me: UserId)
        -> rusqlite::Result<bool> {
        self.conn.lock().unwrap().query_row(
            "SELECT EXISTS(SELECT 1 FROM chat_messages
             WHERE space_id=?1 AND channel_id=?2 AND message_id=?3 AND author_id=?4)",
            params![space.as_str_id(), channel, id, me.encode()], |r| r.get(0))
    }

    pub fn list_channels(&self, space_id: &SpaceId) -> rusqlite::Result<Vec<ChannelView>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "WITH visible AS (
                 SELECT channel_id, name, topic FROM channels WHERE space_id=?1
                 UNION ALL SELECT 'general','general','' WHERE NOT EXISTS
                    (SELECT 1 FROM channels WHERE space_id=?1 AND channel_id='general')
             )
             SELECT c.channel_id, c.name, c.topic, n.mode_json FROM visible c
             LEFT JOIN channel_notifications n ON n.space_id=?1 AND n.channel_id=c.channel_id
             ORDER BY c.name ASC",
        )?;
        let rows = stmt
            .query_map(params![space_id.as_str_id()], |r| {
                Ok(ChannelView {
                    space_id: space_id.as_str_id(),
                    channel_id: r.get(0)?,
                    name: r.get(1)?,
                    topic: r.get(2)?,
                    notification_mode: Self::decode_notification_mode(r.get(3)?)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn list_messages(
        &self,
        space_id: &SpaceId,
        channel_id: &str,
        limit: u32,
    ) -> rusqlite::Result<Vec<ChatMessageView>> {
        self.channel_rows(space_id, channel_id, limit, None)
    }

    pub(crate) fn channel_rows(&self, space_id: &SpaceId, channel_id: &str,
        limit: u32, message: Option<&str>) -> rusqlite::Result<Vec<ChatMessageView>> {
        let conn = self.conn.lock().unwrap();
        let space_key = space_id.as_str_id();
        let mut stmt = conn.prepare(
            "SELECT message_id, author_id, body_md, reply_to, calendar_invite_json, wall_ms, edited_at_ms, pinned, also_in_channel
             FROM chat_messages
             WHERE space_id = ?1 AND channel_id = ?2 AND deleted = 0 AND (?4 IS NULL OR message_id=?4)
             ORDER BY wall_ms DESC, logical DESC, node_id DESC, message_id DESC
             LIMIT ?3",
        )?;
        let raw_rows: Vec<_> = stmt
            .query_map(params![space_key, channel_id, limit as i64, message], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, Option<i64>>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, i64>(8)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut grouped = load_chat_reactions(&conn, &space_key, raw_rows.iter().map(|r| r.0.as_str()))?;
        let mut out = Vec::with_capacity(raw_rows.len());
        for (
            message_id,
            author_id,
            body_md,
            reply_to,
            inv_json,
            timestamp_ms,
            edited_at_ms,
            pinned,
            also_in_channel,
        ) in raw_rows.into_iter().rev()
        {
            let calendar_invite = inv_json.and_then(|s| serde_json::from_str(&s).ok());
            let reactions = grouped.remove(&message_id).unwrap_or_default().into_iter().collect();
            out.push(ChatMessageView {
                space_id: space_key.clone(),
                channel_id: channel_id.to_string(),
                message_id,
                author_id,
                body_md,
                reply_to,
                calendar_invite,
                timestamp_ms,
                edited: edited_at_ms.is_some(),
                pinned: pinned != 0,
                also_in_channel: also_in_channel != 0,
                reactions,
            });
        }
        Ok(out)
    }

    pub fn list_pinned_messages(
        &self,
        space_id: &SpaceId,
        channel_id: &str,
    ) -> rusqlite::Result<Vec<ChatMessageView>> {
        let all = self.list_messages(space_id, channel_id, 500)?;
        Ok(all.into_iter().filter(|m| m.pinned).collect())
    }

    pub fn search_messages(
        &self,
        space_id: &SpaceId,
        fts_query: &str,
        limit: u32,
    ) -> rusqlite::Result<Vec<ChatMessageView>> {
        let conn = self.conn.lock().unwrap();
        let space_key = space_id.as_str_id();
        let mut stmt = conn.prepare(
            "SELECT m.channel_id, m.message_id, m.author_id, m.body_md, m.reply_to, m.calendar_invite_json, m.wall_ms, m.edited_at_ms, m.pinned, m.also_in_channel
             FROM chat_fts f
             JOIN chat_messages m ON m.space_id = f.space_id AND m.message_id = f.message_id
             WHERE f.space_id = ?1 AND m.deleted = 0 AND chat_fts MATCH ?2
             ORDER BY m.wall_ms DESC
             LIMIT ?3",
        )?;
        let raw_rows: Vec<_> = stmt
            .query_map(params![space_key, fts_query, limit as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, Option<i64>>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, i64>(9)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut grouped = load_chat_reactions(&conn, &space_key, raw_rows.iter().map(|r| r.1.as_str()))?;
        let mut out = Vec::with_capacity(raw_rows.len());
        for (
            channel_id,
            message_id,
            author_id,
            body_md,
            reply_to,
            inv_json,
            timestamp_ms,
            edited_at_ms,
            pinned,
            also_in_channel,
        ) in raw_rows
        {
            let calendar_invite = inv_json.and_then(|s| serde_json::from_str(&s).ok());
            let reactions = grouped.remove(&message_id).unwrap_or_default().into_iter().collect();
            out.push(ChatMessageView {
                space_id: space_key.clone(),
                channel_id,
                message_id,
                author_id,
                body_md,
                reply_to,
                calendar_invite,
                timestamp_ms,
                edited: edited_at_ms.is_some(),
                pinned: pinned != 0,
                also_in_channel: also_in_channel != 0,
                reactions,
            });
        }
        Ok(out)
    }

    pub(crate) fn issue_key(&self, space: SpaceId, id: &str) -> rusqlite::Result<Option<String>> {
        self.conn.lock().unwrap().query_row(
            "SELECT issue_key FROM issues WHERE space_id=?1 AND issue_id=?2",
            params![space.as_str_id(), id], |r| r.get(0)).optional()
    }

    pub fn get_issue(
        &self,
        space_id: &SpaceId,
        issue_id: &str,
    ) -> rusqlite::Result<Option<IssueView>> {
        let conn = self.conn.lock().unwrap();
        let space_key = space_id.as_str_id();
        let row: Option<(String, String, String, String, String, String, Option<String>, i64, i64)> = conn
            .query_row(
                "SELECT issue_key, title, description_md, status, priority, reporter_id, assignee_id, created_at_ms, updated_at_ms
                 FROM issues WHERE space_id = ?1 AND issue_id = ?2 AND deleted = 0",
                params![space_key, issue_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                    ))
                },
            )
            .optional()?;
        let Some((
            issue_key,
            title,
            description_md,
            status,
            priority,
            reporter_id,
            assignee_id,
            created_at_ms,
            updated_at_ms,
        )) = row
        else {
            return Ok(None);
        };
        let tags = load_issue_tags(&conn, &space_key, issue_id)?;
        let custom_fields = load_issue_custom_fields(&conn, &space_key, issue_id)?;
        Ok(Some(IssueView {
            space_id: space_key,
            issue_id: issue_id.to_string(),
            issue_key,
            title,
            description_md,
            status,
            priority,
            reporter_id,
            assignee_id,
            tags,
            custom_fields,
            created_at_ms,
            updated_at_ms,
        }))
    }

    pub fn list_issue_comments(
        &self,
        space_id: &SpaceId,
        issue_id: &str,
    ) -> rusqlite::Result<Vec<IssueCommentView>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT comment_id, author_id, body_md, timestamp_ms
             FROM issue_comments
             WHERE space_id = ?1 AND issue_id = ?2
             ORDER BY timestamp_ms ASC",
        )?;
        let rows = stmt
            .query_map(params![space_id.as_str_id(), issue_id], |r| {
                Ok(IssueCommentView {
                    comment_id: r.get(0)?,
                    author_id: r.get(1)?,
                    body_md: r.get(2)?,
                    timestamp_ms: r.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub(crate) fn reference_summaries(&self, space: &SpaceId)
        -> rusqlite::Result<Vec<(String, String, String, Option<String>)>> {
        let db = self.conn.lock().unwrap();
        let mut stmt = db.prepare_cached("SELECT issue_key,title,status,NULL FROM issues
            WHERE space_id=?1 AND deleted=0 UNION ALL
            SELECT pr_key,title,lower(state),repo_name FROM pull_requests WHERE space_id=?1")?;
        let rows = stmt.query_map([space.as_str_id()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect()
    }

    pub fn list_issues(&self, space_id: &SpaceId) -> rusqlite::Result<Vec<IssueView>> {
        self.advanced_search_issues(space_id, &IssueSearchFilter::default())
    }

    pub fn search_issues(
        &self,
        space_id: &SpaceId,
        fts_query: &str,
    ) -> rusqlite::Result<Vec<IssueView>> {
        self.advanced_search_issues(
            space_id,
            &IssueSearchFilter {
                q: Some(fts_query.to_string()),
                ..Default::default()
            },
        )
    }

    pub fn advanced_search_issues(
        &self,
        space_id: &SpaceId,
        filter: &IssueSearchFilter,
    ) -> rusqlite::Result<Vec<IssueView>> {
        let conn = self.conn.lock().unwrap();
        let space_key = space_id.as_str_id();
        let q_opt = filter.q.as_deref().map(str::trim).filter(|s| !s.is_empty());

        let base_rows: Vec<(
            String,
            String,
            String,
            String,
            String,
            String,
            String,
            Option<String>,
            i64,
            i64,
        )> = if let Some(fts_q) = q_opt {
            let mut stmt = conn.prepare(
                    "SELECT i.issue_id, i.issue_key, i.title, i.description_md, i.status, i.priority, i.reporter_id, i.assignee_id, i.created_at_ms, i.updated_at_ms
                     FROM issues_fts f
                     JOIN issues i ON i.space_id = f.space_id AND i.issue_id = f.issue_id
                     WHERE f.space_id = ?1 AND i.deleted = 0 AND issues_fts MATCH ?2
                     ORDER BY i.updated_at_ms DESC",
                )?;
            let rows = stmt
                .query_map(params![space_key, fts_q], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                        r.get(9)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        } else {
            let mut stmt = conn.prepare(
                    "SELECT issue_id, issue_key, title, description_md, status, priority, reporter_id, assignee_id, created_at_ms, updated_at_ms
                     FROM issues WHERE space_id = ?1 AND deleted = 0 ORDER BY updated_at_ms DESC",
                )?;
            let rows = stmt
                .query_map(params![space_key], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                        r.get(9)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };

        let status_f = filter
            .status
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let prio_f = filter
            .priority
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let ass_f = filter
            .assignee_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let rep_f = filter
            .reporter_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let tag_f = filter
            .tag
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let use_created = filter.date_field.as_deref() == Some("created");

        let mut out = Vec::new();
        for (
            issue_id,
            issue_key,
            title,
            description_md,
            status,
            priority,
            reporter_id,
            assignee_id,
            created_at_ms,
            updated_at_ms,
        ) in base_rows
        {
            if let Some(sf) = status_f {
                if status != sf {
                    continue;
                }
            }
            if let Some(pf) = prio_f {
                if priority != pf {
                    continue;
                }
            }
            if let Some(af) = ass_f {
                if af == "unassigned" {
                    if assignee_id.is_some() {
                        continue;
                    }
                } else if assignee_id.as_deref() != Some(af) {
                    continue;
                }
            }
            if let Some(rf) = rep_f {
                if reporter_id != rf {
                    continue;
                }
            }
            let cmp_ts = if use_created && created_at_ms > 0 {
                created_at_ms
            } else {
                updated_at_ms
            };
            if let Some(from) = filter.from_ms {
                if cmp_ts < from {
                    continue;
                }
            }
            if let Some(to) = filter.to_ms {
                if cmp_ts > to {
                    continue;
                }
            }
            let tags = load_issue_tags(&conn, &space_key, &issue_id)?;
            if let Some(tf) = tag_f {
                if !tags.iter().any(|t| t.eq_ignore_ascii_case(tf)) {
                    continue;
                }
            }
            let custom_fields = load_issue_custom_fields(&conn, &space_key, &issue_id)?;
            out.push(IssueView {
                space_id: space_key.clone(),
                issue_id,
                issue_key,
                title,
                description_md,
                status,
                priority,
                reporter_id,
                assignee_id,
                tags,
                custom_fields,
                created_at_ms,
                updated_at_ms,
            });
        }
        Ok(out)
    }

    pub fn get_issue_activity(
        &self,
        space_id: &SpaceId,
        issue_id: &str,
    ) -> rusqlite::Result<Vec<IssueActivityView>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT author_id, summary, timestamp_ms FROM issue_activity
             WHERE space_id = ?1 AND issue_id = ?2 ORDER BY timestamp_ms ASC",
        )?;
        let rows = stmt
            .query_map(params![space_id.as_str_id(), issue_id], |r| {
                Ok(IssueActivityView {
                    author_id: r.get(0)?,
                    summary: r.get(1)?,
                    timestamp_ms: r.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_issue_crdt_state(
        &self,
        space_id: &SpaceId,
        issue_id: &str,
    ) -> rusqlite::Result<Option<Vec<u8>>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT description_crdt FROM issues WHERE space_id = ?1 AND issue_id = ?2",
            params![space_id.as_str_id(), issue_id],
            |r| r.get(0),
        )
        .optional()
    }

    // Claim once per deadline on this device, including deadlines missed while offline.
    pub(crate) fn claim_due_issues(&self, user: &str, now: i64) -> rusqlite::Result<Vec<(String, String, String, i64)>> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut due = Vec::new();
        {
            let mut stmt = tx.prepare(
                "SELECT i.space_id, i.issue_id, i.issue_key, f.field_value
                 FROM issue_custom_fields f JOIN issues i USING(space_id, issue_id)
                 WHERE f.field_name='encollab.due_at_ms' AND i.deleted=0
                   AND lower(trim(i.status)) NOT IN ('done','closed','resolved','cancelled','canceled')
                   AND COALESCE(i.assignee_id, i.reporter_id)=?1
                   AND CAST(f.field_value AS INTEGER) BETWEEN 1 AND ?2
                   AND NOT EXISTS (SELECT 1 FROM calendar_reminder_fired
                       WHERE fire_key='issue:' || i.space_id || ':' || i.issue_id || ':' || f.field_value)")?;
            let mut rows = stmt.query(params![user, now])?;
            while let Some(row) = rows.next()? {
                let (space, id): (String, String) = (row.get(0)?, row.get(1)?);
                let Ok(deadline) = row.get::<_, String>(3)?.parse::<i64>() else { continue };
                let key = format!("issue:{space}:{id}:{deadline}");
                if tx.execute("INSERT OR IGNORE INTO calendar_reminder_fired (fire_key, fired_at_ms) VALUES (?1, ?2)",
                    params![key, now])? == 1 {
                    due.push((space, id, row.get(2)?, deadline));
                }
            }
        }
        tx.commit()?;
        Ok(due)
    }

    pub(crate) fn reminder_candidates(&self, now: i64) -> rusqlite::Result<Vec<CalendarEventView>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare_cached("SELECT space_id,event_id,title,start_ms,end_ms,rrule,reminder_minutes
            FROM calendar_events WHERE deleted=0 AND reminder_minutes>=0
            AND (rrule IS NOT NULL OR (end_ms>?1 AND start_ms<=?1+reminder_minutes*60000))")?;
        let rows = stmt.query_map([now], |r| Ok(CalendarEventView {
            space_id:r.get(0)?, event_id:r.get(1)?, title:r.get(2)?, start_ms:r.get(3)?,
            end_ms:r.get(4)?, rrule:r.get(5)?, reminder_minutes:r.get(6)?,
            invite_uid:None, timezone:String::new(), location:String::new(), description:String::new(),
            organizer_id:String::new(), rsvps:Vec::new(),
        }))?;
        rows.collect()
    }

    pub fn list_merged_calendar_events(
        &self,
        enabled_spaces: &[String],
    ) -> rusqlite::Result<Vec<CalendarEventView>> {
        self.calendar_rows(enabled_spaces, None, None)
    }

    pub(crate) fn calendar_rows(&self, enabled_spaces: &[String], space: Option<&str>,
        id: Option<&str>) -> rusqlite::Result<Vec<CalendarEventView>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT space_id, event_id, invite_uid, title, start_ms, end_ms, timezone, rrule, reminder_minutes, location, description, organizer_id
             FROM calendar_events WHERE deleted = 0 AND (?1 IS NULL OR space_id=?1)
             AND (?2 IS NULL OR event_id=?2) ORDER BY start_ms ASC",
        )?;
        let rows: Vec<_> = stmt
            .query_map(params![space,id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, i32>(8)?,
                    r.get::<_, String>(9)?,
                    r.get::<_, String>(10)?,
                    r.get::<_, String>(11)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut by_event = std::collections::HashMap::<(String,String), Vec<(String,RsvpStatus)>>::new();
        let mut stmt = conn.prepare(
            "SELECT r.space_id, r.event_id, r.user_id, r.status FROM calendar_rsvps r
             JOIN calendar_events e ON e.space_id=r.space_id AND e.event_id=r.event_id
             WHERE e.deleted=0 AND (?1 IS NULL OR r.space_id=?1) AND (?2 IS NULL OR r.event_id=?2)
             ORDER BY r.space_id,r.event_id,r.user_id",
        )?;
        let mut answers = stmt.query(params![space, id])?;
        while let Some(r) = answers.next()? {
            let status = match r.get::<_, String>(3)?.as_str() {
                "accepted" => RsvpStatus::Accepted,
                "tentative" => RsvpStatus::Tentative,
                _ => RsvpStatus::Declined,
            };
            by_event.entry((r.get(0)?, r.get(1)?)).or_default().push((r.get(2)?, status));
        }
        let mut out = Vec::new();
        for (
            space_id,
            event_id,
            invite_uid,
            title,
            start_ms,
            end_ms,
            timezone,
            rrule,
            reminder_minutes,
            location,
            description,
            organizer_id,
        ) in rows
        {
            if !enabled_spaces.is_empty() && !enabled_spaces.contains(&space_id) {
                continue;
            }
            let rsvps = by_event.remove(&(space_id.clone(), event_id.clone())).unwrap_or_default();
            out.push(CalendarEventView {
                space_id,
                event_id,
                invite_uid,
                title,
                start_ms,
                end_ms,
                timezone,
                rrule,
                reminder_minutes,
                location,
                description,
                organizer_id,
                rsvps,
            });
        }
        Ok(out)
    }

    pub fn reminder_already_fired(&self, fire_key: &str) -> rusqlite::Result<bool> {
        let conn = self.conn.lock().unwrap();
        let found: Option<i64> = conn
            .query_row(
                "SELECT fired_at_ms FROM calendar_reminder_fired WHERE fire_key = ?1",
                params![fire_key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    pub fn mark_reminder_fired(&self, fire_key: &str, fired_at_ms: i64) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO calendar_reminder_fired (fire_key, fired_at_ms) VALUES (?1, ?2)",
            params![fire_key, fired_at_ms],
        )?;
        Ok(())
    }

    pub fn list_files(&self, space_id: &SpaceId) -> rusqlite::Result<Vec<FileEntryView>> {
        self.file_rows(space_id, None, None)
    }

    pub(crate) fn file_rows(&self, space_id: &SpaceId, path: Option<&str>,
        version: Option<&str>) -> rusqlite::Result<Vec<FileEntryView>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT path, version_id, mime_type,
                    COALESCE(length(CAST(live_text AS BLOB)), total_size),
                    (is_live_doc OR live_text IS NOT NULL),
                    MAX(updated_at_ms, COALESCE(edited_at_ms, updated_at_ms)), author_id
             FROM current_files WHERE space_id = ?1 AND (?2 IS NULL OR path=?2 OR version_id=?3) ORDER BY path ASC",
        )?;
        let rows = stmt
            .query_map(params![space_id.as_str_id(),path,version], |r| {
                Ok(FileEntryView {
                    space_id: space_id.as_str_id(),
                    path: r.get(0)?,
                    version_id: r.get(1)?,
                    mime_type: r.get(2)?,
                    total_size: r.get::<_, i64>(3)?.max(0) as u64,
                    is_live_doc: r.get::<_, i64>(4)? != 0,
                    updated_at_ms: r.get(5)?,
                    author_id: r.get(6)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_file_record(
        &self,
        space_id: &SpaceId,
        path: &str,
    ) -> rusqlite::Result<Option<StoredFileRecord>> {
        Ok(self.file_for_download(space_id, path)?.map(|(record, _)| record))
    }

    // Read the active manifest and its rendered text in a single SQLite snapshot.
    pub(crate) fn file_for_download(
        &self,
        space_id: &SpaceId,
        path: &str,
    ) -> rusqlite::Result<Option<(StoredFileRecord, Option<String>)>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT version_id, mime_type, total_size, wrapped_fek_cbor, chunks_json, epoch, is_live_doc, live_text
             FROM current_files WHERE space_id = ?1 AND path = ?2",
            params![space_id.as_str_id(), path],
            |r| {
                Ok((StoredFileRecord {
                    space_id: space_id.as_str_id(),
                    path: path.to_string(),
                    version_id: r.get(0)?,
                    mime_type: r.get(1)?,
                    total_size: r.get::<_, i64>(2)?.max(0) as u64,
                    wrapped_fek_cbor: r.get(3)?,
                    chunks_json: r.get(4)?,
                    epoch: r.get::<_, i64>(5)? as u32,
                    is_live_doc: r.get::<_, i64>(6)? != 0,
                }, r.get(7)?))
            },
        )
        .optional()
    }

    pub fn get_live_doc(
        &self,
        space_id: &SpaceId,
        doc_path: &str,
    ) -> rusqlite::Result<Option<(Vec<u8>, String)>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT crdt_state, rendered_md FROM live_doc_crdt WHERE space_id = ?1 AND doc_path = ?2",
            params![space_id.as_str_id(), doc_path],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
    }

    pub fn list_git_repos(&self, space_id: &SpaceId) -> rusqlite::Result<Vec<GitRepoView>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            // Two offline devices can create the same named repository. Pick the
            // same representative regardless of delivery order, including old rows.
            "SELECT repo_id, repo_name, description, default_branch FROM git_repos AS r
             WHERE space_id = ?1 AND repo_id = (
                 SELECT MIN(repo_id) FROM git_repos WHERE space_id = r.space_id AND repo_name = r.repo_name
             ) ORDER BY repo_name ASC",
        )?;
        let rows = stmt
            .query_map(params![space_id.as_str_id()], |r| {
                Ok(GitRepoView {
                    space_id: space_id.as_str_id(),
                    repo_id: r.get(0)?,
                    repo_name: r.get(1)?,
                    description: r.get(2)?,
                    default_branch: r.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn list_git_links_for_issue(
        &self,
        space_id: &SpaceId,
        issue_key: &str,
    ) -> rusqlite::Result<Vec<(String, String, String)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT repo_id, ref_name, commit_oid FROM git_issue_links WHERE space_id = ?1 AND UPPER(issue_key) = UPPER(?2)",
        )?;
        let rows = stmt
            .query_map(params![space_id.as_str_id(), issue_key], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_issue_by_key(
        &self,
        space_id: &SpaceId,
        issue_key: &str,
    ) -> rusqlite::Result<Option<IssueView>> {
        let issue_id: Option<String> = {
            let conn = self.conn.lock().unwrap();
            conn.query_row(
                "SELECT issue_id FROM issues WHERE space_id = ?1 AND UPPER(issue_key) = UPPER(?2) AND deleted = 0",
                params![space_id.as_str_id(), issue_key],
                |r| r.get(0),
            )
            .optional()?
        };
        match issue_id {
            Some(id) => self.get_issue(space_id, &id),
            None => Ok(None),
        }
    }

    pub fn list_issue_links(
        &self,
        space_id: &SpaceId,
        issue_id: &str,
    ) -> rusqlite::Result<Vec<IssueLinkView>> {
        let conn = self.conn.lock().unwrap();
        let space_key = space_id.as_str_id();
        let mut out = Vec::new();

        // 1. Outgoing links from `issue_id`
        let mut stmt = conn.prepare(
            "SELECT link_id, relation, target_kind, target_id, target_meta_json
             FROM issue_links WHERE space_id = ?1 AND source_issue_id = ?2
             ORDER BY created_at_ms ASC",
        )?;
        let outgoing: Vec<(String, String, String, String, String)> = stmt
            .query_map(params![space_key, issue_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        for (link_id, rel, tkind, tid, tmeta) in outgoing {
            let (dir, disp_rel) = match rel.as_str() {
                "parent" => ("outgoing", "parent_of"),
                "blocks" => ("outgoing", "blocks"),
                _ => ("undirectional", "references"),
            };
            let (label, sublabel) = match tkind.as_str() {
                "issue" => {
                    let row: Option<(String, String, String)> = conn
                        .query_row(
                            "SELECT issue_key, title, status FROM issues WHERE space_id = ?1 AND issue_id = ?2 AND deleted = 0",
                            params![space_key, tid],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                        )
                        .optional()?;
                    match row {
                        Some((k, t, st)) => (k, format!("{t} [{st}]")),
                        None => (tid.clone(), "(deleted issue)".to_string()),
                    }
                }
                "git_commit" => {
                    let v: serde_json::Value = serde_json::from_str(&tmeta).unwrap_or_default();
                    let repo = v
                        .get("repo_name")
                        .and_then(|x| x.as_str())
                        .unwrap_or("repo");
                    let rref = v.get("ref_name").and_then(|x| x.as_str()).unwrap_or("");
                    let short_oid: String = tid.chars().take(10).collect();
                    (format!("{repo} @ {short_oid}"), rref.to_string())
                }
                "file" => (tid.clone(), "Workspace file".to_string()),
                "calendar_event" => {
                    let row: Option<(String, i64)> = conn
                        .query_row(
                            "SELECT title, start_ms FROM calendar_events WHERE space_id = ?1 AND event_id = ?2 AND deleted = 0",
                            params![space_key, tid],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .optional()?;
                    match row {
                        Some((title, start_ms)) => {
                            let dt = chrono::DateTime::from_timestamp_millis(start_ms)
                                .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
                                .unwrap_or_default();
                            (title, dt)
                        }
                        None => (tid.clone(), "Calendar event".to_string()),
                    }
                }
                _ => (tid.clone(), String::new()),
            };
            out.push(IssueLinkView {
                link_id,
                direction: dir.to_string(),
                relation: disp_rel.to_string(),
                target_kind: tkind,
                target_id: tid,
                target_label: label,
                target_sublabel: sublabel,
                target_meta_json: tmeta,
            });
        }

        // 2. Incoming links where another issue links to `issue_id`
        let mut stmt = conn.prepare(
            "SELECT l.link_id, l.relation, l.source_issue_id, i.issue_key, i.title, i.status
             FROM issue_links l
             JOIN issues i ON i.space_id = l.space_id AND i.issue_id = l.source_issue_id
             WHERE l.space_id = ?1 AND l.target_kind = 'issue' AND l.target_id = ?2 AND i.deleted = 0
             ORDER BY l.created_at_ms ASC",
        )?;
        let incoming: Vec<(String, String, String, String, String, String)> = stmt
            .query_map(params![space_key, issue_id], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        for (link_id, rel, src_id, src_key, src_title, src_status) in incoming {
            if src_id == issue_id {
                continue;
            }
            let (dir, disp_rel) = match rel.as_str() {
                "parent" => ("incoming", "child_of"),
                "blocks" => ("incoming", "blocked_by"),
                _ => ("undirectional", "references"),
            };
            out.push(IssueLinkView {
                link_id,
                direction: dir.to_string(),
                relation: disp_rel.to_string(),
                target_kind: "issue".to_string(),
                target_id: src_id,
                target_label: src_key,
                target_sublabel: format!("{src_title} [{src_status}]"),
                target_meta_json: "{}".to_string(),
            });
        }

        Ok(out)
    }

    pub fn list_pull_requests(
        &self,
        space_id: &SpaceId,
        repo_name: Option<&str>,
    ) -> rusqlite::Result<Vec<PullRequestView>> {
        let conn = self.conn.lock().unwrap();
        let space_key = space_id.as_str_id();
        let mut stmt = conn.prepare(
            "SELECT pr_id, pr_number, pr_key, repo_name, title, description_md, source_branch, target_branch, author_id, state, merged_commit_oid, created_at_ms, updated_at_ms
             FROM pull_requests WHERE space_id = ?1 ORDER BY pr_number DESC",
        )?;
        let rows: Vec<_> = stmt
            .query_map(params![space_key], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, String>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, i64>(11)?,
                    r.get::<_, i64>(12)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut out = Vec::new();
        for (
            pr_id,
            pr_number,
            pr_key,
            rname,
            title,
            description_md,
            source_branch,
            target_branch,
            author_id,
            state_s,
            merged_commit_oid,
            created_at_ms,
            updated_at_ms,
        ) in rows
        {
            if let Some(rn) = repo_name {
                if rname != rn {
                    continue;
                }
            }
            let approvals_count = count_pr_approvals(&conn, &space_key, &pr_id)?;
            out.push(PullRequestView {
                space_id: space_key.clone(),
                pr_id,
                pr_number: pr_number.max(0) as u64,
                pr_key,
                repo_name: rname,
                title,
                description_md,
                source_branch,
                target_branch,
                author_id,
                state: str_to_pr_state(&state_s),
                merged_commit_oid,
                approvals_count,
                created_at_ms,
                updated_at_ms,
            });
        }
        Ok(out)
    }

    pub fn get_pull_request(
        &self,
        space_id: &SpaceId,
        id_or_key: &str,
    ) -> rusqlite::Result<Option<PullRequestView>> {
        let all = self.list_pull_requests(space_id, None)?;
        Ok(all
            .into_iter()
            .find(|p| p.pr_id == id_or_key || p.pr_key.eq_ignore_ascii_case(id_or_key)))
    }

    pub fn list_pr_reviews(
        &self,
        space_id: &SpaceId,
        pr_id: &str,
    ) -> rusqlite::Result<Vec<PrReviewView>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT review_id, pr_id, reviewer_id, verdict, body_md, timestamp_ms
             FROM pull_request_reviews WHERE space_id = ?1 AND pr_id = ?2 ORDER BY timestamp_ms ASC",
        )?;
        let rows = stmt
            .query_map(params![space_id.as_str_id(), pr_id], |r| {
                let v_s: String = r.get(3)?;
                Ok(PrReviewView {
                    review_id: r.get(0)?,
                    pr_id: r.get(1)?,
                    reviewer_id: r.get(2)?,
                    verdict: str_to_pr_verdict(&v_s),
                    body_md: r.get(4)?,
                    timestamp_ms: r.get(5)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Export the complete materialized state of `space_id` into canonical CBOR
    /// for creating a signed, encrypted compaction snapshot.
    pub fn export_space_snapshot_cbor(&self, space_id: &SpaceId) -> anyhow::Result<(u64, Vec<u8>)> {
        let conn = self.conn.lock().unwrap();
        let space_key = space_id.as_str_id();
        let up_to_seq: u64 = conn
            .query_row(
                "SELECT last_seq FROM sync_cursors WHERE space_id = ?1",
                params![space_key],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(0)
            .max(0) as u64;

        let workspace: Option<(String, String, String, String)> = conn
            .query_row(
                "SELECT name, description, issue_prefix, kanban_columns_json FROM workspaces WHERE space_id = ?1",
                params![space_key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;

        let mut stmt =
            conn.prepare("SELECT channel_id, name, topic FROM channels WHERE space_id = ?1")?;
        let channels: Vec<(String, String, String)> = stmt
            .query_map(params![space_key], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut stmt = conn.prepare(
            "SELECT channel_id, message_id, author_id, body_md, reply_to, calendar_invite_json, wall_ms, logical, node_id
             FROM chat_messages WHERE space_id = ?1",
        )?;
        let messages: Vec<(
            String,
            String,
            String,
            String,
            Option<String>,
            Option<String>,
            i64,
            i64,
            i64,
        )> = stmt
            .query_map(params![space_key], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut stmt = conn.prepare(
            "SELECT issue_id, issue_key, title, description_md, description_crdt, status, priority, reporter_id, assignee_id, created_at_ms, updated_at_ms, deleted
             FROM issues WHERE space_id = ?1",
        )?;
        let issues: Vec<(
            String,
            String,
            String,
            String,
            Vec<u8>,
            String,
            String,
            String,
            Option<String>,
            i64,
            i64,
            i64,
        )> = stmt
            .query_map(params![space_key], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                    r.get(11)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut stmt = conn.prepare("SELECT issue_id, tag FROM issue_tags WHERE space_id = ?1")?;
        let issue_tags: Vec<(String, String)> = stmt
            .query_map(params![space_key], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut stmt = conn.prepare(
            "SELECT issue_id, field_name, field_value FROM issue_custom_fields WHERE space_id = ?1",
        )?;
        let issue_cfs: Vec<(String, String, String)> = stmt
            .query_map(params![space_key], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut stmt = conn.prepare("SELECT issue_id, comment_id, author_id, body_md, timestamp_ms FROM issue_comments WHERE space_id = ?1")?;
        let issue_comments: Vec<(String, String, String, String, i64)> = stmt
            .query_map(params![space_key], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut stmt = conn.prepare(
            "SELECT event_id, invite_uid, title, start_ms, end_ms, timezone, rrule, location, description, organizer_id, deleted
             FROM calendar_events WHERE space_id = ?1",
        )?;
        let cal_events: Vec<(
            String,
            Option<String>,
            String,
            i64,
            i64,
            String,
            Option<String>,
            String,
            String,
            String,
            i64,
        )> = stmt
            .query_map(params![space_key], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut stmt = conn.prepare(
            "SELECT event_id, reminder_minutes FROM calendar_events WHERE space_id = ?1",
        )?;
        let cal_event_reminders: Vec<(String, i32)> = stmt
            .query_map(params![space_key], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut stmt = conn
            .prepare("SELECT event_id, user_id, status FROM calendar_rsvps WHERE space_id = ?1")?;
        let cal_rsvps: Vec<(String, String, String)> = stmt
            .query_map(params![space_key], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut stmt = conn.prepare(
            "SELECT path, version_id, mime_type, total_size, wrapped_fek_cbor, chunks_json, epoch, is_live_doc, updated_at_ms, author_id, deleted
             FROM files WHERE space_id = ?1",
        )?;
        let files: Vec<(
            String,
            String,
            String,
            i64,
            Vec<u8>,
            String,
            i64,
            i64,
            i64,
            String,
            i64,
        )> = stmt
            .query_map(params![space_key], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut stmt = conn.prepare("SELECT doc_path, crdt_state, rendered_md, updated_at_ms FROM live_doc_crdt WHERE space_id = ?1")?;
        let live_docs: Vec<(String, Vec<u8>, String, i64)> = stmt
            .query_map(params![space_key], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut stmt = conn.prepare("SELECT repo_id, repo_name, description, default_branch FROM git_repos WHERE space_id = ?1")?;
        let git_repos: Vec<(String, String, String, String)> = stmt
            .query_map(params![space_key], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut stmt = conn.prepare(
            "SELECT entity_key, field_name, wall_ms, logical, node_id, event_hash FROM lww_clocks WHERE entity_key LIKE ?1",
        )?;
        let lww_clocks: Vec<(String, String, i64, i64, i64, String)> = stmt
            .query_map(params![format!("%:{space_key}%")], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut stmt = conn.prepare(
            "SELECT pr_id, pr_number, pr_key, repo_name, title, description_md, source_branch, target_branch, author_id, state, merged_commit_oid, created_at_ms, updated_at_ms
             FROM pull_requests WHERE space_id = ?1",
        )?;
        let pull_requests: Vec<(
            String,
            i64,
            String,
            String,
            String,
            String,
            String,
            String,
            String,
            String,
            Option<String>,
            i64,
            i64,
        )> = stmt
            .query_map(params![space_key], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                    r.get(11)?,
                    r.get(12)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut stmt = conn.prepare(
            "SELECT pr_id, review_id, reviewer_id, verdict, body_md, timestamp_ms
             FROM pull_request_reviews WHERE space_id = ?1",
        )?;
        let pull_request_reviews: Vec<(String, String, String, String, String, i64)> = stmt
            .query_map(params![space_key], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut stmt = conn
            .prepare("SELECT message_id, user_id, emoji FROM chat_reactions WHERE space_id = ?1")?;
        let chat_reactions: Vec<(String, String, String)> = stmt
            .query_map(params![space_key], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut stmt = conn.prepare(
            "SELECT message_id FROM chat_messages WHERE space_id = ?1 AND also_in_channel != 0",
        )?;
        let also_in_channel_ids: Vec<String> = stmt
            .query_map(params![space_key], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let mut stmt = conn.prepare(
            "SELECT link_id, source_issue_id, relation, target_kind, target_id, target_meta_json, author_id, created_at_ms
             FROM issue_links WHERE space_id = ?1",
        )?;
        let issue_links: Vec<(String, String, String, String, String, String, String, i64)> = stmt
            .query_map(params![space_key], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let snap = SpaceSnapshotPayload {
            up_to_seq,
            issue_fields_json: conn.query_row(
                "SELECT issue_fields_json FROM workspaces WHERE space_id=?1",
                params![space_key], |r| r.get(0),
            ).optional()?,
            workspace,
            channels,
            messages,
            issues,
            issue_tags,
            issue_cfs,
            issue_comments,
            cal_events,
            cal_event_reminders,
            cal_rsvps,
            files,
            live_docs,
            git_repos,
            lww_clocks,
            pull_requests,
            pull_request_reviews,
            chat_reactions,
            also_in_channel_ids,
            issue_links,
            issue_views: {
                let mut stmt = conn.prepare(
                    "SELECT view_id, name, filter_json, list_json, author_id, deleted
                     FROM issue_views WHERE space_id = ?1",
                )?;
                let rows = stmt
                    .query_map(params![space_key], |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                rows
            },
        };
        Ok((up_to_seq, encollab_crypto::to_cbor(&snap)?))
    }

    /// Restore a verified & decrypted compaction snapshot into local SQLite and advance `sync_cursors`.
    pub fn import_space_snapshot_cbor(
        &self,
        space_id: &SpaceId,
        cbor_bytes: &[u8],
    ) -> anyhow::Result<u64> {
        let snap: SpaceSnapshotPayload = encollab_crypto::from_cbor(cbor_bytes)?;
        let conn = self.conn.lock().unwrap();
        let space_key = space_id.as_str_id();

        if let Some((name, desc, prefix, cols)) = snap.workspace {
            conn.execute(
                "INSERT OR REPLACE INTO workspaces (space_id, name, description, issue_prefix, kanban_columns_json, issue_fields_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, COALESCE(?6, '[]'))",
                params![space_key, name, desc, prefix, cols, snap.issue_fields_json],
            )?;
        }
        for (cid, name, topic) in snap.channels {
            conn.execute(
                "INSERT OR REPLACE INTO channels (space_id, channel_id, name, topic) VALUES (?1, ?2, ?3, ?4)",
                params![space_key, cid, name, topic],
            )?;
        }
        for (cid, mid, aid, body, reply, inv, wall, log, node) in snap.messages {
            let n = conn.execute(
                "INSERT OR IGNORE INTO chat_messages (space_id, channel_id, message_id, author_id, body_md, reply_to, calendar_invite_json, wall_ms, logical, node_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![space_key, cid, mid, aid, body, reply, inv, wall, log, node],
            )?;
            if n > 0 {
                conn.execute(
                    "INSERT INTO chat_fts (space_id, channel_id, message_id, body_md) VALUES (?1, ?2, ?3, ?4)",
                    params![space_key, cid, mid, body],
                )?;
            }
        }
        for (iid, key, title, desc, crdt, status, prio, rep, ass, crt, upd, del) in snap.issues {
            conn.execute(
                "INSERT OR REPLACE INTO issues (space_id, issue_id, issue_key, title, description_md, description_crdt, status, priority, reporter_id, assignee_id, created_at_ms, updated_at_ms, deleted)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![space_key, iid, key, title, desc, crdt, status, prio, rep, ass, crt, upd, del],
            )?;
        }
        for (iid, tag) in snap.issue_tags {
            conn.execute(
                "INSERT OR REPLACE INTO issue_tags (space_id, issue_id, tag) VALUES (?1, ?2, ?3)",
                params![space_key, iid, tag],
            )?;
        }
        for (iid, k, v) in snap.issue_cfs {
            conn.execute(
                "INSERT OR REPLACE INTO issue_custom_fields (space_id, issue_id, field_name, field_value) VALUES (?1, ?2, ?3, ?4)",
                params![space_key, iid, k, v],
            )?;
        }
        for (iid, cid, aid, body, ts) in snap.issue_comments {
            conn.execute(
                "INSERT OR IGNORE INTO issue_comments (space_id, issue_id, comment_id, author_id, body_md, timestamp_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![space_key, iid, cid, aid, body, ts],
            )?;
        }
        // Rebuild issue FTS index for all restored issues
        let mut stmt = conn.prepare("SELECT issue_id FROM issues WHERE space_id = ?1")?;
        let issue_ids: Vec<String> = stmt
            .query_map(params![space_key], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);
        for iid in issue_ids {
            reindex_issue_fts(&conn, &space_key, &iid)?;
        }

        for (eid, iuid, title, start, end, tz, rrule, loc, desc, org, del) in snap.cal_events {
            conn.execute(
                "INSERT OR REPLACE INTO calendar_events (space_id, event_id, invite_uid, title, start_ms, end_ms, timezone, rrule, location, description, organizer_id, deleted)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![space_key, eid, iuid, title, start, end, tz, rrule, loc, desc, org, del],
            )?;
        }
        for (eid, reminder_minutes) in snap.cal_event_reminders {
            conn.execute(
                "UPDATE calendar_events SET reminder_minutes = ?1 WHERE space_id = ?2 AND event_id = ?3",
                params![reminder_minutes, space_key, eid],
            )?;
        }
        for (eid, uid, st) in snap.cal_rsvps {
            conn.execute(
                "INSERT OR REPLACE INTO calendar_rsvps (space_id, event_id, user_id, status) VALUES (?1, ?2, ?3, ?4)",
                params![space_key, eid, uid, st],
            )?;
        }
        for (path, ver, mime, sz, fek, chunks, ep, live, upd, aid, del) in snap.files {
            conn.execute(
                "INSERT OR REPLACE INTO files (space_id, path, version_id, mime_type, total_size, wrapped_fek_cbor, chunks_json, epoch, is_live_doc, updated_at_ms, author_id, deleted)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![space_key, path, ver, mime, sz, fek, chunks, ep, live, upd, aid, del],
            )?;
        }
        for (dp, crdt, md, upd) in snap.live_docs {
            conn.execute(
                "INSERT OR REPLACE INTO live_doc_crdt (space_id, doc_path, crdt_state, rendered_md, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![space_key, dp, crdt, md, upd],
            )?;
        }
        for (rid, name, desc, def_br) in snap.git_repos {
            conn.execute(
                "INSERT OR REPLACE INTO git_repos (space_id, repo_id, repo_name, description, default_branch)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![space_key, rid, name, desc, def_br],
            )?;
        }
        for (ek, fnm, wall, log, node, eh) in snap.lww_clocks {
            conn.execute(
                "INSERT OR REPLACE INTO lww_clocks (entity_key, field_name, wall_ms, logical, node_id, event_hash)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![ek, fnm, wall, log, node, eh],
            )?;
        }
        for (pid, pnum, pkey, rname, title, desc, src, dst, auth, st, moid, crt, upd) in
            snap.pull_requests
        {
            conn.execute(
                "INSERT OR REPLACE INTO pull_requests (space_id, pr_id, pr_number, pr_key, repo_name, title, description_md, source_branch, target_branch, author_id, state, merged_commit_oid, created_at_ms, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![space_key, pid, pnum, pkey, rname, title, desc, src, dst, auth, st, moid, crt, upd],
            )?;
        }
        for (pid, rid, rev, verd, body, ts) in snap.pull_request_reviews {
            conn.execute(
                "INSERT OR IGNORE INTO pull_request_reviews (space_id, pr_id, review_id, reviewer_id, verdict, body_md, timestamp_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![space_key, pid, rid, rev, verd, body, ts],
            )?;
        }
        for (mid, uid, emoji) in snap.chat_reactions {
            conn.execute(
                "INSERT OR REPLACE INTO chat_reactions (space_id, message_id, user_id, emoji)
                 VALUES (?1, ?2, ?3, ?4)",
                params![space_key, mid, uid, emoji],
            )?;
        }
        for mid in snap.also_in_channel_ids {
            conn.execute(
                "UPDATE chat_messages SET also_in_channel = 1 WHERE space_id = ?1 AND message_id = ?2",
                params![space_key, mid],
            )?;
        }
        for (lid, src, rel, tk, tid, tmeta, auth, ts) in snap.issue_links {
            conn.execute(
                "INSERT OR REPLACE INTO issue_links
                 (space_id, link_id, source_issue_id, relation, target_kind, target_id, target_meta_json, author_id, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![space_key, lid, src, rel, tk, tid, tmeta, auth, ts],
            )?;
        }
        for (view_id, name, filter_json, list_json, author_id, deleted) in snap.issue_views {
            conn.execute(
                "INSERT OR REPLACE INTO issue_views
                 (space_id, view_id, name, filter_json, list_json, author_id, deleted)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![space_key, view_id, name, filter_json, list_json, author_id, deleted],
            )?;
        }
        conn.execute(
            "INSERT INTO sync_cursors (space_id, last_seq) VALUES (?1, ?2)
             ON CONFLICT(space_id) DO UPDATE SET last_seq = MAX(last_seq, excluded.last_seq)",
            params![space_key, snap.up_to_seq as i64],
        )?;
        Ok(snap.up_to_seq)
    }
}

#[derive(Serialize, Deserialize)]
struct SpaceSnapshotPayload {
    up_to_seq: u64,
    workspace: Option<(String, String, String, String)>,
    #[serde(default)]
    issue_fields_json: Option<String>,
    channels: Vec<(String, String, String)>,
    messages: Vec<(
        String,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        i64,
        i64,
        i64,
    )>,
    issues: Vec<(
        String,
        String,
        String,
        String,
        Vec<u8>,
        String,
        String,
        String,
        Option<String>,
        i64,
        i64,
        i64,
    )>,
    issue_tags: Vec<(String, String)>,
    issue_cfs: Vec<(String, String, String)>,
    issue_comments: Vec<(String, String, String, String, i64)>,
    cal_events: Vec<(
        String,
        Option<String>,
        String,
        i64,
        i64,
        String,
        Option<String>,
        String,
        String,
        String,
        i64,
    )>,
    #[serde(default)]
    cal_event_reminders: Vec<(String, i32)>,
    cal_rsvps: Vec<(String, String, String)>,
    files: Vec<(
        String,
        String,
        String,
        i64,
        Vec<u8>,
        String,
        i64,
        i64,
        i64,
        String,
        i64,
    )>,
    live_docs: Vec<(String, Vec<u8>, String, i64)>,
    git_repos: Vec<(String, String, String, String)>,
    lww_clocks: Vec<(String, String, i64, i64, i64, String)>,
    #[serde(default)]
    pull_requests: Vec<(
        String,
        i64,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        Option<String>,
        i64,
        i64,
    )>,
    #[serde(default)]
    pull_request_reviews: Vec<(String, String, String, String, String, i64)>,
    #[serde(default)]
    chat_reactions: Vec<(String, String, String)>,
    #[serde(default)]
    also_in_channel_ids: Vec<String>,
    #[serde(default)]
    issue_links: Vec<(String, String, String, String, String, String, String, i64)>,
    #[serde(default)]
    issue_views: Vec<(String, String, String, String, String, i64)>,
}

pub fn decode_chunks_json(json: &str) -> anyhow::Result<Vec<FileChunkRef>> {
    Ok(serde_json::from_str(json)?)
}

/// Merge a `yrs` CRDT v1 update into an existing state blob and return `(new_state_bytes, rendered_text)`.
pub fn merge_yrs_text(
    existing_state: &[u8],
    incoming_update: &[u8],
) -> anyhow::Result<(Vec<u8>, String)> {
    let doc = Doc::new();
    let text = doc.get_or_insert_text("content");
    {
        let mut txn = doc.transact_mut();
        if !existing_state.is_empty() {
            let u0 = Update::decode_v1(existing_state)
                .map_err(|e| anyhow::anyhow!("decode existing yrs state: {e}"))?;
            txn.apply_update(u0)
                .map_err(|e| anyhow::anyhow!("apply existing yrs state: {e}"))?;
        }
        if !incoming_update.is_empty() {
            let u1 = Update::decode_v1(incoming_update)
                .map_err(|e| anyhow::anyhow!("decode incoming yrs update: {e}"))?;
            txn.apply_update(u1)
                .map_err(|e| anyhow::anyhow!("apply incoming yrs update: {e}"))?;
        }
    }
    let txn = doc.transact();
    let rendered = text.get_string(&txn);
    let merged = txn.encode_state_as_update_v1(&StateVector::default());
    Ok((merged, rendered))
}

fn lww_accept(
    conn: &Connection,
    entity_key: &str,
    field_name: &str,
    hlc: HlcTimestamp,
    event_hash: &str,
) -> rusqlite::Result<bool> {
    let existing: Option<(i64, i64, i64, String)> = conn
        .query_row(
            "SELECT wall_ms, logical, node_id, event_hash FROM lww_clocks WHERE entity_key = ?1 AND field_name = ?2",
            params![entity_key, field_name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let incoming_tuple = (
        hlc.wall_ms,
        hlc.logical as i64,
        hlc.node_id as i64,
        event_hash.to_string(),
    );
    if let Some(cur) = existing {
        if incoming_tuple < cur {
            return Ok(false);
        }
    }
    conn.execute(
        "INSERT INTO lww_clocks (entity_key, field_name, wall_ms, logical, node_id, event_hash)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(entity_key, field_name) DO UPDATE SET
            wall_ms = excluded.wall_ms,
            logical = excluded.logical,
            node_id = excluded.node_id,
            event_hash = excluded.event_hash",
        params![
            entity_key,
            field_name,
            hlc.wall_ms,
            hlc.logical as i64,
            hlc.node_id as i64,
            event_hash
        ],
    )?;
    Ok(true)
}

fn record_activity(
    conn: &Connection,
    space_key: &str,
    issue_id: &str,
    author_id: &str,
    summary: &str,
    timestamp_ms: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO issue_activity (space_id, issue_id, author_id, summary, timestamp_ms)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![space_key, issue_id, author_id, summary, timestamp_ms],
    )?;
    Ok(())
}

fn load_issue_tags(
    conn: &Connection,
    space_key: &str,
    issue_id: &str,
) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT tag FROM issue_tags WHERE space_id = ?1 AND issue_id = ?2 ORDER BY tag ASC",
    )?;
    let rows = stmt
        .query_map(params![space_key, issue_id], |r| r.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn load_issue_custom_fields(
    conn: &Connection,
    space_key: &str,
    issue_id: &str,
) -> rusqlite::Result<Vec<(String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT field_name, field_value FROM issue_custom_fields WHERE space_id = ?1 AND issue_id = ?2 ORDER BY field_name ASC",
    )?;
    let rows = stmt
        .query_map(params![space_key, issue_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn reindex_issue_fts(conn: &Connection, space_key: &str, issue_id: &str) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM issues_fts WHERE space_id = ?1 AND issue_id = ?2",
        params![space_key, issue_id],
    )?;
    let row: Option<(String, String, String)> = conn
        .query_row(
            "SELECT issue_key, title, description_md FROM issues WHERE space_id = ?1 AND issue_id = ?2 AND deleted = 0",
            params![space_key, issue_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    if let Some((issue_key, title, description_md)) = row {
        let tags = load_issue_tags(conn, space_key, issue_id)?.join(" ");
        let cfs = load_issue_custom_fields(conn, space_key, issue_id)?
            .into_iter()
            .map(|(k, v)| format!("{k}:{v}"))
            .collect::<Vec<_>>()
            .join(" ");
        let mut cstmt = conn
            .prepare("SELECT body_md FROM issue_comments WHERE space_id = ?1 AND issue_id = ?2")?;
        let comments = cstmt
            .query_map(params![space_key, issue_id], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?
            .join(" ");
        conn.execute(
            "INSERT INTO issues_fts (space_id, issue_id, issue_key, title, body, tags, custom_fields)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                space_key,
                issue_id,
                issue_key,
                title,
                format!("{description_md} {comments}"),
                tags,
                cfs
            ],
        )?;
    }
    Ok(())
}

fn init_local_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS sync_cursors (
            space_id TEXT PRIMARY KEY,
            last_seq INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS applied_events (
            event_hash TEXT PRIMARY KEY,
            space_id TEXT NOT NULL,
            seq INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS lww_clocks (
            entity_key TEXT NOT NULL,
            field_name TEXT NOT NULL,
            wall_ms INTEGER NOT NULL,
            logical INTEGER NOT NULL,
            node_id INTEGER NOT NULL,
            event_hash TEXT NOT NULL,
            PRIMARY KEY (entity_key, field_name)
        );
        CREATE TABLE IF NOT EXISTS workspaces (
            space_id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            description TEXT NOT NULL,
            issue_prefix TEXT NOT NULL,
            kanban_columns_json TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS contacts (
            user_id TEXT PRIMARY KEY,
            display_name TEXT NOT NULL,
            accepted INTEGER NOT NULL DEFAULT 0,
            ignored INTEGER NOT NULL DEFAULT 0,
            note TEXT NOT NULL,
            updated_at_ms INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS channel_notifications (
            space_id TEXT NOT NULL,
            channel_id TEXT NOT NULL,
            mode_json TEXT NOT NULL,
            PRIMARY KEY (space_id, channel_id)
        );
        CREATE TABLE IF NOT EXISTS channels (
            space_id TEXT NOT NULL,
            channel_id TEXT NOT NULL,
            name TEXT NOT NULL,
            topic TEXT NOT NULL,
            PRIMARY KEY (space_id, channel_id)
        );
        CREATE TABLE IF NOT EXISTS sealed_history (
            owner TEXT NOT NULL, peer TEXT NOT NULL, cursor INTEGER NOT NULL, page BLOB NOT NULL,
            PRIMARY KEY(owner,peer,cursor)
        );
        CREATE TABLE IF NOT EXISTS chat_messages (
            space_id TEXT NOT NULL,
            channel_id TEXT NOT NULL,
            message_id TEXT NOT NULL,
            author_id TEXT NOT NULL,
            body_md TEXT NOT NULL,
            reply_to TEXT,
            calendar_invite_json TEXT,
            wall_ms INTEGER NOT NULL,
            logical INTEGER NOT NULL,
            node_id INTEGER NOT NULL,
            edited_at_ms INTEGER,
            deleted INTEGER NOT NULL DEFAULT 0,
            pinned INTEGER NOT NULL DEFAULT 0,
            also_in_channel INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (space_id, message_id)
        );
        CREATE TABLE IF NOT EXISTS chat_reactions (
            space_id TEXT NOT NULL,
            message_id TEXT NOT NULL,
            user_id TEXT NOT NULL,
            emoji TEXT NOT NULL,
            PRIMARY KEY (space_id, message_id, user_id, emoji)
        );
        CREATE VIRTUAL TABLE IF NOT EXISTS chat_fts USING fts5(
            space_id UNINDEXED, channel_id UNINDEXED, message_id UNINDEXED, body_md
        );
        CREATE TABLE IF NOT EXISTS issues (
            space_id TEXT NOT NULL,
            issue_id TEXT NOT NULL,
            issue_key TEXT NOT NULL,
            title TEXT NOT NULL,
            description_md TEXT NOT NULL,
            description_crdt BLOB NOT NULL,
            status TEXT NOT NULL,
            priority TEXT NOT NULL,
            reporter_id TEXT NOT NULL,
            assignee_id TEXT,
            created_at_ms INTEGER NOT NULL DEFAULT 0,
            updated_at_ms INTEGER NOT NULL,
            deleted INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (space_id, issue_id)
        );
        CREATE TABLE IF NOT EXISTS issue_tags (
            space_id TEXT NOT NULL,
            issue_id TEXT NOT NULL,
            tag TEXT NOT NULL,
            PRIMARY KEY (space_id, issue_id, tag)
        );
        CREATE TABLE IF NOT EXISTS issue_custom_fields (
            space_id TEXT NOT NULL,
            issue_id TEXT NOT NULL,
            field_name TEXT NOT NULL,
            field_value TEXT NOT NULL,
            PRIMARY KEY (space_id, issue_id, field_name)
        );
        CREATE TABLE IF NOT EXISTS issue_views (
            space_id TEXT NOT NULL,
            view_id TEXT NOT NULL,
            name TEXT NOT NULL,
            filter_json TEXT NOT NULL,
            list_json TEXT NOT NULL,
            author_id TEXT NOT NULL,
            deleted INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (space_id, view_id)
        );
        CREATE TABLE IF NOT EXISTS issue_comments (
            space_id TEXT NOT NULL,
            issue_id TEXT NOT NULL,
            comment_id TEXT NOT NULL,
            author_id TEXT NOT NULL,
            body_md TEXT NOT NULL,
            timestamp_ms INTEGER NOT NULL,
            PRIMARY KEY (space_id, comment_id)
        );
        CREATE TABLE IF NOT EXISTS issue_activity (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            space_id TEXT NOT NULL,
            issue_id TEXT NOT NULL,
            author_id TEXT NOT NULL,
            summary TEXT NOT NULL,
            timestamp_ms INTEGER NOT NULL
        );
        CREATE VIRTUAL TABLE IF NOT EXISTS issues_fts USING fts5(
            space_id UNINDEXED, issue_id UNINDEXED, issue_key, title, body, tags, custom_fields
        );
        CREATE TABLE IF NOT EXISTS calendar_events (
            space_id TEXT NOT NULL,
            event_id TEXT NOT NULL,
            invite_uid TEXT,
            title TEXT NOT NULL,
            start_ms INTEGER NOT NULL,
            end_ms INTEGER NOT NULL,
            timezone TEXT NOT NULL,
            rrule TEXT,
            reminder_minutes INTEGER NOT NULL DEFAULT 30,
            location TEXT NOT NULL,
            description TEXT NOT NULL,
            organizer_id TEXT NOT NULL,
            deleted INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (space_id, event_id)
        );
        CREATE TABLE IF NOT EXISTS calendar_reminder_fired (
            fire_key TEXT PRIMARY KEY,
            fired_at_ms INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS calendar_rsvps (
            space_id TEXT NOT NULL,
            event_id TEXT NOT NULL,
            user_id TEXT NOT NULL,
            status TEXT NOT NULL,
            PRIMARY KEY (space_id, event_id, user_id)
        );
        CREATE TABLE IF NOT EXISTS files (
            space_id TEXT NOT NULL,
            path TEXT NOT NULL,
            version_id TEXT NOT NULL,
            mime_type TEXT NOT NULL,
            total_size INTEGER NOT NULL,
            wrapped_fek_cbor BLOB NOT NULL,
            chunks_json TEXT NOT NULL,
            epoch INTEGER NOT NULL,
            is_live_doc INTEGER NOT NULL DEFAULT 0,
            updated_at_ms INTEGER NOT NULL,
            author_id TEXT NOT NULL,
            deleted INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (space_id, path)
        );
        CREATE TABLE IF NOT EXISTS live_doc_crdt (
            space_id TEXT NOT NULL,
            doc_path TEXT NOT NULL,
            crdt_state BLOB NOT NULL,
            rendered_md TEXT NOT NULL,
            updated_at_ms INTEGER NOT NULL,
            PRIMARY KEY (space_id, doc_path)
        );
        CREATE TEMP VIEW IF NOT EXISTS current_files AS
            SELECT f.*, d.rendered_md AS live_text, d.updated_at_ms AS edited_at_ms
            FROM files f LEFT JOIN live_doc_crdt d
              ON d.space_id = f.space_id AND d.doc_path = f.path
             AND (f.is_live_doc != 0 OR lower(f.path) LIKE '%.md'
                  OR lower(f.path) LIKE '%.rdoc' OR lower(f.path) LIKE '%.sheet'
                  OR lower(f.path) LIKE '%.deck')
            WHERE f.deleted = 0;
        CREATE TABLE IF NOT EXISTS git_repos (
            space_id TEXT NOT NULL,
            repo_id TEXT NOT NULL,
            repo_name TEXT NOT NULL,
            description TEXT NOT NULL,
            default_branch TEXT NOT NULL,
            PRIMARY KEY (space_id, repo_id)
        );
        CREATE TABLE IF NOT EXISTS git_issue_links (
            space_id TEXT NOT NULL,
            repo_id TEXT NOT NULL,
            ref_name TEXT NOT NULL,
            commit_oid TEXT NOT NULL,
            issue_key TEXT NOT NULL,
            PRIMARY KEY (space_id, repo_id, commit_oid, issue_key)
        );
        CREATE TABLE IF NOT EXISTS pull_requests (
            space_id TEXT NOT NULL,
            pr_id TEXT NOT NULL,
            pr_number INTEGER NOT NULL,
            pr_key TEXT NOT NULL,
            repo_name TEXT NOT NULL,
            title TEXT NOT NULL,
            description_md TEXT NOT NULL,
            source_branch TEXT NOT NULL,
            target_branch TEXT NOT NULL,
            author_id TEXT NOT NULL,
            state TEXT NOT NULL,
            merged_commit_oid TEXT,
            created_at_ms INTEGER NOT NULL,
            updated_at_ms INTEGER NOT NULL,
            PRIMARY KEY (space_id, pr_id)
        );
        CREATE TABLE IF NOT EXISTS pull_request_reviews (
            space_id TEXT NOT NULL,
            pr_id TEXT NOT NULL,
            review_id TEXT NOT NULL,
            reviewer_id TEXT NOT NULL,
            verdict TEXT NOT NULL,
            body_md TEXT NOT NULL,
            timestamp_ms INTEGER NOT NULL,
            PRIMARY KEY (space_id, review_id)
        );
        CREATE TABLE IF NOT EXISTS issue_links (
            space_id TEXT NOT NULL,
            link_id TEXT NOT NULL,
            source_issue_id TEXT NOT NULL,
            relation TEXT NOT NULL,
            target_kind TEXT NOT NULL,
            target_id TEXT NOT NULL,
            target_meta_json TEXT NOT NULL DEFAULT '{}',
            author_id TEXT NOT NULL,
            created_at_ms INTEGER NOT NULL,
            PRIMARY KEY (space_id, link_id)
        );
        CREATE TABLE IF NOT EXISTS security_alerts (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            space_id TEXT NOT NULL,
            message TEXT NOT NULL,
            created_at_ms INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS sigchain_heads (
            entity_kind TEXT NOT NULL,
            entity_id TEXT NOT NULL,
            head_seq INTEGER NOT NULL,
            head_hash TEXT NOT NULL,
            PRIMARY KEY (entity_kind, entity_id)
        );
        CREATE TABLE IF NOT EXISTS event_log_heads (
            space_id TEXT PRIMARY KEY,
            head_seq INTEGER NOT NULL,
            head_hash TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS git_author_seqs (
            space_id TEXT NOT NULL, device_id TEXT NOT NULL, last_seq INTEGER NOT NULL,
            PRIMARY KEY (space_id, device_id)
        );
        CREATE TABLE IF NOT EXISTS outbox (
            space TEXT NOT NULL, hash TEXT PRIMARY KEY, counter INTEGER NOT NULL,
            event BLOB NOT NULL, version TEXT, UNIQUE(space,counter));
        CREATE TABLE IF NOT EXISTS outbox_chunks (
            hash TEXT PRIMARY KEY, version TEXT NOT NULL, ciphertext BLOB NOT NULL);
        CREATE INDEX IF NOT EXISTS staged_version ON outbox_chunks(version);
        CREATE TABLE IF NOT EXISTS dm_local (
            local_id INTEGER PRIMARY KEY AUTOINCREMENT, peer TEXT NOT NULL,
            server_id INTEGER, body BLOB NOT NULL, file BLOB, request BLOB,
            UNIQUE(peer,server_id));
        CREATE INDEX IF NOT EXISTS dm_pending ON dm_local(peer,local_id) WHERE server_id IS NULL;
        CREATE TABLE IF NOT EXISTS storage_policy(id INTEGER PRIMARY KEY,cache_mib INTEGER,dm_days INTEGER);
        INSERT OR IGNORE INTO storage_policy VALUES(1,1024,365);
        CREATE TABLE IF NOT EXISTS offline_pins(space TEXT,kind TEXT,name TEXT,PRIMARY KEY(space,kind,name));
        CREATE TABLE IF NOT EXISTS dm_age(id INTEGER PRIMARY KEY,saved INTEGER NOT NULL);
        INSERT OR IGNORE INTO dm_age SELECT local_id,unixepoch() FROM dm_local WHERE server_id IS NOT NULL;
        CREATE TRIGGER IF NOT EXISTS dm_insert_age AFTER INSERT ON dm_local WHEN NEW.server_id IS NOT NULL
            BEGIN INSERT INTO dm_age VALUES(NEW.local_id,unixepoch()); END;
        CREATE TRIGGER IF NOT EXISTS dm_update_age AFTER UPDATE OF server_id ON dm_local WHEN NEW.server_id IS NOT NULL
            BEGIN INSERT OR REPLACE INTO dm_age VALUES(NEW.local_id,unixepoch()); END;
        CREATE TRIGGER IF NOT EXISTS dm_remove_age AFTER DELETE ON dm_local
            BEGIN DELETE FROM dm_age WHERE id=OLD.local_id; END;
        CREATE TABLE IF NOT EXISTS offline_keys (team TEXT PRIMARY KEY, sealed BLOB NOT NULL);
        CREATE TABLE IF NOT EXISTS git_outbox (
            team TEXT NOT NULL, repo TEXT NOT NULL, base BLOB NOT NULL, dirty INTEGER NOT NULL,
            PRIMARY KEY(team,repo));
        CREATE TABLE IF NOT EXISTS pending_appends (space_id TEXT PRIMARY KEY);
        CREATE INDEX IF NOT EXISTS git_repos_by_name ON git_repos(space_id, repo_name, repo_id);
        CREATE TABLE IF NOT EXISTS author_seqs (
            space_id TEXT NOT NULL,
            device_id TEXT NOT NULL,
            last_seq INTEGER NOT NULL,
            PRIMARY KEY (space_id, device_id)
        );
        CREATE TABLE IF NOT EXISTS team_memberships (
            team_id TEXT PRIMARY KEY,
            role TEXT NOT NULL,
            current_epoch INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS cached_team_members (
            team_id TEXT NOT NULL,
            user_id TEXT NOT NULL,
            role TEXT NOT NULL,
            current_epoch INTEGER NOT NULL,
            PRIMARY KEY (team_id, user_id)
        );",
    )?;
    let _ = conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS team_memberships (
            team_id TEXT PRIMARY KEY,
            role TEXT NOT NULL,
            current_epoch INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS cached_team_members (
            team_id TEXT NOT NULL,
            user_id TEXT NOT NULL,
            role TEXT NOT NULL,
            current_epoch INTEGER NOT NULL,
            PRIMARY KEY (team_id, user_id)
        );",
    );
    // Existing outbox entries were always projected when queued.
    if conn.prepare("SELECT projected FROM outbox LIMIT 0").is_err() {
        conn.execute("ALTER TABLE outbox ADD COLUMN projected INTEGER NOT NULL DEFAULT 1", [])?;
    }
    // Safe forward migrations for existing local.sqlite databases
    if conn.prepare("SELECT issue_fields_json FROM workspaces LIMIT 0").is_err() {
        conn.execute("ALTER TABLE workspaces ADD COLUMN issue_fields_json TEXT NOT NULL DEFAULT '[]'", [])?;
    }
    conn.execute("CREATE INDEX IF NOT EXISTS issue_due_dates ON issue_custom_fields(CAST(field_value AS INTEGER))
                  WHERE field_name='encollab.due_at_ms'", [])?;
    let _ = conn.execute(
        "ALTER TABLE issues ADD COLUMN created_at_ms INTEGER NOT NULL DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE issues ADD COLUMN deleted INTEGER NOT NULL DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "UPDATE issues SET created_at_ms = updated_at_ms WHERE created_at_ms = 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE chat_messages ADD COLUMN edited_at_ms INTEGER",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE chat_messages ADD COLUMN deleted INTEGER NOT NULL DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE chat_messages ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE chat_messages ADD COLUMN also_in_channel INTEGER NOT NULL DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE calendar_events ADD COLUMN reminder_minutes INTEGER NOT NULL DEFAULT 30",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE contacts ADD COLUMN ignored INTEGER NOT NULL DEFAULT 0",
        [],
    );
    if !conn.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('contacts') WHERE name='acceptance_synced')",
        [], |r| r.get::<_,bool>(0))? {
        conn.execute("ALTER TABLE contacts ADD COLUMN acceptance_synced INTEGER NOT NULL DEFAULT 0", [])?;
    }
    conn.execute_batch("CREATE INDEX IF NOT EXISTS chat_by_channel
        ON chat_messages(space_id,channel_id,wall_ms,logical,node_id,message_id) WHERE deleted=0;
        CREATE INDEX IF NOT EXISTS reminders_by_end ON calendar_events(end_ms)
        WHERE deleted=0 AND reminder_minutes>=0;")?;
    Ok(())
}

fn merge_contacts(conn: &Connection, owner: UserId, contacts: &[(UserId, String)],
    synced: bool, timestamp: i64) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare(
        "INSERT INTO contacts(user_id,display_name,accepted,ignored,note,updated_at_ms,acceptance_synced)
         VALUES (?1,?2,1,0,'Accepted',?3,?4)
         ON CONFLICT(user_id) DO UPDATE SET
            display_name=CASE WHEN contacts.accepted=1 THEN contacts.display_name ELSE excluded.display_name END,
            accepted=1, ignored=0,
            note=CASE WHEN contacts.accepted=1 THEN contacts.note ELSE excluded.note END,
            acceptance_synced=MAX(contacts.acceptance_synced,excluded.acceptance_synced)"
    )?;
    for (id,name) in contacts {
        if *id != owner {
            stmt.execute(params![id.encode(),name,timestamp,synced])?;
        }
    }
    Ok(())
}

type ReactionGroups = std::collections::HashMap<String, std::collections::BTreeMap<String, Vec<String>>>;

fn load_chat_reactions<'a>(
    conn: &Connection,
    space_key: &str,
    messages: impl Iterator<Item = &'a str>,
) -> rusqlite::Result<ReactionGroups> {
    let message_ids: Vec<_> = messages.collect();
    let mut grouped = ReactionGroups::new();
    for batch in message_ids.chunks(400) {
        let placeholders = vec!["?"; batch.len()].join(",");
        let sql = format!("SELECT message_id, emoji, user_id FROM chat_reactions
            WHERE space_id=? AND message_id IN ({placeholders}) ORDER BY user_id");
        let mut stmt = conn.prepare(&sql)?;
        let ids = std::iter::once(space_key).chain(batch.iter().copied());
        let mut rows = stmt.query(rusqlite::params_from_iter(ids))?;
        while let Some(r) = rows.next()? {
            grouped.entry(r.get(0)?).or_default().entry(r.get(1)?).or_default().push(r.get(2)?);
        }
    }
    Ok(grouped)
}

fn pr_state_to_str(s: PrState) -> &'static str {
    match s {
        PrState::Open => "open",
        PrState::Merged => "merged",
        PrState::Closed => "closed",
    }
}

fn str_to_pr_state(s: &str) -> PrState {
    match s {
        "merged" => PrState::Merged,
        "closed" => PrState::Closed,
        _ => PrState::Open,
    }
}

fn pr_verdict_to_str(v: PrReviewVerdict) -> &'static str {
    match v {
        PrReviewVerdict::Approved => "approved",
        PrReviewVerdict::ChangesRequested => "changes_requested",
        PrReviewVerdict::Commented => "commented",
    }
}

fn str_to_pr_verdict(s: &str) -> PrReviewVerdict {
    match s {
        "approved" => PrReviewVerdict::Approved,
        "changes_requested" => PrReviewVerdict::ChangesRequested,
        _ => PrReviewVerdict::Commented,
    }
}

fn count_pr_approvals(conn: &Connection, space_key: &str, pr_id: &str) -> rusqlite::Result<u32> {
    // Count distinct reviewers whose latest verdict on this PR is 'approved'
    let mut stmt = conn.prepare(
        "SELECT reviewer_id, verdict FROM pull_request_reviews
         WHERE space_id = ?1 AND pr_id = ?2 ORDER BY timestamp_ms ASC",
    )?;
    let rows: Vec<(String, String)> = stmt
        .query_map(params![space_key, pr_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut latest = std::collections::HashMap::new();
    for (rev, verd) in rows {
        latest.insert(rev, verd);
    }
    Ok(latest.values().filter(|v| v.as_str() == "approved").count() as u32)
}

#[test]
fn recent_channel_page_is_chronological_with_reactions() {
    let tmp = tempfile::tempdir().unwrap();
    let db = LocalDb::open(&tmp.path().join("db")).unwrap();
    let space = SpaceId::Personal(UserId::from_bytes([1; 32]));
    {
        let conn = db.conn.lock().unwrap();
        for i in 1..=3 {
            conn.execute("INSERT INTO chat_messages(space_id,channel_id,message_id,author_id,body_md,wall_ms,logical,node_id)
                VALUES(?1,'general',?2,'u','msg',?3,0,0)", params![space.as_str_id(),i.to_string(),i]).unwrap();
        }
        conn.execute("INSERT INTO chat_reactions(space_id,message_id,user_id,emoji) VALUES(?1,'2','u','a')",
            params![space.as_str_id()]).unwrap();
    }
    let page = db.channel_rows(&space, "general", 2, None).unwrap();
    assert_eq!(page.iter().map(|m| m.message_id.as_str()).collect::<Vec<_>>(), ["2","3"]);
    assert_eq!(page[0].reactions[0].1, ["u"]);
    assert!(page[1].reactions.is_empty());
}

#[test]
fn issue_templates_snapshots_and_deadlines() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let db = LocalDb::open(&dir.path().join("source"))?;
    let user = UserId::from_bytes([1; 32]);
    let other = UserId::from_bytes([2; 32]);
    let space = SpaceId::Personal(user);
    let apply = |seq: u8, event: EventPayload| db.apply_event(
        &space, seq.into(), 1, HlcTimestamp { wall_ms: seq.into(), logical: 0, node_id: 1 },
        &user, &Hash32([seq; 32]), &event, "test", 0, false, None,
    );
    for (seq, fields) in [(1, Some(vec!["Location".into()])), (2, None)] {
        apply(seq, EventPayload::WorkspaceMetaUpdate {
            name: "Team".into(), description: String::new(), issue_prefix: "T".into(),
            kanban_columns: vec!["Open".into(), "Done".into()], issue_fields: fields,
        })?;
    }
    for (id, status, assignee) in [(3,"Open",None), (4,"Done",None), (5,"Open",Some(other))] {
        apply(id, EventPayload::IssueCreate {
            issue_id: id.to_string(), issue_key: format!("T-{id}"), title: "Task".into(),
            priority: "High".into(), status: status.into(), reporter_id: user, assignee_id: assignee,
            tags: vec![], initial_description_md: String::new(),
            custom_fields: vec![("encollab.due_at_ms".into(),"100".into())],
        })?;
    }
    let (_, snapshot) = db.export_space_snapshot_cbor(&space)?;
    let restored = LocalDb::open(&dir.path().join("restored"))?;
    restored.import_space_snapshot_cbor(&space, &snapshot)?;
    assert_eq!(restored.get_workspace(&space)?.unwrap().issue_fields, ["Location"]);
    assert!(restored.claim_due_issues(&user.encode(), 99)?.is_empty());
    let due = restored.claim_due_issues(&user.encode(), 100)?;
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].2, "T-3");
    assert!(restored.claim_due_issues(&user.encode(), 101)?.is_empty());
    assert_eq!(restored.claim_due_issues(&other.encode(), 101)?[0].2, "T-5");
    assert_eq!(db.claim_due_issues(&user.encode(), 101)?.len(), 1);
    let team = SpaceId::Team(encollab_crypto::TeamId::from_bytes([3; 32]));
    let apply_team = |seq: u8, event: EventPayload| db.apply_event(
        &team, seq.into(), 1, HlcTimestamp { wall_ms: seq.into(), logical: 0, node_id: 1 },
        &user, &Hash32([seq + 20; 32]), &event, "test", 0, false, false, None,
    );
    apply_team(1, EventPayload::IssueViewUpsert {
        view_id: "view-1".into(), name: "Mine".into(),
        filter_json: r#"{"q":"","tree":{"join":"AND","children":[]}}"#.into(),
        list_json: r#"{"columns":["title"],"sort":"updated","direction":-1}"#.into(),
    })?;
    apply_team(2, EventPayload::IssueViewUpsert {
        view_id: "view-1".into(), name: "Mine updated".into(),
        filter_json: r#"{"q":"open","tree":{"join":"AND","children":[]}}"#.into(),
        list_json: r#"{"columns":["title"],"sort":"updated","direction":-1}"#.into(),
    })?;
    let (_, team_snapshot) = db.export_space_snapshot_cbor(&team)?;
    let restored_team = LocalDb::open(&dir.path().join("restored-team"))?;
    restored_team.import_space_snapshot_cbor(&team, &team_snapshot)?;
    let views = restored_team.list_issue_views(&team)?;
    assert_eq!(views.len(), 1);
    assert_eq!(views[0].name, "Mine updated");
    apply_team(3, EventPayload::IssueViewDelete { view_id: "view-1".into() })?;
    assert!(db.list_issue_views(&team)?.is_empty());
    for (seq, value) in [(6, Some("200".into())), (7, None)] {
        apply(seq, EventPayload::IssueCustomFieldSet {
            issue_id: "3".into(), key: "encollab.due_at_ms".into(), value,
        })?;
        assert_eq!(db.claim_due_issues(&user.encode(), 200)?.len(), usize::from(seq == 6));
    }
    Ok(())
}
