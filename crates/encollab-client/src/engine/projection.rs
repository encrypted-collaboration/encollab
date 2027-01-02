//! Local browser projections. Read the committed winner of each merge, never
//! serialize raw payloads (file keys and chunk references stay in the engine).
use super::{ClientEngine, EventPayload, SpaceId, UserId};
use encollab_proto::ChannelNotificationMode;
use serde_json::{json, Value};

// Match the stable ID emitted by the mention picker, anywhere in the full
// message. Display names need not be unique. Ignore Markdown code examples.
fn mentions(body: &str, me: UserId) -> bool {
    let target = format!("(user:{})", me.encode());
    let mut fenced = false;
    for line in body.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced { continue; }
        for text in line.split('`').step_by(2) {
            for mention in text.split("@[").skip(1) {
                if let Some((label, rest)) = mention.split_once(']') {
                    if !label.is_empty() && label.chars().take(121).count() <= 120
                        && rest.starts_with(&target) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

impl ClientEngine {
    // Decide before Android dispatch, browser launch and queueing. A muted
    // message still uses the normal space_change path for live rendering.
    pub(super) fn channel_alert(&self, space: SpaceId, channel: &str, body: &str,
        parent: Option<&str>, also_in_channel: bool) -> bool {
        use ChannelNotificationMode::*;
        match self.db.notification_mode(space, channel) {
            Ok(All) => true,
            Ok(Never) => false,
            Ok(Mentions) => mentions(body, self.user_id()),
            Ok(Messages) => also_in_channel || parent.is_none_or(|id|
                mentions(body, self.user_id()) ||
                self.db.is_my_message(space, channel, id, self.user_id()).unwrap_or(false)),
            Err(e) => {
                tracing::warn!("notification setting unavailable: {e}");
                false
            }
        }
    }

    pub(crate) fn push_projection(&self, space: SpaceId, payload: &EventPayload, author: UserId, ms: i64) {
        self.push_projection_with_origin(space, payload, author, ms, None);
    }

    pub(super) fn push_projection_with_origin(
        &self, space: SpaceId, payload: &EventPayload, author: UserId, ms: i64,
        origin: Option<&(String, Option<String>)>,
    ) {
        if let EventPayload::ChannelNotifications { target_space, channel_id, .. } = payload {
            // Use the winning value even when concurrent offline edits replay.
            if let Ok(mode) = self.db.notification_mode(*target_space, channel_id) {
                let data = json!({"type":"channel_notifications", "channel_id":channel_id, "mode":mode});
                self.notify_ui_payload("space_change", &target_space.as_str_id(), Some(data.to_string()));
            }
            return;
        }
        let key = space.as_str_id();
        if matches!(payload, EventPayload::ContactsAccepted { .. }) {
            self.notify_ui("contacts_changed", &key);
            return;
        }
        let mut data = match self.projection(space, payload) {
            Ok(data) => data,
            Err(e) => {
                tracing::warn!("local projection failed: {e}");
                self.notify_ui("event", &key);
                return;
            }
        };
        if let Some((id, expected)) = origin {
            // A concurrent CRDT merge can produce a different document. Let
            // the editor handle that as a genuine update, even on local save.
            if data["type"] == "files" && !id.is_empty()
                && data.get("content").and_then(Value::as_str) == expected.as_deref()
            {
                data["editor_origin"] = json!(id);
            }
        }
        if let Some(feed) = &self.account_feed {
            if matches!(payload, EventPayload::WorkspaceMetaUpdate { .. }) { feed.refresh(); }
            if data["type"] == "calendar" { feed.calendar(&key, &data); }
        }
        let mut kind = "space_change";
        if author != self.user_id() {
            let snippet = match payload {
                EventPayload::ChatMessage { channel_id, body_md, reply_to, .. }
                    if self.channel_alert(space, channel_id, body_md, reply_to.as_deref(), false) =>
                    Some(body_md.chars().take(140).collect::<String>()),
                EventPayload::ChatThreadReply { channel_id, body_md, parent_message_id,
                    also_send_to_channel, .. }
                    if self.channel_alert(space, channel_id, body_md, Some(parent_message_id), *also_send_to_channel) =>
                    Some(body_md.chars().take(140).collect::<String>()),
                EventPayload::ChatReaction { channel_id, emoji, added:true, .. }
                    if data["row"]["author_id"] == self.user_id().encode()
                    && matches!(self.db.notification_mode(space, channel_id), Ok(ChannelNotificationMode::All)) =>
                    Some(format!("Reacted {emoji}")),
                _ => None,
            };
            if let Some(text) = snippet {
                kind = "chat_message";
                data["author_id"] = json!(author.encode());
                data["snippet"] = json!(text);
                data["timestamp_ms"] = json!(ms);
                data["parent_message_id"] = data["row"]["reply_to"].clone();
                data["is_ephemeral"] = json!(false);
            }
        }
        self.notify_ui_payload(kind, &key, Some(data.to_string()));
    }

    fn projection(&self, space: SpaceId, payload: &EventPayload) -> anyhow::Result<Value> {
        use EventPayload::*;
        let db = &self.db;
        let key = space.as_str_id();
        Ok(match payload {
            ChatMessage { channel_id, message_id, .. } |
            ChatThreadReply { channel_id, message_id, .. } |
            ChatMessageEdit { channel_id, message_id, .. } |
            ChatMessageDelete { channel_id, message_id } |
            ChatReaction { channel_id, message_id, .. } |
            ChannelPin { channel_id, message_id, .. } => {
                let row = db.channel_rows(&space, channel_id, 1, Some(message_id))?.pop();
                json!({"type":"message","channel_id":channel_id,"message_id":message_id,"row":row})
            }
            ChannelCreate { .. } => json!({"type":"channels","rows":db.list_channels(&space)?}),
            WorkspaceMetaUpdate { .. } => json!({"type":"workspace","row":db.get_workspace(&space)?}),
            CalendarEventUpsert { event_id, .. } | CalendarEventDelete { event_id } |
            CalendarRsvp { event_id, .. } => json!({"type":"calendar","id":event_id,
                "row":db.calendar_rows(&[], Some(&key), Some(event_id))?.pop()}),
            FileUpsert { path, version_id, .. } => json!({"type":"files","path":path,
                "rows":db.file_rows(&space, Some(path), Some(version_id))?}),
            FileDelete { path } => json!({"type":"files","path":path,"rows":[]}),
            LiveDocCrdtUpdate { doc_path, .. } => json!({"type":"files","path":doc_path,
                "rows":db.file_rows(&space, Some(doc_path), None)?,
                "content":db.get_live_doc(&space, doc_path)?.map(|(_,text)| text)}),
            GitRepoCreate { repo_name, .. } => json!({"type":"repo",
                "row":db.list_git_repos(&space)?.into_iter().find(|r| &r.repo_name == repo_name)}),
            GitRefMetadata { referenced_issues, .. } => {
                let mut links = Vec::new();
                for k in referenced_issues {
                    links.push((k, db.list_git_links_for_issue(&space, k)?));
                }
                json!({"type":"git_links","links":links})
            }
            PullRequestCreate { pr_id, .. } | PullRequestSetState { pr_id, .. } |
            PullRequestReview { pr_id, .. } => json!({"type":"pr",
                "row":db.get_pull_request(&space, pr_id)?,"reviews":db.list_pr_reviews(&space, pr_id)?}),
            IssueCreate { issue_id, .. } | IssueSetField { issue_id, .. } |
            IssueTagOp { issue_id, .. } | IssueCustomFieldSet { issue_id, .. } |
            IssueDescriptionCrdt { issue_id, .. } | IssueComment { issue_id, .. } => json!({"type":"issue","id":issue_id,
                "row":db.get_issue(&space, issue_id)?,"comments":db.list_issue_comments(&space, issue_id)?,
                "activity":db.get_issue_activity(&space, issue_id)?}),
            IssueDelete { issue_id } => json!({"type":"issue","id":issue_id,
                "key":db.issue_key(space,issue_id)?,"row":db.get_issue(&space,issue_id)?}),
            IssueViewUpsert { .. } | IssueViewDelete { .. } => json!({
                "type":"issue_views","rows":db.list_issue_views(&space)?
            }),
            IssueLinkUpsert { source_issue_id, target, .. } => {
                let mut changes = vec![(source_issue_id, db.list_issue_links(&space,source_issue_id)?)];
                if let encollab_proto::IssueLinkTarget::Issue { issue_id } = target {
                    changes.push((issue_id, db.list_issue_links(&space,issue_id)?));
                }
                json!({"type":"links","changes":changes})
            }
            IssueLinkRemove { link_id } => json!({"type":"unlink","id":link_id}),
            Erased | ContactsAccepted { .. } | ChannelNotifications { .. } => unreachable!(),
        })
    }
}
