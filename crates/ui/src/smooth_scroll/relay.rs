//! The same easing for a list that keeps its scroll handle to itself, as the search box's
//! does: the notch is handed back to it in pixels, a little on each frame.

use std::time::Duration;

use gpui::{
    App, Bounds, Modifiers, Pixels, PlatformInput, Point, ScrollDelta, ScrollEvent, Window,
};

use crate::state::Glide;

/// The list holds its own offsets within its ends, so the glide has none.
const UNBOUNDED: std::ops::RangeInclusive<f32> = f32::MIN..=f32::MAX;

/// The part of a notch the list has not been given yet.
pub(super) struct Relay {
    glide: Glide,
    target: f32,
    position: Point<Pixels>,
    modifiers: Modifiers,
    bounds: Bounds<Pixels>,
}

impl Relay {
    /// Adds a notch to what is left of the ones before, unless it turns back.
    pub(super) fn push(
        slot: &mut Option<Relay>,
        event: &ScrollEvent,
        delta: f32,
        bounds: Bounds<Pixels>,
    ) {
        let kept = slot
            .take()
            .filter(|relay| (relay.target - relay.glide.position()) * delta > 0.0);
        let mut relay = kept.unwrap_or(Relay {
            glide: Glide::at(0.0),
            target: 0.0,
            position: event.position,
            modifiers: event.modifiers,
            bounds,
        });
        relay.glide.push(delta, UNBOUNDED);
        relay.target += delta;
        relay.position = event.position;
        *slot = Some(relay);
    }

    /// The wheel event of one frame, and whether more are to come. Nothing once the pointer
    /// left, as the event would scroll what is under it now.
    pub(super) fn step(
        &mut self,
        elapsed: Duration,
        window: &Window,
    ) -> (Option<PlatformInput>, bool) {
        if !self.bounds.contains(&window.mouse_position()) {
            return (None, false);
        }
        let before = self.glide.position();
        self.glide.advance(elapsed);
        let moved = gpui::px(self.glide.position() - before);
        let event = ScrollEvent {
            position: self.position,
            delta: ScrollDelta::Pixels(gpui::point(gpui::px(0.0), moved)),
            modifiers: self.modifiers,
            ..ScrollEvent::default()
        };
        (Some(PlatformInput::Scroll(event)), !self.glide.is_settled())
    }
}

/// Gives `input` to the window, telling the listener to let it pass.
pub(super) fn deliver(
    relaying: &std::cell::Cell<bool>,
    input: PlatformInput,
    window: &mut Window,
    cx: &mut App,
) {
    relaying.set(true);
    window.dispatch_event(input, cx);
    relaying.set(false);
}
