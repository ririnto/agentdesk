import { lazy, Suspense, useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import type { Copy } from "./copy";
import type { Acceleration, ManagedMcp, Workspace } from "./host";
import type { Connection } from "./topology";

const Topology = lazy(() => import("./topology"));
const MAX_VISIBLE = 8;

type Scope = { kind: "all" | "current" | "repositories" } | { kind: "repository"; root: string };

function observedLinks(workspaces: Workspace[]) {
  const listings = new Map(workspaces.map(item => [
    item.root, new Set(item.linked_worktrees.map(link => link.root)),
  ]));
  return (left: Workspace, right: Workspace) => {
    const leftObserved = left.repository_observation;
    const rightObserved = right.repository_observation;
    const leftListsRight = listings.get(left.root)?.has(right.root);
    const rightListsLeft = listings.get(right.root)?.has(left.root);
    if (!leftObserved || !rightObserved) return leftListsRight === true && rightListsLeft === true;
    if (leftObserved.common_directory !== rightObserved.common_directory) return false;

    // The newer Git listing takes precedence over an older cached relationship.
    if (leftObserved.sequence > rightObserved.sequence) return leftListsRight === true;
    if (rightObserved.sequence > leftObserved.sequence) return rightListsLeft === true;
    return leftListsRight === true && rightListsLeft === true;
  };
}

export function WorktreeTopology({ active, workspaces, running, choose, unavailable, text, selectionRevision, hardwareAcceleration }: {
  active: Workspace;
  workspaces: Workspace[];
  running: ManagedMcp["running_by_worktree"];
  choose: (root: string) => void;
  unavailable: boolean;
  text: Copy;
  selectionRevision: number;
  hardwareAcceleration: Acceleration;
}) {
  const [scope, setScope] = useState<Scope>({ kind: "all" });
  const [navigation, setNavigation] = useState<{ root: string; page: number }>();
  const [inspection, setInspection] = useState<string>();
  const inspected = workspaces.find(item => item.root === inspection);
  const overviewControl = useRef<HTMLButtonElement>(null);
  const focusOverviewControl = useRef(false);
  const linked = useMemo(() => observedLinks(workspaces), [workspaces]);
  const repositories = useMemo(() => {
    const groups: Workspace[][] = [];
    for (const item of workspaces) {
      // Do not join groups through one stale relationship that contradicts another.
      const group = groups.find(members => members.every(member => linked(member, item)));
      if (group) group.push(item);
      else groups.push([item]);
    }
    return groups;
  }, [workspaces, linked]);
  const overview = scope.kind === "repositories";
  const [spatial, setSpatial] = useState(false);
  const [failed, setFailed] = useState<Acceleration>();
  const reportFailure = useCallback(() => setFailed(hardwareAcceleration), [hardwareAcceleration]);
  if (failed && failed !== hardwareAcceleration) setFailed(undefined);
  const [branches, setBranches] = useState(false);
  const lanes = branches && !overview;
  const laneId = useId();
  const requested = overview && spatial && hardwareAcceleration !== "off";
  const districts = requested && !failed;
  const repository = scope.kind === "repository"
    ? repositories.find(group => group.some(member => member.root === scope.root))
    : undefined;

  useEffect(() => {
    setNavigation(undefined);
    // A drill-down does not select an editor. An explicit editor selection outside it clears that scope.
    setScope(current => {
      if (current.kind !== "repository") return current;
      const group = repositories.find(members => members.some(member => member.root === current.root));
      return group?.some(member => member.root === active.root) ? current : { kind: "all" };
    });
  }, [active.root, selectionRevision]);

  useEffect(() => {
    if (!inspected) setInspection(undefined);
  }, [inspected]);

  useEffect(() => {
    if (focusOverviewControl.current) {
      focusOverviewControl.current = false;
      overviewControl.current?.focus();
    }
  }, [scope]);

  function changeScope(next: Scope) {
    setScope(next);
    setNavigation(undefined);
    setInspection(undefined);
  }

  function drill(root: string) {
    focusOverviewControl.current = true;
    changeScope({ kind: "repository", root });
  }

  const { nodes, connections, activeNode, page, total, first, last } = useMemo(() => {
    const candidates = scope.kind === "current"
      ? workspaces.filter(item => item.root === active.root || linked(item, active))
      : repository ?? workspaces;
    const repositoryActive = repositories.find(group => group.some(item => item.root === active.root));
    const activeNode = overview ? repositoryActive?.[0].root ?? "" : active.root;
    const total = overview ? repositories.length : candidates.length;
    const activeIndex = overview
      ? repositories.findIndex(group => group[0].root === activeNode)
      : candidates.findIndex(item => item.root === active.root);
    const currentPage = Math.floor(activeIndex / MAX_VISIBLE);
    const page = Math.max(0, Math.min(
      navigation?.root === active.root ? navigation.page : currentPage,
      Math.ceil(total / MAX_VISIBLE) - 1,
    ));
    const first = page * MAX_VISIBLE;
    const last = Math.min(total, first + MAX_VISIBLE);
    if (overview) {
      return {
        nodes: repositories.slice(first, last).map(group => {
          const clean = group.filter(item => item.changed === 0).length;
          return {
            changes: group.map(item => item.changed > 0),
            id: group[0].root,
            label: group[0].name,
            detail: text.graphOpenWorktrees(group.length),
            description: text.graphWorktreeObservation(clean, group.length - clean),
            title: group[0].repository_observation?.common_directory ?? group[0].root,
          };
        }),
        connections: [] as Connection[],
        activeNode, page, total, first: first + 1, last,
      };
    }
    const visible = candidates.slice(first, last);
    const groups: Workspace[][] = [];
    for (const item of visible) {
      const group = groups.find(members => members.some(member => linked(member, item)));
      if (group) group.push(item);
      else groups.push([item]);
    }
    const arranged = groups.flat();
    const nodes = arranged.map(item => ({
      id: item.root, label: item.name, detail: item.branch ?? text.detached, title: item.root,
      changed: item.changed, description: text.observedWorktreeState(item.changed),
    }));
    const connections: Connection[] = [];
    arranged.forEach((item, from) => {
      arranged.slice(from + 1).forEach((other, index) => {
        if (linked(item, other)) connections.push([from, from + index + 1]);
      });
    });
    return { nodes, connections, activeNode, page, total, first: first + 1, last };
  }, [active, scope.kind, repository, repositories, overview, navigation, text, workspaces, linked]);

  const target = !overview && inspected ? inspected.root : activeNode;
  const select = overview ? drill : inspected ? setInspection : choose;
  return <div className="topology-view">
    <div className="topology-toolbar">
      <button type="button" ref={overviewControl} aria-pressed={overview}
        onClick={() => changeScope({ kind: overview ? "all" : "repositories" })}>
        {text.graphRepositories}
      </button>
      {overview && hardwareAcceleration !== "off" && <button type="button" aria-pressed={districts}
        onClick={() => { setFailed(undefined); setSpatial(!districts); }}>{text.districts}</button>}
      {!overview && <button type="button" aria-pressed={lanes}
        onClick={() => setBranches(!branches)}>{text.branchLanes}</button>}
      {!overview && <button type="button" aria-pressed={scope.kind === "current"}
        onClick={() => changeScope({ kind: scope.kind === "current" ? "all" : "current" })}>
        {text.graphRepositoryOnly}
      </button>}
      {!overview && <button type="button" aria-pressed={inspected !== undefined}
        aria-disabled={unavailable || nodes.length === 0}
        onClick={() => {
          if (unavailable || nodes.length === 0) return;
          setInspection(inspected ? undefined : nodes.find(node => node.id === active.root)?.id ?? nodes[0].id);
        }}>{text.graphInspect}</button>}
      {repository && <div className="topology-toolbar">
        <span className="topology-note" role="status">{text.graphScopedRepository(repository[0].name)}</span>
        <button type="button" onClick={() => {
          focusOverviewControl.current = true;
          changeScope({ kind: "all" });
        }}>{text.graphClearScope}</button>
      </div>}
    </div>
    {districts && <p className="topology-note">{text.districtHelp}</p>}
    {overview && <p className="topology-note">{text.graphObservationHelp}</p>}
    {!overview && inspected && <p className="topology-note">{text.graphInspectHelp}</p>}
    <div className="topology-content">
      <div className="topology-graph">
        {lanes ? <div className="branch-lanes" role="group" aria-label={text.graphWorktrees}>
          {repositories.map(group => {
            const visible = group.filter(item => nodes.some(node => node.id === item.root));
            if (!visible.length) return null;
            visible.sort((a,b) => (a.branch ?? text.detached).localeCompare(b.branch ?? text.detached));
            const label = text.graphScopedRepository(group[0].name);
            return <section key={group[0].root}>
              <h3><bdi>{label}</bdi></h3>
              <ul aria-label={label}>{visible.map(item => {
                const branch = item.branch ?? text.detached;
                const count = running[item.root];
                const description = `${laneId}-${nodes.findIndex(node => node.id === item.root)}`;
                return <li key={item.root}>
                  <button type="button" aria-pressed={item.root === target} aria-disabled={unavailable}
                    aria-label={`${item.name} ${branch}`} aria-describedby={description} title={item.root}
                    onClick={() => { if (!unavailable) select(item.root); }}>
                    <span className="lane-pin" data-changed={item.changed > 0} aria-hidden="true" />
                    <span><strong><bdi>{branch}</bdi></strong><bdi>{item.name}</bdi></span>
                    <span id={description}>
                      {count && <small className="worktree-running">{text.runningAgents(count)}</small>}
                      {text.observedWorktreeState(item.changed)}
                      <small>{text.graphNamedDrafts}: {item.session_drafts.length}</small>
                    </span>
                  </button>
                </li>;
              })}</ul>
            </section>;
          })}
        </div> : <Suspense fallback={null}>
          <Topology key={hardwareAcceleration} nodes={nodes} connections={connections} active={target}
            legend={text.graphConnections}
            choose={select}
            unavailable={unavailable} label={overview ? text.graphRepositoryGroups : text.graphWorktrees}
            reportFailure={reportFailure}
            mode={overview ? (districts ? "districts" : "list") : "graph"} hardwareAcceleration={failed ? "off" : hardwareAcceleration} />
          {failed && (!overview || requested) && <p className="topology-note" role="status">
            {overview ? text.districtFallback : text.graphAccelerationUnavailable}
          </p>}
        </Suspense>}
        {total > MAX_VISIBLE && <div className="topology-toolbar">
          <button type="button" aria-disabled={page === 0}
            onClick={() => { if (page > 0) setNavigation({ root: active.root, page: page - 1 }); }}>
            {overview ? text.graphPreviousRepositories : text.graphPrevious}
          </button>
          <span className="topology-note" role="status">
            {overview ? text.graphRepositoryRange(first, last, total) : text.graphRange(first, last, total)}
          </span>
          <button type="button" aria-disabled={last >= total}
            onClick={() => { if (last < total) setNavigation({ root: active.root, page: page + 1 }); }}>
            {overview ? text.graphNextRepositories : text.graphNext}
          </button>
        </div>}
      </div>
      {!overview && inspected && <section className="topology-inspector" aria-label={text.graphInspector}>
        <h3>{text.graphInspector}</h3>
        <p className="topology-inspector-name" role="status"><bdi>{inspected.name}</bdi></p>
        <p className="topology-note">{inspected.root === active.root ? text.graphCurrentEditor : text.graphPreviewOnly}</p>
        <dl>
          <div><dt>{text.branch}</dt><dd><bdi>{inspected.branch ?? text.detached}</bdi></dd></div>
          <div><dt>{text.graphWorktreePath}</dt><dd><bdi>{inspected.root}</bdi></dd></div>
          <div><dt>{text.graphGitStatus}</dt><dd>{text.observedWorktreeState(inspected.changed)}</dd></div>
          <div><dt>{text.graphNamedDrafts}</dt><dd>{inspected.session_drafts.length}</dd></div>
        </dl>
        <button type="button" aria-disabled={unavailable || inspected.root === active.root}
          onClick={() => { if (!unavailable && inspected.root !== active.root) choose(inspected.root); }}>
          {text.graphSwitchEditor}
        </button>
      </section>}
    </div>
  </div>;
}
