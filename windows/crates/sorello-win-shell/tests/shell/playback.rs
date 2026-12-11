use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use sorello_win_shell::{
    AudioOut, PlayEnd, PlaybackFailure, PlaybackReport, Player, ReportSink, to_pcm16,
};

use PlaybackReport::{Failed, Finished, Started, Stopped};

const WAIT: Duration = Duration::from_secs(5);

// to_pcm16

#[test]
fn samples_scale_by_32767_rounding_half_away_from_zero() {
    assert_eq!(
        to_pcm16(&[0.0, 1.0, -1.0, 0.5, -0.5]),
        vec![0, 32767, -32767, 16384, -16384]
    );
    // 0.5 / 32767 is exactly half a step: away from zero.
    let half = 0.5 / 32767.0;
    assert_eq!(to_pcm16(&[half, -half]), vec![1, -1]);
}

#[test]
fn samples_outside_the_range_clamp_and_nan_is_silence() {
    assert_eq!(
        to_pcm16(&[2.0, -7.5, f32::INFINITY, f32::NEG_INFINITY, f32::NAN, -0.0]),
        vec![32767, -32767, 32767, -32767, 0, 0]
    );
    assert!(to_pcm16(&[]).is_empty());
}

// Player, over a fake device

#[derive(Clone, Copy)]
enum Behaviour {
    /// Accepts the samples and plays them at once.
    Finish,
    /// Accepts the samples and plays until stopped.
    UntilStopped,
    /// Refuses to open.
    Refuse(PlaybackFailure),
    /// Accepts the samples, then fails.
    FailWhilePlaying(PlaybackFailure),
}

struct FakeOut {
    behaviour: Mutex<Behaviour>,
    open: AtomicUsize,
    most_open: AtomicUsize,
    played: Mutex<Vec<Vec<i16>>>,
}

impl FakeOut {
    fn new(behaviour: Behaviour) -> Arc<FakeOut> {
        Arc::new(FakeOut {
            behaviour: Mutex::new(behaviour),
            open: AtomicUsize::new(0),
            most_open: AtomicUsize::new(0),
            played: Mutex::new(Vec::new()),
        })
    }
}

impl AudioOut for FakeOut {
    fn play(
        &self,
        pcm: Vec<i16>,
        stop: &AtomicBool,
        started: &mut dyn FnMut(),
    ) -> Result<PlayEnd, PlaybackFailure> {
        let behaviour = *self.behaviour.lock().unwrap();
        if let Behaviour::Refuse(failure) = behaviour {
            return Err(failure);
        }
        let open = self.open.fetch_add(1, Ordering::SeqCst) + 1;
        self.most_open.fetch_max(open, Ordering::SeqCst);
        self.played.lock().unwrap().push(pcm);
        started();
        let end = match behaviour {
            Behaviour::Finish => Ok(PlayEnd::Finished),
            Behaviour::FailWhilePlaying(failure) => Err(failure),
            Behaviour::UntilStopped | Behaviour::Refuse(_) => {
                while !stop.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(1));
                }
                Ok(PlayEnd::Stopped)
            }
        };
        self.open.fetch_sub(1, Ordering::SeqCst);
        end
    }
}

fn sink() -> (ReportSink, Receiver<PlaybackReport>) {
    let (sender, receiver) = channel();
    (
        Box::new(move |report| sender.send(report).unwrap()),
        receiver,
    )
}

/// Every report a playback makes, once its sink has been dropped (its thread has ended).
fn all(receiver: &Receiver<PlaybackReport>) -> Vec<PlaybackReport> {
    let mut reports = Vec::new();
    while let Ok(report) = receiver.recv_timeout(WAIT) {
        reports.push(report);
    }
    reports
}

#[test]
fn a_recording_plays_to_its_end_as_pcm() {
    let out = FakeOut::new(Behaviour::Finish);
    let player = Player::new(out.clone());
    let (report, reports) = sink();
    player.play(vec![0.0, 0.5, -1.0], report);
    assert_eq!(all(&reports), vec![Started, Finished]);
    assert_eq!(*out.played.lock().unwrap(), vec![vec![0, 16384, -32767]]);
}

#[test]
fn stop_ends_the_one_playing() {
    let player = Player::new(FakeOut::new(Behaviour::UntilStopped));
    let (report, reports) = sink();
    player.play(vec![0.1; 16], report);
    assert_eq!(reports.recv_timeout(WAIT), Ok(Started));
    player.stop();
    assert_eq!(all(&reports), vec![Stopped]);
}

#[test]
fn stop_with_nothing_playing_does_nothing() {
    let player = Player::new(FakeOut::new(Behaviour::Finish));
    player.stop();
    let (report, reports) = sink();
    player.play(vec![0.0], report);
    assert_eq!(
        all(&reports),
        vec![Started, Finished],
        "an earlier stop does not stop a later playback"
    );
    player.stop();
}

#[test]
fn playing_another_stops_the_first_and_its_end_comes_first() {
    let out = FakeOut::new(Behaviour::UntilStopped);
    let player = Player::new(out.clone());
    let (sender, receiver) = channel();
    let first = sender.clone();
    player.play(vec![0.0], Box::new(move |r| first.send((1, r)).unwrap()));
    assert_eq!(receiver.recv_timeout(WAIT), Ok((1, Started)));
    let second = sender.clone();
    player.play(vec![0.0], Box::new(move |r| second.send((2, r)).unwrap()));
    assert_eq!(receiver.recv_timeout(WAIT), Ok((1, Stopped)));
    assert_eq!(receiver.recv_timeout(WAIT), Ok((2, Started)));
    player.stop();
    assert_eq!(receiver.recv_timeout(WAIT), Ok((2, Stopped)));
    assert_eq!(
        out.most_open.load(Ordering::SeqCst),
        1,
        "the device is never open for two"
    );
}

#[test]
fn many_quick_plays_never_overlap_and_each_ends_exactly_once() {
    let out = FakeOut::new(Behaviour::UntilStopped);
    let player = Player::new(out.clone());
    let receivers: Vec<_> = (0..20)
        .map(|_| {
            let (report, reports) = sink();
            player.play(vec![0.0], report);
            reports
        })
        .collect();
    player.stop();
    drop(player);
    for (i, reports) in receivers.iter().enumerate() {
        let reports = all(reports);
        let ends = reports.iter().filter(|r| !matches!(r, Started)).count();
        assert_eq!(ends, 1, "playback {i}: {reports:?}");
        assert_eq!(reports.last(), Some(&Stopped), "playback {i}");
        assert!(
            reports.len() <= 2 && (reports.len() == 1 || reports[0] == Started),
            "playback {i}: {reports:?}"
        );
    }
    // Each may have been stopped before its device opened; none overlapped another.
    assert!(out.most_open.load(Ordering::SeqCst) <= 1);
}

#[test]
fn a_device_that_refuses_fails_without_starting() {
    for failure in [PlaybackFailure::NoDevice, PlaybackFailure::System(32)] {
        let player = Player::new(FakeOut::new(Behaviour::Refuse(failure)));
        let (report, reports) = sink();
        player.play(vec![0.0], report);
        assert_eq!(all(&reports), vec![Failed(failure)]);
    }
}

#[test]
fn a_device_that_fails_while_playing_reports_started_then_failed() {
    let failure = PlaybackFailure::System(1);
    let player = Player::new(FakeOut::new(Behaviour::FailWhilePlaying(failure)));
    let (report, reports) = sink();
    player.play(vec![0.0], report);
    assert_eq!(all(&reports), vec![Started, Failed(failure)]);
}

#[test]
fn dropping_the_player_stops_and_waits_for_the_playback() {
    let out = FakeOut::new(Behaviour::UntilStopped);
    let player = Player::new(out.clone());
    let (report, reports) = sink();
    player.play(vec![0.0], report);
    assert_eq!(reports.recv_timeout(WAIT), Ok(Started));
    drop(player);
    assert_eq!(
        out.open.load(Ordering::SeqCst),
        0,
        "the device is closed when drop returns"
    );
    assert_eq!(reports.try_recv(), Ok(Stopped));
}

#[test]
fn mmresults_for_a_missing_device_are_no_device() {
    assert_eq!(PlaybackFailure::from_mmresult(2), PlaybackFailure::NoDevice);
    assert_eq!(PlaybackFailure::from_mmresult(6), PlaybackFailure::NoDevice);
    assert_eq!(
        PlaybackFailure::from_mmresult(4),
        PlaybackFailure::System(4)
    );
    assert_eq!(
        PlaybackFailure::from_mmresult(32),
        PlaybackFailure::System(32)
    );
}
