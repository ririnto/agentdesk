import { useId, useState } from "react";
import type { Copy } from "./copy";
import type { CodexCatalogEvidence } from "./host";

const PAGE_SIZE = 20;

export default function CodexCatalog({ evidence, text, language, unavailable, reading, read, clear }: {
  evidence: CodexCatalogEvidence | null;
  text: Copy;
  language: "english" | "korean";
  unavailable: boolean;
  reading: boolean;
  read: (port: number) => void;
  clear: () => void;
}) {
  const portId = useId();
  const searchId = useId();
  const [portText, setPortText] = useState("");
  const [consent, setConsent] = useState(false);
  const [query, setQuery] = useState("");
  const [page, setPage] = useState(0);
  const port = Number(portText);
  const validPort = /^[0-9]{1,5}$/.test(portText) && port > 0 && port <= 65535;
  const entries = evidence?.state === "ready" ? evidence.entries : [];
  const visible = entries.filter(entry => [entry.id, entry.name, entry.marketplace].some(value => value.toLocaleLowerCase().includes(query.trim().toLocaleLowerCase())));
  const last = Math.min((page + 1) * PAGE_SIZE, visible.length);
  return <section className="panel plugin-catalog" aria-label={text.providerHeading}>
    <h2>{text.providerHeading}</h2>
    <p>{text.providerHelp}</p>
    <label htmlFor={portId}>{text.providerPort}</label>
    <input id={portId} inputMode="numeric" maxLength={5} value={portText} disabled={unavailable}
      onChange={event => { setPortText(event.currentTarget.value); setConsent(false); }} />
    <p><bdi>ws://127.0.0.1:{validPort ? port : "…"}/</bdi></p>
    <label className="provider-consent"><input type="checkbox" checked={consent} disabled={!validPort || unavailable}
      onChange={event => setConsent(event.currentTarget.checked)} />{text.providerConsent}</label>
    <div className="actions">
      <button type="button" className="primary" disabled={!validPort || !consent || unavailable}
        onClick={() => { setConsent(false); setQuery(""); setPage(0); read(port); }}>{text.providerRead}</button>
      {evidence && <button type="button" disabled={unavailable} onClick={clear}>{text.providerClear}</button>}
    </div>
    {reading ? <p role="status">{text.providerReading}</p> : !evidence ? <p role="status">{text.providerNoObservation}</p>
      : evidence.state === "unavailable" ? <p role="alert">{text.providerStages[evidence.stage]}: {text.providerProblems[evidence.problem.kind]}</p>
      : <>
        <div className="plugin-provenance">
          <strong>{text.providerProvenance}</strong>
          <span><bdi>ws://127.0.0.1:{evidence.port}/</bdi></span>
          <span>{text.providerObservedAt}: {evidence.observed_at === null ? text.providerUnknownTime :
            new Intl.DateTimeFormat(language === "korean" ? "ko-KR" : "en-US", { dateStyle: "medium", timeStyle: "short" }).format(new Date(evidence.observed_at * 1000))}</span>
          {evidence.partial && <span role="status">{text.providerPartial}</span>}
        </div>
        <label htmlFor={searchId}>{text.pluginSearch}</label>
        <input id={searchId} type="search" value={query} onChange={event => { setQuery(event.currentTarget.value); setPage(0); }} />
        {visible.length === 0 ? <p role="status">{entries.length === 0 ? text.providerEmpty : text.pluginNoMatches}</p> : <>
          <ul className="plugin-results">
            {visible.slice(page * PAGE_SIZE, last).map(entry => <li key={entry.id}>
              <div className="plugin-row-heading"><strong><bdi>{entry.name}</bdi></strong><span>{entry.installed ? text.pluginInstalled : text.pluginAvailable}</span></div>
              <p><bdi>{entry.id}</bdi></p>
              <dl>
                <div><dt>{text.pluginMarketplace}</dt><dd><bdi>{entry.marketplace}</bdi></dd></div>
                <div><dt>{text.providerAdvertised}</dt><dd><bdi>{entry.advertised_version ?? text.pluginUnknownVersion}</bdi></dd></div>
                <div><dt>{text.providerLocal}</dt><dd><bdi>{entry.local_version ?? text.pluginUnknownVersion}</bdi></dd></div>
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
