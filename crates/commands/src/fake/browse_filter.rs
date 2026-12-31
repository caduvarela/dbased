//! What the fake does for a filtered browse (docs/PROJECT.md 33.1): the checks, the rows the
//! filter keeps, a read that stays pending until `CancelBrowse`, export and column origins.

use super::browse::{BrowseStore, not_open};
use super::browse_tables::{KeyedRow, TableData};
use super::{FakeCore, failed};
use crate::{
    BrowseColumn, BrowseId, ColumnOrigin, ConnectionId, ErrorKind, Event, ExportFormat, RequestId,
    ResultId, RowFilter, TableName, Value,
};

/// The filter as column positions and the values they must hold; empty keeps every row.
#[derive(Debug, Default)]
pub(super) struct Terms(Vec<(usize, Value)>);

impl Terms {
    /// `None` for no condition, an unknown column, a `NULL` or a value of another kind.
    pub fn check(filter: Option<&RowFilter>, columns: &[BrowseColumn]) -> Option<Self> {
        let Some(filter) = filter else {
            return Some(Self::default());
        };
        if filter.conditions.is_empty() {
            return None;
        }
        let terms = filter.conditions.iter().map(|condition| {
            let position = columns
                .iter()
                .position(|column| column.meta.name == condition.column)?;
            let type_name = &columns.get(position)?.meta.type_name;
            reads(type_name, &condition.value).then(|| (position, condition.value.clone()))
        });
        terms.collect::<Option<_>>().map(Self)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn keeps(&self, row: &KeyedRow) -> bool {
        self.0.iter().all(|(position, wanted)| {
            row.values
                .get(*position)
                .is_some_and(|value| *value != Value::Null && text_of(value) == text_of(wanted))
        })
    }

    /// Up to `limit` of the rows the filter keeps, in key order, after the key `last`.
    pub fn rows_after(&self, data: &TableData, last: Option<u64>, limit: usize) -> Vec<KeyedRow> {
        data.rows_after(last, usize::MAX)
            .into_iter()
            .filter(|row| self.keeps(row))
            .take(limit)
            .collect()
    }
}

fn reads(type_name: &str, value: &Value) -> bool {
    match (type_name, value) {
        (_, Value::Null) => false,
        ("bigint", value) => text_of(value).parse::<i64>().is_ok(),
        ("numeric", value) => text_of(value).parse::<f64>().is_ok(),
        _ => true,
    }
}

fn text_of(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(flag) => flag.to_string(),
        Value::Int(number) => number.to_string(),
        Value::Float(number) => number.to_string(),
        Value::Bytes(bytes) => bytes.iter().map(|byte| format!("{byte:02x}")).collect(),
        Value::Decimal(text)
        | Value::Text(text)
        | Value::Timestamp(text)
        | Value::Date(text)
        | Value::Time(text)
        | Value::Uuid(text)
        | Value::Json(text)
        | Value::Unknown(text) => text.clone(),
    }
}

/// An `OpenBrowse` that stays pending: a filtered read of the table that never answers.
#[derive(Debug, Clone, Copy)]
pub(super) struct PendingOpen {
    pub request: RequestId,
    pub connection: ConnectionId,
}

impl BrowseStore {
    /// Ends the pending open of a browse, if it has one.
    pub(super) fn end_pending(&mut self, id: BrowseId, kind: ErrorKind) -> Option<Event> {
        let pending = self.pending.remove(&id)?;
        Some(failed(pending.request, kind, "the browse was stopped"))
    }
}

impl FakeCore {
    pub(super) fn cancel_browse(&mut self, request: RequestId) -> Vec<Event> {
        let pending = self
            .browsing
            .pending
            .iter()
            .find(|(_, pending)| pending.request == request)
            .map(|(id, _)| *id);
        let stopped = match pending {
            Some(id) => self.browsing.pending.remove(&id).is_some(),
            None => self.browsing.stop_reading(request),
        };
        if !stopped {
            return Vec::new();
        }
        let message = "the browse was cancelled";
        vec![failed(request, ErrorKind::BrowseCancelled, message)]
    }

    pub(super) fn export_browse(
        &mut self,
        request: RequestId,
        id: BrowseId,
        format: &ExportFormat,
    ) -> Vec<Event> {
        let counted = match self.browse_to_count(id) {
            Ok(counted) => counted,
            Err((ErrorKind::Connection, _)) => return vec![not_open(request)],
            Err((kind, message)) => return vec![failed(request, kind, message)],
        };
        self.export_rows(request, counted.connection, counted.rows, format)
    }

    /// What `LoadColumnOrigins` answers for a query result; a column past the end has none.
    pub fn set_column_origins(&mut self, origins: Vec<Option<ColumnOrigin>>) {
        self.column_origins = origins;
    }

    pub(super) fn load_column_origins(&self, request: RequestId, result: ResultId) -> Vec<Event> {
        let origins = if let Some((table, columns)) = self.browsing.columns_of(result) {
            browse_origins(&table, &columns)
        } else if let Some(state) = self.results.get(&result) {
            let mut origins = self.column_origins.clone();
            origins.resize(state.columns, None);
            origins
        } else {
            return vec![failed(request, ErrorKind::UnknownResult, "unknown result")];
        };
        vec![Event::ColumnOriginsLoaded { request, origins }]
    }
}

fn browse_origins(table: &TableName, columns: &[BrowseColumn]) -> Vec<Option<ColumnOrigin>> {
    columns
        .iter()
        .map(|column| {
            Some(ColumnOrigin {
                table: table.clone(),
                column: column.meta.name.clone(),
                table_named_once: true,
            })
        })
        .collect()
}
