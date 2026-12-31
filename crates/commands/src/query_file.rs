//! Where the text of a query tab is written (docs/PROJECT.md 32.7). The Core writes it.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use crate::safe_file_stem;

/// The extension of a query file the app names itself.
pub const QUERY_EXTENSION: &str = "sql";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryTarget {
    /// The tab's own file, or the one picked in a dialog: its content is replaced.
    File(PathBuf),
    /// A new file in `folder`, which is created when missing. It is named after `name` and a
    /// number is added rather than touch a file already there.
    New { folder: PathBuf, name: String },
}

/// The text of a query. SQL can hold secrets, so only its length is ever printed.
#[derive(Clone, PartialEq, Eq)]
pub struct QueryText(pub Arc<str>);

impl fmt::Debug for QueryText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "QueryText({} bytes)", self.0.len())
    }
}

/// The name of a query as one file name every system takes, without the extension.
pub fn query_file_stem(name: &str) -> String {
    let suffix = format!(".{QUERY_EXTENSION}");
    let name = name.trim();
    let cut = name.len().saturating_sub(suffix.len());
    let has_extension = name
        .get(cut..)
        .is_some_and(|end| end.eq_ignore_ascii_case(&suffix));
    let name = if has_extension { &name[..cut] } else { name };
    if name.trim_matches(['.', ' ']).is_empty() {
        return "query".to_string();
    }
    safe_file_stem(name)
}

/// `stem.sql`, then `stem (2).sql` and so on.
pub fn numbered_query_file(stem: &str, number: u32) -> String {
    match number {
        0 | 1 => format!("{stem}.{QUERY_EXTENSION}"),
        _ => format!("{stem} ({number}).{QUERY_EXTENSION}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_name_becomes_one_safe_file_name() {
        assert_eq!(query_file_stem("Query 1"), "Query 1");
        assert_eq!(query_file_stem("report.SQL"), "report");
        assert_eq!(query_file_stem("a/b: c?"), "a_b_ c_");
        assert_eq!(query_file_stem("CON"), "_CON");
        assert_eq!(query_file_stem("aux.backup"), "_aux.backup");
        assert_eq!(query_file_stem("Lpt9.sql"), "_Lpt9");
        assert_eq!(query_file_stem("com\u{b9}"), "_com\u{b9}");
        assert_eq!(query_file_stem("notes. . "), "notes");
        for nothing in ["", "  ", "...", ".sql"] {
            assert_eq!(query_file_stem(nothing), "query", "{nothing:?}");
        }
        assert!(query_file_stem(&"ç".repeat(400)).len() <= 150);
    }

    #[test]
    fn a_number_is_added_from_the_second_on() {
        assert_eq!(numbered_query_file("Query 1", 1), "Query 1.sql");
        assert_eq!(numbered_query_file("Query 1", 2), "Query 1 (2).sql");
    }

    #[test]
    fn debug_never_prints_the_text() {
        let text = QueryText("password 'hunter2'".into());

        assert!(!format!("{text:?}").contains("hunter2"));
    }
}
