//! A fake microphone for the capture worker, run in lockstep with the test.
//!
//! The worker runs on its own thread as in the app. Every wait it makes goes through the fake source, which blocks
//! until the test grants a tick (advancing the manual clock) or the worker is woken. The test then waits until
//! the worker is back in its wait, so each tick is one whole pass of the loop and nothing depends on timing.
//!
//! The worker reports to real `sorello-core` feeds, made by the core's testkit (`capture_feed`); their probes are
//! what the tests read. A report is in its probe before the worker goes back to its wait.

#![allow(dead_code)]

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use sorello_core::testkit::{DiagnosticLog, FeedProbe, FeedReport, capture_feed};
use sorello_core::{AudioChunk, CaptureFailure, StartingFeed};
use sorello_win_capture::{
    Capturer, Clock, MixFormat, OpenError, OpenSource, Packet, RunningSource,
    WAVE_FORMAT_IEEE_FLOAT, WAVE_FORMAT_PCM, Waker, WaveFormatFields,
};

/// How long the test waits for the worker before failing. Never reached when things work.
const PATIENCE: Duration = Duration::from_secs(10);

/// What the device has to give on the next drain.
#[derive(Clone, Debug)]
pub enum Item {
    /// A packet's bytes, and whether it is flagged as a discontinuity.
    Audio(Vec<u8>, bool),
    /// A silent packet of this many frames.
    Silent(u32),
    /// The drain fails with this HRESULT here.
    Error(i32),
}

/// What one capture's feed reported, as its probe heard it.
#[derive(Clone, PartialEq, Debug)]
pub enum Event {
    Started,
    StartFailed(CaptureFailure),
    Audio(AudioChunk),
    Stalled,
    Interrupted,
    Failed(CaptureFailure),
    End,
    /// The feed was dropped without its report: the worker's mistake.
    Dropped,
}

/// How the next open goes.
#[derive(Clone, Debug)]
pub struct Plan {
    pub error: Option<OpenError>,
    pub open_gate: bool,
    pub stop_gate: bool,
    pub format: MixFormat,
    pub priority: bool,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            error: None,
            open_gate: false,
            stop_gate: false,
            format: float_format(16_000, 1),
            priority: true,
        }
    }
}

pub fn float_format(rate: u32, channels: u16) -> MixFormat {
    MixFormat::from_fields(&WaveFormatFields {
        tag: WAVE_FORMAT_IEEE_FLOAT,
        channels,
        samples_per_sec: rate,
        block_align: channels * 4,
        bits_per_sample: 32,
        extensible: None,
    })
    .unwrap()
}

pub fn int16_format(rate: u32, channels: u16) -> MixFormat {
    MixFormat::from_fields(&WaveFormatFields {
        tag: WAVE_FORMAT_PCM,
        channels,
        samples_per_sec: rate,
        block_align: channels * 2,
        bits_per_sample: 16,
        extensible: None,
    })
    .unwrap()
}

/// Little-endian f32 bytes of these interleaved samples.
pub fn f32_bytes(samples: &[f32]) -> Vec<u8> {
    samples.iter().flat_map(|s| s.to_le_bytes()).collect()
}

#[derive(Debug)]
struct State {
    clock: Instant,
    woken: bool,
    ticks: VecDeque<Duration>,
    waiting: bool,
    waits: u64,
    timeouts: Vec<Duration>,
    queued: VecDeque<Item>,
    device_active: bool,
    plans: VecDeque<Plan>,
    opens: u32,
    gated: Option<String>,
    releases: u64,
    log: Vec<String>,
    probes: Vec<(String, FeedProbe)>,
    /// How many reports every feed had made when each source was released, in release order.
    release_marks: Vec<usize>,
}

impl State {
    /// What `name`'s feed reported, in order. A `failed` before `started` is the start failing.
    fn events(&self, name: &str) -> Vec<Event> {
        let mut started = false;
        self.probes
            .iter()
            .filter(|(who, _)| who == name)
            .flat_map(|(_, probe)| probe.reports())
            .map(|report| match report {
                FeedReport::Started => {
                    started = true;
                    Event::Started
                }
                FeedReport::Failed(failure) if started => Event::Failed(failure),
                FeedReport::Failed(failure) => Event::StartFailed(failure),
                FeedReport::Audio(chunk) => Event::Audio(chunk),
                FeedReport::Stalled => Event::Stalled,
                FeedReport::Interrupted => Event::Interrupted,
                FeedReport::Ended => Event::End,
                FeedReport::Dropped => Event::Dropped,
            })
            .collect()
    }

    fn reports_made(&self) -> usize {
        self.probes
            .iter()
            .map(|(_, probe)| probe.reports().len())
            .sum()
    }
}

type Shared = Arc<(Mutex<State>, Condvar)>;

fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared.0.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits until `done` holds. The fake's own changes wake it at once; a feed's report (which reaches its probe, not
/// this state) is seen within a millisecond. Only `PATIENCE` running out ends the wait otherwise, as a failure.
fn wait_until(shared: &Shared, mut done: impl FnMut(&State) -> bool) -> MutexGuard<'_, State> {
    let deadline = Instant::now() + PATIENCE;
    let mut state = lock(shared);
    while !done(&state) {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "the worker did not get there: {state:#?}");
        state = shared
            .1
            .wait_timeout(state, left.min(Duration::from_millis(1)))
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
    state
}

/// The test's side of the fake.
#[derive(Clone)]
pub struct Rig {
    shared: Shared,
    pub origin: Instant,
    pub diagnostics: DiagnosticLog,
}

impl Rig {
    pub fn new() -> Self {
        let origin = Instant::now();
        let state = State {
            clock: origin,
            woken: false,
            ticks: VecDeque::new(),
            waiting: false,
            waits: 0,
            timeouts: Vec::new(),
            queued: VecDeque::new(),
            device_active: true,
            plans: VecDeque::new(),
            opens: 0,
            gated: None,
            releases: 0,
            log: Vec::new(),
            probes: Vec::new(),
            release_marks: Vec::new(),
        };
        Self {
            shared: Arc::new((Mutex::new(state), Condvar::new())),
            origin,
            diagnostics: DiagnosticLog::new(),
        }
    }

    /// A capturer over this fake.
    pub fn capturer(&self) -> Capturer {
        let opener = FakeOpener {
            shared: Arc::clone(&self.shared),
        };
        Capturer::new(
            Arc::new(FakeWaker(Arc::clone(&self.shared))),
            move || opener,
            FakeClock(Arc::clone(&self.shared)),
            self.diagnostics.diagnostics(),
        )
    }

    /// A real feed whose reports the rig reads under `name`.
    pub fn feed(&self, name: &str) -> StartingFeed {
        let (feed, probe) = capture_feed();
        lock(&self.shared).probes.push((name.to_owned(), probe));
        feed
    }

    pub fn plan(&self, plan: Plan) {
        lock(&self.shared).plans.push_back(plan);
    }

    pub fn queue(&self, item: Item) {
        lock(&self.shared).queued.push_back(item);
    }

    pub fn set_device_active(&self, active: bool) {
        lock(&self.shared).device_active = active;
    }

    /// The manual clock's time, as seconds since the origin.
    pub fn seconds(&self, at: Instant) -> f64 {
        at.duration_since(self.origin).as_secs_f64()
    }

    /// Waits until the worker is blocked in a source's wait.
    pub fn until_waiting(&self) {
        drop(wait_until(&self.shared, |state| state.waiting));
    }

    /// One pass of the worker's loop, after `advance` of the manual clock. Returns once the worker is back in its
    /// wait.
    pub fn tick(&self, advance: Duration) {
        let before = {
            let mut state = lock(&self.shared);
            assert!(state.waiting, "tick while the worker is not waiting");
            state.ticks.push_back(advance);
            self.shared.1.notify_all();
            state.waits
        };
        drop(wait_until(&self.shared, |state| {
            state.waits > before && state.waiting
        }));
    }

    /// Waits until a gate (`"open"` or `"stop"`) holds the worker.
    pub fn until_gated(&self, which: &str) {
        drop(wait_until(&self.shared, |state| {
            state.gated.as_deref() == Some(which)
        }));
    }

    pub fn release_gate(&self) {
        let mut state = lock(&self.shared);
        state.gated = None;
        state.releases += 1;
        self.shared.1.notify_all();
    }

    /// Waits until `name`'s feed has reported an event that `wanted` accepts.
    pub fn until_event(&self, name: &str, wanted: fn(&Event) -> bool) {
        drop(wait_until(&self.shared, |state| {
            state.events(name).iter().any(wanted)
        }));
    }

    pub fn until_logged(&self, line: &str) {
        drop(wait_until(&self.shared, |state| {
            state.log.iter().any(|l| l == line)
        }));
    }

    /// For each release of a source, in order, how many reports (of every feed) had been made by then.
    pub fn release_marks(&self) -> Vec<usize> {
        lock(&self.shared).release_marks.clone()
    }

    /// Where the last event of `name` that matches `wanted` stands among that feed's events.
    pub fn last_position(&self, name: &str, wanted: fn(&Event) -> bool) -> Option<usize> {
        lock(&self.shared).events(name).iter().rposition(wanted)
    }

    pub fn log(&self) -> Vec<String> {
        lock(&self.shared).log.clone()
    }

    pub fn events(&self, name: &str) -> Vec<Event> {
        lock(&self.shared).events(name)
    }

    /// Every event but the audio.
    pub fn reports(&self, name: &str) -> Vec<Event> {
        self.events(name)
            .into_iter()
            .filter(|event| !matches!(event, Event::Audio(_)))
            .collect()
    }

    pub fn chunks(&self, name: &str) -> Vec<AudioChunk> {
        self.events(name)
            .into_iter()
            .filter_map(|event| match event {
                Event::Audio(chunk) => Some(chunk),
                _ => None,
            })
            .collect()
    }

    pub fn samples(&self, name: &str) -> Vec<f32> {
        self.chunks(name)
            .into_iter()
            .flat_map(|chunk| chunk.samples)
            .collect()
    }

    pub fn timeouts(&self) -> Vec<Duration> {
        lock(&self.shared).timeouts.clone()
    }
}

struct FakeWaker(Shared);

impl Waker for FakeWaker {
    fn wake(&self) {
        lock(&self.0).woken = true;
        self.0.1.notify_all();
    }
}

struct FakeClock(Shared);

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        lock(&self.0).clock
    }
}

struct FakeOpener {
    shared: Shared,
}

impl FakeOpener {
    fn gate(&self, which: &str) {
        let before = {
            let mut state = lock(&self.shared);
            state.gated = Some(which.to_owned());
            self.shared.1.notify_all();
            state.releases
        };
        drop(wait_until(&self.shared, |state| state.releases > before));
    }
}

impl OpenSource for FakeOpener {
    fn open(&mut self, chosen_id: Option<&str>) -> Result<Box<dyn RunningSource>, OpenError> {
        let (plan, name) = {
            let mut state = lock(&self.shared);
            // The real wake event is shared by every capture, and a wake left over from the last one costs the
            // next one a spurious pass. Here it would cost a pass the test did not ask for, so it starts afresh.
            state.woken = false;
            state.opens += 1;
            let plan = state.plans.pop_front().unwrap_or_default();
            let name = format!("{}#{}", chosen_id.unwrap_or("default"), state.opens);
            state.log.push(format!("open {name}"));
            (plan, name)
        };
        if plan.open_gate {
            self.gate("open");
        }
        if let Some(error) = plan.error {
            return Err(error);
        }
        Ok(Box::new(FakeSource {
            opener: FakeOpener {
                shared: Arc::clone(&self.shared),
            },
            name,
            plan,
        }))
    }
}

struct FakeSource {
    opener: FakeOpener,
    name: String,
    plan: Plan,
}

impl RunningSource for FakeSource {
    fn format(&self) -> MixFormat {
        self.plan.format
    }

    fn raised_priority(&self) -> bool {
        self.plan.priority
    }

    fn wait(&mut self, timeout: Duration) {
        let shared = &self.opener.shared;
        let mut state = lock(shared);
        state.timeouts.push(timeout);
        state.waits += 1;
        state.waiting = true;
        shared.1.notify_all();
        loop {
            if state.woken {
                state.woken = false;
                break;
            }
            if let Some(advance) = state.ticks.pop_front() {
                state.clock += advance;
                break;
            }
            state = shared.1.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        state.waiting = false;
        shared.1.notify_all();
    }

    fn drain(&mut self, each: &mut dyn FnMut(Packet<'_>, bool)) -> Result<(), i32> {
        let mut items = Vec::new();
        {
            let mut state = lock(&self.opener.shared);
            while let Some(item) = state.queued.pop_front() {
                let error = matches!(item, Item::Error(_));
                items.push(item);
                if error {
                    break;
                }
            }
        }
        for item in items {
            match item {
                Item::Audio(bytes, lost) => each(Packet::Audio(&bytes), lost),
                Item::Silent(frames) => each(Packet::Silent { frames }, false),
                Item::Error(code) => return Err(code),
            }
        }
        Ok(())
    }

    fn device_active(&self) -> bool {
        lock(&self.opener.shared).device_active
    }

    fn stop(&mut self) {
        lock(&self.opener.shared)
            .log
            .push(format!("stop {}", self.name));
        if self.plan.stop_gate {
            self.opener.gate("stop");
        }
    }
}

impl Drop for FakeSource {
    fn drop(&mut self) {
        let mut state = lock(&self.opener.shared);
        let heard = state.reports_made();
        state.release_marks.push(heard);
        state.log.push(format!("release {}", self.name));
        drop(state);
        self.opener.shared.1.notify_all();
    }
}
