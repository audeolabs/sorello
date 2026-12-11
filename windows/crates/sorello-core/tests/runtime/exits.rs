//! RT3, RT5, 9h and S4: every way a dictation leaves releases what it held; a dropped handle ends its work and is
//! recorded; stale inputs change nothing; shutdown.

use sorello_core::testkit::{LevelEvent, Rig};
use sorello_core::{
    CaptureFailure, Destination, InsertionContext, InsertionFailure, InsertionOutcome,
    NoticeMessage, PillContent, RunLogOutcome, SpeechFailure, Trigger, timing,
};

use crate::support::{begin_recording, chunk, record_toggle, recorded, ticket, transcript};

fn notice(rig: &Rig) -> Option<NoticeMessage> {
    match rig.view.last()?.pill {
        PillContent::Notice(notice) => Some(notice.message()),
        _ => None,
    }
}

// MARK: RT3, RT5: every exit releases

/// RT3: discarded while recording.
#[test]
fn rt3_a_discarded_recording_releases_and_keeps_nothing() {
    let mut rig = Rig::new();
    let (feed, probes) = begin_recording(&mut rig, Trigger::HoldPressed, 0.0);
    feed.audio(chunk(&rig, 1.0, 1.0));
    rig.pump(1.0);
    assert!(rig.trigger(Trigger::CancelPressed, 1.5));
    assert!(probes.released());
    assert_eq!(rig.levels.events().last(), Some(&LevelEvent::Rest));
    assert!(rig.run_log.drafts().is_empty());
    assert_eq!(rig.inserter.given(), 0);
    assert!(recorded(&rig, &["DictationEnded", "Discarded"]));
}

/// RT3: nothing heard.
#[test]
fn rt3_nothing_heard_releases_and_records_nothing() {
    let mut rig = Rig::new();
    let probes = record_toggle(&mut rig, 0.0, 1.5);
    transcript(&mut rig, &probes, "  ", 2.0);
    assert!(probes.released());
    assert!(rig.run_log.drafts().is_empty());
    assert_eq!(notice(&rig), Some(NoticeMessage::NothingHeard));
}

/// RT3, RT5: a failed transcript releases and is recorded with its whole recording.
#[test]
fn rt3_rt5_a_failed_transcript_is_recorded_with_its_audio() {
    let mut rig = Rig::new();
    let probes = record_toggle(&mut rig, 0.0, 1.0);
    probes
        .stream
        .take_reply()
        .expect("a reply")
        .send(Err(SpeechFailure::Failed));
    rig.pump(1.5);
    assert!(probes.released());
    let drafts = rig.run_log.drafts();
    assert_eq!(drafts.len(), 1);
    assert_eq!(
        (drafts[0].outcome, drafts[0].samples.len()),
        (RunLogOutcome::TranscriptionFailed, 16_000)
    );
    assert_eq!(notice(&rig), Some(NoticeMessage::TranscriptionFailed));
}

/// RT3: too little audio.
#[test]
fn rt3_too_little_audio_releases() {
    let mut rig = Rig::new();
    let probes = record_toggle(&mut rig, 0.0, 0.1);
    assert!(probes.released());
    assert_eq!(probes.stream.finishes(), 0);
}

/// RT3: inserted.
#[test]
fn rt3_an_inserted_dictation_releases() {
    let mut rig = Rig::new();
    let probes = record_toggle(&mut rig, 0.0, 1.0);
    transcript(&mut rig, &probes, "invented words", 1.5);
    assert!(
        probes.handle.dropped() && !probes.stream.dropped(),
        "held until the dictation leaves"
    );
    let mut ticket = ticket(&rig);
    ticket.compose(&Destination::Cursor(InsertionContext::default()));
    ticket.finish(InsertionOutcome::NothingToInsert);
    rig.pump(1.6);
    assert!(probes.released());
    assert!(
        rig.run_log.drafts().is_empty(),
        "nothing to insert is not recorded"
    );
}

// MARK: S4: dropped handles

/// S4: a starting feed dropped unreported fails the start, and says so.
#[test]
fn s4_a_dropped_starting_feed_fails_the_start() {
    let mut rig = Rig::new();
    rig.trigger(Trigger::HoldPressed, 0.0);
    let start = rig.capture.take_start().expect("a start");
    drop(start.feed);
    rig.pump(0.1);
    assert_eq!(notice(&rig), Some(NoticeMessage::MicrophoneUnavailable));
    assert!(start.handle.dropped());
    assert!(recorded(&rig, &["HandleDropped(StartingFeed(#1))"]));
}

/// S4: a recording feed dropped without `end` ends the capture, and says so.
#[test]
fn s4_a_dropped_recording_feed_ends_the_capture() {
    let mut rig = Rig::new();
    let (feed, probes) = begin_recording(&mut rig, Trigger::TogglePressed, 0.0);
    feed.audio(chunk(&rig, 1.0, 1.0));
    drop(feed);
    rig.pump(1.1);
    assert_eq!(
        probes.stream.finishes(),
        1,
        "the dictation goes on to its transcript"
    );
    assert!(recorded(&rig, &["HandleDropped(RecordingFeed(#1))"]));
}

/// S4: a transcript reply dropped unsent fails the transcript, and says so.
#[test]
fn s4_a_dropped_reply_fails_the_transcript() {
    let mut rig = Rig::new();
    let probes = record_toggle(&mut rig, 0.0, 1.0);
    drop(probes.stream.take_reply());
    rig.pump(1.5);
    assert_eq!(notice(&rig), Some(NoticeMessage::TranscriptionFailed));
    assert_eq!(
        rig.run_log.drafts()[0].outcome,
        RunLogOutcome::TranscriptionFailed
    );
    assert!(recorded(&rig, &["HandleDropped(TranscriptReply(#1))"]));
}

/// 9h, S4: a ticket dropped unfinished frees the output, and says so; the next dictation goes on.
#[test]
fn r9h_s4_a_dropped_ticket_frees_the_output() {
    let mut rig = Rig::new();
    let first = record_toggle(&mut rig, 0.0, 1.0);
    let second = record_toggle(&mut rig, 2.0, 1.0);
    transcript(&mut rig, &second, "second words", 3.5);
    transcript(&mut rig, &first, "first words", 3.6);
    let mut dropped = ticket(&rig);
    dropped.compose(&Destination::Cursor(InsertionContext::default()));
    drop(dropped);
    rig.pump(3.7);
    assert_eq!(
        notice(&rig),
        Some(NoticeMessage::InsertionFailed(InsertionFailure::Abandoned))
    );
    let drafts = rig.run_log.drafts();
    assert_eq!(
        (drafts[0].outcome, drafts[0].text.as_str()),
        (RunLogOutcome::InsertionFailed, "v1 first words")
    );
    assert!(recorded(&rig, &["HandleDropped(DictationTicket(#1))"]));
    let mut next = ticket(&rig);
    assert_eq!(
        next.compose(&Destination::Cursor(InsertionContext::default()))
            .text,
        "v1 second words"
    );
}

/// S4: a replay's ticket dropped unfinished frees the output, and says so.
#[test]
fn s4_a_dropped_replay_ticket_frees_the_output() {
    let mut rig = Rig::new();
    let probes = record_toggle(&mut rig, 0.0, 1.0);
    transcript(&mut rig, &probes, "invented words", 1.5);
    let mut first = ticket(&rig);
    first.compose(&Destination::Cursor(InsertionContext::default()));
    first.finish(InsertionOutcome::Inserted);
    rig.pump(1.6);
    rig.trigger(Trigger::PasteAgainPressed, 2.0);
    drop(ticket(&rig));
    rig.pump(2.1);
    assert!(recorded(
        &rig,
        &["HandleDropped(ReplayTicket(ReplayId(1)))"]
    ));
    rig.trigger(Trigger::PasteAgainPressed, 3.0);
    assert_eq!(rig.inserter.given(), 3, "the output was freed");
}

// MARK: Stale inputs

/// G1 through the runtime: whatever a discarded dictation's adapters report afterwards changes nothing.
#[test]
fn reports_for_a_discarded_dictation_change_nothing() {
    let mut rig = Rig::new();
    let (feed, probes) = begin_recording(&mut rig, Trigger::TogglePressed, 0.0);
    feed.audio(chunk(&rig, 0.5, 0.5));
    rig.pump(0.5);
    rig.trigger(Trigger::CancelPressed, 1.0);
    let levels = rig.levels.events();
    let views = rig.view.views();
    let state = rig.runtime.state().clone();

    feed.audio(chunk(&rig, 0.5, 1.5));
    feed.stalled();
    feed.failed(CaptureFailure::DeviceUnavailable);
    feed.end();
    probes
        .stream
        .take_reply()
        .expect("a reply")
        .send(Ok("late words".to_owned()));
    rig.pump(2.0);
    assert_eq!(
        probes.stream.appended().len(),
        8_000,
        "nothing appended after the discard"
    );
    assert_eq!(rig.levels.events(), levels);
    assert_eq!(rig.view.views(), views);
    assert_eq!(rig.runtime.state(), &state);
    assert_eq!(rig.inserter.given(), 0);
    assert!(rig.run_log.drafts().is_empty());
}

// MARK: Shutdown

/// Shutdown discards what is not being pasted, releases every capture and stream, and then ignores everything but
/// the report of the paste under way (see the next test).
#[test]
fn shutdown_releases_everything_and_then_ignores_everything() {
    let mut rig = Rig::new();
    let handle = rig.runtime.handle();
    let inserting = record_toggle(&mut rig, 0.0, 1.0);
    transcript(&mut rig, &inserting, "first words", 1.5);
    let mut held = ticket(&rig);
    let transcribing = record_toggle(&mut rig, 2.0, 1.0);
    let (feed, recording) = begin_recording(&mut rig, Trigger::HoldPressed, 4.0);
    feed.audio(chunk(&rig, 0.5, 4.5));

    handle.shutdown();
    rig.pump(5.0);
    assert!(rig.runtime.is_shut_down());
    assert!(recording.released() && transcribing.released() && inserting.released());
    assert!(recorded(
        &rig,
        &["DictationEnded { id: #3, ending: Discarded }"]
    ));
    assert!(recorded(
        &rig,
        &["DictationEnded { id: #2, ending: Discarded }"]
    ));
    assert_eq!(rig.runtime.next_deadline(), None);

    let views = rig.view.views();
    held.compose(&Destination::Cursor(InsertionContext::default()));
    held.finish(InsertionOutcome::Inserted);
    feed.end();
    rig.pump(6.0);
    assert_eq!(
        rig.run_log.drafts().len(),
        1,
        "the paste under way is recorded; nothing else is"
    );
    assert_eq!(rig.view.views(), views, "nothing is drawn after shutdown");
    assert!(!rig.trigger(Trigger::HoldPressed, 7.0));
    assert!(!rig.trigger(Trigger::CancelPressed, 7.1));
    assert_eq!(rig.capture.starts(), 3, "nothing begins after shutdown");
}

/// RT11, S4: handles still held by adapters when the session shuts down are let go of afterwards without a report.
/// That is quitting, not an adapter's mistake: nothing is recorded and nothing changes.
#[test]
fn handles_dropped_after_shutdown_record_nothing() {
    let mut rig = Rig::new();
    let handle = rig.runtime.handle();
    let inserting = record_toggle(&mut rig, 0.0, 1.0);
    transcript(&mut rig, &inserting, "first words", 1.5);
    let held_ticket = ticket(&rig);
    let transcribing = record_toggle(&mut rig, 2.0, 1.0);
    let held_reply = transcribing.stream.take_reply().expect("a reply");
    rig.trigger(Trigger::HoldPressed, 4.0);
    let held_start = rig.capture.take_start().expect("a start");

    handle.shutdown();
    rig.pump(5.0);
    rig.pump(5.0 + timing::PASTE_AT_QUIT.as_secs_f64()); // the paste under way is no longer waited for
    let lines = rig.diagnostics.lines();
    let views = rig.view.views();
    drop((held_ticket, held_reply, held_start));
    rig.pump(9.0);
    assert_eq!(
        rig.diagnostics.lines(),
        lines,
        "no HandleDropped after shutdown"
    );
    assert_eq!(rig.view.views(), views);
    assert!(rig.run_log.drafts().is_empty());
}

/// RT11: quitting does not lose the Run Log entry of a paste the user saw. Shutdown waits for the report of the
/// insertion under way, at most `PASTE_AT_QUIT`, and records it with its audio; it ignores every other input
/// meanwhile, and draws nothing.
#[test]
fn shutdown_records_the_paste_under_way_when_it_reports() {
    let mut rig = Rig::new();
    let handle = rig.runtime.handle();
    let inserting = record_toggle(&mut rig, 0.0, 1.0);
    transcript(&mut rig, &inserting, "first words", 1.5);
    let mut held = ticket(&rig);
    let transcribing = record_toggle(&mut rig, 2.0, 1.0);

    handle.shutdown();
    rig.pump(5.0);
    let views = rig.view.views();
    assert!(rig.runtime.is_shut_down());
    assert!(inserting.released() && transcribing.released());
    assert!(!rig.trigger(Trigger::TogglePressed, 5.5), "nothing begins");
    assert_eq!(rig.capture.starts(), 2);
    let reply = transcribing.stream.take_reply().expect("a reply");
    reply.send(Ok("late words".to_owned()));

    held.compose(&Destination::Cursor(InsertionContext::default()));
    held.finish(InsertionOutcome::Inserted);
    rig.pump(7.9);
    let drafts = rig.run_log.drafts();
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].heard, "first words");
    assert_eq!(drafts[0].outcome, RunLogOutcome::Inserted);
    assert_eq!(drafts[0].samples.len(), 16_000, "with its audio");
    assert!(recorded(
        &rig,
        &["DictationEnded { id: #1, ending: Insertion(Inserted) }"]
    ));
    assert_eq!(
        rig.inserter.given(),
        1,
        "the late transcript is not inserted"
    );
    assert_eq!(rig.view.views(), views, "nothing is drawn after shutdown");
}

/// RT11: the wait for the paste under way is bounded; a report after it is ignored.
#[test]
fn shutdown_stops_waiting_for_the_paste_under_way_after_its_bound() {
    let mut rig = Rig::new();
    let handle = rig.runtime.handle();
    let inserting = record_toggle(&mut rig, 0.0, 1.0);
    transcript(&mut rig, &inserting, "first words", 1.5);
    let held = ticket(&rig);

    handle.shutdown();
    rig.pump(5.0);
    rig.pump(5.0 + timing::PASTE_AT_QUIT.as_secs_f64());
    held.finish(InsertionOutcome::Inserted);
    rig.pump(9.0);
    assert!(rig.run_log.drafts().is_empty());
    assert!(!recorded(&rig, &["HandleDropped"]));
}

/// RT11: a replay under way at shutdown is not waited for: it is never recorded.
#[test]
fn shutdown_does_not_wait_for_a_replay() {
    let mut rig = Rig::new();
    let handle = rig.runtime.handle();
    let first = record_toggle(&mut rig, 0.0, 1.0);
    transcript(&mut rig, &first, "first words", 1.5);
    let mut first_ticket = ticket(&rig);
    first_ticket.compose(&Destination::Cursor(InsertionContext::default()));
    first_ticket.finish(InsertionOutcome::Inserted);
    rig.pump(2.0);
    rig.trigger(Trigger::PasteAgainPressed, 3.0);
    let replay = ticket(&rig);

    handle.shutdown();
    rig.pump(4.0);
    drop(replay);
    rig.pump(4.1);
    assert!(!recorded(&rig, &["HandleDropped"]), "already closed");
    assert_eq!(rig.run_log.drafts().len(), 1, "only the first dictation");
}

/// RT11, A8: the wait for the paste under way covers the insertion adapter's worst path to its outcome (about
/// 4.6 s: the modifiers' wait, the field read, the clipboard's snapshot and write against a hung owner, and the
/// second check), so even then the entry the user saw pasted is recorded.
#[test]
fn shutdown_records_a_paste_that_reports_at_the_inserters_worst_case() {
    let mut rig = Rig::new();
    let handle = rig.runtime.handle();
    let inserting = record_toggle(&mut rig, 0.0, 1.0);
    transcript(&mut rig, &inserting, "first words", 1.5);
    let mut held = ticket(&rig);

    handle.shutdown();
    rig.pump(5.0);
    rig.pump(9.5); // still listening 4.5 s after the shutdown, as the real loop would be
    held.compose(&Destination::Cursor(InsertionContext::default()));
    held.finish(InsertionOutcome::Inserted);
    rig.pump(9.6);
    assert_eq!(rig.run_log.drafts().len(), 1);
}
