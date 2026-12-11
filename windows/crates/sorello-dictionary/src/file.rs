//! `dictionary.json`: compact JSON with sorted keys, the format the Mac writes (DESIGN §3.2, §3.6).
//!
//! ```text
//! {"apps":[{"id":…,"name":…}],"entries":[{"apps":[…],"strength":…,"text":…}],"ignore":[…],"version":1}
//! ```

use std::collections::{BTreeSet, HashSet};

use serde::{Deserialize, Serialize};

use crate::apps::{APP_CAPACITY, App, AppId};
use crate::dictionary::Dictionary;
use crate::entry::{CAPACITY, Entry, Key};
use crate::tokenizer::Tokenizer;

/// The largest file loaded: above the largest a full dictionary writes (1000 entries of 100 four-byte scalars, each
/// limited to 32 apps of 155-byte ids, 1000 ignored keys of 300 four-byte scalars, 32 apps with 100-scalar names:
/// about 7 MiB), so whatever was saved loads again.
pub(crate) const MAX_BYTES: u64 = 16 << 20;

const VERSION: i64 = 1;
const IGNORE_CAPACITY: usize = 1000;

// Fields in sorted order, which is the order serde writes them. Keys the format does not name are ignored, as on the
// Mac.
#[derive(Serialize, Deserialize)]
struct FileRecord {
    apps: Vec<AppRecord>,
    entries: Vec<EntryRecord>,
    ignore: Vec<String>,
    version: i64,
}

#[derive(Serialize, Deserialize)]
struct AppRecord {
    id: String,
    name: String,
}

#[derive(Serialize, Deserialize)]
struct EntryRecord {
    /// Absent when the entry applies everywhere; sorted otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    apps: Option<Vec<String>>,
    strength: f32,
    text: String,
}

/// The file's bytes.
pub(crate) fn encode(dictionary: &Dictionary) -> Option<Vec<u8>> {
    let file = FileRecord {
        apps: dictionary
            .apps
            .iter()
            .map(|app| AppRecord {
                id: app.id().as_str().to_owned(),
                name: app.name().to_owned(),
            })
            .collect(),
        entries: dictionary
            .entries
            .iter()
            .map(|entry| EntryRecord {
                apps: dictionary
                    .limits
                    .get(entry.key())
                    .map(|ids| ids.iter().map(|id| id.as_str().to_owned()).collect()),
                strength: entry.strength(),
                text: entry.text().to_owned(),
            })
            .collect(),
        ignore: dictionary
            .ignore
            .iter()
            .map(|key| key.as_str().to_owned())
            .collect(),
        version: VERSION,
    };
    serde_json::to_vec(&file).ok()
}

/// The dictionary in `bytes`, or `None` when anything about them is not exactly what [`encode`] could have written.
/// Without a tokenizer the `<unk>` check is skipped and nothing else.
pub(crate) fn decode(bytes: &[u8], tokenizer: Option<&Tokenizer>) -> Option<Dictionary> {
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    let file: FileRecord = serde_json::from_slice(bytes).ok()?;
    if file.version != VERSION
        || file.apps.len() > APP_CAPACITY
        || file.entries.len() > CAPACITY
        || file.ignore.len() > IGNORE_CAPACITY
    {
        return None;
    }
    let mut dictionary = Dictionary::new();
    for record in &file.apps {
        let id = AppId::from_stored(&record.id)?;
        let app = App::new(id, &record.name);
        if app.name() != record.name || dictionary.apps.iter().any(|known| known.id() == app.id()) {
            return None;
        }
        dictionary.apps.push(app);
    }
    let mut keys = HashSet::with_capacity(file.entries.len());
    for record in &file.entries {
        let entry = Entry::validate_with(&record.text, record.strength, tokenizer).ok()?;
        if entry.text() != record.text || !keys.insert(entry.key().clone()) {
            return None;
        }
        let key = entry.key().clone();
        dictionary.upsert(entry).ok()?;
        if let Some(stored) = &record.apps {
            let ids: BTreeSet<AppId> = stored
                .iter()
                .map(|id| AppId::from_stored(id))
                .collect::<Option<_>>()?;
            let known = ids
                .iter()
                .all(|id| dictionary.apps.iter().any(|app| app.id() == id));
            if ids.is_empty() || ids.len() != stored.len() || !known {
                return None;
            }
            dictionary.limits.insert(key, ids);
        }
    }
    let mut ignored = HashSet::with_capacity(file.ignore.len());
    for stored in &file.ignore {
        let key = Key::from_stored(stored)?;
        if !ignored.insert(key.clone()) {
            return None;
        }
        dictionary.ignore.push(key);
    }
    Some(dictionary)
}
