//! Dictionary: the words, their strengths and apps, and the add card.
//!
//! The screen names a word by its key and an app by its folded executable name, so an action always names what the
//! dictionary itself keys by. The apps offered for a word are those an entry already names, then those seen in front
//! during this run, newest first (ruling A15), and no others (A22); choosing one the dictionary does not know registers
//! it there and then, as on the Mac. The add card's problem is what the store would refuse about the draft as it
//! stands (A21), unless the last change was refused, which is said until the draft changes.

use std::collections::BTreeSet;

use sorello_dictionary::{
    APP_CAPACITY, App, AppId, CAPACITY, ChangeError, Dictionary, Edit, EditRefusal, Entry,
    EntryError, MAX_SCALARS, MAX_WORDS,
};
use sorello_ui::screens::dictionary::{
    AppId as UiAppId, AppLimit, DictionaryAction, DictionaryProblem, DictionaryValue,
    StrengthPreset, WordDraft as UiWordDraft, WordId, WordRow,
};

use crate::effects::{DraftChange, Effect};
use crate::facts::{Facts, PRESETS, WordDraft, preset_strength};

/// What Dictionary shows.
pub(crate) fn value(facts: &Facts) -> DictionaryValue {
    let dictionary = &facts.dictionary;
    let draft = &facts.drafts.word;
    DictionaryValue {
        words: dictionary
            .entries()
            .iter()
            .map(|entry| WordRow {
                id: WordId(entry.key().as_str().to_owned()),
                text: entry.text().to_owned(),
                strength: nearest_preset(entry.strength()),
                apps: dictionary
                    .apps_of(entry.key())
                    .iter()
                    .map(|id| limit(facts, id))
                    .collect(),
            })
            .collect(),
        capacity: CAPACITY,
        known_apps: offered(facts),
        draft: UiWordDraft {
            text: draft.text.clone(),
            strength: draft.strength,
            apps: draft.apps.clone(),
            problem: facts
                .drafts
                .dictionary_refusal
                .map(problem)
                .or(facts.word_problem.map(refused)),
        },
        editable: facts.can_edit,
    }
}

/// What an action on Dictionary asks for.
pub(crate) fn effects(facts: &Facts, action: DictionaryAction) -> Vec<Effect> {
    let draft = &facts.drafts.word;
    match action {
        DictionaryAction::EditDraft(text) => vec![word(WordDraft {
            text,
            ..draft.clone()
        })],
        DictionaryAction::SetDraftStrength(strength) => vec![word(WordDraft {
            strength,
            ..draft.clone()
        })],
        DictionaryAction::SetDraftApps(apps) => {
            // A refused registration ends the list, so the draft never holds an app the dictionary does not know.
            let mut effects = registrations(facts, &apps);
            effects.push(word(WordDraft {
                apps,
                ..draft.clone()
            }));
            effects
        }
        // As on the Mac: the next word starts empty, everywhere, at the strength just used.
        DictionaryAction::Add => vec![
            Effect::Dictionary(draft.save()),
            word(WordDraft {
                text: String::new(),
                strength: draft.strength,
                apps: Vec::new(),
            }),
        ],
        DictionaryAction::SetStrength(id, strength) => match entry(&facts.dictionary, &id) {
            Some(entry) => vec![Effect::Dictionary(Edit::Save {
                text: entry.text().to_owned(),
                strength: preset_strength(strength),
                apps: facts.dictionary.apps_of(entry.key()).into_iter().collect(),
                replacing: Some(entry.key().clone()),
            })],
            None => Vec::new(),
        },
        DictionaryAction::SetApps(id, chosen) => match entry(&facts.dictionary, &id) {
            Some(entry) => {
                let mut effects = registrations(facts, &chosen);
                effects.push(Effect::Dictionary(Edit::Save {
                    text: entry.text().to_owned(),
                    strength: entry.strength(),
                    apps: chosen.iter().filter_map(|id| AppId::new(&id.0)).collect(),
                    replacing: Some(entry.key().clone()),
                }));
                effects
            }
            None => Vec::new(),
        },
        DictionaryAction::Delete(id) => match entry(&facts.dictionary, &id) {
            Some(entry) => vec![Effect::Dictionary(Edit::Remove(entry.key().clone()))],
            None => Vec::new(),
        },
    }
}

fn word(draft: WordDraft) -> Effect {
    Effect::Draft(DraftChange::Word(draft))
}

/// The entry a row names, if it is still there: a row on a screen drawn before a change may name one that is gone.
fn entry<'a>(dictionary: &'a Dictionary, id: &WordId) -> Option<&'a Entry> {
    dictionary
        .entries()
        .iter()
        .find(|entry| entry.key().as_str() == id.0)
}

/// The apps the menus offer (ruling A15): those an entry names, in the order the dictionary came to know them, as the
/// Mac lists the dictionary's apps; then those seen in front during this run, newest first. Each once, where it first
/// comes.
fn offered(facts: &Facts) -> Vec<AppLimit> {
    let dictionary = &facts.dictionary;
    let named: BTreeSet<AppId> = dictionary
        .entries()
        .iter()
        .flat_map(|entry| dictionary.apps_of(entry.key()))
        .collect();
    let mut offered: Vec<AppLimit> = Vec::new();
    let seen = facts.seen_apps.iter();
    let known = dictionary
        .apps()
        .iter()
        .filter(|app| named.contains(app.id()));
    for app in known.chain(seen) {
        if !offered.iter().any(|shown| shown.id.0 == app.id().as_str()) {
            offered.push(AppLimit {
                id: UiAppId(app.id().as_str().to_owned()),
                name: name(facts, app.id(), app.name()).to_owned(),
            });
        }
    }
    offered
}

/// How a word's app is shown: by the name the dictionary keeps for it, or, for an id it does not know (which a valid
/// dictionary never holds), by the id itself, as the screen does for an app it cannot name.
fn limit(facts: &Facts, id: &AppId) -> AppLimit {
    AppLimit {
        id: UiAppId(id.as_str().to_owned()),
        name: name(facts, id, id.as_str()).to_owned(),
    }
}

/// The name the dictionary keeps for `id`, so a menu and a word's chips agree; `otherwise` for an app it does not
/// know.
fn name<'a>(facts: &'a Facts, id: &AppId, otherwise: &'a str) -> &'a str {
    facts
        .dictionary
        .apps()
        .iter()
        .find(|app| app.id() == id)
        .map_or(otherwise, App::name)
}

/// The registrations choosing `chosen` needs: one for each app seen in front that the dictionary does not know yet.
/// An id that is neither known nor seen gets none, and the dictionary refuses a word limited to it.
fn registrations(facts: &Facts, chosen: &[UiAppId]) -> Vec<Effect> {
    let known = facts.dictionary.apps();
    let chosen: BTreeSet<AppId> = chosen.iter().filter_map(|id| AppId::new(&id.0)).collect();
    chosen
        .iter()
        .filter(|id| !known.iter().any(|app| app.id() == *id))
        .filter_map(|id| facts.seen_apps.iter().find(|seen| seen.id() == id))
        .map(|seen| Effect::Dictionary(Edit::RegisterApp(seen.clone())))
        .collect()
}

/// The preset a stored strength is shown as: the nearest by difference, the weaker on a tie (the Mac's rule).
fn nearest_preset(strength: f32) -> StrengthPreset {
    let mut nearest = PRESETS[0];
    for (preset, kept) in PRESETS {
        if (kept - strength).abs() < (nearest.1 - strength).abs() {
            nearest = (preset, kept);
        }
    }
    nearest.0
}

/// How the screen says why a change was not made.
fn problem(error: ChangeError) -> DictionaryProblem {
    match error {
        ChangeError::Refused(refusal) => refused(refusal),
        ChangeError::NotSaved => DictionaryProblem::NotSaved,
    }
}

/// How the screen says why an edit is refused, whether the store said so before it was made or when it was.
fn refused(refusal: EditRefusal) -> DictionaryProblem {
    match refusal {
        EditRefusal::NoVocabulary => DictionaryProblem::NeedsModel,
        EditRefusal::Invalid(EntryError::Empty) => DictionaryProblem::Empty,
        EditRefusal::Invalid(EntryError::TooManyWords) => {
            DictionaryProblem::TooManyWords(MAX_WORDS)
        }
        EditRefusal::Invalid(EntryError::TooLong) => DictionaryProblem::TooLong(MAX_SCALARS),
        EditRefusal::Invalid(EntryError::NoLetter) => DictionaryProblem::NoLetter,
        EditRefusal::Invalid(EntryError::Unencodable) | EditRefusal::InvalidKey => {
            DictionaryProblem::Unencodable
        }
        EditRefusal::Full => DictionaryProblem::Full(CAPACITY),
        EditRefusal::AppsFull => DictionaryProblem::AppsFull(APP_CAPACITY),
        // Neither can come from this screen: it saves only presets, and registers an app when it is chosen. Only a
        // stale screen reaches them; the change was not made, which is what `NotSaved` says.
        EditRefusal::Invalid(EntryError::BadStrength) | EditRefusal::UnknownApp => {
            DictionaryProblem::NotSaved
        }
    }
}
