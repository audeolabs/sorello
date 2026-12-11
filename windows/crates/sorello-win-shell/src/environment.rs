//! Setting and removing a variable in this process's environment (ruling A29). The Win32 half makes one
//! `SetEnvironmentVariableW` call; this module decides what is refused before it and encodes what it is given.

/// Why a variable was not set or removed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EnvironmentError {
    /// The name is empty.
    EmptyName,
    /// The name holds `=`, which no environment variable's name may ("The name of an environment variable cannot
    /// include an equal sign", learn.microsoft.com, "Environment Variables").
    EqualsInName,
    /// The name or the value holds NUL, which would end the string Windows reads early.
    Nul,
    /// Windows refused the call: the Win32 error number.
    System(u32),
}

/// A variable's name as `SetEnvironmentVariableW` takes it: UTF-16 ending in one NUL. Refused when it is empty or holds
/// `=` or NUL.
pub fn environment_name(name: &str) -> Result<Vec<u16>, EnvironmentError> {
    if name.is_empty() {
        return Err(EnvironmentError::EmptyName);
    }
    if name.contains('\0') {
        return Err(EnvironmentError::Nul);
    }
    if name.contains('=') {
        return Err(EnvironmentError::EqualsInName);
    }
    Ok(wide(name))
}

/// The name and the value as `SetEnvironmentVariableW` takes them: UTF-16, each ending in one NUL. Refused, before any
/// call, when the name is as [`environment_name`] refuses, or the value holds NUL. An empty value is encoded as it is:
/// it is not a deletion, which only a null pointer asks for.
pub fn environment_strings(
    name: &str,
    value: &str,
) -> Result<(Vec<u16>, Vec<u16>), EnvironmentError> {
    let name = environment_name(name)?;
    if value.contains('\0') {
        return Err(EnvironmentError::Nul);
    }
    Ok((name, wide(value)))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
