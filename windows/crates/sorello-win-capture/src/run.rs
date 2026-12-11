//! One running capture's reporting rules, on a clock the caller reads.

use std::time::{Duration, Instant};

use sorello_core::CaptureFailure;

use crate::outcome::{Interruption, ReadOutcome};

/// A capture that hears no packet for this long reports `stalled`. A silent packet is a packet.
pub const STALL_AFTER: Duration = Duration::from_secs(2);
/// The longest the worker waits between passes, so a stall is noticed at most this late.
pub const WAKE_TIMEOUT: Duration = Duration::from_millis(100);

/// What a running capture reports beyond its audio.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum RunReport {
    /// No packet for [`STALL_AFTER`].
    Stalled,
    /// The stream went away.
    Interrupted(Interruption),
    /// The capture broke.
    Failed(CaptureFailure),
}

/// Decides when a running capture reports: `stalled` at most once, and at most one trouble.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CaptureRun {
    last_heard: Instant,
    stalled: bool,
    troubled: bool,
}

impl CaptureRun {
    /// The stream started at `now`; the stall clock starts here.
    pub const fn new(now: Instant) -> Self {
        Self {
            last_heard: now,
            stalled: false,
            troubled: false,
        }
    }

    /// A packet, silent or not, arrived at `now`.
    pub fn heard(&mut self, now: Instant) {
        self.last_heard = self.last_heard.max(now);
    }

    /// When the last packet arrived, or when the stream started if none has.
    pub const fn last_heard(&self) -> Instant {
        self.last_heard
    }

    /// [`RunReport::Stalled`] the first time [`STALL_AFTER`] has passed since the last packet; `None` otherwise,
    /// and always after a stall or a trouble was reported.
    pub fn check_stall(&mut self, now: Instant) -> Option<RunReport> {
        if self.stalled
            || self.troubled
            || now.saturating_duration_since(self.last_heard) < STALL_AFTER
        {
            return None;
        }
        self.stalled = true;
        Some(RunReport::Stalled)
    }

    /// The report for a failed read: the first interruption or failure is reported, every later one and every
    /// [`SkipPass`](ReadOutcome::SkipPass) is not.
    pub fn trouble(&mut self, outcome: ReadOutcome) -> Option<RunReport> {
        let report = match outcome {
            ReadOutcome::SkipPass => return None,
            ReadOutcome::Interrupted(why) => RunReport::Interrupted(why),
            ReadOutcome::Failed(failure) => RunReport::Failed(failure),
        };
        if self.troubled {
            return None;
        }
        self.troubled = true;
        Some(report)
    }
}
