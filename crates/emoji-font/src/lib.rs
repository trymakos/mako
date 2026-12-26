#![forbid(unsafe_code)]
//! Makes the font that Windows can take for its own emojis, out of Google's Noto 3D.
//!
//! Windows and the apps on it ask for emojis by the name of a font, and never look at which file
//! answers. This makes such a file on the PC it is for, and only there: from the pictures Mako
//! downloaded from Google, and the letters of Mako iPanema. Nothing in it is Microsoft's but the
//! name it answers to and the room each emoji takes, so that no text moves when it is swapped.
//!
//! An app finds its emojis in one of three places, and all are filled:
//! - `sbix`, pictures: Windows' own text engine, and the browsers made from Chromium;
//! - `SVG `, the same pictures in drawings: Firefox;
//! - `glyf`, shapes in one colour: old apps, that never show an emoji in colour.

mod cmap;
mod outline;
mod pictures;
mod png;
mod sfnt;
mod trace;

use outline::{Drawn, Shape};
use pictures::Strike;
use sfnt::{Font, Tag, put};
use trace::Place;

/// The family every app asks for.
pub const FAMILY: &str = "Segoe UI Emoji";
/// What tells our font from Windows', whatever its file is called.
pub const MARK: &str = "Mako;Noto 3D 18.0;1";

/// The em, how far each emoji moves the pen, how wide a round face is and where its middle is: as
/// in Windows' font.
const EM: u16 = 2048;
const ADVANCE: u16 = 2812;
const FACE: f32 = 2162.0;
const MIDDLE: (f32, f32) = (1406.0, 722.0);
const SPACE: u16 = 561;
/// Above and below the line, and between two: what apps go by for the height of a line.
const LINE: [i16; 3] = [1491, -431, 269];
const TALLEST: [u16; 2] = [2210, 514];

/// The face that is measured.
const SMILE: u32 = 0x1F600;
/// Of the characters that are no emojis, the ones Windows' font has too.
const LETTERS: [(u32, u32); 8] = [
    (0x20, 0x17F),
    (0x192, 0x192),
    (0x2C6, 0x2DC),
    (0x2010, 0x2027),
    (0x2030, 0x2044),
    (0x20AC, 0x20AC),
    (0x2122, 0x2126),
    (0x2190, 0x22FF),
];
/// Asks for an emoji to be in one colour, and is nothing by itself; the one that asks for colours.
const PLAIN: u32 = 0xFE0E;
const COLOURED: u32 = 0xFE0F;

/// A source is not what it should be. Says what of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Broken(pub &'static str);

impl std::fmt::Display for Broken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the font's `{}` is not what was expected", self.0)
    }
}

impl std::error::Error for Broken {}

/// One of the characters: whether it is written, and not drawn.
fn is_letter(code: u32) -> bool {
    matches!(code, 0x23 | 0x2A | 0x30..=0x39)
}

/// The font, from Google's (`noto`) and Mako's own (`letters`), whose shapes are what is written.
pub fn make(noto: &[u8], letters: &[u8]) -> Result<Vec<u8>, Broken> {
    let noto = Font::parse(noto).ok_or(Broken("tables"))?;
    let letters = Font::parse(letters).ok_or(Broken("letters"))?;
    let glyphs = noto.glyphs().ok_or(Broken("maxp"))?;
    let of_noto = noto.table(b"cmap").and_then(cmap::read).ok_or(Broken("cmap"))?;
    let of_letters = letters.table(b"cmap").and_then(cmap::read).ok_or(Broken("letters"))?;
    let mut strikes = noto
        .table(b"sbix")
        .and_then(|table| pictures::read(table, glyphs))
        .ok_or(Broken("sbix"))?;
    let place = of_noto
        .glyphs
        .get(&SMILE)
        .and_then(|smile| place_by(strikes.last()?.of(*smile)?))
        .ok_or(Broken("smile"))?;

    let mut codes = of_noto.glyphs.clone();
    let mut widths = (0..glyphs)
        .map(|glyph| noto.advance(glyph).map(|advance| if advance == 0 { 0 } else { ADVANCE }))
        .collect::<Option<Vec<_>>>()
        .ok_or(Broken("hmtx"))?;
    let mut shapes: Vec<Option<Shape>> = vec![None; usize::from(glyphs)];

    // Letters: in the place of the empty ones a keycap is made of, or as glyphs of their own.
    let per_em = letters.table(b"head").and_then(|head| sfnt::u16_at(head, 18));
    let scale = f32::from(EM) / f32::from(per_em.filter(|em| *em > 0).ok_or(Broken("letters"))?);
    for code in LETTERS.into_iter().flat_map(|(first, last)| first..=last) {
        let had = codes.get(&code).copied();
        if had.is_some() && !is_letter(code) && code != 0x20 {
            continue;
        }
        let Some(&letter) = of_letters.glyphs.get(&code) else {
            continue;
        };
        let (Some(mut shape), Some(advance)) =
            (outline::read(&letters, letter), letters.advance(letter))
        else {
            return Err(Broken("letters"));
        };
        for point in shape.iter_mut().flatten() {
            (point.x, point.y) = (point.x * scale, point.y * scale);
        }
        let advance = if code == 0x20 {
            SPACE
        } else {
            (f32::from(advance) * scale).round() as u16
        };
        if let Some(glyph) = had {
            strikes.iter_mut().for_each(|strike| strike.forget(glyph));
            widths[usize::from(glyph)] = advance;
            shapes[usize::from(glyph)] = Some(shape);
        } else {
            codes.insert(code, u16::try_from(shapes.len()).map_err(|_| Broken("letters"))?);
            widths.push(advance);
            shapes.push(Some(shape));
        }
    }
    if let Some(&nothing) = codes.get(&COLOURED) {
        codes.insert(PLAIN, nothing);
    }

    let largest = strikes.last().ok_or(Broken("sbix"))?;
    let drawn = draw_all(&shapes, largest, place).ok_or(Broken("pictures"))?;
    let drawings = pictures::write_drawings(largest, place).ok_or(Broken("pictures"))?;
    // `sbix` has a place for every glyph, those that were added too.
    let all = u16::try_from(shapes.len()).map_err(|_| Broken("letters"))?;
    strikes.iter_mut().for_each(|strike| strike.reach(all));
    let bitmaps =
        pictures::write_bitmaps(&strikes, place, f32::from(EM)).ok_or(Broken("pictures"))?;
    let characters = cmap::write(&cmap::Cmap {
        glyphs: codes.clone(),
        variations: of_noto.variations,
    })
    .ok_or(Broken("cmap"))?;

    let copied = |tag: &Tag, name| Ok((*tag, noto.table(tag).ok_or(Broken(name))?.to_vec()));
    let mut tables = vec![
        (cmap::NAME, characters),
        copied(b"GSUB", "GSUB")?,
        (*b"sbix", bitmaps),
        (*b"SVG ", drawings),
        (*b"name", names(&noto, &letters)),
        (*b"meta", meta()),
        // Smooth at every size.
        (*b"gasp", vec![0, 1, 0, 1, 0xFF, 0xFF, 0, 0x0A]),
        (*b"post", post()),
    ];
    tables.extend(measures(&noto, &drawn, &widths, &codes).ok_or(Broken("head"))?);
    sfnt::join(tables).ok_or(Broken("tables"))
}

/// Whether a font is one of these, by the mark in its names.
pub fn is_ours(font: &[u8]) -> bool {
    let mark: Vec<u8> = MARK.encode_utf16().flat_map(u16::to_be_bytes).collect();
    Font::parse(font)
        .and_then(|font| font.table(b"name"))
        .is_some_and(|names| names.windows(mark.len()).any(|part| part == mark))
}

/// The family a font answers to, the one apps ask for it by.
pub fn family(font: &[u8]) -> Option<String> {
    named(&Font::parse(font)?, 1)
}

/// Where the pictures go for the round face in `smile` to be as large as Windows', and there.
fn place_by(smile: &[u8]) -> Option<Place> {
    let picture = png::read(smile)?;
    let there = |at: usize| picture.pixels[at][3] > 127;
    let of_all = || (0..picture.pixels.len()).filter(|at| there(*at));
    let across = || of_all().map(|at| at % picture.width);
    let down = || of_all().map(|at| at / picture.width);
    let (left, right) = (across().min()? as f32, across().max()? as f32 + 1.0);
    let (top, bottom) = (down().min()? as f32, down().max()? as f32 + 1.0);
    let per_pixel = FACE / (right - left).max(bottom - top);
    Some(Place {
        left: MIDDLE.0 - (left + right) * 0.5 * per_pixel,
        top: MIDDLE.1 + (top + bottom) * 0.5 * per_pixel,
        side: picture.width as f32 * per_pixel,
    })
}

/// The shape of each glyph: a letter's own, or what its picture looks like in one colour.
fn draw_all(shapes: &[Option<Shape>], strike: &Strike<'_>, place: Place) -> Option<Vec<Drawn>> {
    let draw = |(nth, shape): (usize, &Option<Shape>)| match (shape, strike.of(nth as u16)) {
        (Some(shape), _) => outline::draw(shape),
        (None, Some(file)) => outline::draw(&trace::trace(&png::read(file)?, place)),
        (None, None) => Some(Drawn::default()),
    };
    // A few thousand pictures: shared by those who are free, four at most.
    let hands = std::thread::available_parallelism().map_or(1, |all| all.get().clamp(1, 4));
    let each = shapes.len().div_ceil(hands).max(1);
    std::thread::scope(|scope| {
        let parts: Vec<_> = shapes
            .chunks(each)
            .enumerate()
            .map(|(part, shapes)| {
                scope.spawn(move || {
                    let numbered = shapes.iter().enumerate();
                    numbered
                        .map(|(nth, shape)| draw((part * each + nth, shape)))
                        .collect::<Option<Vec<_>>>()
                })
            })
            .collect();
        let mut all = Vec::with_capacity(shapes.len());
        for part in parts {
            all.extend(part.join().ok()??);
        }
        Some(all)
    })
}

/// The tables that say how large everything is, and `glyf` with them.
fn measures(
    noto: &Font<'_>,
    drawn: &[Drawn],
    widths: &[u16],
    codes: &cmap::Glyphs,
) -> Option<Vec<(Tag, Vec<u8>)>> {
    let (mut shapes, mut places, mut metrics) = (Vec::new(), vec![0; 4], Vec::new());
    for (drawn, width) in drawn.iter().zip(widths) {
        shapes.extend(&drawn.bytes);
        places.extend(u32::try_from(shapes.len()).ok()?.to_be_bytes());
        metrics.extend(width.to_be_bytes());
        metrics.extend(drawn.room.0.to_be_bytes());
    }
    let inked = || drawn.iter().filter(|drawn| !drawn.bytes.is_empty());
    let room = [
        inked().map(|drawn| drawn.room.0).min()?,
        inked().map(|drawn| drawn.room.1).min()?,
        inked().map(|drawn| drawn.room.2).max()?,
        inked().map(|drawn| drawn.room.3).max()?,
    ];
    let count = u16::try_from(drawn.len()).ok()?.to_be_bytes();

    let mut head = noto.table(b"head")?.to_vec();
    put(&mut head, 18, &EM.to_be_bytes())?;
    put(&mut head, 36, &room.map(i16::to_be_bytes).concat())?;
    // Places of four bytes.
    put(&mut head, 50, &[0, 1])?;

    let mut hhea = noto.table(b"hhea")?.to_vec();
    put(&mut hhea, 4, &LINE.map(i16::to_be_bytes).concat())?;
    put(&mut hhea, 10, &widths.iter().max()?.to_be_bytes())?;
    let right = i16::try_from(ADVANCE).ok()?.saturating_sub(room[2]);
    put(&mut hhea, 12, &[room[0], right, room[2]].map(i16::to_be_bytes).concat())?;
    put(&mut hhea, 34, &count)?;

    let mut maxp = vec![0, 1, 0, 0];
    maxp.extend(count);
    maxp.extend(drawn.iter().map(|drawn| drawn.points).max()?.to_be_bytes());
    maxp.extend(drawn.iter().map(|drawn| drawn.contours).max()?.to_be_bytes());
    maxp.extend([0, 0, 0, 0, 0, 2]);
    maxp.resize(32, 0);

    let mut os2 = noto.table(b"OS/2")?.to_vec();
    // What it is for: letters, symbols and emojis, on any PC and in any document.
    put(&mut os2, 8, &[0, 0])?;
    put(&mut os2, 42, &[1, 0x0200_0000, 0x0800_0000, 0].map(u32::to_be_bytes).concat())?;
    let ends = [codes.keys().next()?, codes.keys().next_back()?];
    put(&mut os2, 64, &ends.map(|code| (*code).min(0xFFFF) as u16).map(u16::to_be_bytes).concat())?;
    put(&mut os2, 68, &LINE.map(i16::to_be_bytes).concat())?;
    put(&mut os2, 74, &TALLEST.map(u16::to_be_bytes).concat())?;
    put(&mut os2, 78, &[0, 0, 0, 1, 0, 0, 0, 0])?;
    Some(vec![
        (*b"glyf", shapes),
        (*b"loca", places),
        (*b"hmtx", metrics),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"maxp", maxp),
        (*b"OS/2", os2),
    ])
}

/// Which scripts it is made for, as Windows asks a font.
fn meta() -> Vec<u8> {
    let (made_for, has) = ("Zsye, Zsym", "Latn, Zsye, Zsym");
    let mut table = [1u32, 0, 0, 2].map(u32::to_be_bytes).concat();
    let first = 16 + 2 * 12;
    for (tag, from, text) in [(b"dlng", first, made_for), (b"slng", first + made_for.len(), has)] {
        table.extend(tag);
        table.extend((from as u32).to_be_bytes());
        table.extend((text.len() as u32).to_be_bytes());
    }
    table.extend(made_for.bytes().chain(has.bytes()));
    table
}

/// No names for the glyphs.
fn post() -> Vec<u8> {
    let mut table = vec![0, 3, 0, 0];
    table.resize(32, 0);
    table
}

/// A name out of a font, in English.
fn named(font: &Font<'_>, wanted: u16) -> Option<String> {
    let table = font.table(b"name")?;
    let (count, texts) = (sfnt::u16_at(table, 2)?, usize::from(sfnt::u16_at(table, 4)?));
    (0..usize::from(count)).find_map(|nth| {
        let part = |field: usize| sfnt::u16_at(table, 6 + nth * 12 + field * 2);
        if (part(0)?, part(3)?) != (3, wanted) {
            return None;
        }
        let from = texts + usize::from(part(5)?);
        let units = table.get(from..from + usize::from(part(4)?))?.chunks_exact(2);
        let units: Vec<u16> = units.map(|two| u16::from_be_bytes([two[0], two[1]])).collect();
        String::from_utf16(&units).ok()
    })
}

fn names(noto: &Font<'_>, letters: &Font<'_>) -> Vec<u8> {
    let of = |font, name| named(font, name).unwrap_or_default();
    // Who made it and under what terms stays with it, as its licence asks.
    let texts = [
        (0, format!("{} {}", of(noto, 0), of(letters, 0))),
        (1, FAMILY.to_string()),
        (2, "Regular".to_string()),
        (3, MARK.to_string()),
        (4, FAMILY.to_string()),
        (5, format!("Version 2.000;{MARK}")),
        (6, FAMILY.replace(' ', "")),
        (7, of(noto, 7)),
        (10, "Noto Color Emoji 3D by Google, made on this PC by Mako. Not Microsoft's font.".to_string()),
        (13, of(noto, 13)),
        (14, of(noto, 14)),
    ];
    let texts: Vec<(u16, Vec<u8>)> = texts
        .into_iter()
        .filter(|(_, text)| !text.trim().is_empty())
        .map(|(name, text)| (name, text.encode_utf16().flat_map(u16::to_be_bytes).collect()))
        .collect();
    let mut table = Vec::new();
    for number in [0, texts.len() as u16, 6 + texts.len() as u16 * 12] {
        table.extend(number.to_be_bytes());
    }
    let mut from = 0u16;
    for (name, text) in &texts {
        for number in [3, 1, 0x409, *name, text.len() as u16, from] {
            table.extend(number.to_be_bytes());
        }
        from += text.len() as u16;
    }
    table.extend(texts.into_iter().flat_map(|(_, text)| text));
    table
}

#[cfg(test)]
mod tests;
