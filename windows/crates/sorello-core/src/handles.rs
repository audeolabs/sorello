//! The single-use handles a port reports through. Each can report only for the dictation, transaction or replay it
//! was made for. Consuming methods make "exactly once" a compile-time fact; a handle dropped without its report
//! still ends its work cleanly and is recorded as a diagnostic, because that is an adapter's mistake.

use std::cell::Cell;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;
use std::time::Instant;

use crate::diagnostics::DroppedHandle;
use crate::event::InsertionReport;
use crate::ids::{DictationId, ReplayId};
use crate::input::{CaptureInput, Inbox, Input};
use crate::ports::TextRules;
use crate::vocabulary::{
    CaptureFailure, ClipboardReason, Composed, DictationStyle, InsertionFailure, InsertionOutcome,
    SpeechFailure,
};

/// Captured audio: 16 kHz mono samples, nominally in -1..1. A capture that resamples may pass that range a little
/// on a sharp edge, and nothing here clamps: whoever converts to a fixed-point format saturates. Its `Debug` shows
/// how many samples, never the samples.
#[derive(Clone, PartialEq)]
pub struct AudioChunk {
    /// The samples, in recording order.
    pub samples: Vec<f32>,
    /// When the last sample was heard, on the session's monotonic clock.
    pub time: Instant,
}

impl fmt::Debug for AudioChunk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioChunk")
            .field("samples", &format_args!("{} samples", self.samples.len()))
            .field("time", &self.time)
            .finish()
    }
}

/// Makes a handle `Send` but not `Sync`: one thread owns it at a time.
type OneThread = PhantomData<Cell<()>>;

/// A capture's feed before the device is running. Owned by one thread at a time: it is `Send`, not `Sync`.
///
/// ```compile_fail,E0277
/// fn shared<T: Sync>() {}
/// shared::<sorello_core::StartingFeed>();
/// ```
pub struct StartingFeed {
    id: DictationId,
    inbox: Inbox,
    reported: bool,
    one_thread: OneThread,
}

impl StartingFeed {
    pub(crate) const fn new(id: DictationId, inbox: Inbox) -> Self {
        Self {
            id,
            inbox,
            reported: false,
            one_thread: PhantomData,
        }
    }

    /// The device is running. Audio and trouble go through the feed this returns.
    pub fn started(mut self) -> RecordingFeed {
        self.reported = true;
        self.inbox
            .send(Input::Capture(self.id, CaptureInput::Started));
        RecordingFeed {
            id: self.id,
            inbox: self.inbox.clone(),
            ended: false,
            one_thread: PhantomData,
        }
    }

    /// The capture could not start. Nothing more is reported for it. An adapter whose start was aborted reports
    /// whatever is true; the session has let the dictation go and ignores it.
    pub fn failed(mut self, failure: CaptureFailure) {
        self.reported = true;
        self.inbox
            .send(Input::Capture(self.id, CaptureInput::Failed(failure)));
    }
}

impl Drop for StartingFeed {
    /// Dropped without a report: recorded as a dropped handle, and the start reported as `Failed`.
    fn drop(&mut self) {
        if !self.reported {
            self.inbox
                .send(Input::Dropped(DroppedHandle::StartingFeed(self.id)));
            self.inbox.send(Input::Capture(
                self.id,
                CaptureInput::Failed(CaptureFailure::Failed),
            ));
        }
    }
}

impl fmt::Debug for StartingFeed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("StartingFeed").field(&self.id).finish()
    }
}

/// A running capture's feed. Owned by one thread at a time, so its chunks arrive in the order that thread sends them:
/// it is `Send`, not `Sync`.
///
/// ```compile_fail,E0277
/// fn shared<T: Sync>() {}
/// shared::<sorello_core::RecordingFeed>();
/// ```
pub struct RecordingFeed {
    id: DictationId,
    inbox: Inbox,
    ended: bool,
    one_thread: OneThread,
}

impl RecordingFeed {
    /// Hands over the next chunk. Every chunk reaches the stream and the Run Log's recording before the end does.
    pub fn audio(&self, chunk: AudioChunk) {
        self.inbox
            .send(Input::Capture(self.id, CaptureInput::Audio(chunk)));
    }

    /// No audio has arrived for 2 s. Report it once; the capture goes on until it is stopped.
    pub fn stalled(&self) {
        self.inbox
            .send(Input::Capture(self.id, CaptureInput::Stalled));
    }

    /// The device went away, whatever took it. The capture keeps what it has until it is stopped.
    pub fn interrupted(&self) {
        self.inbox
            .send(Input::Capture(self.id, CaptureInput::Interrupted));
    }

    /// The capture broke for another reason. It keeps what it has until it is stopped.
    pub fn failed(&self, failure: CaptureFailure) {
        self.inbox
            .send(Input::Capture(self.id, CaptureInput::Failed(failure)));
    }

    /// Every chunk has been handed over. Nothing can be reported after this.
    pub fn end(mut self) {
        self.ended = true;
        self.inbox.send(Input::Capture(self.id, CaptureInput::End));
    }
}

impl Drop for RecordingFeed {
    /// Dropped without `end`: recorded as a dropped handle, and the capture ended.
    fn drop(&mut self) {
        if !self.ended {
            self.inbox
                .send(Input::Dropped(DroppedHandle::RecordingFeed(self.id)));
            self.inbox.send(Input::Capture(self.id, CaptureInput::End));
        }
    }
}

impl fmt::Debug for RecordingFeed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("RecordingFeed").field(&self.id).finish()
    }
}

/// Where a stream's transcript goes, once.
pub struct TranscriptReply {
    id: DictationId,
    inbox: Inbox,
    sent: bool,
}

impl TranscriptReply {
    pub(crate) const fn new(id: DictationId, inbox: Inbox) -> Self {
        Self {
            id,
            inbox,
            sent: false,
        }
    }

    /// The transcript with the dictionary's casing and no text rule applied, or why there is none.
    pub fn send(mut self, result: Result<String, SpeechFailure>) {
        self.sent = true;
        self.inbox.send(Input::Transcript(self.id, result));
    }
}

impl Drop for TranscriptReply {
    /// Dropped unsent: recorded as a dropped handle, and the transcript reported as `Failed`.
    fn drop(&mut self) {
        if !self.sent {
            self.inbox
                .send(Input::Dropped(DroppedHandle::TranscriptReply(self.id)));
            self.inbox
                .send(Input::Transcript(self.id, Err(SpeechFailure::Failed)));
        }
    }
}

impl fmt::Debug for TranscriptReply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("TranscriptReply").field(&self.id).finish()
    }
}

/// The text just before and after the insertion point, at most 16 UTF-16 units each; either side is `None` when it
/// could not be read.
///
/// This is text read out of another app, the most private thing the session is handed. Its `Debug` output shows
/// how much was read on each side and never the text.
#[derive(Clone, PartialEq, Eq, Hash, Default)]
pub struct InsertionContext {
    /// Before the selection.
    pub before: Option<String>,
    /// After the selection.
    pub after: Option<String>,
}

impl fmt::Debug for InsertionContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        struct Side<'a>(&'a Option<String>);
        impl fmt::Debug for Side<'_> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                match self.0 {
                    Some(text) => write!(f, "{} units", text.encode_utf16().count()),
                    None => f.write_str("unread"),
                }
            }
        }
        f.debug_struct("InsertionContext")
            .field("before", &Side(&self.before))
            .field("after", &Side(&self.after))
            .finish()
    }
}

/// Where an insertion's text is going, as the inserter found it.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Destination {
    /// To the cursor in the window in front, with the text around it (empty when it could not be read).
    Cursor(InsertionContext),
    /// Only to the clipboard: nothing will be posted and nothing was read.
    Clipboard(ClipboardReason),
}

/// One insertion transaction: what to compose, whether to restore the clipboard, and where to report the outcome.
/// Owned by one thread at a time: it is `Send`, not `Sync`.
///
/// ```compile_fail,E0277
/// fn shared<T: Sync>() {}
/// shared::<sorello_core::InsertionTicket>();
/// ```
pub struct InsertionTicket {
    job: Job,
    content: Content,
    restore_clipboard: bool,
    composed: Option<Composed>,
    inbox: Inbox,
    finished: bool,
    one_thread: OneThread,
}

#[derive(Clone, Copy)]
enum Job {
    Dictation(DictationId),
    Replay(ReplayId),
}

enum Content {
    Rules {
        rules: Arc<dyn TextRules>,
        transcript: String,
        style: DictationStyle,
    },
    Verbatim(String),
}

impl InsertionTicket {
    pub(crate) fn dictation(
        id: DictationId,
        rules: Arc<dyn TextRules>,
        transcript: String,
        style: DictationStyle,
        restore_clipboard: bool,
        inbox: Inbox,
    ) -> Self {
        Self {
            job: Job::Dictation(id),
            content: Content::Rules {
                rules,
                transcript,
                style,
            },
            restore_clipboard,
            composed: None,
            inbox,
            finished: false,
            one_thread: PhantomData,
        }
    }

    pub(crate) const fn replay(
        replay: ReplayId,
        text: String,
        restore_clipboard: bool,
        inbox: Inbox,
    ) -> Self {
        Self {
            job: Job::Replay(replay),
            content: Content::Verbatim(text),
            restore_clipboard,
            composed: None,
            inbox,
            finished: false,
            one_thread: PhantomData,
        }
    }

    /// Whether to put the previous clipboard back after the paste.
    pub const fn restore_clipboard(&self) -> bool {
        self.restore_clipboard
    }

    /// What to insert, now that the destination is known. A dictation runs its text rules (the ones in force when
    /// it began) with the context read, or an empty context for the clipboard; a replay returns its text verbatim,
    /// never with Enter. Call it before anything is written. A second call returns the first answer without
    /// running the rules again.
    pub fn compose(&mut self, destination: &Destination) -> Composed {
        if let Some(composed) = &self.composed {
            return composed.clone();
        }
        let composed = match &self.content {
            Content::Rules {
                rules,
                transcript,
                style,
            } => {
                let unread = InsertionContext::default();
                let context = match destination {
                    Destination::Cursor(context) => context,
                    Destination::Clipboard(_) => &unread,
                };
                rules.process(transcript, *style, context)
            }
            Content::Verbatim(text) => Composed {
                text: text.clone(),
                press_enter: false,
            },
        };
        self.composed = Some(composed.clone());
        composed
    }

    /// How the transaction ended, as soon as the outcome of posting is known.
    pub fn finish(mut self, outcome: InsertionOutcome) {
        self.finished = true;
        self.report(outcome);
    }

    fn report(&mut self, outcome: InsertionOutcome) {
        let input = match self.job {
            Job::Dictation(id) => Input::Insertion(
                id,
                InsertionReport {
                    outcome,
                    composed: self.composed.take(),
                },
            ),
            Job::Replay(replay) => Input::Reinsertion(replay, outcome),
        };
        self.inbox.send(input);
    }
}

impl Drop for InsertionTicket {
    /// Dropped unfinished: recorded as a dropped handle, and the transaction reported as `Failed(Abandoned)`, so
    /// the output is never held forever.
    fn drop(&mut self) {
        if !self.finished {
            let dropped = match self.job {
                Job::Dictation(id) => DroppedHandle::DictationTicket(id),
                Job::Replay(replay) => DroppedHandle::ReplayTicket(replay),
            };
            self.inbox.send(Input::Dropped(dropped));
            self.report(InsertionOutcome::Failed(InsertionFailure::Abandoned));
        }
    }
}

impl fmt::Debug for InsertionTicket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = f.debug_struct("InsertionTicket");
        match self.job {
            Job::Dictation(id) => debug.field("dictation", &id),
            Job::Replay(replay) => debug.field("replay", &replay),
        };
        debug
            .field("restore_clipboard", &self.restore_clipboard)
            .finish_non_exhaustive()
    }
}
