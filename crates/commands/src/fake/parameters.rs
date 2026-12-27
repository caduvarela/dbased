//! The refusals of a run with values, as the Core will make them (docs/PROJECT.md Part 29).
//! What passes runs like any other statement: the fake reads no values.

use dbased_sql::{
    BindError, Dialect, ValueRefusal, bind, mixed_marker, parameters_in, value_refusal,
};
use secrecy::ExposeSecret;

use super::{FakeCore, failed};
use crate::{ErrorKind, Event, Parameter, ParameterRefusal, Parameters, RequestId};

pub(super) fn refusal<'a>(
    request: RequestId,
    parameters: &Parameters,
    dialect: Dialect,
    refuses_postgres: bool,
    statements: impl Iterator<Item = &'a str> + Clone,
) -> Option<Event> {
    let Parameters::Values(values) = parameters else {
        return None;
    };
    for (index, statement) in statements.clone().enumerate() {
        if parameters_in(statement, dialect).is_empty() {
            continue;
        }
        if refuses_postgres && dialect == Dialect::Postgres {
            let message = "this database does not take parameter values yet";
            let kind = ErrorKind::ParametersUnsupported;
            return Some(failed(request, kind, message));
        }
        if let Some(reason) = value_refusal(statement, dialect) {
            let statement = u32::try_from(index).unwrap_or(u32::MAX);
            let reason = match reason {
                ValueRefusal::Statement => ParameterRefusal::Statement,
                ValueRefusal::ReadsStatementBefore => ParameterRefusal::ReadsStatementBefore,
            };
            let kind = ErrorKind::ParametersNotAllowed { statement, reason };
            return Some(failed(request, kind, "this statement takes no values"));
        }
        if let Some(span) = mixed_marker(statement, dialect) {
            return Some(invalid(request, span.text(statement)));
        }
    }
    let missing = missing_names(values, dialect, statements.clone());
    if !missing.is_empty() {
        let message = format!("no value for: {}", missing.join(", "));
        let kind = ErrorKind::ParametersMissing { names: missing };
        return Some(failed(request, kind, &message));
    }
    if let Some(value) = values.iter().find(|value| holds_a_zero_byte(value)) {
        return Some(invalid(request, &value.name));
    }
    let mut statements = statements;
    let unbindable =
        statements.find_map(|statement| unbindable_name(values, dialect, statement))?;
    Some(invalid(request, &unbindable))
}

fn invalid(request: RequestId, name: &str) -> Event {
    let kind = ErrorKind::ParameterInvalid {
        name: name.to_owned(),
    };
    failed(request, kind, "the value of a parameter cannot be sent")
}

fn missing_names<'a>(
    values: &[Parameter],
    dialect: Dialect,
    statements: impl Iterator<Item = &'a str>,
) -> Vec<String> {
    let mut missing: Vec<String> = Vec::new();
    for statement in statements {
        for marker in parameters_in(statement, dialect) {
            let name = marker.name(statement);
            let known = values.iter().any(|value| value.name == name);
            if !known && !missing.iter().any(|seen| seen == name) {
                missing.push(name.to_owned());
            }
        }
    }
    missing
}

fn holds_a_zero_byte(parameter: &Parameter) -> bool {
    let texts = parameter.value.texts();
    texts
        .iter()
        .any(|value| value.text.expose_secret().contains('\0'))
}

/// An empty list, several values where one fits, or too many of them.
fn unbindable_name(values: &[Parameter], dialect: Dialect, statement: &str) -> Option<String> {
    let count_of = |name: &str| {
        let value = values.iter().find(|value| value.name == name)?;
        Some(value.value.count())
    };
    match bind(statement, dialect, count_of).err()? {
        BindError::EmptyList { name }
        | BindError::OneValueOnly { name }
        | BindError::TooManyValues { name } => Some(name),
        BindError::Missing { .. } | BindError::MixedMarkers { .. } => None,
    }
}

/// The values of a run that `sql` names, which are what its history entry is about.
pub(super) fn used_by(
    parameters: &Parameters,
    dialect: Dialect,
    statements: &[&str],
) -> Vec<Parameter> {
    let Parameters::Values(values) = parameters else {
        return Vec::new();
    };
    let named: Vec<&str> = statements
        .iter()
        .flat_map(|statement| {
            parameters_in(statement, dialect)
                .into_iter()
                .map(|marker| marker.name(statement))
        })
        .collect();
    values
        .iter()
        .filter(|value| named.contains(&value.name.as_str()))
        .cloned()
        .collect()
}

impl FakeCore {
    /// Values on Postgres are refused, as by the Core until it can send them.
    pub fn refusing_postgres_values(mut self) -> Self {
        self.refuses_postgres_values = true;
        self
    }

    /// The history of `with_history`, and on top of it a run with a value of each kind and a
    /// secret one.
    pub fn with_parameter_history() -> Self {
        let mut core = Self::with_history();
        core.keep_parameter_sample();
        core
    }
}
