//! The balloon of macOS 27.2's popovers, which hangs from the button that opened it: its corners,
//! the tail that points at the button, and the springs it comes and goes on, as its code has them. A
//! point there is a DIP here. The glass is the menus' (`mac_menu`), and so is what draws it.
//!
//! AppKit has the size of the tail and the springs (`NSPopoverFrame`, and the order-front animations
//! 18 and 19 of `_NSPopoverWindow`); CoreUI the outline of the tail.

use mako_ui::geom::RectF;

/// Its corners.
pub(crate) const RADIUS: f32 = 20.0;
/// From the edge of what it hangs from to the glass: how far out the tail would come to its point,
/// were that not rounded.
pub(crate) const TAIL: f32 = 13.0;
/// How far from its middle, along the edge, the tail begins to rise.
pub(crate) const TAIL_FOOT: f32 = 15.9925;
/// How far out of the edge it is seen to come.
#[cfg(test)]
pub(crate) const TAIL_TIP: f32 = 10.6498;

/// How far in from its edge its glass bends what is behind it, where a menu's does by 20: that one
/// would crease the tail (`cartouchePopover` in DesignLibrary, all else of which is a menu's).
pub(crate) const LENS: f32 = 5.0;

/// How the rows of one lie in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rows {
    pub(crate) height: f32,
    /// Over the first of them, and under the last.
    pub(crate) pad: f32,
    /// A line between two groups, with the room over and under it, and how far from the sides it is.
    pub(crate) line: f32,
    pub(crate) line_in: f32,
    /// How far from the sides a row is lit, and the corners of that light.
    pub(crate) lit_in: f32,
    pub(crate) lit_round: f32,
    /// How far from the sides what is on a row begins and ends.
    pub(crate) own_in: f32,
    /// The least it is wide.
    pub(crate) width: f32,
}

/// Safari's page menu (`AssistantPopoverConstants`).
pub(crate) const PAGE: Rows = Rows { height: 28.0, pad: 16.0, line: 19.0, line_in: 16.0, lit_in: 16.0, lit_round: 6.0, own_in: 21.0, width: 264.0 };
/// The button over the rows of that one: how high it is and the room under it; how far from the sides, its corners, and what is between its symbol and its words.
pub(crate) const BUTTON: [f32; 2] = [33.0, 13.0];
pub(crate) const BUTTON_IN: f32 = 16.0;
pub(crate) const BUTTON_ROUND: f32 = 8.0;
pub(crate) const BUTTON_APART: f32 = 8.0;
/// `controlAccentColor` with no accent chosen, which it is filled with, dark or light.
pub(crate) const BUTTON_FILL: u32 = 0x00_7AFF;
/// The end of a row of which one is chosen, from the glass's right: where the letters of the value end,
/// and the middle of the two marks after it; how wide those are, how high each is, how far apart and
/// their stroke.
pub(crate) const VALUE_END: f32 = 35.0;
pub(crate) const MARKS_MIDDLE: f32 = 26.0;
pub(crate) const MARKS: [f32; 3] = [7.6, 4.6, 2.6];
pub(crate) const MARKS_STROKE: f32 = 1.5;
/// Share, which tells what is shared over its rows: measured on Safari 27.2 as it runs, but for the
/// light of a row, a menu's.
pub(crate) const SHARE: Rows = Rows { height: 22.0, pad: 5.0, line: 11.0, line_in: 12.0, lit_in: 5.0, lit_round: 7.0, own_in: 14.0, width: 240.0 };

/// What is over the rows of that one: how high it is, its picture, square and so far from its left
/// and its top, where the words begin, and the middle of each of their two lines.
pub(crate) const HEADING: f32 = 54.0;
pub(crate) const PICTURE: f32 = 40.0;
pub(crate) const PICTURE_AT: [f32; 2] = [12.0, 7.0];
pub(crate) const PICTURE_ROUND: f32 = 3.0;
pub(crate) const WORDS_AT: f32 = 62.5;
pub(crate) const WORDS_MIDDLE: [f32; 2] = [19.75, 36.0];
pub(crate) const DETAIL_SIZE: f32 = 11.0;

/// A spring from rest to its place, of mass 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spring {
    stiffness: f32,
    damping: f32,
    /// How long it is played for, in seconds.
    pub(crate) lasts: f32,
}

/// It grows out of the point of its tail, a little past its size and back.
pub(crate) const OPENS: Spring = Spring { stiffness: 385.531_4, damping: 31.415_93, lasts: 0.4937 };
/// And goes back into it.
pub(crate) const CLOSES: Spring = Spring { stiffness: 322.272_8, damping: 30.518_33, lasts: 0.515_66 };

impl Spring {
    /// How far along it is `elapsed` seconds after it began: 0 at first, 1 in its place, and past
    /// that as it swings.
    pub(crate) fn at(self, elapsed: f32) -> f32 {
        if elapsed >= self.lasts {
            return 1.0;
        }
        let t = elapsed.max(0.0);
        let pull = self.damping * 0.5;
        let swing = (self.stiffness - pull * pull).max(1e-3).sqrt();
        1.0 - (-pull * t).exp() * ((swing * t).cos() + pull / swing * (swing * t).sin())
    }

    /// How fast it goes there, each second.
    pub(crate) fn speed(self, elapsed: f32) -> f32 {
        let t = elapsed.max(0.0);
        let pull = self.damping * 0.5;
        let swing = (self.stiffness - pull * pull).max(1e-3).sqrt();
        (-pull * t).exp() * self.stiffness / swing * (swing * t).sin()
    }
}

/// The side of its glass a balloon's tail comes out of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    /// It hangs below what it points at.
    Top,
    /// It stands on it.
    Bottom,
    /// It is on its right.
    Left,
    /// It is on its left.
    Right,
}

impl Edge {
    /// Whether the balloon is beside what it points at.
    pub(crate) const fn is_side(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    /// Up or to the left, or the other way.
    pub(crate) const fn way(self) -> f32 {
        match self {
            Self::Top | Self::Left => -1.0,
            Self::Bottom | Self::Right => 1.0,
        }
    }
}

/// Where the tail of a balloon is, in the pixels of its window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tail {
    /// What it points at, on the edge of what the balloon hangs from.
    pub(crate) tip: [f32; 2],
    pub(crate) edge: Edge,
}

impl Tail {
    /// The tail at the `edge` of glass that points at `tip`, or as near it as leaves the corners
    /// round. That edge goes from `start` to `end`.
    pub(crate) fn to(mut tip: [f32; 2], [start, end]: [f32; 2], edge: Edge, scale: f32) -> Self {
        let room = (RADIUS + TAIL_FOOT) * scale;
        let middle = (start + end) * 0.5;
        let (low, high) = ((start + room).min(middle), (end - room).max(middle));
        let along = &mut tip[usize::from(edge.is_side())];
        *along = along.clamp(low, high);
        Self { tip, edge }
    }

    /// The tail of the glass `body` that hangs from `from`, stands on it, or is beside it.
    pub(crate) fn from(from: RectF, body: RectF, scale: f32) -> Self {
        let edge = if body.y < from.bottom() && body.bottom() > from.y && body.x >= from.right() {
            Edge::Left
        } else if body.y < from.bottom() && body.bottom() > from.y && body.right() <= from.x {
            Edge::Right
        } else if body.center_y() >= from.center_y() {
            Edge::Top
        } else {
            Edge::Bottom
        };
        let out = TAIL * scale;
        match edge {
            Edge::Top => Self::to([from.center_x(), body.y - out], [body.x, body.right()], edge, scale),
            Edge::Bottom => Self::to([from.center_x(), body.bottom() + out], [body.x, body.right()], edge, scale),
            Edge::Left => Self::to([body.x - out, from.center_y()], [body.y, body.bottom()], edge, scale),
            Edge::Right => Self::to([body.right() + out, from.center_y()], [body.y, body.bottom()], edge, scale),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(one: f32, other: f32, by: f32) -> bool {
        (one - other).abs() <= by
    }

    /// As its code has them: 0.4937 s to come, a little past its size, and 0.5157 s to go.
    #[test]
    fn it_comes_and_goes_on_the_macs_springs() {
        for (spring, past) in [(OPENS, 0.0152), (CLOSES, 0.0063)] {
            assert_eq!((spring.at(0.0), spring.at(spring.lasts), spring.at(9.0)), (0.0, 1.0, 1.0));
            let most = (0..500).map(|ms| spring.at(ms as f32 / 1000.0)).fold(0.0, f32::max);
            assert!(near(most - 1.0, past, 0.001), "{most}");
            // It ends where it is to stay: no jump there.
            assert!(near(spring.at(spring.lasts - 0.0005), 1.0, 0.003));
            for t in [0.03, 0.1, 0.2, 0.33] {
                let by = (spring.at(t + 0.001) - spring.at(t - 0.001)) / 0.002;
                assert!(near(by, spring.speed(t), 0.05), "{t}: {by} for {}", spring.speed(t));
            }
        }
        assert!(near(OPENS.at(0.1), 0.6644, 0.002), "{}", OPENS.at(0.1));
    }

    /// In a picture of Safari's, from the top of its glass: the line under the heading at 64.5, the
    /// two rows at 81.5 and 103.5, and its foot at 118.5.
    #[test]
    fn share_lies_as_safaris() {
        let line = SHARE.pad + HEADING + SHARE.line * 0.5;
        let first = line + (SHARE.line + SHARE.height) * 0.5;
        let foot = first + SHARE.height * 1.5 + SHARE.pad;
        for (ours, theirs) in [(line, 64.5), (first, 81.5), (first + SHARE.height, 103.5), (foot, 118.5)] {
            assert!(near(ours, theirs, 0.6), "{ours} for {theirs}");
        }
        assert_eq!(SHARE.pad + PICTURE_AT[1], PICTURE_AT[0], "as far from the top as from the side");
        const { assert!(PICTURE_AT[1] + PICTURE <= HEADING) };
    }

    /// In a picture of Safari's, whose glass is 162 high: the middles of its rows, from the top.
    #[test]
    fn the_page_menu_lies_as_safaris() {
        let first = PAGE.pad + BUTTON[0] + BUTTON[1] + PAGE.height * 0.5;
        let foot = first + PAGE.height * 2.5 + PAGE.pad;
        for (ours, theirs) in [(first, 75.5), (first + PAGE.height * 2.0, 131.5), (foot, 162.0)] {
            assert!(near(ours, theirs, 0.6), "{ours} for {theirs}");
        }
    }

    #[test]
    fn the_tail_points_at_the_button_and_leaves_the_corners_round() {
        let tail = |x: f32, scale: f32| Tail::to([x, 5.0], [100.0, 400.0], Edge::Top, scale).tip;
        assert_eq!(tail(250.0, 1.0), [250.0, 5.0]);
        let room = RADIUS + TAIL_FOOT;
        assert_eq!((tail(90.0, 1.0)[0], tail(410.0, 1.0)[0]), (100.0 + room, 400.0 - room));
        assert_eq!(tail(90.0, 2.0)[0], 100.0 + room * 2.0);
        let button = RectF::new(230.0, 8.0, 36.0, 36.0);
        let under = Tail::from(button, RectF::new(100.0, 57.0, 300.0, 200.0), 1.0);
        assert_eq!((under.tip, under.edge), ([248.0, 44.0], Edge::Top));
        let over = Tail::from(RectF::new(230.0, 500.0, 36.0, 30.0), RectF::new(100.0, 287.0, 300.0, 200.0), 1.0);
        assert_eq!((over.tip, over.edge), ([248.0, 500.0], Edge::Bottom));
        // Beside words in a page, as Safari's translation of them is.
        let words = RectF::new(500.0, 300.0, 80.0, 18.0);
        let right = Tail::from(words, RectF::new(593.0, 200.0, 375.0, 300.0), 1.0);
        assert_eq!((right.tip, right.edge), ([580.0, 309.0], Edge::Left));
        let left = Tail::from(words, RectF::new(112.0, 290.0, 375.0, 300.0), 1.0);
        assert_eq!((left.tip, left.edge), ([500.0, 290.0 + room], Edge::Right), "near the corner it goes no further");
        // One with no room for it has it in its middle.
        assert_eq!(Tail::to([0.0, 0.0], [100.0, 140.0], Edge::Top, 1.0).tip[0], 120.0);
    }

    /// The outline CoreUI draws, from its own numbers: a point 27.5 wide and 13 high with its foot
    /// and its tip rounded by 0.6 and 0.42 of that.
    #[test]
    fn the_tail_is_of_coreuis_outline() {
        let half = 27.5 * 0.5 - 0.08 * TAIL;
        let long = half.hypot(TAIL);
        let (sin, cos) = (half / long, TAIL / long);
        let (foot, tip) = (0.6 * TAIL, 0.42 * TAIL);
        assert!(near(TAIL_TIP, TAIL - tip / sin + tip, 0.001));
        assert!(near(TAIL_FOOT, (foot + (TAIL - foot) * sin) / cos, 0.001), "{}", (foot + (TAIL - foot) * sin) / cos);
    }
}
