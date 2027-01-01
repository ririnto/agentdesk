import { useLayoutEffect, useRef, useState, type Ref } from "react";
import type { Copy } from "./copy";
import type { HistoryRequest, NativeRun, NativeProvider, LauncherEvidence, ManagedCall, ManagedMcp, ManagedServer, McpAction, McpDefinition, McpOperation, McpScope } from "./host";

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

function CallStatus({ call, text, send }: { call: ManagedCall; text: Copy; send?: Editor["send"] }) {
  const labels = text.managed;
  if (call.state === "running") return <div className="actions">
    <span role="status">{labels.running} · {call.tool}{call.completed !== null && ` · ${call.completed}${call.total === null ? "" : ` / ${call.total}`}`}</span>
    {send && <button onClick={() => send({ kind: "cancel", call: call.id })}>{labels.cancel}</button>}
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

export type RequestBuffer = { provider: NativeProvider; prompt: string; lease: string };
type SessionEditor = Editor & Launchers & {
  session: Session;
  timeline: Ref<HTMLDetailsElement>;
  buffer: RequestBuffer;
  edit: (change: Partial<RequestBuffer>) => void;
};

function callLabel(succeeded: boolean | null, state: NativeRun["state"], labels: Copy["managed"]) {
  if (succeeded === null) return state === "running" ? labels.awaitingResult : labels.noResult;
  return succeeded ? labels.toolSuccess : labels.toolFailure;
}

function RunEvent({ms, label, tool, failed}: {ms: number; label: string; tool?: string; failed?: boolean}) {
  return <li data-failed={failed}><time dateTime={`PT${ms / 1000}S`}>{ms} ms</time>
    <span>{tool && <code>{tool}</code>}{label}</span></li>;
}

function RunUsage({run, labels}: {run: NativeRun; labels: Copy["managed"]["usage"]}) {
  const usage = run.state === "completed" ? run.usage : undefined;
  const codex = run.provider === "codex";
  return <div className="run-usage" role="group" aria-label={labels.title}>
    <dl>
      <div><dt>{labels.relay}</dt><dd>{run.relay_requests ?? labels.unknown}</dd></div>
      {usage && <>
        <div><dt>{labels.total}</dt><dd>{usage.total_tokens ?? labels.unknown}</dd></div>
        <div><dt>{labels.input}</dt><dd>{usage.input_tokens ?? labels.unknown}</dd></div>
        <div><dt>{labels.output}</dt><dd>{usage.output_tokens ?? labels.unknown}</dd></div>
        <div><dt>{codex ? labels.cached : labels.reads}</dt><dd>{usage.cache_read_tokens ?? labels.unknown}</dd></div>
        <div><dt>{codex ? labels.reasoning : labels.writes}</dt>
          <dd>{(codex ? usage.reasoning_tokens : usage.cache_write_tokens) ?? labels.unknown}</dd></div>
        {usage.estimated_usd !== null && <div className="run-estimate"><dt>{labels.estimate}</dt><dd>{usage.estimated_usd} USD</dd></div>}
      </>}
    </dl>
    {usage?.quality === "partial" && <span>{labels.partial}</span>}
    {!usage && run.state !== "running" && <span>{labels.unavailable}</span>}
  </div>;
}

function RunExchange({run,text,timeline,title,stop}: {
  run: NativeRun; text: Copy; timeline?: Ref<HTMLDetailsElement>; title: string; stop?: () => void;
}) {
  const labels = text.managed;
  return <article className="run-exchange" aria-label={title}>
      <header className="plugin-identity">
        <h3>{title}</h3>
        <span className="run-state" data-state={run.state} role="status">{labels.states[run.state]}</span>
      </header>
      <div className="run-message">
        <strong>{labels.author}</strong>
        <pre dir="auto">{run.prompt}</pre>
      </div>
      <div className="run-message">
        <strong>{text.launcherNames[run.provider]} <span>· {run.server}</span></strong>
        {run.code_mode && <p>{run.code_mode === "exec_reported" ? labels.execReported
          : run.state === "running" ? labels.modeRequested : labels.noExec}</p>}
        {run.state === "completed" && <pre dir="auto">{run.answer}</pre>}
        {run.state === "running" && stop && <div className="actions">
          <span>{run.attached_ms !== null ? labels.attached : labels.running}</span>
          <button className="danger" onClick={stop}>{labels.stop}</button>
        </div>}
      </div>
      <details className="run-timeline" key={run.id} ref={timeline}>
        <summary>{labels.timeline}</summary>
        <RunUsage run={run} labels={labels.usage} />
        <ol>
          <RunEvent ms={0} label={labels.spawned} />
          {run.attached_ms !== null && <RunEvent ms={run.attached_ms} label={labels.attached} />}
          {run.calls?.map(({ms,tool,succeeded},index) => <RunEvent key={index} ms={ms} tool={tool} failed={succeeded === false}
            label={callLabel(succeeded, run.state, labels)} />)}
          {run.finished_ms !== null && <RunEvent ms={run.finished_ms} label={labels.states[run.state]} />}
        </ol>
        {run.omitted_calls > 0 && <p>{labels.omittedCalls(run.omitted_calls)}</p>}
        {run.finished_ms !== null && run.attached_ms === null && <p>{labels.noAttachment}</p>}
      </details>
    </article>;
}

function Composer({ session, text, send, launchers, check, draft, buffer, edit, timeline }: SessionEditor) {
  const labels = text.managed;
  const { provider, prompt, lease } = buffer;
  const [codeMode, setCodeMode] = useState(false);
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
    {run && <RunExchange run={run} text={text} timeline={timeline} title={labels.latest}
      stop={() => send({kind:"stop", run:run.id})} />}
    {run?.state !== "running" && <form className="run-form" onSubmit={event => {
      event.preventDefault();
      if (!selected || !consent) return;
      send({kind:"launch",id:selected.id,provider,prompt,consent,code_mode:codeMode});
      setCodeMode(false);
      approve(false);
    }}>
      <h3>{labels.request}</h3>
      <div className="actions">
        <label>{labels.provider} <select value={provider} onChange={event => { edit({provider: event.currentTarget.value as NativeProvider}); setCodeMode(false); approve(false); }}>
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
      {provider === "codex" ? <>
        <label className="provider-consent"><input type="checkbox" checked={codeMode} disabled={launcher?.state !== "found" || !selected}
          onChange={event => { setCodeMode(event.currentTarget.checked); approve(false); }} />{labels.codeMode}</label>
        {codeMode && <p>{labels.modeHelp}</p>}
      </> : <p>{labels.modeUnavailable}</p>}
      <p>{labels.runHelp}</p>
      <label className="provider-consent"><input type="checkbox" checked={consent} disabled={!selected || launcher?.state !== "found" || !prompt.trim()} onChange={event => approve(event.currentTarget.checked)} />{labels.trust}</label>
      <button className="primary" disabled={!consent}>{labels.launch}</button>
    </form>}
  </div>;
}

type History = NonNullable<ManagedMcp["history"]>;
type Saved = NonNullable<History["opened"]>;

export default function ManagedConnections({ view, text, busy, send, initialRun, buffers, setBuffers, ...launchers }: Launchers & {
  view: ManagedMcp | null; initialRun?: string; text: Copy; busy: boolean;
  send: (action: McpAction) => Promise<ManagedMcp | null | undefined>;
  buffers: Map<string,RequestBuffer>; setBuffers: (buffers: Map<string,RequestBuffer>) => void;
}) {
  const labels = text.managed;
  const sessions = view?.sessions ?? [];
  const [selected, setSelected] = useState<{id?: string; timeline?: string}>(() => ({
    id: initialRun ? sessions.find(s => s.run?.id === initialRun)?.id : undefined, timeline: initialRun,
  }));
  const [search, setSearch] = useState("");
  const [browsing, setBrowsing] = useState(false);
  const historyButton = useRef<HTMLButtonElement>(null);
  const composer = useRef<HTMLFieldSetElement>(null);
  const returnTo = useRef<"button" | "draft" | null>(null);
  useLayoutEffect(() => {
    if (busy || browsing || !returnTo.current) return;
    if (returnTo.current === "button") historyButton.current?.focus();
    else composer.current?.querySelector<HTMLTextAreaElement>(".run-form textarea")?.focus();
    returnTo.current = null;
  }, [busy,browsing]);
  async function history(operation: HistoryRequest) {
    const next = await send({kind:"history",operation});
    if (!next) return false;
    if (operation.kind === "dismiss") returnTo.current = "button";
    setBrowsing(!!next.history);
    return !next.problem;
  }
  async function resume(saved: Saved) {
    const next = await send({kind:"start",agent:saved.agent});
    const fresh = next?.sessions.at(-1);
    if (!fresh || next?.problem) return;
    setSelected({id:fresh.id});
    setSearch("");
    setBuffers(new Map(buffers).set(fresh.id,{provider:saved.provider,prompt:saved.draft,lease:""}));
    returnTo.current = "draft";
    setBrowsing(false);
  }
  const current = sessions.find(session => session.id === selected.id) ?? sessions.at(-1);
  const timeline = useRef<HTMLDetailsElement>(null);
  useLayoutEffect(() => {
    if (!selected.timeline || current?.run?.id !== selected.timeline || !timeline.current) return;
    timeline.current.open = true;
    timeline.current.querySelector("summary")?.focus();
  }, [selected]);
  const query = search.trim().toLowerCase();
  const matches = (value: string) => value.toLowerCase().includes(query);
  const results = sessions.flatMap(session => {
    const {run} = session;
    const detail = `${run ? text.launcherNames[run.provider] : session.id.slice(0,8)} · ${labels.states[run?.state ?? "ready"]}`;
    const row = {session, detail, evidence: "", timeline: false};
    if (!query || matches(session.agent) || matches(detail)) return [row];
    if (!run) return [];
    if (matches(run.server)) return [{...row, evidence: run.server}];
    for (const call of run.calls ?? []) {
      const evidence = `${call.tool} · ${callLabel(call.succeeded,run.state,labels)}`;
      if (matches(evidence)) return [{...row, evidence, timeline: true}];
    }
    if (matches(run.prompt)) return [{...row, evidence: labels.request}];
    if (run.state === "completed" && matches(run.answer)) return [{...row, evidence: labels.answer}];
    return [];
  });
  const buffer = (current && buffers.get(current.id)) ?? { provider: current?.run?.provider ?? "codex", prompt: "", lease: "" };
  return <section className="panel sessions-panel" aria-label={labels.title}>
    {browsing && view?.history && <SessionHistory shelf={view.history} text={text} busy={busy} packing={view.packing}
      act={history} resume={resume} />}
    <fieldset ref={composer} className="managed-sessions" hidden={browsing && !!view?.history} disabled={busy}>
      <div className="session-index">
        <h2>{labels.sessions} <span className="worktree-count">{sessions.length}</span></h2>
        <form onSubmit={event => {
          event.preventDefault();
          send({kind: "start", agent: String(new FormData(event.currentTarget).get("agent"))});
          setSelected({});
          setSearch("");
          event.currentTarget.reset();
        }}><input name="agent" aria-label={labels.agent} placeholder={labels.agent} required /><button>{labels.start}</button></form>
        <button type="button" ref={historyButton} onClick={() => void history({kind:"browse"})}>{labels.history}</button>
        {sessions.length > 0 && <label className="run-search">{labels.search}
          <input type="search" autoComplete="off" spellCheck={false} value={search}
            onChange={event => setSearch(event.currentTarget.value)}
            onKeyDown={event => { if (event.key === "Escape" && !event.nativeEvent.isComposing) setSearch(""); }} />
        </label>}
        {query && <span role="status">{results.length ? `${results.length} / ${sessions.length}` : labels.noMatches}</span>}
        <nav aria-label={labels.sessions}>{results.map(({session, detail, evidence, timeline}) => <button className="worktree" key={session.id} aria-pressed={session === current}
          onClick={() => setSelected({id:session.id, timeline: timeline ? session.run?.id : undefined})}>
          <strong><span className="session-dot" data-state={session.run?.state} />{session.agent}</strong>
          <span>{detail}</span>
          {evidence && <span className="run-match">{evidence}</span>}
        </button>)}</nav>
      </div>
      {current ? <SessionDesk key={current.id} session={current} timeline={timeline} text={text} {...launchers} buffer={buffer}
        edit={change => setBuffers(new Map(buffers).set(current.id, {...buffer,...change}))}
        send={async operation => {
          const next = await send({kind:"manage",session:current.id,operation});
          if (!next || next.problem) return;
          if (operation.kind === "end" || operation.kind === "archive") {
            if (operation.kind === "archive") setBrowsing(true);
            const remaining = new Map(buffers);
            remaining.delete(current.id);
            setBuffers(remaining);
          }
        }} /> : <p>{labels.help}</p>}
    </fieldset>
    {view?.problem && <p role="alert">{labels.problems[view.problem]}</p>}
  </section>;
}

function SessionDesk({session, text, send, ...launchers}: SessionEditor) {
  const labels = text.managed;
  const running = session.call?.state === "running";
  const dialog = useRef<HTMLDialogElement>(null);
  const active = running || session.run?.state === "running";
  return <section className="managed-session" aria-label={session.agent}>
    <div className="plugin-identity"><strong>{session.agent} · {session.id.slice(0,8)}</strong>
      <div className="actions">
        <button type="button" disabled={active} onClick={() => dialog.current?.showModal()}>{labels.archive}</button>
        <button onClick={() => send({kind:"end"})}>{labels.end}</button>
      </div>
    </div>
    {active && <p>{labels.finishFirst}</p>}
    <dialog className="panel draft-dialog" ref={dialog} aria-labelledby="archive-title">
      <h2 id="archive-title">{labels.archiveTitle}</h2>
      <strong>{session.agent}</strong>
      <p>{labels.archiveNotice}</p>
      <div className="actions">
        <button type="button" onClick={() => dialog.current?.close()}>{text.cancel}</button>
        <button type="button" className="primary" disabled={active} onClick={() => {
          dialog.current?.close();
          send({kind:"archive",consent:true,draft:launchers.buffer.prompt,provider:launchers.buffer.provider});
        }}>{labels.archive}</button>
      </div>
    </dialog>
    <Composer session={session} text={text} send={send} {...launchers} />
    <section className="run-connections">
      <h3>{labels.title}</h3>
      {session.call && <CallStatus call={session.call} text={text} send={send} />}
      {session.servers.map(server => <Server running={running} key={server.revision} server={server} text={text} send={send} />)}
      <DefinitionEditor text={text} send={send} />
    </section>
  </section>;
}

function SessionHistory({shelf, text, busy, packing, act, resume}: {
  shelf: History; text: Copy; busy: boolean; packing: boolean;
  act: (operation:HistoryRequest)=>Promise<boolean>; resume: (record:Saved)=>void;
}) {
  const labels = text.managed;
  const [query, setQuery] = useState("");
  const [archived, setArchived] = useState(true);
  const search = useRef<HTMLInputElement>(null);
  const detail = useRef<HTMLHeadingElement>(null);
  const opened = shelf.opened;
  const rows = shelf.entries.filter(entry => entry.archived === archived &&
    `${entry.agent} ${entry.id}`.toLowerCase().includes(query.trim().toLowerCase()));
  const selected = rows.find(entry => entry.id === opened?.id);
  useLayoutEffect(() => {
    if (!busy) (detail.current ?? search.current)?.focus();
  }, [busy, opened?.id, archived]);
  return <section className="session-history" aria-label={labels.history}>
    <div className="actions"><h2>{labels.history}</h2>
      <button type="button" disabled={busy} onClick={()=>act({kind:"dismiss"})}>{labels.hide}</button>
    </div>
    <div className="actions">
      <div className="actions">{[true,false].map(flag=><button type="button" key={String(flag)} aria-pressed={flag===archived}
        onClick={()=>{setArchived(flag);setQuery("");}}>{flag?labels.archived:labels.restored} · {shelf.entries.filter(row=>row.archived===flag).length}</button>)}</div>
      <button type="button" disabled={busy} onClick={()=>act({kind:"browse"})}>{text.refresh}</button>
    </div>
    {shelf.unreadable>0 && <p role="alert">{labels.unreadable(shelf.unreadable)}</p>}
    {shelf.packing ? <div className="actions"><span role="status">{labels.compressing}</span>
      <button type="button" disabled={busy} onClick={()=>act({kind:"cancel",id:shelf.packing!})}>{labels.cancelPack}</button>
    </div> : shelf.result && <p role="status">{labels.packResults[shelf.result]}</p>}
    <div className="history-grid">
      <div className="session-index">
        <label className="run-search">{labels.historySearch}
          <input ref={search} type="search" autoComplete="off" spellCheck={false} value={query} onChange={e=>setQuery(e.target.value)} />
        </label>
        <div className="history-rows">
          {rows.map(entry=><button className="worktree" type="button" key={entry.id} aria-pressed={selected===entry} disabled={busy}
            onClick={()=>act({kind:"read",id:entry.id})}>
            <strong>{entry.agent} · {entry.id.slice(0,8)}</strong>
            <span>{new Date(entry.closed_at*1000).toLocaleString(document.documentElement.lang)}</span>
            <span>{labels.historyCounts(entry.runs,entry.calls)}</span>
            <span>{entry.gzip && `gzip · ${entry.original_bytes} → `}{entry.stored_bytes} B</span>
          </button>)}
          {!rows.length && <p role="status">{labels.emptyHistory}</p>}
        </div>
      </div>
      <div className="saved-record">
        {opened && selected ? <>
          <h3 tabIndex={-1} ref={detail}>{opened.agent} · {opened.id.slice(0,8)}</h3>
          <div className="actions">
            <button type="button" disabled={busy} onClick={async ()=>{
              const moved = await act({kind:"set_archived",id:selected.id,archived:!archived,revision:selected.revision});
              if (moved) setArchived(!archived);
            }}>{archived?labels.unarchive:labels.again}</button>
            {!archived && <button type="button" className="primary" disabled={busy} onClick={()=>resume(opened)}>{labels.continue}</button>}
            {archived && !selected.gzip && !packing && selected.original_bytes>=8192 && <button type="button" disabled={busy}
              onClick={()=>act({kind:"compress",id:selected.id,revision:selected.revision})}>{labels.compress}</button>}
          </div>
          {opened.draft && <div className="run-message"><strong>{labels.unsent} · {text.launcherNames[opened.provider]}</strong><pre dir="auto">{opened.draft}</pre></div>}
          {opened.transcript.runs.map((run,i)=><RunExchange key={run.id} run={run} text={text} title={`${labels.timeline} · ${i+1}`} />)}
          {opened.transcript.calls.map(call=><CallStatus key={call.id} call={call} text={text} />)}
        </> : <p>{labels.historyHelp}</p>}
      </div>
    </div>
  </section>;
}
