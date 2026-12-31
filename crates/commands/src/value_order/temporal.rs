//! Dates and times as servers write them, as a point to compare: offsets count.

/// Nanoseconds from year zero, counted on the civil calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Instant(i128);

const SECOND: i128 = 1_000_000_000;

impl Instant {
    /// `YYYY-MM-DD`, `HH:MM:SS[.f]` or both, with an offset and `BC` when written, and
    /// `infinity`.
    pub(super) fn parse(text: &str) -> Option<Self> {
        match text {
            "infinity" => return Some(Self(i128::MAX)),
            "-infinity" => return Some(Self(i128::MIN)),
            _ => {}
        }
        let (text, before_christ) = match text.strip_suffix(" BC") {
            Some(rest) => (rest, true),
            None => (text, false),
        };
        let (date, time) = split(text);
        let days = match date {
            Some(date) => days(date, before_christ)?,
            None => 0,
        };
        let nanos = match time {
            Some(time) => time_of_day(time)?,
            None if date.is_some() => 0,
            None => return None,
        };
        Some(Self(i128::from(days) * 86_400 * SECOND + nanos))
    }
}

fn split(text: &str) -> (Option<&str>, Option<&str>) {
    if let Some((date, time)) = text.split_once([' ', 'T']) {
        return (Some(date), Some(time));
    }
    if text.contains(':') {
        (None, Some(text))
    } else {
        (Some(text), None)
    }
}

/// Days of the proleptic Gregorian calendar, from the civil date.
fn days(date: &str, before_christ: bool) -> Option<i64> {
    let mut parts = date.splitn(3, '-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    let year = if before_christ { 1 - year } else { year };
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let month_from_march = (month + 9) % 12;
    let of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let day_of_era = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    Some(era.checked_mul(146_097)? + day_of_era)
}

/// Nanoseconds from midnight, with the offset taken out. A MySQL `TIME` may be negative and
/// pass 24 hours.
fn time_of_day(text: &str) -> Option<i128> {
    let (negative, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (clock, offset) = match text.find(['+', '-', 'Z']) {
        Some(at) => (&text[..at], &text[at..]),
        None => (text, ""),
    };
    let (clock, fraction) = clock.split_once('.').unwrap_or((clock, ""));
    let mut seconds: i128 = 0;
    let mut fields = 0;
    for field in clock.split(':') {
        seconds = seconds * 60 + i128::from(field.parse::<u32>().ok()?);
        fields += 1;
    }
    if !(2..=3).contains(&fields) {
        return None;
    }
    if fields == 2 {
        seconds *= 60;
    }
    let nanos = seconds * SECOND + nanos_of(fraction)?;
    let signed = if negative { -nanos } else { nanos };
    Some(signed - offset_nanos(offset)?)
}

fn nanos_of(fraction: &str) -> Option<i128> {
    if fraction.is_empty() {
        return Some(0);
    }
    let digits = fraction.get(..fraction.len().min(9))?;
    let value: i128 = digits.parse().ok()?;
    Some(value * 10_i128.pow(9 - digits.len() as u32))
}

/// `+02`, `-03:30`, `Z`, or nothing.
fn offset_nanos(offset: &str) -> Option<i128> {
    if offset.is_empty() || offset == "Z" {
        return Some(0);
    }
    let sign = if offset.starts_with('-') { -1 } else { 1 };
    let mut seconds: i128 = 0;
    let mut unit = 3600;
    for field in offset.get(1..)?.split(':') {
        seconds += i128::from(field.parse::<u32>().ok()?) * unit;
        unit /= 60;
    }
    Some(sign * seconds * SECOND)
}
