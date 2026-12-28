//! What a tab remembers of the values of its `:name` parameters (docs/PROJECT.md 29.4), and
//! how they are read from and shown in a field. Secrets live here only, in memory.

use std::sync::Arc;

use dbased_commands::{
    Parameter, ParameterKind, ParameterText, ParameterValue, Parameters, SavedParameter,
};
use secrecy::{ExposeSecret, SecretString};

const SECRET_NAMES: [&str; 5] = ["password", "passwd", "pwd", "secret", "token"];
const STRIP_CHARACTERS: usize = 24;
pub const HIDDEN: &str = "••••";

/// Whether a value of this name is kept out of files and off the screen, unless unmarked.
pub fn is_secret_name(name: &str) -> bool {
    let name = name.to_lowercase();
    SECRET_NAMES.iter().any(|secret| name.ends_with(secret))
}

#[derive(Debug, Clone)]
pub struct Known {
    pub name: String,
    pub secret: bool,
    /// `None` is a secret of an earlier session, which is asked for again.
    pub value: Option<ParameterValue>,
}

impl Known {
    fn saved(&self) -> SavedParameter {
        let kept = self.value.clone().filter(|_| !self.secret);
        match kept {
            Some(value) => Parameter {
                name: self.name.clone(),
                value,
                secret: false,
            }
            .saved(),
            None => SavedParameter {
                name: self.name.clone(),
                value: None,
            },
        }
    }
}

/// What stays under the editor's toolbar after a run with values.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Strip {
    pub entries: Vec<StripEntry>,
    /// The run covered the whole script, so that asking again covers it too.
    pub all: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StripEntry {
    pub name: String,
    pub shown: ShownValue,
}

/// A value as the strip and the history show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShownValue {
    Null,
    /// Cut when long.
    Text(String),
    Several(usize),
    Hidden,
}

#[derive(Debug, Clone)]
pub struct TabParameters {
    known: Vec<Known>,
    /// Off for a tab whose text is to be sent as written.
    pub asks: bool,
    pub strip: Strip,
}

impl Default for TabParameters {
    fn default() -> Self {
        Self {
            known: Vec::new(),
            asks: true,
            strip: Strip::default(),
        }
    }
}

// @NOTE: compares what may be saved, and never two secrets.
impl PartialEq for TabParameters {
    fn eq(&self, other: &Self) -> bool {
        self.asks == other.asks && self.strip == other.strip && self.saved() == other.saved()
    }
}

impl TabParameters {
    pub fn known(&self, name: &str) -> Option<&Known> {
        self.known.iter().find(|known| known.name == name)
    }

    pub fn secret(&self, name: &str) -> bool {
        self.known(name)
            .map_or_else(|| is_secret_name(name), |known| known.secret)
    }

    pub fn restore(&mut self, saved: &[SavedParameter], asks: bool) {
        self.asks = asks;
        self.strip = Strip::default();
        self.known = saved
            .iter()
            .map(|saved| Known {
                name: saved.name.clone(),
                secret: saved.value.is_none(),
                value: saved.restored().map(|parameter| parameter.value),
            })
            .collect();
    }

    pub fn saved(&self) -> Vec<SavedParameter> {
        self.known.iter().map(Known::saved).collect()
    }

    pub fn remember(&mut self, values: &[Parameter]) {
        for value in values {
            let known = Known {
                name: value.name.clone(),
                secret: value.secret,
                value: Some(value.value.clone()),
            };
            match self.known.iter_mut().find(|old| old.name == value.name) {
                Some(old) => *old = known,
                None => self.known.push(known),
            }
        }
    }

    /// The values for `names`; `None` when one of them has to be asked for.
    pub fn values_for(&self, names: &[String]) -> Option<Vec<Parameter>> {
        names
            .iter()
            .map(|name| {
                let known = self.known(name)?;
                Some(Parameter {
                    name: name.clone(),
                    value: known.value.clone()?,
                    secret: known.secret,
                })
            })
            .collect()
    }
}

/// The values of one run, kept to export and count its results again. Cloning shares them.
#[derive(Debug, Clone, Default)]
pub struct RunValues(Option<Arc<Vec<Parameter>>>);

// @NOTE: the same run or not; the values themselves are never compared.
impl PartialEq for RunValues {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(mine), Some(theirs)) => Arc::ptr_eq(mine, theirs),
            (None, None) => true,
            _ => false,
        }
    }
}

impl Eq for RunValues {}

impl RunValues {
    pub const AS_WRITTEN: Self = Self(None);

    pub fn new(values: Vec<Parameter>) -> Self {
        Self(Some(Arc::new(values)))
    }

    pub fn list(&self) -> Option<&[Parameter]> {
        self.0.as_deref().map(Vec::as_slice)
    }

    pub fn to_parameters(&self) -> Parameters {
        match self.list() {
            Some(values) => Parameters::Values(values.to_vec()),
            None => Parameters::AsWritten,
        }
    }

    /// What the strip says about this run; a secret shows as dots, as in the history.
    pub fn strip(&self, all: bool) -> Strip {
        let values = self.list().unwrap_or_default();
        let entries = values
            .iter()
            .map(|parameter| StripEntry {
                name: bare(&parameter.name).to_string(),
                shown: if parameter.secret {
                    ShownValue::Hidden
                } else {
                    shown_value(&parameter.value)
                },
            })
            .collect();
        Strip { entries, all }
    }
}

/// A name without its prefix, as it is shown.
pub fn bare(name: &str) -> &str {
    name.strip_prefix([':', '@', '$']).unwrap_or(name)
}

fn shown_value(value: &ParameterValue) -> ShownValue {
    match value {
        ParameterValue::Null => ShownValue::Null,
        ParameterValue::One(value) => ShownValue::Text(cut(value.text.expose_secret())),
        ParameterValue::Many(values) => match values.as_slice() {
            [only] => ShownValue::Text(cut(only.text.expose_secret())),
            several => ShownValue::Several(several.len()),
        },
    }
}

pub fn shown_saved(saved: &SavedParameter) -> ShownValue {
    saved.restored().map_or(ShownValue::Hidden, |parameter| {
        shown_value(&parameter.value)
    })
}

/// One line of at most a few characters.
fn cut(text: &str) -> String {
    if text.is_empty() {
        return "\"\"".to_string();
    }
    let line: String = text
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    match line.char_indices().nth(STRIP_CHARACTERS) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

/// The values of a list: one per line or separated by commas, quoted as in CSV to hold one.
pub fn split_list(text: &str) -> Vec<String> {
    let mut values = Vec::new();
    let mut characters = text.chars().peekable();
    let mut current = String::new();
    let mut quoted = false;
    let mut was_quoted = false;
    let mut finish = |current: &mut String, was_quoted: &mut bool| {
        let value = if *was_quoted {
            std::mem::take(current)
        } else {
            std::mem::take(current).trim().to_string()
        };
        if *was_quoted || !value.is_empty() {
            values.push(value);
        }
        *was_quoted = false;
    };
    while let Some(character) = characters.next() {
        match character {
            '"' if quoted && characters.peek() == Some(&'"') => {
                characters.next();
                current.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if current.trim().is_empty() && !was_quoted => {
                current.clear();
                quoted = true;
                was_quoted = true;
            }
            ',' | '\n' if !quoted => finish(&mut current, &mut was_quoted),
            '\r' if !quoted => {}
            // @NOTE: blanks after a closing quote belong to nothing.
            _ if was_quoted && !quoted && character.is_whitespace() => {}
            _ => current.push(character),
        }
    }
    finish(&mut current, &mut was_quoted);
    values
}

/// What a field shows for `values`, which `split_list` reads back.
pub fn join_list<'a>(values: impl IntoIterator<Item = &'a str>) -> String {
    let written = values.into_iter().map(|value| {
        let plain =
            !value.is_empty() && value.trim() == value && !value.contains([',', '\n', '\r', '"']);
        if plain {
            value.to_string()
        } else {
            format!("\"{}\"", value.replace('"', "\"\""))
        }
    });
    written.collect::<Vec<_>>().join("\n")
}

/// One value of a field, with the kind the row has.
pub fn parameter_text(text: &str, kind: ParameterKind) -> ParameterText {
    ParameterText {
        text: SecretString::from(text),
        kind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parameter(name: &str, text: &str, secret: bool) -> Parameter {
        Parameter {
            name: name.to_string(),
            value: ParameterValue::One(parameter_text(text, ParameterKind::Automatic)),
            secret,
        }
    }

    #[test]
    fn a_list_is_one_per_line_or_comma_with_quotes_as_in_csv() {
        assert_eq!(split_list("1, 2,3\n4\r\n\n5,"), ["1", "2", "3", "4", "5"]);
        assert_eq!(split_list("\"a, b\" , c"), ["a, b", "c"]);
        assert_eq!(split_list("\"say \"\"hi\"\"\",\"\""), ["say \"hi\"", ""]);
        assert_eq!(split_list("5\" pipe"), ["5\" pipe"]);
        assert!(split_list(" \n , ").is_empty());
    }

    #[test]
    fn a_joined_list_reads_back() {
        let values = ["plain", "a, b", "", " spaced ", "two\nlines", "\"q\""];

        assert_eq!(split_list(&join_list(values)), values);
    }

    #[test]
    fn names_that_end_like_a_secret_are_one() {
        for name in [
            ":password",
            ":userPassword",
            ":api_token",
            ":PWD",
            ":secret",
        ] {
            assert!(is_secret_name(name), "{name}");
        }
        for name in [":id", ":token_id", ":passwords"] {
            assert!(!is_secret_name(name), "{name}");
        }
    }

    #[test]
    fn a_secret_is_saved_by_name_and_asked_for_again() {
        let mut tab = TabParameters::default();
        tab.remember(&[
            parameter(":id", "7", false),
            parameter(":token", "hunter2", true),
        ]);
        let names = vec![":id".to_string(), ":token".to_string()];
        assert!(tab.values_for(&names).is_some());

        let saved = tab.saved();
        let mut restored = TabParameters::default();
        restored.restore(&saved, true);

        assert!(!format!("{saved:?} {tab:?}").contains("hunter2"));
        assert!(restored.values_for(&names).is_none());
        assert!(restored.values_for(&names[..1]).is_some());
        assert!(restored.secret(":token"));
    }

    #[test]
    fn the_strip_shows_a_secret_as_dots_and_cuts_long_values() {
        let long = "x".repeat(40);
        let values = RunValues::new(vec![
            parameter(":note", &long, false),
            parameter(":password", "hunter2", true),
        ]);

        let strip = values.strip(false);

        let expected = ShownValue::Text(format!("{}…", "x".repeat(STRIP_CHARACTERS)));
        assert_eq!(strip.entries.len(), 2);
        assert_eq!(strip.entries[0].shown, expected);
        assert_eq!(strip.entries[0].name, "note");
    }
}
