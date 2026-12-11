//! Sorello's views, drawn with Rune: the pill, the main window and its screens, setup, and the tray menu's rows.
//!
//! This crate draws values and reports actions (ruling U13). It holds no thread, does no I/O and has no handle to
//! the app: `sorello-app` builds every value from the session, the engine, storage and the adapters, replaces it
//! whole through Rune's handles, and receives what the user did on a channel it gave. No type of those crates is
//! named here.
//!
//! - [`pill`]: the pill's overlay state, its poll and view, its control windows and the level feed.
//! - [`main_window`]: the main window's state, its frame (sidebar and page) and its value and action types.
//! - [`screens`]: one module per screen of the main window, each a value, an action enum and a view.
//! - [`components`]: the pieces every screen is made of. A screen uses these, not Rune's primitives, for anything
//!   they cover, so the screens look like one app.
//! - [`status`]: the app's state as every screen reads it, and its one-line summary.
//! - [`theme`], [`glyph`], [`strings`]: colours, type and lengths; the glyph set; every user-visible string.
#![forbid(unsafe_code)]

pub mod components;
pub mod glyph;
pub mod keys;
pub mod main_window;
pub mod pill;
pub mod run_log_time;
pub mod screens;
pub mod setup;
pub mod status;
pub mod strings;
pub mod theme;
pub mod tray;
