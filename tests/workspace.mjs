import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { mkdtemp, readFile, realpath, writeFile, mkdir, symlink, link } from "node:fs/promises";
import { createInterface } from "node:readline";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";

import { chromium } from "playwright";
const fixture = await mkdtemp(join(tmpdir(), "agentdesk-synthetic-"));
const state = join(fixture, "state");
const evidence = process.env.EVIDENCE_DIR || join(fixture, "evidence");
await mkdir(evidence, { recursive: true });
const atlas = join(fixture, "atlas");
const orbit = join(fixture, "orbit");
const linked = join(fixture, "atlas-review");
const launchers = join(fixture, "fixture-bin");
const launcherFiles = [
  ["Codex", "codex"], ["OpenCode", "opencode"], ["Freehand", "freehand"],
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
const url = process.env.AGENTDESK_FIXTURE_URL || "http://127.0.0.1:1420/";
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM_BINARY,
  args: ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"]
});

function startHost(locale) {
  const child = spawn("target/debug/examples/fixture_host", [state, locale], {
    stdio: ["pipe", "pipe", "inherit"],
    env: { ...process.env, PATH: [launchers, process.env.PATH].filter(Boolean).join(delimiter) }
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
  await page.exposeFunction("agentDeskFixture", host.send);
  if (withoutWebGL) {
    await page.addInitScript(() => {
      const getContext = HTMLCanvasElement.prototype.getContext;
      HTMLCanvasElement.prototype.getContext = function (kind, ...args) {
        if (kind === "webgl2") return null;
        return getContext.call(this, kind, ...args);
      };
    });
  }
  await page.goto(url);
  return page;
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
  const page = await newPage(host, { width: 1280, height: 800 });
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
  assert.equal(await launcherEvidence.getByText("Not checked", { exact: true }).count(), 3);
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
  await page.getByRole("button", { name: "Plugins", exact: true }).press("Enter");
  const plugins = page.getByRole("region", { name: "Codex plugin inventory" });
  const chooseInventory = plugins.getByRole("button", { name: "Choose Codex inventory JSON" });
  await plugins.getByText("Choose an existing inventory export to inspect it.", { exact: true }).waitFor();
  await page.getByRole("button", { name: "Provider catalog", exact: true }).press("Enter");
  const provider = page.getByRole("region", { name: "Local Codex catalog" });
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
  await provider.getByText("Some local marketplaces could not be loaded.").waitFor();
  const providerEntry = provider.getByRole("listitem");
  await providerEntry.getByText("2.0.0", { exact: true }).waitFor();
  await providerEntry.getByText("1.0.0", { exact: true }).waitFor();
  await providerEntry.getByText("Reported installed", { exact: true }).waitFor();
  await providerEntry.getByText("Reported disabled", { exact: true }).waitFor();
  assert.ok(!(await provider.textContent()).includes("fixture-private-marker"));
  assert.ok(await readCatalog.isDisabled());
  const inspectPlugin = provider.getByRole("button", {name:"Inspect plugin: review@local"});
  assert.ok(await inspectPlugin.isDisabled());
  await consent.check();
  await inspectPlugin.press("Enter");
  const pluginDetails = provider.getByRole("region", {name:"Plugin component details"});
  await pluginDetails.getByText("review:inspect", {exact:true}).waitFor();
  await pluginDetails.getByText("fixture-docs", {exact:true}).waitFor();
  await pluginDetails.getByText("preToolUse", {exact:true}).waitFor();
  assert.ok(!(await pluginDetails.textContent()).includes("fixture-private-marker"));
  assert.ok(await inspectPlugin.isDisabled());
  await pluginDetails.screenshot({path: join(evidence, "provider-plugin-details-en.png")});
  await provider.screenshot({path: join(evidence, "provider-catalog-en.png")});
  await provider.getByRole("button", {name:"Clear observed catalog"}).press("Enter");
  await provider.getByText("No local catalog has been observed.").waitFor();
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
  await page.waitForFunction(() => document.activeElement?.textContent?.trim() === "Choose Codex inventory JSON");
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
  await plugins.getByRole("alert").filter({ hasText: "This file is not a supported Codex inventory export." }).waitFor();
  await selectInventory(page, chooseInventory, inventoryFile);
  await plugins.getByText("Imported snapshot · runtime unverified", { exact: true }).waitFor();
  await selectInventory(page, chooseInventory, oversizedFile);
  await plugins.getByRole("alert").filter({ hasText: "Inventory exceeds the 1 MiB file limit." }).waitFor();
  assert.equal(await plugins.getByRole("listitem").count(), 0);
  await selectInventory(page, chooseInventory, invalidEncoding);
  await plugins.getByRole("alert").filter({ hasText: "Could not read this file as UTF-8 text." }).waitFor();
  await plugins.getByRole("button", { name: "Clear imported inventory" }).press("Enter");
  await plugins.getByText("Choose an existing inventory export to inspect it.", { exact: true }).waitFor();
  await page.getByRole("button", { name: "Workspace", exact: true }).press("Enter");
  const input = page.getByLabel("Git worktree folder");
  const open = page.getByRole("button", { name: "Open worktree" });
  await input.fill(atlas);
  await input.press("Enter");
  await page.getByRole("heading", { name: "atlas" }).waitFor();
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
  await activityFilters.getByRole("button", { name: "Workspace" }).press("Enter");
  assert.equal(await recentCommits.getByText("Initial fixture", { exact: true }).count(), 0);
  assert.equal(await activityOpened.count(), 1);
  const gitActivity = activityFilters.getByRole("button", { name: "Git", exact: true });
  await gitActivity.press("Enter");
  assert.equal(await gitActivity.getAttribute("aria-pressed"), "true");
  assert.equal(await activityOpened.count(), 0);
  await recentCommits.getByText("Initial fixture", { exact: true }).waitFor();
  await activityFilters.getByRole("button", { name: "All activity" }).press("Enter");
  await recentCommits.screenshot({ path: join(evidence, "activity-timeline-en.png") });
  await recentCommits.getByRole("button", { name: /^Read commit patch / }).press("Enter");
  await recentCommits.getByRole("status").getByText("This commit has no changes.").waitFor();
  assert.equal(await page.getByLabel("Request draft").inputValue(), "Explain the sample parser.");

  execFileSync("git", [
    "-C", atlas, "-c", "user.name=AgentDesk Fixture", "-c", "user.email=fixture@example.invalid",
    "commit", "--no-gpg-sign", "-qm", "Update the fictional guide", "--allow-empty"
  ]);
  await page.getByRole("button", { name: "Refresh" }).click();
  await recentCommits.getByText("Update the fictional guide", { exact: true }).waitFor();
  assert.equal(await recentCommits.locator(".row-patch").count(), 0);
  assert.deepEqual(await upstream.locator("dd").allTextContents(), ["tracking", "1", "0"]);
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
  const orbitRailButton = worktreeRail.getByRole("button", { name: "orbit docs" });
  await orbitRailButton.getByText("Last checked: 1 changed entry", { exact: true }).waitFor();
  await atlasRailButton.getByText("Last checked: clean", { exact: true }).waitFor();
  await upstream.waitFor({ state: "hidden" });
  await recentCommits.getByText("No commits yet.", { exact: true }).waitFor();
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
  await inspectAtlas.press("Enter");
  await inspector.getByRole("status").getByText("atlas", { exact: true }).waitFor();
  await inspector.getByText("Last checked: clean", { exact: true }).waitFor();
  assert.equal(await inspector.getByText("Preview only", { exact: true }).count(), 1);
  await inspector.getByText(await realpath(atlas), { exact: true }).waitFor();
  assert.equal(await inspectAtlas.getAttribute("aria-pressed"), "true");
  assert.equal(await inspectAtlas.evaluate(button => button === document.activeElement), true);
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
  await page.getByRole("button", { name: "Refresh" }).click();
  await orbitRailButton.getByText("Last checked: 4 changed entries", { exact: true }).waitFor();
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
  const graph = page.getByRole("group", { name: "Topology worktrees" });
  await graph.getByRole("button", { name: "atlas main" }).click();
  await page.getByRole("heading", { name: "atlas" }).waitFor();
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
  await page.screenshot({ path: join(evidence, "workspace-wide.png") });
  await page.close();
  host.close();

  host = startHost("ko-KR");
  const compact = await newPage(host, { width: 360, height: 640 }, true);
  await compact.getByRole("heading", { name: "orbit" }).waitFor();
  await compact.getByRole("navigation", { name: "워크트리" })
    .getByRole("button", { name: "orbit docs" }).getByText("마지막 확인: 변경 4개", { exact: true }).waitFor();
  assert.equal(await compact.getByLabel("요청 초안").inputValue(), "Review the fictional guide.");
  await compact.getByText("변경된 경로", { exact: true }).press("Enter");
  await compact.getByText("변경된 경로를 보려면 새로 고침하세요.").waitFor();
  await compact.getByRole("button", { name: "새로 고침" }).click();
  await compact.getByText("스테이징됨 · 추가", { exact: true }).first().waitFor();
  await compact.getByText("추적되지 않음", { exact: true }).waitFor();
  assert.ok(await compact.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compact.screenshot({ path: join(evidence, "changed-paths-ko.png"), fullPage: true });
  await compact.getByText("연결선을 표시할 수 없지만 워크트리는 선택할 수 있습니다.").waitFor();
  await compact.getByRole("navigation", { name: "워크트리" }).getByRole("button", { name: /atlas/ }).click();
  await compact.getByRole("heading", { name: "atlas" }).waitFor();
  assert.equal(await compact.getByLabel("요청 초안").inputValue(), "Explain the sample parser.");
  await compact.getByRole("button", { name: "새로 고침" }).click();
  await compact.getByText("업스트림 브랜치", { exact: true }).waitFor();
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
  assert.equal(await compactLauncherEvidence.getByText("확인 전", { exact: true }).count(), 3);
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
  await compactRepositoryGraph.getByRole("button", { name: "atlas 열린 워크트리 2개" }).press("Enter");
  await compactGraph.getByRole("button", { name: "atlas-review review" }).waitFor();
  assert.equal(await compactGraph.getByRole("button").count(), 2);
  await compact.getByText("저장소: atlas", { exact: true }).waitFor();
  assert.ok(await compact.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compactScope.press("Enter");
  assert.equal(await compactGraph.getByRole("button").count(), 2);
  assert.equal(await compactGraph.getByRole("button", { name: /orbit/ }).count(), 0);
  const compactMain = compactGraph.getByRole("button", { name: "atlas main" });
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
  await search.fill("docs");
  await search.press("Enter");
  await switcher.waitFor({ state: "hidden" });
  await afterDuplicate.waitForFunction(() => document.querySelector("#request-draft")?.value === "Unsaved variation before switching.");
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
  await writeFile(join(claudeSkill, "SKILL.md"), "---\nname: sample-skill\ndescription: Claude project variant\n---\nDifferent fictional body.");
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
  await afterDuplicate.getByLabel("요청 초안").fill("Preserve this draft while browsing skills.");
  await afterDuplicate.getByRole("button", { name: "스킬", exact: true }).press("Enter");
  const skillCatalog = afterDuplicate.getByRole("region", { name: "프로젝트 스킬" });
  await skillCatalog.getByText("현재 워크트리에서 프로젝트 스킬을 검색하세요.", { exact: true }).waitFor();
  const scanSkills = skillCatalog.getByRole("button", { name: "프로젝트 스킬 검색" });
  await scanSkills.press("Enter");
  await skillCatalog.getByText("Inspect fictional changes", { exact: true }).waitFor();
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
  await afterDuplicate.getByLabel("Request draft").fill("Keep draft while inspecting imported catalog.");
  await afterDuplicate.getByRole("button", { name: "Settings", exact: true }).click();
  await afterDuplicate.getByLabel("Language").selectOption("korean");
  await afterDuplicate.getByLabel("화면 모드").selectOption("dark");
  await afterDuplicate.getByRole("dialog", { name: "설정" }).getByRole("button", { name: "완료" }).click();
  await afterDuplicate.setViewportSize({ width: 360, height: 640 });
  await afterDuplicate.getByRole("button", { name: "공급자 목록", exact: true }).press("Enter");
  const compactProvider = afterDuplicate.getByRole("region", { name: "로컬 Codex 목록" });
  await compactProvider.getByLabel("로컬 서버 포트").fill(String(await host.providerPort));
  await compactProvider.getByRole("checkbox", { name: "이 엔드포인트를 신뢰하며 서버가 기존 계정, 설정 및 네트워크를 사용할 수 있음을 이해합니다." }).check();
  await compactProvider.getByRole("button", { name: "로컬 목록 읽기" }).press("Enter");
  await compactProvider.getByText("공급자 보고 메타데이터 · 유효 권한 및 런타임 미확인").waitFor();
  await compactProvider.getByText("일부 로컬 마켓플레이스를 불러오지 못했습니다.").waitFor();
  assert.ok(await afterDuplicate.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  const compactInspect = compactProvider.getByRole("button", {name:"플러그인 상세 조회: review@local"});
  await compactProvider.getByRole("checkbox", { name: "이 엔드포인트를 신뢰하며 서버가 기존 계정, 설정 및 네트워크를 사용할 수 있음을 이해합니다." }).check();
  await compactInspect.press("Enter");
  const compactDetails = compactProvider.getByRole("region", {name:"플러그인 구성 상세"});
  await compactDetails.getByRole("heading", {name:"선언된 MCP 서버"}).waitFor();
  await compactDetails.getByText("fixture-docs", {exact:true}).waitFor();
  await compactDetails.screenshot({path:join(evidence,"provider-plugin-details-ko.png")});
  await compactProvider.screenshot({ path: join(evidence, "provider-catalog-ko.png") });
  await compactProvider.getByRole("checkbox", { name: "이 엔드포인트를 신뢰하며 서버가 기존 계정, 설정 및 네트워크를 사용할 수 있음을 이해합니다." }).check();
  await compactProvider.getByRole("button", { name: "공급자 스킬 읽기" }).press("Enter");
  const compactSkills = compactProvider.getByRole("region", {name:"공급자 스킬 · 서버 기본 범위"});
  await compactSkills.getByText("일부 공급자 스킬을 불러오지 못했습니다.").waitFor();
  await compactSkills.getByText("스킬 21개 중 1–20", {exact:true}).waitFor();
  await compactSkills.getByRole("listitem").filter({hasText:"review@local"}).getByText("저장소", {exact:true}).waitFor();
  assert.ok(await afterDuplicate.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compactSkills.screenshot({path: join(evidence, "provider-skills-ko.png")});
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
  const compactPlugins = afterDuplicate.getByRole("region", { name: "Codex 플러그인 목록" });
  const compactChoose = compactPlugins.getByRole("button", { name: "Codex 목록 JSON 선택" });
  await selectInventory(afterDuplicate, compactChoose, inventoryFile);
  await compactPlugins.getByText("가져온 스냅샷 · 런타임 미확인", { exact: true }).waitFor();
  await afterDuplicate.waitForFunction(() => document.activeElement?.textContent?.trim() === "Codex 목록 JSON 선택");
  assert.equal(await compactPlugins.locator('input[type="file"]:visible').count(), 0);
  await compactPlugins.getByRole("button", { name: "설치됨으로 기록 · 2" }).press("Enter");
  assert.equal(await compactPlugins.getByRole("listitem").count(), 2);
  assert.ok(await afterDuplicate.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await compactPlugins.screenshot({ path: join(evidence, "plugin-inventory-ko.png") });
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
  console.log("Pass: explicitly scoped MCP diagnostics, offline plugin inventory, scoped project skills, contextual topology inspection, last-observed repository aggregates, linked navigator, metadata-only launcher discovery, repository semantic zoom, worktree evidence, path filtering, staged path and commit patches, recent commits, draft isolation, duplication, rename, confirmed deletion, worktree switching, close and reopen, restart, Korean keyboard and IME handling, compact theme, and WebGL selection and fallback.");
} finally {
  host.close();
  await browser.close();
}
