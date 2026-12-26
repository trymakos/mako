//! Pictures Windows has no reader for, read from their bytes: the plain formats of cameras, games,
//! films, scanners and old computers.
//!
//! Every size a file claims is checked before memory is asked for, and a file that ends early gives
//! what it had: what is missing stays empty.

mod drawing;
mod exr;
mod games;
mod layered;
mod moving;
mod plain;
mod shape;
mod unix;

pub use drawing::{Drawing, drawing};
use exr::exr;
use games::{dds, icon};
use layered::{icns, psd};
pub use moving::{Gif, Leaves, MovingPng, Place, Stage};
use plain::{farbfeld, hdr, pcx, pnm, qoi, tga, wbmp};
pub use shape::{
    Glance, Through, Way, lies, scaled, seen_through, size_of, upright, upright_at, way,
};
use unix::{dpx, sgi, sun, xbm, xpm, xwd};

/// More dots than this are refused: 100 million, a little over what a phone's camera makes.
const MOST_DOTS: u64 = 100_000_000;

/// A picture, its dots `0xAARRGGBB` with the colours already multiplied by the alpha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

/// What a file held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Held {
    Picture(Picture),
    /// Another file, one the system reads: a PNG in an icon, a bitmap with no heading of its own.
    File(Vec<u8>),
}

impl Picture {
    /// An empty one, or `None` when it would be too big or has no size.
    /// An empty one. `None` when it is larger than any that is shown.
    pub fn new(width: u32, height: u32) -> Option<Self> {
        let dots = u64::from(width) * u64::from(height);
        if dots == 0 || dots > MOST_DOTS {
            return None;
        }
        Some(Self {
            width,
            height,
            pixels: vec![0; dots as usize],
        })
    }

    fn row(&mut self, y: usize) -> &mut [u32] {
        let width = self.width as usize;
        &mut self.pixels[y * width..(y + 1) * width]
    }

    /// The same, upside down.
    fn flip(&mut self) {
        let (width, height) = (self.width as usize, self.height as usize);
        for y in 0..height / 2 {
            let (top, bottom) = self.pixels.split_at_mut((height - 1 - y) * width);
            top[y * width..(y + 1) * width].swap_with_slice(&mut bottom[..width]);
        }
    }
}

/// A dot of these colours, multiplied by its alpha.
fn dot(r: u8, g: u8, b: u8, a: u8) -> u32 {
    let by = |c: u8| (u32::from(c) * u32::from(a) + 127) / 255;
    u32::from(a) << 24 | by(r) << 16 | by(g) << 8 | by(b)
}

fn grey(v: u8) -> u32 {
    dot(v, v, v, 255)
}

/// Light as a film or a game measures it, brought to what a screen shows.
fn lit(v: f32) -> u8 {
    let v = if v.is_finite() { v.max(0.0) } else { 0.0 };
    let v = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.min(1.0).powf(1.0 / 2.4) - 0.055
    };
    (v * 255.0 + 0.5) as u8
}

/// The bytes of a file, read in order. Past the end everything is zero or `None`.
#[derive(Clone)]
struct Bytes<'a> {
    all: &'a [u8],
    at: usize,
}

impl<'a> Bytes<'a> {
    fn new(all: &'a [u8]) -> Self {
        Self { all, at: 0 }
    }

    fn from(all: &'a [u8], at: usize) -> Self {
        Self { all, at }
    }

    fn left(&self) -> usize {
        self.all.len().saturating_sub(self.at)
    }

    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(len)?;
        let part = self.all.get(self.at..end)?;
        self.at = end;
        Some(part)
    }

    /// As much of `len` as there is.
    fn up_to(&mut self, len: usize) -> &'a [u8] {
        self.take(len.min(self.left())).unwrap_or(&[])
    }

    fn skip(&mut self, len: usize) {
        self.at = self.at.saturating_add(len);
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn be16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }

    fn be32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn le16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }

    fn le32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// The next word of a text, over spaces and `#` comments.
    fn word(&mut self) -> Option<&'a str> {
        loop {
            while self.all.get(self.at)?.is_ascii_whitespace() {
                self.at += 1;
            }
            if self.all[self.at] != b'#' {
                break;
            }
            while *self.all.get(self.at)? != b'\n' {
                self.at += 1;
            }
        }
        let from = self.at;
        while self
            .all
            .get(self.at)
            .is_some_and(|b| !b.is_ascii_whitespace())
        {
            self.at += 1;
        }
        std::str::from_utf8(&self.all[from..self.at]).ok()
    }

    fn number(&mut self) -> Option<u32> {
        self.word()?.parse().ok()
    }

    fn line(&mut self) -> Option<&'a [u8]> {
        if self.left() == 0 {
            return None;
        }
        let rest = &self.all[self.at..];
        let len = rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
        self.at += len + 1;
        Some(&rest[..len])
    }
}

/// Reads the picture in `bytes`, by what they begin with and, for those that begin with nothing of
/// their own, by the `extension` of the file.
pub fn read(bytes: &[u8], extension: &str) -> Option<Held> {
    let extension = extension.to_ascii_lowercase();
    let picture = match bytes {
        [b'P', b'1'..=b'7' | b'F' | b'f', ..] => pnm(bytes),
        [b'q', b'o', b'i', b'f', ..] => qoi(bytes),
        [b'#', b'?', ..] => hdr(bytes),
        [b'8', b'B', b'P', b'S', ..] => psd(bytes),
        [0x01, 0xDA, ..] => sgi(bytes),
        [b'S', b'D', b'P', b'X', ..] | [b'X', b'P', b'D', b'S', ..] => dpx(bytes),
        [0x59, 0xA6, 0x6A, 0x95, ..] => sun(bytes),
        [0x76, 0x2F, 0x31, 0x01, ..] => exr(bytes),
        [b'D', b'D', b'S', b' ', ..] => dds(bytes),
        [b'f', b'a', b'r', b'b', b'f', b'e', b'l', b'd', ..] => farbfeld(bytes),
        [b'i', b'c', b'n', b's', ..] => return icns(bytes),
        [0, 0, 1 | 2, 0, ..] if matches!(extension.as_str(), "ico" | "cur") => return icon(bytes),
        [0x0A, 0 | 2..=5, 0 | 1, ..] => pcx(bytes),
        [40, 0, 0, 0, ..] if extension == "dib" => {
            return games::bare_bitmap(bytes).map(Held::File);
        }
        _ => match extension.as_str() {
            "tga" | "vda" | "icb" | "vst" => tga(bytes),
            "xbm" => xbm(bytes),
            "xpm" => xpm(bytes),
            "xwd" => xwd(bytes),
            "wbmp" => wbmp(bytes),
            _ => None,
        },
    }?;
    Some(Held::Picture(picture))
}

#[cfg(test)]
mod tests;
