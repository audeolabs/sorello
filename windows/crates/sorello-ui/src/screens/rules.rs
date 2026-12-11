//! Rules (ui.md, 4.6; ruling U2): the text rules' switches, then the macros, added, edited and deleted in place, one
//! editor open at a time.
//!
//! The editor's two fields are `components::FieldText`s the window keeps (`Local`), so typing never waits on the
//! app; `TextField::synced` decides when the app's draft replaces what is typed.

use rune::{El, Key, KeyEvent, Tx, col, el, row, text};

use crate::components::{
    Button, ButtonSize, FieldText, Group, IconButton, Inset, Row, TextField, card, empty_state,
    inline_message, page, switch,
};
use crate::glyph::Glyph;
use crate::main_window::MainWindow;
use crate::strings::{main_window as titles, rules as words};
use crate::theme::{self, metrics, text as style};

/// A macro's identifier, as the macro store gives it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct MacroId(pub u64);

/// A macro in the list.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MacroRow {
    /// Names it in actions.
    pub id: MacroId,
    /// What is said.
    pub phrase: String,
    /// What is pasted; may be empty.
    pub text: String,
}

/// The macro being written: a new one, or one being edited in place.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MacroEditor {
    /// The macro edited, or `None` for a new one.
    pub editing: Option<MacroId>,
    /// The phrase as the app holds it (applied to the field as the dictionary's draft is).
    pub phrase: String,
    /// The text as the app holds it.
    pub text: String,
    /// What is wrong, once something has been typed.
    pub problem: Option<MacroProblem>,
}

/// Why a macro cannot be saved.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MacroProblem {
    /// No phrase.
    EmptyPhrase,
    /// Another macro has this phrase.
    DuplicatePhrase,
    /// The phrase is longer than this many characters.
    PhraseTooLong(usize),
    /// The text is longer than this many characters.
    TextTooLong(usize),
    /// There are already this many macros, the most there can be.
    Full(usize),
    /// It could not be saved.
    NotSaved,
}

/// What Rules shows.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RulesValue {
    /// Numbers as digits.
    pub numbers: bool,
    /// Spoken quotes and brackets.
    pub delimiters: bool,
    /// Say "press enter" to send.
    pub press_enter: bool,
    /// The macros.
    pub macros: Vec<MacroRow>,
    /// The editor, while one is open (one at a time).
    pub editor: Option<MacroEditor>,
}

/// What the user did on Rules.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum RulesAction {
    /// Numbers as digits on or off.
    SetNumbers(bool),
    /// Spoken quotes and brackets on or off.
    SetDelimiters(bool),
    /// "Press enter" on or off.
    SetPressEnter(bool),
    /// Open the editor for a macro, or for a new one.
    OpenEditor(Option<MacroId>),
    /// The editor's fields now hold these.
    EditDraft {
        /// The phrase field.
        phrase: String,
        /// The text field.
        text: String,
    },
    /// Save the editor's macro.
    Save,
    /// Close the editor without saving.
    CloseEditor,
    /// Delete a macro.
    Delete(MacroId),
}

/// What Rules keeps for itself: the editor's two fields.
#[derive(Debug, Default)]
pub(crate) struct Local {
    phrase: FieldText,
    text: FieldText,
}

impl Local {
    /// Observes the open editor's drafts as the window takes `value`, so two values given within one frame are both
    /// seen (see `dictionary::Local::observe`). With no editor open there is nothing to observe: opening one resets
    /// both fields.
    pub(crate) fn observe(&self, value: &RulesValue) {
        if let Some(editor) = &value.editor {
            self.phrase.observe(&editor.phrase);
            self.text.observe(&editor.text);
        }
    }
}

const PHRASE: &str = "rules/editor/phrase";
const TEXT: &str = "rules/editor/text";

/// The open editor's draft as the app holds it: what is said, what is pasted.
fn draft_phrase(w: &MainWindow) -> &str {
    w.value()
        .rules
        .editor
        .as_ref()
        .map_or("", |editor| editor.phrase.as_str())
}

/// See [`draft_phrase`].
fn draft_text(w: &MainWindow) -> &str {
    w.value()
        .rules
        .editor
        .as_ref()
        .map_or("", |editor| editor.text.as_str())
}

/// Reports what both fields hold now.
fn report_draft(w: &mut MainWindow) {
    let (phrase, text) = (draft_phrase(w).to_string(), draft_text(w).to_string());
    let local = &mut w.local.rules;
    let phrase = local.phrase.synced(&phrase).text.clone();
    let text = local.text.synced(&text).text.clone();
    w.report(RulesAction::EditDraft { phrase, text });
}

/// Whether the open editor's draft can be saved: it has no problem.
fn can_save(w: &MainWindow) -> bool {
    w.value()
        .rules
        .editor
        .as_ref()
        .is_some_and(|editor| editor.problem.is_none())
}

/// Reports `OpenEditor(id)` and asks for the phrase field's focus once the app's editor is drawn.
fn open(id: Option<MacroId>) -> impl Fn(&mut MainWindow, &mut Tx) + 'static {
    move |w: &mut MainWindow, tx: &mut Tx| {
        w.report(RulesAction::OpenEditor(id));
        // Whatever draft arrives next is a new editor's, even one equal to the last draft seen.
        w.local.rules.phrase.reset();
        w.local.rules.text.reset();
        tx.focus_when_shown(PHRASE, false);
    }
}

fn report(action: RulesAction) -> impl Fn(&mut MainWindow, &mut Tx) + 'static {
    move |w: &mut MainWindow, _: &mut Tx| w.report(action.clone())
}

/// Rules' page.
pub(crate) fn view(w: &MainWindow) -> El {
    let value = &w.value().rules;
    let add = Button::primary("rules/add", words::ADD_MACRO)
        .size(ButtonSize::Compact)
        .glyph(Glyph::Plus)
        .enabled(value.editor.is_none())
        .build(open(None));
    let macros = if value.macros.is_empty() && value.editor.is_none() {
        empty_state(
            "rules/empty",
            Glyph::Rules,
            words::NO_MACROS,
            words::NO_MACROS_SENTENCE,
            Some(
                Button::primary("rules/empty/add", words::ADD_MACRO)
                    .glyph(Glyph::Plus)
                    .build(open(None)),
            ),
        )
    } else {
        card("rules/macros-card", Inset::Words, macro_rows(w, value))
    };
    page(
        "rules",
        titles::RULES,
        None,
        [
            Group::new("rules/text-group")
                .title(words::TEXT)
                .build(card("rules/text-card", Inset::Glyphs, switch_rows(value))),
            Group::new("rules/macros-group")
                .title(words::MACROS)
                .trailing(add)
                .build(macros),
        ],
    )
}

fn switch_rows(value: &RulesValue) -> Vec<El> {
    let switch_row =
        |key: &str, title: &'static str, glyph, on: bool, action: fn(bool) -> RulesAction| {
            Row::new(key, title)
                .glyph(glyph)
                .accessory(switch(
                    format!("{key}/switch"),
                    title,
                    on,
                    true,
                    move |w: &mut MainWindow, _: &mut Tx| w.report(action(!on)),
                ))
                .build()
        };
    vec![
        switch_row(
            "rules/numbers",
            words::NUMBERS,
            Glyph::Number,
            value.numbers,
            RulesAction::SetNumbers,
        ),
        switch_row(
            "rules/delimiters",
            words::DELIMITERS,
            Glyph::Quote,
            value.delimiters,
            RulesAction::SetDelimiters,
        ),
        switch_row(
            "rules/press-enter",
            words::PRESS_ENTER,
            Glyph::Return,
            value.press_enter,
            RulesAction::SetPressEnter,
        ),
    ]
}

/// The card's rows: a new macro's editor first, then each macro, the one being edited replaced by its editor.
fn macro_rows(w: &MainWindow, value: &RulesValue) -> Vec<El> {
    let mut rows = Vec::with_capacity(value.macros.len() + 1);
    if let Some(editor) = value.editor.as_ref().filter(|e| e.editing.is_none()) {
        rows.push(editor_el(w, editor));
    }
    let enabled = value.editor.is_none();
    for item in &value.macros {
        match value.editor.as_ref().filter(|e| e.editing == Some(item.id)) {
            Some(editor) => rows.push(editor_el(w, editor)),
            None => rows.push(macro_row(item, enabled)),
        }
    }
    rows
}

/// A macro's row's key; its Edit is `{key}/edit`, its Delete `{key}/delete`.
fn macro_key(id: MacroId) -> String {
    format!("rules/macro/{}", id.0)
}

/// A macro: the phrase in quotes, what it pastes under it, then Edit and Delete.
fn macro_row(item: &MacroRow, enabled: bool) -> El {
    let key = macro_key(item.id);
    let pastes = if item.text.is_empty() {
        words::PASTES_NOTHING
    } else {
        item.text.as_str()
    };
    let described = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(3.0)
        .role("group")
        .label(item.phrase.as_str())
        .a11y_value(pastes)
        .child(
            text(words::quoted(&item.phrase))
                .font(theme::body(13.0, 500.0))
                .color(theme::ink())
                .truncate()
                .a11y_hidden(),
        )
        .child(
            row()
                .gap(6.0)
                .items_start()
                .child(Glyph::ArrowTurn.el(9.0, theme::secondary()).mt(3.0))
                .child(
                    text(pastes)
                        .font(style::DETAIL)
                        .color(theme::secondary())
                        .max_lines(2)
                        .shrink()
                        .a11y_hidden(),
                ),
        );
    row()
        .key(key.clone())
        .w_full()
        .min_h(metrics::ROW_MIN_HEIGHT)
        .px(metrics::ROW_SIDE)
        .py(metrics::ROW_VERTICAL)
        .gap(10.0)
        .center_y()
        .child(described)
        .child(
            IconButton::new(
                format!("{key}/edit"),
                Glyph::Pencil,
                words::edit(&item.phrase),
            )
            .enabled(enabled)
            .build(open(Some(item.id))),
        )
        .child(
            IconButton::new(
                format!("{key}/delete"),
                Glyph::Trash,
                words::delete(&item.phrase),
            )
            .destructive()
            .enabled(enabled)
            .build(report(RulesAction::Delete(item.id))),
        )
}

/// Which field a problem is about, so that field's edge turns ember.
#[derive(PartialEq)]
enum Fault {
    Phrase,
    Text,
    Neither,
}

/// The message under the editor, and the field it is about. A missing phrase is not pointed out until something
/// has been typed in either field, so a new, empty editor is never scolded.
fn message(editor: &MacroEditor) -> Option<(String, Fault)> {
    let problem = editor.problem?;
    Some(match problem {
        MacroProblem::EmptyPhrase if editor.phrase.is_empty() && editor.text.is_empty() => {
            return None;
        }
        MacroProblem::EmptyPhrase => (words::EMPTY_PHRASE.to_string(), Fault::Phrase),
        MacroProblem::DuplicatePhrase => (words::DUPLICATE_PHRASE.to_string(), Fault::Phrase),
        MacroProblem::PhraseTooLong(limit) => (words::phrase_too_long(limit), Fault::Phrase),
        MacroProblem::TextTooLong(limit) => (words::text_too_long(limit), Fault::Text),
        MacroProblem::Full(limit) => (words::full(limit), Fault::Neither),
        MacroProblem::NotSaved => (words::NOT_SAVED.to_string(), Fault::Neither),
    })
}

/// The editor: what is said, what is pasted, then the message, Cancel and Save. Return in the phrase saves;
/// Escape anywhere in it cancels. When it closes, focus goes back to what opened it: Add Macro for a new macro (the
/// title's, which is there whatever the list holds), the macro's Edit for one edited.
fn editor_el(w: &MainWindow, editor: &MacroEditor) -> El {
    let message = message(editor);
    let fault = message.as_ref().map(|(_, fault)| fault);
    let phrase = TextField::synced(
        PHRASE,
        w,
        |w: &mut MainWindow| &mut w.local.rules.phrase,
        &w.local.rules.phrase,
        draft_phrase,
    )
    .placeholder(words::PHRASE_PLACEHOLDER)
    .label(words::WHEN_I_SAY)
    .problem(fault == Some(&Fault::Phrase))
    .on_change(|w: &mut MainWindow, _: &str| report_draft(w))
    .on_submit(|w: &mut MainWindow, _: &mut Tx| {
        if can_save(w) {
            w.report(RulesAction::Save);
        }
    })
    .build();
    let text = TextField::synced(
        TEXT,
        w,
        |w: &mut MainWindow| &mut w.local.rules.text,
        &w.local.rules.text,
        draft_text,
    )
    .placeholder(words::TEXT_PLACEHOLDER)
    .label(words::TEXT_TO_PASTE)
    .problem(fault == Some(&Fault::Text))
    .lines(3, 6)
    .on_change(|w: &mut MainWindow, _: &str| report_draft(w))
    .build();
    let mut last = row().w_full().gap(8.0).center_y();
    if let Some((words_, _)) = &message {
        last = last.child(inline_message("rules/editor/message", words_).shrink());
    }
    last = last
        .child(el().grow(1.0).min_w(8.0))
        .child(
            Button::quiet("rules/editor/cancel", words::CANCEL)
                .build(report(RulesAction::CloseEditor)),
        )
        .child(
            Button::primary("rules/editor/save", words::SAVE)
                .enabled(editor.problem.is_none())
                .build(report(RulesAction::Save)),
        );
    let opener = match editor.editing {
        Some(id) => format!("{}/edit", macro_key(id)),
        None => "rules/add".to_owned(),
    };
    col()
        .key("rules/editor")
        .focus_return(opener)
        .w_full()
        .px(metrics::ROW_SIDE)
        .py(metrics::ROW_SIDE)
        .gap(10.0)
        // A preview, because the focused field would otherwise keep Escape for itself.
        .on_key_preview(|w: &mut MainWindow, event: &KeyEvent, _: &mut Tx| {
            if event.key == Key::Escape {
                w.report(RulesAction::CloseEditor);
                return true;
            }
            false
        })
        .child(labelled(words::WHEN_I_SAY, phrase))
        .child(labelled(words::PASTE, text))
        .child(last)
}

/// A field with its caption before it, right-aligned in 76 DIP.
fn labelled(caption: &'static str, field: El) -> El {
    row()
        .w_full()
        .gap(12.0)
        .items_start()
        .child(
            row().w(76.0).h(28.0).justify_end().center_y().child(
                text(caption)
                    .font(theme::body(12.0, 400.0))
                    .color(theme::secondary())
                    .a11y_hidden(),
            ),
        )
        .child(col().grow(1.0).min_w(0.0).child(field))
}
