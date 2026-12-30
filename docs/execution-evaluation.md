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
5. Record success, regressions and reproducibility per trial, then report paired wall time, tokens, cost, tool calls and peak memory.
6. Unblind after verification, report missing and terminated runs and preserve the trial matrix for reproduction.

Use representative maintenance, feature and performance tasks with independently reproducible checks.
Keep approval and audit records outside model-editable memory.
The shell-first adapter should offer one Bash interface inside the shared boundary, with the same broker enforcing limits and wall-time accounting as the structured adapter.
The core ties receipts to one in-process registration.
A distributed runner must persist the preregistration and verify the boundary and origin of each receipt.

The first qualification contract requires all trials to pass, a minimum number of distinct fixtures, a configured wall-time improvement in each fixture block and a configurable peak-memory tolerance.
A scope or receipt mismatch, exceeded limit, missing result or failed gate keeps structured tools selected.
The gate is a deterministic release decision for the specific suite.
Broader comparisons should report uncertainty and retain the raw paired results.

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
