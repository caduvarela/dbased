//! The round trip of docs/PROJECT.md 19.9: DDL built in one database and run in an empty
//! one gives the same object, or says what is missing.

#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use dbased_commands::{Ddl, DdlNote, DdlOrigin, DetailObject, DetailSection, Details, TableName};
use dbased_core::{Driver, RoutineKind};
use sqlx::Connection as _;
use support::details_corpus::{Object, ROUTINES, build_base, objects, run_script};
use support::details_corpus_18;
use support::details_server::DumpServer;

fn relation(object: &Object) -> DetailObject {
    DetailObject::Relation(TableName {
        schema: object.schema.to_owned(),
        name: object.name.to_owned(),
    })
}

async fn ddl(driver: &dyn Driver, object: &DetailObject) -> Ddl {
    match driver.details(object, DetailSection::Ddl).await {
        Ok(Details::Ddl(ddl)) => ddl,
        other => panic!("ddl of {object:?}: {other:?}"),
    }
}

/// The statements, without the warning about what is missing.
fn statements(ddl: &Ddl) -> &str {
    if ddl.gaps.is_empty() {
        return &ddl.sql;
    }
    let (_, statements) = ddl.sql.split_once("\n\n").unwrap();
    statements
}

fn pattern(object: &Object) -> String {
    let quoted = |name: &str| format!("\"{}\"", name.replace('"', "\"\""));
    format!("{}.{}", quoted(object.schema), quoted(object.name))
}

#[tokio::test]
async fn the_ddl_of_the_corpus_builds_the_same_objects() {
    let server = DumpServer::start().await;
    server.create_database("source").await;
    server.create_database("copy").await;
    let mut source = server.connection("source").await;
    let mut copy = server.connection("copy").await;
    build_base(&mut source).await;
    build_base(&mut copy).await;
    let mut corpus = objects();
    corpus.extend(details_corpus_18::prepare(&mut [&mut source, &mut copy]).await);
    for object in &corpus {
        run_script(&mut source, object.setup).await;
    }
    let reads_source = server.driver("source", "postgres").await;
    let reads_copy = server.driver("copy", "postgres").await;
    let without_rights = server.driver("source", "dt_reader").await;

    for object in &corpus {
        let name = object.name;
        let original = ddl(reads_source.as_ref(), &relation(object)).await;
        assert_eq!(original.origin, DdlOrigin::Rebuilt);
        for gap in object.gaps {
            assert!(original.sql.contains(gap), "{name}: {}", original.sql);
        }
        assert_eq!(
            original.gaps.len(),
            object.gaps.len(),
            "{name}: {:?}",
            original.gaps
        );
        let unprivileged = ddl(without_rights.as_ref(), &relation(object)).await;
        assert_eq!(unprivileged, original, "{name} read without rights");

        run_script(&mut copy, &original.sql).await;
        let rebuilt = ddl(reads_copy.as_ref(), &relation(object)).await;
        assert_eq!(rebuilt.gaps, [], "{name}");
        assert_eq!(rebuilt.sql, statements(&original), "{name}");

        if object.gaps.is_empty() {
            let selection = pattern(object);
            let expected = server.dump("source", ["-t", &selection]).await;
            assert!(expected.len() > 3, "{name} was not dumped: {expected:?}");
            let found = server.dump("copy", ["-t", &selection]).await;
            assert_eq!(found, expected, "pg_dump of {name}");
        }
    }

    for driver in [reads_source, reads_copy, without_rights] {
        driver.close().await;
    }
    source.close().await.unwrap();
    copy.close().await.unwrap();
    server.remove().await;
}

#[tokio::test]
async fn the_ddl_of_routines_builds_the_same_routines() {
    let server = DumpServer::start().await;
    server.create_database("source").await;
    server.create_database("copy").await;
    let mut source = server.connection("source").await;
    let mut copy = server.connection("copy").await;
    build_base(&mut source).await;
    build_base(&mut copy).await;
    run_script(&mut source, ROUTINES).await;
    let mut expected_routines = 5;
    if details_corpus_18::server_major(&mut source).await >= 18 {
        // @NOTE: the table the new routine names, with no routine in the copy yet.
        run_script(&mut copy, "CREATE TABLE base.counter (value integer)").await;
        run_script(&mut source, details_corpus_18::ROUTINES).await;
        expected_routines += 1;
    }
    let reads_source = server.driver("source", "postgres").await;
    let reads_copy = server.driver("copy", "postgres").await;
    let routines = reads_source.list_routines("routines").await.unwrap();
    assert_eq!(routines.len(), expected_routines);

    for routine in routines {
        let object = DetailObject::Routine {
            schema: routine.schema,
            name: routine.name,
            arguments: routine.arguments,
            procedure: routine.kind == RoutineKind::Procedure,
        };
        let original = ddl(reads_source.as_ref(), &object).await;
        assert_eq!(original.gaps, [], "{object:?}");
        run_script(&mut copy, &original.sql).await;
        let rebuilt = ddl(reads_copy.as_ref(), &object).await;
        assert_eq!(rebuilt.sql, original.sql, "{object:?}");
    }
    let expected = server.dump("source", ["-n", "routines"]).await;
    let found = server.dump("copy", ["-n", "routines"]).await;
    assert!(expected.len() > 10, "{expected:?}");
    assert_eq!(found, expected);

    let lists = DetailObject::Routine {
        schema: "base".to_owned(),
        name: "total".to_owned(),
        arguments: "integer".to_owned(),
        procedure: false,
    };
    let aggregate = reads_source.details(&lists, DetailSection::Ddl).await;
    assert_eq!(
        aggregate.unwrap(),
        Details::Unavailable(dbased_commands::DetailUnavailable::Aggregate)
    );
    let gone = DetailObject::Routine {
        schema: "routines".to_owned(),
        name: "twice".to_owned(),
        arguments: "value boolean".to_owned(),
        procedure: false,
    };
    let failed = reads_source.details(&gone, DetailSection::Ddl).await;
    assert!(failed.is_err(), "{failed:?}");

    reads_source.close().await;
    reads_copy.close().await;
    source.close().await.unwrap();
    copy.close().await.unwrap();
    server.remove().await;
}

#[tokio::test]
async fn the_notes_count_the_tables_that_are_not_included() {
    let server = DumpServer::start().await;
    server.create_database("source").await;
    let mut source = server.connection("source").await;
    build_base(&mut source).await;
    for object in &objects() {
        run_script(&mut source, object.setup).await;
    }
    let driver = server.driver("source", "postgres").await;

    for (name, notes) in [
        ("events", vec![DdlNote::SeparatePartitions(3)]),
        ("parent", vec![DdlNote::SeparateChildren(1)]),
        ("tree", Vec::new()),
    ] {
        let object = DetailObject::Relation(TableName {
            schema: "sales".to_owned(),
            name: name.to_owned(),
        });
        assert_eq!(ddl(driver.as_ref(), &object).await.notes, notes, "{name}");
    }

    driver.close().await;
    source.close().await.unwrap();
    server.remove().await;
}
