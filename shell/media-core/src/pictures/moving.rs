//! Pictures that move: a GIF, read whole here, and a PNG that moves, taken apart into plain ones.

use super::{Bytes, Picture, dot};

/// How a frame leaves the picture for the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leaves {
    /// As it is.
    Itself,
    /// Empty where it was.
    Nothing,
    /// As it was before it.
    WhatWas,
}

/// Where a frame goes, for how long, and what it leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub for_ms: u32,
    pub leaves: Leaves,
    /// It is put over what is there, and not in its place.
    pub over: bool,
}

/// What shows of a picture that moves.
#[derive(Debug, Clone)]
pub struct Stage {
    pub shows: Picture,
    /// What the last frame leaves to be done before the next.
    last: Option<Place>,
    before: Option<Vec<u32>>,
}

impl Stage {
    pub fn new(width: u32, height: u32) -> Option<Self> {
        Some(Self {
            shows: Picture::new(width, height)?,
            last: None,
            before: None,
        })
    }

    /// Back to nothing, for the first frame.
    pub fn clear(&mut self) {
        self.shows.pixels.fill(0);
        self.last = None;
        self.before = None;
    }

    /// Puts a frame of `dots` in its place, after what the last one left.
    pub fn put(&mut self, place: Place, dots: &[u32]) {
        let (wide, high) = (self.shows.width, self.shows.height);
        if let Some(last) = self.last.take() {
            match last.leaves {
                Leaves::Itself => {}
                Leaves::Nothing => self.each_row(last, |row, _| row.fill(0)),
                Leaves::WhatWas => {
                    if let Some(before) = self.before.take() {
                        self.shows.pixels = before;
                    }
                }
            }
        }
        if place.leaves == Leaves::WhatWas {
            self.before = Some(self.shows.pixels.clone());
        }
        if place.x < wide && place.y < high {
            self.each_row(place, |row, y| {
                let from = y * place.width as usize;
                let Some(dots) = dots.get(from..from + row.len()) else {
                    return;
                };
                for (to, &px) in row.iter_mut().zip(dots) {
                    *to = if place.over { over(*to, px) } else { px };
                }
            });
        }
        self.last = Some(place);
    }

    fn each_row(&mut self, place: Place, mut put: impl FnMut(&mut [u32], usize)) {
        let from = place.x.min(self.shows.width) as usize;
        let to = place.x.saturating_add(place.width).min(self.shows.width) as usize;
        let end = place.y.saturating_add(place.height).min(self.shows.height);
        for (i, y) in (place.y..end).enumerate() {
            put(&mut self.shows.row(y as usize)[from..to], i);
        }
    }
}

fn over(under: u32, px: u32) -> u32 {
    match px >> 24 {
        255 => px,
        0 => under,
        a => {
            let rest = 255 - a;
            let part = |by: u32| ((under >> by & 255) * rest + 127) / 255 + (px >> by & 255);
            (0..4).fold(0, |all, i| all | part(i * 8).min(255) << (i * 8))
        }
    }
}

/// How long a frame shows: one told as nothing, or almost, shows as long as browsers show it.
const fn lasts(ms: u32) -> u32 {
    if ms <= 10 { 100 } else { ms }
}

/// A GIF, of which one frame is read at a time.
#[derive(Debug, Clone)]
pub struct Gif {
    bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Where each frame begins, and what was told of it before.
    frames: Vec<(usize, u32, Leaves, Option<u8>)>,
    table: std::ops::Range<usize>,
    /// How often it goes round; zero is for ever.
    pub rounds: u32,
}

impl Gif {
    pub fn read(bytes: Vec<u8>) -> Option<Self> {
        if !bytes.starts_with(b"GIF8") {
            return None;
        }
        let mut from = Bytes::from(&bytes, 6);
        let (width, height) = (u32::from(from.le16()?), u32::from(from.le16()?));
        let flags = from.u8()?;
        from.skip(2);
        let table = table(&mut from, flags);
        let (mut frames, mut rounds) = (Vec::new(), 1);
        let (mut ms, mut leaves, mut clear) = (100, Leaves::Itself, None);
        while let Some(kind) = from.u8() {
            match kind {
                0x21 => {
                    let what = from.u8()?;
                    let first = blocks(&mut from, |block, i| match (what, i, block) {
                        (0xF9, 0, &[flags, lo, hi, index, ..]) => {
                            ms = lasts(u32::from(u16::from_le_bytes([lo, hi])) * 10);
                            leaves = match flags >> 2 & 7 {
                                2 => Leaves::Nothing,
                                3 => Leaves::WhatWas,
                                _ => Leaves::Itself,
                            };
                            clear = (flags & 1 == 1).then_some(index);
                        }
                        (0xFF, 1, &[1, lo, hi, ..]) => {
                            rounds = u32::from(u16::from_le_bytes([lo, hi]));
                        }
                        _ => {}
                    });
                    if first.is_none() {
                        break;
                    }
                }
                0x2C => {
                    frames.push((from.at, ms, leaves, clear));
                    from.skip(8);
                    let flags = from.u8()?;
                    self::table(&mut from, flags);
                    from.skip(1);
                    if blocks(&mut from, |_, _| {}).is_none() {
                        break;
                    }
                    (ms, leaves, clear) = (100, Leaves::Itself, None);
                }
                _ => break,
            }
        }
        (!frames.is_empty() && width > 0 && height > 0).then_some(Self {
            width,
            height,
            frames,
            table,
            rounds,
            bytes,
        })
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// The dots of a frame, and where they go.
    pub fn frame(&self, i: usize) -> Option<(Place, Vec<u32>)> {
        let &(at, for_ms, leaves, clear) = self.frames.get(i)?;
        let mut from = Bytes::from(&self.bytes, at);
        let mut side = || from.le16().map(u32::from);
        let (x, y, width, height) = (side()?, side()?, side()?, side()?);
        let mut picture = Picture::new(width, height)?;
        let flags = from.u8()?;
        let own = table(&mut from, flags);
        let colours = &self.bytes[if own.is_empty() {
            self.table.clone()
        } else {
            own
        }];
        let mut packed = Vec::new();
        let least = u32::from(from.u8()?);
        blocks(&mut from, |block, _| packed.extend_from_slice(block));
        let dots = unpack(&packed, least, picture.pixels.len());
        let colour = |v: u8| {
            if Some(v) == clear {
                return 0;
            }
            match colours.get(usize::from(v) * 3..usize::from(v) * 3 + 3) {
                Some(c) => dot(c[0], c[1], c[2], 255),
                None => 0xFF00_0000,
            }
        };
        let wide = width as usize;
        // The rows of some come in four turns, each finer than the one before.
        let turns: &[(usize, usize)] = if flags & 0x40 != 0 {
            &[(0, 8), (4, 8), (2, 4), (1, 2)]
        } else {
            &[(0, 1)]
        };
        let rows = turns
            .iter()
            .flat_map(|&(first, step)| (first..height as usize).step_by(step));
        for (y, line) in rows.zip(dots.chunks(wide)) {
            for (px, &v) in picture.row(y).iter_mut().zip(line) {
                *px = colour(v);
            }
        }
        let place = Place {
            x,
            y,
            width,
            height,
            for_ms,
            leaves,
            over: true,
        };
        Some((place, picture.pixels))
    }
}

fn table(from: &mut Bytes<'_>, flags: u8) -> std::ops::Range<usize> {
    let len = if flags & 0x80 != 0 {
        3 * (2 << (flags & 7))
    } else {
        0
    };
    let at = from.at.min(from.all.len());
    from.skip(len);
    at..(at + len).min(from.all.len())
}

/// Goes over the pieces a part is written in. `None` when the file ends first.
fn blocks(from: &mut Bytes<'_>, mut each: impl FnMut(&[u8], usize)) -> Option<()> {
    for i in 0.. {
        let len = usize::from(from.u8()?);
        if len == 0 {
            break;
        }
        each(from.take(len)?, i);
    }
    Some(())
}

/// Undoes how a GIF packs: each code is a run of dots seen before and one more.
fn unpack(packed: &[u8], least: u32, most: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(most);
    if !(1..=11).contains(&least) {
        return out;
    }
    let (clear, end) = (1usize << least, (1usize << least) + 1);
    // Where each run begins in what is already open, and how long it is.
    let mut runs: Vec<(u32, u32)> = vec![(0, 0); 4_096];
    let (mut next, mut size) = (end + 1, least + 1);
    let mut last: Option<(usize, usize)> = None;
    let (mut bits, mut count) = (0u32, 0);
    let mut bytes = packed.iter();
    while out.len() < most {
        while count < size {
            let Some(&b) = bytes.next() else { return out };
            bits |= u32::from(b) << count;
            count += 8;
        }
        let code = (bits & ((1 << size) - 1)) as usize;
        bits >>= size;
        count -= size;
        if code == clear {
            (next, size, last) = (end + 1, least + 1, None);
            continue;
        }
        if code == end {
            break;
        }
        let at = out.len();
        if code < clear {
            out.push(code as u8);
        } else if code < next {
            let (from, len) = (runs[code].0 as usize, runs[code].1 as usize);
            out.extend_from_within(from..from + len);
        } else if let (true, Some((from, len))) = (code == next, last) {
            out.extend_from_within(from..from + len);
            out.push(out[at]);
        } else {
            break;
        }
        if let Some((from, len)) = last
            && next < 4_096
        {
            // The run before and the first dot of this one, which lie one after the other.
            runs[next] = (from as u32, len as u32 + 1);
            next += 1;
            if next == 1 << size && size < 12 {
                size += 1;
            }
        }
        last = Some((at, out.len() - at));
    }
    out.truncate(most);
    out
}

/// A PNG that moves: each of its frames as a PNG of its own, for whoever reads those.
#[derive(Debug, Clone)]
pub struct MovingPng {
    pub width: u32,
    pub height: u32,
    pub rounds: u32,
    bytes: Vec<u8>,
    /// The parts all frames share: how the colours are told.
    shared: Vec<std::ops::Range<usize>>,
    head: [u8; 13],
    frames: Vec<(Place, Vec<std::ops::Range<usize>>)>,
}

impl MovingPng {
    /// `None` too for one that does not move.
    pub fn read(bytes: Vec<u8>) -> Option<Self> {
        if !bytes.starts_with(b"\x89PNG\r\n\x1A\n") {
            return None;
        }
        let mut from = Bytes::from(&bytes, 8);
        let mut head = [0; 13];
        let (mut shared, mut rounds) = (Vec::new(), None);
        let mut frames: Vec<(Place, Vec<std::ops::Range<usize>>)> = Vec::new();
        while let (Some(len), Some(name)) = (from.be32(), from.take(4)) {
            let at = from.at;
            let Some(part) = from.take(len as usize) else {
                break;
            };
            from.skip(4);
            match name {
                b"IHDR" => head = part.try_into().ok()?,
                b"acTL" => rounds = Some(Bytes::from(part, 4).be32()?),
                b"PLTE" | b"tRNS" | b"gAMA" | b"sRGB" | b"iCCP" | b"cHRM" => {
                    shared.push(at - 8..from.at);
                }
                b"fcTL" => {
                    let mut told = Bytes::from(part, 4);
                    let (width, height) = (told.be32()?, told.be32()?);
                    let (x, y) = (told.be32()?, told.be32()?);
                    let (up, down) = (u32::from(told.be16()?), u32::from(told.be16()?));
                    let for_ms = lasts(up * 1_000 / if down == 0 { 100 } else { down });
                    let leaves = match told.u8()? {
                        1 => Leaves::Nothing,
                        2 => Leaves::WhatWas,
                        _ => Leaves::Itself,
                    };
                    let over = told.u8()? == 1;
                    let place = Place {
                        x,
                        y,
                        width,
                        height,
                        for_ms,
                        leaves,
                        over,
                    };
                    frames.push((place, Vec::new()));
                }
                b"IDAT" => {
                    if let Some((_, parts)) = frames.last_mut() {
                        parts.push(at..at + part.len());
                    }
                }
                b"fdAT" => frames.last_mut()?.1.push(at + 4..at + part.len()),
                b"IEND" => break,
                _ => {}
            }
        }
        let rounds = rounds?;
        frames.retain(|(place, parts)| {
            let dots = u64::from(place.width) * u64::from(place.height);
            !parts.is_empty() && dots > 0 && dots <= super::MOST_DOTS
        });
        let side =
            |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let (width, height) = (side(0), side(4));
        (frames.len() > 1).then_some(Self {
            width,
            height,
            rounds,
            bytes,
            shared,
            head,
            frames,
        })
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn frame(&self, i: usize) -> Option<(Place, Vec<u8>)> {
        let (place, parts) = self.frames.get(i)?;
        let mut png = b"\x89PNG\r\n\x1A\n".to_vec();
        let mut head = self.head;
        head[..4].copy_from_slice(&place.width.to_be_bytes());
        head[4..8].copy_from_slice(&place.height.to_be_bytes());
        part(&mut png, b"IHDR", &head);
        for range in &self.shared {
            png.extend_from_slice(&self.bytes[range.clone()]);
        }
        let mut data = Vec::new();
        for range in parts {
            data.extend_from_slice(&self.bytes[range.clone()]);
        }
        part(&mut png, b"IDAT", &data);
        part(&mut png, b"IEND", &[]);
        Some((*place, png))
    }
}

fn part(png: &mut Vec<u8>, name: &[u8; 4], inside: &[u8]) {
    png.extend_from_slice(&(inside.len() as u32).to_be_bytes());
    let from = png.len();
    png.extend_from_slice(name);
    png.extend_from_slice(inside);
    let mut sum = flate2::Crc::new();
    sum.update(&png[from..]);
    png.extend_from_slice(&sum.sum().to_be_bytes());
}
