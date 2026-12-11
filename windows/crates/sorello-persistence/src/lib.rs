//! What Sorello remembers between launches: the settings, the voice macros and the Run Log.
//!
//! Each store is given the app's data directory by the composition root and decides nothing about where that is.
//! Every file is plain, versioned JSON (the Run Log's audio is WAV), replaced whole and atomically, and a store never
//! fails to open over what it finds: a file that cannot be opened is left alone, one that cannot be read is moved
//! aside (the Run Log's index is deleted). `windows/ARCHITECTURE.md`, "Persistence", states the formats exactly.
//!
//! In storage Sorello manages, audio and transcripts exist only in the Run Log.
#![forbid(unsafe_code)]

mod diagnostics;
mod macros;
mod run_log;
mod settings;
mod stored;
mod wav;

pub use diagnostics::PersistenceDiagnostic;
pub use macros::{Macro, MacroError, MacroId, MacroRefusal, MacroStore};
pub use run_log::{Cleared, LogEntry, LogEntryId, RunLogRecorder, RunLogStore};
pub use settings::{Settings, SettingsStore, text_rules};
pub use stored::{NotSaved, Opening};
