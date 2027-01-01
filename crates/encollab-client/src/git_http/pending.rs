use super::*;
use rusqlite::{params, OptionalExtension};

pub(super) type Baseline = std::collections::BTreeMap<String, (u64, String)>;

pub(super) fn baseline(
    engine: &ClientEngine,
    team: TeamId,
    repo: &str,
) -> anyhow::Result<(Baseline, bool)> {
    let row: Option<(Vec<u8>, bool)> = engine
        .db
        .conn
        .lock()
        .unwrap()
        .query_row(
            "SELECT base,dirty FROM git_outbox WHERE team=? AND repo=?",
            params![team.encode(), repo],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match row {
        Some((bytes, dirty)) => Ok((serde_json::from_slice(&bytes)?, dirty)),
        None => Ok(Default::default()),
    }
}

pub(super) fn store_base(
    engine: &ClientEngine,
    team: TeamId,
    repo: &str,
    base: &Baseline,
    dirty: bool,
) -> anyhow::Result<()> {
    engine.db.conn.lock().unwrap().execute(
        "INSERT OR REPLACE INTO git_outbox VALUES(?,?,?,?)",
        params![team.encode(), repo, serde_json::to_vec(base)?, dirty],
    )?;
    Ok(())
}

pub(crate) async fn retry_git(engine: &ClientEngine) -> anyhow::Result<()> {
    let pending = {
        let db = engine.db.conn.lock().unwrap();
        let mut st = db.prepare("SELECT team,repo FROM git_outbox WHERE dirty")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    let mut failure = None;
    for (id, repo) in pending {
        let _guard = engine.git_writer.lock().await;
        let team = TeamId::decode(&id)?;
        let (base, dirty) = baseline(engine, team, &repo)?;
        if dirty {
            engine.invalidate_refs(team);
            if let Err(e) = flush_git(
                engine,
                team,
                &repo,
                &bare_repo_path(engine, &team, &repo),
                base,
            )
            .await
            {
                failure = Some(e);
            }
        }
    }
    if let Some(e) = failure {
        return Err(e);
    }
    Ok(())
}
