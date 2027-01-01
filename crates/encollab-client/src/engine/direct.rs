use super::*;
use encollab_proto::{DirectReceipt, DirectSend};
use rusqlite::params;

// Keep temporary handles exactly representable by JS and out of server cursors.
pub(crate) const LOCAL: u64 = 1 << 52;
type Row = (u64, UserId, DirectBody, Option<Vec<u8>>);

impl DirectAction {
    fn target_mut(&mut self) -> &mut u64 {
        match self {
            Self::React { target, .. }
            | Self::Edit { target }
            | Self::Delete { target }
            | Self::Pin { target, .. }
            | Self::Reply { target, .. } => target,
        }
    }
}

impl ClientEngine {
    fn dm_aad(&self, peer: UserId, id: u64) -> String {
        format!("dm:{}:{}:{id}", self.device_id().encode(), peer.encode())
    }
    fn seal_dm(
        &self,
        peer: UserId,
        id: u64,
        sender: UserId,
        body: &DirectBody,
    ) -> anyhow::Result<Vec<u8>> {
        let key = self.keystore_key.derive_subkey("encollab-v1-local-dm");
        Ok(to_cbor(&aead_encrypt(
            &key,
            self.dm_aad(peer, id).as_bytes(),
            &to_cbor(&(sender, body))?,
        )?)?)
    }
    fn open_dm(&self, peer: UserId, id: u64, bytes: &[u8]) -> anyhow::Result<(UserId, DirectBody)> {
        let key = self.keystore_key.derive_subkey("encollab-v1-local-dm");
        Ok(from_cbor(&aead_decrypt(
            &key,
            self.dm_aad(peer, id).as_bytes(),
            &from_cbor(bytes)?,
        )?)?)
    }

    pub(super) fn cache_dm(
        &self,
        peer: UserId,
        id: u64,
        sender: UserId,
        body: &DirectBody,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(id < LOCAL, "invalid DM server id");
        let sealed = self.seal_dm(peer, id, sender, body)?;
        self.db.conn.lock().unwrap().execute(
            "INSERT INTO dm_local(peer,server_id,body) VALUES(?,?,?)
            ON CONFLICT(peer,server_id) DO UPDATE SET body=excluded.body",
            params![peer.encode(), id, sealed],
        )?;
        Ok(())
    }

    pub(crate) fn local_direct(&self, peer: UserId) -> anyhow::Result<Vec<Row>> {
        let rows = {
            let db = self.db.conn.lock().unwrap();
            let mut stmt = db.prepare(
                "SELECT coalesce(server_id,?+local_id),body FROM dm_local WHERE peer=? ORDER BY 1",
            )?;
            let rows = stmt.query_map(params![LOCAL, peer.encode()], |r| {
                Ok((r.get::<_, u64>(0)?, r.get::<_, Vec<u8>>(1)?))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        rows.into_iter()
            .map(|(id, bytes)| {
                let (sender, mut body) = self.open_dm(peer, id, &bytes)?;
                // A parent may have been acknowledged before the client stopped,
                // while the corresponding reply or edit is still pending.
                if id >= LOCAL {
                    self.resolve_target(peer, &mut body, false)?;
                }
                Ok((id, sender, body, None))
            })
            .collect()
    }

    pub(super) fn local_attachment(&self, peer: UserId, id: u64) -> anyhow::Result<Vec<Row>> {
        let (bytes, file): (Vec<u8>, Vec<u8>) = self.db.conn.lock().unwrap().query_row(
            "SELECT body,file FROM dm_local WHERE peer=? AND local_id=? AND server_id IS NULL",
            params![peer.encode(), id - LOCAL],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let (sender, body) = self.open_dm(peer, id, &bytes)?;
        let key = SymKey::from_bytes(
            body.key
                .ok_or_else(|| anyhow::anyhow!("missing attachment key"))?,
        );
        let data = aead_decrypt(&key, DIRECT_DOMAIN.as_bytes(), &from_cbor(&file)?)?;
        Ok(vec![(id, sender, body, Some(data))])
    }

    pub(super) async fn submit_dm(
        &self,
        peer: UserId,
        mut body: DirectBody,
        file: Option<EncryptedEnvelope>,
    ) -> anyhow::Result<(DirectReceipt, DirectBody)> {
        let file = file.as_ref().map(to_cbor).transpose()?;
        let id = {
            let mut db = self.db.conn.lock().unwrap();
            let tx = db.transaction()?;
            if let Some(action) = body.action.as_mut() {
                let target = *action.target_mut();
                if target >= LOCAL {
                    let known: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM dm_local WHERE peer=? AND local_id=?)",
                        params![peer.encode(), target - LOCAL],
                        |r| r.get(0),
                    )?;
                    anyhow::ensure!(known, "unknown pending message");
                }
            }
            tx.execute(
                "INSERT INTO dm_local(peer,body,file) VALUES(?,X'',?)",
                params![peer.encode(), file],
            )?;
            let id = tx.last_insert_rowid() as u64;
            let sealed = self.seal_dm(peer, LOCAL + id, self.user_id(), &body)?;
            tx.execute(
                "UPDATE dm_local SET body=? WHERE local_id=?",
                params![sealed, id],
            )?;
            tx.commit()?;
            id
        };
        let pending = (
            DirectReceipt {
                id: LOCAL + id,
                previous: 0,
            },
            body,
        );
        let Ok(_writer) = self.dm_writer.try_lock() else {
            return Ok(pending);
        };
        if self.next_dm(peer)? != Some(id) {
            return Ok(pending);
        }
        // The UI needs a local receipt even on a blackholed network. Cancellation
        // leaves the exact request on disk for the background sender.
        match tokio::time::timeout(Duration::from_secs(2), self.flush_dm(peer, id)).await {
            Ok(Ok(result)) => Ok(result),
            Err(_) => Ok(pending),
            Ok(Err(e)) if unavailable(&e) => Ok(pending),
            Ok(Err(e)) => {
                if matches!(
                    e.downcast_ref::<crate::transport::TransportError>(),
                    Some(crate::transport::TransportError::ServerStatus(400..=499, _))
                ) {
                    self.db.conn.lock().unwrap().execute(
                        "DELETE FROM dm_local WHERE local_id=? AND server_id IS NULL",
                        [id],
                    )?;
                    return Err(e);
                }
                tracing::warn!("DM delivery pending: {e}");
                Ok(pending)
            }
        }
    }

    fn next_dm(&self, peer: UserId) -> anyhow::Result<Option<u64>> {
        Ok(self.db.conn.lock().unwrap().query_row(
            "SELECT min(local_id) FROM dm_local WHERE peer=? AND server_id IS NULL",
            [peer.encode()],
            |r| r.get(0),
        )?)
    }

    pub(super) async fn retry_direct(&self) -> anyhow::Result<()> {
        let _guard = self.dm_writer.lock().await;
        let peers = {
            let db = self.db.conn.lock().unwrap();
            let mut stmt =
                db.prepare("SELECT DISTINCT peer FROM dm_local WHERE server_id IS NULL")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let mut error = None;
        for peer in peers {
            let peer = UserId::decode(&peer)?;
            while let Some(id) = self.next_dm(peer)? {
                match self.flush_dm(peer, id).await {
                    Ok((receipt, body)) => {
                        let payload = serde_json::json!({
                            "local": LOCAL+id,
                            "previous": receipt.previous,
                            "row": body.ui_row(receipt.id,self.user_id())
                        });
                        self.notify_ui_payload(
                            "direct_sent",
                            &peer.encode(),
                            Some(payload.to_string()),
                        );
                    }
                    Err(e) => {
                        error = Some(e);
                        break;
                    }
                }
            }
        }
        if let Some(e) = error {
            return Err(e);
        }
        Ok(())
    }

    fn resolve_target(
        &self,
        peer: UserId,
        body: &mut DirectBody,
        sending: bool,
    ) -> anyhow::Result<()> {
        let Some(action) = body.action.as_mut() else {
            return Ok(());
        };
        let target = action.target_mut();
        if *target >= LOCAL {
            let server_id: Option<u64> = self.db.conn.lock().unwrap().query_row(
                "SELECT server_id FROM dm_local WHERE peer=? AND local_id=?",
                params![peer.encode(), *target - LOCAL],
                |r| r.get(0),
            )?;
            anyhow::ensure!(!sending || server_id.is_some(), "target DM still pending");
            if let Some(id) = server_id {
                *target = id;
            }
        }
        Ok(())
    }

    async fn flush_dm(&self, peer: UserId, id: u64) -> anyhow::Result<(DirectReceipt, DirectBody)> {
        let (bytes, file): (Vec<u8>, Option<Vec<u8>>) = self.db.conn.lock().unwrap().query_row(
            "SELECT body,file FROM dm_local WHERE peer=? AND local_id=? AND server_id IS NULL",
            params![peer.encode(), id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let (sender, mut body) = self.open_dm(peer, LOCAL + id, &bytes)?;
        self.resolve_target(peer, &mut body, true)?;
        let attachment = file.as_deref().map(from_cbor).transpose()?;
        let receipt = self
            .deliver_dm(peer, false, &body, attachment, Some(id))
            .await?;
        anyhow::ensure!(
            receipt.id < LOCAL && receipt.id > receipt.previous,
            "invalid direct receipt"
        );
        let sealed = self.seal_dm(peer, receipt.id, sender, &body)?;
        let mut db = self.db.conn.lock().unwrap();
        let tx = db.transaction()?;
        // A live echo may already have populated the history row.
        tx.execute(
            "DELETE FROM dm_local WHERE peer=? AND server_id=?",
            params![peer.encode(), receipt.id],
        )?;
        tx.execute(
            "UPDATE dm_local SET server_id=?,body=?,file=NULL,request=NULL WHERE local_id=?",
            params![receipt.id, sealed, id],
        )?;
        tx.commit()?;
        Ok((receipt, body))
    }

    pub(super) async fn deliver_dm(
        &self,
        peer: UserId,
        profile: bool,
        body: &DirectBody,
        mut attachment: Option<EncryptedEnvelope>,
        id: Option<u64>,
    ) -> anyhow::Result<DirectReceipt> {
        let me = self.user_id();
        let device = self.device_id();
        let aad = to_cbor(&(DIRECT_DOMAIN, me, device, peer, profile))?;
        let mut saved: Option<Vec<u8>> = if let Some(id) = id {
            self.db.conn.lock().unwrap().query_row(
                "SELECT request FROM dm_local WHERE local_id=?",
                [id],
                |r| r.get(0),
            )?
        } else {
            None
        };
        for retry in [false, true] {
            let mut req: DirectSend = if let Some(bytes) = saved.take() {
                from_cbor(&bytes)?
            } else {
                let mine = self.direct_user(me, None, retry).await?;
                let other = if peer == me {
                    mine.clone()
                } else {
                    self.direct_user(peer, None, retry).await?
                };
                let signature = self
                    .device
                    .sign
                    .sign(DIRECT_DOMAIN, &to_cbor(&(&aad, body))?)?;
                let raw = to_cbor(&(body, signature))?;
                let record = encollab_proto::DirectRecord {
                    sender: me,
                    device,
                    recipient: peer,
                    profile,
                    outgoing: seal_box(
                        mine.current_puk_kem_pub()
                            .ok_or_else(|| anyhow::anyhow!("missing sender key"))?,
                        &aad,
                        &raw,
                    )?,
                    incoming: seal_box(
                        other
                            .current_puk_kem_pub()
                            .ok_or_else(|| anyhow::anyhow!("missing recipient key"))?,
                        &aad,
                        &raw,
                    )?,
                };
                let req = DirectSend {
                    record,
                    attachment: None,
                    sender_head: mine.head_hash,
                    recipient_head: other.head_hash,
                };
                // The server deduplicates by sealed record digest. Never reseal
                // an ambiguous send. Only a definite key-version conflict permits it.
                if let Some(id) = id {
                    self.db.conn.lock().unwrap().execute(
                        "UPDATE dm_local SET request=? WHERE local_id=?",
                        params![to_cbor(&req)?, id],
                    )?;
                }
                req
            };
            req.attachment = attachment.take();
            match self.transport.post_cbor("/v1/direct/send", &req).await {
                Ok(receipt) => return Ok(receipt),
                Err(crate::transport::TransportError::ServerStatus(409, _)) if !retry => {
                    attachment = req.attachment;
                }
                Err(e) => return Err(e.into()),
            }
        }
        unreachable!()
    }
}
