//! Where the text of a query tab is written (docs/PROJECT.md 32.7). The Core writes it.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use crate::safe_file_stem;

/// The extension of a query file the app names itself.
pub const QUERY_EXTENSION: &str = "sql";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryTarget {
    /// The tab's own file, or the one picked in a dialog: its content is replaced. With
    /// `expected`, only while the file still holds what that stamp says.
    File {
        file: PathBuf,
        expected: Option<FileStamp>,
    },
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

/// What a query file held when it was last written. Taken from the content, not the clock:
/// a file only touched is the same file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub length: u64,
    pub hash: u64,
}

impl FileStamp {
    pub fn of(content: &[u8]) -> Self {
        // @NOTE: FNV-1a, written out because the stamp is kept with the session and the
        // standard hasher may change between toolchains.
        const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
        const PRIME: u64 = 0x0100_0000_01b3;
        let hash = content.iter().fold(OFFSET, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(PRIME)
        });
        Self {
            length: content.len() as u64,
            hash,
        }
    }
}

/// Why a file was not written over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileConflict {
    /// Something else wrote to it since.
    Changed,
    Deleted,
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
