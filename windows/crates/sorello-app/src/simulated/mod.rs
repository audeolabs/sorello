//! The simulated platform: everything Windows gives, faked on any system, for this crate's tests and the developer
//! executables that run the app on a Mac. Compiled only with the `simulated` feature, which the `sorello`
//! executable never enables.
//!
//! [`simulated`] returns a [`Platform`] for the composition and a [`Simulation`] to drive it: a microphone that
//! plays given samples in device-sized pieces, an inserter that composes with a given cursor context and records
//! what it would have pasted, a keyboard whose presses go to the session as the hook's would, and the rest.
//! Nothing here records content anywhere but in memory, for the test or the developer to read.
//! [`start_with_recogniser`] starts the app with a recogniser a test has wrapped.

mod clipboard;
mod insertion;
mod keyboard;
mod look;
mod microphone;
mod system;
mod transport;

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use sorello_core::{Composed, Destination, InsertionContext, InsertionOutcome};
use sorello_engine::{Model, Recognise};
use sorello_model::Transport;
use sorello_win_insertion::front_app::FrontApp;
use sorello_win_shell::LoginItemState;

use crate::platform::Platform;
use crate::{Config, Sorello, StartError, Surface};
use clipboard::{ClipboardState, SimulatedClipboard};
use insertion::{InserterState, SimulatedFront, SimulatedInserter};
use keyboard::{KeyboardState, SimulatedKeyboard};
pub use look::SIMULATED_DISPLAY;
use look::{LookState, SimulatedLook};
use microphone::{MicrophoneState, SimulatedDevices, SimulatedMicrophone};
use system::{SimulatedLogin, SimulatedPages, SimulatedSpeaker, SimulatedSystem};
pub use transport::FaultyMirror;
use transport::Mirror;

/// Samples a simulated device hands over at a time: 10 ms at 16 kHz, a shared-mode WASAPI period.
pub const DEVICE_PIECE: usize = 160;

/// How the simulated microphone delivers what it plays.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pace {
    /// Every piece at once when the capture starts, then nothing until it stops: for tests.
    Immediate,
    /// One piece every 10 ms, then silence until the capture stops: as a person holding a key hears it.
    RealTime,
}

/// What the simulated microphone does when a capture starts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MicrophoneAccess {
    /// It opens.
    Allowed,
    /// Windows' privacy setting refuses it (`AccessDenied`).
    Denied,
    /// There is no microphone (`DeviceUnavailable`).
    Absent,
}

/// What the simulated window in front is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Target {
    /// The app, or `None` for none.
    pub app: Option<FrontApp>,
    /// The text around its cursor.
    pub context: InsertionContext,
    /// Whether it runs as administrator: the text is then left on the clipboard (ruling W9).
    pub elevated: bool,
}

/// One transaction the simulated inserter carried out.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Pasted {
    /// Where it found the text was going.
    pub destination: Destination,
    /// What the ticket composed.
    pub composed: Composed,
    /// What it told the ticket.
    pub outcome: InsertionOutcome,
}

/// What the composition asked to be told when the session is interrupted, once it watches.
type Watcher = Arc<Mutex<Option<Box<dyn Fn() + Send + Sync>>>>;

/// Drives a simulated platform.
#[derive(Clone)]
pub struct Simulation {
    microphone: Arc<Shared<MicrophoneState>>,
    inserter: Arc<Shared<InserterState>>,
    target: Arc<Mutex<Target>>,
    keyboard: Arc<Shared<KeyboardState>>,
    system: Watcher,
    look: Arc<Mutex<LookState>>,
    clipboard: Arc<Shared<ClipboardState>>,
}

/// A platform faked whole, and the simulation that drives it. `models` is a directory holding the pinned model's
/// files at the pin's paths (`SORELLO_MODEL_DIR`), which the simulated download serves; `None` serves nothing, so
/// a download fails as `Connection`.
pub fn simulated(models: Option<PathBuf>) -> (Platform, Simulation) {
    let simulation = Simulation {
        microphone: Arc::new(Shared::new(MicrophoneState::new())),
        inserter: Arc::new(Shared::new(InserterState::new())),
        target: Arc::new(Mutex::new(Target {
            app: None,
            context: InsertionContext::default(),
            elevated: false,
        })),
        keyboard: Arc::new(Shared::new(KeyboardState::new())),
        system: Arc::new(Mutex::new(None)),
        look: Arc::new(Mutex::new(LookState::default())),
        clipboard: Arc::new(Shared::new(ClipboardState::default())),
    };
    let inserter = Arc::new(SimulatedInserter::start(&simulation));
    let platform = Platform {
        capture: Box::new(SimulatedMicrophone(Arc::clone(&simulation.microphone))),
        microphones: Box::new(SimulatedDevices),
        insertion: Arc::clone(&inserter) as Arc<dyn crate::platform::Insertion>,
        front_app: Box::new(SimulatedFront(Arc::clone(&simulation.target))),
        keyboard: Arc::new(SimulatedKeyboard(Arc::clone(&simulation.keyboard))),
        system: Box::new(SimulatedSystem(Arc::clone(&simulation.system))),
        login: Box::new(SimulatedLogin(Mutex::new(LoginItemState::Off))),
        transport: Box::new(move || {
            Ok(Box::new(Mirror {
                directory: models.clone(),
                aborted: Arc::new(AtomicBool::new(false)),
            }) as Box<dyn Transport>)
        }),
        free_space: Box::new(|_| None),
        speaker: Arc::new(SimulatedSpeaker),
        pages: Box::new(SimulatedPages),
        look: Box::new(SimulatedLook(Arc::clone(&simulation.look))),
        clipboard: Box::new(SimulatedClipboard(inserter)),
    };
    (platform, simulation)
}

/// [`Sorello::start`], with the recogniser the engine runs made from each loaded model by `recogniser` instead of
/// the model itself. The pinned model does not panic on demand, so a test wraps it to make a recogniser panic
/// (rulings E21, E27) and watches the app tell the user and recover. Everything else is as `start`.
pub fn start_with_recogniser(
    config: Config,
    platform: Platform,
    surface: Box<dyn Surface>,
    recogniser: impl Fn(Model) -> Box<dyn Recognise> + Send + 'static,
) -> Result<Sorello, StartError> {
    Sorello::start_with(config, platform, surface, Box::new(recogniser))
}

/// A value and a condition to wait on.
struct Shared<T> {
    value: Mutex<T>,
    changed: Condvar,
}

impl<T> Shared<T> {
    fn new(value: T) -> Self {
        Self {
            value: Mutex::new(value),
            changed: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, T> {
        self.value.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut T)) {
        change(&mut self.lock());
        self.changed.notify_all();
    }

    fn wait(&self, limit: Duration, done: impl Fn(&T) -> bool) -> bool {
        let guard = self.lock();
        let (guard, _) = self
            .changed
            .wait_timeout_while(guard, limit, |value| !done(value))
            .unwrap_or_else(PoisonError::into_inner);
        done(&guard)
    }
}
