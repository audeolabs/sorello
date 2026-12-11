//! The main window: its value from the facts, and what its actions ask for, one module per section. Each section's
//! module has two pure functions, `value(&Facts) -> <Name>Value` and `effects(&Facts, <Name>Action) -> Vec<Effect>`;
//! this module only puts them together.

mod about;
mod dictionary;
mod general;
mod rules;
mod run_log;
mod shortcuts;

use sorello_ui::main_window::{MainAction, MainValue};

#[cfg(test)]
pub(crate) use about::NO_NOTICES;
pub(crate) use about::Notices;
pub(crate) use run_log::words;
pub(crate) use shortcuts::recorder;

use crate::effects::Effect;
use crate::facts::Facts;

/// Everything the main window shows.
pub(crate) fn main_value(facts: &Facts) -> MainValue {
    MainValue {
        status: facts.status,
        general: general::value(facts),
        shortcuts: shortcuts::value(facts),
        dictionary: dictionary::value(facts),
        rules: rules::value(facts),
        run_log: run_log::value(facts),
        about: about::value(facts),
    }
}

/// What an action in the main window asks for, by section.
pub(crate) fn main_effects(facts: &Facts, action: MainAction) -> Vec<Effect> {
    match action {
        MainAction::General(action) => general::effects(facts, action),
        MainAction::Shortcuts(action) => shortcuts::effects(facts, action),
        MainAction::Dictionary(action) => dictionary::effects(facts, action),
        MainAction::Rules(action) => rules::effects(facts, action),
        MainAction::RunLog(action) => run_log::effects(facts, action),
        MainAction::About(action) => about::effects(facts, action),
    }
}
