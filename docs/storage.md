# Storage management

Upgrade the client and server to enable all controls. Open **Storage** from the sidebar. Switch accounts to manage another local profile. Changes to cache limits, pins and DM retention apply to this device and account only.

## Before going offline

- Sync first, then search for files and repositories under **Files and repositories** and choose **Pin offline**. Wait for the operation to complete before disconnecting. Pins follow file paths and repository names. The client checks for updated copies hourly while running and unlocked. A pin is not a backup.
- The file cache holds encrypted chunks. Its default budget is 1024 MiB and 4096 entries. Zero MiB disables unpinned caching. Pins count against the budget and can exceed it. **Clear unpinned downloads** leaves pins and pending uploads intact.
- Git caches contain plaintext. Protect the device and its backups. Unpin a repository before clearing it. Rebuild requires a server connection. The client refuses to discard a cache with pending pushes or unverified local refs.
- Delivered DMs are retained locally for 365 days by default. Set days to zero for indefinite retention. Age starts when a message is cached, or at migration for previously cached messages. Shortening retention can remove older local copies immediately. Pending messages and conversations with pending actions are protected. Older messages can be fetched again while available on the server. Delivered DM attachments require a connection.

The account total counts file lengths and excludes sibling profiles. Category sizes overlap. For example, queued events, pending uploads and saved DMs occupy SQLite pages. Individual file sizes show full document sizes even if only some chunks are cached.

Hourly maintenance reuses SQLite space and attempts incremental reclamation. **Compact database** runs a full SQLite vacuum, enables incremental reclamation for older databases and truncates the write-ahead log. Allow temporary free space of up to twice the database size and expect a pause in writes.

## Server owners

Choose **Load server usage and quotas** in Storage or run the following commands with the same data directory used by the server. The quota example sets a 10 GiB limit. Replace TEAM_ID with a team or user ID from the report.

```sh
encollab-server admin --data-dir ./data/server storage
encollab-server admin --data-dir ./data/server quota TEAM_ID 10737418240
encollab-server admin --data-dir ./data/server storage-policy --grace-days 7 --warn-bytes 1073741824
encollab-server admin --data-dir ./data/server storage-cleanup
encollab-server admin --data-dir ./data/server storage-cleanup --apply
```

The report counts directory file lengths, including the database and blob files. Filesystem allocation can differ. Free space is measured separately. The server logs a warning below 1 GiB by default. Zero disables this warning.

Quotas default to unlimited. Set zero to remove a limit. Each team and personal space has an independent logical byte counter. Events and blob uploads are charged to their space, DMs to the sender and inbox entries to the recipient. A shared blob can count in multiple spaces. Existing counters are carried forward and can include historical charges. Identity and membership changes can still grow counters above a limit. Allow headroom for queued writes and for a full replacement Git pack while its predecessors are retained. Lowering a quota does not remove existing data.

## Git collection

Each ref starts with a full encrypted pack. Subsequent pushes exclude objects reachable from the preceding tip. After 16 packs, or when the team key epoch changes, the next push writes a new full pack. The server learns which ciphertext hashes belong to each opaque ref so it can track reachability. Pack contents and ref names stay encrypted.

The server checks at startup and hourly. Newly uploaded Git packs that never attach to a ref and replaced packs with no remaining ref are eligible after seven days by default (minimum one day). Preview cleanup before using `--apply`. Preview reports eligible logical bytes. The physical file remains if another space still uses it. The grace period allows in-flight readers to finish. Refresh refs if a stale download fails after collection.

Only explicit Git uploads are managed. Legacy unclassified packs and general blobs are retained. This cleanup does not purge deleted documents, issues, messages, event history or backups.

## Clean up server history

Upgrade the server and all clients before the first history cleanup. Older clients receive an upgrade error if they need to replay an erased event. Back up the server before applying irreversible changes.

Open **Storage → Clean up server history** on a synced client. Select your personal space or a team you administer. A server owner needs the relevant space keys and permissions too. Choose the minimum age in days (30 initially, minimum 1). Each run is manual.

1. Leave the checkbox clear to collect obsolete encrypted file chunks. The client replays signed file operations through the age boundary, preserving conflict copies, files still present at that boundary and chunks referenced since then. This protects a file deleted yesterday even if the upload is years old.
2. Optionally include deleted content and old snapshots. This removes eligible event bodies for deleted issues, channel messages, calendar events and live documents. The planner checks deletion at the cutoff and in the current view. A newer operation on the same item defers cleanup. Old snapshots can be discarded because the signed log remains the source of truth.
3. Choose **Preview cleanup**. Review the space, age, counts and logical size. The client downloads and verifies the log and builds a temporary in-memory projection. Large histories can require substantial memory, time and network traffic.
4. Choose **Remove permanently** to repeat the checks and sign the plan. A changed log, membership, or candidate set can require another preview. A failed or interrupted request may already have committed. Preview again to see what remains.

The cutoff uses the server's event receipt times. The server checks current permissions, the signing device, the minimum age and the log position in the same database transaction as cleanup. The client identifies obsolete data because the server cannot read encrypted payloads. Treat team admins as trusted to make this decision. The server learns upload types, the affected event positions and ciphertext hashes. The plan contains no document names or message text.

A new client verifies both the original signed header and the signed authorization for a missing body. It keeps sequence numbers, author counters and event hashes intact. If a required signature or authorization cannot be verified, replay stops. Keep signing devices available when planning device revocation. New readers need the signing keys to remain verifiable through the user and team chains.

### What remains

- File manifests and deletion events remain for deterministic conflict handling. Signed headers, erasure receipts, identifiers, links and some merge metadata also remain. Live issues, live chat history, DMs and Git history are outside this operation.
- Only explicitly typed file and snapshot uploads can have their blob files removed. Unclassified legacy data and abandoned uploads without a committed manifest are retained. Shared ciphertext stays on disk until its last space releases it.
- Clients clean up local deleted content and obsolete cached chunks at startup, hourly while unlocked and during database compaction. Spaces with queued events or unresolved appends are skipped. Local removal follows the synced deletion independently of the server's minimum age.
- Copies in backups, exports, working directories and disconnected devices may persist. This feature cannot guarantee secure erasure. Preview sizes measure removed logical content. Signed records take space, and SQLite can reuse freed pages without shrinking its file.

## Reclaim server database space

New databases use incremental reclamation during hourly maintenance. For older installations or substantial cleanup, schedule a maintenance window and allow up to twice the database size in additional free space. The first command reports usage. The second runs a full vacuum, enables incremental reclamation and requests a WAL checkpoint.

```sh
encollab-server admin --data-dir ./data/server storage-compact
encollab-server admin --data-dir ./data/server storage-compact --apply
```
