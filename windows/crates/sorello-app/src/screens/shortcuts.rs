//! Shortcuts: the three recorders, what a double tap starts, and the prompt tag.
//!
//! A recorder shows the stored keys, so a refusal under it explains the keys it shows; the hook may meanwhile run
//! on the fallback (`InvalidBindings::fallback`). Keys are recorded by the shortcuts adapter's own recorder
//! (ruling U14): Record arms it, and what it reads arrives as `AppEvent::Recorded`, which `perform` checks and
//! saves. A recorder action for one that is not listening (the main window cancels every listening recorder when
//! Shortcuts stops being shown, after the hook may already have answered) asks for nothing.

use sorello_core::bindings::{ShortcutAction, ShortcutBinding};
use sorello_ui::screens::shortcuts::{
    DoubleTap, Recorder, Refusal, ShortcutKind, ShortcutsAction, ShortcutsValue,
};
use sorello_win_shortcuts::BindingProblem;

use crate::effects::{Effect, KeyboardOp, SettingsChange};
use crate::facts::Facts;
use crate::keys::combo;

/// What Shortcuts shows.
pub(crate) fn value(facts: &Facts) -> ShortcutsValue {
    let recorder = |kind| recorder(facts, kind);
    ShortcutsValue {
        hold: recorder(ShortcutKind::HoldToTalk),
        toggle: recorder(ShortcutKind::TapToToggle),
        paste_again: recorder(ShortcutKind::PasteAgain),
        default_hold: combo(ShortcutBinding::HOLD_TO_TALK_DEFAULT, facts.layout),
        double_tap: match facts.settings.double_tap {
            sorello_core::DoubleTap::HandsFree => DoubleTap::HandsFree,
            sorello_core::DoubleTap::Prompt => DoubleTap::Prompt,
            sorello_core::DoubleTap::Off => DoubleTap::Off,
        },
        prompt_tag: facts.settings.prompt_tag.clone(),
    }
}

/// What an action on Shortcuts asks for.
pub(crate) fn effects(facts: &Facts, action: ShortcutsAction) -> Vec<Effect> {
    match action {
        // Arming the recorder already listening would have the hook answer the first arming `Cancelled`, which
        // would disarm the second.
        ShortcutsAction::Record(kind) if facts.recording == Some(shortcut(kind)) => Vec::new(),
        // Arming another replaces the one listening: the hook answers it `Cancelled`, for an action no longer
        // armed.
        ShortcutsAction::Record(kind) => {
            vec![Effect::Keyboard(KeyboardOp::Record(shortcut(kind)))]
        }
        ShortcutsAction::CancelRecording(kind) if facts.recording == Some(shortcut(kind)) => {
            vec![Effect::Keyboard(KeyboardOp::CancelRecording)]
        }
        ShortcutsAction::CancelRecording(_) => Vec::new(),
        ShortcutsAction::Clear(kind) => {
            let action = shortcut(kind);
            // Keys read after the Clear must not undo it.
            let cancel = (facts.recording == Some(action))
                .then_some(Effect::Keyboard(KeyboardOp::CancelRecording));
            cancel
                .into_iter()
                .chain([Effect::Keyboard(KeyboardOp::SetBinding(action, None))])
                .collect()
        }
        ShortcutsAction::SetDoubleTap(choice) => {
            vec![Effect::Settings(SettingsChange::DoubleTap(match choice {
                DoubleTap::HandsFree => sorello_core::DoubleTap::HandsFree,
                DoubleTap::Prompt => sorello_core::DoubleTap::Prompt,
                DoubleTap::Off => sorello_core::DoubleTap::Off,
            }))]
        }
    }
}

/// One action's recorder: listening while the hook reads keys for it, otherwise its stored keys and why keys were
/// refused, the keys just recorded first, then the stored ones. Setup's Hold to Talk recorder is this one, so the
/// two windows cannot draw it differently.
pub(crate) fn recorder(facts: &Facts, kind: ShortcutKind) -> Recorder {
    let action = shortcut(kind);
    if facts.recording == Some(action) {
        return Recorder::Listening;
    }
    let just_refused = facts
        .drafts
        .shortcut_refusal
        .filter(|(refused, _)| *refused == action)
        .map(|(_, problem)| problem);
    let stored_refused = facts
        .binding_problems
        .and_then(|invalid| invalid.problem(action));
    Recorder::Idle {
        keys: facts
            .settings
            .shortcuts
            .binding(action)
            .map(|binding| combo(binding, facts.layout)),
        refusal: just_refused.or(stored_refused).map(refusal),
    }
}

fn refusal(problem: BindingProblem) -> Refusal {
    match problem {
        BindingProblem::UnknownKey | BindingProblem::ModifierAsKey => Refusal::Unusable,
        BindingProblem::Escape => Refusal::Escape,
        BindingProblem::TypingKey => Refusal::TypingKey,
        BindingProblem::Reserved(_) => Refusal::Reserved,
        BindingProblem::UsedBy(other) => Refusal::UsedBy(kind(other)),
    }
}

fn shortcut(kind: ShortcutKind) -> ShortcutAction {
    match kind {
        ShortcutKind::HoldToTalk => ShortcutAction::HoldToTalk,
        ShortcutKind::TapToToggle => ShortcutAction::TapToToggle,
        ShortcutKind::PasteAgain => ShortcutAction::PasteAgain,
    }
}

fn kind(action: ShortcutAction) -> ShortcutKind {
    match action {
        ShortcutAction::HoldToTalk => ShortcutKind::HoldToTalk,
        ShortcutAction::TapToToggle => ShortcutKind::TapToToggle,
        ShortcutAction::PasteAgain => ShortcutKind::PasteAgain,
    }
}
