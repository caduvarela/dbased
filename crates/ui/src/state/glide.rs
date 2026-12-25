use std::{ops::RangeInclusive, time::Duration};

/// How long the distance left takes to shrink by a factor of e. Larger is smoother and
/// slower; a wheel notch is visually done after about four of these.
const TIME_CONSTANT: Duration = Duration::from_millis(40);
/// Closer than this to the target, in pixels, the motion ends on it.
const SNAP_DISTANCE: f32 = 0.5;

/// One axis of an animated scroll: a position that eases out towards a target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glide {
    position: f32,
    target: f32,
}

impl Glide {
    pub fn at(position: f32) -> Self {
        Self {
            position,
            target: position,
        }
    }

    pub fn position(&self) -> f32 {
        self.position
    }

    pub fn is_settled(&self) -> bool {
        self.position == self.target
    }

    /// Adds `delta` to where the motion ends. Returns whether there is anything left to
    /// move, which is false for a delta that pushes against an end already reached.
    pub fn push(&mut self, delta: f32, limits: RangeInclusive<f32>) -> bool {
        self.target += delta;
        self.limit(limits);
        !self.is_settled()
    }

    /// Keeps the target inside `limits`, which change as the content does.
    pub fn limit(&mut self, limits: RangeInclusive<f32>) {
        self.target = self.target.clamp(*limits.start(), *limits.end());
    }

    /// Moves for `elapsed`. Exponential, so the path is the same at any frame rate.
    pub fn advance(&mut self, elapsed: Duration) {
        let kept = (-elapsed.as_secs_f32() / TIME_CONSTANT.as_secs_f32()).exp();
        let remaining = (self.target - self.position) * kept;
        if remaining.abs() < SNAP_DISTANCE {
            self.position = self.target;
            return;
        }
        self.position = self.target - remaining;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(16);
    const LIMITS: RangeInclusive<f32> = -1000.0..=0.0;

    fn run(glide: &mut Glide) -> u32 {
        let mut frames = 0;
        while !glide.is_settled() && frames < 1000 {
            glide.advance(FRAME);
            frames += 1;
        }
        frames
    }

    #[test]
    fn it_converges_and_stops_exactly_on_the_target() {
        let mut glide = Glide::at(0.0);
        assert!(glide.push(-60.0, LIMITS));

        let frames = run(&mut glide);

        assert_eq!(glide.position(), -60.0);
        assert!((8..=16).contains(&frames), "{frames} frames");
    }

    #[test]
    fn it_eases_out_without_overshooting() {
        let mut glide = Glide::at(0.0);
        glide.push(-100.0, LIMITS);
        let mut previous = 0.0;
        let mut previous_step = f32::MAX;

        while !glide.is_settled() {
            glide.advance(FRAME);
            let step = previous - glide.position();
            assert!(glide.position() >= -100.0);
            // @NOTE: the last step also covers the sub-pixel rest it snaps over.
            assert!(step > 0.0 && step <= previous_step.max(1.0));
            previous = glide.position();
            previous_step = step;
        }
    }

    #[test]
    fn deltas_during_the_motion_add_up() {
        let mut glide = Glide::at(0.0);
        glide.push(-60.0, LIMITS);
        glide.advance(FRAME);

        glide.push(-60.0, LIMITS);
        run(&mut glide);

        assert_eq!(glide.position(), -120.0);
    }

    #[test]
    fn the_target_stays_inside_the_limits() {
        let mut glide = Glide::at(-990.0);
        assert!(glide.push(-60.0, LIMITS));
        run(&mut glide);
        assert_eq!(glide.position(), -1000.0);

        assert!(!glide.push(-60.0, LIMITS));
        assert_eq!(glide.position(), -1000.0);
    }

    #[test]
    fn content_that_shrinks_pulls_the_target_in() {
        let mut glide = Glide::at(0.0);
        glide.push(-500.0, LIMITS);

        glide.limit(-100.0..=0.0);
        run(&mut glide);

        assert_eq!(glide.position(), -100.0);
    }

    #[test]
    fn the_path_does_not_depend_on_the_frame_rate() {
        let mut slow = Glide::at(0.0);
        let mut fast = Glide::at(0.0);
        slow.push(-200.0, LIMITS);
        fast.push(-200.0, LIMITS);

        slow.advance(Duration::from_millis(48));
        for _ in 0..6 {
            fast.advance(Duration::from_millis(8));
        }

        assert!((slow.position() - fast.position()).abs() < 0.01);
    }
}
