//! Reading a process's executable and the processes of a window's children. Paths read here are used to open a file
//! and dropped; they are never stored beyond the name cache or logged.

use std::ffi::c_void;
use std::panic::AssertUnwindSafe;

use windows::Win32::Foundation::{CloseHandle, FALSE, HANDLE, HWND, LPARAM, TRUE};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetWindowThreadProcessId};
use windows::core::{BOOL, PCWSTR, PWSTR};

use crate::front_app::{file_name, hosted_content_pid};
use crate::gate::{Foreground, WindowId};
use crate::unwind::contain;

/// The longest path `QueryFullProcessImageNameW` is given room for, in UTF-16 units (the extended-length limit).
const PATH_CAPACITY: usize = 32_768;

/// A process handle closed when dropped.
struct ProcessHandle(HANDLE);

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful `OpenProcess` and is closed only here, once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The window's handle as the bindings take it.
pub(crate) fn hwnd(window: WindowId) -> HWND {
    HWND(window.0 as *mut c_void)
}

/// The full path of `pid`'s executable, if the process can be opened for limited query.
pub(crate) fn image_path(pid: u32) -> Option<String> {
    // SAFETY: plain call; a failure is an `Err`. The handle is owned by `ProcessHandle` from here on.
    let process =
        ProcessHandle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    let mut buffer = vec![0u16; PATH_CAPACITY];
    let mut size = u32::try_from(buffer.len()).ok()?;
    // SAFETY: `buffer` is writable for `size` units and outlives the call; `size` is updated to the units written,
    // without the terminating null.
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut size,
        )
    }
    .ok()?;
    buffer.truncate(usize::try_from(size).ok()?);
    String::from_utf16(&buffer).ok()
}

/// The process that owns `window`; `None` when the window is gone.
pub(crate) fn window_pid(window: HWND) -> Option<u32> {
    let mut pid = 0u32;
    // SAFETY: `pid` is a valid out pointer for the call's duration; an invalid window gives thread 0.
    let thread = unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    (thread != 0 && pid != 0).then_some(pid)
}

/// The processes of `parent`'s child windows, in enumeration order. `None` when the enumeration was stopped by a panic
/// in its callback (a bug, ruling W21): the list may then lack the child that matters, so the app is unknown rather
/// than guessed (ruling W7).
pub(crate) fn child_window_pids(parent: HWND) -> Option<Vec<u32>> {
    /// What the enumeration builds.
    struct Found {
        pids: Vec<u32>,
        stopped: bool,
    }
    /// Adds one child's process to the list `lparam` points at, and goes on. No panic leaves it (ruling W21).
    unsafe extern "system" fn collect(child: HWND, lparam: LPARAM) -> BOOL {
        let found = lparam.0 as *mut Found;
        contain(
            // A panic can leave the list with or without this child's process; `recover` marks the whole list as
            // stopped, so neither is read.
            AssertUnwindSafe(|| {
                if let Some(pid) = window_pid(child) {
                    // SAFETY: `found` is the `Found` below, which outlives `EnumChildWindows`; the callback runs
                    // synchronously on this thread and this is the only reference to it for its duration.
                    unsafe { &mut *found }.pids.push(pid);
                }
                TRUE
            }),
            AssertUnwindSafe(|| {
                // SAFETY: as above; the body's reference ended when it unwound.
                unsafe { &mut *found }.stopped = true;
                FALSE
            }),
            FALSE,
        )
    }
    let mut found = Found {
        pids: Vec::new(),
        stopped: false,
    };
    // SAFETY: `collect` matches `WNDENUMPROC`, and `found` lives across the synchronous enumeration. The return
    // value is documented as unused.
    let _ =
        unsafe { EnumChildWindows(Some(parent), Some(collect), LPARAM(&raw mut found as isize)) };
    (!found.stopped).then_some(found.pids)
}

/// The process whose content `foreground` shows, when its window belongs to the frame host.
pub(crate) fn hosted_content(foreground: Foreground) -> Option<u32> {
    let path = image_path(foreground.pid)?;
    hosted_content_pid(
        file_name(&path),
        foreground.pid,
        &child_window_pids(hwnd(foreground.window))?,
    )
}

/// The version resource's `FileDescription` and `ProductName` of the executable at `path`, in its first language.
pub(crate) fn version_strings(path: &str) -> (Option<String>, Option<String>) {
    let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    // SAFETY: `wide` is a null-terminated path that outlives the call; no handle out pointer is passed.
    let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(wide.as_ptr()), None) };
    if size == 0 {
        return (None, None);
    }
    let mut block = vec![0u8; size as usize];
    // SAFETY: `block` is writable for `size` bytes and outlives the call.
    if unsafe { GetFileVersionInfoW(PCWSTR(wide.as_ptr()), None, size, block.as_mut_ptr().cast()) }
        .is_err()
    {
        return (None, None);
    }
    let Some(translation) = query(&block, r"\VarFileInfo\Translation") else {
        return (None, None);
    };
    let [language, code_page] = match translation.as_slice() {
        [language, code_page, ..] => [*language, *code_page],
        _ => return (None, None),
    };
    let string = |name: &str| {
        let units = query(
            &block,
            &format!(r"\StringFileInfo\{language:04x}{code_page:04x}\{name}"),
        )?;
        let text: Vec<u16> = units.into_iter().take_while(|&unit| unit != 0).collect();
        String::from_utf16(&text).ok()
    };
    (string("FileDescription"), string("ProductName"))
}

/// The value at `sub_block` of a version block, copied out as UTF-16 units (a translation entry reads as two).
fn query(block: &[u8], sub_block: &str) -> Option<Vec<u16>> {
    let wide: Vec<u16> = sub_block.encode_utf16().chain([0]).collect();
    let mut value: *mut c_void = std::ptr::null_mut();
    let mut length = 0u32;
    // SAFETY: `block` is the buffer `GetFileVersionInfoW` filled and outlives the call; `wide` is null-terminated;
    // the out pointers are valid for the call.
    let found = unsafe {
        VerQueryValueW(
            block.as_ptr().cast(),
            PCWSTR(wide.as_ptr()),
            &mut value,
            &mut length,
        )
    };
    if !found.as_bool() || value.is_null() || length == 0 {
        return None;
    }
    // A string's length is in characters; a translation's is in bytes (two u16 per entry).
    let units = if sub_block.starts_with(r"\VarFileInfo") {
        length as usize / 2
    } else {
        length as usize
    };
    let start = block.as_ptr() as usize;
    let end = start + block.len();
    let first = value as usize;
    if first < start || first.checked_add(units * 2)? > end {
        return None;
    }
    let value = value.cast::<u16>();
    // SAFETY: the range `value .. value + units` lies inside `block`, checked just above; the units may be
    // unaligned within the byte buffer, so each is read unaligned.
    Some(
        (0..units)
            .map(|index| unsafe { value.add(index).read_unaligned() })
            .collect(),
    )
}
