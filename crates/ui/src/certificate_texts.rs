//! Why a server was not accepted, with the names and dates of its certificate
//! (docs/PROJECT.md 28.1).

use std::time::{SystemTime, UNIX_EPOCH};

use dbased_commands::{ErrorInfo, ErrorKind, IdentityProblem, ServerEndpoint, TlsMode};

use crate::state::is_this_computer;

/// A certificate may list hundreds of names, of any length.
const SHOWN_NAMES: usize = 4;
const NAME_CHARACTERS: usize = 80;
const SECONDS_PER_DAY: u64 = 86_400;

/// The message for a failed connect to `server`.
pub fn refusal(error: &ErrorInfo, server: &ServerEndpoint) -> String {
    if error.kind == ErrorKind::TlsUnsupported && server.tls == TlsMode::VerifyFull {
        if is_this_computer(&server.host, server.ssh.is_some()) {
            return tr!("error.tls_missing_here");
        }
        let address = format!("{}:{}", server.host.trim(), server.port);
        return tr!("error.tls_missing_verified", address = address);
    }
    certificate(error, Some(&server.host)).unwrap_or_else(|| crate::i18n::error_message(error))
}

/// `None` when the error is not about a certificate.
pub fn certificate(error: &ErrorInfo, host: Option<&str>) -> Option<String> {
    let (names, valid_from, valid_until) = match error.identity.as_deref() {
        Some(IdentityProblem::Certificate {
            names,
            valid_from,
            valid_until,
        }) => (names.as_slice(), *valid_from, *valid_until),
        _ => (&[][..], None, None),
    };
    Some(match error.kind {
        ErrorKind::TlsUnknownAuthority => tr!("error.tls_unknown_authority"),
        ErrorKind::TlsWrongName => wrong_name(names, host),
        ErrorKind::TlsExpired => outside_dates(valid_from, valid_until, SystemTime::now()),
        ErrorKind::TlsSelfSigned => tr!("error.tls_self_signed"),
        _ => return None,
    })
}

fn wrong_name(names: &[String], host: Option<&str>) -> String {
    if names.is_empty() {
        return tr!("error.tls_no_name");
    }
    let names = listed(names);
    match host {
        Some(host) => tr!("error.tls_wrong_name_host", names = names, host = host),
        None => tr!("error.tls_wrong_name", names = names),
    }
}

fn listed(names: &[String]) -> String {
    let mut shown: Vec<String> = names
        .iter()
        .take(SHOWN_NAMES)
        .map(|name| {
            name.chars()
                .filter(|character| !character.is_control())
                .take(NAME_CHARACTERS)
                .collect()
        })
        .collect();
    if names.len() > SHOWN_NAMES {
        shown.push("…".to_string());
    }
    shown.join(", ")
}

/// The Core may bring only the date that was crossed, or both.
fn outside_dates(from: Option<SystemTime>, until: Option<SystemTime>, now: SystemTime) -> String {
    let early = from.filter(|from| *from > now || until.is_none());
    if let Some(date) = early.and_then(date) {
        return tr!("error.tls_not_yet_valid", date = date);
    }
    match until.and_then(date) {
        Some(date) => tr!("error.tls_expired_on", date = date),
        None => tr!("error.tls_expired"),
    }
}

/// The day in UTC, written as the language writes dates.
fn date(time: SystemTime) -> Option<String> {
    let seconds = time.duration_since(UNIX_EPOCH).ok()?.as_secs();
    let (year, month, day) = civil_date(seconds / SECONDS_PER_DAY);
    Some(tr!(
        "tls.date",
        year = year,
        month = format!("{month:02}"),
        day = format!("{day:02}")
    ))
}

/// Year, month and day of a count of days since 1970-01-01.
fn civil_date(days: u64) -> (u64, u64, u64) {
    // @NOTE: counted from 1 March of year 0, so that the leap day ends each cycle.
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn days_become_calendar_dates() {
        assert_eq!(civil_date(0), (1970, 1, 1));
        assert_eq!(civil_date(11_016), (2000, 2, 29));
        assert_eq!(civil_date(18_627), (2020, 12, 31));
        assert_eq!(civil_date(18_628), (2021, 1, 1));
    }

    #[test]
    fn the_date_that_was_crossed_is_told() {
        let now = at(1_800_000_000);
        let (past, future) = (at(1_609_459_200), at(4_102_444_800));

        let expired = outside_dates(None, Some(past), now);
        let fake_expired = outside_dates(Some(at(0)), Some(past), now);
        let not_yet = outside_dates(Some(future), None, now);
        let skewed = outside_dates(Some(past), None, now);

        assert!(expired.contains("expired on 2021-01-01"), "{expired}");
        assert_eq!(fake_expired, expired);
        assert!(not_yet.contains("valid from 2100-01-01"), "{not_yet}");
        assert!(skewed.contains("valid from 2021-01-01"), "{skewed}");
        assert!(outside_dates(None, None, now).contains("clock"));
    }

    #[test]
    fn many_and_hostile_names_are_cut_short() {
        let names: Vec<String> = (0..9)
            .map(|n| format!("a{n}\n{}", "x".repeat(200)))
            .collect();

        let shown = listed(&names);

        assert!(!shown.contains('\n'));
        assert!(shown.ends_with("…"));
        assert!(shown.chars().count() < SHOWN_NAMES * (NAME_CHARACTERS + 2) + 2);
    }
}
