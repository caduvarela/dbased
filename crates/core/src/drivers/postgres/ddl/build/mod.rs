//! Turns catalog facts into statements (docs/PROJECT.md 19.4). Pure: no database here.

mod access;
mod objects;
mod standalone;
mod table;
mod text;
mod view;

#[cfg(test)]
mod tests;

use dbased_commands::DdlGap;

use super::facts::Routine;
pub(super) use standalone::{role, sequence as sequence_alone, trigger};
pub(super) use table::table;
pub(super) use view::view;

pub(super) fn routine(routine: &Routine) -> Vec<String> {
    let kind = if routine.procedure {
        "PROCEDURE"
    } else {
        "FUNCTION"
    };
    let mut statements = vec![format!("{};", routine.definition.trim_end())];
    statements.extend(text::comment_on(
        &format!("{kind} {}", routine.signature),
        routine.comment.as_deref(),
    ));
    statements.extend(access::statements(
        std::slice::from_ref(&routine.access),
        &[],
    ));
    statements
}

/// The whole text: the warning about what is missing, then the statements.
pub(super) fn script(object: &str, gaps: &[DdlGap], statements: &[String]) -> String {
    let mut script = warning(object, gaps);
    for statement in statements {
        script.push_str(statement);
        script.push('\n');
    }
    script
}

// @NOTE: in the text itself, so that a copy cannot lose it.
fn warning(object: &str, gaps: &[DdlGap]) -> String {
    if gaps.is_empty() {
        return String::new();
    }
    let header = format!("-- INCOMPLETE: this does not recreate everything {object} has. Missing:");
    let mut warning = format!("{}\n", text::one_line(&header));
    for gap in gaps {
        warning.push_str(&format!("--   {}\n", text::one_line(&describe(gap))));
    }
    warning.push('\n');
    warning
}

const COLUMN_ORDER_GAP: &str = "the column order: a parent changed after this table was created";

fn describe(gap: &DdlGap) -> String {
    match gap {
        DdlGap::NewerServer { major } => {
            format!("PostgreSQL {major} is newer than the versions this was checked on")
        }
        DdlGap::TypedTable { type_name } => {
            format!("it is a typed table (OF {type_name}), written here as a plain table")
        }
        DdlGap::InvalidIndex { name } => format!("index {name} is invalid in the database"),
        DdlGap::ForeignKeyChecksOff => {
            "foreign key checks are switched off (DISABLE TRIGGER ALL)".to_owned()
        }
        DdlGap::OtherGrantor => "privileges granted by a role other than the owner".to_owned(),
        DdlGap::SecurityLabel => "a security label".to_owned(),
        DdlGap::DetachPending { parent } => format!("a pending detach from {parent}"),
        DdlGap::Extension { name } => format!("membership of the extension {name}"),
        DdlGap::TriggersHidden => "triggers this user cannot see".to_owned(),
        DdlGap::ColumnOrder => COLUMN_ORDER_GAP.to_owned(),
        DdlGap::InheritedConstraint { name } => format!(
            "constraint {name}, inherited from a parent: its name or validation would not be the same"
        ),
        DdlGap::InheritedExpression { column } => {
            format!("the generation expression of the inherited column {column}")
        }
        DdlGap::Other { description } => description.clone(),
    }
}
