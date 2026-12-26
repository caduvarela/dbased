//! Owner and privileges, last and under their own line, easy to leave out (19.4).

use super::super::facts::{Access, Privilege, Statistics};

const HEADING: &str = "-- Owner and privileges";

pub(super) fn statements(objects: &[Access], statistics: &[Statistics]) -> Vec<String> {
    let mut statements = Vec::new();
    for object in objects {
        if let Some(owner) = &object.owner {
            statements.push(format!(
                "ALTER {} {} OWNER TO {owner};",
                object.kind, object.name
            ));
        }
        let same_statement = |one: &Privilege, other: &Privilege| {
            (one.granted, &one.column, &one.grantee, one.grantable)
                == (
                    other.granted,
                    &other.column,
                    &other.grantee,
                    other.grantable,
                )
        };
        statements.extend(
            object
                .privileges
                .chunk_by(same_statement)
                .map(|group| privilege_statement(object, group)),
        );
    }
    statements.extend(
        statistics
            .iter()
            .map(|one| format!("ALTER STATISTICS {} OWNER TO {};", one.name, one.owner)),
    );
    if let Some(first) = statements.first_mut() {
        *first = format!("{HEADING}\n{first}");
    }
    statements
}

fn privilege_statement(object: &Access, group: &[Privilege]) -> String {
    let Some(first) = group.first() else {
        return String::new();
    };
    let privileges: Vec<String> = group
        .iter()
        .map(|one| match &one.column {
            Some(column) => format!("{} ({column})", one.privilege),
            None => one.privilege.clone(),
        })
        .collect();
    // @NOTE: views and materialized views take privileges as tables.
    let kind = match object.kind {
        "VIEW" | "MATERIALIZED VIEW" => "TABLE",
        kind => kind,
    };
    let list = privileges.join(", ");
    let (name, grantee) = (&object.name, &first.grantee);
    if !first.granted {
        return format!("REVOKE {list} ON {kind} {name} FROM {grantee};");
    }
    let option = if first.grantable {
        " WITH GRANT OPTION"
    } else {
        ""
    };
    format!("GRANT {list} ON {kind} {name} TO {grantee}{option};")
}
