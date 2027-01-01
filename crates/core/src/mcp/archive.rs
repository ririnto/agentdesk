//! Closed AgentDesk sessions only. Live processes, definitions and grants are never serialized.
use super::{Outcome, Problem, Provider, RunView, desktop::ToolCall};
use crate::{
    plugins::safe_identifier,
    skills::{open_regular, open_root},
};
use flate2::{Compression, bufread::GzDecoder, write::GzEncoder};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

const MAX_BODY: usize = 16 * 1024 * 1024;
const HEADER: usize = 2048;
const MIN_SAVING: usize = 4096;
const BAD: Problem = Problem::ArchiveUnavailable;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct Transcript {
    pub runs: Vec<RunView>,
    pub calls: Vec<ToolCall>,
}
impl Transcript {
    // Reserve room for the current and next exchanges, JSON escaping and the editor draft.
    pub fn full(&self) -> bool {
        self.calls.len() + self.runs.len() >= 128
            || self
                .runs
                .iter()
                .map(|run| {
                    run.prompt.len()
                        + match &run.outcome {
                            Outcome::Completed { answer, .. } => answer.len(),
                            _ => 0,
                        }
                })
                .sum::<usize>()
                >= 2 * 1024 * 1024
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub id: String,
    pub agent: String,
    pub draft: String,
    pub provider: Provider,
    pub(super) transcript: Transcript,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    version: u8,
    scope: String,
    pub id: String,
    agent: String,
    closed_at: u64,
    runs: usize,
    calls: usize,
    pub archived: bool,
    pub revision: u64,
    pub gzip: bool,
    pub original_bytes: usize,
    pub stored_bytes: usize,
    digest: String,
    stored_digest: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    entry: Entry,
    checksum: String,
}
fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, Problem> {
    serde_json::to_vec(value).map_err(|_| BAD)
}
fn name(id: &str) -> Result<String, Problem> {
    if !Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == id) {
        return Err(Problem::Invalid);
    }
    Ok(format!("{id}.session"))
}

#[derive(Clone)]
struct Store {
    directory: PathBuf,
    scope: String,
}
impl Store {
    fn new(base: &Path, root: &str) -> Result<Self, Problem> {
        let scope = digest(root.as_bytes());
        let parent = base.parent().ok_or(BAD)?;
        fs::create_dir_all(parent).map_err(|_| BAD)?;
        let parent = parent.canonicalize().map_err(|_| BAD)?;
        let base = parent.join(base.file_name().ok_or(BAD)?);
        create_private(&base)?;
        let directory = base.join(&scope);
        create_private(&directory)?;
        Ok(Self { directory, scope })
    }
    fn lock(&self) -> Result<fs::File, Problem> {
        let dir = open_root(&self.directory).map_err(|_| BAD)?;
        let _ = dir.open_with(
            "writer.lock",
            cap_std::fs::OpenOptions::new().write(true).create_new(true),
        );
        let file = open_regular(&dir, "writer.lock")
            .map_err(|_| BAD)?
            .into_std();
        file.lock().map_err(|_| BAD)?;
        Ok(file)
    }
    fn header(&self, file: &str) -> Result<(Entry, BufReader<cap_std::fs::File>), Problem> {
        let dir = open_root(&self.directory).map_err(|_| BAD)?;
        let input = open_regular(&dir, file).map_err(|_| BAD)?;
        let len = input.metadata().map_err(|_| BAD)?.len();
        let mut input = BufReader::with_capacity(1024, input);
        let mut line = Vec::new();
        input
            .by_ref()
            .take(HEADER as u64)
            .read_until(b'\n', &mut line)
            .map_err(|_| BAD)?;
        let Header { entry, checksum } = serde_json::from_slice(&line).map_err(|_| BAD)?;
        if line.last() != Some(&b'\n')
            || entry.version != 1
            || entry.scope != self.scope
            || !safe_identifier(&entry.agent)
            || entry.original_bytes > MAX_BODY
            || entry.stored_bytes > entry.original_bytes
            || len != (line.len() + entry.stored_bytes) as u64
            || checksum != digest(&encode(&entry)?)
        {
            return Err(BAD);
        }
        Ok((entry, input))
    }
    fn read_file(&self, file: &str, id: &str) -> Result<(Entry, Record, Vec<u8>), Problem> {
        let (entry, mut input) = self.header(file)?;
        let mut stored = Vec::new();
        input
            .by_ref()
            .take((entry.stored_bytes + 1) as u64)
            .read_to_end(&mut stored)
            .map_err(|_| BAD)?;
        if entry.id != id
            || stored.len() != entry.stored_bytes
            || digest(&stored) != entry.stored_digest
        {
            return Err(BAD);
        }
        let raw = if entry.gzip {
            let mut decoder = GzDecoder::new(stored.as_slice());
            let mut raw = Vec::new();
            decoder
                .by_ref()
                .take((entry.original_bytes + 1) as u64)
                .read_to_end(&mut raw)
                .map_err(|_| BAD)?;
            if !decoder.into_inner().is_empty() {
                return Err(BAD);
            }
            raw
        } else {
            stored
        };
        if raw.len() != entry.original_bytes || digest(&raw) != entry.digest {
            return Err(BAD);
        }
        let record: Record = serde_json::from_slice(&raw).map_err(|_| BAD)?;
        if record.id != id
            || record.agent != entry.agent
            || record.transcript.runs.len() != entry.runs
            || record.transcript.calls.len() != entry.calls
            || record
                .transcript
                .runs
                .iter()
                .any(|r| matches!(r.outcome, Outcome::Running) || r.finished_ms.is_none())
            || record.transcript.calls.iter().any(ToolCall::running)
            || encode(&record)? != raw
        {
            return Err(BAD);
        }
        Ok((entry, record, raw))
    }
    fn read(&self, id: &str) -> Result<(Entry, Record, Vec<u8>), Problem> {
        self.read_file(&name(id)?, id)
    }
    fn list(&self) -> Result<View, Problem> {
        let mut view = View::default();
        let dir = open_root(&self.directory).map_err(|_| BAD)?;
        for item in dir.entries().map_err(|_| BAD)? {
            let file = item.map_err(|_| BAD)?.file_name();
            let Some(file) = file.to_str().filter(|s| s.ends_with(".session")) else {
                continue;
            };
            match self.header(file) {
                Ok((entry, _)) if name(&entry.id).as_deref() == Ok(file) => {
                    view.entries.push(entry)
                }
                _ => view.unreadable += 1,
            }
        }
        view.entries.sort_by_key(|e| std::cmp::Reverse(e.closed_at));
        Ok(view)
    }
    fn save(&self, record: &Record) -> Result<Entry, Problem> {
        let raw = encode(record)?;
        if raw.len() > MAX_BODY {
            return Err(Problem::Limit);
        }
        let entry = Entry {
            version: 1,
            scope: self.scope.clone(),
            id: record.id.clone(),
            agent: record.agent.clone(),
            closed_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| BAD)?
                .as_secs(),
            runs: record.transcript.runs.len(),
            calls: record.transcript.calls.len(),
            archived: true,
            revision: 1,
            gzip: false,
            original_bytes: raw.len(),
            stored_bytes: raw.len(),
            digest: digest(&raw),
            stored_digest: digest(&raw),
        };
        let _lock = self.lock()?;
        if let Ok((existing, _, body)) = self.read(&entry.id)
            && existing.archived
            && body == raw
        {
            return Ok(existing);
        }
        self.publish(&entry, &raw, &raw, true)?;
        Ok(entry)
    }
    fn publish(
        &self,
        entry: &Entry,
        stored: &[u8],
        raw: &[u8],
        create: bool,
    ) -> Result<(), Problem> {
        let path = self.directory.join(name(&entry.id)?);
        let header = encode(&Header {
            entry: entry.clone(),
            checksum: digest(&encode(entry)?),
        })?;
        let staged = crate::stage(&path, |out| {
            out.write_all(&header)?;
            out.write_all(b"\n")?;
            out.write_all(stored)
        })
        .map_err(|_| BAD)?;
        let verify = |path: &Path| {
            let file = path.file_name().and_then(|s| s.to_str()).ok_or(BAD)?;
            let (opened, _, body) = self.read_file(file, &entry.id)?;
            if &opened != entry || body != raw {
                return Err(BAD);
            }
            Ok(())
        };
        verify(staged.path())?;
        if create {
            staged.persist_noclobber(&path)
        } else {
            staged.persist(&path)
        }
        .map_err(|_| BAD)?;
        sync_directory(&self.directory)?;
        verify(&path)
    }
}
fn create_private(path: &Path) -> Result<(), Problem> {
    let builder = &mut fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(path) {
        Ok(()) => sync_directory(path.parent().ok_or(BAD)?)?,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
        Err(_) => return Err(BAD),
    }
    open_root(path).map_err(|_| BAD)?;
    Ok(())
}
fn sync_directory(_path: &Path) -> Result<(), Problem> {
    #[cfg(unix)]
    fs::File::open(_path)
        .and_then(|f| f.sync_all())
        .map_err(|_| BAD)?;
    Ok(())
}
#[derive(Debug, Clone, Default, Serialize)]
pub struct View {
    pub entries: Vec<Entry>,
    pub unreadable: usize,
    pub opened: Option<Record>,
    pub packing: Option<String>,
    pub result: Option<PackResult>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PackResult {
    Saved,
    KeptOriginal,
    Cancelled,
    Failed,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Browse,
    Read {
        id: String,
    },
    SetArchived {
        id: String,
        revision: u64,
        archived: bool,
    },
    Compress {
        id: String,
        revision: u64,
    },
    Cancel {
        id: String,
    },
    Dismiss,
}

impl Store {
    fn replace(
        &self,
        expected: &Entry,
        archived: bool,
        packed: Option<Vec<u8>>,
    ) -> Result<Entry, Problem> {
        let _lock = self.lock()?;
        let (mut entry, _, raw) = self.read(&expected.id)?;
        if entry != *expected {
            return Err(Problem::Stale);
        }
        let stored = if let Some(bytes) = packed {
            entry.gzip = true;
            entry.stored_bytes = bytes.len();
            entry.stored_digest = digest(&bytes);
            bytes
        } else {
            // Moving between lists must not re-encode or expand the body.
            let (_, reader) = self.header(&name(&entry.id)?)?;
            let mut stored = Vec::new();
            reader
                .take((entry.stored_bytes + 1) as u64)
                .read_to_end(&mut stored)
                .map_err(|_| BAD)?;
            stored
        };
        entry.archived = archived;
        entry.revision = entry.revision.checked_add(1).ok_or(BAD)?;
        self.publish(&entry, &stored, &raw, false)?;
        Ok(entry)
    }
}

struct Job {
    store: Store,
    expected: Entry,
    cancelled: tokio_util::sync::CancellationToken,
    worker: std::thread::JoinHandle<Result<Option<Vec<u8>>, Problem>>,
}

impl Job {
    fn start(store: Store, expected: Entry) -> Result<Self, Problem> {
        let cancelled = tokio_util::sync::CancellationToken::new();
        let token = cancelled.clone();
        let source = store.clone();
        let original = expected.clone();
        let worker = std::thread::Builder::new()
            .name("session-compression".into())
            .spawn(move || {
                let (entry, _, raw) = source.read(&original.id)?;
                if entry != original {
                    return Err(Problem::Stale);
                }
                let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
                for chunk in raw.chunks(64 * 1024) {
                    if token.is_cancelled() {
                        return Ok(None);
                    }
                    encoder.write_all(chunk).map_err(|_| BAD)?;
                }
                let packed = encoder.finish().map_err(|_| BAD)?;
                Ok((packed.len() + MIN_SAVING.max(raw.len() / 10) <= raw.len()).then_some(packed))
            })
            .map_err(|_| BAD)?;
        Ok(Self {
            store,
            expected,
            cancelled,
            worker,
        })
    }
}

pub(crate) struct Library {
    base: PathBuf,
    shelf: Option<(String, View)>,
    job: Option<Job>,
}
impl Library {
    pub fn new(base: PathBuf) -> Self {
        Self {
            base,
            shelf: None,
            job: None,
        }
    }
    pub fn view(&self, root: &str) -> Option<View> {
        let (_, view) = self.shelf.as_ref().filter(|(r, _)| r == root)?;
        Some(view.clone())
    }
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub fn forget(&mut self) {
        self.shelf = None;
    }
    fn browse(&mut self, root: &str, store: &Store) -> Result<(), Problem> {
        self.shelf = None;
        let mut view = store.list()?;
        if let Some(job) = &self.job
            && job.store.scope == store.scope
        {
            view.packing = Some(job.expected.id.clone())
        }
        self.shelf = Some((root.into(), view));
        Ok(())
    }
    pub fn save(&mut self, root: &str, record: &Record) -> Result<(), Problem> {
        let store = Store::new(&self.base, root)?;
        let entry = store.save(record)?;
        self.browse(root, &store)?;
        if !entry.gzip && entry.original_bytes >= 2 * MIN_SAVING && !self.busy() {
            let view = &mut self.shelf.as_mut().unwrap().1;
            match Job::start(store, entry) {
                Ok(job) => {
                    view.packing = Some(record.id.clone());
                    self.job = Some(job);
                }
                Err(_) => view.result = Some(PackResult::Failed),
            }
        }
        Ok(())
    }
    pub fn apply(&mut self, root: &str, request: Request) -> Result<(), Problem> {
        if let Request::Dismiss = request {
            self.forget();
            return Ok(());
        }
        let store = Store::new(&self.base, root)?;
        if let Request::Browse = request {
            return self.browse(root, &store);
        }
        let (_, view) = self
            .shelf
            .as_mut()
            .filter(|(r, _)| r == root)
            .ok_or(Problem::Stale)?;
        view.opened = None;
        view.result = None;
        match request {
            Request::Read { id } => {
                let (entry, record, _) = store.read(&id)?;
                let slot = view
                    .entries
                    .iter_mut()
                    .find(|e| e.id == id)
                    .ok_or(Problem::Stale)?;
                *slot = entry;
                view.opened = Some(record);
            }
            Request::SetArchived {
                id,
                revision,
                archived,
            } => {
                let expected = view
                    .entries
                    .iter_mut()
                    .find(|e| e.id == id && e.revision == revision && e.archived != archived)
                    .ok_or(Problem::Stale)?;
                *expected = store.replace(expected, archived, None)?;
                if let Some(job) = &self.job
                    && job.expected.id == id
                    && job.store.scope == store.scope
                {
                    job.cancelled.cancel()
                }
            }
            Request::Compress { id, revision } => {
                if self.job.is_some() {
                    return Err(Problem::ArchiveBusy);
                }
                let expected = view
                    .entries
                    .iter()
                    .find(|e| {
                        e.id == id
                            && e.revision == revision
                            && e.archived
                            && !e.gzip
                            && e.original_bytes >= 2 * MIN_SAVING
                    })
                    .ok_or(Problem::Stale)?;
                self.job = Some(Job::start(store, expected.clone())?);
                view.packing = Some(id);
            }
            Request::Cancel { id } => {
                let job = self
                    .job
                    .as_ref()
                    .filter(|j| j.store.scope == store.scope && j.expected.id == id)
                    .ok_or(Problem::Stale)?;
                job.cancelled.cancel();
            }
            Request::Dismiss | Request::Browse => unreachable!(),
        }
        Ok(())
    }
    // Only the serialized desktop writer publishes. A worker never owns a writable file.
    pub fn poll(&mut self) {
        if !self
            .job
            .as_ref()
            .is_some_and(|job| job.worker.is_finished())
        {
            return;
        }
        let job = self.job.take().unwrap();
        let result = job.worker.join();
        let mut replacement = None;
        let status = if job.cancelled.is_cancelled() {
            PackResult::Cancelled
        } else {
            match result {
                Ok(Ok(Some(bytes))) => match job.store.replace(&job.expected, true, Some(bytes)) {
                    Ok(entry) => {
                        replacement = Some(entry);
                        PackResult::Saved
                    }
                    Err(_) => PackResult::Failed,
                },
                Ok(Ok(None)) => PackResult::KeptOriginal,
                _ => PackResult::Failed,
            }
        };
        if let Some((_, view)) = &mut self.shelf
            && view.packing.as_deref() == Some(&job.expected.id)
        {
            view.packing = None;
            view.result = Some(status);
            if let Some(entry) = replacement
                && let Some(slot) = view.entries.iter_mut().find(|e| e.id == entry.id)
            {
                *slot = entry
            }
        }
    }
}
impl Drop for Library {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancelled.cancel();
            let _ = job.worker.join();
        }
    }
}
