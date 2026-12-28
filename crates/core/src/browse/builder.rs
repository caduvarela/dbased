use dbased_commands::CoreSentence;
use dbased_commands::{
    ChangeCounts, ChangeKind, ChangeRejection, ChangeSet, EditValue, KeyMode, RowChange, Value,
};

use super::dialect::{EditDialect, Part, Template};
use super::page::rowid_column;
use super::shape::{ShapeColumn, ShapeIdentity, TableShape};
use crate::CoreError;

/// A row as the browse loaded it: the values the Core buffered, never what the UI shows.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedRow {
    pub values: Vec<Value>,
    pub rowid: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlannedStatement {
    /// Position in the change set as sent.
    pub change: u32,
    pub kind: ChangeKind,
    pub template: Template,
}

/// Every statement of an apply, in execution order; each must affect exactly one row.
#[derive(Debug, Clone, PartialEq)]
pub struct EditPlan {
    pub statements: Vec<PlannedStatement>,
}

/// What a driver reports back from `apply_edits`.
#[derive(Debug, Clone, PartialEq)]
pub enum ApplyReport {
    Committed(ChangeCounts),
    /// The commit was sent and nothing says whether it happened.
    Unknown {
        message: String,
    },
    RolledBack {
        /// `None`: the commit itself failed.
        change: Option<u32>,
        reason: ChangeRejection,
    },
}

/// Turns a validated change set into statements: deletes, then updates, then inserts, each group
/// in change-set order (docs/PROJECT.md 13.5).
pub fn plan_changes(
    dialect: &dyn EditDialect,
    shape: &TableShape,
    changes: &ChangeSet,
    loaded: &dyn Fn(u64) -> Option<LoadedRow>,
) -> Result<EditPlan, CoreError> {
    let table = dialect.table_name(&shape.table);
    let mut statements = Vec::with_capacity(changes.changes.len());
    for position in execution_order(&changes.changes) {
        let Some(change) = changes.changes.get(position) else {
            continue;
        };
        let (kind, template) = match change {
            // @NOTE: a delete checks the whole loaded row: removing it would also discard
            // what someone else just wrote into any column.
            RowChange::Delete { row } => {
                let compared: Vec<u32> = (0..)
                    .zip(&shape.columns)
                    .map(|(index, _)| index)
                    .filter(|index| !shape.key_columns().contains(index))
                    .collect();
                let matched = row_match(dialect, shape, changes.key, *row, loaded, &compared)?;
                (ChangeKind::Delete, delete(&table, matched))
            }
            RowChange::Update { row, cells } => {
                let edited: Vec<u32> = cells.iter().map(|cell| cell.column).collect();
                let matched = row_match(dialect, shape, changes.key, *row, loaded, &edited)?;
                let template = update(dialect, shape, &table, cells, matched)?;
                (ChangeKind::Update, template)
            }
            RowChange::Insert { cells } => {
                (ChangeKind::Insert, insert(dialect, shape, &table, cells)?)
            }
        };
        statements.push(PlannedStatement {
            change: u32::try_from(position).unwrap_or(u32::MAX),
            kind,
            template,
        });
    }
    Ok(EditPlan { statements })
}

fn execution_order(changes: &[RowChange]) -> Vec<usize> {
    let rank = |change: &RowChange| match change {
        RowChange::Delete { .. } => 0,
        RowChange::Update { .. } => 1,
        RowChange::Insert { .. } => 2,
    };
    let mut order: Vec<usize> = (0..changes.len()).collect();
    order.sort_by_key(|index| changes.get(*index).map(rank));
    order
}

/// The `WHERE` of one statement (docs/PROJECT.md 13.5): the identity match, plus the conflict
/// check of every `compared` column.
fn row_match(
    dialect: &dyn EditDialect,
    shape: &TableShape,
    key: KeyMode,
    row: u64,
    loaded: &dyn Fn(u64) -> Option<LoadedRow>,
    compared: &[u32],
) -> Result<Template, CoreError> {
    let row = loaded(row).ok_or(CoreError::InvalidChange(
        CoreSentence::RowNotLoaded.english(),
    ))?;
    let mut out = Template::default();
    let mut conjunction = Conjunction::default();
    match (&shape.identity, key) {
        (ShapeIdentity::RowId { alias }, KeyMode::Identity) => {
            conjunction.next(&mut out);
            let rowid = row.rowid.map_or(Value::Null, Value::Int);
            dialect.key_match(&mut out, &rowid_column(alias), &rowid);
            every_column(dialect, shape, &row, &mut conjunction, &mut out);
        }
        (_, KeyMode::AllColumns) => {
            if let Some(origin) = row.rowid.filter(|_| shape.rows_from_children) {
                conjunction.next(&mut out);
                dialect.origin_match(&mut out, origin);
            }
            every_column(dialect, shape, &row, &mut conjunction, &mut out);
        }
        (_, KeyMode::Identity) => {
            for index in shape.key_columns() {
                let Some(column) = shape.columns.get(*index as usize) else {
                    continue;
                };
                conjunction.next(&mut out);
                dialect.key_match(&mut out, column, value_at(&row, *index as usize));
            }
            for index in compared {
                let Some(column) = shape.columns.get(*index as usize) else {
                    continue;
                };
                conjunction.next(&mut out);
                dialect.value_match(&mut out, column, value_at(&row, *index as usize));
            }
        }
    }
    Ok(out)
}

/// Writes `AND` between the terms of a `WHERE`.
#[derive(Default)]
struct Conjunction {
    started: bool,
}

impl Conjunction {
    fn next(&mut self, out: &mut Template) {
        if self.started {
            out.sql(" AND ");
        }
        self.started = true;
    }
}

fn every_column(
    dialect: &dyn EditDialect,
    shape: &TableShape,
    row: &LoadedRow,
    conjunction: &mut Conjunction,
    out: &mut Template,
) {
    for (index, column) in shape.columns.iter().enumerate() {
        conjunction.next(out);
        dialect.value_match(out, column, value_at(row, index));
    }
}

fn value_at(row: &LoadedRow, index: usize) -> &Value {
    row.values.get(index).unwrap_or(&Value::Null)
}

fn delete(table: &str, matched: Template) -> Template {
    let mut out = Template::default();
    out.sql("DELETE FROM ").sql(table).sql(" WHERE ");
    splice(&mut out, matched);
    out
}

fn update(
    dialect: &dyn EditDialect,
    shape: &TableShape,
    table: &str,
    cells: &[dbased_commands::CellEdit],
    matched: Template,
) -> Result<Template, CoreError> {
    let mut out = Template::default();
    out.sql(dialect.update_verb()).sql(table).sql(" SET ");
    for (position, cell) in cells.iter().enumerate() {
        let column = column_of(shape, cell.column)?;
        if position > 0 {
            out.sql(", ");
        }
        out.sql(&dialect.quote_identifier(&column.name)).sql(" = ");
        push_assigned(&mut out, dialect, column, &cell.value)?;
    }
    out.sql(" WHERE ");
    splice(&mut out, matched);
    Ok(out)
}

fn insert(
    dialect: &dyn EditDialect,
    shape: &TableShape,
    table: &str,
    cells: &[dbased_commands::CellEdit],
) -> Result<Template, CoreError> {
    let named: Vec<&dbased_commands::CellEdit> = cells
        .iter()
        .filter(|cell| cell.value != EditValue::Default)
        .collect();
    let mut out = Template::default();
    if named.is_empty() {
        out.sql(&dialect.default_values_insert(table));
        return Ok(out);
    }
    out.sql(dialect.insert_verb()).sql(table).sql(" (");
    let mut columns = Vec::with_capacity(named.len());
    for cell in &named {
        columns.push(dialect.quote_identifier(&column_of(shape, cell.column)?.name));
    }
    out.sql(&columns.join(", ")).sql(") VALUES (");
    for (position, cell) in named.iter().enumerate() {
        if position > 0 {
            out.sql(", ");
        }
        push_assigned(
            &mut out,
            dialect,
            column_of(shape, cell.column)?,
            &cell.value,
        )?;
    }
    out.sql(")");
    Ok(out)
}

fn column_of(shape: &TableShape, index: u32) -> Result<&ShapeColumn, CoreError> {
    shape
        .columns
        .get(index as usize)
        .ok_or(CoreError::InvalidChange(
            CoreSentence::ColumnNotEditable.english(),
        ))
}

fn push_assigned(
    out: &mut Template,
    dialect: &dyn EditDialect,
    column: &ShapeColumn,
    value: &EditValue,
) -> Result<(), CoreError> {
    match value {
        EditValue::Text(text) => dialect.assigned(out, column, text),
        EditValue::Null => {
            out.sql("NULL");
        }
        EditValue::Default => {
            return Err(CoreError::InvalidChange(
                CoreSentence::DefaultOnlyNewRow.english(),
            ));
        }
    }
    Ok(())
}

/// Appends a finished fragment, keeping its binds in place.
fn splice(out: &mut Template, fragment: Template) {
    for part in fragment.parts() {
        match part {
            Part::Sql(text) => {
                out.sql(text);
            }
            Part::Bind(bind) => {
                out.bind(bind.clone());
            }
        }
    }
}
