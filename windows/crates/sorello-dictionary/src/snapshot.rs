//! What a dictation decodes with (DESIGN §3.1, §3.6): one immutable snapshot of the words, and the graph and casing
//! table made from it.

use std::sync::Arc;

use crate::apps::AppId;
use crate::casing::CasingTable;
use crate::entry::Entry;
use crate::graph::{BiasGraph, phrases};
use crate::tokenizer::Tokenizer;

/// Which store made a snapshot. Compared by address: each store has its own, and every snapshot made by hand has a
/// new one, so a cache can never serve one source's prepared words for another's at the same revision.
#[derive(Debug)]
pub(crate) struct Origin;

/// The words one dictation decodes with, taken when its recording starts, so editing the dictionary meanwhile
/// changes nothing for it. Two snapshots are equal when their revision, words and app are; which store made them is
/// not compared.
#[derive(Clone, Debug)]
pub struct DictionarySnapshot {
    revision: u64,
    entries: Vec<Entry>,
    app: Option<AppId>,
    /// `None` only for a snapshot without words, which is never cached.
    origin: Option<Arc<Origin>>,
}

impl PartialEq for DictionarySnapshot {
    fn eq(&self, other: &Self) -> bool {
        (self.revision, &self.entries, &self.app) == (other.revision, &other.entries, &other.app)
    }
}

impl Eq for DictionarySnapshot {}

impl DictionarySnapshot {
    /// A snapshot of `entries` at `revision`, for `app`, made by hand (the store makes the app's). It is its own
    /// source: a [`PreparedCache`] never confuses it with a store's snapshot or another made here, whatever their
    /// revisions; its copies share what was prepared for it.
    pub fn new(revision: u64, entries: Vec<Entry>, app: Option<AppId>) -> DictionarySnapshot {
        DictionarySnapshot::made_by(&Arc::new(Origin), revision, entries, app)
    }

    /// The snapshot the store `origin` gives at `revision`.
    pub(crate) fn made_by(
        origin: &Arc<Origin>,
        revision: u64,
        entries: Vec<Entry>,
        app: Option<AppId>,
    ) -> DictionarySnapshot {
        DictionarySnapshot {
            revision,
            entries,
            app,
            origin: Some(origin.clone()),
        }
    }

    /// No words, at revision 0: decoding takes the unbiased path.
    pub fn empty() -> DictionarySnapshot {
        DictionarySnapshot {
            revision: 0,
            entries: Vec::new(),
            app: None,
            origin: None,
        }
    }

    /// The store's revision when the snapshot was taken; every change raises it.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The words that apply everywhere and those limited to [`DictionarySnapshot::app`], in entry order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The app whose limited words are included; `None` when the dictation's app has none.
    pub fn app(&self) -> Option<&AppId> {
        self.app.as_ref()
    }
}

/// What decoding and restoring casing need from a set of entries, made once.
#[derive(Clone, Debug, Default)]
pub struct PreparedDictionary {
    graph: Option<BiasGraph>,
    casing: CasingTable,
}

impl PreparedDictionary {
    /// The bias graph of `entries`' phrases and their casing table.
    pub fn new(entries: &[Entry], tokenizer: &Tokenizer) -> PreparedDictionary {
        let list = phrases(entries, tokenizer);
        // Every phrase the tokenizer makes is valid: its ids are below 1024 and entry strengths are positive.
        let graph = if list.is_empty() {
            None
        } else {
            BiasGraph::new(&list).ok()
        };
        PreparedDictionary {
            graph,
            casing: CasingTable::new(entries.iter().map(Entry::text)),
        }
    }

    /// The graph to decode with; `None` when no entry's surfaces encode, and decoding takes the unbiased path.
    pub fn graph(&self) -> Option<&BiasGraph> {
        self.graph.as_ref()
    }

    /// The raw transcript with the entries' casing restored, before any text rule runs.
    pub fn restore_casing(&self, transcript: &str) -> String {
        self.casing.apply(transcript)
    }
}

/// Prepared dictionaries of the newest revision of one store, by app: building a graph for 1000 entries is the slow
/// part of starting a dictation. Owned by one thread, the engine's.
#[derive(Debug, Default)]
pub struct PreparedCache {
    /// The store and revision the items were made for.
    source: Option<(Arc<Origin>, u64)>,
    /// Least recently used first.
    items: Vec<(Option<AppId>, Arc<PreparedDictionary>)>,
    empty: Arc<PreparedDictionary>,
}

impl PreparedCache {
    /// How many apps' prepared dictionaries are kept.
    const CAPACITY: usize = 4;

    /// An empty cache.
    pub fn new() -> PreparedCache {
        PreparedCache::default()
    }

    /// The prepared dictionary for `snapshot`, made once per store, revision and app. Up to 4 apps are kept, the
    /// least recently used dropped first, and a snapshot from another store or of another revision drops the rest. A
    /// snapshot without words is never cached and has no graph. One cache serves one tokenizer.
    pub fn prepare(
        &mut self,
        snapshot: &DictionarySnapshot,
        tokenizer: &Tokenizer,
    ) -> Arc<PreparedDictionary> {
        let Some(origin) = snapshot
            .origin
            .as_ref()
            .filter(|_| !snapshot.entries.is_empty())
        else {
            return self.empty.clone();
        };
        let current = self.source.as_ref().is_some_and(|(made_by, revision)| {
            Arc::ptr_eq(made_by, origin) && *revision == snapshot.revision
        });
        if !current {
            self.source = Some((origin.clone(), snapshot.revision));
            self.items.clear();
        }
        if let Some(at) = self.items.iter().position(|(app, _)| *app == snapshot.app) {
            let item = self.items.remove(at);
            let prepared = item.1.clone();
            self.items.push(item);
            return prepared;
        }
        let prepared = Arc::new(PreparedDictionary::new(&snapshot.entries, tokenizer));
        if self.items.len() == Self::CAPACITY {
            self.items.remove(0);
        }
        self.items.push((snapshot.app.clone(), prepared.clone()));
        prepared
    }
}
