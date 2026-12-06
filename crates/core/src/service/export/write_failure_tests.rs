#![allow(clippy::unwrap_used)]

use dbased_commands::{ColumnMeta, CsvOptions, RequestId, Value};
use dbased_sql::Dialect;
use tokio_util::sync::CancellationToken;

use super::{CHUNK_BYTES, CsvEncoder, ExportJob, FileWriter, Streamer};
use crate::RowSinkMessage;

/// Streams rows into a file that cannot be written and returns whether the statement was
/// asked to stop.
async fn stops_the_statement(cancel_on_failure: bool) -> bool {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("rows.csv");
    std::fs::write(&path, "").unwrap();
    // @NOTE: a handle opened for reading makes every write fail.
    let writer = FileWriter::start(std::fs::File::open(&path).unwrap());
    let (events, _received) = async_channel::unbounded();
    let job = ExportJob {
        request: RequestId(1),
        sql: String::new(),
        path,
        options: CsvOptions::default(),
        dialect: Dialect::Postgres,
        token: CancellationToken::new(),
        events,
    };
    let stop = CancellationToken::new();
    let encoder = CsvEncoder::new(&job.options).unwrap();
    let on_write_failure = cancel_on_failure.then(|| stop.clone());
    let mut streamer = Streamer::new(&job, encoder, writer, on_write_failure);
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
        for _ in 0..64 {
            let row = vec![Value::Text("x".repeat(CHUNK_BYTES))];
            sink.send(RowSinkMessage::Row(row)).await.unwrap();
        }
    };

    tokio::join!(feed, streamer.run(&mut receiver));

    assert!(streamer.finish().await.is_err());
    stop.is_cancelled()
}

#[tokio::test]
async fn a_write_failure_cancels_a_read() {
    assert!(stops_the_statement(true).await);
}

#[tokio::test]
async fn a_write_failure_leaves_a_writing_statement_running_and_drains_it() {
    assert!(!stops_the_statement(false).await);
}
