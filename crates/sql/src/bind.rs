//! Puts the database's own markers where the names are (docs/PROJECT.md 29.2). The values
//! never come near the text: only how many each name has.

use std::collections::HashMap;
use std::fmt::Write;

use crate::params::{Marker, MarkerPlace, is_name, parameters_in};
use crate::scanner::Scanner;
use crate::token::{Dialect, ParameterKind, Span, TokenKind};

// @NOTE: the ceilings of the protocols, and SQLite's default.
const SERVER_VALUE_LIMIT: usize = 65_535;
// @NOTE: one fewer, as the text is bound by the same `SET` as the values.
const MYSQL_VALUE_LIMIT: usize = SERVER_VALUE_LIMIT - 1;
const SQLITE_VALUE_LIMIT: usize = 32_766;

/// A statement as it is sent, and what to bind to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bound {
    /// The text as typed with nothing but the markers changed, on the same lines.
    pub sql: String,
    /// What to bind, in the order of the database's markers: `$n` and `?n` count from 1.
    pub values: Vec<ValueSlot>,
    pub positions: PositionMap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueSlot {
    /// With its prefix.
    pub name: String,
    /// Which of the name's values; 0 when it has one.
    pub item: usize,
    /// A Postgres marker before `IS NULL`, which the server cannot type: send it as text.
    pub null_test: bool,
    /// The marker is the number of a `LIMIT` or `OFFSET`, which MySQL takes only as a number.
    pub limit: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindError {
    Missing {
        name: String,
    },
    EmptyList {
        name: String,
    },
    /// Several values for a name that stands where only one fits.
    OneValueOnly {
        name: String,
    },
    TooManyValues {
        name: String,
    },
    /// `?`, `$1` or `?1` beside names: our markers would take its number.
    MixedMarkers {
        marker: String,
    },
}

/// Turns character positions in [`Bound::sql`] back into positions in the text as typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PositionMap {
    replaced: Vec<Replaced>,
}

/// One marker, in characters from the start of each text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Replaced {
    sent: Span,
    typed: Span,
}

impl PositionMap {
    /// Takes and gives 1-based character positions, as database errors count them. Inside a
    /// replaced marker it gives where the name starts.
    pub fn typed_position(&self, sent_position: u32) -> u32 {
        let offset = (sent_position as usize).saturating_sub(1);
        let before = self
            .replaced
            .partition_point(|replaced| replaced.sent.start <= offset);
        let Some(replaced) = before.checked_sub(1).map(|index| self.replaced[index]) else {
            return sent_position;
        };
        let typed = match replaced.sent.contains(offset) {
            true => replaced.typed.start,
            false => replaced.typed.end + (offset - replaced.sent.end),
        };
        u32::try_from(typed + 1).unwrap_or(u32::MAX)
    }
}

/// The first `?`, `$1` or `?1` of a statement that also has names.
pub fn mixed_marker(statement: &str, dialect: Dialect) -> Option<Span> {
    if parameters_in(statement, dialect).is_empty() {
        return None;
    }
    positional_marker(statement, dialect)
}

fn positional_marker(statement: &str, dialect: Dialect) -> Option<Span> {
    Scanner::new(statement, dialect)
        .find(|token| match token.kind {
            TokenKind::Parameter(ParameterKind::Numbered) => true,
            // @NOTE: on Postgres `?` is an operator of `jsonb`.
            TokenKind::Parameter(ParameterKind::Anonymous) => dialect != Dialect::Postgres,
            TokenKind::Parameter(ParameterKind::Named) => !is_name(statement, token.span),
            _ => false,
        })
        .map(|token| token.span)
}

/// Binds one statement. `count_of` says how many values a name has: 1 for one or NULL, the
/// length of a list, `None` for no value.
pub fn bind(
    statement: &str,
    dialect: Dialect,
    count_of: impl Fn(&str) -> Option<usize>,
) -> Result<Bound, BindError> {
    let markers = parameters_in(statement, dialect);
    if !markers.is_empty()
        && let Some(span) = positional_marker(statement, dialect)
    {
        let marker = span.text(statement).to_owned();
        return Err(BindError::MixedMarkers { marker });
    }
    let mut binder = Binder::new(statement, dialect);
    for marker in &markers {
        let name = marker.name(statement);
        let Some(count) = count_of(name) else {
            return Err(BindError::Missing { name: name.into() });
        };
        binder.replace(marker, name, count)?;
    }
    Ok(binder.finish())
}

struct Binder<'a> {
    statement: &'a str,
    dialect: Dialect,
    sql: String,
    values: Vec<ValueSlot>,
    /// The number of a name's first value, where its uses share one.
    numbers: HashMap<&'a str, usize>,
    positions: PositionMap,
    /// How far of the typed text is copied, in bytes and in characters.
    copied: usize,
    typed_characters: usize,
    sent_characters: usize,
}

impl<'a> Binder<'a> {
    fn new(statement: &'a str, dialect: Dialect) -> Self {
        Self {
            statement,
            dialect,
            sql: String::with_capacity(statement.len()),
            values: Vec::new(),
            numbers: HashMap::new(),
            positions: PositionMap::default(),
            copied: 0,
            typed_characters: 0,
            sent_characters: 0,
        }
    }

    fn replace(&mut self, marker: &Marker, name: &'a str, count: usize) -> Result<(), BindError> {
        let owned = || name.to_owned();
        if count == 0 {
            return Err(BindError::EmptyList { name: owned() });
        }
        let takes_several = matches!(marker.place, MarkerPlace::List | MarkerPlace::NullTest);
        if count > 1 && !takes_several {
            return Err(BindError::OneValueOnly { name: owned() });
        }
        if count > self.limit() {
            return Err(BindError::TooManyValues { name: owned() });
        }
        let text = self.markers_for(marker.place, name, count);
        if self.values.len() > self.limit() {
            return Err(BindError::TooManyValues { name: owned() });
        }
        self.write(marker.span, &text);
        Ok(())
    }

    fn limit(&self) -> usize {
        match self.dialect {
            Dialect::Postgres => SERVER_VALUE_LIMIT,
            Dialect::MySql => MYSQL_VALUE_LIMIT,
            Dialect::Sqlite => SQLITE_VALUE_LIMIT,
        }
    }

    /// Records the values one use of a name binds and gives the markers that take them.
    fn markers_for(&mut self, place: MarkerPlace, name: &'a str, count: usize) -> String {
        // @NOTE: a test for NULL takes one marker, and any value of a list answers it.
        let written = if place == MarkerPlace::NullTest {
            1
        } else {
            count
        };
        match self.dialect {
            Dialect::MySql => {
                self.add_values(name, written, false, place == MarkerPlace::Limit);
                vec!["?"; written].join(", ")
            }
            Dialect::Postgres if place == MarkerPlace::NullTest => {
                self.add_values(name, 1, true, false);
                format!("${}", self.values.len())
            }
            Dialect::Postgres => numbered('$', self.shared_number(name, count), written),
            Dialect::Sqlite => numbered('?', self.shared_number(name, count), written),
        }
    }

    fn shared_number(&mut self, name: &'a str, count: usize) -> usize {
        if let Some(number) = self.numbers.get(name) {
            return *number;
        }
        let number = self.values.len() + 1;
        self.add_values(name, count, false, false);
        self.numbers.insert(name, number);
        number
    }

    fn add_values(&mut self, name: &str, count: usize, null_test: bool, limit: bool) {
        self.values.extend((0..count).map(|item| ValueSlot {
            name: name.to_owned(),
            item,
            null_test,
            limit,
        }));
    }

    fn write(&mut self, span: Span, text: &str) {
        let between = &self.statement[self.copied..span.start];
        let between_characters = between.chars().count();
        let typed_start = self.typed_characters + between_characters;
        let sent_start = self.sent_characters + between_characters;
        self.typed_characters = typed_start + span.text(self.statement).chars().count();
        self.sent_characters = sent_start + text.len();
        self.positions.replaced.push(Replaced {
            typed: Span {
                start: typed_start,
                end: self.typed_characters,
            },
            sent: Span {
                start: sent_start,
                end: self.sent_characters,
            },
        });
        self.sql.push_str(between);
        self.sql.push_str(text);
        self.copied = span.end;
    }

    fn finish(mut self) -> Bound {
        self.sql.push_str(&self.statement[self.copied..]);
        Bound {
            sql: self.sql,
            values: self.values,
            positions: self.positions,
        }
    }
}

/// `$3, $4` for two values from number 3.
fn numbered(prefix: char, first: usize, count: usize) -> String {
    let mut text = String::new();
    for number in first..first + count {
        if number > first {
            text.push_str(", ");
        }
        // @NOTE: writing to a `String` cannot fail.
        let _ = write!(text, "{prefix}{number}");
    }
    text
}
