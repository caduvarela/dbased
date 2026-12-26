//! The five sections of the table details on SQLite (docs/PROJECT.md Part 19, step D5). No
//! container is needed.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::fs;
use std::time::{Duration, Instant};

use dbased_commands::{
    ColumnDetail, ColumnExtra, Ddl, DdlOrigin, DetailLimit, DetailObject, DetailSection,
    DetailUnavailable, Details, IndexColumn, IndexCondition, IndexDetail, IndexKeyKind, KeyDetail,
    KeyKind, ReferenceDetail, ReferentialAction, RelationKind, RowEstimate, TableName,
    TriggerDetail, TriggerEvent, TriggerTiming,
};
use dbased_core::drivers::sqlite::{SqliteConfig, SqliteDriver};
use dbased_core::{CoreError, Driver, DriverFactory};
use dbased_sql::{Dialect, split_statements};
use support::sqlite::{Database, succeed};

async fn run_all(driver: &dyn Driver, statements: &[&str]) {
    let mut session = driver.open_session().await.unwrap();
    for statement in statements {
        succeed(&mut session, statement).await;
    }
    session.close().await;
}

async fn database_with(statements: &[&str]) -> (Database, Box<dyn Driver>) {
    let database = Database::create().await;
    let driver = database.driver().await;
    run_all(driver.as_ref(), statements).await;
    (database, driver)
}

fn table(name: &str) -> TableName {
    TableName {
        schema: "main".to_owned(),
        name: name.to_owned(),
    }
}

async fn details(driver: &dyn Driver, name: &str, section: DetailSection) -> Details {
    let object = DetailObject::Relation(table(name));
    driver.details(&object, section).await.unwrap()
}

async fn columns(driver: &dyn Driver, name: &str) -> Vec<ColumnDetail> {
    match details(driver, name, DetailSection::Columns).await {
        Details::Columns { columns, .. } => columns,
        other => panic!("{other:?}"),
    }
}

async fn indexes(driver: &dyn Driver, name: &str) -> Vec<IndexDetail> {
    match details(driver, name, DetailSection::Indexes).await {
        Details::Indexes(indexes) => indexes,
        other => panic!("{other:?}"),
    }
}

async fn keys(driver: &dyn Driver, name: &str) -> (Vec<KeyDetail>, Vec<ReferenceDetail>) {
    match details(driver, name, DetailSection::Keys).await {
        Details::Keys {
            own,
            referenced_by,
            limits,
        } => {
            assert_eq!(limits, [DetailLimit::ChecksOnlyInDdl]);
            (own, referenced_by)
        }
        other => panic!("{other:?}"),
    }
}

async fn triggers(driver: &dyn Driver, name: &str) -> Vec<TriggerDetail> {
    match details(driver, name, DetailSection::Triggers).await {
        Details::Triggers(triggers) => triggers,
        other => panic!("{other:?}"),
    }
}

async fn ddl(driver: &dyn Driver, name: &str) -> String {
    match details(driver, name, DetailSection::Ddl).await {
        Details::Ddl(Ddl {
            sql,
            origin,
            gaps,
            notes,
        }) => {
            assert_eq!(origin, DdlOrigin::AsTyped);
            assert!(gaps.is_empty() && notes.is_empty());
            sql
        }
        other => panic!("{other:?}"),
    }
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|&name| name.to_owned()).collect()
}

fn foreign(key: &KeyDetail) -> (&str, &[String]) {
    match &key.kind {
        KeyKind::Foreign {
            target,
            target_columns,
            ..
        } => (&target.name, target_columns),
        other => panic!("{other:?}"),
    }
}

/// In dependency order, with comments where the stored text keeps them.
const CORPUS: [&str; 9] = [
    "CREATE TABLE \"Order Lines\" (\n  id INTEGER PRIMARY KEY AUTOINCREMENT, -- the id\n  \
     \"select\" TEXT NOT NULL DEFAULT 'a;b' CHECK (\"select\" <> ''),\n  \
     total INTEGER GENERATED ALWAYS AS (id * 2) STORED\n)",
    "CREATE TABLE pair (a TEXT, b INT, c, PRIMARY KEY (b, a), UNIQUE (c)) WITHOUT ROWID",
    "CREATE INDEX lines_partial ON \"Order Lines\" (\"select\" DESC) WHERE id > 1 -- partial",
    "CREATE INDEX lines_expression ON \"Order Lines\" (lower(\"select\"), id) /* both */",
    "CREATE VIEW recent AS\n\nSELECT id FROM \"Order Lines\" -- newest",
    "CREATE TRIGGER lines_touch AFTER UPDATE OF \"select\" ON \"Order Lines\"\nBEGIN\n  \
     SELECT 1; -- nothing\nEND",
    "CREATE TRIGGER recent_insert INSTEAD OF INSERT ON recent BEGIN SELECT 1; END",
    "CREATE VIRTUAL TABLE notes USING fts5(body)",
    "CREATE VIEW open_comment AS SELECT 1 AS one /* never closed",
];

const CORPUS_OBJECTS: [&str; 5] = ["Order Lines", "pair", "recent", "notes", "open_comment"];

#[tokio::test]
async fn the_ddl_recreates_the_same_objects() {
    let (_first_database, first) = database_with(&CORPUS).await;
    let (_second_database, second) = database_with(&[]).await;
    let mut session = second.open_session().await.unwrap();
    let mut built = Vec::new();
    for name in CORPUS_OBJECTS {
        let sql = ddl(first.as_ref(), name).await;
        for statement in split_statements(&sql, Dialect::Sqlite) {
            succeed(&mut session, statement.span.text(&sql)).await;
        }
        built.push((name, sql));
    }
    session.close().await;

    for (name, sql) in &built {
        // @NOTE: the comment SQLite let run to the end is closed in the first copy.
        if *name != "open_comment" {
            assert_eq!(&ddl(second.as_ref(), name).await, sql, "{name}");
        }
    }
    let table_ddl = &built[0].1;
    assert!(table_ddl.contains("-- the id"));
    assert!(table_ddl.contains("-- partial\n;"), "{table_ddl}");
    assert_eq!(table_ddl.matches("CREATE ").count(), 4, "{table_ddl}");
    assert!(
        built[2]
            .1
            .contains("-- newest\n;\n\nCREATE TRIGGER recent_insert")
    );
    assert!(!built[3].1.contains("notes_data"), "{}", built[3].1);
    first.close().await;
    second.close().await;
}

#[tokio::test]
async fn columns_say_what_the_pragmas_know() {
    let (_database, driver) = database_with(&CORPUS).await;
    let driver = driver.as_ref();

    let found = columns(driver, "Order Lines").await;
    assert_eq!(found.len(), 3);
    assert_eq!((found[0].position, found[0].primary_key), (1, true));
    assert!(!found[0].nullable);
    assert_eq!(found[1].name, "select");
    assert_eq!(found[1].default.as_deref(), Some("'a;b'"));
    assert_eq!(
        found[2].extras,
        [ColumnExtra::Generated {
            expression: None,
            stored: true
        }]
    );

    // @NOTE: every key column of a table without rowid refuses NULL.
    let pair = columns(driver, "pair").await;
    let nullable: Vec<bool> = pair.iter().map(|column| column.nullable).collect();
    assert_eq!(nullable, [false, false, true]);

    for (name, expected) in [
        ("pair", RelationKind::Table),
        ("recent", RelationKind::View),
        ("notes", RelationKind::Virtual),
    ] {
        let Details::Columns { summary, .. } = details(driver, name, DetailSection::Columns).await
        else {
            panic!("{name}");
        };
        assert_eq!(summary.kind, expected, "{name}");
        assert_eq!((summary.size, summary.rows), (None, RowEstimate::Unknown));
    }
}

#[tokio::test]
async fn indexes_report_partial_expression_and_backing_ones() {
    let (_database, driver) = database_with(&CORPUS).await;
    let driver = driver.as_ref();

    let lines = indexes(driver, "Order Lines").await;
    assert_eq!(lines.len(), 2);
    let (expression, partial) = (&lines[0], &lines[1]);
    assert_eq!(
        expression.columns,
        [
            IndexColumn {
                expression: None,
                descending: false
            },
            IndexColumn {
                expression: Some("id".to_owned()),
                descending: false
            }
        ]
    );
    assert_eq!(expression.condition, None);
    assert_eq!(partial.name, "lines_partial");
    assert!(partial.columns[0].descending);
    assert_eq!(partial.condition, Some(IndexCondition::NotReported));
    assert!(
        partial
            .definition
            .as_deref()
            .unwrap()
            .contains("WHERE id > 1")
    );
    assert_eq!((partial.unique, partial.backs), (false, None));

    let pair = indexes(driver, "pair").await;
    let backing: Vec<_> = pair.iter().map(|index| index.backs).collect();
    assert!(backing.contains(&Some(IndexKeyKind::Primary)));
    assert!(backing.contains(&Some(IndexKeyKind::Unique)));
    assert!(
        pair.iter()
            .all(|index| index.unique && index.definition.is_none())
    );
}

#[tokio::test]
async fn composite_foreign_keys_keep_their_order_and_fill_in_the_primary_key() {
    let (_database, driver) = database_with(&[
        "CREATE TABLE Parent (a, b, PRIMARY KEY (b, a), UNIQUE (a, b))",
        "CREATE TABLE child (x, y, z, \
         FOREIGN KEY (x, y) REFERENCES parent (B, A) ON DELETE CASCADE ON UPDATE SET NULL, \
         FOREIGN KEY (y, z) REFERENCES PARENT, \
         FOREIGN KEY (z) REFERENCES gone, \
         FOREIGN KEY (x) REFERENCES parent)",
    ])
    .await;
    let driver = driver.as_ref();

    let (own, referenced_by) = keys(driver, "child").await;
    assert!(referenced_by.is_empty());
    let columns: Vec<_> = own.iter().map(|key| key.columns.clone()).collect();
    assert_eq!(
        columns,
        [
            names(&["x", "y"]),
            names(&["y", "z"]),
            names(&["z"]),
            names(&["x"])
        ]
    );
    assert_eq!(foreign(&own[0]), ("Parent", &names(&["b", "a"])[..]));
    assert_eq!(foreign(&own[1]), ("Parent", &names(&["b", "a"])[..]));
    assert_eq!(foreign(&own[2]), ("gone", &[][..]));
    // @NOTE: one column cannot stand for a key of two.
    assert_eq!(foreign(&own[3]), ("Parent", &[][..]));
    assert!(matches!(
        own[0].kind,
        KeyKind::Foreign {
            on_delete: ReferentialAction::Cascade,
            on_update: ReferentialAction::SetNull,
            ..
        }
    ));
    let marked = self::columns(driver, "child").await;
    assert!(marked.iter().all(|column| column.foreign_key));

    let (own, referenced_by) = keys(driver, "Parent").await;
    assert_eq!(own[0].kind, KeyKind::Primary);
    assert_eq!(own[0].columns, names(&["b", "a"]));
    assert_eq!(own[1].kind, KeyKind::Unique);
    assert_eq!(own[1].columns, names(&["a", "b"]));
    assert!(own.iter().all(|key| key.name.is_none()));
    assert_eq!(referenced_by.len(), 3);
    assert_eq!(referenced_by[0].table, table("child"));
    assert_eq!(referenced_by[0].columns, names(&["x", "y"]));
    assert_eq!(referenced_by[0].referenced_columns, names(&["b", "a"]));
}

#[tokio::test]
async fn triggers_of_tables_and_views_are_read_from_their_header() {
    let (_database, driver) = database_with(&CORPUS).await;
    let driver = driver.as_ref();

    let on_table = triggers(driver, "Order Lines").await;
    assert_eq!(on_table.len(), 1);
    assert_eq!(on_table[0].timing, Some(TriggerTiming::After));
    assert_eq!(
        on_table[0].events,
        [TriggerEvent::Update {
            columns: names(&["select"])
        }]
    );
    assert_eq!(on_table[0].action.as_deref(), Some("BEGIN SELECT 1; END"));

    let on_view = triggers(driver, "recent").await;
    assert_eq!(on_view[0].timing, Some(TriggerTiming::InsteadOf));
    assert_eq!(on_view[0].events, [TriggerEvent::Insert]);
    assert!(triggers(driver, "pair").await.is_empty());
}

#[tokio::test]
async fn a_renamed_table_keeps_its_indexes_triggers_and_references() {
    let (_database, driver) = database_with(&[
        "CREATE TABLE old (id INTEGER PRIMARY KEY, name)",
        "CREATE INDEX old_name ON OLD (name)",
        "CREATE TRIGGER old_added AFTER INSERT ON Old BEGIN SELECT 1; END",
        "CREATE TABLE child (parent REFERENCES old)",
        "ALTER TABLE old RENAME TO \"new name\"",
    ])
    .await;
    let driver = driver.as_ref();

    let sql = ddl(driver, "new name").await;
    assert_eq!(sql.matches("\"new name\"").count(), 3, "{sql}");
    assert_eq!(triggers(driver, "new name").await.len(), 1);
    assert_eq!(indexes(driver, "new name").await.len(), 1);
    let (_, referenced_by) = keys(driver, "new name").await;
    assert_eq!(referenced_by[0].referenced_columns, names(&["id"]));
    let gone = DetailObject::Relation(table("old"));
    assert!(driver.details(&gone, DetailSection::Ddl).await.is_err());
}

#[tokio::test]
async fn a_virtual_table_has_columns_and_ddl_but_no_indexes_or_keys() {
    let (_database, driver) = database_with(&["CREATE VIRTUAL TABLE notes USING fts5(body)"]).await;
    let driver = driver.as_ref();

    let found = columns(driver, "notes").await;
    assert_eq!(found.len(), 1, "hidden columns are left out");
    assert_eq!(found[0].name, "body");
    assert!(indexes(driver, "notes").await.is_empty());
    assert_eq!(keys(driver, "notes").await, (Vec::new(), Vec::new()));
    assert!(triggers(driver, "notes").await.is_empty());
    assert_eq!(
        ddl(driver, "notes").await,
        "CREATE VIRTUAL TABLE notes USING fts5(body);\n"
    );
}

#[tokio::test]
async fn what_cannot_apply_says_so() {
    let (_database, driver) =
        database_with(&["CREATE TABLE t (a)", "CREATE VIEW v AS SELECT a FROM t"]).await;
    let not_applicable = Details::Unavailable(DetailUnavailable::NotApplicable);

    for section in [DetailSection::Indexes, DetailSection::Keys] {
        assert_eq!(details(driver.as_ref(), "v", section).await, not_applicable);
    }
    let routine = DetailObject::Routine {
        schema: "main".to_owned(),
        name: "f".to_owned(),
        arguments: String::new(),
        procedure: false,
    };
    let answer = driver.details(&routine, DetailSection::Ddl).await.unwrap();
    assert_eq!(answer, not_applicable);
}

const SECTIONS: [DetailSection; 5] = [
    DetailSection::Columns,
    DetailSection::Indexes,
    DetailSection::Keys,
    DetailSection::Triggers,
    DetailSection::Ddl,
];

#[tokio::test]
async fn a_read_only_file_answers_every_section() {
    let (database, writer) = database_with(&CORPUS).await;
    writer.close().await;
    let writable = fs::metadata(&database.path).unwrap().permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&database.path, read_only).unwrap();
    let mut config = database.config();
    config.read_only = true;
    let driver = SqliteDriver::connect(config).await.unwrap();

    for section in SECTIONS {
        let object = DetailObject::Relation(table("Order Lines"));
        driver.details(&object, section).await.unwrap();
    }

    driver.close().await;
    // @NOTE: Windows cannot remove the temporary directory with a read-only file in it.
    fs::set_permissions(&database.path, writable).unwrap();
}

#[tokio::test]
async fn a_locked_file_ends_in_busy_after_the_timeout() {
    let busy_timeout = Duration::from_millis(400);
    let (database, writer) = database_with(&["CREATE TABLE t (a)"]).await;
    let mut config = SqliteConfig::new(&database.path);
    config.busy_timeout = busy_timeout;
    let driver = SqliteDriver::connect(config).await.unwrap();
    let mut holder = writer.open_session().await.unwrap();
    succeed(&mut holder, "BEGIN EXCLUSIVE").await;
    let object = DetailObject::Relation(table("t"));

    for section in SECTIONS {
        let started = Instant::now();
        let error = driver.details(&object, section).await.unwrap_err();
        let CoreError::Database(error) = error else {
            panic!("{error:?}");
        };
        assert_eq!(error.sqlstate, "5", "{error:?}");
        assert!(error.hint.unwrap().contains("holds a lock"));
        assert!(started.elapsed() >= busy_timeout.mul_f32(0.8));
    }

    succeed(&mut holder, "COMMIT").await;
    for section in SECTIONS {
        driver.details(&object, section).await.unwrap();
    }
    holder.close().await;
    writer.close().await;
    driver.close().await;
}
