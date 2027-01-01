use std::ffi::OsStr;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde::{Deserialize, Serialize};

const MAX_CHANGE_ROWS: usize = 100;
const DIFF_PREVIEW_BYTES: usize = 32 * 1024;
const RECENT_COMMIT_LIMIT: &str = "--max-count=8";

#[derive(Debug, PartialEq, Eq)]
pub struct Worktree {
    pub root: String,
    pub branch: Option<String>,
    pub changed: usize,
    pub evidence: WorktreeEvidence,
    pub common_directory: Option<String>,
    pub linked_worktrees: Vec<LinkedWorktree>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct WorktreeEvidence {
    pub changes: Vec<Change>,
    pub recent_commits: Option<Vec<CommitSummary>>,
    pub upstream: Option<Upstream>,
    pub checkout: Option<CheckoutIdentity>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DiffPreview {
    Ready { text: String, truncated: bool },
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CheckoutIdentity {
    pub commit: crate::integration::GitId,
    pub tree: crate::integration::GitId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Upstream {
    pub name: String,
    pub divergence: Option<Divergence>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Divergence {
    pub ahead: usize,
    pub behind: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CommitSummary {
    pub id: String,
    #[serde(skip)]
    pub(crate) oid: String,
    pub committed_at: String,
    pub subject: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Change {
    pub path: String,
    pub previous_path: Option<String>,
    #[serde(skip)]
    raw_path: Vec<u8>,
    #[serde(skip)]
    raw_previous_path: Option<Vec<u8>>,
    pub index: Option<FileStatus>,
    pub worktree: Option<FileStatus>,
    pub conflicted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Untracked,
}

impl FileStatus {
    fn read(code: u8) -> Option<Self> {
        Some(match code {
            b'A' => Self::Added,
            b'M' => Self::Modified,
            b'D' => Self::Deleted,
            b'R' => Self::Renamed,
            b'C' => Self::Copied,
            b'T' => Self::TypeChanged,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct LinkedWorktree {
    pub root: String,
    pub branch: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum InspectError {
    GitUnavailable,
    InvalidWorktree,
    UnsupportedPath,
    StatusUnavailable,
}

impl Worktree {
    pub fn inspect(path: &Path) -> Result<Self, InspectError> {
        let root = worktree_root(path)?;
        let output = git(
            Path::new(&root),
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "--ahead-behind",
                "--untracked-files=normal",
                "-z",
            ],
        )
        .map_err(|_| InspectError::StatusUnavailable)?;
        if !output.status.success() {
            return Err(InspectError::StatusUnavailable);
        }

        let mut branch = None;
        let mut head = None;
        let mut upstream = None;
        let mut divergence = None;
        let mut changed = 0;
        let mut changes = Vec::new();
        let mut entries = output.stdout.split(|byte| *byte == 0);
        while let Some(entry) = entries.next() {
            if let Some(name) = entry.strip_prefix(b"# branch.head ") {
                if name != b"(detached)" {
                    branch = Some(String::from_utf8_lossy(name).into_owned());
                }
            } else if let Some(oid) = entry.strip_prefix(b"# branch.oid ") {
                head = std::str::from_utf8(oid).ok();
            } else if let Some(name) = entry.strip_prefix(b"# branch.upstream ") {
                upstream = Some(display_text(name));
            } else if let Some(counts) = entry.strip_prefix(b"# branch.ab ") {
                divergence = read_divergence(counts);
            } else if let [kind @ (b'1' | b'2' | b'u' | b'?'), b' ', ..] = entry {
                changed += 1;
                let previous_path = if *kind == b'2' { entries.next() } else { None };
                if changes.len() < MAX_CHANGE_ROWS {
                    changes.push(read_change(*kind, entry, previous_path)?);
                }
            }
        }
        Ok(Self {
            linked_worktrees: linked_worktrees(&root),
            common_directory: common_directory(&root),
            evidence: WorktreeEvidence {
                changes,
                // Keep history tied to the HEAD that produced the status snapshot.
                recent_commits: head.and_then(|oid| recent_commits(Path::new(&root), oid)),
                upstream: upstream.map(|name| Upstream { name, divergence }),
                checkout: head
                    .and_then(|oid| crate::integration::GitId::try_from(oid.to_owned()).ok())
                    .and_then(|commit| {
                        let (tree, _) = commit_identity(Path::new(&root), &commit)?;
                        Some(CheckoutIdentity { commit, tree })
                    }),
            },
            root,
            branch,
            changed,
        })
    }

    pub fn name(&self) -> &str {
        Path::new(&self.root)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&self.root)
    }
}

fn worktree_root(path: &Path) -> Result<String, InspectError> {
    let output =
        git(path, &["rev-parse", "--show-toplevel"]).map_err(|_| InspectError::GitUnavailable)?;
    if !output.status.success() {
        return Err(InspectError::InvalidWorktree);
    }
    Ok(std::str::from_utf8(&output.stdout)
        .map_err(|_| InspectError::UnsupportedPath)?
        .strip_suffix('\n')
        .ok_or(InspectError::UnsupportedPath)?
        .to_owned())
}

fn common_directory(root: &str) -> Option<String> {
    let output = git(
        Path::new(root),
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .ok()?;
    if !output.status.success() {
        return None;
    }

    let directory = std::str::from_utf8(&output.stdout)
        .ok()?
        .strip_suffix('\n')?;
    Path::new(directory)
        .canonicalize()
        .ok()?
        .into_os_string()
        .into_string()
        .ok()
}

pub fn staged_diff(root: &str) -> DiffPreview {
    read_diff(root, "diff", &["--cached", "--"], &[])
}

pub fn staged_path_diff(root: &str, change: &Change) -> DiffPreview {
    let Some(path) = git_path(&change.raw_path) else {
        return DiffPreview::Unavailable;
    };
    let mut paths = vec![path];
    if matches!(change.index, Some(FileStatus::Renamed | FileStatus::Copied))
        && let Some(previous) = &change.raw_previous_path
    {
        let Some(previous) = git_path(previous) else {
            return DiffPreview::Unavailable;
        };
        paths.push(previous);
    }
    read_diff(root, "diff", &["--cached", "--"], &paths)
}

#[cfg(unix)]
fn git_path(bytes: &[u8]) -> Option<&OsStr> {
    use std::os::unix::ffi::OsStrExt;

    Some(OsStr::from_bytes(bytes))
}

#[cfg(not(unix))]
fn git_path(bytes: &[u8]) -> Option<&OsStr> {
    std::str::from_utf8(bytes).ok().map(OsStr::new)
}

pub fn commit_diff(root: &str, oid: &str) -> DiffPreview {
    if !matches!(oid.len(), 40 | 64) || !oid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return DiffPreview::Unavailable;
    }
    read_diff(
        root,
        "show",
        &[
            "--format=",
            "--no-notes",
            "--no-show-signature",
            "--root",
            "--diff-merges=first-parent",
            oid,
            "--",
        ],
        &[],
    )
}

fn read_diff(root: &str, command: &str, args: &[&str], paths: &[&OsStr]) -> DiffPreview {
    let path = Path::new(root);
    if worktree_root(path).as_deref() != Ok(root) {
        return DiffPreview::Unavailable;
    }
    bounded_diff(path, command, args, paths).unwrap_or(DiffPreview::Unavailable)
}

fn bounded_diff(
    path: &Path,
    command: &str,
    args: &[&str],
    paths: &[&OsStr],
) -> std::io::Result<DiffPreview> {
    let mut child = git_command(path, &["--literal-pathspecs", command])
        .env_remove("GIT_GLOB_PATHSPECS")
        .env_remove("GIT_NOGLOB_PATHSPECS")
        .env_remove("GIT_ICASE_PATHSPECS")
        .args([
            "--patch",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-relative",
            "--submodule=short",
            "--ignore-submodules=none",
        ])
        .args(args)
        .args(paths)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut output = Vec::new();
    let read = child
        .stdout
        .take()
        .expect("piped Git stdout")
        .take((DIFF_PREVIEW_BYTES + 1) as u64)
        .read_to_end(&mut output);
    let truncated = output.len() > DIFF_PREVIEW_BYTES;
    if truncated || read.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    read?;
    if !truncated && !status.success() {
        return Ok(DiffPreview::Unavailable);
    }
    output.truncate(DIFF_PREVIEW_BYTES);
    let mut text = String::new();
    for character in String::from_utf8_lossy(&output).chars() {
        if matches!(character, '\n' | '\t') || !needs_display_escape(character) {
            text.push(character);
        } else {
            text.extend(character.escape_default());
        }
    }
    Ok(DiffPreview::Ready { text, truncated })
}

fn read_divergence(counts: &[u8]) -> Option<Divergence> {
    let (ahead, behind) = std::str::from_utf8(counts).ok()?.split_once(' ')?;
    Some(Divergence {
        ahead: ahead.strip_prefix('+')?.parse().ok()?,
        behind: behind.strip_prefix('-')?.parse().ok()?,
    })
}

fn recent_commits(root: &Path, head: &str) -> Option<Vec<CommitSummary>> {
    if head == "(initial)" {
        return Some(Vec::new());
    }
    if head.is_empty() || !head.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let output = git(
        root,
        &[
            "log",
            "--no-show-signature",
            "--no-notes",
            "--no-decorate",
            "--no-color",
            "--encoding=UTF-8",
            "--abbrev=12",
            RECENT_COMMIT_LIMIT,
            "-z",
            "--format=%h%x00%H%x00%cI%x00%s",
            head,
            "--",
        ],
    )
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let mut fields = output.stdout.strip_suffix(&[0])?.split(|byte| *byte == 0);
    let mut commits = Vec::new();
    while let Some(id) = fields.next() {
        commits.push(CommitSummary {
            id: std::str::from_utf8(id).ok()?.to_owned(),
            oid: std::str::from_utf8(fields.next()?).ok()?.to_owned(),
            committed_at: std::str::from_utf8(fields.next()?).ok()?.to_owned(),
            subject: display_text(fields.next()?),
        });
    }
    Some(commits)
}

fn read_change(
    kind: u8,
    entry: &[u8],
    previous_path: Option<&[u8]>,
) -> Result<Change, InspectError> {
    if kind == b'?' {
        return Ok(Change {
            path: display_text(&entry[2..]),
            previous_path: None,
            raw_path: entry[2..].to_vec(),
            raw_previous_path: None,
            index: None,
            worktree: Some(FileStatus::Untracked),
            conflicted: false,
        });
    }
    // Paths follow the fixed porcelain v2 fields and can themselves contain spaces.
    let fields = match kind {
        b'1' => 9,
        b'2' => 10,
        _ => 11,
    };
    let mut parts = entry.splitn(fields, |byte| *byte == b' ');
    let [index, worktree] = parts.nth(1).ok_or(InspectError::StatusUnavailable)? else {
        return Err(InspectError::StatusUnavailable);
    };
    let path = parts
        .nth(fields - 3)
        .ok_or(InspectError::StatusUnavailable)?;
    Ok(Change {
        path: display_text(path),
        previous_path: previous_path.map(display_text),
        raw_path: path.to_vec(),
        raw_previous_path: previous_path.map(<[u8]>::to_vec),
        index: FileStatus::read(*index),
        worktree: FileStatus::read(*worktree),
        conflicted: kind == b'u',
    })
}

fn display_text(bytes: &[u8]) -> String {
    let mut display = String::new();
    for character in String::from_utf8_lossy(bytes).chars() {
        if character == '\\' || needs_display_escape(character) {
            display.extend(character.escape_default());
        } else {
            display.push(character);
        }
    }
    display
}

fn needs_display_escape(character: char) -> bool {
    character.is_control() || matches!(character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn linked_worktrees(root: &str) -> Vec<LinkedWorktree> {
    let Ok(output) = git(Path::new(root), &["worktree", "list", "--porcelain", "-z"]) else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }

    let mut links = Vec::new();
    let mut current: Option<LinkedWorktree> = None;
    for field in output.stdout.split(|byte| *byte == 0) {
        if field.is_empty() {
            if let Some(link) = current.take() {
                links.push(link);
            }
        } else if let Some(path) = field.strip_prefix(b"worktree ") {
            current = std::str::from_utf8(path)
                .ok()
                .filter(|path| *path != root && Path::new(path).is_dir())
                .map(|path| LinkedWorktree {
                    root: path.to_owned(),
                    branch: None,
                });
        } else if field == b"bare" || field == b"prunable" || field.starts_with(b"prunable ") {
            current = None;
        } else if let (Some(link), Some(branch)) =
            (&mut current, field.strip_prefix(b"branch refs/heads/"))
        {
            link.branch = Some(String::from_utf8_lossy(branch).into_owned());
        }
    }
    links
}

fn git(path: &Path, args: &[&str]) -> std::io::Result<Output> {
    git_command(path, args).output()
}

pub(crate) fn git_command(path: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        .args(["--no-optional-locks", "-c", "core.fsmonitor=false", "-C"])
        .arg(path)
        .args(args)
        .env("GIT_NO_LAZY_FETCH", "1");
    for name in [
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_CONFIG",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
        "GIT_OBJECT_DIRECTORY",
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_IMPLICIT_WORK_TREE",
        "GIT_GRAFT_FILE",
        "GIT_INDEX_FILE",
        "GIT_NO_REPLACE_OBJECTS",
        "GIT_REPLACE_REF_BASE",
        "GIT_PREFIX",
        "GIT_SHALLOW_FILE",
        "GIT_COMMON_DIR",
    ] {
        command.env_remove(name);
    }
    command
}

pub(crate) fn commit_identity(
    path: &Path,
    commit: &crate::integration::GitId,
) -> Option<(crate::integration::GitId, Vec<crate::integration::GitId>)> {
    use crate::integration::GitId;
    // Grafts can rewrite the displayed parents without changing a commit ID.
    let empty = tempfile::tempdir().ok()?;
    let output = git_command(
        path,
        &[
            "show",
            "-s",
            "--no-notes",
            "--no-show-signature",
            "--format=%H %T %P",
            commit.as_str(),
            "--",
        ],
    )
    .env("GIT_NO_REPLACE_OBJECTS", "1")
    .env("GIT_GRAFT_FILE", empty.path().join("grafts"))
    .output()
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let mut fields = std::str::from_utf8(&output.stdout).ok()?.split_whitespace();
    let resolved = GitId::try_from(fields.next()?.to_owned()).ok()?;
    if &resolved != commit {
        return None;
    }
    let tree = GitId::try_from(fields.next()?.to_owned()).ok()?;
    let parents = fields
        .map(|field| GitId::try_from(field.to_owned()))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    Some((tree, parents))
}

pub(crate) fn is_ancestor(
    path: &Path,
    base: &crate::integration::GitId,
    head: &crate::integration::GitId,
) -> bool {
    let Ok(empty) = tempfile::tempdir() else {
        return false;
    };
    git_command(
        path,
        &["merge-base", "--is-ancestor", base.as_str(), head.as_str()],
    )
    .env("GIT_NO_REPLACE_OBJECTS", "1")
    .env("GIT_GRAFT_FILE", empty.path().join("grafts"))
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .status()
    .is_ok_and(|status| status.success())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn setup_git(path: &Path, args: &[&str]) {
        let output = git(path, args).unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn inspects_a_linked_worktree_with_its_own_branch_and_changes() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("sample");
        let linked = temp.path().join("sample-linked");
        fs::create_dir(&repo).unwrap();
        setup_git(&repo, &["init", "-q", "-b", "main"]);
        fs::write(repo.join("note.txt"), "sample").unwrap();
        setup_git(&repo, &["add", "note.txt"]);
        setup_git(
            &repo,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qm",
                "Fixture",
            ],
        );
        setup_git(
            &repo,
            &["worktree", "add", "-qb", "review", linked.to_str().unwrap()],
        );
        let reviewed_at = "2026-12-01T13:22:33+09:00";
        let commit = git_command(
            &linked,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "--no-gpg-sign",
                "--allow-empty",
                "-qm",
                "검토 준비",
            ],
        )
        .env("GIT_COMMITTER_DATE", reviewed_at)
        .output()
        .unwrap();
        assert!(commit.status.success());
        setup_git(&linked, &["mv", "note.txt", "renamed.txt"]);
        fs::write(linked.join("renamed.txt"), "unstaged edit").unwrap();
        fs::write(linked.join("draft notes.txt"), "untracked").unwrap();

        let main = Worktree::inspect(&repo).unwrap();
        let review = Worktree::inspect(&linked).unwrap();
        let root_history = main.evidence.recent_commits.as_ref().unwrap();
        let linked_history = review.evidence.recent_commits.as_ref().unwrap();
        assert_eq!(root_history.len(), 1);
        assert_eq!(linked_history.len(), 2);
        assert_eq!(linked_history[0].subject, "검토 준비");
        assert_eq!(linked_history[0].id.len(), 12);
        assert_eq!(linked_history[0].committed_at, reviewed_at);
        assert_eq!(linked_history[1], root_history[0]);
        setup_git(&repo, &["switch", "--detach", "-q"]);
        let detached = Worktree::inspect(&repo).unwrap();
        assert_eq!(detached.branch, None);
        assert_eq!(
            detached.evidence.recent_commits.as_ref(),
            Some(root_history)
        );
        assert_ne!(main.root, review.root);
        assert!(main.common_directory.is_some());
        assert_eq!(main.common_directory, review.common_directory);
        assert_eq!(
            main.linked_worktrees,
            vec![LinkedWorktree {
                root: review.root.clone(),
                branch: Some("review".into()),
            }]
        );
        assert_eq!(
            review.linked_worktrees,
            vec![LinkedWorktree {
                root: main.root,
                branch: Some("main".into()),
            }]
        );
        fs::remove_dir_all(linked).unwrap();
        assert!(
            Worktree::inspect(&repo)
                .unwrap()
                .linked_worktrees
                .is_empty()
        );
        assert_eq!((main.branch.as_deref(), main.changed), (Some("main"), 0));
        assert_eq!(
            (review.branch.as_deref(), review.changed),
            (Some("review"), 2)
        );
        assert_eq!(
            review.evidence.changes,
            vec![
                Change {
                    path: "renamed.txt".into(),
                    previous_path: Some("note.txt".into()),
                    raw_path: b"renamed.txt".to_vec(),
                    raw_previous_path: Some(b"note.txt".to_vec()),
                    index: Some(FileStatus::Renamed),
                    worktree: Some(FileStatus::Modified),
                    conflicted: false,
                },
                Change {
                    path: "draft notes.txt".into(),
                    previous_path: None,
                    raw_path: b"draft notes.txt".to_vec(),
                    raw_previous_path: None,
                    index: None,
                    worktree: Some(FileStatus::Untracked),
                    conflicted: false,
                },
            ]
        );
    }

    #[test]
    fn checkout_evidence_ignores_external_git_object_storage() {
        use crate::integration::GitId;

        if let Some(root) = std::env::var_os("AGENTDESK_TEST_SELECTED_REPOSITORY") {
            let root = Path::new(&root);
            let foreign =
                GitId::try_from(std::env::var("AGENTDESK_TEST_FOREIGN_COMMIT").unwrap()).unwrap();
            let local =
                GitId::try_from(std::env::var("AGENTDESK_TEST_LOCAL_COMMIT").unwrap()).unwrap();
            assert!(commit_identity(root, &foreign).is_none());
            assert!(commit_identity(root, &local).is_some());
            fs::write(root.join("verified"), []).unwrap();
            return;
        }

        let selected = tempfile::tempdir().unwrap();
        let external = tempfile::tempdir().unwrap();
        for (repo, content) in [(&selected, "selected"), (&external, "external")] {
            setup_git(repo.path(), &["init", "-q", "-b", "main", "--template="]);
            fs::write(repo.path().join("fixture.txt"), content).unwrap();
            setup_git(repo.path(), &["add", "fixture.txt"]);
            setup_git(
                repo.path(),
                &[
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "commit",
                    "--no-gpg-sign",
                    "-qm",
                    "fixture",
                ],
            );
        }
        let head = |repo: &tempfile::TempDir| {
            String::from_utf8(git(repo.path(), &["rev-parse", "HEAD"]).unwrap().stdout)
                .unwrap()
                .trim()
                .to_owned()
        };
        let local = head(&selected);
        let foreign = head(&external);
        assert_ne!(local, foreign);
        assert!(
            commit_identity(selected.path(), &GitId::try_from(local.clone()).unwrap()).is_some()
        );
        assert!(
            commit_identity(selected.path(), &GitId::try_from(foreign.clone()).unwrap()).is_none()
        );

        let objects = external.path().join(".git/objects");
        for name in ["GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES"] {
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "git::tests::checkout_evidence_ignores_external_git_object_storage",
                    "--nocapture",
                ])
                .env("AGENTDESK_TEST_SELECTED_REPOSITORY", selected.path())
                .env("AGENTDESK_TEST_LOCAL_COMMIT", &local)
                .env("AGENTDESK_TEST_FOREIGN_COMMIT", &foreign)
                .env(name, &objects)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{name}: {}",
                String::from_utf8_lossy(&output.stdout)
            );
            fs::remove_file(selected.path().join("verified")).unwrap();
        }
    }

    #[test]
    fn distinguishes_conflicts_and_escapes_control_characters() {
        let change = read_change(
            b'u',
            b"u UU N... 100644 100644 100644 100644 a b c a\nb.txt",
            None,
        )
        .unwrap();
        assert!(change.conflicted);
        assert_eq!(change.path, r"a\nb.txt");
    }

    #[test]
    fn keeps_the_full_count_when_change_details_are_capped() {
        let repo = tempfile::tempdir().unwrap();
        setup_git(repo.path(), &["init", "-q", "-b", "main"]);
        for index in 0..=MAX_CHANGE_ROWS {
            fs::write(repo.path().join(format!("sample-{index}.txt")), "").unwrap();
        }
        let worktree = Worktree::inspect(repo.path()).unwrap();
        assert_eq!(worktree.changed, MAX_CHANGE_ROWS + 1);
        assert_eq!(worktree.evidence.changes.len(), MAX_CHANGE_ROWS);
    }

    #[test]
    fn stages_the_preview_from_git_objects_and_caps_output() {
        let repo = tempfile::tempdir().unwrap();
        let path = repo.path();
        setup_git(path, &["init", "-q", "-b", "main"]);
        let root = worktree_root(path).unwrap();
        assert_eq!(
            staged_diff(&root),
            DiffPreview::Ready {
                text: String::new(),
                truncated: false,
            },
        );

        fs::write(path.join(".gitattributes"), "notes.txt diff=fixture\n").unwrap();
        setup_git(
            path,
            &[
                "config",
                "diff.fixture.textconv",
                "agentdesk-missing-fixture-command",
            ],
        );
        setup_git(
            path,
            &[
                "config",
                "diff.external",
                "agentdesk-missing-fixture-command",
            ],
        );
        let notes = path.join("notes.txt");
        fs::write(&notes, "staged text \u{202e}\tfixture\n").unwrap();
        setup_git(path, &["add", "notes.txt"]);
        fs::write(&notes, "unstaged text").unwrap();
        fs::write(path.join("untracked.txt"), "untracked text").unwrap();

        let DiffPreview::Ready { text, truncated } = staged_diff(&root) else {
            panic!("staged preview unavailable");
        };
        assert!(!truncated);
        assert!(text.contains("+staged text \\u{202e}\tfixture\n"));
        assert!(!text.contains("unstaged text"));
        assert!(!text.contains("untracked.txt"));

        fs::write(&notes, "document line\n".repeat(DIFF_PREVIEW_BYTES)).unwrap();
        setup_git(path, &["add", "notes.txt"]);
        let DiffPreview::Ready { text, truncated } = staged_diff(&root) else {
            panic!("bounded preview unavailable");
        };
        assert!(truncated);
        assert_eq!(text.len(), DIFF_PREVIEW_BYTES);
    }

    #[test]
    fn previews_literal_paths_and_both_sides_of_a_staged_rename() {
        let repo = tempfile::tempdir().unwrap();
        let path = repo.path();
        setup_git(path, &["init", "-q", "-b", "main"]);
        fs::write(path.join("previous.txt"), "fictional rename source\n").unwrap();
        setup_git(path, &["add", "previous.txt"]);
        setup_git(
            path,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qm",
                "Fixture",
            ],
        );
        setup_git(path, &["mv", "previous.txt", "current.txt"]);
        fs::write(path.join("[draft].txt"), "literal staged text\n").unwrap();
        fs::write(path.join("d.txt"), "different staged text\n").unwrap();
        setup_git(
            path,
            &["--literal-pathspecs", "add", "--", "[draft].txt", "d.txt"],
        );
        let worktree = Worktree::inspect(path).unwrap();
        let changes = &worktree.evidence.changes;

        let literal = changes
            .iter()
            .find(|change| change.path == "[draft].txt")
            .unwrap();
        let DiffPreview::Ready { text, truncated } = staged_path_diff(&worktree.root, literal)
        else {
            panic!("literal path preview unavailable");
        };
        assert!(text.contains("+literal staged text"));
        assert!(!text.contains("different staged text"));
        assert!(!truncated);

        let rename = changes
            .iter()
            .find(|change| change.path == "current.txt")
            .unwrap();
        let DiffPreview::Ready { text, truncated } = staged_path_diff(&worktree.root, rename)
        else {
            panic!("rename preview unavailable");
        };
        assert!(text.contains("rename from previous.txt"));
        assert!(text.contains("rename to current.txt"));
        assert!(!text.contains("literal staged text"));
        assert!(!truncated);
    }

    #[cfg(unix)]
    #[test]
    fn previews_paths_that_cannot_be_decoded_as_utf8() {
        use std::io::Write;

        let repo = tempfile::tempdir().unwrap();
        let path = repo.path();
        setup_git(path, &["init", "-q", "-b", "main"]);
        let mut blob = git_command(path, &["hash-object", "-w", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        blob.stdin
            .take()
            .unwrap()
            .write_all(b"raw path contents\n")
            .unwrap();
        let blob = blob.wait_with_output().unwrap();
        assert!(blob.status.success());
        let oid = std::str::from_utf8(&blob.stdout).unwrap().trim();
        let mut index = git_command(path, &["update-index", "-z", "--index-info"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = index.stdin.take().unwrap();
        write!(stdin, "100644 {oid}\t").unwrap();
        stdin.write_all(b"fixture-\xff.txt\0").unwrap();
        drop(stdin);
        assert!(index.wait().unwrap().success());
        let worktree = Worktree::inspect(path).unwrap();
        let DiffPreview::Ready { text, truncated } =
            staged_path_diff(&worktree.root, &worktree.evidence.changes[0])
        else {
            panic!("raw path preview unavailable");
        };
        assert!(text.contains("+raw path contents"));
        assert!(!truncated);
    }

    #[test]
    fn previews_initial_and_merge_commits_using_the_first_parent() {
        let repo = tempfile::tempdir().unwrap();
        let path = repo.path();
        setup_git(path, &["init", "-q", "-b", "main"]);
        setup_git(path, &["config", "user.name", "Fixture"]);
        setup_git(path, &["config", "user.email", "fixture@example.invalid"]);
        setup_git(path, &["config", "commit.gpgsign", "false"]);
        fs::write(path.join("guide.txt"), "initial guide\n").unwrap();
        setup_git(path, &["add", "."]);
        setup_git(path, &["commit", "-qm", "Guide"]);
        let worktree = Worktree::inspect(path).unwrap();
        let commits = worktree.evidence.recent_commits.as_ref().unwrap();
        let DiffPreview::Ready { text, truncated } = commit_diff(&worktree.root, &commits[0].oid)
        else {
            panic!("initial commit preview unavailable");
        };
        assert!(text.contains("+initial guide"));
        assert!(!truncated);
        assert_eq!(
            commit_diff(&worktree.root, "HEAD"),
            DiffPreview::Unavailable
        );

        setup_git(path, &["switch", "-qc", "review"]);
        fs::write(path.join("review.txt"), "side branch addition\n").unwrap();
        setup_git(path, &["add", "."]);
        setup_git(path, &["commit", "-qm", "Review"]);
        setup_git(path, &["switch", "-q", "main"]);
        fs::write(path.join("main.txt"), "first parent addition\n").unwrap();
        setup_git(path, &["add", "."]);
        setup_git(path, &["commit", "-qm", "Main"]);
        setup_git(
            path,
            &["merge", "-q", "--no-ff", "-m", "Merge review", "review"],
        );

        let worktree = Worktree::inspect(path).unwrap();
        let commits = worktree.evidence.recent_commits.as_ref().unwrap();
        let DiffPreview::Ready { text, truncated } = commit_diff(&worktree.root, &commits[0].oid)
        else {
            panic!("merge commit preview unavailable");
        };
        assert!(text.contains("+side branch addition"));
        assert!(!text.contains("first parent addition"));
        assert!(!truncated);
    }

    #[test]
    fn reports_local_divergence_and_an_unavailable_upstream_ref() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        setup_git(root, &["init", "-q", "-b", "main"]);
        let commit = |subject| {
            setup_git(
                root,
                &[
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "commit",
                    "--no-gpg-sign",
                    "--allow-empty",
                    "-qm",
                    subject,
                ],
            );
        };
        commit("Initial fixture");
        setup_git(root, &["branch", "tracking"]);
        commit("Main branch update");
        setup_git(root, &["switch", "-q", "tracking"]);
        commit("Upstream update");
        setup_git(root, &["switch", "-q", "main"]);
        setup_git(root, &["branch", "--set-upstream-to=tracking", "main"]);
        setup_git(root, &["config", "status.aheadBehind", "false"]);

        let worktree = Worktree::inspect(root).unwrap();
        assert_eq!(
            worktree.evidence.upstream,
            Some(Upstream {
                name: "tracking".into(),
                divergence: Some(Divergence {
                    ahead: 1,
                    behind: 1
                }),
            })
        );
        setup_git(root, &["branch", "-D", "tracking"]);
        let worktree = Worktree::inspect(root).unwrap();
        assert_eq!(
            worktree.evidence.upstream,
            Some(Upstream {
                name: "tracking".into(),
                divergence: None,
            })
        );
    }

    #[test]
    fn recent_history_is_limited_to_the_latest_eight_commits() {
        let repo = tempfile::tempdir().unwrap();
        setup_git(repo.path(), &["init", "-q", "-b", "main"]);
        for index in 1..=9 {
            setup_git(
                repo.path(),
                &[
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "commit",
                    "--no-gpg-sign",
                    "--allow-empty",
                    "-qm",
                    &format!("Commit {index}"),
                ],
            );
        }
        let commits = Worktree::inspect(repo.path())
            .unwrap()
            .evidence
            .recent_commits
            .unwrap();
        assert_eq!(commits.len(), 8);
        assert_eq!(commits.first().unwrap().subject, "Commit 9");
        assert_eq!(commits.last().unwrap().subject, "Commit 2");
    }

    #[test]
    fn opens_an_unborn_branch_from_a_subdirectory_and_rejects_non_repositories() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("sample");
        let subdir = repo.join("notes");
        fs::create_dir_all(&subdir).unwrap();
        setup_git(&repo, &["init", "-q", "-b", "first"]);
        let worktree = Worktree::inspect(&subdir).unwrap();
        assert_eq!(
            Path::new(&worktree.root).canonicalize().unwrap(),
            repo.canonicalize().unwrap()
        );
        assert_eq!(worktree.branch.as_deref(), Some("first"));
        assert_eq!(worktree.evidence.recent_commits, Some(Vec::new()));
        assert_eq!(
            Worktree::inspect(temp.path()),
            Err(InspectError::InvalidWorktree)
        );
    }
}
