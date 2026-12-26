//! Sound that is plain values already, in the wrappings of Apple, Sun, Sony and others: all of it
//! goes into a WAV.

use std::io::{Read, Seek};

use super::packed::Packing;
use super::{Old, Piece, Rewrapped, Turn, Wrapping};

/// How the values are, in the old file.
struct Values {
    rate: u32,
    channels: u16,
    /// Of one value, in the old file.
    bits: u16,
    float: bool,
    turn: Turn,
}

/// A WAV of `values`, which lie in these stretches of the old file.
fn wav(values: &Values, stretches: &[(u64, u64)]) -> Option<Rewrapped> {
    let opened = matches!(values.turn, Turn::MuLaw | Turn::ALaw);
    let bits = if opened { 16 } else { values.bits };
    if !(1..=8).contains(&values.channels)
        || !(1_000..=768_000).contains(&values.rate)
        || !matches!(bits, 8 | 16 | 24 | 32 | 64)
    {
        return None;
    }
    let block = values.channels * bits / 8;
    let grain = u64::from(block) / if opened { 2 } else { 1 };
    let stretches: Vec<Piece> = stretches
        .iter()
        .map(|&(at, len)| Piece::Old {
            at,
            len: len / grain * grain,
            turn: values.turn,
        })
        .collect();
    let size: u64 = stretches.iter().map(|p| p.len()).sum();
    // Longer than a WAV can tell, it is told as long as it can.
    let told = u32::try_from(size).unwrap_or(u32::MAX - 64);
    let mut new = Rewrapped::new(Wrapping::Wav);
    let mut head = Vec::with_capacity(44);
    head.extend_from_slice(b"RIFF");
    head.extend_from_slice(&(told.saturating_add(36)).to_le_bytes());
    head.extend_from_slice(b"WAVEfmt ");
    head.extend_from_slice(&16u32.to_le_bytes());
    head.extend_from_slice(&(if values.float { 3u16 } else { 1 }).to_le_bytes());
    head.extend_from_slice(&values.channels.to_le_bytes());
    head.extend_from_slice(&values.rate.to_le_bytes());
    head.extend_from_slice(&(values.rate * u32::from(block)).to_le_bytes());
    head.extend_from_slice(&block.to_le_bytes());
    head.extend_from_slice(&bits.to_le_bytes());
    head.extend_from_slice(b"data");
    head.extend_from_slice(&told.to_le_bytes());
    new.write(&head);
    for piece in stretches {
        new.push(piece);
    }
    (size > 0).then_some(new)
}

/// Turned round, when a value is more than a byte.
fn reversed(bits: u16) -> Turn {
    if bits > 8 {
        Turn::Reverse((bits / 8) as u8)
    } else {
        Turn::FromMiddle
    }
}

pub(super) fn aiff(old: &mut Old<'_, impl Read + Seek>) -> Option<Rewrapped> {
    let mut at = 12;
    let (mut values, mut data) = (None, None);
    while let Some(head) = old.get(at, 8) {
        let name: [u8; 4] = head[..4].try_into().ok()?;
        let len = u64::from(old.be32(at + 4)?);
        match &name {
            b"COMM" => {
                let raw = old.up_to(at + 8, len.min(22) as usize);
                let be16 = |i: usize| Some(u16::from_be_bytes([*raw.get(i)?, *raw.get(i + 1)?]));
                let (channels, bits) = (be16(0)?, be16(6)?.next_multiple_of(8));
                // The rate is a number of eighty bits.
                let power = i32::from(be16(8)? & 0x7FFF) - 16_383;
                let rest = u64::from_be_bytes(raw.get(10..18)?.try_into().ok()?);
                let rate = (rest as f64 * 2f64.powi(power - 63)).round() as u32;
                let kind = raw.get(18..22).unwrap_or(b"NONE");
                let (bits, float, turn) = match kind {
                    b"NONE" | b"twos" | b"in24" | b"in32" => (bits, false, reversed(bits)),
                    b"sowt" if bits == 8 => (8, false, Turn::FromMiddle),
                    b"sowt" => (bits, false, Turn::Same),
                    b"raw " => (8, false, Turn::Same),
                    b"fl32" | b"FL32" => (32, true, reversed(32)),
                    b"fl64" | b"FL64" => (64, true, reversed(64)),
                    b"ulaw" | b"ULAW" => (8, false, Turn::MuLaw),
                    b"alaw" | b"ALAW" => (8, false, Turn::ALaw),
                    _ => return None,
                };
                values = Some(Values {
                    rate,
                    channels,
                    bits,
                    float,
                    turn,
                });
            }
            b"SSND" => {
                let skip = u64::from(old.be32(at + 8)?);
                let from = at + 16 + skip;
                let left = old.len.checked_sub(from)?;
                data = Some((from, len.saturating_sub(8 + skip).min(left)));
            }
            _ => {}
        }
        at += 8 + len + len % 2;
    }
    wav(&values?, &[data?])
}

pub(super) fn au(old: &mut Old<'_, impl Read + Seek>) -> Option<Rewrapped> {
    let from = u64::from(old.be32(4)?);
    let len = u64::from(old.be32(8)?).min(old.len.checked_sub(from)?);
    let (kind, rate, channels) = (old.be32(12)?, old.be32(16)?, old.be32(20)?);
    let (bits, float, turn) = match kind {
        1 => (8, false, Turn::MuLaw),
        2..=5 => {
            let bits = (kind as u16 - 1) * 8;
            (bits, false, reversed(bits))
        }
        6 => (32, true, reversed(32)),
        7 => (64, true, reversed(64)),
        27 => (8, false, Turn::ALaw),
        _ => return None,
    };
    let channels = channels.try_into().ok()?;
    wav(
        &Values {
            rate,
            channels,
            bits,
            float,
            turn,
        },
        &[(from, len)],
    )
}

pub(super) fn caf(old: &mut Old<'_, impl Read + Seek>) -> Option<Rewrapped> {
    let mut at = 8;
    let (mut values, mut data) = (None, None);
    while let Some(head) = old.get(at, 12) {
        let name: [u8; 4] = head[..4].try_into().ok()?;
        let len = i64::from_be_bytes(head[4..12].try_into().ok()?);
        at += 12;
        // The sound may go on to the end without telling how long it is.
        let len = u64::try_from(len).unwrap_or(old.len - at).min(old.len - at);
        match &name {
            b"desc" => {
                let raw = old.get(at, 32)?;
                let rate = f64::from_be_bytes(raw[..8].try_into().ok()?) as u32;
                let word =
                    |i: usize| u32::from_be_bytes([raw[i], raw[i + 1], raw[i + 2], raw[i + 3]]);
                let (flags, channels, bits) = (word(12), word(24) as u16, word(28) as u16);
                let (bits, float, turn) = match &raw[8..12] {
                    b"lpcm" if flags & 2 != 0 && bits > 8 => (bits, flags & 1 != 0, Turn::Same),
                    b"lpcm" => (bits, flags & 1 != 0, reversed(bits)),
                    b"ulaw" => (8, false, Turn::MuLaw),
                    b"alaw" => (8, false, Turn::ALaw),
                    _ => return None,
                };
                values = Some(Values {
                    rate,
                    channels,
                    bits,
                    float,
                    turn,
                });
            }
            b"data" => data = Some((at + 4, len.saturating_sub(4))),
            _ => {}
        }
        at += len;
    }
    wav(&values?, &[data?])
}

/// Sony's, for sounds longer than a WAV can tell.
pub(super) fn wave64(old: &mut Old<'_, impl Read + Seek>) -> Option<Rewrapped> {
    let mut at = 40;
    let (mut values, mut data) = (None, None);
    while let Some(head) = old.get(at, 24) {
        let name: [u8; 4] = head[..4].try_into().ok()?;
        let len = u64::from_le_bytes(head[16..24].try_into().ok()?).max(24);
        match &name {
            b"fmt " => values = Some(values_of(old, at + 24)?),
            b"data" => data = Some((at + 24, (len - 24).min(old.len - at - 24))),
            _ => {}
        }
        at = at.checked_add(len)?.next_multiple_of(8);
    }
    wav(&values?, &[data?])
}

/// What the heading of a WAV says of its values.
fn values_of(old: &mut Old<'_, impl Read + Seek>, at: u64) -> Option<Values> {
    let (kind, channels) = (old.le16(at)?, old.le16(at + 2)?);
    let (rate, bits) = (old.le32(at + 4)?, old.le16(at + 14)?);
    // The longer heading tells the kind further on.
    let kind = if kind == 0xFFFE {
        old.le16(at + 24)?
    } else {
        kind
    };
    let turn = match kind {
        1 | 3 => Turn::Same,
        6 => Turn::ALaw,
        7 => Turn::MuLaw,
        _ => return None,
    };
    let float = kind == 3;
    Some(Values {
        rate,
        channels,
        bits,
        float,
        turn,
    })
}

/// A WAV the system does not take: with the telephone's values, or with an MP3 inside.
pub(super) fn wave(old: &mut Old<'_, impl Read + Seek>) -> Option<Rewrapped> {
    let mut at = 12;
    let (mut kind, mut format) = (0, 0);
    while let Some(head) = old.get(at, 8) {
        let name: [u8; 4] = head[..4].try_into().ok()?;
        let len = u64::from(old.le32(at + 4)?);
        at += 8;
        match &name {
            b"fmt " => {
                (kind, format) = (old.le16(at)?, at);
                if !matches!(kind, 2 | 6 | 7 | 0x11 | 0x50 | 0x55) {
                    return None;
                }
            }
            b"data" => {
                let len = len.min(old.len - at);
                if matches!(kind, 0x50 | 0x55) {
                    let mut new = Rewrapped::new(Wrapping::Mp3);
                    new.push(Piece::Old {
                        at,
                        len,
                        turn: Turn::Same,
                    });
                    return Some(new);
                }
                if matches!(kind, 2 | 0x11) {
                    return packed(old, format, at, len);
                }
                return wav(&values_of(old, format)?, &[(at, len)]);
            }
            _ => {}
        }
        at += len + len % 2;
    }
    None
}

/// The `len` bytes at `at` of a sound of four bits a sample, as one of sixteen.
fn packed(
    old: &mut Old<'_, impl Read + Seek>,
    format: u64,
    at: u64,
    len: u64,
) -> Option<Rewrapped> {
    let packing = match old.le16(format)? {
        2 => Packing::Microsoft,
        _ => Packing::Ima,
    };
    let channels = old.le16(format + 2)?;
    let rate = old.le32(format + 4)?;
    let block = u64::from(old.le16(format + 12)?);
    if !(1..=2).contains(&channels) || block == 0 || old.le16(format + 14)? != 4 {
        return None;
    }
    let pieces: Vec<_> = (0..len.div_ceil(block))
        .map(|i| Piece::Packed {
            at: at + i * block,
            len: block.min(len - i * block) as u16,
            channels: channels as u8,
            packing,
        })
        .collect();
    let total = pieces.iter().map(|p| p.len()).sum::<u64>();
    let size = u32::try_from(total)
        .ok()
        .filter(|n| (1..u32::MAX - 36).contains(n))?;
    let mut new = Rewrapped::new(Wrapping::Wav);
    let each = u32::from(channels) * 2;
    new.write(b"RIFF");
    new.write(&(size + 36).to_le_bytes());
    new.write(b"WAVEfmt ");
    new.write(&16u32.to_le_bytes());
    new.write(&1u16.to_le_bytes());
    new.write(&channels.to_le_bytes());
    new.write(&rate.to_le_bytes());
    new.write(&(rate.checked_mul(each)?).to_le_bytes());
    new.write(&(each as u16).to_le_bytes());
    new.write(&16u16.to_le_bytes());
    new.write(b"data");
    new.write(&size.to_le_bytes());
    pieces.into_iter().for_each(|p| new.push(p));
    Some(new)
}

/// Creative's, of the first sound cards: pieces one after the other.
pub(super) fn voc(old: &mut Old<'_, impl Read + Seek>) -> Option<Rewrapped> {
    let mut at = u64::from(old.le16(20)?);
    let mut values: Option<Values> = None;
    let mut stretches = Vec::new();
    while let Some(kind) = old.get(at, 1).map(|b| b[0]).filter(|&k| k != 0) {
        let head = old.get(at + 1, 3)?;
        let len = u64::from(u32::from_le_bytes([head[0], head[1], head[2], 0]));
        let from = at + 4;
        at = from + len;
        let (skip, new) = match kind {
            1 => {
                let raw = old.get(from, 2)?;
                let (rate, codec) = (1_000_000 / (256 - u32::from(raw[0])), raw[1]);
                (2, Some((rate, 1, 8, u16::from(codec))))
            }
            9 => {
                let raw = old.get(from, 6)?;
                let (bits, channels) = (raw[4], raw[5]);
                let (rate, codec) = (old.le32(from)?, old.le16(from + 6)?);
                (12, Some((rate, channels.into(), bits.into(), codec)))
            }
            2 => (0, None),
            _ => continue,
        };
        if values.is_none()
            && let Some((rate, channels, bits, codec)) = new
        {
            let (bits, turn) = match codec {
                0 => (8, Turn::Same),
                4 => (bits, Turn::Same),
                6 => (8, Turn::ALaw),
                7 => (8, Turn::MuLaw),
                _ => return None,
            };
            let float = false;
            values = Some(Values {
                rate,
                channels,
                bits,
                float,
                turn,
            });
        }
        stretches.push((
            from + skip,
            len.saturating_sub(skip).min(old.len - from - skip),
        ));
    }
    wav(&values?, &stretches)
}

pub(super) fn ircam(old: &mut Old<'_, impl Read + Seek>) -> Option<Rewrapped> {
    let little = old.get(0, 1)?[0] == 0x64;
    let mut word = |at: u64| if little { old.le32(at) } else { old.be32(at) };
    let (rate, channels, kind) = (f32::from_bits(word(4)?) as u32, word(8)? as u16, word(12)?);
    let (bits, float, turn) = match kind {
        1 => (8, false, Turn::FromMiddle),
        2 => (16, false, reversed(16)),
        3 => (24, false, reversed(24)),
        4 => (32, true, reversed(32)),
        8 => (64, true, reversed(64)),
        0x4_0004 => (32, false, reversed(32)),
        0x1_0001 => (8, false, Turn::ALaw),
        0x2_0001 => (8, false, Turn::MuLaw),
        _ => return None,
    };
    let turn = if little && bits > 8 { Turn::Same } else { turn };
    let len = old.len.checked_sub(1_024)?;
    wav(
        &Values {
            rate,
            channels,
            bits,
            float,
            turn,
        },
        &[(1_024, len)],
    )
}
