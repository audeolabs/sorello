//! Rule 5 with the double tap set to a prompt, and the parts of rule 5 that hold for any setting but Off.

use sorello_core::{
    DictationStyle, DoubleTap, InsertionOutcome, SessionEvent, SessionSettings, Trigger,
    TriggerMode,
};

use crate::support::{ID1, ID2, Machine, at, began, discarded, inserts};

fn machine(double_tap: DoubleTap) -> Machine {
    Machine::with_settings(SessionSettings {
        double_tap,
        ..SessionSettings::new()
    })
}

/// The style of the dictation a Hold to Talk press began, or `None` if it began none.
fn press_style(machine: &mut Machine, seconds: f64) -> Option<DictationStyle> {
    machine.press(TriggerMode::Hold, seconds)?;
    machine.state.capture().live().map(|live| live.style())
}

/// Releases the hold and says whether its dictation was discarded as a tap.
fn release_discards(machine: &mut Machine, seconds: f64) -> bool {
    let id = machine.live().expect("a hold to release");
    discarded(&machine.release(seconds)) == vec![id]
}

fn interrupted_release_discards(machine: &mut Machine, seconds: f64) -> bool {
    let id = machine.live().expect("a hold to release");
    discarded(&machine.release_interrupted(seconds)) == vec![id]
}

/// 5b, 5c, 5d
#[test]
fn r5d_a_tap_then_a_press_begins_a_prompt_dictation() {
    let mut machine = machine(DoubleTap::Prompt);
    assert_eq!(
        press_style(&mut machine, 10.0),
        Some(DictationStyle::Plain),
        "a first press is an ordinary hold"
    );
    assert!(
        release_discards(&mut machine, 10.1),
        "a 0.1 s hold is a tap, discarded"
    );
    assert_eq!(
        machine.state.tap().map(|arm| arm.release_time()),
        Some(at(10.1))
    );
    assert_eq!(
        press_style(&mut machine, 10.4),
        Some(DictationStyle::Prompt),
        "a press 0.3 s later is a prompt"
    );
    assert_eq!(machine.state.tap(), None, "the arm is used up");
    assert_eq!(
        machine.state.capture().live().map(|live| live.mode()),
        Some(TriggerMode::Hold)
    );
    assert!(
        !release_discards(&mut machine, 12.0),
        "the prompt dictation is long enough to transcribe"
    );
}

/// 5b
#[test]
fn r5b_a_tap_released_while_starting_still_arms() {
    let mut machine = machine(DoubleTap::Prompt);
    machine.press(TriggerMode::Hold, 10.0);
    assert!(
        release_discards(&mut machine, 10.1),
        "discarded although the capture never started"
    );
    assert_eq!(
        press_style(&mut machine, 10.3),
        Some(DictationStyle::Prompt)
    );
}

/// 5e
#[test]
fn r5e_a_late_press_is_an_ordinary_hold() {
    let mut machine = machine(DoubleTap::Prompt);
    press_style(&mut machine, 10.0);
    assert!(release_discards(&mut machine, 10.1));
    assert_eq!(
        press_style(&mut machine, 10.51),
        Some(DictationStyle::Plain),
        "0.41 s after the release"
    );
    assert!(!release_discards(&mut machine, 11.0), "an ordinary hold");
    assert_eq!(
        machine.state.tap(),
        None,
        "the expired arm leaves nothing behind"
    );
}

/// 5b
#[test]
fn r5b_a_long_first_hold_neither_arms_nor_is_discarded() {
    let mut machine = machine(DoubleTap::Prompt);
    press_style(&mut machine, 10.0);
    assert!(
        !release_discards(&mut machine, 10.5),
        "a 0.5 s hold is transcribed"
    );
    assert_eq!(machine.state.tap(), None);
}

/// 5b, 5d: exactly 0.3 s is not a tap; exactly 0.4 s is inside the window.
#[test]
fn r5b_r5d_boundaries_are_exact() {
    let mut exact = machine(DoubleTap::Prompt);
    press_style(&mut exact, 100.0);
    assert!(
        !release_discards(&mut exact, 100.3),
        "100.0 to 100.3 is exactly the minimum, not a tap"
    );
    assert_eq!(exact.state.tap(), None);

    let mut window = machine(DoubleTap::Prompt);
    press_style(&mut window, 10.0);
    assert!(release_discards(&mut window, 10.1));
    assert_eq!(
        press_style(&mut window, 10.5),
        Some(DictationStyle::Prompt),
        "10.1 to 10.5 is exactly the window"
    );

    let mut late = machine(DoubleTap::Prompt);
    press_style(&mut late, 1000.0);
    assert!(
        release_discards(&mut late, 1_000.299_999),
        "just under the minimum is a tap"
    );
    assert_eq!(
        press_style(&mut late, 1_000.700_001),
        Some(DictationStyle::Plain),
        "just past the window"
    );
}

/// 5k
#[test]
fn r5k_with_the_double_tap_off_nothing_is_a_tap() {
    let mut machine = machine(DoubleTap::Off);
    press_style(&mut machine, 10.0);
    machine.started(ID1);
    assert!(
        !release_discards(&mut machine, 10.05),
        "no minimum hold when off"
    );
    machine.ended(ID1, 0.05);
    assert_eq!(
        press_style(&mut machine, 10.1),
        Some(DictationStyle::Plain),
        "no prompt style when off"
    );
}

/// 5e
#[test]
fn r5e_another_trigger_between_the_tap_and_the_press_clears_the_arm() {
    for other in [
        Trigger::PasteAgainPressed,
        Trigger::CancelPressed,
        Trigger::PillCancelClicked,
        Trigger::PillStopClicked,
        Trigger::SystemInterrupted,
        Trigger::HoldReleased(sorello_core::ReleaseOrigin::KeyUp),
        Trigger::HoldAbandoned,
    ] {
        let mut machine = machine(DoubleTap::Prompt);
        press_style(&mut machine, 10.0);
        release_discards(&mut machine, 10.1);
        machine.trigger(other, 10.2);
        assert_eq!(
            press_style(&mut machine, 10.3),
            Some(DictationStyle::Plain),
            "{other:?} clears the arm"
        );
    }
}

/// 5e, 7a
#[test]
fn r5e_a_toggle_press_between_the_tap_and_the_press_prevents_the_prompt() {
    let mut machine = machine(DoubleTap::Prompt);
    press_style(&mut machine, 10.0);
    release_discards(&mut machine, 10.1);
    assert_eq!(
        machine.press(TriggerMode::Toggle, 10.2),
        Some(ID2),
        "the toggle press begins its own dictation"
    );
    assert_eq!(
        machine.press(TriggerMode::Hold, 10.3),
        None,
        "a hold press during a toggle recording begins nothing"
    );
    machine.trigger(Trigger::CancelPressed, 10.4);
    assert_eq!(
        press_style(&mut machine, 10.45),
        Some(DictationStyle::Plain),
        "and the arm is gone"
    );
}

/// 5f
#[test]
fn r5f_another_trigger_during_the_first_hold_stops_it_arming() {
    let mut toggled = machine(DoubleTap::Prompt);
    press_style(&mut toggled, 20.0);
    assert!(
        toggled.trigger(Trigger::TogglePressed, 20.05).is_empty(),
        "ignored during a hold"
    );
    assert!(
        release_discards(&mut toggled, 20.1),
        "still a tap, so discarded"
    );
    assert_eq!(toggled.state.tap(), None, "but it does not arm");

    let mut pasted = machine(DoubleTap::Prompt);
    press_style(&mut pasted, 20.0);
    pasted.trigger(Trigger::PasteAgainPressed, 20.05);
    assert!(release_discards(&mut pasted, 20.1));
    assert_eq!(press_style(&mut pasted, 20.2), Some(DictationStyle::Plain));
}

/// 5f, 6a
#[test]
fn r5f_escape_during_the_first_hold_ends_the_double_tap() {
    let mut machine = machine(DoubleTap::Prompt);
    press_style(&mut machine, 20.0);
    assert_eq!(
        discarded(&machine.trigger(Trigger::CancelPressed, 20.05)),
        vec![ID1]
    );
    assert!(
        machine.release(20.1).is_empty(),
        "the release of a cancelled hold is ignored"
    );
    assert_eq!(press_style(&mut machine, 20.2), Some(DictationStyle::Plain));
}

/// 5f, 7b
#[test]
fn r5f_a_chord_ends_the_double_tap() {
    let mut first = machine(DoubleTap::Prompt);
    press_style(&mut first, 20.0);
    first.trigger(Trigger::HoldAbandoned, 20.1);
    assert_eq!(
        press_style(&mut first, 20.2),
        Some(DictationStyle::Plain),
        "a chord on the first press never arms"
    );

    let mut second = machine(DoubleTap::Prompt);
    press_style(&mut second, 20.0);
    release_discards(&mut second, 20.1);
    assert_eq!(press_style(&mut second, 20.2), Some(DictationStyle::Prompt));
    assert_eq!(
        discarded(&second.trigger(Trigger::HoldAbandoned, 20.25)),
        vec![ID2],
        "the chord discards it"
    );
    assert_eq!(
        press_style(&mut second, 20.3),
        Some(DictationStyle::Plain),
        "and nothing is armed"
    );
}

/// 5c
#[test]
fn r5c_only_a_genuine_key_up_arms() {
    let mut interrupted = machine(DoubleTap::Prompt);
    press_style(&mut interrupted, 1.0);
    assert!(
        interrupted_release_discards(&mut interrupted, 1.1),
        "still a tap, so discarded"
    );
    assert_eq!(
        press_style(&mut interrupted, 1.3),
        Some(DictationStyle::Plain),
        "but it never arms"
    );

    let mut genuine = machine(DoubleTap::Prompt);
    press_style(&mut genuine, 1.0);
    release_discards(&mut genuine, 1.1);
    assert_eq!(press_style(&mut genuine, 1.3), Some(DictationStyle::Prompt));
}

/// 5c: a tap while busy is discarded but never arms.
#[test]
fn r5c_a_hold_that_began_while_busy_never_arms() {
    let mut machine = machine(DoubleTap::Prompt);
    let older = machine.record_hold(1.0, 2.0);
    press_style(&mut machine, 10.0);
    assert!(
        release_discards(&mut machine, 10.1),
        "a tap is discarded even while busy"
    );
    assert_eq!(machine.state.tap(), None, "but it arms only from idle");
    assert_eq!(press_style(&mut machine, 10.2), Some(DictationStyle::Plain));
    assert_eq!(machine.stages().first().map(|(id, _)| *id), Some(older));
}

/// 5n
#[test]
fn r5n_a_quick_prompt_hold_is_discarded_and_never_arms() {
    let mut machine = machine(DoubleTap::Prompt);
    press_style(&mut machine, 10.0);
    release_discards(&mut machine, 10.1);
    assert_eq!(
        press_style(&mut machine, 10.2),
        Some(DictationStyle::Prompt)
    );
    assert!(
        release_discards(&mut machine, 10.25),
        "a quick prompt hold is discarded"
    );
    assert_eq!(
        press_style(&mut machine, 10.3),
        Some(DictationStyle::Plain),
        "and never arms another tap"
    );
}

/// 5j
#[test]
fn r5j_turning_the_double_tap_off_forgets_the_arm() {
    let mut machine = machine(DoubleTap::Prompt);
    press_style(&mut machine, 10.0);
    release_discards(&mut machine, 10.1);
    machine.settings.double_tap = DoubleTap::Off;
    machine.send(SessionEvent::Engine(sorello_core::EngineReadiness::Ready));
    machine.settings.double_tap = DoubleTap::Prompt;
    assert_eq!(machine.state.tap(), None);
    assert_eq!(press_style(&mut machine, 10.2), Some(DictationStyle::Plain));
}

/// 5j
#[test]
fn r5j_a_hold_pressed_while_off_is_not_a_tap_when_the_setting_comes_on() {
    let mut machine = machine(DoubleTap::Off);
    press_style(&mut machine, 10.0);
    machine.started(ID1);
    machine.settings.double_tap = DoubleTap::Prompt;
    assert!(
        !release_discards(&mut machine, 10.2),
        "this hold never took part in the double tap"
    );
    assert_eq!(machine.state.tap(), None);
}

/// 5j
#[test]
fn r5j_turning_the_double_tap_off_during_a_hold_takes_it_out() {
    let mut machine = machine(DoubleTap::Prompt);
    press_style(&mut machine, 10.0);
    machine.settings.double_tap = DoubleTap::Off;
    machine.send(SessionEvent::Engine(sorello_core::EngineReadiness::Ready));
    machine.settings.double_tap = DoubleTap::Prompt;
    assert!(
        !release_discards(&mut machine, 10.1),
        "released like any other hold"
    );
    assert_eq!(machine.state.tap(), None, "and it arms nothing");
}

/// 5j: a prompt hold taken out of the double tap is released like any other hold.
#[test]
fn r5j_turning_the_double_tap_off_during_a_prompt_hold_takes_it_out() {
    let mut machine = machine(DoubleTap::Prompt);
    press_style(&mut machine, 10.0);
    release_discards(&mut machine, 10.1);
    assert_eq!(
        press_style(&mut machine, 10.2),
        Some(DictationStyle::Prompt)
    );
    machine.started(ID2);
    machine.settings.double_tap = DoubleTap::Off;
    machine.send(SessionEvent::Engine(sorello_core::EngineReadiness::Ready));
    assert!(
        !release_discards(&mut machine, 10.3),
        "a quick release stops it"
    );
    assert_eq!(
        machine
            .stages()
            .iter()
            .map(|(id, _)| *id)
            .collect::<Vec<_>>(),
        vec![ID2]
    );
}

/// 5m
#[test]
fn r5m_the_prompt_style_stays_with_its_dictation_and_the_next_one_is_plain() {
    let mut machine = machine(DoubleTap::Prompt);
    press_style(&mut machine, 10.0);
    release_discards(&mut machine, 10.1);
    let prompt = machine
        .press(TriggerMode::Hold, 10.3)
        .expect("a prompt dictation");
    machine.started(prompt);
    machine.release(12.0);
    machine.ended(prompt, 1.7);
    let styles: Vec<_> = inserts(&machine.transcript(prompt, "Invented request"))
        .iter()
        .map(|r| r.style)
        .collect();
    assert_eq!(styles, vec![DictationStyle::Prompt]);
    machine.insertion(prompt, InsertionOutcome::Inserted, "Invented request");
    assert_eq!(press_style(&mut machine, 20.0), Some(DictationStyle::Plain));
}

/// 5e: triggers before the first press do not matter.
#[test]
fn r5e_triggers_before_the_first_press_do_not_matter() {
    let mut machine = machine(DoubleTap::Prompt);
    machine.trigger(Trigger::PasteAgainPressed, 1.0);
    press_style(&mut machine, 1.1);
    release_discards(&mut machine, 1.2);
    assert_eq!(press_style(&mut machine, 1.4), Some(DictationStyle::Prompt));
}

/// The arm, once used, cannot be used by a third press.
#[test]
fn r5d_a_second_press_uses_the_arm_up() {
    let mut machine = machine(DoubleTap::Prompt);
    press_style(&mut machine, 10.0);
    release_discards(&mut machine, 10.1);
    press_style(&mut machine, 10.2);
    assert!(
        began(&machine.trigger(Trigger::HoldPressed, 10.25)).is_none(),
        "a hold cannot be pressed twice"
    );
}
