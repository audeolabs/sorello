//! The state line (ui.md, 4.2), shown in the sidebar, the tray menu and setup.

/// Everything is ready.
pub const READY: &str = "Ready";
/// The model is loading.
pub const PREPARING: &str = "Preparing model";
/// The model is downloading.
pub const DOWNLOADING: &str = "Downloading speech model";
/// The model could not be loaded.
pub const MODEL_UNAVAILABLE: &str = "Speech model unavailable";
/// The model loaded, then stopped (ruling E27).
pub const MODEL_STOPPED: &str = "Speech model stopped";
/// A model file does not match its pin (ruling A19).
pub const MODEL_DAMAGED: &str = "Speech model damaged";
/// The model is not on the PC.
pub const MODEL_MISSING: &str = "Speech model not downloaded";
/// Windows blocks the microphone.
pub const MICROPHONE_BLOCKED: &str = "Microphone access needed";
/// The keyboard hook could not be installed. New on Windows.
pub const SHORTCUTS_UNAVAILABLE: &str = "Shortcuts aren\u{2019}t working";
/// Input goes to another desktop (a password prompt). New on Windows.
pub const SHORTCUTS_PAUSED: &str = "Shortcuts paused for a password prompt";
/// An app running as administrator is in front. New on Windows.
pub const SHORTCUTS_PAUSED_ELEVATED: &str = "Shortcuts paused for an admin app";
