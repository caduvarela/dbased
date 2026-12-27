//! What is inside a cell (docs/PROJECT.md, Part 23): kind detection, layout and decoding.
//! Pure: no `gpui`, safe on any bytes, linear in the input, and no unbounded recursion.

pub mod base64;
pub mod detect;
pub mod hex;
pub mod json;
pub mod picture;
pub mod present;
pub mod rows;
pub mod unpack;
pub mod xml;

#[cfg(test)]
mod tests;

/// The numbers of docs/PROJECT.md 23.3 and 23.4 that this module works by. They are passed
/// in so that tests can use small ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Formatted, unpacked or decoded output, in bytes.
    pub output_bytes: usize,
    /// Rows of text on screen, wraps counted.
    pub screen_rows: usize,
    /// Nesting past which there is no layout and no color.
    pub nesting_levels: usize,
    /// Shortest text taken for Base64 without being asked.
    pub base64_min_chars: usize,
    /// How far the header of a `data:` URL may reach before its comma.
    pub data_url_header_bytes: usize,
    /// Base64 and unpacking steps taken one after the other.
    pub decode_steps: usize,
    /// Spaces for one level of layout.
    pub indent_spaces: usize,
    /// Columns a tab takes when rows are counted.
    pub tab_columns: usize,
    /// How often long work asks whether it should stop.
    pub stop_check_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            output_bytes: 8 * 1024 * 1024,
            screen_rows: 5_000,
            nesting_levels: 256,
            base64_min_chars: 64,
            data_url_header_bytes: 1024,
            decode_steps: 2,
            indent_spaces: 2,
            tab_columns: 4,
            stop_check_bytes: 64 * 1024,
        }
    }
}

/// Answers `true` once the work is no longer wanted.
pub type Stop<'a> = &'a dyn Fn() -> bool;

/// Asks `Stop` once per stretch of input, not at every byte.
struct Pacer<'a> {
    stop: Stop<'a>,
    every: usize,
    next: usize,
}

impl<'a> Pacer<'a> {
    fn new(stop: Stop<'a>, every: usize) -> Self {
        Self {
            stop,
            every: every.max(1),
            next: 0,
        }
    }

    fn stopped_at(&mut self, position: usize) -> bool {
        if position < self.next {
            return false;
        }
        self.next = position.saturating_add(self.every);
        (self.stop)()
    }
}

/// Where a text stops being what it was read as; both count from 1, columns in characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

impl Position {
    fn of(text: &str, offset: usize) -> Self {
        let before = &text.as_bytes()[..offset.min(text.len())];
        let line = 1 + before.iter().filter(|byte| **byte == b'\n').count();
        let line_start = before
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |newline| newline + 1);
        // @NOTE: UTF-8 continuation bytes are not characters of their own.
        let characters = before[line_start..]
            .iter()
            .filter(|byte| (**byte & 0xC0) != 0x80)
            .count();
        Self {
            line,
            column: characters + 1,
        }
    }
}

/// Why a text was not laid out; the stored value is shown instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutError {
    NotWellFormed(Position),
    TooDeep,
    TooLarge,
    /// The result would differ from the stored text in more than its spacing.
    Changed,
    Stopped,
}
