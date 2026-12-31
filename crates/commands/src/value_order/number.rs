//! Numbers of any size compared exactly: a `numeric` does not fit a float.

use std::borrow::Cow;
use std::cmp::Ordering;

#[derive(Debug)]
pub(super) enum Number<'a> {
    Int(i64),
    Float(f64),
    /// Digits as the server wrote them, checked.
    Digits(&'a str),
    NegativeInfinity,
    Infinity,
    /// Above everything, as PostgreSQL orders it.
    Undefined,
}

impl<'a> Number<'a> {
    pub(super) fn parse(text: &'a str) -> Option<Self> {
        if let Some(special) = Self::special(text) {
            return Some(special);
        }
        let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
        let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
        let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
        let plain = !(whole.is_empty() && fraction.is_empty()) && digits(whole) && digits(fraction);
        plain.then_some(Number::Digits(text))
    }

    pub(super) fn special(text: &str) -> Option<Self> {
        match text {
            "NaN" => Some(Number::Undefined),
            "Infinity" | "inf" => Some(Number::Infinity),
            "-Infinity" | "-inf" => Some(Number::NegativeInfinity),
            _ => None,
        }
    }

    fn band(&self) -> u8 {
        match self {
            Number::NegativeInfinity => 0,
            Number::Float(value) if *value == f64::NEG_INFINITY => 0,
            Number::Infinity => 2,
            Number::Float(value) if *value == f64::INFINITY => 2,
            Number::Undefined => 3,
            Number::Float(value) if value.is_nan() => 3,
            Number::Int(_) | Number::Float(_) | Number::Digits(_) => 1,
        }
    }

    pub(super) fn compare(&self, other: &Self) -> Ordering {
        let bands = self.band().cmp(&other.band());
        if bands != Ordering::Equal || self.band() != 1 {
            return bands;
        }
        match (self, other) {
            (Number::Int(left), Number::Int(right)) => left.cmp(right),
            (Number::Float(left), Number::Float(right)) => {
                left.partial_cmp(right).unwrap_or(Ordering::Equal)
            }
            _ => compare_digits(&self.written(), &other.written()),
        }
    }

    // @NOTE: `Display` of a float never uses an exponent.
    fn written(&self) -> Cow<'a, str> {
        match self {
            Number::Int(value) => value.to_string().into(),
            Number::Float(value) => value.to_string().into(),
            Number::Digits(text) => Cow::Borrowed(text),
            Number::NegativeInfinity | Number::Infinity | Number::Undefined => "0".into(),
        }
    }
}

/// Sign, whole digits without leading zeros, fraction without trailing ones.
fn parts(text: &str) -> (bool, &str, &str) {
    let negative = text.starts_with('-');
    let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let whole = whole.trim_start_matches('0');
    let fraction = fraction.trim_end_matches('0');
    let is_zero = whole.is_empty() && fraction.is_empty();
    (negative && !is_zero, whole, fraction)
}

fn compare_digits(left: &str, right: &str) -> Ordering {
    let (left_negative, left_whole, left_fraction) = parts(left);
    let (right_negative, right_whole, right_fraction) = parts(right);
    let magnitude = || {
        (left_whole.len(), left_whole, left_fraction).cmp(&(
            right_whole.len(),
            right_whole,
            right_fraction,
        ))
    };
    match (left_negative, right_negative) {
        (false, false) => magnitude(),
        (true, true) => magnitude().reverse(),
        (false, true) => Ordering::Greater,
        (true, false) => Ordering::Less,
    }
}
