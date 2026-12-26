//! A page that goes over another, or away from it, as the Mac's store has them.

use std::time::{Duration, Instant};

use mako_ui::motion::{DampedSpring, SpringSpec};

/// Measured on the Mac: a page comes in quickly without going past its place, and leaves slower.
const COMES: SpringSpec = SpringSpec { stiffness: 529.0, zeta: 1.5, pos_eps: 0.001, vel_eps: 0.02 };
const LEAVES: SpringSpec = SpringSpec { stiffness: 256.0, zeta: 1.1, pos_eps: 0.001, vel_eps: 0.02 };
/// How far the page under it gives way, of the width.
const GIVES_WAY: f32 = 0.25;
/// What comes for the new page waits until it is this near its place, of the width: from there on
/// it hardly moves.
const NEAR: f32 = 0.015;
/// And no longer than this, when no frame is drawn.
const WAITS: Duration = Duration::from_millis(900);

pub(super) struct Passing {
    /// The window as it was, and as it is now.
    frozen: Vec<u32>,
    /// Empty until it is drawn.
    pub live: Vec<u32>,
    began: Instant,
    opening: bool,
    /// The whole window goes, sidebar and all: a story. The page under it stays where it is.
    pub whole: bool,
    /// How much of the page under it the other one covers.
    covers: DampedSpring,
}

impl Passing {
    pub(super) fn new(frozen: Vec<u32>, opening: bool, whole: bool) -> Self {
        let mut covers = DampedSpring::new(if opening { 0.0 } else { 1.0 }, if opening { COMES } else { LEAVES });
        covers.set_target(if opening { 1.0 } else { 0.0 });
        Self { frozen, live: Vec::new(), began: Instant::now(), opening, whole, covers }
    }

    /// Whether what comes for the page has to wait. The Mac's too fills a page when it has arrived:
    /// to draw all of it again for each picture would take the frames it moves with.
    pub(super) fn holds(&self) -> bool {
        let aim = if self.opening { 1.0 } else { 0.0 };
        (self.covers.value - aim).abs() > NEAR && self.began.elapsed() < WAITS
    }

    /// A frame further. Returns whether it is there.
    pub(super) fn step(&mut self, dt: f32) -> bool {
        self.covers.step(dt);
        self.covers.is_settled()
    }

    /// Both pages in `out`, from the column `left` on; what is left of it is the window's as it is now.
    pub(super) fn compose(&self, out: &mut [u32], width: usize, height: usize, left: usize) {
        let (over, under) = if self.opening { (&self.live, &self.frozen) } else { (&self.frozen, &self.live) };
        let whole = width * height;
        if left >= width || [out.len(), over.len(), under.len(), self.live.len()].iter().any(|&len| len < whole) {
            return;
        }
        let room = width - left;
        let covers = self.covers.value.clamp(0.0, 1.0);
        let edge = (((1.0 - covers) * room as f32).round() as usize).min(room);
        let away = if self.whole { 0.0 } else { covers * room as f32 * GIVES_WAY };
        let away = (away.round() as usize).min(room - edge);
        for row in 0..height {
            let from = row * width;
            out[from..from + left].copy_from_slice(&self.live[from..from + left]);
            let first = from + left;
            out[first..first + edge].copy_from_slice(&under[first + away..first + away + edge]);
            out[first + edge..from + width].copy_from_slice(&over[first..first + room - edge]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(passing: &Passing, left: usize) -> Vec<u32> {
        let mut out = vec![9; 12];
        passing.compose(&mut out, 12, 1, left);
        out
    }

    #[test]
    fn a_page_comes_from_the_right_and_the_one_under_it_gives_way() {
        let mut passing = Passing::new((1..=12).collect(), true, false);
        passing.live = (101..=112).collect();
        assert_eq!(row(&passing, 4), [101, 102, 103, 104, 5, 6, 7, 8, 9, 10, 11, 12]);
        passing.covers.snap(0.5);
        assert_eq!(row(&passing, 4), [101, 102, 103, 104, 6, 7, 8, 9, 105, 106, 107, 108]);
        passing.covers.snap(1.0);
        assert_eq!(row(&passing, 4), (101..=112).collect::<Vec<_>>());
    }

    #[test]
    fn a_story_leaves_over_a_page_that_stays() {
        let mut passing = Passing::new((1..=12).collect(), false, true);
        passing.live = (101..=112).collect();
        assert_eq!(row(&passing, 0), (1..=12).collect::<Vec<_>>());
        passing.covers.snap(0.5);
        assert_eq!(row(&passing, 0), [101, 102, 103, 104, 105, 106, 1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn it_ends_within_a_second() {
        for opening in [true, false] {
            let mut passing = Passing::new(Vec::new(), opening, false);
            let mut held = 0;
            let frames = (0..200).find(|_| {
                held += i32::from(passing.holds());
                passing.step(1.0 / 60.0)
            });
            let frames = frames.expect("it ends");
            assert!((12..60).contains(&frames), "{frames}");
            assert!((10..=frames).contains(&held), "what comes waits for most of it: {held} of {frames}");
        }
    }
}
