//! The testkit's handle constructors: an adapter's tests get the core's own feeds and tickets, and a probe that hears
//! what the session would.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use sorello_core::testkit::{
    FeedReport, TicketReport, capture_feed, dictation_ticket, replay_ticket,
};
use sorello_core::{
    AudioChunk, CaptureFailure, ClipboardReason, Composed, Destination, DictationStyle,
    InsertionContext, InsertionFailure, InsertionOutcome, TextRules,
};

#[test]
fn a_capture_feed_reports_what_the_adapter_said_in_order() {
    let (feed, probe) = capture_feed();
    let feed = feed.started();
    let chunk = AudioChunk {
        samples: vec![0.5; 160],
        time: Instant::now(),
    };
    feed.audio(chunk.clone());
    feed.stalled();
    feed.interrupted();
    feed.failed(CaptureFailure::DeviceUnavailable);
    feed.end();
    assert_eq!(
        probe.reports(),
        vec![
            FeedReport::Started,
            FeedReport::Audio(chunk),
            FeedReport::Stalled,
            FeedReport::Interrupted,
            FeedReport::Failed(CaptureFailure::DeviceUnavailable),
            FeedReport::Ended,
        ]
    );
}

#[test]
fn a_feed_that_fails_to_start_reports_only_that() {
    let (feed, probe) = capture_feed();
    feed.failed(CaptureFailure::AccessDenied);
    assert_eq!(
        probe.reports(),
        vec![FeedReport::Failed(CaptureFailure::AccessDenied)]
    );
}

/// S4: a feed dropped unreported shows as dropped, followed by the fallback the session would apply.
#[test]
fn a_dropped_feed_shows_as_dropped_then_its_fallback() {
    let (starting, probe) = capture_feed();
    drop(starting);
    assert_eq!(
        probe.reports(),
        vec![
            FeedReport::Dropped,
            FeedReport::Failed(CaptureFailure::Failed)
        ]
    );

    let (starting, probe) = capture_feed();
    drop(starting.started());
    assert_eq!(
        probe.reports(),
        vec![FeedReport::Started, FeedReport::Dropped, FeedReport::Ended]
    );
}

/// Rules that count their runs and say what they were given.
struct Counting(Arc<Mutex<usize>>);

impl TextRules for Counting {
    fn process(
        &self,
        transcript: &str,
        style: DictationStyle,
        context: &InsertionContext,
    ) -> Composed {
        *self.0.lock().expect("not poisoned") += 1;
        Composed {
            text: format!("{transcript} {style:?} {:?}", context.before),
            press_enter: true,
        }
    }
}

#[test]
fn a_dictation_ticket_runs_its_rules_once_and_reports_what_they_made() {
    let runs = Arc::new(Mutex::new(0));
    let (mut ticket, probe) = dictation_ticket(
        "invented words",
        DictationStyle::Prompt,
        Arc::new(Counting(Arc::clone(&runs))),
        false,
    );
    assert!(!ticket.restore_clipboard());
    let context = InsertionContext {
        before: Some("So".to_owned()),
        after: None,
    };
    let composed = ticket.compose(&Destination::Cursor(context));
    assert_eq!(composed.text, "invented words Prompt Some(\"So\")");
    assert_eq!(
        ticket.compose(&Destination::Cursor(InsertionContext::default())),
        composed
    );
    assert_eq!(*runs.lock().expect("not poisoned"), 1);
    assert!(
        probe.reports().is_empty(),
        "nothing is reported before finish"
    );
    ticket.finish(InsertionOutcome::Inserted);
    assert_eq!(
        probe.reports(),
        vec![TicketReport::Finished {
            outcome: InsertionOutcome::Inserted,
            composed: Some(composed),
        }]
    );
}

#[test]
fn a_replay_ticket_returns_its_text_verbatim_without_enter() {
    let (mut ticket, probe) = replay_ticket("Invented text.", true);
    assert!(ticket.restore_clipboard());
    let composed = ticket.compose(&Destination::Clipboard(ClipboardReason::TargetElevated));
    assert_eq!(
        composed,
        Composed {
            text: "Invented text.".to_owned(),
            press_enter: false
        }
    );
    ticket.finish(InsertionOutcome::LeftOnClipboard(
        ClipboardReason::TargetElevated,
    ));
    assert_eq!(
        probe.reports(),
        vec![TicketReport::Finished {
            outcome: InsertionOutcome::LeftOnClipboard(ClipboardReason::TargetElevated),
            composed: None,
        }]
    );
}

/// S4: a ticket dropped unfinished shows as dropped, followed by the abandoned outcome the session would apply.
#[test]
fn a_dropped_ticket_shows_as_dropped_then_abandoned() {
    let (ticket, probe) = replay_ticket("Invented text.", true);
    drop(ticket);
    assert_eq!(
        probe.reports(),
        vec![
            TicketReport::Dropped,
            TicketReport::Finished {
                outcome: InsertionOutcome::Failed(InsertionFailure::Abandoned),
                composed: None,
            },
        ]
    );
}

/// The handles can be moved to the adapter's own thread, and the probe read from the test's.
#[test]
fn handles_go_to_another_thread_and_the_probe_hears_them() {
    let (feed, probe) = capture_feed();
    std::thread::spawn(move || feed.started().end())
        .join()
        .expect("no panic");
    assert_eq!(
        probe.reports(),
        vec![FeedReport::Started, FeedReport::Ended]
    );
}
