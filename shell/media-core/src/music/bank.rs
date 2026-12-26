//! The instruments of a bank in the first form of "Downloadable Sounds", such as the one Windows
//! has, and the recordings they are made of.

/// How a note moves by itself, in the units its file has them: hundredths of a tone's half for
/// what is a pitch or a time, tenths of a decibel for what is a loudness.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Moves {
    pub lfo_hz: f32,
    pub lfo_waits: f32,
    pub lfo_to_pitch: f32,
    pub wheel_to_pitch: f32,
    pub lfo_to_gain: f32,
    /// -1 to 1.
    pub pan: f32,
    pub loud: Envelope,
    pub pitch: Envelope,
    pub pitch_by: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Envelope {
    /// Hundredths of a doubling of a second, and what a full blow and the highest key add.
    pub attack: f32,
    pub attack_by_blow: f32,
    pub decay: f32,
    pub decay_by_key: f32,
    /// 0 to 1.
    pub sustain: f32,
    pub release: f32,
}

/// Shorter than can be heard.
const AT_ONCE: f32 = -32_768.0;

pub(super) fn seconds(cents: f32) -> f32 {
    if cents <= AT_ONCE {
        0.0
    } else {
        (cents / 1_200.0).exp2().min(60.0)
    }
}

impl Default for Moves {
    fn default() -> Self {
        let envelope = Envelope {
            attack: AT_ONCE,
            attack_by_blow: 0.0,
            decay: AT_ONCE,
            decay_by_key: 0.0,
            sustain: 1.0,
            release: AT_ONCE,
        };
        Self {
            lfo_hz: 5.0,
            lfo_waits: 0.0,
            lfo_to_pitch: 0.0,
            wheel_to_pitch: 0.0,
            lfo_to_gain: 0.0,
            pan: 0.0,
            loud: envelope,
            pitch: envelope,
            pitch_by: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Wave {
    /// Where its samples begin in the bank, of 16 bits each.
    pub at: usize,
    pub len: u32,
    pub rate: f32,
}

#[derive(Debug, Clone, Copy)]
struct Tuning {
    key: f32,
    cents: f32,
    gain: f32,
    /// Where it goes round, and for how long.
    round: Option<(u32, u32)>,
}

/// What sounds when a key of an instrument is struck.
#[derive(Debug, Clone, Copy)]
pub(super) struct Region {
    keys: (u8, u8),
    /// Of one group, only the last one struck sounds.
    pub group: u8,
    pub wave: Wave,
    pub key: f32,
    pub cents: f32,
    pub gain: f32,
    pub round: Option<(u32, u32)>,
    pub moves: Moves,
}

#[derive(Debug)]
struct Instrument {
    is_drums: bool,
    bank: u32,
    program: u32,
    regions: Vec<Region>,
}

#[derive(Debug)]
pub(super) struct Bank {
    bytes: Vec<u8>,
    instruments: Vec<Instrument>,
}

/// The parts of `bytes` between two places: the name of each, and where what it holds is.
fn parts(bytes: &[u8], from: usize, to: usize) -> impl Iterator<Item = ([u8; 4], usize, usize)> {
    let mut at = from;
    std::iter::from_fn(move || {
        let head = bytes.get(at..at.checked_add(8)?).filter(|_| at + 8 <= to)?;
        let mut name: [u8; 4] = head[..4].try_into().ok()?;
        let len = u32::from_le_bytes(head[4..].try_into().ok()?) as usize;
        let mut start = at + 8;
        let end = start.saturating_add(len).min(to);
        at = end + (len & 1);
        if &name == b"LIST" {
            name = bytes.get(start..start + 4)?.try_into().ok()?;
            start += 4;
        }
        Some((name, start, end.max(start)))
    })
}

fn word(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn long(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// A number with sixteen bits of fraction.
fn fixed(bytes: &[u8], at: usize) -> Option<f32> {
    Some(long(bytes, at)? as i32 as f32 / 65_536.0)
}

fn tuning(bytes: &[u8], at: usize) -> Option<Tuning> {
    let loops = at + long(bytes, at)? as usize;
    Some(Tuning {
        key: f32::from(word(bytes, at + 4)?),
        cents: f32::from(word(bytes, at + 6)? as i16),
        gain: fixed(bytes, at + 8)?,
        round: (long(bytes, at + 16)? > 0)
            .then(|| Some((long(bytes, loops + 8)?, long(bytes, loops + 12)?)))
            .flatten()
            .filter(|(_, len)| *len > 0),
    })
}

fn moves(bytes: &[u8], from: usize, to: usize) -> Option<Moves> {
    let (_, at, _) = parts(bytes, from, to).find(|(name, ..)| name == b"art1")?;
    let mut moves = Moves::default();
    let first = at + long(bytes, at)? as usize;
    for i in 0..long(bytes, at + 4)?.min(1_024) as usize {
        let at = first + i * 12;
        let by = fixed(bytes, at + 8)?;
        let what = (word(bytes, at)?, word(bytes, at + 2)?, word(bytes, at + 4)?);
        let to = match what {
            (0, 0, 0x104) => {
                moves.lfo_hz = ((by - 6_900.0) / 1_200.0).exp2() * 440.0;
                continue;
            }
            (0, 0, 0x105) => {
                moves.lfo_waits = seconds(by);
                continue;
            }
            // A thousand is all of it.
            (0, 0, 0x20A) => {
                moves.loud.sustain = (by / 1_000.0).clamp(0.0, 1.0);
                continue;
            }
            (0, 0, 0x30E) => {
                moves.pitch.sustain = (by / 1_000.0).clamp(0.0, 1.0);
                continue;
            }
            (0, 0, 4) => {
                moves.pan = (by / 500.0).clamp(-1.0, 1.0);
                continue;
            }
            (1, 0, 3) => &mut moves.lfo_to_pitch,
            (1, 0x81, 3) => &mut moves.wheel_to_pitch,
            (1, 0, 1) => &mut moves.lfo_to_gain,
            (5, 0, 3) => &mut moves.pitch_by,
            (0, 0, 0x206) => &mut moves.loud.attack,
            (2, 0, 0x206) => &mut moves.loud.attack_by_blow,
            (0, 0, 0x207) => &mut moves.loud.decay,
            (3, 0, 0x207) => &mut moves.loud.decay_by_key,
            (0, 0, 0x209) => &mut moves.loud.release,
            (0, 0, 0x30A) => &mut moves.pitch.attack,
            (2, 0, 0x30A) => &mut moves.pitch.attack_by_blow,
            (0, 0, 0x30B) => &mut moves.pitch.decay,
            (3, 0, 0x30B) => &mut moves.pitch.decay_by_key,
            (0, 0, 0x30D) => &mut moves.pitch.release,
            _ => continue,
        };
        *to = by;
    }
    Some(moves)
}

impl Bank {
    pub(super) fn read(bytes: Vec<u8>) -> Option<Self> {
        let b = bytes.as_slice();
        if !(b.starts_with(b"RIFF") && b.get(8..12) == Some(b"DLS ")) {
            return None;
        }
        let part = |wanted: &[u8; 4]| {
            parts(b, 12, b.len())
                .find(|(name, ..)| name == wanted)
                .map(|(_, from, to)| (from, to))
        };
        let (pool, pool_ends) = part(b"wvpl")?;
        let waves: Vec<Option<(Wave, Option<Tuning>)>> = {
            let (table, _) = part(b"ptbl")?;
            let first = table + long(b, table)? as usize;
            (0..long(b, table + 4)?.min(65_536) as usize)
                .map(|i| {
                    // Where the list of the recording itself begins, name and all.
                    let at = pool.checked_add(long(b, first + i * 4)? as usize)?;
                    let (_, from, to) = parts(b, at, pool_ends).next()?;
                    let (mut rate, mut data, mut tuned) = (None, None, None);
                    for (name, from, to) in parts(b, from, to) {
                        match &name {
                            b"fmt " if word(b, from)? == 1 && word(b, from + 14)? == 16 => {
                                rate = (word(b, from + 2)? == 1).then_some(long(b, from + 4)?);
                            }
                            b"data" => data = Some((from, to)),
                            b"wsmp" => tuned = tuning(b, from),
                            _ => {}
                        }
                    }
                    let (at, to) = data?;
                    let wave = Wave {
                        at,
                        len: ((to - at) / 2) as u32,
                        rate: rate? as f32,
                    };
                    (wave.len > 1).then_some((wave, tuned))
                })
                .collect()
        };

        let (from, to) = part(b"lins")?;
        let instruments: Vec<Instrument> = parts(b, from, to)
            .filter(|(name, ..)| name == b"ins ")
            .filter_map(|(_, from, to)| {
                let find = |wanted: &[u8; 4]| parts(b, from, to).find(|(n, ..)| n == wanted);
                let (_, head, _) = find(b"insh")?;
                let own = find(b"lart").and_then(|(_, from, to)| moves(b, from, to));
                let (_, from, to) = find(b"lrgn")?;
                let regions = parts(b, from, to)
                    .filter_map(|(_, from, to)| region(b, from, to, &waves, own))
                    .collect();
                let bank = long(b, head + 4)?;
                Some(Instrument {
                    is_drums: bank >> 31 != 0,
                    bank: bank & 0x7F7F,
                    program: long(b, head + 8)?,
                    regions,
                })
            })
            .collect();
        (!instruments.is_empty()).then_some(Self { bytes, instruments })
    }

    /// The number of the instrument that plays, or of the nearest one there is.
    pub(super) fn instrument(&self, is_drums: bool, bank: u32, program: u32) -> usize {
        let find = |bank: Option<u32>, program: u32| {
            self.instruments.iter().position(|i| {
                i.is_drums == is_drums
                    && bank.is_none_or(|bank| i.bank == bank)
                    && i.program == program
            })
        };
        find(Some(bank), program)
            .or_else(|| find(Some(0), program))
            .or_else(|| find(None, program))
            // The kits come in families of eight.
            .or_else(|| find(None, program & !7).filter(|_| is_drums))
            .or_else(|| find(None, 0))
            .unwrap_or(0)
    }

    pub(super) fn region(&self, instrument: usize, key: u8) -> Option<Region> {
        let regions = &self.instruments.get(instrument)?.regions;
        regions
            .iter()
            .find(|r| (r.keys.0..=r.keys.1).contains(&key))
            .copied()
    }

    /// The samples of a recording, two bytes each.
    pub(super) fn samples(&self, wave: Wave) -> &[u8] {
        &self.bytes[wave.at..wave.at + wave.len as usize * 2]
    }
}

fn region(
    b: &[u8],
    from: usize,
    to: usize,
    waves: &[Option<(Wave, Option<Tuning>)>],
    own: Option<Moves>,
) -> Option<Region> {
    let (mut keys, mut group, mut wave, mut tuned, mut moved) = (None, 0, None, None, own);
    for (name, from, to) in parts(b, from, to) {
        match &name {
            b"rgnh" => {
                keys = Some((
                    word(b, from)?.min(127) as u8,
                    word(b, from + 2)?.min(127) as u8,
                ));
                group = word(b, from + 10)? as u8;
            }
            b"wsmp" => tuned = tuning(b, from),
            b"wlnk" => wave = *waves.get(long(b, from + 8)? as usize)?,
            b"lart" => moved = moves(b, from, to).or(moved),
            _ => {}
        }
    }
    let (wave, of_wave) = wave?;
    let tuned = tuned.or(of_wave).unwrap_or(Tuning {
        key: 60.0,
        cents: 0.0,
        gain: 0.0,
        round: None,
    });
    Some(Region {
        keys: keys?,
        group,
        wave,
        key: tuned.key,
        cents: tuned.cents,
        gain: tuned.gain,
        round: tuned
            .round
            .filter(|(at, len)| at.checked_add(*len).is_some_and(|end| end <= wave.len)),
        moves: moved.unwrap_or_default(),
    })
}
