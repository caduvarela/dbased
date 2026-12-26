//! A preference the UI asks the Core to write (docs/PROJECT.md 5.2). What a value means stays
//! in the UI.

/// There is no table for connections, so a setting cannot damage them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTable {
    General,
    Appearance,
}

impl SettingsTable {
    pub fn name(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Appearance => "appearance",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingValue {
    Text(String),
    Integer(i64),
    Boolean(bool),
}
