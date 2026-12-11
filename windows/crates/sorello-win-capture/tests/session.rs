//! The adapter as `sorello-core`'s capture port: core's own runtime, over its test fakes for everything else,
//! drives the capturer (on a fake device) through whole dictations.

mod support;

use std::time::{Duration, Instant};

use sorello_core::testkit::{
    DiagnosticLog, FakeInserter, FakeLevels, FakeRunLog, FakeSpeech, FakeView, LabelRules,
    LevelEvent, Timeline,
};
use std::sync::{Arc, Mutex, PoisonError};

use sorello_core::{
    AudioCapture, CaptureHandle, MicrophoneId, Ports, ReleaseOrigin, Runtime, SessionSettings,
    StartingFeed, Trigger,
};
use sorello_win_capture::Capturer;
use support::{Item, Plan, Rig, f32_bytes, float_format};

/// The capturer as core's capture port, shared with the test so that the test can drop it. Dropping it joins the
/// worker (nothing is stuck here, so well within its bound), so afterwards every report the worker made is in the
/// session's inbox and one pump settles the session. Nothing here depends on timing.
#[derive(Clone)]
struct SharedCapturer(Arc<Mutex<Option<Capturer>>>);

impl AudioCapture for SharedCapturer {
    fn start(
        &mut self,
        microphone: Option<&MicrophoneId>,
        feed: StartingFeed,
    ) -> Box<dyn CaptureHandle> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
            .expect("the capturer is alive")
            .start(microphone, feed)
    }
}

struct Session {
    runtime: Runtime,
    capturer: SharedCapturer,
    device: Rig,
    speech: FakeSpeech,
    levels: FakeLevels,
    diagnostics: DiagnosticLog,
    time: Timeline,
}

impl Session {
    fn over(device: &Rig) -> Self {
        let (speech, levels, diagnostics) =
            (FakeSpeech::new(), FakeLevels::new(), DiagnosticLog::new());
        let capturer = SharedCapturer(Arc::new(Mutex::new(Some(device.capturer()))));
        let ports = Ports {
            capture: Box::new(capturer.clone()),
            speech: Box::new(speech.clone()),
            inserter: Box::new(FakeInserter::new()),
            run_log: Box::new(FakeRunLog::new()),
            levels: Box::new(levels.clone()),
            view: Box::new(FakeView::new()),
        };
        let runtime = Runtime::new(
            ports,
            SessionSettings::new(),
            LabelRules::shared("v1"),
            diagnostics.diagnostics(),
        );
        Self {
            runtime,
            capturer,
            device: device.clone(),
            speech,
            levels,
            diagnostics,
            time: Timeline::new(),
        }
    }

    fn trigger(&mut self, trigger: Trigger, seconds: f64) {
        let at = self.time.at(seconds);
        self.runtime.trigger(trigger, at, at);
    }

    /// Pumps at `seconds` until `done`, since the capture's reports arrive from its own thread.
    fn pump_until(&mut self, seconds: f64, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.runtime.pump(self.time.at(seconds));
            if done(self) {
                return;
            }
            assert!(Instant::now() < deadline, "the session never got there");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Drops the capturer, which waits for its worker to finish (and so for every report it made), then pumps.
    fn settle_capturer(&mut self, seconds: f64) {
        drop(
            self.capturer
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
        assert!(
            !self
                .device
                .diagnostics
                .lines()
                .iter()
                .any(|line| line.contains("WorkerDetached")),
            "the worker was let go, so its reports may not all be in"
        );
        self.runtime.pump(self.time.at(seconds));
    }

    /// No handle was dropped without its report: the adapter's own mistakes would show here.
    fn assert_no_dropped_handles(&self) {
        for line in self.diagnostics.lines() {
            assert!(
                !line.contains("StartingFeed(") && !line.contains("RecordingFeed("),
                "dropped handle: {line}"
            );
        }
    }
}

#[test]
fn a_hold_dictation_records_through_the_adapter_and_its_stream_gets_every_sample() {
    let device = Rig::new();
    device.plan(Plan {
        format: float_format(48_000, 2),
        ..Plan::default()
    });
    let mut session = Session::over(&device);
    session.trigger(Trigger::HoldPressed, 0.0);
    device.until_waiting();
    for _ in 0..50 {
        device.queue(Item::Audio(f32_bytes(&[0.25; 960]), false));
        device.tick(Duration::from_millis(10));
    }
    session.pump_until(0.5, |s| {
        s.speech
            .stream(0)
            .is_some_and(|stream| stream.appended().len() >= 7_900)
    });
    session.trigger(Trigger::HoldReleased(ReleaseOrigin::KeyUp), 0.6);
    session.pump_until(0.6, |s| {
        s.speech
            .stream(0)
            .is_some_and(|stream| stream.finishes() == 1)
    });

    let appended = session.speech.stream(0).unwrap().appended();
    assert_eq!(appended.len(), 8_000, "0.5 s at 16 kHz, tail included");
    assert!(appended[100..7_900].iter().all(|s| (s - 0.25).abs() < 1e-4));
    assert_eq!(
        device.log(),
        ["open default#1", "stop default#1", "release default#1"]
    );
    let heard = session
        .levels
        .events()
        .iter()
        .filter(|event| matches!(event, LevelEvent::Heard { .. }))
        .count();
    assert!(heard >= 50, "one level update per chunk: {heard}");
    session.assert_no_dropped_handles();
}

#[test]
fn a_start_the_session_gives_up_on_reports_failed_on_its_feed_and_releases_the_device() {
    let device = Rig::new();
    device.plan(Plan {
        open_gate: true,
        ..Plan::default()
    });
    let mut session = Session::over(&device);
    session.trigger(Trigger::HoldPressed, 0.0);
    device.until_gated("open");
    // The session's start timer (3 s) discards the dictation and drops the handle while the open blocks.
    session.runtime.pump(session.time.at(3.0));
    device.release_gate();
    // The adapter answers on the feed it holds, after the device is released; nothing is recorded as a dropped
    // handle.
    session.settle_capturer(3.2);
    assert_eq!(
        device.log(),
        ["open default#1", "stop default#1", "release default#1"]
    );
    session.assert_no_dropped_handles();
}

#[test]
fn a_capture_dropped_while_recording_still_ends_its_feed() {
    let device = Rig::new();
    let mut session = Session::over(&device);
    session.trigger(Trigger::HoldPressed, 0.0);
    device.until_waiting();
    device.queue(Item::Audio(f32_bytes(&[0.5; 4_800]), false));
    device.tick(Duration::from_millis(300));
    session.pump_until(0.3, |s| {
        s.speech
            .stream(0)
            .is_some_and(|stream| !stream.appended().is_empty())
    });
    // Escape discards the recording: the runtime drops the handle, and the adapter ends the feed.
    session.trigger(Trigger::CancelPressed, 0.4);
    device.until_logged("release default#1");
    session.settle_capturer(0.5);
    assert_eq!(
        device.log(),
        ["open default#1", "stop default#1", "release default#1"]
    );
    session.assert_no_dropped_handles();
}
