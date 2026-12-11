//! Setting and removing a variable in this process's environment (ruling A29).

use windows::Win32::Foundation::ERROR_ENVVAR_NOT_FOUND;
use windows::Win32::System::Environment::SetEnvironmentVariableW;
use windows::core::PCWSTR;

use super::win32_code;
use crate::{EnvironmentError, environment_name, environment_strings};

/// Sets `name` to `value` in this process's environment block, from any thread. A later `std::env::var` in this
/// process sees it (std reads the block with `GetEnvironmentVariableW`), and so does every child process started
/// afterwards, which inherits the block. It does not change the user's or the system's variables, the registry, or
/// any other running process ("This function has no effect on the system environment variables or the environment
/// variables of other processes"). Refused before the call as [`environment_strings`] says; otherwise Windows' answer
/// is returned.
pub fn set_process_variable(name: &str, value: &str) -> Result<(), EnvironmentError> {
    let (name, value) = environment_strings(name, value)?;
    // SAFETY: both strings are NUL-terminated UTF-16 and outlive the call, which copies them into the block.
    unsafe { SetEnvironmentVariableW(PCWSTR(name.as_ptr()), PCWSTR(value.as_ptr())) }
        .map_err(|error| EnvironmentError::System(win32_code(&error)))
}

/// Removes `name` from this process's environment block, from any thread: `SetEnvironmentVariableW` with a null value
/// ("If this parameter is NULL, the variable is deleted from the current process's environment"). Windows looks names
/// up without regard to case. How many entries one call removes when a block holds two spellings of one name (which
/// only a parent that built the block itself can cause) is not documented, so a caller that must leave none reads the
/// block again. A name that is not there is success. Like the setter it changes this process only: later `std::env::var` calls here and children
/// started afterwards no longer see it; the user's and the system's variables, the registry and other processes keep
/// theirs. Refused before the call as [`environment_name`] says; otherwise Windows' answer is returned.
pub fn remove_process_variable(name: &str) -> Result<(), EnvironmentError> {
    let name = environment_name(name)?;
    // SAFETY: the name is NUL-terminated UTF-16 and outlives the call; a null value asks for a deletion.
    match unsafe { SetEnvironmentVariableW(PCWSTR(name.as_ptr()), PCWSTR::null()) } {
        Ok(()) => Ok(()),
        Err(error) => match win32_code(&error) {
            // Deleting a missing variable succeeds on Windows (std's own `remove_var` panics on any failure and is
            // tested there on variables that are not set); should a version answer ERROR_ENVVAR_NOT_FOUND, the
            // variable is gone all the same.
            code if code == ERROR_ENVVAR_NOT_FOUND.0 => Ok(()),
            code => Err(EnvironmentError::System(code)),
        },
    }
}
