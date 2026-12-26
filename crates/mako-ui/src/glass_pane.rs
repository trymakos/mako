//! A pane of glass for what hangs over things that move.
//!
//! It looks like [`glass_panel`](crate::glass_surface::glass_panel) with its shadow and its rim, at a
//! fraction of the cost. What is under it is blurred from fewer and larger pixels, which a blur this
//! wide does not tell apart. What its shape alone says (how each pixel of its edge bends what is under
//! it, its shadow, its rim) is worked out once, for as long as the pane has the same size and look.

use shell_core::GlassProfile;

use crate::canvas::{Canvas, ClipRect};
use crate::color::straight_to_premul;
use crate::geom::RectF;
use crate::glass_surface::{bevel_of, box_blur, frost_radius, glass_margin, toned};
use crate::sdf::rounded_rect_sdf;

/// How a pane looks, whatever is under it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaneLook {
    pub radius: f32,
    pub scale: f32,
    pub glass: GlassProfile,
    pub tint: u32,
    /// The wide shadow it casts, and the thin one along its edge.
    pub shadows: (u32, u32),
    /// The light along its edge, at the top and at the bottom.
    pub rim: (u32, u32),
}

/// A pixel near the edge: what it shows is not what is right under it.
struct Bend {
    x: u32,
    /// The point under the pane it shows, from the pane's corner.
    from: [f32; 2],
    /// How much light the edge catches there.
    light: f32,
    /// How much of the pixel is in the pane.
    part: f32,
    /// The rim over it, premultiplied.
    rim: u32,
    /// The cell up and to the left of that point, and how far it is to the ones after it, of 256.
    cell: usize,
    away: [i32; 2],
}

/// A row of the pane: the run that is only tinted, and which of the bends are in it.
#[derive(Clone, Default)]
struct Row {
    plain: std::ops::Range<usize>,
    bends: std::ops::Range<usize>,
}

/// The cells under a pane: how many pixels a side each has, how many there are, and where the pane's
/// corner is from the first one's.
#[derive(Clone, Copy, PartialEq)]
struct Cells {
    side: usize,
    count: [usize; 2],
    start: [i32; 2],
}

impl Cells {
    /// The cell whose middle is the last one before `at` of the pane along `axis`, and how far `at` is
    /// from there to the next one, of 256.
    fn place(&self, at: f32, axis: usize) -> (usize, i32) {
        let last = self.count[axis] - 1;
        let at = ((at + self.start[axis] as f32) / self.side as f32 - 0.5).clamp(0.0, last as f32);
        let cell = (at as usize).min(last.saturating_sub(1));
        (cell, ((at - cell as f32) * 256.0) as i32)
    }
}

/// What the shape of a pane alone says.
struct Shape {
    /// Its rectangle, from the first pixel it touches.
    rect: RectF,
    look: PaneLook,
    size: (usize, usize),
    rows: Vec<Row>,
    bends: Vec<Bend>,
    /// Which cells the bends were last placed in, and where in them each column is.
    placed: Option<Cells>,
    across: Vec<(u32, i32)>,
    /// Its shadow, premultiplied, with `reach` of it around the pane.
    shadow: Vec<u32>,
    reach: usize,
}

/// A pane as it was last drawn whole.
struct Kept {
    region: ClipRect,
    frame: (usize, usize),
    dots: Vec<u32>,
}

/// See the module.
#[derive(Default)]
pub struct GlassPane {
    shape: Option<Shape>,
    kept: Option<Kept>,
    sums: Vec<[u32; 2]>,
    cells: Vec<[f32; 4]>,
    /// The cells blurred and tinted, and a row of the pane between two rows of them.
    tinted: Vec<Fine>,
    line: Vec<Fine>,
}

/// A colour with twelve bits more than are shown of each of its parts, from the alpha down.
type Fine = [i32; 4];

fn channels(dot: u32) -> [f32; 4] {
    [24u32, 16, 8, 0].map(|shift| ((dot >> shift) & 0xFF) as f32)
}

fn fine(channels: [f32; 4]) -> Fine {
    channels.map(|part| (part * 4096.0) as i32 + 0x800)
}

#[inline]
fn dot([a, r, g, b]: Fine) -> u32 {
    (a as u32) << 12 & 0xFF00_0000 | (r as u32) << 4 & 0x00FF_0000 | (g as u32) >> 4 & 0xFF00 | (b as u32) >> 12
}

/// `part` of 256 of the way from one colour to another.
#[inline]
fn mix(from: Fine, to: Fine, part: i32) -> Fine {
    std::array::from_fn(|n| from[n] + (((to[n] - from[n]) * part) >> 8))
}

/// `over`, premultiplied, on `under`.
#[inline]
fn laid(under: u32, over: u32) -> u32 {
    let left = 256 - (over >> 24) - (over >> 31);
    let less = ((((under & 0x00FF_00FF) * left) >> 8) & 0x00FF_00FF) | ((((under >> 8) & 0x00FF_00FF) * left) & 0xFF00_FF00);
    // What is lost in the rounding may not let through what is behind something solid.
    (over + less) | if under >> 24 == 0xFF { 0xFF00_0000 } else { 0 }
}

impl Shape {
    fn of(rect: RectF, look: PaneLook) -> Self {
        let s = look.scale;
        let size = (rect.right().ceil() as usize, rect.bottom().ceil() as usize);
        let (spread, drop) = (22.0 * s, 7.0 * s);
        let reach = (spread + drop).ceil() as usize + 1;
        let wide = size.0 + reach * 2;
        let mut shadow = vec![0u32; wide * (size.1 + reach * 2)];
        let inside = RectF::new(rect.x + reach as f32, rect.y + reach as f32, rect.width, rect.height);
        let mut canvas = Canvas::new(&mut shadow, wide, size.1 + reach * 2);
        canvas.drop_shadow(inside, look.radius, spread, drop, look.shadows.0);
        canvas.draw_rounded_shadow(inside, look.radius, 4.0 * s, s, look.shadows.1);
        let mut rim = vec![0u32; size.0 * size.1];
        Canvas::new(&mut rim, size.0, size.1).stroke_rounded_rect_specular(rect, look.radius, look.rim.0, look.rim.1);

        let bevel = bevel_of(look.radius, s, look.glass);
        let pull = bevel * 0.85 * look.glass.refraction_strength.clamp(0.0, 2.0);
        let shine = 70.0 * look.glass.rim_light_intensity.clamp(0.0, 2.0);
        let (mut rows, mut bends) = (Vec::with_capacity(size.1), Vec::new());
        for y in 0..size.1 {
            let (first, mut plain) = (bends.len(), 0..0);
            for x in 0..size.0 {
                let (px, py, rim) = (x as f32 + 0.5, y as f32 + 0.5, rim[y * size.0 + x]);
                let (d, nx, ny) = rounded_rect_sdf(px, py, rect, look.radius);
                let part = (0.5 - d).clamp(0.0, 1.0);
                if d <= -bevel && rim == 0 {
                    plain = if plain.is_empty() { x..x + 1 } else { plain.start..x + 1 };
                } else if part > 0.0 || rim != 0 {
                    let edge = (1.0 + d / bevel).clamp(0.0, 1.0);
                    let shift = edge * edge * pull;
                    // Light from the upper left catches the bevel; the far side gets a faint glint.
                    let light = (-0.55 * nx - 0.83 * ny).max(0.0) + (0.55 * nx + 0.83 * ny).max(0.0) * 0.35;
                    let from = [px + nx * shift, py + ny * shift];
                    bends.push(Bend { x: x as u32, from, light: light * edge.powi(3) * shine / 255.0, part, rim, cell: 0, away: [0; 2] });
                }
            }
            rows.push(Row { plain, bends: first..bends.len() });
        }
        Self { rect, look, size, rows, bends, placed: None, across: Vec::new(), shadow, reach }
    }

    /// Finds where in `cells` each of the bends is, once for as long as those are the same.
    fn place(&mut self, cells: Cells) {
        if self.placed != Some(cells) {
            self.placed = Some(cells);
            let column = |x: usize| cells.place(x as f32 + 0.5, 0);
            self.across = (0..self.size.0).map(column).map(|(cell, gone)| (cell as u32, gone)).collect();
            for bend in &mut self.bends {
                let ((x, right), (y, down)) = (cells.place(bend.from[0], 0), cells.place(bend.from[1], 1));
                (bend.cell, bend.away) = (y * cells.count[0] + x, [right, down]);
            }
        }
    }

    /// Lays the shadow around the pane, whose first pixel is at `at`.
    fn cast(&self, canvas: &mut Canvas<'_>, at: (i32, i32)) {
        let (reach, wide) = (self.reach as i32, self.size.0 + self.reach * 2);
        let (left, top) = (at.0 - reach, at.1 - reach);
        let area = ClipRect { x0: left, y0: top, x1: left + wide as i32, y1: top + (self.shadow.len() / wide) as i32 };
        let area = area.intersect(canvas.clip).intersect(ClipRect::from_size(canvas.width, canvas.height));
        if area.is_empty() {
            return;
        }
        let long = (area.x1 - area.x0) as usize;
        for y in area.y0..area.y1 {
            let from = &self.shadow[(y - top) as usize * wide + (area.x0 - left) as usize..][..long];
            let line = &mut canvas.pixels[y as usize * canvas.width + area.x0 as usize..][..long];
            for (under, &over) in line.iter_mut().zip(from) {
                *under = laid(*under, over);
            }
        }
    }
}

impl GlassPane {
    /// Draws the pane over `rect` of `canvas`, from what is there. When the whole of it may be drawn
    /// on, it is kept, and a part of it is copied from there from then on: what is under it must be
    /// the same then.
    pub fn draw(&mut self, canvas: &mut Canvas<'_>, rect: RectF, look: PaneLook) {
        let region = ClipRect::from_rect_f(rect);
        let inside = RectF::new(rect.x - region.x0 as f32, rect.y - region.y0 as f32, rect.width, rect.height);
        let mut shape = match self.shape.take() {
            Some(shape) if shape.rect == inside && shape.look == look => shape,
            _ => {
                self.kept = None;
                Shape::of(inside, look)
            }
        };
        shape.cast(canvas, (region.x0, region.y0));
        self.lay(canvas, &mut shape, region);
        self.shape = Some(shape);
    }

    fn lay(&mut self, canvas: &mut Canvas<'_>, shape: &mut Shape, region: ClipRect) {
        let frame = (canvas.width, canvas.height);
        let part = canvas.clip.intersect(region).intersect(ClipRect::from_size(frame.0, frame.1));
        if part.is_empty() {
            return;
        }
        let (wide, long) = ((region.x1 - region.x0) as usize, (part.x1 - part.x0) as usize);
        let kept_at = |y: i32| (y - region.y0) as usize * wide + (part.x0 - region.x0) as usize;
        if part != region
            && let Some(kept) = self.kept.as_ref().filter(|kept| kept.region == region && kept.frame == frame)
        {
            for y in part.y0..part.y1 {
                let to = y as usize * canvas.width + part.x0 as usize;
                canvas.pixels[to..to + long].copy_from_slice(&kept.dots[kept_at(y)..][..long]);
            }
            return;
        }
        self.frost(canvas, shape, region, part);
        let mut dots = self.kept.take().map(|kept| kept.dots).unwrap_or_default();
        if part == region {
            dots.clear();
            for y in region.y0..region.y1 {
                dots.extend_from_slice(&canvas.pixels[y as usize * canvas.width + region.x0 as usize..][..wide]);
            }
            self.kept = Some(Kept { region, frame, dots });
        }
    }

    /// Draws `part` of the pane at `region` from what is under it.
    fn frost(&mut self, canvas: &mut Canvas<'_>, shape: &mut Shape, region: ClipRect, part: ClipRect) {
        let (look, s) = (shape.look, shape.look.scale);
        let blur = frost_radius(s, look.glass);
        let margin = glass_margin(look.radius, s, look.glass);
        let window = ClipRect { x0: part.x0 - margin, y0: part.y0 - margin, x1: part.x1 + margin, y1: part.y1 + margin };
        let window = window.intersect(canvas.clip).intersect(ClipRect::from_size(canvas.width, canvas.height));
        // Cells of `n` pixels a side, as many as the blur still has some to go by.
        let n = ((2 * blur + 1) / 5).clamp(1, 4) as usize;
        let count = [(window.x0, window.x1), (window.y0, window.y1)].map(|(from, to)| ((to - from) as usize).div_ceil(n));
        let cells = Cells { side: n, count, start: [region.x0 - window.x0, region.y0 - window.y0] };
        shape.place(cells);
        let [w, h] = count;
        match n {
            1 => self.gather::<1>(canvas, window, w),
            2 => self.gather::<2>(canvas, window, w),
            3 => self.gather::<3>(canvas, window, w),
            _ => self.gather::<4>(canvas, window, w),
        }
        let around = (((2 * blur + 1) as f32 / n as f32 - 1.0) * 0.5).round().max(1.0) as usize;
        for across in [true, false, true, false] {
            box_blur(&mut self.cells, w, h, around, across);
        }
        let tint = toned(look.tint, look.glass);
        let (keep, tint) = (1.0 - (tint >> 24) as f32 / 255.0, channels(straight_to_premul(tint)));
        self.tinted.clear();
        self.tinted.extend(self.cells.iter().map(|cell| fine(std::array::from_fn(|c| cell[c] * keep + tint[c]))));
        let (beside, below) = (usize::from(w > 1), if h > 1 { w } else { 0 });
        // The columns of the pane that are drawn: it may start to the left of the window.
        let (first, long) = ((part.x0 - region.x0) as usize, (part.x1 - part.x0) as usize);
        for y in part.y0..part.y1 {
            let row = &shape.rows[(y - region.y0) as usize];
            let line = &mut canvas.pixels[y as usize * canvas.width + part.x0 as usize..][..long];
            let plain = row.plain.start.max(first)..row.plain.end.min(first + long);
            if !plain.is_empty() {
                let (up, down) = cells.place((y - region.y0) as f32 + 0.5, 1);
                let rows = self.tinted[up * w..][..w].iter().zip(&self.tinted[up * w + below..][..w]);
                self.line.clear();
                self.line.extend(rows.map(|(over, under)| mix(*over, *under, down)));
                for (out, &(cell, gone)) in line[plain.start - first..].iter_mut().zip(&shape.across[plain]) {
                    let cell = cell as usize;
                    *out = dot(mix(self.line[cell], self.line[cell + beside], gone));
                }
            }
            for bend in &shape.bends[row.bends.clone()] {
                let Some(out) = (bend.x as usize).checked_sub(first).and_then(|x| line.get_mut(x)) else { continue };
                let two = |cell: usize| mix(self.tinted[cell], self.tinted[cell + beside], bend.away[0]);
                let [alpha, colour @ ..] = mix(two(bend.cell), two(bend.cell + below), bend.away[1]);
                let lit = (bend.light * alpha as f32) as i32;
                let [r, g, b] = colour.map(|part| (part + lit).min(alpha));
                let mut glass = [alpha, r, g, b];
                if bend.part < 1.0 {
                    glass = mix(fine(channels(*out)), glass, (bend.part * 256.0) as i32);
                }
                *out = laid(dot(glass), bend.rim);
            }
        }
    }

    /// The mean colour of each cell of `N` pixels a side of `window`, `w` cells across.
    fn gather<const N: usize>(&mut self, canvas: &Canvas<'_>, window: ClipRect, w: usize) {
        let (Self { cells, sums, .. }, wide) = (self, (window.x1 - window.x0) as usize);
        cells.clear();
        let last = wide - (w - 1) * N;
        for top in (window.y0..window.y1).step_by(N) {
            let end = (top + N as i32).min(window.y1);
            sums.clear();
            sums.resize(w, [0; 2]);
            for y in top..end {
                let line = &canvas.pixels[y as usize * canvas.width + window.x0 as usize..][..wide];
                // Two of the four parts at a time: sixteen of them do not fill their room.
                let add = |sum: &mut [u32; 2], dot: u32| {
                    sum[0] += dot >> 8 & 0x00FF_00FF;
                    sum[1] += dot & 0x00FF_00FF;
                };
                let (whole, rest) = line.as_chunks::<N>();
                for (sum, dots) in sums.iter_mut().zip(whole) {
                    dots.iter().for_each(|dot| add(sum, *dot));
                }
                rest.iter().for_each(|dot| add(&mut sums[w - 1], *dot));
            }
            let mean = |[ag, rb]: [u32; 2], across: usize| {
                let one = 1.0 / ((end - top) as usize * across) as f32;
                [ag >> 16, rb >> 16, ag & 0xFFFF, rb & 0xFFFF].map(|sum| sum as i32 as f32 * one)
            };
            cells.extend(sums.iter().map(|sum| mean(*sum, N)));
            if last < N && let Some(cell) = cells.last_mut() {
                *cell = mean(sums[w - 1], last);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glass_surface::{glass_panel, glass_rim};

    const SIZE: (usize, usize) = (240, 120);

    fn look(scale: f32) -> PaneLook {
        let glass = GlassProfile { blur_radius: Some(2.6), ..GlassProfile::default() };
        let (shadows, rim) = ((0x5600_0000, 0x3000_0000), (0x50FF_FFFF, 0x18FF_FFFF));
        PaneLook { radius: 17.0 * scale, scale, glass, tint: 0x9A2A_2C32, shadows, rim }
    }

    /// Colours that change slowly, with words going by from `down` on.
    fn page(size: (usize, usize), down: usize) -> Vec<u32> {
        let at = |n: usize| {
            let (x, y) = (n % size.0, n / size.0 + down);
            let word = y / 9 % 2 == 0 && (x / 2 * 31 + y / 9 * 7) % 5 < 2;
            if word { 0xFFE8_E8E8 } else { 0xFF1E_2832 + ((y as u32 / 6) << 16) + (x as u32 / 12) }
        };
        (0..size.0 * size.1).map(at).collect()
    }

    fn apart(a: &[u32], b: &[u32]) -> u32 {
        let far = |(a, b): (&u32, &u32)| (0..4).map(|n| (a >> (n * 8) & 0xFF).abs_diff(b >> (n * 8) & 0xFF)).max();
        a.iter().zip(b).filter_map(far).max().unwrap_or_default()
    }

    #[test]
    fn it_looks_as_the_glass_of_everything_else() {
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            let size = ((SIZE.0 as f32 * s) as usize, (SIZE.1 as f32 * s) as usize);
            let (rect, look) = (RectF::new((14.0 * s).round(), (50.0 * s).round(), (210.0 * s).round(), 34.0 * s), look(s));
            let (mut was, mut is) = (page(size, 0), page(size, 0));
            let mut canvas = Canvas::new(&mut was, size.0, size.1);
            canvas.drop_shadow(rect, look.radius, 22.0 * s, 7.0 * s, look.shadows.0);
            canvas.draw_rounded_shadow(rect, look.radius, 4.0 * s, s, look.shadows.1);
            glass_panel(&mut canvas, rect, look.radius, s, look.glass, look.tint);
            glass_rim(&mut canvas, rect, look.radius, look.rim.0, look.rim.1);
            GlassPane::default().draw(&mut Canvas::new(&mut is, size.0, size.1), rect, look);
            assert!(apart(&was, &is) <= 5, "at {s}: {} apart", apart(&was, &is));
            assert!(is.iter().all(|dot| dot >> 24 == 0xFF), "nothing behind the window can be seen");
        }
    }

    #[test]
    fn it_is_the_same_wherever_it_was_before_and_a_part_of_it_as_the_whole() {
        let (look, mut pane) = (look(1.0), GlassPane::default());
        for (n, y) in [50.0f32, 61.0, 40.0, 78.0, 20.0].into_iter().enumerate() {
            let rect = RectF::new(14.0, y, 210.0, 34.0);
            let (mut one, mut other) = (page(SIZE, n), page(SIZE, n));
            pane.draw(&mut Canvas::new(&mut one, SIZE.0, SIZE.1), rect, look);
            GlassPane::default().draw(&mut Canvas::new(&mut other, SIZE.0, SIZE.1), rect, look);
            assert!(one == other, "at {y}");
            // Where it does not reach, nothing is drawn.
            let far = ClipRect { x0: 236, y0: 0, x1: SIZE.0 as i32, y1: 4 };
            pane.draw(&mut Canvas::new(&mut one, SIZE.0, SIZE.1).with_clip(far), RectF::new(14.0, y, 60.0, 34.0), look);
            pane.draw(&mut Canvas::new(&mut one, SIZE.0, SIZE.1), RectF::new(14.0, -300.0, 210.0, 34.0), look);
            assert!(one == other, "out of reach of {y}");
            one = page(SIZE, n);
            pane.draw(&mut Canvas::new(&mut one, SIZE.0, SIZE.1), rect, look);
            // A light went over a part of it.
            let part = ClipRect { x0: 60, y0: y as i32 + 1, x1: 130, y1: y as i32 + 30 };
            let mut canvas = Canvas::new(&mut one, SIZE.0, SIZE.1);
            canvas.with_clip(part).fill_rect(rect, 0xFFFF_0000);
            pane.draw(&mut canvas.with_clip(part), rect, look);
            assert!(one == other, "a part of it at {y}");
        }
        // Of another size, or half out of the window, it is made anew.
        for rect in [RectF::new(20.0, 50.0, 180.0, 34.0), RectF::new(20.0, 100.0, 180.0, 34.0), RectF::new(-9.0, 9.0, 80.0, 34.0)] {
            let (mut one, mut other) = (page(SIZE, 0), page(SIZE, 0));
            pane.draw(&mut Canvas::new(&mut one, SIZE.0, SIZE.1), rect, look);
            GlassPane::default().draw(&mut Canvas::new(&mut other, SIZE.0, SIZE.1), rect, look);
            assert!(one == other && one != page(SIZE, 0), "at {rect:?}");
        }
    }
}
