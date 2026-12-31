use std::sync::Arc;

use super::FakeCore;
use crate::{
    Command, ErrorKind, Event, RequestId, SavedEditor, SavedTab, SavedTabId, SavedText,
    SessionLayout, StorageProblem,
};

const REQUEST: RequestId = RequestId(9);

fn layout(ids: &[u64]) -> SessionLayout {
    let tabs = ids
        .iter()
        .map(|id| {
            SavedTab::Editor(SavedEditor {
                parameters: Vec::new(),
                asks_parameters: true,
                id: SavedTabId(*id),
                connection: None,
                number: *id,
                name: None,
                file: None,
                file_stamp: None,
                anchor: 0,
                cursor: 0,
                scroll: (0.0, 0.0),
            })
        })
        .collect();
    SessionLayout {
        tabs,
        ..SessionLayout::default()
    }
}

fn save(ids: &[u64], texts: &[(u64, &str)]) -> Command {
    let texts = texts
        .iter()
        .map(|(tab, text)| SavedText {
            tab: SavedTabId(*tab),
            text: Arc::from(*text),
        })
        .collect();
    Command::SaveSession {
        request: REQUEST,
        layout: Box::new(layout(ids)),
        texts,
    }
}

fn failed_with(events: &[Event], kind: ErrorKind) -> bool {
    matches!(events, [Event::RequestFailed { error, .. }] if error.kind == kind)
}

#[test]
fn the_last_session_is_kept_with_the_texts_it_names() {
    let mut core = FakeCore::new();
    core.handle(save(&[1, 2], &[(1, "one"), (2, "two")]));

    let events = core.handle(save(&[2], &[]));

    assert_eq!(events, [Event::RequestCompleted { request: REQUEST }]);
    let session = core.saved_session();
    assert_eq!(session.layout, layout(&[2]));
    assert_eq!(session.texts.len(), 1);
    assert_eq!(&*session.texts[0].text, "two");
}

#[test]
fn a_layout_naming_a_text_never_sent_is_a_bug() {
    let events = FakeCore::new().handle(save(&[1], &[]));

    assert!(failed_with(&events, ErrorKind::Internal));
}

#[test]
fn saving_can_fail_and_can_be_turned_off() {
    let events = FakeCore::with_failing_session().handle(save(&[], &[]));
    assert!(failed_with(
        &events,
        ErrorKind::SessionStorage(StorageProblem::DiskFull)
    ));

    let mut core = FakeCore::new();
    core.handle(save(&[1], &[(1, "one")]));
    core.handle(Command::SetSessionSaving {
        request: REQUEST,
        enabled: false,
    });

    assert!(core.saved_session().texts.is_empty());
    let events = core.handle(save(&[], &[]));
    assert!(failed_with(&events, ErrorKind::Configuration));
}

#[test]
fn debug_of_a_save_does_not_print_the_text() {
    let command = save(&[1], &[(1, "select 'hunter2'")]);

    let printed = format!("{command:?}");

    assert!(!printed.contains("hunter2"), "{printed}");
    assert!(printed.contains("length: 16"), "{printed}");
}
