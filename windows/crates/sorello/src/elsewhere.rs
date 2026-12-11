//! `main` on a system that is not Windows, where the executable is built only so the workspace builds everywhere.
//! It never reaches the app: it says what this program is and where to look instead, and fails. This is the one
//! file of the executable allowed to print (`windows/scripts/check-rules.py`), because it is never compiled into
//! the Windows app.

use std::process::ExitCode;

/// Prints one line to standard error and returns failure.
pub fn main() -> ExitCode {
    eprintln!(
        "sorello: Sorello for Windows runs only on Windows. On this machine, `make -C windows check` tests it and \
         `make -C windows snapshots` draws it."
    );
    ExitCode::FAILURE
}
