#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used)]

//! Table browse and row editing on Postgres through the Core service (docs/PROJECT.md 13.11
//! steps 2 to 4).

mod support;

use dbased_commands::{
    ApplyOutcome, BrowseEnd, BrowseId, BrowseReadOnly, CellEdit, ChangeCounts, ChangeRejection,
    Command, ConnectionId, ErrorKind, Event, RowChange, RowIdentity, ServerKind, TlsMode, Value,
};
use sqlx::Connection as _;
use support::browse::{all_columns, delete, failure_kind, identity, insert, text, update};
use support::rig::Rig;
use support::{PASSWORD, TestDatabase};

async fn rig_for(database: &TestDatabase) -> (Rig, ConnectionId) {
    let mut rig = Rig::start().await;
    let connection = rig
        .connect_server(
            ServerKind::Postgres,
            database.server.port,
            "postgres",
            &database.name,
            PASSWORD,
            TlsMode::Disable,
        )
        .await;
    (rig, connection)
}

async fn exec(database: &TestDatabase, statements: &[&str]) {
    let mut connection = database.connection().await;
    for statement in statements {
        sqlx::raw_sql(sqlx::AssertSqlSafe((*statement).to_owned()))
            .execute(&mut connection)
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"));
    }
    connection.close().await.ok();
}

async fn scalar(database: &TestDatabase, query: &str) -> String {
    let mut connection = database.connection().await;
    let value =
        sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(format!("SELECT ({query})::text")))
            .fetch_one(&mut connection)
            .await
            .unwrap();
    connection.close().await.ok();
    value
}

async fn items_table(database: &TestDatabase) {
    exec(
        database,
        &[
            "CREATE TABLE items (id int PRIMARY KEY, name text, qty int)",
            "INSERT INTO items VALUES (1, 'one', 10), (2, 'two', 20), (3, 'three', 30)",
        ],
    )
    .await;
}

#[tokio::test]
async fn open_more_and_close_serve_a_table_in_portions() {
    let database = TestDatabase::create().await;
    exec(
        &database,
        &[
            "CREATE TABLE big (id int PRIMARY KEY, label text)",
            "INSERT INTO big SELECT g, 'row ' || g FROM generate_series(1, 450) g",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database).await;

    let opened = rig.open_ok(1, connection, "public", "big").await;
    assert_eq!(opened.rows.count, 200);
    assert_eq!(opened.rows.end, BrowseEnd::MoreAvailable);
    assert_eq!(
        opened.info.identity,
        RowIdentity::PrimaryKey { columns: vec![0] }
    );
    assert_eq!(opened.info.read_only, None);
    let names: Vec<&str> = opened
        .info
        .columns
        .iter()
        .map(|column| column.meta.name.as_str())
        .collect();
    assert_eq!(names, ["id", "label"]);
    let window = rig.rows(opened.info.result, 198, 5).await;
    assert_eq!(window.len(), 2);
    assert_eq!(
        window[1],
        vec![Value::Int(200), Value::Text("row 200".into())]
    );

    let second = rig.more_ok(1).await;
    assert_eq!((second.count, second.end), (400, BrowseEnd::MoreAvailable));
    let third = rig.more_ok(1).await;
    assert_eq!((third.count, third.end), (450, BrowseEnd::EndOfTable));
    // @NOTE: at the end, asking for more is not an error and loads nothing.
    let again = rig.more_ok(1).await;
    assert_eq!((again.count, again.end), (450, BrowseEnd::EndOfTable));
    let last = rig.rows(opened.info.result, 449, 10).await;
    assert_eq!(
        last,
        vec![vec![Value::Int(450), Value::Text("row 450".into())]]
    );

    rig.link
        .commands
        .send(Command::CloseBrowse {
            browse: BrowseId(1),
        })
        .await
        .unwrap();
    assert_eq!(failure_kind(&rig.more(1).await), ErrorKind::UnknownBrowse);
    // @NOTE: closing an unknown browse is a no-op.
    rig.link
        .commands
        .send(Command::CloseBrowse {
            browse: BrowseId(77),
        })
        .await
        .unwrap();
    rig.close().await;
}

#[tokio::test]
async fn reopening_the_same_browse_replaces_it() {
    let database = TestDatabase::create().await;
    items_table(&database).await;
    let (mut rig, connection) = rig_for(&database).await;
    let first = rig.open_ok(1, connection, "public", "items").await;
    exec(&database, &["INSERT INTO items VALUES (4, 'four', 40)"]).await;

    let second = rig.open_ok(1, connection, "public", "items").await;

    assert_eq!(first.rows.count, 3);
    assert_eq!(second.rows.count, 4);
    assert_ne!(first.info.result, second.info.result);
    assert_eq!(rig.rows(second.info.result, 0, 10).await.len(), 4);
    rig.close().await;
}

#[tokio::test]
async fn a_view_is_read_only_and_a_missing_table_fails_the_request() {
    let database = TestDatabase::create().await;
    items_table(&database).await;
    exec(
        &database,
        &["CREATE VIEW cheap AS SELECT * FROM items WHERE qty < 25"],
    )
    .await;
    let (mut rig, connection) = rig_for(&database).await;

    let view = rig.open_ok(1, connection, "public", "cheap").await;
    let missing = rig.open(2, connection, "public", "nope").await;

    assert_eq!(view.info.read_only, Some(BrowseReadOnly::View));
    assert_eq!(view.rows.count, 2);
    assert_eq!(failure_kind(&missing), ErrorKind::Database);
    let changes = identity(vec![delete(0)]);
    assert_eq!(
        failure_kind(&rig.apply(1, changes).await),
        ErrorKind::InvalidChange
    );
    rig.close().await;
}

#[tokio::test]
async fn requests_fail_while_a_load_is_in_flight() {
    let database = TestDatabase::create().await;
    exec(
        &database,
        &[
            "CREATE TABLE big (id int PRIMARY KEY, label text)",
            "INSERT INTO big SELECT g, 'x' FROM generate_series(1, 300) g",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, "public", "big").await;
    // @NOTE: a lock held by someone else keeps the next portion waiting.
    let mut blocker = database.connection().await;
    sqlx::raw_sql("BEGIN; LOCK TABLE big IN ACCESS EXCLUSIVE MODE")
        .execute(&mut blocker)
        .await
        .unwrap();
    let pending = rig.request_id();
    rig.link
        .commands
        .send(Command::BrowseMore {
            request: pending,
            browse: BrowseId(1),
        })
        .await
        .unwrap();

    let more = rig.more(1).await;
    let preview = rig.preview(1, identity(vec![delete(0)])).await;
    let apply = rig.apply(1, identity(vec![delete(0)])).await;
    sqlx::raw_sql("ROLLBACK")
        .execute(&mut blocker)
        .await
        .unwrap();
    let events = rig.until_terminal(pending).await;

    assert_eq!(failure_kind(&more), ErrorKind::BrowseBusy);
    assert_eq!(failure_kind(&preview), ErrorKind::BrowseBusy);
    assert_eq!(failure_kind(&apply), ErrorKind::BrowseBusy);
    assert!(matches!(
        events.last(),
        Some(Event::BrowseRows { rows, .. }) if rows.count == 300
    ));
    rig.close().await;
}

#[tokio::test]
async fn invalid_change_sets_are_rejected_before_any_sql() {
    let database = TestDatabase::create().await;
    items_table(&database).await;
    exec(
        &database,
        &[
            "CREATE TABLE flags (id int GENERATED ALWAYS AS IDENTITY PRIMARY KEY, name text)",
            "INSERT INTO flags (name) VALUES ('a')",
            "CREATE TABLE heap (v int)",
            "INSERT INTO heap VALUES (1)",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, "public", "items").await;
    rig.open_ok(2, connection, "public", "flags").await;
    rig.open_ok(3, connection, "public", "heap").await;
    let default_in_update = RowChange::Update {
        row: 0,
        cells: vec![CellEdit {
            column: 1,
            value: dbased_commands::EditValue::Default,
        }],
    };
    let cases = [
        (1, identity(Vec::new())),
        (1, identity(vec![delete(3)])),
        (1, identity(vec![update(0, &[(1, "x")]), delete(0)])),
        (1, identity(vec![update(0, &[(9, "x")])])),
        (1, identity(vec![update(0, &[])])),
        (1, identity(vec![update(0, &[(1, "a"), (1, "b")])])),
        (1, identity(vec![insert(&[(1, "a"), (1, "b")])])),
        (1, identity(vec![default_in_update])),
        (1, all_columns(vec![delete(0)])),
        (2, identity(vec![update(0, &[(0, "5")])])),
        (3, identity(vec![delete(0)])),
    ];

    for (browse, changes) in cases {
        let previewed = rig.preview(browse, changes.clone()).await;
        let applied = rig.apply(browse, changes.clone()).await;
        assert_eq!(
            failure_kind(&previewed),
            ErrorKind::InvalidChange,
            "{changes:?}"
        );
        assert_eq!(
            failure_kind(&applied),
            ErrorKind::InvalidChange,
            "{changes:?}"
        );
    }
    assert_eq!(scalar(&database, "SELECT count(*) FROM items").await, "3");
    rig.close().await;
}

#[tokio::test]
async fn update_insert_and_delete_round_trip_with_a_reload() {
    let database = TestDatabase::create().await;
    items_table(&database).await;
    let (mut rig, connection) = rig_for(&database).await;
    let opened = rig.open_ok(1, connection, "public", "items").await;
    let changes = identity(vec![
        update(0, &[(1, "uno"), (2, "11")]),
        insert(&[(0, "4"), (1, "four")]),
        delete(2),
    ]);

    let outcome = rig.apply_outcome(1, changes).await;

    let ApplyOutcome::Applied {
        counts,
        rows,
        reload_error,
    } = outcome
    else {
        panic!("expected Applied, got {outcome:?}");
    };
    assert_eq!(
        counts,
        ChangeCounts {
            updated: 1,
            inserted: 1,
            deleted: 1
        }
    );
    assert_eq!(reload_error, None);
    let rows = rows.expect("the buffer was reloaded");
    assert_eq!((rows.count, rows.end), (3, BrowseEnd::EndOfTable));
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
async fn the_preview_is_valid_sql_in_execution_order() {
    let database = TestDatabase::create().await;
    items_table(&database).await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, "public", "items").await;
    let changes = identity(vec![
        insert(&[(0, "9"), (1, "o'neil\\x")]),
        update(0, &[(1, "uno")]),
        delete(1),
    ]);

    let sql = rig.preview_sql(1, changes).await;

    assert_eq!(
        sql,
        "BEGIN;\n\
         \n\
         -- expects 1 row\n\
         DELETE FROM \"public\".\"items\" WHERE \"id\" = CAST('2' AS integer) AND CAST(\"id\" AS text) COLLATE \"C\" IS NOT DISTINCT FROM CAST(CAST('2' AS integer) AS text) AND CAST(\"name\" AS text) COLLATE \"C\" IS NOT DISTINCT FROM CAST(CAST('two' AS text) AS text) AND CAST(\"qty\" AS text) COLLATE \"C\" IS NOT DISTINCT FROM CAST(CAST('20' AS integer) AS text);\n\
         \n\
         -- expects 1 row\n\
         UPDATE \"public\".\"items\" SET \"name\" = CAST('uno' AS text) WHERE \"id\" = CAST('1' AS integer) AND CAST(\"id\" AS text) COLLATE \"C\" IS NOT DISTINCT FROM CAST(CAST('1' AS integer) AS text) \
         AND CAST(\"name\" AS text) COLLATE \"C\" IS NOT DISTINCT FROM CAST(CAST('one' AS text) AS text);\n\
         \n\
         -- expects 1 row\n\
         INSERT INTO \"public\".\"items\" (\"id\", \"name\") VALUES (CAST('9' AS integer), CAST('o''neil\\x' AS text));\n\
         \n\
         COMMIT;"
    );
    // @NOTE: the previewed text runs as it is and does what the apply would do.
    let mut connection = database.connection().await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(&mut connection)
        .await
        .unwrap();
    assert_eq!(scalar(&database, "SELECT count(*) FROM items").await, "3");
    assert_eq!(
        scalar(&database, "SELECT name FROM items WHERE id = 1").await,
        "uno"
    );
    assert_eq!(
        scalar(&database, "SELECT name FROM items WHERE id = 9").await,
        "o'neil\\x"
    );
    rig.close().await;
}

#[tokio::test]
async fn a_row_deleted_elsewhere_rolls_everything_back() {
    let database = TestDatabase::create().await;
    items_table(&database).await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, "public", "items").await;
    exec(&database, &["DELETE FROM items WHERE id = 2"]).await;
    let changes = identity(vec![update(0, &[(1, "uno")]), delete(1)]);

    let outcome = rig.apply_outcome(1, changes).await;

    // @NOTE: the delete runs first, so it is the change that fails; its index is the one sent.
    assert_eq!(
        outcome,
        ApplyOutcome::RolledBack {
            change: Some(1),
            reason: ChangeRejection::Conflict { matched: 0 }
        }
    );
    assert_eq!(
        scalar(&database, "SELECT name FROM items WHERE id = 1").await,
        "one"
    );
    rig.close().await;
}

#[tokio::test]
async fn an_edited_column_changed_elsewhere_is_a_conflict() {
    let database = TestDatabase::create().await;
    items_table(&database).await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, "public", "items").await;
    exec(
        &database,
        &["UPDATE items SET name = 'changed' WHERE id = 1"],
    )
    .await;

    let stale = rig
        .apply_outcome(1, identity(vec![update(0, &[(1, "mine")])]))
        .await;
    // @NOTE: a column the user did not edit may change without a conflict.
    let other_column = rig
        .apply_outcome(1, identity(vec![update(0, &[(2, "99")])]))
        .await;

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
async fn the_all_columns_key_refuses_rows_that_cannot_be_told_apart() {
    let database = TestDatabase::create().await;
    exec(
        &database,
        &[
            "CREATE TABLE twins (a int, b text)",
            "INSERT INTO twins VALUES (1, 'x'), (1, 'x'), (2, 'y')",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database).await;
    let opened = rig.open_ok(1, connection, "public", "twins").await;
    assert_eq!(opened.info.identity, RowIdentity::None);
    // @NOTE: Tier 2: nothing is accepted until the all-columns key is chosen.
    assert_eq!(
        failure_kind(&rig.apply(1, identity(vec![delete(0)])).await),
        ErrorKind::InvalidChange
    );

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
    assert_eq!(
        scalar(&database, "SELECT b FROM twins WHERE a = 2").await,
        "z"
    );
    rig.close().await;
}

#[tokio::test]
async fn a_constraint_violation_reports_its_change() {
    let database = TestDatabase::create().await;
    exec(
        &database,
        &[
            "CREATE TABLE strict_items (id int PRIMARY KEY, code varchar(10) NOT NULL UNIQUE, qty int CHECK (qty >= 0))",
            "INSERT INTO strict_items VALUES (1, 'a', 1), (2, 'b', 2)",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, "public", "strict_items").await;
    let sqlstate = |outcome: ApplyOutcome| match outcome {
        ApplyOutcome::RolledBack {
            change,
            reason: ChangeRejection::Database(error),
        } => (change, error.sqlstate),
        other => panic!("expected a database rejection, got {other:?}"),
    };

    // @NOTE: executed after the update, so its index (1) differs from its position in the run.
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
    let not_null = rig
        .apply_outcome(1, identity(vec![insert(&[(0, "7")])]))
        .await;
    let bad_number = rig
        .apply_outcome(1, identity(vec![update(0, &[(2, "many")])]))
        .await;

    assert_eq!(sqlstate(duplicate), (Some(1), "23505".to_owned()));
    assert_eq!(sqlstate(check), (Some(0), "23514".to_owned()));
    // @NOTE: the assignment rules of varchar(10) still apply: the value is refused, not cut.
    assert_eq!(sqlstate(too_long), (Some(0), "22001".to_owned()));
    assert_eq!(sqlstate(not_null), (Some(0), "23502".to_owned()));
    assert_eq!(sqlstate(bad_number), (Some(0), "22P02".to_owned()));
    assert_eq!(
        scalar(&database, "SELECT count(*) FROM strict_items").await,
        "2"
    );
    rig.close().await;
}

#[tokio::test]
async fn a_locked_row_fails_after_the_lock_timeout_with_a_hint() {
    let database = TestDatabase::create().await;
    items_table(&database).await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, "public", "items").await;
    let mut holder = database.connection().await;
    sqlx::raw_sql("BEGIN; SELECT * FROM items WHERE id = 1 FOR UPDATE")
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
    assert_eq!(error.sqlstate, "55P03");
    assert!(error.hint.is_some_and(|hint| hint.contains("editor tab")));
    assert!(
        elapsed.as_secs() >= 4 && elapsed.as_secs() < 15,
        "{elapsed:?}"
    );
    // @NOTE: the browse is usable again, and the pool connection was not left in a transaction.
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
    rig.open_ok(1, connection, "public", "items").await;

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
async fn editing_every_type_to_its_own_text_leaves_the_stored_value_unchanged() {
    let database = TestDatabase::create().await;
    exec(
        &database,
        &[
            "CREATE TYPE mood AS ENUM ('sad', 'happy')",
            "CREATE TYPE pair AS (a int, b text)",
            "CREATE DOMAIN positive AS int CHECK (VALUE > 0)",
            "CREATE TABLE matrix (id int PRIMARY KEY, \
              num numeric, num_scaled numeric(10,2), tz timestamptz, ts timestamp, d date, t time, \
              tt timetz, iv interval, arr int4[], texts text[], j jsonb, js json, \
              u uuid, e mood, c pair, flag bool, f4 float4, f8 float8, i2 int2, i4 int4, i8 int8, \
              txt text, vc varchar(10), ch char(5), nm name, qc \"char\", money_col money, \
              inet_col inet, cidr_col cidr, mac macaddr, pt point, rng int4range, bits bit(3), \
              varbits varbit, o oid, dom positive, tsv tsvector, x xml)",
            "INSERT INTO matrix VALUES (1, \
              12345678901234567890.123456789, 12.50, '2024-03-05 10:20:30.5+02', \
              '2024-03-05 10:20:30.123456', '2024-03-05', '10:20:30.25', '10:20:30+02', \
              '1 day 2 hours', '{1,2,3}', '{\"a b\",\"c\"}', '{\"a\":  [1,2]}', '{\"a\":  [1,2]}', \
              '123e4567-e89b-12d3-a456-426614174000', 'happy', ROW(1,'x'), true, \
              1.1, 0.1, 7, -70000, 9007199254740993, E'line one\\nline two \\\\ é \\' end', \
              'abc', 'ab', 'nm', 'q', '$1,234.50', '192.168.1.5/24', '10.1.0.0/16', \
              '08:00:2b:01:02:03', '(1.5,2)', '[1,10)', B'101', B'10110', 42, 5, 'tagged', '<a>1</a>')",
            "INSERT INTO matrix (id, tz, ts, d, f4, f8, flag, o) VALUES (2, 'infinity', \
              '-infinity', 'infinity', 'NaN', 'Infinity', false, 4294967295)",
            "INSERT INTO matrix (id) VALUES (3)",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database).await;
    let opened = rig.open_ok(1, connection, "public", "matrix").await;
    let editable: Vec<u32> = opened
        .info
        .columns
        .iter()
        .enumerate()
        .filter(|(index, column)| *index > 0 && column.read_only.is_none())
        .map(|(index, _)| u32::try_from(index).unwrap())
        .collect();
    assert_eq!(editable.len(), opened.info.columns.len() - 1);
    let before = scalar(
        &database,
        "SELECT string_agg(m::text, E'\\n' ORDER BY id) FROM matrix m",
    )
    .await;

    // @NOTE: each row, every column set to the text the server rendered for it.
    for (row, id) in [1, 2, 3].into_iter().enumerate() {
        let mut cells = Vec::new();
        for column in &editable {
            let name = &opened.info.columns[*column as usize].meta.name;
            let rendered = sqlx_text(
                &database,
                &format!("SELECT \"{name}\"::text FROM matrix WHERE id = {id}"),
            )
            .await;
            let value = match rendered {
                Some(rendered) => text(&rendered),
                None => dbased_commands::EditValue::Null,
            };
            cells.push(CellEdit {
                column: *column,
                value,
            });
        }
        let change = RowChange::Update {
            row: row as u64,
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
        "SELECT string_agg(m::text, E'\\n' ORDER BY id) FROM matrix m",
    )
    .await;
    assert_eq!(after, before);
    rig.close().await;
}

async fn sqlx_text(database: &TestDatabase, query: &str) -> Option<String> {
    let mut connection = database.connection().await;
    let value = sqlx::query_scalar::<_, Option<String>>(sqlx::AssertSqlSafe(query.to_owned()))
        .fetch_one(&mut connection)
        .await
        .unwrap();
    connection.close().await.ok();
    value
}

#[tokio::test]
async fn bpchar_and_timestamp_keys_match_exactly() {
    let database = TestDatabase::create().await;
    exec(
        &database,
        &[
            "CREATE TABLE padded (code char(5) PRIMARY KEY, stamp timestamptz, note text)",
            "INSERT INTO padded VALUES ('ab', '2024-03-05 10:20:30.123456+00', 'n'), ('cd', now(), 'm')",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database).await;
    let opened = rig.open_ok(1, connection, "public", "padded").await;
    assert_eq!(opened.rows.count, 2);

    let outcome = rig
        .apply_outcome(1, identity(vec![update(0, &[(2, "changed")])]))
        .await;
    let by_stamp = rig
        .apply_outcome(
            1,
            identity(vec![update(0, &[(1, "2024-03-05 10:20:30.123456+00")])]),
        )
        .await;

    assert!(
        matches!(outcome, ApplyOutcome::Applied { .. }),
        "{outcome:?}"
    );
    assert!(
        matches!(by_stamp, ApplyOutcome::Applied { .. }),
        "{by_stamp:?}"
    );
    assert_eq!(
        scalar(&database, "SELECT note FROM padded WHERE code = 'ab'").await,
        "changed"
    );
    rig.close().await;
}

#[tokio::test]
async fn a_disconnect_keeps_loaded_rows_and_fails_further_requests() {
    let database = TestDatabase::create().await;
    items_table(&database).await;
    let (mut rig, connection) = rig_for(&database).await;
    let opened = rig.open_ok(1, connection, "public", "items").await;

    let events = rig
        .ask(|request| Command::Disconnect {
            request,
            id: connection,
        })
        .await;
    assert!(
        matches!(events.last(), Some(Event::RequestCompleted { .. })),
        "{events:?}"
    );

    assert_eq!(rig.rows(opened.info.result, 0, 10).await.len(), 3);
    assert_eq!(failure_kind(&rig.more(1).await), ErrorKind::Connection);
    assert_eq!(
        failure_kind(&rig.apply(1, identity(vec![delete(0)])).await),
        ErrorKind::Connection
    );
    // @NOTE: preview needs no connection.
    assert!(
        rig.preview_sql(1, identity(vec![delete(0)]))
            .await
            .starts_with("BEGIN;")
    );
    let reopened = rig.open(2, connection, "public", "items").await;
    assert_eq!(failure_kind(&reopened), ErrorKind::Connection);
    rig.close().await;
}

#[tokio::test]
async fn deleting_the_connection_closes_its_browses() {
    let database = TestDatabase::create().await;
    items_table(&database).await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, "public", "items").await;

    let events = rig
        .ask(|request| Command::DeleteConnection {
            request,
            id: connection,
        })
        .await;

    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::BrowseClosed { browse } if *browse == BrowseId(1))),
        "{events:?}"
    );
    assert_eq!(failure_kind(&rig.more(1).await), ErrorKind::UnknownBrowse);
    rig.close().await;
}

#[tokio::test]
async fn a_lost_commit_answer_is_an_unknown_outcome_and_cannot_be_retried() {
    let database = TestDatabase::create().await;
    exec(
        &database,
        &["CREATE TABLE orders (id serial PRIMARY KEY, item text)"],
    )
    .await;
    let port = support::commit_swallowing_proxy(database.server.port).await;
    let mut rig = Rig::start().await;
    let connection = rig
        .connect_server(
            ServerKind::Postgres,
            port,
            "postgres",
            &database.name,
            PASSWORD,
            TlsMode::Disable,
        )
        .await;
    rig.open_ok(1, connection, "public", "orders").await;
    let change = identity(vec![insert(&[(1, "order A")])]);

    let outcome = rig.apply_outcome(1, change.clone()).await;
    let retry = rig.apply(1, change).await;

    assert!(
        matches!(outcome, ApplyOutcome::Unknown { .. }),
        "{outcome:?}"
    );
    assert_eq!(failure_kind(&retry), ErrorKind::StaleBrowse);
    assert_eq!(scalar(&database, "SELECT count(*) FROM orders").await, "1");
    rig.close().await;
}

#[tokio::test]
async fn a_value_too_long_for_a_domain_is_refused_not_cut() {
    let database = TestDatabase::create().await;
    exec(
        &database,
        &[
            "CREATE DOMAIN short AS varchar(5)",
            "CREATE DOMAIN nested AS short",
            "CREATE DOMAIN code AS char(3)",
            "CREATE DOMAIN bits AS bit(3)",
            "CREATE TABLE d (id int PRIMARY KEY, a short, b nested, c code, e bits)",
            "INSERT INTO d VALUES (1, 'x', 'x', 'x', '101')",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, "public", "d").await;

    for (column, typed) in [
        (1, "truncated"),
        (2, "truncated"),
        (3, "abcdef"),
        (4, "10111"),
    ] {
        let outcome = rig
            .apply_outcome(1, identity(vec![update(0, &[(column, typed)])]))
            .await;
        assert!(
            matches!(
                outcome,
                ApplyOutcome::RolledBack {
                    reason: ChangeRejection::Database(_),
                    ..
                }
            ),
            "column {column}: {outcome:?}"
        );
    }
    let fits = rig
        .apply_outcome(1, identity(vec![update(0, &[(2, "fits"), (4, "011")])]))
        .await;
    assert!(matches!(fits, ApplyOutcome::Applied { .. }), "{fits:?}");
    assert_eq!(
        scalar(&database, "SELECT concat_ws('|', a, b, c, e) FROM d").await,
        "x|fits|x  |011"
    );
    rig.close().await;
}

#[tokio::test]
async fn matches_ignore_a_nondeterministic_collation() {
    let database = TestDatabase::create().await;
    exec(
        &database,
        &[
            "CREATE COLLATION ci (provider = icu, locale = 'und-u-ks-level2', \
             deterministic = false)",
            "CREATE TABLE names (id int PRIMARY KEY, name text COLLATE ci)",
            "INSERT INTO names VALUES (1, 'bob')",
            "CREATE TABLE logins (login text COLLATE ci PRIMARY KEY, v text)",
            "INSERT INTO logins VALUES ('ann', 'old')",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, "public", "names").await;
    rig.open_ok(2, connection, "public", "logins").await;
    exec(
        &database,
        &[
            "UPDATE names SET name = 'BOB'",
            "DELETE FROM logins",
            "INSERT INTO logins VALUES ('ANN', 'someone else')",
        ],
    )
    .await;

    let value = rig
        .apply_outcome(1, identity(vec![update(0, &[(1, "alice")])]))
        .await;
    let key = rig.apply_outcome(2, identity(vec![delete(0)])).await;

    for outcome in [value, key] {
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
    assert_eq!(
        scalar(&database, "SELECT v FROM logins").await,
        "someone else"
    );
    rig.close().await;
}

#[tokio::test]
async fn an_edit_of_an_inherited_table_never_lands_on_another_table_s_row() {
    let database = TestDatabase::create().await;
    exec(
        &database,
        &[
            "CREATE TABLE parents (id int PRIMARY KEY, v text)",
            "CREATE TABLE children () INHERITS (parents)",
            "INSERT INTO parents VALUES (1, 'same')",
            "INSERT INTO children VALUES (1, 'same'), (2, 'child')",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database).await;
    let opened = rig.open_ok(1, connection, "public", "parents").await;
    assert_eq!(opened.info.identity, RowIdentity::None);
    let rows = rig.all_rows(opened.info.result, opened.rows).await;
    assert_eq!(rows.len(), 3, "{rows:?}");

    // The first row is the parent's own; another client deletes it.
    exec(&database, &["DELETE FROM ONLY parents"]).await;
    let gone = rig.apply_outcome(1, all_columns(vec![delete(0)])).await;
    assert!(
        matches!(
            gone,
            ApplyOutcome::RolledBack {
                reason: ChangeRejection::Conflict { matched: 0 },
                ..
            }
        ),
        "{gone:?}"
    );
    assert_eq!(
        scalar(&database, "SELECT count(*) FROM children").await,
        "2"
    );

    let child = rig
        .apply_outcome(1, all_columns(vec![update(2, &[(1, "edited")])]))
        .await;
    assert!(matches!(child, ApplyOutcome::Applied { .. }), "{child:?}");
    assert_eq!(
        scalar(&database, "SELECT v FROM children WHERE id = 2").await,
        "edited"
    );
    rig.close().await;
}

#[tokio::test]
async fn a_keyless_partitioned_table_pages_every_row_once() {
    let database = TestDatabase::create().await;
    exec(
        &database,
        &[
            "CREATE TABLE events (n int, p int) PARTITION BY LIST (p)",
            "CREATE TABLE events_0 PARTITION OF events FOR VALUES IN (0)",
            "CREATE TABLE events_1 PARTITION OF events FOR VALUES IN (1)",
            "CREATE TABLE events_2 PARTITION OF events FOR VALUES IN (2)",
            "INSERT INTO events SELECT g, g % 3 FROM generate_series(1, 3000) g",
            "ANALYZE events",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database).await;
    let mut opened = rig.open_ok(1, connection, "public", "events").await;
    while opened.rows.end == BrowseEnd::MoreAvailable {
        opened.rows = rig.more_ok(1).await;
    }

    let rows = rig.all_rows(opened.info.result, opened.rows).await;

    let distinct: std::collections::HashSet<String> =
        rows.iter().map(|row| format!("{:?}", row[0])).collect();
    assert_eq!((rows.len(), distinct.len()), (3000, 3000));
    rig.close().await;
}

#[tokio::test]
async fn a_delete_is_refused_when_any_loaded_value_changed() {
    let database = TestDatabase::create().await;
    exec(
        &database,
        &[
            "CREATE TABLE notes (id int PRIMARY KEY, title text, body json, seen boolean)",
            "INSERT INTO notes VALUES (1, 'a', '{\"a\": 1}', true), (2, 'b', NULL, NULL)",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, "public", "notes").await;
    exec(
        &database,
        &[
            "UPDATE notes SET body = '{\"a\":1}' WHERE id = 1",
            "UPDATE notes SET seen = false WHERE id = 2",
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
    let database = TestDatabase::create().await;
    exec(
        &database,
        &[
            "CREATE TYPE mood AS ENUM ('ok', 'meh')",
            "CREATE TYPE pair AS (a int, b text)",
            "CREATE DOMAIN short AS varchar(5)",
            "CREATE TABLE every (id int PRIMARY KEY, a smallint, b bigint, c real, \
             d double precision, e numeric(30,10), f boolean, g text, h char(5), i varchar(9), \
             j bytea, k uuid, l json, m jsonb, n timestamp, o timestamptz, p date, q time, \
             r timetz, s interval, t money, u inet, v macaddr, w bit(4), x varbit, y int[], \
             z text[], aa xml, ab point, ac box, ad polygon, ae circle, af int4range, \
             ag tsvector, ah mood, ai pair, aj short, ak oid, al \"char\", am name, an path, \
             ao lseg, ap line, aq pg_lsn, ar tsquery, au jsonb[], av point[], \
             aw int GENERATED ALWAYS AS (id * 2) STORED)",
            "INSERT INTO every VALUES (1, -5, 9223372036854775807, 0.1, 1e300, \
             12345.0000000001, true, repeat('long ', 500000), 'ab', 'x ', '\\x00ff', \
             '6f9619ff-8b86-d011-b42d-00c04fc964ff', '{\"b\": 2,  \"a\": 1}', '{\"a\": 1.50}', \
             '2026-01-02 03:04:05.123456', '2026-01-02 03:04:05+02', 'infinity', '23:59:59.999999', \
             '01:02:03+05:30', '1 year 2 mons -3 days 04:05:06.7', 12.34, '10.0.0.1/24', \
             '08:00:2b:01:02:03', B'1010', B'1', '{1,NULL,3}', '{\"a b\",NULL}', '<a> x </a>', \
             '(1.5,2)', '(1,1),(0,0)', '((0,0),(1,1),(1,0))', '<(0,0),2>', '[1,5)', \
             'a fat cat', 'meh', ROW(1, 'x y'), 'abc', 42, 'z', 'some_name', '[(0,0),(1,1)]', \
             '[(0,0),(1,1)]', '{1,-1,0}', '16/B374D848', 'fat & cat', \
             ARRAY['{\"a\":1}'::jsonb], ARRAY[point(1,2)])",
            "INSERT INTO every (id, c, d, e) VALUES (2, 'NaN', '-Infinity', 'NaN')",
            "INSERT INTO every (id) VALUES (3)",
        ],
    )
    .await;
    let (mut rig, connection) = rig_for(&database).await;
    rig.open_ok(1, connection, "public", "every").await;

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
