//! Column order after a parent changed, and expressions the server prints differently once
//! they were loaded again (docs/PROJECT.md 19.9).

#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use dbased_commands::{Ddl, DdlGap, DetailObject, DetailSection, Details, TableName};
use dbased_core::Driver;
use sqlx::{AssertSqlSafe, Connection as _, PgConnection};
use support::details_corpus::run_script;
use support::details_server::DumpServer;

fn relation(name: &str) -> DetailObject {
    DetailObject::Relation(TableName {
        schema: "public".to_owned(),
        name: name.to_owned(),
    })
}

async fn ddl(driver: &dyn Driver, name: &str) -> Ddl {
    match driver.details(&relation(name), DetailSection::Ddl).await {
        Ok(Details::Ddl(ddl)) => ddl,
        other => panic!("ddl of {name}: {other:?}"),
    }
}

async fn column_names(driver: &dyn Driver, name: &str) -> Vec<String> {
    let section = DetailSection::Columns;
    match driver.details(&relation(name), section).await {
        Ok(Details::Columns { columns, .. }) => {
            columns.into_iter().map(|column| column.name).collect()
        }
        other => panic!("columns of {name}: {other:?}"),
    }
}

const CHANGED_PARENTS: &str = r#"
CREATE TABLE holes (a integer, b integer, c integer, d integer);
ALTER TABLE holes DROP COLUMN b;
ALTER TABLE holes ADD COLUMN b text;
ALTER TABLE holes DROP COLUMN c;
CREATE INDEX holes_d ON holes (d, b);
ALTER INDEX holes_d SET (fillfactor = 80);
COMMENT ON COLUMN holes.d IS 'after the hole';

CREATE TABLE gained (a integer);
CREATE TABLE gained_child (own integer) INHERITS (gained);
ALTER TABLE gained ADD COLUMN later integer;

CREATE TABLE readded (a integer, b integer);
CREATE TABLE readded_child (own integer) INHERITS (readded);
ALTER TABLE readded DROP COLUMN a;
ALTER TABLE readded ADD COLUMN a integer;

CREATE TABLE merged (a integer);
CREATE TABLE merged_child (own integer, later integer) INHERITS (merged);
ALTER TABLE merged ADD COLUMN later integer;

CREATE TABLE kept (a integer, b integer);
CREATE TABLE kept_child () INHERITS (kept);
ALTER TABLE kept DROP COLUMN a;
ALTER TABLE kept ADD COLUMN a integer DEFAULT 1;

CREATE TABLE parts (k integer, a integer, b text) PARTITION BY LIST (k);
CREATE TABLE parts_1 PARTITION OF parts FOR VALUES IN (1);
CREATE TABLE parts_2 (b text, gone integer, k integer, a integer);
ALTER TABLE parts_2 DROP COLUMN gone;
ALTER TABLE parts ATTACH PARTITION parts_2 FOR VALUES IN (2);
ALTER TABLE parts DROP COLUMN a;
ALTER TABLE parts ADD COLUMN later integer DEFAULT 3;
ALTER TABLE parts ADD COLUMN a integer;
"#;

/// In dependency order, with whether the column order cannot be rebuilt.
const CHANGED: [(&str, bool); 12] = [
    ("holes", false),
    ("gained", false),
    ("gained_child", true),
    ("readded", false),
    ("readded_child", true),
    ("merged", false),
    ("merged_child", true),
    ("kept", false),
    ("kept_child", false),
    ("parts", false),
    ("parts_1", false),
    ("parts_2", false),
];

#[tokio::test]
async fn columns_keep_their_order_or_the_gap_says_they_do_not() {
    let server = DumpServer::start().await;
    server.create_database("source").await;
    server.create_database("copy").await;
    let mut source = server.connection("source").await;
    let mut copy = server.connection("copy").await;
    run_script(&mut source, CHANGED_PARENTS).await;
    let reads_source = server.driver("source", "postgres").await;
    let reads_copy = server.driver("copy", "postgres").await;

    for (name, reordered) in CHANGED {
        let original = ddl(reads_source.as_ref(), name).await;
        run_script(&mut copy, &original.sql).await;
        let rebuilt = ddl(reads_copy.as_ref(), name).await;

        let expected = column_names(reads_source.as_ref(), name).await;
        let found = column_names(reads_copy.as_ref(), name).await;
        if reordered {
            let gap = |gap: &DdlGap| matches!(gap, DdlGap::Other { description } if description.contains("order"));
            assert!(original.gaps.iter().any(gap), "{name}: {:?}", original.gaps);
            assert_ne!(found, expected, "{name}: the gap would be false");
            continue;
        }
        assert_eq!(original.gaps, [], "{name}");
        assert_eq!(rebuilt.sql, original.sql, "{name}");
        assert_eq!(found, expected, "{name}");
        let selection = format!("public.{name}");
        let expected = server.dump("source", ["-t", &selection]).await;
        let found = server.dump("copy", ["-t", &selection]).await;
        assert_eq!(found, expected, "pg_dump of {name}");
    }

    reads_source.close().await;
    reads_copy.close().await;
    source.close().await.unwrap();
    copy.close().await.unwrap();
    server.remove().await;
}

const LISTS: &str = r#"
CREATE TABLE listed (
    v varchar(10),
    CONSTRAINT listed_in CHECK (v IN ('a', 'b')),
    CONSTRAINT listed_any CHECK (v = ANY (ARRAY['a', 'b']::varchar[]))
);
CREATE INDEX listed_partial ON listed (v) WHERE v IN ('a', 'b');
CREATE TABLE split (k integer, v varchar, CONSTRAINT split_in CHECK (v IN ('a', 'b')))
    PARTITION BY LIST (k);
CREATE TABLE split_1 PARTITION OF split FOR VALUES IN (1);
"#;

const LISTED: [&str; 3] = ["listed", "split", "split_1"];

/// Which of `a`, another value and `NULL` the checks of `listed` let in.
async fn accepted(connection: &mut PgConnection) -> Vec<bool> {
    let mut accepted = Vec::new();
    for value in ["'a'", "'x'", "NULL"] {
        let insert = format!("INSERT INTO listed VALUES ({value})");
        let result = sqlx::raw_sql(AssertSqlSafe(insert))
            .execute(&mut *connection)
            .await;
        accepted.push(result.is_ok());
    }
    accepted
}

// @NOTE: the server prints `IN` over `varchar` one way when typed and another way when it
// reads its own print back, after which it no longer changes. Equivalent, not equal.
#[tokio::test]
async fn a_list_over_varchar_is_equivalent_and_stable_after_one_reload() {
    let server = DumpServer::start().await;
    let mut connections = Vec::new();
    let mut drivers = Vec::new();
    for database in ["typed", "once", "twice"] {
        server.create_database(database).await;
        connections.push(server.connection(database).await);
        drivers.push(server.driver(database, "postgres").await);
    }
    run_script(&mut connections[0], LISTS).await;

    let mut texts = Vec::new();
    for place in 0..2 {
        for name in LISTED {
            let found = ddl(drivers[place].as_ref(), name).await;
            assert_eq!(found.gaps, [], "{name}");
            run_script(&mut connections[place + 1], &found.sql).await;
            texts.push(found.sql);
        }
    }
    for (index, name) in LISTED.iter().enumerate() {
        let typed = &texts[index];
        let once = &texts[index + LISTED.len()];
        assert_ne!(
            typed, once,
            "{name}: the server no longer rewrites the list"
        );
        assert_eq!(&ddl(drivers[2].as_ref(), name).await.sql, once, "{name}");
        let selection = format!("public.{name}");
        let dumped = server.dump("once", ["-t", &selection]).await;
        let again = server.dump("twice", ["-t", &selection]).await;
        assert_eq!(again, dumped, "pg_dump of {name}");
    }
    let expected = accepted(&mut connections[0]).await;
    assert_eq!(expected, [true, false, true]);
    assert_eq!(accepted(&mut connections[1]).await, expected);

    for driver in drivers {
        driver.close().await;
    }
    for connection in connections {
        connection.close().await.unwrap();
    }
    server.remove().await;
}
