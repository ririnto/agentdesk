//! Deterministic policy for a single repository's pull-request queue.

pub mod review;
pub mod writer;

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::NonZeroU64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct GitId(String);

impl TryFrom<String> for GitId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            Ok(Self(value.to_ascii_lowercase()))
        } else {
            Err("a full Git object ID is required")
        }
    }
}

impl GitId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agent(pub NonZeroU64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PullRequest(pub NonZeroU64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lane {
    Feature,
    Performance,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Risk {
    Routine,
    CriticalCore,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Platform {
    Linux,
    MacOs,
    Windows,
}

const ALL_PLATFORMS: [Platform; 3] = [Platform::Linux, Platform::MacOs, Platform::Windows];
const MAX_BATCH: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformRequirements {
    pub feature: BTreeSet<Platform>,
    pub performance: BTreeSet<Platform>,
}

impl Default for PlatformRequirements {
    fn default() -> Self {
        Self {
            feature: ALL_PLATFORMS.into(),
            performance: ALL_PLATFORMS.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "PolicyFields")]
pub struct QueuePolicy {
    coordinator: Agent,
    checks_observer: Agent,
    required: PlatformRequirements,
}

#[derive(Deserialize)]
struct PolicyFields {
    coordinator: Agent,
    checks_observer: Agent,
    required: PlatformRequirements,
}

impl TryFrom<PolicyFields> for QueuePolicy {
    type Error = &'static str;

    fn try_from(fields: PolicyFields) -> Result<Self, Self::Error> {
        Self::new(fields.coordinator, fields.checks_observer, fields.required)
            .map_err(|_| "separate actors and nonempty platform requirements are required")
    }
}

impl QueuePolicy {
    pub fn new(
        coordinator: Agent,
        checks_observer: Agent,
        required: PlatformRequirements,
    ) -> Result<Self, Rejection> {
        if coordinator == checks_observer
            || required.feature.is_empty()
            || required.performance.is_empty()
        {
            return Err(Rejection::InvalidPolicy);
        }
        Ok(Self {
            coordinator,
            checks_observer,
            required,
        })
    }

    fn required_checks(&self, lane: Lane, risk: Risk) -> BTreeSet<Platform> {
        if risk == Risk::CriticalCore {
            return ALL_PLATFORMS.into();
        }
        match lane {
            Lane::Feature => self.required.feature.clone(),
            Lane::Performance => self.required.performance.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueueMode {
    Live,
    Simulation,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Build {
    pub pull_request: PullRequest,
    pub lane: Lane,
    pub risk: Risk,
    pub author: Agent,
    pub builder: Agent,
    pub isolation: NonZeroU64,
    pub base: GitId,
    pub head: GitId,
    pub tree: GitId,
}

/// The review endpoint can expose this ticket without build or lane metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewTicket(usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttemptId(usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewResult {
    Accept,
    RequestChanges,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckOutcome {
    Passed,
    Failed,
    Skipped,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckSource {
    Hosted { run: NonZeroU64, job: NonZeroU64 },
    Simulation,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckReport {
    pub attempt: AttemptId,
    pub head: GitId,
    pub platform: Platform,
    pub outcome: CheckOutcome,
    pub source: CheckSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Resolution {
    EvaluateChecks,
    Conflict,
    EvidenceUnavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Withdrawal {
    Closed,
    HeadChanged {
        current: GitId,
    },
    ReviewDismissed {
        ticket: ReviewTicket,
    },
    EvidenceLost {
        ticket: ReviewTicket,
        cause: EvidenceLoss,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceLoss {
    Review,
    HostedChecks,
    Approval,
    ObservationChanged,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    Submit(Build),
    DesktopSubmit {
        build: Build,
        admission: [u8; 32],
    },
    AssignReview {
        pull_request: PullRequest,
        reviewer: Agent,
    },
    Review {
        ticket: ReviewTicket,
        result: ReviewResult,
    },
    Start {
        pull_requests: Vec<PullRequest>,
        base: GitId,
        head: GitId,
    },
    Check(CheckReport),
    RetractCheck {
        attempt: AttemptId,
        head: GitId,
        platform: Platform,
        source: CheckSource,
    },
    Withdraw {
        pull_request: PullRequest,
        isolation: NonZeroU64,
        head: GitId,
        attempt: Option<AttemptId>,
        reason: Withdrawal,
    },
    Finish {
        attempt: AttemptId,
        resolution: Resolution,
    },
    AdvanceBase {
        previous: GitId,
        main: GitId,
    },
    PrepareAtomic {
        attempt: AttemptId,
        intent: [u8; 32],
    },
    ObserveMerge {
        attempt: AttemptId,
        pull_request: PullRequest,
        base: GitId,
        head: GitId,
        merge: GitId,
        tree: GitId,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub actor: Agent,
    pub event: Event,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Journal {
    policy: QueuePolicy,
    mode: QueueMode,
    initial_base: GitId,
    entries: Vec<Entry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandidateStatus {
    AwaitingReview,
    InReview,
    Reviewed,
    ChangesRequested,
    Rejected,
    Withdrawn,
    StaleBase,
    Merged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    StaleRevision,
    InvalidPolicy,
    Unauthorized,
    InvalidBuild,
    AlreadyMerged,
    CandidateInUse,
    InvalidReview,
    InvalidBatch,
    IntegrationBusy,
    StaleAttempt,
    InvalidCheck,
    MissingEvidence,
    MergeReady,
    InvalidMerge,
    InvalidBase,
    InvalidWithdrawal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub id: AttemptId,
    pub pull_requests: Vec<PullRequest>,
    pub base: GitId,
    pub head: GitId,
    pub required: BTreeSet<Platform>,
    probe: bool,
    checks: BTreeMap<Platform, CheckReport>,
}

impl Attempt {
    pub fn checks(&self) -> &BTreeMap<Platform, CheckReport> {
        &self.checks
    }

    fn all_passed(&self) -> bool {
        self.required.iter().all(|platform| {
            self.checks
                .get(platform)
                .is_some_and(|check| check.outcome == CheckOutcome::Passed)
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct MergePermit<'a> {
    attempt: AttemptId,
    pull_request: PullRequest,
    base: &'a GitId,
    head: &'a GitId,
    tree: &'a GitId,
}

impl<'a> MergePermit<'a> {
    pub fn attempt(&self) -> AttemptId {
        self.attempt
    }

    pub fn pull_request(&self) -> PullRequest {
        self.pull_request
    }

    pub fn base(&self) -> &'a GitId {
        self.base
    }

    pub fn head(&self) -> &'a GitId {
        self.head
    }

    pub fn tree(&self) -> &'a GitId {
        self.tree
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ReviewState {
    Unassigned,
    Assigned {
        reviewer: Agent,
        ticket: ReviewTicket,
    },
    Complete {
        ticket: ReviewTicket,
        reviewer: Agent,
        result: ReviewResult,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Disposition {
    Pending,
    Rejected,
    Withdrawn(Withdrawal),
    Merged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Candidate {
    build: Build,
    review: ReviewState,
    solo: bool,
    disposition: Disposition,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Queue {
    policy: QueuePolicy,
    mode: QueueMode,
    base: GitId,
    initial_base: GitId,
    audit: Vec<Entry>,
    candidates: BTreeMap<PullRequest, Candidate>,
    order: Vec<PullRequest>,
    isolations: BTreeSet<NonZeroU64>,
    hosted_jobs: BTreeSet<NonZeroU64>,
    probes: VecDeque<Vec<PullRequest>>,
    active: Option<Attempt>,
}

impl Queue {
    pub fn new(policy: QueuePolicy, mode: QueueMode, base: GitId) -> Self {
        Self {
            policy,
            mode,
            initial_base: base.clone(),
            base,
            audit: Vec::new(),
            candidates: BTreeMap::new(),
            order: Vec::new(),
            isolations: BTreeSet::new(),
            hosted_jobs: BTreeSet::new(),
            probes: VecDeque::new(),
            active: None,
        }
    }

    pub fn replay(
        policy: QueuePolicy,
        mode: QueueMode,
        base: GitId,
        journal: Journal,
    ) -> Result<Self, Rejection> {
        if policy != journal.policy || mode != journal.mode || base != journal.initial_base {
            return Err(Rejection::InvalidPolicy);
        }
        let mut queue = Self::new(policy, mode, base);
        for entry in journal.entries {
            queue.record(queue.revision(), entry)?;
        }
        Ok(queue)
    }

    pub fn revision(&self) -> usize {
        self.audit.len()
    }

    pub fn base(&self) -> &GitId {
        &self.base
    }

    pub fn audit(&self) -> &[Entry] {
        &self.audit
    }

    pub fn journal(&self) -> Journal {
        Journal {
            policy: self.policy.clone(),
            mode: self.mode,
            initial_base: self.initial_base.clone(),
            entries: self.audit.clone(),
        }
    }

    pub fn active(&self) -> Option<&Attempt> {
        self.active.as_ref()
    }

    pub fn review_ticket(&self, pull_request: PullRequest) -> Option<ReviewTicket> {
        match self.candidates.get(&pull_request)?.review {
            ReviewState::Assigned { ticket, .. } => Some(ticket),
            _ => None,
        }
    }

    pub fn candidate_status(&self, pull_request: PullRequest) -> Option<CandidateStatus> {
        let candidate = self.candidates.get(&pull_request)?;
        Some(match candidate.disposition {
            Disposition::Merged => CandidateStatus::Merged,
            Disposition::Rejected => CandidateStatus::Rejected,
            Disposition::Withdrawn(_) => CandidateStatus::Withdrawn,
            Disposition::Pending if candidate.build.base != self.base => CandidateStatus::StaleBase,
            Disposition::Pending => match candidate.review {
                ReviewState::Unassigned => CandidateStatus::AwaitingReview,
                ReviewState::Assigned { .. } => CandidateStatus::InReview,
                ReviewState::Complete {
                    result: ReviewResult::Accept,
                    ..
                } => CandidateStatus::Reviewed,
                ReviewState::Complete {
                    result: ReviewResult::RequestChanges,
                    ..
                } => CandidateStatus::ChangesRequested,
            },
        })
    }

    pub fn next_batch(&self) -> Vec<PullRequest> {
        if self.active.is_some() {
            return Vec::new();
        }
        if let Some(probe) = self.probes.front() {
            return probe.clone();
        }
        let mut ready = self
            .order
            .iter()
            .copied()
            .filter(|&pr| self.candidate_status(pr) == Some(CandidateStatus::Reviewed));
        let Some(first) = ready.next() else {
            return Vec::new();
        };
        let build = &self.candidates[&first];
        let mut batch = vec![first];
        if build.solo || build.build.risk == Risk::CriticalCore {
            return batch;
        }
        for pr in ready.take(MAX_BATCH - 1) {
            let candidate = &self.candidates[&pr];
            if candidate.solo
                || candidate.build.risk == Risk::CriticalCore
                || candidate.build.lane != build.build.lane
                || batch
                    .iter()
                    .any(|member| self.candidates[member].build.builder == candidate.build.builder)
            {
                break;
            }
            batch.push(pr);
        }
        batch
    }

    pub fn merge_permit(&self) -> Option<MergePermit<'_>> {
        if self.mode != QueueMode::Live {
            return None;
        }
        self.ready_merge()
    }

    fn ready_merge(&self) -> Option<MergePermit<'_>> {
        let active = self.active.as_ref()?;
        let &[pull_request] = active.pull_requests.as_slice() else {
            return None;
        };
        if active.probe || !active.all_passed() {
            return None;
        }
        Some(MergePermit {
            attempt: active.id,
            pull_request,
            base: &active.base,
            head: &active.head,
            tree: &self.candidates[&pull_request].build.tree,
        })
    }

    /// The caller must serialize appends or use durable compare-and-swap on this revision.
    pub fn record(&mut self, expected_revision: usize, entry: Entry) -> Result<(), Rejection> {
        if expected_revision != self.revision() {
            return Err(Rejection::StaleRevision);
        }
        use Event::*;
        let allowed = match &entry.event {
            Review { .. } => true,
            Check(_) | RetractCheck { .. } => entry.actor == self.policy.checks_observer,
            _ => entry.actor == self.policy.coordinator,
        };
        if !allowed {
            return Err(Rejection::Unauthorized);
        }
        match &entry.event {
            Submit(build) | DesktopSubmit { build, .. } => self.submit(build)?,
            AssignReview {
                pull_request,
                reviewer,
            } => self.assign(*pull_request, *reviewer)?,
            Review { ticket, result } => self.review(entry.actor, *ticket, *result)?,
            Start {
                pull_requests,
                base,
                head,
            } => self.start(pull_requests, base, head)?,
            Check(report) => self.record_check(report)?,
            RetractCheck {
                attempt,
                head,
                platform,
                source,
            } => {
                self.retract_check(*attempt, head, *platform, *source)?;
            }
            Withdraw {
                pull_request,
                isolation,
                head,
                attempt,
                reason,
            } => {
                self.withdraw(*pull_request, *isolation, head, *attempt, reason)?;
            }
            Finish {
                attempt,
                resolution,
            } => self.finish(*attempt, *resolution)?,
            AdvanceBase { previous, main } => {
                if previous != &self.base || previous == main {
                    return Err(Rejection::InvalidBase);
                }
                self.base = main.clone();
                self.active = None;
                self.probes.clear();
            }
            PrepareAtomic { attempt, .. } => {
                let permit = self.merge_permit().ok_or(Rejection::MissingEvidence)?;
                if permit.attempt != *attempt || self.audit.iter().any(|entry| {
                    matches!(&entry.event, Event::PrepareAtomic { attempt: prior, .. } if prior == attempt)
                }) {
                    return Err(Rejection::InvalidMerge);
                }
            }
            ObserveMerge {
                attempt,
                pull_request,
                base,
                head,
                merge,
                tree,
            } => {
                let permit = self.ready_merge().ok_or(Rejection::MissingEvidence)?;
                if permit.attempt != *attempt
                    || permit.pull_request != *pull_request
                    || permit.base != base
                    || permit.head != head
                    || permit.tree != tree
                    || merge == base
                {
                    return Err(Rejection::InvalidMerge);
                }
                self.candidates.get_mut(pull_request).unwrap().disposition = Disposition::Merged;
                self.base = merge.clone();
                self.active = None;
            }
        }
        self.audit.push(entry);
        Ok(())
    }

    fn submit(&mut self, build: &Build) -> Result<(), Rejection> {
        let pr = build.pull_request;
        if self
            .active
            .as_ref()
            .is_some_and(|attempt| attempt.pull_requests.contains(&pr))
            || self.probes.iter().any(|probe| probe.contains(&pr))
        {
            return Err(Rejection::CandidateInUse);
        }
        let existing = self.candidates.get(&pr);
        if existing.is_some_and(|candidate| candidate.disposition == Disposition::Merged) {
            return Err(Rejection::AlreadyMerged);
        }
        if build.builder == self.policy.coordinator
            || build.builder == self.policy.checks_observer
            || build.base != self.base
            || build.head == build.base
            || self.isolations.contains(&build.isolation)
            || existing.is_some_and(|candidate| {
                candidate.build.head == build.head
                    && !matches!(candidate.disposition, Disposition::Withdrawn(_))
            })
        {
            return Err(Rejection::InvalidBuild);
        }
        if existing.is_none() {
            self.order.push(pr);
        }
        self.isolations.insert(build.isolation);
        self.candidates.insert(
            pr,
            Candidate {
                build: build.clone(),
                review: ReviewState::Unassigned,
                solo: false,
                disposition: Disposition::Pending,
            },
        );
        Ok(())
    }

    fn assign(&mut self, pr: PullRequest, reviewer: Agent) -> Result<(), Rejection> {
        let ticket = ReviewTicket(self.revision());
        if self.candidate_status(pr) != Some(CandidateStatus::AwaitingReview) {
            return Err(Rejection::InvalidReview);
        }
        let candidate = self.candidates.get_mut(&pr).unwrap();
        if reviewer == candidate.build.author
            || reviewer == candidate.build.builder
            || reviewer == self.policy.coordinator
            || reviewer == self.policy.checks_observer
        {
            return Err(Rejection::InvalidReview);
        }
        candidate.review = ReviewState::Assigned { reviewer, ticket };
        Ok(())
    }

    fn review(
        &mut self,
        actor: Agent,
        ticket: ReviewTicket,
        result: ReviewResult,
    ) -> Result<(), Rejection> {
        let pr = self
            .candidates
            .iter()
            .find_map(|(&pr, candidate)| {
                (candidate.review
                    == ReviewState::Assigned {
                        reviewer: actor,
                        ticket,
                    })
                .then_some(pr)
            })
            .ok_or(Rejection::InvalidReview)?;
        if self.candidate_status(pr) != Some(CandidateStatus::InReview) {
            return Err(Rejection::InvalidReview);
        }
        self.candidates.get_mut(&pr).unwrap().review = ReviewState::Complete {
            ticket,
            reviewer: actor,
            result,
        };
        Ok(())
    }

    fn start(&mut self, prs: &[PullRequest], base: &GitId, head: &GitId) -> Result<(), Rejection> {
        if self.active.is_some() {
            return Err(Rejection::IntegrationBusy);
        }
        if prs.is_empty() || prs != self.next_batch() || base != &self.base || head == base {
            return Err(Rejection::InvalidBatch);
        }
        if prs.len() == 1 {
            if head != &self.candidates[&prs[0]].build.head {
                return Err(Rejection::InvalidBatch);
            }
        } else if prs.iter().any(|pr| head == &self.candidates[pr].build.head) {
            return Err(Rejection::InvalidBatch);
        }
        let required = prs
            .iter()
            .flat_map(|pr| {
                let build = &self.candidates[pr].build;
                self.policy.required_checks(build.lane, build.risk)
            })
            .collect();
        self.active = Some(Attempt {
            id: AttemptId(self.revision()),
            pull_requests: prs.to_vec(),
            base: base.clone(),
            head: head.clone(),
            probe: self.probes.pop_front().is_some(),
            required,
            checks: BTreeMap::new(),
        });
        Ok(())
    }

    fn record_check(&mut self, report: &CheckReport) -> Result<(), Rejection> {
        let active = self
            .active
            .as_mut()
            .filter(|attempt| attempt.id == report.attempt)
            .ok_or(Rejection::StaleAttempt)?;
        let source_matches = matches!(
            (self.mode, report.source),
            (QueueMode::Live, CheckSource::Hosted { .. })
                | (QueueMode::Simulation, CheckSource::Simulation)
        );
        if active.head != report.head
            || !source_matches
            || !active.required.contains(&report.platform)
            || active.checks.contains_key(&report.platform)
            || matches!(report.source, CheckSource::Hosted { job, .. } if self.hosted_jobs.contains(&job))
        {
            return Err(Rejection::InvalidCheck);
        }
        if let CheckSource::Hosted { job, .. } = report.source {
            self.hosted_jobs.insert(job);
        }
        active.checks.insert(report.platform, report.clone());
        Ok(())
    }

    fn retract_check(
        &mut self,
        id: AttemptId,
        head: &GitId,
        platform: Platform,
        source: CheckSource,
    ) -> Result<(), Rejection> {
        let active = self
            .active
            .as_ref()
            .filter(|attempt| attempt.id == id)
            .ok_or(Rejection::StaleAttempt)?;
        if &active.head != head
            || !active
                .checks
                .get(&platform)
                .is_some_and(|report| report.source == source)
        {
            return Err(Rejection::InvalidCheck);
        }
        self.abandon_active(None);
        Ok(())
    }

    fn withdraw(
        &mut self,
        pr: PullRequest,
        isolation: NonZeroU64,
        head: &GitId,
        attempt: Option<AttemptId>,
        reason: &Withdrawal,
    ) -> Result<(), Rejection> {
        let candidate = self
            .candidates
            .get_mut(&pr)
            .ok_or(Rejection::InvalidWithdrawal)?;
        let active = self
            .active
            .as_ref()
            .filter(|active| active.pull_requests.contains(&pr))
            .map(|active| active.id);
        if candidate.disposition != Disposition::Pending
            || candidate.build.isolation != isolation
            || &candidate.build.head != head
            || active != attempt
            || matches!(reason, Withdrawal::HeadChanged { current } if current == head)
            || matches!(reason, Withdrawal::ReviewDismissed { ticket } | Withdrawal::EvidenceLost {ticket, ..} if !matches!(candidate.review, ReviewState::Complete {ticket: current, ..} if current == *ticket))
        {
            return Err(Rejection::InvalidWithdrawal);
        }
        candidate.disposition = Disposition::Withdrawn(reason.clone());
        if active.is_some() {
            self.abandon_active(Some(pr));
        }
        self.probes.retain_mut(|group| {
            group.retain(|member| *member != pr);
            !group.is_empty()
        });
        Ok(())
    }

    fn abandon_active(&mut self, withdrawn: Option<PullRequest>) {
        let mut active = self.active.take().unwrap();
        if active.probe {
            active
                .pull_requests
                .retain(|member| Some(*member) != withdrawn);
            if !active.pull_requests.is_empty() {
                self.probes.push_front(active.pull_requests);
            }
        }
    }

    fn finish(&mut self, id: AttemptId, resolution: Resolution) -> Result<(), Rejection> {
        let active = self
            .active
            .as_ref()
            .filter(|attempt| attempt.id == id)
            .ok_or(Rejection::StaleAttempt)?;
        let failed = active
            .checks
            .values()
            .any(|check| check.outcome == CheckOutcome::Failed);
        match resolution {
            Resolution::EvaluateChecks if !failed && !active.all_passed() => {
                return Err(Rejection::MissingEvidence);
            }
            Resolution::EvaluateChecks
                if !failed && !active.probe && active.pull_requests.len() == 1 =>
            {
                return Err(Rejection::MergeReady);
            }
            Resolution::EvidenceUnavailable if failed || active.all_passed() => {
                return Err(Rejection::InvalidCheck);
            }
            Resolution::Conflict if !active.checks.is_empty() => {
                return Err(Rejection::InvalidCheck);
            }
            _ => {}
        }
        if resolution == Resolution::EvidenceUnavailable {
            self.abandon_active(None);
            return Ok(());
        }
        let prs = self.active.take().unwrap().pull_requests;
        if failed || resolution == Resolution::Conflict {
            if let &[pr] = prs.as_slice() {
                self.candidates.get_mut(&pr).unwrap().disposition = Disposition::Rejected;
            } else {
                let middle = prs.len().div_ceil(2);
                self.probes.push_front(prs[middle..].to_vec());
                self.probes.push_front(prs[..middle].to_vec());
            }
        } else {
            for pr in prs {
                self.candidates.get_mut(&pr).unwrap().solo = true;
            }
        }
        Ok(())
    }
}
