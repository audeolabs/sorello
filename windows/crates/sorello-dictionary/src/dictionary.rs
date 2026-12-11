//! The whole dictionary as one value, and every way it can change (DESIGN §1.1, §3.3, §3.6).

use std::collections::{BTreeSet, HashMap};
use std::fmt;

use crate::apps::{APP_CAPACITY, App, AppId};
use crate::entry::{CAPACITY, Entry, EntryError, Key};
use crate::tokenizer::Tokenizer;

/// Entries, the apps words can be limited to, which entries are limited to which apps, and the keys never
/// suggested. Edits make a new value; the old one never changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dictionary {
    /// In the order they were added.
    pub(crate) entries: Vec<Entry>,
    /// In the order they became known.
    pub(crate) apps: Vec<App>,
    /// By entry key: never an empty set, and never for a key that is not an entry's.
    pub(crate) limits: HashMap<Key, BTreeSet<AppId>>,
    /// Keys never offered as suggestions. v0 offers none; the list is kept so the file round-trips.
    pub(crate) ignore: Vec<Key>,
}

/// One change to the dictionary, as the Dictionary screen asks for it.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Adds a word, or replaces the entry with its key in place. With `replacing` naming another entry, that entry is
    /// removed first, so editing a word into another word keeps one entry. The word's apps become `apps`; none means
    /// everywhere. Setting a word's strength or apps is a save of its text replacing its key.
    Save {
        /// As typed; validation normalizes it.
        text: String,
        /// One of the presets, or any value in [0.25, 8].
        strength: f32,
        /// Every one already known.
        apps: BTreeSet<AppId>,
        /// The entry being edited, if any.
        replacing: Option<Key>,
    },
    /// Removes an entry and its apps.
    Remove(Key),
    /// Adds an app words can be limited to, or renames a known one in place.
    RegisterApp(App),
    /// Forgets an app. Words limited to it lose it; a word whose only app it was is removed, never made global.
    RemoveApp(AppId),
}

/// Why an edit is refused: a rule of the dictionary it would change, known before anything is written
/// ([`DictionaryStore::check`](crate::DictionaryStore::check) answers it without making the edit). Messages never
/// quote a word or an app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EditRefusal {
    /// There is no speech-model vocabulary to check words against, so nothing may change.
    NoVocabulary,
    /// The word cannot be an entry.
    Invalid(EntryError),
    /// The dictionary holds 1000 entries.
    Full,
    /// The word's key could not be saved and loaded again (pin P6).
    InvalidKey,
    /// 32 apps are known already.
    AppsFull,
    /// A word was limited to an app that is not known.
    UnknownApp,
}

impl EditRefusal {
    /// A sentence for the person editing the dictionary.
    pub fn message(self) -> &'static str {
        match self {
            EditRefusal::NoVocabulary => {
                "The dictionary needs the speech model, which isn’t available."
            }
            EditRefusal::Invalid(error) => error.message(),
            EditRefusal::Full => "The dictionary is full (1000 entries).",
            EditRefusal::InvalidKey => EntryError::Unencodable.message(),
            EditRefusal::AppsFull => "Words can be kept for at most 32 apps.",
            EditRefusal::UnknownApp => "Add the app before limiting words to it.",
        }
    }
}

impl fmt::Display for EditRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for EditRefusal {}

/// Why a change was not made: the edit was refused, or it could not be written. Nothing changed either way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChangeError {
    /// The edit breaks a rule of the dictionary; checking it first would have said so.
    Refused(EditRefusal),
    /// The change could not be written, so it was not made. Only making it can find this.
    NotSaved,
}

impl ChangeError {
    /// A sentence for the person editing the dictionary.
    pub fn message(self) -> &'static str {
        match self {
            ChangeError::Refused(refusal) => refusal.message(),
            ChangeError::NotSaved => "The dictionary couldn’t be saved.",
        }
    }
}

impl From<EditRefusal> for ChangeError {
    fn from(refusal: EditRefusal) -> Self {
        ChangeError::Refused(refusal)
    }
}

impl fmt::Display for ChangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for ChangeError {}

impl Dictionary {
    /// No entries, apps or ignored keys.
    pub fn new() -> Dictionary {
        Dictionary::default()
    }

    /// The entries, in the order they were added.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The known apps, in the order they became known.
    pub fn apps(&self) -> &[App] {
        &self.apps
    }

    /// The apps the entry `key` is limited to, sorted; empty when it applies everywhere or is not an entry.
    pub fn apps_of(&self, key: &Key) -> Vec<AppId> {
        self.limits
            .get(key)
            .map(|ids| ids.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// The entries a dictation into `app` decodes with, in entry order: those that apply everywhere and those
    /// limited to `app`. With them, `app` when it has limited words and `None` otherwise, so every app without its
    /// own words shares one graph. No app gets the words that apply everywhere.
    pub fn words_for(&self, app: Option<&AppId>) -> (Vec<Entry>, Option<AppId>) {
        let mut limited = false;
        let entries = self
            .entries
            .iter()
            .filter(|entry| match self.limits.get(entry.key()) {
                None => true,
                Some(ids) => {
                    let here = app.is_some_and(|app| ids.contains(app));
                    limited |= here;
                    here
                }
            })
            .cloned()
            .collect();
        (entries, if limited { app.cloned() } else { None })
    }

    /// The dictionary `edit` makes of this one, or the first reason it is refused. A save checks the word against
    /// `tokenizer`. An edit that changes nothing returns an equal dictionary.
    ///
    /// A save is refused for its word first (`Invalid`), then for room or its key (`Full`, `InvalidKey`), then for
    /// its apps (`UnknownApp`).
    pub fn edited(&self, edit: &Edit, tokenizer: &Tokenizer) -> Result<Dictionary, EditRefusal> {
        let mut next = self.clone();
        match edit {
            Edit::Save {
                text,
                strength,
                apps,
                replacing,
            } => {
                let entry =
                    Entry::validate(text, *strength, tokenizer).map_err(EditRefusal::Invalid)?;
                let key = entry.key().clone();
                if let Some(original) = replacing.as_ref().filter(|original| **original != key) {
                    next.remove_entry(original);
                }
                next.upsert(entry)?;
                if !apps.iter().all(|id| next.knows(id)) {
                    return Err(EditRefusal::UnknownApp);
                }
                if apps.is_empty() {
                    next.limits.remove(&key);
                } else {
                    next.limits.insert(key, apps.clone());
                }
            }
            Edit::Remove(key) => next.remove_entry(key),
            Edit::RegisterApp(app) => {
                match next.apps.iter().position(|known| known.id() == app.id()) {
                    Some(at) => next.apps[at] = app.clone(),
                    None if next.apps.len() >= APP_CAPACITY => return Err(EditRefusal::AppsFull),
                    None => next.apps.push(app.clone()),
                }
            }
            Edit::RemoveApp(id) => {
                let Some(at) = next.apps.iter().position(|known| known.id() == id) else {
                    return Ok(next);
                };
                next.apps.remove(at);
                let mut orphaned = Vec::new();
                for (key, ids) in &mut next.limits {
                    if ids.remove(id) && ids.is_empty() {
                        orphaned.push(key.clone());
                    }
                }
                for key in &orphaned {
                    next.remove_entry(key);
                }
            }
        }
        Ok(next)
    }

    fn knows(&self, id: &AppId) -> bool {
        self.apps.iter().any(|app| app.id() == id)
    }

    /// Replaces the entry with the same key in place, or appends.
    pub(crate) fn upsert(&mut self, entry: Entry) -> Result<(), EditRefusal> {
        if !entry.key().is_valid() {
            return Err(EditRefusal::InvalidKey);
        }
        match self.entries.iter().position(|e| e.key() == entry.key()) {
            Some(at) => self.entries[at] = entry,
            None if self.entries.len() >= CAPACITY => return Err(EditRefusal::Full),
            None => self.entries.push(entry),
        }
        Ok(())
    }

    fn remove_entry(&mut self, key: &Key) {
        self.entries.retain(|entry| entry.key() != key);
        self.limits.remove(key);
    }
}
