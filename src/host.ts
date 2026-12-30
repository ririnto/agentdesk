import { invoke, isTauri } from "@tauri-apps/api/core";

export type Language = "system" | "english" | "korean";
export type Appearance = "system" | "light" | "dark";
export type Preferences = { language: Language; appearance: Appearance };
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

export type Snapshot = {
  codex_on_path: boolean | null;
  codex_launcher_path: string | null;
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
  active_upstream: { name: string; divergence: { ahead: number; behind: number } | null } | null;
  preferences: Preferences;
  system_language: "english" | "korean";
};
export type Request =
  | { kind: "snapshot" | "check_codex" }
  | { kind: "open"; path: string }
  | { kind: "select" | "refresh" | "close" | "reopen" | "read_staged_diff"; root: string }
  | { kind: "read_staged_path_diff"; root: string; row: number }
  | { kind: "read_commit_diff"; root: string; id: string }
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
