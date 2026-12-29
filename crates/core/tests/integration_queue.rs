use agentdesk_core::integration::*;
use std::num::NonZeroU64;

const COORDINATOR: Agent = Agent(NonZeroU64::new(1).unwrap());
const CI: Agent = Agent(NonZeroU64::new(2).unwrap());
const REVIEWER: Agent = Agent(NonZeroU64::new(3).unwrap());
const PLATFORMS: [Platform; 3] = [Platform::Linux, Platform::MacOs, Platform::Windows];

fn object(number: u64) -> GitId {
    format!("{number:040x}").try_into().unwrap()
}

fn agent(number: u64) -> Agent {
    Agent(NonZeroU64::new(number).unwrap())
}

fn pr(number: u64) -> PullRequest {
    PullRequest(NonZeroU64::new(number).unwrap())
}

fn build(queue: &Queue, number: u64, revision: u64, lane: Lane, risk: Risk) -> Build {
    Build {
        pull_request: pr(number),
        lane,
        risk,
        builder: agent(10 + number),
        isolation: NonZeroU64::new(100 * revision + number).unwrap(),
        base: queue.base().clone(),
        head: object(100 * revision + number),
        tree: object(200 * revision + number),
    }
}

fn policy() -> QueuePolicy {
    QueuePolicy::new(COORDINATOR, CI, PlatformRequirements::default()).unwrap()
}

fn record(queue: &mut Queue, actor: Agent, event: Event) -> Result<(), Rejection> {
    queue.record(queue.revision(), Entry { actor, event })
}

fn submit_reviewed(queue: &mut Queue, build: &Build) {
    record(queue, COORDINATOR, Event::Submit(build.clone())).unwrap();
    record(
        queue,
        COORDINATOR,
        Event::AssignReview {
            pull_request: build.pull_request,
            reviewer: REVIEWER,
        },
    )
    .unwrap();
    let ticket = queue.review_ticket(build.pull_request).unwrap();
    record(
        queue,
        REVIEWER,
        Event::Review {
            ticket,
            result: ReviewResult::Accept,
        },
    )
    .unwrap();
}

fn start(queue: &mut Queue, head: GitId) -> AttemptId {
    let pull_requests = queue.next_batch();
    let base = queue.base().clone();
    record(
        queue,
        COORDINATOR,
        Event::Start {
            pull_requests,
            base,
            head,
        },
    )
    .unwrap();
    queue.active().unwrap().id
}

fn hosted(number: u64) -> CheckSource {
    CheckSource::Hosted {
        run: NonZeroU64::new(1).unwrap(),
        job: NonZeroU64::new(number).unwrap(),
    }
}

fn report(queue: &Queue, platform: Platform, outcome: CheckOutcome, source: CheckSource) -> Event {
    let active = queue.active().unwrap();
    Event::Check(CheckReport {
        attempt: active.id,
        head: active.head.clone(),
        platform,
        outcome,
        source,
    })
}

fn pass_simulation_checks(queue: &mut Queue) {
    for platform in PLATFORMS {
        let event = report(
            queue,
            platform,
            CheckOutcome::Passed,
            CheckSource::Simulation,
        );
        record(queue, CI, event).unwrap();
    }
}

fn merge(queue: &Queue, build: &Build, merge: GitId) -> Event {
    Event::ObserveMerge {
        attempt: queue.active().unwrap().id,
        pull_request: build.pull_request,
        base: build.base.clone(),
        head: build.head.clone(),
        tree: build.tree.clone(),
        merge,
    }
}

#[test]
fn an_independent_reviewer_accepts_a_blinded_ticket_only_once_for_the_current_build() {
    let mut queue = Queue::new(policy(), QueueMode::Live, object(1));
    let candidate = build(&queue, 1, 1, Lane::Feature, Risk::Routine);
    record(&mut queue, COORDINATOR, Event::Submit(candidate.clone())).unwrap();
    let assign = |reviewer| Event::AssignReview {
        pull_request: candidate.pull_request,
        reviewer,
    };
    assert_eq!(
        record(&mut queue, candidate.builder, assign(REVIEWER)),
        Err(Rejection::Unauthorized)
    );
    assert_eq!(
        record(&mut queue, COORDINATOR, assign(candidate.builder)),
        Err(Rejection::InvalidReview)
    );
    record(&mut queue, COORDINATOR, assign(REVIEWER)).unwrap();
    let ticket = queue.review_ticket(candidate.pull_request).unwrap();
    let review = |result| Event::Review { ticket, result };
    assert_eq!(
        record(&mut queue, candidate.builder, review(ReviewResult::Accept)),
        Err(Rejection::InvalidReview)
    );
    record(&mut queue, REVIEWER, review(ReviewResult::RequestChanges)).unwrap();
    assert!(queue.next_batch().is_empty());
    assert_eq!(
        record(&mut queue, REVIEWER, review(ReviewResult::Accept)),
        Err(Rejection::InvalidReview)
    );

    let replacement = build(&queue, 1, 2, Lane::Feature, Risk::Routine);
    record(&mut queue, COORDINATOR, Event::Submit(replacement)).unwrap();
    record(&mut queue, COORDINATOR, assign(REVIEWER)).unwrap();
    assert_ne!(queue.review_ticket(pr(1)), Some(ticket));
    assert_eq!(
        record(&mut queue, REVIEWER, review(ReviewResult::Accept)),
        Err(Rejection::InvalidReview)
    );
}

#[test]
fn real_merge_requires_authorized_current_sha_checks_and_matching_observed_tree() {
    let mut queue = Queue::new(policy(), QueueMode::Live, object(1));
    let candidate = build(&queue, 1, 1, Lane::Feature, Risk::Routine);
    submit_reviewed(&mut queue, &candidate);
    let attempt = start(&mut queue, candidate.head.clone());
    let simulate = report(
        &queue,
        Platform::MacOs,
        CheckOutcome::Passed,
        CheckSource::Simulation,
    );
    assert_eq!(
        record(&mut queue, CI, simulate),
        Err(Rejection::InvalidCheck)
    );
    let windows = report(&queue, Platform::Windows, CheckOutcome::Passed, hosted(1));
    assert_eq!(
        record(&mut queue, candidate.builder, windows.clone()),
        Err(Rejection::Unauthorized)
    );
    let mut wrong = windows.clone();
    if let Event::Check(report) = &mut wrong {
        report.head = object(19);
    }
    assert_eq!(record(&mut queue, CI, wrong), Err(Rejection::InvalidCheck));
    record(&mut queue, CI, windows.clone()).unwrap();
    assert_eq!(
        record(&mut queue, CI, windows),
        Err(Rejection::InvalidCheck)
    );
    let reused_job = report(&queue, Platform::Linux, CheckOutcome::Passed, hosted(1));
    assert_eq!(
        record(&mut queue, CI, reused_job),
        Err(Rejection::InvalidCheck)
    );
    let linux = report(&queue, Platform::Linux, CheckOutcome::Passed, hosted(2));
    record(&mut queue, CI, linux).unwrap();
    assert!(queue.merge_permit().is_none());
    let observed = merge(&queue, &candidate, object(900));
    assert_eq!(
        record(&mut queue, COORDINATOR, observed.clone()),
        Err(Rejection::MissingEvidence)
    );

    let mac = report(&queue, Platform::MacOs, CheckOutcome::Passed, hosted(3));
    record(&mut queue, CI, mac).unwrap();
    let permit = queue.merge_permit().unwrap();
    assert_eq!(permit.attempt(), attempt);
    assert_eq!(permit.head(), &candidate.head);
    let mut different_tree = observed.clone();
    if let Event::ObserveMerge { tree, .. } = &mut different_tree {
        *tree = object(901);
    }
    assert_eq!(
        record(&mut queue, COORDINATOR, different_tree),
        Err(Rejection::InvalidMerge)
    );
    record(&mut queue, COORDINATOR, observed).unwrap();
    assert_eq!(queue.base(), &object(900));
    assert_eq!(queue.candidate_status(pr(1)), Some(CandidateStatus::Merged));
    assert!(queue.merge_permit().is_none());
}

#[test]
fn missing_skipped_and_cancelled_checks_leave_core_changes_behind_the_gate() {
    let requirements = PlatformRequirements {
        feature: [Platform::Linux].into(),
        performance: [Platform::Windows].into(),
    };
    let policy = QueuePolicy::new(COORDINATOR, CI, requirements).unwrap();
    for outcome in [
        None,
        Some(CheckOutcome::Skipped),
        Some(CheckOutcome::Cancelled),
    ] {
        let mut queue = Queue::new(policy.clone(), QueueMode::Live, object(1));
        let core = build(&queue, 1, 1, Lane::Performance, Risk::CriticalCore);
        let later = build(&queue, 2, 1, Lane::Performance, Risk::Routine);
        submit_reviewed(&mut queue, &core);
        submit_reviewed(&mut queue, &later);
        assert_eq!(queue.next_batch(), [pr(1)]);
        let attempt = start(&mut queue, core.head.clone());
        assert_eq!(queue.active().unwrap().required, PLATFORMS.into());
        let linux = report(&queue, Platform::Linux, CheckOutcome::Passed, hosted(4));
        let windows = report(&queue, Platform::Windows, CheckOutcome::Passed, hosted(5));
        record(&mut queue, CI, linux.clone()).unwrap();
        record(&mut queue, CI, windows).unwrap();
        if let Some(outcome) = outcome {
            let mac = report(&queue, Platform::MacOs, outcome, hosted(6));
            record(&mut queue, CI, mac).unwrap();
        }
        assert_eq!(
            record(
                &mut queue,
                COORDINATOR,
                Event::Finish {
                    attempt,
                    resolution: Resolution::EvaluateChecks,
                }
            ),
            Err(Rejection::MissingEvidence)
        );
        assert!(queue.merge_permit().is_none());
        record(
            &mut queue,
            COORDINATOR,
            Event::Finish {
                attempt,
                resolution: Resolution::EvidenceUnavailable,
            },
        )
        .unwrap();
        start(&mut queue, core.head.clone());
        assert_eq!(record(&mut queue, CI, linux), Err(Rejection::StaleAttempt));
        let reuse = report(&queue, Platform::Linux, CheckOutcome::Passed, hosted(4));
        assert_eq!(record(&mut queue, CI, reuse), Err(Rejection::InvalidCheck));
    }
}

#[test]
fn failed_batches_and_conflicts_split_deterministically_and_clean_members_revalidate() {
    let base = object(1);
    let mut queue = Queue::new(policy(), QueueMode::Simulation, base.clone());
    let first = build(&queue, 1, 1, Lane::Feature, Risk::Routine);
    let second = build(&queue, 2, 1, Lane::Feature, Risk::Routine);
    let third = build(&queue, 3, 1, Lane::Feature, Risk::Routine);
    let fourth = build(&queue, 4, 1, Lane::Feature, Risk::Routine);
    let performance = build(&queue, 5, 1, Lane::Performance, Risk::Routine);
    for item in [&first, &second, &third, &fourth, &performance] {
        submit_reviewed(&mut queue, item);
    }
    assert_eq!(queue.next_batch(), [pr(1), pr(2), pr(3)]);
    let batch = start(&mut queue, object(700));
    let fail = report(
        &queue,
        Platform::MacOs,
        CheckOutcome::Failed,
        CheckSource::Simulation,
    );
    record(&mut queue, CI, fail).unwrap();
    record(
        &mut queue,
        COORDINATOR,
        Event::Finish {
            attempt: batch,
            resolution: Resolution::EvaluateChecks,
        },
    )
    .unwrap();

    assert_eq!(queue.next_batch(), [pr(1), pr(2)]);
    let pair = start(&mut queue, object(701));
    record(
        &mut queue,
        COORDINATOR,
        Event::Finish {
            attempt: pair,
            resolution: Resolution::Conflict,
        },
    )
    .unwrap();
    for item in [&first, &second, &third] {
        assert_eq!(queue.next_batch(), [item.pull_request]);
        let probe = start(&mut queue, item.head.clone());
        if item.pull_request == pr(2) {
            let fail = report(
                &queue,
                Platform::Linux,
                CheckOutcome::Failed,
                CheckSource::Simulation,
            );
            record(&mut queue, CI, fail).unwrap();
        } else {
            pass_simulation_checks(&mut queue);
            let wrong_phase = merge(&queue, item, object(900));
            assert_eq!(
                record(&mut queue, COORDINATOR, wrong_phase),
                Err(Rejection::MissingEvidence)
            );
        }
        record(
            &mut queue,
            COORDINATOR,
            Event::Finish {
                attempt: probe,
                resolution: Resolution::EvaluateChecks,
            },
        )
        .unwrap();
    }
    assert_eq!(
        queue.candidate_status(pr(2)),
        Some(CandidateStatus::Rejected)
    );
    assert_eq!(queue.next_batch(), [pr(1)]);
    start(&mut queue, first.head.clone());
    let observed = merge(&queue, &first, object(900));
    assert_eq!(
        record(&mut queue, COORDINATOR, observed.clone()),
        Err(Rejection::MissingEvidence)
    );
    pass_simulation_checks(&mut queue);
    assert!(queue.merge_permit().is_none());
    record(&mut queue, COORDINATOR, observed).unwrap();
    assert_eq!(
        queue.candidate_status(pr(3)),
        Some(CandidateStatus::StaleBase)
    );
    assert!(queue.next_batch().is_empty());
    let clean = build(&queue, 3, 2, Lane::Feature, Risk::Routine);
    submit_reviewed(&mut queue, &clean);
    let new_perf = build(&queue, 5, 2, Lane::Performance, Risk::Routine);
    submit_reviewed(&mut queue, &new_perf);
    assert_eq!(queue.next_batch(), [pr(3)]);

    let json = serde_json::to_string(&queue.journal()).unwrap();
    let entries: Journal = serde_json::from_str(&json).unwrap();
    assert_eq!(
        Queue::replay(
            policy(),
            QueueMode::Simulation,
            base.clone(),
            entries.clone()
        )
        .unwrap(),
        queue
    );
    assert_eq!(
        Queue::replay(policy(), QueueMode::Live, base, entries),
        Err(Rejection::InvalidPolicy)
    );
}

#[test]
fn competing_starts_serialize_in_both_orders_and_external_base_advance_revokes_evidence() {
    for first in [700, 701] {
        let mut queue = Queue::new(policy(), QueueMode::Live, object(1));
        for number in [1, 2] {
            let item = build(&queue, number, 1, Lane::Feature, Risk::Routine);
            submit_reviewed(&mut queue, &item);
        }
        let revision = queue.revision();
        let pull_requests = queue.next_batch();
        let base = queue.base().clone();
        let command = |head| Entry {
            actor: COORDINATOR,
            event: Event::Start {
                pull_requests: pull_requests.clone(),
                base: base.clone(),
                head: object(head),
            },
        };
        queue.record(revision, command(first)).unwrap();
        let second = if first == 700 { 701 } else { 700 };
        assert_eq!(
            queue.record(revision, command(second)),
            Err(Rejection::StaleRevision)
        );
        assert_eq!(
            queue.record(queue.revision(), command(second)),
            Err(Rejection::IntegrationBusy)
        );
        assert_eq!(queue.active().unwrap().head, object(first));
        let late_check = report(&queue, Platform::Linux, CheckOutcome::Passed, hosted(1));
        let advance = Event::AdvanceBase {
            previous: base,
            main: object(2),
        };
        assert_eq!(
            record(&mut queue, REVIEWER, advance.clone()),
            Err(Rejection::Unauthorized)
        );
        record(&mut queue, COORDINATOR, advance).unwrap();
        assert_eq!(
            queue.candidate_status(pr(1)),
            Some(CandidateStatus::StaleBase)
        );
        assert!(queue.active().is_none());
        assert_eq!(
            record(&mut queue, CI, late_check),
            Err(Rejection::StaleAttempt)
        );
    }
}

#[test]
fn passing_a_batch_still_requires_fresh_individual_pr_evidence() {
    let mut queue = Queue::new(policy(), QueueMode::Live, object(1));
    let first = build(&queue, 1, 1, Lane::Feature, Risk::Routine);
    let second = build(&queue, 2, 1, Lane::Feature, Risk::Routine);
    submit_reviewed(&mut queue, &first);
    submit_reviewed(&mut queue, &second);
    let wrong_head = Event::Start {
        pull_requests: queue.next_batch(),
        base: queue.base().clone(),
        head: first.head.clone(),
    };
    assert_eq!(
        record(&mut queue, COORDINATOR, wrong_head),
        Err(Rejection::InvalidBatch)
    );
    let attempt = start(&mut queue, object(700));
    for (index, platform) in PLATFORMS.into_iter().enumerate() {
        let event = report(
            &queue,
            platform,
            CheckOutcome::Passed,
            hosted(index as u64 + 1),
        );
        record(&mut queue, CI, event).unwrap();
    }
    assert!(queue.merge_permit().is_none());
    record(
        &mut queue,
        COORDINATOR,
        Event::Finish {
            attempt,
            resolution: Resolution::EvaluateChecks,
        },
    )
    .unwrap();
    assert_eq!(queue.next_batch(), [pr(1)]);
    start(&mut queue, first.head.clone());
    assert!(queue.active().unwrap().checks().is_empty());
    assert!(queue.merge_permit().is_none());
}

fn pass_hosted_checks(queue: &mut Queue) {
    for (index, platform) in PLATFORMS.into_iter().enumerate() {
        let check = report(
            queue,
            platform,
            CheckOutcome::Passed,
            hosted(index as u64 + 1),
        );
        record(queue, CI, check).unwrap();
    }
}

#[test]
fn a_closed_or_updated_pr_revokes_its_ready_attempt_and_releases_the_queue() {
    for reason in [
        Withdrawal::Closed,
        Withdrawal::HeadChanged {
            current: object(102),
        },
    ] {
        let mut queue = Queue::new(policy(), QueueMode::Live, object(1));
        let first = build(&queue, 1, 1, Lane::Feature, Risk::Routine);
        let second = build(&queue, 2, 1, Lane::Performance, Risk::Routine);
        submit_reviewed(&mut queue, &first);
        submit_reviewed(&mut queue, &second);
        let attempt = start(&mut queue, first.head.clone());
        pass_hosted_checks(&mut queue);
        assert!(queue.merge_permit().is_some());
        let withdraw = Event::Withdraw {
            attempt: Some(attempt),
            pull_request: first.pull_request,
            head: first.head.clone(),
            isolation: first.isolation,
            reason,
        };
        assert_eq!(
            record(&mut queue, REVIEWER, withdraw.clone()),
            Err(Rejection::Unauthorized)
        );
        assert!(queue.merge_permit().is_some());
        let late_merge = merge(&queue, &first, object(900));
        record(&mut queue, COORDINATOR, withdraw).unwrap();
        assert_eq!(
            queue.candidate_status(pr(1)),
            Some(CandidateStatus::Withdrawn)
        );
        assert!(queue.merge_permit().is_none());
        assert_eq!(
            record(&mut queue, COORDINATOR, late_merge),
            Err(Rejection::MissingEvidence)
        );
        assert_eq!(queue.next_batch(), [pr(2)]);
    }
}

#[test]
fn only_the_observer_can_retract_current_evidence_and_retry_requires_fresh_jobs() {
    let mut queue = Queue::new(policy(), QueueMode::Live, object(1));
    let candidate = build(&queue, 1, 1, Lane::Feature, Risk::Routine);
    submit_reviewed(&mut queue, &candidate);
    let attempt = start(&mut queue, candidate.head.clone());
    pass_hosted_checks(&mut queue);
    let retract = |number| Event::RetractCheck {
        attempt,
        head: candidate.head.clone(),
        platform: Platform::MacOs,
        source: hosted(number),
    };
    assert_eq!(
        record(&mut queue, COORDINATOR, retract(2)),
        Err(Rejection::Unauthorized)
    );
    assert_eq!(
        record(&mut queue, CI, retract(9)),
        Err(Rejection::InvalidCheck)
    );
    assert!(queue.merge_permit().is_some());
    record(&mut queue, CI, retract(2)).unwrap();
    assert!(queue.merge_permit().is_none());
    start(&mut queue, candidate.head.clone());
    let stale = report(&queue, Platform::MacOs, CheckOutcome::Passed, hosted(2));
    assert_eq!(record(&mut queue, CI, stale), Err(Rejection::InvalidCheck));
}

#[test]
fn replay_cannot_lower_the_requirements_for_an_attempt_with_partial_evidence() {
    let base = object(1);
    let mut queue = Queue::new(policy(), QueueMode::Live, base.clone());
    let candidate = build(&queue, 1, 1, Lane::Feature, Risk::Routine);
    submit_reviewed(&mut queue, &candidate);
    start(&mut queue, candidate.head.clone());
    let linux = report(&queue, Platform::Linux, CheckOutcome::Passed, hosted(1));
    record(&mut queue, CI, linux).unwrap();
    let reduced = QueuePolicy::new(
        COORDINATOR,
        CI,
        PlatformRequirements {
            feature: [Platform::Linux].into(),
            performance: [Platform::Windows].into(),
        },
    )
    .unwrap();
    let journal = queue.journal();
    assert_eq!(
        Queue::replay(reduced, QueueMode::Live, base.clone(), journal.clone()),
        Err(Rejection::InvalidPolicy)
    );
    let restored = Queue::replay(policy(), QueueMode::Live, base, journal).unwrap();
    assert_eq!(restored, queue);
    assert!(restored.merge_permit().is_none());

    let invalid = r#"{"coordinator":1,"checks_observer":2,"required":{"feature":[],"performance":["Windows"]}}"#;
    assert!(serde_json::from_str::<QueuePolicy>(invalid).is_err());
}
