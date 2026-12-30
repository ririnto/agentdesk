---
name: formal-verification
description: Check durable draft identity, persistence, and merge queue safety.
---

# Formal verification

Read the [session draft coverage](references/session-drafts/README.md)
before changing draft selection, validation, duplication, or persistence.
Read the [checked merge queue coverage](references/merge-queue/README.md)
before changing authorization, receipts, attempts, or permits.
From the repository root, install the locked dependencies and run both
tools and their implementation replay:

```sh
pnpm --filter @agentdesk/formal-verification install --frozen-lockfile
pnpm --filter @agentdesk/formal-verification check
```

The [draft model](assets/draft-persistence/DraftPersistence.tla) checks
reachable states and failure ordering.
Use Pstack's `statechart` skill to interpret counterexamples and regenerate
the chart from the passing model using the [draft view].
The [draft proof](assets/session-drafts/SessionDrafts.lean) checks structural
properties for arbitrary finite draft lists and text under its named assumptions.
The [draft replay](../../../crates/core/tests/draft_verification.rs) drives
`Desk::dispatch` and reloads the profile, including failed persistence.

The [queue model](assets/merge-queue/MergeQueue.tla),
[queue proof](assets/merge-queue/MergeQueue.lean),
and [Rust replay](../../../crates/core/tests/integration_queue.rs) check typed
permits and state transitions.
A passing model is not a proof of the Rust implementation.

Compare changes to the mapped source with the recorded comparison commit.
Check new writers and atomic boundaries as well as changed functions.
Use a disposable copy to remove a relevant guard and require the real
implementation test to fail.
Restore the original before rerunning.
If a counterexample cannot happen in the code, correct the model.
If the code violates the property, report the sequence and do not weaken
the property.
Advance the comparison commit only after checking correspondence and
passing the proof, model, replay, and negative controls.

[draft view]: references/session-drafts/view.mjs
