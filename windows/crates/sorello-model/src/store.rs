//! The store: one directory per model under a root the composition gives, named by the model's identity, which
//! holds the model's files at the paths the pin gives and, once every one was checked, a marker.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use sorello_files::{Folder, Patience, Read};

use crate::export::{self, Export, FormatError, OpenError};
use crate::pin::{Pin, PinnedFile};

/// The marker's name in a model's directory. It holds the model's identity, and is written only after every file
/// was checked, so a directory without it is a download that has not finished.
const MARKER: &str = ".sorello-complete";

/// Where the pinned model is kept: `<root>/<identity>`, where the identity is the SHA-256 of the pinned
/// `manifest.json`. Shared by the download and the engine; one per process and root.
///
/// A model is installed when its directory holds the marker. Nothing is ever loaded on the marker's word:
/// [`ModelStore::open`] checks every file every time. Below the root nothing is read or written through a link.
#[derive(Debug)]
pub struct ModelStore {
    root: PathBuf,
    pin: Pin,
    /// The root, as every file below it is touched.
    folder: Folder,
    /// Held while the marker is read and the files verified, or the marker changed, so the two never interleave.
    guard: Mutex<()>,
    /// Whether a download's run holds the model's files: one run writes them at a time, whichever `Download` it
    /// belongs to.
    files_held: Mutex<bool>,
    files_let_go: Condvar,
}

/// A download's hold on the model's files, let go when dropped (a run that panics lets go too).
pub(crate) struct FilesHeld<'a> {
    store: &'a ModelStore,
}

impl Drop for FilesHeld<'_> {
    fn drop(&mut self) {
        *lock(&self.store.files_held) = false;
        self.store.files_let_go.notify_all();
    }
}

/// How often a run waiting for the files asks whether it was stopped.
const HOLD_POLL: Duration = Duration::from_millis(20);

impl ModelStore {
    /// The store for `pin`'s model under `root`, which the composition gives (`%LOCALAPPDATA%\Sorello\Models`) and
    /// which holds nothing else. Touches no file.
    pub fn new(root: impl Into<PathBuf>, pin: Pin) -> ModelStore {
        let root = root.into();
        ModelStore {
            folder: Folder::new(root.clone(), Patience::long()),
            root,
            pin,
            guard: Mutex::new(()),
            files_held: Mutex::new(false),
            files_let_go: Condvar::new(),
        }
    }

    /// The pin.
    pub fn pin(&self) -> &Pin {
        &self.pin
    }

    /// The model's directory, `<root>/<identity>`, whether or not it exists.
    pub fn directory(&self) -> PathBuf {
        self.root.join(self.pin.identity())
    }

    /// Whether the model is installed: its directory holds the marker. A quick look, reading one small file, for
    /// what setup and the windows show; [`ModelStore::open`] makes sure.
    pub fn is_installed(&self) -> bool {
        let identity = self.pin.identity().as_bytes();
        matches!(
            self.folder.read(&self.marker(), identity.len() as u64),
            Read::Bytes(found) if found == identity
        )
    }

    /// The installed model, verified now (part 1, 1.3, every file hashed): `Missing` when it is not installed. A
    /// copy that is `Damaged` is no longer installed afterwards (its marker is removed; its good files stay for the
    /// next download, which checks them again). A copy with a file that leads outside its directory is `Damaged`
    /// too, and is removed whole, since a download would keep the link. Once the model opens, anything else in the
    /// root that looks like a model's directory is removed.
    pub fn open(&self) -> Result<Export, OpenError> {
        let _guard = self.lock();
        if !self.is_installed() {
            return Err(OpenError::Missing);
        }
        let opened = self.settle(Export::open(&self.directory(), &self.pin));
        if opened.is_ok() {
            self.collect_garbage();
        }
        opened
    }

    /// The installed model's vocabulary, the 1024 pieces in id order, checked against the pin and part 1, 3.1
    /// without reading the tensor file: for the dictionary at launch. `Missing` when the model is not installed;
    /// a damaged copy is treated as [`ModelStore::open`] treats it.
    pub fn vocabulary(&self) -> Result<Vec<String>, OpenError> {
        let _guard = self.lock();
        if !self.is_installed() {
            return Err(OpenError::Missing);
        }
        self.settle(export::open_vocabulary(&self.directory(), &self.pin))
    }

    /// What opening the installed copy found, as the store answers it: anything a download can repair is `Damaged`
    /// and leaves the model not installed; `Invalid` and `Unreadable` change nothing.
    fn settle<T>(&self, opened: Result<T, OpenError>) -> Result<T, OpenError> {
        match opened {
            Err(OpenError::Damaged | OpenError::Missing) => {
                let _ = self.folder.remove(&self.marker());
                Err(OpenError::Damaged)
            }
            Err(OpenError::Invalid(FormatError::PathOutsideExport)) => {
                let _ = self.folder.remove(&self.marker());
                let _ = self.folder.remove_tree(self.pin.identity());
                Err(OpenError::Damaged)
            }
            other => other,
        }
    }

    /// The bytes of the model on disk, checked or not, each file counted up to its pinned size: what a download
    /// starts from.
    pub fn bytes_on_disk(&self) -> u64 {
        self.pin
            .files()
            .iter()
            .map(|f| self.folder.len(&self.name_of(f)).unwrap_or(0).min(f.bytes))
            .sum()
    }

    /// The file's name below the root: `<identity>/<path>`.
    pub(crate) fn name_of(&self, file: &PinnedFile) -> String {
        format!("{}/{}", self.pin.identity(), file.path)
    }

    /// Makes the model not installed, before a download changes any file of it.
    pub(crate) fn unmark(&self) -> std::io::Result<()> {
        let _guard = self.lock();
        self.folder.remove(&self.marker())
    }

    /// Makes the model installed, after a download checked every file, and removes every other model.
    pub(crate) fn mark(&self) -> std::io::Result<()> {
        let _guard = self.lock();
        self.folder
            .write(&self.marker(), self.pin.identity().as_bytes())?;
        self.collect_garbage();
        Ok(())
    }

    /// Waits until no other run holds the model's files, then holds them; `None` once `go_on` answers false while it
    /// waits. A second download of the store therefore starts only when the first has let go, and finds whatever it
    /// installed.
    pub(crate) fn hold_files(&self, go_on: &dyn Fn() -> bool) -> Option<FilesHeld<'_>> {
        let mut held = lock(&self.files_held);
        while *held {
            if !go_on() {
                return None;
            }
            held = self
                .files_let_go
                .wait_timeout(held, HOLD_POLL)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        *held = true;
        Some(FilesHeld { store: self })
    }

    /// Removes the root's other models: directories named by 64 lowercase hexadecimal digits. Best effort: what
    /// cannot be removed now is removed another time. Nothing else in the root is touched.
    fn collect_garbage(&self) {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let is_model =
                name.len() == 64 && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
            let is_directory = entry.file_type().is_ok_and(|t| t.is_dir());
            if is_model && is_directory && name != self.pin.identity() {
                let _ = self.folder.remove_tree(name);
            }
        }
    }

    /// The marker's name below the root.
    fn marker(&self) -> String {
        format!("{}/{MARKER}", self.pin.identity())
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        lock(&self.guard)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
