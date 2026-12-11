//! Sorello for Windows: the executable. It holds `main` and nothing else; `sorello-app` builds the objects and
//! connects them.
//!
//! `main` follows the shell's start order (`windows/ARCHITECTURE.md`, "The shell"): the AppUserModelID first, before
//! any window exists, as Microsoft requires; then everything else, which is the composition's: one running copy,
//! the data folder, the shell window, and the first window this launch opens.
//!
//! The executable is a Windows app. Built for any other system it only says so (see `elsewhere.rs`).
#![windows_subsystem = "windows"]
#![forbid(unsafe_code)]

use std::process::ExitCode;

#[cfg(windows)]
fn main() -> ExitCode {
    use sorello_win_shell::{Channel, Identity, launch_kind, set_app_user_model_id};

    let identity = Identity::of(Channel::BUILT);
    // A failure only leaves taskbar grouping to Windows' own heuristics, so it is not worth stopping for.
    let _ = set_app_user_model_id(identity);
    sorello_app::run(identity, launch_kind(std::env::args_os()))
}

#[cfg(not(windows))]
mod elsewhere;

#[cfg(not(windows))]
fn main() -> ExitCode {
    elsewhere::main()
}
