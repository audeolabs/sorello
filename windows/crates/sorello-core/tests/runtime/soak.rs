//! RT3, RT9, RT10, S4 over long random runs: adapters that report as the ports say, now and then one that drops a
//! handle unreported, and triggers and pumps at random times. Checks what a caller can see: a handle dropped
//! unreported is recorded exactly once, and only then; every dictation that left has released its capture and
//! stream; and once everything is settled nothing is held and no timer is armed.

use sorello_core::testkit::{CaptureProbe, FakeStart, LevelEvent, Rig, StreamProbe};
use sorello_core::{
    AudioChunk, CaptureFailure, ClipboardReason, Destination, InsertionContext, InsertionOutcome,
    InsertionTicket, RecordingFeed, ReleaseOrigin, SpeechFailure, Trigger,
};

/// SplitMix64: the same sequence on every machine.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

/// One capture as its adapter holds it.
enum Capture {
    Starting(FakeStart),
    Recording {
        feed: RecordingFeed,
        handle: CaptureProbe,
    },
}

/// The adapters' side of a run: what they hold, and how many handles they let go of without reporting.
#[derive(Default)]
struct Adapters {
    captures: Vec<Capture>,
    tickets: Vec<InsertionTicket>,
    dropped_unreported: usize,
    /// Each start's handle probe, in start order: dictation `n` is the `n`th.
    probes: Vec<CaptureProbe>,
}

const TRIGGERS: [Trigger; 9] = [
    Trigger::HoldPressed,
    Trigger::HoldPressed,
    Trigger::HoldReleased(ReleaseOrigin::KeyUp),
    Trigger::HoldReleased(ReleaseOrigin::KeyUp),
    Trigger::TogglePressed,
    Trigger::CancelPressed,
    Trigger::PasteAgainPressed,
    Trigger::PillStopClicked,
    Trigger::SystemInterrupted,
];

fn chunk(rig: &Rig, samples: usize, at: f64) -> AudioChunk {
    AudioChunk {
        samples: vec![0.25; samples],
        time: rig.at(at),
    }
}

impl Adapters {
    /// One round of adapter work at `now`. With `faults`, an adapter sometimes drops a handle without reporting;
    /// without, every adapter reports as its port says, promptly.
    fn act(&mut self, rig: &Rig, random: &mut Random, now: f64, faults: bool) {
        while let Some(start) = rig.capture.take_start() {
            self.probes.push(start.handle.clone());
            self.captures.push(Capture::Starting(start));
        }
        for capture in std::mem::take(&mut self.captures) {
            if let Some(kept) = self.capture(capture, rig, random, now, faults) {
                self.captures.push(kept);
            }
        }
        for index in 0..rig.speech.opened() {
            let stream = rig.speech.stream(index).expect("opened");
            self.answer(&stream, random, faults);
        }
        while let Some(ticket) = rig.inserter.take() {
            self.tickets.push(ticket);
        }
        for mut ticket in std::mem::take(&mut self.tickets) {
            match random.below(6) {
                0 if faults => {
                    self.dropped_unreported += 1;
                    drop(ticket);
                }
                0 | 1 if faults => self.tickets.push(ticket),
                2 => {
                    ticket.compose(&Destination::Clipboard(ClipboardReason::TargetElevated));
                    ticket.finish(InsertionOutcome::LeftOnClipboard(
                        ClipboardReason::TargetElevated,
                    ));
                }
                _ => {
                    ticket.compose(&Destination::Cursor(InsertionContext::default()));
                    ticket.finish(InsertionOutcome::Inserted);
                }
            }
        }
    }

    fn capture(
        &mut self,
        capture: Capture,
        rig: &Rig,
        random: &mut Random,
        now: f64,
        faults: bool,
    ) -> Option<Capture> {
        match capture {
            Capture::Starting(start) => {
                if start.handle.dropped() {
                    // An aborted open reports a failure, as the port asks.
                    start.feed.failed(CaptureFailure::Failed);
                    return None;
                }
                match random.below(10) {
                    0 if faults => {
                        self.dropped_unreported += 1;
                        drop(start.feed);
                        None
                    }
                    0 | 1 => {
                        start.feed.failed(CaptureFailure::DeviceUnavailable);
                        None
                    }
                    2..=6 => Some(Capture::Recording {
                        feed: start.feed.started(),
                        handle: start.handle,
                    }),
                    // Still opening; the start timer may give up on it.
                    _ if faults => Some(Capture::Starting(start)),
                    _ => Some(Capture::Recording {
                        feed: start.feed.started(),
                        handle: start.handle,
                    }),
                }
            }
            Capture::Recording { feed, handle } => {
                let finishing = handle.dropped() || handle.stops() > 0;
                match random.below(10) {
                    0 if faults => {
                        self.dropped_unreported += 1;
                        drop(feed);
                        None
                    }
                    // Stopped or aborted: deliver the tail, then end.
                    _ if finishing || !faults => {
                        if random.chance(50) && !handle.dropped() {
                            feed.audio(chunk(rig, 800, now));
                        }
                        feed.end();
                        None
                    }
                    1 => {
                        feed.stalled();
                        Some(Capture::Recording { feed, handle })
                    }
                    2 => {
                        feed.interrupted();
                        Some(Capture::Recording { feed, handle })
                    }
                    _ => {
                        let samples = usize::try_from(random.below(9_000)).unwrap_or(0);
                        feed.audio(chunk(rig, samples, now));
                        Some(Capture::Recording { feed, handle })
                    }
                }
            }
        }
    }

    /// The engine: a finished stream is answered; a dropped one is answered as cancelled, finished or not.
    fn answer(&mut self, stream: &StreamProbe, random: &mut Random, faults: bool) {
        let due = stream.dropped() || stream.finishes() > 0;
        if !due || (faults && random.chance(40)) {
            return;
        }
        let Some(reply) = stream.take_reply() else {
            return;
        };
        if stream.dropped() {
            reply.send(Err(SpeechFailure::Cancelled));
            return;
        }
        match random.below(8) {
            0 if faults => {
                self.dropped_unreported += 1;
                drop(reply);
            }
            0 | 1 => reply.send(Ok(String::new())),
            2 => reply.send(Err(SpeechFailure::Failed)),
            _ => reply.send(Ok("invented words".to_owned())),
        }
    }
}

/// How many dictations the diagnostics say have ended, and which handles were reported dropped.
fn ended_and_dropped(rig: &Rig) -> (Vec<u64>, usize) {
    let lines = rig.diagnostics.lines();
    let ended = lines
        .iter()
        .filter_map(|line| {
            let rest = line.strip_prefix("DictationEnded { id: #")?;
            rest.split(',').next()?.parse().ok()
        })
        .collect();
    let dropped = lines
        .iter()
        .filter(|line| line.starts_with("HandleDropped"))
        .count();
    (ended, dropped)
}

/// Every dictation that has ended has let go of its capture handle and its stream (dictation `n` is the `n`th
/// start and the `n`th stream).
fn assert_released(rig: &Rig, starts: &[CaptureProbe], ended: &[u64], seed: u64) {
    for &id in ended {
        let index = usize::try_from(id - 1).expect("small");
        assert!(
            starts[index].dropped(),
            "seed {seed}: dictation #{id} ended holding its capture"
        );
        let stream = rig.speech.stream(index).expect("its stream");
        assert!(
            stream.dropped(),
            "seed {seed}: dictation #{id} ended holding its stream"
        );
    }
}

fn run(seed: u64, steps: usize) {
    let mut rig = Rig::new();
    let mut random = Random(seed);
    let mut adapters = Adapters::default();
    let mut now = 0.0;
    for _ in 0..steps {
        now += [0.0, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5][usize::try_from(random.below(7)).unwrap_or(0)];
        match random.below(3) {
            0 => {
                let trigger = TRIGGERS[usize::try_from(random.below(9)).unwrap_or(0)];
                rig.trigger(trigger, now);
            }
            _ => rig.pump(now),
        }
        adapters.act(&rig, &mut random, now, true);
        let (ended, dropped) = ended_and_dropped(&rig);
        assert_released(&rig, &adapters.probes, &ended, seed);
        assert!(
            dropped <= adapters.dropped_unreported,
            "seed {seed}: {dropped} drops recorded, {} made",
            adapters.dropped_unreported
        );
    }
    // Settle: every adapter now reports promptly; cancel what is left; let every timer run out.
    for round in 0..40 {
        now += 1.0;
        if round % 10 == 0 {
            rig.trigger(Trigger::CancelPressed, now);
            rig.trigger(Trigger::CancelPressed, now);
        }
        adapters.act(&rig, &mut random, now, false);
        rig.pump(now);
    }
    now += 30.0;
    rig.pump(now);
    let (ended, dropped) = ended_and_dropped(&rig);
    assert_eq!(
        dropped, adapters.dropped_unreported,
        "seed {seed}: each handle dropped unreported is recorded once, and nothing else is"
    );
    assert_eq!(
        ended.len(),
        rig.capture.starts(),
        "seed {seed}: every dictation that began has ended"
    );
    assert_released(&rig, &adapters.probes, &ended, seed);
    assert!(rig.runtime.state().dictation_ids().is_empty());
    assert_eq!(
        rig.runtime.next_deadline(),
        None,
        "seed {seed}: no timer left"
    );
    assert!(
        matches!(rig.levels.events().last(), None | Some(LevelEvent::Rest)),
        "seed {seed}: the level is at rest"
    );
}

#[test]
fn random_runs_release_everything_and_record_only_real_drops() {
    for seed in 1..=200 {
        run(seed, 300);
    }
}
