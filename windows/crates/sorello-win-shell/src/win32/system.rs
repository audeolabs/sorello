//! The session's notifications, registered once for the whole app, and the session's state read when asked.
//!
//! One thread owns a hidden top-level window (not a message-only window, which gets no broadcasts; `WM_POWERBROADCAST`
//! is also broadcast to top-level windows). The window registers for session changes
//! (`WTSRegisterSessionNotification`) and for suspend and resume (`RegisterSuspendResumeNotification`).

use std::ffi::c_void;
use std::io;
use std::mem::size_of;
use std::panic::AssertUnwindSafe;
use std::ptr::addr_of;
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use sorello_core::Diagnostics;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    RegisterSuspendResumeNotification, UnregisterSuspendResumeNotification,
};
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSFreeMemory,
    WTSINFOEXW, WTSQuerySessionInformationW, WTSRegisterSessionNotification, WTSSessionInfoEx,
    WTSUnRegisterSessionNotification,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, GetThreadDesktop,
    GetUserObjectInformationW, OpenInputDesktop, UOI_NAME,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GWLP_USERDATA, GetMessageW, GetWindowLongPtrW, KillTimer, MSG, PostMessageW, RegisterClassExW,
    SetTimer, SetWindowLongPtrW, UnregisterClassW, WM_APP, WM_POWERBROADCAST, WM_TIMER,
    WM_WTSSESSION_CHANGE, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{PCWSTR, PWSTR};

use super::{wide, win32_code};
use crate::unwind::contain;
use crate::{
    Identity, InputDesktop, Interruption, PowerChange, SessionChange, SessionFacts,
    SessionPresence, ShellDiagnostic, SystemNotice, SystemTracker, input_desktop, session_presence,
};

/// Posted to the window to end the thread.
const WM_STOP: u32 = WM_APP + 1;
/// The timer that retries session registration.
const RETRY_TIMER: usize = 1;
/// How often session registration is retried, in milliseconds.
const RETRY_MS: u32 = 1000;
/// `RPC_S_INVALID_BINDING`, from `winerror.h`: Remote Desktop Services has not started yet.
const RPC_S_INVALID_BINDING: u32 = 1702;
/// The longest desktop name read, in bytes. Desktop names are short; this only bounds a bad answer.
const NAME_LIMIT: u32 = 1024;

/// Why the watch could not start. Carries no name or path.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SystemWatchError {
    /// The thread could not be started.
    Thread(io::ErrorKind),
    /// The window class could not be registered, with this Win32 error.
    Class(u32),
    /// The window could not be created, with this Win32 error.
    Window(u32),
}

/// What the window procedure reaches through `GWLP_USERDATA`.
struct Shared {
    diagnostics: Diagnostics,
    tracker: Mutex<SystemTracker>,
    on_interruption: Box<dyn Fn(Interruption) + Send + Sync>,
}

impl Shared {
    fn notice(&self, notice: SystemNotice) {
        let interruption = self
            .tracker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .notice(notice);
        if let Some(interruption) = interruption {
            (self.on_interruption)(interruption);
        }
    }
}

/// The app's one watch on the session: interruptions as they happen, and [`SessionFacts`] when asked. Dropping it
/// unregisters everything and ends its thread.
pub struct SystemWatch {
    shared: Arc<Shared>,
    /// The window, as an integer: an `HWND` is not `Send`, and it is used only to post to the window.
    window: isize,
    thread: Option<JoinHandle<()>>,
}

impl SystemWatch {
    /// Starts the watch's thread and window. `on_interruption` is called on that thread, at once, for each
    /// [`Interruption`]; it must return promptly (Windows allows about two seconds for a suspend) and must not panic.
    /// Registration problems are recorded in `diagnostics`, not returned: without them the watch still answers
    /// [`SystemWatch::facts`]. One watch per process: a second cannot register the window class.
    pub fn start(
        identity: &'static Identity,
        diagnostics: Diagnostics,
        on_interruption: impl Fn(Interruption) + Send + Sync + 'static,
    ) -> Result<SystemWatch, SystemWatchError> {
        let shared = Arc::new(Shared {
            diagnostics: diagnostics.clone(),
            tracker: Mutex::new(SystemTracker::new()),
            on_interruption: Box::new(on_interruption),
        });
        let class = wide(&format!("{}.system", identity.machine_name()));
        let (started, result) = sync_channel(1);
        let thread_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("sorello-system".into())
            .spawn(move || {
                run(class, thread_shared, diagnostics, |result| {
                    // The caller waits for this; if it is gone there is no one to tell.
                    let _ = started.send(result);
                })
            })
            .map_err(|error| SystemWatchError::Thread(error.kind()))?;
        match result.recv() {
            Ok(Ok(window)) => Ok(SystemWatch {
                shared,
                window,
                thread: Some(thread),
            }),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            Err(_) => {
                let _ = thread.join();
                Err(SystemWatchError::Thread(io::ErrorKind::Other))
            }
        }
    }

    /// The session now: its presence and the input desktop read at this moment, and whether a suspend was heard
    /// without a resume. May be called from any thread.
    pub fn facts(&self) -> SessionFacts {
        SessionFacts {
            presence: presence_now(),
            input_desktop: current_input_desktop(),
            suspending: self
                .shared
                .tracker
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .suspending(),
        }
    }
}

impl Drop for SystemWatch {
    /// Unregisters both notifications, destroys the window and ends the thread. No interruption is delivered after
    /// this returns. If the stop message cannot be posted, the thread is left to end with the process rather than
    /// waited for forever.
    fn drop(&mut self) {
        let window = HWND(self.window as *mut c_void);
        // SAFETY: posting to a window handle is sound whatever its state; a destroyed window makes the call fail.
        let posted = unsafe { PostMessageW(Some(window), WM_STOP, WPARAM(0), LPARAM(0)) };
        if let (Ok(()), Some(thread)) = (posted, self.thread.take()) {
            let _ = thread.join();
        }
    }
}

/// The watch's thread: creates the window, reports it, registers, pumps messages until told to stop, then undoes
/// everything in reverse.
fn run(
    class: Vec<u16>,
    shared: Arc<Shared>,
    diagnostics: Diagnostics,
    report: impl FnOnce(Result<isize, SystemWatchError>),
) {
    // SAFETY: `None` asks for the executable's own module, which lives as long as the process.
    let instance = match unsafe { GetModuleHandleW(PCWSTR::null()) } {
        Ok(module) => module.into(),
        Err(error) => return report(Err(SystemWatchError::Class(win32_code(&error)))),
    };
    let class_name = PCWSTR(class.as_ptr());
    let description = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        lpszClassName: class_name,
        ..Default::default()
    };
    // SAFETY: `description` is fully initialised and `class` (which `lpszClassName` points into) outlives the class,
    // which is unregistered below before `class` is dropped.
    if unsafe { RegisterClassExW(&description) } == 0 {
        let error = windows::core::Error::from_thread();
        return report(Err(SystemWatchError::Class(win32_code(&error))));
    }
    // SAFETY: the class was registered above with this instance; every pointer argument is null or `class_name`.
    let created = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name,
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    };
    let window = match created {
        Ok(window) => window,
        Err(error) => {
            // SAFETY: the class is ours, registered above, and no window of it exists.
            let _ = unsafe { UnregisterClassW(class_name, Some(instance)) };
            return report(Err(SystemWatchError::Window(win32_code(&error))));
        }
    };
    let context = Arc::into_raw(Arc::clone(&shared));
    // SAFETY: `window` was created on this thread and is alive. The pointer stays valid until it is reclaimed below,
    // after the window is destroyed, so the window procedure never sees a dangling one.
    unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, context as isize) };
    report(Ok(window.0 as isize));

    let mut session_registered = register_session(window, &diagnostics, false);
    // SAFETY: `window` is a live window owned by this thread; Windows requires the handle as a `HANDLE`.
    let power = match unsafe {
        RegisterSuspendResumeNotification(HANDLE(window.0), DEVICE_NOTIFY_WINDOW_HANDLE)
    } {
        Ok(power) => Some(power),
        Err(error) => {
            diagnostics.record(ShellDiagnostic::SuspendNotifyFailed(win32_code(&error)));
            None
        }
    };

    let mut message = MSG::default();
    loop {
        // SAFETY: `message` is a valid MSG for the call to fill.
        let got = unsafe { GetMessageW(&mut message, None, 0, 0) };
        if got.0 <= 0 {
            break;
        }
        match (message.hwnd == window, message.message) {
            (true, WM_STOP) => break,
            // KillTimer leaves a tick already posted in the queue: once registered, a late tick must not register a
            // second time, since each registration needs its own WTSUnRegisterSessionNotification.
            (true, WM_TIMER) if message.wParam.0 == RETRY_TIMER => {
                if !session_registered {
                    session_registered = register_session(window, &diagnostics, true);
                }
            }
            _ => {
                // SAFETY: `message` was filled by GetMessageW on this thread.
                unsafe { DispatchMessageW(&message) };
            }
        }
    }

    // SAFETY: each call is on this thread with the live window it registered; failures leave nothing to undo.
    unsafe {
        let _ = KillTimer(Some(window), RETRY_TIMER);
        if session_registered {
            let _ = WTSUnRegisterSessionNotification(window);
        }
        if let Some(power) = power {
            let _ = UnregisterSuspendResumeNotification(power);
        }
        let _ = DestroyWindow(window);
        let _ = UnregisterClassW(class_name, Some(instance));
    }
    // SAFETY: `context` came from `Arc::into_raw` above and the window that held it is destroyed, so this is the one
    // release of that reference.
    drop(unsafe { Arc::from_raw(context) });
}

/// Registers `window` for this session's changes. When Remote Desktop Services has not started (as at a launch at
/// login), arms the retry timer and records that once. Returns whether it is registered.
fn register_session(window: HWND, diagnostics: &Diagnostics, retrying: bool) -> bool {
    // SAFETY: `window` is a live window owned by the calling thread.
    match unsafe { WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) } {
        Ok(()) => {
            if retrying {
                // SAFETY: as above; the timer is this window's.
                let _ = unsafe { KillTimer(Some(window), RETRY_TIMER) };
            }
            true
        }
        Err(error) if win32_code(&error) == RPC_S_INVALID_BINDING => {
            if !retrying {
                diagnostics.record(ShellDiagnostic::SessionNotifyRetry);
                // SAFETY: as above. Setting an existing timer again only restarts it.
                unsafe { SetTimer(Some(window), RETRY_TIMER, RETRY_MS, None) };
            }
            false
        }
        Err(error) => {
            if retrying {
                // SAFETY: as above.
                let _ = unsafe { KillTimer(Some(window), RETRY_TIMER) };
            }
            diagnostics.record(ShellDiagnostic::SessionNotifyFailed(win32_code(&error)));
            false
        }
    }
}

/// Decodes session and power notifications for the tracker; everything else is the default. No panic leaves it
/// (ruling W21).
unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    contain(
        // A panic can come after the tracker took the notice and before the interruption was reported (the tracker
        // is behind a lock taken poison-tolerant, and its facts are replaced whole by the next notice); `recover`
        // records it, and the next notice brings the facts up to date.
        AssertUnwindSafe(|| handle(window, message, wparam, lparam)),
        AssertUnwindSafe(|| {
            with_shared(window, |shared| {
                shared
                    .diagnostics
                    .record(ShellDiagnostic::SystemWindowPanicked);
            });
            // SAFETY: the arguments are the ones Windows passed to this window procedure.
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }),
        LRESULT(0),
    )
}

/// Runs `use_it` on the watch's shared state, from the window's user data; nothing before `run` has stored it.
fn with_shared(window: HWND, use_it: impl FnOnce(&Shared)) {
    // SAFETY: `window` is the window this procedure serves, alive while its messages are dispatched.
    let context = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *const Shared;
    if !context.is_null() {
        // SAFETY: a non-null value is the `Arc<Shared>` pointer stored by `run`, released only after the window is
        // destroyed, so it is valid while one of its messages is dispatched, which is when this runs.
        use_it(unsafe { &*context });
    }
}

/// What the watch's window does with each message.
fn handle(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let notice = match message {
        WM_WTSSESSION_CHANGE => SystemNotice::Session(SessionChange::from_wparam(wparam.0)),
        WM_POWERBROADCAST => SystemNotice::Power(PowerChange::from_wparam(wparam.0)),
        // SAFETY: the arguments are the ones Windows passed to this window procedure.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    };
    with_shared(window, |shared| shared.notice(notice));
    // WM_POWERBROADCAST: TRUE grants the request (Windows ignores the answer since Vista). WM_WTSSESSION_CHANGE: 0.
    LRESULT(if message == WM_POWERBROADCAST { 1 } else { 0 })
}

/// This session's presence, as Remote Desktop Services reports it now.
fn presence_now() -> SessionPresence {
    let mut buffer = PWSTR::null();
    let mut bytes = 0u32;
    // SAFETY: both out-pointers are valid for writes; on success Windows allocates `buffer`, freed below.
    let queried = unsafe {
        WTSQuerySessionInformationW(
            Some(WTS_CURRENT_SERVER_HANDLE),
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buffer,
            &mut bytes,
        )
    };
    if queried.is_err() || buffer.is_null() {
        return SessionPresence::Unknown;
    }
    let presence = if bytes as usize >= size_of::<WTSINFOEXW>() {
        let info = buffer.0 as *const WTSINFOEXW;
        // SAFETY: Windows wrote at least `size_of::<WTSINFOEXW>()` bytes at `info`. Only the three numbers needed are
        // read, unaligned in case the allocation is not; the union's level-1 fields are plain integers, valid for
        // any bits.
        unsafe {
            let level = addr_of!((*info).Level).read_unaligned();
            let level1 = addr_of!((*info).Data.WTSInfoExLevel1);
            let state = addr_of!((*level1).SessionState).read_unaligned().0;
            let flags = addr_of!((*level1).SessionFlags).read_unaligned();
            session_presence(level, state, flags)
        }
    } else {
        SessionPresence::Unknown
    };
    // SAFETY: `buffer` was allocated by WTSQuerySessionInformationW and is freed once, here.
    unsafe { WTSFreeMemory(buffer.0.cast()) };
    presence
}

/// Which desktop has the input now, compared with the calling thread's own. Makes no call to another process, so
/// a caller that must not wait (the shortcut thread's probe) may use it on its own, without [`SystemWatch::facts`].
pub fn current_input_desktop() -> InputDesktop {
    // SAFETY: GetThreadDesktop takes any thread id; the handle it returns is not to be closed.
    let ours = unsafe { GetThreadDesktop(GetCurrentThreadId()) }
        .ok()
        .and_then(|desktop| object_name(HANDLE(desktop.0)));
    // SAFETY: no pointer arguments; the handle returned is closed below.
    let input =
        match unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) } {
            Ok(desktop) => {
                let name = object_name(HANDLE(desktop.0));
                // SAFETY: `desktop` was opened above and is closed once.
                let _ = unsafe { CloseDesktop(desktop) };
                name
            }
            Err(_) => None,
        };
    input_desktop(input.as_deref(), ours.as_deref())
}

/// A desktop's name, up to its first NUL, or `None` when it cannot be read.
fn object_name(object: HANDLE) -> Option<Vec<u16>> {
    let mut needed = 0u32;
    // SAFETY: a null buffer of length 0 only asks for the length, written to `needed`. It fails by design.
    let _ = unsafe { GetUserObjectInformationW(object, UOI_NAME, None, 0, Some(&mut needed)) };
    if needed == 0 || needed > NAME_LIMIT {
        return None;
    }
    let mut name = vec![0u16; (needed as usize).div_ceil(2)];
    let length = (name.len() * 2) as u32;
    // SAFETY: `name` is valid for `length` bytes of writes.
    unsafe {
        GetUserObjectInformationW(
            object,
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            length,
            Some(&mut needed),
        )
    }
    .ok()?;
    let end = name
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(name.len());
    name.truncate(end);
    Some(name)
}
