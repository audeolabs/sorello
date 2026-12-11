//! Every user-visible string Sorello's UI draws or speaks (accessible names included), one file per part of the
//! app, so a translation is added here and nowhere else. The one exception is the pill's notices, whose words
//! `sorello-core` owns (ruling S8) and `sorello-app` passes in. The app's name and version are read from the build
//! and passed in, never written here.
//!
//! Wording follows ui.md, section 9. Straight quotes and apostrophes never reach the screen: they
//! are written as the curly characters.

pub mod about;
pub mod components;
pub mod dictionary;
pub mod general;
pub mod keys;
pub mod main_window;
pub mod pill;
pub mod rules;
pub mod run_log;
pub mod setup;
pub mod shortcuts;
pub mod status;
pub mod tray;
