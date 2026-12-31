import { useState } from "react";
import type { Copy } from "./copy";
import type { DiffPreview, Snapshot, WorktreeActivity } from "./host";

export function WorktreeEvidence({
  root, activeChanges, checkout, activity, locale, recentCommits, stagedDiff, stagedPathDiff, commitDiff,
  canReadDiff, readStagedDiff, readStagedPathDiff, readCommitDiff, changed, text,
}: {
  root: string;
  activeChanges: Snapshot["active_changes"];
  checkout: Snapshot["active_checkout"];
  activity: WorktreeActivity[];
  locale: string;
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
    <details className="checkout-identity">
      <summary>{text.checkoutIdentity}</summary>
      {activeChanges === null ? <p>{text.checkoutNotChecked}</p>
        : checkout === null ? <p>{text.checkoutUnavailable}</p> : <>
          <dl className="checkout-ids">
            <dt>{text.checkoutCommit}</dt><dd><code>{checkout.commit}</code></dd>
            <dt>{text.checkoutTree}</dt><dd><code>{checkout.tree}</code></dd>
          </dl>
          <p>{text.checkoutScope}</p>
        </>}
    </details>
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
      <summary>{text.activity}</summary>
      <ActivityTimeline key={root} activity={activity} commits={recentCommits} gitLoaded={activeChanges !== null}
        locale={locale} text={text} commitDiff={commitDiff} canReadDiff={canReadDiff} readCommitDiff={readCommitDiff} />
    </details>
  </section>;
}

type ActivitySource = keyof Copy["activitySources"];
type Commit = NonNullable<Snapshot["recent_commits"]>[number];
type TimelineEntry =
  | { source: "workspace"; timestamp: number; key: string; event: WorktreeActivity }
  | { source: "git"; timestamp: number; key: string; commit: Commit };

function ActivityTimeline({ activity, commits, gitLoaded, locale, text, commitDiff, canReadDiff, readCommitDiff }: {
  activity: WorktreeActivity[];
  commits: Snapshot["recent_commits"];
  gitLoaded: boolean;
  locale: string;
  text: Copy;
  commitDiff: Snapshot["commit_diff"];
  canReadDiff: boolean;
  readCommitDiff: (id: string) => void;
}) {
  const [filter, setFilter] = useState<ActivitySource>("all");
  const showGit = filter !== "workspace";
  const showWorkspace = filter !== "git";
  const entries: TimelineEntry[] = [];
  if (showWorkspace) {
    for (let index = activity.length - 1; index >= 0; index--) {
      const event = activity[index];
      entries.push({ source: "workspace", key: `workspace-${index}`, timestamp: event.at * 1000, event });
    }
  }
  if (showGit) {
    for (const commit of commits ?? []) {
      entries.push({ source: "git", key: `git-${commit.id}`, timestamp: Date.parse(commit.committed_at), commit });
    }
  }
  const day = new Intl.DateTimeFormat(locale, { dateStyle: "long" });
  const time = new Intl.DateTimeFormat(locale, { timeStyle: "short" });
  const groups = new Map<string, TimelineEntry[]>();
  entries.sort((left, right) =>
    (Number.isFinite(right.timestamp) ? right.timestamp : -Infinity) -
    (Number.isFinite(left.timestamp) ? left.timestamp : -Infinity));
  for (const entry of entries) {
    const date = new Date(entry.timestamp);
    const label = Number.isFinite(date.getTime()) ? day.format(date) : text.unknownActivityDate;
    const group = groups.get(label);
    if (group) group.push(entry);
    else groups.set(label, [entry]);
  }

  return <>
    <div className="activity-filters" role="group" aria-label={text.activityFilter}>
      {(["all", "git", "workspace"] as const).map(source =>
        <button type="button" key={source} aria-pressed={filter === source}
          onClick={() => setFilter(source)}>{text.activitySources[source]}</button>)}
    </div>
    {showGit && (gitLoaded
      ? commits === null ? <p>{text.commitsUnavailable}</p> : commits.length === 0 && <p>{text.noCommits}</p>
      : <p>{text.readCommits}</p>)}
    {filter === "workspace" && activity.length === 0 && <p>{text.noWorkspaceActivity}</p>}
    {[...groups].map(([label, items]) => <section className="activity-day" key={label}>
      <h3>{label}</h3>
      <ol role="list">
        {items.map(entry => {
          const date = new Date(entry.timestamp);
          const timestamp = Number.isFinite(date.getTime())
            ? <time dateTime={date.toISOString()}>{time.format(date)}</time>
            : null;
          return <li key={entry.key} data-activity={entry.source}>
            <div className="commit-details">
              <bdi>{entry.source === "git" ? entry.commit.subject || text.emptySubject : text.activityKinds[entry.event.kind]}</bdi>
              <span>{text.activitySources[entry.source]}{timestamp && <> · {timestamp}</>}
                {entry.source === "git" && <> · <code>{entry.commit.id}</code></>}</span>
            </div>
            {entry.source === "git" && <>
              <button type="button" aria-disabled={!canReadDiff} aria-pressed={commitDiff?.id === entry.commit.id}
                aria-label={`${text.readCommitDiff} ${entry.commit.id}`} onClick={() => {
                  if (canReadDiff) readCommitDiff(entry.commit.id);
                }}>{text.readCommitDiff}</button>
              {commitDiff?.id === entry.commit.id && <div className="row-patch">
                <DiffOutput preview={commitDiff.patch} label={`${text.commitDiff} ${entry.commit.id}`}
                  unavailable={text.commitDiffUnavailable} empty={text.commitDiffEmpty} truncated={text.diffTruncated} />
              </div>}
            </>}
          </li>;
        })}
      </ol>
    </section>)}
  </>;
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
