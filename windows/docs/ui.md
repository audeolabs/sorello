# Sorello for Windows v0: the interface's specification

What Sorello for Windows' interface draws and what it reports: the look, every screen, the pill, the tray menu,
setup and every string. `sorello-ui` is built to it, and `sorello-design` holds the parts of it that are pure
arithmetic (the palette, the pill's geometry and motion, the dot wave, the level meter, the mark). The code cites
it as "ui.md, 4.9", meaning section 4.9 here; a citation such as "ruling U9" is a decision recorded in the appendix
of [`windows/ARCHITECTURE.md`](../ARCHITECTURE.md).

The measurements are the Mac app's (`Sources/SorelloUI`, `Sources/DesignCore`), read from its code and from the
images its `make snapshots` renders; where the Mac's picture and its code disagree, this document says so and
follows the picture. Where the Windows app differs from the Mac's, the text says how and why. Where this document
and `sorello-ui`'s tests disagree, the tests are the contract and this document is wrong.

Nothing here has been seen on a Windows screen yet. The pictures `sorello-snapshots` renders on a Mac (section 8)
are the only look at it so far: they draw what the Windows app's views draw, with the same fonts (ruling U9),
through the UI framework's own renderer rather than Windows' compositor.

Sections: 0 Conventions · 1 Foundations (palette, type, glyphs, components) · 2 The pill · 3 The tray menu ·
4 The main window and its screens · 5 Setup · 6 Out of v0 · 7 Values in, actions out (Rust) ·
8 The snapshot list · 9 Every string · 10 Decisions this rests on · 11 How the interface is built on Rune.

---

## 0. Conventions

- **Units.** Mac points become Windows device-independent pixels (DIPs, 1/96 inch). Every number below is in
  DIPs and equals the Mac's number in points. A monitor's scale is its DPI / 96 (1, 1.25, 1.5, 1.75, 2, ...).
  Geometry that the Mac snaps to whole pixels is snapped to whole *physical* pixels at the monitor's scale:
  `round(v * scale) / scale` (and `floor`/`ceil` the same way). The pill's own lengths (its height, gaps,
  paddings, the bud's size) are exactly these numbers at 100 % and 200 %; at other scales `sorello-design` first
  rounds each to the nearest whole physical pixel (ruling U3), so the 14 DIP split is 14.4 DIP at 125 %
  and the pill is 36.36 DIP tall at 110 %.
- **Ink.** `ink` is white `#FFFFFF`. `secondary` is ink at 0.6 opacity. Opacities written "white 8%" are ink
  at that alpha over whatever is beneath.
- **Marks.** **[v0]** in v0 as on the Mac. **[changed]** in v0, changed for Windows (the change is said).
  **[new]** in v0, Windows only. **[out]** not in v0.
- **Always dark.** Every window and the pill are dark whatever the Windows theme. The only thing that follows
  the system's light or dark setting is the tray icon (section 3).
- **Glyph names.** The Mac uses SF Symbols, which Windows does not have. Each glyph is named here by the SF
  Symbol it replaces, in `monospace`, and listed once in 1.3 as a `Glyph` variant.

---

## 1. Foundations

### 1.1 Palette [v0]

From `DesignCore/Palette.swift`, unchanged:

| Token | Value | Use |
|---|---|---|
| aurora | `#6DFFA8` | The mark's dot; ready; live; done (checkmarks) |
| glacier | `#67E8F9` | The wait's shimmer; preparing; progress fills; a recorder listening |
| ember | `#F5C66B` | An error's symbol, never a dot; a field with a problem |
| coral | `#FF7D5E` | Destructive actions only (Clear All…, delete glyph on hover) |
| screen | `#05080A` | Window background |
| card | `#0F1A1C` | Rows and cards |
| pill | `#09090A` | The pill, primary buttons, fields, wells, menus' faces |
| edge | `#6E6E70` | The hairline round the pill and island surfaces: 0.5 DIP, 1 DIP with high contrast |
| toggle | `#3FD17A` | A switch that is on |
| shimmer | glacier at 0.55 over white = `#ABF2FC` (computed: 0.55·g + 0.45·white) | The wait's dots |

`tangerine` and `marker` are **[out]** (nightly icon, screen notes).

Derived alphas (`ThemeColors`): hover white 5%; selection white 11%; control fill (key caps' track, chips)
white 8%; separator white 8%; neutral dot white 40%; secondary 60%.

Sampled from the Mac's images: screen `(5,8,10)`, card `(15,26,28)`, field and pill `(9,9,10)`, sidebar
selection over screen `(32,35,37)` (= white 11% over screen).

**Contrast rule** (kept from the contract): text meets 4.5:1 on its surface, accents 3:1. `sorello-design`
holds the palette and tests it, as `DesignCore` does.

### 1.2 Type

- **Display face** [v0]: Urbanist Medium (`Resources/Fonts/Urbanist-Medium.ttf`, OFL), tracked in by
  0.015 em (`tracking = -0.015 × size`). Used for: screen titles 30, setup step titles 32, About's app name 40,
  setup welcome's app name 52. Never drawn without its tracking.
- **UI face** [changed]: the Mac uses the system face (SF Pro). Windows uses Inter, which the UI framework
  embeds, on Windows as in the snapshots, so a picture made on the Mac shows what Windows draws (ruling U9). No
  font is added to the repository. Weights used: regular, medium, semibold, bold; italic in the Run Log. Sizes are
  the Mac's numbers in DIPs.
- **Digits**: the pill's time, the Run Log's durations, About's version, Dictionary's count and the strength
  presets use tabular (monospaced) digits so they never jitter.
- **Monospace** [v0]: the prompt tag on Shortcuts (`[dictated]`), 12, the system's monospace (Cascadia Mono,
  then Consolas, on Windows). A notice's text in About (4.9) is drawn in the UI framework's embedded monospace.

Named styles: group title 12 semibold secondary; row title 13 regular ink; row detail 11.5 regular secondary.

### 1.3 Glyphs [changed]

Windows has no SF Symbols, and its own icon fonts (Segoe Fluent Icons, Segoe MDL2 Assets) may only be used on
Windows, so they cannot appear in snapshots rendered on the Mac. `sorello-ui` holds one `Glyph` enum (ruling
U10): a glyph the UI framework's kit (`rune-kit-core`) ships is used as it is; the rest are vector outlines of
`sorello-ui`'s own, drawn on the same 16-unit grid with 1-unit strokes so the set reads as one. No icon set or icon
font is added. Each glyph is drawn at the requested size, scaled by its own optical factor so its ink matches the
Mac's symbol's, in the requested ink. The full v0 set:

| Glyph | Replaces SF Symbol | Where |
|---|---|---|
| `Settings` | `gearshape` | Sidebar General |
| `Keyboard` | `command` (sidebar) and `keyboard` (setup) | Sidebar Shortcuts; setup shortcut step. ⌘ means nothing on Windows |
| `Book` | `character.book.closed` | Sidebar Dictionary; Dictionary empty state |
| `Rules` | `text.bubble` | Sidebar Rules; Macros empty state |
| `History` | `clock.arrow.circlepath` | Sidebar Run Log; Keep a Run Log row; Run Log empty state |
| `HistoryOff` | `clock.badge.xmark` | Run Log off state |
| `Info` | `info.circle` | Sidebar About |
| `Chip` | `cpu` | Speech model row |
| `Mic` | `mic` | Microphone rows; setup microphone step |
| `MicOff` | `mic.slash` / `mic.slash.fill` | Microphone blocked row; notices |
| `Number` | `number` | Numbers as digits |
| `Quote` | `quote.opening` | Spoken quotes and brackets |
| `Return` | `return` | Say "press enter"; Run Log command-only; notice |
| `Power` | `power` | Open at sign-in |
| `Clipboard` | `doc.on.clipboard` / `.fill` | Restore the clipboard; notice |
| `Copy` | `doc.on.doc` | Run Log copy |
| `Check` | `checkmark` | Run Log copied; setup "on this PC" and "It works" |
| `Tap` | `hand.tap` | Double-tap Hold to Talk |
| `Tag` / `TagFill` | `tag` / `tag.fill` | Shortcuts Tag row / the pill's prompt tag |
| `Globe` | `globe` | A word used everywhere |
| `AppCheck` | `app.badge.checkmark` | A word limited to apps |
| `Trash` | `trash` | Delete |
| `Pencil` | `pencil` | Edit macro |
| `Plus` | `plus` | Add Macro |
| `ArrowTurn` | `arrow.turn.down.right` | Macro's text line |
| `Play` / `Stop` | `play.fill` / `stop.fill` | Run Log |
| `Retry` | `arrow.clockwise` | Run Log transcribe again |
| `Undo` | `arrow.uturn.backward` | Put Hold to Talk back to its default |
| `Close` | `xmark` | Clear a shortcut; chip remove; the pill's cancel × is drawn as two strokes, not this glyph |
| `CloseCircle` | `xmark.circle.fill` | Recorder listening |
| `Chevrons` | `chevron.up.chevron.down` | Pop-up menu faces |
| `Back` | `chevron.left` | Setup Back |
| `Download` | `arrow.down.circle` | Setup model step |
| `TextCursor` | `character.cursor.ibeam` | Setup test step |
| `Laptop` | `laptopcomputer` | Setup welcome "On this PC" |
| `EyeOff` | `eye.slash` | Setup welcome; About privacy |
| `Lock` | `lock` | Setup welcome |
| `Warning` | `exclamationmark.triangle.fill` | Problems (always ember) |
| `Hourglass` | `hourglass` | Busy notice |
| `NothingHeard` | `waveform.slash` | Nothing heard notice |

Glyphs used only by out-of-v0 features (`waveform`, `flask`, `bubble.left.and.bubble.right`, `headphones`,
`accessibility`, `text.badge.plus`, `rectangle.dashed.badge.record`, `ear`, `globe` in the fn note,
`arrow.down.circle` as an update row, `character.book.closed.fill` in the suggestion notice) are not drawn.

### 1.4 Components [v0 unless marked]

Each is drawn from a value and reports at most the actions listed. Hover, press and keyboard focus are the
component's own state, never in a value.

**Island surface.** The pill colour filled in a shape, with an `edge` hairline 0.5 DIP inside the shape's
outline (1 DIP in a contrast theme). Used by primary buttons, menu faces, preset track, round island buttons,
the mark emblem.

**Focus ring.** A white ring at 85% opacity, 2 DIP wide, 3 DIP outside the control's shape, shown only while
the control has keyboard focus. Replaces the system's accent-coloured ring on every control.

**Primary button.** Capsule, island surface, label in ink, `lineLimit 1`. Sizes:

| Size | Height | Font | Side padding | Used for |
|---|---|---|---|---|
| compact | 24 | 12 medium | 12 | Inside rows: Retry, Download, Try Again, Open Settings, View |
| regular | 30 | 13 semibold | 16 | Add, Save, Add Macro, Turn On |
| large | 38 | 14 semibold | 24 | Setup's main button |

Hover: white 7% capsule beneath the label (eased 0.12 s). Pressed: label at 60%. Disabled: whole button at
45%. A label with a glyph puts it 6 DIP before the words, in ink (or an accent if one is given; none in v0).

**Quiet button.** Words only, secondary ink, turning ink under the pointer on a white 5% capsule. Compact:
12 medium, side padding 8; otherwise 13 medium, side padding 12. Destructive: coral words always. Pressed 60%,
disabled 45%. Used for Cancel, Not Now, Back, Clear All….

**Icon button.** A round target, default 26 DIP across (22 in recorders, 28 for the Run Log's play), the
glyph at 0.46 × diameter, semibold, secondary ink; under the pointer ink (coral if destructive) on a white 5%
circle. The *island* variant (Run Log play/stop only) sits on an island circle with the glyph in ink. Pressed
60%, disabled 40%. Every icon button has an accessible name (listed with its screen).

**Switch.** Track 32 × 19 capsule: on = toggle green, no edge; off = white 14% (20% under the pointer) with a
white 10% hairline. Knob: white circle inset 2 DIP, with a black 35% shadow, radius 1, offset y 0.5. The knob
slides on a spring (response 0.22 s, damping 0.85); none with animations off. Space flips it when focused.
Disabled 40%. Reports the new value.

**Toggle row.** Glyph, title (and optional detail line), spacer ≥ 8, switch on the trailing side. The whole
row is the switch's label; its accessible name is the title, its description the detail.

**Card and rows.** Card: card colour, corner radius 12. Rows are separated by a 1 DIP white 8% hairline that
starts at the row's words (inset 14, or 46 when rows have glyphs: 14 + 20 + 12). Row: padding 14 at the sides,
10 above and below, minimum height 44; glyph 14 regular in secondary ink centred in a 20 DIP column, then 12,
then title (13 ink) with an optional detail (11.5 secondary, wrapping) 2 DIP under it; the accessory on the
trailing side centred on the words block, ≥ 12 from them.

**Card group.** Optional title (12 semibold secondary, indented 14), 8 DIP, the card, then an optional
footnote (11.5 secondary, indented 14 at both sides). Groups are 22 DIP apart.

**Screen page.** A vertical scroll view. In it a column at most 620 wide, padded 28 at the sides and bottom
and 40 at the top on the Mac (24 on Windows, section 4.1), left-aligned in the space beside the sidebar. The
column starts with the title row: the screen title in display 30 ink, then whatever sits at its trailing end
(a count, a button) aligned to the title's last baseline, 2 DIP of extra space under it, then the groups.
Scroll bounce only when content is taller than the window.

**Status indicator.** In a box 1.8 × its size. Size 8 in every status label, the sidebar's included (the Mac's
code asks for 7 there, but its snapshots draw it as large as a row's, and Windows follows the pictures); size 7
only for the small inline marks: a recorder's listening indicator, setup's test line while the model downloads or
prepares, and the Run Log's outcome warning:
ready = aurora dot; neutral = white 40% dot; preparing = glacier dot whose halo (glacier 28% × (1−p), diameter
size × (1 + 0.8p)) swells and fades with p = ½ − ½cos(2πt/1.1 s), the dot itself at 0.75 + 0.25p opacity
(still at p = 0.5 with animations off; snapshots hold t at phase 0.4); problem = `Warning` glyph at 1.4 × size,
semibold, ember. Decorative: words beside it carry the state.

**Status label.** Indicator (size 8), 6 DIP, words (12 medium ink; 11.5 medium in the sidebar), at most 2 lines,
top-aligned. Reads as its words.

**Glacier bar.** A 3 DIP capsule track of white 12%. With a fraction: a glacier fill from the left, at least 4
DIP. Without: a glacier segment 25% of the width travels from −25% to 100% every 1.6 s (resting in the middle
with animations off; snapshots hold it at phase 0.4: offset = width × (−0.25 + 1.25 × 0.4)). Clipped to the
capsule. Decorative.

**Text field.** Height 28, radius 7, pill fill, side padding 10, 13 regular ink. Edge: `edge` 0.5 at rest,
white 70% 1 DIP while focused, ember 1 DIP while it has a problem (problem wins). Placeholder: the code asks for
secondary ink, but every snapshot shows placeholders at about 80% white (sampled `(205,205,205)` against
secondary's `(155,156,157)`): Windows draws placeholders at **white 80%**, as the picture does. Return
reports submit. Multi-line variant (macro text, setup test): same surface, padding 10 × 7 (macro) or 14 (test),
grows between a minimum and maximum number of lines then scrolls.

**Inline message.** `Warning` 10 semibold ember, 6 DIP, the message in 11.5 *ink* (not secondary), wrapping,
first baselines aligned. A problem never relies on colour alone.

**Empty state.** In a card padded 36 × 24: glyph 26 light secondary, 4 DIP extra under it; title 15 semibold
ink; sentence 12 secondary centred, at most 320 wide; optional action 6 DIP below; 10 DIP between items.

**Pop-up menu face (`MenuLabel`).** Capsule 26 high, island surface, padding 12 left 10 right: optional caption
(11 medium secondary, e.g. "Default"), 6, the value (12.5 medium ink, one line, truncated in the middle, at most
220 wide), 6, `Chevrons` 9 semibold secondary. Hover white 7%. Opens a menu of choices with a check by the
chosen one. As on the Mac, the opened menu is the system's: Windows draws it in its dark style
(`TrackPopupMenuEx`, opened through the UI framework); `sorello-ui` gives it rows only.

**Preset picker.** A row of segments on an island capsule, 2 DIP padding and 2 DIP between segments. Segment:
11.5 tabular, semibold when chosen else medium; ink when chosen or hovered else secondary; padding 9, at least
38 × 22. The chosen one sits on a white 16% capsule that slides to the new choice on the body spring (0.26,
0.88). Each segment is a button whose accessible name is the spoken label ("Strength 1.41").

**Chip.** Capsule 20 high, white 8% fill, white 10% hairline; 11 medium ink, one line, middle truncation;
padding 8 (3 on the right when it has ✕). Optional ✕: `Close` 8 bold in a 14 DIP circle (white 14% under
the pointer), accessible name "Remove {name}".

**Key caps.** One cap per modifier and one for the key, 3 DIP apart (wrapping onto lines 4 DIP apart when the
row is long). Cap: rounded rectangle radius 5, white 10% fill, a 1 DIP black 60% shadow under it, a 0.5 DIP
border shading from white 22% at the top to white 6% at the bottom; padding 6, at least as wide as tall.
Regular: 22 high, 12 medium; small: 18 high, 10.5 medium. A sided modifier shows its side word ("left",
"right") before its name in (size − 2.5) medium secondary. No shortcut: "Not set" in secondary at the cap font
size. Reads as one phrase (`spoken_label`). [changed] The cap's text is the Windows key name (4.3).

**Shortcut recorder row.** Title on the left; a *well* on the right; a clear button after it.
Well: radius 8, pill fill, `edge` 0.5, at least 148 wide and 30 high, padding 6, holding the key caps
(small caps when there are more than 4). Hover white 5%. Listening: edge glacier 80% at 1 DIP, content = a
preparing indicator (size 7), "Press keys…" 12 medium ink, spacer, `CloseCircle` 12 secondary. With more than
5 caps the well takes the row's full width under the title and its caps wrap (this is what fits the longest
shortcut in setup's narrow card). Clear button (22 DIP icon button): `Close` for an action that can be unset
(hidden, not just disabled, when it has no keys); `Undo` for Hold to Talk, hidden while it has its default
keys. Both disabled while listening. A refusal shows as an inline message under the row. Clicking the well
starts listening, clicking it again cancels. A listening recorder that disappears (screen or step left)
reports cancel.

**Sidebar item.** Height 30, radius 7, padding 10, glyph 13 in an 18 DIP column, 10 DIP, title 13 (semibold
when selected). Selected: white 11% fill, glyph and title ink. Hovered: white 5% fill, title ink, glyph
secondary. Otherwise glyph and title secondary. While the sidebar has keyboard focus the selected item also has
a 1 DIP white 50% border (visible in `main-macros-editing.png`, where the snapshot left focus in the sidebar).

**The mark** [v0]. `SorelloMark`: four white dots and the aurora dot, in mark units:

| Dot | x | radius | brightness |
|---|---|---|---|
| 1 | 0 | 1.3 | 0.5 |
| 2 | 5.05 | 1.75 | 0.67 |
| 3 | 11 | 2.2 | 0.84 |
| 4 | 17.85 | 2.65 | 1 |
| aurora | 26.5 | 3.4 | 1 (aurora colour) |

`fitted(box, weight)` scales the ink (each dot's radius × weight) to fit the box and centres it both ways.
White dots are ink at their brightness as opacity.

**Mark emblem.** For setup's welcome (scale 1.4) and About (scale 1): an island capsule 106 × 40 × scale; the
mark fitted into a 66 × 16 × scale box centred in it at weight 1.05; a radial glow round the aurora dot, aurora
38% at its centre to clear at 15 × scale. In `setup-welcome.png` the capsule is 148 × 56 with the row centred.

---

## 2. The pill

### 2.1 What it is [v0, placement changed]

A dark capsule at the top centre of one monitor, in a topmost window that never takes focus or clicks except
on its controls (section 11 and ruling U11 say how). It is the same body on every monitor: 36 DIP tall, pill
colour, `edge` hairline (0.5, or 1 in a contrast theme; the edge is drawn twice as wide and clipped to the
outline so exactly 0.5 shows inside), only as wide as what it holds.

**Which monitor** [changed]. The Mac uses the screen with keyboard focus. Windows: the monitor that holds the
foreground window when the dictation starts (`MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTONEAREST)`);
with no foreground window, the monitor it last used, or the primary monitor if it has used none (ruling A28). It
stays on that monitor for that dictation, its wait
and the notices after it; a new dictation chooses again. If that monitor goes away, the primary monitor.

**Where on it** [changed]. The Mac hangs the pill 8 below the menu bar (or the camera band), centred on the
housing or the screen. Windows has neither. The *top band* is the strip between the monitor's top edge and its
work area's top edge: zero with the taskbar at the bottom or sides, the taskbar's height with the taskbar at the
top. The pill never draws in the band. It hangs 8 DIP below the band's foot, centred on the work area's
horizontal middle (so a vertical taskbar shifts it to the middle of the usable space). The drop starts from a
12 × 40 rest capsule touching the band's foot, which with a bottom taskbar is the very top edge of the screen.

`sorello-design` is therefore given, for Windows, a `pill::Display`: the monitor's work area in DIPs and its
scale (rulings U3, U6). The work area's top edge is the band's foot and its horizontal middle the pill's; the
crate answers in the work area's own coordinates. The rest of the geometry is the Mac's `PillGeometry`.

**Over full-screen apps.** As the Mac, the pill is above every window, including full-screen ones. Whether it is
above an exclusive full-screen game has not been seen; the UI does not change either way.

### 2.2 Geometry constants (from `PillGeometry`)

height 36 · gap below the band 8 · rest 40 × 12 · end padding 12 · split between row and trailing content 14 ·
wave box 88 · wait row alone 96 · wait row before "Preparing model" 52 · least row width before text is
truncated 32 · cancel bud: gap 12, diameter = round(36 − 8) = 28 · screen margin 8 · card radius 20, side
padding 16, top and bottom padding 14, width 240 to 520.

Capsule width = 2 × 12 + row + (14 + trailing if there is trailing). Too wide for the monitor: the row gives way
first down to 32, then the text is truncated with "…". With a cancel bud, the room for both sides is reduced by
the bud on both sides so the body stays centred. All edges on whole physical pixels.

Measured in `pill-island-listening-speaking.png`: body 154.5 × 36 at y = 53 (menu bar 45 + 8).

### 2.3 Forms

**Listening — Hold to Talk** (`pill-*-listening-silent`, `-speaking`). From the leading end: the wave box (88),
then the elapsed time right-aligned in its box. The wave: one row of white dots 6.2 apart along the middle
line, ending in the aurora dot at the box's right. Dot radius 1.4 at rest to 2.85 at full swell, brightness
(opacity) 0.5 to 1; the aurora dot radius 2.55 swelling by up to 35% with the voice now. Silence (the silent
image): 12 equal dim dots and the aurora dot. Speaking: the row shows the last 0.75 s of voice, newest beside the
aurora dot, rising out of the line from the far end (the envelope), so syllables are pulses travelling away
from the aurora dot. Every rule of which dot is how big is `DotWave` (ported with its tests to
`sorello-design`): `row`, `envelope`, `lift`, `voice(level) = max(level − 0.15, 0)/0.85)^1.5`, the trace's 0.06 s
Gaussian softening, the 0.045 s read delay, the follower's 0.025 s rise and 0.09 s fall, `Recorder` resetting on
a new capture. Levels come from `LevelMeter` (gate −45 dBFS, peak floor −30, hold 1.2 s, decay 6 dB/s, range
27 dB, attack blend 0.8, release 0.55, 100 ms blocks at 16 kHz). The time: tabular 13 medium ink, "m:ss"
(`0:12`, `12:30`, `100:00`). The body is as wide as the widest time with as many digits (the time with every
digit a 0), so it holds still as seconds tick and widens only at 10 and 100 minutes.

**Listening — Tap to Toggle and hands-free** (`-listening-toggle`). The same, plus the cancel bud: a 28 DIP
circle 12 DIP right of the body, centred on its middle line, in the pill colour with the same edge, drawn as one
shape with the body; a × of two 1.6 DIP round-capped strokes, arms 3.6 DIP from the centre, in ink. The whole
body is the Stop control; the bud is Cancel. In `pill-none-toggle-at-1x.png` the bud and the body are clearly
separate shapes at rest.

**Listening — prompt style** (`-listening-prompt`). Before the time: `TagFill` at 10 DIP semibold in
secondary ink (white 80% in a contrast theme), 5 DIP gap, then the time. The tag's room widens the body
(measured 173 DIP vs 154.5).

**Waiting — transcribing** (`-waiting`). The 96 DIP row alone: the wave's row at rest (radius 1.4,
brightness 0.45) in the shimmer colour, with a brighter, larger spot (radius up to 1.4 + 0.7 × 1.45, brightness
up to 1) sweeping left to right every 1.1 s, entering before the left end and leaving after the right
(`sweep(t) = frac(t/1.1) × 1.6 − 0.3`, Gaussian glow, spread max(0.22, 6.2/row length)). No aurora dot.
Body 2 × 12 + 96 = 120 DIP. Note: the sweep's clock starts when this form arrives, and the Mac's snapshot draws
the moment it arrived, so its `pill-*-waiting.png` shows the row with no spot. The Windows snapshot draws 0.62 s
after arrival so the spot shows (section 8).

**Waiting — preparing the model** (`-waiting-preparing`). The 52 DIP row, 14, then "Preparing model" in 13
medium secondary.

**Notice** (`-notice-error`). The pill grows down into a card (radius 20) hung from the same line: a glyph
(14 DIP semibold in an 18 × 18 box; ember for an error, ink for information), 8 DIP, one line of text
(13 medium ink, truncated with "…" if wider than the card allows), the whole centred. Card width = content +
2 × 16, between 240 and 520 (and the monitor less 2 × 8); height = 2 × 14 + line height. Measured
`pill-island-notice-error.png`: 329 × 45.5. The text is optically centred: the middle of its capitals on the
glyph's middle, its baseline on a whole pixel.

Notice *actions* (up to four capsules under the line) exist on the Mac only for the dictionary suggestion,
screen notes and "Only my voice": **[out]**. No v0 notice has an action, so v0 notices have no action row and
the pill's only controls are Stop and Cancel.

**Hidden.** The rest form, at opacity 0; the window is taken off the screen once it has come to rest.

### 2.4 What each session notice says [changed where noted]

The app maps the session's notice to a glyph, a tone and a line. The line's words are `sorello-core`'s
(`NoticeMessage::text`), since only the session knows which messages exist (ruling S8); `sorello-ui` draws them.
"Nothing heard" is information and lasts 1.4 s; every other notice is an error and lasts 4 s (the session's
timers).

| Notice | Tone | Glyph | Mac text | Windows text |
|---|---|---|---|---|
| busy | error | `Hourglass` | Still working on earlier dictations | same |
| microphone denied | error | `MicOff` | Microphone access is off in System Settings | Microphone access is off in Windows Settings |
| engine: model missing | error | `Warning` | The speech model isn’t downloaded yet | same |
| engine: model damaged | error | `Warning` | The speech model is damaged. Reinstall the app. | The speech model is damaged. Download it again. |
| engine: load failed | error | `Warning` | The speech model couldn’t load | same |
| engine: the model stopped (ruling E27) **[new]** | error | `Warning` | — | The speech model stopped unexpectedly |
| microphone unavailable | error | `MicOff` | The microphone didn’t start | same |
| nothing heard | information | `NothingHeard` | Nothing heard | same |
| transcription failed | error | `Warning` | Transcription failed. Retry it from the Run Log. | same |
| left on clipboard: target changed | error | `Clipboard` | The window changed. Press ⌘V to paste. | The window changed. Press Ctrl+V to paste. |
| left on clipboard: modifiers still down, or the screen locked | error | `Clipboard` | Copied. Press ⌘V to paste. | Copied. Press Ctrl+V to paste. |
| left on clipboard: Accessibility | error | `Clipboard` | Copied. Allow Accessibility to paste automatically. | **[out]**, no such reason |
| left on clipboard: elevated target **[new]** (ruling W9) | error | `Clipboard` | — | That window runs as administrator. Press Ctrl+V to paste. |
| Enter not posted [changed] | error | `Return` | Return couldn’t be pressed | Enter couldn’t be pressed |
| insertion failed | error | `Warning` | Couldn’t paste. The text is in the Run Log. | same |

### 2.5 Motion [v0]

All from `DesignCore/Motion.swift`; port it with its tests.

- **Body**: every edge and both corner radii move on a spring (response 0.26 s, damping 0.88), computed in
  closed form so a frame drawn twice for the same moment is identical. The body never rises above the band's
  foot, even when the spring overshoots.
- **Appearing**: the body starts as the rest capsule at the band's foot and springs to its form while fading in
  over 0.15 s; what it holds and the bud wait 0.1 s (`drop`), then fade in over 0.12 s (`arrival`).
- **Changing form**: what leaves fades in 0.06 s (`handover`) where it was drawn, then what arrives fades in
  over 0.12 s; the body springs meanwhile.
- **Leaving**: what it holds fades in 0.06 s, then the body holds still for that 0.06 s and springs back to the
  rest while fading out over 0.15 s. Then the window leaves the screen.
- **The bud**: on its own spring (response 0.34, damping 0.74). It swells out of the body's trailing end from a
  circle of radius 7 DIP whose centre is 3 DIP past the end circle's centre, towards the end (15 DIP in from the
  end of a 36 DIP body), joined by a metaball neck (`CancelBud.neck`, spread 0.6, thinning to nothing
  as the gap opens to 9 DIP), and its × fades in as it parts. Taken back, it slips into the end and its × fades
  in 0.06 s. Rows "Toggle, down" and "Toggle, up" of `pill-none-drop.png` show it at 0.20 s mid-neck and at
  0.28 s free.
- **Controls wait**: Stop takes clicks 0.22 s after a drop starts (0.1 + 0.12), Cancel after 0.44 s
  (0.1 + 0.34), so no click lands on a control not yet drawn.
- **Frames**: at most 60 a second, only while something moves, fades or the wave runs; nothing when hidden.
- **Animations off** [changed source]: the Mac reads Reduce Motion. Windows reads "Animation effects"
  (Settings › Accessibility › Visual effects; `SPI_GETCLIENTAREAANIMATION`). With it off: forms cross-fade in
  0.15 s, nothing travels, the wave stands still at each level (`reduce-motion-listening`: the row at level
  0.8 with the envelope), the wait is a still row with its middle dot lit (`reduce-motion-waiting`).
- **High contrast** [changed source]: the Mac reads Increase Contrast. Windows: while a contrast theme is on
  (`SPI_GETHIGHCONTRAST`, `HCF_HIGHCONTRASTON`), the edge is 1 DIP and secondary ink in the pill is white 80%.
  v0 does not adopt the contrast theme's colours (section 10).

### 2.6 Reported and announced

- Click on the body in toggle listening → `PillEvent::Stop`. Click on the bud → `PillEvent::Cancel`. As on the
  Mac, neither carries a dictation's id: each acts on the dictation in progress, and the controls' windows are
  hidden within a frame of the pill changing (ruling U16). Everything the two controls do can also be done from
  the keyboard (the shortcuts, and Escape), because whether such a window takes clicks on Windows has not been
  seen (ruling U11). On the Mac a held control dims (body content to 60%, × to 50%); Windows v0 does without,
  since the control's window would have to tell the drawing window it is held.
- Accessibility (UI Automation / Narrator): the two controls are buttons named "Stop dictation" and "Cancel
  dictation"; each new notice id is announced once (its text); the moving level is never exposed.

---

## 3. The tray menu and icon

### 3.1 Tray icon [changed]

The Mac's menu-bar icon is the mark as a template image (26 × 16, mark fitted with 1 DIP margins at weight
1.12, white dots at opacity 0.35 + 0.65 × brightness, aurora dot solid), tinted by the system
(`mark-menu-bar-dark.png`, `-light.png`). Windows tray icons are square (16 DIP, drawn at 16, 20, 24, 32 px for
100–200%) and are not tinted by the system. Windows' icon: the mark fitted across the square's width at weight
1.12, the Mac's own menu-bar weight (ruling U19: above about 1.41 neighbouring dots touch), centred vertically,
all in one ink, white on a dark taskbar and black on a light one (`SystemUsesLightTheme`), redrawn when the theme
changes; the aurora dot is solid in the ink colour like the Mac's template, not green. The app draws one bitmap,
at the size Windows' notification area uses for the effective DPI of the monitor that holds it
(`tray_icon_size`). At 16 px the smallest dot is under 1 px across; the `mark-tray-*` snapshots show it at every
size.

Left click, right click and the keyboard all open the menu (ruling W5; the Mac's item opens its menu on click).
Hovering shows the tooltip "Sorello" (the app's name, read at run time).

### 3.2 The menu [changed]

The Mac's menu is the system's own; on Windows it is a Win32 popup menu, drawn by Windows in its dark style and
opened through the UI framework's tray (ruling U8). Sorello gives it rows only (`TrayValue::rows`). Rows are a pure
function of the values, rebuilt every time the menu opens. The menu never shows dictated text; it is told only
whether there is a last dictation.

From the top (Mac → Windows):

1. The state line, not a command (greyed): the `StatusLine`'s words; on the Mac with its indicator dot. On
   Windows the words alone carry the state.
2. The remedy, when there is one: "Retry" (model could not load, or stopped → load it again), "Download…" (model
   not downloaded, or damaged → opens General, where the download is), "Fix…" (microphone blocked → opens
   General).
3. Separator. Heading "Shortcuts" (on Windows a greyed item, as Win32 has no headings). Then one row per
   shortcut: "Hold to Talk", "Tap to Toggle", "Paste Again", each with its keys after a tab as Windows writes
   accelerator text ("Ctrl+Alt+Space", "Right Ctrl"), or "Not set". Choosing one opens Shortcuts.
4. Separator. "Copy Last Dictation", greyed until there is one. ~~Transcribe File…~~ **[out]**,
   ~~Meeting Transcript…~~ **[out]**.
5. Separator. "Dictionary", "Run Log", "Settings…" (opens the main window at the section it last showed).
   ~~Check for Updates… / Update Available…~~ **[out]**.
6. "Quit Sorello".

Key equivalents (⌘, and ⌘Q) are dropped: a tray popup has none. Row glyphs are dropped: Windows menus
normally have none.

The Mac's menu texts, which the snapshot tool writes as `menu-*.txt`, read exactly as this list with
`fn` / `⌃⌥Space` as keys. Windows writes `menu-*.txt` the same way (section 8).

---

## 4. The main window

### 4.1 Frame [changed]

- **Size**: opens at 880 × 640 DIP, resizable down to 780 × 520 and no smaller. What a screen shows never
  changes the window's size; long content scrolls.
- **Chrome** [changed]: the Mac has a transparent title bar over full-size content (traffic lights over the
  sidebar, 40 DIP of clearance). Windows: the system title bar in dark mode (`DWMWA_USE_IMMERSIVE_DARK_MODE`),
  with its caption colour set to `screen` on Windows 11 (`DWMWA_CAPTION_COLOR`; Windows 10 ignores it and shows
  its dark grey), title text "Sorello", minimise, maximise and close. Content starts under it, so the 40 DIP
  clearance becomes 24 for pages and 16 for the sidebar's first item. (A custom-drawn caption, closer to the Mac,
  would cost hit-testing, snap layouts and caption buttons; v0 does not have one.)
- **Taskbar**: while the main window or setup is open Sorello has a taskbar button and is in Alt+Tab; with
  neither open it lives only in the tray. Closing a window never quits.
- **Layout**: sidebar 196 wide, a 1 DIP white 8% line, then the screen page filling the rest, all over
  `screen`.

### 4.2 Sidebar [changed]

Padding 10 at the sides; items 2 DIP apart from the top (Mac: 48 from the window top, Windows 16 under the title
bar); then a spacer; then the state line (status label, indicator size 8, 11.5 medium) padded 10 at the sides, 16
from the bottom.

| Mac | Windows | Glyph | Key |
|---|---|---|---|
| General | General | `Settings` | Ctrl+1 |
| Shortcuts | Shortcuts | `Keyboard` | Ctrl+2 |
| Dictionary | Dictionary | `Book` | Ctrl+3 |
| Macros | **Rules** [changed] | `Rules` | Ctrl+4 |
| Transcribe | [out] | | |
| Meeting | [out] | | |
| Run Log | Run Log | `History` | Ctrl+5 |
| Labs | [out] | | |
| About | About | `Info` | Ctrl+6 |

Up and Down arrows move through the list while it has focus. The list is one accessible group named
"Sections", the selected item marked selected. Reports `ShowSection(section)`.

The state line (also the tray menu's first row, and the line General and setup show) is `AppStatus::line`, the
same priority as the Mac's with the Accessibility step removed and the keyboard hook's states added:

| Condition, first match wins | Words | Indicator | Remedy |
|---|---|---|---|
| model failed to load | Speech model unavailable | problem | Retry |
| model loaded, then stopped (ruling E27) | Speech model stopped | problem | Retry |
| model damaged: a file does not match its pin (ruling A19) | Speech model damaged | problem | Download… |
| model not on the PC, downloading | Downloading speech model | preparing | — |
| model not on the PC, not downloading (not started, or the download failed) | Speech model not downloaded | problem | Download… |
| microphone blocked | Microphone access needed | problem | Fix… |
| ~~Accessibility missing~~ | [out] | | |
| the keyboard hook could not be installed | Shortcuts aren’t working | problem | — |
| shortcuts paused: the secure desktop (a password or UAC prompt) is up | Shortcuts paused for a password prompt | neutral | — |
| shortcuts paused: an app running as administrator is in front | Shortcuts paused for an admin app | neutral | — |
| model preparing | Preparing model | preparing | — |
| otherwise | Ready | ready | — |

"No speech model for this Mac yet" is **[out]**: the Windows engine has a scalar path, so every PC has a build.

### 4.3 Keys as Windows writes them [changed]

Modifiers are words, not glyphs: Win, Ctrl, Alt, Shift, in that order (a decision; the Mac's order is
fn ⌃ ⌥ ⇧ ⌘), then the key as the keyboard layout names it ("Space", "F5", "D"; an arrow key's cap reads
"Right", spoken "Right Arrow"). A combo in
a sentence or the tray joins them with "+": "Ctrl+Alt+Space". A single sided modifier reads "Right Ctrl" /
"Left Alt". Caps: one cap each, "left"/"right" small before a sided modifier's name. Spoken: "Control Alt
Space", "Right Control". The Mac's `fn` has no Windows counterpart; Hold to Talk's default is Left Ctrl and Left
Windows held together (ruling W13, provisional), and reaches the UI as an ordinary combo. A key is named as the
keyboard layout names it, read on the UI thread (ruling A12); a key the layout does not name is shown by its
code.

### 4.4 General [changed]

Values: model name, `AppStatus` (model, microphone), microphones (each with whether it is the default),
selected microphone, the sign-in switch's state, the other switches' values. Reports below.

Groups, in order (Mac → Windows):

1. **Speech model** — one row, glyph `Chip`, title the model's name (`kea-b-0.1`), detail line and trailing by
   state:

   | State | Detail line | Trailing |
   |---|---|---|
   | ready | Mac: "On this Mac, on the Neural Engine." / "On this Mac, on its processor." → Windows: "On this PC, on its processor." | aurora dot + "Ready" 12 medium |
   | preparing | Mac Neural Engine: "The first time on a Mac can take a few minutes…" → Windows: "Loading takes a moment each time the app opens. You can dictate meanwhile." | indeterminate glacier bar 72 wide + "Preparing" 12 medium ink |
   | failed: load | "The speech model couldn’t be loaded. Trying again usually works." | ember warning + Retry (compact primary) |
   | failed: stopped [new] (it loaded, then stopped; ruling E27) | "The speech model stopped unexpectedly. Trying again loads it." | ember warning + Retry (compact primary) |
   | damaged (ruling A19) | Mac "…Reinstalling the app repairs it." → Windows "A speech model file is damaged. Downloading it again repairs it. 106 MB, from Hugging Face." | ember warning + Download (compact primary) |
   | not downloaded | "Not downloaded yet. 106 MB, from Hugging Face." | Download (compact primary) |
   | downloading | "62 MB of 106 MB" | glacier bar 72 wide with the fraction + Cancel (quiet regular) |
   | download failed | one of: "The connection dropped. Try again when you’re online." / "Hugging Face didn’t provide the model. Try again later." / "The download didn’t pass its check. Try again." / "There isn’t enough free space. The model needs 106 MB." | ember warning + Try Again (compact primary) |
   | no build | [out] | |

   Sizes are megabytes of 10⁶ bytes, the same in every locale. The download's size comes from the pin, never
   from a number in the interface (ruling U15): the pinned files total 105,693,539 bytes, which is "106 MB", a
   size to come rounded to the nearest megabyte (`size_megabytes`). What has arrived is never rounded up
   (`megabytes`): "62 MB of 106 MB". The number and its unit are joined by a no-break space, so a wrapped line
   never parts them (ruling U20).
   A damaged model is a state of its own, never drawn as usable, and every place that offers its download says
   the pin's size (ruling A19).
   Retry and Download carry descriptions ("Loads the speech model again", "Downloads the speech model from
   Hugging Face"); a damaged model's Download is the same button as a missing one's.
   Reports: `RetryModel`, `DownloadModel`, `CancelDownload`.

2. **Permissions** [changed] — the Mac has two rows (Microphone, Accessibility). Windows has one: Microphone,
   glyph `Mic`:
   - allowed: aurora dot + "Allowed";
   - blocked: glyph `MicOff`, detail "Off in Windows privacy settings, so nothing can be heard.", ember warning
     + "Open Settings" (compact primary) → opens Settings › Privacy & security › Microphone
     (`ms-settings:privacy-microphone`, ruling W1);
   - unknown (Windows says whether the microphone may be used only when it is opened, so until the first
     capture this is not known; ruling A2): neutral dot + "Not checked yet", no button.
   The Mac's "Allow…" (which prompts) has no Windows counterpart: Sorello never prompts (ruling W1).
   Accessibility row **[out]**. Reports `OpenMicrophoneSettings`.

3. **Input** — "Microphone" row, glyph `Mic`, trailing a pop-up face: with the default chosen, caption
   "Default" then the default's name ("Built-in Microphone" in the Mac sample; Windows sample "Microphone
   Array"), else the chosen device's name. The pop-up lists "System default (name)" first, a separator, then
   each device by name. Reports `SelectMicrophone(None | Some(id))`. "Avoid Bluetooth microphones" switch and the
   "Recording from …" detail **[out]**.

4. **Text** — moves to Rules (4.6). "Suggest dictionary words" and its footnote **[out]**.

5. **Screen notes** **[out]**.

6. **App** — switches with glyphs: "Open at sign-in" [changed from "Open at login"] (`Power`), "Restore the
   clipboard" (`Clipboard`), "Keep a Run Log" (`History`). "Check for updates automatically" **[out]**.
   Reports `SetOpenAtSignIn(on)`, `SetRestoreClipboard(on)`, `SetKeepRunLog(on)`, `OpenStartupApps`. The sign-in
   switch shows what Windows has, not what was last asked for, in one of four states (ruling U18): on; off; off
   because the user turned Sorello off in Windows' Startup apps, which only the user can change there, when the
   switch cannot be used, the line under it says "Turned off in Windows Settings, under Startup apps.", and an
   "Open Settings" button (compact primary, before the disabled switch, described "Opens Startup apps in Windows
   Settings", reached with Tab and pressed with Space) reports `OpenStartupApps`, which opens that page (ruling
   U17); or unavailable, when
   Windows did not let Sorello change it, the switch cannot be used and the line says "Windows didn’t let Sorello
   change this." A switch that could not be saved returns to what is stored, with no message (ruling A23).

The Mac's snapshots: `main-general.png` (ready), `-problems.png` (model failed; microphone and Accessibility
missing; sidebar line "Speech model unavailable" in two lines), `-preparing`, `-downloading` (sidebar line
"Downloading speech model" wraps to two lines), `-download-failed`, `-not-downloaded`, `-no-build`. Windows'
are in section 8.

### 4.5 Shortcuts [changed]

Groups:

1. **Dictation** — one card of recorder rows (no glyphs, hairlines inset 14): Hold to Talk, Tap to Toggle,
   Paste Again. Hold to Talk always has keys; its clear button is `Undo` ("Use {default} for Hold to Talk"),
   hidden while it has the default. The other two can be unset (`Close`, "Clear {title} shortcut"). Screen
   Note and Paste Screen Note rows **[out]**.
   Refusals, under the row (Mac → Windows):
   - "Press a key with modifiers, or modifier keys alone." (same)
   - "Escape cancels a dictation, so it can’t be a shortcut." (same)
   - "Add a modifier such as ⌃ or ⌥. A key that types can’t be a shortcut alone." → "Add a modifier such as
     Ctrl or Alt. A key that types can’t be a shortcut alone."
   - "{Action} already uses these keys." (same)
   - **[new]** "Windows keeps these keys for itself." for combos the shortcuts adapter says cannot be bound
     (Win+L, Ctrl+Alt+Del, …).
   A refusal is shown under the row of the action it belongs to (ruling U18). Reports `Record(kind)`,
   `CancelRecording(kind)`, `Clear(kind)`. While a recorder listens no shortcut triggers anything, and the key it
   records is read by the shortcuts adapter from its keyboard hook, not from the window's key events (ruling
   U14); the UI shows what the adapter reports.
2. **Double tap** — card, hairlines at 46:
   - "Double-tap Hold to Talk", glyph `Tap`, pop-up face: "Dictate hands-free" / "Start a prompt" / "Do
     nothing". Accessible description is the choice's explanation sentence. Reports `SetDoubleTap(choice)`.
   - "Tag", glyph `Tag`, trailing the prompt tag verbatim (`[dictated]`) in monospace 12 on a white 8% rounded
     rectangle (radius 5, 22 high, padding 8). The whole row at 50% opacity unless the choice is "Start a
     prompt" (`main-shortcuts.png` vs `-prompt.png`).
3. The fn note card ("If fn opens the emoji picker…", Open Keyboard Settings) **[out]**: Windows has no fn key.

The Mac's snapshots: `main-shortcuts`, `-recording`, `-prompt`, `-off`. Windows' are in section 8.

### 4.6 Rules [new; merges the Mac's General › Text and Macros]

Title "Rules". Groups:

1. **Text** — card of switches with glyphs, hairlines at 46, as on the Mac's General: "Numbers as digits"
   (`Number`), "Spoken quotes and brackets" (`Quote`), "Say “press enter” to send" (`Return`). Reports
   `SetNumbers(on)`, `SetDelimiters(on)`, `SetPressEnter(on)`. The Rules screen is new on Windows (ruling U2).
2. **Macros** — the group title "Macros" with an "Add Macro" primary button (compact, `Plus` glyph) at the
   title line's trailing end (the Mac puts Add Macro beside the screen title; here the screen title is "Rules").
   Disabled while an editor is open. Under it:
   - no macros and no editor: empty state, glyph `Rules`, "No macros yet", "A macro turns a short phrase, said
     by itself, into text you use often: an address, a sign-off, a snippet.", and Add Macro (regular primary).
   - otherwise one card of rows. A row: the phrase in curly quotes (13 medium ink, one line), under it
     `ArrowTurn` 9 semibold and the text (11.5 secondary, at most 2 lines, tail truncation; "Pastes nothing" when
     the text is empty, as it may be); trailing Edit (`Pencil`, "Edit {phrase}") and Delete (`Trash`,
     destructive, "Delete {phrase}"). While any editor is open every row's buttons are disabled (40%).
   - the editor, in place of the row it edits, or as the card's first row for a new macro: padding 14, 10 between
     lines. "When I say" (12 secondary, right-aligned in 76 DIP, 12 gap) + a text field with the placeholder
     "sample sign-off"; "Paste" + a multi-line field (3–6 lines) with the placeholder "The text to paste". Last
     line: the inline message (if any), spacer, Cancel (quiet), Save (regular primary, disabled while there is a
     problem). Return in the phrase field saves; Escape cancels. The phrase field takes focus when the editor
     opens; when it closes (Cancel, Escape or Save), focus goes back to what opened it: Add Macro for a new macro,
     the macro's Edit for one edited. A missing phrase is not pointed out until something has been typed in either
     field.
   The message is what the macro store would refuse about the fields as they stand, checked as they are typed by
   the store itself (ruling A21): Save is enabled exactly when the check passes. Problems: "Enter what you’ll
   say." · "Another macro already uses this phrase." · "Use at most {n} characters for the phrase." · "Use at most
   {n} characters for the text." · "You have {n} macros, the most there can be." · "The macro couldn’t be saved.
   Try again." A failure to write is known only when Save is pressed. A Delete that could not be saved leaves the
   row as it was, with no message (ruling A23).
   Reports `OpenEditor(None | Some(id))`, `EditDraft{phrase, text}`, `Save`, `CloseEditor`, `Delete(id)`.

Modelled on the Mac's `main-macros.png`, `-editing.png`, `-empty.png`.

### 4.7 Dictionary [changed]

Title row: "Dictionary" and, at its trailing end, "5 of 1,000 words" (12 tabular secondary; numbers grouped
for the locale).

1. **Add a word** — a card padded 14, 12 between lines:
   - text field "Word or phrase" filling the line, 8, "Add" (regular primary; disabled while the field is
     empty or there is a problem). Return adds.
   - "Strength" (12 secondary), 10, the preset picker: ×0.5 ×1 ×1.41 ×2 ×2.83 ×4 ×5.66 ×8 (labels: two
     decimals at most, trailing zeros dropped; spoken "Strength 1.41"). New words default to ×1; the picker
     keeps the last choice after an add.
   - "Use in", 10, a pop-up face: "Everywhere", or the chosen apps' names joined as a list ("Notes and
     Terminal"). The menu: "Everywhere" (checked when no app is chosen), and a section "Only in" with each known
     app checkable. There is no "Other App…" in v0 (ruling A22).
   - the inline message, if any: what the dictionary would refuse about the word as typed, checked as it is
     typed by the dictionary store itself (ruling A21); Add is enabled exactly when the check passes and the
     dictionary can be edited. A problem with what was typed shows only once something is typed; a problem
     with the dictionary as a whole always shows. In both cases the field gets the ember edge
     (`main-dictionary-refusing.png`: "1234" → "Include at least one letter.";
     `-needs-model.png`: empty field with the ember edge and "The dictionary can’t be changed until the speech
     model is available.", every control in the card disabled).
2. **Words** — empty: empty state, glyph `Book`, "No words yet", "Add names and terms that get misheard. A
   higher strength pulls harder toward the spelling." Otherwise a card of rows (padding 14 × 8, min 44): the
   word (13 ink, one line, middle truncation), under it chips naming its apps (4 DIP apart, wrapping) if it is
   limited; trailing: the strength as a pop-up face (tabular, "×2", the nearest preset checked), the apps menu as
   a 26 DIP round glyph face (`Globe` when everywhere, `AppCheck` when limited; secondary, ink on hover;
   same menu as above), Delete (`Trash`, destructive, "Delete {word}"). Without the model, everything is
   disabled (on the Mac snapshot only the delete glyphs look dimmed; the menus do not visibly dim — Windows dims
   all of them to 45%).
3. **Never suggested** **[out]** (correction suggestions are out). The ignore list in `dictionary.json` is kept
   untouched by every edit.
4. Sounds-like spellings (field, row line, ear button, editor) **[out]** (Labs is out).

Apps on Windows [changed]: an app is identified by its executable's file name, folded as the dictionary's
contract says (ruling W7), with its display name for the chips. The apps offered are those that were in front
when a dictation began during this run of the app, newest first, without repeats, at most 32, plus every app a
word already names (ruling A15); they are kept in memory only. There is no "Other App…" and no picker (ruling
A22): choosing an executable would need a system file dialog and a rule for naming an app from a file, neither
of which could be tried without Windows. To limit a word to an app, dictate into the app once, then choose it.

Problems (words only, never quoting the word): "Enter a word or phrase." · "Use at most {n} words." · "Use at
most {n} characters." · "Include at least one letter." · "This has characters the speech model can’t
write." · "The dictionary is full ({n} words)." · "Words can be limited to at most {n} apps." · "The
dictionary can’t be changed until the speech model is available." · "The dictionary couldn’t be saved.
Nothing was changed."

A change to a word that could not be saved, or a Delete, leaves the row as it was; the only message for a
failed write is the add card's (ruling A23).

Reports: `EditDraft(text)`, `SetDraftStrength(preset)`, `SetDraftApps(apps)`, `Add`, `SetStrength(word,
preset)`, `SetApps(word, apps)`, `Delete(word)`.

### 4.8 Run Log [changed]

Title row: "Run Log" and "Clear All…" (quiet, destructive coral) at its trailing end, hidden (not just
disabled) when there are no entries.

- **Off**: empty state, glyph `HistoryOff`, "The Run Log is off", "Dictations are not kept. Turn it on to keep
  the last 20, with their audio, on this PC." [changed: Mac], "Turn On" (regular primary) → `TurnOnRunLog`.
- **Empty**: glyph `History`, "No dictations yet", "Each dictation appears here with its audio, so you can play
  it, copy it, or transcribe it again."
- **Entries** (newest first, at most 20): one card, hairlines inset 54 (14 + 28 + 12). Row padding 14 × 11,
  top-aligned, 12 apart:
  - Play/Stop: island icon button 28 (`Play` nudged 1 DIP right; `Stop` while playing). Names "Play" / "Stop",
    description "The recording of this dictation". Reports `Play(id)` / `StopPlayback`.
  - Words: the inserted text (13 ink, at most 3 lines, selectable); or, for a command alone, `Return` 11
    semibold secondary + the heard words in curly quotes (13 italic secondary, one line) + "Only a command,
    nothing pasted" (11.5 secondary); or "No text" (13 italic secondary).
  - Details, 5 DIP under (11.5 secondary, one line): time · outcome · duration, with " · " separators. Time
    (ruling U1, a pure formatter of `sorello-ui`'s own, English only, given the current time and the local
    offset): "Just now" (< 1 min, or any time after now), "{n} min ago" (< 1 h), the time on the 12-hour clock on
    the same local day ("3:30 PM"), "Yesterday, {time}", the weekday two to six days before ("Monday, 3:30 PM"),
    else "{Mon d}, {time}" ("Nov 2, 3:30 PM"). The local offset is the one in effect now, read each time a window
    comes forward, so an entry from the other side of a daylight-saving change shows an hour off; with no offset
    read, times are in UTC (ruling A17). Outcome: "Pasted", "Left on the clipboard", "Couldn’t paste",
    "Couldn’t transcribe" (the last two with a 7 DIP ember warning before them), or "Enter pressed" [changed:
    the Mac's "Return pressed"] for a command alone that went through. Duration "0:03" tabular.
  - While transcribed again: the details become an indeterminate glacier bar 80 wide + "Transcribing again…",
    and the actions are disabled.
  - Actions, 2 DIP apart: Transcribe again (`Retry`, description "Replaces the text. Nothing is pasted."),
    Copy (`Copy`, becomes `Check` for 1.4 s after a click, name "Copied"; disabled when there are no words),
    Delete (`Trash`, destructive). Tooltips: "Transcribe again", "Copy", "Delete".
- **Clear All…** [changed]: the Mac shows a system confirmation sheet. Windows: an in-window dialog drawn by
  `sorello-ui` over a black 50% scrim: a card (radius 12, padding 20, at most 360 wide) with the title "Clear
  the Run Log?" (15 semibold), the sentence "Every dictation and its audio are deleted from this PC. This can’t
  be undone." (12 secondary), and Cancel (quiet) and "Clear All" (primary regular with coral words) at the
  bottom right. Escape cancels; when the dialog closes, focus goes back to the Clear All… button. Whether the
  dialog is open is part of the value (`confirming_clear`). Reports
  `AskClearAll`, `ConfirmClearAll`, `DismissClearAll`.

The Mac's snapshots: `main-runlog.png` (one entry of every kind: playing, command only, left on clipboard,
transcription failed, transcribing again, nine days old), `-empty`, `-off`. Windows' are in section 8.

### 4.9 About [changed]

- An emblem card (card colour, radius 12, padding 20, 6 DIP between lines): the mark emblem (scale 1) with 12
  DIP extra under it, the app's name in display 40, the version line in 13 tabular secondary, selectable. Name
  and version are read from the build, never written in code. A Windows build has no build number in v0 (the
  version resource's fourth part is 0), so the line is "Version 0.0.1"; a build that has a number shows it in
  brackets, as the Mac does: "Version 0.0.1 (7)" (ruling A14).
- **Privacy**: one row, glyph `EyeOff` in *ink*, title "Nothing you say leaves this PC." [changed], detail
  "Speech is recognised here, and the Run Log, the dictionary and your settings stay here. Sorello connects to
  the network only to download its speech model." [changed: Mac says "its models", and a build that updates
  adds "and to check for a newer version of itself" — out].
- **Speech model**: the model's notice row: its title, a line saying what the notice holds, trailing "View"
  (compact primary, name "View {title}"). The model's notices are the publisher's own `NOTICE` and `LICENSE`
  (ruling M5).
- **Acknowledgements**: one row per section of `windows/ThirdPartyNotices.md`, same shape. Mac rows: Urbanist;
  Permission card **[out]**; Voice isolation models **[out]**. Windows rows: one per section of the notices file
  (Urbanist, the UI framework and the crates it brings, and so on). The line under each row, a few words saying
  what the section holds, is the notices' content, not the interface's words: it lives with the code that reads
  the notices file, in `sorello-app`, keyed by the file's section titles (ruling A26). Footnote: the copyright
  line, if the build has one.
- **Viewing a notice** (ruling A14). The notices file is compiled into the executable and cut by its own sections,
  so the app and the file beside it cannot disagree; nothing is opened in another program. View reports
  `ShowNotice(id)`; the app answers with the notice's whole text in the value (`shown`), and the window shows it in
  a dialog over the whole main window, the Run Log's dialog's frame at most 680 wide: the notice's title, its text
  in a region that scrolls and takes keyboard focus (arrows, Page Up and Down, Home and End move through it), and
  Close. Close, Escape and leaving About each report `CloseNotice`; the dialog stays until the app's next value has
  no notice. While it shows, Tab stays inside it and what is behind it is hidden from screen readers; when it
  closes, focus goes back to the View that opened it, whether it was clicked or pressed from the keyboard. The text
  is Markdown shown as written in the document face (the UI framework's embedded monospace), except that a fence's
  line is not shown and a heading's line shows its words as a heading (semibold, ink, and a heading to a screen
  reader). It is cut once, when the value is made, into blocks of at most 24 lines at its blank lines and headings,
  and only the blocks near the view are laid out, so the longest notice (about 420 KB, 8,161 lines) opens in about
  the time the shortest does.

### 4.10 Minimum size

Every section drawn at 780 × 520 with the problems status must clip nothing (`main-minimum-*.png`): rows wrap
their details, the column narrows to 527, the page scrolls.

---

## 5. Setup [changed]

One window, 600 × 620 DIP, not resizable, the same size at every step; Windows: dark title bar "Sorello
Setup", close and minimise, no maximise; draggable by its title bar (the Mac's is draggable by its background).

**Steps** [changed]: Mac: welcome, model (only when the model is absent as setup opens, or setup is brought to
it), microphone, Accessibility, shortcut, test. Windows: welcome, model (same rule), **microphone only when
access is blocked as setup opens** (same kind of rule as the model's; Windows has nothing to ask otherwise),
shortcut, test. Accessibility **[out]**. A setup's steps are decided as it opens, from what is known then, and kept
until it is finished: a model the app does not have counts as absent though it is still being looked for, and a
model that arrives while setup is open does not take its step away.

**Chrome**: the progress pips centred 18 DIP from the top: one capsule per step, 6 DIP apart, 6 × 6; the
current one 22 × 6 white, past ones white 50%, future white 20%; they move on the body spring. Accessible as
"Setup", value "Step 2 of 5". The step's content fills the middle. The button row (padding 24 × 20): "Back"
(quiet, `Back` glyph) when there is a previous step, spacer, the secondary button (quiet) if any, the primary
(large). The primary answers Enter, except on the test step (a dictation ending "press enter" posts Return into
the test field and must not close setup). Changing step: the new step slides in from 24 DIP right while fading
in, the old leaves 24 DIP left while fading out, on a spring (0.3, 0.9); with animations off a 0.15 s fade.

**Step layout**: centred column at most 440 wide, padded 32 at the sides: glyph 34 light ink in a 44 high box,
18; title in display 32; 10; one line 14 secondary centred, wrapping; 28; the step's content.

| Step | Glyph | Title | Line | Content | Buttons (primary / secondary) |
|---|---|---|---|---|---|
| welcome | — | — | — | mark emblem ×1.4, 30, the app's name in display 52, 30, a card (radius 16, padding 18 × 12) of three promises side by side, each a glyph 18 ink over 11.5 medium secondary words: `Laptop` "On this PC" [changed: "On this Mac"], `EyeOff` "Nothing sent", `Lock` "Kept only here" | Get Started |
| model | `Download` | Speech model | while the model is not on the PC or is damaged: "A one-time download of 106 MB. Nothing you say leaves this PC." [changed; the size is the pin's, ruling U15]; once it is on the PC: "Nothing you say leaves this PC." | not started: nothing; downloading: glacier bar (at most 280) and "62 MB of 106 MB" (11.5 tabular secondary) 10 under it; download failed: inline message with the reason; damaged (ruling A19): inline message "A speech model file is damaged. Downloading it again repairs it."; could not load or stopped (ruling A31): inline message with the reason, in General's words; ready or preparing: aurora `Check` + "The speech model is on this PC." [changed] (12.5 medium ink) | not started or damaged: Download / Not Now; download failed: Try Again / Not Now; could not load or stopped: Retry / Not Now; downloading, ready or preparing: Continue. The step is not done while the model is damaged, could not load or stopped (ruling A31) |
| microphone (blocked only) | `Mic` | Allow the microphone | "It listens only while you hold the shortcut, and the sound never leaves this PC." [changed] | a card with the microphone row (state only, no button): blocked "Off in Windows privacy settings, so nothing can be heard." | blocked: Open Settings / Not Now; allowed (after the user fixed it): Continue |
| shortcut | `Keyboard` | Choose your shortcut | Mac: "Hold it to talk and let go to paste. Tap it twice to talk hands-free, and once more to finish. fn works on every Mac keyboard." → Windows: drop the last sentence | a card with the Hold to Talk recorder row; the fn note **[out]** | Continue |
| test | `TextCursor` | Try it | "Hold {Hold to Talk inline} and say something. Your words appear here." | the test field (multi-line 4–6 lines, 15 regular, padding 14, radius 12, pill fill, edge 0.5, white 60% 1 DIP while focused; placeholder "Your words appear here"; it takes focus when the step appears, so the dictation lands there by the ordinary paste), then 12 below an outcome line (see below) | Done |

Test outcome line:
- model downloading: preparing indicator (7) + "The speech model is still downloading, 62 MB of 106 MB. Try it
  once it has arrived." (11.5 secondary);
- not downloaded / failed: inline message "The speech model isn’t downloaded yet. Download it to try dictating
  here." + Download (compact primary) at the trailing end;
- model could not load: inline message "The speech model couldn’t be loaded. Trying again usually works."; loaded
  and then stopped: "The speech model stopped unexpectedly. Trying again loads it."; either with Retry (compact
  primary);
- damaged: inline message "A speech model file is damaged. Downloading it again repairs it. 106 MB, from Hugging
  Face." + Download (compact primary);
- preparing: preparing indicator (7) + "The speech model is still preparing. Your words appear as soon as it is
  ready.";
- ready with text in the field: aurora `Check` + "It works. You’re ready." (12.5 medium ink);
- ready and empty: nothing.

Every step can be left without granting anything. Once the download has started the way on is Continue and it
goes on behind the later steps. Setup opens at launch when it was never finished, or when the model was not
installed as the app started (ruling A18); an absent model opens it at the model's step. A launch at sign-in
opens nothing unless setup is needed (ruling W4).

Reports: `SetupNext`, `SetupBack`, `SetupDownload`, `SetupRetryModel`, `SetupOpenMicrophoneSettings`,
`EditTestText(text)`, `SetupFinish`, and the recorder actions for Hold to Talk.

Snapshots: section 8.4.

---

## 6. Out of v0 (not drawn, no value, no action)

Screen notes (General group, shortcuts, notices, ink overlay); Transcribe screen and tray row; Meeting screen
and tray row; Labs (and with it scientific units, sounds-like spellings, Only my voice); updates (General
switch, tray row, About sentence, nightly icon); correction suggestions (General switch and footnote, the
suggestion notice and its actions, Never suggested); Accessibility (General row, setup step, clipboard reason,
status line); "Avoid Bluetooth microphones" and "Recording from …"; the fn note; "No speech model for this Mac
yet"; notice actions; the Dock-specific rules; the iPhone icons; choosing an app for a word with "Other App…"
(ruling A22).

---

## 7. Values in, actions out

### 7.1 Principles

- `sorello-ui` takes plain values and reports actions. It names nothing from `sorello-core`, the engine, the
  model or persistence, holds no thread and does no I/O (ruling U13). `sorello-app` maps both ways.
- Values carry only durable state the app owns, including the drafts the app must validate (dictionary field,
  macro editor, test field) and which dialog is open (the Run Log's confirmation, the notice shown in About).
  Hover, press, focus, scroll position, the transient "Copied" check, menus being open, and animation clocks are
  the UI's own state.
- A text field owns its text while it has focus and reports every change; the value's text is applied to the
  field only when it differs from what the field holds, so the caret never jumps.
- A window's value is replaced whole, and an equal value changes nothing. A control shows the value until it is
  replaced, and each press reports exactly one action: a switch pressed twice before the app answers asks for the
  same thing twice.
- Enums with data, not flags. One source of truth: the state line is computed from `AppStatus` in one place
  (`AppStatus::line`) and read by the sidebar, General, setup and the tray.
- Problems arrive as enums whose message the UI words, so every string of the interface lives in `sorello-ui`
  (section 9). The pill's notices are the one exception: their words are `sorello-core`'s (ruling S8).

### 7.2 The call site (`sorello-app`)

`sorello-app` is the only crate that joins the interface to the session, the engine, storage and the platform
(ruling U13). Each window's value is a pure function of one borrowed view of the app thread's state (`Facts`):
`screens/<section>.rs` has `value(&Facts) -> <Name>Value` and `effects(&Facts, <Name>Action) -> Vec<Effect>`
for each section of the main window, and `setup.rs` and `tray.rs` do the same for setup and the tray menu. The
state line is `status.rs`; the pill's value is `pill.rs`, a pure mapping from the session's `PillContent` to
`PillValue`. What an action asks for is a list of `Effect` values, which the app thread performs in order in one
place, the only code that writes a store, tells the session or the keyboard hook what changed, or asks the shell
to open something. The level of the voice never passes through a value: `LevelFeed` is written by the capture
path and read by the pill each frame.

### 7.3 The types (`sorello-ui`'s public values and actions)

The value and action types as built, without their doc comments (the code's own comments say what each field
means). The handles (`Pill`, `MainWindow`, `SetupWindow`, `NoticeText`) hold private state and are used through
their methods; `windows/ARCHITECTURE.md` lists the crate's whole public surface.

```rust
// ---- The pill ----
pub enum PillValue { Hidden, Listening(Listening), Waiting(Waiting), Notice(Notice) }
pub struct Listening { pub dictation: u64, pub elapsed: f64, pub toggle: bool, pub prompt: bool }
pub enum Waiting { Transcribing, PreparingModel }
pub struct Notice { pub id: u64, pub tone: Tone, pub symbol: NoticeSymbol, pub text: String }
pub enum Tone { Information, Error }
pub enum NoticeSymbol { Hourglass, MicrophoneOff, Warning, NothingHeard, Clipboard, Return }
pub struct Appearance { pub reduce_motion: bool, pub high_contrast: bool }
pub struct PillInput { pub value: PillValue, pub display: Display, pub appearance: Appearance }
pub enum PillEvent { Stop, Cancel, Controls(Controls), AtRest }
pub enum PillKey { Listening(u64), Waiting(Waiting), Notice(u64) }
pub struct Pill { /* private: a handle, see its methods */ }
// ---- Status, shared by the sidebar, General, setup and the tray ----
pub struct AppStatus { pub model: ModelStatus, pub microphone: MicrophoneAccess, pub shortcuts: ShortcutsState }
pub enum ModelStatus { Ready, Preparing, Missing { size: u64, download: Download }, Damaged { size: u64 },
    Failed(ModelProblem) }
pub enum ModelProblem { CouldNotLoad, Stopped }
pub enum Download { NotStarted, Downloading { received: u64 }, Failed(DownloadProblem) }
pub enum DownloadProblem { Connection, Server, Check, Disk }
pub enum MicrophoneAccess { Allowed, Blocked, Unknown }
pub enum ShortcutsState { Working, Unavailable, PausedSecureDesktop, PausedElevatedApp }
pub struct StatusLine { pub text: &'static str, pub indicator: Indicator, pub remedy: Option<Remedy> }
pub enum Indicator { Ready, Preparing, Neutral, Problem }
pub enum Remedy { RetryModel, DownloadModel, OpenMicrophone }
// ---- The main window ----
pub enum Section { General, Shortcuts, Dictionary, Rules, RunLog, About }
pub struct MainValue { pub status: AppStatus, pub general: general::GeneralValue,
    pub shortcuts: shortcuts::ShortcutsValue, pub dictionary: dictionary::DictionaryValue,
    pub rules: rules::RulesValue, pub run_log: run_log::RunLogValue, pub about: about::AboutValue }
pub enum MainAction { General(general::GeneralAction), Shortcuts(shortcuts::ShortcutsAction),
    Dictionary(dictionary::DictionaryAction), Rules(rules::RulesAction), RunLog(run_log::RunLogAction),
    About(about::AboutAction) }
pub struct MainWindow { /* private: a handle, see its methods */ }
// ---- General ----
pub struct GeneralValue { pub model_name: String, pub microphones: Vec<Microphone>,
    pub selected_microphone: Option<MicrophoneId>, pub open_at_sign_in: SignIn, pub restore_clipboard: bool,
    pub keep_run_log: bool }
pub struct Microphone { pub id: MicrophoneId, pub name: String, pub is_default: bool }
pub struct MicrophoneId(pub String);
pub enum SignIn { On, Off, OffInStartupApps, Unavailable }
pub enum GeneralAction { RetryModel, DownloadModel, CancelDownload, OpenMicrophoneSettings, OpenStartupApps,
    SelectMicrophone(Option<MicrophoneId>), SetOpenAtSignIn(bool), SetRestoreClipboard(bool), SetKeepRunLog(bool) }
// ---- Shortcuts ----
pub enum ShortcutKind { HoldToTalk, TapToToggle, PasteAgain }
pub enum Recorder { Idle { keys: Option<KeyCombo>, refusal: Option<Refusal> }, Listening }
pub enum Refusal { Unusable, Escape, TypingKey, Reserved, UsedBy(ShortcutKind) }
pub enum DoubleTap { HandsFree, Prompt, Off }
pub struct ShortcutsValue { pub hold: Recorder, pub toggle: Recorder, pub paste_again: Recorder,
    pub default_hold: KeyCombo, pub double_tap: DoubleTap, pub prompt_tag: String }
pub enum ShortcutsAction { Record(ShortcutKind), CancelRecording(ShortcutKind), Clear(ShortcutKind),
    SetDoubleTap(DoubleTap) }
// ---- Dictionary ----
pub enum StrengthPreset { X0_5, X1, X1_41, X2, X2_83, X4, X5_66, X8 }
pub struct AppLimit { pub id: AppId, pub name: String }
pub struct AppId(pub String);
pub struct WordId(pub String);
pub struct WordRow { pub id: WordId, pub text: String, pub strength: StrengthPreset, pub apps: Vec<AppLimit> }
pub struct WordDraft { pub text: String, pub strength: StrengthPreset, pub apps: Vec<AppId>,
    pub problem: Option<DictionaryProblem> }
pub enum DictionaryProblem { Empty, TooManyWords(usize), TooLong(usize), NoLetter, Unencodable, Full(usize),
    AppsFull(usize), NeedsModel, NotSaved }
pub struct DictionaryValue { pub words: Vec<WordRow>, pub capacity: usize, pub known_apps: Vec<AppLimit>,
    pub draft: WordDraft, pub editable: bool }
pub enum DictionaryAction { EditDraft(String), SetDraftStrength(StrengthPreset), SetDraftApps(Vec<AppId>), Add,
    SetStrength(WordId, StrengthPreset), SetApps(WordId, Vec<AppId>), Delete(WordId) }
// ---- Rules ----
pub struct MacroId(pub u64);
pub struct MacroRow { pub id: MacroId, pub phrase: String, pub text: String }
pub struct MacroEditor { pub editing: Option<MacroId>, pub phrase: String, pub text: String,
    pub problem: Option<MacroProblem> }
pub enum MacroProblem { EmptyPhrase, DuplicatePhrase, PhraseTooLong(usize), TextTooLong(usize), Full(usize),
    NotSaved }
pub struct RulesValue { pub numbers: bool, pub delimiters: bool, pub press_enter: bool, pub macros: Vec<MacroRow>,
    pub editor: Option<MacroEditor> }
pub enum RulesAction { SetNumbers(bool), SetDelimiters(bool), SetPressEnter(bool), OpenEditor(Option<MacroId>),
    EditDraft { phrase: String, text: String }, Save, CloseEditor, Delete(MacroId) }
// ---- Run Log ----
pub struct EntryId(pub u64);
pub enum Outcome { Pasted, LeftOnClipboard, CouldNotPaste, CouldNotTranscribe }
pub enum Words { Text(String), CommandOnly { heard: String }, None }
pub enum Activity { Idle, Playing, Retrying }
pub struct RunLogRow { pub id: EntryId, pub saved_at: i64, pub words: Words, pub outcome: Outcome,
    pub duration_seconds: u32, pub activity: Activity }
pub enum RunLogValue { Off, On { entries: Vec<RunLogRow>, now: i64, utc_offset: i32, confirming_clear: bool } }
pub enum RunLogAction { Play(EntryId), StopPlayback, Retry(EntryId), Copy(EntryId), Delete(EntryId), AskClearAll,
    ConfirmClearAll, DismissClearAll, TurnOn }
// ---- About ----
pub struct NoticeId(pub String);
pub struct NoticeRow { pub id: NoticeId, pub title: String, pub detail: String }
pub struct AboutValue { pub app_name: String, pub version: String, pub build: Option<String>,
    pub copyright: Option<String>, pub model_notice: NoticeRow, pub notices: Vec<NoticeRow>,
    pub shown: Option<ShownNotice> }
pub struct ShownNotice { pub id: NoticeId, pub title: String, pub text: NoticeText }
pub struct NoticeText(Arc<Cut>);
pub enum AboutAction { ShowNotice(NoticeId), CloseNotice }
// ---- Setup ----
pub enum SetupStep { Welcome, Model, Microphone, Shortcut, Test }
pub struct SetupSteps { pub model: bool, pub microphone: bool }
pub struct SetupValue { pub app_name: String, pub steps: SetupSteps, pub step: SetupStep, pub status: AppStatus,
    pub hold: Recorder, pub default_hold: KeyCombo, pub test_text: String }
pub enum SetupAction { Next, Back, Download, RetryModel, OpenMicrophoneSettings, EditTestText(String), Finish,
    RecordShortcut, CancelRecording, ResetShortcut }
pub struct SetupWindow { /* private: a handle, see its methods */ }
// ---- The tray menu ----
pub struct TrayValue { pub app_name: String, pub status: AppStatus, pub hold: Option<KeyCombo>,
    pub toggle: Option<KeyCombo>, pub paste_again: Option<KeyCombo>, pub has_last_dictation: bool }
pub enum TrayCommand { Remedy(Remedy), OpenShortcuts, CopyLastDictation, OpenDictionary, OpenRunLog, OpenSettings,
    Quit }
pub enum TrayRow { State(&'static str), Command { command: TrayCommand, title: String, keys: Option<String>,
    enabled: bool }, Heading(&'static str), Separator }
```

Notes on the choices:

- `Recorder` makes "listening with a refusal" or "listening with keys shown" unrepresentable; the Mac's struct
  allowed both. Hold to Talk always has keys (ruling F5); that stays the app's invariant, not a type's, so one
  `Recorder` serves all three actions.
- `RunLogValue::Off` cannot carry entries; the Mac's `isEnabled: false` with items could.
- `StrengthPreset` replaces a free number: the screen only ever offers presets, and a stored strength that is not
  a preset is shown as its nearest, as on the Mac.
- `ModelStatus::Missing` keeps the download inside the model's state: one source of truth for the state line,
  General, setup and the test step. Its `size` is the pin's (ruling U15).
- `SignIn` has the four states Windows can be in (ruling U18), and `ShortcutsState` the keyboard hook's.
- The values hold strings the app knows (names, the tag, a notice's text) and enums for everything the UI words.

---

## 8. The snapshot list

The snapshots executable (`sorello-snapshots`, a developer executable that is never packaged) renders each scene
to `<out>/<name>.png` through the UI framework's own renderer, off screen on a Mac, and the tray menu's rows as
`<out>/menu-<state>.txt`. `--list` prints the names, `--only PREFIX` renders some, `--out DIR` says where (by
default `build/windows-snapshots`, which Git ignores). Names are lowercase words joined by hyphens, most general
first, as the Mac's. Every scene is fixed: no clock, monitor or user setting enters
it, and animation clocks are held. All windows and the pill are dark; "light" appears only for the tray icon. Two
runs on the same Mac give byte-identical images; across machines or graphics processors that has not been
established, so compare by eye. To compare with the Mac, `make snapshots` at the repository's root writes the Mac's
set to `build/snapshots`; the names match where a state exists on both (the Mac's `pill-none-*` is Windows'
`pill-bottom-*`; its `pill-island-*` has no Windows counterpart).

Sample data: the Mac's samples (`Sources/SorelloUI/Screens/Samples.swift`), with Windows' keys and devices; the
model `kea-b-0.1` at the pin's size.

### 8.1 The pill

Two monitors, 1920 × 1080 DIP at scale 2, each cropped to 600 × 184 DIP round the top middle over the Mac's dusk
wallpaper: `bottom` (taskbar at the bottom, work area from the top edge) and `top` (a 48 DIP taskbar band at the
top). Each state is rendered on each monitor as `pill-<monitor>-<state>`. The states: `animations-off-listening`,
`animations-off-waiting`, `contrast-listening`, `contrast-notice`, `listening-prompt`, `listening-silent`,
`listening-speaking`, `listening-ten-minutes`, `listening-toggle`, `notice-clipboard`, `notice-elevated`,
`notice-error`, `notice-information`, `waiting`, `waiting-preparing`.

Plus, per monitor: `pill-<monitor>-contact-sheet` (every state, two columns, captions); `pill-<monitor>-drop`
(Hold down, Hold up, Toggle down, Toggle up at a row of moments through the drop). On the `bottom` monitor,
`pill-bottom-toggle-at-<scale>` (the toggle state laid out and drawn at 1x, 1.25x and 1.5x, each physical pixel
shown as a block) so fractional scales can be judged. And one narrow case, `pill-narrow-notice-long`, on a
640 × 480 DIP monitor at scale 1, where the card reaches its maximum and the line is truncated.

### 8.2 The tray

The mark and the tray icon: `mark-tray-dark`, `mark-tray-dark-every-size`, `mark-tray-dark-magnified`,
`mark-tray-light`, `mark-tray-light-every-size`, `mark-tray-light-magnified`, `mark-tray-weights`. The tray icon is
drawn at every size Windows uses, on a dark taskbar (`#202020`) and a light one (`#F3F3F3`), and magnified;
`mark-tray-weights` shows four dot weights side by side (1, 1.12, 1.3, 1.5; ruling U19 chose 1.12).

The tray menu's rows, one text file each: `menu-microphone-blocked`, `menu-model-damaged`,
`menu-model-downloading`, `menu-model-failed`, `menu-model-not-downloaded`, `menu-model-stopped`,
`menu-no-last-dictation`, `menu-preparing`, `menu-ready`, `menu-shortcuts-paused`.

### 8.3 The main window

At 880 DIP wide and scale 2, as tall as the screen's last card plus 28: `main-about`, `main-about-notice`,
`main-about-notice-longest`, `main-about-notice-longest-middle`, `main-dictionary`, `main-dictionary-empty`,
`main-dictionary-full`, `main-dictionary-needs-model`, `main-dictionary-refusing`, `main-general`,
`main-general-at-1.5x`, `main-general-at-1x`, `main-general-damaged`, `main-general-download-failed`,
`main-general-download-full-disk`, `main-general-downloading`, `main-general-microphone-chosen`,
`main-general-not-downloaded`, `main-general-preparing`, `main-general-problems`,
`main-general-sign-in-startup-apps`, `main-general-stopped`, `main-general-switches-off`, `main-rules`,
`main-rules-duplicate`, `main-rules-editing`, `main-rules-empty`, `main-rules-full`, `main-rules-new`,
`main-rules-switches-off`, `main-runlog`, `main-runlog-confirm-clear`, `main-runlog-empty`, `main-runlog-off`,
`main-shortcuts`, `main-shortcuts-off`, `main-shortcuts-prompt`, `main-shortcuts-recording`,
`main-shortcuts-reserved`.

Each section at the least size, 780 × 520, with the problems status: `main-minimum-about`,
`main-minimum-about-notice`, `main-minimum-dictionary`, `main-minimum-general`, `main-minimum-rules`,
`main-minimum-runlog`, `main-minimum-shortcuts`.

### 8.4 Setup and the components

Setup, 600 × 620 DIP at scale 2: `setup-microphone-allowed`, `setup-microphone-blocked`, `setup-model`,
`setup-model-could-not-load`, `setup-model-damaged`, `setup-model-done`, `setup-model-downloading`,
`setup-model-failed`, `setup-model-failed-disk`, `setup-model-stopped`, `setup-shortcut`, `setup-shortcut-longest`,
`setup-shortcut-recording`, `setup-shortcut-refused`, `setup-test`, `setup-test-damaged`, `setup-test-done`,
`setup-test-downloading`, `setup-test-failed`, `setup-test-full`, `setup-test-not-downloaded`,
`setup-test-preparing`, `setup-test-stopped`, `setup-welcome`, `setup-welcome-every-step`.

The shared components, each in its states: `components-chips`, `components-dialog`, `components-key-caps`,
`components-presets`, `components-recorders`, `components-text-fields`.

---

## 9. Every string

Every user-visible string in v0, with the Mac's wording and Windows's where it differs. `{x}` is a value.
Strings of out-of-v0 features are not listed (section 6). Accessible names and descriptions are included;
they are user-visible to screen reader users. Every one of them is in `sorello-ui/src/strings/`, one file per part
of the app, so a translation is added in one place; the pill's notices are `sorello-core`'s (2.4). Where this
table and those files differ, the files are right.

| Where | Mac | Windows |
|---|---|---|
| Pill · wait | Preparing model | |
| Pill · a11y | Stop dictation · Cancel dictation | + Listening · Transcribing (the pill's state) |
| Pill · notices | see 2.4 | see 2.4 |
| Pill · time | m:ss, e.g. 0:12 | |
| Status line | Ready · Preparing model · Downloading speech model · Speech model unavailable · Speech model not downloaded · Microphone access needed · Shortcuts paused for a password field | Ready · Preparing model · Downloading speech model · Speech model unavailable · Speech model stopped · Speech model damaged · Speech model not downloaded · Microphone access needed · Shortcuts aren’t working · Shortcuts paused for a password prompt · Shortcuts paused for an admin app |
| Status line | No speech model for this Mac yet · Accessibility access needed | [out] |
| Remedy | Retry · Download… · Fix… | |
| Remedy · a11y | Loads the speech model again · Opens the General screen to download the speech model · Opens the General screen to manage microphone access | The tray's rows carry no descriptions. General's and setup's Retry: Loads the speech model again |
| Tray | Shortcuts · Hold to Talk · Tap to Toggle · Paste Again · Not set · Copy Last Dictation · Dictionary · Run Log · Settings… · Quit {app} | |
| Tray · keys | fn · ⌃⌥Space · ⌘, · ⌘Q | Right Ctrl · Ctrl+Alt+Space · (no key equivalents) |
| Tray · a11y | {action}, {keys spoken} | |
| Tray · tooltip | — | {app} |
| Sidebar | General · Shortcuts · Dictionary · Macros · Run Log · About | General · Shortcuts · Dictionary · Rules · Run Log · About |
| Sidebar · a11y | Sections | |
| Group titles | Speech model · Permissions · Input · Text · App · Dictation · Double tap · Add a word · Words · Privacy · Acknowledgements | + Macros (on Rules) |
| Model row · a11y | Speech model; Ready. {detail} · Preparing. {detail} · Unavailable. {reason} · Downloading. {detail} | No composed string: a screen reader reads the row's title, its detail and its trailing state or buttons as drawn |
| Model detail | On this Mac, on the Neural Engine. · On this Mac, on its processor. | On this PC, on its processor. |
| Model detail | The first time on a Mac can take a few minutes. You can dictate meanwhile. | [out] |
| Model detail | Loading takes a moment each time the app opens. You can dictate meanwhile. | |
| Model detail | The speech model couldn’t be loaded. Trying again usually works. | |
| Model detail | A speech model file is damaged. Reinstalling the app repairs it. | A speech model file is damaged. Downloading it again repairs it. {size}, from Hugging Face. |
| Model detail | — | The speech model stopped unexpectedly. Trying again loads it. |
| Model detail | Not downloaded yet. {size}, from Hugging Face. · {a} MB of {b} MB · {n} MB | |
| Download problems | The connection dropped. Try again when you’re online. · Hugging Face didn’t provide the model. Try again later. · The download didn’t pass its check. Try again. · There isn’t enough free space. The model needs {size}. | |
| Model trailing | Ready · Preparing · Retry · Download · Cancel · Try Again | |
| Download · a11y | Downloads the speech model from Hugging Face · Stops the download. Starting it again goes on from here. · Downloads the speech model again, from where it stopped | |
| Microphone permission | Microphone · Allowed · Not asked yet · Not allowed · Allow… · Open System Settings · Off in System Settings, so nothing can be heard. · {title} permission | Microphone · Allowed · Not checked yet · Not allowed · Open Settings · Off in Windows privacy settings, so nothing can be heard. · {title} permission |
| Input | Microphone · Default · System default · System default ({name}) | |
| Switches | Open at login · Restore the clipboard · Keep a Run Log · Numbers as digits · Spoken quotes and brackets · Say “press enter” to send | Open at sign-in · (rest same) |
| Open at sign-in, unavailable | — | Turned off in Windows Settings, under Startup apps. · Open Settings · Opens Startup apps in Windows Settings (a11y) · Windows didn’t let Sorello change this. |
| Recorder | Hold to Talk · Tap to Toggle · Paste Again · Press keys… · Not set | |
| Recorder · a11y | {kind} shortcut · Recording. Press the new keys. · Cancels recording · Records a new shortcut · Clear {kind} shortcut · Use fn for {kind} | (same) · Use {default} for {kind} |
| Refusals | Press a key with modifiers, or modifier keys alone. · Escape cancels a dictation, so it can’t be a shortcut. · {kind} already uses these keys. | |
| Refusals | Add a modifier such as ⌃ or ⌥. A key that types can’t be a shortcut alone. | Add a modifier such as Ctrl or Alt. A key that types can’t be a shortcut alone. |
| Refusals | — | Windows keeps these keys for itself. |
| Key names | fn ⌃ ⌥ ⇧ ⌘ · left · right · spoken Function, Control, Option, Shift, Command, Left {m}, Right {m} | Win Ctrl Alt Shift · left · right · spoken Windows, Control, Alt, Shift, Left {m}, Right {m} |
| Double tap | Double-tap Hold to Talk · Dictate hands-free · Start a prompt · Do nothing · Tag · Tag: {tag} | |
| Double tap · a11y | Tap Hold to Talk twice to start. Tap it once more to stop and paste. · Tap Hold to Talk, then hold it as you speak. The text starts with a tag, so an AI agent knows it was dictated. · Tapping Hold to Talk twice does nothing. | |
| Dictionary | {n} of {cap} words · Word or phrase · Add · Strength · Use in · Everywhere · Only in · Other App… · Apps · Strength {x} · ×{x} · Only in {apps} · Delete {word} · No words yet · Add names and terms that get misheard. A higher strength pulls harder toward the spelling. | the same without Other App… (ruling A22) |
| Dictionary problems | Enter a word or phrase. · Use at most {n} words. · Use at most {n} characters. · Include at least one letter. · This has characters the speech model can’t write. · The dictionary is full ({n} words). · Words can be limited to at most {n} apps. · The dictionary can’t be changed until the speech model is available. · The dictionary couldn’t be saved. Nothing was changed. | |
| Macros | Macros (title) · Add Macro · No macros yet · A macro turns a short phrase, said by itself, into text you use often: an address, a sign-off, a snippet. · Pastes nothing · Edit {phrase} · Delete {phrase} · When I say · sample sign-off (placeholder) · Paste · The text to paste · Text to paste (a11y) · Cancel · Save | Rules (title); rest same |
| Macro problems | Enter what you’ll say. · Another macro already uses this phrase. · Keep the phrase under {n} characters. · Keep the text under {n} characters. · The macro couldn’t be saved. Try again. | Enter what you’ll say. · Another macro already uses this phrase. · Use at most {n} characters for the phrase. · Use at most {n} characters for the text. · You have {n} macros, the most there can be. · The macro couldn’t be saved. Try again. |
| Run Log | Run Log · Clear All… · The Run Log is off · Turn On · No dictations yet · Each dictation appears here with its audio, so you can play it, copy it, or transcribe it again. · No text · Only a command, nothing pasted · Transcribing again… · Play · Stop · The recording of this dictation · Transcribe again · Replaces the text. Nothing is pasted. · Copy · Copied · Delete · {d} long | |
| Run Log | Dictations are not kept. Turn it on to keep the last 20, with their audio, on this Mac. | …on this PC. |
| Run Log outcomes | Pasted · Left on the clipboard · Couldn’t paste · Couldn’t transcribe · Return pressed | Pasted · Left on the clipboard · Couldn’t paste · Couldn’t transcribe · Enter pressed |
| Run Log times | Just now · {n} min ago · Yesterday, {time} · {day}, {time} | Just now · {n} min ago · {h:mm} AM/PM · Yesterday, {time} · {weekday}, {time} · {Mon d}, {time} (English only, ruling U1) |
| Clear dialog | Clear the Run Log? · Clear All · Every dictation and its audio are deleted from this Mac. This can’t be undone. | …from this PC. … + Cancel |
| About | Version {v} ({b}) · View · View {title} | Version {v} · Version {v} ({b}) (ruling A14) · View · View {title} · Close · {title}, full text (a11y) |
| About | Nothing you say leaves this Mac. | Nothing you say leaves this PC. |
| About | Speech is recognised here, and the Run Log, the dictionary and your settings stay here. {app} connects to the network only to download its models. | …only to download its speech model. |
| Setup chrome | Back · Setup · Step {n} of {m} · Continue · Not Now · Get Started · Done | |
| Setup window title | — (hidden) | Sorello Setup |
| Welcome | On this Mac · Nothing sent · Kept only here | On this PC · Nothing sent · Kept only here · On this PC. Nothing sent. Kept only here. (a11y) |
| Model step | Speech model · A one-time download of {size}. Nothing you say leaves this Mac. · Download · Try Again · The speech model is on this Mac. · Downloading the speech model (a11y) | …leaves this PC. · …is on this PC. · Nothing you say leaves this PC. · A speech model file is damaged. Downloading it again repairs it. |
| Microphone step | Allow the microphone · It listens only while you hold the shortcut, and the sound never leaves this Mac. · Allow Microphone · Open System Settings | Allow the microphone · …never leaves this PC. · (no Allow) · Open Settings |
| Accessibility step | all | [out] |
| Shortcut step | Choose your shortcut · Hold it to talk and let go to paste. Tap it twice to talk hands-free, and once more to finish. fn works on every Mac keyboard. | Choose your shortcut · Hold it to talk and let go to paste. Tap it twice to talk hands-free, and once more to finish. |
| Test step | Try it · Hold {keys} and say something. Your words appear here. · Your words appear here · Test field (a11y) · It works. You’re ready. · The speech model is still preparing. Your words appear as soon as it is ready. · The speech model is still downloading, {a} MB of {b} MB. Try it once it has arrived. · The speech model isn’t downloaded yet. Download it to try dictating here. · Download · Retry | + The speech model couldn’t be loaded. Trying again usually works. · The speech model stopped unexpectedly. Trying again loads it. · A speech model file is damaged. Downloading it again repairs it. {size}, from Hugging Face. |
| Main window title | — (hidden) | Sorello |

---

## 10. Decisions this rests on

The questions this specification once left open, and how each was settled. The rulings are in the appendix of
`windows/ARCHITECTURE.md`.

- **Body face** (ruling U9). Inter, which the UI framework embeds, on Windows as in the snapshots, so a picture
  made on the Mac shows what Windows draws. Display text is Urbanist Medium from `Resources/Fonts`. No font is
  added to the repository.
- **Glyphs** (ruling U10). The UI framework kit's glyphs where it has one; vector outlines of `sorello-ui`'s own
  for the rest. No icon set is added. Segoe Fluent Icons could not render in snapshots made on a Mac and is
  licensed for Windows only.
- **Title bar.** The system's title bar in its dark style (4.1), not a custom-drawn caption.
- **Icons** (rulings U4, U19). The executable's icon is Sorello's existing mark, made into an `.ico` from the
  artwork already in the repository; no new artwork. The tray icon draws the mark at weight 1.12 (3.1).
- **Pop-up menus.** Windows' own, in its dark style, opened through the UI framework (1.4). They follow the
  system, as the Mac's do.
- **The tray** (ruling U8). The UI framework's tray, wired in `sorello-app`; `sorello-ui` gives it rows
  (`TrayValue::rows`) and the icon's pixels. The state line's row carries words, not an indicator bitmap.
- **Default Hold to Talk** (ruling W13, provisional). Left Ctrl and Left Windows held together.
- **A damaged model.** On the Mac it means a bundled file is wrong ("Reinstall the app"). On Windows the model is
  downloaded and checked by SHA-256, so the remedy is to download it again, and the words say so (2.4, 4.4).
- **The elevated target** (ruling W9). A reason of its own, with its own line (2.4).
- **Contrast themes.** v0 applies only the Mac's increased-contrast treatment (a full-DIP edge, secondary ink in
  the pill at 80%). Honouring a Windows contrast theme's own colours would break the always-dark look; it is not
  in v0.
- **Choosing an app for a word** (rulings A15, A22). Only the apps already seen; no picker (4.7).
- **Viewing a notice** (ruling A14). In a dialog inside the main window (4.9); nothing is opened in another
  program.
- **Run Log times** (rulings U1, A17). A small pure formatter of `sorello-ui`'s own, English only, given the
  current time and the local offset (4.8).
- **Microphone "unknown"** (ruling A2). Windows says whether a desktop app may use the microphone only when the
  device is opened, so "unknown" exists until the first capture.
- **The pill's motion** (ruling U5). A pure value in `sorello-design` (`PillMotion`): told what the pill should
  show, it answers, for any moment, one whole frame to draw. `sorello-ui` draws that frame and holds no motion of
  its own, so every rule of the motion is tested on the Mac.
- **If the pill cannot be shown** (ruling U12). If the overlay cannot be made on the graphics processor (no
  Direct3D 12 with DirectComposition), the pill's windows are made again on the UI framework's CPU renderer; if
  that fails too, dictation still works and the tray icon is the only sign of it.

---

## 11. How the interface is built on Rune

Rune is the UI framework: the windows, the overlays the pill is drawn in, the tray and the rule that a second
launch brings the first one's main window forward are all Rune's (ruling U8). Launch at sign-in is not Rune's but
`sorello-win-shell`'s, and Rune's own global-shortcut hook is not used, because it runs on the UI thread.
`sorello-ui` holds views and their values and nothing else; `sorello-app` holds Rune's `App`, the overlays, the
tray and every handle, and no `sorello-win-*` crate depends on Rune (ruling U13).

**A screen** is one file, `screens/<name>.rs`, built the same way for every section:

1. A value, `<Name>Value`: plain data, `Clone + PartialEq + Debug`, everything the screen shows that the app owns,
   drafts included.
2. Actions, `<Name>Action`: one variant per thing the user can do there. `MainAction` has a variant per screen.
3. Local state for what only the open window cares about (text being typed, which row is hovered). Nothing the
   app must know.
4. A view built from `components` (`page`, `Group`, `card`, `Row`, the controls), never from the kit directly
   and never redrawn locally, so the screens come out alike.
5. Keys: every element a test or a screen reader needs is keyed `"<page>/<thing>"` (`general/model/retry`); Rune
   makes the key the element's UI Automation id.
6. Handlers that report one action or change local state, and never change the value.
7. Strings in `strings/<name>.rs`, with curly apostrophes and quotes, never in the view.
8. Menus opened from a `menu_face` through Rune's pop-up menu, which on Windows is `TrackPopupMenuEx` in the
   window's dark style.

**The pill** is drawn in one overlay window that lets every click through and covers the top strip of the work
area: the work area's full width and 96 DIP from its top (`window_rect`, `WINDOW_HEIGHT`). It never moves while
the pill is on one monitor, so nothing is drawn a frame late in a window that is still moving; a test holds that
everything the pill draws lies inside it. `Pill` holds `sorello-design`'s `PillMotion` and draws exactly its
frame for the moment. Each frame it reads the level feed (a voice that has stopped arriving for half a second,
`STALE_AFTER`, reads as silence, as on the Mac), re-shows the form when the time gains a digit, reports its
controls' places when they change and that it is at rest once it is, and asks for the next frame only while
something moves. It paints dots and outlines as polygons, not as element boxes, which the framework would move onto
whole pixels: the outline is the silhouette in the edge colour with the silhouette eroded by the edge's width over
it in the pill colour, so exactly the edge's width shows inside, as on the Mac.

**The pill's controls** (ruling U11) are two more overlays, one each for Stop and Cancel, exactly the control's
size, that take clicks without taking focus and are never focusable. Each draws an all-but-transparent button
(alpha 1/255, because a layered window lets an alpha-0 pixel's click through), named "Stop dictation" and "Cancel
dictation". The app places each on the rectangle the pill last reported, and hides it when there is none. The UI
framework's region input, which installs a global mouse hook, is not used.

**Tests** (`cargo test -p sorello-ui`) need no graphics processor: Rune lays out and routes input without a
screen. They use only the public interface and read what a user or a screen reader can observe: the reported
actions, the accessibility tree read as text, and the frame the pill draws. **Snapshots** (section 8) render the
same views through Rune's own renderer into an off-screen target.

Whether any of this behaves on Windows as it does on the Mac (the overlays' transparency and click-through, the
dark menus, the tray, the title bar's colour, the fonts' rendering) has not been seen: `windows/VERIFICATION.md`
lists what to look at.
