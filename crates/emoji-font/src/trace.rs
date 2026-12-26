//! Makes a line drawing out of a picture, for the apps that show emojis in one colour: the edge of
//! what is there, and what is darker than what is around it.

use crate::outline::{Point, Shape};
use crate::png::Picture;

/// Where a picture is on the page, in the font's units.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    pub left: f32,
    pub top: f32,
    pub side: f32,
}

/// All of these are for a picture of this side.
const SIDE: f32 = 64.0;
/// How wide the line around it is.
const EDGE: f32 = 2.6;
/// How far around a point tells how dark it is there.
const AROUND: f32 = 7.0;
/// How much darker than that has to be drawn.
const DARKER: f32 = 0.10;
/// This dark is always drawn.
const DARK: f32 = 0.20;
/// Specks smaller than this are left out.
const SPECK: f32 = 1.6;
/// How far a line may be from what it stands for.
const ASTRAY: f32 = 0.22;

/// Numbers for each pixel, 0 outside.
struct Field {
    width: usize,
    height: usize,
    values: Vec<f32>,
}

impl Field {
    fn of(width: usize, height: usize, value: impl Fn(usize, usize) -> f32) -> Self {
        let values = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| value(x, y))
            .collect();
        Self {
            width,
            height,
            values,
        }
    }

    fn at(&self, x: isize, y: isize) -> f32 {
        let inside = |at: isize, all: usize| usize::try_from(at).ok().filter(|at| *at < all);
        match (inside(x, self.width), inside(y, self.height)) {
            (Some(x), Some(y)) => self.values[y * self.width + x],
            _ => 0.0,
        }
    }

    /// What is all around each pixel, as far as `reach`, added up.
    fn around(&self, reach: usize) -> Self {
        // Sums of all above and to the left: each square is then four of them.
        let wide = self.width + 1;
        let mut sums = vec![0.0f64; wide * (self.height + 1)];
        for y in 0..self.height {
            let mut row = 0.0;
            for x in 0..self.width {
                row += f64::from(self.values[y * self.width + x]);
                sums[(y + 1) * wide + x + 1] = sums[y * wide + x + 1] + row;
            }
        }
        Self::of(self.width, self.height, |x, y| {
            let (left, top) = (x.saturating_sub(reach), y.saturating_sub(reach));
            let right = (x + reach + 1).min(self.width);
            let bottom = (y + reach + 1).min(self.height);
            (sums[bottom * wide + right] + sums[top * wide + left]
                - sums[top * wide + right]
                - sums[bottom * wide + left]) as f32
        })
    }
}

pub(crate) fn trace(picture: &Picture, place: Place) -> Shape {
    let (width, height) = (picture.width, picture.height);
    let scale = width.max(height) as f32 / SIDE;
    let pixel = |x: usize, y: usize| picture.pixels[y * width + x];
    let solid = Field::of(width, height, |x, y| f32::from(pixel(x, y)[3]) / 255.0);
    // How light each one is, as much as it is there.
    let light = Field::of(width, height, |x, y| {
        let [r, g, b, a] = pixel(x, y).map(|c| f32::from(c) / 255.0);
        (0.299 * r + 0.587 * g + 0.114 * b) * a
    });
    let reach = (AROUND * scale).round() as usize;
    let (all, light_there) = (solid.around(reach), light.around(reach));

    let edge = EDGE * scale;
    let steps = edge.ceil() as isize;
    let near: Vec<(isize, isize, f32)> = (-steps..=steps)
        .flat_map(|dy| (-steps..=steps).map(move |dx| (dx, dy)))
        .map(|(dx, dy)| (dx, dy, ((dx * dx + dy * dy) as f32).sqrt()))
        .filter(|(_, _, far)| *far > 0.0 && *far < edge + 1.0)
        .collect();

    let ink = Field::of(width, height, |x, y| {
        let here = solid.at(x as isize, y as isize);
        if here < 0.02 {
            return 0.0;
        }
        let within = near.iter().fold(here, |least, (dx, dy, far)| {
            let there = solid.at(x as isize + dx, y as isize + dy);
            // The last pixel counts for as much of it as the line reaches.
            least.min(there.max((far - edge).clamp(0.0, 1.0)))
        });
        let at = y * width + x;
        let mean = light_there.values[at] / all.values[at].max(0.01);
        let own = light.values[at] / here;
        let darker = ((mean - own - DARKER) / 0.08 + 0.5).clamp(0.0, 1.0);
        let dark = ((DARK - own) / 0.08 + 0.5).clamp(0.0, 1.0);
        (here - within).max(here * darker.max(dark))
    });
    let speck = SPECK * scale * scale;
    let per_pixel = place.side / width.max(height) as f32;
    contours(&ink)
        .into_iter()
        .filter(|contour| area(contour).abs() >= speck)
        .map(|contour| simpler(&contour, ASTRAY * scale))
        .filter(|contour| contour.len() > 2)
        .map(|contour| {
            // Fonts fill what is to the right of a line, and their up is not our down.
            let points = contour.iter().rev();
            points
                .map(|(x, y)| Point {
                    x: place.left + (x + 0.5) * per_pixel,
                    y: place.top - (y + 0.5) * per_pixel,
                    on: true,
                })
                .collect()
        })
        .collect()
}

/// Twice nothing, for one that turns back on itself. Its sign tells which way it goes around.
fn area(contour: &[(f32, f32)]) -> f32 {
    let next = contour.iter().cycle().skip(1);
    contour
        .iter()
        .zip(next)
        .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
        .sum::<f32>()
        * 0.5
}

const TOP: usize = 0;
const RIGHT: usize = 1;
const BOTTOM: usize = 2;
const LEFT: usize = 3;

/// The lines around what is more than a half, each closed, with what is inside to their left.
fn contours(field: &Field) -> Vec<Vec<(f32, f32)>> {
    // A pixel of nothing all around, so that every line closes.
    let (wide, high) = (field.width + 2, field.height + 2);
    let value = |x: usize, y: usize| field.at(x as isize - 1, y as isize - 1);
    // A side of a square of four pixels is one of the square next to it too.
    let side = |x: usize, y: usize, of: usize| match of {
        TOP => (y * wide + x) * 2,
        BOTTOM => ((y + 1) * wide + x) * 2,
        LEFT => (y * wide + x) * 2 + 1,
        _ => (y * wide + x + 1) * 2 + 1,
    };
    let mut next = vec![usize::MAX; wide * (high + 1) * 2];
    for y in 0..high - 1 {
        for x in 0..wide - 1 {
            let corners = [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1)];
            let inside = (0..4)
                .filter(|&nth| value(corners[nth].0, corners[nth].1) > 0.5)
                .fold(0, |all, nth| all | 1 << nth);
            let lines: &[(usize, usize)] = match inside {
                1 => &[(LEFT, TOP)],
                2 => &[(TOP, RIGHT)],
                3 => &[(LEFT, RIGHT)],
                4 => &[(RIGHT, BOTTOM)],
                5 => &[(LEFT, TOP), (RIGHT, BOTTOM)],
                6 => &[(TOP, BOTTOM)],
                7 => &[(LEFT, BOTTOM)],
                8 => &[(BOTTOM, LEFT)],
                9 => &[(BOTTOM, TOP)],
                10 => &[(TOP, RIGHT), (BOTTOM, LEFT)],
                11 => &[(BOTTOM, RIGHT)],
                12 => &[(RIGHT, LEFT)],
                13 => &[(RIGHT, TOP)],
                14 => &[(TOP, LEFT)],
                _ => &[],
            };
            for (from, to) in lines {
                next[side(x, y, *from)] = side(x, y, *to);
            }
        }
    }
    let point = |side: usize| {
        let (x, y) = (side / 2 % wide, side / 2 / wide);
        let (to_x, to_y) = if side.is_multiple_of(2) { (x + 1, y) } else { (x, y + 1) };
        let (a, b) = (value(x, y), value(to_x, to_y));
        let part = ((0.5 - a) / (b - a)).clamp(0.0, 1.0);
        (
            x as f32 - 1.0 + part * (to_x - x) as f32,
            y as f32 - 1.0 + part * (to_y - y) as f32,
        )
    };
    let mut all = Vec::new();
    for start in 0..next.len() {
        let (mut at, mut contour) = (start, Vec::new());
        while next[at] != usize::MAX {
            contour.push(point(at));
            at = std::mem::replace(&mut next[at], usize::MAX);
        }
        if contour.len() > 2 {
            all.push(contour);
        }
    }
    all
}

/// A closed line with only the points it needs.
fn simpler(contour: &[(f32, f32)], astray: f32) -> Vec<(f32, f32)> {
    let far = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).hypot(a.1 - b.1);
    let Some(&first) = contour.first() else {
        return Vec::new();
    };
    let across = (0..contour.len())
        .max_by(|&a, &b| far(first, contour[a]).total_cmp(&far(first, contour[b])))
        .unwrap_or(0);
    let mut closed = contour.to_vec();
    closed.push(first);
    let mut kept = vec![false; closed.len()];
    kept[0] = true;
    kept[across] = true;
    let mut parts = vec![(0, across), (across, closed.len() - 1)];
    while let Some((from, to)) = parts.pop() {
        let (a, b) = (closed[from], closed[to]);
        let long = far(a, b);
        let off = |nth: usize| {
            let p = closed[nth];
            if long < 1e-3 {
                far(a, p)
            } else {
                ((b.0 - a.0) * (a.1 - p.1) - (a.0 - p.0) * (b.1 - a.1)).abs() / long
            }
        };
        let most = (from + 1..to).max_by(|&a, &b| off(a).total_cmp(&off(b)));
        if let Some(most) = most.filter(|&most| off(most) > astray) {
            kept[most] = true;
            parts.extend([(from, most), (most, to)]);
        }
    }
    let keep = closed.iter().zip(&kept).take(contour.len());
    keep.filter(|(_, kept)| **kept).map(|(point, _)| *point).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: Place = Place {
        left: 0.0,
        top: 64.0,
        side: 64.0,
    };

    fn picture(pixel: impl Fn(f32, f32) -> [u8; 4]) -> Picture {
        let pixels = (0..64 * 64).map(|at| pixel((at % 64) as f32 - 31.5, (at / 64) as f32 - 31.5));
        Picture {
            width: 64,
            height: 64,
            pixels: pixels.collect(),
        }
    }

    /// As fonts fill: how many times a point is gone around.
    fn filled(shape: &Shape, x: f32, y: f32) -> bool {
        let mut times = 0;
        for contour in shape {
            for (a, b) in contour.iter().zip(contour.iter().cycle().skip(1)) {
                let side = (b.x - a.x) * (y - a.y) - (x - a.x) * (b.y - a.y);
                if a.y <= y && b.y > y && side > 0.0 {
                    times += 1;
                } else if a.y > y && b.y <= y && side < 0.0 {
                    times -= 1;
                }
            }
        }
        times != 0
    }

    #[test]
    fn a_face_is_its_edge_and_its_eyes() {
        let face = picture(|x, y| {
            let eye = ((x.abs() - 10.0).hypot(y + 6.0)) < 4.0;
            let there = x.hypot(y) < 28.0;
            match (there, eye) {
                (false, _) => [0; 4],
                (true, true) => [60, 30, 0, 255],
                (true, false) => [255, 200, 40, 255],
            }
        });
        let shape = trace(&face, PAGE);
        // Up is up: the eyes are above the middle.
        assert!(filled(&shape, 42.0, 38.0) && filled(&shape, 22.0, 38.0), "eyes");
        assert!(filled(&shape, 32.0, 32.0 + 27.0), "edge");
        assert!(!filled(&shape, 32.0, 32.0), "the middle of the face");
        assert!(!filled(&shape, 32.0, 20.0), "below it");
        assert!(!filled(&shape, 2.0, 2.0), "outside");
        // The outermost one goes the way fonts have it, and it is not a point for each pixel.
        let points = |contour: &Vec<Point>| -> Vec<_> { contour.iter().map(|p| (p.x, p.y)).collect() };
        assert!(shape.iter().any(|contour| area(&points(contour)) < -2000.0));
        assert!(shape.iter().map(Vec::len).sum::<usize>() < 160);
    }

    #[test]
    fn what_is_all_dark_is_filled_and_what_reaches_the_side_is_closed() {
        let shape = trace(&picture(|_, _| [10, 10, 10, 255]), PAGE);
        assert!(filled(&shape, 32.0, 32.0) && filled(&shape, 1.0, 1.0));
        assert_eq!(shape.len(), 1);
    }

    #[test]
    fn nothing_there_is_nothing_drawn() {
        assert!(trace(&picture(|_, _| [255, 255, 255, 0]), PAGE).is_empty());
    }
}
