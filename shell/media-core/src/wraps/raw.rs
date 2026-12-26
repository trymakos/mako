//! Pictures as a camera sees them, of no wrapping at all, in the oldest one of Windows.

use std::io::{Read, Seek};

use super::{Old, Piece, Rewrapped, Turn, Wrapping};

/// What the lengths of the new file can say.
const LARGEST: u64 = u32::MAX as u64 - (1 << 20);
const LARGEST_SIDE: u32 = 8_192;

pub(super) fn y4m(old: &mut Old<impl Read + Seek>) -> Option<Rewrapped> {
    let head = old.get(0, old.len.min(256) as usize)?;
    let first = head.iter().position(|v| *v == b'\n')? + 1;
    let line = std::str::from_utf8(&head[..first - 1]).ok()?.to_owned();
    let told = |key: char| line.split(' ').skip(1).find_map(|v| v.strip_prefix(key));
    let (width, height): (u32, u32) = (told('W')?.parse().ok()?, told('H')?.parse().ok()?);
    let is_whole = |side: u32| (2..=LARGEST_SIDE).contains(&side) && side.is_multiple_of(2);
    // The colours at a quarter of the size, of eight bits.
    let is_known =
        told('C').is_none_or(|c| matches!(c, "420" | "420jpeg" | "420paldv" | "420mpeg2"));
    if !is_whole(width) || width % 4 != 0 || !is_whole(height) || !is_known {
        return None;
    }
    let (rate, scale) = told('F')?.split_once(':')?;
    let (rate, scale): (u32, u32) = (rate.parse().ok()?, scale.parse().ok()?);
    if rate == 0 || scale == 0 {
        return None;
    }

    let size = width * height * 3 / 2;
    let mut frames = Vec::new();
    let mut at = first as u64;
    while (frames.len() as u64 + 1) * u64::from(size + 24) < LARGEST {
        let head = old.len.saturating_sub(at).min(64) as usize;
        let Some(end) = old.get(at, head).and_then(|line| {
            line.starts_with(b"FRAME")
                .then(|| line.iter().position(|v| *v == b'\n'))
                .flatten()
        }) else {
            break;
        };
        let from = at + end as u64 + 1;
        at = from + u64::from(size);
        if at > old.len {
            break;
        }
        frames.push(from);
    }
    let count = u32::try_from(frames.len()).ok().filter(|n| *n > 0)?;

    let longs =
        |values: &[u32]| -> Vec<u8> { values.iter().flat_map(|v| v.to_le_bytes()).collect() };
    let chunk = |name: &[u8; 4], body: &[u8]| {
        [name.as_slice(), &(body.len() as u32).to_le_bytes(), body].concat()
    };
    let each = (1_000_000 * u64::from(scale) / u64::from(rate)) as u32;
    let mut stream = b"vidsI420".to_vec();
    stream.extend(longs(&[0, 0, 0, scale, rate, 0, count, size, u32::MAX, 0]));
    stream.extend([0, 0, 0, 0]);
    stream.extend(
        [width as u16, height as u16]
            .iter()
            .flat_map(|v| v.to_le_bytes()),
    );
    let mut picture = longs(&[40, width, height, 12 << 16 | 1]);
    picture.extend(b"I420");
    picture.extend(longs(&[size, 0, 0, 0, 0]));
    let list = [
        b"strl".as_slice(),
        &chunk(b"strh", &stream),
        &chunk(b"strf", &picture),
    ]
    .concat();
    let about = longs(&[
        each, 0, 0, 0x10, count, 0, 1, size, width, height, 0, 0, 0, 0,
    ]);
    let head = [
        b"hdrl".as_slice(),
        &chunk(b"avih", &about),
        &chunk(b"LIST", &list),
    ]
    .concat();
    let head = chunk(b"LIST", &head);

    let body = 4 + count * (size + 8);
    let mut new = Rewrapped::new(Wrapping::Avi);
    new.write(b"RIFF");
    new.write(&(4 + head.len() as u32 + 8 + body + 8 + count * 16).to_le_bytes());
    new.write(b"AVI ");
    new.write(&head);
    new.write(b"LIST");
    new.write(&body.to_le_bytes());
    new.write(b"movi");
    for at in frames {
        new.write(b"00db");
        new.write(&size.to_le_bytes());
        new.push(Piece::Old {
            at,
            len: u64::from(size),
            turn: Turn::Same,
        });
    }
    new.write(b"idx1");
    new.write(&(count * 16).to_le_bytes());
    for i in 0..count {
        new.write(b"00db");
        new.write(&longs(&[0x10, 4 + i * (size + 8), size]));
    }
    Some(new)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::super::rewrap;
    use super::*;

    #[test]
    fn raw_pictures_become_a_film_of_as_many() {
        let mut file = b"YUV4MPEG2 W8 H4 F30000:1001 Ip C420jpeg\n".to_vec();
        for i in 0..3u8 {
            file.extend(b"FRAME\n");
            file.extend([i + 1; 48]);
        }
        file.extend(b"FRAME\ncut");
        let mut file = Cursor::new(file);
        let new = rewrap(&mut file, "y4m").unwrap();
        assert_eq!(new.wrapping, Wrapping::Avi);
        let mut out = vec![0; new.size() as usize];
        assert_eq!(new.read_at(0, &mut out, &mut file).unwrap(), out.len());
        let long = |at: usize| u32::from_le_bytes(out[at..at + 4].try_into().unwrap());
        assert_eq!(long(4) as usize, out.len() - 8);
        assert_eq!(long(16) as usize, 4 + 8 + 56 + 8 + 4 + 8 + 56 + 8 + 40);
        let movi = out.windows(4).position(|v| v == b"movi").unwrap();
        assert_eq!(long(movi - 4), 4 + 3 * 56);
        for i in 0..3usize {
            let at = movi + 4 + i * 56;
            assert_eq!(&out[at..at + 4], b"00db");
            assert!(out[at + 8..at + 56].iter().all(|v| *v == i as u8 + 1));
            let index = movi + 4 + 3 * 56 + 8 + i * 16;
            assert_eq!(long(index + 8) as usize, at - movi);
        }
        let mut deep = Cursor::new(b"YUV4MPEG2 W8 H4 F25:1 C420p10\nFRAME\n".to_vec());
        assert!(rewrap(&mut deep, "y4m").is_none());
    }
}
