//! The pictures of old workstations, and the ones films are scanned to.

use super::{Bytes, Picture, dot, grey};

/// Silicon Graphics': each colour in a plane of its own, from the lowest row up.
pub(super) fn sgi(bytes: &[u8]) -> Option<Picture> {
    let mut from = Bytes::from(bytes, 2);
    let (packed, size) = (from.u8()? == 1, usize::from(from.u8()?));
    from.skip(2);
    let (width, height, planes) = (from.be16()?, from.be16()?, from.be16()?);
    let (wide, high) = (usize::from(width), usize::from(height).max(1));
    let planes = usize::from(planes).clamp(1, 4);
    if !(1..=2).contains(&size) {
        return None;
    }
    let mut picture = Picture::new(width.into(), high as u32)?;
    let mut rows = vec![vec![0u8; wide]; planes];
    for y in 0..high {
        for (p, row) in rows.iter_mut().enumerate() {
            let line = p * high + y;
            if packed {
                let at = Bytes::from(bytes, 512 + line * 4).be32()? as usize;
                let mut from = Bytes::from(bytes, at);
                let mut x = 0;
                while x < wide {
                    // A value of two bytes is brought to one by its upper half.
                    let head = if size == 2 {
                        from.be16().map(|v| v as u8)
                    } else {
                        from.u8()
                    };
                    let Some(head) = head.filter(|h| h & 0x7F != 0) else {
                        break;
                    };
                    let end = (x + usize::from(head & 0x7F)).min(wide);
                    let mut one = || {
                        let v = from.u8()?;
                        from.skip(size - 1);
                        Some(v)
                    };
                    if head & 0x80 != 0 {
                        for to in &mut row[x..end] {
                            *to = one()?;
                        }
                    } else {
                        row[x..end].fill(one()?);
                    }
                    x = end;
                }
            } else {
                let mut from = Bytes::from(bytes, 512 + line * wide * size);
                for (to, v) in row.iter_mut().zip(from.up_to(wide * size).chunks(size)) {
                    *to = v[0];
                }
            }
        }
        for (x, px) in picture.row(high - 1 - y).iter_mut().enumerate() {
            *px = match planes {
                1 => grey(rows[0][x]),
                2 => dot(rows[0][x], rows[0][x], rows[0][x], rows[1][x]),
                3 => dot(rows[0][x], rows[1][x], rows[2][x], 255),
                _ => dot(rows[0][x], rows[1][x], rows[2][x], rows[3][x]),
            };
        }
    }
    Some(picture)
}

/// Sun's.
pub(super) fn sun(bytes: &[u8]) -> Option<Picture> {
    let mut from = Bytes::from(bytes, 4);
    let (width, height, depth, _) = (from.be32()?, from.be32()?, from.be32()?, from.be32()?);
    let (kind, _, table) = (from.be32()?, from.be32()?, from.be32()? as usize);
    let mut picture = Picture::new(width, height)?;
    let table = from.take(table)?;
    let colour = |i: usize| {
        let part = table.len() / 3;
        match (table.get(i), table.get(part + i), table.get(part * 2 + i)) {
            (Some(&r), Some(&g), Some(&b)) if part > 0 => dot(r, g, b, 255),
            _ => grey(i as u8),
        }
    };
    let stride = (width as usize * depth as usize).div_ceil(16) * 2;
    let size = stride * height as usize;
    let data = if kind == 2 {
        let mut all = Vec::new();
        while all.len() < size {
            match from.u8() {
                Some(0x80) => match from.u8()? {
                    0 => all.push(0x80),
                    times => {
                        let v = from.u8()?;
                        all.extend(std::iter::repeat_n(v, usize::from(times) + 1));
                    }
                },
                Some(v) => all.push(v),
                None => break,
            }
        }
        all
    } else {
        from.up_to(size).to_vec()
    };
    for (y, line) in data.chunks(stride).take(height as usize).enumerate() {
        for (x, px) in picture.row(y).iter_mut().enumerate() {
            let at = |i: usize| line.get(i).copied().unwrap_or(0);
            *px = match depth {
                1 => grey(if at(x / 8) >> (7 - x % 8) & 1 == 1 {
                    0
                } else {
                    255
                }),
                8 => colour(at(x).into()),
                24 | 32 => {
                    let step = depth as usize / 8;
                    let at = |i: usize| at(x * step + step - 3 + i);
                    if kind == 3 {
                        dot(at(0), at(1), at(2), 255)
                    } else {
                        dot(at(2), at(1), at(0), 255)
                    }
                }
                _ => return None,
            };
        }
    }
    Some(picture)
}

/// A picture of the X window system written as a piece of a C program: bits.
pub(super) fn xbm(bytes: &[u8]) -> Option<Picture> {
    let text = String::from_utf8_lossy(bytes);
    let named = |name: &str| {
        text.lines()
            .filter(|line| line.trim_start().starts_with("#define"))
            .find_map(|line| {
                let mut words = line.split_whitespace().skip(1);
                let (what, value) = (words.next()?, words.next()?);
                what.ends_with(name).then(|| value.parse::<u32>().ok())?
            })
    };
    let (width, height) = (named("width")?, named("height")?);
    let mut picture = Picture::new(width, height)?;
    let stride = width.div_ceil(8) as usize;
    let body = &text[text.find('{')? + 1..];
    let bits: Vec<u8> = body
        .split(|c: char| c == ',' || c == '}' || c.is_whitespace())
        .filter(|word| !word.is_empty())
        .map_while(
            |word| match word.strip_prefix("0x").or(word.strip_prefix("0X")) {
                Some(hex) => u8::from_str_radix(hex, 16).ok(),
                None => word.parse().ok(),
            },
        )
        .collect();
    for (y, line) in bits.chunks(stride).take(height as usize).enumerate() {
        for (x, px) in picture.row(y).iter_mut().enumerate() {
            let bit = line.get(x / 8).is_some_and(|b| b >> (x % 8) & 1 == 1);
            *px = grey(if bit { 0 } else { 255 });
        }
    }
    Some(picture)
}

/// The same with colours: each dot is a letter or a few, told at the start.
pub(super) fn xpm(bytes: &[u8]) -> Option<Picture> {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.split('"').skip(1).step_by(2);
    let mut head = lines.next()?.split_whitespace().map(str::parse::<u32>);
    let mut number = || head.next()?.ok();
    let (width, height, colours, letters) = (number()?, number()?, number()?, number()? as usize);
    let mut picture = Picture::new(width, height)?;
    if !(1..=8).contains(&letters) || colours > 65_536 {
        return None;
    }
    let mut table = std::collections::HashMap::new();
    for _ in 0..colours {
        let line = lines.next()?.as_bytes();
        let (name, rest) = line.split_at_checked(letters)?;
        let rest = String::from_utf8_lossy(rest);
        let mut words = rest.split_whitespace();
        let mut colour = 0xFF00_0000;
        while let Some(kind) = words.next() {
            if kind == "c" {
                colour = named_colour(words.next()?);
                break;
            }
        }
        table.insert(name.to_vec(), colour);
    }
    for (y, line) in lines.take(height as usize).enumerate() {
        let dots = line.as_bytes().chunks_exact(letters);
        for (px, name) in picture.row(y).iter_mut().zip(dots) {
            *px = table.get(name).copied().unwrap_or(0);
        }
    }
    Some(picture)
}

fn named_colour(name: &str) -> u32 {
    if let Some(hex) = name.strip_prefix('#') {
        let part = hex.len() / 3;
        let one = |i: usize| {
            let digits = hex.get(i * part..(i * part + 2).min(i * part + part))?;
            let v = u8::from_str_radix(digits, 16).ok()?;
            Some(if part == 1 { v * 17 } else { v })
        };
        return match (one(0), one(1), one(2)) {
            (Some(r), Some(g), Some(b)) if part > 0 => dot(r, g, b, 255),
            _ => 0xFF00_0000,
        };
    }
    match name.to_ascii_lowercase().as_str() {
        "none" => 0,
        "white" => 0xFFFF_FFFF,
        "red" => 0xFFFF_0000,
        "green" => 0xFF00_FF00,
        "blue" => 0xFF00_00FF,
        "yellow" => 0xFFFF_FF00,
        "cyan" => 0xFF00_FFFF,
        "magenta" => 0xFFFF_00FF,
        "gray" | "grey" => 0xFFBE_BEBE,
        _ => 0xFF00_0000,
    }
}

/// What X wrote when asked for the picture of a window.
pub(super) fn xwd(bytes: &[u8]) -> Option<Picture> {
    let big = Bytes::from(bytes, 4).be32()? == 7;
    if !big && Bytes::from(bytes, 4).le32()? != 7 {
        return None;
    }
    let word = |i: usize| {
        let mut from = Bytes::from(bytes, i * 4);
        if big { from.be32() } else { from.le32() }
    };
    let (kind, width, height) = (word(2)?, word(4)?, word(5)?);
    let (little, bits, stride) = (word(7)? == 0, word(11)?, word(12)? as usize);
    let (masks, colours) = ([word(14)?, word(15)?, word(16)?], word(19)? as usize);
    let table = word(0)? as usize;
    if kind != 2 || !matches!(bits, 8 | 16 | 24 | 32) || colours > 65_536 {
        return None;
    }
    let mut picture = Picture::new(width, height)?;
    let mut from = Bytes::from(bytes, table + colours * 12);
    let step = bits as usize / 8;
    for y in 0..height as usize {
        let line = from.up_to(stride);
        for (px, raw) in picture.row(y).iter_mut().zip(line.chunks_exact(step)) {
            let add = |all: u32, b: &u8| all << 8 | u32::from(*b);
            let v = if little {
                raw.iter().rev().fold(0, add)
            } else {
                raw.iter().fold(0, add)
            };
            *px = if bits == 8 && masks[0] == 0 {
                let mut entry = Bytes::from(bytes, table + v as usize * 12 + 4);
                let mut one =
                    || if big { entry.be16() } else { entry.le16() }.map_or(0, |c| (c >> 8) as u8);
                dot(one(), one(), one(), 255)
            } else {
                let one = |i: usize| super::games::under(v, masks[i]);
                dot(one(0), one(1), one(2), 255)
            };
        }
    }
    Some(picture)
}

/// A frame of film: ten bits a colour, three of them in four bytes, or eight or sixteen each.
pub(super) fn dpx(bytes: &[u8]) -> Option<Picture> {
    let big = bytes.starts_with(b"SDPX");
    let word = |at: usize| {
        let mut from = Bytes::from(bytes, at);
        if big { from.be32() } else { from.le32() }
    };
    let half = |at: usize| {
        let mut from = Bytes::from(bytes, at);
        if big { from.be16() } else { from.le16() }
    };
    let (data, width, height) = (word(4)? as usize, word(772)?, word(776)?);
    let (kind, transfer) = (*bytes.get(800)?, *bytes.get(801)?);
    let (bits, packing) = (*bytes.get(803)?, half(804)?);
    let channels = match kind {
        6 => 1,
        50 => 3,
        51 | 52 => 4,
        _ => return None,
    };
    let mut picture = Picture::new(width, height)?;
    // Told as the density of the film, it is brought to light first.
    let film = matches!(transfer, 1 | 3);
    let shown = |v: u32, most: u32| {
        let v = v as f32 / most as f32;
        if film {
            let v = 10f32.powf((v * 1023.0 - 685.0) * 0.002 / 0.6);
            super::lit((v - 0.0108) / (1.0 - 0.0108))
        } else {
            (v * 255.0 + 0.5) as u8
        }
    };
    let samples = width as usize * channels;
    let stride = match bits {
        8 => samples.next_multiple_of(4),
        10 => samples.div_ceil(3) * 4,
        16 => (samples * 2).next_multiple_of(4),
        _ => return None,
    };
    for y in 0..height as usize {
        let at = data + y * stride;
        let value = |i: usize| match bits {
            8 => bytes.get(at + i).map_or(0, |&v| shown(v.into(), 255)),
            16 => half(at + i * 2).map_or(0, |v| shown(v.into(), 65_535)),
            _ => {
                let from = if packing == 2 { 20 } else { 22 };
                word(at + i / 3 * 4).map_or(0, |w| shown(w >> (from - i % 3 * 10) & 1023, 1023))
            }
        };
        for (x, px) in picture.row(y).iter_mut().enumerate() {
            let i = x * channels;
            *px = match kind {
                6 => grey(value(i)),
                50 => dot(value(i), value(i + 1), value(i + 2), 255),
                51 => dot(value(i), value(i + 1), value(i + 2), value(i + 3)),
                _ => dot(value(i + 3), value(i + 2), value(i + 1), value(i)),
            };
        }
    }
    Some(picture)
}
