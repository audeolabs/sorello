//! What the pill shows (P1 to P4).

use sorello_core::{
    ClipboardReason, DictationStyle, DoubleTap, EngineFailure, EngineReadiness, InsertionFailure,
    Listening, NoticeKind, NoticeMessage, PillContent, SessionEvent, SessionSettings, SessionState,
    TimerId, Trigger, TriggerMode,
};

use crate::support::{ID1, ID2, Machine, at};

fn pill(machine: &Machine) -> PillContent {
    PillContent::of(&machine.state)
}

/// P4
#[test]
fn p4_hidden_when_nothing_is_going_on() {
    assert_eq!(PillContent::of(&SessionState::new()), PillContent::Hidden);
    assert_eq!(pill(&Machine::new()), PillContent::Hidden);
}

/// P1
#[test]
fn p1_listening_while_starting_and_recording() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 10.0);
    let listening = PillContent::Listening(Listening {
        id: ID1,
        mode: TriggerMode::Hold,
        style: DictationStyle::Plain,
        since: at(10.0),
    });
    assert_eq!(pill(&machine), listening, "starting");
    machine.started(ID1);
    assert_eq!(pill(&machine), listening, "recording");
}

/// P1
#[test]
fn p1_listening_outranks_an_error_and_the_wait() {
    let mut machine = Machine::new();
    machine.record_hold(1.0, 2.0);
    machine.press(TriggerMode::Toggle, 5.0);
    machine.fire(TimerId::CaptureStart(ID2));
    assert_eq!(
        machine.state.notice().map(|notice| notice.kind()),
        Some(NoticeKind::Error)
    );
    machine.press(TriggerMode::Toggle, 6.0);
    assert!(matches!(
        pill(&machine),
        PillContent::Listening(Listening {
            mode: TriggerMode::Toggle,
            ..
        })
    ));
}

/// P2
#[test]
fn p2_an_error_outranks_the_wait() {
    let mut machine = Machine::new();
    machine.record_hold(1.0, 2.0);
    machine.press(TriggerMode::Hold, 5.0);
    machine.fire(TimerId::CaptureStart(ID2));
    let notice = machine.state.notice().copied().expect("an error notice");
    assert_eq!(pill(&machine), PillContent::Notice(notice));
}

/// P2
#[test]
fn p2_waiting_while_any_dictation_remains() {
    let mut machine = Machine::new();
    let id = machine.record_hold(1.0, 2.0);
    assert_eq!(
        pill(&machine),
        PillContent::Waiting(sorello_core::WaitReason::Transcribing),
        "transcribing"
    );
    machine.transcript(id, "Invented");
    assert_eq!(
        pill(&machine),
        PillContent::Waiting(sorello_core::WaitReason::Transcribing),
        "inserting"
    );
}

/// P2
#[test]
fn p2_waiting_explains_a_model_still_preparing() {
    let mut machine = Machine::with(EngineReadiness::Preparing, SessionSettings::new());
    machine.record_hold(1.0, 2.0);
    assert_eq!(
        pill(&machine),
        PillContent::Waiting(sorello_core::WaitReason::PreparingModel)
    );
    machine.send(SessionEvent::Engine(EngineReadiness::Failed(
        EngineFailure::LoadFailed,
    )));
    assert_eq!(
        pill(&machine),
        PillContent::Waiting(sorello_core::WaitReason::PreparingModel)
    );
}

/// P3
#[test]
fn p3_the_wait_outranks_information() {
    let mut machine = Machine::new();
    let quiet = machine.record_hold(1.0, 2.0);
    machine.record_hold(4.0, 2.0);
    machine.transcript(quiet, "");
    assert_eq!(
        machine.state.notice().map(|notice| notice.kind()),
        Some(NoticeKind::Information)
    );
    assert_eq!(
        pill(&machine),
        PillContent::Waiting(sorello_core::WaitReason::Transcribing)
    );
}

/// P3
#[test]
fn p3_information_when_nothing_else_is_going_on() {
    let mut machine = Machine::new();
    let quiet = machine.record_hold(1.0, 2.0);
    machine.transcript(quiet, "");
    let notice = machine.state.notice().copied().expect("nothing heard");
    assert_eq!(pill(&machine), PillContent::Notice(notice));
}

/// P1: prompt style is shown, and a hands-free recording is the listening pill in toggle mode.
#[test]
fn p1_the_listening_pill_carries_mode_and_style() {
    let mut prompt = Machine::with_settings(SessionSettings {
        double_tap: DoubleTap::Prompt,
        ..SessionSettings::new()
    });
    prompt.press(TriggerMode::Hold, 10.0);
    prompt.release(10.1);
    prompt.press(TriggerMode::Hold, 10.3);
    assert_eq!(
        pill(&prompt),
        PillContent::Listening(Listening {
            id: ID2,
            mode: TriggerMode::Hold,
            style: DictationStyle::Prompt,
            since: at(10.3)
        })
    );

    let mut hands_free = Machine::new();
    hands_free.press(TriggerMode::Hold, 10.0);
    hands_free.release(10.1);
    hands_free.trigger(Trigger::HoldPressed, 10.3);
    assert_eq!(
        pill(&hands_free),
        PillContent::Listening(Listening {
            id: ID2,
            mode: TriggerMode::Toggle,
            style: DictationStyle::Plain,
            since: at(10.3)
        })
    );
}

/// P5: every notice has a line to show.
#[test]
fn p5_every_notice_has_text() {
    let failures = [
        EngineFailure::ModelMissing,
        EngineFailure::ModelCorrupt,
        EngineFailure::LoadFailed,
        EngineFailure::RecogniserPanicked,
    ];
    let reasons = [
        ClipboardReason::ModifiersStillDown,
        ClipboardReason::ScreenLocked,
        ClipboardReason::TargetChanged,
        ClipboardReason::TargetElevated,
    ];
    let insertion = [
        InsertionFailure::ClipboardUnavailable,
        InsertionFailure::EventPostFailed,
        InsertionFailure::CommandNotPosted,
        InsertionFailure::Abandoned,
    ];
    let mut messages = vec![
        NoticeMessage::Busy,
        NoticeMessage::MicrophoneDenied,
        NoticeMessage::MicrophoneUnavailable,
        NoticeMessage::NothingHeard,
        NoticeMessage::TranscriptionFailed,
    ];
    messages.extend(failures.map(NoticeMessage::EngineFailed));
    messages.extend(reasons.map(NoticeMessage::LeftOnClipboard));
    messages.extend(insertion.map(NoticeMessage::InsertionFailed));
    for message in messages {
        assert!(!message.text().trim().is_empty(), "{message:?}");
        assert!(
            !message.text().contains('\u{2318}'),
            "{message:?} names a Mac key"
        );
    }
}

/// S8 and E27: a model lost to a recogniser's panic says that it stopped, not that it could not load; it did load.
#[test]
fn s8_a_model_lost_to_a_panic_says_it_stopped() {
    assert_eq!(
        NoticeMessage::EngineFailed(EngineFailure::RecogniserPanicked).text(),
        "The speech model stopped unexpectedly"
    );
}

/// S8: the elevated-target line says why the text was not pasted and what to do, in the form of the target-changed
/// line, as the UI specification words it (ui.md, 2.4).
#[test]
fn s8_the_elevated_target_line_says_why_and_what_to_do() {
    use sorello_core::{ClipboardReason, NoticeMessage};
    assert_eq!(
        NoticeMessage::LeftOnClipboard(ClipboardReason::TargetElevated).text(),
        "That window runs as administrator. Press Ctrl+V to paste."
    );
}

/// P1 (ruling A3): the listening pill names its dictation, so whatever draws it numbers nothing itself.
#[test]
fn p1_the_listening_pill_carries_its_dictations_id() {
    let mut machine = Machine::new();
    machine.record_hold(1.0, 2.0);
    let second = machine
        .press(TriggerMode::Toggle, 5.0)
        .expect("a second dictation");
    assert_eq!(second, ID2);
    let PillContent::Listening(listening) = pill(&machine) else {
        panic!("listening");
    };
    assert_eq!(listening.id, second);
    machine.started(second);
    assert!(matches!(pill(&machine), PillContent::Listening(Listening { id, .. }) if id == second));
}
