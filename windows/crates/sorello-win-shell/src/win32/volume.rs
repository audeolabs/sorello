//! The bytes free on a volume, for the model download's check before it starts.

use std::path::Path;

use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::core::PCWSTR;

use super::wide;
use crate::free_space_directory;

/// The bytes free to this user (quotas counted) on the volume that holds `path`, an existing folder: what the model
/// download's `FreeSpace` asks. `None` when the path is not absolute, not valid Unicode, or Windows does not say, in
/// which case the download skips its check.
pub fn free_space(path: &Path) -> Option<u64> {
    let directory = wide(&free_space_directory(path.to_str()?)?);
    let mut free = 0u64;
    // SAFETY: `directory` is NUL-terminated and outlives the call; `free` is valid for the write; the two totals are
    // not asked for.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(directory.as_ptr()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}
