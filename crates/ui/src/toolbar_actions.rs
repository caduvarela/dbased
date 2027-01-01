//! The action buttons of a tab's toolbar, which give way in a narrow tab: first their labels,
//! then the buttons themselves, into one menu (docs/PROJECT.md 19.1).

use std::rc::Rc;

use gpui::{
    App, Context, Div, Entity, InteractiveElement as _, ParentElement as _, Pixels, SharedString,
    Styled as _, Window, div, prelude::FluentBuilder as _,
};
use gpui_component::{
    Disableable as _, ElementExt as _, Sizable as _,
    button::ButtonVariants as _,
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
};
use gpui_kit_assets::IconName;

use crate::{look, toolbar};

// @NOTE: estimates of the small buttons in the interface font; they only pick a layout.
const CHARACTER_WIDTH: f32 = 7.4;
const ICON_WIDTH: f32 = 28.0;
const GAP: f32 = 4.0;
const DIVIDER_WIDTH: f32 = 9.0;
/// The padding at both ends of the bar.
const PADDING: f32 = 16.0;

/// How much of the action buttons fits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Room {
    #[default]
    Labels,
    Icons,
    Menu,
}

type Run = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct ToolbarAction {
    pub selector: &'static str,
    pub icon: IconName,
    /// Shown next to the icon while there is room.
    pub label: Option<SharedString>,
    /// The tooltip, and the entry of the menu.
    pub text: SharedString,
    pub enabled: bool,
    pub primary: bool,
    /// Starts a group, after a divider.
    pub divided: bool,
    run: Run,
}

impl ToolbarAction {
    pub fn new(
        selector: &'static str,
        icon: IconName,
        text: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            selector,
            icon,
            label: None,
            text: text.into(),
            enabled: true,
            primary: false,
            divided: false,
            run: Rc::new(run),
        }
    }

    pub fn labelled(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn primary(mut self, primary: bool) -> Self {
        self.primary = primary;
        self
    }

    pub fn divided(mut self) -> Self {
        self.divided = true;
        self
    }

    fn width(&self, room: Room) -> f32 {
        let label = match (&self.label, room) {
            (Some(label), Room::Labels) => text_width(label) + GAP,
            _ => 0.0,
        };
        let divider = if self.divided { DIVIDER_WIDTH } else { 0.0 };
        ICON_WIDTH + label + divider + GAP
    }
}

pub fn text_width(text: &str) -> f32 {
    text.chars().count() as f32 * CHARACTER_WIDTH
}

/// What fits in a bar `width` wide beside `taken` pixels of other things. A width not yet
/// measured is taken to be wide.
pub fn room(width: Pixels, taken: f32, actions: &[ToolbarAction]) -> Room {
    let width = f32::from(width);
    let needed = |room| {
        let buttons: f32 = actions.iter().map(|action| action.width(room)).sum();
        PADDING + taken + buttons
    };
    if width <= 0.0 || needed(Room::Labels) <= width {
        Room::Labels
    } else if needed(Room::Icons) <= width {
        Room::Icons
    } else {
        Room::Menu
    }
}

/// A toolbar that takes a second line instead of hiding what does not fit, and tells
/// `panel` how wide it is.
pub fn bar<P: 'static>(
    panel: Entity<P>,
    cx: &App,
    measured: impl Fn(&mut P, Pixels, &mut Context<P>) + 'static,
) -> Div {
    toolbar::bar(cx)
        .h_auto()
        .min_h(look::sizes(cx).toolbar)
        .flex_wrap()
        .py_0p5()
        .on_prepaint(move |bounds, _, cx| {
            // @NOTE: a change seen while drawing only counts once the frame is done.
            cx.defer(move |cx| {
                panel.update(cx, |panel, cx| measured(panel, bounds.size.width, cx));
            });
        })
}

fn button(action: &ToolbarAction, room: Room, cx: &App) -> Div {
    let run = action.run.clone();
    let label = action.label.clone().filter(|_| room == Room::Labels);
    let button = crate::focus::button(action.selector, cx)
        .icon(action.icon)
        .small()
        .map(|button| match (action.primary, &label) {
            (true, _) => button.primary(),
            (false, _) => button.ghost(),
        })
        .when_some(label, |button, label| button.label(label))
        .tooltip(action.text.clone())
        .disabled(!action.enabled)
        .on_click(move |_, window, cx| run(window, cx));
    toolbar::tagged(action.selector, button)
}

/// The buttons side by side.
pub fn buttons(actions: &[ToolbarAction], room: Room, cx: &App) -> Div {
    let mut row = h_flex().flex_shrink_0().items_center().gap_1();
    for action in actions {
        if action.divided {
            row = row.child(toolbar::divider(cx));
        }
        row = row.child(button(action, room, cx));
    }
    row
}

/// The one button that holds them all.
pub fn menu(actions: Vec<ToolbarAction>, cx: &App) -> Div {
    let actions = Rc::new(actions);
    let button = crate::focus::button("toolbar-more", cx)
        .icon(IconName::Ellipsis)
        .small()
        .ghost()
        .dropdown_menu(move |menu, _, _| {
            actions.iter().fold(menu, |menu, action| {
                let run = action.run.clone();
                let item = PopupMenuItem::new(action.text.clone())
                    .disabled(!action.enabled)
                    .on_click(move |_, window, cx| run(window, cx));
                let menu = if action.divided {
                    menu.separator()
                } else {
                    menu
                };
                menu.item(item)
            })
        });
    div()
        .debug_selector(|| "toolbar-more".to_string())
        .flex_shrink_0()
        .child(button)
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use super::*;

    fn action(label: Option<&'static str>) -> ToolbarAction {
        let action = ToolbarAction::new("a", IconName::Copy, "Copy", |_, _| {});
        match label {
            Some(label) => action.labelled(label),
            None => action,
        }
    }

    #[test]
    fn labels_go_first_and_then_the_buttons() {
        let actions = [action(Some("Open in New Query")), action(None)];
        let wide = |width: f32| room(px(width), 100.0, &actions);
        assert_eq!(wide(0.0), Room::Labels);
        assert_eq!(wide(600.0), Room::Labels);
        assert_eq!(wide(200.0), Room::Icons);
        assert_eq!(wide(150.0), Room::Menu);
    }
}
