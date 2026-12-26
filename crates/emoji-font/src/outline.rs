//! Shapes in one colour: what an app that draws no pictures shows.

use crate::sfnt::{Font, i16_at, u16_at, u32_at};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Point {
    pub x: f32,
    pub y: f32,
    /// On the line, and not what bends it.
    pub on: bool,
}

pub(crate) type Shape = Vec<Vec<Point>>;

/// The room a shape takes: `(left, bottom, right, top)`.
pub(crate) type Room = (i16, i16, i16, i16);

/// A shape as a font has it.
#[derive(Default)]
pub(crate) struct Drawn {
    pub bytes: Vec<u8>,
    pub room: Room,
    pub points: u16,
    pub contours: u16,
}

const ON: u8 = 1;
const SHORT: [u8; 2] = [2, 4];
/// Short: it goes up. Long: it stays where it was.
const SAME: [u8; 2] = [16, 32];
const REPEATS: u8 = 8;

pub(crate) fn draw(shape: &Shape) -> Option<Drawn> {
    let points: Vec<(i16, i16, bool)> = shape
        .iter()
        .flatten()
        .map(|point| (point.x.round() as i16, point.y.round() as i16, point.on))
        .collect();
    if points.is_empty() {
        return Some(Drawn::default());
    }
    let across = points.iter().map(|point| point.0);
    let up = points.iter().map(|point| point.1);
    let room = (
        across.clone().min()?,
        up.clone().min()?,
        across.max()?,
        up.max()?,
    );
    let mut bytes = Vec::new();
    let contours = u16::try_from(shape.len()).ok()?;
    for number in [contours as i16, room.0, room.1, room.2, room.3] {
        bytes.extend(number.to_be_bytes());
    }
    let mut end = 0u16;
    for contour in shape {
        end = end.checked_add(u16::try_from(contour.len()).ok()?)?;
        bytes.extend(end.checked_sub(1)?.to_be_bytes());
    }
    // No instructions.
    bytes.extend([0, 0]);

    let (mut flags, mut steps) = (Vec::new(), [Vec::new(), Vec::new()]);
    let mut last = [0i16; 2];
    for (x, y, on) in &points {
        let mut flag = if *on { ON } else { 0 };
        for (nth, to) in [*x, *y].into_iter().enumerate() {
            let step = i32::from(to) - i32::from(last[nth]);
            last[nth] = to;
            match step {
                0 => flag |= SAME[nth],
                -255..=255 => {
                    flag |= SHORT[nth];
                    if step > 0 {
                        flag |= SAME[nth];
                    }
                    steps[nth].push(step.unsigned_abs() as u8);
                }
                _ => steps[nth].extend(i16::try_from(step).ok()?.to_be_bytes()),
            }
        }
        flags.push(flag);
    }
    let mut rest = &flags[..];
    while let Some((&flag, after)) = rest.split_first() {
        let more = after.iter().take(255).take_while(|&&next| next == flag).count();
        if more > 1 {
            bytes.extend([flag | REPEATS, more as u8]);
            rest = &after[more..];
        } else {
            bytes.push(flag);
            rest = after;
        }
    }
    let [across, up] = steps;
    bytes.extend(across);
    bytes.extend(up);
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    Some(Drawn {
        bytes,
        room,
        points: end,
        contours,
    })
}

/// How deep a shape made of others may go.
const DEEPEST: u8 = 4;

pub(crate) fn read(font: &Font<'_>, glyph: u16) -> Option<Shape> {
    read_within(font, glyph, DEEPEST)
}

fn read_within(font: &Font<'_>, glyph: u16, deeper: u8) -> Option<Shape> {
    let places = font.table(b"loca")?;
    let nth = usize::from(glyph);
    let long = i16_at(font.table(b"head")?, 50)? != 0;
    let place = |nth: usize| {
        if long {
            Some(u32_at(places, nth * 4)? as usize)
        } else {
            Some(usize::from(u16_at(places, nth * 2)?) * 2)
        }
    };
    let bytes = font.table(b"glyf")?.get(place(nth)?..place(nth + 1)?)?;
    if bytes.is_empty() {
        return Some(Shape::new());
    }
    match usize::try_from(i16_at(bytes, 0)?) {
        Ok(contours) => read_simple(bytes, contours),
        Err(_) => read_made_of_others(font, bytes, deeper.checked_sub(1)?),
    }
}

fn read_simple(bytes: &[u8], contours: usize) -> Option<Shape> {
    let ends: Vec<usize> = (0..contours)
        .map(|nth| Some(usize::from(u16_at(bytes, 10 + nth * 2)?) + 1))
        .collect::<Option<_>>()?;
    let count = ends.last().copied().unwrap_or(0);
    let mut at = 10 + contours * 2;
    at += 2 + usize::from(u16_at(bytes, at)?);
    let mut flags = Vec::with_capacity(count);
    while flags.len() < count {
        let flag = *bytes.get(at)?;
        at += 1;
        let mut times = 1;
        if flag & REPEATS != 0 {
            times += usize::from(*bytes.get(at)?);
            at += 1;
        }
        flags.extend(std::iter::repeat_n(flag, times));
    }
    let mut places = [Vec::with_capacity(count), Vec::with_capacity(count)];
    for (nth, places) in places.iter_mut().enumerate() {
        let mut now = 0i32;
        for flag in &flags[..count] {
            let (short, same) = (flag & SHORT[nth] != 0, flag & SAME[nth] != 0);
            if short {
                let step = i32::from(*bytes.get(at)?);
                at += 1;
                now += if same { step } else { -step };
            } else if !same {
                now += i32::from(i16_at(bytes, at)?);
                at += 2;
            }
            places.push(now as f32);
        }
    }
    let point = |nth: usize| Point {
        x: places[0][nth],
        y: places[1][nth],
        on: flags[nth] & ON != 0,
    };
    let mut from = 0;
    ends.into_iter()
        .map(|end| {
            let contour = (from..end).map(point).collect();
            (from <= end).then(|| from = end)?;
            Some(contour)
        })
        .collect()
}

fn read_made_of_others(font: &Font<'_>, bytes: &[u8], deeper: u8) -> Option<Shape> {
    let mut whole = Shape::new();
    let mut at = 10;
    loop {
        let (flags, glyph) = (u16_at(bytes, at)?, u16_at(bytes, at + 2)?);
        at += 4;
        let (words, places) = (flags & 1 != 0, flags & 2 != 0);
        let (dx, dy) = if words {
            at += 4;
            (i16_at(bytes, at - 4)?, i16_at(bytes, at - 2)?)
        } else {
            at += 2;
            let step = |at: usize| Some(i16::from(*bytes.get(at)? as i8));
            (step(at - 2)?, step(at - 1)?)
        };
        // Put where a point of the one before is: our letters have none of these.
        places.then_some(())?;
        let part = |at: usize| Some(f32::from(i16_at(bytes, at)?) / 16384.0);
        let (mut xx, mut xy, mut yx, mut yy) = (1.0, 0.0, 0.0, 1.0);
        if flags & 0x08 != 0 {
            xx = part(at)?;
            yy = xx;
            at += 2;
        } else if flags & 0x40 != 0 {
            (xx, yy) = (part(at)?, part(at + 2)?);
            at += 4;
        } else if flags & 0x80 != 0 {
            (xx, xy, yx, yy) = (part(at)?, part(at + 2)?, part(at + 4)?, part(at + 6)?);
            at += 8;
        }
        for mut contour in read_within(font, glyph, deeper)? {
            for point in &mut contour {
                let (x, y) = (point.x, point.y);
                point.x = x * xx + y * yx + f32::from(dx);
                point.y = x * xy + y * yy + f32::from(dy);
            }
            whole.push(contour);
        }
        if flags & 0x20 == 0 {
            return Some(whole);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sfnt::join;

    fn font_of(glyphs: &[Vec<u8>]) -> Vec<u8> {
        let mut head = vec![0; 54];
        head[51] = 1;
        let (mut all, mut places) = (Vec::new(), vec![0; 4]);
        for glyph in glyphs {
            all.extend(glyph);
            places.extend((all.len() as u32).to_be_bytes());
        }
        join(vec![(*b"head", head), (*b"glyf", all), (*b"loca", places)]).unwrap()
    }

    fn square(at: f32, side: f32) -> Vec<Point> {
        [(at, at), (at, at + side), (at + side, at + side), (at + side, at)]
            .map(|(x, y)| Point { x, y, on: true })
            .to_vec()
    }

    #[test]
    fn a_shape_drawn_is_read_back() {
        let mut bent = square(-700.0, 1900.0);
        bent[2].on = false;
        let shape = vec![bent, square(10.0, 90.0)];
        let drawn = draw(&shape).unwrap();
        assert_eq!(drawn.room, (-700, -700, 1200, 1200));
        assert_eq!((drawn.points, drawn.contours), (8, 2));
        let data = font_of(&[Vec::new(), drawn.bytes]);
        let font = Font::parse(&data).unwrap();
        assert_eq!(read(&font, 0), Some(Shape::new()));
        assert_eq!(read(&font, 1), Some(shape));
        assert_eq!(read(&font, 2), None);
    }

    #[test]
    fn one_made_of_others_is_all_of_them_where_they_go() {
        let part = draw(&vec![square(0.0, 100.0)]).unwrap().bytes;
        let mut both = Vec::new();
        for number in [-1i16, 0, 0, 0, 0, 0x23, 0, 30, 40, 0x0A, 0] {
            both.extend(number.to_be_bytes());
        }
        // Half as large, by bytes: 5 to the right and 6 down.
        both.extend([5, 250]);
        both.extend(8192i16.to_be_bytes());
        let itself = [-1i16, 0, 0, 0, 0, 0x03, 2, 0, 0].map(i16::to_be_bytes).concat();
        let data = font_of(&[part, both, itself]);
        let font = Font::parse(&data).unwrap();
        let corners = |glyph| {
            let shape = read(&font, glyph).unwrap();
            shape.iter().map(|part| (part[0].x, part[0].y, part[2].x, part[2].y)).collect::<Vec<_>>()
        };
        assert_eq!(corners(1), [(30.0, 40.0, 130.0, 140.0), (5.0, -6.0, 55.0, 44.0)]);
        // One made of itself has an end.
        assert_eq!(read(&font, 2), None);
    }

    #[test]
    fn nothing_takes_no_room() {
        assert!(draw(&Shape::new()).unwrap().bytes.is_empty());
    }
}
