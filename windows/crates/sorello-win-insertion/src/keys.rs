//! The keys Sorello posts: Ctrl+V and Enter, by virtual key with the layout's scan code.

/// `VK_CONTROL`.
pub const VK_CONTROL: u16 = 0x11;
/// The virtual key `'V'`. Windows apps match Ctrl+V by it, whatever the layout.
pub const VK_V: u16 = 0x56;
/// `VK_RETURN`.
pub const VK_RETURN: u16 = 0x0D;
/// Ctrl's scan code on a US keyboard, used when the layout gives none.
pub const US_SCAN_CONTROL: u16 = 0x1D;
/// V's scan code on a US keyboard, used when the layout gives none.
pub const US_SCAN_V: u16 = 0x2F;
/// Enter's scan code on a US keyboard, used when the layout gives none.
pub const US_SCAN_RETURN: u16 = 0x1C;

/// One key event: a virtual key, its scan code, and whether it is the release. Every stroke Sorello posts carries the
/// injected-event tag (ruling W17).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Stroke {
    /// The virtual key, which decides which key it is.
    pub vk: u16,
    /// The hardware scan code sent with it.
    pub scan: u16,
    /// True for the release.
    pub up: bool,
}

/// The scan code the layout gave (`MapVirtualKeyExW`'s answer), or `us_default` when it gave 0 or something that is
/// not a scan code.
pub fn scan_or(mapped: u32, us_default: u16) -> u16 {
    match u16::try_from(mapped) {
        Ok(0) | Err(_) => us_default,
        Ok(scan) => scan,
    }
}

/// Ctrl down, V down, V up, Ctrl up: posted in one call so nothing is interleaved with them.
pub fn paste_strokes(ctrl_scan: u16, v_scan: u16) -> [Stroke; 4] {
    [
        Stroke {
            vk: VK_CONTROL,
            scan: ctrl_scan,
            up: false,
        },
        Stroke {
            vk: VK_V,
            scan: v_scan,
            up: false,
        },
        Stroke {
            vk: VK_V,
            scan: v_scan,
            up: true,
        },
        Stroke {
            vk: VK_CONTROL,
            scan: ctrl_scan,
            up: true,
        },
    ]
}

/// Enter down, Enter up.
pub fn return_strokes(return_scan: u16) -> [Stroke; 2] {
    [
        Stroke {
            vk: VK_RETURN,
            scan: return_scan,
            up: false,
        },
        Stroke {
            vk: VK_RETURN,
            scan: return_scan,
            up: true,
        },
    ]
}

/// When only the first `inserted` of `strokes` got into the input stream, the releases of the keys those left down,
/// most recent first, so a blocked post never leaves Ctrl held.
pub fn releases_after(strokes: &[Stroke], inserted: usize) -> Vec<Stroke> {
    let mut down: Vec<Stroke> = Vec::new();
    for stroke in strokes.iter().take(inserted) {
        if stroke.up {
            down.retain(|held| held.vk != stroke.vk);
        } else {
            down.push(*stroke);
        }
    }
    down.iter()
        .rev()
        .map(|held| Stroke { up: true, ..*held })
        .collect()
}
