//! The controls (ui.md, 1.4): the switch, the buttons, the icon button and the pop-up menu's face. Each is drawn
//! from a value and a handler; hover, press and focus are the control's own (Rune's), never in a value.
//!
//! Handlers are closures over the window's state, `Fn(&mut S, &mut Tx)`. A screen's handler does one thing:
//! report its action (`w.report(...)`), or change the window's local state.

use rune::{Color, El, IntoTextStr, Spring, TextStyle, Tx, el, row, text};
use sorello_design::palette::{self, PILL};

use crate::glyph::Glyph;
use crate::theme::{self, alpha, text as style};

/// The knob's spring (response 0.22 s, little bounce).
const KNOB: Spring = Spring::new(0.22, 0.0);

/// The focus ring every control shows while it has keyboard focus: white 85%, 2 wide, 3 outside.
fn focus(e: El, radius: f32) -> El {
    e.focus_ring(2.0, 3.0, theme::ink_alpha(0.85))
        .focus_ring_radius(radius + 3.0)
}

/// A switch, 32 × 19, labelled `label` for screen readers. Space or a click flips it; `on_toggle` runs with the
/// switch as it was (the handler reports the new value, `!on`).
pub fn switch<S: 'static>(
    key: impl Into<String>,
    label: impl Into<String>,
    on: bool,
    enabled: bool,
    on_toggle: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let (width, height, inset) = (32.0, 19.0, 2.0);
    let knob = height - 2.0 * inset;
    let x = if on { width - inset - knob } else { inset };
    let thumb = el()
        .key("knob")
        .size(knob, knob)
        .absolute(x, inset)
        .radius(knob / 2.0)
        .fill(theme::ink())
        .motion(KNOB);
    let mut track = el().size(width, height).radius(height / 2.0).child(thumb);
    track = if on {
        track.fill(theme::toggle())
    } else {
        track
            .fill(theme::ink_alpha(0.14))
            .hover_fill(theme::ink_alpha(0.20))
            .border(0.5, theme::ink_alpha(0.10))
    };
    let mut control = focus(track.key(key.into()), height / 2.0)
        .role("switch")
        .label(label.into())
        .checked(on)
        .focusable(enabled)
        .disabled(!enabled);
    if enabled {
        control = control.on_press(on_toggle);
    } else {
        control = control.opacity(alpha::DISABLED_CONTROL);
    }
    control
}

/// A button's size.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ButtonSize {
    /// 24 high, 12 medium: inside rows.
    Compact,
    /// 30 high, 13 semibold.
    Regular,
    /// 38 high, 14 semibold: setup's main button.
    Large,
}

/// A button's look.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ButtonKind {
    /// An island capsule with ink words.
    Primary,
    /// Words only, secondary, on a faint capsule under the pointer.
    Quiet,
    /// Quiet, in coral: Clear All….
    Destructive,
    /// An island capsule with coral words: the confirmation of something that cannot be undone (the Run Log's
    /// Clear All in its dialog).
    PrimaryDestructive,
}

/// A button with words, and optionally a glyph before them.
pub struct Button {
    key: String,
    label: String,
    kind: ButtonKind,
    size: ButtonSize,
    glyph: Option<Glyph>,
    enabled: bool,
    help: Option<String>,
}

impl Button {
    /// A primary button keyed `key` reading `label`.
    pub fn primary(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self::new(key, label, ButtonKind::Primary)
    }

    /// A quiet button.
    pub fn quiet(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self::new(key, label, ButtonKind::Quiet)
    }

    /// A destructive quiet button.
    pub fn destructive(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self::new(key, label, ButtonKind::Destructive)
    }

    /// A primary button with coral words, confirming something that cannot be undone.
    pub fn primary_destructive(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self::new(key, label, ButtonKind::PrimaryDestructive)
    }

    fn new(key: impl Into<String>, label: impl Into<String>, kind: ButtonKind) -> Self {
        Button {
            key: key.into(),
            label: label.into(),
            kind,
            size: ButtonSize::Regular,
            glyph: None,
            enabled: true,
            help: None,
        }
    }

    /// Its size (regular unless set).
    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// A glyph 6 DIP before the words.
    pub fn glyph(mut self, glyph: Glyph) -> Self {
        self.glyph = Some(glyph);
        self
    }

    /// Whether it can be pressed (45% when not).
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Its accessible description: what pressing it does.
    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    /// The button, running `on_press` when pressed.
    pub fn build<S: 'static>(self, on_press: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        let primary = matches!(
            self.kind,
            ButtonKind::Primary | ButtonKind::PrimaryDestructive
        );
        let (height, font, pad) = match (self.size, primary) {
            (ButtonSize::Compact, true) => (24.0, theme::body(12.0, 500.0), 12.0),
            (ButtonSize::Compact, false) => (24.0, theme::body(12.0, 500.0), 8.0),
            (ButtonSize::Regular, true) => (30.0, theme::body(13.0, 600.0), 16.0),
            (ButtonSize::Regular, false) => (30.0, theme::body(13.0, 500.0), 12.0),
            (ButtonSize::Large, true) => (38.0, theme::body(14.0, 600.0), 24.0),
            (ButtonSize::Large, false) => (38.0, theme::body(14.0, 500.0), 16.0),
        };
        let ink = match self.kind {
            ButtonKind::Primary => theme::ink(),
            ButtonKind::Quiet => theme::secondary(),
            ButtonKind::Destructive | ButtonKind::PrimaryDestructive => theme::coral(),
        };
        // A quiet button's words turn to ink under the pointer (ui.md, 1.4); the others keep their ink.
        let hovered = if self.kind == ButtonKind::Quiet {
            theme::ink()
        } else {
            ink
        };
        let mut words = row().gap(6.0).center_y();
        if let Some(glyph) = self.glyph {
            words = words.child(glyph.el(font.size, ink).group_color(hovered));
        }
        words = words.child(
            text(self.label.as_str())
                .key(format!("{}/label", self.key))
                .font(font)
                .color(ink)
                .group_color(hovered)
                .truncate(),
        );
        let mut button = row()
            .key(self.key)
            .h(height)
            .px(pad)
            .center()
            .radius(height / 2.0)
            .role("button")
            .label(self.label)
            .hover_group()
            .child(words);
        button = if primary {
            island(button).hover_fill(theme::color(palette::INK.blended(0.07, PILL)))
        } else {
            button.hover_fill(theme::ink_alpha(alpha::HOVER))
        };
        if let Some(help) = self.help {
            button = button.description(help);
        }
        button = focus(button, height / 2.0)
            .focusable(self.enabled)
            .disabled(!self.enabled);
        if self.enabled {
            button.on_press(on_press)
        } else {
            button.opacity(alpha::DISABLED)
        }
    }
}

/// An island surface: the pill colour, with the edge's hairline (ui.md, 1.4).
pub fn island(e: El) -> El {
    e.fill(theme::pill()).border(0.5, theme::edge())
}

/// A round button showing only a glyph, named `name` for screen readers and in its tooltip.
pub struct IconButton {
    key: String,
    glyph: Glyph,
    name: String,
    diameter: f32,
    destructive: bool,
    island: bool,
    nudge: f32,
    help: Option<String>,
    enabled: bool,
}

impl IconButton {
    /// A 26 DIP round button keyed `key` showing `glyph`, named `name`.
    pub fn new(key: impl Into<String>, glyph: Glyph, name: impl Into<String>) -> Self {
        IconButton {
            key: key.into(),
            glyph,
            name: name.into(),
            diameter: 26.0,
            destructive: false,
            island: false,
            nudge: 0.0,
            help: None,
            enabled: true,
        }
    }

    /// Another diameter (22 in recorders, 28 for the Run Log's play).
    pub fn diameter(mut self, diameter: f32) -> Self {
        self.diameter = diameter;
        self
    }

    /// Coral under the pointer, secondary at rest like any icon button: delete.
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    /// On an island circle, the glyph in ink: the Run Log's play and stop.
    pub fn island(mut self) -> Self {
        self.island = true;
        self
    }

    /// Moves the glyph `dx` DIP sideways from the centre, where its outline is not optically centred (the play
    /// triangle sits 1 right).
    pub fn nudge(mut self, dx: f32) -> Self {
        self.nudge = dx;
        self
    }

    /// Its accessible description: what pressing it does ("Replaces the text. Nothing is pasted.").
    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    /// Whether it can be pressed (40% when not).
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// The button, running `on_press` when pressed.
    pub fn build<S: 'static>(self, on_press: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        let d = self.diameter;
        // Secondary at rest; under the pointer ink, or coral for a destructive one. An island's glyph is ink.
        let (rest, hovered) = match (self.island, self.destructive) {
            (true, _) => (theme::ink(), theme::ink()),
            (false, true) => (theme::secondary(), theme::coral()),
            (false, false) => (theme::secondary(), theme::ink()),
        };
        let glyph = self
            .glyph
            .el((d * 0.46).round(), rest)
            .key(format!("{}/glyph", self.key))
            .group_color(hovered)
            .offset(self.nudge, 0.0);
        let mut button = row()
            .key(self.key)
            .size(d, d)
            .radius(d / 2.0)
            .center()
            .role("button")
            .label(self.name.clone())
            .help(self.name)
            .hover_group()
            .child(glyph);
        button = if self.island {
            island(button).hover_fill(theme::color(palette::INK.blended(0.07, PILL)))
        } else {
            button.hover_fill(theme::ink_alpha(alpha::HOVER))
        };
        if let Some(help) = self.help {
            button = button.description(help);
        }
        button = focus(button, d / 2.0)
            .focusable(self.enabled)
            .disabled(!self.enabled);
        if self.enabled {
            button.on_press(on_press)
        } else {
            button.opacity(alpha::DISABLED_CONTROL)
        }
    }
}

/// A pop-up menu's face: a 26 DIP island capsule with an optional caption, the value and the chevrons. Pressing it
/// runs `on_press`, which opens the menu with `Tx::popup_menu` anchored to `key` (Windows draws the menu itself,
/// in its own dark style).
pub fn menu_face<S: 'static>(
    key: impl Into<String>,
    name: impl Into<String>,
    caption: Option<&str>,
    value: impl IntoTextStr,
    enabled: bool,
    on_press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let key = key.into();
    let mut face = row()
        .key(key)
        .h(26.0)
        .pl(12.0)
        .pr(10.0)
        .gap(6.0)
        .center_y()
        .radius(13.0);
    if let Some(caption) = caption {
        face = face.child(
            text(caption)
                .font(style::MENU_CAPTION)
                .color(theme::secondary()),
        );
    }
    face = face
        .child(
            text(value)
                .font(style::MENU_VALUE)
                .color(theme::ink())
                .truncate_middle()
                .max_w(220.0),
        )
        .child(Glyph::Chevrons.el(9.0, theme::secondary()));
    let face = island(face)
        .hover_fill(theme::color(palette::INK.blended(0.07, PILL)))
        .role("button")
        .label(name.into());
    let face = focus(face, 13.0).focusable(enabled).disabled(!enabled);
    if enabled {
        face.on_press(on_press)
    } else {
        face.opacity(alpha::DISABLED)
    }
}

/// Text in a style and colour, keyed: the one-liner every view needs.
pub fn words(
    key: impl Into<String>,
    content: impl IntoTextStr,
    font: TextStyle,
    color: Color,
) -> El {
    text(content).key(key.into()).font(font).color(color)
}
