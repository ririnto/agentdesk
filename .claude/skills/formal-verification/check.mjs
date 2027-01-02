import { spawnSync } from "node:child_process";
import { cpSync, mkdtempDisposableSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

const assets = path.join(import.meta.dirname, "assets");
using scratch = mkdtempDisposableSync(path.join(tmpdir(), "agentdesk-formal-"));

const run = (command, args, timeout) => {
  const result = spawnSync(command, args, {
    encoding: "utf8",
    timeout,
    maxBuffer: 8 * 1024 * 1024
  });
  if (result.error || result.signal) {
    throw new Error(`${command} did not finish: ${result.error ?? result.signal}`);
  }
  return { status: result.status, output: result.stdout, diagnostics: result.stderr };
};

for (const [directory, module, name, violation] of [
  ["session-archive", "SessionArchive", "SessionArchive", null],
  ["session-archive", "SessionArchive", "SkipVerify", "Lossless"],
  ["session-archive", "SessionArchive", "LoseActive", "Lossless"],
  ["session-archive", "SessionArchive", "IgnoreRevision", "Fresh"],
  ["mcp-leases", "McpLeases", "McpLeases", null],
  ["mcp-leases", "McpLeases", "CarryGrants", "FreshGrants"],
  ["draft-persistence", "DraftPersistence", "DraftPersistence", null],
  ["draft-persistence", "DraftPersistence", "WithoutSourceSave", "DuplicateAtomic"],
  ["draft-persistence", "DraftPersistence", "PublishBeforePersist", "StableAgreement"],
  ["draft-persistence", "DraftPersistence", "SelectMissing", "ValidSelection"],
  ["merge-queue", "DesktopAdmission", "DesktopAdmission", null],
  ["merge-queue", "DesktopAdmission", "IgnoreRoot", "DistinctActive"],
  ["merge-queue", "DesktopAdmission", "IgnoreDirectory", "DistinctActive"],
  ["merge-queue", "MergeQueue", "MergeQueue", null],
  ["merge-queue", "MergeQueue", "SelfReview", "ActiveCurrent"],
  ["merge-queue", "MergeQueue", "StaleWriter", "FreshWrite"],
  ["merge-queue", "MergeQueue", "StaleReceipt", "ExactReceipts"],
  ["merge-queue", "MergeQueue", "UnauthorizedCheck", "ExactReceipts"],
  ["merge-queue", "MergeQueue", "SimulationPermit", "PermitSafe"],
  ["merge-queue", "MergeQueue", "BatchPermit", "PermitSafe"],
  ["merge-queue", "MergeQueue", "KeepActive", "ActiveCurrent"],
  ["merge-queue", "MergeQueue", "KeepWithdrawn", "ActiveCurrent"],
  ["merge-queue", "MergeQueue", "UnauthorizedMerge", "AuthorizedMerge"],
  ["merge-queue", "MergeQueue", "UnpinnedReplay", "PinnedMode"],
  ["merge-queue", "AtomicRecovery", "AtomicRecovery", null],
  ["merge-queue", "AtomicRecovery", "AtomicRetry", "SingleAcceptance"],
  ["merge-queue", "AtomicRecovery", "AtomicUnfrozen", "FrozenPending"],
  ["merge-queue", "AtomicRecovery", "AtomicWrongEvidence", "AtomicEvidence"],
  ["merge-queue", "AtomicRecovery", "AtomicWrongReceipt", "ExactReceipt"],
  ["merge-queue", "AtomicRecovery", "AtomicRevoked", "AuthorizedRecord"],
  ["merge-queue", "AtomicRecovery", "AtomicForgottenIntent", "MarkerMatches"],
  ["merge-queue", "AtomicRecovery", "AtomicNoBarrier", "DurableBeforeAcceptance"]
]) {
  const model = path.join(assets, directory, `${module}.tla`);
  const result = run("tlaplus", [
    "check", model,
    "--config", path.join(path.dirname(model), `${name}.cfg`),
    "--java-option=-Xmx256m", "--", "-workers", "1", "-noGenerateSpecTE",
    "-metadir", path.join(scratch.path, name)
  ], directory === "merge-queue" ? 180_000 : 60_000);
  const log = `${result.output}${result.diagnostics}`;
  process.stdout.write(log);
  const states = log.match(/([0-9]+) distinct states found, 0 states left on queue\./u);
  const passed = result.status === 0 && states !== null && Number(states[1]) > 1;
  const rejected = result.status === 12 && log.includes(`Invariant ${violation} is violated.`);
  if (violation === null ? !passed : !rejected) {
    throw new Error(`Unexpected TLC result for ${name}: ${result.status}`);
  }
}

for (const [directory, module, mutations] of [
  ["session-archive", "SessionArchive", [
    ["stale-archive", "old.revision = expected ∧ !cancelled", "!cancelled"],
    ["unchecked-archive", "reopen decode candidate = reopen decode old then", "True then"]
  ]],
  ["mcp-leases", "McpLeases", [
    ["inherited-permission", "allowed := false", "allowed := true"]
  ]],
  ["session-drafts", "SessionDrafts", [
    ["without-source-save", "let saved := save state text", "let saved := state"]
  ]],
  ["merge-queue", "MergeQueue", [
    ["stale-writer", "if current = expected ∧ persisted then", "if persisted then"],
    ["unchecked-root", "prior.1 != checkout.1 && prior.2 != checkout.2", "prior.2 != checkout.2"],
    ["unchecked-directory", "prior.1 != checkout.1 && prior.2 != checkout.2", "prior.1 != checkout.1"],
    ["unchecked-admission-identity", "observed binding.1 == some binding.2", "(observed binding.1).isSome"],
    ["keep-withdrawn", "{ state with active := none }", "state"],
    ["simulation-permit", "if state.mode = .live then", "if True then"],
    ["unauthorized-observation", "actor == policy.coordinator", "true"],
    ["unpinned-mode", "initialPolicy = requestedPolicy ∧ initialMode = requestedMode ∧ initialBase = requestedBase)", "initialPolicy = requestedPolicy ∧ initialBase = requestedBase)"],
    ["unchecked-recovery-intent", "decide (receipt.intent = pending ∧ authority = pending.provider", "decide (authority = pending.provider"],
    ["unchecked-recovery-authority", "receipt.intent = pending ∧ authority = pending.provider ∧\n    receipt.authenticated", "receipt.intent = pending ∧ receipt.authenticated"],
    ["unchecked-recovery-tree", "receipt.tree = pending.tree ∧ verifiedTree = pending.tree)", "receipt.tree = pending.tree)"],
    ["replay-dispatch", "durable = true ∧ armed = true ∧ calls = 0)", "durable = true ∧ calls = 0)"],
    ["without-durable-barrier", "durable = true ∧ armed = true ∧ calls = 0)", "armed = true ∧ calls = 0)"],
    ["unchecked-intent-marker", "decide (marker = payload)", "true"]
  ]]
]) {
  const proof = path.join(assets, directory);
  const baseline = run("lean-verify", ["--project", proof], 180_000);
  const evidence = JSON.parse(baseline.output);
  if (baseline.status !== 0 || evidence.status !== "passed") {
    throw new Error(`Unexpected Lean baseline: ${baseline.output}${baseline.diagnostics}`);
  }
  console.log(`Lean accepted ${module}.`);
  for (const [name, before, after] of mutations) {
    const mutated = path.join(scratch.path, name);
    cpSync(proof, mutated, { recursive: true, filter: (file) => path.basename(file) !== ".lake" });
    const source = path.join(mutated, `${module}.lean`);
    const original = readFileSync(source, "utf8");
    const broken = original.replace(before, after);
    if (broken === original) {
      throw new Error(`The ${name} mutation no longer applies.`);
    }
    writeFileSync(source, broken);
    const result = run("lean-verify", ["--project", mutated], 180_000);
    const rejected = JSON.parse(result.output);
    const diagnostic = name === "unpinned-mode" || name.startsWith("unchecked-recovery-") || name === "replay-dispatch" || name === "unchecked-intent-marker" || name === "without-durable-barrier" ? "Type mismatch"
      : name === "unchecked-admission-identity" ? "simp_all made no progress" : "unsolved goals";
    if (result.status !== 1 || rejected.status !== "failed" || !rejected.output?.includes(diagnostic)) {
      throw new Error(`Unexpected Lean result for ${name}: ${result.output}${result.diagnostics}`);
    }
    console.log(`Lean rejected ${name}.`);
  }
}
