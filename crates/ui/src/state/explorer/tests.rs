use dbased_commands::{
    ConnectionSettings, ConnectionSummary, ErrorKind, ServerEndpoint, ServerKind, TlsMode,
};

use super::*;

mod groups;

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
                ca_file: None,
                ssh: None,
            }),
            environment: None,
            confirm_writes: false,
            transaction_mode: Default::default(),
            read_only: false,
        },
        password_saved: true,
        ssh_secret_saved: false,
        state,
        folder: None,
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
    assert!(explorer.apply_children(request, ROOT, &key.metadata_node(), items, Vec::new()));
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
    assert!(explorer.apply_children(
        request,
        ROOT,
        &MetadataNode::Connection,
        Vec::new(),
        Vec::new()
    ));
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
    assert_eq!(nodes[0].children.len(), 2);
    assert_eq!(nodes[0].children[0].label, "public");
    assert_eq!(nodes[0].children[1].label, "Roles");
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
        identity: None,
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
    let applied = explorer.apply_children(
        RequestId(99),
        ROOT,
        &MetadataNode::Connection,
        Vec::new(),
        Vec::new(),
    );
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
    assert_eq!(
        names,
        vec![
            "orders",
            "users",
            "Functions",
            "Procedures",
            "Triggers",
            "Sequences"
        ]
    );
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
        Vec::new(),
    );
    let nodes = explorer.nodes(&connections());
    let folders = &nodes[0].children[0].children;
    let functions = &folders[2].children;
    assert_eq!(functions[0].label, "area(side integer)");
    assert_eq!(functions[1].label, "area(width integer, height integer)");
    assert_ne!(functions[0].id, functions[1].id);
    assert_eq!(functions[0].detail.as_deref(), Some("integer"));
    assert!(matches!(functions[0].kind, NodeKind::Function(_)));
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
            "Procedures",
            "Triggers",
            "Sequences",
            "Roles"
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
    assert!(explorer.apply_children(request, ROOT, &node, items, Vec::new()));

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

    explorer.apply_children(
        tables.0,
        ROOT,
        &tables.1,
        vec![table_item("orders")],
        Vec::new(),
    );

    assert!(!explorer.is_expanded(&table("public", "users")));
    // @NOTE: the table's own answer, whatever it is, must not surface any more.
    let error = ErrorInfo {
        kind: ErrorKind::Internal,
        message: "no such table".to_string(),
        database: None,
        identity: None,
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
    explorer.apply_children(request, ROOT, &node, vec![schema_item("other")], Vec::new());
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
        identity: None,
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
    assert!(!explorer.apply_children(
        first,
        ROOT,
        &MetadataNode::Connection,
        Vec::new(),
        Vec::new()
    ));
    assert!(explorer.apply_children(
        second,
        ROOT,
        &MetadataNode::Connection,
        Vec::new(),
        Vec::new()
    ));
}

#[test]
fn invalidating_a_first_load_in_flight_asks_again() {
    let mut explorer = ExplorerModel::default();
    let mut ids = IdAllocator::default();
    let first = only_load(&explorer.toggle(&root(), &connections(), &mut ids));
    let second = only_load(&explorer.invalidate(ROOT, &mut ids));
    assert!(!explorer.apply_children(
        first,
        ROOT,
        &MetadataNode::Connection,
        Vec::new(),
        Vec::new()
    ));
    assert!(explorer.apply_children(
        second,
        ROOT,
        &MetadataNode::Connection,
        Vec::new(),
        Vec::new()
    ));
}

fn sqlite_connections() -> ConnectionsModel {
    let mut model = ConnectionsModel::default();
    model.replace(vec![ConnectionSummary {
        id: ROOT,
        settings: ConnectionSettings {
            name: "Shop".to_string(),
            endpoint: Endpoint::File(dbased_commands::FileEndpoint {
                path: "/data/shop.sqlite".into(),
            }),
            environment: None,
            confirm_writes: false,
            transaction_mode: Default::default(),
            read_only: true,
        },
        password_saved: false,
        ssh_secret_saved: false,
        state: ConnectionState::Connected,
        folder: None,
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
        Vec::new(),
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

#[test]
fn every_row_with_an_icon_describes_it() {
    let describe = |kind: NodeKind, label: &str, detail: Option<&str>| {
        let node = ExplorerNode {
            id: String::new(),
            key: None,
            label: label.to_string(),
            detail: detail.map(str::to_string),
            through: None,
            kind,
            expanded: false,
            activity: NodeActivity::Idle,
            children: Vec::new(),
        };
        node.description()
    };
    let connection = NodeKind::Connection {
        database: DatabaseKind::Postgres,
        state: ConnectionState::Disconnected,
        read_only: false,
        unencrypted: false,
    };
    assert_eq!(
        describe(connection, "Local", None).as_deref(),
        Some("Connection · PostgreSQL · Not connected")
    );
    assert_eq!(
        describe(NodeKind::View, "active_users", None).as_deref(),
        Some("View")
    );
    assert_eq!(
        describe(NodeKind::Group, "Functions", None).as_deref(),
        Some("Folder of functions")
    );
    let column = NodeKind::Column { nullable: false };
    assert_eq!(
        describe(column, "id", Some("bigint")).as_deref(),
        Some("Column · bigint · not null")
    );
    assert_eq!(describe(NodeKind::Placeholder, "(empty)", None), None);
}

#[test]
fn a_connection_through_ssh_says_so_in_its_tooltip() {
    let explorer = ExplorerModel::default();
    let mut tunnelled = connections();
    let mut summaries = tunnelled.items().to_vec();
    if let Endpoint::Server(server) = &mut summaries[0].settings.endpoint {
        server.ssh = Some(dbased_commands::SshTunnel {
            host: "bastion.example.com".to_string(),
            port: None,
            user: None,
            login: dbased_commands::SshLogin::MyKeys,
        });
    }
    tunnelled.replace(summaries);

    let hint = explorer.nodes(&tunnelled)[0].description();

    let hint = hint.expect("a tooltip");
    assert!(hint.ends_with("through bastion.example.com"), "{hint}");
}
