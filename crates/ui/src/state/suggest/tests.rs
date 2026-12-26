use dbased_commands::{
    ColumnInfo, ObjectKind, ObjectName, ObjectNames, RequestId, SchemaObjects, TableColumns,
    TableName,
};
use dbased_sql::Dialect;

use super::{ColumnStore, Cursor, Sources, Status, Suggestions, suggest};
use crate::state::name_index::NameIndex;

fn schema(name: &str, tables: &[&str]) -> SchemaObjects {
    SchemaObjects {
        schema: name.to_string(),
        objects: tables
            .iter()
            .map(|table| ObjectName {
                kind: ObjectKind::Table,
                name: (*table).to_string(),
            })
            .collect(),
    }
}

fn catalog() -> NameIndex {
    NameIndex::build(ObjectNames {
        schemas: vec![
            schema("public", &["users", "orders", "order_item", "Mixed Case"]),
            schema("sales", &["invoices", "users_archive"]),
        ],
        search_path: vec!["public".to_string()],
        ..ObjectNames::default()
    })
}

fn table(schema: &str, name: &str) -> TableName {
    TableName {
        schema: schema.to_string(),
        name: name.to_string(),
    }
}

fn columns_of(name: TableName, columns: &[&str]) -> TableColumns {
    TableColumns {
        table: name,
        columns: columns
            .iter()
            .map(|column| ColumnInfo {
                name: (*column).to_string(),
                type_name: "text".to_string(),
                nullable: true,
            })
            .collect(),
    }
}

/// A store holding the columns of `users` and `orders`.
fn columns() -> ColumnStore {
    let mut store = ColumnStore::default();
    let tables = [table("public", "users"), table("public", "orders")];
    store.want(&tables, 0, false, std::time::Instant::now());
    store.next_batch(|| RequestId(1)).expect("a batch");
    store.loaded(
        RequestId(1),
        vec![
            columns_of(tables[0].clone(), &["id", "email", "nickname"]),
            columns_of(tables[1].clone(), &["id", "total"]),
        ],
    );
    store
}

struct World {
    index: NameIndex,
    columns: ColumnStore,
    path: Vec<String>,
    connected: bool,
    row_limit: usize,
}

impl World {
    fn new() -> Self {
        Self {
            index: catalog(),
            columns: columns(),
            path: vec!["public".to_string()],
            connected: true,
            row_limit: 100,
        }
    }

    /// `marked` is the script with `|` at the cursor.
    fn at(&self, marked: &str, asked: bool) -> Suggestions {
        let offset = marked.find('|').expect("a cursor mark");
        let script = marked.replacen('|', "", 1);
        let sources = Sources {
            dialect: Dialect::Postgres,
            connection: "prod",
            connected: self.connected,
            index: self.connected.then_some(&self.index),
            names_loading: false,
            names_error: None,
            columns: &self.columns,
            search_path: &self.path,
            row_limit: self.row_limit,
            object_limit: 100_000,
        };
        let cursor = Cursor {
            script: &script,
            offset,
            asked,
        };
        suggest(cursor, &mut None, &sources)
    }

    fn typed(&self, marked: &str) -> Suggestions {
        self.at(marked, false)
    }
}

fn labels(found: &Suggestions) -> Vec<&str> {
    found.rows.iter().map(|row| row.label.as_str()).collect()
}

fn inserts(found: &Suggestions) -> Vec<&str> {
    found.rows.iter().map(|row| row.insert.as_str()).collect()
}

#[test]
fn a_table_is_offered_and_highlighted_after_from() {
    let found = World::new().typed("select * from us|");
    assert_eq!(labels(&found)[..2], ["users", "users_archive"]);
    assert_eq!(inserts(&found)[..2], ["users", "sales.users_archive"]);
    assert_eq!(found.highlighted, Some(0));
    assert!(found.opens);
    assert_eq!(found.word, 14..16);
}

#[test]
fn a_table_is_qualified_only_when_the_path_does_not_find_it() {
    let mut world = World::new();
    assert_eq!(
        inserts(&world.typed("select * from inv|")),
        ["sales.invoices"]
    );
    world.path = vec!["sales".to_string()];
    assert_eq!(inserts(&world.typed("select * from inv|")), ["invoices"]);
    assert_eq!(
        inserts(&world.typed("select * from sales.inv|")),
        ["invoices"]
    );
}

#[test]
fn names_that_need_quotes_get_them_and_an_opened_quote_is_kept() {
    let world = World::new();
    assert_eq!(
        inserts(&world.typed("select * from mix|")),
        ["\"Mixed Case\""]
    );
    let quoted = world.typed("select * from \"ord|\"");
    assert_eq!(inserts(&quoted)[0], "\"orders\"");
    assert_eq!(quoted.word, 14..19);
}

#[test]
fn columns_after_an_alias_are_listed_with_nothing_highlighted() {
    let found = World::new().typed("select * from users u where u.|");
    assert_eq!(labels(&found), ["id", "email", "nickname"]);
    assert_eq!(found.highlighted, None);
    assert!(found.opens);
}

#[test]
fn columns_before_the_from_clause_are_found() {
    let found = World::new().typed("select ni| from users");
    assert_eq!(labels(&found), ["nickname"]);
}

#[test]
fn a_column_two_tables_have_is_offered_once_for_each() {
    let found = World::new().typed("select * from users a join users b on id|");
    assert_eq!(inserts(&found)[..2], ["a.id", "b.id"]);
}

#[test]
fn an_insert_leaves_out_the_columns_already_listed() {
    let found = World::new().at("insert into users (id, |", true);
    assert_eq!(labels(&found), ["email", "nickname"]);
}

#[test]
fn a_with_name_gives_its_columns_even_disconnected() {
    let mut world = World::new();
    let script = "with x as (select id, total from orders) select x.|";
    assert_eq!(labels(&world.typed(script)), ["id", "total"]);
    world.connected = false;
    let found = world.typed(script);
    assert_eq!(labels(&found), ["id", "total"]);
    assert_eq!(found.status, Some(Status::NotConnected));
    assert!(found.wanted.is_empty());
}

#[test]
fn only_the_statement_above_a_blank_line_is_left_out() {
    let found = World::new().at("select * from orders\n\nselect | from users", true);
    assert!(labels(&found).contains(&"email"));
    assert!(!labels(&found).contains(&"total"));
}

#[test]
fn nothing_opens_in_strings_comments_numbers_parameters_or_after_a_table() {
    let world = World::new();
    for script in [
        "select 'us|",
        "-- us|",
        "select :us|",
        "select 1|",
        "select * from users |",
        "select * from users us|",
    ] {
        let found = world.typed(script);
        assert!(found.rows.is_empty() && !found.opens, "{script}");
    }
    let asked = world.at("select 'us|", true);
    assert_eq!(
        asked.status,
        Some(Status::Inside(dbased_sql::Silence::String))
    );
    assert!(!world.at("select * from users |", true).rows.is_empty());
}

#[test]
fn a_reserved_word_does_not_open_it() {
    let world = World::new();
    assert!(!world.typed("select * from orders where id = 1 or|").opens);
    assert!(!world.typed("select or| from users").opens);
    assert!(!world.typed("select * from or|").opens);
    assert!(world.typed("select * from ord|").opens);
}

#[test]
fn what_is_missing_is_said() {
    let mut world = World::new();
    let temporary_table = [table("public", "tmp_x"), table("pg_catalog", "tmp_x")];
    let now = std::time::Instant::now();
    world.columns.want(&temporary_table, 0, false, now);
    world.columns.next_batch(|| RequestId(2)).expect("a batch");
    world.columns.loaded(RequestId(2), Vec::new());
    let temporary = world.typed("select * from tmp_x t where t.|");
    assert_eq!(
        temporary.status,
        Some(Status::TableNotFound {
            table: "tmp_x".to_string()
        })
    );
    let nothing = world.typed("select zz.|");
    assert_eq!(
        nothing.status,
        Some(Status::UnknownQualifier {
            qualifier: "zz".to_string()
        })
    );
    assert!(nothing.opens);
    let loading = world.typed("select * from order_item o where o.|");
    assert_eq!(
        loading.status,
        Some(Status::ColumnsLoading {
            table: "order_item".to_string()
        })
    );
    assert_eq!(loading.wanted, [table("public", "order_item")]);
    assert_eq!(world.at("select |", true).status, Some(Status::NoTable));
    assert_eq!(
        world.at("select * from qqq|", true).status,
        Some(Status::NoMatch {
            typed: "qqq".to_string()
        })
    );
    assert!(!world.typed("select * from qqq|").opens);
}

#[test]
fn a_table_is_asked_for_once_the_cursor_has_left_its_name() {
    let world = World::new();
    assert!(world.typed("select * from order_item|").wanted.is_empty());
    let left = world.typed("select * from order_item |");
    assert_eq!(left.wanted, [table("public", "order_item")]);
}

#[test]
fn schemas_come_after_tables_and_continue() {
    let found = World::new().typed("select * from sal|");
    assert_eq!(inserts(&found), ["sales."]);
    let system = World::new().typed("select * from information_schema.|");
    assert_eq!(
        system.wanted_system_schema.as_deref(),
        Some("information_schema")
    );
}

#[test]
fn the_number_of_rows_offered_follows_the_limit() {
    let mut world = World::new();
    let all = world.typed("select * from u|").rows.len();
    assert!(all > 1, "{all}");

    world.row_limit = 1;

    assert_eq!(labels(&world.typed("select * from u|")), ["users"]);
}
