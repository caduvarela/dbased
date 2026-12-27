//! The total of rows of a table or of a result: the server's estimate, and the exact count
//! asked for (docs/PROJECT.md 26.2).

use dbased_commands::{RequestId, RowCount};

use super::format::{format_count, portuguese};

/// Where the exact count stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Total {
    #[default]
    NotCounted,
    Counting(RequestId),
    Counted(RowCount),
    Failed(String),
}

impl Total {
    pub fn counting(&self) -> Option<RequestId> {
        match self {
            Self::Counting(request) => Some(*request),
            _ => None,
        }
    }

    pub fn counted(&self) -> Option<RowCount> {
        match self {
            Self::Counted(count) => Some(*count),
            _ => None,
        }
    }
}

/// The moment of a count, which is all that says how old it is.
pub fn counted_tooltip(count: RowCount) -> String {
    let at = count.counted_at;
    let time = format!("{:02}:{:02}", at.hour, at.minute);
    tr!("totals.counted_tooltip", time = time)
}

/// The estimate as it is written, so that nobody takes it for a count. `None` when more rows
/// than it says are loaded already, which shows that it is out of date.
pub fn estimate_text(estimate: u64, loaded: u64) -> Option<String> {
    let rounded = two_digits(estimate);
    if estimate == 0 || rounded < loaded {
        return None;
    }
    let number = match rounded {
        1_000_000_000.. => large(rounded, 1_000_000_000, "totals.billion"),
        1_000_000.. => large(rounded, 1_000_000, "totals.million"),
        _ => format_count(rounded),
    };
    Some(tr!("totals.about", number = number))
}

fn two_digits(number: u64) -> u64 {
    let digits = number.checked_ilog10().map_or(1, |log| log + 1);
    let step = 10_u64.saturating_pow(digits.saturating_sub(2));
    number.saturating_add(step / 2) / step * step
}

/// `1200000` becomes "1.2 million". The number has two digits at most.
fn large(number: u64, unit: u64, key: &'static str) -> String {
    let (whole, tenths) = (number / unit, number % unit / (unit / 10));
    let separator = if portuguese() { ',' } else { '.' };
    let shown = match tenths {
        0 => format_count(whole),
        _ => format!("{}{separator}{tenths}", format_count(whole)),
    };
    // @NOTE: Portuguese takes the singular below two: "1,5 milhão".
    let form = if whole < 2 { "one" } else { "other" };
    let key = format!("{key}.{form}");
    rust_i18n::t!(&key, locale = crate::i18n::current(), number = shown).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{ENGLISH, PORTUGUESE, set_locale};

    fn about(estimate: u64) -> String {
        estimate_text(estimate, 0).unwrap_or_default()
    }

    #[test]
    fn an_estimate_is_rounded_and_says_about() {
        assert_eq!(about(7), "about 7");
        assert_eq!(about(500), "about 500");
        assert_eq!(about(12_345), "about 12,000");
        assert_eq!(about(999_999), "about 1 million");
        assert_eq!(about(1_234_567), "about 1.2 million");
        assert_eq!(about(45_600_000), "about 46 million");
        assert_eq!(about(3_100_000_000), "about 3.1 billion");
    }

    #[test]
    fn portuguese_agrees_with_the_number() {
        set_locale(PORTUGUESE);
        assert_eq!(about(12_345), "cerca de 12.000");
        assert_eq!(about(1_234_567), "cerca de 1,2 milhão");
        assert_eq!(about(2_500_000), "cerca de 2,5 milhões");
        assert_eq!(about(1_000_000_000), "cerca de 1 bilhão");
        set_locale(ENGLISH);
    }

    #[test]
    fn an_estimate_below_what_is_loaded_is_not_shown() {
        assert_eq!(estimate_text(400, 450), None);
        assert_eq!(estimate_text(0, 0), None);
        // @NOTE: rounding must not put it below either.
        assert_eq!(estimate_text(1_240, 1_220), None);
        assert!(estimate_text(500, 200).is_some());
    }
}
