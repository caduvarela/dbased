//! What a strip says about a selection and its copy (docs/PROJECT.md 22.3).

use dbased_commands::{CopyFormat, CopyNote};

use super::CopyStatus;
use crate::state::{Extent, GridSelection, format::format_bytes};

/// "3 rows × 2 columns (6 cells)", only when more than one cell is selected.
/// `has_more` tells that the table or the result was not loaded to its end.
pub fn selection_text(
    selection: &GridSelection,
    extent: Extent,
    hidden: &[usize],
    has_more: bool,
) -> Option<String> {
    let rows = selection.row_count(extent);
    let ranges = selection.column_ranges(extent);
    let unseen = |column: &&usize| ranges.iter().any(|range| range.contains(column));
    let columns = selection.column_count(extent) - hidden.iter().filter(unseen).count();
    let cells = rows.saturating_mul(columns);
    if cells <= 1 {
        return None;
    }
    let every_row = matches!(
        selection,
        GridSelection::Columns { .. } | GridSelection::All { .. }
    );
    let columns = tr_count!("selection.columns", columns);
    if every_row && has_more {
        let rows = tr_count!("selection.loaded_rows", rows);
        return Some(tr!("selection.more", rows = rows, columns = columns));
    }
    let rows = tr_count!("result.rows", rows);
    let cells = tr_count!("selection.cells", cells);
    Some(tr!(
        "selection.size",
        rows = rows,
        columns = columns,
        cells = cells
    ))
}

/// The line about a copy that worked or is on its way.
pub fn copy_line(status: &CopyStatus) -> Option<String> {
    match status {
        CopyStatus::Copying => Some(tr!("copy.copying")),
        CopyStatus::Done {
            rows,
            columns,
            format,
            bytes,
            ..
        } => {
            let rows = tr_count!("result.rows", *rows);
            let columns = tr_count!("selection.columns", *columns);
            Some(tr!(
                "copy.done",
                rows = rows,
                columns = columns,
                format = format_name(*format),
                size = format_bytes(*bytes)
            ))
        }
        _ => None,
    }
}

/// What the user has to know: why nothing was copied, or what the text does not say.
pub fn copy_problem(status: &CopyStatus, is_table: bool) -> Option<String> {
    match status {
        CopyStatus::Done { notes, .. } => notes_text(notes),
        CopyStatus::TooLarge { limit } => {
            let limit = format_bytes(*limit);
            Some(if is_table {
                tr!("copy.too_large_table", limit = limit)
            } else {
                tr!("copy.too_large_result", limit = limit)
            })
        }
        CopyStatus::Nothing { notes } => Some(match notes_text(notes) {
            Some(notes) => tr!("copy.nothing_because", reason = notes),
            None => tr!("copy.nothing"),
        }),
        CopyStatus::Failed(message) => Some(tr!("copy.failed", message = message.as_str())),
        CopyStatus::Waiting | CopyStatus::Copying => None,
    }
}

fn notes_text(notes: &[CopyNote]) -> Option<String> {
    let texts: Vec<String> = notes.iter().map(|note| note_text(*note)).collect();
    (!texts.is_empty()).then(|| texts.join(", "))
}

fn note_text(note: CopyNote) -> String {
    match note {
        CopyNote::NoSingleTable => tr!("copy.no_single_table"),
        CopyNote::GeneratedLeftOut(count) => tr_count!("copy.generated_left_out", count),
        CopyNote::NullsLeftOut(count) => tr_count!("copy.nulls_left_out", count),
        CopyNote::RepeatsLeftOut(count) => tr_count!("copy.repeats_left_out", count),
    }
}

fn format_name(format: CopyFormat) -> &'static str {
    let key = match format {
        CopyFormat::Text => "copy.format.text",
        CopyFormat::TextWithHeaders => "copy.format.headers",
        CopyFormat::Csv => "copy.format.csv",
        CopyFormat::Json => "copy.format.json",
        CopyFormat::Markdown => "copy.format.markdown",
        CopyFormat::SqlInsert => "copy.format.insert",
        CopyFormat::SqlInList => "copy.format.in_list",
    };
    crate::i18n::text(key)
}
