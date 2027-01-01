import { useLayoutEffect, useRef, useState, type Ref } from "react";
import type { Copy } from "./copy";
import type { NativeProvider, LauncherEvidence, ManagedCall, ManagedMcp, ManagedServer, McpAction, McpDefinition, McpOperation, McpScope } from "./host";

type Editor = { text: Copy; send: (operation: McpOperation) => void };

function DefinitionEditor({ text, send }: Editor) {
  const labels = text.managed;
  const [transport, setTransport] = useState<McpDefinition["transport"]>("http");
  const [shared, setShared] = useState(true);
  const [chosenScope, setScope] = useState<McpScope | null>(null);
  const scope = chosenScope ?? (transport === "stdio" ? "workspace" : "session");
  return <details>
    <summary>{labels.add}</summary>
    <form className="managed-grid" autoComplete="off" onSubmit={event => {
      event.preventDefault();
      const form = event.currentTarget;
      const data = new FormData(form);
      const field = (key: string) => String(data.get(key) ?? "");
      const definition: McpDefinition = transport === "disabled" ? { transport } : transport === "http"
        ? { transport, url: field("url"), bearer: field("bearer") || null }
        : { transport, program: field("program"), args: field("args") ? field("args").split("\n") : [],
            process: shared ? { mode: "shared", directory: field("directory") || null } : { mode: "isolated" } };
      send({ kind: "define", scope, name: field("name"), definition });
      form.reset();
      setScope(null);
      setTransport("http");
      setShared(true);
      form.closest("details")?.removeAttribute("open");
    }}>
      <label>{text.mcpServer}<input name="name" required /></label>
      <label>{labels.transport}<select value={transport} onChange={event => setTransport(event.currentTarget.value as typeof transport)}>
        <option value="http">{text.mcpTransports.http}</option><option value="stdio">{text.mcpTransports.stdio}</option><option value="disabled">{labels.disabled}</option>
      </select></label>
      <label>{labels.scope}<select value={scope} onChange={event => setScope(event.currentTarget.value as McpScope)}>{Object.entries(labels.scopes).map(([value,label]) => <option key={value} value={value}>{label}</option>)}</select></label>
      {transport === "http" && <>
        <label>{labels.url}<input type="url" name="url" required /></label>
        <label>{labels.bearer}<input type="password" name="bearer" autoComplete="new-password" /></label>
        <p>{labels.tokenHelp}</p>
      </>}
      {transport === "stdio" && <>
        <label>{labels.program}<input name="program" required /></label>
        <label>{labels.args}<textarea name="args" rows={2} /></label>
        <label>{labels.mode}<select value={shared ? "shared" : "isolated"} onChange={event => setShared(event.currentTarget.value === "shared")}>
          <option value="shared">{labels.shared}</option><option value="isolated">{labels.isolated}</option>
        </select></label>
        {shared && <label>{labels.directory}<input name="directory" /></label>}
        <p>{labels.processHelp} {shared ? labels.shareHelp : labels.isolateHelp}</p>
      </>}
      <p>{labels.replace}</p><button>{labels.save} · {labels.scopes[scope]}</button>
    </form>
  </details>;
}

function ToolCall({ text, send, id, tool }: Editor & { id: string; tool: string }) {
  const [invalid, setInvalid] = useState(false);
  return <form className="actions" onSubmit={event => {
    event.preventDefault();
    const form = event.currentTarget;
    let args;
    try { args = JSON.parse(String(new FormData(form).get("args"))); } catch { setInvalid(true); return; }
    if (!args || typeof args !== "object" || Array.isArray(args)) { setInvalid(true); return; }
    setInvalid(false);
    send({ kind: "call", id, tool, arguments: args });
    form.reset();
  }}><input name="args" aria-label={text.managed.input} defaultValue="{}" autoComplete="off" />
    <button>{text.managed.run} · {tool}</button>{invalid && <span role="alert">{text.managed.invalidInput}</span>}
  </form>;
}

function CallStatus({ call, text, send }: Editor & { call: ManagedCall }) {
  const labels = text.managed;
  if (call.state === "running") return <div className="actions">
    <span role="status">{labels.running} · {call.tool}{call.completed !== null && ` · ${call.completed}${call.total === null ? "" : ` / ${call.total}`}`}</span>
    <button onClick={() => send({ kind: "cancel", call: call.id })}>{labels.cancel}</button>
  </div>;
  if (call.state === "failed") return <p role="alert">{call.tool} · {labels.problems[call.problem]}</p>;
  return <p role="status">{call.tool} · {call.state === "cancel_requested" ? labels.cancelled : call.succeeded ? labels.success : labels.failed}</p>;
}

function Server({ server, text, send, running }: Editor & { server: ManagedServer; running: boolean }) {
  const labels = text.managed;
  const { name, revision, connection, transport } = server;
  const [consent, setConsent] = useState(false);
  return <article className="plugin-provenance">
    <div className="plugin-identity"><strong>{name}</strong><span>{labels.scopes[server.scope]} · {transport ? text.mcpTransports[transport] : labels.disabled}{server.authenticated && ` · ${labels.authenticated}`}</span></div>
    {transport === "stdio" && <div className="plugin-identity">
      <span>{server.shared_process ? labels.shared : labels.isolated} · {server.fixed_directory ? labels.fixed : labels.current}</span>
      {connection && !connection.closed && <strong>{labels.consumers}: {connection.consumers}</strong>}
    </div>}
    {connection && <>
      <div className="actions"><strong>{connection.closed ? labels.closed : labels.connected} · MCP {connection.protocol}</strong><button onClick={() => send({ kind: "disconnect", id: connection.id })}>{labels.disconnect}</button></div>
      {!connection.closed && !connection.tools.length && <p>{labels.empty}</p>}
      {!connection.closed && connection.tools.map(tool => {
        const allowed = connection.allowed.includes(tool);
        return <div key={tool} className="managed-tool">
          <label className="provider-consent"><input type="checkbox" checked={allowed} onChange={() => send({kind:"grant", id: connection.id, tools: allowed ? connection.allowed.filter(t => t !== tool) : [...connection.allowed, tool]})} />{labels.permit} · {tool}</label>
          {allowed && !running && <ToolCall tool={tool} id={connection.id} text={text} send={send} />}
        </div>;
      })}
    </>}
    {transport && (!connection || connection.closed) && <>
      {connection?.closed && <p role="status">{labels.recovery}</p>}
      {transport === "stdio" && <p>{labels.processHelp} {server.shared_process ? labels.shareHelp : labels.isolateHelp}</p>}
      <div className="actions"><label className="provider-consent"><input type="checkbox" checked={consent} onChange={event => setConsent(event.currentTarget.checked)} />{labels.confirm}</label>
        <button className="primary" disabled={!consent} onClick={() => { setConsent(false); send({kind:"connect", name, revision, consent}); }}>{connection ? labels.reconnect : labels.connect}</button></div>
    </>}
    <div className="actions"><button onClick={() => send({kind:"remove", name, revision})}>{labels.remove}</button></div>
  </article>;
}

type Session = ManagedMcp["sessions"][number];
type Launchers = { launchers: LauncherEvidence[]; check: () => void; draft: string };

type RequestBuffer = { provider: NativeProvider; prompt: string; lease: string };
type SessionEditor = Editor & Launchers & {
  session: Session;
  timeline: Ref<HTMLDetailsElement>;
  buffer: RequestBuffer;
  edit: (change: Partial<RequestBuffer>) => void;
};

function RunEvent({ms, label}: {ms: number; label: string}) {
  return <li><time dateTime={`PT${ms / 1000}S`}>{ms} ms</time>{label}</li>;
}

function Composer({ session, text, send, launchers, check, draft, buffer, edit, timeline }: SessionEditor) {
  const labels = text.managed;
  const { provider, prompt, lease } = buffer;
  const [consent, approve] = useState(false);
  const launcher = launchers.find(item => item.launcher === provider);
  const choices = session.servers.flatMap(({ name, connection }) => connection && !connection.closed && connection.allowed.length ? [{name, ...connection}] : []);
  const selected = choices.find(choice => choice.id === lease) ?? choices[0];
  const approval = JSON.stringify([selected?.id, selected?.allowed, launcher]);
  const [prior, setPrior] = useState(approval);
  if (prior !== approval) {
    setPrior(approval);
    approve(false);
  }
  const run = session.run;
  return <div className="run-desk">
    {run && <article className="run-exchange" aria-label={labels.latest}>
      <header className="plugin-identity">
        <h3>{labels.latest}</h3>
        <span className="run-state" data-state={run.state} role="status">{labels.states[run.state]}</span>
      </header>
      <div className="run-message">
        <strong>{labels.author}</strong>
        <pre dir="auto">{run.prompt}</pre>
      </div>
      <div className="run-message">
        <strong>{text.launcherNames[run.provider]} <span>· {run.server}</span></strong>
        {run.state === "completed" && <pre dir="auto">{run.answer}</pre>}
        {run.state === "running" && <div className="actions">
          <span>{run.attached_ms !== null ? labels.attached : labels.running}</span>
          <button className="danger" onClick={() => send({kind:"stop",run:run.id})}>{labels.stop}</button>
        </div>}
      </div>
      <details className="run-timeline" key={run.id} ref={timeline}>
        <summary>{labels.timeline}</summary>
        <ol>
          <RunEvent ms={0} label={labels.spawned} />
          {run.attached_ms !== null && <RunEvent ms={run.attached_ms} label={labels.attached} />}
          {run.finished_ms !== null && <RunEvent ms={run.finished_ms} label={labels.states[run.state]} />}
        </ol>
        {run.finished_ms !== null && run.attached_ms === null && <p>{labels.noAttachment}</p>}
      </details>
    </article>}
    {run?.state !== "running" && <form className="run-form" onSubmit={event => {
      event.preventDefault();
      if (!selected || !consent) return;
      send({kind:"launch",id:selected.id,provider,prompt,consent});
      approve(false);
    }}>
      <h3>{labels.request}</h3>
      <div className="actions">
        <label>{labels.provider} <select value={provider} onChange={event => { edit({provider: event.currentTarget.value as NativeProvider}); approve(false); }}>
          <option value="codex">Codex</option><option value="claude">Claude Code</option>
        </select></label>
        <button type="button" disabled={!draft} onClick={() => {edit({prompt:draft}); approve(false);}}>{labels.useDraft}</button>
      </div>
      <textarea aria-label={labels.request} value={prompt} onChange={event => {edit({prompt:event.currentTarget.value}); approve(false);}} rows={5} required />
      {selected ? <div className="run-tools">
        <select aria-label={text.mcpServer} value={selected.id} onChange={event => {edit({lease:event.currentTarget.value}); approve(false);}}>
          {choices.map(choice => <option key={choice.id} value={choice.id}>{choice.name}</option>)}
        </select>
        <strong>{labels.tools}</strong>{selected.allowed.map(tool => <code key={tool}>{tool}</code>)}
      </div> : <p>{labels.choose}</p>}
      {launcher?.state === "found" ? <code className="path">{launcher.path}</code> : <div className="actions">
        <span>{text.launcherStates[launcher?.state ?? "unchecked"]}</span>
        <button type="button" onClick={check}>{text.checkLaunchers}</button>
      </div>}
      <p>{labels.runHelp}</p>
      <label className="provider-consent"><input type="checkbox" checked={consent} disabled={!selected || launcher?.state !== "found" || !prompt.trim()} onChange={event => approve(event.currentTarget.checked)} />{labels.trust}</label>
      <button className="primary" disabled={!consent}>{labels.launch}</button>
    </form>}
  </div>;
}

export default function ManagedConnections({ view, text, busy, send, initialRun, ...launchers }: Launchers & { view: ManagedMcp | null; initialRun?: string; text: Copy; busy: boolean; send: (action: McpAction) => void }) {
  const labels = text.managed;
  const sessions = view?.sessions ?? [];
  const [selected, setSelected] = useState(() => initialRun ? sessions.find(s => s.run?.id === initialRun)?.id ?? "" : "");
  const [search, setSearch] = useState("");
  const [buffers, setBuffers] = useState(new Map<string,RequestBuffer>());
  const current = sessions.find(session => session.id === selected) ?? sessions.at(-1);
  const timeline = useRef<HTMLDetailsElement>(null);
  useLayoutEffect(() => {
    if (!initialRun || current?.run?.id !== initialRun || !timeline.current) return;
    timeline.current.open = true;
    timeline.current.querySelector("summary")?.focus();
  }, [initialRun]);
  const query = search.trim().toLowerCase();
  const matches = (value: string) => value.toLowerCase().includes(query);
  const results = sessions.flatMap(session => {
    const {run} = session;
    const detail = `${run ? text.launcherNames[run.provider] : session.id.slice(0,8)} · ${labels.states[run?.state ?? "ready"]}`;
    const row = {session, detail, evidence: ""};
    if (!query || matches(session.agent) || matches(detail)) return [row];
    if (!run) return [];
    if (matches(run.server)) return [{...row, evidence: run.server}];
    if (matches(run.prompt)) return [{...row, evidence: labels.request}];
    if (run.state === "completed" && matches(run.answer)) return [{...row, evidence: labels.answer}];
    return [];
  });
  const buffer = (current && buffers.get(current.id)) ?? { provider: current?.run?.provider ?? "codex", prompt: "", lease: "" };
  return <section className="panel sessions-panel" aria-label={labels.title}>
    <fieldset className="managed-sessions" disabled={busy}>
      <div className="session-index">
        <h2>{labels.sessions} <span className="worktree-count">{sessions.length}</span></h2>
        <form onSubmit={event => {
          event.preventDefault();
          send({kind: "start", agent: String(new FormData(event.currentTarget).get("agent"))});
          setSelected("");
          setSearch("");
          event.currentTarget.reset();
        }}><input name="agent" aria-label={labels.agent} placeholder={labels.agent} required /><button>{labels.start}</button></form>
        {sessions.length > 0 && <label className="run-search">{labels.search}
          <input type="search" autoComplete="off" spellCheck={false} value={search}
            onChange={event => setSearch(event.currentTarget.value)}
            onKeyDown={event => { if (event.key === "Escape" && !event.nativeEvent.isComposing) setSearch(""); }} />
        </label>}
        {query && <span role="status">{results.length ? `${results.length} / ${sessions.length}` : labels.noMatches}</span>}
        <nav aria-label={labels.sessions}>{results.map(({session, detail, evidence}) => <button className="worktree" key={session.id} aria-pressed={session === current} onClick={() => setSelected(session.id)}>
          <strong><span className="session-dot" data-state={session.run?.state} />{session.agent}</strong>
          <span>{detail}</span>
          {evidence && <span className="run-match">{evidence}</span>}
        </button>)}</nav>
      </div>
      {current ? <SessionDesk key={current.id} session={current} timeline={timeline} text={text} {...launchers} buffer={buffer}
        edit={change => setBuffers(new Map(buffers).set(current.id, {...buffer,...change}))}
        send={operation => {
          if (operation.kind === "end") {
            const remaining = new Map(buffers);
            remaining.delete(current.id);
            setBuffers(remaining);
          }
          send({kind:"manage",session:current.id,operation});
        }} /> : <p>{labels.help}</p>}
    </fieldset>
    {view?.problem && <p role="alert">{labels.problems[view.problem]}</p>}
  </section>;
}

function SessionDesk({session, text, send, ...launchers}: SessionEditor) {
  const labels = text.managed;
  const running = session.call?.state === "running";
  return <section className="managed-session" aria-label={session.agent}>
    <div className="plugin-identity"><strong>{session.agent} · {session.id.slice(0,8)}</strong><button onClick={() => send({kind:"end"})}>{labels.end}</button></div>
    <Composer session={session} text={text} send={send} {...launchers} />
    <section className="run-connections">
      <h3>{labels.title}</h3>
      {session.call && <CallStatus call={session.call} text={text} send={send} />}
      {session.servers.map(server => <Server running={running} key={server.revision} server={server} text={text} send={send} />)}
      <DefinitionEditor text={text} send={send} />
    </section>
  </section>;
}
