//! Eases wheel notches, which the platform delivers as one jump each, over a few frames
//! (docs/PROJECT.md 6.5).

mod relay;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

use gpui::{
    App, Axis, Bounds, DispatchPhase, Div, Entity, EntityId, HitboxBehavior, IntoElement,
    MouseDownEvent, ParentElement as _, Pixels, PlatformInput, Point, ScrollDelta, ScrollEvent,
    Styled as _, Subscription, Window, canvas, div, px,
};
use gpui_component::{
    scroll::ScrollbarHandle,
    table::{TableDelegate, TableState},
};

use crate::state::Glide;
use relay::{Relay, deliver};

/// Fewer lines than this in one event come from a touchpad or a high-resolution wheel,
/// which are already smooth: X11 reports those as lines too, a whole notch being 3.
const NOTCH_LINES: f32 = 1.0;
/// An offset this far from the one last written was moved by somebody else.
const MOVED_ELSEWHERE: f32 = 1.0;

/// The scroll offsets of one surface that wheel input moves.
#[derive(Clone)]
pub struct Scrolled {
    pub vertical: Rc<dyn ScrollbarHandle>,
    pub horizontal: Option<Rc<dyn ScrollbarHandle>>,
}

impl Scrolled {
    pub fn table<D: TableDelegate>(table: &Entity<TableState<D>>, cx: &App) -> Self {
        let table = table.read(cx);
        Self {
            vertical: Rc::new(table.vertical_scroll_handle.clone()),
            horizontal: Some(Rc::new(table.horizontal_scroll_handle.clone())),
        }
    }
}

/// The animation of one surface. Frames are requested only while something is moving.
#[derive(Clone)]
pub struct SmoothScroll {
    motion: Rc<RefCell<Motion>>,
    // @NOTE: a key bound to an action never reaches element listeners, so keys are
    // intercepted: keyboard navigation must not fight the animation.
    _stop_on_keys: Rc<Subscription>,
    /// Set while a relayed event is delivered, which the listener must not take again.
    relaying: Rc<Cell<bool>>,
}

#[derive(Default)]
struct Motion {
    vertical: Option<Track>,
    horizontal: Option<Track>,
    relay: Option<Relay>,
    /// Set while a next-frame callback is scheduled.
    last_frame: Option<Instant>,
}

/// One axis in motion.
struct Track {
    handle: Rc<dyn ScrollbarHandle>,
    axis: Axis,
    glide: Glide,
}

impl SmoothScroll {
    /// Whether a wheel notch is still being animated.
    #[cfg(test)]
    pub fn is_moving(&self) -> bool {
        self.motion.borrow().last_frame.is_some()
    }

    pub fn new(cx: &mut App) -> Self {
        let motion = Rc::new(RefCell::new(Motion::default()));
        let stopped_by_keys = Rc::downgrade(&motion);
        let subscription = cx.intercept_keystrokes(move |_, _, _| {
            if let Some(motion) = stopped_by_keys.upgrade() {
                motion.borrow_mut().stop();
            }
        });
        Self {
            motion,
            _stop_on_keys: Rc::new(subscription),
            relaying: Rc::default(),
        }
    }

    /// Wraps `content` so that wheel notches over it are animated. `view` is redrawn on
    /// every frame of the motion.
    pub fn wrap(&self, scrolled: Scrolled, view: EntityId, content: impl IntoElement) -> Div {
        let motion = self.motion.clone();
        let relaying = self.relaying.clone();
        // @NOTE: painted before the content, so these capture listeners run before the
        // content's own and can take the event away from them.
        let listener = canvas(
            |bounds: Bounds<Pixels>, window, _| {
                window.insert_hitbox(bounds, HitboxBehavior::Normal)
            },
            move |_, hitbox, window, _| {
                let line_height = window.line_height();
                let on_wheel = motion.clone();
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if !phase.capture() || !hitbox.should_handle_scroll(window) {
                        return;
                    }
                    let taken = on_wheel
                        .borrow_mut()
                        .wheel(event, line_height, &scrolled, cx);
                    if !taken {
                        return;
                    }
                    cx.stop_propagation();
                    schedule(&on_wheel, &relaying, view, window, cx);
                });
                // @NOTE: a click selects a cell or grabs a scrollbar.
                window.on_mouse_event(move |_: &MouseDownEvent, phase, _, _| {
                    if phase == DispatchPhase::Capture {
                        motion.borrow_mut().stop();
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        div().relative().size_full().child(listener).child(content)
    }

    /// The same over a list that does not give out its scroll handle. The wrapper takes the
    /// size of `content`.
    pub fn relay(&self, view: EntityId, content: impl IntoElement) -> Div {
        let motion = self.motion.clone();
        let relaying = self.relaying.clone();
        let listener = canvas(
            |bounds: Bounds<Pixels>, window, _| {
                window.insert_hitbox(bounds, HitboxBehavior::Normal)
            },
            move |bounds, hitbox, window, _| {
                let line_height = window.line_height();
                let on_wheel = motion.clone();
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    let ours = phase.capture() && !relaying.get();
                    if !ours || !hitbox.should_handle_scroll(window) {
                        return;
                    }
                    let taken =
                        on_wheel
                            .borrow_mut()
                            .notch_to_relay(event, line_height, bounds, cx);
                    if taken {
                        cx.stop_propagation();
                        schedule(&on_wheel, &relaying, view, window, cx);
                    }
                });
                window.on_mouse_event(move |_: &MouseDownEvent, phase, _, _| {
                    if phase == DispatchPhase::Capture {
                        motion.borrow_mut().stop();
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        div().relative().child(listener).child(content)
    }
}

impl Motion {
    /// Takes a wheel event over to animate it. Anything else stops the motion and is left
    /// to the built-in handlers.
    fn wheel(
        &mut self,
        event: &ScrollEvent,
        line_height: Pixels,
        scrolled: &Scrolled,
        cx: &App,
    ) -> bool {
        if !is_notch(event) || cx.reduce_motion() {
            self.stop();
            return false;
        }
        let delta = event.delta.pixel_delta(line_height);
        let vertical = push(
            &mut self.vertical,
            Some(&scrolled.vertical),
            Axis::Vertical,
            delta,
        );
        let horizontal = push(
            &mut self.horizontal,
            scrolled.horizontal.as_ref(),
            Axis::Horizontal,
            delta,
        );
        vertical || horizontal
    }

    /// Takes a wheel notch over to hand it back in pixels.
    fn notch_to_relay(
        &mut self,
        event: &ScrollEvent,
        line_height: Pixels,
        bounds: Bounds<Pixels>,
        cx: &App,
    ) -> bool {
        if !is_notch(event) || cx.reduce_motion() {
            self.stop();
            return false;
        }
        let delta = f32::from(event.delta.pixel_delta(line_height).y);
        if delta == 0.0 {
            return false;
        }
        Relay::push(&mut self.relay, event, delta, bounds);
        true
    }

    fn stop(&mut self) {
        self.vertical = None;
        self.horizontal = None;
        self.relay = None;
    }

    /// Moves every axis to where it should be at `now`. Returns whether any has further to
    /// go, and the event to relay.
    fn advance(&mut self, now: Instant, window: &Window) -> (bool, Option<PlatformInput>) {
        let Some(last_frame) = self.last_frame else {
            return (false, None);
        };
        let elapsed = now.saturating_duration_since(last_frame);
        for slot in [&mut self.vertical, &mut self.horizontal] {
            let Some(track) = slot else {
                continue;
            };
            if track.was_moved_elsewhere() {
                *slot = None;
                continue;
            }
            track.glide.limit(limits(track.handle.as_ref(), track.axis));
            track.glide.advance(elapsed);
            track.write();
            if track.glide.is_settled() {
                *slot = None;
            }
        }
        let mut relayed = None;
        if let Some(relay) = &mut self.relay {
            let (event, more) = relay.step(elapsed, window);
            relayed = event;
            if !more {
                self.relay = None;
            }
        }
        let moving = self.vertical.is_some() || self.horizontal.is_some() || self.relay.is_some();
        self.last_frame = moving.then_some(now);
        (moving, relayed)
    }
}

/// Adds a wheel delta to the track of one axis, starting one from the current offset when
/// there is none. Returns whether the axis has somewhere to move.
fn push(
    slot: &mut Option<Track>,
    handle: Option<&Rc<dyn ScrollbarHandle>>,
    axis: Axis,
    delta: Point<Pixels>,
) -> bool {
    let amount = f32::from(along(delta, axis));
    let Some(handle) = handle else {
        return false;
    };
    if amount == 0.0 {
        return false;
    }
    // @NOTE: a reload replaces the handle, and another input may have moved the offset:
    // both show as an offset that is not where the track left it.
    let kept = slot
        .take()
        .map(|track| Track {
            handle: handle.clone(),
            ..track
        })
        .filter(|track| !track.was_moved_elsewhere());
    let mut track = kept.unwrap_or_else(|| Track {
        handle: handle.clone(),
        axis,
        glide: Glide::at(f32::from(along(handle.offset(), axis))),
    });
    let moving = track.glide.push(amount, limits(handle.as_ref(), axis));
    if moving {
        *slot = Some(track);
    }
    moving
}

impl Track {
    fn was_moved_elsewhere(&self) -> bool {
        let offset = f32::from(along(self.handle.offset(), self.axis));
        (offset - self.glide.position()).abs() > MOVED_ELSEWHERE
    }

    fn write(&self) {
        let mut offset = self.handle.offset();
        match self.axis {
            Axis::Vertical => offset.y = px(self.glide.position()),
            Axis::Horizontal => offset.x = px(self.glide.position()),
        }
        self.handle.set_offset(offset);
    }
}

/// Whether the event is a whole notch of a wheel, which jumps unless it is eased.
fn is_notch(event: &ScrollEvent) -> bool {
    match event.delta {
        ScrollDelta::Lines(lines) => lines.x.abs() >= NOTCH_LINES || lines.y.abs() >= NOTCH_LINES,
        ScrollDelta::Pixels(_) => false,
    }
}

fn along(point: Point<Pixels>, axis: Axis) -> Pixels {
    match axis {
        Axis::Vertical => point.y,
        Axis::Horizontal => point.x,
    }
}

/// Offsets run from zero down to minus the hidden length.
fn limits(handle: &dyn ScrollbarHandle, axis: Axis) -> std::ops::RangeInclusive<f32> {
    let content = handle.content_size();
    let viewport = handle.viewport_bounds().size;
    let hidden = match axis {
        Axis::Vertical => content.height - viewport.height,
        Axis::Horizontal => content.width - viewport.width,
    };
    -f32::from(hidden).max(0.0)..=0.0
}

/// Starts the frame loop, unless it is already running.
fn schedule(
    motion: &Rc<RefCell<Motion>>,
    relaying: &Rc<Cell<bool>>,
    view: EntityId,
    window: &mut Window,
    cx: &App,
) {
    if motion.borrow().last_frame.is_some() {
        return;
    }
    motion.borrow_mut().last_frame = Some(cx.background_executor().now());
    next_frame(motion.clone(), relaying.clone(), view, window);
}

fn next_frame(
    motion: Rc<RefCell<Motion>>,
    relaying: Rc<Cell<bool>>,
    view: EntityId,
    window: &mut Window,
) {
    window.on_next_frame(move |window, cx| {
        let now = cx.background_executor().now();
        // @NOTE: the borrow ends here, before the event reaches the listener.
        let (moving, relayed) = motion.borrow_mut().advance(now, window);
        if let Some(event) = relayed {
            deliver(&relaying, event, window, cx);
        }
        cx.notify(view);
        if moving {
            next_frame(motion, relaying, view, window);
        }
    });
}
