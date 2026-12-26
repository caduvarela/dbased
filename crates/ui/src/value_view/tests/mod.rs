//! Tables per kind.

mod json;
mod xml;

use super::Limits;

fn never() -> bool {
    false
}

fn limits() -> Limits {
    Limits::default()
}
