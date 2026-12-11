//! Whole dictations, timers, the level sink, the view, settings and rules.

use sorello_core::testkit::{LabelRules, LevelEvent, Rig};
use sorello_core::{
    Composed, Destination, DictationId, DictationStyle, DoubleTap, InsertionContext,
    InsertionOutcome, Listening, MicrophoneId, MicrophoneState, NoticeMessage, PillContent,
    ReleaseOrigin, RunLogDraft, RunLogOutcome, SessionSettings, SessionView, Trigger, TriggerMode,
    WaitReason,
};

use crate::support::{begin_recording, chunk, record_toggle, recorded, ticket, transcript};

fn notice(rig: &Rig) -> Option<NoticeMessage> {
    match rig.view.last()?.pill {
        PillContent::Notice(notice) => Some(notice.message()),
        _ => None,
    }
}

/// RT3, RT5, P6: a hold dictation from press to paste, through the runtime.
#[test]
fn a_hold_dictation_end_to_end() {
    let mut rig = Rig::new();
    assert!(
        !rig.trigger(Trigger::HoldPressed, 0.0),
        "a press discards nothing"
    );
    assert_eq!((rig.capture.starts(), rig.speech.opened()), (1, 1));
    let start = rig.capture.take_start().expect("a start");
    assert_eq!(start.microphone, None);
    let stream = rig.speech.stream(0).expect("a stream");

    let feed = start.feed.started();
    rig.pump(0.05);
    let listening = Listening {
        id: DictationId::new(1),
        mode: TriggerMode::Hold,
        style: DictationStyle::Plain,
        since: rig.at(0.0),
    };
    assert_eq!(
        rig.view.last().map(|view| view.pill),
        Some(PillContent::Listening(listening))
    );
    feed.audio(chunk(&rig, 1.0, 1.0));
    rig.pump(1.0);
    assert_eq!(
        rig.levels.events(),
        vec![LevelEvent::Heard {
            samples: 16_000,
            at: rig.at(1.0)
        }]
    );

    assert!(!rig.trigger(Trigger::HoldReleased(ReleaseOrigin::KeyUp), 1.0));
    assert_eq!(start.handle.stops(), 1);
    feed.end();
    rig.pump(1.1);
    assert_eq!(stream.appended().len(), 16_000);
    assert_eq!(stream.finishes(), 1);
    assert_eq!(rig.levels.events().last(), Some(&LevelEvent::Rest));
    assert_eq!(
        rig.view.last().map(|view| view.pill),
        Some(PillContent::Waiting(WaitReason::PreparingModel))
    );

    stream
        .take_reply()
        .expect("a reply")
        .send(Ok("invented words".to_owned()));
    rig.pump(1.5);
    let mut ticket = ticket(&rig);
    assert!(ticket.restore_clipboard());
    let context = InsertionContext {
        before: Some("So ".to_owned()),
        after: None,
    };
    let composed = ticket.compose(&Destination::Cursor(context));
    assert_eq!(
        composed,
        Composed {
            text: "v1 invented words after So ".to_owned(),
            press_enter: false
        }
    );
    ticket.finish(InsertionOutcome::Inserted);
    rig.pump(1.6);

    assert_eq!(
        rig.run_log.drafts(),
        vec![RunLogDraft {
            heard: "invented words".to_owned(),
            text: "v1 invented words after So ".to_owned(),
            outcome: RunLogOutcome::Inserted,
            samples: vec![0.1; 16_000],
        }]
    );
    assert_eq!(
        rig.view.last(),
        Some(SessionView {
            pill: PillContent::Hidden,
            has_remembered_text: true,
            microphone: MicrophoneState::Opened,
        })
    );
    assert_eq!(rig.runtime.next_deadline(), None, "every timer cancelled");
    assert!(
        start.handle.dropped() && stream.dropped(),
        "everything released"
    );
    assert!(recorded(&rig, &["DictationEnded", "Insertion(Inserted)"]));
    assert!(!recorded(&rig, &["HandleDropped"]), "every handle reported");
    let views = rig.view.views();
    assert!(
        views.windows(2).all(|pair| pair[0] != pair[1]),
        "P6: never the same view twice in a row"
    );
}

/// RT2, 10a, 12a, G1 through the runtime.
#[test]
fn a_capture_that_never_starts_is_given_up_on_the_clock() {
    let mut rig = Rig::new();
    rig.trigger(Trigger::TogglePressed, 0.0);
    let start = rig.capture.take_start().expect("a start");
    let stream = rig.speech.stream(0).expect("a stream");
    assert_eq!(rig.runtime.next_deadline(), Some(rig.at(3.0)));
    rig.pump(2.999);
    assert!(!start.handle.dropped(), "never before its deadline");
    rig.pump(3.0);
    assert!(
        start.handle.dropped() && stream.dropped(),
        "exactly at its deadline: aborted and released"
    );
    assert_eq!(notice(&rig), Some(NoticeMessage::MicrophoneUnavailable));
    assert!(recorded(&rig, &["NoticeShown(MicrophoneUnavailable)"]));
    assert_eq!(
        rig.runtime.next_deadline(),
        Some(rig.at(7.0)),
        "an error lasts 4 s from when it was shown"
    );
    rig.pump(7.0);
    assert_eq!(
        rig.view.last().map(|view| view.pill),
        Some(PillContent::Hidden)
    );

    let views = rig.view.views().len();
    start.feed.failed(sorello_core::CaptureFailure::Failed);
    rig.pump(7.1);
    assert_eq!(
        rig.runtime.state().dictation_count(),
        0,
        "the late report is stale"
    );
    assert_eq!(rig.runtime.state().notice(), None);
    assert_eq!(rig.view.views().len(), views, "and changes nothing drawn");
}

/// S9: an input that was queued before a due timer is handled first.
#[test]
fn s9_queued_inputs_come_before_due_timers() {
    let mut rig = Rig::new();
    rig.trigger(Trigger::TogglePressed, 0.0);
    let start = rig.capture.take_start().expect("a start");
    let _feed = start.feed.started();
    rig.pump(3.5);
    assert!(
        !start.handle.dropped(),
        "the start was heard before the start timer fired"
    );
    assert!(matches!(
        rig.view.last().map(|view| view.pill),
        Some(PillContent::Listening(_))
    ));
    assert_eq!(
        rig.runtime.next_deadline(),
        Some(rig.at(3.5 + 15.0 * 60.0)),
        "the limit counts from when it was set"
    );
}

/// RT2: pumping late fires every due timer, in deadline order, to the same end as pumping at each deadline.
#[test]
fn rt2_late_pumps_fire_due_timers_in_deadline_order() {
    // The first capture never ends: its feed is kept, neither ended nor dropped.
    fn scenario() -> (Rig, sorello_core::RecordingFeed) {
        let mut rig = Rig::new();
        let (feed, _) = begin_recording(&mut rig, Trigger::HoldPressed, 0.0);
        feed.audio(chunk(&rig, 1.0, 1.0));
        rig.trigger(Trigger::HoldReleased(ReleaseOrigin::KeyUp), 1.0); // drain deadline 3.0
        rig.trigger(Trigger::TogglePressed, 1.5); // start deadline 4.5
        (rig, feed)
    }
    let (mut stepped, _kept) = scenario();
    stepped.pump(3.0);
    assert_eq!(
        stepped.runtime.next_deadline(),
        Some(stepped.at(4.5)),
        "only the drain timer fired"
    );
    stepped.pump(4.5);
    let (mut late, _also_kept) = scenario();
    late.pump(4.5);
    assert_eq!(late.runtime.state(), stepped.runtime.state());
    // Each rig has its own clock origin, so compare how far past it the next deadline is.
    let offset = |rig: &Rig| {
        rig.runtime
            .next_deadline()
            .map(|deadline| deadline - rig.at(0.0))
    };
    assert_eq!(offset(&late), offset(&stepped));
    assert_eq!(
        offset(&late),
        Some(std::time::Duration::from_millis(8_500)),
        "the error notice, 4 s after 4.5 s"
    );
}

/// RT1, 6d: the answer to a trigger is whether it discarded a dictation.
#[test]
fn rt1_the_answer_is_whether_something_was_discarded() {
    let mut rig = Rig::new();
    assert!(
        !rig.trigger(Trigger::CancelPressed, 0.0),
        "nothing to cancel"
    );
    let (_feed, probes) = begin_recording(&mut rig, Trigger::HoldPressed, 1.0);
    assert!(
        rig.trigger(Trigger::CancelPressed, 2.0),
        "a recording was discarded"
    );
    assert!(probes.released());
    let transcribing = record_toggle(&mut rig, 3.0, 1.0);
    transcript(&mut rig, &transcribing, "invented words", 4.5);
    assert!(
        !rig.trigger(Trigger::PillCancelClicked, 5.0),
        "a paste under way is never retracted"
    );
}

/// RT4: the level sink follows the newest dictation only.
#[test]
fn rt4_the_levels_follow_the_newest_dictation() {
    let mut rig = Rig::new();
    let (first, first_probes) = begin_recording(&mut rig, Trigger::HoldPressed, 0.0);
    first.audio(chunk(&rig, 0.5, 0.5));
    rig.trigger(Trigger::HoldReleased(ReleaseOrigin::KeyUp), 1.0);
    let (second, _) = begin_recording(&mut rig, Trigger::TogglePressed, 1.1);
    second.audio(chunk(&rig, 0.1, 1.2));
    rig.pump(1.2);
    first.audio(chunk(&rig, 0.25, 1.25));
    first.end();
    rig.pump(1.3);
    rig.trigger(Trigger::TogglePressed, 2.0);
    second.end();
    rig.pump(2.1);
    assert_eq!(
        rig.levels.events(),
        vec![
            LevelEvent::Heard {
                samples: 8_000,
                at: rig.at(0.5)
            },
            LevelEvent::Heard {
                samples: 1_600,
                at: rig.at(1.2)
            },
            LevelEvent::Rest,
        ],
        "the older dictation's last chunk and its end are not drawn"
    );
    assert_eq!(
        first_probes.stream.appended().len(),
        12_000,
        "but its audio still reaches speech"
    );
}

/// 4i: chunks queued before the end all reach the stream first, and the audio's length is the samples'.
#[test]
fn r4i_every_chunk_reaches_the_stream_before_the_end() {
    let mut short = Rig::new();
    let probes = {
        let (feed, probes) = begin_recording(&mut short, Trigger::TogglePressed, 0.0);
        feed.audio(chunk(&short, 0.07, 0.1));
        feed.audio(chunk(&short, 0.07, 0.2));
        short.trigger(Trigger::TogglePressed, 0.3);
        feed.end();
        short.pump(0.4);
        probes
    };
    assert_eq!(probes.stream.finishes(), 0, "0.14 s is too little");
    assert!(probes.released());

    let mut enough = Rig::new();
    let (feed, probes) = begin_recording(&mut enough, Trigger::TogglePressed, 0.0);
    feed.audio(chunk(&enough, 0.07, 0.1));
    feed.audio(chunk(&enough, 0.08, 0.2));
    enough.trigger(Trigger::TogglePressed, 0.3);
    feed.end();
    enough.pump(0.4);
    assert_eq!(
        probes.stream.appended().len(),
        2_400,
        "both chunks, in one pump with the end"
    );
    assert_eq!(probes.stream.finishes(), 1, "0.15 s is transcribed");
}

/// 1g, 1h, RT6: the rules a dictation began with stay with it; settings apply from the next input.
#[test]
fn rt6_settings_and_rules_apply_from_the_next_input_and_rules_stay_with_their_dictation() {
    let mut rig = Rig::new();
    let handle = rig.runtime.handle();
    let (feed, first) = begin_recording(&mut rig, Trigger::TogglePressed, 0.0);
    handle.text_rules(LabelRules::shared("v2"));
    handle.settings(SessionSettings {
        microphone: Some(MicrophoneId::new("endpoint-b")),
        restore_clipboard: false,
        double_tap: DoubleTap::HandsFree,
    });
    rig.pump(0.5);
    feed.audio(chunk(&rig, 1.0, 1.0));
    rig.trigger(Trigger::TogglePressed, 1.0);
    feed.end();
    rig.pump(1.1);
    transcript(&mut rig, &first, "first words", 1.5);
    let mut ticket_one = ticket(&rig);
    assert!(
        !ticket_one.restore_clipboard(),
        "the restore setting of the moment the insertion began"
    );
    assert_eq!(
        ticket_one
            .compose(&Destination::Cursor(InsertionContext::default()))
            .text,
        "v1 first words"
    );
    ticket_one.finish(InsertionOutcome::Inserted);
    rig.pump(1.6);

    let second = record_toggle(&mut rig, 2.0, 1.0);
    assert_eq!(rig.speech.opened(), 2, "one stream per dictation");
    transcript(&mut rig, &second, "second words", 3.5);
    assert_eq!(
        ticket(&rig)
            .compose(&Destination::Cursor(InsertionContext::default()))
            .text,
        "v2 second words"
    );
}

/// 1b through the runtime: the microphone named at the press reaches the capture.
#[test]
fn r1b_the_capture_is_given_the_chosen_microphone() {
    let settings = SessionSettings {
        microphone: Some(MicrophoneId::new("endpoint-a")),
        ..SessionSettings::new()
    };
    let mut rig = Rig::with(settings, LabelRules::shared("v1"));
    rig.trigger(Trigger::HoldPressed, 0.0);
    assert_eq!(
        rig.capture.take_start().and_then(|start| start.microphone),
        Some(MicrophoneId::new("endpoint-a"))
    );
}

/// A ticket composes once, with an empty context for the clipboard, and in the dictation's style.
#[test]
fn a_ticket_composes_once_and_the_clipboard_gets_no_context() {
    let mut rig = Rig::new();
    let probes = record_toggle(&mut rig, 0.0, 1.0);
    transcript(&mut rig, &probes, "invented words", 1.5);
    let mut ticket = ticket(&rig);
    let first = ticket.compose(&Destination::Clipboard(
        sorello_core::ClipboardReason::TargetElevated,
    ));
    assert_eq!(first.text, "v1 invented words");
    let again = ticket.compose(&Destination::Cursor(InsertionContext {
        before: Some("x".to_owned()),
        after: None,
    }));
    assert_eq!(again, first, "a second call returns the first answer");
    ticket.finish(InsertionOutcome::LeftOnClipboard(
        sorello_core::ClipboardReason::TargetElevated,
    ));
    rig.pump(1.6);
    assert_eq!(
        rig.run_log.drafts()[0].outcome,
        RunLogOutcome::LeftOnClipboard
    );
    assert_eq!(
        notice(&rig),
        Some(NoticeMessage::LeftOnClipboard(
            sorello_core::ClipboardReason::TargetElevated
        ))
    );
}

/// 11a, 11b through the runtime: a replay pastes the remembered text verbatim, without Enter, and is not recorded.
#[test]
fn paste_again_replays_the_remembered_text_verbatim() {
    let mut rig = Rig::new();
    assert_eq!(rig.view.views(), Vec::new());
    rig.pump(0.0);
    assert_eq!(
        rig.view.views(),
        vec![SessionView {
            pill: PillContent::Hidden,
            has_remembered_text: false,
            microphone: MicrophoneState::Unknown,
        }]
    );
    let probes = record_toggle(&mut rig, 1.0, 1.0);
    transcript(&mut rig, &probes, "invented words", 2.5);
    let mut first = ticket(&rig);
    first.compose(&Destination::Cursor(InsertionContext::default()));
    first.finish(InsertionOutcome::Inserted);
    rig.pump(2.6);
    assert_eq!(
        rig.view.last().map(|view| view.has_remembered_text),
        Some(true)
    );

    rig.trigger(Trigger::PasteAgainPressed, 5.0);
    let mut replay = ticket(&rig);
    let composed = replay.compose(&Destination::Cursor(InsertionContext {
        before: Some("x".to_owned()),
        after: None,
    }));
    assert_eq!(
        composed,
        Composed {
            text: "v1 invented words".to_owned(),
            press_enter: false
        }
    );
    replay.finish(InsertionOutcome::Inserted);
    rig.pump(5.1);
    assert_eq!(rig.run_log.drafts().len(), 1, "a replay is not recorded");
    assert!(!rig.trigger(Trigger::PasteAgainPressed, 6.0));
    assert_eq!(rig.inserter.given(), 3, "the output was free again");

    rig.runtime.handle().forget_last();
    rig.pump(6.1);
    assert_eq!(
        rig.view.last().map(|view| view.has_remembered_text),
        Some(false),
        "even with a replay under way"
    );
}
