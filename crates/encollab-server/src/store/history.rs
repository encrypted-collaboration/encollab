use super::*;
use encollab_proto::{
    FetchEventsRequest, HistoryReport, HistoryRequest, SignedErasure, ERASE_DOMAIN,
};
use std::collections::HashSet;

impl ServerStore {
    pub(crate) fn erasure_proofs(
        &self,
        req: &FetchEventsRequest,
        events: &[SignedEncryptedEvent],
    ) -> StoreResult<Vec<SignedErasure>> {
        if !events.iter().any(|e| e.envelope.ciphertext.is_empty()) {
            return Ok(vec![]);
        }
        if !req.accept_erased {
            return Err(StoreError::Conflict(
                "upgrade client to read compacted history".into(),
            ));
        }
        let db = self.conn.lock().unwrap();
        let mut stmt = db.prepare(
            "SELECT proof FROM erasures WHERE id IN
            (SELECT proof FROM erased_events WHERE space=? AND seq>? AND seq<=?)",
        )?;
        let mut rows = stmt.query(params![
            req.space_id.as_str_id(),
            req.after_seq,
            events.last().unwrap().seq
        ])?;
        let mut proofs = vec![];
        while let Some(r) = rows.next()? {
            proofs.push(from_cbor(&r.get::<_, Vec<u8>>(0)?)?);
        }
        Ok(proofs)
    }

    pub fn history(
        &self,
        uid: UserId,
        did: DeviceId,
        req: HistoryRequest,
    ) -> StoreResult<HistoryReport> {
        let (space, days, plan, apply) = match &req {
            HistoryRequest::Inspect { space, days } => (*space, *days, None, false),
            HistoryRequest::Preview(p) => (p.space, p.days, Some(p), false),
            HistoryRequest::Apply(s) => (s.plan.space, s.plan.days, Some(&s.plan), true),
        };
        let mut db = self.conn.lock().unwrap();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        check_space_access_locked(&tx, &uid, &space, true)?;
        let team_seq = if let SpaceId::Team(t) = space {
            if get_team_member_role_locked(&tx, &t, &uid)? != Some(TeamRole::Admin) {
                return Err(StoreError::Forbidden("team admin required".into()));
            }
            Self::current_team_head_locked(&tx, &t)?.0
        } else {
            0
        };
        if !(1..=36500).contains(&days) {
            return Err(StoreError::BadRequest("choose 1 to 36500 days".into()));
        }
        let cutoff = Utc::now().timestamp_millis() - i64::from(days) * 86400000;
        let key = space.as_str_id();
        let (head, through) = tx.query_row(
            "SELECT coalesce(max(seq),0),
            coalesce(min(CASE WHEN created_at_ms>? THEN seq END)-1,max(seq),0)
            FROM space_events WHERE space_id=?",
            params![cutoff, key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let mut result = HistoryReport {
            head,
            through,
            ..Default::default()
        };
        let mut snapshots = HashMap::new();
        let mut shared = HashSet::new();
        {
            let mut st=tx.prepare("SELECT raw_record,created_at_ms FROM space_snapshots WHERE space_id=? ORDER BY up_to_seq")?;
            let mut rows = st.query([&key])?;
            while let Some(row) = rows.next()? {
                let rec: SnapshotRecord = from_cbor(&row.get::<_, Vec<u8>>(0)?)?;
                if row.get::<_, i64>(1)? <= cutoff && rec.up_to_seq <= through {
                    result.snapshots.push(rec.blob_hash);
                }
                if snapshots.insert(rec.blob_hash, rec.up_to_seq).is_some() {
                    shared.insert(rec.blob_hash);
                }
            }
        }
        result.snapshots.retain(|hash| !shared.contains(hash));
        let Some(p) = plan else { return Ok(result) };
        let stale = || StoreError::Conflict("history changed, preview again".into());
        if p.user != uid
            || p.device != did
            || p.team_seq != team_seq
            || head != p.head
            || p.through != through
            || (!p.snapshots.is_empty() && p.snapshots != result.snapshots)
        {
            return Err(stale());
        }
        if let HistoryRequest::Apply(s) = &req {
            self.author_sign_key_locked(&tx, &uid, &did)?.verify(
                ERASE_DOMAIN,
                &to_cbor(p)?,
                &s.signature,
            )?;
        }
        let proof = if apply && !p.events.is_empty() {
            let HistoryRequest::Apply(s) = &req else {
                unreachable!()
            };
            tx.execute("INSERT INTO erasures(proof) VALUES(?)", [to_cbor(s)?])?;
            tx.last_insert_rowid()
        } else {
            0
        };
        let mut last = 0;
        for &(seq, hash) in &p.events {
            if seq <= last || seq > p.through {
                return Err(stale());
            }
            last = seq;
            let raw: Vec<u8> = tx.query_row(
                "SELECT raw_event FROM space_events WHERE space_id=? AND seq=?",
                params![key, seq],
                |r| r.get(0),
            )?;
            let mut ev: SignedEncryptedEvent = from_cbor(&raw)?;
            if ev.event_hash != hash || ev.envelope.ciphertext.is_empty() {
                return Err(stale());
            }
            ev.envelope.ciphertext.clear();
            ev.envelope.nonce.clear();
            let stub = to_cbor(&ev)?;
            result.events += 1;
            result.bodies += (raw.len() - stub.len()) as u64;
            if apply {
                tx.execute(
                    "UPDATE space_events SET raw_event=? WHERE space_id=? AND seq=?",
                    params![stub, key, seq],
                )?;
                tx.execute(
                    "INSERT INTO erased_events VALUES(?,?,?)",
                    params![key, seq, proof],
                )?;
            }
        }
        result.snapshots = p.snapshots.clone();
        let mut seen = HashSet::new();
        for hash in p.files.iter().chain(&p.snapshots) {
            if !seen.insert(hash) {
                continue;
            }
            let h = hash.to_hex();
            let snapshot = snapshots.get(hash);
            if let Some(seq) = snapshot {
                if !p.snapshots.contains(hash) {
                    continue;
                }
                if apply {
                    tx.execute(
                        "DELETE FROM space_snapshots WHERE space_id=? AND up_to_seq=?",
                        params![key, seq],
                    )?;
                }
            }
            // Only explicitly classified uploads. Never infer the type of an opaque legacy blob.
            let n: Option<u64> = tx
                .query_row(
                    "SELECT size_bytes FROM blobs
                WHERE space_id=?1 AND blob_hash=?2 AND created_at_ms<=?3
                AND EXISTS(SELECT 1 FROM file_objects WHERE space=?1 AND hash=?2 AND snapshot=?4)
                AND NOT EXISTS(SELECT 1 FROM pack_use WHERE space=?1 AND hash=?2)
                AND NOT EXISTS(SELECT 1 FROM managed_packs WHERE space=?1 AND hash=?2)",
                    params![key, h, cutoff, snapshot.is_some()],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(bytes) = n {
                result.bytes += bytes;
                if snapshot.is_none() {
                    result.eligible_files.push(*hash);
                    result.chunks += 1;
                }
                if apply {
                    tx.execute(
                        "DELETE FROM blobs WHERE space_id=? AND blob_hash=?",
                        params![key, h],
                    )?;
                    tx.execute(
                        "DELETE FROM file_objects WHERE space=? AND hash=?",
                        params![key, h],
                    )?;
                    tx.execute("INSERT OR IGNORE INTO pending_unlink VALUES(?)", [h])?;
                }
            }
        }
        if apply {
            if result.eligible_files != p.files {
                return Err(stale());
            }
            add_space_bytes_locked(&tx, &space, -((result.bytes + result.bodies) as i64))?;
            tx.commit()?;
            self.finish_unlinks(&mut db)?;
        }
        Ok(result)
    }
}
