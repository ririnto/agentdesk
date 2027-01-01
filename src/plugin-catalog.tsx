import { useEffect, useId, useRef, useState, type ChangeEvent } from "react";
import type { Copy } from "./copy";
import type { PluginFolderInput, PluginImportFormat, PluginInventory, PluginPackage } from "./host";

const PAGE_SIZE = 20;

export default function PluginCatalog({ inventory, text, language, unavailable, reading, inspect, importFile, clear }: {
  inventory: PluginInventory | null;
  text: Copy;
  language: "english" | "korean";
  unavailable: boolean;
  reading: boolean;
  inspect: (input: PluginFolderInput) => void;
  importFile: (file: File, format: PluginImportFormat) => void;
  clear: () => void;
}) {
  const fileInput = useRef<HTMLInputElement>(null);
  const chooseButton = useRef<HTMLButtonElement>(null);
  const chooseClaudeButton = useRef<HTMLButtonElement>(null);
  const folder = useRef<HTMLInputElement>(null);
  const [native, setNative] = useState<PluginImportFormat | "auto">("auto");
  const focusAfterRead = useRef<HTMLElement | null>(null);
  const format = useRef<PluginImportFormat>("codex");
  const wasReading = useRef(false);
  const searchId = useId();
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<"all" | "installed" | "available">("all");
  const [page, setPage] = useState(0);
  const entries = inventory && "entries" in inventory ? inventory.entries
    : inventory?.state === "declared" ? [{ manifest: inventory.manifest }] : [];
  const installed = entries.filter(entry => "installed" in entry && entry.installed).length;
  const search = query.trim().toLocaleLowerCase();
  const visible = entries.filter(entry => "manifest" in entry
    ? entry.manifest.name.toLocaleLowerCase().includes(search)
    : "policy" in entry || "install_guide" in entry ? entry.name.toLocaleLowerCase().includes(search)
    : (filter === "all" || !("installed" in entry) || entry.installed === (filter === "installed")) && entry.id.toLocaleLowerCase().includes(search));
  const last = Math.min((page + 1) * PAGE_SIZE, visible.length);
  const disabled = reading || unavailable;

  useEffect(() => {
    if (wasReading.current && !reading) focusAfterRead.current?.focus();
    wasReading.current = reading;
  }, [reading]);

  function beginInspection(control: HTMLElement | null) {
    setPage(0);
    setQuery("");
    setFilter("all");
    focusAfterRead.current = control;
  }

  function chooseFile(event: ChangeEvent<HTMLInputElement>) {
    const file = event.currentTarget.files?.[0];
    event.currentTarget.value = "";
    if (!file || disabled) return;
    beginInspection((format.current === "codex" ? chooseButton : chooseClaudeButton).current);
    importFile(file, format.current);
  }

  function selectFormat(selected: PluginImportFormat) {
    format.current = selected;
    fileInput.current?.click();
  }

  const date = inventory?.state === "ready" && inventory.imported_at !== null
    ? new Intl.DateTimeFormat(language === "korean" ? "ko-KR" : "en-US", { dateStyle: "medium", timeStyle: "short" }).format(new Date(inventory.imported_at * 1000))
    : text.pluginUnknownTime;

  return <section className="panel plugin-catalog" aria-label={text.pluginCatalog}>
    <h2>{text.pluginCatalog}</h2>
    <p>{text.pluginHelp}</p>
    <form className="plugin-import" onSubmit={event => {
      event.preventDefault();
      if (!folder.current || disabled) return;
      beginInspection(folder.current);
      const root = folder.current.value;
      const shared = (event.nativeEvent as SubmitEvent).submitter?.getAttribute("value") === "shared";
      inspect(shared ? {state:"marketplace_directory", root} : {state:"directory", root, native: native === "auto" ? null : native});
      folder.current.value = "";
    }}>
      <input ref={folder} required autoComplete="off" spellCheck={false} aria-label={text.pluginFolder} placeholder={text.pluginFolder} disabled={disabled} />
      <label>{text.pluginNative}
        <select disabled={disabled} value={native} onChange={event => setNative(event.currentTarget.value as typeof native)}>
          <option value="auto">{text.accelerationAuto}</option>
          <option value="codex">Codex</option>
          <option value="claude">Claude</option>
        </select>
      </label>
      <button type="submit" className="primary" disabled={disabled}>{text.pluginInspect}</button>
      <button type="submit" value="shared" disabled={disabled}>{text.sharedInspect}</button>
    </form>
    <div className="plugin-import">
      <input ref={fileInput} type="file" hidden aria-label={text.pluginImport} accept=".json,application/json" disabled={disabled} onChange={chooseFile} />
      <button ref={chooseButton} type="button" disabled={disabled} onClick={() => selectFormat("codex")}>
        {text.pluginImport}
      </button>
      <button ref={chooseClaudeButton} type="button" disabled={disabled} onClick={() => selectFormat("claude")}>{text.pluginClaudeImport}</button>
      {inventory && <button type="button" disabled={disabled} onClick={clear}>{text.pluginClear}</button>}
    </div>
    {reading ? <p role="status">{text.pluginReading}</p>
      : !inventory ? <p role="status">{text.pluginNotImported}</p>
      : inventory.state === "portable" || inventory.state === "codex" ? <PackageDetails item={inventory} text={text} />
      : inventory.state === "invalid" ? <p role="alert">{text.pluginImportProblems[inventory.problem]}</p> : <>
        {inventory.state === "ready" ? <>
          <div className="plugin-provenance">
            <strong>{text.pluginProvenance}</strong>
            <span>{text.pluginImportedAt}: {date}</span>
            <span>{text.pluginSourceTime}</span>
          </div>
          <div className="actions plugin-filters">
            {(["all", "installed", "available"] as const).map(item => {
              const label = item === "all" ? text.pluginAll : item === "installed" ? text.pluginInstalled : text.pluginAvailable;
              const count = item === "all" ? entries.length : item === "installed" ? installed : entries.length - installed;
              return <button key={item} type="button" aria-pressed={filter === item} onClick={() => { setFilter(item); setPage(0); }}>
                {label} · {count}
              </button>;
            })}
          </div>
        </> : inventory.state === "shared_marketplace" ? <div className="plugin-provenance">
          <strong>{text.sharedMarket} · <bdi>{inventory.name}</bdi></strong>
          <span>{text.sharedHelp}</span>
        </div> : inventory.state === "claude_installed" ? <div className="plugin-provenance">
          <strong>{text.claudeInstalled} · {inventory.entries.length}</strong>
          <span>{text.claudeScopeNote}</span>
        </div> : <div className="plugin-provenance">
          <strong>{inventory.state === "declared" ? text.pluginClaudeProvenance : <>
            {inventory.state === "marketplace" ? text.pluginMarketProvenance : text.pluginCodexMarket} · <bdi>{inventory.name}</bdi>
          </>}</strong>
          <span>{inventory.state === "codex_marketplace" ? text.pluginCodexMarketHelp : text.pluginClaudeHelp}</span>
        </div>}
        {inventory.state !== "declared" && <>
          <label htmlFor={searchId}>{text.pluginSearch}</label>
          <input id={searchId} type="search" value={query} onChange={event => { setQuery(event.currentTarget.value); setPage(0); }} />
        </>}
        {visible.length === 0 ? <p role="status">{entries.length === 0 ? text.pluginEmpty : text.pluginNoMatches}</p> : <>
          <ul className="plugin-results">
            {visible.slice(page * PAGE_SIZE, last).map(entry => "install_guide" in entry ? <li key={entry.name}>
              <PackageDetails item={{state:"portable", ...entry}} text={text} />
              {entry.install_guide && inventory.state === "shared_marketplace" ? <details className="install-guide">
                <summary>{text.sharedInstall}</summary>
                <p>{text.sharedTrust}</p>
                <strong>Codex</strong>
                <code>codex plugin marketplace add ./</code>
                <code>codex plugin add {entry.name}@{inventory.name}</code>
                <strong>Claude Code</strong>
                <code>claude plugin marketplace add ./</code>
                <code>claude plugin install {entry.name}@{inventory.name}</code>
              </details> : <p>{text.sharedUnverified}</p>}
            </li> : "manifest" in entry ? <li key={entry.manifest.name}>
              <div className="plugin-row-heading"><strong><bdi>{entry.manifest.name}</bdi></strong><span>{text.pluginInstallationUnknown}</span></div>
              <dl>
                {"source" in entry && <div><dt>{text.pluginSource}</dt><dd>{text.pluginSourceNames[entry.source]}</dd></div>}
                <div><dt>{text.pluginVersion}</dt><dd><bdi>{entry.manifest.version ?? text.pluginUnknownVersion}</bdi></dd></div>
                {(["skills", "commands", "agents", "hooks", "mcp_servers"] as const).map(key => <div key={key}><dt>{text.pluginComponentNames[key]}</dt><dd>{entry.manifest[key]}</dd></div>)}
              </dl>
            </li> : "scope" in entry ? <li key={`${entry.id}:${entry.scope}:${entry.project}`}>
              <div className="plugin-row-heading">
                <strong><bdi>{entry.id}</bdi></strong>
                <span>{text.claudeScopes[entry.scope]} {entry.project}</span>
              </div>
              <dl>
                <div><dt>{text.pluginVersion}</dt><dd><bdi>{entry.version}</bdi></dd></div>
                <div><dt>Claude</dt><dd>{entry.enabled ? text.pluginEnabled : text.pluginDisabled}</dd></div>
                {entry.project_enabled !== null && <div><dt>{text.claudeProjectFlag}</dt><dd>{entry.project_enabled ? text.pluginEnabled : text.pluginDisabled}</dd></div>}
              </dl>
            </li> : <li key={"id" in entry ? entry.id : entry.name}>
              <div className="plugin-row-heading">
                <strong><bdi>{entry.name}</bdi></strong>
                <span>{"policy" in entry ? text.pluginInstallationUnknown : entry.installed ? text.pluginInstalled : text.pluginAvailable}</span>
              </div>
              {"id" in entry && <p><bdi>{entry.id}</bdi></p>}
              <dl>
                {"marketplace" in entry && <div><dt>{text.pluginMarketplace}</dt><dd><bdi>{entry.marketplace}</bdi></dd></div>}
                <div><dt>{text.pluginVersion}</dt><dd><bdi>{entry.version ?? text.pluginUnknownVersion}</bdi></dd></div>
                <div><dt>{text.pluginSource}</dt><dd>{text.pluginSourceNames[entry.source]}</dd></div>
                <Policies text={text} policy={"policy" in entry ? entry.policy : {installation: entry.install_policy, authentication: entry.auth_policy}} />
              </dl>
              {"enabled" in entry && <span>{entry.enabled ? text.pluginEnabled : text.pluginDisabled}</span>}
            </li>)}
          </ul>
          {visible.length > PAGE_SIZE && <div className="actions plugin-pagination">
            <button type="button" disabled={page === 0} onClick={() => setPage(page - 1)}>{text.pluginPrevious}</button>
            <span role="status">{text.pluginRange(page * PAGE_SIZE + 1, last, visible.length)}</span>
            <button type="button" disabled={last >= visible.length} onClick={() => setPage(page + 1)}>{text.pluginNext}</button>
          </div>}
        </>}
      </>}
  </section>;
}

function PackageDetails({ item, text }: { item: PluginPackage; text: Copy }) {
  const overlay = item.state === "portable" ? item.overlay : null;
  const features = item.state === "codex" ? item.features : overlay && "features" in overlay ? overlay.features : [];
  return <div className="plugin-provenance" role="status">
    <div className="plugin-row-heading">
      <strong><bdi>{item.name}</bdi> · {item.state === "portable" ? `Agent Plugins ${item.schema}` : "Codex"}</strong>
      <span>{text.pluginInstallationUnknown}</span>
    </div>
    {item.version && <span>{text.pluginVersion}: <bdi>{item.version}</bdi></span>}
    {item.state === "portable" && <>
      <dl className="subagent-summary">
        {(["skills", "mcp", "hooks"] as const).map(key => {
          const count = item[key];
          return <div key={key}><dt>{text.packageFeatures[key]}</dt><dd>{count ? count.declared : text.packageUnavailable}
            {count && count.skipped > 0 && <span> · {text.packageSkipped}: {count.skipped}</span>}
          </dd></div>;
        })}
      </dl>
      {item.ignored_fields > 0 && <span>{text.packageIgnored}: {item.ignored_fields}</span>}
    </>}
    {overlay && <strong>{text.packageOverlay[overlay.source]}</strong>}
    {features.length > 0 && <span>{features.map(key => text.packageFeatures[key]).join(" · ")}</span>}
    <p>{text.packageHelp}</p>
  </div>;
}

function Policies({ policy, text }: { policy: Extract<PluginInventory, { state: "codex_marketplace" }>["entries"][number]["policy"]; text: Copy }) {
  return <>
    <div><dt>{text.pluginInstallPolicy}</dt><dd>{policy.installation ? text.pluginInstallPolicies[policy.installation] : text.pluginUnknownVersion}</dd></div>
    <div><dt>{text.pluginAuthPolicy}</dt><dd>{policy.authentication ? text.pluginAuthPolicies[policy.authentication] : text.pluginUnknownVersion}</dd></div>
  </>;
}
