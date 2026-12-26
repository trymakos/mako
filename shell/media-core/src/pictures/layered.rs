//! Pictures made of others: Photoshop's, whose whole is kept beside its layers, and a Mac's icons.

use super::{Bytes, Held, Picture, dot, grey};

/// The whole of a Photoshop file, as it was when saved. Its layers are not read.
pub(super) fn psd(bytes: &[u8]) -> Option<Picture> {
    let mut from = Bytes::from(bytes, 4);
    let big = from.be16()? == 2;
    from.skip(6);
    let channels = usize::from(from.be16()?);
    let (height, width) = (from.be32()?, from.be32()?);
    let (bits, mode) = (from.be16()?, from.be16()?);
    let colours = from.be32()? as usize;
    let table = from.take(colours)?;
    let resources = from.be32()? as usize;
    from.skip(resources);
    let layers = if big {
        (u64::from(from.be32()?) << 32 | u64::from(from.be32()?)) as usize
    } else {
        from.be32()? as usize
    };
    from.skip(layers);
    let packed = match from.be16()? {
        0 => false,
        1 => true,
        _ => return None,
    };
    let mut picture = Picture::new(width, height)?;
    let (wide, high) = (width as usize, height as usize);
    let size = match bits {
        1 => 0,
        8 => 1,
        16 => 2,
        32 => 4,
        _ => return None,
    };
    let stride = if size == 0 {
        wide.div_ceil(8)
    } else {
        wide * size
    };
    // Only as many as are shown: the rest are choices somebody saved.
    let needed = match mode {
        3 => 3,
        4 => 4,
        9 => 3,
        _ => 1,
    };
    let shown = channels
        .min(needed + usize::from(mode != 0 && mode != 2))
        .min(5);
    if shown < needed || channels > 56 {
        return None;
    }
    let mut lengths = Vec::new();
    if packed {
        for _ in 0..channels * high {
            lengths.push(if big {
                from.be32()? as usize
            } else {
                usize::from(from.be16()?)
            });
        }
    }
    let mut planes = vec![vec![0u8; wide * high]; shown];
    for (c, plane) in planes.iter_mut().enumerate() {
        for y in 0..high {
            let raw;
            let line: &[u8] = if packed {
                raw = unpack(from.up_to(lengths[c * high + y]), stride);
                &raw
            } else {
                from.up_to(stride)
            };
            for (x, to) in plane[y * wide..(y + 1) * wide].iter_mut().enumerate() {
                *to = match size {
                    0 => match line.get(x / 8) {
                        Some(b) if b >> (7 - x % 8) & 1 == 1 => 0,
                        _ => 255,
                    },
                    4 => line.get(x * 4..x * 4 + 4).map_or(0, |b| {
                        super::lit(f32::from_be_bytes([b[0], b[1], b[2], b[3]]))
                    }),
                    _ => line.get(x * size).copied().unwrap_or(0),
                };
            }
        }
    }
    for (i, px) in picture.pixels.iter_mut().enumerate() {
        let at = |c: usize| planes[c][i];
        // A fourth one beside three colours is how solid each dot is.
        let alpha = if shown > needed && matches!(mode, 1 | 3) {
            at(needed)
        } else {
            255
        };
        *px = match mode {
            2 => {
                let third = table.len() / 3;
                let v = usize::from(at(0));
                match (table.get(v), table.get(third + v), table.get(third * 2 + v)) {
                    (Some(&r), Some(&g), Some(&b)) => dot(r, g, b, 255),
                    _ => grey(at(0)),
                }
            }
            3 => over_white(at(0), at(1), at(2), alpha),
            4 => {
                // Ink kept as what is left of the paper.
                let ink = |v: u8| (u32::from(v) * u32::from(at(3)) / 255) as u8;
                dot(ink(at(0)), ink(at(1)), ink(at(2)), 255)
            }
            9 => lab(at(0), at(1), at(2)),
            _ => over_white(at(0), at(0), at(0), alpha),
        };
    }
    Some(picture)
}

/// Photoshop keeps the colours of what is half clear as they show on white.
fn over_white(r: u8, g: u8, b: u8, a: u8) -> u32 {
    if a == 255 {
        return dot(r, g, b, 255);
    }
    if a == 0 {
        return 0;
    }
    let a32 = i32::from(a);
    let one = |v: u8| ((i32::from(v) * 255 - 255 * (255 - a32)) / a32).clamp(0, 255) as u8;
    dot(one(r), one(g), one(b), a)
}

fn lab(l: u8, a: u8, b: u8) -> u32 {
    let y = (f32::from(l) / 2.55 + 16.0) / 116.0;
    let x = y + (f32::from(a) - 128.0) / 500.0;
    let z = y - (f32::from(b) - 128.0) / 200.0;
    let open = |t: f32| {
        if t > 6.0 / 29.0 {
            t * t * t
        } else {
            (t - 16.0 / 116.0) / 7.787
        }
    };
    let (x, y, z) = (open(x) * 0.9642, open(y), open(z) * 0.8249);
    dot(
        super::lit(3.1339 * x - 1.6169 * y - 0.4906 * z),
        super::lit(-0.9788 * x + 1.9161 * y + 0.0335 * z),
        super::lit(0.0719 * x - 0.2290 * y + 1.4052 * z),
        255,
    )
}

/// Apple's old way to pack a row: so many as they are, or one of them so many times.
fn unpack(packed: &[u8], size: usize) -> Vec<u8> {
    let mut from = Bytes::new(packed);
    let mut out = Vec::with_capacity(size);
    while out.len() < size {
        let Some(head) = from.u8() else { break };
        match head {
            0..=127 => out.extend_from_slice(from.up_to(usize::from(head) + 1)),
            128 => {}
            _ => {
                let Some(v) = from.u8() else { break };
                out.extend(std::iter::repeat_n(v, 257 - usize::from(head)));
            }
        }
    }
    out.truncate(size);
    out
}

/// The largest picture of a Mac's icon.
pub(super) fn icns(bytes: &[u8]) -> Option<Held> {
    let mut from = Bytes::from(bytes, 8);
    let mut file: Option<&[u8]> = None;
    let mut old: Option<(usize, &[u8])> = None;
    let mut masks: Vec<(usize, &[u8])> = Vec::new();
    while let Some(name) = from.take(4) {
        let len = (from.be32()? as usize).checked_sub(8)?;
        let part = from.up_to(len);
        if part.starts_with(b"\x89PNG") {
            // The largest one is the longest one: they show the same thing.
            if file.is_none_or(|best| best.len() < part.len()) {
                file = Some(part);
            }
            continue;
        }
        let side = match name {
            b"is32" | b"s8mk" | b"ic04" => 16,
            b"il32" | b"l8mk" | b"ic05" => 32,
            b"ih32" | b"h8mk" => 48,
            b"it32" | b"t8mk" => 128,
            _ => continue,
        };
        if name.ends_with(b"mk") {
            masks.push((side, part));
        } else if old.is_none_or(|best| best.0 < side) {
            old = Some((side, part));
        }
    }
    if let Some(file) = file {
        return Some(Held::File(file.to_vec()));
    }
    let (side, mut part) = old?;
    let of_four = part.starts_with(b"ARGB");
    if of_four || side == 128 {
        part = part.get(4..)?;
    }
    let mut from = Bytes::new(part);
    let dots = side * side;
    let mut planes = Vec::new();
    for _ in 0..if of_four { 4 } else { 3 } {
        let mut plane = Vec::with_capacity(dots);
        while plane.len() < dots {
            match from.u8()? {
                head @ 0..=127 => plane.extend_from_slice(from.take(usize::from(head) + 1)?),
                head => {
                    let v = from.u8()?;
                    plane.extend(std::iter::repeat_n(v, usize::from(head) - 125));
                }
            }
        }
        planes.push(plane);
    }
    let mask = masks.iter().find(|m| m.0 == side).map(|m| m.1);
    let mut picture = Picture::new(side as u32, side as u32)?;
    for (i, px) in picture.pixels.iter_mut().enumerate() {
        *px = if of_four {
            dot(planes[1][i], planes[2][i], planes[3][i], planes[0][i])
        } else {
            let a = mask.map_or(255, |m| m.get(i).copied().unwrap_or(0));
            dot(planes[0][i], planes[1][i], planes[2][i], a)
        };
    }
    Some(Held::Picture(picture))
}
