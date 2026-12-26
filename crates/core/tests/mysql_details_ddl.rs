//! The MySQL DDL, proven by creating everything again elsewhere (docs/PROJECT.md 19.9).

#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use dbased_commands::{DdlNote, DdlOrigin, DetailObject};
use dbased_sql::{Dialect, split_statements};
use sqlx::Connection as _;
use support::mysql::TestDatabase;
use support::mysql_details::{ddl, driver, plain_connection, relation, routine, run, run_all};

const CORPUS: &[&str] = &[
    "CREATE TABLE `Order` (
        `select` BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
        `we``ird` VARCHAR(50) DEFAULT 'a''b\\\\c' COMMENT 'it''s',
        total DECIMAL(10,2) NOT NULL DEFAULT 0,
        doubled DECIMAL(12,2) AS (total * 2) STORED,
        CONSTRAINT positive CHECK (total >= 0)
    ) COMMENT 'a; comment -- here'",
    "CREATE TABLE items (
        id INT PRIMARY KEY, order_id BIGINT, name VARCHAR(100), body TEXT,
        spot POINT NOT NULL SRID 0,
        CONSTRAINT to_order FOREIGN KEY (order_id) REFERENCES `Order` (`select`) ON DELETE CASCADE
    )",
    "CREATE INDEX functional ON items ((LOWER(CONCAT(name, '\\\\x'))), id DESC)",
    "CREATE INDEX prefixed ON items (name(10))",
    "CREATE INDEX hidden ON items (name) INVISIBLE",
    "CREATE FULLTEXT INDEX searched ON items (body)",
    "CREATE SPATIAL INDEX located ON items (spot)",
    "CREATE TABLE sliced (id INT PRIMARY KEY) PARTITION BY HASH (id) PARTITIONS 3",
    "CREATE TABLE stamped (at TIMESTAMP(3) DEFAULT CURRENT_TIMESTAMP(3), secret INT INVISIBLE)",
    "CREATE TABLE counted (a INT)",
    "CREATE TRIGGER second_one BEFORE INSERT ON counted FOR EACH ROW BEGIN
        IF NEW.a IS NULL THEN SET NEW.a = 0; END IF;
        SET NEW.a = NEW.a + 1;
    END",
    "CREATE TRIGGER first_one BEFORE INSERT ON counted FOR EACH ROW PRECEDES second_one
        SET NEW.a = NEW.a * 2 -- trailing",
    "CREATE VIEW totals AS SELECT `select`, total FROM `Order` WHERE total > 0",
    "CREATE FUNCTION twice(a INT) RETURNS INT DETERMINISTIC RETURN a * 2 -- trailing",
    "CREATE PROCEDURE tidy(IN below INT) BEGIN DELETE FROM counted WHERE a < below; END",
];

fn objects(database: &TestDatabase) -> Vec<DetailObject> {
    let relations = ["Order", "items", "sliced", "stamped", "counted", "totals"];
    let mut objects: Vec<DetailObject> = relations
        .iter()
        .map(|name| relation(database, name))
        .collect();
    objects.push(routine(database, "twice", false));
    objects.push(routine(database, "tidy", true));
    objects
}

#[tokio::test]
async fn the_ddl_creates_the_same_objects_elsewhere() {
    let source = TestDatabase::create().await;
    let copy = TestDatabase::create().await;
    run_all(&source, CORPUS).await;
    let source_driver = driver(&source).await;
    let copy_driver = driver(&copy).await;
    let mut connection = plain_connection(&copy).await;

    let mut written = Vec::new();
    for object in objects(&source) {
        let ddl = ddl(source_driver.as_ref(), &object).await;
        assert_eq!(ddl.origin, DdlOrigin::Server);
        assert_eq!(ddl.gaps, [], "{object:?}");
        assert_eq!(ddl.notes, [], "{object:?}");
        for statement in split_statements(&ddl.sql, Dialect::MySql) {
            run(&mut connection, statement.span.text(&ddl.sql)).await;
        }
        written.push(ddl.sql);
    }

    for (object, expected) in objects(&copy).iter().zip(&written) {
        let again = ddl(copy_driver.as_ref(), object).await;
        assert_eq!(&again.sql, expected);
    }
    let triggers = &written[4];
    let first = triggers.find("TRIGGER `first_one`").unwrap();
    assert!(first < triggers.find("TRIGGER `second_one`").unwrap());
    connection.close().await.ok();
    source_driver.close().await;
    copy_driver.close().await;
}

#[tokio::test]
async fn another_sql_mode_than_the_connections_is_noted() {
    let database = TestDatabase::create().await;
    run_all(
        &database,
        &[
            "CREATE TABLE counted (a INT)",
            "SET SESSION sql_mode = 'ANSI_QUOTES'",
            "CREATE TRIGGER quoted BEFORE INSERT ON counted FOR EACH ROW SET NEW.a = 1",
            "CREATE PROCEDURE idle() SELECT 1",
        ],
    )
    .await;
    let driver = driver(&database).await;

    let table = ddl(driver.as_ref(), &relation(&database, "counted")).await;
    let procedure = ddl(driver.as_ref(), &routine(&database, "idle", true)).await;

    for (ddl, object) in [(table, "quoted"), (procedure, "idle")] {
        assert_eq!(
            ddl.notes,
            [DdlNote::SqlMode {
                object: object.to_owned(),
                mode: "ANSI_QUOTES".to_owned()
            }]
        );
    }
    driver.close().await;
}
