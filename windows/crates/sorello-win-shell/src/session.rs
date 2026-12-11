//! The state of the Windows session as the other adapters need it: locked or not, active or disconnected, about to
//! sleep, and whether another desktop holds the input. The Win32 half registers for the notifications once, decodes
//! them here, and reads the rest when asked.

/// `WTS_*` codes carried in `WM_WTSSESSION_CHANGE`'s `wParam`, from `winuser.h`.
mod wts {
    pub const CONSOLE_CONNECT: usize = 0x1;
    pub const CONSOLE_DISCONNECT: usize = 0x2;
    pub const REMOTE_CONNECT: usize = 0x3;
    pub const REMOTE_DISCONNECT: usize = 0x4;
    pub const SESSION_LOGON: usize = 0x5;
    pub const SESSION_LOGOFF: usize = 0x6;
    pub const SESSION_LOCK: usize = 0x7;
    pub const SESSION_UNLOCK: usize = 0x8;
    /// `WTSActive`, from `wtsapi32.h`'s `WTS_CONNECTSTATE_CLASS`.
    pub const ACTIVE: i32 = 0;
    /// `WTS_SESSIONSTATE_LOCK` and `WTS_SESSIONSTATE_UNLOCK`, from `wtsapi32.h`. Reversed on Windows 7, which
    /// Sorello does not support.
    pub const SESSIONSTATE_LOCK: u32 = 0;
    pub const SESSIONSTATE_UNLOCK: u32 = 1;
}

/// `PBT_*` codes carried in `WM_POWERBROADCAST`'s `wParam`, from `winuser.h`.
mod pbt {
    pub const APMSUSPEND: usize = 0x4;
    pub const APMRESUMESUSPEND: usize = 0x7;
    pub const APMRESUMEAUTOMATIC: usize = 0x12;
}

/// A session change, decoded from `WM_WTSSESSION_CHANGE`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SessionChange {
    /// `WTS_SESSION_LOCK`.
    Lock,
    /// `WTS_SESSION_UNLOCK`.
    Unlock,
    /// `WTS_CONSOLE_CONNECT`.
    ConsoleConnect,
    /// `WTS_CONSOLE_DISCONNECT`: another user was switched to, or the session moved to a remote client.
    ConsoleDisconnect,
    /// `WTS_REMOTE_CONNECT`.
    RemoteConnect,
    /// `WTS_REMOTE_DISCONNECT`.
    RemoteDisconnect,
    /// `WTS_SESSION_LOGON`.
    Logon,
    /// `WTS_SESSION_LOGOFF`.
    Logoff,
    /// Any other code.
    Other,
}

impl SessionChange {
    /// The change a `WM_WTSSESSION_CHANGE` `wParam` names.
    pub fn from_wparam(code: usize) -> SessionChange {
        match code {
            wts::SESSION_LOCK => SessionChange::Lock,
            wts::SESSION_UNLOCK => SessionChange::Unlock,
            wts::CONSOLE_CONNECT => SessionChange::ConsoleConnect,
            wts::CONSOLE_DISCONNECT => SessionChange::ConsoleDisconnect,
            wts::REMOTE_CONNECT => SessionChange::RemoteConnect,
            wts::REMOTE_DISCONNECT => SessionChange::RemoteDisconnect,
            wts::SESSION_LOGON => SessionChange::Logon,
            wts::SESSION_LOGOFF => SessionChange::Logoff,
            _ => SessionChange::Other,
        }
    }
}

/// A power change, decoded from `WM_POWERBROADCAST`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PowerChange {
    /// `PBT_APMSUSPEND`: the system is about to suspend.
    Suspend,
    /// `PBT_APMRESUMEAUTOMATIC`: the system resumed, sent on every resume.
    ResumeAutomatic,
    /// `PBT_APMRESUMESUSPEND`: the system resumed because of the user.
    ResumeSuspend,
    /// Any other code.
    Other,
}

impl PowerChange {
    /// The change a `WM_POWERBROADCAST` `wParam` names.
    pub fn from_wparam(code: usize) -> PowerChange {
        match code {
            pbt::APMSUSPEND => PowerChange::Suspend,
            pbt::APMRESUMEAUTOMATIC => PowerChange::ResumeAutomatic,
            pbt::APMRESUMESUSPEND => PowerChange::ResumeSuspend,
            _ => PowerChange::Other,
        }
    }
}

/// A notification the system sent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SystemNotice {
    /// From `WM_WTSSESSION_CHANGE`.
    Session(SessionChange),
    /// From `WM_POWERBROADCAST`.
    Power(PowerChange),
}

/// Something that must stop a dictation now, because the user is no longer at this session: a toggle recording must
/// not go on behind a lock screen or through sleep. Nothing resumes by itself after one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Interruption {
    /// The session locked.
    Locked,
    /// The session left the console (another user was switched to).
    ConsoleDisconnected,
    /// The session's remote client disconnected.
    RemoteDisconnected,
    /// The user is logging off.
    LoggedOff,
    /// The system is about to suspend.
    Suspending,
}

/// What the notifications have said so far. Only the notifications can tell that the system is about to suspend;
/// everything else about the session is read when asked.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct SystemTracker {
    suspending: bool,
}

impl SystemTracker {
    /// A tracker that has heard nothing: not suspending.
    pub fn new() -> SystemTracker {
        SystemTracker::default()
    }

    /// Takes in `notice` and returns the interruption it causes, if any: lock, console disconnect, remote disconnect,
    /// logoff and suspend interrupt; nothing else does. A suspend heard again before a resume (Windows may deliver
    /// it both to the registration and as a broadcast) interrupts only once. Either resume ends the suspension, and
    /// so does an unlock, since a user unlocking is proof the system is awake even if a resume was missed.
    pub fn notice(&mut self, notice: SystemNotice) -> Option<Interruption> {
        match notice {
            SystemNotice::Power(PowerChange::Suspend) => {
                let first = !self.suspending;
                self.suspending = true;
                first.then_some(Interruption::Suspending)
            }
            SystemNotice::Power(PowerChange::ResumeAutomatic | PowerChange::ResumeSuspend)
            | SystemNotice::Session(SessionChange::Unlock) => {
                self.suspending = false;
                None
            }
            SystemNotice::Session(SessionChange::Lock) => Some(Interruption::Locked),
            SystemNotice::Session(SessionChange::ConsoleDisconnect) => {
                Some(Interruption::ConsoleDisconnected)
            }
            SystemNotice::Session(SessionChange::RemoteDisconnect) => {
                Some(Interruption::RemoteDisconnected)
            }
            SystemNotice::Session(SessionChange::Logoff) => Some(Interruption::LoggedOff),
            SystemNotice::Power(PowerChange::Other)
            | SystemNotice::Session(
                SessionChange::ConsoleConnect
                | SessionChange::RemoteConnect
                | SessionChange::Logon
                | SessionChange::Other,
            ) => None,
        }
    }

    /// Whether a suspend was heard and no resume or unlock since.
    pub fn suspending(&self) -> bool {
        self.suspending
    }
}

/// This session as Remote Desktop Services reports it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SessionPresence {
    /// Active (a user is signed in and connected, at the console or remotely) and unlocked.
    Unlocked,
    /// Active and locked.
    Locked,
    /// Not active: disconnected, or in any other state.
    Inactive,
    /// The question could not be answered.
    Unknown,
}

/// The presence a `WTSINFOEXW` reply describes: its `Level`, and level 1's `SessionState` and `SessionFlags`. Any level
/// but 1 and any flag but the two lock states is `Unknown`.
pub fn session_presence(level: u32, state: i32, flags: i32) -> SessionPresence {
    if level != 1 {
        return SessionPresence::Unknown;
    }
    if state != wts::ACTIVE {
        return SessionPresence::Inactive;
    }
    match flags as u32 {
        wts::SESSIONSTATE_UNLOCK => SessionPresence::Unlocked,
        wts::SESSIONSTATE_LOCK => SessionPresence::Locked,
        _ => SessionPresence::Unknown,
    }
}

/// Which desktop receives the keyboard and mouse.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InputDesktop {
    /// The desktop Sorello's windows are on.
    Ours,
    /// Another desktop that Sorello could open, such as a screen saver's.
    Other,
    /// A desktop Sorello cannot open: the secure desktop (a UAC prompt, the Ctrl+Alt+Delete screen), or the names
    /// could not be read.
    Inaccessible,
}

/// The input desktop, from the input desktop's name (`None` when it could not be opened or named) and this thread's
/// desktop's name (`None` when it could not be named). Names are compared exactly, as Windows returns them.
pub fn input_desktop(input: Option<&[u16]>, ours: Option<&[u16]>) -> InputDesktop {
    match (input, ours) {
        (Some(input), Some(ours)) if input == ours => InputDesktop::Ours,
        (Some(_), Some(_)) => InputDesktop::Other,
        _ => InputDesktop::Inaccessible,
    }
}

/// Everything known about the session at one moment. Each caller applies its own rule to it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SessionFacts {
    /// Locked, unlocked, inactive or unknown, read when the facts were taken.
    pub presence: SessionPresence,
    /// Which desktop has the input, read when the facts were taken.
    pub input_desktop: InputDesktop,
    /// A suspend was heard and no resume or unlock since.
    pub suspending: bool,
}
