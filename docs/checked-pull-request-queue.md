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

### Local journal audits

In **GitHub pull request identity**, open **Journal history** to replay both
local journals against the last observed PR identity, policy, checks and readiness. Choose a manual
check or a recurring interval while the inspector is open. Closing the
inspector or selecting another candidate stops the timer. AgentDesk saves
only the interval in the desktop preferences. Older profiles default to
manual checks. If a check falls due during text composition or a workspace
operation, the inspector marks it as pending. Missed intervals trigger
one check when the desktop is available again. Closing the panel or
changing the interval discards a pending check. Reopening the journal
starts a new interval. These checks do not contact GitHub, revalidate
signatures, write the queue or grant permission to merge. Read GitHub
identity again for current remote evidence.

An audit in progress leaves the editor and pull request form available.
If a new observation replaces the candidate, a late audit response cannot
replace its history. A failed read leaves the last completed evidence visible
with a warning. Use **Audit local journals** to retry.

The pull identity and local audit have separate polite status regions.
An audit failure is a separate alert. Neither region includes the cadence
selector, account, check results or candidate controls. This keeps a local
change from requesting an announcement of the whole pull request panel.

Each local audit identifies which candidate evidence changed since the last
read: observed, simulated, both or neither. The comparison excludes timestamps
and unrelated PRs. Reading GitHub identity starts a new baseline.
Open a blocked required check with Enter to compare its required reporter
with every matching check ID, reporting app and outcome. The CI observer
guidance describes who should resolve the gap, not who ran the job.

The observed column distinguishes a recorded review from a checked candidate.
**Checks recorded** shows the tested tree and required platforms, not a live
authorization. The tree may be a synthetic merge rather than the head tree.
The writer stores separate fingerprints for the pull observation and job
bindings. This lets the inspector compare the authenticated account, PR,
refs, head tree, branch rules and reported checks without exposing signed
receipts or job plans. A previous combined fingerprint cannot establish this
match. Reassess with fresh evidence rather than interpreting it as current.
After withdrawal, the panel points to the evidence that needs attention.

Each current candidate shows its lane, builder and independent reviewer.
Agent numbers refer to the first build or review assignment for that actor
in that journal. Replaying the same journal after restart preserves the
numbers. Do not compare them across journals. An unassigned review has no
reviewer. Stale, unreadable and withdrawn entries show no current owners.
These labels are for operators only and are not part of a review packet.
For an observed review, the stored assignment must still name the repository
and target branch. Retargeting at the same commit makes the display stale
even before hosted assessment. A missing assignment or inconsistent receipt
makes the journal unreadable. These local comparisons do not check a signature
or renew reviewer authority.

### Independent review

Use `integration::review::Assignment::issue` on a detached, clean, registered
linked checkout. Keep the serialized assignment private. Give the reviewer
only the `Packet`: an opaque ticket and the binary-capable Git diff against
the base. The packet omits actor and commit metadata. Patch content may still
identify its author, so check the artifact before sharing it.

In the desktop, place `reviewer-pins-v1.json` beside the native profile's
`workspace-v1.json`. The trusted operator must maintain this file outside
the renderer. It maps each numeric GitHub repository ID to a reviewer
account ID, login and independently verified public key, for example:

```json
{
  "9": {
    "id": 3,
    "login": "reviewer",
    "public_key": "ssh-ed25519 REPLACE_WITH_REAL_PUBLIC_KEY"
  }
}
```

The desktop assigns the pinned reviewer only after confirming current
repository write, maintain or admin permission. Recovering a previously
assigned packet, including every download, checks the same pull identity,
checkout, permission, key and journal revision. It neither creates a second assignment nor contacts
the reviewer. Download and deliver the packet yourself.

Import a JSON object containing `ticket`, `result` (`Accept` or
`RequestChanges`) and `signature` (the OpenSSH ASCII-armored signature).
The exact ballot is a compact UTF-8 JSON array
`[ticket, sha256_byte_array, result]`. The digest contains 32 integers.
Keep the signing key with the reviewer. The desktop rechecks the pinned
reviewer and admitted checkout and records a decision only at the current
journal revision. An assigned review remains assigned after restart;
an unavailable or invalid packet does not silently assign another reviewer.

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
`integration::writer::Writer` is the local integration writer. Give it a
private profile, repository ID, policy, queue mode and initial base. Cooperating
clients lock a stable sibling file, replay the journal, compare revisions and
atomically replace the file with the accepted entries and their private audit.
The lock is local, not a distributed lock or protection against profile edits.
Network observations happen before acquiring the write lock. Another client's
commit makes the pending write stale. Interrupted updates leave the old file
in place. A corrupt journal is not reset.

Simulation accepts synthetic receipts and allows simulated merge observations for testing schedules and replay.
It cannot issue a live merge permit.
The integration tests cover competing starts, stale checks, review replacement, missing platform evidence, deterministic splitting and post-merge revalidation.

### Operator workflow

1. Submit the candidate, assign the reviewer and deliver the blinded packet.
   Grade with the returned signature. The writer stores both the assignment
   and receipt. The live writer rejects raw review, check and merge events.
2. Open **Integration assessment** in the desktop and assess the reviewed candidate.
   The trusted operator configures the hosted workflow plan in the native profile.
   The renderer passes only the selected workspace and journal revision.
   Assess a single candidate using trusted workflow plans and the job name for
   each required platform. The writer rechecks the signed review, checkout,
   branch policy, authenticated GitHub identity, hosted jobs and GitHub's
   approval and merge state. Repeating an assessment must match the stored
   policy, reports and platform mapping. Both signed-review checks compare
   their own GitHub observations with the expected pull request. A conflicting
   observation cannot be erased by a later matching read.
   The PR reads around each hosted job list must also match the base branch,
   repository name and ID, author, open state, PR number and both commit IDs.
   Retargeting to another branch at the same commit invalidates the attempt.
   The Actions run's associated PR must name that branch and repository ID too.
   The approval read must itself identify the same account, repository,
   open non-draft PR, author, branch and commits. Matching reads before and
   after it cannot establish which target an intervening approval covered.
   Missing, conflicting or changing readiness cannot establish approval.
   Losing evidence withdraws the candidate and cancels its active attempt.
   The journal distinguishes lost review evidence, hosted checks, GitHub
   approval or merge state, and changed observations from a deliberate
   review dismissal. Rebuild in fresh isolation and obtain a new review.
3. **Read GitHub identity** in the desktop to inspect missing or ambiguous
   checks and the authenticated GitHub review decision, draft flag and merge
   state. **GitHub readiness** focuses those observations and next actions.
   A missing, retargeted or changed observation cannot establish readiness.
   **Journal history** separates observed and simulated candidates.
   If readiness changes with unchanged commits, previously checked observed
   evidence is stale. Older checked records without the readiness fingerprint
   also need reassessment. Restarting or reading the journal never substitutes
   for another assessment.

Even a passing assessment returns `BlockedNoAtomicMerge`. Neither GitHub's
[REST merge](https://docs.github.com/en/rest/pulls/pulls#merge-a-pull-request)
nor [GraphQL merge input](https://docs.github.com/en/graphql/reference/input-objects#mergepullrequestinput)
compares an expected base as well as the head. The GitHub adapter performs no
mutation and the desktop offers no live merge control.

The native `writer::atomic` contract is reserved for an independently verified
provider which atomically compares both refs, the tree, the authenticated
approval, required workflows and the exact reviewed evidence. No installed
provider implements it. The trusted native operator must separately pin the
provider identity in `atomic-provider-pins-v1.json`, keyed by repository ID.
Each pin names `provider`, `repository_id`, `account` and `contract`
(`ExactMergeV1`). The authenticated provider identity must match this pin.
A successful atomic operation must publish an immutable authenticated receipt with its merge commit in the same server
transaction. A head-only operation or a closed PR is not this capability.

The writer persists a one-shot intent and its journal fingerprint before the
single acceptance request. Atomic acceptance requires a successful file sync,
same-directory replacement and directory namespace sync on the destination
filesystem. On Unix, the native barrier also syncs the same-volume ancestor
directories; a filesystem which rejects a barrier cannot dispatch. The
contract assumes the filesystem and storage honor successful flush requests.
The Windows file flush and write-through rename APIs do not establish the
required unprivileged same-volume namespace durability; native atomic
acceptance is disabled there until a supported barrier is verified.
This does not change ordinary local journal persistence or read-only assessment.
A failed post-replacement barrier can leave an intent visible, but it does not
send an acceptance request. Recovery still does not retry that request.
Pending intent freezes other journal mutations.
After an interrupted request, recovery only looks up the authenticated
receipt; absence or ambiguity never initiates another acceptance request.
The current native trust and provider scope must still match. An accepted
receipt must identify the exact intent, and the local Git merge object must
have the expected tree and ordered base/head parents. The acknowledgement
and resulting queue transition are saved together with the same durability
barrier; retrying a visible acknowledgement requires its namespace sync. A terminal provider
rejection withdraws the attempt without recording integration success.
If a provider cannot certify a terminal receipt, the pending intent remains
blocked. The test fixture implements the atomic contract with a disposable
Git ref transaction; it does not establish a real provider's capability.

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

### Desktop hosted plan

Place `hosted-plans-v1.json` beside `reviewer-pins-v1.json` in the native profile.
Map the numeric repository ID to a plan with `platforms` (a map from each
required platform, `Linux`, `MacOs` or `Windows`, to its distinct job context)
and `runs` (the trusted hosted run plans).
Each run includes `target`, `app`, `signer_commit`, `workflow_ref` and `claims`.
The target names `owner`, `repository`, `pull_request`, `head`, `base`, `tree`,
`workflow`, `workflow_path`, `run` and `required_jobs`.
Each claim names `run`, `attempt`, `job` and `commit`.
Use full object IDs and numeric GitHub identities from the intended candidate
and trusted workflow, not values inferred from a PR description or job name.
The plan is local operator configuration; a matching job claim is only a
candidate for attestation, not authority itself.

Assessment records all current checks together or none; a concurrent stale
client must read the journal again. **Recheck evidence** repeats the same
assessment after restart without duplicating its accepted entries. Before the
first assessment, a missing plan blocks without guessing a workflow. Losing
the reviewer pin or the native plan of a checked attempt withdraws the
candidate, as does changed or lost verified evidence. No assessment or replay
can merge a PR.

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
