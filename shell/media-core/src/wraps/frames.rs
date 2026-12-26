//! Films and sounds whose frames tell their own length: Flash's, a camera's tape, and streams that
//! were written with no wrapping at all.

use std::io::{Read, Seek};

use super::matroska::{Frames, Shows, Track};
use super::units::{self, Bits};
use super::{Old, Piece, Rewrapped, Turn};

const fn same(at: u64, len: u64) -> Piece {
    Piece::Old {
        at,
        len,
        turn: Turn::Same,
    }
}

/// Flash's film, with the picture and the sound that newer ones have. The older ones, of before
/// 2007, need decoders the system has not.
pub(super) fn flash(old: &mut Old<'_, impl Read + Seek>) -> Option<Rewrapped> {
    let mut at = u64::from(old.be32(5)?) + 4;
    let mut frames = Frames::default();
    let (mut film, mut sound): (Option<Track>, Option<Track>) = (None, None);
    // The order in which the tracks turn up is theirs: what comes first is the first.
    let mut order: Vec<bool> = Vec::new();
    let mut last = 0;
    while let Some(head) = old.get(at, 11) {
        let (kind, size) = (
            head[0] & 0x1F,
            u32::from_be_bytes([0, head[1], head[2], head[3]]),
        );
        let time = u32::from_be_bytes([head[7], head[4], head[5], head[6]]);
        let from = at + 11;
        at = from + u64::from(size) + 4;
        let raw = old.up_to(from, (size as usize).min(16)).to_vec();
        if from + u64::from(size) > old.len || raw.len() < 2 {
            continue;
        }
        let whole = |old: &mut Old<'_, _>, skip: usize| {
            old.get(from + skip as u64, size as usize - skip)
                .map(<[u8]>::to_vec)
        };
        match kind {
            9 => {
                let key = raw[0] >> 4 & 7 == 1;
                // Newer ones name the picture's kind with four letters.
                let (codec, step, skip) = if raw[0] & 0x80 != 0 {
                    let codec = match raw.get(1..5)? {
                        b"avc1" => "V_MPEG4/ISO/AVC",
                        b"hvc1" => "V_MPEGH/ISO/HEVC",
                        b"av01" => "V_AV1",
                        b"vp09" => "V_VP9",
                        _ => return None,
                    };
                    let has_offset = raw[0] & 15 == 1 && matches!(&raw[1..5], b"avc1" | b"hvc1");
                    (codec, raw[0] & 15, if has_offset { 8 } else { 5 })
                } else {
                    let codec = match raw[0] & 15 {
                        7 => "V_MPEG4/ISO/AVC",
                        12 => "V_MPEGH/ISO/HEVC",
                        _ => return None,
                    };
                    (codec, raw[1], 5)
                };
                match step {
                    0 if film.is_none() => {
                        let private = whole(old, skip)?;
                        let (width, height) = units::size_of(codec, &private).unwrap_or((640, 360));
                        let shows = Shows::Film { width, height };
                        film = Some(Track {
                            codec,
                            private,
                            shows,
                        });
                        order.push(true);
                    }
                    1 | 3 if size as usize > skip => {
                        // How much later than it is decoded the picture is shown.
                        let late = if skip == 8 || raw[0] & 0x80 == 0 {
                            let at = skip - 3;
                            let b = raw.get(at..at + 3)?;
                            i32::from_be_bytes([b[0], b[1], b[2], 0]) >> 8
                        } else {
                            0
                        };
                        let Some(track) = order.iter().position(|&film| film) else {
                            continue;
                        };
                        let time = i64::from(time) + i64::from(late);
                        last = last.max(time);
                        frames.begin(track, time * 1_000, key);
                        frames.add(same(from + skip as u64, u64::from(size) - skip as u64));
                    }
                    _ => {}
                }
            }
            8 => {
                let (kind, stereo) = (raw[0] >> 4, u32::from(raw[0] & 1) + 1);
                let rate = [5_512.5, 11_025.0, 22_050.0, 44_100.0][usize::from(raw[0] >> 2 & 3)];
                let skip = match kind {
                    2 => 1,
                    10 => 2,
                    _ => continue,
                };
                if sound.is_none() {
                    let track = if kind == 10 {
                        if raw[1] != 0 {
                            continue;
                        }
                        let private = whole(old, 2)?;
                        let (rate, channels) = units::aac(&private)?;
                        Track {
                            codec: "A_AAC",
                            private,
                            shows: Shows::Sound { rate, channels },
                        }
                    } else {
                        let shows = Shows::Sound {
                            rate,
                            channels: stereo,
                        };
                        Track {
                            codec: "A_MPEG/L3",
                            private: Vec::new(),
                            shows,
                        }
                    };
                    sound = Some(track);
                    order.push(false);
                }
                if (kind == 10 && raw[1] == 0) || size as usize <= skip {
                    continue;
                }
                let track = order.iter().position(|&film| !film)?;
                last = last.max(time.into());
                frames.begin(track, i64::from(time) * 1_000, true);
                frames.add(same(from + skip as u64, u64::from(size) - skip as u64));
            }
            _ => {}
        }
    }
    let tracks: Vec<Track> = order
        .into_iter()
        .filter_map(|is_film| if is_film { film.take() } else { sound.take() })
        .collect();
    frames.wrap(&tracks, last * 1_000)
}

/// Frames of VP8, VP9 or AV1 as their encoders write them.
pub(super) fn ivf(old: &mut Old<'_, impl Read + Seek>) -> Option<Rewrapped> {
    let head: [u8; 32] = old.get(0, 32)?.try_into().ok()?;
    let codec = match &head[8..12] {
        b"VP80" => "V_VP8",
        b"VP90" => "V_VP9",
        b"AV01" => "V_AV1",
        _ => return None,
    };
    let (width, height) = (old.le16(12)?, old.le16(14)?);
    let (rate, scale) = (
        i64::from(old.le32(16)?.max(1)),
        i64::from(old.le32(20)?.max(1)),
    );
    let mut at = u64::from(old.le16(6)?.max(32));
    let mut frames = Frames::default();
    let (mut private, mut last) = (Vec::new(), 0);
    while let Some(raw) = old.get(at, 12) {
        let size = u64::from(u32::from_le_bytes(raw[..4].try_into().ok()?));
        let time = i64::try_from(u64::from_le_bytes(raw[4..12].try_into().ok()?)).ok()?;
        let from = at + 12;
        at = from + size;
        if size == 0 || at > old.len {
            break;
        }
        let first = old.up_to(from, size.min(256) as usize);
        let key = match codec {
            "V_VP8" => first[0] & 1 == 0,
            "V_VP9" => {
                let mut bits = Bits::new(first);
                let profile = bits.take(4) & 3;
                bits.take(u32::from(profile == 3));
                bits.take(1) == 0 && bits.take(1) == 0
            }
            _ => {
                let heading = units::av1_heading(first);
                if let (Some(heading), true) = (&heading, private.is_empty()) {
                    private.clone_from(&heading.private);
                }
                heading.is_some()
            }
        };
        let time = time.checked_mul(1_000_000)?.checked_mul(scale)? / rate;
        last = last.max(time + 1_000_000 * scale / rate);
        frames.begin(0, time, key);
        frames.add(same(from, size));
    }
    let shows = Shows::Film {
        width: width.into(),
        height: height.into(),
    };
    frames.wrap(
        &[Track {
            codec,
            private,
            shows,
        }],
        last,
    )
}

/// Dolby's five channels, as a disc keeps them.
pub(super) fn ac3(old: &mut Old<'_, impl Read + Seek>) -> Option<Rewrapped> {
    const KBPS: [u64; 19] = [
        32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576, 640,
    ];
    let mut frames = Frames::default();
    let (mut at, mut samples, mut shows) = (0, 0i64, None);
    while let Some(raw) = old.get(at, 8) {
        if raw[..2] != [0x0B, 0x77] {
            let near = old.up_to(at + 1, 1 << 16);
            match near.windows(2).position(|w| w == [0x0B, 0x77]) {
                Some(past) => at += 1 + past as u64,
                None => break,
            }
            continue;
        }
        let (rate, code) = (raw[4] >> 6, raw[4] & 0x3F);
        // Above ten it is the newer kind, which the system cannot decode.
        if raw[5] >> 3 > 10 || rate == 3 || code >= 38 {
            if frames.frames.is_empty() {
                return None;
            }
            at += 2;
            continue;
        }
        let kbps = KBPS[usize::from(code / 2)];
        let (hertz, words) = match rate {
            0 => (48_000, kbps * 2),
            1 => (44_100, kbps * 96_000 / 44_100 + u64::from(code & 1)),
            _ => (32_000, kbps * 3),
        };
        if shows.is_none() {
            let mut bits = Bits::new(&raw[6..8]);
            let mode = bits.take(3);
            bits.take(match mode {
                2 | 3 => 2,
                1 | 0 => 0,
                _ => (mode & 1) * 2 + 2,
            });
            let channels = [2, 1, 2, 3, 3, 4, 4, 5][mode as usize] + bits.take(1);
            shows = Some(Shows::Sound {
                rate: f64::from(hertz),
                channels,
            });
        }
        if at + words * 2 > old.len {
            break;
        }
        frames.begin(0, samples * 1_000_000 / i64::from(hertz), true);
        frames.add(same(at, words * 2));
        samples += 1_536;
        at += words * 2;
        if at + 8 > old.len {
            break;
        }
    }
    let shows = shows?;
    let Shows::Sound { rate, .. } = shows else {
        return None;
    };
    let length = samples * 1_000_000 / rate as i64;
    frames.wrap(
        &[Track {
            codec: "A_AC3",
            private: Vec::new(),
            shows,
        }],
        length,
    )
}

/// JPEGs one after the other. Nothing says how many a second: as many as a camera's.
pub(super) fn motion_jpeg(old: &mut Old<'_, impl Read + Seek>) -> Option<Rewrapped> {
    const EACH_US: i64 = 40_000;
    let mut frames = Frames::default();
    let (mut from, mut size) = (0, None);
    while old.get(from, 3).is_some_and(|raw| raw[..2] == [0xFF, 0xD8]) {
        let Some(end) = end_of_jpeg(old, from + 2, &mut size) else {
            break;
        };
        frames.begin(0, frames.frames.len() as i64 * EACH_US, true);
        frames.add(same(from, end - from));
        from = end;
        // Some writers fill up to a round place.
        while old.get(from, 1) == Some(&[0]) {
            from += 1;
        }
    }
    let length = frames.frames.len() as i64 * EACH_US;
    let (width, height) = size?;
    let shows = Shows::Film { width, height };
    frames.wrap(
        &[Track {
            codec: "V_MJPEG",
            private: Vec::new(),
            shows,
        }],
        length,
    )
}

fn end_of_jpeg(
    old: &mut Old<'_, impl Read + Seek>,
    mut at: u64,
    size: &mut Option<(u32, u32)>,
) -> Option<u64> {
    loop {
        let raw = old.get(at, 2)?;
        if raw[0] != 0xFF {
            return None;
        }
        let mark = raw[1];
        at += 2;
        match mark {
            0xD9 => return Some(at),
            0xFF => at -= 1,
            0x01 | 0xD0..=0xD8 => {}
            _ => {
                let raw = old.get(at, 7)?;
                let len = u16::from_be_bytes([raw[0], raw[1]]);
                if matches!(mark, 0xC0..=0xC2) {
                    let side = |i: usize| u32::from(u16::from_be_bytes([raw[i], raw[i + 1]]));
                    size.get_or_insert((side(5), side(3)));
                }
                at += u64::from(len);
                if mark != 0xDA {
                    continue;
                }
                // The dots themselves: they end where a mark comes that is not one of theirs.
                loop {
                    let part = old.up_to(at, 1 << 16);
                    let mark = part
                        .windows(2)
                        .position(|w| w[0] == 0xFF && !matches!(w[1], 0 | 0xD0..=0xD7 | 0xFF));
                    match mark {
                        Some(past) => {
                            at += past as u64;
                            break;
                        }
                        None if part.len() < 2 => return None,
                        None => at += part.len() as u64 - 1,
                    }
                }
            }
        }
    }
}

/// The picture of a disc or of an old broadcast, with no sound.
pub(super) fn mpeg(old: &mut Old<'_, impl Read + Seek>) -> Option<Rewrapped> {
    let raw: [u8; 5] = old.get(4, 5)?.try_into().ok()?;
    let mut bits = Bits::new(&raw);
    let (width, height) = (bits.take(12), bits.take(12));
    bits.take(4);
    let each_us = match bits.take(4) {
        1 => 41_708,
        2 => 41_667,
        4 => 33_367,
        5 => 33_333,
        6 => 20_000,
        7 => 16_683,
        8 => 16_667,
        _ => 40_000,
    };
    let units = old.units();
    let newer = units.get(1).is_some_and(|u| u.1 == 0xB5);
    let head = units.iter().find(|u| matches!(u.1, 0xB8 | 0))?.0 - 3;
    let private = old.get(0, usize::try_from(head).ok()?)?.to_vec();

    let mut frames = Frames::default();
    // Where the frame being read begins, and what is known of it.
    let mut from = 0;
    let mut open: Option<(i64, bool)> = None;
    let (mut group, mut shown, mut half) = (0i64, 0i64, false);
    let mut sliced = false;
    let mut close = |from: u64, to: u64, what: Option<(i64, bool)>| {
        if let Some((order, key)) = what {
            frames.begin(0, order * each_us, key);
            frames.add(same(from, to - from));
        }
    };
    for (at, code) in units {
        match code {
            0xB3 | 0xB8 | 0 if sliced => {
                let raw = if code == 0 { old.get(at + 1, 2) } else { None };
                let order = raw.map(|b| i64::from(b[0]) << 2 | i64::from(b[1] >> 6));
                // The other half of the same picture: its odd rows, or its even ones.
                let second =
                    half && order.is_some() && order.map(|o| group + o) == open.map(|o| o.0);
                sliced = false;
                if second {
                    half = false;
                    continue;
                }
                close(from, at - 3, open.take());
                from = at - 3;
            }
            _ => {}
        }
        match code {
            0xB8 => group = shown,
            0 if open.is_none() => {
                let b = old.get(at + 1, 2)?;
                let order = i64::from(b[0]) << 2 | i64::from(b[1] >> 6);
                open = Some((group + order, b[1] >> 3 & 7 == 1));
                shown += 1;
                half = false;
            }
            0xB5 => {
                if let Some(b) = old.get(at + 1, 3)
                    && b[0] >> 4 == 8
                    && !sliced
                {
                    half = b[2] & 3 != 3;
                }
            }
            0x01..=0xAF => sliced = true,
            _ => {}
        }
    }
    let end = old.len;
    close(from, end, open);
    let codec = if newer { "V_MPEG2" } else { "V_MPEG1" };
    let shows = Shows::Film { width, height };
    frames.wrap(
        &[Track {
            codec,
            private,
            shows,
        }],
        shown * each_us,
    )
}

/// The tape of a home camera: every frame measures the same, and holds its sound.
pub(super) fn dv(old: &mut Old<'_, impl Read + Seek>) -> Option<Rewrapped> {
    let pal = old.get(3, 1)?[0] & 0x80 != 0;
    let (size, height, each_us) = if pal {
        (144_000u64, 576u32, 40_000.0)
    } else {
        (120_000, 480, 33_366.67)
    };
    let mut private = Vec::with_capacity(40);
    for v in [40u32, 720, height, 24 << 16 | 1] {
        private.extend_from_slice(&v.to_le_bytes());
    }
    private.extend_from_slice(b"dvsd");
    private.extend_from_slice(&(size as u32).to_le_bytes());
    private.resize(40, 0);

    let mut frames = Frames::default();
    let count = old.len / size;
    let (mut heard, mut rate) = (0i64, None);
    for i in 0..count {
        let at = i * size;
        let time = (i as f64 * each_us) as i64;
        frames.begin(0, time, true);
        frames.add(same(at, size));
        // What the sound is stands in the fourth of its blocks, in the first stretch of ten.
        let Some(pack) = old.get(at + 80 * (6 + 3 * 16) + 3, 5) else {
            continue;
        };
        if pack[0] != 0x50 || pack[4] & 7 != 0 {
            continue;
        }
        let (hertz, least) = match (pack[4] >> 3 & 7, pal) {
            (0, true) => (48_000, 1_896),
            (0, false) => (48_000, 1_580),
            (1, true) => (44_100, 1_742),
            (1, false) => (44_100, 1_452),
            (2, true) => (32_000, 1_264),
            (2, false) => (32_000, 1_053),
            _ => continue,
        };
        let samples = least + u32::from(pack[1] & 0x3F);
        rate.get_or_insert(hertz);
        if rate == Some(hertz) {
            frames.begin(1, heard * 1_000_000 / i64::from(hertz), true);
            frames.add(Piece::Tape { at, samples, pal });
            heard += i64::from(samples);
        }
    }
    let mut tracks = vec![Track {
        codec: "V_MS/VFW/FOURCC",
        private,
        shows: Shows::Film { width: 720, height },
    }];
    if let Some(hertz) = rate {
        tracks.push(Track {
            codec: "A_PCM/FLOAT/IEEE",
            private: Vec::new(),
            shows: Shows::Sound {
                rate: f64::from(hertz),
                channels: 2,
            },
        });
    }
    frames.wrap(&tracks, (count as f64 * each_us) as i64)
}

/// The sound of one frame of tape, two channels one after the other as numbers of 32 bits. On the
/// tape it lies scattered, so that a scratch takes a little of all of it and not all of a little.
pub(super) fn tape(frame: &[u8], samples: usize, pal: bool) -> Vec<u8> {
    let (runs, per) = if pal { (6, 18) } else { (5, 15) };
    let mut out = Vec::with_capacity(samples * 8);
    for n in 0..samples {
        for channel in 0..2 {
            let run = (n / 3 + 2 * (n % 3)) % runs + channel * runs;
            let block = 3 * (n % 3) + n % (per * 3) / per;
            let at = run * 12_000 + (6 + block * 16) * 80 + 8 + 2 * (n / (per * 3));
            let v = match frame.get(at..at + 2) {
                Some(b) => i16::from_be_bytes([b[0], b[1]]),
                None => 0,
            };
            // The one value that says there is none.
            let v = if v == i16::MIN { 0 } else { v };
            out.extend_from_slice(&(f32::from(v) / 32_768.0).to_le_bytes());
        }
    }
    out
}
