//! The box a font comes in: tables by name, with sums.

use std::ops::Range;

pub(crate) type Tag = [u8; 4];

pub(crate) fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

pub(crate) fn i16_at(data: &[u8], at: usize) -> Option<i16> {
    Some(u16_at(data, at)? as i16)
}

pub(crate) fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// Writes over what is at `at`, which has to be there.
pub(crate) fn put(data: &mut [u8], at: usize, what: &[u8]) -> Option<()> {
    data.get_mut(at..at + what.len())?.copy_from_slice(what);
    Some(())
}

pub(crate) struct Font<'a> {
    data: &'a [u8],
    tables: Vec<(Tag, Range<usize>)>,
}

impl<'a> Font<'a> {
    pub(crate) fn parse(data: &'a [u8]) -> Option<Self> {
        let count = usize::from(u16_at(data, 4)?);
        let tables = (0..count)
            .map(|nth| {
                let at = 12 + nth * 16;
                let (from, len) = (u32_at(data, at + 8)? as usize, u32_at(data, at + 12)? as usize);
                let all = from..from.checked_add(len)?;
                data.get(all.clone())?;
                Some((data.get(at..at + 4)?.try_into().ok()?, all))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self { data, tables })
    }

    pub(crate) fn table(&self, tag: &Tag) -> Option<&'a [u8]> {
        let (_, all) = self.tables.iter().find(|(name, _)| name == tag)?;
        self.data.get(all.clone())
    }

    pub(crate) fn glyphs(&self) -> Option<u16> {
        u16_at(self.table(b"maxp")?, 4)
    }

    /// How far a glyph moves the pen.
    pub(crate) fn advance(&self, glyph: u16) -> Option<u16> {
        let measured = u16_at(self.table(b"hhea")?, 34)?.checked_sub(1)?;
        u16_at(self.table(b"hmtx")?, usize::from(glyph.min(measured)) * 4)
    }
}

fn sum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0, |sum: u32, four| {
        let mut whole = [0; 4];
        whole[..four.len()].copy_from_slice(four);
        sum.wrapping_add(u32::from_be_bytes(whole))
    })
}

/// A font of `tables`, among them `head`.
pub(crate) fn join(mut tables: Vec<(Tag, Vec<u8>)>) -> Option<Vec<u8>> {
    tables.sort_by_key(|(tag, _)| *tag);
    let count = tables.len();
    let largest = 1usize << count.checked_ilog2()?;
    let mut font = Vec::with_capacity(
        12 + tables.iter().map(|(_, table)| table.len() + 20).sum::<usize>(),
    );
    font.extend(0x0001_0000u32.to_be_bytes());
    for part in [
        count,
        largest * 16,
        largest.ilog2() as usize,
        (count - largest) * 16,
    ] {
        font.extend(u16::try_from(part).ok()?.to_be_bytes());
    }
    let mut from = 12 + count * 16;
    let mut head = None;
    for (tag, table) in &mut tables {
        if tag == b"head" {
            put(table, 8, &[0; 4])?;
            head = Some(from);
        }
        font.extend(&*tag);
        for part in [sum(table), u32::try_from(from).ok()?, u32::try_from(table.len()).ok()?] {
            font.extend(part.to_be_bytes());
        }
        from += table.len().next_multiple_of(4);
    }
    for (_, table) in &tables {
        font.extend(table);
        font.resize(font.len().next_multiple_of(4), 0);
    }
    let balance = 0xB1B0_AFBAu32.wrapping_sub(sum(&font));
    put(&mut font, head? + 8, &balance.to_be_bytes())?;
    Some(font)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_joined_is_read_back_and_its_sum_is_the_one_fonts_have() {
        let tables = vec![
            (*b"zzzz", vec![1, 2, 3, 4, 5]),
            (*b"head", vec![7; 54]),
            (*b"maxp", vec![0, 1, 0, 0, 0, 9]),
        ];
        let font = join(tables).unwrap();
        assert_eq!(sum(&font), 0xB1B0_AFBA);
        let read = Font::parse(&font).unwrap();
        assert_eq!(read.table(b"zzzz"), Some(&[1, 2, 3, 4, 5][..]));
        assert_eq!(read.glyphs(), Some(9));
        assert_eq!(read.table(b"none"), None);
        // The names are in order, as those who search them by halves need.
        let names: Vec<_> = read.tables.iter().map(|(tag, _)| *tag).collect();
        assert_eq!(names, [*b"head", *b"maxp", *b"zzzz"]);
    }

    #[test]
    fn a_font_cut_short_is_none() {
        let font = join(vec![(*b"head", vec![0; 54])]).unwrap();
        assert!(Font::parse(&font[..font.len() - 8]).is_none());
        assert!(Font::parse(&font[..10]).is_none());
        assert!(Font::parse(&[]).is_none());
    }
}
