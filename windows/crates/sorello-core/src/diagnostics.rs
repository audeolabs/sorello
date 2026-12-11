//! The only way Sorello records what happened. An event is a `Copy + 'static` value, so it cannot own a `String`
//! or a `Vec` or borrow runtime text: a transcript, clipboard text, a window title or a path cannot get into one by
//! accident. The type does not stop it on purpose: a fixed-size array (`[u8; N]`, `[char; N]`) or a leaked
//! `&'static str` is `Copy + 'static` too, so an event type's fields are also checked by review. What records them,
//! if anything, is the composition's choice; nothing is kept on disk.

use std::fmt;
use std::sync::Arc;

use crate::event::DictationEnding;
use crate::ids::{DictationId, ReplayId};
use crate::notice::NoticeMessage;

/// Something worth recording. `Copy + 'static` keeps owned and borrowed runtime text out. It does not keep out a
/// fixed-size array or a leaked `&'static str`, which could carry text; an event type has neither, and only
/// enums, ids and numbers as fields.
pub trait DiagnosticEvent: Copy + fmt::Debug + Send + 'static {}

/// The composition's sink: it is handed each event's `Debug` form.
type Sink = dyn Fn(&dyn fmt::Debug) + Send + Sync;

/// Where diagnostic events go. Cloned into whatever records them; there is no global one.
#[derive(Clone)]
pub struct Diagnostics {
    sink: Option<Arc<Sink>>,
}

impl Diagnostics {
    /// Diagnostics that hand every event to `sink`, in the order recorded, on the recording thread. The sink must
    /// return promptly and must not keep what it is given on disk.
    pub fn new(sink: impl Fn(&dyn fmt::Debug) + Send + Sync + 'static) -> Self {
        Self {
            sink: Some(Arc::new(sink)),
        }
    }

    /// Diagnostics that record nothing.
    pub const fn silent() -> Self {
        Self { sink: None }
    }

    /// Records that `event` happened.
    pub fn record<E: DiagnosticEvent>(&self, event: E) {
        if let Some(sink) = &self.sink {
            sink(&event);
        }
    }
}

impl fmt::Debug for Diagnostics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.sink.is_some() {
            "Diagnostics"
        } else {
            "Diagnostics(silent)"
        })
    }
}

/// What the session records.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SessionDiagnostic {
    /// A dictation left the session.
    DictationEnded {
        /// Which one.
        id: DictationId,
        /// How.
        ending: DictationEnding,
    },
    /// The pill showed a notice.
    NoticeShown(NoticeMessage),
    /// An adapter let go of a handle without its report. The session ended the work as if it had failed; this
    /// says it was the adapter's mistake.
    HandleDropped(DroppedHandle),
}

/// A handle an adapter dropped without reporting, and what it was for.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DroppedHandle {
    /// A capture's feed before it started (reported as `Failed`).
    StartingFeed(DictationId),
    /// A running capture's feed (reported as ended).
    RecordingFeed(DictationId),
    /// A stream's transcript reply (reported as `Failed`).
    TranscriptReply(DictationId),
    /// A dictation's insertion ticket (reported as `Failed(Abandoned)`).
    DictationTicket(DictationId),
    /// A replay's insertion ticket (reported as `Failed(Abandoned)`).
    ReplayTicket(ReplayId),
}

impl DiagnosticEvent for SessionDiagnostic {}
