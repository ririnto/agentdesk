import { useId, useRef, useState } from "react";
import type { Copy } from "./copy";
import type { CodexSubagentEntry, CodexSubagentObservation, CodexWorkspaceCapacity } from "./host";

function LifecycleSummary({ entries, partial, text }: { entries: CodexSubagentEntry[]; partial: boolean; text: Copy }) {
  const active = entries.filter(entry => entry.status.type === "active");
  const waiting = (flag: "waiting_on_approval" | "waiting_on_user_input") => active.filter(entry => entry.status.type === "active" && entry.status.active_flags.includes(flag)).length;
  const counts = [
    [partial ? text.subagentObservedPage : text.subagentObservedChildren, entries.length],
    [text.subagentStatuses.active, active.length],
    [text.subagentFlags.waiting_on_approval, waiting("waiting_on_approval")],
    [text.subagentFlags.waiting_on_user_input, waiting("waiting_on_user_input")],
    ...(["idle", "not_loaded", "system_error", "unknown"] as const).map(status => [text.subagentStatuses[status], entries.filter(entry => entry.status.type === status).length]),
    [text.subagentConfiguredCapacity, text.mcpUnknown],
    [text.subagentTerminalOutcome, text.mcpUnknown]
  ];
  return <dl className="subagent-summary" aria-label={text.subagentLifecycle}>
    {counts.map(([label, count]) => <div key={label}><dt>{label}</dt><dd>{count}</dd></div>)}
  </dl>;
}

export default function SubagentObservation({ observation, text, language, port, validPort, unavailable, reading, read, clear }: {
  observation: CodexSubagentObservation | null;
  text: Copy;
  language: "english" | "korean";
  port: number;
  validPort: boolean;
  unavailable: boolean;
  reading: boolean;
  read: (port: number, parent: string) => void;
  clear: () => void;
}) {
  const parentId = useId();
  const [parent, setParent] = useState("");
  const [ancestors, setAncestors] = useState<string[]>([]);
  const parentField = useRef<HTMLInputElement>(null);
  const [consent, setConsent] = useState(false);
  const validParent = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(parent);
  const canRead = validPort && validParent && consent && !unavailable;
  const evidence = observation?.evidence;
  const previousParent = ancestors.at(-1);
  const selectScope = (scope: string) => {
    setParent(scope);
    setConsent(false);
    parentField.current?.focus();
  };
  return <section className="provider-skills" aria-label={text.subagentHeading}>
    <h3>{text.subagentHeading}</h3>
    <p>{text.subagentHelp}</p>
    <div className="mcp-scope-fields">
      <div className="mcp-thread-field"><label htmlFor={parentId}>{text.subagentParent}</label>
        <input id={parentId} ref={parentField} value={parent} maxLength={36} disabled={unavailable}
          onChange={event => { setParent(event.currentTarget.value); setConsent(false); setAncestors([]); }} /></div>
    </div>
    <label className="provider-consent"><input type="checkbox" checked={consent} disabled={!validPort || !validParent || unavailable}
      onChange={event => setConsent(event.currentTarget.checked)} />{text.subagentConsent}</label>
    <div className="actions">
      {previousParent !== undefined && <button type="button" disabled={unavailable} onClick={() => {
        setAncestors(ancestors.slice(0, -1));
        selectScope(previousParent);
      }}>{text.subagentBack}</button>}
      <button type="button" disabled={!canRead} onClick={() => { setConsent(false); read(port, parent); }}>{text.subagentRead}</button>
      {observation && <button type="button" disabled={unavailable} onClick={clear}>{text.subagentClear}</button>}
    </div>
    <div className="mcp-diagnostics-result" aria-live="polite" aria-busy={reading}>
      {evidence && !reading && (evidence.state === "unavailable" ?
        <p role="alert">{text.providerStages[evidence.stage]}: {text.providerProblems[evidence.problem.kind]}</p> : <>
        <div className="plugin-provenance">
          <span>{text.subagentParent}: <bdi>{observation?.parent_thread_id}</bdi></span>
          <span><bdi>ws://127.0.0.1:{evidence.port}/</bdi></span>
          <span>{text.providerObservedAt}: {evidence.observed_at === null ? text.providerUnknownTime : new Intl.DateTimeFormat(language === "korean" ? "ko-KR" : "en-US", { dateStyle: "medium", timeStyle: "short" }).format(new Date(evidence.observed_at * 1000))}</span>
        </div>
        <LifecycleSummary entries={evidence.entries} partial={evidence.partial} text={text} />
        <p>{text.subagentLifecycleHelp}</p>
        {evidence.partial && <p role="status">{text.subagentPartial}</p>}
        {evidence.entries.length === 0 ? <p role="status">{text.subagentEmpty}</p> :
          <ul className="plugin-results">{evidence.entries.map(entry => <li key={entry.id}>
            <div className="plugin-row-heading">
              <strong><bdi>{entry.agent_nickname ?? entry.id}</bdi></strong>
              <button type="button" aria-label={text.subagentInspectLabel(entry.agent_nickname ?? entry.id)}
                disabled={unavailable || parent !== entry.parent_thread_id}
                onClick={() => { setAncestors([...ancestors, entry.parent_thread_id]); selectScope(entry.id); }}>{text.subagentInspect}</button>
            </div>
            <dl>
              <div><dt>{text.subagentStatus}</dt><dd>{text.subagentStatuses[entry.status.type]}{entry.status.type === "active" && entry.status.active_flags.map((flag, index) => <span key={index}> · {text.subagentFlags[flag]}</span>)}</dd></div>
              <div><dt>{text.subagentRole}</dt><dd><bdi>{entry.agent_role ?? text.mcpUnknown}</bdi></dd></div>
              <div><dt>{text.subagentProvider}</dt><dd><bdi>{entry.model_provider}</bdi></dd></div>
              <div><dt>{text.subagentModel}</dt><dd><bdi>{entry.model ?? text.mcpUnknown}</bdi></dd></div>
              <div><dt>{text.subagentEffort}</dt><dd><bdi>{entry.reasoning_effort ?? text.mcpUnknown}</bdi></dd></div>
              <div><dt>{text.mcpThread}</dt><dd><bdi>{entry.id}</bdi></dd></div>
              <div><dt>{text.subagentSession}</dt><dd><bdi>{entry.session_id}</bdi></dd></div>
              <div><dt>{text.subagentStorage}</dt><dd>{entry.ephemeral ? text.subagentEphemeral : text.subagentPersisted}</dd></div>
            </dl>
          </li>)}</ul>}
      </>)}
    </div>
  </section>;
}

export function WorkspaceCapacity({ observation, workspaceRoot, text, language, port, validPort, unavailable, reading, read, clear }: {
  observation: CodexWorkspaceCapacity | null;
  workspaceRoot: string | undefined;
  text: Copy;
  language: "english" | "korean";
  port: number;
  validPort: boolean;
  unavailable: boolean;
  reading: boolean;
  read: (port: number, root: string) => void;
  clear: () => void;
}) {
  const helpId = useId();
  const [consent, setConsent] = useState(false);
  const evidence = observation?.port === port ? observation.evidence : undefined;
  return <section className="provider-skills" aria-label={text.capacityHeading}>
    <h3>{text.capacityHeading}</h3>
    <p id={helpId}>{text.capacityHelp}</p>
    {workspaceRoot ? <>
      <p className="path"><bdi>{workspaceRoot}</bdi></p>
      <label className="provider-consent"><input type="checkbox" checked={consent} aria-describedby={helpId}
        disabled={!validPort || unavailable} onChange={event => setConsent(event.currentTarget.checked)} />{text.capacityConsent}</label>
      <div className="actions">
        <button type="button" disabled={!validPort || !consent || unavailable}
          onClick={() => { setConsent(false); read(port, workspaceRoot); }}>{text.capacityRead}</button>
        {observation && <button type="button" disabled={unavailable} onClick={clear}>{text.capacityClear}</button>}
      </div>
      <div className="mcp-diagnostics-result" aria-live="polite" aria-busy={reading}>
        {evidence && !reading && (evidence.state === "unavailable" ?
          <p role="alert">{text.providerStages[evidence.stage]}: {text.providerProblems[evidence.problem.kind]}</p> : <>
          <dl className="subagent-summary"><div><dt>{text.capacityHeading}</dt><dd>{evidence.entries[0] ?? text.mcpUnknown}</dd></div></dl>
          <div className="plugin-provenance">
            <span><bdi>ws://127.0.0.1:{evidence.port}/</bdi></span>
            <span>{text.providerObservedAt}: {evidence.observed_at === null ? text.providerUnknownTime : new Intl.DateTimeFormat(language === "korean" ? "ko-KR" : "en-US", { dateStyle: "medium", timeStyle: "short" }).format(new Date(evidence.observed_at * 1000))}</span>
          </div>
        </>)}
      </div>
    </> : <p>{text.capacityNoWorkspace}</p>}
  </section>;
}
