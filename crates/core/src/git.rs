use std::path::Path;
use std::process::{Command, Output};

use serde::{Deserialize, Serialize};

const MAX_CHANGE_ROWS: usize = 100;

#[derive(Debug, PartialEq, Eq)]
pub struct Worktree {
    pub root: String,
    pub branch: Option<String>,
    pub changed: usize,
    pub changes: Vec<Change>,
    pub linked_worktrees: Vec<LinkedWorktree>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Change {
    pub path: String,
    pub previous_path: Option<String>,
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
        let output = git(path, &["rev-parse", "--show-toplevel"])
            .map_err(|_| InspectError::GitUnavailable)?;
        if !output.status.success() {
            return Err(InspectError::InvalidWorktree);
        }
        let root = std::str::from_utf8(&output.stdout)
            .map_err(|_| InspectError::UnsupportedPath)?
            .strip_suffix('\n')
            .ok_or(InspectError::UnsupportedPath)?
            .to_owned();
        let output = git(
            Path::new(&root),
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "--untracked-files=normal",
                "-z",
            ],
        )
        .map_err(|_| InspectError::StatusUnavailable)?;
        if !output.status.success() {
            return Err(InspectError::StatusUnavailable);
        }

        let mut branch = None;
        let mut changed = 0;
        let mut changes = Vec::new();
        let mut entries = output.stdout.split(|byte| *byte == 0);
        while let Some(entry) = entries.next() {
            if let Some(name) = entry.strip_prefix(b"# branch.head ") {
                if name != b"(detached)" {
                    branch = Some(String::from_utf8_lossy(name).into_owned());
                }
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
            root,
            branch,
            changed,
            changes,
        })
    }

    pub fn name(&self) -> &str {
        Path::new(&self.root)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&self.root)
    }
}

fn read_change(
    kind: u8,
    entry: &[u8],
    previous_path: Option<&[u8]>,
) -> Result<Change, InspectError> {
    if kind == b'?' {
        return Ok(Change {
            path: display_path(&entry[2..]),
            previous_path: None,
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
        path: display_path(path),
        previous_path: previous_path.map(display_path),
        index: FileStatus::read(*index),
        worktree: FileStatus::read(*worktree),
        conflicted: kind == b'u',
    })
}

fn display_path(path: &[u8]) -> String {
    let mut display = String::new();
    for character in String::from_utf8_lossy(path).chars() {
        if character.is_control()
            || matches!(character, '\\' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            display.extend(character.escape_default());
        } else {
            display.push(character);
        }
    }
    display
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
    Command::new("git")
        .args(["--no-optional-locks", "-c", "core.fsmonitor=false", "-C"])
        .arg(path)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_INDEX_FILE")
        .output()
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
        setup_git(&linked, &["mv", "note.txt", "renamed.txt"]);
        fs::write(linked.join("renamed.txt"), "unstaged edit").unwrap();
        fs::write(linked.join("draft notes.txt"), "untracked").unwrap();

        let main = Worktree::inspect(&repo).unwrap();
        let review = Worktree::inspect(&linked).unwrap();
        assert_ne!(main.root, review.root);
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
            review.changes,
            vec![
                Change {
                    path: "renamed.txt".into(),
                    previous_path: Some("note.txt".into()),
                    index: Some(FileStatus::Renamed),
                    worktree: Some(FileStatus::Modified),
                    conflicted: false,
                },
                Change {
                    path: "draft notes.txt".into(),
                    previous_path: None,
                    index: None,
                    worktree: Some(FileStatus::Untracked),
                    conflicted: false,
                },
            ]
        );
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
        assert_eq!(worktree.changes.len(), MAX_CHANGE_ROWS);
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
        assert_eq!(
            Worktree::inspect(temp.path()),
            Err(InspectError::InvalidWorktree)
        );
    }
}
