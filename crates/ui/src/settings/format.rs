//! The style "Format SQL" writes in (docs/PROJECT.md 33.6): the names it is saved as, the
//! labels of its choices and what the editor tabs need of it.

use dbased_sql::{FormatLayout, FormatStyle, Indentation, KeywordCase};

use crate::i18n;

pub const LAYOUTS: [FormatLayout; 2] = [FormatLayout::Standard, FormatLayout::River];
pub const KEYWORD_CASES: [KeywordCase; 3] =
    [KeywordCase::Upper, KeywordCase::Lower, KeywordCase::Keep];

/// What the settings say about formatting, apart from the indentation of each tab.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FormatPreference {
    pub layout: FormatLayout,
    pub keywords: KeywordCase,
}

impl FormatPreference {
    pub fn style(self, indentation: Indentation) -> FormatStyle {
        FormatStyle {
            layout: self.layout,
            keywords: self.keywords,
            indentation,
        }
    }
}

pub fn layout_name(layout: FormatLayout) -> &'static str {
    match layout {
        FormatLayout::Standard => "standard",
        FormatLayout::River => "river",
    }
}

pub fn layout_from_name(name: &str) -> Option<FormatLayout> {
    LAYOUTS
        .into_iter()
        .find(|&layout| layout_name(layout) == name)
}

pub fn layout_label(layout: FormatLayout) -> &'static str {
    match layout {
        FormatLayout::Standard => i18n::text("settings.format_standard"),
        FormatLayout::River => i18n::text("settings.format_river"),
    }
}

pub fn keywords_name(keywords: KeywordCase) -> &'static str {
    match keywords {
        KeywordCase::Upper => "upper",
        KeywordCase::Lower => "lower",
        KeywordCase::Keep => "keep",
    }
}

pub fn keywords_from_name(name: &str) -> Option<KeywordCase> {
    KEYWORD_CASES
        .into_iter()
        .find(|&keywords| keywords_name(keywords) == name)
}

pub fn keywords_label(keywords: KeywordCase) -> &'static str {
    match keywords {
        KeywordCase::Upper => i18n::text("settings.keywords_upper"),
        KeywordCase::Lower => i18n::text("settings.keywords_lower"),
        KeywordCase::Keep => i18n::text("settings.keywords_keep"),
    }
}
