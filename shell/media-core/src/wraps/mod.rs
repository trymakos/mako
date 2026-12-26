//! Films and sounds in a wrapping the system does not know, shown to it in one it does.
//!
//! What is inside stays as it is and where it is: only the wrapping is made, in memory, and each
//! read of the new file takes the rest out of the old one. Nothing is written to the disk.

mod frames;
mod matroska;
mod packed;
mod raw;
mod sounds;
mod units;

use std::io::{self, Read, Seek, SeekFrom};

use packed::Packing;

/// What the made file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrapping {
    Wav,
    Mp3,
    Matroska,
    /// What holds pictures as they are.
    Avi,
}

impl Wrapping {
    /// Its name as the web gives it.
    pub const fn mime(self) -> &'static str {
        match self {
            Self::Wav => "audio/wav",
            Self::Mp3 => "audio/mpeg",
            Self::Matroska => "video/x-matroska",
            Self::Avi => "video/avi",
        }
    }
}

/// How the bytes of the old file go into the new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turn {
    Same,
    /// The bytes of each value, this many, the other way round.
    Reverse(u8),
    /// Values of one byte that count from the middle, brought to count from zero.
    FromMiddle,
    /// The logarithms of the telephone, each opened to two bytes.
    MuLaw,
    ALaw,
}

impl Turn {
    /// How many bytes of the new file are told by how many of the old one.
    const fn grain(self) -> (u64, u64) {
        match self {
            Self::Same | Self::FromMiddle => (1, 1),
            Self::Reverse(n) => (n as u64, n as u64),
            Self::MuLaw | Self::ALaw => (2, 1),
        }
    }
}

/// A stretch of the new file.
#[derive(Debug, Clone, Copy)]
enum Piece {
    /// Out of what was made.
    Made { at: u32, len: u32 },
    /// Out of the old file; `len` is what it measures there.
    Old { at: u64, len: u64, turn: Turn },
    /// The sound of a frame of tape, which begins at `at`.
    Tape { at: u64, samples: u32, pal: bool },
    /// One block of a sound of four bits a sample.
    Packed {
        at: u64,
        len: u16,
        channels: u8,
        packing: Packing,
    },
}

impl Piece {
    const fn len(self) -> u64 {
        match self {
            Self::Made { len, .. } => len as u64,
            Self::Old { len, turn, .. } => {
                let (new, old) = turn.grain();
                len / old * new
            }
            Self::Tape { samples, .. } => samples as u64 * 8,
            Self::Packed {
                len,
                channels,
                packing,
                ..
            } => packing.samples(len as usize, channels as usize) as u64 * channels as u64 * 2,
        }
    }
}

/// A file in its new wrapping.
#[derive(Debug)]
pub struct Rewrapped {
    pub wrapping: Wrapping,
    made: Vec<u8>,
    /// Where each stretch begins, in order.
    pieces: Vec<(u64, Piece)>,
    len: u64,
}

impl Rewrapped {
    fn new(wrapping: Wrapping) -> Self {
        Self {
            wrapping,
            made: Vec::new(),
            pieces: Vec::new(),
            len: 0,
        }
    }

    fn push(&mut self, piece: Piece) {
        if piece.len() > 0 {
            self.pieces.push((self.len, piece));
            self.len += piece.len();
        }
    }

    fn write(&mut self, bytes: &[u8]) {
        let at = self.made.len() as u32;
        self.made.extend_from_slice(bytes);
        // One after the other, they are one stretch.
        if let Some((_, Piece::Made { at: last, len })) = self.pieces.last_mut()
            && *last + *len == at
        {
            *len += bytes.len() as u32;
            self.len += bytes.len() as u64;
        } else {
            let len = bytes.len() as u32;
            self.push(Piece::Made { at, len });
        }
    }

    /// How long the new file is.
    pub const fn size(&self) -> u64 {
        self.len
    }

    /// Fills `out` with the new file from `at` on, and tells how much of it there was. `old` is the
    /// file this was made from.
    pub fn read_at(
        &self,
        at: u64,
        out: &mut [u8],
        old: &mut (impl Read + Seek),
    ) -> io::Result<usize> {
        let mut done = 0;
        let mut i = self
            .pieces
            .partition_point(|(from, _)| *from <= at)
            .saturating_sub(1);
        while done < out.len() {
            let Some(&(from, piece)) = self.pieces.get(i) else {
                break;
            };
            let inside = at + done as u64 - from;
            let left = piece.len().saturating_sub(inside);
            if left == 0 {
                i += 1;
                continue;
            }
            let count = left.min((out.len() - done) as u64) as usize;
            let to = &mut out[done..done + count];
            match piece {
                Piece::Made { at, .. } => {
                    let from = at as usize + inside as usize;
                    to.copy_from_slice(&self.made[from..from + count]);
                }
                Piece::Old { at, turn, .. } => turned(old, at, inside, turn, to)?,
                Piece::Packed {
                    at,
                    len,
                    channels,
                    packing,
                } => {
                    let mut block = vec![0; usize::from(len)];
                    old.seek(SeekFrom::Start(at))?;
                    old.read_exact(&mut block)?;
                    let sound = packing.unpack(&block, usize::from(channels));
                    let bytes = sound.iter().flat_map(|v| v.to_le_bytes());
                    for (to, v) in to.iter_mut().zip(bytes.skip(inside as usize)) {
                        *to = v;
                    }
                }
                Piece::Tape { at, samples, pal } => {
                    let mut frame = vec![0; if pal { 144_000 } else { 120_000 }];
                    old.seek(SeekFrom::Start(at))?;
                    old.read_exact(&mut frame)?;
                    let sound = frames::tape(&frame, samples as usize, pal);
                    to.copy_from_slice(&sound[inside as usize..inside as usize + count]);
                }
            }
            done += count;
        }
        Ok(done)
    }
}

/// Reads out of the old file at `at` what is `inside` its new form, which begins there.
fn turned(
    old: &mut (impl Read + Seek),
    at: u64,
    inside: u64,
    turn: Turn,
    to: &mut [u8],
) -> io::Result<()> {
    let (new_grain, old_grain) = turn.grain();
    let first = inside / new_grain;
    old.seek(SeekFrom::Start(at + first * old_grain))?;
    if matches!(turn, Turn::Same) {
        return old.read_exact(to);
    }
    let skip = (inside % new_grain) as usize;
    let grains = (skip + to.len()).div_ceil(new_grain as usize);
    let mut raw = vec![0u8; grains * old_grain as usize];
    old.read_exact(&mut raw)?;
    let mut put = |new: &mut dyn Iterator<Item = u8>| {
        for (to, v) in to.iter_mut().zip(new.skip(skip)) {
            *to = v;
        }
    };
    match turn {
        Turn::Same => {}
        Turn::Reverse(n) => put(&mut raw
            .chunks_exact(usize::from(n))
            .flat_map(|v| v.iter().rev().copied())),
        Turn::FromMiddle => put(&mut raw.iter().map(|v| v ^ 0x80)),
        Turn::MuLaw => put(&mut raw.iter().flat_map(|&v| mu_law(v).to_le_bytes())),
        Turn::ALaw => put(&mut raw.iter().flat_map(|&v| a_law(v).to_le_bytes())),
    }
    Ok(())
}

fn mu_law(v: u8) -> i16 {
    let v = !v;
    let size = ((i16::from(v & 15) << 3) + 0x84) << (v >> 4 & 7);
    if v & 0x80 != 0 {
        0x84 - size
    } else {
        size - 0x84
    }
}

fn a_law(v: u8) -> i16 {
    let v = v ^ 0x55;
    let (step, rest) = (v >> 4 & 7, i16::from(v & 15) << 4);
    let size = match step {
        0 => rest + 8,
        _ => (rest + 0x108) << (step - 1),
    };
    if v & 0x80 != 0 { size } else { -size }
}

/// The old file, a stretch of it at a time.
struct Old<'a, F> {
    file: &'a mut F,
    len: u64,
    window: Vec<u8>,
    from: u64,
}

const WINDOW: usize = 1 << 16;

impl<'a, F: Read + Seek> Old<'a, F> {
    fn new(file: &'a mut F) -> Option<Self> {
        let len = file.seek(SeekFrom::End(0)).ok()?;
        Some(Self {
            file,
            len,
            window: Vec::new(),
            from: 0,
        })
    }

    /// `len` bytes from `at` on, or `None` when they are not all there.
    fn get(&mut self, at: u64, len: usize) -> Option<&[u8]> {
        let end = at.checked_add(len as u64).filter(|&end| end <= self.len)?;
        if at < self.from || end > self.from + self.window.len() as u64 {
            let size = (len.max(WINDOW) as u64).min(self.len - at) as usize;
            self.window.resize(size, 0);
            self.from = at;
            self.file.seek(SeekFrom::Start(at)).ok()?;
            if self.file.read_exact(&mut self.window).is_err() {
                self.window.clear();
                return None;
            }
        }
        let from = (at - self.from) as usize;
        Some(&self.window[from..from + len])
    }

    /// As much of `len` as there is.
    fn up_to(&mut self, at: u64, len: usize) -> &[u8] {
        let len = (len as u64).min(self.len.saturating_sub(at)) as usize;
        self.get(at, len).unwrap_or(&[])
    }

    fn be32(&mut self, at: u64) -> Option<u32> {
        let b = self.get(at, 4)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn le32(&mut self, at: u64) -> Option<u32> {
        self.be32(at).map(u32::swap_bytes)
    }

    fn le16(&mut self, at: u64) -> Option<u16> {
        let b = self.get(at, 2)?;
        Some(u16::from_le_bytes([b[0], b[1]]))
    }

    /// Every place where `00 00 01` announces a unit: where the unit begins, and its first byte.
    fn units(&mut self) -> Vec<(u64, u8)> {
        let mut found = Vec::new();
        let mut at = 0;
        while at + 4 <= self.len {
            let part = self.up_to(at, 1 << 20);
            if part.len() < 4 {
                break;
            }
            let mut i = 0;
            while i + 3 < part.len() {
                match part[i + 2] {
                    0 => i += 1,
                    1 if part[i] == 0 && part[i + 1] == 0 => {
                        found.push((at + i as u64 + 3, part[i + 3]));
                        i += 4;
                    }
                    _ => i += 3,
                }
            }
            at += part.len() as u64 - 3;
        }
        found
    }
}

/// The new wrapping of `file`, when it is one of those that need it; `extension` tells apart the
/// ones that begin with nothing of their own. Reads the file, if only here and there.
pub fn rewrap(file: &mut (impl Read + Seek), extension: &str) -> Option<Rewrapped> {
    let mut old = Old::new(file)?;
    let head: [u8; 12] = old.get(0, 12)?.try_into().ok()?;
    match head {
        [b'F', b'O', b'R', b'M', .., b'A', b'I', b'F', b'F' | b'C'] => sounds::aiff(&mut old),
        [b'.', b's', b'n', b'd', ..] => sounds::au(&mut old),
        [b'c', b'a', b'f', b'f', ..] => sounds::caf(&mut old),
        [b'r', b'i', b'f', b'f', 0x2E, 0x91, 0xCF, 0x11, ..] => sounds::wave64(&mut old),
        [b'C', b'r', b'e', b'a', b't', b'i', b'v', b'e', ..] => sounds::voc(&mut old),
        [0x64, 0xA3, 0..=4, 0, ..] | [0, 0..=4, 0xA3, 0x64, ..] => sounds::ircam(&mut old),
        [b'R', b'I', b'F', b'F', .., b'W', b'A', b'V', b'E'] => sounds::wave(&mut old),
        [b'Y', b'U', b'V', b'4', b'M', b'P', b'E', b'G', ..] => raw::y4m(&mut old),
        [b'F', b'L', b'V', 1, ..] => frames::flash(&mut old),
        [b'D', b'K', b'I', b'F', ..] => frames::ivf(&mut old),
        [0x0B, 0x77, ..] => frames::ac3(&mut old),
        [0xFF, 0xD8, 0xFF, ..] if matches!(ext(extension).as_str(), "mjpeg" | "mjpg") => {
            frames::motion_jpeg(&mut old)
        }
        [0x1F, 0x07, 0x00, ..] => frames::dv(&mut old),
        [0x12, 0x00, ..] if ext(extension) == "obu" => units::av1(&mut old),
        [0, 0, 1, 0xB3, ..] => frames::mpeg(&mut old),
        [0, 0, 1, ..] | [0, 0, 0, 1, ..] => match ext(extension).as_str() {
            "h265" | "265" | "hevc" | "hvc" => units::hevc(&mut old),
            "h264" | "264" | "avc" | "jvt" | "26l" => units::avc(&mut old),
            _ => None,
        },
        _ => None,
    }
}

fn ext(extension: &str) -> String {
    extension.to_ascii_lowercase()
}

#[cfg(test)]
mod tests;
