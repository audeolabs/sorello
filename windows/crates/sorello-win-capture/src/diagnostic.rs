//! What the capture adapter records. Names and numbers only: never audio, a device's name or its identifier.

use sorello_core::{CaptureFailure, DiagnosticEvent};

use crate::format::FormatError;
use crate::outcome::{OpenStep, ReadOutcome};

/// Why an open failed, as the Win32 shell saw it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum OpenError {
    /// A call failed with this HRESULT.
    Call {
        /// Which call.
        step: OpenStep,
        /// Its HRESULT.
        code: i32,
    },
    /// The mix format cannot be read.
    Format(FormatError),
}

/// Something the capture adapter records.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum CaptureDiagnostic {
    /// A start failed, and how that was reported.
    OpenFailed {
        /// What the shell saw.
        error: OpenError,
        /// What the session was told.
        failure: CaptureFailure,
    },
    /// A device notification from Windows' audio service panicked (a bug, ruling W21). It was answered as handled;
    /// the device list may be read again only at the next notification.
    DeviceNotificationPanicked,
    /// The worker could not raise its thread's priority (MMCSS refused); the capture runs at normal priority.
    PriorityNotRaised,
    /// A read failed with this HRESULT, and what that meant.
    ReadFailed {
        /// The HRESULT.
        code: i32,
        /// What it meant.
        outcome: ReadOutcome,
    },
    /// A capture saw this many packets flagged as a discontinuity (frames lost). Recorded once, at its end.
    Glitches {
        /// How many.
        count: u32,
    },
    /// A packet was not a whole number of frames and was dropped. The shell's arithmetic is wrong if this appears.
    PacketRefused,
    /// The capture worker thread could not be started; every start fails.
    WorkerUnavailable,
    /// The capturer was dropped while an open was stuck for longer than
    /// [`PORT_RELEASE`](sorello_core::timing::PORT_RELEASE). Its worker was let go and releases the device when the open
    /// returns.
    WorkerDetached,
    /// The device watcher stopped: COM, the enumerator or the callback's registration failed with this HRESULT.
    /// The list of microphones is no longer kept up to date.
    WatcherFailed {
        /// The HRESULT.
        code: i32,
    },
}

impl DiagnosticEvent for CaptureDiagnostic {}
