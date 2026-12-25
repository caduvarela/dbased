//! Metadata browsing in the dispatcher: the children of a tree node, loaded from the driver
//! (docs/PROJECT.md 3.2).

use std::sync::Arc;

use dbased_commands::{
    ConnectionId, ConnectionState, ErrorInfo, Event, MetadataItem, MetadataItemKind, MetadataNode,
    OBJECT_NAME_LIMIT, RequestId,
};

use super::{Completion, Dispatcher, TaskRole};
use crate::service::error_info::error_info;
use crate::{CoreError, Driver, Routine, RoutineKind, TableRef};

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
        let events = self.events.clone();
        let task = async move {
            let event = match children_of(driver.as_ref(), &node).await {
                Ok(items) => Event::ChildrenLoaded {
                    request,
                    connection,
                    node,
                    items,
                },
                Err(error) => Event::RequestFailed {
                    request,
                    error: error_info(&error),
                },
            };
            // @NOTE: sent even after a disconnect; the UI drops it by request id (3.2.4).
            events.send(event).await.ok();
            Completion::Done
        };
        self.spawn_task(TaskRole::Request(request), task);
    }

    /// Unlike `load_children`, never waits for a connect: the UI asks only about connected
    /// connections (docs/PROJECT.md 14.6).
    pub(super) async fn load_object_names(&mut self, request: RequestId, connection: ConnectionId) {
        let Some(entry) = self.connections.get(&connection) else {
            self.fail(request, &CoreError::UnknownConnection).await;
            return;
        };
        let driver = match entry.open_driver() {
            Ok(driver) => driver,
            Err(error) => {
                self.fail(request, &error).await;
                return;
            }
        };
        let events = self.events.clone();
        let task = async move {
            let event = match driver.object_names(OBJECT_NAME_LIMIT).await {
                Ok(names) => Event::ObjectNamesLoaded {
                    request,
                    connection,
                    names,
                },
                Err(error) => Event::RequestFailed {
                    request,
                    error: error_info(&error),
                },
            };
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

async fn children_of(
    driver: &dyn Driver,
    node: &MetadataNode,
) -> Result<Vec<MetadataItem>, CoreError> {
    match node {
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
    }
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
