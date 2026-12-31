//! Read-only observations of one explicitly selected GitHub Actions run.

use crate::integration::{GitId, PullRequest};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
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

#[derive(Debug, Clone)]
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
#[derive(Debug, Clone)]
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
struct Pull {
    number: NonZeroU64,
    head: Revision,
    base: Revision,
    state: String,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct RunPull {
    number: NonZeroU64,
    head: Revision,
    base: Revision,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct Run {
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
    inspect_with(repository, target, claims, github_get)
}

fn github_get(endpoint: &str) -> Result<Vec<u8>, EvidenceError> {
    let mut child = Command::new("gh")
        .args([
            "api",
            "--hostname",
            "github.com",
            "--method",
            "GET",
            endpoint,
        ])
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

fn read<T: for<'a> Deserialize<'a>>(
    get: &mut impl FnMut(&str) -> Result<Vec<u8>, EvidenceError>,
    endpoint: &str,
) -> Result<T, EvidenceError> {
    let bytes = get(endpoint)?;
    if bytes.len() as u64 > MAX_RESPONSE {
        return Err(EvidenceError::InvalidResponse);
    }
    serde_json::from_slice(&bytes).map_err(|_| EvidenceError::InvalidResponse)
}

fn valid_segment(value: &str) -> bool {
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
    pub repository: String,
    pub number: String,
    pub account: String,
    pub open: bool,
    pub head: GitId,
    pub base: GitId,
    pub head_tree: GitId,
    pub checks: HeadCheckObservation,
    pub base_branch: String,
    pub rules: RulesetChecks,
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RulesetChecks {
    Reported { checks: Vec<RequiredCheck> },
    Incomplete,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct RequiredCheck {
    context: String,
    app_id: Option<String>,
    strict: bool,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum BranchRule {
    RequiredStatusChecks {
        parameters: CheckParameters,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct CheckParameters {
    required_status_checks: Vec<CheckContext>,
    strict_required_status_checks_policy: bool,
}

#[derive(Deserialize)]
struct CheckContext {
    context: String,
    integration_id: Option<NonZeroU64>,
}

fn observe_rules(
    get: &mut impl FnMut(&str) -> Result<Vec<u8>, EvidenceError>,
    prefix: &str,
    branch: &str,
) -> RulesetChecks {
    // A full page cannot establish that GitHub returned every applicable rule.
    const PAGE_SIZE: usize = 100;
    let branch = utf8_percent_encode(branch, NON_ALPHANUMERIC);
    let endpoint = format!("{prefix}/rules/branches/{branch}?per_page={PAGE_SIZE}");
    let Ok(rules) = read::<Vec<BranchRule>>(get, &endpoint) else {
        return RulesetChecks::Unavailable;
    };
    if rules.len() >= PAGE_SIZE {
        return RulesetChecks::Incomplete;
    }
    let mut checks = BTreeSet::new();
    for rule in rules {
        let BranchRule::RequiredStatusChecks { parameters } = rule else {
            continue;
        };
        for check in parameters.required_status_checks {
            if check.context.trim().is_empty()
                || check.context.len() > 256
                || check.context.chars().any(char::is_control)
            {
                return RulesetChecks::Unavailable;
            }
            checks.insert(RequiredCheck {
                context: check.context,
                app_id: check.integration_id.map(|id| id.to_string()),
                strict: parameters.strict_required_status_checks_policy,
            });
            if checks.len() > MAX_JOBS {
                return RulesetChecks::Incomplete;
            }
        }
    }
    RulesetChecks::Reported {
        checks: checks.into_iter().collect(),
    }
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct Account {
    id: NonZeroU64,
    login: String,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct PullRepository {
    full_name: String,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct PullBase {
    #[serde(rename = "ref")]
    branch: String,
    sha: GitId,
    repo: PullRepository,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct ObservedPull {
    number: NonZeroU64,
    head: Revision,
    base: PullBase,
    state: String,
}

#[derive(Debug, Deserialize)]
struct ObservedCommit {
    sha: GitId,
    tree: Revision,
}

pub(crate) fn observe_pull_identity(input: &PullIdentityRequest) -> PullIdentityObservation {
    observe_pull_identity_with(input, github_get)
}

fn observe_pull_identity_with(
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
        let checks = observe_head_checks(&mut get, &prefix, &pull.head.sha);
        let rules = observe_rules(&mut get, &prefix, &pull.base.branch);
        if read::<ObservedPull>(&mut get, &endpoint)? != pull
            || read::<Account>(&mut get, "user")? != account
        {
            return Err(EvidenceError::ChangedDuringRead);
        }
        Ok(Ready(Box::new(PullIdentity {
            repository: pull.base.repo.full_name,
            number: pull.number.to_string(),
            account: account.login,
            open: pull.state == "open",
            head: pull.head.sha,
            base: pull.base.sha,
            base_branch: pull.base.branch,
            rules,
            head_tree: commit.tree.sha,
            checks,
        })))
    })();
    result.unwrap_or_else(|error| Unavailable {
        problem: if error == EvidenceError::ChangedDuringRead {
            Problem::ChangedDuringRead
        } else {
            Problem::Unavailable
        },
    })
}

fn inspect_with(
    repository: &Path,
    target: &EvidenceTarget,
    claims: &[CheckoutClaim],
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
    let pull: Pull = read(&mut get, &pull_endpoint)?;
    if pull.number != target.pull_request.0
        || pull.state != "open"
        || pull.base.sha != target.base
        || pull.head.sha != target.head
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
        || run.pull_requests[0].base != pull.base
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
                            (Some(observation), None) => {
                                inspect_checkout(repository, target, &observation.commit)
                            }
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
    if read::<Pull>(&mut get, &pull_endpoint)? != pull
        || read::<Run>(&mut get, &run_endpoint)? != run
    {
        return Err(EvidenceError::ChangedDuringRead);
    }
    Ok(RunEvidence {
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

fn inspect_checkout(repository: &Path, target: &EvidenceTarget, commit: &GitId) -> Checkout {
    let Some((tree, parents)) = crate::git::commit_identity(repository, commit) else {
        return Checkout::Unknown;
    };
    if tree != target.tree {
        return Checkout::Mismatch;
    }
    if commit == &target.head && crate::git::is_ancestor(repository, &target.base, commit) {
        return Checkout::Head {
            commit: commit.clone(),
            tree,
        };
    }
    if parents.len() == 2 && parents[0] == target.base && parents[1] == target.head {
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
                    "user" => json!({"id":1,"login":"fixture-account"}),
                    "repos/fictional/atlas/pulls/7" => {
                        reads += 1;
                        json!({"number":7,"head":{"sha":if reads == 1 || retarget { &head } else { &base }},"base":{"ref":if reads == 1 || !retarget { "release/v1" } else { "main" },"sha":base,"repo":{"full_name":"fictional/atlas"}},"state":"open"})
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
    fn ruleset_checks_distinguish_empty_incomplete_and_unusable_responses() {
        let observe = |rules: Value| {
            observe_rules(
                &mut |_| Ok(serde_json::to_vec(&rules).unwrap()),
                "repos/fictional/atlas",
                "main",
            )
        };
        assert_eq!(
            observe(json!([{"type":"pull_request"}])),
            RulesetChecks::Reported { checks: vec![] }
        );
        assert_eq!(
            observe(json!(vec![json!({"type":"deletion"}); 100])),
            RulesetChecks::Incomplete
        );
        for parameters in [
            json!({}),
            json!({"required_status_checks":[{"context":"\nbuild"}],"strict_required_status_checks_policy":false}),
            json!({"required_status_checks":[{"context":"build","integration_id":0}],"strict_required_status_checks_policy":true}),
        ] {
            assert_eq!(
                observe(json!([{"type":"required_status_checks","parameters":parameters}])),
                RulesetChecks::Unavailable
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
        let pull = json!({"number":97, "state":"open", "head":{"sha":target.head}, "base":{"sha":target.base}});
        let run = json!({
            "id":100, "run_attempt":2, "workflow_id":42, "path":".github/workflows/checks.yaml",
            "event":"pull_request", "head_sha":target.head, "status":"completed", "conclusion":"success",
            "pull_requests":[{"number":97,"head":{"sha":target.head},"base":{"sha":target.base}}]
        });
        let job = |name, id| {
            json!({
                "id":id,"run_id":100,"run_attempt":2,"head_sha":target.head,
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
        let mut second_run = false;
        let result = inspect_with(
            fixture.directory.path(),
            &fixture.target,
            &observations,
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
}
