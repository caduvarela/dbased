use std::collections::{HashMap, HashSet};

use dbased_commands::{
    Command, ConnectionId, ConnectionState, ConnectionSummary, DatabaseKind, Endpoint, ErrorInfo,
    FolderId, ListLimit, MetadataItem, MetadataItemKind, MetadataNode, PasswordSource, RequestId,
};

use super::connection_form::may_be_unencrypted;
use super::{
    connections::{ConnectionsModel, kind_label, state_label},
    details::{Routine, SourceObject},
    ids::IdAllocator,
};

mod groups;
mod reveal;

pub use reveal::{RevealEnd, RevealTarget};

const SQLITE_MAIN_SCHEMA: &str = "main";

/// Identifies one expandable node of the explorer tree.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NodeKey {
    Connection(ConnectionId),
    Schema {
        connection: ConnectionId,
        schema: String,
    },
    Table {
        connection: ConnectionId,
        schema: String,
        name: String,
    },
    Functions {
        connection: ConnectionId,
        schema: String,
    },
    Procedures {
        connection: ConnectionId,
        schema: String,
    },
    Triggers {
        connection: ConnectionId,
        schema: String,
    },
    Sequences {
        connection: ConnectionId,
        schema: String,
    },
    Events {
        connection: ConnectionId,
        schema: String,
    },
    Roles(ConnectionId),
}

impl NodeKey {
    pub fn connection(&self) -> ConnectionId {
        match self {
            NodeKey::Connection(connection)
            | NodeKey::Schema { connection, .. }
            | NodeKey::Table { connection, .. }
            | NodeKey::Functions { connection, .. }
            | NodeKey::Procedures { connection, .. }
            | NodeKey::Triggers { connection, .. }
            | NodeKey::Sequences { connection, .. }
            | NodeKey::Events { connection, .. }
            | NodeKey::Roles(connection) => *connection,
        }
    }

    pub fn metadata_node(&self) -> MetadataNode {
        match self {
            NodeKey::Connection(_) => MetadataNode::Connection,
            NodeKey::Schema { schema, .. } => MetadataNode::Schema {
                schema: schema.clone(),
            },
            NodeKey::Table { schema, name, .. } => MetadataNode::Table {
                schema: schema.clone(),
                name: name.clone(),
            },
            NodeKey::Functions { schema, .. } => MetadataNode::Functions {
                schema: schema.clone(),
            },
            NodeKey::Procedures { schema, .. } => MetadataNode::Procedures {
                schema: schema.clone(),
            },
            NodeKey::Triggers { schema, .. } => MetadataNode::Triggers {
                schema: schema.clone(),
            },
            NodeKey::Sequences { schema, .. } => MetadataNode::Sequences {
                schema: schema.clone(),
            },
            NodeKey::Events { schema, .. } => MetadataNode::Events {
                schema: schema.clone(),
            },
            NodeKey::Roles(_) => MetadataNode::Roles,
        }
    }

    pub fn from_node(connection: ConnectionId, node: &MetadataNode) -> Self {
        match node {
            MetadataNode::Connection => NodeKey::Connection(connection),
            MetadataNode::Schema { schema } => NodeKey::Schema {
                connection,
                schema: schema.clone(),
            },
            MetadataNode::Table { schema, name } => NodeKey::Table {
                connection,
                schema: schema.clone(),
                name: name.clone(),
            },
            MetadataNode::Functions { schema } => NodeKey::Functions {
                connection,
                schema: schema.clone(),
            },
            MetadataNode::Procedures { schema } => NodeKey::Procedures {
                connection,
                schema: schema.clone(),
            },
            MetadataNode::Triggers { schema } => NodeKey::Triggers {
                connection,
                schema: schema.clone(),
            },
            MetadataNode::Sequences { schema } => NodeKey::Sequences {
                connection,
                schema: schema.clone(),
            },
            MetadataNode::Events { schema } => NodeKey::Events {
                connection,
                schema: schema.clone(),
            },
            MetadataNode::Roles => NodeKey::Roles(connection),
        }
    }

    /// Stable id for the tree widget.
    pub fn tree_id(&self) -> String {
        format!("{self:?}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeKind {
    /// A folder of connections (docs/PROJECT.md Part 17).
    Folder {
        id: FolderId,
    },
    Connection {
        database: DatabaseKind,
        state: ConnectionState,
        /// The connection refuses writes (docs/PROJECT.md 32.3).
        read_only: bool,
        /// TLS is `prefer` or `disable`: shown as a warning badge (docs/PROJECT.md 5.3).
        unencrypted: bool,
    },
    Schema,
    Table,
    View,
    /// A folder of objects of one kind: "Functions", "Triggers", "Roles".
    Group,
    Function(Routine),
    Procedure(Routine),
    /// A trigger, sequence, event or role.
    Object {
        source: SourceObject,
        /// Only a role that cannot log in is false.
        can_log_in: bool,
    },
    Column {
        nullable: bool,
    },
    /// A row that is not data: "Loading...", "(empty)" or an error message.
    Placeholder,
    /// What a list could not tell: a whole sentence, which the row may not have room for.
    Limit,
}

/// One node of the tree as the view draws it; the view never needs to know the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplorerNode {
    pub id: String,
    /// Present for the nodes the user can expand.
    pub key: Option<NodeKey>,
    pub label: String,
    pub detail: Option<String>,
    /// The SSH server a connection goes through.
    pub through: Option<String>,
    pub kind: NodeKind,
    pub expanded: bool,
    pub activity: NodeActivity,
    pub children: Vec<ExplorerNode>,
}

impl ExplorerNode {
    /// What the row opens a DDL tab of; `None` for the rows that have none.
    pub fn source(&self) -> Option<SourceObject> {
        match &self.kind {
            NodeKind::Function(routine) | NodeKind::Procedure(routine) => {
                Some(SourceObject::Routine(routine.clone()))
            }
            NodeKind::Object { source, .. } => Some(source.clone()),
            _ => None,
        }
    }

    /// What the row's icon stands for; `None` for a row that has no icon.
    pub fn description(&self) -> Option<String> {
        let description = match &self.kind {
            NodeKind::Folder { .. } => crate::i18n::text("node.user_folder").to_string(),
            NodeKind::Connection {
                database, state, ..
            } => tr!(
                "node.connection",
                kind = kind_label(*database),
                state = state_label(*state)
            ),
            NodeKind::Schema => tr!("node.schema"),
            NodeKind::Table => tr!("node.table"),
            NodeKind::View => tr!("node.view"),
            NodeKind::Group => tr!("node.folder", name = self.label.to_lowercase()),
            NodeKind::Object { source, can_log_in } => groups::object_kind(source, *can_log_in),
            NodeKind::Function(_) => tr!("node.function"),
            NodeKind::Procedure(_) => tr!("node.procedure"),
            NodeKind::Column { nullable } => {
                let type_name = self
                    .detail
                    .as_deref()
                    .unwrap_or_else(|| crate::i18n::text("node.unknown_type"));
                let nullability = crate::i18n::text(if *nullable {
                    "node.nullable"
                } else {
                    "node.not_null"
                });
                tr!(
                    "node.column",
                    data_type = type_name,
                    nullability = nullability
                )
            }
            NodeKind::Placeholder | NodeKind::Limit => return None,
        };
        match &self.through {
            Some(server) => Some(tr!(
                "node.through",
                connection = description,
                server = server
            )),
            None => Some(description),
        }
    }
}

/// What the tree shows for one node's children (docs/PROJECT.md 4.1, 4.2).
#[derive(Debug, Clone)]
enum LoadState {
    /// Expanding a disconnected connection sent a `Connect`; the load follows its success.
    Connecting,
    Loading(RequestId),
    Loaded(Loaded),
    Failed(String),
}

/// Children on screen. After an invalidation they stay on screen, and are replaced in place
/// when the reload answers.
#[derive(Debug, Clone)]
struct Loaded {
    items: Vec<MetadataItem>,
    /// What the list could not tell.
    limits: Vec<ListLimit>,
    freshness: Freshness,
}

#[derive(Debug, Clone)]
enum Freshness {
    Fresh,
    /// The schema may have changed: reload when the node is next on screen.
    Stale,
    Refreshing(RequestId),
    RefreshFailed,
}

/// What the row of an expandable node says about its children.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeActivity {
    Idle,
    /// A reload is in flight; the children shown may be out of date.
    Refreshing,
    /// The last reload failed; the children shown may be out of date.
    RefreshFailed,
}

/// What a failed request meant for the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadFailure {
    /// A first load failed; the node shows the message.
    Shown,
    /// A reload failed; the node keeps its children and the user should be told.
    RefreshFailed,
    /// The answer was no longer wanted.
    Superseded,
}

/// Expansion and lazy-loaded children of the explorer tree (docs/PROJECT.md 4.1).
#[derive(Debug, Default)]
pub struct ExplorerModel {
    expanded: HashSet<NodeKey>,
    loads: HashMap<NodeKey, LoadState>,
    // @NOTE: expanded on its own only once, so a schema the user collapsed stays collapsed.
    default_schema_opened: HashSet<ConnectionId>,
    // @NOTE: requests whose answer is no longer wanted, so their failure raises no notice.
    superseded: HashSet<RequestId>,
    reveal: Option<RevealTarget>,
    /// What was open last time, opened again once its connection is.
    remembered: HashSet<NodeKey>,
    // @NOTE: folders are open unless the user closed them.
    closed_folders: HashSet<FolderId>,
}

impl ExplorerModel {
    pub fn is_expanded(&self, key: &NodeKey) -> bool {
        self.expanded.contains(key)
    }

    /// Keeps a node of the last session without connecting anything (docs/PROJECT.md 18.4).
    pub fn remember(&mut self, key: NodeKey) {
        self.remembered.insert(key);
    }

    /// What the session saves: the open nodes and those still waiting for their connection.
    pub fn nodes_to_save(&self) -> Vec<NodeKey> {
        let mut keys: Vec<NodeKey> = self.expanded.union(&self.remembered).cloned().collect();
        keys.sort_by_cached_key(NodeKey::tree_id);
        keys
    }

    /// Opens what was remembered of a connection that is now open, and loads what shows.
    pub fn open_remembered(
        &mut self,
        connection: ConnectionId,
        ids: &mut IdAllocator,
    ) -> Vec<Command> {
        let of_connection: Vec<NodeKey> = self
            .remembered
            .iter()
            .filter(|key| key.connection() == connection)
            .cloned()
            .collect();
        if of_connection.is_empty() {
            return Vec::new();
        }
        for key in of_connection {
            self.remembered.remove(&key);
            self.expanded.insert(key);
        }
        self.reloads_under(&NodeKey::Connection(connection), ids)
    }

    /// Loads the open nodes under one whose children just arrived.
    pub fn load_expanded_under(
        &mut self,
        connection: ConnectionId,
        node: &MetadataNode,
        ids: &mut IdAllocator,
    ) -> Vec<Command> {
        self.reloads_under(&NodeKey::from_node(connection, node), ids)
    }

    pub fn is_folder_open(&self, folder: FolderId) -> bool {
        !self.closed_folders.contains(&folder)
    }

    /// In a stable order, so that the saved session only changes when a folder does.
    pub fn closed_folders(&self) -> Vec<FolderId> {
        let mut folders: Vec<FolderId> = self.closed_folders.iter().copied().collect();
        folders.sort_by_key(|folder| folder.0);
        folders
    }

    pub fn set_folder_open(&mut self, folder: FolderId, open: bool) {
        if open {
            self.closed_folders.remove(&folder);
        } else {
            self.closed_folders.insert(folder);
        }
    }

    /// Expands or collapses a node; expanding loads (or reloads) what is on screen under it.
    pub fn toggle(
        &mut self,
        key: &NodeKey,
        connections: &ConnectionsModel,
        ids: &mut IdAllocator,
    ) -> Vec<Command> {
        if self.expanded.remove(key) {
            return Vec::new();
        }
        self.expanded.insert(key.clone());
        if let NodeKey::Connection(id) = key
            && let Some(connection) = connections.get(*id)
            && connection.state == ConnectionState::Disconnected
        {
            return self.connect_for(key, *id, ids);
        }
        self.reloads_under(key, ids)
    }

    /// Opens a node and keeps it open. A closed connection is connected first.
    pub fn open(
        &mut self,
        key: &NodeKey,
        connections: &ConnectionsModel,
        ids: &mut IdAllocator,
    ) -> Vec<Command> {
        let connecting = matches!(key, NodeKey::Connection(id)
            if connections.state_of(Some(*id)) == Some(ConnectionState::Connecting));
        if connecting {
            self.expanded.insert(key.clone());
            return Vec::new();
        }
        // @NOTE: removed first, so that toggling is what opens it.
        self.expanded.remove(key);
        self.toggle(key, connections, ids)
    }

    /// The Core answers `PasswordRequired` when the saved password is missing, and the prompt
    /// takes over; the load follows the connection (see `connected`).
    fn connect_for(
        &mut self,
        key: &NodeKey,
        id: ConnectionId,
        ids: &mut IdAllocator,
    ) -> Vec<Command> {
        if matches!(self.loads.get(key), Some(LoadState::Connecting)) {
            return Vec::new();
        }
        self.loads.insert(key.clone(), LoadState::Connecting);
        vec![Command::Connect {
            request: ids.request(),
            id,
            password: PasswordSource::Saved,
            ssh_secret: PasswordSource::Saved,
        }]
    }

    /// The connection an expansion asked for is open: load its children, unless the user
    /// collapsed it meanwhile. After a password prompt the node was forgotten, so it opens.
    pub fn connected(&mut self, connection: ConnectionId, ids: &mut IdAllocator) -> Vec<Command> {
        let root = NodeKey::Connection(connection);
        match self.loads.get(&root) {
            Some(LoadState::Connecting) => {
                self.loads.remove(&root);
            }
            None => {
                self.expanded.insert(root.clone());
            }
            Some(_) => return Vec::new(),
        }
        self.reloads_under(&root, ids)
    }

    /// Requests whatever is on screen under `key` and not up to date: first loads, failed
    /// ones, and stale or failed reloads. Hidden nodes wait until they are shown.
    fn reloads_under(&mut self, key: &NodeKey, ids: &mut IdAllocator) -> Vec<Command> {
        let mut commands = Vec::new();
        self.collect_reloads(key, ids, &mut commands);
        commands
    }

    fn collect_reloads(&mut self, key: &NodeKey, ids: &mut IdAllocator, out: &mut Vec<Command>) {
        if !self.expanded.contains(key) {
            return;
        }
        let needs_request = match self.loads.get(key) {
            None | Some(LoadState::Failed(_)) => true,
            Some(LoadState::Loaded(loaded)) => {
                matches!(
                    loaded.freshness,
                    Freshness::Stale | Freshness::RefreshFailed
                )
            }
            Some(LoadState::Connecting | LoadState::Loading(_)) => false,
        };
        if needs_request {
            let request = ids.request();
            match self.loads.get_mut(key) {
                Some(LoadState::Loaded(loaded)) => {
                    loaded.freshness = Freshness::Refreshing(request);
                }
                _ => {
                    self.loads.insert(key.clone(), LoadState::Loading(request));
                }
            }
            out.push(Command::LoadChildren {
                request,
                connection: key.connection(),
                node: key.metadata_node(),
            });
        }
        for child in self.child_keys(key) {
            self.collect_reloads(&child, ids, out);
        }
    }

    /// The expandable children of a loaded node.
    fn child_keys(&self, key: &NodeKey) -> Vec<NodeKey> {
        let Some(LoadState::Loaded(loaded)) = self.loads.get(key) else {
            return Vec::new();
        };
        let connection = key.connection();
        let mut keys: Vec<NodeKey> = loaded
            .items
            .iter()
            .filter_map(|item| match (&item.kind, key) {
                (MetadataItemKind::Schema, _) => Some(NodeKey::Schema {
                    connection,
                    schema: item.name.clone(),
                }),
                (
                    MetadataItemKind::Table | MetadataItemKind::View,
                    NodeKey::Schema { schema, .. },
                ) => Some(NodeKey::Table {
                    connection,
                    schema: schema.clone(),
                    name: item.name.clone(),
                }),
                _ => None,
            })
            .collect();
        keys.extend(groups::keys_under(key));
        keys
    }

    /// A SQLite database has one schema worth showing, `main`, so it opens along with its
    /// connection (docs/PROJECT.md 12.10). Called after the children of `node` arrived.
    pub fn open_default_schema(
        &mut self,
        connection: ConnectionId,
        node: &MetadataNode,
        connections: &ConnectionsModel,
        ids: &mut IdAllocator,
    ) -> Vec<Command> {
        let is_sqlite = connections
            .get(connection)
            .is_some_and(|summary| summary.settings.kind() == DatabaseKind::Sqlite);
        if !is_sqlite || *node != MetadataNode::Connection {
            return Vec::new();
        }
        let root = NodeKey::Connection(connection);
        let has_main = matches!(
            self.loads.get(&root),
            Some(LoadState::Loaded(loaded)) if loaded.items.iter().any(|item| {
                item.kind == MetadataItemKind::Schema && item.name == SQLITE_MAIN_SCHEMA
            })
        );
        if !has_main || !self.default_schema_opened.insert(connection) {
            return Vec::new();
        }
        let main = NodeKey::Schema {
            connection,
            schema: SQLITE_MAIN_SCHEMA.to_string(),
        };
        if self.is_expanded(&main) {
            return Vec::new();
        }
        self.toggle(&main, connections, ids)
    }

    /// The schema of `connection` may have changed. Everything loaded stays on screen, marked
    /// stale; what is visible reloads now and updates in place, the rest on its next expand
    /// (docs/PROJECT.md 4.2).
    pub fn invalidate(&mut self, connection: ConnectionId, ids: &mut IdAllocator) -> Vec<Command> {
        let mut dropped = Vec::new();
        for (key, load) in &mut self.loads {
            if key.connection() != connection {
                continue;
            }
            // @NOTE: a closed group may hold thousands of rows that nobody is looking at.
            let closed_group = groups::is_object_group(key) && !self.expanded.contains(key);
            match load {
                LoadState::Loaded(loaded) if closed_group => {
                    if let Freshness::Refreshing(request) = loaded.freshness {
                        self.superseded.insert(request);
                    }
                    dropped.push(key.clone());
                }
                LoadState::Loaded(loaded) => {
                    if let Freshness::Refreshing(request) = loaded.freshness {
                        self.superseded.insert(request);
                    }
                    loaded.freshness = Freshness::Stale;
                }
                // @NOTE: a first load in flight may have read the old schema.
                LoadState::Loading(request) => {
                    self.superseded.insert(*request);
                    dropped.push(key.clone());
                }
                LoadState::Failed(_) => dropped.push(key.clone()),
                LoadState::Connecting => {}
            }
        }
        for key in dropped {
            self.loads.remove(&key);
        }
        self.reloads_under(&NodeKey::Connection(connection), ids)
    }

    /// Returns true when the event answered a pending load or reload.
    pub fn apply_children(
        &mut self,
        request: RequestId,
        connection: ConnectionId,
        node: &MetadataNode,
        items: Vec<MetadataItem>,
        limits: Vec<ListLimit>,
    ) -> bool {
        if self.superseded.remove(&request) {
            return false;
        }
        let key = NodeKey::from_node(connection, node);
        let answers = match self.loads.get(&key) {
            Some(LoadState::Loading(pending)) => *pending == request,
            Some(LoadState::Loaded(loaded)) => {
                matches!(loaded.freshness, Freshness::Refreshing(pending) if pending == request)
            }
            _ => false,
        };
        if !answers {
            return false;
        }
        self.prune_vanished(&key, &items);
        self.loads.insert(
            key,
            LoadState::Loaded(Loaded {
                items,
                limits,
                freshness: Freshness::Fresh,
            }),
        );
        true
    }

    /// Forgets what was open under items that the new listing of `parent` no longer has.
    fn prune_vanished(&mut self, parent: &NodeKey, items: &[MetadataItem]) {
        let has_schema = |name: &str| {
            items
                .iter()
                .any(|item| item.kind == MetadataItemKind::Schema && item.name == name)
        };
        let has_table = |name: &str| {
            items.iter().any(|item| {
                matches!(item.kind, MetadataItemKind::Table | MetadataItemKind::View)
                    && item.name == name
            })
        };
        let vanished = |key: &NodeKey| match (parent, key) {
            (
                NodeKey::Connection(_),
                NodeKey::Schema { schema, .. }
                | NodeKey::Table { schema, .. }
                | NodeKey::Functions { schema, .. }
                | NodeKey::Procedures { schema, .. }
                | NodeKey::Triggers { schema, .. }
                | NodeKey::Sequences { schema, .. }
                | NodeKey::Events { schema, .. },
            ) => !has_schema(schema),
            (
                NodeKey::Schema {
                    schema: parent_schema,
                    ..
                },
                NodeKey::Table { schema, name, .. },
            ) => schema == parent_schema && !has_table(name),
            _ => false,
        };
        let connection = parent.connection();
        self.expanded
            .retain(|key| key.connection() != connection || !vanished(key));
        let gone: Vec<NodeKey> = self
            .loads
            .keys()
            .filter(|key| key.connection() == connection && vanished(key))
            .cloned()
            .collect();
        for key in gone {
            match self.loads.remove(&key) {
                Some(LoadState::Loading(request)) => {
                    self.superseded.insert(request);
                }
                Some(LoadState::Loaded(Loaded {
                    freshness: Freshness::Refreshing(request),
                    ..
                })) => {
                    self.superseded.insert(request);
                }
                _ => {}
            }
        }
    }

    /// `None` when the failed request was not a load of the tree.
    pub fn apply_failure(&mut self, request: RequestId, error: &ErrorInfo) -> Option<LoadFailure> {
        if self.superseded.remove(&request) {
            return Some(LoadFailure::Superseded);
        }
        let message = crate::i18n::error_message(error);
        for (key, load) in &mut self.loads {
            match load {
                LoadState::Loading(pending) if *pending == request => {
                    let revealing_failed = self
                        .reveal
                        .as_ref()
                        .is_some_and(|target| target.connection() == key.connection());
                    *load = LoadState::Failed(message);
                    if revealing_failed {
                        self.reveal = None;
                    }
                    return Some(LoadFailure::Shown);
                }
                LoadState::Loaded(loaded) if matches!(loaded.freshness, Freshness::Refreshing(pending) if pending == request) =>
                {
                    loaded.freshness = Freshness::RefreshFailed;
                    return Some(LoadFailure::RefreshFailed);
                }
                _ => {}
            }
        }
        None
    }

    /// Drops everything cached for a connection (it went away or disconnected).
    pub fn forget_connection(&mut self, connection: ConnectionId) {
        self.expanded.retain(|key| key.connection() != connection);
        self.loads.retain(|key, _| key.connection() != connection);
        self.default_schema_opened.remove(&connection);
    }

    pub fn retain_connections(&mut self, connections: &ConnectionsModel) {
        if let Some(target) = &self.reveal
            && connections.get(target.connection()).is_none()
        {
            self.reveal = None;
        }
        self.expanded
            .retain(|key| connections.get(key.connection()).is_some());
        self.remembered
            .retain(|key| connections.get(key.connection()).is_some());
        self.loads
            .retain(|key, _| connections.get(key.connection()).is_some());
        self.default_schema_opened
            .retain(|connection| connections.get(*connection).is_some());
        self.closed_folders.retain(|folder| {
            let mut folders = connections.folders().iter();
            folders.any(|known| known.id == *folder)
        });
    }

    /// The whole tree, ready to draw: folders first, then the connections in none.
    pub fn nodes(&self, connections: &ConnectionsModel) -> Vec<ExplorerNode> {
        let folders = connections.folders().iter();
        let mut nodes: Vec<ExplorerNode> = folders
            .map(|folder| self.folder_node(folder.id, &folder.name, connections))
            .collect();
        nodes.extend(self.connections_in(None, connections));
        nodes
    }

    fn folder_node(
        &self,
        id: FolderId,
        name: &str,
        connections: &ConnectionsModel,
    ) -> ExplorerNode {
        let node_id = folder_tree_id(id);
        let mut children = self.connections_in(Some(id), connections);
        // @NOTE: the tree treats a node as a folder only when it has children.
        if children.is_empty() {
            children.push(placeholder_node(
                &node_id,
                crate::i18n::text("explorer.folder_empty"),
            ));
        }
        ExplorerNode {
            id: node_id,
            key: None,
            label: name.to_string(),
            detail: None,
            kind: NodeKind::Folder { id },
            expanded: self.is_folder_open(id),
            activity: NodeActivity::Idle,
            through: None,
            children,
        }
    }

    fn connections_in(
        &self,
        folder: Option<FolderId>,
        connections: &ConnectionsModel,
    ) -> Vec<ExplorerNode> {
        connections
            .ids_in(folder)
            .filter_map(|id| connections.get(id))
            .map(|connection| self.connection_node(connection))
            .collect()
    }

    fn connection_node(&self, connection: &ConnectionSummary) -> ExplorerNode {
        let key = NodeKey::Connection(connection.id);
        let mut node = self.expandable(
            connection.settings.kind(),
            key,
            connection.settings.name.clone(),
            NodeKind::Connection {
                database: connection.settings.kind(),
                state: connection.state,
                read_only: connection.settings.read_only,
                unencrypted: is_unencrypted(&connection.settings.endpoint),
            },
        );
        node.detail = Some(endpoint_detail(&connection.settings.endpoint));
        node.through = ssh_server(&connection.settings.endpoint);
        node
    }

    fn expandable(
        &self,
        database: DatabaseKind,
        key: NodeKey,
        label: String,
        kind: NodeKind,
    ) -> ExplorerNode {
        let expanded = self.is_expanded(&key);
        let children = self.children_of(database, &key);
        let activity = self.activity_of(&key);
        ExplorerNode {
            id: key.tree_id(),
            key: Some(key),
            label,
            detail: None,
            through: None,
            kind,
            expanded,
            activity,
            children,
        }
    }

    fn activity_of(&self, key: &NodeKey) -> NodeActivity {
        match self.loads.get(key) {
            Some(LoadState::Loaded(loaded)) => match loaded.freshness {
                Freshness::Refreshing(_) => NodeActivity::Refreshing,
                Freshness::RefreshFailed => NodeActivity::RefreshFailed,
                Freshness::Fresh | Freshness::Stale => NodeActivity::Idle,
            },
            _ => NodeActivity::Idle,
        }
    }

    fn children_of(&self, database: DatabaseKind, key: &NodeKey) -> Vec<ExplorerNode> {
        let placeholder = |text: &str| vec![placeholder_node(&key.tree_id(), text)];
        match self.loads.get(key) {
            None | Some(LoadState::Connecting | LoadState::Loading(_)) => {
                placeholder(crate::i18n::text("explorer.loading"))
            }
            Some(LoadState::Failed(message)) => {
                placeholder(&tr!("explorer.load_failed", message = message))
            }
            Some(LoadState::Loaded(loaded)) => {
                let mut children: Vec<ExplorerNode> = loaded
                    .items
                    .iter()
                    .map(|item| self.child_node(database, key, item))
                    .collect();
                children.extend(self.groups(database, key));
                children.extend(groups::limit_rows(key, &loaded.limits));
                if children.is_empty() {
                    return placeholder(crate::i18n::text("explorer.nothing"));
                }
                children
            }
        }
    }

    fn child_node(
        &self,
        database: DatabaseKind,
        parent: &NodeKey,
        item: &MetadataItem,
    ) -> ExplorerNode {
        let connection = parent.connection();
        match &item.kind {
            MetadataItemKind::Schema => self.expandable(
                database,
                NodeKey::Schema {
                    connection,
                    schema: item.name.clone(),
                },
                item.name.clone(),
                NodeKind::Schema,
            ),
            MetadataItemKind::Table | MetadataItemKind::View => {
                let kind = if item.kind == MetadataItemKind::Table {
                    NodeKind::Table
                } else {
                    NodeKind::View
                };
                let schema = match parent {
                    NodeKey::Schema { schema, .. } => schema.clone(),
                    _ => String::new(),
                };
                self.expandable(
                    database,
                    NodeKey::Table {
                        connection,
                        schema,
                        name: item.name.clone(),
                    },
                    item.name.clone(),
                    kind,
                )
            }
            MetadataItemKind::Function {
                arguments,
                return_type,
            } => routine_node(
                parent,
                &item.name,
                arguments,
                Some(return_type.clone()),
                false,
            ),
            MetadataItemKind::Procedure { arguments } => {
                routine_node(parent, &item.name, arguments, None, true)
            }
            MetadataItemKind::Trigger { .. }
            | MetadataItemKind::Sequence { .. }
            | MetadataItemKind::Event
            | MetadataItemKind::Role { .. } => groups::object_node(parent, item),
            MetadataItemKind::Column {
                type_name,
                nullable,
            } => ExplorerNode {
                id: format!("{}/column/{}", parent.tree_id(), item.name),
                key: None,
                label: item.name.clone(),
                detail: Some(type_name.clone()),
                kind: NodeKind::Column {
                    nullable: *nullable,
                },
                expanded: false,
                activity: NodeActivity::Idle,
                through: None,
                children: Vec::new(),
            },
        }
    }
}

fn placeholder_node(parent: &str, text: &str) -> ExplorerNode {
    ExplorerNode {
        id: format!("{parent}/placeholder"),
        key: None,
        label: text.to_string(),
        detail: None,
        through: None,
        kind: NodeKind::Placeholder,
        expanded: false,
        activity: NodeActivity::Idle,
        children: Vec::new(),
    }
}

pub fn folder_tree_id(folder: FolderId) -> String {
    format!("folder/{}", folder.0)
}

fn routine_tree_id(parent: &NodeKey, name: &str, arguments: &str) -> String {
    format!("{}/routine/{name}({arguments})", parent.tree_id())
}

/// The label carries the arguments, so overloads read (and are identified) as distinct rows.
fn routine_node(
    parent: &NodeKey,
    name: &str,
    arguments: &str,
    return_type: Option<String>,
    procedure: bool,
) -> ExplorerNode {
    let signature = format!("{name}({arguments})");
    let schema = match parent {
        NodeKey::Functions { schema, .. } | NodeKey::Procedures { schema, .. } => schema.clone(),
        _ => String::new(),
    };
    let routine = Routine {
        schema,
        name: name.to_string(),
        arguments: arguments.to_string(),
        result: return_type.clone(),
        procedure,
    };
    let kind = if procedure {
        NodeKind::Procedure(routine)
    } else {
        NodeKind::Function(routine)
    };
    ExplorerNode {
        id: routine_tree_id(parent, name, arguments),
        key: None,
        label: signature,
        detail: return_type,
        through: None,
        kind,
        expanded: false,
        activity: NodeActivity::Idle,
        children: Vec::new(),
    }
}

fn is_unencrypted(endpoint: &Endpoint) -> bool {
    matches!(endpoint, Endpoint::Server(server) if may_be_unencrypted(server.tls))
}

fn ssh_server(endpoint: &Endpoint) -> Option<String> {
    match endpoint {
        Endpoint::Server(server) => server.ssh.as_ref().map(|ssh| ssh.host.clone()),
        Endpoint::File(_) => None,
    }
}

/// The server address, or the file name of a SQLite database.
pub(super) fn endpoint_detail(endpoint: &Endpoint) -> String {
    match endpoint {
        Endpoint::Server(server) => format!("{}:{}", server.host, server.port),
        Endpoint::File(file) => {
            let name = file.path.file_name().unwrap_or(file.path.as_os_str());
            name.to_string_lossy().into_owned()
        }
    }
}

#[cfg(test)]
mod tests;
