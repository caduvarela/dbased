//! Writes an identifier into SQL text, quoting it only when it has to be.

use crate::reserved::is_reserved;
use crate::token::Dialect;

/// `name` as it can be written in a statement: bare when the database reads it back unchanged,
/// else quoted with the dialect's quote, doubled where the name contains it.
pub fn quote_if_needed(name: &str, dialect: Dialect) -> String {
    if can_be_bare(name, dialect) {
        return name.to_owned();
    }
    let quote = match dialect {
        Dialect::MySql => '`',
        Dialect::Postgres | Dialect::Sqlite => '"',
    };
    let doubled = name.replace(quote, &format!("{quote}{quote}"));
    format!("{quote}{doubled}{quote}")
}

fn can_be_bare(name: &str, dialect: Dialect) -> bool {
    // @NOTE: Postgres folds an unquoted name to lower case, so upper case needs quotes there.
    let upper_case_kept = dialect != Dialect::Postgres;
    let is_letter = |character: char| {
        character.is_ascii_lowercase()
            || character == '_'
            || (upper_case_kept && character.is_ascii_uppercase())
    };
    let mut characters = name.chars();
    let starts_well = characters.next().is_some_and(is_letter);
    starts_well
        && characters.all(|character| is_letter(character) || character.is_ascii_digit())
        && !is_reserved(name)
}
