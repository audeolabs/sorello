//! What every window is drawn from: one borrowed view of the app thread's state, built afresh for each event and
//! read by the pure value and effect functions of each window (`screens`, `setup`, `tray`). Nothing here is stored
//! twice: each field borrows, or copies, the one value its owner keeps.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::SystemTime;

use sorello_core::bindings::ShortcutAction;
use sorello_dictionary::{
    App, AppId, ChangeError, Dictionary, Edit, EditRefusal, STRENGTH_PRESETS,
};
use sorello_persistence::{
    LogEntry, LogEntryId, Macro, MacroError, MacroId, MacroRefusal, Settings,
};
use sorello_ui::screens::about::NoticeId;
use sorello_ui::screens::dictionary::{AppId as UiAppId, StrengthPreset};
use sorello_ui::setup::{SetupStep, SetupSteps};
use sorello_ui::status::AppStatus;
use sorello_win_capture::InputDevice;
use sorello_win_shell::{Identity, LoginItemState};
use sorello_win_shortcuts::{BindingProblem, InvalidBindings};

use crate::keys::KeyboardLayout;
use crate::screens::Notices;

/// Everything the windows show, as the app thread holds it at one moment. Built by `AppState::facts`; a window's
/// value is a pure function of it, and so is what a window's action asks for.
pub(crate) struct Facts<'a> {
    /// The settings, as stored.
    pub settings: &'a Settings,
    /// The voice macros, in the user's order, as stored.
    pub macros: &'a [Macro],
    /// The dictionary, as stored.
    pub dictionary: Arc<Dictionary>,
    /// Whether the dictionary can change now (it needs the model's vocabulary).
    pub can_edit: bool,
    /// Apps seen in front while dictating during this run, newest first, without repeats, at most 32. Kept in
    /// memory only, for the Dictionary's app menus.
    pub seen_apps: &'a [App],
    /// What the dictionary would refuse about adding the word draft as it stands ([`WordDraft::save`]), asked of the
    /// store as it stands each time the facts are built (ruling A21). `NoVocabulary` while it cannot change at all.
    pub word_problem: Option<EditRefusal>,
    /// What the macro store would refuse about saving the open editor as it stands, asked likewise; `None` with no
    /// editor open.
    pub macro_problem: Option<MacroRefusal>,
    /// The Run Log's entries, newest first, as its writer last reported them.
    pub run_log: &'a [LogEntry],
    /// The app's state line.
    pub status: AppStatus,
    /// The microphones, in the picker's order, as the platform last listed them.
    pub microphones: &'a [InputDevice],
    /// Launch at login, as Windows last said (read at start, when a window comes forward, and after each change).
    pub login: LoginItemState,
    /// Whether the session remembers a text for Paste Again (and Copy Last Dictation).
    pub has_remembered_text: bool,
    /// The keyboard layout as the UI thread last read it: key names for every value that shows a binding, and the
    /// lock key bindings are checked against (ruling A12).
    pub layout: &'a KeyboardLayout,
    /// Why the stored bindings were refused, per action, when they were; the hook then runs on their fallback.
    pub binding_problems: Option<InvalidBindings>,
    /// The action whose new keys the shortcut hook is reading, if a recorder is armed.
    pub recording: Option<ShortcutAction>,
    /// Whether the keyboard hook has been started.
    pub keyboard_started: bool,
    /// What the windows hold in progress.
    pub drafts: &'a Drafts,
    /// The time now, for the Run Log's "5 min ago" (ruling U1).
    pub now: SystemTime,
    /// The local time's offset from UTC in seconds, as the UI thread read it when a window last came forward.
    pub utc_offset: i32,
    /// Which build this is: its display name ("Sorello", "Sorello Dev").
    pub identity: &'static Identity,
    /// Sorello's version ("0.0.1").
    pub version: &'a str,
    /// The pinned model's name (`kea-b-0.1`).
    pub model_name: &'a str,
    /// Whether the model store's marker says the model is installed (the download's state), whatever the engine has
    /// said of it yet: setup opened before the engine answers still knows a model the store lacks is missing.
    pub model_installed: bool,
    /// The notices file, cut once when the app started (About, ruling A14).
    pub notices: &'a Notices,
}

#[cfg(test)]
impl<'a> Facts<'a> {
    /// Facts for a unit test: `settings`, `drafts` and `status` as given, and the rest empty or off: no macros, an
    /// empty dictionary that cannot change, no apps seen and no problems, no Run Log, no microphones, launch at login
    /// off, no text remembered, a layout that names no key, no binding problems, no recorder armed and no keyboard
    /// hook started, the epoch in
    /// UTC, the development build of version 0.0.1 with the pinned model's name, the model installed unless `status`
    /// says it is missing or damaged, and no notices. A test sets the fields it is
    /// about on what this returns (`Facts { recording, ..Facts::for_test(..) }`), so a new fact is added here once.
    pub(crate) fn for_test(
        settings: &'a Settings,
        drafts: &'a Drafts,
        status: AppStatus,
    ) -> Facts<'a> {
        Facts {
            settings,
            macros: &[],
            dictionary: Arc::new(Dictionary::new()),
            can_edit: false,
            seen_apps: &[],
            word_problem: None,
            macro_problem: None,
            run_log: &[],
            status,
            microphones: &[],
            login: LoginItemState::Off,
            has_remembered_text: false,
            layout: &crate::keys::UNNAMED,
            binding_problems: None,
            recording: None,
            keyboard_started: false,
            drafts,
            now: SystemTime::UNIX_EPOCH,
            utc_offset: 0,
            identity: Identity::of(sorello_win_shell::Channel::Development),
            version: "0.0.1",
            model_name: "kea-b-0.1",
            model_installed: !matches!(
                status.model,
                sorello_ui::status::ModelStatus::Missing { .. }
                    | sorello_ui::status::ModelStatus::Damaged { .. }
            ),
            notices: &crate::screens::NO_NOTICES,
        }
    }
}

/// What the windows hold in progress: drafts being typed, the last refusal of each kind, the clear's confirmation,
/// setup's place, and the Run Log's retries and playback. One owner (the app thread); changed only by `perform`.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Drafts {
    /// The Dictionary's add card.
    pub word: WordDraft,
    /// Why the last dictionary change was refused. Cleared by the next change made, or the next change to `word`.
    pub dictionary_refusal: Option<ChangeError>,
    /// The macro editor, while one is open.
    pub macro_editor: Option<MacroDraft>,
    /// Why the last macro change was refused. Cleared by the next change made, or the next change to the editor.
    pub macro_refusal: Option<MacroError>,
    /// Why the last keys recorded for an action were refused. Cleared when a recorder is armed again.
    pub shortcut_refusal: Option<(ShortcutAction, BindingProblem)>,
    /// Setup's place, once setup has begun in this run.
    pub setup: Option<SetupDraft>,
    /// Whether the Run Log's Clear All is waiting to be confirmed.
    pub confirming_clear: bool,
    /// The notice About shows in full, while one is shown.
    pub notice: Option<NoticeId>,
    /// The Run Log entries being transcribed again.
    pub retrying: BTreeSet<LogEntryId>,
    /// The playback of a Run Log entry's recording that is playing, or about to.
    pub playing: Option<Playback>,
}

impl Default for Drafts {
    /// Nothing in progress: an empty word at ×1 for every app, no editor, setup not begun.
    fn default() -> Self {
        Drafts {
            word: WordDraft {
                text: String::new(),
                strength: StrengthPreset::X1,
                apps: Vec::new(),
            },
            dictionary_refusal: None,
            macro_editor: None,
            macro_refusal: None,
            shortcut_refusal: None,
            setup: None,
            confirming_clear: false,
            notice: None,
            retrying: BTreeSet::new(),
            playing: None,
        }
    }
}

/// One playback of a Run Log entry's recording: the entry, and the playback's number among this run's. The player
/// reports a playback's end from that playback's own thread, so the end of one stopped can arrive after the same
/// entry is played again; its number keeps it from being taken for the new playback's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Playback {
    /// The entry whose recording plays.
    pub entry: LogEntryId,
    /// Which playback this is.
    pub number: u64,
}

/// The word being added on the Dictionary screen.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct WordDraft {
    /// As typed.
    pub text: String,
    /// The strength it will get; kept after an add.
    pub strength: StrengthPreset,
    /// The apps it will be limited to, in the order chosen; empty: everywhere. Each is registered with the dictionary
    /// when it is chosen.
    pub apps: Vec<UiAppId>,
}

impl WordDraft {
    /// The edit Add makes of this draft, and the one the store is asked about as it is typed: one definition for both.
    pub(crate) fn save(&self) -> Edit {
        Edit::Save {
            text: self.text.clone(),
            strength: preset_strength(self.strength),
            apps: self
                .apps
                .iter()
                .filter_map(|id| AppId::new(&id.0))
                .collect(),
            replacing: None,
        }
    }
}

/// Each strength the screen offers, with the strength the dictionary keeps for it, weakest first: the one table both
/// directions read (a preset saved, a stored strength shown), so the screen's presets and the dictionary's strengths
/// cannot disagree in number or order. The assertion below fails the build when the two lists differ in length.
pub(crate) const PRESETS: [(StrengthPreset, f32); STRENGTH_PRESETS.len()] = {
    let mut table = [(StrengthPreset::X1, 0.0); STRENGTH_PRESETS.len()];
    let mut index = 0;
    while index < table.len() {
        table[index] = (StrengthPreset::ALL[index], STRENGTH_PRESETS[index]);
        index += 1;
    }
    table
};

const _: () = assert!(
    StrengthPreset::ALL.len() == STRENGTH_PRESETS.len(),
    "the screen's strength presets and the dictionary's differ in number"
);

/// The strength a preset saves: the dictionary's own value for it, so the file holds exactly a preset.
pub(crate) fn preset_strength(preset: StrengthPreset) -> f32 {
    PRESETS
        .iter()
        .find(|(offered, _)| *offered == preset)
        // Never taken: the table holds every preset the screen offers (the assertion above).
        .map_or(1.0, |(_, strength)| *strength)
}

/// The macro editor's fields.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct MacroDraft {
    /// The macro edited, or `None` for a new one.
    pub editing: Option<MacroId>,
    /// What is said, as typed.
    pub phrase: String,
    /// What is pasted, as typed.
    pub text: String,
}

/// Where setup is: the optional steps it was opened with, the step showing, and the test field's text.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct SetupDraft {
    /// Decided when setup opens, and kept for that setup.
    pub steps: SetupSteps,
    /// The step showing.
    pub step: SetupStep,
    /// The test field's text, as the window last reported it.
    pub test_text: String,
}
