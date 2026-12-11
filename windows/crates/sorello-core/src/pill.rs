//! What the pill shows, as a pure function of the session's state. The composition maps it to the value the UI
//! draws; the voice level reaches the pill separately, never through the state.

use std::time::Instant;

use crate::ids::DictationId;
use crate::notice::{Notice, NoticeKind};
use crate::state::SessionState;
use crate::vocabulary::{DictationStyle, EngineReadiness, TriggerMode};

/// What the pill shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PillContent {
    /// Nothing.
    Hidden,
    /// A dictation is starting or recording.
    Listening(Listening),
    /// Dictations are waiting for their transcript or their turn to be inserted.
    Waiting(WaitReason),
    /// A notice.
    Notice(Notice),
}

impl PillContent {
    /// In order: listening while a dictation starts or records; otherwise an error notice; otherwise waiting while
    /// any dictation remains; otherwise an information notice; otherwise hidden.
    pub fn of(state: &SessionState) -> Self {
        if let Some(live) = state.capture().live() {
            return Self::Listening(Listening {
                id: live.id(),
                mode: live.mode(),
                style: live.style(),
                since: live.press_time(),
            });
        }
        let notice = state.notice().copied();
        match notice {
            Some(notice) if notice.kind() == NoticeKind::Error => Self::Notice(notice),
            _ if state.dictation_count() > 0 => {
                Self::Waiting(if state.engine() == EngineReadiness::Ready {
                    WaitReason::Transcribing
                } else {
                    WaitReason::PreparingModel
                })
            }
            Some(notice) => Self::Notice(notice),
            None => Self::Hidden,
        }
    }
}

/// The listening pill's content.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Listening {
    /// The dictation listening (ruling A3), so whatever draws the pill numbers nothing itself. The pill's Stop and
    /// Cancel still name none (U16): they act on whatever is listening when they arrive.
    pub id: DictationId,
    /// In toggle mode the pill is Stop and a cancel button buds off it.
    pub mode: TriggerMode,
    /// Prompt style shows a small tag glyph before the time.
    pub style: DictationStyle,
    /// When the press arrived; the elapsed time counts from here.
    pub since: Instant,
}

/// Why the pill is waiting.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum WaitReason {
    /// The last words are being transcribed.
    Transcribing,
    /// The engine is not ready yet, so the wait is explained.
    PreparingModel,
}
