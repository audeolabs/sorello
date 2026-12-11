//! Every decision the shortcut thread makes, in one value. The Win32 shell calls it from the hook callback and the
//! window procedure and carries out what it answers; tests call it with invented events and their own instants.

use std::fmt;
use std::num::NonZeroUsize;
use std::time::{Duration, Instant};

use sorello_core::{DiagnosticEvent, Diagnostics, Trigger};

use crate::keys::{KeyNormalizer, RawKey, Reading};
use crate::matcher::{RecordingResult, ShortcutMatcher};
use crate::validation::ValidBindings;
use crate::watchdog::{HookHealth, HookWatchdog};

/// Where triggers go: the session. The composition implements it over `sorello-core`'s `SessionHandle`.
///
/// Both methods are called on the shortcut thread, `escape` from inside the keyboard hook, which Windows removes
/// if it takes longer than 1 s.
pub trait TriggerSink: Send {
    /// Queues `trigger`, which happened at `at`, for the session. Never waits (rulings S2 and W15).
    fn trigger(&self, trigger: Trigger, at: Instant);

    /// Queues `CancelPressed` and waits at most 50 ms for the session's answer: whether it discarded something.
    /// False when the wait runs out or the session has shut down; the trigger is still handled.
    fn escape(&self, at: Instant) -> bool;
}

/// Asks the system whether Sorello can see keyboard input now. `sorello-win-shell` answers it; the composition
/// adapts that answer to this trait.
///
/// Called on the shortcut thread, outside the hook callback, at most a few times a second. It must not wait on
/// another thread or pump messages.
pub trait VisibilityProbe: Send {
    /// What the system says now.
    fn probe(&self) -> Visibility;
}

/// What a visibility probe found.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Visibility {
    /// Whether input goes to the desktop the shortcut thread is on.
    pub input_desktop: InputDesktop,
    /// Whether the window in front belongs to a process at a higher integrity level than Sorello's.
    pub foreground: ForegroundElevation,
}

/// Where keyboard input goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InputDesktop {
    /// The desktop Sorello's hook is on.
    Ours,
    /// Another desktop, such as the secure desktop of a UAC prompt, the Ctrl+Alt+Delete screen or the lock screen,
    /// or one that could not be opened to tell.
    Elsewhere,
}

/// Whether the window in front runs elevated (ruling W16).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ForegroundElevation {
    /// Its process is at a higher integrity level than Sorello's: the hook does not see keys meant for it.
    Elevated,
    /// Same or lower, or there is no window in front.
    NotElevated,
    /// The level could not be read. Shortcuts count it as not elevated: a wrong guess must never end a dictation.
    Unknown,
}

/// Whether shortcuts work now, for whatever shows it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShortcutStatus {
    /// The hook is installed and Sorello can see input.
    Running,
    /// The hook could not be installed. No shortcut works until a retry succeeds.
    Unavailable,
    /// The hook is installed but cannot see input now.
    Paused(PauseReason),
}

/// Why shortcuts are paused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PauseReason {
    /// Input goes to another desktop.
    SecureDesktop,
    /// An elevated window is in front.
    ElevatedApp,
}

/// What the shortcut thread records. Names and Win32 result codes only: never a key code, which would say what
/// the user typed (ruling W18).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShortcutDiagnostic {
    /// `SetWindowsHookExW` failed with this `HRESULT`; shortcuts are unavailable.
    HookInstallFailed {
        /// The failure's `HRESULT`.
        hresult: i32,
    },
    /// Raw input arrived with no hook call near it, so the hook was presumed removed by Windows and reinstalled.
    HookLost,
    /// Raw keyboard input could not be registered, so a lost hook will go unnoticed.
    RawInputUnavailable {
        /// The failure's `HRESULT`.
        hresult: i32,
    },
    /// `SendInput` posted fewer than both events of the menu mask; `GetLastError` gave this.
    MenuMaskBlocked {
        /// The Win32 error code.
        error: u32,
    },
    /// The keyboard hook's procedure panicked (a bug, ruling W21). The key was passed on, never swallowed, and the
    /// core is reset as after a lost hook: a hold ends as interrupted, a recording is cancelled, held keys are
    /// forgotten.
    HookProcedurePanicked,
    /// The shortcut window's procedure panicked (a bug, ruling W21). The message was answered as Windows would answer
    /// one the procedure does not handle, and the core is reset as for [`ShortcutDiagnostic::HookProcedurePanicked`].
    WindowProcedurePanicked,
    /// Another Win32 call failed. What it was for is in [`ShortcutCall`].
    CallFailed {
        /// Which call.
        call: ShortcutCall,
        /// The failure's `HRESULT`.
        hresult: i32,
    },
}

impl DiagnosticEvent for ShortcutDiagnostic {}

/// The Win32 calls whose failure is only recorded, because nothing else can be done about it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShortcutCall {
    /// Raising the shortcut thread's priority.
    SetThreadPriority,
    /// Arming a timer.
    SetTimer,
    /// Disarming a timer.
    KillTimer,
    /// Waking the shortcut thread for a command.
    PostMessage,
    /// Waiting for the next message.
    GetMessage,
    /// Unregistering raw input at shutdown.
    RemoveRawInput,
    /// Destroying the message-only window at shutdown.
    DestroyWindow,
    /// Unregistering the window class at shutdown.
    UnregisterClass,
}

/// What the hook callback does with one call.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct KeyVerdict {
    /// Swallow the event: return nonzero without calling `CallNextHookEx`.
    pub consume: bool,
    /// Post [`crate::MENU_MASK_VK`] down and up once, after the callback has returned, so the release of a Windows
    /// or Alt key opens nothing.
    pub post_mask: bool,
}

/// The outward connections of the shortcut thread, handed over once.
pub struct ShortcutPorts {
    /// The session.
    pub triggers: Box<dyn TriggerSink>,
    /// Told the status whenever it changes, on the shortcut thread. Must not wait: post to the UI thread.
    pub status: Box<dyn FnMut(ShortcutStatus) + Send>,
    /// Where diagnostics go.
    pub diagnostics: Diagnostics,
}

/// Told how a recording ended. Called once, through a [`RecordingRequest`].
pub type RecordingDone = Box<dyn FnOnce(RecordingResult) + Send>;

/// A request to record a binding, answered exactly once: with the result, or with
/// [`RecordingResult::Cancelled`] when it is dropped unanswered, wherever that happens (a queue that is thrown away,
/// a core that is dropped). So no path can leave Settings waiting.
pub struct RecordingRequest(Option<RecordingDone>);

impl RecordingRequest {
    /// A request whose answer goes to `done`.
    pub fn new(done: RecordingDone) -> RecordingRequest {
        RecordingRequest(Some(done))
    }

    fn answer(mut self, result: RecordingResult) {
        if let Some(done) = self.0.take() {
            done(result);
        }
    }
}

impl Drop for RecordingRequest {
    fn drop(&mut self) {
        if let Some(done) = self.0.take() {
            done(RecordingResult::Cancelled);
        }
    }
}

impl fmt::Debug for RecordingRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecordingRequest")
    }
}

/// Every decision the shortcut thread makes: normalizing hook calls, matching bindings, recording, the lost-hook
/// watchdog, pausing, and when to probe.
pub struct ShortcutCore {
    tag: NonZeroUsize,
    normalizer: KeyNormalizer,
    matcher: ShortcutMatcher,
    watchdog: HookWatchdog,
    hook_installed: bool,
    pause: Option<PauseReason>,
    ui_watching: bool,
    recording: Option<RecordingRequest>,
    ports: ShortcutPorts,
    reported: Option<ShortcutStatus>,
}

impl fmt::Debug for ShortcutCore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShortcutCore")
            .field("hook_installed", &self.hook_installed)
            .field("pause", &self.pause)
            .field("recording", &self.recording.is_some())
            .finish_non_exhaustive()
    }
}

impl ShortcutCore {
    /// How often to probe while a hold is in progress.
    pub const HOLD_POLL: Duration = Duration::from_millis(250);
    /// How often to probe while keys are down, shortcuts are paused, a binding is being recorded, or something on
    /// screen shows the status.
    pub const IDLE_POLL: Duration = Duration::from_secs(1);
    /// How soon after a modifier-only hold starts another key turns it into a chord.
    pub const CHORD_WINDOW: Duration = ShortcutMatcher::CHORD_WINDOW;
    /// How close to a raw keyboard event a hook call must come for the hook to count as alive.
    pub const HOOK_SILENCE: Duration = HookWatchdog::SILENCE;

    /// A core with these bindings that ignores events carrying `injected_tag` (ruling W17). Its status is
    /// unavailable until [`ShortcutCore::hook_installed`] says otherwise; nothing is reported before that. The tag
    /// cannot be zero: most programs' injected events carry zero, and would then be taken for Sorello's own.
    pub fn new(
        bindings: ValidBindings,
        injected_tag: NonZeroUsize,
        ports: ShortcutPorts,
    ) -> ShortcutCore {
        ShortcutCore {
            tag: injected_tag,
            normalizer: KeyNormalizer::default(),
            matcher: ShortcutMatcher::new(bindings.get()),
            watchdog: HookWatchdog::default(),
            hook_installed: false,
            pause: None,
            ui_watching: false,
            recording: None,
            ports,
            reported: None,
        }
    }

    /// The result of installing the hook: `Ok`, or the failure's `HRESULT`. Reports the status.
    pub fn hook_installed(&mut self, result: Result<(), i32>, at: Instant) {
        self.hook_installed = result.is_ok();
        match result {
            Ok(()) => self.watchdog.reset(at),
            Err(hresult) => {
                self.ports
                    .diagnostics
                    .record(ShortcutDiagnostic::HookInstallFailed { hresult });
            }
        }
        self.report();
    }

    /// One hook call. Triggers are delivered before this returns; Escape waits for the session's answer.
    pub fn on_key(&mut self, raw: RawKey, at: Instant) -> KeyVerdict {
        self.watchdog.hook_called(at);
        let Reading::Event(event) = self.normalizer.read(&raw, self.tag.get()) else {
            return KeyVerdict::default();
        };
        let response = self.matcher.handle(event, at, self.ports.triggers.as_ref());
        if let Some(result) = response.recording {
            self.finish_recording(result);
        }
        KeyVerdict {
            consume: response.consume,
            post_mask: response.mask_menu,
        }
    }

    /// A raw keyboard event arrived. Returns when to call [`ShortcutCore::on_watchdog`], if a check is needed.
    pub fn on_raw_input(&mut self, at: Instant) -> Option<Instant> {
        if self.hook_installed {
            self.watchdog.raw_input(at)
        } else {
            None
        }
    }

    /// The watchdog's check is due; `seen` is a fresh probe. True: reinstall the hook now, then call
    /// [`ShortcutCore::hook_installed`]. The core has already ended a hold as interrupted, cancelled a recording and
    /// forgotten which keys are down.
    pub fn on_watchdog(&mut self, seen: Visibility, at: Instant) -> bool {
        if !self.hook_installed
            || self.watchdog.check() == HookHealth::Alive
            || pause_for(seen).is_some()
        {
            return false;
        }
        self.ports.diagnostics.record(ShortcutDiagnostic::HookLost);
        self.hook_installed = false;
        self.interrupt(at);
        true
    }

    /// A probe on the poll timer. Entering a pause ends a hold as interrupted, cancels a recording and forgets
    /// which keys are down; leaving one delivers nothing.
    pub fn on_probe(&mut self, seen: Visibility, at: Instant) {
        let pause = pause_for(seen);
        if pause.is_some() && self.pause.is_none() {
            self.interrupt(at);
        }
        self.pause = pause;
        self.report();
    }

    /// The system took the session away (locked, disconnected, logged off or about to sleep), so key-ups made
    /// meanwhile will never reach the hook. Ends a hold as interrupted, cancels a recording and forgets which keys
    /// are down. It does not deliver `SystemInterrupted`: whoever observed the notice does that, first.
    pub fn system_interrupted(&mut self, at: Instant) {
        self.interrupt(at);
    }

    /// Replaces the bindings. A hold whose binding changed ends as interrupted.
    pub fn set_bindings(&mut self, bindings: ValidBindings, at: Instant) {
        self.matcher
            .set_bindings(bindings.get(), at, self.ports.triggers.as_ref());
    }

    /// Records the next binding pressed and answers `request` with it. While recording, nothing triggers and the
    /// keys pressed are swallowed. When shortcuts are not running, `request` is answered `Cancelled` at once; a
    /// recording already waiting is answered `Cancelled` before this one starts. Every request is answered exactly
    /// once, the core dropped included.
    pub fn record_binding(&mut self, request: RecordingRequest, at: Instant) {
        if self.status() != ShortcutStatus::Running {
            request.answer(RecordingResult::Cancelled);
            return;
        }
        if let Some(previous) = self.recording.take() {
            previous.answer(RecordingResult::Cancelled);
        }
        self.matcher
            .start_recording(at, self.ports.triggers.as_ref());
        self.recording = Some(request);
    }

    /// Stops a recording; its `done` is told `Cancelled`. Keys consumed so far still have their releases consumed.
    pub fn cancel_recording(&mut self) {
        self.matcher.cancel_recording();
        self.finish_recording(RecordingResult::Cancelled);
    }

    /// Whether something on screen shows the status, which keeps the probe running.
    pub fn set_ui_watching(&mut self, watching: bool) {
        self.ui_watching = watching;
    }

    /// The shortcut thread is stopping: ends a hold as interrupted and cancels a recording.
    pub fn shut_down(&mut self, at: Instant) {
        self.interrupt(at);
    }

    /// How often the shell should probe: [`ShortcutCore::HOLD_POLL`] while a hold is in progress;
    /// [`ShortcutCore::IDLE_POLL`] while any key is believed down, shortcuts are paused, a binding is being recorded
    /// or the status is watched; `None` otherwise, so an idle thread runs no timer.
    pub fn poll_interval(&self) -> Option<Duration> {
        if self.matcher.is_holding() {
            Some(Self::HOLD_POLL)
        } else if self.normalizer.has_keys_down()
            || self.pause.is_some()
            || self.matcher.is_recording()
            || self.ui_watching
        {
            Some(Self::IDLE_POLL)
        } else {
            None
        }
    }

    /// Whether shortcuts work now.
    pub fn status(&self) -> ShortcutStatus {
        match (self.hook_installed, self.pause) {
            (false, _) => ShortcutStatus::Unavailable,
            (true, Some(reason)) => ShortcutStatus::Paused(reason),
            (true, None) => ShortcutStatus::Running,
        }
    }

    fn interrupt(&mut self, at: Instant) {
        self.normalizer.forget();
        self.matcher.interrupt(at, self.ports.triggers.as_ref());
        self.finish_recording(RecordingResult::Cancelled);
    }

    fn finish_recording(&mut self, result: RecordingResult) {
        if let Some(request) = self.recording.take() {
            request.answer(result);
        }
    }

    fn report(&mut self) {
        let status = self.status();
        if self.reported != Some(status) {
            self.reported = Some(status);
            (self.ports.status)(status);
        }
    }
}

fn pause_for(seen: Visibility) -> Option<PauseReason> {
    match seen {
        Visibility {
            input_desktop: InputDesktop::Elsewhere,
            ..
        } => Some(PauseReason::SecureDesktop),
        Visibility {
            foreground: ForegroundElevation::Elevated,
            ..
        } => Some(PauseReason::ElevatedApp),
        _ => None,
    }
}
