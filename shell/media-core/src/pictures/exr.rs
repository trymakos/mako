//! OpenEXR: the light of a rendered or filmed picture, in rows.

use std::io::Read;

use super::{Bytes, Picture, dot, lit};

/// One of its values: which colour it is, and how it is written.
struct Channel {
    /// Red, green, blue, alpha, or a grey that is all three.
    to: Option<usize>,
    kind: u32,
}

/// Reads one in rows, plain or packed as Blender and most others do. Not the ones in tiles or in
/// several parts, nor the packings that lose something.
pub(super) fn exr(bytes: &[u8]) -> Option<Picture> {
    let mut from = Bytes::from(bytes, 4);
    // Tiles, depth and several parts are other shapes.
    if from.le32()? & 0x1A00 != 0 {
        return None;
    }
    let text = |from: &mut Bytes<'_>| {
        let rest = from.all.get(from.at..)?;
        let len = rest.iter().take(256).position(|&b| b == 0)?;
        from.skip(len + 1);
        Some(String::from_utf8_lossy(&rest[..len]).into_owned())
    };
    let (mut channels, mut window, mut packing) = (Vec::new(), None, 0);
    loop {
        let name = text(&mut from)?;
        if name.is_empty() {
            break;
        }
        text(&mut from)?;
        let size = from.le32()? as usize;
        let mut value = Bytes::new(from.take(size)?);
        match name.as_str() {
            "channels" => loop {
                let name = text(&mut value)?;
                if name.is_empty() {
                    break;
                }
                let kind = value.le32()?;
                value.skip(4);
                if (value.le32()?, value.le32()?) != (1, 1) || kind > 2 {
                    return None;
                }
                let to = match name.rsplit('.').next() {
                    Some("R") => Some(0),
                    Some("G") => Some(1),
                    Some("B") => Some(2),
                    Some("A") => Some(3),
                    Some("Y") => Some(4),
                    _ => None,
                };
                channels.push(Channel { to, kind });
            },
            "dataWindow" => {
                let mut side = || value.le32().map(|v| v as i32);
                window = Some((side()?, side()?, side()?, side()?));
            }
            "compression" => packing = value.u8()?,
            _ => {}
        }
    }
    let (x0, y0, x1, y1) = window?;
    let size = |from: i32, to: i32| u32::try_from(i64::from(to) - i64::from(from) + 1).ok();
    let mut picture = Picture::new(size(x0, x1)?, size(y0, y1)?)?;
    let rows = match packing {
        0..=2 => 1,
        3 => 16,
        _ => return None,
    };
    let wide = picture.width as usize;
    let of = |kind: u32| if kind == 1 { 2 } else { 4 };
    let stride: usize = channels.iter().map(|c| wide * of(c.kind)).sum();
    let has_alpha = channels.iter().any(|c| c.to == Some(3));
    let blocks = (picture.height as usize).div_ceil(rows);
    // The first of each colour counts: the later ones belong to other layers.
    let mut taken = [false; 5];
    for channel in &mut channels {
        if let Some(to) = channel.to {
            if taken[to] {
                channel.to = None;
            }
            taken[to] = true;
        }
    }
    from.skip(blocks * 8);
    for _ in 0..blocks {
        let Some(y) = from.le32() else { break };
        let y = usize::try_from(i64::from(y as i32) - i64::from(y0)).ok()?;
        let len = from.le32()? as usize;
        let packed = from.up_to(len);
        let high = rows.min((picture.height as usize).checked_sub(y)?);
        let size = stride * high;
        let open;
        let data: &[u8] = if packed.len() >= size {
            packed
        } else {
            open = match packing {
                1 => unrun(packed, size),
                2 | 3 => {
                    let mut out = Vec::with_capacity(size);
                    flate2::read::ZlibDecoder::new(packed)
                        .take(size as u64)
                        .read_to_end(&mut out)
                        .ok()?;
                    settle(&out)
                }
                _ => return Some(picture),
            };
            &open
        };
        for row in 0..high {
            let mut line = vec![[0f32, 0.0, 0.0, 1.0]; wide];
            let mut at = row * stride;
            for channel in &channels {
                let step = of(channel.kind);
                let part = data.get(at..at + wide * step).unwrap_or(&[]);
                at += wide * step;
                let Some(to) = channel.to else { continue };
                for (dot, raw) in line.iter_mut().zip(part.chunks_exact(step)) {
                    let v = match *raw {
                        [a, b] => half(u16::from_le_bytes([a, b])),
                        [a, b, c, d] if channel.kind == 2 => f32::from_le_bytes([a, b, c, d]),
                        [a, b, c, d] => u32::from_le_bytes([a, b, c, d]) as f32,
                        _ => 0.0,
                    };
                    match to {
                        4 => dot[..3].fill(v),
                        _ => dot[to] = v,
                    }
                }
            }
            for (px, [r, g, b, a]) in picture.row(y + row).iter_mut().zip(line) {
                let a = if has_alpha { a.clamp(0.0, 1.0) } else { 1.0 };
                // Its colours come multiplied by the alpha, in light: they are undone first.
                let by = if a > 0.0 { 1.0 / a } else { 0.0 };
                *px = dot(
                    lit(r * by),
                    lit(g * by),
                    lit(b * by),
                    (a * 255.0 + 0.5) as u8,
                );
            }
        }
    }
    Some(picture)
}

fn unrun(packed: &[u8], size: usize) -> Vec<u8> {
    let mut from = Bytes::new(packed);
    let mut out = Vec::with_capacity(size);
    while out.len() < size {
        let Some(head) = from.u8().map(|b| b as i8) else {
            break;
        };
        if head < 0 {
            out.extend_from_slice(from.up_to(usize::from(head.unsigned_abs())));
        } else {
            let Some(v) = from.u8() else { break };
            out.extend(std::iter::repeat_n(v, head as usize + 1));
        }
    }
    settle(&out)
}

/// Undoes what was done so that it packs better: each byte told by how it differs from the one
/// before, and the lower halves of the values put after the upper ones.
fn settle(told: &[u8]) -> Vec<u8> {
    let mut all = told.to_vec();
    for i in 1..all.len() {
        all[i] = all[i].wrapping_add(all[i - 1]).wrapping_sub(128);
    }
    let (first, second) = all.split_at(all.len().div_ceil(2));
    let mut out = Vec::with_capacity(all.len());
    for (i, &v) in first.iter().enumerate() {
        out.push(v);
        out.extend(second.get(i));
    }
    out
}

/// A number of sixteen bits.
fn half(v: u16) -> f32 {
    let (sign, power, rest) = (v >> 15, v >> 10 & 31, f32::from(v & 1023));
    let size = match power {
        0 => rest * 2f32.powi(-24),
        31 => {
            return if rest == 0.0 && sign == 0 {
                f32::MAX
            } else {
                0.0
            };
        }
        _ => (1.0 + rest / 1024.0) * 2f32.powi(i32::from(power) - 15),
    };
    if sign == 1 { -size } else { size }
}
