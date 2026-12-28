#![cfg(feature = "integration")]
#![allow(clippy::expect_used)]

//! Statements with parameters on a real Postgres (docs/PROJECT.md 29.2 and 29.8).

mod support;

use std::time::Duration;

use dbased_commands::{Parameter, ParameterKind, Value};
use dbased_core::drivers::postgres::PostgresDriver;
use dbased_core::{
    Driver, DriverFactory, Portion, Resume, RowSink, RowSinkMessage, Session, SessionHealth,
    SessionLimits, StatementStatus, UserSql,
};
use dbased_sql::Dialect;
use sqlx::{Connection as _, PgConnection};
use support::parameters::{Ran, done, list, null, of_kind, one, run_sql, run_values};
use support::{TestDatabase, run};
use tokio_util::sync::CancellationToken;

const DIALECT: Dialect = Dialect::Postgres;

async fn open(database: &TestDatabase) -> (Box<dyn Driver>, Box<dyn Session>) {
    let driver = PostgresDriver::connect(database.config())
        .await
        .expect("connects");
    let session = driver.open_session().await.expect("opens a session");
    (driver, session)
}

async fn setup(database: &TestDatabase, statements: &[&str]) {
    let mut connection = database.connection().await;
    for statement in statements {
        sqlx::raw_sql(sqlx::AssertSqlSafe((*statement).to_owned()))
            .execute(&mut connection)
            .await
            .expect("setup");
    }
    connection.close().await.ok();
}

async fn single(session: &mut Box<dyn Session>, sql: &str) -> Value {
    run(session, sql).await.rows.remove(0).remove(0)
}

async fn assert_nothing_left(session: &mut Box<dyn Session>) {
    let prepared = "SELECT count(*) FROM pg_prepared_statements";
    assert_eq!(single(session, prepared).await, Value::Int(0));
}

/// The statement as written and with the value must give the same headers and cells.
async fn assert_same(
    session: &mut Box<dyn Session>,
    written: &str,
    bound: &str,
    values: &[Parameter],
) {
    let expected = run(session, written).await;
    assert_eq!(expected.outcome.server_error, None, "{written}");
    let found = done(session, DIALECT, bound, values).await;
    assert_eq!(found.columns, expected.columns, "{written}");
    assert_eq!(found.rows, expected.rows, "{written}");
}

const TYPES: &[(&str, &str)] = &[
    ("int2", "-32768"),
    ("int4", "2147483647"),
    ("int8", "9007199254740993"),
    ("oid", "4294967295"),
    ("float4", "1.5"),
    ("float8", "0.1"),
    ("float8", "NaN"),
    ("float8", "-Infinity"),
    ("numeric", "123456789012345678901234567890.000000000100"),
    ("numeric", "NaN"),
    ("numeric(10,4)", "1.5"),
    ("money", "1234.5"),
    ("bool", "true"),
    ("text", "héllo 'x' \\ -- ;"),
    ("varchar(3)", "abcdef"),
    ("char(5)", "ab"),
    ("name", "somebody"),
    ("\"char\"", "x"),
    ("bytea", "\\xdeadbeef00"),
    ("date", "2024-03-05"),
    ("date", "05/03/2024"),
    ("time", "10:20:30.5"),
    ("timetz", "10:20:30+02"),
    ("timestamp", "2024-03-05 10:20:30.123456"),
    ("timestamptz", "2024-03-05 10:20:30+00"),
    ("timestamptz", "infinity"),
    ("interval", "1 year 2 mons 3 days 04:05:06"),
    ("uuid", "a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11"),
    ("json", "{\"a\": [1, 2]}"),
    ("jsonb", "{\"b\":1,\"a\":null}"),
    ("xml", "<a>1</a>"),
    ("inet", "10.0.0.1/24"),
    ("cidr", "10.1.0.0/16"),
    ("macaddr", "08:00:2b:01:02:03"),
    ("bit(4)", "1010"),
    ("varbit", "10101"),
    ("point", "(1,2)"),
    ("box", "(1,2),(3,4)"),
    ("int4[]", "{1,NULL,3}"),
    ("int4[]", "{{1,2},{3,4}}"),
    ("text[]", "{a,\"b c\",\"d\\\"e\",NULL,\"NULL\"}"),
    ("date[]", "{2024-03-05,2024-12-31}"),
    ("int4range", "[1,5)"),
    ("tstzrange", "[\"2024-03-05 10:00+00\",)"),
    ("int4multirange", "{[1,2),[4,6)}"),
    ("tsvector", "a fat cat"),
    ("regclass", "pg_class"),
    ("mood", "happy"),
    ("mood[]", "{sad,happy}"),
    ("pair", "(1,\"two words\")"),
    ("pair[]", "{\"(1,a)\",\"(2,)\"}"),
    ("posint", "7"),
];

const CUSTOM: &[&str] = &[
    "CREATE TYPE mood AS ENUM ('sad', 'happy')",
    "CREATE TYPE pair AS (n int, label text)",
    "CREATE DOMAIN posint AS int CHECK (VALUE > 0)",
];

fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

async fn assert_every_type(session: &mut Box<dyn Session>) {
    for (type_name, text) in TYPES {
        let written = format!("SELECT {}::{type_name} AS v", literal(text));
        let bound = format!("SELECT :v::{type_name} AS v");
        assert_same(session, &written, &bound, &[one(":v", text)]).await;
        let written = format!("SELECT NULL::{type_name} AS v");
        assert_same(session, &written, &bound, &[null(":v")]).await;
    }
}

#[tokio::test]
async fn cells_and_headers_are_the_same_with_and_without_values() {
    let database = TestDatabase::create().await;
    setup(&database, CUSTOM).await;
    let (_driver, mut session) = open(&database).await;

    assert_every_type(&mut session).await;
    assert_nothing_left(&mut session).await;
}

#[tokio::test]
async fn date_style_and_time_zone_of_the_database_and_the_role_hold() {
    let database = TestDatabase::create().await;
    setup(&database, CUSTOM).await;
    let name = &database.name;
    let settings = [
        format!("ALTER DATABASE \"{name}\" SET datestyle = 'SQL, DMY'"),
        format!("ALTER DATABASE \"{name}\" SET timezone = 'America/Sao_Paulo'"),
        format!("ALTER ROLE postgres IN DATABASE \"{name}\" SET datestyle = 'German, DMY'"),
        format!("ALTER ROLE postgres IN DATABASE \"{name}\" SET timezone = 'Asia/Kolkata'"),
    ];
    let expected = [
        ("SQL, DMY", "America/Sao_Paulo"),
        ("German, DMY", "Asia/Kolkata"),
    ];
    for (pair, (style, zone)) in settings.chunks(2).zip(expected) {
        setup(&database, &[&pair[0], &pair[1]]).await;
        let (_driver, mut session) = open(&database).await;
        assert_eq!(
            single(&mut session, "SHOW datestyle").await,
            Value::Text(style.to_owned())
        );
        assert_eq!(
            single(&mut session, "SHOW timezone").await,
            Value::Text(zone.to_owned())
        );
        assert_every_type(&mut session).await;
    }
}

#[tokio::test]
async fn a_value_takes_the_type_of_its_place() {
    let database = TestDatabase::create().await;
    setup(&database, CUSTOM).await;
    setup(
        &database,
        &[
            "CREATE TABLE t (id int8, m mood, p posint, at timestamptz, num numeric, doc jsonb, \
             tags text[], b bytea, label text COLLATE \"C\")",
            "INSERT INTO t VALUES (9007199254740993, 'happy', 7, '2024-03-05 10:20:30+00', 1.50, \
             '{\"k\":1}', '{a,b}', '\\x01ff', 'é')",
            "INSERT INTO t (id) VALUES (1), (2), (3)",
        ],
    )
    .await;
    let (_driver, mut session) = open(&database).await;

    let every = "SELECT * FROM t WHERE id = :id";
    let written = "SELECT * FROM t WHERE id = 9007199254740993";
    assert_same(
        &mut session,
        written,
        every,
        &[one(":id", "9007199254740993")],
    )
    .await;
    for (column, text) in [
        ("m", "happy"),
        ("p", "7"),
        ("at", "2024-03-05 10:20:30+00"),
        ("num", "1.5"),
        ("doc", "{\"k\": 1}"),
        ("tags", "{a,b}"),
        ("b", "\\x01ff"),
        ("label", "é"),
    ] {
        let bound = format!("SELECT * FROM t WHERE {column} = :v");
        assert_same(&mut session, written, &bound, &[one(":v", text)]).await;
    }
    // An empty result keeps its headers, named types too.
    let none = done(&mut session, DIALECT, every, &[one(":id", "-1")]).await;
    assert!(none.rows.is_empty());
    assert_eq!(none.columns, run(&mut session, written).await.columns);

    let ids = "SELECT count(*) FROM t WHERE id IN (:ids)";
    for (values, count) in [
        (list(":ids", [1]), 1),
        (list(":ids", [1, 2, 3]), 3),
        (list(":ids", 1..=5_000), 3),
    ] {
        let found = done(&mut session, DIALECT, ids, &[values]).await;
        assert_eq!(found.rows, [[Value::Int(count)]]);
    }
    let any = "SELECT count(*) FROM t WHERE id = ANY(:ids)";
    let found = done(&mut session, DIALECT, any, &[one(":ids", "{1,2}")]).await;
    assert_eq!(found.rows, [[Value::Int(2)]]);

    let optional = "SELECT count(*) FROM t WHERE :id IS NULL OR id = :id";
    for (value, count) in [(null(":id"), 4), (one(":id", "2"), 1)] {
        let found = done(&mut session, DIALECT, optional, &[value]).await;
        assert_eq!(found.rows, [[Value::Int(count)]]);
    }
    let paged = "SELECT id FROM t ORDER BY id LIMIT :n OFFSET :skip";
    let values = [one(":n", "2"), one(":skip", "1")];
    let found = done(&mut session, DIALECT, paged, &values).await;
    assert_eq!(found.rows, [[Value::Int(2)], [Value::Int(3)]]);
    let key = "SELECT count(*) FROM t WHERE doc ? :key";
    let found = done(&mut session, DIALECT, key, &[one(":key", "k")]).await;
    assert_eq!(found.rows, [[Value::Int(1)]]);

    let numbers = [
        of_kind(":a", "5", ParameterKind::Number),
        of_kind(":b", "5000000000", ParameterKind::Number),
        of_kind(":c", "-1.5e3", ParameterKind::Number),
    ];
    let written = "SELECT 5, 5000000000, -1.5e3";
    assert_same(&mut session, written, "SELECT :a, :b, :c", &numbers).await;
    let as_text = [of_kind(":a", "5", ParameterKind::Text)];
    assert_same(&mut session, "SELECT '5'", "SELECT :a", &as_text).await;
    assert_nothing_left(&mut session).await;
}

#[tokio::test]
async fn text_is_never_read_as_sql() {
    let database = TestDatabase::create().await;
    setup(&database, &["CREATE TABLE notes (body text)"]).await;
    let (_driver, mut session) = open(&database).await;
    let hostile = "it's; -- not \\ a \" comment\r\n:x $1 é '); DROP TABLE notes; --";

    for mode in ["on", "off"] {
        run(
            &mut session,
            &format!("SET standard_conforming_strings = {mode}"),
        )
        .await;
        run(&mut session, "DELETE FROM notes").await;
        let insert = "INSERT INTO notes VALUES (:body) RETURNING body";
        let inserted = done(&mut session, DIALECT, insert, &[one(":body", hostile)]).await;
        assert_eq!(inserted.rows, [[Value::Text(hostile.to_owned())]], "{mode}");
        let stored = single(&mut session, "SELECT body FROM notes").await;
        assert_eq!(stored, Value::Text(hostile.to_owned()), "{mode}");
    }
}

#[tokio::test]
async fn the_statements_that_take_values_run() {
    let database = TestDatabase::create().await;
    setup(
        &database,
        &[
            "CREATE TABLE t (id int)",
            "INSERT INTO t VALUES (1), (2)",
            "CREATE PROCEDURE double(INOUT n int) LANGUAGE plpgsql AS $$ BEGIN n := n * 2; END $$",
        ],
    )
    .await;
    let (_driver, mut session) = open(&database).await;
    let two = [one(":a", "2")];

    let updated = done(
        &mut session,
        DIALECT,
        "UPDATE t SET id = id WHERE id = :a",
        &two,
    )
    .await;
    assert_eq!(updated.outcome.rows_affected, Some(1));
    let called = done(&mut session, DIALECT, "CALL double(:a)", &two).await;
    assert_eq!(called.rows, [[Value::Int(4)]]);
    let explained = "EXPLAIN ANALYZE SELECT * FROM t WHERE id = :a";
    assert!(
        !done(&mut session, DIALECT, explained, &two)
            .await
            .rows
            .is_empty()
    );
    let created = "CREATE TABLE copy AS SELECT * FROM t WHERE id = :a";
    done(&mut session, DIALECT, created, &two).await;
    assert_eq!(
        single(&mut session, "SELECT id FROM copy").await,
        Value::Int(2)
    );
    run(&mut session, "BEGIN").await;
    let cursor = "DECLARE c CURSOR FOR SELECT id FROM t WHERE id = :a";
    done(&mut session, DIALECT, cursor, &two).await;
    assert_eq!(single(&mut session, "FETCH 1 FROM c").await, Value::Int(2));
    run(&mut session, "COMMIT").await;
    assert_nothing_left(&mut session).await;
}

#[tokio::test]
async fn errors_leave_the_session_and_the_transaction_as_without_values() {
    let database = TestDatabase::create().await;
    setup(
        &database,
        &["CREATE TABLE t (id int)", "INSERT INTO t VALUES (1)"],
    )
    .await;
    let (_driver, mut session) = open(&database).await;

    let word = [one(":a", "word")];
    let failed = run_values(
        &mut session,
        DIALECT,
        "SELECT * FROM t WHERE id = :a",
        &word,
    )
    .await;
    assert_eq!(failed.outcome.status, StatementStatus::Failed);
    assert_eq!(failed.outcome.session, SessionHealth::Healthy);
    let error = failed.outcome.server_error.expect("an error");
    assert_eq!((error.sqlstate.as_str(), error.position), ("22P02", None));
    let two = "SELECT 1; SELECT :a";
    let refused = run_values(&mut session, DIALECT, two, &word).await;
    assert_eq!(refused.outcome.status, StatementStatus::Failed);

    run(&mut session, "BEGIN").await;
    let insert = "INSERT INTO t VALUES (:a)";
    done(&mut session, DIALECT, insert, &[one(":a", "2")]).await;
    let failed = run_values(&mut session, DIALECT, insert, &word).await;
    assert_eq!(failed.outcome.session, SessionHealth::TransactionAborted);
    let ignored = run_values(&mut session, DIALECT, insert, &[one(":a", "3")]).await;
    assert_eq!(ignored.outcome.status, StatementStatus::Failed);
    run(&mut session, "ROLLBACK").await;
    assert_eq!(
        single(&mut session, "SELECT count(*) FROM t").await,
        Value::Int(1)
    );

    // A table altered between two runs shows its new shape.
    let every = "SELECT * FROM t WHERE id = :a";
    let id = [one(":a", "1")];
    assert_eq!(
        done(&mut session, DIALECT, every, &id).await.columns.len(),
        1
    );
    setup(&database, &["ALTER TABLE t ADD COLUMN note text"]).await;
    assert_eq!(
        done(&mut session, DIALECT, every, &id).await.columns.len(),
        2
    );
    assert_nothing_left(&mut session).await;
}

async fn numbers(database: &TestDatabase, last: u32) {
    let table = format!("CREATE TABLE nums AS SELECT n FROM generate_series(1, {last}) AS n");
    setup(database, &[&table]).await;
}

const ABOVE: &str = "SELECT n FROM nums WHERE n > :a ORDER BY n";

#[tokio::test]
async fn portions_pause_and_go_on_and_the_row_cap_stops() {
    let database = TestDatabase::create().await;
    numbers(&database, 1000).await;
    let (_driver, mut session) = open(&database).await;
    let sql = UserSql::with_parameters(ABOVE, DIALECT, &[one(":a", "0")]).expect("binds");

    let ran = run_sql(
        &mut session,
        sql.clone(),
        CancellationToken::new(),
        Some(100),
    )
    .await;

    assert_eq!(ran.rows.len(), 1000);
    assert_eq!(ran.pauses, 9);
    assert_eq!(ran.outcome.status, StatementStatus::Completed);

    session.set_limits(SessionLimits {
        max_rows: 10,
        ..SessionLimits::default()
    });
    let capped = run_sql(&mut session, sql, CancellationToken::new(), None).await;
    assert_eq!(capped.outcome.status, StatementStatus::Truncated);
    assert_eq!(capped.rows.len(), 10);
    assert_eq!(capped.outcome.session, SessionHealth::Healthy);
    assert_nothing_left(&mut session).await;
}

#[tokio::test]
async fn ending_a_pause_leaves_the_session_usable_and_clean() {
    let database = TestDatabase::create().await;
    numbers(&database, 100_000).await;
    let (_driver, mut session) = open(&database).await;
    let sql = UserSql::with_parameters(ABOVE, DIALECT, &[one(":a", "0")]).expect("binds");
    let portion = Portion {
        rows: 100,
        keep_open: true,
        pause: Duration::from_secs(60),
    };
    let (sink, mut receiver, resume) = RowSink::portioned(64, portion);
    let ending = async {
        let mut rows = 0;
        while let Some(message) = receiver.recv().await {
            match message {
                RowSinkMessage::Row(_) => rows += 1,
                RowSinkMessage::Paused => {
                    let token = CancellationToken::new();
                    resume.send(Resume::End { token }).expect("waiting");
                }
                _ => {}
            }
        }
        rows
    };

    let (executed, rows) =
        tokio::join!(session.execute(sql, sink, CancellationToken::new()), ending);

    let outcome = executed.expect("the session holds");
    assert_eq!(rows, 100);
    assert_eq!(outcome.status, StatementStatus::MoreRows);
    assert_eq!(outcome.session, SessionHealth::Healthy);
    assert_eq!(single(&mut session, "SELECT 1").await, Value::Int(1));
    assert_nothing_left(&mut session).await;
}

/// Runs `statement` while `blocker` holds what it needs, cancels, and returns what came of it.
async fn cancelled_while_blocked(
    session: &mut Box<dyn Session>,
    blocker: &mut PgConnection,
    statement: &str,
) -> Ran {
    let sql = UserSql::with_parameters(statement, DIALECT, &[one(":a", "1")]).expect("binds");
    let token = CancellationToken::new();
    let pid = i32::try_from(session.session_id().0).expect("a backend pid");
    let cancelling = async {
        for _ in 0..400 {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE pid = $1 AND NOT granted)",
            )
            .bind(pid)
            .fetch_one(&mut *blocker)
            .await
            .expect("the server answers");
            if waiting {
                token.cancel();
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the statement never waited");
    };
    let (ran, ()) = tokio::join!(run_sql(session, sql, token.clone(), None), cancelling);
    ran
}

#[tokio::test]
async fn a_cancel_stops_a_statement_wherever_it_waits() {
    let database = TestDatabase::create().await;
    setup(
        &database,
        &["CREATE TABLE t (id int)", "INSERT INTO t VALUES (1)"],
    )
    .await;
    let (_driver, mut session) = open(&database).await;
    let mut blocker = database.connection().await;
    let statement = "SELECT id FROM t WHERE id = :a FOR UPDATE";

    // A table lock holds back the parse, a row lock only the execution.
    for lock in ["BEGIN; LOCK TABLE t", "BEGIN; SELECT * FROM t FOR UPDATE"] {
        sqlx::raw_sql(lock)
            .execute(&mut blocker)
            .await
            .expect("locks");

        let ran = cancelled_while_blocked(&mut session, &mut blocker, statement).await;

        sqlx::raw_sql("ROLLBACK")
            .execute(&mut blocker)
            .await
            .expect("unlocks");
        assert_eq!(ran.outcome.status, StatementStatus::Cancelled, "{lock}");
        assert_eq!(ran.outcome.session, SessionHealth::Healthy, "{lock}");
    }
    let again = done(&mut session, DIALECT, statement, &[one(":a", "1")]).await;
    assert_eq!(again.rows, [[Value::Int(1)]]);
    assert_nothing_left(&mut session).await;
}

#[tokio::test]
async fn a_cancel_at_any_moment_leaves_the_session_usable() {
    let database = TestDatabase::create().await;
    let (_driver, mut session) = open(&database).await;
    let values = [one(":a", &"x".repeat(100_000))];
    let sql = UserSql::with_parameters("SELECT length(:a)", DIALECT, &values).expect("binds");

    for round in 0..60_u64 {
        let token = CancellationToken::new();
        let later = token.clone();
        let cancelling = async {
            tokio::time::sleep(Duration::from_micros(round * 100)).await;
            later.cancel();
        };
        let (ran, ()) = tokio::join!(run_sql(&mut session, sql.clone(), token, None), cancelling);
        assert!(
            matches!(
                ran.outcome.status,
                StatementStatus::Cancelled | StatementStatus::Completed
            ),
            "{ran:?}"
        );
        assert_eq!(ran.outcome.session, SessionHealth::Healthy, "{round}");
    }
    assert_eq!(single(&mut session, "SELECT 1").await, Value::Int(1));
    assert_nothing_left(&mut session).await;
}
