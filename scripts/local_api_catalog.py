"""Human-written notes for the generated local client HTTP API docs.

Keys are route paths exactly as they appear in web_ui.rs. Methods must match
the `.route(...)` definition. scripts/generate_local_api_docs.py fails if this
catalog and the source routes disagree.
"""

INTRO = """
The unlocked `encollab-client` daemon serves the browser Web UI and a local HTTP
API on the bind address (default `127.0.0.1:8080`). Local tools should talk only
to this daemon. The remote `encollab-server` stores ciphertext and is not a
plaintext collaboration API.

This document describes the unlocked local API used by the Web UI: `/api/*`,
`/api/ws`, and `/git/*`. It is generated from the route definitions so the
index stays aligned with the code.

Paths below are relative to an account. The original account uses the root.
Additional accounts prefix every setup, API, WebSocket and Git path with
`/a/<local-id>`, where the local ID is the 32 hex digits in that account's URL.
Use that account's own token and prefix together. The browser's `/_accounts`
directory, query and notification endpoints are for the trusted local UI.

Space IDs are Bech32m strings: personal spaces use the `u1...` user id from
`GET /api/me`; team spaces use `t1...`. The Web UI hash alias `me` is not an
API space id.

JSON request bodies use `Content-Type: application/json`. File upload sends the
raw file body with metadata in headers.

Do not give a model, script log, or remote tool the keystore, passphrase,
paper key, `autounlock.key`, device private keys, or the local API token.
If a tool reads `GET /api/me`, strip `git_token` before any further use.
"""

AUTH_SECTION = """
While the managed UI is unlocked, `/api/*` and `/git/*` require the local API
token (`local_auth_middleware` in `crates/encollab-client/src/web_ui.rs`).
Unauthenticated calls return `401 Local session auth required`. Git paths also
return `WWW-Authenticate: Basic realm="encollab-git"`.

Any one of these credentials is accepted:

1. Cookie `encollab_session=<token>` (`HttpOnly; SameSite=Strict; Path=<account-root>`).
   The Web UI uses this cookie with `fetch(..., { credentials: 'same-origin' })`.
2. `Authorization: Bearer <token>` — preferred for local tools.
3. HTTP Basic, password = token (username is ignored). Git CLI uses this form:
   `http://encollab:<token>@127.0.0.1:8080/git/<team_id>/<repo>.git`.

The token is a random hex string stored in the encrypted keystore as
`local_api_token`. Possession is full local-user authority.

Cookie minting (current behavior, for the browser):

- `POST /setup/unlock`, `/setup/register`, `/setup/recover`, and
  `/setup/pair/complete` set `encollab_session`.
- After unlock, `GET /` also sets `encollab_session` with no prior cookie
  (`dispatch_to_unlocked_or_onboarding` in `managed_ui.rs`).
- The managed directory refreshes path-scoped session cookies for unlocked accounts.
- `POST /setup/lock` clears the selected account's cookie and closes its local socket.

Local tools should use `Authorization: Bearer` rather than scraping `GET /`.
There is no CLI command that prints the token. `GET /api/me` returns it as
`git_token` for the Web UI clone URL; treat that field as a secret and strip
it before logging or handing JSON to a model.

If the client is locked, `/api/*` is not served. Unlock belongs in the browser
UI. This document does not describe how to submit a passphrase, paper key, or
keystore material.
"""

WS_SECTION = """
`GET /api/ws` upgrades to a WebSocket after the same local API auth as other
`/api` routes. The browser opens `ws://<host>/api/ws` with the session cookie.

The socket is a notification bus, not a content stream. The server sends JSON
text frames:

```json
{ "kind": "<kind>", "space_id": "<id>", "payload": {} }
```

`payload` is embedded JSON and is omitted when absent. `direct_offline` invalidates live DM cursors. Kinds emitted in the client:

| kind | Meaning |
|---|---|
| `event` | Space state changed; re-fetch the relevant `/api` resource |
| `chat_message` | Chat notification; `payload` is JSON with message metadata |
| `space_change` | Local update without an alert, including muted messages, ephemeral chat and `{type:"channel_notifications", channel_id, mode}` preference changes |
| `calendar_reminder` | Reminder fired; `payload` is JSON |
| `membership_changed` | Team membership changed |
| `team_revoked` | This user lost access to the team |
| `inbox` | Inbox activity |
| `alert` | Security alert recorded |
| `webrtc_signal` | Call signaling; `payload` is JSON |
| `doc_presence` | Live-doc cursor presence; `payload` is JSON with `from` and `cursor` |

After `kind=event`, callers must re-fetch. Incoming client frames are ignored.
"""

GIT_SECTION = """
The local Git Smart HTTP bridge is served on the same bind address and uses the
same local API token. Native `git` authenticates with HTTP Basic.

| Method | Path | Notes |
|---|---|---|
| `GET` | `/git/{team_id}/{repo}/info/refs?service=git-upload-pack` or `service=git-receive-pack` | Ref advertisement |
| `POST` | `/git/{team_id}/{repo}/git-upload-pack` | Fetch/clone pack |
| `POST` | `/git/{team_id}/{repo}/git-receive-pack` | Push; then encrypts and syncs to the server |

`{repo}` may include a trailing `.git`. `{team_id}` is a `t1...` team id.
Unauthenticated requests return `401` and `WWW-Authenticate: Basic realm="encollab-git"`.

Browse decrypted trees, blobs, diffs, and pull requests through the `/api/spaces/{space_id}/git/...` and `/api/spaces/{space_id}/prs` routes below.
"""

BROWSER_SETUP_NOTES = """
These routes are served by the managed onboarding UI without the local API
token. They exist so a human can register, unlock, lock, recover, or pair a
device in the browser. They accept or return secrets (passphrase, paper key,
pairing blobs). Local tools and models must not call them, and this document
does not describe their request bodies.

`GET /setup/status` reports whether the daemon is unlocked. While a paper key
is pending it can include that phrase for the onboarding page; do not copy it
into tool output.
"""

ROUTE_DOCS = {
    "/api/ws": {
        "methods": ["GET"],
        "group": "Realtime",
        "doc": "WebSocket upgrade. See [`/api/ws`](#apiws).",
    },
    "/api/spaces/{space_id}/git/{repo}/download": {"methods":["GET"],"group":"Git browse and pull requests","doc":"Download original bytes by commit ID (`ref`) and `path`."},
    "/api/direct/profiles": {"methods":["POST"],"group":"Identity and devices","doc":"Submit a JSON array of up to 64 user IDs. Returns verified profile rows addressed to this account."},
    "/api/direct/peers": {"methods":["GET"],"group":"Identity and devices","doc":"Current account conversations as [peer ID, last record ID, last incoming ID], newest first. Offline results list locally cached peers with zero cursors."},
    "/api/direct": {"methods":["GET","POST"],"group":"Identity and devices","doc":"GET by `peer` with optional `after` cursor (32 rows), `attachment` ID or `profile=true`. Use `local=true` for the entire saved conversation including pending rows or `remote=true` for an online page without offline fallback. Pending rows have `pending:true` and a temporary ID at or above 2^52. Never advance a server cursor using temporary IDs. On delivery the `direct_sent` WebSocket payload maps `local` to the confirmed `row` and its `previous` cursor. POST `{peer, profile, text, name, file?, action?, receipt?}` with optional base64 file (8 MiB). Binary uploads use `application/octet-stream` with a four-byte big-endian JSON metadata length, the UTF-8 metadata and raw attachment bytes. Profiles use text for status and name for JPEG data URL. Optional signed actions use `{kind, target}` with kind edit, delete, reply (also), pin (pinned) or react (emoji, added). Storage charged to sender. POST returns the ID or, with `receipt:true`, `{previous,row}` so clients can update immediately and deduplicate the WebSocket echo."},
    "/api/devices/pair/qr": {"methods":["POST"],"group":"Identity and devices","doc":"POST `{op: create}` for a 180-second QR matrix. Poll with `{op: peek, token}`. Compare the SAS before submitting `{op: approve, token, request}`. Treat token and sealed approval as sensitive."},
    "/api/server-version": {
        "methods": ["GET"],
        "group": "Identity and devices",
        "doc": "Returns the active account server's version as a JSON string, or null if unavailable. The version in `/api/me` identifies the local client.",
    },
    "/api/storage/history": {
        "methods":["POST"],"group":"Identity and devices",
        "doc":"Personal owner or team admin only. Preview with `{space, days, history}` using 1–36500 days. Include `history: true` to erase deleted event bodies and old snapshots as well as obsolete file chunks. Check the counts and logical byte estimates, then repeat with `confirmation` set to the returned token to apply permanently. Changes require a fresh preview.",
    },
    "/api/storage": {
        "methods":["GET","POST"],"group":"Identity and devices",
        "doc":"GET local account sizes, pending work, settings and space items. POST `{op: settings, cache_mib, dm_days}`, `{op: compact}`, `{op: clear_downloads}`, or `{op, space, kind, name}` for pin/unpin (file or git) and clear/rebuild (git). Zero means no unpinned downloads or indefinite DM retention. Pending pushes block Git eviction. Returns 204.",
    },
    "/api/admin/storage": {
        "methods":["POST"],"group":"Owner admin",
        "doc":"Owner only. POST `{op: report}`, `{op: quota, space, bytes}`, `{op: policy, grace_days, warn_bytes}`, `{op: preview}` or `{op: collect}`. Zero disables quotas or warnings. Collection rechecks eligible Git packs and removes them permanently.",
    },
    "/api/me": {
        "methods": ["GET"],
        "group": "Identity and devices",
        "doc": """
Returns `{ user_id, device_id, display_name, server_role, git_token, version }`.

**Warning:** `git_token` is the local API token. It is the same secret as the
session cookie and Git password. Strip `git_token` before logging this JSON or
passing it to a model. Local tools should already possess the token through a
user-controlled channel, not by scraping this field.
""",
    },
    "/api/devices": {
        "methods": ["GET"],
        "group": "Identity and devices",
        "doc": "Returns current device id, PUK generation, active/revoked device ids, Merkle root, `autounlock_enabled`, and `passphrase_required`.",
    },
    "/api/devices/pair/approve": {
        "methods": ["POST"],
        "group": "Identity and devices",
        "doc": "Body `{ request_b64 }`. Returns `{ sas_code, approval_b64 }`. Pairing ceremony; keep approval blobs off model context.",
    },
    "/api/devices/{device_id}/revoke": {
        "methods": ["POST"],
        "group": "Identity and devices",
        "doc": "Revokes another device and rotates the PUK. Returns `{ new_puk_gen }`.",
    },
    "/api/security/autounlock": {
        "methods": ["POST"],
        "group": "Identity and devices",
        "doc": "Body `{ enabled: bool }`. Enables or disables endpoint auto-unlock. `204` on success.",
    },
    "/api/teams": {
        "methods": ["GET", "POST"],
        "group": "Teams, contacts, and sync",
        "doc": """
`GET` lists `{ team_id, role, current_epoch, name }` from the local cache immediately, then refreshes membership and syncs newly joined teams in the background.

`POST` body `{ name, description, issue_prefix }` creates a team. Returns `{ team_id }`.
""",
    },
    "/api/teams/{team_id}/members": {
        "methods": ["GET"],
        "group": "Teams, contacts, and sync",
        "doc": "Returns `{ current_epoch, members: [{ user_id, role }] }` from the local cache when available, then refreshes the team SigChain in the background. `role` is `view_only`, `write`, or `admin`.",
    },
    "/api/spaces/{space_id}/members": {
        "methods": ["GET"],
        "group": "Teams, contacts, and sync",
        "doc": "Returns `[{ user_id, display_name, role }]`. Personal spaces return the local user as `owner`. Team spaces return cached members immediately when available and refresh in the background.",
    },
    "/api/spaces/{space_id}/workspace": {
        "methods": ["GET", "POST"],
        "group": "Teams, contacts, and sync",
        "doc": """
`GET` returns workspace metadata or `null`: `{ space_id, name, description, issue_prefix, kanban_columns, issue_fields }`.

`POST` body `{ name, description, issue_prefix, kanban_columns, issue_fields }` updates team workspace metadata. Omit the optional string array `issue_fields` to preserve existing field names. An empty array clears the creation template. `204`.
""",
    },
    "/api/teams/{team_id}/members/add": {
        "methods": ["POST"],
        "group": "Teams, contacts, and sync",
        "doc": "Body `{ user_id, role }` with `role` `view_only` | `write` | `admin`. `204`.",
    },
    "/api/teams/{team_id}/members/role": {
        "methods": ["POST"],
        "group": "Teams, contacts, and sync",
        "doc": "Body `{ user_id, role }`. `204`.",
    },
    "/api/teams/{team_id}/members/remove": {
        "methods": ["POST"],
        "group": "Teams, contacts, and sync",
        "doc": "Body `{ user_id }`. Rotates the team key. Returns `{ new_epoch }`.",
    },
    "/api/contacts": {
        "methods": ["GET"],
        "group": "Teams, contacts, and sync",
        "doc": "Returns `[{ user_id, display_name, accepted, note, updated_at_ms }]`.",
    },
    "/api/contacts/request": {
        "methods": ["POST"],
        "group": "Teams, contacts, and sync",
        "doc": "Body `{ target_user_id, note }`. `204`.",
    },
    "/api/contacts/accept": {
        "methods": ["POST"],
        "group": "Teams, contacts, and sync",
        "doc": "Body `{ target_user_id, display_name }`. `204`.",
    },
    "/api/contacts/ignore": {
        "methods": ["POST"],
        "group": "Teams, contacts, and sync",
        "doc": "Body `{ target_user_id }`. Dismisses a pending incoming contact request without accepting it. `204`.",
    },
    "/api/contacts/delete": {
        "methods": ["POST"],
        "group": "Teams, contacts, and sync",
        "doc": "Body `{ target_user_id }`. Removes a pending contact request. `204`.",
    },
    "/api/inbox/pull": {
        "methods": ["POST"],
        "group": "Teams, contacts, and sync",
        "doc": "Pulls and applies inbox messages. Returns the number of messages processed.",
    },
    "/api/alerts": {
        "methods": ["GET"],
        "group": "Teams, contacts, and sync",
        "doc": "Returns local security alerts.",
    },
    "/api/clearalerts": {
        "methods": ["POST"],
        "group": "Teams, contacts, and sync",
        "doc": "Clears local security alerts. `204` on success.",
    },
    "/api/sync/{space_id}": {
        "methods": ["POST"],
        "group": "Teams, contacts, and sync",
        "doc": "Fetches and applies remote events for the space. Returns `{ applied, rejected }`.",
    },
    "/api/spaces/{space_id}/snapshot": {
        "methods": ["POST"],
        "group": "Teams, contacts, and sync",
        "doc": "Uploads a signed encrypted snapshot. Returns `{ up_to_seq }`.",
    },
    "/api/spaces/{space_id}/channels": {
        "methods": ["GET", "POST"],
        "group": "Chat, ephemeral rooms, and calls",
        "doc": """
`GET` lists `{ space_id, channel_id, name, topic, notification_mode }`, including the default general channel.

`POST` body `{ channel_id, name, topic }`. `204`.
""",
    },
    "/api/spaces/{space_id}/channel_notifications": {
        "methods": ["POST"],
        "group": "Chat, ephemeral rooms, and calls",
        "doc": """
Send `{ channel_id, mode }` to save a private preference across linked devices. Returns the effective mode.
`all` (default) includes all messages, threads and reactions to your messages. `messages` includes channel posts, replies to your messages and mentions in threads. `mentions` only alerts on a structured @mention of your user ID. `never` silences the channel. All modes keep messages visible.
""",
    },
    "/api/spaces/{space_id}/messages": {
        "methods": ["GET", "POST"],
        "group": "Chat, ephemeral rooms, and calls",
        "doc": """
`GET ?channel=` (default `general`) returns the last 200 messages for that channel.

`POST` body `{ channel_id, body_md, reply_to?, also_send_to_channel?, calendar_invite? }`. Returns `{ message_id }`.
""",
    },
    "/api/spaces/{space_id}/messages/search": {
        "methods": ["GET"],
        "group": "Chat, ephemeral rooms, and calls",
        "doc": "Query `q`. Full-text search, up to 100 hits.",
    },
    "/api/spaces/{space_id}/messages/pinned": {
        "methods": ["GET"],
        "group": "Chat, ephemeral rooms, and calls",
        "doc": "Query `channel` (default `general`).",
    },
    "/api/spaces/{space_id}/messages/{message_id}": {
        "methods": ["DELETE"],
        "group": "Chat, ephemeral rooms, and calls",
        "doc": "Query `channel` (default `general`). `204`.",
    },
    "/api/spaces/{space_id}/messages/{message_id}/edit": {
        "methods": ["POST"],
        "group": "Chat, ephemeral rooms, and calls",
        "doc": "Body `{ channel_id, body_md }`. `204`.",
    },
    "/api/spaces/{space_id}/messages/{message_id}/react": {
        "methods": ["POST"],
        "group": "Chat, ephemeral rooms, and calls",
        "doc": "Body `{ channel_id, emoji, added }`. `204`.",
    },
    "/api/spaces/{space_id}/messages/{message_id}/pin": {
        "methods": ["POST"],
        "group": "Chat, ephemeral rooms, and calls",
        "doc": "Body `{ channel_id, pinned }`. `204`.",
    },
    "/api/spaces/{space_id}/ephemeral": {
        "methods": ["GET", "POST", "DELETE"],
        "group": "Chat, ephemeral rooms, and calls",
        "doc": """
Team spaces only. Query `room` (default `general`) for `GET` and `DELETE`.

`GET` joins the RAM-only room and returns recent ephemeral messages.
`POST` body `{ room, body }`. `204`.
`DELETE` wipes the local RAM room. `204`.
""",
    },
    "/api/spaces/{space_id}/call/key": {
        "methods": ["GET"],
        "group": "Chat, ephemeral rooms, and calls",
        "doc": """
Query `room` (default `general`). Returns `{ epoch, room, sframe_key_b64 }`.

`sframe_key_b64` is derived call media key material. Chat or docs tools should not request this route.
""",
    },
    "/api/spaces/{space_id}/call/signal": {
        "methods": ["POST"],
        "group": "Chat, ephemeral rooms, and calls",
        "doc": "Body `{ room, signal }` where `signal` is a JSON WebRTC payload. `204`.",
    },
    "/api/spaces/{space_id}/issues": {
        "methods": ["GET", "POST"],
        "group": "Issues",
        "doc": """
`GET` lists issues. Optional query filters: `q`, `status`, `priority`, `assignee_id`, `reporter_id`, `tag`, `from_ms`, `to_ms`, `date_field` (`created` or `updated`).

`POST` body `{ title, status, priority, assignee_id?, description_md, tags, custom_fields }` where `custom_fields` is `[[key, value], ...]`. The reserved key `encollab.due_at_ms` holds the deadline as a decimal Unix millisecond string. Clear it via the custom field endpoint with a null value. Returns `{ issue_id, issue_key }`.
""",
    },
    "/api/spaces/{space_id}/issues/bulk": {
        "methods": ["POST"],
        "group": "Issues",
        "doc": """
Body `{ issue_ids, action, ... }` with `action` one of `set_status` (`status`), `set_priority` (`priority`), `set_assignee` (`assignee_id`), `add_tag` / `remove_tag` (`tag`), or `delete`. Returns `{ updated }`.
""",
    },
    "/api/spaces/{space_id}/issues/{issue_id}": {
        "methods": ["GET", "DELETE"],
        "group": "Issues",
        "doc": "`GET` accepts an issue id or issue key and returns `{ issue, comments, activity, git_links, links, referencing_prs }`. `DELETE` returns `204`.",
    },
    "/api/spaces/{space_id}/issues/{issue_id}/field": {
        "methods": ["POST"],
        "group": "Issues",
        "doc": "Body is an `IssueScalarField`: `{ \"field\": \"title\"|\"status\"|\"priority\"|\"assignee\", \"value\": ... }`. Assignee value may be a user id or `null`. `204`.",
    },
    "/api/spaces/{space_id}/issues/{issue_id}/tag": {
        "methods": ["POST"],
        "group": "Issues",
        "doc": "Body `{ tag, added }`. `204`.",
    },
    "/api/spaces/{space_id}/issues/{issue_id}/custom_field": {
        "methods": ["POST"],
        "group": "Issues",
        "doc": "Body `{ key, value }`. `value: null` clears the field. `204`.",
    },
    "/api/spaces/{space_id}/issues/{issue_id}/comment": {
        "methods": ["POST"],
        "group": "Issues",
        "doc": "Body `{ body_md }`. `204`.",
    },
    "/api/spaces/{space_id}/issues/{issue_id}/description": {
        "methods": ["POST"],
        "group": "Issues",
        "doc": "Body `{ content }` replaces the CRDT description. `204`.",
    },
    "/api/spaces/{space_id}/issues/{issue_id}/links": {
        "methods": ["POST"],
        "group": "Issues",
        "doc": "Body `{ relation, target_kind, target_id, repo_name?, ref_name? }`. `relation`: `parent_of`, `child_of`, `blocks`, `blocked_by`, `references`. `target_kind`: `issue`, `git_commit`, `file`, `calendar_event`. Returns `{ link_id }`.",
    },
    "/api/spaces/{space_id}/issue-views": {
        "methods": ["GET", "POST"],
        "group": "Issues",
        "doc": """
Team spaces only. `GET` lists shared issue filter views as `[{ view_id, name, filter, list, author_id }]`. Personal spaces return `[]`.

`POST` body `{ view_id?, name, filter, list }` saves or replaces a team view. Omit `view_id` to create a view, or to replace the existing team view with the same name. Returns `{ view_id }`. Individual saved views stay in the browser and are not stored here.
""",
    },
    "/api/spaces/{space_id}/issue-views/{view_id}": {
        "methods": ["DELETE"],
        "group": "Issues",
        "doc": "Deletes a team issue filter view. `204`.",
    },
    "/api/spaces/{space_id}/issues/{issue_id}/links/{link_id}": {
        "methods": ["DELETE"],
        "group": "Issues",
        "doc": "Removes a link. `204`.",
    },
    "/api/calendar/merged": {
        "methods": ["GET"],
        "group": "Calendar",
        "doc": "Returns merged personal and team calendar events from local storage immediately, then syncs spaces in the background and pushes UI updates.",
    },
    "/api/spaces/{space_id}/calendar": {
        "methods": ["POST"],
        "group": "Calendar",
        "doc": "Body `{ event_id?, invite_uid?, title, start_ms, end_ms, timezone, rrule?, reminder_minutes?, location, description }`. `reminder_minutes` defaults to 30. Returns `{ event_id }`.",
    },
    "/api/spaces/{space_id}/calendar/{event_id}": {
        "methods": ["DELETE"],
        "group": "Calendar",
        "doc": "Deletes an event. `204`.",
    },
    "/api/calendar/rsvp": {
        "methods": ["POST"],
        "group": "Calendar",
        "doc": "Body `{ invite, status, notify_source }`. `status` is `accepted`, `tentative`, or `declined`. `invite` is the calendar invite object from a chat message. `204`.",
    },
    "/api/spaces/{space_id}/files": {
        "methods": ["GET", "POST", "PUT", "DELETE"],
        "group": "Files and live docs",
        "doc": """
`GET` lists file entries. For edited live documents, `total_size` is the UTF-8 byte count of the latest locally merged text.

`POST` and `PUT` upload a file as a raw request body. Required header `X-Encollab-Path` is the percent-encoded destination path. `Content-Type` is the file MIME type. Optional header `X-Encollab-Parent-Version` is the previous version id. The local client streams the body, encrypts 1 MiB chunks, and returns `{ version_id }`.

`DELETE ?path=` deletes a file. `204`.
""",
    },
    "/api/spaces/{space_id}/live_doc": {
        "methods": ["GET", "POST"],
        "group": "Files and live docs",
        "doc": """
Live docs are `.md`, `.rdoc`, `.sheet`, and `.deck`.

`GET ?path=` returns `{ path, content }`.
`POST` body `{ path, content }` creates the doc. Returns `{ version_id }`.
""",
    },
    "/api/spaces/{space_id}/live_doc/save": {
        "methods": ["POST"],
        "group": "Files and live docs",
        "doc": "Body `{ path, content }`. `204`.",
    },
    "/api/spaces/{space_id}/live_doc/presence": {
        "methods": ["POST", "DELETE"],
        "group": "Files and live docs",
        "doc": """
RAM-only cursor presence for a team live doc. Personal spaces ignore the call.

`POST` body `{ path, cursor? }` joins the encrypted ephemeral presence room for that path and, when `cursor` is present, relays a never-stored cursor update. `cursor.kind` is `md`, `rdoc`, `sheet`, or `deck`. `204`.

`DELETE ?path=` leaves that presence room. `204`.
""",
    },
    "/api/spaces/{space_id}/file_download": {
        "methods": ["GET"],
        "group": "Files and live docs",
        "doc": "Query `path`. Returns the latest locally merged UTF-8 content for edited live documents, otherwise the uploaded bytes, as an attachment with `X-Content-Type-Options: nosniff` and `Content-Security-Policy: sandbox; default-src 'none'`.",
    },
    "/api/spaces/{space_id}/file_raw": {
        "methods": ["GET"],
        "group": "Files and live docs",
        "doc": "Query `path`. Inline preview for PNG/JPEG/WebP/GIF/PDF and MP4/WebM/Ogg/MOV video; other types are forced to `application/octet-stream` attachment. Always sets `nosniff` and `Accept-Ranges: bytes`. Supports a single `Range: bytes=` request. Non-PDF responses use `CSP: sandbox; default-src 'none'`; PDFs use `CSP: frame-ancestors 'self'`.",
    },
    "/api/git/pre-commit-hook": {
        "methods": ["GET"],
        "group": "Git browse and pull requests",
        "doc": "Downloads the PII-guard `pre-commit` hook as `text/x-shellscript`.",
    },
    "/api/refs/all": {
        "methods": ["GET"],
        "group": "Git browse and pull requests",
        "doc": "Returns issue and PR autocomplete refs from local storage: `{ kind, space_id, key, title, status, repo_name? }`. Team membership is read from the local cache.",
    },
    "/api/spaces/{space_id}/git/repos": {
        "methods": ["GET", "POST"],
        "group": "Git browse and pull requests",
        "doc": "`GET` lists repos. `POST` body `{ repo_name, description }` (team spaces). Returns `{ repo_id }`.",
    },
    "/api/spaces/{space_id}/git/{repo}/branches": {
        "methods": ["GET", "POST"],
        "group": "Git browse and pull requests",
        "doc": "`GET` lists branches. `POST` body `{ name, from_ref }` returns `{ oid }`.",
    },
    "/api/spaces/{space_id}/git/{repo}/compare": {
        "methods": ["GET"],
        "group": "Git browse and pull requests",
        "doc": "Query `base` and `head`.",
    },
    "/api/spaces/{space_id}/git/{repo}/commits": {
        "methods": ["GET"],
        "group": "Git browse and pull requests",
        "doc": "Query `ref`, optional `offset` and `limit` (default 20). Without paging params the response is a commit array; with paging it is a page object.",
    },
    "/api/spaces/{space_id}/git/{repo}/browse": {
        "methods": ["GET"],
        "group": "Git browse and pull requests",
        "doc": "Query optional `branch`, `folder` or `blob`. Returns `{ branches, tree, blob, readme }` from one Git refresh. A blob path selects file text instead of a directory. Root listings include README text when available.",
    },
    "/api/spaces/{space_id}/git/{repo}/tree": {
        "methods": ["GET"],
        "group": "Git browse and pull requests",
        "doc": "Query `ref` (default `HEAD`) and optional `path`.",
    },
    "/api/spaces/{space_id}/git/{repo}/blob": {
        "methods": ["GET"],
        "group": "Git browse and pull requests",
        "doc": "Query `path` and optional `ref` (default `HEAD`). Returns blob text.",
    },
    "/api/spaces/{space_id}/git/{repo}/diff": {
        "methods": ["GET"],
        "group": "Git browse and pull requests",
        "doc": "Query `oid`. Returns a unified diff.",
    },
    "/api/spaces/{space_id}/git/{repo}/commit_prs": {
        "methods": ["GET"],
        "group": "Git browse and pull requests",
        "doc": "Query `oid`. Returns pull requests that contain the commit.",
    },
    "/api/spaces/{space_id}/prs": {
        "methods": ["GET", "POST"],
        "group": "Git browse and pull requests",
        "doc": "`GET ?repo=` lists PRs. `POST` body `{ repo_name, title, description_md, source_branch, target_branch }` returns `{ pr_id, pr_key }`.",
    },
    "/api/spaces/{space_id}/prs/{pr_id}": {
        "methods": ["GET"],
        "group": "Git browse and pull requests",
        "doc": "Returns `{ pr, reviews, compare }`.",
    },
    "/api/spaces/{space_id}/prs/{pr_id}/review": {
        "methods": ["POST"],
        "group": "Git browse and pull requests",
        "doc": "Body `{ verdict, body_md }`. `verdict`: `approved`, `changes_requested`, or `commented`. Returns `{ review_id }`.",
    },
    "/api/spaces/{space_id}/prs/{pr_id}/merge": {
        "methods": ["POST"],
        "group": "Git browse and pull requests",
        "doc": "Bare-merges an open PR. Returns `{ merged_commit_oid }`.",
    },
    "/api/spaces/{space_id}/prs/{pr_id}/close": {
        "methods": ["POST"],
        "group": "Git browse and pull requests",
        "doc": "Closes an open PR. `204`.",
    },
    "/api/admin/users": {
        "methods": ["GET"],
        "group": "Owner admin",
        "doc": "Owner-only. Lists server users.",
    },
    "/api/admin/teams": {
        "methods": ["GET"],
        "group": "Owner admin",
        "doc": "Owner-only. Lists server teams.",
    },
    "/api/admin/role": {
        "methods": ["POST"],
        "group": "Owner admin",
        "doc": "Body `{ target_user_id, new_role }` with `new_role` `ordinary`, `super`, or `owner`. `204`.",
    },
    "/api/admin/user/{user_id}": {
        "methods": ["DELETE"],
        "group": "Owner admin",
        "doc": "Deletes a user. `204`.",
    },
    "/api/admin/team/{team_id}": {
        "methods": ["DELETE"],
        "group": "Owner admin",
        "doc": "Deletes a team. `204`.",
    },
    "/api/admin/invites": {
        "methods": ["GET", "POST"],
        "group": "Owner admin",
        "doc": """
`GET` lists invite records (ids, roles, remaining uses, expiry, status — never plaintext codes).

`POST` body `{ target_role, uses?, expires_hours? }`. Owner invites are refused. The response includes plaintext `invite_code`; treat it as a secret and keep it off model context.
""",
    },
    "/api/admin/invites/by-id/{invite_id}": {
        "methods": ["DELETE"],
        "group": "Owner admin",
        "doc": "Permanently deletes the invite record and invalidates any remaining uses. Existing accounts are unaffected. `204`.",
    },
    "/api/admin/invites/bulk/expired": {
        "methods": ["DELETE"],
        "group": "Owner admin",
        "doc": "Permanently deletes invites past their expiration time according to the server clock. Invites without an expiry are retained. `204`.",
    },
    "/api/admin/invites/{invite_id}": {
        "methods": ["DELETE"],
        "group": "Owner admin",
        "doc": "Disables an invite. `204`.",
    },
    "/git/{team_id}/{repo}/info/refs": {
        "methods": ["GET"],
        "group": "Git Smart HTTP",
        "doc": "See [`/git` Smart HTTP](#git-smart-http).",
    },
    "/git/{team_id}/{repo}/git-upload-pack": {
        "methods": ["POST"],
        "group": "Git Smart HTTP",
        "doc": "See [`/git` Smart HTTP](#git-smart-http).",
    },
    "/git/{team_id}/{repo}/git-receive-pack": {
        "methods": ["POST"],
        "group": "Git Smart HTTP",
        "doc": "See [`/git` Smart HTTP](#git-smart-http).",
    },
}
