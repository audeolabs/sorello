//! The user's voice macros in `macros.json`, their rules, and the one place they change.

use std::path::Path;

use sorello_files::Folder;

use serde::{Deserialize, Serialize};
use sorello_core::Diagnostics;
use sorello_text::{MacroKey, VoiceMacro};

use crate::diagnostics::PersistenceDiagnostic;
use crate::stored::{self, FileState, Format, NotSaved, Opening};

/// A macro's identity while the store exists: given when the list is loaded or the macro is added, never reused,
/// and not written to the file.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct MacroId(u64);

impl MacroId {
    /// The id with this number, as the UI carried it. An id the store never gave names no macro.
    pub const fn new(id: u64) -> Self {
        MacroId(id)
    }

    /// Its number, for the UI.
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// One saved macro.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Macro {
    id: MacroId,
    voice: VoiceMacro,
}

impl Macro {
    /// Its id.
    pub fn id(&self) -> MacroId {
        self.id
    }

    /// What the user says: trimmed when it was saved by this store.
    pub fn command(&self) -> &str {
        &self.voice.command
    }

    /// What is inserted instead, exactly as given. May be empty.
    pub fn text(&self) -> &str {
        &self.voice.text
    }

    /// The macro as the text rules take it.
    pub fn voice_macro(&self) -> &VoiceMacro {
        &self.voice
    }
}

/// Why a change to the macros is refused: a rule of the list it would change, known before anything is written
/// ([`MacroStore::check`] answers it without making the change).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum MacroRefusal {
    /// The command is empty, or only punctuation and spaces, so it could never be said.
    EmptyCommand,
    /// The command, trimmed, is longer than this many Unicode scalars.
    CommandTooLong(usize),
    /// The text is longer than this many Unicode scalars.
    TextTooLong(usize),
    /// Another macro already has this command, ignoring case and punctuation.
    DuplicateCommand,
    /// The list already holds this many macros.
    Full(usize),
    /// No macro has that id.
    NotFound,
}

/// Why a change to the macros was not made: it was refused, or it could not be written. Nothing changed either way.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum MacroError {
    /// The change breaks a rule of the list; checking it first would have said so.
    Refused(MacroRefusal),
    /// The file could not be written. Only making the change can find this.
    NotSaved,
}

impl From<MacroRefusal> for MacroError {
    fn from(refusal: MacroRefusal) -> Self {
        MacroError::Refused(refusal)
    }
}

/// `macros.json` in the directory it is given, and the one place the macros change. The list is in the user's
/// order, which is the order the rules try them. Owned by one thread (the composition's); every change is written
/// before it is adopted.
pub struct MacroStore {
    folder: Folder,
    macros: Vec<Macro>,
    next_id: u64,
    file: FileState,
    diagnostics: Diagnostics,
}

impl MacroStore {
    /// The file's name in the data directory.
    pub const FILE_NAME: &str = "macros.json";
    /// The most macros the list holds.
    pub const MAX_MACROS: usize = 500;
    /// The longest command, in Unicode scalars, after trimming.
    pub const MAX_COMMAND: usize = 100;
    /// The longest text, in Unicode scalars.
    pub const MAX_TEXT: usize = 10_000;

    /// Opens the macros in `directory`. Never fails: whatever is there, the app gets a list, and the [`Opening`]
    /// says what was found. What the file holds is kept as it is, even a command the rules for a change would
    /// refuse.
    pub fn open(directory: &Path, diagnostics: Diagnostics) -> (MacroStore, Opening) {
        let folder = stored::folder(directory);
        let opened = stored::open::<MacrosFile>(&folder);
        record_opening(&diagnostics, &opened.opening);
        let mut store = MacroStore {
            folder,
            macros: Vec::new(),
            next_id: 1,
            file: opened.state,
            diagnostics,
        };
        store.macros = store.identify(opened.value);
        (store, opened.opening)
    }

    /// The macros, in order.
    pub fn macros(&self) -> &[Macro] {
        &self.macros
    }

    /// What the store would refuse about saving `command` and `text` as a new macro (`editing` is `None`) or in place
    /// of the macro `editing`, without saving them: the first rule they break, by the rules and in the order of
    /// [`MacroStore::add`] and [`MacroStore::update`], against the list as it is. Touches no file, so it cannot know
    /// what only a write finds (`MacroError::NotSaved`).
    pub fn check(
        &self,
        editing: Option<MacroId>,
        command: &str,
        text: &str,
    ) -> Result<(), MacroRefusal> {
        self.checked(editing, command, text).map(|_| ())
    }

    /// Adds a macro at the end of the list and returns its id. The command is trimmed; the text is kept exactly.
    pub fn add(&mut self, command: &str, text: &str) -> Result<MacroId, MacroError> {
        self.reopen_if_protected();
        let voice = self.checked(None, command, text)?;
        let id = self.issue_id();
        let mut updated = self.macros.clone();
        updated.push(Macro { id, voice });
        self.save(updated)?;
        Ok(id)
    }

    /// Replaces the macro `id`'s command and text, in the same place. The command is trimmed; the text is kept.
    pub fn update(&mut self, id: MacroId, command: &str, text: &str) -> Result<(), MacroError> {
        self.reopen_if_protected();
        let voice = self.checked(Some(id), command, text)?;
        let index = self.position(id)?;
        let mut updated = self.macros.clone();
        updated[index].voice = voice;
        self.save(updated)
    }

    /// Removes the macro `id`. Removing one that is not there changes nothing and succeeds.
    pub fn delete(&mut self, id: MacroId) -> Result<(), MacroError> {
        self.reopen_if_protected();
        if !self.macros.iter().any(|m| m.id == id) {
            return Ok(());
        }
        let updated = self.macros.iter().filter(|m| m.id != id).cloned().collect();
        self.save(updated)
    }

    /// Where the macro `id` is in the list, or `NotFound`.
    fn position(&self, id: MacroId) -> Result<usize, MacroRefusal> {
        self.macros
            .iter()
            .position(|m| m.id == id)
            .ok_or(MacroRefusal::NotFound)
    }

    /// The macro the change would save, or the first rule it breaks: the rules of a change, in one place, for
    /// `check`, `add` and `update` alike. An edit of a macro that is not there is refused before its fields are read.
    fn checked(
        &self,
        editing: Option<MacroId>,
        command: &str,
        text: &str,
    ) -> Result<VoiceMacro, MacroRefusal> {
        if let Some(id) = editing {
            self.position(id)?;
        }
        let command = trim(command);
        let key = MacroKey::of(command);
        if key.is_empty() {
            return Err(MacroRefusal::EmptyCommand);
        }
        if command.chars().count() > Self::MAX_COMMAND {
            return Err(MacroRefusal::CommandTooLong(Self::MAX_COMMAND));
        }
        if text.chars().count() > Self::MAX_TEXT {
            return Err(MacroRefusal::TextTooLong(Self::MAX_TEXT));
        }
        if self
            .macros
            .iter()
            .any(|m| Some(m.id) != editing && MacroKey::of(m.command()) == key)
        {
            return Err(MacroRefusal::DuplicateCommand);
        }
        if editing.is_none() && self.macros.len() >= Self::MAX_MACROS {
            return Err(MacroRefusal::Full(Self::MAX_MACROS));
        }
        Ok(VoiceMacro {
            command: command.to_owned(),
            text: text.to_owned(),
        })
    }

    /// Writes `updated` and adopts it, unless nothing may be written over the file.
    fn save(&mut self, updated: Vec<Macro>) -> Result<(), MacroError> {
        let voices: Vec<VoiceMacro> = updated.iter().map(|m| m.voice.clone()).collect();
        let saved = match self.file {
            FileState::Usable => stored::save::<MacrosFile>(&self.folder, &voices),
            FileState::Protected => Err(NotSaved),
        };
        if saved.is_err() {
            self.diagnostics
                .record(PersistenceDiagnostic::MacrosNotSaved);
            return Err(MacroError::NotSaved);
        }
        self.macros = updated;
        Ok(())
    }

    /// If the file could not be opened or moved aside until now, opens it again, so a change applies to what it
    /// holds. A list found there is adopted. Only a store whose file was protected from the start has an empty list
    /// to replace, so no id a caller holds is lost.
    fn reopen_if_protected(&mut self) {
        if self.file == FileState::Usable {
            return;
        }
        let opened = stored::open::<MacrosFile>(&self.folder);
        record_opening(&self.diagnostics, &opened.opening);
        self.file = opened.state;
        let shown: Vec<&VoiceMacro> = self.macros.iter().map(|m| &m.voice).collect();
        if opened.state == FileState::Usable && !opened.value.iter().eq(shown) {
            self.macros = self.identify(opened.value);
        }
    }

    fn identify(&mut self, voices: Vec<VoiceMacro>) -> Vec<Macro> {
        voices
            .into_iter()
            .map(|voice| Macro {
                id: self.issue_id(),
                voice,
            })
            .collect()
    }

    fn issue_id(&mut self) -> MacroId {
        let id = MacroId(self.next_id);
        self.next_id += 1;
        id
    }
}

/// The white space a command is trimmed of: Unicode `White_Space` and U+200B, the set `sorello-text` trims.
fn trim(command: &str) -> &str {
    command.trim_matches(|c: char| c.is_whitespace() || c == '\u{200B}')
}

fn record_opening(diagnostics: &Diagnostics, opening: &Opening) {
    match opening {
        Opening::Unopenable => diagnostics.record(PersistenceDiagnostic::MacrosUnopenable),
        Opening::ReplacedUnreadable { .. } => {
            diagnostics.record(PersistenceDiagnostic::MacrosUnreadable)
        }
        Opening::New | Opening::Loaded => {}
    }
}

// MARK: - macros.json, version 1

struct MacrosFile;

#[derive(Serialize, Deserialize)]
struct FileBody {
    version: u32,
    macros: Vec<FileMacro>,
}

#[derive(Serialize, Deserialize)]
struct FileMacro {
    command: String,
    text: String,
}

impl Format for MacrosFile {
    type Value = Vec<VoiceMacro>;
    const NAME: &str = MacroStore::FILE_NAME;
    const MAX_BYTES: u64 = 64 << 20;

    fn decode(bytes: &[u8]) -> Option<Vec<VoiceMacro>> {
        let body: FileBody = serde_json::from_slice(bytes).ok()?;
        (body.version == 1).then(|| {
            body.macros
                .into_iter()
                .map(|m| VoiceMacro {
                    command: m.command,
                    text: m.text,
                })
                .collect()
        })
    }

    fn encode(macros: &Vec<VoiceMacro>) -> Vec<u8> {
        let body = FileBody {
            version: 1,
            macros: macros
                .iter()
                .map(|m| FileMacro {
                    command: m.command.clone(),
                    text: m.text.clone(),
                })
                .collect(),
        };
        // Encoding strings and numbers cannot fail.
        serde_json::to_vec_pretty(&body).unwrap_or_default()
    }

    fn empty() -> Vec<VoiceMacro> {
        Vec::new()
    }
}
