//! `SavedParameter` as the session file and the history write it (docs/PROJECT.md 29.6). A
//! secret one has no `value` at all: the contract's type cannot hold it.

use dbased_commands::{ParameterKind, SavedParameter, SavedParameterText, SavedValue};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(crate) struct ParameterRecord {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<ValueRecord>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ValueRecord {
    Null,
    One(TextRecord),
    Many(Vec<TextRecord>),
}

#[derive(Serialize, Deserialize)]
struct TextRecord {
    text: String,
    kind: KindRecord,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum KindRecord {
    Automatic,
    Text,
    Number,
}

impl From<&SavedParameter> for ParameterRecord {
    fn from(parameter: &SavedParameter) -> Self {
        let record = |value: &SavedParameterText| TextRecord {
            text: value.text.clone(),
            kind: match value.kind {
                ParameterKind::Automatic => KindRecord::Automatic,
                ParameterKind::Text => KindRecord::Text,
                ParameterKind::Number => KindRecord::Number,
            },
        };
        let value = parameter.value.as_ref().map(|value| match value {
            SavedValue::Null => ValueRecord::Null,
            SavedValue::One(value) => ValueRecord::One(record(value)),
            SavedValue::Many(values) => ValueRecord::Many(values.iter().map(record).collect()),
        });
        Self {
            name: parameter.name.clone(),
            value,
        }
    }
}

impl From<ParameterRecord> for SavedParameter {
    fn from(record: ParameterRecord) -> Self {
        let text = |value: TextRecord| SavedParameterText {
            text: value.text,
            kind: match value.kind {
                KindRecord::Automatic => ParameterKind::Automatic,
                KindRecord::Text => ParameterKind::Text,
                KindRecord::Number => ParameterKind::Number,
            },
        };
        let value = record.value.map(|value| match value {
            ValueRecord::Null => SavedValue::Null,
            ValueRecord::One(value) => SavedValue::One(text(value)),
            ValueRecord::Many(values) => SavedValue::Many(values.into_iter().map(text).collect()),
        });
        Self {
            name: record.name,
            value,
        }
    }
}

pub(crate) fn records(parameters: &[SavedParameter]) -> Vec<ParameterRecord> {
    parameters.iter().map(ParameterRecord::from).collect()
}

pub(crate) fn parameters(records: Vec<ParameterRecord>) -> Vec<SavedParameter> {
    records.into_iter().map(SavedParameter::from).collect()
}
