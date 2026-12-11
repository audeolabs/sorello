//! `sorello-sim`: Sorello's real composition and real shell, run natively on a Mac over the simulated platform, with a
//! control window of its own in the same Rune app (ruling A11: a developer executable, never packaged).
//!
//! ```text
//! sorello-sim [--data <folder>] [--models <compat folder>] [--golden <folder>] [--inspect-socket <path>]
//!             [--seconds <n>]
//! ```
//!
//! - `--data`: the data folder, which is kept. Without it, a new folder under the system's temporary folder, removed
//!   when the simulator ends, so every such run starts with setup.
//! - `--models` (default `SORELLO_MODEL_DIR`): the pinned model's files, which the simulated download serves at disk
//!   speed. Without it, setup's download fails as a connection that cannot be made.
//! - `--golden` (default `SORELLO_GOLDEN_DIR`): the golden data, whose `audio/*.wav` clips the microphone plays.
//! - `--inspect-socket`: Rune's inspector on a Unix socket at that path (owner-only), through which a tool reads the
//!   windows' trees and pixels and gives them input. Rune opens it only in a debug build.
//! - `--seconds`: quit after that long.
//!
//! Diagnostics (contentless by type) and the simulator's own notes go to standard error; nothing is written
//! elsewhere but the data folder.
#![forbid(unsafe_code)]

mod clips;
mod keys;
mod panel;
mod watch;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{env, fs, thread};

use rune::{App, AppSpec, WindowSpec};
use sorello_app::shell::Shell;
use sorello_app::simulated::{Pace, simulated};
use sorello_app::{Config, Sorello};
use sorello_core::Diagnostics;
use sorello_engine::ModelOptions;
use sorello_model::Pin;
use sorello_ui::pill::PillValue;
use sorello_win_shell::{Channel, Identity, LaunchKind, first_window};

use crate::clips::Clips;
use crate::panel::Panel;
use crate::watch::{Observed, Watcher};

const USAGE: &str = "usage: sorello-sim [--data <folder>] [--models <compat folder>] [--golden <folder>] \
[--inspect-socket <path>] [--seconds <n>]";

/// What the command line asks.
#[derive(Debug, Default)]
struct Options {
    data: Option<PathBuf>,
    models: Option<PathBuf>,
    golden: Option<PathBuf>,
    inspect_socket: Option<String>,
    seconds: Option<f64>,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Options, String> {
        let mut options = Options::default();
        while let Some(flag) = args.next() {
            let flag = flag.to_string_lossy().into_owned();
            let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"));
            match flag.as_str() {
                "--data" => options.data = Some(value()?.into()),
                "--models" => options.models = Some(value()?.into()),
                "--golden" => options.golden = Some(value()?.into()),
                "--inspect-socket" => {
                    options.inspect_socket = Some(
                        value()?
                            .into_string()
                            .map_err(|_| "the socket path is not text")?,
                    )
                }
                "--seconds" => {
                    let seconds = value()?
                        .to_str()
                        .and_then(|s| s.parse::<f64>().ok())
                        .filter(|s| s.is_finite() && *s > 0.0)
                        .ok_or("--seconds needs a positive number")?;
                    options.seconds = Some(seconds);
                }
                other => return Err(format!("unknown argument {other}")),
            }
        }
        options.models = options
            .models
            .or_else(|| env::var_os("SORELLO_MODEL_DIR").map(PathBuf::from));
        options.golden = options
            .golden
            .or_else(|| env::var_os("SORELLO_GOLDEN_DIR").map(PathBuf::from));
        Ok(options)
    }
}

fn main() -> ExitCode {
    let options = match Options::parse(env::args_os().skip(1)) {
        Ok(options) => options,
        Err(problem) => {
            eprintln!("sorello-sim: {problem}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let (data, temporary) = match &options.data {
        Some(data) => (data.clone(), false),
        None => (temporary_folder(), true),
    };
    if let Err(error) = fs::create_dir_all(&data) {
        eprintln!("sorello-sim: the data folder could not be made: {error}");
        return ExitCode::FAILURE;
    }
    if temporary {
        eprintln!("sim: data folder (removed at the end): {}", data.display());
    }
    let ended = run(options, data.clone());
    if temporary {
        let _ = fs::remove_dir_all(&data);
    }
    ended
}

fn run(options: Options, data: PathBuf) -> ExitCode {
    let identity = Identity::of(Channel::Development);
    let diagnostics = Diagnostics::new(|event| eprintln!("diagnostic: {event:?}"));
    let (platform, simulation) = simulated(options.models.clone());
    simulation.set_pace(Pace::RealTime);
    for (key, name) in keys::names() {
        simulation.name_key(key, name);
    }
    let clips = Clips::in_golden(options.golden.as_deref());
    let pill = Arc::new(Mutex::new(PillValue::Hidden));
    // Sets the window in front: the text box.
    let panel = Panel::new(simulation.clone(), clips, Arc::clone(&pill));

    // Read now, off the UI thread, where the shell reads it as each window comes forward.
    let _ = utc_offset();
    let (shell, surface, platform) = Shell::new(identity, platform, utc_offset);
    let surface = Box::new(Observed::new(surface, Arc::clone(&pill)));
    let config = Config {
        data,
        identity,
        pin: Pin::bundled(),
        engine: ModelOptions::recommended(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        diagnostics,
    };
    let app = match Sorello::start(config, platform, surface) {
        Ok(app) => app,
        Err(error) => {
            eprintln!("sorello-sim: the app did not start: {error:?}");
            return ExitCode::FAILURE;
        }
    };
    let first = first_window(LaunchKind::ByUser, app.setup_needed());
    eprintln!(
        "sim: setup needed: {}; first window: {first:?}",
        app.setup_needed()
    );

    let mut watcher = None;
    let end = shell.run_with(app, first, |ui| {
        let mut ui = match &options.inspect_socket {
            Some(path) => ui.args(["--inspect-socket".to_owned(), path.clone()]),
            None => ui,
        };
        let control = App::new(AppSpec::new(
            panel::TITLE,
            panel::SIZE,
            panel::unreachable_init,
            panel::view,
        ))
        .init(move || panel)
        .args(Vec::new());
        let (handle, _) = ui.window(WindowSpec::from_app("simulator", control));
        watcher = Watcher::start(simulation, pill, handle.clone());
        if let Some(seconds) = options.seconds {
            let _ = thread::Builder::new()
                .name("sim-timer".into())
                .spawn(move || {
                    thread::sleep(Duration::from_secs_f64(seconds));
                    eprintln!("sim: {seconds} s are up: quitting");
                    handle.quit();
                });
        }
        ui
    });
    drop(watcher);
    eprintln!("sim: ended: {:?}, quit {:?}", end.failure, end.quit);
    match end.failure {
        None => ExitCode::SUCCESS,
        Some(_) => ExitCode::FAILURE,
    }
}

/// A new folder under the system's temporary folder.
fn temporary_folder() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    env::temp_dir().join(format!("sorello-sim-{}-{nanos}", std::process::id()))
}

/// This Mac's offset from UTC, in seconds east, read once (from `date +%z`: `std` has no time zones) and given each
/// time a window comes forward (ruling A17). `None` (times in UTC) if it cannot be read.
fn utc_offset() -> Option<i32> {
    static OFFSET: OnceLock<Option<i32>> = OnceLock::new();
    *OFFSET.get_or_init(|| {
        let output = Command::new("date").arg("+%z").output().ok()?;
        parse_offset(std::str::from_utf8(&output.stdout).ok()?.trim())
    })
}

/// `+hhmm` or `-hhmm` in seconds east of UTC.
fn parse_offset(text: &str) -> Option<i32> {
    let (sign, digits) = match text.as_bytes().first()? {
        b'+' => (1, &text[1..]),
        b'-' => (-1, &text[1..]),
        _ => return None,
    };
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hours: i32 = digits[..2].parse().ok()?;
    let minutes: i32 = digits[2..].parse().ok()?;
    (hours <= 14 && minutes < 60).then_some(sign * (hours * 3600 + minutes * 60))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_from_date() {
        assert_eq!(parse_offset("-0800"), Some(-8 * 3600));
        assert_eq!(parse_offset("+0530"), Some(5 * 3600 + 30 * 60));
        assert_eq!(parse_offset("+0000"), Some(0));
        assert_eq!(parse_offset("0800"), None);
        assert_eq!(parse_offset("+08"), None);
        assert_eq!(parse_offset("+0861"), None);
        assert_eq!(parse_offset(""), None);
    }

    #[test]
    fn the_command_line() {
        let args = |list: &[&str]| {
            list.iter()
                .map(OsString::from)
                .collect::<Vec<_>>()
                .into_iter()
        };
        let options = Options::parse(args(&[
            "--data",
            "d",
            "--seconds",
            "2.5",
            "--inspect-socket",
            "s",
        ]))
        .unwrap();
        assert_eq!(options.data, Some(PathBuf::from("d")));
        assert_eq!(options.seconds, Some(2.5));
        assert_eq!(options.inspect_socket.as_deref(), Some("s"));
        assert!(Options::parse(args(&["--seconds", "0"])).is_err());
        assert!(Options::parse(args(&["--data"])).is_err());
        assert!(Options::parse(args(&["--what"])).is_err());
    }
}
