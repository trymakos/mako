//! Which glyph a character has.

use std::collections::BTreeMap;

use crate::sfnt::{Tag, u16_at, u32_at};

pub(crate) type Glyphs = BTreeMap<u32, u16>;

pub(crate) struct Cmap<'a> {
    pub glyphs: Glyphs,
    /// What a character with a variation selector after it is, as it came.
    pub variations: Option<&'a [u8]>,
}

pub(crate) const NAME: Tag = *b"cmap";

pub(crate) fn read(table: &[u8]) -> Option<Cmap<'_>> {
    let mut read = Cmap {
        glyphs: Glyphs::new(),
        variations: None,
    };
    for nth in 0..usize::from(u16_at(table, 2)?) {
        let part = table.get(u32_at(table, 8 + nth * 8)? as usize..)?;
        match u16_at(part, 0)? {
            4 => short(part, &mut read.glyphs)?,
            12 => long(part, &mut read.glyphs)?,
            14 => read.variations = Some(part.get(..u32_at(part, 2)? as usize)?),
            _ => {}
        }
    }
    Some(read)
}

fn long(part: &[u8], glyphs: &mut Glyphs) -> Option<()> {
    for nth in 0..u32_at(part, 12)? as usize {
        let at = 16 + nth * 12;
        let (first, last) = (u32_at(part, at)?, u32_at(part, at + 4)?);
        let glyph = u32_at(part, at + 8)?;
        for code in first..=last.min(0x0010_FFFF) {
            glyphs.insert(code, u16::try_from(glyph + (code - first)).ok()?);
        }
    }
    Some(())
}

fn short(part: &[u8], glyphs: &mut Glyphs) -> Option<()> {
    let double = usize::from(u16_at(part, 6)?);
    for at in (0..double).step_by(2) {
        let last = u16_at(part, 14 + at)?;
        let first = u16_at(part, 16 + double + at)?;
        let delta = u16_at(part, 16 + double * 2 + at)?;
        let range_at = 16 + double * 3 + at;
        let range = usize::from(u16_at(part, range_at)?);
        for code in first..=last {
            let glyph = if range == 0 {
                code.wrapping_add(delta)
            } else {
                match u16_at(part, range_at + range + usize::from(code - first) * 2)? {
                    0 => 0,
                    glyph => glyph.wrapping_add(delta),
                }
            };
            if glyph != 0 && code != u16::MAX {
                glyphs.entry(u32::from(code)).or_insert(glyph);
            }
        }
    }
    Some(())
}

/// Characters that follow each other, with glyphs that do too: `(first, last, glyph)`.
fn runs(glyphs: impl Iterator<Item = (u32, u16)>) -> Vec<(u32, u32, u16)> {
    let mut runs: Vec<(u32, u32, u16)> = Vec::new();
    for (code, glyph) in glyphs {
        match runs.last_mut() {
            Some((first, last, of))
                if *last + 1 == code && u32::from(*of) + (code - *first) == u32::from(glyph) =>
            {
                *last = code;
            }
            _ => runs.push((code, code, glyph)),
        }
    }
    runs
}

pub(crate) fn write(cmap: &Cmap<'_>) -> Option<Vec<u8>> {
    let every = || cmap.glyphs.iter().map(|(code, glyph)| (*code, *glyph));
    let short = write_short(&runs(every().filter(|(code, _)| *code < 0xFFFF)))?;
    let long = write_long(&runs(every()));
    // In the order of their platforms.
    let parts: Vec<_> = [
        cmap.variations.map(|part| ((0u16, 5u16), part.to_vec())),
        Some(((3, 1), short)),
        Some(((3, 10), long)),
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut table = vec![0, 0];
    table.extend((parts.len() as u16).to_be_bytes());
    let mut from = 4 + parts.len() * 8;
    for ((platform, encoding), part) in &parts {
        table.extend(platform.to_be_bytes());
        table.extend(encoding.to_be_bytes());
        table.extend((from as u32).to_be_bytes());
        from += part.len();
    }
    for (_, part) in parts {
        table.extend(part);
    }
    Some(table)
}

fn write_long(runs: &[(u32, u32, u16)]) -> Vec<u8> {
    let mut part = vec![0, 12, 0, 0];
    for number in [16 + runs.len() as u32 * 12, 0, runs.len() as u32] {
        part.extend(number.to_be_bytes());
    }
    for (first, last, glyph) in runs {
        for number in [*first, *last, u32::from(*glyph)] {
            part.extend(number.to_be_bytes());
        }
    }
    part
}

fn write_short(runs: &[(u32, u32, u16)]) -> Option<Vec<u8>> {
    let mut segments: Vec<(u16, u16, u16)> = runs
        .iter()
        .map(|(first, last, glyph)| {
            let delta = glyph.wrapping_sub(*first as u16);
            (*first as u16, *last as u16, delta)
        })
        .collect();
    // The one that ends the table.
    segments.push((0xFFFF, 0xFFFF, 1));
    let count = u16::try_from(segments.len()).ok()?;
    let largest = 1u16 << count.ilog2();
    let mut part = Vec::new();
    for number in [
        4,
        16u16.checked_add(count.checked_mul(8)?)?,
        0,
        count * 2,
        largest * 2,
        largest.ilog2() as u16,
        (count - largest) * 2,
    ] {
        part.extend(number.to_be_bytes());
    }
    part.extend(segments.iter().flat_map(|(_, last, _)| last.to_be_bytes()));
    part.extend([0, 0]);
    part.extend(segments.iter().flat_map(|(first, ..)| first.to_be_bytes()));
    part.extend(segments.iter().flat_map(|(.., delta)| delta.to_be_bytes()));
    part.extend(segments.iter().flat_map(|_| [0, 0]));
    Some(part)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_lists_say_the_same_and_the_short_one_ends_where_it_has_to() {
        let glyphs: Glyphs = [
            (0x30, 6),
            (0x31, 7),
            (0x32, 40),
            (0x2764, 168),
            (0x1F600, 884),
            (0x1F601, 885),
        ]
        .into();
        let variations = [0, 14, 0, 0, 0, 10, 0, 0, 0, 0];
        let written = write(&Cmap {
            glyphs: glyphs.clone(),
            variations: Some(&variations),
        })
        .unwrap();
        let back = read(&written).unwrap();
        assert_eq!(back.glyphs, glyphs);
        assert_eq!(back.variations, Some(&variations[..]));

        // GDI's oldest road reads the short one alone.
        let mut alone = Glyphs::new();
        let at = u32_at(&written, 16).unwrap() as usize;
        assert_eq!(u16_at(&written, at), Some(4));
        short(&written[at..], &mut alone).unwrap();
        assert_eq!(alone.keys().copied().collect::<Vec<_>>(), [0x30, 0x31, 0x32, 0x2764]);
    }
}
