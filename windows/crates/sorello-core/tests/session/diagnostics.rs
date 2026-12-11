//! D1 and D2: diagnostics carry no text and go where the composition sends them.

use std::sync::{Arc, Mutex};

use sorello_core::{
    DiagnosticEvent, Diagnostics, DictationEnding, DictationId, InsertionOutcome, NoticeMessage,
    SessionDiagnostic,
};

/// D1: an event type is `Copy`, so it cannot own a transcript; this does not compile for one that could.
#[test]
fn d1_session_events_are_diagnostic_events() {
    fn is_event<E: DiagnosticEvent>() {}
    is_event::<SessionDiagnostic>();
}

/// D2
#[test]
fn d2_events_reach_the_sink_in_order() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let diagnostics =
        Diagnostics::new(move |event| sink.lock().expect("unpoisoned").push(format!("{event:?}")));
    let copy = diagnostics.clone();
    diagnostics.record(SessionDiagnostic::NoticeShown(NoticeMessage::Busy));
    copy.record(SessionDiagnostic::DictationEnded {
        id: DictationId::new(4),
        ending: DictationEnding::Insertion(InsertionOutcome::Inserted),
    });
    let seen = seen.lock().expect("unpoisoned").clone();
    assert_eq!(
        seen,
        vec![
            "NoticeShown(Busy)",
            "DictationEnded { id: #4, ending: Insertion(Inserted) }"
        ]
    );
}

/// D2
#[test]
fn d2_silent_diagnostics_record_nothing() {
    Diagnostics::silent().record(SessionDiagnostic::NoticeShown(NoticeMessage::NothingHeard));
    assert_eq!(
        format!("{:?}", Diagnostics::silent()),
        "Diagnostics(silent)"
    );
}
