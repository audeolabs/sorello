//! The insertion transaction, its seams, and the line that runs transactions one at a time in order
//! (`windows/ARCHITECTURE.md`, "Text insertion", steps 1 to 7).

use std::collections::VecDeque;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use sorello_core::{
    ClipboardReason, Destination, Diagnostics, InsertionFailure, InsertionOutcome, InsertionTicket,
};

use crate::clipboard::{
    ClipboardSnapshot, ClipboardUnavailable, NoSnapshot, Restore, Written, restore_at,
};
use crate::copy::{CopyDone, CopyRequest};
use crate::diagnostics::InsertionDiagnostic;
use crate::field::{FieldToken, FrontProcesses, ReadField};
use crate::gate::{
    Elevation, FieldCheck, Foreground, FrontWindow, Gate, HeldModifiers, PostCheck, WindowId,
    blocking_reason, post_check,
};
use crate::keys::{
    Stroke, US_SCAN_CONTROL, US_SCAN_RETURN, US_SCAN_V, VK_CONTROL, VK_RETURN, VK_V, paste_strokes,
    releases_after, return_strokes, scan_or,
};
use crate::limits::{MODIFIER_POLL, MODIFIER_WAIT_LIMIT, RESTORE_LIMIT, RETURN_DELAY};
use crate::plan::{Plan, plan};
use crate::ticket::Ticket;
use crate::time::Clock;

/// What the rest of the system tells insertion. The composition supplies it from the shell adapter, which observes
/// the session and reads integrity levels.
pub trait SystemFacts: Send + Sync {
    /// Whether this user's session can take input now: connected and unlocked, the input desktop is Sorello's (no
    /// UAC prompt, sign-in or Ctrl+Alt+Del screen, no secure screen saver), and the computer is not about to sleep.
    fn session_available(&self) -> bool;
    /// Whether `window`'s process runs above Sorello's integrity level. Insertion treats `Unknown` as elevated.
    fn window_elevation(&self, window: WindowId) -> Elevation;
}

/// The keyboard and the window in front.
pub trait Desktop: Send + Sync {
    /// The guarded modifiers now.
    fn held_modifiers(&self) -> HeldModifiers;
    /// The window in front and its process; `None` when there is none.
    fn foreground(&self) -> Option<Foreground>;
    /// The process whose content `foreground` shows, when it is a frame host.
    fn content_process(&self, foreground: Foreground) -> Option<u32>;
    /// The scan code the keyboard layout of `foreground`'s thread gives `vk`; 0 when it gives none.
    fn scan_code(&self, foreground: Foreground, vk: u16) -> u32;
    /// Posts `strokes` in one call, each carrying the injected-event tag; returns how many the system took.
    fn post(&self, strokes: &[Stroke]) -> usize;
}

/// The clipboard operations a transaction needs (see [`ClipboardBook`](crate::clipboard::ClipboardBook)).
pub trait Clipboard: Send + Sync {
    /// Copies the clipboard to be put back.
    fn snapshot(&self) -> Result<ClipboardSnapshot, NoSnapshot>;
    /// Writes the text, offered on demand with the exclusion formats when `keep` is given, plainly otherwise.
    fn write(
        &self,
        text: &str,
        keep: Option<ClipboardSnapshot>,
    ) -> Result<Written, ClipboardUnavailable>;
    /// When the text last written was first rendered for a reader, waiting until `until` for it.
    fn read_at(&self, until: Instant) -> Option<Instant>;
    /// The text stays for the user: true when it is on the clipboard for them now.
    fn keep_for_user(&self, text: &str, restoring: Option<ClipboardSnapshot>) -> bool;
    /// Puts the copy back if the clipboard is still this transaction's.
    fn restore(&self, copy: ClipboardSnapshot) -> Restore;
}

/// The bounded reads of the focused field (see [`FieldWorker`](crate::field::FieldWorker)).
pub trait FieldReader: Send + Sync {
    /// The context around the cursor of an eligible field of `front`, within the field deadline; `None` when there
    /// is no eligible field, nothing could be read, or the deadline passed.
    fn read(&self, front: FrontProcesses) -> Option<ReadField>;
    /// The field still has focus and is not a password field, and with `same_selection` the same selection. False
    /// when that cannot be known in time.
    fn confirm(&self, field: &FieldToken, same_selection: bool) -> bool;
    /// Lets the field go.
    fn release(&self, field: FieldToken);
}

/// Everything the inserter works through.
pub struct InserterParts {
    /// The keyboard and the window in front.
    pub desktop: Box<dyn Desktop>,
    /// Session availability and elevation, from the shell.
    pub system: Box<dyn SystemFacts>,
    /// The clipboard.
    pub clipboard: Box<dyn Clipboard>,
    /// The focused field.
    pub field: Box<dyn FieldReader>,
    /// The clock every wait sleeps on.
    pub clock: Arc<dyn Clock>,
    /// Where diagnostics go.
    pub diagnostics: Diagnostics,
}

/// Why the inserter could not start.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum StartError {
    /// A thread could not be created.
    Thread,
    /// The clipboard's owner window could not be created.
    ClipboardWindow,
}

/// Runs insertion transactions on a thread of its own, one at a time, in the order given. A transaction holds its
/// turn from step 1 until its Enter and its restore have finished. The app's inserter takes the session's
/// [`InsertionTicket`]s through [`sorello_core::Inserter`].
pub struct Inserter<T: Ticket = InsertionTicket> {
    line: Arc<Line<T>>,
    thread: Option<JoinHandle<()>>,
}

struct Line<T> {
    state: Mutex<LineState<T>>,
    changed: Condvar,
}

struct LineState<T> {
    waiting: VecDeque<Job<T>>,
    busy: bool,
    closing: bool,
}

/// What the line runs, one at a time, in the order asked: an insertion transaction, or an ordinary copy.
enum Job<T> {
    Insert(T),
    Copy(CopyRequest),
}

impl<T> Line<T> {
    fn lock(&self) -> MutexGuard<'_, LineState<T>> {
        // A transaction that panicked leaves a usable queue behind.
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl<T: Ticket> Inserter<T> {
    /// Starts the insertion thread over `parts`.
    pub fn new(parts: InserterParts) -> Result<Inserter<T>, StartError> {
        let state = LineState {
            waiting: VecDeque::new(),
            busy: false,
            closing: false,
        };
        let line = Arc::new(Line {
            state: Mutex::new(state),
            changed: Condvar::new(),
        });
        let worker_line = Arc::clone(&line);
        let thread = thread::Builder::new()
            .name("sorello-insertion".into())
            .spawn(move || run_line(&worker_line, &parts))
            .map_err(|_| StartError::Thread)?;
        Ok(Inserter {
            line,
            thread: Some(thread),
        })
    }

    /// Queues one transaction and returns at once. The ticket hears the outcome from the insertion thread.
    pub fn submit(&self, ticket: T) {
        let mut state = self.line.lock();
        if state.closing {
            return;
        }
        state.waiting.push_back(Job::Insert(ticket));
        self.line.changed.notify_all();
    }

    /// Waits until every transaction and copy queued so far has finished, Enter and restore included, for at most
    /// `limit`.
    /// True when the line is idle. The app calls it before it quits, so a clipboard waiting to be put back is not
    /// lost.
    pub fn wait_idle(&self, limit: Duration) -> bool {
        let state = self.line.lock();
        let (state, _) = self
            .line
            .changed
            .wait_timeout_while(state, limit, |state| {
                state.busy || !state.waiting.is_empty()
            })
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        !state.busy && state.waiting.is_empty()
    }

    /// Puts `text` on the clipboard for the user, as an ordinary copy: plain Unicode text that clipboard history
    /// keeps (ruling A6). Queued on this line and returns at once: it runs after every transaction and copy asked
    /// for before it (a paste's restore included) and before any asked for after it, never inside one. `done` hears
    /// exactly once whether the text is on the clipboard; [`NotCopied`](crate::NotCopied) too when the inserter is
    /// dropped before the copy begins.
    pub fn copy(&self, text: String, done: CopyDone) {
        let request = CopyRequest::new(text, done);
        let refused = {
            let mut state = self.line.lock();
            if state.closing {
                Some(request)
            } else {
                state.waiting.push_back(Job::Copy(request));
                self.line.changed.notify_all();
                None
            }
        };
        // Answered outside the lock: `done` may call back into this inserter.
        drop(refused);
    }
}

impl sorello_core::Inserter for Inserter {
    fn insert(&mut self, ticket: InsertionTicket) {
        self.submit(ticket);
    }
}

impl<T: Ticket> Drop for Inserter<T> {
    /// Drops the transactions and copies not yet begun (each ticket dropped unfinished, each copy answered
    /// [`NotCopied`](crate::NotCopied)) and waits for the one under way, whose every wait is bounded.
    fn drop(&mut self) {
        let dropped = {
            let mut state = self.line.lock();
            state.closing = true;
            self.line.changed.notify_all();
            std::mem::take(&mut state.waiting)
        };
        drop(dropped);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run_line<T: Ticket>(line: &Line<T>, parts: &InserterParts) {
    loop {
        let job = {
            let mut state = line.lock();
            loop {
                if state.closing {
                    return;
                }
                if let Some(job) = state.waiting.pop_front() {
                    state.busy = true;
                    break job;
                }
                state = line
                    .changed
                    .wait(state)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        };
        let panicked = match job {
            Job::Insert(_) => InsertionDiagnostic::InsertionPanicked,
            Job::Copy(_) => InsertionDiagnostic::CopyPanicked,
        };
        // A panic is a bug, and must not leave the app unable to paste until it restarts (ruling W20). Unwinding drops
        // what the job held: an unfinished ticket answers itself as abandoned and an unanswered copy as not copied,
        // each once, and nothing here answers them again. The parts hold nothing a panic leaves half-changed that the
        // next job reads: each call into them is whole, and their locks are taken poison-tolerant.
        let ran = panic::catch_unwind(AssertUnwindSafe(|| match job {
            Job::Insert(ticket) => Transaction { parts }.run(ticket),
            Job::Copy(request) => request.run(&*parts.clipboard),
        }));
        if ran.is_err() {
            parts.diagnostics.record(panicked);
        }
        let mut state = line.lock();
        state.busy = false;
        line.changed.notify_all();
    }
}

struct Transaction<'a> {
    parts: &'a InserterParts,
}

impl Transaction<'_> {
    fn run<T: Ticket>(&self, mut ticket: T) {
        // 1. Wait for the shortcut's modifiers to come up.
        self.wait_for_modifiers();

        // 2. Decide where the text can go. A clipboard-only destination reads no field.
        let gate = self.gate();
        let clipboard_only = blocking_reason(&gate, true);
        let prepared = gate.front.map(|front| front.foreground);
        let field = match (clipboard_only, prepared) {
            (None, Some(foreground)) => self.parts.field.read(FrontProcesses {
                window_pid: foreground.pid,
                content_pid: self.parts.desktop.content_process(foreground),
            }),
            _ => None,
        };
        let destination = match clipboard_only {
            Some(reason) => Destination::Clipboard(reason),
            None => Destination::Cursor(
                field
                    .as_ref()
                    .map(|read| read.context.clone())
                    .unwrap_or_default(),
            ),
        };

        // 3. Compose once, then classify before the clipboard is touched.
        let composed = ticket.compose(&destination);
        // The context read from the field is for the text rules alone, and goes as soon as they have run.
        drop(destination);
        let token = field.map(|read| read.token);
        match plan(clipboard_only, &composed) {
            Plan::NothingToInsert => ticket.finish(InsertionOutcome::NothingToInsert),
            Plan::CommandNotPosted => {
                ticket.finish(InsertionOutcome::Failed(InsertionFailure::CommandNotPosted))
            }
            Plan::LeaveOnClipboard(reason) => {
                let outcome = match self.parts.clipboard.write(&composed.text, None) {
                    Ok(_) => InsertionOutcome::LeftOnClipboard(reason),
                    Err(ClipboardUnavailable) => {
                        InsertionOutcome::Failed(InsertionFailure::ClipboardUnavailable)
                    }
                };
                ticket.finish(outcome);
            }
            Plan::ReturnAlone => ticket.finish(self.return_alone(prepared, token.as_ref())),
            Plan::Paste { press_enter } => {
                self.paste(
                    ticket,
                    &composed.text,
                    press_enter,
                    prepared,
                    token.as_ref(),
                );
            }
        }
        if let Some(token) = token {
            self.parts.field.release(token);
        }
    }

    /// Steps 4 to 7 for text.
    fn paste<T: Ticket>(
        &self,
        ticket: T,
        text: &str,
        press_enter: bool,
        prepared: Option<Foreground>,
        field: Option<&FieldToken>,
    ) {
        let restoring = ticket.restore_clipboard();
        let (snapshot, confirmed) = self.snapshot_and_confirm(restoring, field);
        let keep = match snapshot {
            Some(Ok(copy)) => Some(copy),
            Some(Err(why)) => {
                self.parts
                    .diagnostics
                    .record(InsertionDiagnostic::SnapshotSkipped(why));
                None
            }
            None => None,
        };
        let Ok(written) = self.parts.clipboard.write(text, keep) else {
            return ticket.finish(InsertionOutcome::Failed(
                InsertionFailure::ClipboardUnavailable,
            ));
        };
        // A fresh copy taken inside the write took time, so the field is confirmed again right before posting.
        let confirmed = if written.resnapshotted {
            self.confirm(field, true)
        } else {
            confirmed
        };

        // 4. Check again immediately before the first key.
        let foreground = match (
            post_check(prepared, &self.gate(), field_check(field, confirmed), true),
            prepared,
        ) {
            (PostCheck::Post, Some(foreground)) => foreground,
            (PostCheck::Blocked(reason), _) => {
                return ticket.finish(self.keep_for_user(text, written.restoring, reason));
            }
            (PostCheck::Post, None) => {
                return ticket.finish(self.keep_for_user(
                    text,
                    written.restoring,
                    ClipboardReason::TargetChanged,
                ));
            }
        };

        // 5. Post Ctrl+V.
        let strokes = paste_strokes(
            scan_or(
                self.parts.desktop.scan_code(foreground, VK_CONTROL),
                US_SCAN_CONTROL,
            ),
            scan_or(self.parts.desktop.scan_code(foreground, VK_V), US_SCAN_V),
        );
        let pasted_at = self.parts.clock.now();
        let taken = self.post(&strokes);
        if taken < strokes.len() {
            // With Ctrl and V down (the first two strokes), the app may paste: the copy goes back only once it has
            // read the text, as after a whole paste. Otherwise nothing can read it, and the copy goes back at once.
            if taken < 2 {
                if let Some(copy) = written.restoring {
                    self.restore(copy);
                }
                return ticket.finish(InsertionOutcome::Failed(InsertionFailure::EventPostFailed));
            }
            ticket.finish(InsertionOutcome::Failed(InsertionFailure::EventPostFailed));
            if let Some(copy) = written.restoring {
                self.restore_after_read(pasted_at, copy);
            }
            return;
        }
        ticket.finish(InsertionOutcome::Inserted);

        // 6. Enter, after the app has taken the paste. The paste moved the selection, so only focus is checked.
        if press_enter {
            self.parts.clock.sleep_until(pasted_at + RETURN_DELAY);
            let focused = self.confirm(field, false);
            let posted = post_check(prepared, &self.gate(), field_check(field, focused), true)
                == PostCheck::Post
                && self.post_all(&self.return_strokes(foreground));
            self.parts.diagnostics.record(if posted {
                InsertionDiagnostic::ReturnPosted
            } else {
                InsertionDiagnostic::ReturnSkipped
            });
        }

        // 7. Put the clipboard back once the destination has read it, or after a second.
        if let Some(copy) = written.restoring {
            self.restore_after_read(pasted_at, copy);
        }
    }

    /// Step 7: waits until the destination has read the text (and a little longer), or a second after the paste,
    /// then puts the copy back.
    fn restore_after_read(&self, pasted_at: Instant, copy: ClipboardSnapshot) {
        let read = self.parts.clipboard.read_at(pasted_at + RESTORE_LIMIT);
        self.parts.clock.sleep_until(restore_at(pasted_at, read));
        self.restore(copy);
    }

    /// A dictation that is only "press enter": Enter alone under step 4's checks; the clipboard is not touched.
    fn return_alone(
        &self,
        prepared: Option<Foreground>,
        field: Option<&FieldToken>,
    ) -> InsertionOutcome {
        let confirmed = self.confirm(field, true);
        match (
            post_check(prepared, &self.gate(), field_check(field, confirmed), true),
            prepared,
        ) {
            (PostCheck::Post, Some(foreground))
                if self.post_all(&self.return_strokes(foreground)) =>
            {
                InsertionOutcome::Inserted
            }
            _ => InsertionOutcome::Failed(InsertionFailure::CommandNotPosted),
        }
    }

    /// The snapshot (when restoring) and the field's confirmation, side by side.
    fn snapshot_and_confirm(
        &self,
        restoring: bool,
        field: Option<&FieldToken>,
    ) -> (Option<Result<ClipboardSnapshot, NoSnapshot>>, bool) {
        if !restoring {
            return (None, self.confirm(field, true));
        }
        let clipboard = &*self.parts.clipboard;
        thread::scope(|scope| {
            match thread::Builder::new().spawn_scoped(scope, || clipboard.snapshot()) {
                Ok(snapshot) => {
                    let confirmed = self.confirm(field, true);
                    let snapshot = snapshot.join().unwrap_or(Err(NoSnapshot::Unavailable));
                    (Some(snapshot), confirmed)
                }
                // No thread to spare: one after the other, confirming last so it is closest to the post.
                Err(_) => {
                    let snapshot = clipboard.snapshot();
                    (Some(snapshot), self.confirm(field, true))
                }
            }
        })
    }

    fn keep_for_user(
        &self,
        text: &str,
        restoring: Option<ClipboardSnapshot>,
        reason: ClipboardReason,
    ) -> InsertionOutcome {
        if self.parts.clipboard.keep_for_user(text, restoring) {
            InsertionOutcome::LeftOnClipboard(reason)
        } else {
            InsertionOutcome::Failed(InsertionFailure::ClipboardUnavailable)
        }
    }

    fn restore(&self, copy: ClipboardSnapshot) {
        self.parts
            .diagnostics
            .record(match self.parts.clipboard.restore(copy) {
                Restore::Restored { refused } => InsertionDiagnostic::ClipboardRestored { refused },
                Restore::NotCurrent => InsertionDiagnostic::ClipboardLeft,
                Restore::Unavailable => InsertionDiagnostic::ClipboardRestoreFailed,
            });
    }

    /// Posts `strokes`; true only if the system took them all.
    fn post_all(&self, strokes: &[Stroke]) -> bool {
        self.post(strokes) >= strokes.len()
    }

    /// Posts `strokes` and answers how many the system took. When it took only some, the keys they left down are
    /// released.
    fn post(&self, strokes: &[Stroke]) -> usize {
        let inserted = self.parts.desktop.post(strokes);
        if inserted >= strokes.len() {
            return inserted;
        }
        let releases = releases_after(strokes, inserted);
        if !releases.is_empty() {
            self.parts.desktop.post(&releases);
            self.parts
                .diagnostics
                .record(InsertionDiagnostic::KeysPartlyPosted {
                    inserted: u8::try_from(inserted).unwrap_or(u8::MAX),
                });
        }
        inserted
    }

    fn return_strokes(&self, foreground: Foreground) -> [Stroke; 2] {
        return_strokes(scan_or(
            self.parts.desktop.scan_code(foreground, VK_RETURN),
            US_SCAN_RETURN,
        ))
    }

    fn confirm(&self, field: Option<&FieldToken>, same_selection: bool) -> bool {
        field.is_none_or(|token| self.parts.field.confirm(token, same_selection))
    }

    fn wait_for_modifiers(&self) {
        let clock = &*self.parts.clock;
        let deadline = clock.now() + MODIFIER_WAIT_LIMIT;
        loop {
            let now = clock.now();
            if !self.parts.desktop.held_modifiers().any() || now >= deadline {
                return;
            }
            clock.sleep_until((now + MODIFIER_POLL).min(deadline));
        }
    }

    fn gate(&self) -> Gate {
        let front = self
            .parts
            .desktop
            .foreground()
            .map(|foreground| FrontWindow {
                foreground,
                elevation: self.parts.system.window_elevation(foreground.window),
            });
        Gate {
            session_available: self.parts.system.session_available(),
            front,
            held: self.parts.desktop.held_modifiers(),
        }
    }
}

fn field_check(field: Option<&FieldToken>, confirmed: bool) -> FieldCheck {
    match (field, confirmed) {
        (None, _) => FieldCheck::NotRead,
        (Some(_), true) => FieldCheck::Same,
        (Some(_), false) => FieldCheck::Changed,
    }
}
