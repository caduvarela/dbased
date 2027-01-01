//! What the status bar says of the editor on screen: the number of cursors while there is
//! more than one, and the indentation, with a menu to change it for that tab only.

use dbased_sql::Indentation;
use gpui::{
    ClickEvent, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    div,
};
use gpui_component::{
    Sizable as _,
    button::ButtonVariants as _,
    menu::{DropdownMenu as _, PopupMenuItem},
};

use super::Workspace;
use crate::toolbar;

const WIDTHS: [u8; 4] = [2, 3, 4, 8];

impl Workspace {
    pub(super) fn render_cursor_count(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let panel = self.editor_on_screen(cx)?;
        let count = panel.read(cx).cursor_count();
        (count > 1).then(|| {
            div()
                .debug_selector(|| "status-cursors".to_string())
                .child(SharedString::from(tr!("cursors.count", count = count)))
        })
    }

    pub(super) fn render_indentation(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let state = self.state.read(cx);
        if state.browses.active().is_some() {
            return None;
        }
        let panel = self.editor_for(state.tabs.active_id()?, cx)?;
        let view = panel.read(cx).indentation_view(cx);
        let label = match view.unit {
            Indentation::Spaces(count) => tr!("indentation.spaces", count = count),
            Indentation::Tabs => tr!("indentation.tabs", count = view.width),
        };
        let button = crate::focus::button("status-indentation", cx)
            .label(SharedString::from(label))
            .ghost()
            .xsmall()
            .tooltip(crate::i18n::text("indentation.tooltip"))
            .dropdown_menu(move |menu, _, _| {
                let item = |label: String, width: Option<u8>, checked: bool| {
                    let panel = panel.downgrade();
                    PopupMenuItem::new(SharedString::from(label))
                        .checked(checked)
                        .on_click(move |_: &ClickEvent, _, cx| {
                            panel
                                .update(cx, |panel, cx| panel.choose_indentation(width, cx))
                                .ok();
                        })
                };
                let menu = WIDTHS.into_iter().fold(menu, |menu, width| {
                    let label = tr!("indentation.spaces", count = width);
                    menu.item(item(label, Some(width), view.chosen == Some(width)))
                });
                let automatic = crate::i18n::text("indentation.automatic").to_string();
                menu.separator()
                    .item(item(automatic, None, view.chosen.is_none()))
            });
        Some(toolbar::tagged("status-indentation", button))
    }
}
