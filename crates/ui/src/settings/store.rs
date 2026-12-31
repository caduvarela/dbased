//! Reads the settings of `<config dir>/dbased/config.toml`, once, before the first frame: the
//! theme and the sizes must be known then. Only the Core writes the file.

use std::{
    io,
    path::{Path, PathBuf},
};

use dbased_commands::{Correction, FileValue, LIMITS_TABLE, Limits, SettingsTable};
use etcetera::BaseStrategy as _;
use toml_edit::{DocumentMut, Item};

use super::{
    ADAPT_INDENTATION, ASK_QUERY_NAME, DENSITY, EDITOR_FONT_SIZE, FORMAT_KEYWORDS, FORMAT_STYLE,
    INTERFACE_SIZE, InterfaceSize, LANGUAGE, Language, Settings, TAB_SIZE, THEME, VALUE_COLORS,
    clamp_editor_font_size, clamp_tab_size,
    format::{FormatPreference, keywords_from_name, layout_from_name},
};
use crate::{
    look::{Density, ValueColors},
    state::{CHECK_UPDATES_KEY, ExportKind, SKIPPED_UPDATE_KEY},
    theme::ThemeChoice,
};

const FILE_NAME: &str = "config.toml";
const HISTORY_TABLE: &str = "history";
const HISTORY_KEEP: &str = "keep";
/// In `[general]`, written when an export starts.
const EXPORT_FORMAT: &str = "export_format";
/// In `[general]`; empty or missing is the default folder.
const QUERY_FOLDER: &str = "query_folder";
/// Where earlier versions kept the theme choice.
const LEGACY_THEME_FILE: &str = "theme";
#[derive(Debug)]
pub enum SettingsError {
    /// The file is not valid TOML, so it is left exactly as it is.
    Invalid(String),
    Io(io::Error),
}

impl std::fmt::Display for SettingsError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(reason) => {
                formatter.write_str(&tr!("settings.invalid_file", reason = reason))
            }
            Self::Io(error) => write!(formatter, "{error}"),
        }
    }
}

/// What was read, and why it may be incomplete.
pub struct Loaded {
    pub settings: Settings,
    /// `[history] keep`: the Core owns it, the UI only has to know it before the first frame.
    pub keep_history: bool,
    pub export_format: ExportKind,
    pub query_folder: Option<PathBuf>,
    /// Whether new versions may be asked for; `None` while the question was not answered.
    pub check_updates: Option<bool>,
    /// The version the user asked not to hear of again.
    pub skipped_update: Option<String>,
    /// `[limits]`: written by the Core, needed here before the first frame.
    pub limits: Limits,
    /// The keys of `[limits]` that are not used as the file writes them.
    pub corrections: Vec<Correction>,
    pub problem: Option<SettingsError>,
}

/// The config directory is injected, so tests never touch the user's.
#[derive(Debug, Clone)]
pub struct SettingsStore {
    directory: PathBuf,
}

impl SettingsStore {
    pub fn in_config_dir() -> Option<Self> {
        let strategy = etcetera::choose_base_strategy().ok()?;
        Some(Self::at(&strategy.config_dir().join("dbased")))
    }

    pub fn at(directory: &Path) -> Self {
        Self {
            directory: directory.to_path_buf(),
        }
    }

    /// Never fails: a missing, unreadable or unknown value is its default.
    pub fn load(&self) -> Loaded {
        // @NOTE: read first: the Core moves it into the config at startup, and reading it
        // second could find it gone and the config not yet read.
        let legacy = self.legacy_theme();
        let (document, problem) = match self.read() {
            Ok(document) => (document, None),
            Err(error) => (DocumentMut::new(), Some(error)),
        };
        let mut settings = settings_in(&document);
        let has_theme = appearance(&document, THEME).is_some();
        if let Some(theme) = legacy.filter(|_| !has_theme) {
            settings.theme = theme;
        }
        let (limits, corrections) = limits_in(&document);
        Loaded {
            settings,
            keep_history: keeps_history(&document),
            export_format: export_format(&document),
            query_folder: query_folder(&document),
            check_updates: general(&document, CHECK_UPDATES_KEY).and_then(Item::as_bool),
            skipped_update: general(&document, SKIPPED_UPDATE_KEY)
                .and_then(Item::as_str)
                .map(str::to_owned),
            limits,
            corrections,
            problem,
        }
    }

    fn path(&self) -> PathBuf {
        self.directory.join(FILE_NAME)
    }

    fn read(&self) -> Result<DocumentMut, SettingsError> {
        let text = match std::fs::read_to_string(self.path()) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(SettingsError::Io(error)),
        };
        text.parse::<DocumentMut>()
            .map_err(|error| SettingsError::Invalid(error.to_string().trim().to_string()))
    }

    fn legacy_theme(&self) -> Option<ThemeChoice> {
        let saved = std::fs::read_to_string(self.directory.join(LEGACY_THEME_FILE)).ok()?;
        ThemeChoice::from_name(saved.trim())
    }
}

fn keeps_history(document: &DocumentMut) -> bool {
    document
        .get(HISTORY_TABLE)
        .and_then(Item::as_table_like)
        .and_then(|history| history.get(HISTORY_KEEP))
        .and_then(Item::as_bool)
        .unwrap_or(true)
}

fn export_format(document: &DocumentMut) -> ExportKind {
    document
        .get(SettingsTable::General.name())
        .and_then(Item::as_table_like)
        .and_then(|general| general.get(EXPORT_FORMAT))
        .and_then(Item::as_str)
        .and_then(ExportKind::from_name)
        .unwrap_or_default()
}

fn general<'a>(document: &'a DocumentMut, key: &str) -> Option<&'a Item> {
    document
        .get(SettingsTable::General.name())?
        .as_table_like()?
        .get(key)
}

fn query_folder(document: &DocumentMut) -> Option<PathBuf> {
    let folder = PathBuf::from(general(document, QUERY_FOLDER)?.as_str()?);
    // @NOTE: a relative one would be somewhere different at each start.
    folder.is_absolute().then_some(folder)
}

fn limits_in(document: &DocumentMut) -> (Limits, Vec<Correction>) {
    let table = document.get(LIMITS_TABLE).and_then(Item::as_table_like);
    Limits::read(|name| match table.and_then(|table| table.get(name)) {
        None => FileValue::Missing,
        Some(item) => item
            .as_integer()
            .map_or(FileValue::Other, FileValue::Integer),
    })
}

fn appearance<'a>(document: &'a DocumentMut, key: &str) -> Option<&'a Item> {
    document
        .get(SettingsTable::Appearance.name())?
        .as_table_like()?
        .get(key)
}

fn settings_in(document: &DocumentMut) -> Settings {
    let defaults = Settings::default();
    let theme = appearance(document, THEME)
        .and_then(Item::as_str)
        .and_then(ThemeChoice::from_name);
    let editor_font_size = appearance(document, EDITOR_FONT_SIZE)
        .and_then(Item::as_integer)
        .and_then(|size| u16::try_from(size).ok())
        .map(clamp_editor_font_size);
    let interface_size = appearance(document, INTERFACE_SIZE)
        .and_then(Item::as_str)
        .and_then(|name| {
            InterfaceSize::ALL
                .into_iter()
                .find(|size| size.name() == name)
        });
    let tab_size = appearance(document, TAB_SIZE)
        .and_then(Item::as_integer)
        .and_then(|size| u8::try_from(size).ok())
        .map(clamp_tab_size);
    let adapt_indentation = appearance(document, ADAPT_INDENTATION).and_then(Item::as_bool);
    let language = document
        .get(SettingsTable::General.name())
        .and_then(Item::as_table_like)
        .and_then(|general| general.get(LANGUAGE))
        .and_then(Item::as_str)
        .and_then(|name| {
            Language::ALL
                .into_iter()
                .find(|language| language.name() == name)
        });
    let density = appearance(document, DENSITY)
        .and_then(Item::as_str)
        .and_then(Density::from_name);
    let value_colors = appearance(document, VALUE_COLORS)
        .and_then(Item::as_str)
        .and_then(ValueColors::from_name);
    Settings {
        language: language.unwrap_or(defaults.language),
        theme: theme.unwrap_or(defaults.theme),
        editor_font_size: editor_font_size.unwrap_or(defaults.editor_font_size),
        interface_size: interface_size.unwrap_or(defaults.interface_size),
        tab_size: tab_size.unwrap_or(defaults.tab_size),
        adapt_indentation: adapt_indentation.unwrap_or(defaults.adapt_indentation),
        ask_query_name: general(document, ASK_QUERY_NAME)
            .and_then(Item::as_bool)
            .unwrap_or(defaults.ask_query_name),
        density: density.unwrap_or(defaults.density),
        value_colors: value_colors.unwrap_or(defaults.value_colors),
        format: format_preference(document),
    }
}

fn format_preference(document: &DocumentMut) -> FormatPreference {
    let layout = appearance(document, FORMAT_STYLE)
        .and_then(Item::as_str)
        .and_then(layout_from_name);
    let keywords = appearance(document, FORMAT_KEYWORDS)
        .and_then(Item::as_str)
        .and_then(keywords_from_name);
    FormatPreference {
        layout: layout.unwrap_or_default(),
        keywords: keywords.unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use dbased_commands::{LimitKey, SettingValue};
    use dbased_sql::{FormatLayout, KeywordCase};

    use super::super::Setting;
    use super::*;

    fn store_with(config: &str) -> (tempfile::TempDir, SettingsStore) {
        let directory = tempfile::tempdir().unwrap();
        let store = SettingsStore::at(directory.path());
        std::fs::write(store.path(), config).unwrap();
        (directory, store)
    }

    fn text(store: &SettingsStore) -> String {
        std::fs::read_to_string(store.path()).unwrap()
    }

    #[test]
    fn a_missing_file_gives_the_defaults_and_is_not_created() {
        let directory = tempfile::tempdir().unwrap();
        let store = SettingsStore::at(directory.path());

        let loaded = store.load();

        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.problem.is_none());
        assert!(!store.path().exists());
    }

    // @NOTE: the Core writes these entries; this is the reading side of the same names.
    #[test]
    fn what_is_sent_to_be_saved_is_read_back() {
        let changes = [
            Setting::Language(Language::Portuguese),
            Setting::Theme(ThemeChoice::System),
            Setting::EditorFontSize(18),
            Setting::InterfaceSize(InterfaceSize::Large),
            Setting::TabSize(2),
            Setting::AdaptIndentation(false),
            Setting::Density(Density::Comfortable),
            Setting::ValueColors(ValueColors::Vivid),
            Setting::FormatStyle(FormatLayout::River),
            Setting::FormatKeywords(KeywordCase::Keep),
        ];
        let mut document = DocumentMut::new();
        let mut expected = Settings::default();
        for change in changes {
            let (table, key, value) = change.entry();
            let table = document
                .entry(table.name())
                .or_insert_with(|| Item::Table(toml_edit::Table::new()));
            table[key] = match value {
                SettingValue::Text(text) => toml_edit::value(text),
                SettingValue::Integer(number) => toml_edit::value(number),
                SettingValue::Boolean(flag) => toml_edit::value(flag),
            };
            expected.apply(change);
        }
        let (_directory, store) = store_with(&document.to_string());

        assert_eq!(store.load().settings, expected);
    }

    // @NOTE: older Windows editors save both.
    #[test]
    fn the_history_is_kept_unless_the_file_says_no() {
        for (config, keep) in [
            ("", true),
            ("[history]\nkeep = false\n", false),
            ("history = { keep = false }\n", false),
            ("[history]\nkeep = \"no\"\n", true),
        ] {
            let (_directory, store) = store_with(config);

            assert_eq!(store.load().keep_history, keep, "{config}");
        }
    }

    #[test]
    fn the_query_settings_are_read_and_a_relative_folder_is_not() {
        let directory = tempfile::tempdir().unwrap();
        let store = SettingsStore::at(directory.path());
        let loaded = store.load();
        assert!(!loaded.settings.ask_query_name);
        assert_eq!(loaded.query_folder, None);

        let folder = directory.path().join("queries");
        let config = format!(
            "[general]\nask_query_name = true\nquery_folder = '{}'\n",
            folder.display()
        );
        std::fs::write(store.path(), config).unwrap();
        let loaded = store.load();
        assert!(loaded.settings.ask_query_name);
        assert_eq!(loaded.query_folder, Some(folder));

        for config in [
            "[general]\nquery_folder = \"\"\n",
            "[general]\nquery_folder = \"a/b\"\n",
        ] {
            std::fs::write(store.path(), config).unwrap();
            assert_eq!(store.load().query_folder, None, "{config}");
        }
    }

    #[test]
    fn the_last_export_format_is_read_and_an_unknown_one_is_csv() {
        for (config, expected) in [
            ("", ExportKind::Csv),
            (
                "[general]\nexport_format = \"json_lines\"\n",
                ExportKind::JsonLines,
            ),
            ("[general]\nexport_format = \"parquet\"\n", ExportKind::Csv),
        ] {
            let (_directory, store) = store_with(config);

            assert_eq!(store.load().export_format, expected, "{config}");
        }
    }

    // @NOTE: the Core reads and writes the same section; this is the reading side.
    #[test]
    fn the_limits_are_read_and_a_bad_one_is_told_without_touching_the_file() {
        let config = "[limits]\ncopy_mb = 25\nmax_rows = 1\nsearch_results = \"many\"\n";
        let (_directory, store) = store_with(config);

        let loaded = store.load();

        assert_eq!(loaded.limits.get(LimitKey::CopyMb), 25);
        assert_eq!(loaded.limits.get(LimitKey::MaxRows), 1_000);
        assert_eq!(loaded.limits.get(LimitKey::SearchResults), 50);
        let told: Vec<_> = loaded.corrections.iter().map(|one| one.key).collect();
        assert_eq!(told, [LimitKey::MaxRows, LimitKey::SearchResults]);
        assert_eq!(text(&store), config);
    }

    #[test]
    fn a_byte_order_mark_and_windows_line_breaks_are_read() {
        let (_directory, store) = store_with("\u{feff}[appearance]\r\ntheme = \"light\"\r\n");

        assert!(store.load().problem.is_none());
        assert_eq!(store.load().settings.theme, ThemeChoice::Light);
    }

    #[test]
    fn an_unknown_value_is_the_default_and_stays_in_the_file() {
        let config = "[appearance]\ntheme = \"solarized\"\neditor_font_size = 900\n";
        let (_directory, store) = store_with(config);

        let loaded = store.load();

        assert_eq!(loaded.settings.theme, ThemeChoice::Dark);
        assert_eq!(loaded.settings.editor_font_size, 40);
        assert!(loaded.problem.is_none());
        assert_eq!(text(&store), config);
    }

    #[test]
    fn the_format_choices_are_read_and_an_unknown_one_is_the_default() {
        let table = [
            ("", FormatLayout::Standard, KeywordCase::Upper),
            (
                "format_style = \"river\"\nformat_keywords = \"lower\"",
                FormatLayout::River,
                KeywordCase::Lower,
            ),
            (
                "format_style = \"standard\"\nformat_keywords = \"keep\"",
                FormatLayout::Standard,
                KeywordCase::Keep,
            ),
            (
                "format_style = \"waterfall\"\nformat_keywords = \"upper\"",
                FormatLayout::Standard,
                KeywordCase::Upper,
            ),
            (
                "format_style = 2\nformat_keywords = \"Title\"",
                FormatLayout::Standard,
                KeywordCase::Upper,
            ),
        ];
        for (lines, layout, keywords) in table {
            let (_directory, store) = store_with(&format!("[appearance]\ntab_size = 2\n{lines}\n"));

            let loaded = store.load();

            assert!(loaded.problem.is_none(), "{lines}");
            assert_eq!(loaded.settings.format.layout, layout, "{lines}");
            assert_eq!(loaded.settings.format.keywords, keywords, "{lines}");
            assert_eq!(loaded.settings.tab_size, 2, "{lines}");
        }
    }

    #[test]
    fn a_tab_size_out_of_range_is_clamped_and_a_wrong_type_is_the_default() {
        let table = [
            ("tab_size = 0", 1, true),
            ("tab_size = 1", 1, true),
            ("tab_size = 5", 5, true),
            ("tab_size = 90", 8, true),
            ("tab_size = -2", 4, true),
            ("tab_size = 1000", 4, true),
            ("tab_size = \"2\"", 4, true),
            ("adapt_indentation = \"no\"", 4, true),
            ("adapt_indentation = false", 4, false),
        ];
        for (line, tab_size, adapt) in table {
            let (_directory, store) = store_with(&format!("[appearance]\n{line}\n"));

            let settings = store.load().settings;

            assert_eq!(settings.tab_size, tab_size, "{line}");
            assert_eq!(settings.adapt_indentation, adapt, "{line}");
        }
    }

    #[test]
    fn an_invalid_file_is_reported_and_left_alone() {
        let config = "[appearance\ntheme = ";
        let (_directory, store) = store_with(config);

        assert!(matches!(
            store.load().problem,
            Some(SettingsError::Invalid(_))
        ));
        assert_eq!(text(&store), config);
    }

    #[test]
    fn the_old_theme_file_is_used_until_the_config_has_a_theme() {
        let (directory, store) = store_with("# kept\n");
        let legacy = directory.path().join(LEGACY_THEME_FILE);
        std::fs::write(&legacy, "light").unwrap();

        assert_eq!(store.load().settings.theme, ThemeChoice::Light);
        assert!(legacy.exists());
        assert_eq!(text(&store), "# kept\n");

        std::fs::write(store.path(), "[appearance]\ntheme = \"system\"\n").unwrap();
        assert_eq!(store.load().settings.theme, ThemeChoice::System);
    }
}
