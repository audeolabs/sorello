//! Rules: the text-rule switches and the voice macros (ruling U2).
//!
//! A switch is a settings change and a save is a macro change; `perform_all` passes the new text rules to the
//! session once after either, so a dictation started afterwards uses them and one already started keeps its own.
//! The editor's problem is what the macro store would refuse about its fields as they stand (ruling A21), unless the
//! last save was refused, which is said until the fields change. A refused switch or Delete leaves the screen as it
//! was (A23).

use sorello_persistence::{MacroError, MacroId, MacroRefusal};
use sorello_ui::screens::rules::{
    MacroEditor, MacroId as UiMacroId, MacroProblem, MacroRow, RulesAction, RulesValue,
};

use crate::effects::{DraftChange, Effect, MacroOp, SettingsChange};
use crate::facts::{Facts, MacroDraft};

/// What Rules shows.
pub(crate) fn value(facts: &Facts) -> RulesValue {
    let settings = facts.settings;
    RulesValue {
        numbers: settings.spoken_numbers,
        delimiters: settings.spoken_delimiters,
        press_enter: settings.press_enter_command,
        macros: facts
            .macros
            .iter()
            .map(|m| MacroRow {
                id: ui_id(m.id()),
                phrase: m.command().to_owned(),
                text: m.text().to_owned(),
            })
            .collect(),
        editor: facts.drafts.macro_editor.as_ref().map(|draft| MacroEditor {
            editing: draft.editing.map(ui_id),
            phrase: draft.phrase.clone(),
            text: draft.text.clone(),
            problem: facts
                .drafts
                .macro_refusal
                .map(problem)
                .or(facts.macro_problem.map(refused)),
        }),
    }
}

/// What an action on Rules asks for.
pub(crate) fn effects(facts: &Facts, action: RulesAction) -> Vec<Effect> {
    let editor = facts.drafts.macro_editor.as_ref();
    match action {
        RulesAction::SetNumbers(on) => vec![Effect::Settings(SettingsChange::SpokenNumbers(on))],
        RulesAction::SetDelimiters(on) => {
            vec![Effect::Settings(SettingsChange::SpokenDelimiters(on))]
        }
        RulesAction::SetPressEnter(on) => {
            vec![Effect::Settings(SettingsChange::PressEnterCommand(on))]
        }
        RulesAction::OpenEditor(None) => vec![open(MacroDraft {
            editing: None,
            phrase: String::new(),
            text: String::new(),
        })],
        RulesAction::OpenEditor(Some(id)) => {
            let id = MacroId::new(id.0);
            match facts.macros.iter().find(|m| m.id() == id) {
                Some(found) => vec![open(MacroDraft {
                    editing: Some(id),
                    phrase: found.command().to_owned(),
                    text: found.text().to_owned(),
                })],
                // A row on a screen drawn before the macro was deleted.
                None => Vec::new(),
            }
        }
        RulesAction::EditDraft { phrase, text } => match editor {
            Some(draft) => vec![open(MacroDraft {
                editing: draft.editing,
                phrase,
                text,
            })],
            None => Vec::new(),
        },
        RulesAction::Save => match editor {
            Some(draft) => {
                let (command, text) = (draft.phrase.clone(), draft.text.clone());
                let op = match draft.editing {
                    None => MacroOp::Add { command, text },
                    Some(id) => MacroOp::Update { id, command, text },
                };
                // A refused save ends the list, so the editor stays open with the reason.
                vec![
                    Effect::Macro(op),
                    Effect::Draft(DraftChange::MacroEditor(None)),
                ]
            }
            None => Vec::new(),
        },
        RulesAction::CloseEditor => vec![Effect::Draft(DraftChange::MacroEditor(None))],
        RulesAction::Delete(id) => vec![Effect::Macro(MacroOp::Delete(MacroId::new(id.0)))],
    }
}

fn open(draft: MacroDraft) -> Effect {
    Effect::Draft(DraftChange::MacroEditor(Some(draft)))
}

fn ui_id(id: MacroId) -> UiMacroId {
    UiMacroId(id.get())
}

/// How the editor says why a save was not made.
fn problem(error: MacroError) -> MacroProblem {
    match error {
        MacroError::Refused(refusal) => refused(refusal),
        MacroError::NotSaved => MacroProblem::NotSaved,
    }
}

/// How the editor says why its fields would be refused, or were.
fn refused(refusal: MacroRefusal) -> MacroProblem {
    match refusal {
        MacroRefusal::EmptyCommand => MacroProblem::EmptyPhrase,
        MacroRefusal::CommandTooLong(limit) => MacroProblem::PhraseTooLong(limit),
        MacroRefusal::TextTooLong(limit) => MacroProblem::TextTooLong(limit),
        MacroRefusal::DuplicateCommand => MacroProblem::DuplicatePhrase,
        MacroRefusal::Full(limit) => MacroProblem::Full(limit),
        // The macro being edited was deleted meanwhile; the edit cannot be saved.
        MacroRefusal::NotFound => MacroProblem::NotSaved,
    }
}
