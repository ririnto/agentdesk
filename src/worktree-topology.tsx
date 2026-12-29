import { lazy, Suspense, useMemo, useState } from "react";
import type { Copy } from "./copy";
import type { Workspace } from "./host";
import type { Connection } from "./topology";

const Topology = lazy(() => import("./topology"));
const MAX_VISIBLE = 8;

function linked(left: Workspace, right: Workspace) {
  const leftObserved = left.repository_observation;
  const rightObserved = right.repository_observation;
  const leftListsRight = left.linked_worktrees.some(item => item.root === right.root);
  const rightListsLeft = right.linked_worktrees.some(item => item.root === left.root);
  if (!leftObserved || !rightObserved) return leftListsRight && rightListsLeft;
  if (leftObserved.common_directory !== rightObserved.common_directory) return false;

  // The newer Git listing takes precedence over an older cached relationship.
  if (leftObserved.sequence > rightObserved.sequence) return leftListsRight;
  if (rightObserved.sequence > leftObserved.sequence) return rightListsLeft;
  return leftListsRight && rightListsLeft;
}

export function WorktreeTopology({ active, workspaces, choose, unavailable, text }: {
  active: Workspace;
  workspaces: Workspace[];
  choose: (root: string) => void;
  unavailable: boolean;
  text: Copy;
}) {
  const [repositoryOnly, setRepositoryOnly] = useState(false);
  const { nodes, connections, hidden } = useMemo(() => {
    const related = workspaces.filter(item => item.root === active.root || linked(item, active));
    const candidates = repositoryOnly ? related : workspaces;
    const visible = candidates.length > MAX_VISIBLE
      ? [
        active,
        ...related.filter(item => item.root !== active.root),
        ...candidates.filter(item => !related.includes(item)),
      ].slice(0, MAX_VISIBLE)
      : candidates;
    const groups: Workspace[][] = [];
    for (const item of visible) {
      const group = groups.find(members => members.some(member => linked(member, item)));
      if (group) group.push(item);
      else groups.push([item]);
    }
    const arranged = groups.flat();
    const nodes = arranged.map(item => ({
      id: item.root, label: item.name, detail: item.branch ?? text.detached, title: item.root,
    }));
    const connections: Connection[] = [];
    arranged.forEach((item, from) => {
      arranged.slice(from + 1).forEach((other, index) => {
        if (linked(item, other)) connections.push([from, from + index + 1]);
      });
    });
    return { nodes, connections, hidden: candidates.length > visible.length };
  }, [active, repositoryOnly, text.detached, workspaces]);

  return <div className="topology-view">
    <div className="topology-toolbar">
      <button type="button" aria-pressed={repositoryOnly}
        onClick={() => setRepositoryOnly(value => !value)}>
        {text.graphRepositoryOnly}
      </button>
      {connections.length > 0 && <span className="topology-note">{text.graphConnections}</span>}
    </div>
    <Suspense fallback={null}>
      <Topology nodes={nodes} connections={connections} active={active.root} choose={choose}
        unavailable={unavailable} label={text.graphWorktrees} fallback={text.graphUnavailable} />
    </Suspense>
    {hidden && <p className="topology-note">{text.graphHidden}</p>}
  </div>;
}
