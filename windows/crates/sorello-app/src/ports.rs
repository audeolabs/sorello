//! The small joins between a crate's interface and another's: the session's insertion and level ports, and the
//! shortcut hook's way into the session.

use std::sync::Arc;
use std::time::Instant;

use sorello_core::{Inserter, InsertionTicket, LevelSink, SessionHandle, Trigger};
use sorello_ui::pill::LevelFeed;
use sorello_win_shortcuts::TriggerSink;

use crate::platform::Insertion;

/// The session's insertion port over the platform's inserter, which quitting also holds to wait for it.
pub(crate) struct InserterPort(pub(crate) Arc<dyn Insertion>);

impl Inserter for InserterPort {
    fn insert(&mut self, ticket: InsertionTicket) {
        self.0.submit(ticket);
    }
}

/// The session's level port: the newest dictation's samples go straight to the pill's feed, on the session thread,
/// never through a value (ruling U5's pill reads the feed each frame).
pub(crate) struct LevelPort(pub(crate) LevelFeed);

impl LevelSink for LevelPort {
    fn heard(&mut self, samples: &[f32], _at: Instant) {
        self.0.heard(samples);
    }

    fn rest(&mut self) {
        self.0.rest();
    }
}

/// The shortcut hook's triggers, queued to the session (rulings S2, W15). Runs on the hook's thread.
pub(crate) struct SessionTriggers(pub(crate) SessionHandle);

impl TriggerSink for SessionTriggers {
    fn trigger(&self, trigger: Trigger, at: Instant) {
        self.0.trigger(trigger, at);
    }

    fn escape(&self, at: Instant) -> bool {
        self.0.escape(at)
    }
}
