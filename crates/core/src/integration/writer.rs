//! Cooperative writer for a private local profile. GitHub mutations are not supported.
pub mod atomic;
use super::{
    review::{self, Assignment, Packet, Receipt, Scope},
    *,
};
use crate::github_evidence::{self as gh, PullIdentity, PullIdentityRequest, verified};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

#[derive(Debug, PartialEq, Eq)]
pub enum Block {
    Storage,
    Queue(Rejection),
    Untrusted,
    Review(review::Problem),
    Checks(verified::Blocker),
    Approval,
    Plan,
    Atomic(atomic::AtomicBlock),
    Changed,
}
impl From<Rejection> for Block {
    fn from(e: Rejection) -> Self {
        Self::Queue(e)
    }
}
impl From<review::Problem> for Block {
    fn from(e: review::Problem) -> Self {
        Self::Review(e)
    }
}

#[derive(Serialize, Deserialize)]
struct Record {
    repository: NonZeroU64,
    journal: Journal,
    assignments: BTreeMap<usize, Assignment>,
    receipts: BTreeMap<usize, Receipt>,
    observations: BTreeMap<usize, Observation>,
    #[serde(default)]
    admissions: BTreeMap<NonZeroU64, Admission>,
    #[serde(default)]
    atomic: BTreeMap<usize, atomic::AtomicRecord>,
}

impl Record {
    fn complete_admissions(&self) -> bool {
        let mut count = 0;
        for entry in &self.journal.entries {
            if let Event::DesktopSubmit {
                build,
                admission: expected,
            } = &entry.event
            {
                if !self
                    .admissions
                    .get(&build.isolation)
                    .is_some_and(|admission| fingerprint(admission).as_ref() == Ok(expected))
                {
                    return false;
                }
                count += 1;
            }
        }
        count == self.admissions.len()
    }
}

#[derive(Serialize, Deserialize)]
struct Admission {
    repository: String,
    branch: String,
    checkout: review::CheckedCheckout,
}

impl Admission {
    fn matches_target(&self, pull: &PullIdentity) -> bool {
        self.repository == pull.repository && self.branch == pull.base_branch
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesktopSubmission {
    pub revision: usize,
    pub checkout: String,
    #[serde(deserialize_with = "actor_id")]
    pub checks_observer: NonZeroU64,
    #[serde(deserialize_with = "actor_id")]
    pub builder: NonZeroU64,
    pub lane: Lane,
    pub risk: Risk,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum DesktopReview {
    Assign {
        revision: usize,
    },
    Export {
        revision: usize,
    },
    Import {
        revision: usize,
        ticket: String,
        result: ReviewResult,
        signature: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewerPin {
    id: NonZeroU64,
    login: String,
    public_key: String,
}

fn native_profile_value<T: serde::de::DeserializeOwned>(
    profile: &Path,
    filename: &str,
    repository: NonZeroU64,
    limit: u64,
) -> Option<T> {
    use std::io::Read;
    let dir = crate::skills::open_root(profile).ok()?;
    let file = crate::skills::open_regular(&dir, filename).ok()?;
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > limit {
        return None;
    }
    let mut values: BTreeMap<NonZeroU64, T> = serde_json::from_slice(&bytes).ok()?;
    values.remove(&repository)
}

fn reviewer_pin(profile: &Path, repository: NonZeroU64) -> Result<ReviewerPin, Block> {
    let pin: ReviewerPin =
        native_profile_value(profile, "reviewer-pins-v1.json", repository, 65536)
            .ok_or(Block::Untrusted)?;
    if !gh::valid_segment(&pin.login)
        || !pin.public_key.starts_with("ssh-ed25519 ")
        || pin.public_key.contains(['\n', '\r'])
        || pin.public_key.len() > 4096
    {
        return Err(Block::Untrusted);
    }
    Ok(pin)
}

fn actor_id<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<NonZeroU64, D::Error> {
    String::deserialize(deserializer)?
        .parse()
        .map_err(serde::de::Error::custom)
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
enum Observation {
    Bound { pull: [u8; 32], jobs: [u8; 32] },
    Legacy([u8; 32]),
}

fn fingerprint(value: &impl Serialize) -> Result<[u8; 32], Block> {
    Ok(Sha256::digest(serde_json::to_vec(value).map_err(|_| Block::Storage)?).into())
}

fn pull_fingerprint(pull: &PullIdentity) -> Result<[u8; 32], Block> {
    // The desktop representation omits numeric account, author and repository IDs.
    fingerprint(&(pull.repository_id, pull.author_id, pull.account_id, pull))
}

pub struct Writer {
    file: PathBuf,
    repository: NonZeroU64,
    policy: QueuePolicy,
    mode: QueueMode,
    initial_base: GitId,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Assessment {
    BlockedNoAtomicMerge,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HostedPlan {
    runs: Vec<verified::HostedRun>,
    platforms: BTreeMap<Platform, String>,
}

pub struct CandidateEvidence<'a> {
    pub scope: &'a Scope<'a>,
    pub input: &'a PullIdentityRequest,
    pub expected: &'a PullIdentity,
    pub runs: &'a [verified::HostedRun],
    pub platforms: BTreeMap<Platform, String>,
}

fn path(profile: &Path, repository: NonZeroU64, mode: QueueMode) -> PathBuf {
    let kind = match mode {
        QueueMode::Live => "observed",
        QueueMode::Simulation => "simulation",
    };
    profile.join(format!("queue-{repository}-{kind}.json"))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum History {
    None,
    Unreadable,
    StaleHead,
    StaleBase,
    StaleObservation,
    AwaitingReview,
    InReview,
    Reviewed,
    Checked {
        tree: GitId,
        platforms: BTreeSet<Platform>,
    },
    Denied,
    Withdrawn {
        cause: Option<EvidenceLoss>,
    },
    Merged,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CandidateView {
    #[serde(flatten)]
    pub history: History,
    #[serde(skip_serializing_if = "Option::is_none")]
    roles: Option<Roles>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Roles {
    lane: Lane,
    builder: usize,
    reviewer: Option<usize>,
}

impl Roles {
    fn recorded(queue: &Queue, candidate: &Candidate) -> Option<Self> {
        // First assignment order is stable across replay and appends, without publishing account IDs.
        let alias = |actor| {
            queue
                .audit()
                .iter()
                .filter_map(|entry| match &entry.event {
                    Event::Submit(build) | Event::DesktopSubmit { build, .. } => {
                        Some(build.builder)
                    }
                    Event::AssignReview { reviewer, .. } => Some(*reviewer),
                    _ => None,
                })
                .position(|assigned| assigned == actor)
                .map(|index| index + 1)
        };
        Some(Self {
            lane: candidate.build.lane,
            builder: alias(candidate.build.builder)?,
            reviewer: match candidate.review {
                ReviewState::Unassigned => None,
                ReviewState::Assigned { reviewer, .. } | ReviewState::Complete { reviewer, .. } => {
                    Some(alias(reviewer)?)
                }
            },
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HistoryView {
    pub observed: CandidateView,
    pub observed_revision: Option<usize>,
    pub assessment_available: bool,
    pub simulation: CandidateView,
    pub checked_at: Option<u64>,
    pub change: Option<AuditChange>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditChange {
    Neither,
    Observed,
    Simulation,
    Both,
}

impl HistoryView {
    pub(crate) fn read(
        profile: &Path,
        pull: &PullIdentity,
        previous: Option<&Self>,
        repository: Option<&Path>,
    ) -> Self {
        let state = |mode,
                     roles: &mut Option<Roles>,
                     revision: &mut Option<usize>,
                     assessment: &mut bool| {
            let file = path(profile, pull.repository_id, mode);
            let record: Record = match fs::read(file) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    *revision = Some(0);
                    return History::None;
                }
                Ok(bytes) => match serde_json::from_slice(&bytes) {
                    Ok(value) => value,
                    Err(_) => return History::Unreadable,
                },
                Err(_) => return History::Unreadable,
            };
            if record.repository != pull.repository_id || !record.complete_admissions() {
                return History::Unreadable;
            }
            let journal = record.journal.clone();
            let Ok(queue) = Queue::replay(
                journal.policy.clone(),
                mode,
                journal.initial_base.clone(),
                journal,
            ) else {
                return History::Unreadable;
            };
            if !atomic::valid_record(&record, &queue) {
                return History::Unreadable;
            }
            *revision = Some(queue.revision());
            let Ok(number) = pull.number.parse() else {
                return History::Unreadable;
            };
            let pr = PullRequest(number);
            let Some(candidate) = queue.candidates.get(&pr) else {
                return History::None;
            };
            *assessment = mode == QueueMode::Live
                && atomic::pending(&record).is_none()
                && pull.open
                && queue.policy.coordinator.0 == pull.account_id
                && candidate.disposition == Disposition::Pending
                && matches!(
                    candidate.review,
                    ReviewState::Complete {
                        result: ReviewResult::Accept,
                        ..
                    }
                )
                && record.admissions.contains_key(&candidate.build.isolation);
            if candidate.build.head != pull.head {
                return History::StaleHead;
            }
            if candidate.build.base != pull.base {
                return History::StaleBase;
            }
            if let Disposition::Withdrawn(reason) = &candidate.disposition {
                return History::Withdrawn {
                    cause: match reason {
                        Withdrawal::EvidenceLost { cause, .. } => Some(*cause),
                        _ => None,
                    },
                };
            }
            *roles = Roles::recorded(&queue, candidate);
            if mode == QueueMode::Live {
                if !pull.open
                    || candidate.build.author.0 != pull.author_id
                    || queue.policy.coordinator.0 != pull.account_id
                    || record
                        .admissions
                        .get(&candidate.build.isolation)
                        .is_some_and(|admission| !admission.matches_target(pull))
                {
                    return History::StaleObservation;
                }
                if let ReviewState::Assigned { ticket, .. } | ReviewState::Complete { ticket, .. } =
                    candidate.review
                {
                    let Some(saved) = record.assignments.get(&ticket.0) else {
                        return History::Unreadable;
                    };
                    if !saved.matches_review(candidate, queue.policy.coordinator) {
                        return History::Unreadable;
                    }
                    if let ReviewState::Complete { result, .. } = candidate.review
                        && !record
                            .receipts
                            .get(&ticket.0)
                            .is_some_and(|receipt| receipt.records(saved, result))
                    {
                        return History::Unreadable;
                    }
                    if !saved.matches_target(pull) {
                        return History::StaleObservation;
                    }
                    if let Some(repository) = repository
                        && let Some(admission) = record.admissions.get(&candidate.build.isolation)
                        && review::inspect_candidate_checkout(
                            repository,
                            Path::new(&admission.checkout.root),
                            pull,
                        )
                        .as_ref()
                            != Ok(&admission.checkout)
                    {
                        return History::StaleObservation;
                    }
                }
                if let Some(active) = queue
                    .active()
                    .filter(|attempt| attempt.pull_requests == [pr])
                {
                    let Some(permit) = queue.merge_permit() else {
                        return History::Unreadable;
                    };
                    return match record.observations.get(&active.id.0) {
                        Some(Observation::Bound { pull: saved, .. })
                            if pull_fingerprint(pull).as_ref() == Ok(saved) =>
                        {
                            History::Checked {
                                tree: permit.tree.clone(),
                                platforms: active.required.clone(),
                            }
                        }
                        Some(_) => History::StaleObservation,
                        None => History::Unreadable,
                    };
                }
            }
            match queue.candidate_status(pr) {
                Some(CandidateStatus::AwaitingReview) => History::AwaitingReview,
                Some(CandidateStatus::InReview) => History::InReview,
                Some(CandidateStatus::Reviewed) => History::Reviewed,
                Some(CandidateStatus::ChangesRequested | CandidateStatus::Rejected) => {
                    History::Denied
                }
                Some(CandidateStatus::StaleBase) => History::StaleBase,
                Some(CandidateStatus::Merged) if mode == QueueMode::Simulation => History::Merged,
                _ => History::Unreadable,
            }
        };
        let project = |mode| {
            let mut roles = None;
            let mut revision = None;
            let mut assessment = false;
            let history = state(mode, &mut roles, &mut revision, &mut assessment);
            if !matches!(
                history,
                History::AwaitingReview
                    | History::InReview
                    | History::Reviewed
                    | History::Checked { .. }
                    | History::Denied
            ) {
                roles = None;
            }
            if matches!(history, History::Unreadable) {
                assessment = false;
            }
            (CandidateView { history, roles }, revision, assessment)
        };
        let (observed, observed_revision, assessment_available) = project(QueueMode::Live);
        let (simulation, _, _) = project(QueueMode::Simulation);
        let change =
            previous.map(
                |old| match (old.observed != observed, old.simulation != simulation) {
                    (false, false) => AuditChange::Neither,
                    (true, false) => AuditChange::Observed,
                    (false, true) => AuditChange::Simulation,
                    (true, true) => AuditChange::Both,
                },
            );
        Self {
            observed,
            observed_revision,
            assessment_available,
            simulation,
            change,
            checked_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .map(|elapsed| elapsed.as_secs()),
        }
    }
}

impl Writer {
    pub fn new(
        profile: &Path,
        repository: NonZeroU64,
        policy: QueuePolicy,
        mode: QueueMode,
        initial_base: GitId,
    ) -> Self {
        Self {
            file: path(profile, repository, mode),
            repository,
            policy,
            mode,
            initial_base,
        }
    }
    fn load(&self) -> Result<(Record, Queue), Block> {
        let record: Record = match fs::read(&self.file) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| Block::Storage)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Record {
                repository: self.repository,
                journal: Queue::new(self.policy.clone(), self.mode, self.initial_base.clone())
                    .journal(),
                assignments: BTreeMap::new(),
                receipts: BTreeMap::new(),
                observations: BTreeMap::new(),
                admissions: BTreeMap::new(),
                atomic: BTreeMap::new(),
            },
            Err(_) => return Err(Block::Storage),
        };
        if record.repository != self.repository {
            return Err(Block::Changed);
        }
        if !record.complete_admissions() {
            return Err(Block::Storage);
        }
        let queue = Queue::replay(
            self.policy.clone(),
            self.mode,
            self.initial_base.clone(),
            record.journal.clone(),
        )?;
        if !atomic::valid_record(&record, &queue) {
            return Err(Block::Storage);
        }
        Ok((record, queue))
    }
    /// Read-only projection. A replayed permit is not an integration capability.
    pub fn snapshot(&self) -> Result<Queue, Block> {
        self.load().map(|(_, queue)| queue)
    }

    /// Private signed audit record, not an authorization.
    pub fn review(&self, pr: PullRequest) -> Result<Receipt, Block> {
        let (mut record, queue) = self.load()?;
        let candidate = queue.candidates.get(&pr).ok_or(Block::Untrusted)?;
        let ReviewState::Complete { ticket, .. } = candidate.review else {
            return Err(Block::Untrusted);
        };
        record.receipts.remove(&ticket.0).ok_or(Block::Untrusted)
    }

    fn lock(&self) -> Result<File, Block> {
        fs::create_dir_all(self.file.parent().ok_or(Block::Storage)?)
            .map_err(|_| Block::Storage)?;
        // Lock a stable sibling, never the journal inode replaced by persist.
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.file.with_extension("lock"))
            .map_err(|_| Block::Storage)?;
        lock.lock().map_err(|_| Block::Storage)?;
        Ok(lock)
    }

    fn update<T>(
        &self,
        revision: usize,
        change: impl FnOnce(&mut Queue, &mut Record) -> Result<T, Block>,
    ) -> Result<T, Block> {
        let _lock = self.lock()?;
        let (mut record, mut queue) = self.load()?;
        if queue.revision() != revision {
            return Err(Rejection::StaleRevision.into());
        }
        if atomic::pending(&record).is_some() {
            return Err(Block::Atomic(atomic::AtomicBlock::Pending));
        }
        let result = change(&mut queue, &mut record)?;
        record.journal = queue.journal();
        crate::persist(&self.file, &record).map_err(|_| Block::Storage)?;
        Ok(result)
    }

    /// Submit the local candidate without approving, checking or merging a pull request.
    pub(crate) fn submit_desktop_with(
        profile: &Path,
        input: &PullIdentityRequest,
        expected: &PullIdentity,
        submission: &DesktopSubmission,
        get: impl FnMut(&str) -> Result<Vec<u8>, gh::EvidenceError>,
    ) -> Result<(), Block> {
        let gh::PullIdentityObservation::Ready(current) =
            gh::observe_pull_identity_with(input, get)
        else {
            return Err(Block::Changed);
        };
        if current.as_ref() != expected || !current.open {
            return Err(Block::Changed);
        }
        let coordinator = Agent(current.account_id);
        let observer = Agent(submission.checks_observer);
        let file = path(profile, current.repository_id, QueueMode::Live);
        let (policy, base) = match fs::read(&file) {
            Ok(bytes) => {
                let record: Record = serde_json::from_slice(&bytes).map_err(|_| Block::Storage)?;
                if record.repository != current.repository_id
                    || record.journal.policy.coordinator != coordinator
                    || record.journal.policy.checks_observer != observer
                {
                    return Err(Block::Changed);
                }
                (record.journal.policy, record.journal.initial_base)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (
                QueuePolicy::new(coordinator, observer, PlatformRequirements::default())?,
                current.base.clone(),
            ),
            Err(_) => return Err(Block::Storage),
        };
        let writer = Self::new(
            profile,
            current.repository_id,
            policy,
            QueueMode::Live,
            base,
        );
        let pr = PullRequest(current.number.parse().map_err(|_| Block::Changed)?);
        writer.update(submission.revision, |queue, record| {
            let checkout = review::inspect_candidate_checkout(
                Path::new(&input.root),
                Path::new(&submission.checkout),
                &current,
            )?;
            if queue.candidates.values().any(|candidate| {
                !matches!(
                    candidate.disposition,
                    Disposition::Merged | Disposition::Withdrawn(_)
                ) && !record.admissions.contains_key(&candidate.build.isolation)
            }) {
                return Err(Block::Untrusted);
            }
            if queue.candidates.values().any(|candidate| {
                !matches!(
                    candidate.disposition,
                    Disposition::Merged | Disposition::Withdrawn(_)
                ) && record
                    .admissions
                    .get(&candidate.build.isolation)
                    .is_some_and(|prior| {
                        prior.checkout.root == checkout.root
                            || prior.checkout.identities[1] == checkout.identities[1]
                    })
            }) {
                return Err(Block::Queue(Rejection::CandidateInUse));
            }
            let isolation = (1..)
                .filter_map(NonZeroU64::new)
                .find(|value| !queue.isolations.contains(value))
                .ok_or(Block::Storage)?;
            let build = Build {
                pull_request: pr,
                lane: submission.lane,
                risk: submission.risk,
                author: Agent(current.author_id),
                builder: Agent(submission.builder),
                isolation,
                base: current.base.clone(),
                head: current.head.clone(),
                tree: checkout.tree.clone(),
            };
            let admission = Admission {
                repository: current.repository.clone(),
                branch: current.base_branch.clone(),
                checkout,
            };
            queue.record(
                submission.revision,
                Entry {
                    actor: coordinator,
                    event: Event::DesktopSubmit {
                        build,
                        admission: fingerprint(&admission)?,
                    },
                },
            )?;
            record.admissions.insert(isolation, admission);
            Ok(())
        })
    }

    fn desktop_writer(profile: &Path, pull: &PullIdentity) -> Result<Self, Block> {
        let file = path(profile, pull.repository_id, QueueMode::Live);
        let record: Record = serde_json::from_slice(&fs::read(file).map_err(|_| Block::Storage)?)
            .map_err(|_| Block::Storage)?;
        if record.repository != pull.repository_id
            || record.journal.policy.coordinator != Agent(pull.account_id)
            || !pull.open
        {
            return Err(Block::Changed);
        }
        Ok(Self::new(
            profile,
            pull.repository_id,
            record.journal.policy,
            QueueMode::Live,
            record.journal.initial_base,
        ))
    }

    pub(crate) fn desktop_assessment_with(
        profile: &Path,
        input: &PullIdentityRequest,
        expected: &PullIdentity,
        revision: usize,
        get: impl FnMut(&str) -> Result<Vec<u8>, gh::EvidenceError>,
        attest: impl FnMut(&verified::JobBinding) -> bool,
    ) -> Result<Assessment, Block> {
        let writer = Self::desktop_writer(profile, expected)?;
        let (record, queue) = writer.load()?;
        if queue.revision() != revision {
            return Err(Rejection::StaleRevision.into());
        }
        let pr = PullRequest(expected.number.parse().map_err(|_| Block::Changed)?);
        let candidate = queue.candidates.get(&pr).ok_or(Block::Untrusted)?;
        let ReviewState::Complete {
            reviewer,
            ticket,
            result: ReviewResult::Accept,
        } = candidate.review
        else {
            return Err(Block::Untrusted);
        };
        let admission = record
            .admissions
            .get(&candidate.build.isolation)
            .ok_or(Block::Untrusted)?;
        if candidate.disposition != Disposition::Pending {
            return Err(Block::Untrusted);
        }
        let pin = match reviewer_pin(profile, expected.repository_id) {
            Ok(pin) if reviewer == Agent(pin.id) => pin,
            _ => {
                writer.withdraw_evidence(&queue, pr, candidate, ticket, EvidenceLoss::Review)?;
                return Err(Block::Untrusted);
            }
        };
        let plan: Option<HostedPlan> = native_profile_value(
            profile,
            "hosted-plans-v1.json",
            expected.repository_id,
            262144,
        );
        let required = queue
            .policy
            .required_checks(candidate.build.lane, candidate.build.risk);
        let Some(plan) = plan.filter(|plan| {
            !plan.runs.is_empty()
                && plan.runs.len() <= 16
                && plan.platforms.keys().copied().collect::<BTreeSet<_>>() == required
                && plan.platforms.values().collect::<BTreeSet<_>>().len() == required.len()
                && plan
                    .runs
                    .iter()
                    .all(|run| run.claims.len() <= 100 && run.target.required_jobs.len() <= 100)
        }) else {
            if queue
                .active()
                .is_some_and(|attempt| attempt.pull_requests.contains(&pr))
            {
                writer.withdraw_evidence(
                    &queue,
                    pr,
                    candidate,
                    ticket,
                    EvidenceLoss::HostedChecks,
                )?;
            }
            return Err(Block::Plan);
        };
        let scope = Scope {
            repository: Path::new(&input.root),
            checkout: Path::new(&admission.checkout.root),
            reviewer_login: &pin.login,
            reviewer_public_key: &pin.public_key,
        };
        writer.assess_with(
            revision,
            &CandidateEvidence {
                scope: &scope,
                input,
                expected,
                runs: &plan.runs,
                platforms: plan.platforms,
            },
            get,
            attest,
        )
    }

    pub(crate) fn desktop_review_with(
        profile: &Path,
        input: &PullIdentityRequest,
        expected: &PullIdentity,
        action: &DesktopReview,
        mut get: impl FnMut(&str) -> Result<Vec<u8>, gh::EvidenceError>,
    ) -> Result<Option<Packet>, Block> {
        let gh::PullIdentityObservation::Ready(current) =
            gh::observe_pull_identity_with(input, &mut get)
        else {
            return Err(Block::Changed);
        };
        if current.as_ref() != expected || !current.open {
            return Err(Block::Changed);
        }
        let writer = Self::desktop_writer(profile, &current)?;
        let (record, queue) = writer.load()?;
        let revision = match action {
            DesktopReview::Assign { revision }
            | DesktopReview::Export { revision }
            | DesktopReview::Import { revision, .. } => *revision,
        };
        if queue.revision() != revision {
            return Err(Rejection::StaleRevision.into());
        }
        let pr = PullRequest(current.number.parse().map_err(|_| Block::Changed)?);
        let candidate = queue.candidates.get(&pr).ok_or(Block::Untrusted)?;
        let admission = record
            .admissions
            .get(&candidate.build.isolation)
            .ok_or(Block::Untrusted)?;
        if !admission.matches_target(&current) {
            return Err(Block::Changed);
        }
        let pin = reviewer_pin(profile, current.repository_id)?;
        let scope = Scope {
            repository: Path::new(&input.root),
            checkout: Path::new(&admission.checkout.root),
            reviewer_login: &pin.login,
            reviewer_public_key: &pin.public_key,
        };
        let reviewer = Agent(pin.id);
        let assigned = || -> Result<&Assignment, Block> {
            let ReviewState::Assigned {
                reviewer: assigned,
                ticket,
            } = candidate.review
            else {
                return Err(Block::Untrusted);
            };
            if assigned != reviewer || queue.candidate_status(pr) != Some(CandidateStatus::InReview)
            {
                return Err(Block::Untrusted);
            }
            let assignment = record.assignments.get(&ticket.0).ok_or(Block::Untrusted)?;
            if !assignment.matches_review(candidate, queue.policy.coordinator)
                || !assignment.matches_checkout(&admission.checkout)
            {
                return Err(Block::Changed);
            }
            Ok(assignment)
        };
        match action {
            DesktopReview::Assign { .. } => {
                scope.authorize(&current, reviewer, &mut get)?;
                writer
                    .assign(revision, &scope, &current, pr, reviewer)
                    .map(Some)
            }
            DesktopReview::Export { .. } => {
                let assignment = assigned()?;
                scope.authorize(&current, reviewer, &mut get)?;
                let packet = assignment.packet(&scope, &queue, pr, &current)?;
                if writer.snapshot()?.revision() != revision {
                    return Err(Rejection::StaleRevision.into());
                }
                Ok(Some(packet))
            }
            DesktopReview::Import {
                ticket,
                result,
                signature,
                ..
            } => {
                let assignment = assigned()?;
                if ticket != &assignment.ticket() || signature.len() > 16384 {
                    return Err(Block::Untrusted);
                }
                writer.grade_with(
                    revision,
                    &scope,
                    input,
                    pr,
                    (*result, signature.clone()),
                    get,
                )?;
                Ok(None)
            }
        }
    }

    /// Live reviews, checks and integration receipts require their authenticated paths.
    /// Raw append never records a live merge.
    pub fn append(&self, revision: usize, entry: Entry) -> Result<(), Block> {
        if matches!(
            entry.event,
            Event::DesktopSubmit { .. } | Event::PrepareAtomic { .. }
        ) || self.mode == QueueMode::Live
            && !matches!(
                entry.event,
                Event::Submit(_)
                    | Event::Withdraw { .. }
                    | Event::AdvanceBase { .. }
                    | Event::Finish { .. }
                    | Event::RetractCheck { .. }
            )
        {
            return Err(Block::Untrusted);
        }
        self.update(revision, |queue, _| Ok(queue.record(revision, entry)?))
    }

    pub fn assign(
        &self,
        revision: usize,
        scope: &Scope<'_>,
        pull: &PullIdentity,
        pr: PullRequest,
        reviewer: Agent,
    ) -> Result<Packet, Block> {
        if pull.repository_id != self.repository {
            return Err(Block::Changed);
        }
        self.update(revision, |queue, record| {
            queue.record(
                revision,
                Entry {
                    actor: self.policy.coordinator,
                    event: Event::AssignReview {
                        pull_request: pr,
                        reviewer,
                    },
                },
            )?;
            let (assignment, packet) = Assignment::issue(scope, queue, pr, pull)?;
            if record
                .admissions
                .get(&queue.candidates[&pr].build.isolation)
                .is_some_and(|admission| {
                    !admission.matches_target(pull)
                        || !assignment.matches_checkout(&admission.checkout)
                })
            {
                return Err(Block::Changed);
            }
            record.assignments.insert(revision, assignment);
            Ok(packet)
        })
    }

    pub fn grade(
        &self,
        revision: usize,
        scope: &Scope<'_>,
        input: &PullIdentityRequest,
        pr: PullRequest,
        result: ReviewResult,
        signature: String,
    ) -> Result<(), Block> {
        self.grade_with(
            revision,
            scope,
            input,
            pr,
            (result, signature),
            gh::github_get,
        )
    }
    pub(super) fn grade_with(
        &self,
        revision: usize,
        scope: &Scope<'_>,
        input: &PullIdentityRequest,
        pr: PullRequest,
        verdict: (ReviewResult, String),
        get: impl FnMut(&str) -> Result<Vec<u8>, gh::EvidenceError>,
    ) -> Result<(), Block> {
        let (mut record, queue) = self.load()?;
        let ticket = queue.review_ticket(pr).ok_or(Block::Untrusted)?;
        let assignment = record
            .assignments
            .remove(&ticket.0)
            .ok_or(Block::Untrusted)?;
        let receipt = assignment.receive(verdict.0, verdict.1);
        let (entry, _) = receipt.check_with(scope, &queue, input, get)?;
        self.update(revision, |queue, record| {
            queue.record(revision, entry)?;
            record.receipts.insert(ticket.0, receipt);
            Ok(())
        })
    }

    fn withdraw_evidence(
        &self,
        queue: &Queue,
        pr: PullRequest,
        candidate: &Candidate,
        ticket: ReviewTicket,
        cause: EvidenceLoss,
    ) -> Result<(), Block> {
        self.append(
            queue.revision(),
            Entry {
                actor: self.policy.coordinator,
                event: Event::Withdraw {
                    pull_request: pr,
                    isolation: candidate.build.isolation,
                    head: candidate.build.head.clone(),
                    attempt: queue
                        .active()
                        .filter(|a| a.pull_requests.contains(&pr))
                        .map(|a| a.id),
                    reason: Withdrawal::EvidenceLost { ticket, cause },
                },
            },
        )
    }

    pub fn assess(
        &self,
        revision: usize,
        evidence: &CandidateEvidence<'_>,
    ) -> Result<Assessment, Block> {
        self.assess_with(revision, evidence, gh::github_get, verified::attested)
    }

    pub(super) fn assess_with(
        &self,
        revision: usize,
        evidence: &CandidateEvidence<'_>,
        mut get: impl FnMut(&str) -> Result<Vec<u8>, gh::EvidenceError>,
        attest: impl FnMut(&verified::JobBinding) -> bool,
    ) -> Result<Assessment, Block> {
        if self.mode != QueueMode::Live || evidence.expected.repository_id != self.repository {
            return Err(Block::Untrusted);
        }
        let (record, queue) = self.load()?;
        if queue.revision() != revision {
            return Err(Rejection::StaleRevision.into());
        }
        let pr = PullRequest(
            evidence
                .expected
                .number
                .parse()
                .map_err(|_| Block::Changed)?,
        );
        let candidate = queue.candidates.get(&pr).ok_or(Block::Changed)?;
        let ReviewState::Complete {
            ticket,
            result: ReviewResult::Accept,
            reviewer,
        } = candidate.review
        else {
            return Err(Block::Untrusted);
        };
        let result = (|| {
            let receipt = record.receipts.get(&ticket.0).ok_or(Block::Untrusted)?;
            let assignment = record.assignments.get(&ticket.0).ok_or(Block::Untrusted)?;
            if !assignment.matches_review(candidate, queue.policy.coordinator)
                || !receipt.records(assignment, ReviewResult::Accept)
                || record
                    .admissions
                    .get(&candidate.build.isolation)
                    .is_some_and(|admission| !assignment.matches_checkout(&admission.checkout))
            {
                return Err(Block::Untrusted);
            }
            let accepted = Entry {
                actor: reviewer,
                event: Event::Review {
                    ticket,
                    result: ReviewResult::Accept,
                },
            };
            let check_review = |get: &mut _| -> Result<(), Block> {
                let (entry, pull) =
                    receipt.check_with(evidence.scope, &queue, evidence.input, get)?;
                if !pull.readiness.ready() {
                    return Err(Block::Approval);
                }
                if pull.as_ref() != evidence.expected {
                    return Err(Block::Changed);
                }
                if entry != accepted {
                    return Err(Block::Untrusted);
                }
                Ok(())
            };
            check_review(&mut get)?;
            let jobs = verified::verify_with(
                evidence.scope.checkout,
                evidence.input,
                evidence.expected,
                evidence.runs,
                &mut get,
                attest,
            )
            .map_err(Block::Checks)?;
            if jobs
                .iter()
                .any(|job| job.tree != candidate.build.tree || &job.checkout != receipt.checkout())
            {
                return Err(Block::Changed);
            }
            check_review(&mut get)?;
            let stamp = Observation::Bound {
                pull: pull_fingerprint(evidence.expected)?,
                jobs: fingerprint(&(&jobs, &evidence.platforms))?,
            };
            if let Some(active) = queue.active() {
                if active.pull_requests != [pr] {
                    return Err(Block::Queue(Rejection::IntegrationBusy));
                }
                if record.observations.get(&active.id.0) != Some(&stamp) {
                    return Err(Block::Changed);
                }
            }
            Ok((jobs, stamp))
        })();
        let (jobs, stamp) = match result {
            Ok(jobs) => jobs,
            Err(problem) => {
                let cause = match &problem {
                    Block::Queue(_) | Block::Storage | Block::Plan | Block::Atomic(_) => {
                        return Err(problem);
                    }
                    Block::Review(_) | Block::Untrusted => EvidenceLoss::Review,
                    Block::Checks(verified::Blocker::Changed) | Block::Changed => {
                        EvidenceLoss::ObservationChanged
                    }
                    Block::Checks(_) => EvidenceLoss::HostedChecks,
                    Block::Approval => EvidenceLoss::Approval,
                };
                self.withdraw_evidence(&queue, pr, candidate, ticket, cause)?;
                return Err(problem);
            }
        };
        self.update(revision, |q, record| {
            if q.active().is_none() {
                q.record(
                    revision,
                    Entry {
                        actor: self.policy.coordinator,
                        event: Event::Start {
                            pull_requests: vec![pr],
                            base: candidate.build.base.clone(),
                            head: candidate.build.head.clone(),
                        },
                    },
                )?;
            }
            let active = q.active().ok_or(Block::Untrusted)?;
            if active.pull_requests != [pr] {
                return Err(Block::Untrusted);
            }
            let id = active.id;
            record.observations.insert(id.0, stamp);
            for platform in active.required.clone() {
                let context = evidence.platforms.get(&platform).ok_or(Block::Untrusted)?;
                let job = jobs
                    .iter()
                    .find(|job| job.context == *context)
                    .ok_or(Block::Untrusted)?;
                let report = CheckReport {
                    attempt: id,
                    head: job.head.clone(),
                    platform,
                    outcome: CheckOutcome::Passed,
                    source: CheckSource::Hosted {
                        run: job.run,
                        job: job.job,
                    },
                };
                if let Some(old) = q.active().and_then(|a| a.checks().get(&platform)) {
                    if old != &report {
                        return Err(Block::Changed);
                    }
                } else {
                    q.record(
                        q.revision(),
                        Entry {
                            actor: self.policy.checks_observer,
                            event: Event::Check(report),
                        },
                    )?;
                }
            }
            q.merge_permit().ok_or(Block::Untrusted)?;
            Ok(Assessment::BlockedNoAtomicMerge)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interruption_before_commit_and_corrupt_storage_never_replace_good_history() {
        let profile = tempfile::tempdir().unwrap();
        let id = |n| NonZeroU64::new(n).unwrap();
        let base: GitId = "b".repeat(40).try_into().unwrap();
        let policy =
            QueuePolicy::new(Agent(id(1)), Agent(id(2)), PlatformRequirements::default()).unwrap();
        let writer = Writer::new(
            profile.path(),
            id(3),
            policy,
            QueueMode::Simulation,
            base.clone(),
        );
        let next: GitId = "c".repeat(40).try_into().unwrap();
        let advance = |previous, main| Entry {
            actor: Agent(id(1)),
            event: Event::AdvanceBase { previous, main },
        };
        writer
            .append(0, advance(base.clone(), next.clone()))
            .unwrap();
        let cancelled: Result<(), Block> = writer.update(1, |queue, _| {
            queue.record(1, advance(next.clone(), base))?;
            Err(Block::Storage)
        });
        assert_eq!(cancelled, Err(Block::Storage));
        assert_eq!(writer.snapshot().unwrap().base(), &next);
        fs::write(&writer.file, b"{").unwrap();
        assert!(matches!(writer.snapshot(), Err(Block::Storage)));
        assert_eq!(fs::read(&writer.file).unwrap(), b"{");
    }
}
