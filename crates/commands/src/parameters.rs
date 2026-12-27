//! The values of a statement's `:name` parameters (docs/PROJECT.md Part 29). Values are sent
//! in `SecretString`; files and the history hold `SavedParameter`, which has no secret one.

use std::fmt;

use secrecy::{ExposeSecret, SecretString};

/// What a run does about the parameters in its text.
#[derive(Debug, Clone)]
pub enum Parameters {
    /// The text goes to the server untouched: "Run as written", or parameters turned off.
    AsWritten,
    /// One per name, over every statement of the run. A statement with a marker that has none
    /// here is refused (`ErrorKind::ParametersMissing`); one that no marker names is unused.
    Values(Vec<Parameter>),
}

#[derive(Debug, Clone)]
pub struct Parameter {
    /// With its prefix, as written: `:id`.
    pub name: String,
    pub value: ParameterValue,
    /// Never saved, logged or shown in clear.
    pub secret: bool,
}

#[derive(Debug, Clone)]
pub enum ParameterValue {
    Null,
    One(ParameterText),
    /// The values of a list, `IN (:ids)`.
    Many(Vec<ParameterText>),
}

#[derive(Debug, Clone)]
pub struct ParameterText {
    pub text: SecretString,
    pub kind: ParameterKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParameterKind {
    /// The database and the place decide.
    Automatic,
    Text,
    Number,
}

/// What files and the history hold of a parameter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedParameter {
    pub name: String,
    /// `None` is a secret: only its name is kept.
    pub value: Option<SavedValue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavedValue {
    Null,
    One(SavedParameterText),
    Many(Vec<SavedParameterText>),
}

#[derive(Clone, PartialEq, Eq)]
pub struct SavedParameterText {
    pub text: String,
    pub kind: ParameterKind,
}

// @NOTE: values are the user's data, so only their length is ever printed.
impl fmt::Debug for SavedParameterText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SavedParameterText")
            .field("length", &self.text.len())
            .field("kind", &self.kind)
            .finish()
    }
}

impl ParameterValue {
    /// How many values the name has, as `dbased_sql::bind` counts them.
    pub fn count(&self) -> usize {
        match self {
            Self::Null | Self::One(_) => 1,
            Self::Many(values) => values.len(),
        }
    }

    /// The texts it holds; none for NULL.
    pub fn texts(&self) -> &[ParameterText] {
        match self {
            Self::Null => &[],
            Self::One(value) => std::slice::from_ref(value),
            Self::Many(values) => values,
        }
    }
}

impl Parameter {
    /// The only way from a value to something a file may hold.
    pub fn saved(&self) -> SavedParameter {
        let exposed = |value: &ParameterText| SavedParameterText {
            text: value.text.expose_secret().to_owned(),
            kind: value.kind,
        };
        let value = (!self.secret).then(|| match &self.value {
            ParameterValue::Null => SavedValue::Null,
            ParameterValue::One(value) => SavedValue::One(exposed(value)),
            ParameterValue::Many(values) => SavedValue::Many(values.iter().map(exposed).collect()),
        });
        SavedParameter {
            name: self.name.clone(),
            value,
        }
    }
}

// @NOTE: servers cut long values they quote, so the start of one is enough to count.
const QUOTED_CHARACTERS: usize = 16;

/// Whether a server's message quotes the value of a secret parameter, so that the history
/// must leave the message out (docs/PROJECT.md 29.4).
pub fn quotes_a_secret(message: &str, values: &[Parameter]) -> bool {
    values
        .iter()
        .filter(|parameter| parameter.secret)
        .flat_map(|parameter| parameter.value.texts())
        .any(|value| {
            let text = value.text.expose_secret();
            let end = text
                .char_indices()
                .nth(QUOTED_CHARACTERS)
                .map_or(text.len(), |(end, _)| end);
            end > 0 && message.contains(&text[..end])
        })
}

impl SavedParameter {
    /// The parameter to run with again; `None` for a secret, whose value was never kept.
    pub fn restored(&self) -> Option<Parameter> {
        let hidden = |value: &SavedParameterText| ParameterText {
            text: SecretString::from(value.text.as_str()),
            kind: value.kind,
        };
        let value = match self.value.as_ref()? {
            SavedValue::Null => ParameterValue::Null,
            SavedValue::One(value) => ParameterValue::One(hidden(value)),
            SavedValue::Many(values) => ParameterValue::Many(values.iter().map(hidden).collect()),
        };
        Some(Parameter {
            name: self.name.clone(),
            value,
            secret: false,
        })
    }

    /// Bytes of the name and the values, which count in `history_entry_kb`.
    pub fn bytes(&self) -> usize {
        let values = match &self.value {
            None | Some(SavedValue::Null) => 0,
            Some(SavedValue::One(value)) => value.text.len(),
            Some(SavedValue::Many(values)) => values.iter().map(|value| value.text.len()).sum(),
        };
        self.name.len() + values
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> ParameterText {
        ParameterText {
            text: SecretString::from(text),
            kind: ParameterKind::Automatic,
        }
    }

    fn parameter(value: ParameterValue, secret: bool) -> Parameter {
        Parameter {
            name: ":a".to_owned(),
            value,
            secret,
        }
    }

    #[test]
    fn a_message_quoting_a_secret_is_seen_also_when_cut() {
        let long = "correct-horse-battery-staple";
        let secret = parameter(ParameterValue::One(text(long)), true);
        let open = parameter(ParameterValue::One(text("plain")), false);
        let empty = parameter(ParameterValue::One(text("")), true);
        let values = [secret, open, empty];

        assert!(quotes_a_secret(
            &format!("invalid input: \"{long}\""),
            &values
        ));
        assert!(quotes_a_secret(
            "duplicate entry 'correct-horse-bat",
            &values
        ));
        assert!(!quotes_a_secret("duplicate entry 'plain'", &values));
        assert!(!quotes_a_secret("syntax error", &values));
    }

    #[test]
    fn a_secret_keeps_only_its_name() {
        let secret = parameter(ParameterValue::One(text("hunter2")), true);

        let saved = secret.saved();

        assert_eq!(saved.value, None);
        assert_eq!(saved.name, ":a");
        assert!(saved.restored().is_none());
        assert!(!format!("{secret:?} {saved:?}").contains("hunter2"));
    }

    #[test]
    fn no_value_is_printed_and_the_others_come_back() {
        for value in [
            ParameterValue::Null,
            ParameterValue::One(text("hunter2")),
            ParameterValue::Many(vec![text("hunter2"), text("")]),
        ] {
            let count = value.count();
            let typed = parameter(value, false);
            let saved = typed.saved();

            let restored = saved.restored().unwrap();

            assert_eq!(restored.value.count(), count);
            assert_eq!(restored.saved(), saved);
            let printed = format!("{typed:?} {saved:?} {restored:?}");
            assert!(!printed.contains("hunter2"), "{printed}");
        }
    }
}
