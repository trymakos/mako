//! What breaks each time it comes back. A page that broke is loaded again, and an engine that ended is
//! started again; but one that breaks as it loads would come and go without end, and take the whole
//! PC's time with it. So the breaks of late are counted, and past a few it is left as it is, until the
//! person asks for it.

use std::time::{Duration, Instant};

/// Breaks further apart than this have nothing to do with one another.
const LATELY: Duration = Duration::from_secs(60);
/// Every window is told of the same end of the engine: what comes within this of the last is that one.
const THE_SAME: Duration = Duration::from_millis(400);

/// The breaks of late of a page, or of an engine.
#[derive(Clone, Debug, Default)]
pub(super) struct Breaks(Vec<Instant>);

impl Breaks {
    /// It broke at `now`: how many times it did of late, this one too.
    pub(super) fn count(&mut self, now: Instant) -> usize {
        self.0.retain(|&at| now.duration_since(at) < LATELY);
        if self.0.last().is_none_or(|&last| now.duration_since(last) >= THE_SAME) {
            self.0.push(now);
        }
        self.0.len()
    }

    /// Whether it broke of late.
    pub(super) fn is_recent(&self, now: Instant) -> bool {
        self.0.last().is_some_and(|&last| now.duration_since(last) < LATELY)
    }
}

/// How an engine that ended by itself comes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Return {
    /// As it was: it happens, once.
    Same,
    /// Without the graphics card, whose driver is what ends one most often.
    Plain,
    /// With no page in it, until the person asks for one.
    Empty,
}

impl Return {
    /// After `breaks` of late.
    pub(super) fn after(breaks: usize) -> Self {
        match breaks {
            0 | 1 => Self::Same,
            2 => Self::Plain,
            _ => Self::Empty,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breaks_are_counted_while_they_are_of_late() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut breaks = Breaks::default();
        assert!(!breaks.is_recent(t0));
        assert_eq!(breaks.count(at(0)), 1);
        assert_eq!(breaks.count(at(30)), 1, "the same one, told by another window");
        assert_eq!(breaks.count(at(1100)), 2);
        assert_eq!(breaks.count(at(2200)), 3);
        assert!(breaks.is_recent(at(3000)) && !breaks.is_recent(at(63_000)));
        assert_eq!(breaks.count(at(61_500)), 2, "the first two are long gone");
        assert_eq!(breaks.count(at(200_000)), 1);
    }

    #[test]
    fn an_engine_that_goes_on_ending_comes_back_with_less_each_time() {
        assert_eq!([1, 2, 3, 4, 9].map(Return::after), [Return::Same, Return::Plain, Return::Empty, Return::Empty, Return::Empty]);
    }
}
