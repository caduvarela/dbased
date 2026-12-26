//! A Markdown table (docs/PROJECT.md 22.5). Only what would break the table or be read as
//! HTML is escaped, so `*` and `_` keep their meaning.

use dbased_commands::Value;

use super::output::Output;
use super::value::plain_text;
use super::{Format, Stop};

pub(super) struct Markdown {
    pub headers: Vec<String>,
    /// Which columns align right.
    pub numeric: Vec<bool>,
}

impl Format for Markdown {
    fn begin(&mut self, out: &mut Output) -> Result<(), Stop> {
        out.push("|");
        for header in &self.headers {
            write_cell(header, out);
        }
        out.push("\n|");
        for numeric in &self.numeric {
            out.push(if *numeric { " ---: |" } else { " --- |" });
        }
        out.check()
    }

    fn row(&mut self, cells: &[Option<&Value>], out: &mut Output) -> Result<(), Stop> {
        out.push("\n|");
        for cell in cells {
            match cell {
                Some(Value::Null) => write_cell("NULL", out),
                Some(value) => {
                    out.fits(value)?;
                    write_cell(&plain_text(value), out);
                }
                None => write_cell("", out),
            }
            out.check()?;
        }
        Ok(())
    }
}

fn write_cell(text: &str, out: &mut Output) {
    out.push(" ");
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '|' => out.push("\\|"),
            '<' => out.push("&lt;"),
            // @NOTE: `\r\n` is one line break.
            '\r' if characters.peek() == Some(&'\n') => {}
            '\r' | '\n' => out.push("<br>"),
            other => out.push(other.encode_utf8(&mut [0; 4])),
        }
    }
    out.push(" |");
}
