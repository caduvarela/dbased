//! A trigger, sequence or role on its own.

use super::super::facts::{LastValue, Membership, Role, StandaloneSequence, Trigger};
use super::text::{comment_on, literal, one_line};
use super::{access, objects, table};

pub(in super::super) fn trigger(table: &str, trigger: Trigger) -> Vec<String> {
    let comment = comment_on(
        &format!("TRIGGER {} ON {table}", trigger.name),
        trigger.comment.as_deref(),
    );
    let mut statements = objects::triggers(table, &[trigger]);
    statements.extend(comment);
    statements
}

// @NOTE: the owner before `OWNED BY`, which needs the owner of the table.
pub(in super::super) fn sequence(facts: &StandaloneSequence) -> Vec<String> {
    let name = &facts.sequence.name;
    let mut statements = Vec::new();
    if let Some(owner) = facts.owner.as_ref().filter(|owner| owner.identity) {
        statements.push(one_line(&format!(
            "-- The sequence of the identity column {} of {}, which creates it",
            owner.column, owner.table
        )));
    }
    statements.push(table::sequence(&facts.sequence));
    statements.extend(comment_on(
        &format!("SEQUENCE {name}"),
        facts.sequence.comment.as_deref(),
    ));
    statements.extend(access::statements(&facts.access, &[]));
    if let Some(owner) = facts.owner.as_ref().filter(|owner| !owner.identity) {
        statements.push(format!(
            "ALTER SEQUENCE {name} OWNED BY {}.{};",
            owner.table, owner.column
        ));
    }
    statements.push(match facts.last_value {
        LastValue::Value(value) => format!("-- Last value: {value}"),
        LastValue::Unused => "-- Last value: none, it was not used yet".to_owned(),
        LastValue::Hidden => "-- Last value: not available".to_owned(),
    });
    statements
}

pub(in super::super) fn role(role: &Role) -> Vec<String> {
    let name = &role.name;
    let mut statements = vec![create(role)];
    statements.extend(
        role.memberships
            .iter()
            .map(|membership| grant(name, membership)),
    );
    statements.extend(comment_on(&format!("ROLE {name}"), role.comment.as_deref()));
    statements.push("-- The password is not shown".to_owned());
    if role.settings > 0 {
        statements.push(format!(
            "-- This role has {} settings (ALTER ROLE ... SET), which are not shown",
            role.settings
        ));
    }
    statements
}

fn create(role: &Role) -> String {
    let attribute = |on: bool, word: &str| {
        if on {
            word.to_owned()
        } else {
            format!("NO{word}")
        }
    };
    let mut words = vec![
        attribute(role.login, "LOGIN"),
        attribute(role.superuser, "SUPERUSER"),
        attribute(role.create_database, "CREATEDB"),
        attribute(role.create_role, "CREATEROLE"),
        attribute(role.inherit, "INHERIT"),
        attribute(role.replication, "REPLICATION"),
        attribute(role.bypass_row_security, "BYPASSRLS"),
    ];
    if role.connection_limit >= 0 {
        words.push(format!("CONNECTION LIMIT {}", role.connection_limit));
    }
    if let Some(until) = &role.valid_until {
        words.push(format!("VALID UNTIL {}", literal(until)));
    }
    format!("CREATE ROLE {} WITH\n    {};", role.name, words.join(" "))
}

fn grant(member: &str, membership: &Membership) -> String {
    let group = &membership.role;
    let options = match (membership.inherit, membership.set) {
        (Some(inherit), Some(set)) => format!(
            " WITH ADMIN {}, INHERIT {}, SET {}",
            keyword(membership.admin),
            keyword(inherit),
            keyword(set)
        ),
        _ if membership.admin => " WITH ADMIN OPTION".to_owned(),
        _ => String::new(),
    };
    format!("GRANT {group} TO {member}{options};")
}

fn keyword(value: bool) -> &'static str {
    if value { "TRUE" } else { "FALSE" }
}
