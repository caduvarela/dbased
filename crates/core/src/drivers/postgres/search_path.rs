//! The search path of a session, read with `SHOW` (docs/PROJECT.md 15.3).

use sqlx::{PgConnection, Row as _};

/// The `search_path` entry that stands for the user's own schema.
const USER_ENTRY: &str = "$user";

// @NOTE: `SHOW` only: a `SELECT` inside the user's transaction takes its snapshot and makes a
// later `SET TRANSACTION ISOLATION LEVEL` fail.
pub(super) async fn read(connection: &mut PgConnection) -> Result<Vec<String>, sqlx::Error> {
    let mut schemas = parse(&show(connection, "SHOW search_path").await?);
    if !schemas.iter().any(|schema| schema == USER_ENTRY) {
        return Ok(schemas);
    }
    // @NOTE: `$user` is the current role, which `SET ROLE` moves away from the connection's user.
    let mut user = show(connection, "SHOW role").await?;
    if user == "none" {
        user = show(connection, "SHOW session_authorization").await?;
    }
    for schema in &mut schemas {
        if schema == USER_ENTRY {
            schema.clone_from(&user);
        }
    }
    Ok(schemas)
}

async fn show(
    connection: &mut PgConnection,
    statement: &'static str,
) -> Result<String, sqlx::Error> {
    let row = sqlx::raw_sql(statement).fetch_one(connection).await?;
    row.try_get(0)
}

/// Splits the setting as the server does: an unquoted name is lowercased, a quoted one is kept
/// and may hold commas and doubled quotes.
fn parse(setting: &str) -> Vec<String> {
    let mut schemas = Vec::new();
    let mut name = String::new();
    let mut quoted = false;
    let mut characters = setting.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '"' if quoted && characters.peek() == Some(&'"') => {
                characters.next();
                name.push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => push_name(&mut schemas, &mut name),
            _ if quoted => name.push(character),
            _ if character.is_whitespace() => {}
            _ => name.push(character.to_ascii_lowercase()),
        }
    }
    push_name(&mut schemas, &mut name);
    schemas
}

fn push_name(schemas: &mut Vec<String>, name: &mut String) {
    if !name.is_empty() {
        schemas.push(std::mem::take(name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_the_setting_like_the_server() {
        let cases: [(&str, &[&str]); 5] = [
            ("\"$user\", public", &["$user", "public"]),
            ("Sales,public", &["sales", "public"]),
            (
                "\"Sales\", \"a, b\", \"say \"\"hi\"\"\"",
                &["Sales", "a, b", "say \"hi\""],
            ),
            ("\"\"", &[]),
            ("", &[]),
        ];

        for (setting, expected) in cases {
            assert_eq!(parse(setting), expected, "{setting}");
        }
    }
}
