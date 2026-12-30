# Durable draft identity and persistence

Source comparison: `6dab853fa77351c7e06bbcff66b00e9785bc67a3`.

A successful duplicate saves the current edit and creates the selected copy together.
An error must not publish a draft which was never persisted.
Otherwise a restart can silently lose edits or change the selected draft.

## Correspondence

[`Desk::dispatch`](../../../../../crates/core/src/lib.rs) clones `SavedState` before applying a request.
`CreateSessionDraft`, `DuplicateSessionDraft`, `RenameSessionDraft`, `DeleteSessionDraft`, `SelectSessionDraft` and `SaveDraft` map to the named TLA+ actions, with one candidate per request.
`Workspace::validated_draft_name` trims names and excludes ASCII-case-insensitive duplicates, except the selected name when renaming.
The model uses two canonical name identities, plus the default selection, and two payload values.
Rejected requests do not publish a candidate.
Worktree activity is appended to that same candidate before persistence.
The draft model projects away activity history; the Rust replay also checks that a failed write cannot publish a new event and that a successful retry persists exactly one event.
`persist` writes, synchronizes and atomically replaces `workspace-v1.json` using a temporary file in the same directory.
`Persist`, `Fail` and `Publish` model the replacement and the subsequent in-memory assignment.
`Restart` loads the durable state before any new request.
The [Tauri host](../../../../../src-tauri/src/main.rs) serializes dispatch with its mutex, so no second request or snapshot observes the intermediate state.
The [projected statechart](statechart.mmd) shows the phases from the model check, hiding individual names, text values and operation histories.

The Lean `writeNamed` traverses the draft list to update the first matching key, just as `Workspace::set_current_draft` does.
`save` handles default and named selections independently.
`duplicate` saves the source, appends a fresh named draft and selects it.
`write_preserves_names`, `write_preserves_other`, `save_sets_selected`, `duplicate_unique`, `duplicate_copy` and `duplicate_source_committed` establish the corresponding identity and text properties for arbitrary finite lists, assuming canonical unique names, a valid existing selection and a fresh name.
Name normalization, string limits, external modification of stored JSON, and invalid initial profiles are outside the Lean proof.
The TLA+ model assumes a valid initial profile, one serialized writer, and an atomic file replacement on the same filesystem; it is not a power-loss durability or multi-process proof.

## Actual implementation replay

[`draft_verification.rs`](../../../../../crates/core/tests/draft_verification.rs) uses real temporary Git worktrees, `Desk::dispatch`, saved JSON and reload.
It checks duplicate-from-default and duplicate-from-named, rejection of a colliding name, edits to the selected copy, rename, delete, and independence of another worktree.
It also creates a disposable invalid destination for file replacement, observes a storage error without publishing the proposed draft, restores the original profile, and verifies a successful retry.

| Weakened rule | Counterexample | Implementation mutation |
| --- | --- | --- |
| `WithoutSourceSave.cfg` | Duplicate an edited default draft. The new copy has the edit, but the source does not. | Remove `set_current_draft` from duplicate. The actual duplicate test fails. |
| `PublishBeforePersist.cfg` | Create a draft and fail persistence, leaving it visible only in memory. | Assign `self.state` before the fallible persistence call. The actual failure test fails. |
| `SelectMissing.cfg` | Select a name which has no draft. | Remove the selection existence guard. The actual selection rejection fails. |

The Lean checker also rejects a disposable `duplicate` which omits `save`.
A failing tool launch, timeout or sandbox error does not count as a counterexample.
