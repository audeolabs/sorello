//! Setup (ui.md, 5, and the strings of section 9). What setup says as General does (the download's failure
//! reasons, the microphone's states, the model's problems, and the Download, Try Again, Retry and Open Settings
//! buttons) is worded once, in `strings::general`, and what it says as Shortcuts does (Hold to Talk, its Undo
//! button, a refusal) in `strings::shortcuts`; setup reads them from there.

/// The window's title bar.
pub const WINDOW_TITLE: &str = "Sorello Setup";

/// The progress pips' accessible name.
pub const PROGRESS: &str = "Setup";
/// The progress pips' accessible value: "Step 2 of 5".
pub fn position(step: usize, of: usize) -> String {
    format!("Step {step} of {of}")
}

/// Button: the previous step.
pub const BACK: &str = "Back";
/// Button: the next step.
pub const CONTINUE: &str = "Continue";
/// Button: leave this step without doing what it asks.
pub const NOT_NOW: &str = "Not Now";
/// Button: the welcome's way on.
pub const GET_STARTED: &str = "Get Started";
/// Button: close setup.
pub const DONE: &str = "Done";

/// The welcome's promises.
pub const ON_THIS_PC: &str = "On this PC";
/// See [`ON_THIS_PC`].
pub const NOTHING_SENT: &str = "Nothing sent";
/// See [`ON_THIS_PC`].
pub const KEPT_ONLY_HERE: &str = "Kept only here";
/// The promises read as one phrase.
pub const PROMISES: &str = "On this PC. Nothing sent. Kept only here.";

/// The model step's title.
pub const MODEL_TITLE: &str = "Speech model";
/// The model step's line, with the download's size ("106 MB").
pub fn model_line(size: &str) -> String {
    format!("A one-time download of {size}. Nothing you say leaves this PC.")
}
/// The model step's line once the model is on the PC, when the status no longer carries a size: the promise alone,
/// as the Mac says it when it has no size to state.
pub const MODEL_LINE_DONE: &str = "Nothing you say leaves this PC.";
/// The download's progress, read as one element.
pub const DOWNLOADING: &str = "Downloading the speech model";
/// The model is on the PC.
pub const MODEL_DONE: &str = "The speech model is on this PC.";

/// The microphone step's title.
pub const MICROPHONE_TITLE: &str = "Allow the microphone";
/// The microphone step's line.
pub const MICROPHONE_LINE: &str =
    "It listens only while you hold the shortcut, and the sound never leaves this PC.";

/// The shortcut step's title.
pub const SHORTCUT_TITLE: &str = "Choose your shortcut";
/// The shortcut step's line.
pub const SHORTCUT_LINE: &str = "Hold it to talk and let go to paste. Tap it twice to talk hands-free, and once more to finish.";

/// The test step's title.
pub const TEST_TITLE: &str = "Try it";
/// The test step's line, with Hold to Talk's keys ("Left Win+Left Ctrl").
pub fn test_line(keys: &str) -> String {
    format!("Hold {keys} and say something. Your words appear here.")
}
/// The test field's placeholder.
pub const TEST_PLACEHOLDER: &str = "Your words appear here";
/// The test field's accessible name.
pub const TEST_FIELD: &str = "Test field";
/// The test worked.
pub const IT_WORKS: &str = "It works. You\u{2019}re ready.";
/// The test waits for the model to load.
pub const TEST_PREPARING: &str =
    "The speech model is still preparing. Your words appear as soon as it is ready.";
/// The test waits for the download, with its progress ("62 MB of 106 MB").
pub fn test_downloading(progress: &str) -> String {
    format!("The speech model is still downloading, {progress}. Try it once it has arrived.")
}
/// The test cannot work without the model.
pub const TEST_NOT_DOWNLOADED: &str =
    "The speech model isn\u{2019}t downloaded yet. Download it to try dictating here.";
