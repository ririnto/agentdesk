# Local session storage

**Archive and close** saves a managed AgentDesk session with explicit consent.
It refuses a running agent or tool call. Cancel the confirmation to keep editing.
If publication fails, keep the session open, check available space and access to
the profile, and retry. Closing a worktree, ending a session or quitting without
archiving does not create a saved copy. Workspace and named drafts use their
existing storage, independent of this history.

The record includes the agent label, ordered native exchanges with their
observed timing, separate call summaries, selected provider and request editor
text. Each native exchange can include a Code Mode receipt, available
[native usage counters](execution-evaluation.md#native-accounting-preflight),
an independent relay request count and the first 32
relay calls (tool name, elapsed time and observed outcome), plus an overflow
count. These are not new permissions or replayable requests.
A cancellation request isn't proof of a tool rollback. The live view
shows the latest exchange. Retention starts with this version; exchanges
already discarded by earlier versions cannot be recovered. To bound memory,
start a new session after archiving if the retained history reaches 128 prior
events or 2 MiB of prior request and answer text. The request editor archive
limit is 256 KiB. Oversized records fail rather than truncate.

Treat saved sessions as private, **unencrypted** data. Messages may contain
secrets. AgentDesk does not save server definitions, bearer fields, call
arguments, leases, grants or executable paths as session configuration.
Unarchive changes the listing only. Reading a record never runs code.
Continuing starts a separate session with no inherited grants. You must
connect and approve access again. The historical copy stays intact.

## Record lifecycle

Under the app data directory, `sessions-v1` groups records by a digest of
the worktree path. A UUID names each `.session` file. The bounded first line
is a versioned JSON header with listing metadata, revision, lengths, codec
and SHA-256 checksums. Search uses headers, not transcript scans. The body
is UTF-8 JSON or one gzip member. Checksums detect accidental damage, not
malicious local rewriting. Verify the same worktree path when restoring a
profile backup.

The desktop stages a new file beside the destination, syncs, reopens and
checks it against the original bytes, then publishes by atomic rename and
reopens the destination before releasing a session. The writer syncs the
parent directory on Unix. Filesystem durability still depends on the OS and
storage device. A process interruption can leave an unpublished temporary
file. Only complete `.session` files appear in the list.

One background worker per desktop can compress a closed record. It has no
publication authority. Records below 8 KiB skip compression. Keep gzip only
if the body saves at least 4 KiB and 10%. The format stores text and call
summaries, not media files or provider databases. The decoder bounds expansion
to the declared original length and a 16 MiB ceiling. A serialized desktop
refresh publishes only if the original still verifies and the recorded revision
matches under the worktree's file lock. Cancellation before publication,
interruption or an intervening unarchive leaves the winning file intact.
**Cancel compression** stops packing, not archiving. If a worker was busy or
interrupted, open a plain archived record and choose **Compress** to retry.
Moving a record does not recompress it. The UI reports body bytes, excluding
the header and filesystem allocation.

On a missing, invalid or unsupported file, refresh **Session history**.
Invalid headers are counted separately. A damaged body cannot be opened or
moved. A removed file disappears on refresh. Restore a known-good copy with
AgentDesk closed rather than editing the header or replacing the worktree
draft file. There is no automatic pruning.

## Verification

Run `cargo test --locked -p agentdesk-core --test managed_sessions -- --nocapture`
for the storage replay and a synthetic size and timing sample. Measurements
are not a general compression ratio. The [desktop checks](../README.md#desktop-verification)
exercise opening and continuing a saved request after restart.

The bounded model treats a verified close as one transition. Discard covers
cancelled or interrupted compression. A second client can move the same record
while a worker holds an old revision. The three controls bypass verification,
close active work or ignore a revision change. Lean assumes an arbitrary
decoder and proves preservation of readable content and rejection of late
publication. These checks do not prove filesystem behavior or the codec.

Codex CLI 0.180.0 was checked with a synthetic thread in a disposable home
and a local model endpoint. `thread/archive` and `thread/unarchive` moved the
rollout unchanged and changed its listing. `thread/read` retained the turn.
`thread/compact/start` made a model request and recorded a context compaction.
AgentDesk calls none of these operations to save local history. It never moves
or rewrites Codex, Claude or FreeHand session files.
