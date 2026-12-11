//! The capture worker with a fake device: what a capture reports, in what order, and when the device is
//! released. Carries over the Mac's `MicrophoneCaptureTests` where the Windows contract keeps them.

mod support;

use std::time::Duration;

use sorello_core::timing::PORT_RELEASE;
use sorello_core::{AudioCapture, CaptureFailure, MicrophoneId};
use sorello_win_capture::{
    AUDCLNT_E_BUFFER_OPERATION_PENDING, AUDCLNT_E_DEVICE_INVALIDATED,
    AUDCLNT_E_RESOURCES_INVALIDATED, AUDCLNT_E_SERVICE_NOT_RUNNING, CaptureDiagnostic,
    E_ACCESSDENIED, FormatError, Interruption, NOT_FOUND, OpenError, OpenStep, ReadOutcome,
    STALL_AFTER, WAKE_TIMEOUT,
};
use support::{Event, Item, Plan, Rig, f32_bytes, float_format, int16_format};

const TEN_MS: Duration = Duration::from_millis(10);

fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

/// `frames` frames of a 440 Hz sine at 0.5 in `channels` identical channels, starting at frame `start`.
fn tone(rate: u32, channels: u16, start: usize, frames: usize) -> Vec<u8> {
    let mut samples = Vec::with_capacity(frames * usize::from(channels));
    for n in start..start + frames {
        let value =
            (0.5 * (2.0 * std::f64::consts::PI * 440.0 * n as f64 / f64::from(rate)).sin()) as f32;
        samples.extend(std::iter::repeat_n(value, usize::from(channels)));
    }
    f32_bytes(&samples)
}

fn is_end(event: &Event) -> bool {
    matches!(event, Event::End)
}

fn is_start_failed(event: &Event) -> bool {
    matches!(event, Event::StartFailed(_))
}

#[test]
fn packets_become_16_khz_chunks_stamped_at_each_wake_and_stop_delivers_the_tail() {
    let rig = Rig::new();
    rig.plan(Plan {
        format: float_format(48_000, 2),
        ..Plan::default()
    });
    let mut capturer = rig.capturer();
    let mut capture = capturer.start(None, rig.feed("a"));
    rig.until_waiting();
    // One second in 10 ms packets, one packet per wake.
    for packet in 0..100 {
        rig.queue(Item::Audio(tone(48_000, 2, packet * 480, 480), false));
        rig.tick(TEN_MS);
    }
    capture.stop();
    rig.until_event("a", is_end);

    let chunks = rig.chunks("a");
    let total: usize = chunks.iter().map(|chunk| chunk.samples.len()).sum();
    assert_eq!(total, 16_000, "ceil(48 000 · 16 000 / 48 000)");
    // Every wake that read audio delivered one chunk, stamped with the clock at that wake.
    let times: Vec<f64> = chunks.iter().map(|chunk| rig.seconds(chunk.time)).collect();
    for (index, time) in times.iter().take(100).enumerate() {
        assert!(
            (time - (index + 1) as f64 * 0.01).abs() < 1e-9,
            "chunk {index} at {time}"
        );
    }
    // The tail comes last, stamped with when the last packet was heard.
    assert_eq!(chunks.len(), 101);
    assert!((times[100] - 1.0).abs() < 1e-9);
    assert_eq!(rig.reports("a"), [Event::Started, Event::End]);
    assert_eq!(
        rig.log(),
        ["open default#1", "stop default#1", "release default#1"]
    );
    // The stream is the identity at 16 kHz mono and the converter keeps the level of a 440 Hz tone.
    let peak = rig
        .samples("a")
        .iter()
        .fold(0.0_f32, |peak, s| peak.max(s.abs()));
    assert!((peak - 0.5).abs() < 0.01, "peak {peak}");
}

#[test]
fn the_worker_waits_at_most_100_ms_at_a_time() {
    let rig = Rig::new();
    let mut capturer = rig.capturer();
    let mut capture = capturer.start(None, rig.feed("a"));
    rig.until_waiting();
    rig.tick(WAKE_TIMEOUT);
    capture.stop();
    rig.until_event("a", is_end);
    assert_eq!(WAKE_TIMEOUT, ms(100));
    assert!(
        rig.timeouts()
            .iter()
            .all(|timeout| *timeout == WAKE_TIMEOUT)
    );
}

#[test]
fn stop_drains_what_the_device_still_has_before_and_after_stopping_it() {
    let rig = Rig::new();
    let mut capturer = rig.capturer();
    let mut capture = capturer.start(None, rig.feed("a"));
    rig.until_waiting();
    rig.queue(Item::Audio(f32_bytes(&[0.25; 160]), false));
    capture.stop();
    rig.until_event("a", is_end);
    assert_eq!(rig.samples("a"), vec![0.25; 160]);
}

#[test]
fn stop_releases_the_device_before_it_delivers_the_tail_and_ends() {
    let rig = Rig::new();
    rig.plan(Plan {
        format: float_format(48_000, 1),
        ..Plan::default()
    });
    let mut capturer = rig.capturer();
    let mut capture = capturer.start(None, rig.feed("a"));
    rig.until_waiting();
    // Read only by the stop's drain, so the last chunk is that packet and the converter's tail together.
    rig.queue(Item::Audio(tone(48_000, 1, 0, 480), false));
    capture.stop();
    rig.until_event("a", is_end);
    let tail = rig
        .last_position("a", |event| matches!(event, Event::Audio(_)))
        .expect("the stop delivers the tail");
    assert_eq!(
        rig.release_marks(),
        [tail],
        "the device is released before the tail is delivered, and once"
    );
}

#[test]
fn stop_is_safe_to_call_twice_and_the_device_is_released_once() {
    let rig = Rig::new();
    let mut capturer = rig.capturer();
    let mut capture = capturer.start(Some(&MicrophoneId::new("usb")), rig.feed("a"));
    capture.stop();
    capture.stop();
    rig.until_event("a", is_end);
    drop(capture);
    drop(capturer);
    assert_eq!(rig.log(), ["open usb#1", "stop usb#1", "release usb#1"]);
    assert_eq!(rig.reports("a"), [Event::Started, Event::End]);
}

#[test]
fn abort_delivers_nothing_more_releases_without_a_drain_and_ends() {
    let rig = Rig::new();
    let mut capturer = rig.capturer();
    let capture = capturer.start(None, rig.feed("a"));
    rig.until_waiting();
    rig.queue(Item::Audio(f32_bytes(&[0.5; 1_600]), false));
    rig.tick(ms(100));
    rig.queue(Item::Audio(f32_bytes(&[0.5; 1_600]), false));
    drop(capture);
    rig.until_event("a", is_end);
    assert_eq!(
        rig.samples("a").len(),
        1_600,
        "the second packet was never read"
    );
    assert_eq!(rig.reports("a"), [Event::Started, Event::End]);
    assert_eq!(
        rig.log(),
        ["open default#1", "stop default#1", "release default#1"]
    );
}

#[test]
fn abort_wins_over_a_stop_in_progress_and_the_tail_is_dropped() {
    let rig = Rig::new();
    rig.plan(Plan {
        stop_gate: true,
        format: float_format(48_000, 1),
        ..Plan::default()
    });
    let mut capturer = rig.capturer();
    let mut capture = capturer.start(None, rig.feed("a"));
    rig.until_waiting();
    rig.queue(Item::Audio(tone(48_000, 1, 0, 4_800), false));
    rig.tick(ms(100));
    let delivered = rig.samples("a").len();
    assert!(delivered > 0);
    capture.stop();
    rig.until_gated("stop");
    drop(capture);
    rig.release_gate();
    rig.until_event("a", is_end);
    assert_eq!(
        rig.samples("a").len(),
        delivered,
        "the converter's tail is discarded"
    );
    assert_eq!(rig.reports("a"), [Event::Started, Event::End]);
    assert_eq!(
        rig.log(),
        ["open default#1", "stop default#1", "release default#1"]
    );
}

#[test]
fn a_capture_that_hears_nothing_for_2_s_reports_stalled_once_and_keeps_running() {
    let rig = Rig::new();
    let mut capturer = rig.capturer();
    let mut capture = capturer.start(None, rig.feed("a"));
    rig.until_waiting();
    rig.tick(ms(1_500));
    rig.queue(Item::Audio(f32_bytes(&[0.1; 160]), false));
    rig.tick(ms(100));
    // 1.6 s: the packet resets the stall clock.
    rig.tick(ms(1_500));
    assert_eq!(
        rig.reports("a"),
        [Event::Started],
        "1.5 s after the last packet"
    );
    rig.tick(ms(499));
    assert_eq!(
        rig.reports("a"),
        [Event::Started],
        "1.999 s after the last packet"
    );
    rig.tick(ms(1));
    assert_eq!(
        rig.reports("a"),
        [Event::Started, Event::Stalled],
        "2 s after the last packet"
    );
    rig.tick(ms(10_000));
    rig.queue(Item::Audio(f32_bytes(&[0.1; 160]), false));
    rig.tick(ms(100));
    rig.tick(ms(10_000));
    capture.stop();
    rig.until_event("a", is_end);
    assert_eq!(
        rig.reports("a"),
        [Event::Started, Event::Stalled, Event::End]
    );
    assert_eq!(rig.samples("a").len(), 320);
    assert_eq!(STALL_AFTER, ms(2_000));
}

#[test]
fn the_stall_clock_starts_when_the_stream_starts() {
    let rig = Rig::new();
    let mut capturer = rig.capturer();
    let mut capture = capturer.start(None, rig.feed("a"));
    rig.until_waiting();
    rig.tick(ms(1_999));
    assert_eq!(rig.reports("a"), [Event::Started]);
    rig.tick(ms(1));
    assert_eq!(rig.reports("a"), [Event::Started, Event::Stalled]);
    capture.stop();
    rig.until_event("a", is_end);
}

#[test]
fn a_silent_packet_is_audio_of_zeros_whatever_its_bytes_and_it_counts_as_heard() {
    let rig = Rig::new();
    let mut capturer = rig.capturer();
    let mut capture = capturer.start(None, rig.feed("a"));
    rig.until_waiting();
    for _ in 0..30 {
        rig.queue(Item::Silent(160));
        rig.tick(ms(100));
    }
    capture.stop();
    rig.until_event("a", is_end);
    assert_eq!(
        rig.reports("a"),
        [Event::Started, Event::End],
        "3 s of silent packets is no stall"
    );
    assert_eq!(rig.samples("a"), vec![0.0; 30 * 160]);
}

#[test]
fn a_removed_device_is_reported_once_and_the_capture_keeps_what_it_has_until_stopped() {
    let rig = Rig::new();
    let mut capturer = rig.capturer();
    let mut capture = capturer.start(None, rig.feed("a"));
    rig.until_waiting();
    rig.queue(Item::Audio(f32_bytes(&[0.1; 160]), false));
    rig.queue(Item::Error(AUDCLNT_E_DEVICE_INVALIDATED));
    rig.queue(Item::Audio(f32_bytes(&[0.2; 160]), false));
    rig.queue(Item::Error(AUDCLNT_E_SERVICE_NOT_RUNNING));
    rig.set_device_active(false);
    rig.tick(ms(100));
    rig.tick(ms(100));
    // A broken stream is not read again and does not stall.
    rig.tick(ms(5_000));
    capture.stop();
    rig.until_event("a", is_end);
    assert_eq!(
        rig.reports("a"),
        [Event::Started, Event::Interrupted, Event::End]
    );
    assert_eq!(rig.samples("a"), vec![0.1; 160]);
    assert_eq!(
        rig.log(),
        ["open default#1", "stop default#1", "release default#1"]
    );
    let diagnostic = format!(
        "{:?}",
        CaptureDiagnostic::ReadFailed {
            code: AUDCLNT_E_DEVICE_INVALIDATED,
            outcome: ReadOutcome::Interrupted(Interruption::DeviceRemoved),
        }
    );
    assert!(rig.diagnostics.lines().contains(&diagnostic));
}

#[test]
fn a_closed_stream_with_the_device_still_there_is_an_interruption_too() {
    for code in [
        AUDCLNT_E_DEVICE_INVALIDATED,
        AUDCLNT_E_RESOURCES_INVALIDATED,
        AUDCLNT_E_SERVICE_NOT_RUNNING,
    ] {
        let rig = Rig::new();
        let mut capturer = rig.capturer();
        let mut capture = capturer.start(None, rig.feed("a"));
        rig.until_waiting();
        rig.queue(Item::Error(code));
        rig.tick(ms(100));
        capture.stop();
        rig.until_event("a", is_end);
        assert_eq!(
            rig.reports("a"),
            [Event::Started, Event::Interrupted, Event::End]
        );
        let diagnostic = format!(
            "{:?}",
            CaptureDiagnostic::ReadFailed {
                code,
                outcome: ReadOutcome::Interrupted(Interruption::StreamClosed),
            }
        );
        assert!(rig.diagnostics.lines().contains(&diagnostic), "{code:#x}");
    }
}

#[test]
fn other_read_failures_fail_the_capture_once() {
    for (code, failure) in [
        (E_ACCESSDENIED, CaptureFailure::AccessDenied),
        (0x8000_4005_u32 as i32, CaptureFailure::Failed),
    ] {
        let rig = Rig::new();
        let mut capturer = rig.capturer();
        let mut capture = capturer.start(None, rig.feed("a"));
        rig.until_waiting();
        rig.queue(Item::Error(code));
        rig.tick(ms(100));
        capture.stop();
        rig.until_event("a", is_end);
        assert_eq!(
            rig.reports("a"),
            [Event::Started, Event::Failed(failure), Event::End]
        );
    }
}

#[test]
fn a_stream_reset_in_progress_skips_the_pass_and_the_next_one_reads() {
    let rig = Rig::new();
    let mut capturer = rig.capturer();
    let mut capture = capturer.start(None, rig.feed("a"));
    rig.until_waiting();
    rig.queue(Item::Error(AUDCLNT_E_BUFFER_OPERATION_PENDING));
    rig.tick(ms(100));
    rig.queue(Item::Audio(f32_bytes(&[0.3; 160]), false));
    rig.tick(ms(100));
    capture.stop();
    rig.until_event("a", is_end);
    assert_eq!(rig.reports("a"), [Event::Started, Event::End]);
    assert_eq!(rig.samples("a"), vec![0.3; 160]);
}

#[test]
fn a_discontinuity_is_converted_like_any_packet_and_counted() {
    let rig = Rig::new();
    let mut capturer = rig.capturer();
    let mut capture = capturer.start(None, rig.feed("a"));
    rig.until_waiting();
    rig.queue(Item::Audio(f32_bytes(&[0.1; 160]), true));
    rig.queue(Item::Audio(f32_bytes(&[0.2; 160]), false));
    rig.queue(Item::Audio(f32_bytes(&[0.3; 160]), true));
    rig.tick(ms(100));
    capture.stop();
    rig.until_event("a", is_end);
    assert_eq!(rig.reports("a"), [Event::Started, Event::End]);
    assert_eq!(
        rig.samples("a").len(),
        480,
        "nothing is inserted for the gap"
    );
    let glitches = format!("{:?}", CaptureDiagnostic::Glitches { count: 2 });
    assert!(rig.diagnostics.lines().contains(&glitches));
}

#[test]
fn a_packet_that_is_not_whole_frames_is_dropped_and_recorded() {
    let rig = Rig::new();
    rig.plan(Plan {
        format: int16_format(16_000, 2),
        ..Plan::default()
    });
    let mut capturer = rig.capturer();
    let mut capture = capturer.start(None, rig.feed("a"));
    rig.until_waiting();
    rig.queue(Item::Audio(vec![0; 6], false));
    rig.queue(Item::Audio(vec![0; 8], false));
    rig.tick(ms(100));
    capture.stop();
    rig.until_event("a", is_end);
    assert_eq!(rig.samples("a"), vec![0.0; 2]);
    let refused = format!("{:?}", CaptureDiagnostic::PacketRefused);
    assert!(rig.diagnostics.lines().contains(&refused));
}

#[test]
fn a_refused_priority_is_recorded_and_the_capture_runs() {
    let rig = Rig::new();
    rig.plan(Plan {
        priority: false,
        ..Plan::default()
    });
    let mut capturer = rig.capturer();
    let mut capture = capturer.start(None, rig.feed("a"));
    capture.stop();
    rig.until_event("a", is_end);
    assert_eq!(rig.reports("a"), [Event::Started, Event::End]);
    let refused = format!("{:?}", CaptureDiagnostic::PriorityNotRaised);
    assert!(rig.diagnostics.lines().contains(&refused));
}

#[test]
fn a_failed_open_is_reported_as_the_start_failing_with_its_reason() {
    let cases = [
        (
            OpenError::Call {
                step: OpenStep::FindDefault,
                code: NOT_FOUND,
            },
            CaptureFailure::DeviceUnavailable,
        ),
        (
            OpenError::Call {
                step: OpenStep::FindById,
                code: NOT_FOUND,
            },
            CaptureFailure::DeviceUnavailable,
        ),
        (
            OpenError::Call {
                step: OpenStep::Open,
                code: E_ACCESSDENIED,
            },
            CaptureFailure::AccessDenied,
        ),
        (
            OpenError::Call {
                step: OpenStep::Open,
                code: AUDCLNT_E_SERVICE_NOT_RUNNING,
            },
            CaptureFailure::Failed,
        ),
        (
            OpenError::Format(FormatError::UnsupportedTag(0x55)),
            CaptureFailure::Failed,
        ),
    ];
    for (error, failure) in cases {
        let rig = Rig::new();
        rig.plan(Plan {
            error: Some(error),
            ..Plan::default()
        });
        let mut capturer = rig.capturer();
        let _capture = capturer.start(None, rig.feed("a"));
        rig.until_event("a", is_start_failed);
        drop(capturer);
        assert_eq!(rig.events("a"), [Event::StartFailed(failure)], "{error:?}");
        let recorded = format!("{:?}", CaptureDiagnostic::OpenFailed { error, failure });
        assert!(rig.diagnostics.lines().contains(&recorded));
    }
}

#[test]
fn starts_and_teardowns_run_in_the_order_asked() {
    let rig = Rig::new();
    rig.plan(Plan {
        stop_gate: true,
        ..Plan::default()
    });
    let mut capturer = rig.capturer();
    let first = capturer.start(None, rig.feed("a"));
    rig.until_waiting();
    drop(first);
    rig.until_gated("stop");
    let mut second = capturer.start(None, rig.feed("b"));
    // The worker is held inside the first teardown, so the second start is still queued.
    assert_eq!(rig.log(), ["open default#1", "stop default#1"]);
    rig.release_gate();
    second.stop();
    rig.until_event("b", is_end);
    assert_eq!(
        rig.log(),
        [
            "open default#1",
            "stop default#1",
            "release default#1",
            "open default#2",
            "stop default#2",
            "release default#2"
        ]
    );
    assert_eq!(rig.reports("a"), [Event::Started, Event::End]);
    assert_eq!(rig.reports("b"), [Event::Started, Event::End]);
}

#[test]
fn a_start_given_up_while_queued_never_opens_and_reports_failed() {
    let rig = Rig::new();
    rig.plan(Plan {
        stop_gate: true,
        ..Plan::default()
    });
    let mut capturer = rig.capturer();
    let first = capturer.start(None, rig.feed("a"));
    rig.until_waiting();
    drop(first);
    rig.until_gated("stop");
    let second = capturer.start(None, rig.feed("b"));
    drop(second);
    rig.release_gate();
    rig.until_event("b", is_start_failed);
    let mut third = capturer.start(None, rig.feed("c"));
    third.stop();
    rig.until_event("c", is_end);
    assert_eq!(
        rig.events("b"),
        [Event::StartFailed(CaptureFailure::Failed)]
    );
    assert_eq!(
        rig.log(),
        [
            "open default#1",
            "stop default#1",
            "release default#1",
            "open default#2",
            "stop default#2",
            "release default#2"
        ]
    );
}

#[test]
fn a_start_given_up_while_opening_releases_the_device_then_reports_failed() {
    let rig = Rig::new();
    rig.plan(Plan {
        open_gate: true,
        ..Plan::default()
    });
    let mut capturer = rig.capturer();
    let capture = capturer.start(None, rig.feed("a"));
    rig.until_gated("open");
    drop(capture);
    assert_eq!(
        rig.events("a"),
        [],
        "nothing is answered while the open blocks"
    );
    rig.release_gate();
    rig.until_event("a", is_start_failed);
    assert_eq!(
        rig.events("a"),
        [Event::StartFailed(CaptureFailure::Failed)]
    );
    assert_eq!(
        rig.log(),
        ["open default#1", "stop default#1", "release default#1"]
    );
}

#[test]
fn a_stop_asked_while_opening_finishes_the_capture_as_soon_as_it_starts() {
    let rig = Rig::new();
    rig.plan(Plan {
        open_gate: true,
        ..Plan::default()
    });
    let mut capturer = rig.capturer();
    let mut capture = capturer.start(None, rig.feed("a"));
    rig.until_gated("open");
    capture.stop();
    rig.release_gate();
    rig.until_event("a", is_end);
    assert_eq!(rig.reports("a"), [Event::Started, Event::End]);
    assert_eq!(
        rig.log(),
        ["open default#1", "stop default#1", "release default#1"]
    );
}

#[test]
fn dropping_the_capturer_aborts_the_running_capture_and_releases_the_device() {
    let rig = Rig::new();
    let mut capturer = rig.capturer();
    let capture = capturer.start(None, rig.feed("a"));
    rig.until_waiting();
    drop(capturer);
    assert_eq!(rig.reports("a"), [Event::Started, Event::End]);
    assert_eq!(
        rig.log(),
        ["open default#1", "stop default#1", "release default#1"]
    );
    drop(capture);
}

#[test]
fn dropping_the_capturer_waits_a_bounded_time_for_a_stuck_open_and_the_device_is_still_released() {
    let rig = Rig::new();
    rig.plan(Plan {
        open_gate: true,
        ..Plan::default()
    });
    let mut capturer = rig.capturer();
    let capture = capturer.start(None, rig.feed("a"));
    rig.until_gated("open");
    let (dropped, returned) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        drop(capturer);
        let _ = dropped.send(());
    });
    // The open stays stuck until the drop has returned, so a drop that waited for it never returns here. The margin
    // over the bound only absorbs a slow machine: no amount of waiting lets an unbounded drop pass.
    let outcome = returned.recv_timeout(PORT_RELEASE + Duration::from_secs(5));
    rig.release_gate();
    assert!(
        outcome.is_ok(),
        "dropping the capturer waited for the stuck open"
    );
    assert!(
        rig.diagnostics
            .lines()
            .iter()
            .any(|line| line.contains("WorkerDetached")),
        "{:?}",
        rig.diagnostics.lines()
    );
    // The worker it let go still releases the device when the open returns, and answers the feed.
    rig.until_event("a", is_start_failed);
    assert_eq!(
        rig.events("a"),
        [Event::StartFailed(CaptureFailure::Failed)]
    );
    assert_eq!(
        rig.log(),
        ["open default#1", "stop default#1", "release default#1"]
    );
    drop(capture);
}

#[test]
fn the_chosen_microphone_is_passed_to_the_opener() {
    let rig = Rig::new();
    let mut capturer = rig.capturer();
    let mut capture = capturer.start(
        Some(&MicrophoneId::new("{0.0.1.00000000}.{abc}")),
        rig.feed("a"),
    );
    capture.stop();
    rig.until_event("a", is_end);
    assert_eq!(rig.log()[0], "open {0.0.1.00000000}.{abc}#1");
}
