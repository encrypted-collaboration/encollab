# encollab Quickstart Guide

**encollab** is a zero-knowledge, post-quantum hybrid end-to-end encrypted collaboration suite. One or more untrusted servers host the data and facilitate synchronization for teams and users, who run the client software. To get started, you must:
## 1. Install a server

For a linux server, run:
```bash
curl -fsSL https://encollab.cc/s | sh
```
or via docker (substitute your own preferred data folder, like `/var/lib/encollab` in place of `encollab_server` below and in the following command if setting data store location is desired)
```bash
docker run -p 8443:8443/tcp -p 8443:8443/udp -v encollab_server:/data encollab/server
```
Remember the hostname or IP address of this server and its port.

## 2. Generate owner invite on server
```bash
encollab-server admin --data-dir /var/lib/encollab invite-create --role owner
```
or
```bash
docker run -v encollab_server:/data encollab/server admin invite-create --role owner
```

## 3. Install client and run it on your endpoint

Linux, mac:
```bash
curl -fsSL https://encollab.cc/c | sh
```
Windows:
```powershell
irm https://encollab.cc/c.ps1 | iex
```
Android:
Download APK from [https://github.com/encrypted-collaboration/encollab/releases](https://github.com/encrypted-collaboration/encollab/releases)

1. Register in the browser window that opens.
2. On **New Account (Invite)**, enter your Server URL, OPRF Invite Code, Display Name (stored E2EE — never sent to server), and a local keystore passphrase if desired.
3. **Save your 24-word Backup Paper Key** (Copy, Download, or Print) and confirm before opening the workspace.

The owner will be able to generate new invites for other users from the client interface.

## 4. (Optional) Multi-Device Pairing & Account Recovery

- **Pair a second device (when you have an active device):**
  - On the new device install the client.
  - On your existing device under **Devices & Security**, generate a pairing QR code or follow instructions for a manual Pairing Request.
- **Recover with 24-Word Paper Key (if all devices are lost):**
  - On a fresh client's setup page, select **24-Word Recovery**, enter your `u1...` UserID and 24 words to re-provision a device and unwrap your encryption keys.

## 5. Daily Collaboration Workflows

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

## 6. Uninstalling

On Windows, use add/remove programs to uninstall the client.

On docker deployments, simply delete the container.

On Linux, delete the systemd service, data folder, and binary.
