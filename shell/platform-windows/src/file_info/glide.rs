//! How a section opens and closes: its height and its chevron, and the window along with them.
//!
//! A window of the Mac's takes a fifth of a second for each 150 points it grows or shrinks, eased
//! at both ends (`animationResizeTime`, which Apple documents); a section's height is that of the
//! window, so the two never part.

use std::time::Instant;

use mako_ui::motion::bezier;

use super::layout::Section;

const SECONDS_FOR_150: f32 = 0.20;
/// A short section would blink, and a long one keep the person waiting.
const LEAST: f32 = 0.16;
const MOST: f32 = 0.34;

/// A number on its way to another. At rest it asks for nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Glide {
    from: f32,
    to: f32,
    started: Option<Instant>,
    seconds: f32,
}

impl Glide {
    pub(super) fn at(&self, now: Instant) -> f32 {
        let Some(started) = self.started else { return self.to };
        let part = now.saturating_duration_since(started).as_secs_f32() / self.seconds;
        self.from + (self.to - self.from) * bezier(0.42, 0.0, 0.58, 1.0, part)
    }

    pub(super) fn jump(&mut self, to: f32) {
        *self = Self { from: to, to, ..Self::default() };
    }

    /// Goes on from where it is in the time a window takes for that many pixels.
    pub(super) fn move_to(&mut self, to: f32, scale: f32, now: Instant) {
        self.go(to, now, seconds((to - self.at(now)) / scale));
    }

    /// Goes on from where it is, in `seconds`.
    fn go(&mut self, to: f32, now: Instant, seconds: f32) {
        if to != self.to {
            *self = Self { from: self.at(now), to, started: Some(now), seconds };
        }
    }

    /// Whether it still moves; it rests once it is there.
    pub(super) fn step(&mut self, now: Instant) -> bool {
        if self.started.is_some_and(|started| now.saturating_duration_since(started).as_secs_f32() >= self.seconds) {
            self.started = None;
        }
        self.started.is_some()
    }
}

/// How long `points` of a window take.
fn seconds(points: f32) -> f32 {
    (points.abs() / 150.0 * SECONDS_FOR_150).clamp(LEAST, MOST)
}

/// Each section's height under its title, in pixels, and how far its chevron has turned: 0 to the
/// side, 1 down.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Folds {
    height: [Glide; Section::ALL.len()],
    turn: [Glide; Section::ALL.len()],
    pub(super) reduced: bool,
}

impl Folds {
    /// Sends each section to the height it now has. `at_once` when it is not a section that
    /// opened or something that was found, but the window that changed.
    pub(super) fn aim(&mut self, targets: &[(Section, bool, f32)], scale: f32, now: Instant, at_once: bool) {
        for section in Section::ALL {
            let target = targets.iter().find(|(one, ..)| *one == section);
            let (open, height) = target.map_or((false, 0.0), |&(_, open, height)| (open, if open { height } else { 0.0 }));
            let n = section as usize;
            if at_once || self.reduced || target.is_none() {
                self.height[n].jump(height);
                self.turn[n].jump(f32::from(u8::from(open)));
                continue;
            }
            let time = seconds((height - self.height[n].at(now)) / scale);
            self.height[n].go(height, now, time);
            self.turn[n].go(f32::from(u8::from(open)), now, time);
        }
    }

    pub(super) fn step(&mut self, now: Instant) -> bool {
        self.height.iter_mut().chain(&mut self.turn).fold(false, |moves, glide| glide.step(now) | moves)
    }

    pub(super) fn height(&self, section: Section, now: Instant) -> f32 {
        self.height[section as usize].at(now)
    }

    pub(super) fn turn(&self, section: Section, now: Instant) -> f32 {
        self.turn[section as usize].at(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_section_opens_without_a_jump_and_then_rests() {
        let start = Instant::now();
        let mut folds = Folds::default();
        folds.aim(&[(Section::General, false, 150.0)], 1.0, start, true);
        assert!(!folds.step(start));
        folds.aim(&[(Section::General, true, 150.0)], 1.0, start, false);
        let (mut last, mut largest) = (0.0f32, 0.0f32);
        for ms in (0..=200).step_by(5) {
            let now = start + Duration::from_millis(ms);
            let height = folds.height(Section::General, now);
            assert!(height >= last, "it only opens: {height} after {last}");
            largest = largest.max(height - last);
            last = height;
        }
        assert_eq!(last, 150.0);
        assert!(largest < 8.0, "no frame of 5 ms goes further than this: {largest}");
        assert_eq!(folds.turn(Section::General, start + Duration::from_millis(100)), folds.height(Section::General, start + Duration::from_millis(100)) / 150.0);
        assert!(!folds.step(start + Duration::from_millis(200)), "at rest it asks for no more frames");
    }

    #[test]
    fn a_section_turned_back_goes_from_where_it_is() {
        let start = Instant::now();
        let mut folds = Folds::default();
        folds.aim(&[(Section::Preview, true, 100.0)], 1.0, start, false);
        let half = start + Duration::from_millis(80);
        let there = folds.height(Section::Preview, half);
        folds.aim(&[(Section::Preview, false, 100.0)], 1.0, half, false);
        assert_eq!(folds.height(Section::Preview, half), there);
        assert_eq!(folds.height(Section::Preview, half + Duration::from_secs(1)), 0.0);
    }

    #[test]
    fn with_reduced_motion_nothing_moves() {
        let now = Instant::now();
        let mut folds = Folds { reduced: true, ..Folds::default() };
        folds.aim(&[(Section::General, true, 90.0)], 2.0, now, false);
        assert_eq!((folds.height(Section::General, now), folds.step(now)), (90.0, false));
    }

    #[test]
    fn a_long_section_takes_longer_within_reason() {
        assert_eq!(seconds(150.0), 0.20);
        assert_eq!((seconds(10.0), seconds(-2000.0)), (LEAST, MOST));
    }
}
