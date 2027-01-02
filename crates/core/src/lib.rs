mod codex_catalog;
pub mod execution;
mod git;
pub mod github_evidence;
use github_evidence::{PullIdentityObservation, PullIdentityRequest};
pub mod integration;
mod launchers;
pub mod mcp;
mod plugins;
mod skills;
pub mod synthetic_trials;

pub use codex_catalog::{
    CodexCatalogEntry, CodexCatalogEvidence, CodexCatalogProblem, CodexCatalogStage, CodexMcpEntry,
    CodexPluginDetail, CodexSkillEntry, CodexSkillScope, CodexSubagentEntry,
    CodexSubagentObservation, CodexWorkspaceCapacity, CodexWorkspaceMcpConfig, McpAuthentication,
    McpConfiguredEntry, McpConnection, McpInspection, McpReadRequest, McpTransport,
    PluginCatalogObservation, PluginCatalogScope, PluginDetailReadRequest, SubagentActiveFlag,
    SubagentReadRequest, SubagentStatus, WorkspaceConfigReadRequest,
};
pub use git::{
    Change, CheckoutIdentity, CommitSummary, DiffPreview, Divergence, FileStatus, LinkedWorktree,
    Upstream,
};
use git::{InspectError, Worktree, WorktreeEvidence};
pub use launchers::{Discovery, Launcher, LauncherEvidence};
pub use plugins::{
    AuthPolicy, ImportProblem, InstallPolicy, PluginEntry, PluginImportInput, PluginInventory,
    SourceKind,
};
use serde::{Deserialize, Serialize};
pub use skills::{
    SkillBody, SkillChannel, SkillEntry, SkillEvidence, SkillInventory, SkillInvocationPolicy,
    SkillMetadata, SkillPreview, SkillProblem, SkillRuntime, SkillSource, SourceScan, SourceState,
};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_DRAFT_CHARS: usize = 16_384;
const MAX_DRAFT_NAME_CHARS: usize = 80;
const MAX_ACTIVITY: usize = 40;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    System,
    English,
    Korean,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HardwareAcceleration {
    #[default]
    Auto,
    On,
    Off,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub enum AuditInterval {
    #[default]
    #[serde(rename = "0")]
    Manual,
    #[serde(rename = "1")]
    Minute,
    #[serde(rename = "5")]
    FiveMinutes,
    #[serde(rename = "15")]
    FifteenMinutes,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Preferences {
    pub language: Language,
    pub appearance: Appearance,
    #[serde(default)]
    pub hardware_acceleration: HardwareAcceleration,
    #[serde(default)]
    pub audit_interval: AuditInterval,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogRequest {
    pub port: u16,
    pub consent: bool,
    pub scope: PluginCatalogScope,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Snapshot,
    ManageMcp {
        input: mcp::Management,
    },
    CheckLaunchers,
    ImportPluginInventory {
        input: PluginImportInput,
    },
    ClearPluginInventory,
    ObserveCodexCatalog(CatalogRequest),
    ClearCodexCatalog,
    ObserveCodexPluginDetail {
        input: PluginDetailReadRequest,
    },
    ObserveCodexSkills {
        port: u16,
        consent: bool,
    },
    ClearCodexSkills,
    ObserveCodexMcp {
        input: McpReadRequest,
    },
    ClearCodexMcp,
    ObserveCodexSubagents {
        input: SubagentReadRequest,
    },
    ClearCodexSubagents,
    ObserveCodexWorkspaceCapacity {
        input: WorkspaceConfigReadRequest,
    },
    ClearCodexWorkspaceCapacity,
    ObserveCodexMcpConfig {
        input: WorkspaceConfigReadRequest,
    },
    ClearCodexMcpConfig,
    ScanSkills {
        root: String,
    },
    ReadSkill {
        root: String,
        row: usize,
    },
    Open {
        path: String,
    },
    Reopen {
        root: String,
    },
    Select {
        root: String,
    },
    Close {
        root: String,
    },
    Refresh {
        root: String,
    },
    ReadStagedDiff {
        root: String,
    },
    ReadStagedPathDiff {
        root: String,
        row: usize,
    },
    ReadCommitDiff {
        root: String,
        id: String,
    },
    ObservePullIdentity {
        input: PullIdentityRequest,
    },
    ClearPullIdentity {
        root: String,
    },
    AuditPullHistory {
        root: String,
    },
    SubmitQueueCandidate {
        root: String,
        submission: integration::writer::DesktopSubmission,
    },
    QueueReview {
        root: String,
        action: integration::writer::DesktopReview,
    },
    AssessQueueCandidate {
        root: String,
        revision: usize,
    },
    SaveDraft {
        root: String,
        text: String,
    },
    CreateSessionDraft {
        root: String,
        name: String,
    },
    DuplicateSessionDraft {
        root: String,
        draft: SessionDraft,
    },
    RenameSessionDraft {
        root: String,
        name: String,
    },
    DeleteSessionDraft {
        root: String,
        name: String,
    },
    SelectSessionDraft {
        root: String,
        name: Option<String>,
    },
    SetPreferences {
        preferences: Preferences,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Workspace {
    pub root: String,
    pub name: String,
    pub branch: Option<String>,
    pub changed: usize,
    pub draft: String,
    #[serde(default)]
    closed: bool,
    #[serde(default)]
    pub session_drafts: Vec<SessionDraft>,
    #[serde(default)]
    pub activity: Vec<WorktreeActivity>,
    #[serde(default)]
    pub selected_session_draft: Option<String>,
    #[serde(default)]
    pub linked_worktrees: Vec<LinkedWorktree>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_observation: Option<RepositoryObservation>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct WorktreeActivity {
    pub at: u64,
    pub kind: ActivityKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    WorktreeOpened,
    WorktreeReopened,
    WorktreeClosed,
    DraftSaved,
    DraftCreated,
    DraftDuplicated,
    DraftRenamed,
    DraftDeleted,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct RepositoryObservation {
    pub common_directory: String,
    pub sequence: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct SessionDraft {
    pub name: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
struct SavedState {
    workspaces: Vec<Workspace>,
    active: Option<String>,
    preferences: Preferences,
}

#[derive(Clone, Debug, Serialize)]
pub struct Snapshot {
    pub managed_mcp: Option<mcp::View>,
    pub launchers: Vec<LauncherEvidence>,
    pub skills: Option<SkillInventory>,
    pub plugins: Option<PluginInventory>,
    pub codex_catalog: Option<PluginCatalogObservation>,
    pub codex_plugin_detail: Option<CodexCatalogEvidence<CodexPluginDetail>>,
    pub codex_skills: Option<CodexCatalogEvidence<CodexSkillEntry>>,
    pub codex_mcp: Option<CodexCatalogEvidence<CodexMcpEntry>>,
    pub codex_subagents: Option<CodexSubagentObservation>,
    pub codex_workspace_capacity: Option<CodexWorkspaceCapacity>,
    pub codex_mcp_config: Option<CodexWorkspaceMcpConfig>,
    pub workspaces: Vec<Workspace>,
    pub closed_worktrees: Vec<ClosedWorktree>,
    pub active: Option<String>,
    pub active_changes: Option<Vec<Change>>,
    pub recent_commits: Option<Vec<CommitSummary>>,
    pub active_upstream: Option<Upstream>,
    pub active_checkout: Option<CheckoutIdentity>,
    pub pull_identity: Option<PullIdentityObservation>,
    pub queue_history: Option<integration::writer::HistoryView>,
    pub review_packet: Option<integration::review::Packet>,
    pub staged_diff: Option<DiffPreview>,
    pub staged_path_diff: Option<StagedPathDiff>,
    pub commit_diff: Option<CommitDiff>,
    pub preferences: Preferences,
    pub system_language: Language,
}

#[derive(Clone, Debug, Serialize)]
pub struct ClosedWorktree {
    pub root: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct StagedPathDiff {
    pub row: usize,
    pub patch: DiffPreview,
}

#[derive(Clone, Debug, Serialize)]
pub struct CommitDiff {
    pub id: String,
    pub patch: DiffPreview,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Error {
    InvalidWorktree,
    GitUnavailable,
    UnsupportedPath,
    StatusUnavailable,
    UnknownWorkspace,
    UnknownCommit,
    UnknownStagedPath,
    QueueCandidateUnavailable,
    QueueCandidateStale,
    QueueCandidateConflict,
    QueueReviewUnavailable,
    QueueReviewStale,
    QueueAssessmentPlanUnavailable,
    QueueAssessmentStale,
    QueueAssessmentReview,
    QueueAssessmentHosted,
    QueueAssessmentApproval,
    QueueAssessmentBusy,
    UnknownSkill,
    DraftTooLong,
    InvalidSessionDraftName,
    DuplicateSessionDraft,
    UnknownSessionDraft,
    StorageUnavailable,
}

impl From<InspectError> for Error {
    fn from(error: InspectError) -> Self {
        match error {
            InspectError::GitUnavailable => Self::GitUnavailable,
            InspectError::InvalidWorktree => Self::InvalidWorktree,
            InspectError::UnsupportedPath => Self::UnsupportedPath,
            InspectError::StatusUnavailable => Self::StatusUnavailable,
        }
    }
}

pub struct Desk {
    managed_mcp: Option<mcp::Desktop>,
    launchers: Vec<LauncherEvidence>,
    skills: Option<skills::ScannedSkills>,
    plugins: Option<PluginInventory>,
    codex_catalog: Option<PluginCatalogObservation>,
    codex_plugin_detail: Option<CodexCatalogEvidence<CodexPluginDetail>>,
    codex_skills: Option<CodexCatalogEvidence<CodexSkillEntry>>,
    codex_mcp: Option<CodexCatalogEvidence<CodexMcpEntry>>,
    codex_subagents: Option<CodexSubagentObservation>,
    codex_workspace_capacity: Option<CodexWorkspaceCapacity>,
    codex_mcp_config: Option<CodexWorkspaceMcpConfig>,
    path: PathBuf,
    system_language: Language,
    state: SavedState,
    evidence: HashMap<String, WorktreeEvidence>,
    staged_diff: Option<DiffPreview>,
    staged_path_diff: Option<StagedPathDiff>,
    commit_diff: Option<CommitDiff>,
    pull_identity: Option<PullIdentityObservation>,
    queue_history: Option<integration::writer::HistoryView>,
}

impl Desk {
    pub fn load(directory: &Path, locale: &str) -> Result<Self, Error> {
        let path = directory.join("workspace-v1.json");
        let state = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| Error::StorageUnavailable)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => SavedState::default(),
            Err(_) => return Err(Error::StorageUnavailable),
        };
        let system_language = match locale.split(['-', '_']).next() {
            Some(tag) if tag.eq_ignore_ascii_case("ko") => Language::Korean,
            _ => Language::English,
        };
        Ok(Self {
            managed_mcp: None,
            launchers: launchers::unchecked(),
            skills: None,
            plugins: None,
            codex_catalog: None,
            codex_plugin_detail: None,
            codex_skills: None,
            codex_mcp: None,
            codex_subagents: None,
            codex_workspace_capacity: None,
            codex_mcp_config: None,
            path,
            system_language,
            state,
            evidence: HashMap::new(),
            staged_diff: None,
            staged_path_diff: None,
            commit_diff: None,
            pull_identity: None,
            queue_history: None,
        })
    }

    pub fn dispatch(&mut self, request: Request) -> Result<Snapshot, Error> {
        if let Request::ManageMcp { input } = request {
            let workspace = self
                .state
                .workspaces
                .iter()
                .find(|w| {
                    !w.closed && w.root == input.root && self.state.active.as_ref() == Some(&w.root)
                })
                .ok_or(Error::UnknownWorkspace)?;
            if self.managed_mcp.is_none() {
                self.managed_mcp = Some(
                    mcp::Desktop::new(self.path.with_file_name("sessions-v1"))
                        .map_err(|_| Error::StorageUnavailable)?,
                );
            }
            let result =
                self.managed_mcp
                    .as_mut()
                    .unwrap()
                    .apply(workspace, input.action, &self.launchers);
            let mut snapshot = self.snapshot();
            if let Some(ref mut view) = snapshot.managed_mcp {
                view.problem = result.err();
            }
            return Ok(snapshot);
        }
        if matches!(request, Request::Snapshot) {
            if let Some(managed) = &mut self.managed_mcp {
                managed.archive.poll();
            }
            return Ok(self.snapshot());
        }
        if matches!(request, Request::CheckLaunchers) {
            self.launchers = launchers::discover(std::env::var_os("PATH").as_deref());
            return Ok(self.snapshot());
        }
        if let Request::ImportPluginInventory { input } = &request {
            self.plugins = Some(plugins::import_input(input));
            return Ok(self.snapshot());
        }
        if matches!(request, Request::ClearPluginInventory) {
            self.plugins = None;
            return Ok(self.snapshot());
        }
        if let Request::ObserveCodexCatalog(CatalogRequest {
            port,
            consent,
            scope,
        }) = request
        {
            self.codex_catalog = Some(PluginCatalogObservation {
                scope,
                evidence: codex_catalog::observe(port, consent, scope),
            });
            self.codex_plugin_detail = None;
            return Ok(self.snapshot());
        }
        if matches!(request, Request::ClearCodexCatalog) {
            self.codex_catalog = None;
            self.codex_plugin_detail = None;
            return Ok(self.snapshot());
        }
        if let Request::ObserveCodexPluginDetail { input } = &request {
            let detail = codex_catalog::observe_plugin_detail(input, self.codex_catalog.as_ref());
            if match &detail {
                CodexCatalogEvidence::Ready { entries, .. } => entries.is_empty(),
                CodexCatalogEvidence::Unavailable { problem, .. } => matches!(
                    problem,
                    CodexCatalogProblem::ConflictingEvidence | CodexCatalogProblem::Duplicate
                ),
            } {
                self.codex_catalog = None;
            }
            self.codex_plugin_detail = Some(detail);
            return Ok(self.snapshot());
        }
        if let Request::ObserveCodexSkills { port, consent } = &request {
            self.codex_skills = Some(codex_catalog::observe_skills(*port, *consent));
            return Ok(self.snapshot());
        }
        if matches!(request, Request::ClearCodexSkills) {
            self.codex_skills = None;
            return Ok(self.snapshot());
        }
        if let Request::ObserveCodexMcp { input } = &request {
            self.codex_mcp = Some(codex_catalog::observe_mcp(
                input.port,
                input.consent,
                &input.thread_id,
                &input.server_name,
                input.environment_id.as_deref(),
            ));
            return Ok(self.snapshot());
        }
        if matches!(request, Request::ClearCodexMcp) {
            self.codex_mcp = None;
            return Ok(self.snapshot());
        }
        if let Request::ObserveCodexSubagents { input } = &request {
            let evidence = codex_catalog::observe_subagents(input);
            self.codex_subagents = Some(CodexSubagentObservation {
                parent_thread_id: matches!(&evidence, CodexCatalogEvidence::Ready { .. })
                    .then(|| input.parent_thread_id.clone()),
                evidence,
            });
            return Ok(self.snapshot());
        }
        if matches!(request, Request::ClearCodexSubagents) {
            self.codex_subagents = None;
            return Ok(self.snapshot());
        }
        if let Request::ObserveCodexWorkspaceCapacity { input }
        | Request::ObserveCodexMcpConfig { input } = &request
            && (self.state.active.as_ref() != Some(&input.root)
                || !self
                    .state
                    .workspaces
                    .iter()
                    .any(|item| item.root == input.root && !item.closed))
        {
            return Err(Error::UnknownWorkspace);
        }
        if let Request::ObserveCodexWorkspaceCapacity { input } = &request {
            self.codex_workspace_capacity = Some(CodexWorkspaceCapacity {
                workspace_root: input.root.clone(),
                port: input.port,
                evidence: codex_catalog::observe_workspace_capacity(
                    input.port,
                    input.consent,
                    &input.root,
                ),
            });
            return Ok(self.snapshot());
        }
        if matches!(request, Request::ClearCodexWorkspaceCapacity) {
            self.codex_workspace_capacity = None;
            return Ok(self.snapshot());
        }
        if let Request::ObserveCodexMcpConfig { input } = &request {
            self.codex_mcp_config = Some(CodexWorkspaceMcpConfig {
                workspace_root: input.root.clone(),
                port: input.port,
                evidence: codex_catalog::observe_mcp_config(input.port, input.consent, &input.root),
            });
            return Ok(self.snapshot());
        }
        if matches!(request, Request::ClearCodexMcpConfig) {
            self.codex_mcp_config = None;
            return Ok(self.snapshot());
        }
        if let Request::ScanSkills { root } = &request {
            if self.state.active.as_ref() != Some(root)
                || !self
                    .state
                    .workspaces
                    .iter()
                    .any(|item| &item.root == root && !item.closed)
            {
                return Err(Error::UnknownWorkspace);
            }
            self.skills = Some(skills::scan(root));
            return Ok(self.snapshot());
        }
        if let Request::ReadSkill { root, row } = &request {
            if self.state.active.as_ref() != Some(root) {
                return Err(Error::UnknownWorkspace);
            }
            let inventory = self
                .skills
                .as_mut()
                .filter(|scanned| &scanned.inventory.root == root)
                .ok_or(Error::UnknownSkill)?;
            let entry = inventory
                .inventory
                .entries
                .get(*row)
                .ok_or(Error::UnknownSkill)?;
            let body = inventory.read_body(entry);
            inventory.inventory.preview = Some(SkillPreview { row: *row, body });
            return Ok(self.snapshot());
        }
        if let Request::ReadStagedDiff { root } = &request {
            if self.state.active.as_ref() != Some(root) {
                return Err(Error::UnknownWorkspace);
            }
            self.staged_diff = Some(git::staged_diff(root));
            return Ok(self.snapshot());
        }
        if let Request::ReadStagedPathDiff { root, row } = &request {
            if self.state.active.as_ref() != Some(root) {
                return Err(Error::UnknownWorkspace);
            }
            let change = self
                .evidence
                .get(root)
                .and_then(|entry| entry.changes.get(*row))
                .filter(|change| change.index.is_some() && !change.conflicted)
                .ok_or(Error::UnknownStagedPath)?;
            self.staged_path_diff = Some(StagedPathDiff {
                row: *row,
                patch: git::staged_path_diff(root, change),
            });
            return Ok(self.snapshot());
        }
        if let Request::ReadCommitDiff { root, id } = &request {
            if self.state.active.as_ref() != Some(root) {
                return Err(Error::UnknownWorkspace);
            }
            let commit = self
                .evidence
                .get(root)
                .and_then(|entry| entry.recent_commits.as_ref())
                .and_then(|commits| commits.iter().find(|commit| &commit.id == id))
                .ok_or(Error::UnknownCommit)?;
            self.commit_diff = Some(CommitDiff {
                id: id.clone(),
                patch: git::commit_diff(root, &commit.oid),
            });
            return Ok(self.snapshot());
        }
        if let Request::ObservePullIdentity {
            input: PullIdentityRequest { root, .. },
        }
        | Request::AuditPullHistory { root } = &request
        {
            if self.state.active.as_ref() != Some(root) {
                return Err(Error::UnknownWorkspace);
            }
            if let Request::ObservePullIdentity { input } = &request {
                self.pull_identity = Some(github_evidence::observe_pull_identity(input));
                self.queue_history = None;
            }
            self.queue_history = match (&self.pull_identity, self.path.parent()) {
                (Some(PullIdentityObservation::Ready(pull)), Some(profile)) => {
                    Some(integration::writer::HistoryView::read(
                        profile,
                        pull,
                        self.queue_history.as_ref(),
                        Some(Path::new(root)),
                    ))
                }
                _ => None,
            };
            return Ok(self.snapshot());
        }
        if let Request::AssessQueueCandidate { root, revision } = &request {
            return self.assess_queue_candidate(
                root,
                *revision,
                github_evidence::github_get,
                github_evidence::verified::attested,
            );
        }
        if let Request::QueueReview { root, action } = &request {
            return self.queue_review(root, action, github_evidence::github_get);
        }
        if let Request::SubmitQueueCandidate { root, submission } = &request {
            return self.submit_queue_candidate(root, submission, github_evidence::github_get);
        }
        if let Request::ClearPullIdentity { root } = &request {
            if self.state.active.as_ref() != Some(root) {
                return Err(Error::UnknownWorkspace);
            }
            self.pull_identity = None;
            self.queue_history = None;
            return Ok(self.snapshot());
        }
        let reopens_saved = matches!(&request, Request::Reopen { .. });
        let refreshes_active = reopens_saved
            || matches!(&request, Request::Open { .. })
            || matches!(&request, Request::Refresh { root } if self.state.active.as_ref() == Some(root));
        let mut next = self.state.clone();
        let mut evidence = None;
        match request {
            Request::Snapshot
            | Request::ManageMcp { .. }
            | Request::CheckLaunchers
            | Request::ImportPluginInventory { .. }
            | Request::ClearPluginInventory
            | Request::ObserveCodexCatalog(_)
            | Request::ClearCodexCatalog
            | Request::ObserveCodexPluginDetail { .. }
            | Request::ObserveCodexSkills { .. }
            | Request::ClearCodexSkills
            | Request::ObserveCodexMcp { .. }
            | Request::ClearCodexMcp
            | Request::ObserveCodexSubagents { .. }
            | Request::ClearCodexSubagents
            | Request::ObserveCodexWorkspaceCapacity { .. }
            | Request::ClearCodexWorkspaceCapacity
            | Request::ObserveCodexMcpConfig { .. }
            | Request::ClearCodexMcpConfig
            | Request::ScanSkills { .. }
            | Request::ReadSkill { .. }
            | Request::ReadStagedDiff { .. }
            | Request::ReadStagedPathDiff { .. }
            | Request::ReadCommitDiff { .. }
            | Request::ObservePullIdentity { .. }
            | Request::AuditPullHistory { .. }
            | Request::SubmitQueueCandidate { .. }
            | Request::QueueReview { .. }
            | Request::AssessQueueCandidate { .. }
            | Request::ClearPullIdentity { .. } => {
                unreachable!()
            }
            Request::Open { path } | Request::Reopen { root: path } => {
                if path.trim().is_empty() {
                    return Err(Error::InvalidWorktree);
                }
                if reopens_saved && !next.workspaces.iter().any(|item| item.root == path) {
                    return Err(Error::UnknownWorkspace);
                }
                let inspected = Worktree::inspect(Path::new(&path))?;
                if reopens_saved && inspected.root != path {
                    return Err(Error::UnknownWorkspace);
                }
                let root = inspected.root.clone();
                let observation =
                    next.repository_observation(inspected.common_directory.as_deref());
                if let Some(existing) = next.workspaces.iter_mut().find(|item| item.root == root) {
                    existing.update_activity_repository(observation.as_ref(), existing.closed);
                    existing.closed = false;
                    existing.branch = inspected.branch;
                    existing.changed = inspected.changed;
                    existing.linked_worktrees = inspected.linked_worktrees;
                    existing.repository_observation = observation;
                } else {
                    let mut workspace = Workspace {
                        name: inspected.name().to_owned(),
                        root: inspected.root,
                        branch: inspected.branch,
                        changed: inspected.changed,
                        draft: String::new(),
                        closed: false,
                        session_drafts: Vec::new(),
                        activity: Vec::new(),
                        selected_session_draft: None,
                        linked_worktrees: inspected.linked_worktrees,
                        repository_observation: observation,
                    };
                    workspace.record_activity(ActivityKind::WorktreeOpened);
                    next.workspaces.push(workspace);
                }
                evidence = Some((root.clone(), inspected.evidence));
                next.active = Some(root);
            }
            Request::Select { root } => {
                next.workspace_mut(&root)?;
                next.active = Some(root);
            }
            Request::Close { root } => {
                let workspace = next.workspace_mut(&root)?;
                workspace.closed = true;
                workspace.record_activity(ActivityKind::WorktreeClosed);
                if next.active.as_ref() == Some(&root) {
                    next.active = next
                        .workspaces
                        .iter()
                        .find(|item| !item.closed)
                        .map(|item| item.root.clone());
                }
            }
            Request::Refresh { root } => {
                next.workspace_mut(&root)?;
                let inspected = Worktree::inspect(Path::new(&root))?;
                if inspected.root != root {
                    return Err(Error::UnknownWorkspace);
                }
                let observation =
                    next.repository_observation(inspected.common_directory.as_deref());
                let existing = next.workspace_mut(&root)?;
                existing.update_activity_repository(observation.as_ref(), false);
                existing.branch = inspected.branch;
                existing.changed = inspected.changed;
                existing.linked_worktrees = inspected.linked_worktrees;
                existing.repository_observation = observation;
                evidence = Some((root, inspected.evidence));
            }
            Request::SaveDraft { root, text } => {
                let workspace = next.workspace_mut(&root)?;
                if workspace.set_current_draft(text)? {
                    workspace.record_activity(ActivityKind::DraftSaved);
                }
            }
            Request::CreateSessionDraft { root, name } => {
                let workspace = next.workspace_mut(&root)?;
                let name = workspace.validated_draft_name(&name, None)?;
                workspace.session_drafts.push(SessionDraft {
                    name: name.clone(),
                    text: String::new(),
                });
                workspace.selected_session_draft = Some(name);
                workspace.record_activity(ActivityKind::DraftCreated);
            }
            Request::DuplicateSessionDraft { root, mut draft } => {
                let workspace = next.workspace_mut(&root)?;
                let name = workspace.validated_draft_name(&draft.name, None)?;
                workspace.set_current_draft(draft.text.clone())?;
                draft.name = name.clone();
                workspace.session_drafts.push(draft);
                workspace.selected_session_draft = Some(name);
                workspace.record_activity(ActivityKind::DraftDuplicated);
            }
            Request::RenameSessionDraft { root, name } => {
                let workspace = next.workspace_mut(&root)?;
                let selected = workspace
                    .selected_session_draft
                    .as_deref()
                    .ok_or(Error::UnknownSessionDraft)?;
                let name = workspace.validated_draft_name(&name, Some(selected))?;
                let draft = workspace
                    .session_drafts
                    .iter_mut()
                    .find(|draft| draft.name == selected)
                    .ok_or(Error::UnknownSessionDraft)?;
                if draft.name != name {
                    draft.name = name.clone();
                    workspace.selected_session_draft = Some(name);
                    workspace.record_activity(ActivityKind::DraftRenamed);
                }
            }
            Request::DeleteSessionDraft { root, name } => {
                let workspace = next.workspace_mut(&root)?;
                if workspace.selected_session_draft.as_deref() != Some(name.as_str()) {
                    return Err(Error::UnknownSessionDraft);
                }
                let index = workspace
                    .session_drafts
                    .iter()
                    .position(|draft| draft.name == name)
                    .ok_or(Error::UnknownSessionDraft)?;
                workspace.session_drafts.remove(index);
                workspace.selected_session_draft = None;
                workspace.record_activity(ActivityKind::DraftDeleted);
            }
            Request::SelectSessionDraft { root, name } => {
                let workspace = next.workspace_mut(&root)?;
                if let Some(ref name) = name
                    && !workspace
                        .session_drafts
                        .iter()
                        .any(|draft| &draft.name == name)
                {
                    return Err(Error::UnknownSessionDraft);
                }
                workspace.selected_session_draft = name;
            }
            Request::SetPreferences { preferences } => next.preferences = preferences,
        }
        let switched_worktree = next.active != self.state.active;
        if next != self.state {
            persist(&self.path, &next).map_err(|_| Error::StorageUnavailable)?;
            if let Some(managed) = &mut self.managed_mcp {
                if switched_worktree {
                    managed.archive.forget();
                }
                managed.retain_open(&next.workspaces);
            }
            self.state = next;
        }
        if switched_worktree {
            self.skills = None;
        }
        if refreshes_active || switched_worktree {
            self.staged_diff = None;
            self.staged_path_diff = None;
            self.commit_diff = None;
            self.pull_identity = None;
            self.queue_history = None;
        }
        if let Some((root, evidence)) = evidence {
            self.evidence.insert(root, evidence);
        }
        Ok(self.snapshot())
    }

    fn submit_queue_candidate(
        &mut self,
        root: &str,
        submission: &integration::writer::DesktopSubmission,
        get: impl FnMut(&str) -> Result<Vec<u8>, github_evidence::EvidenceError>,
    ) -> Result<Snapshot, Error> {
        use integration::{
            Rejection,
            writer::{Block, Writer},
        };
        if self.state.active.as_deref() != Some(root) {
            return Err(Error::UnknownWorkspace);
        }
        let Some(PullIdentityObservation::Ready(pull)) = &self.pull_identity else {
            return Err(Error::QueueCandidateUnavailable);
        };
        let profile = self.path.parent().ok_or(Error::StorageUnavailable)?;
        let input = PullIdentityRequest {
            root: root.to_owned(),
            repository: pull.repository.clone(),
            number: pull.number.clone(),
            consent: true,
        };
        let result = Writer::submit_desktop_with(profile, &input, pull, submission, get);
        if matches!(result, Err(Block::Changed)) {
            self.pull_identity = None;
            self.queue_history = None;
        } else {
            self.queue_history = Some(integration::writer::HistoryView::read(
                profile,
                pull,
                self.queue_history.as_ref(),
                Some(Path::new(root)),
            ));
        }
        result.map_err(|problem| match problem {
            Block::Storage => Error::StorageUnavailable,
            Block::Changed | Block::Queue(Rejection::StaleRevision) => Error::QueueCandidateStale,
            Block::Queue(Rejection::CandidateInUse) => Error::QueueCandidateConflict,
            _ => Error::QueueCandidateUnavailable,
        })?;
        Ok(self.snapshot())
    }

    fn assess_queue_candidate(
        &mut self,
        root: &str,
        revision: usize,
        get: impl FnMut(&str) -> Result<Vec<u8>, github_evidence::EvidenceError>,
        attest: impl FnMut(&github_evidence::verified::JobBinding) -> bool,
    ) -> Result<Snapshot, Error> {
        use integration::{
            Rejection,
            writer::{Block, HistoryView, Writer},
        };
        if self.state.active.as_deref() != Some(root) {
            return Err(Error::UnknownWorkspace);
        }
        let Some(PullIdentityObservation::Ready(pull)) = &self.pull_identity else {
            return Err(Error::QueueAssessmentStale);
        };
        let profile = self.path.parent().ok_or(Error::StorageUnavailable)?;
        let input = PullIdentityRequest {
            root: root.to_owned(),
            repository: pull.repository.clone(),
            number: pull.number.clone(),
            consent: true,
        };
        let result = Writer::desktop_assessment_with(profile, &input, pull, revision, get, attest);
        self.queue_history = Some(HistoryView::read(
            profile,
            pull,
            self.queue_history.as_ref(),
            Some(Path::new(root)),
        ));
        result.map_err(|problem| match problem {
            Block::Storage => Error::StorageUnavailable,
            Block::Plan => Error::QueueAssessmentPlanUnavailable,
            Block::Changed | Block::Queue(Rejection::StaleRevision) => Error::QueueAssessmentStale,
            Block::Queue(Rejection::IntegrationBusy) => Error::QueueAssessmentBusy,
            Block::Checks(_) => Error::QueueAssessmentHosted,
            Block::Approval => Error::QueueAssessmentApproval,
            _ => Error::QueueAssessmentReview,
        })?;
        Ok(self.snapshot())
    }

    fn queue_review(
        &mut self,
        root: &str,
        action: &integration::writer::DesktopReview,
        get: impl FnMut(&str) -> Result<Vec<u8>, github_evidence::EvidenceError>,
    ) -> Result<Snapshot, Error> {
        use integration::{
            Rejection,
            writer::{Block, HistoryView, Writer},
        };
        if self.state.active.as_deref() != Some(root) {
            return Err(Error::UnknownWorkspace);
        }
        let Some(PullIdentityObservation::Ready(pull)) = &self.pull_identity else {
            return Err(Error::QueueReviewUnavailable);
        };
        let profile = self.path.parent().ok_or(Error::StorageUnavailable)?;
        let input = PullIdentityRequest {
            root: root.to_owned(),
            repository: pull.repository.clone(),
            number: pull.number.clone(),
            consent: true,
        };
        let result = Writer::desktop_review_with(profile, &input, pull, action, get);
        if matches!(result, Err(Block::Changed)) {
            self.pull_identity = None;
            self.queue_history = None;
        } else {
            self.queue_history = Some(HistoryView::read(
                profile,
                pull,
                self.queue_history.as_ref(),
                Some(Path::new(root)),
            ));
        }
        let packet = result.map_err(|problem| match problem {
            Block::Storage => Error::StorageUnavailable,
            Block::Changed | Block::Queue(Rejection::StaleRevision) => Error::QueueReviewStale,
            _ => Error::QueueReviewUnavailable,
        })?;
        let mut snapshot = self.snapshot();
        snapshot.review_packet = packet;
        Ok(snapshot)
    }

    fn snapshot(&self) -> Snapshot {
        let evidence = self
            .state
            .active
            .as_ref()
            .and_then(|root| self.evidence.get(root));
        Snapshot {
            managed_mcp: self
                .managed_mcp
                .as_ref()
                .zip(self.state.active.as_deref())
                .map(|(managed, root)| managed.view(root)),
            launchers: self.launchers.clone(),
            skills: self
                .skills
                .as_ref()
                .map(|scanned| scanned.inventory.clone()),
            plugins: self.plugins.clone(),
            codex_catalog: self.codex_catalog.clone(),
            codex_plugin_detail: self.codex_plugin_detail.clone(),
            codex_skills: self.codex_skills.clone(),
            codex_mcp: self.codex_mcp.clone(),
            codex_subagents: self.codex_subagents.clone(),
            codex_workspace_capacity: self
                .codex_workspace_capacity
                .as_ref()
                .filter(|capacity| self.state.active.as_ref() == Some(&capacity.workspace_root))
                .cloned(),
            codex_mcp_config: self
                .codex_mcp_config
                .as_ref()
                .filter(|configuration| {
                    self.state.active.as_ref() == Some(&configuration.workspace_root)
                })
                .cloned(),
            workspaces: self
                .state
                .workspaces
                .iter()
                .filter(|item| !item.closed)
                .cloned()
                .collect(),
            closed_worktrees: self
                .state
                .workspaces
                .iter()
                .filter(|item| item.closed)
                .map(|item| ClosedWorktree {
                    root: item.root.clone(),
                    name: item.name.clone(),
                })
                .collect(),
            active: self.state.active.clone(),
            active_changes: evidence.map(|entry| entry.changes.clone()),
            recent_commits: evidence.and_then(|entry| entry.recent_commits.clone()),
            active_upstream: evidence.and_then(|entry| entry.upstream.clone()),
            active_checkout: evidence.and_then(|entry| entry.checkout.clone()),
            pull_identity: self.pull_identity.clone(),
            queue_history: self.queue_history.clone(),
            review_packet: None,
            staged_diff: self.staged_diff.clone(),
            staged_path_diff: self.staged_path_diff.clone(),
            commit_diff: self.commit_diff.clone(),
            preferences: self.state.preferences.clone(),
            system_language: self.system_language,
        }
    }
}

impl Workspace {
    fn update_activity_repository(
        &mut self,
        observed: Option<&RepositoryObservation>,
        reopened: bool,
    ) {
        if let Some((previous, current)) = self.repository_observation.as_ref().zip(observed)
            && previous.common_directory != current.common_directory
        {
            self.activity.clear();
            self.record_activity(ActivityKind::WorktreeOpened);
        } else if reopened {
            self.record_activity(ActivityKind::WorktreeReopened);
        }
    }

    fn record_activity(&mut self, kind: ActivityKind) {
        if let Ok(at) = SystemTime::now().duration_since(UNIX_EPOCH) {
            self.activity.push(WorktreeActivity {
                at: at.as_secs(),
                kind,
            });
            let excess = self.activity.len().saturating_sub(MAX_ACTIVITY);
            self.activity.drain(..excess);
        }
    }

    fn set_current_draft(&mut self, text: String) -> Result<bool, Error> {
        if text.chars().take(MAX_DRAFT_CHARS + 1).count() > MAX_DRAFT_CHARS {
            return Err(Error::DraftTooLong);
        }
        let current = if let Some(name) = &self.selected_session_draft {
            &mut self
                .session_drafts
                .iter_mut()
                .find(|draft| &draft.name == name)
                .ok_or(Error::UnknownSessionDraft)?
                .text
        } else {
            &mut self.draft
        };
        let changed = *current != text;
        *current = text;
        Ok(changed)
    }

    fn validated_draft_name(&self, name: &str, replacing: Option<&str>) -> Result<String, Error> {
        let name = name.trim();
        if name.is_empty()
            || name.chars().take(MAX_DRAFT_NAME_CHARS + 1).count() > MAX_DRAFT_NAME_CHARS
            || name.chars().any(char::is_control)
        {
            return Err(Error::InvalidSessionDraftName);
        }
        if self.session_drafts.iter().any(|draft| {
            Some(draft.name.as_str()) != replacing && draft.name.eq_ignore_ascii_case(name)
        }) {
            return Err(Error::DuplicateSessionDraft);
        }
        Ok(name.to_owned())
    }
}

impl SavedState {
    fn repository_observation(&self, directory: Option<&str>) -> Option<RepositoryObservation> {
        let common_directory = directory?.to_owned();
        let sequence = self
            .workspaces
            .iter()
            .filter_map(|item| item.repository_observation.as_ref())
            .map(|item| item.sequence)
            .max()
            .unwrap_or_default()
            .saturating_add(1);
        Some(RepositoryObservation {
            common_directory,
            sequence,
        })
    }

    fn workspace_mut(&mut self, root: &str) -> Result<&mut Workspace, Error> {
        self.workspaces
            .iter_mut()
            .find(|item| item.root == root && !item.closed)
            .ok_or(Error::UnknownWorkspace)
    }
}

fn persist(path: &Path, state: &impl Serialize) -> std::io::Result<()> {
    let file = stage(path, |file| {
        serde_json::to_writer(&mut *file, state)?;
        file.write_all(b"\n")
    })?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

// External acceptance requires a durable name binding, not merely a synced temporary inode.
fn persist_durable(path: &Path, state: &impl Serialize) -> std::io::Result<()> {
    persist_durable_with(path, state, sync_namespace)
}

fn persist_durable_with(
    path: &Path,
    state: &impl Serialize,
    mut barrier: impl FnMut(&Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    barrier(path)?;
    persist(path, state)?;
    barrier(path)
}

#[cfg(unix)]
fn sync_namespace(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let parent = path
        .parent()
        .ok_or(std::io::ErrorKind::InvalidInput)?
        .canonicalize()?;
    let device = fs::metadata(&parent)?.dev();
    for ancestor in parent.ancestors() {
        let directory = fs::File::open(ancestor)?;
        let metadata = directory.metadata()?;
        if metadata.dev() != device {
            break;
        }
        if !metadata.is_dir() {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        directory.sync_all()?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn sync_namespace(_: &Path) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

fn stage(
    path: &Path,
    write: impl FnOnce(&mut fs::File) -> std::io::Result<()>,
) -> std::io::Result<tempfile::NamedTempFile> {
    let directory = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(directory)?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    write(file.as_file_mut())?;
    file.as_file().sync_all()?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn worktree(directory: &Path, name: &str) -> PathBuf {
        let path = directory.join(name);
        let status = Command::new("git")
            .args(["init", "--quiet", "--initial-branch", "main"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        path
    }

    #[test]
    fn retains_recent_activity_for_the_correct_worktree_after_restart() {
        let fixture = tempfile::tempdir().unwrap();
        let state = fixture.path().join("state");
        let mut desk = Desk::load(&state, "en").unwrap();
        let atlas = worktree(fixture.path(), "atlas");
        let orbit = worktree(fixture.path(), "orbit");
        let atlas = desk
            .dispatch(Request::Open {
                path: atlas.to_str().unwrap().into(),
            })
            .unwrap()
            .active
            .unwrap();
        let orbit = desk
            .dispatch(Request::Open {
                path: orbit.to_str().unwrap().into(),
            })
            .unwrap()
            .active
            .unwrap();
        let request = Request::SaveDraft {
            root: atlas.clone(),
            text: String::new(),
        };
        let unchanged = desk.dispatch(request).unwrap();
        assert_eq!(
            unchanged
                .workspaces
                .iter()
                .find(|item| item.root == atlas)
                .unwrap()
                .activity
                .len(),
            1
        );
        for i in 0..MAX_ACTIVITY {
            let request = Request::SaveDraft {
                root: atlas.clone(),
                text: format!("Draft content {i}"),
            };
            desk.dispatch(request).unwrap();
        }
        desk.dispatch(Request::SaveDraft {
            root: atlas.clone(),
            text: format!("Draft content {}", MAX_ACTIVITY - 1),
        })
        .unwrap();
        desk.dispatch(Request::Close {
            root: atlas.clone(),
        })
        .unwrap();
        drop(desk);

        let mut restored = Desk::load(&state, "en").unwrap();
        let snapshot = restored
            .dispatch(Request::Reopen {
                root: atlas.clone(),
            })
            .unwrap();
        let history = &snapshot
            .workspaces
            .iter()
            .find(|item| item.root == atlas)
            .unwrap()
            .activity;
        assert_eq!(history.len(), MAX_ACTIVITY);
        assert!(
            history[..MAX_ACTIVITY - 2]
                .iter()
                .all(|event| event.kind == ActivityKind::DraftSaved)
        );
        assert_eq!(history[MAX_ACTIVITY - 2].kind, ActivityKind::WorktreeClosed);
        assert_eq!(
            history[MAX_ACTIVITY - 1].kind,
            ActivityKind::WorktreeReopened
        );
        let events = serde_json::to_string(history).unwrap();
        assert!(!events.contains("Draft content"));
        let other = &snapshot
            .workspaces
            .iter()
            .find(|item| item.root == orbit)
            .unwrap()
            .activity;
        assert_eq!(other.len(), 1);
        assert_eq!(other[0].kind, ActivityKind::WorktreeOpened);
    }

    #[test]
    fn loads_a_workspace_saved_before_linked_worktree_discovery() {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("workspace-v1.json"),
            r#"{"workspaces":[{"root":"atlas","name":"atlas","branch":"main","changed":0,"draft":"Keep this draft."}],"active":"atlas"}"#,
        )
        .unwrap();

        let snapshot = Desk::load(root.path(), "en")
            .unwrap()
            .dispatch(Request::Snapshot)
            .unwrap();
        assert_eq!(snapshot.workspaces[0].draft, "Keep this draft.");
        assert!(snapshot.workspaces[0].linked_worktrees.is_empty());
        assert!(snapshot.workspaces[0].repository_observation.is_none());
    }

    #[test]
    fn imports_and_clears_unverified_plugin_inventory_without_persisting_it() {
        let home = tempfile::tempdir().unwrap();
        let state = home.path().join("state");
        let mut desk = Desk::load(&state, "en").unwrap();
        let document = r#"{"installed":[{"pluginId":"fixture@market","name":"fixture","marketplaceName":"market","version":null,"installed":true,"enabled":false,"source":{"source":"local","path":"/private/not-read"},"installPolicy":"AVAILABLE","authPolicy":"ON_USE"}],"available":[]}"#;
        let imported = desk
            .dispatch(Request::ImportPluginInventory {
                input: PluginImportInput::Ready {
                    document: document.into(),
                },
            })
            .unwrap();
        assert!(
            matches!(imported.plugins, Some(PluginInventory::Ready { entries, .. }) if entries.len() == 1 && entries[0].name == "fixture")
        );
        assert!(!state.join("workspace-v1.json").exists());
        assert!(
            Desk::load(&state, "en")
                .unwrap()
                .dispatch(Request::Snapshot)
                .unwrap()
                .plugins
                .is_none()
        );
        for (input, problem) in [
            (
                PluginImportInput::Ready {
                    document: "{".into(),
                },
                ImportProblem::Invalid,
            ),
            (PluginImportInput::TooLarge, ImportProblem::TooLarge),
            (PluginImportInput::ReadFailed, ImportProblem::ReadFailed),
        ] {
            let ready = desk
                .dispatch(Request::ImportPluginInventory {
                    input: PluginImportInput::Ready {
                        document: document.into(),
                    },
                })
                .unwrap();
            assert!(matches!(ready.plugins, Some(PluginInventory::Ready { .. })));
            let replaced = desk
                .dispatch(Request::ImportPluginInventory { input })
                .unwrap();
            assert_eq!(replaced.plugins, Some(PluginInventory::Invalid { problem }));
        }
        assert!(
            desk.dispatch(Request::ClearPluginInventory)
                .unwrap()
                .plugins
                .is_none()
        );
    }

    #[test]
    fn workspace_configuration_is_scoped_to_the_active_workspace_and_not_persisted() {
        let home = tempfile::tempdir().unwrap();
        let state = home.path().join("state");
        let atlas = worktree(home.path(), "atlas");
        let orbit = worktree(home.path(), "orbit");
        let mut desk = Desk::load(&state, "en").unwrap();
        let root = desk
            .dispatch(Request::Open {
                path: atlas.to_string_lossy().into(),
            })
            .unwrap()
            .active
            .unwrap();
        let observation = desk
            .dispatch(Request::ObserveCodexWorkspaceCapacity {
                input: WorkspaceConfigReadRequest {
                    root: root.clone(),
                    port: 1,
                    consent: false,
                },
            })
            .unwrap()
            .codex_workspace_capacity
            .unwrap();
        assert_eq!(observation.workspace_root, root);
        assert!(matches!(
            observation.evidence,
            CodexCatalogEvidence::Unavailable {
                problem: CodexCatalogProblem::ConsentRequired,
                ..
            }
        ));
        let mcp = desk
            .dispatch(Request::ObserveCodexMcpConfig {
                input: WorkspaceConfigReadRequest {
                    root: root.clone(),
                    port: 1,
                    consent: false,
                },
            })
            .unwrap()
            .codex_mcp_config
            .unwrap();
        assert_eq!(mcp.workspace_root, root);
        assert!(matches!(
            mcp.evidence,
            CodexCatalogEvidence::Unavailable {
                problem: CodexCatalogProblem::ConsentRequired,
                ..
            }
        ));
        let switched = desk
            .dispatch(Request::Open {
                path: orbit.to_string_lossy().into(),
            })
            .unwrap();
        assert!(switched.codex_workspace_capacity.is_none());
        assert!(switched.codex_mcp_config.is_none());
        let rejected = || WorkspaceConfigReadRequest {
            root: root.clone(),
            port: 1,
            consent: true,
        };
        for request in [
            Request::ObserveCodexWorkspaceCapacity { input: rejected() },
            Request::ObserveCodexMcpConfig { input: rejected() },
        ] {
            assert_eq!(desk.dispatch(request).unwrap_err(), Error::UnknownWorkspace);
        }
        let reopened = Desk::load(&state, "en")
            .unwrap()
            .dispatch(Request::Snapshot)
            .unwrap();
        assert!(reopened.codex_workspace_capacity.is_none());
        assert!(reopened.codex_mcp_config.is_none());
    }

    #[test]
    fn isolates_project_skill_scans_and_previews_to_the_active_workspace() {
        let home = tempfile::tempdir().unwrap();
        let state = home.path().join("state");
        let atlas = worktree(home.path(), "atlas");
        let orbit = worktree(home.path(), "orbit");
        let skill = atlas.join(".agents/skills/sample");
        fs::create_dir_all(&skill).unwrap();
        fs::write(
            skill.join("SKILL.md"),
            "---\nname: sample\ndescription: Fictional skill\n---\nFictional body.",
        )
        .unwrap();
        let mut desk = Desk::load(&state, "en").unwrap();
        let root = desk
            .dispatch(Request::Open {
                path: atlas.to_string_lossy().into(),
            })
            .unwrap()
            .active
            .unwrap();
        assert!(desk.dispatch(Request::Snapshot).unwrap().skills.is_none());
        let inventory = desk
            .dispatch(Request::ScanSkills { root: root.clone() })
            .unwrap()
            .skills
            .unwrap();
        assert_eq!(inventory.entries.len(), 1);
        assert!(inventory.preview.is_none());
        assert_eq!(
            desk.dispatch(Request::ReadSkill {
                root: root.clone(),
                row: 1
            })
            .unwrap_err(),
            Error::UnknownSkill
        );
        let preview = desk
            .dispatch(Request::ReadSkill {
                root: root.clone(),
                row: 0,
            })
            .unwrap()
            .skills
            .unwrap()
            .preview
            .unwrap();
        assert_eq!(
            preview.body,
            SkillBody::Ready {
                text: "Fictional body.".into(),
                truncated: false
            }
        );
        assert!(
            !fs::read_to_string(state.join("workspace-v1.json"))
                .unwrap()
                .contains("Fictional body.")
        );
        assert!(
            desk.dispatch(Request::Open {
                path: orbit.to_string_lossy().into()
            })
            .unwrap()
            .skills
            .is_none()
        );
        assert_eq!(
            desk.dispatch(Request::ScanSkills { root: root.clone() })
                .unwrap_err(),
            Error::UnknownWorkspace
        );
        assert!(
            desk.dispatch(Request::Select { root: root.clone() })
                .unwrap()
                .skills
                .is_none()
        );
        assert!(
            Desk::load(&state, "en")
                .unwrap()
                .dispatch(Request::Snapshot)
                .unwrap()
                .skills
                .is_none()
        );
    }

    #[test]
    fn keeps_named_session_drafts_independent_from_the_default_after_restart() {
        let home = tempfile::tempdir().unwrap();
        let state = home.path().join("state");
        let repo = worktree(home.path(), "atlas");
        let mut desk = Desk::load(&state, "en").unwrap();
        let root = desk
            .dispatch(Request::Open {
                path: repo.to_string_lossy().into(),
            })
            .unwrap()
            .active
            .unwrap();
        desk.dispatch(Request::SaveDraft {
            root: root.clone(),
            text: "Default text.".into(),
        })
        .unwrap();

        for (name, text) in [
            ("Investigate", "Look at the logs."),
            ("Review", "Review the diff."),
        ] {
            desk.dispatch(Request::CreateSessionDraft {
                root: root.clone(),
                name: name.into(),
            })
            .unwrap();
            desk.dispatch(Request::SaveDraft {
                root: root.clone(),
                text: text.into(),
            })
            .unwrap();
        }
        assert!(matches!(
            desk.dispatch(Request::CreateSessionDraft {
                root: root.clone(),
                name: " review ".into()
            }),
            Err(Error::DuplicateSessionDraft)
        ));
        assert!(matches!(
            desk.dispatch(Request::RenameSessionDraft {
                root: root.clone(),
                name: " investigate ".into()
            }),
            Err(Error::DuplicateSessionDraft)
        ));
        desk.dispatch(Request::RenameSessionDraft {
            root: root.clone(),
            name: " Delivery notes ".into(),
        })
        .unwrap();
        assert!(matches!(
            desk.dispatch(Request::SelectSessionDraft {
                root: root.clone(),
                name: Some("Review".into())
            }),
            Err(Error::UnknownSessionDraft)
        ));

        let mut desk = Desk::load(&state, "en").unwrap();
        let result = desk.dispatch(Request::Snapshot).unwrap();
        let workspace = &result.workspaces[0];
        assert_eq!(
            workspace.selected_session_draft.as_deref(),
            Some("Delivery notes")
        );
        assert_eq!(workspace.draft, "Default text.");
        assert_eq!(
            workspace.session_drafts,
            vec![
                SessionDraft {
                    name: "Investigate".into(),
                    text: "Look at the logs.".into()
                },
                SessionDraft {
                    name: "Delivery notes".into(),
                    text: "Review the diff.".into()
                },
            ]
        );

        let result = desk
            .dispatch(Request::SelectSessionDraft {
                root: root.clone(),
                name: None,
            })
            .unwrap();
        assert_eq!(result.workspaces[0].selected_session_draft, None);
        assert!(matches!(
            desk.dispatch(Request::DeleteSessionDraft {
                root: root.clone(),
                name: "Delivery notes".into(),
            }),
            Err(Error::UnknownSessionDraft)
        ));
        desk.dispatch(Request::SelectSessionDraft {
            root: root.clone(),
            name: Some("Delivery notes".into()),
        })
        .unwrap();
        assert!(matches!(
            desk.dispatch(Request::DeleteSessionDraft {
                root: root.clone(),
                name: "Investigate".into(),
            }),
            Err(Error::UnknownSessionDraft)
        ));
        desk.dispatch(Request::DeleteSessionDraft {
            root,
            name: "Delivery notes".into(),
        })
        .unwrap();

        let mut desk = Desk::load(&state, "en").unwrap();
        let result = desk.dispatch(Request::Snapshot).unwrap();
        let workspace = &result.workspaces[0];
        assert_eq!(workspace.selected_session_draft, None);
        assert_eq!(workspace.draft, "Default text.");
        assert_eq!(
            workspace.session_drafts,
            vec![SessionDraft {
                name: "Investigate".into(),
                text: "Look at the logs.".into(),
            }]
        );
    }

    #[test]
    fn preserves_explicit_acceleration_and_defaults_missing_preferences_to_auto() {
        for (legacy, expected) in [
            (
                r#"{"preferences":{"language":"korean","appearance":"dark"}}"#,
                HardwareAcceleration::Auto,
            ),
            (
                r#"{"preferences":{"language":"korean","appearance":"dark","hardware_acceleration":"on"}}"#,
                HardwareAcceleration::On,
            ),
        ] {
            let profile = tempfile::tempdir().unwrap();
            fs::write(profile.path().join("workspace-v1.json"), legacy).unwrap();
            let mut desk = Desk::load(profile.path(), "en-US").unwrap();
            let snapshot = desk.dispatch(Request::Snapshot).unwrap();
            assert_eq!(snapshot.preferences.language, Language::Korean);
            assert_eq!(snapshot.preferences.appearance, Appearance::Dark);
            assert_eq!(snapshot.preferences.hardware_acceleration, expected);
            assert_eq!(snapshot.preferences.audit_interval, AuditInterval::Manual);
            desk.dispatch(Request::SetPreferences {
                preferences: snapshot.preferences,
            })
            .unwrap();
            let mut reloaded = Desk::load(profile.path(), "en-US").unwrap();
            assert_eq!(
                reloaded
                    .dispatch(Request::Snapshot)
                    .unwrap()
                    .preferences
                    .hardware_acceleration,
                expected
            );
        }
    }

    #[test]
    fn keeps_worktree_drafts_and_settings_independent_after_reopen() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        let first = worktree(root.path(), "atlas");
        let second = worktree(root.path(), "orbit");
        fs::write(second.join("notes.txt"), "sample").unwrap();
        let mut desk = Desk::load(&state, "fr-FR").unwrap();
        let first_view = desk
            .dispatch(Request::Open {
                path: first.to_string_lossy().into(),
            })
            .unwrap();
        let atlas = first_view.active.unwrap();
        assert_eq!(first_view.system_language, Language::English);
        assert_eq!(first_view.workspaces[0].changed, 0);
        desk.dispatch(Request::SaveDraft {
            root: atlas.clone(),
            text: "Explain the parser.".into(),
        })
        .unwrap();
        let second_view = desk
            .dispatch(Request::Open {
                path: second.to_string_lossy().into(),
            })
            .unwrap();
        let orbit = second_view.active.unwrap();
        assert_eq!(second_view.workspaces[1].changed, 1);
        desk.dispatch(Request::SaveDraft {
            root: orbit.clone(),
            text: "샘플을 검토하세요.".into(),
        })
        .unwrap();
        desk.dispatch(Request::SetPreferences {
            preferences: Preferences {
                language: Language::Korean,
                appearance: Appearance::Dark,
                hardware_acceleration: HardwareAcceleration::Off,
                audit_interval: AuditInterval::FiveMinutes,
            },
        })
        .unwrap();
        drop(desk);

        let mut reloaded = Desk::load(&state, "en-US").unwrap();
        let snapshot = reloaded
            .dispatch(Request::Select {
                root: atlas.clone(),
            })
            .unwrap();
        assert_eq!(snapshot.active, Some(atlas));
        assert_eq!(snapshot.workspaces[0].draft, "Explain the parser.");
        assert_eq!(snapshot.workspaces[1].draft, "샘플을 검토하세요.");
        assert_eq!(snapshot.workspaces[1].root, orbit);
        assert_eq!(snapshot.preferences.language, Language::Korean);
        assert_eq!(snapshot.preferences.appearance, Appearance::Dark);
        assert_eq!(
            snapshot.preferences.audit_interval,
            AuditInterval::FiveMinutes
        );
        assert_eq!(
            snapshot.preferences.hardware_acceleration,
            HardwareAcceleration::Off
        );
    }

    #[test]
    fn duplicate_session_draft_saves_the_source_and_copy_together() {
        let dir = tempfile::tempdir().unwrap();
        let fixture = worktree(dir.path(), "sample");
        let profile = dir.path().join("profile");
        let mut desk = Desk::load(&profile, "en-US").unwrap();
        let snapshot = desk
            .dispatch(Request::Open {
                path: fixture.to_str().unwrap().into(),
            })
            .unwrap();
        let root = snapshot.active.unwrap();

        desk.dispatch(Request::DuplicateSessionDraft {
            root: root.clone(),
            draft: SessionDraft {
                name: "Variation".into(),
                text: "Pending default edit".into(),
            },
        })
        .unwrap();
        let before = fs::read(profile.join("workspace-v1.json")).unwrap();
        assert!(matches!(
            desk.dispatch(Request::DuplicateSessionDraft {
                root: root.clone(),
                draft: SessionDraft {
                    name: "variation".into(),
                    text: "Do not save on failure".into(),
                },
            }),
            Err(Error::DuplicateSessionDraft)
        ));
        assert_eq!(fs::read(profile.join("workspace-v1.json")).unwrap(), before);

        desk.dispatch(Request::DuplicateSessionDraft {
            root: root.clone(),
            draft: SessionDraft {
                name: "Review".into(),
                text: "Pending named edit".into(),
            },
        })
        .unwrap();
        desk.dispatch(Request::SaveDraft {
            root,
            text: "Edit the copy only".into(),
        })
        .unwrap();
        let mut restarted = Desk::load(&profile, "en-US").unwrap();
        let snapshot = restarted.dispatch(Request::Snapshot).unwrap();
        let worktree = &snapshot.workspaces[0];
        assert_eq!(worktree.draft, "Pending default edit");
        assert_eq!(worktree.selected_session_draft.as_deref(), Some("Review"));
        assert_eq!(worktree.session_drafts[0].text, "Pending named edit");
        assert_eq!(worktree.session_drafts[1].text, "Edit the copy only");
    }

    #[test]
    fn reopening_a_saved_root_never_opens_its_parent_instead() {
        let dir = tempfile::tempdir().unwrap();
        let parent = worktree(dir.path(), "parent");
        let fixture = worktree(&parent, "saved");
        let profile = dir.path().join("profile");
        let mut desk = Desk::load(&profile, "en-US").unwrap();
        let opened = desk
            .dispatch(Request::Open {
                path: fixture.to_str().unwrap().into(),
            })
            .unwrap();
        let root = opened.active.unwrap();
        desk.dispatch(Request::Close { root: root.clone() })
            .unwrap();
        drop(desk);

        let mut desk = Desk::load(&profile, "en-US").unwrap();
        let closed = desk.dispatch(Request::Snapshot).unwrap();
        assert_eq!(closed.closed_worktrees[0].root, root);
        fs::rename(&fixture, parent.join("hidden-saved")).unwrap();
        fs::create_dir(&fixture).unwrap();
        assert!(matches!(
            desk.dispatch(Request::Reopen { root: root.clone() }),
            Err(Error::UnknownWorkspace)
        ));
        assert!(
            desk.dispatch(Request::Snapshot)
                .unwrap()
                .workspaces
                .is_empty()
        );
        fs::remove_dir(&fixture).unwrap();
        fs::rename(parent.join("hidden-saved"), &fixture).unwrap();

        for _ in 0..2 {
            let reopened = desk
                .dispatch(Request::Reopen { root: root.clone() })
                .unwrap();
            assert_eq!(reopened.active.as_deref(), Some(root.as_str()));
            assert_eq!(reopened.workspaces.len(), 1);
            assert!(reopened.closed_worktrees.is_empty());
        }
    }

    #[test]
    fn closing_an_inactive_worktree_keeps_the_active_worktree() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        let mut desk = Desk::load(&state, "en-US").unwrap();
        let atlas = desk
            .dispatch(Request::Open {
                path: worktree(root.path(), "atlas").to_string_lossy().into(),
            })
            .unwrap()
            .active
            .unwrap();
        let orbit = desk
            .dispatch(Request::Open {
                path: worktree(root.path(), "orbit").to_string_lossy().into(),
            })
            .unwrap()
            .active
            .unwrap();

        let snapshot = desk
            .dispatch(Request::Close {
                root: atlas.clone(),
            })
            .unwrap();
        assert_eq!(snapshot.active.as_deref(), Some(orbit.as_str()));
        assert_eq!(snapshot.workspaces.len(), 1);
        assert!(matches!(
            desk.dispatch(Request::Select { root: atlas }),
            Err(Error::UnknownWorkspace)
        ));
    }

    #[test]
    fn rejects_unregistered_roots_without_modifying_saved_data() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        let repo = worktree(root.path(), "atlas");
        let mut desk = Desk::load(&state, "ko-KR").unwrap();
        let view = desk
            .dispatch(Request::Open {
                path: repo.to_string_lossy().into(),
            })
            .unwrap();
        assert_eq!(view.system_language, Language::Korean);
        let before = fs::read(state.join("workspace-v1.json")).unwrap();
        assert!(matches!(
            desk.dispatch(Request::SaveDraft {
                root: "unknown".into(),
                text: "sample".into()
            }),
            Err(Error::UnknownWorkspace)
        ));
        assert!(matches!(
            desk.dispatch(Request::SaveDraft {
                root: view.active.unwrap(),
                text: "나".repeat(MAX_DRAFT_CHARS + 1)
            }),
            Err(Error::DraftTooLong)
        ));
        assert_eq!(fs::read(state.join("workspace-v1.json")).unwrap(), before);
    }

    #[test]
    fn treats_corrupt_state_as_an_error_instead_of_overwriting_it() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("workspace-v1.json");
        fs::write(&file, "corrupt").unwrap();
        assert!(matches!(
            Desk::load(root.path(), "en-US"),
            Err(Error::StorageUnavailable)
        ));
        assert_eq!(fs::read_to_string(&file).unwrap(), "corrupt");
    }
}
