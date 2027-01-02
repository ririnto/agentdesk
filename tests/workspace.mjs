import { exerciseManagedMcp, exerciseCompactMcp } from "./managed-mcp.mjs";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { spawn, execFileSync } from "node:child_process";
import { mkdtemp, readFile, realpath, writeFile, mkdir, symlink, link, copyFile } from "node:fs/promises";
import { createInterface } from "node:readline";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";

import { chromium } from "playwright";
const fixture = await mkdtemp(join(tmpdir(), "agentdesk-synthetic-"));
const state = join(fixture, "state");
const readinessFixture = join(fixture, "readiness");
const evidence = process.env.EVIDENCE_DIR || join(fixture, "evidence");
await mkdir(evidence, { recursive: true });
const atlas = join(fixture, "atlas");
const orbit = join(fixture, "orbit");
const linked = join(fixture, "atlas-review");
const launchers = join(fixture, "fixture-bin");
const launcherFiles = [
  ["Codex", "codex"], ["Claude Code", "claude"], ["OpenCode", "opencode"], ["Freehand", "freehand"],
].map(([name, command]) => ({
  name, path: join(launchers, process.platform === "win32" ? command + ".cmd" : command),
}));
await mkdir(launchers);
for (const launcher of launcherFiles) {
  const body = process.platform === "win32"
    ? '@echo ran > "%~f0.executed"\r\n'
    : '#!/bin/sh\nprintf ran > "$0.executed"\n';
  await writeFile(launcher.path, body, { mode: 0o755 });
}
execFileSync("git", ["init", "-q", "-b", "main", atlas]);
execFileSync("git", [
  "-C", atlas, "-c", "user.name=AgentDesk Fixture", "-c", "user.email=fixture@example.invalid",
  "-c", "commit.gpgsign=false", "commit", "-qm", "Initial fixture", "--allow-empty"
]);
execFileSync("git", ["-C", atlas, "worktree", "add", "-qb", "review", linked]);
execFileSync("git", ["-C", atlas, "branch", "tracking"]);
execFileSync("git", ["-C", atlas, "branch", "--set-upstream-to=tracking", "main"]);
await writeFile(join(linked, "previous guide.txt"), "Fictional guide\n");
execFileSync("git", ["-C", linked, "add", "previous guide.txt"]);
execFileSync("git", [
  "-C", linked, "-c", "user.name=AgentDesk Fixture", "-c", "user.email=fixture@example.invalid",
  "commit", "--no-gpg-sign", "-qm", "Prepare linked review", "--allow-empty"
]);
execFileSync("git", ["init", "-q", "-b", "docs", orbit]);
await writeFile(join(orbit, "sample.txt"), "Fictional guide\n");
const githubFixture = join(launchers, process.platform === "win32" ? "gh.exe" : "gh");
await copyFile(process.platform === "win32" ? "target/debug/examples/fixture_host.exe" : "target/debug/examples/fixture_host", githubFixture);
const gitIdentity = path => ["HEAD", "HEAD^{tree}"].map(ref =>
  execFileSync("git", ["-C", path, "rev-parse", ref], { encoding: "utf8" }).trim());
const [fixtureHead, fixtureTree] = gitIdentity(atlas);
const [fixtureOtherHead, fixtureOtherTree] = gitIdentity(linked);
execFileSync("target/debug/examples/fixture_host", [state, "--simulate-review"], {
  env: {...process.env, AGENTDESK_FIXTURE_HEAD: fixtureHead, AGENTDESK_FIXTURE_TREE: fixtureTree,
    AGENTDESK_FIXTURE_OTHER_HEAD: fixtureOtherHead }
});
const url = process.env.AGENTDESK_FIXTURE_URL || "http://127.0.0.1:1420/";
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM_BINARY,
  args: ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"]
});

async function buttonDescriptions(page, name) {
  const session = await page.context().newCDPSession(page);
  try {
    const {nodes} = await session.send("Accessibility.getFullAXTree");
    return nodes.filter(node => node.role?.value === "button" && node.name?.value === name)
      .map(node => node.description?.value);
  } finally {
    await session.detach();
  }
}

function startHost(locale, profile = state, identity = {}) {
  const child = spawn("target/debug/examples/fixture_host", [profile, locale], {
    stdio: ["pipe", "pipe", "inherit"],
    env: { ...process.env, PATH: [launchers, process.env.PATH].filter(Boolean).join(delimiter),
      AGENTDESK_FIXTURE_HEAD: fixtureHead, AGENTDESK_FIXTURE_TREE: fixtureTree,
      AGENTDESK_FIXTURE_OTHER_HEAD: fixtureOtherHead, AGENTDESK_FIXTURE_OTHER_TREE: fixtureOtherTree,
      AGENTDESK_FIXTURE_READINESS: readinessFixture, ...identity }
  });
  const lines = createInterface({ input: child.stdout });
  const pending = [];
  let resolveProviderPort;
  const providerPort = new Promise(resolve => { resolveProviderPort = resolve; });
  lines.on("line", line => {
    const result = JSON.parse(line);
    if ("catalogPort" in result) { resolveProviderPort(result.catalogPort); return; }
    const { resolve, reject } = pending.shift();
    if ("Ok" in result) resolve(result.Ok);
    else reject(new Error(result.Err));
  });
  child.on("exit", () => {
    for (const item of pending) item.reject(new Error("Fixture host exited"));
  });
  return {
    providerPort,
    send: request => new Promise((resolve, reject) => {
      pending.push({ resolve, reject });
      child.stdin.write(JSON.stringify(request) + "\n");
    }),
    close: () => child.stdin.end()
  };
}

async function newPage(host, viewport, withoutWebGL = false, deviceScaleFactor = 1) {
  const page = await browser.newPage({ viewport, deviceScaleFactor });
  await page.exposeFunction("agentDeskFixtureResult", async request => {
    try { return {Ok:await host.send(request)}; }
    catch (error) { return {Err:error.message}; }
  });
  await page.addInitScript(({ withoutWebGL }) => {
    window.agentDeskFixture = async request => {
      const result = await window.agentDeskFixtureResult(request);
      if ("Err" in result) throw result.Err;
      return result.Ok;
    };
    window.agentDeskWebGLRequests = 0;
    const getContext = HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext = function (kind, ...args) {
      if (kind === "webgl2") {
        window.agentDeskWebGLRequests += 1;
        if (withoutWebGL) return null;
      }
      return getContext.call(this, kind, ...args);
    };
  }, { withoutWebGL });
  await page.goto(url);
  return page;
}

async function verifyWorkflowBlockers(panel, label, repositoryLabel, instruction, policyName, policyRegion) {
  const path = ".github/workflows/quality.yml";
  const identities = [
    [80, "refs/heads/main"], [81, "refs/heads/main"],
    [80, "refs/heads/release", fixtureHead], [80, "refs/heads/release", fixtureOtherHead],
  ];
  for (const [repository, ref, sha] of identities) {
    const name = [`${label}: ${path}`, `${repositoryLabel}: ${repository}`, ref, sha].filter(Boolean).join(" · ");
    const summary = panel.getByText(name, {exact:true});
    await summary.press("Enter", {timeout:5000});
    const evidence = panel.getByRole("region", {name, exact:true});
    await evidence.getByText(instruction, {exact:true}).waitFor();
    await evidence.getByRole("button", {name:policyName}).press("Enter");
    const rows = policyRegion.getByRole("listitem").filter({hasText:path})
      .filter({hasText:`${repositoryLabel}: ${repository}`}).filter({hasText:ref});
    const row = sha ? rows.filter({hasText:sha}) : rows;
    assert.ok(await row.evaluate(element => element === document.activeElement));
    await summary.press("Enter");
    await evidence.waitFor({state:"hidden"});
  }
}

async function documentBounds(locator) {
  return locator.evaluate(element => {
    const { x, y, width, height } = element.getBoundingClientRect();
    return { x: x + window.scrollX, y: y + window.scrollY, width, height };
  });
}

async function selectInventory(page, button, file) {
  const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button.press("Enter")]);
  await chooser.setFiles(file);
}

let host = startHost("fr-FR");
try {
  let audits = 0;
  let holdAudit;
  let holdIdentity;
  let failAudit = false;
  const auditFixture = {send: async request => {
    const result = await host.send(request);
    if (request.kind === "observe_pull_identity" && holdIdentity) await holdIdentity.promise;
    if (request.kind === "audit_pull_history") {
      audits++;
      if (failAudit) throw new Error("Fixture could not deliver audit");
      if (holdAudit) await holdAudit.promise;
    }
    return result;
  }};
  const page = await newPage(auditFixture, { width: 1280, height: 800 });
  const settings = page.getByRole("button", { name: "Settings", exact: true });
  const initialHeader = await documentBounds(page.locator(".bar"));
  await settings.press("Enter");
  const settingsDialog = page.getByRole("dialog", { name: "Settings" });
  await settingsDialog.waitFor();
  assert.deepEqual(await documentBounds(page.locator(".bar")), initialHeader);
  assert.ok(await settingsDialog.evaluate(dialog => dialog.contains(document.activeElement)));
  const checkLaunchers = page.getByRole("button", { name: "Check agent launchers" }).and(page.locator('[aria-disabled="false"]'));
  const launcherEvidence = page.getByRole("list", { name: "Launcher evidence" });
  await checkLaunchers.waitFor();
  assert.equal(await launcherEvidence.getByText("Not checked", { exact: true }).count(), launcherFiles.length);
  const beforeCheck = await checkLaunchers.boundingBox();
  assert.ok(beforeCheck);
  await checkLaunchers.press("Enter");
  for (const launcher of launcherFiles) {
    const row = launcherEvidence.getByRole("listitem").filter({ has: page.getByText(launcher.name, { exact: true }) });
    await row.getByText("Found on PATH", { exact: true }).waitFor();
    assert.ok((await row.locator("code").textContent())?.endsWith(await realpath(launcher.path)));
    await assert.rejects(readFile(launcher.path + ".executed"), { code: "ENOENT" });
  }
  assert.equal((await checkLaunchers.boundingBox())?.x, beforeCheck.x);
  assert.ok(await checkLaunchers.evaluate(button => button === document.activeElement));
  await settingsDialog.screenshot({ path: join(evidence, "launcher-discovery-en.png") });
  await page.keyboard.press("Escape");
  await settingsDialog.waitFor({ state: "hidden" });
  assert.ok(await settings.evaluate(button => button === document.activeElement));
  const inventoryFile = join(fixture, "codex-inventory.json");
  const missingFile = join(fixture, "invalid-inventory.json");
  const duplicateFile = join(fixture, "duplicate-inventory.json");
  const oversizedFile = join(fixture, "large-inventory.json");
  const invalidEncoding = join(fixture, "invalid-encoding.json");
  const pluginEntry = (name, installed, enabled, source) => ({
    pluginId: `${name}@fixture-market`, name, marketplaceName: "fixture-market",
    version: "1.2.3", installed, enabled, source, installPolicy: "AVAILABLE", authPolicy: "ON_USE",
  });
  const localPlugin = pluginEntry("review", true, false, { source: "local", path: launchers + "/codex" });
  const remotePlugin = pluginEntry("notes", true, true, { source: "git", url: "https://user:fixture-secret@example.test/plugin?token=fixture-secret" });
  const availablePlugins = Array.from({ length: 21 }, (_, index) =>
    pluginEntry(`catalog-${index}`, false, false, { source: "remote", id: "fixture-private-id" }));
  await writeFile(inventoryFile, JSON.stringify({ installed: [localPlugin, remotePlugin], available: availablePlugins }));
  await writeFile(missingFile, "{");
  await writeFile(duplicateFile, JSON.stringify({ installed: [localPlugin, localPlugin], available: [] }));
  await writeFile(oversizedFile, " ".repeat(1024 * 1024 + 1));
  await writeFile(invalidEncoding, Buffer.from([0xff]));
  const claudeManifestFile = join(fixture, "claude-plugin.json");
  const claudeList = join(fixture, "claude-installed.json");
  await writeFile(claudeList, JSON.stringify([
    { id: "atlas@studio", version: "1.0", enabled: true, projectEnabled: false, scope: "project", projectPath: "/private-first", mcpServers: { secret: { command: "private-command" } } },
    { id: "atlas@studio", version: "1.1", enabled: false, projectEnabled: true, scope: "project", projectPath: "/private-second" },
    { id: "orbit@studio", version: "2.0", enabled: true, scope: "user", installPath: "/private-home" }
  ]));
  await writeFile(claudeManifestFile, JSON.stringify({name:"fixture-plugin",version:"1.2.3",skills:["./skills/"],commands:{about:{content:"fixture-private-command"}},agents:"./agents/reviewer.md",hooks:{PostToolUse:[{hooks:[{type:"command",command:"echo fixture-private-hook"}]}]},mcpServers:{example:{command:"echo",args:["fixture-private-mcp"]}}}));
  const portableManifestFile = join(fixture, "portable-plugin.json");
  await writeFile(portableManifestFile, JSON.stringify({$schema:"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json",name:"portable-fixture"}));
  await page.getByRole("button", { name: "Plugins", exact: true }).press("Enter");
  const plugins = page.getByRole("region", { name: "Plugin inventory" });
  const chooseInventory = plugins.getByRole("button", { name: "Choose Codex inventory or marketplace JSON" });
  await plugins.getByText("Choose a folder or JSON file to inspect.", { exact: true }).waitFor();
  const packageRoot = join(await realpath(fixture), "package");
  await mkdir(join(packageRoot, "skills", "report"), { recursive: true });
  await writeFile(join(packageRoot, "skills", "report", "SKILL.md"), "---\nname: report\ndescription: Inspect a fixture\n---\nprivate-body");
  await writeFile(join(packageRoot, "plugin.json"), JSON.stringify({ $schema: "https://agent-plugins.org/schemas/1.1.0/plugin.schema.json", name: "reports", extensions: { "com.openai": { apps: "./private-app.json" } } }));
  await writeFile(join(packageRoot, "mcp.json"), JSON.stringify({$schema: "https://agent-plugins.org/schemas/1.1.0/mcp.schema.json", mcpServers: { example: { type: "stdio", command: launcherFiles[0].path } }}));
  const packageInput = plugins.getByRole("textbox", { name: "Plugin folder (absolute path)" });
  const sharedMarket = await realpath("tests/fixtures/shared-market");
  const inspectMarket = plugins.getByRole("button", {name:"Inspect shared marketplace"});
  await packageInput.fill(sharedMarket);
  await inspectMarket.press("Enter", {timeout:4000});
  await plugins.getByText("notes · Agent Plugins 1.0.0").waitFor();
  await page.waitForFunction(() => document.activeElement?.getAttribute("aria-label") === "Plugin folder (absolute path)");
  await plugins.getByText("Install with a CLI", {exact:true}).press("Enter");
  await plugins.getByText("codex plugin add notes@desk-local", {exact:true}).waitFor();
  await plugins.getByText("claude plugin install notes@desk-local", {exact:true}).waitFor();
  assert.ok(!(await plugins.innerText()).includes(sharedMarket));
  await plugins.screenshot({path:join(evidence,"shared-market-en.png")});
  await packageInput.fill(packageRoot);
  await inspectMarket.press("Enter");
  await plugins.getByRole("alert").filter({hasText:"one shared catalog"}).waitFor();
  assert.equal(await plugins.getByText("Install with a CLI").count(),0);
  const dual = join(await realpath(fixture), "two-native-manifests");
  for (const provider of ["codex", "claude"]) {
    const dir = join(dual, `.${provider}-plugin`);
    await mkdir(dir, {recursive:true});
    await writeFile(join(dir, "plugin.json"), JSON.stringify({name:`study-${provider}`,version:"1.0.0"}));
  }
  await packageInput.fill(dual);
  await packageInput.press("Enter");
  await plugins.getByRole("alert").waitFor();
  await plugins.getByLabel("Native fallback").selectOption("codex");
  await packageInput.fill(dual);
  await packageInput.press("Enter");
  await plugins.getByText("study-codex", {exact:true}).waitFor();
  await plugins.screenshot({ path: join(evidence, "native-codex-en.png") });
  await packageInput.fill(packageRoot);
  await packageInput.press("Enter");
  await plugins.getByText("Inline Codex settings").waitFor();
  assert.deepEqual(await plugins.locator("dd").allTextContents(), ["1", "1", "0"]);
  assert.ok(!(await plugins.textContent()).includes("private-"));
  assert.equal(await packageInput.inputValue(), "");
  await plugins.screenshot({ path: join(evidence, "portable-en.png") });
  await packageInput.fill(join(packageRoot, "skills"));
  await packageInput.press("Enter");
  await plugins.getByRole("alert").waitFor();
  assert.equal(await plugins.getByText("Inline Codex settings").count(), 0);

  await page.getByRole("button", { name: "Provider catalog", exact: true }).press("Enter");
  const provider = page.getByRole("region", { name: "Codex catalog" });
  const readCatalog = provider.getByRole("button", { name: "Read local catalog" });
  const portInput = provider.getByLabel("Local server port");
  const consent = provider.getByRole("checkbox", { name: "I trust this endpoint and understand the server may use its existing account, settings, and network access." });
  await readCatalog.waitFor();
  assert.ok(await readCatalog.isDisabled());
  await portInput.fill(String(await host.providerPort));
  assert.ok(await readCatalog.isDisabled());
  await consent.check();
  assert.ok(await readCatalog.isEnabled());
  await portInput.fill("0");
  assert.ok(await readCatalog.isDisabled());
  await portInput.fill(String(await host.providerPort));
  assert.ok(!(await consent.isChecked()));
  await consent.check();
  await readCatalog.press("Enter");
  await provider.getByText("Provider-reported metadata · effective authorization and runtime unverified").waitFor();
  await provider.getByText("Some marketplaces could not be loaded.").waitFor();
  const providerEntry = provider.getByRole("listitem").filter({hasText:"review@local"});
  await providerEntry.getByText("2.0.0", { exact: true }).waitFor();
  await providerEntry.getByText("1.0.0", { exact: true }).waitFor();
  await providerEntry.getByText("Reported installed", { exact: true }).waitFor();
  await providerEntry.getByText("Reported disabled", { exact: true }).waitFor();
  await providerEntry.getByText("Versions differ; update unverified", {exact:true}).waitFor();
  await providerEntry.getByText("Workspace setting", {exact:true}).waitFor();
  await providerEntry.getByText("Update requirements").press("Enter");
  await providerEntry.getByText("Required", {exact:true}).waitFor();
  await providerEntry.getByText("Eligibility unverified.").waitFor();
  await providerEntry.getByText("Reading the catalog does not authorize changes.", {exact:false}).waitFor();
  assert.ok(!(await consent.isChecked()));
  const installationTime = providerEntry.locator("time");
  assert.equal(await installationTime.getAttribute("datetime"), "2026-01-01T00:00:00.000Z");
  assert.ok((await installationTime.innerText()).length > 0);
  const notesEntry = provider.getByRole("listitem").filter({hasText:"notes@local"});
  await notesEntry.getByText("Versions match", {exact:true}).waitFor();
  await notesEntry.getByText("Implicit canonical app", {exact:true}).waitFor();
  await notesEntry.getByText("Update requirements").press("Enter");
  await notesEntry.getByText("Not required", {exact:true}).waitFor();
  await notesEntry.getByText("Versions match. Update eligibility is unverified.").waitFor();
  assert.equal(await notesEntry.locator("time").count(), 0);
  const unknownEntry = provider.getByRole("listitem").filter({hasText:"unknown@local"});
  await unknownEntry.getByText("Not recognized", {exact:true}).waitFor();
  assert.equal(await unknownEntry.locator("time").count(), 0);
  await provider.getByRole("listitem").filter({hasText:"unknown@local"}).getByText("Version evidence unavailable", {exact:true}).waitFor();
  await unknownEntry.getByText("Update requirements").press("Enter");
  await unknownEntry.locator("details").getByText("Not reported", {exact:true}).waitFor();
  await provider.screenshot({path:join(evidence,"provider-version-states-en.png")});
  await portInput.fill("0");
  await providerEntry.getByText("The endpoint changed. Read the catalog again.").waitFor();
  assert.equal(await provider.getByText("Update requirements").count(),0);
  await portInput.fill(String(await host.providerPort));
  await provider.getByRole("button",{name:"Different · 1"}).press("Enter");
  assert.equal(await provider.getByRole("listitem").count(),1);
  await providerEntry.getByText("Versions differ; update unverified", {exact:true}).waitFor();

  assert.ok(!(await provider.textContent()).includes("fixture-private-marker"));
  assert.ok(await readCatalog.isDisabled());
  const inspectPlugin = provider.getByRole("button", {name:"Inspect plugin: review@local"});
  assert.ok(await inspectPlugin.isDisabled());
  await consent.check();
  await inspectPlugin.press("Enter");
  const pluginDetails = provider.getByRole("region", {name:"Plugin component details"});
  await pluginDetails.waitFor();
  assert.ok(await pluginDetails.evaluate(region => region === document.activeElement));
  await pluginDetails.getByText("review:inspect", {exact:true}).waitFor();
  await pluginDetails.getByText("fixture-docs", {exact:true}).waitFor();
  await pluginDetails.getByText("preToolUse", {exact:true}).waitFor();
  assert.ok(!(await pluginDetails.textContent()).includes("fixture-private-marker"));
  assert.ok(await inspectPlugin.isDisabled());
  await pluginDetails.screenshot({path: join(evidence, "provider-plugin-details-en.png")});
  await provider.screenshot({path: join(evidence, "provider-catalog-en.png")});
  await page.keyboard.press("Tab");
  const returnToConsent = pluginDetails.getByRole("button", { name: "Back to consent" });
  assert.ok(await returnToConsent.evaluate(button => button === document.activeElement));
  await page.keyboard.press("Enter");
  assert.ok(await consent.evaluate(input => input === document.activeElement && !input.checked));
  assert.equal(await pluginDetails.count(), 0);
  await provider.getByRole("button", {name: "All · 3"}).press("Enter");
  await consent.check();
  await provider.getByRole("button", {name: "Inspect plugin: notes@local"}).press("Enter");
  await pluginDetails.getByRole("alert").waitFor();
  await pluginDetails.getByText(/Plugin evidence conflicts/).waitFor();
  assert.equal(await providerEntry.count(), 0);
  assert.ok(await pluginDetails.evaluate(region => region === document.activeElement));
  assert.ok(!(await pluginDetails.textContent()).includes("fixture-docs"));
  assert.ok(!(await pluginDetails.textContent()).includes("fixture-private-marker"));
  await consent.check();
  await readCatalog.press("Enter");
  await providerEntry.waitFor();
  assert.equal(await pluginDetails.count(),0);
  await provider.getByRole("button", {name:"Clear observed catalog"}).press("Enter");
  await provider.getByText("No catalog has been observed.").waitFor();
  const remoteCatalog = provider.getByRole("button", {name: "Read curated remote catalog"});
  assert.ok(await remoteCatalog.isDisabled());
  await consent.check();
  await remoteCatalog.press("Enter");
  const curated = provider.getByRole("listitem").filter({hasText:"review@openai-curated-remote"});
  await curated.getByText("Reported unavailable", {exact:true}).waitFor();
  await curated.getByText("Required app unavailable", {exact:true}).waitFor({timeout: 5000});
  await curated.getByText("Reported not installed", {exact:true}).waitFor();
  await curated.getByText("Not installed", {exact:true}).waitFor();
  await curated.getByText("Install requirements").press("Enter");
  await curated.getByText("Provider policy blocks this package.").waitFor();
  const remoteInspect = curated.getByRole("button", {name:/Inspect plugin:/});
  assert.ok(await remoteInspect.isDisabled());
  await provider.getByText("Curated remote catalog", {exact:true}).waitFor();
  await consent.check();
  await remoteInspect.press("Enter");
  await pluginDetails.getByText("remote-check", {exact:true}).waitFor();
  await pluginDetails.getByText("remote-docs", {exact:true}).waitFor();
  assert.ok(await pluginDetails.evaluate(region => region === document.activeElement));
  assert.ok(!(await pluginDetails.textContent()).includes("fixture-docs"));
  await returnToConsent.press("Enter");
  assert.ok(await consent.evaluate(input => input === document.activeElement && !input.checked));
  await consent.check();
  await provider.getByRole("button", {name:"Try default discovery"}).press("Enter");
  await provider.getByText("Curated remote · default discovery", {exact:true}).waitFor();
  assert.equal(await provider.getByText("review@local", {exact:true}).count(),0);
  await consent.check();
  await remoteInspect.press("Enter");
  await pluginDetails.getByText("remote-docs", {exact:true}).waitFor();
  assert.ok(!(await provider.textContent()).includes("fixture-private-marker"));
  assert.ok(await remoteCatalog.isDisabled());
  await provider.screenshot({path: join(evidence, "provider-remote-catalog-en.png")});
  await provider.getByRole("button", {name:"Clear observed catalog"}).press("Enter");
  await provider.getByText("No catalog has been observed.").waitFor();
  const readSkills = provider.getByRole("button", {name:"Read provider skills"});
  assert.ok(await readSkills.isDisabled());
  await consent.check();
  await readSkills.press("Enter");
  const providerSkills = provider.getByRole("region", {name:"Provider skills · server default scope"});
  await providerSkills.getByText("Some provider skills could not be loaded.").waitFor();
  const review = providerSkills.getByRole("listitem").filter({hasText:"review@local"});
  await review.getByText("Repository", {exact:true}).waitFor();
  await review.getByText("Reported disabled", {exact:true}).waitFor();
  assert.ok(!(await providerSkills.textContent()).includes("fixture-private-marker"));
  assert.ok(await readSkills.isDisabled());
  assert.equal(await providerSkills.getByRole("listitem").count(), 20);
  await providerSkills.getByText("1–20 of 21 skills", {exact:true}).waitFor();
  await providerSkills.getByRole("button", {name:"Next skills",exact:true}).press("Enter");
  await providerSkills.getByText("skill-20", {exact:true}).waitFor();
  await providerSkills.getByText("21–21 of 21 skills", {exact:true}).waitFor();
  await providerSkills.getByRole("searchbox").fill("review");
  await review.getByText("Repository", {exact:true}).waitFor();
  assert.equal(await providerSkills.getByRole("listitem").count(), 1);
  await providerSkills.screenshot({path: join(evidence, "provider-skills-en.png")});
  await providerSkills.getByRole("button", {name:"Clear observed skills"}).press("Enter");
  await providerSkills.waitFor({state:"hidden"});
  const subagents = provider.getByRole("region", { name: "Observed subagents" });
  const subagentRead = subagents.getByRole("button", { name: "Read direct children" });
  const parentInput = subagents.getByLabel("Parent thread ID");
  const subagentConsent = subagents.getByRole("checkbox");
  assert.ok(await subagentRead.isDisabled());
  await parentInput.fill("11111111-2222-4333-8444-555555555555");
  assert.ok(await subagentRead.isDisabled());
  await subagentConsent.check();
  await subagentRead.press("Enter");
  const reviewer = subagents.getByRole("listitem").filter({has:page.getByText("Reviewer",{exact:true})});
  const builder = subagents.getByRole("listitem").filter({has:page.getByText("Builder",{exact:true})});
  await reviewer.getByText("Waiting for approval", {exact:false}).waitFor();
  await reviewer.getByText("fixture/model", {exact:true}).waitFor();
  await builder.getByText("Not loaded", {exact:true}).waitFor();
  await subagents.getByText("The result is partial. More direct children may exist.").waitFor();
  const lifecycle = subagents.getByLabel("Observed lifecycle");
  const lifecycleCount = async (label) => lifecycle.getByText(label, {exact:true}).locator("..").locator("dd").textContent();
  assert.equal(await lifecycleCount("Children on this page"), "4");
  assert.equal(await lifecycleCount("Active"), "1");
  assert.equal(await lifecycleCount("Waiting for approval"), "1");
  assert.equal(await lifecycleCount("Waiting for input"), "1");
  assert.equal(await lifecycleCount("Not loaded"), "1");
  assert.equal(await lifecycleCount("System error"), "1");
  assert.equal(await lifecycleCount("Unknown"), "1");
  assert.equal(await lifecycleCount("Session runtime limit"), "Not reported");
  assert.equal(await lifecycleCount("Terminal outcome"), "Not reported");

  assert.ok(!(await subagents.textContent()).includes("fixture-private-marker"));
  await subagents.screenshot({path:join(evidence,"subagents-en.png")});
  await reviewer.getByRole("button", {name:"Inspect children of Reviewer"}).press("Enter");
  assert.equal(await parentInput.inputValue(), "22222222-2222-4333-8444-555555555555");
  assert.ok(await subagentRead.isDisabled());
  assert.ok(await reviewer.getByRole("button", {name:"Inspect children of Reviewer"}).isDisabled());
  await subagentConsent.check();
  await subagentRead.press("Enter");
  await subagents.getByText("Nested reviewer", {exact:true}).waitFor();
  assert.equal(await lifecycleCount("Observed direct children"), "1");
  assert.equal(await lifecycleCount("Idle"), "1");
  assert.equal(await lifecycleCount("Terminal outcome"), "Not reported");
  assert.equal(await reviewer.count(), 0);
  await subagents.getByRole("button", {name:"Previous parent"}).press("Enter");
  assert.equal(await parentInput.inputValue(), "11111111-2222-4333-8444-555555555555");
  assert.ok(await subagentRead.isDisabled());
  await subagentConsent.check();
  await subagentRead.press("Enter");
  await reviewer.getByText("Waiting for approval", {exact:false}).waitFor();

  await parentInput.fill("44444444-2222-4333-8444-555555555555");
  assert.ok(await subagentRead.isDisabled());
  await subagentConsent.check();
  await subagentRead.press("Enter");
  await subagents.getByText("The provider returned no direct children in this scope.").waitFor();
  assert.equal(await subagents.getByRole("listitem").count(), 0);
  await subagents.getByRole("button",{name:"Clear child evidence"}).press("Enter");
  await subagents.getByText("The provider returned no direct children in this scope.").waitFor({state:"hidden"});

  const mcp = provider.getByRole("region", { name: "MCP connection diagnostics" });
  const inspectMcp = mcp.getByRole("button", { name: "Read selected MCP status" });
  const mcpConsent = mcp.getByRole("checkbox");
  const serverInput = mcp.getByLabel("Server name");
  assert.ok(await inspectMcp.isDisabled());
  await mcp.getByLabel("Existing thread ID").fill("11111111-2222-4333-8444-555555555555");
  const configMcp = provider.getByRole("region", { name: "Workspace MCP configuration" });
  const configMcpRead = configMcp.getByRole("button", {name:"Read configured MCP servers"});
  assert.ok(await configMcpRead.isDisabled());
  assert.ok(await configMcp.getByRole("checkbox").isDisabled());
  await serverInput.fill("fixture-connected");
  await mcp.getByLabel("Environment ID (optional)").fill("fixture-env");
  assert.ok(await inspectMcp.isDisabled());
  await mcpConsent.check();
  await inspectMcp.press("Enter");
  await mcp.getByText("Connected", {exact:true}).waitFor();
  await mcp.getByText("OAuth", {exact:true}).waitFor();
  assert.ok(!(await mcp.textContent()).includes("fixture-private-marker"));
  await mcp.screenshot({path:join(evidence,"mcp-diagnostics-en.png")});
  await page.setViewportSize({width:768,height:900});
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await mcp.screenshot({path:join(evidence,"mcp-diagnostics-tablet-en.png")});
  await page.setViewportSize({width:1280,height:800});
  await serverInput.fill("fixture-failed");
  assert.ok(await inspectMcp.isDisabled());
  await mcpConsent.check();
  await inspectMcp.press("Enter");
  await mcp.getByText("Failed", {exact:true}).waitFor();
  await mcp.getByText("Not logged in", {exact:true}).waitFor();
  assert.ok(!(await mcp.textContent()).includes("fixture-private-marker"));
  await serverInput.fill("fixture-missing");
  await mcpConsent.check();
  await inspectMcp.press("Enter");
  await mcp.getByText("The provider reported no matching server in the selected scope.").waitFor();
  await mcp.getByRole("button", {name:"Clear MCP evidence"}).press("Enter");
  await mcp.getByText("The provider reported no matching server in the selected scope.").waitFor({state:"hidden"});

  await page.getByRole("button", { name: "Plugins", exact: true }).press("Enter");

  await selectInventory(page, chooseInventory, inventoryFile);
  await plugins.getByText("Imported snapshot · runtime unverified", { exact: true }).waitFor();
  await plugins.getByText("Source time unknown", { exact: true }).waitFor();
  await page.waitForFunction(() => document.activeElement?.textContent?.trim() === "Choose Codex inventory or marketplace JSON");
  assert.equal(await plugins.getByRole("listitem").count(), 20);
  const reviewPlugin = plugins.getByRole("listitem").filter({ has: page.getByText("review", { exact: true }) });
  await reviewPlugin.getByText("Reported installed", { exact: true }).waitFor();
  await reviewPlugin.getByText("Reported disabled", { exact: true }).waitFor();
  await reviewPlugin.getByText("Local", { exact: true }).waitFor();
  const notesPlugin = plugins.getByRole("listitem").filter({ has: page.getByText("notes", { exact: true }) });
  await notesPlugin.getByText("Reported enabled", { exact: true }).waitFor();
  await notesPlugin.getByText("Git", { exact: true }).waitFor();
  assert.ok(!(await plugins.textContent()).includes("fixture-secret"));
  assert.ok(!(await plugins.textContent()).includes("fixture-private-id"));
  assert.ok(!(await plugins.textContent()).includes(launchers));
  for (const launcher of launcherFiles) await assert.rejects(readFile(launcher.path + ".executed"), { code: "ENOENT" });
  await plugins.getByRole("button", { name: "Next plugins" }).press("Enter");
  await plugins.getByText("21–23 of 23 plugins", { exact: true }).waitFor();
  assert.equal(await plugins.getByRole("listitem").count(), 3);
  await plugins.getByRole("button", { name: "Reported installed · 2" }).press("Enter");
  assert.equal(await plugins.getByRole("listitem").count(), 2);
  await plugins.screenshot({ path: join(evidence, "plugin-inventory-en.png") });
  const pluginSearch = plugins.getByRole("searchbox", { name: "Search plugins" });
  await pluginSearch.fill("missing");
  await plugins.getByText("No shown plugins match.", { exact: true }).waitFor();
  await selectInventory(page, chooseInventory, duplicateFile);
  await plugins.getByRole("alert").filter({ hasText: "Inventory contains duplicate plugin IDs." }).waitFor();
  assert.equal(await plugins.getByRole("listitem").count(), 0);
  await selectInventory(page, chooseInventory, missingFile);
  await plugins.getByRole("alert").filter({ hasText: "This file is not supported for the chosen import format." }).waitFor();
  await selectInventory(page, chooseInventory, inventoryFile);
  await plugins.getByText("Imported snapshot · runtime unverified", { exact: true }).waitFor();
  await selectInventory(page, chooseInventory, oversizedFile);
  await plugins.getByRole("alert").filter({ hasText: "Inventory exceeds the 1 MiB file limit." }).waitFor();
  assert.equal(await plugins.getByRole("listitem").count(), 0);
  await selectInventory(page, chooseInventory, invalidEncoding);
  await plugins.getByRole("alert").filter({ hasText: "Could not read this file as UTF-8 text." }).waitFor();
  const chooseClaude = plugins.getByRole("button", {name:"Choose Claude plugin or marketplace JSON"});
  await selectInventory(page, chooseClaude, claudeList);
  await plugins.getByText("Claude installations · 3").waitFor();
  await plugins.getByRole("searchbox").fill("atlas");
  const firstInstall = plugins.getByRole("listitem").filter({ hasText: "Project 1" });
  await firstInstall.getByText("Reported enabled", { exact: true }).waitFor();
  await firstInstall.getByText("Reported disabled", { exact: true }).waitFor();
  await plugins.getByRole("listitem").filter({ hasText: "Project 2" }).getByText("1.1").waitFor();
  assert.equal(await plugins.getByRole("listitem").count(), 2);
  assert.ok(!(await plugins.textContent()).includes("private-"));
  await plugins.screenshot({path:join(evidence,"claude-installed-en.png")});
  await selectInventory(page, chooseClaude, claudeManifestFile);
  await plugins.getByText("Claude manifest · runtime unverified", {exact:true}).waitFor();
  await plugins.getByText("Installation unknown", {exact:true}).waitFor();
  await page.waitForFunction(() => document.activeElement?.textContent?.trim() === "Choose Claude plugin or marketplace JSON");
  assert.equal(await plugins.locator("dd").getByText("1", {exact:true}).count(), 5);
  assert.ok(!(await plugins.textContent()).includes("fixture-private"));
  assert.equal(await plugins.getByRole("searchbox").count(), 0);
  await plugins.screenshot({path:join(evidence,"claude-manifest-en.png")});
  const marketplace = "tests/fixtures/marketplace.json";
  await selectInventory(page, chooseClaude, marketplace);
  await plugins.getByText("Claude marketplace · runtime unverified", { exact: false }).waitFor();
  assert.equal(await plugins.getByText("Installation unknown", { exact: true }).count(), 7);
  assert.equal(await plugins.getByText("fixture-plugin", { exact: true }).count(), 0);
  assert.ok(!(await plugins.textContent()).includes("fixture-private"));
  await pluginSearch.fill("GENERATED");
  await plugins.getByText("Command", { exact: true }).waitFor();
  assert.equal(await plugins.getByRole("listitem").count(), 1);
  await plugins.screenshot({ path: join(evidence, "claude-marketplace-en.png") });
  const codexMarket = "tests/fixtures/codex-marketplace.json";
  await selectInventory(page, chooseInventory, codexMarket);
  await plugins.getByText("Codex marketplace · runtime unverified", {exact:false}).waitFor();
  assert.equal(await plugins.getByText("Installation unknown", {exact:true}).count(), 2);
  assert.equal(await plugins.getByRole("button", {name:/Installed ·/}).count(), 0);
  await pluginSearch.fill("REVIEW");
  await plugins.getByText("On install", {exact:true}).waitFor();
  assert.equal(await plugins.getByRole("listitem").count(), 1);
  assert.ok(!(await plugins.textContent()).includes("fixture-private"));
  await selectInventory(page, chooseClaude, codexMarket);
  await plugins.getByRole("alert").waitFor();
  await selectInventory(page, chooseInventory, marketplace);
  await plugins.getByRole("alert").waitFor();
  assert.equal(await plugins.getByRole("listitem").count(), 0);
  await selectInventory(page, chooseClaude, portableManifestFile);
  await plugins.getByRole("alert").filter({hasText:"This file is not supported for the chosen import format."}).waitFor();
  assert.equal(await plugins.getByText("fixture-plugin", {exact:true}).count(), 0);
  await selectInventory(page, chooseInventory, inventoryFile);
  await plugins.getByText("Imported snapshot · runtime unverified", {exact:true}).waitFor();
  assert.equal(await plugins.getByText("fixture-plugin", {exact:true}).count(), 0);
  await plugins.getByRole("button", { name: "Clear imported inventory" }).press("Enter");
  await plugins.getByText("Choose a folder or JSON file to inspect.", { exact: true }).waitFor();
  await page.getByRole("button", { name: "Workspace", exact: true }).press("Enter");
  const input = page.getByLabel("Git worktree folder");
  const open = page.getByRole("button", { name: "Open worktree" });
  await input.fill(atlas);
  await input.press("Enter");
  await page.getByRole("heading", { name: "atlas" }).waitFor();
  await page.getByRole("button", { name: "Sessions", exact: true }).press("Enter");
  await exerciseManagedMcp(page, fixture, evidence);
  await page.getByRole("button", { name: "Provider catalog", exact: true }).press("Enter");
  await portInput.fill(String(await host.providerPort));
  const capacity = provider.getByRole("region", { name: "Workspace configured concurrency" });
  const capacityRead = capacity.getByRole("button", { name: "Read configured concurrency" });
  const capacityConsent = capacity.getByRole("checkbox");
  assert.ok(await capacityRead.isDisabled());
  await capacityConsent.press("Space");
  assert.ok(await capacityRead.isEnabled());
  await portInput.fill("0");
  assert.ok(await capacityRead.isDisabled());
  await portInput.fill(String(await host.providerPort));
  assert.ok(!(await capacityConsent.isChecked()));
  await capacityConsent.press("Space");
  await capacityRead.press("Enter");
  await capacity.locator("dd").getByText("2", { exact: true }).waitFor();
  assert.ok(!(await capacity.textContent()).includes("fixture-private-marker"));
  assert.ok(await capacityRead.isDisabled());
  await capacity.screenshot({ path: join(evidence, "workspace-capacity-en.png") });
  assert.ok(await configMcpRead.isDisabled());
  await mcp.getByLabel("Existing thread ID").fill("11111111-2222-4333-8444-555555555555");
  await configMcp.getByRole("checkbox").press("Space");
  await configMcpRead.press("Enter");
  const configuredRemote = configMcp.getByRole("listitem").filter({hasText:"fixture-connected"});
  await configuredRemote.getByText("Configured enabled", {exact:true}).waitFor();
  await configuredRemote.getByText("HTTP", {exact:true}).waitFor();
  const configuredLocal = configMcp.getByRole("listitem").filter({hasText:"fixture-failed"});
  await configuredLocal.getByText("Configured disabled", {exact:true}).waitFor();
  await configuredLocal.getByText("Standard I/O", {exact:true}).waitFor();
  assert.ok(!(await configMcp.textContent()).includes("fixture-private-marker"));
  assert.equal(await configMcp.getByRole("listitem").count(), 20);
  await configMcp.getByRole("button", {name:"Next servers"}).press("Enter");
  await configMcp.getByText("fixture-z18", {exact:true}).waitFor();
  await configMcp.getByText("Not reported", {exact:true}).waitFor();
  assert.equal(await configMcp.getByRole("listitem").count(), 1);
  await configMcp.getByRole("button", {name:"Previous servers"}).press("Enter");
  await configMcp.getByLabel("Search configured servers").fill("fixture-connected");
  assert.equal(await configMcp.getByRole("listitem").count(), 1);
  await configuredRemote.getByRole("button", {name:"Select server for diagnosis: fixture-connected"}).press("Enter");
  assert.equal(await serverInput.inputValue(), "fixture-connected");
  assert.equal(await mcp.getByLabel("Environment ID (optional)").inputValue(), "fixture-env");
  await page.waitForFunction(() => document.activeElement?.value === "fixture-connected");
  assert.ok(await inspectMcp.isDisabled());
  await configMcp.screenshot({path:join(evidence,"mcp-config-en.png")});
  await mcpConsent.check();
  await inspectMcp.press("Enter");
  await mcp.getByText("Connected", {exact:true}).waitFor();
  await mcp.getByRole("button", {name:"Clear MCP evidence"}).press("Enter");
  await mcp.getByRole("button", {name:"Clear MCP evidence"}).waitFor({state:"hidden"});

  const workspaceNavigation = page.getByRole("button", { name: "Workspace", exact: true }).and(page.locator(":enabled"));
  await workspaceNavigation.waitFor();
  await workspaceNavigation.press("Enter");
  const worktreeRail = page.getByRole("navigation", { name: "Worktrees" });
  const atlasRailButton = worktreeRail.getByRole("button", { name: "atlas main" });
  await atlasRailButton.getByText("Last checked: clean", { exact: true }).waitFor();
  assert.equal(await atlasRailButton.evaluate(button => document.getElementById(button.getAttribute("aria-describedby"))?.textContent.trim()), "Last checked: clean");
  const upstream = page.locator(".upstream-status");
  await upstream.getByText("tracking", { exact: true }).waitFor();
  assert.deepEqual(await upstream.locator("dd").allTextContents(), ["tracking", "0", "0"]);
  const checkout = page.locator(".checkout-identity");
  await checkout.getByText("Committed checkout", { exact: true }).press("Enter");
  const initialIdentity = gitIdentity(atlas);
  assert.deepEqual(await checkout.locator("dd code").allTextContents(), initialIdentity);
  await checkout.screenshot({ path: join(evidence, "checkout-identity-en.png") });
  if (process.env.AGENTDESK_AUDIT_STUDY === "1") {
    const {studyAudit} = await import("./audit-study.mjs");
    await studyAudit({fixture, evidence, atlas, startHost, newPage, journal:join(state,"queue-9-simulation.json")});
  }
  const pullIdentity = page.locator(".pull-identity");
  await pullIdentity.getByText("GitHub pull request identity", { exact: true }).press("Enter");
  await pullIdentity.getByLabel("Repository (owner/name)").fill("fictional/atlas");
  const number = pullIdentity.getByLabel("Pull request number");
  await number.fill("1");
  holdIdentity = Promise.withResolvers();
  await number.press("Enter");
  await pullIdentity.getByRole("button", {name:"Read GitHub identity", disabled:true}).waitFor({timeout:4000});
  assert.ok(await number.evaluate(el => el === document.activeElement), "PR lookup lost number focus");
  await page.keyboard.type("2");
  assert.equal(await number.inputValue(), "1");
  holdIdentity.resolve();
  holdIdentity = undefined;
  await pullIdentity.getByText("Matches the last observed committed checkout.", { exact: true }).waitFor();
  assert.ok(await number.evaluate(el => el === document.activeElement));
  assert.deepEqual(await pullIdentity.locator("dd code").allTextContents(), [fixtureHead, fixtureOtherHead, fixtureTree]);
  await pullIdentity.getByText("fixture-account", { exact: true }).waitFor();
  const blockers = pullIdentity.getByRole("region", { name: "Integration blocked" });
  const githubReadiness = blockers.getByRole("region", {name:"GitHub readiness"});
  const readinessButton = blockers.getByRole("button", {name:/GitHub readiness/});
  await readinessButton.press("Enter");
  assert.ok(await githubReadiness.evaluate(el => el === document.activeElement));
  await githubReadiness.getByText("GitHub reports approval and a clean merge state. This is not a merge permit.", {exact:true}).waitFor();
  for (const [mode, expected] of [
    ["draft", ["Draft pull request", "Changes requested", "Blocked"]],
    ["unknown", ["Review required", "Merge status unknown"]],
    ["missing", ["Readiness unavailable"]],
    ["ready", ["Approved", "Clean"]],
  ]) {
    await writeFile(readinessFixture, mode);
    await pullIdentity.getByRole("button", {name:"Read GitHub identity"}).press("Enter");
    await readinessButton.press("Enter");
    assert.ok(await githubReadiness.evaluate(el => el === document.activeElement));
    for (const label of expected) await githubReadiness.getByText(label,{exact:false}).first().waitFor();
    assert.deepEqual(await pullIdentity.locator("dd code").allTextContents(), [fixtureHead, fixtureOtherHead, fixtureTree]);
    assert.equal(await githubReadiness.getByText("GitHub reports approval and a clean merge state. This is not a merge permit.",{exact:true}).count(),mode === "ready" ? 1 : 0);
  }

  await blockers.getByText("Missing check: Packaging").waitFor({ timeout: 5000 });
  await verifyWorkflowBlockers(blockers, "Workflow checkout evidence not verified", "Workflow repository ID",
    "Verify the signed checkout evidence for this required workflow and candidate.", "Branch policy",
    pullIdentity.getByRole("region", {name:"Base branch requirements"}));
  await blockers.getByText("Multiple reports: Build").waitFor();
  await blockers.getByText("Skipped: Browser").waitFor();
  const reports = blockers.getByText("Multiple reports: Build", {exact:true});
  await reports.press("Enter", {timeout:4000});
  const inspection = blockers.getByRole("region", {name:"Multiple reports: Build"});
  await inspection.getByText(/CI observer/).waitFor({timeout:4000});
  assert.equal(await inspection.getByRole("listitem").count(),2);
  await inspection.getByText(/9007199254740993/).waitFor();
  await inspection.getByText(/Failed/).waitFor();
  assert.ok(await reports.evaluate(el=>document.activeElement===el));
  await inspection.screenshot({path:join(evidence,"check-evidence-en.png")});
  await reports.press("Enter");
  await inspection.waitFor({state:"hidden"});
  const evidencePath = blockers.getByRole("navigation",{name:"Evidence path"});
  await evidencePath.getByRole("button",{name:/Branch policy/}).press("Enter");
  assert.ok(await pullIdentity.getByRole("region",{name:"Base branch requirements"}).evaluate(el => el === document.activeElement));
  await evidencePath.getByRole("button",{name:/Reported jobs/}).press("Enter");
  assert.ok(await pullIdentity.getByRole("region",{name:"Reported checks on PR head"}).evaluate(el => el === document.activeElement));
  await evidencePath.getByRole("button",{name:/Independent review.*No candidate/}).press("Enter");
  assert.ok(await blockers.getByText("Journal history").evaluate(el => el === document.activeElement));
  await blockers.getByText("Simulation: Changes requested").waitFor();
  const roles = blockers.getByRole("group", {name:"Simulation · Feature"});
  await roles.getByText("Builder · Agent 1").waitFor({timeout:4000});
  await roles.getByText("Reviewer · Agent 2").waitFor();
  await blockers.screenshot({path:join(evidence,"audit-roles-en.png")});
  await blockers.getByText(/Revise the candidate and request a new independent review/).waitFor({ timeout: 4000 });
  await blockers.getByText("Observed: No candidate").waitFor();
  const cadence = blockers.getByRole("group", {name:"Local audit interval"});
  await cadence.getByRole("radio", {name:"Manual only", checked:true}).waitFor();
  const journal = join(state,"queue-9-simulation.json");
  const savedJournal = await readFile(journal);
  await page.clock.install();
  try {
    await writeFile(journal,"{");
    await cadence.getByRole("radio", {name:"Manual only"}).press("ArrowRight");
    await cadence.getByRole("radio", {name:"Every minute", checked:true}).waitFor();
    assert.ok(await cadence.getByRole("radio", {name:"Every minute"}).evaluate(el=>el===document.activeElement));
    const editing = page.getByLabel("Request draft");
    const preserved = await editing.inputValue();
    await editing.focus();
    await editing.dispatchEvent("compositionstart");
    await page.clock.runFor(121000);
    await blockers.getByText(/Audit pending/).waitFor({timeout:3000});
    assert.equal(audits,0);
    assert.equal(await roles.count(),1);
    await editing.dispatchEvent("compositionend");
    await blockers.getByText("Simulation: Cannot replay journal").waitFor({timeout:5000});
    assert.equal(await editing.inputValue(),preserved);
    assert.ok(await editing.evaluate(el=>el===document.activeElement));
    assert.equal(audits,1);
    assert.equal(await roles.count(),0);
    await blockers.getByText("Changed since last audit: Simulation", {exact:true}).waitFor();
    await blockers.getByText("Observed: No candidate").waitFor();
    assert.equal(await readFile(journal,"utf8"),"{");
  } finally {
    await writeFile(journal,savedJournal);
  }
  await blockers.getByRole("button", {name:"Audit local journals"}).press("Enter");
  await blockers.getByText("Simulation: Changes requested").waitFor();
  await blockers.getByText("Changed since last audit: Simulation", {exact:true}).waitFor();
  await blockers.getByRole("button", {name:"Audit local journals"}).press("Enter");
  await blockers.getByText("No change in either journal’s candidate evidence.").waitFor();
  await roles.getByText("Reviewer · Agent 2").waitFor();
  const beforeDismiss = audits;
  const composingDraft = page.getByLabel("Request draft");
  await composingDraft.dispatchEvent("compositionstart");
  await page.clock.fastForward(61000);
  await blockers.getByText(/Audit pending/).waitFor({timeout:3000});
  await blockers.getByText("Journal history").press("Enter");
  await blockers.locator(".audit-cadence").waitFor({state:"detached",timeout:5000});
  await composingDraft.dispatchEvent("compositionend");
  await blockers.getByText("Journal history").press("Enter");
  await cadence.getByRole("radio", {name:"Every minute", checked:true}).waitFor();
  await page.clock.fastForward(30000);
  assert.equal(audits,beforeDismiss);
  assert.equal(await blockers.getByText(/Audit pending/).count(),0);
  const rules = pullIdentity.getByRole("region", { name: "Base branch requirements" });
  await rules.getByRole("heading", { name: /release\/v1/ }).waitFor();
  await rules.getByRole("listitem").filter({ hasText: "Packaging" }).getByText("GitHub App ID: 51").waitFor();
  await rules.getByText("Required approvals: 2").waitFor();
  const release = rules.getByRole("listitem").filter({ hasText: "Release verification" });
  await release.getByText("GitHub App ID: 42").waitFor();
  await release.getByText("Up-to-date branch required").waitFor();
  assert.equal(await rules.getByText("Browser").count(), 0);
  const headChecks = pullIdentity.getByRole("region", { name: "Reported checks on PR head" });
  for (const [name, reporter, outcome] of [
    ["Build", "Reporting app ID: 9007199254740993", "Completed · Succeeded"],
    ["Build", "Reporting app ID: 52", "Completed · Failed"],
    ["Browser", "Reporting app unknown", "Completed · Skipped"],
    ["Formal", "Reporting app unknown", "In progress"],
  ]) {
    const row = headChecks.getByRole("listitem").filter({ hasText: name }).filter({ hasText: reporter });
    await row.getByText(outcome, { exact: true }).waitFor();
  }

  assert.ok(!(await pullIdentity.innerText()).includes("fixture-private-marker"));
  await pullIdentity.screenshot({ path: join(evidence, "pull-identity-en.png") });
  await number.focus();
  await number.press("End");
  holdAudit = Promise.withResolvers();
  await page.clock.fastForward(61000);
  const auditStatus = blockers.getByRole("status");
  await auditStatus.filter({hasText:/Audit pending/}).waitFor({timeout:4000});
  assert.equal(await auditStatus.innerText(),"Audit pending. Showing the last completed check.");
  assert.equal(await pullIdentity.getByRole("status").getByRole("combobox").count(),0);
  assert.equal(await pullIdentity.getByRole("status").filter({hasText:"fixture-account"}).count(),0);
  await page.keyboard.press("Backspace");
  await page.keyboard.type("2");
  assert.equal(await number.inputValue(),"2");
  assert.ok(await number.evaluate(el=>el===document.activeElement));
  await page.clock.fastForward(121000);
  assert.equal(audits,beforeDismiss+1);
  await writeFile(readinessFixture,"missing");
  await pullIdentity.getByRole("button", { name: "Read GitHub identity" }).press("Enter");
  await pullIdentity.getByText("Differs from the last observed committed checkout.", { exact: true }).waitFor();
  await githubReadiness.getByText("Closed",{exact:true}).waitFor();
  await githubReadiness.getByText("Readiness unavailable",{exact:true}).waitFor();
  await writeFile(readinessFixture,"ready");
  assert.deepEqual(await pullIdentity.locator("dd code").allTextContents(), [fixtureOtherHead, fixtureHead, fixtureOtherTree]);
  await evidencePath.getByRole("button", {name:/Independent review.*Head changed/}).press("Enter");
  await blockers.getByText("Observed: Head changed").waitFor();
  assert.equal(await blockers.getByText(/Audit pending/).count(),0);
  holdAudit.resolve();
  holdAudit = undefined;
  await page.clock.runFor(1000);
  assert.equal(await blockers.getByText("Simulation: Changes requested").count(),0);
  assert.equal(audits,beforeDismiss+1);
  failAudit = true;
  const auditNow = blockers.getByRole("button", {name:"Audit local journals"});
  await auditNow.press("Enter");
  await blockers.getByRole("alert").filter({hasText:"Local audit failed"}).waitFor({timeout:4000});
  assert.equal(await pullIdentity.getByRole("status").filter({hasText:"Local audit failed"}).count(),0);
  assert.ok(await blockers.getByText("Observed: Head changed").isVisible());
  failAudit = false;
  await auditNow.press("Enter");
  await auditStatus.filter({hasText:"No change in either journal’s candidate evidence."}).waitFor({timeout:4000});
  assert.equal(await blockers.getByRole("alert").count(),0);
  await blockers.getByText(/Rebuild from the new head/).waitFor();
  await blockers.getByText("Simulation: No candidate").waitFor();
  assert.equal(await blockers.getByText(/Revise the candidate/).count(), 0);
  await blockers.screenshot({path:join(evidence,"stale-candidate.png")});
  await rules.getByText("Could not verify classic protection and active rulesets.").waitFor();
  assert.equal(await rules.getByRole("listitem").count(), 0);
  await headChecks.getByText("Check runs unavailable", { exact: true }).waitFor();
  assert.equal(await headChecks.getByRole("listitem").count(), 0);
  await pullIdentity.getByLabel("Pull request number").fill("3");
  await pullIdentity.getByRole("button", { name: "Read GitHub identity" }).press("Enter");
  await pullIdentity.getByRole("alert").waitFor();
  assert.equal(await pullIdentity.locator("dd code").count(), 0);
  const clearEvidence = pullIdentity.getByRole("button", {name:"Clear pull request evidence"});
  await clearEvidence.press("Enter");
  await clearEvidence.waitFor({state:"detached"});
  assert.ok(await number.evaluate(el => el === document.activeElement));
  await page.keyboard.press("End");
  await page.keyboard.press("Backspace");
  await page.keyboard.type("1");
  assert.equal(await number.inputValue(), "1");
  await pullIdentity.getByRole("button", { name: "Read GitHub identity" }).press("Enter");
  await pullIdentity.getByText("Matches the last observed committed checkout.", { exact: true }).waitFor();
  await page.getByRole("button", { name: "Refresh", exact: true }).press("Enter");
  await pullIdentity.getByRole("button", { name: "Clear pull request evidence" }).waitFor({ state: "hidden" });
  await pullIdentity.getByText("GitHub pull request identity", { exact: true }).press("Enter");
  await page.getByLabel("Request draft").fill("Explain the sample parser.");
  await page.keyboard.press("Control+k");
  const initialSwitcher = page.getByRole("dialog", { name: "Switch worktree" });
  await initialSwitcher.getByRole("searchbox").fill("review");
  const initialLinked = initialSwitcher.getByRole("button", { name: /review.*Linked to current repository.*Open/ });
  await initialLinked.waitFor();
  assert.equal(await initialSwitcher.getByRole("listitem").count(), 1);
  await initialSwitcher.screenshot({ path: join(evidence, "linked-navigator-en.png") });
  await page.keyboard.press("Escape");
  await initialSwitcher.waitFor({ state: "hidden" });
  assert.equal(await page.getByLabel("Request draft").inputValue(), "Explain the sample parser.");
  const recentCommits = page.locator(".recent-commits");
  await recentCommits.getByText("Activity timeline", { exact: true }).press("Enter");
  await recentCommits.getByText("Initial fixture", { exact: true }).waitFor();
  const activityFilters = recentCommits.getByRole("group", { name: "Activity source" });
  const activityOpened = recentCommits.getByText("Worktree opened", { exact: true });
  await activityOpened.waitFor();
  const eventSearch = recentCommits.getByRole("searchbox", {name:"Search timeline"});
  await eventSearch.fill("FIXture", {timeout:4000});
  assert.equal(await recentCommits.getByRole("listitem").count(),1);
  assert.equal(await activityOpened.count(),0);
  await activityFilters.getByRole("button", { name: "Workspace" }).press("Enter");
  await recentCommits.getByRole("status").waitFor();
  assert.equal(await recentCommits.getByRole("listitem").count(),0);
  await eventSearch.press("Escape");
  assert.equal(await recentCommits.getByText("Initial fixture", { exact: true }).count(), 0);
  assert.equal(await activityOpened.count(), 1);
  const gitActivity = activityFilters.getByRole("button", { name: "Git", exact: true });
  await gitActivity.press("Enter");
  assert.equal(await gitActivity.getAttribute("aria-pressed"), "true");
  assert.equal(await activityOpened.count(), 0);
  await recentCommits.getByText("Initial fixture", { exact: true }).waitFor();
  await activityFilters.getByRole("button", { name: "All activity" }).press("Enter");
  const coordinates = await recentCommits.getByRole("listitem").evaluateAll(items => items.map(item => {
    const clock = item.querySelector("time");
    const date = new Date(clock.dateTime);
    const local = [date.getHours(),date.getMinutes(),date.getSeconds()].map(n=>String(n).padStart(2,"0")).join(":");
    const title = item.querySelector("bdi").getBoundingClientRect();
    const bounds = clock.getBoundingClientRect();
    return {valid:clock.innerText===local, start:bounds.left, gap:title.left-bounds.right, aligned:Math.abs(title.top-bounds.top)<4};
  }));
  assert.ok(coordinates.length>=2 && coordinates.every(c=>c.valid && c.aligned && c.gap>0 && c.start===coordinates[0].start));
  await recentCommits.screenshot({ path: join(evidence, "activity-timeline-en.png") });
  await eventSearch.fill(initialIdentity[0].slice(0,8).toUpperCase());
  assert.equal(await recentCommits.getByRole("listitem").count(),1);
  await eventSearch.press("Tab");
  const matchingPatch = recentCommits.getByRole("button", {name:/^Read commit patch /});
  assert.ok(await matchingPatch.evaluate(el=>document.activeElement===el));
  await page.keyboard.press("Enter");
  await recentCommits.getByRole("status").getByText("This commit has no changes.").waitFor();
  await eventSearch.press("Escape");
  assert.equal(await page.getByLabel("Request draft").inputValue(), "Explain the sample parser.");

  execFileSync("git", [
    "-C", atlas, "-c", "user.name=AgentDesk Fixture", "-c", "user.email=fixture@example.invalid",
    "commit", "--no-gpg-sign", "-qm", "Update the fictional guide", "--allow-empty"
  ]);
  await page.getByRole("button", { name: "Refresh" }).click();
  await recentCommits.getByText("Update the fictional guide", { exact: true }).waitFor();
  assert.equal(await recentCommits.locator(".row-patch").count(), 0);
  assert.deepEqual(await upstream.locator("dd").allTextContents(), ["tracking", "1", "0"]);
  const refreshedIdentity = gitIdentity(atlas);
  assert.notEqual(refreshedIdentity[0], initialIdentity[0]);
  assert.deepEqual(await checkout.locator("dd code").allTextContents(), refreshedIdentity);
  assert.equal(await page.getByLabel("Request draft").inputValue(), "Explain the sample parser.");
  const beforeSettingsWorkspace = await documentBounds(page.locator(".layout"));
  await settings.click();
  await page.keyboard.press("Control+k");
  assert.equal(await page.getByRole("dialog", { name: "Switch worktree" }).count(), 0);
  await page.getByRole("button", { name: "Check agent launchers" }).press("Enter");
  await settingsDialog.getByRole("button", { name: "Done" }).click();
  assert.deepEqual(await documentBounds(page.locator(".layout")), beforeSettingsWorkspace);
  assert.equal(await page.getByLabel("Request draft").inputValue(), "Explain the sample parser.");
  await page.getByRole("button", { name: "Save draft" }).click();
  await page.getByRole("status").getByText("Draft saved locally").waitFor();
  assert.ok(!(await readFile(join(state, "workspace-v1.json"), "utf8")).includes("launchers"));

  await input.fill(orbit);
  await open.click();
  await page.getByRole("heading", { name: "orbit" }).waitFor();
  const editor = page.getByLabel("Request draft");
  const editRequest = page.getByRole("link", { name: "Edit request" });
  const saveDraft = page.getByRole("button", { name: "Save draft", exact: true });
  const editorBox = await documentBounds(editor);
  const evidenceBox = await documentBounds(editRequest);
  const saveBox = await documentBounds(saveDraft);
  assert.ok(editorBox.x + editorBox.width <= evidenceBox.x);
  assert.ok(saveBox.y + saveBox.height <= page.viewportSize().height);
  await editRequest.press("Enter");
  assert.ok(await editor.evaluate(input => document.activeElement === input));
  const orbitRailButton = worktreeRail.getByRole("button", { name: "orbit docs" });
  await orbitRailButton.getByText("Last checked: 1 changed entry", { exact: true }).waitFor();
  await atlasRailButton.getByText("Last checked: clean", { exact: true }).waitFor();
  await upstream.waitFor({ state: "hidden" });
  await recentCommits.getByText("No commits yet.", { exact: true }).waitFor();
  await checkout.getByText("No committed checkout could be read.").waitFor();
  assert.equal(await checkout.locator("dd").count(), 0);
  await page.getByRole("button", { name: "Provider catalog", exact: true }).press("Enter");
  await portInput.fill(String(await host.providerPort));
  assert.equal(await configMcp.getByRole("listitem").count(), 0);
  assert.ok(await configMcpRead.isDisabled());
  await configMcp.getByRole("checkbox").check();
  await configMcpRead.press("Enter");
  await configMcp.getByText("Configuration is incomplete or not reported by the provider.").waitFor();
  assert.equal(await configMcp.getByRole("listitem").count(), 0);
  assert.equal(await capacity.locator("dd").count(), 0);
  assert.ok(await capacityRead.isDisabled());
  await capacityConsent.check();
  await capacityRead.press("Enter");
  await capacity.locator("dd").getByText("Not reported", { exact: true }).waitFor();
  await capacity.getByRole("button", { name: "Clear configured concurrency" }).press("Enter");
  await capacity.locator("dd").waitFor({ state: "hidden" });
  await page.getByRole("button", { name: "Workspace", exact: true }).press("Enter");
  await page.getByLabel("Request draft").fill("Review the fictional guide.");
  const repositoryOverview = page.getByRole("button", { name: "Repositories", exact: true });
  await repositoryOverview.press("Enter");
  const repositoryGraph = page.getByRole("group", { name: "Topology repositories" });
  await repositoryGraph.getByRole("button", { name: "atlas 1 open worktree" }).waitFor();
  assert.equal(await repositoryGraph.getByRole("button", { name: "orbit 1 open worktree" }).getAttribute("aria-pressed"), "true");
  assert.equal(await repositoryGraph.getByRole("button").count(), 2);
  await repositoryGraph.getByRole("button", { name: "atlas 1 open worktree" }).getByText("Last checked: 1 clean · 0 changed", { exact: true }).waitFor();
  const orbitSummary = repositoryGraph.getByRole("button", { name: "orbit 1 open worktree" });
  await orbitSummary.getByText("Last checked: 0 clean · 1 changed", { exact: true }).waitFor();
  assert.equal(await orbitSummary.evaluate(button => document.getElementById(button.getAttribute("aria-describedby"))?.textContent), "Last checked: 0 clean · 1 changed");
  await page.getByText("Counts reflect the last recorded Git status of each open worktree, not live activity.", { exact: true }).waitFor();
  assert.equal(await repositoryGraph.locator("canvas").count(), 0);
  await page.getByRole("region", { name: "Worktree overview" })
    .screenshot({ path: join(evidence, "repository-overview-en.png") });
  const districts = page.getByRole("button", { name: "Worktree districts" });
  await districts.press("Enter");
  await repositoryGraph.locator("canvas").waitFor();
  async function hasAmberTower(button) {
    const image = await button.screenshot();
    return page.evaluate(async data => {
      const bitmap = await createImageBitmap(new Blob([data], { type: "image/png" }));
      const context = new OffscreenCanvas(bitmap.width, bitmap.height).getContext("2d");
      context.drawImage(bitmap, 0, 0);
      const { data: pixels } = context.getImageData(0, 0, bitmap.width, bitmap.height);
      for (let i = 0; i < pixels.length; i += 4) {
        const [red, green, blue] = pixels.subarray(i, i + 3);
        if (red > 160 && red > green * 1.3 && green > blue * 2) return true;
      }
      return false;
    }, new Uint8Array(image));
  }
  assert.ok(await hasAmberTower(orbitSummary));
  assert.ok(!await hasAmberTower(repositoryGraph.getByRole("button", { name: "atlas 1 open worktree" })));
  await page.getByRole("region", { name: "Worktree overview" })
    .screenshot({ path: join(evidence, "districts-en.png") });
  await repositoryGraph.locator("canvas").evaluate(canvas => canvas.getContext("webgl2").getExtension("WEBGL_lose_context").loseContext());
  await page.getByText("WebGL is unavailable. Select a repository from the 2D list.").waitFor();
  assert.equal(await districts.getAttribute("aria-pressed"), "false");
  assert.equal(await page.getByText(/Each tower is an open worktree/).count(), 0);
  assert.ok(await districts.evaluate(button => button === document.activeElement));
  await page.keyboard.press("Enter");
  await repositoryGraph.locator("canvas").waitFor({timeout:5000});
  await page.getByText(/Each tower is an open worktree/).waitFor();
  assert.equal(await districts.getAttribute("aria-pressed"), "true");
  assert.ok(await hasAmberTower(orbitSummary));
  await repositoryGraph.getByRole("button", { name: "atlas 1 open worktree" }).press("Enter");
  const scopedGraph = page.getByRole("group", { name: "Topology worktrees" });
  await scopedGraph.getByRole("button", { name: "atlas main" }).waitFor();
  assert.equal(await scopedGraph.getByRole("button").count(), 1);
  assert.equal(await repositoryOverview.evaluate(button => button === document.activeElement), true);
  assert.equal(await page.getByRole("heading", { name: "orbit", exact: true }).count(), 1);
  assert.equal(await page.getByLabel("Request draft").inputValue(), "Review the fictional guide.");
  await page.getByText("Repository: atlas", { exact: true }).waitFor();
  await page.getByRole("button", { name: "Clear repository scope" }).press("Enter");
  await scopedGraph.getByRole("button", { name: "orbit docs" }).waitFor();
  assert.equal(await repositoryOverview.evaluate(button => button === document.activeElement), true);
  const inspectToggle = page.getByRole("button", { name: "Inspect worktrees", exact: true });
  await inspectToggle.press("Enter");
  const inspector = page.getByRole("region", { name: "Worktree inspector" });
  await inspector.getByText("Current editor", { exact: true }).waitFor();
  await inspector.getByText("Last checked: 1 changed entry", { exact: true }).waitFor();
  assert.equal(await inspector.getByRole("button", { name: "Switch to worktree" }).getAttribute("aria-disabled"), "true");
  const inspectAtlas = scopedGraph.getByRole("button", { name: "atlas main" });
  const branchLanes = page.getByRole("button",{name:"Branch lanes",exact:true});
  await branchLanes.press("Enter", {timeout:3000});
  assert.equal(await scopedGraph.locator("canvas").count(),0);
  await scopedGraph.getByRole("button",{name:"orbit docs"}).getByText("Last checked: 1 changed entry").waitFor();
  await inspectAtlas.getByText("Last checked: clean").waitFor();
  await inspectAtlas.press("Enter");
  await inspector.getByRole("status").getByText("atlas", { exact: true }).waitFor();
  await inspector.getByText("Last checked: clean", { exact: true }).waitFor();
  assert.equal(await inspector.getByText("Preview only", { exact: true }).count(), 1);
  await inspector.getByText(await realpath(atlas), { exact: true }).waitFor();
  assert.equal(await inspectAtlas.getAttribute("aria-pressed"), "true");
  assert.equal(await inspectAtlas.evaluate(button => button === document.activeElement), true);
  await page.getByRole("region",{name:"Worktree overview"}).screenshot({path:join(evidence,"branch-lanes-en.png")});
  await branchLanes.press("Enter");
  assert.equal(await inspectAtlas.getAttribute("aria-pressed"),"true");
  assert.equal(await page.getByRole("heading", { name: "orbit", exact: true }).count(), 1);
  assert.equal(await page.getByLabel("Request draft").inputValue(), "Review the fictional guide.");
  const switchFromInspector = inspector.getByRole("button", { name: "Switch to worktree" });
  assert.ok(await switchFromInspector.evaluate(button => {
    const style = getComputedStyle(button);
    return parseFloat(style.borderTopWidth) > 0 && Number(style.opacity) === 1 &&
      style.backgroundColor !== getComputedStyle(button.closest("section")).backgroundColor;
  }));
  await page.getByRole("region", { name: "Worktree overview" }).screenshot({ path: join(evidence, "topology-inspector-en.png") });
  await switchFromInspector.press("Enter");
  await page.getByRole("heading", { name: "atlas", exact: true }).waitFor();
  await inspector.getByText("Current editor", { exact: true }).waitFor();
  assert.equal(await switchFromInspector.getAttribute("aria-disabled"), "true");
  assert.ok(await switchFromInspector.evaluate(button => Number(getComputedStyle(button).opacity) < 1));
  assert.equal(await switchFromInspector.evaluate(button => button === document.activeElement), true);
  assert.equal(await page.getByLabel("Request draft").inputValue(), "Explain the sample parser.");
  await inspectToggle.press("Enter");
  await inspector.waitFor({ state: "hidden" });
  await orbitRailButton.press("Enter");
  await page.getByRole("heading", { name: "orbit", exact: true }).waitFor();
  assert.equal(await page.getByLabel("Request draft").inputValue(), "Review the fictional guide.");
  await page.getByText("Changed paths", { exact: true }).press("Enter");
  await page.getByText("sample.txt", { exact: true }).waitFor();
  await page.getByText("Untracked", { exact: true }).waitFor();
  await writeFile(join(orbit, "guide notes.txt"), "Draft notes\n");
  await writeFile(join(orbit, "[guide].txt"), "Literal path evidence\n");
  await writeFile(join(orbit, "g.txt"), "Unrelated path evidence\n");
  execFileSync("git", ["-C", orbit, "--literal-pathspecs", "add", "--", "guide notes.txt", "[guide].txt", "g.txt"]);
  // The rail exposes the last successful observation, not a fabricated live count.
  await orbitRailButton.getByText("Last checked: 1 changed entry", { exact: true }).waitFor();
  const beforeRefresh = await scopedGraph.locator("canvas").elementHandle();
  await page.getByRole("button", { name: "Refresh" }).click();
  await orbitRailButton.getByText("Last checked: 4 changed entries", { exact: true }).waitFor();
  await scopedGraph.getByRole("button", { name:"orbit docs" }).getByText("4",{exact:true}).waitFor();
  assert.ok(await beforeRefresh.evaluate(canvas => canvas.isConnected && !canvas.getContext("webgl2").isContextLost()),
    "A Git status refresh must not discard the graph's live WebGL context");
  await atlasRailButton.getByText("Last checked: clean", { exact: true }).waitFor();
  await page.getByText("guide notes.txt", { exact: true }).waitFor();
  await page.getByText("Staged · Added", { exact: true }).first().waitFor();
  const patchPanel = page.locator(".staged-diff");
  await patchPanel.getByText("Staged diff", { exact: true }).press("Enter");
  const readPatch = patchPanel.getByRole("button", { name: "Read staged diff" });
  await readPatch.press("Enter");
  const patch = patchPanel.locator("pre");
  await patch.waitFor();
  const patchText = await patch.textContent();
  assert.ok(patchText?.includes("+Draft notes"));
  assert.ok(!patchText?.includes("sample.txt"));
  assert.equal(await readPatch.evaluate(button => document.activeElement === button), true);
  assert.equal(await page.getByLabel("Request draft").inputValue(), "Review the fictional guide.");
  const paths = page.locator(".changed-paths");
  const filter = paths.getByRole("searchbox", { name: "Filter shown paths" });
  await filter.fill("GUIDE NOTES");
  await paths.getByRole("status").getByText("Matching paths 1").waitFor();
  assert.equal(await paths.getByText("sample.txt", { exact: true }).count(), 0);
  const notesPatchButton = paths.getByRole("button", { name: "Read file patch guide notes.txt" });
  await notesPatchButton.press("Enter");
  const filePatch = paths.locator("pre");
  await filePatch.waitFor();
  assert.ok((await filePatch.textContent())?.includes("+Draft notes"));
  assert.ok(!(await filePatch.textContent())?.includes("Literal path evidence"));
  assert.equal(await notesPatchButton.evaluate(button => document.activeElement === button), true);
  await filter.fill("[guide].txt");
  const literalButton = paths.getByRole("button", { name: "Read file patch [guide].txt" });
  await literalButton.press("Enter");
  await filePatch.waitFor();
  assert.ok((await filePatch.textContent())?.includes("+Literal path evidence"));
  assert.ok(!(await filePatch.textContent())?.includes("Unrelated path evidence"));
  assert.equal(await patch.textContent(), patchText);

  await filter.fill("missing.txt");
  await paths.getByRole("status").getByText("No shown paths match.").waitFor();
  assert.equal(await paths.getByRole("listitem").count(), 0);
  assert.equal(await page.getByLabel("Request draft").inputValue(), "Review the fictional guide.");
  const canvas = page.locator("canvas");
  await canvas.waitFor();
  const previousCanvas = await canvas.elementHandle();
  assert.ok(previousCanvas);
  const graph = page.getByRole("group", { name: "Topology worktrees" });
  const graphEvidence = () => graph.getByRole("button").evaluateAll(buttons => buttons.map(button => ({
    selected: button.getAttribute("aria-pressed"),
    position: [button.offsetLeft, button.offsetTop, button.offsetWidth, button.offsetHeight],
  })));
  const acceleratedEvidence = await graphEvidence();
  await page.getByText("WebGL 2", {exact:true}).waitFor();
  assert.deepEqual(await buttonDescriptions(page, "atlas main"), ["Last checked: clean", "Last checked: clean"]);
  const changedDescriptions = await buttonDescriptions(page, "orbit docs");
  assert.deepEqual(changedDescriptions, ["Last checked: 4 changed entries", "Last checked: 4 changed entries"]);
  await graph.getByRole("button", { name: "orbit docs" }).getByText("4", { exact: true }).waitFor();
  await graph.screenshot({ path: join(evidence, "topology-webgl-en.png") });
  await settings.click();
  const acceleration = settingsDialog.getByLabel("Hardware acceleration");
  assert.equal(await acceleration.inputValue(), "auto");
  await acceleration.selectOption("off");
  await canvas.waitFor({ state: "detached" });
  assert.equal(await previousCanvas.evaluate(element => element.getContext("webgl2").isContextLost()), true);
  await settingsDialog.getByRole("button", { name: "Done" }).click();
  const software = graph.locator("svg.topology-lines-software");
  await software.waitFor();
  await page.getByText("SVG", {exact:true}).waitFor();
  assert.equal(await page.getByText("WebGL 2", {exact:true}).count(),0);
  assert.deepEqual(await graphEvidence(), acceleratedEvidence);
  assert.deepEqual(await buttonDescriptions(page, "orbit docs"), changedDescriptions);
  assert.equal(await graph.getByRole("button", { name: "orbit docs" }).getAttribute("aria-pressed"), "true");
  await graph.screenshot({ path: join(evidence, "topology-software-en.png") });
  const reopenedHost = startHost("fr-FR");
  const reopenedPage = await newPage(reopenedHost, { width: 1280, height: 800 });
  try {
    const reopenedGraph = reopenedPage.getByRole("group", { name: "Topology worktrees" });
    await reopenedGraph.locator("svg.topology-lines-software").waitFor();
    assert.equal(await reopenedGraph.getByRole("button", { name: "orbit docs" }).getAttribute("aria-pressed"), "true");
    assert.equal(await reopenedPage.evaluate(() => window.agentDeskWebGLRequests), 0);
    await reopenedPage.getByRole("button", { name: "Settings", exact: true }).click();
    const reopenedSettings = reopenedPage.getByRole("dialog", { name: "Settings" });
    assert.equal(await reopenedSettings.getByLabel("Hardware acceleration").inputValue(), "off");
    await reopenedPage.screenshot({ path: join(evidence, "settings-off-reopened-en.png") });
  } finally {
    await reopenedPage.close();
    reopenedHost.close();
  }

  await graph.getByRole("button", { name: "atlas main" }).click();
  await page.getByRole("heading", { name: "atlas" }).waitFor();
  await settings.click();
  assert.equal(await acceleration.inputValue(), "off");
  await acceleration.selectOption("auto");
  await canvas.waitFor();
  await settingsDialog.getByRole("button", { name: "Done" }).click();
  assert.equal(await graph.getByRole("button", { name: "atlas main" }).getAttribute("aria-pressed"), "true");
  await page.getByText("No changes in this worktree.").waitFor();
  await patch.waitFor({ state: "hidden" });
  await readPatch.press("Enter");
  await patchPanel.getByRole("status").getByText("No staged changes.").waitFor();

  assert.equal(await page.getByLabel("Request draft").inputValue(), "Explain the sample parser.");
  const orbitButton = page.getByRole("navigation", { name: "Worktrees" }).getByRole("button", { name: /orbit/ });
  await orbitButton.focus();
  await page.keyboard.press("Enter");
  await page.getByRole("heading", { name: "orbit" }).waitFor();
  assert.equal(await filter.inputValue(), "");
  await paths.getByText("sample.txt", { exact: true }).waitFor();
  assert.equal(await page.getByLabel("Request draft").inputValue(), "Review the fictional guide.");
  await page.evaluate(() => window.scrollTo(0, 0));
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  const summary = page.getByRole("region", { name: "Worktree overview" });
  const overviewBounds = await documentBounds(summary);
  const draftBounds = await documentBounds(page.getByLabel("Request draft"));
  const changesBounds = await documentBounds(paths);
  assert.ok(overviewBounds.y >= draftBounds.y + draftBounds.height);
  assert.ok(overviewBounds.x + overviewBounds.width <= changesBounds.x);
  const selectedNode = await documentBounds(graph.getByRole("button", { name: "orbit docs" }));
  assert.ok(selectedNode.y + selectedNode.height <= page.viewportSize().height);
  await page.screenshot({ path: join(evidence, "workspace-wide.png") });
  await page.close();
  host.close();

  host = startHost("ko-KR");
  const compact = await newPage(auditFixture, { width: 360, height: 640 }, true);
  await compact.getByRole("heading", { name: "orbit" }).waitFor();
  await compact.getByRole("navigation", { name: "워크트리" })
    .getByRole("button", { name: "orbit docs" }).getByText("마지막 확인: 변경 4개", { exact: true }).waitFor();
  assert.equal(await compact.getByLabel("요청 초안").inputValue(), "Review the fictional guide.");
  const compactDraft = compact.getByLabel("요청 초안");
  const activeBox = await documentBounds(compact.getByRole("navigation", { name: "워크트리" })
    .getByRole("button", { name: "orbit docs", pressed: true }));
  assert.ok(activeBox.x >= 0 && activeBox.x + activeBox.width <= compact.viewportSize().width);
  assert.equal(await compact.evaluate(() => window.scrollY), 0);
  const compactBox = await documentBounds(compactDraft);
  assert.ok(compactBox.y + compactBox.height <= compact.viewportSize().height);
  const headerControls = compact.locator("header.bar button:enabled");
  await headerControls.first().focus();
  const focusBoxes = [];
  for (let index = 0; index < await headerControls.count(); index++) {
    focusBoxes.push(await compact.locator(":focus").boundingBox());
    if (index + 1 < await headerControls.count()) await compact.keyboard.press("Tab");
  }
  assert.ok(focusBoxes.every((box, index) => index === 0 ||
    box.y >= focusBoxes[index - 1].y - 2), "Toolbar keyboard navigation follows visual rows");
  await compact.getByRole("link", { name: "요청 편집" }).press("Enter");
  assert.ok(await compactDraft.evaluate(input => document.activeElement === input));
  await compact.getByText("변경된 경로", { exact: true }).press("Enter");
  await compact.getByText("변경된 경로를 보려면 새로 고침하세요.").waitFor();
  await compact.getByRole("button", { name: "새로 고침" }).click();
  await compact.getByText("스테이징됨 · 추가", { exact: true }).first().waitFor();
  await compact.getByText("추적되지 않음", { exact: true }).waitFor();
  assert.ok(await compact.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compact.screenshot({ path: join(evidence, "changed-paths-ko.png"), fullPage: true });
  await compact.getByText("WebGL을 사용할 수 없어 SVG로 연결선을 표시합니다.").waitFor();
  await compact.locator("svg.topology-lines-software").waitFor();
  await compact.getByRole("navigation", { name: "워크트리" }).getByRole("button", { name: /atlas/ }).click();
  await compact.getByRole("heading", { name: "atlas" }).waitFor();
  assert.equal(await compact.getByLabel("요청 초안").inputValue(), "Explain the sample parser.");
  await compact.getByRole("button", { name: "새로 고침" }).click();
  await compact.getByText("업스트림 브랜치", { exact: true }).waitFor();
  const compactCheckout = compact.locator(".checkout-identity");
  await compactCheckout.getByText("커밋된 체크아웃", { exact: true }).press("Enter");
  assert.deepEqual(await compactCheckout.locator("dd code").allTextContents(), gitIdentity(atlas));
  assert.ok(await compact.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  const compactPull = compact.locator(".pull-identity");
  await compactPull.getByText("GitHub 풀 리퀘스트 식별 정보", { exact: true }).press("Enter");
  await compactPull.getByLabel("저장소 (소유자/이름)").fill("fictional/atlas");
  await compactPull.getByLabel("풀 리퀘스트 번호").fill("1");
  await compactPull.getByRole("button", { name: "GitHub 식별 정보 읽기" }).press("Enter");
  await compactPull.getByText("마지막으로 확인한 커밋된 체크아웃과 다릅니다.", { exact: true }).waitFor();
  const blocked = compactPull.getByRole("region", { name: "통합 차단됨" });
  await writeFile(readinessFixture,"draft");
  await compactPull.getByRole("button",{name:"GitHub 식별 정보 읽기"}).press("Enter");
  const compactReadiness = blocked.getByRole("region",{name:"GitHub 병합 준비 상태"});
  await blocked.getByRole("button",{name:/GitHub 병합 준비 상태/}).press("Enter");
  assert.ok(await compactReadiness.evaluate(el => el === document.activeElement));
  await compactReadiness.getByText("초안 풀 리퀘스트",{exact:true}).waitFor();
  await compactReadiness.getByText(/변경 요청됨.*요청된 변경 사항/).waitFor();
  await writeFile(readinessFixture,"ready");
  await compactPull.getByRole("button",{name:"GitHub 식별 정보 읽기"}).press("Enter");
  await compactReadiness.getByText("GitHub에서 승인 및 정상 병합 상태를 보고했습니다. 병합 권한을 부여하지 않습니다.",{exact:true}).waitFor();

  await blocked.getByText("누락된 검사: Packaging").waitFor();
  await verifyWorkflowBlockers(blocked, "워크플로 체크아웃 근거 미확인", "워크플로 저장소 ID",
    "이 필수 워크플로와 후보의 서명된 체크아웃 근거를 검증하세요.", "브랜치 정책",
    compactPull.getByRole("region", {name:"대상 브랜치 요구 사항"}));
  await blocked.getByText("누락된 검사: Packaging",{exact:true}).press("Enter");
  const missingJob = blocked.getByRole("region", {name:"누락된 검사: Packaging"});
  await missingJob.getByText(/CI 관찰자/).waitFor();
  await missingJob.getByText(/GitHub 앱 ID: 51/).waitFor();
  assert.equal(await missingJob.getByRole("listitem").count(),0);
  await blocked.getByRole("navigation",{name:"근거 경로"}).getByRole("button",{name:/독립 검토.*후보 없음/}).press("Enter");
  await blocked.getByText("시뮬레이션: 변경 요청됨").waitFor();
  await blocked.getByRole("group",{name:"시뮬레이션 · 기능"}).getByText("검토자 · 에이전트 2").waitFor();
  await blocked.screenshot({path:join(evidence,"audit-roles-ko.png")});
  await blocked.getByText(/후보를 수정하고 독립 검토를 다시 요청하세요/).waitFor();
  const koreanCadence = blocked.getByRole("group", {name:"로컬 점검 주기"});
  await compact.clock.install();
  await koreanCadence.getByRole("radio", {name:"5분마다", exact:true}).click();
  await koreanCadence.getByRole("radio", {name:"5분마다", exact:true, checked:true}).waitFor();
  const pendingDraft = compact.getByLabel("요청 초안");
  await pendingDraft.dispatchEvent("compositionstart");
  await compact.clock.fastForward(301000);
  const pendingAudit = blocked.getByRole("status").filter({hasText:/점검 대기 중입니다/});
  await pendingAudit.waitFor({timeout:4000});
  assert.ok(await blocked.evaluate(el => el.scrollWidth <= el.clientWidth));
  await blocked.screenshot({path:join(evidence,"audit-pending-ko.png")});
  await pendingDraft.dispatchEvent("compositionend");
  await pendingAudit.waitFor({state:"detached",timeout:4000});
  await blocked.getByRole("status").filter({hasText:"두 기록 모두 후보 근거에 변경 사항이 없습니다."}).waitFor();
  failAudit = true;
  await blocked.getByRole("button",{name:"로컬 기록 점검"}).press("Enter");
  await blocked.getByRole("alert").filter({hasText:"로컬 점검에 실패했습니다"}).waitFor({timeout:4000});
  assert.ok(await blocked.evaluate(el => el.scrollWidth <= el.clientWidth));
  failAudit = false;
  await blocked.getByRole("button",{name:"로컬 기록 점검"}).press("Enter");
  await blocked.getByText(/최근 점검/).waitFor();
  await blocked.getByText("두 기록 모두 후보 근거에 변경 사항이 없습니다.").waitFor();
  await koreanCadence.getByRole("radio", {name:"5분마다", exact:true, checked:true}).waitFor();
  assert.ok(await blocked.evaluate(region => region.scrollWidth <= region.clientWidth));
  const compactRules = compactPull.getByRole("region", { name: "대상 브랜치 요구 사항" });
  await compactRules.getByText("GitHub 앱 ID: 42").waitFor();
  await compactRules.getByText("필수 승인 수: 2").waitFor();
  await compactPull.getByRole("region", { name: "PR 헤드에 보고된 검사" }).getByText("완료 · 건너뜀", { exact: true }).waitFor();
  assert.ok(await compact.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compactPull.getByRole("listitem").filter({ hasText: "보고 앱 ID: 52" }).getByText("완료 · 실패").waitFor();
  await compactPull.screenshot({ path: join(evidence, "pull-identity-ko.png") });
  await compactCheckout.screenshot({ path: join(evidence, "checkout-identity-ko.png") });
  assert.deepEqual(await compact.locator(".upstream-status dd").allTextContents(), ["tracking", "1", "0"]);
  const [upstreamRow, aheadRow, behindRow] = await compact.locator(".upstream-status > div").evaluateAll(
    groups => groups.map(group => group.getBoundingClientRect().top)
  );
  assert.ok(upstreamRow < aheadRow && aheadRow === behindRow);
  const compactHeader = await documentBounds(compact.locator(".bar"));
  await compact.getByRole("button", { name: "설정", exact: true }).click();
  const compactSettings = compact.getByRole("dialog", { name: "설정" });
  await compactSettings.waitFor();
  assert.deepEqual(await documentBounds(compact.locator(".bar")), compactHeader);
  assert.ok(await compactSettings.evaluate(dialog => { const box = dialog.getBoundingClientRect(); return box.left >= 0 && box.right <= innerWidth && box.top >= 0 && box.bottom <= innerHeight; }));
  await compact.getByLabel("화면 모드").selectOption("dark");
  await compact.waitForFunction(() => document.documentElement.dataset.appearance === "dark");
  const compactLauncherEvidence = compact.getByRole("list", { name: "실행 파일 확인 결과" });
  assert.equal(await compactLauncherEvidence.getByText("확인 전", { exact: true }).count(), launcherFiles.length);
  await compact.getByRole("button", { name: "에이전트 실행 파일 확인" }).press("Enter");
  for (const launcher of launcherFiles) {
    const row = compactLauncherEvidence.getByRole("listitem").filter({ has: compact.getByText(launcher.name, { exact: true }) });
    await row.getByText("PATH에서 찾음", { exact: true }).waitFor();
    await assert.rejects(readFile(launcher.path + ".executed"), { code: "ENOENT" });
  }
  assert.ok(await compact.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compactSettings.screenshot({ path: join(evidence, "launcher-discovery-ko.png") });
  await compactSettings.getByRole("button", { name: "완료" }).click();
  assert.ok(await compact.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  assert.equal(await compact.locator(".schema-stage").evaluate(stage => getComputedStyle(stage).colorScheme), "dark");
  await compactCheckout.screenshot({ path: join(evidence, "checkout-identity-ko-dark.png") });
  await compactPull.screenshot({ path: join(evidence, "pull-identity-ko-dark.png") });
  await compactPull.getByRole("button", { name: "풀 리퀘스트 증거 지우기" }).press("Enter");
  await compactPull.getByRole("button", { name: "풀 리퀘스트 증거 지우기" }).waitFor({ state: "hidden" });
  assert.ok(await compactPull.getByLabel("풀 리퀘스트 번호").evaluate(el => el === document.activeElement));
  await compact.screenshot({ path: join(evidence, "workspace-compact.png"), fullPage: true });
  const links = compact.getByRole("region", { name: "연결된 워크트리" });
  await links.getByRole("button", { name: /review/ }).waitFor();
  await compact.getByLabel("요청 초안").fill("Keep this draft while opening a linked worktree.");
  await compact.keyboard.press("Control+k");
  const linkedSwitcher = compact.getByRole("dialog", { name: "워크트리 전환" });
  const linkedSearch = linkedSwitcher.getByRole("searchbox");
  await linkedSearch.fill("review");
  await linkedSwitcher.getByRole("button", { name: /review.*현재 저장소에 연결됨.*열기/ }).waitFor();
  assert.equal(await linkedSwitcher.getByRole("listitem").count(), 1);
  await linkedSwitcher.screenshot({ path: join(evidence, "linked-navigator-ko.png") });
  await linkedSearch.press("Enter");
  await linkedSwitcher.waitFor({ state: "hidden" });
  await compact.getByRole("heading", { name: "atlas-review" }).waitFor();
  assert.deepEqual(await compactCheckout.locator("dd code").allTextContents(), gitIdentity(linked));
  assert.notEqual(gitIdentity(linked)[1], refreshedIdentity[1]);
  const linkedButton = compact.getByRole("navigation", { name: "워크트리" }).getByRole("button", { name: /atlas-review/ });
  await compact.waitForFunction(() => document.activeElement?.querySelector("strong")?.textContent === "atlas-review");
  assert.equal(await linkedButton.getAttribute("aria-pressed"), "true");
  assert.equal(await compact.getByLabel("요청 초안").inputValue(), "");
  await compact.keyboard.press("Control+k");
  await linkedSearch.fill("atlas");
  assert.equal(await linkedSwitcher.getByRole("listitem").count(), 1);
  await linkedSwitcher.getByRole("button", { name: /atlas.*main.*전환/ }).waitFor();
  await compact.keyboard.press("Escape");
  await linkedSwitcher.waitFor({ state: "hidden" });
  const compactGraph = compact.getByRole("group", { name: "관계도 워크트리" });
  const compactScope = compact.getByRole("button", { name: "현재 저장소만 보기" });
  const compactRepositories = compact.getByRole("button", { name: "저장소", exact: true });
  await compactRepositories.press("Enter");
  const compactRepositoryGraph = compact.getByRole("group", { name: "관계도 저장소" });
  await compactRepositoryGraph.getByRole("button", { name: "atlas 열린 워크트리 2개" }).waitFor();
  assert.equal(await compactRepositoryGraph.getByRole("button", { name: "orbit 열린 워크트리 1개" }).count(), 1);
  assert.equal(await compactRepositoryGraph.getByRole("button").count(), 2);
  await compactRepositoryGraph.getByRole("button", { name: "atlas 열린 워크트리 2개" }).getByText("마지막 확인: 변경 없음 2개 · 변경 0개", { exact: true }).waitFor();
  await compactRepositoryGraph.getByRole("button", { name: "orbit 열린 워크트리 1개" }).getByText("마지막 확인: 변경 없음 0개 · 변경 1개", { exact: true }).waitFor();
  assert.ok(await compactRepositoryGraph.getByRole("button").evaluateAll(buttons => buttons.every(button => button.scrollWidth <= button.clientWidth && button.scrollHeight <= button.clientHeight)));
  await compact.getByRole("region", { name: "워크트리 개요" })
    .screenshot({ path: join(evidence, "repository-overview-ko.png") });
  const compactDistricts = compact.getByRole("button", { name: "워크트리 지구" });
  await compactDistricts.press("Enter");
  await compact.getByText("WebGL을 사용할 수 없습니다. 2D 목록에서 저장소를 선택하세요.").waitFor();
  assert.equal(await compactDistricts.getAttribute("aria-pressed"), "false");
  assert.equal(await compact.getByText(/각 탑은 열린 워크트리/).count(), 0);
  const failedRequests = await compact.evaluate(() => window.agentDeskWebGLRequests);
  await compactDistricts.press("Enter");
  await compact.getByRole("button", { name: "워크트리 지구", pressed: false }).waitFor();
  assert.ok(await compact.evaluate(() => window.agentDeskWebGLRequests) > failedRequests);
  assert.equal(await compactRepositoryGraph.locator("canvas").count(), 0);
  await compactRepositoryGraph.getByRole("button", { name: "atlas 열린 워크트리 2개" }).press("Enter");
  await compactGraph.getByRole("button", { name: "atlas-review review" }).waitFor();
  assert.equal(await compactGraph.getByRole("button").count(), 2);
  await compact.getByText("저장소: atlas", { exact: true }).waitFor();
  assert.ok(await compact.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compactScope.press("Enter");
  assert.equal(await compactGraph.getByRole("button").count(), 2);
  assert.equal(await compactGraph.getByRole("button", { name: /orbit/ }).count(), 0);
  const compactMain = compactGraph.getByRole("button", { name: "atlas main" });
  assert.deepEqual(await buttonDescriptions(compact, "atlas main"), ["마지막 확인: 변경 없음", "마지막 확인: 변경 없음"]);
  const compactLanes = compact.getByRole("button",{name:"브랜치 레인",exact:true});
  await compactLanes.press("Enter");
  assert.equal(await compactGraph.getByRole("button").count(),2);
  assert.equal(await compactGraph.getByRole("list").count(),1);
  assert.equal(await compactGraph.getByRole("button",{name:/orbit/}).count(),0);
  await compactMain.getByText("마지막 확인: 변경 없음").waitFor();
  assert.ok(await compactGraph.evaluate(el => el.scrollWidth <= el.clientWidth));
  await compact.getByRole("region",{name:"워크트리 개요"}).screenshot({path:join(evidence,"branch-lanes-ko.png")});
  await compactLanes.press("Enter");
  const compactInspectToggle = compact.getByRole("button", { name: "워크트리 살펴보기", exact: true });
  await compactInspectToggle.press("Enter");
  await compactMain.click();
  const compactInspector = compact.getByRole("region", { name: "워크트리 정보" });
  await compactInspector.getByRole("status").getByText("atlas", { exact: true }).waitFor();
  await compactInspector.getByText("미리 보기", { exact: true }).waitFor();
  await compactInspector.getByText("마지막 확인: 변경 없음", { exact: true }).waitFor();
  assert.equal(await compact.getByRole("heading", { name: "atlas-review", exact: true }).count(), 1);
  assert.equal(await compact.getByLabel("요청 초안").inputValue(), "");
  assert.ok(await compact.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compact.getByRole("region", { name: "워크트리 개요" }).screenshot({ path: join(evidence, "topology-inspector-ko.png") });
  await compactInspectToggle.press("Enter");
  await compactInspector.waitFor({ state: "hidden" });
  await compactMain.press("Enter");
  await compact.getByRole("heading", { name: "atlas", exact: true }).waitFor();
  assert.equal(await compactMain.getAttribute("aria-pressed"), "true");
  assert.equal(await compactMain.evaluate(button => button === document.activeElement), true);
  await compactGraph.getByRole("button", { name: "atlas-review review" }).press("Enter");
  await compact.getByRole("heading", { name: "atlas-review" }).waitFor();
  await compact.getByRole("region", { name: "워크트리 개요" })
    .screenshot({ path: join(evidence, "topology-compact-ko.png") });
  await compactScope.press("Enter");

  const topology = await newPage(host, { width: 1280, height: 800 }, false, 3);
  const gpu = topology.locator("canvas");
  await gpu.waitFor();
  const buffer = await gpu.evaluate(canvas => ({
    width: canvas.width,
    height: canvas.height,
    cssWidth: canvas.parentElement.clientWidth,
    cssHeight: canvas.parentElement.clientHeight
  }));
  assert.ok(buffer.width > 0 && buffer.height > 0);
  assert.ok(buffer.width <= buffer.cssWidth * 2 && buffer.height <= buffer.cssHeight * 2);
  assert.ok(buffer.width * buffer.height <= 4_194_304);
  const wideGraph = topology.getByRole("group", { name: "관계도 워크트리" });
  assert.equal(await wideGraph.getByRole("button").count(), 3);
  await topology.getByText("연결선은 같은 Git 저장소의 워크트리를 잇습니다.").waitFor();
  await topology.getByRole("region", { name: "워크트리 개요" })
    .screenshot({ path: join(evidence, "topology-wide-ko.png") });
  await topology.getByRole("button", { name: "설정", exact: true }).click();
  const topologySettings = topology.getByRole("dialog", { name: "설정" });
  const topologyAcceleration = topologySettings.getByLabel("하드웨어 가속");
  await topologyAcceleration.selectOption("off");
  await gpu.waitFor({ state: "detached" });
  await topologySettings.getByRole("button", { name: "완료" }).click();
  const drawnLines = wideGraph.locator("svg.topology-lines-software line");
  await wideGraph.locator("svg.topology-lines-software").waitFor();
  await drawnLines.first().waitFor({ state: "attached" });
  assert.equal(await drawnLines.count(), 1);
  assert.ok(await drawnLines.first().evaluate(line => line.getTotalLength() > 0 && getComputedStyle(line).stroke !== "none"));
  assert.equal(await wideGraph.getByRole("button").count(), 3);
  await topology.getByRole("region", { name: "워크트리 개요" }).screenshot({ path: join(evidence, "topology-software-ko.png") });
  await topology.getByRole("button", { name: "설정", exact: true }).click();
  await topologyAcceleration.selectOption("on");
  await gpu.waitFor();
  await topologySettings.getByRole("button", { name: "완료" }).click();
  await topology.getByRole("button", { name: "저장소", exact: true }).press("Enter");
  await topology.getByRole("button", { name: "워크트리 지구" }).press("Enter");
  await gpu.waitFor();
  await topology.getByRole("region", { name: "워크트리 개요" }).screenshot({ path: join(evidence, "districts-ko.png") });
  await gpu.evaluate(canvas => canvas.getContext("webgl2").getExtension("WEBGL_lose_context").loseContext());
  await topology.getByText("WebGL을 사용할 수 없습니다. 2D 목록에서 저장소를 선택하세요.").waitFor();
  await topology.getByRole("button", { name: "atlas 열린 워크트리 2개" }).press("Enter");
  assert.equal(await wideGraph.getByRole("button").count(), 2);
  await topology.getByRole("button", { name: "설정", exact: true }).click();
  await topologyAcceleration.selectOption("off");
  await topology.getByText("WebGL을 사용할 수 없어 SVG로 연결선을 표시합니다.").waitFor({ state: "hidden" });
  await topologyAcceleration.selectOption("on");
  await gpu.waitFor({ timeout: 5000 });
  assert.equal(await gpu.evaluate(canvas => canvas.getContext("webgl2").isContextLost()), false);
  await topologyAcceleration.selectOption("auto");
  await gpu.waitFor();
  await topologySettings.getByRole("button", { name: "완료" }).press("Enter");
  assert.equal(await wideGraph.getByRole("button").count(), 2);
  await topology.close();
  const compactCommits = compact.locator(".recent-commits");
  await compactCommits.getByText("활동 타임라인", { exact: true }).press("Enter");
  await compactCommits.getByText("Prepare linked review", { exact: true }).waitFor();
  assert.equal(await compactCommits.getByText("Update the fictional guide", { exact: true }).count(), 0);
  assert.ok(await compact.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compact.screenshot({ path: join(evidence, "recent-commits-ko.png"), fullPage: true });
  execFileSync("git", ["-C", linked, "mv", "previous guide.txt", "current guide.txt"]);
  await compactRepositories.press("Enter");
  const atlasSummary = compactRepositoryGraph.getByRole("button", { name: "atlas 열린 워크트리 2개" });
  await atlasSummary.getByText("마지막 확인: 변경 없음 2개 · 변경 0개", { exact: true }).waitFor();
  await compact.getByRole("button", { name: "새로 고침" }).click();
  await atlasSummary.getByText("마지막 확인: 변경 없음 1개 · 변경 1개", { exact: true }).waitFor();
  assert.equal(await compact.getByRole("heading", { name: "atlas-review", exact: true }).count(), 1);
  await compact.getByRole("region", { name: "워크트리 개요" })
    .screenshot({ path: join(evidence, "repository-observation-ko.png") });
  await compactRepositories.press("Enter");
  const compactPaths = compact.locator(".changed-paths");
  const compactFilter = compactPaths.getByRole("searchbox", { name: "표시된 경로 검색" });
  await compactFilter.fill("previous guide");
  await compactPaths.getByRole("status").getByText("일치하는 경로 1").waitFor();
  await compactPaths.getByText("current guide.txt", { exact: true }).waitFor();
  assert.ok(await compact.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compact.screenshot({ path: join(evidence, "filtered-paths-ko.png"), fullPage: true });
  await compactPaths.getByRole("button", { name: "파일 변경 내용 읽기 current guide.txt" }).press("Enter");
  const compactFilePatch = compactPaths.locator("pre");
  await compactFilePatch.waitFor();
  assert.ok((await compactFilePatch.textContent())?.includes("rename from previous guide.txt"));
  assert.ok((await compactFilePatch.textContent())?.includes("rename to current guide.txt"));
  assert.ok(await compact.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compact.screenshot({ path: join(evidence, "staged-path-diff-ko.png"), fullPage: true });

  const compactPatch = compact.locator(".staged-diff");
  await compactPatch.getByText("스테이징된 변경 내용", { exact: true }).press("Enter");
  await compactPatch.getByRole("button", { name: "스테이징된 변경 내용 읽기" }).press("Enter");
  await compactPatch.locator("pre").waitFor();
  assert.ok((await compactPatch.locator("pre").textContent())?.includes("rename to current guide.txt"));
  assert.ok(await compact.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compact.screenshot({ path: join(evidence, "staged-diff-ko.png"), fullPage: true });
  const reviewCommit = compactCommits.getByRole("listitem").filter({ hasText: "Prepare linked review" });
  const readCommit = reviewCommit.getByRole("button", { name: /^커밋 변경 내용 읽기 / });
  await readCommit.press("Enter");
  const commitPatch = reviewCommit.locator("pre");
  await commitPatch.waitFor();
  const commitText = await commitPatch.textContent();
  assert.ok(commitText?.includes("previous guide.txt") && commitText.includes("+Fictional guide"));
  assert.ok(!commitText?.includes("current guide.txt"));
  assert.equal(await readCommit.evaluate(button => document.activeElement === button), true);
  assert.equal(await readCommit.getAttribute("aria-pressed"), "true");
  assert.ok(await compact.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compact.screenshot({ path: join(evidence, "commit-diff-ko.png"), fullPage: true });


  await compact.getByRole("navigation", { name: "워크트리" }).getByRole("button", { name: /^atlas main$/ }).click();
  await compact.getByRole("heading", { name: "atlas", exact: true }).waitFor();
  assert.equal(await compact.getByLabel("요청 초안").inputValue(), "Keep this draft while opening a linked worktree.");
  assert.equal(await compactCommits.locator(".row-patch").count(), 0);
  await links.waitFor({ state: "hidden" });
  await compact.locator(".session-drafts summary").click();
  const sessionName = compact.getByLabel("초안 이름");
  const composer = compact.getByLabel("요청 초안");
  const sessions = compact.getByRole("combobox", { name: "편집할 초안" });
  await sessionName.fill("Investigate");
  await sessionName.press("Enter");
  await sessions.waitFor();
  assert.equal(await sessions.inputValue(), "Investigate");
  assert.equal(await composer.inputValue(), "");
  await composer.fill("Look at the logs.");
  await sessionName.fill("Review");
  await sessionName.press("Enter");
  await compact.waitForFunction(() => document.querySelector(".session-drafts select")?.value === "Review");
  await composer.fill("Review the diff.");
  await sessions.selectOption("");
  await compact.waitForFunction(() => document.querySelector("#request-draft")?.value === "Keep this draft while opening a linked worktree.");
  await sessions.selectOption("Investigate");
  await compact.waitForFunction(() => document.querySelector("#request-draft")?.value === "Look at the logs.");
  await compact.close();
  host.close();

  host = startHost("ko-KR");
  const restored = await newPage(host, { width: 360, height: 640 }, true);
  await restored.getByRole("heading", { name: "atlas", exact: true }).waitFor();
  assert.equal(await restored.getByLabel("요청 초안").inputValue(), "Look at the logs.");
  await restored.getByRole("button", { name: "워크트리 살펴보기", exact: true }).press("Enter");
  const restoredInspector = restored.getByRole("region", { name: "워크트리 정보" });
  const namedDraftCount = restoredInspector.locator("dl > div").filter({ hasText: "이름 있는 초안" });
  assert.equal(await namedDraftCount.locator("dd").textContent(), "2");
  const restoredOverview = restored.getByRole("button", { name: "저장소", exact: true });
  await restoredOverview.press("Enter");
  await restoredInspector.waitFor({ state: "hidden" });
  await restoredOverview.press("Enter");
  assert.equal(await restored.getByRole("button", { name: "워크트리 살펴보기", exact: true }).getAttribute("aria-pressed"), "false");
  assert.equal(await restored.getByLabel("요청 초안").inputValue(), "Look at the logs.");
  await restored.locator(".session-drafts summary").click();
  const restoredSessions = restored.getByRole("combobox", { name: "편집할 초안" });
  assert.equal(await restoredSessions.inputValue(), "Investigate");
  await restoredSessions.selectOption("Review");
  await restored.waitForFunction(() => document.querySelector("#request-draft")?.value === "Review the diff.");

  const imeName = restored.getByLabel("초안 이름");
  await imeName.focus();
  await imeName.evaluate(input => {
    const form = input.form;
    form.dataset.testSubmissions = "0";
    form.addEventListener("submit", () => {
      form.dataset.testSubmissions = String(Number(form.dataset.testSubmissions) + 1);
    });
    input.dispatchEvent(new KeyboardEvent("keydown", {
      key: "Unidentified", keyCode: 229, bubbles: true, cancelable: true,
    }));
  });
  await restored.keyboard.insertText("한");
  await imeName.press("Enter");
  assert.equal(await imeName.evaluate(input => input.form.dataset.testSubmissions), "0");
  assert.equal(await imeName.inputValue(), "한");
  await imeName.press("Enter");
  await restored.waitForFunction(() => document.querySelector(".session-drafts select")?.value === "한");

  await restored.getByLabel("요청 초안").fill("Keep this edit through the rename.");
  await imeName.fill("검토 노트");
  await restored.getByRole("button", { name: "선택한 초안 이름 변경" }).press("Enter");
  await restored.waitForFunction(() => document.querySelector(".session-drafts select")?.value === "검토 노트");
  assert.equal(await restoredSessions.locator('option[value="한"]').count(), 0);
  assert.equal(await restored.getByLabel("요청 초안").inputValue(), "Keep this edit through the rename.");
  await restored.screenshot({ path: join(evidence, "renamed-draft-ko.png"), fullPage: true });
  await restored.close();
  host.close();

  host = startHost("ko-KR");
  const reopened = await newPage(host, { width: 360, height: 640 }, true);
  await reopened.getByRole("heading", { name: "atlas", exact: true }).waitFor();
  assert.equal(await reopened.getByLabel("요청 초안").inputValue(), "Keep this edit through the rename.");
  await reopened.locator(".session-drafts summary").click();
  assert.equal(await reopened.getByRole("combobox", { name: "편집할 초안" }).inputValue(), "검토 노트");
  await reopened.getByLabel("요청 초안").fill("Pending change to the named draft.");
  const deleteDraft = reopened.getByRole("button", { name: "초안 삭제" });
  const deleteDialog = reopened.getByRole("dialog", { name: "이 초안을 삭제할까요?" });
  await deleteDraft.press("Enter");
  await deleteDialog.getByText("검토 노트", { exact: true }).waitFor();
  assert.equal(await deleteDialog.getByRole("button", { name: "취소" }).evaluate(button => button === document.activeElement), true);
  const dialogBox = await deleteDialog.boundingBox();
  assert.ok(dialogBox && dialogBox.x >= 0 && dialogBox.x + dialogBox.width <= 360);
  await reopened.screenshot({ path: join(evidence, "delete-draft-ko.png") });
  await reopened.keyboard.press("Escape");
  await deleteDialog.waitFor({ state: "hidden" });
  assert.equal(await deleteDraft.evaluate(button => button === document.activeElement), true);
  assert.equal(await reopened.getByLabel("요청 초안").inputValue(), "Pending change to the named draft.");

  await deleteDraft.press("Enter");
  await reopened.keyboard.press("Tab");
  assert.equal(await deleteDialog.getByRole("button", { name: "초안 삭제" }).evaluate(button => button === document.activeElement), true);
  await reopened.keyboard.press("Enter");
  await deleteDialog.waitFor({ state: "hidden" });
  await reopened.waitForFunction(() => document.querySelector(".session-drafts select")?.value === "");
  assert.equal(await reopened.locator(".session-drafts summary").evaluate(summary => summary === document.activeElement), true);
  assert.equal(await reopened.getByLabel("요청 초안").inputValue(), "Keep this draft while opening a linked worktree.");
  await reopened.close();
  host.close();

  host = startHost("ko-KR");
  const afterDelete = await newPage(host, { width: 360, height: 640 }, true);
  await afterDelete.getByRole("heading", { name: "atlas", exact: true }).waitFor();
  await afterDelete.locator(".session-drafts summary").click();
  const remainingDrafts = afterDelete.getByRole("combobox", { name: "편집할 초안" });
  assert.deepEqual(await remainingDrafts.locator("option").evaluateAll(options => options.map(option => option.value)), ["", "Investigate", "Review"]);
  assert.equal(await remainingDrafts.inputValue(), "");
  assert.equal(await afterDelete.getByLabel("요청 초안").inputValue(), "Keep this draft while opening a linked worktree.");
  await remainingDrafts.selectOption("Investigate");
  await afterDelete.waitForFunction(() => document.querySelector("#request-draft")?.value === "Look at the logs.");
  await afterDelete.getByLabel("요청 초안").fill("Keep this named draft after closing.");
  const closeWorktree = afterDelete.getByRole("button", { name: "워크트리 닫기" });
  const reopenedRail = afterDelete.getByRole("navigation", { name: "워크트리" });
  await closeWorktree.press("Enter");
  await afterDelete.getByRole("heading", { name: "orbit", exact: true }).waitFor();
  await afterDelete.waitForFunction(() => document.activeElement?.querySelector("strong")?.textContent === "orbit");
  assert.equal(await reopenedRail.getByRole("button", { name: /atlas main/ }).count(), 0);
  await closeWorktree.click();
  await afterDelete.getByRole("heading", { name: "atlas-review", exact: true }).waitFor();
  await afterDelete.getByRole("region", { name: "연결된 워크트리" }).waitFor({ state: "hidden" });
  await afterDelete.keyboard.press("Control+k");
  const closedSwitcher = afterDelete.getByRole("dialog", { name: "워크트리 전환" });
  await closedSwitcher.getByRole("searchbox").fill("Investigate");
  assert.equal(await closedSwitcher.getByRole("listitem").count(), 0);
  await closedSwitcher.getByRole("searchbox").fill("atlas");
  assert.equal(await closedSwitcher.getByRole("listitem").count(), 1);
  await closedSwitcher.getByRole("button", { name: /atlas.*닫힘.*다시 열기/ }).waitFor();
  await afterDelete.keyboard.press("Escape");
  await closedSwitcher.waitFor({ state: "hidden" });
  await closeWorktree.press("Enter");
  await closeWorktree.waitFor({ state: "hidden" });
  await afterDelete.waitForFunction(() => document.activeElement?.id === "worktree-path");
  assert.equal(await reopenedRail.getByRole("button").count(), 0);
  await afterDelete.screenshot({ path: join(evidence, "closed-worktrees-ko.png") });
  await afterDelete.close();
  host.close();

  host = startHost("ko-KR");
  const afterClose = await newPage(host, { width: 360, height: 640 }, true);
  const closedMenu = afterClose.locator(".closed-worktrees");
  await closedMenu.getByText("닫힌 워크트리", { exact: true }).press("Enter");
  const reopenOrbit = closedMenu.getByRole("button", { name: /^orbit / });
  await reopenOrbit.press("Enter");
  await afterClose.getByRole("heading", { name: "orbit", exact: true }).waitFor();
  await afterClose.getByLabel("요청 초안").fill("Preserve this separate draft while reopening.");
  await closedMenu.getByRole("button", { name: /^atlas / }).press("Enter");
  await afterClose.getByRole("heading", { name: "atlas", exact: true }).waitFor();
  await afterClose.waitForFunction(() => document.activeElement?.querySelector("strong")?.textContent === "atlas");
  const reopenedOverview = afterClose.getByRole("button", { name: "저장소", exact: true });
  await reopenedOverview.press("Enter");
  const reopenedGroups = afterClose.getByRole("group", { name: "관계도 저장소" });
  await reopenedGroups.getByRole("button", { name: "atlas 열린 워크트리 1개" }).getByText("마지막 확인: 변경 없음 1개 · 변경 0개", { exact: true }).waitFor();
  await reopenedOverview.press("Enter");
  assert.equal(await reopenedOverview.evaluate(button => button === document.activeElement), true);
  const afterCloseRail = afterClose.getByRole("navigation", { name: "워크트리" });
  assert.equal(await afterCloseRail.getByRole("button").count(), 2);
  assert.equal(await closedMenu.getByRole("button", { name: /^atlas / }).count(), 0);
  await afterClose.locator(".session-drafts summary").click();
  const reopenedDraft = afterClose.getByRole("combobox", { name: "편집할 초안" });
  assert.equal(await reopenedDraft.inputValue(), "Investigate");
  assert.equal(await afterClose.getByLabel("요청 초안").inputValue(), "Keep this named draft after closing.");
  await reopenedDraft.selectOption("");
  await afterClose.waitForFunction(() => document.querySelector("#request-draft")?.value === "Keep this draft while opening a linked worktree.");
  await afterCloseRail.getByRole("button", { name: /^orbit / }).press("Enter");
  await afterClose.waitForFunction(() => document.querySelector("#request-draft")?.value === "Preserve this separate draft while reopening.");
  const draftEditor = afterClose.getByLabel("요청 초안");
  const copyName = afterClose.getByLabel("초안 이름");
  const copyButton = afterClose.getByRole("button", { name: "초안 복제" });
  await draftEditor.fill("Original draft with pending edits.");
  await copyName.fill("Variation");
  await copyButton.press("Enter");
  const copySelector = afterClose.getByRole("combobox", { name: "편집할 초안" });
  await afterClose.waitForFunction(() => document.querySelector(".draft-selection select")?.value === "Variation");
  assert.equal(await draftEditor.inputValue(), "Original draft with pending edits.");
  assert.equal(await draftEditor.evaluate(element => element === document.activeElement), true);
  await draftEditor.fill("Only the variation changes.");
  await copySelector.selectOption("");
  await afterClose.waitForFunction(() => document.querySelector("#request-draft")?.value === "Original draft with pending edits.");
  await copySelector.selectOption("Variation");
  await afterClose.waitForFunction(() => document.querySelector("#request-draft")?.value === "Only the variation changes.");
  assert.ok(await afterClose.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await afterClose.screenshot({ path: join(evidence, "duplicate-draft-ko.png"), fullPage: true });
  await afterClose.close();
  host.close();
  host = startHost("ko-KR");
  const afterDuplicate = await newPage(host, { width: 360, height: 640 }, true);
  await afterDuplicate.getByRole("heading", { name: "orbit", exact: true }).waitFor();
  assert.equal(await afterDuplicate.getByLabel("요청 초안").inputValue(), "Only the variation changes.");
  const restoredActivity = afterDuplicate.locator(".recent-commits");
  await restoredActivity.getByText("활동 타임라인", { exact: true }).press("Enter");
  const restoredFilters = restoredActivity.getByRole("group", { name: "활동 출처" });
  await restoredFilters.getByRole("button", { name: "작업공간" }).press("Enter");
  await restoredActivity.getByText("초안 복제됨", { exact: true }).waitFor();
  assert.equal(await restoredActivity.getByText("Prepare linked review", { exact: true }).count(), 0);
  const koreanSearch = restoredActivity.getByRole("searchbox", {name:"타임라인 검색"});
  const savedEvents = restoredActivity.getByText("초안을 로컬에 저장함", {exact:true});
  assert.ok(await savedEvents.count()>0);
  await koreanSearch.fill("Only the variation changes.");
  assert.equal(await restoredActivity.getByRole("listitem").count(),0);
  await koreanSearch.fill("복제");
  await restoredActivity.getByText("초안 복제됨", { exact:true }).waitFor();
  assert.equal(await savedEvents.count(),0);
  await koreanSearch.press("Escape");
  assert.ok(await restoredActivity.evaluate(el=>el.scrollWidth<=el.clientWidth));
  await restoredActivity.screenshot({ path: join(evidence, "activity-timeline-ko.png") });
  await restoredActivity.getByText("활동 타임라인", { exact: true }).press("Enter");
  const switchDraft = afterDuplicate.getByLabel("요청 초안");
  await switchDraft.fill("Unsaved variation before switching.");
  await afterDuplicate.keyboard.press("Control+k");
  const switcher = afterDuplicate.getByRole("dialog", { name: "워크트리 전환" });
  const search = switcher.getByRole("searchbox");
  await search.fill("no-matching-worktree");
  await switcher.getByRole("status").getByText("일치하는 워크트리가 없습니다.").waitFor();
  await afterDuplicate.keyboard.press("Escape");
  await switcher.waitFor({ state: "hidden" });
  assert.equal(await switchDraft.evaluate(element => element === document.activeElement), true);
  assert.equal(await switchDraft.inputValue(), "Unsaved variation before switching.");

  await afterDuplicate.keyboard.press("Control+k");
  await search.fill("atlas");
  assert.equal(await switcher.getByRole("listitem").count(), 2);
  await search.press("Enter");
  assert.equal(await switcher.isVisible(), true);
  await search.fill("Atlas-Review");
  await afterDuplicate.screenshot({ path: join(evidence, "switch-worktree-ko.png") });
  await search.press("Enter");
  await switcher.waitFor({ state: "hidden" });
  await afterDuplicate.getByRole("heading", { name: "atlas-review", exact: true }).waitFor();
  await afterDuplicate.waitForFunction(() => document.activeElement?.querySelector("strong")?.textContent === "atlas-review");

  await afterDuplicate.getByRole("button", { name: "워크트리 전환", exact: true }).click();
  for (const hidden of ["Unsaved variation before switching", "Investigate"]) {
    await search.fill(hidden);
    assert.equal(await switcher.getByRole("listitem").count(), 0);
  }
  await search.fill("VaRiAtIoN");
  const variation = switcher.getByRole("button", { name: /orbit.*Variation/ });
  assert.equal(await variation.count(), 1);
  assert.ok(!(await variation.innerText()).includes("Unsaved variation before switching"));
  assert.ok(await switcher.evaluate(dialog => dialog.scrollWidth <= dialog.clientWidth));
  await switcher.screenshot({ path: join(evidence, "draft-search-ko.png") });
  await search.press("Enter");
  await switcher.waitFor({ state: "hidden" });
  await afterDuplicate.waitForFunction(() => document.querySelector("#request-draft")?.value === "Unsaved variation before switching.");
  await afterDuplicate.locator(".session-drafts summary").getByText("Variation", {exact:true}).waitFor();
  const savedProfile = await readFile(join(state, "workspace-v1.json"), "utf8");
  assert.ok(!savedProfile.includes("Prepare linked review") && !savedProfile.includes("recent_commits"));
  assert.ok(!savedProfile.includes("launchers"));
  assert.ok(!savedProfile.includes("active_upstream") && !savedProfile.includes("staged_diff") &&
    !savedProfile.includes("staged_path_diff") && !savedProfile.includes("commit_diff"));
  // A path reused by an independent repository must not retain its previous relationship.
  execFileSync("git", ["-C", atlas, "worktree", "remove", "--force", linked]);
  execFileSync("git", ["init", "-q", "-b", "independent", linked]);
  const currentRail = afterDuplicate.getByRole("navigation", { name: "워크트리" });
  await currentRail.getByRole("button", { name: /^atlas-review / }).press("Enter");
  await afterDuplicate.getByRole("heading", { name: "atlas-review", exact: true }).waitFor();
  await afterDuplicate.getByRole("button", { name: "새로 고침" }).click();
  await currentRail.getByRole("button", { name: "atlas-review independent" }).waitFor();
  await restoredActivity.getByText("활동 타임라인", { exact: true }).press("Enter");
  await restoredFilters.getByRole("button", { name: "작업공간" }).press("Enter");
  await restoredActivity.getByText("워크트리 열림", { exact: true }).waitFor();
  assert.equal(await restoredActivity.getByRole("listitem").count(), 1);
  const currentGraph = afterDuplicate.getByRole("group", { name: "관계도 워크트리" });
  await afterDuplicate.getByRole("button", { name: "현재 저장소만 보기" }).press("Enter");
  await currentGraph.getByRole("button", { name: "atlas-review independent" }).waitFor();
  assert.equal(await currentGraph.getByRole("button").count(), 1);

  // A worktree opened after its peer was inspected uses the new listing.
  const fresh = join(fixture, "atlas-fresh");
  execFileSync("git", ["-C", atlas, "worktree", "add", "-qb", "fresh", fresh]);
  await afterDuplicate.getByLabel("Git 워크트리 폴더").fill(fresh);
  await afterDuplicate.getByLabel("Git 워크트리 폴더").press("Enter");
  await afterDuplicate.getByRole("heading", { name: "atlas-fresh", exact: true }).waitFor();
  await currentGraph.getByRole("button", { name: "atlas main" }).waitFor();
  assert.equal(await currentGraph.getByRole("button").count(), 2);
  // Repository-scoped topology must make every open worktree reachable.
  for (let index = 1; index <= 7; index++) {
    const name = "atlas-page-" + index;
    const directory = index === 6
      ? join(fixture, "long-worktree-container-with-readable-path", "nested-worktree-location")
      : fixture;
    await mkdir(directory, { recursive: true });
    const path = join(directory, name);
    execFileSync("git", ["-C", atlas, "worktree", "add", "-qb", "page-" + index, path]);
    await afterDuplicate.getByLabel("Git 워크트리 폴더").fill(path);
    await afterDuplicate.getByLabel("Git 워크트리 폴더").press("Enter");
    await afterDuplicate.getByRole("heading", { name, exact: true }).waitFor();
  }
  const previousPage = afterDuplicate.getByRole("button", { name: "이전 워크트리" });
  const nextPage = afterDuplicate.getByRole("button", { name: "다음 워크트리" });
  await afterDuplicate.getByText("워크트리 9개 중 9–9", { exact: true }).waitFor();
  assert.equal(await currentGraph.getByRole("button").count(), 1);
  assert.equal(await nextPage.getAttribute("aria-disabled"), "true");
  assert.ok(await nextPage.evaluate(button => Number(getComputedStyle(button).opacity) < 1));
  await nextPage.press("Enter");
  assert.equal(await currentGraph.getByRole("button").count(), 1);
  await previousPage.press("Enter");
  await afterDuplicate.getByText("워크트리 9개 중 1–8", { exact: true }).waitFor();
  assert.equal(await previousPage.evaluate(button => button === document.activeElement), true);
  assert.equal(await previousPage.getAttribute("aria-disabled"), "true");
  await afterDuplicate.waitForFunction(() => {
    const labels = document.querySelectorAll(".topology-node strong");
    return labels.length === 8 && Array.from(labels).every(label => label.scrollWidth <= label.clientWidth);
  });
  const compactRows = await currentGraph.getByRole("button").evaluateAll(buttons =>
    new Set(buttons.map(button => Math.round(button.getBoundingClientRect().top))).size);
  assert.equal(compactRows, 4);
  await afterDuplicate.getByRole("region", { name: "워크트리 개요" })
    .screenshot({ path: join(evidence, "topology-paged-compact-ko-first.png") });
  // Exercise pagination together with a selected long-path inspector at compact width.
  const pagedInspect = afterDuplicate.getByRole("button", { name: "워크트리 살펴보기", exact: true });
  await pagedInspect.press("Enter");
  const longPathNode = currentGraph.getByRole("button", { name: "atlas-page-6 page-6" });
  await longPathNode.press("Enter");
  const pagedInspector = afterDuplicate.getByRole("region", { name: "워크트리 정보" });
  await pagedInspector.getByRole("status").getByText("atlas-page-6", { exact: true }).waitFor();
  const pagedDraft = afterDuplicate.getByLabel("요청 초안");
  const beforePagingDraft = await pagedDraft.inputValue();
  const graphBox = await currentGraph.boundingBox();
  const pagerBox = await previousPage.boundingBox();
  const inspectorBox = await pagedInspector.boundingBox();
  assert.ok(graphBox && pagerBox && inspectorBox);
  assert.ok(pagerBox.y >= graphBox.y + graphBox.height && pagerBox.y + pagerBox.height <= inspectorBox.y);
  console.log("Compact inspector pager geometry:", JSON.stringify({
    graphToPager: Math.round(pagerBox.y - graphBox.y - graphBox.height),
    inspectorHeight: Math.round(inspectorBox.height),
  }));
  await afterDuplicate.getByRole("region", { name: "워크트리 개요" })
    .screenshot({ path: join(evidence, "topology-paged-inspector-compact-ko.png") });
  let pagerTabs = 0;
  while (!(await nextPage.evaluate(button => button === document.activeElement)) && pagerTabs < 5) {
    await afterDuplicate.keyboard.press("Tab");
    pagerTabs++;
  }
  assert.ok(await nextPage.evaluate(button => button === document.activeElement));
  assert.equal(pagerTabs, 2);
  console.log("Compact inspector keyboard steps to next page:", pagerTabs);
  await afterDuplicate.keyboard.press("Enter");
  await afterDuplicate.getByText("워크트리 9개 중 9–9", { exact: true }).waitFor();
  assert.ok(await nextPage.evaluate(button => button === document.activeElement));
  assert.equal(await afterDuplicate.getByRole("heading", { name: "atlas-page-7", exact: true }).count(), 1);
  assert.equal(await pagedDraft.inputValue(), beforePagingDraft);
  await pagedInspector.getByRole("status").getByText("atlas-page-6", { exact: true }).waitFor();
  await pagedInspect.press("Enter");
  await pagedInspector.waitFor({ state: "hidden" });
  await previousPage.press("Enter");
  await afterDuplicate.getByText("워크트리 9개 중 1–8", { exact: true }).waitFor();
  await afterDuplicate.setViewportSize({ width: 1280, height: 800 });
  await afterDuplicate.waitForFunction(() => {
    const buttons = Array.from(document.querySelectorAll(".topology-node"));
    return new Set(buttons.map(button => Math.round(button.getBoundingClientRect().top))).size === 2;
  });
  await afterDuplicate.getByRole("region", { name: "워크트리 개요" })
    .screenshot({ path: join(evidence, "topology-paged-wide-ko-first.png") });
  await afterDuplicate.setViewportSize({ width: 360, height: 640 });
  await afterDuplicate.waitForFunction(() => {
    const buttons = Array.from(document.querySelectorAll(".topology-node"));
    return new Set(buttons.map(button => Math.round(button.getBoundingClientRect().top))).size === 4;
  });
  await currentGraph.getByRole("button", { name: "atlas main" }).press("Enter");
  await afterDuplicate.getByRole("heading", { name: "atlas", exact: true }).waitFor();
  await nextPage.press("Enter");
  await currentGraph.getByRole("button", { name: "atlas-page-7 page-7" }).press("Enter");
  await afterDuplicate.getByRole("heading", { name: "atlas-page-7", exact: true }).waitFor();
  assert.equal(await currentGraph.getByRole("button", { name: "atlas-page-7 page-7" }).getAttribute("aria-pressed"), "true");
  await previousPage.press("Enter");
  await afterDuplicate.getByText("워크트리 9개 중 1–8", { exact: true }).waitFor();
  // Selecting the already-active worktree must return to its page without changing workspace.
  await currentRail.getByRole("button", { name: "atlas-page-7 page-7" }).press("Enter");
  await afterDuplicate.getByText("워크트리 9개 중 9–9", { exact: true }).waitFor();
  assert.equal(await currentGraph.getByRole("button", { name: "atlas-page-7 page-7" }).getAttribute("aria-pressed"), "true");
  await previousPage.press("Enter");
  await currentRail.getByRole("button", { name: "atlas main" }).press("Enter");
  await afterDuplicate.getByRole("heading", { name: "atlas", exact: true }).waitFor();
  await currentRail.getByRole("button", { name: "atlas-page-7 page-7" }).press("Enter");
  await afterDuplicate.getByText("워크트리 9개 중 9–9", { exact: true }).waitFor();
  assert.ok(await afterDuplicate.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await afterDuplicate.getByRole("region", { name: "워크트리 개요" })
    .screenshot({ path: join(evidence, "topology-paged-compact-ko.png") });
  // The repository overview pages independently from the selected repository.
  for (let index = 1; index <= 6; index++) {
    const name = "repo-extra-" + index;
    const path = join(fixture, name);
    execFileSync("git", ["init", "-q", "-b", "main", path]);
    await afterDuplicate.getByLabel("Git 워크트리 폴더").fill(path);
    await afterDuplicate.getByLabel("Git 워크트리 폴더").press("Enter");
    await afterDuplicate.getByRole("heading", { name, exact: true }).waitFor();
  }
  const repoOverview = afterDuplicate.getByRole("button", { name: "저장소", exact: true });
  await repoOverview.press("Enter");
  const repoGraph = afterDuplicate.getByRole("group", { name: "관계도 저장소" });
  await afterDuplicate.getByText("저장소 9개 중 9–9", { exact: true }).waitFor();
  assert.equal(await repoGraph.getByRole("button").count(), 1);
  await afterDuplicate.getByRole("button", { name: "이전 저장소" }).press("Enter");
  await afterDuplicate.getByText("저장소 9개 중 1–8", { exact: true }).waitFor();
  assert.equal(await repoGraph.getByRole("button").count(), 8);
  await repoGraph.getByRole("button", { name: "atlas 열린 워크트리 9개" }).press("Enter");
  await afterDuplicate.getByText("저장소: atlas", { exact: true }).waitFor();
  await afterDuplicate.getByText("워크트리 9개 중 1–8", { exact: true }).waitFor();
  assert.equal(await afterDuplicate.getByRole("heading", { name: "repo-extra-6", exact: true }).count(), 1);
  await afterDuplicate.getByRole("button", { name: "다음 워크트리" }).press("Enter");
  await currentGraph.getByRole("button", { name: "atlas-page-7 page-7" }).press("Enter");
  await afterDuplicate.getByRole("heading", { name: "atlas-page-7", exact: true }).waitFor();
  await afterDuplicate.getByText("저장소: atlas", { exact: true }).waitFor();
  await afterDuplicate.getByRole("button", { name: "저장소 범위 해제" }).press("Enter");
  await afterDuplicate.getByText("저장소: atlas", { exact: true }).waitFor({ state: "hidden" });
  assert.equal(await repoOverview.evaluate(button => button === document.activeElement), true);
  assert.ok(await afterDuplicate.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  // Preserve direct sidebar opening as an independent path to a newly observed worktree.
  const sidebarPath = join(fixture, "atlas-sidebar");
  execFileSync("git", ["-C", atlas, "worktree", "add", "-qb", "sidebar", sidebarPath]);
  await afterDuplicate.getByLabel("요청 초안").fill("Keep the page-seven draft while using the sidebar.");
  await afterDuplicate.getByRole("button", { name: "새로 고침" }).click();
  const sidebarLinked = afterDuplicate.getByRole("region", { name: "연결된 워크트리" }).getByRole("button", { name: /sidebar/ });
  await sidebarLinked.press("Enter");
  await afterDuplicate.getByRole("heading", { name: "atlas-sidebar", exact: true }).waitFor();
  await afterDuplicate.waitForFunction(() => document.activeElement?.querySelector("strong")?.textContent === "atlas-sidebar");
  await currentRail.getByRole("button", { name: "atlas-page-7 page-7" }).press("Enter");
  await afterDuplicate.waitForFunction(() => document.querySelector("#request-draft")?.value === "Keep the page-seven draft while using the sidebar.");
  // Project skill discovery is explicit, local to the chosen worktree, and never activates code.
  const skillsRoot = join(fixture, "repo-extra-6");
  const sharedSkill = join(skillsRoot, ".agents", "skills", "sample-skill");
  const claudeSkill = join(skillsRoot, ".claude", "skills", "sample-skill");
  const invalidSkill = join(skillsRoot, ".agents", "skills", "invalid-skill");
  for (const directory of [sharedSkill, claudeSkill, invalidSkill]) await mkdir(directory, { recursive: true });
  await mkdir(join(sharedSkill, "scripts"), { recursive: true });
  const marker = join(sharedSkill, "scripts", "executed");
  await writeFile(join(sharedSkill, "scripts", "tool.sh"), '#!/bin/sh\nprintf ran > "$(dirname "$0")/executed"\n', { mode: 0o755 });
  const sharedFile = join(sharedSkill, "SKILL.md");
  await writeFile(sharedFile, "---\nname: sample-skill\ndescription: Inspect fictional changes\ncompatibility: Git\n---\n# Fictional first instructions\n<script>window.skillExecuted=true</script>\n");
  await mkdir(join(sharedSkill, "agents"));
  await writeFile(join(sharedSkill, "agents", "openai.yaml"), "policy:\n  allow_implicit_invocation: false\n");
  await writeFile(join(claudeSkill, "SKILL.md"), "---\nname: sample-skill\ndescription: Claude project variant\nuser-invocable: false\n---\nDifferent fictional body.");
  await writeFile(join(invalidSkill, "SKILL.md"), "---\nname: wrong-name\ndescription: Invalid metadata fixture\n---\nInvalid body.");
  const outsideHardlink = join(fixture, "outside-hardlink.md");
  await writeFile(outsideHardlink, "---\nname: hardlink-skill\ndescription: Hardlink fixture must not be displayed\n---\nOutside body.");
  const hardlinkSkill = join(skillsRoot, ".agents", "skills", "hardlink-skill");
  await mkdir(hardlinkSkill);
  await link(outsideHardlink, join(hardlinkSkill, "SKILL.md"));
  if (process.platform !== "win32") {
    const outside = join(fixture, "outside-skill");
    await mkdir(outside);
    await writeFile(join(outside, "SKILL.md"), "---\nname: outside-skill\ndescription: Outside fixture must not be displayed\n---\nOutside body.");
    await symlink(outside, join(skillsRoot, ".agents", "skills", "outside-skill"));
  }
  await currentRail.getByRole("button", { name: "repo-extra-6 main" }).press("Enter");
  await afterDuplicate.getByRole("heading", { name: "repo-extra-6", exact: true }).waitFor();
  await afterDuplicate.locator(".session-drafts summary").press("Enter");
  await afterDuplicate.getByLabel("초안 이름").fill("Variation");
  await afterDuplicate.getByRole("button", { name: "초안 만들기" }).press("Enter");
  await afterDuplicate.locator(".session-drafts summary").getByText("Variation", { exact: true }).waitFor();
  await afterDuplicate.getByLabel("요청 초안").fill("Preserve this draft while browsing skills.");
  await afterDuplicate.getByRole("button", { name: "스킬", exact: true }).press("Enter");
  const skillCatalog = afterDuplicate.getByRole("region", { name: "프로젝트 스킬" });
  await skillCatalog.getByText("현재 워크트리에서 프로젝트 스킬을 검색하세요.", { exact: true }).waitFor();
  const scanSkills = skillCatalog.getByRole("button", { name: "프로젝트 스킬 검색" });
  await scanSkills.press("Enter");
  await skillCatalog.getByText("Inspect fictional changes", { exact: true }).waitFor();
  const sharedPolicyRow = skillCatalog.getByRole("listitem").filter({hasText:"Inspect fictional changes"});
  const claudePolicyRow = skillCatalog.getByRole("listitem").filter({hasText:"Claude project variant"});
  await sharedPolicyRow.locator("dl > div").filter({hasText:"모델 자동 호출"}).getByText("메타데이터상 비활성화", {exact:true}).waitFor();
  await sharedPolicyRow.locator("dl > div").filter({hasText:"사용자 호출"}).getByText("메타데이터상 허용", {exact:true}).waitFor();
  await claudePolicyRow.locator("dl > div").filter({hasText:"모델 자동 호출"}).getByText("메타데이터상 허용", {exact:true}).waitFor();
  await claudePolicyRow.locator("dl > div").filter({hasText:"사용자 호출"}).getByText("메타데이터상 비활성화", {exact:true}).waitFor();
  await skillCatalog.getByText("잘못된 메타데이터", { exact: true }).waitFor();
  assert.equal(await skillCatalog.getByText("유효한 메타데이터", { exact: true }).count(), 2);
  assert.equal(await skillCatalog.getByText("Outside fixture must not be displayed", { exact: true }).count(), 0);
  const hardlinkRow = skillCatalog.getByRole("listitem").filter({ hasText: "hardlink-skill" });
  await hardlinkRow.waitFor();
  assert.equal(await hardlinkRow.getByRole("button").count(), 0);
  assert.equal(await skillCatalog.getByText("Hardlink fixture must not be displayed", { exact: true }).count(), 0);
  assert.equal(await skillCatalog.locator("pre").count(), 0);
  const skillSearch = skillCatalog.getByRole("searchbox", { name: "스킬 검색" });
  await skillSearch.fill("fictional");
  const sharedSkillRow = skillCatalog.getByRole("listitem").filter({ hasText: "Inspect fictional changes" });
  const readSkill = sharedSkillRow.getByRole("button", { name: "지침 읽기 sample-skill" });
  await readSkill.press("Enter");
  const skillPreview = skillCatalog.getByRole("region", { name: "스킬 지침" });
  await skillPreview.getByText("# Fictional first instructions", { exact: false }).waitFor();
  assert.ok((await skillPreview.locator("pre").textContent()).includes("<script>window.skillExecuted=true</script>"));
  assert.equal(await afterDuplicate.evaluate(() => window.skillExecuted), undefined);
  await assert.rejects(readFile(marker), { code: "ENOENT" });
  assert.ok(await afterDuplicate.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await skillCatalog.screenshot({ path: join(evidence, "project-skills-ko.png") });
  await writeFile(sharedFile, "---\nname: sample-skill\ndescription: Updated metadata\n---\nNew instructions.");
  await readSkill.press("Enter");
  await skillPreview.getByText("스킬 메타데이터가 변경되었습니다. 프로젝트를 다시 검색하세요.", { exact: true }).waitFor();
  await skillSearch.fill("");
  await scanSkills.press("Enter");
  await skillCatalog.getByText("Updated metadata", { exact: true }).waitFor();
  await afterDuplicate.getByRole("button", { name: "워크스페이스", exact: true }).press("Enter");
  assert.equal(await afterDuplicate.getByLabel("요청 초안").inputValue(), "Preserve this draft while browsing skills.");
  await afterDuplicate.getByRole("button", { name: "설정", exact: true }).click();
  await afterDuplicate.getByLabel("언어").selectOption("english");
  await afterDuplicate.getByLabel("Appearance").selectOption("light");
  await afterDuplicate.waitForFunction(() => document.documentElement.dataset.appearance === "light");
  await afterDuplicate.getByRole("dialog", { name: "Settings" }).getByRole("button", { name: "Done" }).click();
  await afterDuplicate.setViewportSize({ width: 1280, height: 800 });
  await afterDuplicate.getByRole("button", { name: "Skills", exact: true }).press("Enter");
  const englishCatalog = afterDuplicate.getByRole("region", { name: "Project skills" });
  const updatedRow = englishCatalog.getByRole("listitem").filter({ hasText: "Updated metadata" });
  await updatedRow.getByRole("button", { name: "Read instructions sample-skill" }).press("Enter");
  await englishCatalog.getByRole("region", { name: "Skill instructions" }).getByText("New instructions.", { exact: true }).waitFor();
  await englishCatalog.screenshot({ path: join(evidence, "project-skills-en.png") });
  await afterDuplicate.getByRole("navigation", { name: "Worktrees" }).getByRole("button", { name: "atlas-page-7 page-7" }).press("Enter");
  await afterDuplicate.getByRole("heading", { name: "atlas-page-7", exact: true }).waitFor();
  await englishCatalog.getByText("Scan the active worktree to find project skills.", { exact: true }).waitFor();
  const profileAfterSkills = await readFile(join(state, "workspace-v1.json"), "utf8");
  assert.ok(!profileAfterSkills.includes("Updated metadata") && !profileAfterSkills.includes("New instructions."));
  await afterDuplicate.getByRole("button", { name: "Workspace", exact: true }).press("Enter");
  await afterDuplicate.keyboard.press("Control+k");
  const englishSwitcher = afterDuplicate.getByRole("dialog", { name: "Switch worktree" });
  const draftSearch = englishSwitcher.getByRole("searchbox");
  await draftSearch.fill("Variation");
  await draftSearch.press("Enter");
  assert.equal(await englishSwitcher.getByRole("listitem").count(), 2);
  await englishSwitcher.getByRole("button", { name: /orbit.*Active draft: Variation/ }).waitFor();
  await englishSwitcher.getByRole("button", { name: /repo-extra-6.*Active draft: Variation/ }).waitFor();
  await englishSwitcher.screenshot({ path: join(evidence, "draft-search-en.png") });
  await afterDuplicate.keyboard.press("Escape");
  await afterDuplicate.getByLabel("Request draft").fill("Keep draft while inspecting imported catalog.");
  await afterDuplicate.getByRole("button", { name: "Settings", exact: true }).click();
  await afterDuplicate.getByLabel("Language").selectOption("korean");
  await afterDuplicate.getByLabel("화면 모드").selectOption("dark");
  await afterDuplicate.waitForFunction(() => document.documentElement.dataset.appearance === "dark");
  await afterDuplicate.getByRole("dialog", { name: "설정" }).getByRole("button", { name: "완료" }).click();
  await afterDuplicate.setViewportSize({ width: 360, height: 640 });
  await afterDuplicate.getByRole("button", { name: "공급자 목록", exact: true }).press("Enter");
  const compactProvider = afterDuplicate.getByRole("region", { name: "Codex 목록" });
  await compactProvider.getByLabel("로컬 서버 포트").fill(String(await host.providerPort));
  const compactConsent = compactProvider.getByRole("checkbox", { name: "이 엔드포인트를 신뢰하며 서버가 기존 계정, 설정 및 네트워크를 사용할 수 있음을 이해합니다." });
  await compactConsent.check();
  await compactProvider.getByRole("button", { name: "로컬 목록 읽기" }).press("Enter");
  await compactProvider.getByText("공급자 보고 메타데이터 · 유효 권한 및 런타임 미확인").waitFor();
  await compactProvider.getByText("일부 마켓플레이스를 불러오지 못했습니다.").waitFor();
  assert.ok(await afterDuplicate.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  const compactReview = compactProvider.getByRole("listitem").filter({hasText:"review@local"});
  await compactReview.getByText("버전 다름 · 업데이트 미확인",{exact:true}).waitFor();
  await compactReview.getByText("워크스페이스 설정",{exact:true}).waitFor();
  await compactReview.getByText("업데이트 조건").press("Enter");
  await compactReview.getByText("필수",{exact:true}).waitFor();
  await compactReview.screenshot({path:join(evidence,"requirements-ko.png")});
  assert.equal(await compactReview.locator("time").getAttribute("datetime"), "2026-01-01T00:00:00.000Z");
  await compactProvider.getByRole("listitem").filter({hasText:"notes@local"}).getByText("암시적 공식 앱",{exact:true}).waitFor();
  await compactProvider.getByRole("listitem").filter({hasText:"unknown@local"}).getByText("알 수 없는 출처",{exact:true}).waitFor();
  await compactProvider.getByRole("listitem").filter({hasText:"notes@local"}).getByText("버전 일치",{exact:true}).waitFor();
  await compactProvider.getByRole("listitem").filter({hasText:"unknown@local"}).getByText("버전 정보 확인 불가",{exact:true}).waitFor();
  await compactProvider.getByRole("button",{name:"다름 · 1"}).press("Enter");
  assert.equal(await compactProvider.getByRole("listitem").count(),1);
  const compactInspect = compactProvider.getByRole("button", {name:"플러그인 상세 조회: review@local"});
  await compactConsent.check();
  await compactInspect.press("Enter");
  const compactDetails = compactProvider.getByRole("region", {name:"플러그인 구성 상세"});
  await compactDetails.getByRole("heading", {name:"선언된 MCP 서버"}).waitFor();
  await compactDetails.getByText("fixture-docs", {exact:true}).waitFor();
  assert.ok(await compactDetails.evaluate(region => region === document.activeElement));
  assert.ok(await afterDuplicate.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compactDetails.screenshot({path:join(evidence,"provider-plugin-details-ko.png")});
  await compactProvider.screenshot({ path: join(evidence, "provider-catalog-ko.png") });
  await compactDetails.getByRole("button", {name:"동의 항목으로 돌아가기"}).press("Enter");
  assert.ok(await compactConsent.evaluate(input => input === document.activeElement && !input.checked));
  await compactProvider.getByRole("button", { name:"전체 · 3" }).press("Enter");
  await compactConsent.check();
  await compactProvider.getByRole("button", {name:"플러그인 상세 조회: notes@local"}).press("Enter");
  await compactDetails.getByText(/플러그인 정보가 일치하지 않습니다/).waitFor();
  assert.equal(await compactReview.count(),0);
  assert.ok(await compactDetails.evaluate(region => region.scrollWidth <= region.clientWidth));
  await compactDetails.screenshot({path:join(evidence,"provider-conflict-ko.png")});
  const compactRemote = compactProvider.getByRole("button", {name:"원격 큐레이션 목록 읽기"});
  assert.ok(await compactRemote.isDisabled());
  await compactConsent.check();
  await compactRemote.press("Enter");
  await compactProvider.getByRole("listitem").filter({hasText:"review@openai-curated-remote"}).getByText("사용 불가 보고됨", {exact:true}).waitFor();
  await compactProvider.getByText("필수 앱을 사용할 수 없음", {exact:true}).waitFor();
  await compactProvider.getByText("원격 큐레이션 목록", {exact:true}).waitFor();
  assert.equal(await compactDetails.count(), 0);
  assert.ok(await afterDuplicate.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  const remoteKo = compactProvider.getByRole("button", {name:"플러그인 상세 조회: review@openai-curated-remote"});
  assert.ok(await remoteKo.isDisabled());
  await compactConsent.check();
  await remoteKo.press("Enter");
  await compactDetails.getByText("remote-docs", {exact:true}).waitFor();
  assert.ok(await compactDetails.evaluate(region => region === document.activeElement));
  await compactProvider.screenshot({path:join(evidence,"provider-remote-catalog-ko.png")});
  await compactDetails.getByRole("button", {name:"동의 항목으로 돌아가기"}).press("Enter");
  assert.ok(await compactConsent.evaluate(input => input === document.activeElement && !input.checked));
  await compactConsent.check();
  await compactProvider.getByRole("button", { name: "공급자 스킬 읽기" }).press("Enter");
  const compactSkills = compactProvider.getByRole("region", {name:"공급자 스킬 · 서버 기본 범위"});
  await compactSkills.getByText("일부 공급자 스킬을 불러오지 못했습니다.").waitFor();
  await compactSkills.getByText("스킬 21개 중 1–20", {exact:true}).waitFor();
  await compactSkills.getByRole("listitem").filter({hasText:"review@local"}).getByText("저장소", {exact:true}).waitFor();
  assert.ok(await afterDuplicate.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compactSkills.screenshot({path: join(evidence, "provider-skills-ko.png")});
  await afterDuplicate.getByRole("button", { name: "세션", exact: true }).press("Enter");
  await exerciseCompactMcp(afterDuplicate, evidence);
  await afterDuplicate.getByRole("button", { name: "공급자 목록", exact: true }).press("Enter");
  await compactProvider.getByLabel("로컬 서버 포트").fill(String(await host.providerPort));
  const compactMcpConfig = compactProvider.getByRole("region", {name:"작업 공간 MCP 설정"});
  await compactMcpConfig.getByRole("checkbox").check();
  await compactMcpConfig.getByRole("button", {name:"설정된 MCP 서버 읽기"}).press("Enter");
  await compactMcpConfig.getByRole("listitem").filter({hasText:"fixture-connected"}).getByText("활성화 설정", {exact:true}).waitFor();
  await compactMcpConfig.getByLabel("설정된 서버 검색").fill("fixture-connected");
  assert.equal(await compactMcpConfig.getByRole("listitem").count(), 1);
  await compactMcpConfig.getByRole("button", {name:"진단할 서버 선택: fixture-connected"}).press("Enter");
  await compactMcpConfig.screenshot({path:join(evidence,"mcp-config-ko.png")});
  const compactMcp = compactProvider.getByRole("region", {name:"MCP 연결 진단"});
  await compactMcp.getByLabel("기존 대화 ID").fill("11111111-2222-4333-8444-555555555555");
  assert.equal(await compactMcp.getByLabel("서버 이름").inputValue(), "fixture-connected");
  await compactMcp.getByRole("checkbox").check();
  await compactMcp.getByRole("button", {name:"선택한 MCP 상태 읽기"}).press("Enter");
  await compactMcp.getByText("연결됨", {exact:true}).waitFor();
  await compactMcp.getByText("OAuth", {exact:true}).waitFor();
  assert.ok(await afterDuplicate.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compactMcp.screenshot({path:join(evidence,"mcp-diagnostics-ko.png")});
  const compactSubagents = compactProvider.getByRole("region", {name:"관찰된 하위 에이전트"});
  await compactSubagents.getByLabel("상위 스레드 ID").fill("11111111-2222-4333-8444-555555555555");
  await compactSubagents.getByRole("checkbox").check();
  await compactSubagents.getByRole("button", {name:"직접 하위 스레드 읽기"}).press("Enter");
  const compactLifecycle = compactSubagents.getByLabel("관찰된 실행 상태");
  await compactLifecycle.getByText("승인 대기", {exact:true}).waitFor();
  assert.ok(await compactLifecycle.evaluate(element => new Set([...element.children].map(cell => cell.getBoundingClientRect().x)).size >= 2));
  assert.equal(await compactLifecycle.getByText("승인 대기", {exact:true}).locator("..").locator("dd").textContent(), "1");
  assert.ok(await afterDuplicate.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compactSubagents.screenshot({path:join(evidence,"subagents-ko.png")});
  const compactCapacity = compactProvider.getByRole("region", { name: "작업공간 설정 병렬도" });
  await compactCapacity.getByRole("checkbox").check();
  await compactCapacity.getByRole("button", { name: "설정 병렬도 읽기" }).press("Enter");
  await compactCapacity.locator("dd").waitFor();
  assert.ok(await afterDuplicate.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compactCapacity.screenshot({ path: join(evidence, "workspace-capacity-ko.png") });



  await afterDuplicate.getByRole("button", { name: "워크스페이스", exact: true }).press("Enter");
  assert.equal(await afterDuplicate.getByLabel("요청 초안").inputValue(), "Keep draft while inspecting imported catalog.");
  await afterDuplicate.getByRole("button", { name: "플러그인", exact: true }).press("Enter");
  const compactPlugins = afterDuplicate.getByRole("region", { name: "플러그인 목록" });
  const compactChoose = compactPlugins.getByRole("button", { name: "Codex 목록·마켓플레이스 선택" });
  await selectInventory(afterDuplicate, compactChoose, inventoryFile);
  await compactPlugins.getByText("가져온 스냅샷 · 런타임 미확인", { exact: true }).waitFor();
  await afterDuplicate.waitForFunction(() => document.activeElement?.textContent?.trim() === "Codex 목록·마켓플레이스 선택");
  assert.equal(await compactPlugins.locator('input[type="file"]:visible').count(), 0);
  await compactPlugins.getByRole("button", { name: "설치됨으로 기록 · 2" }).press("Enter");
  assert.equal(await compactPlugins.getByRole("listitem").count(), 2);
  assert.ok(await afterDuplicate.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compactPlugins.screenshot({ path: join(evidence, "plugin-inventory-ko.png") });
  const compactClaude = compactPlugins.getByRole("button", {name:"Claude 플러그인·마켓플레이스 선택"});
  await selectInventory(afterDuplicate, compactClaude, claudeList);
  await compactPlugins.getByText("Claude 설치 목록 · 3").waitFor();
  await compactPlugins.getByText("프로젝트 2", {exact:true}).waitFor();
  assert.ok(await compactPlugins.evaluate(element => element.scrollWidth <= element.clientWidth));
  await compactPlugins.screenshot({path:join(evidence,"claude-installed-ko.png")});
  await selectInventory(afterDuplicate, compactClaude, claudeManifestFile);
  await compactPlugins.getByText("Claude 매니페스트 · 런타임 미확인", {exact:true}).waitFor();
  await compactPlugins.getByText("설치 여부 미확인", {exact:true}).waitFor();
  assert.ok(await afterDuplicate.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compactPlugins.screenshot({path:join(evidence,"claude-manifest-ko.png")});
  await selectInventory(afterDuplicate, compactChoose, codexMarket);
  await compactPlugins.getByText("Codex 마켓플레이스 · 런타임 미확인",{exact:false}).waitFor();
  await compactPlugins.getByText("사용 불가",{exact:true}).waitFor();
  assert.ok(await compactPlugins.evaluate(element => element.scrollWidth <= element.clientWidth));
  await selectInventory(afterDuplicate, compactClaude, marketplace);
  await compactPlugins.getByText("Claude 마켓플레이스 · 런타임 미확인", { exact: false }).waitFor();
  await compactPlugins.getByRole("searchbox", { name: "플러그인 검색" }).fill("editor");
  await compactPlugins.getByText("설치 여부 미확인", { exact: true }).waitFor();
  assert.equal(await compactPlugins.locator("dd").getByText("1", {exact:true}).count(), 5);
  assert.ok(await compactPlugins.evaluate(element => element.scrollWidth <= element.clientWidth));
  await compactPlugins.screenshot({path:join(evidence,"claude-marketplace-ko.png")});
  const compactPackage = compactPlugins.getByRole("textbox", {name:"플러그인 폴더(절대 경로)"});
  await compactPackage.fill(sharedMarket);
  await compactPlugins.getByRole("button", {name:"공유 마켓플레이스 검사"}).press("Enter");
  await compactPlugins.getByText("CLI로 설치", {exact:true}).press("Enter");
  await compactPlugins.getByText("claude plugin install notes@desk-local", {exact:true}).waitFor();
  assert.ok(await compactPlugins.evaluate(element => element.scrollWidth <= element.clientWidth));
  await compactPlugins.screenshot({path:join(evidence,"shared-market-ko.png")});
  await compactPlugins.getByLabel("기본 매니페스트가 없을 때").selectOption("claude");
  await compactPackage.fill(dual);
  await compactPackage.press("Enter");
  await compactPlugins.getByText("study-claude", {exact:true}).waitFor();
  assert.ok(await compactPlugins.evaluate(element => element.scrollWidth <= element.clientWidth));
  await compactPlugins.screenshot({ path: join(evidence, "native-claude-ko.png") });
  await compactPackage.fill(packageRoot);
  await compactPackage.press("Enter");
  await compactPlugins.getByText("인라인 Codex 설정").waitFor();
  assert.ok(await compactPlugins.evaluate(element => element.scrollWidth <= element.clientWidth));
  const metricRows = await compactPlugins.locator("dt").evaluateAll(labels => labels.map(label => label.getBoundingClientRect().top));
  assert.equal(new Set(metricRows).size, 1);
  await compactPlugins.screenshot({path:join(evidence,"portable-ko.png")});

  await selectInventory(afterDuplicate, compactChoose, inventoryFile);
  await compactPlugins.getByText("가져온 스냅샷 · 런타임 미확인", {exact:true}).waitFor();
  const delayedInventory = join(fixture, "delayed-inventory.json");
  await writeFile(delayedInventory, JSON.stringify({ installed: [localPlugin], available: [] }));
  await afterDuplicate.evaluate(() => {
    const original = File.prototype.arrayBuffer;
    File.prototype.arrayBuffer = function () {
      if (this.name !== "delayed-inventory.json") return original.call(this);
      return new Promise((_, reject) => {
        window.rejectDelayedInventory = () => {
          File.prototype.arrayBuffer = original;
          reject(new Error("Synthetic file read failure"));
        };
      });
    };
  });
  await selectInventory(afterDuplicate, compactChoose, delayedInventory);
  await afterDuplicate.waitForFunction(() => typeof window.rejectDelayedInventory === "function");
  await compactPlugins.getByText("선택한 파일을 읽는 중…", { exact: true }).waitFor();
  const workspaceButton = afterDuplicate.getByRole("button", { name: "워크스페이스", exact: true });
  const pluginRail = afterDuplicate.getByRole("navigation", { name: "워크트리" });
  const selectedWorktree = pluginRail.getByRole("button", { name: "atlas-page-7 page-7" });
  const otherWorktree = pluginRail.getByRole("button", { name: "repo-extra-6 main" });
  assert.ok(await workspaceButton.isDisabled());
  assert.ok(await otherWorktree.isDisabled());
  await workspaceButton.evaluate(button => button.click());
  await otherWorktree.evaluate(button => button.click());
  assert.equal(await selectedWorktree.getAttribute("aria-pressed"), "true");
  await afterDuplicate.keyboard.press("Control+k");
  assert.equal(await afterDuplicate.locator(".switch-dialog").evaluate(dialog => dialog.open), false);
  assert.equal(await compactPlugins.getByRole("listitem").count(), 0);
  await afterDuplicate.getByRole("button", { name: "설정", exact: true }).click();
  assert.ok(await afterDuplicate.getByLabel("언어").isDisabled());
  assert.ok(await afterDuplicate.getByLabel("화면 모드").isDisabled());
  await afterDuplicate.evaluate(() => window.rejectDelayedInventory());
  await afterDuplicate.getByRole("dialog", { name: "설정" }).getByRole("button", { name: "완료" }).click();
  await compactPlugins.getByRole("alert").filter({ hasText: "이 파일을 UTF-8 텍스트로 읽을 수 없습니다." }).waitFor();
  assert.equal(await compactPlugins.getByRole("listitem").count(), 0);
  assert.equal(await compactPlugins.getByText("가져온 스냅샷 · 런타임 미확인", { exact: true }).count(), 0);
  assert.equal(await selectedWorktree.getAttribute("aria-pressed"), "true");
  await afterDuplicate.getByRole("button", { name: "설정", exact: true }).click();
  assert.equal(await afterDuplicate.getByLabel("언어").inputValue(), "korean");
  assert.equal(await afterDuplicate.getByLabel("화면 모드").inputValue(), "dark");
  await afterDuplicate.getByRole("dialog", { name: "설정" }).getByRole("button", { name: "완료" }).click();
  await workspaceButton.press("Enter");
  assert.equal(await afterDuplicate.getByLabel("요청 초안").inputValue(), "Keep draft while inspecting imported catalog.");
  const profileAfterPlugins = await readFile(join(state, "workspace-v1.json"), "utf8");
  assert.ok(!profileAfterPlugins.includes("fixture-market") && !profileAfterPlugins.includes("fixture-secret"));
  for (const launcher of launcherFiles) await assert.rejects(readFile(launcher.path + ".executed"), { code: "ENOENT" });
  const candidateCheckout = join(fixture, "candidate-detached");
  execFileSync("git", ["-C", atlas, "remote", "add", "origin", "https://github.com/fictional/atlas.git"]);
  execFileSync("git", ["-C", atlas, "worktree", "add", "--detach", candidateCheckout, fixtureOtherHead]);
  await writeFile(readinessFixture, "ready");
  const reviewerPermission = join(fixture, "reviewer-permission");
  const hostedState = join(fixture, "hosted-assessment");
  const reviewerKey = join(fixture, "independent-reviewer");
  execFileSync("ssh-keygen", ["-q","-t","ed25519","-N","","-f",reviewerKey]);
  const reviewerPublicKey = (await readFile(reviewerKey+".pub","utf8")).trim();
  for (const [locale, viewport, theme, labels] of [
    ["ko-KR",{width:360,height:800},"light",{
      folder:"Git 워크트리 폴더",open:"워크트리 열기",repository:"저장소 (소유자/이름)",number:"풀 리퀘스트 번호",
      read:"GitHub 식별 정보 읽기",heading:"로컬 후보 제출",checkout:"분리된 연결 워크트리",
      observer:"검사 관찰자 ID",builder:"빌더 ID",lane:"작업 유형",submit:"후보 제출",revision:"기록 리비전",
    }],
    ["en-US",{width:1280,height:800},"dark",{
      folder:"Git worktree folder",open:"Open worktree",repository:"Repository (owner/name)",number:"Pull request number",
      read:"Read GitHub identity",heading:"Submit local candidate",checkout:"Detached linked worktree",
      observer:"Checks observer ID",builder:"Builder ID",lane:"Lane",submit:"Submit candidate",revision:"Journal revision",
    }],
  ]) {
    await writeFile(reviewerPermission,"write");
    await writeFile(hostedState,"disabled");
    const candidateProfile = join(await realpath(fixture), "candidate-state-"+locale);
    const openCandidateHost = () => startHost(locale, candidateProfile, {
      AGENTDESK_FIXTURE_HEAD:fixtureOtherHead, AGENTDESK_FIXTURE_TREE:fixtureOtherTree,
      AGENTDESK_FIXTURE_OTHER_HEAD:fixtureHead, AGENTDESK_FIXTURE_OTHER_TREE:fixtureTree,
      AGENTDESK_FIXTURE_REVIEWER_PERMISSION:reviewerPermission,
      AGENTDESK_FIXTURE_HOSTED:hostedState,
    });
    let candidateHost = openCandidateHost();
    try {
      const candidatePage = await newPage(candidateHost, viewport);
      await candidatePage.emulateMedia({colorScheme:theme});
      await candidatePage.getByLabel(labels.folder).fill(atlas);
      await candidatePage.getByRole("button", {name:labels.open}).press("Enter");
      const candidateIdentity = candidatePage.locator(".pull-identity");
      await candidateIdentity.locator("summary").first().press("Enter");
      await candidateIdentity.getByLabel(labels.repository).fill("fictional/atlas");
      await candidateIdentity.getByLabel(labels.number).fill("1");
      await candidateIdentity.getByRole("button", {name:labels.read}).press("Enter");
      const submission = candidateIdentity.locator(".candidate-submission");
      await submission.getByText(labels.heading, {exact:true}).press("Enter");
      const form = submission.getByRole("form");
      const choice = form.getByLabel(labels.checkout);
      await choice.selectOption({value:await realpath(candidateCheckout)});
      await form.getByLabel(labels.observer).fill("2");
      await form.getByLabel(labels.builder).fill("5");
      await form.getByLabel(labels.lane).selectOption("Performance");
      await form.screenshot({path:join(evidence,`queue-candidate-${locale}-${theme}.png`)});
      await form.getByRole("button", {name:labels.submit}).press("Enter");
      await submission.waitFor({state:"detached"});
      const snapshot = await candidateHost.send({kind:"snapshot"});
      assert.equal(snapshot.queue_history.observed_revision,1);
      assert.equal(snapshot.queue_history.observed.state,"awaiting_review");
      assert.deepEqual(snapshot.queue_history.observed.roles,{lane:"Performance",builder:1,reviewer:null});
      const candidateStatus = candidateIdentity.getByRole("status").first();
      assert.ok(await candidateStatus.evaluate(element => element === document.activeElement));
      assert.ok((await candidateStatus.innerText()).includes(`${labels.revision}: ${snapshot.queue_history.observed_revision}`));
      await candidatePage.close();
      candidateHost.close();
      candidateHost = openCandidateHost();
      const restoredPage = await newPage(candidateHost, viewport);
      await restoredPage.emulateMedia({colorScheme:theme});
      const restoredIdentity = restoredPage.locator(".pull-identity");
      await restoredIdentity.locator("summary").first().press("Enter");
      await restoredIdentity.getByLabel(labels.repository).fill("fictional/atlas");
      await restoredIdentity.getByLabel(labels.number).fill("1");
      await restoredIdentity.getByRole("button", {name:labels.read}).press("Enter");
      await restoredIdentity.getByText(new RegExp(`${labels.revision}: 1`)).waitFor();
      const restored = await candidateHost.send({kind:"snapshot"});
      assert.deepEqual(restored.queue_history.observed,snapshot.queue_history.observed);
      assert.equal(restored.queue_history.observed_revision,snapshot.queue_history.observed_revision);
      assert.equal(await restoredIdentity.locator(".candidate-submission").count(),0);
      await writeFile(join(candidateProfile,"reviewer-pins-v1.json"),
        JSON.stringify({"9":{id:3,login:"grader",public_key:reviewerPublicKey}}));
      const review = restoredIdentity.locator(".queue-review");
      await review.locator("summary").press("Enter");
      const korean = locale === "ko-KR";
      await review.getByRole("button",{name:korean?"등록된 검토자 배정":"Assign pinned reviewer"}).press("Enter");
      const downloadButton = review.getByRole("button",{name:korean?"블라인드 패킷 다운로드":"Download blinded packet"});
      await downloadButton.waitFor();
      await review.screenshot({path:join(evidence,`queue-review-${locale}-${theme}.png`)});
      const downloads = [];
      restoredPage.on("download",download => downloads.push(download));
      await writeFile(reviewerPermission,"read");
      await downloadButton.click();
      await restoredPage.getByRole("alert").filter({hasText:korean?"검토를 완료하지 못했습니다":"Review could not be completed"}).first().waitFor();
      assert.equal(downloads.length,0);
      const revoked = await candidateHost.send({kind:"snapshot"});
      assert.equal(revoked.queue_history.observed_revision,2);
      assert.equal(revoked.review_packet,null);
      await writeFile(reviewerPermission,"write");
      const [download] = await Promise.all([restoredPage.waitForEvent("download"),downloadButton.click()]);
      const packet = JSON.parse(await readFile(await download.path(),"utf8"));
      assert.deepEqual(Object.keys(packet).sort(),["patch","ticket"]);
      assert.ok(Buffer.from(packet.patch).toString("utf8").includes("Fictional guide"));
      const reviewed = await candidateHost.send({kind:"snapshot"});
      assert.equal(reviewed.queue_history.observed.state,"in_review");
      assert.equal(reviewed.review_packet,null);
      const ballot = join(fixture,"ballot-"+locale);
      const digest = Array.from(createHash("sha256").update(Buffer.from(packet.patch)).digest());
      await writeFile(ballot,JSON.stringify([packet.ticket,digest,"Accept"]));
      execFileSync("ssh-keygen",["-Y","sign","-q","-n","agentdesk-review-v1","-f",reviewerKey,ballot]);
      const signature = await readFile(ballot+".sig","utf8");
      await review.getByLabel(korean?"서명된 판정 (JSON)":"Signed receipt (JSON)").fill(JSON.stringify({ticket:packet.ticket,result:"Accept",signature}));
      await review.getByRole("button",{name:korean?"서명된 판정 가져오기":"Import signed decision"}).press("Enter");
      await review.waitFor({state:"detached"});
      const completed = await candidateHost.send({kind:"snapshot"});
      assert.equal(completed.queue_history.observed.state,"reviewed");
      assert.equal(completed.queue_history.observed_revision,3);
      assert.equal(completed.review_packet,null);
      const assessment = restoredIdentity.locator(".queue-assessment");
      await assessment.locator("summary").press("Enter");
      await assessment.getByRole("button",{name:korean?"후보 평가":"Assess candidate"}).press("Enter");
      await restoredPage.getByRole("alert").filter({hasText:korean?"완전한 로컬 호스팅 워크플로 계획":"complete native hosted workflow plan"}).first().waitFor();
      assert.equal((await candidateHost.send({kind:"snapshot"})).queue_history.observed_revision,3);
      await writeFile(join(candidateProfile,"hosted-plans-v1.json"),JSON.stringify({"9":{
        platforms:{Linux:"Linux",MacOs:"macOS",Windows:"Windows"},runs:[{
          target:{owner:"fictional",repository:"atlas",pull_request:1,head:fixtureOtherHead,base:fixtureHead,tree:fixtureOtherTree,
            workflow:42,workflow_path:".github/workflows/ci.yml",run:100,required_jobs:["Linux","macOS","Windows"]},
          app:51,signer_commit:fixtureHead,workflow_ref:"refs/heads/release/v1",
          claims:[200,201,202].map(job=>({run:100,attempt:1,job,commit:fixtureOtherHead}))
        }]
      }}));
      await writeFile(hostedState,"ready");
      await restoredIdentity.getByRole("button",{name:labels.read}).press("Enter");
      const recheck = assessment.getByRole("button",{name:korean?"근거 다시 확인":"Recheck evidence"});
      await restoredPage.waitForFunction(() => !document.querySelector(".queue-assessment button")?.disabled &&
        document.querySelector(".queue-assessment button"));
      await assessment.getByRole("button",{name:korean?"후보 평가":"Assess candidate"}).press("Enter");
      await recheck.waitFor();
      await assessment.getByRole("status").filter({hasText:korean?"병합은 차단된 상태":"Merge remains blocked"}).waitFor();
      await assessment.screenshot({path:join(evidence,`queue-assessment-${locale}-${theme}.png`)});
      let assessed = await candidateHost.send({kind:"snapshot"});
      assert.equal(assessed.queue_history.observed.state,"checked");
      assert.equal(assessed.queue_history.observed_revision,7);
      await recheck.press("Enter");
      await recheck.waitFor({state:"visible"});
      await restoredPage.waitForFunction(() => !document.querySelector(".queue-assessment button")?.disabled);
      assessed = await candidateHost.send({kind:"snapshot"});
      assert.equal(assessed.queue_history.observed_revision,7);
      if (korean) {
        await writeFile(hostedState,"invalid");
      } else {
        await writeFile(readinessFixture,"unknown");
        await restoredIdentity.getByRole("button",{name:labels.read}).press("Enter");
        await restoredPage.waitForFunction(() => {
          const button = document.querySelector(".queue-assessment button");
          return button && !button.disabled;
        });
        assessed = await candidateHost.send({kind:"snapshot"});
        assert.equal(assessed.queue_history.observed.state,"stale_observation");
        assert.equal(assessed.queue_history.assessment_available,true);
        assert.equal(await assessment.getByRole("status").count(),0);
      }
      await recheck.press("Enter");
      await restoredPage.getByRole("alert").filter({hasText:korean?"호스팅 검사 또는 증명 근거":"GitHub approval or merge readiness"}).first().waitFor();
      assessed = await candidateHost.send({kind:"snapshot"});
      assert.equal(assessed.queue_history.observed.state,"withdrawn");
      assert.equal(assessed.queue_history.observed.cause,korean?"hosted_checks":"approval");
      assert.equal(assessed.queue_history.assessment_available,false);
      assert.equal(assessed.queue_history.observed_revision,8);
      await restoredPage.close();
    } finally {
      candidateHost.close();
    }
  }
  console.log("Pass: explicitly scoped MCP diagnostics, offline plugin inventory, scoped project skills, contextual topology inspection, last-observed repository aggregates, linked navigator, metadata-only launcher discovery, repository semantic zoom, worktree evidence, path filtering, staged path and commit patches, recent commits, draft isolation, duplication, rename, confirmed deletion, worktree switching, close and reopen, restart, Korean keyboard and IME handling, compact theme, and WebGL selection and fallback.");
} finally {
  host.close();
  await browser.close();
}
