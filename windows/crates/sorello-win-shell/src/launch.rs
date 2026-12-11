//! How this process was started, and what it opens (ruling W4).

use std::ffi::OsString;

/// The argument the launch at login value passes.
pub const LOGIN_ARGUMENT: &str = "--login";

/// How this process was started.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LaunchKind {
    /// From Explorer, Start, a shortcut or a command line.
    ByUser,
    /// By the launch at login value.
    AtLogin,
}

/// `AtLogin` when any argument after the program name is exactly [`LOGIN_ARGUMENT`]; otherwise `ByUser`. Arguments
/// it does not know are ignored. `args` is the whole command line, program name first, as
/// `std::env::args_os` gives it.
pub fn launch_kind<I: IntoIterator<Item = OsString>>(args: I) -> LaunchKind {
    if args.into_iter().skip(1).any(|arg| arg == LOGIN_ARGUMENT) {
        LaunchKind::AtLogin
    } else {
        LaunchKind::ByUser
    }
}

/// What opens once the app has started.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FirstWindow {
    /// Nothing: the app waits in the notification area.
    None,
    /// The main window.
    Main,
    /// Setup.
    Setup,
}

/// `Setup` whenever setup is needed; otherwise `Main` for a launch by the user, so a launch never looks like it
/// did nothing, and `None` at login.
pub fn first_window(kind: LaunchKind, setup_needed: bool) -> FirstWindow {
    match (setup_needed, kind) {
        (true, _) => FirstWindow::Setup,
        (false, LaunchKind::ByUser) => FirstWindow::Main,
        (false, LaunchKind::AtLogin) => FirstWindow::None,
    }
}
