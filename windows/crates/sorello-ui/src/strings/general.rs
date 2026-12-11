//! General (ui.md, 4.4).

/// Group title.
pub const SPEECH_MODEL: &str = "Speech model";
/// Group title.
pub const PERMISSIONS: &str = "Permissions";
/// Group title.
pub const INPUT: &str = "Input";
/// Group title.
pub const APP: &str = "App";

/// Where the model runs, once ready.
pub const MODEL_READY_DETAIL: &str = "On this PC, on its processor.";
/// While the model loads.
pub const MODEL_PREPARING_DETAIL: &str =
    "Loading takes a moment each time the app opens. You can dictate meanwhile.";
/// A model that could not be loaded.
pub const MODEL_COULD_NOT_LOAD: &str =
    "The speech model couldn\u{2019}t be loaded. Trying again usually works.";
/// A model that loaded, then stopped (ruling E27).
pub const MODEL_STOPPED: &str = "The speech model stopped unexpectedly. Trying again loads it.";
/// A damaged model, where the download's size is said beside it (setup's model step).
pub const MODEL_DAMAGED: &str = "A speech model file is damaged. Downloading it again repairs it.";
/// A damaged model, with the download's size ("106 MB"; rulings U15, A19), said as the missing model's is.
pub fn model_damaged(size: &str) -> String {
    format!("{MODEL_DAMAGED} {size}, from Hugging Face.")
}
/// A model not downloaded, with its size ("138 MB").
pub fn model_not_downloaded(size: &str) -> String {
    format!("Not downloaded yet. {size}, from Hugging Face.")
}
/// A download's progress ("62 MB of 138 MB").
pub fn model_progress(received: &str, size: &str) -> String {
    format!("{received} of {size}")
}
/// A dropped connection.
pub const DOWNLOAD_CONNECTION: &str =
    "The connection dropped. Try again when you\u{2019}re online.";
/// The server did not provide the model.
pub const DOWNLOAD_SERVER: &str = "Hugging Face didn\u{2019}t provide the model. Try again later.";
/// What arrived failed its check.
pub const DOWNLOAD_CHECK: &str = "The download didn\u{2019}t pass its check. Try again.";
/// Not enough space, with the size.
pub fn download_disk(size: &str) -> String {
    format!("There isn\u{2019}t enough free space. The model needs {size}.")
}

/// The model's trailing words.
pub const READY: &str = "Ready";
/// The model's trailing words.
pub const PREPARING: &str = "Preparing";
/// Button.
pub const RETRY: &str = "Retry";
/// Button.
pub const DOWNLOAD: &str = "Download";
/// Button.
pub const CANCEL: &str = "Cancel";
/// Button.
pub const TRY_AGAIN: &str = "Try Again";

/// Accessible description of Retry.
pub const RETRY_HELP: &str = "Loads the speech model again";
/// Accessible description of Download.
pub const DOWNLOAD_HELP: &str = "Downloads the speech model from Hugging Face";
/// Accessible description of Cancel.
pub const CANCEL_HELP: &str = "Stops the download. Starting it again goes on from here.";
/// Accessible description of Try Again.
pub const TRY_AGAIN_HELP: &str = "Downloads the speech model again, from where it stopped";

/// The microphone rows' title.
pub const MICROPHONE: &str = "Microphone";
/// Access allowed.
pub const ALLOWED: &str = "Allowed";
/// Access not known yet.
pub const NOT_CHECKED: &str = "Not checked yet";
/// Access blocked: the trailing words.
pub const NOT_ALLOWED: &str = "Not allowed";
/// Access blocked: the detail.
pub const MICROPHONE_BLOCKED_DETAIL: &str =
    "Off in Windows privacy settings, so nothing can be heard.";
/// Button that opens Windows' privacy settings.
pub const OPEN_SETTINGS: &str = "Open Settings";

/// The pop-up's caption when the system's default is chosen.
pub const DEFAULT: &str = "Default";
/// The pop-up's first item.
pub fn system_default(name: &str) -> String {
    format!("System default ({name})")
}
/// The pop-up's first item when the default has no name.
pub const SYSTEM_DEFAULT: &str = "System default";
/// A microphone Windows gave no name.
pub const UNNAMED_MICROPHONE: &str = "Microphone";

/// Switch.
pub const OPEN_AT_SIGN_IN: &str = "Open at sign-in";
/// Launch at sign-in turned off in Windows' Startup apps. New on Windows.
pub const SIGN_IN_OFF_IN_STARTUP_APPS: &str = "Turned off in Windows Settings, under Startup apps.";
/// Accessible description of the button beside it, which reads [`OPEN_SETTINGS`] (ruling U17).
pub const OPEN_STARTUP_APPS_HELP: &str = "Opens Startup apps in Windows Settings";
/// Launch at sign-in that cannot be changed. New on Windows.
pub const SIGN_IN_UNAVAILABLE: &str = "Windows didn\u{2019}t let Sorello change this.";
/// Switch.
pub const RESTORE_CLIPBOARD: &str = "Restore the clipboard";
/// Switch.
pub const KEEP_RUN_LOG: &str = "Keep a Run Log";
