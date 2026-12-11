//! Fakes for the contract tests: a manual clock, a raw clipboard, and a whole desktop around one transaction.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use sorello_core::{Composed, Destination, Diagnostics, InsertionContext, InsertionOutcome};
use sorello_win_insertion::clipboard::{
    CF_UNICODETEXT, ClipboardBook, ClipboardSnapshot, ClipboardUnavailable, FormatAction,
    FormatRead, NoSnapshot, RawClipboard, Restore, SavedData, SavedFormat, Written,
};
use sorello_win_insertion::field::{FieldToken, FrontProcesses, ReadField};
use sorello_win_insertion::gate::{Elevation, Foreground, HeldModifiers, WindowId};
use sorello_win_insertion::keys::Stroke;
use sorello_win_insertion::{
    Clipboard, Clock, Desktop, FieldReader, Inserter, InserterParts, InsertionDiagnostic,
    SystemFacts, Ticket,
};

/// A clock that moves only when something sleeps on it.
#[derive(Clone, Debug)]
pub struct ManualClock {
    now: Arc<Mutex<Instant>>,
    origin: Instant,
}

impl ManualClock {
    pub fn new() -> Self {
        let origin = Instant::now();
        ManualClock {
            now: Arc::new(Mutex::new(origin)),
            origin,
        }
    }

    /// The instant `ms` milliseconds after the clock began.
    pub fn at(&self, ms: u64) -> Instant {
        self.origin + Duration::from_millis(ms)
    }

    /// Milliseconds since the clock began.
    pub fn ms(&self, instant: Instant) -> u64 {
        u64::try_from((instant - self.origin).as_millis()).unwrap()
    }

    pub fn advance(&self, by: Duration) {
        *self.now.lock().unwrap() += by;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Instant {
        *self.now.lock().unwrap()
    }

    fn sleep_until(&self, deadline: Instant) {
        let mut now = self.now.lock().unwrap();
        if deadline > *now {
            *now = deadline;
        }
    }
}

/// One format's content on the fake clipboard.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Content {
    Data(SavedData),
    /// Sorello's text offered on demand, not yet rendered.
    DelayedText,
    /// Promised by another owner who never renders it.
    Unrendered,
}

/// A clipboard with one owner at a time, counting changes as Windows does. Wine's conformance tests, which pass on
/// Windows (`dlls/user32/tests/clipboard.c`, `test_messages`), show three things the fake keeps: emptying and each
/// `SetClipboardData` move the number, delayed formats included; data set while rendering (`WM_RENDERFORMAT`) does
/// not; and `CloseClipboard` moves it again when the open changed the clipboard and the system synthesizes formats
/// (`CF_TEXT`, `CF_OEMTEXT`, `CF_LOCALE` from `CF_UNICODETEXT`). The synthesized formats themselves are not added.
#[derive(Debug)]
pub struct FakeRaw {
    pub formats: Vec<(u32, Content)>,
    pub registered: Vec<String>,
    pub sequence: u32,
    /// The number when the clipboard was last opened, to tell whether this open changed it.
    pub sequence_at_open: u32,
    /// Sorello is rendering its delayed text for a reader, who holds the clipboard open.
    pub rendering: bool,
    /// Rendering moves the number, as Microsoft's page for `GetClipboardSequenceNumber` can be read to say. Wine's
    /// tests show it does not; the book must restore either way.
    pub render_moves: bool,
    /// Another app copies this the moment Sorello next closes the clipboard, before Sorello reads the number.
    pub copied_at_next_close: Option<String>,
    pub is_open: bool,
    pub ours: bool,
    /// Opens that fail before one succeeds.
    pub busy_opens: usize,
    /// While set, every open fails.
    pub held_by_other: bool,
    /// Setting this format fails.
    pub refuse: Option<u32>,
    /// Setting Unicode text with its data fails (delayed text is still taken).
    pub refuse_plain: bool,
    /// Reading any format moves the clock this far (a slow owner rendering it).
    pub read_cost: Duration,
    pub clock: Option<ManualClock>,
    pub opens: usize,
}

impl FakeRaw {
    pub fn new() -> Self {
        FakeRaw {
            formats: Vec::new(),
            registered: Vec::new(),
            sequence: 1,
            sequence_at_open: 1,
            rendering: false,
            render_moves: false,
            copied_at_next_close: None,
            is_open: false,
            ours: false,
            busy_opens: 0,
            held_by_other: false,
            refuse: None,
            refuse_plain: false,
            read_cost: Duration::ZERO,
            clock: None,
            opens: 0,
        }
    }

    /// A clipboard someone else filled with `text` as Unicode text.
    pub fn holding_text(text: &str) -> Self {
        let mut raw = FakeRaw::new();
        raw.copy_by_other(text);
        raw
    }

    /// Another app empties the clipboard and puts `text` on it.
    pub fn copy_by_other(&mut self, text: &str) {
        self.formats = vec![(
            CF_UNICODETEXT,
            Content::Data(SavedData::Global(text_bytes(text))),
        )];
        self.registered.clear();
        self.ours = false;
        self.sequence += 2;
    }

    /// Another app puts these formats on the clipboard.
    pub fn fill_by_other(&mut self, formats: Vec<(u32, Content)>) {
        self.formats = formats;
        self.registered.clear();
        self.ours = false;
        self.sequence += 1 + self.formats.len() as u32;
    }

    /// The Unicode text on the clipboard, if it is there with its data.
    pub fn text(&self) -> Option<String> {
        self.formats
            .iter()
            .find_map(|(format, content)| match (format, content) {
                (&CF_UNICODETEXT, Content::Data(SavedData::Global(bytes))) => {
                    Some(text_from_bytes(bytes))
                }
                _ => None,
            })
    }

    pub fn has_delayed_text(&self) -> bool {
        self.formats
            .iter()
            .any(|(_, content)| *content == Content::DelayedText)
    }

    fn put(&mut self, format: u32, content: Content) -> bool {
        if !self.is_open || self.refuse == Some(format) {
            return false;
        }
        self.formats.retain(|(existing, _)| *existing != format);
        self.formats.push((format, content));
        if !self.rendering || self.render_moves {
            self.sequence += 1;
        }
        true
    }

    /// A reader asks for Sorello's delayed text: it holds the clipboard open while Sorello renders.
    pub fn read_delayed(&mut self, book: &mut ClipboardBook) -> bool {
        self.is_open = true;
        self.rendering = true;
        let rendered = book.render(self);
        self.rendering = false;
        self.is_open = false;
        rendered
    }
}

impl RawClipboard for FakeRaw {
    fn open(&mut self) -> bool {
        if self.held_by_other {
            return false;
        }
        if self.busy_opens > 0 {
            self.busy_opens -= 1;
            return false;
        }
        assert!(!self.is_open, "opened twice");
        self.is_open = true;
        self.sequence_at_open = self.sequence;
        self.opens += 1;
        true
    }

    fn close(&mut self) {
        assert!(self.is_open, "closed without opening");
        self.is_open = false;
        let synthesizes = self
            .formats
            .iter()
            .any(|(format, _)| *format == CF_UNICODETEXT);
        if self.sequence != self.sequence_at_open && synthesizes {
            self.sequence += 1;
        }
        if let Some(text) = self.copied_at_next_close.take() {
            self.copy_by_other(&text);
        }
    }

    fn sequence(&self) -> u32 {
        self.sequence
    }

    fn formats(&mut self) -> Option<Vec<u32>> {
        assert!(self.is_open);
        Some(self.formats.iter().map(|(format, _)| *format).collect())
    }

    fn read(&mut self, format: u32, action: FormatAction, limit: u64) -> FormatRead {
        assert!(self.is_open);
        if let Some(clock) = &self.clock {
            clock.advance(self.read_cost);
        }
        let content = self
            .formats
            .iter()
            .find(|(existing, _)| *existing == format)
            .map(|(_, c)| c.clone());
        match (content, action) {
            (Some(Content::Data(data)), _) if data.len() as u64 > limit => FormatRead::OverLimit,
            (Some(Content::Data(data @ SavedData::Global(_))), FormatAction::CopyGlobal) => {
                FormatRead::Data(data)
            }
            (
                Some(Content::Data(data @ SavedData::EnhMetafile(_))),
                FormatAction::CopyEnhMetafile,
            ) => FormatRead::Data(data),
            _ => FormatRead::Missing,
        }
    }

    fn empty(&mut self) -> bool {
        if !self.is_open {
            return false;
        }
        self.formats.clear();
        self.registered.clear();
        self.ours = true;
        self.sequence += 1;
        true
    }

    fn set(&mut self, format: &SavedFormat) -> bool {
        self.put(format.format, Content::Data(format.data.clone()))
    }

    fn set_text(&mut self, units: &[u16]) -> bool {
        if self.refuse_plain {
            return false;
        }
        let bytes = units.iter().flat_map(|unit| unit.to_le_bytes()).collect();
        self.put(CF_UNICODETEXT, Content::Data(SavedData::Global(bytes)))
    }

    fn set_delayed_text(&mut self) -> bool {
        self.put(CF_UNICODETEXT, Content::DelayedText)
    }

    fn set_registered(&mut self, name: &str, data: [u8; 4]) -> bool {
        assert_eq!(data, [0; 4]);
        if !self.is_open {
            return false;
        }
        self.registered.push(name.to_owned());
        self.sequence += 1;
        true
    }

    fn owns(&self) -> bool {
        self.ours
    }
}

/// `text` as `CF_UNICODETEXT` bytes, with its terminating null.
pub fn text_bytes(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn text_from_bytes(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    String::from_utf16(units.strip_suffix(&[0]).unwrap_or(&units)).unwrap()
}

/// Something that happened, in order, with the clock's time in milliseconds.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Event {
    FieldRead,
    Composed(Destination),
    Posted(Vec<Stroke>),
    Finished(InsertionOutcome),
    Restored,
    Released,
}

/// The field the fake reader finds.
#[derive(Clone, Debug)]
pub struct FakeField {
    pub context: InsertionContext,
    pub focused: bool,
    pub same_selection: bool,
}

pub type Hook = Box<dyn FnMut(&mut WorldState) + Send>;

/// Everything around one transaction.
pub struct WorldState {
    pub clock: ManualClock,
    pub raw: FakeRaw,
    pub book: ClipboardBook,
    pub session_available: bool,
    pub elevation: Elevation,
    pub foreground: Option<Foreground>,
    pub content_pid: Option<u32>,
    pub held: HeldModifiers,
    /// The modifiers come up at this time.
    pub held_until: Option<Instant>,
    pub field: Option<FakeField>,
    pub last_front: Option<FrontProcesses>,
    pub tokens_out: u64,
    /// The system takes only this many strokes of each post.
    pub accept: Option<usize>,
    /// The app in front reads a delayed paste this long after the paste is posted.
    pub reads_after: Option<Duration>,
    /// A clipboard manager reads delayed text as soon as it is written.
    pub manager_reads: bool,
    pub render_due: Option<Instant>,
    pub read_at: Option<Instant>,
    pub events: Vec<(u64, Event)>,
    pub diagnostics: Vec<String>,
    pub on_paste: Option<Hook>,
    pub on_write: Option<Hook>,
    pub on_confirm: Option<Hook>,
    pub confirms: Vec<bool>,
    pub reads: usize,
    pub scan: u32,
}

pub const FRONT: Foreground = Foreground {
    window: WindowId(0x10),
    pid: 42,
};

impl WorldState {
    fn log(&mut self, event: Event) {
        let at = self.clock.ms(self.clock.now());
        self.events.push((at, event));
    }
}

/// The shared world, implementing every seam.
#[derive(Clone)]
pub struct World(Arc<Mutex<WorldState>>);

impl World {
    pub fn new() -> Self {
        let clock = ManualClock::new();
        let mut raw = FakeRaw::holding_text("Earlier clip");
        raw.clock = Some(clock.clone());
        World(Arc::new(Mutex::new(WorldState {
            clock,
            raw,
            book: ClipboardBook::new(),
            session_available: true,
            elevation: Elevation::NotElevated,
            foreground: Some(FRONT),
            content_pid: None,
            held: HeldModifiers::default(),
            held_until: None,
            field: Some(FakeField {
                context: InsertionContext {
                    before: Some("ab".into()),
                    after: Some("".into()),
                },
                focused: true,
                same_selection: true,
            }),
            last_front: None,
            tokens_out: 0,
            accept: None,
            reads_after: None,
            manager_reads: false,
            render_due: None,
            read_at: None,
            events: Vec::new(),
            diagnostics: Vec::new(),
            on_paste: None,
            on_write: None,
            on_confirm: None,
            confirms: Vec::new(),
            reads: 0,
            scan: 0,
        })))
    }

    /// The world's state. A test that plants a panic in a hook poisons the lock; the state is still whole, since the
    /// hook was taken out before it ran.
    pub fn state(&self) -> MutexGuard<'_, WorldState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn clock(&self) -> ManualClock {
        self.state().clock.clone()
    }

    /// Runs one transaction to the end, Enter and restore included, and gives its outcome.
    pub fn insert(&self, text: &str, press_enter: bool, restore: bool) -> InsertionOutcome {
        self.insert_with(
            Composed {
                text: text.into(),
                press_enter,
            },
            restore,
            None,
        )
    }

    pub fn insert_with(
        &self,
        composed: Composed,
        restore: bool,
        during_compose: Option<Hook>,
    ) -> InsertionOutcome {
        let inserter = self.inserter();
        let (ticket, outcomes) = self.ticket(composed, restore, during_compose);
        inserter.submit(ticket);
        assert!(
            inserter.wait_idle(Duration::from_secs(10)),
            "the line did not go idle"
        );
        let outcome = outcomes.try_recv().expect("no outcome");
        assert!(outcomes.try_recv().is_err(), "finished twice");
        outcome
    }

    pub fn inserter<T: Ticket>(&self) -> Inserter<T> {
        let recorder = self.clone();
        Inserter::new(InserterParts {
            desktop: Box::new(self.clone()),
            system: Box::new(self.clone()),
            clipboard: Box::new(self.clone()),
            field: Box::new(self.clone()),
            clock: Arc::new(self.clock()),
            diagnostics: Diagnostics::new(move |event| {
                recorder.state().diagnostics.push(format!("{event:?}"))
            }),
        })
        .unwrap()
    }

    pub fn ticket(
        &self,
        composed: Composed,
        restore: bool,
        during_compose: Option<Hook>,
    ) -> (FakeTicket, Receiver<InsertionOutcome>) {
        let (sender, outcomes) = channel();
        (
            FakeTicket {
                world: self.clone(),
                composed,
                restore,
                during_compose,
                outcome: sender,
                composes: 0,
            },
            outcomes,
        )
    }

    pub fn events(&self) -> Vec<(u64, Event)> {
        self.state().events.clone()
    }

    /// Only the events, without times.
    pub fn kinds(&self) -> Vec<Event> {
        self.state()
            .events
            .iter()
            .map(|(_, event)| event.clone())
            .collect()
    }

    /// Whether the inserter recorded `event`.
    pub fn recorded(&self, event: InsertionDiagnostic) -> bool {
        let wanted = format!("{event:?}");
        self.state().diagnostics.contains(&wanted)
    }

    /// The time, in ms, of the first event matching `wanted`.
    pub fn time_of(&self, wanted: impl Fn(&Event) -> bool) -> Option<u64> {
        self.state()
            .events
            .iter()
            .find(|(_, event)| wanted(event))
            .map(|(at, _)| *at)
    }

    /// The posted stroke lists.
    pub fn posts(&self) -> Vec<Vec<Stroke>> {
        self.kinds()
            .into_iter()
            .filter_map(|event| match event {
                Event::Posted(strokes) => Some(strokes),
                _ => None,
            })
            .collect()
    }
}

pub struct FakeTicket {
    world: World,
    composed: Composed,
    restore: bool,
    during_compose: Option<Hook>,
    outcome: Sender<InsertionOutcome>,
    composes: usize,
}

impl Ticket for FakeTicket {
    fn restore_clipboard(&self) -> bool {
        self.restore
    }

    fn compose(&mut self, destination: &Destination) -> Composed {
        self.composes += 1;
        assert_eq!(self.composes, 1, "composed twice");
        let mut state = self.world.state();
        state.log(Event::Composed(destination.clone()));
        if let Some(mut hook) = self.during_compose.take() {
            hook(&mut state);
        }
        self.composed.clone()
    }

    fn finish(self, outcome: InsertionOutcome) {
        self.world.state().log(Event::Finished(outcome));
        self.outcome.send(outcome).unwrap();
    }
}

impl SystemFacts for World {
    fn session_available(&self) -> bool {
        self.state().session_available
    }

    fn window_elevation(&self, _window: WindowId) -> Elevation {
        self.state().elevation
    }
}

impl Desktop for World {
    fn held_modifiers(&self) -> HeldModifiers {
        let state = self.state();
        match state.held_until {
            Some(until) if state.clock.now() >= until => HeldModifiers::default(),
            _ => state.held,
        }
    }

    fn foreground(&self) -> Option<Foreground> {
        self.state().foreground
    }

    fn content_process(&self, _foreground: Foreground) -> Option<u32> {
        self.state().content_pid
    }

    fn scan_code(&self, _foreground: Foreground, _vk: u16) -> u32 {
        self.state().scan
    }

    fn post(&self, strokes: &[Stroke]) -> usize {
        let mut state = self.state();
        let taken = state.accept.unwrap_or(strokes.len()).min(strokes.len());
        state.log(Event::Posted(strokes[..taken].to_vec()));
        let is_paste = strokes.iter().any(|stroke| stroke.vk == 0x56 && !stroke.up) && taken >= 2;
        if is_paste {
            if let Some(delay) = state.reads_after
                && state.raw.has_delayed_text()
            {
                state.render_due = Some(state.clock.now() + delay);
            }
            if let Some(mut hook) = state.on_paste.take() {
                hook(&mut state);
            }
        }
        taken
    }
}

impl Clipboard for World {
    fn snapshot(&self) -> Result<ClipboardSnapshot, NoSnapshot> {
        let mut guard = self.state();
        let state = &mut *guard;
        let clock = state.clock.clone();
        state.book.snapshot(&mut state.raw, &clock)
    }

    fn write(
        &self,
        text: &str,
        keep: Option<ClipboardSnapshot>,
    ) -> Result<Written, ClipboardUnavailable> {
        let mut guard = self.state();
        let state = &mut *guard;
        if let Some(mut hook) = state.on_write.take() {
            hook(state);
        }
        let clock = state.clock.clone();
        let written = state.book.write(&mut state.raw, &clock, text, keep);
        if state.manager_reads && state.raw.has_delayed_text() {
            state.raw.read_delayed(&mut state.book);
            state.read_at = Some(clock.now());
        }
        written
    }

    fn read_at(&self, until: Instant) -> Option<Instant> {
        let mut guard = self.state();
        let state = &mut *guard;
        if let Some(read) = state.read_at {
            return Some(read);
        }
        match state.render_due.take() {
            Some(due) if due <= until => {
                state.clock.sleep_until(due);
                state.raw.read_delayed(&mut state.book);
                state.read_at = Some(due);
                Some(due)
            }
            _ => {
                state.clock.sleep_until(until);
                None
            }
        }
    }

    fn keep_for_user(&self, text: &str, restoring: Option<ClipboardSnapshot>) -> bool {
        let mut guard = self.state();
        let state = &mut *guard;
        let clock = state.clock.clone();
        state
            .book
            .keep_for_user(&mut state.raw, &clock, text, restoring)
    }

    fn restore(&self, copy: ClipboardSnapshot) -> Restore {
        let mut guard = self.state();
        let state = &mut *guard;
        let clock = state.clock.clone();
        let restored = state.book.restore(&mut state.raw, &clock, copy);
        if matches!(restored, Restore::Restored { .. }) {
            state.log(Event::Restored);
        }
        restored
    }
}

impl FieldReader for World {
    fn read(&self, front: FrontProcesses) -> Option<ReadField> {
        let mut state = self.state();
        state.reads += 1;
        state.last_front = Some(front);
        state.log(Event::FieldRead);
        let field = state.field.clone()?;
        state.tokens_out += 1;
        Some(ReadField {
            context: field.context,
            token: FieldToken::new(state.tokens_out),
        })
    }

    fn confirm(&self, _field: &FieldToken, same_selection: bool) -> bool {
        let mut state = self.state();
        state.confirms.push(same_selection);
        if let Some(mut hook) = state.on_confirm.take() {
            hook(&mut state);
        }
        state
            .field
            .as_ref()
            .is_some_and(|field| field.focused && (!same_selection || field.same_selection))
    }

    fn release(&self, _field: FieldToken) {
        let mut state = self.state();
        state.tokens_out -= 1;
        state.log(Event::Released);
    }
}

/// Whether `data` is the bytes of `format` in the snapshot that `raw` holds now.
pub fn holds(raw: &FakeRaw, format: u32, data: &SavedData) -> bool {
    raw.formats
        .iter()
        .any(|(existing, content)| *existing == format && *content == Content::Data(data.clone()))
}
