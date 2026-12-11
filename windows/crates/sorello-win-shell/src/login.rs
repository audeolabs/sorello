//! Launch at login: what the per-user Run value means. The registry is the only record of the setting; nothing here
//! remembers it. The Win32 half reads the two values raw and every decision about them is made here.

use std::fmt;

use crate::launch::LOGIN_ARGUMENT;
use crate::winpath;

/// The longest Run value data Windows accepts, in UTF-16 units: "a command line no longer than 260 characters"
/// (learn.microsoft.com, "Run and RunOnce Registry Keys").
pub const RUN_COMMAND_LIMIT: usize = 260;

/// `REG_SZ`, from `winnt.h`.
pub const REG_SZ: u32 = 1;
/// `REG_BINARY`, from `winnt.h`.
pub const REG_BINARY: u32 = 3;

/// Why an executable's path cannot be registered to launch at login.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RunCommandError {
    /// The path is not absolute by Windows' rules.
    NotAbsolute,
    /// The path holds a double quote or a control character, which the command line cannot carry.
    Unrepresentable,
    /// The command would be longer than [`RUN_COMMAND_LIMIT`].
    TooLong {
        /// How long it would be.
        utf16_units: usize,
    },
}

/// The Run value's data for `executable`: the path in double quotes, then a space and [`LOGIN_ARGUMENT`].
pub fn run_command(executable: &str) -> Result<String, RunCommandError> {
    if !winpath::is_absolute(executable) {
        return Err(RunCommandError::NotAbsolute);
    }
    if executable.chars().any(|c| c == '"' || c.is_control()) {
        return Err(RunCommandError::Unrepresentable);
    }
    let command = format!("\"{executable}\" {LOGIN_ARGUMENT}");
    let utf16_units = command.encode_utf16().count();
    if utf16_units > RUN_COMMAND_LIMIT {
        return Err(RunCommandError::TooLong { utf16_units });
    }
    Ok(command)
}

/// One registry value, as read and before it is interpreted.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum RegistryValue {
    /// The value, or its key, does not exist.
    Missing,
    /// The key or value exists but could not be read.
    Unreadable,
    /// The value's type (`REG_*`) and its bytes.
    Present {
        /// The registry type.
        kind: u32,
        /// The data, exactly as stored.
        data: Vec<u8>,
    },
}

/// What General shows for launch at login.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LoginItemState {
    /// The value is there, starts this executable, and is allowed in Startup apps.
    On,
    /// No value, or one that starts another path (a copy moved elsewhere), or one Sorello could not have written.
    Off,
    /// The value starts this executable, but the user turned it off in Startup apps. Only they can turn it on
    /// there: Sorello never writes that setting.
    OffInStartupApps,
    /// The state cannot be known or changed.
    Unavailable(LoginItemProblem),
}

/// Why launch at login is unavailable.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LoginItemProblem {
    /// A registry key or value could not be read.
    RegistryUnreadable,
    /// This executable's path is not known.
    ExecutableUnknown,
    /// This executable's path cannot be registered.
    PathUnrepresentable(RunCommandError),
}

/// The state of launch at login, from the Run value, the Startup apps value of the same name, and this executable's
/// path (`None` when it could not be read).
///
/// `Unavailable` when the executable is unknown or cannot be registered, or when either value that matters is
/// unreadable. `Off` when the Run value is missing, not a `REG_SZ` of valid UTF-16, or its first argument (parsed as
/// Windows parses a program name) is not `executable`, compared without regard to case. Otherwise
/// `OffInStartupApps` when the Startup apps value is binary with an odd first byte, and `On` when it is missing,
/// another type, empty or has an even first byte. The Startup apps value's meaning is undocumented; this reading
/// is unconfirmed until it is checked on Windows (`windows/VERIFICATION.md`, launch at login).
pub fn login_item_state(
    run: &RegistryValue,
    approved: &RegistryValue,
    executable: Option<&str>,
) -> LoginItemState {
    let Some(executable) = executable else {
        return LoginItemState::Unavailable(LoginItemProblem::ExecutableUnknown);
    };
    if let Err(problem) = run_command(executable) {
        return LoginItemState::Unavailable(LoginItemProblem::PathUnrepresentable(problem));
    }
    let command = match run {
        RegistryValue::Unreadable => {
            return LoginItemState::Unavailable(LoginItemProblem::RegistryUnreadable);
        }
        RegistryValue::Missing => return LoginItemState::Off,
        RegistryValue::Present { kind, data } => match (*kind, decode_reg_sz(data)) {
            (REG_SZ, Some(command)) => command,
            _ => return LoginItemState::Off,
        },
    };
    if !winpath::same_path(&program_name(&command), executable) {
        return LoginItemState::Off;
    }
    match approved {
        RegistryValue::Unreadable => {
            LoginItemState::Unavailable(LoginItemProblem::RegistryUnreadable)
        }
        RegistryValue::Present {
            kind: REG_BINARY,
            data,
        } if data.first().is_some_and(|b| b % 2 == 1) => LoginItemState::OffInStartupApps,
        RegistryValue::Missing | RegistryValue::Present { .. } => LoginItemState::On,
    }
}

/// A `REG_SZ` value's text: little-endian UTF-16 up to the first NUL, which Windows may or may not have stored.
/// `None` for an odd number of bytes or invalid UTF-16.
fn decode_reg_sz(data: &[u8]) -> Option<String> {
    let (pairs, []) = data.as_chunks::<2>() else {
        return None;
    };
    let units: Vec<u16> = pairs
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .take_while(|&unit| unit != 0)
        .collect();
    String::from_utf16(&units).ok()
}

/// The program name at the start of `command`, as Windows reads `argv[0]`: it ends at the first space or tab outside
/// double quotes; the quotes themselves are dropped and backslashes are literal (learn.microsoft.com, "Parsing C
/// command-line arguments").
fn program_name(command: &str) -> String {
    let mut name = String::new();
    let mut quoted = false;
    for c in command.chars() {
        match c {
            '"' => quoted = !quoted,
            ' ' | '\t' if !quoted => break,
            _ => name.push(c),
        }
    }
    name
}

/// Why turning launch at login on or off did not happen. Carries no path.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LoginItemWriteError {
    /// This executable's path is not known.
    ExecutableUnknown,
    /// This executable's path cannot be registered.
    PathUnrepresentable(RunCommandError),
    /// The registry refused the change; the number is the Win32 error.
    Registry(u32),
}

impl fmt::Display for LoginItemWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoginItemWriteError::ExecutableUnknown => {
                f.write_str("Sorello's own path could not be read")
            }
            LoginItemWriteError::PathUnrepresentable(_) => {
                f.write_str("Sorello's path cannot be used to launch it at login")
            }
            LoginItemWriteError::Registry(code) => {
                write!(f, "Windows refused the change (error {code})")
            }
        }
    }
}

impl std::error::Error for LoginItemWriteError {}

/// What a change of launch at login came to: the state read back afterwards, and whether the write itself worked.
/// The state is what General shows either way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LoginItemChange {
    /// The state read back after the attempt.
    pub state: LoginItemState,
    /// Whether the value was written or deleted.
    pub written: Result<(), LoginItemWriteError>,
}
