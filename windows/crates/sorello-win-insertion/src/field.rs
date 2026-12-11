//! Reading the focused field (`windows/ARCHITECTURE.md`, "Reading the focused field").
//!
//! Which fields are read, how much of them, and when to give up are decided here. [`FieldSource`] is UI Automation,
//! one call per method; [`FieldWorker`] runs the reads on a thread of its own and stops waiting at
//! [`FIELD_DEADLINE`]. Nothing read is logged or kept after the transaction.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::Instant;

use sorello_core::InsertionContext;

use crate::errand::{Errand, errand};
use crate::limits::{CONTEXT_READ_CAP, CONTEXT_SPAN, FIELD_DEADLINE, THREAD_STOP_LIMIT};
use crate::time::Clock;
use crate::transaction::{FieldReader, StartError};
use crate::worker::{Worker, spawn};

/// UI Automation's Edit control type.
pub const CONTROL_TYPE_EDIT: i32 = 50004;
/// UI Automation's Document control type.
pub const CONTROL_TYPE_DOCUMENT: i32 = 50030;

/// A read-only state as UI Automation reports it for a text range.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ReadOnly {
    /// Writable.
    No,
    /// Read-only.
    Yes,
    /// Partly read-only.
    Mixed,
    /// Not reported.
    Unknown,
}

impl ReadOnly {
    /// Whether it keeps Sorello from reading the field: `Yes` or `Mixed`. `Unknown` alone does not.
    pub const fn blocks(self) -> bool {
        matches!(self, ReadOnly::Yes | ReadOnly::Mixed)
    }
}

/// What the cached capture said about the focused element.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FocusedFacts {
    /// The ID of the process that provides it.
    pub pid: u32,
    /// Its control type.
    pub control_type: i32,
    /// `IsPassword`; `None` when it could not be read.
    pub is_password: Option<bool>,
    /// Whether it has the Text pattern.
    pub has_text_pattern: bool,
    /// The Value pattern's `IsReadOnly`, when it has that pattern.
    pub value_read_only: Option<bool>,
}

/// The processes whose focused field Sorello may read: the window in front's, and the process a frame host shows
/// (see [`hosted_content_pid`](crate::front_app::hosted_content_pid)).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FrontProcesses {
    /// The process that owns the window in front.
    pub window_pid: u32,
    /// The process whose content that window hosts, if it is a frame host.
    pub content_pid: Option<u32>,
}

/// Whether a focused element is a field Sorello reads.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Eligibility {
    /// Read it.
    Eligible,
    /// It is Sorello's own.
    OwnProcess,
    /// It belongs to a process that is not in front.
    OtherProcess,
    /// It is, or may be, a password field.
    Secure,
    /// It is not an Edit or Document with the Text pattern.
    NotATextField,
    /// Its value is read-only.
    ReadOnly,
}

/// Checked in this order: Sorello's own process; a process not in front; `is_password` not `Some(false)`; a control
/// type other than Edit or Document, or no Text pattern; a read-only value. The selection's own read-only attribute
/// is checked once the selection is known ([`ReadOnly::blocks`]).
pub fn eligibility(facts: &FocusedFacts, front: &FrontProcesses, own_pid: u32) -> Eligibility {
    if facts.pid == own_pid {
        Eligibility::OwnProcess
    } else if facts.pid != front.window_pid && Some(facts.pid) != front.content_pid {
        Eligibility::OtherProcess
    } else if facts.is_password != Some(false) {
        Eligibility::Secure
    } else if !matches!(
        facts.control_type,
        CONTROL_TYPE_EDIT | CONTROL_TYPE_DOCUMENT
    ) || !facts.has_text_pattern
    {
        Eligibility::NotATextField
    } else if facts.value_read_only == Some(true) {
        Eligibility::ReadOnly
    } else {
        Eligibility::Eligible
    }
}

/// A side of the selection.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Side {
    /// Before its start.
    Before,
    /// After its end.
    After,
}

/// What one read of [`CONTEXT_READ_CAP`] units gave, made into context. A reply of the cap or more is discarded
/// (the provider gave more than asked, cut at the end, which for the before side is the wrong end). Otherwise the
/// last (before) or first (after) [`CONTEXT_SPAN`] units, without a surrogate half cut at the edge; `None` if what
/// is kept is not valid UTF-16.
pub fn bound_side(raw: &[u16], side: Side) -> Option<String> {
    if raw.len() >= CONTEXT_READ_CAP {
        return None;
    }
    let is_low = |unit: u16| (0xDC00..=0xDFFF).contains(&unit);
    let is_high = |unit: u16| (0xD800..=0xDBFF).contains(&unit);
    let kept = match side {
        Side::Before => {
            let mut start = raw.len().saturating_sub(CONTEXT_SPAN);
            if start > 0 && is_low(raw[start]) && is_high(raw[start - 1]) {
                start += 1;
            }
            &raw[start..]
        }
        Side::After => {
            let mut end = raw.len().min(CONTEXT_SPAN);
            if end < raw.len() && is_high(raw[end - 1]) && is_low(raw[end]) {
                end -= 1;
            }
            &raw[..end]
        }
    };
    String::from_utf16(kept).ok()
}

/// `None` when neither side was read; otherwise the context with whichever sides were.
pub fn context(before: Option<String>, after: Option<String>) -> Option<InsertionContext> {
    (before.is_some() || after.is_some()).then_some(InsertionContext { before, after })
}

/// What reading the selection gave.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Selection {
    /// Exactly one range, with its read-only attribute. The source keeps the range with the field.
    One(ReadOnly),
    /// No caret, several ranges, or the read failed.
    NotOne,
}

/// UI Automation on the focused element, one call per method. It lives on the field thread and never leaves it.
pub trait FieldSource {
    /// The captured element and its selection range.
    type Field;
    /// The focused element with what [`eligibility`] needs, fetched in one cached request.
    fn capture(&mut self) -> Option<(FocusedFacts, Self::Field)>;
    /// Reads the selection, keeping it in `field`.
    fn selection(&mut self, field: &mut Self::Field) -> Selection;
    /// The focused element is still `field`'s element, and it is still not a password field.
    fn still_focused(&mut self, field: &Self::Field) -> bool;
    /// Up to [`CONTEXT_READ_CAP`] units of the [`CONTEXT_SPAN`] characters on `side` of the selection.
    fn side(&mut self, field: &Self::Field, side: Side) -> Option<Vec<u16>>;
    /// The field's selection now starts and ends where the kept range does.
    fn same_selection(&mut self, field: &Self::Field) -> bool;
}

/// The bounded read: capture, eligibility, the one selection, then each side, checking before each side and after
/// the last that focus has not moved. No call follows a check made after `deadline`. `None` when there is no
/// eligible field, nothing could be read, or the deadline passed.
pub fn read_field<S: FieldSource>(
    source: &mut S,
    clock: &dyn Clock,
    deadline: Instant,
    front: FrontProcesses,
    own_pid: u32,
) -> Option<(InsertionContext, S::Field)> {
    let in_time = || clock.now() < deadline;
    if !in_time() {
        return None;
    }
    let (facts, mut field) = source.capture()?;
    if eligibility(&facts, &front, own_pid) != Eligibility::Eligible || !in_time() {
        return None;
    }
    match source.selection(&mut field) {
        Selection::One(read_only) if !read_only.blocks() => {}
        _ => return None,
    }
    let mut sides = [None, None];
    for (slot, side) in sides.iter_mut().zip([Side::Before, Side::After]) {
        if !in_time() || !source.still_focused(&field) || !in_time() {
            return None;
        }
        *slot = source
            .side(&field, side)
            .and_then(|raw| bound_side(&raw, side));
    }
    if !in_time() || !source.still_focused(&field) || !in_time() {
        return None;
    }
    let [before, after] = sides;
    context(before, after).map(|found| (found, field))
}

/// Confirms the field read earlier: still focused, still not a password field, and with `same_selection` the same
/// selection. Not knowing in time counts as changed.
pub fn confirm_field<S: FieldSource>(
    source: &mut S,
    clock: &dyn Clock,
    deadline: Instant,
    field: &S::Field,
    same_selection: bool,
) -> bool {
    let in_time = || clock.now() < deadline;
    in_time()
        && source.still_focused(field)
        && in_time()
        && (!same_selection || source.same_selection(field))
        && in_time()
}

/// Names the one field the reader holds for a transaction. Not `Clone`: it is released exactly once.
#[derive(PartialEq, Eq, Hash, Debug)]
pub struct FieldToken(u64);

impl FieldToken {
    /// The token numbered `number`. Readers number their own.
    pub const fn new(number: u64) -> Self {
        FieldToken(number)
    }

    /// Its number.
    pub const fn get(&self) -> u64 {
        self.0
    }
}

/// A field read at step 2: what surrounds the cursor, and the token that names the field for later checks. Its
/// `Debug` output gives the context's lengths, never its text.
pub struct ReadField {
    /// The context read.
    pub context: InsertionContext,
    /// The field, for [`FieldReader::confirm`] and [`FieldReader::release`].
    pub token: FieldToken,
}

impl fmt::Debug for ReadField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let units = |side: &Option<String>| side.as_ref().map(|text| text.encode_utf16().count());
        f.debug_struct("ReadField")
            .field("before_units", &units(&self.context.before))
            .field("after_units", &units(&self.context.after))
            .field("token", &self.token)
            .finish()
    }
}

enum Command {
    Read {
        token: u64,
        front: FrontProcesses,
        deadline: Instant,
        reply: Errand<Option<InsertionContext>>,
    },
    Confirm {
        token: u64,
        same_selection: bool,
        deadline: Instant,
        reply: Errand<bool>,
    },
    Release {
        token: u64,
    },
}

/// Runs a [`FieldSource`] on a thread of its own and waits for it only until the deadline. Work that misses the
/// deadline is abandoned: it makes no further calls, and its result is dropped. The thread holds at most one field,
/// the latest read; a new read replaces it. Dropping it waits at most [`THREAD_STOP_LIMIT`] for the thread to end.
pub struct FieldWorker {
    commands: Option<Sender<Command>>,
    thread: Worker,
    next_token: AtomicU64,
    clock: Arc<dyn Clock>,
}

impl FieldWorker {
    /// Starts the thread, which makes its source with `make` (so the source is created on the thread that uses
    /// it). If `make` gives none, every read gives nothing and every confirmation fails, and pastes go ahead.
    pub fn start<S, F>(make: F, clock: Arc<dyn Clock>) -> Result<FieldWorker, StartError>
    where
        S: FieldSource + 'static,
        F: FnOnce() -> Option<S> + Send + 'static,
    {
        let (commands, inbox) = channel::<Command>();
        let worker_clock = Arc::clone(&clock);
        let own_pid = std::process::id();
        let thread = spawn("sorello-field", move || {
            let mut source = make();
            let mut held: Option<(u64, S::Field)> = None;
            for command in inbox {
                match command {
                    Command::Read {
                        token,
                        front,
                        deadline,
                        reply,
                    } => {
                        held = None;
                        if !reply.claim() {
                            continue;
                        }
                        let read = source.as_mut().and_then(|source| {
                            read_field(source, &*worker_clock, deadline, front, own_pid)
                        });
                        let found = read.map(|(found, field)| {
                            held = Some((token, field));
                            found
                        });
                        // An answer nobody waits for any more is dropped here.
                        let _ = reply.reply(found);
                    }
                    Command::Confirm {
                        token,
                        same_selection,
                        deadline,
                        reply,
                    } => {
                        if !reply.claim() {
                            continue;
                        }
                        let confirmed = match (&mut source, &held) {
                            (Some(source), Some((held_token, field))) if *held_token == token => {
                                confirm_field(
                                    source,
                                    &*worker_clock,
                                    deadline,
                                    field,
                                    same_selection,
                                )
                            }
                            _ => false,
                        };
                        let _ = reply.reply(confirmed);
                    }
                    Command::Release { token } => {
                        if held
                            .as_ref()
                            .is_some_and(|(held_token, _)| *held_token == token)
                        {
                            held = None;
                        }
                    }
                }
            }
        })
        .map_err(|_| StartError::Thread)?;
        Ok(FieldWorker {
            commands: Some(commands),
            thread,
            next_token: AtomicU64::new(1),
            clock,
        })
    }

    fn send(&self, command: Command) -> bool {
        self.commands
            .as_ref()
            .is_some_and(|commands| commands.send(command).is_ok())
    }
}

impl FieldReader for FieldWorker {
    fn read(&self, front: FrontProcesses) -> Option<ReadField> {
        let deadline = self.clock.now() + FIELD_DEADLINE;
        let token = self.next_token.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = errand();
        if !self.send(Command::Read {
            token,
            front,
            deadline,
            reply,
        }) {
            return None;
        }
        let context = answer.wait(FIELD_DEADLINE)??;
        Some(ReadField {
            context,
            token: FieldToken(token),
        })
    }

    fn confirm(&self, field: &FieldToken, same_selection: bool) -> bool {
        let deadline = self.clock.now() + FIELD_DEADLINE;
        let (reply, answer) = errand();
        self.send(Command::Confirm {
            token: field.0,
            same_selection,
            deadline,
            reply,
        }) && answer.wait(FIELD_DEADLINE).unwrap_or(false)
    }

    fn release(&self, field: FieldToken) {
        self.send(Command::Release { token: field.0 });
    }
}

impl Drop for FieldWorker {
    fn drop(&mut self) {
        // Closing the channel ends the thread's loop once the call it is in returns; a call hung in a provider is
        // not waited for past the limit.
        self.commands = None;
        self.thread.stop_within(THREAD_STOP_LIMIT);
    }
}
