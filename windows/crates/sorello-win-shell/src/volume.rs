//! The free space on the volume that holds a folder, which the model download checks before it starts. The Win32
//! half asks `GetDiskFreeSpaceExW`; this module decides what it is asked about.

use crate::winpath;

/// The directory `GetDiskFreeSpaceExW` is asked about for `path`: the path with a trailing backslash added when it
/// has no trailing separator (Microsoft requires one on a UNC share, and it is harmless elsewhere). `None` when the
/// path is not absolute by Windows' rules or holds a NUL, which Windows could not be given.
pub fn free_space_directory(path: &str) -> Option<String> {
    if !winpath::is_absolute(path) || path.contains('\0') {
        return None;
    }
    if path.ends_with(winpath::is_separator) {
        Some(path.to_owned())
    } else {
        Some(format!("{path}\\"))
    }
}
