//! About: the app's name and version, and a row for each section of `windows/ThirdPartyNotices.md`, the notices
//! file shipped beside the executable, which is also compiled into it and cut by its own sections, so the rows, the
//! text View shows and the file cannot disagree (ruling A14). The file is cut once, when the app starts
//! ([`Notices`]), not each time the main window's value is made.

use sorello_ui::screens::about::{
    AboutAction, AboutValue, NoticeId, NoticeRow, NoticeText, ShownNotice,
};

use crate::effects::{DraftChange, Effect};
use crate::facts::Facts;

/// The notices file, as the build found it beside this crate's workspace.
const NOTICES: &str = include_str!("../../../../ThirdPartyNotices.md");

/// The section that is the speech model's notice. Its row is the Speech model group's, titled by the model's name.
const MODEL_SECTION: &str = "The speech model";
/// The model's row's id.
const MODEL_ID: &str = "model";
/// The model's row's line: what its section says of the weights' origin and licence.
const MODEL_DETAIL: &str = "Derived from NVIDIA Parakeet v2, CC-BY-4.0. Licence and attribution.";

/// The line under each other section's row, by the section's title. Each says only what its section says. A
/// section without a line here, or a line naming a section the file lacks, fails this module's tests.
const DETAILS: [(&str, &str); 6] = [
    (
        "Rust crates",
        "Every crate the app is built from, with the licence it declares.",
    ),
    (
        "The Rust standard library",
        "Apache License 2.0 or MIT, at your option.",
    ),
    (
        "The toolchain's runtime",
        "The mingw-w64 runtime and LLVM\u{2019}s libunwind, linked into the app.",
    ),
    (
        "Rune and its fonts",
        "Rune\u{2019}s own notices, and the IBM Plex Mono and Inter fonts.",
    ),
    ("Urbanist", "SIL Open Font License 1.1."),
    (
        "Licence texts",
        "The full text of each licence the Rust crates name.",
    ),
];

/// The notices file cut into its sections once, each with the text View shows already cut for showing, so the main
/// window's value, made again on every event the app thread handles, neither scans the file (about half a megabyte)
/// nor copies a notice. The app thread makes it when the app starts and lends it through `Facts`.
pub(crate) struct Notices {
    /// The speech model's section's text, when the file has the section.
    model: Option<NoticeText>,
    /// Every other section, in the file's order: its row and its text.
    others: Vec<(NoticeRow, NoticeText)>,
}

impl Notices {
    /// The notices file compiled into the app, cut.
    pub(crate) fn bundled() -> Notices {
        Notices::cut(NOTICES)
    }

    fn cut(file: &str) -> Notices {
        let sections = sections(file);
        let model = sections
            .iter()
            .find(|section| section.title == MODEL_SECTION)
            .map(|section| NoticeText::new(section.text));
        let others = sections
            .iter()
            .filter(|section| section.title != MODEL_SECTION)
            .map(|section| {
                let row = NoticeRow {
                    id: NoticeId(slug(section.title)),
                    title: section.title.to_owned(),
                    detail: detail(section.title).to_owned(),
                };
                (row, NoticeText::new(section.text))
            })
            .collect();
        Notices { model, others }
    }
}

/// No notices, for tests that build `Facts` by hand.
#[cfg(test)]
pub(crate) static NO_NOTICES: Notices = Notices {
    model: None,
    others: Vec::new(),
};

/// What About shows: the build's name and version, the model's notice, a row for every other section of the
/// notices file in its order, and the notice asked for, while one is.
pub(crate) fn value(facts: &Facts) -> AboutValue {
    let notices = facts.notices;
    let shown = facts.drafts.notice.as_ref().and_then(|id| {
        let (title, text) = if id.0 == MODEL_ID {
            (facts.model_name, notices.model.as_ref()?)
        } else {
            let (row, text) = notices.others.iter().find(|(row, _)| row.id == *id)?;
            (row.title.as_str(), text)
        };
        Some(ShownNotice {
            id: id.clone(),
            title: title.to_owned(),
            text: text.clone(),
        })
    });
    AboutValue {
        app_name: facts.identity.display_name().to_owned(),
        version: facts.version.to_owned(),
        // A Windows build has no build number in v0: its version resource's fourth part is 0 (ruling A14).
        build: None,
        copyright: None,
        model_notice: NoticeRow {
            id: NoticeId(MODEL_ID.to_owned()),
            title: facts.model_name.to_owned(),
            detail: MODEL_DETAIL.to_owned(),
        },
        notices: notices.others.iter().map(|(row, _)| row.clone()).collect(),
        shown,
    }
}

/// What an action on About asks for: which notice is shown is a draft of the window's, like the Run Log's
/// confirmation. An id that names no notice shows nothing (`value` finds no text for it).
pub(crate) fn effects(_facts: &Facts, action: AboutAction) -> Vec<Effect> {
    match action {
        AboutAction::ShowNotice(id) => vec![Effect::Draft(DraftChange::Notice(Some(id)))],
        AboutAction::CloseNotice => vec![Effect::Draft(DraftChange::Notice(None))],
    }
}

fn detail(title: &str) -> &'static str {
    DETAILS
        .iter()
        .find(|(named, _)| *named == title)
        .map_or("", |(_, line)| line)
}

/// A section of a Markdown file: a level-two heading and the lines under it.
#[derive(Debug, PartialEq)]
struct Section<'f> {
    /// The heading's words.
    title: &'f str,
    /// The lines under the heading up to the next level-two heading, without the blank lines at either end.
    text: &'f str,
}

/// The level-two headings ("## ") of `file` and what is under each, skipping any inside a fenced code block, as
/// CommonMark reads fences: a fence opens with three or more backticks or tildes and is closed only by a line of the
/// same character, at least as many, and nothing else. (The notices file quotes other notices files whole, headings
/// and fences included, inside longer fences.) Anything before the first heading is not a section.
fn sections(file: &str) -> Vec<Section<'_>> {
    let mut found: Vec<(&str, usize, usize)> = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    let mut at = 0;
    for line in file.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let bare = line.trim_end_matches(['\n', '\r']);
        let indented = bare.trim_start_matches(' ');
        let marks = |c: char| indented.chars().take_while(|&d| d == c).count();
        match fence {
            Some((c, n)) => {
                let run = marks(c);
                if bare.len() - indented.len() <= 3 && run >= n && indented[run..].trim().is_empty()
                {
                    fence = None;
                }
            }
            None => {
                if bare.len() - indented.len() <= 3 {
                    for c in ['`', '~'] {
                        let run = marks(c);
                        if run >= 3 {
                            fence = Some((c, run));
                        }
                    }
                }
                if fence.is_none()
                    && let Some(title) = bare.strip_prefix("## ")
                {
                    if let Some(last) = found.last_mut() {
                        last.2 = start;
                    }
                    found.push((title.trim(), at, file.len()));
                }
            }
        }
    }
    found
        .into_iter()
        .map(|(title, start, end)| Section {
            title,
            text: file[start..end].trim_matches(['\n', '\r']),
        })
        .collect()
}

/// A notice's id from its section's title: lower case, words joined by hyphens ("the-rust-standard-library").
fn slug(title: &str) -> String {
    let mut id = String::new();
    for word in title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
    {
        if !id.is_empty() {
            id.push('-');
        }
        id.extend(word.chars().flat_map(char::to_lowercase));
    }
    id
}

#[cfg(test)]
mod tests {
    use super::{DETAILS, MODEL_SECTION, NOTICES, Section, sections, slug};

    #[test]
    fn every_section_the_app_names_is_in_the_file_and_every_section_has_a_line() {
        let found = sections(NOTICES);
        let titles: Vec<&str> = found.iter().map(|section| section.title).collect();
        assert!(titles.contains(&MODEL_SECTION), "{titles:?}");
        for (named, _) in DETAILS {
            assert!(
                titles.contains(&named),
                "{named} is not a section of the notices file: {titles:?}"
            );
        }
        for title in titles.iter().filter(|title| **title != MODEL_SECTION) {
            assert!(
                DETAILS.iter().any(|(named, _)| named == title),
                "the section {title} has no line"
            );
        }
    }

    #[test]
    fn headings_inside_fences_are_text_and_a_fence_closes_only_on_its_own_kind() {
        let file = "Before.\n\n## One\n\nFirst.\n\n````text\n## Not a section\n```\nstill quoted\n````\n\n\
                    ~~~\n## Nor this\n~~~\n\n## Two\nSecond.\n";
        assert_eq!(
            sections(file),
            vec![
                Section {
                    title: "One",
                    text: "First.\n\n````text\n## Not a section\n```\nstill quoted\n````\n\n~~~\n## Nor this\n~~~",
                },
                Section {
                    title: "Two",
                    text: "Second."
                },
            ]
        );
    }

    #[test]
    fn ids_are_the_titles_words_in_lower_case() {
        assert_eq!(slug("The toolchain's runtime"), "the-toolchain-s-runtime");
        assert_eq!(slug("Rune and its fonts"), "rune-and-its-fonts");
    }
}
