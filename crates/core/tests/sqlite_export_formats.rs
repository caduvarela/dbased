#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Every export format over real SQLite files through the Core service (docs/PROJECT.md 25.2).
//! No container is needed.

mod support;

use std::path::{Path, PathBuf};

use dbased_commands::{
    ConnectionSettings, CsvOptions, Endpoint, ErrorKind, Event, ExportFormat, ExportStatus,
    FileEndpoint, PasswordSource,
};
use support::copy::CopyTab;
use tempfile::TempDir;

const ENDLESS: &str = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) \
                       SELECT x FROM c";

fn settings(path: PathBuf) -> ConnectionSettings {
    std::fs::File::create(&path).unwrap();
    ConnectionSettings {
        name: "sqlite".into(),
        endpoint: Endpoint::File(FileEndpoint {
            path,
            read_only: false,
        }),
        environment: None,
        confirm_writes: false,
        transaction_mode: Default::default(),
    }
}

async fn open() -> (CopyTab, TempDir) {
    let directory = tempfile::tempdir().unwrap();
    let database = settings(directory.path().join("database.db"));
    (
        CopyTab::open(database, PasswordSource::Saved).await,
        directory,
    )
}

fn formats() -> Vec<ExportFormat> {
    vec![
        ExportFormat::Csv(CsvOptions::default()),
        ExportFormat::Excel {
            header: true,
            columns: None,
        },
        ExportFormat::Json,
        ExportFormat::JsonLines,
        ExportFormat::SqlInsert {
            table: "users".into(),
        },
    ]
}

fn files_in(directory: &Path) -> usize {
    let entries = std::fs::read_dir(directory).unwrap();
    entries
        .map(Result::unwrap)
        .filter(|entry| entry.file_name() != "database.db")
        .count()
}

fn completed(events: &[Event], rows: u64) {
    let Some(Event::ExportFinished {
        status: ExportStatus::Completed,
        rows_written,
        bytes_written,
        ..
    }) = events.last()
    else {
        panic!("not completed: {events:?}");
    };
    assert_eq!(*rows_written, rows);
    assert!(*bytes_written > 0);
}

#[tokio::test]
async fn every_format_writes_its_file_and_only_that() {
    let (mut tab, directory) = open().await;
    tab.execute(
        "CREATE TABLE users (id INTEGER, name TEXT); \
         INSERT INTO users VALUES (1, 'Ana'), (2, NULL)",
    )
    .await;
    let target = directory.path().join("out");
    for format in formats() {
        let events = tab
            .export("SELECT * FROM users", &target, format.clone())
            .await;
        completed(&events, 2);
        let written = std::fs::read(&target).unwrap();
        let expected = match &format {
            ExportFormat::Csv(_) => "id,name\n1,Ana\n2,\n",
            ExportFormat::Json => {
                "[\n{\"id\": 1, \"name\": \"Ana\"},\n{\"id\": 2, \"name\": null}\n]"
            }
            ExportFormat::JsonLines => {
                "{\"id\": 1, \"name\": \"Ana\"}\n{\"id\": 2, \"name\": null}\n"
            }
            ExportFormat::SqlInsert { .. } => {
                "INSERT INTO \"users\" (\"id\", \"name\") VALUES (1, 'Ana');\n\
                 INSERT INTO \"users\" (\"id\", \"name\") VALUES (2, NULL);"
            }
            ExportFormat::Excel { .. } => {
                assert!(written.starts_with(b"PK"), "{format:?}");
                assert_eq!(events.last().map(event_bytes), Some(written.len() as u64));
                assert_eq!(files_in(directory.path()), 1);
                continue;
            }
        };
        assert_eq!(String::from_utf8(written).unwrap(), expected);
        assert_eq!(files_in(directory.path()), 1);
    }
    tab.close().await;
}

fn event_bytes(event: &Event) -> u64 {
    match event {
        Event::ExportFinished { bytes_written, .. } => *bytes_written,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_failed_statement_leaves_no_file_in_any_format() {
    let (mut tab, directory) = open().await;
    // @NOTE: the fourth row overflows, after three were already written.
    let sql = "SELECT CASE WHEN column1 < 4 THEN column1 ELSE abs(-9223372036854775808) END \
               FROM (VALUES (1), (2), (3), (4))";
    for format in formats() {
        let target = directory.path().join("out");
        let events = tab.export(sql, &target, format.clone()).await;
        assert!(
            matches!(events.last(), Some(Event::RequestFailed { .. })),
            "{format:?}: {events:?}"
        );
        assert_eq!(files_in(directory.path()), 0, "{format:?}");
    }
    tab.close().await;
}

#[tokio::test]
async fn a_format_is_refused_before_the_statement_runs() {
    let (mut tab, directory) = open().await;
    tab.execute("CREATE TABLE users (id INTEGER)").await;
    let target = directory.path().join("out");
    let too_wide = ExportFormat::Excel {
        header: true,
        columns: Some(16_385),
    };
    let no_table = ExportFormat::SqlInsert {
        table: " . ".into(),
    };
    for (format, kind) in [
        (too_wide, ErrorKind::Unsupported),
        (no_table, ErrorKind::Configuration),
    ] {
        // @NOTE: a statement that writes would show by the row it leaves behind.
        let events = tab
            .export("INSERT INTO users VALUES (1) RETURNING id", &target, format)
            .await;
        let Some(Event::RequestFailed { error, .. }) = events.last() else {
            panic!("{events:?}");
        };
        assert_eq!(error.kind, kind);
    }
    let (_, rows) = tab.query("SELECT count(*) FROM users").await;
    assert_eq!(rows, [[dbased_commands::Value::Int(0)]]);
    assert_eq!(files_in(directory.path()), 0);
    tab.close().await;
}

#[tokio::test]
async fn a_cancelled_export_leaves_no_file_in_any_format() {
    let (mut tab, directory) = open().await;
    for format in formats() {
        let target = directory.path().join("out");
        let events = tab.cancel_export(ENDLESS, &target, format.clone()).await;
        assert!(
            matches!(
                events.last(),
                Some(Event::ExportFinished {
                    status: ExportStatus::Cancelled,
                    ..
                })
            ),
            "{format:?}: {:?}",
            events.last()
        );
        assert_eq!(files_in(directory.path()), 0, "{format:?}");
    }
    tab.close().await;
}

#[tokio::test]
async fn the_source_table_of_a_result_is_offered() {
    let (mut tab, _directory) = open().await;
    tab.execute("CREATE TABLE users (id INTEGER); CREATE TABLE \"a.b\" (id INTEGER)")
        .await;
    let cases = [
        ("SELECT id FROM users", Some("main.users")),
        ("SELECT id + 1 FROM users", None),
        ("SELECT id FROM \"a.b\"", None),
    ];
    for (query, expected) in cases {
        let result = tab.execute(query).await;
        assert_eq!(tab.source_table(result).await.as_deref(), expected);
    }
    tab.close().await;
}

/// Peak resident memory of this process, in kilobytes.
#[cfg(target_os = "linux")]
fn peak_memory() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|line| line.starts_with("VmHWM:"));
    let number = line.and_then(|line| line.split_whitespace().nth(1));
    number.unwrap().parse().unwrap()
}

// @NOTE: ignored because it takes minutes unoptimized, and the peak is the whole process's, so
// it only means something when run alone.
#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "run alone: cargo test --release --test sqlite_export_formats -- --ignored"]
async fn a_million_rows_do_not_grow_the_memory_in_any_format() {
    // @NOTE: 200 bytes a row, so holding the result would take over 200 MB.
    const ROWS: u64 = 1_000_000;
    const ALLOWED_GROWTH_KB: u64 = 96 * 1024;
    let (mut tab, directory) = open().await;
    let sql = format!(
        "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c LIMIT {ROWS}) \
         SELECT x, printf('%.200c', 'a') AS filler FROM c"
    );
    let target = directory.path().join("out");
    let before = peak_memory();
    for format in formats() {
        let events = tab.export(&sql, &target, format.clone()).await;
        completed(&events, ROWS);
        let grown = peak_memory().saturating_sub(before);
        let size = std::fs::metadata(&target).unwrap().len();
        println!("{format:?}: {size} bytes, peak grew {grown} kB");
        assert!(grown < ALLOWED_GROWTH_KB, "{format:?}: {grown} kB");
    }
    tab.close().await;
}
