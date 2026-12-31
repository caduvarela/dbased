//! A locked partition, a foreign table and a very wide table (docs/PROJECT.md 19.2, 19.7).

#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::time::{Duration, Instant};

use dbased_commands::{
    DetailObject, DetailSection, DetailUnavailable, Details, ObjectSummary, RowEstimate, TableName,
};
use dbased_core::drivers::postgres::PostgresDriver;
use dbased_core::{Driver, DriverFactory};
use sqlx::Connection as _;
use support::TestDatabase;
use support::details_corpus::run_script;

/// One lock wait of 2 s and some slack, but less than two waits.
const ONE_WAIT: Duration = Duration::from_millis(3800);

async fn prepared(setup: &str) -> (TestDatabase, Box<dyn Driver>) {
    let database = TestDatabase::create().await;
    let mut connection = database.connection().await;
    run_script(&mut connection, setup).await;
    connection.close().await.unwrap();
    let driver = PostgresDriver::connect(database.config()).await.unwrap();
    (database, driver)
}

fn relation(name: &str) -> DetailObject {
    DetailObject::Relation(TableName {
        schema: "public".to_owned(),
        name: name.to_owned(),
    })
}

async fn summary(driver: &dyn Driver, name: &str) -> ObjectSummary {
    match driver
        .details(&relation(name), DetailSection::Columns)
        .await
    {
        Ok(Details::Columns { summary, .. }) => summary,
        other => panic!("columns of {name}: {other:?}"),
    }
}

const MEASURES: &str = "\
    CREATE TABLE measures (year integer DEFAULT 1, note text DEFAULT 'x') \
        PARTITION BY LIST (year); \
    CREATE TABLE measures_1 PARTITION OF measures FOR VALUES IN (1); \
    CREATE TABLE measures_2 PARTITION OF measures FOR VALUES IN (2) PARTITION BY LIST (note); \
    CREATE TABLE measures_2a PARTITION OF measures_2 FOR VALUES IN ('a'); \
    INSERT INTO measures SELECT 1, 'y' FROM generate_series(1, 20); \
    ANALYZE;";

#[tokio::test]
async fn a_locked_partition_costs_the_size_and_one_wait() {
    let (database, driver) = prepared(MEASURES).await;
    let unlocked = summary(driver.as_ref(), "measures").await;
    assert_eq!(unlocked.rows, RowEstimate::About(20));
    assert!(unlocked.size.unwrap().table_bytes > 0);

    for partition in ["measures_1", "measures_2a"] {
        let mut other = database.connection().await;
        let lock = format!("BEGIN; LOCK TABLE ONLY {partition} IN ACCESS EXCLUSIVE MODE");
        run_script(&mut other, &lock).await;

        let started = Instant::now();
        let locked = summary(driver.as_ref(), "measures").await;
        let waited = started.elapsed();

        assert_eq!(locked.size, None, "{partition}");
        assert_eq!(locked.rows, unlocked.rows, "{partition}");
        assert!(waited < ONE_WAIT, "{partition}: {waited:?}");
        other.close().await.unwrap();
    }
    driver.close().await;
}

// @NOTE: without defaults nothing but `pg_table_size` needs the lock of the table.
#[tokio::test]
async fn a_locked_table_waits_once_when_only_the_size_waits() {
    let setup = "CREATE TABLE plain (id integer PRIMARY KEY, note text)";
    let (database, driver) = prepared(setup).await;
    let mut other = database.connection().await;
    run_script(
        &mut other,
        "BEGIN; LOCK TABLE plain IN ACCESS EXCLUSIVE MODE",
    )
    .await;

    let started = Instant::now();
    let locked = summary(driver.as_ref(), "plain").await;
    let waited = started.elapsed();

    assert_eq!(locked.size, None);
    assert!(waited < ONE_WAIT, "{waited:?}");
    other.close().await.unwrap();
    driver.close().await;
}

#[tokio::test]
async fn a_foreign_table_has_nothing_to_show() {
    let setup = "CREATE FOREIGN DATA WRAPPER nothing; \
        CREATE SERVER elsewhere FOREIGN DATA WRAPPER nothing; \
        CREATE FOREIGN TABLE remote (id integer) SERVER elsewhere;";
    let (_database, driver) = prepared(setup).await;

    for section in [
        DetailSection::Columns,
        DetailSection::Indexes,
        DetailSection::Keys,
        DetailSection::Triggers,
        DetailSection::Ddl,
    ] {
        let found = driver.details(&relation("remote"), section).await.unwrap();
        let expected = Details::Unavailable(DetailUnavailable::NotApplicable);
        assert_eq!(found, expected, "{section:?}");
    }
    driver.close().await;
}

#[tokio::test]
async fn a_table_of_a_thousand_columns_is_read_whole() {
    let columns: Vec<String> = (1..=1000)
        .map(|number| format!("c{number} integer DEFAULT {number}"))
        .collect();
    let setup = format!("CREATE TABLE wide ({})", columns.join(", "));
    let (_database, driver) = prepared(&setup).await;

    for section in [DetailSection::Columns, DetailSection::Ddl] {
        let started = Instant::now();
        let found = driver.details(&relation("wide"), section).await.unwrap();
        eprintln!("{section:?} of 1000 columns: {:?}", started.elapsed());
        match found {
            Details::Columns { columns, .. } => assert_eq!(columns.len(), 1000),
            Details::Ddl(ddl) => {
                assert_eq!(ddl.gaps, []);
                assert!(ddl.sql.contains("c1000 integer DEFAULT 1000"));
            }
            other => panic!("{other:?}"),
        }
    }
    driver.close().await;
}
