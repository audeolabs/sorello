//! The Run Log: the last 20 dictations and their audio, under `history` in the data directory. One thread, the
//! writer, does every read, write and delete, one operation at a time in the order asked; nothing that calls the
//! store waits for the disk except `flush`.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sorello_core::timing::CAPTURE_LIMIT;
use sorello_core::{Diagnostics, RunLog, RunLogDraft, RunLogOutcome};

use sorello_files::{Folder, Patience, Read, is_temporary};

use crate::diagnostics::{PersistenceDiagnostic, count};
use crate::wav;

/// An entry's identity: a number, unique within the log's directory and never reused while the store exists.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct LogEntryId(u64);

impl LogEntryId {
    /// The id with this number, as the UI carried it. An id the store never gave names no entry.
    pub const fn new(id: u64) -> Self {
        LogEntryId(id)
    }

    /// Its number, for the UI.
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// One dictation in the Run Log. It holds what was heard and inserted and how it ended, never the app it went to.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LogEntry {
    /// Its id.
    pub id: LogEntryId,
    /// When the session handed it over, to the millisecond.
    pub date: SystemTime,
    /// The recognizer's transcript; empty when transcription failed.
    pub heard: String,
    /// What was inserted, or would have been; empty for a command alone or a failed transcription.
    pub text: String,
    /// How it ended.
    pub outcome: RunLogOutcome,
    /// The recording's length, to the millisecond.
    pub duration: Duration,
}

/// What a clear managed.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Cleared {
    /// Every entry, every audio file and every temporary file is gone.
    Everything,
    /// Something could not be deleted. The list shows again what is still on disk.
    SomeFilesRemain,
}

type Listener = Box<dyn FnMut(&[LogEntry]) + Send>;

/// One operation for the writer.
enum Job {
    Record {
        draft: RunLogDraft,
        date: SystemTime,
    },
    Delete(LogEntryId),
    Retry {
        id: LogEntryId,
        heard: String,
        text: String,
    },
    Samples {
        id: LogEntryId,
        done: Box<dyn FnOnce(Option<Vec<f32>>) + Send>,
    },
    Clear(Box<dyn FnOnce(Cleared) + Send>),
    Subscribe(Listener),
    Flush(Sender<()>),
}

/// A job and the number of clears asked for before it.
struct Queued {
    clears: u64,
    job: Job,
}

/// What callers read, and the order of their requests.
struct View {
    entries: Vec<LogEntry>,
    /// How many clears have been asked for. Jobs are queued under the same lock, so the queue's order is the order
    /// in which they were asked relative to every clear.
    clears: u64,
    sender: Option<Sender<Queued>>,
}

struct Shared {
    view: Mutex<View>,
    keeping: AtomicBool,
}

impl Shared {
    fn view(&self) -> MutexGuard<'_, View> {
        // Nothing under the lock can leave the view half changed, so a panic elsewhere does not spoil it.
        self.view.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queues `job` behind everything asked before it. Never waits for the writer. Dropped when there is no
    /// writer, which drops a callback it carries uncalled.
    fn queue(&self, job: Job) {
        let view = self.view();
        if let Some(sender) = &view.sender {
            let _ = sender.send(Queued {
                clears: view.clears,
                job,
            });
        }
    }
}

/// The Run Log in `history` under the data directory it is given. Cheap to share between threads; the screens call
/// it from the UI thread and the session records through its [`RunLogRecorder`]. Once the store and every recorder
/// are dropped, the writer finishes the operations already asked and its thread ends.
pub struct RunLogStore {
    shared: Arc<Shared>,
}

impl RunLogStore {
    /// The directory's name in the data directory.
    pub const DIRECTORY_NAME: &str = "history";
    /// The most entries the log keeps.
    pub const CAPACITY: usize = 20;
    /// The longest recording the log keeps: twice the session's capture limit, so every recording the session can
    /// make is kept with room to spare. A longer one is not saved, so every audio file written can be read back.
    pub const LONGEST_RECORDING: Duration = Duration::from_secs(2 * CAPTURE_LIMIT.as_secs());

    /// Starts the log's writer, which first reads the index and tidies the directory. `keeping` is the "Keep a Run
    /// Log" setting. Never fails: if the writer cannot be started, the log keeps nothing and says so through
    /// `diagnostics`.
    pub fn open(directory: &Path, keeping: bool, diagnostics: Diagnostics) -> RunLogStore {
        let (sender, receiver) = mpsc::channel();
        let shared = Arc::new(Shared {
            view: Mutex::new(View {
                entries: Vec::new(),
                clears: 0,
                sender: Some(sender),
            }),
            keeping: AtomicBool::new(keeping),
        });
        let writer = Writer {
            folder: Folder::new(directory.join(Self::DIRECTORY_NAME), Patience::brief()),
            entries: None,
            last_known: Vec::new(),
            last_announced: None,
            last_id: 0,
            listeners: Vec::new(),
            shared: Arc::downgrade(&shared),
            diagnostics: diagnostics.clone(),
        };
        let started = thread::Builder::new()
            .name("run-log".into())
            .spawn(move || writer.run(receiver));
        if started.is_err() {
            shared.view().sender = None;
            diagnostics.record(PersistenceDiagnostic::RunLogNotStarted);
        }
        RunLogStore { shared }
    }

    /// What the session records through: the core's Run Log port.
    pub fn recorder(&self) -> RunLogRecorder {
        RunLogRecorder {
            shared: self.shared.clone(),
        }
    }

    /// Passes on the "Keep a Run Log" setting. Off, a dictation is not recorded; turning it off deletes nothing.
    pub fn set_keeping(&self, keeping: bool) {
        self.shared.keeping.store(keeping, Ordering::Relaxed);
    }

    /// The entries now, newest first. Empty until the writer has first read the index, and from the moment a clear
    /// is asked for.
    pub fn entries(&self) -> Vec<LogEntry> {
        self.shared.view().entries.clone()
    }

    /// Calls `listener` on the writer's thread with the whole list, once now and again after every change. It must
    /// return promptly and must not call [`RunLogStore::flush`]. A listener that panics is not called again, and the
    /// log goes on (diagnostic `RunLogCallbackPanicked`).
    pub fn subscribe(&self, listener: impl FnMut(&[LogEntry]) + Send + 'static) {
        self.shared.queue(Job::Subscribe(Box::new(listener)));
    }

    /// Hands `done`, on the writer's thread, the entry's recording, 16 kHz mono in −1…1; `None` when there is no
    /// such entry, its audio is missing or unreadable, or a clear was asked for first. If `done` panics, the log goes
    /// on.
    pub fn samples(&self, id: LogEntryId, done: impl FnOnce(Option<Vec<f32>>) + Send + 'static) {
        self.shared.queue(Job::Samples {
            id,
            done: Box::new(done),
        });
    }

    /// Deletes the entry and its audio.
    pub fn delete(&self, id: LogEntryId) {
        self.shared.queue(Job::Delete(id));
    }

    /// Replaces an entry's words after its audio was transcribed again and today's rules ran on the transcript. The
    /// entry keeps its date, audio, duration and place, and goes on saying how it ended: nothing changes when
    /// `heard` is blank, when the entry is gone, or when the retry would turn pasted words into a command alone or
    /// the reverse. An entry whose transcription had failed becomes `InsertionFailed`, since a retry pastes nothing.
    pub fn apply_retry(&self, id: LogEntryId, heard: String, text: String) {
        self.shared.queue(Job::Retry { id, heard, text });
    }

    /// Deletes every entry, every audio file and every temporary file, and drops every operation asked before it
    /// that has not yet run. The list is empty from now on; `done` hears, on the writer's thread, whether
    /// everything went. If `done` panics, the log goes on.
    pub fn clear(&self, done: impl FnOnce(Cleared) + Send + 'static) {
        let mut view = self.shared.view();
        view.clears += 1;
        view.entries.clear();
        if let Some(sender) = &view.sender {
            let _ = sender.send(Queued {
                clears: view.clears,
                job: Job::Clear(Box::new(done)),
            });
        }
    }

    /// Waits, at most `timeout`, until every operation asked before this call has finished. Returns whether they
    /// had. For quitting, so a save under way is finished.
    pub fn flush(&self, timeout: Duration) -> bool {
        let (sender, receiver) = mpsc::channel();
        self.shared.queue(Job::Flush(sender));
        receiver.recv_timeout(timeout).is_ok()
    }
}

/// The session's way into the Run Log (the core's [`RunLog`] port). Recording never waits: the entry is dated and
/// queued, and the writer saves it.
pub struct RunLogRecorder {
    shared: Arc<Shared>,
}

impl RunLog for RunLogRecorder {
    fn record(&mut self, draft: RunLogDraft) {
        if !self.shared.keeping.load(Ordering::Relaxed) {
            return;
        }
        let date = to_date(from_date(SystemTime::now()).unwrap_or(0)).unwrap_or(UNIX_EPOCH);
        self.shared.queue(Job::Record { draft, date });
    }
}

// MARK: - The writer

struct Writer {
    /// `history`, holding the index, the audio and nothing else of Sorello's.
    folder: Folder,
    /// The index as on disk. `None` until it has been read, while it cannot be opened, and after a clear that left
    /// files behind; it is read again on next use.
    entries: Option<Vec<LogEntry>>,
    /// The entries last read or written, shown while the index cannot be read, so a permission problem never makes
    /// the log look empty.
    last_known: Vec<LogEntry>,
    last_announced: Option<Vec<LogEntry>>,
    /// The largest id given or found.
    last_id: u64,
    listeners: Vec<Listener>,
    /// Weak, so that dropping the store and its recorders closes the queue and ends the writer.
    shared: Weak<Shared>,
    diagnostics: Diagnostics,
}

impl Writer {
    fn run(mut self, receiver: Receiver<Queued>) {
        self.publish(0);
        for Queued { clears, job } in receiver {
            let superseded = self
                .shared
                .upgrade()
                .is_some_and(|shared| clears < shared.view().clears);
            match job {
                Job::Record { draft, date } if !superseded => self.save(draft, date),
                Job::Delete(id) if !superseded => self.delete(id),
                Job::Retry { id, heard, text } if !superseded => self.retry(id, heard, text),
                Job::Record { .. } | Job::Delete(_) | Job::Retry { .. } => continue,
                Job::Samples { id, done } => {
                    let samples = if superseded { None } else { self.samples(id) };
                    self.call(|| done(samples));
                    continue;
                }
                Job::Clear(done) => {
                    let cleared = self.wipe();
                    self.publish(clears);
                    self.call(|| done(cleared));
                    continue;
                }
                Job::Subscribe(mut listener) => {
                    let entries = self
                        .shared
                        .upgrade()
                        .map(|shared| shared.view().entries.clone())
                        .unwrap_or_default();
                    if self.call(|| listener(&entries)) {
                        self.listeners.push(listener);
                    }
                    continue;
                }
                Job::Flush(done) => {
                    let _ = done.send(());
                    continue;
                }
            }
            self.publish(clears);
        }
    }

    /// Shows the entries, unless a clear was asked for after the operation that changed them, and tells the
    /// listeners when the list is not what they last heard.
    fn publish(&mut self, clears: u64) {
        let entries = self.visible();
        if let Some(shared) = self.shared.upgrade() {
            let mut view = shared.view();
            if view.clears != clears {
                return;
            }
            view.entries = entries.clone();
        }
        if self.last_announced.as_ref() != Some(&entries) {
            let listeners = std::mem::take(&mut self.listeners);
            self.listeners = listeners
                .into_iter()
                .filter_map(|mut listener| self.call(|| listener(&entries)).then_some(listener))
                .collect();
            self.last_announced = Some(entries);
        }
    }

    /// Calls a caller's callback. One that panics is the caller's bug, but must not stop the log: the panic is
    /// recorded and the writer goes on. Returns whether it returned normally.
    fn call(&self, callback: impl FnOnce()) -> bool {
        // The callback touches nothing of the writer's, so nothing of it is left half changed.
        let returned = panic::catch_unwind(AssertUnwindSafe(callback)).is_ok();
        if !returned {
            self.diagnostics
                .record(PersistenceDiagnostic::RunLogCallbackPanicked);
        }
        returned
    }

    fn visible(&mut self) -> Vec<LogEntry> {
        self.loaded().unwrap_or_else(|| self.last_known.clone())
    }

    fn audio_name(id: LogEntryId) -> String {
        format!("{}.wav", id.0)
    }

    /// Writes the audio, then the index that names it, then deletes what the cap evicted. A failed save leaves
    /// nothing behind. A recording longer than the log keeps, or one for which no unused id is left (only a
    /// hand-edited index can hold the largest), is not saved.
    fn save(&mut self, draft: RunLogDraft, date: SystemTime) {
        if draft.samples.len() > MAX_SAMPLES {
            self.diagnostics
                .record(PersistenceDiagnostic::RunLogAudioNotSaved);
            return;
        }
        let Some(current) = self.writable() else {
            return;
        };
        let Some(next) = self.last_id.checked_add(1) else {
            self.diagnostics
                .record(PersistenceDiagnostic::RunLogAudioNotSaved);
            return;
        };
        let millis = from_date(date).unwrap_or(0);
        let id = LogEntryId(u64::try_from(millis).unwrap_or(0).max(next));
        self.last_id = id.0;
        let samples = draft.samples.len() as u64;
        let entry = LogEntry {
            id,
            date,
            heard: draft.heard,
            text: draft.text,
            outcome: draft.outcome,
            duration: Duration::from_millis(samples * 1000 / u64::from(wav::SAMPLE_RATE)),
        };
        let audio = wav::encode(&draft.samples);
        drop(draft.samples);
        let audio_name = Self::audio_name(id);
        if self.folder.replace(&audio_name, &audio).is_err() {
            self.diagnostics
                .record(PersistenceDiagnostic::RunLogAudioNotSaved);
            return;
        }
        let mut updated = Vec::with_capacity(current.len() + 1);
        updated.push(entry);
        updated.extend(current);
        let evicted = updated.split_off(updated.len().min(RunLogStore::CAPACITY));
        if !self.write_index(updated) {
            let _ = self.folder.remove(&audio_name);
            return;
        }
        self.remove_audio(evicted.iter().map(|e| e.id));
    }

    fn delete(&mut self, id: LogEntryId) {
        let Some(current) = self.writable() else {
            return;
        };
        if !current.iter().any(|e| e.id == id) {
            return;
        }
        let remaining = current.into_iter().filter(|e| e.id != id).collect();
        if self.write_index(remaining) {
            self.remove_audio([id]);
        }
    }

    fn retry(&mut self, id: LogEntryId, heard: String, text: String) {
        if is_blank(&heard) {
            return;
        }
        let Some(mut current) = self.writable() else {
            return;
        };
        let Some(entry) = current.iter_mut().find(|e| e.id == id) else {
            return;
        };
        // A row reads an entry's words with how it ended: one heard with no words was a command alone. An entry whose
        // transcription failed has no kind to keep.
        let keeps_kind = entry.heard.is_empty() || entry.text.is_empty() == text.is_empty();
        if !keeps_kind {
            return;
        }
        entry.heard = heard;
        entry.text = text;
        if entry.outcome == RunLogOutcome::TranscriptionFailed {
            entry.outcome = RunLogOutcome::InsertionFailed;
        }
        self.write_index(current);
    }

    fn samples(&mut self, id: LogEntryId) -> Option<Vec<f32>> {
        if !self.visible().iter().any(|e| e.id == id) {
            return None;
        }
        match self.folder.read(&Self::audio_name(id), MAX_AUDIO_BYTES) {
            Read::Bytes(bytes) => wav::decode(&bytes),
            Read::Missing | Read::TooLarge | Read::Unopenable => None,
        }
    }

    /// The index for an operation that changes it. `None` while the index cannot be opened: writing then would
    /// replace a file that may hold entries this writer has never seen.
    fn writable(&mut self) -> Option<Vec<LogEntry>> {
        let current = self.loaded();
        if current.is_none() {
            self.diagnostics
                .record(PersistenceDiagnostic::RunLogWriteRefused);
        }
        current
    }

    /// The index, read on first use. An unreadable index is deleted; entries whose audio is gone and entries past the
    /// cap are dropped; audio and temporary files that no entry names are removed. `None`, and not kept, while the
    /// index exists but cannot be opened.
    fn loaded(&mut self) -> Option<Vec<LogEntry>> {
        if let Some(entries) = &self.entries {
            return Some(entries.clone());
        }
        let found = match self.folder.read(INDEX_NAME, MAX_INDEX_BYTES) {
            Read::Missing => Vec::new(),
            Read::Unopenable => {
                self.diagnostics
                    .record(PersistenceDiagnostic::RunLogIndexUnopenable);
                return None;
            }
            Read::Bytes(bytes) => match decode_index(&bytes) {
                Some(entries) => entries,
                None => self.discard_index(),
            },
            Read::TooLarge => self.discard_index(),
        };
        let mut kept: Vec<LogEntry> = found
            .iter()
            .filter(|e| !self.folder.is_missing(&Self::audio_name(e.id)))
            .cloned()
            .collect();
        kept.truncate(RunLogStore::CAPACITY);
        if kept.len() != found.len() {
            // Keep the index true to the disk. If it cannot be written, the next write replaces it, and until then a
            // read drops the same entries again.
            self.write_index(kept.clone());
        }
        self.last_id = kept.iter().map(|e| e.id.0).fold(self.last_id, u64::max);
        self.remove_leftovers(&kept);
        self.adopt(kept.clone());
        Some(kept)
    }

    fn discard_index(&self) -> Vec<LogEntry> {
        self.diagnostics
            .record(PersistenceDiagnostic::RunLogIndexUnreadable);
        let _ = self.folder.remove(INDEX_NAME);
        Vec::new()
    }

    /// Removes every `.wav` file no entry names and every temporary file.
    fn remove_leftovers(&self, entries: &[LogEntry]) {
        let named: HashSet<String> = entries.iter().map(|e| format!("{}.wav", e.id.0)).collect();
        let Ok(listing) = fs::read_dir(self.folder.root()) else {
            return;
        };
        let mut removed = 0;
        for name in listing
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
        {
            let leftover = name != INDEX_NAME && is_owned(&name) && !named.contains(&name);
            if leftover && self.folder.remove(&name).is_ok() {
                removed += 1;
            }
        }
        if removed > 0 {
            self.diagnostics
                .record(PersistenceDiagnostic::RunLogLeftoversRemoved {
                    count: count(removed),
                });
        }
    }

    /// Writes the index and adopts it. An empty log has no index file.
    fn write_index(&mut self, entries: Vec<LogEntry>) -> bool {
        let written = if entries.is_empty() {
            self.folder.remove(INDEX_NAME)
        } else {
            self.folder.replace(INDEX_NAME, &encode_index(&entries))
        };
        if written.is_err() {
            self.diagnostics
                .record(PersistenceDiagnostic::RunLogIndexNotSaved);
            return false;
        }
        self.adopt(entries);
        true
    }

    fn adopt(&mut self, entries: Vec<LogEntry>) {
        self.last_known = entries.clone();
        self.entries = Some(entries);
    }

    fn remove_audio(&self, ids: impl IntoIterator<Item = LogEntryId>) {
        let failed = ids
            .into_iter()
            .filter(|id| self.folder.remove(&Self::audio_name(*id)).is_err())
            .count();
        if failed > 0 {
            self.diagnostics
                .record(PersistenceDiagnostic::RunLogAudioNotDeleted {
                    count: count(failed),
                });
        }
    }

    /// Removes the log's own files (see [`is_owned`]), the index first. If one stays, the index is read again on next
    /// use, so the entries shown are the ones still on disk and leftover audio is tried again as leftovers.
    fn wipe(&mut self) -> Cleared {
        let names: Vec<String> = match fs::read_dir(self.folder.root()) {
            Ok(listing) => {
                let mut names: Vec<String> = listing
                    .filter_map(Result::ok)
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|name| is_owned(name))
                    .collect();
                names.sort_by_key(|name| name != INDEX_NAME);
                names
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(_) => {
                self.diagnostics
                    .record(PersistenceDiagnostic::RunLogClearIncomplete { count: 0 });
                self.entries = None;
                return Cleared::SomeFilesRemain;
            }
        };
        let failed = names
            .iter()
            .filter(|name| self.folder.remove(name).is_err())
            .count();
        if failed > 0 {
            self.diagnostics
                .record(PersistenceDiagnostic::RunLogClearIncomplete {
                    count: count(failed),
                });
            self.entries = None;
            return Cleared::SomeFilesRemain;
        }
        self.adopt(Vec::new());
        Cleared::Everything
    }
}

/// Whether `name` in the log's directory is one the log writes: the index, an audio file, or a temporary file left
/// by a write. Opening and clearing touch only these; anything else in the directory is not Sorello's.
fn is_owned(name: &str) -> bool {
    name == INDEX_NAME || name.ends_with(".wav") || is_temporary(name)
}

/// Whether a transcript has nothing in it but the white space the text rules trim.
fn is_blank(text: &str) -> bool {
    text.chars().all(|c| c.is_whitespace() || c == '\u{200B}')
}

/// Milliseconds since 1970 (negative before), or `None` beyond what an `i64` holds.
fn from_date(date: SystemTime) -> Option<i64> {
    match date.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_millis()).ok(),
        Err(before) => i64::try_from(before.duration().as_millis())
            .ok()
            .map(|ms| -ms),
    }
}

fn to_date(millis: i64) -> Option<SystemTime> {
    let magnitude = Duration::from_millis(millis.unsigned_abs());
    if millis >= 0 {
        UNIX_EPOCH.checked_add(magnitude)
    } else {
        UNIX_EPOCH.checked_sub(magnitude)
    }
}

// MARK: - history/index.json, version 1

const INDEX_NAME: &str = "index.json";
const MAX_INDEX_BYTES: u64 = 16 << 20;
/// The most samples a kept recording has: [`RunLogStore::LONGEST_RECORDING`] at 16 kHz.
const MAX_SAMPLES: usize =
    RunLogStore::LONGEST_RECORDING.as_secs() as usize * wav::SAMPLE_RATE as usize;
/// The largest audio file read: the longest recording kept, so everything saved can be read and nothing larger is.
const MAX_AUDIO_BYTES: u64 = wav::HEADER_BYTES + 2 * MAX_SAMPLES as u64;

#[derive(Serialize, Deserialize)]
struct IndexFile {
    version: u32,
    entries: Vec<IndexEntry>,
}

#[derive(Serialize, Deserialize)]
struct IndexEntry {
    id: u64,
    date_ms: i64,
    heard: String,
    text: String,
    outcome: Outcome,
    duration_ms: u64,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Inserted,
    LeftOnClipboard,
    InsertionFailed,
    TranscriptionFailed,
}

impl From<RunLogOutcome> for Outcome {
    fn from(outcome: RunLogOutcome) -> Self {
        match outcome {
            RunLogOutcome::Inserted => Outcome::Inserted,
            RunLogOutcome::LeftOnClipboard => Outcome::LeftOnClipboard,
            RunLogOutcome::InsertionFailed => Outcome::InsertionFailed,
            RunLogOutcome::TranscriptionFailed => Outcome::TranscriptionFailed,
        }
    }
}

impl From<Outcome> for RunLogOutcome {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Inserted => RunLogOutcome::Inserted,
            Outcome::LeftOnClipboard => RunLogOutcome::LeftOnClipboard,
            Outcome::InsertionFailed => RunLogOutcome::InsertionFailed,
            Outcome::TranscriptionFailed => RunLogOutcome::TranscriptionFailed,
        }
    }
}

/// The entries in an index file; `None` for anything that is not one, including ids that are zero or repeated.
fn decode_index(bytes: &[u8]) -> Option<Vec<LogEntry>> {
    let file: IndexFile = serde_json::from_slice(bytes).ok()?;
    if file.version != 1 {
        return None;
    }
    let mut ids = HashSet::new();
    file.entries
        .into_iter()
        .map(|e| {
            (e.id != 0 && ids.insert(e.id)).then_some(())?;
            Some(LogEntry {
                id: LogEntryId(e.id),
                date: to_date(e.date_ms)?,
                heard: e.heard,
                text: e.text,
                outcome: e.outcome.into(),
                duration: Duration::from_millis(e.duration_ms),
            })
        })
        .collect()
}

fn encode_index(entries: &[LogEntry]) -> Vec<u8> {
    let file = IndexFile {
        version: 1,
        entries: entries
            .iter()
            .map(|e| IndexEntry {
                id: e.id.0,
                date_ms: from_date(e.date).unwrap_or(0),
                heard: e.heard.clone(),
                text: e.text.clone(),
                outcome: e.outcome.into(),
                duration_ms: u64::try_from(e.duration.as_millis()).unwrap_or(u64::MAX),
            })
            .collect(),
    };
    // Encoding strings and numbers cannot fail.
    serde_json::to_vec_pretty(&file).unwrap_or_default()
}
