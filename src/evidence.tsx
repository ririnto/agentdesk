import { useState } from "react";
import type { Copy } from "./copy";
import type { DiffPreview, Snapshot } from "./host";

export function WorktreeEvidence({
  root, activeChanges, recentCommits, stagedDiff, stagedPathDiff, commitDiff,
  canReadDiff, readStagedDiff, readStagedPathDiff, readCommitDiff, changed, text,
}: {
  root: string;
  activeChanges: Snapshot["active_changes"];
  recentCommits: Snapshot["recent_commits"];
  stagedDiff: DiffPreview | null;
  stagedPathDiff: Snapshot["staged_path_diff"];
  commitDiff: Snapshot["commit_diff"];
  canReadDiff: boolean;
  readStagedDiff: () => void;
  readStagedPathDiff: (row: number) => void;
  readCommitDiff: (id: string) => void;
  changed: number;
  text: Copy;
}) {
  return <section className="panel worktree-evidence" aria-label={text.evidence}>
    <details className="changed-paths">
      <summary>{text.changedPaths}</summary>
      {activeChanges === null ? <p>{text.readChanges}</p>
        : activeChanges.length === 0 ? <p>{text.noChanges}</p>
        : <ChangedPathList key={root} changes={activeChanges} changed={changed} text={text}
          stagedPathDiff={stagedPathDiff} canReadDiff={canReadDiff} readStagedPathDiff={readStagedPathDiff} />}
    </details>
    <details className="staged-diff">
      <summary>{text.stagedDiff}</summary>
      <button type="button" aria-disabled={!canReadDiff} onClick={() => {
        if (canReadDiff) readStagedDiff();
      }}>{text.readStagedDiff}</button>
      <DiffOutput preview={stagedDiff} label={text.stagedDiff} unavailable={text.stagedDiffUnavailable}
        empty={text.stagedDiffEmpty} truncated={text.diffTruncated} />
    </details>
    <details className="recent-commits">
      <summary>{text.recentCommits}</summary>
      {activeChanges === null ? <p>{text.readCommits}</p>
        : recentCommits === null ? <p>{text.commitsUnavailable}</p>
        : recentCommits.length === 0 ? <p>{text.noCommits}</p>
        : <ol role="list">
          {recentCommits.map(commit => <li key={commit.id}>
            <div className="commit-details">
              <bdi>{commit.subject || text.emptySubject}</bdi>
              <span><time dateTime={commit.committed_at}>{commit.committed_at}</time> · <code>{commit.id}</code></span>
            </div>
            <button type="button" aria-disabled={!canReadDiff} aria-pressed={commitDiff?.id === commit.id}
              aria-label={`${text.readCommitDiff} ${commit.id}`} onClick={() => {
                if (canReadDiff) readCommitDiff(commit.id);
              }}>{text.readCommitDiff}</button>
            {commitDiff?.id === commit.id && <div className="row-patch">
              <DiffOutput preview={commitDiff.patch} label={`${text.commitDiff} ${commit.id}`}
                unavailable={text.commitDiffUnavailable} empty={text.commitDiffEmpty} truncated={text.diffTruncated} />
            </div>}
          </li>)}
        </ol>}
    </details>
  </section>;
}

function DiffOutput({ preview, label, unavailable, empty, truncated }: {
  preview: DiffPreview | null;
  label: string;
  unavailable: string;
  empty: string;
  truncated: string;
}) {
  return <>
    <div role="status">
      {preview?.state === "unavailable" && <p>{unavailable}</p>}
      {preview?.state === "ready" && (preview.truncated ? <p>{truncated}</p> : !preview.text && <p>{empty}</p>)}
    </div>
    {preview?.state === "ready" && preview.text &&
      <pre className="git-diff" tabIndex={0} aria-label={label}>{preview.text}</pre>}
  </>;
}

function ChangedPathList({ changes, changed, text, stagedPathDiff, canReadDiff, readStagedPathDiff }: {
  changes: NonNullable<Snapshot["active_changes"]>;
  changed: number;
  text: Copy;
  stagedPathDiff: Snapshot["staged_path_diff"];
  canReadDiff: boolean;
  readStagedPathDiff: (row: number) => void;
}) {
  const [query, setQuery] = useState("");
  const search = query.trim().toLowerCase();
  const matches = changes
    .map((change, row) => ({ change, row }))
    .filter(({ change }) => !search || change.path.toLowerCase().includes(search) ||
      change.previous_path?.toLowerCase().includes(search));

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
      {matches.map(({ change, row }) => <li key={row}>
        <div className="change-path">
          <code><bdi>{change.path}</bdi></code>
          {change.previous_path &&
            <span>{text.previousPath} <code><bdi>{change.previous_path}</bdi></code></span>}
        </div>
        <div className="change-actions">
          <div className="change-status">
            {change.conflicted ? <span>{text.conflicted}</span> : <>
              {change.index && <span>{text.staged} · {text.fileStatus[change.index]}</span>}
              {change.worktree === "untracked" ? <span>{text.fileStatus.untracked}</span>
                : change.worktree && <span>{text.unstaged} · {text.fileStatus[change.worktree]}</span>}
            </>}
          </div>
          {change.index && !change.conflicted &&
            <button type="button" aria-disabled={!canReadDiff} aria-pressed={stagedPathDiff?.row === row}
              aria-label={`${text.readStagedPathDiff} ${change.path}`} onClick={() => {
                if (canReadDiff) readStagedPathDiff(row);
              }}>{text.readStagedPathDiff}</button>}
        </div>
        {stagedPathDiff?.row === row && <div className="row-patch">
          <DiffOutput preview={stagedPathDiff.patch} label={`${text.stagedPathDiff} ${change.path}`}
            unavailable={text.stagedDiffUnavailable} empty={text.stagedPathDiffEmpty} truncated={text.diffTruncated} />
        </div>}
      </li>)}
    </ul>}
  </>;
}
