//! The session's text-rules port over `sorello-text`.

use std::sync::Arc;

use sorello_core::{Composed, DictationStyle, InsertionContext, TextRules};
use sorello_persistence::{MacroStore, Settings};
use sorello_text::CursorContext;

/// The rules the settings and macros say now, frozen, as the session takes them. Built in one place
/// (`sorello_persistence::text_rules`), so the same settings always mean the same rules.
pub(crate) fn session_rules(settings: &Settings, macros: &MacroStore) -> Arc<dyn TextRules> {
    Arc::new(FrozenRules(sorello_persistence::text_rules(
        settings, macros,
    )))
}

/// `sorello_text::TextRules` in the session's terms. The two crates each name the style, the cursor's context and
/// the result in their own words; this is the one place they meet.
struct FrozenRules(sorello_text::TextRules);

impl TextRules for FrozenRules {
    fn process(
        &self,
        transcript: &str,
        style: DictationStyle,
        context: &InsertionContext,
    ) -> Composed {
        let style = match style {
            DictationStyle::Plain => sorello_text::DictationStyle::Plain,
            DictationStyle::Prompt => sorello_text::DictationStyle::Prompt,
        };
        let context = CursorContext {
            before: context.before.as_deref(),
            after: context.after.as_deref(),
        };
        let processed = self.0.process(transcript, style, context);
        Composed {
            text: processed.text,
            press_enter: processed.press_enter,
        }
    }
}
