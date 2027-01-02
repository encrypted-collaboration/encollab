# encollab

**encollab** is a self-hosted, zero-knowledge, post-quantum hybrid end-to-end encrypted (E2EE) collaboration platform packaged as **two standalone Rust binaries**:

- **`encollab-server`** — Untrusted zero-knowledge event/blob store, RFC 9497 OPRF invite verifier, real-time WebSocket relay, and append-only Merkle transparency log.
- **`encollab-client`** — Local E2EE daemon, SQLite materialized projection + `yrs` CRDT engine, browser Web UI, and local Git Smart HTTP bridge.

---

See [reproducible release builds](REPRODUCIBLE.md) to rebuild and compare the desktop archives and unsigned Android APKs.

## Running with Docker

Use the official images, server:

```bash
# 1. Prepare server by generating an owner invite code
docker run -v encollab_server:/data encollab/server admin invite-create --role owner
# 2. Run server
docker run -p 8443:8443/tcp -p 8443:8443/udp -v encollab_server:/data encollab/server
```

And client:

```bash
docker run -p 8080:8080 -v encollab_client:/data encollab/client
```

## Binary Release Deployment

Download only the **client** or **server** archive for your platform from the **GitHub Releases** page, or from the matching `encollab-client` / `encollab-server` workflow artifact. Verify downloads with `SHA256SUMS.txt`, `SHA256SUMS-client.txt`, or `SHA256SUMS-server.txt` if desired.

### Server — Linux x64 (systemd)

```bash
tar -xzf encollab-server-<tag>-x86_64-linux-musl.tar.gz
sudo ./install-server.sh --dns-names your.server.example,localhost --bind [::]:8443
# Dual-stack on HTTPS port 443:
# sudo ./install-server.sh --dns-names your.server.example,localhost --bind 0.0.0.0:443,[::]:443

# Create the initial Owner invite (run as 'encollab' to keep data permissions intact)
sudo -u encollab /usr/local/bin/encollab-server admin \
  --data-dir /var/lib/encollab invite-create --role owner --uses 1
```

The installer sets up a static binary at `/usr/local/bin/encollab-server`, unprivileged user `encollab`, data directory `/var/lib/encollab` (`0700`), and a hardened `encollab-server.service` (auto-adding `CAP_NET_BIND_SERVICE` if binding to port `< 1024`, e.g. `--bind 0.0.0.0:443,[::]:443`). On upgrade, it preserves your existing systemd unit unless you pass `--overwrite-unit`.

- Status / logs: `sudo systemctl status encollab-server` · `sudo journalctl -u encollab-server -f`
- Firewall: open TCP and UDP `8443` (or `443`). TCP carries HTTP/2 (and HTTP/1.1 WebSockets); UDP carries QUIC/HTTP/3. Do **not** terminate TLS at a reverse proxy in front of `encollab-server`; it handles TLS 1.3 + mTLS directly.

### Server — Windows x64

Extract `encollab-server-<tag>-x86_64-windows.zip`, then in PowerShell:

```powershell
# 1. Start the server first so its TLS cert is generated with your real hostname(s)
#    (open TCP and UDP 8443 in Windows Defender Firewall if serving remote clients)
.\encollab-server.exe serve `
  --data-dir C:\encollab\server `
  --bind 0.0.0.0:8443,[::]:8443 `
  --dns-names your.server.example,localhost,127.0.0.1,::1

# 2. In a second terminal, create the initial Owner invite (plaintext code printed ONCE)
.\encollab-server.exe admin --data-dir C:\encollab\server invite-create --role owner --uses 1
```

To run automatically on boot, run this in an **Administrator** PowerShell (assuming `encollab-server.exe` is in `C:\encollab\`):

```powershell
$action   = New-ScheduledTaskAction -Execute "C:\encollab\encollab-server.exe" `
  -Argument "serve --data-dir C:\encollab\server --bind [::]:8443 --dns-names your.server.example,localhost,127.0.0.1,::1"
$trigger  = New-ScheduledTaskTrigger -AtStartup
$settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit (New-TimeSpan -Seconds 0) -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1)
$principal = New-ScheduledTaskPrincipal -UserId "SYSTEM" -LogonType ServiceAccount -RunLevel Highest
Register-ScheduledTask -TaskName "encollab-server" -Action $action -Trigger $trigger -Settings $settings -Principal $principal
Start-ScheduledTask -TaskName "encollab-server"
```

Stop or remove it later with `Stop-ScheduledTask -TaskName "encollab-server"` or `Unregister-ScheduledTask -TaskName "encollab-server" -Confirm:$false`.

### Client — Linux x64

```bash
tar -xzf encollab-client-<tag>-x86_64-linux-musl.tar.gz
sudo install -m 0755 encollab-client /usr/local/bin/encollab-client

encollab-client --server-url https://your.server.example:8443
```

The client stores data in `~/.encollab_client`, starts the local UI, and opens your browser. Enter your invite code and display name (passphrase is optional — leave blank to stay unlocked on a trusted device), click **Register**, and save your **24-word Backup Paper Key**. Use `--no-open` if you do not want the browser to open automatically.

### Client — Windows x64

Extract `encollab-client-<tag>-x86_64-windows.zip`, then in PowerShell:

```powershell
.\encollab-client.exe --server-url https://your.server.example:8443
```

The client stores data in `%USERPROFILE%\.encollab_client`, starts the local UI, and opens your browser to register or unlock.

To start automatically at logon (optional, in PowerShell):

```powershell
$action  = New-ScheduledTaskAction -Execute "C:\encollab\encollab-client.exe" `
  -Argument "--server-url https://your.server.example:8443"
$trigger = New-ScheduledTaskTrigger -AtLogOn -User $env:USERNAME
$settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit (New-TimeSpan -Seconds 0) -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1)
Register-ScheduledTask -TaskName "encollab-client" -Action $action -Trigger $trigger -Settings $settings
```

### Client — macOS ARM64 (Apple Silicon)

Extract `encollab-client-<tag>-aarch64-apple-darwin.tar.gz`, then:

```bash
tar -xzf encollab-client-<tag>-aarch64-apple-darwin.tar.gz
# If macOS quarantines the download:
xattr -d com.apple.quarantine encollab-client 2>/dev/null || true
chmod +x encollab-client

./encollab-client --server-url https://your.server.example:8443
```

The client stores data in `~/.encollab_client`, starts the local UI, and opens your browser to register or unlock.

### Server — macOS ARM64 (Apple Silicon)

Extract `encollab-server-<tag>-aarch64-apple-darwin.tar.gz`, then:

```bash
tar -xzf encollab-server-<tag>-aarch64-apple-darwin.tar.gz
xattr -d com.apple.quarantine encollab-server 2>/dev/null || true
chmod +x encollab-server

./encollab-server serve \
  --data-dir "$HOME/Library/Application Support/encollab-server" \
  --bind [::]:8443 \
  --dns-names your.server.example,localhost,127.0.0.1,::1

./encollab-server admin \
  --data-dir "$HOME/Library/Application Support/encollab-server" \
  invite-create --role owner --uses 1
```

> **Git hosting note:** The local Git Smart HTTP bridge invokes the host `git` command, so install Git on `PATH` if you use encrypted Git repositories. Web UI assets are embedded directly in the client binary.

---

## Features

- **Chat, Threads, Ephemeral Rooms & Calls**
  - Persistent encrypted team channels with FTS5 full-text search, message edits/deletes, pins, file/image attachments (drag-and-drop & `Ctrl+V` paste), and inline calendar invite cards (`Accept` / `Tentative` / `Decline`).
  - Threaded replies that stay off the main channel unless **Also send to #channel** is checked.
  - Emoji reactions with quick bar, preset grid, and custom Unicode emoji input (any emoji).
  - Never-stored ephemeral text chat relayed strictly in RAM over WebSockets (automatically wiped on member removal).
  - P2P WebRTC audio/video calling with SFrame key derivation (requires `localhost` or HTTPS).
- **Task Tracker**
  - Drag-and-drop Kanban board with customizable columns per team. Choose a saved list view to filter the cards and column counts, or select **All issues** to remove the saved filter. Quick search narrows the board further. The board remembers its selection independently of the list.
  - **Quick search** matches case-insensitive text fragments in titles, descriptions, tags, issue keys and field values, including hidden custom fields. Punctuation is literal. Use **Any field** in an advanced filter to combine the same search with other rules and save it in a view.
  - **List view** combines Quick search with nested AND/OR groups. For example, choose OR, add an AND group for Updated < 30 days ago and Status <> Done, then add Assignee = Me outside that group. Dates compare local calendar days. Weeks begin on Monday. Relative dates and Me are evaluated when the view runs.
  - Choose **Columns**, click a column heading to sort, then name and save the view. **Save view** keeps a personal copy in this browser, user and workspace. **Save to team** shares the same filters, columns and sort with every member of that team. Team views stay available after reload and appear for other members; personal views stay private. Bulk actions apply only to selected visible issues.
  - Add comma-separated field names in **Team Settings** to show text inputs on new issues. Removing a field from the template keeps existing values available for filtering and sorting.
  - Set a local due date and time when creating or editing an issue. Overdue cards and rows turn red. The unlocked client checks every five seconds and sends one reminder per deadline per device to the assignee, or to the reporter when unassigned. Done, Closed, Resolved, Cancelled and Canceled issues are excluded. Overdue reminders catch up when the client next runs.
  - Dedicated **Issue View** page with rendered Markdown descriptions + inline edit toggle, Markdown comments (`Ctrl+Enter` to post), tags, custom fields, and activity audit log.
  - **Directional and undirectional linking**: link issues (`Parent of` / `Child of`, `Blocks` / `Blocked by`, `References`), Git commits, workspace files, and calendar entries using real bookmarkable `#/...` links (right-click open in new tab supported).
  - **Git auto-linking & auto-close**: commit messages mentioning an issue key auto-link to it (and link straight to a PR when a PR references the issue directly). Closing keywords (`fix`, `fixes`, `fixed`, `close`, `closes`, `closed`, `resolve`, `resolves`, `resolved` + `#?KEY`, case-insensitive) automatically move the issue to `Done` when landing on `main` or `master`.
- **Merged Personal & Team Calendars**
  - Month grid and proportional 24-hour Week timeline merging Personal and Team calendars with per-calendar visibility toggles.
  - Calendar selector on event creation, recurring events (`Daily` / `Weekly` / `Monthly`), typed calendar invites with RSVP tracking, and `#` issue/PR references.
  - Configurable remind-me alerts, defaulting to 30 minutes before each event and each recurring occurrence. Reminders appear in-app as ephemeral messages and, unless turned off locally, as OS notifications.
- **Notifications**
  - In-app alerts for chat, ephemeral messages, team membership changes, and calendar reminders.
  - OS notifications for those same alerts, with a local Devices & Security toggle that turns all OS notifications off in this browser.
- **Files & Collaborative Suite**
  - Folder browser with drag-and-drop encrypted uploads (chunked 1 MiB blobs with per-file random FEKs). Slow or large uploads and downloads show a progress bar.
  - Default inline viewing for **images**, **PDFs** (`application/pdf`), **videos** (MP4/WebM/Ogg/MOV), and **Markdown (`.md`)** (opens in clean Read View with an Edit toggle and same-folder relative image/link support).
  - Unknown file types open as plain text when the contents look like text, with the same Edit / Save New Version flow as known text files. Files that are clearly binary keep the download card.
  - Collaborative editors with `Ctrl+S`, 4.5s idle auto-sync, and blocking **"Saving..."** confirmation on click-away (with retry/stay/discard on failure):
    - `.md` — Markdown with live split preview and image insertion.
    - `.rdoc` — Rich text WYSIWYG editor.
    - `.sheet` — Spreadsheet with 70+ formulas (including financial payment/interest functions `PMT`, `IPMT`, `PPMT`, `PV`, `FV`, `NPER`, `RATE`, `CUMIPMT`, `CUMPRINC`, `EFFECT`, `NOMINAL`, `NPV`, `IRR`), formula autocomplete & signature hints, resizable columns, multi-cell/row/column selection, copy/cut/paste, undo/redo, row/column insert/delete with formula reference shifting, CSV import/export, cell formatting, and inline SVG **Bar**, **Line**, **Pie**, and **X-Y Scatter** charts.
    - `.deck` — Slide presentations with fullscreen presenter mode.
- **Encrypted Git Hosting**
  - Standard `git clone` / `git push` / `git pull` through a local Git Smart HTTP bridge on `127.0.0.1` (no custom Git remote helpers needed).
  - Separate repository list and focused repository browser with a **Clone** modal (hiding long URLs until clicked).
  - Branch browsing & creation, **Pull Requests** (auto-filled from the latest commit on the source branch), review approvals, and bare merges (`git merge-tree --write-tree` + `git commit-tree`).
  - Automatic Markdown rendering for `.md` files (with Raw toggle) and automatic root `README.md` / `README.txt` display.
  - Paged commit history (20 per page with infinite scroll) and dedicated single-commit diff view with delayed **Pull Request** badges showing which PR(s) contain that commit.
  - Downloadable `pre-commit` hook to prevent committing real email addresses.
- **Universal Links & `#` Autocomplete**
  - Type `#` in inputs/textareas (Chat, Issues, Calendar, PRs, Docs) to autocomplete and link Issues (`#ENG-1`) and Pull Requests (`#PR-1`).
  - URL hash routing (`#/<space>/...`) updates as you browse so every chat channel, issue, PR, commit, file, folder, and calendar event is bookmarkable and works with browser Back/Forward.

---

## Architecture & Security Model

### Storage & Sync

Each client keeps a **local SQLite database** (`local.sqlite`) as a deterministic materialized view of signed, epoch-encrypted immutable events and content-addressed blobs fetched from the untrusted server over TLS 1.3 (`X25519MLKEM768`) + zero-PII mTLS.

- **Offline-ready & lock-free:** Concurrent edits converge deterministically via Hybrid Logical Clocks (`HlcTimestamp`) for scalar fields and `yrs` CRDTs for collaborative text.
- **Snapshot compaction:** Authorized writers can upload signed, epoch-encrypted state snapshots so new joiners fast-sync without replaying full history.
- **Automatic team sync:** Newly added team members receive live `TeamMembershipChanged` notifications over WebSocket when online and automatically sync team history (name, files, calendar, issues, chat, Git repos) on startup, team discovery, and calendar load.

### Threat Model & Security Invariants

**What the server can see:** Bech32m IDs (`u1...` users, `d1...` devices, `t1...` teams), PQ public keys and SigChain role/membership structure, encrypted object sizes, event counts, timestamps, connection timing, and per-user/per-team byte totals.

**What the server never sees:** Display names, team names, channel names, file names/paths, issue titles/descriptions/fields, calendar details, Git repo/branch names, commit messages, chat content, or plaintext invite codes.

Hard invariants:

1. **Zero plaintext on server:** All application content and metadata are encrypted client-side before upload.
2. **Cryptographic write authorization:** Honest clients verify every event's author device key and Team SigChain role (`write` / `admin`) at the referenced epoch *before* decrypting or applying it.
3. **O(1) post-removal confidentiality:** Removing a member rotates the Per-Team Key (`PTK_g -> PTK_{g+1}`), wraps `PTK_{g+1}` only to remaining members' current PUKs, wraps `PTK_g` under `PTK_{g+1}` for history, and immediately evicts the removed member's live WebSocket subscriptions and ephemeral rooms. No historical data needs re-encryption.
4. **Anti-rollback & equivocation detection:** All SigChain links are hash-chained and appended to a server RFC 6962 Merkle transparency log; clients pin heads and verify consistency proofs, raising security alerts on rollback or equivocation.
5. **Local Web UI & preview isolation:** Local API routes require an `HttpOnly; SameSite=Strict` session cookie (or Bearer/Basic token for Git CLI). Uploaded `.svg` / `.html` and untrusted files are forced to `application/octet-stream` + `Content-Disposition: attachment` + `CSP: sandbox; default-src 'none'`; safe images, PDFs, and videos render inline with `X-Content-Type-Options: nosniff`.

### Cryptographic Primitives (PQ-Hybrid Suite v1)

- **Hybrid KEM:** `X25519` + `ML-KEM-768` (FIPS 203), combined with `BLAKE3-KDF`.
- **Hybrid Signatures:** `Ed25519` + `ML-DSA-65` (FIPS 204) — verification requires **both** signatures to succeed.
- **Symmetric AEAD:** `XChaCha20-Poly1305` (256-bit key, 192-bit nonce) with AAD binding space, epoch, object type, and author.
- **Hashing & KDF:** `BLAKE3` and `Argon2id` (optional local keystore passphrase).
- **Transport:** `rustls` + `aws-lc-rs`, TLS 1.3 (`X25519MLKEM768`) + zero-PII mTLS client certificates (`urn:encollab:user:<u1...>:device:<d1...>`). The server listens on IPv4 and IPv6 by default and speaks QUIC/HTTP/3 and TCP HTTP/2 at the same time. Clients attempt QUIC first and fall back to TCP HTTP/2 when QUIC is unavailable. Realtime WebSockets continue to use TCP HTTP/1.1.
- **Invite Provisioning (no server CA file required):** RFC 9497 OPRF (`ristretto255-sha512`). The plaintext invite code is never sent to or stored on the server. During CA-less registration, the client captures the server's TLS leaf certificate on `oprf_eval`, **channel-binds** the OPRF invite proof tag to the BLAKE3 hash of that certificate (`encollab-v1-invite-proof-v2-tls-bound`), prevents MITM forwarding/hijacking, and pins that exact certificate in the local keystore for all future mTLS connections.

---

## Building from Source

Requirements: Rust toolchain (`cargo`), `cmake`, `perl`, `pkg-config`, and `git` (for client Git bridge).

```bash
# Development build
cargo build --bins

# Production release build
cargo build --release --bins
```

Binaries are written to `target/debug/` (or `target/release/`): `encollab-server` and `encollab-client`.

---

## Running encollab

### 1. Start `encollab-server`

```bash
./target/debug/encollab-server serve \
  --data-dir ./data/server \
  --bind [::]:8443 \
  --dns-names localhost,127.0.0.1,::1
```

`--bind [::]:8443` listens on both IPv6 (`[::]:8443`) and IPv4 (`0.0.0.0:8443`). `--bind 0.0.0.0:8443` does the same. To name both sockets explicitly, including on port 443:

```bash
./target/debug/encollab-server serve \
  --data-dir ./data/server \
  --bind 0.0.0.0:443,[::]:443 \
  --dns-names your.server.example,localhost,127.0.0.1,::1
```

On first run, the server generates its OPRF secret key, internal certificate authority, and server TLS certificate inside `--data-dir`. Include your real server hostname(s) or IP(s) in `--dns-names` (comma-separated).

#### Server Admin CLI

```bash
# Create the initial Owner invite code (plaintext printed ONCE, never stored)
./target/debug/encollab-server admin --data-dir ./data/server invite-create --role owner --uses 1

# Create non-owner invites from CLI (also available in the Owner Admin Web UI)
./target/debug/encollab-server admin --data-dir ./data/server invite-create --role ordinary --uses 5 --expires-hours 24
./target/debug/encollab-server admin --data-dir ./data/server invite-create --role super --uses 1

# List invite records (IDs, roles, remaining uses, expiry, status — never plaintext codes)
./target/debug/encollab-server admin --data-dir ./data/server invite-list

# Disable one invite or all active invites
./target/debug/encollab-server admin --data-dir ./data/server invite-disable --id <invite-uuid>
./target/debug/encollab-server admin --data-dir ./data/server invite-disable

# Permanently delete one invite or remove all expired invites
./target/debug/encollab-server admin --data-dir ./data/server invite-delete --id <invite-uuid>
./target/debug/encollab-server admin --data-dir ./data/server invite-delete-expired

# Optional: export the internal CA certificate PEM (not required with OPRF bootstrap)
./target/debug/encollab-server admin --data-dir ./data/server ca-cert > ./ca.pem
```

> **Note:** For security, **Owner** invites can only be created via the server CLI. Once logged in as an Owner, you can list invites, create `ordinary` / `super` invites, and manage invites from **Owner Admin**. **Disable** keeps the record. **Delete** permanently removes it and invalidates any remaining uses. **Delete expired invites** removes only records past their expiration time according to the server clock. Existing accounts are unaffected.

### 2. Start `encollab-client`

```bash
./target/debug/encollab-client serve \
  --server-url https://127.0.0.1:8443
```

Running `encollab-client` with no subcommand is the same as `serve`. The local UI opens in your browser unless you pass `--no-open`.

| Flag             | Env Var                 | Default              | Description                                                          |
| ---------------- | ----------------------- | -------------------- | -------------------------------------------------------------------- |
| `--data-dir`     | —                       | `~/.encollab_client` | Local keystore, SQLite DB, Git cache, and encrypted file chunk cache |
| `--bind`         | —                       | `127.0.0.1:8080`     | Bind address for Web UI & Git Smart HTTP bridge                      |
| `--server-url`   | `ENCOLLAB_SERVER_URL`   | —                    | Default server URL pre-filled in onboarding UI                       |
| `--ca-cert-file` | `ENCOLLAB_CA_CERT_FILE` | —                    | Optional CA certificate PEM for explicit CA pinning                  |
| `--passphrase`   | `ENCOLLAB_PASSPHRASE`   | —                    | Optional passphrase to auto-unlock at startup                        |
| `--web-dir`      | `ENCOLLAB_WEB_DIR`      | embedded             | Serve `web/` from disk for zero-rebuild UI development               |
| `--no-open`      | —                       | off                  | Do not open a browser after the local UI starts                      |

File uploads and downloads pipeline up to 16 encrypted 1 MiB chunks over the existing HTTP/3 or HTTP/2 connection. Successfully transferred ciphertext is cached in `<data-dir>/file-chunk-cache/`, keyed by space and BLAKE3 hash. The cache survives restarts. It defaults to 1 GiB and 4096 entries, evicting least recently used unpinned chunks first. Pinned files can exceed both limits. See [Storage management](docs/storage.md) for offline pins, cache cleanup, DM retention, server quotas, Git collection and permanent history cleanup. Cache reads still verify the hash and authenticate/decrypt each chunk. Decrypted file contents are not saved in this cache, and file responses instruct the browser not to store them.

You can also register headlessly from the CLI (`--ca-cert-file` and `--passphrase` are both optional):

```bash
./target/debug/encollab-client register \
  --server-url https://127.0.0.1:8443 \
  --invite-code XXXX-XXXX-XXXX-... \
  --display-name "Alice"
```

### 3. Onboarding in the Browser

1. Start the client. It opens **`http://127.0.0.1:8080`** in your browser.
2. Choose **New Account (Invite)**, enter your **Server URL**, **Invite Code**, and **Display Name**.
3. **Local Keystore Passphrase** is optional:
   - Enter a passphrase to protect `keystore.enc` with Argon2id.
   - Leave it blank to stay **unlocked** (a random 256-bit key is saved locally in `autounlock.key` with mode `0600` — use only on trusted, full-disk-encrypted endpoints).
4. Click **Register**.
5. **Write down your 24-word Backup Paper Key** (shown once) before opening the workspace.

Existing passphrase-protected clients can also enable/disable **Endpoint Auto-Unlock** under **Devices & Security** or via the unlock screen checkbox.

---

## Working offline

Open the account and sync your teams before disconnecting. Fetch files and Git history you need ahead of time. The client can only read content already available on the device, and the normal file cache can evict older downloads.

While the account is unlocked, you can edit documents and issues, post to persistent channels, send direct messages and attachments, upload files and push branches through the local Git bridge. The sidebar shows the number of pending events, DMs and Git repositories. A successful local save or push can still be waiting for server delivery. Offline team issues keep a long random numeric issue number so references stay valid when the server is unreachable.

The client stores signed events and staged encrypted chunks in the account's SQLite database. It seals the last verified team keys with a key derived from the local keystore. Local projections and bare Git repositories contain
plaintext, so protect the device and keep the whole account directory, including `git_cache`, intact. Pending work survives restart. Unlock the same account to resume automatic retries. Leaving the client closed pauses sync.

The client checks the remote log before resending and uploads chunks before publishing their file manifest. A changed team signing context, permission loss or a competing push can leave work pending. Check the client log for the affected operation. Preserve local changes before resolving conflicts. A Git push uses the previously observed remote version and never silently replaces a branch that advanced elsewhere.

Each account keeps an encrypted local copy of DMs received or opened with this client. Open older conversations online once to cache them. The conversation stays usable while the client checks for newer messages. Pending sends, replies, edits, reactions and attachments survive restart. Downloading an attachment from a delivered DM still requires the server. Upgrade the server too so it remembers delivery receipts for long outages even if thousands of other messages arrive.

Profile updates, temporary chat, administration, membership changes, device pairing and new pull request numbers require a connection. Temporary chat is never written to the queue.

## Multiple accounts and servers

Open your identity at the top of the sidebar and choose **+ Add account**. Register with an invite, pair another device (including by QR), or recover an account. Each onboarding flow has its own server, credentials, passphrase and recovery key. You can also add another account on the same server.

- Expand an account in the sidebar and choose a personal space or team. Each browser tab keeps its own selection.
- Each unlocked account shows its server host, that server's version, and whether the remote server is reachable. Locked accounts stay unlock rows until they are opened. The header shows the open account's connection.
- **Calendar** combines events from unlocked accounts in month, week and agenda views. Toggle individual calendars to narrow the view. Choose a destination when creating an event. Edits and deletions always go to the original account and space.
- **Activity** and **Search** span unlocked accounts. Open a result to go to its workspace. Search covers channel messages, file paths, issues and pull requests. It returns up to 50 channel matches per space and 200 results per account. Direct messages remain inside each account.
- Activity keeps up to 30 notification destinations per unlocked account in memory. The badge counts recent alerts since the account was opened. Opening the account clears that badge. Channel notification preferences still apply.
- **Manage** lets you lock an account across windows. Save edits in other windows before locking. Each unlocked account stays connected independently, subject to Android's app-wide background policy. Each account's automatic unlock setting applies on restart.
- **Remove from list** locks an additional account and disables its startup entry. It leaves the server account, device registration and local data intact. To restore it, stop the daemon, remove the marker file named `removed` in the corresponding account directory and restart. The original account can be locked and stays in the list.

The original data directory and URLs are unchanged. Additional accounts live under `accounts/<local-id>/` with separate databases, caches, keys, trust pins and API tokens. The local UI and Git routes use `/a/<local-id>/` for those accounts. Copy each repository's Clone URL from its own account. Treat the local daemon and all its unlocked accounts as one trusted browser environment. Use separate OS users for different people on a shared machine.

## Building Docker images

```bash
# Build images
docker build -f docker/Dockerfile.server -t encollab/server:latest .
docker build -f docker/Dockerfile.client -t encollab/client:latest .

# 1. Start the server
docker run -d --name encollab-server \
  -p 8443:8443/tcp \
  -p 8443:8443/udp \
  -v encollab_server:/var/lib/encollab \
  encollab-server:latest serve \
  --data-dir /var/lib/encollab \
  --bind [::]:8443 \
  --dns-names <YOUR_SERVER_HOST>,localhost

# 2. Create the initial Owner invite
docker exec encollab-server encollab-server admin \
  --data-dir /var/lib/encollab invite-create --role owner --uses 1

# 3. Start the client
docker run -d --name encollab-client \
  -p 127.0.0.1:8080:8080 \
  -v encollab_client:/data \
  -e ENCOLLAB_SERVER_URL=https://<YOUR_SERVER_HOST>:8443 \
  encollab-client:latest serve --data-dir /data --bind 0.0.0.0:8080 --no-open
```

If the client runs on a remote VM, forward port `8080` over SSH and open `http://localhost:8080`:

```bash
ssh -L 8080:127.0.0.1:8080 user@client-vm
```

---

## Multi-Device Pairing & Account Recovery

- **Pair a second device:**
  1. On the new device's setup screen, choose **Pair Device**, enter your `u1...` UserID, and click **1. Generate Pairing Request**.
  2. On an existing unlocked device under **Devices & Security**, paste the Pairing Request, confirm the **8-character SAS code** matches, and click **Verify & Generate Sealed Approval**.
  3. Paste the sealed Approval Bundle back on the new device (passphrase optional) and click **3. Complete Device Pairing**. Device 1's pinned server certificate is transferred inside the PQ-encrypted approval bundle.
- **Revoke a device:** Under **Devices & Security**, revoke any other device to rotate `PUK_g -> PUK_{g+1}`.
- **Recover with 24-Word Paper Key:** If all devices are lost, choose **24-Word Recovery** on a fresh client, enter your `u1...` UserID and 24-word phrase to provision a new device and unwrap your full encryption key history.

---

## Using Encrypted Git Hosting

1. Create a repository inside a team under **Git Hosting**.
2. Click **Clone** to copy the authenticated local URL (`http://encollab:<token>@127.0.0.1:8080/git/<team_id>/<repo>.git`).
3. Configure a pseudonymous Git identity before committing (and optionally install the downloadable `pre-commit` PII guard hook from the Git page):
   ```bash
   git config user.name "anon"
   git config user.email "<short-id>@encollab.invalid"
   ```
4. Use standard `git clone`, `git push`, `git pull`, and branch workflows. The Web UI supports browsing files/Markdown/READMEs, creating branches, opening and reviewing **Pull Requests**, bare merging, and linking commits/PRs to issues.

---

## Development & Testing

- **Hot-reload Web UI:** pass `--web-dir ./web` to `encollab-client serve` so edits to `web/{index.html,onboarding.html,onboarding.css,onboarding.js,app.css,app.js,sheet.js,csp.js,favicon.svg}` apply immediately on browser refresh without recompiling Rust. Release builds embed `web/` into the binary via `include_str!`.
- **Test suite:** runs unit tests (`encollab-crypto`, `encollab-proto`) plus end-to-end security and collaboration integration tests (`encollab-tests`):
  ```bash
  cargo test --workspace
  ```
- **JS syntax check:**
  ```bash
  node --check web/app.js && node --check web/sheet.js && node --check web/csp.js && node --check web/onboarding.js
  ```
- **Local HTTP API docs:** checked in at [`docs/local-api.md`](docs/local-api.md). They are generated from the unlocked client route definitions in `crates/encollab-client/src/web_ui.rs` plus notes in `scripts/local_api_catalog.py`:
  ```bash
  python3 scripts/generate_local_api_docs.py
  python3 scripts/generate_local_api_docs.py --check
  ```
  Local tools should call `http://127.0.0.1:8080` with `Authorization: Bearer <token>`. `GET /api/me` returns `git_token`; strip that field before logging or handing the JSON to a model. Do not pass the keystore, passphrase, or paper key to a model.

---

## Workspace Layout

| Path                     | Description                                                                                                                                                                                           |
| ------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `crates/encollab-crypto` | PQ-hybrid KEM/signatures, AEAD, Bech32m IDs, RFC 9497 OPRF (+ TLS cert channel binding), SigChains, Merkle log, TLS 1.3 / leaf-pinning / mTLS                                                         |
| `crates/encollab-proto`  | Wire RPC types, signed encrypted event payloads, HLC timestamps, universal `#/...` link parser, issue key & closing-keyword extraction                                                                |
| `crates/encollab-server` | Zero-knowledge SQLite + blob store, OPRF invite verifier, Merkle log, Owner Admin API, RAM-only WebSocket relay & eviction                                                                            |
| `crates/encollab-client` | Keystore (Argon2id or unlocked `0600` keyfile), TLS transport, realtime client, deterministic SQLite reducer + `yrs` CRDTs, Git Smart HTTP bridge, managed onboarding/unlock router, local Web UI API |
| `crates/encollab-tests`  | End-to-end security and collaboration integration tests                                                                                                                                               |
| `web/`                   | Single-page Web UI (`index.html`, `onboarding.html`, `onboarding.css`, `onboarding.js`, `app.css`, `app.js`, `sheet.js`, `csp.js`)                                                                    |
| `docs/local-api.md`      | Generated unlocked-client HTTP API (`/api`, `/api/ws`, `/git`) used by the Web UI and local tools                                                                                                     |
| `deploy/`                | Linux systemd unit (`encollab-server.service`) and install/upgrade script (`install-server.sh`)                                                                                                       |
| `docker/`                | Multi-stage unprivileged `Dockerfile.server` and `Dockerfile.client`                                                                                                                                  |
| `LICENSE`                | BSD 3-Clause license                                                                                                                                                                                  |

---

## License

This project is licensed under the BSD 3-Clause License. See [`LICENSE`](LICENSE).
