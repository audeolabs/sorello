//! The clipboard thread: one message-only owner window, its message loop, and every clipboard call. Work arrives as
//! errands on a channel, announced with a posted message; the insertion thread waits for each only so long.
//! `WM_RENDERFORMAT` is the destination reading the delayed text, which sets the read signal.

use std::cell::RefCell;
use std::ffi::c_void;
use std::panic::AssertUnwindSafe;
use std::ptr;
use std::sync::mpsc::{Receiver, Sender, channel, sync_channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sorello_core::Diagnostics;
use windows::Win32::Foundation::{
    ERROR_SUCCESS, GetLastError, GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, SetLastError,
    WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    DeleteEnhMetaFile, GetEnhMetaFileBits, HENHMETAFILE, SetEnhMetaFileBits,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardOwner,
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_MESSAGE,
    MSG, PostMessageW, PostQuitMessage, RegisterClassExW, UnregisterClassW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_APP, WM_CLOSE, WM_DESTROY, WM_DESTROYCLIPBOARD, WM_RENDERALLFORMATS,
    WM_RENDERFORMAT, WNDCLASSEXW,
};
use windows::core::{PCWSTR, w};

use crate::clipboard::{
    CF_UNICODETEXT, ClipboardBook, ClipboardSnapshot, ClipboardUnavailable, FormatAction,
    FormatRead, NoSnapshot, RawClipboard, Restore, SavedData, SavedFormat, Written,
};
use crate::diagnostics::InsertionDiagnostic;
use crate::errand::errand;
use crate::limits::{CLIPBOARD_JOB_LIMIT, SNAPSHOT_DEADLINE, THREAD_STOP_LIMIT};
use crate::time::Clock;
use crate::transaction::{Clipboard, StartError};
use crate::unwind::contain;
use crate::worker::{Worker, spawn};

/// The owner window's class.
const CLASS: PCWSTR = w!("SorelloClipboardOwner");
/// Posted to the owner window when errands are waiting on the channel.
const WM_ERRANDS: u32 = WM_APP + 1;

/// Everything the clipboard thread works with, held in its thread-local slot while the window lives.
struct Desk {
    diagnostics: Diagnostics,
    book: ClipboardBook,
    raw: Win32Clipboard,
    clock: Arc<dyn Clock>,
    read: Arc<ReadSignal>,
    errands: Receiver<Errand>,
}

type Errand = Box<dyn FnOnce(&mut Desk) + Send>;

thread_local! {
    /// The clipboard thread's desk. A low-level window procedure has no context parameter worth the unsafety of
    /// window user data, so the one window's state lives here, on the one thread that owns the window.
    static DESK: RefCell<Option<Desk>> = const { RefCell::new(None) };
}

/// Runs `work` on the desk, unless a call further up this thread's stack already holds it: Windows sends this
/// window messages from inside clipboard calls (emptying the clipboard sends `WM_DESTROYCLIPBOARD` to its owner),
/// and the operation in progress keeps the book right itself.
fn with_desk(work: impl FnOnce(&mut Desk)) {
    DESK.with(|slot| {
        if let Ok(mut desk) = slot.try_borrow_mut()
            && let Some(desk) = desk.as_mut()
        {
            work(desk);
        }
    });
}

/// When the delayed text was first rendered after the last write.
#[derive(Default)]
struct ReadSignal {
    read_at: Mutex<Option<Instant>>,
    changed: Condvar,
}

impl ReadSignal {
    fn reset(&self) {
        *self.read_at.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn mark(&self, at: Instant) {
        let mut read_at = self.read_at.lock().unwrap_or_else(PoisonError::into_inner);
        if read_at.is_none() {
            *read_at = Some(at);
            self.changed.notify_all();
        }
    }

    fn wait(&self, until: Instant) -> Option<Instant> {
        let read_at = self.read_at.lock().unwrap_or_else(PoisonError::into_inner);
        let limit = until.saturating_duration_since(Instant::now());
        let (read_at, _) = self
            .changed
            .wait_timeout_while(read_at, limit, |read_at| read_at.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        *read_at
    }
}

/// The handle the insertion thread holds. Dropping it closes the window on its own thread (rendering any text still
/// owed) and waits at most [`THREAD_STOP_LIMIT`] for the thread.
pub(crate) struct ClipboardThread {
    /// The owner window, as a number: a window handle is not `Send`, and only its own thread uses it as a handle.
    window: usize,
    errands: Sender<Errand>,
    read: Arc<ReadSignal>,
    thread: Worker,
}

impl ClipboardThread {
    /// Starts the thread and waits until its owner window exists.
    pub(crate) fn start(
        clock: Arc<dyn Clock>,
        diagnostics: Diagnostics,
    ) -> Result<ClipboardThread, StartError> {
        let (errands, inbox) = channel::<Errand>();
        let read = Arc::new(ReadSignal::default());
        let thread_read = Arc::clone(&read);
        let (ready, started) = sync_channel::<Result<usize, StartError>>(1);
        let mut thread = spawn("sorello-clipboard", move || {
            run(clock, diagnostics, thread_read, inbox, ready);
        })
        .map_err(|_| StartError::Thread)?;
        match started.recv() {
            Ok(Ok(window)) => Ok(ClipboardThread {
                window,
                errands,
                read,
                thread,
            }),
            // The thread ends right after saying it could not start.
            Ok(Err(error)) => {
                thread.stop_within(THREAD_STOP_LIMIT);
                Err(error)
            }
            Err(_) => {
                thread.stop_within(THREAD_STOP_LIMIT);
                Err(StartError::ClipboardWindow)
            }
        }
    }

    /// Runs `work` on the clipboard thread and waits for its answer for at most `limit`. `None` when it did not
    /// answer in time; if it had not begun, it never will. If it had begun, it finishes, and then `undo` gets the
    /// answer nobody took, on the clipboard thread, before any later work.
    fn ask<R: Send + 'static>(
        &self,
        limit: Duration,
        work: impl FnOnce(&mut Desk) -> R + Send + 'static,
        undo: impl FnOnce(&mut Desk, R) + Send + 'static,
    ) -> Option<R> {
        let (errand, answer) = errand();
        let job: Errand = Box::new(move |desk| {
            if errand.claim() {
                let answer = work(desk);
                if let Some(unheard) = errand.reply(answer) {
                    undo(desk, unheard);
                }
            }
        });
        if self.errands.send(job).is_err() {
            return None;
        }
        // SAFETY: plain call. Posting to a window handle from another thread is allowed; if the window is gone the
        // call fails and the errand is abandoned below.
        let posted =
            unsafe { PostMessageW(Some(hwnd(self.window)), WM_ERRANDS, WPARAM(0), LPARAM(0)) };
        answer.wait(if posted.is_ok() {
            limit
        } else {
            Duration::ZERO
        })
    }
}

fn hwnd(window: usize) -> HWND {
    HWND(window as *mut c_void)
}

impl Clipboard for ClipboardThread {
    fn snapshot(&self) -> Result<ClipboardSnapshot, NoSnapshot> {
        // A copy nobody took is only memory, dropped with it.
        self.ask(
            SNAPSHOT_DEADLINE,
            |desk| desk.book.snapshot(&mut desk.raw, &*desk.clock),
            |_, _| {},
        )
        .unwrap_or(Err(NoSnapshot::TimedOut))
    }

    fn write(
        &self,
        text: &str,
        keep: Option<ClipboardSnapshot>,
    ) -> Result<Written, ClipboardUnavailable> {
        let text = text.to_owned();
        self.ask(
            CLIPBOARD_JOB_LIMIT,
            move |desk| {
                desk.read.reset();
                desk.book.write(&mut desk.raw, &*desk.clock, &text, keep)
            },
            // The write landed after the transaction reported the clipboard unavailable, and nothing was pasted:
            // the user's clip goes back at once, under the usual guard, rather than being lost to text nobody asked
            // for. A plain write has no copy, and its text stays.
            |desk, written| {
                if let Ok(Written {
                    restoring: Some(copy),
                    ..
                }) = written
                {
                    let _ = desk.book.restore(&mut desk.raw, &*desk.clock, copy);
                }
            },
        )
        .unwrap_or(Err(ClipboardUnavailable))
    }

    fn read_at(&self, until: Instant) -> Option<Instant> {
        self.read.wait(until)
    }

    fn keep_for_user(&self, text: &str, restoring: Option<ClipboardSnapshot>) -> bool {
        let text = text.to_owned();
        // Kept late, the text is on the clipboard after all (or the copy was put back): nothing to undo.
        self.ask(
            CLIPBOARD_JOB_LIMIT,
            move |desk| {
                desk.book
                    .keep_for_user(&mut desk.raw, &*desk.clock, &text, restoring)
            },
            |_, _| {},
        )
        .unwrap_or(false)
    }

    fn restore(&self, copy: ClipboardSnapshot) -> Restore {
        // Restored late, the user's clip is back: nothing to undo.
        self.ask(
            CLIPBOARD_JOB_LIMIT,
            move |desk| desk.book.restore(&mut desk.raw, &*desk.clock, copy),
            |_, _| {},
        )
        .unwrap_or(Restore::Unavailable)
    }
}

impl Drop for ClipboardThread {
    fn drop(&mut self) {
        // SAFETY: plain call. The window's own thread destroys it on `WM_CLOSE`; if posting fails the window is
        // already gone and the thread has ended or will end with its loop.
        let _ = unsafe { PostMessageW(Some(hwnd(self.window)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        // A thread held in a call into a hung clipboard owner is left to end by itself, so quitting goes on.
        self.thread.stop_within(THREAD_STOP_LIMIT);
    }
}

/// The clipboard thread: registers the class, creates the window, runs the loop until the window is destroyed, and
/// unregisters the class.
fn run(
    clock: Arc<dyn Clock>,
    diagnostics: Diagnostics,
    read: Arc<ReadSignal>,
    errands: Receiver<Errand>,
    ready: std::sync::mpsc::SyncSender<Result<usize, StartError>>,
) {
    // SAFETY: a null module name asks for this executable's own module handle, which is not freed.
    let Ok(module) = (unsafe { GetModuleHandleW(PCWSTR::null()) }) else {
        let _ = ready.send(Err(StartError::ClipboardWindow));
        return;
    };
    let class = WNDCLASSEXW {
        cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or(0),
        lpfnWndProc: Some(window_procedure),
        hInstance: module.into(),
        lpszClassName: CLASS,
        ..WNDCLASSEXW::default()
    };
    // SAFETY: `class` is fully initialised, its name is a static string, and its procedure lives for the program.
    // 0 means it could not be registered, which includes "already registered" by an earlier inserter.
    let registered = unsafe { RegisterClassExW(&class) } != 0;
    // SAFETY: a message-only window (parent `HWND_MESSAGE`) of the class above, on this thread, which owns it.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(module.into()),
            None,
        )
    };
    let Ok(window) = window else {
        if registered {
            // SAFETY: the class registered above has no windows.
            let _ = unsafe { UnregisterClassW(CLASS, Some(module.into())) };
        }
        let _ = ready.send(Err(StartError::ClipboardWindow));
        return;
    };
    DESK.with(|slot| {
        *slot.borrow_mut() = Some(Desk {
            diagnostics,
            book: ClipboardBook::new(),
            raw: Win32Clipboard {
                owner: window,
                formats: Vec::new(),
            },
            clock,
            read,
            errands,
        });
    });
    let _ = ready.send(Ok(window.0 as usize));
    let mut message = MSG::default();
    loop {
        // SAFETY: `message` is a valid out pointer; all of this thread's windows' messages are retrieved.
        let got = unsafe { GetMessageW(&mut message, None, 0, 0) };
        // 0 is WM_QUIT; -1 is an error, after which the loop cannot go on.
        if got.0 <= 0 {
            break;
        }
        // SAFETY: `message` was just filled by `GetMessageW`.
        unsafe { DispatchMessageW(&message) };
    }
    DESK.with(|slot| slot.borrow_mut().take());
    if registered {
        // SAFETY: the window of this class has been destroyed; another inserter's window would make this fail
        // harmlessly.
        let _ = unsafe { UnregisterClassW(CLASS, Some(module.into())) };
    }
}

/// The owner window's procedure. Runs only on the clipboard thread. No panic leaves it (ruling W21).
unsafe extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    contain(
        // A panic can leave the desk's book part-way through one operation: what it says it owns or owes may be
        // stale until its next write, which replaces both, so nothing later trusts it; and the clipboard may be left
        // open, which `recover` puts right.
        AssertUnwindSafe(|| handle(window, message, wparam, lparam)),
        AssertUnwindSafe(|| recover(window, message, wparam, lparam)),
        LRESULT(0),
    )
}

/// After a panic in [`handle`]: records it, and answers as for a message the procedure does not handle. An errand,
/// and a render of everything owed, opened the clipboard themselves, so it is closed (closing one this thread has
/// not opened fails harmlessly); the errand that panicked was dropped, so its caller hears nothing and sees a timeout,
/// and the errands queued behind it are asked for again. During `WM_RENDERFORMAT` the reader holds the clipboard
/// open, so it is left open.
fn recover(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    with_desk(|desk| {
        desk.diagnostics
            .record(InsertionDiagnostic::ClipboardWindowPanicked);
    });
    match message {
        WM_ERRANDS | WM_RENDERALLFORMATS => {
            // SAFETY: plain call on the clipboard thread.
            let _ = unsafe { CloseClipboard() };
            if message == WM_ERRANDS {
                // SAFETY: posting to this thread's own window takes no pointer.
                let _ = unsafe { PostMessageW(Some(window), WM_ERRANDS, WPARAM(0), LPARAM(0)) };
            }
            LRESULT(0)
        }
        // SAFETY: the arguments are the ones this procedure was called with.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// What the owner window does with each message.
fn handle(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_ERRANDS => with_desk(|desk| {
            while let Ok(errand) = desk.errands.try_recv() {
                errand(desk);
            }
        }),
        // Someone is reading the delayed text and holds the clipboard open meanwhile.
        WM_RENDERFORMAT if wparam.0 == CF_UNICODETEXT as usize => with_desk(|desk| {
            if desk.book.render(&mut desk.raw) {
                desk.read.mark(desk.clock.now());
            }
        }),
        WM_RENDERFORMAT => {}
        // The window is going away while it owes delayed text.
        WM_RENDERALLFORMATS => with_desk(|desk| desk.book.render_all(&mut desk.raw)),
        WM_DESTROYCLIPBOARD => with_desk(|desk| desk.book.destroyed()),
        WM_CLOSE => {
            // SAFETY: this thread created `window`; destroying it sends WM_RENDERALLFORMATS first if text is owed.
            let _ = unsafe { DestroyWindow(window) };
        }
        // SAFETY: plain call, on the thread whose loop should end.
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        // SAFETY: the arguments are the ones this procedure was called with.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    LRESULT(0)
}

/// The clipboard calls, made with Sorello's owner window, on the clipboard thread.
struct Win32Clipboard {
    owner: HWND,
    /// Registered format numbers by name, so each name is registered once.
    formats: Vec<(String, u32)>,
}

impl Win32Clipboard {
    /// Sets `format` to a new movable global block holding `bytes`. The block is the system's once set; if setting
    /// fails, it is freed here.
    fn set_global(&mut self, format: u32, bytes: &[u8]) -> bool {
        // SAFETY: plain allocation; a failure is an `Err`. At least one byte, so the block is never a discarded one.
        let Ok(block) = (unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) }) else {
            return false;
        };
        // SAFETY: `block` is a live movable block this function owns.
        let target = unsafe { GlobalLock(block) };
        if target.is_null() {
            free(block);
            return false;
        }
        // SAFETY: `target` points at at least `bytes.len()` writable bytes of the locked block, which cannot overlap
        // `bytes`.
        unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), target.cast::<u8>(), bytes.len()) };
        // SAFETY: balances the lock above. Its result is FALSE with ERROR_SUCCESS once unlocked, so it says nothing
        // useful either way.
        let _ = unsafe { GlobalUnlock(block) };
        // SAFETY: the clipboard is open by this thread and emptied by it; on success the system owns `block`.
        if unsafe { SetClipboardData(format, Some(HANDLE(block.0))) }.is_ok() {
            true
        } else {
            free(block);
            false
        }
    }
}

/// Frees a global block this thread still owns.
fn free(block: HGLOBAL) {
    // SAFETY: `block` was allocated by `GlobalAlloc` and not handed to the system.
    let _ = unsafe { GlobalFree(Some(block)) };
}

impl RawClipboard for Win32Clipboard {
    fn open(&mut self) -> bool {
        // SAFETY: plain call with this thread's owner window.
        unsafe { OpenClipboard(Some(self.owner)) }.is_ok()
    }

    fn close(&mut self) {
        // SAFETY: plain call; the book closes only what it opened. A failure leaves nothing to do.
        let _ = unsafe { CloseClipboard() };
    }

    fn sequence(&self) -> u32 {
        // SAFETY: plain call.
        unsafe { GetClipboardSequenceNumber() }
    }

    fn formats(&mut self) -> Option<Vec<u32>> {
        let mut formats = Vec::new();
        let mut previous = 0;
        loop {
            // SAFETY: plain calls on the clipboard this thread opened. The last error is cleared first, so a 0 with
            // ERROR_SUCCESS is the end of the list and anything else a failure.
            let next = unsafe {
                SetLastError(ERROR_SUCCESS);
                EnumClipboardFormats(previous)
            };
            if next == 0 {
                // SAFETY: plain call, right after the enumeration.
                return (unsafe { GetLastError() } == ERROR_SUCCESS).then_some(formats);
            }
            formats.push(next);
            previous = next;
        }
    }

    fn read(&mut self, format: u32, action: FormatAction, limit: u64) -> FormatRead {
        // SAFETY: plain call on the clipboard this thread opened. The handle stays the clipboard's: never freed here.
        let Ok(handle) = (unsafe { GetClipboardData(format) }) else {
            return FormatRead::Missing;
        };
        match action {
            FormatAction::CopyGlobal => {
                let block = HGLOBAL(handle.0);
                // SAFETY: the formats copied as bytes hold global memory blocks; a handle that is not one gives 0.
                let size = unsafe { GlobalSize(block) };
                if size == 0 {
                    return FormatRead::Missing;
                }
                if size as u64 > limit {
                    return FormatRead::OverLimit;
                }
                // SAFETY: `block` is the clipboard's live block, locked for the copy and unlocked after it.
                let source = unsafe { GlobalLock(block) };
                if source.is_null() {
                    return FormatRead::Missing;
                }
                // SAFETY: the locked block holds `size` readable bytes until it is unlocked below.
                let bytes =
                    unsafe { std::slice::from_raw_parts(source.cast::<u8>(), size) }.to_vec();
                // SAFETY: balances the lock above.
                let _ = unsafe { GlobalUnlock(block) };
                FormatRead::Data(SavedData::Global(bytes))
            }
            FormatAction::CopyEnhMetafile => {
                let metafile = HENHMETAFILE(handle.0);
                // SAFETY: with no buffer the call answers the size in bytes; the handle is the clipboard's metafile.
                let size = unsafe { GetEnhMetaFileBits(metafile, None) };
                if size == 0 {
                    return FormatRead::Missing;
                }
                if u64::from(size) > limit {
                    return FormatRead::OverLimit;
                }
                let mut bits = vec![0u8; size as usize];
                // SAFETY: `bits` is writable for exactly `size` bytes.
                let copied = unsafe { GetEnhMetaFileBits(metafile, Some(&mut bits)) };
                if copied != size {
                    return FormatRead::Missing;
                }
                FormatRead::Data(SavedData::EnhMetafile(bits))
            }
            FormatAction::Skip => FormatRead::Missing,
        }
    }

    fn empty(&mut self) -> bool {
        // SAFETY: plain call on the clipboard this thread opened; it makes the owner window the owner.
        unsafe { EmptyClipboard() }.is_ok()
    }

    fn set(&mut self, format: &SavedFormat) -> bool {
        match &format.data {
            SavedData::Global(bytes) => self.set_global(format.format, bytes),
            SavedData::EnhMetafile(bits) => {
                // SAFETY: `bits` are the bytes `GetEnhMetaFileBits` gave; the new metafile is this thread's.
                let metafile = unsafe { SetEnhMetaFileBits(bits) };
                if metafile.is_invalid() {
                    return false;
                }
                // SAFETY: the clipboard is open and emptied by this thread; on success the system owns `metafile`.
                if unsafe { SetClipboardData(format.format, Some(HANDLE(metafile.0))) }.is_ok() {
                    true
                } else {
                    // SAFETY: the metafile was not handed over, so it is still this thread's to delete.
                    let _ = unsafe { DeleteEnhMetaFile(Some(metafile)) };
                    false
                }
            }
        }
    }

    fn set_text(&mut self, units: &[u16]) -> bool {
        let bytes: Vec<u8> = units.iter().flat_map(|unit| unit.to_ne_bytes()).collect();
        self.set_global(CF_UNICODETEXT, &bytes)
    }

    fn set_delayed_text(&mut self) -> bool {
        // With a null handle, success answers "the handle to the data", which is null, the same as failure
        // (Microsoft's page for SetClipboardData), and the bindings turn every null into an error. Whether the last
        // error is set either way is documented nowhere. So success is read from the clipboard itself: it was emptied
        // in this open, so the format is there only if this call put it there. Wine's conformance tests check a
        // delayed SetClipboardData the same way (`dlls/user32/tests/clipboard.c`, `set_clipboard_data_thread`).
        // SAFETY: plain calls on the clipboard this thread opened and emptied; no handle is passed or returned.
        unsafe {
            let _ = SetClipboardData(CF_UNICODETEXT, None);
            IsClipboardFormatAvailable(CF_UNICODETEXT).is_ok()
        }
    }

    fn set_registered(&mut self, name: &str, data: [u8; 4]) -> bool {
        let known = self
            .formats
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, format)| *format);
        let format = match known {
            Some(format) => format,
            None => {
                let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
                // SAFETY: `wide` is a null-terminated name that outlives the call; 0 means it failed.
                let format = unsafe { RegisterClipboardFormatW(PCWSTR(wide.as_ptr())) };
                if format == 0 {
                    return false;
                }
                self.formats.push((name.to_owned(), format));
                format
            }
        };
        self.set_global(format, &data)
    }

    fn owns(&self) -> bool {
        // SAFETY: plain call.
        unsafe { GetClipboardOwner() }.is_ok_and(|owner| owner == self.owner)
    }
}
