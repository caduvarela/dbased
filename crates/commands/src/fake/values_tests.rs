use std::sync::Arc;

use super::{FakeCore, LARGE_BYTES, LARGE_ROW, WAITING_ROW};
use crate::{
    BrowseId, Command, ConnectionId, ErrorKind, Event, ExecuteTarget, OpenAs, RequestId, ResultId,
    SaveSource, SaveTarget, TabId, TableName, Value, ValuePart,
};

const DATA_COLUMN: u32 = 5;

fn samples(core: &mut FakeCore) -> ResultId {
    let connection = ConnectionId(1);
    core.handle(Command::Connect {
        request: RequestId(1),
        id: connection,
        password: crate::PasswordSource::Saved,
        ssh_secret: crate::PasswordSource::Saved,
    });
    let events = core.handle(Command::OpenBrowse {
        request: RequestId(2),
        browse: BrowseId(1),
        connection,
        table: TableName {
            schema: "public".to_string(),
            name: "samples".to_string(),
        },
        filter: None,
    });
    let opened = events.iter().find_map(|event| match event {
        Event::BrowseOpened { info, .. } => Some(info.result),
        _ => None,
    });
    opened.expect("public.samples opens")
}

fn fetch(core: &mut FakeCore, result: ResultId, row: u64, column: u32, limit: u64) -> Vec<Event> {
    core.handle(Command::FetchValue {
        request: RequestId(3),
        result,
        row,
        column,
        limit,
    })
}

fn part_of(events: &[Event]) -> &ValuePart {
    match events {
        [Event::ValueLoaded { part, .. }] => part,
        other => panic!("expected ValueLoaded, got {other:?}"),
    }
}

#[test]
fn a_large_value_is_cut_at_the_limit_and_says_its_size() {
    let mut core = FakeCore::new();
    let result = samples(&mut core);

    let events = fetch(&mut core, result, LARGE_ROW, DATA_COLUMN, 1_000);

    let part = part_of(&events);
    assert_eq!(part.total_bytes, LARGE_BYTES as u64);
    assert!(matches!(&part.value, Value::Bytes(bytes) if bytes.len() == 1_000));
}

#[test]
fn a_window_that_is_not_whole_has_every_value_cut() {
    let mut core = FakeCore::new();
    let result = samples(&mut core);

    for (whole, expected) in [(false, 2_052), (true, LARGE_BYTES)] {
        let events = core.handle(Command::FetchRows {
            result,
            start: LARGE_ROW,
            count: 1,
            whole,
        });

        let [Event::RowsWindow { rows, .. }] = events.as_slice() else {
            panic!("expected RowsWindow, got {events:?}");
        };
        let data = &rows[0][DATA_COLUMN as usize];
        assert!(matches!(data, Value::Bytes(bytes) if bytes.len() == expected));
    }
}

#[test]
fn row_77_waits_until_released() {
    let mut core = FakeCore::new();
    core.handle(Command::Connect {
        request: RequestId(1),
        id: ConnectionId(1),
        password: crate::PasswordSource::Saved,
        ssh_secret: crate::PasswordSource::Saved,
    });
    core.handle(Command::OpenTab {
        tab: TabId(1),
        connection: ConnectionId(1),
    });
    let request = RequestId(2);
    core.handle(Command::Execute {
        parameters: crate::Parameters::AsWritten,
        request,
        tab: TabId(1),
        script: "select 100".to_string(),
        target: ExecuteTarget::All,
        confirmed: false,
    });
    let result = ResultId {
        request,
        statement: 0,
    };

    assert!(fetch(&mut core, result, WAITING_ROW, 0, 10).is_empty());

    assert_eq!(part_of(&core.release_values()).value, Value::Int(77));
}

#[test]
fn saving_keeps_the_stored_bytes_and_refuses_null() {
    let mut core = FakeCore::new();
    let result = samples(&mut core);
    let save = |core: &mut FakeCore, source| {
        core.handle(Command::SaveValue {
            request: RequestId(4),
            source,
            target: SaveTarget::Opened {
                name: "name".to_string(),
                kind: OpenAs::Text,
            },
        })
    };

    let null = SaveSource::Cell {
        result,
        row: 10,
        column: 2,
    };
    let events = save(&mut core, null);
    assert!(matches!(
        events.as_slice(),
        [Event::RequestFailed { error, .. }] if error.kind == ErrorKind::InvalidSelection
    ));

    let events = save(&mut core, SaveSource::Bytes(Arc::from(&b"abc"[..])));
    assert!(matches!(
        events.as_slice(),
        [Event::ValueSaved { bytes: 3, .. }]
    ));
    assert_eq!(core.saved_values()[0].1, b"abc");
}
