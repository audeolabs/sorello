//! What the composition itself records. Like every diagnostic, a value of enums and numbers only.

use sorello_core::DiagnosticEvent;

/// Something the composition saw go wrong.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum AppDiagnostic {
    /// The installed model matched its pin but `sorello-engine` refused it. Which rule it broke is not recorded:
    /// the engine's error names tensors, which is the model's business, not the user's.
    ModelRefused,
    /// The recogniser panicked; the engine dropped the model (ruling E21).
    RecogniserPanicked,
    /// The session thread did not end within `SESSION_AT_QUIT` while quitting.
    SessionOutlivedQuit,
    /// A paste was still under way when quitting stopped waiting for the inserter.
    InserterBusyAtQuit,
    /// The Run Log had not finished writing when quitting stopped waiting for it.
    RunLogUnflushedAtQuit,
    /// The keyboard hook could not be started (its thread or window was refused): no shortcut works.
    KeyboardNotStarted,
    /// A copy the user asked for (Copy Last Dictation, the Run Log's Copy) did not reach the clipboard (ruling A6).
    NotCopied,
}

impl DiagnosticEvent for AppDiagnostic {}
