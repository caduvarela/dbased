//! The scenarios of the structure views (docs/PROJECT.md Part 19).

use dbased_commands::TableName;

use crate::state::{DetailView, Routine, SourceObject};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailShot {
    Columns,
    Indexes,
    Keys,
    Triggers,
    Ddl,
    DdlIncomplete,
    Routine,
    Unavailable,
    /// The rows, or the incomplete DDL, in a tab this wide.
    Narrow {
        width: u16,
        ddl: bool,
    },
}

pub(super) fn parse(name: &str) -> Option<DetailShot> {
    Some(match name {
        "details-columns" => DetailShot::Columns,
        "details-indexes" => DetailShot::Indexes,
        "details-keys" => DetailShot::Keys,
        "details-triggers" => DetailShot::Triggers,
        "details-ddl" => DetailShot::Ddl,
        "details-ddl-incomplete" => DetailShot::DdlIncomplete,
        "details-routine" => DetailShot::Routine,
        "details-unavailable" => DetailShot::Unavailable,
        "details-narrow-420" => narrow(420, false),
        "details-narrow-520" => narrow(520, false),
        "details-narrow-700" => narrow(700, false),
        "details-narrow-ddl-420" => narrow(420, true),
        "details-narrow-ddl-520" => narrow(520, true),
        "details-narrow-ddl-700" => narrow(700, true),
        _ => return None,
    })
}

fn narrow(width: u16, ddl: bool) -> DetailShot {
    DetailShot::Narrow { width, ddl }
}

impl DetailShot {
    pub(super) fn tab_width(self) -> Option<f32> {
        match self {
            Self::Narrow { width, .. } => Some(f32::from(width)),
            _ => None,
        }
    }

    /// The table and view it shows; none for the routine.
    pub(super) fn target(self) -> Option<(TableName, DetailView)> {
        let (schema, name, view) = match self {
            Self::Columns => ("public", "users", DetailView::Columns),
            Self::Indexes => ("public", "users", DetailView::Indexes),
            Self::Keys => ("public", "users", DetailView::Keys),
            Self::Triggers => ("public", "users", DetailView::Triggers),
            Self::Ddl => ("public", "users", DetailView::Ddl),
            Self::DdlIncomplete => ("sales", "invoices", DetailView::Ddl),
            Self::Unavailable => ("public", "active_users", DetailView::Keys),
            Self::Narrow { ddl: false, .. } => ("public", "users", DetailView::Data),
            Self::Narrow { ddl: true, .. } => ("sales", "invoices", DetailView::Ddl),
            Self::Routine => return None,
        };
        let table = TableName {
            schema: schema.to_string(),
            name: name.to_string(),
        };
        Some((table, view))
    }
}

pub(super) fn routine() -> SourceObject {
    SourceObject::Routine(Routine {
        schema: "public".to_string(),
        name: "order_total".to_string(),
        arguments: "order_id bigint".to_string(),
        result: Some("numeric".to_string()),
        procedure: false,
    })
}
