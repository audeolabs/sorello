//! The desktop's look, as the pill and the tray icon need it (ruling A4): the monitor of the window in front with its
//! work area and scale, whether Windows' animation effects are off, whether a contrast theme is on, and whether the
//! taskbar is light. The Win32 half reads raw facts; this module turns them into what the app draws with.

use crate::login::RegistryValue;

/// `REG_DWORD`, from `winnt.h`: a 32-bit number stored little-endian.
pub const REG_DWORD: u32 = 4;

/// The DPI Windows calls 100 %: one DIP is one physical pixel at it.
pub const BASE_DPI: u32 = 96;

/// The largest scale given out, as `sorello-design`'s `Display` takes it: a larger one is taken as this.
pub const MAX_SCALE: f64 = 64.0;

/// A rectangle in physical pixels of the virtual screen, edges as a Win32 `RECT` gives them: `right` and `bottom`
/// are one past the last pixel. Left of and above the primary monitor, coordinates are negative.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PixelRect {
    /// The left edge.
    pub left: i32,
    /// The top edge.
    pub top: i32,
    /// One past the right edge.
    pub right: i32,
    /// One past the bottom edge.
    pub bottom: i32,
}

/// One monitor as Windows reports it: its work area in physical pixels and its effective DPI.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DisplayReading {
    /// The monitor less the taskbar and docked bars (`MONITORINFO.rcWork`).
    pub work_area: PixelRect,
    /// The effective DPI (`GetDpiForMonitor(MDT_EFFECTIVE_DPI)`): 96 at 100 %, 144 at 150 %.
    pub dpi: u32,
}

/// A rectangle in DIPs.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct DipRect {
    /// The left edge.
    pub x: f64,
    /// The top edge.
    pub y: f64,
    /// Across, never negative.
    pub width: f64,
    /// Down, never negative.
    pub height: f64,
}

/// A monitor in the coordinates the pill's geometry answers in (ruling U6).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct DesktopDisplay {
    /// The work area in DIPs, in coordinates where the monitor's physical pixel `n` is at `n / scale`, so multiplying
    /// a coordinate by `scale` gives back a physical pixel of the virtual screen.
    pub work_area: DipRect,
    /// Physical pixels per DIP: the DPI over 96, at least `1 / 96` and at most [`MAX_SCALE`]. A DPI of 0 is taken
    /// as 96.
    pub scale: f64,
}

/// `reading` in DIPs. The scale is the DPI over 96, with `sorello-design`'s clamp applied first (a DPI of 0 is 100 %,
/// a scale above [`MAX_SCALE`] is [`MAX_SCALE`]), and the work area is divided by that same scale, so the work area and
/// the scale always agree. A rectangle whose right or bottom edge is before its left or top edge has no width or
/// height.
pub fn display(reading: &DisplayReading) -> DesktopDisplay {
    let scale = if reading.dpi == 0 {
        1.0
    } else {
        (f64::from(reading.dpi) / f64::from(BASE_DPI)).min(MAX_SCALE)
    };
    let area = reading.work_area;
    let extent = |from: i32, to: i32| (i64::from(to) - i64::from(from)).max(0) as f64;
    DesktopDisplay {
        work_area: DipRect {
            x: f64::from(area.left) / scale,
            y: f64::from(area.top) / scale,
            width: extent(area.left, area.right) / scale,
            height: extent(area.top, area.bottom) / scale,
        },
        scale,
    }
}

/// What the system asks of the pill's look.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct DesktopAppearance {
    /// Windows' animation effects are off (Settings > Accessibility > Visual effects).
    pub reduce_motion: bool,
    /// A contrast theme is on.
    pub high_contrast: bool,
}

/// `HCF_HIGHCONTRASTON`, from `winuser.h`: the bit of `HIGHCONTRAST.dwFlags` that says a contrast theme is on.
pub const HCF_HIGHCONTRASTON: u32 = 0x0000_0001;

/// The appearance from two readings: `animations` is `SPI_GETCLIENTAREAANIMATION`'s answer (true when animations
/// are on), `contrast_flags` is `SPI_GETHIGHCONTRAST`'s `dwFlags`; `None` is a reading that failed. A failed reading
/// counts as the setting's default (animations on, no contrast theme), which is what Windows ships with.
pub fn desktop_appearance(
    animations: Option<bool>,
    contrast_flags: Option<u32>,
) -> DesktopAppearance {
    DesktopAppearance {
        reduce_motion: animations == Some(false),
        high_contrast: contrast_flags.is_some_and(|flags| flags & HCF_HIGHCONTRASTON != 0),
    }
}

/// Whether the taskbar is light, from the `SystemUsesLightTheme` value under
/// `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`. Light only when it is a `REG_DWORD` other
/// than 0. Missing (as before Windows 10 1903, whose taskbar is always dark), unreadable, or of another type or size
/// is dark.
pub fn uses_light_taskbar(value: &RegistryValue) -> bool {
    match value {
        RegistryValue::Present { kind, data } if *kind == REG_DWORD => {
            <[u8; 4]>::try_from(data.as_slice()).is_ok_and(|bytes| u32::from_le_bytes(bytes) != 0)
        }
        _ => false,
    }
}
