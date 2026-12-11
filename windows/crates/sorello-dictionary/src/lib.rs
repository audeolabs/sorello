//! The custom dictionary: words and phrases the recognizer is biased towards, each with a strength and, optionally,
//! the apps it is limited to.
//!
//! This crate holds every dictionary rule that needs neither the model nor the screen: the text units, entries and
//! their validation, the BPE tokenizer, the bias graph and its decision rule, casing restoration, app scopes, the
//! editing rules, and `dictionary.json` with its store. `docs/dictionary/DESIGN.md` in the repository is the
//! contract, and the shared vectors in `Tests/Vectors/dictionary-vectors.json` hold this crate and the Mac's
//! `DictionaryKit` to the same behaviour.
//!
//! Everything is pure except [`DictionaryStore`], which reads and writes one file at the path it is given.
//!
//! The speech engine's use, per dictation: take [`DictionaryStore::snapshot`] when the recording starts, get a
//! [`PreparedDictionary`] for it from a [`PreparedCache`], decode each chunk from [`BiasState::ROOT`] with
//! [`BiasGraph::decide`] and [`BiasGraph::step`], and run [`PreparedDictionary::restore_casing`] over the joined raw
//! transcript before the text rules.
#![forbid(unsafe_code)]

mod apps;
mod casing;
mod dictionary;
mod entry;
mod file;
mod graph;
mod ln;
mod snapshot;
mod store;
mod text;
mod tokenizer;

pub use apps::{APP_CAPACITY, App, AppId};
pub use casing::CasingTable;
pub use dictionary::{ChangeError, Dictionary, Edit, EditRefusal};
pub use entry::{
    CAPACITY, DEFAULT_STRENGTH, Entry, EntryError, Key, MAX_SCALARS, MAX_STRENGTH, MAX_WORDS,
    MIN_STRENGTH, STRENGTH_PRESETS, strength_label,
};
pub use graph::{BLANK, BiasGraph, BiasState, InvalidPhrase, LOGIT_ROWS, Phrase, Step, phrases};
pub use snapshot::{DictionarySnapshot, PreparedCache, PreparedDictionary};
pub use store::{DictionaryStore, Opening};
pub use tokenizer::{Tokenizer, TooManyPieces, UNKNOWN_TOKEN, VOCABULARY_SIZE};
