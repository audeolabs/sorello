//! What the stores record when something goes wrong. Counts only: no path, name or text can be put in one.

use sorello_core::DiagnosticEvent;

/// Something a store noticed. Recorded through the `Diagnostics` the store was given; nothing is kept on disk.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PersistenceDiagnostic {
    /// `settings.json` is there but could not be opened; it is left alone.
    SettingsUnopenable,
    /// `settings.json` could not be read as settings and was moved aside, or could not be moved.
    SettingsUnreadable,
    /// Settings whose stored values were not of their form, and read as their defaults.
    SettingsValuesReset {
        /// How many.
        count: u32,
    },
    /// A change to the settings could not be saved.
    SettingsNotSaved,
    /// `macros.json` is there but could not be opened; it is left alone.
    MacrosUnopenable,
    /// `macros.json` could not be read as macros and was moved aside, or could not be moved.
    MacrosUnreadable,
    /// A change to the macros could not be saved.
    MacrosNotSaved,
    /// The Run Log's thread could not be started; the log keeps nothing this launch.
    RunLogNotStarted,
    /// The Run Log's index is there but could not be opened; it is left alone and changes wait for it.
    RunLogIndexUnopenable,
    /// The Run Log's index could not be read and was deleted.
    RunLogIndexUnreadable,
    /// A change to the Run Log was refused because its index could not be opened.
    RunLogWriteRefused,
    /// A recording could not be written; its entry was not saved.
    RunLogAudioNotSaved,
    /// The index could not be written; the change was not made.
    RunLogIndexNotSaved,
    /// Files no entry named, or temporary files, removed when the log was read.
    RunLogLeftoversRemoved {
        /// How many.
        count: u32,
    },
    /// Audio files that should have been deleted with their entry and could not be; they go when the log is next read.
    RunLogAudioNotDeleted {
        /// How many.
        count: u32,
    },
    /// A listener or `done` callback given to the Run Log panicked. The log went on; a listener that panicked is
    /// not called again.
    RunLogCallbackPanicked,
    /// A clear that could not delete everything.
    RunLogClearIncomplete {
        /// How many files remain, or 0 when the directory could not be listed.
        count: u32,
    },
}

impl DiagnosticEvent for PersistenceDiagnostic {}

/// A count for a diagnostic, saturating.
pub(crate) fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
