//! The process's AppUserModelID, and the data folder under Local AppData (ruling W3).

use std::path::PathBuf;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
    SetCurrentProcessExplicitAppUserModelID,
};
use windows::core::PCWSTR;

use super::wide;
use crate::{DataFolderError, Identity};

/// Sets the process's AppUserModelID to `identity`'s. Call it first in `main`, before any window exists, as Microsoft
/// requires. A failure is returned as its `HRESULT` for the caller to ignore: taskbar grouping then falls back to
/// Windows' own heuristics.
pub fn set_app_user_model_id(identity: &Identity) -> Result<(), i32> {
    let id = wide(identity.app_user_model_id());
    // SAFETY: `id` is NUL-terminated and outlives the call; Windows copies it.
    unsafe { SetCurrentProcessExplicitAppUserModelID(PCWSTR(id.as_ptr())) }
        .map_err(|error| error.code().0)
}

/// `identity`'s data folder, created if it is missing, with default security (the profile's permissions). Found
/// with `SHGetKnownFolderPath(FOLDERID_LocalAppData)`, never the `LOCALAPPDATA` variable, which a parent process can
/// change.
pub fn data_folder(identity: &Identity) -> Result<PathBuf, DataFolderError> {
    // SAFETY: the GUID is a static; no token is passed (the current user's folder). On success Windows allocates the
    // string, which is freed below.
    let path = unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None) }
        .map_err(|error| DataFolderError::KnownFolder(error.code().0))?;
    // SAFETY: on success `path` is a valid NUL-terminated string until it is freed.
    let text = unsafe { path.to_string() };
    // SAFETY: `path` was allocated by SHGetKnownFolderPath and is freed once, here, after its last use above.
    unsafe { CoTaskMemFree(Some(path.0.cast_const().cast())) };
    let text = text.map_err(|_| DataFolderError::Unrepresentable)?;
    let folder = identity.data_folder(&text)?;
    std::fs::create_dir_all(&folder).map_err(|error| DataFolderError::Create(error.kind()))?;
    Ok(folder)
}
