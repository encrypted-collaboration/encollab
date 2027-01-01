use super::*;

pub(crate) fn validate_repo_name(name: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        !name.is_empty()
            && !name.ends_with(".git")
            && name != "."
            && name != ".."
            && !name.contains(['/', '\\', ':', '\0']),
        "invalid repository name"
    );
    Ok(())
}

/// Serialize eviction with receive-pack and outbox delivery. Check actual
/// refs as well as the durable dirty marker before discarding local objects.
pub(crate) async fn manage_repo(
    engine: &ClientEngine,
    team: TeamId,
    repo: &str,
    op: &str,
) -> anyhow::Result<()> {
    validate_repo_name(repo)?;
    let _guard = engine.git_writer.lock().await;
    let (base, dirty) = baseline(engine, team, repo)?;
    anyhow::ensure!(!dirty, "pending Git changes must sync first");
    let dir = bare_repo_path(engine, &team, repo);
    for parent in [
        dir.parent().unwrap().parent().unwrap(),
        dir.parent().unwrap(),
        dir.as_path(),
    ] {
        anyhow::ensure!(!parent.is_symlink(), "cannot manage linked Git directories");
    }
    if op == "pin" {
        hydrate_mode(engine, team, repo, false).await?;
        return Ok(());
    }
    if dir.exists() {
        let listing = Command::new("git")
            .arg("--git-dir")
            .arg(&dir)
            .args(["for-each-ref", "--format=%(refname) %(objectname)"])
            .output()
            .await?;
        anyhow::ensure!(listing.status.success(), "cannot verify cached Git refs");
        for line in std::str::from_utf8(&listing.stdout)?.lines() {
            let (name, oid) = line
                .split_once(' ')
                .ok_or_else(|| anyhow::anyhow!("invalid cached ref"))?;
            anyhow::ensure!(
                base.get(name).is_some_and(|(_, v)| v == oid),
                "unverified local ref {name}, sync first"
            );
        }
    }
    if op == "clear" {
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        return Ok(());
    }
    // Restore the original if rebuilding fails, including a mid-download outage.
    let backup = dir.with_extension(format!("backup-{}", uuid::Uuid::new_v4()));
    let had = dir.exists();
    if had {
        fs::rename(&dir, &backup)?;
    }
    if let Err(e) = hydrate_mode(engine, team, repo, false).await {
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        if had {
            fs::rename(backup, dir)?;
        }
        return Err(e);
    }
    if had {
        fs::remove_dir_all(backup)?;
    }
    Ok(())
}
