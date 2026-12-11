//! A screen's page, its card groups and the rows in a card (ui.md, 1.4).

use rune::{El, col, el, row, text};

use crate::glyph::Glyph;
use crate::theme::{self, alpha, metrics, text as style};

/// A screen's page: a vertical scroll view holding a column at most 620 wide, the title row first, then `groups`
/// 22 apart. `key` names the page (`"general"`), and every element a screen draws is keyed under it
/// (`"general/model"`), so tests find them and Narrator reads stable automation ids.
pub fn page(
    key: &str,
    title: &str,
    trailing: Option<El>,
    groups: impl IntoIterator<Item = El>,
) -> El {
    let mut title_row = row()
        .key(format!("{key}/title-row"))
        .w_full()
        .items_end()
        .child(
            text(title)
                .key(format!("{key}/title"))
                .font(style::SCREEN_TITLE)
                .color(theme::ink())
                .role("heading"),
        );
    if let Some(trailing) = trailing {
        title_row = title_row.child(el().grow(1.0)).child(trailing);
    }
    let column = col()
        .key(format!("{key}/column"))
        .w_full()
        .max_w(metrics::PAGE_MAX_WIDTH)
        .pt(metrics::PAGE_TOP)
        .px(metrics::PAGE_SIDE)
        .pb(metrics::PAGE_SIDE)
        .gap(metrics::GROUP_GAP)
        .child(title_row.mb(2.0))
        .children(groups);
    col()
        .key(format!("{key}/page"))
        .w_full()
        .h_full()
        .min_h(0.0)
        .scroll(rune::ScrollSpec::default())
        .child(column)
}

/// A card group: an optional title, the card, and an optional footnote.
pub struct Group {
    key: String,
    title: Option<String>,
    trailing: Option<El>,
    footnote: Option<String>,
}

impl Group {
    /// A group keyed `key` (`"general/model-group"`).
    pub fn new(key: impl Into<String>) -> Self {
        Group {
            key: key.into(),
            title: None,
            trailing: None,
            footnote: None,
        }
    }

    /// Its title, 12 semibold secondary, indented 14.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Something at the title line's trailing end (Rules' Add Macro).
    pub fn trailing(mut self, trailing: El) -> Self {
        self.trailing = Some(trailing);
        self
    }

    /// A footnote under the card, 11.5 secondary.
    pub fn footnote(mut self, footnote: impl Into<String>) -> Self {
        self.footnote = Some(footnote.into());
        self
    }

    /// The group around `card` (a [`card`], an empty state, anything card-shaped).
    pub fn build(self, card: El) -> El {
        let mut group = col().key(self.key).w_full().gap(8.0);
        if self.title.is_some() || self.trailing.is_some() {
            let mut line = row().w_full().px(metrics::ROW_SIDE).center_y();
            if let Some(title) = self.title {
                line = line.child(
                    text(title)
                        .font(style::GROUP_TITLE)
                        .color(theme::secondary())
                        .role("heading"),
                );
            }
            if let Some(trailing) = self.trailing {
                line = line.child(el().grow(1.0)).child(trailing);
            }
            group = group.child(line);
        }
        group = group.child(card);
        if let Some(footnote) = self.footnote {
            group = group.child(
                text(footnote)
                    .font(style::DETAIL)
                    .color(theme::secondary())
                    .px(metrics::ROW_SIDE)
                    .wrap(),
            );
        }
        group
    }
}

/// Where a card's hairlines start: at the rows' words.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Inset {
    /// Rows without glyphs: 14.
    Words,
    /// Rows with glyphs: 14 + 20 + 12 = 46.
    Glyphs,
    /// Any other inset (the Run Log's 54).
    Custom(u16),
}

impl Inset {
    fn width(self) -> f32 {
        match self {
            Inset::Words => metrics::ROW_SIDE,
            Inset::Glyphs => metrics::ROW_SIDE + metrics::ROW_GLYPH_COLUMN + metrics::ROW_GLYPH_GAP,
            Inset::Custom(width) => f32::from(width),
        }
    }
}

/// A card of rows: the card colour, corners of 12, a 1 DIP white 8% hairline between rows starting at `inset`.
pub fn card(key: impl Into<String>, inset: Inset, rows: impl IntoIterator<Item = El>) -> El {
    let mut card = col()
        .key(key.into())
        .w_full()
        .radius(metrics::CARD_RADIUS)
        .fill(theme::card())
        .clip_rounded(metrics::CARD_RADIUS);
    for (index, row) in rows.into_iter().enumerate() {
        if index > 0 {
            card = card.child(row_hairline(inset.width()));
        }
        card = card.child(row);
    }
    card
}

fn row_hairline(inset: f32) -> El {
    row().w_full().h(1.0).child(el().w(inset)).child(
        el().grow(1.0)
            .h(1.0)
            .fill(theme::ink_alpha(alpha::SEPARATOR)),
    )
}

/// A settings row: an optional glyph, a title with an optional detail line under it, and an accessory on the
/// trailing side, centred on the words.
pub struct Row {
    key: String,
    title: String,
    glyph: Option<(Glyph, rune::Color)>,
    detail: Option<String>,
    accessory: Option<El>,
}

impl Row {
    /// A row keyed `key` with `title` (13, ink).
    pub fn new(key: impl Into<String>, title: impl Into<String>) -> Self {
        Row {
            key: key.into(),
            title: title.into(),
            glyph: None,
            detail: None,
            accessory: None,
        }
    }

    /// Its glyph, 14 in secondary ink, centred in a 20 DIP column.
    pub fn glyph(self, glyph: Glyph) -> Self {
        self.glyph_tinted(glyph, theme::secondary())
    }

    /// Its glyph in another ink (About's privacy row draws it in ink).
    pub fn glyph_tinted(mut self, glyph: Glyph, color: rune::Color) -> Self {
        self.glyph = Some((glyph, color));
        self
    }

    /// The line under the title (11.5 secondary, wrapping), only where it says what the title cannot.
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// The detail, if any.
    pub fn detail_opt(mut self, detail: Option<String>) -> Self {
        self.detail = detail;
        self
    }

    /// What sits at the trailing side: a switch, a status label, buttons, a pop-up face.
    pub fn accessory(mut self, accessory: El) -> Self {
        self.accessory = Some(accessory);
        self
    }

    /// The row.
    pub fn build(self) -> El {
        let mut row_el = row()
            .key(self.key.clone())
            .w_full()
            .min_h(metrics::ROW_MIN_HEIGHT)
            .px(metrics::ROW_SIDE)
            .py(metrics::ROW_VERTICAL)
            .center_y();
        if let Some((glyph, color)) = self.glyph {
            row_el = row_el.child(
                row()
                    .w(metrics::ROW_GLYPH_COLUMN)
                    .center()
                    .child(glyph.el(metrics::ROW_GLYPH, color))
                    .mr(metrics::ROW_GLYPH_GAP),
            );
        }
        let mut words = col().grow(1.0).shrink().gap(2.0).child(
            text(self.title)
                .key(format!("{}/title", self.key))
                .font(style::ROW_TITLE)
                .color(theme::ink()),
        );
        if let Some(detail) = self.detail {
            words = words.child(
                text(detail)
                    .key(format!("{}/detail", self.key))
                    .font(style::DETAIL)
                    .color(theme::secondary())
                    .wrap(),
            );
        }
        row_el = row_el.child(words);
        if let Some(accessory) = self.accessory {
            row_el = row_el.child(el().w(12.0)).child(accessory);
        }
        row_el
    }
}
