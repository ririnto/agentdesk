//! Fixed local synthetic trials. They cannot produce live model qualification.

use crate::execution::{
    BlindArm, Evaluation, EvaluationPlan, EvaluationScope, ExecutionBoundary, Gates, TrialOutcome,
    TrialSlot,
};
use std::num::NonZero;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::Path,
    process::{Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

pub const MODEL: &str = "synthetic-fake-provider@1";
pub const RUNNER: &str = "synthetic-worktree@4";
pub const STRUCTURED: &str = "synthetic-structured@1";
pub const SHELL: &str = "synthetic-bash@1";
pub const POLICY: &str = "synthetic-local-fixture@1";
pub const FIXTURE_IDS: [&str; 3] = ["bug-fix@1", "feature@1", "performance@1"];

pub fn plan() -> EvaluationPlan<'static> {
    EvaluationPlan {
        id: "synthetic-suite",
        scope: EvaluationScope {
            model_revision: MODEL,
            effort: "synthetic",
            runner_revision: RUNNER,
            structured_revision: STRUCTURED,
            shell_first_revision: SHELL,
            boundary: ExecutionBoundary {
                policy: POLICY,
                time_limit_ms: NonZero::new(30_000).unwrap(),
                token_limit: NonZero::new(1).unwrap(),
                cost_limit_micros: NonZero::new(1).unwrap(),
                memory_limit_bytes: NonZero::new(1).unwrap(),
            },
        },
        fixtures: &FIXTURE_IDS,
        gates: Gates {
            minimum_fixtures: NonZero::new(3).unwrap(),
            minimum_wall_time_improvement_percent: NonZero::new(10).unwrap(),
            maximum_peak_memory_increase_percent: 5,
        },
    }
}

struct Fixture {
    initial: &'static str,
    candidate: &'static str,
    verifier: &'static str,
}

fn fixture(id: &str) -> Fixture {
    match id {
        "bug-fix@1" => Fixture {
            initial: "pub fn sum(xs: &[i32]) -> i32 { xs.iter().filter(|n| **n > 0).sum() }",
            candidate: "pub fn sum(xs: &[i32]) -> i32 { xs.iter().sum() }",
            verifier: r#"
mod candidate;
fn task() { assert_eq!(candidate::sum(&[-4, 2, -1]), -3); }
fn existing_behavior() { assert_eq!(candidate::sum(&[1, 2]), 3); assert_eq!(candidate::sum(&[]), 0); }
"#,
        },
        "feature@1" => Fixture {
            initial: "pub fn unique(xs: &[i32]) -> usize { xs.len() }",
            candidate: "pub fn unique(xs: &[i32]) -> usize { xs.iter().collect::<std::collections::HashSet<_>>().len() }",
            verifier: r#"
mod candidate;
fn task() { assert_eq!(candidate::unique(&[1, 1, 2, 3, 2]), 3); }
fn existing_behavior() { assert_eq!(candidate::unique(&[1, 2]), 2); assert_eq!(candidate::unique(&[]), 0); }
"#,
        },
        "performance@1" => Fixture {
            initial: r#"pub fn find(xs: &[i32], key: i32, mut compare: impl FnMut(i32, i32) -> std::cmp::Ordering) -> bool {
    xs.iter().any(|x| compare(*x, key).is_eq())
}"#,
            candidate: r#"pub fn find(xs: &[i32], key: i32, mut compare: impl FnMut(i32, i32) -> std::cmp::Ordering) -> bool {
    xs.binary_search_by(|x| compare(*x, key)).is_ok()
}"#,
            verifier: r#"
mod candidate;
fn task() {
    let values: Vec<i32> = (0..2048).step_by(2).collect();
    for (key, expected) in [(2046, true), (1023, false), (0, true)] {
        let mut operations = 0;
        let result = candidate::find(&values, key, |a,b| { operations += 1; a.cmp(&b) });
        assert_eq!(result, expected);
        assert!(operations <= 12, "{operations} comparisons");
    }
}
fn existing_behavior() {
    assert!(candidate::find(&[1,2,3], 2, |a,b| a.cmp(&b)));
    assert!(!candidate::find(&[], 1, |a,b| a.cmp(&b)));
}
"#,
        },
        _ => unreachable!("validated fixed fixture ID"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyntheticHarness {
    Structured,
    ShellFirst,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Verification {
    Passed,
    AssertionFailed,
    RegressionFailed,
    BothFailed,
    CompileFailed,
    Unavailable,
    DeadlineExceeded,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub enum TrialError {
    Storage,
    DeadlineExceeded,
    InvalidPlan,
    SetupUnavailable,
    Incomplete,
    PolicyMismatch,
    LeakedLabel,
    InvalidGrade,
}

/// Opaque IDs and randomized presentation order hide the registered arms.
#[derive(Debug)]
pub struct BlindArtifact {
    pub id: String,
    pub fixture: &'static str,
    pub source: String,
    pub baseline: Verification,
    pub verification: Verification,
}

#[derive(Debug)]
pub struct BlindGrade {
    pub id: String,
    pub outcome: TrialOutcome,
}

#[derive(Debug)]
pub struct SyntheticRow {
    pub artifact: BlindArtifact,
    pub fixture_commit: String,
    pub ordinal: usize,
    pub arm: BlindArm,
    pub harness: SyntheticHarness,
    pub grade: TrialOutcome,
    pub elapsed: Duration,
    pub edit_elapsed: Duration,
    pub local_edits: u64,
    pub policy: &'static str,
    pub model_tokens: Option<u64>,
    pub model_cost_micros: Option<u64>,
    pub model_tool_calls: Option<u64>,
    pub peak_memory_bytes: Option<u64>,
}

impl SyntheticRow {
    pub fn measurement(&self) -> serde_json::Value {
        serde_json::json!({
            "commit": self.fixture_commit,
            "baseline": self.artifact.baseline,
            "verification": self.artifact.verification,
            "edit_ns": self.edit_elapsed.as_nanos(),
            "elapsed_ns": self.elapsed.as_nanos(),
            "tokens": self.model_tokens,
            "cost_micros": self.model_cost_micros,
            "tool_calls": self.model_tool_calls,
            "peak_memory_bytes": self.peak_memory_bytes,
        })
    }
}

#[derive(Debug)]
pub struct SyntheticReport<'a> {
    pub plan: &'a EvaluationPlan<'a>,
    pub rows: Vec<SyntheticRow>,
}

/// Coordinator-owned in-process batch. No method yields a TrialReceipt or Qualification.
pub struct SyntheticBatch<'a> {
    plan: &'a EvaluationPlan<'a>,
    rows: Vec<SyntheticRow>,
}

impl<'a> SyntheticBatch<'a> {
    pub fn artifacts(&self) -> impl Iterator<Item = &BlindArtifact> {
        self.rows.iter().map(|row| &row.artifact)
    }

    pub fn complete(mut self, grades: Vec<BlindGrade>) -> Result<SyntheticReport<'a>, TrialError> {
        if grades.len() != self.rows.len() {
            return Err(TrialError::Incomplete);
        }
        let mut by_id = BTreeMap::new();
        for grade in grades {
            by_id.insert(grade.id, grade.outcome);
        }
        for row in &mut self.rows {
            let grade = by_id
                .remove(&row.artifact.id)
                .ok_or(TrialError::InvalidGrade)?;
            if grade != outcome(&row.artifact) {
                return Err(TrialError::InvalidGrade);
            }
            row.grade = grade;
        }
        self.rows.sort_by_key(|row| row.ordinal);
        Ok(SyntheticReport {
            plan: self.plan,
            rows: self.rows,
        })
    }
}

pub fn outcome(artifact: &BlindArtifact) -> TrialOutcome {
    match (artifact.baseline, artifact.verification) {
        (Verification::Passed, _) => TrialOutcome::NotReproduced,
        (Verification::AssertionFailed, Verification::Passed) => TrialOutcome::Pass,
        (
            Verification::AssertionFailed,
            Verification::RegressionFailed | Verification::BothFailed,
        ) => TrialOutcome::Regressed,
        _ => TrialOutcome::Failed,
    }
}

/// Executes only fixed trusted Rust fixtures. This is not a model-code sandbox.
pub fn run<'a>(
    plan: &'a EvaluationPlan<'a>,
    shell_first: BlindArm,
    output: Option<&Path>,
) -> Result<SyntheticBatch<'a>, TrialError> {
    let root = tempfile::tempdir().map_err(|_| TrialError::SetupUnavailable)?;
    run_with(plan, shell_first, root, output, |_, source| {
        Some((source.to_owned(), POLICY))
    })
}

fn run_with<'a>(
    plan: &'a EvaluationPlan<'a>,
    shell_first: BlindArm,
    root: tempfile::TempDir,
    output: Option<&Path>,
    fake: impl FnMut(SyntheticHarness, &str) -> Option<(String, &'static str)>,
) -> Result<SyntheticBatch<'a>, TrialError> {
    if plan.validate().is_err()
        || plan.scope.model_revision != MODEL
        || plan.scope.effort != "synthetic"
        || plan.scope.runner_revision != RUNNER
        || plan.scope.structured_revision != STRUCTURED
        || plan.scope.shell_first_revision != SHELL
        || plan.scope.boundary.policy != POLICY
        || plan.fixtures.iter().copied().collect::<BTreeSet<_>>() != FIXTURE_IDS.into()
    {
        return Err(TrialError::InvalidPlan);
    }
    let evaluation = Evaluation::new(plan, shell_first);
    if let Some(directory) = output {
        fs::create_dir(directory).map_err(|_| TrialError::Storage)?;
    }
    let checkpoint = |rows: &[SyntheticRow], stopped: Option<&TrialError>| {
        let Some(directory) = output else {
            return Ok(());
        };
        use serde_json::json;
        let slots: Vec<_> = evaluation
            .slots()
            .map(|slot| {
                let measurement = rows.get(slot.ordinal).map(SyntheticRow::measurement);
                json!({"fixture":slot.fixture,"ordinal":slot.ordinal,"measurement":measurement})
            })
            .collect();
        crate::persist(
            &directory.join("progress.json"),
            &json!({"plan":plan,"slots":slots,"stopped":stopped}),
        )
        .map_err(|_| TrialError::Storage)
    };
    let mut rows = Vec::new();
    checkpoint(&rows, None)?;
    let result = dispatch(plan, shell_first, evaluation.slots(), root, fake, |row| {
        rows.push(row);
        checkpoint(&rows, None)
    });
    if let Err(problem) = result {
        checkpoint(&rows, Some(&problem))?;
        return Err(problem);
    }
    rows.sort_by(|a, b| a.artifact.id.cmp(&b.artifact.id));
    Ok(SyntheticBatch { plan, rows })
}

fn dispatch<'a>(
    plan: &EvaluationPlan<'_>,
    shell_first: BlindArm,
    schedule: impl Iterator<Item = TrialSlot<'a>>,
    root: tempfile::TempDir,
    mut fake: impl FnMut(SyntheticHarness, &str) -> Option<(String, &'static str)>,
    mut measured: impl FnMut(SyntheticRow) -> Result<(), TrialError>,
) -> Result<(), TrialError> {
    let runner = Runner {
        runtime: tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| TrialError::SetupUnavailable)?,
        limit: Duration::from_millis(plan.scope.boundary.time_limit_ms.get()),
    };
    let mut fixtures = BTreeMap::new();
    for fixture_id in FIXTURE_IDS {
        let specification = fixture(fixture_id);
        let repository = root.path().join(fixture_id);
        fs::create_dir(&repository).map_err(|_| TrialError::SetupUnavailable)?;
        git(&repository, &["init", "-q", "-b", "main", "--template="])?;
        fs::write(repository.join("candidate.rs"), specification.initial)
            .map_err(|_| TrialError::SetupUnavailable)?;
        git(&repository, &["add", "candidate.rs"])?;
        git(&repository, &["commit", "-qm", "synthetic fixture"])?;
        let commit = git(&repository, &["rev-parse", "HEAD"])?;
        let baseline = runner.verify(
            root.path(),
            specification.initial,
            specification.verifier,
            Instant::now(),
        );
        fixtures.insert(fixture_id, (repository, commit, specification, baseline));
    }
    let mut slots = Vec::new();
    for slot in schedule {
        let started = Instant::now();
        let (&fixture_id, (repository, commit, specification, baseline)) = fixtures
            .get_key_value(slot.fixture)
            .ok_or(TrialError::InvalidPlan)?;
        let directory =
            tempfile::tempdir_in(root.path()).map_err(|_| TrialError::SetupUnavailable)?;
        let id = directory
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(TrialError::SetupUnavailable)?
            .to_owned();
        let worktree = directory.path().join("worktree");
        let output = git_command(repository)
            .args(["worktree", "add", "--detach", "--quiet"])
            .arg(&worktree)
            .arg(commit)
            .output()
            .map_err(|_| TrialError::SetupUnavailable)?;
        if !output.status.success() {
            return Err(TrialError::SetupUnavailable);
        }
        let path = worktree.join("candidate.rs");
        if fs::read_to_string(&path).map_err(|_| TrialError::SetupUnavailable)?
            != specification.initial
            || git(&worktree, &["rev-parse", "HEAD"])? != *commit
        {
            return Err(TrialError::SetupUnavailable);
        }
        let harness = if slot.arm == shell_first {
            SyntheticHarness::ShellFirst
        } else {
            SyntheticHarness::Structured
        };
        let (candidate, policy) =
            fake(harness, specification.candidate).ok_or(TrialError::Incomplete)?;
        if policy != plan.scope.boundary.policy {
            return Err(TrialError::PolicyMismatch);
        }
        if leaks_label(&candidate) {
            return Err(TrialError::LeakedLabel);
        }
        // A fault seam may retain the original source, but never compile arbitrary input.
        if candidate != specification.candidate && candidate != specification.initial {
            return Err(TrialError::SetupUnavailable);
        }
        let edit_started = Instant::now();
        runner.edit(harness, &worktree, &candidate, started)?;
        let edit_elapsed = edit_started.elapsed();
        let source = fs::read_to_string(&path).map_err(|_| TrialError::SetupUnavailable)?;
        if source != candidate {
            return Err(TrialError::Incomplete);
        }
        let verification = runner.verify(root.path(), &source, specification.verifier, started);
        let artifact = BlindArtifact {
            id,
            fixture: fixture_id,
            source,
            baseline: *baseline,
            verification,
        };
        let elapsed = started.elapsed();
        measured(SyntheticRow {
            grade: outcome(&artifact),
            artifact,
            fixture_commit: commit.clone(),
            ordinal: slot.ordinal,
            arm: slot.arm,
            harness,
            elapsed,
            edit_elapsed,
            local_edits: 1,
            policy,
            model_tokens: None,
            model_cost_micros: None,
            model_tool_calls: None,
            peak_memory_bytes: None,
        })?;
        slots.push(directory);
    }
    Ok(())
}

fn leaks_label(source: &str) -> bool {
    let source = source.to_ascii_lowercase();
    [
        STRUCTURED,
        SHELL,
        "structured",
        "shell-first",
        "shell_first",
        "shell first",
        "arm=a",
        "arm=b",
        "arm: a",
        "arm: b",
    ]
    .iter()
    .any(|label| source.contains(label))
}

fn git_command(path: &Path) -> Command {
    let mut command = Command::new("git");
    // Git hooks can inherit object-store and repository redirects from their caller.
    for (name, _) in std::env::vars_os() {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(name);
        }
    }
    command
        .arg("-C")
        .arg(path)
        .env_remove("BASH_ENV")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", path.join("nonexistent-config"))
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .env("GIT_AUTHOR_DATE", "2020-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2020-01-01T00:00:00Z")
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.autocrlf=false",
            "-c",
            "maintenance.auto=false",
        ]);
    command
}

fn git(path: &Path, args: &[&str]) -> Result<String, TrialError> {
    let output = git_command(path)
        .args(args)
        .output()
        .map_err(|_| TrialError::SetupUnavailable)?;
    if !output.status.success() {
        return Err(TrialError::SetupUnavailable);
    }
    String::from_utf8(output.stdout)
        .map(|value| value.trim().to_owned())
        .map_err(|_| TrialError::SetupUnavailable)
}

struct Runner {
    runtime: tokio::runtime::Runtime,
    limit: Duration,
}

impl Runner {
    fn edit(
        &self,
        harness: SyntheticHarness,
        worktree: &Path,
        candidate: &str,
        started: Instant,
    ) -> Result<(), TrialError> {
        if started.elapsed() >= self.limit {
            return Err(TrialError::DeadlineExceeded);
        }
        match harness {
            SyntheticHarness::Structured => fs::write(worktree.join("candidate.rs"), candidate)
                .map_err(|_| TrialError::SetupUnavailable),
            SyntheticHarness::ShellFirst => {
                #[cfg(windows)]
                let bash = std::path::PathBuf::from(
                    std::env::var_os("ProgramFiles").ok_or(TrialError::SetupUnavailable)?,
                )
                .join("Git/bin/bash.exe");
                #[cfg(not(windows))]
                let bash = "/bin/bash";
                let mut command = Command::new(bash);
                // Keep the fixed trusted source out of the command language and startup files.
                command.current_dir(worktree).env_clear().args([
                    "--noprofile",
                    "--norc",
                    "-c",
                    r#"printf '%s' "$1" > candidate.rs"#,
                    "bash",
                    candidate,
                ]);
                #[cfg(windows)]
                command.env(
                    "SystemRoot",
                    std::env::var_os("SystemRoot").ok_or(TrialError::SetupUnavailable)?,
                );
                match self.wait(command, started) {
                    Ok(Some(status)) if status.success() => Ok(()),
                    Ok(None) => Err(TrialError::DeadlineExceeded),
                    _ => Err(TrialError::SetupUnavailable),
                }
            }
        }
    }

    fn verify(&self, root: &Path, source: &str, verifier: &str, started: Instant) -> Verification {
        let run = || -> io::Result<Verification> {
            let directory = tempfile::tempdir_in(root)?;
            fs::write(directory.path().join("candidate.rs"), source)?;
            let entry = directory.path().join("verify.rs");
            // Call both checks explicitly: a renamed or missing check must not pass by filtering to zero tests.
            let main = r#"
fn main() {
    let task_failed = std::panic::catch_unwind(task).is_err();
    let regression = std::panic::catch_unwind(existing_behavior).is_err();
    std::process::exit(match (task_failed, regression) {
        (false, false) => 0,
        (true, false) => 10,
        (false, true) => 11,
        (true, true) => 12,
    });
}
"#;
            fs::write(&entry, [verifier, main].concat())?;
            let executable = directory
                .path()
                .join(format!("verify{}", std::env::consts::EXE_SUFFIX));
            let mut compiler = Command::new("rustc");
            compiler
                .arg("--edition=2024")
                .arg(entry)
                .arg("-o")
                .arg(&executable);
            match self.wait(compiler, started)? {
                Some(status) if status.success() => {}
                Some(_) => return Ok(Verification::CompileFailed),
                None => return Ok(Verification::DeadlineExceeded),
            }
            Ok(match self.wait(Command::new(executable), started)? {
                Some(status) => match status.code() {
                    Some(0) => Verification::Passed,
                    Some(10) => Verification::AssertionFailed,
                    Some(11) => Verification::RegressionFailed,
                    Some(12) => Verification::BothFailed,
                    _ => Verification::Unavailable,
                },
                None => Verification::DeadlineExceeded,
            })
        };
        run().unwrap_or(Verification::Unavailable)
    }

    fn wait(&self, command: Command, started: Instant) -> io::Result<Option<ExitStatus>> {
        if started.elapsed() >= self.limit {
            return Ok(None);
        }
        self.runtime.block_on(async {
            let mut child = tokio::process::Command::from(command)
                // Toolchain launchers may be Bash scripts themselves.
                .env_remove("BASH_ENV")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()?;
            let remaining = self.limit.saturating_sub(started.elapsed());
            match tokio::time::timeout(remaining, child.wait()).await {
                Ok(status) => Ok((started.elapsed() < self.limit).then_some(status?)),
                Err(_) => {
                    child.kill().await?;
                    Ok(None)
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::{StrategyDecision, StrategyPreference, choose_strategy};

    fn grades(batch: &SyntheticBatch<'_>) -> Vec<BlindGrade> {
        batch
            .artifacts()
            .map(|a| BlindGrade {
                id: a.id.clone(),
                outcome: outcome(a),
            })
            .collect()
    }

    #[test]
    fn verifies_actual_fixed_tasks_before_unblinding_and_cleans_disposable_worktrees() {
        let plan = plan();
        let parent = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir_in(parent.path()).unwrap();
        let root_path = root.path().to_owned();
        let batch = run_with(&plan, BlindArm::B, root, None, |_, source| {
            Some((source.into(), POLICY))
        })
        .unwrap();
        assert!(!root_path.exists());
        let artifacts: Vec<_> = batch.artifacts().collect();
        assert_eq!(artifacts.len(), 12);
        assert_eq!(
            artifacts
                .iter()
                .map(|a| &a.id)
                .collect::<BTreeSet<_>>()
                .len(),
            12
        );
        assert!(
            artifacts
                .iter()
                .all(|a| a.baseline == Verification::AssertionFailed
                    && a.verification == Verification::Passed
                    && outcome(a) == TrialOutcome::Pass)
        );
        let mut grades = grades(&batch);
        grades.reverse();
        let result = batch.complete(grades).unwrap();
        assert_eq!(result.rows.len(), 12);
        assert_eq!(
            result.rows.iter().map(|row| row.arm).collect::<Vec<_>>(),
            [
                BlindArm::A,
                BlindArm::B,
                BlindArm::B,
                BlindArm::A,
                BlindArm::B,
                BlindArm::A,
                BlindArm::A,
                BlindArm::B,
                BlindArm::A,
                BlindArm::B,
                BlindArm::B,
                BlindArm::A
            ]
        );
        for (index, group) in result.rows.as_chunks::<4>().0.iter().enumerate() {
            assert!(
                group
                    .iter()
                    .all(|row| row.artifact.fixture == FIXTURE_IDS[index]
                        && row.fixture_commit == group[0].fixture_commit
                        && row.grade == TrialOutcome::Pass
                        && !row.edit_elapsed.is_zero()
                        && row.edit_elapsed <= row.elapsed
                        && row.local_edits == 1)
            );
            assert_eq!(
                group
                    .iter()
                    .filter(|row| row.harness == SyntheticHarness::ShellFirst)
                    .count(),
                2
            );
            assert_eq!(
                group
                    .iter()
                    .filter(|row| row.harness == SyntheticHarness::Structured)
                    .count(),
                2
            );
            println!(
                "{} {} {:?} {:?} {:?} elapsed={:?}",
                group[0].artifact.fixture,
                group[0].fixture_commit,
                group[0].artifact.baseline,
                group[0].artifact.verification,
                group[0].grade,
                group.iter().map(|row| row.elapsed).collect::<Vec<_>>()
            );
        }
        assert!(result.rows.iter().all(|row| row.peak_memory_bytes.is_none()
            && row.model_tokens.is_none()
            && row.model_cost_micros.is_none()
            && row.model_tool_calls.is_none()));
        assert_eq!(
            choose_strategy(
                StrategyPreference::ShellFirstWhenQualified,
                true,
                &plan,
                None
            ),
            StrategyDecision::StructuredEvidenceRequired
        );
    }

    #[test]
    fn ignores_bash_startup_files_and_inherited_git_redirects() {
        fn snapshot(root: &Path) -> BTreeMap<std::path::PathBuf, Vec<u8>> {
            fn collect(path: &Path, files: &mut BTreeMap<std::path::PathBuf, Vec<u8>>) {
                for entry in fs::read_dir(path).unwrap() {
                    let path = entry.unwrap().path();
                    if path.is_dir() {
                        collect(&path, files);
                    } else {
                        files.insert(path.clone(), fs::read(path).unwrap());
                    }
                }
            }
            let mut files = BTreeMap::new();
            collect(root, &mut files);
            files
        }

        let external = tempfile::tempdir().unwrap();
        git(
            external.path(),
            &["init", "-q", "-b", "main", "--template="],
        )
        .unwrap();
        fs::write(external.path().join("sentinel.txt"), "outside fixture").unwrap();
        git(external.path(), &["add", "sentinel.txt"]).unwrap();
        git(external.path(), &["commit", "-qm", "sentinel"]).unwrap();

        let startup = external.path().join("bash-startup");
        fs::write(&startup, "printf 'read' > \"$BASH_ENV.observed\"\nexit 44").unwrap();
        let before = snapshot(external.path());
        let object_directory = external.path().join(".git/objects");
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "synthetic_trials::tests::verifies_actual_fixed_tasks_before_unblinding_and_cleans_disposable_worktrees",
                "--nocapture",
            ])
            .env("BASH_ENV", &startup)
            .env("GIT_OBJECT_DIRECTORY", &object_directory)
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &object_directory)
            .env("GIT_INDEX_FILE", external.path().join(".git/index"))
            .output()
            .unwrap();
        assert!(
            before == snapshot(external.path()),
            "startup file executed or external repository changed"
        );
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("test result: ok. 1 passed;"));
    }

    #[test]
    fn invalid_model_scope_and_fixture_matrix_fail_before_dispatch() {
        let mut plan = plan();
        plan.scope.model_revision = "external-model";
        assert!(matches!(
            run(&plan, BlindArm::A, None),
            Err(TrialError::InvalidPlan)
        ));
        plan.scope.model_revision = MODEL;
        plan.scope.boundary.policy = "other-policy";
        assert!(matches!(
            run(&plan, BlindArm::A, None),
            Err(TrialError::InvalidPlan)
        ));
        plan.scope.boundary.policy = POLICY;
        plan.fixtures = &["bug-fix@1", "feature@1", "feature@1"];
        assert!(matches!(
            run(&plan, BlindArm::A, None),
            Err(TrialError::InvalidPlan)
        ));
    }

    #[test]
    fn interrupted_matrix_keeps_completed_measurements_without_revealing_assignments() {
        let plan = plan();
        let parent = tempfile::tempdir().unwrap();
        let output = parent.path().join("experiment");
        let mut remaining = 1;
        let result = run_with(
            &plan,
            BlindArm::A,
            tempfile::tempdir().unwrap(),
            Some(&output),
            |_, source| {
                if remaining == 0 {
                    return None;
                }
                remaining -= 1;
                Some((source.into(), POLICY))
            },
        );
        assert!(matches!(result, Err(TrialError::Incomplete)));
        let file = output.join("progress.json");
        let before = fs::read(&file).unwrap();
        let record: serde_json::Value = serde_json::from_slice(&before).unwrap();
        assert_eq!(record["stopped"], "Incomplete");
        let slots = record["slots"].as_array().unwrap();
        assert_eq!(slots.len(), 12);
        let measurement = &slots[0]["measurement"];
        assert_eq!(measurement["verification"], "Passed");
        assert!(measurement["elapsed_ns"].as_u64().unwrap() > 0);
        assert!(measurement.get("harness").is_none() && measurement.get("grade").is_none());
        assert!(slots[1..].iter().all(|slot| slot["measurement"].is_null()));
        assert!(matches!(
            run(&plan, BlindArm::B, Some(&output)),
            Err(TrialError::Storage)
        ));
        assert_eq!(fs::read(file).unwrap(), before);
    }

    #[test]
    fn faults_fail_closed_and_clean_the_owned_fixture_root() {
        let plan = plan();
        for (fault, expected) in [
            (0, TrialError::LeakedLabel),
            (1, TrialError::Incomplete),
            (2, TrialError::PolicyMismatch),
        ] {
            let root = tempfile::tempdir().unwrap();
            let path = root.path().to_owned();
            let result = run_with(&plan, BlindArm::A, root, None, |_, source| match fault {
                0 => Some((format!("{source}\n// {STRUCTURED}"), POLICY)),
                1 => None,
                _ => Some((source.into(), "other-policy")),
            });
            assert!(matches!(result, Err(error) if error == expected));
            assert!(!path.exists());
        }
    }

    #[test]
    fn failing_existing_behavior_is_a_regression_even_when_the_task_passes() {
        let root = tempfile::tempdir().unwrap();
        let runner = Runner {
            runtime: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap(),
            limit: Duration::from_secs(30),
        };
        let specification = fixture("bug-fix@1");
        let verify =
            |source| runner.verify(root.path(), source, specification.verifier, Instant::now());
        let baseline = verify(specification.initial);
        for (source, expected) in [
            (
                "pub fn sum(_: &[i32]) -> i32 { -3 }",
                Verification::RegressionFailed,
            ),
            (
                "pub fn sum(_: &[i32]) -> i32 { 1 }",
                Verification::BothFailed,
            ),
        ] {
            let verification = verify(source);
            assert_eq!(verification, expected);
            let artifact = BlindArtifact {
                id: "opaque".into(),
                fixture: "bug-fix@1",
                source: source.into(),
                baseline,
                verification,
            };
            assert_eq!(outcome(&artifact), TrialOutcome::Regressed);
        }
    }

    #[test]
    fn actual_unfixed_candidate_fails_without_a_regression_and_grades_cannot_be_forged() {
        let plan = plan();
        let make_batch = || {
            run_with(
                &plan,
                BlindArm::A,
                tempfile::tempdir().unwrap(),
                None,
                |_, source| {
                    Some((
                        if source == fixture("bug-fix@1").candidate {
                            fixture("bug-fix@1").initial
                        } else {
                            source
                        }
                        .into(),
                        POLICY,
                    ))
                },
            )
            .unwrap()
        };
        let batch = make_batch();
        let reviewed = grades(&batch);
        assert_eq!(
            reviewed
                .iter()
                .filter(|grade| grade.outcome == TrialOutcome::Failed)
                .count(),
            4
        );
        let report = batch.complete(reviewed).unwrap();
        assert!(
            report.rows[..4]
                .iter()
                .all(|row| row.grade == TrialOutcome::Failed)
        );

        for fault in 0..4 {
            let batch = make_batch();
            let mut reviewed = grades(&batch);
            let expected = match fault {
                0 => {
                    reviewed.pop();
                    TrialError::Incomplete
                }
                1 => {
                    reviewed[0].id = reviewed[1].id.clone();
                    TrialError::InvalidGrade
                }
                2 => {
                    reviewed[0].id = "foreign-review".into();
                    TrialError::InvalidGrade
                }
                _ => {
                    reviewed[0].outcome = if reviewed[0].outcome == TrialOutcome::Pass {
                        TrialOutcome::Regressed
                    } else {
                        TrialOutcome::Pass
                    };
                    TrialError::InvalidGrade
                }
            };
            assert!(matches!(batch.complete(reviewed), Err(error) if error == expected));
        }
    }
}
