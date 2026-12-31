//! What hangs on a table or view: indexes, statistics, rules, triggers and policies.

use super::super::facts::{Index, Policy, Rule, Statistics, Table, Trigger};
use super::text::{comment_on, options};

/// `pg_get_constraintdef` leaves out the options of the index behind it.
pub(super) fn constraint_index_settings(indexes: &[Index]) -> Vec<String> {
    indexes
        .iter()
        .filter(|index| index.definition.is_none() && !index.options.is_empty())
        .map(|index| {
            format!(
                "ALTER INDEX {} SET ({});",
                index.name,
                options(&index.options)
            )
        })
        .collect()
}

pub(super) fn indexes(indexes: &[Index]) -> Vec<String> {
    indexes
        .iter()
        .filter_map(|index| index.definition.as_ref())
        .map(|definition| format!("{definition};"))
        .collect()
}

/// Tablespace, statistics, clustering and replica identity, which no definition holds.
pub(super) fn index_marks(table: &str, indexes: &[Index]) -> Vec<String> {
    let mut statements = Vec::new();
    for index in indexes {
        let name = &index.name;
        if let Some(tablespace) = &index.tablespace {
            statements.push(format!("ALTER INDEX {name} SET TABLESPACE {tablespace};"));
        }
        for (column, target) in &index.statistics {
            statements.push(format!(
                "ALTER INDEX {name} ALTER COLUMN {column} SET STATISTICS {target};"
            ));
        }
        if index.clustered {
            let short = &index.short_name;
            statements.push(format!("ALTER TABLE {table} CLUSTER ON {short};"));
        }
        if index.replica_identity {
            let short = &index.short_name;
            statements.push(format!(
                "ALTER TABLE ONLY {table} REPLICA IDENTITY USING INDEX {short};"
            ));
        }
    }
    statements
}

pub(super) fn statistics(statistics: &[Statistics]) -> Vec<String> {
    let mut statements = Vec::new();
    for one in statistics {
        statements.push(format!("{};", one.definition));
        if let Some(target) = one.target {
            statements.push(format!(
                "ALTER STATISTICS {} SET STATISTICS {target};",
                one.name
            ));
        }
    }
    statements
}

pub(super) fn rules(table: &str, rules: &[Rule]) -> Vec<String> {
    let mut statements = Vec::new();
    for rule in rules {
        // @NOTE: the server ends its own text with the `;`.
        let definition = rule.definition.trim_end().trim_end_matches(';');
        statements.push(format!("{definition};"));
        if let Some(state) = state_change(rule.enabled, 'O') {
            statements.push(format!("ALTER TABLE {table} {state} RULE {};", rule.name));
        }
    }
    statements
}

pub(super) fn triggers(table: &str, triggers: &[Trigger]) -> Vec<String> {
    let mut statements: Vec<String> = triggers
        .iter()
        .filter_map(|trigger| trigger.definition.as_ref())
        .map(|definition| format!("{definition};"))
        .collect();
    for trigger in triggers {
        // @NOTE: a new trigger is enabled, and a clone takes the state of its parent.
        let usual = trigger.parent_enabled.unwrap_or('O');
        if let Some(state) = state_change(trigger.enabled, usual) {
            statements.push(format!(
                "ALTER TABLE ONLY {table} {state} TRIGGER {};",
                trigger.name
            ));
        }
    }
    statements
}

fn state_change(state: char, usual: char) -> Option<&'static str> {
    if state == usual {
        return None;
    }
    Some(match state {
        'D' => "DISABLE",
        'R' => "ENABLE REPLICA",
        'A' => "ENABLE ALWAYS",
        _ => "ENABLE",
    })
}

pub(super) fn row_security(table: &Table) -> Vec<String> {
    let name = &table.name;
    let mut statements = Vec::new();
    if table.row_security {
        statements.push(format!("ALTER TABLE {name} ENABLE ROW LEVEL SECURITY;"));
    }
    if table.forced_row_security {
        statements.push(format!("ALTER TABLE ONLY {name} FORCE ROW LEVEL SECURITY;"));
    }
    statements.extend(table.policies.iter().map(|one| policy(name, one)));
    statements
}

fn policy(table: &str, policy: &Policy) -> String {
    let mut statement = format!("CREATE POLICY {} ON {table}", policy.name);
    if !policy.permissive {
        statement.push_str(" AS RESTRICTIVE");
    }
    let command = match policy.command {
        'r' => Some("SELECT"),
        'a' => Some("INSERT"),
        'w' => Some("UPDATE"),
        'd' => Some("DELETE"),
        _ => None,
    };
    if let Some(command) = command {
        statement.push_str(&format!(" FOR {command}"));
    }
    statement.push_str(&format!(" TO {}", policy.roles.join(", ")));
    if let Some(using) = &policy.using {
        statement.push_str(&format!("\n    USING ({using})"));
    }
    if let Some(check) = &policy.check {
        statement.push_str(&format!("\n    WITH CHECK ({check})"));
    }
    statement.push(';');
    statement
}

pub(super) fn comments(
    table: &str,
    indexes: &[Index],
    statistics: &[Statistics],
    rules: &[Rule],
    triggers: &[Trigger],
) -> Vec<String> {
    let indexes = indexes
        .iter()
        .map(|index| (format!("INDEX {}", index.name), &index.comment));
    let statistics = statistics
        .iter()
        .map(|one| (format!("STATISTICS {}", one.name), &one.comment));
    let rules = rules
        .iter()
        .map(|rule| (format!("RULE {} ON {table}", rule.name), &rule.comment));
    // @NOTE: a clone exists once the partition is attached, and its comment is its own.
    let triggers = triggers.iter().map(|trigger| {
        (
            format!("TRIGGER {} ON {table}", trigger.name),
            &trigger.comment,
        )
    });
    indexes
        .chain(statistics)
        .chain(rules)
        .chain(triggers)
        .filter_map(|(object, comment)| comment_on(&object, comment.as_deref()))
        .collect()
}
