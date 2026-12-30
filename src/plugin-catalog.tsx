import { useId, useState, type ChangeEvent } from "react";
import type { Copy } from "./copy";
import type { PluginInventory } from "./host";

const MAX_IMPORT_BYTES = 1024 * 1024;
const PAGE_SIZE = 20;

export default function PluginCatalog({ inventory, text, language, unavailable, importDocument, clear }: {
  inventory: PluginInventory | null;
  text: Copy;
  language: "english" | "korean";
  unavailable: boolean;
  importDocument: (document: string) => Promise<void>;
  clear: () => Promise<void>;
}) {
  const fileId = useId();
  const searchId = useId();
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<"all" | "installed" | "available">("all");
  const [page, setPage] = useState(0);
  const [reading, setReading] = useState(false);
  const [fileProblem, setFileProblem] = useState<"too_large" | "read_failed">();
  const entries = inventory?.state === "ready" ? inventory.entries : [];
  const installed = entries.filter(entry => entry.installed).length;
  const visible = entries.filter(entry =>
    (filter === "all" || entry.installed === (filter === "installed"))
    && [entry.id, entry.name, entry.marketplace].some(value => value.toLocaleLowerCase().includes(query.trim().toLocaleLowerCase())));
  const last = Math.min((page + 1) * PAGE_SIZE, visible.length);
  const disabled = reading || unavailable;

  async function chooseFile(event: ChangeEvent<HTMLInputElement>) {
    const file = event.currentTarget.files?.[0];
    event.currentTarget.value = "";
    if (!file || disabled) return;
    setReading(true);
    setFileProblem(undefined);
    setPage(0);
    setQuery("");
    setFilter("all");
    try {
      if (file.size > MAX_IMPORT_BYTES) {
        await clear();
        setFileProblem("too_large");
      } else {
        const document = new TextDecoder("utf-8", { fatal: true }).decode(await file.arrayBuffer());
        await importDocument(document);
      }
    } catch {
      await clear();
      setFileProblem("read_failed");
    } finally {
      setReading(false);
    }
  }

  const date = inventory?.state === "ready" && inventory.imported_at !== null
    ? new Intl.DateTimeFormat(language === "korean" ? "ko-KR" : "en-US", { dateStyle: "medium", timeStyle: "short" }).format(new Date(inventory.imported_at * 1000))
    : text.pluginUnknownTime;

  return <section className="panel plugin-catalog" aria-label={text.pluginCatalog}>
    <h2>{text.pluginCatalog}</h2>
    <p>{text.pluginHelp}</p>
    <div className="plugin-import">
      <label htmlFor={fileId}>{text.pluginImport}</label>
      <input id={fileId} type="file" accept=".json,application/json" disabled={disabled} onChange={event => void chooseFile(event)} />
      {(inventory || fileProblem) && <button type="button" disabled={disabled} onClick={() => {
        setFileProblem(undefined);
        void clear();
      }}>{text.pluginClear}</button>}
    </div>
    {reading ? <p role="status">{text.pluginReading}</p>
      : fileProblem ? <p role="alert">{fileProblem === "too_large" ? text.pluginImportProblems.too_large : text.pluginReadFailed}</p>
      : !inventory ? <p role="status">{text.pluginNotImported}</p>
      : inventory.state === "invalid" ? <p role="alert">{text.pluginImportProblems[inventory.problem]}</p> : <>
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
        <label htmlFor={searchId}>{text.pluginSearch}</label>
        <input id={searchId} type="search" value={query} onChange={event => { setQuery(event.currentTarget.value); setPage(0); }} />
        {visible.length === 0 ? <p role="status">{entries.length === 0 ? text.pluginEmpty : text.pluginNoMatches}</p> : <>
          <ul className="plugin-results">
            {visible.slice(page * PAGE_SIZE, last).map(entry => <li key={entry.id}>
              <div className="plugin-row-heading">
                <strong><bdi>{entry.name}</bdi></strong>
                <span>{entry.installed ? text.pluginInstalled : text.pluginAvailable}</span>
              </div>
              <p><bdi>{entry.id}</bdi></p>
              <dl>
                <div><dt>{text.pluginMarketplace}</dt><dd><bdi>{entry.marketplace}</bdi></dd></div>
                <div><dt>{text.pluginVersion}</dt><dd><bdi>{entry.version ?? text.pluginUnknownVersion}</bdi></dd></div>
                <div><dt>{text.pluginSource}</dt><dd>{text.pluginSourceNames[entry.source]}</dd></div>
                <div><dt>{text.pluginInstallPolicy}</dt><dd>{text.pluginInstallPolicies[entry.install_policy]}</dd></div>
                <div><dt>{text.pluginAuthPolicy}</dt><dd>{text.pluginAuthPolicies[entry.auth_policy]}</dd></div>
              </dl>
              <span>{entry.enabled ? text.pluginEnabled : text.pluginDisabled}</span>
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
