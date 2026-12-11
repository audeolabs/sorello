//! The Sorello mark (ui.md, 1.4 "The mark" and "Mark emblem"; 3.1 for the tray's pixels). Where every dot goes is
//! `sorello_design::mark::fitted`'s answer; this module only paints it: as Rune elements for About and setup's
//! welcome, and as RGBA pixels for the tray icon, which Windows takes as a bitmap.

use rune::{El, el};
use sorello_design::mark::{self, FittedMark};
use sorello_design::palette;
use sorello_design::{Dot, Rect};

use super::island;
use crate::theme;

/// The emblem's capsule at scale 1: the island's height, the mark's width with 20 DIP each side.
const EMBLEM_CAPSULE: (f32, f32) = (106.0, 40.0);
/// The box the emblem's mark fills, at scale 1.
const EMBLEM_MARK_BOX: (f32, f32) = (66.0, 16.0);
/// The emblem's dot weight: a little heavier than the mark's own at this small size.
const EMBLEM_WEIGHT: f32 = 1.05;
/// How far the aurora dot's glow reaches from its centre, at scale 1.
const EMBLEM_GLOW_RADIUS: f32 = 15.0;
/// The glow's aurora at the dot's centre.
const EMBLEM_GLOW_ALPHA: f32 = 0.38;
/// Stops along the glow's radius. The Mac fades aurora 38% to `.clear` without premultiplying, so its colour dims
/// as its alpha falls and what reaches the screen falls as `(1 - t)²`; Rune interpolates premultiplied, which would
/// fall as `1 - t` and glow brighter, so the stops give Rune the Mac's curve.
const EMBLEM_GLOW_STOPS: usize = 9;

/// The tray's white dots: their brightness raised, as the Mac's menu-bar template raises it (0.35 + 0.65 ×
/// brightness), so the faintest dot still shows at 16 px.
const TRAY_FLOOR: f64 = 0.35;
/// Samples per pixel side when the tray's pixels are measured: 16 × 16 = 256 a pixel, so a dot under a pixel
/// across still gets the share of the pixel it covers.
const SUBSAMPLES: u32 = 16;

/// The mark, keyed `key`, in a box `area_size` (width, height) in DIPs: the four white dots at their brightness as
/// opacity, then the aurora dot, solid, where `mark::fitted(area, weight)` puts them (the mark as large as fits,
/// centred both ways). `weight` enlarges each dot about its centre (1 is the mark's own; `fitted` says what it does
/// with a weight that is not a positive finite number). Decorative: it has no name, takes no focus and holds no
/// text, so a screen reader has nothing to read in it. Its dots are keyed `{key}/dot-0` to `{key}/dot-3`, left to
/// right, and `{key}/aurora`; the keys are automation ids, never names.
pub fn mark(key: impl Into<String>, area_size: (f32, f32), weight: f32) -> El {
    let (width, height) = (area_size.0.max(0.0), area_size.1.max(0.0));
    let fitted = mark::fitted(
        Rect::new(0.0, 0.0, f64::from(width), f64::from(height)),
        f64::from(weight),
    );
    let key = key.into();
    el().size(width, height)
        .children(dots(&key, &fitted))
        .key(key)
}

/// The mark at rest on the island, keyed `key`, `scale` times its natural size (scale 1 on About, 1.4 in setup's
/// welcome): an island capsule 106 × 40 × `scale`; in it the mark fitted into a 66 × 16 × `scale` box at its centre,
/// at weight 1.05; under the dots, the aurora dot's glow, aurora at 38% at the dot's centre fading to clear
/// 15 × `scale` from it. The capsule, glow and dots share the capsule's own space, so the glow is centred on the
/// aurora dot wherever the mark puts it. Decorative, as [`mark`] is; its dots are keyed as [`mark`]'s are, and the
/// glow `{key}/glow`. A `scale` that is not a positive finite number is 1.
pub fn mark_emblem(key: impl Into<String>, scale: f32) -> El {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let (width, height) = (EMBLEM_CAPSULE.0 * scale, EMBLEM_CAPSULE.1 * scale);
    let (box_w, box_h) = (EMBLEM_MARK_BOX.0 * scale, EMBLEM_MARK_BOX.1 * scale);
    let fitted = mark::fitted(
        Rect::new(
            f64::from((width - box_w) / 2.0),
            f64::from((height - box_h) / 2.0),
            f64::from(box_w),
            f64::from(box_h),
        ),
        f64::from(EMBLEM_WEIGHT),
    );
    let glow_radius = EMBLEM_GLOW_RADIUS * scale;
    let (cx, cy) = (fitted.accent.centre.x as f32, fitted.accent.centre.y as f32);
    let key = key.into();
    let glow = el()
        .key(format!("{key}/glow"))
        .absolute(cx - glow_radius, cy - glow_radius)
        .size(2.0 * glow_radius, 2.0 * glow_radius)
        .radius(glow_radius)
        .radial_gradient([0.5, 0.5], glow_radius, glow_stops());
    let dots = dots(&key, &fitted);
    island(
        el().key(key)
            .size(width, height)
            .radius(height / 2.0)
            .clip_rounded(height / 2.0),
    )
    .child(glow)
    .children(dots)
}

/// The glow's stops: aurora at `EMBLEM_GLOW_ALPHA × (1 - t)²` from the centre (`t` = 0) to the rim (`t` = 1).
fn glow_stops() -> [(f32, rune::Color); EMBLEM_GLOW_STOPS] {
    std::array::from_fn(|index| {
        let t = index as f32 / (EMBLEM_GLOW_STOPS - 1) as f32;
        (
            t,
            theme::aurora().alpha(EMBLEM_GLOW_ALPHA * (1.0 - t) * (1.0 - t)),
        )
    })
}

/// The tray icon's picture: `size_px` × `size_px` pixels, straight (not premultiplied) RGBA, rows from the top. The
/// mark is fitted across the square's width at `weight` (ui.md 3.1 asks for 1.5) and centred in its height, every
/// dot in the one `ink` (white on a dark taskbar, black on a light one): the white dots at 0.35 + 0.65 × their
/// brightness, as the Mac's menu-bar template draws them, and the aurora dot solid. A pixel's alpha is the share of
/// it the dots cover, measured on a 16 × 16 grid in the pixel. A `size_px` of 0 gives no bytes.
pub fn mark_pixels(size_px: u32, ink: [u8; 3], weight: f32) -> Vec<u8> {
    let side = size_px as usize;
    let mut coverage = vec![0.0_f64; side * side];
    let fitted = mark::fitted(
        Rect::new(0.0, 0.0, f64::from(size_px), f64::from(size_px)),
        f64::from(weight),
    );
    let painted = fitted
        .row
        .iter()
        .map(|dot| {
            (
                dot,
                TRAY_FLOOR + (1.0 - TRAY_FLOOR) * dot.brightness.clamp(0.0, 1.0),
            )
        })
        .chain([(&fitted.accent, 1.0)]);
    for (dot, opacity) in painted {
        paint_disc(&mut coverage, side, dot, opacity);
    }
    let mut rgba = Vec::with_capacity(side * side * 4);
    for alpha in coverage {
        rgba.extend_from_slice(&ink);
        rgba.push((alpha.clamp(0.0, 1.0) * 255.0).round() as u8);
    }
    rgba
}

/// Lays `dot` over `coverage` at `opacity`, source over: each pixel it touches gains the share of the pixel the
/// disc covers.
fn paint_disc(coverage: &mut [f64], side: usize, dot: &Dot, opacity: f64) {
    let (cx, cy, r) = (dot.centre.x, dot.centre.y, dot.radius);
    if !(cx.is_finite() && cy.is_finite() && r.is_finite()) || r <= 0.0 || side == 0 {
        return;
    }
    let last = (side - 1) as f64;
    let span = |lo: f64, hi: f64| {
        (
            lo.floor().clamp(0.0, last) as usize,
            hi.ceil().clamp(0.0, last) as usize,
        )
    };
    let (x0, x1) = span(cx - r, cx + r);
    let (y0, y1) = span(cy - r, cy + r);
    let step = 1.0 / f64::from(SUBSAMPLES);
    let total = f64::from(SUBSAMPLES * SUBSAMPLES);
    for py in y0..=y1 {
        for px in x0..=x1 {
            let mut inside = 0u32;
            for sy in 0..SUBSAMPLES {
                let y = py as f64 + (f64::from(sy) + 0.5) * step - cy;
                for sx in 0..SUBSAMPLES {
                    let x = px as f64 + (f64::from(sx) + 0.5) * step - cx;
                    if x * x + y * y <= r * r {
                        inside += 1;
                    }
                }
            }
            if inside > 0 {
                let a = opacity * f64::from(inside) / total;
                let pixel = &mut coverage[py * side + px];
                *pixel = a + *pixel * (1.0 - a);
            }
        }
    }
}

/// The fitted mark's dots as absolutely placed circles, keyed under `key` (`dot-0` to `dot-3`, `aurora`) so tests
/// can find where each is drawn: the white row at its brightness, then the aurora dot.
fn dots(key: &str, fitted: &FittedMark) -> Vec<El> {
    let ink = theme::ink();
    fitted
        .row
        .iter()
        .enumerate()
        .map(|(index, dot)| {
            disc(dot, ink.alpha(dot.brightness.clamp(0.0, 1.0) as f32))
                .key(format!("{key}/dot-{index}"))
        })
        .chain([disc(&fitted.accent, theme::color(palette::AURORA)).key(format!("{key}/aurora"))])
        .collect()
}

fn disc(dot: &Dot, color: rune::Color) -> El {
    let r = dot.radius.max(0.0) as f32;
    el().absolute(dot.centre.x as f32 - r, dot.centre.y as f32 - r)
        .size(2.0 * r, 2.0 * r)
        .radius(r)
        .fill(color)
}
