import { lazy, Suspense, useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { createRoot } from "react-dom/client";
import { parseStageDocument } from "@schema-stage/core";
import { SchemaStage } from "@schema-stage/react";
import "@schema-stage/react/style.css";
import "./style.css";
import { catalog, type Copy } from "./copy";
import { WorktreeEvidence } from "./evidence";
import { WorktreeTopology } from "./worktree-topology";
import type { RequestBuffer } from "./managed-connections";
import { send, type Acceleration, type Appearance, type Language, type ManagedMcp, type PluginImportFormat, type PluginImportInput, type Request, type Snapshot, type Workspace } from "./host";

const ManagedConnections = lazy(() => import("./managed-connections"));
const SkillCatalog = lazy(() => import("./skill-catalog"));
const CodexCatalog = lazy(() => import("./codex-catalog"));
const PluginCatalog = lazy(() => import("./plugin-catalog"));

function WorkspaceStage({ active, workspaces, running, upstream, text, choose, unavailable, selectionRevision, hardwareAcceleration }: {
  active: Workspace;
  workspaces: Workspace[];
  running: ManagedMcp["running_by_worktree"];
  upstream: Snapshot["active_upstream"];
  text: Copy;
  choose: (root: string) => void;
  unavailable: boolean;
  selectionRevision: number;
  hardwareAcceleration: Acceleration;
}) {
  const document = parseStageDocument({
    version: 1, id: "worktree-overview", events: [],
    schema: {
      $schema: "https://json-schema.org/draft/2020-12/schema",
      type: "object", additionalProperties: false,
      properties: {
        open: { type: "integer", title: text.workspaces },
        drafts: { type: "integer", title: text.graphNamedDrafts },
        changed: { type: "integer", title: text.changes },
      },
      required: ["open", "drafts", "changed"],
    },
    data: { open: workspaces.length, drafts: active.session_drafts.length, changed: active.changed },
    layout: [
      { type: "group", id: "state", columns: 3, children: [
        { type: "metric", id: "open", label: text.workspaces, value: { ref: "#/properties/open" } },
        { type: "metric", id: "drafts", label: text.graphNamedDrafts, value: { ref: "#/properties/drafts" } },
        { type: "metric", id: "changes", label: text.changes, value: { ref: "#/properties/changed" } },
      ] },
      { type: "slot", id: "topology", fallback: text.graphUnavailable },
    ],
  });
  const slots = {
    documentId: document.id,
    content: new Map([["topology", <WorktreeTopology active={active} workspaces={workspaces} running={running}
      choose={choose} unavailable={unavailable} text={text} selectionRevision={selectionRevision} hardwareAcceleration={hardwareAcceleration} />]]),
  };
  return <section className="panel overview" aria-label={text.topology}>
    <h2>{text.topology}</h2>
    {upstream && <dl className="upstream-status">
      <div><dt>{text.upstream}</dt><dd><bdi>{upstream.name}</bdi></dd></div>
      {upstream.divergence
        ? <>
          <div><dt>{text.ahead}</dt><dd>{upstream.divergence.ahead}</dd></div>
          <div><dt>{text.behind}</dt><dd>{upstream.divergence.behind}</dd></div>
        </>
        : <div><dt>{text.divergence}</dt><dd>{text.divergenceUnavailable}</dd></div>}
    </dl>}
    <SchemaStage document={document} slots={slots} onEvent={() => {}} />
  </section>;
}

function savedDraft(workspace: Workspace | undefined): string {
  if (!workspace) return "";
  return workspace.session_drafts.find(item => item.name === workspace.selected_session_draft)?.text ?? workspace.draft;
}

async function readPluginFile(file: File, format: PluginImportFormat): Promise<PluginImportInput> {
  if (file.size > 1024 * 1024) return { state: "too_large" };
  try {
    return { state: format === "claude" ? "claude_manifest" : "ready", document: new TextDecoder("utf-8", { fatal: true }).decode(await file.arrayBuffer()) };
  } catch {
    return { state: "read_failed" };
  }
}

function App() {
  const [view, setView] = useState<Snapshot & { audit?: "pending" | "failed" }>();
  const [workspaceView, setWorkspaceView] = useState<"workspace" | "sessions" | "skills" | "plugins" | "provider">("workspace");
  const [linkedRun, setLinkedRun] = useState<string>();
  const [buffers, setBuffers] = useState(new Map<string,RequestBuffer>());
  const [selectionRevision, setSelectionRevision] = useState(0);
  const worktreeStatusId = useId();
  const [folder, setFolder] = useState("");
  const [draft, setDraft] = useState("");
  const [draftName, setDraftName] = useState("");
  const draftNameImeKey = useRef(false);
  const [error, setError] = useState<string>();
  const [pending, setPending] = useState<"workspace" | "sessions" | "plugin_import" | "provider_read" | null>(null);
  const busy = pending !== null;
  const [composing, setComposing] = useState(false);
  const inFlight = useRef(false);
  const restoreWorkspaceFocus = useRef(false);
  const folderInput = useRef<HTMLInputElement>(null);
  const draftInput = useRef<HTMLTextAreaElement>(null);
  const sessionDraftsSummary = useRef<HTMLElement>(null);
  const deleteDialog = useRef<HTMLDialogElement>(null);
  const switchDialog = useRef<HTMLDialogElement>(null);
  const settingsDialog = useRef<HTMLDialogElement>(null);
  const worktreeSearchInput = useRef<HTMLInputElement>(null);
  const [worktreeSearch, setWorktreeSearch] = useState("");
  const active = view?.workspaces.find(item => item.root === view.active);
  const persistedDraft = savedDraft(active);
  const dirty = active !== undefined && persistedDraft !== draft;
  const closedWorktrees = view?.closed_worktrees ?? [];
  const knownRoots = new Set([...(view?.workspaces ?? []), ...closedWorktrees].map(item => item.root));
  const linkedWorktrees = active?.linked_worktrees.filter(item => !knownRoots.has(item.root)) ?? [];
  const preferences = view?.preferences ?? { language: "system", appearance: "system", hardware_acceleration: "auto" as const, audit_interval: "0" as const };
  const language = preferences.language === "system" ? view?.system_language ?? "english" : preferences.language;
  const text = catalog[language];
  const launcherCheckDisabled = !view || busy || composing;
  const destinations = [
    ...(view?.workspaces ?? []).filter(item => item.root !== view?.active)
      .map(item => ({
        root: item.root, name: item.name, label: item.branch ?? text.detached, draft: item.selected_session_draft,
        request: { kind: "select" as const, root: item.root }, action: text.switchToWorktree,
      })),
    ...closedWorktrees.map(item => ({
      root: item.root, name: item.name, label: text.closedWorktree, draft: null,
      request: { kind: "reopen" as const, root: item.root }, action: text.reopenClosedWorktree,
    })),
    ...linkedWorktrees.map(item => ({
      root: item.root, name: item.branch ?? text.detached, label: text.linkedWorktree, draft: null,
      request: { kind: "open" as const, path: item.root }, action: text.openLinkedWorktree,
    })),
  ];
  const query = worktreeSearch.trim().toLowerCase();
  const matches = destinations.filter(item =>
    [item.name, item.root, item.label, item.draft].some(value => value?.toLowerCase().includes(query)));
  const canSwitch = destinations.length > 0 && !busy && !composing;

  const showSwitcher = useCallback(() => {
    const dialog = switchDialog.current;
    if (!canSwitch || inFlight.current || !dialog || document.querySelector("dialog[open]")) return;
    setError(undefined);
    setWorktreeSearch("");
    dialog.showModal();
    worktreeSearchInput.current?.focus();
  }, [canSwitch]);

  useEffect(() => {
    function handleShortcut(event: KeyboardEvent) {
      if (!canSwitch || event.defaultPrevented || event.repeat || event.isComposing || event.keyCode === 229
        || event.altKey || event.shiftKey || !(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== "k"
        || document.querySelector("dialog[open]")) return;
      event.preventDefault();
      showSwitcher();
    }
    window.addEventListener("keydown", handleShortcut);
    return () => window.removeEventListener("keydown", handleShortcut);
  }, [canSwitch, showSwitcher]);


  useEffect(() => {
    document.documentElement.lang = language === "korean" ? "ko" : "en";
    document.documentElement.dataset.appearance = preferences.appearance;
  }, [language, preferences.appearance]);

  useEffect(() => {
    send({ kind: "snapshot" }).then(snapshot => {
      setView(snapshot);
      setDraft(savedDraft(snapshot.workspaces.find(item => item.root === snapshot.active)));
    }).catch(reason => setError(typeof reason === "string" ? reason : "unknown"));
  }, []);

  useLayoutEffect(() => {
    const selected = document.querySelector<HTMLButtonElement>('.rail nav button[aria-pressed="true"]');
    const rail = selected?.parentElement;
    if (!rail || !selected) return;
    const reveal = () => {
      if (rail.scrollWidth > rail.clientWidth) {
        rail.scrollLeft = selected.offsetLeft - rail.offsetLeft - (rail.clientWidth - selected.offsetWidth) / 2;
      }
    };
    const observer = new ResizeObserver(reveal);
    observer.observe(rail);
    reveal();
    return () => observer.disconnect();
  }, [view?.active]);

  useEffect(() => {
    if (busy || !restoreWorkspaceFocus.current) return;
    restoreWorkspaceFocus.current = false;
    const selected = document.querySelector<HTMLButtonElement>('.rail nav button[aria-pressed="true"]');
    (selected ?? folderInput.current)?.focus();
  }, [busy, view?.active]);

  async function update(operation: Request | { kind: "read_plugin_file"; file: File; format: PluginImportFormat }, focusOpened = false) {
    if (inFlight.current || composing) return;
    inFlight.current = true;
    setPending(operation.kind === "read_plugin_file" || operation.kind === "import_plugin_inventory" ? "plugin_import" : (operation.kind === "observe_codex_catalog" || operation.kind === "observe_codex_plugin_detail" || operation.kind === "observe_codex_skills" || operation.kind === "observe_codex_mcp" || operation.kind === "observe_codex_subagents" || operation.kind === "observe_codex_workspace_capacity" || operation.kind === "observe_codex_mcp_config") ? "provider_read" : "workspace");
    setError(undefined);
    try {
      const request: Request = operation.kind === "read_plugin_file"
        ? { kind: "import_plugin_inventory", input: await readPluginFile(operation.file, operation.format) }
        : operation;
      const duplicatingDraft = request.kind === "duplicate_session_draft";
      const namingDraft = duplicatingDraft || request.kind === "create_session_draft" || request.kind === "rename_session_draft";
      const changingDraft = namingDraft || request.kind === "select_session_draft";
      const deletingDraft = request.kind === "delete_session_draft";
      const changingWorkspace = request.kind === "open" || request.kind === "reopen" || request.kind === "select" || request.kind === "close";
      if (active && dirty && !duplicatingDraft && (changingDraft || changingWorkspace)) {
        setView(await send({ kind: "save_draft", root: active.root, text: draft }));
      }
      const next = await send(request);
      setView(operation.kind === "queue_review" ? {...next, review_packet: null} : next);
      if (next.active !== view?.active) setLinkedRun(undefined);
      if (next.active !== view?.active || changingDraft || deletingDraft || request.kind === "save_draft") {
        setDraft(savedDraft(next.workspaces.find(item => item.root === next.active)));
      }
      if (next.active !== view?.active || namingDraft || deletingDraft) setDraftName("");
      if (deletingDraft) {
        deleteDialog.current?.close();
        sessionDraftsSummary.current?.focus();
      }
      if (duplicatingDraft) draftInput.current?.focus();
      if (request.kind === "open") setFolder("");
      if (focusOpened || request.kind === "close") {
        switchDialog.current?.close();
        restoreWorkspaceFocus.current = true;
      }
      return next;
    } catch (reason) {
      if (operation.kind === "submit_queue_candidate" || operation.kind === "queue_review" || operation.kind === "assess_queue_candidate") {
        try {
          setView(await send({ kind: "snapshot" }));
        } catch {
          setView(current => current ? { ...current, pull_identity: null, queue_history: null, review_packet: null } : current);
        }
      }
      setError(typeof reason === "string" ? reason : "unknown");
    } finally {
      inFlight.current = false;
      setPending(null);
    }
  }

  useEffect(() => {
    const managed = view?.managed_mcp;
    if (busy || !managed) return;
    const watchingCall = workspaceView === "sessions" && managed.sessions.some(session => session.call?.state === "running");
    if (!managed.packing && !watchingCall && !Object.keys(managed.running_by_worktree).length) return;
    const timer = window.setTimeout(() => {
      if (inFlight.current) return;
      send({ kind: "snapshot" }).then(next => {
        setView(current => current === view ? { ...current, managed_mcp: next.managed_mcp } : current);
      }).catch(() => setError("unknown"));
    }, 250);
    return () => window.clearTimeout(timer);
  }, [busy, view, workspaceView]);

  async function auditHistory() {
    const pull = view?.pull_identity;
    if (!pull || !active || inFlight.current || composing || view.audit === "pending") return;
    // Full observations replace the local status. Never apply a late result to a new observation.
    function publish(result: "pending" | "failed" | Pick<Snapshot, "queue_history" | "review_packet">) {
      setView(current => {
        if (!current || current.pull_identity !== pull) return current;
        return typeof result === "string" ? { ...current, audit: result }
          : { ...current, audit: undefined, ...result };
      });
    }
    publish("pending");
    try {
      const next = await send({kind: "audit_pull_history", root: active.root});
      publish(next.queue_history ? {queue_history: next.queue_history, review_packet: next.review_packet} : "failed");
    } catch {
      publish("failed");
    }
  }

  function open(event: FormEvent) {
    event.preventDefault();
    if (folder.trim()) void update({ kind: "open", path: folder });
  }

  function choose(root: string) {
    if (root === view?.active) setSelectionRevision(value => value + 1);
    else void update({ kind: "select", root });
  }

  const errorLabel = error && Object.hasOwn(text, error) ? text[error as keyof Copy] : undefined;
  const errorMessage = typeof errorLabel === "string" ? errorLabel : error && text.unknown;

  return <div className="shell">
    <header className="bar">
      <h1><svg aria-hidden="true" width="26" height="26" viewBox="0 0 28 28" fill="none">
        <rect width="28" height="28" rx="7" fill="var(--accent)" />
        <path d="M6 18 14 22 22 18M6 14 14 18 22 14M6 10 14 6 22 10 14 14Z" stroke="var(--accent-text)" strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" />
      </svg>AgentDesk</h1>
      <nav className="workspace-views actions" aria-label={text.workspaceViews}>
        <button type="button" aria-pressed={workspaceView === "workspace"} disabled={busy || composing}
          onClick={() => setWorkspaceView("workspace")}>{text.workspaceView}</button>
        <button type="button" aria-pressed={workspaceView === "sessions"} disabled={!active || busy || composing}
          onClick={() => { setLinkedRun(undefined); setWorkspaceView("sessions"); }}>{text.managed.sessions}</button>
        <button type="button" aria-pressed={workspaceView === "skills"} disabled={!active || busy || composing}
          onClick={() => setWorkspaceView("skills")}>{text.skillsView}</button>
        <button type="button" aria-pressed={workspaceView === "plugins"} disabled={!view || busy || composing}
          onClick={() => setWorkspaceView("plugins")}>{text.pluginsView}</button>
        <button type="button" aria-pressed={workspaceView === "provider"} disabled={!view || busy || composing}
          onClick={() => setWorkspaceView("provider")}>{text.providerView}</button>
      </nav>
      {destinations.length > 0 && <button type="button" className="switch-worktree-button"
        disabled={!canSwitch} aria-keyshortcuts="Control+K Meta+K" onClick={showSwitcher}>
        {text.switchWorktree} <kbd aria-hidden="true">{navigator.platform.startsWith("Mac") ? "⌘K" : "Ctrl K"}</kbd>
      </button>}
      <button type="button" aria-haspopup="dialog" onClick={() => settingsDialog.current?.showModal()}>
        {text.settings}
      </button>
    </header>
    <dialog className="panel settings" ref={settingsDialog} aria-labelledby="settings-title">
      <h1 id="settings-title">{text.settings}</h1>
      <div className="setting-options">
        <label>{text.language}
          <select autoFocus value={preferences.language} disabled={!view || busy}
            onChange={event => void update({ kind: "set_preferences",
              preferences: { ...preferences, language: event.currentTarget.value as Language } })}>
            <option value="system">{text.system}</option><option value="english">English</option><option value="korean">한국어</option>
          </select>
        </label>
        <label>{text.appearance}
          <select value={preferences.appearance} disabled={!view || busy}
            onChange={event => void update({ kind: "set_preferences",
              preferences: { ...preferences, appearance: event.currentTarget.value as Appearance } })}>
            <option value="system">{text.system}</option><option value="light">{text.light}</option><option value="dark">{text.dark}</option>
          </select>
        </label>
        <label>{text.hardwareAcceleration}
          <select value={preferences.hardware_acceleration} disabled={!view || busy}
            onChange={event => void update({ kind: "set_preferences",
              preferences: { ...preferences, hardware_acceleration: event.currentTarget.value as Acceleration } })}>
            <option value="auto">{text.accelerationAuto}</option>
            <option value="on">{text.accelerationOn}</option>
            <option value="off">{text.accelerationOff}</option>
          </select>
        </label>
      </div>
      <p className="topology-note">{text.accelerationHelp}</p>
      <div className="actions provider-check">
        <button type="button" aria-disabled={launcherCheckDisabled} onClick={() => {
          if (!launcherCheckDisabled) void update({ kind: "check_launchers" });
        }}>{text.checkLaunchers}</button>
        <p>{text.launcherHelp}</p>
        <ul className="launcher-evidence" role="list" aria-label={text.launcherEvidence} aria-live="polite">
          {view?.launchers.map(item => <li key={item.launcher}>
            <strong>{text.launcherNames[item.launcher]}</strong>
            <span>{text.launcherStates[item.state]}</span>
            {item.state === "found" && <code><bdi>{item.path}</bdi></code>}
          </li>)}
        </ul>
      </div>
      {errorMessage && <p role="alert" className="error">{errorMessage}</p>}
      <div className="settings-actions">
        <button type="button" onClick={() => settingsDialog.current?.close()}>{text.done}</button>
      </div>
    </dialog>
    {errorMessage && <p role="alert" className="error">{errorMessage}</p>}
    <dialog className="panel switch-dialog" aria-labelledby="switch-worktree-title" ref={switchDialog}
      onCancel={event => { if (inFlight.current) event.preventDefault(); }}
      onKeyDown={event => {
        if (event.key !== "Escape" || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
        event.preventDefault();
        if (!inFlight.current) event.currentTarget.close();
      }}>
      <h2 id="switch-worktree-title">{text.switchWorktree}</h2>
      <label htmlFor="switch-worktree-search">{text.worktreeSearch}</label>
      <input ref={worktreeSearchInput} id="switch-worktree-search" type="search" autoComplete="off"
        spellCheck={false} readOnly={busy} value={worktreeSearch}
        onChange={event => setWorktreeSearch(event.currentTarget.value)}
        onKeyDown={event => {
          if (event.key !== "Enter" || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
          const [match, next] = matches;
          if (match && !next) {
            event.preventDefault();
            void update(match.request, true);
          }
        }} />
      {errorMessage && <p className="error" role="alert">{errorMessage}</p>}
      {matches.length === 0 ? <p role="status">{text.noMatchingWorktrees}</p> :
        <ul>
          {matches.map(item => <li key={item.root}>
            <button type="button" className="worktree" aria-disabled={busy}
              onClick={() => void update(item.request, true)}>
              <strong><bdi>{item.name}</bdi></strong>
              <span><bdi>{item.label}</bdi> · {item.action}</span>
              {item.draft && <span className="switch-draft">{text.activeDraft}: <bdi>{item.draft}</bdi></span>}
              <span className="path"><bdi>{item.root}</bdi></span>
            </button>
          </li>)}
        </ul>}
      <button type="button" disabled={busy} onClick={() => switchDialog.current?.close()}>{text.cancel}</button>
    </dialog>
    <div className="layout">
      <aside className="panel rail">
        <h2>{text.workspaces} <span className="worktree-count" aria-hidden="true">{view?.workspaces.length}</span></h2>
        <form onSubmit={open}>
          <label htmlFor="worktree-path">{text.folder}</label>
          <input ref={folderInput} id="worktree-path" type="text" placeholder={text.folder} autoComplete="off" spellCheck={false}
            value={folder} onChange={event => setFolder(event.currentTarget.value)} />
          <button className="primary" disabled={busy || !view || !folder.trim()}>{text.open}</button>
        </form>
        <nav aria-label={text.workspaces}>
          {view?.workspaces.map((item, index) => {
            const branch = item.branch ?? text.detached;
            const descriptionId = `${worktreeStatusId}-${index}`;
            const running = view.managed_mcp?.running_by_worktree[item.root];
            return <button key={item.root} type="button" className="worktree"
              aria-label={`${item.name} ${branch}`} aria-describedby={running ? `${descriptionId} ${descriptionId}-runs` : descriptionId}
              aria-pressed={item.root === view.active} disabled={busy} onClick={() => choose(item.root)}>
              <strong><bdi>{item.name}</bdi></strong><span><bdi>{branch}</bdi></span>
              <span id={descriptionId} className="worktree-observation" data-changed={item.changed > 0}>
                {text.observedWorktreeState(item.changed)}
              </span>
              {running && <span className="worktree-running" id={`${descriptionId}-runs`}>{text.runningAgents(running)}</span>}
            </button>;
          })}
        </nav>
        {linkedWorktrees.length > 0 && <section className="linked-worktrees" aria-labelledby="linked-worktrees">
          <h2 id="linked-worktrees">{text.linkedWorktrees}</h2>
          {linkedWorktrees.map(item => <button key={item.root} type="button" className="worktree"
            disabled={busy} onClick={() => void update({ kind: "open", path: item.root }, true)}>
            <strong>{item.branch ?? text.detached}</strong><span className="path">{item.root}</span>
          </button>)}
        </section>}
        {closedWorktrees.length > 0 && <details className="closed-worktrees">
          <summary>{text.closedWorktrees}</summary>
          <ul>
            {closedWorktrees.map(item => <li key={item.root}>
              <button type="button" className="worktree" aria-disabled={busy || composing}
                onClick={() => void update({ kind: "reopen", root: item.root }, true)}>
                <strong><bdi>{item.name}</bdi></strong><span className="path"><bdi>{item.root}</bdi></span>
              </button>
            </li>)}
          </ul>
        </details>}
      </aside>
      <main className="workspace">
        {active && (workspaceView === "workspace" || workspaceView === "skills" || workspaceView === "sessions") && <div className="workspace-title">
          <div className="workspace-location">
            <svg className="workspace-folder" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinejoin="round" aria-hidden="true">
              <path d="M2 19V5a1 1 0 0 1 1-1h6l3 3h9a1 1 0 0 1 1 1v11a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1ZM2 10h20" />
            </svg>
            <h2><bdi>{active.name}</bdi></h2>
            <span className="workspace-branch">
              <svg width="15" height="15" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true">
                <circle cx="5" cy="4" r="2" /><circle cx="5" cy="16" r="2" /><circle cx="15" cy="5" r="2" />
                <path d="M5 6v8m10-7q0 5-5 5t-5 2" />
              </svg>
              <bdi>{active.branch ?? text.detached}</bdi>
            </span>
            <p className="path"><bdi>{active.root}</bdi></p>
          </div>
          <div className="actions">
            <button type="button" disabled={busy} onClick={() => void update({ kind: "refresh", root: active.root })}>{text.refresh}</button>
            <button type="button" disabled={busy || composing}
              onClick={() => void update({ kind: "close", root: active.root })}>{text.closeWorktree}</button>
          </div>
        </div>}
        {view && workspaceView === "provider" ? <Suspense fallback={null}>
          <CodexCatalog observation={view.codex_catalog} pluginDetail={view.codex_plugin_detail} skills={view.codex_skills} mcp={view.codex_mcp} mcpConfig={view.codex_mcp_config} subagents={view.codex_subagents} capacity={view.codex_workspace_capacity} workspaceRoot={active?.root} text={text} language={language} unavailable={busy || composing} reading={pending === "provider_read"}
            read={(port, scope) => void update({ kind: "observe_codex_catalog", scope, port, consent: true })}
            clear={() => void update({ kind: "clear_codex_catalog" })}
            readPluginDetail={(port, plugin_id) => void update({ kind: "observe_codex_plugin_detail", input: { port, consent: true, plugin_id } })}
            readSkills={port => void update({ kind: "observe_codex_skills", port, consent: true })}
            clearSkills={() => void update({ kind: "clear_codex_skills" })}
            readMcp={(port, thread_id, server_name, environment_id) => void update({ kind: "observe_codex_mcp", input: { port, consent: true, thread_id, server_name, environment_id } })}
            clearMcp={() => void update({ kind: "clear_codex_mcp" })}
            readMcpConfig={(port, root) => void update({ kind: "observe_codex_mcp_config", input: { port, root, consent: true } })}
            clearMcpConfig={() => void update({ kind: "clear_codex_mcp_config" })}
            readSubagents={(port, parent_thread_id) => void update({ kind: "observe_codex_subagents", input: { port, consent: true, parent_thread_id } })}
            clearSubagents={() => void update({ kind: "clear_codex_subagents" })}
            readCapacity={(port, root) => void update({ kind: "observe_codex_workspace_capacity", input: { port, root, consent: true } })}
            clearCapacity={() => void update({ kind: "clear_codex_workspace_capacity" })} />
        </Suspense> : view && workspaceView === "plugins" ? <Suspense fallback={null}>
          <PluginCatalog inventory={view.plugins} text={text} language={language}
            unavailable={busy || composing} reading={pending === "plugin_import"}
            inspect={input => void update({ kind: "import_plugin_inventory", input })}
            importFile={(file, format) => void update({ kind: "read_plugin_file", file, format })}
            clear={() => void update({ kind: "clear_plugin_inventory" })} />
        </Suspense> : active && view ? <>
          {workspaceView === "sessions" ? <Suspense fallback={null}>
            <ManagedConnections key={active.root} view={view.managed_mcp} initialRun={linkedRun} text={text} busy={busy || composing} launchers={view.launchers}
              check={() => void update({kind:"check_launchers"})} draft={draft}
              buffers={buffers} setBuffers={setBuffers}
              send={async action => (await update({ kind: "manage_mcp", input: { root: active.root, action } }))?.managed_mcp} />
          </Suspense> : workspaceView === "skills" ? <Suspense fallback={null}>
            <SkillCatalog key={active.root} inventory={view.skills} text={text}
              unavailable={busy || composing} scan={() => void update({ kind: "scan_skills", root: active.root })}
              read={row => void update({ kind: "read_skill", root: active.root, row })} />
          </Suspense> : <>
          <div className="desk">
            <section className="panel composer">
              <details className="session-drafts">
                <summary ref={sessionDraftsSummary}>
                  {text.sessionDrafts}{active.selected_session_draft && <> · <bdi>{active.selected_session_draft}</bdi></>}
                </summary>
                {active.session_drafts.length > 0 && <div className="draft-selection actions">
                  <label>{text.activeDraft}
                    <select value={active.selected_session_draft ?? ""} disabled={busy || composing}
                      onChange={event => void update({
                        kind: "select_session_draft", root: active.root, name: event.currentTarget.value || null,
                      })}>
                      <option value="">{text.defaultDraft}</option>
                      {active.session_drafts.map(item => <option key={item.name} value={item.name}>{item.name}</option>)}
                    </select>
                  </label>
                  {active.selected_session_draft !== null && <button type="button" className="danger"
                    disabled={busy || composing} onClick={() => {
                      setError(undefined);
                      deleteDialog.current?.showModal();
                    }}>{text.deleteDraft}</button>}
                </div>}
                <form onSubmit={event => {
                  event.preventDefault();
                  if (draftName.trim()) void update({ kind: "create_session_draft", root: active.root, name: draftName });
                }}>
                  <label htmlFor="session-draft-name">{text.draftName}</label>
                  <div className="actions">
                    <input id="session-draft-name" value={draftName} maxLength={80} disabled={busy}
                      onChange={event => setDraftName(event.currentTarget.value)}
                      onKeyDown={event => {
                        // WebKitGTK can send an IME keydown before Enter with isComposing cleared.
                        if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) {
                          draftNameImeKey.current = true;
                        }
                        if (event.key === "Enter" && draftNameImeKey.current) event.preventDefault();
                      }}
                      onKeyUp={() => { draftNameImeKey.current = false; }}
                      onBlur={() => { draftNameImeKey.current = false; }} />
                    <div className="actions">
                      <button disabled={busy || composing || !draftName.trim()}>{text.createDraft}</button>
                      <button type="button" disabled={busy || composing || !draftName.trim() || !draft}
                        onClick={() => void update({ kind: "duplicate_session_draft",
                          root: active.root, draft: { name: draftName, text: draft } })}>
                        {text.duplicateDraft}
                      </button>
                      {active.selected_session_draft !== null && <button type="button"
                        disabled={busy || composing || !draftName.trim()}
                        onClick={() => void update({ kind: "rename_session_draft", root: active.root, name: draftName })}>
                        {text.renameDraft}
                      </button>}
                    </div>
                  </div>
                </form>
              </details>
              <label htmlFor="request-draft">{text.draft}</label>
              <textarea ref={draftInput} id="request-draft" placeholder={text.hint} value={draft} rows={5}
                maxLength={16384} readOnly={busy}
                onCompositionStart={() => setComposing(true)} onCompositionEnd={() => setComposing(false)}
                onChange={event => setDraft(event.currentTarget.value)} />
              <div className="actions">
                <button className="primary" disabled={!dirty || busy || composing}
                  onClick={() => void update({ kind: "save_draft", root: active.root, text: draft })}>{text.save}</button>
                <span role="status">{dirty ? text.unsaved : persistedDraft ? text.saved : ""}</span>
              </div>
              <dialog className="panel draft-dialog" ref={deleteDialog} aria-labelledby="delete-draft-title"
                aria-describedby="delete-draft-name delete-draft-description"
                onCancel={event => { if (inFlight.current) event.preventDefault(); }}>
                <h2 id="delete-draft-title">{text.deleteDraftTitle}</h2>
                <p id="delete-draft-name"><strong><bdi>{active.selected_session_draft}</bdi></strong></p>
                <p id="delete-draft-description">{text.deleteDraftDescription}</p>
                {errorMessage && <p className="error" role="alert">{errorMessage}</p>}
                <div className="actions">
                  <button type="button" disabled={busy} onClick={() => deleteDialog.current?.close()}>{text.cancel}</button>
                  <button type="button" className="danger" disabled={busy || active.selected_session_draft === null}
                    onClick={() => {
                      if (active.selected_session_draft !== null) void update({
                        kind: "delete_session_draft", root: active.root, name: active.selected_session_draft,
                      });
                    }}>{text.deleteDraft}</button>
                </div>
              </dialog>
            </section>
            <WorktreeEvidence root={active.root} activeChanges={view.active_changes} checkout={view.active_checkout} recentCommits={view.recent_commits}
              sessions={view.managed_mcp?.sessions ?? []} openTimeline={id => { setLinkedRun(id); setWorkspaceView("sessions"); }}
              pullIdentity={view.pull_identity} queueHistory={view.queue_history}
              reviewAction={action => update({ kind: "queue_review", root: active.root, action })}
              assessCandidate={revision => void update({ kind: "assess_queue_candidate", root: active.root, revision })}
              linkedCheckouts={active.linked_worktrees.filter(item => item.branch === null).map(item => item.root)}
              submitCandidate={submission => void update({ kind: "submit_queue_candidate", root: active.root, submission })}
              readPullIdentity={(repository, number) => void update({ kind: "observe_pull_identity", input: { root: active.root, repository, number, consent: true } })}
              clearPullIdentity={() => void update({ kind: "clear_pull_identity", root: active.root })}
              auditHistory={auditHistory}
              cadence={{ status: view.audit, interval: preferences.audit_interval,
                save: audit_interval => void update({ kind: "set_preferences", preferences: {...preferences, audit_interval} }) }}
              activity={active.activity} locale={language === "korean" ? "ko" : "en"}
              stagedDiff={view.staged_diff} stagedPathDiff={view.staged_path_diff} commitDiff={view.commit_diff} canReadDiff={!busy && !composing}
              readStagedDiff={() => void update({ kind: "read_staged_diff", root: active.root })}
              readStagedPathDiff={row => void update({ kind: "read_staged_path_diff", root: active.root, row })}
              readCommitDiff={id => void update({ kind: "read_commit_diff", root: active.root, id })}
              changed={active.changed} text={text} />
            <WorkspaceStage active={active} workspaces={view.workspaces} upstream={view.active_upstream}
              running={view.managed_mcp?.running_by_worktree ?? {}}
              text={text} choose={choose} unavailable={busy || composing} selectionRevision={selectionRevision}
              hardwareAcceleration={preferences.hardware_acceleration} />
          </div>
          </>}
        </> : <p className="panel empty">{text.empty}</p>}
      </main>
    </div>
  </div>;
}

createRoot(document.getElementById("app")!).render(<App />);
