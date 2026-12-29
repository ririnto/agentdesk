# Checked pull-request queue

AgentDesk's Rust queue models one repository with a coordinator, a CI observer, independent builders and blinded reviewers.
Feature and performance candidates use their own configured platform requirements.
Critical core candidates run alone and require Linux, macOS and Windows checks.
Each submitted build records its exact head, base, tree and isolated worktree identity.

A reviewer receives an opaque ticket and a blinded artifact from the coordinator.
The queue accepts the assigned reviewer's decision only for that ticket.
It rejects self-review and invalidates the ticket when the candidate is replaced.
The coordinator keeps the mapping between tickets and builds in the audit record.
Blinding and real actor authentication belong to the application that supplies the events.

## Checks and integration

The coordinator starts a single attempt using the current queue revision and base.
Ready candidates in one lane can share a preflight in groups of at most three, with different builders.
A passed preflight sends its members through individual pull-request checks.
A failed preflight or build conflict splits the group in deterministic order.
The two resulting groups are probed against the same base before a clean candidate becomes eligible for individual checks.
This records a group conflict even when both subsets pass individually.

A live queue takes hosted check receipts keyed by attempt, full commit ID and required platform.
The adapter must verify the hosted check's identity, candidate SHA, applicable required jobs and conclusion before recording a receipt.
Skipped, cancelled and missing receipts leave the attempt blocked.
The coordinator can finish an inconclusive attempt and request fresh evidence.
The queue rejects late receipts for finished attempts and reuse of hosted job IDs.
The CI observer can retract the exact recorded receipt and invalidate the attempt.
A coordinator can withdraw an exact build after its PR closes or changes head.

A live merge permit identifies one pull request, its current base, and the reviewed and tested head and tree.
The integration adapter must confirm those facts and the current hosted check status immediately before using the repository's ordinary pull-request merge operation with its protections and approvals.
It must verify the resulting tree before recording the merge.
An external change to the base revokes the active attempt and requires a fresh build and review for stale candidates.

## Replay and simulation

The core records authorized entries and rejects writes against an older revision.
The journal pins the initial base, policy and mode for replay.
Changing the policy requires a fresh queue with fresh evidence.
An application must use one integration writer and serialize durable appends, or compare and swap at the event store.
The core contains the policy and replay logic.
The worktree runner, blinded artifact delivery, CI observer and pull-request adapter are integration boundaries.

Simulation accepts synthetic receipts and allows simulated merge observations for testing schedules and replay.
It cannot issue a live merge permit.
The integration tests cover competing starts, stale checks, review replacement, missing platform evidence, deterministic splitting and post-merge revalidation.
