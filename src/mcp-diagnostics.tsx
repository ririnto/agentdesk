import { useId, useState } from "react";
import type { Copy } from "./copy";
import type { CodexCatalogEvidence, CodexMcpEntry } from "./host";

export default function McpDiagnostics({ evidence, text, language, port, validPort, unavailable, reading, read, clear }: {
  evidence: CodexCatalogEvidence<CodexMcpEntry> | null;
  text: Copy;
  language: "english" | "korean";
  port: number;
  validPort: boolean;
  unavailable: boolean;
  reading: boolean;
  read: (port: number, thread: string, server: string, environment: string | null) => void;
  clear: () => void;
}) {
  const threadId = useId();
  const serverId = useId();
  const environmentId = useId();
  const [thread, setThread] = useState("");
  const [server, setServer] = useState("");
  const [environment, setEnvironment] = useState("");
  const [consentedPort, setConsentedPort] = useState<number | null>(null);
  const validIdentifier = (value: string) => /^[A-Za-z0-9_.-]{1,128}$/.test(value) && /[A-Za-z0-9]/.test(value);
  const validScope = /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i.test(thread)
    && validIdentifier(server) && (environment === "" || validIdentifier(environment));
  const canConsent = validPort && validScope && !unavailable;
  const consent = canConsent && consentedPort === port;
  return <section className="provider-skills" aria-label={text.mcpHeading}>
    <h3>{text.mcpHeading}</h3>
    <p>{text.mcpHelp}</p>
    <div className="mcp-scope-fields">
      <div className="mcp-thread-field"><label htmlFor={threadId}>{text.mcpThread}</label>
        <input id={threadId} value={thread} maxLength={36} disabled={unavailable} onChange={event => { setThread(event.currentTarget.value); setConsentedPort(null); }} /></div>
      <div><label htmlFor={serverId}>{text.mcpServer}</label>
        <input id={serverId} value={server} maxLength={128} disabled={unavailable} onChange={event => { setServer(event.currentTarget.value); setConsentedPort(null); }} /></div>
      <div><label htmlFor={environmentId}>{text.mcpEnvironment}</label>
        <input id={environmentId} value={environment} maxLength={128} disabled={unavailable} onChange={event => { setEnvironment(event.currentTarget.value); setConsentedPort(null); }} /></div>
    </div>
    <label className="provider-consent"><input type="checkbox" checked={consent} disabled={!canConsent} onChange={event => setConsentedPort(event.currentTarget.checked ? port : null)} />{text.mcpConsent}</label>
    <div className="actions">
      <button type="button" disabled={!consent} onClick={() => { setConsentedPort(null); read(port, thread, server, environment || null); }}>{text.mcpRead}</button>
      {evidence && <button type="button" disabled={unavailable} onClick={clear}>{text.mcpClear}</button>}
    </div>
    <div className="mcp-diagnostics-result" aria-live="polite" aria-busy={reading}>
    {evidence && !reading && (evidence.state === "unavailable" ? <p role="alert">{text.providerStages[evidence.stage]}: {text.providerProblems[evidence.problem.kind]}</p> : <>
      <div className="plugin-provenance">
        <span><bdi>ws://127.0.0.1:{evidence.port}/</bdi></span>
        <span>{text.providerObservedAt}: {evidence.observed_at === null ? text.providerUnknownTime : new Intl.DateTimeFormat(language === "korean" ? "ko-KR" : "en-US", { dateStyle: "medium", timeStyle: "short" }).format(new Date(evidence.observed_at * 1000))}</span>
      </div>
      <ul className="plugin-results">{evidence.entries.map(entry => <li key={`${entry.thread_id}:${entry.server_name}:${entry.environment_id ?? ""}`}>
        <strong><bdi>{entry.server_name}</bdi></strong>
        <dl>
          <div><dt>{text.mcpThread}</dt><dd><bdi>{entry.thread_id}</bdi></dd></div>
          <div><dt>{text.mcpEnvironment}</dt><dd><bdi>{entry.environment_id ?? text.mcpEnvironmentUnknown}</bdi></dd></div>
          {entry.result.state === "observed" && <>
            <div><dt>{text.mcpConnection}</dt><dd>{entry.result.connection === null ? text.mcpUnknown : text.mcpConnections[entry.result.connection]}</dd></div>
            <div><dt>{text.mcpAuthentication}</dt><dd>{text.mcpAuthentications[entry.result.authentication]}</dd></div>
            <div><dt>{text.mcpTransport}</dt><dd>{text.mcpTransports[entry.result.transport]}</dd></div>
            <div><dt>{text.mcpCapabilities}</dt><dd>{entry.result.capabilities_reported ? text.mcpReported : text.mcpUnknown}</dd></div>
            <div><dt>{text.mcpTools}</dt><dd>{entry.result.tools ?? text.mcpUnknown}</dd></div>
            <div><dt>{text.mcpResources}</dt><dd>{entry.result.resources}</dd></div>
            <div><dt>{text.mcpTemplates}</dt><dd>{entry.result.resource_templates}</dd></div>
          </>}
        </dl>
        {entry.result.state === "missing" ? <p role="status">{text.mcpMissing}</p> : <p>{text.mcpInventoryHelp}</p>}
      </li>)}</ul>
    </>)}
    </div>
  </section>;
}
