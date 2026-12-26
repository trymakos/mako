//! A picture made larger, smaller or turned, and how large one is by its first bytes.

use super::Picture;
use crate::look::Part;

/// From this many times its size on, each dot of a picture shows as a square.
const SQUARES_FROM: f32 = 4.0;

/// How the dots of a picture become those of the same one in another size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Each is a square: it is as large as it was, or so much larger that they are what one looks at.
    Squares,
    /// What is between two is a mix of them.
    Between,
    /// Each is the mean of what it covers.
    Mean,
}

/// The way when a dot takes `step` dots of the picture, across and down.
pub fn way(step: (f32, f32)) -> Way {
    if step.0 > 1.0 || step.1 > 1.0 {
        Way::Mean
    } else if step.0 * SQUARES_FROM <= 1.0 || (step.0 - 1.0).abs() < 1e-6 {
        Way::Squares
    } else {
        Way::Between
    }
}

/// `part` of `picture` drawn `whole` dots large.
pub fn scaled(picture: &Picture, whole: (u32, u32), part: Part) -> Option<Picture> {
    let mut out = Picture::new(part.width, part.height)?;
    let (sw, sh) = (picture.width as usize, picture.height as usize);
    if sw == 0 || sh == 0 || whole.0 == 0 || whole.1 == 0 {
        return None;
    }
    let step = (sw as f32 / whole.0 as f32, sh as f32 / whole.1 as f32);
    let wide = part.width as usize;
    let way = way(step);
    if way != Way::Mean {
        let squares = way == Way::Squares;
        let spot = |i: u32, step: f32, side: usize| {
            let at = (i as f32 + 0.5) * step;
            if squares {
                return ((at as usize).min(side - 1), 0, 0);
            }
            let at = (at - 0.5).clamp(0.0, (side - 1) as f32);
            let first = at as usize;
            let next = usize::from(first + 1 < side);
            (first, next, ((at - first as f32) * 256.0) as u32)
        };
        let columns: Vec<_> = (part.x..part.x + part.width)
            .map(|x| spot(x, step.0, sw))
            .collect();
        for (i, row) in out.pixels.chunks_exact_mut(wide).enumerate() {
            let (y, down, part_y) = spot(part.y + i as u32, step.1, sh);
            let above = &picture.pixels[y * sw..(y + 1) * sw];
            let below = &picture.pixels[(y + down) * sw..(y + down + 1) * sw];
            for (px, &(x, right, part_x)) in row.iter_mut().zip(&columns) {
                *px = if squares {
                    above[x]
                } else {
                    let up = between(above[x], above[x + right], part_x);
                    let low = between(below[x], below[x + right], part_x);
                    between(up, low, part_y)
                };
            }
        }
        return Some(out);
    }
    // Smaller: each dot is the mean of what it covers.
    let covers = |i: u32, step: f32, side: usize| {
        let from = i as f32 * step;
        let to = ((i + 1) as f32 * step).min(side as f32);
        let first = (from as usize).min(side - 1);
        let last = (to.ceil() as usize).clamp(first + 1, side);
        (first, last, from, to.max(from + 1e-3))
    };
    let share = |at: usize, from: f32, to: f32| ((at + 1) as f32).min(to) - (at as f32).max(from);
    let columns: Vec<_> = (part.x..part.x + part.width)
        .map(|x| covers(x, step.0, sw))
        .collect();
    let mut sums = vec![[0.0f32; 4]; wide];
    for (i, row) in out.pixels.chunks_exact_mut(wide).enumerate() {
        sums.fill([0.0; 4]);
        let (top, end, from_y, to_y) = covers(part.y + i as u32, step.1, sh);
        for y in top..end {
            let weigh_y = share(y, from_y, to_y).max(0.0);
            let line = &picture.pixels[y * sw..(y + 1) * sw];
            for (sum, &(first, last, from_x, to_x)) in sums.iter_mut().zip(&columns) {
                for (x, &px) in (first..last).zip(&line[first..last]) {
                    let weigh = share(x, from_x, to_x).max(0.0) * weigh_y;
                    for (all, b) in sum.iter_mut().zip(px.to_le_bytes()) {
                        *all += f32::from(b) * weigh;
                    }
                }
            }
        }
        for ((px, sum), &(_, _, from_x, to_x)) in row.iter_mut().zip(&sums).zip(&columns) {
            let over = 1.0 / ((to_x - from_x) * (to_y - from_y));
            *px = u32::from_le_bytes(sum.map(|v| (v * over + 0.5) as u8));
        }
    }
    Some(out)
}

/// `a` and `b` mixed: of `b`, `part` in 256.
fn between(a: u32, b: u32, part: u32) -> u32 {
    const EVEN: u32 = 0x00FF_00FF;
    let mix = |a: u32, b: u32| ((a * (256 - part) + b * part) >> 8) & EVEN;
    mix(a & EVEN, b & EVEN) | mix(a >> 8 & EVEN, b >> 8 & EVEN) << 8
}

/// Whether a camera held as `told` (1 to 8) took its picture on its side.
pub const fn lies(told: u16) -> bool {
    matches!(told, 5..=8)
}

/// Where the rows from `top` on, `rows` of the `height` there are, stand once they are
/// [`upright`]: the first dot across and down.
pub const fn upright_at(told: u16, (top, rows): (u32, u32), height: u32) -> (u32, u32) {
    let after = height.saturating_sub(top + rows);
    match told {
        3 | 4 => (0, after),
        5 | 8 => (top, 0),
        6 | 7 => (after, 0),
        _ => (0, top),
    }
}

/// The picture upright, by how the camera says it was held.
pub fn upright(picture: Picture, told: u16) -> Picture {
    let (w, h) = (picture.width as usize, picture.height as usize);
    let (width, height) = if lies(told) {
        (picture.height, picture.width)
    } else {
        (picture.width, picture.height)
    };
    let from = |x: usize, y: usize| match told {
        2 => (w - 1 - x, y),
        3 => (w - 1 - x, h - 1 - y),
        4 => (x, h - 1 - y),
        5 => (y, x),
        6 => (y, h - 1 - x),
        7 => (w - 1 - y, h - 1 - x),
        _ => (w - 1 - y, x),
    };
    if !(2..=8).contains(&told) || w == 0 || h == 0 {
        return picture;
    }
    let mut pixels = Vec::with_capacity(picture.pixels.len());
    for y in 0..height as usize {
        for x in 0..width as usize {
            let (sx, sy) = from(x, y);
            pixels.push(picture.pixels[sy * w + sx]);
        }
    }
    Picture {
        width,
        height,
        pixels,
    }
}

/// How large a picture is, by the beginning of its file. `None` for a kind that is not told so.
pub fn size_of(head: &[u8]) -> Option<(u32, u32)> {
    let le16 = |at: usize| {
        Some(u32::from(u16::from_le_bytes(
            head.get(at..at + 2)?.try_into().ok()?,
        )))
    };
    let be16 = |at: usize| {
        Some(u32::from(u16::from_be_bytes(
            head.get(at..at + 2)?.try_into().ok()?,
        )))
    };
    let be32 = |at: usize| Some(u32::from_be_bytes(head.get(at..at + 4)?.try_into().ok()?));
    let le24 = |at: usize| Some(le16(at)? | u32::from(*head.get(at + 2)?) << 16);
    let size = if head.starts_with(b"\x89PNG") {
        (be32(16)?, be32(20)?)
    } else if head.starts_with(b"GIF8") {
        (le16(6)?, le16(8)?)
    } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        match head.get(12..16)? {
            b"VP8X" => (le24(24)? + 1, le24(27)? + 1),
            b"VP8L" => {
                let bits = le16(21)? | le16(23)? << 16;
                ((bits & 0x3FFF) + 1, (bits >> 14 & 0x3FFF) + 1)
            }
            _ => (le16(26)? & 0x3FFF, le16(28)? & 0x3FFF),
        }
    } else if head.starts_with(&[0xFF, 0xD8]) {
        let mut at = 2;
        loop {
            if *head.get(at)? != 0xFF {
                return None;
            }
            match *head.get(at + 1)? {
                0xFF => at += 1,
                0xC4 | 0xC8 | 0xCC => at += 2 + be16(at + 2)? as usize,
                0xC0..=0xCF => break (be16(at + 7)?, be16(at + 5)?),
                0x01 | 0xD0..=0xD9 => at += 2,
                _ => at += 2 + be16(at + 2)? as usize,
            }
        }
    } else {
        return None;
    };
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// What stands behind a picture that is seen through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Through {
    /// Nothing shows through it.
    No,
    /// It is mostly dark, and is lost on a dark window.
    Dark,
    /// It is mostly light, and is lost on a light one.
    Light,
}

/// A look at some of the dots of a picture, all over it, as they come.
#[derive(Debug, Clone)]
pub struct Glance {
    step: usize,
    /// How many of those that come are passed over before the next one is looked at.
    skip: usize,
    clear: u64,
    light: u64,
    solid: u64,
}

impl Glance {
    /// At a picture of as many `dots`.
    pub fn at(dots: usize) -> Self {
        Self {
            step: (dots / 20_000).max(1) | 1,
            skip: 0,
            clear: 0,
            light: 0,
            solid: 0,
        }
    }

    pub fn over(&mut self, dots: &[u32]) {
        for px in dots.iter().skip(self.skip).step_by(self.step) {
            let [b, g, r, a] = px.to_le_bytes().map(u64::from);
            self.clear += u64::from(a < 250);
            // Already less of it by as much as it is seen through.
            self.light += r * 3 + g * 6 + b;
            self.solid += a;
        }
        self.skip = if let Some(left) = self.skip.checked_sub(dots.len()) {
            left
        } else {
            (self.step - (dots.len() - self.skip) % self.step) % self.step
        };
    }

    pub fn tells(&self) -> Through {
        if self.clear == 0 {
            Through::No
        } else if self.light < self.solid * 5 {
            Through::Dark
        } else {
            Through::Light
        }
    }
}

pub fn seen_through(picture: &Picture) -> Through {
    let mut glance = Glance::at(picture.pixels.len());
    glance.over(&picture.pixels);
    glance.tells()
}
