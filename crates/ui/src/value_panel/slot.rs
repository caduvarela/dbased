//! The room for the panel beside one grid: makes the panel while the viewer is open, drops it
//! otherwise, and lays grid and room out by the space there is (docs/PROJECT.md 23.1).
//!
//! The room stays empty: the workspace draws the panel over it (23.9).

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, AppContext as _, Bounds, Context, Entity, IntoElement as _, ParentElement as _,
    Pixels, Size, Styled as _, Subscription, Window, canvas, div, px, size,
};
use gpui_component::{
    ActiveTheme as _,
    resizable::{ResizablePanelEvent, ResizableState, h_resizable, resizable_panel, v_resizable},
};

use super::{Choices, Source, ValuePanel};
use crate::{client::CommandSink, grid::Grid, state::UiState};

/// Narrower than this, the panel goes below the grid.
const NARROW_WIDTH: Pixels = px(560.0);
/// Narrow and lower than this, it takes the place of the grid.
const LOW_HEIGHT: Pixels = px(260.0);
const MIN_SIDE: Pixels = px(240.0);
const BELOW_SHARE: f32 = 0.4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arrangement {
    Beside,
    Below,
    Instead,
}

fn arrangement(room: Size<Pixels>) -> Arrangement {
    if room.width >= NARROW_WIDTH {
        Arrangement::Beside
    } else if room.height >= LOW_HEIGHT {
        Arrangement::Below
    } else {
        Arrangement::Instead
    }
}

pub struct ViewerSlot {
    panel: Option<Entity<ValuePanel>>,
    choices: Choices,
    split: Option<(Entity<ResizableState>, Subscription)>,
    /// Where the empty room was last drawn.
    place: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The size of grid and panel together, as last drawn.
    room: Rc<Cell<Size<Pixels>>>,
    focus_wanted: bool,
    save_wanted: bool,
}

impl Default for ViewerSlot {
    fn default() -> Self {
        Self {
            panel: None,
            choices: Choices::default(),
            split: None,
            place: Rc::default(),
            room: Rc::new(Cell::new(size(px(1000.0), px(600.0)))),
            focus_wanted: false,
            save_wanted: false,
        }
    }
}

/// What a slot needs from the tab it sits in.
pub struct Host<'a> {
    pub source: Source,
    pub grid: &'a Entity<Grid>,
    pub state: &'a Entity<UiState>,
    pub sink: &'a CommandSink,
}

impl ViewerSlot {
    pub fn panel(&self) -> Option<&Entity<ValuePanel>> {
        self.panel.as_ref()
    }

    /// The panel and where to draw it. Read it once the tabs of this frame are laid out.
    pub fn placed(&self) -> Option<(Entity<ValuePanel>, Bounds<Pixels>)> {
        self.panel.clone().zip(self.place.get())
    }

    /// Puts the keyboard in the panel once it is drawn.
    pub fn focus_when_shown(&mut self) {
        self.focus_wanted = true;
    }

    pub fn save_when_shown(&mut self) {
        self.save_wanted = true;
    }

    /// Lets go of the panel, its value and its image; the column choices stay.
    pub fn drop_panel<H: 'static>(&mut self, window: &mut Window, cx: &mut Context<H>) {
        let Some(panel) = self.panel.take() else {
            return;
        };
        self.place.set(None);
        let had_focus = panel.read(cx).contains_focus(window, cx);
        panel.update(cx, |panel, _| panel.release_image(window));
        if had_focus {
            panel.update(cx, |panel, cx| panel.leave(window, cx));
        }
    }

    /// The grid, with the panel beside it while the viewer is open.
    pub fn wrap<H: 'static>(
        &mut self,
        host: Host,
        grid: AnyElement,
        window: &mut Window,
        cx: &mut Context<H>,
    ) -> AnyElement {
        if !host.state.read(cx).viewer.open {
            self.drop_panel(window, cx);
            self.focus_wanted = false;
            self.save_wanted = false;
            return grid;
        }
        let panel = self.shown_panel(&host, window, cx);
        if std::mem::take(&mut self.save_wanted) {
            panel.update(cx, |panel, cx| panel.save_when_ready(window, cx));
        }
        if std::mem::take(&mut self.focus_wanted) {
            panel.update(cx, |panel, cx| panel.focus(window, cx));
        }
        let state = host.state.clone();
        let split = self.split(&state, window, cx);
        let width = px(state.read(cx).viewer.width);
        let room = self.room.get();
        let empty = self.empty_room();
        let body = match arrangement(room) {
            Arrangement::Beside => h_resizable("value-split")
                .with_state(&split)
                .child(
                    resizable_panel()
                        .size_range(MIN_SIDE..Pixels::MAX)
                        .child(div().size_full().flex().flex_col().child(grid)),
                )
                .child(
                    resizable_panel()
                        .size(width)
                        .size_range(MIN_SIDE..Pixels::MAX)
                        .fixed()
                        .child(
                            div()
                                .size_full()
                                .border_l_1()
                                .border_color(cx.theme().border)
                                .child(empty),
                        ),
                )
                .into_any_element(),
            Arrangement::Below => v_resizable("value-split-below")
                .child(resizable_panel().child(div().size_full().flex().flex_col().child(grid)))
                .child(
                    resizable_panel().size(room.height * BELOW_SHARE).child(
                        div()
                            .size_full()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .child(empty),
                    ),
                )
                .into_any_element(),
            Arrangement::Instead => div().size_full().child(empty).into_any_element(),
        };
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(self.measure(cx))
            .child(body)
            .into_any_element()
    }

    fn shown_panel<H: 'static>(
        &mut self,
        host: &Host,
        window: &mut Window,
        cx: &mut Context<H>,
    ) -> Entity<ValuePanel> {
        let same = self.panel.as_ref().is_some_and(|panel| {
            let panel = panel.read(cx);
            panel.source == host.source && panel.grid == *host.grid
        });
        if !same {
            self.drop_panel(window, cx);
        }
        let choices = self.choices.clone();
        let panel = self.panel.get_or_insert_with(|| {
            let (source, grid) = (host.source, host.grid.clone());
            let (state, sink) = (host.state.clone(), host.sink.clone());
            cx.new(|cx| ValuePanel::new(source, grid, state, sink, choices, window, cx))
        });
        panel.clone()
    }

    fn split<H: 'static>(
        &mut self,
        state: &Entity<UiState>,
        window: &mut Window,
        cx: &mut Context<H>,
    ) -> Entity<ResizableState> {
        let (split, _) = self.split.get_or_insert_with(|| {
            let split = cx.new(|_| ResizableState::default());
            let state = state.clone();
            let resized = cx.subscribe_in(
                &split,
                window,
                move |_, split, _: &ResizablePanelEvent, _, cx| {
                    let Some(width) = split.read(cx).sizes().get(1).copied() else {
                        return;
                    };
                    state.update(cx, |state, cx| {
                        state.viewer.width = width.as_f32();
                        cx.notify();
                    });
                },
            );
            (split, resized)
        });
        split.clone()
    }

    fn empty_room(&self) -> impl gpui::IntoElement + use<> {
        let place = self.place.clone();
        canvas(move |bounds, _, _| place.set(Some(bounds)), |_, _, _, _| {}).size_full()
    }

    /// Notes how much room there is, and draws again when that changes the arrangement.
    fn measure<H: 'static>(&self, cx: &mut Context<H>) -> impl gpui::IntoElement + use<H> {
        let room = self.room.clone();
        let host = cx.entity().downgrade();
        canvas(
            move |bounds, _, cx| {
                let before = room.replace(bounds.size);
                if arrangement(before) != arrangement(bounds.size) {
                    let host = host.clone();
                    cx.defer(move |cx| {
                        host.update(cx, |_, cx| cx.notify()).ok();
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }
}
