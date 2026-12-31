import { useId, useState } from "react";
import type { Copy } from "./copy";
import type { SkillInventory } from "./host";

export default function SkillCatalog({ inventory, text, unavailable, scan, read }: {
  inventory: SkillInventory | null;
  text: Copy;
  unavailable: boolean;
  scan: () => void;
  read: (row: number) => void;
}) {
  const [search, setSearch] = useState("");
  const searchId = useId();
  const query = search.trim().toLocaleLowerCase();
  const entries = inventory?.entries.map((entry, row) => ({ entry, row })).filter(({ entry }) => [
    entry.directory, text.skillSourceNames[entry.source],
    ...(entry.state === "valid" ? [entry.metadata.name, entry.metadata.description] : []),
  ].some(value => value.toLocaleLowerCase().includes(query))) ?? [];
  const preview = inventory?.preview;
  const selected = preview && inventory?.entries[preview.row];

  return <section className="panel skill-catalog" aria-label={text.skillCatalog}>
    <div className="workspace-title">
      <h2>{text.skillCatalog}</h2>
      <button type="button" className="primary" aria-disabled={unavailable} onClick={() => { if (!unavailable) scan(); }}>
        {text.scanSkills}
      </button>
    </div>
    <p>{text.skillHelp}</p>
    {!inventory ? <p role="status">{text.skillNotScanned}</p> : <>
      <dl className="skill-sources">
        {inventory.sources.map(source => <div key={source.source}>
          <dt>{text.skillSourceNames[source.source]}</dt><dd>{text.skillSourceStates[source.state]}</dd>
        </div>)}
      </dl>
      {inventory.sources.some(source => source.state === "partial" || source.state === "unavailable")
        && <p role="status">{text.skillIncomplete}</p>}
      <div className="skill-layout">
        <div className="skill-results">
          <label htmlFor={searchId}>{text.skillSearch}</label>
          <input id={searchId} type="search" value={search} onChange={event => setSearch(event.currentTarget.value)} />
          {entries.length === 0 ? <p role="status">{inventory.entries.length ? text.skillNoMatch : text.skillEmpty}</p> :
            <ul>
              {entries.map(({ entry, row }) => <li key={row}>
                <strong><bdi>{entry.directory}</bdi></strong>
                <span className="skill-source">{text.skillSourceNames[entry.source]}</span>
                {entry.state === "valid" ? <>
                  <p><bdi>{entry.metadata.description}</bdi></p>
                  <span>{text.skillValid}</span>
                  <p>{text.skillCompatibility}: <bdi>{entry.metadata.compatibility ?? text.skillCompatibilityUnknown}</bdi></p>
                  <dl>
                    <div><dt>{text.skillModelInvocation}</dt><dd>{entry.metadata.invocation.model_invocable ? text.skillInvocationAllowed : text.skillInvocationBlocked}</dd></div>
                    <div><dt>{text.skillUserInvocation}</dt><dd>{entry.metadata.invocation.user_invocable ? text.skillInvocationAllowed : text.skillInvocationBlocked}</dd></div>
                  </dl>
                  <button type="button" aria-pressed={preview?.row === row} aria-disabled={unavailable}
                    onClick={() => { if (!unavailable) read(row); }}>
                    {text.skillInspect} <bdi>{entry.directory}</bdi>
                  </button>
                </> : <p>{text.skillProblems[entry.problem]}</p>}
              </li>)}
            </ul>}
        </div>
        {preview && selected && <section className="skill-preview" aria-label={text.skillInstructions}>
          <h2>{text.skillInstructions}</h2>
          <strong><bdi>{selected.directory}</bdi></strong>
          <p>{text.skillPreviewHelp}</p>
          {preview.body.state === "ready" ? <>
            {preview.body.truncated && <p role="status">{text.skillPreviewTruncated}</p>}
            <pre tabIndex={0}>{preview.body.text}</pre>
          </> : <p role="status">{preview.body.state === "changed" ? text.skillPreviewChanged : text.skillPreviewUnavailable}</p>}
        </section>}
      </div>
    </>}
  </section>;
}
