//! Reading a process's integrity level from its token (ruling W16).

use std::ffi::c_void;
use std::mem::size_of;

use sorello_core::Diagnostics;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, IsValidSid,
    TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use super::win32_code;
use crate::{Elevation, IntegrityLevel, ShellDiagnostic, elevation};

/// The largest integrity label read, in bytes: the label holds one SID, at most 68 bytes, plus its header.
const LABEL_LIMIT: u32 = 256;

/// Answers whether a window or process runs above Sorello. Sorello's own level is read once, when it is made.
#[derive(Clone, Copy, Debug)]
pub struct IntegrityReader {
    ours: Option<IntegrityLevel>,
    own_pid: u32,
}

impl IntegrityReader {
    /// Reads Sorello's own level. If it cannot be read, that is recorded in `diagnostics` and every answer is
    /// [`Elevation::Unknown`].
    pub fn new(diagnostics: &Diagnostics) -> IntegrityReader {
        // SAFETY: the pseudo-handle of the current process needs no closing and is valid for the process's life.
        let ours = match unsafe { token_level(GetCurrentProcess()) } {
            Ok(level) => Some(level),
            Err(code) => {
                diagnostics.record(ShellDiagnostic::OwnIntegrityUnreadable(code));
                None
            }
        };
        IntegrityReader {
            ours,
            // SAFETY: no arguments; cannot fail.
            own_pid: unsafe { GetCurrentProcessId() },
        }
    }

    /// The elevation of the process that owns the window in front, or `None` when no window is in front.
    pub fn foreground(&self) -> Option<Elevation> {
        // SAFETY: no arguments.
        let window = unsafe { GetForegroundWindow() };
        (!window.is_invalid()).then(|| self.window(window.0 as usize))
    }

    /// The elevation of the process that owns `window`, an `HWND` as an integer (as other adapters keep it).
    /// `Unknown` when the window has no process (it is gone) or its level cannot be read, as for a process elevated
    /// with another account's credentials.
    pub fn window(&self, window: usize) -> Elevation {
        let window = HWND(window as *mut c_void);
        let mut pid = 0u32;
        // SAFETY: `pid` is valid for the write; a handle that names no window makes the call return 0 and leave
        // `pid` 0.
        let thread = unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
        if thread == 0 || pid == 0 {
            return Elevation::Unknown;
        }
        self.process(pid)
    }

    /// The elevation of process `pid`. Sorello's own process is always `NotElevated`, even when its level could
    /// not be read: a process is never above itself.
    pub fn process(&self, pid: u32) -> Elevation {
        if pid == self.own_pid {
            return Elevation::NotElevated;
        }
        // SAFETY: no pointer arguments; the handle returned is closed below.
        let target = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
            Ok(process) => {
                // SAFETY: `process` is a valid handle with PROCESS_QUERY_LIMITED_INFORMATION, which
                // OpenProcessToken requires.
                let level = unsafe { token_level(process) }.ok();
                // SAFETY: `process` was opened above and is closed once.
                let _ = unsafe { CloseHandle(process) };
                level
            }
            Err(_) => None,
        };
        elevation(self.ours, target)
    }
}

/// The integrity level in `process`'s token, or the Win32 error that stopped it being read.
///
/// # Safety
/// `process` must be a valid process handle with at least `PROCESS_QUERY_LIMITED_INFORMATION` access.
unsafe fn token_level(process: HANDLE) -> Result<IntegrityLevel, u32> {
    let mut token = HANDLE::default();
    // SAFETY: the caller guarantees `process`; `token` is valid for the write and closed below.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }
        .map_err(|error| win32_code(&error))?;
    let level = label_level(token);
    // SAFETY: `token` was opened above and is closed once.
    let _ = unsafe { CloseHandle(token) };
    level
}

/// The RID of the integrity label of an open token.
fn label_level(token: HANDLE) -> Result<IntegrityLevel, u32> {
    let mut needed = 0u32;
    // SAFETY: a null buffer of length 0 only asks for the size, written to `needed`. It fails by design.
    let _ = unsafe { GetTokenInformation(token, TokenIntegrityLevel, None, 0, &mut needed) };
    if (needed as usize) < size_of::<TOKEN_MANDATORY_LABEL>() || needed > LABEL_LIMIT {
        return Err(0);
    }
    // u64 words keep the buffer aligned for TOKEN_MANDATORY_LABEL, which holds a pointer.
    let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
    // SAFETY: `buffer` is valid for `needed` bytes of writes.
    unsafe {
        GetTokenInformation(
            token,
            TokenIntegrityLevel,
            Some(buffer.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
    }
    .map_err(|error| win32_code(&error))?;
    // SAFETY: Windows wrote a TOKEN_MANDATORY_LABEL at the start of the aligned buffer; its SID points into the same
    // buffer, which outlives every use of it below.
    let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid };
    // SAFETY: `sid` is non-null and points into `buffer`. GetSidSubAuthority(Count) do not validate a SID, and
    // Microsoft asks for IsValidSid first.
    if sid.is_invalid() || !unsafe { IsValidSid(sid) }.as_bool() {
        return Err(0);
    }
    // SAFETY: `sid` is a valid SID inside `buffer`; the returned pointer points at its count byte.
    let count = unsafe { *GetSidSubAuthorityCount(sid) };
    if count == 0 {
        return Err(0);
    }
    // SAFETY: `count - 1` is a valid sub-authority index of `sid`, so the returned pointer is inside the SID.
    let rid = unsafe { *GetSidSubAuthority(sid, u32::from(count) - 1) };
    Ok(IntegrityLevel(rid))
}
