//! The real platform, assembled from the four `sorello-win-*` adapters. Compiled only for Windows, and proved here
//! only as far as it compiles: what it does is checked on Windows (`VERIFICATION.md`).
//!
//! This is where adapters meet each other, never in the adapters (ARCHITECTURE.md, section 2, "The layering"): the
//! shell's session facts and integrity readings feed the shortcut hook's visibility probe and the inserter's system
//! facts, and the one injected-event tag (ruling W17) goes to both.

use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use sorello_core::bindings::KeyCode;
use sorello_core::{Diagnostics, InsertionTicket};
use sorello_model::Transport;
use sorello_win_capture::{DeviceWatcher, InputDevice, open_microphone_privacy_settings};
use sorello_win_insertion::front_app::FrontApp;
use sorello_win_insertion::gate::{self, WindowId};
use sorello_win_insertion::{ForegroundApp, Inserter, SystemFacts};
use sorello_win_shell::{
    Elevation, INJECTED_TAG, Identity, InputDesktop, IntegrityReader, LaunchAtLogin,
    LoginItemChange, LoginItemState, SessionPresence, SystemWatch, WaveOut, WinHttpTransport,
    current_input_desktop, free_space,
};
use sorello_win_shortcuts::{
    ForegroundElevation, RecordingDone, ShortcutPorts, ShortcutSetup, ShortcutStatus, Shortcuts,
    TriggerSink, ValidBindings, Visibility, VisibilityProbe,
};

mod clipboard;
mod diagnostics;
mod look;
mod run;

pub use run::run;

use crate::diagnostics::AppDiagnostic;
use crate::platform::{
    FrontApps, Insertion, Keyboard, LoginItem, Microphones, Platform, SettingsPages, SystemEvents,
};

/// The tag on every event Sorello injects, as the shortcut hook takes it. Never zero.
const INJECTED: NonZeroUsize = match NonZeroUsize::new(INJECTED_TAG) {
    Some(tag) => tag,
    None => panic!("the injected-event tag is zero"),
};

/// Why the platform could not be assembled. Nothing is left running when it is returned.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlatformError {
    /// The system watch could not start (`sorello-win-shell`).
    SystemWatch,
    /// The inserter could not start (`sorello-win-insertion`).
    Inserter,
}

/// The real platform for `identity`. Starts the system watch and the inserter now; the device watch, the hook and
/// everything else start when the composition asks.
pub fn platform(
    identity: &'static Identity,
    diagnostics: &Diagnostics,
) -> Result<Platform, PlatformError> {
    let interrupted: Arc<OnceLock<Box<dyn Fn() + Send + Sync>>> = Arc::new(OnceLock::new());
    let watch = {
        let interrupted = Arc::clone(&interrupted);
        SystemWatch::start(identity, diagnostics.clone(), move |_| {
            if let Some(interrupted) = interrupted.get() {
                interrupted();
            }
        })
        .map_err(|_| PlatformError::SystemWatch)?
    };
    let watch = Arc::new(watch);
    let integrity = Arc::new(IntegrityReader::new(diagnostics));
    let inserter = Inserter::windows(
        Box::new(ShellFacts {
            watch: Arc::clone(&watch),
            integrity: Arc::clone(&integrity),
        }),
        INJECTED_TAG,
        diagnostics.clone(),
    )
    .map_err(|_| PlatformError::Inserter)?;
    let inserter = Arc::new(inserter);
    Ok(Platform {
        capture: Box::new(sorello_win_capture::wasapi_capturer(diagnostics.clone())),
        microphones: Box::new(WindowsMicrophones {
            watcher: None,
            diagnostics: diagnostics.clone(),
        }),
        insertion: Arc::new(WindowsInserter(Arc::clone(&inserter))),
        front_app: Box::new(WindowsFront(ForegroundApp::new())),
        keyboard: Arc::new(WindowsKeyboard {
            hook: Mutex::new(None),
            integrity,
            diagnostics: diagnostics.clone(),
        }),
        system: Box::new(WindowsSystem {
            _watch: watch,
            interrupted,
        }),
        login: Box::new(WindowsLogin(LaunchAtLogin::new(identity))),
        transport: {
            let diagnostics = diagnostics.clone();
            Box::new(move || {
                WinHttpTransport::new(diagnostics.clone())
                    .map(|transport| Box::new(transport) as Box<dyn Transport>)
            })
        },
        free_space: Box::new(free_space),
        speaker: Arc::new(WaveOut::new(diagnostics.clone())),
        pages: Box::new(WindowsPages),
        look: Box::new(look::WindowsLook),
        clipboard: Box::new(clipboard::WindowsClipboard(inserter)),
    })
}

/// The shell's facts as the inserter asks for them.
struct ShellFacts {
    watch: Arc<SystemWatch>,
    integrity: Arc<IntegrityReader>,
}

impl SystemFacts for ShellFacts {
    fn session_available(&self) -> bool {
        let facts = self.watch.facts();
        facts.presence == SessionPresence::Unlocked
            && facts.input_desktop == InputDesktop::Ours
            && !facts.suspending
    }

    fn window_elevation(&self, window: WindowId) -> gate::Elevation {
        match self.integrity.window(window.0) {
            Elevation::Elevated => gate::Elevation::Elevated,
            Elevation::NotElevated => gate::Elevation::NotElevated,
            Elevation::Unknown => gate::Elevation::Unknown,
        }
    }
}

/// The shell's facts as the shortcut hook asks for them.
struct ShellProbe(Arc<IntegrityReader>);

impl VisibilityProbe for ShellProbe {
    fn probe(&self) -> Visibility {
        Visibility {
            input_desktop: match current_input_desktop() {
                InputDesktop::Ours => sorello_win_shortcuts::InputDesktop::Ours,
                InputDesktop::Other | InputDesktop::Inaccessible => {
                    sorello_win_shortcuts::InputDesktop::Elsewhere
                }
            },
            foreground: match self.0.foreground() {
                None | Some(Elevation::NotElevated) => ForegroundElevation::NotElevated,
                Some(Elevation::Elevated) => ForegroundElevation::Elevated,
                Some(Elevation::Unknown) => ForegroundElevation::Unknown,
            },
        }
    }
}

struct WindowsMicrophones {
    watcher: Option<DeviceWatcher>,
    diagnostics: Diagnostics,
}

impl Microphones for WindowsMicrophones {
    fn watch(&mut self, on_list: Box<dyn FnMut(Vec<InputDevice>) + Send>) -> bool {
        match DeviceWatcher::start(on_list, self.diagnostics.clone()) {
            Ok(watcher) => {
                self.watcher = Some(watcher);
                true
            }
            Err(_) => false,
        }
    }
}

struct WindowsInserter(Arc<Inserter<InsertionTicket>>);

impl Insertion for WindowsInserter {
    fn submit(&self, ticket: InsertionTicket) {
        self.0.submit(ticket);
    }

    fn wait_idle(&self, limit: Duration) -> bool {
        self.0.wait_idle(limit)
    }
}

struct WindowsFront(ForegroundApp);

impl FrontApps for WindowsFront {
    fn read(&self) -> Option<FrontApp> {
        self.0.read()
    }
}

/// The hook, once started. Held under a lock only to start and stop it; its commands only queue.
struct WindowsKeyboard {
    hook: Mutex<Option<Shortcuts>>,
    integrity: Arc<IntegrityReader>,
    diagnostics: Diagnostics,
}

impl WindowsKeyboard {
    fn with(&self, command: impl FnOnce(&Shortcuts)) {
        if let Some(hook) = self
            .hook
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            command(hook);
        }
    }
}

impl Keyboard for WindowsKeyboard {
    fn start(
        &self,
        bindings: ValidBindings,
        triggers: Box<dyn TriggerSink>,
        status: Box<dyn FnMut(ShortcutStatus) + Send>,
    ) -> bool {
        let started = Shortcuts::start(ShortcutSetup {
            bindings,
            injected_tag: INJECTED,
            ports: ShortcutPorts {
                triggers,
                status,
                diagnostics: self.diagnostics.clone(),
            },
            visibility: Box::new(ShellProbe(Arc::clone(&self.integrity))),
        });
        match started {
            Ok(hook) => {
                *self.hook.lock().unwrap_or_else(PoisonError::into_inner) = Some(hook);
                true
            }
            Err(_) => {
                self.diagnostics.record(AppDiagnostic::KeyboardNotStarted);
                false
            }
        }
    }

    fn set_bindings(&self, bindings: ValidBindings) {
        self.with(|hook| hook.set_bindings(bindings));
    }

    fn record_binding(&self, done: RecordingDone) {
        let mut done = Some(done);
        self.with(|hook| {
            if let Some(done) = done.take() {
                hook.record_binding(done);
            }
        });
        // Not running: answered at once, as the contract says.
        if let Some(done) = done {
            done(sorello_win_shortcuts::RecordingResult::Cancelled);
        }
    }

    fn cancel_recording(&self) {
        self.with(Shortcuts::cancel_recording);
    }

    fn set_ui_watching(&self, watching: bool) {
        self.with(|hook| hook.set_ui_watching(watching));
    }

    fn retry(&self) {
        self.with(Shortcuts::retry);
    }

    fn system_interrupted(&self) {
        self.with(Shortcuts::system_interrupted);
    }

    fn lock_key(&self) -> Option<KeyCode> {
        Shortcuts::lock_key()
    }

    fn key_name(&self, key: KeyCode) -> Option<String> {
        Shortcuts::key_name(key)
    }

    fn stop(&self) {
        let hook = self
            .hook
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        drop(hook);
    }
}

/// The system watch started with the platform (the inserter reads its facts); interruptions reach the composition
/// once it watches.
struct WindowsSystem {
    _watch: Arc<SystemWatch>,
    interrupted: Arc<OnceLock<Box<dyn Fn() + Send + Sync>>>,
}

impl SystemEvents for WindowsSystem {
    fn watch(&mut self, interrupted: Box<dyn Fn() + Send + Sync>) -> bool {
        self.interrupted.set(interrupted).is_ok()
    }
}

struct WindowsLogin(LaunchAtLogin);

impl LoginItem for WindowsLogin {
    fn state(&self) -> LoginItemState {
        self.0.state()
    }

    fn set(&self, on: bool) -> LoginItemChange {
        self.0.set(on)
    }
}

struct WindowsPages;

impl SettingsPages for WindowsPages {
    fn open_microphone_privacy(&self) -> bool {
        open_microphone_privacy_settings().is_ok()
    }

    fn open_startup_apps(&self) -> bool {
        LaunchAtLogin::open_startup_apps()
    }
}
