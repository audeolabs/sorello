//! The chip (ui.md, 1.4): a small capsule naming one thing, an app a word is limited to.

use rune::{El, Tx, row, text};

use crate::glyph::Glyph;
use crate::theme;

/// White 8%: the fill of a control that sits on a card (ui.md, 1.1).
const CONTROL_FILL: f32 = 0.08;
/// A chip's height.
const HEIGHT: f32 = 20.0;
/// The remove button's diameter.
const REMOVE: f32 = 14.0;

/// A chip reading `label`: a 20 DIP capsule, white 8% with a white 10% hairline, 11 medium ink on one line,
/// truncated in the middle. It reads as its label.
pub fn chip(key: impl Into<String>, label: &str) -> El {
    surface(key.into(), label).px(8.0)
}

/// A chip with a ✕ at its end, a 14 DIP round button named `remove_name` ("Remove Notes") that runs `on_remove`
/// once per press. The button is keyed `key/remove`.
pub fn removable_chip<S: 'static>(
    key: impl Into<String>,
    label: &str,
    remove_name: &str,
    on_remove: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let key = key.into();
    let remove = row()
        .key(format!("{key}/remove"))
        .size(REMOVE, REMOVE)
        .radius(REMOVE / 2.0)
        .center()
        .hover_fill(theme::ink_alpha(0.14))
        .role("button")
        .label(remove_name.to_string())
        .help(remove_name.to_string())
        .focusable(true)
        .focus_ring(2.0, 3.0, theme::ink_alpha(0.85))
        .focus_ring_radius(REMOVE / 2.0 + 3.0)
        .on_press(on_remove)
        .child(Glyph::Close.el(8.0, theme::ink()));
    surface(key, label).pl(8.0).pr(3.0).gap(3.0).child(remove)
}

fn surface(key: String, label: &str) -> El {
    row()
        .key(key)
        .h(HEIGHT)
        .center_y()
        .radius(HEIGHT / 2.0)
        .fill(theme::ink_alpha(CONTROL_FILL))
        .border(0.5, theme::ink_alpha(0.10))
        .role("group")
        .label(label.to_string())
        .child(
            text(label.to_string())
                .font(theme::body(11.0, 500.0))
                .color(theme::ink())
                .truncate_middle()
                .shrink()
                .min_w(0.0)
                .a11y_hidden(),
        )
}
