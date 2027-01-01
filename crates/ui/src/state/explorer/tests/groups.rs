//! The groups of objects under a schema and a connection (docs/PROJECT.md 33.2).

use dbased_commands::{FileEndpoint, ListLimit, TableName};

use super::*;

fn connections_of(kind: DatabaseKind) -> ConnectionsModel {
    let mut model = connections();
    let mut summary = model.get(ROOT).expect("the connection").clone();
    match (&mut summary.settings.endpoint, kind) {
        (Endpoint::Server(server), DatabaseKind::MySql) => server.kind = ServerKind::MySql,
        (_, DatabaseKind::Sqlite) => {
            summary.settings.endpoint = Endpoint::File(FileEndpoint {
                path: "notes.db".into(),
            });
        }
        _ => {}
    }
    model.replace(vec![summary]);
    model
}

/// The labels under the connection, with `public` open.
fn drawn(kind: DatabaseKind) -> Vec<String> {
    let mut explorer = ExplorerModel::default();
    let mut ids = IdAllocator::default();
    opened_schema(&mut explorer, &mut ids);
    let nodes = explorer.nodes(&connections_of(kind));
    let under_connection = &nodes[0].children;
    let under_schema = &under_connection[0].children;
    under_schema
        .iter()
        .chain(&under_connection[1..])
        .map(|node| node.label.clone())
        .collect()
}

fn triggers() -> NodeKey {
    NodeKey::Triggers {
        connection: ROOT,
        schema: "public".to_string(),
    }
}

fn trigger(name: &str, table: &str) -> MetadataItem {
    MetadataItem {
        kind: MetadataItemKind::Trigger {
            table: table.to_string(),
        },
        name: name.to_string(),
    }
}

fn group_rows(explorer: &ExplorerModel, label: &str) -> Vec<ExplorerNode> {
    let nodes = explorer.nodes(&connections());
    let schema = &nodes[0].children[0];
    let group = schema.children.iter().find(|node| node.label == label);
    group.expect("the group").children.clone()
}

fn open_with_limits(
    explorer: &mut ExplorerModel,
    items: Vec<MetadataItem>,
    limits: Vec<ListLimit>,
    ids: &mut IdAllocator,
) {
    let key = triggers();
    let request = only_load(&explorer.toggle(&key, &connections(), ids));
    assert!(explorer.apply_children(request, ROOT, &key.metadata_node(), items, limits));
}

#[test]
fn a_database_draws_only_the_groups_it_can_have() {
    assert_eq!(
        drawn(DatabaseKind::Postgres),
        [
            "orders",
            "users",
            "Functions",
            "Procedures",
            "Triggers",
            "Sequences",
            "Roles"
        ]
    );
    assert_eq!(
        drawn(DatabaseKind::MySql),
        [
            "orders",
            "users",
            "Functions",
            "Procedures",
            "Triggers",
            "Events",
            "Users and roles"
        ]
    );
    assert_eq!(drawn(DatabaseKind::Sqlite), ["orders", "users", "Triggers"]);
}

#[test]
fn a_trigger_reads_its_name_and_table_and_opens_a_ddl_tab() {
    let mut explorer = ExplorerModel::default();
    let mut ids = IdAllocator::default();
    opened_schema(&mut explorer, &mut ids);
    let items = vec![trigger("touch", "orders"), trigger("touch", "users")];
    open_with_limits(&mut explorer, items, Vec::new(), &mut ids);

    let rows = group_rows(&explorer, "Triggers");
    assert_eq!(rows[0].label, "touch · orders");
    assert_ne!(rows[0].id, rows[1].id);
    let table = TableName {
        schema: "public".to_string(),
        name: "users".to_string(),
    };
    let source = SourceObject::Trigger {
        table,
        name: "touch".to_string(),
    };
    assert_eq!(rows[1].source(), Some(source));
}

#[test]
fn what_a_list_cannot_tell_is_said_under_it_and_never_as_empty() {
    let mut explorer = ExplorerModel::default();
    let mut ids = IdAllocator::default();
    opened_schema(&mut explorer, &mut ids);
    let limits = vec![ListLimit::TriggersHidden, ListLimit::Cut { shown: 10_000 }];
    open_with_limits(&mut explorer, Vec::new(), limits, &mut ids);

    let rows = group_rows(&explorer, "Triggers");
    let labels: Vec<&str> = rows.iter().map(|row| row.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Triggers are hidden from this user",
            "Only the first 10,000 are shown"
        ]
    );
    assert_ne!(rows[0].id, rows[1].id);
    assert!(rows.iter().all(|row| row.kind == NodeKind::Limit));
}

#[test]
fn a_group_with_nothing_to_say_is_empty() {
    let mut explorer = ExplorerModel::default();
    let mut ids = IdAllocator::default();
    opened_schema(&mut explorer, &mut ids);
    open_with_limits(&mut explorer, Vec::new(), Vec::new(), &mut ids);
    assert_eq!(group_rows(&explorer, "Triggers")[0].label, "(empty)");
}

#[test]
fn a_refresh_drops_a_closed_group_and_reads_an_open_one_again() {
    let mut explorer = ExplorerModel::default();
    let mut ids = IdAllocator::default();
    opened_schema(&mut explorer, &mut ids);
    open_with_limits(
        &mut explorer,
        vec![trigger("touch", "users")],
        Vec::new(),
        &mut ids,
    );

    let reloaded = loads(&explorer.invalidate(ROOT, &mut ids));
    assert!(
        reloaded
            .iter()
            .any(|(_, node)| *node == triggers().metadata_node())
    );
    assert_eq!(group_rows(&explorer, "Triggers")[0].label, "touch · users");
    let request = reloaded
        .iter()
        .find(|(_, node)| *node == triggers().metadata_node())
        .map(|(request, _)| *request)
        .expect("the reload");
    assert!(explorer.apply_children(
        request,
        ROOT,
        &triggers().metadata_node(),
        vec![trigger("touch", "users")],
        Vec::new()
    ));

    explorer.toggle(&triggers(), &connections(), &mut ids);
    let reloaded = loads(&explorer.invalidate(ROOT, &mut ids));
    assert!(
        !reloaded
            .iter()
            .any(|(_, node)| *node == triggers().metadata_node())
    );
    assert_eq!(group_rows(&explorer, "Triggers")[0].label, "Loading...");
}
