//! The user's preferences (docs/PROJECT.md 5.2): a handful of values, each applied at once
//! and sent to the Core to be written as it changes.

pub mod format;
mod store;

pub use store::SettingsStore;

use dbased_commands::{SettingValue, SettingsTable};
use dbased_sql::{FormatLayout, KeywordCase, MAX_INDENT};

use self::format::{FormatPreference, keywords_name, layout_name};
use crate::{
    i18n,
    look::{Density, ValueColors},
    theme::ThemeChoice,
};

pub const EDITOR_FONT_SIZES: std::ops::RangeInclusive<u16> = 8..=40;
pub const DEFAULT_EDITOR_FONT_SIZE: u16 = 13;
const DEFAULT_TAB_SIZE: u8 = 4;

const LANGUAGE: &str = "language";
const THEME: &str = "theme";
const EDITOR_FONT_SIZE: &str = "editor_font_size";
const INTERFACE_SIZE: &str = "interface_size";
const TAB_SIZE: &str = "tab_size";
const ADAPT_INDENTATION: &str = "adapt_indentation";
const ASK_QUERY_NAME: &str = "ask_query_name";
const DENSITY: &str = "density";
const VALUE_COLORS: &str = "value_colors";
const FORMAT_STYLE: &str = "format_style";
const FORMAT_KEYWORDS: &str = "format_keywords";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub language: Language,
    pub theme: ThemeChoice,
    pub editor_font_size: u16,
    pub interface_size: InterfaceSize,
    pub tab_size: u8,
    pub adapt_indentation: bool,
    /// `Ctrl+S` on a tab without a file opens the system's dialog.
    pub ask_query_name: bool,
    pub density: Density,
    pub value_colors: ValueColors,
    pub format: FormatPreference,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::default(),
            theme: ThemeChoice::default(),
            editor_font_size: DEFAULT_EDITOR_FONT_SIZE,
            interface_size: InterfaceSize::default(),
            tab_size: DEFAULT_TAB_SIZE,
            adapt_indentation: true,
            ask_query_name: false,
            density: Density::default(),
            value_colors: ValueColors::default(),
            format: FormatPreference::default(),
        }
    }
}

/// One changed value, the unit that is applied and saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Language(Language),
    Theme(ThemeChoice),
    EditorFontSize(u16),
    InterfaceSize(InterfaceSize),
    TabSize(u8),
    AdaptIndentation(bool),
    AskQueryName(bool),
    Density(Density),
    ValueColors(ValueColors),
    FormatStyle(FormatLayout),
    FormatKeywords(KeywordCase),
}

/// What the settings say about indenting, as the editor tabs need it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndentPreference {
    pub tab_size: u8,
    /// A text already indented keeps its own indentation.
    pub adapt: bool,
}

impl Default for IndentPreference {
    fn default() -> Self {
        Settings::default().indentation()
    }
}

impl Setting {
    /// The table, key and value the config file keeps it as.
    pub fn entry(self) -> (SettingsTable, &'static str, SettingValue) {
        let text = |value: &str| SettingValue::Text(value.to_string());
        match self {
            Self::Language(language) => (SettingsTable::General, LANGUAGE, text(language.name())),
            Self::Theme(theme) => (SettingsTable::Appearance, THEME, text(theme.name())),
            Self::EditorFontSize(size) => (
                SettingsTable::Appearance,
                EDITOR_FONT_SIZE,
                SettingValue::Integer(i64::from(size)),
            ),
            Self::InterfaceSize(size) => {
                (SettingsTable::Appearance, INTERFACE_SIZE, text(size.name()))
            }
            Self::TabSize(size) => (
                SettingsTable::Appearance,
                TAB_SIZE,
                SettingValue::Integer(i64::from(size)),
            ),
            Self::AdaptIndentation(adapt) => (
                SettingsTable::Appearance,
                ADAPT_INDENTATION,
                SettingValue::Boolean(adapt),
            ),
            Self::AskQueryName(ask) => (
                SettingsTable::General,
                ASK_QUERY_NAME,
                SettingValue::Boolean(ask),
            ),
            Self::Density(density) => (SettingsTable::Appearance, DENSITY, text(density.name())),
            Self::ValueColors(colors) => {
                (SettingsTable::Appearance, VALUE_COLORS, text(colors.name()))
            }
            Self::FormatStyle(layout) => (
                SettingsTable::Appearance,
                FORMAT_STYLE,
                text(layout_name(layout)),
            ),
            Self::FormatKeywords(keywords) => (
                SettingsTable::Appearance,
                FORMAT_KEYWORDS,
                text(keywords_name(keywords)),
            ),
        }
    }
}

impl Settings {
    pub fn apply(&mut self, setting: Setting) {
        match setting {
            Setting::Language(language) => self.language = language,
            Setting::Theme(theme) => self.theme = theme,
            Setting::EditorFontSize(size) => self.editor_font_size = clamp_editor_font_size(size),
            Setting::InterfaceSize(size) => self.interface_size = size,
            Setting::TabSize(size) => self.tab_size = clamp_tab_size(size),
            Setting::AdaptIndentation(adapt) => self.adapt_indentation = adapt,
            Setting::AskQueryName(ask) => self.ask_query_name = ask,
            Setting::Density(density) => self.density = density,
            Setting::ValueColors(colors) => self.value_colors = colors,
            Setting::FormatStyle(layout) => self.format.layout = layout,
            Setting::FormatKeywords(keywords) => self.format.keywords = keywords,
        }
    }

    pub fn indentation(self) -> IndentPreference {
        IndentPreference {
            tab_size: self.tab_size,
            adapt: self.adapt_indentation,
        }
    }
}

fn clamp_editor_font_size(size: u16) -> u16 {
    size.clamp(*EDITOR_FONT_SIZES.start(), *EDITOR_FONT_SIZES.end())
}

fn clamp_tab_size(size: u8) -> u8 {
    size.clamp(1, MAX_INDENT)
}

/// The size of the interface text, which the spacing in rems follows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum InterfaceSize {
    Small,
    #[default]
    Default,
    Large,
}

impl InterfaceSize {
    pub const ALL: [Self; 3] = [Self::Small, Self::Default, Self::Large];

    pub fn font_size(self) -> f32 {
        match self {
            Self::Small => 14.0,
            Self::Default => 16.0,
            Self::Large => 18.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Small => crate::i18n::text("settings.size_small"),
            Self::Default => crate::i18n::text("settings.size_default"),
            Self::Large => crate::i18n::text("settings.size_large"),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Default => "default",
            Self::Large => "large",
        }
    }
}

/// The language of the interface.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    System,
    English,
    Portuguese,
}

impl Language {
    pub const ALL: [Self; 3] = [Self::System, Self::English, Self::Portuguese];

    /// The locale to show the interface in.
    pub fn locale(self) -> &'static str {
        match self {
            Self::System => i18n::system_locale(),
            Self::English => i18n::ENGLISH,
            Self::Portuguese => i18n::PORTUGUESE,
        }
    }

    /// Each language is named in itself, so it is found by someone who reads no other.
    pub fn label(self) -> &'static str {
        match self {
            Self::System => i18n::text("settings.language_system"),
            Self::English => "English",
            Self::Portuguese => "Português (Brasil)",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::English => i18n::ENGLISH,
            Self::Portuguese => i18n::PORTUGUESE,
        }
    }
}
