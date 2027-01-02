# Checked merge queue

The [writer](../../../../../crates/core/src/integration/writer.rs) adds a
durable revision check around the [queue transitions](../../../../../crates/core/src/integration.rs).
Each accepted entry increments the revision. A transaction can publish several
entries together. Intermediate states are private until atomic replacement.

## Correspondence

- `submit`, `assign`, `review`: fresh ticket, current head, independent reviewer.
- `start`, `record_check`, `ready_merge`: serialized attempts, exact
  receipts, no batch or probe permit.
- `retract_check`, `withdraw`, `finish`, `AdvanceBase`: revocation.
- `record`, `merge_permit`, `ObserveMerge`: authorization and live permit.
- `replay`, `journal`: pinned identity and rejected-event atomicity.
- `Writer::update`: `FreshWrite` records the revision a transition observed.
  The stale control permits a second writer based on revision zero.
  Lean's `commitRevision` covers stale or interrupted publication of a batch.
  File locking, atomic rename and crash behavior remain runtime assumptions.
- `Writer::submit_desktop_with`: the authenticated pull observation is refreshed before the revision-checked transaction.
  A candidate owns its registered detached worktree by path and directory identity within the repository journal until withdrawn or merged.
  The [admission model](../../assets/merge-queue/DesktopAdmission.tla) checks `DistinctActive` with two candidates and both identity dimensions.
  Lean's `admitted_checkout_disjoint` checks arbitrary active binding lists.
  Both checks reject ignoring either identity.
  The durable `DesktopSubmit` entry binds the exact serialized admission fingerprint.
  `Record::complete_admissions` rejects absent, extra, or changed bindings before history or writer replay.
  Lean's `admitted_record_pins_identity` checks the required identity of every recorded admission; the runtime count check also rejects surplus bindings.
  The real Git replay moves and replaces a checked-out directory, attempts a competing submission at the same revision, changes a pull observation, and reopens the journal.
  It also replaces a saved binding with one derived from an actual clean checkout of the same tree and attempts review assignment.
  Dropping either ownership guard admits the conflicting candidate; dropping the fingerprint check permits the replaced checkout to enter review.
  The proof assumes trustworthy local Git observations and atomic record persistence; admission provides no network write or merge authorization.
- `Writer::desktop_review_with`: `AssignReview` and the signed decision reuse
  the existing queue transitions. Native reviewer pins, current repository
  permission, fresh pull identity and admitted checkout remain external
  observations. Packet export changes no journal entry and cannot bypass
  current revision or permission. The real review replay reopens an assigned
  journal, revokes permission, replaces a pin, and imports independently signed
  or forged ballots. Removing the export permission check makes the revoked
  download succeed and fails that replay. The browser drives the same refusal
  before restoring permission and importing a signed decision.
- `Writer::desktop_assessment_with`: accepts only the journal revision and
  the selected authenticated scope. The private operator plan supplies actual
  hosted runs, signer pins, checkout claims and required platform contexts.
  The existing `Start`, `Check` and `Withdraw` transitions remain unchanged.
  The desktop replay races two clients at revision three, restores the accepted
  attempt after restart without new checks in the journal, and invalidates it
  when the approval, attestation, native reviewer pin or hosted plan is lost.
  Removing stored assignment correspondence accepts an inconsistent review;
  omitting the pin-loss withdrawal leaves a checked attempt after revocation.
  Both mutations fail the real desktop replay. There is no atomic remote
  integration capability; the browser explicitly displays that limitation.
- `Writer::begin_atomic` and `recover_atomic`: the native-only contract
  prepares a revisioned `PrepareAtomic` fingerprint and private intent before
  accepting once. The [AtomicRecovery model](../../assets/merge-queue/AtomicRecovery.tla)
  abstracts two exact target tuples and one intent, with separate provider
  and local state. `MarkerMatches`, `DurableBeforeAcceptance`,
  `SingleAcceptance`, `FrozenPending`, `AtomicEvidence`, `ExactReceipt` and
  `AuthorizedRecord` each reject a corresponding mutation. Lean checks
  arbitrary intent and marker identities, provider identity, authenticated
  receipt/tree equality and a durable newly armed dispatch. It does not prove
  filesystem or provider behavior: the runtime requires successful file and
  namespace barriers, and a trusted provider that atomically publishes its
  authenticated receipt. Unsupported platform/filesystem barriers block.
  The actual replay uses a disposable Git branch and receipt-ref transaction,
  loses the response after acceptance, rejects revoked and changed native pins,
  missing/forged receipts and wrong merge parents, and recovers without another
  acceptance request. Real socket sync errors after preparation and receipt
  replacement exercise both durability boundaries. Removing the post-rename
  barrier, intent marker comparison, exact receipt matching or merge-parent
  verification fails a compiled behavioral test. No installed provider
  implements the contract, and the desktop has no live integration request.
- `Writer::assess`: a single `Start` plus `Report` entries or exact `Withdraw`.
  An evidence withdrawal names the current completed ticket. The reason is
  diagnostic only. `KeepWithdrawn` retains a withdrawn member's attempt and
  must violate `ActiveCurrent`. Lean's `withdrawn_member_revokes_permit`
  covers the active-attempt projection after an accepted withdrawal, not
  detection of stale evidence or publication. Its mutation retains the attempt.
  The detached review replay injects a transient policy discrepancy, failed
  attestation, reviewer permission loss and approval loss in separate profiles.
  Each reopens without an active permit and with its own cause.
  In the approval response alone, the replay changes the viewer, repository,
  branch, author, PR number, open state or draft flag. Removing the branch
  comparison in `observe_readiness` must incorrectly retain the checked attempt even
  though the earlier and later reads match. No live merge is exercised.
  The job inspection replay also changes the base branch, repository ID,
  repository name or author after the jobs response without changing either
  commit. Each mismatch drives the same exact withdrawal. A separate control
  returns a different branch on both job-inspection reads. Omitting the
  expected-identity comparison accepts that pair despite the retargeting.
  The two observation fingerprints are published with the same attempt.
  History compares only the pull fingerprint and projects the queue's tree
  and required platforms. This local comparison is not a `Report` or a
  grant. The replay tests change the account, tree, policy and check reports
  independently without advancing the journal. The shared readiness reader
  reports only the authenticated, identity-bound review decision, draft flag
  and merge state. The replay also changes those values, removes the response
  and retargets the GraphQL PR without changing commits or the journal.
  Each makes checked history stale. A decision that changes within one read
  invalidates that observation entirely. Removing readiness from the pull
  fingerprint must incorrectly show the changed observation as checked.
  The signed review replay also checks the submitted builder, unassigned
  reviewer, assigned reviewer and checked aliases after reload. Stale
  observations and withdrawals do not project current owners. These labels
  do not change the actors, review packets or authorization predicates.
  Before hosted assessment, the replay also retargets the same commits and
  renames the repository, both before and after signing. Dropping the branch
  comparison in `Assignment::matches_target` must incorrectly retain current
  owners. Removing an assignment or changing only its receipt must yield an
  unreadable history. These are local projections outside `Queue::record`.
  A typed permit can never trigger a network write. `ObserveMerge` remains a
  core transition and is not exposed by the live journal writer.

The Rust boundary is [integration.rs](../../../../../crates/core/src/integration.rs).
The [integration replay](../../../../../crates/core/tests/integration_queue.rs)
drives the public Queue API and serializes the actual journal.
It includes competing starts, batch splitting and individual revalidation,
replacement, stale attempts and SHA, reused hosted jobs, unauthorized
observations, changed base, and simulation.

## Model and proof boundaries

[TLA+](../../assets/merge-queue/MergeQueue.tla) explores two pull requests, two
candidate generations per PR, two base epochs, three required platforms,
both live and simulation modes, and up to ten accepted transitions.
Roles are symbolic coordinator, observer, reviewer, authors and builders.
`SelfReview` allows the author to take the ticket. Starting that accepted
candidate violates `ActiveCurrent`. The Lean `Current` predicate and permit
theorem now also distinguish author from reviewer. Exact-ticket dismissal is
a guarded `Withdraw`. Git, signature and permission checks are outside the
finite model and exercised by the real checkout and OpenSSH test in
[review tests](../../../../../crates/core/src/integration/review/tests.rs).
Nonpassing receipts are abstracted to Blocked.
The positive model admits any nonempty subset of reviewed current-base
candidates as a batch, including probe attempts.
The implementation further limits grouping by order, lane, builders, risk,
and probe schedule; the model does not claim to reproduce deterministic splits.
Revocation overapproximates the valid finish and retraction transitions by
dropping the active attempt.
Withdrawal and base advancement revoke the active attempt explicitly.
Hosted job IDs in the finite model are fresh transition tokens; actual job ID
reuse and skipped, cancelled, and failed receipts are exercised in Rust.
The model checks the mode pin on replay; the journal policy and initial base
pins are checked in Lean and Rust.
It does not prove liveness, external actor identity, hosted check authenticity,
atomic persistence, a network adapter, or real GitHub merge safety.

[Lean](../../assets/merge-queue/MergeQueue.lean) defines the typed permit and
authorization predicates for arbitrary finite required-platform and candidate
lists, with arbitrary natural-number identities.
`permit_has_exact_evidence` assumes `Current`, the active-attempt invariant
linking current base, independently accepted review and exact receipts.
The proof model's `reviewedHead` denotes the head of an accepted review.
This assumption is not a new check in the implementation; the TLA+ bounded
model and Rust replay exercise the transitions that maintain it.
The proof target is the typed model, not a proof of Rust or the hosted service.

## Checks and negative controls

Run the [formal skill](../../SKILL.md) from the repository root.
The model baseline must exhaust its queue, and each mutation must report
its named invariant rather than merely fail to parse.
The Lean checker runs the intact proof and removes one guard at a time.
The Rust replay rejects tampered journal entries and tests that rejected events
leave the replayed state unchanged.

For implementation mutation checks, copy the repository into a disposable
directory and run the named integration test with `--exact` after removing
each guard separately. Restore the original source before the next run.

| Remove or weaken in the disposable implementation | Expected failure |
| --- | --- |
| `assign` author guard | Independent reviewer test accepts the author |
| Use latest revision instead of the client's expected revision | Concurrent clients no longer report the stale revision |
| `record_check` attempt-ID filter | Stale attempt rejected |
| `record_check` exact head guard | Wrong SHA rejected |
| `record` authorization for `ObserveMerge` | Unauthorized observation |
| `merge_permit` live-mode guard | Simulation has no live permit |
| `AdvanceBase` attempt clearing | Revoked active attempt |
| `withdraw` attempt clearing | `a_closed_or_updated_pr_revokes_its_ready_attempt_and_releases_the_queue` retains a permit |
| `replay` mode comparison | Simulation journal cannot replay as live |

The first, second, third and fifth controls are tested by
`formal_queue_replay_rejects_untrusted_and_stale_events_without_state_changes`.
The fourth and sixth use
`formal_queue_simulated_schedule_never_exposes_a_live_permit`.
Require a compiled test that fails an assertion, then rerun the intact suite.

## External evidence boundary

The read-only [GitHub evidence adapter](../../../../../crates/core/src/github_evidence.rs)
reads an explicitly selected pull request, workflow ID and path, and run
attempt using GitHub's [workflow runs] and [workflow jobs] REST interfaces.
It treats the API run and job head SHA as metadata, not the tested checkout.
A separate caller-supplied checkout claim names each job's reported
commit; local Git verifies its tree and either the exact base/head parent
pair of a synthetic merge or base ancestry of a direct head checkout.
Replacement refs and local graft overrides cannot substitute these identities.
Missing local Git objects, ambiguous required names, missing or nonpassing
jobs, mismatched run attempts and changed PR or run metadata block evidence.
The adapter reads at most 100 jobs from one workflow attempt; incomplete
responses fail closed.
Required jobs are explicit per attempt, not inferred from workflow names or
the aggregate run result.
A caller using multiple required workflows must observe each separately.

The worktree identity reader checks the authenticated GitHub CLI account and
pull-request metadata again after resolving the head tree.
It exposes a point-in-time comparison with the last local observation, not
a durable receipt.
Neither the identity reader nor the job adapter establishes reviewer
authority or obtains trusted runner checkout provenance.
Matching claims establish consistency only, not that a runner tested the
claimed object.
It does not fetch Git objects, perform network writes, or grant merge
authority.
A successful read is a point-in-time observation, not an atomic guarantee
that the base remains current.
Durable review/worktree identity and a server-enforced exact-base merge
operation remain separate requirements for live integration.

[workflow runs]: https://docs.github.com/en/rest/actions/workflow-runs
[workflow jobs]: https://docs.github.com/en/rest/actions/workflow-jobs

The [base policy reader](../../../../../crates/core/src/github_evidence/policy.rs)
combines classic protection and applicable branch rules. Its observations
are outside the `Report` transition. Neither a policy observation nor a
reported head check can issue a typed permit. The reader tests cover changes
to visibility, account, tree, policy and ref between observations.

[Verified job bindings](../../../../../crates/core/src/github_evidence/verified.rs)
verify hosted checkout provenance separately from the read-only `inspect`
result. This is still outside `Queue::record`. The positive replay uses a
mock attestation verifier, not a claim that the project's existing CI issues
signed checkout manifests. A real attestation requires a trusted workflow.
