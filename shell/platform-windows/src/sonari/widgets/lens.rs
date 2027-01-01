//! Glass over what is drawn already: a widget that is carried, the bar and the panel of a page being
//! arranged. What is seen through it is the window's own picture as it is by then, with the widgets
//! under it and what is on them, and not only the page's background as for those that rest on it.

use mako_ui::canvas::Canvas;
use mako_ui::geom::RectF;
use shell_core::ScreenRect;

use crate::glass_plate::{GlassPlate, PlateLook, Slab};

/// How far round a piece what is behind it counts, in DIPs: that is what the glass takes in.
pub(super) const TAKES: f32 = crate::mac_menu::BACKDROP_MARGIN;
/// What the glass is drawn on is so many pixels larger at a time, for one that grows bit by bit.
const STEP: i32 = 64;

/// Glass laid over the window's picture, and what it was laid on last: over the same it is only put
/// there again.
#[derive(Default)]
pub(in crate::sonari) struct Pane {
    plate: GlassPlate,
    size: (i32, i32),
    /// What was behind it and round it, and the same with the glass on it.
    behind: Vec<u32>,
    made: Vec<u32>,
    of: Option<(PlateLook, Vec<Slab>)>,
    spare: Vec<u32>,
}

/// One for each of what can be over a page.
#[derive(Default)]
pub(in crate::sonari) struct Panes {
    pub lifted: Pane,
    /// What is on those.
    pub carried: super::over::Carried,
    pub bar: Pane,
    pub panel: Pane,
    pub leaving: Pane,
}

impl Pane {
    /// Lays `slabs`, in the window's pixels, over what is on `page` of the picture of `canvas`. Whether
    /// it could.
    pub(super) fn lay(&mut self, canvas: &mut Canvas<'_>, page: RectF, look: &PlateLook, slabs: &[Slab]) -> bool {
        let edge = |v: f32, most: usize| (v.round() as i32).clamp(0, most as i32);
        let (left, right) = (edge(page.x, canvas.width), edge(page.right(), canvas.width));
        let (top, foot) = (edge(page.y, canvas.height), edge(page.bottom(), canvas.height));
        let round = slabs.iter().map(|slab| whole(slab, TAKES * look.scale)).reduce(around);
        let Some(round) = round.filter(|_| left < right && top < foot) else {
            return true;
        };
        let stepped = |long: i32, had: i32| if (long..=long + STEP * 2).contains(&had) { had } else { (long + STEP - 1) / STEP * STEP };
        let (wide, high) = (stepped(round.width, self.size.0), stepped(round.height, self.size.1));
        let here: Vec<Slab> = slabs.iter().map(|s| Slab { center: [s.center[0] - round.x as f32, s.center[1] - round.y as f32], ..*s }).collect();
        let parts: Vec<ScreenRect> = here.iter().map(|slab| whole(slab, GlassPlate::REACH * look.scale)).collect();

        // What is past the page's edges is as they are.
        let mut now = std::mem::take(&mut self.spare);
        now.clear();
        now.reserve((wide * high) as usize);
        let (first, last) = (round.x.clamp(left, right), (round.x + wide).clamp(left, right));
        for y in round.y..round.y + high {
            let from = y.clamp(top, foot - 1) as usize * canvas.width;
            let own = &canvas.pixels[from + left as usize..from + right as usize];
            now.extend(std::iter::repeat_n(own[0], (left - round.x).clamp(0, wide) as usize));
            now.extend_from_slice(&own[(first - left) as usize..(last - left) as usize]);
            now.extend(std::iter::repeat_n(own[own.len() - 1], (round.x + wide - right).clamp(0, wide) as usize));
        }
        let same = self.size == (wide, high) && self.of.as_ref().is_some_and(|(l, s)| l == look && *s == here) && self.behind == now;
        if !same {
            self.size = (wide, high);
            self.made.resize(now.len(), 0);
            // A second time, with another: the display it was drawn with may just have gone.
            let done = (0..2).any(|_| self.plate.put_behind(&now, wide as usize, look.scale).and_then(|()| self.plate.draw(&mut self.made, look, &here, &parts)).is_ok());
            self.of = done.then_some((*look, here));
        }
        self.spare = std::mem::replace(&mut self.behind, now);
        if self.of.is_none() {
            return false;
        }
        for part in parts {
            let (x0, x1) = ((part.x + round.x).max(canvas.clip.x0).max(left), (part.right() + round.x).min(canvas.clip.x1).min(right));
            let (y0, y1) = ((part.y + round.y).max(canvas.clip.y0).max(top), (part.bottom() + round.y).min(canvas.clip.y1).min(foot));
            for y in y0..y1.max(y0) {
                if x0 < x1 {
                    let from = ((y - round.y) * wide + x0 - round.x) as usize;
                    let to = y as usize * canvas.width + x0 as usize;
                    let long = (x1 - x0) as usize;
                    canvas.pixels[to..to + long].copy_from_slice(&self.made[from..from + long]);
                }
            }
        }
        true
    }
}

/// `slab` with `by` pixels more round it, in whole ones.
fn whole(slab: &Slab, by: f32) -> ScreenRect {
    let (x, y) = (slab.center[0] - slab.half_size[0] - by, slab.center[1] - slab.half_size[1] - by);
    let (right, bottom) = (slab.center[0] + slab.half_size[0] + by, slab.center[1] + slab.half_size[1] + by);
    let (left, top) = (x.floor() as i32, y.floor() as i32);
    ScreenRect::new(left, top, right.ceil() as i32 - left, bottom.ceil() as i32 - top)
}

fn around(a: ScreenRect, b: ScreenRect) -> ScreenRect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    ScreenRect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mac_menu::Access;

    const WIDE: usize = 400;
    const HIGH: usize = 300;

    fn page() -> Vec<u32> {
        (0..WIDE * HIGH).map(|n| 0xFF00_0000 | ((n % WIDE) as u32 / 40 % 2 * 0x90) << 16 | ((n / WIDE) as u32 / 30 % 2 * 0x90) << 8 | 0x40).collect()
    }

    fn laid(pane: &mut Pane, x: f32) -> Vec<u32> {
        let mut pixels = page();
        let slab = Slab { center: [x, 150.0], half_size: [60.0, 40.0], radius: 20.0, depth: 1.0, clear: 0.0, coat: None };
        let look = PlateLook { scale: 1.0, dark: true, access: Access::default() };
        assert!(pane.lay(&mut Canvas::new(&mut pixels, WIDE, HIGH), RectF::new(0.0, 0.0, WIDE as f32, HIGH as f32), &look, &[slab]));
        pixels
    }

    /// Wherever it was before, a piece of glass over the same is the same, and what is away from it is
    /// not touched.
    #[test]
    fn carried_glass_is_the_same_however_it_came_there() {
        crate::glass_plate::settle();
        let mut pane = Pane::default();
        let first = laid(&mut pane, 200.0);
        assert_eq!(laid(&mut pane, 200.0), first, "laid again over the same");
        for x in [30.0, 391.0, 207.5] {
            let own = laid(&mut Pane::default(), x);
            assert_eq!(laid(&mut pane, x), own, "at {x}");
        }
        assert_eq!(laid(&mut pane, 200.0), first, "back where it was");
        let bare = page();
        let far = GlassPlate::REACH as usize + 1;
        assert!(first != bare && (0..HIGH).all(|y| first[y * WIDE..y * WIDE + 140 - far] == bare[y * WIDE..y * WIDE + 140 - far]));
    }
}
