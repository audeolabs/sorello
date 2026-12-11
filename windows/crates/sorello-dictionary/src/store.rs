//! The dictionary's file and the one place it changes (ARCHITECTURE.md, section 8, "The dictionary's file";
//! DESIGN §3.2, §3.3). How the file is touched is `sorello-files`'.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use sorello_files::{Folder, Patience, Stored};

use crate::apps::AppId;
use crate::dictionary::{ChangeError, Dictionary, Edit, EditRefusal};
use crate::file;
use crate::snapshot::{DictionarySnapshot, Origin};
use crate::tokenizer::Tokenizer;

/// What opening the store found at its path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opening {
    /// Nothing: the dictionary starts empty, and nothing is written until the first change.
    New,
    /// A dictionary, loaded.
    Loaded,
    /// Something that cannot be read, as when permissions forbid it or another process holds it. It is left alone,
    /// never moved or written over; the dictionary is empty meanwhile, and each change first tries to open it again.
    Unopenable,
    /// Something that was read but is not a dictionary. When `moved`, it was moved beside itself to
    /// `dictionary-unreadable-<seconds since 1970>[-<n>].json` and an empty dictionary written in its place;
    /// otherwise it was left in place, and each change first tries again to move it, refusing the change while it
    /// cannot.
    ReplacedUnreadable {
        /// Whether the unreadable file was moved aside.
        moved: bool,
    },
}

/// Whether changes may be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileState {
    Usable,
    /// The file could not be opened, or an unreadable one could not be moved aside; nothing is written over it, and
    /// it is looked at again before each change.
    Unopened,
}

struct State {
    dictionary: Arc<Dictionary>,
    revision: u64,
    file: FileState,
    tokenizer: Option<Arc<Tokenizer>>,
}

/// `dictionary.json` at a path the caller chooses, and the one place the dictionary changes. Every change is
/// validated, written to a new file beside it, flushed, renamed over it, and only then published with the revision
/// raised by one. Shared between threads: the engine takes snapshots while the Dictionary screen edits. Changes are
/// made one at a time; reading the dictionary, its revision or a snapshot never waits for a change's disk work.
///
/// The store sets no permissions of its own: the caller puts the file in a directory only the user can read
/// (`%LOCALAPPDATA%`).
pub struct DictionaryStore {
    /// The file's directory, and the file's name in it.
    folder: Folder,
    name: String,
    /// Which store made a snapshot, so a cache never serves one store's words for another's.
    origin: Arc<Origin>,
    /// Held for the whole of a change, disk work included, so changes are made one at a time.
    changing: Mutex<()>,
    /// What readers see. Held only to read or publish, never across disk work.
    state: Mutex<State>,
}

impl DictionaryStore {
    /// Opens the dictionary at `path`, at revision 1. `tokenizer` is the speech model's vocabulary; without one the
    /// dictionary loads, skipping only the `<unk>` check, and cannot change until [`DictionaryStore::adopt_tokenizer`]
    /// gives it one. Never fails: whatever is at the path, the app gets a dictionary.
    pub fn open(
        path: impl AsRef<Path>,
        tokenizer: Option<Arc<Tokenizer>>,
    ) -> (DictionaryStore, Opening) {
        let path = path.as_ref();
        let folder = Folder::new(path.parent().unwrap_or(Path::new("")), Patience::brief());
        // A path with no usable file name gives a name the folder refuses: the file is unopenable and every change is
        // `NotSaved`.
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        let (opening, dictionary, file) = load(&folder, &name, tokenizer.as_deref());
        let state = State {
            dictionary: Arc::new(dictionary),
            revision: 1,
            file,
            tokenizer,
        };
        (
            DictionaryStore {
                folder,
                name,
                origin: Arc::new(Origin),
                changing: Mutex::new(()),
                state: Mutex::new(state),
            },
            opening,
        )
    }

    /// Gives a store that opened before the model was downloaded its vocabulary, so it can change without being
    /// opened again. A store keeps the first vocabulary it has; returns whether this one was taken.
    pub fn adopt_tokenizer(&self, tokenizer: Arc<Tokenizer>) -> bool {
        let mut state = self.lock();
        if state.tokenizer.is_some() {
            return false;
        }
        state.tokenizer = Some(tokenizer);
        true
    }

    /// The whole dictionary now.
    pub fn dictionary(&self) -> Arc<Dictionary> {
        self.lock().dictionary.clone()
    }

    /// Raised by every published change.
    pub fn revision(&self) -> u64 {
        self.lock().revision
    }

    /// Whether a change could be made: there is a vocabulary. A file that could not be opened, or an unreadable one
    /// that could not be moved aside, does not count against it; the next change tries it again.
    pub fn can_edit(&self) -> bool {
        self.lock().tokenizer.is_some()
    }

    /// The words for a dictation into `app`, with the revision they belong to; `None` for no app (a Run Log retry,
    /// or Sorello itself in front).
    pub fn snapshot(&self, app: Option<&AppId>) -> DictionarySnapshot {
        let state = self.lock();
        let (entries, app) = state.dictionary.words_for(app);
        DictionarySnapshot::made_by(&self.origin, state.revision, entries, app)
    }

    /// What the store would refuse about `edit` if it were made now: the change's own rules, in the change's own
    /// order, against the dictionary and vocabulary as they are. Changes nothing and touches no file, so it cannot
    /// know what only a write finds (`ChangeError::NotSaved`), nor what a file that could not be opened holds: a
    /// change first opens that again.
    pub fn check(&self, edit: &Edit) -> Result<(), EditRefusal> {
        // Read under the lock, judged outside it: a snapshot taken meanwhile does not wait for the rules.
        let (dictionary, tokenizer) = {
            let state = self.lock();
            (state.dictionary.clone(), state.tokenizer.clone())
        };
        prospect(&dictionary, tokenizer.as_deref(), edit).map(drop)
    }

    /// Makes `edit`: validates it, writes it, publishes it. Returns whether anything changed; an edit that changes
    /// nothing is neither written nor published. A refused edit changes nothing, in memory or on disk; a change that
    /// cannot be written is `NotSaved`, and the file keeps the dictionary it held. On Windows a file another process
    /// holds open is tried again for about 0.6 s before the change is refused, so this call can take that long.
    pub fn apply(&self, edit: Edit) -> Result<bool, ChangeError> {
        // Only `apply` changes the dictionary, the revision or the file state, and only while holding this, so what
        // it reads below stays current until it publishes.
        let _changing = self.changing.lock().unwrap_or_else(PoisonError::into_inner);
        let (tokenizer, mut file, mut dictionary) = {
            let state = self.lock();
            (
                state.tokenizer.clone(),
                state.file,
                state.dictionary.clone(),
            )
        };
        // Without a vocabulary every edit is refused, so the file is not looked at again for it.
        if file == FileState::Unopened
            && let Some(tokenizer) = tokenizer.as_deref()
        {
            let (_, loaded, found) = load(&self.folder, &self.name, Some(tokenizer));
            if found == FileState::Unopened {
                return Err(ChangeError::NotSaved);
            }
            let mut state = self.lock();
            if loaded != *state.dictionary {
                state.dictionary = Arc::new(loaded);
                state.revision += 1;
            }
            state.file = found;
            (file, dictionary) = (found, state.dictionary.clone());
        }
        let updated = prospect(&dictionary, tokenizer.as_deref(), &edit)?;
        if updated == *dictionary {
            return Ok(false);
        }
        if file != FileState::Usable {
            return Err(ChangeError::NotSaved);
        }
        let bytes = file::encode(&updated).ok_or(ChangeError::NotSaved)?;
        self.folder
            .replace(&self.name, &bytes)
            .map_err(|_| ChangeError::NotSaved)?;
        let mut state = self.lock();
        state.dictionary = Arc::new(updated);
        state.revision += 1;
        Ok(true)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // Nothing under the lock can leave the state half changed, so a panic elsewhere does not spoil it.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The dictionary `edit` makes of `dictionary`, or the first rule it breaks: the rules of a change, in one place, for
/// [`DictionaryStore::check`] and [`DictionaryStore::apply`] alike. Without a vocabulary nothing may change.
fn prospect(
    dictionary: &Dictionary,
    tokenizer: Option<&Tokenizer>,
    edit: &Edit,
) -> Result<Dictionary, EditRefusal> {
    let tokenizer = tokenizer.ok_or(EditRefusal::NoVocabulary)?;
    dictionary.edited(edit, tokenizer)
}

/// Opens the dictionary's file by the one policy every store follows (`sorello-files`' `Folder::open_stored`): one
/// that cannot be opened is left alone; one that opens but is not a dictionary is moved aside and replaced with an
/// empty one, or, when it cannot be moved, left alone.
fn load(
    folder: &Folder,
    name: &str,
    tokenizer: Option<&Tokenizer>,
) -> (Opening, Dictionary, FileState) {
    let found = folder.open_stored(
        name,
        file::MAX_BYTES,
        |bytes| file::decode(bytes, tokenizer),
        || file::encode(&Dictionary::new()),
    );
    let state = if found.may_write() {
        FileState::Usable
    } else {
        FileState::Unopened
    };
    match found {
        Stored::New => (Opening::New, Dictionary::new(), state),
        Stored::Loaded(dictionary) => (Opening::Loaded, dictionary, state),
        Stored::Unopenable => (Opening::Unopenable, Dictionary::new(), state),
        Stored::Unreadable { moved } => (
            Opening::ReplacedUnreadable { moved },
            Dictionary::new(),
            state,
        ),
    }
}
