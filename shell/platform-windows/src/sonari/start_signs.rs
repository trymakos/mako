//! The signs of the lines of the Start Page's popover that no other place has, drawn here as large as
//! Safari 27 has its own there, with the strokes of the menus' ([`super::menu_marks`]).
//!
//! Each is laid in a room of [`ROOM`] DIPs a side; its numbers are DIPs from the room's corner.

use std::collections::HashMap;
use std::hash::Hash;

use mako_ui::canvas::Canvas;

use super::menu_marks::{Drawing, Point, ROOM, Shape};
use super::toolbar_marks::Frame;

/// Half the width of its strokes.
const HALF: f32 = 0.56;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum StartSign {
    /// The world, and a spark over it: what Sonari suggests.
    Suggested,
    /// A page before another: what was closed.
    Closed,
    /// Hills and the sun: the picture behind.
    Behind,
}

fn drawing(sign: StartSign) -> Drawing {
    let mut d = Drawing::default();
    match sign {
        StartSign::Suggested => {
            let (world, spark, small) = ((11.9, 12.6), (8.3, 6.9), (5.5, 10.2));
            d.ring(world, 5.7, HALF).lay(Shape::Oval(world, 2.7, 5.7), 0.46).path(&[(6.2, 12.6), (17.6, 12.6)], 0.46);
            d.clear(Shape::Dot(spark, 3.0), 0.0).clear(Shape::Dot(small, 1.9), 0.0);
            d.lay(Shape::Spark(spark, 3.2), 0.0).lay(Shape::Spark(small, 1.8), 0.0);
        }
        StartSign::Closed => {
            d.pair(Frame { x: 9.06, y: 9.06, w: 8.9, h: 8.9, r: 1.5 }, (-3.0, -3.0), 0.35, HALF);
        }
        StartSign::Behind => {
            let hill = |corners: Vec<Point>| Shape::Body { corners, round: 0.35, inset: 0.0, from: 0.0 };
            d.frame(Frame { x: 5.06, y: 6.56, w: 13.9, h: 10.9, r: 1.7 }, HALF).dot((9.1, 10.6), 1.35);
            d.lay(hill(vec![(5.6, 15.2), (7.9, 13.6), (11.6, 17.2), (5.6, 17.2)]), 0.0);
            d.lay(hill(vec![(13.8, 11.9), (18.6, 16.0), (18.6, 17.2), (8.6, 17.2)]), 0.0);
        }
    }
    d
}

impl Sign for StartSign {
    fn drawing(self) -> Drawing {
        drawing(self)
    }
}

/// What is drawn with the menus' strokes.
pub(super) trait Sign: Copy + Eq + Hash {
    fn drawing(self) -> Drawing;
}

/// The most kept drawn: a few for each scale a window has been at.
const MOST_KEPT: usize = 24;

/// The signs drawn so far, each kept with the scale it was drawn at.
pub(super) struct Signs<S> {
    drawn: HashMap<(S, u32), Vec<u8>>,
}

impl<S> Default for Signs<S> {
    fn default() -> Self {
        Self { drawn: HashMap::new() }
    }
}

impl<S: Sign> Signs<S> {
    /// `sign` with the middle of its room at `(cx, cy)`.
    pub(super) fn draw(&mut self, canvas: &mut Canvas<'_>, sign: S, (cx, cy): Point, argb: u32, s: f32) {
        if self.drawn.len() > MOST_KEPT {
            self.drawn.clear();
        }
        let side = (ROOM * s).ceil().max(1.0) as usize;
        let mask = self.drawn.entry((sign, s.to_bits())).or_insert_with(|| sign.drawing().cover(side, s, (0.0, 0.0), 0.0));
        let corner = |middle: f32| (middle - side as f32 * 0.5).round() as i32;
        canvas.blit_alpha_mask(mask, side, side, corner(cx), corner(cy), argb);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_as_large_as_safaris_and_in_the_middle() {
        for (sign, (w, h)) in [(StartSign::Suggested, (14.2, 15.2)), (StartSign::Closed, (13.0, 13.0)), (StartSign::Behind, (15.0, 12.0))] {
            for s in [1.0f32, 1.5, 2.0] {
                let side = (ROOM * s).ceil() as usize;
                let mask = drawing(sign).cover(side, s, (0.0, 0.0), 0.0);
                let seen = |at: &dyn Fn(usize, usize) -> usize| {
                    let on: Vec<usize> = (0..side).filter(|&a| (0..side).any(|b| mask[at(a, b)] > 100)).collect();
                    (on[0] as f32 / s, (on[on.len() - 1] + 1) as f32 / s)
                };
                let (across, down) = (seen(&|a, b| b * side + a), seen(&|a, b| a * side + b));
                assert!((across.1 - across.0 - w).abs() <= 1.3 && (down.1 - down.0 - h).abs() <= 1.3, "{sign:?} at {s}: {across:?} {down:?}");
                assert!(((across.0 + across.1) * 0.5 - 12.0).abs() <= 1.4 && ((down.0 + down.1) * 0.5 - 12.0).abs() <= 1.4, "{sign:?} at {s}: {across:?} {down:?}");
            }
        }
    }
}
