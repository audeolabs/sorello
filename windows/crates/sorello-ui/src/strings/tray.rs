//! The tray menu (ui.md, 3.2 and 9). The shortcuts' names are Shortcuts' (`strings::shortcuts`), "Not set" is the
//! keys' (`strings::keys`), and the state line is the status's (`strings::status`), so each is written once.

/// The remedy for a model that failed to load or stopped: load it again.
pub const RETRY: &str = "Retry";
/// The remedy for a model not downloaded, or damaged: opens General, where the download is.
pub const DOWNLOAD: &str = "Download\u{2026}";
/// The remedy for a blocked microphone: opens General, where the way to Windows' setting is.
pub const FIX: &str = "Fix\u{2026}";
/// The heading over the three shortcuts. Win32 menus have no headings, so it is drawn as an unavailable row.
pub const SHORTCUTS: &str = "Shortcuts";
/// Copies the last dictation's text.
pub const COPY_LAST_DICTATION: &str = "Copy Last Dictation";
/// Opens the Dictionary screen.
pub const DICTIONARY: &str = "Dictionary";
/// Opens the Run Log screen.
pub const RUN_LOG: &str = "Run Log";
/// Opens the main window at the screen it last showed.
pub const SETTINGS: &str = "Settings\u{2026}";
/// Quits the app, named as the build names it ("Quit Sorello").
pub fn quit(app_name: &str) -> String {
    format!("Quit {app_name}")
}
