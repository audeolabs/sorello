//! How Sorello's own files are touched: read within a bound, replaced whole or not at all, moved aside without
//! overwriting anything, removed, and their stale temporary files swept, never through a link below the folder they
//! were given, and with patience for another process that holds a file for a moment.
//!
//! On Windows an indexer, a virus scanner or a backup tool may open any file for a moment without letting it be read,
//! renamed or deleted. Which errors that gives, how long they are waited out, and that the wait gives way to a cancel
//! are decided here once ([`Patience`]), for the dictionary, the settings, the macros, the Run Log and the model.
//! What a file means is its store's business; how it is touched is this crate's.
#![forbid(unsafe_code)]

mod folder;
mod patience;

pub use folder::{Folder, Read, Stored, is_temporary};
pub use patience::Patience;
