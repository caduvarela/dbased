use std::time::Duration;

use dbased_commands::{ColumnMeta, CsvOptions, DatabaseKind, ExportFormat, RequestId, Value};
use tokio_util::sync::CancellationToken;

use super::encode::SqlForms;
use super::streamer::Streamer;
use super::writer::FileWriter;
use crate::RowSinkMessage;
use crate::drivers::postgres;

const PAD: usize = 32 * 1024;

fn formats() -> Vec<ExportFormat> {
    vec![
        ExportFormat::Csv(CsvOptions::default()),
        ExportFormat::Excel {
            header: true,
            columns: None,
        },
        ExportFormat::Json,
        ExportFormat::JsonLines,
        ExportFormat::SqlInsert { table: "t".into() },
    ]
}

/// Streams rows into a file that cannot be written and returns whether the statement was
/// asked to stop.
async fn stops_the_statement(format: &ExportFormat, cancel_on_failure: bool) -> bool {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("rows");
    std::fs::write(&path, "").unwrap();
    // @NOTE: a handle opened for reading makes every write fail.
    let file = std::fs::File::open(&path).unwrap();
    let forms = SqlForms {
        kind: DatabaseKind::Postgres,
        dialect: Some(postgres::test_dialect()),
    };
    let writer = FileWriter::start(file, format, forms).unwrap();
    let (events, _received) = async_channel::unbounded();
    let stop = CancellationToken::new();
    let on_write_failure = cancel_on_failure.then(|| stop.clone());
    let mut streamer = Streamer::new(RequestId(1), events, writer, on_write_failure);
    let (sink, mut receiver) = tokio::sync::mpsc::channel(4);
    let feed = async move {
        let column = ColumnMeta {
            name: "pad".to_owned(),
            type_name: "text".to_owned(),
            nullable: None,
        };
        sink.send(RowSinkMessage::Columns(vec![column]))
            .await
            .unwrap();
        // @NOTE: enough, and varied enough, that even a compressed workbook overflows its
        // buffers before the last row.
        for row in 0..512_u64 {
            let mut state = row + 1;
            let text: String = (0..PAD)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    char::from(b'a' + (state % 26) as u8)
                })
                .collect();
            sink.send(RowSinkMessage::Row(vec![Value::Text(text)]))
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };

    tokio::join!(feed, streamer.run(&mut receiver));

    assert!(streamer.finish(true).await.is_err(), "{format:?}");
    stop.is_cancelled()
}

#[tokio::test]
async fn a_write_failure_cancels_a_read_in_every_format() {
    for format in formats() {
        assert!(stops_the_statement(&format, true).await, "{format:?}");
    }
}

#[tokio::test]
async fn a_write_failure_leaves_a_writing_statement_running_and_drains_it() {
    for format in formats() {
        assert!(!stops_the_statement(&format, false).await, "{format:?}");
    }
}
