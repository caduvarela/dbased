//! Where in the script the server said a statement failed (docs/PROJECT.md 11.1).

use std::{collections::HashMap, ops::Range};

use dbased_commands::{DatabaseError, RequestId, StatementSpan, TabId};

/// An error position, ready to underline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorMarker {
    /// Distinguishes this marker from any earlier one.
    pub serial: u64,
    /// The script as it ran; `range` means nothing in any other text.
    pub script: String,
    /// Bytes of `script`.
    pub range: Range<usize>,
    pub message: String,
}

/// The scripts being executed and the error each tab shows.
#[derive(Debug, Default)]
pub struct ErrorMarkers {
    submitted: HashMap<RequestId, (TabId, String)>,
    markers: HashMap<TabId, ErrorMarker>,
    serial: u64,
}

impl ErrorMarkers {
    pub fn get(&self, tab: TabId) -> Option<&ErrorMarker> {
        self.markers.get(&tab)
    }

    /// A run starts: the previous run's marker goes away.
    pub fn submitted(&mut self, request: RequestId, tab: TabId, script: String) {
        self.markers.remove(&tab);
        self.submitted.insert(request, (tab, script));
    }

    pub fn finished(&mut self, request: RequestId) {
        self.submitted.remove(&request);
    }

    /// The statement at `span` of the run `request` failed with `error`.
    pub fn failed(&mut self, request: RequestId, span: StatementSpan, error: &DatabaseError) {
        let Some((tab, script)) = self.submitted.get(&request) else {
            return;
        };
        let Some(position) = error.position else {
            return;
        };
        let Some(range) = error_range(script, span, position) else {
            return;
        };
        self.serial += 1;
        let marker = ErrorMarker {
            serial: self.serial,
            script: script.clone(),
            range,
            message: error.message.clone(),
        };
        self.markers.insert(*tab, marker);
    }

    /// Removes the tab's marker; true when there was one.
    pub fn clear(&mut self, tab: TabId) -> bool {
        self.markers.remove(&tab).is_some()
    }

    /// The tab is gone.
    pub fn forget(&mut self, tab: TabId) {
        self.markers.remove(&tab);
        self.submitted.retain(|_, (owner, _)| *owner != tab);
    }
}

/// The bytes of `script` to underline for the 1-based character `position` in the
/// statement at `span`: the word starting there, or else that one character. A position
/// past the end (an unexpected end of input) marks the statement's last character.
pub fn error_range(script: &str, span: StatementSpan, position: u32) -> Option<Range<usize>> {
    let statement = script.get(span.start..span.end)?;
    let index = usize::try_from(position).ok()?.checked_sub(1)?;
    let (offset, first) = statement.char_indices().nth(index).or_else(|| {
        statement
            .char_indices()
            .rev()
            .find(|(_, character)| !character.is_whitespace())
    })?;
    let rest = &statement[offset..];
    let length = if is_word(first) {
        rest.find(|character| !is_word(character))
            .unwrap_or(rest.len())
    } else {
        first.len_utf8()
    };
    let start = span.start + offset;
    Some(start..start + length)
}

fn is_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(start: usize, end: usize) -> StatementSpan {
        StatementSpan {
            index: 0,
            start,
            end,
        }
    }

    fn marked(script: &str, start: usize, position: u32) -> Option<&str> {
        error_range(script, span(start, script.len()), position).map(|range| &script[range])
    }

    #[test]
    fn the_word_at_the_position_is_marked() {
        assert_eq!(marked("selec * from t", 0, 1), Some("selec"));
        assert_eq!(marked("select * form t", 0, 10), Some("form"));
        assert_eq!(marked("select a_1b, c", 0, 8), Some("a_1b"));
    }

    #[test]
    fn punctuation_marks_a_single_character() {
        assert_eq!(marked("select ,, 1", 0, 8), Some(","));
    }

    #[test]
    fn the_position_counts_from_the_statement_start() {
        assert_eq!(marked("select 1; selec 2", 10, 1), Some("selec"));
    }

    #[test]
    fn positions_count_characters_not_bytes() {
        let script = "select 'ção ✓ 𝄞' frm t";
        assert_eq!(marked(script, 0, 18), Some("frm"));
        let script = "-- héllo\nselect 1; select ñandú from t";
        let start = script.rfind("select").unwrap_or_default();
        assert_eq!(marked(script, start, 8), Some("ñandú"));
    }

    #[test]
    fn a_multi_byte_symbol_is_marked_whole() {
        assert_eq!(marked("select ✓", 0, 8), Some("✓"));
    }

    #[test]
    fn a_position_past_the_end_marks_the_last_character() {
        assert_eq!(marked("select (é  ", 0, 40), Some("é"));
    }

    #[test]
    fn positions_that_cannot_be_placed_mark_nothing() {
        assert_eq!(marked("select 1", 0, 0), None);
        assert_eq!(marked("   ", 0, 9), None);
        assert_eq!(error_range("é", span(1, 2), 1), None);
        assert_eq!(error_range("abc", span(0, 9), 1), None);
    }

    #[test]
    fn a_new_run_and_a_closed_tab_drop_the_marker() {
        let mut markers = ErrorMarkers::default();
        let error = DatabaseError {
            sqlstate: "42601".to_string(),
            message: "syntax error".to_string(),
            detail: None,
            hint: None,
            position: Some(1),
        };
        markers.submitted(RequestId(1), TabId(1), "oops".to_string());
        markers.failed(RequestId(1), span(0, 4), &error);
        assert_eq!(markers.get(TabId(1)).map(|m| m.range.clone()), Some(0..4));
        markers.submitted(RequestId(2), TabId(1), "oops".to_string());
        assert!(markers.get(TabId(1)).is_none());
        markers.forget(TabId(1));
        markers.failed(RequestId(2), span(0, 4), &error);
        assert!(markers.get(TabId(1)).is_none());
    }
}
