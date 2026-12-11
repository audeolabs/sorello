//! The capture worker: one thread that opens, reads and tears down every capture, one at a time, in the order
//! asked. It reaches the device only through [`OpenSource`] and [`RunningSource`], which the Win32 shell
//! implements and tests fake, so everything here runs on the Mac.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use sorello_core::timing::PORT_RELEASE;
use sorello_core::{
    AudioCapture, AudioChunk, CaptureFailure, CaptureHandle, Diagnostics, MicrophoneId,
    RecordingFeed, StartingFeed,
};

use crate::convert::{Converter, Packet, PacketError};
use crate::diagnostic::{CaptureDiagnostic, OpenError};
use crate::format::MixFormat;
use crate::outcome::{ReadOutcome, open_failure, read_outcome};
use crate::run::{CaptureRun, RunReport, WAKE_TIMEOUT};

/// The monotonic clock chunks are stamped with and stalls are measured on.
pub trait Clock: Send + 'static {
    /// Now.
    fn now(&self) -> Instant;
}

/// [`Instant::now`].
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// Wakes the worker from [`RunningSource::wait`]. Callable from any thread; never blocks.
pub trait Waker: Send + Sync {
    /// Ends the worker's current wait, or its next one if it is not waiting.
    fn wake(&self);
}

/// Opens the stream for one capture. Made, used and dropped on the worker thread only.
pub trait OpenSource {
    /// Opens the microphone with this identifier if it is present, otherwise the default one, and starts its
    /// stream. Returns once the stream is running, or with why it is not.
    fn open(&mut self, chosen_id: Option<&str>) -> Result<Box<dyn RunningSource>, OpenError>;
}

/// One running stream. Used and dropped on the worker thread only; dropping it releases the stream and the
/// device.
pub trait RunningSource {
    /// The stream's format.
    fn format(&self) -> MixFormat;
    /// Whether the worker thread's scheduling priority was raised for audio. False is recorded, not reported.
    fn raised_priority(&self) -> bool;
    /// Waits up to `timeout` for audio or a [`Waker::wake`].
    fn wait(&mut self, timeout: Duration);
    /// Reads every packet available now, in order, into `each`; the flag is a discontinuity (frames were lost).
    /// Stops at the first failing call and returns its HRESULT.
    fn drain(&mut self, each: &mut dyn FnMut(Packet<'_>, bool)) -> Result<(), i32>;
    /// Whether the device is still active. Asked only after a read failed.
    fn device_active(&self) -> bool;
    /// Stops the stream. Reading after it is best effort.
    fn stop(&mut self);
}

/// What the owner of a capture has asked for. Abort wins over stop, and neither is undone.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Asked {
    Run,
    Stop,
    Abort,
}

struct Control {
    asked: Mutex<Asked>,
    waker: Arc<dyn Waker>,
}

impl Control {
    fn asked(&self) -> Asked {
        *self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ask(&self, wanted: Asked) {
        {
            let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
            if (*asked as u8) < (wanted as u8) {
                *asked = wanted;
            }
        }
        self.waker.wake();
    }
}

struct Job {
    chosen_id: Option<String>,
    feed: StartingFeed,
    control: Arc<Control>,
}

/// The capture adapter: starts captures on its worker thread, one at a time, in the order asked.
///
/// `start` never waits: it queues the capture and returns its handle. The feed then hears `started` (or
/// `failed`), the audio, any stall or trouble, and finally `end`. A capture asked for while an earlier one is still
/// being torn down opens only after that teardown has released the device. The adapter has no start timer of its
/// own: the session's (3 s, rule 1) drops the handle, and a start given up that way reports `failed(Failed)` and
/// never delivers anything.
pub struct Capturer {
    jobs: Option<Sender<Job>>,
    quitting: Arc<AtomicBool>,
    waker: Arc<dyn Waker>,
    worker: Option<JoinHandle<()>>,
    /// Disconnected when the worker thread has finished (its sender is dropped as the thread's closure ends, by
    /// return or by unwinding). Nothing is ever sent on it.
    finished: Receiver<()>,
    diagnostics: Diagnostics,
}

impl Capturer {
    /// Starts the worker thread, which makes its opener with `make_opener` and keeps it until the capturer is
    /// dropped. `waker` must end the opener's [`RunningSource::wait`]s.
    pub fn new<O, F>(
        waker: Arc<dyn Waker>,
        make_opener: F,
        clock: impl Clock,
        diagnostics: Diagnostics,
    ) -> Self
    where
        O: OpenSource,
        F: FnOnce() -> O + Send + 'static,
    {
        let (jobs, queue) = mpsc::channel();
        let (done, finished) = mpsc::channel::<()>();
        let quitting = Arc::new(AtomicBool::new(false));
        let worker = {
            let quitting = Arc::clone(&quitting);
            let diagnostics = diagnostics.clone();
            thread::Builder::new()
                .name("capture".into())
                .spawn(move || {
                    let _done = done;
                    work(make_opener(), &queue, &quitting, &clock, &diagnostics);
                })
        };
        let (jobs, worker) = match worker {
            Ok(worker) => (Some(jobs), Some(worker)),
            Err(_) => {
                diagnostics.record(CaptureDiagnostic::WorkerUnavailable);
                (None, None)
            }
        };
        Self {
            jobs,
            quitting,
            waker,
            worker,
            finished,
            diagnostics,
        }
    }
}

impl AudioCapture for Capturer {
    /// Queues a capture from `microphone` (`None`: the system default) reporting to `feed`, and returns its
    /// control at once.
    fn start(
        &mut self,
        microphone: Option<&MicrophoneId>,
        feed: StartingFeed,
    ) -> Box<dyn CaptureHandle> {
        let control = Arc::new(Control {
            asked: Mutex::new(Asked::Run),
            waker: Arc::clone(&self.waker),
        });
        let job = Job {
            chosen_id: microphone.map(|id| id.as_str().to_owned()),
            feed,
            control: Arc::clone(&control),
        };
        let queued = match &self.jobs {
            Some(jobs) => jobs.send(job).map_err(|returned| returned.0),
            None => Err(job),
        };
        if let Err(job) = queued {
            job.feed.failed(CaptureFailure::Failed);
        }
        Box::new(CaptureControl { control })
    }
}

impl Drop for Capturer {
    /// Ends every capture as an abort would, skips every queued one, and waits up to [`PORT_RELEASE`] for the
    /// worker to release the device and exit. An open in progress cannot be interrupted: if one is still stuck
    /// when the time is up, the worker is let go (recorded as [`CaptureDiagnostic::WorkerDetached`]) and releases
    /// the device, answers the feed and leaves COM when the open returns, or the process exits first.
    fn drop(&mut self) {
        self.quitting.store(true, Ordering::SeqCst);
        self.waker.wake();
        self.jobs = None;
        if let Some(worker) = self.worker.take() {
            if self.finished.recv_timeout(PORT_RELEASE) == Err(RecvTimeoutError::Timeout) {
                self.diagnostics.record(CaptureDiagnostic::WorkerDetached);
                drop(worker);
            } else {
                // A panic on the worker has already been reported by the panic hook; there is nothing more to do.
                let _ = worker.join();
            }
        }
    }
}

/// One capture, from the moment it was asked for. [`stop`](CaptureHandle::stop) finishes it; dropping it aborts
/// it.
pub struct CaptureControl {
    control: Arc<Control>,
}

impl CaptureHandle for CaptureControl {
    /// Finish: drain what the device still has, stop and release it, deliver the converter's tail, then end the
    /// feed. Returns at once. Calling it again, or after an abort, does nothing.
    fn stop(&mut self) {
        self.control.ask(Asked::Stop);
    }
}

impl Drop for CaptureControl {
    /// Abort: nothing more is delivered, the device is released without a drain, and the feed ends. A start still
    /// queued never opens, and one being opened is released as soon as the open returns; either reports
    /// `failed(Failed)`. Returns at once.
    fn drop(&mut self) {
        self.control.ask(Asked::Abort);
    }
}

fn work(
    mut opener: impl OpenSource,
    queue: &Receiver<Job>,
    quitting: &AtomicBool,
    clock: &impl Clock,
    diagnostics: &Diagnostics,
) {
    while let Ok(job) = queue.recv() {
        // Quitting is an abort of everything.
        let asked = || {
            if quitting.load(Ordering::SeqCst) {
                Asked::Abort
            } else {
                job.control.asked()
            }
        };
        let given_up = || asked() == Asked::Abort;
        if given_up() {
            job.feed.failed(CaptureFailure::Failed);
            continue;
        }
        let source = match opener.open(job.chosen_id.as_deref()) {
            Ok(source) => source,
            Err(error) => {
                let failure = match error {
                    OpenError::Call { step, code } => open_failure(step, code),
                    OpenError::Format(_) => CaptureFailure::Failed,
                };
                diagnostics.record(CaptureDiagnostic::OpenFailed { error, failure });
                // A start given up meanwhile reports what is true; the session has let it go.
                job.feed.failed(failure);
                continue;
            }
        };
        if given_up() {
            release(source);
            job.feed.failed(CaptureFailure::Failed);
            continue;
        }
        if !source.raised_priority() {
            diagnostics.record(CaptureDiagnostic::PriorityNotRaised);
        }
        let feed = job.feed.started();
        record(source, &feed, &asked, clock, diagnostics);
        feed.end();
    }
}

fn release(mut source: Box<dyn RunningSource>) {
    source.stop();
    drop(source);
}

/// Runs one started capture until it is stopped or aborted, and releases its device.
fn record(
    mut source: Box<dyn RunningSource>,
    feed: &RecordingFeed,
    asked: &dyn Fn() -> Asked,
    clock: &impl Clock,
    diagnostics: &Diagnostics,
) {
    let given_up = || asked() == Asked::Abort;
    let mut converter = Converter::new(source.format());
    let mut run = CaptureRun::new(clock.now());
    let mut samples = Vec::new();
    let mut glitches = 0_u32;
    let mut broken = false;
    // Each pass looks at what was asked before it reads, so a stop or abort asked before the stream started is
    // seen at once, without waiting for a wake.
    loop {
        if given_up() {
            release(source);
            break;
        }
        let now = clock.now();
        if asked() == Asked::Stop {
            if !broken {
                let mut pass =
                    Pass::new(&mut converter, &mut samples, &mut run, &mut glitches, now);
                // A failed read while stopping only ends the drain.
                let _ = source.drain(&mut |packet, lost| pass.packet(packet, lost, diagnostics));
            }
            source.stop();
            if !broken {
                let mut pass =
                    Pass::new(&mut converter, &mut samples, &mut run, &mut glitches, now);
                let _ = source.drain(&mut |packet, lost| pass.packet(packet, lost, diagnostics));
            }
            drop(source);
            converter.finish(&mut samples);
            if !samples.is_empty() && !given_up() {
                feed.audio(AudioChunk {
                    samples,
                    time: run.last_heard(),
                });
            }
            break;
        }
        if !broken {
            let mut pass = Pass::new(&mut converter, &mut samples, &mut run, &mut glitches, now);
            let read = source.drain(&mut |packet, lost| pass.packet(packet, lost, diagnostics));
            if let Err(code) = read {
                let outcome = read_outcome(code, source.device_active());
                diagnostics.record(CaptureDiagnostic::ReadFailed { code, outcome });
                broken = outcome != ReadOutcome::SkipPass;
                if let Some(report) = run.trouble(outcome) {
                    tell(feed, report);
                }
            }
            if !samples.is_empty() && !given_up() {
                feed.audio(AudioChunk {
                    samples: std::mem::take(&mut samples),
                    time: now,
                });
            }
        }
        if let Some(report) = run.check_stall(now) {
            tell(feed, report);
        }
        source.wait(WAKE_TIMEOUT);
    }
    if glitches > 0 {
        diagnostics.record(CaptureDiagnostic::Glitches { count: glitches });
    }
}

fn tell(feed: &RecordingFeed, report: RunReport) {
    match report {
        RunReport::Stalled => feed.stalled(),
        RunReport::Interrupted(_) => feed.interrupted(),
        RunReport::Failed(failure) => feed.failed(failure),
    }
}

/// One drain's worth of packets going through the converter.
struct Pass<'a> {
    converter: &'a mut Converter,
    samples: &'a mut Vec<f32>,
    run: &'a mut CaptureRun,
    glitches: &'a mut u32,
    now: Instant,
}

impl<'a> Pass<'a> {
    fn new(
        converter: &'a mut Converter,
        samples: &'a mut Vec<f32>,
        run: &'a mut CaptureRun,
        glitches: &'a mut u32,
        now: Instant,
    ) -> Self {
        Self {
            converter,
            samples,
            run,
            glitches,
            now,
        }
    }

    fn packet(&mut self, packet: Packet<'_>, lost: bool, diagnostics: &Diagnostics) {
        self.run.heard(self.now);
        if lost {
            *self.glitches = self.glitches.saturating_add(1);
        }
        if let Err(PacketError::PartialFrame { .. }) = self.converter.push(packet, self.samples) {
            diagnostics.record(CaptureDiagnostic::PacketRefused);
        }
    }
}
