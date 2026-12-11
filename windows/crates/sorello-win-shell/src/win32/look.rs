//! Reading the desktop's look (ruling A4): the monitor of the window in front, two accessibility settings and the
//! taskbar's theme. Each reading is a few calls into this process's user32 and shcore and one registry read: none
//! sends a message to another window or waits on another thread, and none reads a window's title or a path.
//!
//! The process is per-monitor DPI aware (its manifest, ruling W6), so the work area comes back in physical pixels and
//! the DPI is the monitor's own; in a DPI-unaware thread both would be virtualised to 96.

use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::Accessibility::HIGHCONTRASTW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::BOOL;

use super::login::read_value;
use crate::{DesktopAppearance, DisplayReading, PixelRect, desktop_appearance, uses_light_taskbar};

/// The key that holds the taskbar's theme under HKEY_CURRENT_USER.
const PERSONALIZE_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
/// The value under [`PERSONALIZE_KEY`] that is 1 when the taskbar and Start use the light theme.
const LIGHT_THEME_VALUE: &str = "SystemUsesLightTheme";
/// No profile update and no broadcast: the calls here only read.
const READ_ONLY: SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);

/// The monitor of the window in front: the one its rectangle overlaps most, or the nearest when it overlaps none
/// (`MonitorFromWindow(MONITOR_DEFAULTTONEAREST)`; a minimised window counts where it was before). `None` when no
/// window is in front (as while one is losing activation), or when the monitor's work area or DPI cannot be read,
/// as when the window went away between the calls. [`display`](crate::display) turns the reading into DIPs.
pub fn foreground_display() -> Option<DisplayReading> {
    // SAFETY: no arguments.
    let window = unsafe { GetForegroundWindow() };
    if window.is_invalid() {
        return None;
    }
    // SAFETY: any window handle may be passed; one that has gone away yields a null monitor, checked below.
    let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_invalid() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is valid for the write and its cbSize says it is a MONITORINFO, as GetMonitorInfoW requires.
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return None;
    }
    let (mut dpi_x, mut dpi_y) = (0u32, 0u32);
    // SAFETY: both pointers are valid for their writes for the call; the handle was given by MonitorFromWindow.
    unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }.ok()?;
    let work = info.rcWork;
    Some(DisplayReading {
        work_area: PixelRect {
            left: work.left,
            top: work.top,
            right: work.right,
            bottom: work.bottom,
        },
        // Microsoft: "The values of *dpiX and *dpiY are identical."
        dpi: dpi_x,
    })
}

/// Whether Windows' animation effects are off and whether a contrast theme is on, read now. A setting that cannot be
/// read counts as Windows' default (see [`desktop_appearance`]).
pub fn appearance() -> DesktopAppearance {
    let mut animations = BOOL::default();
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL through pvParam, which points at `animations` for the call.
    let animations = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut animations).cast::<c_void>()),
            READ_ONLY,
        )
    }
    .ok()
    .map(|()| animations.as_bool());

    let size = size_of::<HIGHCONTRASTW>() as u32;
    let mut contrast = HIGHCONTRASTW {
        cbSize: size,
        ..Default::default()
    };
    // SAFETY: SPI_GETHIGHCONTRAST fills the HIGHCONTRASTW that pvParam points at; cbSize and uiParam are its size, as
    // Microsoft asks. Only dwFlags is read. The scheme name pointer is never read or freed (see `VERIFICATION.md`,
    // sorello-win-shell, K12: the documentation's "free it with LocalFree" is unconfirmed for a get, and freeing a
    // buffer the system owns would corrupt the heap, where not freeing one it gave us leaks a few bytes).
    let contrast_flags = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            size,
            Some((&raw mut contrast).cast::<c_void>()),
            READ_ONLY,
        )
    }
    .ok()
    .map(|()| contrast.dwFlags.0);

    desktop_appearance(animations, contrast_flags)
}

/// Whether the taskbar uses the light theme, read now from the registry: `SystemUsesLightTheme` under
/// `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`. Missing or unreadable is dark (see
/// [`uses_light_taskbar`]).
pub fn light_taskbar() -> bool {
    uses_light_taskbar(&read_value(PERSONALIZE_KEY, LIGHT_THEME_VALUE))
}
