//! The app in front, for the dictionary's per-app words (`windows/ARCHITECTURE.md`, "The app in front").
//!
//! An app is identified by its executable's file name, folded, for every app, packaged or not (ruling W7). A window
//! a frame host (`ApplicationFrameHost.exe`) shows belongs to the process that owns its content; when that cannot
//! be found, the app is unknown, never the host. Sorello's own process is never reported. Only file names reach
//! these functions; a path is read by the Win32 half to open the version resource and is never stored or logged.

use std::fmt;

/// The app in front.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct FrontApp {
    /// Its executable's file name, every scalar through its full lowercase mapping (`code.exe`), as the dictionary
    /// folds app ids.
    pub executable: String,
    /// The name to show: the version resource's file description, else its product name, else the file name
    /// without `.exe`.
    pub name: String,
}

/// What the Win32 half read about a process.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ProcessFacts<'a> {
    /// Its ID.
    pub pid: u32,
    /// Its executable's file name (not its path), if it could be read.
    pub image_file_name: Option<&'a str>,
    /// The version resource's `FileDescription`.
    pub file_description: Option<&'a str>,
    /// The version resource's `ProductName`.
    pub product_name: Option<&'a str>,
}

/// The frame host's executable, folded.
const FRAME_HOST: &str = "applicationframehost.exe";

/// `None` for `own_pid`, for a process whose file name could not be read, and for the frame host itself (whose
/// content was not found). Otherwise the folded file name, and the first non-empty trimmed value of the file
/// description, the product name, and the file name without a trailing `.exe` in any case.
pub fn front_app(facts: &ProcessFacts<'_>, own_pid: u32) -> Option<FrontApp> {
    if facts.pid == own_pid {
        return None;
    }
    let file_name = facts
        .image_file_name
        .map(str::trim)
        .filter(|name| !name.is_empty())?;
    let executable = fold(file_name);
    if executable == FRAME_HOST {
        return None;
    }
    let stem = match file_name.len().checked_sub(4) {
        Some(cut)
            if file_name.is_char_boundary(cut) && file_name[cut..].eq_ignore_ascii_case(".exe") =>
        {
            &file_name[..cut]
        }
        _ => file_name,
    };
    let name = [facts.file_description, facts.product_name, Some(stem)]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|name| !name.is_empty())
        .unwrap_or(file_name)
        .to_owned();
    Some(FrontApp { executable, name })
}

/// Whether a window owned by `image_file_name` is a frame host whose content another process provides.
pub fn is_frame_host(image_file_name: &str) -> bool {
    fold(image_file_name.trim()) == FRAME_HOST
}

/// When `frame_image_file_name` is the frame host, the first of `child_window_pids` that differs from `frame_pid`:
/// the process that owns the content. Otherwise, or when there is none, `None`. This is how hosted apps are
/// understood to work; no Microsoft page states it (`VERIFICATION.md`, sorello-win-insertion, V13).
pub fn hosted_content_pid(
    frame_image_file_name: &str,
    frame_pid: u32,
    child_window_pids: &[u32],
) -> Option<u32> {
    if !is_frame_host(frame_image_file_name) {
        return None;
    }
    child_window_pids
        .iter()
        .copied()
        .find(|&pid| pid != frame_pid && pid != 0)
}

/// The file name at the end of a Windows path: what follows the last `\` or `/`.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Every scalar through its full lowercase mapping, without context: the dictionary's fold.
fn fold(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// App names already read, keyed by the executable's path, so a dictation's start does not read a version resource
/// twice. Holds at most [`NameCache::CAPACITY`] entries; the least recently used goes first. In memory only. Its
/// `Debug` output is the count, never a path.
#[derive(Default)]
pub struct NameCache {
    /// Most recently used last.
    entries: Vec<(String, String)>,
}

impl fmt::Debug for NameCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NameCache")
            .field("len", &self.entries.len())
            .finish()
    }
}

impl NameCache {
    /// The most names kept.
    pub const CAPACITY: usize = 64;

    /// An empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// The name cached for `path`, marking it used.
    pub fn get(&mut self, path: &str) -> Option<String> {
        let index = self.entries.iter().position(|(cached, _)| cached == path)?;
        let entry = self.entries.remove(index);
        let name = entry.1.clone();
        self.entries.push(entry);
        Some(name)
    }

    /// Caches `name` for `path`, dropping the least recently used entry when full.
    pub fn insert(&mut self, path: &str, name: &str) {
        self.entries.retain(|(cached, _)| cached != path);
        if self.entries.len() == Self::CAPACITY {
            self.entries.remove(0);
        }
        self.entries.push((path.to_owned(), name.to_owned()));
    }

    /// How many names are cached.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when nothing is cached.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
