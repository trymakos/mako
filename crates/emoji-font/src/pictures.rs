//! The pictures of the emojis, in both of the ways apps look for them.
//!
//! Windows' own text engine, and with it nearly every app, reads them from `sbix`. Firefox reads
//! no pictures from there: it has the same ones in `SVG `, each a drawing with the picture in it.

use std::io::Write;

use flate2::Compression;
use flate2::write::GzEncoder;

use crate::png;
use crate::sfnt::u32_at;
use crate::trace::Place;

/// The pictures of one size, by glyph.
pub(crate) struct Strike<'a> {
    pub side: usize,
    files: Vec<Option<&'a [u8]>>,
}

impl<'a> Strike<'a> {
    #[cfg(test)]
    pub(crate) const fn for_test(side: usize, files: Vec<Option<&'a [u8]>>) -> Self {
        Self { side, files }
    }

    pub(crate) fn of(&self, glyph: u16) -> Option<&'a [u8]> {
        *self.files.get(usize::from(glyph))?
    }

    pub(crate) fn forget(&mut self, glyph: u16) {
        if let Some(file) = self.files.get_mut(usize::from(glyph)) {
            *file = None;
        }
    }

    /// Has a place for each of `glyphs`, those that came after it was read too.
    pub(crate) fn reach(&mut self, glyphs: u16) {
        self.files.resize(usize::from(glyphs), None);
    }
}

/// The strikes of an `sbix` table, the smallest first.
pub(crate) fn read(table: &[u8], glyphs: u16) -> Option<Vec<Strike<'_>>> {
    let mut strikes = (0..u32_at(table, 4)? as usize)
        .map(|nth| {
            let strike = table.get(u32_at(table, 8 + nth * 4)? as usize..)?;
            let files: Vec<_> = (0..usize::from(glyphs))
                .map(|glyph| {
                    let from = u32_at(strike, 4 + glyph * 4)? as usize;
                    let file = strike.get(from..u32_at(strike, 8 + glyph * 4)? as usize)?;
                    Some(match file.get(4..8) {
                        Some(b"png ") => Some(&file[8..]),
                        _ => None,
                    })
                })
                .collect::<Option<_>>()?;
            let (side, tall) = png::size(files.iter().copied().flatten().next()?)?;
            (side == tall).then_some(Strike { side, files })
        })
        .collect::<Option<Vec<_>>>()?;
    strikes.sort_by_key(|strike| strike.side);
    Some(strikes)
}

/// How many pixels an em has when a picture of `side` pixels fills its `place`.
fn pixels_per_em(side: usize, place: Place, em: f32) -> f32 {
    (side as f32 * em / place.side).round()
}

pub(crate) fn write_bitmaps(strikes: &[Strike<'_>], place: Place, em: f32) -> Option<Vec<u8>> {
    let mut table = Vec::new();
    // Version 1, and only the pictures are drawn.
    table.extend([0, 1, 0, 1]);
    table.extend((strikes.len() as u32).to_be_bytes());
    let first = 8 + strikes.len() * 4;
    let mut bodies: Vec<u8> = Vec::new();
    for strike in strikes {
        table.extend(u32::try_from(first + bodies.len()).ok()?.to_be_bytes());
        let per_em = pixels_per_em(strike.side, place, em);
        let left = (place.left * per_em / em).round() as i16;
        let bottom = ((place.top - place.side) * per_em / em).round() as i16;
        bodies.extend((per_em as u16).to_be_bytes());
        bodies.extend(72u16.to_be_bytes());
        let mut from = 4 + (strike.files.len() + 1) * 4;
        for file in &strike.files {
            bodies.extend(u32::try_from(from).ok()?.to_be_bytes());
            from += file.map_or(0, |file| file.len() + 8);
        }
        bodies.extend(u32::try_from(from).ok()?.to_be_bytes());
        for file in strike.files.iter().flatten() {
            bodies.extend(left.to_be_bytes());
            bodies.extend(bottom.to_be_bytes());
            bodies.extend(b"png ");
            bodies.extend(*file);
        }
        bodies.resize(bodies.len().next_multiple_of(4), 0);
    }
    table.extend(bodies);
    Some(table)
}

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let whole = three
            .iter()
            .chain(&[0; 2])
            .take(3)
            .fold(0, |all, byte| all << 8 | u32::from(*byte));
        for nth in 0..4 {
            if nth <= three.len() {
                let at = whole >> (18 - nth * 6) & 63;
                text.push(char::from(LETTERS[at as usize]));
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// A drawing for each glyph, packed. Up is down in them.
pub(crate) fn write_drawings(strike: &Strike<'_>, place: Place) -> Option<Vec<u8>> {
    let glyphs = || (0..=u16::MAX).zip(&strike.files).filter_map(|(glyph, file)| Some((glyph, (*file)?)));
    let count = glyphs().count();
    // Version 0, and where the list of them is.
    let mut table = vec![0, 0, 0, 0, 0, 10, 0, 0, 0, 0];
    table.extend(u16::try_from(count).ok()?.to_be_bytes());
    let first = 2 + count * 12;
    let mut drawings: Vec<u8> = Vec::new();
    for (glyph, file) in glyphs() {
        let drawing = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><g id="glyph{glyph}"><image x="{}" y="{}" width="{side}" height="{side}" xlink:href="data:image/png;base64,{}"/></g></svg>"#,
            place.left.round(),
            -place.top.round(),
            base64(file),
            side = place.side.round(),
        );
        // It takes the third back that writing it as letters costs; more effort takes no more.
        let mut packed = GzEncoder::new(Vec::new(), Compression::new(3));
        packed.write_all(drawing.as_bytes()).ok()?;
        let packed = packed.finish().ok()?;
        table.extend(glyph.to_be_bytes());
        table.extend(glyph.to_be_bytes());
        table.extend(u32::try_from(first + drawings.len()).ok()?.to_be_bytes());
        table.extend((packed.len() as u32).to_be_bytes());
        drawings.extend(packed);
    }
    table.extend(drawings);
    Some(table)
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;
    use crate::sfnt::u16_at;

    #[test]
    fn letters_for_bytes() {
        for (bytes, text) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foobar", "Zm9vYmFy"),
            (&[0xFF, 0xFE, 0xFD], "//79"),
        ] {
            assert_eq!(base64(bytes), text);
        }
    }

    #[test]
    fn both_have_the_same_pictures_in_the_same_place() {
        let (small, large) = (
            png::write(4, &[[1, 2, 3, 255]; 16], 0),
            png::write(8, &[[9, 8, 7, 255]; 64], 0),
        );
        let strike = |file: &'static [u8]| Strike {
            side: png::size(file).unwrap().0,
            files: vec![None, Some(file), None],
        };
        let strikes = [strike(small.leak()), strike(large.leak())];
        let place = Place {
            left: 200.0,
            top: 800.0,
            side: 1000.0,
        };
        let table = write_bitmaps(&strikes, place, 1000.0).unwrap();
        let back = read(&table, 3).unwrap();
        assert_eq!(back.iter().map(|strike| strike.side).collect::<Vec<_>>(), [4, 8]);
        for (back, had) in back.iter().zip(&strikes) {
            assert_eq!(back.of(1), had.of(1));
            assert!(back.of(0).is_none() && back.of(2).is_none() && back.of(9).is_none());
        }
        // The larger: 8 pixels to an em, 2 of them to the right and 2 down.
        let at = u32_at(&table, 12).unwrap() as usize;
        assert_eq!(u16_at(&table, at), Some(8));
        let file = at + u32_at(&table, at + 8).unwrap() as usize;
        assert_eq!(table[file..file + 8], *b"\x00\x02\xFF\xFEpng ");

        let table = write_drawings(&strikes[1], place).unwrap();
        assert_eq!((u16_at(&table, 10), u16_at(&table, 12), u16_at(&table, 14)), (Some(1), Some(1), Some(1)));
        let from = 10 + u32_at(&table, 16).unwrap() as usize;
        let mut drawing = String::new();
        flate2::read::GzDecoder::new(&table[from..from + u32_at(&table, 20).unwrap() as usize])
            .read_to_string(&mut drawing)
            .unwrap();
        assert!(drawing.contains(r#"<g id="glyph1"><image x="200" y="-800" width="1000" height="1000""#));
        assert!(drawing.contains(&base64(strikes[1].of(1).unwrap())));
    }
}
