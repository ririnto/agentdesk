---
name: formal-verification
description: Check durable draft identity, source and copy updates, and persistence failures when changing AgentDesk's draft requests or state storage.
---

# Formal verification

Read the [session draft coverage](references/session-drafts/README.md) before changing draft selection, validation, duplication, or persistence.
From the repository root, install the locked dependencies and run both tools and their implementation replay:

```sh
pnpm --filter @agentdesk/formal-verification install --frozen-lockfile
pnpm --filter @agentdesk/formal-verification check
```

The [TLA+ model](assets/draft-persistence/DraftPersistence.tla) checks reachable states and failure ordering.
Use Pstack's `statechart` skill to interpret counterexamples and regenerate the projected chart from the passing model using [the view](references/session-drafts/view.mjs).
The [Lean proof](assets/session-drafts/SessionDrafts.lean) checks the structural properties for arbitrary finite draft lists and text values under its named assumptions.
The [Rust regression](../../../crates/core/tests/draft_verification.rs) drives `Desk::dispatch` and reloads the actual profile, including failed persistence.
A passing model is not a proof of the Rust implementation.

Compare changes to the mapped source with the recorded comparison commit.
Check new writers and atomic boundaries as well as changed functions.
Use a disposable copy to remove a relevant guard and require the real implementation test to fail.
Restore the original before rerunning.
If a counterexample cannot happen in the code, correct the model.
If the code violates the property, report the failing sequence and do not weaken the property.
Advance the comparison commit only after checking correspondence and passing the proof, model, replay and negative controls.
