//! How an address leaves the middle of the field as it is typed in, and goes back there: the one that
//! was read goes to the field's start and fades, the whole one, chosen, comes over it letter on
//! letter, and the icon of its page grows where the page's button was. The times and the spring are
//! Safari's own.

use std::time::Instant;

use super::glass_layer::sprung;

/// All of it, in seconds.
const LASTS: f32 = 0.43;
/// The icon starts to grow this much later, and is whole when all is still.
const ICON_AFTER: f32 = 0.03;
/// Going back, the icon only fades.
const ICON_FADES: f32 = 0.25;

/// Where it is now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Shown {
    /// How much of the way to being typed in: 0 with the address in the middle.
    pub(super) there: f32,
    /// How large the icon is, of its own size, and how much of it is seen.
    pub(super) icon: (f32, f32),
    pub(super) moves: bool,
}

impl Shown {
    /// Still, with the field `typed` in or not.
    pub(super) const fn still(typed: bool) -> Self {
        let there = if typed { 1.0 } else { 0.0 };
        Self { there, icon: (1.0, there), moves: false }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Slide {
    typed: bool,
    /// Where it was when it turned.
    from: f32,
    since: Option<Instant>,
}

/// Core Animation's own ease in and out, near enough for a fade.
fn eased(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Slide {
    /// The field begins to be `typed` in, or is left, at `now`: from where it is, or at once.
    pub(super) fn turn(&mut self, typed: bool, animated: bool, now: Instant) {
        if typed == self.typed {
            return;
        }
        let from = self.shown(now).there;
        *self = Self { typed, from, since: animated.then_some(now) };
    }

    /// It is where it was going.
    pub(super) fn settle(&mut self) {
        self.since = None;
    }

    pub(super) fn moves(&self) -> bool {
        self.since.is_some()
    }

    /// Time went by. Whether it is to be drawn again: once more as it stops.
    pub(super) fn step(&mut self, now: Instant) -> bool {
        let Some(since) = self.since else {
            return false;
        };
        if now.saturating_duration_since(since).as_secs_f32() >= LASTS {
            self.settle();
        }
        true
    }

    pub(super) fn shown(&self, now: Instant) -> Shown {
        let to = f32::from(u8::from(self.typed));
        let Some(since) = self.since else {
            return Shown::still(self.typed);
        };
        let at = now.saturating_duration_since(since).as_secs_f32();
        let icon = if self.typed { (sprung((at - ICON_AFTER).max(0.0)), 1.0) } else { (1.0, 1.0 - eased(at / ICON_FADES)) };
        Shown { there: self.from + (to - self.from) * sprung(at), icon, moves: true }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn it_goes_as_safaris_does_and_stops() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut slide = Slide::default();
        assert_eq!(slide.shown(start), Shown { there: 0.0, icon: (1.0, 0.0), moves: false });
        slide.turn(true, true, start);
        // The spring of 3, 1500 and 500 (`22.36` a second, without a swing): 0.05 s in it is 30% of
        // the way, at a tenth of a second 65%, and nothing of the icon is there for the first 30 ms.
        let shown = |slide: &Slide, ms| slide.shown(at(ms));
        assert!((shown(&slide, 50).there - 0.308).abs() < 0.01, "{:?}", shown(&slide, 50));
        assert!((shown(&slide, 100).there - 0.654).abs() < 0.01, "{:?}", shown(&slide, 100));
        assert_eq!(shown(&slide, 30).icon, (0.0, 1.0));
        assert!((shown(&slide, 130).icon.0 - 0.654).abs() < 0.01);
        let mut before = 0.0;
        for ms in (0..430).step_by(8) {
            let there = shown(&slide, ms).there;
            assert!(there >= before && there <= 1.0, "it never goes past its place, nor back");
            before = there;
        }
        assert!(before > 0.998, "nothing jumps as it stops: {before}");
        assert!(slide.step(at(400)) && slide.moves());
        assert!(slide.step(at(431)), "drawn once more, at rest");
        assert!(!slide.moves() && !slide.step(at(440)), "and no more frames");
        assert_eq!(slide.shown(at(440)), Shown { there: 1.0, icon: (1.0, 1.0), moves: false });
    }

    #[test]
    fn turned_on_its_way_it_goes_back_from_where_it_is() {
        let start = Instant::now();
        let mut slide = Slide::default();
        slide.turn(true, true, start);
        let half = start + Duration::from_millis(80);
        let there = slide.shown(half).there;
        slide.turn(false, true, half);
        assert!((slide.shown(half).there - there).abs() < 1e-5);
        assert_eq!(slide.shown(half + Duration::from_millis(250)).icon.1, 0.0);
        // Another tab comes to the front, or motion is reduced: it is there at once.
        slide.settle();
        assert_eq!(slide.shown(half).there, 0.0);
        slide.turn(true, false, half);
        assert!(!slide.moves() && slide.shown(half).there == 1.0);
    }
}
