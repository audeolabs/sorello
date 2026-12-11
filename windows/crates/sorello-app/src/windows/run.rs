//! `run`: Sorello on Windows, from `main`.

use std::process::ExitCode;

use rune::MessageDialog;
use sorello_engine::ModelOptions;
use sorello_model::Pin;
use sorello_win_shell::{
    Identity, LaunchKind, data_folder, first_window, local_utc_offset, remove_process_variable,
    set_process_variable,
};

use crate::app::{Config, Sorello};
use crate::environment::clear_framework_variables;
use crate::shell::Shell;

/// Said when the app cannot start: no data folder, a platform part that would not start, or a refused thread.
const NOT_STARTED: &str = "Sorello could not start.";
/// Said when the windows could not be shown.
const NO_WINDOWS: &str = "Sorello could not show its windows.";
/// What the user can do about either.
const TRY_AGAIN: &str = "Restart your computer and open Sorello again.";

/// Sorello on Windows, as `main` calls it once the AppUserModelID is set. In order: the UI framework's variables
/// cleared from this process's environment (ruling A29); one running copy (a later launch hands its arguments to the first and exits,
/// ruling W4); the data folder; the platform; the shell and the app; Rune's loop, until the app quits; then the
/// app's quit sequence, every wait bounded. A failure before the loop says so in a message box and exits with
/// failure.
pub fn run(identity: &'static Identity, launch: LaunchKind) -> ExitCode {
    // Before anything of Rune's runs (ruling A29). Rune reads about 130 `RUNE_...` variables in any build: one
    // (`RUNE_PERF=1`) opens a loopback connection, another (`RUNE_READY_DIR`) writes a file where it points, and the
    // rest have not each been read; its debug builds also send to a collector named by
    // `OTEL_EXPORTER_OTLP_ENDPOINT`. So every one of them leaves this process's environment, but for the
    // framework's own hand-over between two copies of the app (see `environment`), and `RUNE_PERF=0` then turns the
    // timing export off outright. Nothing in the user's environment can make the app open a socket or write outside
    // its data folder; the model's download stays its only connection. An app that cannot promise that does not
    // start.
    let cleared = clear_framework_variables(
        || std::env::vars_os().collect(),
        |name| remove_process_variable(name).is_ok(),
    );
    if !cleared || set_process_variable("RUNE_PERF", "0").is_err() {
        return failed(identity, NOT_STARTED);
    }
    if !rune::single_instance(identity.app_user_model_id()) {
        return ExitCode::SUCCESS;
    }
    // Standard error in a debug build, nowhere in a release build (rulings A9, A20).
    let diagnostics = super::diagnostics::sink();
    let Ok(data) = data_folder(identity) else {
        return failed(identity, NOT_STARTED);
    };
    let Ok(platform) = super::platform(identity, &diagnostics) else {
        return failed(identity, NOT_STARTED);
    };
    let (shell, surface, platform) = Shell::new(identity, platform, local_utc_offset);
    let config = Config {
        data,
        identity,
        pin: Pin::bundled(),
        engine: ModelOptions::recommended(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        diagnostics,
    };
    let Ok(app) = Sorello::start(config, platform, surface) else {
        return failed(identity, NOT_STARTED);
    };
    let first = first_window(launch, app.setup_needed());
    let end = shell.run(app, first);
    // The files are closed: a launch that came while quitting may start the next copy now.
    rune::release_instance();
    match end.failure {
        None => ExitCode::SUCCESS,
        Some(_) => failed(identity, NO_WINDOWS),
    }
}

/// Says `what` in a message box titled with the app's name, and fails.
fn failed(identity: &Identity, what: &str) -> ExitCode {
    let _ = MessageDialog::error(what)
        .title(identity.display_name())
        .detail(TRY_AGAIN)
        .show();
    ExitCode::FAILURE
}
