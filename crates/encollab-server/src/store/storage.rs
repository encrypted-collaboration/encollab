use super::*;
use serde_json::{json, Value};

const DAY: i64 = 86_400_000;
pub(super) fn init(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("
    CREATE TABLE IF NOT EXISTS file_objects(space TEXT,hash TEXT,snapshot INTEGER,PRIMARY KEY(space,hash));
    CREATE TABLE IF NOT EXISTS erasures(id INTEGER PRIMARY KEY,proof BLOB NOT NULL);
    CREATE TABLE IF NOT EXISTS erased_events(space TEXT,seq INTEGER,proof INTEGER,PRIMARY KEY(space,seq));
    CREATE TABLE IF NOT EXISTS quotas(space TEXT PRIMARY KEY,bytes INTEGER NOT NULL);
    CREATE TABLE IF NOT EXISTS disk_policy(id INTEGER PRIMARY KEY, grace INTEGER NOT NULL, warn INTEGER NOT NULL);
    INSERT OR IGNORE INTO disk_policy VALUES(1,7,1073741824);
    CREATE TABLE IF NOT EXISTS managed_packs(space TEXT,hash TEXT,retired INTEGER,PRIMARY KEY(space,hash));
    CREATE INDEX IF NOT EXISTS retired_at ON managed_packs(retired);
    CREATE TABLE IF NOT EXISTS pack_use(space TEXT,repo TEXT,name TEXT,hash TEXT,PRIMARY KEY(space,repo,name,hash));
    CREATE INDEX IF NOT EXISTS uses_by_pack ON pack_use(space,hash);
    CREATE TABLE IF NOT EXISTS pending_unlink(hash TEXT PRIMARY KEY);")
}

// Serialized by the same transaction as the version check and signed ref write.
// An omitted chain (old client) cannot schedule any deletion.
pub(super) fn replace_chain(
    db: &Connection,
    head: &SignedGitRefHead,
    chain: &[Hash32],
) -> StoreResult<()> {
    if chain.is_empty() || chain.len() > 16 {
        return Err(StoreError::BadRequest("invalid Git pack count".into()));
    }
    let space = head.team_id.encode();
    let repo = head.repo_id_hash.to_hex();
    let name = head.ref_name_hash.to_hex();
    db.execute(
        "UPDATE managed_packs SET retired=? WHERE space=? AND hash IN
        (SELECT hash FROM pack_use WHERE space=? AND repo=? AND name=?)",
        params![Utc::now().timestamp_millis(), space, space, repo, name],
    )?;
    db.execute(
        "DELETE FROM pack_use WHERE space=? AND repo=? AND name=?",
        params![space, repo, name],
    )?;
    for hash in chain {
        let h = hash.to_hex();
        if db.execute(
            "INSERT INTO pack_use SELECT ?1,?2,?3,?4 WHERE EXISTS
            (SELECT 1 FROM blobs WHERE space_id=?1 AND blob_hash=?4)",
            params![space, repo, name, h],
        )? == 0
        {
            return Err(StoreError::Conflict(
                "missing Git pack, retry upload".into(),
            ));
        }
        db.execute(
            "UPDATE managed_packs SET retired=NULL WHERE space=? AND hash=?",
            params![space, h],
        )?;
    }
    Ok(())
}

fn disk_size(dir: &Path) -> std::io::Result<u64> {
    let mut bytes = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            bytes += disk_size(&entry.path())?
        }
        if kind.is_file() {
            match entry.metadata() {
                Ok(m) => bytes += m.len(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok(bytes)
}

fn free_bytes(dir: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        let out = std::process::Command::new("df")
            .arg("-Pk")
            .arg(dir.canonicalize().ok()?)
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let line = String::from_utf8(out.stdout).ok()?;
        let fields: Vec<_> = line.lines().last()?.split_whitespace().collect();
        let percent = fields.iter().position(|s| s.ends_with('%'))?;
        return fields
            .get(percent.checked_sub(1)?)?
            .parse::<u64>()
            .ok()?
            .checked_mul(1024);
    }
    #[cfg(windows)]
    {
        let out = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-Item -LiteralPath $env:ENCOLLAB_DISK_PATH).PSDrive.Free",
            ])
            .env("ENCOLLAB_DISK_PATH", dir)
            .output()
            .ok()?;
        return String::from_utf8(out.stdout).ok()?.trim().parse().ok();
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = dir;
        None
    }
}

impl ServerStore {
    pub fn storage_policy(&self, grace: Option<u32>, warn: Option<u64>) -> StoreResult<()> {
        if grace == Some(0) {
            return Err(StoreError::BadRequest(
                "grace must be at least one day".into(),
            ));
        }
        self.conn.lock().unwrap().execute(
            "UPDATE disk_policy SET grace=coalesce(?,grace),warn=coalesce(?,warn) WHERE id=1",
            params![grace, warn],
        )?;
        Ok(())
    }
    pub fn set_storage_quota(&self, space: &str, bytes: u64) -> StoreResult<()> {
        let db = self.conn.lock().unwrap();
        if !db.query_row("SELECT EXISTS(SELECT 1 FROM users WHERE user_id=?1 UNION ALL SELECT 1 FROM teams WHERE team_id=?1)",[space],|r|r.get::<_,bool>(0))?{
            return Err(StoreError::NotFound("unknown user or team".into()))
        }
        if bytes == 0 {
            db.execute("DELETE FROM quotas WHERE space=?", [space])?;
        } else {
            db.execute(
                "INSERT OR REPLACE INTO quotas VALUES(?,?)",
                params![space, bytes],
            )?;
        }
        Ok(())
    }

    pub fn storage_report(&self) -> StoreResult<Value> {
        let root = self.blobs_dir.parent().unwrap();
        let disk = disk_size(root)?;
        let blobs = disk_size(&self.blobs_dir)?;
        let free = free_bytes(root);
        let db = self.conn.lock().unwrap();
        let (grace, warn): (i64, u64) =
            db.query_row("SELECT grace,warn FROM disk_policy", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        let mut spaces = Vec::new();
        let mut stmt=db.prepare("SELECT id,used,q.bytes FROM (SELECT user_id id,bytes_used used FROM users UNION ALL SELECT team_id,bytes_used FROM teams) LEFT JOIN quotas q ON space=id ORDER BY used DESC")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            spaces.push(json!({"space":r.get::<_,String>(0)?,"logical_bytes":r.get::<_,i64>(1)?,"quota":r.get::<_,Option<i64>>(2)?}));
        }
        let sum = |sql: &str| {
            db.query_row(sql, [], |r| r.get::<_, Option<i64>>(0))
                .map(|n| n.unwrap_or(0))
        };
        let mut snapshot_bytes = 0i64;
        let mut snapshots = db.prepare("SELECT raw_record FROM space_snapshots")?;
        let mut rows = snapshots.query([])?;
        while let Some(row) = rows.next()? {
            let snap: SnapshotRecord = from_cbor(&row.get::<_, Vec<u8>>(0)?)?;
            snapshot_bytes += db
                .query_row(
                    "SELECT size_bytes FROM blobs WHERE blob_hash=? AND space_id=?",
                    params![snap.blob_hash.to_hex(), snap.space_id.as_str_id()],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?
                .unwrap_or(0);
        }
        Ok(
            json!({"directory_bytes":disk,"blob_files_bytes":blobs,"free_bytes":free,
            "warn_below_bytes":warn,"low_disk":free.map(|n|n<warn),"git_grace_days":grace,"spaces":spaces,
            "logical_blob_bytes":sum("SELECT sum(size_bytes) FROM blobs")?,
            "managed_git_bytes":sum("SELECT sum(size_bytes) FROM blobs JOIN managed_packs ON space=space_id AND hash=blob_hash")?,
            "git_ref_bytes":sum("SELECT sum(length(raw_head)) FROM git_refs")?,
            "snapshot_blob_bytes":snapshot_bytes,
            "encrypted_event_bytes":sum("SELECT sum(length(raw_event)) FROM space_events")?,
            "dm_bytes":sum("SELECT sum(length(record)+length(attachment)) FROM direct")?,
            "inbox_bytes":sum("SELECT sum(length(raw_sealed)) FROM inbox")?,
            "database_bytes":sum("SELECT page_size*page_count FROM pragma_page_size,pragma_page_count")?,
            "reusable_bytes":sum("SELECT page_size*freelist_count FROM pragma_page_size,pragma_freelist_count")?}),
        )
    }

    pub fn cleanup_packs(&self, apply: bool) -> StoreResult<Value> {
        let mut db = self.conn.lock().unwrap();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let days: i64 = tx.query_row("SELECT grace FROM disk_policy", [], |r| r.get(0))?;
        let cutoff = Utc::now().timestamp_millis() - days * DAY;
        let packs = {
            let mut stmt=tx.prepare("SELECT m.space,m.hash,b.size_bytes FROM managed_packs m
                JOIN blobs b ON b.space_id=m.space AND b.blob_hash=m.hash
                WHERE m.retired<=? AND NOT EXISTS(SELECT 1 FROM pack_use WHERE space=m.space AND hash=m.hash)")?;
            let rows = stmt.query_map([cutoff], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let bytes: i64 = packs.iter().map(|r| r.2).sum();
        if apply {
            for (space, hash, n) in &packs {
                tx.execute(
                    "DELETE FROM managed_packs WHERE space=? AND hash=?",
                    params![space, hash],
                )?;
                tx.execute(
                    "DELETE FROM blobs WHERE space_id=? AND blob_hash=?",
                    params![space, hash],
                )?;
                tx.execute(
                    "UPDATE teams SET bytes_used=max(0,bytes_used-?) WHERE team_id=?",
                    params![n, space],
                )?;
                tx.execute("INSERT OR IGNORE INTO pending_unlink VALUES(?)", [hash])?;
            }
        }
        tx.commit()?;
        let mut freed = 0;
        if apply {
            freed = self.finish_unlinks(&mut db)?;
        }
        Ok(
            json!({"dry_run":!apply,"eligible_packs":packs.len(),"logical_bytes":bytes,"removed_file_bytes":freed}),
        )
    }

    pub(super) fn finish_unlinks(&self, db: &mut Connection) -> StoreResult<u64> {
        let mut freed = 0;
        // A crash can leave an orphan, never a missing live blob. Recheck
        // all spaces under the write lock before unlinking shared content.
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let hashes = {
            let mut stmt=tx.prepare("SELECT hash FROM pending_unlink WHERE NOT EXISTS(SELECT 1 FROM blobs WHERE blob_hash=hash)")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for h in hashes {
            let path = self.blob_path(&Hash32::from_hex(&h)?.to_hex());
            let n = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            match fs::remove_file(path) {
                Ok(()) => freed += n,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        tx.execute("DELETE FROM pending_unlink", [])?;
        tx.commit()?;
        db.execute_batch("PRAGMA wal_checkpoint(PASSIVE); PRAGMA optimize;")?;
        Ok(freed)
    }

    /// Full compaction is deliberately operator-initiated. VACUUM can take
    /// a long write lock and temporarily require two database sizes on disk.
    pub fn compact_storage(&self, apply: bool) -> StoreResult<Value> {
        let db = self.conn.lock().unwrap();
        let usage = || db.query_row(
            "SELECT page_size*page_count, page_size*freelist_count
             FROM pragma_page_size, pragma_page_count, pragma_freelist_count",
            [], |r| Ok((r.get::<_, u64>(0)?, r.get::<_, u64>(1)?)),
        );
        let (before, reusable) = usage()?;
        if apply {
            db.execute_batch(
                "PRAGMA auto_vacuum=INCREMENTAL; VACUUM; PRAGMA wal_checkpoint(TRUNCATE);",
            )?;
        }
        let (after, _) = usage()?;
        Ok(json!({"dry_run":!apply, "before_bytes":before, "reusable_bytes":reusable,
            "after_bytes":after, "free_bytes":free_bytes(&self.blobs_dir)}))
    }

    pub fn storage_maintenance(&self) -> StoreResult<()> {
        let warn: u64 =
            self.conn
                .lock()
                .unwrap()
                .query_row("SELECT warn FROM disk_policy", [], |r| r.get(0))?;
        if warn > 0 {
            match free_bytes(&self.blobs_dir) {
                Some(n) if n < warn => tracing::warn!(
                    "Low server disk space: {n} bytes free, warning threshold {warn}"
                ),
                None => tracing::warn!("Could not measure free space for the blob directory"),
                _ => {}
            }
        }
        self.cleanup_packs(true)?;
        self.conn.lock().unwrap().execute_batch("PRAGMA incremental_vacuum(256);")?;
        Ok(())
    }
}
