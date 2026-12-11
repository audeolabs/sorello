//! Drives `reduce` the way the runtime will, and checks after every step the invariants the contract promises (see
//! `Ledger`). Every reducer test goes through `Machine`, so every test also checks the invariants.

use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use sorello_core::{
    CaptureReport, Composed, DictationEnding, DictationId, EngineReadiness, InsertionOutcome,
    InsertionReport, InsertionRequest, MAXIMUM_DICTATIONS, NoticeId, Output, ReleaseOrigin,
    RunLogEntry, SessionEffect, SessionEvent, SessionSettings, SessionState, TimerId, Trigger,
    TriggerMode, reduce,
};

/// A point on the test's timeline, `seconds` after a fixed origin. Rounded to the microsecond, so `at(10.1)` and
/// `at(10.4)` are exactly 0.3 s apart.
pub fn at(seconds: f64) -> Instant {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    let origin = *ORIGIN.get_or_init(Instant::now);
    origin + micros(seconds)
}

/// A span of `seconds`, rounded to the microsecond.
pub fn secs(seconds: f64) -> Duration {
    micros(seconds)
}

fn micros(seconds: f64) -> Duration {
    Duration::from_micros((seconds * 1_000_000.0).round() as u64)
}

pub const ID1: DictationId = DictationId::new(1);
pub const ID2: DictationId = DictationId::new(2);
pub const ID3: DictationId = DictationId::new(3);

/// The session under test, the settings it is given, and the bookkeeping that checks it.
pub struct Machine {
    pub state: SessionState,
    pub settings: SessionSettings,
    pub ledger: Ledger,
    /// Every effect so far, in order.
    pub log: Vec<SessionEffect>,
}

impl Machine {
    /// A session whose engine is ready, with the default settings: the common case.
    pub fn new() -> Self {
        Self::with(EngineReadiness::Ready, SessionSettings::new())
    }

    /// A session with these settings and a ready engine.
    pub fn with_settings(settings: SessionSettings) -> Self {
        Self::with(EngineReadiness::Ready, settings)
    }

    /// A session whose engine has reported `engine`.
    pub fn with(engine: EngineReadiness, settings: SessionSettings) -> Self {
        let mut machine = Self {
            state: SessionState::new(),
            settings,
            ledger: Ledger::default(),
            log: Vec::new(),
        };
        machine.send(SessionEvent::Engine(engine));
        machine
    }

    pub fn send(&mut self, event: SessionEvent) -> Vec<SessionEffect> {
        let before = self.state.clone();
        let effects = reduce(&mut self.state, event.clone(), &self.settings);
        self.ledger.check(&before, &event, &self.state, &effects);
        self.log.extend(effects.iter().cloned());
        effects
    }

    pub fn trigger(&mut self, trigger: Trigger, seconds: f64) -> Vec<SessionEffect> {
        self.send(SessionEvent::Trigger {
            trigger,
            at: at(seconds),
        })
    }

    /// Presses Hold to Talk or Tap to Toggle and returns the dictation it began, if any.
    pub fn press(&mut self, mode: TriggerMode, seconds: f64) -> Option<DictationId> {
        let trigger = match mode {
            TriggerMode::Hold => Trigger::HoldPressed,
            TriggerMode::Toggle => Trigger::TogglePressed,
        };
        began(&self.trigger(trigger, seconds))
    }

    pub fn release(&mut self, seconds: f64) -> Vec<SessionEffect> {
        self.trigger(Trigger::HoldReleased(ReleaseOrigin::KeyUp), seconds)
    }

    pub fn release_interrupted(&mut self, seconds: f64) -> Vec<SessionEffect> {
        self.trigger(Trigger::HoldReleased(ReleaseOrigin::Interrupted), seconds)
    }

    pub fn started(&mut self, id: DictationId) -> Vec<SessionEffect> {
        self.send(SessionEvent::Capture(id, CaptureReport::Started))
    }

    pub fn ended(&mut self, id: DictationId, audio: f64) -> Vec<SessionEffect> {
        self.send(SessionEvent::Capture(
            id,
            CaptureReport::Ended { audio: secs(audio) },
        ))
    }

    pub fn transcript(&mut self, id: DictationId, text: &str) -> Vec<SessionEffect> {
        self.send(SessionEvent::Transcript(id, Ok(text.to_owned())))
    }

    /// The dictation's insertion ended with `outcome`, after the rules made `text`.
    pub fn insertion(
        &mut self,
        id: DictationId,
        outcome: InsertionOutcome,
        text: &str,
    ) -> Vec<SessionEffect> {
        let composed = Composed {
            text: text.to_owned(),
            press_enter: false,
        };
        self.send(SessionEvent::Insertion(
            id,
            InsertionReport {
                outcome,
                composed: Some(composed),
            },
        ))
    }

    pub fn fire(&mut self, timer: TimerId) -> Vec<SessionEffect> {
        self.send(SessionEvent::Timer(timer))
    }

    /// A Hold to Talk dictation from its press to the start of its transcription. Returns its id.
    pub fn record_hold(&mut self, seconds: f64, length: f64) -> DictationId {
        let id = self
            .press(TriggerMode::Hold, seconds)
            .expect("the press began a dictation");
        self.started(id);
        self.release(seconds + length);
        self.ended(id, length);
        id
    }

    /// A whole dictation, inserted. Returns its id.
    pub fn dictate(&mut self, text: &str, seconds: f64) -> DictationId {
        let id = self.record_hold(seconds, 2.0);
        self.transcript(id, text);
        self.insertion(id, InsertionOutcome::Inserted, text);
        id
    }

    /// The dictation holding the microphone.
    pub fn live(&self) -> Option<DictationId> {
        self.state.capture().live().map(|live| live.id())
    }

    /// The pipeline as (id, phase) pairs.
    pub fn stages(&self) -> Vec<(DictationId, sorello_core::Phase)> {
        self.state
            .pipeline()
            .iter()
            .map(|item| (item.id(), item.phase().clone()))
            .collect()
    }

    /// The dictation being inserted.
    pub fn inserting(&self) -> Option<DictationId> {
        match self.state.output() {
            Output::Inserting(item) => Some(item.id()),
            Output::Free | Output::Replaying(_) => None,
        }
    }

    /// Asserts that nothing is in flight: no capture or stream open, no dictation left, the output free and no
    /// capture timer armed. A notice may still be showing.
    pub fn expect_settled(&self) {
        assert_eq!(self.live(), None, "no capture");
        assert_eq!(self.state.dictation_count(), 0, "no dictation left");
        assert_eq!(*self.state.output(), Output::Free, "output free");
        assert!(
            self.ledger.open_captures.is_empty(),
            "every capture released: {:?}",
            self.ledger.open_captures
        );
        assert!(
            self.ledger.open_streams.is_empty(),
            "every stream finished or released: {:?}",
            self.ledger.open_streams
        );
        assert!(
            self.ledger
                .armed
                .iter()
                .all(|timer| matches!(timer, TimerId::Notice(_))),
            "no capture timer armed: {:?}",
            self.ledger.armed
        );
        assert_eq!(
            self.ledger.begun, self.ledger.completed,
            "every dictation completed once"
        );
    }
}

/// The dictation a `Begin` in these effects began.
pub fn began(effects: &[SessionEffect]) -> Option<DictationId> {
    effects.iter().find_map(|effect| match effect {
        SessionEffect::Begin { id, .. } => Some(*id),
        _ => None,
    })
}

pub fn discarded(effects: &[SessionEffect]) -> Vec<DictationId> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            SessionEffect::Discard(id) => Some(*id),
            _ => None,
        })
        .collect()
}

pub fn completions(effects: &[SessionEffect]) -> Vec<(DictationId, DictationEnding)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            SessionEffect::Complete(id, ending) => Some((*id, *ending)),
            _ => None,
        })
        .collect()
}

pub fn records(effects: &[SessionEffect]) -> Vec<RunLogEntry> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            SessionEffect::Record(entry) => Some(entry.clone()),
            _ => None,
        })
        .collect()
}

pub fn inserts(effects: &[SessionEffect]) -> Vec<InsertionRequest> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            SessionEffect::Insert(request) => Some(request.clone()),
            _ => None,
        })
        .collect()
}

/// How many notices these effects showed: each arms its own timer.
pub fn shown_notices(effects: &[SessionEffect]) -> usize {
    effects
        .iter()
        .filter(|effect| matches!(effect, SessionEffect::SetTimer(TimerId::Notice(_), _)))
        .count()
}

/// The dictation an effect concerns, if it concerns one.
fn dictation_of(effect: &SessionEffect) -> Option<DictationId> {
    match effect {
        SessionEffect::Begin { id, .. }
        | SessionEffect::StopCapture(id)
        | SessionEffect::AbortCapture(id)
        | SessionEffect::FinishStream(id)
        | SessionEffect::Discard(id)
        | SessionEffect::Complete(id, _) => Some(*id),
        SessionEffect::Insert(request) => Some(request.id),
        SessionEffect::Record(entry) => Some(entry.dictation),
        SessionEffect::SetTimer(timer, _) | SessionEffect::CancelTimer(timer) => timer.dictation(),
        SessionEffect::Reinsert { .. } => None,
    }
}

/// Every timer the state's phases imply is armed.
pub fn implied_timers(state: &SessionState) -> HashSet<TimerId> {
    let mut candidates: Vec<TimerId> = state
        .dictation_ids()
        .into_iter()
        .flat_map(|id| {
            [
                TimerId::CaptureStart(id),
                TimerId::CaptureLimit(id),
                TimerId::CaptureDrain(id),
            ]
        })
        .collect();
    candidates.extend(state.notice().map(|notice| TimerId::Notice(notice.id())));
    candidates
        .into_iter()
        .filter(|timer| state.is_armed(*timer))
        .collect()
}

/// Bookkeeping over the effects and the events that answer them, with the invariant checks.
#[derive(Default)]
pub struct Ledger {
    pub begun: HashSet<DictationId>,
    pub completed: HashSet<DictationId>,
    /// Captures that have not ended and were not discarded.
    pub open_captures: HashSet<DictationId>,
    /// Captures the session still wants running: begun, and not yet stopped or discarded.
    pub running_captures: HashSet<DictationId>,
    pub stopped: HashSet<DictationId>,
    pub aborted: HashSet<DictationId>,
    /// Streams opened and neither finished with a transcript delivered nor released.
    pub open_streams: HashSet<DictationId>,
    pub finishing: HashSet<DictationId>,
    pub inserted: HashSet<DictationId>,
    pub armed: HashSet<TimerId>,
    pub ever_armed: HashSet<TimerId>,
    pub fired: HashSet<TimerId>,
    pub highest_begun: Option<DictationId>,
    pub highest_notice: Option<NoticeId>,
}

impl Ledger {
    pub fn check(
        &mut self,
        before: &SessionState,
        event: &SessionEvent,
        after: &SessionState,
        effects: &[SessionEffect],
    ) {
        // A stale event is dropped whole: no effect and no change.
        if is_stale(event, before) {
            assert!(
                effects.is_empty() && after == before,
                "a stale event changed something: {event:?}"
            );
        }

        match event {
            SessionEvent::Capture(id, CaptureReport::Ended { .. }) => {
                self.open_captures.remove(id);
            }
            SessionEvent::Transcript(id, _) if self.finishing.contains(id) && before.holds(*id) => {
                self.open_streams.remove(id);
                self.finishing.remove(id);
            }
            SessionEvent::Timer(timer) if self.armed.contains(timer) => {
                self.armed.remove(timer);
                self.fired.insert(*timer);
            }
            _ => {}
        }

        let mentionable: HashSet<DictationId> = before
            .dictation_ids()
            .into_iter()
            .chain(after.dictation_ids())
            .collect();
        for effect in effects {
            if let Some(id) = dictation_of(effect) {
                assert!(
                    mentionable.contains(&id),
                    "{effect:?} names a dictation the state neither held nor holds"
                );
            }
            match effect {
                SessionEffect::Begin { id, .. } => {
                    assert!(self.begun.insert(*id), "{id:?} began twice");
                    assert!(
                        self.highest_begun < Some(*id),
                        "{id:?} is not greater than every earlier id"
                    );
                    self.highest_begun = Some(*id);
                    assert!(
                        self.running_captures.is_empty(),
                        "{id:?} began while {:?} runs",
                        self.running_captures
                    );
                    self.open_captures.insert(*id);
                    self.running_captures.insert(*id);
                    self.open_streams.insert(*id);
                }
                SessionEffect::StopCapture(id) => {
                    assert!(self.stopped.insert(*id), "{id:?} stopped twice");
                    self.running_captures.remove(id);
                }
                SessionEffect::AbortCapture(id) => {
                    assert!(
                        self.stopped.contains(id) && self.aborted.insert(*id),
                        "{id:?} aborted twice or before its stop"
                    );
                }
                SessionEffect::FinishStream(id) => {
                    assert!(self.finishing.insert(*id), "{id:?} finished twice");
                }
                SessionEffect::Discard(id) => {
                    assert!(!after.holds(*id), "{id:?} discarded but still held");
                    self.open_captures.remove(id);
                    self.running_captures.remove(id);
                    self.open_streams.remove(id);
                    self.finishing.remove(id);
                }
                SessionEffect::Insert(request) => {
                    assert!(
                        self.inserted.insert(request.id),
                        "{:?} inserted twice",
                        request.id
                    );
                    assert!(
                        !request.transcript.trim().is_empty(),
                        "a blank transcript was inserted"
                    );
                }
                SessionEffect::SetTimer(timer, _) => {
                    assert!(self.ever_armed.insert(*timer), "{timer:?} armed twice");
                    self.armed.insert(*timer);
                    if let TimerId::Notice(id) = timer {
                        assert!(self.highest_notice < Some(*id), "notice ids only grow");
                        self.highest_notice = Some(*id);
                    }
                }
                SessionEffect::CancelTimer(timer) => {
                    assert!(
                        self.armed.remove(timer),
                        "{timer:?} cancelled but not armed (fired: {})",
                        self.fired.contains(timer)
                    );
                }
                SessionEffect::Complete(id, _) => {
                    assert!(self.completed.insert(*id), "{id:?} completed twice");
                    assert!(!after.holds(*id), "{id:?} completed but still held");
                }
                SessionEffect::Reinsert { text, .. } => {
                    assert!(!text.is_empty(), "an empty text was replayed")
                }
                SessionEffect::Record(_) => {}
            }
        }

        // Every dictation that left the session in this step completed in this step.
        for id in before.dictation_ids() {
            if !after.holds(id) {
                assert!(
                    completions(effects).iter().any(|(done, _)| *done == id),
                    "{id:?} left without a completion after {event:?}"
                );
            }
        }
        // A dictation that leaves the microphone slot was stopped or discarded.
        if let Some(live) = before.capture().live()
            && after.capture().live().map(|now| now.id()) != Some(live.id())
        {
            assert!(
                self.stopped.contains(&live.id())
                    || effects.contains(&SessionEffect::Discard(live.id())),
                "{:?} left the microphone without a stop or a discard",
                live.id()
            );
        }

        // The structure of the state.
        assert!(
            after.dictation_count() <= MAXIMUM_DICTATIONS,
            "more than three dictations"
        );
        let ids = after.dictation_ids();
        let mut sorted = ids.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(ids, sorted, "dictations out of order or repeated");
        assert!(
            self.running_captures.len() <= 1,
            "more than one capture wanted at once: {:?}",
            self.running_captures
        );
        assert_eq!(
            implied_timers(after),
            self.armed,
            "the armed timers are not the ones the state implies"
        );
        if let Some(text) = after.last_text() {
            assert!(!text.is_empty(), "the remembered text is empty");
        }
    }
}

fn is_stale(event: &SessionEvent, state: &SessionState) -> bool {
    match event {
        SessionEvent::Capture(id, _)
        | SessionEvent::Transcript(id, _)
        | SessionEvent::Insertion(id, _) => !state.holds(*id),
        SessionEvent::Timer(timer) => !state.is_armed(*timer),
        SessionEvent::Reinsertion(replay, _) => *state.output() != Output::Replaying(*replay),
        SessionEvent::Trigger { .. } | SessionEvent::Engine(_) | SessionEvent::ForgetLast => false,
    }
}

/// A small, fast, seedable generator, so a failing sequence can be replayed from its seed.
pub struct SplitMix64(u64);

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_add(0x9E37_79B9_7F4A_7C15))
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    pub fn uniform(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * ((self.next() >> 11) as f64 / (1u64 << 53) as f64)
    }

    pub fn chance(&mut self, probability: f64) -> bool {
        self.uniform(0.0, 1.0) < probability
    }

    pub fn pick<T: Clone>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())].clone()
    }
}
