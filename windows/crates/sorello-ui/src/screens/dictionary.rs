//! Dictionary (ui.md, 4.7): the count against the limit, the add card (the word, its strength, the apps it is
//! limited to), the words with their strength and apps menus and delete, and the empty and model-less states.
//! Sounds-like spellings and "Never suggested" are not in v0 (ruling E10).
//!
//! The values carry what the dictionary can say (`sorello-dictionary`'s entries, strengths, limits, app scopes and
//! edit errors) without naming it (ruling U13): `sorello-app` maps a stored strength to its nearest preset, an
//! entry's key to a [`WordId`], an app's folded executable name to an [`AppId`], and a refused edit to a
//! [`DictionaryProblem`].

use rune::{El, PopupItem, PopupMenu, Tx, col, row, text};

use crate::components::{
    Button, FieldText, Group, IconButton, Inset, TextField, card, chip, empty_state,
    inline_message, menu_face, page, preset_picker,
};
use crate::glyph::Glyph;
use crate::main_window::MainWindow;
use crate::strings::{dictionary as words, main_window as titles};
use crate::theme::{self, metrics, tabular, text as style};

/// A strength the screen offers (×0.5 to ×8, each about √2 above the one before). A stored strength that is not
/// a preset is shown as the nearest; `sorello-app` decides which that is.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum StrengthPreset {
    /// ×0.5
    X0_5,
    /// ×1, a new word's default.
    X1,
    /// ×1.41
    X1_41,
    /// ×2
    X2,
    /// ×2.83
    X2_83,
    /// ×4
    X4,
    /// ×5.66
    X5_66,
    /// ×8
    X8,
}

impl StrengthPreset {
    /// Every preset, weakest first: the picker's segments and the strength menu's items, in order.
    pub const ALL: [StrengthPreset; 8] = [
        StrengthPreset::X0_5,
        StrengthPreset::X1,
        StrengthPreset::X1_41,
        StrengthPreset::X2,
        StrengthPreset::X2_83,
        StrengthPreset::X4,
        StrengthPreset::X5_66,
        StrengthPreset::X8,
    ];

    /// The strength it stands for, exactly the dictionary's preset value (0.5, 1, 1.41, … 8).
    pub fn value(self) -> f64 {
        match self {
            StrengthPreset::X0_5 => 0.5,
            StrengthPreset::X1 => 1.0,
            StrengthPreset::X1_41 => 1.41,
            StrengthPreset::X2 => 2.0,
            StrengthPreset::X2_83 => 2.83,
            StrengthPreset::X4 => 4.0,
            StrengthPreset::X5_66 => 5.66,
            StrengthPreset::X8 => 8.0,
        }
    }

    /// What the picker and the menus show: "×1.41", two decimals at most, trailing zeros dropped.
    pub fn label(self) -> String {
        words::strength(self.number())
    }

    /// What a screen reader reads: "Strength 1.41".
    pub fn spoken(self) -> String {
        words::strength_spoken(self.number())
    }

    fn number(self) -> &'static str {
        match self {
            StrengthPreset::X0_5 => "0.5",
            StrengthPreset::X1 => "1",
            StrengthPreset::X1_41 => "1.41",
            StrengthPreset::X2 => "2",
            StrengthPreset::X2_83 => "2.83",
            StrengthPreset::X4 => "4",
            StrengthPreset::X5_66 => "5.66",
            StrengthPreset::X8 => "8",
        }
    }

    fn index(self) -> usize {
        Self::ALL.iter().position(|p| *p == self).unwrap_or(1)
    }
}

/// An app a word can be limited to, as the insertion adapter names it (ruling W7: its executable's file name,
/// folded), with the name shown for it.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct AppLimit {
    /// The folded executable name the dictionary stores.
    pub id: AppId,
    /// What the chip and the menu show: the last display name seen for it.
    pub name: String,
}

/// An app's identifier, as the dictionary stores it.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct AppId(pub String);

/// A word's identifier: its text as the dictionary keys it.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct WordId(pub String);

/// A word in the list.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WordRow {
    /// Names it in actions.
    pub id: WordId,
    /// Its text.
    pub text: String,
    /// Its strength, as the nearest preset.
    pub strength: StrengthPreset,
    /// The apps it is limited to, in the order its chips show them; empty: everywhere.
    pub apps: Vec<AppLimit>,
}

/// The word being added.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WordDraft {
    /// Its text, as the app holds it. The field takes it only when it differs from what the field holds and is
    /// not what the field last reported, so the app's echo of what was typed never moves the caret and an add
    /// that clears the draft clears the field.
    pub text: String,
    /// The strength it will get. The app keeps the last choice after an add.
    pub strength: StrengthPreset,
    /// The apps it will be limited to, in the order chosen; empty: everywhere.
    pub apps: Vec<AppId>,
    /// What is wrong with it (the dictionary's validation of `text`, or why the last add was refused), or with
    /// the dictionary as a whole. A problem with the text shows only while `text` is not empty. The screen itself
    /// says [`DictionaryProblem::NeedsModel`] when the value is not editable and [`DictionaryProblem::Full`] when
    /// the words reach the capacity, whatever this holds.
    pub problem: Option<DictionaryProblem>,
}

/// Why a word cannot be added, or the dictionary changed. Its words never quote the word or an app.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DictionaryProblem {
    /// Nothing typed.
    Empty,
    /// More than this many words.
    TooManyWords(usize),
    /// More than this many characters.
    TooLong(usize),
    /// No letter.
    NoLetter,
    /// Characters the model cannot write.
    Unencodable,
    /// The dictionary holds this many words already.
    Full(usize),
    /// Words can be limited to at most this many apps in all.
    AppsFull(usize),
    /// Nothing can change until the model is available.
    NeedsModel,
    /// The last change could not be saved, so it was not made.
    NotSaved,
}

impl DictionaryProblem {
    /// Whether it is about what was typed, rather than the dictionary as a whole.
    fn is_about_text(self) -> bool {
        matches!(
            self,
            DictionaryProblem::Empty
                | DictionaryProblem::TooManyWords(_)
                | DictionaryProblem::TooLong(_)
                | DictionaryProblem::NoLetter
                | DictionaryProblem::Unencodable
        )
    }

    fn message(self) -> String {
        match self {
            DictionaryProblem::Empty => words::PROBLEM_EMPTY.to_string(),
            DictionaryProblem::TooManyWords(limit) => words::problem_too_many_words(limit),
            DictionaryProblem::TooLong(limit) => words::problem_too_long(limit),
            DictionaryProblem::NoLetter => words::PROBLEM_NO_LETTER.to_string(),
            DictionaryProblem::Unencodable => words::PROBLEM_UNENCODABLE.to_string(),
            DictionaryProblem::Full(capacity) => words::problem_full(capacity),
            DictionaryProblem::AppsFull(capacity) => words::problem_apps_full(capacity),
            DictionaryProblem::NeedsModel => words::PROBLEM_NEEDS_MODEL.to_string(),
            DictionaryProblem::NotSaved => words::PROBLEM_NOT_SAVED.to_string(),
        }
    }
}

/// What Dictionary shows.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DictionaryValue {
    /// The words, in the dictionary's order.
    pub words: Vec<WordRow>,
    /// How many words it may hold.
    pub capacity: usize,
    /// Apps the user may limit a word to without choosing one first, in the menus' order.
    pub known_apps: Vec<AppLimit>,
    /// The word being added.
    pub draft: WordDraft,
    /// Whether anything can be changed (not without the model's vocabulary).
    pub editable: bool,
}

/// What the user did on Dictionary.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DictionaryAction {
    /// The add field now holds this.
    EditDraft(String),
    /// The draft's strength.
    SetDraftStrength(StrengthPreset),
    /// The draft's apps, the whole new set; empty: everywhere.
    SetDraftApps(Vec<AppId>),
    /// Add the draft. Reported only when the screen shows no problem and the draft has text.
    Add,
    /// Change a word's strength.
    SetStrength(WordId, StrengthPreset),
    /// Change a word's apps to this whole new set; empty: everywhere.
    SetApps(WordId, Vec<AppId>),
    /// Delete a word.
    Delete(WordId),
}

/// What Dictionary keeps for itself: the add field being typed in.
#[derive(Debug, Default)]
pub(crate) struct Local {
    word: FieldText,
}

impl Local {
    /// Observes `value`'s draft as the window takes it, so two values given within one frame are both seen: an echo
    /// of the typing followed by a draft cleared back to its earlier text still clears the field.
    pub(crate) fn observe(&self, value: &DictionaryValue) {
        self.word.observe(&value.draft.text);
    }
}

/// The problem the screen has with the draft: no model first, then a full dictionary, then the app's.
fn problem(value: &DictionaryValue) -> Option<DictionaryProblem> {
    if !value.editable {
        return Some(DictionaryProblem::NeedsModel);
    }
    if value.words.len() >= value.capacity {
        return Some(DictionaryProblem::Full(value.capacity));
    }
    value.draft.problem
}

/// The problem shown under the field: a problem with the text only once something is typed.
fn shown_problem(value: &DictionaryValue) -> Option<DictionaryProblem> {
    problem(value).filter(|p| !(p.is_about_text() && value.draft.text.is_empty()))
}

fn can_add(value: &DictionaryValue) -> bool {
    problem(value).is_none() && !value.draft.text.is_empty()
}

/// The page.
pub(crate) fn view(w: &MainWindow) -> El {
    let value = &w.value().dictionary;
    let count = text(words::count(value.words.len(), value.capacity))
        .key("dictionary/count")
        .font(tabular(theme::body(12.0, 400.0)))
        .color(theme::secondary());
    page(
        "dictionary",
        titles::DICTIONARY,
        Some(count),
        [
            Group::new("dictionary/add-group")
                .title(words::ADD_A_WORD)
                .build(add_card(w, value)),
            Group::new("dictionary/words-group")
                .title(words::WORDS)
                .build(word_list(value)),
        ],
    )
}

fn report(action: DictionaryAction) -> impl Fn(&mut MainWindow, &mut Tx) + 'static {
    move |w: &mut MainWindow, _: &mut Tx| w.report(action.clone())
}

/// A small label before a control: "Strength", "Use in".
fn caption(content: &'static str) -> El {
    text(content)
        .font(theme::body(12.0, 400.0))
        .color(theme::secondary())
}

fn add_card(w: &MainWindow, value: &DictionaryValue) -> El {
    let editable = value.editable;
    let shown = shown_problem(value);
    let field = TextField::synced(
        "dictionary/word-field",
        w,
        |w: &mut MainWindow| &mut w.local.dictionary.word,
        &w.local.dictionary.word,
        |w: &MainWindow| w.value().dictionary.draft.text.as_str(),
    )
    .placeholder(words::WORD_OR_PHRASE)
    .label(words::WORD_OR_PHRASE)
    .problem(shown.is_some())
    .enabled(editable)
    .on_change(|w: &mut MainWindow, text: &str| {
        w.report(DictionaryAction::EditDraft(text.to_string()));
    })
    .on_submit(|w: &mut MainWindow, _: &mut Tx| {
        if can_add(&w.value().dictionary) {
            w.report(DictionaryAction::Add);
        }
    })
    .build();
    let add = Button::primary("dictionary/add", words::ADD)
        .enabled(can_add(value))
        .build(report(DictionaryAction::Add));

    let labels: Vec<(String, String)> = StrengthPreset::ALL
        .iter()
        .map(|p| (p.label(), p.spoken()))
        .collect();
    let labels: Vec<(&str, &str)> = labels
        .iter()
        .map(|(shown, spoken)| (shown.as_str(), spoken.as_str()))
        .collect();
    let strength = preset_picker(
        "dictionary/strength",
        &labels,
        value.draft.strength.index(),
        editable,
        |w: &mut MainWindow, index: usize, _: &mut Tx| {
            if let Some(preset) = StrengthPreset::ALL.get(index) {
                w.report(DictionaryAction::SetDraftStrength(*preset));
            }
        },
    );

    let use_in = menu_face(
        "dictionary/use-in",
        words::APPS,
        None,
        apps_title(&value.known_apps, &value.draft.apps),
        editable,
        apps_menu_opener(
            "dictionary/use-in",
            &value.known_apps,
            value.draft.apps.clone(),
            DictionaryAction::SetDraftApps,
        ),
    );

    let mut content = col()
        .w_full()
        .px(metrics::ROW_SIDE)
        .py(metrics::ROW_SIDE)
        .gap(12.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(field.grow(1.0).shrink().min_w(0.0))
                .child(add),
        )
        .child(
            row()
                .gap(10.0)
                .center_y()
                .child(caption(words::STRENGTH))
                .child(strength),
        )
        .child(
            row()
                .gap(10.0)
                .center_y()
                .child(caption(words::USE_IN))
                .child(use_in),
        );
    if let Some(problem) = shown {
        content = content.child(inline_message("dictionary/problem", &problem.message()));
    }
    card("dictionary/add-card", Inset::Words, [content])
}

fn word_list(value: &DictionaryValue) -> El {
    if value.words.is_empty() {
        return empty_state(
            "dictionary/empty",
            Glyph::Book,
            words::NO_WORDS_YET,
            words::NO_WORDS_SENTENCE,
            None,
        );
    }
    card(
        "dictionary/words",
        Inset::Words,
        value.words.iter().map(|word| word_row(value, word)),
    )
}

fn word_row(value: &DictionaryValue, word: &WordRow) -> El {
    let key = format!("dictionary/word/{}", word.id.0);
    let editable = value.editable;
    let names: Vec<&str> = word.apps.iter().map(|a| a.name.as_str()).collect();

    let mut words_block = col().grow(1.0).shrink().min_w(0.0).gap(5.0).child(
        text(word.text.as_str())
            .key(format!("{key}/text"))
            .font(style::ROW_TITLE)
            .color(theme::ink())
            .truncate_middle(),
    );
    if !word.apps.is_empty() {
        let mut chips = row()
            .key(format!("{key}/chips"))
            .flex_wrap()
            .gap(4.0)
            .role("group")
            .label(words::only_in(&names));
        for (index, app) in word.apps.iter().enumerate() {
            chips = chips.child(chip(format!("{key}/chip/{index}"), &app.name).a11y_hidden());
        }
        words_block = words_block.child(chips);
    }

    let strength_key = format!("{key}/strength");
    let strength = menu_face(
        strength_key.clone(),
        words::STRENGTH,
        None,
        word.strength.label(),
        editable,
        strength_menu_opener(strength_key, word.id.clone(), word.strength),
    )
    .description(word.strength.spoken());

    let apps_key = format!("{key}/apps");
    let chosen: Vec<AppId> = word.apps.iter().map(|a| a.id.clone()).collect();
    let id = word.id.clone();
    let apps = IconButton::new(
        apps_key.clone(),
        if word.apps.is_empty() {
            Glyph::Globe
        } else {
            Glyph::AppCheck
        },
        words::APPS,
    )
    .enabled(editable)
    .build(apps_menu_opener(
        &apps_key,
        &value.known_apps,
        chosen,
        move |apps| DictionaryAction::SetApps(id.clone(), apps),
    ))
    .description(if word.apps.is_empty() {
        words::EVERYWHERE.to_string()
    } else {
        words::only_in(&names)
    });

    let delete = IconButton::new(
        format!("{key}/delete"),
        Glyph::Trash,
        words::delete(&word.text),
    )
    .destructive()
    .enabled(editable)
    .build(report(DictionaryAction::Delete(word.id.clone())));

    row()
        .key(key)
        .w_full()
        .min_h(metrics::ROW_MIN_HEIGHT)
        .px(metrics::ROW_SIDE)
        .py(8.0)
        .gap(10.0)
        .center_y()
        .child(words_block)
        .child(strength)
        .child(apps)
        .child(delete)
}

/// What an apps menu's face says: "Everywhere", or the chosen apps' names as a list. An app the value does not
/// know by name shows its identifier.
fn apps_title(known: &[AppLimit], chosen: &[AppId]) -> String {
    if chosen.is_empty() {
        return words::EVERYWHERE.to_string();
    }
    let names: Vec<&str> = chosen
        .iter()
        .map(|id| {
            known
                .iter()
                .find(|app| &app.id == id)
                .map_or(id.0.as_str(), |app| app.name.as_str())
        })
        .collect();
    words::list(&names)
}

/// The apps menu: "Everywhere" (checked when none is chosen), then the heading "Only in" over each known app with the
/// chosen ones checked. Nothing else: the apps offered are the value's (ruling A22).
fn apps_menu(known: &[AppLimit], chosen: &[AppId]) -> PopupMenu {
    let mut menu = PopupMenu::new()
        .item(PopupItem::new("everywhere", words::EVERYWHERE).checked(chosen.is_empty()));
    if !known.is_empty() {
        menu = menu.item(PopupItem::new("only-in", words::ONLY_IN).enabled(false));
        for (index, app) in known.iter().enumerate() {
            menu = menu.item(
                PopupItem::new(format!("app-{index}"), app.name.as_str())
                    .checked(chosen.contains(&app.id)),
            );
        }
    }
    menu
}

/// Opens the apps menu anchored to `anchor`, and reports the whole new set (`set`).
fn apps_menu_opener(
    anchor: &str,
    known: &[AppLimit],
    chosen: Vec<AppId>,
    set: impl Fn(Vec<AppId>) -> DictionaryAction + Clone + 'static,
) -> impl Fn(&mut MainWindow, &mut Tx) + 'static {
    let anchor = anchor.to_string();
    let menu = apps_menu(known, &chosen);
    let ids: Vec<AppId> = known.iter().map(|app| app.id.clone()).collect();
    move |_: &mut MainWindow, tx: &mut Tx| {
        let (ids, chosen, set) = (ids.clone(), chosen.clone(), set.clone());
        tx.popup_menu(
            menu.clone(),
            anchor.as_str(),
            move |w: &mut MainWindow, picked: Option<&str>, _: &mut Tx| {
                let action = match picked {
                    Some("everywhere") => set(Vec::new()),
                    Some(item) => {
                        let Some(app) = item
                            .strip_prefix("app-")
                            .and_then(|i| i.parse::<usize>().ok())
                            .and_then(|i| ids.get(i))
                        else {
                            return;
                        };
                        // Choosing a chosen app takes it away; choosing another adds it after the rest.
                        let mut apps: Vec<AppId> =
                            chosen.iter().filter(|a| *a != app).cloned().collect();
                        if apps.len() == chosen.len() {
                            apps.push(app.clone());
                        }
                        set(apps)
                    }
                    None => return,
                };
                w.report(action);
            },
        );
    }
}

/// Opens a word's strength menu, every preset with its own checked, and reports the one picked.
fn strength_menu_opener(
    anchor: String,
    word: WordId,
    current: StrengthPreset,
) -> impl Fn(&mut MainWindow, &mut Tx) + 'static {
    let mut menu = PopupMenu::new();
    for (index, preset) in StrengthPreset::ALL.iter().enumerate() {
        menu = menu.item(
            PopupItem::new(format!("strength-{index}"), preset.label()).checked(*preset == current),
        );
    }
    move |_: &mut MainWindow, tx: &mut Tx| {
        let word = word.clone();
        tx.popup_menu(
            menu.clone(),
            anchor.as_str(),
            move |w: &mut MainWindow, picked: Option<&str>, _: &mut Tx| {
                let Some(preset) = picked
                    .and_then(|p| p.strip_prefix("strength-"))
                    .and_then(|i| i.parse::<usize>().ok())
                    .and_then(|i| StrengthPreset::ALL.get(i))
                else {
                    return;
                };
                w.report(DictionaryAction::SetStrength(word, *preset));
            },
        );
    }
}
