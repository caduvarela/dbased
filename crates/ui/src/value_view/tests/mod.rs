//! Tables per kind.

mod base64;
mod hex_and_rows;
mod json;
mod samples;
mod unpack;
mod xml;

use super::Limits;

fn never() -> bool {
    false
}

fn limits() -> Limits {
    Limits::default()
}
