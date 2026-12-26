//! The wrapping most films go into: a Matroska file, whose frames stay where they were.

use super::{Piece, Rewrapped, Wrapping};

/// How many microseconds its clock counts at once.
const TICK_US: i64 = 100;
/// A block tells its time from its cluster's with sixteen bits: this is as far as one goes.
const CLUSTER_US: i64 = 3_000_000;

/// How far apart the places a seek may go are, at the least.
const CUE_US: i64 = 500_000;

pub(super) enum Shows {
    Film { width: u32, height: u32 },
    Sound { rate: f64, channels: u32 },
}

pub(super) struct Track {
    pub codec: &'static str,
    /// What the decoder has to know before the first frame.
    pub private: Vec<u8>,
    pub shows: Shows,
}

pub(super) struct Frame {
    /// Which of the tracks, from zero.
    pub track: usize,
    pub at_us: i64,
    pub key: bool,
    /// How many of the pieces are this one's.
    pieces: usize,
}

/// The frames of a file, in the order in which they are decoded.
#[derive(Default)]
pub(super) struct Frames {
    pub frames: Vec<Frame>,
    pieces: Vec<Piece>,
    made: Vec<u8>,
}

impl Frames {
    /// Begins a frame; what is added next is in it.
    pub(super) fn begin(&mut self, track: usize, at_us: i64, key: bool) {
        self.frames.push(Frame {
            track,
            at_us,
            key,
            pieces: 0,
        });
    }

    pub(super) fn add(&mut self, piece: Piece) {
        if let Some(frame) = self.frames.last_mut() {
            frame.pieces += 1;
            self.pieces.push(piece);
        }
    }

    /// Bytes the old file does not have.
    pub(super) fn add_made(&mut self, bytes: &[u8]) {
        let (at, len) = (self.made.len() as u32, bytes.len() as u32);
        self.made.extend_from_slice(bytes);
        self.add(Piece::Made { at, len });
    }

    /// The whole file. `None` when there is nothing to show.
    pub(super) fn wrap(self, tracks: &[Track], length_us: i64) -> Option<Rewrapped> {
        if self.frames.is_empty() || tracks.is_empty() {
            return None;
        }
        let films = tracks
            .iter()
            .position(|t| matches!(t.shows, Shows::Film { .. }));
        // Where each cluster begins: its first frame, and the time all of it is told from.
        let mut starts: Vec<(usize, i64)> = Vec::new();
        for (i, frame) in self.frames.iter().enumerate() {
            let far = starts.last().is_none_or(|&(_, from)| {
                let past = frame.at_us - from;
                !(-CLUSTER_US..CLUSTER_US).contains(&past)
                    || (films == Some(frame.track) && frame.key && past >= CUE_US)
            });
            if far {
                starts.push((i, frame.at_us.max(0)));
            }
        }
        let mut sizes = Vec::with_capacity(self.frames.len());
        let mut pieces = self.pieces.iter();
        for frame in &self.frames {
            sizes.push(
                pieces
                    .by_ref()
                    .take(frame.pieces)
                    .map(|p| p.len())
                    .sum::<u64>(),
            );
        }
        let end = |i: usize| starts.get(i + 1).map_or(self.frames.len(), |s| s.0);
        let inside = |i: usize| {
            10 + sizes[starts[i].0..end(i)]
                .iter()
                .map(|size| 9 + size)
                .sum::<u64>()
        };

        let mut front = Vec::new();
        element(&mut front, 0x1549_A966, &{
            let mut info = Vec::new();
            number(&mut info, 0x2A_D7B1, (TICK_US * 1_000) as u64);
            element(
                &mut info,
                0x4489,
                &((length_us / TICK_US) as f64).to_be_bytes(),
            );
            element(&mut info, 0x4D80, b"Mako");
            element(&mut info, 0x5741, b"Mako");
            info
        });
        element(&mut front, 0x1654_AE6B, &{
            let mut all = Vec::new();
            for (i, track) in tracks.iter().enumerate() {
                element(&mut all, 0xAE, &described(i as u64 + 1, track));
            }
            all
        });
        // Where a seek may go: the clusters that begin with a whole picture.
        let cued: Vec<usize> = (0..starts.len())
            .filter(|&i| {
                let first = &self.frames[starts[i].0];
                first.key && films.is_none_or(|film| film == first.track)
            })
            .collect();
        // Each of them says as much as the others, so where the first cluster is can be told now.
        let cue = |time: i64, at: u64| {
            let mut place = Vec::new();
            number(&mut place, 0xF7, films.unwrap_or(0) as u64 + 1);
            element(&mut place, 0xF1, &at.to_be_bytes());
            let mut point = Vec::new();
            element(&mut point, 0xB3, &((time / TICK_US) as u64).to_be_bytes());
            element(&mut point, 0xB7, &place);
            let mut all = Vec::new();
            element(&mut all, 0xBB, &point);
            all
        };
        let cues = cued.len() as u64 * cue(0, 0).len() as u64;
        let first = front.len() as u64 + 12 + cues;
        front.extend_from_slice(&0x1C53_BB6Bu32.to_be_bytes());
        front.extend_from_slice(&long(cues));
        let mut at = first;
        let mut cued = cued.into_iter().peekable();
        for (i, start) in starts.iter().enumerate() {
            if cued.next_if_eq(&i).is_some() {
                front.extend_from_slice(&cue(start.1, at));
            }
            at += 12 + inside(i);
        }

        let mut new = Rewrapped::new(Wrapping::Matroska);
        let mut head = Vec::new();
        element(&mut head, 0x1A45_DFA3, &{
            let mut all = Vec::new();
            for (id, v) in [(0x4286, 1), (0x42F7, 1), (0x42F2, 4), (0x42F3, 8)] {
                number(&mut all, id, v);
            }
            element(&mut all, 0x4282, b"matroska");
            number(&mut all, 0x4287, 4);
            number(&mut all, 0x4285, 2);
            all
        });
        head.extend_from_slice(&0x1853_8067u32.to_be_bytes());
        head.extend_from_slice(&long(at));
        new.write(&head);
        new.write(&front);
        let mut pieces = self.pieces.iter();
        for (i, &(from, time)) in starts.iter().enumerate() {
            let mut head = Vec::with_capacity(22);
            head.extend_from_slice(&0x1F43_B675u32.to_be_bytes());
            head.extend_from_slice(&long(inside(i)));
            element(&mut head, 0xE7, &((time / TICK_US) as u64).to_be_bytes());
            new.write(&head);
            for (frame, size) in self.frames[from..end(i)].iter().zip(&sizes[from..end(i)]) {
                let mut head = [0xA3, 0, 0, 0, 0, 0x81 + frame.track as u8, 0, 0, 0];
                let size = u32::try_from(size + 4).ok().filter(|&s| s < 1 << 28)?;
                head[1..5].copy_from_slice(&(size | 1 << 28).to_be_bytes());
                let past = i16::try_from((frame.at_us - time) / TICK_US).ok()?;
                head[6..8].copy_from_slice(&past.to_be_bytes());
                head[8] = if frame.key { 0x80 } else { 0 };
                new.write(&head);
                for &piece in pieces.by_ref().take(frame.pieces) {
                    match piece {
                        Piece::Made { at, len } => {
                            new.write(&self.made[at as usize..(at + len) as usize]);
                        }
                        Piece::Old { .. } | Piece::Tape { .. } | Piece::Packed { .. } => {
                            new.push(piece)
                        }
                    }
                }
            }
        }
        Some(new)
    }
}

fn described(number_of: u64, track: &Track) -> Vec<u8> {
    let mut all = Vec::new();
    number(&mut all, 0xD7, number_of);
    number(&mut all, 0x73C5, number_of);
    let film = matches!(track.shows, Shows::Film { .. });
    number(&mut all, 0x83, if film { 1 } else { 2 });
    element(&mut all, 0x86, track.codec.as_bytes());
    if !track.private.is_empty() {
        element(&mut all, 0x63A2, &track.private);
    }
    let mut shows = Vec::new();
    match track.shows {
        Shows::Film { width, height } => {
            number(&mut shows, 0xB0, width.into());
            number(&mut shows, 0xBA, height.into());
            element(&mut all, 0xE0, &shows);
        }
        Shows::Sound { rate, channels } => {
            element(&mut shows, 0xB5, &rate.to_be_bytes());
            number(&mut shows, 0x9F, channels.into());
            element(&mut all, 0xE1, &shows);
        }
    }
    all
}

/// A length in eight bytes, whatever it is.
fn long(len: u64) -> [u8; 8] {
    (len | 1 << 56).to_be_bytes()
}

fn element(out: &mut Vec<u8>, id: u32, inside: &[u8]) {
    let id = id.to_be_bytes();
    let from = id.iter().position(|&b| b != 0).unwrap_or(3);
    out.extend_from_slice(&id[from..]);
    let len = inside.len() as u64;
    if len < 127 {
        out.push(0x80 | len as u8);
    } else {
        out.extend_from_slice(&long(len));
    }
    out.extend_from_slice(inside);
}

fn number(out: &mut Vec<u8>, id: u32, v: u64) {
    let bytes = v.to_be_bytes();
    let from = bytes.iter().position(|&b| b != 0).unwrap_or(7);
    element(out, id, &bytes[from..]);
}
