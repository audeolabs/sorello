//! The in-window dialog (ui.md, 4.8): what Windows has instead of the Mac's sheets. Two kinds share one frame: a
//! short question ([`dialog`]: the Run Log's Clear All) and a document to read ([`document_dialog`]: About's
//! notices).

use rune::{Color, El, Tx, col, row, text};

use crate::theme::{self, metrics};

/// A question's card at its widest.
const WIDTH: f32 = 360.0;
/// A document's card at its widest: about 80 columns of the document face, the width licence texts are set to.
const DOCUMENT_WIDTH: f32 = 680.0;
/// The card's padding.
const PADDING: f32 = 20.0;
/// The least space between a document's card and the window's edges.
const DOCUMENT_MARGIN: f32 = 24.0;

/// A modal card over a black 50% scrim that covers whatever the dialog is laid over: the title (15 semibold), the
/// sentence (12 secondary), then `buttons` at the bottom right, 8 apart. Escape runs `on_dismiss`, once per press;
/// a click on the scrim does nothing. While it is shown, focus stays inside it and what is behind it is hidden
/// from screen readers.
///
/// It fills its parent from the top left: lay it as the last child over what it covers, or portal it to the
/// window's root (`El::portal`) to cover the whole window. Keys: the scrim is `key`; `key/card`, `key/title` and
/// `key/sentence` are its parts.
pub fn dialog<S: 'static>(
    key: impl Into<String>,
    title: &str,
    sentence: &str,
    buttons: Vec<El>,
    on_dismiss: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let key = key.into();
    let card = card(&key, "alertdialog", title, on_dismiss)
        .max_w(WIDTH)
        .described_by(format!("{key}/sentence"))
        .child(
            text(sentence.to_string())
                .key(format!("{key}/sentence"))
                .font(theme::body(12.0, 400.0))
                .color(theme::secondary())
                .wrap(),
        )
        .child(button_row(buttons));
    scrim(key, card).px(16.0)
}

/// A modal card holding a document to read, over the same scrim as [`dialog`] with the same rules for Escape,
/// focus and screen readers: the title, `body` (which scrolls itself and may be long), then `buttons` at the bottom
/// right. The card is at most 680 wide, as tall as its content, and never closer than 24 to the window's edges;
/// when the content is taller, `body` is what gives way. `body` takes keyboard focus when the dialog opens if it
/// is focusable, so the keys scroll it at once. The card is a `dialog` named by its title.
///
/// Keys: the scrim is `key`; `key/card` and `key/title` are its parts.
pub fn document_dialog<S: 'static>(
    key: impl Into<String>,
    title: &str,
    body: El,
    buttons: Vec<El>,
    on_dismiss: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let key = key.into();
    let card = card(&key, "dialog", title, on_dismiss)
        .max_w(DOCUMENT_WIDTH)
        .shrink()
        .min_h(0.0)
        .child(body.shrink().min_h(0.0).autofocus())
        .child(button_row(buttons));
    scrim(key, card).padding(DOCUMENT_MARGIN)
}

/// The card both kinds share: modal, named by its title, which is its first line.
fn card<S: 'static>(
    key: &str,
    role: &'static str,
    title: &str,
    on_dismiss: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    col()
        .key(format!("{key}/card"))
        .w_full()
        .padding(PADDING)
        .gap(8.0)
        .radius(metrics::CARD_RADIUS)
        .fill(theme::card())
        .role(role)
        .labelled_by(format!("{key}/title"))
        .modal_tx(false, on_dismiss)
        .child(
            text(title.to_string())
                .key(format!("{key}/title"))
                .font(theme::body(15.0, 600.0))
                .color(theme::ink())
                .wrap(),
        )
}

fn button_row(buttons: Vec<El>) -> El {
    row()
        .w_full()
        .mt(12.0)
        .gap(8.0)
        .center_y()
        .justify_end()
        .children(buttons)
}

/// The black 50% scrim over the parent, with `card` at its centre.
fn scrim(key: String, card: El) -> El {
    col()
        .key(key)
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .fill(Color::BLACK.alpha(0.5))
        .child(card)
}
