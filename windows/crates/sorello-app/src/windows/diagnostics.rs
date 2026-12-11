//! The `sorello` executable's diagnostics sink (ruling A20), the one place in the shipped graph allowed to write
//! to standard error, and only in a debug build (the `print` rule check holds it to that).
//!
//! Every event that reaches it is a `DiagnosticEvent`: enums, ids and numbers, never text, a key, a path or a
//! device's name (section 11 of the contract), so its `Debug` form carries no content.

use sorello_core::Diagnostics;

/// Where the executable's diagnostics go. In a debug build each event's `Debug` form is written to standard error
/// as one line, in one write under the stream's lock, so events recorded on different threads never interleave;
/// that is how the first runs on Windows are watched (`sorello.exe 2> file`). In a release build every event is
/// dropped (ruling A9). Nothing is written to disk in either: a file holds the lines only if whoever started the
/// process redirected standard error to one.
pub(super) fn sink() -> Diagnostics {
    #[cfg(debug_assertions)]
    {
        Diagnostics::new(to_standard_error)
    }
    #[cfg(not(debug_assertions))]
    {
        Diagnostics::silent()
    }
}

/// Writes `event` to standard error as one line. A write that fails (no standard error, a closed pipe) loses that
/// line and nothing else: diagnostics never stop the app.
#[cfg(debug_assertions)]
fn to_standard_error(event: &dyn std::fmt::Debug) {
    use std::io::Write as _;
    let line = format!("{event:?}\n");
    let _ = std::io::stderr().lock().write_all(line.as_bytes());
}
