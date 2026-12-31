//! The right-click menu of a browse grid's cells.

use gpui::{Context, Focusable as _, Window};

use super::BrowsePanel;
use crate::key_menu::add_key_entries;
use crate::{
    grid_copy::copy_as_entries,
    menus::{self, EntryState},
    popup::Popup,
    registry::ActionId,
};

impl BrowsePanel {
    /// Offers what can be done to the selection.
    pub(super) fn open_context_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_editing() {
            return;
        }
        let Some((_, table)) = &self.table else {
            return;
        };
        let focus = table.focus_handle(cx);
        let groups = self.context_entries(cx);
        let target = focus.clone();
        let keys = self.key_entries(cx);
        let panel = cx.weak_entity();
        let grid = table.read(cx);
        let formats = copy_as_entries(&grid.selection(cx), grid.delegate(cx).extent(cx));
        let popup = Popup::open_with(
            focus,
            move |menu, window, cx| {
                let menu = match &keys {
                    Some(keys) => add_key_entries(menu, keys, panel, &target, window, cx),
                    None => menu,
                };
                groups
                    .iter()
                    .enumerate()
                    .fold(menu, |menu, (index, group)| {
                        let menu = if index > 0 { menu.separator() } else { menu };
                        group.iter().fold(menu, |menu, state| {
                            let menu = menus::entry(menu, state.clone(), &target);
                            if state.id != ActionId::Copy {
                                return menu;
                            }
                            let opener = EntryState::new(ActionId::CopyAs, true);
                            let formats = formats.clone();
                            menus::submenu(menu, opener, formats, &target, window, cx)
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
            entry(ActionId::ExportResult, self.can_export(cx)),
            entry(ActionId::ShowValue, true),
            entry(ActionId::SaveValueAs, true),
        ];
        let Some(model) = state.browse(self.browse).filter(|model| model.can_edit()) else {
            return vec![view];
        };
        let can_edit = state.browse_can_edit(self.browse);
        let one_cell = !self.has_several_cells(cx);
        let titled = |id: ActionId| {
            let mut state = entry(id, can_edit);
            state.title = self.rows_title(id, cx);
            state
        };
        let pending = state.staged_change_count(self.browse) > 0;
        let idle = !model.is_busy();
        vec![
            vec![
                entry(ActionId::EditCell, can_edit),
                entry(ActionId::SetCellNull, can_edit && one_cell),
                entry(ActionId::SetCellDefault, can_edit && one_cell),
            ],
            vec![
                entry(ActionId::AddRow, can_edit),
                titled(ActionId::DeleteRow),
                titled(ActionId::RevertRow),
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
