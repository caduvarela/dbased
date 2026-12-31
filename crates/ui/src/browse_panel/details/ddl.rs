//! The DDL view (docs/PROJECT.md 19.5): the statement in a read-only editor, under what it
//! is missing or where it comes from.

use dbased_commands::{Ddl, DdlGap, DdlNote, DdlOrigin};
use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window, div,
};
use gpui_component::{
    ActiveTheme as _,
    input::{Editor, EditorState},
    v_flex,
};

use super::DetailsPane;

/// Above these a script is shown without highlighting (docs/PROJECT.md 6.1).
const HIGHLIGHTED_LINES: usize = 50_000;
const HIGHLIGHTED_BYTES: usize = 5 * 1024 * 1024;

pub(super) struct DdlView {
    pub editor: Entity<EditorState>,
    pub highlighted: bool,
    /// One line per thing the text does not have.
    gaps: Vec<String>,
    /// Where the text comes from, and what is kept elsewhere.
    lines: Vec<String>,
}

impl DdlView {
    /// Keeps the editor of the answer before it, so that a reload stays in place.
    pub fn new(
        ddl: &Ddl,
        previous: Option<DdlView>,
        window: &mut Window,
        cx: &mut Context<DetailsPane>,
    ) -> Self {
        let highlighted =
            ddl.sql.len() <= HIGHLIGHTED_BYTES && ddl.sql.lines().count() <= HIGHLIGHTED_LINES;
        let kept = previous.filter(|view| view.highlighted == highlighted);
        let editor = match kept {
            Some(view) => view.editor,
            None => cx.new(|cx| {
                let editor = EditorState::new(window, cx).line_number(true);
                if highlighted {
                    editor.language("sql")
                } else {
                    editor.language("text")
                }
            }),
        };
        if editor.read(cx).value().as_ref() != ddl.sql {
            let sql = ddl.sql.clone();
            editor.update(cx, |editor, cx| editor.set_value(sql, window, cx));
        }
        let mut lines = Vec::new();
        if ddl.gaps.is_empty() {
            lines.push(origin_text(ddl.origin));
        }
        lines.extend(ddl.notes.iter().map(note_text));
        Self {
            editor,
            highlighted,
            gaps: ddl.gaps.iter().map(gap_text).collect(),
            lines,
        }
    }

    pub fn render(&self, cx: &App) -> impl IntoElement {
        let band = (!self.gaps.is_empty()).then(|| {
            let title = div()
                .text_color(cx.theme().warning)
                .child(crate::i18n::text("detail.ddl_not_complete"));
            v_flex()
                .debug_selector(|| "ddl-incomplete".to_string())
                .flex_shrink_0()
                .px_3()
                .py_2()
                .gap_0p5()
                .text_sm()
                .border_b_1()
                .border_color(cx.theme().warning)
                .bg(cx.theme().warning.opacity(0.12))
                .child(title)
                .children(self.gaps.iter().cloned().map(SharedString::from))
        });
        let lines = self.lines.iter().cloned().map(|line| {
            div()
                .debug_selector(|| "ddl-line".to_string())
                .flex_shrink_0()
                .px_3()
                .py_1()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(SharedString::from(line))
        });
        let editor = Editor::new(&self.editor)
            .readonly(true)
            .bordered(false)
            .size_full();
        v_flex().size_full().children(band).children(lines).child(
            div()
                .debug_selector(|| "ddl-text".to_string())
                .flex_1()
                .min_h_0()
                .child(editor),
        )
    }
}

fn origin_text(origin: DdlOrigin) -> String {
    crate::i18n::text(match origin {
        DdlOrigin::Rebuilt => "detail.ddl_rebuilt",
        DdlOrigin::Server => "detail.ddl_from_server",
        DdlOrigin::AsTyped => "detail.ddl_as_typed",
    })
    .to_string()
}

fn gap_text(gap: &DdlGap) -> String {
    let word = |key| crate::i18n::text(key).to_string();
    match gap {
        DdlGap::NewerServer { major } => tr!("detail.gap_newer_server", major = major),
        DdlGap::TypedTable { type_name } => tr!("detail.gap_typed_table", name = type_name),
        DdlGap::InvalidIndex { name } => tr!("detail.gap_invalid_index", name = name),
        DdlGap::ForeignKeyChecksOff => word("detail.gap_foreign_keys_off"),
        DdlGap::OtherGrantor => word("detail.gap_other_grantor"),
        DdlGap::SecurityLabel => word("detail.gap_security_label"),
        DdlGap::DetachPending { parent } => tr!("detail.gap_detach_pending", name = parent),
        DdlGap::Extension { name } => tr!("detail.gap_extension", name = name),
        DdlGap::TriggersHidden => word("detail.triggers_hidden"),
        DdlGap::ColumnOrder => word("detail.gap_column_order"),
        DdlGap::InheritedExpression { column } => {
            tr!("detail.gap_inherited_expression", name = column)
        }
        DdlGap::InheritedConstraint { name } => {
            tr!("detail.gap_inherited_constraint", name = name)
        }
        DdlGap::Other { description } => tr!("detail.gap_other", description = description),
    }
}

fn note_text(note: &DdlNote) -> String {
    match note {
        DdlNote::SeparatePartitions(count) => tr_count!("detail.separate_partitions", *count),
        DdlNote::SeparateChildren(count) => tr_count!("detail.separate_children", *count),
        DdlNote::SqlMode { object, mode } => {
            tr!("detail.other_sql_mode", object = object, mode = mode)
        }
        DdlNote::PasswordNotShown => tr!("detail.password_not_shown"),
        DdlNote::RoleSettings(count) => tr_count!("detail.role_settings", *count),
        DdlNote::LastValueHidden => tr!("detail.last_value_hidden"),
    }
}

impl DetailsPane {
    /// The statement of the DDL view on screen, once it is there.
    pub fn shown_ddl(&self, cx: &App) -> Option<String> {
        let section = self.view(cx).section()?;
        match self.content(section, cx)?.as_ref() {
            dbased_commands::Details::Ddl(ddl) => Some(ddl.sql.clone()),
            _ => None,
        }
    }

    pub(super) fn ddl_editor(&self, cx: &App) -> Option<Entity<EditorState>> {
        let section = self.view(cx).section()?;
        match &self.built[section as usize].as_ref()?.shown {
            super::Shown::Ddl(view) => Some(view.editor.clone()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
