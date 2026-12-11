//! The ports: what the runtime asks of the adapters. Every method is called on the session thread and must return
//! without waiting for another thread (it may enqueue work, take an uncontended lock, or read a value); so must
//! the `Drop` of a capture handle or a stream, which the runtime also performs there. The exception is
//! [`TextRules::process`], which an [`InsertionTicket`] runs on the inserter's thread. An adapter reports back only
//! through the handle it was given.

use std::fmt;
use std::time::Instant;

use crate::event::RunLogOutcome;
use crate::handles::{InsertionContext, InsertionTicket, StartingFeed, TranscriptReply};
use crate::settings::MicrophoneId;
use crate::view::SessionView;
use crate::vocabulary::{Composed, DictationStyle};

/// The adapters the runtime works through. The composition builds each once and hands them over together.
///
/// The runtime owns them and drops them on the session thread as [`Runtime::run`](crate::Runtime::run) ends, in
/// field order. No port's `Drop` may wait without a bound (ruling A24):
///
/// - `capture` and `speech` may wait at most [`PORT_RELEASE`](crate::timing::PORT_RELEASE) (1 s) each, to release
///   a device or let a worker thread go; past that they leave the thread behind;
/// - `inserter`, `run_log`, `levels` and `view` must not wait at all. The insertion adapter's own teardown can
///   take far longer (about 9.6 s on its worst path), so the composition keeps the inserter, hands the session a
///   port that shares it, and waits for it itself after the session thread has ended (ruling A8); the Run Log is
///   flushed by the composition the same way.
///
/// So the composition can bound its join of the session thread by
/// [`SESSION_AT_QUIT`](crate::timing::SESSION_AT_QUIT).
pub struct Ports {
    /// The microphone.
    pub capture: Box<dyn AudioCapture>,
    /// The speech engine, with the app in front read when a stream opens.
    pub speech: Box<dyn Speech>,
    /// Pasting at the cursor.
    pub inserter: Box<dyn Inserter>,
    /// The Run Log.
    pub run_log: Box<dyn RunLog>,
    /// The voice's level, for the pill.
    pub levels: Box<dyn LevelSink>,
    /// Everything that draws the session: the pill and the tray menu.
    pub view: Box<dyn ViewSink>,
}

/// Starts captures.
pub trait AudioCapture: Send {
    /// Starts opening `microphone` (`None`: the system default) on the adapter's own thread and returns at once with
    /// the handle that owns the capture.
    ///
    /// The adapter then reports through `feed`: [`StartingFeed::started`] or [`StartingFeed::failed`]; once started,
    /// the chunks in recording order, any trouble, and finally [`RecordingFeed::end`](crate::RecordingFeed::end).
    /// Starts and teardowns run one at a time in the order asked, so this may be called while an earlier capture
    /// is still being torn down. The adapter needs no timer of its own: the session gives up on a start after
    /// [`CAPTURE_START`](crate::timing::CAPTURE_START) and drops the handle, and the adapter then reports
    /// [`StartingFeed::failed`] with [`CaptureFailure::Failed`](crate::CaptureFailure::Failed), as soon as an open
    /// in progress returns. Audio never touches the disk.
    fn start(
        &mut self,
        microphone: Option<&MicrophoneId>,
        feed: StartingFeed,
    ) -> Box<dyn CaptureHandle>;
}

/// One capture, from the moment it was asked for.
///
/// Dropping the handle aborts: the capture stops producing at once, anything not yet delivered is dropped, the feed
/// is ended (or, if it never started, failed), and the device is released as soon as an open in progress returns.
/// Implementations do this in `Drop`, without waiting for the capture thread.
pub trait CaptureHandle: Send {
    /// Finishes: stops the device, delivers what remains (the converter's tail), then ends the feed. Calling it
    /// again does nothing.
    fn stop(&mut self);
}

/// Opens speech streams.
pub trait Speech: Send {
    /// Opens a stream for one dictation. Cheap; never waits for the model. The transcript, or why there is none, goes
    /// to `reply` once the stream is finished, or as soon as preparation has failed. The composition's
    /// implementation reads the app in front here, once, for the dictionary's per-app words.
    fn open(&mut self, reply: TranscriptReply) -> Box<dyn SpeechStream>;
}

/// One dictation's audio on its way to text.
///
/// Dropping the stream cancels it: the audio and any partial result are dropped, and a reply not yet answered is
/// answered promptly with [`SpeechFailure::Cancelled`](crate::SpeechFailure::Cancelled), whether or not
/// [`finish`](Self::finish) was called. The runtime drops streams on the session thread, so `Drop` must not wait
/// for the model's thread. A reply let go of unanswered is recorded as an adapter fault (ruling S4), so a stream
/// cancelled while its dictation was still recording must answer too.
pub trait SpeechStream: Send {
    /// Adds 16 kHz mono samples; they are transcribed in the order appended. Never waits for model work. Ignored
    /// after [`finish`](Self::finish).
    fn append(&mut self, samples: &[f32]);
    /// The audio is complete: transcribe the rest and answer the reply, waiting behind preparation if it must.
    fn finish(&mut self);
}

/// Inserts text at the cursor.
pub trait Inserter: Send {
    /// Runs one transaction on the adapter's own thread: wait for the modifiers, find the destination, read the
    /// context, [`compose`](InsertionTicket::compose), paste, then [`finish`](InsertionTicket::finish) with the
    /// outcome. Transactions run one at a time, in the order given. Enter and putting the clipboard back finish
    /// after `finish`, on the adapter's own account, before the next transaction begins.
    fn insert(&mut self, ticket: InsertionTicket);
}

/// The user's text rules, as they were when a dictation began. A value of this type never changes.
pub trait TextRules: Send + Sync {
    /// What to insert for `transcript`, in `style`, given the text around the cursor. Pure: the same arguments
    /// always give the same answer.
    fn process(
        &self,
        transcript: &str,
        style: DictationStyle,
        context: &InsertionContext,
    ) -> Composed;
}

/// Keeps the Run Log.
pub trait RunLog: Send {
    /// Saves the entry and its audio later, on the Run Log's own thread, dated when it is saved. Failures are the
    /// Run Log's own business: the session never hears of them.
    fn record(&mut self, draft: RunLogDraft);
}

/// A Run Log entry with its audio. Its `Debug` shows the text and how many samples, never the samples.
#[derive(Clone, PartialEq)]
pub struct RunLogDraft {
    /// The recognizer's transcript; empty when transcription failed.
    pub heard: String,
    /// What was inserted, or would have been; empty when transcription failed or the rules never ran.
    pub text: String,
    /// How the dictation ended.
    pub outcome: RunLogOutcome,
    /// The whole recording, 16 kHz mono.
    pub samples: Vec<f32>,
}

impl fmt::Debug for RunLogDraft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RunLogDraft")
            .field("heard", &self.heard)
            .field("text", &self.text)
            .field("outcome", &self.outcome)
            .field("samples", &format_args!("{} samples", self.samples.len()))
            .finish()
    }
}

/// Hears the voice, for the pill's level.
pub trait LevelSink: Send {
    /// Samples of the newest dictation that has sent audio, with the time the last one was heard. The runtime never
    /// passes an older dictation's samples once a newer one has sent some.
    fn heard(&mut self, samples: &[f32], at: Instant);
    /// That dictation's capture ended or was discarded: the level falls to rest.
    fn rest(&mut self);
}

/// Draws the session.
pub trait ViewSink: Send {
    /// The session as it should be drawn now. Called with the first view, then whenever the view changes, never
    /// twice in a row with the same one.
    fn show(&mut self, view: &SessionView);
}
