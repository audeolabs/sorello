//! The user's settings that the session reads.

/// What a double tap of Hold to Talk starts (rule 5).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum DoubleTap {
    /// A toggle recording in plain style. It goes on with no key held until Hold to Talk is tapped once more, or
    /// anything else that stops a toggle recording stops it. The default.
    #[default]
    HandsFree,
    /// A hold in prompt style: the second press is held, and the text starts with the prompt tag.
    Prompt,
    /// Nothing: a quick hold is an ordinary hold, and two taps start nothing special.
    Off,
}

/// A microphone the user chose, by the identifier its capture adapter gives it (on Windows, the audio endpoint's
/// ID). The session only carries it from the settings to the capture.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct MicrophoneId(String);

impl MicrophoneId {
    /// Wraps an identifier the capture adapter gave.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// The identifier, for the capture adapter.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The settings the session reads. The runtime holds the latest value and gives it to every event, so a change
/// applies from the next event on. What a dictation must keep (its style, its microphone, its text rules) is fixed
/// when it starts.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SessionSettings {
    /// What a double tap of Hold to Talk starts. Hands-free by default.
    pub double_tap: DoubleTap,
    /// Put the previous clipboard back after a paste. On by default.
    pub restore_clipboard: bool,
    /// The chosen microphone, or `None` for the system default.
    pub microphone: Option<MicrophoneId>,
}

impl SessionSettings {
    /// The settings of a new installation: a hands-free double tap, the clipboard restored, the default microphone.
    pub fn new() -> Self {
        Self {
            double_tap: DoubleTap::HandsFree,
            restore_clipboard: true,
            microphone: None,
        }
    }
}

impl Default for SessionSettings {
    /// The same as [`SessionSettings::new`].
    fn default() -> Self {
        Self::new()
    }
}
