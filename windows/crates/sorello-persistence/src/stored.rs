//! A JSON file one store owns and replaces whole: settings and macros. How it is opened, what happens to one that
//! cannot be read, and when a change may be written over it. How the file is touched is `sorello-files`'.

use std::path::Path;

use sorello_files::{Folder, Patience, Stored};

/// What opening a store found at its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opening {
    /// Nothing: the store starts from its defaults, and nothing is written until the first change.
    New,
    /// The file, read.
    Loaded,
    /// Something that could not be read, as when permissions forbid it or another process holds it. It is left
    /// alone, never moved or written over; the store has its defaults meanwhile, and each change first opens the
    /// file again.
    Unopenable,
    /// Something that was read but is not this store's file. When `moved`, it was moved beside itself to
    /// `<stem>-unreadable-<seconds since 1970>[-<n>].json` and a file of defaults written in its place; otherwise it
    /// was left in place, and no change is written until it can be moved or is gone.
    ReplacedUnreadable {
        /// Whether the unreadable file was moved aside.
        moved: bool,
    },
}

/// A change could not be written. Nothing changed, in memory or on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NotSaved;

/// Whether changes may be written over the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileState {
    /// The file is the store's, or there is none.
    Usable,
    /// The file could not be opened, or an unreadable one could not be moved: nothing is written over it.
    Protected,
}

/// How one kind of file is read and written.
pub(crate) trait Format {
    /// The value the file holds.
    type Value;
    /// The file's name in the data directory.
    const NAME: &str;
    /// The largest file read.
    const MAX_BYTES: u64;
    /// The value in `bytes`, or `None` when they are not this file.
    fn decode(bytes: &[u8]) -> Option<Self::Value>;
    /// The file's bytes for `value`.
    fn encode(value: &Self::Value) -> Vec<u8>;
    /// The value a missing or replaced file holds.
    fn empty() -> Self::Value;
}

/// The data directory as a store's files are kept in it: replaced whole, and waited for briefly while another
/// process holds one.
pub(crate) fn folder(directory: &Path) -> Folder {
    Folder::new(directory, Patience::brief())
}

/// What [`open`] found.
pub(crate) struct Opened<V> {
    pub opening: Opening,
    pub value: V,
    pub state: FileState,
}

/// Opens the store's file by the one policy every store follows (`sorello-files`' `Folder::open_stored`): one that
/// cannot be opened is left alone; one that opens but is not this file is moved aside and replaced with an empty
/// one, or, when it cannot be moved, left alone.
pub(crate) fn open<F: Format>(folder: &Folder) -> Opened<F::Value> {
    let found = folder.open_stored(F::NAME, F::MAX_BYTES, F::decode, || {
        Some(F::encode(&F::empty()))
    });
    let state = if found.may_write() {
        FileState::Usable
    } else {
        FileState::Protected
    };
    match found {
        Stored::New => opened(Opening::New, F::empty(), state),
        Stored::Loaded(value) => opened(Opening::Loaded, value, state),
        Stored::Unopenable => opened(Opening::Unopenable, F::empty(), state),
        Stored::Unreadable { moved } => {
            opened(Opening::ReplacedUnreadable { moved }, F::empty(), state)
        }
    }
}

fn opened<V>(opening: Opening, value: V, state: FileState) -> Opened<V> {
    Opened {
        opening,
        value,
        state,
    }
}

/// Writes `value` over the store's file.
pub(crate) fn save<F: Format>(folder: &Folder, value: &F::Value) -> Result<(), NotSaved> {
    folder
        .replace(F::NAME, &F::encode(value))
        .map_err(|_| NotSaved)
}
