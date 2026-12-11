//! The look as Rune values: colours from `sorello-design`'s palette, the type styles, the fonts and the shared
//! lengths. Every view takes its colours and sizes from here, never from a literal of its own, so eight screens
//! built apart look like one app.

use rune::Color;
use rune::tok::{Family, TextStyle};
use sorello_design::palette::{self, Rgb};

/// Urbanist Medium, the display face (ruling U9), from the repository's `Resources/Fonts`.
pub static URBANIST_MEDIUM: &[u8] =
    include_bytes!("../../../../Resources/Fonts/Urbanist-Medium.ttf");

/// The display face's family name as the font file gives it.
pub const DISPLAY_FAMILY: &str = "Urbanist";

/// Adds the display face to Rune's process-wide fonts. Body text is Inter, which Rune embeds (ruling U9). Call it
/// once before the first frame, in the app and in the snapshots; calling it again changes nothing.
pub fn register_fonts() {
    let _ = rune::text::add_static_font(URBANIST_MEDIUM);
}

/// A palette colour as Rune draws it: Rune's `Color` is linear sRGB, the palette's components are sRGB.
pub fn color(rgb: Rgb) -> Color {
    Color {
        r: decode(rgb.red),
        g: decode(rgb.green),
        b: decode(rgb.blue),
        a: 1.0,
    }
}

/// A palette colour at an opacity.
pub fn color_alpha(rgb: Rgb, alpha: f32) -> Color {
    color(rgb).alpha(alpha)
}

fn decode(component: f64) -> f32 {
    let c = component.clamp(0.0, 1.0);
    let linear = if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    };
    linear as f32
}

/// The window background.
pub fn screen() -> Color {
    color(palette::SCREEN)
}
/// Rows and cards.
pub fn card() -> Color {
    color(palette::CARD)
}
/// The pill, primary buttons, fields, wells.
pub fn pill() -> Color {
    color(palette::PILL)
}
/// The hairline round the pill and island surfaces.
pub fn edge() -> Color {
    color(palette::EDGE)
}
/// Text and controls.
pub fn ink() -> Color {
    color(palette::INK)
}
/// Secondary text: ink at 0.6.
pub fn secondary() -> Color {
    color_alpha(palette::INK, palette::SECONDARY_INK_ALPHA as f32)
}
/// Ink at an opacity (hover 0.05, selection 0.11, control fill and separators 0.08, ...).
pub fn ink_alpha(alpha: f32) -> Color {
    color_alpha(palette::INK, alpha)
}
/// Ready, live, done.
pub fn aurora() -> Color {
    color(palette::AURORA)
}
/// Preparing, progress, a recorder listening.
pub fn glacier() -> Color {
    color(palette::GLACIER)
}
/// A problem's symbol and a field with a problem.
pub fn ember() -> Color {
    color(palette::EMBER)
}
/// Destructive actions only.
pub fn coral() -> Color {
    color(palette::CORAL)
}
/// A switch that is on.
pub fn toggle() -> Color {
    color(palette::TOGGLE)
}

/// Shared alphas of ink over a surface.
pub mod alpha {
    /// Under the pointer.
    pub const HOVER: f32 = 0.05;
    /// A selected sidebar item.
    pub const SELECTION: f32 = 0.11;
    /// Hairlines between rows, the sidebar's rule.
    pub const SEPARATOR: f32 = 0.08;
    /// A neutral state's dot.
    pub const NEUTRAL_DOT: f32 = 0.4;
    /// A pressed control's content.
    pub const PRESSED: f32 = 0.6;
    /// A disabled button.
    pub const DISABLED: f32 = 0.45;
    /// A disabled switch or icon button.
    pub const DISABLED_CONTROL: f32 = 0.4;
    /// The track of a bar.
    pub const TRACK: f32 = 0.12;
}

/// Body text in Inter at `size` and `weight`.
pub const fn body(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight)
}

/// Display text in Urbanist Medium, tracked in by 0.015 em, as every display string is.
pub const fn display(size: f32) -> TextStyle {
    let mut style = TextStyle::new(size, 500.0).family(Family::Named(DISPLAY_FAMILY));
    style.tracking = -0.015 * size;
    style
}

/// A style with tabular digits, for numbers that change in place (times, sizes, counts).
pub const fn tabular(style: TextStyle) -> TextStyle {
    let mut style = style;
    style.features = "'tnum' 1";
    style
}

/// The named styles the specification uses (ui.md, 1.2).
pub mod text {
    use super::{TextStyle, body, display};

    /// A screen's title: display 30.
    pub const SCREEN_TITLE: TextStyle = display(30.0);
    /// A card group's title: 12 semibold, secondary.
    pub const GROUP_TITLE: TextStyle = body(12.0, 600.0);
    /// A row's title: 13 regular.
    pub const ROW_TITLE: TextStyle = body(13.0, 400.0);
    /// A row's detail line and a group's footnote: 11.5 regular, secondary.
    pub const DETAIL: TextStyle = body(11.5, 400.0);
    /// A status label's words: 12 medium.
    pub const STATUS: TextStyle = body(12.0, 500.0);
    /// The sidebar's state line: 11.5 medium.
    pub const SIDEBAR_STATUS: TextStyle = body(11.5, 500.0);
    /// A sidebar item: 13 regular (semibold when selected).
    pub const SIDEBAR_ITEM: TextStyle = body(13.0, 400.0);
    /// A pop-up face's value: 12.5 medium.
    pub const MENU_VALUE: TextStyle = body(12.5, 500.0);
    /// A pop-up face's caption: 11 medium, secondary.
    pub const MENU_CAPTION: TextStyle = body(11.0, 500.0);
    /// An inline message: 11.5 regular, ink.
    pub const MESSAGE: TextStyle = body(11.5, 400.0);
}

/// Lengths shared by every screen, in DIPs (ui.md, 1.4 and 4.1).
pub mod metrics {
    /// The main window's size when it opens.
    pub const WINDOW: (f32, f32) = (880.0, 640.0);
    /// The smallest the main window can be made.
    pub const WINDOW_MIN: (f32, f32) = (780.0, 520.0);
    /// The sidebar's width.
    pub const SIDEBAR_WIDTH: f32 = 196.0;
    /// A page's column, at most this wide.
    pub const PAGE_MAX_WIDTH: f32 = 620.0;
    /// A page's padding: top (under the system title bar), sides and bottom.
    pub const PAGE_TOP: f32 = 24.0;
    /// See [`PAGE_TOP`].
    pub const PAGE_SIDE: f32 = 28.0;
    /// Space between card groups.
    pub const GROUP_GAP: f32 = 22.0;
    /// A card's corner radius.
    pub const CARD_RADIUS: f32 = 12.0;
    /// A row's side padding, and where its hairline starts without a glyph.
    pub const ROW_SIDE: f32 = 14.0;
    /// A row's padding above and below.
    pub const ROW_VERTICAL: f32 = 10.0;
    /// A row's least height.
    pub const ROW_MIN_HEIGHT: f32 = 44.0;
    /// The column a row's glyph is centred in.
    pub const ROW_GLYPH_COLUMN: f32 = 20.0;
    /// Between a row's glyph column and its words.
    pub const ROW_GLYPH_GAP: f32 = 12.0;
    /// A row's glyph size.
    pub const ROW_GLYPH: f32 = 14.0;
}
