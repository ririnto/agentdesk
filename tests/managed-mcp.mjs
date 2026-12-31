import assert from "node:assert/strict";
import { readFile, realpath } from "node:fs/promises";
import { join } from "node:path";

export async function exerciseManagedMcp(provider, fixture, evidence) {
  const panel = provider.getByRole("region", { name: "AgentDesk MCP connections" });
  const trace = join(fixture, "managed.jsonl");
  const events = async () => (await readFile(trace, "utf8")).trim().split("\n").map(line => JSON.parse(line));
  const start = async name => {
    const agent = panel.getByLabel("Agent label");
    await agent.fill(name);
    await agent.press("Enter");
    const session = panel.getByRole("region", { name });
    await session.waitFor();
    return session;
  };
  const builder = await start("Builder");
  await builder.getByText("Define server").press("Enter");
  await builder.getByLabel("Server name").fill("reports");
  await builder.getByLabel("Share with").selectOption({ label: "This worktree" });
  await builder.getByLabel("Transport").selectOption({ label: "Standard I/O" });
  await builder.getByLabel("Trusted executable").fill(process.execPath);
  await builder.getByLabel("Arguments").fill(`${await realpath("tests/fixtures/mcp-server.mjs")}\n${trace}`);
  await builder.getByRole("button", { name: "Save definition" }).press("Enter");
  const reviewer = await start("Reviewer");
  for (const session of [builder, reviewer]) {
    const connect = session.getByRole("button", { name: "Connect", exact: true });
    assert.ok(await connect.isDisabled());
    await session.getByLabel("I trust this server for discovery").press("Space");
    await connect.press("Enter");
    await session.getByText("Connected · MCP 2026-07-28").waitFor();
    assert.equal(await session.getByRole("button", { name: /Call tool/ }).count(), 0);
  }
  await builder.getByText("Sessions on this process: 2").waitFor();
  await builder.getByLabel("Allow tool · measure").press("Space");
  assert.ok(!(await reviewer.getByLabel("Allow tool · measure").isChecked()));
  await builder.getByLabel("Arguments (JSON object)").fill(JSON.stringify({ action: "hold" }));
  await builder.getByRole("button", { name: "Call tool · measure" }).press("Enter");
  await builder.getByText("Calling · measure · 72").waitFor();
  await reviewer.getByLabel("Allow tool · measure").press("Space");
  await reviewer.getByRole("button", { name: "Call tool · measure" }).press("Enter");
  await reviewer.getByText("Tool completed. Output is not displayed.").waitFor();
  await builder.getByRole("button", { name: "Cancel call" }).press("Enter");
  await builder.getByText(/Cancellation requested/).waitFor();
  assert.ok(!(await panel.textContent()).includes(trace));
  await panel.screenshot({path:join(evidence,"managed-mcp-en.png")});
  await builder.getByRole("button", { name: "End session" }).press("Enter");
  await reviewer.getByText("Sessions on this process: 1").waitFor();
  assert.ok(!(await events()).some(e => e.event === "eof"));
  await reviewer.getByRole("button", { name: "Disconnect" }).press("Enter");
  await reviewer.getByLabel("I trust this server for discovery").waitFor();
  const records = await events();
  assert.equal(new Set(records.map(e => e.pid)).size, 1);
  assert.equal(records[0].inherited, false);
  assert.equal(records.filter(e => e.event === "tools/call").length, 2);
  assert.equal(records.filter(e => e.event === "notifications/cancelled").length, 1);
  assert.equal(records.at(-1).event, "eof");
  await reviewer.getByRole("button", { name: "Remove definition" }).press("Enter");
  await reviewer.getByText("reports").waitFor({state:"detached"});
  await reviewer.getByRole("button", { name: "End session" }).press("Enter");
  await reviewer.waitFor({ state: "detached" });
}

export async function exerciseCompactMcp(provider, evidence) {
  const panel = provider.getByRole("region", { name: "AgentDesk MCP 연결" });
  const agent = panel.getByLabel("에이전트 이름");
  await agent.fill("Reviewer");
  await agent.press("Enter");
  await panel.getByText("서버 설정", { exact: true }).press("Enter");
  await panel.getByLabel("전송 방식").selectOption({ label: "표준 입출력" });
  await panel.getByRole("combobox", { name: "프로세스", exact: true }).selectOption({ label: "격리 프로세스" });
  await panel.getByText(/연결마다 이 워크트리/).waitFor();
  assert.equal(await panel.getByLabel("공통 작업 폴더").count(),0);
  assert.ok(await panel.evaluate(el => el.scrollWidth <= el.clientWidth));
  await panel.screenshot({path:join(evidence,"managed-mcp-ko.png")});
  await panel.getByRole("button", { name:"세션 종료" }).press("Enter");
  await panel.getByRole("region", { name:"Reviewer" }).waitFor({state:"detached"});
}
