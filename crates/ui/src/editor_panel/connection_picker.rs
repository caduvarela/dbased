//! The connection of a tab: its button and the list under it, searched as it is typed, which
//! `Ctrl+L` opens too (docs/PROJECT.md 32.7).

use dbased_commands::ConnectionId;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window, anchored, deferred, div,
    prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Disableable as _, Sizable as _, ThemeStyled as _,
    button::Button,
    command::{Command, CommandGroup, CommandItem, CommandState},
    v_flex,
};

use super::{ConnectionRow, EditorPanel, EditorPanelEvent, connection_rows};
use crate::{
    registry::{self, ActionId},
    toolbar,
};

const WIDTH: f32 = 320.0;
const LIST_HEIGHT: f32 = 320.0;

/// The list while it is open.
pub(super) struct Picker {
    command: Entity<CommandState>,
}

/// The rows as the list shows them: one group for each run of connections of one folder.
fn grouped(rows: Vec<ConnectionRow>) -> Vec<Vec<ConnectionRow>> {
    let mut groups: Vec<Vec<ConnectionRow>> = Vec::new();
    for row in rows {
        match groups.last_mut() {
            Some(group)
                if group
                    .first()
                    .is_some_and(|first| first.folder == row.folder) =>
            {
                group.push(row);
            }
            _ => groups.push(vec![row]),
        }
    }
    groups
}

impl EditorPanel {
    /// Opens the list with its search focused. A tab that cannot change its connection
    /// answers with why.
    pub fn open_connection_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(reason) = self.state.read(cx).connection_switch_block(self.tab) {
            self.state.update(cx, |state, cx| {
                state.show_notice(reason.to_string());
                cx.notify();
            });
            return;
        }
        self.close_suggestions(cx);
        let command = cx.new(|cx| CommandState::new(window, cx));
        command.update(cx, |command, cx| command.focus(window, cx));
        self.picker = Some(Picker { command });
        cx.notify();
    }

    /// Closes the list and gives the keyboard back to the text.
    pub(super) fn close_connection_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.take().is_some() {
            self.focus(window, cx);
            cx.notify();
        }
    }

    #[cfg(test)]
    pub fn connection_picker_is_open(&self) -> bool {
        self.picker.is_some()
    }

    pub(super) fn connection_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = self.state.read(cx);
        let tab = state.tabs.get(self.tab);
        let current = tab.map(|tab| tab.connection);
        let selected = connection_rows(state)
            .into_iter()
            .find(|row| Some(row.id) == current);
        let without_one = tab.filter(|tab| tab.unbound.is_some()).map_or_else(
            || crate::i18n::text("connection.none").to_string(),
            |tab| state.tab_connection_name(tab),
        );
        let blocked = state.connection_switch_block(self.tab);
        let button = Button::new(("connection-picker", self.tab.0))
            .small()
            .outline()
            .dropdown_caret(true)
            .map(|button| match &selected {
                Some(row) => button.child(row.render(cx)),
                None => button.label(SharedString::from(without_one)),
            });
        if let Some(reason) = blocked {
            return toolbar::tagged("connection-picker", button.disabled(true).tooltip(reason))
                .into_any_element();
        }
        let button = button
            .tooltip(registry::tooltip(ActionId::PickConnection))
            .on_click(cx.listener(|panel, _, window, cx| {
                if panel.picker.is_some() {
                    panel.close_connection_picker(window, cx);
                } else {
                    panel.make_active(cx);
                    panel.open_connection_picker(window, cx);
                }
            }));
        let list = self
            .picker
            .as_ref()
            .map(|picker| self.picker_list(picker, current, cx));
        v_flex()
            .child(toolbar::tagged("connection-picker", button))
            .child(div().h_0().children(list))
            .into_any_element()
    }

    fn picker_list(
        &self,
        picker: &Picker,
        current: Option<ConnectionId>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let groups = grouped(connection_rows(self.state.read(cx)));
        let ids: Vec<Vec<ConnectionId>> = groups
            .iter()
            .map(|group| group.iter().map(|row| row.id).collect())
            .collect();
        let confirmed = cx.weak_entity();
        let cancelled = cx.weak_entity();
        let mut command = Command::new(&picker.command)
            .bordered(false)
            .max_h(px(LIST_HEIGHT))
            .scroll_bounce(false)
            .placeholder(crate::i18n::text("connection.search"))
            .on_confirm(move |path, window, cx| {
                let picked = ids
                    .get(path.section)
                    .and_then(|group| group.get(path.row))
                    .copied();
                confirmed
                    .update(cx, |panel, cx| {
                        panel.close_connection_picker(window, cx);
                        if let Some(id) = picked {
                            cx.emit(EditorPanelEvent::ConnectionPicked(id));
                        }
                    })
                    .ok();
            })
            .on_cancel(move |window, cx| {
                cancelled
                    .update(cx, |panel, cx| panel.close_connection_picker(window, cx))
                    .ok();
            });
        for group in groups {
            let heading = group.first().and_then(|row| row.folder.clone());
            let items = group.into_iter().map(|row| item(row, current));
            let mut shown = CommandGroup::new().items(items);
            if let Some(heading) = heading {
                shown = shown.label(heading);
            }
            command = command.group(shown);
        }
        let outside = cx.listener(|panel, _, window, cx| {
            panel.close_connection_picker(window, cx);
        });
        let surface = v_flex()
            .debug_selector(|| "connection-list".to_string())
            .w(px(WIDTH))
            .occlude()
            .popover_style(cx)
            .on_mouse_down_out(outside)
            .child(command);
        deferred(
            anchored()
                .snap_to_window_with_margin(px(8.0))
                .child(surface),
        )
        .with_priority(gpui_base::layer_priority(gpui_base::POPUP_PRIORITY))
    }
}

fn item(row: ConnectionRow, current: Option<ConnectionId>) -> CommandItem {
    let checked = Some(row.id) == current;
    let folder = row.folder.clone();
    CommandItem::new()
        .label(SharedString::from(row.name.clone()))
        .keywords(folder.into_iter().chain([SharedString::from(row.engine)]))
        .checked(checked)
        .child(move |_, cx: &mut App| row.render(cx))
}
