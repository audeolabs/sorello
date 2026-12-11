//! The preset picker (ui.md, 1.4): a row of segments on an island capsule, the chosen one on a white 16% capsule
//! that slides to a new choice.

use rune::{El, Spring, Tx, el, row, text};

use crate::components::island;
use crate::theme::{self, alpha};

/// The body spring the chosen capsule slides on: response 0.26 s, damping 0.88 (bounce 1 − 0.88).
const SLIDE: Spring = Spring::new(0.26, 0.12);
/// A segment's least height and width.
const SEGMENT: (f32, f32) = (22.0, 38.0);

/// A preset picker keyed `key`: one segment per `(shown, spoken)` label, `chosen` on the sliding capsule. Each
/// segment is a radio button named by its spoken label ("Strength 1.41"), keyed `key/<index>`; pressing one runs
/// `on_choose` with its index, once per press, the chosen one included. Disabled, it is at 45% and reports
/// nothing. It shows `chosen` until the caller gives another.
pub fn preset_picker<S: 'static>(
    key: impl Into<String>,
    labels: &[(&str, &str)],
    chosen: usize,
    enabled: bool,
    on_choose: impl Fn(&mut S, usize, &mut Tx) + 'static,
) -> El {
    let key = key.into();
    let on_choose = std::rc::Rc::new(on_choose);
    let mut track = row()
        .key(key.clone())
        .padding(2.0)
        .gap(2.0)
        .center_y()
        .radius((SEGMENT.0 + 4.0) / 2.0)
        .role("radiogroup");
    for (index, (shown, spoken)) in labels.iter().enumerate() {
        let is_chosen = index == chosen;
        let mut segment = row()
            .key(format!("{key}/{index}"))
            .h(SEGMENT.0)
            .min_w(SEGMENT.1)
            .px(9.0)
            .center()
            .radius(SEGMENT.0 / 2.0)
            .hover_group()
            .role("radio")
            .label(spoken.to_string())
            .checked(is_chosen)
            .focusable(enabled)
            .disabled(!enabled)
            .focus_ring(2.0, 3.0, theme::ink_alpha(0.85))
            .focus_ring_radius(SEGMENT.0 / 2.0 + 3.0);
        if is_chosen {
            // The capsule is one element that moves from segment to segment: Rune flies it from where it was.
            segment = segment.child(
                el().key(format!("{key}/chosen"))
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(SEGMENT.0 / 2.0)
                    .fill(theme::ink_alpha(0.16))
                    .matched(format!("{key}/chosen"))
                    .matched_motion(SLIDE),
            );
        }
        segment = segment.child(
            text(shown.to_string())
                .key(format!("{key}/{index}/label"))
                .font(theme::tabular(theme::body(
                    11.5,
                    if is_chosen { 600.0 } else { 500.0 },
                )))
                .color(if is_chosen {
                    theme::ink()
                } else {
                    theme::secondary()
                })
                // Ink under the pointer.
                .group_color(theme::ink())
                .a11y_hidden(),
        );
        if enabled {
            let on_choose = on_choose.clone();
            segment = segment.on_press(move |s: &mut S, tx: &mut Tx| on_choose(s, index, tx));
        }
        track = track.child(segment);
    }
    let track = island(track);
    if enabled {
        track
    } else {
        track.opacity(alpha::DISABLED)
    }
}
