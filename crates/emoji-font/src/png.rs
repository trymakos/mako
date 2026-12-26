//! Reads the pictures of the emojis: PNG of 8 bits to a channel, not interlaced, as they all are.

use std::io::Read;

use flate2::read::ZlibDecoder;

use crate::sfnt::u32_at;

/// Pictures larger than this are none of ours.
const LARGEST: usize = 512;

pub(crate) struct Picture {
    pub width: usize,
    pub height: usize,
    /// Red, green, blue and how solid it is, not multiplied by it.
    pub pixels: Vec<[u8; 4]>,
}

pub(crate) fn size(file: &[u8]) -> Option<(usize, usize)> {
    file.starts_with(b"\x89PNG\r\n\x1a\n").then_some(())?;
    Some((u32_at(file, 16)? as usize, u32_at(file, 20)? as usize))
}

pub(crate) fn read(file: &[u8]) -> Option<Picture> {
    let (width, height) = size(file)?;
    if !(1..=LARGEST).contains(&width) || !(1..=LARGEST).contains(&height) {
        return None;
    }
    let (depth, kind, interlaced) = (*file.get(24)?, *file.get(25)?, *file.get(28)?);
    let channels = match kind {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return None,
    };
    if depth != 8 || interlaced != 0 {
        return None;
    }
    let (mut packed, mut colours, mut solid) = (Vec::new(), &[][..], &[][..]);
    let mut at = 8;
    while let Some(len) = u32_at(file, at) {
        let body = file.get(at + 8..(at + 8).checked_add(len as usize)?)?;
        match file.get(at + 4..at + 8)? {
            b"IDAT" => packed.extend(body),
            b"PLTE" => colours = body,
            b"tRNS" => solid = body,
            b"IEND" => break,
            _ => {}
        }
        at += 12 + len as usize;
    }
    let row = width * channels;
    let mut lines = Vec::new();
    let all = (row + 1) * height;
    ZlibDecoder::new(&packed[..])
        .take(all as u64)
        .read_to_end(&mut lines)
        .ok()?;
    if lines.len() != all {
        return None;
    }
    let mut above = vec![0; row];
    let mut pixels = Vec::with_capacity(width * height);
    for line in lines.chunks_exact_mut(row + 1) {
        let (filter, line) = line.split_first_mut()?;
        undo(*filter, line, &above, channels)?;
        for pixel in line.chunks_exact(channels) {
            pixels.push(match *pixel {
                [r, g, b, a] => [r, g, b, a],
                [r, g, b] => [r, g, b, 255],
                [grey, a] => [grey, grey, grey, a],
                [grey] if kind == 0 => [grey, grey, grey, 255],
                [nth] => {
                    let colour = colours.get(usize::from(nth) * 3..)?.get(..3)?;
                    let a = solid.get(usize::from(nth)).copied().unwrap_or(255);
                    [colour[0], colour[1], colour[2], a]
                }
                _ => return None,
            });
        }
        above.copy_from_slice(line);
    }
    Some(Picture {
        width,
        height,
        pixels,
    })
}

fn undo(filter: u8, line: &mut [u8], above: &[u8], channels: usize) -> Option<()> {
    for at in 0..line.len() {
        let before = |of: &[u8]| at.checked_sub(channels).map_or(0, |at| of[at]);
        let (left, up, corner) = (before(line), above[at], before(above));
        let guess = match filter {
            0 => 0,
            1 => left,
            2 => up,
            3 => u16::midpoint(u16::from(left), u16::from(up)) as u8,
            4 => nearest(left, up, corner),
            _ => return None,
        };
        line[at] = line[at].wrapping_add(guess);
    }
    Some(())
}

fn nearest(left: u8, up: u8, corner: u8) -> u8 {
    let [a, b, c] = [left, up, corner].map(i16::from);
    let guess = a + b - c;
    let [to_a, to_b, to_c] = [a, b, c].map(|of| (guess - of).abs());
    if to_a <= to_b && to_a <= to_c {
        left
    } else if to_b <= to_c {
        up
    } else {
        corner
    }
}

/// A picture as a file, for tests.
#[cfg(test)]
pub(crate) fn write(width: usize, pixels: &[[u8; 4]], filter: u8) -> Vec<u8> {
    use std::io::Write;

    let height = pixels.len() / width;
    let rows: Vec<Vec<u8>> = pixels.chunks(width).map(<[_]>::concat).collect();
    let mut lines = Vec::new();
    for (y, row) in rows.iter().enumerate() {
        let none = vec![0; row.len()];
        let above = if y == 0 { &none } else { &rows[y - 1] };
        lines.push(filter);
        for at in 0..row.len() {
            let before = |of: &[u8]| at.checked_sub(4).map_or(0, |at| of[at]);
            let guess = match filter {
                0 => 0,
                1 => before(row),
                2 => above[at],
                3 => ((u16::from(before(row)) + u16::from(above[at])) / 2) as u8,
                _ => nearest(before(row), above[at], before(above)),
            };
            lines.push(row[at].wrapping_sub(guess));
        }
    }
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    packed.write_all(&lines).unwrap();
    let mut head = Vec::new();
    head.extend((width as u32).to_be_bytes());
    head.extend((height as u32).to_be_bytes());
    head.extend([8, 6, 0, 0, 0]);
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    for (name, body) in [
        (b"IHDR", head),
        (b"IDAT", packed.finish().unwrap()),
        (b"IEND", Vec::new()),
    ] {
        file.extend((body.len() as u32).to_be_bytes());
        file.extend(name);
        file.extend(body);
        file.extend([0; 4]);
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_filter_gives_the_same_picture_back() {
        let pixels: Vec<[u8; 4]> = (0..35u32)
            .map(|i| [i * 37, i * 91 + 5, 255 - i * 3, 40 + i * 6].map(|c| (c % 256) as u8))
            .collect();
        for filter in 0..=4 {
            let picture = read(&write(7, &pixels, filter)).unwrap();
            assert_eq!((picture.width, picture.height), (7, 5));
            assert_eq!(picture.pixels, pixels, "filter {filter}");
        }
    }

    #[test]
    fn what_is_no_picture_is_none() {
        let file = write(2, &[[1, 2, 3, 4]; 4], 0);
        assert!(read(&file[..40]).is_none());
        assert!(read(b"not a picture at all, by any means").is_none());
        let mut interlaced = file;
        interlaced[28] = 1;
        assert!(read(&interlaced).is_none());
    }
}
