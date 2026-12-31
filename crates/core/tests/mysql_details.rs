//! The MySQL lists of the table details over a real server (docs/PROJECT.md 19.2, 19.10 D4).

#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use dbased_commands::{
    ColumnExtra, DetailLimit, DetailSection, DetailUnavailable, Details, IndexDetail, IndexKeyKind,
    IndexState, KeyDetail, KeyKind, KeyState, ObjectSummary, ReferentialAction, RelationKind,
    RowEstimate, TriggerEvent, TriggerTiming,
};
use dbased_core::{CoreError, Driver};
use support::mysql::TestDatabase;
use support::mysql_details::{details, driver, relation, run_all};

async fn columns(
    driver: &dyn Driver,
    database: &TestDatabase,
    table: &str,
) -> (ObjectSummary, Vec<dbased_commands::ColumnDetail>) {
    let object = relation(database, table);
    match details(driver, &object, DetailSection::Columns).await {
        Ok(Details::Columns { summary, columns }) => (summary, columns),
        other => panic!("expected columns, got {other:?}"),
    }
}

const COLUMN_CORPUS: &[&str] = &[
    "CREATE TABLE every (
        id BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
        name VARCHAR(50) NOT NULL DEFAULT 'a''b\\\\c' COMMENT 'it''s a name',
        price DECIMAL(5,2) DEFAULT 1.50,
        born DATE DEFAULT '2020-01-02',
        computed VARCHAR(20) DEFAULT (CONCAT('x', 'q''r')),
        doubled DECIMAL(9,2) AS (price * 2) VIRTUAL,
        tripled DECIMAL(9,2) AS (price * 3) STORED,
        seen TIMESTAMP(3) NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
        secret INT INVISIBLE,
        latin VARCHAR(10) CHARACTER SET latin1 COLLATE latin1_bin
    ) COMMENT 'all of them'",
    "CREATE VIEW seen AS SELECT id, name FROM every",
    "CREATE TABLE sliced (id INT PRIMARY KEY) PARTITION BY HASH (id) PARTITIONS 3",
];

#[tokio::test]
async fn columns_carry_every_field() {
    let database = TestDatabase::create().await;
    run_all(&database, COLUMN_CORPUS).await;
    let driver = driver(&database).await;

    let (summary, columns) = columns(driver.as_ref(), &database, "every").await;

    assert_eq!(summary.kind, RelationKind::Table);
    assert_eq!(summary.comment.as_deref(), Some("all of them"));
    assert_eq!(summary.engine.as_deref(), Some("InnoDB"));
    assert_eq!(summary.partitions, 0);
    let names: Vec<&str> = columns.iter().map(|column| column.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "id", "name", "price", "born", "computed", "doubled", "tripled", "seen", "secret",
            "latin"
        ]
    );
    let id = &columns[0];
    assert!(id.primary_key && !id.foreign_key && !id.nullable);
    assert_eq!((id.position, id.type_name.as_str()), (1, "bigint"));
    assert_eq!(id.extras, [ColumnExtra::AutoIncrement]);
    let name = &columns[1];
    assert_eq!(name.default.as_deref(), Some("'a''b\\\\c'"));
    assert_eq!(name.comment.as_deref(), Some("it's a name"));
    assert_eq!(name.collation, None);
    assert_eq!(columns[2].default.as_deref(), Some("1.50"));
    assert_eq!(columns[3].default.as_deref(), Some("'2020-01-02'"));
    let computed = columns[4].default.as_deref().unwrap();
    assert!(computed.starts_with("concat("), "{computed}");
    assert!(computed.contains("'x'"), "{computed}");
    assert!(computed.contains("'q\\'r'"), "{computed}");
    for (column, stored) in [(&columns[5], false), (&columns[6], true)] {
        let [
            ColumnExtra::Generated {
                expression,
                stored: found,
            },
        ] = column.extras.as_slice()
        else {
            panic!("expected a generated column, got {:?}", column.extras);
        };
        assert_eq!(*found, stored);
        assert!(expression.as_deref().unwrap().contains("`price` *"));
    }
    assert_eq!(
        columns[7].extras,
        [ColumnExtra::OnUpdate {
            expression: "CURRENT_TIMESTAMP(3)".to_owned()
        }]
    );
    assert_eq!(columns[7].default.as_deref(), Some("CURRENT_TIMESTAMP(3)"));
    assert_eq!(columns[8].extras, [ColumnExtra::Invisible]);
    assert_eq!(columns[9].collation.as_deref(), Some("latin1_bin"));
    driver.close().await;
}

#[tokio::test]
async fn views_and_partitioned_tables_say_what_they_are() {
    let database = TestDatabase::create().await;
    run_all(&database, COLUMN_CORPUS).await;
    let driver = driver(&database).await;

    let (view, view_columns) = columns(driver.as_ref(), &database, "seen").await;
    let (sliced, _) = columns(driver.as_ref(), &database, "sliced").await;

    assert_eq!(view.kind, RelationKind::View);
    assert_eq!(
        (view.comment, view.size, view.rows),
        (None, None, RowEstimate::Unknown)
    );
    assert_eq!(view_columns.len(), 2);
    assert_eq!(sliced.kind, RelationKind::Partitioned);
    assert_eq!(sliced.partitions, 3);
    let object = relation(&database, "seen");
    for section in [DetailSection::Indexes, DetailSection::Keys] {
        let answer = details(driver.as_ref(), &object, section).await.unwrap();
        assert_eq!(
            answer,
            Details::Unavailable(DetailUnavailable::NotApplicable)
        );
    }
    let triggers = details(driver.as_ref(), &object, DetailSection::Triggers).await;
    assert_eq!(triggers.unwrap(), Details::Triggers(Vec::new()));
    driver.close().await;
}

// @NOTE: without the pool's `information_schema_stats_expiry = 0` the second answer is the
// cached first one, for a day.
#[tokio::test]
async fn a_table_filled_just_now_has_a_row_estimate() {
    let database = TestDatabase::create().await;
    run_all(&database, &["CREATE TABLE filled (id INT PRIMARY KEY)"]).await;
    let driver = driver(&database).await;
    columns(driver.as_ref(), &database, "filled").await;

    run_all(&database, &["INSERT INTO filled VALUES (1), (2), (3), (4)"]).await;
    let (summary, _) = columns(driver.as_ref(), &database, "filled").await;

    let RowEstimate::About(rows) = summary.rows else {
        panic!("expected an estimate, got {:?}", summary.rows);
    };
    assert!(rows > 0, "{rows}");
    let size = summary.size.unwrap();
    assert!(size.table_bytes > 0 && !size.exact);
    driver.close().await;
}

async fn indexes(driver: &dyn Driver, database: &TestDatabase, table: &str) -> Vec<IndexDetail> {
    let object = relation(database, table);
    match details(driver, &object, DetailSection::Indexes).await {
        Ok(Details::Indexes(indexes)) => indexes,
        other => panic!("expected indexes, got {other:?}"),
    }
}

fn expressions(index: &IndexDetail) -> Vec<(&str, bool)> {
    index
        .columns
        .iter()
        .map(|column| (column.expression.as_deref().unwrap(), column.descending))
        .collect()
}

#[tokio::test]
async fn indexes_of_every_kind_are_listed() {
    let database = TestDatabase::create().await;
    run_all(
        &database,
        &[
            "CREATE TABLE places (id INT, code INT, name VARCHAR(100), body TEXT,
                 spot POINT NOT NULL SRID 0, PRIMARY KEY (id), UNIQUE KEY code_key (code))",
            "CREATE INDEX functional ON places ((LOWER(name)), id DESC)",
            "CREATE INDEX prefixed ON places (name(10)) COMMENT 'short'",
            "CREATE INDEX hidden ON places (name) INVISIBLE",
            "CREATE FULLTEXT INDEX searched ON places (body)",
            "CREATE SPATIAL INDEX located ON places (spot)",
        ],
    )
    .await;
    let driver = driver(&database).await;

    let indexes = indexes(driver.as_ref(), &database, "places").await;

    let names: Vec<&str> = indexes.iter().map(|index| index.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "PRIMARY",
            "code_key",
            "functional",
            "hidden",
            "located",
            "prefixed",
            "searched"
        ]
    );
    let [
        primary,
        code,
        functional,
        hidden,
        located,
        prefixed,
        searched,
    ] = indexes.as_slice()
    else {
        panic!("seven indexes");
    };
    assert!(primary.unique && primary.backs == Some(IndexKeyKind::Primary));
    assert!(code.unique && code.backs == Some(IndexKeyKind::Unique));
    assert_eq!(
        expressions(functional),
        [("lower(`name`)", false), ("id", true)]
    );
    assert!(!functional.unique && functional.backs.is_none());
    assert_eq!(hidden.states, [IndexState::Invisible]);
    assert_eq!(located.method.as_deref(), Some("SPATIAL"));
    assert_eq!(expressions(located), [("spot", false)]);
    assert_eq!(expressions(prefixed), [("name(10)", false)]);
    assert_eq!(prefixed.comment.as_deref(), Some("short"));
    assert_eq!(searched.method.as_deref(), Some("FULLTEXT"));
    driver.close().await;
}

const KEY_CORPUS: &[&str] = &[
    "CREATE TABLE parents (a INT, b INT, PRIMARY KEY (a, b))",
    "CREATE TABLE children (
        id INT PRIMARY KEY, x INT, y INT, up INT,
        CONSTRAINT to_parent FOREIGN KEY (y, x) REFERENCES parents (a, b)
            ON UPDATE CASCADE ON DELETE SET NULL,
        CONSTRAINT to_self FOREIGN KEY (up) REFERENCES children (id),
        CONSTRAINT positive CHECK (id > 0),
        CONSTRAINT unchecked CHECK (id <> 7) NOT ENFORCED,
        UNIQUE KEY pair (x, y))",
];

async fn keys(
    driver: &dyn Driver,
    database: &TestDatabase,
    table: &str,
) -> (Vec<KeyDetail>, Vec<dbased_commands::ReferenceDetail>) {
    let object = relation(database, table);
    match details(driver, &object, DetailSection::Keys).await {
        Ok(Details::Keys {
            own,
            referenced_by,
            limits,
        }) => {
            assert_eq!(limits, [DetailLimit::OnlyVisibleTables]);
            (own, referenced_by)
        }
        other => panic!("expected keys, got {other:?}"),
    }
}

#[tokio::test]
async fn keys_keep_their_order_on_both_sides() {
    let database = TestDatabase::create().await;
    run_all(&database, KEY_CORPUS).await;
    let driver = driver(&database).await;

    let (own, _) = keys(driver.as_ref(), &database, "children").await;
    let (_, referenced_by) = keys(driver.as_ref(), &database, "parents").await;
    let (_, columns) = columns(driver.as_ref(), &database, "children").await;

    let names: Vec<&str> = own.iter().map(|key| key.name.as_deref().unwrap()).collect();
    assert_eq!(
        names,
        [
            "PRIMARY",
            "pair",
            "to_parent",
            "to_self",
            "positive",
            "unchecked"
        ]
    );
    assert_eq!(own[1].kind, KeyKind::Unique);
    assert_eq!(own[1].columns, ["x", "y"]);
    let KeyKind::Foreign {
        target,
        target_columns,
        on_update,
        on_delete,
    } = &own[2].kind
    else {
        panic!("expected a foreign key, got {:?}", own[2].kind);
    };
    assert_eq!(own[2].columns, ["y", "x"]);
    assert_eq!(
        (target.schema.as_str(), target.name.as_str()),
        (database.name.as_str(), "parents")
    );
    assert_eq!(target_columns, &["a", "b"]);
    assert_eq!(
        (*on_update, *on_delete),
        (ReferentialAction::Cascade, ReferentialAction::SetNull)
    );
    let KeyKind::Check { condition } = &own[4].kind else {
        panic!("expected a check, got {:?}", own[4].kind);
    };
    assert!(condition.contains("`id` > 0"), "{condition}");
    assert_eq!(own[5].states, [KeyState::NotEnforced]);
    let [reference] = referenced_by.as_slice() else {
        panic!("one reference, got {referenced_by:?}");
    };
    assert_eq!(reference.table.name, "children");
    assert_eq!(reference.columns, ["y", "x"]);
    assert_eq!(reference.referenced_columns, ["a", "b"]);
    let foreign: Vec<&str> = columns
        .iter()
        .filter(|column| column.foreign_key)
        .map(|column| column.name.as_str())
        .collect();
    assert_eq!(foreign, ["x", "y", "up"]);
    driver.close().await;
}

#[tokio::test]
async fn triggers_are_listed_in_their_action_order() {
    let database = TestDatabase::create().await;
    run_all(
        &database,
        &[
            "CREATE TABLE logged (a INT)",
            "CREATE TRIGGER later BEFORE INSERT ON logged FOR EACH ROW SET NEW.a = NEW.a + 1",
            "CREATE TRIGGER earlier BEFORE INSERT ON logged FOR EACH ROW PRECEDES later
                 BEGIN\n SET NEW.a = 1;\n END",
        ],
    )
    .await;
    let driver = driver(&database).await;

    let object = relation(&database, "logged");
    let answer = details(driver.as_ref(), &object, DetailSection::Triggers).await;

    let Ok(Details::Triggers(triggers)) = answer else {
        panic!("expected triggers, got {answer:?}");
    };
    let names: Vec<&str> = triggers
        .iter()
        .map(|trigger| trigger.name.as_str())
        .collect();
    assert_eq!(names, ["earlier", "later"]);
    assert_eq!(triggers[0].timing, Some(TriggerTiming::Before));
    assert_eq!(triggers[0].events, [TriggerEvent::Insert]);
    assert_eq!(
        triggers[0].action.as_deref(),
        Some("BEGIN SET NEW.a = 1; END")
    );
    let definition = triggers[0].definition.as_deref().unwrap();
    assert!(definition.contains("TRIGGER `earlier`"), "{definition}");
    driver.close().await;
}

#[tokio::test]
async fn a_table_that_is_gone_is_the_undefined_table_error() {
    let database = TestDatabase::create().await;
    let driver = driver(&database).await;
    let object = relation(&database, "nothing");

    for section in [DetailSection::Columns, DetailSection::Ddl] {
        let answer = details(driver.as_ref(), &object, section).await;
        let Err(CoreError::Database(info)) = answer else {
            panic!("expected a database error, got {answer:?}");
        };
        assert_eq!(info.sqlstate, "42S02");
    }
    driver.close().await;
}
