//! The command palette (docs/PROJECT.md "Command Palette"): the action registry in a
//! dialog, fuzzy filtered, with each action's default shortcut.

use std::cell::Cell;

use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, IntoElement, Keystroke, ParentElement as _,
    Render, Styled as _, Window, div, px,
};
use gpui_component::{
    Disableable as _, WindowExt as _,
    command::{Command, CommandItem, CommandState},
    h_flex,
    kbd::Kbd,
};

use crate::{
    registry::{ACTIONS, ActionId, ActionSpec},
    state::rank,
};

const PALETTE_WIDTH: f32 = 520.0;

#[derive(Clone)]
struct PaletteEntry {
    spec: &'static ActionSpec,
    enabled: bool,
}

pub struct CommandPalette {
    command: Entity<CommandState>,
    entries: Vec<PaletteEntry>,
    query: String,
    /// The chosen action is dispatched from this element, whatever had focus before.
    target: FocusHandle,
}

/// Opens the palette. `is_enabled` says which actions make sense right now.
pub fn open(
    target: FocusHandle,
    is_enabled: impl Fn(ActionId) -> bool,
    window: &mut Window,
    cx: &mut App,
) -> Entity<CommandPalette> {
    let entries = ACTIONS
        .iter()
        .filter(|spec| spec.listed_in_palette())
        .map(|spec| PaletteEntry {
            spec,
            enabled: is_enabled(spec.id),
        })
        .collect();
    let command = cx.new(|cx| CommandState::new(window, cx));
    let palette = cx.new(|_| CommandPalette {
        command: command.clone(),
        entries,
        query: String::new(),
        target,
    });
    let content = palette.clone();
    let initial_focus = Cell::new(true);
    window.open_dialog(cx, move |shell, window, cx| {
        if initial_focus.replace(false) {
            command.update(cx, |command, cx| command.focus(window, cx));
        }
        shell
            .close_button(false)
            .p_0()
            .w(px(PALETTE_WIDTH))
            .child(content.clone())
    });
    palette
}

impl CommandPalette {
    /// The entries matching the query, best first.
    fn matches(&self) -> Vec<PaletteEntry> {
        // @NOTE: a command is found by its name in either language; each entry stands twice
        // in the candidates and is listed where its better name ranks.
        let titles = self
            .entries
            .iter()
            .flat_map(|entry| [entry.spec.title(), entry.spec.english_title()]);
        let mut found: Vec<usize> = Vec::new();
        for candidate in rank(&self.query, titles) {
            let index = candidate / 2;
            if !found.contains(&index) {
                found.push(index);
            }
        }
        found
            .into_iter()
            .map(|index| self.entries[index].clone())
            .collect()
    }

    #[cfg(test)]
    pub fn visible_titles(&self) -> Vec<&'static str> {
        self.matches()
            .iter()
            .map(|entry| entry.spec.title())
            .collect()
    }

    #[cfg(test)]
    pub fn is_enabled(&self, id: ActionId) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.spec.id == id && entry.enabled)
    }
}

fn item(entry: &PaletteEntry) -> CommandItem {
    let title = entry.spec.title();
    let keystroke: Option<Keystroke> = entry.spec.keystroke();
    CommandItem::new()
        .label(title)
        .disabled(!entry.enabled)
        .child(move |_, _| {
            h_flex()
                .flex_1()
                .gap_2()
                .justify_between()
                .child(div().child(title))
                .children(keystroke.clone().map(Kbd::new))
        })
}

impl Render for CommandPalette {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let matches = self.matches();
        let items: Vec<CommandItem> = matches.iter().map(item).collect();
        let shown: Vec<&'static ActionSpec> = matches.iter().map(|entry| entry.spec).collect();
        let palette = cx.weak_entity();
        let target = self.target.clone();
        Command::new(&self.command)
            .bordered(false)
            // @NOTE: the built-in filter only matches substrings; ours is fuzzy.
            .filterable(false)
            .placeholder(crate::i18n::text("palette.placeholder"))
            .items(items)
            .on_query(move |query, _, cx| {
                let query = query.to_string();
                palette
                    .update(cx, |palette, cx| {
                        palette.query = query;
                        cx.notify();
                    })
                    .ok();
            })
            .on_confirm(move |index, window, cx| {
                let Some(spec) = shown.get(index.row) else {
                    return;
                };
                // @NOTE: closed first, so an action that moves focus or opens a dialog wins.
                window.close_dialog(cx);
                target.dispatch_action(spec.action().as_ref(), window, cx);
            })
    }
}
