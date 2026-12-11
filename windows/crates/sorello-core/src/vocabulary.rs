//! The words the session shares with the ports: triggers, and what capture, speech and insertion report.

/// What the user asked for, as the shortcut adapter, the system adapter or the pill reports it. Each arrives with
/// the monotonic time it happened (see [`SessionEvent::Trigger`](crate::SessionEvent::Trigger)).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Trigger {
    /// Hold to Talk went down.
    HoldPressed,
    /// Hold to Talk came up, or stopped being held some other way.
    HoldReleased(ReleaseOrigin),
    /// The hold turned out to be the start of a chord (another key within 0.3 s): throw it away silently.
    HoldAbandoned,
    /// Tap to Toggle was pressed.
    TogglePressed,
    /// Escape.
    CancelPressed,
    /// Paste Again was pressed.
    PasteAgainPressed,
    /// The pill was clicked while it is Stop (toggle mode).
    PillStopClicked,
    /// The pill's cancel button was clicked.
    PillCancelClicked,
    /// The session was locked, switched to another user or disconnected, or the computer is about to sleep. A
    /// recording stops here, whatever the shortcut mode, and nothing resumes by itself afterwards.
    SystemInterrupted,
}

/// How a hold ended.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ReleaseOrigin {
    /// The shortcut's own key came up.
    KeyUp,
    /// The shortcut ended without a genuine key-up: the keyboard hook was removed, the bindings changed under it,
    /// or the input went to a desktop Sorello cannot see.
    Interrupted,
}

/// How a dictation records, which decides how it stops.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TriggerMode {
    /// Records while Hold to Talk is down.
    Hold,
    /// Records until it is stopped: started by Tap to Toggle, or by a hands-free double tap.
    Toggle,
}

/// What kind of text a dictation produces.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DictationStyle {
    /// The text as the rules make it.
    Plain,
    /// Prefixed with the prompt tag, so an AI agent reading it knows it was dictated.
    Prompt,
}

/// Why a capture could not start, or broke.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum CaptureFailure {
    /// Windows' privacy settings do not let desktop apps use the microphone. Nothing prompts the user; the session
    /// tells them where to change it.
    AccessDenied,
    /// There is no microphone, or the chosen or default one could not be opened.
    DeviceUnavailable,
    /// Any other failure, including a start the session gave up on (its start timer fired and it dropped the
    /// capture's handle).
    Failed,
}

/// Why the speech model is not ready.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum EngineFailure {
    /// No model is on this computer yet. Preparing again looks for it again.
    ModelMissing,
    /// A model file does not match its pin.
    ModelCorrupt,
    /// The model is there and checks out, but could not be loaded.
    LoadFailed,
    /// The model loaded, but the recogniser panicked and the engine dropped it (rulings E21, E27). Handled as
    /// [`EngineFailure::LoadFailed`] is, everywhere but in its words. Preparing again loads it afresh.
    RecogniserPanicked,
}

/// Whether the speech engine can transcribe.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum EngineReadiness {
    /// Loading or checking the model. Recording is allowed; transcripts wait for it.
    Preparing,
    /// Ready.
    Ready,
    /// Preparation failed. A press starts nothing until it is prepared again.
    Failed(EngineFailure),
}

/// Why a stream produced no transcript.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SpeechFailure {
    /// Preparation failed, so nothing can be transcribed.
    EngineUnavailable(EngineFailure),
    /// The stream was cancelled.
    Cancelled,
    /// Transcription failed.
    Failed,
}

/// What the text rules made of a transcript, and what the inserter is given to insert.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Default)]
pub struct Composed {
    /// The text to insert. Empty when the dictation was only a command ("press enter") or a macro with no text.
    pub text: String,
    /// Press Enter after the text. May be true with empty `text`: then Enter is pressed alone and the clipboard is
    /// not touched.
    pub press_enter: bool,
}

/// How an insertion transaction ended.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum InsertionOutcome {
    /// The paste (or a lone Enter) was posted. Windows does not say whether the app accepted it. An Enter skipped
    /// after a posted paste is still `Inserted`.
    Inserted,
    /// The rules produced no text and no Enter.
    NothingToInsert,
    /// The text could not be pasted for the user, so it was left on the clipboard for them to paste.
    LeftOnClipboard(ClipboardReason),
    /// Nothing reached the cursor or the clipboard for the user.
    Failed(InsertionFailure),
}

/// Why text was left on the clipboard instead of pasted.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ClipboardReason {
    /// A modifier key was still held after the wait: a paste posted then would be a different shortcut.
    ModifiersStillDown,
    /// The workstation is locked, another desktop has the input (a UAC prompt, the sign-in screen), or this user's
    /// session is not the active one.
    ScreenLocked,
    /// The window in front, its focused field or its selection changed while the text was being composed.
    TargetChanged,
    /// The window in front runs at a higher integrity level than Sorello (for example, as administrator), so
    /// Windows does not let Sorello's keystrokes reach it.
    TargetElevated,
}

/// Why an insertion failed.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum InsertionFailure {
    /// The clipboard could not be opened or written.
    ClipboardUnavailable,
    /// The paste keystroke could not be posted.
    EventPostFailed,
    /// The dictation was only a command (Enter) and it could not be posted. Nothing went to the clipboard.
    CommandNotPosted,
    /// The adapter let go of the transaction without reporting how it ended: an adapter fault, which the session
    /// also records as a diagnostic. The session itself never cancels an insertion.
    Abandoned,
}
