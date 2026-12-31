//! The text of a grid selection (docs/PROJECT.md 22.5, 22.6), built from the result buffer on
//! a blocking thread. It reads a portion of rows at a time under the read lock and writes
//! straight into the text, so rows are not cloned and a running query keeps appending.

mod json;
mod markdown;
mod origins;
mod output;
mod source;
mod sql;
mod stream;
mod text;
mod value;

#[cfg(test)]
mod flow_tests;
#[cfg(test)]
mod limit_tests;
#[cfg(test)]
mod sql_tests;
#[cfg(test)]
mod tests;

use dbased_commands::CoreSentence;
use std::collections::HashMap;
use std::sync::{Arc, Weak};

use dbased_commands::{
    CellEdit, ColumnMeta, CopiedText, CopyFormat, CopyNote, CopyOutcome, CopySelection,
    DatabaseKind, EditValue, RowChange, Value,
};
use tokio_util::sync::CancellationToken;

use self::json::Json;
use self::markdown::Markdown;
pub(super) use self::origins::column_origins;
use self::output::Output;
#[cfg(test)]
pub(super) use self::source::TargetColumn;
pub(super) use self::source::{SourceTarget, find_table};
use self::sql::{InList, Insert, InsertTarget, Literals};
pub(super) use self::stream::RowText;
use self::text::{Csv, TabText};
use self::value::{ColumnClass, typed_value};
pub(super) use self::value::{column_class, is_number};
use super::results::ResultRows;
use crate::browse::{EditDialect, TableShape};
use crate::{ColumnSource, CoreError, Driver};

/// Rows read under one lock.
pub(super) const ROWS_PER_READ: usize = 1_024;
const IN_LIST_LINE_WIDTH: usize = 100;

/// What a result is, which its rows alone do not say.
#[derive(Clone)]
pub(super) struct ResultSource {
    pub columns: Vec<ColumnMeta>,
    pub kind: DatabaseKind,
    /// `None` for a driver without SQL forms, which then has no SQL formats.
    pub dialect: Option<&'static dyn EditDialect>,
    pub origin: Origin,
}

#[derive(Clone)]
pub(super) enum Origin {
    Query(QueryOrigin),
    /// A table browse, whose table is certain.
    Table(Arc<TableShape>),
}

/// What is known of an ad-hoc result, to name the table of an `INSERT`.
#[derive(Clone)]
pub(super) struct QueryOrigin {
    pub statement: Arc<str>,
    /// One per column; empty when the driver told nothing.
    pub sources: Vec<Option<ColumnSource>>,
    /// The driver that ran the statement, gone once its connection is.
    pub driver: Option<Weak<dyn Driver>>,
}

impl Default for QueryOrigin {
    fn default() -> Self {
        Self {
            statement: Arc::from(""),
            sources: Vec::new(),
            driver: None,
        }
    }
}

pub(super) struct CopyJob {
    pub rows: ResultRows,
    pub source: Arc<ResultSource>,
    pub selection: CopySelection,
    pub format: CopyFormat,
    pub limit: u64,
    pub rows_per_read: usize,
    /// Cancelled by a newer copy, by `CancelCopy` and by closing or reloading the result.
    pub token: CancellationToken,
    /// The table of a query result's `INSERT`, looked up before the copy runs.
    pub table: Option<SourceTarget>,
}

pub(super) enum Stop {
    TooLarge,
    Cancelled,
    Failed(CoreError),
}

/// One output format. A cell at its default is `None`.
trait Format {
    fn begin(&mut self, _out: &mut Output) -> Result<(), Stop> {
        Ok(())
    }
    fn row(&mut self, cells: &[Option<&Value>], out: &mut Output) -> Result<(), Stop>;
    fn finish(&mut self, _out: &mut Output) -> Result<(), Stop> {
        Ok(())
    }
}

/// Never a part of a text: past the limit and on a cancel there is none.
pub(super) fn run_copy(job: &CopyJob) -> Result<CopyOutcome, CoreError> {
    match build(job) {
        Ok(outcome) => Ok(outcome),
        Err(Stop::TooLarge) => Ok(CopyOutcome::TooLarge { limit: job.limit }),
        Err(Stop::Cancelled) => Ok(CopyOutcome::Cancelled),
        Err(Stop::Failed(error)) => Err(error),
    }
}

fn build(job: &CopyJob) -> Result<CopyOutcome, Stop> {
    let loaded = u64::try_from(read(job)?.len()).unwrap_or(u64::MAX);
    check_selection(job, loaded).map_err(Stop::Failed)?;
    let staged = Staged::new(&job.selection, &job.source);
    let rows = staged.new_rows.len() as u64
        + job
            .selection
            .rows
            .iter()
            .map(|range| range.end - range.start)
            .sum::<u64>();
    if rows == 0 {
        return Ok(CopyOutcome::Nothing { notes: Vec::new() });
    }
    let mut out = Output::new(job.limit);
    let notes = match job.format {
        CopyFormat::SqlInsert => write_insert(job, &staged, &mut out)?,
        CopyFormat::SqlInList => write_in_list(job, &staged, &mut out)?,
        _ => write_table(job, &staged, &mut out)?,
    };
    if job.token.is_cancelled() {
        return Err(Stop::Cancelled);
    }
    // @NOTE: an SQL format with nothing to say writes nothing at all.
    let is_sql = matches!(job.format, CopyFormat::SqlInsert | CopyFormat::SqlInList);
    if is_sql && out.is_empty() {
        return Ok(CopyOutcome::Nothing { notes });
    }
    let text = String::from_utf8(out.bytes)
        .map_err(|_| Stop::Failed(CoreError::Internal("the copied text is not text".into())))?;
    Ok(CopyOutcome::Ready(CopiedText { text, rows, notes }))
}

fn write_table(job: &CopyJob, staged: &Staged, out: &mut Output) -> Result<Vec<CopyNote>, Stop> {
    let headers = headers(job);
    let classes = classes(job);
    let mut format: Box<dyn Format> = match job.format {
        CopyFormat::Text => Box::new(TabText {
            headers: None,
            rows_written: 0,
        }),
        CopyFormat::Csv => Box::new(Csv { headers }),
        CopyFormat::Json => Box::new(Json::new(&headers, classes).map_err(Stop::Failed)?),
        CopyFormat::Markdown => Box::new(Markdown {
            headers,
            numeric: classes.iter().map(|class| class.is_numeric()).collect(),
        }),
        _ => Box::new(TabText {
            headers: Some(headers),
            rows_written: 0,
        }),
    };
    write_rows(job, staged, format.as_mut(), out)?;
    Ok(Vec::new())
}

fn write_insert(job: &CopyJob, staged: &Staged, out: &mut Output) -> Result<Vec<CopyNote>, Stop> {
    let literals = literals(job)?;
    let target = match &job.source.origin {
        Origin::Table(shape) => {
            InsertTarget::browsed(shape, &job.selection.columns, literals.dialect)
        }
        Origin::Query(_) => match &job.table {
            Some(table) => InsertTarget::found(table, literals.dialect),
            None => InsertTarget::unknown(&headers(job), literals.dialect),
        },
    };
    let notes = target.notes();
    if target.generated() == target.columns.len() {
        return Ok(notes);
    }
    let mut insert = Insert {
        target,
        classes: classes(job),
        literals,
    };
    write_rows(job, staged, &mut insert, out)?;
    Ok(notes)
}

fn write_in_list(job: &CopyJob, staged: &Staged, out: &mut Output) -> Result<Vec<CopyNote>, Stop> {
    let class = classes(job).first().copied().unwrap_or_default();
    let mut list = InList::new(literals(job)?, class, IN_LIST_LINE_WIDTH);
    write_rows(job, staged, &mut list, out)?;
    Ok(list.notes())
}

fn literals(job: &CopyJob) -> Result<Literals, Stop> {
    let dialect = job
        .source
        .dialect
        .ok_or(Stop::Failed(CoreError::Unsupported(
            CoreSentence::NoSqlToCopy.english(),
        )))?;
    Ok(Literals {
        kind: job.source.kind,
        dialect,
    })
}

/// New rows first, as the grid shows them, then the loaded ones with their staged values.
fn write_rows(
    job: &CopyJob,
    staged: &Staged,
    format: &mut dyn Format,
    out: &mut Output,
) -> Result<(), Stop> {
    format.begin(out)?;
    for new_row in &staged.new_rows {
        let cells: Vec<Option<&Value>> = new_row.iter().map(Option::as_ref).collect();
        format.row(&cells, out)?;
    }
    let step = u64::try_from(job.rows_per_read.max(1)).unwrap_or(u64::MAX);
    for range in &job.selection.rows {
        let mut start = range.start;
        while start < range.end {
            let end = start.saturating_add(step).min(range.end);
            write_portion(job, staged, start..end, format, out)?;
            start = end;
        }
    }
    format.finish(out)
}

fn write_portion(
    job: &CopyJob,
    staged: &Staged,
    portion: std::ops::Range<u64>,
    format: &mut dyn Format,
    out: &mut Output,
) -> Result<(), Stop> {
    let buffer = read(job)?;
    let first = usize::try_from(portion.start).unwrap_or(usize::MAX);
    let last = usize::try_from(portion.end).unwrap_or(usize::MAX);
    // @NOTE: a buffer that shrank was emptied, so these are no longer the selected rows.
    let rows = buffer.get(first..last).ok_or(Stop::Cancelled)?;
    let mut cells: Vec<Option<&Value>> = Vec::with_capacity(job.selection.columns.len());
    for (index, row) in (portion.start..).zip(rows) {
        let edited = staged.edits.get(&index);
        cells.clear();
        for (position, column) in job.selection.columns.iter().enumerate() {
            let loaded = row.get(*column as usize).unwrap_or(&Value::Null);
            let cell = match edited.and_then(|cells| cells.get(&position)) {
                Some(value) => value.as_ref(),
                None => Some(loaded),
            };
            cells.push(cell);
        }
        format.row(&cells, out)?;
    }
    Ok(())
}

/// The read lock, unless the copy was cancelled before it was had.
fn read(job: &CopyJob) -> Result<std::sync::RwLockReadGuard<'_, Vec<Vec<Value>>>, Stop> {
    let guard = job.rows.read().map_err(|_| {
        Stop::Failed(CoreError::Internal(
            "a result buffer lock was poisoned".to_owned(),
        ))
    })?;
    if job.token.is_cancelled() {
        return Err(Stop::Cancelled);
    }
    Ok(guard)
}

fn headers(job: &CopyJob) -> Vec<String> {
    selected_columns(job)
        .map(|column| column.name.clone())
        .collect()
}

fn classes(job: &CopyJob) -> Vec<ColumnClass> {
    job.selection
        .columns
        .iter()
        .map(|column| class_of(&job.source, *column))
        .collect()
}

fn class_of(source: &ResultSource, column: u32) -> ColumnClass {
    // @NOTE: a browse knows the base type of a domain, which its header does not.
    let type_name = match &source.origin {
        Origin::Table(shape) => shape
            .columns
            .get(column as usize)
            .map(|column| column.decode_type.as_str()),
        Origin::Query(_) => source
            .columns
            .get(column as usize)
            .map(|column| column.type_name.as_str()),
    };
    type_name.map_or_else(ColumnClass::default, |name| column_class(source.kind, name))
}

fn selected_columns(job: &CopyJob) -> impl Iterator<Item = &ColumnMeta> {
    job.selection
        .columns
        .iter()
        .filter_map(|index| job.source.columns.get(*index as usize))
}

fn check_selection(job: &CopyJob, loaded: u64) -> Result<(), CoreError> {
    let selection = &job.selection;
    let columns = job.source.columns.len();
    let outside = |column: u32| column as usize >= columns;
    let refuse = |problem| Err(CoreError::InvalidSelection(problem));
    if selection.columns.is_empty() {
        return refuse(CoreSentence::NoColumnSelected.english());
    }
    if selection.columns.iter().any(|column| outside(*column)) {
        return refuse(CoreSentence::ColumnOutOfRange.english());
    }
    if job.format == CopyFormat::SqlInList && selection.columns.len() > 1 {
        return refuse(CoreSentence::InListOneColumn.english());
    }
    let mut end = 0;
    for range in &selection.rows {
        if range.start < end || range.start >= range.end || range.end > loaded {
            return refuse("the rows are out of range or out of order");
        }
        end = range.end;
    }
    for change in &selection.staged {
        let cells = match change {
            RowChange::Insert { cells } => cells,
            RowChange::Update { row, cells } if *row < loaded => cells,
            RowChange::Update { .. } => return refuse("an edited row is out of range"),
            RowChange::Delete { .. } => return refuse("a deletion is not a staged value"),
        };
        if cells.iter().any(|cell| outside(cell.column)) {
            return refuse("an edited column is out of range");
        }
    }
    Ok(())
}

/// Staged values as cells of the selection, by their position among the selected columns.
struct Staged {
    new_rows: Vec<Vec<Option<Value>>>,
    edits: HashMap<u64, HashMap<usize, Option<Value>>>,
}

impl Staged {
    fn new(selection: &CopySelection, source: &ResultSource) -> Self {
        let classes: Vec<ColumnClass> = selection
            .columns
            .iter()
            .map(|column| class_of(source, *column))
            .collect();
        let value = |cell: &CellEdit, class| match &cell.value {
            EditValue::Text(text) => Some(typed_value(text, class)),
            EditValue::Null => Some(Value::Null),
            EditValue::Default => None,
        };
        let edited = |cells: &[CellEdit]| -> HashMap<usize, Option<Value>> {
            selection
                .columns
                .iter()
                .zip(&classes)
                .enumerate()
                .filter_map(|(position, (column, class))| {
                    let cell = cells.iter().find(|cell| cell.column == *column)?;
                    Some((position, value(cell, *class)))
                })
                .collect()
        };
        let mut staged = Self {
            new_rows: Vec::new(),
            edits: HashMap::new(),
        };
        for change in &selection.staged {
            match change {
                RowChange::Insert { cells } => {
                    let mut named = edited(cells);
                    // @NOTE: a column a new row does not name takes its default.
                    let row = (0..selection.columns.len())
                        .map(|position| named.remove(&position).flatten())
                        .collect();
                    staged.new_rows.push(row);
                }
                RowChange::Update { row, cells } => {
                    staged.edits.insert(*row, edited(cells));
                }
                RowChange::Delete { .. } => {}
            }
        }
        staged
    }
}
