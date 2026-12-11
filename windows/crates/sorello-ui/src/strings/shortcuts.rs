//! Shortcuts (ui.md, 4.5 and 9).

/// Group title.
pub const DICTATION: &str = "Dictation";
/// Group title.
pub const DOUBLE_TAP: &str = "Double tap";

/// An action's name: the recorder's title, the tray's row, a refusal's subject.
pub const HOLD_TO_TALK: &str = "Hold to Talk";
/// See [`HOLD_TO_TALK`].
pub const TAP_TO_TOGGLE: &str = "Tap to Toggle";
/// See [`HOLD_TO_TALK`].
pub const PASTE_AGAIN: &str = "Paste Again";

/// The accessible name of the button that unsets Tap to Toggle or Paste Again ("Clear Paste Again shortcut").
pub fn clear_shortcut(title: &str) -> String {
    format!("Clear {title} shortcut")
}
/// The accessible name of the button that puts Hold to Talk back on its default keys, written inline
/// ("Use Left Win+Left Ctrl for Hold to Talk").
pub fn use_default(keys: &str, title: &str) -> String {
    format!("Use {keys} for {title}")
}

/// Refusal: nothing usable was pressed.
pub const REFUSAL_UNUSABLE: &str = "Press a key with modifiers, or modifier keys alone.";
/// Refusal: Escape.
pub const REFUSAL_ESCAPE: &str = "Escape cancels a dictation, so it can\u{2019}t be a shortcut.";
/// Refusal: a key that types, alone.
pub const REFUSAL_TYPING_KEY: &str =
    "Add a modifier such as Ctrl or Alt. A key that types can\u{2019}t be a shortcut alone.";
/// Refusal: keys Windows keeps (Win+L, Ctrl+Alt+Del). New on Windows.
pub const REFUSAL_RESERVED: &str = "Windows keeps these keys for itself.";
/// Refusal: another action has these keys ("Hold to Talk already uses these keys.").
pub fn refusal_used_by(title: &str) -> String {
    format!("{title} already uses these keys.")
}

/// The double tap row's title.
pub const DOUBLE_TAP_HOLD_TO_TALK: &str = "Double-tap Hold to Talk";
/// Double tap choice.
pub const HANDS_FREE: &str = "Dictate hands-free";
/// Double tap choice.
pub const PROMPT: &str = "Start a prompt";
/// Double tap choice.
pub const NOTHING: &str = "Do nothing";
/// What [`HANDS_FREE`] does: the pop-up's accessible description.
pub const HANDS_FREE_EXPLANATION: &str =
    "Tap Hold to Talk twice to start. Tap it once more to stop and paste.";
/// What [`PROMPT`] does.
pub const PROMPT_EXPLANATION: &str = "Tap Hold to Talk, then hold it as you speak. The text starts with a tag, so an AI agent knows it was dictated.";
/// What [`NOTHING`] does.
pub const NOTHING_EXPLANATION: &str = "Tapping Hold to Talk twice does nothing.";

/// The prompt tag's row title.
pub const TAG: &str = "Tag";
/// The prompt tag as a screen reader reads it ("Tag: [dictated]").
pub fn tag_label(tag: &str) -> String {
    format!("Tag: {tag}")
}
