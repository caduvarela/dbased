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
    let mut missing: Vec<String> = Vec::new();
    for (index, statement) in statements.into_iter().enumerate() {
        let markers = parameters_in(statement, dialect);
        if markers.is_empty() {
            continue;
        }
        if !sends_values(dialect) {
            return Err(CoreError::ParametersUnsupported);
        }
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
    Ok(())
}

// @TODO: Postgres joins here and in its session's `execute`, once our sqlx-postgres sends
// values for rows in text (OPEN-58).
fn sends_values(dialect: Dialect) -> bool {
    dialect != Dialect::Postgres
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
        check_parameters(parameters, Dialect::MySql, statements.iter().copied())
    }

    #[test]
    fn a_run_as_written_or_without_markers_passes() {
        let marked = ["select :a", "set x = :a"];
        assert!(check(&Parameters::AsWritten, &marked).is_ok());
        assert!(check(&values(&[]), &["select 1", "select ':a', ?"]).is_ok());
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
        let error = check(&values(&[]), &["select 1", "create view v as select :a"]).unwrap_err();
        assert!(
            matches!(error, CoreError::ParametersNotAllowed { statement: 1, .. }),
            "{error:?}"
        );

        let error = check(&values(&[":a"]), &["select ?, :a"]).unwrap_err();
        assert!(
            matches!(&error, CoreError::ParameterInvalid(name) if name == "?"),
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
    fn mysql_and_sqlite_send_values_and_postgres_does_not_yet() {
        for dialect in [Dialect::MySql, Dialect::Sqlite] {
            assert!(check_parameters(&values(&[":a"]), dialect, ["select :a"]).is_ok());
        }

        let refused = check_parameters(&values(&[]), Dialect::Postgres, ["select :a"]);

        assert!(
            matches!(refused, Err(CoreError::ParametersUnsupported)),
            "{refused:?}"
        );
        let without = check_parameters(&values(&[]), Dialect::Postgres, ["select 1"]);
        assert!(without.is_ok());
    }
}
