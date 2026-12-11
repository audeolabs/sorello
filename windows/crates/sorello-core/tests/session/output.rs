//! Rules 6 to 9, 11 and 12: cancelling, other triggers, order, insertion, Paste Again and notices. And the general
//! rule that a stale event changes nothing.

use sorello_core::{
    Capture, ClipboardReason, Composed, DictationEnding, DictationStyle, DrainTimer,
    InsertionFailure, InsertionOutcome, InsertionReport, InsertionRequest, NoticeId, NoticeKind,
    NoticeMessage, Output, Phase, ReplayId, RunLogEntry, RunLogOutcome, SessionEffect,
    SessionEvent, SessionSettings, SpeechFailure, TimerId, Trigger, TriggerMode, escape_consumed,
    timing,
};

use crate::support::{
    ID1, ID2, ID3, Machine, completions, discarded, inserts, records, secs, shown_notices,
};

// MARK: Rule 6

/// 6a
#[test]
fn r6a_cancelling_while_starting_discards_that_dictation() {
    for cancel in [Trigger::CancelPressed, Trigger::PillCancelClicked] {
        let mut machine = Machine::new();
        machine.press(TriggerMode::Toggle, 10.0);
        let effects = machine.trigger(cancel, 10.5);
        assert_eq!(
            effects,
            vec![
                SessionEffect::CancelTimer(TimerId::CaptureStart(ID1)),
                SessionEffect::Discard(ID1),
                SessionEffect::Complete(ID1, DictationEnding::Discarded),
            ]
        );
        assert!(escape_consumed(&effects));
        machine.expect_settled();
    }
}

/// 6a
#[test]
fn r6a_cancelling_while_recording_leaves_the_pipeline_alone() {
    let mut machine = Machine::new();
    let older = machine.record_hold(10.0, 2.0);
    let live = machine.press(TriggerMode::Hold, 13.0).expect("live");
    machine.started(live);
    let effects = machine.trigger(Trigger::CancelPressed, 14.0);
    assert_eq!(discarded(&effects), vec![ID2]);
    assert!(effects.contains(&SessionEffect::CancelTimer(TimerId::CaptureLimit(ID2))));
    assert_eq!(*machine.state.capture(), Capture::Idle);
    assert_eq!(
        machine.stages(),
        vec![(older, Phase::Transcribing { audio: secs(2.0) })]
    );
}

/// 6b
#[test]
fn r6b_cancelling_otherwise_discards_every_item_not_being_inserted() {
    let mut machine = Machine::new();
    let inserting = machine.record_hold(10.0, 2.0);
    let ready = machine.record_hold(13.0, 2.0);
    machine.transcript(inserting, "First invented line");
    machine.transcript(ready, "Second invented line");
    let draining = machine.press(TriggerMode::Hold, 16.0).expect("live");
    machine.started(draining);
    machine.release(17.0);
    assert_eq!(
        machine.stages(),
        vec![
            (ready, Phase::Ready("Second invented line".to_owned())),
            (ID3, Phase::Draining(DrainTimer::Armed)),
        ]
    );
    let effects = machine.trigger(Trigger::CancelPressed, 17.5);
    assert_eq!(
        effects,
        vec![
            SessionEffect::Discard(ready),
            SessionEffect::Complete(ready, DictationEnding::Discarded),
            SessionEffect::CancelTimer(TimerId::CaptureDrain(ID3)),
            SessionEffect::Discard(ID3),
            SessionEffect::Complete(ID3, DictationEnding::Discarded),
        ]
    );
    assert!(escape_consumed(&effects));
    assert!(machine.state.pipeline().is_empty());
    assert_eq!(machine.inserting(), Some(inserting));
}

/// 6b
#[test]
fn r6b_cancelling_a_transcribing_item_discards_it() {
    let mut machine = Machine::new();
    let id = machine.record_hold(10.0, 2.0);
    assert_eq!(
        discarded(&machine.trigger(Trigger::CancelPressed, 13.0)),
        vec![id]
    );
    machine.expect_settled();
}

/// 6b: a drained item whose drain timer fired is discarded without cancelling it again.
#[test]
fn r6b_cancelling_an_aborted_draining_item_cancels_no_timer() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 10.0);
    machine.started(ID1);
    machine.release(12.0);
    machine.fire(TimerId::CaptureDrain(ID1));
    let effects = machine.trigger(Trigger::CancelPressed, 15.0);
    assert_eq!(
        effects,
        vec![
            SessionEffect::Discard(ID1),
            SessionEffect::Complete(ID1, DictationEnding::Discarded)
        ]
    );
}

/// 6c
#[test]
fn r6c_a_paste_is_never_retracted() {
    let mut machine = Machine::new();
    let id = machine.record_hold(10.0, 2.0);
    machine.transcript(id, "Invented");
    let effects = machine.trigger(Trigger::CancelPressed, 13.0);
    assert!(
        effects.is_empty() && !escape_consumed(&effects),
        "Escape is not consumed"
    );
    assert_eq!(machine.inserting(), Some(id));
}

/// 6c
#[test]
fn r6c_a_replay_is_left_alone() {
    let mut machine = Machine::new();
    machine.dictate("Invented", 10.0);
    machine.trigger(Trigger::PasteAgainPressed, 20.0);
    let effects = machine.trigger(Trigger::CancelPressed, 20.1);
    assert!(effects.is_empty());
    assert_eq!(*machine.state.output(), Output::Replaying(ReplayId::new(1)));
}

/// 6d
#[test]
fn r6d_escape_with_nothing_to_cancel_is_not_consumed() {
    let mut machine = Machine::new();
    assert!(!escape_consumed(
        &machine.trigger(Trigger::CancelPressed, 10.0)
    ));
    machine.dictate("Invented", 11.0);
    assert!(
        !escape_consumed(&machine.trigger(Trigger::CancelPressed, 20.0)),
        "a notice or a remembered text is not cancelled"
    );
}

/// 6d: only a discard consumes Escape.
#[test]
fn r6d_escape_consumed_means_a_discard() {
    assert!(!escape_consumed(&[]));
    assert!(!escape_consumed(&[SessionEffect::CancelTimer(
        TimerId::Notice(NoticeId::new(1))
    )]));
    assert!(escape_consumed(&[SessionEffect::Discard(ID1)]));
}

// MARK: Rule 7

/// 7a
#[test]
fn r7a_a_toggle_press_during_a_hold_recording_is_ignored() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 10.0);
    machine.started(ID1);
    assert!(machine.trigger(Trigger::TogglePressed, 11.0).is_empty());
    assert_eq!(
        machine.state.capture().live().map(|live| live.mode()),
        Some(TriggerMode::Hold)
    );
}

/// 7a, 5h
#[test]
fn r7a_a_hold_press_during_a_toggle_recording_begins_nothing_and_its_release_stops_it() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Toggle, 10.0);
    machine.started(ID1);
    assert!(
        machine.trigger(Trigger::HoldPressed, 11.0).is_empty(),
        "the press begins nothing"
    );
    assert_eq!(
        machine.state.capture().live().map(|live| live.mode()),
        Some(TriggerMode::Toggle)
    );
    assert!(
        machine
            .release(11.5)
            .contains(&SessionEffect::StopCapture(ID1)),
        "its release stops the recording"
    );
}

/// 7b
#[test]
fn r7b_an_abandoned_hold_is_discarded_without_a_notice() {
    for started_first in [false, true] {
        let mut machine = Machine::new();
        machine.press(TriggerMode::Hold, 10.0);
        if started_first {
            machine.started(ID1);
        }
        let effects = machine.trigger(Trigger::HoldAbandoned, 10.2);
        assert_eq!(discarded(&effects), vec![ID1]);
        assert_eq!(shown_notices(&effects), 0);
        assert_eq!(machine.state.notice(), None);
        machine.expect_settled();
    }
}

/// 7b
#[test]
fn r7b_an_abandoned_hold_during_a_toggle_recording_does_nothing() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Toggle, 10.0);
    assert!(machine.trigger(Trigger::HoldAbandoned, 10.2).is_empty());
}

/// 7c
#[test]
fn r7c_a_release_with_no_hold_is_ignored() {
    let mut machine = Machine::new();
    assert!(machine.release(10.0).is_empty());
}

/// 7c
#[test]
fn r7c_a_key_still_down_after_the_limit_begins_nothing_until_pressed_again() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 10.0);
    machine.started(ID1);
    machine.fire(TimerId::CaptureLimit(ID1));
    assert!(machine.release(10.0 + 15.0 * 60.0 + 5.0).is_empty());
    assert_eq!(*machine.state.capture(), Capture::Idle);
    assert_eq!(machine.press(TriggerMode::Hold, 2000.0), Some(ID2));
}

/// 7d
#[test]
fn r7d_a_system_interruption_discards_a_dictation_still_starting() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 10.0);
    let effects = machine.trigger(Trigger::SystemInterrupted, 10.5);
    assert_eq!(discarded(&effects), vec![ID1]);
    assert_eq!(machine.state.notice(), None);
    machine.expect_settled();
}

/// 7d
#[test]
fn r7d_a_system_interruption_stops_a_recording_in_either_mode() {
    for mode in [TriggerMode::Hold, TriggerMode::Toggle] {
        let mut machine = Machine::new();
        machine.press(mode, 10.0);
        machine.started(ID1);
        assert!(
            machine
                .trigger(Trigger::SystemInterrupted, 12.0)
                .contains(&SessionEffect::StopCapture(ID1))
        );
        assert_eq!(
            machine.stages(),
            vec![(ID1, Phase::Draining(DrainTimer::Armed))]
        );
    }
}

/// 7d
#[test]
fn r7d_a_system_interruption_leaves_the_pipeline_and_resumes_nothing() {
    let mut machine = Machine::new();
    let older = machine.record_hold(10.0, 2.0);
    assert!(machine.trigger(Trigger::SystemInterrupted, 13.0).is_empty());
    assert_eq!(
        machine.stages(),
        vec![(older, Phase::Transcribing { audio: secs(2.0) })]
    );
}

/// 7e
#[test]
fn r7e_clicking_the_pill_in_hold_mode_does_nothing() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 10.0);
    machine.started(ID1);
    assert!(machine.trigger(Trigger::PillStopClicked, 12.0).is_empty());
    assert_eq!(machine.live(), Some(ID1));
}

// MARK: Rule 8

/// 8a
#[test]
fn r8a_a_blank_transcript_after_a_second_shows_nothing_heard() {
    let mut machine = Machine::new();
    let id = machine.record_hold(10.0, 1.0);
    let effects = machine.transcript(id, "");
    assert_eq!(
        machine.state.notice().map(|notice| notice.message()),
        Some(NoticeMessage::NothingHeard)
    );
    assert_eq!(
        completions(&effects),
        vec![(id, DictationEnding::NothingHeard)]
    );
    assert!(
        records(&effects).is_empty(),
        "nothing heard is not recorded"
    );
    machine.expect_settled();
}

/// 8a
#[test]
fn r8a_a_blank_transcript_under_a_second_is_silent() {
    let mut machine = Machine::new();
    let id = machine.record_hold(10.0, 0.9);
    assert_eq!(shown_notices(&machine.transcript(id, "")), 0);
    machine.expect_settled();
}

/// 8a
#[test]
fn r8a_whitespace_is_a_blank_transcript() {
    let mut machine = Machine::new();
    let id = machine.record_hold(10.0, 3.0);
    machine.transcript(id, " \n\t\u{a0}\u{3000}");
    assert_eq!(
        machine.state.notice().map(|notice| notice.message()),
        Some(NoticeMessage::NothingHeard)
    );
    machine.expect_settled();
}

/// 8a: blank means what the Mac's `whitespacesAndNewlines` means, which also counts the zero width space. Found by
/// driving the Mac's reducer and this one with the same events.
#[test]
fn r8a_a_zero_width_space_is_a_blank_transcript_as_on_the_mac() {
    let mut machine = Machine::new();
    let id = machine.record_hold(10.0, 3.0);
    let effects = machine.transcript(id, "\u{200b} \u{200b}\u{2028}");
    assert!(inserts(&effects).is_empty(), "nothing is inserted");
    assert_eq!(
        completions(&effects),
        vec![(id, DictationEnding::NothingHeard)]
    );
    machine.expect_settled();
}

/// 8b: a zero width space beside other text is not blank.
#[test]
fn r8b_a_zero_width_space_beside_a_word_is_a_transcript() {
    let mut machine = Machine::new();
    let id = machine.record_hold(10.0, 3.0);
    let effects = machine.transcript(id, "\u{200b}word");
    assert_eq!(inserts(&effects).len(), 1);
    assert_eq!(machine.inserting(), Some(id));
}

/// 8b, 8c
#[test]
fn r8c_a_ready_head_is_inserted_at_once() {
    let mut machine = Machine::with_settings(SessionSettings {
        restore_clipboard: false,
        ..SessionSettings::new()
    });
    let id = machine.record_hold(10.0, 2.0);
    let effects = machine.transcript(id, "Invented line");
    assert_eq!(
        effects,
        vec![SessionEffect::Insert(InsertionRequest {
            id,
            transcript: "Invented line".to_owned(),
            style: DictationStyle::Plain,
            restore_clipboard: false,
        })]
    );
    assert_eq!(machine.inserting(), Some(id));
    assert!(machine.state.pipeline().is_empty());
}

/// 8c
#[test]
fn r8c_later_items_wait_even_if_they_were_ready_first() {
    let mut machine = Machine::new();
    let first = machine.record_hold(10.0, 2.0);
    let second = machine.record_hold(13.0, 2.0);
    assert!(inserts(&machine.transcript(second, "Second")).is_empty());
    assert_eq!(
        machine.stages(),
        vec![
            (first, Phase::Transcribing { audio: secs(2.0) }),
            (second, Phase::Ready("Second".to_owned()))
        ]
    );
    assert_eq!(
        inserts(&machine.transcript(first, "First"))
            .iter()
            .map(|r| r.id)
            .collect::<Vec<_>>(),
        vec![first]
    );
    let next = machine.insertion(first, InsertionOutcome::Inserted, "First");
    assert_eq!(
        inserts(&next).iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![second]
    );
}

/// 8d
#[test]
fn r8d_a_ready_head_waits_for_a_replay() {
    let mut machine = Machine::new();
    machine.dictate("Earlier", 1.0);
    machine.trigger(Trigger::PasteAgainPressed, 5.0);
    let id = machine.record_hold(6.0, 2.0);
    assert!(inserts(&machine.transcript(id, "Later")).is_empty());
    let freed = machine.send(SessionEvent::Reinsertion(
        ReplayId::new(1),
        InsertionOutcome::Inserted,
    ));
    assert_eq!(
        inserts(&freed).iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![id]
    );
}

/// 8e, G1
#[test]
fn r8e_a_duplicate_transcript_is_dropped() {
    let mut machine = Machine::new();
    let id = machine.record_hold(10.0, 2.0);
    machine.transcript(id, "Invented");
    assert!(machine.transcript(id, "Invented").is_empty());
    machine.insertion(id, InsertionOutcome::Inserted, "Invented");
    assert!(machine.transcript(id, "Invented").is_empty());
}

/// 8e
#[test]
fn r8e_a_transcript_while_draining_is_dropped() {
    let mut machine = Machine::new();
    machine.press(TriggerMode::Hold, 10.0);
    machine.started(ID1);
    machine.release(12.0);
    assert!(machine.transcript(ID1, "Too early").is_empty());
    assert_eq!(
        machine.stages(),
        vec![(ID1, Phase::Draining(DrainTimer::Armed))]
    );
}

// MARK: Rule 9

fn inserting(text: &str) -> Machine {
    let mut machine = Machine::new();
    let id = machine.record_hold(10.0, 2.0);
    machine.transcript(id, text);
    machine
}

/// 9a, 9b
#[test]
fn r9b_inserted_records_remembers_and_completes() {
    let mut machine = inserting("invented line");
    let composed = Composed {
        text: "Invented line.".to_owned(),
        press_enter: false,
    };
    let effects = machine.send(SessionEvent::Insertion(
        ID1,
        InsertionReport {
            outcome: InsertionOutcome::Inserted,
            composed: Some(composed),
        },
    ));
    assert_eq!(
        effects,
        vec![
            SessionEffect::Record(RunLogEntry {
                dictation: ID1,
                heard: "invented line".to_owned(),
                text: "Invented line.".to_owned(),
                outcome: RunLogOutcome::Inserted,
            }),
            SessionEffect::Complete(ID1, DictationEnding::Insertion(InsertionOutcome::Inserted)),
        ]
    );
    assert_eq!(machine.state.last_text(), Some("Invented line."));
    assert_eq!(machine.state.notice(), None);
    machine.expect_settled();
}

/// 9c
#[test]
fn r9c_left_on_the_clipboard_records_remembers_and_tells_the_user_to_paste() {
    for reason in [
        ClipboardReason::ModifiersStillDown,
        ClipboardReason::ScreenLocked,
        ClipboardReason::TargetChanged,
        ClipboardReason::TargetElevated,
    ] {
        let mut machine = inserting("Invented line");
        let effects = machine.insertion(
            ID1,
            InsertionOutcome::LeftOnClipboard(reason),
            "Invented line",
        );
        assert_eq!(
            records(&effects)
                .iter()
                .map(|entry| entry.outcome)
                .collect::<Vec<_>>(),
            vec![RunLogOutcome::LeftOnClipboard]
        );
        assert_eq!(machine.state.last_text(), Some("Invented line"));
        let notice = machine.state.notice().copied().expect("a notice");
        assert_eq!(notice.message(), NoticeMessage::LeftOnClipboard(reason));
        assert_eq!(notice.kind(), NoticeKind::Error);
    }
}

/// 9b: a dictation that only pressed Enter leaves the remembered text as it was.
#[test]
fn r9b_a_dictation_that_only_pressed_enter_leaves_the_remembered_text() {
    let mut machine = Machine::new();
    machine.dictate("Earlier", 1.0);
    let id = machine.record_hold(10.0, 2.0);
    machine.transcript(id, "press enter");
    let composed = Composed {
        text: String::new(),
        press_enter: true,
    };
    let effects = machine.send(SessionEvent::Insertion(
        id,
        InsertionReport {
            outcome: InsertionOutcome::Inserted,
            composed: Some(composed),
        },
    ));
    assert_eq!(
        records(&effects),
        vec![RunLogEntry {
            dictation: id,
            heard: "press enter".to_owned(),
            text: String::new(),
            outcome: RunLogOutcome::Inserted
        }]
    );
    assert_eq!(machine.state.last_text(), Some("Earlier"));
}

/// 9d
#[test]
fn r9d_nothing_to_insert_does_nothing_more() {
    let mut machine = Machine::new();
    machine.dictate("Earlier", 1.0);
    let id = machine.record_hold(10.0, 2.0);
    machine.transcript(id, "empty macro");
    let effects = machine.insertion(id, InsertionOutcome::NothingToInsert, "");
    assert!(records(&effects).is_empty());
    assert_eq!(shown_notices(&effects), 0);
    assert_eq!(
        completions(&effects),
        vec![(
            id,
            DictationEnding::Insertion(InsertionOutcome::NothingToInsert)
        )]
    );
    assert_eq!(machine.state.last_text(), Some("Earlier"));
    machine.expect_settled();
}

/// 9e
#[test]
fn r9e_a_failure_records_and_shows_an_error() {
    let mut machine = inserting("Invented line");
    let failed = InsertionOutcome::Failed(InsertionFailure::EventPostFailed);
    let effects = machine.insertion(ID1, failed, "Invented line");
    assert_eq!(
        records(&effects),
        vec![RunLogEntry {
            dictation: ID1,
            heard: "Invented line".to_owned(),
            text: "Invented line".to_owned(),
            outcome: RunLogOutcome::InsertionFailed,
        }]
    );
    assert_eq!(
        machine.state.notice().map(|notice| notice.message()),
        Some(NoticeMessage::InsertionFailed(
            InsertionFailure::EventPostFailed
        ))
    );
    assert_eq!(machine.state.last_text(), None);
}

/// 9e
#[test]
fn r9e_an_enter_that_could_not_be_pressed_says_so() {
    let mut machine = inserting("press enter");
    let composed = Composed {
        text: String::new(),
        press_enter: true,
    };
    machine.send(SessionEvent::Insertion(
        ID1,
        InsertionReport {
            outcome: InsertionOutcome::Failed(InsertionFailure::CommandNotPosted),
            composed: Some(composed),
        },
    ));
    assert_eq!(
        machine.state.notice().map(|notice| notice.message()),
        Some(NoticeMessage::InsertionFailed(
            InsertionFailure::CommandNotPosted
        ))
    );
    assert_eq!(machine.state.last_text(), None);
}

/// 9f
#[test]
fn r9f_a_transaction_that_ended_before_composing_records_what_was_heard() {
    let mut machine = inserting("Invented line");
    let effects = machine.send(SessionEvent::Insertion(
        ID1,
        InsertionReport {
            outcome: InsertionOutcome::Failed(InsertionFailure::Abandoned),
            composed: None,
        },
    ));
    assert_eq!(
        records(&effects),
        vec![RunLogEntry {
            dictation: ID1,
            heard: "Invented line".to_owned(),
            text: String::new(),
            outcome: RunLogOutcome::InsertionFailed,
        }]
    );
}

/// 9a
#[test]
fn r9a_freeing_the_output_inserts_the_next_ready_item() {
    let mut machine = Machine::new();
    let first = machine.record_hold(10.0, 2.0);
    let second = machine.record_hold(13.0, 2.0);
    machine.transcript(first, "First");
    machine.transcript(second, "Second");
    let effects = machine.insertion(
        first,
        InsertionOutcome::Failed(InsertionFailure::ClipboardUnavailable),
        "First",
    );
    assert_eq!(
        inserts(&effects).iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![second]
    );
}

/// 9g
#[test]
fn r9g_nothing_is_inserted_for_a_dictation_twice() {
    let mut machine = inserting("Invented line");
    machine.insertion(ID1, InsertionOutcome::Inserted, "Invented line");
    assert!(
        machine
            .insertion(ID1, InsertionOutcome::Inserted, "Invented line")
            .is_empty(),
        "a duplicate is dropped"
    );
    assert_eq!(inserts(&machine.log).len(), 1);
}

/// 9g
#[test]
fn r9g_an_insertion_report_for_a_dictation_not_being_inserted_is_dropped() {
    let mut machine = Machine::new();
    let first = machine.record_hold(10.0, 2.0);
    let second = machine.record_hold(13.0, 2.0);
    machine.transcript(second, "Second");
    assert!(
        machine
            .insertion(second, InsertionOutcome::Inserted, "Second")
            .is_empty()
    );
    assert!(
        machine
            .insertion(first, InsertionOutcome::Inserted, "First")
            .is_empty()
    );
    assert_eq!(machine.state.dictation_count(), 2);
}

// MARK: Rule 10, transcripts

/// 10f
#[test]
fn r10f_a_failed_transcript_is_recorded_for_a_retry() {
    let mut machine = Machine::new();
    let id = machine.record_hold(10.0, 2.0);
    let effects = machine.send(SessionEvent::Transcript(id, Err(SpeechFailure::Failed)));
    assert_eq!(
        records(&effects),
        vec![RunLogEntry {
            dictation: id,
            heard: String::new(),
            text: String::new(),
            outcome: RunLogOutcome::TranscriptionFailed
        }]
    );
    assert_eq!(
        completions(&effects),
        vec![(
            id,
            DictationEnding::TranscriptionFailed(SpeechFailure::Failed)
        )]
    );
    assert_eq!(
        machine.state.notice().map(|notice| notice.message()),
        Some(NoticeMessage::TranscriptionFailed)
    );
    machine.expect_settled();
}

// MARK: Rule 11

/// 11a, 11b
#[test]
fn r11a_paste_again_when_idle_replays_the_last_text() {
    let mut machine = Machine::with_settings(SessionSettings {
        restore_clipboard: false,
        ..SessionSettings::new()
    });
    machine.dictate("Invented line", 1.0);
    let effects = machine.trigger(Trigger::PasteAgainPressed, 10.0);
    assert_eq!(
        effects,
        vec![SessionEffect::Reinsert {
            replay: ReplayId::new(1),
            text: "Invented line".to_owned(),
            restore_clipboard: false
        }]
    );
    assert_eq!(*machine.state.output(), Output::Replaying(ReplayId::new(1)));
    let done = machine.send(SessionEvent::Reinsertion(
        ReplayId::new(1),
        InsertionOutcome::Inserted,
    ));
    assert!(
        done.is_empty(),
        "a replay is not recorded and completes no dictation"
    );
    assert_eq!(*machine.state.output(), Output::Free);
}

/// 11a
#[test]
fn r11a_paste_again_with_nothing_remembered_does_nothing() {
    let mut machine = Machine::new();
    assert!(machine.trigger(Trigger::PasteAgainPressed, 10.0).is_empty());
}

/// 11a
#[test]
fn r11a_paste_again_twice_quickly_replays_once() {
    let mut machine = Machine::new();
    machine.dictate("Invented", 1.0);
    machine.trigger(Trigger::PasteAgainPressed, 10.0);
    assert!(
        machine
            .trigger(Trigger::PasteAgainPressed, 10.05)
            .is_empty()
    );
    machine.send(SessionEvent::Reinsertion(
        ReplayId::new(1),
        InsertionOutcome::Inserted,
    ));
    assert_eq!(
        machine.trigger(Trigger::PasteAgainPressed, 11.0),
        vec![SessionEffect::Reinsert {
            replay: ReplayId::new(2),
            text: "Invented".to_owned(),
            restore_clipboard: true
        }]
    );
}

/// 11a
#[test]
fn r11a_paste_again_during_an_insertion_or_a_recording_does_nothing() {
    let mut machine = Machine::new();
    machine.dictate("Earlier", 1.0);
    let id = machine.record_hold(10.0, 2.0);
    machine.transcript(id, "Later");
    assert!(
        machine.trigger(Trigger::PasteAgainPressed, 13.0).is_empty(),
        "inserting"
    );
    machine.insertion(id, InsertionOutcome::Inserted, "Later");
    machine.press(TriggerMode::Toggle, 20.0);
    assert!(
        machine.trigger(Trigger::PasteAgainPressed, 20.5).is_empty(),
        "starting"
    );
    machine.started(ID3);
    assert!(
        machine.trigger(Trigger::PasteAgainPressed, 21.0).is_empty(),
        "recording"
    );
    machine.trigger(Trigger::TogglePressed, 22.0);
    assert!(
        machine.trigger(Trigger::PasteAgainPressed, 22.5).is_empty(),
        "draining"
    );
}

/// 11b, G1
#[test]
fn r11b_a_replay_that_pasted_only_frees_the_output() {
    let mut machine = Machine::new();
    machine.dictate("Invented", 1.0);
    machine.trigger(Trigger::PasteAgainPressed, 10.0);
    assert!(
        machine
            .send(SessionEvent::Reinsertion(
                ReplayId::new(1),
                InsertionOutcome::Inserted
            ))
            .is_empty()
    );
    assert_eq!(*machine.state.output(), Output::Free);
    assert!(
        machine
            .send(SessionEvent::Reinsertion(
                ReplayId::new(1),
                InsertionOutcome::Inserted
            ))
            .is_empty(),
        "a stale report is dropped"
    );
}

/// 11b
#[test]
fn r11b_a_replay_that_did_not_reach_the_cursor_says_so() {
    let mut machine = Machine::new();
    machine.dictate("Invented", 1.0);
    machine.trigger(Trigger::PasteAgainPressed, 10.0);
    let left = machine.send(SessionEvent::Reinsertion(
        ReplayId::new(1),
        InsertionOutcome::LeftOnClipboard(ClipboardReason::ModifiersStillDown),
    ));
    assert_eq!(shown_notices(&left), 1);
    assert_eq!(
        machine.state.notice().map(|notice| notice.message()),
        Some(NoticeMessage::LeftOnClipboard(
            ClipboardReason::ModifiersStillDown
        ))
    );
    assert_eq!(*machine.state.output(), Output::Free);
    assert!(
        records(&left).is_empty() && completions(&left).is_empty(),
        "a replay is never recorded"
    );

    machine.trigger(Trigger::PasteAgainPressed, 20.0);
    let failed = machine.send(SessionEvent::Reinsertion(
        ReplayId::new(2),
        InsertionOutcome::Failed(InsertionFailure::EventPostFailed),
    ));
    assert_eq!(shown_notices(&failed), 1);
    assert_eq!(
        machine.state.notice().map(|notice| notice.message()),
        Some(NoticeMessage::InsertionFailed(
            InsertionFailure::EventPostFailed
        ))
    );
    assert!(records(&failed).is_empty() && completions(&failed).is_empty());
}

/// 11c
#[test]
fn r11c_clearing_the_run_log_forgets_the_text() {
    let mut machine = Machine::new();
    machine.dictate("Invented", 1.0);
    machine.send(SessionEvent::ForgetLast);
    assert_eq!(machine.state.last_text(), None);
    assert!(machine.trigger(Trigger::PasteAgainPressed, 10.0).is_empty());
}

// MARK: Rule 12

/// 12a
#[test]
fn r12a_information_lasts_a_short_time_and_errors_longer() {
    let mut machine = Machine::new();
    let quiet = machine.record_hold(10.0, 2.0);
    let information = machine.transcript(quiet, "");
    assert!(information.contains(&SessionEffect::SetTimer(
        TimerId::Notice(NoticeId::new(1)),
        timing::INFORMATION_NOTICE
    )));
    machine.press(TriggerMode::Hold, 20.0);
    let error = machine.fire(TimerId::CaptureStart(ID2));
    assert!(error.contains(&SessionEffect::SetTimer(
        TimerId::Notice(NoticeId::new(2)),
        timing::ERROR_NOTICE
    )));
    assert_eq!(timing::INFORMATION_NOTICE, secs(1.4));
    assert_eq!(timing::ERROR_NOTICE, secs(4.0));
}

/// 12b
#[test]
fn r12b_a_notice_expires_by_its_own_timer() {
    let mut machine = Machine::new();
    let quiet = machine.record_hold(10.0, 2.0);
    machine.transcript(quiet, "");
    assert!(machine.fire(TimerId::Notice(NoticeId::new(1))).is_empty());
    assert_eq!(machine.state.notice(), None);
}

/// 12c
#[test]
fn r12c_a_replaced_notice_timer_cannot_dismiss_its_successor() {
    let mut machine = Machine::new();
    machine.record_hold(10.0, 2.0);
    machine.record_hold(20.0, 2.0);
    machine.record_hold(30.0, 2.0);
    machine.trigger(Trigger::HoldPressed, 40.0);
    let replaced = machine.trigger(Trigger::HoldPressed, 41.0);
    assert!(
        replaced.contains(&SessionEffect::CancelTimer(TimerId::Notice(NoticeId::new(
            1
        ))))
    );
    assert!(machine.fire(TimerId::Notice(NoticeId::new(1))).is_empty());
    assert_eq!(
        machine.state.notice().map(|notice| notice.id()),
        Some(NoticeId::new(2))
    );
}

/// 12a: every message but "nothing heard" is an error.
#[test]
fn r12a_only_nothing_heard_is_information() {
    assert_eq!(NoticeMessage::NothingHeard.kind(), NoticeKind::Information);
    assert_eq!(NoticeMessage::Busy.kind(), NoticeKind::Error);
    assert_eq!(NoticeMessage::MicrophoneDenied.kind(), NoticeKind::Error);
    assert_eq!(
        NoticeKind::Information.lifetime(),
        timing::INFORMATION_NOTICE
    );
    assert_eq!(NoticeKind::Error.lifetime(), timing::ERROR_NOTICE);
}

// MARK: G1, stale events

/// G1: events about a dictation the session never held, or let go of, change nothing.
#[test]
fn g1_events_for_unknown_dictations_change_nothing() {
    let mut machine = Machine::new();
    let id = machine.dictate("Invented", 1.0);
    let before = machine.state.clone();
    for event in [
        SessionEvent::Capture(id, sorello_core::CaptureReport::Started),
        SessionEvent::Capture(ID3, sorello_core::CaptureReport::Ended { audio: secs(2.0) }),
        SessionEvent::Transcript(ID3, Ok("Invented".to_owned())),
        SessionEvent::Insertion(
            id,
            InsertionReport {
                outcome: InsertionOutcome::Inserted,
                composed: None,
            },
        ),
        SessionEvent::Timer(TimerId::CaptureStart(id)),
        SessionEvent::Timer(TimerId::CaptureDrain(ID3)),
        SessionEvent::Timer(TimerId::Notice(NoticeId::new(9))),
        SessionEvent::Reinsertion(ReplayId::new(4), InsertionOutcome::Inserted),
    ] {
        assert!(machine.send(event.clone()).is_empty(), "{event:?}");
        assert_eq!(machine.state, before, "{event:?}");
    }
}
