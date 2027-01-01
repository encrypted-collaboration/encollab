use super::*;
use encollab_proto::{Erasure, HistoryReport, HistoryRequest, SignedErasure, ERASE_DOMAIN};
use rusqlite::params;
use std::collections::BTreeSet;

#[derive(Hash, Eq, PartialEq)]
enum Entity {
    Issue(String),
    Chat(String),
    Calendar(String),
    Document(String),
}

impl Entity {
    fn of(payload: &EventPayload) -> Option<Self> {
        use EventPayload::*;
        match payload {
            IssueCreate { issue_id, .. }
            | IssueSetField { issue_id, .. }
            | IssueTagOp { issue_id, .. }
            | IssueCustomFieldSet { issue_id, .. }
            | IssueDescriptionCrdt { issue_id, .. }
            | IssueComment { issue_id, .. }
            | IssueDelete { issue_id } => Some(Self::Issue(issue_id.clone())),
            ChatMessage { message_id, .. }
            | ChatThreadReply { message_id, .. }
            | ChatMessageEdit { message_id, .. }
            | ChatReaction { message_id, .. }
            | ChannelPin { message_id, .. }
            | ChatMessageDelete { message_id, .. } => Some(Self::Chat(message_id.clone())),
            CalendarEventUpsert { event_id, .. }
            | CalendarRsvp { event_id, .. }
            | CalendarEventDelete { event_id } => Some(Self::Calendar(event_id.clone())),
            LiveDocCrdtUpdate { doc_path, .. } => Some(Self::Document(doc_path.clone())),
            FileDelete { path } | FileUpsert { path, .. } => Some(Self::Document(path.clone())),
            _ => None,
        }
    }
    fn deleted(&self, db: &LocalDb, space: SpaceId) -> anyhow::Result<bool> {
        let (table, id, name) = match self {
            Self::Issue(n) => ("issues", "issue_id", n),
            Self::Calendar(n) => ("calendar_events", "event_id", n),
            Self::Chat(n) => ("chat_messages", "message_id", n),
            Self::Document(n) => ("files", "path", n),
        };
        Ok(db.conn.lock().unwrap().query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM {table} WHERE space_id=? AND {id}=? AND deleted=1)"
            ),
            params![space.as_str_id(), name],
            |r| r.get(0),
        )?)
    }
}

fn protect_files(
    db: &LocalDb,
    space: SpaceId,
    protected: &mut HashSet<Hash32>,
) -> anyhow::Result<()> {
    let conn = db.conn.lock().unwrap();
    let mut stmt = conn.prepare("SELECT chunks_json FROM current_files WHERE space_id=?")?;
    let mut rows = stmt.query([space.as_str_id()])?;
    while let Some(r) = rows.next()? {
        protected.extend(
            decode_chunks_json(&r.get::<_, String>(0)?)?
                .into_iter()
                .map(|c| c.blob_hash),
        );
    }
    Ok(())
}

impl ClientEngine {
    pub(super) async fn verify_erasures(
        &self,
        space: SpaceId,
        page: &FetchEventsResponse,
    ) -> anyhow::Result<()> {
        let mut authorized = HashSet::new();
        for proof in &page.erasures {
            let p = &proof.plan;
            anyhow::ensure!(
                p.space == space && p.through <= p.head && p.head <= page.head_seq,
                "invalid erasure boundary"
            );
            match space {
                SpaceId::Personal(owner) => anyhow::ensure!(
                    p.user == owner && p.team_seq == 0,
                    "invalid personal erasure"
                ),
                SpaceId::Team(team) => {
                    if self.current_team_link_seq(space) < p.team_seq {
                        self.refresh_team(&team).await?;
                    }
                    let admin = self
                        .team_cache
                        .read()
                        .unwrap()
                        .get(&team)
                        .and_then(|(st, _)| st.roles_by_seq.get(&p.team_seq))
                        .and_then(|roles| roles.get(&p.user))
                        .copied();
                    anyhow::ensure!(
                        admin == Some(TeamRole::Admin),
                        "unauthorized history erasure"
                    );
                }
            }
            let author = self.fetch_and_verify_user(&p.user).await?;
            let pk = author
                .device_sign_key(&p.device)
                .ok_or_else(|| anyhow::anyhow!("unknown erasure signing device"))?;
            pk.verify(ERASE_DOMAIN, &to_cbor(p)?, &proof.signature)?;
            authorized.extend(p.events.iter().copied().filter(|(s, _)| *s <= p.through));
        }
        for ev in &page.events {
            if ev.envelope.ciphertext.is_empty() {
                anyhow::ensure!(
                    authorized.contains(&(ev.seq, ev.event_hash)),
                    "missing signed erasure proof"
                );
            }
        }
        Ok(())
    }

    /// Build a plan from a contiguous verified log, never from a server supplied
    /// list of purportedly dead objects. Rebuild the same plan on confirmation.
    pub async fn clean_history(
        &self,
        space: SpaceId,
        days: u32,
        history: bool,
        confirmation: Option<&str>,
    ) -> anyhow::Result<serde_json::Value> {
        let (_, rejected) = self.sync_space(space).await?;
        let _writer = self.event_writer(space).await;
        anyhow::ensure!(
            rejected == 0 && self.queued_counter(space)? == 0 && !self.db.pending_append(&space)?,
            "sync changes before cleanup"
        );
        let url = "/v1/sync/history";
        let info: HistoryReport = self
            .transport
            .post_cbor(url, &HistoryRequest::Inspect { space, days })
            .await?;
        anyhow::ensure!(
            info.head == self.db.get_sync_cursor(&space)? && info.through <= info.head,
            "space changed, preview again"
        );
        let mut plan = Erasure {
            space,
            user: self.user_id(),
            device: self.device_id(),
            team_seq: self.current_team_link_seq(space),
            head: info.head,
            through: info.through,
            days,
            events: vec![],
            files: vec![],
            snapshots: if history { info.snapshots } else { vec![] },
        };
        let mut candidates = BTreeSet::new();
        let mut protected = HashSet::new();
        let mut groups: HashMap<Entity, Vec<(u64, Hash32)>> = HashMap::new();
        let mut recent = HashSet::new();
        let shadow = LocalDb::open(Path::new(":memory:"))?;
        let mut cursor = 0;
        while cursor < plan.head {
            let page: FetchEventsResponse = self
                .transport
                .post_cbor(
                    "/v1/sync/fetch",
                    &FetchEventsRequest {
                        space_id: space,
                        after_seq: cursor,
                        limit: 200,
                        accept_erased: true,
                    },
                )
                .await?;
            anyhow::ensure!(
                page.head_seq == plan.head && !page.events.is_empty(),
                "history changed, preview again"
            );
            self.verify_erasures(space, &page).await?;
            for ev in page.events {
                let h = &ev.header;
                anyhow::ensure!(
                    h.space_id == space
                        && ev.seq == cursor + 1
                        && self.db.applied_at(space, ev.seq, &ev.event_hash)?,
                    "unverified history at sequence {}",
                    ev.seq
                );
                cursor = ev.seq;
                if ev.envelope.ciphertext.is_empty() {
                    continue;
                }
                let cached = self
                    .user_cache
                    .read()
                    .unwrap()
                    .get(&h.author_user_id)
                    .and_then(|u| u.device_sign_key(&h.author_device_id))
                    .cloned();
                let pk = match cached {
                    Some(k) => k,
                    None => self
                        .fetch_and_verify_user(&h.author_user_id)
                        .await?
                        .device_sign_key(&h.author_device_id)
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("missing historical signing key"))?,
                };
                let root = self.get_space_key_for_epoch(space, h.epoch).await?;
                let payload = ev.verify_and_decrypt(&pk, &root)?;
                let old = cursor <= plan.through;
                if let EventPayload::FileUpsert { chunks, .. } = &payload {
                    for chunk in chunks {
                        if old {
                            candidates.insert(chunk.blob_hash);
                        } else {
                            protected.insert(chunk.blob_hash);
                        }
                    }
                }
                if let Some(entity) = Entity::of(&payload) {
                    if !old {
                        recent.insert(entity);
                        continue;
                    }
                    // Replay through the age boundary, including conflict-copy naming,
                    // calendar LWW and the chat author's delete authorization.
                    if history || matches!(entity, Entity::Document(_)) {
                        shadow.apply_event(
                            &space,
                            ev.seq,
                            h.epoch,
                            h.hlc,
                            &h.author_user_id,
                            &ev.event_hash,
                            &payload,
                            &h.author_device_id.encode(),
                            0,
                            false,
                            false,
                            None,
                        )?;
                    }
                    // Keep delete operations and file manifests for deterministic
                    // conflict handling and stable clocks on future replays.
                    if history
                        && !matches!(
                            payload,
                            EventPayload::IssueDelete { .. }
                                | EventPayload::ChatMessageDelete { .. }
                                | EventPayload::CalendarEventDelete { .. }
                                | EventPayload::FileDelete { .. }
                                | EventPayload::FileUpsert { .. }
                        )
                    {
                        groups
                            .entry(entity)
                            .or_default()
                            .push((cursor, ev.event_hash));
                    }
                }
            }
        }
        protect_files(&shadow, space, &mut protected)?;
        protect_files(&self.db, space, &mut protected)?;
        plan.files = candidates
            .into_iter()
            .filter(|h| !protected.contains(h))
            .collect();
        for (entity, events) in groups {
            if !recent.contains(&entity)
                && entity.deleted(&shadow, space)?
                && entity.deleted(&self.db, space)?
            {
                plan.events.extend(events);
            }
        }
        plan.events.sort_unstable();
        let preview: HistoryReport = self
            .transport
            .post_cbor(url, &HistoryRequest::Preview(plan.clone()))
            .await?;
        // Bind the approval to the exact set that still exists. Previously
        // collected chunks must not accumulate in later signed receipts.
        anyhow::ensure!(
            preview
                .eligible_files
                .iter()
                .all(|h| plan.files.binary_search(h).is_ok()),
            "server proposed an unverified file"
        );
        plan.files = preview.eligible_files.clone();
        let token =
            Hash32::hash_domain("encollab-history-preview", &to_cbor(&(&plan, &preview))?).to_hex();
        let report = if let Some(input) = confirmation {
            anyhow::ensure!(input == token, "preview changed, review cleanup again");
            let signature = self.device.sign.sign(ERASE_DOMAIN, &to_cbor(&plan)?)?;
            self.transport
                .post_cbor(
                    url,
                    &HistoryRequest::Apply(SignedErasure { plan, signature }),
                )
                .await?
        } else {
            preview
        };
        Ok(
            serde_json::json!({"token":token,"applied":confirmation.is_some(),"events":report.events,
            "bytes":report.bytes,"body_bytes":report.bodies,"chunks":report.chunks,"snapshots":report.snapshots.len()}),
        )
    }
}
