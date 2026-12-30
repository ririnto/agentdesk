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

const model = path.join(assets, "draft-persistence", "DraftPersistence.tla");
for (const [name, violation] of [
  ["DraftPersistence", null],
  ["WithoutSourceSave", "DuplicateAtomic"],
  ["PublishBeforePersist", "StableAgreement"],
  ["SelectMissing", "ValidSelection"]
]) {
  const result = run("tlaplus", [
    "check", model,
    "--config", path.join(path.dirname(model), `${name}.cfg`),
    "--java-option=-Xmx256m", "--", "-workers", "1", "-noGenerateSpecTE",
    "-metadir", path.join(scratch.path, name)
  ], 60_000);
  const log = `${result.output}${result.diagnostics}`;
  process.stdout.write(log);
  const states = log.match(/([0-9]+) distinct states found, 0 states left on queue\./u);
  const passed = result.status === 0 && states !== null && Number(states[1]) > 1;
  const rejected = result.status === 12 && log.includes(`Invariant ${violation} is violated.`);
  if (violation === null ? !passed : !rejected) {
    throw new Error(`Unexpected TLC result for ${name}: ${result.status}`);
  }
}

const proof = path.join(assets, "session-drafts");
const mutated = path.join(scratch.path, "without-source-save");
cpSync(proof, mutated, { recursive: true, filter: (file) => path.basename(file) !== ".lake" });
const source = path.join(mutated, "SessionDrafts.lean");
const original = readFileSync(source, "utf8");
const broken = original.replace("let saved := save state text", "let saved := state");
if (broken === original) {
  throw new Error("The duplicate source-save mutation no longer applies.");
}
writeFileSync(source, broken);
for (const [project, expected] of [[proof, "passed"], [mutated, "failed"]]) {
  const result = run("lean-verify", ["--project", project], 180_000);
  const evidence = JSON.parse(result.output);
  if (result.status !== (expected === "passed" ? 0 : 1) || evidence.status !== expected ||
      (expected === "failed" && !evidence.output?.includes("unsolved goals"))) {
    throw new Error(`Unexpected Lean result: ${result.output}${result.diagnostics}`);
  }
  console.log(expected === "passed" ? "Lean accepted the draft invariants." : "Lean rejected removing the source save.");
}
