//! Every glyph the app draws, as one enum (ui.md, 1.3). Ruling U10: a glyph `rune-kit-core` ships is used as it
//! is; the rest are vector outlines of our own, drawn on the same 16-unit grid with 1-unit strokes so the set
//! reads as one. No icon font is drawn, so the snapshots made on the Mac show the glyphs Windows draws.

use rune::{Color, El, Icon, icon};
use rune_kit_core::glyphs as kit;

/// A glyph, named for what it shows.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Glyph {
    /// Sidebar General.
    Settings,
    /// Sidebar Shortcuts; setup's shortcut step.
    Keyboard,
    /// Sidebar Dictionary; the Dictionary's empty state.
    Book,
    /// Sidebar Rules; the macros' empty state.
    Rules,
    /// Sidebar Run Log; Keep a Run Log; the Run Log's empty state.
    History,
    /// The Run Log turned off.
    HistoryOff,
    /// Sidebar About.
    Info,
    /// The speech model's row.
    Chip,
    /// Microphone rows; setup's microphone step.
    Mic,
    /// A blocked microphone.
    MicOff,
    /// Numbers as digits.
    Number,
    /// Spoken quotes and brackets.
    Quote,
    /// Say "press enter"; a command alone in the Run Log; the notice about Enter.
    Return,
    /// Open at sign-in.
    Power,
    /// Restore the clipboard; the clipboard notices.
    Clipboard,
    /// Run Log copy.
    Copy,
    /// Done.
    Check,
    /// Double-tap Hold to Talk.
    Tap,
    /// The prompt tag's row.
    Tag,
    /// The pill's prompt tag.
    TagFill,
    /// A word used everywhere.
    Globe,
    /// A word limited to apps.
    AppCheck,
    /// Delete.
    Trash,
    /// Edit a macro.
    Pencil,
    /// Add a macro.
    Plus,
    /// A macro's text line.
    ArrowTurn,
    /// Play a recording.
    Play,
    /// Stop playing.
    Stop,
    /// Transcribe again; retry.
    Retry,
    /// Put Hold to Talk back to its default.
    Undo,
    /// Clear a shortcut; remove a chip.
    Close,
    /// A recorder listening.
    CloseCircle,
    /// A pop-up face.
    Chevrons,
    /// Setup's Back.
    Back,
    /// Setup's model step.
    Download,
    /// Setup's test step.
    TextCursor,
    /// Setup's welcome: on this PC.
    Laptop,
    /// Setup's welcome; About's privacy row.
    EyeOff,
    /// Setup's welcome: kept only here.
    Lock,
    /// A problem. Always ember.
    Warning,
    /// The busy notice.
    Hourglass,
    /// The nothing-heard notice.
    NothingHeard,
}

impl Glyph {
    /// Every glyph, for the contact sheet and the tests.
    pub const ALL: [Glyph; 42] = [
        Glyph::Settings,
        Glyph::Keyboard,
        Glyph::Book,
        Glyph::Rules,
        Glyph::History,
        Glyph::HistoryOff,
        Glyph::Info,
        Glyph::Chip,
        Glyph::Mic,
        Glyph::MicOff,
        Glyph::Number,
        Glyph::Quote,
        Glyph::Return,
        Glyph::Power,
        Glyph::Clipboard,
        Glyph::Copy,
        Glyph::Check,
        Glyph::Tap,
        Glyph::Tag,
        Glyph::TagFill,
        Glyph::Globe,
        Glyph::AppCheck,
        Glyph::Trash,
        Glyph::Pencil,
        Glyph::Plus,
        Glyph::ArrowTurn,
        Glyph::Play,
        Glyph::Stop,
        Glyph::Retry,
        Glyph::Undo,
        Glyph::Close,
        Glyph::CloseCircle,
        Glyph::Chevrons,
        Glyph::Back,
        Glyph::Download,
        Glyph::TextCursor,
        Glyph::Laptop,
        Glyph::EyeOff,
        Glyph::Lock,
        Glyph::Warning,
        Glyph::Hourglass,
        Glyph::NothingHeard,
    ];

    /// The outline drawn for it.
    pub fn icon(self) -> &'static Icon {
        match self {
            Glyph::Settings => &SETTINGS,
            Glyph::Keyboard => &kit::KEYBOARD,
            Glyph::Book => &BOOK,
            Glyph::Rules => &RULES,
            Glyph::History => &HISTORY,
            Glyph::HistoryOff => &HISTORY_OFF,
            Glyph::Info => &INFO,
            Glyph::Chip => &CHIP,
            Glyph::Mic => &kit::MIC,
            Glyph::MicOff => &MIC_OFF,
            Glyph::Number => &NUMBER,
            Glyph::Quote => &QUOTE,
            Glyph::Return => &RETURN,
            Glyph::Power => &POWER,
            Glyph::Clipboard => &CLIPBOARD,
            Glyph::Copy => &kit::COPY,
            Glyph::Check => &CHECK,
            Glyph::Tap => &TAP,
            Glyph::Tag => &TAG,
            Glyph::TagFill => &TAG_FILL,
            Glyph::Globe => &GLOBE,
            Glyph::AppCheck => &APP_CHECK,
            Glyph::Trash => &TRASH,
            Glyph::Pencil => &PENCIL,
            Glyph::Plus => &kit::PLUS,
            Glyph::ArrowTurn => &ARROW_TURN,
            Glyph::Play => &PLAY,
            Glyph::Stop => &STOP,
            Glyph::Retry => &RETRY,
            Glyph::Undo => &UNDO,
            Glyph::Close => &kit::CLOSE,
            Glyph::CloseCircle => &CLOSE_CIRCLE,
            Glyph::Chevrons => &CHEVRONS,
            Glyph::Back => &BACK,
            Glyph::Download => &DOWNLOAD,
            Glyph::TextCursor => &kit::CURSOR_TEXT,
            Glyph::Laptop => &LAPTOP,
            Glyph::EyeOff => &kit::EYE_OFF,
            Glyph::Lock => &kit::LOCK,
            Glyph::Warning => &WARNING,
            Glyph::Hourglass => &HOURGLASS,
            Glyph::NothingHeard => &NOTHING_HEARD,
        }
    }

    /// How much larger than its nominal size the outline is drawn, so its ink is the size of the Mac's symbol in the
    /// same place (an SF Symbol at a point size fills more of its box than a 16-unit outline does). Measured on the
    /// snapshots, ink against ink at 2x, in each place the glyph appears; the scales below are those measurements.
    /// Glyphs the Mac never draws take the median of our own outlines' scales, 1.35.
    pub fn optical(self) -> f32 {
        match self {
            Glyph::Settings => 1.29,
            Glyph::Keyboard => 1.38,
            Glyph::Book => 1.35,
            Glyph::Rules => 1.40,
            Glyph::History => 1.36,
            Glyph::HistoryOff => 1.52,
            Glyph::Info => 1.08,
            Glyph::Chip => 1.17,
            Glyph::Mic => 1.21,
            Glyph::MicOff => 1.21,
            Glyph::Number => 1.23,
            Glyph::Quote => 1.58,
            Glyph::Return => 1.56,
            Glyph::Power => 1.26,
            Glyph::Clipboard => 1.52,
            Glyph::Copy => 1.67,
            Glyph::Check => 1.0,
            Glyph::Tap => 1.35,
            Glyph::Tag => 1.41,
            Glyph::TagFill => 1.3,
            Glyph::Globe => 1.25,
            Glyph::AppCheck => 1.42,
            Glyph::Trash => 1.5,
            Glyph::Pencil => 1.11,
            Glyph::Plus => 1.57,
            Glyph::ArrowTurn => 1.31,
            Glyph::Play => 1.2,
            Glyph::Stop => 1.37,
            Glyph::Retry => 1.44,
            Glyph::Undo => 1.35,
            Glyph::Close => 1.6,
            Glyph::CloseCircle => 1.19,
            Glyph::Chevrons => 1.38,
            Glyph::Back => 1.58,
            Glyph::Download => 1.2,
            Glyph::TextCursor => 1.31,
            Glyph::Laptop => 1.59,
            Glyph::EyeOff => 1.42,
            Glyph::Lock => 1.17,
            Glyph::Warning => 1.17,
            Glyph::Hourglass => 1.35,
            Glyph::NothingHeard => 1.35,
        }
    }

    /// The glyph in `color`, taking `size` DIPs square in the layout and drawn at its [`optical`](Self::optical)
    /// scale, centred, so it is as large as the Mac's symbol without moving anything beside it. Decorative:
    /// whatever it sits in carries the accessible name.
    pub fn el(self, size: f32, color: Color) -> El {
        // The icon itself, so a caller's colour, key or hover colour reaches it; negative margins give back what it
        // draws beyond `size`.
        let drawn = size * self.optical();
        let spill = (size - drawn) / 2.0;
        icon(self.icon(), drawn).color(color).mx(spill).my(spill)
    }
}

// Our own outlines, 16 units square, 1-unit strokes, round caps: the weight of `rune-kit-core`'s.

macro_rules! glyph {
    ($name:ident, $id:literal, $body:expr) => {
        static $name: Icon = Icon {
            name: concat!("sorello-", $id),
            view: 16.0,
            body: $body,
        };
    };
}

glyph!(
    SETTINGS,
    "settings",
    concat!(
        r#"<circle cx="8" cy="8" r="2" stroke="currentColor"/>"#,
        r#"<path d="M8 1.5L9.2 3.1L11.2 2.6L11.6 4.6L13.4 5.4L12.6 7.3L13.9 8.8L12.3 10L12.4 12L10.4 12.2L9.3 13.9L8 12.4L6.7 13.9L5.6 12.2L3.6 12L3.7 10L2.1 8.8L3.4 7.3L2.6 5.4L4.4 4.6L4.8 2.6L6.8 3.1Z" stroke="currentColor" stroke-linejoin="round"/>"#
    )
);
glyph!(
    BOOK,
    "book",
    r#"<path d="M3.5 2.5H11.5A1 1 0 0 1 12.5 3.5V13.5H4.5A1 1 0 0 1 3.5 12.5V2.5ZM3.5 12.5A1 1 0 0 1 4.5 11.5H12.5M6 9L8 4.5L10 9M6.7 7.5H9.3" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    RULES,
    "rules",
    r#"<path d="M2.5 4A1.5 1.5 0 0 1 4 2.5H12A1.5 1.5 0 0 1 13.5 4V10A1.5 1.5 0 0 1 12 11.5H7L4.5 13.5V11.5H4A1.5 1.5 0 0 1 2.5 10ZM5.5 5.5H10.5M5.5 8.5H8.5" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    HISTORY,
    "history",
    r#"<path d="M2.6 6.5A5.6 5.6 0 1 1 2.5 9M2 3.5V6.5H5M8 5V8.2L10.2 9.5" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    HISTORY_OFF,
    "history-off",
    r#"<path d="M13.2 6A5.6 5.6 0 1 0 8 13.6M8 5V8.2M10.5 10.5L13.5 13.5M13.5 10.5L10.5 13.5" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    CHIP,
    "chip",
    r#"<rect x="4" y="4" width="8" height="8" rx="1" stroke="currentColor" stroke-width="1.2"/><rect x="6.25" y="6.25" width="3.5" height="3.5" rx="0.5" stroke="currentColor" stroke-width="1.2"/><path d="M6 1.75V4M10 1.75V4M6 12V14.25M10 12V14.25M1.75 6H4M1.75 10H4M12 6H14.25M12 10H14.25" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#
);
glyph!(
    MIC_OFF,
    "mic-off",
    r#"<path d="M10.5 6.5V4A2.5 2.5 0 0 0 5.7 3M5.5 6V7A2.5 2.5 0 0 0 9.4 9.1M3.5 7V7.5A4.5 4.5 0 0 0 11.4 10.4M12.5 7V7.5M8 12V14.5M5.5 14.5H10.5M2 2L14 14" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    NUMBER,
    "number",
    r#"<path d="M6.5 2.5L5 13.5M11 2.5L9.5 13.5M3 5.75H13.5M2.5 10.25H13" stroke="currentColor" stroke-linecap="round"/>"#
);
glyph!(
    QUOTE,
    "quote",
    r#"<path d="M3 11.5V8.5C3 6 4 4.5 6 4M3 8.5H6.5V11.5H3M9 11.5V8.5C9 6 10 4.5 12 4M9 8.5H12.5V11.5H9" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    RETURN,
    "return",
    r#"<path d="M13 3.5V8A1.5 1.5 0 0 1 11.5 9.5H3.5M6.5 6.5L3.5 9.5L6.5 12.5" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    POWER,
    "power",
    r#"<path d="M8 2V7.5M4.8 4.2A5.5 5.5 0 1 0 11.2 4.2" stroke="currentColor" stroke-linecap="round"/>"#
);
glyph!(
    CLIPBOARD,
    "clipboard",
    r#"<path d="M5.5 3H4A1 1 0 0 0 3 4V13.5A1 1 0 0 0 4 14.5H12A1 1 0 0 0 13 13.5V4A1 1 0 0 0 12 3H10.5M6 2H10V4.5H6ZM5.5 8H10.5M5.5 10.75H9" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    TAP,
    "tap",
    r#"<path d="M6.5 8.5V3.5A1.25 1.25 0 0 1 9 3.5V7.5L11.6 8.2A1.5 1.5 0 0 1 12.7 10L12 13.5H6.8L4.3 10.6A1.1 1.1 0 0 1 6 9.2L6.5 9.7M4 4.5A4 4 0 0 1 11.5 4.5" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    TAG,
    "tag",
    r#"<path d="M2.5 3.5V7.6L8.4 13.5L13.5 8.4L7.6 2.5H3.5A1 1 0 0 0 2.5 3.5Z" stroke="currentColor" stroke-linejoin="round"/><circle cx="5.5" cy="5.5" r="1" fill="currentColor"/>"#
);
glyph!(
    TAG_FILL,
    "tag-fill",
    r#"<path fill="currentColor" fill-rule="evenodd" d="M2 3.5A1.5 1.5 0 0 1 3.5 2H7.8L14.2 8.4L8.4 14.2L2 7.8ZM5.5 7A1.5 1.5 0 1 0 5.5 4A1.5 1.5 0 0 0 5.5 7Z"/>"#
);
glyph!(
    GLOBE,
    "globe",
    r#"<circle cx="8" cy="8" r="6" stroke="currentColor" stroke-width="1.3"/><path d="M2 8H14M8 2C9.8 4 9.8 12 8 14M8 2C6.2 4 6.2 12 8 14" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>"#
);
glyph!(
    APP_CHECK,
    "app-check",
    r#"<path d="M9 2.5H4A1.5 1.5 0 0 0 2.5 4V12A1.5 1.5 0 0 0 4 13.5H12A1.5 1.5 0 0 0 13.5 12V7M10 4L11.5 5.5L14.5 2.5" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    TRASH,
    "trash",
    r#"<path d="M2.5 4H13.5M6 4V2.5H10V4M4 4L4.7 13.5H11.3L12 4M6.75 6.5V11M9.25 6.5V11" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    PENCIL,
    "pencil",
    r#"<path d="M10.5 2.5L13.5 5.5L5.5 13.5H2.5V10.5ZM9 4L12 7" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    ARROW_TURN,
    "arrow-turn",
    r#"<path d="M3.5 2.5V8A1.5 1.5 0 0 0 5 9.5H13M10 6.5L13 9.5L10 12.5" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    PLAY,
    "play",
    r#"<path fill="currentColor" d="M4.5 2.8V13.2A0.6 0.6 0 0 0 5.4 13.7L13.4 8.5A0.6 0.6 0 0 0 13.4 7.5L5.4 2.3A0.6 0.6 0 0 0 4.5 2.8Z"/>"#
);
glyph!(
    STOP,
    "stop",
    r#"<rect x="3.5" y="3.5" width="9" height="9" rx="1.5" fill="currentColor"/>"#
);
glyph!(
    RETRY,
    "retry",
    r#"<path d="M13 8A5 5 0 1 1 11.5 4.4M13 2V5H10" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    UNDO,
    "undo",
    r#"<path d="M5.5 3.5L2.5 6.5L5.5 9.5M2.5 6.5H9.5A4 4 0 0 1 9.5 14.5H6" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    CHEVRONS,
    "chevrons",
    r#"<path d="M5 6L8 3L11 6M5 10L8 13L11 10" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    DOWNLOAD,
    "download",
    r#"<circle cx="8" cy="8" r="6" stroke="currentColor" stroke-width="0.8"/><path d="M8 4.5V11M5.5 8.5L8 11L10.5 8.5" stroke="currentColor" stroke-width="0.8" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    LAPTOP,
    "laptop",
    r#"<path d="M3.5 4A1 1 0 0 1 4.5 3H11.5A1 1 0 0 1 12.5 4V10.5H3.5ZM1.5 10.5H14.5L13.8 12.5H2.2Z" stroke="currentColor" stroke-width="0.75" stroke-linejoin="round"/>"#
);
glyph!(
    WARNING,
    "warning",
    r#"<path fill="currentColor" fill-rule="evenodd" d="M6.9 2.1A1.25 1.25 0 0 1 9.1 2.1L14.8 12.2A1.25 1.25 0 0 1 13.7 14H2.3A1.25 1.25 0 0 1 1.2 12.2ZM7.25 5.5H8.75L8.5 9.75H7.5ZM8 10.75A0.9 0.9 0 1 0 8 12.55A0.9 0.9 0 0 0 8 10.75Z"/>"#
);
glyph!(
    HOURGLASS,
    "hourglass",
    r#"<path d="M4 1.5H12M4 14.5H12M5 1.5V4L8 8L11 4V1.5M5 14.5V12L8 8L11 12V14.5" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    NOTHING_HEARD,
    "nothing-heard",
    r#"<path d="M2 8H3M4.5 6V10M7 4V12M9.5 6.5V9.5M12 7.5V8.5M2 2L14 14" stroke="currentColor" stroke-linecap="round"/>"#
);

// The kit's info, check, back chevron and circled × drawn heavier, or filled as the Mac's is: at the kit's 1-unit
// stroke they stay lighter than the Mac's symbols at any size.
glyph!(
    INFO,
    "info",
    r#"<circle cx="8" cy="8" r="6.5" stroke="currentColor" stroke-width="1.4"/><path d="M8 7.25V11.25M8 4.6V4.9" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#
);
glyph!(
    CHECK,
    "check",
    r#"<path d="M3.5 8.2L6.4 11.5L12.5 4.5" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    BACK,
    "back",
    r#"<path d="M9.5 4.5L6 8L9.5 11.5" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#
);
glyph!(
    CLOSE_CIRCLE,
    "close-circle",
    r#"<path fill="currentColor" fill-rule="evenodd" d="M8 1.5A6.5 6.5 0 1 1 8 14.5A6.5 6.5 0 1 1 8 1.5ZM5.55 4.5L4.5 5.55L6.95 8L4.5 10.45L5.55 11.5L8 9.05L10.45 11.5L11.5 10.45L9.05 8L11.5 5.55L10.45 4.5L8 6.95Z"/>"#
);
