//! The list under the Smart Search field while someone types, on the card Safari has there: the Top
//! Hit with its icon and its address, the engine's suggestions from what was typed on, with what
//! they are of when the engine says it, then Favorites and History. The line that Enter opens is lit
//! from the start, and the field says what that is. Measured on Safari 27.3 (2026-12-30). It is
//! drawn into a layer of its own above the page, and the engine is asked off the window's thread.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use mako_ui::canvas::Canvas;
use mako_ui::color::with_alpha;
use mako_ui::cupertino as cup;
use mako_ui::geom::RectF;
use mako_ui::text::FontFace;
use mako_ui::tokens::ThemeTokens as Palette;
use shell_core::i18n::fill;
use shell_core::sonari::display_address;
use shell_core::sonari::library::Library;
use shell_core::sonari::omnibox::stripped;
use shell_core::sonari::settings::{SearchEngine, site_key};
use shell_core::sonari::suggest::{
    EngineLine, SuggestionKind, ago, completion, parse_engine_suggestions, split_https, suggest_at, typed_part,
};
use shell_core::{IconBitmap, SonariStrings};

use super::icon_ground::{self, Made};
use super::image;
use super::scene::Scene;
use super::start_card::{self, EDGE, UNDER};
use super::touch_icons;
use crate::app_window::AppWakeHandle;
use crate::pointer_rest::PointerRest;
use crate::web::{Answer, Kept, Server, download};

/// The largest picture of a suggestion that is taken, and the side it is kept at.
const PICTURE_BYTES: usize = 256 * 1024;
const PICTURE_SIDE: u32 = 96;
/// How many are kept before they are all forgotten.
const PICTURES_KEPT: usize = 80;

/// The pictures of suggestions by their addresses; none yet for one that is on its way.
pub(super) type Pictures = HashMap<String, Option<IconBitmap>>;
/// A picture that came, with its address.
type Came = (String, IconBitmap);

/// How long the list of what was typed before stays while the engine is asked about what is there
/// now, as Safari keeps its own: with each letter it changes once, to all there is, and not first
/// to what is known here and then again. Its height jumped twice a letter (2026-12-31).
pub(super) const ANSWERS_WITHIN: Duration = Duration::from_millis(250);

/// The list on the screen is still of what was typed before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Held {
    until: Instant,
    /// What it is of, and the line of it that is lit.
    pub(super) typed: String,
    pub(super) first: Option<usize>,
}

impl Held {
    pub(super) fn new(now: Instant, typed: &str, first: Option<usize>) -> Self {
        Self { until: now + ANSWERS_WITHIN, typed: typed.to_string(), first }
    }

    /// The engine is not waited for any longer.
    pub(super) fn is_over(&self, now: Instant) -> bool {
        now >= self.until
    }
}

/// What the engine said, for the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Heard {
    Lines(Vec<EngineLine>),
    /// It did not answer to what is typed now, and will not.
    Nothing,
}

/// Which of the engine's answers still count, as letters come faster than they do. One to fewer
/// letters is better than an older one, and all there is for who types without a pause.
#[derive(Default)]
struct Turns {
    asked: u64,
    /// The last question whose answer was taken, or that is of no use any more.
    heard: u64,
    words: String,
}

impl Turns {
    fn ask(&mut self, words: &str) -> u64 {
        self.asked += 1;
        self.words = words.to_string();
        self.asked
    }

    fn forget(&mut self) {
        self.heard = self.asked;
    }

    /// What the answer to question `turn`, about `words`, changes; none of `lines` when the engine
    /// could not be asked.
    fn hear(&mut self, turn: u64, words: &str, lines: Option<Vec<EngineLine>>) -> Option<Heard> {
        if turn <= self.heard {
            return None;
        }
        let last = turn == self.asked;
        // Nor is one about something else shown, or one that would empty the list for a moment.
        let goes_on = || typed_part(words, &self.words) > 0 || typed_part(&self.words, words) > 0;
        let heard = match lines {
            Some(lines) if last || (!lines.is_empty() && goes_on()) => Heard::Lines(lines),
            None if last => Heard::Nothing,
            _ => return None,
        };
        self.heard = turn;
        Some(heard)
    }
}

/// An answer: to which question, about what, and the lines, if there was one.
type Told = (u64, String, Option<Vec<EngineLine>>);

/// The engine's suggestions for what was typed, asked for on a thread of their own, and then their
/// pictures.
pub(super) struct Fetcher {
    tx: Sender<Told>,
    rx: Receiver<Told>,
    /// The way to the engine, which stays open from one letter to the next.
    way: Arc<OnceLock<Option<Kept>>>,
    drawn: (Sender<Came>, Receiver<Came>),
    pictures: Pictures,
    wake: AppWakeHandle,
    turns: Turns,
}

impl Fetcher {
    pub(super) fn new(wake: AppWakeHandle) -> Self {
        let (tx, rx) = channel();
        Self {
            tx,
            rx,
            way: Arc::default(),
            drawn: channel(),
            pictures: Pictures::new(),
            wake,
            turns: Turns::default(),
        }
    }

    /// The window is another one now.
    pub(super) fn wakes(&mut self, wake: AppWakeHandle) {
        self.wake = wake;
    }

    /// Asks `engine` about `words`, to be answered in `language`.
    pub(super) fn ask(&mut self, engine: SearchEngine, words: &str, language: &str) {
        let turn = self.turns.ask(words);
        if words.trim().is_empty() {
            self.turns.forget();
            return;
        }
        let (url, words) = (engine.suggest_url(words, language), words.to_string());
        let (tx, wake, way) = (self.tx.clone(), self.wake, self.way.clone());
        let _ = std::thread::Builder::new()
            .name("sonari-suggest".into())
            .spawn(move || {
                let answer = split_https(&url).zip(way.get_or_init(Kept::new).as_ref()).map(|((host, path), way)| way.get(&Server::https(host), path));
                let lines = if let Some(Answer::Text(text)) = answer { Some(parse_engine_suggestions(&text)) } else { None };
                let _ = tx.send((turn, words, lines));
                wake.wake();
            });
    }

    /// Stops waiting for answers (the field closed).
    pub(super) fn forget(&mut self) {
        self.turns.forget();
    }

    /// Whether an answer to what was typed last is still to come.
    pub(super) fn awaits(&self) -> bool {
        self.turns.heard < self.turns.asked
    }

    /// The next answer that came and says something new.
    pub(super) fn take(&mut self) -> Option<Heard> {
        while let Ok((turn, words, lines)) = self.rx.try_recv() {
            if let Some(heard) = self.turns.hear(turn, &words, lines) {
                return Some(heard);
            }
        }
        None
    }

    /// Asks for the pictures of `lines` that were never asked for.
    pub(super) fn seek_pictures(&mut self, lines: &[Line]) {
        let wanted: Vec<String> = lines.iter().filter_map(|line| line.picture.clone()).filter(|url| !self.pictures.contains_key(url)).collect();
        if wanted.is_empty() {
            return;
        }
        if self.pictures.len() + wanted.len() > PICTURES_KEPT {
            // Those that show stay, or they would blink.
            self.pictures.retain(|url, _| lines.iter().any(|line| line.picture.as_ref() == Some(url)));
        }
        self.pictures.extend(wanted.iter().map(|url| (url.clone(), None)));
        let (tx, wake) = (self.drawn.0.clone(), self.wake);
        let _ = std::thread::Builder::new().name("sonari-suggest-art".into()).spawn(move || {
            for url in wanted {
                let bytes = split_https(&url).and_then(|(host, path)| download(host, path, PICTURE_BYTES));
                if let Some(picture) = bytes.and_then(|bytes| Some(square(&image::decode_away(&bytes, PICTURE_SIDE)?, bytes.starts_with(&[0xFF, 0xD8])))) {
                    let _ = tx.send((url, picture));
                    wake.wake();
                }
            }
        });
    }

    /// Whether any picture came since.
    pub(super) fn take_pictures(&mut self) -> bool {
        let mut came = false;
        while let Ok((url, picture)) = self.drawn.1.try_recv() {
            self.pictures.insert(url, Some(picture));
            came = true;
        }
        came
    }

    pub(super) fn pictures(&self) -> &Pictures {
        &self.pictures
    }
}

/// `picture` as a square: the middle of a photograph, and the whole of a drawing, on white.
fn square(picture: &IconBitmap, photograph: bool) -> IconBitmap {
    let (w, h) = (picture.width, picture.height);
    let side = if photograph { w.min(h) } else { w.max(h) };
    let (dx, dy) = ((i64::from(w) - i64::from(side)) / 2, (i64::from(h) - i64::from(side)) / 2);
    let over_white = |px: u32| {
        let clear = 255 - (px >> 24);
        0xFF00_0000 | ((px & 0x00FF_FFFF) + clear * 0x01_0101)
    };
    let mut out = Vec::with_capacity((side * side) as usize);
    for y in 0..i64::from(side) {
        for x in 0..i64::from(side) {
            let (x, y) = (x + dx, y + dy);
            let there = x >= 0 && y >= 0 && x < i64::from(w) && y < i64::from(h);
            out.push(if there { over_white(picture.bgra_premul[(y * i64::from(w) + x) as usize]) } else { 0xFF_FFFFFF });
        }
    }
    IconBitmap::new(side, side, out)
}

/// A line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Line {
    pub group: Group,
    pub kind: SuggestionKind,
    pub title: String,
    /// The page to open; for a search, the words.
    pub target: String,
    /// Under the title, smaller: the page's address, what a search is of, or when it was.
    pub under: String,
    /// The address of a search's picture.
    pub picture: Option<String>,
    /// A search that was made before.
    pub again: bool,
}

impl Line {
    pub(super) fn new(group: Group, kind: SuggestionKind, title: &str, target: &str) -> Self {
        Self {
            group,
            kind,
            title: title.to_string(),
            target: target.to_string(),
            under: String::new(),
            picture: None,
            again: false,
        }
    }
}

/// The list's sections, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Group {
    /// It has no heading: it is what is meant.
    TopHit,
    /// A site's own search, for what follows the site's name.
    Site,
    /// What was typed, then the engine's searches.
    Engine,
    Library,
}

/// The most searches, with pages of one's own under them and without, and the most of those pages.
const SEARCHES_WITH_PAGES: usize = 6;
const SEARCHES_ALONE: usize = shell_core::sonari::suggest::MOST_SEARCHES;
const MOST_PAGES: usize = 4;

/// What the lines are made of besides what was typed.
pub(super) struct Known<'a> {
    pub library: &'a Library,
    pub engine: SearchEngine,
    pub strings: &'a SonariStrings,
    /// Seconds since 1970.
    pub now: i64,
    /// Sonari's own are offered too: the Top Hit, Favorites and History.
    pub ours: bool,
    /// History among them, and which searches were made before.
    pub visited: bool,
}

/// An address as it is read, whole: without its scheme and `www.`.
fn place_of(url: &str) -> String {
    let short = stripped(url);
    let root = short.find('/').is_none_or(|at| at + 1 == short.len());
    if root { short.trim_end_matches('/').to_string() } else { short.to_string() }
}

/// The lines for `typed`, with what the engine answered to it.
pub(super) fn lines(typed: &str, looks_like_address: bool, engine: &[EngineLine], known: &Known<'_>) -> Vec<Line> {
    let words = typed.trim();
    if words.is_empty() {
        return Vec::new();
    }
    let local = if known.ours { suggest_at(typed, known.library, looks_like_address, known.now, known.visited) } else { Vec::new() };
    let mut out: Vec<Line> = Vec::new();
    if let Some(top) = local.iter().find(|s| s.kind == SuggestionKind::TopHit) {
        out.push(Line { under: place_of(&top.target), ..Line::new(Group::TopHit, top.kind, &top.title, &top.target) });
    }
    let pages: Vec<Line> = local
        .iter()
        .filter(|s| matches!(s.kind, SuggestionKind::Favorite | SuggestionKind::History))
        .filter(|s| out.iter().all(|top| !top.target.eq_ignore_ascii_case(&s.target)))
        .take(MOST_PAGES)
        .map(|s| {
            let mut under = display_address(&s.target);
            let visit = known.library.history.iter().find(|v| s.kind == SuggestionKind::History && v.url == s.target);
            if let Some(visit) = visit {
                under.push_str(" \u{2022} ");
                under.push_str(&fill(known.strings.suggest_visited, &[&ago(known.strings, known.now - visit.last)]));
            }
            Line { under, ..Line::new(Group::Library, s.kind, &s.title, &s.target) }
        })
        .collect();
    // What was typed is the first of the searches, with what the engine said of it if it did.
    let same = |line: &&EngineLine| line.words.eq_ignore_ascii_case(words);
    let first = EngineLine { words: words.to_string(), ..engine.iter().find(same).cloned().unwrap_or_default() };
    let most = if pages.is_empty() { SEARCHES_ALONE } else { SEARCHES_WITH_PAGES };
    let made: Vec<(String, i64)> = if known.ours && known.visited {
        known.library.history.iter().filter_map(|v| Some((known.engine.words_of(&v.url)?.trim().to_lowercase(), v.last))).collect()
    } else {
        Vec::new()
    };
    for search in std::iter::once(&first).chain(engine.iter().filter(|line| !same(line))).take(most) {
        let small = search.words.to_lowercase();
        let last = made.iter().filter(|(words, _)| *words == small).map(|(_, last)| *last).max();
        let told = search.about.is_empty() && search.picture.is_none();
        let last = last.filter(|_| told);
        out.push(Line {
            under: last.map_or_else(|| search.about.clone(), |last| ago(known.strings, known.now - last)),
            picture: search.picture.clone(),
            again: last.is_some(),
            ..Line::new(Group::Engine, SuggestionKind::Search, &search.words, &search.words)
        });
    }
    out.extend(pages);
    out
}

/// The line Enter opens before one is chosen: the Top Hit when the field was `completed` with it, or
/// the search for what was typed. None when that is an address, or the Top Hit was refused: then
/// what Enter opens is what the field says.
pub(super) fn first(lines: &[Line], completed: bool, address: bool) -> Option<usize> {
    match lines.first()?.group {
        Group::TopHit => completed.then_some(0),
        _ if address => None,
        _ => lines.iter().position(|l| l.group == Group::Engine),
    }
}

/// What the field says past what was typed: what Enter opens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Said {
    /// It is in place of what was typed, which is not how the line starts.
    pub whole: bool,
    /// The rest of it, chosen as if it had been written.
    pub rest: String,
    /// Where that is, or who looks for it.
    pub after: String,
    /// The page, whose icon stands where the lens does for a search.
    pub page: Option<String>,
}

/// What the field says with `typed` in it: of the line that was chosen, or else of the Top Hit
/// `completed` with the rest of its address, or of the engine, which `with` names.
pub(super) fn said(typed: &str, chosen: Option<&Line>, top: Option<(&Line, &str)>, address: bool, with: &str) -> Said {
    if let Some(line) = chosen {
        let past = |words: &str| match typed_part(typed, words) {
            0 => (true, words.to_string()),
            at => (false, words[at..].to_string()),
        };
        if line.kind == SuggestionKind::Search {
            let (whole, rest) = past(&line.target);
            return Said { whole, rest, after: with.to_string(), page: None };
        }
        let page = Some(line.target.clone());
        if line.group == Group::Site {
            return Said { after: line.title.clone(), page, ..Said::default() };
        }
        if let Some(rest) = completion(typed, &line.target) {
            return Said { whole: false, rest, after: line.title.clone(), page };
        }
        let (whole, rest) = past(&line.title);
        return Said { whole, rest, after: place_of(&line.target), page };
    }
    if let Some((line, rest)) = top {
        return Said { whole: false, rest: rest.to_string(), after: line.title.clone(), page: Some(line.target.clone()) };
    }
    if address {
        return Said { page: Some(typed.trim().to_string()), ..Said::default() };
    }
    Said { after: with.to_string(), ..Said::default() }
}

/// Where the list and its lines go, in the window's pixels.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct ListGeom {
    /// The panel itself.
    pub panel: RectF,
    /// The pixels drawn (the panel with room for its shadow).
    pub canvas: RectF,
    pub headings: Vec<(Group, RectF)>,
    pub rows: Vec<RectF>,
}

// The sizes are the ones Safari 27.2's list is built with.
/// The least the list is wide.
const LEAST_W: f32 = 400.0;
/// A line, and the plate that lights it: in from the card's sides and its first and last lines.
const ROW_H: f32 = 40.0;
const INSET: (f32, f32) = (10.0, 8.0);
const ROW_RADIUS: f32 = 12.0;
/// A heading with what is under it, and what is over one that is not the first thing.
const HEADING_H: f32 = 25.0;
const APART: f32 = 11.0;
/// The icon's tile, in from the plate, and how much of its side its corners are; a page's icon is
/// this much smaller. The words start this far in.
const TILE: f32 = 28.0;
const TILE_IN: f32 = 6.0;
const TILE_ROUND: f32 = 0.25;
const PAGE_LESS: f32 = 1.0;
const WORDS_IN: f32 = 46.0;
/// The lens, the clock and the globe on it.
const SIGN: f32 = 20.0;
const SHADOW: f32 = super::glass::SHADOW_PAD;

pub(super) fn geometry(field: RectF, window_w: f32, s: f32, lines: &[Line]) -> ListGeom {
    let (x, width) = start_card::across(field, window_w, s, LEAST_W);
    let top = (field.bottom() + UNDER * s).round();
    let (across, down) = ((INSET.0 * s).round(), (INSET.1 * s).round());
    let mut y = top + down;
    let mut headings = Vec::new();
    let mut rows = Vec::new();
    let mut last = None;
    for line in lines {
        if last != Some(line.group) {
            if line.group != Group::TopHit {
                if last.is_some() {
                    y += (APART * s).round();
                }
                headings.push((line.group, RectF::new(x + across * 2.0, y, width - across * 4.0, (21.0 * s).round())));
                y += (HEADING_H * s).round();
            }
            last = Some(line.group);
        }
        rows.push(RectF::new(x + across, y, width - across * 2.0, (ROW_H * s).round()));
        y += (ROW_H * s).round();
    }
    let panel = RectF::new(x, top, width, (y + down - top).round());
    let pad = (SHADOW * s).round();
    ListGeom {
        panel,
        canvas: RectF::new(panel.x - pad, panel.y - pad * 0.5, panel.width + pad * 2.0, panel.height + pad * 1.5),
        headings,
        rows,
    }
}

/// Takes out what a low window has no room for: the last searches, down to two, then the last pages.
pub(super) fn fit(lines: &mut Vec<Line>, field: RectF, window: (f32, f32), s: f32) {
    while lines.len() > 1 && geometry(field, window.0, s, lines).panel.bottom() > window.1 - EDGE * s {
        let searches = lines.iter().filter(|l| l.group == Group::Engine).count();
        let last = lines.iter().rposition(|l| l.group == Group::Engine).filter(|_| searches > 2);
        lines.remove(last.unwrap_or(lines.len() - 1));
    }
}

impl ListGeom {
    pub(super) fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        self.rows.iter().position(|r| r.contains(x, y))
    }

    /// The line chosen once Windows says the pointer is at `(x, y)`, `chosen` being so before. Off
    /// the lines, the last one stays.
    pub(super) fn pointed(&self, (x, y): (f32, f32), pointer: &PointerRest, chosen: Option<usize>) -> Option<usize> {
        pointer.choose(self.row_at(x, y), chosen).or(chosen)
    }
}

/// What the list is drawn with.
pub(super) struct Look<'a> {
    pub typed: &'a str,
    pub lit: Option<usize>,
    /// The engine's name.
    pub engine: &'a str,
    pub strings: &'a SonariStrings,
    pub icons: &'a HashMap<String, IconBitmap>,
    pub pictures: &'a Pictures,
    pub palette: &'a Palette,
    pub scale: f32,
}

impl Scene {
    /// Draws the list into `pixels`, a buffer the size of `geom.canvas`.
    pub(super) fn draw_suggestions(&mut self, pixels: &mut [u32], geom: &ListGeom, lines: &[Line], look: &Look<'_>) {
        let (w, h) = (geom.canvas.width as usize, geom.canvas.height as usize);
        let (s, palette) = (look.scale, look.palette);
        pixels.fill(0);
        let mut canvas = Canvas::new(pixels, w, h);
        let shift = |r: RectF| RectF::new(r.x - geom.canvas.x, r.y - geom.canvas.y, r.width, r.height);
        let (size, small) = ((13.0 * s).round(), (11.0 * s).round());
        for &(group, rect) in &geom.headings {
            let title = match group {
                Group::TopHit => continue,
                Group::Site => {
                    let site = lines.iter().find(|l| l.group == Group::Site).map(|l| display_address(&l.target)).unwrap_or_default();
                    fill(look.strings.suggest_site, &[&site])
                }
                Group::Engine => fill(look.strings.suggest_from, &[&look.engine]),
                Group::Library => look.strings.suggest_library.to_string(),
            };
            self.text.draw_text_in_rect(&mut canvas, &title, shift(rect), FontFace::Semibold, (12.0 * s).round(), with_alpha(palette.primary, 0.42));
        }
        for (n, (line, &rect)) in lines.iter().zip(&geom.rows).enumerate() {
            let rect = shift(rect);
            let on = look.lit == Some(n);
            if on {
                canvas.fill_rounded_rect(rect, (ROW_RADIUS * s).round(), palette.blue);
            }
            let ink = if on { 0xFF_FFFFFF } else { palette.primary };
            let soft = with_alpha(ink, if on { 0.82 } else { 0.58 });
            let side = (TILE * s).round();
            let tile = RectF::new((rect.x + TILE_IN * s).round(), (rect.center_y() - side * 0.5).round(), side, side);
            self.draw_line_tile(&mut canvas, tile, line, on, look);
            let x = (rect.x + WORDS_IN * s).round();
            let room = rect.right() - x - 10.0 * s;
            let at = |middle: f32, tall: f32| RectF::new(x, rect.y + (middle - tall * 0.5) * s, room, tall * s);
            let title = if line.under.is_empty() { at(ROW_H * 0.5, 20.0) } else { at(13.0, 18.0) };
            if !line.under.is_empty() {
                self.text.draw_text_in_rect(&mut canvas, &line.under, at(28.5, 16.0), FontFace::Regular, small, soft);
            }
            // Of a search, what was typed is told from what it goes on with.
            let typed = if line.kind == SuggestionKind::Search { typed_part(look.typed.trim(), &line.title) } else { line.title.len() };
            let (own, more) = line.title.split_at(typed);
            let wide = if own.is_empty() { 0.0 } else { self.text.measure_width(own, FontFace::Regular, size) };
            let own_room = if more.is_empty() { room } else { (wide + 2.0).min(room) };
            self.text.draw_text_in_rect(&mut canvas, own, RectF { width: own_room, ..title }, FontFace::Regular, size, ink);
            let past = RectF { x: title.x + wide, width: room - wide, ..title };
            self.text.draw_text_in_rect(&mut canvas, more, past, FontFace::Regular, size, soft);
        }
    }

    /// What stands before a line: a search's picture or the lens, a page's icon, or for one with none
    /// a clock when it was visited and a globe otherwise.
    fn draw_line_tile(&mut self, canvas: &mut Canvas<'_>, tile: RectF, line: &Line, on: bool, look: &Look<'_>) {
        let s = look.scale;
        let radius = tile.width * TILE_ROUND;
        if let Some(picture) = line.picture.as_ref().and_then(|url| look.pictures.get(url)?.as_ref()) {
            canvas.blit_bitmap_rounded(picture, tile, radius, 1.0);
            return;
        }
        let page = line.kind != SuggestionKind::Search;
        let less = (PAGE_LESS * s).round();
        let small = RectF::new(tile.x + less, tile.y + less, tile.width - less * 2.0, tile.height - less * 2.0);
        let site = site_key(&line.target).filter(|_| page);
        let kept = [site.as_deref().map(touch_icons::key), site].map(|key| key.and_then(|key| look.icons.get(&key)));
        // The site's large one, or its small one as large as it is: neither is ever stretched.
        let large = kept.into_iter().flatten().find(|icon| touch_icons::fills(icon, small.height));
        let inside = (3.0 * s).round();
        let filled = RectF::new(small.x + inside, small.y + inside, small.width - inside * 2.0, small.height - inside * 2.0);
        let own = || kept.into_iter().flatten().find_map(|icon| touch_icons::in_the_middle(icon, small));
        if let Some((icon, place)) = large.map(|icon| (icon, filled)).or_else(own) {
            let radius = small.width * TILE_ROUND;
            // One drawn to its corners is the tile; another stands on a white one, or on a dark one
            // when it is white itself.
            let made = icon_ground::made(icon);
            if made == Made::Whole && large.is_some() {
                canvas.blit_bitmap_rounded(icon, small, radius, 1.0);
            } else {
                canvas.fill_rounded_rect(small, radius, if made == Made::White { icon_ground::DEEP } else { icon_ground::PALE });
                canvas.blit_bitmap(icon, place, 1.0);
            }
            return;
        }
        let (plate, ink) = match (on, look.palette.dark) {
            (true, _) => (with_alpha(0xFF_FFFFFF, 0.10), with_alpha(0xFF_FFFFFF, 0.95)),
            (false, dark) => (with_alpha(look.palette.primary, if dark { 0.10 } else { 0.055 }), with_alpha(look.palette.primary, 0.68)),
        };
        canvas.fill_rounded_rect(tile, radius, plate);
        let glyph = match line.kind {
            SuggestionKind::Search if !line.again => cup::SEARCH,
            SuggestionKind::Search | SuggestionKind::History => cup::CLOCK,
            _ => cup::GLOBE,
        };
        let mask = self.glyphs.mask(glyph, (SIGN * s).round() as u32);
        canvas.blit_centered_mask(mask, tile.center_x(), tile.center_y(), ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::Language;
    use shell_core::i18n::sonari_strings_in;

    const NOW: i64 = 1_800_000_000;
    const DAY: i64 = 86_400;

    fn library() -> Library {
        let mut lib = Library::default();
        lib.toggle_favorite("https://github.com", "GitHub");
        lib.record_visit("https://gitlab.com/explore", "Explore GitLab", NOW - DAY * 2);
        lib
    }

    fn known(library: &Library) -> Known<'_> {
        Known { library, engine: SearchEngine::Google, strings: sonari_strings_in(Language::EnUs), now: NOW, ours: true, visited: true }
    }

    fn engine(words: &[&str]) -> Vec<EngineLine> {
        words.iter().map(|words| EngineLine::of(words)).collect()
    }

    /// The lines with the library above.
    fn listed(typed: &str, answer: &[&str]) -> Vec<Line> {
        lines(typed, false, &engine(answer), &known(&library()))
    }

    #[test]
    fn the_top_hit_leads_then_searches_then_bookmarks_and_history() {
        let l = listed("git", &["git commands", "github copilot"]);
        assert_eq!((l[0].kind, l[0].title.as_str(), l[0].under.as_str()), (SuggestionKind::TopHit, "GitHub", "github.com"));
        assert_eq!(l[1], Line::new(Group::Engine, SuggestionKind::Search, "git", "git"));
        assert_eq!(l[2].target, "git commands");
        let page = l.iter().find(|x| x.target == "https://gitlab.com/explore").expect("found in History");
        assert_eq!(page.under, "gitlab.com \u{2022} Visited 2 days ago");
        assert_eq!(l.iter().filter(|x| x.target == "https://github.com").count(), 1, "the Top Hit is not listed again");
        let mut runs: Vec<Group> = l.iter().map(|x| x.group).collect();
        runs.dedup();
        assert_eq!(runs, [Group::TopHit, Group::Engine, Group::Library], "one run per section");
    }

    /// Someone who types faster than the engine answers saw the list empty itself with each letter.
    #[test]
    fn who_types_fast_gets_the_answers_to_the_letters_before() {
        let lines = |words: &[&str]| Some(engine(words));
        let mut turns = Turns::default();
        let (r, ro, rob) = (turns.ask("r"), turns.ask("ro"), turns.ask("rob"));
        assert_eq!(turns.hear(ro, "ro", lines(&["roblox"])), Some(Heard::Lines(engine(&["roblox"]))), "it need not be the last");
        assert_eq!(turns.hear(r, "r", lines(&["rio"])), None, "but never older than what shows");
        assert_eq!(turns.hear(rob, "rob", None), Some(Heard::Nothing), "the last has no answer");
        let robl = turns.ask("robl");
        let roblo = turns.ask("roblo");
        assert_eq!(turns.hear(robl, "robl", lines(&[])), None, "an empty one waits for the last");
        assert_eq!(turns.hear(roblo, "roblo", lines(&[])), Some(Heard::Lines(Vec::new())), "which says so if there is nothing");

        // Letters were deleted, and then all of it was replaced.
        let (long, short) = (turns.ask("roblox st"), turns.ask("roblox"));
        assert!(turns.hear(long, "roblox st", lines(&["roblox studio"])).is_some());
        assert!(turns.hear(short, "roblox", lines(&["roblox"])).is_some());
        let (before, after) = (turns.ask("roblox g"), turns.ask("y"));
        assert_eq!(turns.hear(before, "roblox g", lines(&["roblox gift"])), None, "about something else");
        assert!(turns.hear(after, "y", lines(&["youtube"])).is_some());

        let last = turns.ask("yo");
        turns.forget();
        assert_eq!(turns.hear(last, "yo", lines(&["youtube"])), None, "the field closed meanwhile");
    }

    #[test]
    fn what_was_typed_is_not_among_the_suggestions_again() {
        let answer: Vec<String> = std::iter::once("Fala".to_string()).chain((0..12).map(|n| format!("fala {n}"))).collect();
        let answer: Vec<&str> = answer.iter().map(String::as_str).collect();
        let none = Library::default();
        let l = lines("fala", false, &engine(&answer), &known(&none));
        assert_eq!(l.iter().filter(|x| x.target.eq_ignore_ascii_case("fala")).count(), 1);
        assert_eq!(l.len(), SEARCHES_ALONE);
        let mut lib = Library::default();
        lib.record_visit("https://fala.example/um", "Um", NOW);
        let l = lines("fala", false, &engine(&answer), &known(&lib));
        assert_eq!(l.iter().filter(|x| x.group == Group::Engine).count(), SEARCHES_WITH_PAGES, "fewer with pages of one's own");
    }

    #[test]
    fn a_search_says_what_it_is_of_or_when_it_was_made() {
        let mut lib = Library::default();
        lib.record_visit(&SearchEngine::Google.search_url("Einstein Serie"), "einstein serie - Google", NOW - DAY * 8);
        let mut answer = engine(&["einstein", "einstein serie", "einstein hospital"]);
        answer[0].about = "Physicist".into();
        answer[0].picture = Some("https://a.gstatic.com/1".into());
        let l = lines("einstein", false, &answer, &known(&lib));
        assert_eq!((l[0].under.as_str(), l[0].again), ("Physicist", false));
        assert_eq!(l[0].picture, answer[0].picture);
        assert_eq!((l[1].under.as_str(), l[1].again), ("1 week ago", true));
        assert_eq!((l[2].under.as_str(), l[2].again), ("", false));
        // With Sonari's own suggestions off, nothing is told of what was searched for.
        let l = lines("einstein", false, &answer, &Known { ours: false, ..known(&lib) });
        assert!(l.iter().all(|x| !x.again && x.group == Group::Engine));
    }

    /// The list came up under the mouse, and Return opened the line there and not what was typed.
    #[test]
    fn return_opens_what_was_typed_until_the_mouse_moves_over_the_list() {
        let l = listed("git", &["git commands", "github copilot"]);
        let geom = geometry(RectF::new(300.0, 10.0, 500.0, 30.0), 1200.0, 1.0, &l);
        let on = |n: usize| (geom.rows[n].center_x(), geom.rows[n].center_y());
        // The window is somewhere on the screen, and its places with it.
        let screen = |(x, y): (f32, f32)| (x as i32 - 1366, y as i32 + 40);
        let reach = 4.0;
        let mut pointer = PointerRest::default();
        assert!(pointer.told(screen(on(2)), reach));

        // Typed: the list opens under it, and Windows tells the same place, more than once.
        pointer.rest(screen(on(2)));
        let mut chosen = None;
        for _ in 0..3 {
            pointer.told(screen(on(2)), reach);
            chosen = geom.pointed(on(2), &pointer, chosen);
            assert_eq!(chosen, None);
        }
        // A click opens the line it lies on all the same.
        assert_eq!(geom.row_at(on(2).0, on(2).1), Some(2));

        // Really moved, it chooses; off the lines, the last one stays.
        pointer.told(screen(on(3)), reach);
        chosen = geom.pointed(on(3), &pointer, chosen);
        assert_eq!(chosen, Some(3));
        pointer.told(screen((geom.panel.x + 1.0, on(3).1)), reach);
        assert_eq!(geom.pointed((geom.panel.x + 1.0, on(3).1), &pointer, chosen), Some(3));

        // Typed again, it is the keyboard's: the mouse lies there until it moves once more.
        pointer.rest(screen(on(3)));
        pointer.told(screen(on(3)), reach);
        assert_eq!(geom.pointed(on(3), &pointer, None), None);
        // The arrows' line is not taken back either.
        assert_eq!(geom.pointed(on(3), &pointer, Some(1)), Some(1));
        pointer.told(screen(on(4)), reach);
        assert_eq!(geom.pointed(on(4), &pointer, Some(1)), Some(4));
    }

    #[test]
    fn the_line_enter_opens_is_lit_before_one_is_chosen() {
        let l = listed("git", &[]);
        assert_eq!(first(&l, true, false), Some(0), "the Top Hit the field was completed with");
        assert_eq!(first(&l, false, false), None, "it was refused: the field says what Enter does");
        let words = listed("sun and moon", &[]);
        assert_eq!(first(&words, false, false).map(|n| words[n].target.as_str()), Some("sun and moon"));
        let address = lines("example.com", true, &[], &known(&Library::default()));
        assert_eq!(first(&address, false, true), None, "an address is gone to, not searched for");
        assert_eq!(first(&[], true, false), None);
    }

    /// After `git` and a space the address stayed in the field.
    #[test]
    fn a_space_takes_the_address_out_of_the_field() {
        assert_eq!(listed("git", &[])[0].group, Group::TopHit);
        let l = listed("git ", &[]);
        assert_eq!((l[0].group, l[0].target.as_str()), (Group::Engine, "git"));
        assert!(l.iter().any(|x| x.target == "https://github.com"), "it is offered all the same");
    }

    #[test]
    fn without_sonari_suggestions_only_searches_are_listed() {
        let lib = library();
        let l = lines("git", false, &[], &Known { ours: false, ..known(&lib) });
        assert!(l.iter().all(|x| x.kind == SuggestionKind::Search));
        assert!(listed("  ", &[]).is_empty());
    }

    #[test]
    fn what_was_visited_and_searched_for_is_kept_to_oneself() {
        let mut lib = library();
        lib.record_visit(&SearchEngine::Google.search_url("git commands"), "git commands - Google", NOW - DAY);
        let told = lines("git", false, &engine(&["git commands"]), &known(&lib));
        assert!(told.iter().any(|x| x.again) && told.iter().any(|x| x.kind == SuggestionKind::History));
        let kept = lines("git", false, &engine(&["git commands"]), &Known { visited: false, ..known(&lib) });
        assert!(kept.iter().all(|x| !x.again && x.kind != SuggestionKind::History && x.under != "1 day ago"));
        assert!(kept.iter().any(|x| x.target == "https://github.com"), "a favorite is one's own word");
        assert!(kept.iter().any(|x| x.target == "git commands"), "and the engine's are nobody's");
    }

    #[test]
    fn the_field_says_what_enter_opens() {
        let l = listed("git", &["git commands", "learn git"]);
        let page = l.iter().find(|x| x.target == "https://gitlab.com/explore").expect("a page");
        let with = "- Google";
        let say = |chosen: Option<&Line>, top| said("git", chosen, top, false, with);
        let of = |whole, rest: &str, after: &str, page: Option<&str>| Said { whole, rest: rest.into(), after: after.into(), page: page.map(str::to_string) };
        assert_eq!(say(None, None), of(false, "", with, None));
        assert_eq!(say(None, Some((&l[0], "hub.com"))), of(false, "hub.com", "GitHub", Some("https://github.com")));
        assert_eq!(say(Some(&l[2]), None), of(false, " commands", with, None));
        assert_eq!(say(Some(&l[3]), None), of(true, "learn git", with, None), "it starts otherwise");
        assert_eq!(say(Some(page), None), of(false, "lab.com/explore", "Explore GitLab", Some("https://gitlab.com/explore")));
        assert_eq!(said("explore", Some(page), None, false, with), of(false, " GitLab", "gitlab.com/explore", Some("https://gitlab.com/explore")));
        assert_eq!(said("example.org", None, None, true, with), of(false, "", "", Some("example.org")));
        let site = Line::new(Group::Site, SuggestionKind::Address, "Search GitHub for \u{201c}sun\u{201d}", "https://github.com/search?q=sun");
        assert_eq!(said("github sun", Some(&site), None, false, with), of(false, "", &site.title, Some(&site.target)));
    }

    #[test]
    fn a_photograph_is_cut_square_and_a_drawing_is_kept_whole() {
        let picture = IconBitmap::new(4, 2, vec![0xFF_000001, 0xFF_000002, 0xFF_000003, 0xFF_000004, 0xFF_000005, 0xFF_000006, 0xFF_000007, 0]);
        let cut = square(&picture, true);
        assert_eq!((cut.width, cut.height, cut.bgra_premul.clone()), (2, 2, vec![0xFF_000002, 0xFF_000003, 0xFF_000006, 0xFF_000007]));
        let whole = square(&picture, false);
        assert_eq!((whole.width, whole.height), (4, 4));
        assert_eq!(whole.bgra_premul[..4], [0xFF_FFFFFF; 4]);
        assert_eq!(whole.bgra_premul[4..8], picture.bgra_premul[..4]);
        assert_eq!(whole.bgra_premul[11], 0xFF_FFFFFF, "what is clear is white");
    }

    #[test]
    fn a_low_window_has_fewer_searches_and_its_pages() {
        let answer: Vec<String> = (0..9).map(|n| format!("git {n}")).collect();
        let answer: Vec<&str> = answer.iter().map(String::as_str).collect();
        let all = listed("git", &answer);
        let field = RectF::new(100.0, 8.0, 500.0, 36.0);
        for height in [1000.0, 420.0, 300.0, 200.0, 90.0] {
            for s in [1.0, 1.5, 2.0] {
                let mut l = all.clone();
                fit(&mut l, field, (900.0, height), s);
                assert!(l.len() == 1 || geometry(field, 900.0, s, &l).panel.bottom() <= height - EDGE * s);
                assert_eq!(l[0], all[0]);
                if height == 1000.0 && s == 1.0 {
                    assert_eq!(l, all);
                }
                if height == 420.0 && s == 1.0 {
                    assert_eq!(l.last(), all.last(), "the pages stay");
                }
            }
        }
    }

    /// Draws the list in light and dark at 1x and 2x for a look:
    /// `MAKO_SETTINGS_SNAPSHOT_DIR=<dir> cargo test -p platform-windows sonari_suggestions_snapshot -- --ignored`
    #[test]
    #[ignore]
    fn sonari_suggestions_snapshot() {
        use crate::finder_fonts::Win32FontSource;
        use shell_ports::FontSourcePort;
        let dir = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let mut lib = Library::default();
        lib.toggle_favorite("https://www.falapessoal.com.br", "Fala Pessoal");
        lib.record_visit("https://blog.example/fala", "Como falar em p\u{fa}blico", NOW - DAY * 2);
        let mut answer = engine(&["fala", "fala pessoal significado", "fala pessoal podcast", "fala pessoal meme"]);
        answer[2].about = "Programa de TV".into();
        answer[2].picture = Some("photo".into());
        let photo: Pictures = [("photo".to_string(), Some(IconBitmap::new(2, 2, vec![0xFF_406080, 0xFF_E0A040, 0xFF_204060, 0xFF_60A060])))].into_iter().collect();
        let strings = sonari_strings_in(Language::PtBr);
        let typed = lines("fala", false, &answer, &Known { strings, ..known(&lib) });
        let looks = [(false, 1.0), (true, 1.0), (false, 2.0), (true, 2.0)];
        for (l, (dark, scale)) in looks.iter().map(|&look| (&typed, look)) {
            let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
            let field = RectF::new(20.0 * scale, 10.0 * scale, 560.0 * scale, 32.0 * scale);
            let g = geometry(field, 640.0 * scale, scale, l);
            let (w, h) = (g.canvas.width as usize, g.canvas.height as usize);
            let mut px = vec![0u32; w * h];
            let palette = super::super::glass_layer::inks(super::super::material::dress(Palette::from_appearance(&shell_core::Appearance::default(), dark)));
            let look = Look { typed: "fala", lit: first(l, true, false), engine: "Google", strings, icons: &Default::default(), pictures: &photo, palette: &palette, scale };
            scene.draw_suggestions(&mut px, &g, l, &look);
            let glass = super::super::glass::panel_glass(g.panel, g.canvas, super::super::start_card::RADIUS * scale);
            let rgb = super::super::glass_layer::picture(&px, (w, h), glass, dark, scale);
            let name = format!("sonari-suggestions-{}-{}x.png", if dark { "dark" } else { "light" }, scale);
            std::fs::write(dir.join(name), crate::test_png::encode_png(w as u32, h as u32, &rgb)).unwrap();
        }
    }

    /// The card is 164 wider than the field and 8 under it, its first plate 8 further in, and the
    /// plates are 40 apart, with 36 for a heading between two sections.
    #[test]
    fn the_lines_go_where_safari_has_them() {
        let l = listed("git", &["git 1", "git 2", "git 3", "git 4", "git 5", "git 6"]);
        assert_eq!(l.len(), 9);
        let g = geometry(RectF::new(428.0, 46.0, 514.0, 36.0), 1366.0, 1.0, &l);
        assert_eq!((g.panel.y, g.panel.bottom(), g.panel.width), (90.0, 538.0, 678.0));
        let tops: Vec<f32> = g.rows.iter().map(|r| r.y).collect();
        assert_eq!(tops, [98.0, 174.0, 214.0, 254.0, 294.0, 334.0, 374.0, 450.0, 490.0]);
        assert_eq!(g.headings.len(), 2, "the Top Hit has none");
        // With no Top Hit the first heading is at the top.
        let g = geometry(RectF::new(428.0, 46.0, 514.0, 36.0), 1366.0, 1.0, &l[1..]);
        assert_eq!(g.rows[0].y, 123.0);
        assert!(g.canvas.x < g.panel.x && g.canvas.right() > g.panel.right(), "room for the shadow");
        let r = g.rows[1];
        assert_eq!(g.row_at(r.center_x(), r.center_y()), Some(1));
        let narrow = geometry(RectF::new(10.0, 10.0, 200.0, 32.0), 500.0, 1.0, &l);
        assert!(narrow.panel.x >= 8.0 && narrow.panel.right() <= 492.0);
        assert_eq!(narrow.panel.width, 400.0, "no narrower than this, though the field is");
    }

    #[test]
    fn the_list_before_waits_for_the_engine_no_longer_than_safaris() {
        let now = Instant::now();
        let kept = Held::new(now, "rec", Some(1));
        assert!(!kept.is_over(now) && !kept.is_over(now + Duration::from_millis(249)));
        assert!(kept.is_over(now + Duration::from_millis(250)));
        assert_eq!((kept.typed.as_str(), kept.first), ("rec", Some(1)));
    }
}
