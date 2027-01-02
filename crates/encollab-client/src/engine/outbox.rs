use super::*;
use crate::transport::TransportError;
use rusqlite::OptionalExtension;

pub(crate) fn unavailable(err: &anyhow::Error) -> bool {
    matches!(
        err.downcast_ref::<TransportError>(),
        Some(
            TransportError::Io(_)
                | TransportError::Http(_)
                | TransportError::ServerStatus(408 | 429 | 502 | 503 | 504, _)
        )
    )
}

// Only for local use while disconnected. Never install these keys as
// verified chain state or use them to authorize an incoming event.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct OfflineKeys {
    pub seq: u64,
    pub epoch: u32,
    pub writable: bool,
    pub ring: BTreeMap<u32, [u8; 32]>,
}

impl ClientEngine {
    fn offline_aad(&self, id: TeamId) -> String {
        format!("team:{}:{}", self.device_id().encode(), id.encode())
    }

    pub(super) fn remember_keys(
        &self,
        id: TeamId,
        state: &VerifiedTeamState,
        ring: &BTreeMap<u32, SymKey>,
    ) -> anyhow::Result<()> {
        let keys = OfflineKeys {
            seq: state.head_seq,
            epoch: state.current_ptk_gen,
            writable: state.authorize_write_at(
                &self.user_id(),
                state.current_ptk_gen,
                state.head_seq,
            ),
            ring: ring.iter().map(|(epoch, k)| (*epoch, k.0)).collect(),
        };
        let key = self.keystore_key.derive_subkey("encollab-v1-offline-keys");
        let sealed = aead_encrypt(&key, self.offline_aad(id).as_bytes(), &to_cbor(&keys)?)?;
        self.db.conn.lock().unwrap().execute(
            "INSERT OR REPLACE INTO offline_keys VALUES(?,?)",
            rusqlite::params![id.encode(), to_cbor(&sealed)?],
        )?;
        Ok(())
    }

    pub(super) fn offline_keys(&self, id: TeamId) -> anyhow::Result<OfflineKeys> {
        let bytes: Vec<u8> = self.db.conn.lock().unwrap().query_row(
            "SELECT sealed FROM offline_keys WHERE team=?",
            [id.encode()],
            |r| r.get(0),
        )?;
        let key = self.keystore_key.derive_subkey("encollab-v1-offline-keys");
        Ok(from_cbor(&aead_decrypt(
            &key,
            self.offline_aad(id).as_bytes(),
            &from_cbor(&bytes)?,
        )?)?)
    }

    // The space writer serializes allocation. The unique (space,counter)
    // outbox row reserves the sequence and saves the retry bytes in one write.
    pub(super) fn stage_append(
        &self,
        ev: &SignedEncryptedEvent,
        payload: &EventPayload,
    ) -> anyhow::Result<()> {
        let version = match payload {
            EventPayload::FileUpsert { version_id, .. } => Some(version_id),
            _ => None,
        };
        self.db.conn.lock().unwrap().execute(
            "INSERT INTO outbox(space,hash,counter,event,version,projected) VALUES(?,?,?,?,?,0)",
            rusqlite::params![
                ev.header.space_id.as_str_id(),
                ev.event_hash.to_hex(),
                ev.header.author_seq,
                to_cbor(ev)?,
                version
            ],
        )?;
        Ok(())
    }

    pub(super) fn discard_rejected_append(&self, ev: &SignedEncryptedEvent) -> anyhow::Result<()> {
        self.db.conn.lock().unwrap().execute(
            "DELETE FROM outbox WHERE hash=? AND projected=0",
            [ev.event_hash.to_hex()],
        )?;
        Ok(())
    }

    pub(super) async fn reconcile_pending(&self, space: SpaceId) -> anyhow::Result<()> {
        let staged: Option<Vec<u8>> = self
            .db
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT event FROM outbox WHERE space=? AND projected=0 ORDER BY counter LIMIT 1",
                [space.as_str_id()],
                |r| r.get(0),
            )
            .optional()?;
        if staged.is_none() && (!self.db.pending_append(&space)? || self.queued_counter(space)? > 0)
        {
            return Ok(());
        }
        let cursor = self.db.get_sync_cursor(&space)?;
        match self.replay_locked(space, cursor, None).await {
            Ok((_, rejected)) => {
                anyhow::ensure!(rejected == 0, "could not reconcile previous append")
            }
            Err(e) if unavailable(&e) => {}
            Err(e) => return Err(e),
        }

        // A crash may have interrupted the first attempt before local projection.
        // Make that edit visible before applying any dependent offline edits.
        if let Some(bytes) = staged {
            let ev: SignedEncryptedEvent = from_cbor(&bytes)?;
            if self.db.has_applied_event(&ev.event_hash)? {
                return Ok(());
            }
            let h = &ev.header;
            anyhow::ensure!(
                h.space_id == space
                    && h.author_device_id == self.device_id()
                    && h.author_user_id == self.user_id(),
                "invalid staged append identity"
            );
            let key = self.get_space_key_for_epoch(space, h.epoch).await?;
            let payload = ev.verify_and_decrypt(&self.device.sign.public, &key)?;
            self.db.apply_event(
                &space,
                0,
                h.epoch,
                h.hlc,
                &h.author_user_id,
                &ev.event_hash,
                &payload,
                &h.author_device_id.encode(),
                h.author_seq,
                false,
                Some(&bytes),
            )?;
            self.notify_ui("event", &space.as_str_id());
        }
        Ok(())
    }

    pub(super) fn queued_counter(&self, space: SpaceId) -> anyhow::Result<u64> {
        Ok(self.db.conn.lock().unwrap().query_row(
            "SELECT COALESCE(MAX(counter),0) FROM outbox WHERE space=?",
            [space.as_str_id()],
            |r| r.get(0),
        )?)
    }

    pub(super) fn has_chunks(&self, version: &str) -> anyhow::Result<bool> {
        Ok(self.db.conn.lock().unwrap().query_row(
            "SELECT EXISTS(SELECT 1 FROM outbox_chunks WHERE version=?)",
            [version],
            |r| r.get(0),
        )?)
    }

    pub(super) fn staged_chunk(&self, hash: Hash32) -> anyhow::Result<Option<Vec<u8>>> {
        let bytes: Option<Vec<u8>> = self
            .db
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT ciphertext FROM outbox_chunks WHERE hash=?",
                [hash.to_hex()],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(data) = &bytes {
            anyhow::ensure!(
                blake3::hash(data).as_bytes() == &hash.0,
                "staged chunk corrupted"
            );
        }
        Ok(bytes)
    }

    // Caller holds the space writer and has replayed the remote tail, including
    // any append whose ACK was lost. Never re-sign an ambiguous append.
    pub(super) async fn drain_locked(&self, space: SpaceId) -> anyhow::Result<()> {
        loop {
            let row: Option<(Vec<u8>, Option<String>)> = self
                .db
                .conn
                .lock()
                .unwrap()
                .query_row(
                    "SELECT event,version FROM outbox WHERE space=? ORDER BY counter LIMIT 1",
                    [space.as_str_id()],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((data, version)) = row else {
                return Ok(());
            };
            let ev: SignedEncryptedEvent = from_cbor(&data)?;
            anyhow::ensure!(
                ev.header.space_id == space
                    && ev.header.team_link_seq == self.current_team_link_seq(space),
                "queued event needs review after team membership changed"
            );
            if let Some(version) = version {
                let hashes = {
                    let db = self.db.conn.lock().unwrap();
                    let mut st = db.prepare("SELECT hash FROM outbox_chunks WHERE version=?")?;
                    let rows = st.query_map([version], |r| r.get::<_, String>(0))?;
                    rows.collect::<Result<Vec<_>, _>>()?
                };
                for hash in hashes {
                    let bytes: Vec<u8> = self.db.conn.lock().unwrap().query_row(
                        "SELECT ciphertext FROM outbox_chunks WHERE hash=?",
                        [&hash],
                        |r| r.get(0),
                    )?;
                    anyhow::ensure!(
                        blake3::hash(&bytes).to_hex().as_str() == hash,
                        "staged chunk corrupted"
                    );
                    self.transport
                        .put_bytes(
                            &format!("/v1/blob/{}/{hash}?file=true", space.as_str_id()),
                            bytes,
                        )
                        .await?;
                }
            }
            let hash = ev.event_hash;
            let _: AppendEventsResponse = self
                .transport
                .post_cbor(
                    "/v1/sync/append",
                    &AppendEventsRequest {
                        space_id: space,
                        events: vec![ev],
                    },
                )
                .await?;
            let cursor = self.db.get_sync_cursor(&space)?;
            let (_, rejected) = self.replay_locked(space, cursor, None).await?;
            anyhow::ensure!(
                rejected == 0 && self.db.has_applied_event(&hash)?,
                "queued append not verified"
            );
        }
    }

    pub async fn retry_outbox(&self) -> anyhow::Result<()> {
        let spaces = {
            let db = self.db.conn.lock().unwrap();
            let mut st =
                db.prepare("SELECT space FROM outbox UNION SELECT space_id FROM pending_appends")?;
            let rows = st.query_map([], |r| r.get::<_, String>(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let mut failure = self.retry_direct().await.err();
        for id in spaces {
            let space = if id.starts_with("t1") {
                SpaceId::Team(TeamId::decode(&id)?)
            } else {
                SpaceId::Personal(UserId::decode(&id)?)
            };
            match self.sync_space(space).await {
                Ok(_) => self.notify_ui("event", &id),
                Err(e) => failure = Some(e),
            }
        }
        crate::git_http::retry_git(self).await?;
        if let Some(e) = failure {
            return Err(e);
        }
        Ok(())
    }
}

impl ClientEngine {
    pub fn pending_count(&self) -> rusqlite::Result<u64> {
        self.db.conn.lock().unwrap().query_row(
            "SELECT (SELECT count(*) FROM dm_local WHERE server_id IS NULL) + (SELECT count(*) FROM outbox) + (SELECT count(*) FROM git_outbox WHERE dirty)",
            [],
            |r| r.get(0),
        )
    }
}

// Upload futures may be cancelled while consuming the HTTP body. Unfinished
// versions have no event, so their staged chunks can be discarded.
pub(super) struct Staging(pub Arc<LocalDb>, pub String);
impl Drop for Staging {
    fn drop(&mut self) {
        if let Ok(db) = self.0.conn.lock() {
            if let Err(e)=db.execute("DELETE FROM outbox_chunks WHERE version=?1 AND NOT EXISTS (SELECT 1 FROM outbox WHERE version=?1)",[&self.1]) {
                tracing::warn!("cleaning unfinished upload: {e}");
            }
        }
    }
}
