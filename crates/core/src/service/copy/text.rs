//! Tab separated text, which spreadsheets paste into cells, and CSV (docs/PROJECT.md 22.5).

use dbased_commands::Value;

use super::output::Output;
use super::value::plain_text;
use super::{Format, Stop};
use crate::service::csv::CsvEncoder;

pub(super) struct TabText {
    /// `None` without headers.
    pub headers: Option<Vec<String>>,
    pub rows_written: u64,
}

impl Format for TabText {
    fn begin(&mut self, out: &mut Output) -> Result<(), Stop> {
        let Some(headers) = &self.headers else {
            return Ok(());
        };
        for (index, header) in headers.iter().enumerate() {
            separate(index, "\t", out);
            write_cell(header, out);
        }
        self.rows_written += 1;
        out.check()
    }

    fn row(&mut self, cells: &[Option<&Value>], out: &mut Output) -> Result<(), Stop> {
        if self.rows_written > 0 {
            out.push("\n");
        }
        self.rows_written += 1;
        for (index, cell) in cells.iter().enumerate() {
            separate(index, "\t", out);
            if let Some(value) = cell {
                out.fits(value)?;
                write_cell(&plain_text(value), out);
            }
            out.check()?;
        }
        Ok(())
    }
}

fn separate(index: usize, separator: &str, out: &mut Output) {
    if index > 0 {
        out.push(separator);
    }
}

/// Quoted only if it would otherwise split into several cells or rows, or read as quoted.
fn write_cell(text: &str, out: &mut Output) {
    let needs_quotes = text.starts_with('"') || text.contains(['\t', '\n', '\r']);
    if !needs_quotes {
        out.push(text);
        return;
    }
    out.push("\"");
    out.push(&text.replace('"', "\"\""));
    out.push("\"");
}

pub(super) struct Csv {
    pub headers: Vec<String>,
}

impl Format for Csv {
    fn begin(&mut self, out: &mut Output) -> Result<(), Stop> {
        let encoder = CsvEncoder::comma();
        for (index, header) in self.headers.iter().enumerate() {
            encoder.write_separator(index, &mut out.bytes);
            encoder.write_text(header, &mut out.bytes);
        }
        out.check()
    }

    fn row(&mut self, cells: &[Option<&Value>], out: &mut Output) -> Result<(), Stop> {
        let encoder = CsvEncoder::comma();
        out.push("\n");
        for (index, cell) in cells.iter().enumerate() {
            encoder.write_separator(index, &mut out.bytes);
            if let Some(value) = cell {
                out.fits(value)?;
                encoder.write_value(value, &mut out.bytes);
            }
            out.check()?;
        }
        Ok(())
    }
}
