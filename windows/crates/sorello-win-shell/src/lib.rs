//! What Windows gives the rest of Sorello: the state of the session (locked, disconnected, about to sleep, the secure
//! desktop), a window's integrity level, the tag on Sorello's own input events, who this build is and where its files
//! live, the free space on a volume, launch at login, the desktop's look (the monitor in front, animation and contrast
//! settings, the taskbar's theme), the local time's offset from UTC, a variable in this process's environment, the
//! model download's connection, and playing a recording.
//!
//! Every decision is in the modules that build on every platform and are tested on the Mac. The Win32 half
//! (`cfg(windows)`) gathers facts, hands them to those modules, and does what they decide. It is the only code in
//! this crate allowed `unsafe`. One of its files, `win32/winhttp.rs`, holds every WinHTTP call: the app's only network
//! code.
//!
//! The tray icon, the single running copy, session end and the app's own windows are not here yet.
#![cfg_attr(not(windows), forbid(unsafe_code))]
#![cfg_attr(windows, deny(unsafe_code))]

#[cfg(any(windows, test))]
mod call_gate;
mod diagnostics;
mod environment;
#[cfg(any(windows, test))]
mod http;
mod identity;
mod injected;
mod integrity;
mod launch;
mod login;
mod look;
mod playback;
mod session;
#[cfg(any(windows, test))]
mod unwind;
mod volume;
mod winpath;
mod zone;

#[cfg(windows)]
#[allow(unsafe_code)]
mod win32;

pub use diagnostics::ShellDiagnostic;
pub use environment::{EnvironmentError, environment_name, environment_strings};
pub use identity::{Channel, DataFolderError, Identity};
pub use injected::INJECTED_TAG;
pub use integrity::{Elevation, IntegrityLevel, elevation};
pub use launch::{FirstWindow, LOGIN_ARGUMENT, LaunchKind, first_window, launch_kind};
pub use login::{
    LoginItemChange, LoginItemProblem, LoginItemState, LoginItemWriteError, REG_BINARY, REG_SZ,
    RUN_COMMAND_LIMIT, RegistryValue, RunCommandError, login_item_state, run_command,
};
pub use look::{
    BASE_DPI, DesktopAppearance, DesktopDisplay, DipRect, DisplayReading, HCF_HIGHCONTRASTON,
    MAX_SCALE, PixelRect, REG_DWORD, desktop_appearance, display, uses_light_taskbar,
};
pub use playback::{
    AudioOut, PlayEnd, PlaybackFailure, PlaybackReport, Player, ReportSink, SAMPLE_RATE, to_pcm16,
};
pub use session::{
    InputDesktop, Interruption, PowerChange, SessionChange, SessionFacts, SessionPresence,
    SystemNotice, SystemTracker, input_desktop, session_presence,
};
pub use volume::free_space_directory;
pub use zone::{
    MAX_OFFSET_MINUTES, TIME_ZONE_ID_DAYLIGHT, TIME_ZONE_ID_STANDARD, TIME_ZONE_ID_UNKNOWN,
    ZoneReading, ZoneTime, utc_offset,
};

#[cfg(windows)]
pub use win32::*;
