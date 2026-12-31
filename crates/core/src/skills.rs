mod runtime;
pub use runtime::{SkillChannel, SkillRuntime};

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
#[cfg(unix)]
use cap_fs_ext::{MetadataExt, OpenOptionsSyncExt};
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SkillMetadata {
    pub name: String,
    pub description: String,
    pub compatibility: Option<String>,
    pub invocation: SkillInvocationPolicy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct SkillInvocationPolicy {
    pub model_invocable: bool,
    pub user_invocable: bool,
}

fn enabled_by_default() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct SkillHeader {
    name: String,
    description: String,
    compatibility: Option<String>,
    #[serde(default)]
    disable_model_invocation: bool,
    #[serde(default = "enabled_by_default")]
    user_invocable: bool,
}

#[derive(Deserialize)]
struct OpenAiManifest {
    policy: Option<OpenAiPolicy>,
}

#[derive(Deserialize)]
struct OpenAiPolicy {
    allow_implicit_invocation: Option<bool>,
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

impl SkillInventory {
    pub(crate) fn complete(&self) -> bool {
        self.sources
            .iter()
            .all(|source| matches!(source.state, SourceState::Absent | SourceState::Ready))
    }

    pub(crate) fn blocked_model_skills(&self) -> Option<std::collections::BTreeSet<&str>> {
        if !self.complete() {
            return None;
        }
        let mut blocked = std::collections::BTreeSet::new();
        for entry in &self.entries {
            let SkillEvidence::Valid { metadata } = &entry.evidence else {
                return None;
            };
            if !metadata.invocation.model_invocable {
                blocked.insert(metadata.name.as_str());
            }
        }
        Some(blocked)
    }
}

// Keep the scanned directory handle alive so its identity cannot be recycled
// while the catalog is open. The handle is never serialized to the frontend.
pub(crate) struct ScannedSkills {
    pub inventory: SkillInventory,
    root: Option<Dir>,
}

#[cfg(unix)]
pub(crate) fn root_identity(dir: &Dir) -> io::Result<(u64, u64)> {
    let metadata = dir.dir_metadata()?;
    let inode = MetadataExt::ino(&metadata);
    if inode == 0 {
        return Err(io::ErrorKind::Unsupported.into());
    }
    Ok((MetadataExt::dev(&metadata), inode))
}

#[cfg(windows)]
pub(crate) fn root_identity(dir: &Dir) -> io::Result<(u64, [u8; 16])> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ID_INFO, FileIdInfo, GetFileInformationByHandleEx,
    };
    // The full 128-bit ID is required on filesystems such as ReFS.
    let mut info = std::mem::MaybeUninit::<FILE_ID_INFO>::uninit();
    // The buffer and its size match FileIdInfo; the directory handle remains open.
    let result = unsafe {
        GetFileInformationByHandleEx(
            dir.as_raw_handle().cast(),
            FileIdInfo,
            info.as_mut_ptr().cast(),
            std::mem::size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    // A successful call initializes the requested structure.
    let info = unsafe { info.assume_init() };
    if info.FileId.Identifier == [0; 16] {
        return Err(io::ErrorKind::Unsupported.into());
    }
    Ok((info.VolumeSerialNumber, info.FileId.Identifier))
}

fn regular_single_link(file: &File) -> Result<(), SkillProblem> {
    let metadata = file.metadata().map_err(|_| SkillProblem::Unavailable)?;
    if !metadata.is_file() {
        return Err(SkillProblem::Unavailable);
    }
    #[cfg(unix)]
    let links = MetadataExt::nlink(&metadata);
    #[cfg(windows)]
    let links = windows_link_count(file).map_err(|_| SkillProblem::Unavailable)?;
    if links != 1 {
        return Err(SkillProblem::Unavailable);
    }
    Ok(())
}

#[cfg(windows)]
fn windows_link_count(file: &File) -> io::Result<u32> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_STANDARD_INFO, FileStandardInfo, GetFileInformationByHandleEx,
    };
    let mut info = std::mem::MaybeUninit::<FILE_STANDARD_INFO>::uninit();
    // Query the opened file, not a second path lookup. The buffer matches the class.
    let result = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle().cast(),
            FileStandardInfo,
            info.as_mut_ptr().cast(),
            std::mem::size_of::<FILE_STANDARD_INFO>() as u32,
        )
    };
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    // A successful call initializes the requested structure.
    Ok(unsafe { info.assume_init() }.NumberOfLinks)
}

pub(crate) fn open_root(root: &Path) -> io::Result<Dir> {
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

fn open_skill(source: &Dir, directory: &str) -> Result<(Dir, BufReader<File>), SkillProblem> {
    let directory = source
        .open_dir_nofollow(directory)
        .map_err(|_| SkillProblem::Unavailable)?;
    let file = open_regular(&directory, "SKILL.md")?;
    Ok((directory, BufReader::new(file)))
}

pub(crate) fn open_regular(directory: &Dir, name: &str) -> Result<File, SkillProblem> {
    let metadata = directory.symlink_metadata(name).map_err(|error| {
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
        .open_with(name, &options)
        .map_err(|_| SkillProblem::Unavailable)?;
    regular_single_link(&file)?;
    Ok(file)
}

fn delimiter(line: &[u8]) -> bool {
    matches!(line, b"---\n" | b"---\r\n" | b"---")
}

fn read_metadata(
    skill_dir: &Dir,
    reader: &mut BufReader<File>,
    directory: &str,
) -> Result<SkillMetadata, SkillProblem> {
    // Bound even a single unterminated line; the reader remains at the instruction body.
    let mut bounded = (&mut *reader).take((MAX_HEADER_BYTES + 1) as u64);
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
    let header: SkillHeader = parse_metadata(yaml)?;
    let allow_implicit_invocation = read_openai_policy(skill_dir)?;
    let metadata = SkillMetadata {
        name: header.name,
        description: header.description,
        compatibility: header.compatibility,
        invocation: SkillInvocationPolicy {
            model_invocable: !header.disable_model_invocation && allow_implicit_invocation,
            user_invocable: header.user_invocable,
        },
    };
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
    regular_single_link(reader.get_ref())?;
    Ok(metadata)
}

fn parse_metadata<T: serde::de::DeserializeOwned>(yaml: &str) -> Result<T, SkillProblem> {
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
    serde_saphyr::from_str_with_options(yaml, options).map_err(|_| SkillProblem::InvalidMetadata)
}

fn read_openai_policy(skill_dir: &Dir) -> Result<bool, SkillProblem> {
    let agents = match skill_dir.symlink_metadata("agents") {
        Ok(metadata) if metadata.is_dir() => skill_dir
            .open_dir_nofollow("agents")
            .map_err(|_| SkillProblem::Unavailable)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(true),
        _ => return Err(SkillProblem::Unavailable),
    };
    let mut file = match open_regular(&agents, "openai.yaml") {
        Ok(file) => file,
        Err(SkillProblem::MissingFile) => return Ok(true),
        Err(problem) => return Err(problem),
    };
    let mut bytes = Vec::new();
    (&mut file)
        .take((MAX_HEADER_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| SkillProblem::Unavailable)?;
    if bytes.len() > MAX_HEADER_BYTES {
        return Err(SkillProblem::TooLarge);
    }
    regular_single_link(&file)?;
    let yaml = std::str::from_utf8(&bytes).map_err(|_| SkillProblem::InvalidMetadata)?;
    let manifest: OpenAiManifest = parse_metadata(yaml)?;
    Ok(manifest
        .policy
        .and_then(|policy| policy.allow_implicit_invocation)
        .unwrap_or(true))
}

fn scan_source(root: &Dir, source: SkillSource, entries: &mut Vec<SkillEntry>) -> SourceState {
    visit_skills(source_dir(root, source), |directory, evidence| {
        entries.push(SkillEntry {
            source,
            directory,
            evidence,
        })
    })
}

pub(crate) fn visit_skills(
    dir: io::Result<Dir>,
    mut visit: impl FnMut(String, SkillEvidence),
) -> SourceState {
    let dir = match dir {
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
            .and_then(|(skill_dir, mut reader)| read_metadata(&skill_dir, &mut reader, &name))
        {
            Ok(metadata) => SkillEvidence::Valid { metadata },
            Err(problem) => SkillEvidence::Invalid { problem },
        };
        visit(name, evidence);
    }
    if partial {
        SourceState::Partial
    } else {
        SourceState::Ready
    }
}

pub(crate) fn scan(root: &str) -> ScannedSkills {
    let dir = open_root(Path::new(root)).and_then(|dir| {
        root_identity(&dir)?;
        Ok(dir)
    });
    scan_directory(root, dir)
}

fn scan_directory(root: &str, dir: io::Result<Dir>) -> ScannedSkills {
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
    ScannedSkills {
        inventory: SkillInventory {
            root: root.to_owned(),
            sources,
            entries,
            preview: None,
        },
        root: dir.ok(),
    }
}

impl ScannedSkills {
    pub fn read_body(&self, entry: &SkillEntry) -> SkillBody {
        let Some(scanned_root) = &self.root else {
            return SkillBody::Unavailable;
        };
        let Ok(current_root) = open_root(Path::new(&self.inventory.root)) else {
            return SkillBody::Unavailable;
        };
        let (Ok(previous), Ok(current)) =
            (root_identity(scanned_root), root_identity(&current_root))
        else {
            return SkillBody::Unavailable;
        };
        if previous != current {
            return SkillBody::Unavailable;
        }
        read_body(&current_root, entry)
    }
}

fn read_body(root: &Dir, entry: &SkillEntry) -> SkillBody {
    let SkillEvidence::Valid { metadata } = &entry.evidence else {
        return SkillBody::Unavailable;
    };
    let Ok(source) = source_dir(root, entry.source) else {
        return SkillBody::Unavailable;
    };
    let Ok((skill_dir, mut reader)) = open_skill(&source, &entry.directory) else {
        return SkillBody::Unavailable;
    };
    match read_metadata(&skill_dir, &mut reader, &entry.directory) {
        Ok(current) if &current == metadata => {}
        Err(SkillProblem::Unavailable) => return SkillBody::Unavailable,
        _ => return SkillBody::Changed,
    }
    let mut bytes = Vec::new();
    if (&mut reader)
        .take((MAX_BODY_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return SkillBody::Unavailable;
    }
    if regular_single_link(reader.get_ref()).is_err() {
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
        let scanned = scan(root);
        let inventory = &scanned.inventory;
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
                    invocation: SkillInvocationPolicy {
                        model_invocable: true,
                        user_invocable: true
                    },
                }
            }
        );
        assert_eq!(inventory.entries[2].source, SkillSource::ClaudeProject);
        let json = serde_json::to_string(&inventory).unwrap();
        assert!(!json.contains("Shared instructions."));
        assert_eq!(
            scanned.read_body(entry),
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
        assert_eq!(scanned.read_body(entry), SkillBody::Changed);
    }

    #[test]
    fn scans_invocation_restrictions_and_refuses_stale_or_unsafe_policy() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let make = |source, name, flags: &str| {
            skill(
                &root,
                source,
                name,
                &format!(
                    "---\nname: {name}\ndescription: Review changes\n{flags}---\nInstructions."
                ),
            )
        };
        make(".agents", "default", "");
        for (name, content) in [
            ("null-policy", "policy: null\n"),
            ("null-flag", "policy:\n  allow_implicit_invocation: null\n"),
        ] {
            let path = make(".agents", name, "");
            fs::create_dir(path.join("agents")).unwrap();
            fs::write(path.join("agents/openai.yaml"), content).unwrap();
        }

        let codex = make(".agents", "codex", "");
        fs::create_dir(codex.join("agents")).unwrap();
        fs::write(
            codex.join("agents/openai.yaml"),
            "interface:\n  display_name: Review\npolicy:\n  allow_implicit_invocation: false\n",
        )
        .unwrap();
        make(".claude", "claude", "disable-model-invocation: true\n");
        make(".claude", "model-only", "user-invocable: false\n");
        let both = make(
            ".agents",
            "both",
            "disable-model-invocation: true\nuser-invocable: false\n",
        );
        fs::create_dir(both.join("agents")).unwrap();
        fs::write(
            both.join("agents/openai.yaml"),
            "policy:\n  allow_implicit_invocation: true\n",
        )
        .unwrap();
        let invalid = make(".agents", "invalid", "");
        fs::create_dir(invalid.join("agents")).unwrap();
        fs::write(invalid.join("agents/openai.yaml"), "policy: []\n").unwrap();
        make(
            ".claude",
            "invalid-flag",
            "disable-model-invocation: [true]\n",
        );
        #[cfg(unix)]
        {
            let symlinked = make(".agents", "symlinked", "");
            std::os::unix::fs::symlink(codex.join("agents"), symlinked.join("agents")).unwrap();
        }
        let linked = make(".agents", "linked", "");
        fs::create_dir(linked.join("agents")).unwrap();
        fs::hard_link(
            codex.join("agents/openai.yaml"),
            linked.join("agents/openai.yaml"),
        )
        .unwrap();
        let scanned = scan(root.to_str().unwrap());
        for (name, model_invocable, user_invocable) in [
            ("default", true, true),
            ("null-policy", true, true),
            ("null-flag", true, true),
            ("claude", false, true),
            ("model-only", true, false),
            ("both", false, false),
        ] {
            let entry = scanned
                .inventory
                .entries
                .iter()
                .find(|entry| entry.directory == name)
                .unwrap();
            match &entry.evidence {
                SkillEvidence::Valid { metadata } => assert_eq!(
                    metadata.invocation,
                    SkillInvocationPolicy {
                        model_invocable,
                        user_invocable
                    }
                ),
                other => panic!("unexpected metadata for {name}: {other:?}"),
            }
            assert!(matches!(scanned.read_body(entry), SkillBody::Ready { .. }));
        }
        for name in ["codex", "linked", "invalid", "invalid-flag"] {
            let entry = scanned
                .inventory
                .entries
                .iter()
                .find(|entry| entry.directory == name)
                .unwrap();
            assert!(matches!(entry.evidence, SkillEvidence::Invalid { .. }));
            assert_eq!(scanned.read_body(entry), SkillBody::Unavailable);
        }
        #[cfg(unix)]
        assert!(matches!(
            scanned
                .inventory
                .entries
                .iter()
                .find(|entry| entry.directory == "symlinked")
                .unwrap()
                .evidence,
            SkillEvidence::Invalid {
                problem: SkillProblem::Unavailable
            }
        ));
        fs::remove_file(linked.join("agents/openai.yaml")).unwrap();
        let scanned = scan(root.to_str().unwrap());
        let entry = scanned
            .inventory
            .entries
            .iter()
            .find(|entry| entry.directory == "codex")
            .unwrap();
        assert!(
            matches!(&entry.evidence, SkillEvidence::Valid { metadata } if !metadata.invocation.model_invocable && metadata.invocation.user_invocable)
        );
        assert!(matches!(scanned.read_body(entry), SkillBody::Ready { .. }));
        fs::write(
            codex.join("agents/openai.yaml"),
            "policy:\n  allow_implicit_invocation: true\n",
        )
        .unwrap();
        assert_eq!(scanned.read_body(entry), SkillBody::Changed);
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
        let scanned = scan(root.to_str().unwrap());
        let inventory = &scanned.inventory;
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
            scanned.read_body(&inventory.entries[2]),
            SkillBody::Ready {
                text: "x".repeat(MAX_BODY_BYTES),
                truncated: true,
            }
        );
        for index in 0..MAX_SOURCE_ENTRIES {
            fs::create_dir(root.join(".agents/skills").join(format!("entry-{index}"))).unwrap();
        }
        let scanned = scan(root.to_str().unwrap());
        let inventory = &scanned.inventory;
        assert_eq!(inventory.sources[0].state, SourceState::Partial);
        assert!(inventory.entries.len() <= MAX_SOURCE_ENTRIES);
    }

    #[test]
    fn rejects_regular_hardlinks_during_scan_and_lazy_preview() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("root");
        let outside = base.join("outside");
        let private = skill(
            &outside,
            ".agents",
            "outside",
            "---\nname: outside\ndescription: Never scanned\n---\nPrivate fixture.",
        );
        let local = root.join(".agents/skills/outside");
        fs::create_dir_all(&local).unwrap();
        fs::hard_link(private.join("SKILL.md"), local.join("SKILL.md")).unwrap();
        let initial = scan(root.to_str().unwrap());
        assert_eq!(
            initial.inventory.entries[0].evidence,
            SkillEvidence::Invalid {
                problem: SkillProblem::Unavailable
            }
        );
        assert!(
            !serde_json::to_string(&initial.inventory)
                .unwrap()
                .contains("Never scanned")
        );
        fs::remove_file(local.join("SKILL.md")).unwrap();
        fs::write(
            local.join("SKILL.md"),
            "---\nname: outside\ndescription: Never scanned\n---\nLocal instructions.",
        )
        .unwrap();
        let scanned = scan(root.to_str().unwrap());
        let entry = &scanned.inventory.entries[0];
        assert!(matches!(entry.evidence, SkillEvidence::Valid { .. }));
        fs::remove_file(local.join("SKILL.md")).unwrap();
        fs::hard_link(private.join("SKILL.md"), local.join("SKILL.md")).unwrap();
        assert_eq!(scanned.read_body(entry), SkillBody::Unavailable);
    }

    // Windows directory handles disallow replacement while open; Unix permits rename.
    #[cfg(unix)]
    #[test]
    fn refuses_same_path_replacement_with_identical_metadata() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("root");
        let original = base.join("original");
        let unrelated = base.join("unrelated");
        let header = "---\nname: review\ndescription: Review fictional changes\n---\n";
        skill(&root, ".agents", "review", &format!("{header}First body."));
        skill(
            &unrelated,
            ".agents",
            "review",
            &format!("{header}Unrelated private body."),
        );
        let scanned = scan(root.to_str().unwrap());
        let entry = &scanned.inventory.entries[0];
        assert_eq!(
            scanned.read_body(entry),
            SkillBody::Ready {
                text: "First body.".into(),
                truncated: false
            }
        );
        fs::rename(&root, &original).unwrap();
        fs::rename(&unrelated, &root).unwrap();
        assert_eq!(scanned.read_body(entry), SkillBody::Unavailable);
        assert!(
            !serde_json::to_string(&scanned.inventory)
                .unwrap()
                .contains("Unrelated private body.")
        );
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
        let scanned = scan(root.to_str().unwrap());
        let inventory = &scanned.inventory;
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
