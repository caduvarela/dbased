//! Our own title bar (docs/PROJECT.md 6.4): one row with the window's buttons, the menu
//! folded behind a button, what is on screen, and room to drag. Where the system keeps its
//! title bar, the menu row is drawn instead.

use gpui::{
    AnyElement, App, Context, Decorations, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, WindowButton,
    WindowButtonLayout, WindowControlArea, WindowControls, anchored, deferred, div, point,
    prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, TITLE_BAR_HEIGHT,
    WindowExt as _, button::Button, h_flex,
};

use super::Workspace;
use crate::{environment, search_box, state::kind_label};

/// The room macOS needs on the left for its own window buttons.
const TRAFFIC_LIGHTS_WIDTH: f32 = 80.0;

#[derive(Default)]
pub(super) struct TitleBar {
    /// The pointer went down on the bar, so moving it moves the window.
    drag_armed: bool,
    /// Draws the bar with these buttons whatever the display says, for tests and
    /// screenshots, which have no window manager to ask.
    forced_buttons: Option<WindowButtonLayout>,
}

/// Whether the window keeps the system's title bar, so that drawing ours would make two,
/// or leave a window that cannot be moved.
fn system_keeps_title_bar(linux: bool, decorations: Decorations) -> bool {
    linux && matches!(decorations, Decorations::Server)
}

/// The buttons for each side, in the order the desktop wants them, without those the
/// window manager cannot honour.
fn window_buttons(
    layout: WindowButtonLayout,
    supported: WindowControls,
) -> (Vec<WindowButton>, Vec<WindowButton>) {
    let offered = |button: &WindowButton| match button {
        WindowButton::Minimize => supported.minimize,
        WindowButton::Maximize => supported.maximize,
        WindowButton::Close => true,
    };
    let side = |buttons: [Option<WindowButton>; 3]| {
        buttons.into_iter().flatten().filter(offered).collect()
    };
    (side(layout.left), side(layout.right))
}

/// Where Windows puts them, and the fallback when the desktop does not say.
const RIGHT_SIDE: WindowButtonLayout = WindowButtonLayout {
    left: [None; 3],
    right: [
        Some(WindowButton::Minimize),
        Some(WindowButton::Maximize),
        Some(WindowButton::Close),
    ],
};

impl Workspace {
    /// The row above the panels: the title bar, or the menu row under the system's one.
    pub(super) fn render_top(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let linux = cfg!(any(target_os = "linux", target_os = "freebsd"));
        let forced = self.title_bar.forced_buttons.is_some();
        if !forced && system_keeps_title_bar(linux, window.window_decorations()) {
            return self.render_menu_bar(window, cx);
        }
        Some(self.render_title_bar(window, cx))
    }

    fn render_title_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // @NOTE: macOS keeps its own window buttons and menu bar.
        let macos = cfg!(target_os = "macos") && self.title_bar.forced_buttons.is_none();
        let (left, right) = if macos {
            (Vec::new(), Vec::new())
        } else {
            self.window_button_sides(window, cx)
        };
        let menu_open = self.menu.is_some();
        let left = self.render_window_buttons(&left, window, cx);
        let right = self.render_window_buttons(&right, window, cx);
        let menu_button = (!macos).then(|| self.render_menu_button(cx));
        let menu_words = (!macos && menu_open).then(|| self.render_menu_words(cx));
        let context = (macos || !menu_open).then(|| self.render_title_context(cx));
        let drag_area = self.render_drag_area(context, cx);
        h_flex()
            .id("title-bar")
            .debug_selector(|| "title-bar".to_string())
            .h(TITLE_BAR_HEIGHT)
            .w_full()
            .flex_shrink_0()
            .items_center()
            .border_b_1()
            .border_color(cx.theme().title_bar_border)
            .bg(cx.theme().title_bar)
            .when(macos && !window.is_fullscreen(), |bar| {
                bar.pl(px(TRAFFIC_LIGHTS_WIDTH))
            })
            .child(left)
            .children(menu_button)
            .children(menu_words)
            .child(drag_area)
            // @NOTE: outside the drag area, so that pressing it never moves the window.
            .child(search_box::entry_button())
            .child(right)
            .into_any_element()
    }

    /// A dialog covers the whole window, its title bar included. The buttons and the room to
    /// drag are drawn again above it, so that the window can still be moved, minimized,
    /// maximized and closed.
    pub(super) fn render_window_controls_over_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if !window.has_active_dialog(cx) || self.system_draws_title_bar(window) {
            return None;
        }
        let (left, right) = self.window_button_sides(window, cx);
        let left = self.render_window_buttons(&left, window, cx);
        let right = self.render_window_buttons(&right, window, cx);
        let bar = h_flex()
            .debug_selector(|| "dialog-window-controls".to_string())
            .w(window.viewport_size().width)
            .h(TITLE_BAR_HEIGHT)
            .items_center()
            .occlude()
            .child(left)
            .child(self.render_drag_area(None, cx))
            .child(right);
        let over_dialogs = gpui_base::layer_priority(gpui_base::POPUP_PRIORITY);
        Some(
            deferred(anchored().position(point(px(0.), px(0.))).child(bar))
                .with_priority(over_dialogs),
        )
    }

    fn system_draws_title_bar(&self, window: &Window) -> bool {
        let linux = cfg!(any(target_os = "linux", target_os = "freebsd"));
        let forced = self.title_bar.forced_buttons.is_some();
        // @NOTE: macOS keeps its own window buttons.
        let macos = cfg!(target_os = "macos") && !forced;
        macos || (!forced && system_keeps_title_bar(linux, window.window_decorations()))
    }

    /// The buttons of the left side and of the right side.
    fn window_button_sides(
        &self,
        window: &Window,
        cx: &App,
    ) -> (Vec<WindowButton>, Vec<WindowButton>) {
        let layout = self
            .title_bar
            .forced_buttons
            .or_else(|| cx.button_layout())
            .unwrap_or(RIGHT_SIDE);
        window_buttons(layout, window.window_controls())
    }

    fn render_menu_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let button = Button::new("menu-button")
            .icon(IconName::Menu)
            .small()
            .outline()
            .selected(self.menu.is_some())
            .tooltip(crate::i18n::text("title_bar.menu_tooltip"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|workspace, _, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    if workspace.menu.is_some() {
                        workspace.close_menu(window, cx);
                    } else {
                        workspace.open_menu(0, window, cx);
                    }
                }),
            );
        div()
            .debug_selector(|| "menu-button".to_string())
            .px_1()
            .child(button)
            .into_any_element()
    }

    /// The application, then the connection of the tab on screen.
    fn render_title_context(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = self.state.read(cx);
        let connection = state
            .active_connection()
            .and_then(|id| state.connections.get(id))
            .map(|connection| {
                let engine = kind_label(connection.settings.kind());
                let environment = connection.settings.environment.clone();
                let mark = (connection.id, environment, connection.state);
                (connection.settings.name.clone(), engine, mark)
            });
        h_flex()
            .debug_selector(|| "title-context".to_string())
            .min_w_0()
            .gap_2()
            .px_2()
            .text_sm()
            .child(div().font_weight(gpui::FontWeight::BOLD).child("DBased"))
            .children(connection.map(|(name, engine, (id, environment, state))| {
                let icon = environment::marked_icon(
                    "title-connection",
                    id.0,
                    environment.as_ref(),
                    state,
                    cx,
                );
                let shown = environment.map(|environment| {
                    environment::environment_name(&environment, cx)
                        .debug_selector(|| "title-environment".to_string())
                });
                h_flex()
                    .min_w_0()
                    .gap_2()
                    .items_center()
                    .child(icon)
                    .child(div().truncate().child(name))
                    .children(shown)
                    .child(div().text_color(cx.theme().muted_foreground).child(engine))
            }))
            .into_any_element()
    }

    /// The part of the bar that moves the window. Windows does it from the area alone;
    /// elsewhere the pointer is followed here.
    fn render_drag_area(&self, content: Option<AnyElement>, cx: &mut Context<Self>) -> AnyElement {
        let area = h_flex()
            .id("title-drag-area")
            .debug_selector(|| "title-drag-area".to_string())
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .window_control_area(WindowControlArea::Drag)
            .children(content);
        if cfg!(target_os = "windows") {
            return area.into_any_element();
        }
        area.on_mouse_down(
            MouseButton::Left,
            cx.listener(|workspace, event: &gpui::MouseDownEvent, window, _| {
                // @NOTE: dragging the bar must not take the keyboard from the editor.
                window.prevent_default();
                workspace.title_bar.drag_armed = event.click_count == 1;
                if event.click_count == 2 {
                    if cfg!(target_os = "macos") {
                        window.titlebar_double_click();
                    } else {
                        window.zoom_window();
                    }
                }
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|workspace, _, _, _| workspace.title_bar.drag_armed = false),
        )
        .on_mouse_down_out(cx.listener(|workspace, _, _, _| {
            workspace.title_bar.drag_armed = false;
        }))
        .on_mouse_move(cx.listener(|workspace, _, window, _| {
            if std::mem::take(&mut workspace.title_bar.drag_armed) {
                window.start_window_move();
            }
        }))
        .on_mouse_down(MouseButton::Right, |event, window, _| {
            window.prevent_default();
            window.show_window_menu(event.position);
        })
        .into_any_element()
    }

    fn render_window_buttons(
        &self,
        buttons: &[WindowButton],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let maximized = window.is_maximized();
        h_flex()
            .h_full()
            .flex_shrink_0()
            .children(buttons.iter().map(|&button| {
                let (icon, area) = match button {
                    WindowButton::Minimize => (IconName::WindowMinimize, WindowControlArea::Min),
                    WindowButton::Maximize if maximized => {
                        (IconName::WindowRestore, WindowControlArea::Max)
                    }
                    WindowButton::Maximize => (IconName::WindowMaximize, WindowControlArea::Max),
                    WindowButton::Close => (IconName::WindowClose, WindowControlArea::Close),
                };
                let (hover, hover_foreground) = if button == WindowButton::Close {
                    (cx.theme().danger, cx.theme().danger_foreground)
                } else {
                    (cx.theme().secondary_hover, cx.theme().secondary_foreground)
                };
                let control = div()
                    .id(button.id())
                    .debug_selector(move || format!("window-{}", button.id()))
                    .flex()
                    .w(TITLE_BAR_HEIGHT)
                    .h_full()
                    .items_center()
                    .justify_center()
                    .hover(move |style| style.bg(hover).text_color(hover_foreground))
                    .child(Icon::new(icon).small());
                // @NOTE: Windows acts on the area itself; a click handler would act twice.
                if cfg!(target_os = "windows") {
                    return control.window_control_area(area);
                }
                control
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(move |workspace, _, window, cx| {
                        workspace.press_window_button(button, window, cx);
                    }))
            }))
            .into_any_element()
    }

    fn press_window_button(
        &mut self,
        button: WindowButton,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match button {
            WindowButton::Minimize => window.minimize_window(),
            WindowButton::Maximize => window.zoom_window(),
            // @NOTE: the same way out as the menu's Quit, so unsaved work is asked about.
            WindowButton::Close => self.quit(window, cx),
        }
    }
}

#[cfg(any(test, feature = "scenarios"))]
impl Workspace {
    /// Draws our title bar with the buttons on the left, as MATE has them.
    pub fn force_title_bar(&mut self, cx: &mut Context<Self>) {
        self.title_bar.forced_buttons = Some(WindowButtonLayout {
            left: [
                Some(WindowButton::Close),
                Some(WindowButton::Maximize),
                Some(WindowButton::Minimize),
            ],
            right: [None; 3],
        });
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use gpui::Tiling;

    use super::*;

    #[test]
    fn the_system_title_bar_stays_only_where_linux_draws_it() {
        let client = Decorations::Client {
            tiling: Tiling::default(),
        };

        assert!(system_keeps_title_bar(true, Decorations::Server));
        assert!(!system_keeps_title_bar(true, client));
        // @NOTE: Windows and macOS report server decorations and still let us draw.
        assert!(!system_keeps_title_bar(false, Decorations::Server));
    }

    #[test]
    fn buttons_follow_the_desktop_and_what_it_supports() {
        let mate = WindowButtonLayout {
            left: [
                Some(WindowButton::Close),
                Some(WindowButton::Maximize),
                Some(WindowButton::Minimize),
            ],
            right: [None; 3],
        };
        let all = WindowControls::default();
        let tiling = WindowControls {
            minimize: false,
            maximize: false,
            ..all
        };

        use WindowButton::{Close, Maximize, Minimize};
        assert_eq!(
            window_buttons(mate, all),
            (vec![Close, Maximize, Minimize], vec![])
        );
        assert_eq!(
            window_buttons(RIGHT_SIDE, all),
            (vec![], vec![Minimize, Maximize, Close])
        );
        assert_eq!(window_buttons(RIGHT_SIDE, tiling), (vec![], vec![Close]));
    }
}
