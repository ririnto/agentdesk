import { lazy, Suspense, useEffect, useMemo, useState } from "react";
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

export function WorktreeTopology({ active, workspaces, choose, unavailable, text, selectionRevision }: {
  active: Workspace;
  workspaces: Workspace[];
  choose: (root: string) => void;
  unavailable: boolean;
  text: Copy;
  selectionRevision: number;
}) {
  const [repositoryOnly, setRepositoryOnly] = useState(false);
  const [navigation, setNavigation] = useState<{ root: string; page: number }>();
  useEffect(() => setNavigation(undefined), [active.root, selectionRevision]);
  const { nodes, connections, page, total, first, last } = useMemo(() => {
    const related = workspaces.filter(item => item.root === active.root || linked(item, active));
    const candidates = repositoryOnly ? related : workspaces;
    const currentPage = Math.floor(candidates.findIndex(item => item.root === active.root) / MAX_VISIBLE);
    const page = Math.max(0, Math.min(
      navigation?.root === active.root ? navigation.page : currentPage,
      Math.ceil(candidates.length / MAX_VISIBLE) - 1,
    ));
    const first = page * MAX_VISIBLE;
    const visible = candidates.slice(first, first + MAX_VISIBLE);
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
    return { nodes, connections, page, total: candidates.length, first: first + 1, last: first + visible.length };
  }, [active, repositoryOnly, navigation, text.detached, workspaces]);

  return <div className="topology-view">
    <div className="topology-toolbar">
      <button type="button" aria-pressed={repositoryOnly}
        onClick={() => {
          setRepositoryOnly(value => !value);
          setNavigation(undefined);
        }}>
        {text.graphRepositoryOnly}
      </button>
      {connections.length > 0 && <span className="topology-note">{text.graphConnections}</span>}
    </div>
    <Suspense fallback={null}>
      <Topology nodes={nodes} connections={connections} active={active.root} choose={choose}
        unavailable={unavailable} label={text.graphWorktrees} fallback={text.graphUnavailable} />
    </Suspense>
    {total > MAX_VISIBLE && <div className="topology-toolbar">
      <button type="button" aria-disabled={page === 0}
        onClick={() => { if (page > 0) setNavigation({ root: active.root, page: page - 1 }); }}>
        {text.graphPrevious}
      </button>
      <span className="topology-note" role="status">{text.graphRange(first, last, total)}</span>
      <button type="button" aria-disabled={last >= total}
        onClick={() => { if (last < total) setNavigation({ root: active.root, page: page + 1 }); }}>
        {text.graphNext}
      </button>
    </div>}
  </div>;
}
