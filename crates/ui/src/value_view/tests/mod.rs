//! Tables per kind, then properties over generated input.

mod base64;
mod detect;
mod generated;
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
