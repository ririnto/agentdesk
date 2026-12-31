import { useId, useRef, useState } from "react";
import type { Copy } from "./copy";
import type { CodexCatalogEntry, CodexCatalogEvidence, CodexMcpEntry, CodexPluginDetail, CodexSkillEntry, CodexSubagentObservation, CodexWorkspaceCapacity, CodexWorkspaceMcpConfig, PluginCatalogObservation, PluginCatalogScope } from "./host";
import ManagedConnections from "./managed-connections";
import type { ManagedMcp, McpAction } from "./host";
import McpDiagnostics from "./mcp-diagnostics";
import SubagentObservation, { WorkspaceCapacity } from "./subagent-observation";

const PAGE_SIZE = 20;
type VersionEvidence = "different" | "matching" | "unknown" | "not_installed";

function versionEvidence(entry: CodexCatalogEntry): VersionEvidence {
  if (!entry.installed) return "not_installed";
  if (entry.advertised_version === null || entry.local_version === null) return "unknown";
  return entry.advertised_version === entry.local_version ? "matching" : "different";
}

function ActionRequirements({ entry, text }: { entry: CodexCatalogEntry; text: Copy }) {
  const notice = entry.must_show_installation_interstitial;
  const blocked = entry.install_policy === "NOT_AVAILABLE" || entry.availability === "disabled_by_admin" || entry.disabled_reason !== null;
  return <details>
    <summary>{entry.installed ? text.providerAction.update : text.providerAction.install}</summary>
    <strong>{blocked ? text.providerBlocked : versionEvidence(entry) === "matching" ? text.providerNoUpdate : text.providerActionUnknown}</strong>
    <dl>
      <div><dt>{text.providerNotice}</dt><dd>{notice === null ? text.providerAvailabilityUnknown : notice ? text.providerNoticeRequired : text.providerNoticeOptional}</dd></div>
    </dl>
    <p>{text.providerActionHelp}</p>
  </details>;
}

export default function CodexCatalog({ managed, manage, observation, pluginDetail, skills, mcp, mcpConfig, subagents, capacity, workspaceRoot, text, language, unavailable, reading, read, clear, readPluginDetail, readSkills, clearSkills, readMcp, clearMcp, readMcpConfig, clearMcpConfig, readSubagents, clearSubagents, readCapacity, clearCapacity }: {
  managed: ManagedMcp | null;
  manage: (action: McpAction) => void;
  observation: PluginCatalogObservation | null;
  pluginDetail: CodexCatalogEvidence<CodexPluginDetail> | null;
  skills: CodexCatalogEvidence<CodexSkillEntry> | null;
  mcp: CodexCatalogEvidence<CodexMcpEntry> | null;
  mcpConfig: CodexWorkspaceMcpConfig | null;
  subagents: CodexSubagentObservation | null;
  capacity: CodexWorkspaceCapacity | null;
  workspaceRoot: string | undefined;
  text: Copy;
  language: "english" | "korean";
  unavailable: boolean;
  reading: boolean;
  read: (port: number, scope: PluginCatalogScope) => void;
  clear: () => void;
  readPluginDetail: (port: number, pluginId: string) => void;
  readSkills: (port: number) => void;
  clearSkills: () => void;
  readMcp: (port: number, thread: string, server: string, environment: string | null) => void;
  clearMcp: () => void;
  readMcpConfig: (port: number, root: string) => void;
  clearMcpConfig: () => void;
  readSubagents: (port: number, parent: string) => void;
  clearSubagents: () => void;
  readCapacity: (port: number, root: string) => void;
  clearCapacity: () => void;
}) {
  const portId = useId();
  const searchId = useId();
  const [portText, setPortText] = useState("");
  const [consent, setConsent] = useState(false);
  const consentInput = useRef<HTMLInputElement>(null);
  const focusInspection = useRef(false);
  const [inspectedPlugin, setInspectedPlugin] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [versionFilter, setVersionFilter] = useState<VersionEvidence | "all">("all");
  const [page, setPage] = useState(0);
  const [skillQuery, setSkillQuery] = useState("");
  const [skillPage, setSkillPage] = useState(0);
  const skillSearchId = useId();
  const port = Number(portText);
  const validPort = /^[0-9]{1,5}$/.test(portText) && port > 0 && port <= 65535;
  const evidence = observation?.evidence;
  const entries = evidence?.state === "ready" ? evidence.entries : [];
  const visible = entries.filter(entry =>
    (versionFilter === "all" || versionEvidence(entry) === versionFilter) &&
    [entry.id, entry.name, entry.marketplace].some(value => value.toLocaleLowerCase().includes(query.trim().toLocaleLowerCase())));
  const last = Math.min((page + 1) * PAGE_SIZE, visible.length);
  const skillEntries = skills?.state === "ready" ? skills.entries : [];
  const visibleSkills = skillEntries.filter(entry => [entry.name, entry.scope, entry.plugin_id ?? ""].some(value => value.toLocaleLowerCase().includes(skillQuery.trim().toLocaleLowerCase())));
  const skillLast = Math.min((skillPage + 1) * PAGE_SIZE, visibleSkills.length);
  return <section className="panel plugin-catalog" aria-label={text.providerHeading}>
    <h2>{text.providerHeading}</h2>
    <p>{text.providerHelp}</p>
    <p>{text.providerFallback}</p>
    <label htmlFor={portId}>{text.providerPort}</label>
    <input id={portId} inputMode="numeric" maxLength={5} value={portText} disabled={unavailable}
      onChange={event => { setPortText(event.currentTarget.value); setConsent(false); setInspectedPlugin(null); }} />
    <p><bdi>ws://127.0.0.1:{validPort ? port : "…"}/</bdi></p>
    <label className="provider-consent"><input ref={consentInput} type="checkbox" checked={consent} disabled={!validPort || unavailable}
      onChange={event => setConsent(event.currentTarget.checked)} />{text.providerConsent}</label>
    <div className="actions">
      {(["local", "curated_remote", "default_remote"] as const).map(scope =>
        <button type="button" key={scope} className={scope === "local" ? "primary" : undefined} disabled={!validPort || !consent || unavailable}
          onClick={() => { setConsent(false); setInspectedPlugin(null); setQuery(""); setVersionFilter("all"); setPage(0); read(port, scope); }}>{text.providerRead[scope]}</button>)}
      <button type="button" disabled={!validPort || !consent || unavailable}
        onClick={() => { setConsent(false); setSkillQuery(""); setSkillPage(0); readSkills(port); }}>{text.providerReadSkills}</button>
      {evidence && <button type="button" disabled={unavailable} onClick={() => { setInspectedPlugin(null); clear(); }}>{text.providerClear}</button>}
    </div>
    {reading ? <p role="status">{text.providerReading}</p> : !evidence ? <p role="status">{text.providerNoObservation}</p>
      : evidence.state === "unavailable" ? <p role="alert">{observation && text.providerScopes[observation.scope]} · {text.providerStages[evidence.stage]}: {text.providerProblems[evidence.problem.kind]}</p>
      : <>
        <div className="plugin-provenance">
          <strong>{text.providerProvenance}</strong>
          {observation && <span>{text.providerScopes[observation.scope]}</span>}
          <span><bdi>ws://127.0.0.1:{evidence.port}/</bdi></span>
          <span>{text.providerObservedAt}: {evidence.observed_at === null ? text.providerUnknownTime :
            new Intl.DateTimeFormat(language === "korean" ? "ko-KR" : "en-US", { dateStyle: "medium", timeStyle: "short" }).format(new Date(evidence.observed_at * 1000))}</span>
          {evidence.partial && <span role="status">{text.providerPartial}</span>}
        </div>
        <div className="actions plugin-filters">
          {(["all", "different", "matching", "unknown", "not_installed"] as const).map(state => {
            const count = state === "all" ? entries.length : entries.filter(entry => versionEvidence(entry) === state).length;
            const label = state === "all" ? text.pluginAll : text.providerVersionFilters[state];
            return <button type="button" key={state} aria-pressed={versionFilter === state} onClick={() => { setVersionFilter(state); setPage(0); }}>{label} · {count}</button>;
          })}
        </div>
        <label htmlFor={searchId}>{text.pluginSearch}</label>
        <input id={searchId} type="search" value={query} onChange={event => { setQuery(event.currentTarget.value); setPage(0); }} />
        {visible.length === 0 ? <p role="status">{entries.length === 0 ? text.providerEmpty : text.pluginNoMatches}</p> : <>
          <ul className="plugin-results">
            {visible.slice(page * PAGE_SIZE, last).map(entry => <li key={entry.id}>
              <div className="plugin-row-heading"><strong><bdi>{entry.name}</bdi></strong><span>{entry.installed ? text.pluginInstalled : text.providerNotInstalled}</span></div>
              <p><bdi>{entry.id}</bdi></p>
              <dl>
                <div><dt>{text.pluginMarketplace}</dt><dd><bdi>{entry.marketplace}</bdi> · {observation?.scope === "local" ? text.providerMarketplaceLocal : text.providerMarketplaceRemote}</dd></div>
                <div><dt>{text.providerAvailability}</dt><dd>{entry.availability === null ? text.providerAvailabilityUnknown : text.providerAvailabilityStates[entry.availability]}</dd></div>
                {(entry.disabled_reason !== null || entry.availability === "disabled_by_admin") &&
                  <div><dt>{text.providerDisabledReason}</dt><dd>{entry.disabled_reason === null ? text.providerAvailabilityUnknown : text.providerDisabledReasons[entry.disabled_reason]}</dd></div>}
                <div><dt>{text.providerAdvertised}</dt><dd><bdi>{entry.advertised_version ?? text.pluginUnknownVersion}</bdi></dd></div>
                <div><dt>{text.providerLocal}</dt><dd><bdi>{entry.local_version ?? text.pluginUnknownVersion}</bdi></dd></div>
                <div><dt>{text.providerVersionComparison}</dt><dd>{text.providerVersionStates[versionEvidence(entry)]}</dd></div>
                <div><dt>{text.pluginSource}</dt><dd>{text.pluginSourceNames[entry.source]}</dd></div>
                <div><dt>{text.providerInstalledAt}</dt><dd>{entry.installed_at === null ? text.providerAvailabilityUnknown :
                  <time dateTime={new Date(entry.installed_at * 1000).toISOString()}>{new Intl.DateTimeFormat(language === "korean" ? "ko-KR" : "en-US", { dateStyle: "medium", timeStyle: "short" }).format(new Date(entry.installed_at * 1000))}</time>}</dd></div>
                <div><dt>{text.pluginInstallPolicy}</dt><dd>{text.pluginInstallPolicies[entry.install_policy]}</dd></div>
                <div><dt>{text.providerInstallPolicySource}</dt><dd>{entry.install_policy_source === null ? text.providerAvailabilityUnknown : text.providerInstallPolicySources[entry.install_policy_source]}</dd></div>
                <div><dt>{text.pluginAuthPolicy}</dt><dd>{text.pluginAuthPolicies[entry.auth_policy]}</dd></div>
              </dl>
              <span>{entry.enabled ? text.pluginEnabled : text.pluginDisabled}</span>
              {evidence.port === port ? <ActionRequirements entry={entry} text={text} /> : <p>{text.providerStale}</p>}
              <button type="button" disabled={!consent || unavailable || evidence.port !== port} aria-label={`${text.providerInspect}: ${entry.id}`} onClick={() => { setConsent(false); focusInspection.current = true; setInspectedPlugin(entry.id); readPluginDetail(port, entry.id); }}>{text.providerInspect}</button>
            </li>)}
          </ul>
          {visible.length > PAGE_SIZE && <div className="actions plugin-pagination">
            <button type="button" disabled={page === 0} onClick={() => setPage(page - 1)}>{text.pluginPrevious}</button>
            <span role="status">{text.pluginRange(page * PAGE_SIZE + 1, last, visible.length)}</span>
            <button type="button" disabled={last >= visible.length} onClick={() => setPage(page + 1)}>{text.pluginNext}</button>
          </div>}
        </>}
      </>}
    {inspectedPlugin && pluginDetail && !reading && <section className="provider-skills" aria-label={text.providerDetails} tabIndex={-1}
      ref={region => {
        if (region && focusInspection.current) {
          focusInspection.current = false;
          if (document.activeElement === document.body) region.focus();
        }
      }}>
      <div className="plugin-row-heading">
        <h3>{text.providerDetails}</h3>
        <button type="button" disabled={unavailable} onClick={() => { setInspectedPlugin(null); consentInput.current?.focus(); }}>{text.providerBackToConsent}</button>
      </div>
      <p><bdi>{inspectedPlugin}</bdi> · {observation && text.providerScopes[observation.scope]}</p>
      {pluginDetail.state === "unavailable" ? <p role="alert">{text.providerStages[pluginDetail.stage]}: {text.providerProblems[pluginDetail.problem.kind]}</p>
        : pluginDetail.port === port && <>
          {pluginDetail.partial && <p role="status">{text.providerDetailPartial}</p>}
          {pluginDetail.entries.length === 0 && <p role="status">{text.providerDetailMissing}</p>}
          {pluginDetail.entries.filter(entry => entry.plugin_id === inspectedPlugin).map(entry => <div className="plugin-detail-groups" key={entry.plugin_id}>
            <div><h4>{text.providerDetailSkills}</h4>
            {entry.skills.length === 0 ? <p>{text.providerDetailNone}</p> : <ul>{entry.skills.map((skill, index) => <li key={index}><bdi>{skill.name}</bdi> · {skill.enabled ? text.pluginEnabled : text.pluginDisabled}</li>)}</ul>}</div>
            <div><h4>{text.providerDetailMcp}</h4>
            {entry.mcp_servers.length === 0 ? <p>{text.providerDetailNone}</p> : <ul>{entry.mcp_servers.map((name, index) => <li key={index}><bdi>{name}</bdi></li>)}</ul>}</div>
            <div><h4>{observation?.scope === "local" ? text.providerDetailHooks : text.providerInstalledHooks}</h4>
            {observation?.scope !== "local" && entry.local_version && <p>{text.providerLocal}: <bdi>{entry.local_version}</bdi></p>}
            {entry.hook_events.length === 0 ? <p>{text.providerDetailNone}</p> : <ul>{entry.hook_events.map((name, index) => <li key={index}><bdi>{name}</bdi></li>)}</ul>}</div>
          </div>)}
        </>}
    </section>}
    {skills && !reading && <section className="provider-skills" aria-label={text.providerSkills}>
      <h3>{text.providerSkills}</h3>
      <div className="actions"><button type="button" disabled={unavailable} onClick={clearSkills}>{text.providerClearSkills}</button></div>
      {skills.state === "unavailable" ? <p role="alert">{text.providerStages[skills.stage]}: {text.providerProblems[skills.problem.kind]}</p> : <>
        <div className="plugin-provenance">
          <strong>{text.providerProvenance}</strong>
          <span><bdi>ws://127.0.0.1:{skills.port}/</bdi></span>
          <span>{text.providerObservedAt}: {skills.observed_at === null ? text.providerUnknownTime : new Intl.DateTimeFormat(language === "korean" ? "ko-KR" : "en-US", { dateStyle: "medium", timeStyle: "short" }).format(new Date(skills.observed_at * 1000))}</span>
          {skills.partial && <span role="status">{text.providerSkillsPartial}</span>}
        </div>
        <label htmlFor={skillSearchId}>{text.skillSearch}</label>
        <input id={skillSearchId} type="search" value={skillQuery} onChange={event => { setSkillQuery(event.currentTarget.value); setSkillPage(0); }} />
        {visibleSkills.length === 0 ? <p role="status">{skillEntries.length === 0 ? text.providerSkillsEmpty : text.skillNoMatch}</p> : <>
          {visibleSkills.length > PAGE_SIZE && <div className="actions plugin-pagination">
            <button type="button" disabled={skillPage === 0} onClick={() => setSkillPage(skillPage - 1)}>{text.providerSkillPrevious}</button>
            <span role="status">{text.providerSkillRange(skillPage * PAGE_SIZE + 1, skillLast, visibleSkills.length)}</span>
            <button type="button" disabled={skillLast >= visibleSkills.length} onClick={() => setSkillPage(skillPage + 1)}>{text.providerSkillNext}</button>
          </div>}
          <ul className="plugin-results">
            {visibleSkills.slice(skillPage * PAGE_SIZE, skillLast).map((entry, index) => <li key={skillPage * PAGE_SIZE + index}>
              <div className="plugin-row-heading"><strong><bdi>{entry.name}</bdi></strong><span>{entry.enabled ? text.pluginEnabled : text.pluginDisabled}</span></div>
              <dl>
                <div><dt>{text.providerSkillScope}</dt><dd>{text.providerSkillScopes[entry.scope]}</dd></div>
                <div><dt>{text.providerSkillPlugin}</dt><dd><bdi>{entry.plugin_id ?? text.providerSkillNoPlugin}</bdi></dd></div>
              </dl>
            </li>)}
          </ul>
        </>}
      </>}
    </section>}
    <SubagentObservation key={portText + "-subagents"} observation={subagents} text={text} language={language} port={port} validPort={validPort} unavailable={unavailable} reading={reading} read={readSubagents} clear={clearSubagents} />
    <WorkspaceCapacity key={JSON.stringify([portText, workspaceRoot])} observation={capacity} workspaceRoot={workspaceRoot}
      text={text} language={language} port={port} validPort={validPort} unavailable={unavailable} reading={reading}
      read={readCapacity} clear={clearCapacity} />
    {workspaceRoot && <ManagedConnections key={workspaceRoot} view={managed} text={text} busy={unavailable} send={manage} />}
    <McpDiagnostics key={JSON.stringify(["mcp", portText, workspaceRoot])} evidence={mcp} configuration={mcpConfig} workspaceRoot={workspaceRoot} text={text} language={language} port={port} validPort={validPort} unavailable={unavailable} reading={reading} read={readMcp} clear={clearMcp} readConfig={readMcpConfig} clearConfig={clearMcpConfig} />
  </section>;
}
