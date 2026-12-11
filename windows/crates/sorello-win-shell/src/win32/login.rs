//! Launch at login through the per-user Run key. Reads the two values raw; `login_item_state` decides.

use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE,
    REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::PCWSTR;

use super::wide;
use crate::{
    Identity, LoginItemChange, LoginItemState, LoginItemWriteError, RegistryValue,
    login_item_state, run_command,
};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const STARTUP_APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
/// The largest value read, in bytes: a Run value is at most 260 characters, a Startup apps value 12 bytes.
const VALUE_LIMIT: u32 = 4096;
/// How many times a value that grew between the size query and the read is read again.
const READ_ATTEMPTS: usize = 3;

/// Launch at login for one identity. Holds no state: every answer is read from the registry when asked.
#[derive(Clone, Copy, Debug)]
pub struct LaunchAtLogin {
    identity: &'static Identity,
}

impl LaunchAtLogin {
    /// Launch at login for `identity`, whose display name names the value.
    pub fn new(identity: &'static Identity) -> LaunchAtLogin {
        LaunchAtLogin { identity }
    }

    /// The state now, read from the Run value, the Startup apps value and this executable's path.
    pub fn state(&self) -> LoginItemState {
        let name = self.identity.display_name();
        let run = read_value(RUN_KEY, name);
        let approved = read_value(STARTUP_APPROVED_KEY, name);
        login_item_state(&run, &approved, current_executable().as_deref())
    }

    /// Turns launch at login on (writes the Run value for this executable, replacing one for another path) or off
    /// (deletes it). Never writes the Startup apps value. Returns the state read back afterwards either way.
    pub fn set(&self, on: bool) -> LoginItemChange {
        let written = if on { self.write() } else { self.delete() };
        LoginItemChange {
            state: self.state(),
            written,
        }
    }

    fn write(&self) -> Result<(), LoginItemWriteError> {
        let executable = current_executable().ok_or(LoginItemWriteError::ExecutableUnknown)?;
        let command = run_command(&executable).map_err(LoginItemWriteError::PathUnrepresentable)?;
        let data: Vec<u8> = wide(&command)
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect();
        let key = Key::create(RUN_KEY, KEY_SET_VALUE)
            .map_err(|code| LoginItemWriteError::Registry(code.0))?;
        let name = wide(self.identity.display_name());
        // SAFETY: `key` is open with KEY_SET_VALUE; `name` is NUL-terminated; `data` is the REG_SZ bytes with their
        // terminating NUL, as RegSetValueExW requires.
        let result =
            unsafe { RegSetValueExW(key.0, PCWSTR(name.as_ptr()), None, REG_SZ, Some(&data)) };
        check(result).map_err(|code| LoginItemWriteError::Registry(code.0))
    }

    fn delete(&self) -> Result<(), LoginItemWriteError> {
        let key = match Key::open(RUN_KEY, KEY_SET_VALUE) {
            Ok(key) => key,
            Err(ERROR_FILE_NOT_FOUND) => return Ok(()),
            Err(code) => return Err(LoginItemWriteError::Registry(code.0)),
        };
        let name = wide(self.identity.display_name());
        // SAFETY: `key` is open with KEY_SET_VALUE; `name` is NUL-terminated.
        match check(unsafe { RegDeleteValueW(key.0, PCWSTR(name.as_ptr())) }) {
            Ok(()) | Err(ERROR_FILE_NOT_FOUND) => Ok(()),
            Err(code) => Err(LoginItemWriteError::Registry(code.0)),
        }
    }

    /// Opens Settings at Startup apps, where the user can turn Sorello back on. `false` when Windows refused. May be
    /// called from any thread; it initialises COM for the call as Microsoft asks for ShellExecute, and leaves the
    /// thread's apartment as it found it.
    pub fn open_startup_apps() -> bool {
        // SAFETY: no reserved pointer. ShellExecute may hand the URI to shell extensions that need a single-threaded
        // apartment; S_OK and S_FALSE are balanced by CoUninitialize below, and a thread already in another
        // apartment (RPC_E_CHANGED_MODE) is left as it is.
        let com =
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        let opened = Self::shell_execute_startup_apps();
        if com.is_ok() {
            // SAFETY: balances the successful CoInitializeEx above, on the same thread.
            unsafe { CoUninitialize() };
        }
        opened
    }

    fn shell_execute_startup_apps() -> bool {
        let operation = wide("open");
        let target = wide("ms-settings:startupapps");
        // SAFETY: both strings are NUL-terminated and outlive the call; the other pointers are null.
        let result = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(operation.as_ptr()),
                PCWSTR(target.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        // ShellExecuteW: "If the function succeeds, it returns a value greater than 32."
        result.0 as usize > 32
    }
}

/// This executable's full path (`GetModuleFileNameW`, through `std`), or `None` when it cannot be read as Unicode.
fn current_executable() -> Option<String> {
    std::env::current_exe()
        .ok()?
        .into_os_string()
        .into_string()
        .ok()
}

/// An open registry key, closed on drop.
struct Key(HKEY);

impl Key {
    fn open(path: &str, access: REG_SAM_FLAGS) -> Result<Key, WIN32_ERROR> {
        let path = wide(path);
        let mut key = HKEY::default();
        // SAFETY: `path` is NUL-terminated; `key` is valid for the write and closed by Drop.
        check(unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(path.as_ptr()),
                None,
                access,
                &mut key,
            )
        })?;
        Ok(Key(key))
    }

    fn create(path: &str, access: REG_SAM_FLAGS) -> Result<Key, WIN32_ERROR> {
        let path = wide(path);
        let mut key = HKEY::default();
        // SAFETY: `path` is NUL-terminated; `key` is valid for the write and closed by Drop; no class, default
        // security, and no disposition wanted.
        check(unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(path.as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                access,
                None,
                &mut key,
                None,
            )
        })?;
        Ok(Key(key))
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key was opened by `open` or `create` and is closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn check(result: WIN32_ERROR) -> Result<(), WIN32_ERROR> {
    if result == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(result)
    }
}

/// One value of a key under HKEY_CURRENT_USER, raw. A missing key or value is `Missing`; any other failure, and a
/// value larger than [`VALUE_LIMIT`], is `Unreadable`.
pub(super) fn read_value(path: &str, name: &str) -> RegistryValue {
    let key = match Key::open(path, KEY_QUERY_VALUE) {
        Ok(key) => key,
        Err(ERROR_FILE_NOT_FOUND) => return RegistryValue::Missing,
        Err(_) => return RegistryValue::Unreadable,
    };
    let name = wide(name);
    for _ in 0..READ_ATTEMPTS {
        let mut size = 0u32;
        // SAFETY: `key` is open with KEY_QUERY_VALUE; with no data buffer the call only reports the size.
        match check(unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR(name.as_ptr()),
                None,
                None,
                None,
                Some(&mut size),
            )
        }) {
            Ok(()) => {}
            Err(ERROR_FILE_NOT_FOUND) => return RegistryValue::Missing,
            Err(_) => return RegistryValue::Unreadable,
        }
        if size > VALUE_LIMIT {
            return RegistryValue::Unreadable;
        }
        let mut data = vec![0u8; size as usize];
        let mut kind = REG_VALUE_TYPE::default();
        // SAFETY: `data` is valid for `size` bytes of writes; `kind` and `size` are valid for their writes.
        let result = unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut kind),
                Some(data.as_mut_ptr()),
                Some(&mut size),
            )
        };
        match check(result) {
            Ok(()) => {
                data.truncate(size as usize);
                return RegistryValue::Present { kind: kind.0, data };
            }
            // It grew since the size was asked; ask again.
            Err(ERROR_MORE_DATA) => continue,
            Err(ERROR_FILE_NOT_FOUND) => return RegistryValue::Missing,
            Err(_) => return RegistryValue::Unreadable,
        }
    }
    RegistryValue::Unreadable
}
