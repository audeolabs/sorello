//! What shows a state rather than takes input (ui.md, 1.4): the status indicator and label, the glacier bar, the
//! inline message and the empty state.

use rune::{El, LoopSpec, TextStyle, col, el, row, text};

use crate::glyph::Glyph;
use crate::status::{Indicator, StatusLine};
use crate::theme::{self, alpha, text as style};

/// The breath of the preparing indicator and the glacier bar's sweep, in seconds.
const BREATH: f64 = 1.1;
const SWEEP: f64 = 1.6;

/// A state's indicator, `size` across (8 by default, 7 in small places), in a box 1.8 × its size. Decorative:
/// the words beside it carry the state.
pub fn indicator(indicator: Indicator, size: f32) -> El {
    let box_ = (size * 1.8).round();
    let dot = |color| el().size(size, size).radius(size / 2.0).fill(color);
    let inner =
        match indicator {
            Indicator::Ready => dot(theme::aurora()),
            Indicator::Neutral => dot(theme::ink_alpha(alpha::NEUTRAL_DOT)),
            Indicator::Preparing => {
                // A halo that swells and fades behind a dot that breathes; still when animations are off.
                let halo = el()
                    .size(box_, box_)
                    .absolute(0.0, 0.0)
                    .radius(box_ / 2.0)
                    .fill(theme::glacier().alpha(0.28))
                    .looping(LoopSpec::opacity(BREATH, 0.0, 0.0, 1.0));
                return row().size(box_, box_).center().child(halo).child(
                    dot(theme::glacier()).looping(LoopSpec::opacity(BREATH, 0.0, 0.75, 1.0)),
                );
            }
            Indicator::Problem => Glyph::Warning.el((size * 1.4).round(), theme::ember()),
        };
    row().size(box_, box_).center().child(inner)
}

/// A status label: the indicator, 6 DIP, the words (12 medium ink), at most two lines.
pub fn status_label(key: impl Into<String>, indicator_kind: Indicator, words: &str) -> El {
    status_label_styled(key, indicator_kind, words, style::STATUS, 8.0)
}

/// A status label in the sidebar's smaller style.
pub fn status_label_styled(
    key: impl Into<String>,
    indicator_kind: Indicator,
    words: &str,
    font: TextStyle,
    size: f32,
) -> El {
    row()
        .key(key.into())
        .gap(6.0)
        .items_start()
        .role("status")
        .label(words.to_string())
        .child(indicator(indicator_kind, size))
        .child(
            text(words.to_string())
                .font(font)
                .color(theme::ink())
                .wrap()
                .shrink()
                .a11y_hidden(),
        )
}

/// The state line as a status label.
pub fn status_line(key: impl Into<String>, line: StatusLine) -> El {
    status_label(key, line.indicator, line.text)
}

/// A glacier bar `width` wide: a 3 DIP capsule track; with a fraction, a glacier fill from the left (at least 4
/// DIP); without, a glacier segment a quarter of the width sweeping across every 1.6 s. Decorative.
pub fn glacier_bar(key: impl Into<String>, width: f32, fraction: Option<f64>) -> El {
    let height = 3.0;
    let track = el()
        .key(key.into())
        .size(width, height)
        .radius(height / 2.0)
        .fill(theme::ink_alpha(alpha::TRACK))
        .clip_rounded(height / 2.0);
    let fill = match fraction {
        Some(fraction) => {
            let filled = (width * fraction.clamp(0.0, 1.0) as f32)
                .max(4.0)
                .min(width);
            el().size(filled, height)
                .absolute(0.0, 0.0)
                .radius(height / 2.0)
                .fill(theme::glacier())
        }
        None => {
            let segment = width / 4.0;
            el().size(segment, height)
                .absolute(0.0, 0.0)
                .radius(height / 2.0)
                .fill(theme::glacier())
                .looping(LoopSpec::slide(SWEEP, [-segment, 0.0], [width, 0.0]))
        }
    };
    track.child(fill)
}

/// An inline message: an ember warning, 6 DIP, the words in 11.5 ink, wrapping. A problem never relies on colour
/// alone.
pub fn inline_message(key: impl Into<String>, message: &str) -> El {
    row()
        .key(key.into())
        .gap(6.0)
        .items_start()
        .role("alert")
        .label(message.to_string())
        .child(Glyph::Warning.el(10.0, theme::ember()).mt(2.0))
        .child(
            text(message.to_string())
                .font(style::MESSAGE)
                .color(theme::ink())
                .wrap()
                .shrink()
                .a11y_hidden(),
        )
}

/// An empty list's card: a glyph, a title, a sentence and an optional action, centred.
pub fn empty_state(
    key: impl Into<String>,
    glyph: Glyph,
    title: &str,
    sentence: &str,
    action: Option<El>,
) -> El {
    let mut column = col()
        .key(key.into())
        .w_full()
        .px(24.0)
        .py(36.0)
        .gap(10.0)
        .center()
        .radius(theme::metrics::CARD_RADIUS)
        .fill(theme::card())
        .child(Glyph::el(glyph, 26.0, theme::secondary()).mb(4.0))
        .child(
            text(title.to_string())
                .font(theme::body(15.0, 600.0))
                .color(theme::ink()),
        )
        .child(
            text(sentence.to_string())
                .font(theme::body(12.0, 400.0))
                .color(theme::secondary())
                .wrap()
                .align(rune::Align::Center)
                .max_w(320.0),
        );
    if let Some(action) = action {
        column = column.child(action.mt(6.0));
    }
    column
}
