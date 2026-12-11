//! The pieces every screen is made of (ui.md, 1.4). A screen builds its page from these and from Rune's `row`,
//! `col` and `text` for arrangement only; a new kind of control is added here, not inside a screen, so the next
//! screen can use it too.
//!
//! - [`page`], [`Group`], [`card`], [`Row`]: the page, its card groups, cards and rows.
//! - [`switch`], [`Button`], [`IconButton`], [`menu_face`]: the controls.
//! - [`indicator`], [`status_label`], [`status_line`], [`glacier_bar`], [`inline_message`], [`empty_state`]: what
//!   shows a state.

mod chip;
mod controls;
mod dialog;
mod feedback;
mod key_caps;
mod layout;
mod mark;
mod preset;
mod text_field;

pub use chip::{chip, removable_chip};
pub use controls::{Button, ButtonKind, ButtonSize, IconButton, island, menu_face, switch, words};
pub use dialog::{dialog, document_dialog};
pub use feedback::{
    empty_state, glacier_bar, indicator, inline_message, status_label, status_label_styled,
    status_line,
};
pub use key_caps::{CapSize, RecorderClear, key_caps, recorder_row};
pub use layout::{Group, Inset, Row, card, page};
pub use mark::{mark, mark_emblem, mark_pixels};
pub use preset::preset_picker;
pub use text_field::{FieldText, TextField};
