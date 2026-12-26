//! Films written as nothing but what their decoder reads: H.264, H.265 and AV1. When each picture
//! is shown is worked out from what they say of themselves.

use std::io::{Read, Seek};

use super::matroska::{Frames, Shows, Track};
use super::{Old, Piece, Rewrapped, Turn};

/// Numbers written bit by bit. Past the end everything is zero.
pub(super) struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub(super) const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    pub(super) fn take(&mut self, count: u32) -> u32 {
        (0..count).fold(0, |all, _| {
            let bit = self
                .bytes
                .get(self.at / 8)
                .map_or(0, |b| b >> (7 - self.at % 8) & 1);
            self.at += 1;
            all << 1 | u32::from(bit)
        })
    }

    fn flag(&mut self) -> bool {
        self.take(1) == 1
    }

    fn skip(&mut self, count: usize) {
        self.at += count;
    }

    const fn is_over(&self) -> bool {
        self.at > self.bytes.len() * 8
    }

    /// A number told by how many zeros come before it.
    fn golomb(&mut self) -> u32 {
        let mut zeros = 0;
        while zeros < 32 && !self.flag() {
            zeros += 1;
        }
        if zeros == 32 {
            0
        } else {
            (1u32 << zeros) - 1 + self.take(zeros)
        }
    }

    fn signed(&mut self) -> i32 {
        let v = self.golomb();
        let size = v.div_ceil(2) as i32;
        if v % 2 == 1 { size } else { -size }
    }
}

/// A unit without the bytes put in so that no start code turns up inside it.
fn plain(unit: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(unit.len());
    for (i, &b) in unit.iter().enumerate() {
        if b != 3 || i < 2 || unit[i - 2..i] != [0, 0] {
            out.push(b);
        }
    }
    out
}

/// What a film says of itself at its start.
#[derive(Default, Clone)]
struct Heading {
    width: u32,
    height: u32,
    each_us: Option<i64>,
    /// How many bits the place of a picture in the order takes, and whether it is told at all.
    order_bits: Option<u32>,
    frame_bits: u32,
    whole_frames: bool,
    planes_apart: bool,
}

/// How many microseconds a picture lasts, out of a clock's `ticks` for each of its `rate`.
fn each_us(ticks: u32, rate: u32) -> Option<i64> {
    let us = i64::from(ticks) * 1_000_000 / i64::from(rate.max(1));
    (2_000..=2_000_000).contains(&us).then_some(us)
}

fn avc_heading(unit: &[u8]) -> Option<Heading> {
    let raw = plain(unit);
    let mut bits = Bits::new(&raw);
    bits.skip(8);
    let profile = bits.take(8);
    bits.skip(16);
    bits.golomb();
    let mut chroma = 1;
    let mut head = Heading::default();
    if matches!(
        profile,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    ) {
        chroma = bits.golomb();
        if chroma == 3 {
            head.planes_apart = bits.flag();
        }
        bits.golomb();
        bits.golomb();
        bits.skip(1);
        if bits.flag() {
            for i in 0..if chroma == 3 { 12 } else { 8 } {
                if bits.flag() {
                    let (mut last, mut next) = (8, 8);
                    for _ in 0..if i < 6 { 16 } else { 64 } {
                        if next != 0 {
                            next = (last + bits.signed() + 256) % 256;
                        }
                        last = if next == 0 { last } else { next };
                    }
                }
            }
        }
    }
    head.frame_bits = (bits.golomb() + 4).min(32);
    match bits.golomb() {
        0 => head.order_bits = Some((bits.golomb() + 4).min(32)),
        1 => {
            bits.skip(1);
            bits.signed();
            bits.signed();
            for _ in 0..bits.golomb().min(255) {
                bits.signed();
            }
        }
        _ => {}
    }
    bits.golomb();
    bits.skip(1);
    let (wide, high) = (bits.golomb() + 1, bits.golomb() + 1);
    head.whole_frames = bits.flag();
    if !head.whole_frames {
        bits.skip(1);
    }
    bits.skip(1);
    let rows = if head.whole_frames { 1 } else { 2 };
    (head.width, head.height) = (wide.checked_mul(16)?, high.checked_mul(16 * rows)?);
    if bits.flag() {
        let (x, y) = match chroma {
            1 => (2, 2 * rows),
            2 => (2, rows),
            _ => (1, rows),
        };
        let mut cut = |by: u32| bits.golomb().checked_add(bits.golomb())?.checked_mul(by);
        let (left, top) = (cut(x)?, cut(y)?);
        head.width = head.width.checked_sub(left)?;
        head.height = head.height.checked_sub(top)?;
    }
    if bits.flag() {
        if bits.flag() && bits.take(8) == 255 {
            bits.skip(32);
        }
        if bits.flag() {
            bits.skip(1);
        }
        if bits.flag() {
            bits.skip(4);
            if bits.flag() {
                bits.skip(24);
            }
        }
        if bits.flag() {
            bits.golomb();
            bits.golomb();
        }
        if bits.flag() {
            // Its clock counts halves of a picture.
            let (ticks, rate) = (bits.take(32), bits.take(32));
            head.each_us = each_us(ticks.saturating_mul(2), rate);
        }
    }
    (!bits.is_over() && head.width > 0 && head.height > 0).then_some(head)
}

/// What the size of a picture is, for a track that tells it only to its decoder.
pub(super) fn size_of(codec: &str, private: &[u8]) -> Option<(u32, u32)> {
    let unit = |at: usize| {
        let len = u16::from_be_bytes([*private.get(at)?, *private.get(at + 1)?]);
        private.get(at + 2..at + 2 + usize::from(len))
    };
    let head = match codec {
        "V_MPEG4/ISO/AVC" => avc_heading(unit(6)?)?,
        "V_MPEGH/ISO/HEVC" => {
            let mut at = 23;
            loop {
                let kind = private.get(at)? & 0x3F;
                let first = unit(at + 3)?;
                if kind == 33 {
                    break hevc_heading(first)?;
                }
                at += 5 + first.len();
            }
        }
        _ => return None,
    };
    Some((head.width, head.height))
}

/// The rate and the channels of an AAC, out of what tells its decoder of it.
pub(super) fn aac(private: &[u8]) -> Option<(f64, u32)> {
    const RATES: [u32; 13] = [
        96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
        8_000, 7_350,
    ];
    let mut bits = Bits::new(private);
    if bits.take(5) == 31 {
        bits.skip(6);
    }
    let rate = match bits.take(4) {
        15 => bits.take(24),
        i => *RATES.get(i as usize)?,
    };
    let channels = match bits.take(4) {
        7 => 8,
        0 => 2,
        n => n,
    };
    Some((rate.into(), channels))
}

/// A picture of the film, before it is known when it is shown.
struct Picture {
    /// Its units: where each begins and ends.
    units: (usize, usize),
    order: i64,
    key: bool,
}

/// Puts the pictures into frames. Between one start and the next, those with a smaller place in
/// the order are shown first.
fn shown(pictures: &[(Picture, bool)], units: &[(u64, u64)], each_us: i64) -> Frames {
    let mut frames = Frames::default();
    let mut from = 0;
    while from < pictures.len() {
        let len = pictures[from + 1..]
            .iter()
            .position(|p| p.1)
            .map_or(pictures.len() - from, |past| past + 1);
        let run = &pictures[from..from + len];
        let mut order: Vec<usize> = (0..len).collect();
        order.sort_by_key(|&i| run[i].0.order);
        let mut place = vec![0; len];
        for (at, i) in order.into_iter().enumerate() {
            place[i] = at;
        }
        for ((picture, _), place) in run.iter().zip(place) {
            frames.begin(0, (from + place) as i64 * each_us, picture.key);
            for &(at, end) in &units[picture.units.0..picture.units.1] {
                frames.add_made(&((end - at) as u32).to_be_bytes());
                frames.add(Piece::Old {
                    at,
                    len: end - at,
                    turn: Turn::Same,
                });
            }
        }
        from += len;
    }
    frames
}

/// Where each unit begins and ends. Between two of them there may be a zero too many.
fn stretches(old: &mut Old<'_, impl Read + Seek>) -> Vec<(u64, u64)> {
    let starts: Vec<u64> = old.units().into_iter().map(|u| u.0).collect();
    let mut all = Vec::with_capacity(starts.len());
    for (i, &at) in starts.iter().enumerate() {
        let mut end = starts.get(i + 1).map_or(old.len, |next| next - 3);
        while end > at + 1 && old.get(end - 1, 1) == Some(&[0]) {
            end -= 1;
        }
        all.push((at, end));
    }
    all
}

pub(super) fn avc(old: &mut Old<'_, impl Read + Seek>) -> Option<Rewrapped> {
    let units = stretches(old);
    let mut head: Option<Heading> = None;
    let (mut first, mut second): (Vec<u8>, Vec<Vec<u8>>) = (Vec::new(), Vec::new());
    let mut pictures: Vec<(Picture, bool)> = Vec::new();
    // Where the units of the picture being read begin, and whether it has any of the film yet.
    let (mut from, mut open) = (0, false);
    // Of the last picture others are told by: its place in the order, the upper part and the lower.
    let (mut upper, mut lower) = (0i64, 0i64);
    let mut last_half: Option<(u32, bool)> = None;
    for (i, &(at, end)) in units.iter().enumerate() {
        let raw = old.up_to(at, ((end - at) as usize).min(64)).to_vec();
        let kind = raw.first()? & 0x1F;
        match kind {
            7 => {
                let whole = old.get(at, usize::try_from(end - at).ok()?)?.to_vec();
                if head.is_none() {
                    head = avc_heading(&whole);
                    first = whole;
                }
            }
            8 => {
                let whole = old.get(at, usize::try_from(end - at).ok()?)?.to_vec();
                if second.len() < 32 && !second.contains(&whole) {
                    second.push(whole);
                }
            }
            1 | 5 => {
                let head = head.as_ref()?;
                let raw = plain(&raw);
                let mut bits = Bits::new(&raw);
                bits.skip(8);
                // A slice that is not the first of its picture goes on with it.
                if bits.golomb() != 0 {
                    continue;
                }
                bits.golomb();
                bits.golomb();
                if head.planes_apart {
                    bits.skip(2);
                }
                let frame = bits.take(head.frame_bits);
                let half = (!head.whole_frames && bits.flag()).then(|| bits.flag());
                if kind == 5 {
                    bits.golomb();
                }
                if let (Some(half), Some((of, other))) = (half, last_half)
                    && frame == of
                    && half != other
                {
                    last_half = None;
                    if let Some((picture, _)) = pictures.last_mut() {
                        picture.units.1 = i + 1;
                        from = i + 1;
                    }
                    continue;
                }
                last_half = half.map(|half| (frame, half));
                let order = head.order_bits.map_or(pictures.len() as i64, |count| {
                    let low = i64::from(bits.take(count));
                    let round = 1i64 << count;
                    if kind == 5 {
                        (upper, lower) = (0, 0);
                    }
                    let high = if low < lower && lower - low >= round / 2 {
                        upper + round
                    } else if low > lower && low - lower > round / 2 {
                        upper - round
                    } else {
                        upper
                    };
                    if raw[0] >> 5 & 3 != 0 {
                        (upper, lower) = (high, low);
                    }
                    high + low
                });
                let key = kind == 5;
                pictures.push((
                    Picture {
                        units: (from, i + 1),
                        order,
                        key,
                    },
                    key,
                ));
                open = true;
            }
            _ => {}
        }
        if matches!(kind, 1..=5) && open {
            if let Some((picture, _)) = pictures.last_mut() {
                picture.units.1 = i + 1;
            }
            from = i + 1;
        }
    }
    let head = head?;
    // The first picture has to be whole.
    let mut private = vec![
        1,
        *first.get(1)?,
        *first.get(2)?,
        *first.get(3)?,
        0xFF,
        0xE1,
    ];
    private.extend_from_slice(&u16::try_from(first.len()).ok()?.to_be_bytes());
    private.extend_from_slice(&first);
    private.push(second.len() as u8);
    for one in &second {
        private.extend_from_slice(&u16::try_from(one.len()).ok()?.to_be_bytes());
        private.extend_from_slice(one);
    }
    let each = head.each_us.unwrap_or(40_000);
    // A film that never starts over is told by the pictures that are whole.
    let length = pictures.len() as i64 * each;
    let shows = Shows::Film {
        width: head.width,
        height: head.height,
    };
    let track = Track {
        codec: "V_MPEG4/ISO/AVC",
        private,
        shows,
    };
    shown(&pictures, &units, each).wrap(&[track], length)
}

fn hevc_heading(unit: &[u8]) -> Option<Heading> {
    let raw = plain(unit);
    let mut bits = Bits::new(&raw);
    bits.skip(16 + 4);
    let layers = bits.take(3);
    bits.skip(1 + 96);
    let mut parts = 0;
    for _ in 0..layers {
        parts += bits.take(1) as usize * 88 + bits.take(1) as usize * 8;
    }
    if layers > 0 {
        bits.skip((8 - layers as usize) * 2);
    }
    bits.skip(parts);
    bits.golomb();
    let mut head = Heading::default();
    let chroma = bits.golomb();
    if chroma == 3 {
        head.planes_apart = bits.flag();
    }
    (head.width, head.height) = (bits.golomb(), bits.golomb());
    if bits.flag() {
        let (x, y) = match chroma {
            1 => (2, 2),
            2 => (2, 1),
            _ => (1, 1),
        };
        let mut cut = |by: u32| bits.golomb().checked_add(bits.golomb())?.checked_mul(by);
        let (left, top) = (cut(x)?, cut(y)?);
        head.width = head.width.checked_sub(left)?;
        head.height = head.height.checked_sub(top)?;
    }
    bits.golomb();
    bits.golomb();
    let order = (bits.golomb() + 4).min(16);
    head.order_bits = Some(order);
    head.each_us = hevc_rate(&mut bits, layers, order);
    (head.width > 0 && head.height > 0).then_some(head)
}

/// The rate stands far on, after everything about how the picture is packed.
fn hevc_rate(bits: &mut Bits<'_>, layers: u32, order: u32) -> Option<i64> {
    let from = if bits.flag() { 0 } else { layers };
    for _ in from..=layers {
        for _ in 0..3 {
            bits.golomb();
        }
    }
    for _ in 0..6 {
        bits.golomb();
    }
    if bits.flag() && bits.flag() {
        for size in 0..4 {
            for _ in 0..if size == 3 { 2 } else { 6 } {
                if bits.flag() {
                    if size > 1 {
                        bits.signed();
                    }
                    for _ in 0..64.min(1 << (4 + size * 2)) {
                        bits.signed();
                    }
                } else {
                    bits.golomb();
                }
            }
        }
    }
    bits.skip(2);
    if bits.flag() {
        bits.skip(8);
        bits.golomb();
        bits.golomb();
        bits.skip(1);
    }
    let sets = bits.golomb().min(64) as usize;
    let mut sizes: Vec<u32> = Vec::with_capacity(sets);
    for i in 0..sets {
        let size = if i > 0 && bits.flag() {
            bits.skip(1);
            bits.golomb();
            let mut kept = 0;
            for _ in 0..=sizes[i - 1] {
                let used = bits.flag();
                if used || bits.flag() {
                    kept += 1;
                }
            }
            kept
        } else {
            let (before, after) = (bits.golomb().min(16), bits.golomb().min(16));
            for _ in 0..before + after {
                bits.golomb();
                bits.skip(1);
            }
            before + after
        };
        sizes.push(size.min(32));
    }
    if bits.flag() {
        for _ in 0..bits.golomb().min(32) {
            bits.skip(order as usize + 1);
        }
    }
    bits.skip(2);
    if !bits.flag() {
        return None;
    }
    if bits.flag() && bits.take(8) == 255 {
        bits.skip(32);
    }
    if bits.flag() {
        bits.skip(1);
    }
    if bits.flag() {
        bits.skip(4);
        if bits.flag() {
            bits.skip(24);
        }
    }
    if bits.flag() {
        bits.golomb();
        bits.golomb();
    }
    bits.skip(3);
    if bits.flag() {
        for _ in 0..4 {
            bits.golomb();
        }
    }
    if !bits.flag() {
        return None;
    }
    let (ticks, rate) = (bits.take(32), bits.take(32));
    (!bits.is_over()).then(|| each_us(ticks, rate))?
}

pub(super) fn hevc(old: &mut Old<'_, impl Read + Seek>) -> Option<Rewrapped> {
    let units = stretches(old);
    let mut head: Option<Heading> = None;
    let mut told: [Vec<Vec<u8>>; 3] = Default::default();
    // What the last of the three says, that the head of a slice depends on.
    let (mut has_output, mut extra) = (false, 0);
    let mut pictures: Vec<(Picture, bool)> = Vec::new();
    let mut from = 0;
    let (mut upper, mut lower) = (0i64, 0i64);
    for (i, &(at, end)) in units.iter().enumerate() {
        let raw = old.up_to(at, ((end - at) as usize).min(64)).to_vec();
        let (kind, layer) = (raw.first()? >> 1 & 0x3F, raw.get(1).map_or(0, |b| b & 7));
        if (32..=34).contains(&kind) {
            let whole = old.get(at, usize::try_from(end - at).ok()?)?.to_vec();
            if kind == 33 && head.is_none() {
                head = hevc_heading(&whole);
            }
            if kind == 34 {
                let raw = plain(&whole);
                let mut bits = Bits::new(&raw);
                bits.skip(16);
                bits.golomb();
                bits.golomb();
                bits.skip(1);
                (has_output, extra) = (bits.flag(), bits.take(3));
            }
            let all = &mut told[usize::from(kind - 32)];
            if all.len() < 16 && !all.contains(&whole) {
                all.push(whole);
            }
            continue;
        }
        if kind >= 32 {
            continue;
        }
        if raw.get(2)? & 0x80 == 0 {
            // More of the same picture.
            if let Some((picture, _)) = pictures.last_mut() {
                picture.units.1 = i + 1;
                from = i + 1;
            }
            continue;
        }
        let head = head.as_ref()?;
        let raw = plain(&raw);
        let mut bits = Bits::new(&raw);
        bits.skip(17);
        let whole = (16..=23).contains(&kind);
        if whole {
            bits.skip(1);
        }
        bits.golomb();
        bits.skip(extra as usize);
        bits.golomb();
        if has_output {
            bits.skip(1);
        }
        if head.planes_apart {
            bits.skip(2);
        }
        let starts = (16..=20).contains(&kind) || pictures.is_empty();
        let count = head.order_bits?;
        let low = if matches!(kind, 19 | 20) {
            0
        } else {
            i64::from(bits.take(count))
        };
        let round = 1i64 << count;
        let high = if starts {
            0
        } else if low < lower && lower - low >= round / 2 {
            upper + round
        } else if low > lower && low - lower > round / 2 {
            upper - round
        } else {
            upper
        };
        // Those others are not told by do not count: the ones left out when a seek comes here.
        if layer == 1 && !(6..=9).contains(&kind) && (kind >= 16 || kind % 2 == 1) {
            (upper, lower) = (high, low);
        }
        let picture = Picture {
            units: (from, i + 1),
            order: high + low,
            key: whole,
        };
        pictures.push((picture, starts));
        from = i + 1;
    }
    let head = head?;
    let whole = plain(told[1].first()?);
    // Its profile stands in the first twelve bytes after the heading of the unit and one more.
    let mut private = vec![1];
    private.extend_from_slice(whole.get(3..15)?);
    private.extend_from_slice(&[0xF0, 0, 0xFC, 0xFD]);
    let ten = private[1] & 0x1F == 2;
    let depth = if ten { 0xFA } else { 0xF8 };
    private.extend_from_slice(&[depth, depth, 0, 0, 0x0F, 3]);
    for (i, all) in told.iter().enumerate() {
        private.push(0xA0 + i as u8);
        private.extend_from_slice(&(all.len() as u16).to_be_bytes());
        for one in all {
            private.extend_from_slice(&u16::try_from(one.len()).ok()?.to_be_bytes());
            private.extend_from_slice(one);
        }
    }
    let each = head.each_us.unwrap_or(40_000);
    let length = pictures.len() as i64 * each;
    let shows = Shows::Film {
        width: head.width,
        height: head.height,
    };
    let track = Track {
        codec: "V_MPEGH/ISO/HEVC",
        private,
        shows,
    };
    shown(&pictures, &units, each).wrap(&[track], length)
}

/// What an AV1 says of itself where a film may start.
pub(super) struct Av1 {
    pub private: Vec<u8>,
    pub size: (u32, u32),
}

/// The kind of a unit of AV1, where what is in it begins, and where it ends.
fn av1_unit(bytes: &[u8]) -> Option<(u8, usize, usize)> {
    let head = *bytes.first()?;
    let mut at = 1 + usize::from(head >> 2 & 1);
    if head & 2 == 0 {
        return Some((head >> 3 & 15, at, bytes.len()));
    }
    let mut size = 0usize;
    for i in 0..8 {
        let b = *bytes.get(at)?;
        at += 1;
        size |= usize::from(b & 0x7F) << (i * 7);
        if b & 0x80 == 0 {
            return Some((head >> 3 & 15, at, at.checked_add(size)?));
        }
    }
    None
}

pub(super) fn av1_heading(bytes: &[u8]) -> Option<Av1> {
    let mut rest = bytes;
    loop {
        let (kind, from, end) = av1_unit(rest)?;
        if kind == 1 {
            let whole = rest.get(..end)?;
            return av1_private(&whole[from..], whole);
        }
        // A picture before it: no film starts here.
        if matches!(kind, 3 | 6) {
            return None;
        }
        rest = rest.get(end..)?;
    }
}

fn av1_private(raw: &[u8], whole: &[u8]) -> Option<Av1> {
    let mut bits = Bits::new(raw);
    let profile = bits.take(3);
    bits.skip(1);
    let (mut level, mut tier) = (0, 0);
    if bits.flag() {
        level = bits.take(5);
    } else {
        let mut decoder = None;
        if bits.flag() {
            bits.skip(64);
            if bits.flag() {
                bits.golomb();
            }
            if bits.flag() {
                decoder = Some(bits.take(5) + 1);
                bits.skip(32 + 10);
            }
        }
        let shows = bits.flag();
        for i in 0..=bits.take(5) {
            bits.skip(12);
            let one = bits.take(5);
            let high = if one > 7 { bits.take(1) } else { 0 };
            if i == 0 {
                (level, tier) = (one, high);
            }
            if let Some(count) = decoder
                && bits.flag()
            {
                bits.skip(count as usize * 2 + 1);
            }
            if shows && bits.flag() {
                bits.skip(4);
            }
        }
    }
    let (wide, high) = (bits.take(4) + 1, bits.take(4) + 1);
    let size = (bits.take(wide) + 1, bits.take(high) + 1);
    // The usual colours: four values of brightness for each of colour, of eight bits.
    let mut private = vec![
        0x81,
        (profile << 5 | level) as u8,
        (tier << 7 | 0x0C) as u8,
        0,
    ];
    private.extend_from_slice(whole);
    (!bits.is_over()).then_some(Av1 { private, size })
}

pub(super) fn av1(old: &mut Old<'_, impl Read + Seek>) -> Option<Rewrapped> {
    const EACH_US: i64 = 40_000;
    let mut frames = Frames::default();
    let (mut at, mut track) = (0, None);
    let mut open = false;
    while at < old.len {
        let near = old.up_to(at, 4_096);
        let (kind, _, end) = av1_unit(near)?;
        if kind == 2 {
            open = false;
        } else {
            if !open {
                let heading = av1_heading(near);
                frames.begin(0, frames.frames.len() as i64 * EACH_US, heading.is_some());
                if let (Some(heading), None) = (heading, &track) {
                    let (width, height) = heading.size;
                    let shows = Shows::Film { width, height };
                    track = Some(Track {
                        codec: "V_AV1",
                        private: heading.private,
                        shows,
                    });
                }
                open = true;
            }
            frames.add(Piece::Old {
                at,
                len: end as u64,
                turn: Turn::Same,
            });
        }
        at += end as u64;
        if at > old.len {
            return None;
        }
    }
    let length = frames.frames.len() as i64 * EACH_US;
    frames.wrap(&[track?], length)
}
