//! The statement in the export dialog (docs/PROJECT.md 25.3): its first lines, or all of it
//! in a scrolling box that builds only the rows on screen.

use std::ops::Range;

use gpui::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, SharedString,
    Styled as _, UniformListScrollHandle, Window, div, font, linear_color_stop, linear_gradient,
    px, uniform_list,
};
use gpui_component::{ActiveTheme as _, scroll::ScrollableElement as _, v_flex};

use super::ExportDialog;

/// Rows shown before "Show all".
pub const PREVIEW_ROWS: usize = 4;
const TAB_WIDTH: usize = 4;
/// What a row has for its text, in the dialog's width.
const TEXT_WIDTH: f32 = 450.0;
const TEXT_SIZE_REMS: f32 = 0.75;
const ROW_HEIGHT_REMS: f32 = 1.125;
const MIN_COLUMNS: usize = 20;

/// A statement cut into rows of one height, so that a long one can be drawn in part.
pub struct Statement {
    text: String,
    rows: Vec<Range<usize>>,
    lines: usize,
}

impl Statement {
    /// Wraps each line at `columns`, at a space where there is one.
    pub fn new(text: String, columns: usize) -> Self {
        let mut rows = Vec::new();
        let mut lines = 0;
        let mut start = 0;
        for piece in text.split_inclusive('\n') {
            let line = piece.trim_end_matches(['\n', '\r']);
            wrap(line, start, columns.max(1), &mut rows);
            start += piece.len();
            lines += 1;
        }
        Self { text, rows, lines }
    }

    pub fn lines(&self) -> usize {
        self.lines
    }

    pub fn rows(&self) -> usize {
        self.rows.len()
    }

    pub fn row(&self, index: usize) -> Option<String> {
        let range = self.rows.get(index)?.clone();
        let text = self.text.get(range)?;
        Some(text.replace('\t', &" ".repeat(TAB_WIDTH)))
    }
}

// @NOTE: an estimate for a monospaced font: wide scripts take two columns, so their rows
// wrap early rather than run out of the box.
fn width_of(character: char) -> usize {
    match character {
        '\t' => TAB_WIDTH,
        '\u{1100}'.. => 2,
        _ => 1,
    }
}

fn wrap(line: &str, offset: usize, columns: usize, rows: &mut Vec<Range<usize>>) {
    let (mut start, mut width) = (0, 0);
    let mut after_space = None;
    for (at, character) in line.char_indices() {
        let added = width_of(character);
        if width + added > columns && at > start {
            let cut = after_space.filter(|cut| *cut > start).unwrap_or(at);
            rows.push(offset + start..offset + cut);
            start = cut;
            width = line[cut..at].chars().map(width_of).sum();
        }
        width += added;
        if character == ' ' {
            after_space = Some(at + 1);
        }
    }
    rows.push(offset + start..offset + line.len());
}

/// How many characters of the editor font fit a row.
pub fn columns_that_fit(window: &Window, cx: &App) -> usize {
    let size = window.rem_size() * TEXT_SIZE_REMS;
    let system = window.text_system();
    let font_id = system.resolve_font(&font(cx.theme().mono_font_family.clone()));
    let advance = system
        .ch_advance(font_id, size)
        .ok()
        .filter(|advance| *advance > px(0.0))
        .unwrap_or(size * 0.6);
    ((px(TEXT_WIDTH) / advance) as usize).max(MIN_COLUMNS)
}

pub fn row_height(window: &Window) -> Pixels {
    window.rem_size() * ROW_HEIGHT_REMS
}

fn row(statement: &Statement, index: usize, height: Pixels) -> impl IntoElement + use<> {
    let text = statement.row(index).unwrap_or_default();
    div()
        .debug_selector(move || format!("statement-row-{index}"))
        .h(height)
        .px_2()
        .w_full()
        .overflow_hidden()
        .whitespace_nowrap()
        .child(SharedString::from(text))
}

fn frame(cx: &App) -> gpui::Div {
    div()
        .relative()
        .py_1()
        .rounded(cx.theme().radius)
        .bg(cx.theme().muted)
        .text_size(gpui::rems(TEXT_SIZE_REMS))
        .font_family(cx.theme().mono_font_family.clone())
        .text_color(cx.theme().foreground)
}

/// The first rows, fading out when there are more.
pub fn preview(statement: &Statement, window: &Window, cx: &App) -> gpui::Div {
    let height = row_height(window);
    let shown = statement.rows().min(PREVIEW_ROWS);
    let rows = (0..shown).map(|index| row(statement, index, height));
    let fade = (statement.rows() > PREVIEW_ROWS).then(|| {
        let background = cx.theme().muted;
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(height * 2.0)
            .bg(linear_gradient(
                180.0,
                linear_color_stop(background.opacity(0.0), 0.0),
                linear_color_stop(background, 1.0),
            ))
    });
    frame(cx).child(v_flex().children(rows)).children(fade)
}

/// Every row, in a box that is `visible_rows` tall at most.
pub fn scrolling(
    statement: &Statement,
    visible_rows: usize,
    scroll: &UniformListScrollHandle,
    window: &Window,
    cx: &mut Context<ExportDialog>,
) -> gpui::Div {
    let height = row_height(window);
    let visible = statement.rows().min(visible_rows);
    let list = uniform_list(
        "export-statement",
        statement.rows(),
        cx.processor(
            move |dialog: &mut ExportDialog, range: Range<usize>, _, _| {
                let statement = dialog.statement();
                range
                    .filter_map(|index| Some(row(statement?, index, height)))
                    .collect::<Vec<_>>()
            },
        ),
    )
    .track_scroll(scroll)
    .h(height * visible as f32)
    .w_full();
    let boxed = div().relative().child(list).vertical_scrollbar(scroll);
    frame(cx).child(boxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(statement: &Statement) -> Vec<String> {
        (0..statement.rows())
            .filter_map(|index| statement.row(index))
            .collect()
    }

    #[test]
    fn lines_are_counted_apart_from_the_rows_they_wrap_into() {
        let statement = Statement::new("select aaaa, bbbb\r\n\nfrom t\n".to_string(), 8);
        assert_eq!(statement.lines(), 3);
        assert_eq!(
            rows(&statement),
            ["select ", "aaaa, ", "bbbb", "", "from t"]
        );
    }

    #[test]
    fn a_word_longer_than_a_row_is_cut() {
        let statement = Statement::new("abcdefghij".to_string(), 4);
        assert_eq!(statement.lines(), 1);
        assert_eq!(rows(&statement), ["abcd", "efgh", "ij"]);
    }

    #[test]
    fn tabs_and_wide_characters_take_their_width() {
        let statement = Statement::new("\tab\n\u{4e00}\u{4e00}\u{4e00}".to_string(), 4);
        assert_eq!(
            rows(&statement),
            ["    ", "ab", "\u{4e00}\u{4e00}", "\u{4e00}"]
        );
    }

    #[test]
    fn nothing_of_the_text_is_lost() {
        let text = "select *\nfrom a_very_long_table_name where x = 1".repeat(50);
        let statement = Statement::new(text.clone(), 17);
        assert_eq!(rows(&statement).concat(), text.replace('\n', ""));
    }
}
