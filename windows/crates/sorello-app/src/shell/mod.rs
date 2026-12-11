//! The shell: Rune's event loop and everything drawn on it (rulings U8 to U19, W4, W5). The main window and setup,
//! the pill's three overlays, and the tray icon with its menu, joined to the app through a [`Surface`] (the app
//! thread draws through it) and the app's ways in (the windows report through them).
//!
//! It runs on the UI thread, on Windows and, over the simulated platform, on a Mac (Rune runs on both), so the
//! simulator shows what Windows draws. What only Windows gives (one running copy, the data folder, the platform)
//! is decided before it, by `run` on Windows and by the simulator on a Mac; the shell takes what it needs as
//! arguments.
//!
//! In order, [`Shell::run`] waits for the windows' first values, builds the windows, the overlays and the tray,
//! starts the keyboard hook once the loop exists (the shortcuts contract, "Start order"), opens the first window,
//! runs the loop until the app quits (the tray's Quit, through the app thread), and then quits the app.

mod forward;
mod menu;
mod overlays;
mod place;
mod surface;
mod windows;

#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rune::{App, AppSpec, Tray, WindowSpec};
use sorello_design::pill::Display;
use sorello_ui::main_window::{self, MainAction, MainWindow};
use sorello_ui::pill::{Appearance, PillEvent};
use sorello_ui::setup::{self, SetupAction, SetupWindow};
use sorello_ui::strings;
use sorello_ui::theme;
use sorello_ui::tray::TrayValue;
use sorello_win_shell::{FirstWindow, Identity, LaunchKind, launch_kind};

use self::forward::forward;
use self::menu::TrayAction;
use self::overlays::Overlays;
use self::place::{OverlayOp, PillRoute, route};
use self::surface::{Shared, ShellSurface};
use self::windows::{RuneTray, RuneWindows};
use crate::app::{QuitReport, Sorello, Surface, Window};
use crate::platform::{Look, Platform};

/// How long [`Shell::run`] waits for the app thread's first values. It gives them as soon as it starts, from
/// what it has already read; this bound is only for an app thread that never starts drawing.
const FIRST_VALUES: Duration = Duration::from_secs(10);

/// The shell, made before the app starts so the app can be given its surface.
pub struct Shell {
    identity: &'static Identity,
    shared: Arc<Shared>,
    look: Arc<dyn Look>,
    utc_offset: fn() -> Option<i32>,
}

/// Why the shell's loop did not run. The app has been quit either way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShellError {
    /// The app thread gave no first value for the windows in time.
    NoFirstValues,
    /// Rune's event loop could not start (no display) or failed.
    EventLoop,
}

/// How the shell ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ShellEnd {
    /// Why the loop did not run, or `None` when it ran until the app quit.
    pub failure: Option<ShellError>,
    /// How quitting the app went.
    pub quit: QuitReport,
}

impl Shell {
    /// The shell for `identity`, and the surface to give [`Sorello::start`] with the platform it returns. The
    /// shell takes the platform's look and reads the monitor in front through it; the platform it returns carries
    /// a look that shares it. `utc_offset` reads the local time's offset from UTC in effect now, in seconds east of
    /// UTC, on the UI thread, each time a window comes forward (rulings U1, A17); `None` shows the Run Log in UTC.
    pub fn new(
        identity: &'static Identity,
        mut platform: Platform,
        utc_offset: fn() -> Option<i32>,
    ) -> (Shell, Box<dyn Surface>, Platform) {
        let look: Arc<dyn Look> = Arc::from(platform.look);
        platform.look = Box::new(SharedLook(Arc::clone(&look)));
        let shared = Shared::new();
        let surface = Box::new(ShellSurface::new(Arc::clone(&shared), Arc::clone(&look)));
        let shell = Shell {
            identity,
            shared,
            look,
            utc_offset,
        };
        (shell, surface, platform)
    }

    /// Runs the UI on this thread (the process's main thread) until the app quits, then quits `app` and says how.
    /// `first` is what opens once the loop runs (`sorello_win_shell::first_window`).
    pub fn run(self, app: Sorello, first: FirstWindow) -> ShellEnd {
        self.run_extended(app, first, |ui| ui)
    }

    /// [`Shell::run`], with `extend` given Rune's app once the shell has built its windows, its overlays and the
    /// tray, just before the loop runs: a developer executable adds what it needs there (a window of its own,
    /// Rune's own flags through `App::args`). It exists only with the `simulated` feature, which the `sorello`
    /// executable never enables (ruling A10).
    #[cfg(feature = "simulated")]
    pub fn run_with(
        self,
        app: Sorello,
        first: FirstWindow,
        extend: impl FnOnce(App<MainWindow>) -> App<MainWindow>,
    ) -> ShellEnd {
        self.run_extended(app, first, extend)
    }

    /// [`Shell::run`]'s body, with `extend` applied to Rune's app last, before its loop runs.
    fn run_extended(
        self,
        app: Sorello,
        first: FirstWindow,
        extend: impl FnOnce(App<MainWindow>) -> App<MainWindow>,
    ) -> ShellEnd {
        let Some(values) = self.shared.first(FIRST_VALUES) else {
            return ShellEnd {
                failure: Some(ShellError::NoFirstValues),
                quit: app.quit(),
            };
        };
        theme::register_fonts();
        let feed = app.level_feed();
        let running = Running::new(app);
        let utc_offset = self.utc_offset;
        let opened: Arc<dyn Fn(Window) + Send + Sync> = {
            let running = running.clone();
            // On the UI thread, as a window opens or comes forward.
            Arc::new(move |window| {
                running.with(|app| {
                    // The layout the user may have changed since the last opening (ruling A12), before the window
                    // shows; then launch at login, the local time's offset (ruling A17; none read: UTC) and, for
                    // setup, its place.
                    app.read_keyboard_layout();
                    app.window_shown(window, utc_offset().unwrap_or(0));
                });
            })
        };

        let (main_tx, main_rx) = mpsc::channel();
        let (setup_tx, setup_rx) = mpsc::channel();
        let (pill_tx, pill_rx) = mpsc::channel();
        let name = self.identity.display_name();

        let main_value = values.main;
        let mut ui = App::new(AppSpec {
            min_size: Some(theme::metrics::WINDOW_MIN),
            poll: Some(main_window::poll),
            on_key: Some(main_window::on_key),
            ..AppSpec::new(
                name,
                theme::metrics::WINDOW,
                replaced_main,
                main_window::view,
            )
        })
        .init(move || MainWindow::new(main_value, main_tx))
        // Sorello reads its own command line (`--login`); Rune is given none of it. Given arguments, Rune also reads
        // none of its environment variables (`RUNE_INSPECT_SOCKET` among them), so the app takes no Rune flag.
        .args(Vec::new())
        .windowless()
        .release_gpu_when_closed();
        let main = ui.handle();
        ui = {
            let (main, opened) = (main.clone(), Arc::clone(&opened));
            // A later launch hands its arguments here (`rune::single_instance`): one by the user brings the main
            // window forward; one at login does nothing (ruling W4).
            ui.on_open_args(move |_, launch, _| {
                if later_launch_opens(launch.args()) {
                    opened(Window::Main(None));
                    main.open();
                    main.focus();
                }
            })
        };

        let setup_value = values.setup;
        let setup_app = App::new(AppSpec {
            on_key: Some(setup::on_key),
            ..AppSpec::new(
                strings::setup::WINDOW_TITLE,
                setup::WINDOW_SIZE,
                replaced_setup,
                setup::view,
            )
        })
        .init(move || SetupWindow::new(setup_value, setup_tx))
        .args(Vec::new())
        .windowless()
        .release_gpu_when_closed();
        let (setup, _) = ui.window(WindowSpec::from_app("setup", setup_app));

        let overlays = Arc::new(Mutex::new(Overlays::new(&mut ui, feed, pill_tx)));
        let tray = self.tray(&values.tray, &running);

        self.shared.attach(Box::new(RuneWindows {
            main: main.clone(),
            setup,
            tray: Arc::clone(&tray),
            overlays: Arc::clone(&overlays),
            opened,
        }));
        forward_all(&running, main_rx, setup_rx, pill_rx, move |ops| {
            overlays
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .apply(ops);
        });
        {
            // Queued now, run on the UI thread once the loop exists, even with no window open: the hook must
            // start after the loop has taken raw input (the shortcuts contract, "Start order").
            let running = running.clone();
            main.update_if(move |_, _| {
                running.with(Sorello::start_keyboard);
                false
            });
        }
        match first {
            FirstWindow::None => {}
            FirstWindow::Main => self.shared.open(Window::Main(None)),
            FirstWindow::Setup => self.shared.open(Window::Setup),
        }

        // Rune's default quit ends the process from inside the loop (`rune::fast_exit`) and never returns from it.
        // Everything below depends on returning: the tray's removal, `Sorello::quit` with its order and bounds,
        // and, in `run`, the instance's release and the exit code. An orderly exit hides and removes the windows,
        // the overlays and the tray icon, and then returns.
        rune::orderly_exit();
        let ran = extend(ui).try_run();
        tray.remove();
        let quit = match running.take() {
            Some(app) => app.quit(),
            // Only `run` takes the app, once.
            None => unreachable!("the app is taken only after the loop"),
        };
        ShellEnd {
            failure: ran.err().map(|_| ShellError::EventLoop),
            quit,
        }
    }

    /// The tray icon with `value`'s menu; its commands go to the app. Without one (the system has no tray, or
    /// refused it) the app runs on, reachable by launching it again.
    fn tray(&self, value: &TrayValue, running: &Running) -> Arc<RuneTray> {
        let (spec, tray) = RuneTray::spec(
            self.identity.app_user_model_id(),
            self.identity.display_name(),
            value,
            Arc::clone(&self.look),
        );
        let tray = Arc::new(tray);
        let made = {
            // The tray's callback holds the tray only weakly, so dropping the tray drops the callback too.
            let (running, weak) = (running.clone(), Arc::downgrade(&tray));
            // On the tray's own thread.
            Tray::new(spec, move |event| match menu::action(&event) {
                TrayAction::Command(command) => running.with(|app| app.tray(command)),
                TrayAction::Opening => {
                    if let Some(tray) = weak.upgrade() {
                        tray.refresh();
                    }
                }
                TrayAction::Ignore => {}
            })
        };
        tray.made(made.ok());
        tray
    }
}

/// Starts one thread per window's channel: the main window's and setup's actions go to the app, and the
/// pill's events to the app (Stop, Cancel) or to `overlays` (where the controls go, and hiding at rest). A thread
/// the system refuses leaves that channel unheard; the rest of the app runs on.
fn forward_all(
    running: &Running,
    main: mpsc::Receiver<MainAction>,
    setup: mpsc::Receiver<SetupAction>,
    pill: mpsc::Receiver<PillEvent>,
    mut overlays: impl FnMut(Vec<OverlayOp>) + Send + 'static,
) {
    let to_app = running.clone();
    let _ = forward("sorello-main-window", main, move |action| {
        to_app.with(|app| app.main(action));
    });
    let to_app = running.clone();
    let _ = forward("sorello-setup-window", setup, move |action| {
        to_app.with(|app| app.setup(action));
    });
    let to_app = running.clone();
    let _ = forward("sorello-pill", pill, move |event| match route(event) {
        PillRoute::App(event) => to_app.with(|app| app.pill(event)),
        PillRoute::Overlays(ops) => overlays(ops),
    });
}

/// Whether a later launch with `args` (after the program's name) brings the main window forward: a launch by the
/// user does, a launch at login does not (ruling W4).
pub(crate) fn later_launch_opens(args: &[OsString]) -> bool {
    launch_kind(std::iter::once(OsString::new()).chain(args.iter().cloned())) == LaunchKind::ByUser
}

/// The running app, shared by the threads that hand it what the windows and the tray report, until the shell takes
/// it back to quit it. Every use only queues to the app thread, so the lock is held for a moment.
#[derive(Clone)]
struct Running(Arc<Mutex<Option<Sorello>>>);

impl Running {
    fn new(app: Sorello) -> Running {
        Running(Arc::new(Mutex::new(Some(app))))
    }

    /// Runs `use_app` on the app, unless it has been taken to quit.
    fn with(&self, use_app: impl FnOnce(&Sorello)) {
        if let Some(app) = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            use_app(app);
        }
    }

    /// Takes the app: nothing reaches it through this any more.
    fn take(&self) -> Option<Sorello> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// The platform's look, which the app keeps and the shell reads.
struct SharedLook(Arc<dyn Look>);

impl Look for SharedLook {
    fn display(&self) -> Option<Display> {
        self.0.display()
    }

    fn appearance(&self) -> Appearance {
        self.0.appearance()
    }

    fn light_taskbar(&self) -> bool {
        self.0.light_taskbar()
    }
}

/// `AppSpec::init` for the main window. Rune requires one, and never calls it once `App::init` has given the state
/// (`App::try_into_parts`, `self.init` first); the shell always gives it, from the app thread's first value.
fn replaced_main() -> MainWindow {
    unreachable!("App::init gives the main window its state")
}

/// `AppSpec::init` for setup, as [`replaced_main`].
fn replaced_setup() -> SetupWindow {
    unreachable!("App::init gives setup its state")
}
