//! When a saved password may be seen, copied or changed: only just after Windows said who is there.
//! The window forgets that sooner than this when its passwords are left, when it is left and when
//! Windows locks.

use std::time::{Duration, Instant};

/// How long Windows' word holds.
pub const CONFIRMED_FOR: Duration = Duration::from_secs(120);
/// How long a copied password stays on the clipboard, if nothing else is copied before.
pub const ON_THE_CLIPBOARD_FOR: Duration = Duration::from_secs(90);

/// Whether Windows said who is there, not long ago.
#[derive(Clone, Copy, Debug, Default)]
pub struct Confirmation {
    at: Option<Instant>,
}

impl Confirmation {
    pub fn confirmed(&mut self, now: Instant) {
        self.at = Some(now);
    }

    pub fn forget(&mut self) {
        self.at = None;
    }

    /// Whether it must be asked again before a password is touched.
    pub fn needed(&self, now: Instant) -> bool {
        self.left(now).is_none()
    }

    /// How much longer it holds.
    pub fn left(&self, now: Instant) -> Option<Duration> {
        let gone = now.saturating_duration_since(self.at?);
        CONFIRMED_FOR.checked_sub(gone).filter(|left| !left.is_zero())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_waits_for_windows_and_its_word_runs_out() {
        let start = Instant::now();
        let mut there = Confirmation::default();
        assert!(there.needed(start), "nothing is shown before being asked");
        there.confirmed(start);
        assert!(!there.needed(start + CONFIRMED_FOR - Duration::from_millis(1)));
        assert_eq!(there.left(start + Duration::from_secs(20)), Some(CONFIRMED_FOR - Duration::from_secs(20)));
        assert!(there.needed(start + CONFIRMED_FOR), "it runs out");
        there.confirmed(start);
        there.forget();
        assert!(there.needed(start), "forgotten when the passwords are left");
    }
}
