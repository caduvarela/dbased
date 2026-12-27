//! The lists of indexes, keys and triggers.

use dbased_commands::{
    IndexCondition, IndexDetail, IndexKeyKind, IndexState, KeyDetail, KeyKind, KeyState,
    ReferenceDetail, ReferentialAction, TableName, TriggerDetail, TriggerEnabled, TriggerEvent,
    TriggerTiming,
};

use super::{Cell, List, Row, format_bytes, muted, not_reported, plain, row, word, yes_no};

pub(super) fn index_list(indexes: &[IndexDetail]) -> List {
    List {
        title: None,
        headers: vec![
            "detail.name",
            "detail.columns",
            "detail.unique",
            "detail.method",
            "detail.condition",
            "detail.included",
            "detail.size",
            "detail.state",
            "detail.behind",
            "detail.comment",
        ],
        rows: indexes.iter().map(index_row).collect(),
        empty: "detail.no_indexes",
    }
}

fn index_row(index: &IndexDetail) -> Row {
    let columns: Vec<String> = index
        .columns
        .iter()
        .map(|column| {
            let expression = column
                .expression
                .clone()
                .unwrap_or_else(|| word("detail.expression_not_reported"));
            if column.descending {
                format!("{expression} DESC")
            } else {
                expression
            }
        })
        .collect();
    let condition = match &index.condition {
        None => String::new(),
        Some(IndexCondition::Text(text)) => text.clone(),
        Some(IndexCondition::NotReported) => word("detail.condition_not_reported"),
    };
    let states: Vec<String> = index
        .states
        .iter()
        .map(|state| {
            word(match state {
                IndexState::Invalid => "detail.invalid",
                IndexState::Invisible => "detail.invisible",
            })
        })
        .collect();
    let backs = index.backs.map(|kind| {
        word(match kind {
            IndexKeyKind::Primary => "detail.primary_key",
            IndexKeyKind::Unique => "detail.unique_key",
            IndexKeyKind::Exclusion => "detail.exclusion",
        })
    });
    let name = Cell {
        hint: index.definition.clone(),
        ..plain(&index.name)
    };
    let cells = vec![
        name,
        plain(columns.join(", ")),
        muted(yes_no(index.unique)),
        muted(index.method.clone().unwrap_or_else(not_reported)),
        muted(condition),
        muted(index.included.join(", ")),
        muted(index.size_bytes.map_or_else(not_reported, format_bytes)),
        plain(states.join(", ")),
        plain(backs.unwrap_or_default()),
        muted(index.comment.clone().unwrap_or_default()),
    ];
    Row {
        definition: index.definition.clone(),
        ..row(cells)
    }
}

fn action_text(action: ReferentialAction) -> &'static str {
    match action {
        ReferentialAction::NoAction => "NO ACTION",
        ReferentialAction::Restrict => "RESTRICT",
        ReferentialAction::Cascade => "CASCADE",
        ReferentialAction::SetNull => "SET NULL",
        ReferentialAction::SetDefault => "SET DEFAULT",
    }
}

fn table_text(table: &TableName) -> String {
    format!("{}.{}", table.schema, table.name)
}

pub(super) fn own_list(keys: &[KeyDetail]) -> List {
    List {
        title: Some("detail.on_this_table"),
        headers: vec![
            "detail.kind",
            "detail.name",
            "detail.columns",
            "detail.target",
            "detail.on_update",
            "detail.on_delete",
            "detail.state",
        ],
        rows: keys.iter().map(key_row).collect(),
        empty: "detail.no_keys",
    }
}

fn key_row(key: &KeyDetail) -> Row {
    let (kind, target, actions) = match &key.kind {
        KeyKind::Primary => ("detail.primary_key", String::new(), None),
        KeyKind::Unique => ("detail.unique_key", String::new(), None),
        KeyKind::Foreign {
            target,
            target_columns,
            on_update,
            on_delete,
        } => (
            "detail.foreign_key",
            format!("{} ({})", table_text(target), target_columns.join(", ")),
            Some((*on_update, *on_delete)),
        ),
        KeyKind::Check { condition } => ("detail.check", condition.clone(), None),
        KeyKind::Exclusion { condition } => ("detail.exclusion", condition.clone(), None),
    };
    let states: Vec<String> = key
        .states
        .iter()
        .map(|state| {
            word(match state {
                KeyState::NotValidated => "detail.not_validated",
                KeyState::NotEnforced => "detail.not_enforced",
                KeyState::Temporal => "detail.temporal",
            })
        })
        .collect();
    let action = |pick: fn((ReferentialAction, ReferentialAction)) -> ReferentialAction| {
        muted(actions.map_or("", |both| action_text(pick(both))))
    };
    let cells = vec![
        plain(word(kind)),
        muted(key.name.clone().unwrap_or_else(not_reported)),
        plain(key.columns.join(", ")),
        plain(target),
        action(|(on_update, _)| on_update),
        action(|(_, on_delete)| on_delete),
        plain(states.join(", ")),
    ];
    let target = match &key.kind {
        KeyKind::Foreign { target, .. } => Some(target.clone()),
        _ => None,
    };
    Row {
        target,
        ..row(cells)
    }
}

pub(super) fn reference_list(references: &[ReferenceDetail]) -> List {
    List {
        title: Some("detail.referenced_by"),
        headers: vec![
            "detail.table",
            "detail.name",
            "detail.their_columns",
            "detail.columns_here",
            "detail.on_update",
            "detail.on_delete",
        ],
        rows: references.iter().map(reference_row).collect(),
        empty: "detail.no_references",
    }
}

fn reference_row(reference: &ReferenceDetail) -> Row {
    let cells = vec![
        plain(table_text(&reference.table)),
        muted(reference.name.clone().unwrap_or_else(not_reported)),
        plain(reference.columns.join(", ")),
        plain(reference.referenced_columns.join(", ")),
        muted(action_text(reference.on_update)),
        muted(action_text(reference.on_delete)),
    ];
    Row {
        target: Some(reference.table.clone()),
        ..row(cells)
    }
}

pub(super) fn trigger_list(triggers: &[TriggerDetail]) -> List {
    List {
        title: None,
        headers: vec![
            "detail.name",
            "detail.timing",
            "detail.events",
            "detail.action",
            "detail.enabled",
            "detail.origin",
        ],
        rows: triggers.iter().map(trigger_row).collect(),
        empty: "detail.no_triggers",
    }
}

fn trigger_row(trigger: &TriggerDetail) -> Row {
    let timing = trigger.timing.map(|timing| match timing {
        TriggerTiming::Before => "BEFORE",
        TriggerTiming::After => "AFTER",
        TriggerTiming::InsteadOf => "INSTEAD OF",
    });
    // @NOTE: neither means the database keeps them in the statement only.
    let unknown = || {
        if trigger.timing.is_none() && trigger.events.is_empty() {
            word("detail.only_in_definition")
        } else {
            not_reported()
        }
    };
    let events: Vec<String> = trigger.events.iter().map(event_text).collect();
    let events = if events.is_empty() {
        unknown()
    } else {
        events.join(", ")
    };
    let enabled = word(match trigger.enabled {
        TriggerEnabled::Yes => "detail.yes",
        TriggerEnabled::No => "detail.no",
        TriggerEnabled::ReplicaOnly => "detail.replica_only",
        TriggerEnabled::Always => "detail.always",
    });
    let parent = trigger.from_parent.as_ref();
    let origin = parent.map(|parent| tr!("detail.from_parent", table = table_text(parent)));
    let name = Cell {
        hint: trigger.definition.clone(),
        ..plain(&trigger.name)
    };
    let cells = vec![
        name,
        plain(timing.map_or_else(unknown, str::to_string)),
        plain(events),
        muted(trigger.action.clone().unwrap_or_else(unknown)),
        muted(enabled),
        muted(origin.unwrap_or_default()),
    ];
    Row {
        definition: trigger.definition.clone(),
        ..row(cells)
    }
}

fn event_text(event: &TriggerEvent) -> String {
    match event {
        TriggerEvent::Insert => "INSERT".to_string(),
        TriggerEvent::Update { columns } if columns.is_empty() => "UPDATE".to_string(),
        TriggerEvent::Update { columns } => format!("UPDATE OF {}", columns.join(", ")),
        TriggerEvent::Delete => "DELETE".to_string(),
        TriggerEvent::Truncate => "TRUNCATE".to_string(),
    }
}
