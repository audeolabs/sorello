//! The pill's geometry (the Mac's ARCHITECTURE.md, section 8, "The pill"; on Windows, the contract's "Where it sits"):
//! from a display and a form to the body's outline and the regions its content goes in, on whole pixels. One pure
//! function, so every display and every form can be held to the invariants the pill must keep.
//!
//! Lengths are DIPs. Each spacing below is rounded to whole physical pixels at the display's scale before use, so at
//! 100 % and 200 % it is exactly the Mac's and elsewhere the nearest whole-pixel length.

use crate::geometry::{Grid, Rect, Size, length};

/// The pill's height in every form but a card.
pub const HEIGHT: f64 = 36.0;
/// How far below the top of the work area every form but the rest hangs.
pub const GAP: f64 = 8.0;
/// The rest's width: small enough to lie inside every form, so the pill only ever grows out of it.
pub const REST_WIDTH: f64 = 40.0;
/// The rest's height.
pub const REST_HEIGHT: f64 = 12.0;
/// Between content and the body's ends.
pub const END_PADDING: f64 = 12.0;
/// Between the wave or the wait's row and what follows it.
pub const SPLIT: f64 = 14.0;
/// The wave's box's width.
pub const WAVE_WIDTH: f64 = 88.0;
/// The wait's row's width alone.
pub const SHIMMER_WIDTH: f64 = 96.0;
/// The wait's row's width before the words of the wait.
pub const SHORT_SHIMMER_WIDTH: f64 = 52.0;
/// The least the wave or the wait's row gives way to before the text is cut: room for a few dots.
pub const LEAST_LEADING: f64 = 32.0;
/// Between the body and the cancel bud at rest, over the neck's reach so it has pinched free.
pub const BUD_GAP: f64 = 12.0;
/// The cancel bud's diameter at rest.
pub const BUD_DIAMETER: f64 = 28.0;
/// The body and the bud never come nearer the work area's sides than this.
pub const MARGIN: f64 = 8.0;
/// A card's corner radius.
pub const CARD_RADIUS: f64 = 20.0;
/// A card's padding at its sides.
pub const CARD_PADDING: f64 = 16.0;
/// A card's padding above and below its content.
pub const CARD_VERTICAL_PADDING: f64 = 14.0;
/// A card's least width.
pub const CARD_MIN_WIDTH: f64 = 240.0;
/// A card's greatest width.
pub const CARD_MAX_WIDTH: f64 = 520.0;
/// Between a notice's symbol and its text.
pub const NOTICE_SYMBOL_GAP: f64 = 8.0;
/// Between a notice's line of text and its first row of actions.
pub const NOTICE_ROW_GAP: f64 = 12.0;
/// Between two actions side by side, and between two rows of actions.
pub const NOTICE_ACTION_GAP: f64 = 8.0;
/// The most actions a notice shows; later ones are dropped.
pub const NOTICE_MAX_ACTIONS: usize = 4;

/// The display the pill is on, as the overlay reports it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Display {
    /// The monitor's work area (the monitor less the taskbar and docked bars), in DIPs, in coordinates where the
    /// monitor's physical pixels fall on multiples of `1 / scale`. The geometry answers in the same coordinates.
    pub work_area: Rect,
    /// Physical pixels per DIP: the monitor's DPI over 96. Not a positive finite number is 1; above 64 is 64.
    pub scale: f64,
}

/// The pill's outline: a rectangle whose top corners are rounded by one radius and its bottom corners by another.
/// A capsule has both half its height; a card has both `CARD_RADIUS`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PillBody {
    /// The outline's bounds.
    pub frame: Rect,
    /// The top corners' radius.
    pub top_radius: f64,
    /// The bottom corners' radius.
    pub bottom_radius: f64,
}

/// A body's corner radii as they can be drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawnRadii {
    /// The top corners'.
    pub top: f64,
    /// The bottom corners'.
    pub bottom: f64,
}

impl PillBody {
    /// The radii as they can be drawn: neither below 0 nor above half the width, and together never more than the
    /// height. Always finite.
    pub fn drawn_radii(&self) -> DrawnRadii {
        let (w, h) = (length(self.frame.width), length(self.frame.height));
        let mut top = length(self.top_radius).min(w / 2.0);
        let mut bottom = length(self.bottom_radius).min(w / 2.0);
        if top + bottom > h {
            let k = h / (top + bottom);
            top *= k;
            bottom *= k;
        }
        DrawnRadii { top, bottom }
    }
}

/// A form of the pill, with the sizes of what it holds as the UI measured them, in DIPs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PillForm {
    /// The wave, then content `trailing` wide (the elapsed time, with the prompt tag before it). `cancel`: toggle
    /// mode, with the cancel bud beside the pill.
    Listening {
        /// The width of what follows the wave.
        trailing: f64,
        /// Whether the cancel bud rests beside the pill.
        cancel: bool,
    },
    /// The wait's row, then content `trailing` wide (the words "Preparing model"), if any.
    Waiting {
        /// The width of the words after the row, if there are any.
        trailing: Option<f64>,
    },
    /// A card holding content of this size (`NoticeLayout::size`).
    Notice(Size),
}

/// Where the parts of one form go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Regions {
    /// A listening or waiting capsule.
    Capsule {
        /// The wave's or the wait's row's box.
        row: Rect,
        /// The elapsed time's or the wait's words' box; none for content of no width.
        trailing: Option<Rect>,
        /// The cancel bud's resting circle's bounds, a square beside the body; only in toggle mode.
        cancel: Option<Rect>,
    },
    /// A notice's card.
    Card {
        /// Where the notice's content goes, its own size or narrower.
        content: Rect,
    },
}

/// Where everything goes for one form on one display. Every rectangle has its edges on whole physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PillLayout {
    /// The body's outline.
    pub(crate) body: PillBody,
    /// The regions its content goes in.
    pub(crate) regions: Regions,
}

/// The rest on `display`: a small capsule touching the top of the work area, centred, where the pill drops from and
/// goes back up to. It lies inside every form's horizontal span.
pub(crate) fn rest(display: &Display) -> PillBody {
    Line::new(display).rest()
}

/// Where the pill's parts go for `form` on `display`.
pub(crate) fn layout(form: PillForm, display: &Display) -> PillLayout {
    let line = Line::new(display);
    match form {
        PillForm::Listening { trailing, cancel } => line.capsule(WAVE_WIDTH, trailing, cancel),
        PillForm::Waiting { trailing: None } => line.capsule(SHIMMER_WIDTH, 0.0, false),
        PillForm::Waiting {
            trailing: Some(trailing),
        } => line.capsule(SHORT_SHIMMER_WIDTH, trailing, false),
        PillForm::Notice(size) => line.card(size),
    }
}

/// The widest a notice's content may be on `display`; the caller truncates the notice's text to fit.
pub fn maximum_card_content(display: &Display) -> f64 {
    Line::new(display).maximum_card_content()
}

/// Where every form hangs on a display, on its pixel grid.
struct Line {
    grid: Grid,
    area: Rect,
    /// The top of the work area, on the grid: nothing is drawn above it.
    foot: f64,
    /// The middle every form is centred on.
    middle: f64,
}

impl Line {
    fn new(display: &Display) -> Self {
        let grid = Grid::new(display.scale);
        let area = display.work_area.sane();
        Self {
            grid,
            area,
            foot: grid.up(area.y),
            middle: area.mid_x(),
        }
    }

    /// `length` on whole pixels.
    fn snap(&self, length: f64) -> f64 {
        self.grid.round(length)
    }

    /// The top of every form but the rest.
    fn top(&self) -> f64 {
        self.foot + self.snap(GAP)
    }

    /// The left edge of a body `width` wide centred on the middle, held the margin from the work area's left side and
    /// `right` more than the margin from its right side.
    fn min_x(&self, width: f64, right: f64) -> f64 {
        let margin = self.snap(MARGIN);
        let centred = self.grid.round(self.middle - width / 2.0);
        let highest = self.grid.down(self.area.max_x() - margin - right - width);
        centred.min(highest).max(self.grid.up(self.area.x + margin))
    }

    fn maximum_card_content(&self) -> f64 {
        let widest = CARD_MAX_WIDTH.min(self.area.width - 2.0 * self.snap(MARGIN));
        (widest - 2.0 * self.snap(CARD_PADDING)).max(0.0)
    }

    fn rest(&self) -> PillBody {
        let room = self.grid.down(self.area.width - 2.0 * self.snap(MARGIN));
        let width = self.snap(REST_WIDTH).min(room).max(0.0);
        let height = self.snap(REST_HEIGHT);
        PillBody {
            frame: Rect::new(self.min_x(width, 0.0), self.foot, width, height),
            top_radius: height / 2.0,
            bottom_radius: height / 2.0,
        }
    }

    /// The row, a split, then the trailing content, between the end paddings, centred; the cancel bud beside the
    /// trailing end.
    fn capsule(&self, leading: f64, trailing: f64, cancel: bool) -> PillLayout {
        let grid = self.grid;
        let (height, end, top) = (self.snap(HEIGHT), self.snap(END_PADDING), self.top());
        let (bud_gap, bud_diameter) = (self.snap(BUD_GAP), self.snap(BUD_DIAMETER));
        let bud_room = if cancel { bud_gap + bud_diameter } else { 0.0 };
        let trailing = length(trailing);
        let split = if trailing > 0.0 {
            self.snap(SPLIT)
        } else {
            0.0
        };
        // Room for both on either side of the middle, the bud's included, so the body stays centred.
        let room = (self.area.width - 2.0 * self.snap(MARGIN) - 2.0 * end - split - 2.0 * bud_room)
            .max(0.0);
        let mut leading_width = grid.up(leading);
        let mut trailing_width = grid.up(trailing);
        if leading_width + trailing_width > room {
            // The row gives way first, down to room for a few dots; then the text is cut.
            let least = leading_width.min(self.snap(LEAST_LEADING)).min(room);
            leading_width = grid.down((room - trailing_width).max(least));
            trailing_width = grid.down(trailing_width.min(room - leading_width).max(0.0));
        }
        let width = 2.0 * end + leading_width + split + trailing_width;
        let frame = Rect::new(self.min_x(width, bud_room), top, width, height);
        let row = Rect::new(frame.x + end, top, leading_width, height);
        let trailing = (trailing_width > 0.0)
            .then(|| Rect::new(row.max_x() + split, top, trailing_width, height));
        let cancel = cancel.then(|| {
            let y = grid.round(frame.mid_y() - bud_diameter / 2.0);
            Rect::new(frame.max_x() + bud_gap, y, bud_diameter, bud_diameter)
        });
        PillLayout {
            body: PillBody {
                frame,
                top_radius: height / 2.0,
                bottom_radius: height / 2.0,
            },
            regions: Regions::Capsule {
                row,
                trailing,
                cancel,
            },
        }
    }

    /// A rounded card hung from the same line as the capsule, as wide as its content and its padding (at least the
    /// least width), centred.
    fn card(&self, size: Size) -> PillLayout {
        let grid = self.grid;
        let (padding, vertical) = (self.snap(CARD_PADDING), self.snap(CARD_VERTICAL_PADDING));
        let content_width = grid.up(length(size.width).min(self.maximum_card_content()));
        let content_height = grid.up(length(size.height));
        let widest = CARD_MAX_WIDTH
            .min(self.area.width - 2.0 * self.snap(MARGIN))
            .max(0.0);
        let width = grid.down(
            (content_width + 2.0 * padding)
                .max(CARD_MIN_WIDTH)
                .min(widest),
        );
        let frame = Rect::new(
            self.min_x(width, 0.0),
            self.top(),
            width,
            2.0 * vertical + content_height,
        );
        let content = Rect::new(
            grid.round(frame.mid_x() - content_width / 2.0),
            frame.y + vertical,
            content_width,
            content_height,
        );
        PillLayout {
            body: PillBody {
                frame,
                top_radius: CARD_RADIUS,
                bottom_radius: CARD_RADIUS,
            },
            regions: Regions::Card { content },
        }
    }
}

/// Where a notice's parts go inside its card's content box (the Mac's ARCHITECTURE.md, section 8, "Notice"): the symbol
/// and one line of text on the first row, then up to four capsule actions. Rectangles are from the content's top left,
/// on whole pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct NoticeLayout {
    /// The content's size: what `PillForm::Notice` takes.
    pub size: Size,
    /// The symbol's box.
    pub symbol: Rect,
    /// The text's box: narrower than its measured width when it must be cut.
    pub text: Rect,
    /// The actions' boxes, in the order given, row by row; at most `NOTICE_MAX_ACTIONS`.
    pub actions: Vec<Rect>,
}

impl NoticeLayout {
    /// Lays out a symbol, a line of text and the actions, as the UI measured them, in at most `max_width` at `scale`
    /// (see `Display::scale`). The text gives way first. Actions share one row while they fit; otherwise they take
    /// the fewest rows that hold them, the most even split, earlier rows the fuller, then the narrowest; an action
    /// is narrowed only if it alone is wider than `max_width`. A size that is not finite is 0.
    pub fn new(symbol: Size, text: Size, actions: &[Size], max_width: f64, scale: f64) -> Self {
        let grid = Grid::new(scale);
        let clean =
            |size: Size| Size::new(grid.up(length(size.width)), grid.up(length(size.height)));
        let max_width = grid.down(length(max_width));
        let (symbol, text) = (clean(symbol), clean(text));
        let symbol_gap = if symbol.width > 0.0 {
            grid.round(NOTICE_SYMBOL_GAP)
        } else {
            0.0
        };
        let (row_gap, action_gap) = (grid.round(NOTICE_ROW_GAP), grid.round(NOTICE_ACTION_GAP));
        let text_width = text
            .width
            .min(max_width - symbol.width - symbol_gap)
            .max(0.0);
        let first_width = symbol.width + symbol_gap + text_width;
        let first_height = symbol.height.max(text.height);

        let shown: Vec<Size> = actions
            .iter()
            .take(NOTICE_MAX_ACTIONS)
            .map(|&a| clean(a))
            .collect();
        let action_height = shown.iter().map(|a| a.height).fold(0.0, f64::max);
        let widths: Vec<f64> = shown.iter().map(|a| a.width.min(max_width)).collect();
        let rows = rows(&widths, max_width, action_gap);
        let row_widths: Vec<f64> = rows.iter().map(|row| row_width(row, action_gap)).collect();
        let width = row_widths.iter().copied().fold(first_width, f64::max);
        let count = rows.len() as f64;
        let rows_height = if rows.is_empty() {
            0.0
        } else {
            row_gap + count * action_height + (count - 1.0) * action_gap
        };

        let x = grid.round((width - first_width) / 2.0);
        let mut boxes = vec![];
        let mut y = first_height + row_gap;
        for (row, row_width) in rows.iter().zip(&row_widths) {
            let mut x = grid.round((width - row_width) / 2.0);
            for &w in row {
                boxes.push(Rect::new(x, y, w, action_height));
                x += w + action_gap;
            }
            y += action_height + action_gap;
        }
        Self {
            size: Size::new(width, first_height + rows_height),
            symbol: Rect::new(
                x,
                grid.round((first_height - symbol.height) / 2.0),
                symbol.width,
                symbol.height,
            ),
            text: Rect::new(
                x + symbol.width + symbol_gap,
                grid.round((first_height - text.height) / 2.0),
                text_width,
                text.height,
            ),
            actions: boxes,
        }
    }
}

/// A row's width: its actions and the gaps between them.
fn row_width(row: &[f64], gap: f64) -> f64 {
    row.iter().sum::<f64>() + row.len().saturating_sub(1) as f64 * gap
}

/// The actions' widths in rows, in order: the fewest rows that each fit `max_width` (every action is at most that
/// wide, so one a row always fits). Of the ways to fill that many rows, the one whose rows hold most nearly the
/// same number of actions, the earlier rows the fuller, then the one whose widest row is narrowest.
fn rows(widths: &[f64], max_width: f64, gap: f64) -> Vec<Vec<f64>> {
    for count in 1..=widths.len() {
        let fitting = partitions(widths, count)
            .into_iter()
            .filter(|rows| rows.iter().all(|row| row_width(row, gap) <= max_width));
        let best = fitting.min_by(|a, b| {
            let sizes = |rows: &[Vec<f64>]| rows.iter().map(Vec::len).collect::<Vec<_>>();
            let spread = |sizes: &[usize]| {
                sizes.iter().max().unwrap_or(&0) - sizes.iter().min().unwrap_or(&0)
            };
            let widest = |rows: &[Vec<f64>]| {
                rows.iter()
                    .map(|row| row_width(row, gap))
                    .fold(0.0, f64::max)
            };
            let (sa, sb) = (sizes(a), sizes(b));
            spread(&sa)
                .cmp(&spread(&sb))
                // Earlier rows the fuller: larger sizes first.
                .then_with(|| sb.cmp(&sa))
                .then_with(|| widest(a).total_cmp(&widest(b)))
        });
        if let Some(best) = best {
            return best;
        }
    }
    widths.iter().map(|&w| vec![w]).collect()
}

/// Every way to cut `widths`, in order, into `count` non-empty rows.
fn partitions(widths: &[f64], count: usize) -> Vec<Vec<Vec<f64>>> {
    if count <= 1 {
        return if widths.is_empty() {
            vec![]
        } else {
            vec![vec![widths.to_vec()]]
        };
    }
    if widths.len() < count {
        return vec![];
    }
    (1..=widths.len() - count + 1)
        .flat_map(|cut| {
            partitions(&widths[cut..], count - 1)
                .into_iter()
                .map(move |rest| {
                    let mut rows = vec![widths[..cut].to_vec()];
                    rows.extend(rest);
                    rows
                })
        })
        .collect()
}

#[cfg(test)]
mod tests;
