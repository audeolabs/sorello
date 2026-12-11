//! What everything that draws the session is given: one whole value, derived from the state.

use crate::pill::PillContent;
use crate::state::{MicrophoneState, SessionState};

/// The session as the pill and the tray menu draw it. A later screen that needs more gets a field here, not a
/// sink of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SessionView {
    /// What the pill shows.
    pub pill: PillContent,
    /// Whether there is a remembered text for Paste Again; the tray menu enables Paste Again from it. The text
    /// itself never travels here: [`SessionHandle::remembered_text`](crate::SessionHandle::remembered_text) gives it.
    pub has_remembered_text: bool,
    /// What is known of access to the microphone, for the status line and setup (ruling A2).
    pub microphone: MicrophoneState,
}

impl SessionView {
    /// The view of `state`.
    pub fn of(state: &SessionState) -> Self {
        Self {
            pill: PillContent::of(state),
            has_remembered_text: state.last_text().is_some(),
            microphone: state.microphone(),
        }
    }
}
