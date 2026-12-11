//! The Win32 half: the shortcut thread, its message-only window, the low-level keyboard hook and raw input. It
//! gathers what Windows reports, hands it to [`ShortcutCore`] and does what the core answers. Nothing here decides
//! anything the core could.
//!
//! The hook procedure has no context parameter, so the thread's state lives in a `thread_local!` on the shortcut
//! thread (ruling W19). Only the hook procedure and the window procedure, both called on that thread, touch it,
//! and each takes it with `try_borrow_mut`: if Windows ever re-entered one while the other held it, the event is
//! passed on untouched rather than panicking.

use std::cell::RefCell;
use std::ffi::c_void;
use std::num::NonZeroUsize;
use std::panic::AssertUnwindSafe;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use sorello_core::Diagnostics;
use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, WIN32_ERROR, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyNameTextW, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::Input::{
    RAWINPUTDEVICE, RIDEV_INPUTSINK, RIDEV_REMOVE, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    HC_ACTION, HHOOK, HWND_MESSAGE, KBDLLHOOKSTRUCT, KillTimer, MSG, PostMessageW, PostQuitMessage,
    RegisterClassExW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, UnregisterClassW,
    WH_KEYBOARD_LL, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_INPUT, WM_TIMER, WNDCLASSEXW,
};
use windows::core::{HRESULT, PCWSTR, w};

use crate::MENU_MASK_VK;
use crate::core::{
    RecordingDone, RecordingRequest, ShortcutCall, ShortcutCore, ShortcutDiagnostic, ShortcutPorts,
    VisibilityProbe,
};
use crate::keys::{RawKey, key_code};
use crate::unwind::contain;
use crate::validation::ValidBindings;
use sorello_core::bindings::KeyCode;

/// The shortcut thread's window class.
const CLASS_NAME: PCWSTR = w!("SorelloShortcuts");
/// Commands are waiting in the channel.
const WM_APP_COMMAND: u32 = WM_APP + 1;
/// Post the menu mask now that the hook callback has returned.
const WM_APP_MASK: u32 = WM_APP + 2;
/// A procedure on this thread panicked: reset the core as after a lost hook (ruling W21).
const WM_APP_FAULTED: u32 = WM_APP + 3;
/// The watchdog's check is due.
const TIMER_WATCHDOG: usize = 1;
/// Probe visibility.
const TIMER_POLL: usize = 2;
/// HID usage page Generic Desktop and its usage Keyboard: what `RAWINPUTDEVICE` names to receive keyboard input
/// (RAWINPUTDEVICE's remarks on learn.microsoft.com; `HID_USAGE_PAGE_GENERIC` and `HID_USAGE_GENERIC_KEYBOARD`
/// in hidusage.h).
const HID_USAGE_PAGE_GENERIC: u16 = 0x01;
const HID_USAGE_GENERIC_KEYBOARD: u16 = 0x06;
/// The virtual key of the L key (Virtual-Key Codes: `0x4C`).
const VK_L: u32 = 0x4C;

/// Everything the shortcut thread is given when it starts.
pub struct ShortcutSetup {
    /// The bindings in force at start.
    pub bindings: ValidBindings,
    /// The `dwExtraInfo` value on every event Sorello injects (ruling W17); events carrying it are passed on
    /// untouched, and the menu mask carries it. Never zero, the value most programs' injected events carry.
    pub injected_tag: NonZeroUsize,
    /// Where triggers, the status and diagnostics go.
    pub ports: ShortcutPorts,
    /// The input desktop and the elevation of the window in front, from `sorello-win-shell`.
    pub visibility: Box<dyn VisibilityProbe>,
}

/// Why the shortcut thread could not start. No shortcut works; the app shows shortcuts as unavailable.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StartError {
    /// The thread could not be spawned.
    Thread(std::io::ErrorKind),
    /// The message-only window could not be created; the `HRESULT` of the call that failed.
    Window {
        /// The failure's `HRESULT`.
        hresult: i32,
    },
    /// The thread ended before saying whether it started.
    ThreadExited,
}

/// The keyboard shortcuts, running on a thread of their own. Dropping it stops them: the hook is removed, a hold
/// ends as interrupted, a recording is answered `Cancelled`, and the thread is joined. Nothing arrives from it after
/// `drop` returns. Drop it on any thread but the shortcut thread itself (never from one of its callbacks).
///
/// One at a time per process: raw keyboard input is registered once per process.
pub struct Shortcuts {
    commands: mpsc::Sender<(Command, Instant)>,
    /// The shortcut thread's window, as a number: `HWND` is not `Send`.
    window: usize,
    thread: Option<JoinHandle<()>>,
    diagnostics: Diagnostics,
}

enum Command {
    SetBindings(ValidBindings),
    Record(RecordingRequest),
    CancelRecording,
    UiWatching(bool),
    Retry,
    SystemInterrupted,
    Stop,
}

impl Shortcuts {
    /// Starts the shortcut thread, its window, raw input and the hook, and returns once they exist. Fails only if
    /// the thread or its window cannot be created; a hook that cannot be installed is reported as the status
    /// `Unavailable` (and [`Shortcuts::retry`] tries again). The first status is reported before this returns.
    pub fn start(setup: ShortcutSetup) -> Result<Shortcuts, StartError> {
        let diagnostics = setup.ports.diagnostics.clone();
        let (commands, received) = mpsc::channel();
        let (ready, started) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("sorello-shortcuts".into())
            .spawn(move || run(setup, received, ready))
            .map_err(|error| StartError::Thread(error.kind()))?;
        match started.recv() {
            Ok(Ok(window)) => Ok(Shortcuts {
                commands,
                window,
                thread: Some(thread),
                diagnostics,
            }),
            Ok(Err(error)) => {
                // The thread has already cleaned up and is returning; its result says nothing more.
                let _ = thread.join();
                Err(error)
            }
            Err(_) => {
                let _ = thread.join();
                Err(StartError::ThreadExited)
            }
        }
    }

    /// Replaces the bindings. A hold whose binding changed ends as interrupted.
    pub fn set_bindings(&self, bindings: ValidBindings) {
        self.send(Command::SetBindings(bindings));
    }

    /// Records the next binding pressed. `done` is called exactly once, with the binding or `Cancelled`, normally
    /// on the shortcut thread; the caller marshals it to its own thread. `Cancelled` comes at once when shortcuts
    /// are not running, and a recording already waiting is answered `Cancelled` first. If the shortcut thread has
    /// ended, the command comes back from the channel and is dropped here, so `done` is told `Cancelled` on the
    /// calling thread before this returns.
    pub fn record_binding(&self, done: RecordingDone) {
        self.send(Command::Record(RecordingRequest::new(done)));
    }

    /// Stops a recording; its `done` is told `Cancelled`.
    pub fn cancel_recording(&self) {
        self.send(Command::CancelRecording);
    }

    /// Whether something on screen shows the status; while it does, visibility is probed every second.
    pub fn set_ui_watching(&self, watching: bool) {
        self.send(Command::UiWatching(watching));
    }

    /// Tries again to install a hook that could not be installed. Does nothing while one is installed.
    pub fn retry(&self) {
        self.send(Command::Retry);
    }

    /// The session was locked, disconnected, logged off or is about to sleep (`sorello-win-shell` observes these).
    /// Ends a hold as interrupted, cancels a recording and forgets which keys are down. Whoever observed the notice
    /// delivers `SystemInterrupted` to the session first; this does not.
    pub fn system_interrupted(&self) {
        self.send(Command::SystemInterrupted);
    }

    /// What `key` is called in the calling thread's keyboard layout, from `GetKeyNameTextW`; letters come back
    /// as capitals. `None` when Windows has no name for it. Call it on the UI thread, whose layout the user sees.
    pub fn key_name(key: KeyCode) -> Option<String> {
        let extended = if key.is_extended() { 1 << 24 } else { 0 };
        let make = i32::from(key.get() & 0xFF);
        let lparam = (make << 16) | extended;
        let mut buffer = [0u16; 64];
        // SAFETY: `buffer` is this frame's own array and the binding passes its length with it; Windows writes at
        // most that many UTF-16 units into it and returns how many it wrote.
        let length = unsafe { GetKeyNameTextW(lparam, &mut buffer) };
        let length = usize::try_from(length).ok().filter(|length| *length > 0)?;
        String::from_utf16(buffer.get(..length)?).ok()
    }

    /// The key that types L in the calling thread's keyboard layout, for [`crate::binding_problem`]'s Windows + L
    /// check. `None` when the layout has no such key.
    pub fn lock_key() -> Option<KeyCode> {
        // SAFETY: a lookup in the calling thread's keyboard layout; it takes and returns plain integers.
        let scan = unsafe { MapVirtualKeyW(VK_L, MAPVK_VK_TO_VSC_EX) };
        key_code(scan, false)
    }

    fn send(&self, command: Command) {
        // A command the ended thread can no longer take is dropped here; a `Record` among them answers `Cancelled`.
        if self.commands.send((command, Instant::now())).is_err() {
            return;
        }
        let window = HWND(self.window as *mut c_void);
        // SAFETY: posting takes no pointer. The window is the shortcut thread's and lives until that thread handles
        // `Stop`, which only `drop` sends; posting to a window that has gone fails harmlessly.
        let posted = unsafe { PostMessageW(Some(window), WM_APP_COMMAND, WPARAM(0), LPARAM(0)) };
        if let Err(error) = posted {
            self.diagnostics
                .record(call_failed(ShortcutCall::PostMessage, error.code()));
        }
    }
}

impl Drop for Shortcuts {
    fn drop(&mut self) {
        self.send(Command::Stop);
        if let Some(thread) = self.thread.take() {
            // A panic on the shortcut thread has already been reported by the panic hook; there is nothing to undo.
            let _ = thread.join();
        }
    }
}

/// The shortcut thread's state. It lives in `THREAD` from the end of start-up until `Stop`.
struct ShortcutThread {
    core: ShortcutCore,
    visibility: Box<dyn VisibilityProbe>,
    commands: mpsc::Receiver<(Command, Instant)>,
    window: HWND,
    instance: HINSTANCE,
    hook: Option<HHOOK>,
    raw_input: bool,
    /// The poll timer's period while it is armed.
    poll: Option<Duration>,
    tag: NonZeroUsize,
    diagnostics: Diagnostics,
}

thread_local! {
    static THREAD: RefCell<Option<ShortcutThread>> = const { RefCell::new(None) };
}

/// Runs `body` on the shortcut thread's state, unless it is absent (before start-up, after `Stop`) or already in
/// use further up this thread's stack.
fn with_thread<R>(body: impl FnOnce(&mut ShortcutThread) -> R) -> Option<R> {
    THREAD.with(|cell| {
        let mut state = cell.try_borrow_mut().ok()?;
        state.as_mut().map(body)
    })
}

fn take_thread() -> Option<ShortcutThread> {
    THREAD.with(|cell| cell.try_borrow_mut().ok()?.take())
}

/// The shortcut thread, from start to finish.
fn run(
    setup: ShortcutSetup,
    commands: mpsc::Receiver<(Command, Instant)>,
    ready: mpsc::SyncSender<Result<usize, StartError>>,
) {
    let diagnostics = setup.ports.diagnostics.clone();
    // SAFETY: GetCurrentThread returns a pseudo-handle for this thread that needs no closing, and
    // SetThreadPriority only reads it.
    if let Err(error) = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) } {
        diagnostics.record(call_failed(ShortcutCall::SetThreadPriority, error.code()));
    }
    let (window, instance) = match create_window(&diagnostics) {
        Ok(created) => created,
        Err(error) => {
            // `start` is waiting for this answer, so the send cannot fail.
            let _ = ready.send(Err(error));
            return;
        }
    };
    let raw_input = register_raw_input(window, &diagnostics);
    let mut state = ShortcutThread {
        core: ShortcutCore::new(setup.bindings, setup.injected_tag, setup.ports),
        visibility: setup.visibility,
        commands,
        window,
        instance,
        hook: None,
        raw_input,
        poll: None,
        tag: setup.injected_tag,
        diagnostics: diagnostics.clone(),
    };
    state.install_hook(Instant::now());
    state.rearm_poll();
    THREAD.with(|cell| *cell.borrow_mut() = Some(state));
    let _ = ready.send(Ok(window.0 as usize));

    pump(&diagnostics);

    // The loop ends after `Stop` has torn everything down, or when GetMessageW failed; then tear down here.
    if let Some(state) = take_thread() {
        state.tear_down(Instant::now());
    }
    unregister_class(instance, &diagnostics);
}

fn create_window(diagnostics: &Diagnostics) -> Result<(HWND, HINSTANCE), StartError> {
    // SAFETY: a null name asks for the executable's own module, whose handle stays valid for the life of the
    // process and is not released.
    let module =
        unsafe { GetModuleHandleW(PCWSTR::null()) }.map_err(|error| window_error(error.code()))?;
    let instance = HINSTANCE::from(module);
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        lpszClassName: CLASS_NAME,
        ..Default::default()
    };
    // SAFETY: `class` is fully initialised with its size; its name is a static string and its procedure a function
    // that lives as long as the program. Windows copies what it keeps.
    if unsafe { RegisterClassExW(&class) } == 0 {
        // SAFETY: reads this thread's last error, which RegisterClassExW just set.
        let error = unsafe { GetLastError() };
        // A class left registered by an earlier `Shortcuts` whose unregistration failed has the same procedure.
        if error != ERROR_CLASS_ALREADY_EXISTS {
            return Err(window_error(win32_hresult(error)));
        }
    }
    // SAFETY: the class was registered above for this module. HWND_MESSAGE makes a message-only window owned by
    // this thread, which destroys it in `tear_down` before the thread ends. No creation parameter is passed.
    let created = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS_NAME,
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance),
            None,
        )
    };
    match created {
        Ok(window) => Ok((window, instance)),
        Err(error) => {
            unregister_class(instance, diagnostics);
            Err(window_error(error.code()))
        }
    }
}

fn register_raw_input(window: HWND, diagnostics: &Diagnostics) -> bool {
    let device = RAWINPUTDEVICE {
        usUsagePage: HID_USAGE_PAGE_GENERIC,
        usUsage: HID_USAGE_GENERIC_KEYBOARD,
        // Delivered while Sorello is in the background, as it nearly always is.
        dwFlags: RIDEV_INPUTSINK,
        hwndTarget: window,
    };
    // SAFETY: one initialised RAWINPUTDEVICE and its size. Its target window belongs to this thread, and the
    // registration is removed in `tear_down` before the window is destroyed.
    match unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) } {
        Ok(()) => true,
        Err(error) => {
            diagnostics.record(ShortcutDiagnostic::RawInputUnavailable {
                hresult: error.code().0,
            });
            false
        }
    }
}

fn unregister_class(instance: HINSTANCE, diagnostics: &Diagnostics) {
    // SAFETY: the class name is a static string and `instance` the module it was registered for. Its only window
    // has been destroyed, or was never created.
    if let Err(error) = unsafe { UnregisterClassW(CLASS_NAME, Some(instance)) } {
        diagnostics.record(call_failed(ShortcutCall::UnregisterClass, error.code()));
    }
}

fn pump(diagnostics: &Diagnostics) {
    let mut message = MSG::default();
    loop {
        // SAFETY: `message` is this frame's own MSG; no window filter, so every message for this thread is read.
        let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
        match result.0 {
            0 => return,
            -1 => {
                let error = windows::core::Error::from_thread();
                diagnostics.record(call_failed(ShortcutCall::GetMessage, error.code()));
                return;
            }
            _ => {
                // SAFETY: `message` was just filled in by GetMessageW. There is no TranslateMessage: this thread
                // takes no text input.
                unsafe { DispatchMessageW(&message) };
            }
        }
    }
}

impl ShortcutThread {
    fn install_hook(&mut self, at: Instant) {
        // SAFETY: `hook_proc` has the HOOKPROC signature and lives as long as the program, in this executable's
        // module (`instance`). Thread 0 is the only form WH_KEYBOARD_LL takes. Windows calls the hook on this
        // thread, which pumps messages, and the hook is removed on this thread.
        let installed =
            unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), Some(self.instance), 0) };
        let result = match installed {
            Ok(hook) => {
                self.hook = Some(hook);
                Ok(())
            }
            Err(error) => Err(error.code().0),
        };
        self.core.hook_installed(result, at);
    }

    fn remove_hook(&mut self) {
        if let Some(hook) = self.hook.take() {
            // SAFETY: `hook` came from SetWindowsHookExW on this thread and is removed only once. Windows may already
            // have removed it without notice (that is why it is being replaced); the call then fails, which is
            // expected and leaves nothing to clean up, so its result is not reported.
            let _ = unsafe { UnhookWindowsHookEx(hook) };
        }
    }

    fn apply(&mut self, command: Command, at: Instant) {
        match command {
            Command::SetBindings(bindings) => self.core.set_bindings(bindings, at),
            Command::Record(request) => self.core.record_binding(request, at),
            Command::CancelRecording => self.core.cancel_recording(),
            Command::UiWatching(watching) => self.core.set_ui_watching(watching),
            Command::Retry => {
                if self.hook.is_none() {
                    self.install_hook(at);
                }
            }
            Command::SystemInterrupted => self.core.system_interrupted(at),
            // Handled by `drain_commands`, which must give up the state first.
            Command::Stop => {}
        }
    }

    fn on_raw_input(&mut self) {
        let now = Instant::now();
        if let Some(due) = self.core.on_raw_input(now) {
            self.set_timer(TIMER_WATCHDOG, due.saturating_duration_since(now));
        }
    }

    fn on_timer(&mut self, timer: usize) {
        let now = Instant::now();
        match timer {
            TIMER_WATCHDOG => {
                // Windows timers repeat; this one is wanted once.
                self.kill_timer(TIMER_WATCHDOG);
                let seen = self.visibility.probe();
                if self.core.on_watchdog(seen, now) {
                    self.remove_hook();
                    self.install_hook(now);
                }
            }
            TIMER_POLL => {
                let seen = self.visibility.probe();
                self.core.on_probe(seen, now);
            }
            _ => {}
        }
    }

    /// Arms, re-arms or disarms the poll timer to match the core's interval. A Windows timer repeats, so it is
    /// touched only when the interval changes: re-arming on every message would keep postponing it.
    fn rearm_poll(&mut self) {
        let wanted = self.core.poll_interval();
        if wanted == self.poll {
            return;
        }
        match wanted {
            Some(period) => {
                if self.set_timer(TIMER_POLL, period) {
                    self.poll = wanted;
                }
            }
            None => {
                self.kill_timer(TIMER_POLL);
                self.poll = None;
            }
        }
    }

    fn set_timer(&self, timer: usize, after: Duration) -> bool {
        // SAFETY: the window belongs to this thread. With no callback, WM_TIMER is posted to it; arming a timer
        // that is already armed replaces it.
        let armed = unsafe { SetTimer(Some(self.window), timer, timer_ms(after), None) };
        if armed == 0 {
            let error = windows::core::Error::from_thread();
            self.diagnostics
                .record(call_failed(ShortcutCall::SetTimer, error.code()));
        }
        armed != 0
    }

    fn kill_timer(&self, timer: usize) {
        // SAFETY: the window belongs to this thread and `timer` is one of its timer IDs.
        if let Err(error) = unsafe { KillTimer(Some(self.window), timer) } {
            self.diagnostics
                .record(call_failed(ShortcutCall::KillTimer, error.code()));
        }
    }

    fn post(&self, message: u32) {
        // SAFETY: posting takes no pointer; the window is this thread's own and exists while the state does.
        let posted = unsafe { PostMessageW(Some(self.window), message, WPARAM(0), LPARAM(0)) };
        if let Err(error) = posted {
            self.diagnostics
                .record(call_failed(ShortcutCall::PostMessage, error.code()));
        }
    }

    /// Stops everything, in the order that keeps anything from arriving after it: the hook, raw input, the core's
    /// own ending (a hold's release, a recording's answer), the window (and its timers), the message loop.
    fn tear_down(mut self, at: Instant) {
        self.remove_hook();
        if self.raw_input {
            let device = RAWINPUTDEVICE {
                usUsagePage: HID_USAGE_PAGE_GENERIC,
                usUsage: HID_USAGE_GENERIC_KEYBOARD,
                dwFlags: RIDEV_REMOVE,
                // RIDEV_REMOVE requires a null target.
                hwndTarget: HWND::default(),
            };
            let size = size_of::<RAWINPUTDEVICE>() as u32;
            // SAFETY: one initialised RAWINPUTDEVICE and its size.
            let removed = unsafe { RegisterRawInputDevices(&[device], size) };
            if let Err(error) = removed {
                self.diagnostics
                    .record(call_failed(ShortcutCall::RemoveRawInput, error.code()));
            }
        }
        self.core.shut_down(at);
        // SAFETY: the window belongs to this thread, which is the only one that may destroy it. Its procedure finds
        // no state from here on and passes everything to DefWindowProcW. Destroying it destroys its timers.
        if let Err(error) = unsafe { DestroyWindow(self.window) } {
            self.diagnostics
                .record(call_failed(ShortcutCall::DestroyWindow, error.code()));
        }
        // SAFETY: posts WM_QUIT to this thread's own queue.
        unsafe { PostQuitMessage(0) };
    }
}

/// The low-level keyboard hook. Windows calls it on the shortcut thread for every key event on this desktop, and
/// removes it without notice if it takes longer than 1 s. It only reads the event, asks the core and returns. No
/// panic leaves it (ruling W21): after one the key is passed on, never swallowed, so no key is held back from the app
/// in front, and the core is reset as after a lost hook, so a key-up it no longer knows the down of passes too.
unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: passes this call's own arguments on unchanged, as LowLevelKeyboardProc asks; the hook handle
    // argument is ignored.
    let pass_on = move || unsafe { CallNextHookEx(None, code, wparam, lparam) };
    contain(
        // A panic can leave the core part-way through a key (which keys it believes down, a hold, a recording);
        // `recover` has it reset before it is trusted again, as the lost-hook rule does.
        AssertUnwindSafe(|| {
            if code == HC_ACTION as i32 && lparam.0 != 0 {
                // SAFETY: for WH_KEYBOARD_LL with HC_ACTION, lParam points to a KBDLLHOOKSTRUCT that Windows keeps
                // valid for the duration of this call. It is copied out at once and not kept.
                let event = unsafe { *(lparam.0 as *const KBDLLHOOKSTRUCT) };
                if handle_key(&event) {
                    return LRESULT(1);
                }
            }
            pass_on()
        }),
        AssertUnwindSafe(|| {
            let answer = pass_on();
            faulted(ShortcutDiagnostic::HookProcedurePanicked, true);
            answer
        }),
        // Not swallowed: the next hooks miss this one event, the app in front still gets it.
        LRESULT(0),
    )
}

/// After a panic on the shortcut thread: records `what` and, when `reset`, has the window procedure reset the core
/// as after a lost hook (a hold ends as interrupted, a recording is cancelled, held keys are forgotten). With no
/// state (it was taken to stop) there is nothing to record into or reset.
fn faulted(what: ShortcutDiagnostic, reset: bool) {
    with_thread(|state| {
        state.diagnostics.record(what);
        if reset {
            state.post(WM_APP_FAULTED);
        }
    });
}

/// True: swallow the event.
fn handle_key(event: &KBDLLHOOKSTRUCT) -> bool {
    let at = Instant::now();
    with_thread(|state| {
        let scan = if event.scanCode == 0 {
            // SAFETY: a lookup in this thread's keyboard layout; it takes and returns plain integers.
            unsafe { MapVirtualKeyW(event.vkCode, MAPVK_VK_TO_VSC_EX) }
        } else {
            event.scanCode
        };
        let raw = RawKey {
            vk: event.vkCode,
            scan,
            flags: event.flags.0,
            time_ms: event.time,
            extra_info: event.dwExtraInfo,
        };
        let verdict = state.core.on_key(raw, at);
        if verdict.post_mask {
            // SendInput may not be called from inside the hook; the window procedure posts the mask.
            state.post(WM_APP_MASK);
        }
        state.rearm_poll();
        verdict.consume
    })
    .unwrap_or(false)
}

/// The message-only window's procedure, on the shortcut thread. No panic leaves it (ruling W21).
unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    contain(
        // A panic can leave the core part-way through a timer, a command or a raw-input note; `recover` has it reset.
        // One in the reset itself is only recorded, so a reset that keeps panicking cannot keep asking for itself.
        AssertUnwindSafe(|| handle_message(window, message, wparam, lparam)),
        AssertUnwindSafe(|| {
            if message == WM_APP_COMMAND && with_thread(|_| ()).is_none() {
                // The stop's teardown took the state and did not finish: end the loop, so the thread ends and the
                // owner's join returns, as after a stop.
                // SAFETY: posts WM_QUIT to this thread's own queue.
                unsafe { PostQuitMessage(0) };
            }
            faulted(
                ShortcutDiagnostic::WindowProcedurePanicked,
                message != WM_APP_FAULTED,
            );
            // SAFETY: passes this call's own arguments on unchanged; for WM_INPUT, DefWindowProcW frees the raw input.
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }),
        LRESULT(0),
    )
}

/// What the shortcut window does with each message.
fn handle_message(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_INPUT => {
            // Only the arrival is noted; the raw data, which names the key, is never read (ruling W18).
            with_thread(|state| {
                state.on_raw_input();
                state.rearm_poll();
            });
        }
        WM_TIMER => {
            with_thread(|state| {
                state.on_timer(wparam.0);
                state.rearm_poll();
            });
            return LRESULT(0);
        }
        WM_APP_COMMAND => {
            drain_commands();
            return LRESULT(0);
        }
        WM_APP_MASK => {
            post_menu_mask();
            return LRESULT(0);
        }
        WM_APP_FAULTED => {
            with_thread(|state| {
                state.core.system_interrupted(Instant::now());
                state.rearm_poll();
            });
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: passes this call's own arguments on unchanged. For WM_INPUT this is required: DefWindowProcW frees
    // the raw input data.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn drain_commands() {
    loop {
        let Some(Some((command, at))) = with_thread(|state| state.commands.try_recv().ok()) else {
            return;
        };
        if let Command::Stop = command {
            if let Some(state) = take_thread() {
                state.tear_down(at);
            }
            return;
        }
        with_thread(|state| {
            state.apply(command, at);
            state.rearm_poll();
        });
    }
}

/// Posts the mask key down and up, tagged as Sorello's, so the release of a Windows or Alt key opens nothing.
fn post_menu_mask() {
    let Some((tag, diagnostics)) = with_thread(|state| (state.tag, state.diagnostics.clone()))
    else {
        return;
    };
    let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(MENU_MASK_VK),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: tag.get(),
            },
        },
    };
    let inputs = [key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)];
    // SAFETY: two initialised keyboard INPUTs on this frame and the size of one; SendInput copies them. The hook
    // sees them on this thread later, tagged, and passes them on.
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        // SAFETY: reads this thread's last error, which SendInput just set.
        let error = unsafe { GetLastError() };
        diagnostics.record(ShortcutDiagnostic::MenuMaskBlocked { error: error.0 });
    }
}

/// A timer's period in whole milliseconds, rounded up so it never fires before `after`.
fn timer_ms(after: Duration) -> u32 {
    let millis = after.as_nanos().div_ceil(1_000_000);
    u32::try_from(millis).unwrap_or(u32::MAX)
}

fn win32_hresult(error: WIN32_ERROR) -> HRESULT {
    HRESULT::from_win32(error.0)
}

fn window_error(hresult: HRESULT) -> StartError {
    StartError::Window { hresult: hresult.0 }
}

fn call_failed(call: ShortcutCall, hresult: HRESULT) -> ShortcutDiagnostic {
    ShortcutDiagnostic::CallFailed {
        call,
        hresult: hresult.0,
    }
}
