use std::collections::BTreeSet;

use super::objects;
use crate::{
    ConnectionId, ConnectionSettings, ConnectionState, ConnectionSummary, DatabaseKind, Endpoint,
    FileEndpoint, MetadataItem, MetadataItemKind, MetadataNode, ServerEndpoint, ServerKind,
    TlsMode,
};

pub fn initial_connections() -> Vec<ConnectionSummary> {
    vec![
        connection(1, "Local Postgres", ServerKind::Postgres, 5432),
        connection(2, "Local MySQL", ServerKind::MySql, 3306),
        file_connection(3, "Local SQLite", "//dbased-fake/data/local.sqlite"),
    ]
}

/// The file is never opened.
fn file_connection(id: u64, name: &str, path: &str) -> ConnectionSummary {
    ConnectionSummary {
        id: ConnectionId(id),
        settings: ConnectionSettings::new(name, Endpoint::File(FileEndpoint { path: path.into() })),
        password_saved: false,
        ssh_secret_saved: false,
        state: ConnectionState::Disconnected,
        folder: None,
    }
}

pub(super) fn connection(id: u64, name: &str, kind: ServerKind, port: u16) -> ConnectionSummary {
    ConnectionSummary {
        id: ConnectionId(id),
        settings: ConnectionSettings::new(
            name,
            Endpoint::Server(ServerEndpoint {
                kind,
                host: "127.0.0.1".to_string(),
                port,
                user: "dbased".to_string(),
                database: "dbased".to_string(),
                tls: TlsMode::Prefer,
                ca_file: None,
                ssh: None,
            }),
        ),
        password_saved: true,
        ssh_secret_saved: false,
        state: ConnectionState::Disconnected,
        folder: None,
    }
}

fn item(kind: MetadataItemKind, name: &str) -> MetadataItem {
    MetadataItem {
        kind,
        name: name.to_string(),
    }
}

pub(super) fn column(name: &str, type_name: &str, nullable: bool) -> MetadataItem {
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
    match node {
        MetadataNode::Triggers { .. }
        | MetadataNode::Sequences { .. }
        | MetadataNode::Events { .. }
        | MetadataNode::Roles => return objects::children(kind, node),
        _ => {}
    }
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

/// Tables a fake script created or dropped, on top of the fixed catalog. It lives with the
/// connection, not the session, like a real database does.
#[derive(Debug, Default)]
pub struct Overlay {
    created: BTreeSet<(String, String)>,
    dropped: BTreeSet<(String, String)>,
}

impl Overlay {
    /// Understands `create table <name>` and `drop table <name>`; anything else is ignored.
    pub fn apply(&mut self, kind: DatabaseKind, statement: &str) {
        let words: Vec<&str> = statement.split_whitespace().collect();
        let [verb, noun, rest @ ..] = words.as_slice() else {
            return;
        };
        if !noun.eq_ignore_ascii_case("table") {
            return;
        }
        let name = rest.iter().find(|word| {
            !["if", "not", "exists"]
                .iter()
                .any(|skipped| word.eq_ignore_ascii_case(skipped))
        });
        let Some(table) = name.and_then(|name| table_of(kind, name)) else {
            return;
        };
        if verb.eq_ignore_ascii_case("create") {
            self.dropped.remove(&table);
            self.created.insert(table);
        } else if verb.eq_ignore_ascii_case("drop") {
            self.created.remove(&table);
            self.dropped.insert(table);
        }
    }

    /// Adds the created tables to the catalog's children of `node` and removes the dropped ones.
    pub fn apply_to(&self, node: &MetadataNode, items: &mut Vec<MetadataItem>) {
        match node {
            MetadataNode::Schema { schema } => {
                items.retain(|item| {
                    let is_table =
                        matches!(item.kind, MetadataItemKind::Table | MetadataItemKind::View);
                    !(is_table && self.is_dropped(schema, &item.name))
                });
                for name in self.tables_of(schema) {
                    if !items.iter().any(|item| item.name == name) {
                        items.push(item(MetadataItemKind::Table, name));
                    }
                }
            }
            MetadataNode::Table { schema, name } if self.tables_of(schema).any(|n| n == name) => {
                *items = vec![column("id", "integer", false)];
            }
            MetadataNode::Table { schema, name } if self.is_dropped(schema, name) => items.clear(),
            _ => {}
        }
    }

    pub(super) fn is_created(&self, schema: &str, name: &str) -> bool {
        self.tables_of(schema).any(|known| known == name)
    }

    fn tables_of(&self, schema: &str) -> impl Iterator<Item = &str> {
        self.created
            .iter()
            .filter(move |(known, _)| known == schema)
            .map(|(_, name)| name.as_str())
    }

    fn is_dropped(&self, schema: &str, name: &str) -> bool {
        self.dropped
            .contains(&(schema.to_string(), name.to_string()))
    }
}

/// `schema.name` or just `name`, without quotes or a column list.
fn table_of(kind: DatabaseKind, word: &str) -> Option<(String, String)> {
    let word = word.split('(').next().unwrap_or("");
    let cleaned = word.trim_matches(|c| matches!(c, '"' | '`' | ';'));
    let (schema, name) = match cleaned.split_once('.') {
        Some((schema, name)) => (schema, name),
        None => (default_schema(kind), cleaned),
    };
    let strip = |text: &str| text.trim_matches(|c| matches!(c, '"' | '`')).to_string();
    let name = strip(name);
    (!name.is_empty()).then(|| (strip(schema), name))
}

pub(super) fn default_schema(kind: DatabaseKind) -> &'static str {
    match kind {
        DatabaseKind::Sqlite => "main",
        DatabaseKind::Postgres | DatabaseKind::MySql => "public",
    }
}
