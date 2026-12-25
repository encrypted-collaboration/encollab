# encollab Quickstart Guide

**encollab** is a zero-knowledge, post-quantum hybrid (`X25519+ML-KEM-768`, `Ed25519+ML-DSA-65`) end-to-end encrypted collaboration suite built as **two standalone binaries**:
- **`encollab-server`** — Untrusted zero-knowledge storage, OPRF invite verifier, mTLS relay, and Merkle transparency log.
- **`encollab-client`** — Local E2EE daemon, SQLite projection + CRDT (`yrs`) engine, Web UI, and local Git Smart HTTP bridge.

---

## 1. Build

```bash
cargo build --bins
```

Binaries are output to `target/debug/encollab-server` and `target/debug/encollab-client` (use `--release` for production builds).

---

## 2. Start the Server & Create Invites

```bash
# 1. Start the server (generates Cluster CA & OPRF server key on first run)
./target/debug/encollab-server serve \
  --data-dir ./data/server \
  --bind 0.0.0.0:8443 \
  --dns-names localhost,127.0.0.1

# 2. Export the Cluster CA certificate for clients to pin
./target/debug/encollab-server admin --data-dir ./data/server ca-cert > ./ca.pem

# 3. Generate an Owner invite code (printed ONCE; plaintext is never stored on server)
./target/debug/encollab-server admin --data-dir ./data/server invite-create --role owner --uses 1

# 4. Generate Ordinary user invites (add --expires-hours 24 if desired)
./target/debug/encollab-server admin --data-dir ./data/server invite-create --role ordinary --uses 5
```

Other server admin commands:
- `invite-list` — list active/used/disabled invite IDs (never contains plaintext codes)
- `invite-disable [--id <uuid>]` — disable one or all active invites

---

## 3. Start the Client & Register

```bash
./target/debug/encollab-client serve \
  --server-url https://127.0.0.1:8443 \
  --ca-cert-file ./ca.pem
```

The client stores data in `~/.encollab_client` and opens the local UI in your browser. Pass `--no-open` to skip that, or `--data-dir` to use another folder.

The unlocked local HTTP API used by that UI is documented in [`docs/local-api.md`](docs/local-api.md).

*(During frontend development, pass `--web-dir ./web` to hot-reload HTML/CSS/JS changes on refresh without recompiling Rust.)*

1. Register in the browser window that opens.
2. On **New Account (Invite)**, enter your Server URL, OPRF Invite Code, Display Name (stored E2EE — never sent to server), and a local keystore passphrase.
3. **Save your 24-word Backup Paper Key** (Copy, Download, or Print) and confirm before opening the workspace.

---

## 4. Docker Deployment (Unprivileged)

```bash
# Build images
docker build -f docker/Dockerfile.server -t encollab-server:latest .
docker build -f docker/Dockerfile.client -t encollab-client:latest .

# Run server
docker run -d --name encollab-server -p 8443:8443 -v encollab_server:/var/lib/encollab \
  encollab-server:latest serve --data-dir /var/lib/encollab --bind 0.0.0.0:8443 --dns-names <YOUR_SERVER_HOST>,localhost

# Export CA + create Owner invite
docker exec encollab-server encollab-server admin --data-dir /var/lib/encollab ca-cert > ca.pem
docker exec encollab-server encollab-server admin --data-dir /var/lib/encollab invite-create --role owner --uses 1

# Run client locally (no CAP_SYS_ADMIN / FUSE needed)
docker run -d --name encollab-client -p 127.0.0.1:8080:8080 \
  -v encollab_client:/data -v $(pwd)/ca.pem:/etc/encollab/ca.pem:ro \
  -e ENCOLLAB_SERVER_URL=https://<YOUR_SERVER_HOST>:8443 \
  -e ENCOLLAB_CA_CERT_FILE=/etc/encollab/ca.pem \
  encollab-client:latest serve --data-dir /data --bind 0.0.0.0:8080 --no-open
```

If accessing a remote client VM over SSH, forward port `8080` and open `http://localhost:8080`:
```bash
ssh -L 8080:127.0.0.1:8080 user@client-vm
```

---

## 5. Multi-Device Pairing & Account Recovery

- **Pair a second device (when you have an active device):**
  1. On the new device's setup page, choose **Pair Device**, enter your `u1...` UserID, and click **Generate Pairing Request**.
  2. On your existing device under **Devices & Security**, paste the Pairing Request, verify the **8-character SAS code** matches, and click **Verify & Generate Sealed Approval**.
  3. Paste the sealed Approval Bundle back on the new device and set a local passphrase.
- **Recover with 24-Word Paper Key (if all devices are lost):**
  - On a fresh client's setup page, select **24-Word Recovery**, enter your `u1...` UserID and 24 words to re-provision a device and unwrap your encryption keys.

---

## 6. Daily Collaboration Workflows

- **Universal Links & `#` Autocomplete:** Type **`#`** in any text field (Chat, Calendar, Issues, Pull Requests, Docs) to select and link an Issue (`#ENG-1`) or Pull Request (`#PR-1`). Every page updates the URL `#/...` hash so you can bookmark views and use browser Back/Forward.
- **Teams & Contacts:** Share your `u1...` UserID from **Contacts & Teams**. Send sealed contact requests; pending requests can be accepted, ignored, or deleted. Create teams (`super`/`owner` roles), manage member roles (`view_only` / `write` / `admin`), and rotate team keys (`PTK`) automatically on member removal.
- **Chat, Ephemeral & Calls:** Persistent E2EE channels with FTS5 search, quoted replies, calendar invite cards (`Accept`/`Tentative`/`Decline`), RAM-only never-stored Ephemeral Chat, and P2P WebRTC Audio/Video calls.
- **Task Tracker:** Drag-and-drop Kanban board (customizable columns under Team Settings), full Issue Detail editor (`yrs` CRDT descriptions, tags, custom fields, comments, linked Git commits), and **Advanced Search & Bulk Edit** (filter by date range, assignee, status, priority, tags, and FTS5).
- **Calendar:** Month & proportional 24-hour Week timeline merging Personal + Team calendars, per-calendar toggles, recurring events (`Daily`/`Weekly`/`Monthly`), `#` issue linking, and remind-me alerts (default 30 minutes before each occurrence) shown in-app as ephemeral messages and as OS notifications.
- **Notifications:** Chat, team, and calendar alerts can also appear as OS notifications. Turn all OS notifications off locally under **Devices & Security**.
- **Files & Collaborative Suite (`Ctrl+S` to save):**
  - `.md` (live Markdown with same-folder image uploads & relative links `![alt](diagram.png)`), `.rdoc` (WYSIWYG rich text), `.sheet` (55+ formulas, autocomplete, resizable columns, multi-cell/row/column selection, right-click insert/delete, CSV import/export), `.deck` (slides + fullscreen presenter), plus drag-and-drop encrypted binary/image/text upload.
- **Encrypted Git Hosting:**
  1. Create a repo in **Git Hosting** and copy the tokenized `http://encollab:<token>@localhost:8080/git/<team_id>/<repo>.git` URL.
  2. Set pseudonymous Git identity before committing (and optionally install the downloadable `pre-commit` PII guard hook):
     ```bash
     git config user.name "anon"
     git config user.email "<short-id>@encollab.invalid"
     ```
  3. Use `git clone`, `git push`, branch switching, **Pull Requests**, **Approvals**, and bare **Merge Pull Request** right in the Web UI.
