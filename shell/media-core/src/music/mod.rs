//! Songs that are only notes, played on the instruments of a bank the system has.
//!
//! The sound is made as it is read, a little at a time: an hour of it takes no more memory than a
//! second.

mod bank;
mod notes;
mod synth;

use bank::Bank;
use notes::Event;
use synth::Synth;

const RATE: u32 = 44_100;
/// What is made at a time, in frames.
const BLOCK: u64 = 4_096;
/// What the last notes take to fade.
const TAIL: u64 = RATE as u64 * 2;
/// Before a place that is jumped to, so much is played in full: what sounds there is what would.
const LEAD: u64 = 2;
const HEAD: u64 = 44;

/// A song as a sound of Windows, to be read from anywhere.
#[derive(Debug)]
pub struct Song {
    events: Vec<Event>,
    synth: Synth,
    frames: u64,
    head: [u8; HEAD as usize],
    /// The block at hand, and the next event of the one after it.
    block: Option<u64>,
    next: usize,
    mixed: Vec<f32>,
    bytes: Vec<u8>,
}

impl Song {
    /// The song in `file`, on the instruments of `bank`.
    pub fn new(file: &[u8], bank: Vec<u8>) -> Option<Self> {
        let (events, end) = notes::read(file, RATE)?;
        let frames = end + TAIL;
        let len = u32::try_from(frames * 4).ok()?;
        let mut head = [0; HEAD as usize];
        let mut at = 0;
        for part in [
            b"RIFF".as_slice(),
            &(len.checked_add(36)?).to_le_bytes(),
            b"WAVEfmt ",
            &16u32.to_le_bytes(),
            &1u16.to_le_bytes(),
            &2u16.to_le_bytes(),
            &RATE.to_le_bytes(),
            &(RATE * 4).to_le_bytes(),
            &4u16.to_le_bytes(),
            &16u16.to_le_bytes(),
            b"data",
            &len.to_le_bytes(),
        ] {
            head[at..at + part.len()].copy_from_slice(part);
            at += part.len();
        }
        Some(Self {
            events,
            synth: Synth::new(Bank::read(bank)?, RATE),
            frames,
            head,
            block: None,
            next: 0,
            mixed: Vec::new(),
            bytes: Vec::new(),
        })
    }

    pub const fn size(&self) -> u64 {
        HEAD + self.frames * 4
    }

    /// Fills `out` with what is at `at`, and says how much of it there was.
    pub fn read_at(&mut self, at: u64, out: &mut [u8]) -> usize {
        let count = self.size().saturating_sub(at).min(out.len() as u64) as usize;
        let mut done = 0;
        while done < count {
            let at = at + done as u64;
            let from = if at < HEAD {
                &self.head[at as usize..]
            } else {
                let at = at - HEAD;
                self.reach(at / 4 / BLOCK);
                &self.bytes[(at % (BLOCK * 4)) as usize..]
            };
            let part = from.len().min(count - done);
            out[done..done + part].copy_from_slice(&from[..part]);
            done += part;
        }
        count
    }

    fn reach(&mut self, block: u64) {
        if self.block == Some(block) {
            return;
        }
        let next = self.block.map_or(0, |b| b + 1);
        // On from here when it is near, and from the start when it is behind.
        let first = if block >= next {
            next
        } else {
            self.synth.reset();
            self.next = 0;
            0
        };
        for b in first..=block {
            self.make(b, b + LEAD >= block);
        }
        self.block = Some(block);
    }

    fn make(&mut self, block: u64, is_heard: bool) {
        self.mixed.clear();
        self.mixed.resize(BLOCK as usize * 2, 0.0);
        let (from, mut done) = (block * BLOCK, 0);
        while done < BLOCK as usize {
            let now = from + done as u64;
            while let Some(&event) = self.events.get(self.next).filter(|e| e.at <= now) {
                self.synth.hear(event);
                self.next += 1;
            }
            let until = self
                .events
                .get(self.next)
                .map_or(BLOCK, |e| (e.at - from).min(BLOCK)) as usize;
            let out = is_heard.then(|| &mut self.mixed[done * 2..until * 2]);
            self.synth.play(until - done, out);
            done = until;
        }
        if is_heard {
            self.bytes.clear();
            self.bytes.extend(self.mixed.iter().flat_map(|&v| {
                // Even up to three quarters, and round from there on: never over.
                let size = v.abs();
                let kept = if size <= 0.75 {
                    size
                } else {
                    0.75 + 0.25 * ((size - 0.75) * 4.0).tanh()
                };
                ((kept.copysign(v) * 32_767.0) as i16).to_le_bytes()
            }));
        }
    }
}

#[cfg(test)]
mod tests;
