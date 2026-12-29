import { useState } from "react";
import type { Copy } from "./copy";
import type { Snapshot, StagedDiff } from "./host";

export function WorktreeEvidence({ root, activeChanges, recentCommits, stagedDiff, canReadDiff, readDiff, changed, text }: {
  root: string;
  activeChanges: Snapshot["active_changes"];
  recentCommits: Snapshot["recent_commits"];
  stagedDiff: StagedDiff | null;
  canReadDiff: boolean;
  readDiff: () => void;
  changed: number;
  text: Copy;
}) {
  return <section className="panel worktree-evidence" aria-label={text.evidence}>
    <details className="changed-paths">
      <summary>{text.changedPaths}</summary>
      {activeChanges === null ? <p>{text.readChanges}</p>
        : activeChanges.length === 0 ? <p>{text.noChanges}</p>
        : <ChangedPathList key={root} changes={activeChanges} changed={changed} text={text} />}
    </details>
    <details className="staged-diff">
      <summary>{text.stagedDiff}</summary>
      <button type="button" aria-disabled={!canReadDiff} onClick={() => {
        if (canReadDiff) readDiff();
      }}>{text.readStagedDiff}</button>
      <div role="status">
        {stagedDiff?.state === "unavailable" && <p>{text.stagedDiffUnavailable}</p>}
        {stagedDiff?.state === "ready" && (stagedDiff.truncated
          ? <p>{text.stagedDiffTruncated}</p>
          : !stagedDiff.text && <p>{text.stagedDiffEmpty}</p>)}
      </div>
      {stagedDiff?.state === "ready" && stagedDiff.text && <pre tabIndex={0} aria-label={text.stagedDiff}>
        {stagedDiff.text}
      </pre>}
    </details>
    <details className="recent-commits">
      <summary>{text.recentCommits}</summary>
      {activeChanges === null ? <p>{text.readCommits}</p>
        : recentCommits === null ? <p>{text.commitsUnavailable}</p>
        : recentCommits.length === 0 ? <p>{text.noCommits}</p>
        : <ol role="list">
          {recentCommits.map(commit => <li key={commit.id}>
            <bdi>{commit.subject || text.emptySubject}</bdi>
            <span><time dateTime={commit.committed_at}>{commit.committed_at}</time> · <code>{commit.id}</code></span>
          </li>)}
        </ol>}
    </details>
  </section>;
}

function ChangedPathList({ changes, changed, text }: {
  changes: NonNullable<Snapshot["active_changes"]>;
  changed: number;
  text: Copy;
}) {
  const [query, setQuery] = useState("");
  const search = query.trim().toLowerCase();
  const matches = search ? changes.filter(change =>
    change.path.toLowerCase().includes(search) || change.previous_path?.toLowerCase().includes(search)
  ) : changes;

  return <>
    <label className="change-filter">{text.filterChangedPaths}
      <input type="search" value={query} spellCheck={false} autoComplete="off"
        onChange={event => setQuery(event.currentTarget.value)} />
    </label>
    {changes.length < changed && <p>{text.shownChanges} {changes.length} / {changed}</p>}
    <div role="status">
      {search && <p>{matches.length > 0 ? `${text.matchingPaths} ${matches.length}` : text.noMatchingPaths}</p>}
    </div>
    {matches.length > 0 && <ul role="list">
      {matches.map((change, index) => <li key={index}>
        <div className="change-path">
          <code><bdi>{change.path}</bdi></code>
          {change.previous_path &&
            <span>{text.previousPath} <code><bdi>{change.previous_path}</bdi></code></span>}
        </div>
        <div className="change-status">
          {change.conflicted ? <span>{text.conflicted}</span> : <>
            {change.index && <span>{text.staged} · {text.fileStatus[change.index]}</span>}
            {change.worktree === "untracked" ? <span>{text.fileStatus.untracked}</span>
              : change.worktree && <span>{text.unstaged} · {text.fileStatus[change.worktree]}</span>}
          </>}
        </div>
      </li>)}
    </ul>}
  </>;
}
