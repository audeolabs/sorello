//! The desktop's look as `sorello-win-shell` reads it, in the values the pill and the tray icon take.

use sorello_design::Rect;
use sorello_design::pill::Display;
use sorello_ui::pill::Appearance;
use sorello_win_shell::{appearance, display, foreground_display, light_taskbar};

use crate::platform::Look;

/// Reads everything again each time it is asked.
pub(super) struct WindowsLook;

impl Look for WindowsLook {
    fn display(&self) -> Option<Display> {
        let shown = display(&foreground_display()?);
        let area = shown.work_area;
        Some(Display {
            work_area: Rect::new(area.x, area.y, area.width, area.height),
            scale: shown.scale,
        })
    }

    fn appearance(&self) -> Appearance {
        let read = appearance();
        Appearance {
            reduce_motion: read.reduce_motion,
            high_contrast: read.high_contrast,
        }
    }

    fn light_taskbar(&self) -> bool {
        light_taskbar()
    }
}
