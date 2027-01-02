//! Native adapter contract only. No installed provider implements this protocol.
use super::*;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct IntentId(String);

impl TryFrom<String> for IntentId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let id = Uuid::parse_str(&value).map_err(|_| "invalid intent ID")?;
        if id.get_version_num() != 4 || id.to_string() != value {
            return Err("invalid intent ID");
        }
        Ok(Self(value))
    }
}

impl IntentId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntegrationTarget {
    pub repository_id: NonZeroU64,
    pub repository: String,
    pub branch: String,
    pub account: NonZeroU64,
    pub pull_request: PullRequest,
    pub attempt: AttemptId,
    pub revision: usize,
    pub base: GitId,
    pub head: GitId,
    pub tree: GitId,
    pub pull_digest: [u8; 32],
    pub jobs_digest: [u8; 32],
    pub review_digest: [u8; 32],
    pub policy_digest: [u8; 32],
    pub admission_digest: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AtomicContract {
    /// Atomic comparison of exact refs, tree, reviewed and hosted evidence, approval and authority.
    /// Acceptance durably publishes an authenticated, immutable receipt with the merge commit.
    ExactMergeV1,
    HeadOnly,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AtomicAuthority {
    pub provider: String,
    pub repository_id: NonZeroU64,
    pub account: NonZeroU64,
    pub contract: AtomicContract,
}

impl AtomicAuthority {
    fn matches(&self, target: &IntegrationTarget) -> bool {
        self.contract == AtomicContract::ExactMergeV1
            && self.repository_id == target.repository_id
            && self.account == target.account
            && !self.provider.is_empty()
            && self.provider.len() <= 256
            && !self.provider.chars().any(char::is_control)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntegrationIntent {
    pub id: IntentId,
    pub authority: AtomicAuthority,
    pub target: IntegrationTarget,
    pub native_trust_digest: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AtomicOutcome {
    Accepted {
        merge: GitId,
        tree: GitId,
    },
    /// Terminal refusal, meaning the server cannot subsequently accept this intent.
    Rejected,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AtomicReceipt {
    pub intent: IntegrationIntent,
    pub outcome: AtomicOutcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtomicBlock {
    Unsupported,
    Unavailable,
    Revoked,
    Pending,
    MismatchedReceipt,
    UnverifiedCommit,
    DurabilityUnavailable,
}

/// Implement only in a trusted native adapter which independently authenticates the provider's
/// exact contract and receipts. A head-only endpoint or an unverified claim is not this contract.
pub trait AtomicProvider {
    fn authority(&mut self, target: &IntegrationTarget) -> Result<AtomicAuthority, AtomicBlock>;
    /// The provider must compare the complete intent and publish its immutable receipt atomically.
    fn accept_once(&mut self, intent: &IntegrationIntent) -> Result<(), AtomicBlock>;
    /// None means no authenticated terminal outcome yet, not permission to retry the write.
    fn receipt(&mut self, id: &IntentId) -> Result<Option<AtomicReceipt>, AtomicBlock>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntegrationProgress {
    Pending(IntentId),
    Recorded {
        id: IntentId,
        outcome: AtomicOutcome,
    },
}

#[derive(Serialize, Deserialize)]
pub(super) struct AtomicRecord {
    intent: IntegrationIntent,
    receipt: Option<AtomicReceipt>,
}

pub(super) fn pending(record: &Record) -> Option<&IntegrationIntent> {
    record
        .atomic
        .values()
        .find(|item| item.receipt.is_none())
        .map(|item| &item.intent)
}

fn pending_progress(
    intent: &IntegrationIntent,
    pull: &PullIdentity,
) -> Result<IntegrationProgress, Block> {
    let target = &intent.target;
    if target.repository_id != pull.repository_id
        || target.repository != pull.repository
        || target.branch != pull.base_branch
        || target.account != pull.account_id
        || target.pull_request.0.to_string() != pull.number
        || target.base != pull.base
        || target.head != pull.head
        || pull_fingerprint(pull)? != target.pull_digest
    {
        return Err(Block::Changed);
    }
    Ok(IntegrationProgress::Pending(intent.id.clone()))
}

struct NativeTrust {
    authority: AtomicAuthority,
    digest: [u8; 32],
}

fn native_trust(profile: &Path, repository: NonZeroU64) -> Result<NativeTrust, Block> {
    let pin = reviewer_pin(profile, repository).map_err(|_| Block::Atomic(AtomicBlock::Revoked))?;
    let plan: HostedPlan =
        native_profile_value(profile, "hosted-plans-v1.json", repository, 262144)
            .ok_or(Block::Atomic(AtomicBlock::Revoked))?;
    let authority: AtomicAuthority =
        native_profile_value(profile, "atomic-provider-pins-v1.json", repository, 65536)
            .ok_or(Block::Atomic(AtomicBlock::Revoked))?;
    Ok(NativeTrust {
        digest: fingerprint(&(pin, plan, &authority))?,
        authority,
    })
}

fn target_for(record: &Record, queue: &Queue) -> Result<IntegrationTarget, Block> {
    let permit = queue.merge_permit().ok_or(Block::Untrusted)?;
    let candidate = queue
        .candidates
        .get(&permit.pull_request())
        .ok_or(Block::Untrusted)?;
    let ReviewState::Complete {
        ticket,
        result: ReviewResult::Accept,
        ..
    } = candidate.review
    else {
        return Err(Block::Untrusted);
    };
    let admission = record
        .admissions
        .get(&candidate.build.isolation)
        .ok_or(Block::Untrusted)?;
    let assignment = record.assignments.get(&ticket.0).ok_or(Block::Untrusted)?;
    let receipt = record.receipts.get(&ticket.0).ok_or(Block::Untrusted)?;
    if !assignment.matches_review(candidate, queue.policy.coordinator)
        || !assignment.matches_checkout(&admission.checkout)
        || !receipt.records(assignment, ReviewResult::Accept)
    {
        return Err(Block::Untrusted);
    }
    let Some(Observation::Bound { pull, jobs }) = record.observations.get(&permit.attempt().0)
    else {
        return Err(Block::Untrusted);
    };
    Ok(IntegrationTarget {
        repository_id: record.repository,
        repository: admission.repository.clone(),
        branch: admission.branch.clone(),
        account: queue.policy.coordinator.0,
        pull_request: permit.pull_request(),
        attempt: permit.attempt(),
        revision: queue.revision(),
        base: permit.base().clone(),
        head: permit.head().clone(),
        tree: permit.tree().clone(),
        pull_digest: *pull,
        jobs_digest: *jobs,
        review_digest: fingerprint(receipt)?,
        policy_digest: fingerprint(&queue.policy)?,
        admission_digest: fingerprint(admission)?,
    })
}

fn prepare_entry(queue: &Queue, intent: &IntegrationIntent) -> Result<Entry, Block> {
    Ok(Entry {
        actor: queue.policy.coordinator,
        event: Event::PrepareAtomic {
            attempt: intent.target.attempt,
            intent: fingerprint(intent)?,
        },
    })
}

fn receipt_entry(
    queue: &Queue,
    intent: &IntegrationIntent,
    receipt: &AtomicReceipt,
) -> Result<Entry, Block> {
    if receipt.intent != *intent {
        return Err(Block::Atomic(AtomicBlock::MismatchedReceipt));
    }
    let target = &intent.target;
    let event = match &receipt.outcome {
        AtomicOutcome::Accepted { merge, tree } => {
            if tree != &target.tree || merge == &target.base || merge == &target.head {
                return Err(Block::Atomic(AtomicBlock::MismatchedReceipt));
            }
            Event::ObserveMerge {
                attempt: target.attempt,
                pull_request: target.pull_request,
                base: target.base.clone(),
                head: target.head.clone(),
                merge: merge.clone(),
                tree: tree.clone(),
            }
        }
        AtomicOutcome::Rejected => {
            let candidate = queue
                .candidates
                .get(&target.pull_request)
                .ok_or(Block::Untrusted)?;
            let ReviewState::Complete {
                ticket,
                result: ReviewResult::Accept,
                ..
            } = candidate.review
            else {
                return Err(Block::Untrusted);
            };
            Event::Withdraw {
                pull_request: target.pull_request,
                isolation: candidate.build.isolation,
                head: target.head.clone(),
                attempt: Some(target.attempt),
                reason: Withdrawal::EvidenceLost {
                    ticket,
                    cause: EvidenceLoss::ObservationChanged,
                },
            }
        }
    };
    Ok(Entry {
        actor: queue.policy.coordinator,
        event,
    })
}

pub(super) fn valid_record(record: &Record, queue: &Queue) -> bool {
    if queue.mode == QueueMode::Simulation {
        return record.atomic.is_empty();
    }
    let mut ids = BTreeSet::new();
    let mut pending = 0;
    let mut merged = 0;
    for (attempt, stored) in &record.atomic {
        let intent = &stored.intent;
        let target = &intent.target;
        if *attempt != target.attempt.0
            || !ids.insert(intent.id.as_str())
            || !intent.authority.matches(target)
            || target.revision > queue.revision()
        {
            return false;
        }
        let mut prefix = record.journal.clone();
        prefix.entries.truncate(target.revision);
        let Ok(prior) = Queue::replay(
            prefix.policy.clone(),
            QueueMode::Live,
            prefix.initial_base.clone(),
            prefix,
        ) else {
            return false;
        };
        if target_for(record, &prior).as_ref() != Ok(target) {
            return false;
        }
        let Ok(marker) = prepare_entry(&prior, intent) else {
            return false;
        };
        if record.journal.entries.get(target.revision) != Some(&marker) {
            return false;
        }
        let Some(prepared_revision) = target.revision.checked_add(1) else {
            return false;
        };
        match &stored.receipt {
            None => {
                pending += 1;
                if queue.revision() != prepared_revision {
                    return false;
                }
            }
            Some(receipt) => {
                let Ok(entry) = receipt_entry(&prior, intent, receipt) else {
                    return false;
                };
                if record.journal.entries.get(prepared_revision) != Some(&entry) {
                    return false;
                }
                if matches!(receipt.outcome, AtomicOutcome::Accepted { .. }) {
                    merged += 1;
                }
            }
        }
    }
    pending <= 1
        && record.atomic.len()
            == queue
                .audit()
                .iter()
                .filter(|entry| matches!(entry.event, Event::PrepareAtomic { .. }))
                .count()
        && merged
            == queue
                .audit()
                .iter()
                .filter(|entry| matches!(entry.event, Event::ObserveMerge { .. }))
                .count()
}

impl Writer {
    pub fn pending_integration(&self) -> Result<Option<IntentId>, Block> {
        let (record, _) = self.load()?;
        Ok(pending(&record).map(|intent| intent.id.clone()))
    }

    /// Native adapter entry point. The desktop has no request for it and no provider implementation.
    pub fn begin_atomic(
        profile: &Path,
        input: &PullIdentityRequest,
        expected: &PullIdentity,
        revision: usize,
        provider: &mut impl AtomicProvider,
    ) -> Result<IntegrationProgress, Block> {
        Self::begin_atomic_with(
            profile,
            input,
            expected,
            revision,
            provider,
            (gh::github_get, verified::attested),
            crate::persist_durable,
        )
    }

    pub(super) fn begin_atomic_with(
        profile: &Path,
        input: &PullIdentityRequest,
        expected: &PullIdentity,
        revision: usize,
        provider: &mut impl AtomicProvider,
        (get, attest): (
            impl FnMut(&str) -> Result<Vec<u8>, gh::EvidenceError>,
            impl FnMut(&verified::JobBinding) -> bool,
        ),
        persist: impl FnOnce(&Path, &Record) -> std::io::Result<()>,
    ) -> Result<IntegrationProgress, Block> {
        let writer = Self::desktop_writer(profile, expected)?;
        let (record, queue) = writer.load()?;
        if queue.revision() != revision {
            return Err(Rejection::StaleRevision.into());
        }
        if let Some(intent) = pending(&record) {
            return pending_progress(intent, expected);
        }
        let target = target_for(&record, &queue)?;
        let trust = native_trust(profile, expected.repository_id);
        Self::desktop_assessment_with(profile, input, expected, revision, get, attest)?;
        let trust = trust?;
        let _lock = writer.lock()?;
        let (mut record, mut queue) = writer.load()?;
        if queue.revision() != revision {
            return Err(Rejection::StaleRevision.into());
        }
        if let Some(intent) = pending(&record) {
            return pending_progress(intent, expected);
        }
        if target_for(&record, &queue)? != target || record.atomic.contains_key(&target.attempt.0) {
            return Err(Block::Changed);
        }
        if native_trust(profile, expected.repository_id)?.digest != trust.digest {
            return Err(Block::Atomic(AtomicBlock::Revoked));
        }
        let authority = provider.authority(&target).map_err(Block::Atomic)?;
        if !authority.matches(&target) || authority != trust.authority {
            return Err(Block::Atomic(AtomicBlock::Unsupported));
        }
        let intent = IntegrationIntent {
            id: IntentId(Uuid::new_v4().to_string()),
            authority,
            target,
            native_trust_digest: trust.digest,
        };
        queue.record(revision, prepare_entry(&queue, &intent)?)?;
        record.journal = queue.journal();
        record.atomic.insert(
            intent.target.attempt.0,
            AtomicRecord {
                intent: intent.clone(),
                receipt: None,
            },
        );
        persist(&writer.file, &record)
            .map_err(|_| Block::Atomic(AtomicBlock::DurabilityUnavailable))?;
        // Once prepared, only receipt lookup may be repeated, even after a transport failure.
        if native_trust(profile, expected.repository_id)?.digest != intent.native_trust_digest {
            return Err(Block::Atomic(AtomicBlock::Revoked));
        }
        if provider.accept_once(&intent).is_err() {
            return Ok(IntegrationProgress::Pending(intent.id));
        }
        writer.record_terminal(
            record,
            queue,
            &intent,
            Path::new(&input.root),
            provider,
            crate::persist_durable,
        )
    }

    /// Read a terminal receipt without ever sending another acceptance request.
    pub fn recover_atomic(
        &self,
        id: &IntentId,
        repository: &Path,
        provider: &mut impl AtomicProvider,
    ) -> Result<IntegrationProgress, Block> {
        self.recover_atomic_with(id, repository, provider, crate::persist_durable)
    }

    fn recover_atomic_with(
        &self,
        id: &IntentId,
        repository: &Path,
        provider: &mut impl AtomicProvider,
        persist: impl FnOnce(&Path, &Record) -> std::io::Result<()>,
    ) -> Result<IntegrationProgress, Block> {
        let _lock = self.lock()?;
        let (record, queue) = self.load()?;
        let stored = record
            .atomic
            .values()
            .find(|stored| &stored.intent.id == id)
            .ok_or(Block::Untrusted)?;
        if let Some(receipt) = &stored.receipt {
            // An earlier replacement may have succeeded even when its final barrier failed.
            crate::sync_namespace(&self.file)
                .map_err(|_| Block::Atomic(AtomicBlock::DurabilityUnavailable))?;
            return Ok(IntegrationProgress::Recorded {
                id: id.clone(),
                outcome: receipt.outcome.clone(),
            });
        }
        let intent = stored.intent.clone();
        self.record_terminal(record, queue, &intent, repository, provider, persist)
    }

    fn record_terminal(
        &self,
        mut record: Record,
        mut queue: Queue,
        intent: &IntegrationIntent,
        repository: &Path,
        provider: &mut impl AtomicProvider,
        persist: impl FnOnce(&Path, &Record) -> std::io::Result<()>,
    ) -> Result<IntegrationProgress, Block> {
        let mut current = target_for(&record, &queue)?;
        if queue.revision()
            != intent
                .target
                .revision
                .checked_add(1)
                .ok_or(Block::Storage)?
        {
            return Err(Block::Changed);
        }
        current.revision = intent.target.revision;
        if current != intent.target {
            return Err(Block::Changed);
        }
        let profile = self.file.parent().ok_or(Block::Storage)?;
        if native_trust(profile, self.repository)?.digest != intent.native_trust_digest
            || provider.authority(&intent.target).map_err(Block::Atomic)? != intent.authority
        {
            return Err(Block::Atomic(AtomicBlock::Revoked));
        }
        let Some(receipt) = provider.receipt(&intent.id).map_err(Block::Atomic)? else {
            return Ok(IntegrationProgress::Pending(intent.id.clone()));
        };
        let entry = receipt_entry(&queue, intent, &receipt)?;
        if let AtomicOutcome::Accepted { merge, tree } = &receipt.outcome {
            let expected = (
                tree.clone(),
                vec![intent.target.base.clone(), intent.target.head.clone()],
            );
            if crate::git::commit_identity(repository, merge).as_ref() != Some(&expected) {
                return Err(Block::Atomic(AtomicBlock::UnverifiedCommit));
            }
        }
        if native_trust(profile, self.repository)?.digest != intent.native_trust_digest
            || provider.authority(&intent.target).map_err(Block::Atomic)? != intent.authority
        {
            return Err(Block::Atomic(AtomicBlock::Revoked));
        }
        queue.record(queue.revision(), entry)?;
        let outcome = receipt.outcome.clone();
        record
            .atomic
            .get_mut(&intent.target.attempt.0)
            .ok_or(Block::Storage)?
            .receipt = Some(receipt);
        record.journal = queue.journal();
        persist(&self.file, &record)
            .map_err(|_| Block::Atomic(AtomicBlock::DurabilityUnavailable))?;
        Ok(IntegrationProgress::Recorded {
            id: intent.id.clone(),
            outcome,
        })
    }
}

#[cfg(test)]
pub(in crate::integration) mod tests;
