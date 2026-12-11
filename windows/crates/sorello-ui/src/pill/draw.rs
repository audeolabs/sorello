//! One `PillFrame`, drawn. Everything here is a function of the frame and what each key draws; nothing moves on
//! its own.

use rune::shape::Shape;
use rune::{Color, El, TextStyle, canvas, el, row, text};
use sorello_design::choreography::{ContentFrame, Dots, Outline};
use sorello_design::palette::{self, edge_width};
use sorello_design::pill::Regions;
use sorello_design::{Dot, Point, Rect};

use super::paint::{self, Contour};
use super::{Drawn, Pill, PillKey, Tone, window_rect};
use crate::glyph::Glyph;
use crate::strings;
use crate::theme;

/// The elapsed time: 13 medium, tabular.
pub(crate) const TIME_TEXT: TextStyle = theme::tabular(theme::body(13.0, 500.0));
/// The wait's words: 13 medium, secondary.
pub(crate) const WAIT_TEXT: TextStyle = theme::body(13.0, 500.0);
/// A notice's line: 13 medium.
pub(crate) const NOTICE_TEXT: TextStyle = theme::body(13.0, 500.0);
/// The prompt tag's size, and its gap before the time.
pub(crate) const TAG_SIZE: f64 = 10.0;
pub(crate) const TAG_GAP: f64 = 5.0;
/// A notice's symbol: 14 DIP in an 18 DIP box.
pub(crate) const NOTICE_SYMBOL_BOX: f64 = 18.0;
const NOTICE_SYMBOL: f32 = 14.0;
/// The bud's ×: two round-capped strokes 1.6 wide, arms 3.6 from the centre.
const CROSS_WIDTH: f32 = 1.6;
const CROSS_ARM: f32 = 3.6;
/// Secondary ink in the pill, and with a contrast theme on.
const SECONDARY: f32 = 0.6;
const SECONDARY_CONTRAST: f32 = 0.8;

/// The overlay's tree for the pill's current frame.
pub(crate) fn frame(pill: &Pill) -> El {
    let input = pill.input();
    let origin = window_rect(&input.display);
    let origin = Point::new(origin.x, origin.y);
    let high_contrast = input.appearance.high_contrast;
    let scale = input.display.scale as f32;
    let frame = pill.frame();
    let mut root = el().key("pill").w_full().h_full();
    for (index, outline) in frame.outlines.iter().enumerate() {
        root = root.child(
            outline_el(outline, origin, high_contrast, scale).key(format!("pill/outline-{index}")),
        );
    }
    for content in &frame.contents {
        root = root.child(content_el(pill, content, origin, high_contrast, scale));
    }
    root
}

fn local(point: Point, origin: Point) -> [f32; 2] {
    [(point.x - origin.x) as f32, (point.y - origin.y) as f32]
}

fn rect_at(rect: Rect, origin: Point) -> [f32; 4] {
    let [x, y] = local(Point::new(rect.x, rect.y), origin);
    [x, y, rect.width as f32, rect.height as f32]
}

/// The body, the bud and the neck as one silhouette, painted twice: in the edge colour, then in the pill colour
/// eroded by the edge's width, so exactly that width of edge shows inside the silhouette all the way round, the
/// neck included, as on the Mac (which strokes the outline twice as wide, clipped to it).
fn outline_el(outline: &Outline, origin: Point, high_contrast: bool, scale: f32) -> El {
    let painted = paint::outline(outline, origin, edge_width(high_contrast) as f32, scale);
    let mut shape = Shape::new();
    for contour in painted.edge {
        shape = shape.fill(contour, theme::edge());
    }
    for contour in painted.fill {
        shape = shape.fill(contour, theme::pill());
    }
    if let Some(bud) = outline.bud.filter(|bud| bud.glyph_alpha > 0.0) {
        let [cx, cy] = local(bud.circle.centre, origin);
        let ink = theme::ink().alpha(bud.glyph_alpha.clamp(0.0, 1.0) as f32);
        let arm = CROSS_ARM;
        shape = shape
            .line(
                [cx - arm, cy - arm],
                [cx + arm, cy + arm],
                CROSS_WIDTH,
                rune::shape::LineCap::Round,
                ink,
            )
            .line(
                [cx - arm, cy + arm],
                [cx + arm, cy - arm],
                CROSS_WIDTH,
                rune::shape::LineCap::Round,
                ink,
            );
    }
    canvas(shape)
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .opacity(outline.opacity.clamp(0.0, 1.0) as f32)
}

fn content_el(
    pill: &Pill,
    content: &ContentFrame<PillKey>,
    origin: Point,
    high_contrast: bool,
    scale: f32,
) -> El {
    let key = match content.key {
        PillKey::Listening(n) => format!("pill/listening-{n}"),
        PillKey::Waiting(w) => format!("pill/waiting-{w:?}").to_lowercase(),
        PillKey::Notice(n) => format!("pill/notice-{n}"),
    };
    let secondary = theme::ink_alpha(if high_contrast {
        SECONDARY_CONTRAST
    } else {
        SECONDARY
    });
    let mut group = el()
        .key(key)
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .opacity(content.opacity.clamp(0.0, 1.0) as f32);
    // The dots are painted as circles in one shape, never as element boxes, which Rune moves onto whole pixels:
    // a dot 2.8 DIP across would come out a 3 × 2 oblong at 1x.
    let dots: Vec<(Contour, Color)> = match &content.dots {
        Dots::None => Vec::new(),
        Dots::Wave(wave) => wave
            .dots
            .iter()
            .map(|d| dot_paint(d, theme::ink(), origin, scale))
            .chain(std::iter::once(dot_paint(
                &Dot {
                    brightness: 1.0,
                    ..wave.mark
                },
                theme::aurora(),
                origin,
                scale,
            )))
            .collect(),
        Dots::Shimmer(dots) => {
            let shimmer = theme::color(palette::SHIMMER);
            dots.iter()
                .map(|d| dot_paint(d, shimmer, origin, scale))
                .collect()
        }
    };
    if !dots.is_empty() {
        let shape = dots
            .into_iter()
            .fold(Shape::new(), |shape, (contour, color)| {
                shape.fill(contour, color)
            });
        group = group.child(canvas(shape).absolute(0.0, 0.0).w_full().h_full());
    }
    match (content.regions, pill.drawn(content.key)) {
        (
            Regions::Capsule {
                trailing: Some(box_),
                ..
            },
            Some(Drawn::Listening { prompt, .. }),
        ) => {
            let time = strings::pill::elapsed(pill.elapsed_seconds(content.key));
            let mut words = row().gap(TAG_GAP as f32).center_y();
            if *prompt {
                words = words.child(Glyph::TagFill.el(TAG_SIZE as f32, secondary));
            }
            words = words.child(
                text(time)
                    .key("pill/time")
                    .font(TIME_TEXT)
                    .color(theme::ink()),
            );
            group = group.role("status").label(strings::pill::LISTENING).child(
                placed(box_, origin).child(
                    row()
                        .w_full()
                        .h_full()
                        .center_y()
                        .justify_end()
                        .child(words),
                ),
            );
        }
        (Regions::Capsule { trailing, .. }, Some(Drawn::Waiting { words })) => {
            group = group.role("status").label(if *words {
                strings::pill::PREPARING_MODEL
            } else {
                strings::pill::TRANSCRIBING
            });
            if let (Some(box_), true) = (trailing, *words) {
                group = group.child(
                    placed(box_, origin).child(
                        row().w_full().h_full().center_y().child(
                            text(strings::pill::PREPARING_MODEL)
                                .font(WAIT_TEXT)
                                .color(secondary)
                                .truncate(),
                        ),
                    ),
                );
            }
        }
        (
            Regions::Card { content: box_ },
            Some(Drawn::Notice {
                tone,
                symbol,
                text: words,
                layout,
            }),
        ) => {
            let at = |r: Rect| Rect::new(box_.x + r.x, box_.y + r.y, r.width, r.height);
            let tint = if *tone == Tone::Error {
                theme::ember()
            } else {
                theme::ink()
            };
            group = group
                .role("status")
                .label(words.clone())
                .child(
                    placed(at(layout.symbol), origin)
                        .center()
                        .child(symbol.glyph().el(NOTICE_SYMBOL, tint)),
                )
                .child(
                    placed(at(layout.text), origin).child(
                        row().w_full().h_full().center_y().child(
                            text(words.as_str())
                                .key("pill/notice-text")
                                .font(NOTICE_TEXT)
                                .color(theme::ink())
                                .truncate(),
                        ),
                    ),
                );
        }
        _ => {}
    }
    group
}

fn placed(rect: Rect, origin: Point) -> El {
    let [x, y, w, h] = rect_at(rect, origin);
    el().absolute(x, y).size(w, h)
}

fn dot_paint(dot: &Dot, color: Color, origin: Point, scale: f32) -> (Contour, Color) {
    (
        paint::dot(dot.centre, dot.radius, origin, scale),
        color.alpha(dot.brightness.clamp(0.0, 1.0) as f32),
    )
}
