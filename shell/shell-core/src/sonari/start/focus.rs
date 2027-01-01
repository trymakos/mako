//! A focus timer: so long at work, so long at rest, and again. Pure: the time is told, never asked.

use serde::{Deserialize, Serialize};

/// The longest either is, in minutes.
pub const LONGEST: u16 = 180;
const MINUTE: u64 = 60_000;

/// Where a focus timer is. Running, it knows the moment this part ends (milliseconds since 1970);
/// stopped, what is left of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Focus {
    /// Minutes of each.
    pub work: u16,
    pub rest: u16,
    pub resting: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ends: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<u64>,
    /// How many times of work were gone through on `day` (days since 1970).
    pub done: u16,
    pub day: i64,
}

impl Default for Focus {
    fn default() -> Self {
        Self { work: 25, rest: 5, resting: false, ends: None, left: None, done: 0, day: 0 }
    }
}

impl Focus {
    /// How long the part it is in is, in milliseconds.
    pub fn whole(&self) -> u64 {
        u64::from(if self.resting { self.rest } else { self.work }.clamp(1, LONGEST)) * MINUTE
    }

    pub fn is_running(&self) -> bool {
        self.ends.is_some()
    }

    /// What is left of the part it is in.
    pub fn left(&self, now: u64) -> u64 {
        self.ends.map_or(self.left.unwrap_or(self.whole()), |ends| ends.saturating_sub(now)).min(self.whole())
    }

    /// How many were gone through today.
    pub fn done_on(&self, today: i64) -> u16 {
        if self.day == today { self.done } else { 0 }
    }

    /// Goes on, or stops where it is.
    pub fn turn(&mut self, now: u64) {
        let left = self.left(now);
        match self.ends.take() {
            Some(_) => self.left = Some(left),
            None => (self.ends, self.left) = (Some(now + left), None),
        }
    }

    /// Back to the beginning of the work, stopped.
    pub fn reset(&mut self) {
        (self.resting, self.ends, self.left) = (false, None, None);
    }

    /// Goes to the next part at once: to the rest, or back to work.
    pub fn skip(&mut self, now: u64, today: i64) {
        self.pass(today);
        if self.ends.is_some() {
            self.ends = Some(now + self.whole());
        }
        self.left = None;
    }

    fn pass(&mut self, today: i64) {
        if !self.resting {
            (self.done, self.day) = (self.done_on(today).saturating_add(1), today);
        }
        self.resting = !self.resting;
    }

    /// Whether the part it was in is over by `now`: the next has begun, or with Sonari closed for
    /// longer than that it waits to be begun.
    pub fn go_on(&mut self, now: u64, today: i64) -> bool {
        let Some(ends) = self.ends.filter(|&ends| ends <= now) else {
            return false;
        };
        self.pass(today);
        let next = ends + self.whole();
        (self.ends, self.left) = if next > now { (Some(next), None) } else { (None, None) };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_and_rest_follow_each_other() {
        let mut f = Focus::default();
        assert_eq!((f.left(0), f.is_running()), (25 * MINUTE, false));
        f.turn(1000);
        assert_eq!(f.left(1000 + MINUTE), 24 * MINUTE);
        // Stopped and gone on with, nothing is lost.
        f.turn(1000 + MINUTE);
        f.turn(9 * MINUTE);
        assert_eq!(f.ends, Some(33 * MINUTE));
        assert!(!f.go_on(32 * MINUTE, 7));
        assert!(f.go_on(33 * MINUTE + 20, 7));
        assert_eq!((f.resting, f.ends, f.done_on(7), f.done_on(8)), (true, Some(38 * MINUTE), 1, 0));
        assert!(f.go_on(38 * MINUTE, 7) && !f.resting);
        assert_eq!(f.done_on(7), 1, "a rest is no work done");
    }

    #[test]
    fn it_does_not_go_round_with_nobody_there() {
        let mut f = Focus::default();
        f.turn(0);
        assert!(f.go_on(600 * MINUTE, 3));
        assert_eq!((f.resting, f.is_running(), f.left(600 * MINUTE)), (true, false, 5 * MINUTE));
        assert!(!f.go_on(601 * MINUTE, 3));
        f.skip(601 * MINUTE, 4);
        assert_eq!((f.resting, f.done_on(3), f.done_on(4)), (false, 1, 0));
        f.skip(601 * MINUTE, 4);
        assert_eq!((f.resting, f.done_on(4)), (true, 1), "another day begins from none");
        f.reset();
        assert_eq!((f.resting, f.left(0)), (false, 25 * MINUTE));
    }

    #[test]
    fn a_length_nobody_can_have_meant_is_put_right() {
        let f: Focus = serde_json::from_str(r#"{"work":0,"rest":9999}"#).unwrap();
        assert_eq!(f.whole(), MINUTE);
        assert_eq!(Focus { resting: true, ..f }.whole(), 180 * MINUTE);
    }
}
