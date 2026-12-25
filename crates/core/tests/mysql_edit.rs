#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used)]

//! Table browse and row editing on MySQL (docs/PROJECT.md 13.11 steps 2 to 4).

mod support;

use dbased_commands::{
    ApplyOutcome, BrowseEnd, BrowseReadOnly, ChangeRejection, ColumnReadOnly, ConnectionId,
    EditValue, ErrorKind, RowIdentity, ServerKind, TlsMode, Value,
};
use dbased_core::browse::{PageCursor, ShapeIdentity, TableShape};
use dbased_core::drivers::mysql::MysqlDriver;
use dbased_core::{Driver, DriverFactory, TableRef};
use sqlx::{Connection as _, Row as _};
use support::browse::{all_columns, delete, failure_kind, identity, insert, update};
use support::mysql::{PASSWORD, TestDatabase};
use support::rig::Rig;

async fn rig_for(database: &TestDatabase) -> (Rig, ConnectionId) {
    let mut rig = Rig::start().await;
    let tls = if database.has_tls {
        TlsMode::Require
    } else {
        TlsMode::Disable
    };
    let connection = rig
        .connect_server(
            ServerKind::MySql,
            database.server.port,
            "root",
            &database.name,
            PASSWORD,
            tls,
        )
        .await;
    (rig, connection)
}

async fn scalar(database: &TestDatabase, query: &str) -> String {
    let mut connection = database.connection().await;
    let row = sqlx::raw_sql(sqlx::AssertSqlSafe(query.to_owned()))
        .fetch_one(&mut connection)
        .await
        .unwrap();
    let bytes = row.try_get_unchecked::<Option<&[u8]>, _>(0).unwrap();
    connection.close().await.ok();
    bytes.map_or_else(
        || "NULL".to_owned(),
        |bytes| String::from_utf8_lossy(bytes).into_owned(),
    )
}

/// Every cell of a table as the server sends it, for before and after comparisons.
async fn dump(database: &TestDatabase, table: &str) -> Vec<Vec<Option<Vec<u8>>>> {
    let mut connection = database.connection().await;
    let rows = sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "SELECT * FROM {table} ORDER BY 1"
    )))
    .fetch_all(&mut connection)
    .await
    .unwrap();
    connection.close().await.ok();
    rows.iter()
        .map(|row| {
            (0..row.len())
                .map(|index| {
                    row.try_get_unchecked::<Option<&[u8]>, _>(index)
                        .unwrap()
                        .map(<[u8]>::to_vec)
                })
                .collect()
        })
        .collect()
}

fn table(database: &TestDatabase, name: &str) -> TableRef {
    TableRef {
        schema: database.name.clone(),
        name: name.into(),
    }
}

async fn describe(driver: &dyn Driver, database: &TestDatabase, name: &str) -> TableShape {
    driver.describe_table(&table(database, name)).await.unwrap()
}

async fn browse_all(driver: &dyn Driver, shape: &TableShape, portion: u64) -> Vec<Vec<Value>> {
    let mut cursor = PageCursor::Start;
    let mut rows = Vec::new();
    for _ in 0..100 {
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
    panic!("the table never ended: {rows:?}");
}

async fn items_table(database: &TestDatabase) {
    database
        .setup(&[
            "CREATE TABLE items (id INT PRIMARY KEY, name VARCHAR(50), qty INT)",
            "INSERT INTO items VALUES (1, 'one', 10), (2, 'two', 20), (3, 'three', 30)",
        ])
        .await;
}

async fn adhoc_rows(driver: &dyn Driver, sql: &str) -> Vec<Vec<Value>> {
    let mut session = driver.open_session().await.unwrap();
    let result = support::run(&mut session, sql).await;
    assert!(result.outcome.server_error.is_none(), "{sql}");
    session.close().await;
    result.rows
}

#[tokio::test]
async fn identity_prefers_the_primary_key_then_the_smallest_unique_index() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE pk_only (id INT PRIMARY KEY, v TEXT)",
            "CREATE TABLE composite (a INT, b INT, v TEXT, PRIMARY KEY (b, a))",
            "CREATE TABLE pk_and_unique (id INT PRIMARY KEY, code VARCHAR(10) NOT NULL UNIQUE)",
            "CREATE TABLE uniques (a INT NOT NULL, b INT NOT NULL, c INT NOT NULL, \
               UNIQUE KEY ab (a, b), UNIQUE KEY c_key (c), UNIQUE KEY bc (b, c))",
            "CREATE TABLE tie (x INT NOT NULL, y INT NOT NULL, \
               UNIQUE KEY z_idx (x), UNIQUE KEY a_idx (y))",
            "CREATE TABLE nullable_unique (a INT UNIQUE, b TEXT)",
            "CREATE TABLE functional (a VARCHAR(10) NOT NULL, UNIQUE KEY lower_a ((lower(a))))",
            "CREATE TABLE prefix (a VARCHAR(100) NOT NULL, UNIQUE KEY a_prefix (a(10)))",
            "CREATE TABLE keyless (v INT)",
        ])
        .await;
    let driver = MysqlDriver::connect(database.config()).await.unwrap();
    let identity_of = |name: &'static str| {
        let (driver, database) = (&driver, &database);
        async move { describe(driver.as_ref(), database, name).await.identity }
    };

    assert_eq!(
        identity_of("pk_only").await,
        ShapeIdentity::PrimaryKey { columns: vec![0] }
    );
    assert_eq!(
        identity_of("composite").await,
        ShapeIdentity::PrimaryKey {
            columns: vec![1, 0]
        }
    );
    assert_eq!(
        identity_of("pk_and_unique").await,
        ShapeIdentity::PrimaryKey { columns: vec![0] }
    );
    assert_eq!(
        identity_of("uniques").await,
        ShapeIdentity::UniqueIndex {
            name: "c_key".into(),
            columns: vec![2]
        }
    );
    assert_eq!(
        identity_of("tie").await,
        ShapeIdentity::UniqueIndex {
            name: "a_idx".into(),
            columns: vec![1]
        }
    );
    for name in ["nullable_unique", "functional", "keyless"] {
        assert_eq!(identity_of(name).await, ShapeIdentity::None, "{name}");
    }
    assert_eq!(
        identity_of("prefix").await,
        ShapeIdentity::UniqueIndex {
            name: "a_prefix".into(),
            columns: vec![0]
        }
    );
}

#[tokio::test]
async fn views_and_special_columns_are_flagged() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE flags (id INT AUTO_INCREMENT PRIMARY KEY, doubled INT AS (LENGTH(bare)) VIRTUAL, \
               tripled INT AS (LENGTH(bare) * 3) STORED, payload BLOB, bits BIT(4), fixed BINARY(16), \
               shape POINT, plain VARCHAR(10) DEFAULT 'x', bare TEXT)",
            "CREATE VIEW flags_view AS SELECT id, plain FROM flags",
        ])
        .await;
    let driver = MysqlDriver::connect(database.config()).await.unwrap();

    let flags = describe(driver.as_ref(), &database, "flags").await;
    let view = describe(driver.as_ref(), &database, "flags_view").await;

    let read_only: Vec<Option<ColumnReadOnly>> = flags
        .columns
        .iter()
        .map(|column| column.read_only)
        .collect();
    assert_eq!(
        read_only,
        [
            None,
            Some(ColumnReadOnly::Generated),
            Some(ColumnReadOnly::Generated),
            Some(ColumnReadOnly::Binary),
            Some(ColumnReadOnly::Binary),
            Some(ColumnReadOnly::Binary),
            Some(ColumnReadOnly::Unsupported),
            None,
            None
        ]
    );
    let has_default: Vec<bool> = flags
        .columns
        .iter()
        .map(|column| column.has_default)
        .collect();
    assert!(has_default[0], "auto_increment");
    assert!(has_default[7], "explicit default");
    assert!(!has_default[8]);
    assert_eq!(view.read_only, Some(BrowseReadOnly::View));
    assert_eq!(view.identity, ShapeIdentity::None);
    assert!(!flags.columns[0].nullable);
}

#[tokio::test]
async fn keyset_paging_returns_every_row_once_in_order() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE grid (region VARCHAR(10) NOT NULL, n INT NOT NULL, label VARCHAR(20), \
               PRIMARY KEY (region, n))",
            "INSERT INTO grid SELECT r.region, g.n, CONCAT(r.region, g.n) FROM \
               (SELECT 'b' AS region UNION ALL SELECT 'a' UNION ALL SELECT 'c' UNION ALL SELECT 'a b') r \
               CROSS JOIN (SELECT 1 AS n UNION ALL SELECT 2 UNION ALL SELECT 3 UNION ALL SELECT 4 \
               UNION ALL SELECT 5 UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8 \
               UNION ALL SELECT 9 UNION ALL SELECT 10 UNION ALL SELECT 11 UNION ALL SELECT 12 \
               UNION ALL SELECT 13) g",
            "CREATE TABLE heap (v INT)",
            "INSERT INTO heap VALUES (1),(2),(3),(4),(5),(6),(7)",
        ])
        .await;
    let driver = MysqlDriver::connect(database.config()).await.unwrap();

    let grid = describe(driver.as_ref(), &database, "grid").await;
    let rows = browse_all(driver.as_ref(), &grid, 5).await;
    let expected = adhoc_rows(
        driver.as_ref(),
        "SELECT region, n, label FROM grid ORDER BY region, n",
    )
    .await;
    let heap = describe(driver.as_ref(), &database, "heap").await;
    let heap_rows = browse_all(driver.as_ref(), &heap, 3).await;

    assert_eq!(rows.len(), 52);
    assert_eq!(rows, expected);
    assert_eq!(heap_rows.len(), 7);
    let first = driver
        .fetch_browse_page(&heap, &PageCursor::Start, 3)
        .await
        .unwrap();
    assert_eq!(first.next, PageCursor::Offset(3));
}

#[tokio::test]
async fn big_integer_keys_page_correctly_above_two_to_the_53() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE signed_keys (id BIGINT PRIMARY KEY, v INT)",
            "INSERT INTO signed_keys VALUES (9007199254740991, 1), (9007199254740992, 2), \
               (9007199254740993, 3), (9007199254740994, 4), (9007199254740995, 5), \
               (9223372036854775807, 6)",
            "CREATE TABLE unsigned_keys (id BIGINT UNSIGNED PRIMARY KEY, v INT)",
            "INSERT INTO unsigned_keys VALUES (9223372036854775807, 1), (9223372036854775808, 2), \
               (18446744073709551614, 3), (18446744073709551615, 4)",
        ])
        .await;
    let driver = MysqlDriver::connect(database.config()).await.unwrap();

    let signed = describe(driver.as_ref(), &database, "signed_keys").await;
    let unsigned = describe(driver.as_ref(), &database, "unsigned_keys").await;
    let signed_rows = browse_all(driver.as_ref(), &signed, 2).await;
    let unsigned_rows = browse_all(driver.as_ref(), &unsigned, 1).await;

    let ids: Vec<&Value> = signed_rows.iter().map(|row| &row[0]).collect();
    assert_eq!(
        ids,
        [
            &Value::Int(9_007_199_254_740_991),
            &Value::Int(9_007_199_254_740_992),
            &Value::Int(9_007_199_254_740_993),
            &Value::Int(9_007_199_254_740_994),
            &Value::Int(9_007_199_254_740_995),
            &Value::Int(i64::MAX)
        ]
    );
    let unsigned_ids: Vec<&Value> = unsigned_rows.iter().map(|row| &row[0]).collect();
    assert_eq!(
        unsigned_ids,
        [
            &Value::Int(i64::MAX),
            &Value::Unknown("9223372036854775808".into()),
            &Value::Unknown("18446744073709551614".into()),
            &Value::Unknown("18446744073709551615".into())
        ]
    );
}

#[tokio::test]
async fn unsigned_keys_above_the_signed_range_are_edited_exactly() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE unsigned_keys (id BIGINT UNSIGNED PRIMARY KEY, v INT)",
            "INSERT INTO unsigned_keys VALUES (9223372036854775807, 1), (9223372036854775808, 2), \
               (18446744073709551614, 3), (18446744073709551615, 4)",
        ])
        .await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, &database.name, "unsigned_keys")
        .await;

    let outcome = rig
        .apply_outcome(
            1,
            identity(vec![
                update(1, &[(1, "20")]),
                update(2, &[(1, "30")]),
                update(3, &[(1, "40")]),
            ]),
        )
        .await;

    assert!(
        matches!(outcome, ApplyOutcome::Applied { counts, .. } if counts.updated == 3),
        "{outcome:?}"
    );
    assert_eq!(
        scalar(
            &database,
            "SELECT GROUP_CONCAT(v ORDER BY id) FROM unsigned_keys"
        )
        .await,
        "1,20,30,40"
    );
    rig.close().await;
}

const MATRIX_TABLE: &str = "CREATE TABLE matrix (id INT PRIMARY KEY, \
    flag TINYINT(1), tiny TINYINT, small SMALLINT UNSIGNED, med MEDIUMINT, i INT, big BIGINT, \
    ubig BIGINT UNSIGNED, dec_col DECIMAL(20,6), flt FLOAT, dbl DOUBLE, yr YEAR, d DATE, \
    t TIME(3), dt DATETIME(6), ts TIMESTAMP NULL, ch CHAR(5), vc VARCHAR(20), tx TEXT, \
    mt MEDIUMTEXT, en ENUM('a','b'), st SET('x','y','z'), js JSON, bn BINARY(4), vb VARBINARY(8), \
    bl BLOB, bt BIT(5), shape POINT)";

async fn matrix_rows(database: &TestDatabase) {
    database
        .setup(&[
            MATRIX_TABLE,
            "INSERT INTO matrix VALUES (1, 1, -5, 65535, -8388608, 2147483647, \
               9007199254740993, 18446744073709551615, 12345678901234.123456, 1.1, 0.1, 2024, \
               '2024-03-05', '10:20:30.250', '2024-03-05 10:20:30.123456', '2024-03-05 10:20:30', \
               'ab', 'caf\u{e9} \u{6f22}', 'line one\nline two \\\\ \\'', 'medium', 'b', 'x,z', \
               '{\"a\":  [1,2]}', 'abcd', 'xy', 'blob', b'10110', ST_GeomFromText('POINT(1 2)'))",
            "INSERT INTO matrix (id, flag, tiny, big, dbl, flt) VALUES \
               (2, 5, -128, -9223372036854775808, 1e300, -0.0)",
            "INSERT INTO matrix (id) VALUES (3)",
            "INSERT INTO matrix (id, vc, ch, tx, dec_col, t, dt) VALUES \
               (4, 'trailing  ', '', '', 0.000001, '-838:59:59.000', '1000-01-01 00:00:00')",
            "SET SESSION sql_mode = ''",
            "INSERT INTO matrix (id, d, dt, ts) VALUES (5, '0000-00-00', '0000-00-00 00:00:00', '0000-00-00 00:00:00')",
        ])
        .await;
}

#[tokio::test]
async fn browse_values_equal_ad_hoc_values_over_the_type_matrix() {
    let database = TestDatabase::create().await;
    matrix_rows(&database).await;
    let driver = MysqlDriver::connect(database.config()).await.unwrap();
    let shape = describe(driver.as_ref(), &database, "matrix").await;

    let browsed = browse_all(driver.as_ref(), &shape, 2).await;

    let adhoc = adhoc_rows(driver.as_ref(), "SELECT * FROM matrix ORDER BY id").await;
    assert_eq!(browsed.len(), adhoc.len());
    for (row, (browsed, expected)) in browsed.iter().zip(&adhoc).enumerate() {
        for (column, (found, wanted)) in browsed.iter().zip(expected).enumerate() {
            // @NOTE: a browse reads a `FLOAT` widened to `DOUBLE`, so it shows more digits of
            // the same single precision number.
            if shape.columns[column].decode_type == "FLOAT"
                && let (Value::Float(found), Value::Float(wanted)) = (found, wanted)
            {
                assert_eq!(*found as f32, *wanted as f32, "row {row}");
                continue;
            }
            assert_eq!(
                found, wanted,
                "row {row}, column {} ({})",
                column, shape.columns[column].name
            );
        }
    }
}

#[tokio::test]
async fn open_more_and_close_serve_a_table_in_portions() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE big (id INT PRIMARY KEY, label VARCHAR(20))",
            "INSERT INTO big SELECT n, CONCAT('row ', n) FROM \
               (WITH RECURSIVE s(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < 450) SELECT n FROM s) t",
        ])
        .await;
    let (mut rig, connection) = rig_for(&database).await;

    let opened = rig.open_ok(1, connection, &database.name, "big").await;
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
    let database = TestDatabase::create().await;
    items_table(&database).await;
    let (mut rig, connection) = rig_for(&database).await;
    let opened = rig.open_ok(1, connection, &database.name, "items").await;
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
    let rows = rows.expect("reloaded");
    let loaded = rig.all_rows(opened.info.result, rows).await;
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
    let database = TestDatabase::create().await;
    items_table(&database).await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, &database.name, "items").await;
    let changes = identity(vec![
        insert(&[(0, "9"), (1, "o'neil\\x\nnext")]),
        update(0, &[(1, "uno")]),
        delete(1),
    ]);

    let sql = rig.preview_sql(1, changes).await;

    let schema = &database.name;
    assert_eq!(
        sql,
        format!(
            "-- literals assume default backslash escapes (no NO_BACKSLASH_ESCAPES)\n\
         BEGIN;\n\
             \n\
             -- expects 1 row\n\
             DELETE FROM `{schema}`.`items` WHERE `id` = CAST('2' AS SIGNED) AND CAST(`name` AS CHAR) COLLATE utf8mb4_0900_bin <=> CAST('two' AS CHAR) AND CAST(`qty` AS CHAR) COLLATE utf8mb4_0900_bin <=> CAST(CAST('20' AS SIGNED) AS CHAR);\n\
             \n\
             -- expects 1 row\n\
             UPDATE `{schema}`.`items` SET `name` = 'uno' WHERE `id` = CAST('1' AS SIGNED) \
             AND CAST(`name` AS CHAR) COLLATE utf8mb4_0900_bin <=> CAST('one' AS CHAR);\n\
             \n\
             -- expects 1 row\n\
             INSERT INTO `{schema}`.`items` (`id`, `name`) VALUES (CAST('9' AS SIGNED)?, 'o''neil\\\\x\nnext');\n\
             \n\
             COMMIT;"
        )
        .replace("CAST('9' AS SIGNED)?", "'9'")
    );
    // @NOTE: the preview text runs as it is, under the default sql_mode.
    let mut connection = database.connection().await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(&mut connection)
        .await
        .unwrap();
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
    let database = TestDatabase::create().await;
    items_table(&database).await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, &database.name, "items").await;
    database.setup(&["DELETE FROM items WHERE id = 2"]).await;
    let gone = rig
        .apply_outcome(1, identity(vec![update(0, &[(1, "uno")]), delete(1)]))
        .await;
    database
        .setup(&["UPDATE items SET name = 'changed' WHERE id = 1"])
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
async fn the_value_match_tells_case_and_trailing_spaces_apart() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE words (id INT PRIMARY KEY, w VARCHAR(20) COLLATE utf8mb4_0900_ai_ci, n INT)",
            "INSERT INTO words VALUES (1, 'abc', 0), (2, 'abc', 0), (3, 'abc', 0)",
        ])
        .await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, &database.name, "words").await;
    // @NOTE: equal under the column's own collation (case, accents) or under PAD SPACE rules; not
    // equal to what was loaded.
    database
        .setup(&["UPDATE words SET w = 'ABC' WHERE id = 1"])
        .await;
    database
        .setup(&["UPDATE words SET w = 'abc ' WHERE id = 2"])
        .await;
    database
        .setup(&["UPDATE words SET w = 'ábc' WHERE id = 3"])
        .await;

    for row in 0..3 {
        let outcome = rig
            .apply_outcome(1, identity(vec![update(row, &[(1, "mine"), (2, "1")])]))
            .await;
        assert_eq!(
            outcome,
            ApplyOutcome::RolledBack {
                change: Some(0),
                reason: ChangeRejection::Conflict { matched: 0 }
            },
            "row {row}"
        );
    }
    rig.close().await;
}

#[tokio::test]
async fn the_all_columns_key_refuses_rows_that_cannot_be_told_apart() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE twins (a INT, b VARCHAR(10))",
            "INSERT INTO twins VALUES (1, 'x'), (1, 'x'), (2, 'y')",
        ])
        .await;
    let (mut rig, connection) = rig_for(&database).await;
    let opened = rig.open_ok(1, connection, &database.name, "twins").await;
    assert_eq!(opened.info.identity, RowIdentity::None);

    let twin = rig.apply_outcome(1, all_columns(vec![delete(0)])).await;
    let single = rig
        .apply_outcome(1, all_columns(vec![update(2, &[(1, "z")])]))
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
async fn a_constraint_violation_reports_its_change() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE strict_items (id INT PRIMARY KEY, code VARCHAR(10) NOT NULL UNIQUE, \
               qty INT, tiny TINYINT, CHECK (qty >= 0))",
            "INSERT INTO strict_items VALUES (1, 'a', 1, 1), (2, 'b', 2, 2)",
        ])
        .await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, &database.name, "strict_items")
        .await;
    let rejection = |outcome: ApplyOutcome| match outcome {
        ApplyOutcome::RolledBack {
            change,
            reason: ChangeRejection::Database(error),
        } => (change, error.detail.unwrap_or_default()),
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
    let too_long = rig
        .apply_outcome(1, identity(vec![update(0, &[(1, "12345678901")])]))
        .await;
    let out_of_range = rig
        .apply_outcome(1, identity(vec![update(0, &[(3, "300")])]))
        .await;
    let not_null = rig
        .apply_outcome(1, identity(vec![insert(&[(0, "7")])]))
        .await;
    let bad_number = rig
        .apply_outcome(1, identity(vec![update(0, &[(2, "many")])]))
        .await;

    assert_eq!(
        rejection(duplicate),
        (Some(1), "MySQL error 1062".to_owned())
    );
    assert_eq!(rejection(check), (Some(0), "MySQL error 3819".to_owned()));
    assert_eq!(
        rejection(too_long),
        (Some(0), "MySQL error 1406".to_owned())
    );
    // @NOTE: rejected, not clipped to 127.
    assert_eq!(
        rejection(out_of_range),
        (Some(0), "MySQL error 1264".to_owned())
    );
    assert_eq!(
        rejection(not_null),
        (Some(0), "MySQL error 1364".to_owned())
    );
    assert_eq!(
        rejection(bad_number),
        (Some(0), "MySQL error 1366".to_owned())
    );
    assert_eq!(
        scalar(&database, "SELECT tiny FROM strict_items WHERE id = 1").await,
        "1"
    );
    assert_eq!(
        scalar(&database, "SELECT count(*) FROM strict_items").await,
        "2"
    );
    rig.close().await;
}

#[tokio::test]
async fn a_locked_row_fails_after_the_lock_timeout_and_the_apply_connection_is_not_pooled() {
    let database = TestDatabase::create().await;
    items_table(&database).await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, &database.name, "items").await;
    let mut holder = database.connection().await;
    sqlx::raw_sql("BEGIN").execute(&mut holder).await.unwrap();
    sqlx::raw_sql("SELECT * FROM items WHERE id = 1 FOR UPDATE")
        .execute(&mut holder)
        .await
        .unwrap();
    let started = std::time::Instant::now();

    let outcome = rig
        .apply_outcome(1, identity(vec![update(0, &[(1, "blocked")])]))
        .await;

    let elapsed = started.elapsed();
    sqlx::raw_sql("ROLLBACK")
        .execute(&mut holder)
        .await
        .unwrap();
    let ApplyOutcome::RolledBack {
        change: Some(0),
        reason: ChangeRejection::Database(error),
    } = outcome
    else {
        panic!("expected a lock timeout, got {outcome:?}");
    };
    assert_eq!(error.detail.as_deref(), Some("MySQL error 1205"));
    assert!(error.hint.is_some_and(|hint| hint.contains("editor tab")));
    assert!(
        elapsed.as_secs() >= 4 && elapsed.as_secs() < 15,
        "{elapsed:?}"
    );
    // @NOTE: no server connection of this database still carries the apply's sql_mode.
    let carrying = scalar(
        &database,
        &format!(
            "SELECT COUNT(*) FROM performance_schema.variables_by_thread v \
             JOIN performance_schema.threads t ON t.THREAD_ID = v.THREAD_ID \
             WHERE v.VARIABLE_NAME = 'sql_mode' AND v.VARIABLE_VALUE LIKE '%STRICT_ALL_TABLES%' \
             AND t.PROCESSLIST_DB = '{}'",
            database.name
        ),
    )
    .await;
    assert_eq!(carrying, "0");
    let retry = rig
        .apply_outcome(1, identity(vec![update(0, &[(1, "free")])]))
        .await;
    assert!(matches!(retry, ApplyOutcome::Applied { .. }), "{retry:?}");
    rig.close().await;
}

#[tokio::test]
async fn setting_a_value_to_itself_counts_one_row() {
    let database = TestDatabase::create().await;
    items_table(&database).await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, &database.name, "items").await;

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
async fn binary_keys_and_keyless_inserts_work() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE bin_keys (id BINARY(16) PRIMARY KEY, note VARCHAR(10))",
            "INSERT INTO bin_keys VALUES (UNHEX('00112233445566778899AABBCCDDEEFF'), 'a'), \
               (UNHEX('FFEEDDCCBBAA99887766554433221100'), 'b')",
            "CREATE TABLE defaults_only (id INT AUTO_INCREMENT PRIMARY KEY, v INT DEFAULT 7)",
        ])
        .await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, &database.name, "bin_keys").await;
    rig.open_ok(2, connection, &database.name, "defaults_only")
        .await;

    let by_key = rig
        .apply_outcome(1, identity(vec![update(1, &[(1, "bee")])]))
        .await;
    let defaults = rig
        .apply_outcome(2, identity(vec![insert(&[]), insert(&[])]))
        .await;

    assert!(matches!(by_key, ApplyOutcome::Applied { .. }), "{by_key:?}");
    assert!(
        matches!(defaults, ApplyOutcome::Applied { counts, .. } if counts.inserted == 2),
        "{defaults:?}"
    );
    assert_eq!(
        scalar(&database, "SELECT note FROM bin_keys WHERE note = 'bee'").await,
        "bee"
    );
    assert_eq!(
        scalar(&database, "SELECT GROUP_CONCAT(v) FROM defaults_only").await,
        "7,7"
    );
    // @NOTE: a default in an insert leaves the column out.
    let with_default = rig
        .apply_outcome(
            2,
            identity(vec![dbased_commands::RowChange::Insert {
                cells: vec![dbased_commands::CellEdit {
                    column: 1,
                    value: EditValue::Default,
                }],
            }]),
        )
        .await;
    assert!(
        matches!(with_default, ApplyOutcome::Applied { .. }),
        "{with_default:?}"
    );
    rig.close().await;
}

#[tokio::test]
async fn editing_every_type_to_its_own_text_leaves_the_stored_value_unchanged() {
    let database = TestDatabase::create().await;
    matrix_rows(&database).await;
    let (mut rig, connection) = rig_for(&database).await;
    let opened = rig.open_ok(1, connection, &database.name, "matrix").await;
    let editable: Vec<u32> = opened
        .info
        .columns
        .iter()
        .enumerate()
        .filter(|(index, column)| *index > 0 && column.read_only.is_none())
        .map(|(index, _)| u32::try_from(index).unwrap())
        .collect();
    let before = dump(&database, "matrix").await;

    // @NOTE: row 5 holds zero dates, which strict mode refuses to assign (docs/PROJECT.md 13.11).
    for (row, id) in [1, 2, 3, 4].into_iter().enumerate() {
        let mut cells = Vec::new();
        for column in &editable {
            let name = &opened.info.columns[*column as usize].meta.name;
            let rendered = scalar(
                &database,
                &format!("SELECT CAST(`{name}` AS CHAR) FROM matrix WHERE id = {id}"),
            )
            .await;
            let is_null = scalar(
                &database,
                &format!("SELECT `{name}` IS NULL FROM matrix WHERE id = {id}"),
            )
            .await
                == "1";
            let value = if is_null {
                EditValue::Null
            } else {
                EditValue::Text(rendered)
            };
            cells.push(dbased_commands::CellEdit {
                column: *column,
                value,
            });
        }
        let change = dbased_commands::RowChange::Update {
            row: row as u64,
            cells,
        };
        let outcome = rig.apply_outcome(1, identity(vec![change])).await;
        assert!(
            matches!(outcome, ApplyOutcome::Applied { counts, .. } if counts.updated == 1),
            "row {id}: {outcome:?}"
        );
    }

    assert_eq!(dump(&database, "matrix").await, before);
    rig.close().await;
}

#[tokio::test]
async fn a_disconnect_keeps_loaded_rows_and_fails_further_requests() {
    let database = TestDatabase::create().await;
    items_table(&database).await;
    let (mut rig, connection) = rig_for(&database).await;
    let opened = rig.open_ok(1, connection, &database.name, "items").await;
    let events = rig
        .ask(|request| dbased_commands::Command::Disconnect {
            request,
            id: connection,
        })
        .await;
    assert!(matches!(
        events.last(),
        Some(dbased_commands::Event::RequestCompleted { .. })
    ));

    assert_eq!(rig.rows(opened.info.result, 0, 10).await.len(), 3);
    assert_eq!(failure_kind(&rig.more(1).await), ErrorKind::Connection);
    rig.close().await;
}

#[tokio::test]
async fn tables_that_cannot_roll_back_are_read_only() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE plain (id INT PRIMARY KEY, v VARCHAR(20) NOT NULL UNIQUE) ENGINE=MyISAM",
            "INSERT INTO plain VALUES (1, 'a'), (2, 'b'), (3, 'c')",
            "CREATE TABLE part (id INT) ENGINE=MyISAM",
            "CREATE TABLE merged (id INT) ENGINE=MERGE UNION=(part)",
            "CREATE TABLE split (id INT PRIMARY KEY) PARTITION BY HASH (id) PARTITIONS 2",
        ])
        .await;
    let (mut rig, connection) = rig_for(&database).await;

    let merged = rig.open_ok(2, connection, &database.name, "merged").await;
    let split = rig.open_ok(3, connection, &database.name, "split").await;
    let opened = rig.open_ok(1, connection, &database.name, "plain").await;
    let refused = rig
        .apply(1, identity(vec![delete(0), update(1, &[(1, "c")])]))
        .await;

    assert_eq!(
        opened.info.read_only,
        Some(BrowseReadOnly::NonTransactional)
    );
    assert_eq!(
        merged.info.read_only,
        Some(BrowseReadOnly::NonTransactional)
    );
    assert_eq!(split.info.read_only, None, "partitioned InnoDB rolls back");
    assert_eq!(failure_kind(&refused), ErrorKind::InvalidChange);
    assert_eq!(scalar(&database, "SELECT COUNT(*) FROM plain").await, "3");
    rig.close().await;
}

#[tokio::test]
async fn float_keys_and_conflicts_compare_every_digit() {
    let database = TestDatabase::create().await;
    let (mut rig, connection) = rig_for(&database).await;
    let cases = [
        ("FLOAT", "16777216", "16777200"),
        ("FLOAT", "1.2345678", "1.2345700"),
        ("FLOAT(9,5)", "123.45678", "123.45679"),
    ];
    for (number, (column_type, target, neighbour)) in cases.iter().enumerate() {
        let table = format!("float_key_{number}");
        database
            .setup(&[
                &format!("CREATE TABLE {table} (k {column_type} PRIMARY KEY, v VARCHAR(9))"),
                &format!("INSERT INTO {table} VALUES ({target}, 'target'), ({neighbour}, 'other')"),
            ])
            .await;
        let opened = rig.open_ok(1, connection, &database.name, &table).await;
        let rows = rig.all_rows(opened.info.result, opened.rows).await;
        let target = rows
            .iter()
            .position(|row| row[1] == Value::Text("target".into()))
            .unwrap() as u64;

        let outcome = rig.apply_outcome(1, identity(vec![delete(target)])).await;

        assert!(
            matches!(outcome, ApplyOutcome::Applied { .. }),
            "{column_type}: {outcome:?}"
        );
        let left = scalar(&database, &format!("SELECT GROUP_CONCAT(v) FROM {table}")).await;
        assert_eq!(left, "other", "{column_type}");
    }

    database
        .setup(&[
            "CREATE TABLE measures (id INT PRIMARY KEY, f FLOAT)",
            "INSERT INTO measures VALUES (1, 16777216)",
        ])
        .await;
    rig.open_ok(2, connection, &database.name, "measures").await;
    database.setup(&["UPDATE measures SET f = 16777223"]).await;
    let outcome = rig
        .apply_outcome(2, identity(vec![update(0, &[(1, "5")])]))
        .await;
    assert_eq!(
        outcome,
        ApplyOutcome::RolledBack {
            change: Some(0),
            reason: ChangeRejection::Conflict { matched: 0 }
        }
    );
    rig.close().await;
}

#[tokio::test]
async fn a_lost_commit_answer_is_an_unknown_outcome_and_cannot_be_retried() {
    // @NOTE: without TLS, so the proxy can see the `COMMIT`.
    let database = TestDatabase::create_without_tls().await;
    database
        .setup(&["CREATE TABLE orders (id INT AUTO_INCREMENT PRIMARY KEY, item VARCHAR(20))"])
        .await;
    let port = support::commit_swallowing_proxy(database.server.port).await;
    let mut rig = Rig::start().await;
    let connection = rig
        .connect_server(
            ServerKind::MySql,
            port,
            "root",
            &database.name,
            PASSWORD,
            TlsMode::Disable,
        )
        .await;
    rig.open_ok(1, connection, &database.name, "orders").await;
    let change = identity(vec![insert(&[(1, "order A")])]);

    let outcome = rig.apply_outcome(1, change.clone()).await;
    let retry = rig.apply(1, change).await;

    assert!(
        matches!(outcome, ApplyOutcome::Unknown { .. }),
        "{outcome:?}"
    );
    assert_eq!(failure_kind(&retry), ErrorKind::StaleBrowse);
    assert_eq!(scalar(&database, "SELECT COUNT(*) FROM orders").await, "1");
    rig.close().await;
}

#[tokio::test]
async fn enum_and_set_keys_page_every_row_once() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE kinds (kind ENUM('z','m','a','q''x') NOT NULL, n INT NOT NULL, \
             PRIMARY KEY (kind, n))",
            "INSERT INTO kinds WITH RECURSIVE s(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM s \
             WHERE i < 150) SELECT k.k, i FROM s, (SELECT 'z' k UNION SELECT 'm' \
             UNION SELECT 'a' UNION SELECT 'q''x') k",
            "CREATE TABLE flags (flags SET('z','m','a') NOT NULL PRIMARY KEY)",
            "INSERT INTO flags VALUES (''), ('z'), ('m'), ('z,m'), ('a'), ('z,a'), ('m,a'), \
             ('z,m,a')",
        ])
        .await;
    let driver = MysqlDriver::connect(database.config()).await.unwrap();

    for (name, order, rows) in [("kinds", "kind, n", 600), ("flags", "flags", 8)] {
        let shape = describe(driver.as_ref(), &database, name).await;
        let paged = browse_all(driver.as_ref(), &shape, 7).await;
        let sql = format!("SELECT * FROM {name} ORDER BY {order}");
        assert_eq!(paged.len(), rows, "{name}");
        assert_eq!(paged, adhoc_rows(driver.as_ref(), &sql).await, "{name}");
    }
}

#[tokio::test]
async fn zerofill_bit_and_boolean_columns_match_what_was_loaded() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE odd (id INT PRIMARY KEY, z INT(6) ZEROFILL, \
             d DECIMAL(8,2) ZEROFILL, flag TINYINT(1))",
            "INSERT INTO odd VALUES (1, 7, 1.5, 1)",
            "CREATE TABLE bits (k BIT(8) PRIMARY KEY, v VARCHAR(9))",
            "INSERT INTO bits VALUES (b'101', 'five'), (49, 'ascii one'), (1, 'one')",
            "CREATE TABLE wide (k BIT(64) PRIMARY KEY, v VARCHAR(9))",
            "INSERT INTO wide VALUES (18446744073709551615, 'all'), (1, 'one')",
            "CREATE TABLE keyless (flag BIT(1), v VARCHAR(9))",
            "INSERT INTO keyless VALUES (b'1', 'one'), (b'0', 'zero')",
        ])
        .await;
    let (mut rig, connection) = rig_for(&database).await;

    rig.open_ok(1, connection, &database.name, "odd").await;
    for changes in [
        update(0, &[(1, "9"), (2, "2.25"), (3, "false")]),
        update(0, &[(1, "10"), (2, "3"), (3, "TRUE")]),
    ] {
        let outcome = rig.apply_outcome(1, identity(vec![changes])).await;
        assert!(
            matches!(outcome, ApplyOutcome::Applied { .. }),
            "{outcome:?}"
        );
    }
    assert_eq!(
        scalar(
            &database,
            "SELECT CONCAT_WS('|', z + 0, d + 0, flag) FROM odd"
        )
        .await,
        "10|3.00|1"
    );

    for (browse, table, column) in [(2, "bits", "five"), (3, "wide", "all")] {
        let opened = rig.open_ok(browse, connection, &database.name, table).await;
        let rows = rig.all_rows(opened.info.result, opened.rows).await;
        let target = rows
            .iter()
            .position(|row| row[1] == Value::Text(column.into()))
            .unwrap() as u64;
        let outcome = rig
            .apply_outcome(browse, identity(vec![delete(target)]))
            .await;
        assert!(
            matches!(outcome, ApplyOutcome::Applied { .. }),
            "{table}: {outcome:?}"
        );
        let left = format!("SELECT COUNT(*) FROM {table} WHERE v = '{column}'");
        assert_eq!(scalar(&database, &left).await, "0");
    }

    let opened = rig.open_ok(4, connection, &database.name, "keyless").await;
    let rows = rig.all_rows(opened.info.result, opened.rows).await;
    let target = rows
        .iter()
        .position(|row| row[1] == Value::Text("one".into()))
        .unwrap() as u64;
    let outcome = rig
        .apply_outcome(4, all_columns(vec![update(target, &[(1, "uno")])]))
        .await;
    assert!(
        matches!(outcome, ApplyOutcome::Applied { .. }),
        "{outcome:?}"
    );
    rig.close().await;
}

#[tokio::test]
async fn a_delete_is_refused_when_any_loaded_value_changed() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE notes (id INT PRIMARY KEY, title VARCHAR(20), ratio FLOAT, flag BIT(1))",
            "INSERT INTO notes VALUES (1, 'a', 1.000001, b'1'), (2, 'b', NULL, NULL), \
             (3, 'c', 1, b'0')",
        ])
        .await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, &database.name, "notes").await;
    database
        .setup(&[
            "UPDATE notes SET ratio = 1.000002 WHERE id = 1",
            "UPDATE notes SET flag = b'0' WHERE id = 2",
            "UPDATE notes SET title = 'C' WHERE id = 3",
        ])
        .await;

    for row in [0, 1, 2] {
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
    assert_eq!(scalar(&database, "SELECT COUNT(*) FROM notes").await, "3");
    rig.close().await;
}

#[tokio::test]
async fn an_unchanged_row_of_every_type_deletes() {
    let database = TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE every (id INT PRIMARY KEY, a TINYINT, b TINYINT(1), c SMALLINT UNSIGNED, \
             d MEDIUMINT, e BIGINT UNSIGNED, f DECIMAL(30,10), g FLOAT, h DOUBLE, i CHAR(5), \
             j VARCHAR(20), k TEXT, l LONGTEXT, m BINARY(4), n VARBINARY(9), o BLOB, p BIT(10), \
             q DATE, r DATETIME(6), s TIMESTAMP(3) NULL, t TIME(6), u YEAR, \
             v ENUM('x','Y'), w SET('a','b'), x JSON, y GEOMETRY, z POINT, \
             aa VARCHAR(9) CHARACTER SET latin1, ab INT(8) ZEROFILL, ac FLOAT ZEROFILL, \
             ad INT AS (id * 2) STORED, ae DECIMAL(8,3) UNSIGNED)",
            "INSERT INTO every (id, a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, p, q, r, s, t, \
             u, v, w, x, y, z, aa, ab, ac, ae) VALUES (1, -128, 5, 65535, -8388608, \
             18446744073709551615, 12345.0000000001, 0.1, 1e300, 'ab', 'x ', 'q''\\\\z', \
             REPEAT('long ', 500000), 'a', X'00FF', X'DEADBEEF', b'1010101010', '2026-01-02', \
             '2026-01-02 03:04:05.123456', '2026-01-02 03:04:05.5', '-838:59:59', 1901, 'Y', \
             'a,b', '{\"b\": 2, \"a\": [1.5, \"x\", null]}', \
             ST_GeomFromText('LINESTRING(0 0,1 1)'), ST_GeomFromText('POINT(1 2)', 4326), \
             'é', 7, 1.5, 2.5)",
            "INSERT INTO every (id) VALUES (2)",
            "SET SESSION sql_mode = ''",
            "INSERT INTO every (id, q, r, u) VALUES (3, '0000-00-00', '0000-00-00 00:00:00', 0)",
            "INSERT INTO every (id, q, r) VALUES (4, '2026-00-10', '2026-01-00 10:00:00')",
        ])
        .await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, &database.name, "every").await;

    for row in 0..4 {
        // Each apply reloads, so the next row is the first one.
        let outcome = rig.apply_outcome(1, identity(vec![delete(0)])).await;
        assert!(
            matches!(outcome, ApplyOutcome::Applied { .. }),
            "row {row}: {outcome:?}"
        );
    }
    assert_eq!(scalar(&database, "SELECT COUNT(*) FROM every").await, "0");
    rig.close().await;
}
