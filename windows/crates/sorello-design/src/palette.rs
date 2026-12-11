//! Sorello's colours (the Mac's ARCHITECTURE.md, section 8). The app is always dark and its controls are monochrome;
//! the accents mark only small things that show a state.

/// A colour as sRGB components from 0 to 1, so contrast can be computed and tested without a UI framework.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb {
    /// Red, 0 to 1.
    pub red: f64,
    /// Green, 0 to 1.
    pub green: f64,
    /// Blue, 0 to 1.
    pub blue: f64,
}

impl Rgb {
    /// The colour written `0x6DFFA8`: red, green and blue bytes from the high one down. Bits above the low 24 are
    /// ignored.
    pub const fn hex(hex: u32) -> Self {
        Self {
            red: ((hex >> 16) & 0xFF) as f64 / 255.0,
            green: ((hex >> 8) & 0xFF) as f64 / 255.0,
            blue: (hex & 0xFF) as f64 / 255.0,
        }
    }

    /// WCAG relative luminance, 0 for black to 1 for white.
    pub fn luminance(self) -> f64 {
        fn linear(c: f64) -> f64 {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(self.red) + 0.7152 * linear(self.green) + 0.0722 * linear(self.blue)
    }

    /// WCAG contrast ratio between this colour and `other`, 1 to 21; the same either way round.
    pub fn contrast(self, other: Rgb) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// This colour at opacity `alpha` composited over `backdrop`, as the screen shows it.
    pub const fn blended(self, alpha: f64, backdrop: Rgb) -> Rgb {
        Rgb {
            red: self.red * alpha + backdrop.red * (1.0 - alpha),
            green: self.green * alpha + backdrop.green * (1.0 - alpha),
            blue: self.blue * alpha + backdrop.blue * (1.0 - alpha),
        }
    }
}

/// The mark's dot: ready, live, done.
pub const AURORA: Rgb = Rgb::hex(0x6D_FF_A8);
/// The wait's shimmer, and preparing.
pub const GLACIER: Rgb = Rgb::hex(0x67_E8_F9);
/// An error's symbol. Never a dot.
pub const EMBER: Rgb = Rgb::hex(0xF5_C6_6B);
/// Destructive actions only.
pub const CORAL: Rgb = Rgb::hex(0xFF_7D_5E);
/// Window background.
pub const SCREEN: Rgb = Rgb::hex(0x05_08_0A);
/// Rows and cards on the screen.
pub const CARD: Rgb = Rgb::hex(0x0F_1A_1C);
/// The pill and primary buttons.
pub const PILL: Rgb = Rgb::hex(0x09_09_0A);
/// The hairline that sets the pill off from a dark backdrop.
pub const EDGE: Rgb = Rgb::hex(0x6E_6E_70);
/// Text, controls and the wave's dots.
pub const INK: Rgb = Rgb::hex(0xFF_FF_FF);
/// A switch that is on: aurora a shade deeper, so the white knob stays crisp.
pub const TOGGLE: Rgb = Rgb::hex(0x3F_D1_7A);

/// Secondary text is `INK` at this opacity.
pub const SECONDARY_INK_ALPHA: f64 = 0.6;
/// A state's dot without an accent (not prepared yet, cancelled) is `INK` at this opacity.
pub const NEUTRAL_DOT_ALPHA: f64 = 0.4;
/// The shimmer's cool white: glacier at 0.55 over white.
pub const SHIMMER: Rgb = GLACIER.blended(0.55, INK);

/// The pill's edge width in DIPs: a hairline, a full DIP with high contrast on.
pub const fn edge_width(high_contrast: bool) -> f64 {
    if high_contrast { 1.0 } else { 0.5 }
}
