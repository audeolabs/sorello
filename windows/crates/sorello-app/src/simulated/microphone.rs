//! The simulated microphone: plays queued samples in device-sized pieces, at once or in real time, and can be
//! denied or absent, slow to open, or slow to hand over its end.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use sorello_core::{
    AudioCapture, AudioChunk, CaptureFailure, CaptureHandle, MicrophoneId, StartingFeed,
};
use sorello_win_capture::InputDevice;

use super::{DEVICE_PIECE, MicrophoneAccess, Pace, Shared, Simulation};
use crate::platform::Microphones;

/// How often a capture thread looks at whether it has been stopped or dropped.
const POLL: Duration = Duration::from_millis(2);

/// How much sound one piece holds at 16 kHz: a real-time device hands one over this often.
const PIECE: Duration = Duration::from_millis(10);

/// How long a real-time capture that started at `started` and has handed over `sent` pieces waits at `now` before
/// the next: until that piece is due, or not at all when it is already due. Pacing by deadline, not by sleeping a
/// piece's length after each, keeps the pieces to the clock when the system wakes the thread late (a busy machine,
/// or macOS throttling an app in the background): every piece already due is handed over at once.
fn pace_wait(started: Instant, sent: u32, now: Instant) -> Duration {
    (started + PIECE * sent).saturating_duration_since(now)
}

impl Simulation {
    /// The next capture plays `samples`, then (at real-time pace) silence until it stops. Captures with nothing
    /// queued play silence.
    pub fn speak(&self, samples: Vec<f32>) {
        let mut state = self.microphone.lock();
        state.queued.push_back(samples);
        state.heard_all = false;
    }

    /// How the microphone delivers.
    pub fn set_pace(&self, pace: Pace) {
        self.microphone.lock().pace = pace;
    }

    /// What the microphone does when a capture starts.
    pub fn set_microphone(&self, access: MicrophoneAccess) {
        self.microphone.lock().access = access;
    }

    /// Captures started from now on take `delay` to open, as a slow device does. Like an audio client's, an open in
    /// progress cannot be interrupted: a capture dropped meanwhile reports its failure, and its thread ends, only
    /// once the open returns. `Duration::ZERO` (the default) opens at once.
    pub fn slow_opens(&self, delay: Duration) {
        self.microphone.lock().open_delay = delay;
    }

    /// Captures started from now on hand over their end `time` after they are stopped, as a device delivering its
    /// last buffers does. A capture dropped meanwhile ends at once. `Duration::ZERO` (the default) ends at once.
    pub fn slow_drains(&self, time: Duration) {
        self.microphone.lock().drain = time;
    }

    /// Waits, at most `limit`, until every sample queued with [`Simulation::speak`] has been handed to a capture's
    /// feed. True when it has.
    pub fn wait_heard(&self, limit: Duration) -> bool {
        self.microphone.wait(limit, |state| state.heard_all)
    }

    /// Waits, at most `limit`, until a capture has been asked for and is still opening. True when one is.
    pub fn wait_opening(&self, limit: Duration) -> bool {
        self.microphone.wait(limit, |state| state.opening > 0)
    }

    /// Waits, at most `limit`, until no capture is open: every handle the session was given has been dropped and its
    /// thread has ended. True when none is.
    pub fn wait_microphone_closed(&self, limit: Duration) -> bool {
        self.microphone.wait(limit, |state| state.open == 0)
    }
}

pub(super) struct MicrophoneState {
    access: MicrophoneAccess,
    pace: Pace,
    queued: VecDeque<Vec<f32>>,
    heard_all: bool,
    open_delay: Duration,
    drain: Duration,
    /// Captures asked for whose open has not returned.
    opening: usize,
    /// Captures asked for whose thread has not ended.
    open: usize,
}

impl MicrophoneState {
    /// A microphone that is allowed, plays everything at once, opens and ends at once, and has nothing queued.
    pub(super) fn new() -> Self {
        Self {
            access: MicrophoneAccess::Allowed,
            pace: Pace::Immediate,
            queued: VecDeque::new(),
            heard_all: true,
            open_delay: Duration::ZERO,
            drain: Duration::ZERO,
            opening: 0,
            open: 0,
        }
    }
}

pub(super) struct SimulatedMicrophone(pub(super) Arc<Shared<MicrophoneState>>);

/// One simulated capture: `stop` finishes it, dropping it aborts it.
struct SimulatedCapture {
    stop: Arc<AtomicBool>,
    abort: Arc<AtomicBool>,
}

/// How one capture behaves, fixed when it starts.
struct Device {
    access: MicrophoneAccess,
    pace: Pace,
    open_delay: Duration,
    drain: Duration,
}

impl AudioCapture for SimulatedMicrophone {
    fn start(
        &mut self,
        _microphone: Option<&MicrophoneId>,
        feed: StartingFeed,
    ) -> Box<dyn CaptureHandle> {
        let stop = Arc::new(AtomicBool::new(false));
        let abort = Arc::new(AtomicBool::new(false));
        let (device, samples) = {
            let mut state = self.0.lock();
            state.open += 1;
            state.opening += 1;
            let device = Device {
                access: state.access,
                pace: state.pace,
                open_delay: state.open_delay,
                drain: state.drain,
            };
            (device, state.queued.pop_front())
        };
        self.0.changed.notify_all();
        let shared = Arc::clone(&self.0);
        let (thread_stop, thread_abort) = (Arc::clone(&stop), Arc::clone(&abort));
        let spawned = thread::Builder::new()
            .name("simulated-capture".into())
            .spawn(move || {
                capture(&device, samples, feed, &thread_stop, &thread_abort, &shared);
                shared.change(|state| state.open -= 1);
            });
        if spawned.is_err() {
            // The feed went with the closure, unreported: the session records the adapter's mistake.
            self.0.change(|state| {
                state.open -= 1;
                state.opening -= 1;
            });
        }
        Box::new(SimulatedCapture { stop, abort })
    }
}

/// The capture thread: opens, plays the samples in pieces at the device's pace, and ends when stopped (after the
/// device's drain) or aborted.
fn capture(
    device: &Device,
    samples: Option<Vec<f32>>,
    feed: StartingFeed,
    stop: &AtomicBool,
    abort: &AtomicBool,
    shared: &Shared<MicrophoneState>,
) {
    // Not interruptible, as an audio client's open is not.
    thread::sleep(device.open_delay);
    shared.change(|state| state.opening -= 1);
    match device.access {
        MicrophoneAccess::Allowed => {}
        MicrophoneAccess::Denied => return feed.failed(CaptureFailure::AccessDenied),
        MicrophoneAccess::Absent => return feed.failed(CaptureFailure::DeviceUnavailable),
    }
    if abort.load(Ordering::Acquire) {
        return feed.failed(CaptureFailure::Failed);
    }
    let recording = feed.started();
    let samples = samples.unwrap_or_default();
    let mut pieces = samples.chunks(DEVICE_PIECE);
    let silence = [0.0_f32; DEVICE_PIECE];
    let started = Instant::now();
    let mut sent: u32 = 0;
    loop {
        if abort.load(Ordering::Acquire) {
            return recording.end();
        }
        if stop.load(Ordering::Acquire) {
            break;
        }
        match pieces.next() {
            Some(piece) => recording.audio(AudioChunk {
                samples: piece.to_vec(),
                time: Instant::now(),
            }),
            None => {
                shared.change(|state| state.heard_all = state.queued.is_empty());
                if device.pace == Pace::Immediate {
                    // Nothing more until it stops.
                    while !stop.load(Ordering::Acquire) && !abort.load(Ordering::Acquire) {
                        thread::sleep(POLL);
                    }
                    continue;
                }
                recording.audio(AudioChunk {
                    samples: silence.to_vec(),
                    time: Instant::now(),
                });
            }
        }
        if device.pace == Pace::RealTime {
            sent = sent.saturating_add(1);
            thread::sleep(pace_wait(started, sent, Instant::now()));
        }
    }
    // Stopped: the end comes after the drain, or at once if the capture is dropped meanwhile.
    let drained = Instant::now() + device.drain;
    while Instant::now() < drained && !abort.load(Ordering::Acquire) {
        thread::sleep(POLL);
    }
    recording.end();
}

impl CaptureHandle for SimulatedCapture {
    fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl Drop for SimulatedCapture {
    fn drop(&mut self) {
        self.abort.store(true, Ordering::Release);
    }
}

/// One microphone, the default, which never changes.
pub(super) struct SimulatedDevices;

impl Microphones for SimulatedDevices {
    fn watch(&mut self, mut on_list: Box<dyn FnMut(Vec<InputDevice>) + Send>) -> bool {
        on_list(vec![InputDevice {
            id: "simulated-microphone".to_owned(),
            endpoint_id: "simulated-microphone".to_owned(),
            name: "Simulated Microphone".to_owned(),
            is_default: true,
        }]);
        true
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{PIECE, pace_wait};

    /// When each piece is handed over, in milliseconds since the capture started, up to `until`, by a capture loop
    /// whose thread sleeps each wait it is given and wakes `late` after it should.
    fn handed_over(late: u64, until: u64) -> Vec<u64> {
        let started = Instant::now();
        let (mut now, mut sent, mut times) = (0, 0, Vec::new());
        while now <= until {
            times.push(now);
            sent += 1;
            let wait = pace_wait(started, sent, started + Duration::from_millis(now));
            if !wait.is_zero() {
                now += wait.as_millis() as u64 + late;
            }
        }
        times
    }

    #[test]
    fn on_time_a_piece_every_ten_milliseconds() {
        let started = Instant::now();
        assert_eq!(pace_wait(started, 1, started), PIECE);
        assert_eq!(
            pace_wait(started, 1, started + Duration::from_millis(4)),
            Duration::from_millis(6)
        );
        assert_eq!(handed_over(0, 30), vec![0, 10, 20, 30]);
    }

    #[test]
    fn late_wakes_still_hand_over_every_piece_due() {
        // A thread that wakes 150 ms late each time (macOS throttling a background app was measured at that): by
        // 1 s it has handed over every piece due by its last wake, all of them pieces already due, never one early.
        let times = handed_over(150, 1_000);
        let last_wake = *times.last().unwrap();
        assert!(
            last_wake > 1_000 - 160,
            "the last wake came at {last_wake} ms"
        );
        assert_eq!(times.len() as u64, last_wake / 10 + 1, "{times:?}");
        // Sleeping a piece's length after each, as before, would have handed over 7.
        assert!(times.len() > 80);
    }
}
