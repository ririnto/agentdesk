# Execution strategy and evaluation

AgentDesk defaults to structured tools.
The shell-first preference requires a supported runner and qualifying evidence for the pinned model, effort, harness and runner revisions, fixtures, gates and execution policy.
The Rust core validates a complete set of matched receipts and returns a strategy decision with its reason.
A runner and desktop control are tracked in the [workflow milestone](https://github.com/ririnto/agentdesk/milestone/4).

## Research basis

Freehand reports higher scores than first-party harnesses across 11 tested frontier model and benchmark settings.
On Terminal-Bench 4, the first-party harness led for the three lower-tier models tested.
The controlled GPT-6-astra ablation restored the Codex prompt and tools together, and the paper's other Bash-only baseline also differed in workflow guidance and command timeouts.
Those results support measuring the effect on specific model and task combinations.
AgentDesk has no benchmark results yet.
[Freehand paper, sections 4 and 5 and appendices C, E, G and H](https://arxiv.org/html/2612.02442v2) · [Freehand implementation](https://github.com/microsoft/FreeHand)

## Compare two interfaces

1. Pin a model revision, effort, both harness builds, runner image, workload, verifiers, repetition count, budgets and gates before dispatch.
2. Start each trial in a fresh isolated worktree from the same fixture revision with the same sandbox, permissions, limits, approvals and audit policy.
3. Let the coordinator hold a randomized A/B assignment and send reviewers anonymized artifacts and verifier results.
4. Alternate ABBA and BAAB blocks on the same runner class, with host, cache state and contention recorded.
5. Record success, regressions and reproducibility per trial, then report paired wall time, input and output tokens, cost, tool calls and peak memory.
6. Unblind after verification, report missing and terminated runs and preserve the trial matrix for reproduction.

Use representative maintenance, feature and performance tasks with independently reproducible checks.
Keep approval and audit records outside model-editable memory.
The shell-first adapter should offer one Bash interface inside the shared boundary, with the same broker enforcing limits and wall-time accounting as the structured adapter.
The core ties receipts to one in-process registration.
A distributed runner must persist the preregistration and verify the boundary and origin of each receipt.

The first qualification contract requires all trials to pass, a minimum number of distinct fixtures, a configured wall-time improvement in each fixture block and a configurable peak-memory tolerance.
A scope or receipt mismatch, exceeded limit, missing result or failed gate keeps structured tools selected.
The gate is a deterministic release decision for the specific suite.
Each passing receipt must show that the assigned tool interface was exercised.
Missing usage or billing data cannot stand in for a measured zero cost. Apply
the token limit to combined input and output. For each qualified fixture,
sum time, token counts, cost and calls across each arm's two trials, but
retain the maximum peak memory rather than summing sequential peaks.
Broader comparisons should report uncertainty and retain the raw paired results.

## Native accounting preflight

Use the [native consumer setup](mcp-sharing.md#consumer-check) with the
installed clients, the fixture host and the local development server. To
write a new, private numeric report instead of collecting screenshots:

```sh
unset EVIDENCE_DIR
report_dir="$(mktemp -d)"
AGENTDESK_USAGE_REPORT="$report_dir/usage.json" node tests/native-agents.mjs
cat "$report_dir/usage.json"
```

This exercises native clients against loopback streams, not live models.
The report records client versions, run outcomes, Code Mode evidence and
numeric observations. It excludes messages, tool payloads, environment
values and credentials. The two Direct cases each receive a tool request
and a final response. The fixture replays the actual terminal event twice
to check that one process contributes one aggregate. A conflicting terminal
event or missing completion cannot supply a successful receipt.

| Native event | Synthetic counters | Total |
| --- | --- | ---: |
| Codex 0.180.0 `turn.completed` | 312 input including 48 cached, 64 output including 20 reasoning | 376 |
| Claude Code 2.1.358 `result` | 312 input plus 48 cache reads and 40 cache writes, 64 output | 464 |

`aggregate` covers the supported token fields in that client's terminal
event. It cannot prove every provider response supplied usage. Both clients
can emit zero for missing counters. Treat these as unknown, not measured
zero. `partial` retains available fields. A missing subset need not prevent
an inclusive Codex total, but missing separate Claude input categories do
prevent a total. No usable counters or an interrupted run leaves usage absent.
Claude's `total_cost_usd` is a client estimate, even on loopback. It never
fills the billed `cost_micros` field.

`relay_requests` counts accepted AgentDesk requests before timeline
truncation, including calls without results. A measured zero here is valid.
It is neither a model-response count nor a count of all built-in and external
tools. Total tool calls, billing and peak memory remain unknown. These rows
cannot become qualifying trial receipts.

Keep Direct as the default. A future Code Mode comparison needs the same
supported Codex provider, pinned model, effort, budgets, grants, isolation,
approvals and cache treatment in both arms. A request marker alone does not
establish use. Claude print mode is not an equivalent arm.

## Local synthetic runner

The core's `synthetic_trials` module runs the three fixed source fixtures
through real disposable Git worktrees and independent Rust compiler tests.
The bug and feature verifiers exercise changed and existing behavior.
The performance fixture checks a comparator-call bound, not model speed.
Each baseline must fail the relevant test before the candidate can pass.
Starting with `synthetic-worktree@4`, the baseline must also pass the
existing-behavior check. An unchanged failure (`AssertionFailed`) earns
`Failed`, not `Regressed`. Breaking existing behavior earns `Regressed`
whether the new task passes (`RegressionFailed`) or fails (`BothFailed`).
Compilation failures, timeouts and unavailable verifiers cannot establish
a regression or a pass.
Each arm gets the same trusted replacement. The structured arm writes the file
directly. The shell arm launches Bash without profiles or inherited startup
files and passes the replacement as data to a fixed `printf` command.
It uses `/bin/bash` on Unix and Git for Windows' `bin/bash.exe` under
`Program Files`. Missing Bash stops the batch rather than changing the arm.
No live model, provider credential or network operation is used.

The coordinator holds the assignment and sends an opaque artifact ID, task
identity, source and verifier outcomes to graders, without run order,
strategy labels or resource measurements.
The in-process batch rejects direct known harness label leaks, missing,
duplicate, foreign or incorrect grades, and mismatched synthetic policy claims.
This is not authenticated distributed grading or protection against arbitrary
encoded labels.
The pinned in-process plan, source, fixture commit, revealed order, grade
and measured local elapsed time are retained after complete review.
Interrupted batches fail closed. To preserve partial measurements, pass
`-- --record <new-directory>` to the example below. Choose a new directory
under a private coordinator-owned parent. The runner refuses to reuse one.
It writes the plan and slot matrix to `progress.json` before dispatch and
atomically replaces that file after each measured slot. Checkpoint writes
are outside each timed trial. A controlled stop records the reason in
`stopped` when storage is available. After a crash, inspect the last complete
file. A null measurement means no result was published for that slot, not
that the slot ran for zero time. A null `stopped` does not prove completion.

Keep the checkpoint private. It contains fixture order and timings but not
the arm assignment, source, grades or checkout paths. It cannot resume a
batch, unblind it or qualify a strategy. Only the final graded report on
standard output reveals the assignment.
Model usage, cost, tool calls and peak memory are unavailable, not zero.
The synthetic policy label identifies the local fixture workflow, not an
enforced production sandbox or memory budget.
The runner removes `BASH_ENV` from its subprocesses, including toolchain
wrappers. It also removes inherited Git-specific variables from its Git
subprocesses before setting fixture configuration.
The deadline governs Bash, the compiler and the verifier using elapsed
time from the start of each slot; local Git commands are not interrupted
by this deadline.
This is not a hard process-tree or production sandbox timeout.
The runner accepts only fixed synthetic revisions and trusted source.
Its report cannot produce a qualification, even if all local tests pass.
The live shared execution boundary and provider adapters remain separate.

Run a matched block per fixture and retain the JSON output locally:

```sh
cargo run --locked -p agentdesk-core --example measure_edits
```

The coordinator randomly assigns Bash to A or B before dispatch. It releases
the assignment and timings only after grading all twelve blinded artifacts.
Compare `edit_ns` within a fixture to see the cost of starting Bash and
writing the file. `elapsed_ns` also includes worktree setup and independent
compilation and testing. These times measure fixed operations, not how well
a model would choose or use tools. Missing resource measurements are `null`.

Run the fixture and fault tests locally:

```sh
cargo test --locked -p agentdesk-core synthetic_trials -- --nocapture
```

## Verify coordination before enabling integration

- Give the coordinator strategy, triage and audit responsibilities, and distinguish feature and performance lanes.
- Have isolated builders work independently and use blinded reviewers who did not author the candidate.
- Require reproducible review findings and normally re-scope after one or two review rounds if the candidate still needs substantial revision.
- Serialize integration through reviewable PRs, use batches of up to three where practical and verify core changes alone.
- Bind every applicable Linux, macOS and Windows result to the exact candidate SHA and block on missing, skipped or failing evidence.
- Use deterministic bisect to isolate a failing candidate, then verify the new candidate again through the same gates.
- Check queue invariants with types and tests, use model checking where it fits, and exercise fault injection and deterministic race schedules.
- Read short repository skills from `.agents/skills` at the start of work, keeping goals, principles and review judgments there and enforcing mechanical rules in code.
- Make audit cadence configurable, evaluate guidance changes with blinded A/B and ablation, and retire guidance when evidence shows no lift.
