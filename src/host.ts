import { invoke, isTauri } from "@tauri-apps/api/core";

export type Language = "system" | "english" | "korean";
export type Appearance = "system" | "light" | "dark";
export type Acceleration = "auto" | "on" | "off";
export type AuditInterval = "0" | "1" | "5" | "15";
export type Preferences = { language: Language; appearance: Appearance; hardware_acceleration: Acceleration; audit_interval: AuditInterval };
export type ActivityKind =
  | "worktree_opened" | "worktree_reopened" | "worktree_closed"
  | "draft_saved" | "draft_created" | "draft_duplicated" | "draft_renamed" | "draft_deleted";
export type WorktreeActivity = { at: number; kind: ActivityKind };
export type Workspace = {
  root: string;
  name: string;
  branch: string | null;
  changed: number;
  draft: string;
  activity: WorktreeActivity[];
  session_drafts: { name: string; text: string }[];
  selected_session_draft: string | null;
  linked_worktrees: { root: string; branch: string | null }[];
  repository_observation?: { common_directory: string; sequence: number };
};
type FileStatus = "added" | "modified" | "deleted" | "renamed" | "copied" | "type_changed" | "untracked";
export type DiffPreview =
  | { state: "ready"; text: string; truncated: boolean }
  | { state: "unavailable" };

export type LauncherEvidence = { launcher: "codex" | "claude" | "open_code" | "freehand" } & (
  | { state: "unchecked" | "missing" }
  | { state: "found"; path: string }
);

export type SkillSource = "shared" | "claude_project";
export type SkillSourceState = "absent" | "ready" | "partial" | "unavailable";
export type SkillProblem = "missing_file" | "unavailable" | "invalid_metadata" | "too_large";
export type SkillEntry = { source: SkillSource; directory: string } & (
  | { state: "valid"; metadata: { name: string; description: string; compatibility: string | null; invocation: { model_invocable: boolean; user_invocable: boolean } } }
  | { state: "invalid"; problem: SkillProblem }
);
export type SkillInventory = {
  root: string;
  sources: { source: SkillSource; state: SkillSourceState }[];
  entries: SkillEntry[];
  preview: { row: number; body: { state: "ready"; text: string; truncated: boolean } | { state: "changed" | "unavailable" } } | null;
};

export type PluginSource = "remote" | "local" | "git" | "git_subdir" | "npm";
export type PluginImportProblem = "invalid_marketplace" | "invalid_package" | "invalid" | "too_large" | "too_many" | "duplicate" | "read_failed";
export type PluginImportFormat = "codex" | "claude";
export type PluginFolderInput = { state: "directory"; root: string; native: PluginImportFormat | null } | { state: "marketplace_directory"; root: string };
export type PluginImportInput = PluginFolderInput | { state: "ready" | "claude_manifest"; document: string } | { state: "too_large" | "read_failed" };
export type PluginEntry = {
  id: string;
  name: string;
  marketplace: string;
  version: string | null;
  installed: boolean;
  enabled: boolean;
  source: PluginSource;
  install_policy: "NOT_AVAILABLE" | "AVAILABLE" | "INSTALLED_BY_DEFAULT";
  auth_policy: "ON_INSTALL" | "ON_USE";
};
export type ClaudeManifest = { name: string; version: string | null; skills: number; commands: number; agents: number; hooks: number; mcp_servers: number };
type PackageFeature = "skills" | "mcp" | "apps" | "hooks" | "onboarding" | "interface";
type CodexOverlay = { source: "inline" | "legacy"; features: PackageFeature[] } | { source: "unavailable" };
type PackageCounts = Record<"skills" | "mcp" | "hooks", { declared: number; skipped: number } | null>;
export type PluginPackage = { name: string; version: string | null } & (
  | { state: "codex"; features: PackageFeature[] }
  | ({ state: "portable"; schema: "1.0.0" | "1.1.0"; ignored_fields: number; overlay: CodexOverlay | null } & PackageCounts)
);
export type PluginInventory =
  | { state: "shared_marketplace"; name: string; entries: (Omit<Extract<PluginPackage, {state:"portable"}>, "state"> & {install_guide:boolean})[] }
  | { state: "claude_installed"; entries: { id: string; scope: "user" | "project" | "local" | "managed"; project: number | null; version: string; enabled: boolean; project_enabled: boolean | null }[] }
  | PluginPackage
  | { state: "ready"; imported_at: number | null; entries: PluginEntry[] }
  | { state: "codex_marketplace"; name: string; entries: {
      name: string; source: PluginSource; version: string | null;
      policy: { installation: PluginEntry["install_policy"] | null; authentication: PluginEntry["auth_policy"] | null };
    }[] }
  | { state: "marketplace"; name: string; entries: { source: "local" | "github" | "url" | "git_subdir" | "npm" | "archive" | "command"; manifest: ClaudeManifest }[] }
  | { state: "declared"; manifest: ClaudeManifest }
  | { state: "invalid"; problem: PluginImportProblem };

export type PluginCatalogScope = "local" | "curated_remote" | "default_remote";
export type CodexCatalogEntry = Omit<PluginEntry, "version"> & {
  availability: "available" | "disabled_by_admin" | null;
  disabled_reason: "disabled_by_admin" | "plan_not_eligible" | "required_app_unavailable" | "unknown" | null;
  advertised_version: string | null;
  local_version: string | null;
  installed_at: number | null;
  must_show_installation_interstitial: boolean | null;
  install_policy_source: "workspace_setting" | "implicit_canonical_app" | "unknown" | null;
};
export type CodexPluginDetail = { plugin_id: string; skills: { name: string; enabled: boolean }[]; mcp_servers: string[]; hook_events: string[]; local_version: string | null };
export type CodexCatalogProblem = { kind: "consent_required" | "invalid_port" | "connection_unavailable" | "authentication_required" | "timed_out" | "invalid_protocol" | "conflicting_evidence" | "unsupported_method" | "interactive_request" | "too_large" | "duplicate" } | { kind: "rejected"; code: number };
export type CodexSkillEntry = { name: string; scope: "user" | "repo" | "system" | "admin"; enabled: boolean; plugin_id: string | null };
export type CodexCatalogEvidence<T = CodexCatalogEntry> =
  | { state: "ready"; port: number; observed_at: number | null; entries: T[]; partial: boolean }
  | { state: "unavailable"; stage: "connection" | "initialize" | "catalog"; problem: CodexCatalogProblem };

export type McpConnection = "not_started" | "starting" | "connected" | "authentication_required" | "failed" | "cancelled" | "disabled";
export type McpAuthentication = "unknown" | "unsupported" | "not_logged_in" | "bearer_token" | "o_auth";
export type McpTransport = "http" | "stdio" | "unknown";
export type PluginCatalogObservation = { scope: PluginCatalogScope; evidence: CodexCatalogEvidence };

export type CodexMcpEntry = { thread_id: string; server_name: string; environment_id: string | null; result:
  | { state: "missing" }
  | { state: "observed"; connection: McpConnection | null; authentication: McpAuthentication; transport: McpTransport; capabilities_reported: boolean; tools: number | null; resources: number; resource_templates: number };
};

export type SubagentFlag = "waiting_on_approval" | "waiting_on_user_input" | "unknown";
export type SubagentStatus =
  | { type: "not_loaded" | "idle" | "system_error" | "unknown" }
  | { type: "active"; active_flags: SubagentFlag[] };
export type CodexSubagentEntry = {
  id: string;
  parent_thread_id: string;
  session_id: string;
  agent_nickname: string | null;
  agent_role: string | null;
  model_provider: string;
  model: string | null;
  reasoning_effort: string | null;
  ephemeral: boolean;
  status: SubagentStatus;
};
export type CodexSubagentObservation = {
  parent_thread_id: string | null;
  evidence: CodexCatalogEvidence<CodexSubagentEntry>;
};

export type CodexWorkspaceConfiguration<T> = { workspace_root: string; port: number; evidence: CodexCatalogEvidence<T> };
export type CodexWorkspaceCapacity = CodexWorkspaceConfiguration<number>;
export type McpConfiguredEntry = { name: string; enabled: boolean | null; transport: McpTransport; environment_id: string | null };
export type CodexWorkspaceMcpConfig = CodexWorkspaceConfiguration<McpConfiguredEntry>;

export type HeadCheckStatus = "queued" | "in_progress" | "waiting" | "requested" | "pending" | "completed" | "other";
export type HeadCheckConclusion = "success" | "failure" | "cancelled" | "skipped" | "neutral" | "timed_out" | "action_required" | "stale" | "other";
export type HeadCheckObservation =
  | { state: "reported"; partial: boolean; checks: { id: string; app_id: string | null; name: string; status: HeadCheckStatus; conclusion: HeadCheckConclusion | null }[] }
  | { state: "unavailable" };

export type BasePolicy =
  | { state: "reported"; checks: { context: string; app_id: string | null; strict: boolean }[];
      workflows: { repository_id: string; path: string; ref: string | null; sha: string | null }[];
      approvals: number; code_owners: boolean; last_push: boolean; dismiss_stale: boolean; resolve_threads: boolean }
  | { state: "unavailable" | "incomplete" };

export type DesktopSubmission = {
  revision: number; checkout: string; checks_observer: string; builder: string;
  lane: "Feature" | "Performance"; risk: "Routine" | "CriticalCore";
};
export type ReviewPacket = { ticket: string; patch: number[] };
export type DesktopReview =
  | { kind: "assign" | "export"; revision: number }
  | { kind: "import"; revision: number; ticket: string; result: "Accept" | "RequestChanges"; signature: string };
export type QueueHistory = { roles?: {lane: "Feature" | "Performance"; builder: number; reviewer: number | null} } & (
  | { state: "none" | "unreadable" | "stale_head" | "stale_base" | "stale_observation" | "awaiting_review" | "in_review" | "reviewed" | "denied" | "merged" }
  | { state: "checked"; tree: string; platforms: ("Linux" | "MacOs" | "Windows")[] }
  | { state: "withdrawn"; cause: "review" | "hosted_checks" | "approval" | "observation_changed" | null });
export type PullReadiness =
  | { state: "reported"; draft: boolean;
      approval: "approved" | "changes_requested" | "review_required" | "unknown";
      merge: "clean" | "blocked" | "behind" | "dirty" | "unstable" | "has_hooks" | "draft" | "unknown" }
  | { state: "unavailable" };
export type PullIdentityObservation =
  | { state: "ready"; repository: string; number: string; account: string; open: boolean; readiness: PullReadiness; head: string; base: string; base_branch: string; head_tree: string; checks: HeadCheckObservation; rules: BasePolicy }
  | { state: "unavailable"; problem: "consent_required" | "invalid_target" | "unavailable" | "changed_during_read" };

export type McpScope = "global" | "project" | "workspace" | "session";
export type McpDefinition = { transport: "disabled" } | { transport: "http"; url: string; bearer: string | null } | { transport: "stdio"; program: string; args: string[]; process: { mode: "shared"; directory: string | null } | { mode: "isolated" } };
export type ManagedServer = {
  name: string; scope: McpScope; revision: string; transport: McpTransport | null; authenticated: boolean;
  shared_process: boolean; fixed_directory: boolean;
  connection: { id: string; tools: string[]; allowed: string[]; closed: boolean; protocol: string; consumers: number } | null;
};
export type NativeProvider = "codex" | "claude";
export type NativeRun = {
  id: string; prompt: string; provider: NativeProvider; server: string;
  attached_ms: number | null; finished_ms: number | null; code_mode?: "requested" | "exec_reported";
  calls?: { ms: number; tool: string; succeeded: boolean | null }[];
  omitted_calls: number;
  relay_requests?: number;
} & (
  | { state: "running" | "timed_out" | "failed" | "stopped" }
  | { state: "completed"; answer: string; usage?: {
      quality: "aggregate" | "partial";
      input_tokens: number | null; output_tokens: number | null; total_tokens: number | null;
      cache_read_tokens: number | null; cache_write_tokens: number | null;
      reasoning_tokens: number | null; estimated_usd: number | null;
    } }
);
export type McpOperation =
  | { kind: "archive"; consent: true; draft: string; provider: NativeProvider }
  | { kind: "launch"; provider: NativeProvider; id: string; prompt: string; consent: boolean; code_mode: boolean }
  | { kind: "stop"; run: string }
  | { kind: "define"; name: string; scope: McpScope; definition: McpDefinition }
  | { kind: "remove"; name: string; revision: string }
  | { kind: "connect"; name: string; revision: string; consent: boolean }
  | { kind: "disconnect"; id: string }
  | { kind: "grant"; id: string; tools: string[] }
  | { kind: "call"; id: string; tool: string; arguments: Record<string, unknown> }
  | { kind: "cancel"; call: string }
  | { kind: "end" };
export type HistoryRequest = {kind: "browse" | "dismiss"} | {kind:"read" | "cancel"; id:string}
  | {kind:"compress"; id:string; revision:number} | {kind:"set_archived"; id:string; revision:number; archived:boolean};
export type McpAction = { kind: "start"; agent: string } | { kind: "manage"; session: string; operation: McpOperation }
  | { kind:"history"; operation: HistoryRequest };
export type ManagedCall = { id: string; tool: string } & (
  | { state: "running"; completed: number | null; total: number | null }
  | { state: "completed"; succeeded: boolean }
  | { state: "failed"; problem: NonNullable<ManagedMcp["problem"]> }
  | { state: "cancel_requested" }
);
export type ManagedMcp = {
  packing: boolean;
  history: {
    entries: {id:string; agent:string; closed_at:number; archived:boolean; revision:number; runs:number; calls:number; gzip:boolean; original_bytes:number; stored_bytes:number}[];
    unreadable: number; packing: string | null; result: "saved" | "kept_original" | "cancelled" | "failed" | null;
    opened: {id:string; agent:string; draft:string; provider:NativeProvider; transcript:{runs:NativeRun[]; calls:ManagedCall[]}} | null;
  } | null;
  running_by_worktree: Partial<Record<string, number>>;
  sessions: { id: string; agent: string; servers: ManagedServer[]; call: ManagedCall | null; run: NativeRun | null }[];
  problem: "missing_key" | "skill_policy" | "invalid" | "stale" | "denied" | "unavailable" | "timeout" | "limit" | "archive_unavailable" | "archive_busy" | null;
};
export type Snapshot = {
  managed_mcp: ManagedMcp | null;
  codex_catalog: PluginCatalogObservation | null;
  codex_plugin_detail: CodexCatalogEvidence<CodexPluginDetail> | null;
  codex_skills: CodexCatalogEvidence<CodexSkillEntry> | null;
  codex_mcp: CodexCatalogEvidence<CodexMcpEntry> | null;
  codex_subagents: CodexSubagentObservation | null;
  codex_workspace_capacity: CodexWorkspaceCapacity | null;
  codex_mcp_config: CodexWorkspaceMcpConfig | null;
  launchers: LauncherEvidence[];
  skills: SkillInventory | null;
  plugins: PluginInventory | null;
  workspaces: Workspace[];
  closed_worktrees: Pick<Workspace, "root" | "name">[];
  active: string | null;
  active_changes: {
    path: string;
    previous_path: string | null;
    index: FileStatus | null;
    worktree: FileStatus | null;
    conflicted: boolean;
  }[] | null;
  recent_commits: { id: string; committed_at: string; subject: string }[] | null;
  staged_diff: DiffPreview | null;
  staged_path_diff: { row: number; patch: DiffPreview } | null;
  commit_diff: { id: string; patch: DiffPreview } | null;
  active_checkout: { commit: string; tree: string } | null;
  pull_identity: PullIdentityObservation | null;
  review_packet: ReviewPacket | null;
  queue_history: { observed: QueueHistory; observed_revision: number | null; assessment_available: boolean; simulation: QueueHistory; checked_at: number | null; change: "neither" | "observed" | "simulation" | "both" | null } | null;
  active_upstream: { name: string; divergence: { ahead: number; behind: number } | null } | null;
  preferences: Preferences;
  system_language: "english" | "korean";
};
export type Request =
  | { kind: "manage_mcp"; input: { root: string; action: McpAction } }
  | { kind: "snapshot" | "check_launchers" | "clear_plugin_inventory" | "clear_codex_catalog" | "clear_codex_skills" | "clear_codex_mcp" | "clear_codex_subagents" | "clear_codex_workspace_capacity" | "clear_codex_mcp_config" }
  | { kind: "observe_codex_catalog"; port: number; consent: boolean; scope: PluginCatalogScope }
  | { kind: "observe_codex_skills"; port: number; consent: boolean }
  | { kind: "observe_codex_plugin_detail"; input: { port: number; consent: boolean; plugin_id: string } }
  | { kind: "observe_codex_workspace_capacity" | "observe_codex_mcp_config"; input: { port: number; consent: boolean; root: string } }
  | { kind: "observe_codex_subagents"; input: { port: number; consent: boolean; parent_thread_id: string } }
  | { kind: "observe_codex_mcp"; input: { port: number; consent: boolean; thread_id: string; server_name: string; environment_id: string | null } }
  | { kind: "import_plugin_inventory"; input: PluginImportInput }
  | { kind: "scan_skills"; root: string }
  | { kind: "read_skill"; root: string; row: number }
  | { kind: "open"; path: string }
  | { kind: "select" | "refresh" | "close" | "reopen" | "read_staged_diff"; root: string }
  | { kind: "read_staged_path_diff"; root: string; row: number }
  | { kind: "read_commit_diff"; root: string; id: string }
  | { kind: "observe_pull_identity"; input: { root: string; repository: string; number: string; consent: boolean } }
  | { kind: "clear_pull_identity"; root: string }
  | { kind: "submit_queue_candidate"; root: string; submission: DesktopSubmission }
  | { kind: "queue_review"; root: string; action: DesktopReview }
  | { kind: "assess_queue_candidate"; root: string; revision: number }
  | { kind: "audit_pull_history"; root: string }
  | { kind: "save_draft"; root: string; text: string }
  | { kind: "duplicate_session_draft"; root: string; draft: Workspace["session_drafts"][number] }
  | { kind: "create_session_draft" | "rename_session_draft" | "delete_session_draft"; root: string; name: string }
  | { kind: "select_session_draft"; root: string; name: string | null }
  | { kind: "set_preferences"; preferences: Preferences };

declare global {
  interface Window {
    /** Supplied only by the synthetic browser integration test. */
    agentDeskFixture?: (request: Request) => Promise<Snapshot>;
  }
}

export function send(request: Request): Promise<Snapshot> {
  if (isTauri()) return invoke("workspace", { request });
  if (import.meta.env.DEV && window.agentDeskFixture) return window.agentDeskFixture(request);
  return Promise.reject("desktop_unavailable");
}
