//! The rows of the export dialog that hold choices: format, file and each format's own
//! options (docs/PROJECT.md 25.3).

use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, div, px, rems,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::Input,
    v_flex,
};

use super::ExportDialog;
use crate::state::{Delimiter, ExportForm, ExportKind};

const LABEL_WIDTH: f32 = 84.0;
/// Room for the tallest set of options, so the dialog keeps its height between formats.
const OPTIONS_HEIGHT_REMS: f32 = 4.0;

fn labelled(label: &'static str, content: AnyElement) -> AnyElement {
    h_flex()
        .gap_2()
        .items_center()
        .child(
            div()
                .w(px(LABEL_WIDTH))
                .flex_shrink_0()
                .text_sm()
                .child(label),
        )
        .child(div().flex_1().min_w_0().child(content))
        .into_any_element()
}

/// Small text under the fields, aligned with them.
fn hint(selector: &'static str, text: &'static str, cx: &App) -> AnyElement {
    div()
        .debug_selector(move || selector.to_string())
        .pl(px(LABEL_WIDTH))
        .ml_2()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(SharedString::from(text))
        .into_any_element()
}

fn format_hint(key: &'static str, cx: &App) -> AnyElement {
    hint("format-hint", crate::i18n::text(key), cx)
}

fn choice(button: Button, chosen: bool) -> Button {
    if chosen {
        button.primary()
    } else {
        button.outline()
    }
}

impl ExportDialog {
    pub(super) fn render_format(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut row = h_flex().gap_1();
        for kind in ExportKind::ALL {
            let button = crate::focus::button(("format", kind as usize), cx)
                .label(kind.label())
                .small()
                .on_click(cx.listener(move |dialog, _, window, cx| {
                    dialog.set_kind(kind, window, cx);
                }));
            let selector = move || format!("format-{}", kind.name());
            row = row.child(
                div()
                    .debug_selector(selector)
                    .child(choice(button, kind == self.form.kind)),
            );
        }
        labelled(crate::i18n::text("export.format"), row.into_any_element())
    }

    pub(super) fn render_destination(&self, cx: &mut Context<Self>) -> AnyElement {
        let field = h_flex()
            .gap_2()
            .child(div().flex_1().child(Input::new(&self.path)))
            .child(
                div().debug_selector(|| "browse-export".to_string()).child(
                    crate::focus::button("browse-export", cx)
                        .label(crate::i18n::text("export.browse"))
                        .small()
                        .outline()
                        .on_click(cx.listener(|dialog, _, window, cx| dialog.browse(window, cx))),
                ),
            )
            .into_any_element();
        labelled(crate::i18n::text("export.file"), field)
    }

    pub(super) fn render_options(&self, form: &ExportForm, cx: &mut Context<Self>) -> AnyElement {
        let rows = match self.form.kind {
            ExportKind::Csv => vec![
                labelled(
                    crate::i18n::text("export.delimiter"),
                    self.render_delimiters(cx),
                ),
                labelled(
                    crate::i18n::text("export.options"),
                    h_flex()
                        .gap_4()
                        .child(self.render_header_choice(cx))
                        .child(self.render_bom_choice(cx))
                        .into_any_element(),
                ),
            ],
            ExportKind::Excel => vec![labelled(
                crate::i18n::text("export.options"),
                self.render_header_choice(cx).into_any_element(),
            )],
            ExportKind::SqlInsert => self.render_table_name(form, cx),
            ExportKind::Json => vec![format_hint("export.json_hint", cx)],
            ExportKind::JsonLines => vec![format_hint("export.json_lines_hint", cx)],
        };
        v_flex()
            .debug_selector(|| "export-options".to_string())
            .h(rems(OPTIONS_HEIGHT_REMS))
            .gap_2()
            .children(rows)
            .into_any_element()
    }

    fn render_delimiters(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut row = h_flex().gap_1();
        for (index, delimiter) in Delimiter::ALL.into_iter().enumerate() {
            let button = crate::focus::button(("delimiter", index), cx)
                .label(delimiter.label())
                .small()
                .on_click(cx.listener(move |dialog, _, _, cx| {
                    dialog.set_delimiter(delimiter, cx);
                }));
            row = row.child(choice(button, delimiter == self.form.delimiter));
        }
        row.into_any_element()
    }

    fn render_header_choice(&self, cx: &mut Context<Self>) -> Checkbox {
        Checkbox::new("export-header")
            .label(crate::i18n::text("export.header"))
            .checked(self.form.header)
            .on_click(cx.listener(|dialog, checked: &bool, _, cx| {
                dialog.set_header(*checked, cx);
            }))
    }

    fn render_bom_choice(&self, cx: &mut Context<Self>) -> Checkbox {
        Checkbox::new("export-bom")
            .label(crate::i18n::text("export.bom"))
            .checked(self.form.bom)
            .on_click(cx.listener(|dialog, checked: &bool, _, cx| {
                dialog.set_bom(*checked, cx);
            }))
    }

    fn render_table_name(&self, form: &ExportForm, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let field = Input::new(&self.table).into_any_element();
        let hint = self
            .table_hint(form, cx)
            .map(|text| hint("table-hint", text, cx));
        let mut rows = vec![labelled(crate::i18n::text("export.table"), field)];
        rows.extend(hint);
        rows
    }

    /// Why Export waits for the name, or what is being done to find it.
    pub(super) fn table_hint(&self, form: &ExportForm, cx: &gpui::App) -> Option<&'static str> {
        let problem = form.table_problem()?;
        let asked = self
            .lookup
            .filter(|_| form.table.is_empty() && !self.table_typed);
        let Some(request) = asked else {
            return Some(problem);
        };
        match self.state.read(cx).source_table(request) {
            None => Some(crate::i18n::text("export.table_looking")),
            Some(None) => Some(crate::i18n::text("export.table_unknown")),
            Some(Some(_)) => Some(problem),
        }
    }
}
