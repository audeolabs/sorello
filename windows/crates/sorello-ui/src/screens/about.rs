//! About (ui.md, 4.9): the mark on its island with the app's name and version, the privacy promise, the speech
//! model's notice and every other notice, each with a View that reports which notice to show.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use rune::tok::{Family, TextStyle};
use rune::{El, GrowthSpec, ScrollSpec, Tx, col, el, text};

use crate::components::{
    Button, ButtonSize, Group, Inset, Row, card, document_dialog, mark_emblem, page,
    words as keyed_words,
};
use crate::glyph::Glyph;
use crate::main_window::MainWindow;
use crate::strings::{about as words, main_window as titles};
use crate::theme::{self, metrics};

/// A third-party notice's identifier.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct NoticeId(pub String);

/// A notice's row.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct NoticeRow {
    /// Names it in actions.
    pub id: NoticeId,
    /// Its title (`kea-b-0.1`, `Urbanist`).
    pub title: String,
    /// Its line ("Derived from NVIDIA Parakeet v2, CC-BY-4.0. Licence and attribution.").
    pub detail: String,
}

/// What About shows. Name and version come from the build, never from code.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AboutValue {
    /// The app's name.
    pub app_name: String,
    /// Its version.
    pub version: String,
    /// Its build number, if it has one: the version line shows it in brackets. A Windows build has none in v0
    /// (ruling A14).
    pub build: Option<String>,
    /// The copyright line, if the build has one.
    pub copyright: Option<String>,
    /// The speech model's notice.
    pub model_notice: NoticeRow,
    /// Every other notice.
    pub notices: Vec<NoticeRow>,
    /// The notice whose text is shown, in a dialog over the whole window, or none. The app sets it when asked with
    /// [`AboutAction::ShowNotice`] and clears it when asked with [`AboutAction::CloseNotice`]; the dialog is the
    /// value's, never the click's, as the Run Log's is.
    pub shown: Option<ShownNotice>,
}

/// A notice shown in full.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ShownNotice {
    /// Which notice: the row whose View opened it, where keyboard focus goes back when it closes.
    pub id: NoticeId,
    /// The dialog's title: the row's title.
    pub title: String,
    /// The whole text.
    pub text: NoticeText,
}

/// A notice's whole text, as its dialog shows it.
///
/// The text is Markdown, and the dialog shows it as written but for two kinds of line: a fence's (three or more
/// backticks or tildes, and perhaps a word, alone on the line) is not shown, and a heading's (one to six `#`s, a
/// space, then words) shows its words as a heading. Every other character is shown, in order, but for blank lines'
/// whitespace: each run of blank lines shows as one.
///
/// It is cut once, when it is made, into blocks of at most [`NoticeText::BLOCK_LINES`] lines at its blank lines,
/// headings and fences, so that the dialog lays out only the blocks near what is in view, however long the text is.
/// Cloning is cheap, two texts are equal when their characters are, and its `Debug` gives only its length.
#[derive(Clone)]
pub struct NoticeText(Arc<Cut>);

struct Cut {
    text: Box<str>,
    blocks: Box<[Block]>,
}

/// Lines shown together: a run of text lines, or a heading's words.
struct Block {
    range: Range<usize>,
    heading: bool,
    after_blank: bool,
}

/// Ends the text block being gathered, if there is one, at `end`.
fn close(open: &mut Option<(usize, usize)>, end: usize, blank: &mut bool, blocks: &mut Vec<Block>) {
    if let Some((start, _)) = open.take() {
        blocks.push(Block {
            range: start..end,
            heading: false,
            after_blank: std::mem::take(blank),
        });
    }
}

/// What a line of a notice is, to the dialog.
enum Line {
    Blank,
    Fence,
    /// A heading, with where its words are in the line.
    Heading(Range<usize>),
    Text,
}

impl Line {
    fn of(line: &str) -> Line {
        let bare = line.trim_end_matches(['\n', '\r']);
        if bare.trim().is_empty() {
            return Line::Blank;
        }
        for mark in ['`', '~'] {
            let run = bare.chars().take_while(|&c| c == mark).count();
            if run >= 3
                && !bare[run..].trim().contains(char::is_whitespace)
                && !bare[run..].contains(mark)
            {
                return Line::Fence;
            }
        }
        let level = bare.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&level)
            && bare[level..].starts_with(' ')
            && !bare[level..].trim().is_empty()
        {
            let words = bare[level..].trim();
            let start = bare.len() - bare[level..].trim_start().len();
            return Line::Heading(start..start + words.len());
        }
        Line::Text
    }
}

impl NoticeText {
    /// The most lines a block holds. A longer run is cut into blocks of this many, which show with no space
    /// between them.
    pub const BLOCK_LINES: usize = 24;

    /// `text`, cut into its blocks.
    pub fn new(text: &str) -> Self {
        let mut blocks = Vec::new();
        // The text block being gathered: where it starts and how many lines it has.
        let mut open: Option<(usize, usize)> = None;
        // Whether a blank line has come since the last block was closed.
        let mut blank = false;
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            let end = at + line.len();
            match Line::of(line) {
                Line::Blank => {
                    close(&mut open, at, &mut blank, &mut blocks);
                    blank = true;
                }
                Line::Fence => close(&mut open, at, &mut blank, &mut blocks),
                Line::Heading(words) => {
                    close(&mut open, at, &mut blank, &mut blocks);
                    blocks.push(Block {
                        range: at + words.start..at + words.end,
                        heading: true,
                        after_blank: std::mem::take(&mut blank),
                    });
                }
                Line::Text => {
                    let (start, lines) = open.unwrap_or((at, 0));
                    open = Some((start, lines + 1));
                    if lines + 1 == Self::BLOCK_LINES {
                        close(&mut open, end, &mut blank, &mut blocks);
                    }
                }
            }
            at = end;
        }
        close(&mut open, at, &mut blank, &mut blocks);
        NoticeText(Arc::new(Cut {
            text: text.into(),
            blocks: blocks.into(),
        }))
    }

    /// The text as it was given.
    pub fn as_str(&self) -> &str {
        &self.0.text
    }

    /// How many blocks it was cut into.
    pub(crate) fn block_count(&self) -> usize {
        self.0.blocks.len()
    }

    /// Block `index`: its lines without the last line break (a heading's words alone), whether it is a heading,
    /// and whether a blank line stood before it. Empty past the end.
    pub(crate) fn block(&self, index: usize) -> (&str, bool, bool) {
        self.0
            .blocks
            .get(index)
            .map_or(("", false, false), |block| {
                (
                    self.0.text[block.range.clone()].trim_end_matches(['\n', '\r']),
                    block.heading,
                    block.after_blank && index > 0,
                )
            })
    }
}

impl PartialEq for NoticeText {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.text == other.0.text
    }
}

impl Eq for NoticeText {}

impl std::fmt::Debug for NoticeText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "NoticeText({} bytes)", self.0.text.len())
    }
}

/// What the user did on About.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum AboutAction {
    /// Show a notice's full text: View, on its row.
    ShowNotice(NoticeId),
    /// Stop showing it: the dialog's Close, Escape in the dialog, or leaving About while it shows.
    CloseNotice,
}

/// The emblem card's padding: a row's side inset and 6 more.
const EMBLEM_CARD_PADDING: f32 = metrics::ROW_SIDE + 6.0;
/// Between the emblem card's lines.
const EMBLEM_CARD_GAP: f32 = 6.0;
/// The extra space under the emblem, before the name.
const UNDER_EMBLEM: f32 = 12.0;

/// About's page. The Acknowledgements group is there only when there are notices besides the model's; the
/// copyright line is the footnote of the last group, whichever that is.
pub(crate) fn view(w: &MainWindow) -> El {
    let value = &w.value().about;
    let model_group = with_footnote(
        Group::new("about/model-group").title(words::SPEECH_MODEL),
        value
            .copyright
            .as_ref()
            .filter(|_| value.notices.is_empty()),
    );
    let mut groups = vec![
        emblem_card(value),
        Group::new("about/privacy-group")
            .title(words::PRIVACY)
            .build(card(
                "about/privacy-card",
                Inset::Glyphs,
                [Row::new("about/privacy", words::PRIVACY_TITLE)
                    .glyph_tinted(Glyph::EyeOff, theme::ink())
                    .detail(words::privacy_detail(&value.app_name))
                    .build()],
            )),
        model_group.build(card(
            "about/model-card",
            Inset::Words,
            [notice_row("about/model", &value.model_notice)],
        )),
    ];
    if !value.notices.is_empty() {
        let rows = value
            .notices
            .iter()
            .enumerate()
            .map(|(index, notice)| notice_row(&format!("about/notice-{index}"), notice));
        groups.push(
            with_footnote(
                Group::new("about/notices-group").title(words::ACKNOWLEDGEMENTS),
                value.copyright.as_ref(),
            )
            .build(card("about/notices-card", Inset::Words, rows)),
        );
    }
    let page = page("about", titles::ABOUT, None, groups);
    match &value.shown {
        Some(shown) => page.portal("main-window", notice_dialog(shown)),
        None => page,
    }
}

/// The notice dialog's key, and the prefix of every part of it.
const DIALOG: &str = "about/notice-dialog";
/// A notice's text: the document face, so the licences' own columns and indents line up as they were written.
const NOTICE_TEXT: TextStyle = TextStyle::new(11.5, 400.0).family(Family::Mono);
/// The space a run of blank lines between two blocks shows as: one line of [`NOTICE_TEXT`].
const BLANK_LINE: f32 = 15.0;
/// What a block not yet laid out is guessed to take: a few lines of [`NOTICE_TEXT`].
const BLOCK_ESTIMATE: f32 = 90.0;

/// The dialog showing `shown`: its title, its whole text in a region that scrolls (and takes focus, so the arrow
/// keys, Page Up and Down, Home and End move through it), and Close. Only the blocks near the region's view are
/// laid out, so opening the longest notice costs what opening a short one does.
fn notice_dialog(shown: &ShownNotice) -> El {
    let blocks = col()
        .key(format!("{DIALOG}/blocks"))
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            shown.text.block_count(),
            BLOCK_ESTIMATE,
            |_: &MainWindow, index| Cow::Owned(format!("{DIALOG}/text/{index}")),
            |w: &MainWindow, index| match &w.value().about.shown {
                Some(shown) => notice_block(&shown.text, index),
                None => el(),
            },
        )
        // Rows are keyed by position, so a different notice must not inherit the last one's measured heights.
        .virtual_rows_version(&shown.id.0);
    let region = col()
        .key(format!("{DIALOG}/text"))
        .w_full()
        .label(words::notice_text_named(&shown.title))
        .focusable(true)
        .focus_ring(2.0, 3.0, theme::ink_alpha(0.85))
        .scroll(ScrollSpec::default())
        .child(blocks);
    let close = Button::primary(format!("{DIALOG}/close"), words::CLOSE)
        .build(|w: &mut MainWindow, _: &mut Tx| w.report(AboutAction::CloseNotice));
    document_dialog(
        DIALOG,
        &shown.title,
        region,
        vec![close],
        |w: &mut MainWindow, _: &mut Tx| w.report(AboutAction::CloseNotice),
    )
}

/// Block `index` of a notice's text, with a blank line's space above it when one stood there. A heading is in the
/// body face, semibold, in ink, and a screen reader hears it as a heading.
fn notice_block(notice: &NoticeText, index: usize) -> El {
    let (words, heading, after_blank) = notice.block(index);
    let block = text(words.to_owned()).wrap().w_full();
    let block = if heading {
        block
            .font(theme::body(13.0, 600.0))
            .color(theme::ink())
            .role("heading")
    } else {
        block.font(NOTICE_TEXT).color(theme::secondary())
    };
    if after_blank {
        block.pt(BLANK_LINE)
    } else {
        block
    }
}

fn with_footnote(group: Group, footnote: Option<&String>) -> Group {
    match footnote {
        Some(footnote) => group.footnote(footnote.as_str()),
        None => group,
    }
}

/// The mark on its island, then the app's name in display 40 and its version, in a card of their own.
fn emblem_card(value: &AboutValue) -> El {
    col()
        .key("about/emblem-card")
        .w_full()
        .px(EMBLEM_CARD_PADDING)
        .py(EMBLEM_CARD_PADDING)
        .gap(EMBLEM_CARD_GAP)
        .radius(metrics::CARD_RADIUS)
        .fill(theme::card())
        .child(mark_emblem("about/emblem", 1.0).mb(UNDER_EMBLEM))
        .child(keyed_words(
            "about/name",
            value.app_name.as_str(),
            theme::display(40.0),
            theme::ink(),
        ))
        .child(
            text(words::version(&value.version, value.build.as_deref()))
                .key("about/version")
                .font(theme::tabular(theme::body(13.0, 400.0)))
                .color(theme::secondary())
                .selectable(true),
        )
}

/// A notice: its title, its line, and View, which a screen reader names after the notice.
fn notice_row(key: &str, notice: &NoticeRow) -> El {
    let id = notice.id.clone();
    let view = Button::primary(format!("{key}/view"), words::VIEW)
        .size(ButtonSize::Compact)
        .build(move |w: &mut MainWindow, _: &mut Tx| w.report(AboutAction::ShowNotice(id.clone())))
        .label(words::view_named(&notice.title));
    Row::new(key, notice.title.as_str())
        .detail(notice.detail.as_str())
        .accessory(view)
        .build()
}
