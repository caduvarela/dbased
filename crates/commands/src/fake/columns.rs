//! The columns of the fake, from the same catalog and overlay as `LoadChildren`
//! (docs/PROJECT.md 15.6).

use std::collections::HashSet;

use super::{FakeCore, failed, unknown_connection};
use crate::{
    ColumnInfo, ConnectionId, ConnectionState, DatabaseKind, ErrorKind, Event, MetadataItem,
    MetadataItemKind, MetadataNode, RequestId, TableColumns, TableName,
};

impl FakeCore {
    /// A fake that cannot load the columns of `connection`.
    pub fn with_failing_columns(connection: ConnectionId) -> Self {
        Self {
            failing_columns: Some(connection),
            ..Self::new()
        }
    }

    pub(super) fn load_columns(
        &self,
        request: RequestId,
        connection: ConnectionId,
        tables: Vec<TableName>,
    ) -> Vec<Event> {
        let Some(known) = self.connections.iter().find(|known| known.id == connection) else {
            return vec![unknown_connection(request)];
        };
        if known.state != ConnectionState::Connected {
            let message = "the connection is not open";
            return vec![failed(request, ErrorKind::Connection, message)];
        }
        if self.failing_columns == Some(connection) {
            let message = "the columns could not be read";
            return vec![failed(request, ErrorKind::Database, message)];
        }
        let kind = known.settings.kind();
        let mut seen = HashSet::new();
        let tables = tables
            .into_iter()
            .filter(|table| seen.insert((table.schema.clone(), table.name.clone())))
            .filter_map(|table| self.columns_of(connection, kind, table))
            .collect();
        vec![Event::ColumnsLoaded {
            request,
            connection,
            tables,
        }]
    }

    fn columns_of(
        &self,
        connection: ConnectionId,
        kind: DatabaseKind,
        table: TableName,
    ) -> Option<TableColumns> {
        let node = MetadataNode::Table {
            schema: table.schema.clone(),
            name: table.name.clone(),
        };
        let columns: Vec<ColumnInfo> = self
            .catalog_children(connection, kind, &node)
            .into_iter()
            .filter_map(column_info)
            .collect();
        (!columns.is_empty()).then_some(TableColumns { table, columns })
    }
}

fn column_info(item: MetadataItem) -> Option<ColumnInfo> {
    let MetadataItemKind::Column {
        type_name,
        nullable,
    } = item.kind
    else {
        return None;
    };
    Some(ColumnInfo {
        name: item.name,
        type_name,
        nullable,
    })
}
