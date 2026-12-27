//! Lines whose letters join, stack or run from right to left (Arabic, Hebrew, Hindi, Thai…), set by
//! Windows: which way each part runs, the drawing of each letter beside its neighbours, and where
//! the caret goes. What is of the interface's own font is left to it.

use std::ops::Range;

use mako_ui::script;
use shell_ports::{FallbackGlyph, SetGlyph, SetLetters, SetRun};
use windows::Win32::Foundation::E_OUTOFMEMORY;
use windows::Win32::Globalization::{
    GOFFSET, SCRIPT_ANALYSIS, SCRIPT_CONTROL, SCRIPT_ITEM, SCRIPT_LOGATTR, SCRIPT_STATE, SCRIPT_VISATTR, ScriptBreak, ScriptItemize,
    ScriptLayout, ScriptPlace, ScriptShape,
};
use windows::Win32::Graphics::Gdi::ABC;
use windows::core::PCWSTR;

use super::{ASKED_AT, SETS, SystemGlyphs};

/// The longest line set, in units of UTF-16: Windows counts its drawings in 16 bits.
const LONGEST: usize = 20_000;
/// `SCRIPT_STATE`'s level: odd where the letters run from the right.
const LEVEL: u16 = 0x1F;
/// `SCRIPT_LOGATTR`'s mark of where the caret may be.
const CARET_STOPS: u8 = 1 << 2;

/// How many pixels of the drawings are kept.
const FINE_PIXELS_MAX: usize = 4 << 20;
/// How wide a piece of a picture is put together at a time.
const PIECE: usize = 256;

/// How many times larger than they are seen the letters are drawn, to be brought down: as small as
/// they are, Windows would bend them to the pixels, until two of them look the same (ב and כ).
fn finer(px: f32) -> i32 {
    match px {
        ..=48.0 => 4,
        ..=100.0 => 2,
        _ => 1,
    }
}

/// A part of a line that runs one way and is of one writing, in units of UTF-16.
struct Part {
    units: Range<usize>,
    way: SCRIPT_ANALYSIS,
    /// For the interface's own font.
    own: bool,
}

impl Part {
    fn level(&self) -> u8 {
        (self.way.s._bitfield & LEVEL) as u8
    }
}

/// `line` parted by the rules every program shares (Unicode's bidirectional algorithm).
fn parted(units: &[u16], is_set: &[bool], from_right: bool) -> Option<Vec<Part>> {
    let state = SCRIPT_STATE { _bitfield: u16::from(from_right) };
    let control = SCRIPT_CONTROL::default();
    let mut items = vec![SCRIPT_ITEM::default(); 32];
    let mut count = 0i32;
    loop {
        // It writes one more than it is told there is room for.
        let room = items.len() - 1;
        // SAFETY: The room is there, with one item more; the rest is only read.
        match unsafe { ScriptItemize(units, Some(&control), Some(&state), &mut items[..room], &mut count) } {
            Ok(()) => break,
            Err(error) if error.code() == E_OUTOFMEMORY && room < LONGEST => items.resize(items.len() * 4, SCRIPT_ITEM::default()),
            Err(_) => return None,
        }
    }
    let mut parts: Vec<Part> = Vec::with_capacity(count as usize);
    for n in 0..count as usize {
        let units = items[n].iCharPos as usize..items[n + 1].iCharPos as usize;
        let way = items[n].a;
        let own = way.s._bitfield & 1 == 0 && !is_set[units.clone()].contains(&true);
        match parts.last_mut() {
            Some(last) if last.own && own && last.way.s._bitfield & LEVEL == way.s._bitfield & LEVEL => last.units.end = units.end,
            _ => parts.push(Part { units, way, own }),
        }
    }
    Some(parts)
}

impl SystemGlyphs {
    pub(super) fn line(&self, line: &str, bold: bool, px: f32) -> Option<Vec<SetRun>> {
        let fine = finer(px);
        let px = ((px * fine as f32).round() as i32).max(1);
        let (mut units, mut letter_of, mut is_set) = (Vec::new(), Vec::new(), Vec::new());
        for (n, ch) in line.chars().enumerate() {
            // Nothing is what takes the place of a mark that is not obeyed.
            let ch = if script::turns(ch) { '\u{200B}' } else { ch };
            for unit in ch.encode_utf16(&mut [0; 2]) {
                units.push(*unit);
                letter_of.push(n);
                is_set.push(script::is_set(ch));
            }
        }
        if units.is_empty() || units.len() > LONGEST {
            return None;
        }
        let parts = parted(&units, &is_set, script::reads_from_right(line))?;
        let levels: Vec<u8> = parts.iter().map(Part::level).collect();
        let mut order = vec![0i32; parts.len()];
        // SAFETY: As many levels as places.
        unsafe { ScriptLayout(parts.len() as i32, levels.as_ptr(), Some(order.as_mut_ptr()), None) }.ok()?;
        let mut runs = Vec::with_capacity(parts.len());
        for part in order.iter().filter_map(|&n| parts.get(n as usize)) {
            let letters = letter_of[part.units.start]..letter_of[part.units.end - 1] + 1;
            if part.own {
                runs.push(SetRun { letters, drawn: None });
                continue;
            }
            let written = is_set[part.units.clone()].contains(&true);
            match self.drawn(&units[part.units.clone()], &letter_of[part.units.clone()], part.way, (bold, px), written) {
                Some(mut drawn) => {
                    let seen = 1.0 / fine as f32;
                    drawn.width *= seen;
                    drawn.glyphs.iter_mut().for_each(|glyph| (glyph.x, glyph.y) = (glyph.x * seen, glyph.y * seen));
                    drawn.spans.iter_mut().for_each(|span| *span = (span.0 * seen, span.1 * seen));
                    runs.push(SetRun { letters, drawn: Some(drawn) });
                }
                // Signs those fonts do not have, among letters that run from the right.
                None if part.level() % 2 == 1 => runs.extend(letters.rev().map(|n| SetRun { letters: n..n + 1, drawn: None })),
                None => runs.push(SetRun { letters, drawn: None }),
            }
        }
        Some(runs)
    }

    /// The letters `units` with the first font that has them all. With none, those of the first
    /// that has some, if they are `written` in what it takes Windows to set.
    fn drawn(&self, units: &[u16], letter_of: &[usize], way: SCRIPT_ANALYSIS, (bold, px): (bool, i32), written: bool) -> Option<SetLetters> {
        let mut some = None;
        for face in SETS {
            if !self.select(face, bold, px) {
                continue;
            }
            let Some((letters, whole)) = self.drawn_with(face, units, letter_of, way, (bold, px)) else {
                continue;
            };
            if whole {
                return Some(letters);
            }
            some = some.or(Some(letters));
        }
        some.filter(|_| written)
    }

    /// The letters `units` with the font that is selected, which is `face`, and whether it has
    /// them all.
    fn drawn_with(&self, face: usize, units: &[u16], letter_of: &[usize], mut way: SCRIPT_ANALYSIS, (bold, px): (bool, i32)) -> Option<(SetLetters, bool)> {
        let mut caches = self.caches.borrow_mut();
        let cache = caches.entry((face, bold, px)).or_insert(std::ptr::null_mut());
        let text = PCWSTR(units.as_ptr());
        let length = units.len() as i32;
        let mut clusters = vec![0u16; units.len()];
        let (mut room, mut count) = (units.len() * 3 / 2 + 16, 0i32);
        let (mut glyphs, mut looks) = (Vec::new(), Vec::new());
        loop {
            glyphs.resize(room, 0u16);
            looks.resize(room, SCRIPT_VISATTR::default());
            // SAFETY: There is the room it is told of, and the text has `length` units.
            let shaped = unsafe {
                ScriptShape(self.dc, cache, text, length, room as i32, &mut way, glyphs.as_mut_ptr(), clusters.as_mut_ptr(), looks.as_mut_ptr(), &mut count)
            };
            match shaped {
                Ok(()) => break,
                Err(error) if error.code() == E_OUTOFMEMORY && room < LONGEST * 3 => room *= 2,
                // Of a writing this font does not have.
                Err(_) => return None,
            }
        }
        let count = count as usize;
        glyphs.truncate(count);
        let (mut advances, mut moved, mut whole) = (vec![0i32; count], vec![GOFFSET::default(); count], ABC::default());
        let mut stops = vec![SCRIPT_LOGATTR::default(); units.len()];
        // SAFETY: A place for each of the drawings there are, and for each unit of the text.
        unsafe {
            ScriptPlace(self.dc, cache, glyphs.as_ptr(), count as i32, looks.as_ptr(), &mut way, advances.as_mut_ptr(), Some(moved.as_mut_ptr()), &mut whole).ok()?;
            ScriptBreak(text, length, &way, stops.as_mut_ptr()).ok()?;
        }
        // Where each drawing begins, from the left, and the last one ends.
        let mut begins = Vec::with_capacity(count + 1);
        let mut x = 0;
        for advance in &advances {
            begins.push(x);
            x += advance;
        }
        begins.push(x);
        let from_right = way.s._bitfield & 1 == 1;
        let has_all = !glyphs.contains(&0);
        let glyphs = glyphs.iter().zip(&moved).zip(&begins).map(|((&glyph, moved), &begins)| SetGlyph {
            id: (face as u32) << 16 | u32::from(glyph),
            x: (begins + moved.du) as f32,
            y: moved.dv as f32,
        });
        let glyphs = glyphs.collect();
        let is_stop = |n: usize| stops[n]._bitfield & CARET_STOPS != 0;
        let spans = spans(&clusters, &begins, letter_of, from_right, is_stop);
        Some((SetLetters { glyphs, width: x as f32, spans }, has_all))
    }

    /// `glyphs`, which are of one run, in one picture.
    pub(super) fn together(&self, glyphs: &[SetGlyph], bold: bool, px: f32) -> Option<FallbackGlyph> {
        let fine = finer(px);
        let large = ((px * fine as f32).round() as i32).max(1);
        let mut kept = self.fine.borrow_mut();
        if kept.values().flatten().map(|drawing| drawing.coverage.len()).sum::<usize>() > FINE_PIXELS_MAX {
            kept.clear();
        }
        // Where each goes, in the larger pixels, from the left and from the line down.
        let mut placed = Vec::with_capacity(glyphs.len());
        for glyph in glyphs {
            let drawing = kept.entry((glyph.id, bold, large)).or_insert_with(|| {
                self.select((glyph.id >> 16) as usize, bold, large).then(|| self.drawing(glyph.id & 0xFFFF)).flatten()
            });
            if let Some(drawing) = drawing.as_ref().filter(|drawing| !drawing.coverage.is_empty()) {
                let x = (glyph.x * fine as f32).round() as i32 + drawing.left;
                let y = -(glyph.y * fine as f32).round() as i32 - drawing.bottom - drawing.height as i32;
                placed.push(((glyph.id, bold, large), x, y));
            }
        }
        let placed: Vec<_> = placed.iter().filter_map(|(key, x, y)| Some((kept.get(key)?.as_ref()?, *x, *y))).collect();
        let left = placed.iter().map(|p| p.1).min()?.div_euclid(fine);
        let top = placed.iter().map(|p| p.2).min()?.div_euclid(fine);
        let right = placed.iter().map(|p| p.1 + p.0.width as i32).max()?.div_euclid(fine) + 1;
        let bottom = placed.iter().map(|p| p.2 + p.0.height as i32).max()?.div_euclid(fine) + 1;
        let (width, height, times) = ((right - left) as usize, (bottom - top) as usize, fine as usize);
        let mut coverage = vec![0u8; width * height];
        let mut piece = Vec::new();
        for from in (0..width).step_by(PIECE) {
            let wide = PIECE.min(width - from);
            piece.clear();
            piece.resize(wide * times * height * times, 0u8);
            let (x0, y0) = ((left + from as i32) * fine, top * fine);
            let x1 = x0 + (wide * times) as i32;
            for (drawing, x, y) in &placed {
                let (first, last) = ((*x).max(x0), (*x + drawing.width as i32).min(x1));
                if first >= last {
                    continue;
                }
                for (row, parts) in drawing.coverage.chunks_exact(drawing.width).enumerate() {
                    let into = ((*y - y0) as usize + row) * wide * times;
                    let into = into + (first - x0) as usize..into + (last - x0) as usize;
                    // Where two lie over each other there is no more ink than that of one.
                    for (part, more) in piece[into].iter_mut().zip(&parts[(first - x) as usize..(last - x) as usize]) {
                        *part = (*part).max(*more);
                    }
                }
            }
            for row in 0..height {
                for column in 0..wide {
                    let inside = (0..times).flat_map(|y| {
                        let at = (row * times + y) * wide * times + column * times;
                        &piece[at..at + times]
                    });
                    coverage[row * width + from + column] = (inside.map(|part| u32::from(*part)).sum::<u32>() / (times * times) as u32) as u8;
                }
            }
        }
        Some(FallbackGlyph { left, bottom: -bottom, width, height, advance: 0.0, coverage })
    }

    /// Whether a font for lines has `ch`.
    pub(super) fn has_for_lines(&self, ch: char) -> bool {
        if let Some(has) = self.for_lines.borrow().get(&ch) {
            return *has;
        }
        let has = SETS.into_iter().any(|face| self.select(face, false, ASKED_AT) && self.index(ch, face, false).is_some());
        self.for_lines.borrow_mut().insert(ch, has);
        has
    }
}

/// From where each letter begins to where it ends. Letters drawn as one (a cluster) share its room
/// between those the caret may stop at; the marks over and under a letter are at its end.
fn spans(clusters: &[u16], begins: &[i32], letter_of: &[usize], from_right: bool, is_stop: impl Fn(usize) -> bool) -> Vec<(f32, f32)> {
    let mut spans = Vec::new();
    let mut from = 0;
    while from < clusters.len() {
        let same = clusters[from..].iter().take_while(|&&cluster| cluster == clusters[from]).count();
        let to = from + same;
        let (this, next) = (usize::from(clusters[from]), clusters.get(to).map(|&next| usize::from(next)));
        let at = |glyph: usize| begins[glyph.min(begins.len() - 1)] as f32;
        // From the right, the drawings are counted from the left all the same.
        let (start, end) = if from_right { (at(this + 1), next.map_or(0.0, |next| at(next + 1))) } else { (at(this), at(next.unwrap_or(begins.len() - 1))) };
        let mut letters: Vec<bool> = Vec::new();
        for n in from..to {
            if n == 0 || letter_of[n] != letter_of[n - 1] {
                letters.push(letters.is_empty() || is_stop(n));
            }
        }
        let parts = letters.iter().filter(|stop| **stop).count().max(1) as f32;
        let mut part = 0.0;
        for stop in letters {
            let begin = start + (end - start) * part / parts;
            if stop {
                part += 1.0;
            }
            let ends = start + (end - start) * part / parts;
            spans.push(if stop { (begin, ends) } else { (ends, ends) });
        }
        from = to;
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::super::FACES;
    use super::*;
    use crate::finder_fonts::Win32FontSource;
    use mako_ui::canvas::Canvas;
    use mako_ui::geom::RectF;
    use mako_ui::text::{FontFace, TextEngine};
    use mako_ui::widgets::state::{Key, Modifiers};
    use mako_ui::widgets::text_field::{Clipboard, FieldStyle, TextField};
    use shell_ports::{FontSourcePort, GlyphFallback};
    use windows::Win32::Foundation::{COLORREF, SIZE};
    use windows::Win32::Graphics::Gdi::{
        BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, ETO_OPTIONS, ExtTextOutW, GdiFlush,
        GetTextExtentPoint32W, SelectObject, SetBkMode, SetTextAlign, SetTextColor, TA_BASELINE, TRANSPARENT,
    };

    fn set(line: &str) -> Vec<SetRun> {
        SystemGlyphs::new().expect("a device context").line(line, false, 20.0).expect("a line")
    }

    #[test]
    fn arabic_is_set_from_the_right_with_its_letters_joined() {
        let glyphs = SystemGlyphs::new().expect("a device context");
        let runs = glyphs.line("مرحبا", false, 20.0).expect("a line");
        assert_eq!(runs.len(), 1);
        let drawn = runs[0].drawn.as_ref().expect("Windows' to draw");
        assert_eq!(drawn.spans.len(), 5);
        assert_eq!(drawn.spans[0].0, drawn.width, "the first letter begins at the right");
        assert_eq!(drawn.spans[4].1, 0.0, "and the last one ends at the left");
        assert!(drawn.spans.windows(2).all(|two| two[0].1 == two[1].0 && two[0].0 > two[0].1), "{:?}", drawn.spans);
        // Alone, each has another drawing than beside the others.
        let alone: Vec<u32> = "مرحبا".chars().map(|ch| glyphs.line(&ch.to_string(), false, 20.0).unwrap()[0].drawn.as_ref().unwrap().glyphs[0].id).collect();
        assert!(drawn.glyphs.iter().filter(|glyph| !alone.contains(&glyph.id)).count() >= 2, "joined");
        let picture = glyphs.picture(&drawn.glyphs, false, 20.0).expect("a picture");
        assert_eq!(picture.coverage.len(), picture.width * picture.height);
        assert!((picture.width as f32 - drawn.width).abs() < 5.0 && picture.bottom < 0, "it goes under the line");
    }

    #[test]
    fn each_part_of_a_line_goes_its_own_way() {
        let order = |line: &str| set(line).iter().map(|run| (run.letters.clone(), run.drawn.is_some())).collect::<Vec<_>>();
        // From the left: the name, and the Arabic after it.
        assert_eq!(order("Sonari مرحبا"), [(0..7, false), (7..12, true)]);
        // From the right: the name is at the left, in the interface's own font.
        let runs = order("مرحبا Sonari");
        assert_eq!(runs.first(), Some(&(6..12, false)));
        assert!(runs[1..].iter().all(|run| run.1));
        // A number among it is read from the left.
        assert!(order("عام 2026 هنا").contains(&(4..8, false)));
    }

    #[test]
    fn a_name_cannot_pass_for_another() {
        // The mark would have the end read backwards, as if it were a picture.
        let runs = set("م photo\u{202E}gpj.exe");
        let end = runs.iter().find(|run| run.letters.contains(&12)).expect("its end");
        assert!(end.drawn.is_none() && end.letters.contains(&14), "still from the left: {runs:?}");
    }

    #[test]
    fn marks_and_joined_letters_leave_the_caret_a_place() {
        // A vowel is over its letter: the caret does not stop between them.
        let drawn = set("مَر")[0].drawn.clone().expect("Windows' to draw");
        assert_eq!(drawn.spans[1].0, drawn.spans[1].1);
        assert!(drawn.spans[0].0 > drawn.spans[0].1 && drawn.spans[2].0 > drawn.spans[2].1);
        // Lam and alef are one drawing, of two letters.
        let drawn = set("لا")[0].drawn.clone().expect("Windows' to draw");
        assert!(drawn.spans.iter().all(|span| span.0 > span.1), "{:?}", drawn.spans);
        for line in ["नमस्ते", "สวัสดี", "שָׁלוֹם", "\u{200F}مرحبا\u{200F}", "م 👋 ر", "می\u{200C}خواهم", "٣٫٥ م"] {
            let letters: usize = set(line).iter().map(|run| run.letters.len()).sum();
            assert_eq!(letters, line.chars().count(), "every letter once: {line}");
        }
    }

    /// The same line as Windows itself writes it, in the same font: `(width, coverage)`.
    fn windows_own(glyphs: &SystemGlyphs, line: &str, (wide, tall, base): (i32, i32, i32)) -> (i32, Vec<bool>) {
        assert!(glyphs.select(SETS[0], false, 120));
        let units: Vec<u16> = line.encode_utf16().collect();
        // SAFETY: A picture of its own in the context, let go of here.
        unsafe {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: wide, biHeight: -tall, biPlanes: 1, biBitCount: 32, ..Default::default() },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let picture = CreateDIBSection(Some(glyphs.dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            let before = SelectObject(glyphs.dc, picture.into());
            SetBkMode(glyphs.dc, TRANSPARENT);
            SetTextColor(glyphs.dc, COLORREF(0x00FF_FFFF));
            SetTextAlign(glyphs.dc, TA_BASELINE);
            let mut size = SIZE::default();
            let _ = GetTextExtentPoint32W(glyphs.dc, &units, &mut size);
            let _ = ExtTextOutW(glyphs.dc, 10, base, ETO_OPTIONS(0), None, PCWSTR(units.as_ptr()), units.len() as u32, None);
            let _ = GdiFlush();
            let cover = std::slice::from_raw_parts(bits.cast::<u32>(), (wide * tall) as usize).iter().map(|p| p >> 8 & 0xFF > 127).collect();
            SelectObject(glyphs.dc, before);
            let _ = DeleteObject(picture.into());
            (size.cx, cover)
        }
    }

    #[test]
    fn a_line_is_as_windows_writes_it() {
        let glyphs = SystemGlyphs::new().expect("a device context");
        // As large as this they are drawn as they are seen.
        let (wide, tall, base) = (1200i32, 270i32, 170i32);
        for line in ["مرحبا", "مَرْحَبًا بِكُم", "السلام", "שָׁלוֹם", "لا إله"] {
            let (width, theirs) = windows_own(&glyphs, line, (wide, tall, base));
            let drawn = glyphs.line(line, false, 120.0).unwrap()[0].drawn.clone().unwrap();
            assert_eq!(drawn.width, width as f32, "{line}");
            let mut ours = vec![false; (wide * tall) as usize];
            let picture = glyphs.picture(&drawn.glyphs, false, 120.0).unwrap();
            let (x, y) = (10 + picture.left, base - picture.bottom - picture.height as i32);
            for n in (0..picture.coverage.len()).filter(|&n| picture.coverage[n] > 127) {
                ours[((y + (n / picture.width) as i32) * wide + x + (n % picture.width) as i32) as usize] = true;
            }
            // The edges are smoothed another way: a point of ink is where it should with one of
            // theirs beside it, and the other way round.
            let lost = |these: &[bool], those: &[bool]| {
                let beside = |n: usize| (-1..=1).any(|y| (-1..=1).any(|x| those[(n as i32 + y * wide + x) as usize]));
                (0..these.len()).filter(|&n| these[n] && !beside(n)).count()
            };
            let (ink, apart) = (theirs.iter().filter(|p| **p).count(), lost(&ours, &theirs) + lost(&theirs, &ours));
            assert!(ink > 200 && apart == 0, "{line}: {apart} of {ink} are not where Windows has them");
        }
    }

    #[test]
    fn the_interface_draws_measures_and_cuts_it() {
        let mut text = TextEngine::from_system_fonts(&Win32FontSource.load_ui_fonts());
        let hello = "مرحبا بالعالم";
        assert!(hello.chars().all(|ch| ch == ' ' || text.can_draw(ch, FontFace::Regular)));
        assert_eq!(text.without_missing("مرحبا 👋", FontFace::Regular), "مرحبا");
        assert_eq!(text.without_missing("می\u{200C}خواهم", FontFace::Regular), "می\u{200C}خواهم");
        let wide = text.measure_width(hello, FontFace::Regular, 16.0);
        let edges = text.letter_edges(hello, FontFace::Regular, 16.0);
        assert_eq!((edges.width(), edges.caret(0), edges.caret(13)), (wide, wide, 0.0));
        let offsets = text.measure_char_offsets(hello, FontFace::Regular, 16.0);
        assert!((offsets[13] - wide).abs() < 0.1 && offsets.is_sorted());
        let cut = text.ellipsize(hello, FontFace::Regular, 16.0, wide * 0.7);
        assert!(cut.ends_with("...") && cut.chars().count() > 6, "{cut}");
        assert!(text.measure_width(&cut, FontFace::Regular, 16.0) <= wide * 0.7);
        let endless = hello.repeat(3_000);
        assert!(text.ellipsize(&endless, FontFace::Regular, 16.0, 200.0).chars().count() < 60);
        // Where letters meet they are not darker than the rest.
        let mut pixels = vec![0xFF00_0000u32; 200 * 40];
        let mut canvas = Canvas::new(&mut pixels, 200, 40);
        let room = RectF::new(4.0, 0.0, 190.0, 40.0);
        text.draw_text_in_rect(&mut canvas, hello, room, FontFace::Regular, 24.0, 0x80FF_FFFF);
        let most = pixels.iter().map(|p| p & 0xFF).max().unwrap();
        assert!((0x70..=0x82).contains(&most), "{most:x}");
    }

    #[test]
    fn small_letters_keep_their_own_shapes() {
        let glyphs = SystemGlyphs::new().expect("a device context");
        let picture = |line: &str, px: f32| {
            let drawn = glyphs.line(line, false, px).unwrap()[0].drawn.clone().unwrap();
            glyphs.picture(&drawn.glyphs, false, px).unwrap()
        };
        // The foot of the first goes on past its side: more ink at its lower right than in the other.
        let foot = |line: &str| {
            let p = picture(line, 13.0);
            let ink = |y: usize, x: usize| u32::from(p.coverage[y * p.width + x]);
            let whole: u32 = p.coverage.iter().map(|c| u32::from(*c)).sum();
            let corner: u32 = (p.height - 4..p.height).flat_map(|y| (p.width * 2 / 3..p.width).map(move |x| (y, x))).map(|(y, x)| ink(y, x)).sum();
            corner as f32 / whole as f32
        };
        assert!(foot("ב") > foot("כ") * 1.1, "{} {}", foot("ב"), foot("כ"));
        // A line longer than what is put together at a time has no seams nor holes in it.
        let long = picture(&"ـ".repeat(200), 16.0);
        assert!(long.width > PIECE * 2);
        let ink: Vec<u32> = (0..long.width).map(|x| (0..long.height).map(|y| u32::from(long.coverage[y * long.width + x])).sum()).collect();
        let middle = &ink[4..long.width - 4];
        assert!(middle.iter().max().unwrap() - middle.iter().min().unwrap() < 40, "{:?}", &middle[..20]);
    }

    struct Nowhere;

    impl Clipboard for Nowhere {
        fn text(&mut self) -> Option<String> {
            None
        }

        fn set_text(&mut self, _: &str) {}
    }

    #[test]
    fn a_field_is_written_and_chosen_from_the_right() {
        let mut text = TextEngine::from_system_fonts(&Win32FontSource.load_ui_fonts());
        let mut field = TextField::new("مرحبا بك", 0);
        let style = FieldStyle { face: FontFace::Regular, size_px: 20.0, text: 0xFFFF_FFFF, placeholder: 0, selection: 0xFF00_00FF, caret: 0xFF00_FF00 };
        let draw = |field: &TextField, text: &mut TextEngine| {
            let mut pixels = vec![0xFF00_0000u32; 300 * 40];
            field.draw(text, &mut Canvas::new(&mut pixels, 300, 40), RectF::new(0.0, 0.0, 300.0, 40.0), &style, true, "");
            pixels
        };
        let wide = text.measure_width("مرحبا بك", FontFace::Regular, 20.0);
        let caret_at = |pixels: &[u32]| pixels[20 * 300..21 * 300].iter().position(|p| *p == 0xFF00_FF00).expect("a caret") as f32;
        // Written to its end, the caret is at the left; Right goes back over it, and Home to its start.
        assert!((caret_at(&draw(&field, &mut text)) - 4.0).abs() <= 1.0);
        let press = |field: &mut TextField, key, shift| field.key(key, Modifiers { shift, ..Modifiers::default() }, &mut Nowhere);
        press(&mut field, Key::Right, false);
        assert_eq!(field.cursor(), 7);
        press(&mut field, Key::Left, false);
        assert_eq!(field.cursor(), 8);
        press(&mut field, Key::Home, false);
        assert!((caret_at(&draw(&field, &mut text)) - 4.0 - wide).abs() <= 1.0);
        // What is chosen is under the first letters, which are at the right.
        press(&mut field, Key::Left, true);
        press(&mut field, Key::Left, true);
        assert_eq!(field.selected_text(), "مر");
        let pixels = draw(&field, &mut text);
        let blue: Vec<usize> = (0..300).filter(|x| pixels[6 * 300 + x] == 0xFF00_00FF).collect();
        assert!(blue[0] as f32 > 4.0 + wide * 0.5 && (*blue.last().unwrap() as f32 - 4.0 - wide).abs() <= 4.0, "{blue:?}");
        // The pointer finds the letters where they are.
        field.press_at(&mut text, 4.0 + wide - 2.0, 2, false);
        assert_eq!(field.selected_text(), "مرحبا");
        field.press_at(&mut text, 290.0, 1, false);
        assert_eq!(field.cursor(), 0);
        field.press_at(&mut text, 4.0, 1, false);
        assert_eq!(field.cursor(), 8);
    }

    #[test]
    fn the_faces_for_lines_have_names_of_their_own() {
        assert!(SETS.into_iter().all(|face| face < FACES.len()));
    }
}
