//! Who this build is (ruling W3), and where its files live.

use std::fmt;
use std::path::PathBuf;

use crate::winpath;

/// Which identity this executable was built as. Chosen when it is built, never at run time.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Channel {
    /// "Sorello Dev": every build unless the release channel is asked for.
    Development,
    /// "Sorello".
    Release,
}

impl Channel {
    /// The channel of this build: `Release` only when `SORELLO_CHANNEL` was exactly `release` when this crate was
    /// compiled, `Development` otherwise.
    pub const BUILT: Channel = Channel::from_build_setting(option_env!("SORELLO_CHANNEL"));

    /// The channel a value of `SORELLO_CHANNEL` asks for: `Release` for exactly `release`, `Development` for
    /// anything else and for no value.
    pub const fn from_build_setting(value: Option<&str>) -> Channel {
        let Some(value) = value else {
            return Channel::Development;
        };
        let (value, wanted) = (value.as_bytes(), b"release");
        if value.len() != wanted.len() {
            return Channel::Development;
        }
        let mut i = 0;
        while i < wanted.len() {
            if value[i] != wanted[i] {
                return Channel::Development;
            }
            i += 1;
        }
        Channel::Release
    }
}

/// Everything that tells the two identities apart, so both can be installed and run side by side. No field of one
/// equals the same field of the other. Only [`Identity::of`] makes one.
#[derive(PartialEq, Eq, Debug)]
pub struct Identity {
    display_name: &'static str,
    executable_name: &'static str,
    app_user_model_id: &'static str,
    machine_name: &'static str,
    data_folder_name: &'static str,
}

const DEVELOPMENT: Identity = Identity {
    display_name: "Sorello Dev",
    executable_name: "Sorello Dev.exe",
    app_user_model_id: "AudeoLabs.Sorello.Dev",
    machine_name: "com.audeolabs.sorello.dev",
    data_folder_name: "Sorello Dev",
};

const RELEASE: Identity = Identity {
    display_name: "Sorello",
    executable_name: "Sorello.exe",
    app_user_model_id: "AudeoLabs.Sorello",
    machine_name: "com.audeolabs.sorello",
    data_folder_name: "Sorello",
};

impl Identity {
    /// The identity of `channel`.
    pub const fn of(channel: Channel) -> &'static Identity {
        match channel {
            Channel::Development => &DEVELOPMENT,
            Channel::Release => &RELEASE,
        }
    }

    /// The name people see: "Sorello" or "Sorello Dev". It is also the name of the launch at login value.
    pub const fn display_name(&self) -> &'static str {
        self.display_name
    }

    /// The executable's file name.
    pub const fn executable_name(&self) -> &'static str {
        self.executable_name
    }

    /// The AppUserModelID: no spaces, at most 128 characters, no version part, so an update keeps it.
    pub const fn app_user_model_id(&self) -> &'static str {
        self.app_user_model_id
    }

    /// The ASCII name that prefixes this identity's named objects (window classes, the instance mutex,
    /// registered messages), so the two identities never share one.
    pub const fn machine_name(&self) -> &'static str {
        self.machine_name
    }

    /// `<local_app_data>\<data folder name>`: the folder that holds everything Sorello keeps. `local_app_data`
    /// is the Local AppData known folder, as text; it must be absolute by Windows' rules.
    pub fn data_folder(&self, local_app_data: &str) -> Result<PathBuf, DataFolderError> {
        if !winpath::is_absolute(local_app_data) {
            return Err(DataFolderError::NotAbsolute);
        }
        let base = local_app_data.trim_end_matches(winpath::is_separator);
        Ok(PathBuf::from(format!("{base}\\{}", self.data_folder_name)))
    }
}

/// Why there is no data folder. Carries no path.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DataFolderError {
    /// Windows did not give the Local AppData folder; the number is the `HRESULT`.
    KnownFolder(i32),
    /// The folder Windows gave is not valid Unicode.
    Unrepresentable,
    /// The folder Windows gave is not an absolute path.
    NotAbsolute,
    /// The data folder could not be created.
    Create(std::io::ErrorKind),
}

impl fmt::Display for DataFolderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DataFolderError::KnownFolder(code) => {
                write!(
                    f,
                    "Windows did not say where the local app data folder is (0x{code:08X})"
                )
            }
            DataFolderError::Unrepresentable => {
                f.write_str("the local app data folder's path cannot be read")
            }
            DataFolderError::NotAbsolute => {
                f.write_str("the local app data folder's path is not absolute")
            }
            DataFolderError::Create(kind) => {
                write!(f, "the data folder could not be created ({kind})")
            }
        }
    }
}

impl std::error::Error for DataFolderError {}
