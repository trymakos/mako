//! The pictures games and Windows' programs keep: textures, icons and pointers.

use super::{Bytes, Held, Picture, dot};

/// The part of `v` under `mask`, brought to 0..=255.
pub(super) fn under(v: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let most = u64::from(mask >> mask.trailing_zeros());
    let part = u64::from((v & mask) >> mask.trailing_zeros());
    (part * 255 / most) as u8
}

/// DirectX's textures: plain ones, and the ones packed four dots by four.
pub(super) fn dds(bytes: &[u8]) -> Option<Picture> {
    let word = |i: usize| Bytes::from(bytes, 4 + i * 4).le32();
    let (height, width) = (word(2)?, word(3)?);
    let (flags, code) = (word(19)?, bytes.get(84..88)?);
    let mut picture = Picture::new(width, height)?;
    let mut data = 128;
    let mut packed = match code {
        b"DXT1" => Some(Packed::One),
        b"DXT2" | b"DXT3" => Some(Packed::Two),
        b"DXT4" | b"DXT5" => Some(Packed::Three),
        b"ATI1" | b"BC4U" => Some(Packed::Four),
        b"ATI2" | b"BC5U" => Some(Packed::Five),
        _ => None,
    };
    let mut plain = (word(21)?, [word(22)?, word(23)?, word(24)?, word(25)?]);
    if flags & 4 != 0 && code == b"DX10" {
        data = 148;
        let of_bytes = |r: u32, b: u32| (32, [r, 0xFF00, b, 0xFF00_0000]);
        match Bytes::from(bytes, 128).le32()? {
            70..=72 => packed = Some(Packed::One),
            73..=75 => packed = Some(Packed::Two),
            76..=78 => packed = Some(Packed::Three),
            79..=81 => packed = Some(Packed::Four),
            82..=84 => packed = Some(Packed::Five),
            27..=29 => plain = of_bytes(0xFF, 0xFF_0000),
            87 | 91 => plain = of_bytes(0xFF_0000, 0xFF),
            _ => return None,
        }
    } else if flags & 4 != 0 && packed.is_none() {
        return None;
    }
    let mut from = Bytes::from(bytes, data);
    if let Some(packed) = packed {
        let size = if matches!(packed, Packed::One | Packed::Four) {
            8
        } else {
            16
        };
        for by in 0..height.div_ceil(4) {
            for bx in 0..width.div_ceil(4) {
                let Some(block) = from.take(size) else {
                    return Some(picture);
                };
                let dots = packed.open(block);
                for (i, &px) in dots.iter().enumerate() {
                    let (x, y) = (bx * 4 + i as u32 % 4, by * 4 + i as u32 / 4);
                    if x < width && y < height {
                        picture.row(y as usize)[x as usize] = px;
                    }
                }
            }
        }
        return Some(picture);
    }
    let (bits, masks) = plain;
    if !matches!(bits, 8 | 16 | 24 | 32) {
        return None;
    }
    let grey = flags & 0x2_0000 != 0;
    for px in &mut picture.pixels {
        let Some(raw) = from.take(bits as usize / 8) else {
            break;
        };
        let v = raw
            .iter()
            .rev()
            .fold(0u32, |all, &b| all << 8 | u32::from(b));
        let a = if masks[3] == 0 || flags & 3 == 0 {
            255
        } else {
            under(v, masks[3])
        };
        let r = under(v, masks[0]);
        *px = if grey {
            dot(r, r, r, a)
        } else {
            dot(r, under(v, masks[1]), under(v, masks[2]), a)
        };
    }
    Some(picture)
}

/// How sixteen dots are told together.
#[derive(Clone, Copy)]
enum Packed {
    /// Two colours and what lies between, one dot in or out.
    One,
    /// The same, and an alpha of four bits for each dot.
    Two,
    /// The same, and an alpha between two others.
    Three,
    /// One value alone.
    Four,
    /// Two values: the slope of a surface.
    Five,
}

impl Packed {
    fn open(self, block: &[u8]) -> [u32; 16] {
        let mut out = [0u32; 16];
        match self {
            Self::One => {
                for (to, (rgb, a)) in out.iter_mut().zip(colours(block, true)) {
                    *to = dot(rgb[0], rgb[1], rgb[2], a);
                }
            }
            Self::Two => {
                for (i, (to, (rgb, _))) in
                    out.iter_mut().zip(colours(&block[8..], false)).enumerate()
                {
                    let a = block[i / 2] >> (i % 2 * 4) & 15;
                    *to = dot(rgb[0], rgb[1], rgb[2], a * 17);
                }
            }
            Self::Three => {
                let alpha = between(block);
                for (i, (to, (rgb, _))) in
                    out.iter_mut().zip(colours(&block[8..], false)).enumerate()
                {
                    *to = dot(rgb[0], rgb[1], rgb[2], alpha[i]);
                }
            }
            Self::Four => {
                for (to, v) in out.iter_mut().zip(between(block)) {
                    *to = dot(v, v, v, 255);
                }
            }
            Self::Five => {
                let (x, y) = (between(block), between(&block[8..]));
                for (i, to) in out.iter_mut().enumerate() {
                    let one = |v: u8| f32::from(v) / 127.5 - 1.0;
                    let up = (1.0 - one(x[i]).powi(2) - one(y[i]).powi(2))
                        .max(0.0)
                        .sqrt();
                    *to = dot(x[i], y[i], ((up + 1.0) * 127.5) as u8, 255);
                }
            }
        }
        out
    }
}

fn colours(block: &[u8], may_be_clear: bool) -> [([u8; 3], u8); 16] {
    let ends = [
        u16::from_le_bytes([block[0], block[1]]),
        u16::from_le_bytes([block[2], block[3]]),
    ];
    let open = |v: u16| {
        [
            (v >> 11 & 31) * 255 / 31,
            (v >> 5 & 63) * 255 / 63,
            (v & 31) * 255 / 31,
        ]
    };
    let (a, b) = (open(ends[0]), open(ends[1]));
    let mix = |x: u16, y: u16| {
        let mut out = [0u8; 3];
        for (i, to) in out.iter_mut().enumerate() {
            *to = ((a[i] * x + b[i] * y) / (x + y)) as u8;
        }
        out
    };
    let table = if ends[0] > ends[1] || !may_be_clear {
        [
            (mix(1, 0), 255),
            (mix(0, 1), 255),
            (mix(2, 1), 255),
            (mix(1, 2), 255),
        ]
    } else {
        [
            (mix(1, 0), 255),
            (mix(0, 1), 255),
            (mix(1, 1), 255),
            ([0; 3], 0),
        ]
    };
    std::array::from_fn(|i| table[usize::from(block[4 + i / 4] >> (i % 4 * 2) & 3)])
}

/// Sixteen values of three bits, each a step between two bytes.
fn between(block: &[u8]) -> [u8; 16] {
    let (a, b) = (u32::from(block[0]), u32::from(block[1]));
    let bits = block[2..8]
        .iter()
        .rev()
        .fold(0u64, |all, &v| all << 8 | u64::from(v));
    std::array::from_fn(|i| {
        let step = (bits >> (i * 3) & 7) as u32;
        (match step {
            0 => a,
            1 => b,
            _ if a > b => (a * (8 - step) + b * (step - 1)) / 7,
            6 => 0,
            7 => 255,
            _ => (a * (6 - step) + b * (step - 1)) / 5,
        }) as u8
    })
}

/// The largest picture of an icon or of a pointer.
pub(super) fn icon(bytes: &[u8]) -> Option<Held> {
    let count = usize::from(Bytes::from(bytes, 4).le16()?);
    let pointer = bytes[2] == 2;
    let entry = |i: usize| {
        let raw = bytes.get(6 + i * 16..22 + i * 16)?;
        let side = |v: u8| if v == 0 { 256u32 } else { v.into() };
        // A pointer tells there where it points, and not how many colours it has.
        let bits = if pointer {
            0
        } else {
            u16::from_le_bytes([raw[6], raw[7]])
        };
        let mut at = Bytes::from(raw, 8);
        let (len, from) = (at.le32()? as usize, at.le32()? as usize);
        Some((side(raw[0]) * side(raw[1]), bits, from, len))
    };
    let (_, _, from, len) = (0..count).filter_map(entry).max_by_key(|e| (e.0, e.1))?;
    let inside = Bytes::from(bytes, from).up_to(len);
    if inside.starts_with(b"\x89PNG") {
        return Some(Held::File(inside.to_vec()));
    }
    bitmap_in_icon(inside).map(Held::Picture)
}

/// The bitmap inside an icon is twice as tall as it says: under it lies the mask that cuts it.
fn bitmap_in_icon(bytes: &[u8]) -> Option<Picture> {
    let mut head = Bytes::new(bytes);
    let size = head.le32()? as usize;
    let (width, height) = (head.le32()?, head.le32()? / 2);
    head.skip(2);
    let bits = usize::from(head.le16()?);
    let used = Bytes::from(bytes, 32).le32()? as usize;
    if !matches!(bits, 1 | 4 | 8 | 24 | 32) {
        return None;
    }
    let colours = match bits {
        1 | 4 | 8 if used == 0 || used > 256 => 1usize << bits,
        1 | 4 | 8 => used,
        _ => 0,
    };
    let mut picture = Picture::new(width, height)?;
    let table = bytes.get(size..size + colours * 4)?;
    let stride = (width as usize * bits).div_ceil(32) * 4;
    let mask = (width as usize).div_ceil(32) * 4;
    let dots = size + colours * 4;
    let masks = dots + stride * height as usize;
    let mut any = false;
    for y in 0..height as usize {
        let line = Bytes::from(bytes, dots + y * stride).up_to(stride);
        let cut = Bytes::from(bytes, masks + y * mask).up_to(mask);
        for (x, px) in picture.row(height as usize - 1 - y).iter_mut().enumerate() {
            let at = |i: usize| line.get(i).copied().unwrap_or(0);
            let clear = cut.get(x / 8).is_some_and(|b| b >> (7 - x % 8) & 1 == 1);
            let whole = if clear { 0 } else { 255 };
            *px = match bits {
                24 => dot(at(x * 3 + 2), at(x * 3 + 1), at(x * 3), whole),
                32 => {
                    any |= at(x * 4 + 3) != 0;
                    dot(at(x * 4 + 2), at(x * 4 + 1), at(x * 4), at(x * 4 + 3))
                }
                _ => {
                    let per = 8 / bits;
                    let shift = 8 - bits * (x % per + 1);
                    let i = usize::from(at(x / per) >> shift) & ((1 << bits) - 1);
                    match table.get(i * 4..i * 4 + 3) {
                        Some(c) => dot(c[2], c[1], c[0], whole),
                        None => 0,
                    }
                }
            };
        }
    }
    // Four bytes a dot, and none of them says how solid it is: then the mask does.
    if bits == 32 && !any {
        for y in 0..height as usize {
            let line = Bytes::from(bytes, dots + y * stride).up_to(stride);
            let cut = Bytes::from(bytes, masks + y * mask).up_to(mask);
            for (x, px) in picture.row(height as usize - 1 - y).iter_mut().enumerate() {
                let clear = cut.get(x / 8).is_some_and(|b| b >> (7 - x % 8) & 1 == 1);
                if let Some(c) = line.get(x * 4..x * 4 + 3) {
                    *px = dot(c[2], c[1], c[0], if clear { 0 } else { 255 });
                }
            }
        }
    }
    Some(picture)
}

/// A bitmap without the heading of its file, with that heading put back.
pub(super) fn bare_bitmap(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut head = Bytes::new(bytes);
    let size = head.le32()?;
    head.skip(10);
    let (bits, packing) = (u32::from(head.le16()?), head.le32()?);
    let used = Bytes::from(bytes, 32).le32()?;
    let colours = match bits {
        1 | 4 | 8 if used == 0 => 1 << bits,
        _ => used.min(256),
    };
    let masks = if packing == 3 && size == 40 { 12 } else { 0 };
    let dots = 14 + size + masks + colours * 4;
    let mut file = Vec::with_capacity(14 + bytes.len());
    file.extend_from_slice(b"BM");
    file.extend_from_slice(&(14 + bytes.len() as u32).to_le_bytes());
    file.extend_from_slice(&[0; 4]);
    file.extend_from_slice(&dots.to_le_bytes());
    file.extend_from_slice(bytes);
    Some(file)
}
