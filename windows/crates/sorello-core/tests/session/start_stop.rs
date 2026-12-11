//! Rules 1, 3, 4 and 10: starting, recording, stopping, and failing to start.

use sorello_core::{
    AfterStart, Capture, CaptureFailure, CaptureReport, DictationEnding, DictationStyle, DoubleTap,
    DrainTimer, EngineFailure, EngineReadiness, MicrophoneId, NoticeMessage, Phase, PillContent,
    RunLogOutcome, SessionEffect, SessionEvent, SessionSettings, SpeechFailure, TimerId, Trigger,
    TriggerMode, WaitReason, timing,
};

use crate::support::{
    ID1, ID2, ID3, Machine, at, began, completions, discarded, records, secs, shown_notices,
};

fn begin_effects(
    id: sorello_core::DictationId,
    microphone: Option<MicrophoneId>,
) -> Vec<SessionEffect> {
    vec![
        SessionEffect::Begin { id, microphone },
        SessionEffect::SetTimer(TimerId::CaptureStart(id), timing::CAPTURE_START),
    ]
}

fn stop_effects(id: sorello_core::DictationId) -> Vec<SessionEffect> {
    vec![
        SessionEffect::StopCapture(id),
        SessionEffect::CancelTimer(TimerId::CaptureLimit(id)),
        SessionEffect::SetTimer(TimerId::CaptureDrain(id), timing::CAPTURE_DRAIN),
    ]
}

fn recording(mode: TriggerMode, settings: SessionSettings) -> Machine {
    let mut machine = Machine::with_settings(settings);
    machine.press(mode, 10.0);
    machine.started(ID1);
    machine
}

fn expect_stopped(machine: &Machine, effects: &[SessionEffect]) {
    assert_eq!(effects, stop_effects(ID1));
    assert_eq!(*machine.state.capture(), Capture::Idle);
    assert_eq!(
        machine.stages(),
        vec![(ID1, Phase::Draining(DrainTimer::Armed))]
    );
}

// MARK: Rule 1

/// 1a
#[test]
fn r1a_a_hold_press_while_idle_begins_a_dictation() {
    let mut machine = Machine::new();
    let effects = machine.trigger(Trigger::HoldPressed, 10.0);
    assert_eq!(effects, begin_effects(ID1, None));
    let live = machine
        .state
        .capture()
        .live()
        .copied()
        .expect("a live dictation");
    assert_eq!(live.id(), ID1);
    assert_eq!(live.mode(), TriggerMode::Hold);
    assert_eq!(live.style(), DictationStyle::Plain);
    assert_eq!(live.press_time(), at(10.0));
    assert!(matches!(
        machine.state.capture(),
        Capture::Starting {
            then: AfterStart::Record,
            ..
        }
    ));
}

/// 1a
#[test]
fn r1a_a_toggle_press_while_idle_begins_a_toggle_dictation() {
    let mut machine = Machine::new();
    assert_eq!(
        machine.trigger(Trigger::TogglePressed, 10.0),
        begin_effects(ID1, None)
    );
    assert_eq!(
        machine.state.capture().live().map(|live| live.mode()),
        Some(TriggerMode::Toggle)
    );
}

/// 1b
#[test]
fn r1b_the_chosen_microphone_is_read_at_the_press() {
    let chosen = MicrophoneId::new("endpoint-a");
    let mut machine = Machine::with_settings(SessionSettings {
        microphone: Some(chosen.clone()),
        ..SessionSettings::new()
    });
    assert_eq!(
        machine.trigger(Trigger::HoldPressed, 10.0),
        begin_effects(ID1, Some(chosen.clone()))
    );
    machine.settings.microphone = None;
    machine.started(ID1);
    machine.release(12.0);
    assert!(
        machine
            .log
            .iter()
            .filter(|effect| matches!(effect, SessionEffect::Begin { .. }))
            .count()
            == 1,
        "a later change does not begin anything again"
    );
}

/// G2
#[test]
fn g2_ids_only_grow() {
    let mut machine = Machine::new();
    assert_eq!(machine.record_hold(10.0, 2.0), ID1);
    assert_eq!(machine.record_hold(20.0, 2.0), ID2);
}

/// 1c
#[test]
fn r1c_a_press_with_three_dictations_shows_busy_and_begins_nothing() {
    let mut machine = Machine::new();
    machine.record_hold(10.0, 2.0);
    machine.record_hold(20.0, 2.0);
    machine.record_hold(30.0, 2.0);
    assert_eq!(machine.state.dictation_count(), 3);
    let effects = machine.trigger(Trigger::TogglePressed, 40.0);
    assert_eq!(began(&effects), None);
    assert_eq!(*machine.state.capture(), Capture::Idle);
    assert_eq!(
        machine.state.notice().map(|notice| notice.message()),
        Some(NoticeMessage::Busy)
    );
}

/// 1c
#[test]
fn r1c_a_press_with_two_dictations_begins_the_third() {
    let mut machine = Machine::new();
    machine.record_hold(10.0, 2.0);
    machine.record_hold(20.0, 2.0);
    assert_eq!(machine.press(TriggerMode::Hold, 30.0), Some(ID3));
    assert_eq!(machine.state.dictation_count(), 3);
}

/// 1d
#[test]
fn r1d_a_failed_engine_shows_its_notice_and_begins_nothing() {
    let mut machine = Machine::with(
        EngineReadiness::Failed(EngineFailure::ModelCorrupt),
        SessionSettings::new(),
    );
    let effects = machine.trigger(Trigger::TogglePressed, 10.0);
    assert_eq!(began(&effects), None);
    assert_eq!(
        machine.state.notice().map(|notice| notice.message()),
        Some(NoticeMessage::EngineFailed(EngineFailure::ModelCorrupt))
    );
}

/// 1d: the busy check comes first.
#[test]
fn r1d_busy_is_told_before_a_failed_engine() {
    let mut machine = Machine::new();
    machine.record_hold(10.0, 2.0);
    machine.record_hold(20.0, 2.0);
    machine.record_hold(30.0, 2.0);
    machine.send(SessionEvent::Engine(EngineReadiness::Failed(
        EngineFailure::LoadFailed,
    )));
    machine.trigger(Trigger::HoldPressed, 40.0);
    assert_eq!(
        machine.state.notice().map(|notice| notice.message()),
        Some(NoticeMessage::Busy)
    );
}

/// 1e
#[test]
fn r1e_an_engine_still_preparing_does_not_block_recording() {
    let mut machine = Machine::with(EngineReadiness::Preparing, SessionSettings::new());
    assert_eq!(machine.press(TriggerMode::Hold, 10.0), Some(ID1));
}

/// 1f
#[test]
fn r1f_beginning_dismisses_the_notice() {
    let mut machine = Machine::new();
    let quiet = machine.record_hold(10.0, 1.5);
    machine.transcript(quiet, "");
    let notice = *machine.state.notice().expect("nothing heard is shown");
    let effects = machine.trigger(Trigger::HoldPressed, 20.0);
    assert_eq!(machine.state.notice(), None);
    assert_eq!(
        effects.first(),
        Some(&SessionEffect::CancelTimer(TimerId::Notice(notice.id())))
    );
}

// MARK: Rule 3

/// 3a
#[test]
fn r3a_started_moves_to_recording_and_arms_the_limit() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 10.0);
    let effects = machine.started(ID1);
    assert_eq!(
        effects,
        vec![
            SessionEffect::CancelTimer(TimerId::CaptureStart(ID1)),
            SessionEffect::SetTimer(TimerId::CaptureLimit(ID1), timing::CAPTURE_LIMIT),
        ]
    );
    assert!(matches!(machine.state.capture(), Capture::Recording(live) if live.id() == ID1));
}

/// 3b
#[test]
fn r3b_a_release_while_starting_is_applied_when_the_capture_starts() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 10.0);
    assert!(machine.release(11.0).is_empty(), "nothing to stop yet");
    assert!(matches!(
        machine.state.capture(),
        Capture::Starting {
            then: AfterStart::Stop,
            ..
        }
    ));
    let effects = machine.started(ID1);
    assert_eq!(
        effects,
        vec![
            SessionEffect::CancelTimer(TimerId::CaptureStart(ID1)),
            SessionEffect::StopCapture(ID1),
            SessionEffect::SetTimer(TimerId::CaptureDrain(ID1), timing::CAPTURE_DRAIN),
        ]
    );
    assert_eq!(*machine.state.capture(), Capture::Idle);
    assert_eq!(
        machine.stages(),
        vec![(ID1, Phase::Draining(DrainTimer::Armed))]
    );
}

/// 3b
#[test]
fn r3b_a_second_toggle_press_while_starting_is_applied_when_the_capture_starts() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Toggle, 10.0);
    assert!(machine.trigger(Trigger::TogglePressed, 10.5).is_empty());
    assert!(
        machine
            .started(ID1)
            .contains(&SessionEffect::StopCapture(ID1))
    );
    assert_eq!(machine.stages().len(), 1);
}

/// 3c
#[test]
fn r3c_a_started_report_while_recording_or_draining_does_nothing() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 10.0);
    machine.started(ID1);
    assert!(machine.started(ID1).is_empty());
    machine.release(12.0);
    assert!(machine.started(ID1).is_empty());
}

/// 3d
#[test]
fn r3d_reports_other_than_started_or_failed_while_starting_do_nothing() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 10.0);
    for report in [
        CaptureReport::Stalled,
        CaptureReport::Interrupted,
        CaptureReport::Ended { audio: secs(1.0) },
    ] {
        assert!(
            machine.send(SessionEvent::Capture(ID1, report)).is_empty(),
            "{report:?}"
        );
    }
    assert!(matches!(machine.state.capture(), Capture::Starting { .. }));
}

// MARK: Rule 4

/// 4a
#[test]
fn r4a_releasing_hold_to_talk_stops() {
    let mut machine = recording(TriggerMode::Hold, SessionSettings::new());
    let effects = machine.release(12.0);
    expect_stopped(&machine, &effects);
}

/// 4a
#[test]
fn r4a_an_interrupted_release_stops_too() {
    let mut machine = recording(TriggerMode::Hold, SessionSettings::new());
    let effects = machine.release_interrupted(12.0);
    expect_stopped(&machine, &effects);
}

/// 4a
#[test]
fn r4a_pressing_tap_to_toggle_again_stops() {
    let mut machine = recording(TriggerMode::Toggle, SessionSettings::new());
    let effects = machine.trigger(Trigger::TogglePressed, 12.0);
    expect_stopped(&machine, &effects);
}

/// 4a
#[test]
fn r4a_clicking_the_pill_in_toggle_mode_stops() {
    let mut machine = recording(TriggerMode::Toggle, SessionSettings::new());
    let effects = machine.trigger(Trigger::PillStopClicked, 12.0);
    expect_stopped(&machine, &effects);
}

/// 4a
#[test]
fn r4a_a_system_interruption_stops() {
    let mut machine = recording(TriggerMode::Toggle, SessionSettings::new());
    let effects = machine.trigger(Trigger::SystemInterrupted, 12.0);
    expect_stopped(&machine, &effects);
}

/// 4a
#[test]
fn r4a_a_capture_problem_while_recording_stops() {
    for report in [
        CaptureReport::Stalled,
        CaptureReport::Interrupted,
        CaptureReport::Failed(CaptureFailure::Failed),
        CaptureReport::Failed(CaptureFailure::AccessDenied),
    ] {
        let mut machine = recording(TriggerMode::Hold, SessionSettings::new());
        let effects = machine.send(SessionEvent::Capture(ID1, report));
        expect_stopped(&machine, &effects);
        assert_eq!(machine.state.notice(), None, "{report:?} shows nothing");
    }
}

/// 4b
#[test]
fn r4b_the_limit_timer_stops_without_cancelling_itself() {
    let mut machine = recording(TriggerMode::Toggle, SessionSettings::new());
    let effects = machine.fire(TimerId::CaptureLimit(ID1));
    assert_eq!(
        effects,
        vec![
            SessionEffect::StopCapture(ID1),
            SessionEffect::SetTimer(TimerId::CaptureDrain(ID1), timing::CAPTURE_DRAIN),
        ]
    );
    assert_eq!(
        machine.stages(),
        vec![(ID1, Phase::Draining(DrainTimer::Armed))]
    );
}

/// 4c
#[test]
fn r4c_the_microphone_can_be_asked_for_again_at_once() {
    let mut machine = recording(TriggerMode::Hold, SessionSettings::new());
    machine.release(12.0);
    assert_eq!(machine.press(TriggerMode::Hold, 12.1), Some(ID2));
}

/// 4d
#[test]
fn r4d_the_capture_ending_finishes_a_draining_dictation() {
    let mut machine = recording(TriggerMode::Hold, SessionSettings::new());
    machine.release(12.0);
    let effects = machine.ended(ID1, 2.0);
    assert_eq!(
        effects,
        vec![
            SessionEffect::CancelTimer(TimerId::CaptureDrain(ID1)),
            SessionEffect::FinishStream(ID1)
        ]
    );
    assert_eq!(
        machine.stages(),
        vec![(ID1, Phase::Transcribing { audio: secs(2.0) })]
    );
}

/// 4e
#[test]
fn r4e_too_little_audio_is_discarded_without_a_notice() {
    // A hold this short would be a tap of the double tap (rule 5), so the double tap is off.
    let mut machine = recording(
        TriggerMode::Hold,
        SessionSettings {
            double_tap: DoubleTap::Off,
            ..SessionSettings::new()
        },
    );
    machine.release(10.1);
    let effects = machine.ended(ID1, 0.1);
    assert_eq!(
        effects,
        vec![
            SessionEffect::CancelTimer(TimerId::CaptureDrain(ID1)),
            SessionEffect::Discard(ID1),
            SessionEffect::Complete(ID1, DictationEnding::Discarded),
        ]
    );
    assert_eq!(machine.state.notice(), None);
    machine.expect_settled();
}

/// 4e
#[test]
fn r4e_exactly_the_minimum_is_transcribed() {
    let mut machine = recording(
        TriggerMode::Hold,
        SessionSettings {
            double_tap: DoubleTap::Off,
            ..SessionSettings::new()
        },
    );
    machine.release(10.2);
    let effects = machine.send(SessionEvent::Capture(
        ID1,
        CaptureReport::Ended {
            audio: timing::MINIMUM_AUDIO,
        },
    ));
    assert!(effects.contains(&SessionEffect::FinishStream(ID1)));
}

/// 4f
#[test]
fn r4f_the_drain_timer_only_aborts() {
    let mut machine = recording(TriggerMode::Hold, SessionSettings::new());
    machine.release(12.0);
    assert_eq!(
        machine.fire(TimerId::CaptureDrain(ID1)),
        vec![SessionEffect::AbortCapture(ID1)]
    );
    assert_eq!(
        machine.stages(),
        vec![(ID1, Phase::Draining(DrainTimer::Fired))]
    );
    assert_eq!(
        machine.ended(ID1, 2.0),
        vec![SessionEffect::FinishStream(ID1)],
        "the fired timer is not cancelled"
    );
}

/// 4f: the drain timer and the capture's end, in either order.
#[test]
fn r4f_the_drain_timer_and_the_end_in_either_order() {
    let mut timer_first = recording(TriggerMode::Hold, SessionSettings::new());
    timer_first.release(12.0);
    timer_first.fire(TimerId::CaptureDrain(ID1));
    timer_first.ended(ID1, 2.0);

    let mut end_first = recording(TriggerMode::Hold, SessionSettings::new());
    end_first.release(12.0);
    end_first.ended(ID1, 2.0);
    assert!(
        end_first.fire(TimerId::CaptureDrain(ID1)).is_empty(),
        "a cancelled timer is stale"
    );
    assert_eq!(timer_first.stages(), end_first.stages());
}

/// 4g
#[test]
fn r4g_a_capture_event_while_draining_other_than_its_end_does_nothing() {
    let mut machine = recording(TriggerMode::Hold, SessionSettings::new());
    machine.release(12.0);
    for report in [
        CaptureReport::Started,
        CaptureReport::Stalled,
        CaptureReport::Interrupted,
        CaptureReport::Failed(CaptureFailure::Failed),
    ] {
        assert!(
            machine.send(SessionEvent::Capture(ID1, report)).is_empty(),
            "{report:?}"
        );
    }
    assert_eq!(
        machine.stages(),
        vec![(ID1, Phase::Draining(DrainTimer::Armed))]
    );
}

/// 4g
#[test]
fn r4g_a_capture_event_for_a_dictation_past_draining_does_nothing() {
    let mut machine = Machine::new();
    let id = machine.record_hold(10.0, 2.0);
    for report in [
        CaptureReport::Started,
        CaptureReport::Stalled,
        CaptureReport::Failed(CaptureFailure::Failed),
        CaptureReport::Ended { audio: secs(3.0) },
    ] {
        assert!(
            machine.send(SessionEvent::Capture(id, report)).is_empty(),
            "transcribing, {report:?}"
        );
    }
    machine.transcript(id, "Invented words");
    for report in [
        CaptureReport::Stalled,
        CaptureReport::Ended { audio: secs(3.0) },
    ] {
        assert!(
            machine.send(SessionEvent::Capture(id, report)).is_empty(),
            "inserting, {report:?}"
        );
    }
}

/// 4h
#[test]
fn r4h_a_capture_that_ends_while_recording_goes_straight_to_its_transcript() {
    let mut machine = recording(TriggerMode::Toggle, SessionSettings::new());
    let effects = machine.ended(ID1, 4.0);
    assert_eq!(
        effects,
        vec![
            SessionEffect::StopCapture(ID1),
            SessionEffect::CancelTimer(TimerId::CaptureLimit(ID1)),
            SessionEffect::FinishStream(ID1),
        ]
    );
    assert_eq!(*machine.state.capture(), Capture::Idle);
    assert_eq!(
        machine.stages(),
        vec![(ID1, Phase::Transcribing { audio: secs(4.0) })]
    );
}

/// 4h
#[test]
fn r4h_a_capture_that_ends_while_recording_with_too_little_audio_is_discarded() {
    let mut machine = recording(TriggerMode::Toggle, SessionSettings::new());
    let effects = machine.ended(ID1, 0.05);
    assert_eq!(discarded(&effects), vec![ID1]);
    assert_eq!(shown_notices(&effects), 0);
    machine.expect_settled();
}

// MARK: Rule 10

/// 10a
#[test]
fn r10a_the_start_timer_discards_and_shows_the_microphone_notice() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 10.0);
    let effects = machine.fire(TimerId::CaptureStart(ID1));
    assert_eq!(discarded(&effects), vec![ID1]);
    assert!(
        !effects.contains(&SessionEffect::CancelTimer(TimerId::CaptureStart(ID1))),
        "a fired timer is not cancelled"
    );
    assert_eq!(
        machine.state.notice().map(|notice| notice.message()),
        Some(NoticeMessage::MicrophoneUnavailable)
    );
    machine.expect_settled();
}

/// 10b
#[test]
fn r10b_a_failure_while_starting_discards_and_shows_the_microphone_notice() {
    for failure in [CaptureFailure::DeviceUnavailable, CaptureFailure::Failed] {
        let mut machine = Machine::new();
        machine.press(TriggerMode::Toggle, 10.0);
        let effects = machine.send(SessionEvent::Capture(ID1, CaptureReport::Failed(failure)));
        assert_eq!(
            effects[0],
            SessionEffect::CancelTimer(TimerId::CaptureStart(ID1))
        );
        assert_eq!(discarded(&effects), vec![ID1]);
        assert_eq!(
            machine.state.notice().map(|notice| notice.message()),
            Some(NoticeMessage::MicrophoneUnavailable)
        );
        machine.expect_settled();
    }
}

/// 10c
#[test]
fn r10c_access_denied_while_starting_says_where_to_allow_the_microphone() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 10.0);
    let effects = machine.send(SessionEvent::Capture(
        ID1,
        CaptureReport::Failed(CaptureFailure::AccessDenied),
    ));
    assert_eq!(discarded(&effects), vec![ID1]);
    assert_eq!(
        machine.state.notice().map(|notice| notice.message()),
        Some(NoticeMessage::MicrophoneDenied)
    );
    machine.expect_settled();
    assert_eq!(
        machine.press(TriggerMode::Hold, 20.0),
        Some(ID2),
        "the next press tries again"
    );
}

/// 10d
#[test]
fn r10d_the_start_timer_and_the_failure_in_either_order_end_the_dictation_once() {
    let mut timer_first = Machine::new();
    timer_first.press(TriggerMode::Hold, 10.0);
    timer_first.fire(TimerId::CaptureStart(ID1));
    let late = SessionEvent::Capture(ID1, CaptureReport::Failed(CaptureFailure::Failed));
    assert!(timer_first.send(late.clone()).is_empty());
    timer_first.expect_settled();

    let mut failure_first = Machine::new();
    failure_first.press(TriggerMode::Hold, 10.0);
    failure_first.send(late);
    assert!(failure_first.fire(TimerId::CaptureStart(ID1)).is_empty());
    failure_first.expect_settled();
    assert_eq!(timer_first.state, failure_first.state);
}

/// 1d, 10e and P2 for every engine failure. A model lost to a recogniser's panic (ruling E27) is handled as one
/// that could not load, everywhere but in its words: a dictation already recorded still waits as for a model
/// preparing, a press begins nothing and shows the failure's own notice, and the transcript the engine could not
/// make ends the dictation as a failed transcription, in the Run Log too.
#[test]
fn r1d_every_engine_failure_is_handled_alike_and_named_in_its_own_words() {
    let failures = [
        EngineFailure::ModelMissing,
        EngineFailure::ModelCorrupt,
        EngineFailure::LoadFailed,
        EngineFailure::RecogniserPanicked,
    ];
    let mut words = Vec::new();
    for failure in failures {
        let mut machine = Machine::with(EngineReadiness::Preparing, SessionSettings::new());
        let waiting = machine.record_hold(1.0, 2.0);
        machine.send(SessionEvent::Engine(EngineReadiness::Failed(failure)));
        assert_eq!(
            PillContent::of(&machine.state),
            PillContent::Waiting(WaitReason::PreparingModel),
            "{failure:?}"
        );

        let effects = machine.trigger(Trigger::TogglePressed, 10.0);
        assert_eq!(began(&effects), None, "{failure:?}");
        let notice = NoticeMessage::EngineFailed(failure);
        assert_eq!(
            machine.state.notice().map(|notice| notice.message()),
            Some(notice),
            "{failure:?}"
        );
        words.push(notice.text());

        let unavailable = SpeechFailure::EngineUnavailable(failure);
        let effects = machine.send(SessionEvent::Transcript(waiting, Err(unavailable)));
        assert_eq!(
            completions(&effects),
            [(waiting, DictationEnding::TranscriptionFailed(unavailable))],
            "{failure:?}"
        );
        let outcomes: Vec<RunLogOutcome> = records(&effects).iter().map(|r| r.outcome).collect();
        assert_eq!(
            outcomes,
            [RunLogOutcome::TranscriptionFailed],
            "{failure:?}"
        );
        assert_eq!(
            machine.state.notice().map(|notice| notice.message()),
            Some(NoticeMessage::TranscriptionFailed),
            "{failure:?}"
        );
        machine.expect_settled();
    }
    let mut distinct = words.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(
        distinct.len(),
        words.len(),
        "each failure has its own words: {words:?}"
    );
}

/// 10e
#[test]
fn r10e_an_engine_failure_does_not_interrupt_a_recording() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 10.0);
    machine.started(ID1);
    let failed = EngineReadiness::Failed(EngineFailure::LoadFailed);
    assert!(machine.send(SessionEvent::Engine(failed)).is_empty());
    assert_eq!(machine.live(), Some(ID1));
    machine.release(15.0);
    machine.ended(ID1, 5.0);
    machine.send(SessionEvent::Transcript(
        ID1,
        Err(SpeechFailure::EngineUnavailable(EngineFailure::LoadFailed)),
    ));
    assert_eq!(
        machine.state.notice().map(|notice| notice.message()),
        Some(NoticeMessage::TranscriptionFailed)
    );
    machine.expect_settled();
}
