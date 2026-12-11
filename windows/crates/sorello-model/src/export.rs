//! Opening an export directory (part 1, 1.3): every file checked against the pin and the manifest, the tensor file
//! parsed (part 1, 2.1) and the vocabulary read (part 1, 3.1). The config (part 1, 1.4) is passed on as it is: the
//! architecture is the engine's to check (`sorello-engine`'s `weights::config`).

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::files::{self, Check};
use crate::pin::{self, Pin, PinnedFile};
use crate::tensors::{TensorFile, TensorFileError};

/// The number of pieces in the vocabulary (part 1, 3.1).
pub const VOCABULARY_SIZE: usize = 1024;

/// Why an export could not be opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenError {
    /// There is no model there: no directory, or no manifest in it.
    Missing,
    /// A file is absent, has the wrong size or fails its SHA-256.
    Damaged,
    /// The bytes match their hashes but break a rule of the format: the pin and the export disagree, which only a
    /// wrong pin or a test's export can bring about.
    Invalid(FormatError),
    /// The files could not be read (permissions, another process holding them).
    Unreadable(io::ErrorKind),
}

/// A rule of the format an export broke.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatError {
    /// `manifest.json` is not a JSON object whose `files` maps paths that pass the portable rule (ruling E12) to
    /// SHA-256s of 64 hexadecimal digits, `export.safetensors` among them.
    Manifest,
    /// The manifest's `format` is not `parakeet-binary-v1` (ruling M3).
    UnsupportedFormat,
    /// The manifest lists other files, or other hashes, than the pin.
    ManifestDisagreesWithPin,
    /// A file resolves, through a symbolic link, to somewhere outside the export's directory.
    PathOutsideExport,
    /// The tensor file's container is malformed.
    TensorFile(TensorFileError),
    /// The tensor file's `__metadata__.format` is not the manifest's `format`.
    FormatMismatch,
    /// The vocabulary breaks a rule of part 1, 3.1.
    Vocabulary(VocabularyError),
}

/// A rule of the vocabulary file (part 1, 3.1) that was broken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VocabularyError {
    /// The file is not UTF-8.
    NotUtf8,
    /// The piece with this id has no score, or one that is not a finite number.
    BadScore {
        /// The piece's id.
        id: usize,
    },
    /// The score of the piece with this id (2 or more) is not below the one before.
    ScoresNotFalling {
        /// The piece's id.
        id: usize,
    },
    /// There are not exactly 1024 pieces.
    WrongCount {
        /// How many there are.
        count: usize,
    },
    /// Piece 0 is not `<unk>`.
    FirstNotUnk,
}

/// A verified `parakeet-binary-v1` export in memory. Every file matched the pin and the manifest, and the tensor
/// file and the vocabulary passed every check; holding one is the proof. Its config is the pinned manifest's, not
/// checked here: the engine checks the architecture.
#[derive(Debug)]
pub struct Export {
    tensors: TensorFile,
    vocabulary: Vec<String>,
    config: Value,
}

impl Export {
    /// Opens the export in `directory` and verifies it against `pin` (part 1, 1.3): resolves the directory; reads
    /// `manifest.json`, whose size and SHA-256 must be the pin's, and checks its format and `files`, which must be
    /// the pin's other files with the pin's hashes; reads `export.safetensors` whole and hashes the bytes it then
    /// parses; hashes every other file; requires every file to resolve inside the directory, the tensor file's
    /// format to be the manifest's, and the vocabulary to pass part 1, 3.1. Any failure refuses the whole export; no
    /// unlisted file is read. A file another process holds for a moment is waited for, about 5 s at most, before it
    /// counts as `Unreadable`.
    pub fn open(directory: &Path, pin: &Pin) -> Result<Export, OpenError> {
        let root = match directory.canonicalize() {
            Ok(root) => root,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(OpenError::Missing);
            }
            Err(error) => return Err(OpenError::Unreadable(error.kind())),
        };
        let manifest = match read(&root, pin, pin::MANIFEST) {
            Err(OpenError::Damaged) if !files::under(&root, pin::MANIFEST).exists() => {
                return Err(OpenError::Missing);
            }
            other => other?,
        };
        let manifest = Manifest::parse(&manifest, pin).map_err(OpenError::Invalid)?;
        let tensors = read(&root, pin, pin::TENSOR_FILE)?;
        let vocabulary = read(&root, pin, pin::VOCABULARY)?;
        for file in pin.files() {
            if ![pin::MANIFEST, pin::TENSOR_FILE, pin::VOCABULARY].contains(&file.path.as_str()) {
                let path = inside(&root, &file.path)?;
                let checked = files::open_patiently(&path).and_then(|opened| {
                    files::hash_checked(opened, file.bytes, &file.sha256, &|| true)
                });
                match checked {
                    Ok(Check::Matches(())) => {}
                    Ok(_) => return Err(OpenError::Damaged),
                    Err(error) => return Err(OpenError::Unreadable(error.kind())),
                }
            }
        }
        let tensors = TensorFile::parse(tensors)
            .map_err(|e| OpenError::Invalid(FormatError::TensorFile(e)))?;
        if tensors.metadata("format") != Some(pin::FORMAT) {
            return Err(OpenError::Invalid(FormatError::FormatMismatch));
        }
        let vocabulary = parse_vocabulary(&vocabulary)
            .map_err(|e| OpenError::Invalid(FormatError::Vocabulary(e)))?;
        Ok(Export {
            tensors,
            vocabulary,
            config: manifest.config,
        })
    }

    /// The tensors.
    pub fn tensors(&self) -> &TensorFile {
        &self.tensors
    }

    /// The 1024 vocabulary pieces in id order, `<unk>` first.
    pub fn vocabulary(&self) -> &[String] {
        &self.vocabulary
    }

    /// The manifest's `config` object exactly as parsed, every key it has, numbers correctly rounded; `Value::Null`
    /// when the manifest has none. Nothing here checks it against the architecture (part 1, 1.4): the engine does.
    /// The manifest matched the pin, so this is the pinned model's configuration.
    pub fn config(&self) -> &Value {
        &self.config
    }

    /// The tensors and the vocabulary, owned.
    pub fn into_parts(self) -> (TensorFile, Vec<String>) {
        (self.tensors, self.vocabulary)
    }
}

/// The vocabulary alone, from `directory`, without reading the tensor file: the manifest and `tokenizer.vocab`
/// checked against the pin, and the pieces against part 1, 3.1 and the config's list. For the dictionary at launch.
pub(crate) fn open_vocabulary(directory: &Path, pin: &Pin) -> Result<Vec<String>, OpenError> {
    let root = match directory.canonicalize() {
        Ok(root) => root,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(OpenError::Missing),
        Err(error) => return Err(OpenError::Unreadable(error.kind())),
    };
    let manifest = read(&root, pin, pin::MANIFEST)?;
    Manifest::parse(&manifest, pin).map_err(OpenError::Invalid)?;
    let vocabulary = read(&root, pin, pin::VOCABULARY)?;
    parse_vocabulary(&vocabulary).map_err(|e| OpenError::Invalid(FormatError::Vocabulary(e)))
}

/// The pinned file at `relative`, read whole and checked against the pin.
fn read(root: &Path, pin: &Pin, relative: &str) -> Result<Vec<u8>, OpenError> {
    let file: &PinnedFile = pin.file(relative).ok_or(OpenError::Damaged)?;
    let path = inside(root, relative)?;
    match files::open_patiently(&path)
        .and_then(|opened| files::read_checked(opened, file.bytes, &file.sha256))
    {
        Ok(Check::Matches(bytes)) => Ok(bytes),
        Ok(_) => Err(OpenError::Damaged),
        Err(error) => Err(OpenError::Unreadable(error.kind())),
    }
}

/// `relative` under `root`, resolved through links, if it stays inside `root`; `Damaged` when it does not exist.
fn inside(root: &Path, relative: &str) -> Result<PathBuf, OpenError> {
    match files::under(root, relative).canonicalize() {
        Ok(path) if path.starts_with(root) => Ok(path),
        Ok(_) => Err(OpenError::Invalid(FormatError::PathOutsideExport)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(OpenError::Damaged),
        Err(error) => Err(OpenError::Unreadable(error.kind())),
    }
}

/// What the export reads of `manifest.json`.
struct Manifest {
    config: Value,
}

impl Manifest {
    fn parse(bytes: &[u8], pin: &Pin) -> Result<Manifest, FormatError> {
        let Ok(Value::Object(mut object)) = serde_json::from_slice::<Value>(bytes) else {
            return Err(FormatError::Manifest);
        };
        if object.get("format").and_then(Value::as_str) != Some(pin::FORMAT) {
            return Err(match object.get("format") {
                Some(Value::String(_)) => FormatError::UnsupportedFormat,
                _ => FormatError::Manifest,
            });
        }
        let Some(Value::Object(listed)) = object.get("files") else {
            return Err(FormatError::Manifest);
        };
        let mut files = BTreeMap::new();
        for (path, digest) in listed {
            let digest = digest.as_str().ok_or(FormatError::Manifest)?;
            if !pin::is_portable_path(path)
                || digest.len() != 64
                || !digest.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err(FormatError::Manifest);
            }
            files.insert(path.as_str(), digest.to_ascii_lowercase());
        }
        if !files.contains_key(pin::TENSOR_FILE) {
            return Err(FormatError::Manifest);
        }
        let pinned: BTreeMap<&str, String> = pin
            .files()
            .iter()
            .filter(|f| f.path != pin::MANIFEST)
            .map(|f| (f.path.as_str(), f.sha256.clone()))
            .collect();
        if files != pinned {
            return Err(FormatError::ManifestDisagreesWithPin);
        }
        Ok(Manifest {
            config: object.remove("config").unwrap_or(Value::Null),
        })
    }
}

/// Part 1, 3.1, its checks in the reference engine's order: UTF-8, each score, falling scores, the count, `<unk>`
/// first. The count and `<unk>` are checked here as well as by the engine, because the dictionary is given the
/// vocabulary at launch without the engine. Comparing it with the config's `/joint/vocabulary` is the engine's.
fn parse_vocabulary(bytes: &[u8]) -> Result<Vec<String>, VocabularyError> {
    let text = std::str::from_utf8(bytes).map_err(|_| VocabularyError::NotUtf8)?;
    let mut pieces = Vec::new();
    let mut scores: Vec<f64> = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        let id = pieces.len();
        let mut fields = line.split('\t');
        let piece = fields.next().unwrap_or_default();
        let score = fields
            .next()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|s| s.is_finite())
            .ok_or(VocabularyError::BadScore { id })?;
        pieces.push(piece.to_owned());
        scores.push(score);
    }
    if let Some(id) = (2..scores.len()).find(|&i| scores[i] >= scores[i - 1]) {
        return Err(VocabularyError::ScoresNotFalling { id });
    }
    if pieces.len() != VOCABULARY_SIZE {
        return Err(VocabularyError::WrongCount {
            count: pieces.len(),
        });
    }
    if pieces[0] != "<unk>" {
        return Err(VocabularyError::FirstNotUnk);
    }
    Ok(pieces)
}
