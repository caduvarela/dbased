//! The text being built, which never grows past the limit by more than one escaped value.

use dbased_commands::Value;

use super::Stop;
use super::value::written_at_least;

pub(super) struct Output {
    pub bytes: Vec<u8>,
    limit: usize,
}

impl Output {
    pub fn new(limit: u64) -> Self {
        Self {
            bytes: Vec::new(),
            limit: usize::try_from(limit).unwrap_or(usize::MAX),
        }
    }

    /// Asked before a value is turned into text, so a huge one is never copied just to be
    /// refused.
    pub fn fits(&self, value: &Value) -> Result<(), Stop> {
        let needed = self.bytes.len().saturating_add(written_at_least(value));
        if needed > self.limit {
            return Err(Stop::TooLarge);
        }
        Ok(())
    }

    /// Like `fits`, for bytes about to be added.
    pub fn fits_more(&self, more: usize) -> Result<(), Stop> {
        if self.bytes.len().saturating_add(more) > self.limit {
            return Err(Stop::TooLarge);
        }
        Ok(())
    }

    /// For a value that may turn out to be a repeat and add nothing.
    pub fn fits_alone(&self, value: &Value) -> Result<(), Stop> {
        if written_at_least(value) > self.limit {
            return Err(Stop::TooLarge);
        }
        Ok(())
    }

    pub fn check(&self) -> Result<(), Stop> {
        if self.bytes.len() > self.limit {
            return Err(Stop::TooLarge);
        }
        Ok(())
    }

    pub fn push(&mut self, text: &str) {
        self.bytes.extend_from_slice(text.as_bytes());
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}
