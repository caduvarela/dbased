//! The groups of the tree beyond tables and routines, and their DDL (docs/PROJECT.md 33.2).
//!
//! `public` of the servers has a sample of each group. `sales` shows the lists that cannot be
//! complete: MySQL hides its triggers and events, and Postgres cuts its sequences. The MySQL
//! roles are only the user's own.

use crate::{
    DatabaseKind, Ddl, DdlNote, DdlOrigin, DetailObject, DetailSection, DetailUnavailable, Details,
    ListLimit, MetadataItem, MetadataItemKind, MetadataNode,
};

fn item(kind: MetadataItemKind, name: &str) -> MetadataItem {
    MetadataItem {
        kind,
        name: name.to_string(),
    }
}

fn trigger(name: &str, table: &str) -> MetadataItem {
    let table = table.to_string();
    item(MetadataItemKind::Trigger { table }, name)
}

fn sequence(name: &str, owned_by: Option<&str>) -> MetadataItem {
    let owned_by = owned_by.map(str::to_string);
    item(MetadataItemKind::Sequence { owned_by }, name)
}

fn role(name: &str, host: Option<&str>, can_log_in: bool) -> MetadataItem {
    let host = host.map(str::to_string);
    item(MetadataItemKind::Role { host, can_log_in }, name)
}

/// Empty for any other node, and for a group the database cannot have.
pub(super) fn children(kind: DatabaseKind, node: &MetadataNode) -> Vec<MetadataItem> {
    use DatabaseKind::{MySql, Postgres, Sqlite};
    match (kind, node) {
        (Postgres | MySql, MetadataNode::Triggers { schema }) if schema == "public" => {
            vec![trigger("users_touch", "users")]
        }
        (Sqlite, MetadataNode::Triggers { schema }) if schema == "main" => {
            vec![trigger("notes_touch", "notes")]
        }
        (Postgres, MetadataNode::Sequences { schema }) if schema == "public" => vec![
            sequence("invoice_numbers", None),
            sequence("orders_id_seq", Some("orders.id")),
        ],
        (Postgres, MetadataNode::Sequences { schema }) if schema == "sales" => {
            vec![sequence("receipts", None), sequence("refunds", None)]
        }
        (MySql, MetadataNode::Events { schema }) if schema == "public" => {
            vec![item(MetadataItemKind::Event, "purge_sessions")]
        }
        (Postgres, MetadataNode::Roles) => vec![
            role("dbased", None, true),
            role("readers", None, false),
            role("reporting", None, true),
        ],
        (MySql, MetadataNode::Roles) => vec![role("dbased", Some("%"), true)],
        _ => Vec::new(),
    }
}

pub(super) fn limits(kind: DatabaseKind, node: &MetadataNode) -> Vec<ListLimit> {
    use DatabaseKind::{MySql, Postgres};
    match (kind, node) {
        (MySql, MetadataNode::Triggers { schema }) if schema == "sales" => {
            vec![ListLimit::TriggersHidden]
        }
        (MySql, MetadataNode::Events { schema }) if schema == "sales" => {
            vec![ListLimit::OnlyVisibleEvents]
        }
        (MySql, MetadataNode::Roles) => vec![ListLimit::OnlyOwnUser],
        (Postgres, MetadataNode::Sequences { schema }) if schema == "sales" => {
            vec![ListLimit::Cut { shown: 2 }]
        }
        _ => Vec::new(),
    }
}

/// The node whose list holds `object`, with the name to find there.
fn listed_in(object: &DetailObject) -> Option<(MetadataNode, &str)> {
    let found = match object {
        DetailObject::Trigger { table, name } => {
            let schema = table.schema.clone();
            (MetadataNode::Triggers { schema }, name)
        }
        DetailObject::Sequence { schema, name } => {
            let schema = schema.clone();
            (MetadataNode::Sequences { schema }, name)
        }
        DetailObject::Event { schema, name } => {
            let schema = schema.clone();
            (MetadataNode::Events { schema }, name)
        }
        DetailObject::Role { name, .. } => (MetadataNode::Roles, name),
        DetailObject::Relation(_) | DetailObject::Routine { .. } => return None,
    };
    Some((found.0, found.1.as_str()))
}

/// `None` when the catalog has no such object.
pub(super) fn details(
    kind: DatabaseKind,
    object: &DetailObject,
    section: DetailSection,
) -> Option<Details> {
    if section != DetailSection::Ddl {
        return Some(Details::Unavailable(DetailUnavailable::NotApplicable));
    }
    let (node, name) = listed_in(object)?;
    if !children(kind, &node).iter().any(|item| item.name == name) {
        return None;
    }
    Some(Details::Ddl(ddl(kind, object, name)))
}

fn ddl(kind: DatabaseKind, object: &DetailObject, name: &str) -> Ddl {
    let origin = match kind {
        DatabaseKind::Postgres => DdlOrigin::Rebuilt,
        DatabaseKind::MySql => DdlOrigin::Server,
        DatabaseKind::Sqlite => DdlOrigin::AsTyped,
    };
    let (sql, notes) = match object {
        DetailObject::Trigger { .. } => (trigger_text(kind), Vec::new()),
        DetailObject::Sequence { .. } => sequence_text(name),
        DetailObject::Event { .. } => event_text(),
        _ => role_text(kind, name),
    };
    Ddl {
        sql,
        origin,
        gaps: Vec::new(),
        notes,
    }
}

fn trigger_text(kind: DatabaseKind) -> String {
    match kind {
        DatabaseKind::Postgres => {
            "CREATE TRIGGER users_touch BEFORE UPDATE ON public.users FOR EACH ROW \
             EXECUTE FUNCTION public.touch();\n"
        }
        DatabaseKind::MySql => {
            "CREATE DEFINER=`dbased`@`%` TRIGGER `users_touch` BEFORE UPDATE ON `users` \
             FOR EACH ROW SET NEW.nickname = TRIM(NEW.nickname);\n"
        }
        DatabaseKind::Sqlite => {
            "CREATE TRIGGER notes_touch AFTER UPDATE ON notes\nBEGIN\n  \
             SELECT 1; -- keep it\nEND;\n"
        }
    }
    .to_string()
}

// @NOTE: the one without an owner shows a user who may not read its last value.
fn sequence_text(name: &str) -> (String, Vec<DdlNote>) {
    let create = format!(
        "CREATE SEQUENCE public.{name}\n    AS bigint START WITH 1 INCREMENT BY 1 MINVALUE 1 \
         MAXVALUE 9223372036854775807 CACHE 1 NO CYCLE;\n"
    );
    if name == "orders_id_seq" {
        let sql = format!(
            "{create}ALTER SEQUENCE public.{name} OWNED BY public.orders.id;\n\
             -- Last value: 42\n"
        );
        return (sql, Vec::new());
    }
    let sql = format!("{create}-- Last value: not available\n");
    (sql, vec![DdlNote::LastValueHidden])
}

fn event_text() -> (String, Vec<DdlNote>) {
    let sql = "CREATE DEFINER=`dbased`@`%` EVENT `purge_sessions` ON SCHEDULE EVERY 1 DAY \
               DO DELETE FROM sessions WHERE expires_at < NOW();\n";
    let note = DdlNote::SqlMode {
        object: "purge_sessions".to_string(),
        mode: "ANSI_QUOTES".to_string(),
    };
    (sql.to_string(), vec![note])
}

fn role_text(kind: DatabaseKind, name: &str) -> (String, Vec<DdlNote>) {
    let mut notes = vec![DdlNote::PasswordNotShown];
    if kind == DatabaseKind::MySql {
        let sql = format!(
            "-- The password is not shown\nGRANT USAGE ON *.* TO `{name}`@`%`;\n\
             GRANT SELECT ON `public`.* TO `{name}`@`%`;\n"
        );
        return (sql, notes);
    }
    let login = if name == "readers" {
        "NOLOGIN"
    } else {
        "LOGIN"
    };
    let mut sql = format!(
        "CREATE ROLE {name} WITH\n    {login} NOSUPERUSER NOCREATEDB NOCREATEROLE INHERIT \
         NOREPLICATION NOBYPASSRLS;\n"
    );
    if name == "reporting" {
        sql.push_str("GRANT readers TO reporting WITH ADMIN FALSE, INHERIT TRUE, SET TRUE;\n");
    }
    sql.push_str("-- The password is not shown\n");
    if name == "reporting" {
        sql.push_str("-- This role has 2 settings (ALTER ROLE ... SET), which are not shown\n");
        notes.push(DdlNote::RoleSettings(2));
    }
    (sql, notes)
}
