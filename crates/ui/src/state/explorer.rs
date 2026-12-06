use std::collections::{HashMap, HashSet};

use dbased_commands::{
    Command, ConnectionId, ConnectionState, DatabaseKind, Endpoint, ErrorInfo, MetadataItem,
    MetadataItemKind, MetadataNode, PasswordSource, RequestId, TlsMode,
};

use super::{connections::ConnectionsModel, ids::IdAllocator};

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
}

impl NodeKey {
    pub fn connection(&self) -> ConnectionId {
        match self {
            NodeKey::Connection(connection)
            | NodeKey::Schema { connection, .. }
            | NodeKey::Table { connection, .. }
            | NodeKey::Functions { connection, .. }
            | NodeKey::Procedures { connection, .. } => *connection,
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
        }
    }

    fn from_node(connection: ConnectionId, node: &MetadataNode) -> Self {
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
        }
    }

    /// Stable id for the tree widget.
    pub fn tree_id(&self) -> String {
        format!("{self:?}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeKind {
    Connection {
        database: DatabaseKind,
        state: ConnectionState,
        /// A database file opened without write access (docs/PROJECT.md 12.2).
        read_only: bool,
        /// TLS is `prefer` or `disable`: shown as a warning badge (docs/PROJECT.md 5.3).
        unencrypted: bool,
    },
    Schema,
    Table,
    View,
    /// The "Functions" or "Procedures" folder of a schema.
    RoutineGroup,
    Function,
    Procedure,
    Column {
        nullable: bool,
    },
    /// A row that is not data: "Loading...", "(empty)" or an error message.
    Placeholder,
}

/// One node of the tree as the view draws it; the view never needs to know the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplorerNode {
    pub id: String,
    /// Present for the nodes the user can expand.
    pub key: Option<NodeKey>,
    pub label: String,
    pub detail: Option<String>,
    pub kind: NodeKind,
    pub expanded: bool,
    pub activity: NodeActivity,
    pub children: Vec<ExplorerNode>,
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
}

impl ExplorerModel {
    pub fn is_expanded(&self, key: &NodeKey) -> bool {
        self.expanded.contains(key)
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
        if let NodeKey::Schema { schema, .. } = key {
            keys.push(NodeKey::Functions {
                connection,
                schema: schema.clone(),
            });
            keys.push(NodeKey::Procedures {
                connection,
                schema: schema.clone(),
            });
        }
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
            match load {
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
                | NodeKey::Procedures { schema, .. },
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
        let message = error.message.clone();
        for load in self.loads.values_mut() {
            match load {
                LoadState::Loading(pending) if *pending == request => {
                    *load = LoadState::Failed(message);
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
        self.expanded
            .retain(|key| connections.get(key.connection()).is_some());
        self.loads
            .retain(|key, _| connections.get(key.connection()).is_some());
        self.default_schema_opened
            .retain(|connection| connections.get(*connection).is_some());
    }

    /// The whole tree, ready to draw.
    pub fn nodes(&self, connections: &ConnectionsModel) -> Vec<ExplorerNode> {
        connections
            .items()
            .iter()
            .map(|connection| {
                let key = NodeKey::Connection(connection.id);
                let mut node = self.expandable(
                    key,
                    connection.settings.name.clone(),
                    NodeKind::Connection {
                        database: connection.settings.kind(),
                        state: connection.state,
                        read_only: is_read_only(&connection.settings.endpoint),
                        unencrypted: is_unencrypted(&connection.settings.endpoint),
                    },
                );
                node.detail = Some(endpoint_detail(&connection.settings.endpoint));
                node
            })
            .collect()
    }

    fn expandable(&self, key: NodeKey, label: String, kind: NodeKind) -> ExplorerNode {
        let expanded = self.is_expanded(&key);
        let children = self.children_of(&key);
        let activity = self.activity_of(&key);
        ExplorerNode {
            id: key.tree_id(),
            key: Some(key),
            label,
            detail: None,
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

    fn children_of(&self, key: &NodeKey) -> Vec<ExplorerNode> {
        let placeholder = |text: &str| {
            vec![ExplorerNode {
                id: format!("{}/placeholder", key.tree_id()),
                key: None,
                label: text.to_string(),
                detail: None,
                kind: NodeKind::Placeholder,
                expanded: false,
                activity: NodeActivity::Idle,
                children: Vec::new(),
            }]
        };
        match self.loads.get(key) {
            None | Some(LoadState::Connecting | LoadState::Loading(_)) => placeholder("Loading..."),
            Some(LoadState::Failed(message)) => placeholder(&format!("Failed: {message}")),
            Some(LoadState::Loaded(loaded)) => {
                let mut children: Vec<ExplorerNode> = loaded
                    .items
                    .iter()
                    .map(|item| self.child_node(key, item))
                    .collect();
                children.extend(self.routine_groups(key));
                if children.is_empty() {
                    return placeholder("(empty)");
                }
                children
            }
        }
    }

    /// Every schema offers these folders; their content is only asked for when one is expanded.
    fn routine_groups(&self, parent: &NodeKey) -> Vec<ExplorerNode> {
        let NodeKey::Schema { connection, schema } = parent else {
            return Vec::new();
        };
        let functions = NodeKey::Functions {
            connection: *connection,
            schema: schema.clone(),
        };
        let procedures = NodeKey::Procedures {
            connection: *connection,
            schema: schema.clone(),
        };
        [(functions, "Functions"), (procedures, "Procedures")]
            .into_iter()
            .map(|(key, label)| self.expandable(key, label.to_string(), NodeKind::RoutineGroup))
            .collect()
    }

    fn child_node(&self, parent: &NodeKey, item: &MetadataItem) -> ExplorerNode {
        let connection = parent.connection();
        match &item.kind {
            MetadataItemKind::Schema => self.expandable(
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
                NodeKind::Function,
            ),
            MetadataItemKind::Procedure { arguments } => {
                routine_node(parent, &item.name, arguments, None, NodeKind::Procedure)
            }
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
                children: Vec::new(),
            },
        }
    }
}

/// The label carries the arguments, so overloads read (and are identified) as distinct rows.
fn routine_node(
    parent: &NodeKey,
    name: &str,
    arguments: &str,
    return_type: Option<String>,
    kind: NodeKind,
) -> ExplorerNode {
    let signature = format!("{name}({arguments})");
    ExplorerNode {
        id: format!("{}/routine/{signature}", parent.tree_id()),
        key: None,
        label: signature,
        detail: return_type,
        kind,
        expanded: false,
        activity: NodeActivity::Idle,
        children: Vec::new(),
    }
}

fn is_unencrypted(endpoint: &Endpoint) -> bool {
    matches!(endpoint, Endpoint::Server(server) if server.tls != TlsMode::Require)
}

fn is_read_only(endpoint: &Endpoint) -> bool {
    matches!(endpoint, Endpoint::File(file) if file.read_only)
}

/// The server address, or the file name of a SQLite database.
fn endpoint_detail(endpoint: &Endpoint) -> String {
    match endpoint {
        Endpoint::Server(server) => format!("{}:{}", server.host, server.port),
        Endpoint::File(file) => {
            let name = file.path.file_name().unwrap_or(file.path.as_os_str());
            name.to_string_lossy().into_owned()
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use dbased_commands::{
        ConnectionSettings, ConnectionSummary, ErrorKind, ServerEndpoint, ServerKind, TlsMode,
    };

    use super::*;

    const ROOT: ConnectionId = ConnectionId(1);

    fn connections_in(state: ConnectionState) -> ConnectionsModel {
        let mut model = ConnectionsModel::default();
        model.replace(vec![ConnectionSummary {
            id: ROOT,
            settings: ConnectionSettings {
                name: "Local".to_string(),
                endpoint: Endpoint::Server(ServerEndpoint {
                    kind: ServerKind::Postgres,
                    host: "127.0.0.1".to_string(),
                    port: 5432,
                    user: "u".to_string(),
                    database: "d".to_string(),
                    tls: TlsMode::Prefer,
                }),
            },
            password_saved: true,
            state,
        }]);
        model
    }

    fn connections() -> ConnectionsModel {
        connections_in(ConnectionState::Connected)
    }

    fn schema_item(name: &str) -> MetadataItem {
        MetadataItem {
            kind: MetadataItemKind::Schema,
            name: name.to_string(),
        }
    }

    fn table_item(name: &str) -> MetadataItem {
        MetadataItem {
            kind: MetadataItemKind::Table,
            name: name.to_string(),
        }
    }

    fn root() -> NodeKey {
        NodeKey::Connection(ROOT)
    }

    fn schema(name: &str) -> NodeKey {
        NodeKey::Schema {
            connection: ROOT,
            schema: name.to_string(),
        }
    }

    fn table(schema: &str, name: &str) -> NodeKey {
        NodeKey::Table {
            connection: ROOT,
            schema: schema.to_string(),
            name: name.to_string(),
        }
    }

    /// The request of the single load a command list asks for.
    fn only_load(commands: &[Command]) -> RequestId {
        match commands {
            [Command::LoadChildren { request, .. }] => *request,
            other => panic!("expected one load: {other:?}"),
        }
    }

    fn loads(commands: &[Command]) -> Vec<(RequestId, MetadataNode)> {
        commands
            .iter()
            .filter_map(|command| match command {
                Command::LoadChildren { request, node, .. } => Some((*request, node.clone())),
                _ => None,
            })
            .collect()
    }

    /// Expands `key` and answers its load.
    fn open(
        explorer: &mut ExplorerModel,
        key: &NodeKey,
        items: Vec<MetadataItem>,
        ids: &mut IdAllocator,
    ) {
        let commands = explorer.toggle(key, &connections(), ids);
        let request = only_load(&commands);
        assert!(explorer.apply_children(request, ROOT, &key.metadata_node(), items));
    }

    /// public (orders, users) open under an open connection.
    fn opened_schema(explorer: &mut ExplorerModel, ids: &mut IdAllocator) {
        open(explorer, &root(), vec![schema_item("public")], ids);
        open(
            explorer,
            &schema("public"),
            vec![table_item("orders"), table_item("users")],
            ids,
        );
    }

    fn labels(explorer: &ExplorerModel) -> Vec<String> {
        fn walk(node: &ExplorerNode, out: &mut Vec<String>) {
            out.push(node.label.clone());
            if node.expanded {
                node.children.iter().for_each(|child| walk(child, out));
            }
        }
        let mut out = Vec::new();
        for node in explorer.nodes(&connections()) {
            walk(&node, &mut out);
        }
        out
    }

    #[test]
    fn expanding_a_disconnected_connection_connects_first_and_loads_once_open() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        let disconnected = connections_in(ConnectionState::Disconnected);
        let commands = explorer.toggle(&root(), &disconnected, &mut ids);
        assert!(matches!(
            commands.as_slice(),
            [Command::Connect {
                password: PasswordSource::Saved,
                ..
            }]
        ));
        assert_eq!(
            explorer.nodes(&disconnected)[0].children[0].label,
            "Loading..."
        );

        let loaded = explorer.connected(ROOT, &mut ids);
        let request = only_load(&loaded);
        assert!(explorer.apply_children(request, ROOT, &MetadataNode::Connection, Vec::new()));
    }

    #[test]
    fn collapsing_while_connecting_keeps_it_closed_when_the_connection_opens() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        let disconnected = connections_in(ConnectionState::Disconnected);
        explorer.toggle(&root(), &disconnected, &mut ids);
        assert!(explorer.toggle(&root(), &disconnected, &mut ids).is_empty());
        assert!(explorer.connected(ROOT, &mut ids).is_empty());
        assert!(!explorer.is_expanded(&root()));
        assert!(
            !explorer
                .toggle(&root(), &connections(), &mut ids)
                .is_empty()
        );
    }

    #[test]
    fn a_connection_forgotten_while_connecting_opens_again_when_resumed() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        explorer.toggle(
            &root(),
            &connections_in(ConnectionState::Disconnected),
            &mut ids,
        );
        explorer.forget_connection(ROOT);
        let commands = explorer.connected(ROOT, &mut ids);
        assert_eq!(loads(&commands).len(), 1);
        assert!(explorer.is_expanded(&root()));
    }

    #[test]
    fn the_tree_shows_a_placeholder_until_children_arrive() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        explorer.toggle(&root(), &connections(), &mut ids);
        let nodes = explorer.nodes(&connections());
        assert!(nodes[0].expanded);
        assert_eq!(nodes[0].children[0].label, "Loading...");
        assert_eq!(nodes[0].children[0].kind, NodeKind::Placeholder);
    }

    #[test]
    fn loaded_children_replace_the_placeholder() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        open(
            &mut explorer,
            &root(),
            vec![schema_item("public")],
            &mut ids,
        );
        let nodes = explorer.nodes(&connections());
        assert_eq!(nodes[0].children.len(), 1);
        assert_eq!(nodes[0].children[0].label, "public");
        assert!(nodes[0].children[0].key.is_some());
    }

    #[test]
    fn collapsing_and_expanding_again_does_not_reload() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        open(&mut explorer, &root(), Vec::new(), &mut ids);
        assert!(
            explorer
                .toggle(&root(), &connections(), &mut ids)
                .is_empty()
        );
        assert!(!explorer.is_expanded(&root()));
        assert!(
            explorer
                .toggle(&root(), &connections(), &mut ids)
                .is_empty()
        );
        assert!(explorer.is_expanded(&root()));
    }

    #[test]
    fn a_failed_load_shows_the_message_and_can_be_retried() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        let request = only_load(&explorer.toggle(&root(), &connections(), &mut ids));
        let error = ErrorInfo {
            kind: ErrorKind::Connection,
            message: "refused".to_string(),
            database: None,
        };
        assert_eq!(
            explorer.apply_failure(request, &error),
            Some(LoadFailure::Shown)
        );
        assert_eq!(
            explorer.nodes(&connections())[0].children[0].label,
            "Failed: refused"
        );
        explorer.toggle(&root(), &connections(), &mut ids);
        let retry = explorer.toggle(&root(), &connections(), &mut ids);
        assert_eq!(loads(&retry).len(), 1);
    }

    #[test]
    fn a_stale_answer_is_ignored() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        explorer.toggle(&root(), &connections(), &mut ids);
        let applied =
            explorer.apply_children(RequestId(99), ROOT, &MetadataNode::Connection, Vec::new());
        assert!(!applied);
    }

    #[test]
    fn a_loaded_schema_offers_routine_folders_without_loading_them() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        opened_schema(&mut explorer, &mut ids);
        let nodes = explorer.nodes(&connections());
        let folders = &nodes[0].children[0].children;
        let names: Vec<&str> = folders.iter().map(|node| node.label.as_str()).collect();
        assert_eq!(names, vec!["orders", "users", "Functions", "Procedures"]);
        assert!(folders.iter().all(|node| !node.expanded));
    }

    #[test]
    fn expanding_the_functions_folder_loads_overloads_as_distinct_rows() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        opened_schema(&mut explorer, &mut ids);
        let key = NodeKey::Functions {
            connection: ROOT,
            schema: "public".to_string(),
        };
        let commands = explorer.toggle(&key, &connections(), &mut ids);
        let request = only_load(&commands);
        let overload = |arguments: &str| MetadataItem {
            kind: MetadataItemKind::Function {
                arguments: arguments.to_string(),
                return_type: "integer".to_string(),
            },
            name: "area".to_string(),
        };
        explorer.apply_children(
            request,
            ROOT,
            &key.metadata_node(),
            vec![
                overload("side integer"),
                overload("width integer, height integer"),
            ],
        );
        let nodes = explorer.nodes(&connections());
        let folders = &nodes[0].children[0].children;
        let functions = &folders[2].children;
        assert_eq!(functions[0].label, "area(side integer)");
        assert_eq!(functions[1].label, "area(width integer, height integer)");
        assert_ne!(functions[0].id, functions[1].id);
        assert_eq!(functions[0].detail.as_deref(), Some("integer"));
        assert_eq!(functions[0].kind, NodeKind::Function);
    }

    #[test]
    fn forgetting_a_connection_collapses_and_clears_it() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        explorer.toggle(&root(), &connections(), &mut ids);
        explorer.forget_connection(ROOT);
        assert!(!explorer.is_expanded(&root()));
    }

    #[test]
    fn invalidating_reloads_what_is_visible_and_keeps_it_on_screen() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        opened_schema(&mut explorer, &mut ids);
        open(&mut explorer, &table("public", "users"), vec![], &mut ids);

        let commands = explorer.invalidate(ROOT, &mut ids);

        let nodes: Vec<MetadataNode> = loads(&commands).into_iter().map(|(_, node)| node).collect();
        assert_eq!(nodes.len(), 3, "{nodes:?}");
        assert!(nodes.contains(&MetadataNode::Connection));
        assert_eq!(
            labels(&explorer),
            vec![
                "Local",
                "public",
                "orders",
                "users",
                "(empty)",
                "Functions",
                "Procedures"
            ],
            "nothing flickers to a placeholder"
        );
        let tree = explorer.nodes(&connections());
        assert_eq!(tree[0].activity, NodeActivity::Refreshing);
    }

    #[test]
    fn an_answer_replaces_the_children_in_place_and_keeps_the_expansion() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        opened_schema(&mut explorer, &mut ids);
        open(&mut explorer, &table("public", "users"), vec![], &mut ids);
        let commands = explorer.invalidate(ROOT, &mut ids);
        let (request, node) = loads(&commands)
            .into_iter()
            .find(|(_, node)| matches!(node, MetadataNode::Schema { .. }))
            .expect("the schema reloads");

        let items = vec![table_item("fresh"), table_item("users")];
        assert!(explorer.apply_children(request, ROOT, &node, items));

        assert!(labels(&explorer).contains(&"fresh".to_string()));
        assert!(explorer.is_expanded(&table("public", "users")));
        assert_eq!(
            explorer.nodes(&connections())[0].activity,
            NodeActivity::Refreshing
        );
    }

    #[test]
    fn collapsed_nodes_reload_when_next_expanded_and_show_their_old_children_meanwhile() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        opened_schema(&mut explorer, &mut ids);
        explorer.toggle(&schema("public"), &connections(), &mut ids);

        let commands = explorer.invalidate(ROOT, &mut ids);
        assert_eq!(loads(&commands).len(), 1, "only the connection is visible");
        assert!(
            explorer
                .toggle(&root(), &connections(), &mut ids)
                .is_empty()
        );

        let reopen = explorer.toggle(&root(), &connections(), &mut ids);
        assert!(reopen.is_empty(), "the connection is already refreshing");
        let expand = explorer.toggle(&schema("public"), &connections(), &mut ids);
        assert_eq!(
            loads(&expand),
            vec![(loads(&expand)[0].0, schema("public").metadata_node())]
        );
        assert!(labels(&explorer).contains(&"orders".to_string()));
    }

    #[test]
    fn a_node_that_disappeared_takes_its_expansion_with_it() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        opened_schema(&mut explorer, &mut ids);
        open(&mut explorer, &table("public", "users"), vec![], &mut ids);
        let commands = explorer.invalidate(ROOT, &mut ids);
        let tables = loads(&commands)
            .into_iter()
            .find(|(_, node)| matches!(node, MetadataNode::Schema { .. }))
            .expect("the schema reloads");
        let columns = loads(&commands)
            .into_iter()
            .find(|(_, node)| matches!(node, MetadataNode::Table { .. }))
            .expect("the table reloads");

        explorer.apply_children(tables.0, ROOT, &tables.1, vec![table_item("orders")]);

        assert!(!explorer.is_expanded(&table("public", "users")));
        // @NOTE: the table's own answer, whatever it is, must not surface any more.
        let error = ErrorInfo {
            kind: ErrorKind::Internal,
            message: "no such table".to_string(),
            database: None,
        };
        assert_eq!(
            explorer.apply_failure(columns.0, &error),
            Some(LoadFailure::Superseded)
        );
    }

    #[test]
    fn a_dropped_schema_takes_everything_under_it() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        opened_schema(&mut explorer, &mut ids);
        let commands = explorer.invalidate(ROOT, &mut ids);
        let (request, node) = loads(&commands)
            .into_iter()
            .find(|(_, node)| *node == MetadataNode::Connection)
            .expect("the connection reloads");
        explorer.apply_children(request, ROOT, &node, vec![schema_item("other")]);
        assert!(!explorer.is_expanded(&schema("public")));
    }

    #[test]
    fn a_failed_reload_keeps_the_children_and_is_retried_on_the_next_expand() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        opened_schema(&mut explorer, &mut ids);
        let commands = explorer.invalidate(ROOT, &mut ids);
        let (request, _) = loads(&commands)
            .into_iter()
            .find(|(_, node)| matches!(node, MetadataNode::Schema { .. }))
            .expect("the schema reloads");
        let error = ErrorInfo {
            kind: ErrorKind::Connection,
            message: "gone".to_string(),
            database: None,
        };

        assert_eq!(
            explorer.apply_failure(request, &error),
            Some(LoadFailure::RefreshFailed)
        );

        assert!(labels(&explorer).contains(&"orders".to_string()));
        let public = &explorer.nodes(&connections())[0].children[0];
        assert_eq!(public.activity, NodeActivity::RefreshFailed);
        explorer.toggle(&schema("public"), &connections(), &mut ids);
        let retry = explorer.toggle(&schema("public"), &connections(), &mut ids);
        assert_eq!(loads(&retry).len(), 1);
    }

    #[test]
    fn a_second_invalidation_supersedes_the_reload_in_flight() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        open(
            &mut explorer,
            &root(),
            vec![schema_item("public")],
            &mut ids,
        );
        let first = only_load(&explorer.invalidate(ROOT, &mut ids));
        let second = only_load(&explorer.invalidate(ROOT, &mut ids));
        assert_ne!(first, second);
        assert!(!explorer.apply_children(first, ROOT, &MetadataNode::Connection, Vec::new()));
        assert!(explorer.apply_children(second, ROOT, &MetadataNode::Connection, Vec::new()));
    }

    #[test]
    fn invalidating_a_first_load_in_flight_asks_again() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        let first = only_load(&explorer.toggle(&root(), &connections(), &mut ids));
        let second = only_load(&explorer.invalidate(ROOT, &mut ids));
        assert!(!explorer.apply_children(first, ROOT, &MetadataNode::Connection, Vec::new()));
        assert!(explorer.apply_children(second, ROOT, &MetadataNode::Connection, Vec::new()));
    }

    fn sqlite_connections() -> ConnectionsModel {
        let mut model = ConnectionsModel::default();
        model.replace(vec![ConnectionSummary {
            id: ROOT,
            settings: ConnectionSettings {
                name: "Shop".to_string(),
                endpoint: Endpoint::File(dbased_commands::FileEndpoint {
                    path: "/data/shop.sqlite".into(),
                    read_only: true,
                }),
            },
            password_saved: false,
            state: ConnectionState::Connected,
        }]);
        model
    }

    fn load_root(
        explorer: &mut ExplorerModel,
        connections: &ConnectionsModel,
        ids: &mut IdAllocator,
    ) -> Vec<Command> {
        let sent = explorer.toggle(&root(), connections, ids);
        let request = only_load(&sent);
        explorer.apply_children(
            request,
            ROOT,
            &MetadataNode::Connection,
            vec![schema_item("main")],
        );
        explorer.open_default_schema(ROOT, &MetadataNode::Connection, connections, ids)
    }

    #[test]
    fn a_sqlite_connection_opens_main_once() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        let connections = sqlite_connections();
        let commands = load_root(&mut explorer, &connections, &mut ids);
        assert!(matches!(
            commands.as_slice(),
            [Command::LoadChildren {
                node: MetadataNode::Schema { .. },
                ..
            }]
        ));
        let main = schema("main");
        assert!(explorer.is_expanded(&main));

        explorer.toggle(&main, &connections, &mut ids);
        let again =
            explorer.open_default_schema(ROOT, &MetadataNode::Connection, &connections, &mut ids);
        assert!(again.is_empty(), "a collapsed schema stays collapsed");
        assert!(!explorer.is_expanded(&main));
    }

    #[test]
    fn a_server_schema_called_main_stays_closed() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        assert!(load_root(&mut explorer, &connections(), &mut ids).is_empty());
    }

    #[test]
    fn a_sqlite_connection_shows_its_file_name_and_read_only_flag() {
        let explorer = ExplorerModel::default();
        let nodes = explorer.nodes(&sqlite_connections());
        assert_eq!(nodes[0].detail.as_deref(), Some("shop.sqlite"));
        assert!(matches!(
            nodes[0].kind,
            NodeKind::Connection {
                read_only: true,
                ..
            }
        ));
    }

    #[test]
    fn only_connections_that_are_not_required_to_encrypt_get_the_unencrypted_flag() {
        let explorer = ExplorerModel::default();
        let flag = |nodes: &[ExplorerNode]| {
            matches!(
                nodes[0].kind,
                NodeKind::Connection {
                    unencrypted: true,
                    ..
                }
            )
        };
        // @NOTE: the fixture connection uses `prefer`.
        assert!(flag(&explorer.nodes(&connections())));
        let mut required = connections();
        let mut summaries = required.items().to_vec();
        if let Endpoint::Server(server) = &mut summaries[0].settings.endpoint {
            server.tls = TlsMode::Require;
        }
        required.replace(summaries);
        assert!(!flag(&explorer.nodes(&required)));
        assert!(!flag(&explorer.nodes(&sqlite_connections())));
    }
}
