//! What the simulator watches: the surface the app thread draws through (seen on its way to the shell), and the
//! simulation's records (pastes, copies, an armed recording), which are handed to the control window.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rune::AppHandle;
use sorello_app::simulated::Simulation;
use sorello_app::{Surface, Window};
use sorello_ui::main_window::MainValue;
use sorello_ui::pill::PillValue;
use sorello_ui::setup::SetupValue;
use sorello_ui::tray::TrayValue;

use crate::panel::{Panel, Seen};

/// How often the watcher looks at the simulation.
const EVERY: Duration = Duration::from_millis(40);

/// The shell's surface, with the pill's value kept for the control window and each request said on standard error.
/// What it says is contentless: a kind, never a window's text.
pub struct Observed {
    shell: Box<dyn Surface>,
    pill: Arc<Mutex<PillValue>>,
}

impl Observed {
    /// `shell`, keeping the pill's value in `pill`.
    pub fn new(shell: Box<dyn Surface>, pill: Arc<Mutex<PillValue>>) -> Observed {
        Observed { shell, pill }
    }
}

/// The pill's value by kind.
pub fn pill_kind(value: &PillValue) -> &'static str {
    match value {
        PillValue::Hidden => "hidden",
        PillValue::Listening(listening) if listening.toggle => {
            "listening (toggle: Stop and Cancel)"
        }
        PillValue::Listening(_) => "listening (hold)",
        PillValue::Waiting(_) => "waiting",
        PillValue::Notice(_) => "notice",
    }
}

impl Surface for Observed {
    fn pill(&mut self, value: PillValue) {
        let mut kept = self.pill.lock().unwrap_or_else(PoisonError::into_inner);
        if pill_kind(&kept) != pill_kind(&value) {
            eprintln!("sim: pill: {}", pill_kind(&value));
        }
        *kept = value.clone();
        drop(kept);
        self.shell.pill(value);
    }

    fn main(&mut self, value: MainValue) {
        self.shell.main(value);
    }

    fn setup(&mut self, value: SetupValue) {
        self.shell.setup(value);
    }

    fn tray(&mut self, value: TrayValue) {
        self.shell.tray(value);
    }

    fn open(&mut self, window: Window) {
        eprintln!("sim: the app asks to open {window:?}");
        self.shell.open(window);
    }

    fn close_setup(&mut self) {
        eprintln!("sim: the app asks to close setup");
        self.shell.close_setup();
    }

    fn quit(&mut self) {
        eprintln!("sim: the app asks the UI to quit");
        self.shell.quit();
    }
}

/// Hands the control window what the simulation records, until dropped.
pub struct Watcher {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Watcher {
    /// Watches `simulation` and the pill's value, and updates the window behind `panel` when they change. `None`
    /// when the system refuses the thread; the window then shows nothing of what happened.
    pub fn start(
        simulation: Simulation,
        pill: Arc<Mutex<PillValue>>,
        panel: AppHandle<Panel>,
    ) -> Option<Watcher> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("sim-watcher".into())
            .spawn(move || {
                let mut pasted = 0;
                let mut seen = Seen::default();
                while !stopping.load(Ordering::Acquire) {
                    for one in simulation.pasted().into_iter().skip(pasted) {
                        pasted += 1;
                        panel.update(move |p, _| p.receive(&one));
                    }
                    let now = Seen {
                        pill: pill_kind(&pill.lock().unwrap_or_else(PoisonError::into_inner)),
                        recording: simulation.recording(),
                        copied: simulation.copied(),
                        last_paste: String::new(),
                        played: simulation.wait_heard(Duration::ZERO),
                    };
                    if now != seen {
                        if now.recording != seen.recording {
                            eprintln!("sim: shortcut recording armed: {}", now.recording);
                        }
                        if now.played != seen.played {
                            eprintln!(
                                "sim: microphone has played everything it was given: {}",
                                now.played
                            );
                        }
                        if now.copied.len() != seen.copied.len() {
                            eprintln!("sim: copied for the user: {} texts", now.copied.len());
                        }
                        seen = now.clone();
                        panel.update(move |p, _| p.report(now));
                    }
                    thread::sleep(EVERY);
                }
            })
            .ok()?;
        Some(Watcher {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
