# Checked pull-request queue

AgentDesk's Rust queue models one repository with a coordinator, a CI observer, independent builders and blinded reviewers.
Feature and performance candidates use their own configured platform requirements.
Critical core candidates run alone and require Linux, macOS and Windows checks.
Each submitted build records its exact head, base, tree and isolated worktree identity.

A reviewer receives an opaque ticket and a blinded artifact from the coordinator.
The queue accepts the assigned reviewer's decision only for that ticket.
It rejects self-review and invalidates the ticket when the candidate is replaced.
The coordinator keeps the mapping between tickets and builds in the audit record.
The writer uses the coordinator identity. Author, builder, coordinator and
checks observer cannot grade the candidate.

### Independent review

Use `integration::review::Assignment::issue` on a detached, clean, registered
linked checkout. Keep the serialized assignment private. Give the reviewer
only the `Packet`: an opaque ticket and the binary-capable Git diff against
the base. The packet omits actor and commit metadata. Patch content may still
identify its author, so check the artifact before sharing it.

The reviewer signs the exact `Packet::ballot` bytes for their decision using
OpenSSH's `agentdesk-review-v1` namespace. The coordinator never needs a
private key. Supply the reviewer's independently pinned Ed25519 public key and
GitHub login from trusted operator configuration, not the PR or the response.
Keep `Assignment::receive`'s receipt with the journal. After restart and before
use, `Receipt::check` re-reads the PR and the reviewer's repository permission,
compares the assigned account ID, reconstructs the artifact and verifies the
signature. Loss of write access, a changed branch, replacement checkout or
changed key blocks reuse. The receipt is not a GitHub PR approval.

Dismiss the recorded decision with `Withdrawal::ReviewDismissed` and its
exact ticket. Replacements need a fresh assignment. A replayed review event
records the old decision, not present authority.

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

## Integration design

1. Read the authenticated account, PR and exact base ref. Combine classic
   protection with applicable rules, keeping app IDs, strictness, review
   constraints and workflow sources separate from job outcomes. Re-read the
   identity and policy. A failed read, truncated page or unsupported rule
   blocks evaluation. A matching checkout claim alone is not runner evidence.
2. Assign an opaque review ticket to an independent reviewer. Keep the
   repository, PR, base branch and commit, head, tree, isolated checkout,
   artifact and actor mapping in the private audit. Give the grader only the
   ticket and artifact. Recheck provider authority and the checkout on use.
3. Serialize revision-checked journal replacement under one writer lock.
   Replay before appending. Never revive authority from disk. Show missing
   evidence and changed identities separately from simulated outcomes. Keep
   live integration blocked without explicit authority and an atomic server
   operation that checks both refs. Verify the resulting tree before success.

Test each boundary with disposable linked checkouts, mocked GitHub reads and
negative controls. Keep the queue model, proof and replay in step with changes
to admission and revocation. Never exercise a live merge from a fixture.

### Reading base requirements

**Read GitHub identity** uses the existing authenticated GitHub CLI account.
It reads the [exact branch ref](https://docs.github.com/en/graphql/reference/objects#ref)
and [applicable rules](https://docs.github.com/en/rest/repos/rules#get-rules-for-a-branch)
before and after the head check observation. A REST protection error is not
proof of absence. AgentDesk requires admin visibility and an explicit classic
rule or null on the matching ref. It never requests additional permissions.
For a shared context, the app restriction and stricter freshness requirement
survive. Conflicting apps, a full rules page, and unsupported constraints block
assessment. Workflow source requirements are not evidence that any job ran.

### Trusting a tested checkout

`github_evidence::verified::verify` checks a fresh PR observation against the
operator's expected identity and pinned run plans. Each required context
must have one successful report matching the expected app and the Actions
job's check URL. The run must identify this repository, PR, base and head.
Each required workflow must match a single plan, including its source ref or
commit when specified. Cross-repository workflows are currently blocked.

The operator must independently trust and pin the hosted workflow that
measures the checkout. It must produce the compact `JobBinding` JSON for
the job it actually tested, not sign arbitrary input supplied by a PR.
AgentDesk regenerates this file from observed evidence and uses
[`gh attestation verify`](https://cli.github.com/manual/gh_attestation_verify)
with the repository, signer workflow, signer commit and checkout digest.
Missing attestations, self-hosted runners, unsigned local claims and a
changed PR observation all block verification. A synthetic merge must have
the two expected parents in order and the expected tree. An attestation is
not a review, approval or merge permit. The normal package workflow does
not issue these manifests.
