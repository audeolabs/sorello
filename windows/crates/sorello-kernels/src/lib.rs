//! The arithmetic of Sorello's speech engine, in tiers that give the same bits.
//!
//! Every kernel here is defined by the engine specifications (`docs/engine/part-1-model-and-front-end.md`,
//! `part-2-encoder.md`, `part-3-decoder.md`) as a fixed sequence of correctly rounded IEEE-754 operations, so its
//! result is one exact value. The scalar code follows that sequence literally and is the reference; it also ships, on
//! every x86-64 machine. The NEON tier must give the same bits as scalar on every input, and the contract tests run
//! every tier this machine has side by side on the same data to prove it.
//!
//! A [`Tier`] is a value the caller passes in. Nothing here reads a global, an environment variable or the clock,
//! starts a thread, or does I/O: the engine divides work among its threads by handing each kernel a part of the
//! output ([`Split`]), and every output element is computed whole by one call, so results never depend on how the
//! work was divided.
//!
//! `unsafe` is allowed only in the files of a SIMD tier (`neon.rs`), where every block says why it is sound.
#![deny(unsafe_code)]

pub mod binary;
pub mod conv;
pub mod dense;
pub mod math;
pub mod norm;
mod tier;
mod view;

pub use tier::Tier;
pub use view::{Matrix, MatrixMut, ShapeError, Split};
