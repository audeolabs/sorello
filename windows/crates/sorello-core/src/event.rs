//! What goes into [`reduce`](crate::reduce) and what comes out.

use std::time::{Duration, Instant};

use crate::ids::{DictationId, ReplayId, TimerId};
use crate::settings::MicrophoneId;
use crate::vocabulary::{
    CaptureFailure, Composed, DictationStyle, EngineReadiness, InsertionOutcome, SpeechFailure,
    Trigger,
};

/// Something that happened, reported to the session. Every event about one dictation names it, so an event for a
/// dictation the session no longer holds is recognised, and dropped, in one place.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum SessionEvent {
    /// The user asked for something.
    Trigger {
        /// What they asked for.
        trigger: Trigger,
        /// When it happened, on the monotonic clock every event's time is read from.
        at: Instant,
    },
    /// What a dictation's capture reported about itself. The audio never comes this way.
    Capture(DictationId, CaptureReport),
    /// The dictation's stream finished: its transcript, before any text rule, or why there is none.
    Transcript(DictationId, Result<String, SpeechFailure>),
    /// The dictation's insertion transaction ended.
    Insertion(DictationId, InsertionReport),
    /// A Paste Again ended.
    Reinsertion(ReplayId, InsertionOutcome),
    /// A timer fired.
    Timer(TimerId),
    /// The engine's readiness changed.
    Engine(EngineReadiness),
    /// The Run Log was cleared, so the session forgets the text Paste Again would insert.
    ForgetLast,
}

/// What a capture reports about itself.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum CaptureReport {
    /// The microphone is running.
    Started,
    /// The capture could not start, or broke.
    Failed(CaptureFailure),
    /// No audio arrived for 2 s. Reported once; the capture keeps running until it is stopped.
    Stalled,
    /// The device went away. The capture keeps what it has until it is stopped.
    Interrupted,
    /// Every chunk the capture delivered has reached the stream. Reported once, last.
    Ended {
        /// How much audio it delivered.
        audio: Duration,
    },
}

/// How an insertion transaction ended, and what the text rules made if they ran.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct InsertionReport {
    /// How it ended.
    pub outcome: InsertionOutcome,
    /// What the text rules made. `None` when the transaction ended before it asked for the text.
    pub composed: Option<Composed>,
}

/// Work the session asks the runtime to do. Effects are values, so a test reads exactly what the session decided.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum SessionEffect {
    /// A dictation begins: open its speech stream and start the microphone for it. The runtime also takes the
    /// text rules in force now; they stay with the dictation.
    Begin {
        /// The new dictation.
        id: DictationId,
        /// The microphone to record from, or `None` for the system default, as the settings said at the press.
        microphone: Option<MicrophoneId>,
    },
    /// Finish the capture and deliver what was heard.
    StopCapture(DictationId),
    /// Stop producing audio now. What was already delivered still counts, and the capture's end follows as usual.
    AbortCapture(DictationId),
    /// End the stream's audio and report the transcript.
    FinishStream(DictationId),
    /// Throw the dictation away: release its capture and stream and drop its audio. Nothing of it is transcribed
    /// or inserted.
    Discard(DictationId),
    /// Run one insertion transaction for this dictation, composing its text once the destination is known.
    Insert(InsertionRequest),
    /// Paste this text again, verbatim, never pressing Enter.
    Reinsert {
        /// The replay, which its report names.
        replay: ReplayId,
        /// The remembered text. Never empty.
        text: String,
        /// Put the previous clipboard back afterwards.
        restore_clipboard: bool,
    },
    /// Arm this timer; it fires as [`SessionEvent::Timer`] once this much time has passed.
    SetTimer(TimerId, Duration),
    /// Disarm this timer. A fired timer is never cancelled, and a cancelled one never fires.
    CancelTimer(TimerId),
    /// Save a Run Log entry with the dictation's audio.
    Record(RunLogEntry),
    /// The dictation has left the session, and this is how it ended. Emitted exactly once for every dictation that
    /// began, in the same step in which it leaves the state.
    Complete(DictationId, DictationEnding),
}

/// What an insertion needs to know about its dictation.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct InsertionRequest {
    /// The dictation.
    pub id: DictationId,
    /// The transcript the text rules run on. Never blank.
    pub transcript: String,
    /// Its style, fixed when it started.
    pub style: DictationStyle,
    /// Put the previous clipboard back afterwards, as the settings say when the insertion begins.
    pub restore_clipboard: bool,
}

/// A Run Log entry as the session decides it. The runtime adds the dictation's audio; the Run Log adds the date.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RunLogEntry {
    /// The dictation.
    pub dictation: DictationId,
    /// The recognizer's transcript; empty when transcription failed.
    pub heard: String,
    /// What was inserted, or would have been; empty when transcription failed or the rules never ran.
    pub text: String,
    /// How it ended.
    pub outcome: RunLogOutcome,
}

/// How a recorded dictation ended. Dictations in which nothing was heard, or that inserted nothing, are not
/// recorded.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum RunLogOutcome {
    /// Pasted at the cursor (or a lone Enter pressed).
    Inserted,
    /// Left on the clipboard for the user to paste.
    LeftOnClipboard,
    /// The insertion failed.
    InsertionFailed,
    /// The transcription failed; the audio is kept for a retry.
    TranscriptionFailed,
}

/// How a dictation ended.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DictationEnding {
    /// Thrown away before it was inserted: cancelled, abandoned, a tap, too little audio, interrupted while
    /// starting, or the microphone did not start.
    Discarded,
    /// The transcript was blank.
    NothingHeard,
    /// The stream gave no transcript.
    TranscriptionFailed(SpeechFailure),
    /// The insertion transaction ran and ended this way.
    Insertion(InsertionOutcome),
}
