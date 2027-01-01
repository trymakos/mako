//! The colours of the page on the sidebar beside it, as in Safari: they come in from the page's edge and
//! are gone at the sidebar's other end. A small picture for the compositor
//! ([`Wash`](crate::comp_backdrop::Wash)), as the toolbar has: nothing of the window is drawn again for
//! it. The numbers are Safari 27.2's own, from pages of one colour and of stripes beside its sidebar.

use mako_ui::geom::RectF;

use super::under_bar::Past;
use super::under_glass;
use crate::comp_backdrop::{Wash, WashPlace};

/// How far from the page there is a third of it left, and how far it goes, in points as all here.
const FADES: f32 = 48.5;
const REACH: f32 = 240.0;
/// How far up and down it is blurred.
const BLUR: f32 = 62.0;
/// Of the page only what is this near its edge, in three stripes, and how much of each there is: by the
/// page itself mostly the farthest, as a lens has it, and from `DEEP` points on as much of each.
const STRIPES: [(f32, f32); 3] = [(0.0, 20.0), (20.0, 50.0), (50.0, 80.0)];
const BY_THE_PAGE: [f32; 3] = [0.12, 0.16, 0.72];
const FAR_IN: [f32; 3] = [0.35, 0.33, 0.32];
const DEEP: f32 = 80.0;
/// How tall the rows are that the page is read in, and how large the picture's cells.
const READ: f32 = 8.0;
const ROW: f32 = 16.0;
const COLUMN: f32 = 8.0;
const MOST_COLUMNS: usize = 32;

/// How much of the page's light and of its colour comes in, and the light that changes nothing.
struct Law {
    light: f32,
    colour: f32,
    still: f32,
}

const IN_DARK: Law = Law { light: 0.145, colour: 0.46, still: 16.0 };
const IN_LIGHT: Law = Law { light: 0.046, colour: 0.46, still: 255.0 };

/// The page and the sidebar beside it, in points; both start at the window's top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Side {
    /// How far the page is scrolled.
    pub down: f32,
    pub across: f32,
    /// Where the page begins, and how much of it is seen.
    pub top: f32,
    pub seen: f32,
    pub wide: f32,
    pub tall: f32,
    /// The sidebar's own colour.
    pub sheet: u32,
    pub dark: bool,
}

/// What of the page comes in at a row of it: by the page, and far in.
type Comes = [[f32; 3]; 2];

fn light([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// How much of the page there is `far` from it.
fn left(far: f32) -> f32 {
    (-far / FADES).exp()
}

/// The picture of what `past` adds to the sidebar at `at`, into `out`, a cell more on each side than is
/// seen; `rows` is for its work. Its columns and rows, and how wide it is; `None` with nothing seen yet.
fn picture(past: &Past, at: &Side, rows: &mut Vec<Comes>, out: &mut Vec<u32>) -> Option<(usize, usize, f32)> {
    let wide = at.wide.min(REACH);
    if wide < COLUMN || at.tall < ROW || at.seen < READ {
        return None;
    }
    rows.clear();
    for n in 0..(at.seen / READ).ceil() as usize {
        let mut comes: Comes = [[0.0; 3]; 2];
        for (stripe, (from, to)) in STRIPES.into_iter().enumerate() {
            let is = past.mean(at.down + (n as f32 + 0.5) * READ, at.across + from, at.across + to)?;
            for (into, much) in comes.iter_mut().zip([BY_THE_PAGE, FAR_IN]) {
                (0..3).for_each(|c| into[c] += is[c] * much[stripe]);
            }
        }
        rows.push(comes);
    }
    let cols = ((wide / COLUMN).ceil() as usize).min(MOST_COLUMNS);
    let lines = (at.tall / ROW).ceil() as usize;
    let mut far = [(0.0, 0.0); MOST_COLUMNS + 2];
    for (n, far) in far.iter_mut().enumerate().take(cols + 2) {
        let is = ((cols as f32 - n as f32 + 0.5) * wide / cols as f32).max(0.0);
        *far = (left(is), (is / DEEP).min(1.0));
    }
    let law = if at.dark { IN_DARK } else { IN_LIGHT };
    let own = under_glass::parts(at.sheet);
    out.clear();
    for line in 0..lines + 2 {
        // From the sidebar's foot up, as the picture is put.
        let y = at.tall - (lines as f32 - line as f32 + 0.5) * ROW;
        let (mut comes, mut covered): (Comes, f32) = ([[0.0; 3]; 2], 0.0);
        let first = ((y - at.top - BLUR * 3.0) / READ).max(0.0) as usize;
        for (n, row) in rows.iter().enumerate().skip(first) {
            let off = (at.top + (n as f32 + 0.5) * READ - y) / BLUR;
            if off > 3.0 {
                break;
            }
            let much = (-0.5 * off * off).exp() * READ / (BLUR * std::f32::consts::TAU.sqrt());
            covered += much;
            for (into, is) in comes.iter_mut().zip(row) {
                (0..3).for_each(|c| into[c] += is[c] * much);
            }
        }
        for &(left, deep) in &far[..cols + 2] {
            let is: [f32; 3] = std::array::from_fn(|c| comes[0][c] + (comes[1][c] - comes[0][c]) * deep);
            let l = light(is);
            let to: [f32; 3] = std::array::from_fn(|c| {
                let adds = law.light * (l - law.still * covered) + law.colour * (is[c] - l);
                (own[c] + adds * left).clamp(0.0, 255.0)
            });
            out.push(under_glass::change(own, to, at.dark));
        }
    }
    Some((cols + 2, lines + 2, wide))
}

/// The glow of the page in front, on the window's sidebar.
#[derive(Default)]
pub(super) struct Glow {
    wash: Option<Wash>,
    /// The tab it is of, where, and where the sidebar's own left edge is, in pixels.
    shown: Option<(u64, Side, f32)>,
    seen: bool,
    rows: Vec<Comes>,
    picture: Vec<u32>,
    nothing: Vec<u32>,
}

impl Glow {
    pub(super) fn new(wash: Option<Wash>) -> Self {
        Self { wash, ..Self::default() }
    }

    /// What it was made of is not as it was.
    pub(super) fn draw_again(&mut self) {
        self.shown = None;
    }

    pub(super) fn hide(&mut self, animated: bool) {
        self.shown = None;
        if let Some(wash) = self.wash.as_mut() {
            wash.show(false, animated);
        }
    }

    /// Shows what `past`, of tab `id`, adds to the sidebar that is at `rect` of the window.
    pub(super) fn show(&mut self, id: u64, past: &Past, at: Side, rect: RectF, scale: f32, animated: bool) {
        let Some(wash) = self.wash.as_mut() else {
            return;
        };
        if self.shown != Some((id, at, rect.x)) {
            self.shown = Some((id, at, rect.x));
            self.seen = picture(past, &at, &mut self.rows, &mut self.picture).is_some_and(|(cols, lines, wide)| {
                self.nothing.resize(cols * lines * 2, under_glass::NOTHING_AT_ALL);
                let place = WashPlace { x: rect.right() - wide * scale, width: wide * scale, bottom: rect.bottom(), grain: ROW * scale };
                wash.set_dark(at.dark).and_then(|()| wash.put(place, (cols, lines), &self.picture, &self.nothing)).is_ok()
            });
        }
        wash.show(self.seen, animated);
    }
}

#[cfg(test)]
mod tests {
    use super::super::under_bar::{GRAIN, Shot};
    use super::*;

    const SHEET: u32 = 0xFF_252525;

    /// A page of 300 by 1000 points, seen as a picture of it is: each cell the mean of its points.
    fn page(colour: impl Fn(f32, f32) -> u32) -> Past {
        let (wide, tall) = (75usize, 250usize);
        let cell = |n: usize| {
            let points = [0.5, 1.5, 2.5, 3.5].map(|x| under_glass::parts(colour((n % wide) as f32 * GRAIN + x, (n / wide) as f32 * GRAIN)));
            (0..3).fold(0xFF, |all, c| all << 8 | (points.iter().map(|p| p[c]).sum::<f32>() / 4.0).round() as u32)
        };
        let pixels: Vec<u32> = (0..wide * tall).map(cell).collect();
        let mut past = Past::default();
        past.take(Shot { wide, tall, pixels: &pixels, down: 0.0, across: 0.0, width: 300.0, height: 1000.0, head: 0.0, bar: 0.0 });
        past
    }

    fn side(sheet: u32, dark: bool) -> Side {
        Side { down: 0.0, across: 0.0, top: 52.0, seen: 748.0, wide: 240.0, tall: 800.0, sheet, dark }
    }

    /// What the sidebar is `far` from `past`, at `y` of the window, as the compositor makes it.
    fn seen(past: &Past, at: &Side, far: f32, y: f32) -> [f32; 3] {
        let mut out = Vec::new();
        let (cols, lines, wide) = picture(past, at, &mut Vec::new(), &mut out).expect("a page is there");
        let column = wide / (cols - 2) as f32;
        let across = (wide - far) / column + 0.5;
        let down = lines as f32 - 2.0 - (at.tall - y) / ROW + 0.5;
        let (x, row) = (across.floor(), down.floor());
        let cell = |x: f32, row: f32| under_glass::parts(out[row as usize * cols + x as usize]);
        let own = under_glass::parts(at.sheet);
        std::array::from_fn(|c| {
            let of = |row: f32| cell(x, row)[c] + (cell(x + 1.0, row)[c] - cell(x, row)[c]) * (across - x);
            let much = (of(row) + (of(row + 1.0) - of(row)) * (down - row) - 128.0) / 255.0;
            if at.dark { own[c] + (255.0 - own[c]) * much } else { own[c] * (1.0 + much) }
        })
    }

    #[track_caller]
    fn near(ours: [f32; 3], theirs: [i32; 3], by: f32) {
        assert!(ours.iter().zip(theirs).all(|(a, b)| (a - b as f32).abs() <= by), "{ours:?}, not {theirs:?}");
    }

    #[test]
    fn a_page_of_one_colour_glows_as_beside_safaris_sidebar() {
        // Safari 27.2 in the dark, its sidebar's sheet 37: 3, 30 and 70 points from the page.
        for (colour, theirs) in [
            (0xFF_FFFF, [[70, 70, 70], [55, 55, 55], [45, 45, 45]]),
            (0x80_8080, [[53, 53, 53], [45, 45, 45], [40, 41, 41]]),
            (0xFF_0000, [[130, 18, 18], [91, 26, 26], [61, 32, 32]]),
            (0x00_66FF, [[5, 49, 117], [19, 45, 83], [29, 41, 58]]),
            (0x0C_121A, [[33, 36, 40], [35, 37, 39], [36, 37, 38]]),
        ] {
            let past = page(|_, _| colour);
            for (far, theirs) in [3.0, 30.0, 70.0].into_iter().zip(theirs) {
                near(seen(&past, &side(SHEET, true), far, 420.0), theirs, 5.0);
            }
        }
    }

    #[test]
    fn it_is_blurred_up_and_down_and_only_of_what_is_near_the_edge() {
        // Red over blue: at the change, and 80 points past it.
        let past = page(|_, y| if y < 300.0 { 0xFF_0000 } else { 0x00_00FF });
        let at = side(SHEET, true);
        near(seen(&past, &at, 3.0, 352.0), [82, 20, 92], 14.0);
        // Theirs is stronger for a colour as pure as this blue: 157 at the most, and ours 142.
        near(seen(&past, &at, 3.0, 432.0), [39, 24, 142], 16.0);
        // By the page's own top there is half of it.
        let past = page(|_, _| 0xFF_0000);
        near(seen(&past, &at, 3.0, 73.0), [96, 24, 24], 8.0);
        // What is farther in than a hundred points does not come out at all.
        let past = page(|x, _| if x < 100.0 { 0 } else { 0xFF_0000 });
        near(seen(&past, &at, 3.0, 420.0), [34, 34, 34], 3.0);
        // Black by the edge and red after it: by the page more of the red than far in.
        let past = page(|x, _| if x < 50.0 { 0 } else { 0xFF_0000 });
        near(seen(&past, &at, 3.0, 420.0), [104, 19, 19], 8.0);
        near(seen(&past, &at, 70.0, 420.0), [45, 35, 35], 5.0);
    }

    #[test]
    fn as_much_of_a_column_counts_as_is_in_the_stripe() {
        let past = page(|x, _| if x < 40.0 { 0 } else { 0xFF_FFFF });
        let is = |from, to| past.mean(500.0, from, to).expect("a page is there")[0].round();
        assert_eq!((is(0.0, 40.0), is(40.0, 80.0)), (0.0, 255.0));
        assert_eq!(is(38.0, 42.0), 128.0, "half of one column and half of the next");
        assert_eq!(is(39.0, 42.0), 170.0);
        assert_eq!(is(400.0, 480.0), 255.0, "past the page's end its last goes on");
        assert!(Past::default().mean(0.0, 0.0, 20.0).is_none());
    }

    #[test]
    fn in_the_light_a_dark_page_only_tints_it() {
        // A real Mac's: a dark heading beside a sheet of 238 makes it (227,231,235).
        let past = page(|_, y| if y < 163.0 { 0x15_1E2A } else { 0xFF_FFFF });
        near(seen(&past, &side(0xFF_EEEEEE, false), 9.0, 130.0), [227, 231, 235], 4.0);
        // A white one changes nothing.
        let past = page(|_, _| 0xFF_FFFF);
        near(seen(&past, &side(0xFF_EEEEEE, false), 3.0, 420.0), [238, 238, 238], 1.0);
    }

    #[test]
    fn it_goes_out_before_the_other_end_and_waits_for_a_page() {
        let at = side(SHEET, true);
        near(seen(&page(|_, _| 0xFF_FFFF), &at, 230.0, 420.0), [37, 37, 37], 1.0);
        assert!(picture(&Past::default(), &at, &mut Vec::new(), &mut Vec::new()).is_none());
        let narrow = Side { wide: 3.0, ..at };
        assert!(picture(&page(|_, _| 0), &narrow, &mut Vec::new(), &mut Vec::new()).is_none());
    }

    /// What a frame of it costs as a page scrolls:
    /// `cargo test -p platform-windows --lib side_glow_cost -- --ignored --nocapture`
    #[test]
    #[ignore = "a measure"]
    fn side_glow_cost() {
        let past = page(|x, y| (x as u32) << 16 | (y as u32 & 0xFF));
        let (mut rows, mut out) = (Vec::new(), Vec::new());
        let begun = std::time::Instant::now();
        for n in 0..1000 {
            picture(&past, &Side { down: n as f32 * 0.1, tall: 1080.0, seen: 1028.0, ..side(SHEET, true) }, &mut rows, &mut out);
        }
        println!("{:?} a frame", begun.elapsed() / 1000);
    }
}
