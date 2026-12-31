//! The formats the export dialog offers (docs/PROJECT.md 25.2).

/// Which format, without its options: what is remembered between exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExportKind {
    #[default]
    Csv,
    Excel,
    Json,
    JsonLines,
    SqlInsert,
}

impl ExportKind {
    pub const ALL: [Self; 5] = [
        Self::Csv,
        Self::Excel,
        Self::Json,
        Self::JsonLines,
        Self::SqlInsert,
    ];

    /// The same in every language: they name file formats.
    pub fn label(self) -> &'static str {
        match self {
            Self::Csv => "CSV",
            Self::Excel => "Excel",
            Self::Json => "JSON",
            Self::JsonLines => "JSON Lines",
            Self::SqlInsert => "SQL INSERT",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Excel => "xlsx",
            Self::Json => "json",
            Self::JsonLines => "jsonl",
            Self::SqlInsert => "sql",
        }
    }

    /// As the config file keeps it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Excel => "excel",
            Self::Json => "json",
            Self::JsonLines => "json_lines",
            Self::SqlInsert => "sql_insert",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }
}

/// `path` with the extension of `kind`, when it has one that some format writes; `None` for a
/// name the user chose otherwise.
pub fn with_extension(path: &str, kind: ExportKind) -> Option<String> {
    let name_start = path.rfind(std::path::is_separator).map_or(0, |at| at + 1);
    let dot = path[name_start..].rfind('.').filter(|dot| *dot > 0)?;
    let (stem, extension) = path.split_at(name_start + dot + 1);
    let ours = ExportKind::ALL
        .iter()
        .any(|known| known.extension().eq_ignore_ascii_case(extension));
    ours.then(|| format!("{stem}{}", kind.extension()))
}
