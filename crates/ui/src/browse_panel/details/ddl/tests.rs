use dbased_commands::{DdlGap, DdlNote, DetailLimit, DetailSection, DetailUnavailable, Details};

use super::{gap_text, note_text};
use crate::{
    browse_panel::details_text::{Body, body},
    i18n::{ENGLISH, PORTUGUESE, set_locale},
};

fn gaps() -> Vec<DdlGap> {
    let name = || "thing".to_string();
    vec![
        DdlGap::NewerServer { major: 18 },
        DdlGap::TypedTable { type_name: name() },
        DdlGap::InvalidIndex { name: name() },
        DdlGap::ForeignKeyChecksOff,
        DdlGap::OtherGrantor,
        DdlGap::SecurityLabel,
        DdlGap::DetachPending { parent: name() },
        DdlGap::Extension { name: name() },
        DdlGap::TriggersHidden,
        DdlGap::ColumnOrder,
        DdlGap::InheritedConstraint { name: name() },
        DdlGap::InheritedExpression { column: name() },
        DdlGap::Other {
            description: name(),
        },
    ]
}

/// Every sentence the structure views can say instead of, or about, what they show.
fn every_text() -> Vec<String> {
    let notes = [
        DdlNote::SeparatePartitions(1),
        DdlNote::SeparatePartitions(2),
        DdlNote::SeparateChildren(1),
        DdlNote::SeparateChildren(2),
        DdlNote::SqlMode {
            object: "thing".to_string(),
            mode: "ANSI".to_string(),
        },
    ];
    let mut texts: Vec<String> = gaps().iter().map(gap_text).collect();
    texts.extend(notes.iter().map(note_text));
    let reasons = [
        (DetailSection::Keys, DetailUnavailable::NotApplicable),
        (DetailSection::Indexes, DetailUnavailable::NotApplicable),
        (DetailSection::Columns, DetailUnavailable::NotApplicable),
        (DetailSection::Triggers, DetailUnavailable::TriggersHidden),
        (DetailSection::Ddl, DetailUnavailable::SourceHidden),
        (DetailSection::Ddl, DetailUnavailable::Aggregate),
    ];
    for (section, reason) in reasons {
        match body(section, &Details::Unavailable(reason)) {
            Body::Message(lines) => texts.extend(lines),
            other => panic!("no sentence: {other:?}"),
        }
    }
    let limited = Details::Keys {
        own: Vec::new(),
        referenced_by: Vec::new(),
        limits: vec![DetailLimit::ChecksOnlyInDdl, DetailLimit::OnlyVisibleTables],
    };
    match body(DetailSection::Keys, &limited) {
        Body::Lists { footer, .. } => texts.extend(footer.into_iter().map(str::to_string)),
        other => panic!("no list: {other:?}"),
    }
    texts
}

#[test]
fn every_gap_note_reason_and_limit_has_words_in_both_languages() {
    set_locale(ENGLISH);
    let english = every_text();
    set_locale(PORTUGUESE);
    let portuguese = every_text();
    set_locale(ENGLISH);

    for (english, portuguese) in english.iter().zip(&portuguese) {
        for text in [english, portuguese] {
            assert!(!text.contains("detail."), "{text}");
            assert!(!text.contains("%{"), "{text}");
        }
        // Only a gap the server named is shown as sent.
        assert!(english != portuguese || english == "thing", "{english}");
    }
}
