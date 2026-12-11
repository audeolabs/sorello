//! What the shell records through `Diagnostics`: names and Win32 error numbers, never a path, a name or a title.

use sorello_core::DiagnosticEvent;

/// Something the shell's Win32 half noticed that a person checking the app on Windows would want to see.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ShellDiagnostic {
    /// Session notifications could not be registered yet because Remote Desktop Services had not started (as at a
    /// launch at login); the watch tries again every second. Recorded once.
    SessionNotifyRetry,
    /// The session watch's window procedure panicked (a bug, ruling W21). The message was answered as Windows would
    /// answer one the procedure does not handle; an interruption it carried may not have been reported.
    SystemWindowPanicked,
    /// The download's WinHTTP callback panicked (a bug, ruling W21). The call it completed was failed, so the download
    /// ends as a failed connection rather than waiting.
    DownloadCallbackPanicked,
    /// Session notifications could not be registered, with this Win32 error; a lock will not interrupt a dictation.
    SessionNotifyFailed(u32),
    /// Suspend notifications could not be registered, with this Win32 error; a lock usually comes first anyway.
    SuspendNotifyFailed(u32),
    /// Sorello's own integrity level could not be read, with this Win32 error; every window's elevation is unknown.
    OwnIntegrityUnreadable(u32),
    /// waveOut did not give a buffer back after a stop, so its memory was left allocated rather than freed while
    /// the device might still read it.
    PlaybackBufferAbandoned,
}

impl DiagnosticEvent for ShellDiagnostic {}
