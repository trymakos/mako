//! A font of a few glyphs in the place of Google's, and another in the place of Mako's letters.

use super::*;
use crate::outline::Point;
use crate::sfnt::{i16_at, u16_at, u32_at};

const HEART: u32 = 0x2764;

/// A yellow face with eyes, 60 of 64 pixels wide, or as much of another size.
fn face(side: usize) -> Vec<u8> {
    let unit = side as f32 / 64.0;
    let pixels: Vec<[u8; 4]> = (0..side * side)
        .map(|at| {
            let middle = side as f32 * 0.5;
            let (x, y) = ((at % side) as f32 + 0.5 - middle, (at / side) as f32 + 0.5 - middle);
            match (x.hypot(y) < 30.0 * unit, (x.abs() - 10.0 * unit).hypot(y + 6.0 * unit) < 4.0 * unit) {
                (false, _) => [0; 4],
                (true, true) => [60, 30, 0, 255],
                (true, false) => [255, 200, 40, 255],
            }
        })
        .collect();
    png::write(side, &pixels, 4)
}

fn table_of(numbers: &[u16], len: usize) -> Vec<u8> {
    let mut table = numbers.iter().copied().flat_map(u16::to_be_bytes).collect::<Vec<_>>();
    table.resize(len, 0);
    table
}

/// `glyphs` as `(character, how wide, shape)`; the first has no character.
fn font_of(glyphs: &[(u32, u16, Shape)], per_em: u16, more: Vec<(Tag, Vec<u8>)>) -> Vec<u8> {
    let codes = glyphs.iter().enumerate().skip(1).map(|(nth, (code, ..))| (*code, nth as u16));
    let characters = cmap::write(&cmap::Cmap { glyphs: codes.collect(), variations: None }).unwrap();
    let (mut all, mut places, mut metrics) = (Vec::new(), vec![0; 4], Vec::new());
    for (_, width, shape) in glyphs {
        all.extend(outline::draw(shape).unwrap().bytes);
        places.extend((all.len() as u32).to_be_bytes());
        metrics.extend([width.to_be_bytes(), [0, 0]].concat());
    }
    let (mut head, mut hhea) = (table_of(&[], 54), table_of(&[], 36));
    put(&mut head, 18, &per_em.to_be_bytes()).unwrap();
    head[51] = 1;
    put(&mut hhea, 34, &(glyphs.len() as u16).to_be_bytes()).unwrap();
    let mut tables = vec![
        (cmap::NAME, characters),
        (*b"glyf", all),
        (*b"loca", places),
        (*b"hmtx", metrics),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"maxp", table_of(&[1, 0, glyphs.len() as u16], 32)),
        (*b"OS/2", table_of(&[4], 96)),
        (*b"GSUB", vec![1, 2, 3, 4]),
    ];
    tables.extend(more);
    sfnt::join(tables).unwrap()
}

fn square(side: f32) -> Shape {
    let corners = [(0.0, 0.0), (0.0, side), (side, side), (side, 0.0)];
    vec![corners.map(|(x, y)| Point { x, y, on: true }).to_vec()]
}

fn noto() -> Vec<u8> {
    let (small, large) = (face(16), face(64));
    // Nothing, a digit with none, the face, a heart, and what asks for colours.
    let strikes = [&small, &large].map(|file| {
        let files = [None, None, Some(&file[..]), Some(&file[..]), None];
        Strike::for_test(png::size(file).unwrap().0, files.to_vec())
    });
    let place = Place { left: 0.0, top: 1862.0, side: 2383.0 };
    let table = pictures::write_bitmaps(&strikes, place, 2048.0).unwrap();
    let glyphs = [(0, 2550), (0x30, 2550), (SMILE, 2550), (HEART, 2550), (COLOURED, 0)]
        .map(|(code, width)| (code, width, Shape::new()));
    font_of(&glyphs, 2048, vec![(*b"sbix", table)])
}

/// Half as many units to an em as ours.
fn letters() -> Vec<u8> {
    let glyphs = [
        (0, 500, Shape::new()),
        (0x20, 300, Shape::new()),
        (0x30, 600, square(500.0)),
        (0x41, 700, square(600.0)),
        // It has a heart too, which stays Google's.
        (HEART, 700, square(100.0)),
        // Nobody asks an emoji font for this one.
        (0x416, 700, square(100.0)),
    ];
    font_of(&glyphs, 1024, Vec::new())
}

#[test]
fn it_answers_to_windows_name_and_can_be_told_from_windows_own() {
    let font = make(&noto(), &letters()).unwrap();
    let read = Font::parse(&font).unwrap();
    for name in [1, 4] {
        assert_eq!(named(&read, name).as_deref(), Some("Segoe UI Emoji"));
    }
    assert_eq!(named(&read, 6).as_deref(), Some("SegoeUIEmoji"));
    assert_eq!(family(&font).as_deref(), Some(FAMILY));
    assert_eq!(family(b"none"), None);
    assert!(is_ours(&font));
    assert!(!is_ours(&noto()) && !is_ours(&letters()) && !is_ours(b"none"));
}

#[test]
fn the_pictures_are_googles_byte_for_byte_in_both_places() {
    let font = make(&noto(), &letters()).unwrap();
    let read = Font::parse(&font).unwrap();
    let strikes = pictures::read(read.table(b"sbix").unwrap(), read.glyphs().unwrap()).unwrap();
    assert_eq!(strikes.iter().map(|strike| strike.side).collect::<Vec<_>>(), [16, 64]);
    for (strike, side) in strikes.iter().zip([16, 64]) {
        assert_eq!(strike.of(2), Some(&face(side)[..]));
        assert_eq!(strike.of(3), Some(&face(side)[..]));
    }
    assert_eq!(u16_at(read.table(b"SVG ").unwrap(), 10), Some(2));
    // What joins them into one, a family or a flag, is as it was.
    assert_eq!(read.table(b"GSUB"), Some(&[1, 2, 3, 4][..]));
}

#[test]
fn letters_are_written_and_no_emoji_is_a_letter() {
    let font = make(&noto(), &letters()).unwrap();
    let read = Font::parse(&font).unwrap();
    let codes = cmap::read(read.table(b"cmap").unwrap()).unwrap().glyphs;
    let strikes = pictures::read(read.table(b"sbix").unwrap(), read.glyphs().unwrap()).unwrap();
    // The digit is where the keycap looks for it, now with a shape.
    assert_eq!(codes[&0x30], 1);
    assert_eq!(outline::read(&read, 1), Some(square(1000.0)));
    assert_eq!(read.advance(1), Some(1200));
    // The letter is new, and comes after all the others.
    let letter = codes[&0x41];
    assert!(letter > 4 && strikes[1].of(letter).is_none());
    assert_eq!(outline::read(&read, letter), Some(square(1200.0)));
    assert_eq!(read.advance(codes[&0x20]), Some(SPACE));
    assert_eq!(codes[&HEART], 3);
    assert!(!codes.contains_key(&0x416));
    // Neither of the two that say how to show an emoji leaves a mark.
    assert_eq!(codes[&PLAIN], codes[&COLOURED]);
    assert_eq!(read.advance(codes[&PLAIN]), Some(0));
}

#[test]
fn a_face_takes_the_room_of_windows_own() {
    let font = make(&noto(), &letters()).unwrap();
    let read = Font::parse(&font).unwrap();
    assert_eq!(read.advance(2), Some(ADVANCE));
    let shape = outline::read(&read, 2).unwrap();
    let points = || shape.iter().flatten();
    let least = |of: fn(&Point) -> f32| points().map(of).fold(f32::MAX, f32::min);
    let most = |of: fn(&Point) -> f32| points().map(of).fold(f32::MIN, f32::max);
    let (left, right) = (least(|p| p.x), most(|p| p.x));
    let (bottom, top) = (least(|p| p.y), most(|p| p.y));
    assert!(((right - left) - FACE).abs() < 60.0, "{left} {right}");
    assert!(((left + right) / 2.0 - MIDDLE.0).abs() < 25.0);
    assert!(((bottom + top) / 2.0 - MIDDLE.1).abs() < 25.0);

    let (hhea, os2) = (read.table(b"hhea").unwrap(), read.table(b"OS/2").unwrap());
    assert_eq!([4, 6, 8].map(|at| i16_at(hhea, at).unwrap()), LINE);
    assert_eq!([68, 70, 72].map(|at| i16_at(os2, at).unwrap()), LINE);
    assert_eq!([74, 76].map(|at| u16_at(os2, at).unwrap()), TALLEST);
    let maxp = read.table(b"maxp").unwrap();
    assert_eq!(u32_at(maxp, 0), Some(0x0001_0000));
    assert!(usize::from(u16_at(maxp, 6).unwrap()) >= points().count());
}

#[test]
fn a_source_that_is_not_right_makes_no_font() {
    let (noto, letters) = (noto(), letters());
    assert_eq!(make(&noto[..200], &letters), Err(Broken("tables")));
    assert_eq!(make(&noto, b""), Err(Broken("letters")));
    // Mako's letters have no pictures, and Google's file is no place to look for letters.
    assert_eq!(make(&letters, &letters), Err(Broken("sbix")));
}

#[test]
fn the_same_sources_make_the_same_font() {
    assert_eq!(make(&noto(), &letters()), make(&noto(), &letters()));
}
