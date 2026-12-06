use crate::{
    ConnectionId, ConnectionSettings, ConnectionState, ConnectionSummary, DatabaseKind, Endpoint,
    FileEndpoint, MetadataItem, MetadataItemKind, MetadataNode, ServerEndpoint, ServerKind,
    TlsMode,
};

pub fn initial_connections() -> Vec<ConnectionSummary> {
    vec![
        connection(1, "Local Postgres", ServerKind::Postgres, 5432),
        connection(2, "Local MySQL", ServerKind::MySql, 3306),
        file_connection(3, "Local SQLite", "/dbased-fake/local.sqlite"),
    ]
}

/// The file is never opened.
fn file_connection(id: u64, name: &str, path: &str) -> ConnectionSummary {
    ConnectionSummary {
        id: ConnectionId(id),
        settings: ConnectionSettings {
            name: name.to_string(),
            endpoint: Endpoint::File(FileEndpoint {
                path: path.into(),
                read_only: false,
            }),
        },
        password_saved: false,
        state: ConnectionState::Disconnected,
    }
}

fn connection(id: u64, name: &str, kind: ServerKind, port: u16) -> ConnectionSummary {
    ConnectionSummary {
        id: ConnectionId(id),
        settings: ConnectionSettings {
            name: name.to_string(),
            endpoint: Endpoint::Server(ServerEndpoint {
                kind,
                host: "127.0.0.1".to_string(),
                port,
                user: "dbased".to_string(),
                database: "dbased".to_string(),
                tls: TlsMode::Prefer,
            }),
        },
        password_saved: true,
        state: ConnectionState::Disconnected,
    }
}

fn item(kind: MetadataItemKind, name: &str) -> MetadataItem {
    MetadataItem {
        kind,
        name: name.to_string(),
    }
}

fn column(name: &str, type_name: &str, nullable: bool) -> MetadataItem {
    item(
        MetadataItemKind::Column {
            type_name: type_name.to_string(),
            nullable,
        },
        name,
    )
}

fn function(name: &str, arguments: &str, return_type: &str) -> MetadataItem {
    item(
        MetadataItemKind::Function {
            arguments: arguments.to_string(),
            return_type: return_type.to_string(),
        },
        name,
    )
}

fn procedure(name: &str, arguments: &str) -> MetadataItem {
    item(
        MetadataItemKind::Procedure {
            arguments: arguments.to_string(),
        },
        name,
    )
}

/// A small fixed catalog: one for the fake servers, one for the fake SQLite file.
pub fn children(kind: DatabaseKind, node: &MetadataNode) -> Vec<MetadataItem> {
    match kind {
        DatabaseKind::Postgres | DatabaseKind::MySql => server_children(node),
        DatabaseKind::Sqlite => sqlite_children(node),
    }
}

/// SQLite has the `main` schema and no stored routines.
fn sqlite_children(node: &MetadataNode) -> Vec<MetadataItem> {
    match node {
        MetadataNode::Connection => vec![item(MetadataItemKind::Schema, "main")],
        MetadataNode::Schema { schema } if schema == "main" => vec![
            item(MetadataItemKind::Table, "notes"),
            item(MetadataItemKind::View, "recent_notes"),
        ],
        MetadataNode::Table { schema, name } if schema == "main" && name == "notes" => {
            vec![column("id", "INTEGER", false), column("body", "TEXT", true)]
        }
        _ => Vec::new(),
    }
}

fn server_children(node: &MetadataNode) -> Vec<MetadataItem> {
    match node {
        MetadataNode::Connection => vec![
            item(MetadataItemKind::Schema, "public"),
            item(MetadataItemKind::Schema, "sales"),
        ],
        MetadataNode::Schema { schema } if schema == "public" => vec![
            item(MetadataItemKind::Table, "orders"),
            item(MetadataItemKind::Table, "users"),
            item(MetadataItemKind::View, "active_users"),
        ],
        MetadataNode::Schema { schema } if schema == "sales" => {
            vec![item(MetadataItemKind::Table, "invoices")]
        }
        MetadataNode::Table { schema, name } if schema == "public" && name == "users" => vec![
            column("id", "bigint", false),
            column("email", "text", false),
            column("nickname", "text", true),
        ],
        MetadataNode::Table { schema, name } if schema == "public" && name == "orders" => vec![
            column("id", "bigint", false),
            column("user_id", "bigint", false),
            column("total", "numeric", false),
        ],
        MetadataNode::Table { schema, name } if schema == "sales" && name == "invoices" => vec![
            column("id", "bigint", false),
            column("paid_at", "timestamp", true),
        ],
        MetadataNode::Functions { schema } if schema == "public" => vec![
            function("order_total", "order_id bigint", "numeric"),
            function("order_total", "order_id bigint, currency text", "numeric"),
        ],
        MetadataNode::Procedures { schema } if schema == "public" => {
            vec![procedure("archive_orders", "before date")]
        }
        _ => Vec::new(),
    }
}
