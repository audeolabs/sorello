//! The one short message the pill can show.

use std::time::Duration;

use crate::ids::NoticeId;
use crate::timing;
use crate::vocabulary::{ClipboardReason, EngineFailure, InsertionFailure};

/// A message on the pill, with the id its timer names. It expires by that timer (rule 12).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Notice {
    pub(crate) id: NoticeId,
    pub(crate) message: NoticeMessage,
}

impl Notice {
    /// The id its expiry timer names.
    pub const fn id(&self) -> NoticeId {
        self.id
    }

    /// What it says.
    pub const fn message(&self) -> NoticeMessage {
        self.message
    }

    /// Whether the pill shows it as an error, which also decides how long it stays.
    pub const fn kind(&self) -> NoticeKind {
        self.message.kind()
    }
}

/// Information is shown only when nothing else is going on; an error is shown over the wait for a transcript.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum NoticeKind {
    /// Shown only when no dictation is waiting; 1.4 s.
    Information,
    /// Shown over the wait for a transcript; 4 s.
    Error,
}

impl NoticeKind {
    /// How long a notice of this kind stays on the pill.
    pub const fn lifetime(self) -> Duration {
        match self {
            Self::Information => timing::INFORMATION_NOTICE,
            Self::Error => timing::ERROR_NOTICE,
        }
    }
}

/// What a notice says. The session decides which message; [`NoticeMessage::text`] is what the user reads.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum NoticeMessage {
    /// Three dictations already exist, so a press started nothing (rule 1).
    Busy,
    /// Windows' privacy settings keep Sorello from the microphone (rule 10).
    MicrophoneDenied,
    /// The speech model is not ready, so a press started nothing (rule 1).
    EngineFailed(EngineFailure),
    /// The microphone did not start in time, or failed while starting (rule 10).
    MicrophoneUnavailable,
    /// A recording of a second or more produced no text (rule 8).
    NothingHeard,
    /// Transcription failed; the audio is in the Run Log for a retry (rule 10).
    TranscriptionFailed,
    /// The text could not be pasted for the user, so it is on the clipboard (rule 9).
    LeftOnClipboard(ClipboardReason),
    /// The insertion failed (rule 9). An Enter that could not be pressed says so.
    InsertionFailed(InsertionFailure),
}

impl NoticeMessage {
    /// Errors outrank the wait for a transcript on the pill. Every message but "nothing heard" needs the user to see
    /// it even while another dictation is still being transcribed, so only that one is information.
    pub const fn kind(self) -> NoticeKind {
        match self {
            Self::NothingHeard => NoticeKind::Information,
            _ => NoticeKind::Error,
        }
    }

    /// The line the pill shows. Never empty.
    pub const fn text(self) -> &'static str {
        match self {
            Self::Busy => "Still working on earlier dictations",
            Self::MicrophoneDenied => "Microphone access is off in Windows Settings",
            Self::EngineFailed(EngineFailure::ModelMissing) => {
                "The speech model isn\u{2019}t downloaded yet"
            }
            Self::EngineFailed(EngineFailure::ModelCorrupt) => {
                "The speech model is damaged. Download it again."
            }
            Self::EngineFailed(EngineFailure::LoadFailed) => {
                "The speech model couldn\u{2019}t load"
            }
            Self::EngineFailed(EngineFailure::RecogniserPanicked) => {
                "The speech model stopped unexpectedly"
            }
            Self::MicrophoneUnavailable => "The microphone didn\u{2019}t start",
            Self::NothingHeard => "Nothing heard",
            Self::TranscriptionFailed => "Transcription failed. Retry it from the Run Log.",
            Self::LeftOnClipboard(ClipboardReason::TargetChanged) => {
                "The window changed. Press Ctrl+V to paste."
            }
            Self::LeftOnClipboard(ClipboardReason::TargetElevated) => {
                "That window runs as administrator. Press Ctrl+V to paste."
            }
            Self::LeftOnClipboard(
                ClipboardReason::ModifiersStillDown | ClipboardReason::ScreenLocked,
            ) => "Copied. Press Ctrl+V to paste.",
            Self::InsertionFailed(InsertionFailure::CommandNotPosted) => {
                "Enter couldn\u{2019}t be pressed"
            }
            Self::InsertionFailed(
                InsertionFailure::ClipboardUnavailable
                | InsertionFailure::EventPostFailed
                | InsertionFailure::Abandoned,
            ) => "Couldn\u{2019}t paste. The text is in the Run Log.",
        }
    }
}
