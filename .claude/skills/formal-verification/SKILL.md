---
name: formal-verification
description: Check durable draft identity, persistence, MCP leases and merge queue safety.
---

# Formal verification

Read the [session draft coverage](references/session-drafts/README.md)
before changing draft selection, validation, duplication, or persistence.
Read the [checked merge queue coverage](references/merge-queue/README.md)
before changing authorization, receipts, attempts, or permits.
Read the [session archive contract](../../../docs/session-archive.md) before
changing closed records, publication or compression. The [archive model](assets/session-archive/SessionArchive.tla)
checks close, verified publication, stale writers and concurrent moves. The
[proof](assets/session-archive/SessionArchive.lean) checks read equivalence
and cancellation. The [desktop replay](../../../crates/core/tests/managed_sessions.rs)
exercises actual storage and recovery separately from the abstract codec.
From the repository root, install the locked dependencies and run both
tools and their implementation replay:

```sh
pnpm --filter @agentdesk/formal-verification install --frozen-lockfile
pnpm --filter @agentdesk/formal-verification check
```

The [draft model](assets/draft-persistence/DraftPersistence.tla) checks
reachable states and failure ordering.
For a counterexample, trace the first violated invariant back through the
reported actions and compare each step with the Rust replay. When the model
passes, update the [draft statechart](references/session-drafts/statechart.mmd)
using the [draft view]: map each reachable phase with `state` and label each
distinct transition with `step(action, from)`.
The [draft proof](assets/session-drafts/SessionDrafts.lean) checks structural
properties for arbitrary finite draft lists and text under its named assumptions.
The [draft replay](../../../crates/core/tests/draft_verification.rs) drives
`Desk::dispatch` and reloads the profile, including failed persistence.

The [queue model](assets/merge-queue/MergeQueue.tla),
[queue proof](assets/merge-queue/MergeQueue.lean),
and [Rust replay](../../../crates/core/tests/integration_queue.rs) check typed
permits and state transitions.
A passing model is not a proof of the Rust implementation.

The [MCP lease model](assets/mcp-leases/McpLeases.tla) covers two callers
on one compatible key across three child generations. `Start` corresponds
to successful `Broker::connect` after discovery, `Join` to reusing a live
upstream, and `Crash` to transport closure or tool-list invalidation. Grant
and call represent one tool per caller. Release removes that lease and
closes the last user's child. The model abstracts away discovery failures,
transport timing and cancellation delivery. `CarryGrants` must violate
`FreshGrants` after a crash and restart.

The [Lean proof](assets/mcp-leases/McpLeases.lean) assumes a fresh child
identity and checks retirement over arbitrary lease lists. Giving the new
lease permission must break the proof. The [STDIO replay](../../../crates/core/tests/mcp_process.rs)
checks recovery with two callers, an unrelated live process, lost requests,
fresh grants, rejoining and final EOF. It also checks the bounded discovery
retry and a replaced working directory. The [HTTP replay](../../../crates/core/tests/mcp_sharing.rs)
checks separate clients and authorization on a shared pool.

## Check implementation correspondence

Review the mapped source in the current checkout. For a pull request targeting
`main`, compare tracked changes since the branch point and check for new files:

```sh
git fetch origin main
git diff --merge-base origin/main
git status --short
```

For another target, substitute its remote and branch in both commands.
Check new writers and atomic boundaries as well as changed functions.
Use a disposable copy to remove a relevant guard and require the real
implementation test to fail.
Restore the original before rerunning.
If a counterexample cannot happen in the code, correct the model.
If the code violates the property, report the sequence and do not weaken
the property.
Update the correspondence notes only after checking the implementation and
passing the proof, model, replay, and negative controls.

[draft view]: references/session-drafts/view.mjs
