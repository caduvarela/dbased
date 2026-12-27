//! What a run with parameter values is refused for, before anything is claimed or sent
//! (docs/PROJECT.md Part 29).

use dbased_commands::Parameters;
use dbased_sql::{Dialect, ValueRefusal, mixed_marker, parameters_in, value_refusal};

use crate::CoreError;
use crate::bound_sql::bind_values;

/// Refuses the whole run. A run as written, and statements without markers, always pass.
pub(super) fn check_parameters<'a>(
    parameters: &Parameters,
    dialect: Dialect,
    statements: impl IntoIterator<Item = &'a str>,
) -> Result<(), CoreError> {
    let Parameters::Values(values) = parameters else {
        return Ok(());
    };
    let mut marked = false;
    let mut missing: Vec<String> = Vec::new();
    for (index, statement) in statements.into_iter().enumerate() {
        let markers = parameters_in(statement, dialect);
        if markers.is_empty() {
            continue;
        }
        marked = true;
        if let Some(reason) = value_refusal(statement, dialect) {
            let statement = u32::try_from(index).unwrap_or(u32::MAX);
            return Err(CoreError::ParametersNotAllowed { statement, reason });
        }
        if let Some(span) = mixed_marker(statement, dialect) {
            return Err(CoreError::ParameterInvalid(span.text(statement).to_owned()));
        }
        let mut complete = true;
        for marker in markers {
            let name = marker.name(statement);
            let known = values.iter().any(|value| value.name == name);
            complete &= known;
            if !known && !missing.iter().any(|seen| seen == name) {
                missing.push(name.to_owned());
            }
        }
        // @NOTE: what a value is refused for, such as a zero byte, is known before any send.
        if complete {
            bind_values(statement, dialect, values)?;
        }
    }
    if !missing.is_empty() {
        return Err(CoreError::ParametersMissing(missing));
    }
    // @TODO: bind and send the values.
    match marked {
        true => Err(CoreError::NotImplemented("query parameters")),
        false => Ok(()),
    }
}

/// The message of a statement that takes no values.
pub(crate) fn refusal_message(reason: ValueRefusal) -> &'static str {
    match reason {
        ValueRefusal::Statement => {
            "this statement takes no values; write them in the text, or run it as written"
        }
        ValueRefusal::ReadsStatementBefore => {
            "ROW_COUNT(), FOUND_ROWS() and warning counts would not see the statement before; \
             write the values in the text, or run it as written"
        }
    }
}

#[cfg(test)]
mod tests {
    use dbased_commands::{Parameter, ParameterKind, ParameterText, ParameterValue};
    use secrecy::SecretString;

    use super::*;

    fn values(names: &[&str]) -> Parameters {
        let null = |name: &&str| Parameter {
            name: (*name).to_owned(),
            value: ParameterValue::Null,
            secret: false,
        };
        Parameters::Values(names.iter().map(null).collect())
    }

    fn check(parameters: &Parameters, statements: &[&str]) -> Result<(), CoreError> {
        check_parameters(parameters, Dialect::Postgres, statements.iter().copied())
    }

    #[test]
    fn a_run_as_written_or_without_markers_passes() {
        let marked = ["select :a", "set x = :a"];
        assert!(check(&Parameters::AsWritten, &marked).is_ok());
        assert!(check(&values(&[]), &["select 1", "select ':a', $1"]).is_ok());
    }

    #[test]
    fn every_missing_name_is_listed_once_in_order() {
        let statements = ["select :b, :a, :b", "select 1", "select :c, :a"];

        let error = check(&values(&[":a"]), &statements).unwrap_err();

        assert!(
            matches!(&error, CoreError::ParametersMissing(names) if names == &[":b", ":c"]),
            "{error:?}"
        );
    }

    #[test]
    fn a_statement_that_takes_none_and_mixed_markers_are_refused() {
        let error = check(&values(&[]), &["select 1", "set search_path = :a"]).unwrap_err();
        assert!(
            matches!(error, CoreError::ParametersNotAllowed { statement: 1, .. }),
            "{error:?}"
        );

        let error = check(&values(&[":a"]), &["select $1, :a"]).unwrap_err();
        assert!(
            matches!(&error, CoreError::ParameterInvalid(name) if name == "$1"),
            "{error:?}"
        );
    }

    #[test]
    fn a_zero_byte_is_refused_before_anything_is_sent() {
        let text = ParameterText {
            text: SecretString::from("a\0b"),
            kind: ParameterKind::Automatic,
        };
        let parameters = Parameters::Values(vec![Parameter {
            name: ":a".to_owned(),
            value: ParameterValue::One(text),
            secret: false,
        }]);

        let error = check(&parameters, &["select 1", "select :a"]).unwrap_err();

        assert!(
            matches!(&error, CoreError::ParameterInvalid(name) if name == ":a"),
            "{error:?}"
        );
    }

    #[test]
    fn values_for_every_marker_are_not_sent_yet() {
        let error = check(&values(&[":a"]), &["select :a"]).unwrap_err();

        assert!(matches!(error, CoreError::NotImplemented(_)), "{error:?}");
    }
}
