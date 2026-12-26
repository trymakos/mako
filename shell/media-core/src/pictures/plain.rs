//! Pictures that are little more than their dots in a row.

use super::{Bytes, Picture, dot, grey, lit};

/// The pictures of the Netpbm tools: bits, greys, colours, and the ones measured in light.
pub(super) fn pnm(bytes: &[u8]) -> Option<Picture> {
    let mut from = Bytes::from(bytes, 2);
    let kind = bytes[1];
    if kind == b'7' {
        return pam(from);
    }
    let (width, height) = (from.number()?, from.number()?);
    let mut picture = Picture::new(width, height)?;
    if matches!(kind, b'F' | b'f') {
        // Its order of bytes is the sign of this number, and the first row is the lowest.
        let little = from.word()?.parse::<f32>().ok()? < 0.0;
        from.skip(1);
        let channels = if kind == b'F' { 3 } else { 1 };
        for px in &mut picture.pixels {
            let Some(raw) = from.take(channels * 4) else {
                break;
            };
            let at = |i: usize| {
                let b = [raw[i * 4], raw[i * 4 + 1], raw[i * 4 + 2], raw[i * 4 + 3]];
                lit(if little {
                    f32::from_le_bytes(b)
                } else {
                    f32::from_be_bytes(b)
                })
            };
            *px = if channels == 3 {
                dot(at(0), at(1), at(2), 255)
            } else {
                grey(at(0))
            };
        }
        picture.flip();
        return Some(picture);
    }
    let most = if matches!(kind, b'1' | b'4') {
        1
    } else {
        from.number()?.clamp(1, 65_535)
    };
    let scaled = |v: u32| (v.min(most) * 255 / most) as u8;
    match kind {
        b'1' => {
            for px in &mut picture.pixels {
                // The bits of the text form may stand with no space between them.
                let bit = loop {
                    match from.u8() {
                        Some(b @ (b'0' | b'1')) => break b,
                        Some(_) => {}
                        None => return Some(picture),
                    }
                };
                *px = grey(if bit == b'1' { 0 } else { 255 });
            }
        }
        b'2' => {
            for px in &mut picture.pixels {
                let Some(v) = from.number() else { break };
                *px = grey(scaled(v));
            }
        }
        b'3' => {
            for px in &mut picture.pixels {
                let (Some(r), Some(g), Some(b)) = (from.number(), from.number(), from.number())
                else {
                    break;
                };
                *px = dot(scaled(r), scaled(g), scaled(b), 255);
            }
        }
        b'4' => {
            from.skip(1);
            let stride = width.div_ceil(8) as usize;
            for y in 0..height as usize {
                let bits = from.up_to(stride);
                for (x, px) in picture.row(y).iter_mut().enumerate() {
                    let Some(byte) = bits.get(x / 8) else { break };
                    *px = grey(if byte >> (7 - x % 8) & 1 == 1 { 0 } else { 255 });
                }
            }
        }
        _ => {
            from.skip(1);
            samples(&mut picture, from, if kind == b'6' { 3 } else { 1 }, most);
        }
    }
    Some(picture)
}

fn pam(mut from: Bytes<'_>) -> Option<Picture> {
    let (mut width, mut height, mut depth, mut most) = (0, 0, 0, 255);
    loop {
        match from.word()? {
            "WIDTH" => width = from.number()?,
            "HEIGHT" => height = from.number()?,
            "DEPTH" => depth = from.number()?,
            "MAXVAL" => most = from.number()?.clamp(1, 65_535),
            "ENDHDR" => break,
            _ => {}
        }
    }
    from.skip(1);
    let mut picture = Picture::new(width, height)?;
    (1..=4)
        .contains(&depth)
        .then(|| samples(&mut picture, from, depth as usize, most))?;
    Some(picture)
}

/// Dots of one (grey), two (grey, alpha), three or four values, of a byte or two each.
fn samples(picture: &mut Picture, mut from: Bytes<'_>, channels: usize, most: u32) {
    let wide = most > 255;
    for px in &mut picture.pixels {
        let mut v = [0u8; 4];
        for one in v.iter_mut().take(channels) {
            let raw = if wide {
                from.be16().map(u32::from)
            } else {
                from.u8().map(u32::from)
            };
            let Some(raw) = raw else { return };
            *one = (raw.min(most) * 255 / most) as u8;
        }
        *px = match channels {
            1 => grey(v[0]),
            2 => dot(v[0], v[0], v[0], v[1]),
            3 => dot(v[0], v[1], v[2], 255),
            _ => dot(v[0], v[1], v[2], v[3]),
        };
    }
}

pub(super) fn farbfeld(bytes: &[u8]) -> Option<Picture> {
    let mut from = Bytes::from(bytes, 8);
    let mut picture = Picture::new(from.be32()?, from.be32()?)?;
    samples(&mut picture, from, 4, 65_535);
    Some(picture)
}

/// The "quite OK" picture: each dot told by how it differs from the ones before it.
pub(super) fn qoi(bytes: &[u8]) -> Option<Picture> {
    let mut from = Bytes::from(bytes, 4);
    let mut picture = Picture::new(from.be32()?, from.be32()?)?;
    from.skip(2);
    let mut seen = [[0u8; 4]; 64];
    let mut last = [0u8, 0, 0, 255];
    let mut run = 0u8;
    for px in &mut picture.pixels {
        if run > 0 {
            run -= 1;
        } else {
            let Some(tag) = from.u8() else { break };
            match tag {
                0xFE => last[..3].copy_from_slice(from.take(3)?),
                0xFF => last.copy_from_slice(from.take(4)?),
                0x00..=0x3F => last = seen[tag as usize],
                0x40..=0x7F => {
                    last[0] = last[0].wrapping_add(tag >> 4 & 3).wrapping_sub(2);
                    last[1] = last[1].wrapping_add(tag >> 2 & 3).wrapping_sub(2);
                    last[2] = last[2].wrapping_add(tag & 3).wrapping_sub(2);
                }
                0x80..=0xBF => {
                    let second = from.u8()?;
                    let green = (tag & 0x3F).wrapping_sub(32);
                    last[0] = last[0]
                        .wrapping_add(green)
                        .wrapping_add(second >> 4)
                        .wrapping_sub(8);
                    last[1] = last[1].wrapping_add(green);
                    last[2] = last[2]
                        .wrapping_add(green)
                        .wrapping_add(second & 15)
                        .wrapping_sub(8);
                }
                _ => run = tag & 0x3F,
            }
            let [r, g, b, a] = last.map(usize::from);
            seen[(r * 3 + g * 5 + b * 7 + a * 11) % 64] = last;
        }
        *px = dot(last[0], last[1], last[2], last[3]);
    }
    Some(picture)
}

/// Truevision's, whose heading names nothing: only the extension tells it is one.
pub(super) fn tga(bytes: &[u8]) -> Option<Picture> {
    let head = bytes.get(..18)?;
    let le = |at: usize| u16::from_le_bytes([head[at], head[at + 1]]);
    let (kind, depth, flags) = (head[2], head[16], head[17]);
    let (packed, kind) = (kind & 8 != 0, kind & !8);
    let mut picture = Picture::new(le(12).into(), le(14).into())?;
    let mut from = Bytes::from(bytes, 18 + usize::from(head[0]));

    let (first, count, entry) = (usize::from(le(3)), usize::from(le(5)), head[7]);
    let size = |bits: u8| usize::from(bits.div_ceil(8));
    let alpha = flags & 15 != 0;
    let colour = |raw: &[u8]| match raw {
        [v] => grey(*v),
        [lo, hi] => {
            let v = u16::from_le_bytes([*lo, *hi]);
            let part = |by: u16| ((v >> by & 31) * 255 / 31) as u8;
            dot(part(10), part(5), part(0), 255)
        }
        [b, g, r] => dot(*r, *g, *b, 255),
        [b, g, r, a] => dot(*r, *g, *b, if alpha { *a } else { 255 }),
        _ => 0,
    };
    let table: Vec<u32> = if head[1] == 1 {
        from.up_to(count * size(entry))
            .chunks_exact(size(entry).max(1))
            .map(&colour)
            .collect()
    } else {
        Vec::new()
    };
    let of = |raw: &[u8]| {
        if kind == 1 {
            let at = raw
                .iter()
                .rev()
                .fold(0usize, |all, &b| all << 8 | usize::from(b));
            table.get(at.wrapping_sub(first)).copied().unwrap_or(0)
        } else {
            colour(raw)
        }
    };
    if !(1..=3).contains(&kind) || !(1..=4).contains(&size(depth)) {
        return None;
    }
    let step = size(depth);
    let mut at = 0;
    while at < picture.pixels.len() {
        let (run, times) = if packed {
            let Some(head) = from.u8() else { break };
            let len = usize::from(head & 0x7F) + 1;
            if head & 0x80 != 0 { (1, len) } else { (len, 1) }
        } else {
            (picture.width as usize, 1)
        };
        let raw = from.up_to(run * step);
        if raw.len() < step {
            break;
        }
        for one in raw.chunks_exact(step) {
            let px = of(one);
            for _ in 0..times {
                if let Some(to) = picture.pixels.get_mut(at) {
                    *to = px;
                }
                at += 1;
            }
        }
    }
    // Told from the lowest row up, unless it says otherwise.
    if flags & 0x20 == 0 {
        picture.flip();
    }
    if flags & 0x10 != 0 {
        for y in 0..picture.height as usize {
            picture.row(y).reverse();
        }
    }
    Some(picture)
}

/// Radiance's, that keeps the light of a place: three colours and how strong they are together.
pub(super) fn hdr(bytes: &[u8]) -> Option<Picture> {
    let mut from = Bytes::new(bytes);
    let mut exposure = 1.0f32;
    loop {
        let line = std::str::from_utf8(from.line()?).ok()?.trim();
        if line.is_empty() {
            break;
        }
        if let Some(by) = line.strip_prefix("EXPOSURE=") {
            exposure *= by.trim().parse::<f32>().ok().filter(|e| *e > 0.0)?;
        }
    }
    let size = std::str::from_utf8(from.line()?).ok()?;
    let mut words = size.split_whitespace();
    let (down, height) = (words.next()?, words.next()?.parse().ok()?);
    let (across, width): (_, u32) = (words.next()?, words.next()?.parse().ok()?);
    if !down.ends_with('Y') || !across.ends_with('X') {
        return None;
    }
    let mut picture = Picture::new(width, height)?;
    let wide = width as usize;
    let mut row = vec![[0u8; 4]; wide];
    for y in 0..height as usize {
        if light_row(&mut from, &mut row).is_none() {
            break;
        }
        for (px, [r, g, b, e]) in picture.row(y).iter_mut().zip(&row) {
            let by = if *e == 0 {
                0.0
            } else {
                2f32.powi(i32::from(*e) - 136) / exposure
            };
            let one = |v: u8| lit((f32::from(v) + 0.5) * by);
            *px = dot(one(*r), one(*g), one(*b), 255);
        }
    }
    if down.starts_with('+') {
        picture.flip();
    }
    if across.starts_with('-') {
        for y in 0..height as usize {
            picture.row(y).reverse();
        }
    }
    Some(picture)
}

fn light_row(from: &mut Bytes<'_>, row: &mut [[u8; 4]]) -> Option<()> {
    let wide = row.len();
    let ahead = from.all.get(from.at..from.at + 4)?;
    if (8..0x8000).contains(&wide) && ahead[..2] == [2, 2] && ahead[2] < 128 {
        from.skip(4);
        for channel in 0..4 {
            let mut x = 0;
            while x < wide {
                let count = usize::from(from.u8()?);
                let (len, same) = if count > 128 {
                    (count - 128, true)
                } else {
                    (count, false)
                };
                if len == 0 || x + len > wide {
                    return None;
                }
                let value = if same { from.u8()? } else { 0 };
                for one in &mut row[x..x + len] {
                    one[channel] = if same { value } else { from.u8()? };
                }
                x += len;
            }
        }
        return Some(());
    }
    // The first form of it: a dot that is all ones repeats the one before.
    let (mut x, mut shift) = (0, 0);
    while x < wide {
        let raw: [u8; 4] = from.take(4)?.try_into().ok()?;
        if raw[..3] == [1, 1, 1] && x > 0 {
            let times = usize::from(raw[3]).checked_shl(shift)?;
            let last = row[x - 1];
            let end = (x + times).min(wide);
            row[x..end].fill(last);
            x = end;
            shift += 8;
            if shift > 16 {
                return None;
            }
        } else {
            row[x] = raw;
            x += 1;
            shift = 0;
        }
    }
    Some(())
}

/// PC Paintbrush's: each row is packed, and each of its colours may lie in planes.
pub(super) fn pcx(bytes: &[u8]) -> Option<Picture> {
    let head = bytes.get(..128)?;
    let le = |at: usize| u32::from(u16::from_le_bytes([head[at], head[at + 1]]));
    let (width, height) = (
        (le(8) + 1).checked_sub(le(4))?,
        (le(10) + 1).checked_sub(le(6))?,
    );
    let (bits, planes, stride) = (head[3], usize::from(head[65]), le(66) as usize);
    if !matches!((bits, planes), (1, 1..=4) | (2 | 4, 1) | (8, 1 | 3 | 4)) {
        return None;
    }
    let mut picture = Picture::new(width, height)?;
    let mut from = Bytes::from(bytes, 128);
    let mut row = vec![0u8; stride * planes];
    // 256 colours are told after the picture.
    let far = bytes
        .len()
        .checked_sub(769)
        .filter(|&at| bytes[at] == 12 && bits == 8 && planes == 1)
        .map(|at| &bytes[at + 1..]);
    let colour = |i: usize| {
        let table = far.unwrap_or(&head[16..64]);
        match table.get(i * 3..i * 3 + 3) {
            Some(c) => dot(c[0], c[1], c[2], 255),
            None => 0xFF00_0000,
        }
    };
    let two = bits == 1 && planes == 1;
    for y in 0..height as usize {
        let mut at = 0;
        while at < row.len() {
            let Some(b) = from.u8() else {
                return Some(picture);
            };
            let (value, times) = if head[2] == 1 && b >= 0xC0 {
                (from.u8()?, usize::from(b & 0x3F))
            } else {
                (b, 1)
            };
            let end = (at + times).min(row.len());
            row[at..end].fill(value);
            at = end.max(at);
            if times == 0 {
                continue;
            }
        }
        for (x, px) in picture.row(y).iter_mut().enumerate() {
            let plane = |p: usize| row.get(p * stride + x).copied().unwrap_or(0);
            *px = match (bits, planes) {
                (8, 1) if far.is_none() => grey(plane(0)),
                (8, 1) => colour(plane(0).into()),
                (8, _) => dot(plane(0), plane(1), plane(2), 255),
                _ => {
                    let per = 8 / usize::from(bits);
                    let index = (0..planes).fold(0usize, |all, p| {
                        let byte = row.get(p * stride + x / per).copied().unwrap_or(0);
                        let shift = 8 - usize::from(bits) * (x % per + 1);
                        let one = usize::from(byte >> shift) & ((1 << bits) - 1);
                        all | one << (p * usize::from(bits))
                    });
                    if two {
                        grey(if index == 1 { 255 } else { 0 })
                    } else {
                        colour(index)
                    }
                }
            };
        }
    }
    Some(picture)
}

/// The two-colour picture of the first phones on the web.
pub(super) fn wbmp(bytes: &[u8]) -> Option<Picture> {
    let mut from = Bytes::from(bytes, 2);
    if bytes.get(..2)? != [0, 0] {
        return None;
    }
    let mut number = || {
        let mut all = 0u32;
        loop {
            let b = from.u8()?;
            all = all.checked_mul(128)? + u32::from(b & 0x7F);
            if b & 0x80 == 0 {
                return Some(all);
            }
        }
    };
    let (width, height) = (number()?, number()?);
    let mut picture = Picture::new(width, height)?;
    let stride = width.div_ceil(8) as usize;
    for y in 0..height as usize {
        let bits = from.up_to(stride);
        for (x, px) in picture.row(y).iter_mut().enumerate() {
            let Some(byte) = bits.get(x / 8) else { break };
            *px = grey(if byte >> (7 - x % 8) & 1 == 1 { 255 } else { 0 });
        }
    }
    Some(picture)
}
