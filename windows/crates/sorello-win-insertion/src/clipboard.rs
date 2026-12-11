//! The clipboard: which formats are copied to be put back, how the text is written, and the guarded write, keep and
//! restore (`windows/ARCHITECTURE.md`, "The clipboard").
//!
//! [`ClipboardBook`] holds every rule. It runs on the clipboard thread, over [`RawClipboard`], whose methods are one
//! system call each. The sequence number guards everything: the copy is put back only while the clipboard still
//! holds exactly what this transaction wrote (or rendered), checked while Sorello holds the clipboard open, so
//! something the user copies in the meantime is never overwritten. The copy lives in memory only, for about a
//! second.
//!
//! When the number is read matters. Windows moves it at `EmptyClipboard` and at each `SetClipboardData`, and again at
//! `CloseClipboard` when the open changed the clipboard and the system synthesizes formats (`CF_TEXT`, `CF_OEMTEXT`
//! and `CF_LOCALE` from `CF_UNICODETEXT`). So Sorello's own number is read after it closes the clipboard, and kept
//! only while its window still owns the clipboard. (Wine's conformance tests, which pass on Windows, show the move at
//! close; `VERIFICATION.md`, sorello-win-insertion, V2, checks it on Windows.)

use std::fmt;
use std::time::Instant;

use crate::limits::{
    CLIPBOARD_OPEN_LIMIT, CLIPBOARD_OPEN_RETRY, RESTORE_AFTER_READ, RESTORE_LIMIT,
    SNAPSHOT_BYTE_LIMIT, SNAPSHOT_DEADLINE,
};
use crate::time::Clock;

/// `CF_TEXT`.
pub const CF_TEXT: u32 = 1;
/// `CF_BITMAP`, a GDI bitmap handle.
pub const CF_BITMAP: u32 = 2;
/// `CF_METAFILEPICT`, a handle to a `METAFILEPICT` that holds a metafile handle.
pub const CF_METAFILEPICT: u32 = 3;
/// `CF_SYLK`.
pub const CF_SYLK: u32 = 4;
/// `CF_DIF`.
pub const CF_DIF: u32 = 5;
/// `CF_TIFF`.
pub const CF_TIFF: u32 = 6;
/// `CF_OEMTEXT`.
pub const CF_OEMTEXT: u32 = 7;
/// `CF_DIB`.
pub const CF_DIB: u32 = 8;
/// `CF_PALETTE`, a GDI palette handle.
pub const CF_PALETTE: u32 = 9;
/// `CF_PENDATA`.
pub const CF_PENDATA: u32 = 10;
/// `CF_RIFF`.
pub const CF_RIFF: u32 = 11;
/// `CF_WAVE`.
pub const CF_WAVE: u32 = 12;
/// `CF_UNICODETEXT`: UTF-16, CR LF line ends, a terminating null.
pub const CF_UNICODETEXT: u32 = 13;
/// `CF_ENHMETAFILE`, an enhanced metafile handle.
pub const CF_ENHMETAFILE: u32 = 14;
/// `CF_HDROP`.
pub const CF_HDROP: u32 = 15;
/// `CF_LOCALE`.
pub const CF_LOCALE: u32 = 16;
/// `CF_DIBV5`.
pub const CF_DIBV5: u32 = 17;
/// `CF_OWNERDISPLAY`: the owner draws it; there is no data to copy.
pub const CF_OWNERDISPLAY: u32 = 0x0080;
/// `CF_DSPTEXT`.
pub const CF_DSPTEXT: u32 = 0x0081;
/// `CF_DSPBITMAP`.
pub const CF_DSPBITMAP: u32 = 0x0082;
/// `CF_DSPMETAFILEPICT`.
pub const CF_DSPMETAFILEPICT: u32 = 0x0083;
/// `CF_DSPENHMETAFILE`.
pub const CF_DSPENHMETAFILE: u32 = 0x008E;
/// The first registered format; registered formats run to 0xFFFF.
pub const FIRST_REGISTERED_FORMAT: u32 = 0xC000;

/// The registered formats that keep an item out of Windows' clipboard history and cloud clipboard ("Clipboard
/// Formats", "Cloud Clipboard and Clipboard History Formats").
pub const EXCLUSION_FORMATS: [&str; 3] = [
    "ExcludeClipboardContentFromMonitorProcessing",
    "CanIncludeInClipboardHistory",
    "CanUploadToCloudClipboard",
];

/// What to do with one format found on the clipboard.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FormatAction {
    /// Copy the global memory block's bytes; put back in a new `GMEM_MOVEABLE` block.
    CopyGlobal,
    /// Copy an enhanced metafile's bits; put back as a metafile rebuilt from them.
    CopyEnhMetafile,
    /// The system rebuilds it from a format that is copied; neither read nor put back.
    Skip,
}

/// What the snapshot will do with the formats on the clipboard.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum SnapshotPlan {
    /// Every format, in enumeration order, with what to do with it.
    Complete(Vec<(u32, FormatAction)>),
    /// A format that cannot be copied is there, so nothing will be put back.
    Incomplete,
}

/// Decides each format from the list alone. Global memory formats and every registered format are copied as bytes;
/// enhanced metafiles as bits; `CF_BITMAP` and `CF_PALETTE` are skipped when a DIB is there and `CF_METAFILEPICT`
/// when an enhanced metafile is, because the system rebuilds them. Anything else (those three without their source,
/// owner-display formats, the private and GDI-object ranges, numbers this does not know) makes it incomplete.
pub fn plan_snapshot(formats_in_order: &[u32]) -> SnapshotPlan {
    let has = |format: u32| formats_in_order.contains(&format);
    let has_dib = has(CF_DIB) || has(CF_DIBV5);
    let has_enhanced = has(CF_ENHMETAFILE);
    let mut planned = Vec::with_capacity(formats_in_order.len());
    for &format in formats_in_order {
        let action = match format {
            CF_TEXT | CF_OEMTEXT | CF_UNICODETEXT | CF_LOCALE | CF_DSPTEXT | CF_DIB | CF_DIBV5
            | CF_HDROP | CF_SYLK | CF_DIF | CF_TIFF | CF_RIFF | CF_WAVE | CF_PENDATA => {
                FormatAction::CopyGlobal
            }
            FIRST_REGISTERED_FORMAT..=0xFFFF => FormatAction::CopyGlobal,
            CF_ENHMETAFILE | CF_DSPENHMETAFILE => FormatAction::CopyEnhMetafile,
            CF_BITMAP | CF_PALETTE if has_dib => FormatAction::Skip,
            CF_METAFILEPICT if has_enhanced => FormatAction::Skip,
            _ => return SnapshotPlan::Incomplete,
        };
        planned.push((format, action));
    }
    SnapshotPlan::Complete(planned)
}

/// The running total of copied bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct SnapshotBudget {
    used: u64,
}

impl SnapshotBudget {
    /// Nothing copied yet.
    pub const fn new() -> Self {
        SnapshotBudget { used: 0 }
    }

    /// Counts `bytes` more. False once the total passes [`SNAPSHOT_BYTE_LIMIT`]; the snapshot stops there.
    pub fn add(&mut self, bytes: u64) -> bool {
        self.used = self.used.saturating_add(bytes);
        self.used <= SNAPSHOT_BYTE_LIMIT
    }

    /// How many more bytes fit.
    pub const fn remaining(self) -> u64 {
        SNAPSHOT_BYTE_LIMIT.saturating_sub(self.used)
    }
}

/// The clipboard's sequence number as this transaction last left it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct OwnSequence {
    latest: u32,
}

impl OwnSequence {
    /// Recorded after Sorello's own write, once the clipboard is closed (closing can move the number).
    pub const fn written(sequence: u32) -> Self {
        OwnSequence { latest: sequence }
    }

    /// Recorded right after the delayed text is rendered, which moves the number; replaces the written value.
    pub fn rendered(&mut self, sequence: u32) {
        self.latest = sequence;
    }

    /// True only when `now` is the latest recorded value and not 0 (0 means Sorello cannot see the clipboard).
    pub const fn is_current(self, now: u32) -> bool {
        now != 0 && now == self.latest
    }
}

/// One format the write sets, in order.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum WrittenFormat {
    /// `CF_UNICODETEXT`: delayed (rendered when something reads it), or with its data at once.
    UnicodeText {
        /// Offered on demand.
        delayed: bool,
    },
    /// A registered format, by name, with its data.
    Registered {
        /// The format's name.
        name: &'static str,
        /// Its data: the 32-bit value 0.
        data: [u8; 4],
    },
}

/// When the clipboard will be put back: delayed text followed by the three [`EXCLUSION_FORMATS`], each with the
/// 32-bit value 0, so history and cloud clipboard skip it. Otherwise the text with its data and nothing else: it
/// belongs to the user now.
pub fn written_formats(will_restore: bool) -> Vec<WrittenFormat> {
    if !will_restore {
        return vec![WrittenFormat::UnicodeText { delayed: false }];
    }
    let mut formats = vec![WrittenFormat::UnicodeText { delayed: true }];
    formats.extend(EXCLUSION_FORMATS.map(|name| WrittenFormat::Registered { name, data: [0; 4] }));
    formats
}

/// `text` as `CF_UNICODETEXT` data: UTF-16, each line feed not already after a carriage return made CR LF, then a
/// terminating null.
pub fn clipboard_text(text: &str) -> Vec<u16> {
    let mut units = Vec::with_capacity(text.len() + 1);
    let mut previous = None;
    for unit in text.encode_utf16() {
        if unit == u16::from(b'\n') && previous != Some(u16::from(b'\r')) {
            units.push(u16::from(b'\r'));
        }
        units.push(unit);
        previous = Some(unit);
    }
    units.push(0);
    units
}

/// Step 7: when the clipboard is put back. A read counts only strictly after `pasted_at` (an earlier one, such as a
/// clipboard manager's, rendered the text, so the destination's own read is never seen; a tie is not known to be
/// later, and waiting the full second is the safe side). With a read, the earlier of `read_at` +
/// [`RESTORE_AFTER_READ`] and `pasted_at` + [`RESTORE_LIMIT`]; without one, the latter.
pub fn restore_at(pasted_at: Instant, read_at: Option<Instant>) -> Instant {
    let limit = pasted_at + RESTORE_LIMIT;
    match read_at {
        Some(read) if read > pasted_at => (read + RESTORE_AFTER_READ).min(limit),
        _ => limit,
    }
}

/// One copied format's data. Its `Debug` output shows the size only: the bytes are the user's.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum SavedData {
    /// A global memory block's bytes.
    Global(Vec<u8>),
    /// An enhanced metafile's bits.
    EnhMetafile(Vec<u8>),
}

impl SavedData {
    /// How many bytes it holds.
    pub fn len(&self) -> usize {
        match self {
            SavedData::Global(bytes) | SavedData::EnhMetafile(bytes) => bytes.len(),
        }
    }

    /// True when it holds no bytes.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl fmt::Debug for SavedData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self {
            SavedData::Global(_) => "Global",
            SavedData::EnhMetafile(_) => "EnhMetafile",
        };
        write!(f, "{kind}({} bytes)", self.len())
    }
}

/// One copied format.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct SavedFormat {
    /// Its number.
    pub format: u32,
    /// Its data.
    pub data: SavedData,
}

/// Everything on the clipboard, copied in full, with the sequence number it was copied at.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct ClipboardSnapshot {
    formats: Vec<SavedFormat>,
    sequence: u32,
}

impl ClipboardSnapshot {
    /// The copied formats, in the order they are put back.
    pub fn formats(&self) -> &[SavedFormat] {
        &self.formats
    }
}

/// Why there is no copy to put back.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum NoSnapshot {
    /// A format could not be copied.
    Incomplete,
    /// The data passed [`SNAPSHOT_BYTE_LIMIT`].
    OverLimit,
    /// The copy took longer than [`SNAPSHOT_DEADLINE`].
    TimedOut,
    /// The clipboard could not be opened, or Sorello cannot see it.
    Unavailable,
}

/// The clipboard could not be opened, or refused the text.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ClipboardUnavailable;

/// What a write did.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Written {
    /// The copy that will be put back; `None` when the text was written plainly and stays.
    pub restoring: Option<ClipboardSnapshot>,
    /// The clipboard had changed since the copy given to the write, so a fresh copy was taken inside the write. The
    /// caller confirms the field again, since time passed.
    pub resnapshotted: bool,
}

/// How a restore ended.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Restore {
    /// The copy was put back; this many formats were refused and left out.
    Restored {
        /// Formats the system refused.
        refused: u32,
    },
    /// Someone else has written to the clipboard since; it is theirs and is left alone.
    NotCurrent,
    /// The clipboard could not be opened or emptied.
    Unavailable,
}

/// What reading one format gave.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum FormatRead {
    /// Its data.
    Data(SavedData),
    /// No data came back (its owner did not render it, or the handle was not what the format promises).
    Missing,
    /// It holds more bytes than were left in the budget.
    OverLimit,
}

/// The system calls on the clipboard, each one call, made on the clipboard thread with Sorello's owner window.
pub trait RawClipboard {
    /// One attempt to open the clipboard. False while another window holds it.
    fn open(&mut self) -> bool;
    /// Closes the clipboard this opened.
    fn close(&mut self);
    /// The sequence number. 0 when Sorello cannot see the clipboard.
    fn sequence(&self) -> u32;
    /// The formats on the open clipboard, in order; `None` when the enumeration failed.
    fn formats(&mut self) -> Option<Vec<u32>>;
    /// Reads one format from the open clipboard, as `action` says, refusing more than `limit` bytes.
    fn read(&mut self, format: u32, action: FormatAction, limit: u64) -> FormatRead;
    /// Empties the open clipboard and makes Sorello's window its owner.
    fn empty(&mut self) -> bool;
    /// Sets one copied format back.
    fn set(&mut self, format: &SavedFormat) -> bool;
    /// Sets `CF_UNICODETEXT` with these units (already [`clipboard_text`]).
    fn set_text(&mut self, units: &[u16]) -> bool;
    /// Sets `CF_UNICODETEXT` for delayed rendering.
    fn set_delayed_text(&mut self) -> bool;
    /// Registers the format `name` and sets it with `data`.
    fn set_registered(&mut self, name: &str, data: [u8; 4]) -> bool;
    /// Whether Sorello's window owns the clipboard, open or not.
    fn owns(&self) -> bool;
}

/// The clipboard's rules, held on the clipboard thread: what this transaction wrote, and the delayed text it owes.
/// Its `Debug` output says whether text is owed, never what.
#[derive(Default)]
pub struct ClipboardBook {
    own: Option<OwnSequence>,
    /// The text offered on demand and not yet rendered.
    owed: Option<Vec<u16>>,
}

impl ClipboardBook {
    /// A book with nothing written.
    pub fn new() -> Self {
        Self::default()
    }

    /// Copies everything on the clipboard to be put back later, in one open, within [`SNAPSHOT_DEADLINE`].
    pub fn snapshot(
        &mut self,
        raw: &mut dyn RawClipboard,
        clock: &dyn Clock,
    ) -> Result<ClipboardSnapshot, NoSnapshot> {
        let deadline = clock.now() + SNAPSHOT_DEADLINE;
        if !open(raw, clock) {
            return Err(NoSnapshot::Unavailable);
        }
        let copy = self.copy_open(raw, clock, deadline);
        raw.close();
        copy
    }

    /// Writes `text`. With `keep`, the copy to put back: the text is offered on demand with the exclusion formats.
    /// If the clipboard changed since `keep` was taken, a fresh copy is taken first in the same open, and if that
    /// fails the text is written plainly. Without `keep`, the text is written plainly with its data. If the system
    /// refuses a format after the clipboard was emptied, the copy is put back and the write fails.
    pub fn write(
        &mut self,
        raw: &mut dyn RawClipboard,
        clock: &dyn Clock,
        text: &str,
        keep: Option<ClipboardSnapshot>,
    ) -> Result<Written, ClipboardUnavailable> {
        if !open(raw, clock) {
            return Err(ClipboardUnavailable);
        }
        let mut resnapshotted = false;
        let restoring = match keep {
            Some(copy) if raw.sequence() != copy.sequence => {
                resnapshotted = true;
                self.copy_open(raw, clock, clock.now() + SNAPSHOT_DEADLINE)
                    .ok()
            }
            other => other,
        };
        let units = clipboard_text(text);
        if !raw.empty() {
            raw.close();
            return Err(ClipboardUnavailable);
        }
        self.own = None;
        self.owed = None;
        let all_set = written_formats(restoring.is_some())
            .into_iter()
            .all(|format| match format {
                WrittenFormat::UnicodeText { delayed: true } => raw.set_delayed_text(),
                WrittenFormat::UnicodeText { delayed: false } => raw.set_text(&units),
                WrittenFormat::Registered { name, data } => raw.set_registered(name, data),
            });
        if !all_set {
            if let Some(copy) = &restoring
                && raw.empty()
            {
                put_back(raw, copy);
            }
            raw.close();
            return Err(ClipboardUnavailable);
        }
        if restoring.is_some() {
            self.owed = Some(units);
        }
        raw.close();
        self.own = own_after_close(raw);
        Ok(Written {
            restoring,
            resnapshotted,
        })
    }

    /// The text stays for the user after all, and nothing will be put back. True when it is on the clipboard now:
    /// it was already plain, or it is written again plainly, without the exclusion formats, so history keeps it.
    /// False when someone else has written since (left alone) or the plain copy was refused; then `restoring` is put
    /// back so the user is not left with an empty clipboard.
    pub fn keep_for_user(
        &mut self,
        raw: &mut dyn RawClipboard,
        clock: &dyn Clock,
        text: &str,
        restoring: Option<ClipboardSnapshot>,
    ) -> bool {
        if !open(raw, clock) {
            return false;
        }
        let kept = self.keep_open(raw, text, restoring);
        raw.close();
        match kept {
            Keep::AlreadyPlain => true,
            Keep::Rewritten => {
                self.own = own_after_close(raw);
                true
            }
            Keep::Refused => false,
        }
    }

    /// Puts `copy` back, but only while the clipboard's sequence number is still the one this transaction's write,
    /// or its rendering, produced. Formats the system refuses are left out and counted.
    pub fn restore(
        &mut self,
        raw: &mut dyn RawClipboard,
        clock: &dyn Clock,
        copy: ClipboardSnapshot,
    ) -> Restore {
        if !open(raw, clock) {
            return Restore::Unavailable;
        }
        let current = self.own.is_some_and(|own| own.is_current(raw.sequence()));
        let restored = if !current {
            Restore::NotCurrent
        } else if !raw.empty() {
            Restore::Unavailable
        } else {
            self.own = None;
            self.owed = None;
            Restore::Restored {
                refused: put_back(raw, &copy),
            }
        };
        raw.close();
        restored
    }

    /// `WM_RENDERFORMAT` for `CF_UNICODETEXT`: something is reading the delayed text, and holds the clipboard open
    /// meanwhile, so this never opens it. Sets the text and records the sequence number it moved to. True when the
    /// text was rendered.
    pub fn render(&mut self, raw: &mut dyn RawClipboard) -> bool {
        let Some(units) = self.owed.take() else {
            return false;
        };
        if !raw.set_text(&units) {
            return false;
        }
        if let Some(own) = &mut self.own {
            own.rendered(raw.sequence());
        }
        true
    }

    /// `WM_RENDERALLFORMATS`: Sorello's window is going away while it owes the text. Opens the clipboard and renders
    /// the text only if Sorello still owns it; never empties it first.
    pub fn render_all(&mut self, raw: &mut dyn RawClipboard) {
        if self.owed.is_none() || !raw.open() {
            return;
        }
        if raw.owns() {
            self.render(raw);
        }
        raw.close();
    }

    /// `WM_DESTROYCLIPBOARD`: someone emptied the clipboard; the delayed text is owed no longer.
    pub fn destroyed(&mut self) {
        self.owed = None;
    }

    /// Whether delayed text is still owed, so the window must render it before it goes.
    pub fn owes_text(&self) -> bool {
        self.owed.is_some()
    }

    fn keep_open(
        &mut self,
        raw: &mut dyn RawClipboard,
        text: &str,
        restoring: Option<ClipboardSnapshot>,
    ) -> Keep {
        if !self.own.is_some_and(|own| own.is_current(raw.sequence())) {
            return Keep::Refused;
        }
        let Some(copy) = restoring else {
            return Keep::AlreadyPlain;
        };
        if !raw.empty() {
            return Keep::Refused;
        }
        self.owed = None;
        self.own = None;
        if raw.set_text(&clipboard_text(text)) {
            return Keep::Rewritten;
        }
        if raw.empty() {
            put_back(raw, &copy);
        }
        Keep::Refused
    }

    /// The snapshot proper, on a clipboard this already opened.
    fn copy_open(
        &mut self,
        raw: &mut dyn RawClipboard,
        clock: &dyn Clock,
        deadline: Instant,
    ) -> Result<ClipboardSnapshot, NoSnapshot> {
        // Text this still owes would be requested from this very thread; render it first instead.
        if self.owed.is_some() && raw.owns() {
            self.render(raw);
        }
        let formats = raw.formats().ok_or(NoSnapshot::Unavailable)?;
        let SnapshotPlan::Complete(planned) = plan_snapshot(&formats) else {
            return Err(NoSnapshot::Incomplete);
        };
        let mut budget = SnapshotBudget::new();
        let mut copied = Vec::with_capacity(planned.len());
        for (format, action) in planned {
            if action == FormatAction::Skip {
                continue;
            }
            if clock.now() > deadline {
                return Err(NoSnapshot::TimedOut);
            }
            let data = match raw.read(format, action, budget.remaining()) {
                FormatRead::Data(data) => data,
                FormatRead::Missing => return Err(NoSnapshot::Incomplete),
                FormatRead::OverLimit => return Err(NoSnapshot::OverLimit),
            };
            if !budget.add(data.len() as u64) {
                return Err(NoSnapshot::OverLimit);
            }
            copied.push(SavedFormat { format, data });
        }
        if clock.now() > deadline {
            return Err(NoSnapshot::TimedOut);
        }
        match raw.sequence() {
            0 => Err(NoSnapshot::Unavailable),
            sequence => Ok(ClipboardSnapshot {
                formats: copied,
                sequence,
            }),
        }
    }
}

impl fmt::Debug for ClipboardBook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClipboardBook")
            .field("own", &self.own)
            .field("owes_text", &self.owed.is_some())
            .finish()
    }
}

/// What keeping the text for the user did, on the open clipboard.
enum Keep {
    /// The text was written plainly before, and is still there.
    AlreadyPlain,
    /// The text was written again plainly; the number is recorded once the clipboard is closed.
    Rewritten,
    /// Someone else has written since, or the plain write was refused (and the copy put back).
    Refused,
}

/// Sorello's own number, read once it has closed the clipboard after changing it. The number is read first and the
/// owner second: only Sorello's own thread makes its window the owner again, so if it still owns the clipboard now,
/// nobody emptied it before the number was read, and the number is the one Sorello's change left.
fn own_after_close(raw: &dyn RawClipboard) -> Option<OwnSequence> {
    let sequence = raw.sequence();
    raw.owns().then_some(OwnSequence::written(sequence))
}

/// Opens the clipboard, retrying every [`CLIPBOARD_OPEN_RETRY`] for up to [`CLIPBOARD_OPEN_LIMIT`].
fn open(raw: &mut dyn RawClipboard, clock: &dyn Clock) -> bool {
    let deadline = clock.now() + CLIPBOARD_OPEN_LIMIT;
    loop {
        if raw.open() {
            return true;
        }
        let now = clock.now();
        if now >= deadline {
            return false;
        }
        clock.sleep_until((now + CLIPBOARD_OPEN_RETRY).min(deadline));
    }
}

/// Sets every format of `copy` on the emptied, open clipboard, then the [`EXCLUSION_FORMATS`] (ruling W8): putting
/// the user's clip back is a new clipboard change, and without them history and cloud clipboard would list it a
/// second time. Returns how many formats, copied or exclusion, were refused.
fn put_back(raw: &mut dyn RawClipboard, copy: &ClipboardSnapshot) -> u32 {
    let copied = copy
        .formats
        .iter()
        .filter(|format| !raw.set(format))
        .count();
    let markers = EXCLUSION_FORMATS
        .iter()
        .filter(|name| !raw.set_registered(name, [0; 4]))
        .count();
    u32::try_from(copied + markers).unwrap_or(u32::MAX)
}
