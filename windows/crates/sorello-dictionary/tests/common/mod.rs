//! Helpers shared by the contract tests. All text is invented.
#![allow(dead_code)] // Each test file uses its own part of this module.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sorello_dictionary::{App, AppId, DictionaryStore, Entry, Opening, Tokenizer};

/// A vocabulary with every single scalar a test needs, so whether a text encodes depends only on the case: `<unk>`,
/// `▁`, ASCII letters and digits, `# ï é ' . ,`, and a few merges.
pub fn tokenizer() -> Tokenizer {
    let mut pieces: Vec<String> = vec!["<unk>".into(), "▁".into()];
    pieces.extend(
        "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789#ïé'.,"
            .chars()
            .map(String::from),
    );
    pieces.extend(["▁k", "ub", "er", "▁n", "ix", "os"].map(String::from));
    Tokenizer::from_pieces(&pieces).expect("the test vocabulary fits")
}

pub fn entry(text: &str, strength: f32) -> Entry {
    Entry::validate(text, strength, &tokenizer()).expect("a valid test entry")
}

pub fn app(id: &str, name: &str) -> App {
    App::new(AppId::new(id).expect("a valid test app id"), name)
}

pub fn id(id: &str) -> AppId {
    AppId::new(id).expect("a valid test app id")
}

/// A directory of its own under the system's temporary directory, removed when dropped.
pub struct Scratch {
    pub directory: PathBuf,
}

impl Scratch {
    pub fn new() -> Scratch {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let directory = std::env::temp_dir().join(format!(
            "sorello-dictionary-tests-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("a scratch directory");
        Scratch { directory }
    }

    /// Where the store keeps the file: one level down, so the store must make its directory.
    pub fn file(&self) -> PathBuf {
        self.directory.join("Sorello").join("dictionary.json")
    }

    /// The names in the file's directory, sorted.
    pub fn listing(&self) -> Vec<String> {
        let Some(parent) = self.file().parent().map(Path::to_path_buf) else {
            return Vec::new();
        };
        let mut names: Vec<String> = std::fs::read_dir(parent)
            .map(|entries| {
                entries
                    .filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    pub fn write(&self, bytes: &[u8]) {
        let file = self.file();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }

    pub fn read(&self) -> Vec<u8> {
        std::fs::read(self.file()).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [self.directory.join("Sorello"), self.file()] {
                let mode = if path == self.file() { 0o600 } else { 0o700 };
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode));
            }
        }
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

/// Whether `bytes` loads as a dictionary file, through a store without a tokenizer.
pub fn loads(bytes: &[u8]) -> bool {
    loads_with(bytes, None)
}

/// Whether `bytes` loads as a dictionary file through a store with `tokenizer`.
pub fn loads_with(bytes: &[u8], tokenizer: Option<Tokenizer>) -> bool {
    let scratch = Scratch::new();
    scratch.write(bytes);
    let (_, opening) = DictionaryStore::open(scratch.file(), tokenizer.map(std::sync::Arc::new));
    opening == Opening::Loaded
}

/// A dictionary file with these parts, as any writer might produce it.
pub fn file(
    entries: serde_json::Value,
    ignore: serde_json::Value,
    apps: serde_json::Value,
) -> Vec<u8> {
    serde_json::to_vec(
        &serde_json::json!({"version": 1, "entries": entries, "ignore": ignore, "apps": apps}),
    )
    .unwrap()
}
