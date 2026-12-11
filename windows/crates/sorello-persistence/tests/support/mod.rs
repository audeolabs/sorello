//! What the contract tests share: a directory of the test's own, removed afterwards, and a deterministic generator
//! for the fuzz-style tests. Nothing here touches anything outside the system's temporary directory.
#![allow(dead_code, reason = "each test file uses part of this")]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// A new, empty directory under the system's temporary directory, removed when dropped.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> TempDir {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "sorello-persistence-test-{}-{}-{nanos}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("make the test's directory");
        TempDir(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The names in `relative`, sorted; empty when it does not exist.
    pub fn names(&self, relative: &str) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.0.join(relative))
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        #[cfg(unix)]
        restore_permissions(&self.0);
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Makes everything under `path` the owner's again, so a test that took permissions away can be cleaned up.
#[cfg(unix)]
fn restore_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.filter_map(Result::ok) {
            let child = entry.path();
            if child.is_dir() {
                restore_permissions(&child);
            } else {
                let _ = fs::set_permissions(&child, fs::Permissions::from_mode(0o600));
            }
        }
    }
}

/// Sets `path`'s Unix permission bits.
#[cfg(unix)]
pub fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("set permissions");
}

/// Whether this process ignores file permissions (root does), in which case the permission tests prove nothing.
#[cfg(unix)]
pub fn permissions_are_enforced() -> bool {
    let directory = TempDir::new();
    let file = directory.path().join("probe");
    fs::write(&file, b"x").expect("write the probe");
    set_mode(&file, 0o000);
    let enforced = fs::read(&file).is_err();
    set_mode(&file, 0o600);
    enforced
}

/// A small deterministic generator (xorshift), so fuzz-style tests are the same on every run.
pub struct Generator(u64);

impl Generator {
    pub fn new(seed: u64) -> Generator {
        Generator(seed | 1)
    }

    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    pub fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    /// Bytes that are often JSON-ish: drawn from JSON's punctuation, digits, a few words and any byte.
    pub fn bytes(&mut self, length: usize) -> Vec<u8> {
        const PIECES: [&[u8]; 14] = [
            b"{",
            b"}",
            b"[",
            b"]",
            b":",
            b",",
            b"\"",
            b"version",
            b"1",
            b"null",
            b"true",
            b"\"key\"",
            b"\"entries\"",
            b"\"macros\"",
        ];
        let mut bytes = Vec::with_capacity(length);
        while bytes.len() < length {
            if self.below(3) == 0 {
                bytes.push(self.next() as u8);
            } else {
                bytes.extend_from_slice(PIECES[self.below(PIECES.len())]);
            }
        }
        bytes
    }
}
