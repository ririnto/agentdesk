use super::*;
use crate::integration::{
    Event, Lane, PlatformRequirements, QueuePolicy, Rejection, Risk, Withdrawal,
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
    let provider = |endpoint: &str| {
        let value = match endpoint {
            "user" => json!({"id":1,"login":"coordinator"}),
            "repos/fictional/coast/pulls/17" => {
                json!({"number":17,"state":"open","user":{"id":4},"base":{"ref":"main","repo":{"id":9,"full_name":"fictional/coast"},"sha":base},"head":{"sha":head}})
            }
            "repos/fictional/coast/collaborators/grader/permission" => {
                json!({"user":{"id":3,"login":"grader"},"permission":"write"})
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
    let (assignment, packet) = Assignment::issue(&scope, &queue, pr, &pull).unwrap();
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
    let receipt = assignment.receive(
        ReviewResult::Accept,
        fs::read_to_string(ballot.with_extension("sig")).unwrap(),
    );
    let journal = root.join("review.json");
    crate::persist(&journal, &(queue.journal(), receipt)).unwrap();
    let (saved, receipt): (_, Receipt) =
        serde_json::from_slice(&fs::read(journal).unwrap()).unwrap();
    let mut queue = Queue::replay(policy, QueueMode::Live, base.clone(), saved).unwrap();
    let entry = receipt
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
