import { useState } from "react";
import type { Copy } from "./copy";
import type { DiffPreview, Snapshot, WorktreeActivity } from "./host";

export function WorktreeEvidence({
  root, activeChanges, checkout, pullIdentity, queueHistory, readPullIdentity, clearPullIdentity, activity, locale, recentCommits, stagedDiff, stagedPathDiff, commitDiff,
  canReadDiff, readStagedDiff, readStagedPathDiff, readCommitDiff, changed, text,
}: {
  root: string;
  activeChanges: Snapshot["active_changes"];
  checkout: Snapshot["active_checkout"];
  pullIdentity: Snapshot["pull_identity"];
  queueHistory: Snapshot["queue_history"];
  readPullIdentity: (repository: string, number: string) => void;
  clearPullIdentity: () => void;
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
    <div className="evidence-heading">
      <h2>{text.evidence}</h2>
      <a href="#request-draft">{text.editDraft}</a>
    </div>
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
    <PullIdentity key={root} observation={pullIdentity} history={queueHistory} checkout={checkout} enabled={canReadDiff}
      read={readPullIdentity} clear={clearPullIdentity} text={text} />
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

function IntegrationStatus({ pull, history, text }: {
  pull: Extract<NonNullable<Snapshot["pull_identity"]>, { state: "ready" }>;
  history: Snapshot["queue_history"];
  text: Copy;
}) {
  const checks = pull.checks.state === "reported" && !pull.checks.partial ? pull.checks.checks : null;
  const gaps: string[] = [];
  if (!pull.open) gaps.push(text.pullClosed);
  if (pull.rules.state !== "reported") gaps.push(text.blockPolicy);
  if (!checks) gaps.push(text.blockChecks);
  if (checks && pull.rules.state === "reported") {
    for (const required of pull.rules.checks) {
      const matches = checks.filter(check => check.name === required.context);
      if (!matches.length) gaps.push(`${text.missingCheck}: ${required.context}`);
      else if (matches.length > 1) gaps.push(`${text.ambiguousCheck}: ${required.context}`);
      else if (required.app_id && matches[0].app_id !== required.app_id) gaps.push(`${text.wrongReporter}: ${required.context}`);
      else if (matches[0].conclusion !== "success") gaps.push(`${matches[0].conclusion ? text.headCheckConclusion[matches[0].conclusion] : text.headCheckStatus[matches[0].status]}: ${required.context}`);
    }
  }
  const skipped = checks?.filter(check => check.conclusion === "skipped").map(check => check.name) ?? [];
  return <section className="queue-evidence" aria-label={text.integrationBlocked}>
    <h3>{text.integrationBlocked}</h3>
    {gaps.length > 0 && <ul>{gaps.map(gap => <li key={gap}><bdi>{gap}</bdi></li>)}</ul>}
    {skipped.length > 0 && <p>{text.headCheckConclusion.skipped}: <bdi>{skipped.join(", ")}</bdi></p>}
    <p>{text.noAtomicMerge}</p>
    {history && <details>
      <summary>{text.queueHistory}</summary>
      <p>{text.queueObserved}: {text.queueStates[history.observed]}</p>
      <p>{text.queueSimulation}: {text.queueStates[history.simulation]}</p>
      <p>{text.historyNote}</p>
    </details>}
  </section>;
}

function PullIdentity({ observation, history, checkout, enabled, read, clear, text }: {
  observation: Snapshot["pull_identity"];
  history: Snapshot["queue_history"];
  checkout: Snapshot["active_checkout"];
  enabled: boolean;
  read: (repository: string, number: string) => void;
  clear: () => void;
  text: Copy;
}) {
  const [repository, setRepository] = useState("");
  const [number, setNumber] = useState("");
  return <details className="pull-identity">
    <summary>{text.pullIdentity}</summary>
    <p>{text.pullScope}</p>
    <form className="pull-identity-form" onSubmit={event => {
      event.preventDefault();
      if (enabled) read(repository.trim(), number.trim());
    }}>
      <label>{text.pullRepository}<input required value={repository} maxLength={201} disabled={!enabled}
        spellCheck={false} autoComplete="off" onChange={event => setRepository(event.currentTarget.value)} /></label>
      <label>{text.pullNumber}<input required inputMode="numeric" pattern="[0-9]+" value={number}
        maxLength={20} disabled={!enabled} onChange={event => setNumber(event.currentTarget.value)} /></label>
      <div className="actions">
        <button type="submit" className="primary" aria-disabled={!enabled}>{text.pullRead}</button>
        {observation && <button type="button" aria-disabled={!enabled} onClick={() => { if (enabled) clear(); }}>{text.pullClear}</button>}
      </div>
    </form>
    {observation?.state === "unavailable" && <p role="alert">{text.pullProblems[observation.problem]}</p>}
    {observation?.state === "ready" && <div role="status">
      <p><strong><bdi>{observation.repository} #{observation.number}</bdi></strong> · {observation.open ? text.pullOpen : text.pullClosed}</p>
      <IntegrationStatus pull={observation} history={history} text={text} />
      <dl className="checkout-ids">
        <dt>{text.pullAccount}</dt><dd><bdi>{observation.account}</bdi></dd>
        <dt>{text.pullHead}</dt><dd><code>{observation.head}</code></dd>
        <dt>{text.pullBase}</dt><dd><code>{observation.base}</code></dd>
        <dt>{text.pullTree}</dt><dd><code>{observation.head_tree}</code></dd>
      </dl>
      <p>{!checkout ? text.pullNoCheckout : checkout.commit === observation.head && checkout.tree === observation.head_tree ? text.pullMatch : text.pullMismatch}</p>
      <section aria-label={text.rulesHeading}>
        <h3>{text.rulesHeading} · <bdi>{observation.base_branch}</bdi></h3>
        {observation.rules.state !== "reported" ? <p>{observation.rules.state === "incomplete" ? text.rulesIncomplete : text.rulesUnavailable}</p>
          : <>
          <p>{text.requiredApprovals}: {observation.rules.approvals}</p>
          <ul className="head-checks">
            {observation.rules.code_owners && <li>{text.codeOwners}</li>}
            {observation.rules.last_push && <li>{text.lastPush}</li>}
            {observation.rules.dismiss_stale && <li>{text.dismissStale}</li>}
            {observation.rules.resolve_threads && <li>{text.resolveThreads}</li>}
            {observation.rules.workflows.map((workflow, index) => <li key={index}>
              <strong><bdi>{workflow.path}</bdi></strong>
              <span>{text.workflowRepo}: {workflow.repository_id}</span>
              {workflow.ref && <bdi>{workflow.ref}</bdi>}
              {workflow.sha && <code>{workflow.sha}</code>}
            </li>)}
            {observation.rules.checks.map(check => <li key={`${check.context}:${check.app_id}:${check.strict}`}>
              <strong><bdi>{check.context}</bdi></strong>
              {check.app_id && <span>{text.rulesApp}: {check.app_id}</span>}
              {check.strict && <span>{text.rulesStrict}</span>}
            </li>)}
          </ul>
          {!observation.rules.workflows.length && !observation.rules.checks.length && <p>{text.rulesEmpty}</p>}
          </>}
      </section>
      <section aria-label={text.headChecks}>
        <h3>{text.headChecks}</h3>
        {observation.checks.state === "unavailable" ? <p>{text.headChecksUnavailable}</p>
          : <>
            {observation.checks.partial && <p>{text.headChecksPartial}</p>}
            {observation.checks.checks.length === 0 ? <p>{text.headChecksEmpty}</p> : <ul className="head-checks">
              {observation.checks.checks.map(check => <li key={check.id}>
                <strong><bdi>{check.name}</bdi></strong>
                <span>{check.app_id === null ? text.headCheckUnknownApp : `${text.headCheckApp}: ${check.app_id}`}</span>
                <span>{text.headCheckStatus[check.status]}{check.conclusion !== null && <> · {text.headCheckConclusion[check.conclusion]}</>}</span>
              </li>)}
            </ul>}
          </>}
      </section>
    </div>}
  </details>;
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
