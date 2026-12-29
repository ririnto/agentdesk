import type { Copy } from "./copy";
import type { Snapshot } from "./host";

export function WorktreeEvidence({ activeChanges, recentCommits, changed, text }: {
  activeChanges: Snapshot["active_changes"];
  recentCommits: Snapshot["recent_commits"];
  changed: number;
  text: Copy;
}) {
  return <section className="panel worktree-evidence" aria-label={text.evidence}>
    <details className="changed-paths">
      <summary>{text.changedPaths}</summary>
      {activeChanges === null ? <p>{text.readChanges}</p>
        : activeChanges.length === 0 ? <p>{text.noChanges}</p>
        : <>
          {activeChanges.length < changed &&
            <p>{text.shownChanges} {activeChanges.length} / {changed}</p>}
          <ul role="list">
            {activeChanges.map((change, index) => <li key={index}>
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
          </ul>
        </>}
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
