//! Triggers. SQLite keeps only their statement, so timing and events are read from its fixed
//! header; anything unexpected there is left unsaid (docs/PROJECT.md 19.2).

use dbased_commands::{Details, TriggerDetail, TriggerEnabled, TriggerEvent, TriggerTiming};
use dbased_sql::{Dialect, Token, TokenKind, tokenize};
use sqlx::sqlite::SqlitePool;

use super::errors::map_sqlx_error;
use crate::{CoreError, TableRef};

pub(super) async fn triggers(pool: &SqlitePool, table: &TableRef) -> Result<Details, CoreError> {
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT name, sql FROM main.sqlite_schema \
         WHERE type = 'trigger' AND tbl_name = ? COLLATE NOCASE ORDER BY rowid",
    )
    .bind(&table.name)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    let triggers = rows.into_iter().map(|(name, sql)| detail(name, sql));
    Ok(Details::Triggers(triggers.collect()))
}

fn detail(name: String, sql: String) -> TriggerDetail {
    let header = read_header(&sql);
    let (timing, events, action) = match header {
        Some(header) => (Some(header.timing), vec![header.event], header.action),
        None => (None, Vec::new(), None),
    };
    TriggerDetail {
        name,
        timing,
        events,
        action,
        enabled: TriggerEnabled::Yes,
        from_parent: None,
        definition: Some(sql),
    }
}

struct Header {
    timing: TriggerTiming,
    event: TriggerEvent,
    /// What follows the table name, in one line.
    action: Option<String>,
}

/// The significant tokens of a statement, read from the left.
struct Words<'a> {
    source: &'a str,
    tokens: &'a [Token],
    next: usize,
}

impl<'a> Words<'a> {
    fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.next)
    }

    fn take(&mut self) -> Option<&'a Token> {
        let token = self.peek()?;
        self.next += 1;
        Some(token)
    }

    /// Consumes `text`, a keyword or a punctuation mark, when it comes next.
    fn eat(&mut self, text: &str) -> bool {
        let found = self.peek().is_some_and(|token| {
            matches!(token.kind, TokenKind::Word | TokenKind::Punctuation)
                && token.text(self.source).eq_ignore_ascii_case(text)
        });
        if found {
            self.next += 1;
        }
        found
    }

    fn name(&mut self) -> Option<String> {
        let token = self.take()?;
        let text = token.text(self.source);
        match token.kind {
            TokenKind::Word => Some(text.to_owned()),
            TokenKind::QuotedIdentifier | TokenKind::String => unquote(text),
            _ => None,
        }
    }

    fn rest_in_one_line(&self) -> Option<String> {
        let rest = self.tokens.get(self.next..)?;
        let mut line = String::new();
        let mut previous_end = None;
        for token in rest {
            if previous_end.is_some_and(|end| end != token.span.start) {
                line.push(' ');
            }
            line.push_str(&token.text(self.source).replace(['\r', '\n'], " "));
            previous_end = Some(token.span.end);
        }
        (!line.is_empty()).then_some(line)
    }
}

fn unquote(quoted: &str) -> Option<String> {
    let mut characters = quoted.chars();
    let close = match characters.next()? {
        '[' => ']',
        quote @ ('"' | '`' | '\'') => quote,
        _ => return None,
    };
    let inner = characters.as_str().strip_suffix(close)?;
    if close == ']' {
        return Some(inner.to_owned());
    }
    Some(inner.replace(&format!("{close}{close}"), &close.to_string()))
}

/// `CREATE [TEMP] TRIGGER [IF NOT EXISTS] name [BEFORE|AFTER|INSTEAD OF]
/// DELETE|INSERT|UPDATE [OF columns] ON table`.
fn read_header(sql: &str) -> Option<Header> {
    let mut tokens = tokenize(sql, Dialect::Sqlite);
    tokens.retain(|token| !token.kind.is_trivia());
    let mut words = Words {
        source: sql,
        tokens: &tokens,
        next: 0,
    };
    if !words.eat("CREATE") {
        return None;
    }
    let _temporary = words.eat("TEMP") || words.eat("TEMPORARY");
    if !words.eat("TRIGGER") {
        return None;
    }
    if words.eat("IF") && !(words.eat("NOT") && words.eat("EXISTS")) {
        return None;
    }
    words.name()?;
    // @NOTE: the stored text keeps a schema written before the trigger's name.
    if words.eat(".") {
        words.name()?;
    }
    let timing = read_timing(&mut words)?;
    let event = read_event(&mut words)?;
    if !words.eat("ON") {
        return None;
    }
    words.name()?;
    Some(Header {
        timing,
        event,
        action: words.rest_in_one_line(),
    })
}

/// No timing word means `BEFORE`, SQLite's default.
fn read_timing(words: &mut Words<'_>) -> Option<TriggerTiming> {
    if words.eat("AFTER") {
        return Some(TriggerTiming::After);
    }
    if words.eat("INSTEAD") {
        return words.eat("OF").then_some(TriggerTiming::InsteadOf);
    }
    words.eat("BEFORE");
    Some(TriggerTiming::Before)
}

fn read_event(words: &mut Words<'_>) -> Option<TriggerEvent> {
    if words.eat("DELETE") {
        return Some(TriggerEvent::Delete);
    }
    if words.eat("INSERT") {
        return Some(TriggerEvent::Insert);
    }
    if !words.eat("UPDATE") {
        return None;
    }
    let mut columns = Vec::new();
    if words.eat("OF") {
        columns.push(words.name()?);
        while words.eat(",") {
            columns.push(words.name()?);
        }
    }
    Some(TriggerEvent::Update { columns })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(sql: &str) -> Option<(TriggerTiming, TriggerEvent)> {
        read_header(sql).map(|header| (header.timing, header.event))
    }

    fn update(columns: &[&str]) -> TriggerEvent {
        TriggerEvent::Update {
            columns: columns.iter().map(|&column| column.to_owned()).collect(),
        }
    }

    #[test]
    fn reads_every_form_of_the_header() {
        use TriggerEvent::{Delete, Insert};
        use TriggerTiming::{After, Before, InsteadOf};
        let cases = [
            (
                "CREATE TRIGGER a INSERT ON t BEGIN SELECT 1; END",
                Before,
                Insert,
            ),
            (
                "create temp trigger if not exists a before delete on t begin end",
                Before,
                Delete,
            ),
            (
                "CREATE TRIGGER main.\"after\" AFTER UPDATE ON t BEGIN END",
                After,
                update(&[]),
            ),
            (
                "CREATE TRIGGER [a b] /* c */ INSTEAD -- d\n OF UPDATE OF \"x\"\"y\", [z], `w` ON v",
                InsteadOf,
                update(&["x\"y", "z", "w"]),
            ),
        ];
        for (sql, timing, event) in cases {
            assert_eq!(read(sql), Some((timing, event)), "{sql}");
        }
    }

    #[test]
    fn says_nothing_about_an_unexpected_header() {
        for sql in [
            "",
            "CREATE TABLE t (a)",
            "CREATE TRIGGER a INSTEAD DELETE ON t",
            "CREATE TRIGGER a AFTER TRUNCATE ON t",
            "CREATE TRIGGER a AFTER UPDATE OF ON t",
            "CREATE TRIGGER a IF EXISTS AFTER DELETE ON t",
            "CREATE TRIGGER a AFTER DELETE t",
        ] {
            assert_eq!(read(sql), None, "{sql}");
        }
        let unread = detail("a".to_owned(), "nonsense".to_owned());
        assert_eq!((unread.timing, unread.events), (None, Vec::new()));
        assert_eq!(unread.definition.as_deref(), Some("nonsense"));
    }

    #[test]
    fn the_action_is_what_follows_the_table_in_one_line() {
        let header = read_header(
            "CREATE TRIGGER a AFTER DELETE ON t\r\nWHEN old.x > 0 -- why\r\nBEGIN\r\n  \
             SELECT 'a\nb';\r\nEND",
        )
        .unwrap();
        assert_eq!(
            header.action.as_deref(),
            Some("WHEN old.x > 0 BEGIN SELECT 'a b'; END")
        );
    }
}
