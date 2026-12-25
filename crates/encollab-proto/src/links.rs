use encollab_crypto::TeamId;
use serde::{Deserialize, Serialize};

/// Canonical universal link target parsed from `#/<team_id>/...` or `#/me/...`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UniversalLink {
    TeamFolder {
        team_id: TeamId,
        path: String,
    },
    TeamIssue {
        team_id: TeamId,
        issue_key: String,
    },
    TeamChat {
        team_id: TeamId,
        channel_id: String,
        message_id: Option<String>,
    },
    TeamCalendar {
        team_id: TeamId,
        event_id: String,
    },
    TeamGit {
        team_id: TeamId,
        repo: String,
        subpath: Option<String>,
    },
    TeamPr {
        team_id: TeamId,
        pr_key: String,
    },
    PersonalFolder {
        path: String,
    },
    PersonalCalendar {
        event_id: String,
    },
}

impl UniversalLink {
    pub fn format_href(&self) -> String {
        match self {
            UniversalLink::TeamFolder { team_id, path } => {
                format!("#/{}/folder/{}", team_id, urlencoding::encode(path))
            }
            UniversalLink::TeamIssue { team_id, issue_key } => {
                format!("#/{}/issue/{}", team_id, issue_key)
            }
            UniversalLink::TeamChat {
                team_id,
                channel_id,
                message_id,
            } => match message_id {
                Some(mid) => format!("#/{}/chat/{}/{}", team_id, channel_id, mid),
                None => format!("#/{}/chat/{}", team_id, channel_id),
            },
            UniversalLink::TeamCalendar { team_id, event_id } => {
                format!("#/{}/calendar/{}", team_id, event_id)
            }
            UniversalLink::TeamGit {
                team_id,
                repo,
                subpath,
            } => match subpath {
                Some(sp) => format!("#/{}/git/{}/{}", team_id, repo, sp),
                None => format!("#/{}/git/{}", team_id, repo),
            },
            UniversalLink::TeamPr { team_id, pr_key } => {
                format!("#/{}/pr/{}", team_id, pr_key)
            }
            UniversalLink::PersonalFolder { path } => {
                format!("#/me/folder/{}", urlencoding::encode(path))
            }
            UniversalLink::PersonalCalendar { event_id } => {
                format!("#/me/calendar/{}", event_id)
            }
        }
    }

    pub fn parse(input: &str) -> Option<Self> {
        let rest = input.strip_prefix("#/")?;
        let mut parts = rest.splitn(3, '/');
        let scope = parts.next()?;
        let kind = parts.next()?;
        let tail = parts.next()?;

        if scope == "me" {
            return match kind {
                "folder" => Some(UniversalLink::PersonalFolder {
                    path: urlencoding::decode(tail).ok()?.into_owned(),
                }),
                "calendar" => Some(UniversalLink::PersonalCalendar {
                    event_id: tail.to_string(),
                }),
                _ => None,
            };
        }

        let team_id = TeamId::decode(scope).ok()?;
        match kind {
            "folder" => Some(UniversalLink::TeamFolder {
                team_id,
                path: urlencoding::decode(tail).ok()?.into_owned(),
            }),
            "issue" => Some(UniversalLink::TeamIssue {
                team_id,
                issue_key: tail.to_string(),
            }),
            "chat" => {
                let mut cp = tail.splitn(2, '/');
                let channel_id = cp.next()?.to_string();
                let message_id = cp.next().map(|s| s.to_string());
                Some(UniversalLink::TeamChat {
                    team_id,
                    channel_id,
                    message_id,
                })
            }
            "calendar" => Some(UniversalLink::TeamCalendar {
                team_id,
                event_id: tail.to_string(),
            }),
            "git" => {
                let mut gp = tail.splitn(2, '/');
                let repo = gp.next()?.to_string();
                let subpath = gp.next().map(|s| s.to_string());
                Some(UniversalLink::TeamGit {
                    team_id,
                    repo,
                    subpath,
                })
            }
            "pr" => Some(UniversalLink::TeamPr {
                team_id,
                pr_key: tail.to_string(),
            }),
            _ => None,
        }
    }
}

/// Extract issue keys (e.g. `ENG-123` or `#/<team>/issue/ENG-123`) referenced in a commit message or text.
pub fn extract_issue_keys(text: &str) -> Vec<String> {
    let mut keys = Vec::new();
    for token in
        text.split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '#' && c != '/')
    {
        if let Some(UniversalLink::TeamIssue { issue_key, .. }) = UniversalLink::parse(token) {
            if !keys.contains(&issue_key) {
                keys.push(issue_key);
            }
            continue;
        }
        let clean = token.strip_prefix('#').unwrap_or(token);
        if let Some((prefix, num)) = clean.split_once('-') {
            if (2..=10).contains(&prefix.len())
                && prefix.chars().all(|c| c.is_ascii_uppercase())
                && !num.is_empty()
                && num.chars().all(|c| c.is_ascii_digit())
            {
                let key = clean.to_string();
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
        }
    }
    keys
}

/// Extract issue keys targeted by closing directives like `fix ENG-2`, `fixes #ENG-2`,
/// or `closes eng-2` (case-insensitive). Returned keys are uppercased (`ENG-2`).
pub fn extract_closing_issue_keys(text: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let raw_words: Vec<&str> = text.split_whitespace().collect();
    for i in 0..raw_words.len() {
        let w = raw_words[i]
            .trim_matches(|c: char| !c.is_ascii_alphanumeric())
            .to_ascii_lowercase();
        if matches!(
            w.as_str(),
            "fix"
                | "fixes"
                | "fixed"
                | "close"
                | "closes"
                | "closed"
                | "resolve"
                | "resolves"
                | "resolved"
        ) {
            if let Some(next_raw) = raw_words.get(i + 1) {
                let tok = next_raw.trim_matches(|c: char| {
                    !c.is_ascii_alphanumeric() && c != '-' && c != '#' && c != '/'
                });
                if let Some(UniversalLink::TeamIssue { issue_key, .. }) = UniversalLink::parse(tok)
                {
                    let up = issue_key.to_ascii_uppercase();
                    if !keys.contains(&up) {
                        keys.push(up);
                    }
                    continue;
                }
                let clean = tok.strip_prefix('#').unwrap_or(tok);
                if let Some((prefix, num)) = clean.split_once('-') {
                    if (2..=10).contains(&prefix.len())
                        && prefix.chars().all(|c| c.is_ascii_alphabetic())
                        && !num.is_empty()
                        && num.chars().all(|c| c.is_ascii_digit())
                    {
                        let up = format!("{}-{}", prefix.to_ascii_uppercase(), num);
                        if !keys.contains(&up) {
                            keys.push(up);
                        }
                    }
                }
            }
        }
    }
    keys
}
