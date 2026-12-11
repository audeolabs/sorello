//! The model's download (ARCHITECTURE.md, section 5, "The model and its pin"): the one connection the app opens, only
//! when the user asks. One run at a time, on a thread of its own; what the app shows is [`DownloadState`].

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use sorello_files::{Folder, Patience};

use crate::files;
use crate::pin::{self, PinnedFile};
use crate::store::ModelStore;
use crate::transport::{self, MAX_REDIRECTS, REDIRECTS, Transport};

/// A connection silent this long is given up as dropped.
pub const SILENCE: Duration = Duration::from_secs(30);

/// Progress is passed on at most this often, plus whatever ends a run.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// How much of a body is read at a time.
const CHUNK: usize = 64 * 1024;

/// Why a download stopped, in the four ways the user is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DownloadFailure {
    /// There is no connection, it dropped, or it was silent for [`SILENCE`].
    Connection,
    /// The server answered, but not with the model: an error, a redirect that may not be followed, or a range it
    /// got wrong.
    Server,
    /// What arrived is not the pinned model: a file with the wrong SHA-256, or more bytes than the file has.
    Check,
    /// The disk is full, or the store could not be written.
    Disk,
}

/// Where the download stands, as the app shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DownloadState {
    /// The model is not installed and no download is running. What an earlier run left is kept for the next.
    Absent,
    /// A run is going: the model's bytes on disk so far, out of [`crate::Pin::size`].
    Downloading {
        /// Bytes on disk, never more than the model's size.
        received: u64,
    },
    /// The last run stopped for this reason. What it fetched is kept for the next run.
    Failed(DownloadFailure),
    /// The model is installed.
    Installed,
}

/// Makes the transport for one run of the download.
pub type MakeTransport = Box<dyn Fn() -> io::Result<Box<dyn Transport>> + Send + Sync>;

/// Tells the bytes free on the volume that holds a path, when the system says.
pub type FreeSpace = Box<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

/// What the download needs from the rest of the app.
pub struct DownloadSetup {
    /// Sorello's version, sent as `User-Agent: Sorello/<version>`. Only ASCII letters, digits, `.`, `+` and `-` are
    /// kept.
    pub app_version: String,
    /// Makes the transport for one run. A transport that cannot be made fails the run as `Connection`.
    pub transport: MakeTransport,
    /// The bytes free on the volume that holds a path, when the system says. A run that needs more fails as `Disk`
    /// before it sends anything.
    pub free_space: FreeSpace,
    /// Hears every change of state, on whichever thread made it: the one that called [`Download::start`] or the
    /// download's own. Progress comes at most ten times a second. It must return quickly and must not call back
    /// into the [`Download`]; forward the value (to the UI thread, say) instead.
    pub on_change: Box<dyn Fn(DownloadState) + Send + Sync>,
    /// How long a silent connection is waited for: [`SILENCE`] in the app; tests shorten it.
    pub silence: Duration,
}

/// The model's download. It starts only when [`Download::start`] is called, which the app does only when the user
/// presses Download, and never again by itself. One run at a time: a second `start` joins the run in progress,
/// unless that run was cancelled; then a new run starts once the cancelled one has let go of its files, and goes on
/// from what it left.
///
/// A run checks every file the pin lists, in the pin's order with `manifest.json` first: a file already complete
/// and matching is kept; a part of one is continued with a range request when the server honours it and fetched
/// again from its start when it does not; anything else is fetched. Each is checked against its pinned size and
/// SHA-256 as it completes. When every file matches, the model is installed.
pub struct Download {
    inner: Arc<Inner>,
}

struct Inner {
    store: Arc<ModelStore>,
    setup: DownloadSetup,
    shared: Mutex<Shared>,
    /// Signalled whenever a run ends.
    ended: Condvar,
}

struct Shared {
    current: DownloadState,
    phase: Phase,
    next_run: u64,
    last_progress: Option<Instant>,
}

enum Phase {
    Idle,
    /// A run the user has not cancelled; `start` joins it.
    Running(Arc<Run>),
    /// A cancelled run, still letting go.
    Cancelling(Arc<Run>),
}

impl Phase {
    fn run(&self) -> Option<&Arc<Run>> {
        match self {
            Phase::Idle => None,
            Phase::Running(run) | Phase::Cancelling(run) => Some(run),
        }
    }
}

/// One run's controls, shared by its thread, its watchdog and `cancel`.
struct Run {
    id: u64,
    cancelled: AtomicBool,
    /// The watchdog gave the run up.
    silent: AtomicBool,
    transport: Mutex<Option<Arc<dyn Transport>>>,
    last_heard: Mutex<Instant>,
    finished: Mutex<bool>,
    finished_signal: Condvar,
}

impl Run {
    fn new(id: u64) -> Run {
        Run {
            id,
            cancelled: AtomicBool::new(false),
            silent: AtomicBool::new(false),
            transport: Mutex::new(None),
            last_heard: Mutex::new(Instant::now()),
            finished: Mutex::new(false),
            finished_signal: Condvar::new(),
        }
    }

    fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst) || self.silent.load(Ordering::SeqCst)
    }

    /// Stops the run: whatever the transport is blocked in fails at once.
    fn stop(&self) {
        let transport = lock(&self.transport).clone();
        if let Some(transport) = transport {
            transport.abort();
        }
    }

    fn adopt(&self, transport: Arc<dyn Transport>) {
        *lock(&self.transport) = Some(transport.clone());
        // A cancel that came before the transport existed had nothing to abort.
        if self.stopped() {
            transport.abort();
        }
    }

    fn heard(&self) {
        *lock(&self.last_heard) = Instant::now();
    }

    fn finish(&self) {
        *lock(&self.finished) = true;
        self.finished_signal.notify_all();
    }

    fn wait_finished(&self) {
        let mut finished = lock(&self.finished);
        while !*finished {
            finished = self
                .finished_signal
                .wait(finished)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// How a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ending {
    Installed,
    Failed(DownloadFailure),
    Cancelled,
}

impl Download {
    /// The download of `store`'s model. Starts nothing: the state is `Installed` when the model is installed and
    /// `Absent` otherwise.
    pub fn new(store: Arc<ModelStore>, setup: DownloadSetup) -> Download {
        let current = resting(&store);
        Download {
            inner: Arc::new(Inner {
                store,
                setup,
                shared: Mutex::new(Shared {
                    current,
                    phase: Phase::Idle,
                    next_run: 0,
                    last_progress: None,
                }),
                ended: Condvar::new(),
            }),
        }
    }

    /// Where the download stands now.
    pub fn state(&self) -> DownloadState {
        self.inner.lock().current
    }

    /// The model's size, from the pin.
    pub fn size(&self) -> u64 {
        self.inner.store.pin().size()
    }

    /// Starts a run, unless one is running (it is joined) or no run is and the model is installed. Returns at once;
    /// the state becomes `Downloading` with the bytes already on disk.
    pub fn start(&self) {
        let received = self.inner.store.bytes_on_disk();
        let mut shared = self.inner.lock();
        let waits_for = match &shared.phase {
            Phase::Running(_) => return,
            Phase::Cancelling(run) => Some(run.clone()),
            Phase::Idle => {
                if self.inner.store.is_installed() {
                    self.inner.publish(&mut shared, DownloadState::Installed);
                    return;
                }
                None
            }
        };
        shared.next_run += 1;
        let run = Arc::new(Run::new(shared.next_run));
        shared.phase = Phase::Running(run.clone());
        shared.last_progress = None;
        self.inner
            .publish(&mut shared, DownloadState::Downloading { received });
        drop(shared);
        let inner = self.inner.clone();
        let thread_run = run.clone();
        let spawned = thread::Builder::new()
            .name("sorello-model-download".into())
            .spawn(move || {
                // Whatever happens on this thread (a transport's panic, say), the run ends, so `wait` returns and
                // the app can quit or start again. A run that died is told as a dropped connection.
                let ending = panic::catch_unwind(AssertUnwindSafe(|| match waits_for {
                    Some(earlier) => {
                        earlier.wait_finished();
                        if thread_run.stopped() {
                            // Cancelled while it waited: it fetches nothing.
                            if inner.store.is_installed() {
                                Ending::Installed
                            } else {
                                Ending::Cancelled
                            }
                        } else {
                            inner.perform(&thread_run)
                        }
                    }
                    None => inner.perform(&thread_run),
                }))
                .unwrap_or(Ending::Failed(DownloadFailure::Connection));
                inner.end(&thread_run, ending);
            });
        if spawned.is_err() {
            // No thread, no run: say so the way a failure to begin is said.
            self.inner.end(&run, Ending::Failed(DownloadFailure::Disk));
        }
    }

    /// Stops the run in progress at once; letting go of its files can take a moment. What it fetched stays for the
    /// next run. The state becomes `Absent` (or `Installed`, if the run finished first) when the run has stopped.
    pub fn cancel(&self) {
        let run = {
            let mut shared = self.inner.lock();
            let Phase::Running(run) = &shared.phase else {
                return;
            };
            let run = run.clone();
            shared.phase = Phase::Cancelling(run.clone());
            run
        };
        run.cancelled.store(true, Ordering::SeqCst);
        run.stop();
    }

    /// Waits until no run is in progress, and returns the state then. For quitting (after [`Download::cancel`]) and
    /// for tools.
    pub fn wait(&self) -> DownloadState {
        let mut shared = self.inner.lock();
        while shared.phase.run().is_some() {
            shared = self
                .inner
                .ended
                .wait(shared)
                .unwrap_or_else(PoisonError::into_inner);
        }
        shared.current
    }

    /// Looks again at whether the model is installed, while no run is going: the engine may have found the stored
    /// copy damaged. Changes the state only from or to `Installed`.
    pub fn refresh(&self) {
        let resting = resting(&self.inner.store);
        let mut shared = self.inner.lock();
        if shared.phase.run().is_none()
            && (shared.current == DownloadState::Installed || resting == DownloadState::Installed)
        {
            self.inner.publish(&mut shared, resting);
        }
    }
}

impl Drop for Download {
    /// A download dropped while it runs is cancelled; its thread ends on its own.
    fn drop(&mut self) {
        self.cancel();
    }
}

fn resting(store: &ModelStore) -> DownloadState {
    if store.is_installed() {
        DownloadState::Installed
    } else {
        DownloadState::Absent
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        lock(&self.shared)
    }

    fn publish(&self, shared: &mut Shared, next: DownloadState) {
        if shared.current != next {
            shared.current = next;
            (self.setup.on_change)(next);
        }
    }

    /// Run `run` has ended so. A run that a newer one replaced leaves the state to that one.
    fn end(&self, run: &Run, ending: Ending) {
        let mut shared = self.lock();
        if shared.phase.run().is_some_and(|r| r.id == run.id) {
            shared.phase = Phase::Idle;
            let state = match ending {
                Ending::Installed => DownloadState::Installed,
                Ending::Failed(failure) => DownloadState::Failed(failure),
                Ending::Cancelled => DownloadState::Absent,
            };
            self.publish(&mut shared, state);
        }
        drop(shared);
        run.finish();
        self.ended.notify_all();
    }

    fn progressed(&self, run: &Run, received: u64) {
        let mut shared = self.lock();
        let paced = shared
            .last_progress
            .is_some_and(|last| last.elapsed() < PROGRESS_INTERVAL);
        let current = shared.phase.run().is_some_and(|r| r.id == run.id);
        if current && !paced && matches!(shared.current, DownloadState::Downloading { .. }) {
            shared.last_progress = Some(Instant::now());
            self.publish(&mut shared, DownloadState::Downloading { received });
        }
    }

    /// One run: the model's files held, a transport, a watchdog for silence, and the fetch.
    fn perform(&self, run: &Arc<Run>) -> Ending {
        // Another `Download` of the same store may be running: wait for it to let go of the files, then look again,
        // as the Mac's second process does after taking its lock. Waiting is not silence: the watchdog starts after.
        let Some(_held) = self.store.hold_files(&|| !run.stopped()) else {
            return Ending::Cancelled;
        };
        if self.store.is_installed() {
            return Ending::Installed;
        }
        let transport: Arc<dyn Transport> = match (self.setup.transport)() {
            Ok(transport) => Arc::from(transport),
            Err(_) => return Ending::Failed(DownloadFailure::Connection),
        };
        run.adopt(transport.clone());
        let (done, finished) = mpsc::channel::<()>();
        let watched = run.clone();
        let silence = self.setup.silence;
        let watchdog = thread::Builder::new()
            .name("sorello-model-watchdog".into())
            .spawn(move || watch(&watched, silence, &finished));
        let Ok(watchdog) = watchdog else {
            return Ending::Failed(DownloadFailure::Connection);
        };
        // Every file operation another process blocks gives way to a cancel, or to the watchdog giving up.
        let patience = Patience::long().giving_way_to({
            let run = run.clone();
            move || run.stopped()
        });
        let ending = Fetch {
            inner: self,
            run,
            folder: Folder::new(self.store.root(), patience.clone()),
            patience,
            transport: transport.as_ref(),
            version: self
                .setup
                .app_version
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-'))
                .collect(),
            received: 0,
            unmarked: false,
        }
        .perform();
        drop(done);
        let _ = watchdog.join();
        match ending {
            Ending::Cancelled if run.silent.load(Ordering::SeqCst) => {
                Ending::Failed(DownloadFailure::Connection)
            }
            other => other,
        }
    }
}

/// Gives the run up when nothing has been heard for `limit`; returns when the run ends.
fn watch(run: &Run, limit: Duration, finished: &mpsc::Receiver<()>) {
    loop {
        let quiet = lock(&run.last_heard).elapsed();
        if quiet >= limit {
            run.silent.store(true, Ordering::SeqCst);
            run.stop();
            return;
        }
        match finished.recv_timeout(limit - quiet) {
            Err(RecvTimeoutError::Timeout) => continue,
            _ => return,
        }
    }
}

/// Why a step stopped the run.
enum Stop {
    Failed(DownloadFailure),
    Cancelled,
}

impl From<DownloadFailure> for Stop {
    fn from(failure: DownloadFailure) -> Stop {
        Stop::Failed(failure)
    }
}

/// One run's work, on the run's thread.
struct Fetch<'a> {
    inner: &'a Inner,
    run: &'a Run,
    /// The store's root, never written through a link below it.
    folder: Folder,
    /// How long an operation another process blocks is tried again; it gives way when the run is stopped.
    patience: Patience,
    transport: &'a dyn Transport,
    version: String,
    /// The model's bytes on disk, each file counted up to its size.
    received: u64,
    /// The marker has been removed in this run.
    unmarked: bool,
}

impl Fetch<'_> {
    fn perform(mut self) -> Ending {
        match self.fetch_all() {
            Ok(()) => Ending::Installed,
            Err(Stop::Failed(failure)) => Ending::Failed(failure),
            Err(Stop::Cancelled) => Ending::Cancelled,
        }
    }

    fn fetch_all(&mut self) -> Result<(), Stop> {
        let store = &self.inner.store;
        let pin = store.pin();
        self.folder
            .create_dirs(pin.identity())
            .map_err(|_| self.cancelled_or(DownloadFailure::Disk))?;
        self.received = store.bytes_on_disk();
        self.progress();
        let needed = pin.size().saturating_sub(self.received);
        if (self.inner.setup.free_space)(store.root()).is_some_and(|free| free < needed) {
            return Err(DownloadFailure::Disk.into());
        }
        let manifest = pin.files().iter().filter(|f| f.path == pin::MANIFEST);
        let others = pin.files().iter().filter(|f| f.path != pin::MANIFEST);
        for file in manifest.chain(others) {
            self.obtain(file)?;
        }
        if self.run.stopped() {
            return Err(Stop::Cancelled);
        }
        store.mark().map_err(|_| DownloadFailure::Disk)?;
        Ok(())
    }

    fn progress(&self) {
        let size = self.inner.store.pin().size();
        self.inner.progressed(self.run, self.received.min(size));
    }

    fn cancelled_or(&self, failure: DownloadFailure) -> Stop {
        if self.run.stopped() {
            Stop::Cancelled
        } else {
            Stop::Failed(failure)
        }
    }

    /// Removes the marker once in the run, before the first change to a file.
    fn unmark(&mut self) -> Result<(), Stop> {
        if !self.unmarked {
            self.inner
                .store
                .unmark()
                .map_err(|_| DownloadFailure::Disk)?;
            self.unmarked = true;
        }
        Ok(())
    }

    /// Makes `file` complete and checked: kept when it is already, continued or fetched otherwise. Hashing what is
    /// on disk counts as the run being alive, not as silence.
    fn obtain(&mut self, file: &PinnedFile) -> Result<(), Stop> {
        let name = self.inner.store.name_of(file);
        let run = self.run;
        let alive = || {
            run.heard();
            !run.stopped()
        };
        // A link at the file or a folder above it has no length here: it is removed below, never written through.
        let mut have = self.folder.len(&name).unwrap_or(0);
        if have == file.bytes {
            let checked = self
                .folder
                .open(&name)
                .and_then(|opened| files::hash_checked(opened, file.bytes, &file.sha256, &alive));
            match checked {
                Ok(files::Check::Matches(())) => return Ok(()),
                Ok(_) => {}
                Err(_) => return Err(self.cancelled_or(DownloadFailure::Disk)),
            }
        }
        self.unmark()?;
        if have >= file.bytes {
            // Complete but wrong, or longer than the file can be: it can only be fetched again.
            self.folder
                .remove(&name)
                .map_err(|_| self.cancelled_or(DownloadFailure::Disk))?;
            // Saturating: another process may have changed the store since the run counted it.
            self.received = self.received.saturating_sub(file.bytes);
            have = 0;
        }
        let mut target = self
            .folder
            .open_to_append(&name)
            .map_err(|_| self.cancelled_or(DownloadFailure::Disk))?;
        let mut hasher = Sha256::new();
        if have > 0 {
            let prefix = match self.folder.open(&name) {
                Ok(Some(prefix)) => prefix,
                Ok(None) | Err(_) => return Err(self.cancelled_or(DownloadFailure::Disk)),
            };
            let read = files::feed(prefix.take(have), &mut hasher, &alive)
                .map_err(|_| self.cancelled_or(DownloadFailure::Disk))?;
            if read != have {
                return Err(DownloadFailure::Disk.into());
            }
        }
        let mut part = Part { have, hasher };
        let result = self.transfer(file, &mut target, &mut part);
        drop(target);
        if let Err(Stop::Failed(DownloadFailure::Check)) = result {
            // What arrived can only be wrong: none of it is kept.
            self.received = self.received.saturating_sub(part.have);
            let _ = self.folder.remove(&name);
            self.progress();
        }
        result
    }

    /// Asks for the rest of `file` and writes it to `target`, following redirects and the server's answer to a
    /// range.
    fn transfer(
        &mut self,
        file: &PinnedFile,
        target: &mut File,
        part: &mut Part,
    ) -> Result<(), Stop> {
        let pin = self.inner.store.pin();
        let mut address = pin.address_of(file);
        let mut redirects = 0;
        loop {
            if self.run.stopped() {
                return Err(Stop::Cancelled);
            }
            self.run.heard();
            let response = self
                .transport
                .send(&transport::request(&address, &self.version, part.have))
                .map_err(|_| self.cancelled_or(DownloadFailure::Connection))?;
            self.run.heard();
            if REDIRECTS.contains(&response.status) {
                redirects += 1;
                address = response
                    .location
                    .as_deref()
                    .and_then(|location| address.resolve(location))
                    .filter(|_| redirects <= MAX_REDIRECTS)
                    .ok_or(DownloadFailure::Server)?;
                continue;
            }
            if response.status == 200
                && response
                    .content_length
                    .is_some_and(|length| length < file.bytes)
            {
                // A 200 is the whole file, and the pin gives its size: this is a page of a proxy's or a portal's
                // own, not the model. Nothing of it is written and the part stays as it was.
                return Err(DownloadFailure::Server.into());
            }
            match (response.status, part.have > 0) {
                (200, false) => {}
                (206, true) => {
                    if transport::range_start(response.content_range.as_deref()) != Some(part.have)
                    {
                        return Err(DownloadFailure::Server.into());
                    }
                }
                (200, true) => self.discard(target, part)?,
                (416, true) => {
                    // The part is not a beginning the server recognises: ask once more for the whole file. The part
                    // is empty then, so a second 416 is the server's failure below.
                    self.discard(target, part)?;
                    continue;
                }
                _ => return Err(DownloadFailure::Server.into()),
            }
            if response
                .content_length
                .is_some_and(|length| part.have.saturating_add(length) > file.bytes)
            {
                return Err(DownloadFailure::Check.into());
            }
            let arrived = self.receive(response.body, file, target, part)?;
            if self.run.stopped() {
                return Err(Stop::Cancelled);
            }
            if response
                .content_length
                .is_some_and(|length| arrived < length)
                || part.have < file.bytes
            {
                // Cut off: what arrived is kept, and the next run goes on from it.
                return Err(DownloadFailure::Connection.into());
            }
            if files::hex(&part.hasher.clone().finalize()) != file.sha256 {
                return Err(DownloadFailure::Check.into());
            }
            target.sync_all().map_err(|_| DownloadFailure::Disk)?;
            return Ok(());
        }
    }

    /// Writes a body to `target` as it arrives; returns how many bytes it held. Never writes past the file's size.
    fn receive(
        &mut self,
        mut body: Box<dyn Read + Send>,
        file: &PinnedFile,
        target: &mut File,
        part: &mut Part,
    ) -> Result<u64, Stop> {
        let mut buffer = vec![0u8; CHUNK];
        let mut arrived = 0u64;
        loop {
            let count = match body.read(&mut buffer) {
                Ok(0) => return Ok(arrived),
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted && !self.run.stopped() => {
                    continue;
                }
                Err(_) => return Err(self.cancelled_or(DownloadFailure::Connection)),
            };
            self.run.heard();
            if part.have + count as u64 > file.bytes {
                return Err(DownloadFailure::Check.into());
            }
            target
                .write_all(&buffer[..count])
                .map_err(|_| DownloadFailure::Disk)?;
            part.hasher.update(&buffer[..count]);
            part.have += count as u64;
            arrived += count as u64;
            self.received += count as u64;
            self.progress();
        }
    }

    /// Empties the part: the file comes again from its start.
    fn discard(&mut self, target: &mut File, part: &mut Part) -> Result<(), Stop> {
        // The search indexer may have the file mapped for a moment, which forbids truncating it.
        self.patience
            .retry(|| target.set_len(0))
            .map_err(|_| self.cancelled_or(DownloadFailure::Disk))?;
        target
            .seek(SeekFrom::Start(0))
            .map_err(|_| DownloadFailure::Disk)?;
        self.received = self.received.saturating_sub(part.have);
        part.have = 0;
        part.hasher = Sha256::new();
        self.progress();
        Ok(())
    }
}

/// What a file being fetched holds so far.
struct Part {
    have: u64,
    hasher: Sha256,
}
