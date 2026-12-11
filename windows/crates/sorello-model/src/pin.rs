//! The pin, `windows/Models/model.lock.json`: which model the app uses, where its files are, and the size and
//! SHA-256 of every one. It is built into the app and is all the app knows about the model.

use std::collections::BTreeSet;

use serde::Deserialize;

use crate::address::Address;

/// The one export format v0 reads (ruling M3).
pub const FORMAT: &str = "parakeet-binary-v1";
/// The export's manifest, whose SHA-256 names the model in the store.
pub const MANIFEST: &str = "manifest.json";
/// The export's tensor file.
pub const TENSOR_FILE: &str = "export.safetensors";
/// The export's vocabulary.
pub const VOCABULARY: &str = "tokenizer/tokenizer.vocab";

/// The pin the app is built with.
const BUNDLED: &str = include_str!("../../../Models/model.lock.json");

/// Why a pin was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PinError {
    /// Not JSON, a field missing, malformed or unknown, or a rule below broken.
    Unreadable,
    /// The source is not a plain HTTPS address: a host, no user or password, no query, no fragment.
    NotHttps,
    /// The pin names a format other than `parakeet-binary-v1`.
    UnsupportedFormat,
}

/// One file of the model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinnedFile {
    /// Where it is under the source and in the model's directory: segments of ASCII letters, digits, `.`, `-` and
    /// `_`, joined by `/`; none empty, `.` or `..`, none starting with `.sorello` or ending with `.`, and none a
    /// name Windows keeps for a device (`CON`, `NUL`, `COM1`, … in any case, with or without an extension).
    pub path: String,
    /// Its exact size.
    pub bytes: u64,
    /// Its SHA-256, 64 lowercase hexadecimal digits.
    pub sha256: String,
}

/// A checked pin. Holding one proves every rule of [`Pin::parse`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    model: String,
    repository: String,
    revision: String,
    source: Address,
    files: Vec<PinnedFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPin {
    model: String,
    repository: String,
    revision: String,
    format: String,
    source: String,
    files: Vec<RawFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    path: String,
    bytes: u64,
    sha256: String,
}

impl Pin {
    /// The pin built into the app. Its contract test proves it parses, so this never fails.
    pub fn bundled() -> Pin {
        match Pin::parse(BUNDLED.as_bytes()) {
            Ok(pin) => pin,
            Err(error) => unreachable!("the bundled pin is checked by its tests: {error:?}"),
        }
    }

    /// Reads a pin. Every field is required and no other is allowed: `model`, `repository` and `revision` are
    /// non-empty strings; `format` is `parakeet-binary-v1`; `source` is a plain HTTPS address; `files` lists each
    /// file once (paths that differ only in case are one file, as on Windows), each with a path [`PinnedFile::path`]
    /// allows, a size above zero and a SHA-256, and includes `manifest.json`, `export.safetensors` and
    /// `tokenizer/tokenizer.vocab`.
    pub fn parse(bytes: &[u8]) -> Result<Pin, PinError> {
        let raw: RawPin = serde_json::from_slice(bytes).map_err(|_| PinError::Unreadable)?;
        if raw.format != FORMAT {
            return Err(PinError::UnsupportedFormat);
        }
        let source = Address::parse(&raw.source).ok_or(PinError::NotHttps)?;
        if source.has_query() {
            return Err(PinError::NotHttps);
        }
        if raw.model.is_empty() || raw.repository.is_empty() || raw.revision.is_empty() {
            return Err(PinError::Unreadable);
        }
        let mut seen = BTreeSet::new();
        let mut files = Vec::with_capacity(raw.files.len());
        for file in raw.files {
            if !is_pin_path(&file.path)
                || file.bytes == 0
                || !is_digest(&file.sha256)
                || !seen.insert(file.path.to_ascii_lowercase())
            {
                return Err(PinError::Unreadable);
            }
            files.push(PinnedFile {
                path: file.path,
                bytes: file.bytes,
                sha256: file.sha256,
            });
        }
        if [MANIFEST, TENSOR_FILE, VOCABULARY]
            .iter()
            .any(|name| !files.iter().any(|f| f.path == *name))
        {
            return Err(PinError::Unreadable);
        }
        Ok(Pin {
            model: raw.model,
            repository: raw.repository,
            revision: raw.revision,
            source,
            files,
        })
    }

    /// The model's name, as the app shows it.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The model's repository (for people: the address comes from the source).
    pub fn repository(&self) -> &str {
        &self.repository
    }

    /// The repository's revision (for people, as the repository is).
    pub fn revision(&self) -> &str {
        &self.revision
    }

    /// The address the files are under.
    pub fn source(&self) -> String {
        self.source.to_string()
    }

    /// Every file, in the pin's order.
    pub fn files(&self) -> &[PinnedFile] {
        &self.files
    }

    /// The whole model's size: the sum of its files'. A download never writes more.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.bytes).sum()
    }

    /// The SHA-256 of `manifest.json`, which names the model in the store.
    pub fn identity(&self) -> &str {
        self.file(MANIFEST).map_or("", |f| f.sha256.as_str())
    }

    /// The file at `path`, if the pin lists it.
    pub fn file(&self, path: &str) -> Option<&PinnedFile> {
        self.files.iter().find(|f| f.path == path)
    }

    pub(crate) fn address_of(&self, file: &PinnedFile) -> Address {
        self.source.join(&file.path)
    }
}

/// The pin's path rule, stricter than the manifest's so a path needs no escaping in an address, and names on Windows
/// exactly the file it says: Windows drops a trailing `.` and opens a device for a reserved name in any directory.
fn is_pin_path(path: &str) -> bool {
    is_portable_path(path)
        && path.split('/').all(|segment| {
            !segment.starts_with(".sorello")
                && !segment.ends_with('.')
                && !is_device_name(segment)
                && segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        })
}

/// Whether Windows reads `segment` as a device: `CON`, `PRN`, `AUX`, `NUL`, `COM0`–`COM9` or `LPT0`–`LPT9`, in any
/// case, alone or before an extension.
fn is_device_name(segment: &str) -> bool {
    let stem = segment
        .split('.')
        .next()
        .unwrap_or(segment)
        .to_ascii_uppercase();
    match stem.as_bytes() {
        b"CON" | b"PRN" | b"AUX" | b"NUL" => true,
        [b'C', b'O', b'M', digit] | [b'L', b'P', b'T', digit] => digit.is_ascii_digit(),
        _ => false,
    }
}

/// Part 1, 1.2's portable rule: split on `/`, every segment non-empty, not `.` or `..`, and without `\`, `:` or
/// NUL (ruling E12).
pub(crate) fn is_portable_path(path: &str) -> bool {
    !path.is_empty()
        && path.split('/').all(|segment| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && !segment.contains(['\\', ':', '\0'])
        })
}

/// 64 lowercase hexadecimal digits.
fn is_digest(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
