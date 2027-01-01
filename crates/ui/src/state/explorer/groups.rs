//! The folders of objects under a schema and under a connection (docs/PROJECT.md 33.2): which
//! ones a database has, what their rows are, and what their list could not tell.

use dbased_commands::{DatabaseKind, ListLimit, MetadataItem, MetadataItemKind, TableName};

use super::{
    ExplorerModel, ExplorerNode, NodeActivity, NodeKey, NodeKind, SourceObject, placeholder_node,
};
use crate::state::format_count;

#[derive(Debug, Clone, Copy)]
enum Group {
    Functions,
    Procedures,
    Triggers,
    Sequences,
    Events,
    Roles,
}

/// Under a schema, in the order they are drawn.
const SCHEMA_GROUPS: [Group; 5] = [
    Group::Functions,
    Group::Procedures,
    Group::Triggers,
    Group::Sequences,
    Group::Events,
];

impl Group {
    fn exists_in(self, database: DatabaseKind) -> bool {
        match self {
            Group::Functions | Group::Procedures | Group::Roles => database != DatabaseKind::Sqlite,
            Group::Triggers => true,
            Group::Sequences => database == DatabaseKind::Postgres,
            Group::Events => database == DatabaseKind::MySql,
        }
    }

    fn label(self, database: DatabaseKind) -> &'static str {
        crate::i18n::text(match self {
            Group::Functions => "explorer.functions",
            Group::Procedures => "explorer.procedures",
            Group::Triggers => "explorer.triggers",
            Group::Sequences => "explorer.sequences",
            Group::Events => "explorer.events",
            Group::Roles if database == DatabaseKind::MySql => "explorer.users_and_roles",
            Group::Roles => "explorer.roles",
        })
    }

    /// `None` where the parent has no such folder.
    fn key_under(self, parent: &NodeKey) -> Option<NodeKey> {
        let connection = parent.connection();
        let NodeKey::Schema { schema, .. } = parent else {
            let roles = matches!((self, parent), (Group::Roles, NodeKey::Connection(_)));
            return roles.then_some(NodeKey::Roles(connection));
        };
        let schema = schema.clone();
        match self {
            Group::Functions => Some(NodeKey::Functions { connection, schema }),
            Group::Procedures => Some(NodeKey::Procedures { connection, schema }),
            Group::Triggers => Some(NodeKey::Triggers { connection, schema }),
            Group::Sequences => Some(NodeKey::Sequences { connection, schema }),
            Group::Events => Some(NodeKey::Events { connection, schema }),
            Group::Roles => None,
        }
    }
}

fn groups_under(parent: &NodeKey) -> &'static [Group] {
    match parent {
        NodeKey::Schema { .. } => &SCHEMA_GROUPS,
        NodeKey::Connection(_) => &[Group::Roles],
        _ => &[],
    }
}

/// Every folder a node may have, whatever its database: only a drawn one can be opened.
pub(super) fn keys_under(parent: &NodeKey) -> impl Iterator<Item = NodeKey> {
    groups_under(parent)
        .iter()
        .filter_map(|group| group.key_under(parent))
}

/// The groups whose lists are dropped rather than kept stale while closed.
pub(super) fn is_object_group(key: &NodeKey) -> bool {
    matches!(
        key,
        NodeKey::Triggers { .. }
            | NodeKey::Sequences { .. }
            | NodeKey::Events { .. }
            | NodeKey::Roles(_)
    )
}

impl ExplorerModel {
    /// The folders of a node; their content is only asked for when one is opened.
    pub(super) fn groups(&self, database: DatabaseKind, parent: &NodeKey) -> Vec<ExplorerNode> {
        groups_under(parent)
            .iter()
            .filter(|group| group.exists_in(database))
            .filter_map(|group| {
                let key = group.key_under(parent)?;
                let label = group.label(database).to_string();
                Some(self.expandable(database, key, label, NodeKind::Group))
            })
            .collect()
    }
}

/// The sentences under a list for what it could not tell.
pub(super) fn limit_rows(parent: &NodeKey, limits: &[ListLimit]) -> Vec<ExplorerNode> {
    limits
        .iter()
        .enumerate()
        .map(|(index, limit)| {
            let id = format!("{}/limit/{index}", parent.tree_id());
            ExplorerNode {
                id,
                kind: NodeKind::Limit,
                ..placeholder_node(&parent.tree_id(), &limit_text(*limit))
            }
        })
        .collect()
}

fn limit_text(limit: ListLimit) -> String {
    match limit {
        ListLimit::TriggersHidden => tr!("explorer.triggers_hidden"),
        ListLimit::OnlyVisibleEvents => tr!("explorer.only_visible_events"),
        ListLimit::OnlyOwnUser => tr!("explorer.only_own_user"),
        ListLimit::Cut { shown } => tr!("explorer.list_cut", shown = format_count(shown)),
    }
}

/// The row of a trigger, sequence, event or role.
pub(super) fn object_node(parent: &NodeKey, item: &MetadataItem) -> ExplorerNode {
    let schema = match parent {
        NodeKey::Triggers { schema, .. }
        | NodeKey::Sequences { schema, .. }
        | NodeKey::Events { schema, .. } => schema.clone(),
        _ => String::new(),
    };
    let name = item.name.clone();
    let mut label = name.clone();
    let mut detail = None;
    let mut can_log_in = true;
    let source = match &item.kind {
        MetadataItemKind::Trigger { table } => {
            label = format!("{name} · {table}");
            let table = TableName {
                schema,
                name: table.clone(),
            };
            SourceObject::Trigger { table, name }
        }
        MetadataItemKind::Sequence { owned_by } => {
            detail.clone_from(owned_by);
            SourceObject::Sequence { schema, name }
        }
        MetadataItemKind::Role {
            host,
            can_log_in: logs_in,
        } => {
            can_log_in = *logs_in;
            if let Some(host) = host {
                label = format!("{name}@{host}");
            }
            SourceObject::Role {
                name,
                host: host.clone(),
            }
        }
        _ => SourceObject::Event { schema, name },
    };
    ExplorerNode {
        id: format!("{}/object/{label}", parent.tree_id()),
        key: None,
        label,
        detail,
        through: None,
        kind: NodeKind::Object { source, can_log_in },
        expanded: false,
        activity: NodeActivity::Idle,
        children: Vec::new(),
    }
}

/// What the icon of an object's row stands for.
pub(super) fn object_kind(source: &SourceObject, can_log_in: bool) -> String {
    match source {
        SourceObject::Trigger { .. } => tr!("node.trigger"),
        SourceObject::Sequence { .. } => tr!("node.sequence"),
        SourceObject::Event { .. } => tr!("node.event"),
        SourceObject::Role { .. } if can_log_in => tr!("node.role_login"),
        SourceObject::Role { .. } => tr!("node.role"),
        SourceObject::Routine(routine) if routine.procedure => tr!("node.procedure"),
        SourceObject::Routine(_) => tr!("node.function"),
    }
}
