//! Job assertions become trusted only at the pinned hosted-builder boundary.
use super::{
    BasePolicy, Checkout, CheckoutClaim, EvidenceError, EvidenceTarget, HeadCheckObservation,
    JobConclusion, JobStatus, PullIdentity, PullIdentityObservation, PullIdentityRequest,
    github_get, inspect_with, observe_pull_identity_with,
};
use crate::integration::{GitId, PullRequest};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    num::NonZeroU64,
    path::Path,
    process::{Command, Stdio},
};

/// Operator policy, never populated from pull request content or check names.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostedRun {
    pub target: EvidenceTarget,
    pub app: NonZeroU64,
    pub signer_commit: GitId,
    pub workflow_ref: String,
    pub claims: Vec<CheckoutClaim>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Blocker {
    Changed,
    IncompletePolicy,
    IncompleteChecks,
    UnboundWorkflow,
    MissingOrAmbiguousJob,
    FailedRun,
    WrongReporter,
    UnverifiedCheckout,
    Read(EvidenceError),
}

/// The exact compact JSON file the trusted builder must attest, without a trailing newline.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct JobBinding {
    pub repository_id: NonZeroU64,
    pub repository: String,
    pub pull_request: PullRequest,
    pub branch: String,
    pub base: GitId,
    pub head: GitId,
    pub tree: GitId,
    pub checkout: GitId,
    pub workflow: NonZeroU64,
    pub path: String,
    pub workflow_ref: String,
    pub signer_commit: GitId,
    pub context: String,
    pub app: NonZeroU64,
    pub run: NonZeroU64,
    pub attempt: NonZeroU64,
    pub job: NonZeroU64,
}

pub(crate) fn attested(job: &JobBinding) -> bool {
    let Ok(mut file) = tempfile::NamedTempFile::new() else {
        return false;
    };
    if serde_json::to_writer(&mut file, job).is_err() {
        return false;
    }
    let signer = format!("{}/{}", job.repository, job.path);
    Command::new("gh")
        .args(["attestation", "verify"])
        .arg(file.path())
        .args([
            "--hostname",
            "github.com",
            "--repo",
            &job.repository,
            "--signer-workflow",
            &signer,
            "--signer-digest",
            job.signer_commit.as_str(),
            "--source-digest",
            job.checkout.as_str(),
            "--deny-self-hosted-runners",
        ])
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Re-observe an explicitly selected PR. Returns evidence only, never a merge authorization.
pub fn verify(
    repository: &Path,
    input: &PullIdentityRequest,
    expected: &PullIdentity,
    runs: &[HostedRun],
) -> Result<Vec<JobBinding>, Blocker> {
    verify_with(repository, input, expected, runs, github_get, attested)
}

pub(crate) fn verify_with(
    repository: &Path,
    input: &PullIdentityRequest,
    expected: &PullIdentity,
    runs: &[HostedRun],
    mut get: impl FnMut(&str) -> Result<Vec<u8>, EvidenceError>,
    mut attest: impl FnMut(&JobBinding) -> bool,
) -> Result<Vec<JobBinding>, Blocker> {
    let current = |observation| matches!(observation, PullIdentityObservation::Ready(pull) if pull.open && pull.as_ref() == expected);
    if !current(observe_pull_identity_with(input, &mut get)) {
        return Err(Blocker::Changed);
    }
    let BasePolicy::Reported(policy) = &expected.rules else {
        return Err(Blocker::IncompletePolicy);
    };
    let HeadCheckObservation::Reported {
        checks,
        partial: false,
    } = &expected.checks
    else {
        return Err(Blocker::IncompleteChecks);
    };
    let Some(first) = runs.first() else {
        return Err(Blocker::MissingOrAmbiguousJob);
    };
    if !crate::git::commit_identity(repository, &expected.head)
        .is_some_and(|(tree, _)| tree == expected.head_tree)
    {
        return Err(Blocker::UnverifiedCheckout);
    }
    for required in &policy.workflows {
        let matching = runs.iter().filter(|run| {
            run.target.workflow_path == required.path
                && required.repository_id == expected.repository_id
                && required
                    .sha
                    .as_ref()
                    .is_none_or(|sha| sha == &run.signer_commit)
                && required
                    .reference
                    .as_ref()
                    .is_none_or(|reference| reference == &run.workflow_ref)
        });
        if matching.count() != 1 {
            return Err(Blocker::UnboundWorkflow);
        }
    }
    let mut covered = BTreeSet::new();
    let mut bindings = Vec::new();
    for plan in runs {
        let target = &plan.target;
        if format!("{}/{}", target.owner, target.repository) != expected.repository
            || target.pull_request.0.to_string() != expected.number
            || target.base != expected.base
            || target.head != expected.head
            || target.tree != first.target.tree
            || plan.workflow_ref.trim().is_empty()
        {
            return Err(Blocker::Changed);
        }
        let run = inspect_with(repository, target, &plan.claims, Some(expected), &mut get)
            .map_err(|error| match error {
                EvidenceError::StalePullRequest | EvidenceError::ChangedDuringRead => {
                    Blocker::Changed
                }
                other => Blocker::Read(other),
            })?;
        if !run.successful || run.repository_id != expected.repository_id {
            return Err(Blocker::FailedRun);
        }
        for job in run.jobs {
            let mut reports = checks.iter().filter(|c| c.name == job.name);
            let (Some(report), None, Some(job_id)) = (reports.next(), reports.next(), job.id)
            else {
                return Err(Blocker::MissingOrAmbiguousJob);
            };
            if !covered.insert(job.name.clone()) {
                return Err(Blocker::MissingOrAmbiguousJob);
            }
            if job.state != super::JobState::Passed {
                return Err(Blocker::FailedRun);
            }
            if report.id != job_id.to_string()
                || report.app_id != Some(plan.app.to_string())
                || report.status != JobStatus::Completed
                || report.conclusion != Some(JobConclusion::Success)
                || policy.checks.iter().any(|c| {
                    c.context == job.name && c.app_id.is_some() && c.app_id != report.app_id
                })
            {
                return Err(Blocker::WrongReporter);
            }
            let checkout = match job.checkout_claim_match {
                Checkout::Head { commit, .. } | Checkout::SyntheticMerge { commit, .. } => commit,
                _ => return Err(Blocker::UnverifiedCheckout),
            };
            bindings.push(JobBinding {
                repository_id: expected.repository_id,
                repository: expected.repository.clone(),
                pull_request: run.pull_request,
                branch: expected.base_branch.clone(),
                base: run.base.clone(),
                head: run.pr_head.clone(),
                tree: run.expected_tree.clone(),
                checkout,
                workflow: run.workflow,
                path: run.workflow_path.clone(),
                workflow_ref: plan.workflow_ref.clone(),
                signer_commit: plan.signer_commit.clone(),
                context: job.name,
                app: plan.app,
                run: run.run,
                attempt: run.attempt,
                job: job_id,
            });
        }
    }
    if policy.checks.iter().any(|c| !covered.contains(&c.context)) {
        return Err(Blocker::MissingOrAmbiguousJob);
    }
    if !bindings.iter().all(&mut attest) {
        return Err(Blocker::UnverifiedCheckout);
    }
    if !current(observe_pull_identity_with(input, &mut get)) {
        return Err(Blocker::Changed);
    }
    Ok(bindings)
}
