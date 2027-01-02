//! Read-only observations of one explicitly selected GitHub Actions run.

use crate::integration::{GitId, PullRequest};
mod policy;
pub mod verified;
pub use policy::{BasePolicy, RequiredCheck, Requirements, Workflow};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    num::NonZeroU64,
    path::Path,
    process::{Command, Stdio},
};

const MAX_RESPONSE: u64 = 4 * 1024 * 1024;
const MAX_JOBS: usize = 100;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceTarget {
    pub owner: String,
    pub repository: String,
    pub pull_request: PullRequest,
    pub head: GitId,
    pub base: GitId,
    /// Expected integration tree, not the API's run-head identifier.
    pub tree: GitId,
    pub workflow: NonZeroU64,
    pub workflow_path: String,
    pub run: NonZeroU64,
    pub required_jobs: BTreeSet<String>,
}

/// Caller-supplied assertion scoped to an individual job; not authenticated
/// job provenance. The raw GitHub run/job response cannot supply this claim.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckoutClaim {
    pub run: NonZeroU64,
    pub attempt: NonZeroU64,
    pub job: NonZeroU64,
    pub commit: GitId,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
/// A matching local commit establishes consistency, not runner provenance.
pub enum Checkout {
    Unknown,
    Head { commit: GitId, tree: GitId },
    SyntheticMerge { commit: GitId, tree: GitId },
    Mismatch,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Missing,
    Ambiguous,
    Pending,
    Failed,
    Cancelled,
    Skipped,
    Other,
    Passed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Queued,
    InProgress,
    Waiting,
    Requested,
    Pending,
    Completed,
    Other,
}

impl JobStatus {
    fn read(status: &str) -> Self {
        match status {
            "queued" => Self::Queued,
            "in_progress" => Self::InProgress,
            "waiting" => Self::Waiting,
            "requested" => Self::Requested,
            "pending" => Self::Pending,
            "completed" => Self::Completed,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobConclusion {
    Success,
    Failure,
    Cancelled,
    Skipped,
    Neutral,
    TimedOut,
    ActionRequired,
    Stale,
    Other,
}

impl JobConclusion {
    fn read(conclusion: &str) -> Self {
        match conclusion {
            "success" => Self::Success,
            "failure" => Self::Failure,
            "cancelled" => Self::Cancelled,
            "skipped" => Self::Skipped,
            "neutral" => Self::Neutral,
            "timed_out" => Self::TimedOut,
            "action_required" => Self::ActionRequired,
            "stale" => Self::Stale,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct JobEvidence {
    pub name: String,
    pub id: Option<NonZeroU64>,
    pub state: JobState,
    pub status: Option<JobStatus>,
    pub conclusion: Option<JobConclusion>,
    pub checkout_claim_match: Checkout,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct RunEvidence {
    pub repository_id: NonZeroU64,
    pub successful: bool,
    pub pull_request: PullRequest,
    pub pr_head: GitId,
    pub base: GitId,
    pub expected_tree: GitId,
    pub run: NonZeroU64,
    pub attempt: NonZeroU64,
    pub workflow: NonZeroU64,
    pub workflow_path: String,
    pub api_head: GitId,
    pub jobs: Vec<JobEvidence>,
}

impl RunEvidence {
    /// Whether reported job outcomes and supplied checkout claims agree with
    /// the local expected identities. This does not authenticate the claims
    /// or grant merge authority.
    pub fn all_required_job_claims_match(&self) -> bool {
        !self.jobs.is_empty()
            && self.jobs.iter().all(|job| {
                job.state == JobState::Passed
                    && matches!(
                        job.checkout_claim_match,
                        Checkout::Head { .. } | Checkout::SyntheticMerge { .. }
                    )
            })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum EvidenceError {
    InvalidTarget,
    Unavailable,
    InvalidResponse,
    StalePullRequest,
    IncompatibleRun,
    ChangedDuringRead,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct Revision {
    sha: GitId,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct RunPull {
    number: NonZeroU64,
    head: Revision,
    base: PullBase<DatabaseId>,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct Run {
    repository: DatabaseId,
    id: NonZeroU64,
    run_attempt: NonZeroU64,
    workflow_id: NonZeroU64,
    path: String,
    event: String,
    head_sha: GitId,
    status: String,
    conclusion: Option<String>,
    pull_requests: Vec<RunPull>,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct Job {
    check_run_url: String,
    id: NonZeroU64,
    run_id: NonZeroU64,
    run_attempt: NonZeroU64,
    head_sha: GitId,
    name: String,
    status: String,
    conclusion: Option<String>,
}

#[derive(Deserialize)]
struct Jobs {
    total_count: usize,
    jobs: Vec<Job>,
}

/// Explicitly reads one GitHub-hosted PR run and checks caller-supplied
/// checkout claims. The result is non-authoritative: the observer's identity
/// and runner provenance are not authenticated. Never launches a workflow,
/// fetches Git objects, or grants a merge permit.
pub fn inspect(
    repository: &Path,
    target: &EvidenceTarget,
    claims: &[CheckoutClaim],
) -> Result<RunEvidence, EvidenceError> {
    inspect_with(repository, target, claims, None, github_get)
}

pub(crate) fn github_get(endpoint: &str) -> Result<Vec<u8>, EvidenceError> {
    let mut command = Command::new("gh");
    command.args(["api", "--hostname", "github.com"]);
    if endpoint.starts_with("query ") {
        command.args(["graphql", "-f", &format!("query={endpoint}")]);
    } else {
        command.args(["--method", "GET", endpoint]);
    }
    let mut child = command
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_PAGER", "cat")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| EvidenceError::Unavailable)?;
    let mut bytes = Vec::new();
    let result = child
        .stdout
        .take()
        .expect("piped stdout")
        .take(MAX_RESPONSE + 1)
        .read_to_end(&mut bytes);
    if result.is_err() || bytes.len() as u64 > MAX_RESPONSE {
        let _ = child.kill();
        let _ = child.wait();
        return Err(EvidenceError::Unavailable);
    }
    let status = child.wait().map_err(|_| EvidenceError::Unavailable)?;
    if !status.success() {
        return Err(EvidenceError::Unavailable);
    }
    Ok(bytes)
}

pub(crate) fn read<T: for<'a> Deserialize<'a>>(
    get: &mut impl FnMut(&str) -> Result<Vec<u8>, EvidenceError>,
    endpoint: &str,
) -> Result<T, EvidenceError> {
    let bytes = get(endpoint)?;
    if bytes.len() as u64 > MAX_RESPONSE {
        return Err(EvidenceError::InvalidResponse);
    }
    serde_json::from_slice(&bytes).map_err(|_| EvidenceError::InvalidResponse)
}

pub(crate) fn valid_segment(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 100
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PullIdentityRequest {
    pub root: String,
    pub repository: String,
    pub number: String,
    pub consent: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PullIdentityObservation {
    Ready(Box<PullIdentity>),
    Unavailable { problem: PullIdentityProblem },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PullIdentity {
    #[serde(skip)]
    pub repository_id: NonZeroU64,
    #[serde(skip)]
    pub author_id: NonZeroU64,
    #[serde(skip)]
    pub account_id: NonZeroU64,
    pub repository: String,
    pub number: String,
    pub account: String,
    pub open: bool,
    pub readiness: PullReadiness,
    pub head: GitId,
    pub base: GitId,
    pub head_tree: GitId,
    pub checks: HeadCheckObservation,
    pub base_branch: String,
    pub rules: BasePolicy,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PullReadiness {
    Reported {
        draft: bool,
        approval: ApprovalDecision,
        merge: MergeReadiness,
    },
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    Approved,
    ChangesRequested,
    ReviewRequired,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeReadiness {
    Clean,
    Blocked,
    Behind,
    Dirty,
    Unstable,
    HasHooks,
    Draft,
    Unknown,
}

impl PullReadiness {
    pub(crate) fn ready(&self) -> bool {
        matches!(
            self,
            Self::Reported {
                draft: false,
                approval: ApprovalDecision::Approved,
                merge: MergeReadiness::Clean,
            }
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PullIdentityProblem {
    ConsentRequired,
    InvalidTarget,
    Unavailable,
    ChangedDuringRead,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum HeadCheckObservation {
    Reported {
        checks: Vec<HeadCheck>,
        partial: bool,
    },
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HeadCheck {
    pub id: String,
    pub app_id: Option<String>,
    pub name: String,
    pub status: JobStatus,
    pub conclusion: Option<JobConclusion>,
}

#[derive(Deserialize)]
struct CheckRuns {
    total_count: usize,
    check_runs: Vec<CheckRun>,
}

#[derive(Deserialize)]
struct CheckApp {
    id: NonZeroU64,
}

#[derive(Deserialize)]
struct CheckRun {
    id: NonZeroU64,
    app: Option<CheckApp>,
    head_sha: GitId,
    name: String,
    status: String,
    conclusion: Option<String>,
}

fn observe_head_checks(
    get: &mut impl FnMut(&str) -> Result<Vec<u8>, EvidenceError>,
    prefix: &str,
    head: &GitId,
) -> HeadCheckObservation {
    let endpoint = format!(
        "{prefix}/commits/{}/check-runs?per_page={MAX_JOBS}&filter=latest",
        head.as_str()
    );
    let Ok(response) = read::<CheckRuns>(get, &endpoint) else {
        return HeadCheckObservation::Unavailable;
    };
    let mut ids = BTreeSet::new();
    if response.check_runs.len() > MAX_JOBS
        || response.total_count < response.check_runs.len()
        || (response.total_count <= MAX_JOBS && response.total_count != response.check_runs.len())
        || response.check_runs.iter().any(|check| {
            check.head_sha != *head
                || !ids.insert(check.id)
                || check.name.is_empty()
                || check.name.len() > 256
                || check.name.chars().any(char::is_control)
        })
    {
        return HeadCheckObservation::Unavailable;
    }
    HeadCheckObservation::Reported {
        partial: response.total_count > response.check_runs.len(),
        checks: response
            .check_runs
            .into_iter()
            .map(|check| HeadCheck {
                id: check.id.to_string(),
                app_id: check.app.map(|app| app.id.to_string()),
                name: check.name,
                status: JobStatus::read(&check.status),
                conclusion: check.conclusion.as_deref().map(JobConclusion::read),
            })
            .collect(),
    }
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct Account {
    id: NonZeroU64,
    login: String,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct PullRepository {
    id: NonZeroU64,
    full_name: String,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct PullBase<Repository = PullRepository> {
    #[serde(rename = "ref")]
    branch: String,
    sha: GitId,
    repo: Repository,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct DatabaseId {
    id: NonZeroU64,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct ObservedPull {
    user: DatabaseId,
    number: NonZeroU64,
    head: Revision,
    base: PullBase,
    state: String,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct ObservedCommit {
    sha: GitId,
    tree: Revision,
}

pub(crate) fn observe_pull_identity(input: &PullIdentityRequest) -> PullIdentityObservation {
    observe_pull_identity_with(input, github_get)
}

pub(crate) fn observe_pull_identity_with(
    input: &PullIdentityRequest,
    mut get: impl FnMut(&str) -> Result<Vec<u8>, EvidenceError>,
) -> PullIdentityObservation {
    use PullIdentityObservation::{Ready, Unavailable};
    use PullIdentityProblem as Problem;
    if !input.consent {
        return Unavailable {
            problem: Problem::ConsentRequired,
        };
    }
    let Some((owner, repository)) = input.repository.split_once('/') else {
        return Unavailable {
            problem: Problem::InvalidTarget,
        };
    };
    let Ok(number) = input.number.parse::<NonZeroU64>() else {
        return Unavailable {
            problem: Problem::InvalidTarget,
        };
    };
    if !valid_segment(owner) || !valid_segment(repository) {
        return Unavailable {
            problem: Problem::InvalidTarget,
        };
    }
    let prefix = format!("repos/{owner}/{repository}");
    let endpoint = format!("{prefix}/pulls/{number}");
    let result = (|| {
        let account: Account = read(&mut get, "user")?;
        let pull: ObservedPull = read(&mut get, &endpoint)?;
        if pull.number != number
            || pull.base.branch.is_empty()
            || pull.base.branch.len() > 1024
            || pull.base.branch.chars().any(char::is_control)
            || matches!(pull.base.branch.as_str(), "." | "..")
            || !pull
                .base
                .repo
                .full_name
                .eq_ignore_ascii_case(&input.repository)
            || !matches!(pull.state.as_str(), "open" | "closed")
            || !valid_segment(&account.login)
        {
            return Err(EvidenceError::InvalidResponse);
        }
        let commit: ObservedCommit = read(
            &mut get,
            &format!("{prefix}/git/commits/{}", pull.head.sha.as_str()),
        )?;
        if commit.sha != pull.head.sha {
            return Err(EvidenceError::InvalidResponse);
        }
        let rules = policy::observe(&mut get, &prefix, &pull.base);
        let checks = observe_head_checks(&mut get, &prefix, &pull.head.sha);
        let mut identity = PullIdentity {
            repository_id: pull.base.repo.id,
            author_id: pull.user.id,
            account_id: account.id,
            repository: pull.base.repo.full_name.clone(),
            number: pull.number.to_string(),
            account: account.login.clone(),
            open: pull.state == "open",
            head: pull.head.sha.clone(),
            base: pull.base.sha.clone(),
            base_branch: pull.base.branch.clone(),
            rules,
            head_tree: commit.tree.sha.clone(),
            checks,
            readiness: PullReadiness::Unavailable,
        };
        identity.readiness = observe_readiness(&identity, owner, repository, &mut get);
        if policy::observe(&mut get, &prefix, &pull.base) != identity.rules
            || read::<ObservedCommit>(
                &mut get,
                &format!("{prefix}/git/commits/{}", pull.head.sha.as_str()),
            )? != commit
            || observe_readiness(&identity, owner, repository, &mut get) != identity.readiness
            || read::<ObservedPull>(&mut get, &endpoint)? != pull
            || read::<Account>(&mut get, "user")? != account
        {
            return Err(EvidenceError::ChangedDuringRead);
        }
        Ok(Ready(Box::new(identity)))
    })();
    result.unwrap_or_else(|error| Unavailable {
        problem: if error == EvidenceError::ChangedDuringRead {
            Problem::ChangedDuringRead
        } else {
            Problem::Unavailable
        },
    })
}

fn observe_readiness(
    pull: &PullIdentity,
    owner: &str,
    name: &str,
    get: &mut impl FnMut(&str) -> Result<Vec<u8>, EvidenceError>,
) -> PullReadiness {
    let query = format!(
        r#"query Approvals {{
          viewer {{ databaseId login }}
          repository(owner:"{owner}",name:"{name}") {{
            fullDatabaseId nameWithOwner
            pullRequest(number:{}) {{
              number state isDraft baseRefName headRefOid baseRefOid reviewDecision mergeStateStatus
              author {{ ... on User {{ databaseId }} ... on Bot {{ databaseId }} }}
            }}
          }}
        }}"#,
        pull.number
    );
    let Ok(result) = read::<serde_json::Value>(get, &query) else {
        return PullReadiness::Unavailable;
    };
    let viewer = &result["data"]["viewer"];
    let repository = &result["data"]["repository"];
    let pr = &repository["pullRequest"];
    let matches_identity = result.get("errors").is_none()
        && viewer["databaseId"] == pull.account_id.get()
        && viewer["login"] == pull.account
        && repository["nameWithOwner"] == pull.repository
        && (repository["fullDatabaseId"] == pull.repository_id.get()
            || repository["fullDatabaseId"] == pull.repository_id.to_string())
        && pr["number"]
            .as_u64()
            .is_some_and(|number| number.to_string() == pull.number)
        && pr["author"]["databaseId"] == pull.author_id.get()
        && (if pull.open {
            pr["state"] == "OPEN"
        } else {
            matches!(pr["state"].as_str(), Some("CLOSED" | "MERGED"))
        })
        && pr["baseRefName"] == pull.base_branch
        && pr["headRefOid"] == pull.head.as_str()
        && pr["baseRefOid"] == pull.base.as_str();
    let Some(draft) = pr["isDraft"].as_bool().filter(|_| matches_identity) else {
        return PullReadiness::Unavailable;
    };
    PullReadiness::Reported {
        draft,
        approval: match pr["reviewDecision"].as_str() {
            Some("APPROVED") => ApprovalDecision::Approved,
            Some("CHANGES_REQUESTED") => ApprovalDecision::ChangesRequested,
            Some("REVIEW_REQUIRED") => ApprovalDecision::ReviewRequired,
            _ => ApprovalDecision::Unknown,
        },
        merge: match pr["mergeStateStatus"].as_str() {
            Some("CLEAN") => MergeReadiness::Clean,
            Some("BLOCKED") => MergeReadiness::Blocked,
            Some("BEHIND") => MergeReadiness::Behind,
            Some("DIRTY") => MergeReadiness::Dirty,
            Some("UNSTABLE") => MergeReadiness::Unstable,
            Some("HAS_HOOKS") => MergeReadiness::HasHooks,
            Some("DRAFT") => MergeReadiness::Draft,
            _ => MergeReadiness::Unknown,
        },
    }
}

fn inspect_with(
    repository: &Path,
    target: &EvidenceTarget,
    claims: &[CheckoutClaim],
    expected: Option<&PullIdentity>,
    mut get: impl FnMut(&str) -> Result<Vec<u8>, EvidenceError>,
) -> Result<RunEvidence, EvidenceError> {
    if !valid_segment(&target.owner)
        || !valid_segment(&target.repository)
        || !target.workflow_path.starts_with(".github/workflows/")
        || target.workflow_path.len() > 256
        || target.required_jobs.is_empty()
        || target.required_jobs.len() > MAX_JOBS
        || target
            .required_jobs
            .iter()
            .any(|name| name.is_empty() || name.len() > 256 || name.chars().any(char::is_control))
        || claims.len() > MAX_JOBS
    {
        return Err(EvidenceError::InvalidTarget);
    }
    let prefix = format!("repos/{}/{}", target.owner, target.repository);
    let pull_endpoint = format!("{prefix}/pulls/{}", target.pull_request.0);
    let run_endpoint = format!("{prefix}/actions/runs/{}", target.run);
    let pull: ObservedPull = read(&mut get, &pull_endpoint)?;
    if pull.number != target.pull_request.0
        || pull.state != "open"
        || pull.base.sha != target.base
        || pull.head.sha != target.head
        || expected.is_some_and(|identity| {
            pull.base.branch != identity.base_branch
                || pull.base.repo.id != identity.repository_id
                || pull.base.repo.full_name != identity.repository
                || pull.user.id != identity.author_id
        })
    {
        return Err(EvidenceError::StalePullRequest);
    }
    let run: Run = read(&mut get, &run_endpoint)?;
    if run.id != target.run
        || run.workflow_id != target.workflow
        || run.path != target.workflow_path
        || run.event != "pull_request"
        || run.head_sha != target.head
        || run.pull_requests.len() != 1
        || run.pull_requests[0].number != target.pull_request.0
        || run.pull_requests[0].base.sha != pull.base.sha
        || run.pull_requests[0].base.branch != pull.base.branch
        || run.pull_requests[0].base.repo.id != pull.base.repo.id
        || run.pull_requests[0].head != pull.head
    {
        return Err(EvidenceError::IncompatibleRun);
    }
    let jobs_endpoint = format!(
        "{run_endpoint}/attempts/{}/jobs?per_page={MAX_JOBS}",
        run.run_attempt
    );
    let jobs: Jobs = read(&mut get, &jobs_endpoint)?;
    if jobs.jobs.len() > MAX_JOBS || jobs.total_count != jobs.jobs.len() {
        return Err(EvidenceError::InvalidResponse);
    }
    let mut ids = BTreeSet::new();
    let mut by_name: BTreeMap<&str, Vec<&Job>> = BTreeMap::new();
    for job in &jobs.jobs {
        if !ids.insert(job.id)
            || job.run_id != run.id
            || job.run_attempt != run.run_attempt
            || job.head_sha != run.head_sha
            || job.check_run_url != format!("https://api.github.com/{prefix}/check-runs/{}", job.id)
        {
            return Err(EvidenceError::InvalidResponse);
        }
        by_name.entry(&job.name).or_default().push(job);
    }
    let results = target
        .required_jobs
        .iter()
        .map(|name| {
            let (id, state, checkout, status, conclusion) =
                match by_name.get(name.as_str()).map(Vec::as_slice) {
                    None => (None, JobState::Missing, Checkout::Unknown, None, None),
                    Some([job]) => {
                        let state = match (job.status.as_str(), job.conclusion.as_deref()) {
                            ("completed", Some("success")) => JobState::Passed,
                            ("completed", Some("failure" | "timed_out" | "action_required")) => {
                                JobState::Failed
                            }
                            ("completed", Some("cancelled")) => JobState::Cancelled,
                            ("completed", Some("skipped")) => JobState::Skipped,
                            ("completed", _) => JobState::Other,
                            _ => JobState::Pending,
                        };
                        let mut matching = claims.iter().filter(|o| {
                            o.job == job.id && o.run == run.id && o.attempt == run.run_attempt
                        });
                        let checkout = match (matching.next(), matching.next()) {
                            (Some(observation), None) => inspect_checkout(
                                repository,
                                &target.base,
                                &target.head,
                                &target.tree,
                                &observation.commit,
                            ),
                            (None, _) => Checkout::Unknown,
                            _ => Checkout::Mismatch,
                        };
                        (
                            Some(job.id),
                            state,
                            checkout,
                            Some(JobStatus::read(&job.status)),
                            job.conclusion.as_deref().map(JobConclusion::read),
                        )
                    }
                    _ => (None, JobState::Ambiguous, Checkout::Unknown, None, None),
                };
            JobEvidence {
                name: name.clone(),
                id,
                state,
                checkout_claim_match: checkout,
                status,
                conclusion,
            }
        })
        .collect();
    // Do not present a snapshot as current if the PR or run changed while reading.
    if read::<ObservedPull>(&mut get, &pull_endpoint)? != pull
        || read::<Run>(&mut get, &run_endpoint)? != run
    {
        return Err(EvidenceError::ChangedDuringRead);
    }
    Ok(RunEvidence {
        repository_id: run.repository.id,
        successful: run.status == "completed" && run.conclusion.as_deref() == Some("success"),
        pull_request: target.pull_request,
        pr_head: target.head.clone(),
        base: target.base.clone(),
        expected_tree: target.tree.clone(),
        run: run.id,
        attempt: run.run_attempt,
        workflow: run.workflow_id,
        workflow_path: run.path,
        api_head: run.head_sha,
        jobs: results,
    })
}

pub(crate) fn inspect_checkout(
    repository: &Path,
    base: &GitId,
    head: &GitId,
    expected: &GitId,
    commit: &GitId,
) -> Checkout {
    let Some((tree, parents)) = crate::git::commit_identity(repository, commit) else {
        return Checkout::Unknown;
    };
    if &tree != expected {
        return Checkout::Mismatch;
    }
    if commit == head && crate::git::is_ancestor(repository, base, commit) {
        return Checkout::Head {
            commit: commit.clone(),
            tree,
        };
    }
    if parents.len() == 2 && &parents[0] == base && &parents[1] == head {
        return Checkout::SyntheticMerge {
            commit: commit.clone(),
            tree,
        };
    }
    Checkout::Mismatch
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::{fs, process::Command};

    #[test]
    fn pull_identity_requires_explicit_consent_and_rejects_changed_pull() {
        let mut request = PullIdentityRequest {
            root: "fixture".into(),
            repository: "fictional/atlas".into(),
            number: "7".into(),
            consent: false,
        };
        assert_eq!(
            observe_pull_identity_with(&request, |_| panic!("read without consent")),
            PullIdentityObservation::Unavailable {
                problem: PullIdentityProblem::ConsentRequired,
            }
        );
        request.consent = true;
        let head = "a".repeat(40);
        let base = "b".repeat(40);
        let tree = "c".repeat(40);
        for retarget in [false, true] {
            let mut reads = 0;
            let observed = observe_pull_identity_with(&request, |endpoint| {
                let value = match endpoint {
                    query if query.starts_with("query ") => return Err(EvidenceError::Unavailable),
                    "user" => json!({"id":1,"login":"fixture-account"}),
                    "repos/fictional/atlas/pulls/7" => {
                        reads += 1;
                        json!({"number":7,"user":{"id":4},"head":{"sha":if reads == 1 || retarget { &head } else { &base }},"base":{"ref":if reads == 1 || !retarget { "release/v1" } else { "main" },"sha":base,"repo":{"id":9,"full_name":"fictional/atlas"}},"state":"open"})
                    }
                    endpoint if endpoint == format!("repos/fictional/atlas/git/commits/{head}") => {
                        json!({"sha":head,"tree":{"sha":tree}})
                    }
                    endpoint
                        if endpoint
                            == format!(
                                "repos/fictional/atlas/commits/{head}/check-runs?per_page=100&filter=latest"
                            ) =>
                    {
                        json!({"total_count":0,"check_runs":[]})
                    }
                    "repos/fictional/atlas/rules/branches/release%2Fv1?per_page=100" => json!([]),
                    _ => panic!("unexpected endpoint {endpoint}"),
                };
                Ok(serde_json::to_vec(&value).unwrap())
            });
            assert_eq!(
                observed,
                PullIdentityObservation::Unavailable {
                    problem: PullIdentityProblem::ChangedDuringRead
                }
            );
        }
    }

    #[test]
    fn head_check_observation_preserves_reported_results_and_rejects_mixed_heads() {
        let head = GitId::try_from("a".repeat(40)).unwrap();
        let other = GitId::try_from("b".repeat(40)).unwrap();
        let check = |id, sha: &GitId, status, conclusion| {
            json!({
                "id": id, "head_sha": sha, "name": "Build", "status": status,
                "conclusion": conclusion, "output": {"text": "private-marker"}
            })
        };
        let endpoint = format!(
            "repos/fictional/atlas/commits/{}/check-runs?per_page=100&filter=latest",
            head.as_str()
        );
        let read_checks = |value: Value| {
            observe_head_checks(
                &mut |actual| {
                    assert_eq!(actual, endpoint);
                    Ok(serde_json::to_vec(&value).unwrap())
                },
                "repos/fictional/atlas",
                &head,
            )
        };
        let mut build = check(1, &head, "completed", Some("success"));
        build["app"] = json!({"id":0, "slug":"private-marker"});
        assert_eq!(
            read_checks(json!({"total_count": 1, "check_runs": [build]})),
            HeadCheckObservation::Unavailable
        );
        build["app"]["id"] = json!(9007199254740993_u64);
        let reported = read_checks(json!({"total_count": 2, "check_runs": [
            build,
            check(2, &head, "queued", None)
        ]}));
        let HeadCheckObservation::Reported { checks, partial } = reported else {
            panic!("expected observed check runs");
        };
        assert!(!partial);
        assert_eq!(checks[0].app_id.as_deref(), Some("9007199254740993"));
        assert_eq!(checks[1].app_id, None);
        assert_eq!(checks[0].conclusion, Some(JobConclusion::Success));
        assert_eq!(checks[1].status, JobStatus::Queued);
        assert_eq!(checks[1].conclusion, None);
        assert!(
            !serde_json::to_string(&checks)
                .unwrap()
                .contains("private-marker")
        );
        assert_eq!(
            read_checks(json!({"total_count": 1, "check_runs": [
                check(1, &other, "completed", Some("success"))
            ]})),
            HeadCheckObservation::Unavailable
        );
        assert!(matches!(
            read_checks(json!({"total_count": 101, "check_runs": [
                check(1, &head, "completed", Some("skipped"))
            ]})),
            HeadCheckObservation::Reported { partial: true, .. }
        ));
        assert_eq!(
            observe_head_checks(
                &mut |_| Err(EvidenceError::Unavailable),
                "repos/fictional/atlas",
                &head
            ),
            HeadCheckObservation::Unavailable
        );
    }

    fn git(path: &Path, arguments: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(path)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(arguments)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn id(path: &Path, revision: &str) -> GitId {
        GitId::try_from(git(path, &["rev-parse", revision])).unwrap()
    }

    struct Fixture {
        directory: tempfile::TempDir,
        target: EvidenceTarget,
        merge: GitId,
        wrong_tree: GitId,
        wrong_parents: GitId,
    }

    fn fixture() -> Fixture {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path();
        git(path, &["init", "-q", "-b", "main"]);
        git(path, &["commit", "--allow-empty", "-qm", "initial"]);
        git(path, &["switch", "-qc", "feature"]);
        fs::write(path.join("feature.txt"), "feature").unwrap();
        git(path, &["add", "feature.txt"]);
        git(path, &["commit", "-qm", "feature"]);
        let head = id(path, "HEAD");
        git(path, &["switch", "-q", "main"]);
        fs::write(path.join("base.txt"), "base").unwrap();
        git(path, &["add", "base.txt"]);
        git(path, &["commit", "-qm", "base"]);
        let base = id(path, "HEAD");
        git(path, &["merge", "--no-ff", "--no-edit", "feature"]);
        let merge = id(path, "HEAD");
        let tree = id(path, "HEAD^{tree}");
        let wrong_tree = GitId::try_from(git(
            path,
            &[
                "commit-tree",
                id(path, "feature^{tree}").as_str(),
                "-p",
                base.as_str(),
                "-p",
                head.as_str(),
                "-m",
                "wrong tree",
            ],
        ))
        .unwrap();
        let wrong_parents = GitId::try_from(git(
            path,
            &[
                "commit-tree",
                tree.as_str(),
                "-p",
                head.as_str(),
                "-p",
                base.as_str(),
                "-m",
                "wrong parents",
            ],
        ))
        .unwrap();
        Fixture {
            directory,
            merge,
            wrong_tree,
            wrong_parents,
            target: EvidenceTarget {
                owner: "example".into(),
                repository: "sample".into(),
                pull_request: PullRequest(NonZeroU64::new(97).unwrap()),
                head,
                base,
                tree,
                workflow: NonZeroU64::new(42).unwrap(),
                workflow_path: ".github/workflows/checks.yaml".into(),
                run: NonZeroU64::new(100).unwrap(),
                required_jobs: ["Linux".to_owned(), "Windows".to_owned()].into(),
            },
        }
    }

    fn responses(target: &EvidenceTarget) -> (Value, Value, Value) {
        let pull = json!({"number":97, "state":"open", "user":{"id":4}, "head":{"sha":target.head},
            "base":{"ref":"main","repo":{"id":9,"full_name":"example/sample"},"sha":target.base}});
        let run = json!({
            "id":100, "repository":{"id":9}, "run_attempt":2, "workflow_id":42, "path":".github/workflows/checks.yaml",
            "event":"pull_request", "head_sha":target.head, "status":"completed", "conclusion":"success",
            "pull_requests":[{"number":97,"head":{"sha":target.head},"base":{"sha":target.base,"ref":"main","repo":{"id":9}}}]
        });
        let job = |name, id| {
            json!({
                "id":id,"run_id":100,"run_attempt":2,"head_sha":target.head,
                "check_run_url":format!("https://api.github.com/repos/example/sample/check-runs/{id}"),
                "name":name,"status":"completed","conclusion":"success"
            })
        };
        let jobs = json!({"total_count":2,"jobs":[job("Linux",200),job("Windows",201)]});
        (pull, run, jobs)
    }

    fn observe(commit: &GitId, job: u64) -> CheckoutClaim {
        CheckoutClaim {
            run: NonZeroU64::new(100).unwrap(),
            attempt: NonZeroU64::new(2).unwrap(),
            job: NonZeroU64::new(job).unwrap(),
            commit: commit.clone(),
        }
    }

    fn inspect_fixture(
        fixture: &Fixture,
        claims: &[CheckoutClaim],
        pull: Value,
        run: Value,
        jobs: Value,
    ) -> Result<RunEvidence, EvidenceError> {
        let ref_before = git(fixture.directory.path(), &["rev-parse", "HEAD"]);
        let result = inspect_with(
            fixture.directory.path(),
            &fixture.target,
            claims,
            None,
            |endpoint| {
                let value = match endpoint {
                    "repos/example/sample/pulls/97" => &pull,
                    "repos/example/sample/actions/runs/100" => &run,
                    "repos/example/sample/actions/runs/100/attempts/2/jobs?per_page=100" => &jobs,
                    _ => panic!("unexpected endpoint {endpoint}"),
                };
                Ok(serde_json::to_vec(value).unwrap())
            },
        );
        assert_eq!(
            git(fixture.directory.path(), &["rev-parse", "HEAD"]),
            ref_before
        );
        assert_eq!(
            git(fixture.directory.path(), &["status", "--porcelain"]),
            ""
        );
        result
    }

    #[test]
    fn run_head_is_not_checkout_and_synthetic_merge_needs_exact_tree_and_parents() {
        let fixture = fixture();
        let (pull, run, jobs) = responses(&fixture.target);
        let read = |claims: &[CheckoutClaim]| {
            inspect_fixture(&fixture, claims, pull.clone(), run.clone(), jobs.clone()).unwrap()
        };
        let none = read(&[]);
        assert!(!none.all_required_job_claims_match());
        assert_eq!(none.jobs[0].checkout_claim_match, Checkout::Unknown);
        let missing_commit = GitId::try_from("f".repeat(40)).unwrap();
        let missing = read(&[observe(&missing_commit, 200), observe(&fixture.merge, 201)]);
        assert_eq!(missing.jobs[0].checkout_claim_match, Checkout::Unknown);
        assert!(!missing.all_required_job_claims_match());
        let observed = read(&[observe(&fixture.merge, 200), observe(&fixture.merge, 201)]);
        assert!(observed.all_required_job_claims_match());
        assert_eq!(
            observed.jobs[0].checkout_claim_match,
            Checkout::SyntheticMerge {
                commit: fixture.merge.clone(),
                tree: fixture.target.tree.clone(),
            }
        );
        for wrong in [
            &fixture.target.head,
            &fixture.wrong_tree,
            &fixture.wrong_parents,
        ] {
            let result = read(&[observe(wrong, 200), observe(&fixture.merge, 201)]);
            assert_eq!(result.jobs[0].checkout_claim_match, Checkout::Mismatch);
            assert!(!result.all_required_job_claims_match());
        }
        let mut stale = observe(&fixture.merge, 200);
        stale.attempt = NonZeroU64::new(1).unwrap();
        assert_eq!(
            read(&[stale, observe(&fixture.merge, 201)]).jobs[0].checkout_claim_match,
            Checkout::Unknown
        );
        let duplicate = read(&[
            observe(&fixture.merge, 200),
            observe(&fixture.merge, 200),
            observe(&fixture.merge, 201),
        ]);
        assert_eq!(duplicate.jobs[0].checkout_claim_match, Checkout::Mismatch);
    }

    #[test]
    fn missing_duplicate_skipped_pending_and_stale_job_are_never_success_evidence() {
        let fixture = fixture();
        let (pull, run, jobs) = responses(&fixture.target);
        let observations = [observe(&fixture.merge, 200), observe(&fixture.merge, 201)];
        let read = |jobs| inspect_fixture(&fixture, &observations, pull.clone(), run.clone(), jobs);
        let mut changed = jobs.clone();
        changed["jobs"][0]["status"] = json!("queued");
        changed["jobs"][0]["conclusion"] = Value::Null;
        assert_eq!(read(changed).unwrap().jobs[0].state, JobState::Pending);
        for (conclusion, state) in [
            ("skipped", JobState::Skipped),
            ("failure", JobState::Failed),
            ("cancelled", JobState::Cancelled),
            ("neutral", JobState::Other),
        ] {
            let mut changed = jobs.clone();
            changed["jobs"][0]["conclusion"] = json!(conclusion);
            let evidence = read(changed).unwrap();
            assert_eq!(evidence.jobs[0].state, state);
            assert!(!evidence.all_required_job_claims_match());
        }
        let mut changed = jobs.clone();
        changed["jobs"][0]["name"] = json!("Windows");
        let evidence = read(changed).unwrap();
        assert_eq!(evidence.jobs[0].state, JobState::Missing);
        assert_eq!(evidence.jobs[1].state, JobState::Ambiguous);
        let mut changed = jobs.clone();
        changed["jobs"][0]["run_attempt"] = json!(1);
        assert_eq!(read(changed), Err(EvidenceError::InvalidResponse));
        let mut changed = jobs.clone();
        changed["jobs"][0]["run_id"] = json!(99);
        assert_eq!(read(changed), Err(EvidenceError::InvalidResponse));
        let mut changed = jobs.clone();
        changed["total_count"] = json!(101);
        assert_eq!(read(changed), Err(EvidenceError::InvalidResponse));
        let mut changed = jobs;
        changed["jobs"][0]["id"] = json!(201);
        assert_eq!(read(changed), Err(EvidenceError::InvalidResponse));
    }

    #[test]
    fn stale_pr_and_incompatible_workflow_and_changed_attempt_are_rejected() {
        let fixture = fixture();
        let (pull, run, jobs) = responses(&fixture.target);
        let observations = [observe(&fixture.merge, 200), observe(&fixture.merge, 201)];
        let mut stale = pull.clone();
        stale["base"]["sha"] = json!(fixture.target.head);
        assert_eq!(
            inspect_fixture(&fixture, &observations, stale, run.clone(), jobs.clone()),
            Err(EvidenceError::StalePullRequest)
        );

        for (field, replacement) in [
            ("path", json!(".github/workflows/untrusted.yaml")),
            ("workflow_id", json!(43)),
            ("event", json!("push")),
            ("head_sha", json!(fixture.target.base)),
            ("pull_requests", json!([])),
        ] {
            let mut changed = run.clone();
            changed[field] = replacement;
            assert_eq!(
                inspect_fixture(&fixture, &observations, pull.clone(), changed, jobs.clone()),
                Err(EvidenceError::IncompatibleRun)
            );
        }
        for (field, value) in [("/ref", json!("release")), ("/repo/id", json!(12))] {
            let mut other = run.clone();
            *other["pull_requests"][0]["base"]
                .pointer_mut(field)
                .unwrap() = value;
            assert_eq!(
                inspect_fixture(&fixture, &observations, pull.clone(), other, jobs.clone()),
                Err(EvidenceError::IncompatibleRun),
                "{field}"
            );
        }
        let mut second_run = false;
        let result = inspect_with(
            fixture.directory.path(),
            &fixture.target,
            &observations,
            None,
            |endpoint| {
                let value = match endpoint {
                    "repos/example/sample/pulls/97" => pull.clone(),
                    "repos/example/sample/actions/runs/100" => {
                        let mut current = run.clone();
                        if second_run {
                            current["run_attempt"] = json!(3);
                        }
                        second_run = true;
                        current
                    }
                    "repos/example/sample/actions/runs/100/attempts/2/jobs?per_page=100" => {
                        jobs.clone()
                    }
                    _ => panic!("unexpected endpoint {endpoint}"),
                };
                Ok(serde_json::to_vec(&value).unwrap())
            },
        );
        assert_eq!(result, Err(EvidenceError::ChangedDuringRead));
    }

    #[test]
    fn local_grafts_cannot_forge_checkout_parents_or_base_ancestry() {
        let mut fixture = fixture();
        let graft_file = fixture.directory.path().join(".git/info/grafts");
        fs::write(
            &graft_file,
            format!(
                "{} {} {}\n",
                fixture.wrong_parents.as_str(),
                fixture.target.base.as_str(),
                fixture.target.head.as_str()
            ),
        )
        .unwrap();
        let (pull, run, jobs) = responses(&fixture.target);
        let observations = [
            observe(&fixture.wrong_parents, 200),
            observe(&fixture.merge, 201),
        ];
        let result = inspect_fixture(&fixture, &observations, pull, run, jobs).unwrap();
        assert_eq!(result.jobs[0].checkout_claim_match, Checkout::Mismatch);
        assert_eq!(
            result.jobs[1].checkout_claim_match,
            Checkout::SyntheticMerge {
                commit: fixture.merge.clone(),
                tree: fixture.target.tree.clone()
            }
        );

        fixture.target.tree = id(fixture.directory.path(), "feature^{tree}");
        fs::write(
            &graft_file,
            format!(
                "{} {}\n",
                fixture.target.head.as_str(),
                fixture.target.base.as_str()
            ),
        )
        .unwrap();
        let (pull, run, jobs) = responses(&fixture.target);
        let observations = [
            observe(&fixture.target.head, 200),
            observe(&fixture.target.head, 201),
        ];
        let result = inspect_fixture(&fixture, &observations, pull, run, jobs).unwrap();
        assert_eq!(result.jobs[0].checkout_claim_match, Checkout::Mismatch);
        assert!(!result.all_required_job_claims_match());
    }

    #[test]
    fn direct_head_checkout_requires_base_ancestry() {
        let mut fixture = fixture();
        fixture.target.tree = id(fixture.directory.path(), "feature^{tree}");
        let (pull, run, jobs) = responses(&fixture.target);
        let observations = [
            observe(&fixture.target.head, 200),
            observe(&fixture.target.head, 201),
        ];
        let result = inspect_fixture(&fixture, &observations, pull, run, jobs).unwrap();
        assert_eq!(result.jobs[0].checkout_claim_match, Checkout::Mismatch);

        fixture.target.base = id(fixture.directory.path(), "feature^");
        let (pull, run, jobs) = responses(&fixture.target);
        let result = inspect_fixture(&fixture, &observations, pull, run, jobs).unwrap();
        assert!(result.all_required_job_claims_match());
        assert_eq!(
            result.jobs[0].checkout_claim_match,
            Checkout::Head {
                commit: fixture.target.head.clone(),
                tree: fixture.target.tree.clone()
            }
        );
    }
    #[test]
    fn verified_jobs_require_attested_checkout_and_matching_policy_reporter_and_attempt() {
        use verified::{Blocker, HostedRun, verify_with};
        let fixture = fixture();
        let path = fixture.directory.path();
        let target = &fixture.target;
        let input = PullIdentityRequest {
            root: path.display().to_string(),
            repository: "example/sample".into(),
            number: "97".into(),
            consent: true,
        };
        let (pull, run, jobs) = responses(target);
        let tree = id(path, "feature^{tree}");
        let test = |scenario: &str| {
            let mut plan = HostedRun {
                target: target.clone(),
                app: NonZeroU64::new(51).unwrap(),
                signer_commit: target.base.clone(),
                workflow_ref: "refs/heads/main".into(),
                claims: vec![observe(&fixture.merge, 200), observe(&fixture.merge, 201)],
            };
            if scenario == "replay" {
                plan.claims[1].attempt = NonZeroU64::new(1).unwrap();
            }
            if scenario == "wrong checkout" {
                plan.claims[0].commit = fixture.wrong_tree.clone();
            }
            if scenario == "missing" {
                plan.target.required_jobs.remove("Linux");
            }
            let mut identity_read = false;
            let mut get = |endpoint: &str| {
                let value = match endpoint {
                    "user" => {
                        identity_read = !identity_read;
                        json!({"id":1,"login":"reader"})
                    }
                    "repos/example/sample/pulls/97"
                        if scenario == "retargeted" && !identity_read =>
                    {
                        let mut other = pull.clone();
                        other["base"]["ref"] = json!("release");
                        other
                    }
                    "repos/example/sample/pulls/97" => pull.clone(),
                    "repos/example/sample/actions/runs/100" => run.clone(),
                    "repos/example/sample/actions/runs/100/attempts/2/jobs?per_page=100" => {
                        let mut j = jobs.clone();
                        if scenario == "skipped" {
                            j["jobs"][0]["conclusion"] = json!("skipped");
                        }
                        if scenario == "link" {
                            j["jobs"][1]["check_run_url"] = j["jobs"][0]["check_run_url"].clone();
                        }
                        j
                    }
                    "repos/example/sample/rules/branches/main?per_page=100" => json!([
                        {"type":"required_status_checks","parameters":{"required_status_checks":[{"context":"Linux","integration_id":if scenario=="app" {52} else {51}}],"strict_required_status_checks_policy":true}},
                        {"type":"workflows","parameters":{"workflows":[{"repository_id":9,"path":target.workflow_path,"sha":if scenario=="workflow" {&target.head} else {&target.base}}]}}
                    ]),
                    q if q.starts_with("query ") => {
                        json!({"data":{"repository":{"nameWithOwner":input.repository,"viewerPermission":"ADMIN","ref":{"name":"main","target":{"oid":target.base},"branchProtectionRule":null}}}})
                    }
                    q if q.ends_with(target.head.as_str()) => {
                        json!({"sha":target.head,"tree":{"sha":tree}})
                    }
                    _ => json!({"total_count":2,"check_runs":[
                        {"id":200,"app":{"id":51},"name":"Linux","head_sha":target.head,"status":"completed","conclusion":"success"},
                        {"id":201,"app":{"id":51},"name":"Windows","head_sha":target.head,"status":"completed","conclusion":"success"}
                    ]}),
                };
                Ok(serde_json::to_vec(&value).unwrap())
            };
            let PullIdentityObservation::Ready(expected) =
                observe_pull_identity_with(&input, &mut get)
            else {
                panic!()
            };
            verify_with(path, &input, &expected, &[plan], get, |manifest| {
                manifest.checkout == fixture.merge
                    && manifest.tree == target.tree
                    && manifest.job.get()
                        == if manifest.context == "Linux" {
                            200
                        } else {
                            201
                        }
                    && !(scenario == "unsigned" && manifest.context == "Windows")
            })
        };
        assert_eq!(test("valid").unwrap().len(), 2);
        for (case, problem) in [
            ("replay", Blocker::UnverifiedCheckout),
            ("retargeted", Blocker::Changed),
            ("unsigned", Blocker::UnverifiedCheckout),
            ("wrong checkout", Blocker::UnverifiedCheckout),
            ("app", Blocker::WrongReporter),
            ("workflow", Blocker::UnboundWorkflow),
            ("missing", Blocker::MissingOrAmbiguousJob),
            ("skipped", Blocker::FailedRun),
            ("link", Blocker::Read(EvidenceError::InvalidResponse)),
        ] {
            assert_eq!(test(case), Err(problem), "{case}");
        }
    }
}
