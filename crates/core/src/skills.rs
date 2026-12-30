#[cfg(unix)]
use cap_fs_ext::OpenOptionsSyncExt;
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, File, OpenOptions};
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Component, Path, PathBuf};

const MAX_SOURCE_ENTRIES: usize = 128;
const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 32 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillSource {
    Shared,
    ClaudeProject,
}

impl SkillSource {
    fn directory(self) -> &'static str {
        match self {
            Self::Shared => ".agents",
            Self::ClaudeProject => ".claude",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceState {
    Absent,
    Ready,
    Partial,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SourceScan {
    pub source: SkillSource,
    pub state: SourceState,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct SkillMetadata {
    pub name: String,
    pub description: String,
    pub compatibility: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillProblem {
    MissingFile,
    Unavailable,
    InvalidMetadata,
    TooLarge,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SkillEvidence {
    Valid { metadata: SkillMetadata },
    Invalid { problem: SkillProblem },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SkillEntry {
    pub source: SkillSource,
    pub directory: String,
    #[serde(flatten)]
    pub evidence: SkillEvidence,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SkillBody {
    Ready { text: String, truncated: bool },
    Changed,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SkillPreview {
    pub row: usize,
    pub body: SkillBody,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SkillInventory {
    pub root: String,
    pub sources: Vec<SourceScan>,
    pub entries: Vec<SkillEntry>,
    pub preview: Option<SkillPreview>,
}

fn open_root(root: &Path) -> io::Result<Dir> {
    if !root.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // Anchor each path component separately, including ancestors of the worktree.
    let mut volume = PathBuf::new();
    let mut current: Option<Dir> = None;
    for component in root.components() {
        match component {
            Component::Prefix(_) | Component::RootDir if current.is_none() => {
                volume.push(component.as_os_str());
            }
            Component::Normal(name) => {
                let parent = match current.take() {
                    Some(parent) => parent,
                    None => Dir::open_ambient_dir(&volume, ambient_authority())?,
                };
                current = Some(parent.open_dir_nofollow(name)?);
            }
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        }
    }
    match current {
        Some(dir) => Ok(dir),
        None => Dir::open_ambient_dir(volume, ambient_authority()),
    }
}

fn source_dir(root: &Dir, source: SkillSource) -> io::Result<Dir> {
    if !root.symlink_metadata(source.directory())?.is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let provider = root.open_dir_nofollow(source.directory())?;
    if !provider.symlink_metadata("skills")?.is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    provider.open_dir_nofollow("skills")
}

fn valid_name(name: &str, directory: &str) -> bool {
    name == directory
        && !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn open_skill(source: &Dir, directory: &str) -> Result<BufReader<File>, SkillProblem> {
    let directory = source
        .open_dir_nofollow(directory)
        .map_err(|_| SkillProblem::Unavailable)?;
    let metadata = directory.symlink_metadata("SKILL.md").map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            SkillProblem::MissingFile
        } else {
            SkillProblem::Unavailable
        }
    })?;
    if !metadata.is_file() {
        return Err(SkillProblem::Unavailable);
    }
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    #[cfg(unix)]
    options.nonblock(true);
    let file = directory
        .open_with("SKILL.md", &options)
        .map_err(|_| SkillProblem::Unavailable)?;
    if !file
        .metadata()
        .map_err(|_| SkillProblem::Unavailable)?
        .is_file()
    {
        return Err(SkillProblem::Unavailable);
    }
    Ok(BufReader::new(file))
}

fn delimiter(line: &[u8]) -> bool {
    matches!(line, b"---\n" | b"---\r\n" | b"---")
}

fn read_metadata(
    reader: &mut BufReader<File>,
    directory: &str,
) -> Result<SkillMetadata, SkillProblem> {
    // Bound even a single unterminated line; the reader remains at the instruction body.
    let mut bounded = reader.take((MAX_HEADER_BYTES + 1) as u64);
    let mut line = Vec::new();
    bounded
        .read_until(b'\n', &mut line)
        .map_err(|_| SkillProblem::Unavailable)?;
    if !delimiter(&line) {
        return Err(if bounded.limit() == 0 {
            SkillProblem::TooLarge
        } else {
            SkillProblem::InvalidMetadata
        });
    }
    let mut header = Vec::new();
    loop {
        line.clear();
        let bytes = bounded
            .read_until(b'\n', &mut line)
            .map_err(|_| SkillProblem::Unavailable)?;
        if bounded.limit() == 0 {
            return Err(SkillProblem::TooLarge);
        }
        if bytes == 0 {
            return Err(SkillProblem::InvalidMetadata);
        }
        if delimiter(&line) {
            break;
        }
        header.extend_from_slice(&line);
    }
    let yaml = std::str::from_utf8(&header).map_err(|_| SkillProblem::InvalidMetadata)?;
    let options = serde_saphyr::options! {
        budget: serde_saphyr::budget! {
            max_documents: 1,
            max_depth: 16,
            max_events: 2048,
            max_nodes: 1024,
            max_aliases: 0,
            max_anchors: 0,
            max_total_scalar_bytes: MAX_HEADER_BYTES,
        },
    };
    let metadata: SkillMetadata = serde_saphyr::from_str_with_options(yaml, options)
        .map_err(|_| SkillProblem::InvalidMetadata)?;
    if !valid_name(&metadata.name, directory)
        || metadata.description.trim().is_empty()
        || metadata.description.chars().count() > 1024
        || metadata
            .compatibility
            .as_ref()
            .is_some_and(|value| value.chars().count() > 500)
    {
        return Err(SkillProblem::InvalidMetadata);
    }
    Ok(metadata)
}

fn scan_source(root: &Dir, source: SkillSource, entries: &mut Vec<SkillEntry>) -> SourceState {
    let dir = match source_dir(root, source) {
        Ok(dir) => dir,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return SourceState::Absent,
        Err(_) => return SourceState::Unavailable,
    };
    let Ok(iter) = dir.entries() else {
        return SourceState::Unavailable;
    };
    let mut partial = false;
    let mut names = Vec::new();
    for (index, item) in iter.take(MAX_SOURCE_ENTRIES + 1).enumerate() {
        if index == MAX_SOURCE_ENTRIES {
            partial = true;
            break;
        }
        let Ok(item) = item else {
            partial = true;
            continue;
        };
        let Ok(kind) = item.file_type() else {
            partial = true;
            continue;
        };
        if !kind.is_dir() && !kind.is_symlink() {
            continue;
        }
        match item.file_name().into_string() {
            Ok(name) => names.push(name),
            Err(_) => partial = true,
        }
    }
    names.sort_unstable();
    for name in names {
        let evidence = match open_skill(&dir, &name)
            .and_then(|mut reader| read_metadata(&mut reader, &name))
        {
            Ok(metadata) => SkillEvidence::Valid { metadata },
            Err(problem) => SkillEvidence::Invalid { problem },
        };
        entries.push(SkillEntry {
            source,
            directory: name,
            evidence,
        });
    }
    if partial {
        SourceState::Partial
    } else {
        SourceState::Ready
    }
}

pub fn scan(root: &str) -> SkillInventory {
    let dir = open_root(Path::new(root));
    let mut entries = Vec::new();
    let sources = [SkillSource::Shared, SkillSource::ClaudeProject]
        .into_iter()
        .map(|source| SourceScan {
            source,
            state: dir.as_ref().map_or(SourceState::Unavailable, |dir| {
                scan_source(dir, source, &mut entries)
            }),
        })
        .collect();
    SkillInventory {
        root: root.to_owned(),
        sources,
        entries,
        preview: None,
    }
}

pub fn read_body(root: &str, entry: &SkillEntry) -> SkillBody {
    let SkillEvidence::Valid { metadata } = &entry.evidence else {
        return SkillBody::Unavailable;
    };
    let Ok(root) = open_root(Path::new(root)) else {
        return SkillBody::Unavailable;
    };
    let Ok(source) = source_dir(&root, entry.source) else {
        return SkillBody::Unavailable;
    };
    let Ok(mut reader) = open_skill(&source, &entry.directory) else {
        return SkillBody::Unavailable;
    };
    if read_metadata(&mut reader, &entry.directory).as_ref() != Ok(metadata) {
        return SkillBody::Changed;
    }
    let mut bytes = Vec::new();
    if reader
        .take((MAX_BODY_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return SkillBody::Unavailable;
    }
    let truncated = bytes.len() > MAX_BODY_BYTES;
    bytes.truncate(MAX_BODY_BYTES);
    SkillBody::Ready {
        text: String::from_utf8_lossy(&bytes).into_owned(),
        truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn skill(root: &Path, source: &str, name: &str, content: &str) -> PathBuf {
        let path = root.join(source).join("skills").join(name);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("SKILL.md"), content).unwrap();
        path
    }

    #[test]
    fn scans_both_project_sources_and_reads_only_selected_valid_body() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let shared = skill(
            root,
            ".agents",
            "review",
            "---\r\nname: review\r\ndescription: >-\r\n  Read fictional\r\n  changes.\r\ncompatibility: Git\r\n---\r\nShared instructions.",
        );
        skill(
            root,
            ".claude",
            "review",
            "---\nname: review\ndescription: Claude project review\n---\nOther instructions.",
        );
        skill(
            root,
            ".agents",
            "bad",
            "---\nname: incorrect\ndescription: Invalid name\n---\nNo instructions.",
        );
        let canonical_root = root.canonicalize().unwrap();
        let root = canonical_root.to_str().unwrap();
        let inventory = scan(root);
        assert_eq!(
            inventory
                .sources
                .iter()
                .map(|source| source.state)
                .collect::<Vec<_>>(),
            [SourceState::Ready, SourceState::Ready]
        );
        assert_eq!(inventory.entries.len(), 3);
        assert_eq!(
            inventory.entries[0].evidence,
            SkillEvidence::Invalid {
                problem: SkillProblem::InvalidMetadata
            }
        );
        let entry = &inventory.entries[1];
        assert_eq!(
            entry.evidence,
            SkillEvidence::Valid {
                metadata: SkillMetadata {
                    name: "review".into(),
                    description: "Read fictional changes.".into(),
                    compatibility: Some("Git".into()),
                }
            }
        );
        assert_eq!(inventory.entries[2].source, SkillSource::ClaudeProject);
        let json = serde_json::to_string(&inventory).unwrap();
        assert!(!json.contains("Shared instructions."));
        assert_eq!(
            read_body(root, entry),
            SkillBody::Ready {
                text: "Shared instructions.".into(),
                truncated: false
            }
        );
        fs::write(
            shared.join("SKILL.md"),
            "---\nname: review\ndescription: New metadata\n---\nUpdated.",
        )
        .unwrap();
        assert_eq!(read_body(root, entry), SkillBody::Changed);
    }

    #[test]
    fn bounds_header_directory_and_instruction_preview() {
        let temp = tempfile::tempdir().unwrap();
        let canonical_root = temp.path().canonicalize().unwrap();
        let root = canonical_root.as_path();
        skill(
            root,
            ".agents",
            "large",
            &format!(
                "---\nname: large\ndescription: {}\n---\n",
                "x".repeat(MAX_HEADER_BYTES)
            ),
        );
        skill(
            root,
            ".agents",
            "preview",
            &format!(
                "---\nname: preview\ndescription: Read only\n---\n{}",
                "x".repeat(MAX_BODY_BYTES + 1)
            ),
        );
        skill(
            root,
            ".agents",
            "alias",
            "---\nname: alias\nbase: &value hello\ndescription: *value\n---\n",
        );
        let inventory = scan(root.to_str().unwrap());
        assert_eq!(
            inventory.entries[0].evidence,
            SkillEvidence::Invalid {
                problem: SkillProblem::InvalidMetadata
            }
        );
        assert_eq!(
            inventory.entries[1].evidence,
            SkillEvidence::Invalid {
                problem: SkillProblem::TooLarge
            }
        );
        assert_eq!(inventory.sources[1].state, SourceState::Absent);
        assert_eq!(
            read_body(root.to_str().unwrap(), &inventory.entries[2]),
            SkillBody::Ready {
                text: "x".repeat(MAX_BODY_BYTES),
                truncated: true,
            }
        );
        for index in 0..MAX_SOURCE_ENTRIES {
            fs::create_dir(root.join(".agents/skills").join(format!("entry-{index}"))).unwrap();
        }
        let inventory = scan(root.to_str().unwrap());
        assert_eq!(inventory.sources[0].state, SourceState::Partial);
        assert!(inventory.entries.len() <= MAX_SOURCE_ENTRIES);
    }

    #[cfg(unix)]
    #[test]
    fn does_not_follow_skill_directory_or_skill_file_symlinks() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("root");
        let outside = temp.path().canonicalize().unwrap().join("outside");
        fs::create_dir_all(root.join(".agents/skills")).unwrap();
        let private = skill(
            &outside,
            ".agents",
            "outside",
            "---\nname: outside\ndescription: Never scanned\n---\nPrivate fixture.",
        );
        symlink(&private, root.join(".agents/skills/outside")).unwrap();
        let local = root.join(".agents/skills/local");
        fs::create_dir(&local).unwrap();
        symlink(private.join("SKILL.md"), local.join("SKILL.md")).unwrap();
        symlink(outside.join(".agents"), root.join(".claude")).unwrap();
        let inventory = scan(root.to_str().unwrap());
        assert_eq!(inventory.entries.len(), 2);
        assert_eq!(inventory.sources[1].state, SourceState::Unavailable);
        assert!(inventory.entries.iter().all(|entry| entry.evidence
            == SkillEvidence::Invalid {
                problem: SkillProblem::Unavailable
            }));
        assert!(
            !serde_json::to_string(&inventory)
                .unwrap()
                .contains("Never scanned")
        );
    }
}
