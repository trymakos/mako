//! What is behind everything the window says: its picture at the top, going out into the window's
//! own colour, which has a little of the picture's.
//!
//! It is painted once and kept: a frame only copies it, however much moves over it.

use mako_ui::canvas::downscale_bitmap_exact;
use mako_ui::color::with_alpha;
use mako_ui::{Canvas, ClipRect, RectF};
use shell_core::IconBitmap;

use super::layout::{HERO, whole};

/// The colours of a picture, in so few squares that none of it is left but where each is.
const ACROSS: usize = 10;
const DOWN: usize = 16;
/// How far down those reach, in DIPs. Under that the last ones go on.
const REACH: f32 = 760.0;
/// Where the picture starts to go out and where nothing of it is left, as parts of its height.
const GOES: (f32, f32) = (0.46, 0.97);

/// The lightest a colour of the picture is on a dark window: a white page would leave it grey, and
/// what is written on it hard to read.
const LIGHTEST: f32 = 120.0;

type Colour = [f32; 3];

/// What there is at the top.
pub(super) enum Art<'a> {
    /// A picture that goes from side to side.
    Cover(&'a IconBitmap),
    /// One that is shown whole, on the window: a page, or what can be seen through.
    Sheet(&'a IconBitmap),
    /// An icon.
    Icon(&'a IconBitmap),
}

/// What it was painted for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Of {
    pub(super) width: usize,
    pub(super) scale: f32,
    pub(super) background: u32,
    pub(super) dark: bool,
    /// Which picture or icon, by when it came.
    pub(super) art: u32,
}

#[derive(Default)]
pub(super) struct Wash {
    of: Option<Of>,
    /// Row by row, from the top of all the window says down to as far as was ever asked for.
    dots: Vec<u32>,
    /// The one before, while the new one comes in over it.
    before: Vec<u32>,
    colours: Vec<Colour>,
    share: f32,
}

fn parts(dot: u32) -> Colour {
    [16u32, 8, 0].map(|shift| ((dot >> shift) & 0xFF) as f32)
}

fn dot(colour: Colour) -> u32 {
    let [r, g, b] = colour.map(|part| part.clamp(0.0, 255.0) as u32);
    0xFF00_0000 | r << 16 | g << 8 | b
}

/// How much of something is there between `from` and `to`, with no corner at either end.
fn ramp(from: f32, to: f32, at: f32) -> f32 {
    let t = ((at - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The four weights of a curve that goes smoothly by its points, `t` of the way between two.
fn weights(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [1.0 - 3.0 * t + 3.0 * t2 - t3, 4.0 - 6.0 * t2 + 3.0 * t3, 1.0 + 3.0 * t + 3.0 * t2 - 3.0 * t3, t3]
        .map(|weight| weight / 6.0)
}

/// Which four of `count` points are around `at`, 0 to 1, and how much each counts.
fn around(at: f32, count: usize) -> ([usize; 4], [f32; 4]) {
    let place = at.clamp(0.0, 1.0) * (count - 1) as f32;
    let first = place.floor();
    let near = |n: i32| (first as i32 + n - 1).clamp(0, count as i32 - 1) as usize;
    ([near(0), near(1), near(2), near(3)], weights(place - first))
}

/// The part of `picture` that covers `width` by `height`, kept in its middle.
fn cropped(picture: &IconBitmap, width: f32, height: f32) -> IconBitmap {
    let (w, h) = (picture.width as f32, picture.height as f32);
    let shown = (w / width).min(h / height);
    let (cw, ch) = ((width * shown).round().clamp(1.0, w) as usize, (height * shown).round().clamp(1.0, h) as usize);
    let (x, y) = ((picture.width as usize - cw) / 2, (picture.height as usize - ch) / 2);
    let rows = picture.bgra_premul.chunks_exact(picture.width as usize).skip(y).take(ch);
    IconBitmap::new(cw as u32, ch as u32, rows.flat_map(|row| &row[x..x + cw]).copied().collect())
}

/// The mean colour of what of `picture` can be seen, and nothing where none of it can.
fn mean<'a>(dots: impl Iterator<Item = &'a u32>) -> Option<Colour> {
    let (mut sum, mut seen) = ([0.0f32; 3], 0.0f32);
    for &one in dots {
        let colour = parts(one);
        (0..3).for_each(|n| sum[n] += colour[n]);
        seen += (one >> 24) as f32;
    }
    (seen > 0.0).then(|| sum.map(|part| part * 255.0 / seen))
}

fn light(colour: Colour) -> f32 {
    0.299 * colour[0] + 0.587 * colour[1] + 0.114 * colour[2]
}

/// Its colours as they are over the window, stronger than they were: so little is left of them.
fn colours_of(art: &Art<'_>) -> Vec<Colour> {
    let vivid = |colour: Colour| {
        let light = light(colour);
        colour.map(|part| (light + (part - light) * 1.5).clamp(0.0, 255.0))
    };
    let picture = match art {
        Art::Cover(picture) => cropped(picture, ACROSS as f32, DOWN as f32),
        Art::Sheet(picture) | Art::Icon(picture) => {
            // Of what is shown whole, one colour: a little lighter at the top than at the bottom.
            let colour = vivid(mean(picture.bgra_premul.iter()).unwrap_or([128.0; 3]));
            let row = |n: usize| {
                let shade = 1.12 - 0.36 * n as f32 / (DOWN - 1) as f32;
                std::iter::repeat_n(colour.map(|part| (part * shade).min(255.0)), ACROSS)
            };
            return (0..DOWN).flat_map(row).collect();
        }
    };
    let (w, h) = (picture.width as usize, picture.height as usize);
    let edge = |n: usize, of: usize, count: usize| n * of / count;
    let square = |n: usize| {
        let (x, y) = (n % ACROSS, n / ACROSS);
        let (x0, y0) = (edge(x, w, ACROSS).min(w - 1), edge(y, h, DOWN).min(h - 1));
        let (x1, y1) = (edge(x + 1, w, ACROSS).max(x0 + 1), edge(y + 1, h, DOWN).max(y0 + 1));
        // Some of them tell as much as all.
        let (step_x, step_y) = (((x1 - x0) / 12).max(1), ((y1 - y0) / 12).max(1));
        let rows = (y0..y1).step_by(step_y).map(|y| &picture.bgra_premul[y * w + x0..y * w + x1]);
        mean(rows.flat_map(|row| row.iter().step_by(step_x))).unwrap_or([128.0; 3])
    };
    let squares: Vec<Colour> = (0..ACROSS * DOWN).map(square).collect();
    // Each with those beside it, so that nothing of a shape is left.
    let soft = |n: usize| {
        let (x, y) = ((n % ACROSS) as i32, (n / ACROSS) as i32);
        let mut sum = [0.0f32; 3];
        for (dx, dy) in (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy))) {
            let at = |v: i32, most: usize| v.clamp(0, most as i32 - 1) as usize;
            let one = squares[at(y + dy, DOWN) * ACROSS + at(x + dx, ACROSS)];
            (0..3).for_each(|n| sum[n] += one[n] / 9.0);
        }
        vivid(sum)
    };
    (0..ACROSS * DOWN).map(soft).collect()
}

impl Wash {
    /// Whether it is what `of` wants, and reaches `tall` pixels down.
    pub(super) fn is(&self, of: Of, tall: usize) -> bool {
        self.of == Some(of) && self.dots.len() >= of.width * tall
    }

    /// Paints it for `of`, `tall` pixels down. The one before is kept to go out under it when
    /// `slowly`, where it has the same width.
    pub(super) fn paint(&mut self, of: Of, tall: usize, art: Option<Art<'_>>, slowly: bool) {
        if self.of == Some(of) {
            return self.go_on(of, tall);
        }
        let same = self.of.is_some_and(|was| was.width == of.width);
        self.before = if slowly && same { std::mem::take(&mut self.dots) } else { Vec::new() };
        self.dots.clear();
        self.of = Some(of);
        self.colours = art.as_ref().map(colours_of).unwrap_or_default();
        if of.dark {
            for colour in &mut self.colours {
                let less = (LIGHTEST / light(*colour).max(1.0)).min(1.0);
                *colour = colour.map(|part| part * less);
            }
        }
        let share = if of.dark { 0.36 } else { 0.24 };
        self.share = if matches!(art, Some(Art::Cover(_))) { share } else { share * 0.62 };
        self.go_on(of, tall);
        if let Some(art) = art {
            self.lay(of, &art);
        }
    }

    /// The rows from where it ends to `tall`.
    fn go_on(&mut self, of: Of, tall: usize) {
        let (width, from) = (of.width, self.dots.len() / of.width.max(1));
        let base = parts(of.background);
        if self.colours.is_empty() {
            return self.dots.resize(width * tall.max(from), of.background | 0xFF00_0000);
        }
        self.dots.reserve(width * tall.saturating_sub(from));
        // Across once for each row of squares, and then only down.
        let mut lines = vec![[0.0f32; 3]; width * DOWN];
        for (x, places) in (0..width).map(|x| (x, around(x as f32 / width as f32, ACROSS))) {
            for y in 0..DOWN {
                let line = &mut lines[y * width + x];
                for (at, weight) in places.0.into_iter().zip(places.1) {
                    let colour = self.colours[y * ACROSS + at];
                    (0..3).for_each(|n| line[n] += colour[n] * weight);
                }
            }
        }
        let keep = 1.0 - self.share;
        for y in from..tall {
            let (rows, by) = around(y as f32 / (REACH * of.scale), DOWN);
            let rows = rows.map(|row| &lines[row * width..][..width]);
            // Colours that change so slowly would show their steps; a grain finer than one hides them.
            let grain = [[0.0, 0.5, 0.125, 0.625], [0.75, 0.25, 0.875, 0.375], [0.1875, 0.6875, 0.0625, 0.5625], [0.9375, 0.4375, 0.8125, 0.3125]][y % 4];
            self.dots.extend((0..width).map(|x| {
                let mut colour = [0.0f32; 3];
                for n in 0..3 {
                    let told = rows[0][x][n] * by[0] + rows[1][x][n] * by[1] + rows[2][x][n] * by[2] + rows[3][x][n] * by[3];
                    colour[n] = base[n] * keep + told * self.share + grain[x % 4];
                }
                dot(colour)
            }));
        }
    }

    /// Puts the picture or the icon on it.
    fn lay(&mut self, of: Of, art: &Art<'_>) {
        let (s, width) = (of.scale, of.width);
        let hero = (whole(HERO, s) as usize).min(self.dots.len() / width);
        let mut canvas = Canvas::new(&mut self.dots, width, hero);
        let middle = (width as f32 * 0.5, HERO * 0.46 * s);
        let at = |w: f32, h: f32| RectF::new((middle.0 - w * 0.5).round(), (middle.1 - h * 0.5).round(), w, h);
        match art {
            Art::Cover(picture) => {
                let picture = cropped(picture, width as f32, hero as f32);
                let picture = downscale_bitmap_exact(&picture, width as u32, hero as u32);
                for (y, (line, over)) in
                    canvas.pixels.chunks_exact_mut(width).zip(picture.bgra_premul.chunks_exact(width)).enumerate()
                {
                    let part = 1.0 - ramp(GOES.0, GOES.1, (y as f32 + 0.5) / hero as f32);
                    lay_row(line, over, (part * 256.0) as u32);
                }
            }
            Art::Sheet(picture) => {
                let (w, h) = (picture.width.max(1) as f32, picture.height.max(1) as f32);
                // No larger than it is.
                let fits = (whole(280.0, s) / w).min(whole(140.0, s) / h).min(s);
                let (w, h) = ((w * fits).round().max(1.0), (h * fits).round().max(1.0));
                let rect = at(w, h);
                let small = downscale_bitmap_exact(picture, w as u32, h as u32);
                if small.bgra_premul.iter().all(|dot| dot >> 24 == 0xFF) {
                    canvas.drop_shadow(rect, 5.0 * s, 18.0 * s, 6.0 * s, 0x50_000000);
                    canvas.blit_bitmap_rounded(&small, rect, 5.0 * s, 1.0);
                } else {
                    canvas.blit_bitmap(&small, rect, 1.0);
                }
            }
            Art::Icon(icon) => {
                let side = whole(super::layout::ICON, s);
                let rect = at(side, side);
                // A light under it, wide and faint, lifts it off the window.
                let (cx, cy, reach) = (rect.center_x(), rect.bottom() - side * 0.12, side * 0.52);
                let shade = if of.dark { 0.34 } else { 0.16 };
                let area = RectF::new(cx - reach, cy - reach * 0.32, reach * 2.0, reach * 0.64);
                let area = ClipRect::from_rect_f(area).intersect(canvas.clip);
                for (x, y) in (area.y0..area.y1).flat_map(|y| (area.x0..area.x1).map(move |x| (x, y))) {
                    let far = ((x as f32 + 0.5 - cx) / reach).hypot((y as f32 + 0.5 - cy) / (reach * 0.32));
                    let part = (1.0 - far).max(0.0);
                    canvas.blend_pixel(x, y, with_alpha(0xFF00_0000, shade * part * part * (3.0 - 2.0 * part)));
                }
                canvas.blit_bitmap(icon, rect, 1.0);
            }
        }
    }

    /// The one before is no longer needed.
    pub(super) fn settled(&mut self) {
        self.before = Vec::new();
    }

    /// Copies it to what `canvas` may draw on, which is scrolled down by `scrolled`, with `came` of
    /// it over the one before.
    pub(super) fn show(&self, canvas: &mut Canvas<'_>, scrolled: usize, came: f32) {
        let clip = canvas.clip;
        let (x0, x1) = (clip.x0 as usize, clip.x1 as usize);
        let part = (came * 256.0) as u32;
        for y in clip.y0 as usize..clip.y1 as usize {
            let Some(row) = self.row(&self.dots, scrolled + y) else { continue };
            let line = &mut canvas.pixels[y * canvas.width + x0..y * canvas.width + x1];
            match self.row(&self.before, scrolled + y).filter(|_| part < 256) {
                Some(before) => {
                    line.copy_from_slice(&before[x0..x1]);
                    lay_row(line, &row[x0..x1], part);
                }
                None => line.copy_from_slice(&row[x0..x1]),
            }
        }
    }

    fn row<'a>(&self, dots: &'a [u32], y: usize) -> Option<&'a [u32]> {
        let width = self.of?.width;
        // What is under its end is as its end is.
        let y = y.min((dots.len() / width).checked_sub(1)?);
        dots.get(y * width..(y + 1) * width)
    }

    /// Has what is on `canvas` go out into it towards an edge of `area`: as `much` as there, and
    /// nothing at the other.
    pub(super) fn veil(&self, canvas: &mut Canvas<'_>, area: RectF, scrolled: usize, much: f32, at_top: bool) {
        let clip = ClipRect::from_rect_f(area).intersect(canvas.clip);
        if clip.is_empty() {
            return;
        }
        let (x0, x1) = (clip.x0 as usize, clip.x1 as usize);
        for y in clip.y0..clip.y1 {
            let down = (y as f32 + 0.5 - area.y) / area.height;
            let part = ramp(0.0, 0.8, if at_top { 1.0 - down } else { down }) * much;
            let Some(row) = self.row(&self.dots, scrolled + y as usize) else { continue };
            let line = &mut canvas.pixels[y as usize * canvas.width + x0..y as usize * canvas.width + x1];
            lay_row(line, &row[x0..x1], (part * 256.0) as u32);
        }
    }
}

/// Lays `over` on `line`, with `part` of 256 of it.
fn lay_row(line: &mut [u32], over: &[u32], part: u32) {
    // Two of its four parts at a time.
    let less = |dot: u32, by: u32| {
        ((((dot & 0x00FF_00FF) * by) >> 8) & 0x00FF_00FF) | ((((dot >> 8) & 0x00FF_00FF) * by) & 0xFF00_FF00)
    };
    for (under, &over) in line.iter_mut().zip(over) {
        let over = if part >= 256 { over } else { less(over, part) };
        let alpha = over >> 24;
        // What is lost in the rounding may not let the desktop through.
        let solid = if *under >> 24 == 0xFF { 0xFF00_0000 } else { 0 };
        *under = if alpha == 0xFF { over } else { (over + less(*under, 256 - alpha - (alpha >> 7))) | solid };
    }
}

/// Lays `picture` on `canvas` from `at` on, with `part` of it.
pub(super) fn lay(canvas: &mut Canvas<'_>, picture: &IconBitmap, at: (i32, i32), part: f32) {
    let (w, h, part) = (picture.width as i32, picture.height as i32, (part.clamp(0.0, 1.0) * 256.0) as u32);
    let area = ClipRect { x0: at.0, y0: at.1, x1: at.0 + w, y1: at.1 + h }.intersect(canvas.clip);
    if part == 0 || area.is_empty() {
        return;
    }
    let (from, long) = ((area.x0 - at.0) as usize, (area.x1 - area.x0) as usize);
    for y in area.y0..area.y1 {
        let row = &picture.bgra_premul[((y - at.1) * w) as usize + from..][..long];
        lay_row(&mut canvas.pixels[y as usize * canvas.width + area.x0 as usize..][..long], row, part);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(art: u32) -> Of {
        Of { width: 100, scale: 1.0, background: 0xFF1C_1C1E, dark: true, art }
    }

    fn picture(colour: u32) -> IconBitmap {
        IconBitmap::new(300, 200, vec![colour; 300 * 200])
    }

    #[test]
    fn the_picture_is_whole_at_the_top_and_gone_under_it_where_its_colour_is_left() {
        let (red, mut wash) = (picture(0xFFE0_2020), Wash::default());
        wash.paint(of(1), 600, Some(Art::Cover(&red)), false);
        let at = |y: usize| wash.dots[y * 100 + 50];
        assert_eq!(at(10), 0xFFE0_2020);
        let [r, g, b] = parts(at(400));
        assert!(r > g + 20.0 && r < 140.0 && (g - b).abs() < 6.0, "a little of it: {r} {g} {b}");
        assert!(wash.dots.iter().all(|dot| dot >> 24 == 0xFF), "nothing of the window can be seen through");
        // Where it goes out, no row is far from the one over it.
        let steps = (1..600).map(|y| (parts(at(y))[0] - parts(at(y - 1))[0]).abs());
        assert!(steps.fold(0.0, f32::max) < 4.0);
    }

    #[test]
    fn a_white_picture_leaves_a_dark_window_dark_and_a_black_one_a_light_window_light() {
        for (colour, dark, background) in [(0xFFFF_FFFF, true, 0xFF1C_1C1E), (0xFF00_0000, false, 0xFFF5_F5F7)] {
            let (picture, mut wash) = (picture(colour), Wash::default());
            wash.paint(Of { dark, background, ..of(1) }, 600, Some(Art::Cover(&picture)), false);
            let seen = light(parts(wash.dots[500 * 100 + 50]));
            assert!(if dark { seen < 72.0 } else { seen > 170.0 }, "{seen}, dark: {dark}");
        }
    }

    #[test]
    fn it_is_painted_once_and_only_goes_on_where_more_is_asked_for() {
        let (blue, mut wash) = (picture(0xFF20_60E0), Wash::default());
        wash.paint(of(1), 400, Some(Art::Cover(&blue)), false);
        assert!(wash.is(of(1), 400) && !wash.is(of(1), 500) && !wash.is(of(2), 400));
        let first = wash.dots.clone();
        wash.paint(of(1), 500, Some(Art::Cover(&blue)), false);
        assert_eq!((wash.dots.len(), &wash.dots[..first.len()]), (500 * 100, first.as_slice()));
        let mut whole = Wash::default();
        whole.paint(of(1), 500, Some(Art::Cover(&blue)), false);
        assert!(whole.dots == wash.dots, "in two goes it is the same");
    }

    #[test]
    fn one_picture_comes_in_over_the_one_before() {
        let (one, two, mut wash) = (picture(0xFF00_0000), picture(0xFFFF_FFFF), Wash::default());
        wash.paint(of(1), 300, Some(Art::Cover(&one)), true);
        wash.paint(of(2), 300, Some(Art::Cover(&two)), true);
        let shown = |wash: &Wash, came: f32| {
            let mut dots = vec![0u32; 100 * 300];
            wash.show(&mut Canvas::new(&mut dots, 100, 300), 0, came);
            parts(dots[5 * 100 + 5])[0]
        };
        assert_eq!((shown(&wash, 0.0), shown(&wash, 1.0)), (0.0, 255.0));
        assert!((shown(&wash, 0.5) - 127.0).abs() < 3.0);
        wash.settled();
        assert_eq!(shown(&wash, 0.5), 255.0);
    }

    #[test]
    fn what_is_seen_through_is_laid_as_it_is() {
        let mut line = [0xFF00_0000u32; 3];
        lay_row(&mut line, &[0, 0x8080_8080, 0xFFFF_FFFF], 256);
        assert_eq!((line[0], line[2]), (0xFF00_0000, 0xFFFF_FFFF));
        assert!((0x7E..=0x82).contains(&(line[1] & 0xFF)) && line[1] >> 24 >= 0xFE, "{:X}", line[1]);
        let mut line = [0xFFFF_FFFFu32; 2];
        lay_row(&mut line, &[0xFF00_0000; 2], 0);
        assert_eq!(line, [0xFFFF_FFFF; 2], "none of it changes nothing");
    }
}
