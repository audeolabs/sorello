//! About (ui.md, 4.9 and 9).

/// The emblem card's version line: "Version 0.0.1", or "Version 0.0.1 (7)" for a build that has a number (ruling
/// A14: a Windows build has none in v0).
pub fn version(version: &str, build: Option<&str>) -> String {
    match build {
        Some(build) => format!("Version {version} ({build})"),
        None => format!("Version {version}"),
    }
}

/// Group title.
pub const PRIVACY: &str = "Privacy";
/// Group title.
pub const SPEECH_MODEL: &str = "Speech model";
/// Group title.
pub const ACKNOWLEDGEMENTS: &str = "Acknowledgements";

/// The privacy promise. Windows says PC where the Mac says Mac.
pub const PRIVACY_TITLE: &str = "Nothing you say leaves this PC.";
/// What stays on the PC and the one connection the app makes, with the app's name. v0 does not update itself, so
/// the Mac's "and to check for a newer version of itself" is not said; the download is of one speech model.
pub fn privacy_detail(app_name: &str) -> String {
    format!(
        "Speech is recognised here, and the Run Log, the dictionary and your settings stay here. \
         {app_name} connects to the network only to download its speech model."
    )
}

/// A notice's button.
pub const VIEW: &str = "View";
/// A notice's button, as a screen reader names it.
pub fn view_named(title: &str) -> String {
    format!("View {title}")
}

/// The notice dialog's button.
pub const CLOSE: &str = "Close";
/// The notice dialog's scrolling text, as a screen reader names it.
pub fn notice_text_named(title: &str) -> String {
    format!("{title}, full text")
}
