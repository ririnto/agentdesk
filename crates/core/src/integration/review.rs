//! Blinded, signed review of a committed patch in a registered detached checkout.
use super::{
    Agent, Build, CandidateStatus, Entry, Event, GitId, PullRequest, Queue, QueueMode,
    ReviewResult, ReviewState, ReviewTicket,
};
use crate::{
    git::{self, Worktree},
    github_evidence::{
        self as gh, EvidenceError, PullIdentity, PullIdentityObservation, PullIdentityRequest,
    },
    skills::{open_root, root_identity},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    num::NonZeroU64,
    path::Path,
    process::{Command, Stdio},
};

const NAMESPACE: &str = "agentdesk-review-v1";
const MAX_PATCH: u64 = 4 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    Assignment,
    Stale,
    Checkout,
    Artifact,
    Authority,
    Signature,
}

/// Trusted operator inputs. The signer pin is not taken from the receipt or checkout.
pub struct Scope<'a> {
    pub repository: &'a Path,
    pub checkout: &'a Path,
    pub reviewer_login: &'a str,
    pub reviewer_public_key: &'a str,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Binding {
    repository_id: NonZeroU64,
    repository: String,
    branch: String,
    coordinator: Agent,
    reviewer: Agent,
    key: [u8; 32],
    ticket: ReviewTicket,
    build: Build,
    checkout: GitId,
    worktree: String,
    identities: [[u8; 32]; 3],
    digest: [u8; 32],
}

/// Private audit mapping. Never send this or the queue journal to a grader.
#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub struct Assignment {
    nonce: String,
    binding: Binding,
}

#[derive(Clone, Debug, Serialize)]
pub struct Packet {
    pub ticket: String,
    pub patch: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
pub struct Receipt {
    assignment: Assignment,
    result: ReviewResult,
    signature: String,
}

fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}
fn directory(path: &Path) -> Result<[u8; 32], Problem> {
    let dir = open_root(path).map_err(|_| Problem::Checkout)?;
    let id = root_identity(&dir).map_err(|_| Problem::Checkout)?;
    Ok(digest(
        &serde_json::to_vec(&id).map_err(|_| Problem::Checkout)?,
    ))
}

fn patch(root: &Path, build: &Build) -> Result<Vec<u8>, Problem> {
    let mut child = git::git_command(
        root,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-renames",
            "--binary",
            "--full-index",
            build.base.as_str(),
            build.tree.as_str(),
            "--",
        ],
    )
    .env("GIT_NO_REPLACE_OBJECTS", "1")
    .stdin(Stdio::null())
    .stderr(Stdio::null())
    .stdout(Stdio::piped())
    .spawn()
    .map_err(|_| Problem::Artifact)?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .expect("piped stdout")
        .take(MAX_PATCH + 1)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.is_empty() || bytes.len() as u64 > MAX_PATCH {
        let _ = child.kill();
        let _ = child.wait();
        return Err(Problem::Artifact);
    }
    if !child.wait().is_ok_and(|status| status.success()) {
        return Err(Problem::Artifact);
    }
    Ok(bytes)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct CheckedCheckout {
    pub(super) root: String,
    pub(super) commit: GitId,
    pub(super) tree: GitId,
    pub(super) identities: [[u8; 32]; 3],
}

pub(super) fn inspect_candidate_checkout(
    repository: &Path,
    checkout: &Path,
    pull: &PullIdentity,
) -> Result<CheckedCheckout, Problem> {
    let workspace = Worktree::inspect(checkout).map_err(|_| Problem::Checkout)?;
    let root = Path::new(&workspace.root);
    let source = repository.canonicalize().map_err(|_| Problem::Checkout)?;
    if root.canonicalize().map_err(|_| Problem::Checkout)?
        != checkout.canonicalize().map_err(|_| Problem::Checkout)?
        || source == root
        || !Worktree::inspect(&source)
            .map_err(|_| Problem::Checkout)?
            .linked_worktrees
            .iter()
            .any(|link| Path::new(&link.root) == root)
        || workspace.changed != 0
        || workspace.branch.is_some()
        || !root.join(".git").is_file()
        || !workspace.linked_worktrees.iter().any(|link| {
            Path::new(&link.root)
                .canonicalize()
                .is_ok_and(|path| path == source)
        })
    {
        return Err(Problem::Checkout);
    }
    let origin = git::git_command(
        &source,
        &["config", "--local", "--get-all", "remote.origin.url"],
    )
    .output()
    .map_err(|_| Problem::Checkout)?;
    let remote = std::str::from_utf8(&origin.stdout)
        .map_err(|_| Problem::Checkout)?
        .trim_end_matches(['\r', '\n'])
        .trim_end_matches(".git");
    if !origin.status.success()
        || !["https://github.com/", "git@github.com:"]
            .iter()
            .any(|prefix| {
                remote
                    .strip_prefix(prefix)
                    .is_some_and(|name| name.eq_ignore_ascii_case(&pull.repository))
            })
    {
        return Err(Problem::Checkout);
    }
    let identity = workspace.evidence.checkout.ok_or(Problem::Checkout)?;
    if !matches!(
        gh::inspect_checkout(
            root,
            &pull.base,
            &pull.head,
            &identity.tree,
            &identity.commit
        ),
        gh::Checkout::Head { .. } | gh::Checkout::SyntheticMerge { .. }
    ) || !git::commit_identity(root, &pull.head).is_some_and(|(tree, _)| tree == pull.head_tree)
    {
        return Err(Problem::Checkout);
    }
    let common = workspace
        .common_directory
        .as_deref()
        .ok_or(Problem::Checkout)?;
    let identities = [
        directory(&source)?,
        directory(root)?,
        directory(Path::new(common))?,
    ];
    Ok(CheckedCheckout {
        root: workspace.root,
        commit: identity.commit,
        tree: identity.tree,
        identities,
    })
}

impl Scope<'_> {
    fn bind(
        &self,
        queue: &Queue,
        pr: PullRequest,
        pull: &PullIdentity,
    ) -> Result<(Binding, Vec<u8>), Problem> {
        let candidate = queue.candidates.get(&pr).ok_or(Problem::Assignment)?;
        let (ticket, reviewer) = match candidate.review {
            ReviewState::Assigned { ticket, reviewer }
            | ReviewState::Complete {
                ticket, reviewer, ..
            } => (ticket, reviewer),
            _ => return Err(Problem::Assignment),
        };
        let build = &candidate.build;
        if queue.mode != QueueMode::Live
            || !matches!(
                queue.candidate_status(pr),
                Some(
                    CandidateStatus::InReview
                        | CandidateStatus::Reviewed
                        | CandidateStatus::ChangesRequested
                )
            )
            || !pull.open
            || pull.number != pr.0.to_string()
            || pull.author_id != build.author.0
            || pull.account_id != queue.policy.coordinator.0
            || pull.base != build.base
            || pull.head != build.head
        {
            return Err(Problem::Stale);
        }
        let checkout = inspect_candidate_checkout(self.repository, self.checkout, pull)?;
        if checkout.tree != build.tree {
            return Err(Problem::Checkout);
        }
        let root = Path::new(&checkout.root);
        let bytes = patch(root, build)?;
        Ok((
            Binding {
                repository_id: pull.repository_id,
                repository: pull.repository.clone(),
                branch: pull.base_branch.clone(),
                coordinator: queue.policy.coordinator,
                reviewer,
                key: digest(self.reviewer_public_key.as_bytes()),
                ticket,
                build: build.clone(),
                checkout: checkout.commit,
                worktree: checkout.root,
                identities: checkout.identities,
                digest: digest(&bytes),
            },
            bytes,
        ))
    }
}

impl Assignment {
    // Local history can compare recorded identities, not re-establish authority.
    pub(super) fn matches_review(&self, candidate: &super::Candidate, coordinator: Agent) -> bool {
        let saved = &self.binding;
        let (ticket, reviewer) = match candidate.review {
            ReviewState::Assigned { ticket, reviewer }
            | ReviewState::Complete {
                ticket, reviewer, ..
            } => (ticket, reviewer),
            ReviewState::Unassigned => return false,
        };
        saved.build == candidate.build
            && saved.coordinator == coordinator
            && saved.ticket == ticket
            && saved.reviewer == reviewer
    }

    pub(super) fn matches_checkout(&self, checkout: &CheckedCheckout) -> bool {
        self.binding.worktree == checkout.root
            && self.binding.checkout == checkout.commit
            && self.binding.build.tree == checkout.tree
            && self.binding.identities == checkout.identities
    }

    pub(super) fn matches_target(&self, pull: &PullIdentity) -> bool {
        self.binding.repository_id == pull.repository_id
            && self.binding.repository == pull.repository
            && self.binding.branch == pull.base_branch
    }

    pub fn issue(
        scope: &Scope<'_>,
        queue: &Queue,
        pr: PullRequest,
        pull: &PullIdentity,
    ) -> Result<(Self, Packet), Problem> {
        if queue.candidate_status(pr) != Some(CandidateStatus::InReview) {
            return Err(Problem::Assignment);
        }
        let (binding, patch) = scope.bind(queue, pr, pull)?;
        let assignment = Self {
            nonce: uuid::Uuid::new_v4().to_string(),
            binding,
        };
        let packet = Packet {
            ticket: assignment.ticket(),
            patch,
        };
        Ok((assignment, packet))
    }
    pub(super) fn packet(
        &self,
        scope: &Scope<'_>,
        queue: &Queue,
        pr: PullRequest,
        pull: &PullIdentity,
    ) -> Result<Packet, Problem> {
        let (binding, patch) = scope.bind(queue, pr, pull)?;
        if binding != self.binding {
            return Err(Problem::Stale);
        }
        Ok(Packet {
            ticket: self.ticket(),
            patch,
        })
    }

    pub(super) fn ticket(&self) -> String {
        use std::fmt::Write;
        let mut ticket = String::with_capacity(64);
        for byte in digest(&serde_json::to_vec(self).expect("serializable binding")) {
            write!(ticket, "{byte:02x}").expect("string write");
        }
        ticket
    }
    pub fn receive(self, result: ReviewResult, signature: String) -> Receipt {
        Receipt {
            assignment: self,
            result,
            signature,
        }
    }
}

impl Packet {
    pub fn ballot(&self, result: ReviewResult) -> Vec<u8> {
        serde_json::to_vec(&(&self.ticket, digest(&self.patch), result))
            .expect("serializable ballot")
    }
}

#[derive(Deserialize)]
struct Permission {
    permission: String,
    user: User,
}
#[derive(Deserialize)]
struct User {
    id: NonZeroU64,
    login: String,
}

impl Scope<'_> {
    pub(super) fn authorize(
        &self,
        pull: &PullIdentity,
        reviewer: Agent,
        get: &mut impl FnMut(&str) -> Result<Vec<u8>, EvidenceError>,
    ) -> Result<(), Problem> {
        if !gh::valid_segment(self.reviewer_login) {
            return Err(Problem::Authority);
        }
        let permission: Permission = gh::read(
            get,
            &format!(
                "repos/{}/collaborators/{}/permission",
                pull.repository, self.reviewer_login
            ),
        )
        .map_err(|_| Problem::Authority)?;
        if permission.user.id != reviewer.0
            || !permission
                .user
                .login
                .eq_ignore_ascii_case(self.reviewer_login)
            || !matches!(
                permission.permission.as_str(),
                "admin" | "write" | "maintain"
            )
        {
            return Err(Problem::Authority);
        }
        Ok(())
    }
}

impl Receipt {
    pub(super) fn records(&self, assignment: &Assignment, result: ReviewResult) -> bool {
        self.assignment == *assignment && self.result == result
    }

    pub(super) fn checkout(&self) -> &GitId {
        &self.assignment.binding.checkout
    }
    pub fn check(
        &self,
        scope: &Scope<'_>,
        queue: &Queue,
        input: &PullIdentityRequest,
    ) -> Result<Entry, Problem> {
        self.check_with(scope, queue, input, gh::github_get)
            .map(|(entry, _)| entry)
    }
    pub(super) fn check_with(
        &self,
        scope: &Scope<'_>,
        queue: &Queue,
        input: &PullIdentityRequest,
        mut get: impl FnMut(&str) -> Result<Vec<u8>, EvidenceError>,
    ) -> Result<(Entry, Box<PullIdentity>), Problem> {
        let binding = &self.assignment.binding;
        let PullIdentityObservation::Ready(pull) = gh::observe_pull_identity_with(input, &mut get)
        else {
            return Err(Problem::Stale);
        };
        let (now, patch) = scope.bind(queue, binding.build.pull_request, &pull)?;
        if now != *binding {
            return Err(Problem::Stale);
        }
        scope.authorize(&pull, binding.reviewer, &mut get)?;
        let ballot = Packet {
            ticket: self.assignment.ticket(),
            patch,
        }
        .ballot(self.result);
        if !verify_signature(scope.reviewer_public_key, &ballot, &self.signature).unwrap_or(false) {
            return Err(Problem::Signature);
        }
        Ok((
            Entry {
                actor: binding.reviewer,
                event: Event::Review {
                    ticket: binding.ticket,
                    result: self.result,
                },
            },
            pull,
        ))
    }
}

fn verify_signature(public_key: &str, ballot: &[u8], signature: &str) -> std::io::Result<bool> {
    if public_key.contains(['\n', '\r'])
        || !public_key.starts_with("ssh-ed25519 ")
        || signature.len() > 16384
    {
        return Ok(false);
    }
    let dir = tempfile::tempdir()?;
    let allowed = dir.path().join("allowed");
    let sig = dir.path().join("ballot.sig");
    std::fs::write(&allowed, format!("reviewer {public_key}\n"))?;
    std::fs::write(&sig, signature)?;
    let mut child = Command::new("ssh-keygen")
        .args(["-Y", "verify", "-I", "reviewer", "-n", NAMESPACE, "-f"])
        .arg(allowed)
        .arg("-s")
        .arg(sig)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let sent = child.stdin.take().expect("piped stdin").write_all(ballot);
    Ok(child.wait()?.success() && sent.is_ok())
}

#[cfg(test)]
mod tests;
