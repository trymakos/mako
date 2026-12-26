//! The notes a MIDI file holds, in the order they are played.

/// What reaches the instruments, `at` so many ticks of the file and, once timed, so many frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Event {
    pub at: u64,
    pub status: u8,
    pub a: u8,
    pub b: u8,
}

/// A song longer than this is a mistake in its file.
const LONGEST_SECONDS: f64 = 6.0 * 3_600.0;

struct Track<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Track<'a> {
    fn byte(&mut self) -> Option<u8> {
        let byte = *self.bytes.get(self.at)?;
        self.at += 1;
        Some(byte)
    }

    fn number(&mut self) -> Option<u32> {
        let mut number = 0;
        for _ in 0..4 {
            let byte = self.byte()?;
            number = number << 7 | u32::from(byte & 0x7F);
            if byte & 0x80 == 0 {
                break;
            }
        }
        Some(number)
    }

    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let taken = self.bytes.get(self.at..self.at.checked_add(len)?)?;
        self.at += len;
        Some(taken)
    }

    /// Everything of the track, as far as it can be read, and the tick it ends at.
    fn read(&mut self, from: u64, events: &mut Vec<Event>, tempos: &mut Vec<(u64, u32)>) -> u64 {
        let (mut at, mut running) = (from, 0);
        while let Some(wait) = self.number() {
            at += u64::from(wait);
            let Some(first) = self.byte() else {
                break;
            };
            let read = match first {
                0xFF => (|| {
                    let kind = self.byte()?;
                    let len = self.number()? as usize;
                    let told = self.take(len)?;
                    if let (0x51, &[a, b, c]) = (kind, told) {
                        tempos.push((at, u32::from_be_bytes([0, a, b, c]).max(1)));
                    }
                    (kind != 0x2F).then_some(())
                })(),
                0xF0 | 0xF7 => (|| {
                    let len = self.number()? as usize;
                    self.take(len).map(|_| ())
                })(),
                _ => (|| {
                    let a = if first & 0x80 != 0 {
                        running = first;
                        self.byte()?
                    } else {
                        first
                    };
                    let b = match running & 0xF0 {
                        0xC0 | 0xD0 => 0,
                        0x80..=0xE0 => self.byte()?,
                        _ => return None,
                    };
                    events.push(Event {
                        at,
                        status: running,
                        a: a & 0x7F,
                        b: b & 0x7F,
                    });
                    Some(())
                })(),
            };
            if read.is_none() {
                break;
            }
        }
        at
    }
}

/// The events of `file` in frames of `rate` to the second, and the frame it ends at.
pub(super) fn read(file: &[u8], rate: u32) -> Option<(Vec<Event>, u64)> {
    // One in the wrapping of a sound of Windows begins later.
    let from = file.windows(4).take(4_096).position(|v| v == b"MThd")?;
    let file = &file[from..];
    let word = |at: usize| Some(u16::from_be_bytes([*file.get(at)?, *file.get(at + 1)?]));
    let long = |at: usize| Some(u32::from_be_bytes(file.get(at..at + 4)?.try_into().ok()?));
    let (form, division) = (word(8)?, word(12)?);
    let mut at = 8usize.checked_add(long(4)? as usize)?;
    let (mut events, mut tempos, mut end) = (Vec::new(), Vec::new(), 0);
    while let (Some(len), Some(name)) = (long(at + 4), file.get(at..at + 4)) {
        let to = (at + 8).saturating_add(len as usize).min(file.len());
        if name == b"MTrk" {
            let mut track = Track {
                bytes: &file[at + 8..to],
                at: 0,
            };
            // The songs of the third form come one after the other, and the parts of others at once.
            let from = if form == 2 { end } else { 0 };
            end = track.read(from, &mut events, &mut tempos).max(end);
        }
        at = to;
    }
    if !events.iter().any(|e| e.status & 0xF0 == 0x90) {
        return None;
    }
    events.sort_by_key(|e| e.at);
    tempos.sort_by_key(|(at, _)| *at);

    // Ticks to frames, a stretch of one tempo at a time.
    let rate = f64::from(rate);
    let per_tick = |tempo: u32| {
        if division & 0x8000 != 0 {
            let pictures = f64::from(((division >> 8) as i8).unsigned_abs().max(1));
            rate / (pictures * f64::from((division & 0xFF).max(1)))
        } else {
            f64::from(tempo) / 1e6 / f64::from(division.max(1)) * rate
        }
    };
    let (mut ticks, mut frames, mut each) = (0, 0.0, per_tick(500_000));
    let mut tempos = tempos.into_iter().peekable();
    let mut frame_of = |tick: u64| {
        while let Some((at, tempo)) = tempos.next_if(|(at, _)| *at <= tick) {
            frames += (at - ticks) as f64 * each;
            (ticks, each) = (at, per_tick(tempo));
        }
        (frames + (tick - ticks) as f64 * each).round()
    };
    for event in &mut events {
        event.at = frame_of(event.at) as u64;
    }
    let end = frame_of(end);
    (end <= LONGEST_SECONDS * rate).then_some((events, end as u64))
}
