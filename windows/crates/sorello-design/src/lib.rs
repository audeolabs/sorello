//! Sorello's look and motion as numbers (windows/ARCHITECTURE.md, "sorello-design"; the Mac's ARCHITECTURE.md,
//! section 8): the palette, the level meter, the listening wave and the wait's shimmer, the pill's geometry and its
//! notice card, the motion of the body and the cancel bud, and the mark.
//!
//! The pill's view drives one `choreography::PillMotion`: it tells it what the pill should show and hears the voice,
//! and at each frame draws the `PillFrame` it answers. The springs, fades, bud and wave that make a frame are
//! internal.
//!
//! Pure: no clock, no I/O, no UI framework. The UI asks, at each frame time, what to draw and where, and draws
//! exactly that; every animated quantity is a pure function of its inputs and the moment asked about. Lengths are
//! device-independent pixels (DIPs, 1/96 inch), origin at the top left, y down; times are seconds on one monotonic
//! clock the caller keeps. No function panics on any input. A coordinate or length that is not finite is taken as
//! 0, and one beyond a billion DIPs as a billion, so every output promised finite is.

#![forbid(unsafe_code)]

mod geometry;

pub mod bud;
pub mod choreography;
pub mod mark;
pub mod meter;
pub mod motion;
pub mod palette;
pub mod pill;
pub mod wave;

pub use geometry::{Circle, Dot, Point, Rect, Size};

#[cfg(test)]
mod no_panic_tests;
#[cfg(test)]
mod test_support;
