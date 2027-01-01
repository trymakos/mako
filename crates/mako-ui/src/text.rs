//! Cached TrueType grayscale text engine backed by `fontdue` with 5x7 bitmap fallback.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError, Weak};

use fontdue::{Font, FontSettings, Metrics};
use shell_ports::{FallbackGlyph, FontFaceSlot, GlyphFallback, LoadFontFace, MakesFallback, SetGlyph, SystemFonts};

use crate::bitmap_font::{
    draw_text_premul as fallback_draw_text, measure_text_width as fallback_measure,
};
use crate::canvas::{Canvas, ClipRect};
use crate::geom::RectF;
use crate::script;

/// Typography weight / family slot used across Mako UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontFace {
    Regular,
    Semibold,
    Bold,
    Italic,
    BoldItalic,
    Mono,
}

/// Optional inline decoration applied when rendering a rich-text span.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpanDecoration {
    pub underline: bool,
    pub strikethrough: bool,
    /// Optional straight-ARGB background highlight color behind the span.
    pub highlight_argb: Option<u32>,
}

/// The largest text drawn, in pixels: a clock of Sonari's as wide as its page at 200%.
const MAX_TEXT_PX: f32 = 480.0;
/// From the middle of a line down to where its letters stand, in sizes: nearly half the height of
/// one of Mako iPanema's capital letters.
const BASELINE: f32 = 0.354;
const GLYPH_CACHE_INITIAL_CAP: usize = 128;
const GLYPH_CACHE_MAX_ENTRIES: usize = 2048;
const GLYPH_CACHE_SHRINK_CAP: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FontBytesKey {
    len: usize,
    hash: u64,
    head: [u8; 8],
    tail: [u8; 8],
}

impl FontBytesKey {
    fn of(bytes: &[u8]) -> Self {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        let mut head = [0u8; 8];
        let head_n = bytes.len().min(8);
        head[..head_n].copy_from_slice(&bytes[..head_n]);
        let mut tail = [0u8; 8];
        let tail_n = bytes.len().min(8);
        tail[..tail_n].copy_from_slice(&bytes[bytes.len() - tail_n..]);
        Self {
            len: bytes.len(),
            hash,
            head,
            tail,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FontSlotKey(usize, FontFaceSlot, bool);

static BYTES_FONT_CACHE: Mutex<Vec<(FontBytesKey, Weak<Font>)>> = Mutex::new(Vec::new());
static SLOT_FONT_CACHE: Mutex<Vec<(FontSlotKey, Weak<Font>)>> = Mutex::new(Vec::new());

fn font_settings() -> FontSettings {
    FontSettings {
        collection_index: 0,
        scale: 40.0,
        // Letters are asked for one by one: what only a substitution leads to is never drawn.
        load_substitutions: false,
    }
}

/// Parses `bytes` into a process-shared [`Arc<Font>`], reusing any live parsed face with identical
/// bytes across all [`TextEngine`] instances in this process and freeing automatically once unused.
fn parse_shared_font(bytes: &[u8]) -> Option<Arc<Font>> {
    if bytes.is_empty() {
        return None;
    }
    let key = FontBytesKey::of(bytes);
    {
        let mut cache = BYTES_FONT_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        cache.retain(|(_, w)| w.strong_count() > 0);
        if let Some(existing) = cache.iter().find(|(k, _)| *k == key).and_then(|(_, w)| w.upgrade())
        {
            return Some(existing);
        }
    }
    let parsed = Arc::new(Font::from_bytes(bytes, font_settings()).ok()?);
    let mut cache = BYTES_FONT_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    cache.retain(|(_, w)| w.strong_count() > 0);
    if let Some(existing) = cache.iter().find(|(k, _)| *k == key).and_then(|(_, w)| w.upgrade()) {
        return Some(existing);
    }
    cache.push((key, Arc::downgrade(&parsed)));
    Some(parsed)
}

/// `font` with its usual letters alone, if it says which they are: `mkcm`, a table
/// `assets/ipanema/interface.py` adds, takes the place of `cmap`. Reading every letter of a font
/// takes most of the time a program needs to start, and Greek or Cyrillic may never be asked for.
fn usual_letters(font: &[u8]) -> Option<Vec<u8>> {
    let mut few = font.to_vec();
    let tables = usize::from(u16::from_be_bytes([*font.get(4)?, *font.get(5)?]));
    let (records, _) = few.get_mut(12..12 + 16 * tables)?.as_chunks_mut::<16>();
    let (mut all, mut usual) = (None, None);
    for record in records {
        match &record[..4] {
            b"cmap" => all = Some(record),
            b"mkcm" => usual = Some(record),
            _ => {}
        }
    }
    let (all, usual) = (all?, usual?);
    all[..4].copy_from_slice(b"mkcm");
    usual[..4].copy_from_slice(b"cmap");
    Some(few)
}

/// Whether `font` has a drawing of `ch`, from its list of letters (`cmap`, format 12).
fn lists(font: &[u8], ch: char) -> bool {
    fn number(font: &[u8], at: usize) -> Option<usize> {
        let bytes = font.get(at..at + 4)?;
        Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize)
    }
    let look = || {
        let tables = usize::from(u16::from_be_bytes([*font.get(4)?, *font.get(5)?]));
        let record = (0..tables).map(|i| 12 + 16 * i).find(|&at| font.get(at..at + 4) == Some(b"cmap"))?;
        let cmap = number(font, record + 8)?;
        let parts = number(font, cmap)? & 0xFFFF;
        let full = (0..parts)
            .filter_map(|i| Some(cmap + number(font, cmap + 8 + 8 * i)?))
            .find(|&at| font.get(at..at + 2) == Some(&[0, 12]))?;
        let ch = ch as usize;
        (0..number(font, full + 12)?)
            .map(|i| full + 16 + 12 * i)
            .find(|&at| number(font, at + 4).is_none_or(|last| last >= ch))
            .and_then(|at| number(font, at))
            .map(|first| first <= ch)
    };
    look().unwrap_or(false)
}

/// Resolves a lazy [`FontFaceSlot`] from the process-shared slot cache first so secondary
/// [`TextEngine`] instances (e.g. `ui_text`, popups, alerts) reuse the already-parsed [`Arc<Font>`]
/// with zero disk I/O and zero duplicate font RAM. `whole`: with the unusual letters too.
fn load_shared_slot(loader: LoadFontFace, slot: FontFaceSlot, whole: bool) -> Option<Arc<Font>> {
    let key = FontSlotKey(loader as usize, slot, whole);
    {
        let mut cache = SLOT_FONT_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        cache.retain(|(_, w)| w.strong_count() > 0);
        if let Some(existing) = cache.iter().find(|(k, _)| *k == key).and_then(|(_, w)| w.upgrade())
        {
            return Some(existing);
        }
    }
    let bytes = loader(slot);
    let usual = if whole { None } else { usual_letters(&bytes) };
    let parsed = parse_shared_font(usual.as_deref().unwrap_or(&bytes))?;
    drop(bytes);
    let mut cache = SLOT_FONT_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    cache.retain(|(_, w)| w.strong_count() > 0);
    if let Some(existing) = cache.iter().find(|(k, _)| *k == key).and_then(|(_, w)| w.upgrade()) {
        return Some(existing);
    }
    cache.push((key, Arc::downgrade(&parsed)));
    Some(parsed)
}

fn eager_cell(bytes: &[u8]) -> OnceCell<Option<Arc<Font>>> {
    let cell = OnceCell::new();
    if !bytes.is_empty() {
        let _ = cell.set(parse_shared_font(bytes));
    }
    cell
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    face: FontFace,
    ch: char,
    /// Size quantized in half-pixels (`(px * 2.0).round() as u16`).
    size_half_px: u16,
    /// How many quarters of a pixel to the right it is drawn.
    quarter: usize,
}

#[derive(Debug, Clone)]
struct CachedGlyph {
    metrics: Metrics,
    bitmap: Vec<u8>,
}

/// The pixel where a letter at `x` begins, and how many quarters of one after that.
fn quarter_of(x: f32) -> (i32, usize) {
    let quarters = (x * 4.0).round() as i32;
    (quarters.div_euclid(4), quarters.rem_euclid(4) as usize)
}

/// `ch` as `font` draws it `quarter` quarters of a pixel to the right: drawn four times as large, and
/// each pixel is the share of its sixteen that is covered.
fn drawn_between(font: &Font, ch: char, px: f32, quarter: usize) -> (Metrics, Vec<u8>) {
    let metrics = font.metrics(ch, px);
    let (large, covered) = font.rasterize(ch, px * 4.0);
    if large.width == 0 || large.height == 0 {
        return (metrics, Vec::new());
    }
    let begins = large.xmin + quarter as i32;
    let (left, right) = (begins.div_euclid(4), (begins + large.width as i32 + 3).div_euclid(4));
    let top = large.ymin + large.height as i32;
    let (bottom, above) = (large.ymin.div_euclid(4), (top + 3).div_euclid(4));
    let (width, height) = ((right - left) as usize, (above - bottom) as usize);
    let mut sums = vec![0u16; width * height];
    for (n, &share) in covered.iter().enumerate() {
        let x = (begins - left * 4) as usize + n % large.width;
        let y = (above * 4 - top) as usize + n / large.width;
        sums[y / 4 * width + x / 4] += u16::from(share);
    }
    let bitmap = sums.into_iter().map(|sum| ((sum + 8) / 16) as u8).collect();
    (Metrics { xmin: left, ymin: bottom, width, height, ..metrics }, bitmap)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct AsciiTableKey {
    face: FontFace,
    size_half_px: u16,
}

/// Whether every letter of `text` is in an `AsciiGlyphTable`. A tab is not: it has a width too.
fn has_a_table(text: &str) -> bool {
    text.bytes().all(|b| matches!(b, b' '..=b'~'))
}

fn is_bold(face: FontFace) -> bool {
    matches!(face, FontFace::Semibold | FontFace::Bold | FontFace::BoldItalic)
}

/// The largest size, in half-pixels, with its letters between the pixels: larger ones do not show it.
const BETWEEN_MOST: u16 = 80;
/// How many faces and sizes keep their ASCII letters at once.
const ASCII_TABLES_MAX: usize = 64;

/// Direct-indexed cache for printable ASCII (`0x20..=0x7E`, 95 slots) avoiding HashMap SipHash
/// lookups on 99% of characters in Finder file names, sizes, dates, and code.
struct AsciiGlyphTable {
    slots: Box<[Option<CachedGlyph>; 95]>,
    /// The same one, two and three quarters of a pixel to the right, once one is drawn there.
    between: [Option<Box<[Option<CachedGlyph>; 95]>>; 3],
}

impl AsciiGlyphTable {
    fn new() -> Self {
        Self {
            slots: Box::new(std::array::from_fn(|_| None)),
            between: [const { None }; 3],
        }
    }

    fn at(&self, slot: usize, quarter: usize) -> Option<&CachedGlyph> {
        match quarter.checked_sub(1) {
            Some(n) => self.between[n].as_ref()?[slot].as_ref(),
            None => self.slots[slot].as_ref(),
        }
    }
}

/// How much darker than its share of a pixel a letter is kept.
const LETTER_GAMMA: f32 = 0.86;
/// How much of a pixel macOS paints for what a light letter covers of it, by tenths, measured on a
/// Mac: 43% more ink than the letter has, where a dark one gets 16%, about what `gamma_lut` gives.
const LIGHT_LETTERS: [f32; 11] = [0.0, 0.35, 0.45, 0.55, 0.65, 0.76, 0.83, 0.92, 0.98, 0.99, 1.0];
/// How strong that is by how light the letters are, as measured too. What is behind them and how
/// clear they are do not count.
const COLOURS: &[(f32, f32)] =
    &[(0.32, 0.0), (0.4, 0.26), (0.6, 0.27), (0.7, 0.5), (0.8, 0.51), (0.88, 0.75), (1.0, 1.0)];
/// The same for greys. Ours stand for what a Mac writes in clear black on a light window and in
/// clear white on a dark one, which are as strong as black and white: the two sides of this.
const GREYS: &[(f32, f32)] = &[(0.52, 0.0), (0.6, 1.0)];
/// Ours are a little heavier than the Mac's letters to begin with.
const OF_THE_MACS: f32 = 0.85;
/// The curves there are between that of dark letters and that of white ones.
const CURVES: usize = 16;

/// What a cached letter's coverage becomes in the colour of `argb`; `None` when it stays as it is.
/// For who keeps letters as a mask to paint later: `TextEngine` does it by itself.
pub fn letter_curve(argb: u32) -> Option<&'static [u8; 256]> {
    static ALL: LazyLock<[[u8; 256]; CURVES]> = LazyLock::new(|| {
        std::array::from_fn(|n| {
            let part = (n + 1) as f32 / CURVES as f32 * OF_THE_MACS;
            std::array::from_fn(|kept| {
                let kept = kept as f32 / 255.0;
                let tenth = kept.powf(1.0 / LETTER_GAMMA) * 10.0;
                let at = (tenth as usize).min(9);
                let mac = LIGHT_LETTERS[at] + (LIGHT_LETTERS[at + 1] - LIGHT_LETTERS[at]) * (tenth - at as f32);
                ((kept + (mac - kept) * part) * 255.0 + 0.5) as u8
            })
        })
    });
    let part = |shift: u32| ((argb >> shift) & 0xFF) as f32 / 255.0;
    let light = part(16) * 0.2126 + part(8) * 0.7152 + part(0) * 0.0722;
    let by = |steps: &[(f32, f32)]| {
        steps.windows(2).find(|pair| light <= pair[1].0).map_or(1.0, |pair| {
            let ((from, low), (to, high)) = (pair[0], pair[1]);
            low + (high - low) * ((light - from) / (to - from)).max(0.0)
        })
    };
    let (most, least) = [part(8), part(0)]
        .iter()
        .fold((part(16), part(16)), |(most, least), v| (v.max(most), v.min(least)));
    let coloured = ((most - least - 0.08) / 0.12).clamp(0.0, 1.0);
    let strength = by(GREYS) * (1.0 - coloured) + by(COLOURS) * coloured;
    let n = (strength * CURVES as f32).round() as usize;
    n.checked_sub(1).map(|n| &ALL[n])
}

/// `letter` as `curve` has it, left in `out`.
fn through<'a>(curve: Option<&[u8; 256]>, letter: &'a [u8], out: &'a mut Vec<u8>) -> &'a [u8] {
    let Some(curve) = curve else {
        return letter;
    };
    out.clear();
    out.extend(letter.iter().map(|&covered| curve[usize::from(covered)]));
    out
}

/// Letters of a line that go together, and what draws them.
#[derive(Debug)]
struct Run {
    x: f32,
    /// Its bytes in the line.
    bytes: Range<usize>,
    /// None for letters of the interface's own font, one after another.
    glyphs: Option<Vec<SetGlyph>>,
    /// The others in a picture, once they are drawn.
    picture: OnceLock<Option<FallbackGlyph>>,
}

/// A line the system set: its runs, from the left.
#[derive(Debug)]
struct Line {
    runs: Vec<Run>,
    edges: Edges,
}

/// How many letters the lines kept set have between them, and how many pixels their pictures.
const SET_LETTERS_MAX: usize = 60_000;
const SET_PIXELS_MAX: usize = 4 << 20;
/// The most letters of a line that are set to know where it is cut: no room shows as many.
const CUT_FROM: usize = 1_500;

/// Where the letters of a line are: for its caret, for what is chosen in it and for the pointer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edges {
    /// From where each letter begins to where it ends: backwards in what runs from the right.
    spans: Vec<(f32, f32)>,
    width: f32,
    /// The line reads from right to left.
    from_right: bool,
}

impl Edges {
    /// How wide the line is.
    pub fn width(&self) -> f32 {
        self.width
    }

    /// Where the caret is before the letter `index`: by the one it was typed after, when there is
    /// one.
    pub fn caret(&self, index: usize) -> f32 {
        match index.min(self.spans.len()) {
            0 => self.spans.first().map_or(0.0, |first| first.0),
            index => self.spans[index - 1].1,
        }
    }

    /// Every place the caret may be at, and where it is. Two for the same one, where what runs
    /// from the left meets what runs from the right.
    pub fn stops(&self) -> impl Iterator<Item = (usize, f32)> {
        let empty = self.spans.is_empty().then_some((0, 0.0));
        let letters = self.spans.iter().enumerate();
        empty.into_iter().chain(letters.flat_map(|(n, span)| [(n, span.0), (n + 1, span.1)]))
    }

    /// The end of what is written that is on the side `x` is past, if it is.
    pub fn past(&self, x: f32) -> Option<usize> {
        let (left, right) = if self.from_right { (self.spans.len(), 0) } else { (0, self.spans.len()) };
        if x <= 0.0 { Some(left) } else { (x >= self.width).then_some(right) }
    }

    /// Where the caret goes for a pointer at `x`.
    pub fn nearest(&self, x: f32) -> usize {
        self.past(x).unwrap_or_else(|| {
            self.stops().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map_or(0, |stop| stop.0)
        })
    }

    /// The letter at `x`, or the last one on that side.
    pub fn letter_at(&self, x: f32) -> usize {
        let sides = |span: &(f32, f32)| (span.0.min(span.1), span.0.max(span.1));
        let at = self.spans.iter().position(|span| (sides(span).0..sides(span).1).contains(&x));
        at.unwrap_or_else(|| {
            let all = self.spans.iter().enumerate();
            let last = if x < 0.0 {
                all.min_by(|a, b| sides(a.1).0.total_cmp(&sides(b.1).0))
            } else {
                all.max_by(|a, b| sides(a.1).1.total_cmp(&sides(b.1).1))
            };
            last.map_or(0, |(n, _)| n)
        })
    }

    /// The pieces the letters from `from` to `to` take: more than one when they run both ways.
    pub fn pieces(&self, from: usize, to: usize) -> Vec<(f32, f32)> {
        let to = to.min(self.spans.len());
        let mut pieces: Vec<(f32, f32)> = Vec::new();
        for span in &self.spans[from.min(to)..to] {
            let (left, right) = (span.0.min(span.1), span.0.max(span.1));
            match pieces.last_mut() {
                Some(last) if (last.1 - left).abs() < 0.5 => last.1 = right,
                Some(last) if (last.0 - right).abs() < 0.5 => last.0 = left,
                _ => pieces.push((left, right)),
            }
        }
        pieces
    }
}

/// Whether the system has to set `text`.
fn is_set(text: &str) -> bool {
    !text.is_ascii() && text.chars().any(script::is_set)
}

/// Cached TrueType glyph rasterizer & layout helper.
pub struct TextEngine {
    regular: OnceCell<Option<Arc<Font>>>,
    semibold: OnceCell<Option<Arc<Font>>>,
    bold: OnceCell<Option<Arc<Font>>>,
    italic: OnceCell<Option<Arc<Font>>>,
    bold_italic: OnceCell<Option<Arc<Font>>>,
    mono: OnceCell<Option<Arc<Font>>>,
    load_face: Option<LoadFontFace>,
    ascii_tables: HashMap<AsciiTableKey, AsciiGlyphTable>,
    cache: HashMap<GlyphKey, CachedGlyph>,
    /// The faces with their unusual letters, by `FontFaceSlot`, once one of these is asked for.
    whole: [OnceCell<Option<Arc<Font>>>; 6],
    /// Makes the next, and what draws the characters that none of the fonts has.
    makes_fallback: Option<MakesFallback>,
    fallback: OnceCell<Option<Box<dyn GlyphFallback>>>,
    /// The lines it set, by face and size, and how many letters and pixels they have.
    lines: HashMap<(FontFace, u16), HashMap<String, Arc<Line>>>,
    set_letters: usize,
    set_pixels: usize,
    /// Whether it writes as the Mac does ([`TextEngine::like_the_macs`]).
    macs: bool,
    /// Gentle stem-darkening gamma LUT for crisp macOS-like legibility on dark & light surfaces.
    gamma_lut: [u8; 256],
    /// A light letter while it is drawn, kept for its room.
    strong: Vec<u8>,
    /// The texts cut to fit, while a test watches them.
    cut: Option<Vec<String>>,
}

impl Default for TextEngine {
    fn default() -> Self {
        Self::from_system_fonts(&SystemFonts::default())
    }
}

impl TextEngine {
    pub fn from_system_fonts(fonts: &SystemFonts) -> Self {
        let mut gamma_lut = [0u8; 256];
        for (i, slot) in gamma_lut.iter_mut().enumerate() {
            let v = i as f32 / 255.0;
            *slot = (v.powf(LETTER_GAMMA) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }

        Self {
            regular: eager_cell(&fonts.regular),
            semibold: eager_cell(&fonts.semibold),
            bold: eager_cell(&fonts.bold),
            italic: eager_cell(&fonts.italic),
            bold_italic: eager_cell(&fonts.bold_italic),
            mono: eager_cell(&fonts.mono),
            load_face: fonts.load_face,
            whole: Default::default(),
            cache: HashMap::with_capacity(GLYPH_CACHE_INITIAL_CAP),
            makes_fallback: fonts.fallback,
            fallback: OnceCell::new(),
            lines: HashMap::new(),
            set_letters: 0,
            set_pixels: 0,
            ascii_tables: HashMap::with_capacity(16),
            macs: false,
            gamma_lut,
            strong: Vec::new(),
            cut: None,
        }
    }

    /// Writes as the Mac does. Each letter goes to the quarter of a pixel it falls on, and not to the
    /// nearest whole one: they stay as far from each other as the font has them, and their stems,
    /// over two pixels, look as heavy as the Mac's. In a field, what is chosen has square corners,
    /// and the caret is as tall as that.
    #[must_use]
    pub fn like_the_macs(self) -> Self {
        Self { macs: true, ..self }
    }

    fn resolve_slot(&self, slot: FontFaceSlot) -> Option<&Arc<Font>> {
        let cell = match slot {
            FontFaceSlot::Regular => &self.regular,
            FontFaceSlot::Semibold => &self.semibold,
            FontFaceSlot::Bold => &self.bold,
            FontFaceSlot::Italic => &self.italic,
            FontFaceSlot::BoldItalic => &self.bold_italic,
            FontFaceSlot::Mono => &self.mono,
        };
        cell.get_or_init(|| self.load_face.and_then(|loader| load_shared_slot(loader, slot, false)))
            .as_ref()
    }

    pub fn has_truetype(&self) -> bool {
        self.resolve_slot(FontFaceSlot::Regular).is_some()
    }

    pub fn has_mono(&self) -> bool {
        self.resolve_slot(FontFaceSlot::Mono).is_some()
    }

    /// Installs the monospace TrueType face lazily on first monospace text preview.
    pub fn set_mono_font(&mut self, bytes: &[u8]) {
        Self::install_optional_font(&mut self.mono, bytes);
    }

    /// Installs the bold TrueType face lazily when first requested by a rich-text view.
    pub fn set_bold_font(&mut self, bytes: &[u8]) {
        Self::install_optional_font(&mut self.bold, bytes);
    }

    /// Installs the italic TrueType face lazily when first requested by a rich-text view.
    pub fn set_italic_font(&mut self, bytes: &[u8]) {
        Self::install_optional_font(&mut self.italic, bytes);
    }

    /// Installs the bold-italic TrueType face lazily when first requested by a rich-text view.
    pub fn set_bold_italic_font(&mut self, bytes: &[u8]) {
        Self::install_optional_font(&mut self.bold_italic, bytes);
    }

    fn install_optional_font(slot: &mut OnceCell<Option<Arc<Font>>>, bytes: &[u8]) {
        if bytes.is_empty() || slot.get().and_then(Option::as_ref).is_some() {
            return;
        }
        if let Some(font) = parse_shared_font(bytes) {
            *slot = OnceCell::from(Some(font));
        }
    }

    fn font_for(&self, face: FontFace) -> Option<&Font> {
        self.slot_for(face).and_then(|slot| self.resolve_slot(slot)).map(Arc::as_ref)
    }

    /// The first of the faces that may stand for `face` that there is.
    fn slot_for(&self, face: FontFace) -> Option<FontFaceSlot> {
        use FontFaceSlot as Slot;
        let slots: &[Slot] = match face {
            FontFace::Regular => &[Slot::Regular],
            FontFace::Semibold => &[Slot::Semibold, Slot::Regular],
            FontFace::Bold => &[Slot::Bold, Slot::Semibold, Slot::Regular],
            FontFace::Italic => &[Slot::Italic, Slot::Regular],
            FontFace::BoldItalic => {
                &[Slot::BoldItalic, Slot::Bold, Slot::Semibold, Slot::Italic, Slot::Regular]
            }
            FontFace::Mono => &[Slot::Mono, Slot::Regular],
        };
        slots.iter().copied().find(|&slot| self.resolve_slot(slot).is_some())
    }

    /// The font that draws `ch` in `face`: with an unusual letter, the one that has them all.
    fn font_with(&self, face: FontFace, ch: char) -> Option<&Font> {
        let slot = self.slot_for(face)?;
        let usual = self.resolve_slot(slot)?;
        if usual.lookup_glyph_index(ch) != 0 {
            return Some(usual);
        }
        let whole = self.load_face.filter(|loader| lists(&loader(slot), ch)).and_then(|loader| {
            self.whole[slot as usize].get_or_init(|| load_shared_slot(loader, slot, true)).as_deref()
        });
        Some(whole.unwrap_or(usual))
    }

    /// Whether there is a drawing of `ch`.
    pub fn can_draw(&self, ch: char, face: FontFace) -> bool {
        self.font_with(face, ch).is_none_or(|font| font.lookup_glyph_index(ch) != 0)
            || self.fallback().is_some_and(|fallback| fallback.has(ch) || script::is_set(ch) && fallback.sets(ch))
    }

    fn fallback(&self) -> Option<&dyn GlyphFallback> {
        self.fallback.get_or_init(|| self.makes_fallback.and_then(|make| make())).as_deref()
    }

    /// `text` without what its font has no drawing of (emoji, mostly), which would come out as
    /// empty boxes. All of it when there would be nothing left.
    pub fn without_missing(&self, text: &str, face: FontFace) -> String {
        // What keeps two letters of Persian apart, or joins two of Hindi, stays with them.
        let mut set = false;
        let stays = |ch: &char| {
            if script::is_hidden(*ch) {
                return set;
            }
            set = script::is_set(*ch);
            ch.is_whitespace() || self.can_draw(*ch, face)
        };
        let there: String = text.chars().filter(stays).collect();
        let there = there.split_whitespace().collect::<Vec<_>>().join(" ");
        if there.is_empty() { text.to_string() } else { there }
    }

    /// Draws `ch`, with the fallback's drawing when the face has none.
    fn rasterize(&self, face: FontFace, ch: char, size_half_px: u16) -> Option<CachedGlyph> {
        if script::is_hidden(ch) {
            return Some(CachedGlyph { metrics: Metrics::default(), bitmap: Vec::new() });
        }
        let font = self.font_with(face, ch)?;
        let actual_px = (size_half_px as f32) * 0.5;
        let drawn = (font.lookup_glyph_index(ch) == 0 && !ch.is_whitespace())
            .then(|| {
                self.fallback()?.glyph(ch, is_bold(face), actual_px)
            })
            .flatten();
        let (metrics, mut bitmap) = match drawn {
            Some(glyph) => {
                let metrics = Metrics {
                    xmin: glyph.left,
                    ymin: glyph.bottom,
                    width: glyph.width,
                    height: glyph.height,
                    advance_width: glyph.advance,
                    ..Metrics::default()
                };
                (metrics, glyph.coverage)
            }
            None => font.rasterize(ch, actual_px),
        };
        for cov in &mut bitmap {
            *cov = self.gamma_lut[*cov as usize];
        }
        Some(CachedGlyph { metrics, bitmap })
    }

    /// The table of `(face, size_half_px)`, which is there once a letter of it has been drawn.
    fn ascii_table(&mut self, face: FontFace, size_half_px: u16) -> &mut AsciiGlyphTable {
        let key = AsciiTableKey { face, size_half_px };
        if self.ascii_tables.len() >= ASCII_TABLES_MAX && !self.ascii_tables.contains_key(&key) {
            self.ascii_tables.clear();
        }
        self.ascii_tables.entry(key).or_insert_with(AsciiGlyphTable::new)
    }

    #[inline]
    fn get_or_rasterize(&mut self, face: FontFace, ch: char, size_px: f32) -> Option<&CachedGlyph> {
        let size_half_px = (size_px.clamp(8.0, MAX_TEXT_PX) * 2.0).round() as u16;
        if matches!(ch, ' '..='~') {
            let slot = ch as usize - 0x20;
            if self.ascii_table(face, size_half_px).slots[slot].is_none() {
                let drawn = self.rasterize(face, ch, size_half_px)?;
                self.ascii_table(face, size_half_px).slots[slot] = Some(drawn);
            }
            return self.ascii_table(face, size_half_px).slots[slot].as_ref();
        }
        let key = GlyphKey { face, ch, size_half_px, quarter: 0 };
        if !self.cache.contains_key(&key) {
            self.make_room();
            let drawn = self.rasterize(face, ch, size_half_px)?;
            self.cache.insert(key, drawn);
        }
        self.cache.get(&key)
    }

    fn make_room(&mut self) {
        if self.cache.len() >= GLYPH_CACHE_MAX_ENTRIES {
            self.cache.clear();
            self.cache.shrink_to(GLYPH_CACHE_SHRINK_CAP);
        }
    }

    /// Draws `ch` that many quarters of a pixel to the right, once. Not what the fallback draws: it
    /// stays on the whole ones.
    fn warm_between(&mut self, face: FontFace, ch: char, size_half_px: u16, quarter: usize) {
        let Some(n) = quarter.checked_sub(1) else {
            return;
        };
        let slot = matches!(ch, ' '..='~').then(|| ch as usize - 0x20);
        let key = GlyphKey { face, ch, size_half_px, quarter };
        let there = match slot {
            Some(slot) => self.ascii_table(face, size_half_px).at(slot, quarter).is_some(),
            None => self.cache.contains_key(&key),
        };
        if there || script::is_hidden(ch) {
            return;
        }
        let Some(font) = self.font_with(face, ch).filter(|font| font.lookup_glyph_index(ch) != 0) else {
            return;
        };
        let (metrics, mut bitmap) = drawn_between(font, ch, f32::from(size_half_px) * 0.5, quarter);
        for covered in &mut bitmap {
            *covered = self.gamma_lut[usize::from(*covered)];
        }
        let drawn = CachedGlyph { metrics, bitmap };
        if let Some(slot) = slot {
            let letters = &mut self.ascii_table(face, size_half_px).between[n];
            letters.get_or_insert_with(|| Box::new(std::array::from_fn(|_| None)))[slot] = Some(drawn);
        } else {
            self.make_room();
            self.cache.insert(key, drawn);
        }
    }

    /// Draws the ASCII letters of `text` that its table lacks, so that a loop over `text` can read
    /// them all from there.
    fn warm_ascii_table(&mut self, face: FontFace, size_half_px: u16, text: &str) {
        for ch in text.chars().filter(|ch| matches!(ch, ' '..='~')) {
            let slot = ch as usize - 0x20;
            if self.ascii_table(face, size_half_px).slots[slot].is_none() {
                let drawn = self.rasterize(face, ch, size_half_px);
                self.ascii_table(face, size_half_px).slots[slot] = drawn;
            }
        }
    }

    /// `text` as the system sets it, when that is what it takes: its letters join, stack or run
    /// from right to left.
    fn line(&mut self, text: &str, face: FontFace, size_px: f32) -> Option<Arc<Line>> {
        if !is_set(text) || !self.has_truetype() {
            return None;
        }
        let size_half_px = (size_px.clamp(8.0, MAX_TEXT_PX) * 2.0).round() as u16;
        let kept = self.lines.get(&(face, size_half_px)).and_then(|lines| lines.get(text));
        if let Some(line) = kept {
            return Some(line.clone());
        }
        let runs = self.fallback()?.set(text, is_bold(face), f32::from(size_half_px) * 0.5)?;
        let mut starts: Vec<usize> = text.char_indices().map(|(byte, _)| byte).collect();
        starts.push(text.len());
        let letters = starts.len() - 1;
        let mut edges = Edges { spans: vec![(0.0, 0.0); letters], width: 0.0, from_right: script::reads_from_right(text) };
        let mut placed = Vec::with_capacity(runs.len());
        let mut x = 0.0_f32;
        for run in runs {
            let bytes = *starts.get(run.letters.start)?..*starts.get(run.letters.end)?;
            let (glyphs, width) = match run.drawn {
                Some(drawn) => {
                    for (span, (begins, ends)) in edges.spans[run.letters].iter_mut().zip(drawn.spans) {
                        *span = (x + begins, x + ends);
                    }
                    (Some(drawn.glyphs), drawn.width)
                }
                None => {
                    let mut width = 0.0_f32;
                    for (n, ch) in run.letters.zip(text[bytes.clone()].chars()) {
                        let wide = self.get_or_rasterize(face, ch, size_px).map_or(0.0, |g| g.metrics.advance_width);
                        edges.spans[n] = (x + width, x + width + wide);
                        width += wide;
                    }
                    (None, width)
                }
            };
            placed.push(Run { x, bytes, glyphs, picture: OnceLock::new() });
            x += width;
        }
        edges.width = x;
        if self.set_letters + letters > SET_LETTERS_MAX || self.set_pixels > SET_PIXELS_MAX {
            self.lines.clear();
            (self.set_letters, self.set_pixels) = (0, 0);
        }
        self.set_letters += letters;
        let line = Arc::new(Line { runs: placed, edges });
        self.lines.entry((face, size_half_px)).or_default().insert(text.to_string(), line.clone());
        Some(line)
    }

    /// Where the letters of `text` are.
    pub fn letter_edges(&mut self, text: &str, face: FontFace, size_px: f32) -> Edges {
        if let Some(line) = self.line(text, face, size_px) {
            return line.edges.clone();
        }
        let xs = self.measure_char_offsets(text, face, size_px);
        let spans = xs.windows(2).map(|pair| (pair[0], pair[1])).collect();
        Edges { spans, width: xs[xs.len() - 1], from_right: false }
    }

    /// Measures horizontal advance width of `text` in pixels.
    pub fn measure_width(&mut self, text: &str, face: FontFace, size_px: f32) -> f32 {
        if !self.has_truetype() {
            let scale = (size_px / 9.0).round().max(1.0) as usize;
            return fallback_measure(text, scale) as f32;
        }
        let size_half_px = (size_px.clamp(8.0, MAX_TEXT_PX) * 2.0).round() as u16;
        if has_a_table(text) {
            self.warm_ascii_table(face, size_half_px, text);
            if let Some(tbl) = self.ascii_tables.get(&AsciiTableKey { face, size_half_px }) {
                let mut width = 0.0_f32;
                for b in text.bytes() {
                    if let Some(g) = &tbl.slots[(b - 0x20) as usize]
                    {
                        width += g.metrics.advance_width;
                    }
                }
                return width;
            }
        }
        if let Some(line) = self.line(text, face, size_px) {
            return line.edges.width;
        }
        let mut width = 0.0_f32;
        for ch in text.chars() {
            if let Some(g) = self.get_or_rasterize(face, ch, size_px) {
                width += g.metrics.advance_width;
            }
        }
        width
    }

    /// Whether `text` is wider than `most` pixels, without drawing any of it: for what may never be
    /// seen. What another font has to draw (Japanese, a symbol) counts as wide as it is high.
    pub fn is_wider(&mut self, text: &str, face: FontFace, size_px: f32, most: f32) -> bool {
        if self.font_for(face).is_none() || is_set(text) {
            return self.measure_width(text, face, size_px) > most;
        }
        let px = (size_px.clamp(8.0, MAX_TEXT_PX) * 2.0).round() * 0.5;
        let mut width = 0.0_f32;
        text.chars().any(|ch| {
            let Some(font) = self.font_with(face, ch) else { return false };
            if script::is_hidden(ch) {
                return false;
            }
            let is_missing = font.lookup_glyph_index(ch) == 0 && !ch.is_whitespace();
            width += if is_missing { px } else { font.metrics(ch, px).advance_width };
            width > most
        })
    }

    /// Measures cumulative x-offsets (`0..=chars.len()`) for rich-text caret & hit-testing: how much
    /// room the letters take up to each. Where they are, when some run from right to left, is what
    /// [`Self::letter_edges`] says.
    pub fn measure_char_offsets(&mut self, text: &str, face: FontFace, size_px: f32) -> Vec<f32> {
        let mut xs = Vec::with_capacity(text.chars().count() + 1);
        let mut acc = 0.0_f32;
        xs.push(0.0);
        if let Some(line) = self.line(text, face, size_px) {
            for (begins, ends) in &line.edges.spans {
                acc += (ends - begins).abs();
                xs.push(acc);
            }
            return xs;
        }
        for ch in text.chars() {
            let adv = if self.has_truetype() {
                self.get_or_rasterize(face, ch, size_px)
                    .map_or(size_px * 0.5, |g| g.metrics.advance_width)
            } else {
                let scale = (size_px / 9.0).round().max(1.0) as usize;
                (6 * scale) as f32
            };
            acc += adv;
            xs.push(acc);
        }
        xs
    }

    /// Draws a rich-text span at `(x0, baseline_y)` with optional highlight background, underline,
    /// and strikethrough, returning its horizontal advance width in pixels.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_decorated_span(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &str,
        x0: f32,
        baseline_y: f32,
        face: FontFace,
        size_px: f32,
        text_argb: u32,
        decor: SpanDecoration,
    ) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let width = self.measure_width(text, face, size_px);
        if let Some(bg) = decor.highlight_argb {
            let top = (baseline_y - size_px * 0.88).round();
            let h = (size_px * 1.18).round().max(1.0);
            canvas.fill_rounded_rect(RectF::new(x0 - 1.0, top, width + 2.0, h), 3.0, bg);
        }
        self.draw_baseline(canvas, text, x0, baseline_y, face, size_px, text_argb);
        let stroke_h = (size_px / 13.0).max(1.0).round();
        if decor.underline {
            let uy = (baseline_y + (size_px * 0.14).max(1.5)).round();
            canvas.fill_rect(RectF::new(x0, uy, width, stroke_h), text_argb);
        }
        if decor.strikethrough {
            let sy = (baseline_y - size_px * 0.28).round();
            canvas.fill_rect(RectF::new(x0, sy, width, stroke_h), text_argb);
        }
        width
    }

    /// Draws single-line text clipped to `rect` (with automatic `"..."` truncation), vertically
    /// centered inside `rect`.
    pub fn draw_text_in_rect(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &str,
        rect: RectF,
        face: FontFace,
        size_px: f32,
        argb: u32,
    ) {
        if text.is_empty() || rect.width <= 4.0 || rect.height <= 4.0 || !canvas.is_visible(rect) {
            return;
        }
        let mut sub = canvas.with_clip(ClipRect::from_rect_f(rect));
        if sub.clip.is_empty() {
            return;
        }
        let (display, _) = self.ellipsize_measured(text, face, size_px, rect.width);
        let baseline_y = rect.center_y() + size_px * BASELINE;
        self.draw_baseline(&mut sub, &display, rect.x, baseline_y, face, size_px, argb);
    }

    /// Draws right-aligned single-line text vertically centered inside `rect`.
    pub fn draw_text_right(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &str,
        rect: RectF,
        face: FontFace,
        size_px: f32,
        argb: u32,
    ) {
        if text.is_empty() || rect.width <= 4.0 || !canvas.is_visible(rect) {
            return;
        }
        let mut sub = canvas.with_clip(ClipRect::from_rect_f(rect));
        if sub.clip.is_empty() {
            return;
        }
        let (display, tw) = self.ellipsize_measured(text, face, size_px, rect.width);
        let x = (rect.right() - tw).max(rect.x);
        let baseline_y = rect.center_y() + size_px * BASELINE;
        self.draw_baseline(&mut sub, &display, x, baseline_y, face, size_px, argb);
    }

    /// Draws horizontally & vertically centered single-line text inside `rect`.
    pub fn draw_text_centered(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &str,
        rect: RectF,
        face: FontFace,
        size_px: f32,
        argb: u32,
    ) {
        if text.is_empty() || rect.width <= 4.0 || !canvas.is_visible(rect) {
            return;
        }
        let mut sub = canvas.with_clip(ClipRect::from_rect_f(rect));
        if sub.clip.is_empty() {
            return;
        }
        let (display, tw) = self.ellipsize_measured(text, face, size_px, rect.width);
        let x = rect.x + ((rect.width - tw) * 0.5).max(0.0);
        let baseline_y = rect.center_y() + size_px * BASELINE;
        self.draw_baseline(&mut sub, &display, x, baseline_y, face, size_px, argb);
    }

    /// Draws up to 2 centered lines of text (used for Icon/Grid View labels).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_two_lines_centered(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &str,
        rect: RectF,
        face: FontFace,
        size_px: f32,
        argb: u32,
        selected_pill_bg: Option<u32>,
    ) {
        if text.is_empty() || rect.width <= 8.0 {
            return;
        }
        let max_w = rect.width;
        let line_h = (size_px * 1.28).round();

        // Fast zero-allocation path for single-line labels (most icon names).
        let full_w = self.measure_width(text, face, size_px);
        if full_w <= max_w {
            let lx = rect.x + ((max_w - full_w) * 0.5).max(0.0);
            let ly = rect.y;
            if let Some(pill_bg) = selected_pill_bg {
                let pad_x = 5.0;
                canvas.fill_rounded_rect(
                    RectF::new(
                        (lx - pad_x).max(rect.x),
                        ly,
                        (full_w + pad_x * 2.0).min(rect.width),
                        line_h,
                    ),
                    4.0,
                    pill_bg,
                );
            }
            let mut sub = canvas.with_clip(ClipRect::from_rect_f(RectF::new(
                rect.x,
                ly,
                rect.width,
                line_h + 2.0,
            )));
            self.draw_baseline(&mut sub, text, lx, ly + size_px * 0.92, face, size_px, argb);
            return;
        }

        let (line1, w1, line2, w2) = self.split_two_lines_measured(text, face, size_px, max_w);
        let lines: [(&str, f32); 2] = [(line1, w1), (&line2, w2)];
        for (i, (line, raw_w)) in lines.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            let tw = raw_w.min(max_w);
            let lx = rect.x + ((max_w - tw) * 0.5).max(0.0);
            let ly = rect.y + (i as f32) * line_h;
            if let Some(pill_bg) = selected_pill_bg {
                let pad_x = 5.0;
                canvas.fill_rounded_rect(
                    RectF::new(
                        (lx - pad_x).max(rect.x),
                        ly,
                        (tw + pad_x * 2.0).min(rect.width),
                        line_h,
                    ),
                    4.0,
                    pill_bg,
                );
            }
            let mut sub = canvas.with_clip(ClipRect::from_rect_f(RectF::new(
                rect.x,
                ly,
                rect.width,
                line_h + 2.0,
            )));
            self.draw_baseline(&mut sub, line, lx, ly + size_px * 0.92, face, size_px, argb);
        }
    }

    /// Draws an editable text field with optional selection highlight and caret. Its letters are
    /// at `edges` ([`Self::letter_edges`]), `scroll_x` pixels to the left.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_editable_text(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &str,
        rect: RectF,
        face: FontFace,
        size_px: f32,
        text_argb: u32,
        selection: Option<(usize, usize)>,
        selection_bg: u32,
        cursor_char: usize,
        caret_argb: u32,
        edges: &Edges,
        scroll_x: f32,
    ) {
        let mut sub = canvas.with_clip(ClipRect::from_rect_f(rect));
        let caret_rel_x = edges.caret(cursor_char);
        let draw_x = rect.x + 4.0 - scroll_x;

        if let Some((a, b)) = selection {
            for (left, right) in edges.pieces(a.min(b), a.max(b)) {
                sub.fill_rounded_rect(
                    RectF::new(
                        draw_x + left,
                        rect.y + 2.0,
                        (right - left).max(2.0),
                        (rect.height - 4.0).max(6.0),
                    ),
                    if self.macs { 0.0 } else { 3.0 },
                    selection_bg,
                );
            }
        }

        let baseline_y = rect.center_y() + size_px * BASELINE;
        self.draw_baseline(&mut sub, text, draw_x, baseline_y, face, size_px, text_argb);

        let cx = (draw_x + caret_rel_x).round();
        let off = if self.macs { 2.0 } else { 3.0 };
        sub.fill_rect(
            RectF::new(cx, rect.y + off, 1.5, (rect.height - off * 2.0).max(8.0)),
            caret_argb,
        );
    }

    /// From here on, keeps the texts that had to be cut to fit: a test reads them to find the
    /// labels a translation made too long.
    pub fn watch_cut(&mut self) {
        self.cut = Some(Vec::new());
    }

    /// The texts cut since the last call, when they are being watched.
    pub fn take_cut(&mut self) -> Vec<String> {
        self.cut.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Zero-allocation ellipsize when `text` fits, returning `(display_text, measured_width)`.
    fn ellipsize_measured<'a>(
        &mut self,
        text: &'a str,
        face: FontFace,
        size_px: f32,
        max_width: f32,
    ) -> (Cow<'a, str>, f32) {
        // A page may have a title without end.
        let most = is_set(text).then(|| text.char_indices().nth(CUT_FROM)).flatten().map(|(byte, _)| byte);
        let full_w = self.measure_width(&text[..most.unwrap_or(text.len())], face, size_px);
        if full_w <= max_width && most.is_none() {
            return (Cow::Borrowed(text), full_w);
        }
        if let Some(cut) = &mut self.cut {
            cut.push(text.to_string());
        }
        let ellipsis = "...";
        let ell_w = self.measure_width(ellipsis, face, size_px);
        let budget = (max_width - ell_w).max(0.0);
        let has_tt = self.has_truetype();
        if has_tt && is_set(text) {
            return self.cut_set(&text[..most.unwrap_or(text.len())], face, size_px, max_width, budget);
        }
        let mut out = String::with_capacity(text.len().min(64) + 3);
        let mut acc = 0.0_f32;
        if has_tt && has_a_table(text) {
            let size_half_px = (size_px.clamp(8.0, MAX_TEXT_PX) * 2.0).round() as u16;
            self.warm_ascii_table(face, size_half_px, text);
            if let Some(tbl) = self.ascii_tables.get(&AsciiTableKey { face, size_half_px }) {
                let mut end = 0usize;
                for (i, b) in text.bytes().enumerate() {
                    let w = tbl.slots[(b - 0x20) as usize]
                        .as_ref()
                        .map_or(size_px * 0.5, |g| g.metrics.advance_width);
                    if acc + w > budget {
                        break;
                    }
                    acc += w;
                    end = i + 1;
                }
                out.push_str(&text[..end]);
                out.push_str(ellipsis);
                return (Cow::Owned(out), acc + ell_w);
            }
        }
        for ch in text.chars() {
            let w = if has_tt {
                self.get_or_rasterize(face, ch, size_px)
                    .map_or(size_px * 0.5, |g| g.metrics.advance_width)
            } else {
                6.0
            };
            if acc + w > budget {
                break;
            }
            acc += w;
            out.push(ch);
        }
        out.push_str(ellipsis);
        (Cow::Owned(out), acc + ell_w)
    }

    /// [`Self::ellipsize_measured`] of what the system sets: letters may take another room once
    /// those after them are gone.
    fn cut_set(&mut self, text: &str, face: FontFace, size_px: f32, max_width: f32, budget: f32) -> (Cow<'static, str>, f32) {
        let xs = self.measure_char_offsets(text, face, size_px);
        let mut fits = xs.iter().rposition(|x| *x <= budget).unwrap_or(0);
        loop {
            let mut out: String = text.chars().take(fits).collect();
            out.truncate(out.trim_end().len());
            out.push_str("...");
            let width = self.measure_width(&out, face, size_px);
            if width <= max_width || fits == 0 {
                return (Cow::Owned(out), width);
            }
            fits -= 1;
        }
    }

    /// Truncates `text` to fit within `max_width`, appending `"..."` if truncated.
    pub fn ellipsize(&mut self, text: &str, face: FontFace, size_px: f32, max_width: f32) -> String {
        self.ellipsize_measured(text, face, size_px, max_width)
            .0
            .into_owned()
    }

    /// `text` in one line of `max_w`, or in two, the second cut short when there is still more. The
    /// second is empty when one is enough.
    pub fn two_lines(&mut self, text: &str, face: FontFace, size_px: f32, max_w: f32) -> (String, String) {
        if self.measure_width(text, face, size_px) <= max_w {
            return (text.to_string(), String::new());
        }
        let (first, _, second, _) = self.split_two_lines_measured(text, face, size_px, max_w);
        (first.to_string(), second.into_owned())
    }

    fn split_two_lines_measured<'a>(
        &mut self,
        text: &'a str,
        face: FontFace,
        size_px: f32,
        max_w: f32,
    ) -> (&'a str, f32, Cow<'a, str>, f32) {
        let mut split_byte = 0usize;
        let mut last_space = None;
        let mut acc = 0.0_f32;
        let has_tt = self.has_truetype();
        if has_tt && has_a_table(text) {
            let size_half_px = (size_px.clamp(8.0, MAX_TEXT_PX) * 2.0).round() as u16;
            self.warm_ascii_table(face, size_half_px, text);
            if let Some(tbl) = self.ascii_tables.get(&AsciiTableKey { face, size_half_px }) {
                for (byte_idx, b) in text.bytes().enumerate() {
                    let w = tbl.slots[(b - 0x20) as usize]
                        .as_ref()
                        .map_or(size_px * 0.5, |g| g.metrics.advance_width);
                    if acc + w > max_w && byte_idx > 0 {
                        split_byte = last_space.unwrap_or(byte_idx);
                        break;
                    }
                    if matches!(b, b' ' | b'-' | b'_') {
                        last_space = Some(byte_idx + 1);
                    }
                    acc += w;
                    split_byte = byte_idx + 1;
                }
                let line1 = text[..split_byte].trim_end();
                let w1 = self.measure_width(line1, face, size_px);
                let rest = text[split_byte..].trim_start();
                if rest.is_empty() {
                    return (line1, w1, Cow::Borrowed(""), 0.0);
                }
                let (line2, w2) = self.ellipsize_measured(rest, face, size_px, max_w);
                return (line1, w1, line2, w2);
            }
        }
        let set = (has_tt && is_set(text)).then(|| self.measure_char_offsets(text, face, size_px));
        for (n, (byte_idx, ch)) in text.char_indices().enumerate() {
            let w = if let Some(xs) = &set {
                xs[n + 1] - xs[n]
            } else if has_tt {
                self.get_or_rasterize(face, ch, size_px)
                    .map_or(size_px * 0.5, |g| g.metrics.advance_width)
            } else {
                6.0
            };
            if acc + w > max_w && byte_idx > 0 {
                split_byte = last_space.unwrap_or(byte_idx);
                break;
            }
            if ch == ' ' || ch == '-' || ch == '_' {
                last_space = Some(byte_idx + ch.len_utf8());
            }
            acc += w;
            split_byte = byte_idx + ch.len_utf8();
        }
        let line1 = text[..split_byte].trim_end();
        let w1 = self.measure_width(line1, face, size_px);
        let rest = text[split_byte..].trim_start();
        if rest.is_empty() {
            (line1, w1, Cow::Borrowed(""), 0.0)
        } else {
            let (line2, w2) = self.ellipsize_measured(rest, face, size_px, max_w);
            (line1, w1, line2, w2)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_baseline(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &str,
        x0: f32,
        baseline_y: f32,
        face: FontFace,
        size_px: f32,
        argb: u32,
    ) {
        if !self.has_truetype() {
            let scale = (size_px / 9.0).round().max(1.0) as usize;
            let ty = (baseline_y - (7 * scale) as f32).round() as i32;
            fallback_draw_text(
                canvas.pixels,
                (canvas.width, canvas.height),
                text,
                (x0.round() as i32, ty),
                argb,
                1.0,
                scale,
            );
            return;
        }

        if let Some(line) = self.line(text, face, size_px) {
            for run in &line.runs {
                let x = x0 + run.x;
                if x > canvas.clip.x1 as f32 {
                    break;
                }
                let Some(glyphs) = &run.glyphs else {
                    self.draw_letters(canvas, &text[run.bytes.clone()], x, baseline_y, face, size_px, argb);
                    continue;
                };
                if run.picture.get().is_none() {
                    let px = (size_px.clamp(8.0, MAX_TEXT_PX) * 2.0).round() * 0.5;
                    let mut picture = self.fallback().and_then(|fallback| fallback.picture(glyphs, is_bold(face), px));
                    if let Some(picture) = &mut picture {
                        self.set_pixels += picture.coverage.len();
                        for part in &mut picture.coverage {
                            *part = self.gamma_lut[usize::from(*part)];
                        }
                    }
                    let _ = run.picture.set(picture);
                }
                if let Some(Some(picture)) = run.picture.get() {
                    self.draw_picture(canvas, picture, x, baseline_y, argb);
                }
            }
            return;
        }
        self.draw_letters(canvas, text, x0, baseline_y, face, size_px, argb);
    }

    /// Draws the picture of what the system set of a run, from `x0` on.
    fn draw_picture(&mut self, canvas: &mut Canvas<'_>, picture: &FallbackGlyph, x0: f32, baseline_y: f32, argb: u32) {
        let x = x0.round() as i32 + picture.left;
        let y = baseline_y.round() as i32 - picture.bottom - picture.height as i32;
        let clip = canvas.clip;
        let (left, top) = (x.max(clip.x0), y.max(clip.y0));
        let (right, bottom) = ((x + picture.width as i32).min(clip.x1), (y + picture.height as i32).min(clip.y1));
        if left >= right || top >= bottom {
            return;
        }
        // Only what is seen: a line in a field may be many times longer.
        let curve = letter_curve(argb);
        let mut strong = std::mem::take(&mut self.strong);
        strong.clear();
        for row in top..bottom {
            let from = (row - y) as usize * picture.width;
            let seen = &picture.coverage[from + (left - x) as usize..from + (right - x) as usize];
            match curve {
                Some(curve) => strong.extend(seen.iter().map(|&covered| curve[usize::from(covered)])),
                None => strong.extend_from_slice(seen),
            }
        }
        canvas.blit_alpha_mask(&strong, (right - left) as usize, (bottom - top) as usize, left, top, argb);
        self.strong = strong;
    }

    /// Draws the letters of `text` one after another from `x0` on, in the interface's own font.
    #[allow(clippy::too_many_arguments)]
    fn draw_letters(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &str,
        x0: f32,
        baseline_y: f32,
        face: FontFace,
        size_px: f32,
        argb: u32,
    ) {
        let curve = letter_curve(argb);
        let mut strong = std::mem::take(&mut self.strong);
        let size_half_px = (size_px.clamp(8.0, MAX_TEXT_PX) * 2.0).round() as u16;
        let between = self.macs && size_half_px <= BETWEEN_MOST;
        if has_a_table(text) {
            self.warm_ascii_table(face, size_half_px, text);
            if between {
                let mut pen_x = x0;
                for ch in text.chars() {
                    self.warm_between(face, ch, size_half_px, quarter_of(pen_x).1);
                    let letter = self.ascii_table(face, size_half_px).slots[ch as usize - 0x20].as_ref();
                    pen_x += letter.map_or(0.0, |letter| letter.metrics.advance_width);
                }
            }
            if let Some(tbl) = self.ascii_tables.get(&AsciiTableKey { face, size_half_px }) {
                let mut pen_x = x0;
                let clip_x0 = canvas.clip.x0;
                let clip_x1 = canvas.clip.x1 as f32;
                for b in text.bytes() {
                    if pen_x > clip_x1 {
                        break;
                    }
                    let slot = usize::from(b - 0x20);
                    let Some(glyph) = &tbl.slots[slot] else {
                        continue;
                    };
                    let advance = glyph.metrics.advance_width;
                    let (at, quarter) = quarter_of(pen_x);
                    let (gx, glyph) = match tbl.at(slot, quarter).filter(|_| between) {
                        Some(there) => (at + there.metrics.xmin, there),
                        None => ((pen_x + glyph.metrics.xmin as f32).round() as i32, glyph),
                    };
                    let gy = (baseline_y - glyph.metrics.height as f32 - glyph.metrics.ymin as f32)
                        .round() as i32;
                    let gw = glyph.metrics.width;
                    let gh = glyph.metrics.height;
                    if gw > 0 && gh > 0 && gx + gw as i32 > clip_x0 {
                        let letter = through(curve, &glyph.bitmap, &mut strong);
                        canvas.blit_alpha_mask(letter, gw, gh, gx, gy, argb);
                    }
                    pen_x += advance;
                }
                self.strong = strong;
                return;
            }
        }

        let mut pen_x = x0;
        for ch in text.chars() {
            if pen_x > canvas.clip.x1 as f32 {
                break;
            }
            let Some(adv) = self.get_or_rasterize(face, ch, size_px).map(|glyph| glyph.metrics.advance_width) else {
                continue;
            };
            let (at, quarter) = if between { quarter_of(pen_x) } else { (0, 0) };
            self.warm_between(face, ch, size_half_px, quarter);
            let there = match ch {
                _ if quarter == 0 => None,
                ' '..='~' => self.ascii_tables.get(&AsciiTableKey { face, size_half_px }).and_then(|table| table.at(ch as usize - 0x20, quarter)),
                _ => self.cache.get(&GlyphKey { face, ch, size_half_px, quarter }),
            };
            let (gx, glyph) = match there {
                Some(there) => (at + there.metrics.xmin, there),
                None => match self.get_or_rasterize(face, ch, size_px) {
                    Some(glyph) => ((pen_x + glyph.metrics.xmin as f32).round() as i32, glyph),
                    None => continue,
                },
            };
            let gy = (baseline_y - glyph.metrics.height as f32 - glyph.metrics.ymin as f32).round()
                as i32;
            let gw = glyph.metrics.width;
            let gh = glyph.metrics.height;

            if gw > 0 && gh > 0 && gx + gw as i32 > canvas.clip.x0 {
                let letter = through(curve, &glyph.bitmap, &mut strong);
                canvas.blit_alpha_mask(letter, gw, gh, gx, gy, argb);
            }
            pen_x += adv;
        }
        self.strong = strong;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_text_measures_and_ellipsizes_safely() {
        let mut engine = TextEngine::default();
        let w = engine.measure_width("Documents", FontFace::Regular, 13.0);
        assert!(w > 10.0);
        let truncated =
            engine.ellipsize("A_Very_Long_Filename_Example.txt", FontFace::Regular, 13.0, 50.0);
        assert!(truncated.ends_with("..."));
    }

    #[test]
    fn rich_font_faces_fall_back_cleanly_and_draw_decorations() {
        let mut engine = TextEngine::default();
        for face in [
            FontFace::Regular,
            FontFace::Semibold,
            FontFace::Bold,
            FontFace::Italic,
            FontFace::BoldItalic,
            FontFace::Mono,
        ] {
            let offsets = engine.measure_char_offsets("Notes", face, 14.0);
            assert_eq!(offsets.len(), 6);
            assert!(offsets[5] > offsets[0]);
        }

        let mut pixels = vec![0xFF_FFFFFFu32; 120 * 40];
        let mut canvas = Canvas::new(&mut pixels, 120, 40);
        let adv = engine.draw_decorated_span(
            &mut canvas,
            "Hi",
            10.0,
            24.0,
            FontFace::BoldItalic,
            14.0,
            0xFF_1D1D22,
            SpanDecoration {
                underline: true,
                strikethrough: true,
                highlight_argb: Some(0x88_FFD60A),
            },
        );
        assert!(adv > 0.0);
        assert!(pixels.iter().any(|&p| p != 0xFF_FFFFFF));
    }

    #[test]
    fn lazy_face_loader_is_invoked_only_for_requested_faces() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        static REGULAR_CALLS: AtomicUsize = AtomicUsize::new(0);
        static ITALIC_CALLS: AtomicUsize = AtomicUsize::new(0);
        static MONO_CALLS: AtomicUsize = AtomicUsize::new(0);

        fn count_loader(slot: FontFaceSlot) -> Cow<'static, [u8]> {
            match slot {
                FontFaceSlot::Regular => {
                    REGULAR_CALLS.fetch_add(1, Ordering::Relaxed);
                }
                FontFaceSlot::Italic => {
                    ITALIC_CALLS.fetch_add(1, Ordering::Relaxed);
                }
                FontFaceSlot::Mono => {
                    MONO_CALLS.fetch_add(1, Ordering::Relaxed);
                }
                _ => {}
            }
            Cow::Borrowed(&[])
        }

        let fonts = SystemFonts {
            load_face: Some(count_loader),
            ..SystemFonts::default()
        };
        let mut engine = TextEngine::from_system_fonts(&fonts);
        // Constructing TextEngine must not eagerly load any face.
        assert_eq!(REGULAR_CALLS.load(Ordering::Relaxed), 0);
        assert_eq!(ITALIC_CALLS.load(Ordering::Relaxed), 0);
        assert_eq!(MONO_CALLS.load(Ordering::Relaxed), 0);

        // Measuring Regular only probes Regular, never Italic or Mono.
        let _ = engine.measure_width("Hello", FontFace::Regular, 13.0);
        assert_eq!(REGULAR_CALLS.load(Ordering::Relaxed), 1);
        assert_eq!(ITALIC_CALLS.load(Ordering::Relaxed), 0);
        assert_eq!(MONO_CALLS.load(Ordering::Relaxed), 0);

        // Second measure caches the OnceCell result (no repeat loader call).
        let _ = engine.measure_width("World", FontFace::Regular, 13.0);
        assert_eq!(REGULAR_CALLS.load(Ordering::Relaxed), 1);
    }
}
