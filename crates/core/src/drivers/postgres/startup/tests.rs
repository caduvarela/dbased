use std::borrow::Cow;
use std::error::Error;
use std::fmt;

use sqlx::error::ErrorKind;

use super::*;

/// An answer to the startup packet, as the server or a pooler would give it.
#[derive(Debug)]
struct Answer(&'static str, &'static str);

impl fmt::Display for Answer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.1)
    }
}

impl Error for Answer {}

impl DatabaseError for Answer {
    fn message(&self) -> &str {
        self.1
    }

    fn code(&self) -> Option<Cow<'_, str>> {
        Some(Cow::Borrowed(self.0))
    }

    fn as_error(&self) -> &(dyn Error + Send + Sync + 'static) {
        self
    }

    fn as_error_mut(&mut self) -> &mut (dyn Error + Send + Sync + 'static) {
        self
    }

    fn into_error(self: Box<Self>) -> Box<dyn Error + Send + Sync + 'static> {
        self
    }

    fn kind(&self) -> ErrorKind {
        ErrorKind::Other
    }
}

fn left_after(code: &'static str, message: &'static str) -> Vec<&'static str> {
    let mut asked = wanted(Some(Duration::from_secs(60)));
    let error = sqlx::Error::Database(Box::new(Answer(code, message)));
    let dropped = drop_refused(&mut asked, &error);
    assert_eq!(dropped, asked.len() < 5, "{message}");
    asked.into_iter().map(|(name, _)| name).collect()
}

#[test]
fn a_server_loses_only_what_it_rejects() {
    let older = left_after(
        "42704",
        "unrecognized configuration parameter \"client_connection_check_interval\"",
    );
    assert_eq!(
        older,
        [
            "extra_float_digits",
            "tcp_keepalives_idle",
            "tcp_keepalives_interval",
            "tcp_keepalives_count",
        ]
    );
    let forbidden = left_after(
        "42501",
        "permission denied to set parameter \"tcp_keepalives_idle\"",
    );
    assert_eq!(forbidden.len(), 4);
    assert!(!forbidden.contains(&"tcp_keepalives_idle"));
}

#[test]
fn a_pooler_that_refuses_one_is_asked_for_none() {
    let pooler = left_after("08P01", "unsupported startup parameter: extra_float_digits");
    let in_options = left_after(
        "08P01",
        "unsupported startup parameter in options: tcp_keepalives_idle",
    );
    let proxy = left_after(
        "0A000",
        "Feature not supported: RDS Proxy currently doesn't support command-line options.",
    );
    assert!(pooler.is_empty() && in_options.is_empty() && proxy.is_empty());
}

#[test]
fn any_other_refusal_is_not_tried_again() {
    let password = left_after("08P01", "password authentication failed");
    let login = left_after("28P01", "password authentication failed for user \"u\"");
    assert_eq!((password.len(), login.len()), (5, 5));
}
