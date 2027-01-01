//! What the page that passes under the toolbar adds to it: two small pictures for the compositor
//! ([`Wash`](crate::comp_backdrop::Wash)), one of the bar and one of the glass on it. The toolbar
//! itself is drawn once over its flat colour and stays as it is while a page scrolls, which costs
//! next to nothing; drawn again with each frame it took all of the window's time.

use mako_ui::canvas::Canvas;
use mako_ui::geom::RectF;

use super::glass::{Lens, UnderBackdrop, squircle_radius};
use super::under_bar::NOTHING;

/// Something of the toolbar, in pixels of the window, that does not take what passes under it as the
/// bar does: glass bends and tints it in its own way, and the rest (the marbles, a coloured capsule)
/// stays as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shape {
    pub rect: RectF,
    pub glass: bool,
}

impl Shape {
    pub(super) fn glass(rect: RectF) -> Self {
        Self { rect, glass: true }
    }

    pub(super) fn still(rect: RectF) -> Self {
        Self { rect, glass: false }
    }
}

pub(super) const NOTHING_AT_ALL: u32 = 0xFF00_0000 | NOTHING << 16 | NOTHING << 8 | NOTHING;

pub(super) fn parts(colour: u32) -> [f32; 3] {
    [16, 8, 0].map(|at| (colour >> at & 0xFF) as f32)
}

/// What makes `from` be `to` in the compositor: in light what is there times something, in `dark` more
/// of what is left up to white. So what is written on it, dark or light, keeps its colour.
pub(super) fn change(from: [f32; 3], to: [f32; 3], dark: bool) -> u32 {
    (0..3).fold(0xFF, |all, c| {
        let much = if dark { (to[c] - from[c]) / (255.0 - from[c]).max(1.0) } else { to[c] / from[c].max(1.0) - 1.0 };
        all << 8 | (NOTHING as f32 + much * 255.0).round().clamp(0.0, 255.0) as u32
    })
}

/// The colour between `a` and `b`.
fn half_way(a: u32, b: u32) -> u32 {
    (a & b) + (((a ^ b) & 0xFEFE_FEFE) >> 1)
}

/// What `there` makes of a bar of `colour`, into `out`: a cell more on each side than `there` has, for
/// its edges to be stretched without what is past them. Its columns and rows.
pub(super) fn bar(there: &UnderBackdrop, colour: u32, dark: bool, out: &mut Vec<u32>) -> (usize, usize) {
    let (cols, rows) = (there.cols, there.rows);
    let own = parts(colour);
    out.clear();
    for row in std::iter::once(0).chain(0..rows).chain(std::iter::once(rows.saturating_sub(1))) {
        let from = out.len();
        out.push(0);
        // Many a cell is as the one before it.
        let mut last = (0, NOTHING_AT_ALL);
        out.extend(there.blur10[row * cols..][..cols].iter().map(|&cell| {
            if cell != last.0 {
                last = (cell, change(own, parts(cell), dark));
            }
            last.1
        }));
        out[from] = out[from + 1];
        out.push(out[out.len() - 1]);
    }
    (cols + 2, rows + 2)
}

/// What `there` makes of the glass of `shapes` over a bar of `colour`, into `out`: the cells of [`bar`],
/// each cut in two across its height, for the glass changes more from its edge in than along it.
pub(super) fn glass(there: &UnderBackdrop, colour: u32, dark: bool, shapes: &[Shape], s: f32, out: &mut Vec<u32>) {
    let (across, down) = (there.cols + 2, (there.rows + 2) * 2);
    out.clear();
    out.resize(across * down, NOTHING_AT_ALL);
    if there.cols == 0 || there.rows == 0 || there.width <= 0.0 || there.height <= 0.0 {
        return;
    }
    let own = parts(colour);
    let (wide, tall) = (there.width / there.cols as f32, there.height / (there.rows * 2) as f32);
    let (left, top) = (there.x - wide, there.y - tall * 2.0);
    // The cells whose middles are in it, and one more on each side.
    let within = |from: f32, to: f32, start: f32, step: f32, most: usize| {
        let first = ((from - start) / step - 0.5).ceil() - 1.0;
        let last = ((to - start) / step - 0.5).floor() + 1.0;
        first.max(0.0) as usize..(last.max(-1.0) + 1.0).min(most as f32) as usize
    };
    for rect in shapes.iter().filter(|shape| shape.glass && shape.rect.width > 0.0).map(|shape| shape.rect) {
        let lens = Lens::new(there, rect, squircle_radius(rect), dark, s);
        let middle = |col: usize| left + (col as f32 + 0.5) * wide;
        let cols = within(rect.x, rect.right(), left, wide, across);
        for row in within(rect.y, rect.bottom(), top, tall, down) {
            let line = &mut out[row * across..][..across];
            let cell = |col: usize| {
                let at = (middle(col), top + (row as f32 + 0.5) * tall);
                let edge = lens.edge(at);
                // In dark the light at the edge is drawn already, and stays.
                let lit = if dark { 0.0 } else { lens.rim(edge) };
                let with_light = |face: [f32; 3]| face.map(|c| (c + lit).min(255.0));
                change(with_light(lens.over(own, edge.0)), with_light(lens.face(at, edge)), dark)
            };
            let mut col = cols.start;
            let mut is = if col < cols.end { cell(col) } else { NOTHING_AT_ALL };
            while col < cols.end {
                line[col] = is;
                // Along its sides what is blurred this much changes little from one cell to the next:
                // every other one is had from the two beside it.
                if col + 2 < cols.end && lens.is_straight(middle(col)) && lens.is_straight(middle(col + 2)) {
                    let next = cell(col + 2);
                    line[col + 1] = half_way(is, next);
                    (col, is) = (col + 2, next);
                } else {
                    col += 1;
                    if col < cols.end {
                        is = cell(col);
                    }
                }
            }
        }
    }
}

/// Where `shapes` are, into `out`: white as much as each of `width` by `height` pixels is of one.
pub(super) fn mask(shapes: &[Shape], (width, height): (usize, usize), out: &mut Vec<u32>) {
    out.clear();
    out.resize(width * height, 0);
    let mut canvas = Canvas::new(out, width, height);
    for shape in shapes {
        super::tab_bar::pill(&mut canvas, shape.rect, 0xFF_FFFFFF);
    }
}

/// What the compositor makes of `drawn`: `added` and, where `mask` is, `inside`, stretched over it.
#[cfg(test)]
pub(super) fn composed(drawn: &[u32], (w, h): (usize, usize), there: &UnderBackdrop, dark: bool, [added, inside, mask]: [&[u32]; 3]) -> Vec<u32> {
    let (across, down) = (there.cols + 2, there.rows + 2);
    let cell = there.width / there.cols as f32;
    let sample = |cells: &[u32], down: usize, tall: f32, x: usize, y: usize| {
        let u = ((x as f32 + 0.5 + cell) / cell - 0.5).clamp(0.0, (across - 1) as f32);
        let v = ((y as f32 + 0.5 + cell) / tall - 0.5).clamp(0.0, (down - 1) as f32);
        let (cx, cy) = (u as usize, v as usize);
        let get = |x: usize, y: usize| parts(cells[y.min(down - 1) * across + x.min(across - 1)]);
        let (a, b, c, d) = (get(cx, cy), get(cx + 1, cy), get(cx, cy + 1), get(cx + 1, cy + 1));
        let (tx, ty) = (u.fract(), v.fract());
        [0, 1, 2].map(|n| (a[n] * (1.0 - tx) + b[n] * tx) * (1.0 - ty) + (c[n] * (1.0 - tx) + d[n] * tx) * ty)
    };
    (0..w * h)
        .map(|n| {
            let (x, y) = (n % w, n / w);
            let (of_bar, of_glass) = (sample(added, down, cell, x, y), sample(inside, down * 2, cell / 2.0, x, y));
            let part = (mask[n] & 0xFF) as f32 / 255.0;
            let is = parts(drawn[n]);
            (0..3).fold(0xFF, |all, c| {
                let more = (of_bar[c] * (1.0 - part) + of_glass[c] * part - NOTHING as f32) / 255.0;
                let out = if dark { is[c] + more * (255.0 - is[c]) } else { is[c] * (1.0 + more) };
                all << 8 | out.round().clamp(0.0, 255.0) as u32
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::glass::{capsule_over, capsule_over_backdrop};
    use super::super::material::{CapsuleKind, Tune, set_tune};
    use super::*;
    use shell_core::GlassProfile;

    /// The page behind a toolbar 88 points tall: pictures side by side, each `TILE` cells wide.
    const TILE: usize = 14;

    fn page(cols: usize, rows: usize, s: f32, bar: u32, dark: bool) -> UnderBackdrop {
        let tiles: [u32; 5] = if dark { [0x70_2828, 0x28_4C78, 0x74_6428, 0x24_5C50, 0x4C_3070] } else { [0xC8_D8F0, 0xF4_D4B8, 0xBC_E0CC, 0xD8_C4EC, 0xF0_F0F0] };
        let at = |col: f32, row: usize| {
            let n = (col / TILE as f32 - 0.5).max(0.0);
            let (is, next, t) = (parts(tiles[n as usize % 5]), parts(tiles[(n as usize + 1) % 5]), n.fract());
            let deep = (row as f32 + 0.5) / rows as f32;
            let own = parts(bar);
            (0..3).fold(0xFF, |all, c| all << 8 | (own[c] + (is[c] + (next[c] - is[c]) * t - own[c]) * deep).round() as u32)
        };
        let cells: Vec<u32> = (0..rows).flat_map(|row| (0..cols).map(move |col| at(col as f32, row))).collect();
        UnderBackdrop { x: 0.0, y: 0.0, width: cols as f32 * 4.0 * s, height: rows as f32 * 4.0 * s, cols, rows, blur16: cells.clone(), blur10: cells }
    }

    /// The toolbar is drawn once and the compositor does the rest: that is to be seen as the same glass
    /// drawn point by point over the page, which is what it is in place of.
    #[test]
    fn the_glass_over_a_page_is_as_if_drawn_there() {
        for (s, dark, bar_colour) in [(1.0, true, 0xFF_1D1D1D), (2.0, true, 0xFF_0F0F0F), (1.0, false, 0xFF_FFFFFF), (1.5, false, 0xFF_F2F4F6)] {
            set_tune(Tune::DEFAULT);
            let there = page(120, 13, s, bar_colour, dark);
            let (w, h) = (there.width as usize, there.height as usize);
            let rects = [(24.0, 36.0), (72.0, 76.0), (160.0, 280.0)].map(|(x, width)| RectF::new((x * s).round(), (8.0 * s).round(), (width * s).round(), (36.0 * s).round()));
            let shapes = rects.map(Shape::glass);
            let glass_of = GlassProfile::default();

            let mut flat = vec![bar_colour; w * h];
            let mut straight: Vec<u32> = (0..w * h)
                .map(|n| {
                    let cell = 4.0 * s;
                    let at = |v: usize, most: usize| ((v as f32 + 0.5) / cell - 0.5).clamp(0.0, (most - 1) as f32);
                    let (u, v) = (at(n % w, there.cols), at(n / w, there.rows));
                    let get = |x: usize, y: usize| parts(there.blur10[y.min(there.rows - 1) * there.cols + x.min(there.cols - 1)]);
                    let (a, b, c, d) = (get(u as usize, v as usize), get(u as usize + 1, v as usize), get(u as usize, v as usize + 1), get(u as usize + 1, v as usize + 1));
                    (0..3).fold(0xFF, |all, k| {
                        let row = |l: [f32; 3], r: [f32; 3]| l[k] + (r[k] - l[k]) * u.fract();
                        all << 8 | (row(a, b) + (row(c, d) - row(a, b)) * v.fract()).round() as u32
                    })
                })
                .collect();
            for rect in rects {
                capsule_over(&mut Canvas::new(&mut flat, w, h), rect, glass_of, dark, s, bar_colour, CapsuleKind::Glass);
                capsule_over_backdrop(&mut Canvas::new(&mut straight, w, h), rect, glass_of, dark, s, bar_colour, CapsuleKind::Glass, Some(&there));
            }
            let (mut added, mut inside, mut white) = (Vec::new(), Vec::new(), Vec::new());
            assert_eq!(bar(&there, bar_colour, dark, &mut added), (122, 15));
            glass(&there, bar_colour, dark, &shapes, s, &mut inside);
            mask(&shapes, (w, h), &mut white);
            let made = composed(&flat, (w, h), &there, dark, [&added, &inside, &white]);

            let off = |a: u32, b: u32| (0..3).map(|c| (parts(a)[c] - parts(b)[c]).abs()).fold(0.0, f32::max);
            let all: Vec<f32> = made.iter().zip(&straight).map(|(&a, &b)| off(a, b)).collect();
            let mean = all.iter().sum::<f32>() / all.len() as f32;
            let far = all.iter().filter(|&&d| d > 10.0).count() as f32 / all.len() as f32;
            assert!(mean < 1.6 && far < 0.02, "{s}x dark {dark}: {mean:.2} levels off, {:.2}% of it more than 10", far * 100.0);
            // What is far off is on the line of light round a capsule, and none of its face or the bar.
            let is_plain = |x: usize, y: usize| {
                let near = |at: usize, most: usize| at.saturating_sub(3)..(at + 4).min(most);
                near(y, h).flat_map(|row| near(x, w).map(move |col| row * w + col)).all(|n| white[n] == white[y * w + x])
            };
            let worst = (0..w * h).filter(|&n| is_plain(n % w, n / w)).map(|n| (all[n], n % w, n / w)).fold((0.0, 0, 0), |a, b| if b.0 > a.0 { b } else { a });
            assert!(worst.0 <= 10.0, "{s}x dark {dark}: {worst:?}");
            // And it is much more than nothing.
            let changed = made.iter().zip(&flat).map(|(&a, &b)| off(a, b)).sum::<f32>() / all.len() as f32;
            assert!(changed > 6.0, "{changed}");
        }
    }

    #[test]
    fn a_page_of_the_bars_own_colour_adds_nothing() {
        for (dark, colour) in [(true, 0xFF_1D1D1D), (false, 0xFF_FFFFFF), (false, 0xFF_E5E7EC), (true, 0xFF_C8102E)] {
            let there = UnderBackdrop { width: 160.0, height: 52.0, cols: 40, rows: 13, blur10: vec![colour; 520], blur16: vec![colour; 520], ..UnderBackdrop::default() };
            let (mut added, mut inside) = (Vec::new(), Vec::new());
            bar(&there, colour, dark, &mut added);
            glass(&there, colour, dark, &[Shape::glass(RectF::new(20.0, 8.0, 100.0, 36.0))], 1.0, &mut inside);
            assert!(added.iter().chain(&inside).all(|&cell| cell == NOTHING_AT_ALL), "{colour:08X}");
        }
    }

    /// The marbles keep their colours, which say what each does.
    #[test]
    fn what_is_still_stays_as_it_is_drawn() {
        let there = page(40, 13, 1.0, 0xFF_1D1D1D, true);
        let shapes = [Shape::still(RectF::new(18.0, 19.0, 14.0, 14.0)), Shape::glass(RectF::new(60.0, 8.0, 72.0, 36.0))];
        let (mut added, mut inside, mut white) = (Vec::new(), Vec::new(), Vec::new());
        bar(&there, 0xFF_1D1D1D, true, &mut added);
        glass(&there, 0xFF_1D1D1D, true, &shapes, 1.0, &mut inside);
        mask(&shapes, (160, 52), &mut white);
        let drawn = vec![0xFF_FF5F57; 160 * 52];
        let made = composed(&drawn, (160, 52), &there, true, [&added, &inside, &white]);
        for (x, y) in [(25, 26), (20, 26), (30, 26), (25, 21), (25, 31)] {
            assert_eq!(made[y * 160 + x], 0xFF_FF5F57, "at {x}, {y}");
        }
        assert_ne!(made[48 * 160 + 25], 0xFF_FF5F57, "and what is round it does not");
        assert_eq!((white[26 * 160 + 25], white[2 * 160 + 25], white[26 * 160 + 96]), (0xFFFF_FFFF, 0, 0xFFFF_FFFF));
    }

    /// `cargo test -p platform-windows --release --lib under_glass_cost -- --ignored --nocapture`
    #[test]
    #[ignore = "timing probe"]
    fn under_glass_cost() {
        let there = page(470, 22, 1.0, 0xFF_1D1D1D, true);
        let shapes = [(96.0, 36.0), (140.0, 72.0), (220.0, 36.0), (264.0, 76.0), (350.0, 1380.0), (1750.0, 114.0)].map(|(x, w)| Shape::glass(RectF::new(x, 8.0, w, 36.0)));
        let tabs = [Shape::glass(RectF::new(12.0, 55.0, 920.0, 28.0))];
        let shapes: Vec<Shape> = shapes.into_iter().chain(tabs).collect();
        let (mut added, mut inside, mut white) = (Vec::new(), Vec::new(), Vec::new());
        let time = |name: &str, what: &mut dyn FnMut()| {
            let began = std::time::Instant::now();
            (0..200).for_each(|_| what());
            println!("{name}: {:.3} ms", began.elapsed().as_secs_f64() * 5.0);
        };
        time("bar", &mut || {
            bar(&there, 0xFF_1D1D1D, true, &mut added);
        });
        time("glass", &mut || glass(&there, 0xFF_1D1D1D, true, &shapes, 1.0, &mut inside));
        time("mask", &mut || mask(&shapes, (1880, 88), &mut white));
    }
}
