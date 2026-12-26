use dbased_commands::{
    DetailSection, Details, IndexColumn, IndexDetail, TriggerDetail, TriggerEnabled,
};

use super::{Body, List, body};

fn first_list(section: DetailSection, details: &Details) -> List {
    match body(section, details) {
        Body::Lists { mut lists, .. } => lists.remove(0),
        Body::Message(lines) => panic!("no list: {lines:?}"),
    }
}

#[test]
fn an_index_without_a_statement_has_nothing_to_copy_or_to_hover() {
    let index = IndexDetail {
        name: "users_email".to_string(),
        columns: vec![IndexColumn {
            expression: Some("email".to_string()),
            descending: true,
        }],
        unique: false,
        method: None,
        condition: None,
        included: Vec::new(),
        size_bytes: None,
        states: Vec::new(),
        backs: None,
        comment: None,
        definition: None,
    };
    let list = first_list(DetailSection::Indexes, &Details::Indexes(vec![index]));
    let row = &list.rows[0];
    assert_eq!(row.definition, None);
    assert_eq!(row.cells[0].hint, None);
    assert_eq!(row.cells[1].text, "email DESC");
}

#[test]
fn a_trigger_known_only_by_its_statement_says_so() {
    let trigger = TriggerDetail {
        name: "touch".to_string(),
        timing: None,
        events: Vec::new(),
        action: None,
        enabled: TriggerEnabled::Yes,
        from_parent: None,
        definition: Some("CREATE TRIGGER touch".to_string()),
    };
    let list = first_list(DetailSection::Triggers, &Details::Triggers(vec![trigger]));
    let texts: Vec<&str> = list.rows[0]
        .cells
        .iter()
        .map(|cell| cell.text.as_str())
        .collect();
    assert_eq!(texts[1..4], ["only in the definition"; 3]);
}
