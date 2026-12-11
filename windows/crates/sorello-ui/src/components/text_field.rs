//! The text field (ui.md, 1.4): one line, or several that grow and then scroll. Built on Rune's own text input,
//! so the caret, selection, input methods and the accessibility of the text come from Rune; this module gives it
//! Sorello's surface and edges.
//!
//! The text being typed lives in the window's `Local`, not in the value, so typing never waits on the app. A field
//! whose text the app also holds (a draft) keeps a [`FieldText`] there and is built with [`TextField::synced`]: the
//! app hears each edit through `on_change` and answers with a new value, and the `FieldText` decides whether the
//! value's draft may overwrite what is typed. A field the app never fills (setup's test) uses [`TextField::new`].

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use rune::{El, TextEdit, Tx, auto_grow, col, row, text_input};

use crate::theme::{self, alpha};

/// A field's surface height on one line.
const HEIGHT: f32 = 28.0;

/// The lengths and edge that make a field regular or large.
#[derive(Clone, Copy)]
struct Look {
    size: f32,
    side: f32,
    /// Above and below the text of a multi-line field.
    vertical: f32,
    radius: f32,
    focused_edge: f32,
}

/// Every field but setup's test (ui.md, 1.4).
const REGULAR: Look = Look {
    size: 13.0,
    side: 10.0,
    vertical: 7.0,
    radius: 7.0,
    focused_edge: 0.7,
};
/// Setup's test field (ui.md, 5).
const LARGE: Look = Look {
    size: 15.0,
    side: 14.0,
    vertical: 14.0,
    radius: 12.0,
    focused_edge: 0.6,
};

type EditFn<S> = Rc<dyn for<'a> Fn(&'a mut S) -> &'a mut TextEdit>;
type ChangeFn<S> = Rc<dyn Fn(&mut S, &str)>;
type SubmitFn<S> = Rc<dyn Fn(&mut S, &mut Tx)>;
type ReportFn<S> = Rc<dyn Fn(&mut S, &str)>;

/// A text field over a `rune::TextEdit` the window keeps in its `Local`. Height 28, radius 7, the pill's fill, an
/// `edge` hairline of 0.5; white 70% at 1 DIP while focused; ember at 1 DIP with a problem (a problem wins).
/// The placeholder is white 80%. `on_change` runs with the window and the new text after every edit, once per
/// edit; `on_submit` runs on Return in a one-line field and on Ctrl+Return in a multi-line one, where Return
/// starts a new line. A disabled field takes no focus and reports nothing.
pub struct TextField<S> {
    key: String,
    edit: EditFn<S>,
    current: TextEdit,
    placeholder: Option<String>,
    label: Option<String>,
    problem: bool,
    enabled: bool,
    lines: Option<(u16, u16)>,
    large: bool,
    on_change: Option<ChangeFn<S>>,
    on_submit: Option<SubmitFn<S>>,
    /// For a synced field: records each reported text in its `FieldText`.
    record: Option<ReportFn<S>>,
}

impl<S: 'static> TextField<S> {
    /// A one-line field keyed `key` (the key is the text input's own, so a test or Narrator reaches the input
    /// itself), showing `current` and editing what `edit` returns from the window's state.
    pub fn new(
        key: impl Into<String>,
        edit: impl Fn(&mut S) -> &mut TextEdit + 'static,
        current: &TextEdit,
    ) -> Self {
        TextField {
            key: key.into(),
            edit: Rc::new(edit),
            current: current.clone(),
            placeholder: None,
            label: None,
            problem: false,
            enabled: true,
            lines: None,
            large: false,
            on_change: None,
            on_submit: None,
            record: None,
        }
    }

    /// A one-line field keyed `key` whose text the app also holds as a draft: the `FieldText` that `field` returns
    /// from the window's state keeps what is typed, and `draft` reads the app's draft from the value. `current` is
    /// that `FieldText` as the view sees it in `state`. Building it observes the draft; so does every way Rune
    /// reaches the text. The field shows what is typed, and takes the app's draft only when the app changed it (see
    /// [`FieldText`]); every text `on_change` hears is recorded as reported.
    ///
    /// ```ignore
    /// TextField::synced(
    ///     "dictionary/word",
    ///     w,
    ///     |w: &mut MainWindow| &mut w.local.dictionary.word,
    ///     &w.local.dictionary.word,
    ///     |w: &MainWindow| w.value().dictionary.draft.text.as_str(),
    /// )
    /// ```
    pub fn synced(
        key: impl Into<String>,
        state: &S,
        field: impl Fn(&mut S) -> &mut FieldText + 'static,
        current: &FieldText,
        draft: impl Fn(&S) -> &str + 'static,
    ) -> Self {
        let field = Rc::new(field);
        let shown = current.drawn(draft(state));
        let edits = field.clone();
        // Every way Rune reaches the text (an edit, focus, a click) takes the app's draft first, if it is new, so
        // what is edited is what was drawn.
        let edit = rune::edit_access(move |s: &mut S| {
            let draft = draft(s).to_owned();
            edits(s).synced(&draft)
        });
        let mut built = Self::new(key, edit, &shown);
        built.record = Some(Rc::new(move |s: &mut S, text: &str| {
            field(s).reported(text)
        }));
        built
    }

    /// What it shows while empty, at white 80%.
    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        self.placeholder = Some(text.into());
        self
    }

    /// Its accessible name. Every field has one: a placeholder is not a name.
    pub fn label(mut self, accessible_name: impl Into<String>) -> Self {
        self.label = Some(accessible_name.into());
        self
    }

    /// Whether what it holds has a problem: the ember edge, and invalid to a screen reader. The words saying why
    /// are an inline message the caller places.
    pub fn problem(mut self, has_problem: bool) -> Self {
        self.problem = has_problem;
        self
    }

    /// Whether it can be typed in (45% when not).
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Several lines: at least `least` tall, growing with its text to `most`, then scrolling.
    pub fn lines(mut self, least: u16, most: u16) -> Self {
        self.lines = Some((least, most));
        self
    }

    /// Setup's test field (ui.md, 5): 15 regular, padding 14, radius 12, white 60% at 1 DIP while focused.
    pub fn large(mut self) -> Self {
        self.large = true;
        self
    }

    /// Runs after every edit with the window and the field's new text.
    pub fn on_change(mut self, f: impl Fn(&mut S, &str) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    /// Runs when the field is submitted: Return on one line, Ctrl+Return on several.
    pub fn on_submit(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.on_submit = Some(Rc::new(f));
        self
    }

    /// The field.
    pub fn build(self) -> El {
        let edit = self.edit.clone();
        let look = if self.large { LARGE } else { REGULAR };
        let mut input = text_input(&self.current, theme::body(look.size, 400.0))
            .key(self.key.clone())
            .color(theme::ink())
            .caret_color(theme::ink())
            .w_full()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .invalid(self.problem)
            .on_edit(move |s: &mut S| edit(s));
        if let Some(placeholder) = self.placeholder {
            input = input.placeholder(placeholder, theme::ink_alpha(PLACEHOLDER));
        }
        if let Some(label) = self.label {
            input = input.label(label);
        }
        if self.enabled {
            if let Some(on_change) = self.on_change {
                let edit = self.edit.clone();
                let record = self.record.clone();
                input = input.on_input_change(move |s: &mut S, _: &mut Tx| {
                    let text = edit(s).text.clone();
                    if let Some(record) = &record {
                        record(s, &text);
                    }
                    on_change(s, &text);
                });
            }
            if let Some(on_submit) = self.on_submit {
                input = input.on_submit(move |s: &mut S, tx: &mut Tx| on_submit(s, tx));
            }
        } else {
            input = input.disabled(true).focusable(false);
        }

        let focused = self.current.focused && self.enabled;
        let (width, color) = if self.problem {
            (1.0, theme::ember())
        } else if focused {
            (1.0, theme::ink_alpha(look.focused_edge))
        } else {
            (0.5, theme::edge())
        };
        let surface = match self.lines {
            None => row().h(HEIGHT).center_y().child(input.single_line()),
            // A column, so the viewport `auto_grow` gives takes its own height between its bounds.
            Some((least, most)) => col().min_h(HEIGHT).py(look.vertical).child(auto_grow(
                input.return_inserts_newline(true),
                usize::from(least),
                usize::from(most),
            )),
        };
        let mut surface = surface
            .key(format!("{}/surface", self.key))
            .w_full()
            .px(look.side)
            .radius(look.radius)
            .fill(theme::pill())
            .border(width, color);
        if !self.enabled {
            surface = surface.opacity(alpha::DISABLED);
        }
        surface
    }
}

/// Placeholders are drawn at white 80%, as every Mac snapshot shows them (ui.md, 1.4).
const PLACEHOLDER: f32 = 0.8;

/// The most reported texts a [`FieldText`] remembers while the app has not yet answered them. The app answers in
/// microseconds; the bound only keeps a field whose app never answers from growing without end.
const UNANSWERED: usize = 64;

/// What a field whose text the app also holds keeps in the window's `Local`: the text being typed, the texts it
/// reported that the app has not yet echoed, and the app's draft as last observed. Each draft it observes, it
/// judges:
///
/// - **the same draft as last observed**: kept out. Something else in the value changed (a download's progress,
///   the status line).
/// - **a draft the field reported, which the app has only now echoed**: kept out. The app is catching up with
///   typing that went on since, however many edits behind it is.
/// - **any other draft**: taken, with the caret at its end. The app replaced it (an add or a save cleared it).
///
/// It can tell a draft cleared back to an earlier text from one that never changed only if it observes the drafts
/// in between, so it should observe every draft the app gives, in order. [`TextField::synced`] observes the draft
/// each time the field is drawn or reached, which sees every value but two given within one frame; a window that
/// replaces its value in a `set` of its own calls [`FieldText::observe`] there too, and then misses none. A screen
/// adds only [`FieldText::reset`] when an editor opens.
#[derive(Debug, Default)]
pub struct FieldText {
    // Observed from the view, which holds the window's state immutably: a draft seen while drawing is still seen.
    known: RefCell<Known>,
}

#[derive(Debug, Default)]
struct Known {
    edit: TextEdit,
    unanswered: VecDeque<String>,
    seen: Option<String>,
}

impl Known {
    fn observe(&mut self, draft: &str) {
        if self.seen.as_deref() == Some(draft) {
            return;
        }
        if let Some(index) = self.unanswered.iter().position(|text| text == draft) {
            self.unanswered.drain(..=index);
        } else {
            self.unanswered.clear();
            if self.edit.text != draft {
                self.edit.replace_text(draft);
            }
        }
        self.seen = Some(draft.to_string());
    }
}

impl FieldText {
    /// Observes the app's draft as the value now holds it, taking it if it is new (see [`FieldText`]).
    pub fn observe(&self, draft: &str) {
        self.known.borrow_mut().observe(draft);
    }

    /// The field's text after observing `draft`: what to edit or read.
    pub fn synced(&mut self, draft: &str) -> &mut TextEdit {
        let known = self.known.get_mut();
        known.observe(draft);
        &mut known.edit
    }

    /// What the field holds now.
    pub fn text(&self) -> String {
        self.known.borrow().edit.text.clone()
    }

    /// Records that the field reported `text` to the app. [`TextField::synced`] calls it before `on_change`.
    pub fn reported(&mut self, text: &str) {
        let known = self.known.get_mut();
        if known.unanswered.back().is_some_and(|last| last == text) {
            return;
        }
        if known.unanswered.len() == UNANSWERED {
            known.unanswered.pop_front();
        }
        known.unanswered.push_back(text.to_string());
    }

    /// Forgets the app's drafts, so the next one is taken whatever it is. Call it when an editor opens: a draft
    /// equal to the last one observed is still a new editor's, and abandoned typing must not show through it.
    pub fn reset(&mut self) {
        let known = self.known.get_mut();
        known.unanswered.clear();
        known.seen = None;
    }

    /// The text to draw, after observing `draft`.
    fn drawn(&self, draft: &str) -> TextEdit {
        self.observe(draft);
        self.known.borrow().edit.clone()
    }
}
