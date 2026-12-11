//! Key caps and the shortcut recorder's row (ui.md, 1.4 and 4.3). The recorder never reads keys (ruling U14): it
//! shows what its value says, and reports a press of its well or of its clear button. Shortcuts and setup draw
//! their recorders with this one row.

use rune::{Color, El, Tx, el, row, text};
use sorello_design::palette::{self, PILL};

use crate::components::{IconButton, indicator, inline_message};
use crate::glyph::Glyph;
use crate::keys::KeyCombo;
use crate::screens::shortcuts::Recorder;
use crate::status::Indicator;
use crate::strings::{components as words, keys as key_words};
use crate::theme::{self, alpha, metrics, text as style};

/// A key cap's size.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CapSize {
    /// 22 high, 12 medium.
    Regular,
    /// 18 high, 10.5 medium: a recorder holding more than four caps.
    Small,
}

impl CapSize {
    fn height(self) -> f32 {
        match self {
            CapSize::Regular => 22.0,
            CapSize::Small => 18.0,
        }
    }

    fn font(self) -> f32 {
        match self {
            CapSize::Regular => 12.0,
            CapSize::Small => 10.5,
        }
    }
}

/// A shortcut as key caps: one per modifier, then one for the key, 3 apart, wrapping when the space given is too
/// narrow. "Not set" in secondary ink when there is none. It reads as one phrase, the shortcut's spoken label
/// ("Left Windows Left Control"). The caps are keyed `key/0`, `key/1`, … in order.
pub fn key_caps(key: impl Into<String>, combo: Option<&KeyCombo>, size: CapSize) -> El {
    let key = key.into();
    let Some(combo) = combo else {
        return text(key_words::NOT_SET)
            .key(key)
            .font(theme::body(size.font(), 500.0))
            .color(theme::secondary());
    };
    let mut caps = row()
        .key(key.clone())
        .gap(3.0)
        .flex_wrap()
        .center_y()
        .role("group")
        .label(combo.spoken_label());
    for (index, cap) in combo.caps().into_iter().enumerate() {
        caps = caps.child(key_cap(cap.side, &cap.label, size).key(format!("{key}/{index}")));
    }
    caps
}

/// One cap: a rounded key, lit from above, sitting on a 1 DIP shadow; the side word small before the name.
fn key_cap(side: Option<&'static str>, label: &str, size: CapSize) -> El {
    let height = size.height();
    let mut words = row().gap(3.0).items_baseline();
    if let Some(side) = side {
        words = words.child(
            text(side)
                .font(theme::body(size.font() - 2.5, 500.0))
                .color(theme::secondary()),
        );
    }
    words = words.child(
        text(label.to_string())
            .font(theme::body(size.font(), 500.0))
            .color(theme::ink()),
    );
    row()
        .h(height)
        .min_w(height)
        .px(6.0)
        .center()
        .radius(5.0)
        .fill(theme::ink_alpha(0.10))
        .border_gradient(0.5, theme::ink_alpha(0.22), theme::ink_alpha(0.06))
        .shadow(1.0, 0.0, Color::BLACK.alpha(0.6))
        .a11y_hidden()
        .child(words)
}

/// What a recorder row's clear button does and is called. The names come from the caller's strings.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum RecorderClear {
    /// `Close`: unsets an action that may have no keys. Shown while the recorder has keys, and, disabled, while it
    /// listens.
    Clear {
        /// Its accessible name: "Clear Tap to Toggle shortcut".
        name: String,
    },
    /// `Undo`: puts Hold to Talk back on its default keys. Shown while `visible` (the caller says: not while it
    /// has its default keys), and disabled while the recorder listens.
    Undo {
        /// Its accessible name: "Use Left Win+Left Ctrl for Hold to Talk".
        name: String,
        /// Whether it is shown.
        visible: bool,
    },
}

/// The diameter of a recorder's clear button.
const CLEAR: f32 = 22.0;

/// A shortcut's row: the title, then a well holding the shortcut's caps (small caps past four), then the clear
/// button; with more than five caps the well takes the row's full width under the title and its caps wrap. While
/// the recorder listens, the well's edge is glacier and it says "Press keys…". A refusal, worded by the caller,
/// shows as an inline message under the row.
///
/// Keys: the row is `key`; its parts are `key/title`, `key/well`, `key/caps`, `key/clear` and `key/refusal`.
/// Clicking the well runs `on_well` (the caller starts listening, or cancels when it listens); the clear button
/// runs `on_clear`. Each press runs its handler once. A listening recorder that leaves the screen is the caller's
/// to cancel.
pub fn recorder_row<S: 'static>(
    key: impl Into<String>,
    title: &str,
    recorder: &Recorder,
    refusal: Option<&str>,
    clear: RecorderClear,
    on_well: impl Fn(&mut S, &mut Tx) + 'static,
    on_clear: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let key = key.into();
    let (keys, listening) = match recorder {
        Recorder::Idle { keys, .. } => (keys.as_ref(), false),
        Recorder::Listening => (None, true),
    };
    let long = keys.is_some_and(|k| k.caps().len() > 5);
    let well = well::<S>(&key, title, keys, listening, long, on_well);
    let clear = clear_button::<S>(&key, clear, keys.is_some(), listening, on_clear);
    let title = text(title.to_string())
        .key(format!("{key}/title"))
        .font(style::ROW_TITLE)
        .color(theme::ink())
        .a11y_hidden();

    let mut column = rune::col()
        .key(key.clone())
        .w_full()
        .min_h(metrics::ROW_MIN_HEIGHT)
        .px(metrics::ROW_SIDE)
        .py(metrics::ROW_VERTICAL)
        .gap(8.0)
        .justify_center();
    column = if long {
        column.child(title).child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(well.grow(1.0).shrink())
                .child(clear),
        )
    } else {
        column.child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(title.grow(1.0).shrink())
                .child(well)
                .child(clear),
        )
    };
    if let Some(message) = refusal {
        column = column.child(inline_message(format!("{key}/refusal"), message));
    }
    column
}

fn well<S: 'static>(
    key: &str,
    title: &str,
    keys: Option<&KeyCombo>,
    listening: bool,
    stretches: bool,
    on_well: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let mut well = row()
        .key(format!("{key}/well"))
        .min_w(148.0)
        .min_h(30.0)
        .px(6.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .fill(theme::pill())
        .role("button")
        .label(words::shortcut(title))
        .focusable(true)
        .focus_ring(2.0, 3.0, theme::ink_alpha(0.85))
        .focus_ring_radius(11.0)
        .on_press(on_well);
    if stretches {
        well = well.py(5.0);
    }
    if listening {
        well.border(1.0, theme::glacier().alpha(0.8))
            .a11y_value(words::RECORDING)
            .description(words::CANCELS_RECORDING)
            .child(indicator(Indicator::Preparing, 7.0))
            .child(
                text(words::PRESS_KEYS)
                    .font(theme::body(12.0, 500.0))
                    .color(theme::ink())
                    .a11y_hidden(),
            )
            .child(el().grow(1.0))
            .child(Glyph::CloseCircle.el(12.0, theme::secondary()))
    } else {
        let size = if keys.is_some_and(|k| k.caps().len() > 4) {
            CapSize::Small
        } else {
            CapSize::Regular
        };
        let caps = key_caps(format!("{key}/caps"), keys, size).a11y_hidden();
        // A stretched well gives its caps the whole width to wrap in; a spacer beside them would take half.
        let (caps, rest) = if stretches {
            (caps.grow(1.0).shrink().min_w(0.0), None)
        } else {
            (caps, Some(el().grow(1.0)))
        };
        well.border(0.5, theme::edge())
            .hover_fill(theme::color(
                palette::INK.blended(alpha::HOVER.into(), PILL),
            ))
            .a11y_value(keys.map_or_else(|| key_words::NOT_SET.to_string(), KeyCombo::spoken_label))
            .description(words::RECORDS)
            .child(caps)
            .children(rest)
    }
}

fn clear_button<S: 'static>(
    key: &str,
    clear: RecorderClear,
    has_keys: bool,
    listening: bool,
    on_clear: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let (glyph, name, shown) = match clear {
        // Listening holds no keys, so Clear shows (disabled) whenever it listens.
        RecorderClear::Clear { name } => (Glyph::Close, name, has_keys || listening),
        RecorderClear::Undo { name, visible } => (Glyph::Undo, name, visible),
    };
    if !shown {
        // Hidden, not disabled: the space stays, so the well does not move when it comes back.
        return el().size(CLEAR, CLEAR);
    }
    IconButton::new(format!("{key}/clear"), glyph, name)
        .diameter(CLEAR)
        .enabled(!listening)
        .build(on_clear)
}
