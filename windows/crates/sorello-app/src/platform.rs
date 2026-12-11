//! The platform seam: everything Windows gives the app, as a few small traits. `src/windows/` assembles the real
//! ones from the four `sorello-win-*` adapters (compiled only for Windows); the `simulated` module fakes every one
//! on any system, so the whole app but the Win32 calls themselves runs and is tested on a Mac.
//!
//! The seam carries only what the composition itself uses. Joins between two adapters (the shell's integrity
//! reading and session facts feeding the shortcut hook's visibility probe and the inserter's system facts, the
//! injected-event tag) are the Windows assembly's business and never cross it.

use std::sync::Arc;
use std::time::Duration;

use sorello_core::bindings::KeyCode;
use sorello_core::{AudioCapture, InsertionTicket};
use sorello_design::pill::Display;
use sorello_model::{FreeSpace, MakeTransport};
use sorello_ui::pill::Appearance;
use sorello_win_capture::InputDevice;
use sorello_win_insertion::CopyDone;
use sorello_win_insertion::front_app::FrontApp;
use sorello_win_shell::{AudioOut, LoginItemChange, LoginItemState};
use sorello_win_shortcuts::{RecordingDone, ShortcutStatus, TriggerSink, ValidBindings};

/// Everything Windows gives, each part handed to the one owner that uses it.
pub struct Platform {
    /// The session's capture port: one capture at a time, 16 kHz mono.
    pub capture: Box<dyn AudioCapture>,
    /// The list of microphones, for Settings' picker.
    pub microphones: Box<dyn Microphones>,
    /// Pasting at the cursor. Shared: the session submits through it, and quitting waits for it to go idle.
    pub insertion: Arc<dyn Insertion>,
    /// The app in front, read when a dictation's stream opens (ruling S7).
    pub front_app: Box<dyn FrontApps>,
    /// The keyboard hook. Started only once the UI's event loop exists (the shortcuts contract, "Start order").
    pub keyboard: Arc<dyn Keyboard>,
    /// Lock, disconnect, log-off and sleep.
    pub system: Box<dyn SystemEvents>,
    /// Launch at login.
    pub login: Box<dyn LoginItem>,
    /// The model download's connection, one per run.
    pub transport: MakeTransport,
    /// Free bytes on the volume that holds a path.
    pub free_space: FreeSpace,
    /// Plays a Run Log recording.
    pub speaker: Arc<dyn AudioOut>,
    /// Windows' own settings pages.
    pub pages: Box<dyn SettingsPages>,
    /// The desktop's look: the monitor in front, the animation and contrast settings, the taskbar's theme.
    pub look: Box<dyn Look>,
    /// Copies the user asks for (ruling A6).
    pub clipboard: Box<dyn Clipboard>,
}

/// Watches the microphones.
pub trait Microphones: Send {
    /// Starts watching: `on_list` gets the whole list, in the picker's order, first now and again whenever it
    /// changes, on a thread of the platform's; it must return promptly. Watching ends when the platform is
    /// dropped. Returns false when the list cannot be watched, and then never calls `on_list`.
    fn watch(&mut self, on_list: Box<dyn FnMut(Vec<InputDevice>) + Send>) -> bool;
}

/// Runs insertion transactions on a thread of the platform's (ruling W12).
pub trait Insertion: Send + Sync {
    /// Queues one transaction and returns at once; the ticket hears the outcome.
    fn submit(&self, ticket: InsertionTicket);
    /// Waits until every transaction queued so far has finished, Enter and the clipboard's restore included, for
    /// at most `limit`. True when the line is idle.
    fn wait_idle(&self, limit: Duration) -> bool;
}

/// Puts text on the clipboard because the user asked for it (ruling A6): Copy Last Dictation and the Run Log's Copy.
pub trait Clipboard: Send {
    /// Puts `text` on the clipboard as an ordinary copy, plain text that clipboard history keeps. Queues and returns
    /// at once. A copy asked for while a paste is under way waits for that paste, its restore included, and never
    /// interleaves with it. `done` hears exactly once whether the text is on the clipboard, on a thread of the
    /// platform's or the caller's, and must not wait.
    fn copy(&self, text: String, done: CopyDone);
}

/// Names the app in front.
pub trait FrontApps: Send {
    /// The app in front now: `None` when there is none, it is Sorello, or it cannot be read. Returns without
    /// waiting on another thread.
    fn read(&self) -> Option<FrontApp>;
}

/// The keyboard hook (`sorello-win-shortcuts`). Every method queues and returns, on any thread.
pub trait Keyboard: Send + Sync {
    /// Starts the hook with `bindings`. `triggers` and `status` run on the hook's thread, under the limits of the
    /// shortcuts contract ("What the composition must do", item 4). `status` hears the first status before this
    /// returns. Returns false when the hook's thread could not start; then nothing is ever reported.
    fn start(
        &self,
        bindings: ValidBindings,
        triggers: Box<dyn TriggerSink>,
        status: Box<dyn FnMut(ShortcutStatus) + Send>,
    ) -> bool;
    /// Replaces the bindings.
    fn set_bindings(&self, bindings: ValidBindings);
    /// Reads the next binding from the hook; `done` is answered exactly once.
    fn record_binding(&self, done: RecordingDone);
    /// Ends a recording in progress, answering it `Cancelled`.
    fn cancel_recording(&self);
    /// Whether something on screen shows the shortcuts' status, so the hook checks visibility while idle.
    fn set_ui_watching(&self, watching: bool);
    /// Tries again to install a hook that could not be installed.
    fn retry(&self);
    /// The session went away (lock, disconnect, log-off, sleep): forget the keys held.
    fn system_interrupted(&self);
    /// The key that types L in the user's layout, for the Windows+L check. Call on the UI thread.
    fn lock_key(&self) -> Option<KeyCode>;
    /// A key's name in the user's layout. Call on the UI thread.
    fn key_name(&self, key: KeyCode) -> Option<String>;
    /// Removes the hook and ends its thread. Nothing is reported after it returns, and keys reach other apps as if
    /// Sorello were not running: none is taken, and Escape is not swallowed. Calling it again does nothing.
    fn stop(&self);
}

/// The system's interruptions of the user's session.
pub trait SystemEvents: Send {
    /// Starts watching: `interrupted` runs, on a thread of the platform's, each time the session is locked,
    /// disconnected or logged off, or the computer is about to sleep. It must return promptly. Returns false when
    /// nothing can be watched.
    fn watch(&mut self, interrupted: Box<dyn Fn() + Send + Sync>) -> bool;
}

/// Launch at login (`sorello-win-shell`, "Launch at login").
pub trait LoginItem: Send {
    /// What Windows has now.
    fn state(&self) -> LoginItemState;
    /// Turns it on or off, and says what Windows has afterwards.
    fn set(&self, on: bool) -> LoginItemChange;
}

/// Pages of Windows' Settings app the user is sent to.
pub trait SettingsPages: Send + Sync {
    /// Privacy & security → Microphone (ruling W1). False when it could not be opened.
    fn open_microphone_privacy(&self) -> bool;
    /// Apps → Startup (ruling U17). False when it could not be opened.
    fn open_startup_apps(&self) -> bool;
}

/// The desktop's look, read when asked (ruling A4). Nothing is cached: each call reads the system again, returns
/// without waiting on another thread, and may be made from any thread.
pub trait Look: Send + Sync {
    /// The monitor of the window in front, for a pill a new dictation shows (ruling U3): its work area in DIPs and
    /// its scale, in the coordinates `sorello-design` answers in (ruling U6). `None` when no window is in front or
    /// its monitor cannot be read.
    fn display(&self) -> Option<Display>;
    /// Whether Windows' animation effects are off and whether a contrast theme is on.
    fn appearance(&self) -> Appearance;
    /// Whether the taskbar uses the light theme, so the tray icon's dots are dark (ruling U19).
    fn light_taskbar(&self) -> bool;
}
