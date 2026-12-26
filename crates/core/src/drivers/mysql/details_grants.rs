//! Whether `SHOW GRANTS` lets a user see the triggers of a table (docs/PROJECT.md 19.7).

use crate::TableRef;

/// Anything not understood counts as no right: a wrong warning is harmless, a wrong
/// "no triggers" is not.
pub(super) fn allow_triggers(grants: &[String], table: &TableRef) -> bool {
    let lines: Vec<GrantLine> = grants.iter().filter_map(|line| parse(line)).collect();
    let revoked = lines
        .iter()
        .any(|line| line.revoke && line.schema.as_deref() == Some(table.schema.as_str()));
    !revoked && lines.iter().any(|line| !line.revoke && line.gives(table))
}

struct GrantLine {
    revoke: bool,
    trigger: bool,
    /// `None`: `*`.
    schema: Option<String>,
    /// `None`: `*`.
    table: Option<String>,
}

impl GrantLine {
    fn gives(&self, table: &TableRef) -> bool {
        if !self.trigger {
            return false;
        }
        match (&self.schema, &self.table) {
            (None, None) => true,
            // @NOTE: a schema grant is a pattern; only one that names this schema counts.
            (Some(schema), None) => unescape_pattern(schema) == table.schema,
            (Some(schema), Some(name)) => *schema == table.schema && *name == table.name,
            (None, Some(_)) => false,
        }
    }
}

fn unescape_pattern(pattern: &str) -> String {
    pattern.replace("\\_", "_").replace("\\%", "%")
}

#[derive(Debug, PartialEq, Eq)]
enum Piece {
    Word(String),
    Name(String),
    Symbol(char),
}

/// `GRANT <privileges> ON <object> TO ...`; other lines, such as role grants, are `None`.
fn parse(line: &str) -> Option<GrantLine> {
    let mut pieces = pieces(line).into_iter();
    let revoke = match pieces.next()? {
        Piece::Word(word) if word == "GRANT" => false,
        Piece::Word(word) if word == "REVOKE" => true,
        _ => return None,
    };
    let mut depth = 0;
    let mut privilege = String::new();
    let mut trigger = false;
    loop {
        match pieces.next()? {
            Piece::Symbol('(') => depth += 1,
            Piece::Symbol(')') => depth -= 1,
            _ if depth > 0 => {}
            Piece::Word(word) if word == "ON" => break,
            Piece::Word(word) => {
                if !privilege.is_empty() {
                    privilege.push(' ');
                }
                privilege.push_str(&word);
            }
            Piece::Symbol(',') => {
                trigger |= gives_trigger(&privilege);
                privilege.clear();
            }
            _ => {}
        }
    }
    trigger |= gives_trigger(&privilege);
    let schema = object_part(pieces.next()?)?;
    if pieces.next()? != Piece::Symbol('.') {
        return None;
    }
    Some(GrantLine {
        revoke,
        trigger,
        schema,
        table: object_part(pieces.next()?)?,
    })
}

fn gives_trigger(privilege: &str) -> bool {
    matches!(privilege, "TRIGGER" | "ALL PRIVILEGES")
}

fn object_part(piece: Piece) -> Option<Option<String>> {
    match piece {
        Piece::Symbol('*') => Some(None),
        Piece::Name(name) => Some(Some(name)),
        _ => None,
    }
}

// @NOTE: the server quotes with double quotes under `ANSI_QUOTES`.
fn pieces(line: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut characters = line.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '`' || character == '"' {
            let mut name = String::new();
            while let Some(inner) = characters.next() {
                if inner == character && characters.next_if_eq(&character).is_none() {
                    break;
                }
                name.push(inner);
            }
            pieces.push(Piece::Name(name));
        } else if character.is_alphanumeric() || character == '_' {
            let mut word = character.to_string();
            while let Some(next) = characters.next_if(|next| next.is_alphanumeric() || *next == '_')
            {
                word.push(next);
            }
            pieces.push(Piece::Word(word));
        } else if !character.is_whitespace() {
            pieces.push(Piece::Symbol(character));
        }
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allows(lines: &[&str], schema: &str) -> bool {
        let grants: Vec<String> = lines.iter().map(|line| (*line).to_owned()).collect();
        let table = TableRef {
            schema: schema.to_owned(),
            name: "orders".to_owned(),
        };
        allow_triggers(&grants, &table)
    }

    #[test]
    fn a_global_schema_or_table_grant_counts() {
        assert!(allows(&["GRANT SELECT, TRIGGER ON *.* TO `u`@`%`"], "a"));
        assert!(allows(&["GRANT ALL PRIVILEGES ON `a`.* TO `u`@`%`"], "a"));
        assert!(allows(&["GRANT TRIGGER ON `a`.`orders` TO `u`@`%`"], "a"));
        assert!(allows(
            &["GRANT SELECT (`id`, `ON`), TRIGGER ON `a`.`orders` TO `u`@`%`"],
            "a"
        ));
        assert!(allows(&["GRANT TRIGGER ON \"a\".* TO \"u\"@\"%\""], "a"));
    }

    #[test]
    fn other_privileges_and_objects_do_not_count() {
        assert!(!allows(&["GRANT USAGE ON *.* TO `u`@`%`"], "a"));
        assert!(!allows(&["GRANT `TRIGGER`@`%` TO `u`@`%`"], "a"));
        assert!(!allows(
            &["GRANT SELECT (`TRIGGER`) ON `a`.* TO `u`@`%`"],
            "a"
        ));
        assert!(!allows(&["GRANT TRIGGER ON `b`.* TO `u`@`%`"], "a"));
        assert!(!allows(&["GRANT TRIGGER ON `a`.`other` TO `u`@`%`"], "a"));
    }

    #[test]
    fn a_schema_pattern_counts_only_when_it_names_the_schema() {
        assert!(allows(
            &["GRANT TRIGGER ON `my\\_db`.* TO `u`@`%`"],
            "my_db"
        ));
        assert!(!allows(
            &["GRANT TRIGGER ON `my\\_db`.* TO `u`@`%`"],
            "myxdb"
        ));
        assert!(!allows(&["GRANT TRIGGER ON `my%`.* TO `u`@`%`"], "my_db"));
    }

    #[test]
    fn a_revoke_on_the_schema_wins() {
        let lines = [
            "GRANT TRIGGER ON *.* TO `u`@`%`",
            "REVOKE TRIGGER ON `a`.* FROM `u`@`%`",
        ];
        assert!(!allows(&lines, "a"));
        assert!(allows(&lines, "b"));
    }
}
