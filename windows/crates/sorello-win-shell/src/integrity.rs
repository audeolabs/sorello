//! Whether a window runs above Sorello's integrity level (ruling W16). Windows lets a process inject input into, and
//! read the UI of, only processes at its own level or lower. This module answers; each caller decides what an
//! unknown answer means for it.

/// A mandatory integrity level: the last sub-authority (the RID) of a token's integrity label SID.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct IntegrityLevel(pub u32);

impl IntegrityLevel {
    /// `SECURITY_MANDATORY_LOW_RID`, from `winnt.h`.
    pub const LOW: IntegrityLevel = IntegrityLevel(0x1000);
    /// `SECURITY_MANDATORY_MEDIUM_RID`: an ordinary process, Sorello's own.
    pub const MEDIUM: IntegrityLevel = IntegrityLevel(0x2000);
    /// `SECURITY_MANDATORY_MEDIUM_PLUS_RID`.
    pub const MEDIUM_PLUS: IntegrityLevel = IntegrityLevel(0x2100);
    /// `SECURITY_MANDATORY_HIGH_RID`: a process run as administrator.
    pub const HIGH: IntegrityLevel = IntegrityLevel(0x3000);
    /// `SECURITY_MANDATORY_SYSTEM_RID`.
    pub const SYSTEM: IntegrityLevel = IntegrityLevel(0x4000);
}

/// How a window's process stands against Sorello's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Elevation {
    /// Above Sorello's level: input Sorello posts would be dropped.
    Elevated,
    /// At Sorello's level or below.
    NotElevated,
    /// Either level could not be read. Shortcuts count this as not elevated (a wrong guess must never end a
    /// dictation); insertion counts it as elevated (a wrong guess must never lose text).
    Unknown,
}

/// `target` compared with `ours`; `None` is a level that could not be read.
pub fn elevation(ours: Option<IntegrityLevel>, target: Option<IntegrityLevel>) -> Elevation {
    match (ours, target) {
        (Some(ours), Some(target)) if target > ours => Elevation::Elevated,
        (Some(_), Some(_)) => Elevation::NotElevated,
        _ => Elevation::Unknown,
    }
}
