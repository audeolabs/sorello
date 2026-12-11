//! What reaches the session thread. Only this crate builds an input: adapters and the composition go through the
//! typed handles and `SessionHandle`, which can say nothing but what they are for.

use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::{Sender, SyncSender};
use std::time::Instant;

use crate::diagnostics::DroppedHandle;
use crate::event::InsertionReport;
use crate::handles::AudioChunk;
use crate::ids::{DictationId, ReplayId};
use crate::ports::TextRules;
use crate::settings::SessionSettings;
use crate::vocabulary::{
    CaptureFailure, EngineReadiness, InsertionOutcome, SpeechFailure, Trigger,
};

pub(crate) enum Input {
    Trigger {
        trigger: Trigger,
        at: Instant,
    },
    Escape {
        at: Instant,
        reply: SyncSender<bool>,
    },
    /// Holds the remembered text on its way to the app thread; `Input` has no `Debug`, so it is never printed.
    RememberedText {
        reply: SyncSender<Option<String>>,
    },
    Capture(DictationId, CaptureInput),
    Transcript(DictationId, Result<String, SpeechFailure>),
    Insertion(DictationId, InsertionReport),
    Reinsertion(ReplayId, InsertionOutcome),
    Dropped(DroppedHandle),
    Engine(EngineReadiness),
    Settings(SessionSettings),
    TextRules(Arc<dyn TextRules>),
    ForgetLast,
    Shutdown,
}

pub(crate) enum CaptureInput {
    Started,
    Failed(CaptureFailure),
    Stalled,
    Interrupted,
    Audio(AudioChunk),
    End,
}

/// The sending end of the session thread's channel. Sending never blocks; after shutdown it does nothing.
#[derive(Clone)]
pub(crate) struct Inbox(Sender<Input>);

impl Inbox {
    pub(crate) const fn new(sender: Sender<Input>) -> Self {
        Self(sender)
    }

    pub(crate) fn send(&self, input: Input) {
        // The session thread has shut down: there is no one left to tell, and nothing left to change.
        let _ = self.0.send(input);
    }
}

impl fmt::Debug for Inbox {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Inbox")
    }
}
