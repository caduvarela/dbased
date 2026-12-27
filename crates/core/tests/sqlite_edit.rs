#![allow(clippy::unwrap_used)]

//! Table browse and row editing on SQLite (docs/PROJECT.md 13.11 steps 2 to 4). No Docker.

mod support;

use std::sync::Arc;

use async_trait::async_trait;
use dbased_commands::{
    ApplyOutcome, BrowseEnd, BrowseId, BrowseReadOnly, CellEdit, ChangeRejection, ColumnReadOnly,
    Command, ConnectionId, ConnectionSettings, ConnectionState, EditValue, Endpoint, ErrorKind,
    Event, ExecuteTarget, FileEndpoint, PasswordSource, PasswordUpdate, RowChange, RowIdentity,
    TabId, Value,
};
use dbased_core::browse::{ApplyReport, BrowsePage, EditDialect, EditPlan};
use dbased_core::browse::{PageCursor, ShapeIdentity, TableShape};
use dbased_core::drivers::sqlite::SqliteConfig;
use dbased_core::drivers::sqlite::SqliteDriver;
use dbased_core::{
    Column, ConnectOptions, CoreError, DefaultConnector, DriverConnector, Routine, Schema, Session,
    ViewRef,
};
use dbased_core::{Driver, DriverFactory, TableRef};
use secrecy::SecretString;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{Connection as _, Row as _, SqliteConnection};
use support::browse::{all_columns, delete, failure, failure_kind, identity, insert, update};
use support::rig::Rig;
use support::sqlite::Database;

async fn connect_raw(database: &Database) -> SqliteConnection {
    let options = SqliteConnectOptions::new().filename(&database.path);
    SqliteConnection::connect_with(&options).await.unwrap()
}

async fn setup(database: &Database, statements: &[&str]) {
    let mut connection = connect_raw(database).await;
    for statement in statements {
        sqlx::raw_sql(sqlx::AssertSqlSafe((*statement).to_owned()))
            .execute(&mut connection)
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"));
    }
    connection.close().await.unwrap();
}

async fn scalar(database: &Database, query: &str) -> String {
    let mut connection = connect_raw(database).await;
    let sql = format!("SELECT COALESCE(CAST(({query}) AS TEXT), 'NULL')");
    let row = sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .fetch_one(&mut connection)
        .await
        .unwrap();
    let value = row.try_get::<String, _>(0).unwrap();
    connection.close().await.unwrap();
    value
}

fn table(name: &str) -> TableRef {
    TableRef {
        schema: "main".into(),
        name: name.into(),
    }
}

async fn describe(driver: &dyn Driver, name: &str) -> TableShape {
    driver.describe_table(&table(name)).await.unwrap()
}

async fn browse_all(driver: &dyn Driver, shape: &TableShape, portion: u64) -> Vec<Vec<Value>> {
    let mut cursor = PageCursor::Start;
    let mut rows = Vec::new();
    for _ in 0..200 {
        let page = driver
            .fetch_browse_page(shape, &cursor, portion)
            .await
            .unwrap();
        rows.extend(page.rows.into_iter().map(|row| row.values));
        cursor = page.next;
        if !page.more {
            return rows;
        }
    }
    panic!("the table never ended");
}

async fn adhoc_rows(driver: &dyn Driver, sql: &str) -> Vec<Vec<Value>> {
    let mut session = driver.open_session().await.unwrap();
    let result = support::sqlite::run(&mut session, sql).await;
    assert!(result.outcome.server_error.is_none(), "{sql}");
    session.close().await;
    result.rows
}

async fn rig_for(database: &Database, read_only: bool) -> (Rig, dbased_commands::ConnectionId) {
    let mut rig = Rig::start().await;
    let connection = rig.connect_file(&database.path, read_only).await;
    (rig, connection)
}

async fn items(database: &Database) {
    setup(
        database,
        &[
            "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT, qty INTEGER)",
            "INSERT INTO items VALUES (1, 'one', 10), (2, 'two', 20), (3, 'three', 30)",
        ],
    )
    .await;
}

#[tokio::test]
async fn identity_follows_the_tiers_of_13_2() {
    let database = Database::create().await;
    setup(
        &database,
        &[
            "CREATE TABLE alias_pk (id INTEGER PRIMARY KEY, v TEXT)",
            "CREATE TABLE text_pk (code TEXT NOT NULL PRIMARY KEY, v TEXT)",
            "CREATE TABLE composite (a INT NOT NULL, b INT NOT NULL, v TEXT, PRIMARY KEY (b, a))",
            "CREATE TABLE no_rowid (code TEXT PRIMARY KEY, v TEXT) WITHOUT ROWID",
            "CREATE TABLE nullable_pk (code TEXT PRIMARY KEY, v TEXT)",
            "CREATE TABLE uniques (a INT NOT NULL, b INT NOT NULL, c INT NOT NULL, v TEXT, \
               UNIQUE (a, b), UNIQUE (c))",
            "CREATE TABLE nullable_unique (a INT UNIQUE, v TEXT)",
            "CREATE TABLE partial_unique (a INT NOT NULL, v TEXT)",
            "CREATE UNIQUE INDEX partial_idx ON partial_unique (a) WHERE a > 0",
            "CREATE TABLE expression_unique (a TEXT NOT NULL)",
            "CREATE UNIQUE INDEX expression_idx ON expression_unique (lower(a))",
            "CREATE TABLE plain (v TEXT)",
            "CREATE TABLE shadow_one (rowid INT, v TEXT)",
            "CREATE TABLE shadow_all (rowid INT, _rowid_ INT, oid INT)",
            "CREATE TABLE no_rowid_keyless (a INT NOT NULL, PRIMARY KEY (a)) WITHOUT ROWID",
            "CREATE VIEW plain_view AS SELECT v FROM plain",
        ],
    )
    .await;
    let driver = SqliteDriver::connect(database.config()).await.unwrap();
    let identity_of = |name: &'static str| {
        let driver = &driver;
        async move { describe(driver.as_ref(), name).await.identity }
    };

    assert_eq!(
        identity_of("alias_pk").await,
        ShapeIdentity::PrimaryKey { columns: vec![0] }
    );
    assert_eq!(
        identity_of("text_pk").await,
        ShapeIdentity::PrimaryKey { columns: vec![0] }
    );
    assert_eq!(
        identity_of("composite").await,
        ShapeIdentity::PrimaryKey {
            columns: vec![1, 0]
        }
    );
    assert_eq!(
        identity_of("no_rowid").await,
        ShapeIdentity::PrimaryKey { columns: vec![0] }
    );
    assert_eq!(
        identity_of("uniques").await,
        ShapeIdentity::UniqueIndex {
            name: "sqlite_autoindex_uniques_2".into(),
            columns: vec![2]
        }
    );
    let rowid = ShapeIdentity::RowId {
        alias: "rowid".into(),
    };
    // @NOTE: a primary key that may hold NULL is not an exact identity; neither is a nullable,
    // partial or expression unique index. Each falls to the rowid.
    for name in [
        "nullable_pk",
        "nullable_unique",
        "partial_unique",
        "expression_unique",
        "plain",
    ] {
        assert_eq!(identity_of(name).await, rowid, "{name}");
    }
    assert_eq!(
        identity_of("shadow_one").await,
        ShapeIdentity::RowId {
            alias: "_rowid_".into()
        }
    );
    assert_eq!(identity_of("shadow_all").await, ShapeIdentity::None);
    assert_eq!(identity_of("plain_view").await, ShapeIdentity::None);
}

#[tokio::test]
async fn views_virtual_tables_generated_columns_and_read_only_connections_are_flagged() {
    let database = Database::create().await;
    setup(
        &database,
        &[
            "CREATE TABLE flags (id INTEGER PRIMARY KEY, base TEXT, \
               virt TEXT GENERATED ALWAYS AS (upper(base)) VIRTUAL, \
               stored TEXT GENERATED ALWAYS AS (lower(base)) STORED, plain TEXT DEFAULT 'x')",
            "CREATE VIEW flags_view AS SELECT id, base FROM flags",
            "CREATE VIRTUAL TABLE docs USING fts5(body)",
        ],
    )
    .await;
    let driver = SqliteDriver::connect(database.config()).await.unwrap();
    let mut read_only = database.config();
    read_only.read_only = true;
    let locked = SqliteDriver::connect(read_only).await.unwrap();

    let flags = describe(driver.as_ref(), "flags").await;
    let view = describe(driver.as_ref(), "flags_view").await;
    let docs = describe(driver.as_ref(), "docs").await;
    let locked_flags = describe(locked.as_ref(), "flags").await;

    let read_only_columns: Vec<Option<ColumnReadOnly>> = flags
        .columns
        .iter()
        .map(|column| column.read_only)
        .collect();
    assert_eq!(
        read_only_columns,
        [
            None,
            None,
            Some(ColumnReadOnly::Generated),
            Some(ColumnReadOnly::Generated),
            None
        ]
    );
    assert!(flags.columns[0].has_default, "the rowid alias fills itself");
    assert!(flags.columns[4].has_default);
    assert!(!flags.columns[1].has_default);
    assert_eq!(flags.read_only, None);
    assert_eq!(view.read_only, Some(BrowseReadOnly::View));
    assert_eq!(docs.read_only, Some(BrowseReadOnly::VirtualTable));
    assert_eq!(docs.identity, ShapeIdentity::None);
    assert_eq!(
        docs.columns.len(),
        1,
        "hidden fts5 columns are not selected"
    );
    assert_eq!(
        locked_flags.read_only,
        Some(BrowseReadOnly::ReadOnlyConnection)
    );
}

#[tokio::test]
async fn paging_returns_every_row_once_by_rowid_by_key_and_by_offset() {
    let database = Database::create().await;
    setup(
        &database,
        &[
            "CREATE TABLE heap (v INT)",
            "WITH RECURSIVE s(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < 23) \
               INSERT INTO heap SELECT n * 3 FROM s",
            "CREATE TABLE grid (region TEXT NOT NULL, n INT NOT NULL, label TEXT, \
               PRIMARY KEY (region, n))",
            "WITH RECURSIVE s(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < 13) \
               INSERT INTO grid SELECT r.region, s.n, r.region || s.n FROM s, \
               (SELECT 'b' AS region UNION ALL SELECT 'a' UNION ALL SELECT 'c' UNION ALL SELECT 'a b') r",
            "CREATE TABLE shadow_all (rowid INT, _rowid_ INT, oid INT)",
            "INSERT INTO shadow_all VALUES (1,1,1),(2,2,2),(3,3,3),(4,4,4),(5,5,5)",
        ],
    )
    .await;
    let driver = SqliteDriver::connect(database.config()).await.unwrap();
    let heap = describe(driver.as_ref(), "heap").await;
    let grid = describe(driver.as_ref(), "grid").await;
    let shadow = describe(driver.as_ref(), "shadow_all").await;

    let heap_rows = browse_all(driver.as_ref(), &heap, 5).await;
    let grid_rows = browse_all(driver.as_ref(), &grid, 7).await;
    let shadow_rows = browse_all(driver.as_ref(), &shadow, 2).await;

    assert_eq!(heap_rows.len(), 23);
    assert_eq!(heap_rows[22], vec![Value::Int(69)]);
    assert_eq!(
        grid_rows,
        adhoc_rows(
            driver.as_ref(),
            "SELECT region, n, label FROM grid ORDER BY region, n"
        )
        .await
    );
    assert_eq!(shadow_rows.len(), 5);
    let first = driver
        .fetch_browse_page(&heap, &PageCursor::Start, 5)
        .await
        .unwrap();
    assert_eq!(first.next, PageCursor::After(vec![Value::Int(5)]));
    assert_eq!(first.rows[0].rowid, Some(1));
    let keyless = driver
        .fetch_browse_page(&shadow, &PageCursor::Start, 2)
        .await
        .unwrap();
    assert_eq!(keyless.next, PageCursor::Offset(2));
}

const MIXED: &str = "CREATE TABLE mixed (id INTEGER PRIMARY KEY, anything, n INTEGER, r REAL, \
                     t TEXT, b BLOB, d NUMERIC)";

async fn mixed_rows(database: &Database) {
    setup(
        database,
        &[
            MIXED,
            "INSERT INTO mixed VALUES (1, 7, 7, 1.5, 'text', x'00ff', 3.0)",
            "INSERT INTO mixed VALUES (2, 'seven', -9223372036854775808, 0.1, '', x'', '2024-01-01')",
            "INSERT INTO mixed VALUES (3, 1.25, 9223372036854775807, 1e300, 'caf\u{e9} \u{6f22}', NULL, NULL)",
            "INSERT INTO mixed VALUES (4, x'cafe', 0, -0.0, 'o''neil\nline', x'01', 0.30000000000000004)",
            "INSERT INTO mixed VALUES (5, NULL, NULL, NULL, '007', NULL, '12')",
        ],
    )
    .await;
}

#[tokio::test]
async fn browse_values_equal_ad_hoc_values_over_mixed_storage_classes() {
    let database = Database::create().await;
    mixed_rows(&database).await;
    let driver = SqliteDriver::connect(database.config()).await.unwrap();
    let shape = describe(driver.as_ref(), "mixed").await;

    let browsed = browse_all(driver.as_ref(), &shape, 2).await;

    assert_eq!(
        browsed,
        adhoc_rows(driver.as_ref(), "SELECT * FROM mixed ORDER BY id").await
    );
}

#[tokio::test]
async fn open_more_and_close_serve_a_table_in_portions() {
    let database = Database::create().await;
    setup(
        &database,
        &[
            "CREATE TABLE big (id INTEGER PRIMARY KEY, label TEXT)",
            "WITH RECURSIVE s(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < 450) \
               INSERT INTO big SELECT n, 'row ' || n FROM s",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database, false).await;

    let opened = rig.open_ok(1, connection, "main", "big").await;
    let second = rig.more_ok(1).await;
    let third = rig.more_ok(1).await;

    assert_eq!(
        (opened.rows.count, opened.rows.end),
        (200, BrowseEnd::MoreAvailable)
    );
    assert_eq!((second.count, second.end), (400, BrowseEnd::MoreAvailable));
    assert_eq!((third.count, third.end), (450, BrowseEnd::EndOfTable));
    assert_eq!(
        opened.info.identity,
        RowIdentity::PrimaryKey { columns: vec![0] }
    );
    let last = rig.rows(opened.info.result, 449, 10).await;
    assert_eq!(
        last,
        vec![vec![Value::Int(450), Value::Text("row 450".into())]]
    );
    rig.close().await;
}

#[tokio::test]
async fn update_insert_and_delete_round_trip_with_a_reload() {
    let database = Database::create().await;
    items(&database).await;
    let (mut rig, connection) = rig_for(&database, false).await;
    let opened = rig.open_ok(1, connection, "main", "items").await;
    let changes = identity(vec![
        update(0, &[(1, "uno"), (2, "11")]),
        insert(&[(0, "4"), (1, "four")]),
        delete(2),
    ]);

    let outcome = rig.apply_outcome(1, changes).await;

    let ApplyOutcome::Applied { counts, rows, .. } = outcome else {
        panic!("expected Applied, got {outcome:?}");
    };
    assert_eq!((counts.updated, counts.inserted, counts.deleted), (1, 1, 1));
    let loaded = rig
        .all_rows(opened.info.result, rows.expect("reloaded"))
        .await;
    assert_eq!(
        loaded,
        vec![
            vec![Value::Int(1), Value::Text("uno".into()), Value::Int(11)],
            vec![Value::Int(2), Value::Text("two".into()), Value::Int(20)],
            vec![Value::Int(4), Value::Text("four".into()), Value::Null],
        ]
    );
    rig.close().await;
}

#[tokio::test]
async fn the_preview_is_valid_sql_with_escaped_literals() {
    let database = Database::create().await;
    items(&database).await;
    let (mut rig, connection) = rig_for(&database, false).await;
    rig.open_ok(1, connection, "main", "items").await;
    let changes = identity(vec![
        insert(&[(0, "9"), (1, "o'neil\\x\nnext")]),
        update(0, &[(1, "uno"), (2, "1.5")]),
        delete(1),
    ]);

    let sql = rig.preview_sql(1, changes).await;

    assert_eq!(
        sql,
        "BEGIN;\n\
         \n\
         -- expects 1 row\n\
         DELETE FROM \"main\".\"items\" WHERE \"id\" IS 2 AND \"name\" IS 'two' COLLATE BINARY AND \"qty\" IS 20;\n\
         \n\
         -- expects 1 row\n\
         UPDATE OR ABORT \"main\".\"items\" SET \"name\" = 'uno', \"qty\" = '1.5' WHERE \"id\" IS 1 \
         AND \"name\" IS 'one' COLLATE BINARY AND \"qty\" IS 10;\n\
         \n\
         -- expects 1 row\n\
         INSERT OR ABORT INTO \"main\".\"items\" (\"id\", \"name\") VALUES ('9', 'o''neil\\x\nnext');\n\
         \n\
         COMMIT;"
    );
    setup(&database, &[sql.as_str()]).await;
    assert_eq!(
        scalar(&database, "SELECT name FROM items WHERE id = 1").await,
        "uno"
    );
    assert_eq!(scalar(&database, "SELECT count(*) FROM items").await, "3");
    assert_eq!(
        scalar(&database, "SELECT name FROM items WHERE id = 9").await,
        "o'neil\\x\nnext"
    );
    rig.close().await;
}

#[tokio::test]
async fn conflicts_are_detected_on_the_key_and_on_edited_columns() {
    let database = Database::create().await;
    items(&database).await;
    let (mut rig, connection) = rig_for(&database, false).await;
    rig.open_ok(1, connection, "main", "items").await;
    setup(&database, &["DELETE FROM items WHERE id = 2"]).await;
    let gone = rig
        .apply_outcome(1, identity(vec![update(0, &[(1, "uno")]), delete(1)]))
        .await;
    setup(
        &database,
        &["UPDATE items SET name = 'changed' WHERE id = 1"],
    )
    .await;

    let stale = rig
        .apply_outcome(1, identity(vec![update(0, &[(1, "mine")])]))
        .await;
    let other_column = rig
        .apply_outcome(1, identity(vec![update(0, &[(2, "99")])]))
        .await;

    assert_eq!(
        gone,
        ApplyOutcome::RolledBack {
            change: Some(1),
            reason: ChangeRejection::Conflict { matched: 0 }
        }
    );
    assert_eq!(
        stale,
        ApplyOutcome::RolledBack {
            change: Some(0),
            reason: ChangeRejection::Conflict { matched: 0 }
        }
    );
    assert!(
        matches!(other_column, ApplyOutcome::Applied { .. }),
        "{other_column:?}"
    );
    assert_eq!(
        scalar(&database, "SELECT name FROM items WHERE id = 1").await,
        "changed"
    );
    rig.close().await;
}

#[tokio::test]
async fn a_rowid_edit_cannot_land_on_a_renumbered_row() {
    let database = Database::create().await;
    setup(
        &database,
        &[
            "CREATE TABLE loose (a TEXT, b TEXT)",
            "INSERT INTO loose VALUES ('first', 'x'), ('second', 'y')",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database, false).await;
    let opened = rig.open_ok(1, connection, "main", "loose").await;
    assert_eq!(opened.info.identity, RowIdentity::RowId);
    // @NOTE: what a renumbering does: another row now answers to rowid 1.
    setup(
        &database,
        &[
            "DELETE FROM loose WHERE rowid = 1",
            "INSERT INTO loose (rowid, a, b) VALUES (1, 'stranger', 'z')",
        ],
    )
    .await;

    let outcome = rig
        .apply_outcome(1, identity(vec![update(0, &[(1, "mine")])]))
        .await;

    assert_eq!(
        outcome,
        ApplyOutcome::RolledBack {
            change: Some(0),
            reason: ChangeRejection::Conflict { matched: 0 }
        }
    );
    assert_eq!(
        scalar(&database, "SELECT b FROM loose WHERE rowid = 1").await,
        "z"
    );
    // @NOTE: a row that did not move is still editable.
    let fine = rig
        .apply_outcome(1, identity(vec![update(1, &[(1, "mine")])]))
        .await;
    assert!(matches!(fine, ApplyOutcome::Applied { .. }), "{fine:?}");
    rig.close().await;
}

#[tokio::test]
async fn the_all_columns_key_refuses_rows_that_cannot_be_told_apart() {
    let database = Database::create().await;
    setup(
        &database,
        &[
            "CREATE TABLE twins (rowid INT, _rowid_ INT, oid INT, v TEXT)",
            "INSERT INTO twins VALUES (1, 1, 1, 'x'), (1, 1, 1, 'x'), (2, 2, 2, 'y')",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database, false).await;
    let opened = rig.open_ok(1, connection, "main", "twins").await;
    assert_eq!(opened.info.identity, RowIdentity::None);

    let twin = rig.apply_outcome(1, all_columns(vec![delete(0)])).await;
    let single = rig
        .apply_outcome(1, all_columns(vec![update(2, &[(3, "z")])]))
        .await;

    assert_eq!(
        twin,
        ApplyOutcome::RolledBack {
            change: Some(0),
            reason: ChangeRejection::Conflict { matched: 2 }
        }
    );
    assert!(matches!(single, ApplyOutcome::Applied { .. }), "{single:?}");
    assert_eq!(scalar(&database, "SELECT count(*) FROM twins").await, "3");
    rig.close().await;
}

#[tokio::test]
async fn typed_text_follows_the_canonical_number_rule() {
    let database = Database::create().await;
    setup(
        &database,
        &[
            "CREATE TABLE loose (id INTEGER PRIMARY KEY, v)",
            "CREATE TABLE tight (id INTEGER PRIMARY KEY, n INTEGER, r REAL, t TEXT) STRICT",
            "INSERT INTO loose (id) VALUES (1), (2), (3), (4), (5)",
            "INSERT INTO tight VALUES (1, 1, 1.0, 'a')",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database, false).await;
    rig.open_ok(1, connection, "main", "loose").await;
    rig.open_ok(2, connection, "main", "tight").await;
    let kinds = [(0, "7"), (1, "1.5"), (2, "007"), (3, "1e3"), (4, "abc")];

    for (row, text) in kinds {
        let outcome = rig
            .apply_outcome(1, identity(vec![update(row, &[(1, text)])]))
            .await;
        assert!(
            matches!(outcome, ApplyOutcome::Applied { .. }),
            "{outcome:?}"
        );
    }
    let strict = rig
        .apply_outcome(
            2,
            identity(vec![update(0, &[(1, "7"), (2, "2.5"), (3, "9")])]),
        )
        .await;
    let strict_bad = rig
        .apply_outcome(2, identity(vec![update(0, &[(1, "many")])]))
        .await;

    assert_eq!(
        scalar(
            &database,
            "SELECT group_concat(typeof(v), ',') FROM (SELECT v FROM loose ORDER BY id)"
        )
        .await,
        "integer,real,text,text,text"
    );
    assert_eq!(
        scalar(
            &database,
            "SELECT group_concat(v, ',') FROM (SELECT v FROM loose ORDER BY id)"
        )
        .await,
        "7,1.5,007,1e3,abc"
    );
    assert!(matches!(strict, ApplyOutcome::Applied { .. }), "{strict:?}");
    assert_eq!(
        scalar(
            &database,
            "SELECT typeof(n) || typeof(r) || typeof(t) || t FROM tight"
        )
        .await,
        "integerrealtext9"
    );
    assert!(
        matches!(
            strict_bad,
            ApplyOutcome::RolledBack {
                change: Some(0),
                reason: ChangeRejection::Database(_)
            }
        ),
        "{strict_bad:?}"
    );
    rig.close().await;
}

#[tokio::test]
async fn a_constraint_violation_reports_its_change() {
    let database = Database::create().await;
    setup(
        &database,
        &[
            "CREATE TABLE strict_items (id INTEGER PRIMARY KEY, code TEXT NOT NULL UNIQUE, \
               qty INTEGER CHECK (qty >= 0))",
            "INSERT INTO strict_items VALUES (1, 'a', 1), (2, 'b', 2)",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database, false).await;
    rig.open_ok(1, connection, "main", "strict_items").await;
    let code = |outcome: ApplyOutcome| match outcome {
        ApplyOutcome::RolledBack {
            change,
            reason: ChangeRejection::Database(error),
        } => (change, error.sqlstate),
        other => panic!("expected a database rejection, got {other:?}"),
    };

    let duplicate = rig
        .apply_outcome(
            1,
            identity(vec![
                insert(&[(0, "9"), (1, "fresh")]),
                update(0, &[(1, "b")]),
            ]),
        )
        .await;
    let check = rig
        .apply_outcome(1, identity(vec![update(1, &[(2, "-5")])]))
        .await;
    let not_null = rig
        .apply_outcome(1, identity(vec![insert(&[(0, "7")])]))
        .await;

    assert_eq!(code(duplicate), (Some(1), "2067".to_owned()));
    assert_eq!(code(check), (Some(0), "275".to_owned()));
    assert_eq!(code(not_null), (Some(0), "1299".to_owned()));
    assert_eq!(
        scalar(&database, "SELECT count(*) FROM strict_items").await,
        "2"
    );
    rig.close().await;
}

#[tokio::test]
async fn a_blob_cell_cannot_be_edited_but_its_row_can_be_deleted() {
    let database = Database::create().await;
    mixed_rows(&database).await;
    let (mut rig, connection) = rig_for(&database, false).await;
    rig.open_ok(1, connection, "main", "mixed").await;

    // @NOTE: row 0 holds a BLOB in column `b` and row 3 one in `anything`.
    let blob_cell = rig
        .apply(1, identity(vec![update(0, &[(5, "text")])]))
        .await;
    let blob_in_untyped = rig
        .apply(1, identity(vec![update(3, &[(1, "text")])]))
        .await;
    let other_cell = rig
        .apply_outcome(1, identity(vec![update(0, &[(4, "changed")])]))
        .await;
    let removed = rig.apply_outcome(1, identity(vec![delete(3)])).await;

    assert_eq!(failure_kind(&blob_cell), ErrorKind::InvalidChange);
    assert_eq!(failure_kind(&blob_in_untyped), ErrorKind::InvalidChange);
    assert!(
        matches!(other_cell, ApplyOutcome::Applied { .. }),
        "{other_cell:?}"
    );
    assert!(
        matches!(removed, ApplyOutcome::Applied { .. }),
        "{removed:?}"
    );
    rig.close().await;
}

#[tokio::test]
async fn editing_every_cell_to_its_own_text_leaves_the_stored_value_unchanged() {
    let database = Database::create().await;
    mixed_rows(&database).await;
    // @NOTE: mixed numbers and text only: blobs are read-only and `anything` rows keep their class.
    setup(&database, &["DELETE FROM mixed WHERE id IN (1, 4)"]).await;
    let (mut rig, connection) = rig_for(&database, false).await;
    rig.open_ok(1, connection, "main", "mixed").await;
    let before = scalar(
        &database,
        "SELECT group_concat(typeof(anything) || typeof(n) || typeof(r) || typeof(t) || typeof(d) || \
         COALESCE(anything, '-') || COALESCE(n, '-') || COALESCE(r, '-') || COALESCE(t, '-') || COALESCE(d, '-'), '|') \
         FROM (SELECT * FROM mixed ORDER BY id)",
    )
    .await;

    for (index, id) in [2_i64, 3, 5].into_iter().enumerate() {
        let mut cells = Vec::new();
        for (column, name) in [(1, "anything"), (2, "n"), (3, "r"), (4, "t"), (6, "d")] {
            let is_null = scalar(
                &database,
                &format!("SELECT {name} IS NULL FROM mixed WHERE id = {id}"),
            )
            .await
                == "1";
            let value = if is_null {
                EditValue::Null
            } else {
                EditValue::Text(
                    scalar(
                        &database,
                        &format!("SELECT {name} FROM mixed WHERE id = {id}"),
                    )
                    .await,
                )
            };
            cells.push(CellEdit { column, value });
        }
        let change = RowChange::Update {
            row: index as u64,
            cells,
        };
        let outcome = rig.apply_outcome(1, identity(vec![change])).await;
        assert!(
            matches!(outcome, ApplyOutcome::Applied { counts, .. } if counts.updated == 1),
            "row {id}: {outcome:?}"
        );
    }

    let after = scalar(
        &database,
        "SELECT group_concat(typeof(anything) || typeof(n) || typeof(r) || typeof(t) || typeof(d) || \
         COALESCE(anything, '-') || COALESCE(n, '-') || COALESCE(r, '-') || COALESCE(t, '-') || COALESCE(d, '-'), '|') \
         FROM (SELECT * FROM mixed ORDER BY id)",
    )
    .await;
    assert_eq!(after, before);
    rig.close().await;
}

#[tokio::test]
async fn setting_a_value_to_itself_counts_one_row() {
    let database = Database::create().await;
    items(&database).await;
    let (mut rig, connection) = rig_for(&database, false).await;
    rig.open_ok(1, connection, "main", "items").await;

    let outcome = rig
        .apply_outcome(1, identity(vec![update(0, &[(1, "one")])]))
        .await;

    assert!(
        matches!(outcome, ApplyOutcome::Applied { counts, .. } if counts.updated == 1),
        "{outcome:?}"
    );
    rig.close().await;
}

#[tokio::test]
async fn a_read_only_connection_cannot_apply() {
    let database = Database::create().await;
    items(&database).await;
    let (mut rig, connection) = rig_for(&database, true).await;
    let opened = rig.open_ok(1, connection, "main", "items").await;

    let events = rig.apply(1, identity(vec![update(0, &[(1, "x")])])).await;

    assert_eq!(
        opened.info.read_only,
        Some(BrowseReadOnly::ReadOnlyConnection)
    );
    assert_eq!(failure_kind(&events), ErrorKind::InvalidChange);
    rig.close().await;
}

#[tokio::test]
async fn a_busy_database_fails_the_apply_after_the_busy_timeout_with_a_hint() {
    let database = Database::create().await;
    items(&database).await;
    let (mut rig, connection) = rig_for(&database, false).await;
    rig.open_ok(1, connection, "main", "items").await;
    let mut holder = connect_raw(&database).await;
    sqlx::raw_sql("BEGIN IMMEDIATE")
        .execute(&mut holder)
        .await
        .unwrap();

    let events = rig
        .apply(1, identity(vec![update(0, &[(1, "blocked")])]))
        .await;

    sqlx::raw_sql("ROLLBACK")
        .execute(&mut holder)
        .await
        .unwrap();
    // Nothing started, so this is not an outcome of an apply.
    let Some(error) = failure(&events).database.clone() else {
        panic!("expected the database's busy error, got {events:?}");
    };
    assert_eq!(error.sqlstate, "5");
    assert!(error.hint.is_some());
    let retry = rig
        .apply_outcome(1, identity(vec![update(0, &[(1, "free")])]))
        .await;
    assert!(matches!(retry, ApplyOutcome::Applied { .. }), "{retry:?}");
    rig.close().await;
}

#[tokio::test]
async fn a_view_is_read_only_and_a_missing_table_fails_the_request() {
    let database = Database::create().await;
    items(&database).await;
    setup(
        &database,
        &["CREATE VIEW items_view AS SELECT id, name FROM items"],
    )
    .await;
    let (mut rig, connection) = rig_for(&database, false).await;

    let view = rig.open_ok(1, connection, "main", "items_view").await;
    let missing = rig.open(2, connection, "main", "nope").await;
    let refused = rig.apply(1, identity(vec![delete(0)])).await;

    assert_eq!(view.info.read_only, Some(BrowseReadOnly::View));
    assert_eq!(failure_kind(&missing), ErrorKind::Database);
    assert_eq!(failure_kind(&refused), ErrorKind::InvalidChange);
    rig.close().await;
}

/// The commands the browse tab's editing UI sends, in the order it sends them
/// (docs/PROJECT.md 13.9, 13.11 step 6): a one-row `FetchRows` for the full text, a change
/// set in the canonical order of deletes, updates and inserts, then a conflict whose change
/// index maps back to a row.
#[tokio::test]
async fn the_editing_ui_flow_runs_end_to_end_on_sqlite() {
    let database = Database::create().await;
    let long_text = "x".repeat(1_000);
    setup(
        &database,
        &[
            "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT, tag TEXT DEFAULT 'none')",
            &format!(
                "INSERT INTO notes VALUES (1, 'one', 'a'), (2, '{long_text}', NULL), (3, 'three', 'c'), (4, 'four', 'd')"
            ),
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database, false).await;
    let opened = rig.open_ok(1, connection, "main", "notes").await;

    let fetched = rig.rows(opened.info.result, 1, 1).await;
    assert_eq!(
        fetched,
        vec![vec![
            Value::Int(2),
            Value::Text(long_text.clone()),
            Value::Null
        ]],
        "a one-row fetch returns the full text, not the shortened grid text"
    );

    let set_null = RowChange::Update {
        row: 0,
        cells: vec![CellEdit {
            column: 2,
            value: EditValue::Null,
        }],
    };
    let set_empty = RowChange::Update {
        row: 2,
        cells: vec![CellEdit {
            column: 1,
            value: EditValue::Text(String::new()),
        }],
    };
    let new_row = RowChange::Insert {
        cells: vec![CellEdit {
            column: 1,
            value: EditValue::Text("fresh".into()),
        }],
    };
    let changes = identity(vec![delete(3), set_null, set_empty, new_row]);
    let sql = rig.preview_sql(1, changes.clone()).await;
    assert!(sql.starts_with("BEGIN;"), "{sql}");

    let outcome = rig.apply_outcome(1, changes).await;
    let ApplyOutcome::Applied { counts, rows, .. } = outcome else {
        panic!("expected Applied, got {outcome:?}");
    };
    assert_eq!((counts.updated, counts.inserted, counts.deleted), (2, 1, 1));
    let loaded = rig
        .all_rows(opened.info.result, rows.expect("reloaded"))
        .await;
    assert_eq!(loaded.len(), 4);
    assert_eq!(
        scalar(&database, "SELECT typeof(tag) FROM notes WHERE id = 1").await,
        "null"
    );
    assert_eq!(
        scalar(&database, "SELECT length(body) FROM notes WHERE id = 3").await,
        "0",
        "an empty string is not NULL"
    );
    assert_eq!(
        scalar(&database, "SELECT tag FROM notes WHERE body = 'fresh'").await,
        "none",
        "a cell left out of the insert takes its default"
    );

    setup(&database, &["DELETE FROM notes WHERE id = 3"]).await;
    let stale = rig
        .apply_outcome(
            1,
            identity(vec![
                delete(0),
                update(1, &[(1, "late")]),
                update(2, &[(1, "gone")]),
            ]),
        )
        .await;
    assert_eq!(
        stale,
        ApplyOutcome::RolledBack {
            change: Some(2),
            reason: ChangeRejection::Conflict { matched: 0 }
        },
        "the conflict names the change, so the UI can mark its row"
    );
    assert_eq!(
        scalar(&database, "SELECT count(*) FROM notes WHERE id = 1").await,
        "1",
        "nothing of the rolled back set was written"
    );
    rig.close().await;
}

fn file_settings(database: &Database) -> ConnectionSettings {
    ConnectionSettings {
        name: "browse".into(),
        endpoint: Endpoint::File(FileEndpoint {
            path: database.path.clone(),
            read_only: false,
        }),
        environment: None,
        confirm_writes: false,
        transaction_mode: Default::default(),
    }
}

async fn repoint(rig: &mut Rig, id: ConnectionId, settings: ConnectionSettings) -> Vec<Event> {
    rig.ask(|request| Command::SaveConnection {
        request,
        id: Some(id),
        settings,
        password: PasswordUpdate::Keep,
        ssh_secret: PasswordUpdate::Keep,
        folder: None,
    })
    .await
}

async fn reconnect(rig: &mut Rig, id: ConnectionId) {
    let events = rig
        .ask(|request| Command::Connect {
            request,
            id,
            password: PasswordSource::Saved,
            ssh_secret: PasswordSource::Saved,
        })
        .await;
    assert!(matches!(
        events.last(),
        Some(Event::RequestCompleted { .. })
    ));
}

async fn production(database: &Database) {
    setup(
        database,
        &[
            "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT, qty INTEGER)",
            "INSERT INTO items VALUES (1, 'prod one', 10), (2, 'prod two', 20)",
        ],
    )
    .await;
}

#[tokio::test]
async fn a_browse_never_applies_to_the_database_a_saved_connection_now_points_to() {
    let first = Database::create().await;
    let second = Database::create().await;
    items(&first).await;
    production(&second).await;
    let (mut rig, connection) = rig_for(&first, false).await;
    rig.open_ok(1, connection, "main", "items").await;
    rig.ask(|request| Command::Disconnect {
        request,
        id: connection,
    })
    .await;

    let saved = repoint(&mut rig, connection, file_settings(&second)).await;
    assert!(
        saved
            .iter()
            .any(|event| matches!(event, Event::BrowseStale { browse } if *browse == BrowseId(1))),
        "{saved:?}"
    );
    reconnect(&mut rig, connection).await;

    let apply = rig.apply(1, identity(vec![delete(0)])).await;
    assert_eq!(failure_kind(&apply), ErrorKind::StaleBrowse);
    let preview = rig.preview(1, identity(vec![delete(0)])).await;
    assert_eq!(failure_kind(&preview), ErrorKind::StaleBrowse);
    assert_eq!(failure_kind(&rig.more(1).await), ErrorKind::StaleBrowse);
    assert_eq!(scalar(&second, "SELECT count(*) FROM items").await, "2");

    // Opening again under the same id is the explicit refresh.
    let reopened = rig.open_ok(1, connection, "main", "items").await;
    assert_eq!(reopened.rows.count, 2);
    let outcome = rig.apply_outcome(1, identity(vec![delete(0)])).await;
    assert!(
        matches!(outcome, ApplyOutcome::Applied { .. }),
        "{outcome:?}"
    );
    rig.close().await;
}

#[tokio::test]
async fn saving_another_database_on_an_open_connection_closes_it() {
    let first = Database::create().await;
    let second = Database::create().await;
    items(&first).await;
    production(&second).await;
    let (mut rig, connection) = rig_for(&first, false).await;
    let tab = TabId(1);
    rig.send(Command::OpenTab { tab, connection }).await;
    let script = "UPDATE items SET qty = qty + 1 WHERE id = 1";
    let run = |request| Command::Execute {
        parameters: dbased_commands::Parameters::AsWritten,
        request,
        tab,
        script: script.to_owned(),
        target: ExecuteTarget::All,
        confirmed: false,
    };
    rig.ask(run).await;

    let saved = repoint(&mut rig, connection, file_settings(&second)).await;
    assert!(
        saved.iter().any(|event| matches!(
            event,
            Event::ConnectionStateChanged {
                state: ConnectionState::Disconnected,
                ..
            }
        )),
        "{saved:?}"
    );
    rig.ask(run).await;

    assert_eq!(
        scalar(&first, "SELECT qty FROM items WHERE id = 1").await,
        "11"
    );
    assert_eq!(
        scalar(&second, "SELECT qty FROM items WHERE id = 1").await,
        "11"
    );
    rig.close().await;
}

#[tokio::test]
async fn renaming_a_connection_keeps_its_browses() {
    let database = Database::create().await;
    items(&database).await;
    let (mut rig, connection) = rig_for(&database, false).await;
    rig.open_ok(1, connection, "main", "items").await;
    let mut settings = file_settings(&database);
    settings.name = "renamed".into();
    repoint(&mut rig, connection, settings).await;
    let outcome = rig.apply_outcome(1, identity(vec![delete(0)])).await;
    assert!(
        matches!(outcome, ApplyOutcome::Applied { .. }),
        "{outcome:?}"
    );
    rig.close().await;
}

/// The SQLite driver with an apply that panics, as a bug in a driver would.
struct PanickingConnector;

struct PanickingDriver(Box<dyn Driver>);

#[async_trait]
impl DriverConnector for PanickingConnector {
    async fn connect(
        &self,
        settings: &ConnectionSettings,
        password: Option<SecretString>,
        options: ConnectOptions,
    ) -> Result<Arc<dyn Driver>, CoreError> {
        let Endpoint::File(file) = &settings.endpoint else {
            return DefaultConnector.connect(settings, password, options).await;
        };
        let driver = SqliteDriver::connect(SqliteConfig::new(file.path.clone())).await?;
        Ok(Arc::new(PanickingDriver(driver)))
    }
}

#[async_trait]
impl Driver for PanickingDriver {
    async fn open_session(&self) -> Result<Box<dyn Session>, CoreError> {
        self.0.open_session().await
    }
    async fn open_export_session(&self) -> Result<Box<dyn Session>, CoreError> {
        self.0.open_export_session().await
    }
    async fn list_schemas(&self) -> Result<Vec<Schema>, CoreError> {
        self.0.list_schemas().await
    }
    async fn list_tables(&self, schema: &str) -> Result<Vec<TableRef>, CoreError> {
        self.0.list_tables(schema).await
    }
    async fn list_columns(&self, table: &TableRef) -> Result<Vec<Column>, CoreError> {
        self.0.list_columns(table).await
    }
    async fn list_views(&self, schema: &str) -> Result<Vec<ViewRef>, CoreError> {
        self.0.list_views(schema).await
    }
    async fn list_routines(&self, schema: &str) -> Result<Vec<Routine>, CoreError> {
        self.0.list_routines(schema).await
    }
    async fn describe_table(&self, table: &TableRef) -> Result<TableShape, CoreError> {
        self.0.describe_table(table).await
    }
    async fn fetch_browse_page(
        &self,
        shape: &TableShape,
        cursor: &PageCursor,
        limit: u64,
    ) -> Result<BrowsePage, CoreError> {
        self.0.fetch_browse_page(shape, cursor, limit).await
    }
    async fn apply_edits(&self, _plan: &EditPlan) -> Result<ApplyReport, CoreError> {
        panic!("the apply task dies")
    }
    fn edit_dialect(&self) -> Option<&'static dyn EditDialect> {
        self.0.edit_dialect()
    }
    async fn close(&self) {
        self.0.close().await;
    }
}

#[tokio::test]
async fn an_apply_that_panics_has_an_unknown_outcome() {
    let database = Database::create().await;
    items(&database).await;
    let mut rig = Rig::start_with(Arc::new(PanickingConnector)).await;
    let connection = rig.connect_file(&database.path, false).await;
    rig.open_ok(1, connection, "main", "items").await;

    let outcome = rig.apply_outcome(1, identity(vec![delete(0)])).await;
    let retry = rig.apply(1, identity(vec![delete(0)])).await;

    assert!(
        matches!(outcome, ApplyOutcome::Unknown { .. }),
        "{outcome:?}"
    );
    assert_eq!(failure_kind(&retry), ErrorKind::StaleBrowse);
    rig.close().await;
}

#[tokio::test]
async fn typed_numbers_reach_a_column_as_its_affinity_reads_them() {
    let database = Database::create().await;
    setup(
        &database,
        &[
            "CREATE TABLE codes (id INTEGER PRIMARY KEY, code TEXT, v VARCHAR(40), \
             n INTEGER, r REAL, free)",
            "INSERT INTO codes VALUES (1, 'x', 'x', 0, 0, 'x')",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database, false).await;
    rig.open_ok(1, connection, "main", "codes").await;

    for typed in ["3e25", "1e16", "5e20", "3.141592653589793", "007"] {
        rig.apply_outcome(1, identity(vec![update(0, &[(1, typed), (2, typed)])]))
            .await;
        let stored = scalar(&database, "SELECT code || '|' || v FROM codes").await;
        assert_eq!(stored, format!("{typed}|{typed}"));
    }
    rig.apply_outcome(1, identity(vec![update(0, &[(3, "007"), (4, "1e3")])]))
        .await;
    assert_eq!(
        scalar(
            &database,
            "SELECT typeof(n) || n || typeof(r) || r FROM codes"
        )
        .await,
        "integer7real1000.0"
    );
    rig.apply_outcome(1, identity(vec![update(0, &[(5, "007")])]))
        .await;
    assert_eq!(
        scalar(&database, "SELECT typeof(free) || free FROM codes").await,
        "text007"
    );
    rig.close().await;
}

#[tokio::test]
async fn an_edit_never_replaces_another_row() {
    let database = Database::create().await;
    setup(
        &database,
        &[
            "CREATE TABLE users (id INTEGER PRIMARY KEY, \
             email TEXT UNIQUE ON CONFLICT REPLACE, note TEXT)",
            "INSERT INTO users VALUES (1, 'a', 'keep me'), (2, 'b', 'two')",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database, false).await;
    rig.open_ok(1, connection, "main", "users").await;

    let updated = rig
        .apply_outcome(1, identity(vec![update(1, &[(1, "a")])]))
        .await;
    let inserted = rig
        .apply_outcome(1, identity(vec![insert(&[(1, "a")])]))
        .await;

    for outcome in [updated, inserted] {
        assert!(
            matches!(
                outcome,
                ApplyOutcome::RolledBack {
                    reason: ChangeRejection::Database(_),
                    ..
                }
            ),
            "{outcome:?}"
        );
    }
    assert_eq!(
        scalar(&database, "SELECT group_concat(id || note) FROM users").await,
        "1keep me,2two"
    );
    rig.close().await;
}

#[tokio::test]
async fn matches_ignore_the_collation_that_would_call_different_texts_equal() {
    let database = Database::create().await;
    setup(
        &database,
        &[
            "CREATE TABLE people (id INTEGER PRIMARY KEY, name TEXT COLLATE NOCASE, \
             tag TEXT COLLATE RTRIM)",
            "INSERT INTO people VALUES (1, 'bob', 'x')",
            "CREATE TABLE codes (code TEXT COLLATE NOCASE NOT NULL, v TEXT)",
            "CREATE UNIQUE INDEX codes_code ON codes (code COLLATE BINARY)",
            "INSERT INTO codes VALUES ('abc', 'lower'), ('ABC', 'upper'), ('Abc', 'mixed')",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database, false).await;

    rig.open_ok(1, connection, "main", "people").await;
    setup(&database, &["UPDATE people SET name = 'BOB'"]).await;
    let name = rig
        .apply_outcome(1, identity(vec![update(0, &[(1, "alice")])]))
        .await;
    setup(&database, &["UPDATE people SET name = 'bob', tag = 'x  '"]).await;
    let tag = rig
        .apply_outcome(1, identity(vec![update(0, &[(2, "y")])]))
        .await;
    for outcome in [name, tag] {
        assert!(
            matches!(
                outcome,
                ApplyOutcome::RolledBack {
                    reason: ChangeRejection::Conflict { matched: 0 },
                    ..
                }
            ),
            "{outcome:?}"
        );
    }

    let driver = database.driver().await;
    let shape = describe(driver.as_ref(), "codes").await;
    let paged = browse_all(driver.as_ref(), &shape, 1).await;
    assert_eq!(paged.len(), 3, "{paged:?}");
    let codes = rig.open_ok(2, connection, "main", "codes").await;
    let rows = rig.all_rows(codes.info.result, codes.rows).await;
    let lower = rows
        .iter()
        .position(|row| row[0] == Value::Text("abc".into()))
        .unwrap() as u64;
    setup(&database, &["DELETE FROM codes WHERE v = 'lower'"]).await;
    let gone = rig.apply_outcome(2, identity(vec![delete(lower)])).await;
    assert!(matches!(gone, ApplyOutcome::RolledBack { .. }), "{gone:?}");
    assert_eq!(scalar(&database, "SELECT count(*) FROM codes").await, "2");
    rig.close().await;
}

#[tokio::test]
async fn a_column_renamed_while_browsing_is_an_error_not_its_name_as_data() {
    let database = Database::create().await;
    setup(
        &database,
        &[
            "CREATE TABLE renamed (id INTEGER PRIMARY KEY, label TEXT)",
            "INSERT INTO renamed VALUES (1, 'one')",
        ],
    )
    .await;
    let driver = database.driver().await;
    let shape = describe(driver.as_ref(), "renamed").await;
    setup(
        &database,
        &["ALTER TABLE renamed RENAME COLUMN label TO title"],
    )
    .await;

    let page = driver
        .fetch_browse_page(&shape, &PageCursor::Start, 10)
        .await;

    assert!(page.is_err(), "{page:?}");
}

#[tokio::test]
async fn a_delete_is_refused_when_any_loaded_value_changed() {
    let database = Database::create().await;
    setup(
        &database,
        &[
            "CREATE TABLE notes (id INTEGER PRIMARY KEY, title TEXT, size REAL)",
            "INSERT INTO notes VALUES (1, 'a', 1.5), (2, 'b', NULL)",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database, false).await;
    rig.open_ok(1, connection, "main", "notes").await;
    setup(
        &database,
        &[
            "UPDATE notes SET title = 'A' WHERE id = 1",
            "UPDATE notes SET size = 0 WHERE id = 2",
        ],
    )
    .await;

    for row in [0, 1] {
        let outcome = rig.apply_outcome(1, identity(vec![delete(row)])).await;
        assert!(
            matches!(
                outcome,
                ApplyOutcome::RolledBack {
                    reason: ChangeRejection::Conflict { matched: 0 },
                    ..
                }
            ),
            "{row}: {outcome:?}"
        );
    }
    assert_eq!(scalar(&database, "SELECT count(*) FROM notes").await, "2");
    rig.close().await;
}

#[tokio::test]
async fn an_unchanged_row_of_every_type_deletes() {
    let database = Database::create().await;
    setup(
        &database,
        &[
            "CREATE TABLE every (id INTEGER PRIMARY KEY, i INTEGER, r REAL, n NUMERIC, t TEXT, \
             b BLOB, free, flag BOOLEAN, at DATETIME, doc JSON, big TEXT, \
             double INTEGER AS (id * 2))",
            "INSERT INTO every (id, i, r, n, t, b, free, flag, at, doc, big) VALUES \
             (1, -9223372036854775808, 0.1, '12.50', 'q''x', x'00ff', 7, 1, \
             '2026-01-02 03:04:05', '{\"a\": 1}', replace(hex(zeroblob(1000000)), '0', 'y'))",
            "INSERT INTO every (id, r, free, t) VALUES (2, 9e999, x'41', CAST(x'80ff' AS TEXT))",
            "INSERT INTO every (id) VALUES (3)",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database, false).await;
    rig.open_ok(1, connection, "main", "every").await;

    let outcome = rig
        .apply_outcome(1, identity(vec![delete(0), delete(1), delete(2)]))
        .await;

    assert!(
        matches!(outcome, ApplyOutcome::Applied { .. }),
        "{outcome:?}"
    );
    assert_eq!(scalar(&database, "SELECT count(*) FROM every").await, "0");
    rig.close().await;
}
