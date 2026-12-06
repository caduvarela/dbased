use std::collections::{HashMap, HashSet};

use dbased_commands::{
    Command, ConnectionId, ConnectionState, DatabaseKind, Endpoint, ErrorInfo, MetadataItem,
    MetadataItemKind, MetadataNode, PasswordSource, RequestId,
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
    pub children: Vec<ExplorerNode>,
}

#[derive(Debug, Clone)]
enum LoadState {
    Loading(RequestId),
    Loaded(Vec<MetadataItem>),
    Failed(String),
}

/// Expansion and lazy-loaded children of the explorer tree (docs/PROJECT.md 4.1).
#[derive(Debug, Default)]
pub struct ExplorerModel {
    expanded: HashSet<NodeKey>,
    loads: HashMap<NodeKey, LoadState>,
    // @NOTE: expanded on its own only once, so a schema the user collapsed stays collapsed.
    default_schema_opened: HashSet<ConnectionId>,
}

impl ExplorerModel {
    pub fn is_expanded(&self, key: &NodeKey) -> bool {
        self.expanded.contains(key)
    }

    /// Expands or collapses a node; expanding an unloaded node asks the Core for its children.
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
        let needs_load = !matches!(
            self.loads.get(key),
            Some(LoadState::Loading(_) | LoadState::Loaded(_))
        );
        if !needs_load {
            return Vec::new();
        }
        let mut commands = Vec::new();
        if let NodeKey::Connection(id) = key
            && let Some(connection) = connections.get(*id)
            && connection.state == ConnectionState::Disconnected
        {
            let password = if connection.password_saved {
                PasswordSource::Saved
            } else {
                PasswordSource::None
            };
            commands.push(Command::Connect {
                request: ids.request(),
                id: *id,
                password,
            });
        }
        let request = ids.request();
        self.loads.insert(key.clone(), LoadState::Loading(request));
        commands.push(Command::LoadChildren {
            request,
            connection: key.connection(),
            node: key.metadata_node(),
        });
        commands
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
            Some(LoadState::Loaded(items)) if items.iter().any(|item| {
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

    /// Reloads what is on screen under `connection` and drops the rest, which loads again
    /// when it is next expanded (docs/PROJECT.md 4.2).
    pub fn refresh(&mut self, connection: ConnectionId, ids: &mut IdAllocator) -> Vec<Command> {
        self.loads.retain(|key, _| key.connection() != connection);
        let mut expanded: Vec<NodeKey> = self
            .expanded
            .iter()
            .filter(|key| key.connection() == connection)
            .cloned()
            .collect();
        expanded.sort_by_key(NodeKey::tree_id);
        expanded
            .into_iter()
            .map(|key| {
                let request = ids.request();
                let node = key.metadata_node();
                self.loads.insert(key, LoadState::Loading(request));
                Command::LoadChildren {
                    request,
                    connection,
                    node,
                }
            })
            .collect()
    }

    /// Returns true when the event answered a pending load.
    pub fn apply_children(
        &mut self,
        request: RequestId,
        connection: ConnectionId,
        node: &MetadataNode,
        items: Vec<MetadataItem>,
    ) -> bool {
        let key = NodeKey::from_node(connection, node);
        if !matches!(self.loads.get(&key), Some(LoadState::Loading(pending)) if *pending == request)
        {
            return false;
        }
        self.loads.insert(key, LoadState::Loaded(items));
        true
    }

    /// Returns true when the failed request was a pending load.
    pub fn apply_failure(&mut self, request: RequestId, error: &ErrorInfo) -> bool {
        let failed = self.loads.iter().find_map(|(key, load)| match load {
            LoadState::Loading(pending) if *pending == request => Some(key.clone()),
            _ => None,
        });
        let Some(key) = failed else {
            return false;
        };
        self.loads
            .insert(key, LoadState::Failed(error.message.clone()));
        true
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
        ExplorerNode {
            id: key.tree_id(),
            key: Some(key),
            label,
            detail: None,
            kind,
            expanded,
            children,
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
                children: Vec::new(),
            }]
        };
        match self.loads.get(key) {
            None | Some(LoadState::Loading(_)) => placeholder("Loading..."),
            Some(LoadState::Failed(message)) => placeholder(&format!("Failed: {message}")),
            Some(LoadState::Loaded(items)) => {
                let mut children: Vec<ExplorerNode> = items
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
        children: Vec::new(),
    }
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
mod tests {
    use dbased_commands::{
        ConnectionSettings, ConnectionSummary, ErrorKind, ServerEndpoint, ServerKind, TlsMode,
    };

    use super::*;

    fn connections() -> ConnectionsModel {
        let mut model = ConnectionsModel::default();
        model.replace(vec![ConnectionSummary {
            id: ConnectionId(1),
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
            state: ConnectionState::Disconnected,
        }]);
        model
    }

    fn schema_item(name: &str) -> MetadataItem {
        MetadataItem {
            kind: MetadataItemKind::Schema,
            name: name.to_string(),
        }
    }

    #[test]
    fn expanding_a_disconnected_connection_connects_then_loads() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        let commands = explorer.toggle(
            &NodeKey::Connection(ConnectionId(1)),
            &connections(),
            &mut ids,
        );
        assert!(matches!(
            commands.as_slice(),
            [
                Command::Connect {
                    password: PasswordSource::Saved,
                    ..
                },
                Command::LoadChildren {
                    node: MetadataNode::Connection,
                    ..
                }
            ]
        ));
    }

    #[test]
    fn the_tree_shows_a_placeholder_until_children_arrive() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        let connections = connections();
        let key = NodeKey::Connection(ConnectionId(1));
        explorer.toggle(&key, &connections, &mut ids);
        let nodes = explorer.nodes(&connections);
        assert!(nodes[0].expanded);
        assert_eq!(nodes[0].children[0].label, "Loading...");
        assert_eq!(nodes[0].children[0].kind, NodeKind::Placeholder);
    }

    #[test]
    fn loaded_children_replace_the_placeholder() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        let connections = connections();
        let key = NodeKey::Connection(ConnectionId(1));
        explorer.toggle(&key, &connections, &mut ids);
        let applied = explorer.apply_children(
            RequestId(2),
            ConnectionId(1),
            &MetadataNode::Connection,
            vec![schema_item("public")],
        );
        assert!(applied);
        let nodes = explorer.nodes(&connections);
        assert_eq!(nodes[0].children.len(), 1);
        assert_eq!(nodes[0].children[0].label, "public");
        assert!(nodes[0].children[0].key.is_some());
    }

    #[test]
    fn collapsing_and_expanding_again_does_not_reload() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        let connections = connections();
        let key = NodeKey::Connection(ConnectionId(1));
        explorer.toggle(&key, &connections, &mut ids);
        explorer.apply_children(
            RequestId(2),
            ConnectionId(1),
            &MetadataNode::Connection,
            Vec::new(),
        );
        assert!(explorer.toggle(&key, &connections, &mut ids).is_empty());
        assert!(!explorer.is_expanded(&key));
        assert!(explorer.toggle(&key, &connections, &mut ids).is_empty());
        assert!(explorer.is_expanded(&key));
    }

    #[test]
    fn a_failed_load_shows_the_message_and_can_be_retried() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        let connections = connections();
        let key = NodeKey::Connection(ConnectionId(1));
        explorer.toggle(&key, &connections, &mut ids);
        let error = ErrorInfo {
            kind: ErrorKind::Connection,
            message: "refused".to_string(),
            database: None,
        };
        assert!(explorer.apply_failure(RequestId(2), &error));
        assert_eq!(
            explorer.nodes(&connections)[0].children[0].label,
            "Failed: refused"
        );
        explorer.toggle(&key, &connections, &mut ids);
        let retry = explorer.toggle(&key, &connections, &mut ids);
        assert!(
            retry
                .iter()
                .any(|command| matches!(command, Command::LoadChildren { .. }))
        );
    }

    #[test]
    fn a_stale_answer_is_ignored() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        let key = NodeKey::Connection(ConnectionId(1));
        explorer.toggle(&key, &connections(), &mut ids);
        let applied = explorer.apply_children(
            RequestId(99),
            ConnectionId(1),
            &MetadataNode::Connection,
            Vec::new(),
        );
        assert!(!applied);
    }

    fn loaded_schema(explorer: &mut ExplorerModel, ids: &mut IdAllocator) -> NodeKey {
        let connections = connections();
        let root = NodeKey::Connection(ConnectionId(1));
        explorer.toggle(&root, &connections, ids);
        explorer.apply_children(
            RequestId(2),
            ConnectionId(1),
            &MetadataNode::Connection,
            vec![schema_item("public")],
        );
        let schema = NodeKey::Schema {
            connection: ConnectionId(1),
            schema: "public".to_string(),
        };
        explorer.toggle(&schema, &connections, ids);
        explorer.apply_children(
            RequestId(3),
            ConnectionId(1),
            &schema.metadata_node(),
            Vec::new(),
        );
        schema
    }

    #[test]
    fn a_loaded_schema_offers_routine_folders_without_loading_them() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        loaded_schema(&mut explorer, &mut ids);
        let nodes = explorer.nodes(&connections());
        let folders = &nodes[0].children[0].children;
        let labels: Vec<&str> = folders.iter().map(|node| node.label.as_str()).collect();
        assert_eq!(labels, vec!["Functions", "Procedures"]);
        assert!(folders.iter().all(|node| !node.expanded));
    }

    #[test]
    fn expanding_the_functions_folder_loads_overloads_as_distinct_rows() {
        let mut explorer = ExplorerModel::default();
        let mut ids = IdAllocator::default();
        loaded_schema(&mut explorer, &mut ids);
        let key = NodeKey::Functions {
            connection: ConnectionId(1),
            schema: "public".to_string(),
        };
        let commands = explorer.toggle(&key, &connections(), &mut ids);
        assert!(matches!(
            commands.as_slice(),
            [Command::LoadChildren {
                node: MetadataNode::Functions { .. },
                ..
            }]
        ));
        let overload = |arguments: &str| MetadataItem {
            kind: MetadataItemKind::Function {
                arguments: arguments.to_string(),
                return_type: "integer".to_string(),
            },
            name: "area".to_string(),
        };
        explorer.apply_children(
            RequestId(4),
            ConnectionId(1),
            &key.metadata_node(),
            vec![
                overload("side integer"),
                overload("width integer, height integer"),
            ],
        );
        let nodes = explorer.nodes(&connections());
        let functions = &nodes[0].children[0].children[0].children;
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
        let key = NodeKey::Connection(ConnectionId(1));
        explorer.toggle(&key, &connections(), &mut ids);
        explorer.forget_connection(ConnectionId(1));
        assert!(!explorer.is_expanded(&key));
    }

    fn sqlite_connections() -> ConnectionsModel {
        let mut model = ConnectionsModel::default();
        model.replace(vec![ConnectionSummary {
            id: ConnectionId(1),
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
        let root = NodeKey::Connection(ConnectionId(1));
        let sent = explorer.toggle(&root, connections, ids);
        let Some(Command::LoadChildren { request, .. }) = sent.last() else {
            panic!("expected a load: {sent:?}");
        };
        explorer.apply_children(
            *request,
            ConnectionId(1),
            &MetadataNode::Connection,
            vec![schema_item("main")],
        );
        explorer.open_default_schema(ConnectionId(1), &MetadataNode::Connection, connections, ids)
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
        let main = NodeKey::Schema {
            connection: ConnectionId(1),
            schema: "main".to_string(),
        };
        assert!(explorer.is_expanded(&main));

        explorer.toggle(&main, &connections, &mut ids);
        let again = explorer.open_default_schema(
            ConnectionId(1),
            &MetadataNode::Connection,
            &connections,
            &mut ids,
        );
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
}
