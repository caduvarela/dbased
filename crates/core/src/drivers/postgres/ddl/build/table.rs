//! A table, in the order its statements can run.

use super::super::facts::{Column, Constraint, ReplicaIdentity, Sequence, Table};
use super::text::{comment_on, literal, options};
use super::{access, objects};

pub(in super::super) fn table(table: &Table) -> Vec<String> {
    let mut statements: Vec<String> = table.sequences.iter().map(sequence).collect();
    statements.push(create(table));
    statements.extend(table.sequences.iter().map(|sequence| {
        format!(
            "ALTER SEQUENCE {} OWNED BY {}.{};",
            sequence.name, table.name, sequence.column
        )
    }));
    statements.extend(column_settings(&table.name, &table.columns));
    statements.extend(added_constraints(table, |constraint| {
        !constraint.validated && !constraint.needs_index
    }));
    statements.extend(objects::constraint_index_settings(&table.indexes));
    statements.extend(objects::indexes(&table.indexes));
    statements.extend(added_constraints(table, |constraint| {
        constraint.needs_index
    }));
    statements.extend(objects::index_marks(&table.name, &table.indexes));
    statements.extend(replica_identity(table));
    statements.extend(table.partition_of.iter().map(|partition| {
        format!(
            "ALTER TABLE ONLY {} ATTACH PARTITION {} {};",
            partition.parent, table.name, partition.bound
        )
    }));
    statements.extend(objects::statistics(&table.statistics));
    statements.extend(objects::rules(&table.name, &table.rules));
    statements.extend(objects::triggers(&table.name, &table.triggers));
    statements.extend(objects::row_security(table));
    statements.extend(comments(table));
    statements.extend(access::statements(&table.access, &table.statistics));
    statements
}

fn sequence(sequence: &Sequence) -> String {
    let unlogged = if sequence.unlogged { "UNLOGGED " } else { "" };
    format!(
        "CREATE {unlogged}SEQUENCE {}\n    AS {} {};",
        sequence.name,
        sequence.type_name,
        sequence_options(sequence)
    )
}

// @NOTE: all of them, because the defaults differ with the type and the direction.
fn sequence_options(sequence: &Sequence) -> String {
    let cycle = if sequence.cycle { "CYCLE" } else { "NO CYCLE" };
    format!(
        "START WITH {} INCREMENT BY {} MINVALUE {} MAXVALUE {} CACHE {} {cycle}",
        sequence.start, sequence.increment, sequence.minimum, sequence.maximum, sequence.cache
    )
}

fn create(table: &Table) -> String {
    let unlogged = if table.unlogged { "UNLOGGED " } else { "" };
    let columns = table.columns.iter().filter(|column| column.local);
    let constraints = table
        .constraints
        .iter()
        .filter(|constraint| constraint.validated && !constraint.needs_index)
        .map(|constraint| format!("CONSTRAINT {} {}", constraint.name, constraint.definition));
    let parts: Vec<String> = columns.map(column).chain(constraints).collect();
    let body = if parts.is_empty() {
        String::new()
    } else {
        format!("\n    {}\n", parts.join(",\n    "))
    };
    let mut statement = format!("CREATE {unlogged}TABLE {} ({body})", table.name);
    for clause in clauses(table) {
        statement.push('\n');
        statement.push_str(&clause);
    }
    statement.push(';');
    statement
}

fn clauses(table: &Table) -> Vec<String> {
    let mut clauses = Vec::new();
    if !table.parents.is_empty() {
        clauses.push(format!("INHERITS ({})", table.parents.join(", ")));
    }
    if let Some(key) = &table.partition_key {
        clauses.push(format!("PARTITION BY {key}"));
    }
    if let Some(method) = &table.access_method {
        clauses.push(format!("USING {method}"));
    }
    if !table.options.is_empty() {
        clauses.push(format!("WITH ({})", options(&table.options)));
    }
    if let Some(tablespace) = &table.tablespace {
        clauses.push(format!("TABLESPACE {tablespace}"));
    }
    clauses
}

fn column(column: &Column) -> String {
    let mut parts = vec![column.name.clone(), column.type_name.clone()];
    if let Some(compression) = column.compression {
        parts.push(format!("COMPRESSION {compression}"));
    }
    if let Some(collation) = &column.collation {
        parts.push(format!("COLLATE {collation}"));
    }
    if let Some(expression) = &column.generated {
        parts.push(format!("GENERATED ALWAYS AS ({expression}) STORED"));
    }
    if let Some(default) = &column.default {
        parts.push(format!("DEFAULT {default}"));
    }
    if let Some(identity) = &column.identity {
        let when = if identity.always {
            "ALWAYS"
        } else {
            "BY DEFAULT"
        };
        parts.push(format!(
            "GENERATED {when} AS IDENTITY (SEQUENCE NAME {} {})",
            identity.sequence.name,
            sequence_options(&identity.sequence)
        ));
    }
    if column.not_null {
        parts.push("NOT NULL".to_owned());
    }
    parts.join(" ")
}

/// What `CREATE` cannot say about a column, and what a child changed of an inherited one.
pub(super) fn column_settings(table: &str, columns: &[Column]) -> Vec<String> {
    let mut statements = Vec::new();
    for column in columns {
        let alter = format!("ALTER TABLE ONLY {table} ALTER COLUMN {}", column.name);
        if !column.local {
            statements.extend(inherited_changes(&alter, column));
        } else if column.default.is_none() && column.parent_default.is_some() {
            // @NOTE: a column declared here too still takes the default of its parent.
            statements.push(format!("{alter} DROP DEFAULT;"));
        }
        if let Some(storage) = column.storage {
            statements.push(format!("{alter} SET STORAGE {storage};"));
        }
        if let Some(target) = column.statistics {
            statements.push(format!("{alter} SET STATISTICS {target};"));
        }
        if !column.options.is_empty() {
            statements.push(format!("{alter} SET ({});", options(&column.options)));
        }
    }
    statements
}

fn inherited_changes(alter: &str, column: &Column) -> Vec<String> {
    let mut statements = Vec::new();
    // @NOTE: a generation expression is inherited and cannot be set as a default.
    if column.generated.is_none() && column.default != column.parent_default {
        statements.push(match &column.default {
            Some(default) => format!("{alter} SET DEFAULT {default};"),
            None => format!("{alter} DROP DEFAULT;"),
        });
    }
    if column.not_null && !column.parent_not_null {
        statements.push(format!("{alter} SET NOT NULL;"));
    }
    statements
}

fn added_constraints(table: &Table, wanted: impl Fn(&Constraint) -> bool) -> Vec<String> {
    table
        .constraints
        .iter()
        .filter(|constraint| wanted(constraint))
        .map(|constraint| {
            format!(
                "ALTER TABLE {} ADD CONSTRAINT {} {};",
                table.name, constraint.name, constraint.definition
            )
        })
        .collect()
}

fn replica_identity(table: &Table) -> Option<String> {
    let identity = match table.replica_identity {
        ReplicaIdentity::Default => return None,
        ReplicaIdentity::Nothing => "NOTHING",
        ReplicaIdentity::Full => "FULL",
    };
    Some(format!(
        "ALTER TABLE ONLY {} REPLICA IDENTITY {identity};",
        table.name
    ))
}

fn comments(table: &Table) -> Vec<String> {
    let name = &table.name;
    let mut statements = Vec::new();
    statements.extend(comment_on(
        &format!("TABLE {name}"),
        table.comment.as_deref(),
    ));
    statements.extend(column_comments(name, &table.columns));
    for sequence in table.sequences.iter().chain(identity_sequences(table)) {
        let object = format!("SEQUENCE {}", sequence.name);
        statements.extend(comment_on(&object, sequence.comment.as_deref()));
    }
    for constraint in &table.constraints {
        let object = format!("CONSTRAINT {} ON {name}", constraint.name);
        statements.extend(comment_on(&object, constraint.comment.as_deref()));
    }
    statements.extend(objects::comments(
        name,
        &table.indexes,
        &table.statistics,
        &table.rules,
        &table.triggers,
    ));
    for policy in &table.policies {
        let object = format!("POLICY {} ON {name}", policy.name);
        statements.extend(comment_on(&object, policy.comment.as_deref()));
    }
    statements
}

fn identity_sequences(table: &Table) -> impl Iterator<Item = &Sequence> {
    let columns = table.columns.iter();
    columns.filter_map(|column| column.identity.as_ref().map(|identity| &identity.sequence))
}

pub(super) fn column_comments(table: &str, columns: &[Column]) -> Vec<String> {
    columns
        .iter()
        .filter_map(|column| {
            let comment = column.comment.as_deref()?;
            Some(format!(
                "COMMENT ON COLUMN {table}.{} IS {};",
                column.name,
                literal(comment)
            ))
        })
        .collect()
}
