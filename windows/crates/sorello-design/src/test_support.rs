//! Displays and checks the unit tests share.
#![allow(dead_code)]

use crate::pill::{Display, PillForm, PillLayout, Regions};
use crate::{Rect, Size};

/// A display whose work area is `width` by `height` physical pixels at (`x`, `y`) physical pixels, at `scale`, as
/// Windows reports it and the overlay converts it to DIPs.
pub(crate) fn display(x: f64, y: f64, width: f64, height: f64, scale: f64) -> Display {
    Display {
        work_area: Rect::new(x / scale, y / scale, width / scale, height / scale),
        scale,
    }
}

/// A 3472 by 2266 pixel laptop at 200 % whose work area starts 90 pixels down (a taskbar at the top): its work
/// area is the Mac's 2026 MacBook Pro screen below its 45 pt menu bar, so the pill must be the Mac's to the pixel.
pub(crate) fn top_taskbar_2x() -> Display {
    display(0.0, 90.0, 3472.0, 2176.0, 2.0)
}

/// 1920 by 1080 at 125 %, a 48 pixel taskbar at the bottom.
pub(crate) fn laptop_125() -> Display {
    display(0.0, 0.0, 1920.0, 1032.0, 1.25)
}

/// A second monitor at 100 %, left of the primary one, so its coordinates are negative.
pub(crate) fn left_monitor_100() -> Display {
    display(-1920.0, 0.0, 1920.0, 1040.0, 1.0)
}

/// 2560 by 1440 at 150 %, right of a 1920 pixel primary.
pub(crate) fn right_monitor_150() -> Display {
    display(1920.0, 0.0, 2560.0, 1392.0, 1.5)
}

/// 4K at 175 %, a taskbar at the top.
pub(crate) fn top_taskbar_175() -> Display {
    display(0.0, 84.0, 3840.0, 2076.0, 1.75)
}

/// A custom 110 % scale, where few lengths are whole pixels.
pub(crate) fn custom_110() -> Display {
    display(0.0, 0.0, 1000.0, 700.0, 1.1)
}

/// Another 200 % monitor, beside the first.
pub(crate) fn second_2x() -> Display {
    display(3472.0, 0.0, 2560.0, 1400.0, 2.0)
}

/// Narrow work areas: the pill must shrink to stay on them.
pub(crate) fn narrow_2x() -> Display {
    display(0.0, 80.0, 560.0, 920.0, 2.0)
}

pub(crate) fn narrow_100() -> Display {
    display(0.0, 24.0, 200.0, 376.0, 1.0)
}

pub(crate) fn displays() -> Vec<Display> {
    vec![
        top_taskbar_2x(),
        laptop_125(),
        left_monitor_100(),
        right_monitor_150(),
        top_taskbar_175(),
        custom_110(),
        second_2x(),
        narrow_2x(),
        narrow_100(),
    ]
}

pub(crate) fn forms() -> Vec<PillForm> {
    vec![
        PillForm::Listening {
            trailing: 30.0,
            cancel: false,
        },
        PillForm::Listening {
            trailing: 34.5,
            cancel: false,
        },
        PillForm::Listening {
            trailing: 52.0,
            cancel: true,
        },
        PillForm::Listening {
            trailing: 300.0,
            cancel: true,
        },
        PillForm::Waiting { trailing: None },
        PillForm::Waiting {
            trailing: Some(104.3),
        },
        PillForm::Notice(Size::new(260.7, 58.2)),
        PillForm::Notice(Size::new(4000.0, 20.0)),
        PillForm::Notice(Size::new(10.0, 10.0)),
    ]
}

/// Every edge on a whole physical pixel at `scale`.
pub(crate) fn on_pixels(rect: Rect, scale: f64) -> bool {
    [rect.min_x(), rect.min_y(), rect.max_x(), rect.max_y()]
        .iter()
        .all(|v| {
            let scaled = v * scale;
            (scaled - scaled.round()).abs() < 1e-6
        })
}

pub(crate) fn contains(outer: Rect, inner: Rect) -> bool {
    inner.min_x() >= outer.min_x() - 1e-9
        && inner.max_x() <= outer.max_x() + 1e-9
        && inner.min_y() >= outer.min_y() - 1e-9
        && inner.max_y() <= outer.max_y() + 1e-9
}

/// The top of the work area on the pixel grid: nothing of the pill is drawn above it.
pub(crate) fn foot(display: &Display) -> f64 {
    (display.work_area.y * display.scale - 1e-6).ceil() / display.scale
}

/// A layout's regions as (row, trailing, cancel, card).
pub(crate) fn parts(
    layout: &PillLayout,
) -> (Option<Rect>, Option<Rect>, Option<Rect>, Option<Rect>) {
    match layout.regions {
        Regions::Capsule {
            row,
            trailing,
            cancel,
        } => (Some(row), trailing, cancel, None),
        Regions::Card { content } => (None, None, None, Some(content)),
    }
}
