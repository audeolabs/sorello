//! One module per section of the main window. Each holds the section's value (`<Name>Value`), what the user can
//! do there (`<Name>Action`), what it keeps for itself while the window is open (`Local`), and its page,
//! `view(&MainWindow) -> El`. [`general`] is the pattern the others follow.

pub mod about;
pub mod dictionary;
pub mod general;
pub mod rules;
pub mod run_log;
pub mod shortcuts;
