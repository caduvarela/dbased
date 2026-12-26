//! Zooming the editor text from the keyboard: the editor font size setting, one step at a
//! time, written once the key rests (docs/PROJECT.md 5.2, 9.4).

use std::time::Duration;

use gpui::{App, Context, InteractiveElement};

use super::Workspace;
use crate::{
    actions::{ResetZoom, ZoomIn, ZoomOut},
    settings::{DEFAULT_EDITOR_FONT_SIZE, EDITOR_FONT_SIZES, Setting},
    theme,
};

/// Longer than the gap between two repeats of a held key.
pub(crate) const ZOOM_SAVE_DELAY: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy)]
pub(super) enum Zoom {
    In,
    Out,
    Reset,
}

impl Zoom {
    /// The size one step from `current`; none when there is nowhere to go.
    fn step(self, current: u16) -> Option<u16> {
        let next = match self {
            Self::In => current.saturating_add(1),
            Self::Out => current.saturating_sub(1),
            Self::Reset => DEFAULT_EDITOR_FONT_SIZE,
        };
        (next != current && EDITOR_FONT_SIZES.contains(&next)).then_some(next)
    }
}

impl Workspace {
    pub(super) fn register_zoom_actions<E: InteractiveElement>(
        element: E,
        cx: &mut Context<Self>,
    ) -> E {
        element
            .on_action(cx.listener(|workspace, _: &ZoomIn, _, cx| {
                workspace.zoom_editor(Zoom::In, cx);
            }))
            .on_action(cx.listener(|workspace, _: &ZoomOut, _, cx| {
                workspace.zoom_editor(Zoom::Out, cx);
            }))
            .on_action(cx.listener(|workspace, _: &ResetZoom, _, cx| {
                workspace.zoom_editor(Zoom::Reset, cx);
            }))
    }

    pub(super) fn can_zoom(&self, zoom: Zoom, cx: &App) -> bool {
        self.editor_on_screen(cx).is_some() && zoom.step(self.settings.editor_font_size).is_some()
    }

    fn zoom_editor(&mut self, zoom: Zoom, cx: &mut Context<Self>) {
        if self.editor_on_screen(cx).is_none() {
            return;
        }
        let Some(size) = zoom.step(self.settings.editor_font_size) else {
            return;
        };
        self.settings.apply(Setting::EditorFontSize(size));
        theme::apply_editor_font(size, cx);
        cx.notify();
        self.save_zoom_once_still(cx);
    }

    fn save_zoom_once_still(&mut self, cx: &mut Context<Self>) {
        let timer = cx.background_executor().timer(ZOOM_SAVE_DELAY);
        self.pending_zoom_save = Some(cx.spawn(async move |this, cx| {
            timer.await;
            this.update(cx, |workspace, cx| workspace.flush_zoom_save(cx))
                .ok();
        }));
    }

    /// Writes a waiting zoom now; the window may be about to close.
    pub(super) fn flush_zoom_save(&mut self, cx: &mut Context<Self>) {
        if self.pending_zoom_save.take().is_some() {
            let setting = Setting::EditorFontSize(self.settings.editor_font_size);
            self.save_setting(setting, cx);
        }
    }
}
