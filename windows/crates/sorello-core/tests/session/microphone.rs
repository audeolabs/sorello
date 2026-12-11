//! M1 to M4 (ruling A2): what the session knows of the microphone, learnt only from how captures start. The view
//! carries it, for the status line and setup.

use sorello_core::{
    CaptureFailure, CaptureReport, MicrophoneState, SessionEvent, SessionView, TimerId, TriggerMode,
};

use crate::support::{ID1, ID2, ID3, Machine};

fn microphone(machine: &Machine) -> MicrophoneState {
    let known = machine.state.microphone();
    assert_eq!(
        SessionView::of(&machine.state).microphone,
        known,
        "the view says what the state knows"
    );
    known
}

fn fail_start(machine: &mut Machine, id: sorello_core::DictationId, failure: CaptureFailure) {
    machine.send(SessionEvent::Capture(id, CaptureReport::Failed(failure)));
}

/// M1: nothing is known until a capture has been tried.
#[test]
fn m1_nothing_is_known_at_launch_or_while_the_first_start_is_under_way() {
    let mut machine = Machine::new();
    assert_eq!(microphone(&machine), MicrophoneState::Unknown);
    machine.press(TriggerMode::Hold, 1.0);
    assert_eq!(microphone(&machine), MicrophoneState::Unknown);
}

/// M2: a capture that starts means the microphone opened.
#[test]
fn m2_a_start_that_succeeds_means_opened() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Toggle, 1.0);
    machine.started(ID1);
    assert_eq!(microphone(&machine), MicrophoneState::Opened);
    machine.trigger(sorello_core::Trigger::TogglePressed, 2.0);
    machine.ended(ID1, 1.0);
    machine.transcript(ID1, "invented words");
    machine.insertion(
        ID1,
        sorello_core::InsertionOutcome::Inserted,
        "Invented words.",
    );
    machine.expect_settled();
    assert_eq!(
        microphone(&machine),
        MicrophoneState::Opened,
        "it stays known"
    );
}

/// M3: a start refused for access means denied; a later start that succeeds clears it.
#[test]
fn m3_access_denied_means_denied_until_a_start_succeeds() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 1.0);
    machine.started(ID1);
    machine.trigger(sorello_core::Trigger::CancelPressed, 1.5);
    machine.press(TriggerMode::Hold, 2.0);
    fail_start(&mut machine, ID2, CaptureFailure::AccessDenied);
    assert_eq!(
        microphone(&machine),
        MicrophoneState::Denied,
        "even after it had opened"
    );
    machine.press(TriggerMode::Hold, 3.0);
    machine.started(ID3);
    assert_eq!(
        microphone(&machine),
        MicrophoneState::Opened,
        "the denial is cleared"
    );
}

/// M4: a start that fails for another reason, or never answers, says nothing about access: what was known stays.
#[test]
fn m4_other_failures_leave_what_was_known() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 1.0);
    fail_start(&mut machine, ID1, CaptureFailure::DeviceUnavailable);
    assert_eq!(microphone(&machine), MicrophoneState::Unknown);

    machine.press(TriggerMode::Hold, 2.0);
    fail_start(&mut machine, ID2, CaptureFailure::AccessDenied);
    machine.press(TriggerMode::Hold, 3.0);
    fail_start(&mut machine, ID3, CaptureFailure::Failed);
    assert_eq!(microphone(&machine), MicrophoneState::Denied);
    let id = machine.press(TriggerMode::Hold, 4.0).expect("a start");
    machine.fire(TimerId::CaptureStart(id));
    assert_eq!(
        microphone(&machine),
        MicrophoneState::Denied,
        "the start timer says nothing"
    );
}

/// M2, M3 through G1: a report for a dictation the session no longer holds changes nothing, this included.
#[test]
fn m_a_stale_report_changes_nothing() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 1.0);
    machine.trigger(sorello_core::Trigger::CancelPressed, 1.1);
    machine.started(ID1);
    assert_eq!(microphone(&machine), MicrophoneState::Unknown);
    fail_start(&mut machine, ID1, CaptureFailure::AccessDenied);
    assert_eq!(microphone(&machine), MicrophoneState::Unknown);
}
