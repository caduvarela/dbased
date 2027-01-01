//! Opening the tree down to one row, level by level as each one loads (docs/PROJECT.md 14.5).

use dbased_commands::{Command, ConnectionId, ConnectionState, MetadataItemKind};

use super::{ExplorerModel, Freshness, LoadState, NodeKey, routine_tree_id};
use crate::state::{connections::ConnectionsModel, ids::IdAllocator};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevealTarget {
    Connection(ConnectionId),
    Schema {
        connection: ConnectionId,
        schema: String,
    },
    /// A function or procedure; of overloads, the first one.
    Routine {
        connection: ConnectionId,
        schema: String,
        name: String,
        procedure: bool,
    },
}

/// How a pending reveal ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevealEnd {
    /// The id of the row to select.
    Found(String),
    Missing {
        connection: ConnectionId,
        name: String,
    },
}

impl RevealTarget {
    pub fn connection(&self) -> ConnectionId {
        match self {
            RevealTarget::Connection(connection)
            | RevealTarget::Schema { connection, .. }
            | RevealTarget::Routine { connection, .. } => *connection,
        }
    }

    /// The nodes to expand, from the connection down to the one that holds the target or,
    /// for a connection or a schema, the target itself.
    fn path(&self) -> Vec<NodeKey> {
        let connection = self.connection();
        let mut path = vec![NodeKey::Connection(connection)];
        match self {
            RevealTarget::Connection(_) => {}
            RevealTarget::Schema { schema, .. } => path.push(NodeKey::Schema {
                connection,
                schema: schema.clone(),
            }),
            RevealTarget::Routine {
                schema, procedure, ..
            } => {
                let schema = schema.clone();
                path.push(NodeKey::Schema {
                    connection,
                    schema: schema.clone(),
                });
                path.push(if *procedure {
                    NodeKey::Procedures { connection, schema }
                } else {
                    NodeKey::Functions { connection, schema }
                });
            }
        }
        path
    }
}

impl ExplorerModel {
    /// Starts opening the tree down to `target`, connecting first when it has to.
    pub fn reveal(
        &mut self,
        target: RevealTarget,
        connections: &ConnectionsModel,
        ids: &mut IdAllocator,
    ) -> Vec<Command> {
        let connection = target.connection();
        self.expanded.extend(target.path());
        if let Some(folder) = connections.folder_of(connection) {
            self.set_folder_open(folder, true);
        }
        self.reveal = Some(target);
        let root = NodeKey::Connection(connection);
        let state = connections.state_of(Some(connection));
        if state == Some(ConnectionState::Disconnected) {
            return self.connect_for(&root, connection, ids);
        }
        self.reloads_under(&root, ids)
    }

    /// Asks for the next level, after one arrived or the connection opened.
    pub fn continue_reveal(&mut self, ids: &mut IdAllocator) -> Vec<Command> {
        let Some(target) = &self.reveal else {
            return Vec::new();
        };
        let root = NodeKey::Connection(target.connection());
        // @NOTE: a connect that asked for a password forgot what was expanded.
        self.expanded.extend(target.path());
        if matches!(self.loads.get(&root), Some(LoadState::Connecting)) {
            return Vec::new();
        }
        self.reloads_under(&root, ids)
    }

    pub fn end_reveal(&mut self) {
        self.reveal = None;
    }

    pub fn is_revealing(&self) -> bool {
        self.reveal.is_some()
    }

    /// The end of the pending reveal, once; `None` while levels are still loading.
    pub fn take_reveal_end(&mut self) -> Option<RevealEnd> {
        let end = self.reveal_end()?;
        self.reveal = None;
        Some(end)
    }

    fn reveal_end(&self) -> Option<RevealEnd> {
        let target = self.reveal.as_ref()?;
        let path = target.path();
        for (depth, key) in path.iter().enumerate() {
            let Some(LoadState::Loaded(loaded)) = self.loads.get(key) else {
                return None;
            };
            let found = match (path.get(depth + 1), target) {
                (Some(NodeKey::Schema { schema, .. }), _) => loaded
                    .items
                    .iter()
                    .any(|item| item.kind == MetadataItemKind::Schema && item.name == *schema),
                // @NOTE: every schema has its two routine folders.
                (Some(_), _) => true,
                (None, RevealTarget::Routine { name, .. }) => {
                    return routine_end(target, key, loaded, name);
                }
                (None, _) => return Some(RevealEnd::Found(key.tree_id())),
            };
            if !found {
                let (RevealTarget::Schema { schema, .. } | RevealTarget::Routine { schema, .. }) =
                    target
                else {
                    return None;
                };
                return missing(target, loaded, schema);
            }
        }
        None
    }
}

fn routine_end(
    target: &RevealTarget,
    folder: &NodeKey,
    loaded: &super::Loaded,
    name: &str,
) -> Option<RevealEnd> {
    let row = loaded
        .items
        .iter()
        .filter(|item| item.name == name)
        .find_map(|item| match &item.kind {
            MetadataItemKind::Function { arguments, .. }
            | MetadataItemKind::Procedure { arguments } => {
                Some(routine_tree_id(folder, name, arguments))
            }
            _ => None,
        });
    match row {
        Some(id) => Some(RevealEnd::Found(id)),
        None => missing(target, loaded, name),
    }
}

/// Only a fresh listing can tell that a name is gone; a stale one is being reloaded.
fn missing(target: &RevealTarget, loaded: &super::Loaded, name: &str) -> Option<RevealEnd> {
    matches!(loaded.freshness, Freshness::Fresh).then(|| RevealEnd::Missing {
        connection: target.connection(),
        name: name.to_string(),
    })
}
