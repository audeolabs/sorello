//! Small geometry values in device-independent pixels (DIPs), origin at the top left, y down.

/// The furthest from the origin any coordinate or length is taken to be, in DIPs: far beyond any display, and small
/// enough that sums and squares of such values stay finite.
pub(crate) const LIMIT: f64 = 1e9;

/// `value` as a coordinate or length the arithmetic can trust: within `±LIMIT`, and 0 if it is not finite.
pub(crate) fn coordinate(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(-LIMIT, LIMIT)
    } else {
        0.0
    }
}

/// A length that cannot be negative: `coordinate`, and nothing below 0.
pub(crate) fn length(value: f64) -> f64 {
    coordinate(value).max(0.0)
}

/// A point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    /// Rightward.
    pub x: f64,
    /// Downward.
    pub y: f64,
}

impl Point {
    /// The point at (`x`, `y`).
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// A width and a height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    /// Across.
    pub width: f64,
    /// Down.
    pub height: f64,
}

impl Size {
    /// A `width` by `height` size.
    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }
}

/// A rectangle: its top left corner and its size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// The left edge.
    pub x: f64,
    /// The top edge.
    pub y: f64,
    /// Across, from the left edge.
    pub width: f64,
    /// Down, from the top edge.
    pub height: f64,
}

impl Rect {
    /// The `width` by `height` rectangle whose top left corner is (`x`, `y`).
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The left edge.
    pub fn min_x(&self) -> f64 {
        self.x
    }

    /// The right edge.
    pub fn max_x(&self) -> f64 {
        self.x + self.width
    }

    /// The top edge.
    pub fn min_y(&self) -> f64 {
        self.y
    }

    /// The bottom edge.
    pub fn max_y(&self) -> f64 {
        self.y + self.height
    }

    /// Halfway across.
    pub fn mid_x(&self) -> f64 {
        self.x + self.width / 2.0
    }

    /// Halfway down.
    pub fn mid_y(&self) -> f64 {
        self.y + self.height / 2.0
    }

    /// This rectangle with every edge a coordinate the arithmetic can trust (see `coordinate`), and no negative
    /// size.
    pub(crate) fn sane(self) -> Self {
        Self::new(
            coordinate(self.x),
            coordinate(self.y),
            length(self.width),
            length(self.height),
        )
    }
}

/// A circle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Circle {
    /// Its centre.
    pub centre: Point,
    /// From its centre to its edge.
    pub radius: f64,
}

/// One round dot to draw: where, how large, and how bright, from 0 (unlit) to 1. The wave, the shimmer and the mark
/// are rows of these; the caller fills each as a circle in its colour at `brightness` opacity.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dot {
    /// Its centre.
    pub centre: Point,
    /// From its centre to its edge.
    pub radius: f64,
    /// Its opacity, 0 to 1.
    pub brightness: f64,
}

impl Dot {
    pub(crate) const fn new(x: f64, y: f64, radius: f64, brightness: f64) -> Self {
        Self {
            centre: Point::new(x, y),
            radius,
            brightness,
        }
    }
}

/// A display's grid of physical pixels: values rounded to whole pixels at its scale.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Grid {
    scale: f64,
}

impl Grid {
    /// The largest scale taken: Windows allows 500 %, and far larger would overflow the arithmetic.
    const MAX_SCALE: f64 = 64.0;

    /// The grid at `scale` physical pixels per DIP; a scale that is not a positive finite number is 1, and one
    /// above 64 is 64.
    pub(crate) fn new(scale: f64) -> Self {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale.min(Self::MAX_SCALE)
        } else {
            1.0
        };
        Self { scale }
    }

    /// The nearest whole pixel, halves away from zero.
    pub(crate) fn round(self, value: f64) -> f64 {
        (value * self.scale).round() / self.scale
    }

    /// The whole pixel at or below, forgiving the last bits of a value that is meant to be on one.
    pub(crate) fn down(self, value: f64) -> f64 {
        (value * self.scale + 1e-6).floor() / self.scale
    }

    /// The whole pixel at or above, forgiving the last bits of a value that is meant to be on one.
    pub(crate) fn up(self, value: f64) -> f64 {
        (value * self.scale - 1e-6).ceil() / self.scale
    }
}
