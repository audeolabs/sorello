//! The tray menu: its value from the facts, and what a command asks for.

use sorello_core::bindings::ShortcutAction;
use sorello_ui::main_window::Section;
use sorello_ui::status::Remedy;
use sorello_ui::tray::{TrayCommand, TrayValue};

use crate::app::Window;
use crate::effects::Effect;
use crate::facts::Facts;
use crate::keys::combo;

/// What the tray menu shows: the state line, the three shortcuts' keys, and whether there is a last dictation to
/// copy: exactly when the session remembers a text for Paste Again (ruling A6).
pub(crate) fn tray_value(facts: &Facts) -> TrayValue {
    let keys = |action| {
        facts
            .settings
            .shortcuts
            .binding(action)
            .map(|binding| combo(binding, facts.layout))
    };
    TrayValue {
        app_name: facts.identity.display_name().to_owned(),
        status: facts.status,
        hold: keys(ShortcutAction::HoldToTalk),
        toggle: keys(ShortcutAction::TapToToggle),
        paste_again: keys(ShortcutAction::PasteAgain),
        has_last_dictation: facts.has_remembered_text,
    }
}

/// What a tray command asks for. Retry loads the model again; Download… and Fix… open General, where the download
/// and the microphone's access are; the section rows open their section; Settings… opens the main window where it
/// was; Copy Last Dictation copies the text the session remembers; Quit quits.
pub(crate) fn tray_effects(_facts: &Facts, command: TrayCommand) -> Vec<Effect> {
    let open = |section| vec![Effect::OpenWindow(Window::Main(section))];
    match command {
        TrayCommand::Remedy(Remedy::RetryModel) => vec![Effect::PrepareEngine],
        TrayCommand::Remedy(Remedy::DownloadModel | Remedy::OpenMicrophone) => {
            open(Some(Section::General))
        }
        TrayCommand::OpenShortcuts => open(Some(Section::Shortcuts)),
        TrayCommand::OpenDictionary => open(Some(Section::Dictionary)),
        TrayCommand::OpenRunLog => open(Some(Section::RunLog)),
        TrayCommand::OpenSettings => open(None),
        // A stray pick while disabled finds nothing remembered, and copies nothing.
        TrayCommand::CopyLastDictation => vec![Effect::CopyLastDictation],
        TrayCommand::Quit => vec![Effect::Quit],
    }
}
