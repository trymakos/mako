//! How things go from one place to another: the window's height, one tab's page to the next's, a
//! picture that was still being read.

use std::time::Instant;

/// How quick it is: a spring's `sqrt(stiffness / mass)`. It is there in some 0.3 s.
const PULL: f32 = 21.0;
/// So near, and so slow, that what is left of the way shows on no display.
const REST: f32 = 0.4;

/// A number on its way to another, on a spring that never goes past it. Where it is depends on the
/// time alone, not on how many frames were shown, and a new place to go to changes nothing of how
/// fast it is. At rest it asks for nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Glide {
    to: f32,
    /// How far from there it set out.
    off: f32,
    /// What its speed then adds to that.
    drift: f32,
    started: Option<Instant>,
}

impl Glide {
    pub(super) fn at_rest(to: f32) -> Self {
        Self { to, ..Self::default() }
    }

    fn since(&self, now: Instant) -> Option<f32> {
        self.started.map(|started| now.saturating_duration_since(started).as_secs_f32())
    }

    pub(super) fn at(&self, now: Instant) -> f32 {
        self.since(now).map_or(self.to, |t| self.to + (self.off + self.drift * t) * (-PULL * t).exp())
    }

    fn speed(&self, now: Instant) -> f32 {
        self.since(now).map_or(0.0, |t| (self.drift - PULL * (self.off + self.drift * t)) * (-PULL * t).exp())
    }

    pub(super) fn jump(&mut self, to: f32) {
        *self = Self::at_rest(to);
    }

    pub(super) fn aim(&mut self, to: f32, now: Instant) {
        if to != self.to {
            let (off, speed) = (self.at(now) - to, self.speed(now));
            *self = Self { to, off, drift: speed + PULL * off, started: Some(now) };
        }
    }

    pub(super) fn goes_to(&self) -> f32 {
        self.to
    }

    pub(super) fn moves(&self) -> bool {
        self.started.is_some()
    }

    /// Whether it still moves; it rests once it is there.
    pub(super) fn step(&mut self, now: Instant) -> bool {
        if (self.at(now) - self.to).abs() < REST && self.speed(now).abs() < REST * PULL {
            self.started = None;
        }
        self.moves()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const FRAME: Duration = Duration::from_micros(8333);

    #[test]
    fn it_gets_there_and_never_past_it() {
        let mut now = Instant::now();
        let mut glide = Glide::at_rest(100.0);
        assert!(!glide.step(now));
        glide.aim(500.0, now);
        let (mut last, mut frames) = (100.0, 0);
        while glide.step(now) {
            let at = glide.at(now);
            assert!(at >= last && at <= 500.0, "{last} to {at}");
            last = at;
            now += FRAME;
            frames += 1;
        }
        assert_eq!(glide.at(now), 500.0);
        assert!((30..70).contains(&frames), "{frames} frames");
    }

    #[test]
    fn a_new_place_to_go_to_changes_neither_where_it_is_nor_how_fast() {
        let now = Instant::now();
        let mut glide = Glide::at_rest(0.0);
        glide.aim(400.0, now);
        let halfway = now + FRAME * 8;
        let (at, speed) = (glide.at(halfway), glide.speed(halfway));
        assert!(at > 20.0 && speed > 100.0);
        glide.aim(50.0, halfway);
        assert!((glide.at(halfway) - at).abs() < 0.01 && (glide.speed(halfway) - speed).abs() < 0.5);
        let much_later = halfway + Duration::from_secs(1);
        assert!(!glide.step(much_later) && glide.at(much_later) == 50.0);
    }

    #[test]
    fn a_slow_display_sees_it_at_the_same_places() {
        let now = Instant::now();
        let (mut fine, mut coarse) = (Glide::at_rest(0.0), Glide::at_rest(0.0));
        fine.aim(300.0, now);
        coarse.aim(300.0, now);
        for frame in 1..=12 {
            fine.step(now + FRAME * frame);
        }
        assert_eq!(fine.at(now + FRAME * 12), coarse.at(now + FRAME * 12));
    }
}
