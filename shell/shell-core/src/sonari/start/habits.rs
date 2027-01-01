//! Habits, ticked on the days they were done.

use serde::{Deserialize, Serialize};

/// The most days kept of one, and the most of them on a widget.
const MOST_DAYS: usize = 400;
pub const MOST_HABITS: usize = 30;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Habit {
    pub name: String,
    /// The days it was done on, in days since 1970, the newest first.
    days: Vec<i64>,
}

impl Habit {
    pub fn new(name: &str) -> Self {
        Self { name: name.to_string(), days: Vec::new() }
    }

    pub fn is_done(&self, day: i64) -> bool {
        self.days.contains(&day)
    }

    /// Ticks `day`, or takes the tick away.
    pub fn turn(&mut self, day: i64) {
        if self.is_done(day) {
            self.days.retain(|d| *d != day);
            return;
        }
        self.days.push(day);
        self.days.sort_unstable_by(|a, b| b.cmp(a));
        self.days.truncate(MOST_DAYS);
    }

    /// How many days in a row it was done, up to `today`; or to yesterday, as today is not over.
    pub fn in_a_row(&self, today: i64) -> u32 {
        let last = if self.is_done(today) { today } else { today - 1 };
        (0..).take_while(|ago| self.is_done(last - ago)).count() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_in_a_row_wait_for_today_to_be_over() {
        let mut habit = Habit::new("Read");
        for day in [100, 98, 99, 96] {
            habit.turn(day);
        }
        assert_eq!([100, 101, 102].map(|today| habit.in_a_row(today)), [3, 3, 0]);
        habit.turn(99);
        assert_eq!((habit.in_a_row(100), habit.is_done(99)), (1, false));
        let kept: Habit = serde_json::from_str(&serde_json::to_string(&habit).unwrap()).unwrap();
        assert_eq!(kept, habit);
    }

    #[test]
    fn what_is_kept_has_an_end() {
        let mut habit = Habit::default();
        (0..1000).for_each(|day| habit.turn(day));
        assert_eq!((habit.days.len(), habit.is_done(999), habit.is_done(0)), (MOST_DAYS, true, false));
    }
}
