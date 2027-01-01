//! How the page goes into its tile and a tile comes out as the page, as in Safari: the whole grid is
//! one thing that grows and moves, by a curve that Safari takes sixty steps a second through. Here it
//! is solved for any time, so a display of 120 Hz shows the same curve with twice the frames.

use std::time::Instant;

use mako_ui::geom::RectF;

/// Steps a second.
const STEPS: f32 = 60.0;
/// At each of them what moves keeps so much of its speed, and gains so much of what is left.
const KEEPS: f32 = 0.55;
const GAINS: f32 = 0.05;
/// What that comes to, in two parts that each go by themselves: how much of each is left a step later.
const LEFT: [f32; 2] = [0.861_803_4, 0.638_196_6];
/// Close enough to its end: much closer with the tiles at rest than with the page, which is no longer
/// told from where it goes.
const NEAR: (f32, f32) = (0.001, 0.01);

/// 0 is the page alone, 1 the overview at rest.
#[derive(Clone, Copy, Debug)]
pub(super) struct Motion {
    at: f32,
    /// By step.
    speed: f32,
    to: f32,
    since: Option<Instant>,
}

impl Default for Motion {
    fn default() -> Self {
        Self { at: 0.0, speed: 0.0, to: 0.0, since: None }
    }
}

/// Where what is `off` from its end and goes at `speed` is `steps` later, and how fast it goes.
fn later((off, speed): (f32, f32), steps: f32) -> (f32, f32) {
    let [a, b] = LEFT;
    // How fast each part goes for how far it is.
    let [fast_a, fast_b] = LEFT.map(|left| -GAINS / (left - KEEPS));
    let second = (speed - fast_a * off) / (fast_b - fast_a);
    let first = off - second;
    let (first, second) = (first * a.powf(steps), second * b.powf(steps));
    (first + second, fast_a * first + fast_b * second)
}

impl Motion {
    /// At rest at `at`.
    pub(super) fn still(at: f32) -> Self {
        Self { at, to: at, ..Self::default() }
    }

    /// Where it is now, and how fast it goes.
    fn now(&self, now: Instant) -> (f32, f32) {
        let Some(since) = self.since else {
            return (self.at, 0.0);
        };
        let (off, speed) = later((self.at - self.to, self.speed), now.duration_since(since).as_secs_f32() * STEPS);
        (self.to + off, speed)
    }

    pub(super) fn place(&self, now: Instant) -> f32 {
        self.now(now).0
    }

    pub(super) fn moving(&self) -> bool {
        self.since.is_some()
    }

    /// Goes to `to` from where it is and as fast as it goes: half way back is half way, too.
    pub(super) fn aim(&mut self, to: f32, now: Instant) {
        let (at, speed) = self.now(now);
        *self = Self { at, speed, to, since: Some(now) };
    }

    /// Ends it once it is there. Whether it did just now.
    pub(super) fn settle(&mut self, now: Instant) -> bool {
        if self.since.is_none() {
            return false;
        }
        let (at, speed) = self.now(now);
        let near = if self.to > 0.5 { NEAR.0 } else { NEAR.1 };
        let there = speed.abs() <= near && (at - self.to).abs() <= near;
        if there {
            *self = Self::still(self.to);
        }
        there
    }

    /// The fingers hold it at `at`: it is there, and keeps as speed how far they took it.
    pub(super) fn held(&mut self, at: f32, speed: f32) {
        *self = Self { at, speed, to: self.to, since: None };
    }

    /// For how long it goes on from `now`, in seconds, and where it is at each of `frames` a second
    /// until then, its end included.
    pub(super) fn frames(&self, now: Instant, frames: f32) -> (f32, Vec<f32>) {
        let near = if self.to > 0.5 { NEAR.0 } else { NEAR.1 };
        let (at, speed) = self.now(now);
        let mut all = vec![at];
        // Two seconds are more than it ever takes.
        for n in 1..(frames * 2.0) as usize {
            let (off, speed) = later((at - self.to, speed), n as f32 / frames * STEPS);
            if off.abs() <= near && speed.abs() <= near {
                break;
            }
            all.push(self.to + off);
        }
        all.push(self.to);
        ((all.len() - 1) as f32 / frames, all)
    }
}

/// How much larger all the tiles are than at rest, and then how far they are moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Fit {
    pub grown: f32,
    pub moved: (f32, f32),
}

impl Fit {
    const REST: Self = Self { grown: 1.0, moved: (0.0, 0.0) };

    /// Part of the way from this one to another, or as far past it.
    fn towards(&self, to: &Self, at: f32) -> Self {
        let mid = |a: f32, b: f32| a + (b - a) * at;
        Self { grown: mid(self.grown, to.grown), moved: (mid(self.moved.0, to.moved.0), mid(self.moved.1, to.moved.1)) }
    }
}

/// Where the grid is while the tile of a page is on its way to fill the page's place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Path {
    /// With the page alone.
    page: Fit,
    /// With everything at rest: as it is, but for a way that began in the middle of another.
    pub rest: Fit,
}

impl Path {
    /// From the picture in a tile, `tile` where it is on screen at rest, to `page`.
    pub(super) fn new(tile: RectF, page: RectF) -> Self {
        let grown = page.width.max(1.0) / tile.width.max(1.0);
        Self { page: Fit { grown, moved: (page.x - tile.x * grown, page.y - tile.y * grown) }, rest: Fit::REST }
    }

    pub(super) fn fit(&self, at: f32) -> Fit {
        self.page.towards(&self.rest, at)
    }

    /// To the same page from where everything is now, `at` along another way: another tile was chosen
    /// before the first was there, and nothing jumps.
    pub(super) fn on_from(self, now: Fit, at: f32) -> Self {
        // So near the page there is no telling one way from the other.
        if at < 0.05 { self } else { Self { rest: self.page.towards(&now, 1.0 / at), ..self } }
    }

    /// What at rest is where `(x, y)` is at `at`.
    pub(super) fn back(&self, (x, y): (f32, f32), at: f32) -> (f32, f32) {
        let fit = self.fit(at);
        let k = fit.grown.max(0.001);
        ((x - fit.moved.0) / k, (y - fit.moved.1) / k)
    }
}

/// How much is seen of the page itself over the small picture that its tile has of it: all of it up
/// to here, and nothing from there on.
pub(super) const SHARP: (f32, f32) = (0.6, 0.8);

/// Two fingers that open or close the overview: what they did, and where that puts it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pinch {
    /// Which end it began at.
    pub from: f32,
    fingers: f32,
    /// Where it is, and how far the last step took it.
    at: f32,
    speed: f32,
    heard: Instant,
}

/// How long the fingers say nothing once they are up: Windows does not tell when that is.
const QUIET: f32 = 0.12;

/// Past an end they pull at something that gives less and less.
fn stretched(x: f32) -> f32 {
    let soft = |x: f32| 2.0 * (x - 0.5).exp().atan() - std::f32::consts::FRAC_PI_2 + 0.5;
    if x > 1.0 { 1.0 + 0.15 * (soft(x) - 1.0) } else { soft(x) }
}

impl Pinch {
    /// From the end `from`, with everything at `at` already when it was on its way.
    pub(super) fn begin(from: f32, at: f32, now: Instant) -> Self {
        Self { from, fingers: at, at, speed: 0.0, heard: now }
    }

    /// The fingers made what is under them larger by `by` (smaller, below zero).
    pub(super) fn turn(&mut self, by: f32, now: Instant) {
        self.fingers = (self.fingers - by).clamp(-1.5, 2.5);
        self.heard = now;
    }

    /// Goes half of what is left to where the fingers are, at each sixtieth of a second. Where it is.
    pub(super) fn step(&mut self, dt: f32) -> f32 {
        let to = stretched(self.fingers).max(0.0);
        let steps = (dt * STEPS).max(0.0);
        let went = (to - self.at) * (1.0 - 0.5f32.powf(steps));
        self.at += went;
        if steps > 0.0 {
            self.speed = went / steps;
        }
        self.at
    }

    pub(super) fn over(&self, now: Instant) -> bool {
        now.duration_since(self.heard).as_secs_f32() >= QUIET
    }

    /// Which end it goes to when it is let go: the way it was going, or else the nearer.
    pub(super) fn end(&self) -> f32 {
        let on = if self.speed.abs() >= 0.001 { self.speed > 0.0 } else { self.at >= 0.5 };
        f32::from(u8::from(on))
    }

    pub(super) fn speed(&self) -> f32 {
        self.speed
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// Safari's own, one step after the other.
    fn steps(mut at: f32, mut speed: f32, to: f32, n: usize) -> (f32, f32) {
        for _ in 0..n {
            speed = KEEPS * speed + GAINS * (to - at);
            at += speed;
        }
        (at, speed)
    }

    fn after(since: Instant, n: f32) -> Instant {
        since + Duration::from_secs_f32(n / STEPS)
    }

    #[test]
    fn it_is_safaris_curve_at_each_of_its_steps() {
        let start = Instant::now();
        for to in [1.0, 0.0] {
            let mut m = Motion::still(1.0 - to);
            m.aim(to, start);
            for n in [0, 1, 2, 5, 10, 20, 40] {
                let (at, _) = steps(1.0 - to, 0.0, to, n);
                assert!((m.place(after(start, n as f32)) - at).abs() < 2e-4, "to {to}, step {n}");
            }
        }
    }

    #[test]
    fn it_is_where_safari_was_seen_to_be() {
        // Frames of Safari closing its overview, by how much larger the tile was: the milliseconds
        // since the key, and how far it had gone.
        let start = Instant::now();
        let mut m = Motion::still(1.0);
        m.aim(0.0, start);
        for (ms, gone) in [(54.0, 0.212), (103.0, 0.386), (139.0, 0.536), (182.0, 0.706)] {
            // The key took the first ten. When each picture was taken is known to within a frame, in
            // which it goes as far as 0.07.
            let at = 1.0 - m.place(start + Duration::from_secs_f32((ms - 10.0) / 1000.0));
            assert!((at - gone).abs() < 0.05, "{ms} ms: {at} and not {gone}");
        }
    }

    #[test]
    fn turned_half_way_it_goes_on_from_there_with_its_speed() {
        let start = Instant::now();
        let mut m = Motion::still(0.0);
        m.aim(1.0, start);
        let turn = after(start, 6.0);
        let (at, speed) = steps(0.0, 0.0, 1.0, 6);
        m.aim(0.0, turn);
        assert!((m.place(turn) - at).abs() < 2e-4, "no jump");
        for n in [1, 3, 9] {
            let (at, _) = steps(at, speed, 0.0, n);
            assert!((m.place(after(turn, n as f32)) - at).abs() < 3e-4, "step {n}");
        }
        assert!(m.place(after(turn, 1.0)) > steps(at, 0.0, 0.0, 1).0, "it does not stop to turn");
    }

    #[test]
    fn it_ends_and_asks_for_nothing_more() {
        let start = Instant::now();
        for (to, least, most) in [(1.0, 0.7, 0.9), (0.0, 0.45, 0.65)] {
            let mut m = Motion::still(1.0 - to);
            m.aim(to, start);
            let (long, frames) = m.frames(start, 120.0);
            assert!((least..most).contains(&long), "to {to}: {long}");
            assert_eq!((frames[0], frames.last().copied()), (1.0 - to, Some(to)));
            assert!(frames.windows(2).all(|f| (f[1] - f[0]) * (to - 0.5) >= 0.0), "it only goes one way");
            assert!(!m.settle(start + Duration::from_millis(200)));
            assert!(m.settle(start + Duration::from_secs_f32(long + 0.02)) && !m.moving());
            assert_eq!(m.place(start + Duration::from_secs(9)), to);
            assert!(!m.settle(start + Duration::from_secs(9)), "told once");
        }
    }

    #[test]
    fn the_tile_goes_from_its_place_to_the_pages_and_points_come_back() {
        let (tile, page) = (RectF::new(350.0, 400.0, 300.0, 180.0), RectF::new(0.0, 88.0, 1324.0, 794.4));
        let path = Path::new(tile, page);
        let place = |path: &Path, rect: RectF, at: f32| {
            let Fit { grown: k, moved: (x, y) } = path.fit(at);
            RectF::new(rect.x * k + x, rect.y * k + y, rect.width * k, rect.height * k)
        };
        assert_eq!(place(&path, tile, 1.0), tile);
        let alone = place(&path, tile, 0.0);
        for (a, b) in [(alone.x, page.x), (alone.y, page.y), (alone.width, page.width), (alone.height, page.height)] {
            assert!((a - b).abs() < 0.05, "{alone:?}");
        }
        for at in [0.0, 0.3, 1.0] {
            let there = place(&path, RectF::new(500.0, 500.0, 1.0, 1.0), at);
            let (x, y) = path.back((there.x, there.y), at);
            assert!((x - 500.0).abs() < 0.05 && (y - 500.0).abs() < 0.05);
        }
        // Another tile, chosen before the first was at rest: everything goes on from where it is, and
        // it is that other that has the page's place in the end.
        let other = RectF::new(700.0, 400.0, 300.0, 180.0);
        let turned = Path::new(other, page).on_from(path.fit(0.8), 0.8);
        let (was, is) = (place(&path, other, 0.8), place(&turned, other, 0.8));
        assert!((was.x - is.x).abs() < 0.1 && (was.y - is.y).abs() < 0.1 && (was.width - is.width).abs() < 0.1, "{was:?} {is:?}");
        let end = place(&turned, other, 0.0);
        assert!((end.x - page.x).abs() < 0.1 && (end.y - page.y).abs() < 0.1 && (end.width - page.width).abs() < 0.1, "{end:?}");
    }

    #[test]
    fn the_fingers_take_it_along_and_let_go_it_goes_where_it_was_going() {
        let start = Instant::now();
        let mut pinch = Pinch::begin(0.0, 0.0, start);
        let mut before = 0.0;
        for n in 1..=12 {
            pinch.turn(-0.05, after(start, n as f32));
            let at = pinch.step(1.0 / STEPS);
            assert!(at >= before, "{n}");
            before = at;
        }
        assert!((0.4..0.7).contains(&before), "half a pinch is half way: {before}");
        assert_eq!(pinch.end(), 1.0);
        assert!(!pinch.over(after(start, 13.0)) && pinch.over(after(start, 24.0)));
        pinch.turn(0.2, after(start, 25.0));
        pinch.step(1.0 / STEPS);
        assert_eq!(pinch.end(), 0.0, "back the other way");
        // Pulled far past its end it gives a little, and no more.
        pinch.turn(-9.0, after(start, 26.0));
        for _ in 0..60 {
            pinch.step(1.0 / STEPS);
        }
        let far = pinch.step(1.0 / STEPS);
        assert!((1.0..1.2).contains(&far), "{far}");
        // Fingers that stood still go on from where everything is by then.
        let mut again = Pinch::begin(1.0, 0.7, after(start, 30.0));
        again.turn(0.05, after(start, 30.0));
        let at = again.step(1.0 / STEPS);
        assert!((0.6..0.7).contains(&at) && again.end() == 0.0, "{at}");
        // Twice the frames, the same place.
        let (mut once, mut twice) = (Pinch::begin(0.0, 0.0, start), Pinch::begin(0.0, 0.0, start));
        once.turn(-0.5, start);
        twice.turn(-0.5, start);
        twice.step(0.5 / STEPS);
        assert!((once.step(1.0 / STEPS) - twice.step(0.5 / STEPS)).abs() < 1e-4);
    }
}
