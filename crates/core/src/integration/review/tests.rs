use super::*;
use crate::integration::{
    Event, EvidenceLoss, Lane, PlatformRequirements, QueuePolicy, Rejection, Risk, Withdrawal,
};
use serde_json::{Value, json};
use std::fs;

fn git(root: &Path, args: &[&str]) -> String {
    let output = git::git_command(root, args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}
fn commit(root: &Path, text: &str) -> GitId {
    fs::write(root.join("report.md"), text).unwrap();
    git(root, &["add", "report.md"]);
    git(
        root,
        &[
            "-c",
            "user.name=Builder",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "record",
        ],
    );
    git(root, &["rev-parse", "HEAD"]).try_into().unwrap()
}
fn agent(n: u64) -> Agent {
    Agent(NonZeroU64::new(n).unwrap())
}

#[test]
fn detached_review_survives_restart_but_not_replacement_forgery_revocation_or_dismissal() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let source = root.join("source");
    let checkout = root.join("review");
    git(&root, &["init", "-q", "-b", "main", "source"]);
    git(
        &source,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/fictional/coast.git",
        ],
    );
    let base = commit(&source, "initial");
    git(&source, &["switch", "-qc", "candidate"]);
    let head = commit(&source, "approved change");
    let tree: GitId = git(&source, &["rev-parse", "HEAD^{tree}"])
        .try_into()
        .unwrap();
    git(
        &source,
        &["worktree", "add", "--detach", "../review", head.as_str()],
    );
    let key = root.join("reviewer");
    assert!(
        Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-C", "fixture", "-N", "", "-f"])
            .arg(&key)
            .status()
            .unwrap()
            .success()
    );
    let public = fs::read_to_string(key.with_extension("pub")).unwrap();
    let scope = Scope {
        repository: &source,
        checkout: &checkout,
        reviewer_login: "grader",
        reviewer_public_key: public.trim(),
    };
    let pr = PullRequest(NonZeroU64::new(17).unwrap());
    let build = Build {
        pull_request: pr,
        lane: Lane::Feature,
        risk: Risk::Routine,
        author: agent(4),
        builder: agent(5),
        isolation: NonZeroU64::new(8).unwrap(),
        base: base.clone(),
        head: head.clone(),
        tree: tree.clone(),
    };
    let policy = QueuePolicy::new(agent(1), agent(2), PlatformRequirements::default()).unwrap();
    let mut queue = Queue::new(policy.clone(), QueueMode::Live, base.clone());
    for event in [
        Event::Submit(build.clone()),
        Event::AssignReview {
            pull_request: pr,
            reviewer: agent(3),
        },
    ] {
        queue
            .record(
                queue.revision(),
                Entry {
                    actor: agent(1),
                    event,
                },
            )
            .unwrap();
    }
    let input = PullIdentityRequest {
        root: source.display().to_string(),
        repository: "fictional/coast".into(),
        number: "17".into(),
        consent: true,
    };
    let report = json!({"id":200,"name":"Linux","head_sha":head,"status":"completed","conclusion":"success","app":{"id":51},"run_id":100,"run_attempt":1,"check_run_url":"https://api.github.com/repos/fictional/coast/check-runs/200"});
    let provider = |endpoint: &str| {
        let value = match endpoint {
            "user" => json!({"id":1,"login":"coordinator"}),
            "repos/fictional/coast/pulls/17" => {
                json!({"number":17,"state":"open","user":{"id":4},"base":{"ref":"main","repo":{"id":9,"full_name":"fictional/coast"},"sha":base},"head":{"sha":head}})
            }
            "repos/fictional/coast/collaborators/grader/permission" => {
                json!({"user":{"id":3,"login":"grader"},"permission":"write"})
            }
            q if q.starts_with("query Protection") => {
                json!({"data":{"repository":{"nameWithOwner":"fictional/coast","viewerPermission":"ADMIN","ref":{"name":"main","target":{"oid":base},"branchProtectionRule":null}}}})
            }
            q if q.starts_with("query Approvals") => {
                json!({"data":{
                    "viewer":{"databaseId":1,"login":"coordinator"},
                    "repository":{"fullDatabaseId":9,"nameWithOwner":"fictional/coast","pullRequest":{
                        "number":17,"author":{"databaseId":4},"state":"OPEN","isDraft":false,
                        "headRefOid":head,"baseRefOid":base,"baseRefName":"main",
                        "reviewDecision":"APPROVED","mergeStateStatus":"CLEAN"
                    }}
                }})
            }
            "repos/fictional/coast/rules/branches/main?per_page=100" => {
                json!([{"type":"required_status_checks","parameters":{"required_status_checks":[{"context":"Linux","integration_id":51}],"strict_required_status_checks_policy":true}}])
            }
            "repos/fictional/coast/actions/runs/100" => {
                json!({"id":100,"repository":{"id":9},"run_attempt":1,"workflow_id":42,"path":".github/workflows/ci.yml","event":"pull_request","head_sha":head,"status":"completed","conclusion":"success","pull_requests":[{"number":17,"head":{"sha":head},"base":{"sha":base,"ref":"main","repo":{"id":9}}}]})
            }
            "repos/fictional/coast/actions/runs/100/attempts/1/jobs?per_page=100" => {
                json!({"total_count":1,"jobs":[report]})
            }
            path if path.ends_with("/check-runs?per_page=100&filter=latest") => {
                json!({"total_count":1,"check_runs":[report]})
            }
            path if path.ends_with(head.as_str()) => json!({"sha":head,"tree":{"sha":tree}}),
            _ => return Err(EvidenceError::Unavailable),
        };
        Ok(serde_json::to_vec(&value).unwrap())
    };
    let PullIdentityObservation::Ready(pull) = gh::observe_pull_identity_with(&input, provider)
    else {
        panic!()
    };
    use crate::integration::{
        Platform,
        writer::{Assessment, Block, CandidateEvidence, HistoryView, Writer},
    };
    let desktop_profile = root.join("desktop-profile");
    let mut desktop = crate::Desk::load(&desktop_profile, "en").unwrap();
    let selected_root = desktop
        .dispatch(crate::Request::Open {
            path: input.root.clone(),
        })
        .unwrap()
        .active
        .unwrap();
    desktop.pull_identity = Some(PullIdentityObservation::Ready(pull.clone()));
    let mut competing = crate::Desk::load(&desktop_profile, "en").unwrap();
    competing.pull_identity = Some(PullIdentityObservation::Ready(pull.clone()));
    let mut submission = crate::integration::writer::DesktopSubmission {
        revision: 0,
        checkout: checkout.display().to_string(),
        checks_observer: NonZeroU64::new(2).unwrap(),
        builder: NonZeroU64::new(5).unwrap(),
        lane: Lane::Feature,
        risk: Risk::Routine,
    };
    assert_eq!(
        desktop
            .submit_queue_candidate(checkout.to_str().unwrap(), &submission, provider)
            .err(),
        Some(crate::Error::UnknownWorkspace)
    );
    fs::write(checkout.join("report.md"), "dirty").unwrap();
    assert_eq!(
        desktop
            .submit_queue_candidate(&selected_root, &submission, provider)
            .err(),
        Some(crate::Error::QueueCandidateUnavailable)
    );
    git(&checkout, &["restore", "report.md"]);
    let submitted = desktop
        .submit_queue_candidate(&selected_root, &submission, provider)
        .unwrap()
        .queue_history
        .unwrap();
    assert_eq!(submitted.observed_revision, Some(1));
    assert_eq!(
        submitted.observed.history,
        crate::integration::writer::History::AwaitingReview
    );
    assert_eq!(
        competing
            .submit_queue_candidate(&selected_root, &submission, provider)
            .err(),
        Some(crate::Error::QueueCandidateStale)
    );
    assert_eq!(
        competing
            .snapshot()
            .queue_history
            .unwrap()
            .observed_revision,
        Some(1)
    );
    let second_input = PullIdentityRequest {
        number: "18".into(),
        root: input.root.clone(),
        repository: input.repository.clone(),
        consent: true,
    };
    let second_provider = |endpoint: &str| {
        let mut value: Value =
            serde_json::from_slice(&provider(&endpoint.replace("/pulls/18", "/pulls/17"))?)
                .unwrap();
        for pointer in ["/number", "/data/repository/pullRequest/number"] {
            if let Some(number) = value.pointer_mut(pointer) {
                *number = json!(18);
            }
        }
        Ok(serde_json::to_vec(&value).unwrap())
    };
    let PullIdentityObservation::Ready(second_pull) =
        gh::observe_pull_identity_with(&second_input, second_provider)
    else {
        panic!()
    };
    competing.pull_identity = Some(PullIdentityObservation::Ready(second_pull.clone()));
    submission.revision = 1;
    assert_eq!(
        competing
            .submit_queue_candidate(&selected_root, &submission, second_provider)
            .err(),
        Some(crate::Error::QueueCandidateConflict)
    );
    let desktop_writer = |profile: &Path| {
        Writer::new(
            profile,
            NonZeroU64::new(9).unwrap(),
            QueuePolicy::new(agent(1), agent(2), PlatformRequirements::default()).unwrap(),
            QueueMode::Live,
            base.clone(),
        )
    };
    let moved = root.join("moved-review");
    git(
        &source,
        &["worktree", "move", "../review", "../moved-review"],
    );
    submission.checkout = moved.display().to_string();
    assert_eq!(
        competing
            .submit_queue_candidate(&selected_root, &submission, second_provider)
            .err(),
        Some(crate::Error::QueueCandidateConflict)
    );
    git(
        &source,
        &["worktree", "add", "--detach", "../review", head.as_str()],
    );
    submission.checkout = checkout.display().to_string();
    assert_eq!(
        competing
            .submit_queue_candidate(&selected_root, &submission, second_provider)
            .err(),
        Some(crate::Error::QueueCandidateConflict)
    );
    assert_eq!(
        desktop_writer(&desktop_profile)
            .assign(1, &scope, &pull, pr, agent(3))
            .err(),
        Some(Block::Changed)
    );
    let tampered = tempfile::tempdir().unwrap();
    let mut record: Value =
        serde_json::from_slice(&fs::read(desktop_profile.join("queue-9-observed.json")).unwrap())
            .unwrap();
    record["admissions"]["1"]["checkout"] =
        serde_json::to_value(inspect_candidate_checkout(&source, &checkout, &pull).unwrap())
            .unwrap();
    fs::write(
        tampered.path().join("queue-9-observed.json"),
        serde_json::to_vec(&record).unwrap(),
    )
    .unwrap();
    assert_eq!(
        desktop_writer(tampered.path())
            .assign(1, &scope, &pull, pr, agent(3))
            .err(),
        Some(Block::Storage)
    );
    assert_eq!(
        HistoryView::read(tampered.path(), &pull, None, None)
            .observed
            .history,
        crate::integration::writer::History::Unreadable
    );
    git(&source, &["worktree", "remove", "../review"]);
    git(
        &source,
        &["worktree", "move", "../moved-review", "../review"],
    );
    assert_eq!(
        HistoryView::read(&desktop_profile, &second_pull, None, None).observed_revision,
        Some(1)
    );
    let mut reopened = crate::Desk::load(&desktop_profile, "ko").unwrap();
    reopened.pull_identity = Some(PullIdentityObservation::Ready(pull.clone()));
    let restored = HistoryView::read(&desktop_profile, &pull, None, None);
    assert_eq!(restored.observed_revision, submitted.observed_revision);
    assert_eq!(restored.observed, submitted.observed);
    submission.revision = 1;
    assert_eq!(
        reopened
            .submit_queue_candidate(&selected_root, &submission, |_| Err(
                EvidenceError::Unavailable
            ))
            .err(),
        Some(crate::Error::QueueCandidateStale)
    );
    assert!(reopened.snapshot().pull_identity.is_none());
    assert!(reopened.snapshot().queue_history.is_none());
    assert_eq!(
        HistoryView::read(&desktop_profile, &pull, None, None).observed_revision,
        Some(1)
    );
    let saved = fs::read(desktop_profile.join("queue-9-observed.json")).unwrap();
    for mutation in 0..3 {
        let damaged = tempfile::tempdir().unwrap();
        let mut record: Value = serde_json::from_slice(&saved).unwrap();
        match mutation {
            0 => {
                record.as_object_mut().unwrap().remove("admissions");
            }
            1 => record["admissions"] = json!({}),
            _ => record["admissions"]["1"]["branch"] = json!("release"),
        }
        fs::write(
            damaged.path().join("queue-9-observed.json"),
            serde_json::to_vec(&record).unwrap(),
        )
        .unwrap();
        assert_eq!(
            HistoryView::read(damaged.path(), &pull, None, None)
                .observed
                .history,
            crate::integration::writer::History::Unreadable
        );
        assert_eq!(
            desktop_writer(damaged.path())
                .assign(1, &scope, &pull, pr, agent(3))
                .err(),
            Some(Block::Storage)
        );
    }
    use crate::integration::writer::{DesktopReview, History};
    let assign = DesktopReview::Assign { revision: 1 };
    reopened.pull_identity = Some(PullIdentityObservation::Ready(pull.clone()));
    assert!(
        reopened
            .queue_review(&selected_root, &assign, provider)
            .is_err()
    );
    let pin = json!({"9":{"id":3,"login":"grader","public_key":public.trim()}});
    fs::write(
        desktop_profile.join("reviewer-pins-v1.json"),
        serde_json::to_vec(&pin).unwrap(),
    )
    .unwrap();
    let denied_provider = |endpoint: &str| {
        if endpoint.ends_with("/permission") {
            Ok(
                serde_json::to_vec(&json!({"user":{"id":3,"login":"grader"},"permission":"read"}))
                    .unwrap(),
            )
        } else {
            provider(endpoint)
        }
    };
    assert!(
        reopened
            .queue_review(&selected_root, &assign, denied_provider)
            .is_err()
    );
    assert_eq!(
        desktop_writer(&desktop_profile)
            .snapshot()
            .unwrap()
            .revision(),
        1
    );
    assert!(serde_json::from_value::<crate::Request>(json!({
        "kind":"queue_review","root":selected_root,"action":{"kind":"assign","revision":1,"reviewer":3,"public_key":public}
    })).is_err());
    let assigned_snapshot = reopened
        .queue_review(&selected_root, &assign, provider)
        .unwrap();
    assert_eq!(
        assigned_snapshot.queue_history.unwrap().observed.history,
        History::InReview
    );
    let assigned_packet = assigned_snapshot.review_packet.unwrap();
    assert!(reopened.snapshot().review_packet.is_none());
    let packet_json = serde_json::to_value(&assigned_packet).unwrap();
    assert_eq!(packet_json.as_object().unwrap().len(), 2);
    assert!(packet_json.get("ticket").is_some() && packet_json.get("patch").is_some());
    drop(reopened);
    let mut reopened = crate::Desk::load(&desktop_profile, "ko").unwrap();
    reopened.pull_identity = Some(PullIdentityObservation::Ready(pull.clone()));
    let export = DesktopReview::Export { revision: 2 };
    let recovered = reopened
        .queue_review(&selected_root, &export, provider)
        .unwrap()
        .review_packet
        .unwrap();
    assert_eq!(recovered.ticket, assigned_packet.ticket);
    assert_eq!(recovered.patch, assigned_packet.patch);
    assert!(reopened.snapshot().review_packet.is_none());
    assert!(
        reopened
            .queue_review(&selected_root, &export, denied_provider)
            .is_err()
    );
    assert!(reopened.snapshot().review_packet.is_none());
    let ballot = root.join("desktop-ballot");
    fs::write(&ballot, recovered.ballot(ReviewResult::Accept)).unwrap();
    assert!(
        Command::new("ssh-keygen")
            .args(["-Y", "sign", "-q", "-n", NAMESPACE, "-f"])
            .arg(&key)
            .arg(&ballot)
            .status()
            .unwrap()
            .success()
    );
    let signature = fs::read_to_string(ballot.with_extension("sig")).unwrap();
    let import = |ticket: String, signature: String, revision| DesktopReview::Import {
        ticket,
        signature,
        revision,
        result: ReviewResult::Accept,
    };
    for invalid in [
        import("foreign".into(), signature.clone(), 2),
        import(recovered.ticket.clone(), "forged".into(), 2),
        import(recovered.ticket.clone(), signature.clone(), 1),
    ] {
        assert!(
            reopened
                .queue_review(&selected_root, &invalid, provider)
                .is_err()
        );
    }
    let good = import(recovered.ticket.clone(), signature, 2);
    let another_key = root.join("alternate-reviewer");
    assert!(
        Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(&another_key)
            .status()
            .unwrap()
            .success()
    );
    let alternate_ballot = root.join("alternate-ballot");
    fs::write(&alternate_ballot, recovered.ballot(ReviewResult::Accept)).unwrap();
    assert!(
        Command::new("ssh-keygen")
            .args(["-Y", "sign", "-q", "-n", NAMESPACE, "-f"])
            .arg(&another_key)
            .arg(&alternate_ballot)
            .status()
            .unwrap()
            .success()
    );
    let wrong_signature = fs::read_to_string(alternate_ballot.with_extension("sig")).unwrap();
    assert!(
        reopened
            .queue_review(
                &selected_root,
                &import(recovered.ticket.clone(), wrong_signature, 2),
                provider
            )
            .is_err()
    );
    let alternate_public = fs::read_to_string(another_key.with_extension("pub")).unwrap();
    let alternate_pin = json!({"9":{"id":3,"login":"grader","public_key":alternate_public.trim()}});
    fs::write(
        desktop_profile.join("reviewer-pins-v1.json"),
        serde_json::to_vec(&alternate_pin).unwrap(),
    )
    .unwrap();
    assert!(
        reopened
            .queue_review(&selected_root, &export, provider)
            .is_err()
    );
    assert!(
        reopened
            .queue_review(&selected_root, &good, provider)
            .is_err()
    );
    fs::write(
        desktop_profile.join("reviewer-pins-v1.json"),
        serde_json::to_vec(&pin).unwrap(),
    )
    .unwrap();
    assert!(
        reopened
            .queue_review(&selected_root, &good, denied_provider)
            .is_err()
    );
    fs::write(checkout.join("report.md"), "dirty").unwrap();
    assert!(
        reopened
            .queue_review(&selected_root, &good, provider)
            .is_err()
    );
    assert_eq!(
        reopened.snapshot().queue_history.unwrap().observed.history,
        History::StaleObservation
    );
    git(&checkout, &["restore", "report.md"]);
    let reviewed = reopened
        .queue_review(&selected_root, &good, provider)
        .unwrap();
    assert_eq!(
        reviewed.queue_history.unwrap().observed.history,
        History::Reviewed
    );
    assert!(reviewed.review_packet.is_none());
    assert!(
        reopened
            .queue_review(&selected_root, &good, provider)
            .is_err()
    );
    assert_eq!(
        desktop_writer(&desktop_profile)
            .snapshot()
            .unwrap()
            .revision(),
        3
    );
    // Desktop assessment requires the operator's complete plan, not renderer-supplied identities.
    assert_eq!(
        reopened
            .assess_queue_candidate(&selected_root, 3, provider, |_| false)
            .err(),
        Some(crate::Error::QueueAssessmentPlanUnavailable)
    );
    assert_eq!(
        reopened.snapshot().queue_history.unwrap().observed_revision,
        Some(3)
    );
    let reports = [("Linux", 200), ("macOS", 201), ("Windows", 202)].map(|(name, id)| {
        let mut job = report.clone();
        job["id"] = json!(id);
        job["name"] = json!(name);
        job["check_run_url"] = json!(format!(
            "https://api.github.com/repos/fictional/coast/check-runs/{id}"
        ));
        job
    });
    let all_provider = |endpoint: &str| {
        if endpoint.ends_with("/attempts/1/jobs?per_page=100") {
            return Ok(serde_json::to_vec(&json!({"total_count":3,"jobs":reports})).unwrap());
        }
        if endpoint.ends_with("/check-runs?per_page=100&filter=latest") {
            return Ok(serde_json::to_vec(&json!({"total_count":3,"check_runs":reports})).unwrap());
        }
        provider(endpoint)
    };
    let PullIdentityObservation::Ready(assessment_pull) =
        gh::observe_pull_identity_with(&input, all_provider)
    else {
        panic!()
    };
    let plan = json!({"9":{"platforms":{"Linux":"Linux","MacOs":"macOS","Windows":"Windows"},
        "runs":[{"target":{"owner":"fictional","repository":"coast","pull_request":17,"head":head,"base":base,"tree":tree,
        "workflow":42,"workflow_path":".github/workflows/ci.yml","run":100,"required_jobs":["Linux","macOS","Windows"]},
        "app":51,"signer_commit":base,"workflow_ref":"refs/heads/main","claims":[
            {"run":100,"attempt":1,"job":200,"commit":head},{"run":100,"attempt":1,"job":201,"commit":head},
            {"run":100,"attempt":1,"job":202,"commit":head}]}]}});
    let plan_path = desktop_profile.join("hosted-plans-v1.json");
    let mut incomplete = plan.clone();
    incomplete["9"]["platforms"]
        .as_object_mut()
        .unwrap()
        .remove("Windows");
    fs::write(&plan_path, serde_json::to_vec(&incomplete).unwrap()).unwrap();
    reopened.pull_identity = Some(PullIdentityObservation::Ready(assessment_pull.clone()));
    assert_eq!(
        reopened
            .assess_queue_candidate(&selected_root, 3, all_provider, |_| false)
            .err(),
        Some(crate::Error::QueueAssessmentPlanUnavailable)
    );
    fs::write(&plan_path, serde_json::to_vec(&plan).unwrap()).unwrap();
    let attestation = |binding: &gh::verified::JobBinding| {
        binding.checkout == head
            && binding.tree == tree
            && binding.signer_commit == base
            && [200, 201, 202].contains(&binding.job.get())
    };
    let barrier = std::sync::Barrier::new(2);
    let results = std::thread::scope(|threads| {
        let assess = || {
            let mut client = crate::Desk::load(&desktop_profile, "en").unwrap();
            client.pull_identity = Some(PullIdentityObservation::Ready(assessment_pull.clone()));
            barrier.wait();
            client
                .assess_queue_candidate(&selected_root, 3, all_provider, attestation)
                .map(|snapshot| snapshot.queue_history.unwrap().observed_revision.unwrap())
        };
        let first = threads.spawn(assess);
        let second = threads.spawn(assess);
        [first.join().unwrap(), second.join().unwrap()]
    });
    assert_eq!(results.iter().filter(|result| **result == Ok(7)).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|result| **result == Err(crate::Error::QueueAssessmentStale))
            .count(),
        1
    );
    let mut assessed = crate::Desk::load(&desktop_profile, "ko").unwrap();
    assessed.pull_identity = Some(PullIdentityObservation::Ready(assessment_pull.clone()));
    let checked = assessed
        .assess_queue_candidate(&selected_root, 7, all_provider, attestation)
        .unwrap();
    let history = checked.queue_history.unwrap();
    assert_eq!(history.observed_revision, Some(7));
    assert_eq!(
        history.observed.history,
        History::Checked {
            tree: tree.clone(),
            platforms: [Platform::Linux, Platform::MacOs, Platform::Windows].into()
        }
    );
    assert!(history.assessment_available);
    crate::integration::writer::atomic::tests::exercise_checked(
        &desktop_profile,
        &input,
        &assessment_pull,
        all_provider,
        attestation,
    );
    let blocked_approval = |endpoint: &str| {
        let mut value: Value = serde_json::from_slice(&all_provider(endpoint)?).unwrap();
        if let Some(decision) = value.pointer_mut("/data/repository/pullRequest/reviewDecision") {
            *decision = json!("REVIEW_REQUIRED");
        }
        Ok(serde_json::to_vec(&value).unwrap())
    };
    let PullIdentityObservation::Ready(stale_pull) =
        gh::observe_pull_identity_with(&input, blocked_approval)
    else {
        panic!()
    };
    let stale_history = HistoryView::read(&desktop_profile, &stale_pull, None, Some(&source));
    assert_eq!(stale_history.observed.history, History::StaleObservation);
    assert!(stale_history.assessment_available);
    let damaged = root.join("assessment-missing-assignment");
    fs::create_dir(&damaged).unwrap();
    for name in [
        "workspace-v1.json",
        "reviewer-pins-v1.json",
        "hosted-plans-v1.json",
    ] {
        fs::copy(desktop_profile.join(name), damaged.join(name)).unwrap();
    }
    let mut record: Value =
        serde_json::from_slice(&fs::read(desktop_profile.join("queue-9-observed.json")).unwrap())
            .unwrap();
    record["assignments"] = json!({});
    fs::write(
        damaged.join("queue-9-observed.json"),
        serde_json::to_vec(&record).unwrap(),
    )
    .unwrap();
    let mut damaged_client = crate::Desk::load(&damaged, "en").unwrap();
    damaged_client.pull_identity = Some(PullIdentityObservation::Ready(assessment_pull.clone()));
    assert_eq!(
        damaged_client
            .assess_queue_candidate(&selected_root, 7, all_provider, attestation)
            .err(),
        Some(crate::Error::QueueAssessmentReview)
    );
    assert!(
        desktop_writer(&damaged)
            .snapshot()
            .unwrap()
            .merge_permit()
            .is_none()
    );
    for failure in [
        "missing-pin",
        "unreadable-pin",
        "different-reviewer",
        "missing-plan",
    ] {
        let profile = root.join(failure);
        fs::create_dir(&profile).unwrap();
        for name in [
            "workspace-v1.json",
            "queue-9-observed.json",
            "reviewer-pins-v1.json",
            "hosted-plans-v1.json",
        ] {
            fs::copy(desktop_profile.join(name), profile.join(name)).unwrap();
        }
        let pins_path = profile.join("reviewer-pins-v1.json");
        match failure {
            "missing-pin" => fs::remove_file(&pins_path).unwrap(),
            "unreadable-pin" => {
                fs::remove_file(&pins_path).unwrap();
                fs::create_dir(&pins_path).unwrap();
            }
            "different-reviewer" => {
                let mut other = pin.clone();
                other["9"]["id"] = json!(22);
                fs::write(&pins_path, serde_json::to_vec(&other).unwrap()).unwrap();
            }
            _ => fs::remove_file(profile.join("hosted-plans-v1.json")).unwrap(),
        }
        let mut client = crate::Desk::load(&profile, "en").unwrap();
        client.pull_identity = Some(PullIdentityObservation::Ready(assessment_pull.clone()));
        assert_eq!(
            client
                .assess_queue_candidate(&selected_root, 3, all_provider, attestation)
                .err(),
            Some(crate::Error::QueueAssessmentStale)
        );
        assert_eq!(desktop_writer(&profile).snapshot().unwrap().revision(), 7);
        let expected_error = if failure == "missing-plan" {
            crate::Error::QueueAssessmentPlanUnavailable
        } else {
            crate::Error::QueueAssessmentReview
        };
        let cause = if failure == "missing-plan" {
            EvidenceLoss::HostedChecks
        } else {
            EvidenceLoss::Review
        };
        assert_eq!(
            client
                .assess_queue_candidate(&selected_root, 7, all_provider, attestation)
                .err(),
            Some(expected_error)
        );
        let history = client.snapshot().queue_history.unwrap();
        assert_eq!(
            history.observed.history,
            History::Withdrawn { cause: Some(cause) }
        );
        assert_eq!(history.observed_revision, Some(8));
        assert!(!history.assessment_available);
        assert!(
            desktop_writer(&profile)
                .snapshot()
                .unwrap()
                .merge_permit()
                .is_none()
        );
    }
    let revoked = |endpoint: &str| {
        if endpoint.ends_with("/permission") {
            denied_provider(endpoint)
        } else {
            all_provider(endpoint)
        }
    };
    assert_eq!(
        assessed
            .assess_queue_candidate(&selected_root, 7, revoked, attestation)
            .err(),
        Some(crate::Error::QueueAssessmentReview)
    );
    let invalidated = assessed.snapshot().queue_history.unwrap();
    assert_eq!(invalidated.observed_revision, Some(8));
    assert_eq!(
        invalidated.observed.history,
        History::Withdrawn {
            cause: Some(EvidenceLoss::Review)
        }
    );
    assert!(
        desktop_writer(&desktop_profile)
            .snapshot()
            .unwrap()
            .merge_permit()
            .is_none()
    );
    for withdraw in [false, true] {
        let profile = root.join(if withdraw {
            "desktop-withdrawn"
        } else {
            "desktop-denied"
        });
        fs::create_dir(&profile).unwrap();
        fs::write(profile.join("queue-9-observed.json"), &saved).unwrap();
        fs::write(
            profile.join("reviewer-pins-v1.json"),
            serde_json::to_vec(&pin).unwrap(),
        )
        .unwrap();
        let mut desk = crate::Desk::load(&profile, "en").unwrap();
        desk.dispatch(crate::Request::Open {
            path: selected_root.clone(),
        })
        .unwrap();
        desk.pull_identity = Some(PullIdentityObservation::Ready(pull.clone()));
        let packet = desk
            .queue_review(&selected_root, &assign, provider)
            .unwrap()
            .review_packet
            .unwrap();
        let ballot = profile.join("ballot");
        fs::write(&ballot, packet.ballot(ReviewResult::RequestChanges)).unwrap();
        assert!(
            Command::new("ssh-keygen")
                .args(["-Y", "sign", "-q", "-n", NAMESPACE, "-f"])
                .arg(&key)
                .arg(&ballot)
                .status()
                .unwrap()
                .success()
        );
        let signature = fs::read_to_string(ballot.with_extension("sig")).unwrap();
        if withdraw {
            desktop_writer(&profile)
                .append(
                    2,
                    Entry {
                        actor: agent(1),
                        event: Event::Withdraw {
                            pull_request: pr,
                            isolation: NonZeroU64::new(1).unwrap(),
                            head: head.clone(),
                            attempt: None,
                            reason: Withdrawal::Closed,
                        },
                    },
                )
                .unwrap();
        }
        let verdict = DesktopReview::Import {
            revision: if withdraw { 3 } else { 2 },
            ticket: packet.ticket,
            result: ReviewResult::RequestChanges,
            signature,
        };
        let result = desk.queue_review(&selected_root, &verdict, provider);
        if withdraw {
            assert!(result.is_err());
            assert!(matches!(
                desk.snapshot().queue_history.unwrap().observed.history,
                History::Withdrawn { .. }
            ));
        } else {
            assert_eq!(
                result.unwrap().queue_history.unwrap().observed.history,
                History::Denied
            );
        }
    }

    let repo_id = NonZeroU64::new(9).unwrap();
    let open = |profile: &Path| {
        Writer::new(
            profile,
            repo_id,
            QueuePolicy::new(
                agent(1),
                agent(2),
                PlatformRequirements {
                    feature: [Platform::Linux].into(),
                    ..Default::default()
                },
            )
            .unwrap(),
            QueueMode::Live,
            base.clone(),
        )
    };
    let writer = || open(&root);
    writer().append(0, queue.audit()[0].clone()).unwrap();
    let history = |profile: &Path, pull: &PullIdentity| {
        serde_json::to_value(HistoryView::read(profile, pull, None, None)).unwrap()["observed"]
            .clone()
    };
    assert_eq!(
        history(&root, &pull)["roles"],
        json!({"lane":"Feature","builder":1,"reviewer":null})
    );
    let packet = writer().assign(1, &scope, &pull, pr, agent(3)).unwrap();
    let assigned = history(&root, &pull)["roles"].clone();
    assert_eq!(assigned, json!({"lane":"Feature","builder":1,"reviewer":2}));
    let check_target = |expected| {
        let original = history(&root, &pull);
        assert_eq!(original["state"], expected);
        assert_eq!(original["roles"], assigned);
        let mut retargeted = (*pull).clone();
        retargeted.base_branch = "release".into();
        let mut renamed = (*pull).clone();
        renamed.repository = "fictional/renamed".into();
        for changed in [retargeted, renamed] {
            assert_eq!(
                history(&root, &changed),
                json!({"state":"stale_observation"}),
                "{expected}"
            );
        }
    };
    check_target("in_review");
    let artifact = String::from_utf8(packet.patch.clone()).unwrap();
    assert!(
        artifact.contains("+approved change")
            && !artifact.contains("Builder")
            && !artifact.contains("fictional/coast")
    );
    let ballot = root.join("ballot");
    fs::write(&ballot, packet.ballot(ReviewResult::Accept)).unwrap();
    assert!(
        Command::new("ssh-keygen")
            .args(["-Y", "sign", "-q", "-n", NAMESPACE, "-f"])
            .arg(key)
            .arg(&ballot)
            .status()
            .unwrap()
            .success()
    );
    let signature = fs::read_to_string(ballot.with_extension("sig")).unwrap();
    let verdict = (ReviewResult::Accept, signature);
    writer()
        .grade_with(2, &scope, &input, pr, verdict.clone(), provider)
        .unwrap();
    check_target("reviewed");
    assert_eq!(
        writer().grade_with(3, &scope, &input, pr, verdict, provider),
        Err(Block::Untrusted)
    );
    let receipt = writer().review(pr).unwrap();
    let mut queue = Queue::replay(policy, QueueMode::Live, base.clone(), queue.journal()).unwrap();
    let (entry, _) = receipt
        .check_with(&scope, &queue, &input, provider)
        .unwrap();
    let mut forged: Receipt =
        serde_json::from_value(serde_json::to_value(&receipt).unwrap()).unwrap();
    forged.result = ReviewResult::RequestChanges;
    assert_eq!(
        forged.check_with(&scope, &queue, &input, provider),
        Err(Problem::Signature)
    );
    for (pointer, replacement) in [
        ("/permission", json!("read")),
        ("/user/id", json!(88)),
        ("/base/ref", json!("next")),
        ("/base/sha", json!("c".repeat(40))),
        ("/head/sha", json!("d".repeat(40))),
        ("/base/repo/id", json!(33)),
    ] {
        let result = receipt.check_with(&scope, &queue, &input, |path| {
            let mut data: Value = serde_json::from_slice(&provider(path)?).unwrap();
            if let Some(field) = data.pointer_mut(pointer) {
                *field = replacement.clone()
            }
            Ok(serde_json::to_vec(&data).unwrap())
        });
        assert!(result.is_err(), "{pointer}");
    }
    let run = gh::verified::HostedRun {
        target: gh::EvidenceTarget {
            owner: "fictional".into(),
            repository: "coast".into(),
            pull_request: pr,
            head: head.clone(),
            base: base.clone(),
            tree: tree.clone(),
            workflow: agent(42).0,
            workflow_path: ".github/workflows/ci.yml".into(),
            run: agent(100).0,
            required_jobs: ["Linux".to_owned()].into(),
        },
        app: agent(51).0,
        signer_commit: base.clone(),
        workflow_ref: "refs/heads/main".into(),
        claims: vec![gh::CheckoutClaim {
            run: agent(100).0,
            attempt: agent(1).0,
            job: agent(200).0,
            commit: head.clone(),
        }],
    };
    let evidence = CandidateEvidence {
        scope: &scope,
        input: &input,
        expected: &pull,
        runs: &[run],
        platforms: [(Platform::Linux, "Linux".into())].into(),
    };
    let attest =
        |manifest: &gh::verified::JobBinding| manifest.checkout == head && manifest.tree == tree;
    assert_eq!(
        writer().assess_with(3, &evidence, provider, attest),
        Ok(Assessment::BlockedNoAtomicMerge)
    );
    let actual = writer().snapshot().unwrap();
    assert!(actual.merge_permit().is_some());
    assert_eq!(
        history(&root, &pull),
        json!({"state":"checked", "tree":tree, "platforms":["Linux"],"roles":assigned})
    );
    let mut changed = pull.clone();
    changed.head_tree = base.clone();
    assert_eq!(history(&root, &changed)["state"], "stale_observation");
    assert!(history(&root, &changed).get("roles").is_none());
    let mut changed = pull.clone();
    changed.account_id = agent(10).0;
    assert_eq!(history(&root, &changed)["state"], "stale_observation");
    let mut changed = pull.clone();
    changed.rules = gh::BasePolicy::Unavailable;
    assert_eq!(history(&root, &changed)["state"], "stale_observation");
    let mut changed = pull.clone();
    changed.checks = gh::HeadCheckObservation::Unavailable;
    assert_eq!(history(&root, &changed)["state"], "stale_observation");
    for (pointer, value, expected) in [
        (
            "/reviewDecision",
            json!("CHANGES_REQUESTED"),
            json!({"state":"reported","draft":false,"approval":"changes_requested","merge":"clean"}),
        ),
        (
            "/reviewDecision",
            json!("REVIEW_REQUIRED"),
            json!({"state":"reported","draft":false,"approval":"review_required","merge":"clean"}),
        ),
        (
            "/reviewDecision",
            Value::Null,
            json!({"state":"reported","draft":false,"approval":"unknown","merge":"clean"}),
        ),
        (
            "/isDraft",
            json!(true),
            json!({"state":"reported","draft":true,"approval":"approved","merge":"clean"}),
        ),
        (
            "/mergeStateStatus",
            json!("DIRTY"),
            json!({"state":"reported","draft":false,"approval":"approved","merge":"dirty"}),
        ),
        (
            "/mergeStateStatus",
            json!("UNKNOWN"),
            json!({"state":"reported","draft":false,"approval":"approved","merge":"unknown"}),
        ),
        (
            "/baseRefName",
            json!("release"),
            json!({"state":"unavailable"}),
        ),
    ] {
        let PullIdentityObservation::Ready(observed) =
            gh::observe_pull_identity_with(&input, |path| {
                let bytes = provider(path)?;
                if !path.starts_with("query Approvals") {
                    return Ok(bytes);
                }
                let mut data: Value = serde_json::from_slice(&bytes).unwrap();
                *data["data"]["repository"]["pullRequest"]
                    .pointer_mut(pointer)
                    .unwrap() = value.clone();
                Ok(serde_json::to_vec(&data).unwrap())
            })
        else {
            panic!("{pointer}");
        };
        assert_eq!(serde_json::to_value(&observed.readiness).unwrap(), expected);
        assert_eq!(observed.head, pull.head);
        assert_eq!(observed.base, pull.base);
        assert_eq!(
            history(&root, &observed),
            json!({"state":"stale_observation"})
        );
    }
    let PullIdentityObservation::Ready(missing) = gh::observe_pull_identity_with(&input, |path| {
        if path.starts_with("query Approvals") {
            return Err(EvidenceError::Unavailable);
        }
        provider(path)
    }) else {
        panic!("expected identity without readiness");
    };
    assert_eq!(
        history(&root, &missing),
        json!({"state":"stale_observation"})
    );
    assert_eq!(
        serde_json::to_value(&missing.readiness).unwrap(),
        json!({"state":"unavailable"})
    );
    let mut approval_reads = 0;
    assert_eq!(
        gh::observe_pull_identity_with(&input, |path| {
            let bytes = provider(path)?;
            if !path.starts_with("query Approvals") {
                return Ok(bytes);
            }
            approval_reads += 1;
            let mut data: Value = serde_json::from_slice(&bytes).unwrap();
            if approval_reads == 2 {
                data["data"]["repository"]["pullRequest"]["reviewDecision"] =
                    json!("REVIEW_REQUIRED");
            }
            Ok(serde_json::to_vec(&data).unwrap())
        }),
        PullIdentityObservation::Unavailable {
            problem: gh::PullIdentityProblem::ChangedDuringRead
        },
    );
    changed.base = head.clone();
    assert_eq!(history(&root, &changed)["state"], "stale_base");
    changed.head = base.clone();
    assert_eq!(history(&root, &changed)["state"], "stale_head");
    assert_eq!(writer().snapshot().unwrap(), actual);
    let copy_profile = || {
        let profile = tempfile::tempdir().unwrap();
        let journal = "queue-9-observed.json";
        fs::copy(root.join(journal), profile.path().join(journal)).unwrap();
        profile
    };
    for (field, invalid) in [
        ("/assignments", json!({})),
        ("/receipts/1/result", json!(ReviewResult::RequestChanges)),
        ("/receipts/1/assignment/binding/branch", json!("release")),
    ] {
        let profile = copy_profile();
        let file = profile.path().join("queue-9-observed.json");
        let mut record: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        *record.pointer_mut(field).unwrap() = invalid;
        fs::write(&file, serde_json::to_vec(&record).unwrap()).unwrap();
        assert_eq!(
            history(profile.path(), &pull),
            json!({"state":"unreadable"}),
            "{field}"
        );
    }
    let withdrawn = |profile: &Path, expected| {
        assert_eq!(
            history(profile, &pull),
            json!({"state":"withdrawn", "cause":expected})
        );
        let restarted = open(profile).snapshot().unwrap();
        assert!(restarted.active().is_none() && restarted.merge_permit().is_none());
        assert_eq!(
            restarted.candidate_status(pr),
            Some(CandidateStatus::Withdrawn)
        );
        assert!(matches!(restarted.audit().last().map(|entry| &entry.event),
            Some(Event::Withdraw {reason: Withdrawal::EvidenceLost {ticket, cause},..})
            if *ticket == receipt.assignment.binding.ticket && *cause == expected));
    };
    let profile = copy_profile();
    let mut requirements_absent = true;
    let transient = |path: &str| {
        if path.ends_with("/permission") {
            requirements_absent = false;
        }
        let bytes = provider(path)?;
        if requirements_absent && path.contains("/rules/branches/") {
            return Ok(b"[]".to_vec());
        }
        Ok(bytes)
    };
    assert_eq!(
        open(profile.path()).assess_with(actual.revision(), &evidence, transient, attest),
        Err(Block::Changed)
    );
    withdrawn(profile.path(), EvidenceLoss::ObservationChanged);
    for (pointer, value) in [
        ("/base/ref", json!("release")),
        ("/base/repo/id", json!(23)),
        ("/base/repo/full_name", json!("fictional/other")),
        ("/user/id", json!(42)),
    ] {
        let profile = copy_profile();
        let mut inspecting_run = false;
        let retargeted = |path: &str| {
            let bytes = provider(path)?;
            if path.ends_with("/attempts/1/jobs?per_page=100") {
                inspecting_run = true;
            } else if inspecting_run && path.ends_with("/pulls/17") {
                inspecting_run = false;
                let mut response: Value = serde_json::from_slice(&bytes).unwrap();
                *response.pointer_mut(pointer).unwrap() = value.clone();
                return Ok(serde_json::to_vec(&response).unwrap());
            }
            Ok(bytes)
        };
        assert_eq!(
            open(profile.path()).assess_with(actual.revision(), &evidence, retargeted, attest),
            Err(Block::Checks(gh::verified::Blocker::Changed)),
            "{pointer}"
        );
        withdrawn(profile.path(), EvidenceLoss::ObservationChanged);
    }
    let profile = copy_profile();
    assert_eq!(
        open(profile.path()).assess_with(actual.revision(), &evidence, provider, |_| false),
        Err(Block::Checks(gh::verified::Blocker::UnverifiedCheckout))
    );
    withdrawn(profile.path(), EvidenceLoss::HostedChecks);
    let profile = copy_profile();
    let unauthorized = |path: &str| {
        if path.ends_with("/permission") {
            return Ok(serde_json::to_vec(
                &json!({"permission":"read","user":{"id":3,"login":"grader"}}),
            )
            .unwrap());
        }
        provider(path)
    };
    assert_eq!(
        open(profile.path()).assess_with(actual.revision(), &evidence, unauthorized, attest),
        Err(Block::Review(Problem::Authority))
    );
    withdrawn(profile.path(), EvidenceLoss::Review);
    assert_eq!(
        writer().append(
            actual.revision(),
            Entry {
                actor: agent(1),
                event: Event::ObserveMerge {
                    attempt: actual.active().unwrap().id,
                    pull_request: pr,
                    base: base.clone(),
                    head: head.clone(),
                    merge: head.clone(),
                    tree: tree.clone()
                }
            }
        ),
        Err(Block::Untrusted)
    );
    for (pointer, value) in [
        ("/repository/pullRequest/baseRefName", json!("next")),
        ("/repository/pullRequest/number", json!(18)),
        ("/repository/pullRequest/author/databaseId", json!(11)),
        ("/repository/pullRequest/state", json!("CLOSED")),
        ("/repository/pullRequest/isDraft", json!(true)),
        ("/repository/pullRequest/author", Value::Null),
        ("/repository/fullDatabaseId", json!(12)),
        ("/repository/nameWithOwner", json!("fictional/other")),
        ("/viewer/databaseId", json!(5)),
        ("/viewer/login", json!("other")),
    ] {
        let profile = copy_profile();
        let approval = |path: &str| {
            let bytes = provider(path)?;
            if !path.starts_with("query Approvals") {
                return Ok(bytes);
            }
            let mut response: Value = serde_json::from_slice(&bytes).unwrap();
            *response["data"].pointer_mut(pointer).unwrap() = value.clone();
            Ok(serde_json::to_vec(&response).unwrap())
        };
        assert_eq!(
            open(profile.path()).assess_with(actual.revision(), &evidence, approval, attest),
            Err(Block::Approval),
            "{pointer}"
        );
        withdrawn(profile.path(), EvidenceLoss::Approval);
    }
    let revoked = |path: &str| {
        if path.starts_with("query Approvals") {
            Ok(b"{}".to_vec())
        } else {
            provider(path)
        }
    };
    assert_eq!(
        writer().assess_with(actual.revision(), &evidence, revoked, attest),
        Err(Block::Approval)
    );
    withdrawn(&root, EvidenceLoss::Approval);
    fs::write(checkout.join("report.md"), "different content").unwrap();
    assert_eq!(
        receipt.check_with(&scope, &queue, &input, provider),
        Err(Problem::Checkout)
    );
    git(&checkout, &["restore", "report.md"]);
    queue.record(queue.revision(), entry.clone()).unwrap();
    assert_eq!(
        queue.record(queue.revision(), entry),
        Err(Rejection::InvalidReview)
    );
    assert!(receipt.check_with(&scope, &queue, &input, provider).is_ok());
    git(&source, &["worktree", "move", "../review", "../previous"]);
    git(
        &source,
        &["worktree", "add", "--detach", "../review", head.as_str()],
    );
    assert_eq!(
        receipt.check_with(&scope, &queue, &input, provider),
        Err(Problem::Stale)
    );
    git(
        &source,
        &["worktree", "move", "../review", "../replacement"],
    );
    git(&source, &["worktree", "move", "../previous", "../review"]);
    let ticket = receipt.assignment.binding.ticket;
    queue
        .record(
            queue.revision(),
            Entry {
                actor: agent(1),
                event: Event::Withdraw {
                    pull_request: pr,
                    isolation: build.isolation,
                    head: head.clone(),
                    attempt: None,
                    reason: Withdrawal::ReviewDismissed { ticket },
                },
            },
        )
        .unwrap();
    assert_eq!(
        receipt.check_with(&scope, &queue, &input, provider),
        Err(Problem::Stale)
    );
}
