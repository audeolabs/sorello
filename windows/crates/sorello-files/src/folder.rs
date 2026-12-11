//! A directory the caller owns, and every operation on the files below it.

use std::fmt;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::Patience;

/// What reading a file found.
#[derive(Clone, PartialEq, Eq)]
pub enum Read {
    /// The system says nothing is there.
    Missing,
    /// The whole file, no longer than the bound.
    Bytes(Vec<u8>),
    /// Longer than the bound; not read whole.
    TooLarge,
    /// Something is there, or may be, that could not be read: a directory, a link, a file that cannot be opened, a
    /// folder above it that cannot be searched. It may be perfectly good, so it must never be written over.
    Unopenable,
}

impl fmt::Debug for Read {
    /// Shows how much was read, never what.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Read::Missing => f.write_str("Missing"),
            Read::Bytes(bytes) => write!(f, "Bytes({} bytes)", bytes.len()),
            Read::TooLarge => f.write_str("TooLarge"),
            Read::Unopenable => f.write_str("Unopenable"),
        }
    }
}

/// What a store found at its file, by the one policy every store of the app follows ([`Folder::open_stored`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stored<T> {
    /// The system says nothing is there. The store starts empty, and nothing is written until its first change.
    New,
    /// The file, decoded.
    Loaded(T),
    /// Something is there that could not be read: a permission, another process holding it, a directory, a link.
    /// It may be perfectly good, so it is left exactly as it is. The store starts empty, writes nothing over it, and
    /// opens it again before each change, adopting what it then holds.
    Unopenable,
    /// The file was read but is not the store's (it does not decode, or is longer than the store's bound). When
    /// `moved`, it was moved beside itself ([`Folder::move_aside`]) and the store's empty file written in its place.
    /// Otherwise it could not be moved and was left in place: as for `Unopenable`, the store writes nothing over it
    /// and opens it again before each change, which moves it aside once it can.
    Unreadable {
        /// Whether the file was moved aside.
        moved: bool,
    },
}

impl<T> Stored<T> {
    /// Whether the store may write its file: false while something it could not read, or could not move aside, is
    /// there.
    pub fn may_write(&self) -> bool {
        matches!(
            self,
            Stored::New | Stored::Loaded(_) | Stored::Unreadable { moved: true }
        )
    }
}

/// Whether `name` has the shape of a temporary file [`Folder::replace`] writes, which a crash may leave behind.
pub fn is_temporary(name: &str) -> bool {
    name.starts_with('.') && name.ends_with(".tmp")
}

/// A directory the caller owns (`root`), and every operation on the files below it. A name is a `/`-separated
/// relative path. Links at or above the root are followed; below it a link (a symbolic link, or on Windows a
/// junction) is never followed: it reads as unopenable, and is removed, the link alone, before anything is written
/// at or below it. Operations another process can block are tried again as the [`Patience`] says.
#[derive(Clone)]
pub struct Folder {
    root: PathBuf,
    patience: Patience,
}

/// What is at a name, looked at without following a link.
enum Found {
    /// The system says nothing is there.
    Missing,
    /// A link at the name or at a folder above it.
    Link,
    /// The name's own metadata.
    Entry(Metadata),
    /// The look failed otherwise (a folder that cannot be searched, a file where a folder should be).
    Unknown,
}

impl Folder {
    /// The folder at `root`. Touches nothing.
    pub fn new(root: impl Into<PathBuf>, patience: Patience) -> Folder {
        Folder {
            root: root.into(),
            patience,
        }
    }

    /// The root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    // MARK: - Reading

    /// Reads the file at `name` (anything there but a folder or a link), at most `max_bytes + 1` bytes of it.
    /// `Missing` only when the system says nothing is there.
    pub fn read(&self, name: &str, max_bytes: u64) -> Read {
        let Ok(path) = self.path(name) else {
            return Read::Unopenable;
        };
        match self.look(name) {
            Found::Missing => return Read::Missing,
            Found::Entry(metadata) if !metadata.is_dir() => {}
            Found::Entry(_) | Found::Link | Found::Unknown => return Read::Unopenable,
        }
        let file = match self.patience.retry(|| File::open(&path)) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Read::Missing,
            Err(_) => return Read::Unopenable,
        };
        let mut bytes = Vec::new();
        if file
            .take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)
            .is_err()
        {
            return Read::Unopenable;
        }
        if bytes.len() as u64 > max_bytes {
            Read::TooLarge
        } else {
            Read::Bytes(bytes)
        }
    }

    /// Whether the system says nothing is at `name`: [`Folder::read`] would give `Missing`.
    pub fn is_missing(&self, name: &str) -> bool {
        self.path(name).is_ok() && matches!(self.look(name), Found::Missing)
    }

    /// The length of the regular file at `name`; `None` for anything else, a link included.
    pub fn len(&self, name: &str) -> Option<u64> {
        if self.path(name).is_err() {
            return None;
        }
        match self.look(name) {
            Found::Entry(metadata) if metadata.is_file() => Some(metadata.len()),
            _ => None,
        }
    }

    /// The file at `name` (anything there but a folder or a link), opened for reading; `None` when nothing is there.
    /// A link, a directory, or a file that cannot be opened is an error.
    pub fn open(&self, name: &str) -> io::Result<Option<File>> {
        let path = self.path(name)?;
        match self.look(name) {
            Found::Missing => return Ok(None),
            Found::Entry(metadata) if !metadata.is_dir() => {}
            Found::Entry(_) | Found::Link | Found::Unknown => return Err(not_a_file()),
        }
        match self.patience.retry(|| File::open(&path)) {
            Ok(file) => Ok(Some(file)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    // MARK: - Writing

    /// Makes the file at `name` hold `bytes`, whole or not at all: they go to a new temporary file beside it, which
    /// is flushed to the disk and renamed over the name. The root and the folders above are made if missing. On
    /// failure the temporary file is removed and the old file is exactly as it was.
    pub fn replace(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let path = self.path(name)?;
        self.make_parents(name)?;
        let (directory, last) = split(&path)?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        for attempt in 0..100 {
            let temporary = directory.join(format!(
                ".{last}.{}.{stamp}.{attempt}.tmp",
                std::process::id()
            ));
            let mut file = match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
            {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            };
            let written = file.write_all(bytes).and_then(|()| file.sync_all());
            drop(file);
            let renamed =
                written.and_then(|()| self.patience.retry(|| fs::rename(&temporary, &path)));
            if renamed.is_err() {
                let _ = self
                    .patience
                    .retry(|| absent_is_fine(fs::remove_file(&temporary)));
            }
            return renamed;
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    /// Creates or truncates the file at `name` and writes `bytes` in place, then flushes it. Not atomic: for a file
    /// whose reader takes anything but exactly these bytes as absent.
    pub fn write(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let path = self.path(name)?;
        self.make_parents(name)?;
        self.unlink_at(&path)?;
        let mut file = self.patience.retry(|| File::create(&path))?;
        file.write_all(bytes)?;
        file.sync_all()
    }

    /// Opens the file at `name` for writing at its end, making it and the folders above it if missing. Not in append
    /// mode, which on Windows would forbid emptying it.
    pub fn open_to_append(&self, name: &str) -> io::Result<File> {
        let path = self.path(name)?;
        self.make_parents(name)?;
        self.unlink_at(&path)?;
        let mut file = self.patience.retry(|| {
            OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(&path)
        })?;
        file.seek(SeekFrom::End(0))?;
        Ok(file)
    }

    /// Makes the folder at `name` and every folder above it, none of them a link.
    pub fn create_dirs(&self, name: &str) -> io::Result<()> {
        self.path(name)?;
        self.make_folders(name, segments(name).count())
    }

    // MARK: - Removing

    /// Moves the file at `name` (anything there but a folder or a link) beside itself to `<stem>-unreadable-<seconds since 1970>[-<n>][.<extension>]`,
    /// never over another file. Returns whether it moved.
    pub fn move_aside(&self, name: &str) -> bool {
        let Ok(path) = self.path(name) else {
            return false;
        };
        if !matches!(self.look(name), Found::Entry(metadata) if !metadata.is_dir()) {
            return false;
        }
        let Ok((directory, last)) = split(&path) else {
            return false;
        };
        let (stem, extension) = match last.rsplit_once('.') {
            Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
            _ => (last, String::new()),
        };
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        for attempt in 0..100 {
            let suffix = if attempt == 0 {
                String::new()
            } else {
                format!("-{attempt}")
            };
            let target = directory.join(format!("{stem}-unreadable-{seconds}{suffix}{extension}"));
            match self.patience.retry(|| fs::hard_link(&path, &target)) {
                Ok(()) => {
                    if self
                        .patience
                        .retry(|| absent_is_fine(fs::remove_file(&path)))
                        .is_ok()
                    {
                        return true;
                    }
                    // Both names hold the file: undo the new one, so nothing has moved.
                    let _ = self
                        .patience
                        .retry(|| absent_is_fine(fs::remove_file(&target)));
                    return false;
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                // No hard links on this file system: rename to a name the system says is free.
                Err(_) => match fs::symlink_metadata(&target) {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        return self.patience.retry(|| fs::rename(&path, &target)).is_ok();
                    }
                    _ => continue,
                },
            }
        }
        false
    }

    /// Removes the file at `name`; one already gone counts as removed, and a link is removed itself. A name below a
    /// linked folder is not below the root, so nothing is removed for it.
    pub fn remove(&self, name: &str) -> io::Result<()> {
        let path = self.path(name)?;
        match self.look_above(name) {
            Found::Missing | Found::Link => return Ok(()),
            Found::Entry(_) | Found::Unknown => {}
        }
        if is_link(&path) {
            return self.remove_link(&path);
        }
        self.patience
            .retry(|| absent_is_fine(fs::remove_file(&path)))
    }

    /// Removes the folder at `name` and everything in it, or the file or link there; one already gone counts as
    /// removed. Links inside are removed, never followed.
    pub fn remove_tree(&self, name: &str) -> io::Result<()> {
        let path = self.path(name)?;
        match self.look_above(name) {
            Found::Missing | Found::Link => return Ok(()),
            Found::Entry(_) | Found::Unknown => {}
        }
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Ok(metadata) if metadata.file_type().is_symlink() => self.remove_link(&path),
            Ok(metadata) if !metadata.is_dir() => self
                .patience
                .retry(|| absent_is_fine(fs::remove_file(&path))),
            _ => self
                .patience
                .retry(|| absent_is_fine(fs::remove_dir_all(&path))),
        }
    }

    /// Removes every temporary file [`Folder::replace`] writes for `name` (`.<last segment>.*.tmp`) in the name's
    /// folder, whoever wrote it, and returns how many went. For a store opening its file, before anything of its own
    /// can be writing it.
    pub fn remove_temporaries(&self, name: &str) -> usize {
        let Ok(path) = self.path(name) else {
            return 0;
        };
        let Ok((directory, last)) = split(&path) else {
            return 0;
        };
        if !matches!(self.look_above(name), Found::Entry(_)) {
            return 0;
        }
        let prefix = format!(".{last}.");
        let Ok(listing) = fs::read_dir(directory) else {
            return 0;
        };
        listing
            .filter_map(Result::ok)
            .filter(|entry| {
                let found = entry.file_name();
                let found = found.to_string_lossy();
                found.starts_with(&prefix)
                    && found.ends_with(".tmp")
                    && entry.file_type().is_ok_and(|t| !t.is_dir())
            })
            .filter(|entry| {
                let path = entry.path();
                self.patience
                    .retry(|| absent_is_fine(fs::remove_file(&path)))
                    .is_ok()
            })
            .count()
    }

    // MARK: - A store's file

    /// Opens a store's file by the one policy: removes the temporary files a crash left for it
    /// ([`Folder::remove_temporaries`]), reads it within `max_bytes`, and decodes it. Nothing there is `New`;
    /// something that cannot be read is `Unopenable` and left alone; bytes that do not decode, or more than
    /// `max_bytes`, are moved aside and `empty()` written in their place (nothing is written when it gives `None`, or
    /// when writing fails: the store's first change writes the file), or left in place when they cannot be moved.
    /// A store calls this when it opens, and again before a change while [`Stored::may_write`] is false.
    pub fn open_stored<T>(
        &self,
        name: &str,
        max_bytes: u64,
        decode: impl FnOnce(&[u8]) -> Option<T>,
        empty: impl FnOnce() -> Option<Vec<u8>>,
    ) -> Stored<T> {
        self.remove_temporaries(name);
        let decoded = match self.read(name, max_bytes) {
            Read::Missing => return Stored::New,
            Read::Unopenable => return Stored::Unopenable,
            Read::Bytes(bytes) => decode(&bytes),
            Read::TooLarge => None,
        };
        if let Some(value) = decoded {
            return Stored::Loaded(value);
        }
        if !self.move_aside(name) {
            return Stored::Unreadable { moved: false };
        }
        if let Some(bytes) = empty() {
            let _ = self.replace(name, &bytes);
        }
        Stored::Unreadable { moved: true }
    }

    // MARK: - Below the root

    /// `name` under the root, or `InvalidInput` when it is not a plain relative path.
    fn path(&self, name: &str) -> io::Result<PathBuf> {
        let plain = |segment: &str| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && !segment.contains(['\\', ':'])
        };
        if name.is_empty() || !name.split('/').all(plain) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(segments(name).fold(self.root.clone(), |path, segment| path.join(segment)))
    }

    /// What is at `name`, without following a link at it or above it.
    fn look(&self, name: &str) -> Found {
        let count = segments(name).count();
        self.look_through(name, count)
    }

    /// What is at the folder holding `name` (the root for a single segment), without following a link.
    fn look_above(&self, name: &str) -> Found {
        let count = segments(name).count();
        if count == 1 {
            return Found::Entry(match self.patience.retry(|| fs::metadata(&self.root)) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Found::Missing,
                Err(_) => return Found::Unknown,
            });
        }
        self.look_through(name, count - 1)
    }

    /// What is at the first `count` segments of `name`: a link at any of them is a link.
    fn look_through(&self, name: &str, count: usize) -> Found {
        let mut path = self.root.clone();
        let mut found = Found::Unknown;
        for (index, segment) in segments(name).take(count).enumerate() {
            path.push(segment);
            let metadata = match self.patience.retry(|| fs::symlink_metadata(&path)) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Found::Missing,
                Err(_) => return Found::Unknown,
            };
            if metadata.file_type().is_symlink() {
                return Found::Link;
            }
            if index + 1 < count && !metadata.is_dir() {
                return Found::Unknown;
            }
            found = Found::Entry(metadata);
        }
        found
    }

    /// Makes the root and the folders above `name`, replacing a link at any of them with a folder.
    fn make_parents(&self, name: &str) -> io::Result<()> {
        self.make_folders(name, segments(name).count() - 1)
    }

    /// Makes the root and the first `count` segments of `name` folders, replacing a link at any of them.
    fn make_folders(&self, name: &str, count: usize) -> io::Result<()> {
        self.patience.retry(|| fs::create_dir_all(&self.root))?;
        let mut path = self.root.clone();
        for segment in segments(name).take(count) {
            path.push(segment);
            match fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.file_type().is_symlink() => self.remove_link(&path)?,
                Ok(metadata) if metadata.is_dir() => continue,
                Ok(_) => return Err(not_a_file()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            match self.patience.retry(|| fs::create_dir(&path)) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => {}
                other => other?,
            }
        }
        Ok(())
    }

    /// Removes a link at `path` before something is written there, so the write never goes through it.
    fn unlink_at(&self, path: &Path) -> io::Result<()> {
        if is_link(path) {
            self.remove_link(path)?;
        }
        Ok(())
    }

    /// Removes the link at `path` itself: a file link with `remove_file`, and on Windows a directory link or junction
    /// with `remove_dir`, which removes the link and never what it leads to.
    fn remove_link(&self, path: &Path) -> io::Result<()> {
        self.patience.retry(|| {
            absent_is_fine(
                fs::remove_file(path).or_else(|error| match fs::remove_dir(path) {
                    Ok(()) => Ok(()),
                    Err(_) => Err(error),
                }),
            )
        })
    }
}

impl fmt::Debug for Folder {
    /// Shows no path: the root names the user's profile.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Folder")
            .field("patience", &self.patience)
            .finish_non_exhaustive()
    }
}

fn segments(name: &str) -> impl Iterator<Item = &str> {
    name.split('/')
}

/// The folder holding `path` and its last segment.
fn split(path: &Path) -> io::Result<(&Path, &str)> {
    match (path.parent(), path.file_name().and_then(|n| n.to_str())) {
        (Some(directory), Some(last)) => Ok((directory, last)),
        _ => Err(io::ErrorKind::InvalidInput.into()),
    }
}

fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

fn absent_is_fine(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

fn not_a_file() -> io::Error {
    io::Error::other("not a regular file below the folder")
}
