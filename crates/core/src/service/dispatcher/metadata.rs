//! Metadata browsing in the dispatcher: the children of a tree node, loaded from the driver
//! (docs/PROJECT.md 3.2).

use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;

use dbased_commands::{
    ColumnInfo, ConnectionId, ConnectionState, DetailObject, DetailSection, DetailUnavailable,
    Details, ErrorInfo, Event, LimitKey, MetadataItem, MetadataItemKind, MetadataNode, RequestId,
    TableColumns, TableName,
};

use super::{Completion, Dispatcher, TaskRole};
use crate::service::error_info::error_info;
use crate::{Column, CoreError, Driver, ObjectList, Routine, RoutineKind, TableRef};

pub(super) struct PendingChildren {
    request: RequestId,
    node: MetadataNode,
}

impl Dispatcher {
    pub(super) async fn load_children(
        &mut self,
        request: RequestId,
        connection: ConnectionId,
        node: MetadataNode,
    ) {
        let Some(entry) = self.connections.get_mut(&connection) else {
            self.fail(request, &CoreError::UnknownConnection).await;
            return;
        };
        let pending = PendingChildren { request, node };
        if entry.state == ConnectionState::Connecting {
            entry.waiting_children.push(pending);
            return;
        }
        let driver = match entry.open_driver() {
            Ok(driver) => driver,
            Err(error) => {
                self.fail(request, &error).await;
                return;
            }
        };
        self.spawn_children(connection, pending, driver);
    }

    pub(super) fn spawn_children(
        &mut self,
        connection: ConnectionId,
        pending: PendingChildren,
        driver: Arc<dyn Driver>,
    ) {
        let PendingChildren { request, node } = pending;
        let limit = self.limits.count(LimitKey::TreeObjects);
        let answer = async move {
            let children = children_of(driver.as_ref(), &node, limit).await?;
            Ok(Event::ChildrenLoaded {
                request,
                connection,
                node,
                items: children.items,
                limits: children.limits,
            })
        };
        self.spawn_answer(request, answer);
    }

    /// Unlike `load_children`, never waits for a connect: the UI asks only about connected
    /// connections (docs/PROJECT.md 14.6).
    pub(super) async fn load_object_names(&mut self, request: RequestId, connection: ConnectionId) {
        let driver = match self.connected_driver(connection) {
            Ok(driver) => driver,
            Err(error) => {
                self.fail(request, &error).await;
                return;
            }
        };
        let limit = self.limits.count(LimitKey::IndexedObjects);
        let answer = async move {
            let names = driver.object_names(limit).await?;
            Ok(Event::ObjectNamesLoaded {
                request,
                connection,
                names,
            })
        };
        self.spawn_answer(request, answer);
    }

    /// Never waits for a connect, like `load_object_names`.
    pub(super) async fn load_columns(
        &mut self,
        request: RequestId,
        connection: ConnectionId,
        tables: Vec<TableName>,
    ) {
        let driver = match self.connected_driver(connection) {
            Ok(driver) => driver,
            Err(error) => {
                self.fail(request, &error).await;
                return;
            }
        };
        let wanted = each_once(tables);
        let answer = async move {
            let found = driver.columns_of(&wanted).await?;
            Ok(Event::ColumnsLoaded {
                request,
                connection,
                tables: found.into_iter().map(table_columns).collect(),
            })
        };
        self.spawn_answer(request, answer);
    }

    /// Never waits for a connect, like `load_object_names`.
    pub(super) async fn load_details(
        &mut self,
        request: RequestId,
        connection: ConnectionId,
        object: DetailObject,
        section: DetailSection,
    ) {
        let driver = match self.connected_driver(connection) {
            Ok(driver) => driver,
            Err(error) => {
                self.fail(request, &error).await;
                return;
            }
        };
        let answer = async move {
            let details = details_of(driver.as_ref(), &object, section).await?;
            Ok(Event::DetailsLoaded { request, details })
        };
        self.spawn_answer(request, answer);
    }

    fn connected_driver(&self, connection: ConnectionId) -> Result<Arc<dyn Driver>, CoreError> {
        let entry = self
            .connections
            .get(&connection)
            .ok_or(CoreError::UnknownConnection)?;
        entry.open_driver()
    }

    /// Runs a request on its own task and sends its terminal event.
    fn spawn_answer(
        &mut self,
        request: RequestId,
        answer: impl Future<Output = Result<Event, CoreError>> + Send + 'static,
    ) {
        let events = self.events.clone();
        let task = async move {
            let event = answer.await.unwrap_or_else(|error| Event::RequestFailed {
                request,
                error: error_info(&error),
            });
            // @NOTE: sent even after a disconnect; the UI drops it by request id (3.2.4).
            events.send(event).await.ok();
            Completion::Done
        };
        self.spawn_task(TaskRole::Request(request), task);
    }

    pub(super) async fn fail_children(&self, waiting: Vec<PendingChildren>, error: &ErrorInfo) {
        for pending in waiting {
            self.fail_with(pending.request, error.clone()).await;
        }
    }
}

/// Each asked table once, in the order first asked.
fn each_once(tables: Vec<TableName>) -> Vec<TableRef> {
    let mut seen = HashSet::new();
    tables
        .into_iter()
        .map(|table| TableRef {
            schema: table.schema,
            name: table.name,
        })
        .filter(|table| seen.insert(table.clone()))
        .collect()
}

fn table_columns((table, columns): (TableRef, Vec<Column>)) -> TableColumns {
    let columns = columns
        .into_iter()
        .map(|column| ColumnInfo {
            name: column.name,
            type_name: column.data_type,
            nullable: column.nullable,
        })
        .collect();
    TableColumns {
        table: TableName {
            schema: table.schema,
            name: table.name,
        },
        columns,
    }
}

async fn details_of(
    driver: &dyn Driver,
    object: &DetailObject,
    section: DetailSection,
) -> Result<Details, CoreError> {
    // @NOTE: decided here so that no driver can answer a routine's lists differently.
    let routine = matches!(object, DetailObject::Routine { .. });
    if routine && section != DetailSection::Ddl {
        return Ok(Details::Unavailable(DetailUnavailable::NotApplicable));
    }
    driver.details(object, section).await
}

async fn children_of(
    driver: &dyn Driver,
    node: &MetadataNode,
    limit: usize,
) -> Result<ObjectList, CoreError> {
    let items: Result<Vec<MetadataItem>, CoreError> = match node {
        MetadataNode::Connection => {
            let schemas = driver.list_schemas().await?;
            Ok(schemas
                .into_iter()
                .map(|schema| item(MetadataItemKind::Schema, schema.name))
                .collect())
        }
        MetadataNode::Schema { schema } => {
            let tables = driver.list_tables(schema).await?;
            let views = driver.list_views(schema).await?;
            let tables = tables
                .into_iter()
                .map(|table| item(MetadataItemKind::Table, table.name));
            let views = views
                .into_iter()
                .map(|view| item(MetadataItemKind::View, view.name));
            Ok(tables.chain(views).collect())
        }
        MetadataNode::Table { schema, name } => {
            let table = TableRef {
                schema: schema.clone(),
                name: name.clone(),
            };
            let columns = driver.list_columns(&table).await?;
            Ok(columns
                .into_iter()
                .map(|column| {
                    let kind = MetadataItemKind::Column {
                        type_name: column.data_type,
                        nullable: column.nullable,
                    };
                    item(kind, column.name)
                })
                .collect())
        }
        MetadataNode::Functions { schema } => {
            let routines = driver.list_routines(schema).await?;
            Ok(routines.into_iter().filter_map(function_item).collect())
        }
        MetadataNode::Procedures { schema } => {
            let routines = driver.list_routines(schema).await?;
            Ok(routines.into_iter().filter_map(procedure_item).collect())
        }
        MetadataNode::Triggers { .. }
        | MetadataNode::Sequences { .. }
        | MetadataNode::Events { .. }
        | MetadataNode::Roles => return driver.list_objects(node, limit).await,
    };
    items.map(|items| ObjectList {
        items,
        limits: Vec::new(),
    })
}

fn function_item(routine: Routine) -> Option<MetadataItem> {
    let RoutineKind::Function { return_type } = routine.kind else {
        return None;
    };
    let kind = MetadataItemKind::Function {
        arguments: routine.arguments,
        return_type,
    };
    Some(item(kind, routine.name))
}

fn procedure_item(routine: Routine) -> Option<MetadataItem> {
    if routine.kind != RoutineKind::Procedure {
        return None;
    }
    let kind = MetadataItemKind::Procedure {
        arguments: routine.arguments,
    };
    Some(item(kind, routine.name))
}

fn item(kind: MetadataItemKind, name: String) -> MetadataItem {
    MetadataItem { kind, name }
}
