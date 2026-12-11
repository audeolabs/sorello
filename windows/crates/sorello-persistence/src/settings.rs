//! Every setting v0 has, as one value in `settings.json`, and the one place it changes.

use std::path::Path;

use sorello_files::Folder;

use serde_json::{Map, Value, json};
use sorello_core::bindings::{
    Bindings, KeyCode, ModifierChord, ModifierKey, ModifierKeys, Modifiers, ShortcutBinding,
};
use sorello_core::{Diagnostics, DoubleTap, MicrophoneId, SessionSettings};
use sorello_text::{RuleOptions, TextRules};

use crate::diagnostics::PersistenceDiagnostic;
use crate::macros::MacroStore;
use crate::stored::{self, FileState, Format, NotSaved, Opening};

/// Every setting the user has. The screens show it, the session and the text rules read parts of it, and it is
/// stored whole. Any combination of values is a valid one but an unset Hold to Talk, which the store never keeps;
/// [`Settings::default`] is the one statement of the defaults.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// What the user presses for each action. Whether a binding is allowed is the shortcut adapter's decision.
    pub shortcuts: Bindings,
    /// What a double tap of Hold to Talk starts.
    pub double_tap: DoubleTap,
    /// Put before a prompt-style dictation.
    pub prompt_tag: String,
    /// The chosen microphone, or `None` for the system default.
    pub microphone: Option<MicrophoneId>,
    /// Put the user's clipboard back after a paste.
    pub restore_clipboard: bool,
    /// Keep the last dictations and their audio in the Run Log.
    pub keep_run_log: bool,
    /// Write spoken numbers as digits.
    pub spoken_numbers: bool,
    /// Turn spoken pairs such as "quote … end quote" into punctuation.
    pub spoken_delimiters: bool,
    /// A trailing "press enter" presses Enter after the paste.
    pub press_enter_command: bool,
    /// Setup has been finished once. Until it has, a launch opens setup.
    pub setup_completed: bool,
}

impl Default for Settings {
    /// A new installation's settings: Hold to Talk on Left Ctrl + Left Windows and the other shortcuts unset; a
    /// hands-free double tap; the tag `[dictated]`; the system's microphone; the clipboard restored; the Run Log
    /// kept; numbers as digits; spoken delimiters and "press enter" off; setup not yet done.
    fn default() -> Self {
        // What the session reads before anything is configured is the core's to state; only the rest is stated here.
        let SessionSettings {
            double_tap,
            restore_clipboard,
            microphone,
        } = SessionSettings::default();
        Settings {
            shortcuts: Bindings::new(),
            double_tap,
            prompt_tag: "[dictated]".to_owned(),
            microphone,
            restore_clipboard,
            keep_run_log: true,
            spoken_numbers: true,
            spoken_delimiters: false,
            press_enter_command: false,
            setup_completed: false,
        }
    }
}

impl Settings {
    /// The settings the session reads.
    pub fn session_settings(&self) -> SessionSettings {
        SessionSettings {
            double_tap: self.double_tap,
            restore_clipboard: self.restore_clipboard,
            microphone: self.microphone.clone(),
        }
    }

    /// The text rules' switches and tag.
    pub fn rule_options(&self) -> RuleOptions {
        RuleOptions {
            press_enter_command: self.press_enter_command,
            spoken_numbers: self.spoken_numbers,
            spoken_delimiters: self.spoken_delimiters,
            prompt_tag: self.prompt_tag.clone(),
        }
    }
}

/// The text rules `settings` and `macros` say now, frozen: the macros in the user's order. Every dictation, Run Log
/// retry and anything else that runs the rules builds them here, so the same settings always mean the same rules.
pub fn text_rules(settings: &Settings, macros: &MacroStore) -> TextRules {
    TextRules::new(
        &settings.rule_options(),
        macros.macros().iter().map(|m| m.voice_macro()),
    )
}

type Listener = Box<dyn FnMut(&Settings) + Send>;

/// `settings.json` in the directory it is given, and the one place the settings change. Owned by one thread (the
/// composition's); every change is written before it is adopted and announced.
pub struct SettingsStore {
    folder: Folder,
    settings: Settings,
    file: FileState,
    listeners: Vec<Listener>,
    diagnostics: Diagnostics,
}

impl SettingsStore {
    /// The file's name in the data directory.
    pub const FILE_NAME: &str = "settings.json";

    /// Opens the settings in `directory`. Never fails: whatever is there, the app gets settings, and the
    /// [`Opening`] says what was found.
    pub fn open(directory: &Path, diagnostics: Diagnostics) -> (SettingsStore, Opening) {
        let folder = stored::folder(directory);
        let opened = stored::open::<SettingsFile>(&folder);
        record_opening(&diagnostics, &opened.opening, opened.value.reset);
        let store = SettingsStore {
            folder,
            settings: opened.value.settings,
            file: opened.state,
            listeners: Vec::new(),
            diagnostics,
        };
        (store, opened.opening)
    }

    /// The settings now.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Changes the settings: `change` edits a copy, which replaces the settings whole once it is written. Hold to
    /// Talk always has keys: a copy that leaves it unset gives it the default ones. Returns whether anything changed;
    /// a copy equal to the settings is neither written nor announced. A change that cannot
    /// be written is `NotSaved` and changes nothing. If the file could not be opened or moved aside until now, it is
    /// opened again first, and what it holds is adopted (and announced) before `change` applies to it.
    pub fn update(&mut self, change: impl FnOnce(&mut Settings)) -> Result<bool, NotSaved> {
        if self.file == FileState::Protected {
            self.reopen();
        }
        let mut next = self.settings.clone();
        change(&mut next);
        if next.shortcuts.hold_to_talk.is_none() {
            // Hold to Talk always has keys; taking them away gives it its default ones.
            next.shortcuts.hold_to_talk = Settings::default().shortcuts.hold_to_talk;
        }
        if next == self.settings {
            return Ok(false);
        }
        let saved = match self.file {
            FileState::Usable => {
                stored::save::<SettingsFile>(&self.folder, &SettingsFile::of(&next))
            }
            FileState::Protected => Err(NotSaved),
        };
        if saved.is_err() {
            self.diagnostics
                .record(PersistenceDiagnostic::SettingsNotSaved);
            return Err(NotSaved);
        }
        self.adopt(next);
        Ok(true)
    }

    /// Calls `listener` with the whole new value after every change that is saved, on the thread that made it. It is
    /// not called now.
    pub fn subscribe(&mut self, listener: impl FnMut(&Settings) + Send + 'static) {
        self.listeners.push(Box::new(listener));
    }

    fn reopen(&mut self) {
        let opened = stored::open::<SettingsFile>(&self.folder);
        record_opening(&self.diagnostics, &opened.opening, opened.value.reset);
        self.file = opened.state;
        if opened.state == FileState::Usable && opened.value.settings != self.settings {
            self.adopt(opened.value.settings);
        }
    }

    fn adopt(&mut self, settings: Settings) {
        self.settings = settings;
        for listener in &mut self.listeners {
            listener(&self.settings);
        }
    }
}

fn record_opening(diagnostics: &Diagnostics, opening: &Opening, reset: u32) {
    match opening {
        Opening::Unopenable => diagnostics.record(PersistenceDiagnostic::SettingsUnopenable),
        Opening::ReplacedUnreadable { .. } => {
            diagnostics.record(PersistenceDiagnostic::SettingsUnreadable)
        }
        Opening::New | Opening::Loaded => {}
    }
    if reset > 0 {
        diagnostics.record(PersistenceDiagnostic::SettingsValuesReset { count: reset });
    }
}

// MARK: - settings.json, version 1

/// The settings as the file holds them, with how many stored values were not of their form.
struct SettingsFile {
    settings: Settings,
    reset: u32,
}

impl SettingsFile {
    fn of(settings: &Settings) -> SettingsFile {
        SettingsFile {
            settings: settings.clone(),
            reset: 0,
        }
    }
}

/// The names in the file. Saved settings are found by them, so they never change.
mod name {
    pub const VERSION: &str = "version";
    pub const HOLD_TO_TALK: &str = "hold_to_talk";
    pub const TAP_TO_TOGGLE: &str = "tap_to_toggle";
    pub const PASTE_AGAIN: &str = "paste_again";
    pub const DOUBLE_TAP: &str = "double_tap";
    pub const PROMPT_TAG: &str = "prompt_tag";
    pub const MICROPHONE: &str = "microphone";
    pub const RESTORE_CLIPBOARD: &str = "restore_clipboard";
    pub const KEEP_RUN_LOG: &str = "keep_run_log";
    pub const SPOKEN_NUMBERS: &str = "spoken_numbers";
    pub const SPOKEN_DELIMITERS: &str = "spoken_delimiters";
    pub const PRESS_ENTER_COMMAND: &str = "press_enter_command";
    pub const SETUP_COMPLETED: &str = "setup_completed";
    pub const KEY: &str = "key";
    pub const MODIFIERS: &str = "modifiers";
    pub const MODIFIER_KEYS: &str = "modifier_keys";
}

/// Each sideless modifier's name, in the order the file lists them.
const MODIFIER_NAMES: [(Modifiers, &str); 4] = [
    (Modifiers::CTRL, "ctrl"),
    (Modifiers::ALT, "alt"),
    (Modifiers::SHIFT, "shift"),
    (Modifiers::WINDOWS, "windows"),
];

/// Each modifier key's name, in the order the file lists them.
const MODIFIER_KEY_NAMES: [(ModifierKey, &str); 8] = [
    (ModifierKey::LeftCtrl, "left_ctrl"),
    (ModifierKey::RightCtrl, "right_ctrl"),
    (ModifierKey::LeftShift, "left_shift"),
    (ModifierKey::RightShift, "right_shift"),
    (ModifierKey::LeftAlt, "left_alt"),
    (ModifierKey::RightAlt, "right_alt"),
    (ModifierKey::LeftWindows, "left_windows"),
    (ModifierKey::RightWindows, "right_windows"),
];

const DOUBLE_TAP_NAMES: [(DoubleTap, &str); 3] = [
    (DoubleTap::HandsFree, "hands_free"),
    (DoubleTap::Prompt, "prompt"),
    (DoubleTap::Off, "off"),
];

impl Format for SettingsFile {
    type Value = SettingsFile;
    const NAME: &str = SettingsStore::FILE_NAME;
    const MAX_BYTES: u64 = 1 << 20;

    /// The file must be an object with `version: 1`; inside it each setting is read on its own, and one that is
    /// missing or not of its form reads as its default.
    fn decode(bytes: &[u8]) -> Option<SettingsFile> {
        let file: Value = serde_json::from_slice(bytes).ok()?;
        let object = file.as_object()?;
        if object.get(name::VERSION)?.as_u64()? != 1 {
            return None;
        }
        let mut reader = Reader { object, reset: 0 };
        let defaults = Settings::default();
        let settings = Settings {
            shortcuts: Bindings {
                // Hold to Talk always has keys: a stored `null` is not of its form.
                hold_to_talk: reader.read(
                    name::HOLD_TO_TALK,
                    |value| binding(value).filter(Option::is_some),
                    defaults.shortcuts.hold_to_talk,
                ),
                tap_to_toggle: reader.read(
                    name::TAP_TO_TOGGLE,
                    binding,
                    defaults.shortcuts.tap_to_toggle,
                ),
                paste_again: reader.read(
                    name::PASTE_AGAIN,
                    binding,
                    defaults.shortcuts.paste_again,
                ),
            },
            double_tap: reader.read(name::DOUBLE_TAP, double_tap, defaults.double_tap),
            prompt_tag: reader.read(
                name::PROMPT_TAG,
                |v| v.as_str().map(str::to_owned),
                defaults.prompt_tag,
            ),
            microphone: reader.read(name::MICROPHONE, microphone, defaults.microphone),
            restore_clipboard: reader.read(
                name::RESTORE_CLIPBOARD,
                Value::as_bool,
                defaults.restore_clipboard,
            ),
            keep_run_log: reader.read(name::KEEP_RUN_LOG, Value::as_bool, defaults.keep_run_log),
            spoken_numbers: reader.read(
                name::SPOKEN_NUMBERS,
                Value::as_bool,
                defaults.spoken_numbers,
            ),
            spoken_delimiters: reader.read(
                name::SPOKEN_DELIMITERS,
                Value::as_bool,
                defaults.spoken_delimiters,
            ),
            press_enter_command: reader.read(
                name::PRESS_ENTER_COMMAND,
                Value::as_bool,
                defaults.press_enter_command,
            ),
            setup_completed: reader.read(
                name::SETUP_COMPLETED,
                Value::as_bool,
                defaults.setup_completed,
            ),
        };
        Some(SettingsFile {
            settings,
            reset: reader.reset,
        })
    }

    fn encode(file: &SettingsFile) -> Vec<u8> {
        let s = &file.settings;
        let value = json!({
            name::VERSION: 1,
            name::HOLD_TO_TALK: binding_value(s.shortcuts.hold_to_talk),
            name::TAP_TO_TOGGLE: binding_value(s.shortcuts.tap_to_toggle),
            name::PASTE_AGAIN: binding_value(s.shortcuts.paste_again),
            name::DOUBLE_TAP: DOUBLE_TAP_NAMES.iter().find(|(tap, _)| *tap == s.double_tap).map(|(_, n)| *n),
            name::PROMPT_TAG: s.prompt_tag,
            name::MICROPHONE: s.microphone.as_ref().map(MicrophoneId::as_str),
            name::RESTORE_CLIPBOARD: s.restore_clipboard,
            name::KEEP_RUN_LOG: s.keep_run_log,
            name::SPOKEN_NUMBERS: s.spoken_numbers,
            name::SPOKEN_DELIMITERS: s.spoken_delimiters,
            name::PRESS_ENTER_COMMAND: s.press_enter_command,
            name::SETUP_COMPLETED: s.setup_completed,
        });
        // Encoding a `Value` cannot fail.
        serde_json::to_vec_pretty(&value).unwrap_or_default()
    }

    fn empty() -> SettingsFile {
        SettingsFile::of(&Settings::default())
    }
}

/// Reads one setting at a time, counting those that were there but not of their form.
struct Reader<'a> {
    object: &'a Map<String, Value>,
    reset: u32,
}

impl Reader<'_> {
    fn read<T>(&mut self, name: &str, parse: impl FnOnce(&Value) -> Option<T>, default: T) -> T {
        let Some(value) = self.object.get(name) else {
            return default;
        };
        parse(value).unwrap_or_else(|| {
            self.reset += 1;
            default
        })
    }
}

/// A binding as the file holds it: `null` (removed) is `Some(None)`; anything not of the form is `None`.
fn binding(value: &Value) -> Option<Option<ShortcutBinding>> {
    if value.is_null() {
        return Some(None);
    }
    let object = value.as_object()?;
    let binding = match (object.get(name::KEY), object.get(name::MODIFIER_KEYS)) {
        (Some(key), None) => {
            let code = u16::try_from(key.as_u64()?).ok()?;
            let (high, low) = (code >> 8, code & 0xFF);
            if !(high == 0 || high == 0xE0) || low == 0 {
                return None;
            }
            let modifiers = names(object.get(name::MODIFIERS)?, &MODIFIER_NAMES)?
                .into_iter()
                .fold(Modifiers::NONE, Modifiers::union);
            ShortcutBinding::Key {
                key: KeyCode::new(code),
                modifiers,
            }
        }
        (None, Some(keys)) => {
            let keys: ModifierKeys = names(keys, &MODIFIER_KEY_NAMES)?.into_iter().collect();
            ShortcutBinding::Modifiers(ModifierChord::new(keys)?)
        }
        _ => return None,
    };
    Some(Some(binding))
}

/// The things a list of names names, each at most once; `None` for an unknown or repeated name, or not a list.
fn names<T: Copy>(value: &Value, table: &[(T, &str)]) -> Option<Vec<T>> {
    let mut seen = vec![false; table.len()];
    let mut found = Vec::new();
    for item in value.as_array()? {
        let index = table.iter().position(|(_, n)| Some(*n) == item.as_str())?;
        if std::mem::replace(&mut seen[index], true) {
            return None;
        }
        found.push(table[index].0);
    }
    Some(found)
}

fn binding_value(binding: Option<ShortcutBinding>) -> Value {
    match binding {
        None => Value::Null,
        Some(ShortcutBinding::Key { key, modifiers }) => {
            let listed: Vec<&str> = MODIFIER_NAMES
                .iter()
                .filter(|(m, _)| modifiers.contains(*m))
                .map(|(_, n)| *n)
                .collect();
            json!({ name::KEY: key.get(), name::MODIFIERS: listed })
        }
        Some(ShortcutBinding::Modifiers(chord)) => {
            let keys = chord.keys();
            let listed: Vec<&str> = MODIFIER_KEY_NAMES
                .iter()
                .filter(|(k, _)| keys.contains(*k))
                .map(|(_, n)| *n)
                .collect();
            json!({ name::MODIFIER_KEYS: listed })
        }
    }
}

fn double_tap(value: &Value) -> Option<DoubleTap> {
    let stored = value.as_str()?;
    DOUBLE_TAP_NAMES
        .iter()
        .find(|(_, n)| *n == stored)
        .map(|(tap, _)| *tap)
}

fn microphone(value: &Value) -> Option<Option<MicrophoneId>> {
    if value.is_null() {
        return Some(None);
    }
    let id = value.as_str()?;
    (!id.is_empty()).then(|| Some(MicrophoneId::new(id)))
}
