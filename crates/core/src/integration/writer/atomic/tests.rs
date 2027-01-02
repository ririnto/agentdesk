use super::*;
use crate::git;
use std::{
    io::Write,
    process::{Output, Stdio},
};

fn output(root: &Path, args: &[&str], input: Option<&[u8]>) -> Output {
    let mut process = git::git_command(root, args);
    for (name, _) in
        std::env::vars_os().filter(|(name, _)| name.to_string_lossy().starts_with("GIT_"))
    {
        process.env_remove(name);
    }
    let mut child = process
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", root.join("fixture-unused-git-config"))
        .env("GIT_AUTHOR_NAME", "Atomic fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Atomic fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(bytes) = input {
        child.stdin.take().unwrap().write_all(bytes).unwrap();
    }
    child.wait_with_output().unwrap()
}

fn command(root: &Path, args: &[&str], input: Option<&[u8]>) -> String {
    let output = output(root, args, input);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

struct Fixture {
    repo: PathBuf,
    current: IntegrationTarget,
    authority: AtomicAuthority,
    trust: [u8; 32],
    calls: usize,
    lookups: usize,
    lost_response: bool,
    reject: bool,
    unavailable_receipt: bool,
    receipt_override: Option<AtomicReceipt>,
    revoked: bool,
}

impl Fixture {
    fn new(root: &Path, source: &Path, current: IntegrationTarget) -> Self {
        command(
            root,
            &[
                "clone",
                "--bare",
                "--no-hardlinks",
                source.to_str().unwrap(),
                "provider.git",
            ],
            None,
        );
        let repo = root.join("provider.git");
        assert_eq!(
            command(&repo, &["rev-parse", "refs/heads/main"], None),
            current.base.as_str()
        );
        let authority = AtomicAuthority {
            provider: "fixture-atomic-provider".into(),
            repository_id: current.repository_id,
            account: current.account,
            contract: AtomicContract::ExactMergeV1,
        };
        let trust = native_trust(root, current.repository_id).unwrap().digest;
        Self {
            repo,
            current,
            authority,
            trust,
            calls: 0,
            lookups: 0,
            lost_response: false,
            reject: false,
            unavailable_receipt: false,
            receipt_override: None,
            revoked: false,
        }
    }
    fn ref_name(id: &IntentId) -> String {
        format!("refs/agentdesk-receipts/{}", id.as_str())
    }
    fn branch(&self) -> String {
        command(&self.repo, &["rev-parse", "refs/heads/main"], None)
    }
    fn stored_receipt(&self, id: &IntentId) -> AtomicReceipt {
        let data = command(&self.repo, &["cat-file", "blob", &Self::ref_name(id)], None);
        serde_json::from_str(&data).unwrap()
    }
}

impl AtomicProvider for Fixture {
    fn authority(&mut self, target: &IntegrationTarget) -> Result<AtomicAuthority, AtomicBlock> {
        if self.revoked {
            return Err(AtomicBlock::Revoked);
        }
        if target != &self.current {
            return Err(AtomicBlock::Revoked);
        }
        Ok(self.authority.clone())
    }

    fn accept_once(&mut self, intent: &IntegrationIntent) -> Result<(), AtomicBlock> {
        self.calls += 1;
        assert_eq!(self.calls, 1, "duplicate remote acceptance request");
        assert_eq!(intent.authority, self.authority);
        assert_eq!(intent.target, self.current);
        assert_eq!(intent.native_trust_digest, self.trust);
        assert_eq!(self.branch(), intent.target.base.as_str());
        let target = &intent.target;
        let outcome = if self.reject {
            AtomicOutcome::Rejected
        } else {
            let merge = command(
                &self.repo,
                &[
                    "-c",
                    "commit.gpgsign=false",
                    "commit-tree",
                    target.tree.as_str(),
                    "-p",
                    target.base.as_str(),
                    "-p",
                    target.head.as_str(),
                ],
                Some(b"Atomic fixture merge\n"),
            );
            AtomicOutcome::Accepted {
                merge: merge.try_into().unwrap(),
                tree: target.tree.clone(),
            }
        };
        let receipt = AtomicReceipt {
            intent: intent.clone(),
            outcome: outcome.clone(),
        };
        let blob = command(
            &self.repo,
            &["hash-object", "-w", "--stdin"],
            Some(&serde_json::to_vec(&receipt).unwrap()),
        );
        let reference = Self::ref_name(&intent.id);
        let branch = match outcome {
            AtomicOutcome::Accepted { merge, .. } => format!(
                "update refs/heads/main {} {}\n",
                merge.as_str(),
                target.base.as_str()
            ),
            AtomicOutcome::Rejected => format!("verify refs/heads/main {}\n", target.base.as_str()),
        };
        let transaction = format!("start\n{branch}create {reference} {blob}\nprepare\ncommit\n");
        command(
            &self.repo,
            &["update-ref", "--stdin"],
            Some(transaction.as_bytes()),
        );
        if self.lost_response {
            return Err(AtomicBlock::Unavailable);
        }
        Ok(())
    }

    fn receipt(&mut self, id: &IntentId) -> Result<Option<AtomicReceipt>, AtomicBlock> {
        self.lookups += 1;
        if self.unavailable_receipt {
            return Ok(None);
        }
        if let Some(receipt) = &self.receipt_override {
            return Ok(Some(receipt.clone()));
        }
        let reference = Self::ref_name(id);
        if !output(
            &self.repo,
            &["show-ref", "--verify", "--quiet", &reference],
            None,
        )
        .status
        .success()
        {
            return Ok(None);
        }
        Ok(Some(self.stored_receipt(id)))
    }
}

#[cfg(unix)]
fn fail_after_replacement(path: &Path, record: &Record) -> std::io::Result<()> {
    use std::os::{fd::OwnedFd, unix::net::UnixStream};
    let (socket, _peer) = UnixStream::pair().unwrap();
    let fd: OwnedFd = socket.into();
    let socket = File::from(fd);
    let mut barriers = 0;
    crate::persist_durable_with(path, record, |path| {
        barriers += 1;
        if barriers == 1 {
            crate::sync_namespace(path)
        } else {
            socket.sync_all()
        }
    })
}

pub(in crate::integration) fn exercise_checked(
    profile: &Path,
    input: &PullIdentityRequest,
    pull: &PullIdentity,
    get: impl FnMut(&str) -> Result<Vec<u8>, gh::EvidenceError> + Copy,
    attest: impl FnMut(&verified::JobBinding) -> bool + Copy,
) {
    let original = Writer::desktop_writer(profile, pull).unwrap();
    let (record, queue) = original.load().unwrap();
    let target = target_for(&record, &queue).unwrap();
    assert_eq!(target.revision, 7);
    assert_eq!(target.repository, "fictional/coast");
    assert_eq!(target.branch, "main");
    assert_eq!(target.pull_request.0.get(), 17);
    assert_eq!(target.base, pull.base);
    assert_eq!(target.head, pull.head);
    assert_eq!(target.tree, pull.head_tree);
    let source = Path::new(&input.root);
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    let copy_profile = |name: &str| {
        let directory = root.join(name);
        fs::create_dir(&directory).unwrap();
        for file in [
            "workspace-v1.json",
            "queue-9-observed.json",
            "reviewer-pins-v1.json",
            "hosted-plans-v1.json",
        ] {
            fs::copy(profile.join(file), directory.join(file)).unwrap();
        }
        let operator_pin = serde_json::json!({"9":{"provider":"fixture-atomic-provider","repository_id":9,"account":1,"contract":"ExactMergeV1"}});
        fs::write(
            directory.join("atomic-provider-pins-v1.json"),
            serde_json::to_vec(&operator_pin).unwrap(),
        )
        .unwrap();
        directory
    };
    let local = copy_profile("interrupted");
    let mut provider = Fixture::new(&local, source, target.clone());
    let begin = |directory: &Path, expected: &PullIdentity, revision, provider: &mut Fixture| {
        Writer::begin_atomic_with(
            directory,
            input,
            expected,
            revision,
            provider,
            (get, attest),
            crate::persist_durable,
        )
    };
    let provider_pins = local.join("atomic-provider-pins-v1.json");
    let saved_provider_pins = fs::read(&provider_pins).unwrap();
    fs::remove_file(&provider_pins).unwrap();
    assert_eq!(
        begin(&local, pull, 7, &mut provider),
        Err(Block::Atomic(AtomicBlock::Revoked))
    );
    fs::write(&provider_pins, &saved_provider_pins).unwrap();
    let mut incompatible: serde_json::Value = serde_json::from_slice(&saved_provider_pins).unwrap();
    incompatible["9"]["provider"] = serde_json::json!("another-provider");
    fs::write(&provider_pins, serde_json::to_vec(&incompatible).unwrap()).unwrap();
    assert_eq!(
        begin(&local, pull, 7, &mut provider),
        Err(Block::Atomic(AtomicBlock::Unsupported))
    );
    fs::write(&provider_pins, &saved_provider_pins).unwrap();
    provider.authority.contract = AtomicContract::HeadOnly;
    assert_eq!(
        begin(&local, pull, 7, &mut provider),
        Err(Block::Atomic(AtomicBlock::Unsupported))
    );
    provider.authority.contract = AtomicContract::ExactMergeV1;
    provider.revoked = true;
    assert_eq!(
        begin(&local, pull, 7, &mut provider),
        Err(Block::Atomic(AtomicBlock::Revoked))
    );
    provider.revoked = false;
    let writer = Writer::desktop_writer(&local, pull).unwrap();
    assert!(writer.pending_integration().unwrap().is_none());
    assert_eq!(provider.calls, 0);
    assert_eq!(provider.branch(), target.base.as_str());
    if !cfg!(unix) {
        assert_eq!(
            begin(&local, pull, 7, &mut provider),
            Err(Block::Atomic(AtomicBlock::DurabilityUnavailable))
        );
        assert_eq!(writer.snapshot().unwrap().revision(), 7);
        assert!(writer.pending_integration().unwrap().is_none());
        assert_eq!(provider.calls, 0);
        assert_eq!(provider.branch(), target.base.as_str());
        return;
    }
    #[cfg(unix)]
    {
        let failure = copy_profile("failed-durable-barrier");
        let mut failed_provider = Fixture::new(&failure, source, target.clone());
        assert_eq!(
            Writer::begin_atomic_with(
                &failure,
                input,
                pull,
                7,
                &mut failed_provider,
                (get, attest),
                fail_after_replacement
            ),
            Err(Block::Atomic(AtomicBlock::DurabilityUnavailable))
        );
        assert_eq!(failed_provider.calls, 0);
        assert_eq!(failed_provider.branch(), target.base.as_str());
        let interrupted = Writer::desktop_writer(&failure, pull).unwrap();
        let failed_id = interrupted.pending_integration().unwrap().unwrap();
        assert_eq!(interrupted.snapshot().unwrap().revision(), 8);
        assert_eq!(
            interrupted.recover_atomic(&failed_id, source, &mut failed_provider),
            Ok(IntegrationProgress::Pending(failed_id.clone()))
        );
        assert_eq!(
            begin(&failure, pull, 8, &mut failed_provider),
            Ok(IntegrationProgress::Pending(failed_id))
        );
        assert_eq!(failed_provider.calls, 0);
    }
    provider.lost_response = true;
    let IntegrationProgress::Pending(id) = begin(&local, pull, 7, &mut provider).unwrap() else {
        panic!("expected interrupted acknowledgement")
    };
    assert_eq!(provider.calls, 1);
    assert_eq!(provider.lookups, 0);
    let accepted = provider.stored_receipt(&id);
    let AtomicOutcome::Accepted { merge, tree } = &accepted.outcome else {
        panic!("actual provider did not accept")
    };
    assert_eq!(provider.branch(), merge.as_str());
    assert_eq!(
        git::commit_identity(&provider.repo, merge),
        Some((tree.clone(), vec![target.base.clone(), target.head.clone()]))
    );
    let reopened = Writer::desktop_writer(&local, pull).unwrap();
    assert_eq!(reopened.pending_integration().unwrap(), Some(id.clone()));
    let prepared = fs::read(&reopened.file).unwrap();
    for damage in 0..2 {
        let mut record: serde_json::Value = serde_json::from_slice(&prepared).unwrap();
        if damage == 0 {
            record.as_object_mut().unwrap().remove("atomic");
        } else {
            let pending = record["atomic"]
                .as_object_mut()
                .unwrap()
                .values_mut()
                .next()
                .unwrap();
            pending["intent"]["id"] = serde_json::json!(Uuid::new_v4().to_string());
        }
        fs::write(&reopened.file, serde_json::to_vec(&record).unwrap()).unwrap();
        assert_eq!(reopened.snapshot().err(), Some(Block::Storage));
    }
    fs::write(&reopened.file, prepared).unwrap();
    assert_eq!(
        begin(&local, pull, 7, &mut provider),
        Err(Block::Queue(Rejection::StaleRevision))
    );

    assert_eq!(reopened.snapshot().unwrap().revision(), 8);
    assert_eq!(
        reopened.append(
            8,
            Entry {
                actor: Agent(target.account),
                event: Event::AdvanceBase {
                    previous: target.base.clone(),
                    main: merge.clone()
                }
            }
        ),
        Err(Block::Atomic(AtomicBlock::Pending))
    );
    assert_eq!(
        begin(&local, pull, 8, &mut provider),
        Ok(IntegrationProgress::Pending(id.clone()))
    );
    let mut wrong_scope = pull.clone();
    wrong_scope.base_branch = "other".into();
    assert_eq!(
        begin(&local, &wrong_scope, 8, &mut provider),
        Err(Block::Changed)
    );
    assert_eq!(provider.calls, 1);
    provider.revoked = true;
    assert_eq!(
        reopened.recover_atomic(&id, source, &mut provider),
        Err(Block::Atomic(AtomicBlock::Revoked))
    );
    provider.revoked = false;
    let pins = local.join("reviewer-pins-v1.json");
    let saved_pins = fs::read(&pins).unwrap();
    fs::remove_file(&pins).unwrap();
    assert_eq!(
        reopened.recover_atomic(&id, source, &mut provider),
        Err(Block::Atomic(AtomicBlock::Revoked))
    );
    fs::write(&pins, saved_pins).unwrap();
    fs::remove_file(&provider_pins).unwrap();
    assert_eq!(
        reopened.recover_atomic(&id, source, &mut provider),
        Err(Block::Atomic(AtomicBlock::Revoked))
    );
    fs::write(&provider_pins, saved_provider_pins).unwrap();
    let old_identity = provider.authority.provider.clone();
    provider.authority.provider = "different-provider".into();
    assert_eq!(
        reopened.recover_atomic(&id, source, &mut provider),
        Err(Block::Atomic(AtomicBlock::Revoked))
    );
    provider.authority.provider = old_identity;
    provider.unavailable_receipt = true;
    assert_eq!(
        reopened.recover_atomic(&id, source, &mut provider),
        Ok(IntegrationProgress::Pending(id.clone()))
    );
    provider.unavailable_receipt = false;
    provider.receipt_override = None;
    assert_eq!(
        reopened.recover_atomic(&id, source, &mut provider),
        Err(Block::Atomic(AtomicBlock::UnverifiedCommit))
    );
    command(
        source,
        &[
            "fetch",
            "--no-tags",
            provider.repo.to_str().unwrap(),
            "refs/heads/main",
        ],
        None,
    );
    for change in 0..4 {
        let mut forged = accepted.clone();
        match change {
            0 => forged.intent.id = IntentId(Uuid::new_v4().to_string()),
            1 => forged.intent.target.base = target.head.clone(),
            2 => forged.intent.target.jobs_digest[0] ^= 1,
            _ => {
                forged.outcome = AtomicOutcome::Accepted {
                    merge: merge.clone(),
                    tree: target.base.clone(),
                }
            }
        }
        provider.receipt_override = Some(forged);
        assert_eq!(
            reopened.recover_atomic(&id, source, &mut provider),
            Err(Block::Atomic(AtomicBlock::MismatchedReceipt))
        );
        assert_eq!(reopened.snapshot().unwrap().revision(), 8);
    }
    let wrong_merge: GitId = command(
        source,
        &[
            "-c",
            "commit.gpgsign=false",
            "commit-tree",
            target.tree.as_str(),
            "-p",
            target.base.as_str(),
        ],
        Some(
            b"Wrong parent fixture
",
        ),
    )
    .try_into()
    .unwrap();
    let mut forged = accepted.clone();
    forged.outcome = AtomicOutcome::Accepted {
        merge: wrong_merge,
        tree: target.tree.clone(),
    };
    provider.receipt_override = Some(forged);
    assert_eq!(
        reopened.recover_atomic(&id, source, &mut provider),
        Err(Block::Atomic(AtomicBlock::UnverifiedCommit))
    );
    assert_eq!(reopened.snapshot().unwrap().revision(), 8);
    provider.receipt_override = None;
    #[cfg(unix)]
    assert_eq!(
        reopened.recover_atomic_with(&id, source, &mut provider, fail_after_replacement),
        Err(Block::Atomic(AtomicBlock::DurabilityUnavailable))
    );
    let completed = Writer::desktop_writer(&local, pull).unwrap();
    assert_eq!(
        completed.recover_atomic(&id, source, &mut provider),
        Ok(IntegrationProgress::Recorded {
            id: id.clone(),
            outcome: accepted.outcome.clone()
        })
    );
    assert_eq!(completed.pending_integration().unwrap(), None);
    let final_queue = completed.snapshot().unwrap();
    assert_eq!(final_queue.revision(), 9);
    assert_eq!(final_queue.base(), merge);
    assert_eq!(
        final_queue.candidate_status(target.pull_request),
        Some(CandidateStatus::Merged)
    );
    assert!(final_queue.merge_permit().is_none());
    let lookups = provider.lookups;
    assert_eq!(
        completed.recover_atomic(&id, source, &mut provider),
        Ok(IntegrationProgress::Recorded {
            id: id.clone(),
            outcome: accepted.outcome.clone()
        })
    );
    assert_eq!(provider.calls, 1);
    assert_eq!(provider.lookups, lookups);
    let mut damaged: serde_json::Value =
        serde_json::from_slice(&fs::read(&completed.file).unwrap()).unwrap();
    damaged.as_object_mut().unwrap().remove("atomic");
    fs::write(&completed.file, serde_json::to_vec(&damaged).unwrap()).unwrap();
    assert_eq!(completed.snapshot().err(), Some(Block::Storage));
    let denied = copy_profile("terminal-denial");
    let mut provider = Fixture::new(&denied, source, target.clone());
    provider.reject = true;
    let IntegrationProgress::Recorded {
        id,
        outcome: AtomicOutcome::Rejected,
    } = begin(&denied, pull, 7, &mut provider).unwrap()
    else {
        panic!("expected terminal rejection")
    };
    assert_eq!(provider.branch(), target.base.as_str());
    let writer = Writer::desktop_writer(&denied, pull).unwrap();
    assert_eq!(writer.snapshot().unwrap().revision(), 9);
    assert!(writer.snapshot().unwrap().merge_permit().is_none());
    assert_eq!(
        writer.recover_atomic(&id, source, &mut provider),
        Ok(IntegrationProgress::Recorded {
            id,
            outcome: AtomicOutcome::Rejected
        })
    );
    assert_eq!(provider.calls, 1);
}
