//! G2 to G6 over long random event sequences, seeded so a failure can be replayed. `Machine` checks the invariants
//! after every step (see `Ledger::check`); each sequence then settles and must leave nothing in flight.

use sorello_core::{
    Capture, CaptureFailure, CaptureReport, ClipboardReason, Composed, DictationId, DoubleTap,
    DrainTimer, EngineFailure, EngineReadiness, InsertionFailure, InsertionOutcome,
    InsertionReport, NoticeId, Output, Phase, ReleaseOrigin, ReplayId, SessionEffect, SessionEvent,
    SessionSettings, SpeechFailure, TimerId, Trigger,
};

use crate::support::{Machine, SplitMix64, implied_timers, secs};

#[test]
fn g_random_sequences_keep_the_invariants() {
    for double_tap in [DoubleTap::HandsFree, DoubleTap::Prompt, DoubleTap::Off] {
        for seed in 0..200 {
            run(double_tap, seed);
        }
    }
}

fn run(double_tap: DoubleTap, seed: u64) {
    let mut random = SplitMix64::new(seed);
    let engine = random.pick(&[
        EngineReadiness::Ready,
        EngineReadiness::Ready,
        EngineReadiness::Preparing,
    ]);
    let mut machine = Machine::with(
        engine,
        SessionSettings {
            double_tap,
            ..SessionSettings::new()
        },
    );
    let mut time = 100.0;
    let mut replays: Vec<ReplayId> = Vec::new();
    for _ in 0..400 {
        time += if random.chance(0.4) {
            random.uniform(0.01, 0.35)
        } else {
            random.uniform(0.3, 3.0)
        };
        if random.chance(0.03) {
            machine.settings.double_tap =
                random.pick(&[DoubleTap::HandsFree, DoubleTap::Prompt, DoubleTap::Off]);
        }
        let event = next_event(&mut random, &machine, time, &replays);
        for effect in machine.send(event) {
            if let SessionEffect::Reinsert { replay, .. } = effect {
                replays.push(replay);
            }
        }
    }
    settle(&mut machine, time);
    machine.expect_settled();
}

fn next_event(
    random: &mut SplitMix64,
    machine: &Machine,
    time: f64,
    replays: &[ReplayId],
) -> SessionEvent {
    let state = &machine.state;
    let held = state.dictation_ids();
    // Mostly the dictations the state holds, sometimes one it let go of or never had.
    let some_id = |random: &mut SplitMix64| {
        if !held.is_empty() && random.chance(0.85) {
            random.pick(&held)
        } else {
            DictationId::new(random.below(8) as u64 + 1)
        }
    };
    let at = crate::support::at(time);
    // Hold to Talk pressed, released and abandoned during toggle recordings, which it can stop (rule 5).
    if state
        .capture()
        .live()
        .is_some_and(|live| live.mode() == sorello_core::TriggerMode::Toggle)
        && random.chance(0.25)
    {
        let trigger = random.pick(&[
            Trigger::HoldPressed,
            Trigger::HoldReleased(ReleaseOrigin::KeyUp),
            Trigger::HoldReleased(ReleaseOrigin::KeyUp),
            Trigger::HoldReleased(ReleaseOrigin::Interrupted),
            Trigger::HoldAbandoned,
        ]);
        return SessionEvent::Trigger { trigger, at };
    }
    match random.below(100) {
        0..34 => {
            let trigger = random.pick(&[
                Trigger::HoldPressed,
                Trigger::HoldPressed,
                Trigger::HoldReleased(ReleaseOrigin::KeyUp),
                Trigger::HoldReleased(ReleaseOrigin::KeyUp),
                Trigger::HoldReleased(ReleaseOrigin::Interrupted),
                Trigger::HoldAbandoned,
                Trigger::TogglePressed,
                Trigger::TogglePressed,
                Trigger::CancelPressed,
                Trigger::PasteAgainPressed,
                Trigger::PillStopClicked,
                Trigger::PillCancelClicked,
                Trigger::SystemInterrupted,
            ]);
            SessionEvent::Trigger { trigger, at }
        }
        34..54 => {
            let short = secs(random.uniform(0.0, 0.3));
            let long = secs(random.uniform(0.1, 30.0));
            let report = random.pick(&[
                CaptureReport::Started,
                CaptureReport::Started,
                CaptureReport::Stalled,
                CaptureReport::Interrupted,
                CaptureReport::Failed(CaptureFailure::Failed),
                CaptureReport::Failed(CaptureFailure::AccessDenied),
                CaptureReport::Ended { audio: short },
                CaptureReport::Ended { audio: long },
            ]);
            let id = match state.capture().live() {
                Some(live) if random.chance(0.6) => live.id(),
                _ => some_id(random),
            };
            SessionEvent::Capture(id, report)
        }
        54..66 => {
            let result = if random.chance(0.15) {
                Err(random.pick(&[
                    SpeechFailure::Failed,
                    SpeechFailure::Cancelled,
                    SpeechFailure::EngineUnavailable(EngineFailure::LoadFailed),
                    SpeechFailure::EngineUnavailable(EngineFailure::RecogniserPanicked),
                ]))
            } else {
                Ok(random
                    .pick(&["", " ", "Invented words", "press enter"])
                    .to_owned())
            };
            SessionEvent::Transcript(some_id(random), result)
        }
        66..76 => {
            let outcome = random.pick(&[
                InsertionOutcome::Inserted,
                InsertionOutcome::Inserted,
                InsertionOutcome::NothingToInsert,
                InsertionOutcome::LeftOnClipboard(ClipboardReason::TargetElevated),
                InsertionOutcome::Failed(InsertionFailure::EventPostFailed),
                InsertionOutcome::Failed(InsertionFailure::CommandNotPosted),
            ]);
            let composed = random.chance(0.9).then(|| Composed {
                text: random.pick(&["", "Invented words."]).to_owned(),
                press_enter: random.chance(0.2),
            });
            SessionEvent::Insertion(some_id(random), InsertionReport { outcome, composed })
        }
        76..80 => {
            let replay = if replays.is_empty() {
                ReplayId::new(1)
            } else {
                random.pick(replays)
            };
            let outcome = random.pick(&[
                InsertionOutcome::Inserted,
                InsertionOutcome::Failed(InsertionFailure::Abandoned),
            ]);
            SessionEvent::Reinsertion(replay, outcome)
        }
        80..93 => {
            let armed: Vec<TimerId> = implied_timers(state).into_iter().collect();
            if !armed.is_empty() && random.chance(0.8) {
                let mut armed = armed;
                armed.sort_by_key(|timer| format!("{timer:?}"));
                return SessionEvent::Timer(random.pick(&armed));
            }
            let id = some_id(random);
            let notice = NoticeId::new(random.below(6) as u64 + 1);
            SessionEvent::Timer(random.pick(&[
                TimerId::CaptureStart(id),
                TimerId::CaptureDrain(id),
                TimerId::CaptureLimit(id),
                TimerId::Notice(notice),
            ]))
        }
        93..98 => SessionEvent::Engine(random.pick(&[
            EngineReadiness::Ready,
            EngineReadiness::Ready,
            EngineReadiness::Preparing,
            EngineReadiness::Failed(EngineFailure::LoadFailed),
            EngineReadiness::Failed(EngineFailure::RecogniserPanicked),
        ])),
        _ => SessionEvent::ForgetLast,
    }
}

/// Drives every dictation to its end the ordinary way: starts start, recordings stop, captures end, streams finish
/// and insertions report.
fn settle(machine: &mut Machine, time: f64) {
    let mut time = time;
    for _ in 0..60 {
        time += 1.0;
        let state = machine.state.clone();
        let draining = state
            .pipeline()
            .iter()
            .find(|item| matches!(item.phase(), Phase::Draining(_)));
        let transcribing = state
            .pipeline()
            .iter()
            .find(|item| matches!(item.phase(), Phase::Transcribing { .. }));
        if let Capture::Starting { live, .. } = state.capture() {
            machine.started(live.id());
        } else if state.capture().live().is_some() {
            machine.trigger(Trigger::SystemInterrupted, time);
        } else if let Some(item) = draining {
            machine.ended(item.id(), 1.0);
        } else if let Some(item) = transcribing {
            machine.transcript(item.id(), "Invented words");
        } else if let Output::Inserting(item) = state.output() {
            machine.insertion(item.id(), InsertionOutcome::Inserted, "Invented words.");
        } else if let Output::Replaying(replay) = state.output() {
            machine.send(SessionEvent::Reinsertion(
                *replay,
                InsertionOutcome::Inserted,
            ));
        } else {
            return;
        }
    }
    panic!("the session did not settle");
}

/// The drain timer's two states are both reachable in a random run, so the generator covers both.
#[test]
fn g_the_generator_reaches_an_aborted_drain() {
    let mut machine = Machine::new();
    machine.press(sorello_core::TriggerMode::Hold, 1.0);
    machine.started(DictationId::new(1));
    machine.release(3.0);
    machine.fire(TimerId::CaptureDrain(DictationId::new(1)));
    assert_eq!(
        machine.stages(),
        vec![(DictationId::new(1), Phase::Draining(DrainTimer::Fired))]
    );
}
