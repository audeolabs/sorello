//! Rule 5 with the double tap set to a hands-free dictation, the default: two taps of Hold to Talk begin a toggle
//! recording, and Hold to Talk tapped once more stops it at the release. Also the part of rule 5 that holds whatever
//! the setting: Hold to Talk stops any toggle recording.

use sorello_core::{
    Capture, DictationId, DictationStyle, DoubleTap, DrainTimer, EngineReadiness, InsertionOutcome,
    Phase, SessionEffect, SessionEvent, SessionSettings, TimerId, Trigger, TriggerMode, timing,
};

use crate::support::{ID1, ID2, ID3, Machine, discarded, inserts, shown_notices};

fn begin_effects(id: DictationId) -> Vec<SessionEffect> {
    vec![
        SessionEffect::Begin {
            id,
            microphone: None,
        },
        SessionEffect::SetTimer(TimerId::CaptureStart(id), timing::CAPTURE_START),
    ]
}

fn stop_effects(id: DictationId) -> Vec<SessionEffect> {
    vec![
        SessionEffect::StopCapture(id),
        SessionEffect::CancelTimer(TimerId::CaptureLimit(id)),
        SessionEffect::SetTimer(TimerId::CaptureDrain(id), timing::CAPTURE_DRAIN),
    ]
}

/// Taps Hold to Talk at `seconds` and presses it again 0.3 s later. Returns the dictation the second press began.
fn double_tap(machine: &mut Machine, seconds: f64) -> Option<DictationId> {
    machine.press(TriggerMode::Hold, seconds);
    machine.release(seconds + 0.1);
    machine.press(TriggerMode::Hold, seconds + 0.3)
}

/// A hands-free dictation recording (#2), begun by a double tap at 10 s whose second press came up at 10.4 s.
fn recording_hands_free(settings: SessionSettings) -> Machine {
    let mut machine = Machine::with_settings(settings);
    double_tap(&mut machine, 10.0);
    machine.started(ID2);
    machine.release(10.4);
    machine
}

fn expect_recording(machine: &Machine, id: DictationId) {
    match machine.state.capture() {
        Capture::Recording(live) => assert!(live.id() == id && live.mode() == TriggerMode::Toggle),
        other => panic!("not recording: {other:?}"),
    }
}

/// 5a
#[test]
fn r5a_the_default_is_hands_free() {
    assert_eq!(SessionSettings::new().double_tap, DoubleTap::HandsFree);
    assert_eq!(SessionSettings::default(), SessionSettings::new());
    assert!(SessionSettings::new().restore_clipboard);
}

/// 5d
#[test]
fn r5d_a_tap_then_a_press_begins_a_plain_toggle_recording() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 10.0);
    assert_eq!(
        discarded(&machine.release(10.1)),
        vec![ID1],
        "the tap is discarded"
    );
    assert_eq!(
        machine.trigger(Trigger::HoldPressed, 10.4),
        begin_effects(ID2)
    );
    let live = machine.state.capture().live().copied().expect("live");
    assert_eq!(live.mode(), TriggerMode::Toggle);
    assert_eq!(live.style(), DictationStyle::Plain);
    assert_eq!(live.press_time(), crate::support::at(10.4));
    assert_eq!(machine.state.tap(), None, "the arm is used up");
}

/// 5g
#[test]
fn r5g_releasing_the_press_that_began_it_stops_nothing() {
    for held_for in [0.05, 0.3, 5.0, 60.0] {
        let mut machine = Machine::new();
        double_tap(&mut machine, 10.0);
        machine.started(ID2);
        assert!(machine.release(10.3 + held_for).is_empty());
        assert_eq!(machine.state.tap(), None, "a hands-free start never arms");
        expect_recording(&machine, ID2);
        assert!(
            machine.release(200.0).is_empty(),
            "a second release is ignored"
        );
        expect_recording(&machine, ID2);
    }
}

/// 5g
#[test]
fn r5g_releasing_it_while_still_starting_stops_nothing() {
    let mut machine = Machine::new();
    double_tap(&mut machine, 10.0);
    assert!(machine.release(10.35).is_empty());
    assert_eq!(
        machine.started(ID2),
        vec![
            SessionEffect::CancelTimer(TimerId::CaptureStart(ID2)),
            SessionEffect::SetTimer(TimerId::CaptureLimit(ID2), timing::CAPTURE_LIMIT),
        ]
    );
    expect_recording(&machine, ID2);
}

/// 5g, 4b
#[test]
fn r5g_it_goes_on_until_the_limit() {
    let mut machine = recording_hands_free(SessionSettings::new());
    expect_recording(&machine, ID2);
    assert_eq!(
        machine.fire(TimerId::CaptureLimit(ID2)),
        vec![
            SessionEffect::StopCapture(ID2),
            SessionEffect::SetTimer(TimerId::CaptureDrain(ID2), timing::CAPTURE_DRAIN),
        ]
    );
}

/// 5h
#[test]
fn r5h_a_later_tap_stops_it_at_the_release() {
    for held_for in [0.05, 2.0] {
        let mut machine = recording_hands_free(SessionSettings::new());
        assert!(
            machine.trigger(Trigger::HoldPressed, 20.0).is_empty(),
            "nothing stops at the press"
        );
        expect_recording(&machine, ID2);
        assert_eq!(machine.release(20.0 + held_for), stop_effects(ID2));
        assert_eq!(
            machine.stages(),
            vec![(ID2, Phase::Draining(DrainTimer::Armed))]
        );
        assert_eq!(machine.state.tap(), None, "the stopping tap never arms");

        machine.ended(ID2, 9.5);
        let styles: Vec<_> = inserts(&machine.transcript(ID2, "Invented words"))
            .iter()
            .map(|r| r.style)
            .collect();
        assert_eq!(styles, vec![DictationStyle::Plain]);
        machine.insertion(ID2, InsertionOutcome::Inserted, "Invented words");
        machine.expect_settled();
    }
}

/// 5h, 3b
#[test]
fn r5h_a_tap_while_it_is_still_starting_stops_it_when_it_starts() {
    let mut machine = Machine::new();
    double_tap(&mut machine, 10.0);
    machine.release(10.35);
    assert!(machine.trigger(Trigger::HoldPressed, 10.5).is_empty());
    assert!(machine.release(10.6).is_empty(), "nothing to stop yet");
    assert_eq!(
        machine.started(ID2),
        vec![
            SessionEffect::CancelTimer(TimerId::CaptureStart(ID2)),
            SessionEffect::StopCapture(ID2),
            SessionEffect::SetTimer(TimerId::CaptureDrain(ID2), timing::CAPTURE_DRAIN),
        ]
    );
}

/// 5h
#[test]
fn r5h_a_stopping_press_abandoned_as_a_chord_stops_nothing() {
    let mut machine = recording_hands_free(SessionSettings::new());
    machine.trigger(Trigger::HoldPressed, 20.0);
    assert!(machine.trigger(Trigger::HoldAbandoned, 20.1).is_empty());
    expect_recording(&machine, ID2);
    assert!(machine.release(20.5).is_empty());
    assert!(machine.release_interrupted(20.6).is_empty());
    assert!(machine.trigger(Trigger::HoldAbandoned, 20.7).is_empty());
    expect_recording(&machine, ID2);
    assert_eq!(machine.state.tap(), None, "such a press never arms");

    machine.trigger(Trigger::HoldPressed, 22.0);
    assert_eq!(
        machine.release(22.1),
        stop_effects(ID2),
        "the next genuine tap still stops it"
    );
}

/// 5h
#[test]
fn r5h_a_stopping_press_ended_interrupted_stops_nothing() {
    let mut machine = recording_hands_free(SessionSettings::new());
    machine.trigger(Trigger::HoldPressed, 20.0);
    assert!(machine.release_interrupted(20.1).is_empty());
    expect_recording(&machine, ID2);
    assert!(
        machine.release(20.2).is_empty(),
        "a later release belongs to no press"
    );
    expect_recording(&machine, ID2);
    assert_eq!(machine.state.tap(), None);

    machine.trigger(Trigger::HoldPressed, 22.0);
    assert_eq!(
        machine.release(22.1),
        stop_effects(ID2),
        "the next genuine tap still stops it"
    );
}

/// 5g
#[test]
fn r5g_its_starting_press_abandoned_as_a_chord_discards_it() {
    for started_first in [false, true] {
        let mut machine = Machine::new();
        double_tap(&mut machine, 10.0);
        if started_first {
            machine.started(ID2);
        }
        let effects = machine.trigger(Trigger::HoldAbandoned, 10.35);
        assert_eq!(discarded(&effects), vec![ID2]);
        assert_eq!(shown_notices(&effects), 0);
        assert_eq!(machine.state.notice(), None);
        assert_eq!(machine.state.tap(), None);
        machine.expect_settled();
    }
}

/// 5g
#[test]
fn r5g_an_abandoned_hold_after_the_starting_press_came_up_does_nothing() {
    let mut machine = recording_hands_free(SessionSettings::new());
    assert!(machine.trigger(Trigger::HoldAbandoned, 11.0).is_empty());
    expect_recording(&machine, ID2);
}

/// 5h, whatever the setting.
#[test]
fn r5h_a_hold_to_talk_tap_stops_a_tap_to_toggle_recording() {
    for double_tap in [DoubleTap::HandsFree, DoubleTap::Prompt, DoubleTap::Off] {
        let mut machine = Machine::with_settings(SessionSettings {
            double_tap,
            ..SessionSettings::new()
        });
        machine.press(TriggerMode::Toggle, 10.0);
        machine.started(ID1);
        assert!(
            machine.trigger(Trigger::HoldPressed, 12.0).is_empty(),
            "the press begins nothing"
        );
        assert_eq!(machine.live(), Some(ID1));
        assert_eq!(machine.release(12.1), stop_effects(ID1));
        assert_eq!(machine.state.tap(), None);
    }
}

/// 5i
#[test]
fn r5i_a_hold_to_talk_press_during_a_recording_that_ends_another_way_does_nothing_at_its_release() {
    type Ending = (&'static str, fn(&mut Machine));
    let endings: [Ending; 6] = [
        ("Tap to Toggle", |m| {
            drop(m.trigger(Trigger::TogglePressed, 20.1))
        }),
        ("the pill", |m| {
            drop(m.trigger(Trigger::PillStopClicked, 20.1))
        }),
        ("Escape", |m| drop(m.trigger(Trigger::CancelPressed, 20.1))),
        ("the limit", |m| drop(m.fire(TimerId::CaptureLimit(ID2)))),
        ("a system interruption", |m| {
            drop(m.trigger(Trigger::SystemInterrupted, 20.1))
        }),
        ("a capture failure", |m| {
            drop(m.send(SessionEvent::Capture(
                ID2,
                sorello_core::CaptureReport::Failed(sorello_core::CaptureFailure::Failed),
            )))
        }),
    ];
    for (name, end) in endings {
        let mut machine = recording_hands_free(SessionSettings::new());
        machine.trigger(Trigger::HoldPressed, 20.0);
        end(&mut machine);
        assert_eq!(*machine.state.capture(), Capture::Idle, "{name} ended it");
        assert!(
            machine.release(20.2).is_empty(),
            "the release after {name} does nothing"
        );
        assert_eq!(
            *machine.state.capture(),
            Capture::Idle,
            "and begins nothing"
        );
        assert_eq!(machine.state.tap(), None);
    }
}

/// 5i
#[test]
fn r5i_a_hold_to_talk_press_before_a_new_toggle_recording_does_not_stop_it() {
    let mut machine = recording_hands_free(SessionSettings::new());
    machine.trigger(Trigger::HoldPressed, 20.0);
    machine.trigger(Trigger::TogglePressed, 20.1);
    assert_eq!(machine.press(TriggerMode::Toggle, 20.2), Some(ID3));
    machine.started(ID3);
    assert!(
        machine.release(20.3).is_empty(),
        "the press came before this recording"
    );
    expect_recording(&machine, ID3);
}

/// 5g: it stops like any toggle recording.
#[test]
fn r5g_it_stops_like_any_toggle_recording() {
    for trigger in [
        Trigger::TogglePressed,
        Trigger::PillStopClicked,
        Trigger::SystemInterrupted,
    ] {
        let mut machine = recording_hands_free(SessionSettings::new());
        assert_eq!(
            machine.trigger(trigger, 20.0),
            stop_effects(ID2),
            "{trigger:?}"
        );
        assert_eq!(
            machine.stages(),
            vec![(ID2, Phase::Draining(DrainTimer::Armed))]
        );
    }
}

/// 5g: it is cancelled like any toggle recording.
#[test]
fn r5g_it_is_cancelled_like_any_toggle_recording() {
    for trigger in [Trigger::CancelPressed, Trigger::PillCancelClicked] {
        let mut machine = recording_hands_free(SessionSettings::new());
        assert_eq!(discarded(&machine.trigger(trigger, 20.0)), vec![ID2]);
        machine.expect_settled();
    }
}

/// 5g, 5i
#[test]
fn r5g_its_starting_press_still_down_when_something_else_stops_it_ends_quietly() {
    let mut machine = Machine::new();
    double_tap(&mut machine, 10.0);
    machine.started(ID2);
    machine.trigger(Trigger::PillStopClicked, 12.0);
    assert_eq!(
        machine.stages(),
        vec![(ID2, Phase::Draining(DrainTimer::Armed))]
    );
    assert!(
        machine.release(12.5).is_empty(),
        "the starting press comes up after the stop"
    );
    assert!(machine.trigger(Trigger::HoldAbandoned, 12.6).is_empty());
    assert_eq!(
        machine.stages(),
        vec![(ID2, Phase::Draining(DrainTimer::Armed))]
    );
}

/// 5h
#[test]
fn r5h_a_press_right_after_the_stopping_tap_is_an_ordinary_hold() {
    let mut machine = recording_hands_free(SessionSettings::new());
    machine.trigger(Trigger::HoldPressed, 20.0);
    machine.release(20.1);
    assert_eq!(machine.state.tap(), None);
    assert_eq!(machine.press(TriggerMode::Hold, 20.2), Some(ID3));
    let live = machine.state.capture().live().copied().expect("live");
    assert_eq!(
        (live.mode(), live.style()),
        (TriggerMode::Hold, DictationStyle::Plain)
    );
    machine.started(ID3);
    assert!(
        machine
            .release(22.0)
            .contains(&SessionEffect::StopCapture(ID3)),
        "released like any hold"
    );
}

/// 5h, 4e: three quick taps leave nothing behind.
#[test]
fn r5h_three_taps_in_a_row_leave_nothing_behind() {
    for audio in [0.1, 0.3] {
        let mut machine = Machine::new();
        double_tap(&mut machine, 10.0);
        machine.release(10.4);
        machine.trigger(Trigger::HoldPressed, 10.55);
        machine.started(ID2);
        assert_eq!(
            machine.release(10.65),
            stop_effects(ID2),
            "the third tap stops it"
        );
        machine.ended(ID2, audio);
        if audio >= 0.15 {
            machine.transcript(ID2, "");
        }
        assert_eq!(machine.state.tap(), None);
        assert_eq!(machine.state.notice(), None);
        assert!(inserts(&machine.log).is_empty());
        machine.expect_settled();
    }
}

/// 5k
#[test]
fn r5k_off_a_quick_hold_is_an_ordinary_hold_and_two_taps_begin_nothing_special() {
    let mut machine = Machine::with_settings(SessionSettings {
        double_tap: DoubleTap::Off,
        ..SessionSettings::new()
    });
    machine.press(TriggerMode::Hold, 10.0);
    machine.started(ID1);
    assert!(
        machine
            .release(10.1)
            .contains(&SessionEffect::StopCapture(ID1)),
        "stopped, not discarded"
    );
    assert_eq!(machine.state.tap(), None);
    assert_eq!(machine.press(TriggerMode::Hold, 10.3), Some(ID2));
    let live = machine.state.capture().live().copied().expect("live");
    assert_eq!(
        (live.mode(), live.style()),
        (TriggerMode::Hold, DictationStyle::Plain)
    );
}

/// 5d: the second press follows the setting as it is at that press.
#[test]
fn r5d_the_second_press_follows_the_setting_as_it_is_then() {
    let mut to_prompt = Machine::new();
    to_prompt.press(TriggerMode::Hold, 10.0);
    to_prompt.release(10.1);
    to_prompt.settings.double_tap = DoubleTap::Prompt;
    to_prompt.press(TriggerMode::Hold, 10.3);
    let live = to_prompt.state.capture().live().copied().expect("live");
    assert_eq!(
        (live.mode(), live.style()),
        (TriggerMode::Hold, DictationStyle::Prompt)
    );

    let mut to_hands_free = Machine::with_settings(SessionSettings {
        double_tap: DoubleTap::Prompt,
        ..SessionSettings::new()
    });
    to_hands_free.press(TriggerMode::Hold, 10.0);
    to_hands_free.release(10.1);
    to_hands_free.settings.double_tap = DoubleTap::HandsFree;
    to_hands_free.press(TriggerMode::Hold, 10.3);
    let live = to_hands_free.state.capture().live().copied().expect("live");
    assert_eq!(
        (live.mode(), live.style()),
        (TriggerMode::Toggle, DictationStyle::Plain)
    );

    let mut to_off = Machine::new();
    to_off.press(TriggerMode::Hold, 10.0);
    to_off.release(10.1);
    to_off.settings.double_tap = DoubleTap::Off;
    to_off.press(TriggerMode::Hold, 10.3);
    let live = to_off.state.capture().live().copied().expect("live");
    assert_eq!(
        (live.mode(), live.style()),
        (TriggerMode::Hold, DictationStyle::Plain)
    );
    to_off.started(ID2);
    assert!(
        to_off
            .release(10.4)
            .contains(&SessionEffect::StopCapture(ID2)),
        "an ordinary hold, not a tap"
    );
}

/// 5j
#[test]
fn r5j_turning_it_off_forgets_the_arm() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 10.0);
    machine.release(10.1);
    machine.settings.double_tap = DoubleTap::Off;
    machine.send(SessionEvent::Engine(EngineReadiness::Ready));
    machine.settings.double_tap = DoubleTap::HandsFree;
    assert_eq!(machine.state.tap(), None);
    machine.press(TriggerMode::Hold, 10.3);
    assert_eq!(
        machine.state.capture().live().map(|live| live.mode()),
        Some(TriggerMode::Hold)
    );
}

/// 5j
#[test]
fn r5j_turning_it_off_during_a_hold_takes_the_hold_out_of_the_double_tap() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 10.0);
    machine.settings.double_tap = DoubleTap::Off;
    machine.send(SessionEvent::Engine(EngineReadiness::Ready));
    machine.settings.double_tap = DoubleTap::HandsFree;
    assert!(
        discarded(&machine.release(10.1)).is_empty(),
        "released like any other hold"
    );
    assert_eq!(machine.state.tap(), None, "and it arms nothing");
}

/// 5j
#[test]
fn r5j_a_hands_free_recording_stays_one_whatever_the_setting_becomes() {
    for setting in [DoubleTap::Prompt, DoubleTap::Off] {
        let mut machine = Machine::new();
        double_tap(&mut machine, 10.0);
        machine.started(ID2);
        machine.settings.double_tap = setting;
        machine.send(SessionEvent::Engine(EngineReadiness::Ready));
        assert!(
            machine.release(10.4).is_empty(),
            "its starting press still stops nothing"
        );
        expect_recording(&machine, ID2);
        machine.trigger(Trigger::HoldPressed, 20.0);
        assert_eq!(
            machine.release(20.1),
            stop_effects(ID2),
            "and Hold to Talk still stops it"
        );
    }
}
