//! Checking files against the pin: reading and hashing within a bound. How files are opened, written and removed,
//! and how long another process holding one is waited out, is `sorello-files`'; this crate uses `Patience::long`,
//! because a virus scanner reads a freshly written 100 MB file.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use sorello_files::Patience;

/// How much is read at a time while hashing.
const BLOCK: usize = 1 << 20;

/// `relative`, a checked `/`-separated path, under `root`, one segment at a time.
pub(crate) fn under(root: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(root.to_path_buf(), |path, segment| path.join(segment))
}

/// What a file holds, checked against an exact size and SHA-256.
pub(crate) enum Check<T> {
    /// It matches.
    Matches(T),
    /// There is no such file.
    Absent,
    /// It has another size or another SHA-256.
    Differs,
}

/// Opens the file at `path` for reading, waiting while another process holds it (a backup tool, a scanner), so a
/// file held for a moment is not taken for damage; `None` when there is none.
pub(crate) fn open_patiently(path: &Path) -> io::Result<Option<File>> {
    match Patience::long().retry(|| File::open(path)) {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Reads the whole of `file` if it is exactly `size` bytes with SHA-256 `sha256`. Reads at most one byte past
/// `size`, so a huge file is not read whole to be refused.
pub(crate) fn read_checked(
    file: Option<File>,
    size: u64,
    sha256: &str,
) -> io::Result<Check<Vec<u8>>> {
    let Some(file) = file else {
        return Ok(Check::Absent);
    };
    let mut bytes = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
    file.take(size.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != size || hex(&Sha256::digest(&bytes)) != sha256 {
        return Ok(Check::Differs);
    }
    Ok(Check::Matches(bytes))
}

/// Whether `file` is exactly `size` bytes with SHA-256 `sha256`, reading it a block at a time and asking `go_on`
/// before each block (a `false` gives `Interrupted`).
pub(crate) fn hash_checked(
    file: Option<File>,
    size: u64,
    sha256: &str,
    go_on: &dyn Fn() -> bool,
) -> io::Result<Check<()>> {
    let Some(file) = file else {
        return Ok(Check::Absent);
    };
    let mut hasher = Sha256::new();
    let read = feed(file.take(size.saturating_add(1)), &mut hasher, go_on)?;
    if read != size || hex(&hasher.finalize()) != sha256 {
        return Ok(Check::Differs);
    }
    Ok(Check::Matches(()))
}

/// Feeds everything `reader` holds to `hasher`, asking `go_on` before each block; returns the bytes read.
pub(crate) fn feed(
    mut reader: impl Read,
    hasher: &mut Sha256,
    go_on: &dyn Fn() -> bool,
) -> io::Result<u64> {
    let mut buffer = vec![0u8; BLOCK];
    let mut total = 0u64;
    loop {
        if !go_on() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let count = match reader.read(&mut buffer) {
            Ok(0) => return Ok(total),
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        hasher.update(&buffer[..count]);
        total += count as u64;
    }
}

/// Lowercase hexadecimal.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
