//! Cuts passwords out of `SHOW GRANTS`, where servers before 8.0 and MariaDB print them after
//! `IDENTIFIED` (docs/PROJECT.md 33.2).

/// `grant` without what `IDENTIFIED` introduces. When in doubt, more is cut: a hash may hold
/// quotes and backslashes, and whether a backslash escapes depends on the server's `sql_mode`.
pub(super) fn without_passwords(grant: &str) -> String {
    let Some(first_seen) = grant.to_ascii_uppercase().find("IDENTIFIED") else {
        return grant.to_owned();
    };
    let readings = [read(grant, true), read(grant, false)];
    let unsure = readings.iter().any(|reading| !reading.closed);
    let start = if unsure {
        Some(first_seen)
    } else {
        readings.iter().filter_map(Reading::identified).min()
    };
    // @NOTE: only within quotes, such as a database named `identified`.
    let Some(start) = start else {
        return grant.to_owned();
    };
    let kept = grant.get(..start).unwrap_or_default().trim_end();
    match clause_after(&readings, start) {
        Some(end) => format!("{kept} {}", grant.get(end..).unwrap_or_default()),
        None if grant.ends_with(" WITH GRANT OPTION") => format!("{kept} WITH GRANT OPTION"),
        None => kept.to_owned(),
    }
}

/// Where the clause after the password starts, only if both readings agree on it.
fn clause_after(readings: &[Reading; 2], start: usize) -> Option<usize> {
    let [escaped, plain] = readings;
    if !escaped.closed || !plain.closed {
        return None;
    }
    let end = escaped.next_clause(start)?;
    (plain.next_clause(start) == Some(end)).then_some(end)
}

/// The words outside quotes, in capitals, with where each starts.
struct Reading {
    words: Vec<(usize, String)>,
    /// Whether every quote was closed.
    closed: bool,
}

impl Reading {
    fn identified(&self) -> Option<usize> {
        let found = self.words.iter().find(|(_, word)| word == "IDENTIFIED")?;
        Some(found.0)
    }

    fn next_clause(&self, after: usize) -> Option<usize> {
        let mut words = self.words.iter().filter(|(at, _)| *at > after).peekable();
        while let Some((at, word)) = words.next() {
            let next = words.peek().map_or("", |(_, next)| next.as_str());
            let is_option = next == "GRANT" || next == "ADMIN" || next.starts_with("MAX_");
            if word == "REQUIRE" || (word == "WITH" && is_option) {
                return Some(*at);
            }
        }
        None
    }
}

fn read(text: &str, backslash_escapes: bool) -> Reading {
    let mut words: Vec<(usize, String)> = Vec::new();
    let mut characters = text.char_indices().peekable();
    let is_word = |character: char| character.is_alphanumeric() || character == '_';
    while let Some((at, character)) = characters.next() {
        if matches!(character, '\'' | '"' | '`') {
            let escapes = backslash_escapes && character != '`';
            let mut closed = false;
            while let Some((_, inner)) = characters.next() {
                if escapes && inner == '\\' {
                    characters.next();
                } else if inner == character
                    && characters.next_if(|(_, next)| *next == character).is_none()
                {
                    closed = true;
                    break;
                }
            }
            if !closed {
                return Reading { words, closed };
            }
        } else if is_word(character) {
            let mut word = character.to_ascii_uppercase().to_string();
            while let Some((_, next)) = characters.next_if(|(_, next)| is_word(*next)) {
                word.push(next.to_ascii_uppercase());
            }
            words.push((at, word));
        }
    }
    Reading {
        words,
        closed: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "GRANT USAGE ON *.* TO 'u'@'%'";

    fn cut(tail: &str) -> String {
        without_passwords(&format!("{START}{tail}"))
    }

    #[test]
    fn a_grant_without_a_password_is_untouched() {
        for grant in [
            "GRANT SELECT ON `shop`.* TO `u`@`%`",
            "GRANT SELECT ON `identified`.`by` TO `u`@`%` WITH GRANT OPTION",
            "GRANT `reader`@`%` TO `u`@`%`",
        ] {
            assert_eq!(without_passwords(grant), grant);
        }
    }

    #[test]
    fn every_form_of_the_clause_is_cut() {
        for tail in [
            " IDENTIFIED BY PASSWORD '*94BDCEBE19083CE2A1F959FD02F964C7AF4CFC29'",
            " IDENTIFIED BY PASSWORD <secret>",
            " identified by 'secret'",
            " IDENTIFIED WITH 'mysql_native_password' AS '*94BDCEBE'",
            " IDENTIFIED WITH caching_sha2_password AS '$A$005$\\'x\\\\'",
            " IDENTIFIED VIA ed25519 USING 'secret' OR mysql_native_password USING '*AB'",
            " IDENTIFIED BY 'sec''ret'",
        ] {
            assert_eq!(cut(tail), START, "{tail}");
        }
    }

    #[test]
    fn the_clauses_after_it_stay() {
        let tail = " IDENTIFIED BY PASSWORD '*AB' REQUIRE SSL WITH GRANT OPTION";
        assert_eq!(cut(tail), format!("{START} REQUIRE SSL WITH GRANT OPTION"));
        let tail = " IDENTIFIED WITH 'p' AS 'secret' WITH MAX_USER_CONNECTIONS 2";
        assert_eq!(cut(tail), format!("{START} WITH MAX_USER_CONNECTIONS 2"));
        let tail = " IDENTIFIED WITH 'p' AS 'secret' WITH GRANT OPTION";
        assert_eq!(cut(tail), format!("{START} WITH GRANT OPTION"));
    }

    // @NOTE: under one reading the quote closes early and the rest of the hash looks like words.
    #[test]
    fn a_hash_that_reads_two_ways_leaves_nothing_of_itself() {
        for tail in [
            " IDENTIFIED BY 'a\\' REQUIRE secret'",
            " IDENTIFIED BY 'a\\\\' REQUIRE secret '",
            " IDENTIFIED BY 'unterminated REQUIRE secret",
        ] {
            assert!(!cut(tail).contains("secret"), "{tail}: {}", cut(tail));
        }
    }

    #[test]
    fn a_name_with_quotes_does_not_hide_the_clause() {
        let grant = "GRANT USAGE ON *.* TO `a``b\\`@`%` IDENTIFIED BY 'secret'";
        assert_eq!(
            without_passwords(grant),
            "GRANT USAGE ON *.* TO `a``b\\`@`%`"
        );
        let grant = "GRANT USAGE ON *.* TO 'a\\'@'%' IDENTIFIED BY 'secret'";
        assert!(!without_passwords(grant).contains("secret"));
    }
}
