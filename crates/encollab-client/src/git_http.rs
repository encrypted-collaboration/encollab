use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use axum::body::Bytes;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use encollab_crypto::TeamId;
use encollab_proto::{PrState, SpaceId};

use crate::engine::ClientEngine;
use crate::local_db::PullRequestView;

#[derive(Deserialize)]
pub struct InfoRefsQuery {
    pub service: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GitCommitSummary {
    pub oid: String,
    pub author: String,
    pub date: String,
    pub subject: String,
    pub body: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GitCommitsPage {
    pub commits: Vec<GitCommitSummary>,
    pub total: usize,
    pub has_more: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GitTreeEntry {
    pub mode: String,
    pub kind: String,
    pub oid: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GitBranchInfo {
    pub name: String,
    pub ref_name: String,
    pub oid: String,
    pub is_head: bool,
    pub last_subject: String,
    pub last_date: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GitCompareSummary {
    pub base_branch: String,
    pub head_branch: String,
    pub commits_ahead: Vec<GitCommitSummary>,
    pub diff: String,
}

pub(crate) fn bare_repo_path(engine: &ClientEngine, team_id: &TeamId, repo_name: &str) -> PathBuf {
    let clean = repo_name.trim_end_matches(".git");
    engine
        .data_dir
        .join("git_cache")
        .join(team_id.encode())
        .join(format!("{clean}.git"))
}

async fn ensure_bare_repo(path: &Path) -> anyhow::Result<()> {
    if !path.join("HEAD").exists() {
        fs::create_dir_all(path)?;
        let out = Command::new("git")
            .args(["init", "--bare", "--initial-branch=main"])
            .arg(path)
            .output()
            .await?;
        if !out.status.success() {
            anyhow::bail!(
                "git init --bare failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
    Ok(())
}

mod pending;
use maintenance::validate_repo_name;
pub(crate) mod maintenance;
use pending::{baseline, store_base, Baseline};
pub(crate) use pending::retry_git;

/// Hydrate the local bare git cache for `(team_id, repo_name)` by verifying & decrypting
/// all signed remote refs and encrypted packfile blobs from the server.
pub async fn hydrate_local_git_cache(
    engine: &ClientEngine,
    team_id: TeamId,
    repo_name: &str,
) -> anyhow::Result<(PathBuf, u64)> {
    let _guard = engine.git_writer.lock().await;
    hydrate_locked(engine, team_id, repo_name).await
}

async fn hydrate_locked(
    engine: &ClientEngine,
    team_id: TeamId,
    repo_name: &str,
) -> anyhow::Result<(PathBuf, u64)> {
    hydrate_mode(engine, team_id, repo_name, true).await
}

async fn hydrate_mode(
    engine: &ClientEngine,
    team_id: TeamId,
    repo_name: &str,
    allow_offline: bool,
) -> anyhow::Result<(PathBuf, u64)> {
    let clean = repo_name.trim_end_matches(".git");
    validate_repo_name(clean)?;
    let repo_dir = bare_repo_path(engine, &team_id, clean);
    ensure_bare_repo(&repo_dir).await?;

    let (base, dirty) = baseline(engine, team_id, clean)?;
    let cached_version = base
        .values()
        .map(|(version, _)| *version)
        .max()
        .unwrap_or(0);
    // The bare repository owns pending objects and refs. Never reset them
    // to server tips until all local changes have been acknowledged.
    if dirty {
        return Ok((repo_dir, cached_version));
    }
    let refs = match engine.fetch_decrypted_git_refs(team_id).await {
        Ok(rows) => rows,
        Err(e) if allow_offline && crate::engine::outbox::unavailable(&e) => {
            anyhow::ensure!(
                engine
                    .db
                    .list_git_repos(&SpaceId::Team(team_id))?
                    .iter()
                    .any(|r| r.repo_name == clean),
                "unknown offline repository"
            );
            store_base(engine, team_id, clean, &base, false)?;
            return Ok((repo_dir, cached_version));
        }
        Err(e) => return Err(e),
    };
    let mut verified = Baseline::new();
    let mut max_version = 0u64;

    let listing = Command::new("git")
        .arg("--git-dir")
        .arg(&repo_dir)
        .args(["for-each-ref", "--format=%(refname) %(objectname)"])
        .output()
        .await?;
    anyhow::ensure!(listing.status.success(), "cannot list cached refs");
    let text = String::from_utf8_lossy(&listing.stdout);
    let local: std::collections::HashMap<_, _> =
        text.lines().filter_map(|l| l.split_once(' ')).collect();
    for (head, state) in refs {
        if state.repo_name != clean {
            continue;
        }
        verified.insert(
            state.ref_name.clone(),
            (head.version, state.target_oid.clone()),
        );
        max_version = max_version.max(head.version);
        for pack_ref in &state.pack_blobs {
            let marker = repo_dir
                .join("objects")
                .join("pack")
                .join(format!("encollab-{}.done", pack_ref.blob_hash.to_hex()));
            if marker.exists() {
                continue;
            }
            let pack_bytes = engine
                .fetch_decrypted_git_pack(team_id, head.epoch, &state.target_oid, pack_ref)
                .await?;
            let pack_tmp = repo_dir
                .join("objects")
                .join("pack")
                .join(format!("pack-{}.pack", pack_ref.blob_hash.to_hex()));
            fs::create_dir_all(pack_tmp.parent().unwrap())?;
            fs::write(&pack_tmp, &pack_bytes)?;
            let idx_out = Command::new("git")
                .arg("--git-dir")
                .arg(&repo_dir)
                .args(["index-pack", "--fix-thin"])
                .arg(&pack_tmp)
                .output()
                .await?;
            if idx_out.status.success() {
                let _ = fs::write(&marker, b"ok");
            } else {
                // Fallback: unpack-objects if pack already indexed or thin
                let mut child = Command::new("git")
                    .arg("--git-dir")
                    .arg(&repo_dir)
                    .arg("unpack-objects")
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()?;
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(&pack_bytes).await;
                }
                let status = child.wait().await?;
                let _ = fs::remove_file(&pack_tmp);
                anyhow::ensure!(status.success(), "git unpack-objects failed");
                let _ = fs::write(&marker, b"ok");
            }
        }
        if local.get(state.ref_name.as_str()).copied() == Some(state.target_oid.as_str()) {
            continue;
        }
        // Update ref pointer in bare cache
        let update = Command::new("git")
            .arg("--git-dir")
            .arg(&repo_dir)
            .args(["update-ref", &state.ref_name, &state.target_oid])
            .output()
            .await?;
        anyhow::ensure!(update.status.success(), "cannot hydrate cached ref");
    }

    // If HEAD points to an unborn branch (e.g. user pushed `master` instead of `main`),
    // automatically point HEAD to the first available branch so `ls-tree HEAD` & clones work!
    let head_ok = Command::new("git")
        .arg("--git-dir")
        .arg(&repo_dir)
        .args(["rev-parse", "--verify", "HEAD"])
        .output()
        .await
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !head_ok {
        if let Ok(br_out) = Command::new("git")
            .arg("--git-dir")
            .arg(&repo_dir)
            .args(["for-each-ref", "--format=%(refname)", "refs/heads/"])
            .output()
            .await
        {
            if let Some(first_branch) = String::from_utf8_lossy(&br_out.stdout)
                .lines()
                .find(|l| !l.trim().is_empty())
            {
                let _ = Command::new("git")
                    .arg("--git-dir")
                    .arg(&repo_dir)
                    .args(["symbolic-ref", "HEAD", first_branch.trim()])
                    .output()
                    .await;
            }
        }
    }

    store_base(engine, team_id, clean, &verified, false)?;
    Ok((repo_dir, max_version))
}

// Set the durable marker before Git changes the bare repository. A crash
// before the ref update just leaves a no-op for the next retry.
fn begin_git_write(engine: &ClientEngine, team: TeamId, repo: &str) -> anyhow::Result<()> {
    let clean = repo.trim_end_matches(".git");
    let (base, _) = baseline(engine, team, clean)?;
    store_base(engine, team, clean, &base, true)
}

/// Push all local refs of `repo_dir` to the E2EE server using encrypted packfiles + signed CAS refs.
async fn sync_local_git_cache_to_server(
    engine: &ClientEngine,
    team_id: TeamId,
    repo_name: &str,
    repo_dir: &Path,
) -> anyhow::Result<()> {
    let clean = repo_name.trim_end_matches(".git");
    let (base, _) = baseline(engine, team_id, clean)?;
    match flush_git(engine, team_id, clean, repo_dir, base).await {
        Err(e) if crate::engine::outbox::unavailable(&e) => Ok(()),
        result => result,
    }
}

async fn flush_git(
    engine: &ClientEngine,
    team_id: TeamId,
    clean: &str,
    repo_dir: &Path,
    mut base: Baseline,
) -> anyhow::Result<()> {
    let refs_out = Command::new("git")
        .arg("--git-dir")
        .arg(repo_dir)
        .args(["for-each-ref", "--format=%(refname) %(objectname)"])
        .output()
        .await?;
    anyhow::ensure!(refs_out.status.success(), "cannot list pending refs");
    let remote_refs = engine.fetch_decrypted_git_refs(team_id).await?;

    for line in String::from_utf8_lossy(&refs_out.stdout).lines() {
        let Some((ref_name, oid)) = line.split_once(' ') else {
            continue;
        };
        let existing = base.get(ref_name);
        if existing.is_some_and(|(_, target)| target == oid) {
            continue;
        }
        let expected_ver = existing.map(|(v, _)| *v).unwrap_or(0);
        if let Some((head, state)) = remote_refs
            .iter()
            .find(|(_, s)| s.repo_name == clean && s.ref_name == ref_name)
        {
            if state.target_oid == oid {
                base.insert(ref_name.into(), (head.version, oid.into()));
                store_base(engine, team_id, clean, &base, true)?;
                continue;
            }
            anyhow::ensure!(
                head.version == expected_ver,
                "CAS conflict pushing {ref_name}: remote advanced, local tip retained"
            );
        }

        // Each ref has its own base. Exclude only objects a fresh clone
        // can reconstruct from this exact chain. Bound replay to 16 packs.
        let (epoch, _) = engine.get_space_current_key(SpaceId::Team(team_id)).await?;
        let incremental = remote_refs
            .iter()
            .find(|(_, s)| s.repo_name == clean && s.ref_name == ref_name)
            .filter(|(head, s)| {
                head.epoch == epoch && !s.pack_blobs.is_empty() && s.pack_blobs.len() < 16
            });
        let mut revisions = format!("{oid}\n");
        if let Some((_, prior)) = incremental {
            anyhow::ensure!(
                prior.target_oid.len() == oid.len()
                    && prior.target_oid.bytes().all(|b| b.is_ascii_hexdigit()),
                "invalid git base"
            );
            revisions.push_str(&format!("^{}\n", prior.target_oid));
        }
        let mut pack_child = Command::new("git")
            .arg("--git-dir")
            .arg(repo_dir)
            .args(["pack-objects", "--stdout", "--revs"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = pack_child.stdin.take() {
            stdin.write_all(revisions.as_bytes()).await?;
        }
        let pack_out = pack_child.wait_with_output().await?;
        if !pack_out.status.success() {
            anyhow::bail!(
                "git pack-objects failed: {}",
                String::from_utf8_lossy(&pack_out.stderr)
            );
        }

        // Extract (commit_oid, commit_message) for automatic encrypted issue linking & auto-close
        let range_arg = existing
            .map(|(_, target)| format!("{target}..{oid}"))
            .unwrap_or_else(|| oid.to_string());
        let log_out = Command::new("git")
            .arg("--git-dir")
            .arg(repo_dir)
            .args(["log", "-n", "50", "--format=%H%x1f%B%x1e", &range_arg])
            .output()
            .await?;
        let commit_entries: Vec<(String, String)> = String::from_utf8_lossy(&log_out.stdout)
            .split('\x1e')
            .filter_map(|rec| {
                let rec = rec.trim();
                let (coid, cmsg) = rec.split_once('\x1f')?;
                let coid = coid.trim().to_string();
                let cmsg = cmsg.trim().to_string();
                if coid.is_empty() || cmsg.is_empty() {
                    None
                } else {
                    Some((coid, cmsg))
                }
            })
            .collect();

        let cas = engine
            .publish_pack(
                team_id,
                clean,
                ref_name,
                oid,
                &pack_out.stdout,
                &commit_entries,
                expected_ver,
                incremental.map(|(h, _)| h.epoch),
            )
            .await?;
        if !cas.accepted {
            anyhow::bail!(
                "CAS conflict pushing {ref_name}: remote moved to version {}",
                cas.current_version
            );
        }
        base.insert(ref_name.into(), (expected_ver + 1, oid.into()));
        store_base(engine, team_id, clean, &base, true)?;
    }
    store_base(engine, team_id, clean, &base, false)
}

// ============================================================================
// Axum Local Git Smart HTTP Endpoints (127.0.0.1)
// ============================================================================

pub async fn git_info_refs(
    State(engine): State<ClientEngine>,
    AxumPath((team_str, repo_raw)): AxumPath<(String, String)>,
    Query(q): Query<InfoRefsQuery>,
) -> Response {
    let Ok(team_id) = TeamId::decode(&team_str) else {
        return (StatusCode::BAD_REQUEST, "invalid team_id").into_response();
    };
    let service = match q.service.as_str() {
        "git-upload-pack" => "upload-pack",
        "git-receive-pack" => "receive-pack",
        _ => return (StatusCode::FORBIDDEN, "unsupported git service").into_response(),
    };
    let Ok((repo_dir, _)) = hydrate_local_git_cache(&engine, team_id, &repo_raw).await else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            "failed to hydrate git repo",
        )
            .into_response();
    };
    let Ok(out) = Command::new("git")
        .args([service, "--stateless-rpc", "--advertise-refs"])
        .arg(&repo_dir)
        .output()
        .await
    else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "git not available").into_response();
    };

    let header_line = format!("# service={}\n", q.service);
    let pkt_line = format!("{:04x}{}", header_line.len() + 4, header_line);
    let mut body = Vec::new();
    body.extend_from_slice(pkt_line.as_bytes());
    body.extend_from_slice(b"0000");
    body.extend_from_slice(&out.stdout);

    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            format!("application/x-{}-advertisement", q.service),
        )],
        body,
    )
        .into_response()
}

pub async fn git_upload_pack(
    State(engine): State<ClientEngine>,
    AxumPath((team_str, repo_raw)): AxumPath<(String, String)>,
    body: Bytes,
) -> Response {
    let Ok(team_id) = TeamId::decode(&team_str) else {
        return (StatusCode::BAD_REQUEST, "invalid team_id").into_response();
    };
    let Ok((repo_dir, _)) = hydrate_local_git_cache(&engine, team_id, &repo_raw).await else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "hydrate failed").into_response();
    };
    let Ok(mut child) = Command::new("git")
        .args(["upload-pack", "--stateless-rpc"])
        .arg(&repo_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "spawn git failed").into_response();
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(&body).await;
    }
    let Ok(out) = child.wait_with_output().await else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "git failed").into_response();
    };
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/x-git-upload-pack-result")],
        out.stdout,
    )
        .into_response()
}

pub async fn git_receive_pack(
    State(engine): State<ClientEngine>,
    AxumPath((team_str, repo_raw)): AxumPath<(String, String)>,
    body: Bytes,
) -> Response {
    let Ok(team_id) = TeamId::decode(&team_str) else {
        return (StatusCode::BAD_REQUEST, "invalid team_id").into_response();
    };
    let _guard = engine.git_writer.lock().await;
    let Ok((repo_dir, _)) = hydrate_locked(&engine, team_id, &repo_raw).await else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "hydrate failed").into_response();
    };
    if let Err(e) = begin_git_write(&engine,team_id,&repo_raw) {
        return (StatusCode::INTERNAL_SERVER_ERROR,e.to_string()).into_response();
    }
    let Ok(mut child) = Command::new("git")
        .args(["receive-pack", "--stateless-rpc"])
        .arg(&repo_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "spawn git failed").into_response();
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(&body).await;
    }
    let Ok(out) = child.wait_with_output().await else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "git receive-pack failed").into_response();
    };
    if let Err(e) = sync_local_git_cache_to_server(&engine, team_id, &repo_raw, &repo_dir).await {
        return (StatusCode::CONFLICT, format!("E2EE git sync failed: {e}")).into_response();
    }
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            "application/x-git-receive-pack-result",
        )],
        out.stdout,
    )
        .into_response()
}

// ============================================================================
// Web UI Repository Browsing Helpers
// ============================================================================

pub async fn browse_commits(
    engine: &ClientEngine,
    team_id: TeamId,
    repo_name: &str,
    git_ref: Option<&str>,
) -> anyhow::Result<Vec<GitCommitSummary>> {
    Ok(
        browse_commits_paged(engine, team_id, repo_name, git_ref, 0, 50)
            .await?
            .commits,
    )
}

pub async fn browse_commits_paged(
    engine: &ClientEngine,
    team_id: TeamId,
    repo_name: &str,
    git_ref: Option<&str>,
    offset: usize,
    limit: usize,
) -> anyhow::Result<GitCommitsPage> {
    let (repo_dir, _) = hydrate_local_git_cache(engine, team_id, repo_name).await?;
    let target_ref = match git_ref.map(str::trim).filter(|s| !s.is_empty()) {
        Some(r) => resolve_git_ref(&repo_dir, r).await,
        None => "--all".to_string(),
    };
    let count_out = Command::new("git")
        .arg("--git-dir")
        .arg(&repo_dir)
        .args(["rev-list", "--count", &target_ref])
        .output()
        .await?;
    let total: usize = if count_out.status.success() {
        String::from_utf8_lossy(&count_out.stdout)
            .trim()
            .parse()
            .unwrap_or(0)
    } else {
        0
    };
    let limit = limit.clamp(1, 200);
    let skip_arg = offset.to_string();
    let limit_arg = limit.to_string();
    let out = Command::new("git")
        .arg("--git-dir")
        .arg(&repo_dir)
        .args([
            "log",
            &target_ref,
            "--skip",
            &skip_arg,
            "-n",
            &limit_arg,
            "--format=%H%x1f%an <%ae>%x1f%cI%x1f%s%x1f%b%x1e",
        ])
        .output()
        .await?;
    let mut commits = Vec::new();
    for rec in String::from_utf8_lossy(&out.stdout).split('\x1e') {
        let parts: Vec<&str> = rec.trim().split('\x1f').collect();
        if parts.len() >= 4 {
            commits.push(GitCommitSummary {
                oid: parts[0].to_string(),
                author: parts[1].to_string(),
                date: parts[2].to_string(),
                subject: parts[3].to_string(),
                body: parts.get(4).copied().unwrap_or("").to_string(),
            });
        }
    }
    let has_more = offset.saturating_add(commits.len()) < total;
    Ok(GitCommitsPage {
        commits,
        total,
        has_more,
    })
}

pub async fn browse_branches(
    engine: &ClientEngine,
    team_id: TeamId,
    repo_name: &str,
) -> anyhow::Result<Vec<GitBranchInfo>> {
    let (repo_dir, _) = hydrate_local_git_cache(engine, team_id, repo_name).await?;
    local_branches(&repo_dir).await
}

async fn local_branches(repo_dir: &Path) -> anyhow::Result<Vec<GitBranchInfo>> {
    let head_ref = Command::new("git")
        .arg("--git-dir")
        .arg(&repo_dir)
        .args(["symbolic-ref", "HEAD"])
        .output()
        .await
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();

    let out = Command::new("git")
        .arg("--git-dir")
        .arg(&repo_dir)
        .args([
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname:short)%09%(refname)%09%(objectname)%09%(subject)%09%(committerdate:iso-strict)",
            "refs/heads/",
        ])
        .output()
        .await?;

    let mut branches = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() >= 3 {
            branches.push(GitBranchInfo {
                name: parts[0].to_string(),
                ref_name: parts[1].to_string(),
                oid: parts[2].to_string(),
                is_head: parts[1] == head_ref,
                last_subject: parts.get(3).copied().unwrap_or("").to_string(),
                last_date: parts.get(4).copied().unwrap_or("").to_string(),
            });
        }
    }
    Ok(branches)
}

pub async fn create_git_branch(
    engine: &ClientEngine,
    team_id: TeamId,
    repo_name: &str,
    new_branch: &str,
    from_ref: &str,
) -> anyhow::Result<String> {
    let clean_branch = new_branch.trim().trim_start_matches("refs/heads/");
    if clean_branch.is_empty() || clean_branch.contains("..") || clean_branch.contains(' ') {
        anyhow::bail!("invalid branch name: {new_branch}");
    }
    let _guard = engine.git_writer.lock().await;
    let (repo_dir, _) = hydrate_locked(engine, team_id, repo_name).await?;
    let base_resolved = resolve_git_ref(&repo_dir, from_ref).await;
    let oid_out = Command::new("git")
        .arg("--git-dir")
        .arg(&repo_dir)
        .args(["rev-parse", "--verify", &base_resolved])
        .output()
        .await?;
    if !oid_out.status.success() {
        anyhow::bail!("source ref not found: {from_ref}");
    }
    let oid = String::from_utf8_lossy(&oid_out.stdout).trim().to_string();
    let full_ref = format!("refs/heads/{clean_branch}");
    begin_git_write(engine,team_id,repo_name)?;
    let upd = Command::new("git")
        .arg("--git-dir")
        .arg(&repo_dir)
        .args(["update-ref", &full_ref, &oid])
        .output()
        .await?;
    if !upd.status.success() {
        anyhow::bail!(
            "failed to create branch: {}",
            String::from_utf8_lossy(&upd.stderr)
        );
    }
    sync_local_git_cache_to_server(engine, team_id, repo_name, &repo_dir).await?;
    Ok(oid)
}

pub async fn compare_git_branches(
    engine: &ClientEngine,
    team_id: TeamId,
    repo_name: &str,
    base_branch: &str,
    head_branch: &str,
) -> anyhow::Result<GitCompareSummary> {
    let (repo_dir, _) = hydrate_local_git_cache(engine, team_id, repo_name).await?;
    let base_ref = format!(
        "refs/heads/{}",
        base_branch.trim_start_matches("refs/heads/")
    );
    let head_ref = format!(
        "refs/heads/{}",
        head_branch.trim_start_matches("refs/heads/")
    );

    let range = format!("{base_ref}..{head_ref}");
    let log_out = Command::new("git")
        .arg("--git-dir")
        .arg(&repo_dir)
        .args([
            "log",
            &range,
            "-n",
            "50",
            "--format=%H%x1f%an <%ae>%x1f%cI%x1f%s%x1f%b%x1e",
        ])
        .output()
        .await?;
    let mut commits_ahead = Vec::new();
    for rec in String::from_utf8_lossy(&log_out.stdout).split('\x1e') {
        let parts: Vec<&str> = rec.trim().split('\x1f').collect();
        if parts.len() >= 4 {
            commits_ahead.push(GitCommitSummary {
                oid: parts[0].to_string(),
                author: parts[1].to_string(),
                date: parts[2].to_string(),
                subject: parts[3].to_string(),
                body: parts.get(4).copied().unwrap_or("").to_string(),
            });
        }
    }

    let diff_out = Command::new("git")
        .arg("--git-dir")
        .arg(&repo_dir)
        .args([
            "diff",
            "--stat",
            "--patch",
            &format!("{base_ref}...{head_ref}"),
        ])
        .output()
        .await?;

    Ok(GitCompareSummary {
        base_branch: base_branch.to_string(),
        head_branch: head_branch.to_string(),
        commits_ahead,
        diff: String::from_utf8_lossy(&diff_out.stdout).into_owned(),
    })
}

pub async fn merge_git_branches(
    engine: &ClientEngine,
    team_id: TeamId,
    repo_name: &str,
    source_branch: &str,
    target_branch: &str,
    pr_key: &str,
    pr_title: &str,
) -> anyhow::Result<String> {
    let _guard = engine.git_writer.lock().await;
    let (repo_dir, _) = hydrate_locked(engine, team_id, repo_name).await?;
    let src_ref = format!(
        "refs/heads/{}",
        source_branch.trim_start_matches("refs/heads/")
    );
    let dst_ref = format!(
        "refs/heads/{}",
        target_branch.trim_start_matches("refs/heads/")
    );

    let src_oid = String::from_utf8_lossy(
        &Command::new("git")
            .arg("--git-dir")
            .arg(&repo_dir)
            .args(["rev-parse", "--verify", &src_ref])
            .output()
            .await?
            .stdout,
    )
    .trim()
    .to_string();
    let dst_oid = String::from_utf8_lossy(
        &Command::new("git")
            .arg("--git-dir")
            .arg(&repo_dir)
            .args(["rev-parse", "--verify", &dst_ref])
            .output()
            .await?
            .stdout,
    )
    .trim()
    .to_string();
    if src_oid.is_empty() || dst_oid.is_empty() {
        anyhow::bail!("source or target branch not found");
    }

    // Use `git merge-tree --write-tree` (works on bare repos without checkout!)
    let mt = Command::new("git")
        .arg("--git-dir")
        .arg(&repo_dir)
        .args(["merge-tree", "--write-tree", &dst_oid, &src_oid])
        .output()
        .await?;
    if !mt.status.success() {
        anyhow::bail!(
            "merge conflict between {} and {}:\n{}",
            source_branch,
            target_branch,
            String::from_utf8_lossy(&mt.stdout)
        );
    }
    let tree_oid = String::from_utf8_lossy(&mt.stdout)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();

    let anon_email = format!("{}@encollab.invalid", &engine.user_id().encode()[..14]);
    let msg = format!("Merge #{pr_key} ({source_branch} -> {target_branch}): {pr_title}");
    let ct = Command::new("git")
        .arg("--git-dir")
        .arg(&repo_dir)
        .env("GIT_AUTHOR_NAME", "anon")
        .env("GIT_AUTHOR_EMAIL", &anon_email)
        .env("GIT_COMMITTER_NAME", "anon")
        .env("GIT_COMMITTER_EMAIL", &anon_email)
        .args([
            "commit-tree",
            &tree_oid,
            "-p",
            &dst_oid,
            "-p",
            &src_oid,
            "-m",
            &msg,
        ])
        .output()
        .await?;
    if !ct.status.success() {
        anyhow::bail!(
            "commit-tree failed: {}",
            String::from_utf8_lossy(&ct.stderr)
        );
    }
    let merge_oid = String::from_utf8_lossy(&ct.stdout).trim().to_string();

    begin_git_write(engine,team_id,repo_name)?;
    let upd = Command::new("git")
        .arg("--git-dir")
        .arg(&repo_dir)
        .args(["update-ref", &dst_ref, &merge_oid])
        .output()
        .await?;
    if !upd.status.success() {
        anyhow::bail!(
            "update-ref failed: {}",
            String::from_utf8_lossy(&upd.stderr)
        );
    }

    sync_local_git_cache_to_server(engine, team_id, repo_name, &repo_dir).await?;
    Ok(merge_oid)
}

async fn resolve_git_ref(repo_dir: &Path, requested: &str) -> String {
    let ok = Command::new("git")
        .arg("--git-dir")
        .arg(repo_dir)
        .args(["rev-parse", "--verify", requested])
        .output()
        .await
        .map(|o| o.status.success())
        .unwrap_or(false);
    if ok {
        return requested.to_string();
    }
    if let Ok(out) = Command::new("git")
        .arg("--git-dir")
        .arg(repo_dir)
        .args(["for-each-ref", "--format=%(refname)", "refs/heads/"])
        .output()
        .await
    {
        if let Some(first) = String::from_utf8_lossy(&out.stdout)
            .lines()
            .find(|l| !l.trim().is_empty())
        {
            return first.trim().to_string();
        }
    }
    requested.to_string()
}

pub async fn browse_tree(
    engine: &ClientEngine,
    team_id: TeamId,
    repo_name: &str,
    git_ref: &str,
    subpath: Option<&str>,
) -> anyhow::Result<Vec<GitTreeEntry>> {
    let (repo_dir, _) = hydrate_local_git_cache(engine, team_id, repo_name).await?;
    let resolved = resolve_git_ref(&repo_dir, git_ref).await;
    local_tree(&repo_dir, resolved, subpath).await
}

async fn local_tree(repo_dir: &Path, resolved: String, subpath: Option<&str>) -> anyhow::Result<Vec<GitTreeEntry>> {
    let tree_spec = match subpath
        .map(|s| s.trim_matches('/'))
        .filter(|s| !s.is_empty())
    {
        Some(p) => format!("{resolved}:{p}"),
        None => resolved,
    };
    let out = Command::new("git")
        .arg("--git-dir")
        .arg(&repo_dir)
        .args(["ls-tree", &tree_spec])
        .output()
        .await?;
    let mut entries = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if let Some((meta, name)) = line.split_once('\t') {
            let parts: Vec<&str> = meta.split_whitespace().collect();
            if parts.len() == 3 {
                entries.push(GitTreeEntry {
                    mode: parts[0].to_string(),
                    kind: parts[1].to_string(),
                    oid: parts[2].to_string(),
                    name: name.to_string(),
                });
            }
        }
    }
    // Sort directories first, then files alphabetically
    entries.sort_by(|a, b| {
        let a_dir = a.kind != "tree";
        let b_dir = b.kind != "tree";
        a_dir.cmp(&b_dir).then_with(|| a.name.cmp(&b.name))
    });
    Ok(entries)
}

pub async fn browse_blob(
    engine: &ClientEngine,
    team_id: TeamId,
    repo_name: &str,
    git_ref: &str,
    path: &str,
) -> anyhow::Result<String> {
    let (repo_dir, _) = hydrate_local_git_cache(engine, team_id, repo_name).await?;
    let resolved = resolve_git_ref(&repo_dir, git_ref).await;
    local_blob(&repo_dir, resolved, path).await
}

async fn local_blob(repo_dir: &Path, resolved: String, path: &str) -> anyhow::Result<String> {
    Ok(String::from_utf8_lossy(&blob_bytes(repo_dir, resolved, path).await?).into_owned())
}

pub async fn download_blob(engine: &ClientEngine, team: TeamId, repo: &str, oid: String, path: &str) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(matches!(oid.len(), 40 | 64) && oid.bytes().all(|b| b.is_ascii_hexdigit()), "expected full commit ID");
    let (dir, _) = hydrate_local_git_cache(engine, team, repo).await?;
    blob_bytes(&dir, oid, path).await
}

async fn blob_bytes(repo_dir: &Path, resolved: String, path: &str) -> anyhow::Result<Vec<u8>> {
    let clean_path = path.trim_start_matches('/');
    let spec = format!("{resolved}:{clean_path}");
    let out = Command::new("git")
        .arg("--git-dir")
        .arg(&repo_dir)
        .args(["cat-file", "blob", "--", &spec])
        .output()
        .await?;
    if !out.status.success() {
        anyhow::bail!("{}", String::from_utf8_lossy(&out.stderr));
    }
    Ok(out.stdout)
}

pub async fn browse_diff(
    engine: &ClientEngine,
    team_id: TeamId,
    repo_name: &str,
    oid: &str,
) -> anyhow::Result<String> {
    if !oid.chars().all(|c| c.is_ascii_hexdigit()) || oid.len() < 7 {
        anyhow::bail!("invalid commit oid");
    }
    let (repo_dir, _) = hydrate_local_git_cache(engine, team_id, repo_name).await?;
    let out = Command::new("git")
        .arg("--git-dir")
        .arg(&repo_dir)
        .args(["show", "--stat", "--patch", oid])
        .output()
        .await?;
    if !out.status.success() {
        anyhow::bail!("{}", String::from_utf8_lossy(&out.stderr));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

async fn is_git_ancestor(repo_dir: &Path, anc: &str, desc: &str) -> bool {
    Command::new("git")
        .arg("--git-dir")
        .arg(repo_dir)
        .args(["merge-base", "--is-ancestor", anc, desc])
        .output()
        .await
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Find pull requests in `repo_name` that contain commit `oid` (either open PR branch commits
/// or merged PR commits reachable from the PR merge's second parent).
pub async fn find_prs_for_commit(
    engine: &ClientEngine,
    team_id: TeamId,
    repo_name: &str,
    oid: &str,
) -> anyhow::Result<Vec<PullRequestView>> {
    if !oid.chars().all(|c| c.is_ascii_hexdigit()) || oid.len() < 7 {
        anyhow::bail!("invalid commit oid");
    }
    let clean_repo = repo_name.trim_end_matches(".git");
    let prs = engine
        .db
        .list_pull_requests(&SpaceId::Team(team_id), Some(clean_repo))?;
    if prs.is_empty() {
        return Ok(Vec::new());
    }
    let (repo_dir, _) = hydrate_local_git_cache(engine, team_id, clean_repo).await?;
    let mut matched = Vec::new();
    for pr in prs {
        if let Some(merge_oid) = pr.merged_commit_oid.as_deref() {
            if merge_oid.eq_ignore_ascii_case(oid) {
                matched.push(pr);
                continue;
            }
            let p2 = format!("{merge_oid}^2");
            let p1 = format!("{merge_oid}^1");
            if is_git_ancestor(&repo_dir, oid, &p2).await
                && !is_git_ancestor(&repo_dir, oid, &p1).await
            {
                matched.push(pr);
            }
        } else if pr.state == PrState::Open {
            let src_ref = format!(
                "refs/heads/{}",
                pr.source_branch.trim_start_matches("refs/heads/")
            );
            let dst_ref = format!(
                "refs/heads/{}",
                pr.target_branch.trim_start_matches("refs/heads/")
            );
            if is_git_ancestor(&repo_dir, oid, &src_ref).await
                && !is_git_ancestor(&repo_dir, oid, &dst_ref).await
            {
                matched.push(pr);
            }
        }
    }
    Ok(matched)
}

#[derive(Serialize)]
pub struct GitBrowsePage {
    oid: String,
    branches: Vec<GitBranchInfo>,
    tree: Vec<GitTreeEntry>,
    blob: Option<String>,
    readme: Option<String>,
}

/// Refresh refs once per navigation. Use a commit ID for all reads so a
/// concurrent branch movement cannot mix the listing and README.
pub async fn browse_page(
    engine: &ClientEngine, team_id: TeamId, repo: &str, branch: Option<&str>,
    folder: Option<&str>, path: Option<&str>,
) -> anyhow::Result<GitBrowsePage> {
    let (dir, _) = hydrate_local_git_cache(engine, team_id, repo).await?;
    let branches = local_branches(&dir).await?;
    let oid = branches.iter().find(|b| Some(b.name.as_str()) == branch)
        .or_else(|| branches.iter().find(|b| b.is_head))
        .or_else(|| branches.first())
        .map(|b| b.oid.clone()).unwrap_or_else(|| "HEAD".into());
    let mut page = GitBrowsePage { oid: oid.clone(), branches, tree: Vec::new(), blob: None, readme: None };
    if let Some(file) = path {
        page.blob = Some(local_blob(&dir, oid, file).await?);
    } else {
        page.tree = local_tree(&dir, oid.clone(), folder).await?;
        if folder.unwrap_or_default().is_empty() {
            for name in ["README.md", "README.txt"] {
                if let Some(item) = page.tree.iter().find(|e| e.kind == "blob" && e.name.eq_ignore_ascii_case(name)) {
                    page.readme = local_blob(&dir, oid, &item.name).await.ok();
                    break;
                }
            }
        }
    }
    Ok(page)
}
