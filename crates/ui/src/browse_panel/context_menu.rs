//! The right-click menu of a browse grid's cells.

use gpui::{Context, Focusable as _, Window};

use super::BrowsePanel;
use crate::{
    menus::{self, EntryState},
    popup::Popup,
    registry::ActionId,
};

impl BrowsePanel {
    /// Selects the cell under the pointer and offers what can be done to it.
    pub(super) fn open_context_menu(
        &mut self,
        row: usize,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_editing() {
            return;
        }
        let Some((_, table)) = &self.table else {
            return;
        };
        table.update(cx, |table, cx| table.set_selected_cell(row, column, cx));
        let focus = table.focus_handle(cx);
        let groups = self.context_entries(cx);
        let target = focus.clone();
        let popup = Popup::open(
            focus,
            move |menu| {
                groups
                    .iter()
                    .enumerate()
                    .fold(menu, |menu, (index, group)| {
                        let menu = if index > 0 { menu.separator() } else { menu };
                        group.iter().fold(menu, |menu, state| {
                            menus::entry(menu, state.clone(), &target)
                        })
                    })
            },
            |panel: &mut Self, cx| {
                panel.context_menu = None;
                cx.notify();
            },
            window,
            cx,
        );
        self.context_menu = Some(popup.at(window.mouse_position()));
        cx.notify();
    }

    /// The entries in groups; a read-only table only has what changes nothing.
    fn context_entries(&self, cx: &Context<Self>) -> Vec<Vec<EntryState>> {
        let state = self.state.read(cx);
        let entry = EntryState::new;
        let view = vec![
            entry(ActionId::Copy, true),
            entry(ActionId::AutosizeColumns, true),
            entry(ActionId::ShowValue, true),
            entry(ActionId::SaveValueAs, true),
        ];
        let Some(model) = state.browse(self.browse).filter(|model| model.can_edit()) else {
            return vec![view];
        };
        let can_edit = state.browse_can_edit(self.browse);
        let pending = state.staged_change_count(self.browse) > 0;
        let idle = !model.is_busy();
        vec![
            vec![
                entry(ActionId::EditCell, can_edit),
                entry(ActionId::SetCellNull, can_edit),
                entry(ActionId::SetCellDefault, can_edit),
            ],
            vec![
                entry(ActionId::AddRow, can_edit),
                entry(ActionId::DeleteRow, can_edit),
                entry(ActionId::RevertRow, can_edit),
            ],
            vec![
                entry(ActionId::PreviewChanges, can_edit && pending),
                entry(ActionId::ApplyChanges, can_edit && pending),
                entry(ActionId::DiscardChanges, pending && idle),
            ],
            view,
        ]
    }
}
