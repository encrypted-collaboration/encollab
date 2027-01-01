use super::*;
use crate::git_http::{
    bare_repo_path,
    maintenance::{manage_repo, validate_repo_name},
};
use rusqlite::params;
use serde_json::{json, Value};

#[derive(serde::Deserialize)]
pub(crate) struct StorageAction {
    op: String,
    space: Option<String>,
    name: Option<String>,
    kind: Option<String>,
    cache_mib: Option<u64>,
    dm_days: Option<u32>,
}

pub(crate) fn space(id: &str) -> anyhow::Result<SpaceId> {
    if id.starts_with("t1") {
        Ok(SpaceId::Team(TeamId::decode(id)?))
    } else {
        Ok(SpaceId::Personal(UserId::decode(id)?))
    }
}

pub(super) fn cache_config(db: &LocalDb) -> anyhow::Result<(u64, HashSet<ChunkKey>)> {
    let conn = db.conn.lock().unwrap();
    let limit: u64 = conn.query_row("SELECT cache_mib FROM storage_policy", [], |r| r.get(0))?;
    let mut stmt=conn.prepare("SELECT space,chunks_json FROM offline_pins JOIN current_files ON space=space_id AND path=name WHERE kind='file'")?;
    let mut rows = stmt.query([])?;
    let mut pins = HashSet::new();
    while let Some(row) = rows.next()? {
        let id = space(&row.get::<_, String>(0)?)?;
        for chunk in decode_chunks_json(&row.get::<_, String>(1)?)? {
            pins.insert((id, chunk.blob_hash));
        }
    }
    Ok((limit.saturating_mul(1 << 20), pins))
}

fn size(path: &Path) -> std::io::Result<u64> {
    let m = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    if m.is_file() {
        return Ok(m.len());
    }
    if !m.is_dir() {
        return Ok(0);
    }
    let mut n = 0;
    for entry in std::fs::read_dir(path)? {
        n += size(&entry?.path())?;
    }
    Ok(n)
}

impl ClientEngine {
    fn pins(&self) -> anyhow::Result<HashSet<(String, String, String)>> {
        let db = self.db.conn.lock().unwrap();
        let mut stmt = db.prepare("SELECT space,kind,name FROM offline_pins")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    fn refresh_limit(&self, clear: bool) -> anyhow::Result<()> {
        let (limit, pins) = cache_config(&self.db)?;
        self.file_chunk_cache
            .lock()
            .unwrap()
            .configure(limit, pins, clear);
        Ok(())
    }

    pub fn storage_report(&self) -> anyhow::Result<Value> {
        let pins = self.pins()?;
        let mut spaces = vec![SpaceId::Personal(self.user_id())];
        let admins: HashSet<_> = self
            .cached_my_teams()?
            .into_iter()
            .filter(|m| m.role.is_admin())
            .map(|m| m.team_id)
            .collect();
        spaces.extend(
            self.cached_my_teams()?
                .into_iter()
                .map(|m| SpaceId::Team(m.team_id)),
        );
        let mut rows = Vec::new();
        for id in spaces {
            let key = id.as_str_id();
            let files = self.db.list_files(&id)?;
            let mut entries = Vec::new();
            let mut git = 0;
            if let SpaceId::Team(team) = id {
                for repo in self.db.list_git_repos(&id)? {
                    let name = repo.repo_name;
                    if validate_repo_name(&name).is_err() {
                        continue;
                    }
                    let bytes = size(&bare_repo_path(self, &team, &name))?;
                    git += bytes;
                    let dirty: bool = self.db.conn.lock().unwrap().query_row(
                        "SELECT EXISTS(SELECT 1 FROM git_outbox WHERE team=? AND repo=? AND dirty)",
                        params![key, name],
                        |r| r.get(0),
                    )?;
                    entries.push(
                        json!({"kind":"git","name":name,"bytes":bytes,"pending":dirty,
                        "pinned":pins.contains(&(key.clone(),"git".into(),name.clone()))}),
                    );
                }
            }
            let logical: u64 = files.iter().map(|f| f.total_size).sum();
            for f in files {
                entries.push(json!({"kind":"file","name":f.path,"bytes":f.total_size,
                    "pinned":pins.contains(&(key.clone(),"file".into(),f.path.clone()))}));
            }
            let staged:i64=self.db.conn.lock().unwrap().query_row("SELECT coalesce(sum(length(event)),0) +
                (SELECT coalesce(sum(length(ciphertext)),0) FROM outbox_chunks JOIN outbox USING(version) WHERE space=?1)
                FROM outbox WHERE space=?1",[&key],|r|r.get(0))?;
            let chunks = self.file_chunk_cache.lock().unwrap().usage(id);
            let label = self
                .db
                .get_workspace(&id)?
                .map(|w| w.name)
                .unwrap_or_else(|| {
                    if matches!(id, SpaceId::Personal(_)) {
                        "Personal".into()
                    } else {
                        key.clone()
                    }
                });
            let manage = match id {
                SpaceId::Personal(_) => true,
                SpaceId::Team(team) => admins.contains(&team),
            };
            rows.push(json!({"manage":manage,"space":key,"label":label,"chunks":chunks,"git":git,"pending_bytes":staged,"logical_files":logical,"items":entries}));
        }
        // The default profile also hosts sibling accounts under accounts/.
        let mut disk = 0;
        for entry in std::fs::read_dir(&self.data_dir)? {
            let entry = entry?;
            if entry.file_name() != "accounts" {
                disk += size(&entry.path())?;
            }
        }
        let pending = self.pending_count()?;
        let db = self.db.conn.lock().unwrap();
        let (limit, days): (u64, u32) =
            db.query_row("SELECT cache_mib,dm_days FROM storage_policy", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        let number = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0));
        Ok(
            json!({"cache_mib":limit,"dm_days":days,"directory":disk,"pending":pending,"spaces":rows,
            "database":number("SELECT page_size*page_count FROM pragma_page_size,pragma_page_count")?,
            "reusable":number("SELECT page_size*freelist_count FROM pragma_page_size,pragma_freelist_count")?,
            "dm":number("SELECT coalesce(sum(length(body)),0) FROM dm_local WHERE server_id IS NOT NULL")?,
            "pending_dm":number("SELECT coalesce(sum(length(body)+coalesce(length(file),0)+coalesce(length(request),0)),0) FROM dm_local WHERE server_id IS NULL")?}),
        )
    }

    fn database_maintenance(&self, compact: bool) -> anyhow::Result<()> {
        let mut db = self.db.conn.lock().unwrap();
        let tx = db.transaction()?;
        // Pending edits and replies may still reference temporary handles.
        // Keep the entire conversation until all its actions are delivered.
        let removed=tx.execute("DELETE FROM dm_local WHERE server_id IS NOT NULL
            AND peer NOT IN (SELECT peer FROM dm_local WHERE server_id IS NULL)
            AND local_id IN (SELECT dm_age.id FROM dm_age,storage_policy WHERE dm_days>0 AND saved < unixepoch()-dm_days*86400)",[])?;
        if removed > 0 {
            tx.execute("DELETE FROM sealed_history", [])?;
        }
        // Keep tombstones for conflict resolution. Never clean a space with
        // unacknowledged local changes, including ambiguous append receipts.
        tx.execute_batch("
            CREATE TEMP TABLE IF NOT EXISTS clean_spaces(id TEXT PRIMARY KEY);
            DELETE FROM clean_spaces;
            INSERT INTO clean_spaces SELECT space_id FROM sync_cursors
              EXCEPT SELECT space FROM outbox EXCEPT SELECT space_id FROM pending_appends;
            UPDATE chat_messages SET body_md='',calendar_invite_json=NULL,pinned=0
              WHERE deleted AND space_id IN clean_spaces AND (body_md!='' OR calendar_invite_json IS NOT NULL);
            UPDATE calendar_events SET title='',description='',location='',rrule=NULL
              WHERE deleted AND space_id IN clean_spaces;
            UPDATE files SET wrapped_fek_cbor=x'',chunks_json='[]',total_size=0
              WHERE deleted AND space_id IN clean_spaces AND length(wrapped_fek_cbor)>0;
            UPDATE issues SET title='',description_md='',description_crdt=x'0000',assignee_id=NULL
              WHERE deleted AND space_id IN clean_spaces AND (title!='' OR description_md!='' OR length(description_crdt)>2);
            DELETE FROM issues_fts WHERE (space_id,issue_id) IN
              (SELECT space_id,issue_id FROM issues WHERE deleted AND space_id IN clean_spaces);
            DELETE FROM chat_fts WHERE (space_id,message_id) IN
              (SELECT space_id,message_id FROM chat_messages WHERE deleted AND space_id IN clean_spaces);
            DELETE FROM chat_reactions WHERE (space_id,message_id) IN
              (SELECT space_id,message_id FROM chat_messages WHERE deleted AND space_id IN clean_spaces);
            DELETE FROM calendar_rsvps WHERE (space_id,event_id) IN
              (SELECT space_id,event_id FROM calendar_events WHERE deleted AND space_id IN clean_spaces);")?;
        for table in [
            "issue_tags",
            "issue_comments",
            "issue_custom_fields",
            "issue_activity",
        ] {
            tx.execute(
                &format!(
                    "DELETE FROM {table} WHERE (space_id,issue_id) IN
                (SELECT space_id,issue_id FROM issues WHERE deleted AND space_id IN clean_spaces)"
                ),
                [],
            )?;
        }
        let mut active = HashMap::new();
        {
            let mut stmt = tx.prepare(
                "SELECT id,chunks_json FROM clean_spaces LEFT JOIN current_files ON space_id=id",
            )?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let id = space(&row.get::<_, String>(0)?)?;
                let hashes = active.entry(id).or_insert_with(HashSet::new);
                if let Some(json) = row.get::<_, Option<String>>(1)? {
                    hashes.extend(decode_chunks_json(&json)?.into_iter().map(|c| c.blob_hash));
                }
            }
        }
        tx.commit()?;
        self.file_chunk_cache
            .lock()
            .unwrap()
            .discard_obsolete(&active);
        if compact {
            db.execute_batch(
                "PRAGMA auto_vacuum=INCREMENTAL; VACUUM; PRAGMA wal_checkpoint(TRUNCATE);",
            )?;
        } else {
            db.execute_batch(
                "PRAGMA optimize; PRAGMA incremental_vacuum(256); PRAGMA wal_checkpoint(PASSIVE);",
            )?;
        }
        Ok(())
    }

    async fn fill_pin(&self, id: SpaceId, kind: &str, name: &str) -> anyhow::Result<()> {
        if kind == "git" {
            let SpaceId::Team(team) = id else {
                anyhow::bail!("Git requires a team")
            };
            return manage_repo(self, team, name, "pin").await;
        }
        let (rec, live) = self
            .db
            .file_for_download(&id, name)?
            .ok_or_else(|| anyhow::anyhow!("file unavailable"))?;
        if live.is_some() {
            return Ok(());
        }
        let chunks = decode_chunks_json(&rec.chunks_json)?;
        let (_, _, mut stream) = self.download_stream(id, name).await?;
        while let Some(chunk) = stream.try_next().await? {
            drop(chunk);
        }
        for c in chunks {
            let key = (id, c.blob_hash);
            if !self.file_chunk_cache.lock().unwrap().contains(key) {
                if let Some(bytes) = self.staged_chunk(c.blob_hash)? {
                    self.cache_file_chunk(self.file_cache_generation().await, key, bytes.into())
                        .await;
                }
                anyhow::ensure!(
                    self.file_chunk_cache.lock().unwrap().contains(key),
                    "could not cache pinned file"
                );
            }
        }
        Ok(())
    }

    pub(super) async fn maintain_storage(&self) -> anyhow::Result<()> {
        let client = self.clone();
        tokio::task::spawn_blocking(move || client.database_maintenance(false)).await??;
        self.refresh_limit(false)?;
        for (key, kind, name) in self.pins()? {
            let id = space(&key)?;
            if kind == "file" {
                let Some((rec, live)) = self.db.file_for_download(&id, &name)? else {
                    continue;
                };
                if live.is_some()
                    || decode_chunks_json(&rec.chunks_json)?.iter().all(|c| {
                        self.file_chunk_cache
                            .lock()
                            .unwrap()
                            .contains((id, c.blob_hash))
                    })
                {
                    continue;
                }
            }
            if let Err(e) = self.fill_pin(id, &kind, &name).await {
                tracing::debug!("pin refresh deferred: {e}");
            }
        }
        Ok(())
    }

    pub(crate) async fn change_storage(&self, a: StorageAction) -> anyhow::Result<()> {
        match a.op.as_str() {
            "settings" => {
                let mib = a
                    .cache_mib
                    .ok_or_else(|| anyhow::anyhow!("missing cache size"))?;
                let days = a
                    .dm_days
                    .ok_or_else(|| anyhow::anyhow!("missing retention days"))?;
                anyhow::ensure!(
                    mib <= 1048576 && days <= 36500,
                    "storage limits out of range"
                );
                self.db.conn.lock().unwrap().execute(
                    "UPDATE storage_policy SET cache_mib=?,dm_days=?",
                    params![mib, days],
                )?;
                self.refresh_limit(false)?;
                self.database_maintenance(false)?;
            }
            "compact" => {
                let client = self.clone();
                tokio::task::spawn_blocking(move || client.database_maintenance(true)).await??;
            }
            "clear_downloads" => self.refresh_limit(true)?,
            "pin" | "unpin" | "clear" | "rebuild" => {
                let key = a.space.unwrap_or_default();
                let id = space(&key)?;
                let name = a.name.unwrap_or_default();
                let kind = a.kind.unwrap_or_default();
                let pin = (key.clone(), kind.clone(), name.clone());
                let pinned = self.pins()?.contains(&pin);
                if a.op == "unpin" {
                    self.db.conn.lock().unwrap().execute(
                        "DELETE FROM offline_pins WHERE space=? AND kind=? AND name=?",
                        params![key, kind, name],
                    )?;
                    return self.refresh_limit(false);
                }
                if kind == "git" {
                    let SpaceId::Team(team) = id else {
                        anyhow::bail!("team required")
                    };
                    anyhow::ensure!(
                        self.db
                            .list_git_repos(&id)?
                            .iter()
                            .any(|r| r.repo_name == name),
                        "unknown repository"
                    );
                    if a.op != "pin" {
                        anyhow::ensure!(
                            !pinned || a.op == "rebuild",
                            "unpin this repository first"
                        );
                        return manage_repo(self, team, &name, &a.op).await;
                    }
                } else {
                    anyhow::ensure!(
                        kind == "file"
                            && a.op == "pin"
                            && self.db.get_file_record(&id, &name)?.is_some(),
                        "unknown file"
                    );
                }
                self.db.conn.lock().unwrap().execute(
                    "INSERT OR IGNORE INTO offline_pins VALUES(?,?,?)",
                    params![key, kind, name],
                )?;
                self.refresh_limit(false)?;
                if let Err(e) = self.fill_pin(id, &kind, &name).await {
                    if !pinned {
                        self.db.conn.lock().unwrap().execute(
                            "DELETE FROM offline_pins WHERE space=? AND kind=? AND name=?",
                            params![key, kind, name],
                        )?;
                        self.refresh_limit(false)?;
                    }
                    return Err(e);
                }
            }
            _ => anyhow::bail!("unknown storage action"),
        }
        Ok(())
    }
}
