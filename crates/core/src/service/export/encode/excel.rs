//! An Excel workbook, written as the rows come (docs/PROJECT.md 25.2). Column widths precede
//! the rows in the file, so the first rows are held until they are known.

use dbased_commands::CoreSentence;
use dbased_commands::{ColumnMeta, DatabaseKind, EXCEL_MAX_COLUMNS, ExportNote, Value};
use rust_xlsxwriter::{Format, Workbook, Worksheet, XlsxError};

use super::super::streamer::size_of_row;
use super::excel_cell::{Cell, DateShape, cell_of, fit};
use super::{FileEncoder, Output, write_failure};
use crate::CoreError;
use crate::service::copy::{SourceTarget, column_class};

/// Rows of an Excel sheet, the header included.
pub(super) const SHEET_ROWS: u32 = 1_048_576;
/// Rows the column widths are measured on.
const MEASURED_ROWS: usize = 100;
/// Fewer, when they are this large.
const MEASURED_BYTES: usize = 4 * 1024 * 1024;
const NARROWEST: usize = 8;
const WIDEST: usize = 60;
/// Room after the longest text of a column.
const MARGIN: usize = 2;

pub(super) struct ExcelFile {
    workbook: Workbook,
    /// Taken when the workbook starts to be saved.
    output: Option<Output>,
    header: bool,
    kind: DatabaseKind,
    sheet_rows: u32,
    names: Vec<String>,
    numeric: Vec<bool>,
    widths: Vec<usize>,
    /// `Some` until the first sheet is opened.
    measured: Option<Vec<Vec<Value>>>,
    measured_bytes: usize,
    styles: Styles,
    sheets: usize,
    next_row: u32,
    cut: u64,
}

struct Styles {
    bold: Format,
    day: Format,
    seconds: Format,
    milliseconds: Format,
}

impl Styles {
    fn new() -> Self {
        let date = |pattern: &str| Format::new().set_num_format(pattern);
        Self {
            bold: Format::new().set_bold(),
            day: date("yyyy-mm-dd"),
            seconds: date("yyyy-mm-dd hh:mm:ss"),
            milliseconds: date("yyyy-mm-dd hh:mm:ss.000"),
        }
    }

    fn date(&self, shape: DateShape) -> &Format {
        match shape {
            DateShape::Day => &self.day,
            DateShape::Seconds => &self.seconds,
            DateShape::Milliseconds => &self.milliseconds,
        }
    }
}

pub(super) fn check_columns(columns: usize) -> Result<(), CoreError> {
    if columns > EXCEL_MAX_COLUMNS as usize {
        return Err(CoreError::Unsupported(CoreSentence::ExcelColumns.english()));
    }
    Ok(())
}

impl ExcelFile {
    pub fn new(header: bool, kind: DatabaseKind, output: Output) -> Self {
        Self::with_sheet_rows(header, kind, output, SHEET_ROWS)
    }

    /// `sheet_rows` is lowered by tests; it must leave room for a row under the header.
    pub fn with_sheet_rows(
        header: bool,
        kind: DatabaseKind,
        output: Output,
        sheet_rows: u32,
    ) -> Self {
        Self {
            workbook: Workbook::new(),
            output: Some(output),
            header,
            kind,
            sheet_rows,
            names: Vec::new(),
            numeric: Vec::new(),
            widths: Vec::new(),
            measured: Some(Vec::new()),
            measured_bytes: 0,
            styles: Styles::new(),
            sheets: 0,
            next_row: 0,
            cut: 0,
        }
    }

    #[cfg(test)]
    pub fn holds_rows(&self) -> bool {
        self.measured.is_some()
    }

    fn measure(&mut self, row: &[Value]) {
        for ((width, value), numeric) in self.widths.iter_mut().zip(row).zip(&self.numeric) {
            let length = match cell_of(value, *numeric) {
                Cell::Empty => 0,
                Cell::Bool(_) => 5,
                Cell::Number(number) => number.to_string().len(),
                Cell::Date(_, DateShape::Day) => 10,
                Cell::Date(_, DateShape::Seconds) => 19,
                Cell::Date(_, DateShape::Milliseconds) => 23,
                Cell::Text(text) => text.chars().take(WIDEST).count(),
            };
            *width = (*width).max(length);
        }
    }

    /// Writes the held rows, once the widths are known. A no-op afterwards.
    fn start_sheets(&mut self) -> Result<(), CoreError> {
        let Some(rows) = self.measured.take() else {
            return Ok(());
        };
        let output = self
            .output
            .take()
            .ok_or_else(|| CoreError::Internal("the workbook was already started".into()))?;
        // @NOTE: a sheet of a million wide rows is past the 4 GB of a plain zip entry.
        self.workbook.use_zip_large_file(true);
        self.workbook
            .save_to_writer_start(output)
            .map_err(write_failure)?;
        self.add_sheet()?;
        rows.iter().try_for_each(|row| self.write_row(row))
    }

    fn add_sheet(&mut self) -> Result<(), CoreError> {
        self.sheets += 1;
        let name = match self.sheets {
            1 => "Result".to_owned(),
            number => format!("Result {number}"),
        };
        let sheet = self
            .workbook
            .add_worksheet_with_streaming()
            .map_err(write_failure)?;
        let header = self.header.then_some(&self.names[..]);
        self.cut +=
            set_up(sheet, &name, &self.widths, header, &self.styles.bold).map_err(write_failure)?;
        self.next_row = u32::from(self.header);
        Ok(())
    }

    fn write_row(&mut self, row: &[Value]) -> Result<(), CoreError> {
        if self.next_row >= self.sheet_rows {
            self.add_sheet()?;
        }
        let sheet = self
            .workbook
            .worksheet_from_index(self.sheets.saturating_sub(1))
            .map_err(write_failure)?;
        for ((column, value), numeric) in (0_u16..).zip(row).zip(&self.numeric) {
            let cell = cell_of(value, *numeric);
            let cut = write_cell(sheet, (self.next_row, column), cell, &self.styles)
                .map_err(write_failure)?;
            self.cut += u64::from(cut);
        }
        self.next_row += 1;
        Ok(())
    }
}

/// The name, widths and header of a sheet, which must precede its rows. Returns how many
/// header names were cut.
fn set_up(
    sheet: &mut Worksheet,
    name: &str,
    widths: &[usize],
    header: Option<&[String]>,
    bold: &Format,
) -> Result<u64, XlsxError> {
    sheet.set_name(name)?;
    for (column, width) in (0_u16..).zip(widths) {
        let width = (*width + MARGIN).clamp(NARROWEST, WIDEST);
        sheet.set_column_width(column, u32::try_from(width).unwrap_or(u32::MAX))?;
    }
    let Some(names) = header else {
        return Ok(0);
    };
    sheet.set_freeze_panes(1, 0)?;
    let mut cut_names = 0;
    for (column, name) in (0_u16..).zip(names) {
        let (name, cut) = fit(name);
        cut_names += u64::from(cut);
        sheet.write_string_with_format(0, column, name, bold)?;
    }
    Ok(cut_names)
}

/// Whether the value had to be cut.
fn write_cell(
    sheet: &mut Worksheet,
    (row, column): (u32, u16),
    cell: Cell<'_>,
    styles: &Styles,
) -> Result<bool, XlsxError> {
    match cell {
        Cell::Empty => {}
        Cell::Bool(flag) => {
            sheet.write_boolean(row, column, flag)?;
        }
        Cell::Number(number) => {
            sheet.write_number(row, column, number)?;
        }
        Cell::Date(date, shape) => {
            sheet.write_datetime_with_format(row, column, &date, styles.date(shape))?;
        }
        // @NOTE: written as a string cell, so a leading `=` never makes a formula.
        Cell::Text(text) => {
            let (kept, cut) = fit(&text);
            sheet.write_string(row, column, kept)?;
            return Ok(cut);
        }
    }
    Ok(false)
}

impl FileEncoder for ExcelFile {
    fn begin(
        &mut self,
        columns: &[ColumnMeta],
        _found: Option<&SourceTarget>,
    ) -> Result<(), CoreError> {
        check_columns(columns.len())?;
        self.names = columns.iter().map(|column| column.name.clone()).collect();
        self.numeric = columns
            .iter()
            .map(|column| column_class(self.kind, &column.type_name).number)
            .collect();
        self.widths = self
            .names
            .iter()
            .map(|name| {
                if self.header {
                    name.chars().take(WIDEST).count()
                } else {
                    0
                }
            })
            .collect();
        Ok(())
    }

    fn row(&mut self, row: Vec<Value>) -> Result<(), CoreError> {
        if self.measured.is_none() {
            return self.write_row(&row);
        }
        self.measure(&row);
        self.measured_bytes = self.measured_bytes.saturating_add(size_of_row(&row));
        let held = self.measured.get_or_insert_with(Vec::new);
        held.push(row);
        if held.len() >= MEASURED_ROWS || self.measured_bytes >= MEASURED_BYTES {
            self.start_sheets()?;
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<Vec<ExportNote>, CoreError> {
        self.start_sheets()?;
        self.workbook
            .save_to_writer_finish()
            .map_err(write_failure)?;
        let cut = (self.cut > 0).then_some(ExportNote::ValuesCut(self.cut));
        Ok(cut.into_iter().collect())
    }
}
