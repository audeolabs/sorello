//! Identities. Each kind of number only grows, so an older one always compares lower and a report about an
//! earlier one is never mistaken for a later one.

use std::fmt;

/// One recording and what becomes of it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DictationId(u64);

impl DictationId {
    /// The dictation with this number. The session numbers dictations from 1; this is for tests and for
    /// matching a diagnostic to a dictation.
    pub const fn new(number: u64) -> Self {
        Self(number)
    }

    /// Its number.
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Debug for DictationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// One notice. Each notice has its own id, so the timer of a notice that was replaced cannot dismiss the one that
/// replaced it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct NoticeId(u64);

impl NoticeId {
    /// The notice with this number, numbered from 1.
    pub const fn new(number: u64) -> Self {
        Self(number)
    }

    /// Its number.
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// One Paste Again, so a report from an earlier replay never frees a later one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct ReplayId(u64);

impl ReplayId {
    /// The replay with this number, numbered from 1.
    pub const fn new(number: u64) -> Self {
        Self(number)
    }

    /// Its number.
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// A timer the session arms. Each names what it belongs to and is armed at most once, so a timer that fires after
/// its phase ended is recognised and dropped.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TimerId {
    /// This dictation's capture has [`CAPTURE_START`](crate::timing::CAPTURE_START) to start (rule 1).
    CaptureStart(DictationId),
    /// This dictation's stopped capture has [`CAPTURE_DRAIN`](crate::timing::CAPTURE_DRAIN) to deliver its last
    /// audio (rule 4).
    CaptureDrain(DictationId),
    /// This dictation's recording reaches [`CAPTURE_LIMIT`](crate::timing::CAPTURE_LIMIT) (rule 3).
    CaptureLimit(DictationId),
    /// This notice expires (rule 12).
    Notice(NoticeId),
}

impl TimerId {
    /// The dictation the timer belongs to, if it belongs to one.
    pub const fn dictation(self) -> Option<DictationId> {
        match self {
            Self::CaptureStart(id) | Self::CaptureDrain(id) | Self::CaptureLimit(id) => Some(id),
            Self::Notice(_) => None,
        }
    }
}
