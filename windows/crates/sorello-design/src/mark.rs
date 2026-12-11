//! The Sorello mark (the Mac's ARCHITECTURE.md, section 8, "The mark"): the wave coming to rest, a short row of dots
//! that grow and brighten into the larger aurora dot. The tray icon, setup's welcome and About draw it from here.

use crate::geometry::{Dot, Rect};

/// The white dots, left to right, in the mark's own units: rising from the wave's resting dot towards a full one,
/// an even `GAP` between each pair, so the row reads as one gesture.
pub const ROW: [Dot; 4] = [
    Dot::new(0.0, 0.0, 1.3, 0.5),
    Dot::new(5.05, 0.0, 1.75, 0.67),
    Dot::new(11.0, 0.0, 2.2, 0.84),
    Dot::new(17.85, 0.0, 2.65, 1.0),
];
/// The gap between neighbouring white dots, edge to edge, in the mark's units.
pub const GAP: f64 = 2.0;
/// The aurora dot the row rises into: the wave's aurora dot at its fullest, a little further off, as the wave leaves
/// room before it.
pub const ACCENT: Dot = Dot::new(26.5, 0.0, 3.4, 1.0);

/// The heaviest `weight` taken.
const HEAVIEST: f64 = 100.0;

/// The mark fitted into a box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FittedMark {
    /// The white dots, in the box's coordinates.
    pub row: [Dot; 4],
    /// The aurora dot, in the box's coordinates.
    pub accent: Dot,
    /// The mark's units to the box's DIPs.
    pub scale: f64,
}

/// The mark as large as fits in `area`, undistorted, its ink centred both ways and filling the box along one side.
/// `weight` enlarges every dot about its centre (1 is the mark's own; not a positive finite number is 1, and above
/// 100 is 100): at the tray's size heavier dots keep the row from reading as dust. A box with no room gives a mark
/// of no size at its centre.
pub fn fitted(area: Rect, weight: f64) -> FittedMark {
    let weight = if weight.is_finite() && weight > 0.0 {
        weight.min(HEAVIEST)
    } else {
        1.0
    };
    let area = area.sane();
    let dots = ROW.iter().chain([&ACCENT]);
    let min_x = dots
        .clone()
        .map(|d| d.centre.x - d.radius * weight)
        .fold(f64::MAX, f64::min);
    let max_x = dots
        .clone()
        .map(|d| d.centre.x + d.radius * weight)
        .fold(f64::MIN, f64::max);
    let min_y = dots
        .clone()
        .map(|d| d.centre.y - d.radius * weight)
        .fold(f64::MAX, f64::min);
    let max_y = dots
        .map(|d| d.centre.y + d.radius * weight)
        .fold(f64::MIN, f64::max);
    let (ink_width, ink_height) = (max_x - min_x, max_y - min_y);
    let scale = (area.width / ink_width)
        .min(area.height / ink_height)
        .max(0.0);
    let origin_x = area.mid_x() - (min_x + ink_width / 2.0) * scale;
    let origin_y = area.mid_y() - (min_y + ink_height / 2.0) * scale;
    let place = |dot: &Dot| {
        Dot::new(
            origin_x + dot.centre.x * scale,
            origin_y + dot.centre.y * scale,
            dot.radius * weight * scale,
            dot.brightness,
        )
    };
    FittedMark {
        row: ROW.each_ref().map(place),
        accent: place(&ACCENT),
        scale,
    }
}
