//! What the pill is given, from what the session shows: a pure mapping from `sorello-core`'s `PillContent` to
//! `sorello-ui`'s `PillValue`.

use std::time::Instant;

use sorello_core::{
    DictationStyle, InsertionFailure, NoticeKind, NoticeMessage, PillContent, TriggerMode,
    WaitReason,
};
use sorello_ui::pill::{Listening, Notice, NoticeSymbol, PillValue, Tone, Waiting};

/// The pill's value for `content` at `now`. A listening dictation is named by the session's id for it (ruling
/// A3), so its wave starts from rest exactly when a new dictation starts listening; its elapsed time is counted
/// from its press, and is never negative.
pub fn pill_value(content: &PillContent, now: Instant) -> PillValue {
    match content {
        PillContent::Hidden => PillValue::Hidden,
        PillContent::Listening(listening) => PillValue::Listening(Listening {
            dictation: listening.id.get(),
            elapsed: now.saturating_duration_since(listening.since).as_secs_f64(),
            toggle: listening.mode == TriggerMode::Toggle,
            prompt: listening.style == DictationStyle::Prompt,
        }),
        PillContent::Waiting(WaitReason::Transcribing) => PillValue::Waiting(Waiting::Transcribing),
        PillContent::Waiting(WaitReason::PreparingModel) => {
            PillValue::Waiting(Waiting::PreparingModel)
        }
        PillContent::Notice(notice) => PillValue::Notice(Notice {
            id: notice.id().get(),
            tone: match notice.kind() {
                NoticeKind::Information => Tone::Information,
                NoticeKind::Error => Tone::Error,
            },
            symbol: symbol(notice.message()),
            text: notice.message().text().to_owned(),
        }),
    }
}

/// The glyph beside each message (ui.md 2.4).
const fn symbol(message: NoticeMessage) -> NoticeSymbol {
    match message {
        NoticeMessage::Busy => NoticeSymbol::Hourglass,
        NoticeMessage::MicrophoneDenied | NoticeMessage::MicrophoneUnavailable => {
            NoticeSymbol::MicrophoneOff
        }
        NoticeMessage::NothingHeard => NoticeSymbol::NothingHeard,
        NoticeMessage::LeftOnClipboard(_) => NoticeSymbol::Clipboard,
        NoticeMessage::InsertionFailed(InsertionFailure::CommandNotPosted) => NoticeSymbol::Return,
        NoticeMessage::EngineFailed(_)
        | NoticeMessage::TranscriptionFailed
        | NoticeMessage::InsertionFailed(_) => NoticeSymbol::Warning,
    }
}
