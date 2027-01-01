//! Safari's sections: the Start Page nobody made a page of widgets of, section under section, with
//! nothing round them; and each of them as a widget on a page of the user's, where it is drawn the
//! same. The sizes are the ones Safari 27.2 is built with, in its points.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::with_alpha;
use mako_ui::cupertino as cup;
use mako_ui::geom::RectF;
use mako_ui::text::{FontFace, TextEngine};
use shell_core::sonari::privacy::Summary;
use shell_core::sonari::settings::site_key;
use shell_core::sonari::start::{Kind, Shows, WidgetId};
use shell_core::sonari::start::sections::StartSection;
use shell_core::{IconBitmap, SonariStrings};
use shell_ports::FontSourcePort;

use super::draw::{Along, Ink, PageLook, scroll_mark};
use super::{Item, Panel, Spot, StartData, StartGeom, View};
use crate::finder_fonts::Win32FontSource;
use crate::sonari::icon_ground::{self, Made, made};
use crate::sonari::pages::{Entry, PageHit, Section, monogram};
use crate::sonari::dialog::wrap;
use crate::sonari::scene::Scene;
use crate::sonari::shortcuts::told;
use crate::sonari::{Command, marks, privacy_sheet, touch_icons};

/// Over the first section and under the last, and between two.
const TOP: f32 = 64.0;
const FOOT: f32 = 80.0;
const APART: f32 = 37.0;
/// The line of a section's title, and with what is under it.
const TITLE: f32 = 26.0;
const HEAD: f32 = 42.0;
/// A favorite: its icon, all of it with its name, and between two lines of them.
const ICON: f32 = 72.0;
const TILE: f32 = 119.0;
const TILES_APART: f32 = 12.0;
/// A suggestion, a page to read and a closed tab, how tall; and between two of any.
const SUGGESTION: f32 = 180.0;
const TO_READ: f32 = 112.0;
const CLOSED: f32 = 40.0;
const CARDS_APART: f32 = 8.0;
/// The report's card: as wide as this or less, its figures go under its words and not beside them.
const NARROW: f32 = 600.0;
/// From its edges to what is in it, and to its words; its shield, how far down and how large, and the
/// lines of its words.
const REPORT_IN: f32 = 20.0;
const WORDS_IN: f32 = 40.0;
const SHIELD: (f32, f32, f32) = (40.0, 41.0, 50.0);
const WORDS: f32 = 21.0;
const SMALL: f32 = 16.0;
/// The boxes with its figures: between two, from an edge to what is in one, from what it counts to
/// the figure, and a line of that.
const BOXES_APART: f32 = 15.0;
const BOX_IN: (f32, f32) = (20.0, 15.0);
const BOX_GAP: f32 = 8.0;
const FIGURE: f32 = 25.0;
const BOX_CORNER: f32 = 10.0;
const CORNER: f32 = 20.0;
/// The Edit button: at least so large, and so far from the page's edges.
const EDIT: (f32, f32) = (54.0, 26.0);
const EDIT_IN: f32 = 20.0;
/// How long the words at the right of a title take to come and to go, and the sections to their places.
const LINKS: f32 = 0.25;
const MOVES: f32 = 0.25;
/// Under a site with no icon at all.
const NO_ICON: u32 = 0xFF_9395A1;

/// A section of the page, besides the pages in it.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::sonari) struct SectionView {
    pub of: StartSection,
    /// It shows all it has.
    pub whole: bool,
    /// What the words at the right of its title do, the first at the end, and how wide they are.
    pub links: Vec<(PageHit, f32)>,
    pub report: Option<Report>,
}

/// What the Privacy Report says in short: what Sonari does, and its figures once a tracker was met.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::sonari) struct Report {
    pub(super) told: &'static str,
    /// What each counts, and what it is.
    pub(super) figures: Option<[(&'static str, String); 3]>,
}

impl Report {
    pub fn new(summary: &Summary, t: &SonariStrings) -> Self {
        let figures = (summary.trackers > 0).then(|| privacy_sheet::figures(summary, t));
        Self { told: if figures.is_some() { t.privacy_intro } else { t.privacy_most_none }, figures }
    }
}

/// The words of a report in their lines. Its places are in DIPs, from the card's corner.
struct ReportSet {
    told: Vec<String>,
    /// Where the words that open all of it are.
    more: f32,
    /// Its figures' boxes, and the lines in each: of what it counts, and of the figure.
    boxes: Vec<(RectF, Vec<String>, Vec<String>)>,
    /// Where the days they are of are.
    days: (f32, f32),
    tall: f32,
}

/// The report set last, and what it was set for.
struct Kept {
    report: Report,
    wide: f32,
    s: f32,
    set: Rc<ReportSet>,
}

/// `report` set in a card `wide` DIPs across, at scale `s`. The page is laid out where nothing is
/// drawn, and again at every step of a scroll: its letters are only measured, and once.
fn report_set(report: &Report, wide: f32, s: f32) -> Rc<ReportSet> {
    thread_local! {
        static LETTERS: RefCell<TextEngine> = RefCell::new(TextEngine::from_system_fonts(&Win32FontSource.load_ui_fonts()));
        static LAST: RefCell<Option<Kept>> = const { RefCell::new(None) };
    }
    LAST.with_borrow_mut(|last| {
        if let Some(kept) = last.as_ref().filter(|k| k.wide == wide && k.s == s && k.report == *report) {
            return kept.set.clone();
        }
        let set = Rc::new(LETTERS.with_borrow_mut(|text| set_report(text, report, wide, s)));
        *last = Some(Kept { report: report.clone(), wide, s, set: set.clone() });
        set
    })
}

fn set_report(text: &mut TextEngine, report: &Report, wide: f32, s: f32) -> ReportSet {
    let mut lines = |words: &str, room: f32, face: FontFace, size: f32| {
        wrap(words, room * s, 4, &mut |words| text.measure_width(words, face, (size * s).round()))
    };
    let narrow = wide <= NARROW;
    let beside = report.figures.is_some() && !narrow;
    let half = if beside { (wide - CARDS_APART) * 0.5 } else { wide };
    let told = lines(report.told, half - WORDS_IN * 2.0, FontFace::Regular, 17.0);
    let under_words = SHIELD.0 + SHIELD.2 + WORDS_IN + WORDS * told.len() as f32 + REPORT_IN;
    let mut set = ReportSet { told, more: under_words, boxes: Vec::new(), days: (0.0, 0.0), tall: under_words + SMALL + REPORT_IN };
    let Some(figures) = &report.figures else {
        return set;
    };
    let (left, top) = if beside { (half + CARDS_APART, 0.0) } else { (REPORT_IN, under_words + SMALL) };
    let room = wide - REPORT_IN - left;
    let small = (room - BOXES_APART) * 0.5;
    let mut made = |n: usize, wide: f32| {
        let (label, figure) = &figures[n];
        let room = wide - BOX_IN.0 * 2.0;
        let (label, figure) = (lines(label, room, FontFace::Regular, 13.0), lines(figure, room, FontFace::Semibold, 21.0));
        let tall = BOX_IN.1 * 2.0 + SMALL * label.len() as f32 + BOX_GAP + FIGURE * figure.len() as f32;
        (tall, label, figure)
    };
    set.days = (left + BOX_IN.0, top + REPORT_IN);
    let mut y = set.days.1 + SMALL + BOX_GAP;
    // The first two are as tall as the taller of them.
    let (first, second, most) = (made(0, small), made(1, small), made(2, room));
    let tall = first.0.max(second.0);
    set.boxes.push((RectF::new(left, y, small, tall), first.1, first.2));
    set.boxes.push((RectF::new(left + small + BOXES_APART, y, small, tall), second.1, second.2));
    y += tall + BOXES_APART;
    set.boxes.push((RectF::new(left, y, room, most.0), most.1, most.2));
    set.tall = (y + most.0 + REPORT_IN).max(if beside { set.tall } else { 0.0 });
    if beside {
        set.more = set.tall - REPORT_IN - SMALL;
    }
    set
}

/// The section of pages that `of` is; the report has none.
pub(in crate::sonari) const fn pages_of(of: StartSection) -> Option<Section> {
    match of {
        StartSection::Favorites => Some(Section::Favorites),
        StartSection::Suggestions => Some(Section::Frequent),
        StartSection::Reading => Some(Section::Reading),
        StartSection::Closed => Some(Section::Closed),
        StartSection::Privacy => None,
    }
}

/// Its number among the items of the page, always the same.
pub(in crate::sonari) fn id_of(of: StartSection) -> WidgetId {
    place(of) as WidgetId + 1
}

/// What it would be among the widgets.
pub(in crate::sonari) const fn kind_of(of: StartSection) -> Kind {
    match of {
        StartSection::Favorites => Kind::Favorites,
        StartSection::Suggestions => Kind::Frequent,
        StartSection::Reading => Kind::Reading,
        StartSection::Closed => Kind::Closed,
        StartSection::Privacy => Kind::Privacy,
    }
}

/// The section a widget of `kind` is, when it is one.
pub(in crate::sonari) fn of_kind(kind: Kind) -> Option<StartSection> {
    StartSection::ALL.into_iter().find(|&of| kind_of(of) == kind)
}

pub(in crate::sonari) fn name_of(of: StartSection, t: &SonariStrings) -> &'static str {
    match of {
        StartSection::Favorites => t.start_favorites,
        StartSection::Suggestions => t.start_suggestions,
        StartSection::Privacy => t.privacy_report,
        StartSection::Reading => t.start_reading_list,
        StartSection::Closed => t.start_recently_closed,
    }
}

/// How wide small words are, in DIPs and near enough to be pressed.
pub(in crate::sonari) fn words_wide(words: &str) -> f32 {
    let wide = |c: char| match c {
        'i' | 'j' | 'l' | 'I' | '.' | ',' | '\'' | '\u{2019}' => 3.4,
        ' ' | 'f' | 'r' | 't' => 4.6,
        'm' | 'w' | 'M' | 'W' => 11.0,
        c if c.is_uppercase() => 8.8,
        _ => 7.2,
    };
    words.chars().map(wide).sum()
}

/// How the page is parted at a width: how wide what is on it is, and how many go in a line.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Columns {
    width: f32,
    tiles: usize,
    cards: usize,
    card: f32,
    lines: usize,
    line: f32,
}

/// Safari's three widths.
const WIDEST: Columns = Columns { width: 1096.0, tiles: 12, cards: 6, card: 176.0, lines: 3, line: 360.0 };
const MIDDLE: Columns = Columns { width: 728.0, tiles: 8, cards: 4, card: 176.0, lines: 2, line: 360.0 };
const SMALLEST: Columns = Columns { width: 492.0, tiles: 6, cards: 3, card: 160.0, lines: 2, line: 242.0 };

/// The first of Safari's that has the room it asks for in `page` DIPs. The widest is only for a
/// page with a line to fill it.
fn columns(page: f32, data: &StartData) -> Columns {
    let fills = data.favorites.len() >= 12 || data.frequent.len() >= 6 || data.reading.len() >= 3 || data.closed.len() >= 3;
    if page >= WIDEST.width + 240.0 && fills {
        WIDEST
    } else if page >= MIDDLE.width + 112.0 {
        MIDDLE
    } else if page >= SMALLEST.width + 32.0 {
        SMALLEST
    } else {
        narrow((page - 32.0).max(ICON * 3.0 + TILES_APART * 2.0))
    }
}

/// On a page narrower than the smallest of those.
fn narrow(width: f32) -> Columns {
    Columns { width, tiles: 3, cards: 2, card: (width - CARDS_APART) * 0.5, lines: 1, line: width }
}

/// How a section that is a widget is parted, `width` DIPs across: as on Safari's page where it is as
/// wide as there, and with as much in a line as fits at about those sizes where it is not.
fn columns_in(width: f32) -> Columns {
    // The width of a widget is in whole DIPs, and those are not whole pixels at every scale.
    if let Some(same) = [WIDEST, MIDDLE, SMALLEST].into_iter().find(|fit| (fit.width - width).abs() < 1.5) {
        return same;
    }
    let fit = |wide: f32, apart: f32| (((width + apart) / (wide + apart)) as usize).max(1);
    let shared = |count: usize| (width + CARDS_APART) / count as f32 - CARDS_APART;
    if width < ICON * 3.0 + TILES_APART * 2.0 {
        return Columns { width, tiles: fit(ICON, TILES_APART), cards: 1, card: width, lines: 1, line: width };
    }
    if width < SMALLEST.width {
        return narrow(width);
    }
    let (cards, lines) = (fit(SMALLEST.card, CARDS_APART).max(3), if width < 1000.0 { 2 } else { fit(292.0, CARDS_APART) });
    Columns { width, tiles: fit(ICON, 21.0).max(6), cards, card: shared(cards), lines, line: shared(lines) }
}

/// The lines of what a section has.
#[derive(Clone, Copy, Debug)]
struct Grid {
    cell: (f32, f32),
    across: usize,
    /// From one to the next, along a line and down, in pixels.
    step: (f32, f32),
    /// How many there are before all are asked for.
    few: usize,
}

/// The favorites' tiles as they were chosen to be: how wide, how tall, and how many go in a line of
/// `fit`, as far from each other as there.
fn tiles(fit: &Columns, shows: &Shows) -> (f32, f32, usize) {
    let icon = (ICON * shows.icons.icons()).round();
    let tall = if shows.nameless { icon } else { TILE - ICON + icon };
    let apart = if fit.tiles > 1 { (fit.width - ICON * fit.tiles as f32) / (fit.tiles - 1) as f32 } else { TILES_APART };
    let across = if icon == ICON { fit.tiles } else { (((fit.width + apart) / (icon + apart) + 0.01) as usize).max(1) };
    (icon, tall, across)
}

fn grid(of: StartSection, fit: &Columns, shows: &Shows, s: f32) -> Option<Grid> {
    let px = |dips: f32| (dips * s).round();
    let made = |wide: f32, tall: f32, across: usize, gap: Option<f32>, down: f32, rows: usize| {
        // The first and the last of a line touch the edges.
        let shared = (fit.width - wide * across as f32) / (across.max(2) - 1) as f32;
        Grid { cell: (px(wide), px(tall)), across, step: ((wide + gap.unwrap_or(shared)) * s, px(tall + down)), few: across * rows }
    };
    match of {
        StartSection::Favorites => {
            let (wide, tall, across) = tiles(fit, shows);
            Some(made(wide, tall, across, None, TILES_APART, 2))
        }
        StartSection::Suggestions => Some(made(fit.card, SUGGESTION, fit.cards, Some(CARDS_APART), CARDS_APART, 2)),
        StartSection::Reading => Some(made(fit.line, TO_READ, fit.lines, Some(CARDS_APART), CARDS_APART, 3)),
        StartSection::Closed => Some(made(fit.line, CLOSED, fit.lines, Some(CARDS_APART), CARDS_APART, 3)),
        StartSection::Privacy => None,
    }
}

impl Grid {
    fn shown(&self, count: usize, whole: bool) -> usize {
        if whole { count } else { count.min(self.few) }
    }

    fn tall(&self, shown: usize) -> f32 {
        let rows = shown.div_ceil(self.across).max(1);
        self.step.1 * (rows - 1) as f32 + self.cell.1
    }

    fn at(&self, n: usize, left: f32, top: f32) -> RectF {
        let (x, y) = (left + (self.step.0 * (n % self.across) as f32).round(), top + self.step.1 * (n / self.across) as f32);
        RectF::new(x, y, self.cell.0, self.cell.1)
    }
}

/// Where the Edit button is on a page of `area`, the word on it `word` DIPs wide.
pub(super) fn edit_button(area: RectF, word: f32, s: f32) -> RectF {
    let px = |dips: f32| (dips * s).round();
    let (wide, tall, edge) = (px(EDIT.0.max(word + 28.0)), px(EDIT.1), px(EDIT_IN));
    RectF::new((area.right() - edge - wide).round(), (area.bottom() - edge - tall).round(), wide, tall)
}

/// How many pages a section has.
fn count_of(of: StartSection, data: &StartData) -> usize {
    pages_of(of).map_or(0, |section| data.section(section).len())
}

/// How tall a section is, all it shows on it, in whole pixels; its title over it where it has one.
fn tall_of(view: &SectionView, item: &Item, data: &StartData, fit: &Columns, s: f32) -> f32 {
    let px = |dips: f32| (dips * s).round();
    let tall = match (grid(view.of, fit, &item.shows, s), &view.report) {
        (Some(grid), _) => grid.tall(grid.shown(item.shows.of(count_of(view.of, data)), view.whole)),
        (None, Some(report)) => px(report_set(report, (px(fit.width) / s).round(), s).tall),
        (None, None) => 0.0,
    };
    tall + if item.title { px(HEAD) } else { 0.0 }
}

/// How tall a widget that is a section is, `width` DIPs across, in DIPs.
pub(super) fn own_height(view: &SectionView, item: &Item, data: &StartData, width: i32, s: f32) -> i32 {
    (tall_of(view, item, data, &columns_in(width as f32), s) / s - 0.01).ceil() as i32
}

/// Lays the sections of `data` out on `area`: in its middle while they fit there, else from its top.
pub(super) fn lay_out(geom: &mut StartGeom, area: RectF, s: f32, data: &StartData) {
    let px = |dips: f32| (dips * s).round();
    let fit = columns(area.width / s, data);
    let width = px(fit.width);
    let sections = || data.items.iter().filter_map(|item| if let View::Section(view) = &item.view { Some((item, view)) } else { None });
    let talls: Vec<f32> = sections().map(|(item, view)| tall_of(view, item, data, &fit, s)).collect();
    let all = talls.iter().sum::<f32>() + px(APART) * talls.len().saturating_sub(1) as f32;
    let left = (area.x + (area.width - width) * 0.5).round();
    // Never nearer to the top than with more on it: nothing jumps as the window grows.
    let top = ((area.height - all) * 0.5).round().max(px(TOP));
    let mut y = (area.y + top).round();
    for (n, ((item, view), tall)) in sections().zip(talls).enumerate() {
        let rect = RectF::new(left, y, width, tall);
        y += tall + px(APART);
        geom.panels.push(Panel { id: item.id, rect, radius: px(CORNER), inside: rect, over: 0.0 });
        lay(geom, n, item, view, data, &fit, s);
    }
    // What fits does not scroll.
    geom.height = if top > px(TOP) { area.height } else { all + px(TOP) + px(FOOT) };
}

/// Puts on panel `n`, where it is already, section `view` as a widget of the user's.
pub(super) fn lay_widget(geom: &mut StartGeom, n: usize, item: &Item, view: &SectionView, data: &StartData, s: f32) {
    let fit = columns_in(geom.panels[n].rect.width / s);
    lay(geom, n, item, view, data, &fit, s);
}

/// Puts on panel `n` what section `view` shows and what is pressed on it. One made lower than what it
/// shows has that scroll under its title.
fn lay(geom: &mut StartGeom, n: usize, item: &Item, view: &SectionView, data: &StartData, fit: &Columns, s: f32) {
    let px = |dips: f32| (dips * s).round();
    let rect = geom.panels[n].rect;
    let head = if item.title { px(HEAD) } else { 0.0 };
    let (grid, count) = (grid(view.of, fit, &item.shows, s), item.shows.of(count_of(view.of, data)));
    // A height in whole DIPs is a pixel off at some scales.
    let over = Some(tall_of(view, item, data, fit, s) - rect.height).filter(|over| *over > s + 1.0).unwrap_or(0.0);
    if over > 0.0 {
        let panel = &mut geom.panels[n];
        (panel.over, panel.inside) = (over, RectF::new(rect.x, rect.y + head, rect.width, (rect.height - head).max(0.0)));
    }
    let mut put = |hit: PageHit, rect: RectF| geom.spots.push(Spot { hit, rect, panel: n });
    put(PageHit::StartSection(view.of), rect);
    let mut right = rect.right();
    for &(hit, wide) in view.links.iter().filter(|_| item.title) {
        let more = matches!(hit, PageHit::StartMore(_));
        if more && grid.is_none_or(|g| count <= g.few) {
            continue;
        }
        // With its mark.
        let wide = px(wide + 18.0);
        right -= wide;
        put(hit, RectF::new(right, rect.y, wide, px(TITLE)));
        right -= px(16.0);
    }
    let first = rect.y + head - (item.scroll * s).round().clamp(0.0, over);
    match (grid, pages_of(view.of)) {
        (Some(grid), Some(section)) => {
            for at in 0..grid.shown(count, view.whole) {
                put(PageHit::Start(section, at), grid.at(at, rect.x, first));
            }
        }
        _ => put(PageHit::StartReport, RectF::new(rect.x, first, rect.width, (rect.height - head + over).max(0.0))),
    }
}

/// Whether `hit` is the section itself or the words over it, which do not scroll with what it shows.
pub(super) fn is_over(hit: PageHit) -> bool {
    matches!(hit, PageHit::StartSection(_)) || is_link(hit)
}

/// How much is seen of the words at the right of each section's title: they come with the pointer.
#[derive(Default)]
pub(in crate::sonari) struct Links([f32; 5]);

/// The place of `of` among the sections.
fn place(of: StartSection) -> usize {
    StartSection::ALL.iter().position(|s| *s == of).unwrap_or_default()
}

impl Links {
    /// Where each goes with the pointer `over` a section; with motion `still` they are there all the
    /// time, as Safari has them then.
    fn to(over: Option<StartSection>, still: bool) -> [f32; 5] {
        std::array::from_fn(|n| f32::from(u8::from(still || over.is_some_and(|of| place(of) == n))))
    }

    pub(in crate::sonari) fn moving(&self, over: Option<StartSection>, still: bool) -> bool {
        self.0 != Self::to(over, still)
    }

    pub(in crate::sonari) fn step(&mut self, dt: f32, over: Option<StartSection>, still: bool) {
        let by = if still { 1.0 } else { dt / LINKS };
        for (now, to) in self.0.iter_mut().zip(Self::to(over, still)) {
            *now = if to > *now { (*now + by).min(to) } else { (*now - by).max(to) };
        }
    }

    pub(in crate::sonari) fn shown(&self) -> [f32; 5] {
        self.0.map(eased)
    }
}

fn eased(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// The sections on their way from where they were, once one was moved, shown, hidden or opened; and
/// the favorites' tiles, once they are in another order.
pub(in crate::sonari) struct Moves {
    from: Vec<(WidgetId, f32, f32)>,
    /// By their widget and by what they are: the same one may be on two.
    tiles: Vec<((WidgetId, u64), f32, f32)>,
    since: Instant,
}

impl Moves {
    /// From where they are in `geom`, which shows `data`.
    pub(in crate::sonari) fn from(data: &StartData, geom: &StartGeom) -> Self {
        let tiles = geom.spots.iter().filter_map(|spot| Some((tile_of(data, spot)?, spot.rect.x, spot.rect.y)));
        Self { from: geom.panels.iter().map(|p| (p.id, p.rect.y, p.rect.height)).collect(), tiles: tiles.collect(), since: Instant::now() }
    }

    pub(in crate::sonari) fn over(&self, now: Instant) -> bool {
        now.duration_since(self.since).as_secs_f32() >= MOVES
    }

    /// Puts what goes to `geom` where it is at `now`: what is new in a section comes out from under
    /// its last line, and a new section from its own title.
    pub(in crate::sonari) fn put(&self, geom: &mut StartGeom, data: &StartData, now: Instant) {
        let left = 1.0 - eased((now.duration_since(self.since).as_secs_f32() / MOVES).min(1.0));
        for (n, panel) in geom.panels.iter_mut().enumerate() {
            let (y, tall) = self.from.iter().find(|f| f.0 == panel.id).map_or((panel.rect.y, 0.0), |f| (f.1, f.2));
            let by = ((y - panel.rect.y) * left).round();
            if (y, tall) != (panel.rect.y, panel.rect.height) {
                panel.rect.y += by;
                panel.rect.height = (panel.rect.height + (tall - panel.rect.height) * left).round().max(0.0);
                panel.inside = panel.rect;
            }
            for spot in geom.spots.iter_mut().filter(|spot| spot.panel == n) {
                let was = tile_of(data, spot).and_then(|id| self.tiles.iter().find(|tile| tile.0 == id));
                match was {
                    Some(&(_, x, y)) => {
                        spot.rect.x += ((x - spot.rect.x) * left).round();
                        spot.rect.y += ((y - spot.rect.y) * left).round();
                    }
                    None => spot.rect.y += by,
                }
            }
        }
    }
}

/// The favorite whose tile `spot` is, and the widget it is on.
fn tile_of(data: &StartData, spot: &Spot) -> Option<(WidgetId, u64)> {
    let item = data.items.get(spot.panel)?;
    Some((item.id, data.favorite_at(item, spot.hit)?.favorite)).filter(|(_, id)| *id != 0)
}

impl StartGeom {
    /// The section that `hit` is of.
    pub(in crate::sonari) fn section_under(&self, hit: PageHit) -> Option<StartSection> {
        let panel = self.spots.iter().find(|spot| spot.hit == hit)?.panel;
        self.spots.iter().filter(|spot| spot.panel == panel).find_map(|spot| match spot.hit {
            PageHit::StartSection(of) => Some(of),
            _ => None,
        })
    }

    /// The lines of the titles whose words at the right are seen, being live as the edges are.
    pub(in crate::sonari) fn title_lines(&self, links: [f32; 5], s: f32) -> impl Iterator<Item = RectF> + '_ {
        let tall = (TITLE * s).round();
        self.spots.iter().filter_map(move |spot| match spot.hit {
            PageHit::StartSection(of) if links[place(of)] > 0.0 => Some(RectF { height: tall, ..spot.rect }),
            _ => None,
        })
    }
}

/// What a card lies on, of no colour of its own: half of white, or of a grey in the dark.
pub(in crate::sonari) fn plate(dark: bool) -> u32 {
    if dark { 0x99_6F6F6F } else { 0x80_FFFFFF }
}

impl Scene {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_section(&mut self, canvas: &mut Canvas<'_>, geom: &StartGeom, n: usize, item: &Item, data: &StartData, ink: &Ink, look: &PageLook<'_>) {
        let View::Section(view) = &item.view else {
            return;
        };
        let (s, t) = (ink.s, look.strings);
        let (rect, panel) = (geom.panels[n].rect, &geom.panels[n]);
        let much = look.links[place(view.of)];
        let title = match view.of {
            _ if !item.shows.name.is_empty() => &item.shows.name,
            StartSection::Favorites => data.favorites_title.as_deref().unwrap_or(t.start_favorites),
            of => name_of(of, t),
        };
        let mut line = RectF::new(rect.x, rect.y, rect.width, ink.px(TITLE));
        let spots = || geom.spots.iter().filter(move |spot| spot.panel == n);
        // The words at its right are only written while the pointer is there, but keep their place.
        if let Some(first) = spots().filter(|spot| is_link(spot.hit)).map(|spot| spot.rect.x).reduce(f32::min) {
            line.width = (first - line.x - 12.0 * s).max(0.0);
        }
        if item.title {
            self.say(canvas, ink, title, line, Along::Left, FontFace::Bold, 22.0, ink.title());
        }
        if let Some(section) = pages_of(view.of).filter(|section| data.section(*section).is_empty()) {
            let nothing = match section {
                Section::Favorites => told(t.start_no_favorites, t, Command::AddFavorite),
                _ => t.widget_nothing_yet.to_string(),
            };
            let line = RectF { y: rect.y + if item.title { ink.px(HEAD) } else { 0.0 }, ..line };
            self.say(canvas, ink, &nothing, line, Along::Left, FontFace::Regular, 13.0, ink.soft());
        }
        // What scrolls does it under the title.
        let whole = canvas.clip;
        for spot in spots().filter(|spot| canvas.is_visible(spot.rect)).copied().collect::<Vec<_>>() {
            let pressed = look.pressed == Some(spot.hit);
            canvas.clip = if panel.over > 0.0 && !is_over(spot.hit) { whole.intersect(ClipRect::from_rect_f(panel.inside)) } else { whole };
            match spot.hit {
                hit if is_link(hit) && much > 0.0 => {
                    let argb = with_alpha(if pressed { ink.main() } else { ink.soft() }, much);
                    self.draw_link(canvas, spot.rect, hit, view.whole, ink, t, argb);
                }
                PageHit::StartReport => self.draw_report(canvas, spot.rect, view.report.as_ref(), pressed, ink, t),
                PageHit::Start(section, at) => {
                    let Some(entry) = data.entry(section, at) else {
                        continue;
                    };
                    match section {
                        Section::Favorites => self.draw_favorite(canvas, spot.rect, entry, (pressed, !item.shows.nameless), ink, look),
                        Section::Frequent => self.draw_suggestion(canvas, spot.rect, entry, pressed, ink, look),
                        Section::Reading => {
                            if geom.held == Some(spot.hit) {
                                self.under_held(canvas, spot.rect, ink.corner, ink);
                            }
                            self.draw_to_read(canvas, spot.rect, entry, pressed, ink, look);
                        }
                        Section::Closed => {
                            let ink = &ink.on_card();
                            card(canvas, spot.rect, pressed, ink);
                            let words = RectF::new(spot.rect.x + 16.0 * s, spot.rect.y, spot.rect.width - 32.0 * s, spot.rect.height);
                            self.say(canvas, ink, &entry.title, words, Along::Left, FontFace::Regular, 13.0, ink.main());
                        }
                    }
                }
                _ => {}
            }
        }
        canvas.clip = whole;
        if panel.over > 0.0 {
            scroll_mark(canvas, panel, item.scroll * s, ink);
        }
    }

    /// The words at the right of a title, and their mark after them.
    #[allow(clippy::too_many_arguments)]
    fn draw_link(&mut self, canvas: &mut Canvas<'_>, rect: RectF, hit: PageHit, whole: bool, ink: &Ink, t: &SonariStrings, argb: u32) {
        let s = ink.s;
        let (words, glyph) = match hit {
            PageHit::StartHistory => (t.start_see_history, cup::CHEVRON_RIGHT),
            PageHit::StartForget => (t.start_clear_closed, cup::XMARK_CIRCLE),
            _ if whole => (t.privacy_show_less, cup::CHEVRON_UP),
            _ => (t.start_show_all, cup::CHEVRON_RIGHT),
        };
        let middle = rect.y + rect.height * 0.5 + 2.0 * s;
        self.mark(canvas, ink, glyph, 11.0, (rect.right() - 6.0 * s, middle), argb);
        // On the line the title's letters stand on.
        let line = RectF::new(rect.x - 24.0 * s, middle - 10.0 * s, rect.width + 24.0 * s - 15.0 * s, 20.0 * s);
        self.say(canvas, ink, words, line, Along::Right, FontFace::Regular, 13.0, argb);
    }

    fn draw_favorite(&mut self, canvas: &mut Canvas<'_>, rect: RectF, entry: &Entry, (pressed, named): (bool, bool), ink: &Ink, look: &PageLook<'_>) {
        // Its place is kept while it goes with the pointer.
        if entry.dimmed {
            return;
        }
        let icon = RectF::new(rect.x, rect.y, rect.width, rect.width);
        self.draw_start_icon(canvas, icon, entry, look.icons, ink.palette.dark);
        if pressed {
            canvas.fill_rounded_rect(icon, (icon.width * CORNER / ICON).round(), 0x26_000000);
        }
        if !named {
            return;
        }
        // A small one's name goes a little past it, for most of them to be whole.
        let wide = rect.width.max(ink.px(66.0));
        let name = RectF::new((rect.center_x() - wide * 0.5).round(), icon.bottom() + 7.0 * ink.s, wide, rect.bottom() - icon.bottom() - 7.0 * ink.s);
        self.label_at(canvas, &ink.named(), &entry.title, name, 11.0);
    }

    /// A page often visited: its icon on the card's head, its name and its site under it.
    fn draw_suggestion(&mut self, canvas: &mut Canvas<'_>, rect: RectF, entry: &Entry, pressed: bool, ink: &Ink, look: &PageLook<'_>) {
        let (s, ink) = (ink.s, &ink.on_card());
        card(canvas, rect, pressed, ink);
        let head = RectF::new(rect.x, rect.y, rect.width, ink.px(118.0));
        let side = ink.px(ICON);
        let icon = RectF::new((head.center_x() - side * 0.5).round(), (head.center_y() - side * 0.5 + 4.0 * s).round(), side, side);
        self.draw_start_icon(canvas, icon, entry, look.icons, ink.palette.dark);
        let (x, wide) = (rect.x + 12.0 * s, rect.width - 24.0 * s);
        let line = 15.0 * s;
        let text = &mut self.text;
        let size = ink.px(11.0);
        let title = crate::sonari::dialog::wrap(&entry.title, wide, 2, &mut |words| text.measure_width(words, FontFace::Semibold, size));
        for (n, words) in title.iter().enumerate() {
            self.say(canvas, ink, words, RectF::new(x, head.bottom() + 2.0 * s + line * n as f32, wide + 2.0, line), Along::Left, FontFace::Semibold, 11.0, ink.main());
        }
        let site = shell_core::sonari::settings::site_key(&entry.url).unwrap_or_default();
        self.say(canvas, ink, &site, RectF::new(x, rect.bottom() - 12.0 * s - line, wide, line), Along::Left, FontFace::Regular, 11.0, ink.soft());
    }

    /// A page of the Reading List: its icon, and beside it its name and where it is.
    fn draw_to_read(&mut self, canvas: &mut Canvas<'_>, rect: RectF, entry: &Entry, pressed: bool, ink: &Ink, look: &PageLook<'_>) {
        let (s, ink) = (ink.s, &ink.on_card());
        card(canvas, rect, pressed, ink);
        let side = ink.px(80.0);
        let icon = RectF::new((rect.x + 15.0 * s).round(), (rect.center_y() - side * 0.5).round(), side, side);
        self.draw_start_icon(canvas, icon, entry, look.icons, ink.palette.dark);
        let x = icon.right() + 15.0 * s;
        let wide = rect.right() - x - 15.0 * s;
        let (size, line) = (ink.px(11.0), 14.0 * s);
        let text = &mut self.text;
        let title = crate::sonari::dialog::wrap(&entry.title, wide, 3, &mut |words| text.measure_width(words, FontFace::Bold, size));
        let tall = line * (title.len() + 1) as f32 + 4.0 * s;
        let top = rect.center_y() - tall * 0.5;
        for (n, words) in title.iter().enumerate() {
            self.say(canvas, ink, words, RectF::new(x, top + line * n as f32, wide + 2.0, line), Along::Left, FontFace::Bold, 11.0, ink.main());
        }
        self.say(canvas, ink, &entry.detail, RectF::new(x, top + tall - line, wide, line), Along::Left, FontFace::Regular, 11.0, ink.soft());
    }

    /// The Privacy Report: its shield and what Sonari does, and beside them its figures, each in a box.
    fn draw_report(&mut self, canvas: &mut Canvas<'_>, rect: RectF, report: Option<&Report>, pressed: bool, ink: &Ink, t: &SonariStrings) {
        let Some(report) = report else {
            return;
        };
        let (s, ink) = (ink.s, &ink.on_card());
        card(canvas, rect, pressed, ink);
        let set = report_set(report, (rect.width / s).round(), s);
        // By their edges: two boxes end together whatever a half of a pixel does to each.
        let at = |r: RectF| {
            let (x, y) = (ink.px(r.x), ink.px(r.y));
            RectF::new(rect.x + x, rect.y + y, ink.px(r.right()) - x, ink.px(r.bottom()) - y)
        };
        let (down, wide, tall) = SHIELD;
        marks::bright_shield(canvas, at(RectF::new(WORDS_IN + (tall - wide) * 0.5, down, wide, tall)), 3.7 * s);
        let room = rect.width / s - WORDS_IN;
        for (n, words) in set.told.iter().enumerate() {
            let line = at(RectF::new(WORDS_IN, down + tall + WORDS_IN + WORDS * n as f32, room, WORDS));
            self.say(canvas, ink, words, line, Along::Left, FontFace::Regular, 17.0, ink.main());
        }
        self.say(canvas, ink, t.privacy_show_more, at(RectF::new(WORDS_IN, set.more, room, SMALL)), Along::Left, FontFace::Regular, 13.0, ink.accent());
        if set.boxes.is_empty() {
            return;
        }
        let dark = ink.palette.dark;
        let (ground, words) = if dark { (0xFF_000000, 0xFF_FFFFFF) } else { (0xFF_F2F2F2, 0xFF_000000) };
        let days = at(RectF::new(set.days.0, set.days.1, set.boxes[2].0.width, SMALL));
        self.say(canvas, ink, t.privacy_last_days, days, Along::Left, FontFace::Regular, 13.0, with_alpha(words, if dark { 0.72 } else { 0.5 }));
        for (place, label, figure) in &set.boxes {
            canvas.fill_rounded_rect(at(*place), ink.px(BOX_CORNER), ground);
            let line = |y: f32, tall: f32| at(RectF::new(place.x + BOX_IN.0, place.y + y, place.width - BOX_IN.0, tall));
            for (n, text) in label.iter().enumerate() {
                self.say(canvas, ink, text, line(BOX_IN.1 + SMALL * n as f32, SMALL), Along::Left, FontFace::Regular, 13.0, with_alpha(words, 0.5));
            }
            // The figures of two boxes side by side stand on one line.
            let under = place.height - BOX_IN.1 - FIGURE * figure.len() as f32;
            for (n, text) in figure.iter().enumerate() {
                self.say(canvas, ink, text, line(under + FIGURE * n as f32, FIGURE), Along::Left, FontFace::Semibold, 21.0, with_alpha(words, 0.88));
            }
        }
    }

    /// The tile of `entry`: its site's icon, or a folder's, which holds those of its first nine pages.
    pub(in crate::sonari) fn draw_start_icon(&mut self, canvas: &mut Canvas<'_>, rect: RectF, entry: &Entry, icons: &HashMap<String, IconBitmap>, dark: bool) {
        let Some(pages) = &entry.folder else {
            return self.draw_site_tile(canvas, rect, (&entry.url, &entry.title), icons, dark);
        };
        let side = rect.height;
        canvas.fill_rounded_rect(rect, side * CORNER / ICON, under_icon(dark));
        let (pad, small, step) = (side * 0.1, (side * 0.25).round(), side * 0.275);
        for (n, (url, title)) in pages.iter().take(9).enumerate() {
            let at = |n: usize| pad + step * n as f32;
            let place = RectF::new((rect.x + at(n % 3)).round(), (rect.y + at(n / 3)).round(), small, small);
            self.draw_site_tile(canvas, place, (url, title), icons, dark);
        }
    }

    /// A site's tile, as Safari has it on its Start Page: an icon large enough fills it, or stands on
    /// it when it is not a tile by itself. No icon is ever drawn larger than it is: for a site that has
    /// only a small one there is its letter, on the colour of that icon.
    fn draw_site_tile(&mut self, canvas: &mut Canvas<'_>, rect: RectF, page: (&str, &str), icons: &HashMap<String, IconBitmap>, dark: bool) {
        self.draw_site_tile_round(canvas, rect, rect.height * CORNER / ICON, page, icons, dark);
    }

    /// The same with corners of `radius`.
    pub(in super::super) fn draw_site_tile_round(&mut self, canvas: &mut Canvas<'_>, rect: RectF, radius: f32, (url, title): (&str, &str), icons: &HashMap<String, IconBitmap>, dark: bool) {
        let side = rect.height;
        let site = site_key(url);
        let kept = [site.as_deref().map(touch_icons::key), site].map(|key| key.and_then(|key| icons.get(&key)));
        if let Some(icon) = kept.into_iter().flatten().find(|icon| touch_icons::fills(icon, side)) {
            if made(icon) == Made::Whole {
                return canvas.blit_bitmap_rounded(icon, rect, radius, 1.0);
            }
            canvas.fill_rounded_rect(rect, radius, icon_ground::plate(icon, dark).unwrap_or(under_icon(dark)));
            let less = (side * 6.0 / ICON).round();
            return canvas.blit_bitmap(icon, RectF::new(rect.x + less, rect.y + less, rect.width - less * 2.0, rect.height - less * 2.0), 1.0);
        }
        let small = kept.into_iter().flatten().next();
        // In a tile not much larger it is as large as it is, in the middle.
        if let Some(own) = small.and_then(|icon| touch_icons::in_the_middle(icon, rect)) {
            canvas.fill_rounded_rect(rect, radius, icon_ground::plate(own.0, dark).unwrap_or(under_icon(dark)));
            return canvas.blit_bitmap(own.0, own.1, 1.0);
        }
        let colour = site_key(url).and_then(|site| touch_icons::letter_colour(&site)).or_else(|| small.and_then(icon_ground::key_colour));
        canvas.fill_rounded_rect(rect, radius, colour.unwrap_or(NO_ICON));
        self.text.draw_text_centered(canvas, &monogram(url, title), rect, FontFace::Regular, (side * 44.0 / ICON).round(), 0xFF_FFFFFF);
    }

    /// The Edit button, at the page's foot.
    pub(super) fn draw_edit(&mut self, canvas: &mut Canvas<'_>, rect: RectF, pressed: bool, look: &PageLook<'_>) {
        if rect.width <= 0.0 {
            return;
        }
        let r = rect.height * 0.5;
        canvas.fill_rounded_rect(rect, r, if look.palette.dark { 0xFF_98989D } else { 0xFF_99989D });
        if pressed {
            canvas.fill_rounded_rect(rect, r, 0x26_000000);
        }
        self.text.draw_text_centered(canvas, look.strings.start_edit, rect, FontFace::Regular, (13.0 * look.scale).round(), 0xFF_FFFFFF);
    }
}

/// What an icon that is no tile by itself stands on, and a folder's.
fn under_icon(dark: bool) -> u32 {
    if dark { 0x59_DEDEDE } else { 0x80_FFFFFF }
}

/// Whether `hit` is one of the words at the right of a title.
fn is_link(hit: PageHit) -> bool {
    matches!(hit, PageHit::StartMore(_) | PageHit::StartHistory | PageHit::StartForget)
}

fn card(canvas: &mut Canvas<'_>, rect: RectF, pressed: bool, ink: &Ink) {
    let mut canvas = canvas.with_clip(ClipRect::from_rect_f(rect));
    let radius = ink.px(ink.corner).min(rect.height * 0.5);
    canvas.fill_rounded_rect(rect, radius, ink.card());
    if pressed {
        canvas.fill_rounded_rect(rect, radius, 0x26_000000);
    }
}

#[cfg(test)]
pub(in crate::sonari) mod tests {
    use shell_core::sonari::start::{Material, WidgetLook};

    use super::super::{Item, Laid, start_geometry, tests::item};
    use super::*;

    fn report(language: shell_core::Language, trackers: usize) -> Report {
        let most = (trackers > 0).then(|| ("google.com".to_string(), 20));
        Report::new(&Summary { trackers, sites: 100, sites_with: if trackers > 0 { 63 } else { 0 }, most }, shell_core::sonari_strings_in(language))
    }

    /// Safari's page with so many pages in its sections, the report among them.
    pub(in crate::sonari) fn page(favorites: usize, frequent: usize, reading: usize, closed: usize) -> StartData {
        let mut data = super::super::tests::page(favorites, frequent, reading, closed);
        (data.laid, data.edit_wide, data.veiled) = (Laid::AsSafari, 28.0, true);
        let shown = |of: StartSection| pages_of(of).is_none_or(|section| !data.section(section).is_empty());
        data.items = StartSection::ALL
            .into_iter()
            .filter(|&of| shown(of))
            .enumerate()
            .map(|(n, of)| {
                let links = match of {
                    StartSection::Privacy => Vec::new(),
                    StartSection::Closed => vec![(PageHit::StartForget, 60.0), (PageHit::StartHistory, 80.0)],
                    of => vec![(PageHit::StartMore(of), 60.0)],
                };
                let report = (of == StartSection::Privacy).then(|| report(shell_core::Language::PtBr, 96));
                let look = WidgetLook { material: Some(Material::Flat), ..WidgetLook::default() };
                Item { look, ..item(n as u64 + 1, kind_of(of), View::Section(SectionView { of, whole: false, links, report })) }
            })
            .collect();
        data
    }

    /// The whole page in both themes, for the eye:
    /// `MAKO_SETTINGS_SNAPSHOT_DIR=<dir> cargo test -p platform-windows --lib sonari_start_page_snapshot -- --ignored`
    #[test]
    #[ignore = "writes PNG snapshots for manual review"]
    fn sonari_start_page_snapshot() {
        let dir = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let mut scene = Scene::new(&crate::finder_fonts::Win32FontSource.load_ui_fonts());
        let mut data = page(11, 4, 3, 5);
        let names = ["Horta", "Mapa da Trilha", "Receitas", "Biblioteca", "Clube do Livro", "Fotos", "Notas", "Rádio", "Viagem", "Oficina", "Jardim"];
        for (entry, name) in data.favorites.iter_mut().zip(names) {
            entry.title = name.to_string();
        }
        data.favorites[3].folder = Some((0..5).map(|n| (format!("https://s{n}.com"), String::new())).collect());
        data.favorites[3].count = 5;
        // A whole tile, a shape on nothing, a small one and none at all.
        let mut icons = HashMap::new();
        for n in 0..9u32 {
            let side: u32 = if n % 3 == 2 { 32 } else { 180 };
            let ink = 0xFF_000000 | [0x2F80ED, 0xF2994A, 0x27AE60, 0xEB5757, 0x9B51E0][n as usize % 5];
            let pixels = (0..side * side).map(|p| {
                let (x, y) = ((p % side) as f32 / side as f32 - 0.5, (p / side) as f32 / side as f32 - 0.5);
                let inside = x.hypot(y) < 0.3;
                match n % 3 {
                    0 => if inside { 0xFF_FFFFFF } else { ink },
                    _ => if inside { ink } else { 0 },
                }
            }).collect();
            icons.insert(touch_icons::key(&format!("s{n}.com")), IconBitmap::new(side, side, pixels));
        }
        let pictures = HashMap::new();
        for (name, dark, s, wide) in [("light", false, 1.0f32, 1400.0f32), ("dark", true, 1.0, 1400.0), ("dark-15", true, 1.5, 1000.0)] {
            let (w, h) = ((wide * s) as usize, (1500.0 * s) as usize);
            let area = RectF::new(0.0, 0.0, w as f32, h as f32);
            let geom = start_geometry(area, s, &data, 0.0);
            let palette = mako_ui::tokens::ThemeTokens::from_appearance(&shell_core::Appearance::default(), dark);
            let look = PageLook { strings: shell_core::sonari_strings_in(shell_core::Language::PtBr), palette: &palette, scale: s, icons: &icons, pictures: &pictures, cover: None, credit: None, inks: None, pressed: None, links: [1.0; 5] };
            let ground = if dark { [34, 40, 54] } else { [214, 224, 238] };
            let mut pixels = vec![0xFF_000000 | (ground[0] << 16) | (ground[1] << 8) | ground[2]; w * h];
            scene.draw_start(&mut Canvas::new(&mut pixels, w, h), area, &geom, &data, None, &look, crate::sonari::pages::StartLayer::Middle);
            let rgb: Vec<u8> = pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            std::fs::write(dir.join(format!("start-page-{name}.png")), crate::test_png::encode_png(w as u32, h as u32, &rgb)).unwrap();
        }
    }

    #[test]
    fn on_the_plain_page_its_words_have_safaris_colours() {
        use super::super::draw::Under;
        let mut scene = Scene::new(&crate::finder_fonts::Win32FontSource.load_ui_fonts());
        let mut data = page(3, 0, 0, 0);
        data.plain = true;
        data.favorites[0].title = "HHH".into();
        let area = RectF::new(0.0, 0.0, 1000.0, 500.0);
        let geom = start_geometry(area, 1.0, &data, 0.0);
        let (icons, pictures) = (HashMap::new(), HashMap::new());
        // What the app tells of a page of one colour too.
        for (dark, ground, title_is, name_is) in [(true, 0xFF_232324, 233, 255), (false, 0xFF_E5E5E5, 71, 46)] {
            let palette = mako_ui::tokens::ThemeTokens::from_appearance(&shell_core::Appearance::default(), dark);
            let inks = data.items.iter().map(|item| (item.id, Under { light: dark, level: if dark { 0.02 } else { 0.78 } })).collect();
            let look = PageLook { strings: shell_core::sonari_strings_in(shell_core::Language::EnUs), palette: &palette, scale: 1.0, icons: &icons, pictures: &pictures, cover: None, credit: None, inks: Some(&inks), pressed: None, links: [0.0; 5] };
            let mut pixels = vec![ground; 1000 * 500];
            scene.draw_start(&mut Canvas::new(&mut pixels, 1000, 500), area, &geom, &data, None, &look, crate::sonari::pages::StartLayer::Middle);
            let far = |r: RectF| {
                let of = (r.y as usize..r.bottom() as usize).flat_map(|y| (r.x as usize..r.right() as usize).map(move |x| (x, y)));
                let greens = of.map(|(x, y)| ((pixels[y * 1000 + x] >> 8) & 255) as i32);
                if dark { greens.max().unwrap() } else { greens.min().unwrap() }
            };
            let tile = geom.rect_of(PageHit::Start(Section::Favorites, 0)).unwrap();
            let whole = title(&geom, StartSection::Favorites);
            let (said, named) = (far(RectF { height: tile.y - whole.y, ..whole }), far(RectF::new(tile.x, tile.y + 74.0, 72.0, 18.0)));
            assert!((said - title_is).abs() <= 3 && (named - name_is).abs() <= 3, "dark {dark}: {said} and {named}");
        }
    }

    fn title(geom: &StartGeom, of: StartSection) -> RectF {
        geom.rect_of(PageHit::StartSection(of)).expect("there")
    }

    #[test]
    fn it_is_laid_out_as_safaris() {
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            // Eight tiles in 728: 21.7 between them, the first and the last at the edges.
            let data = page(20, 3, 0, 2);
            let geom = start_geometry(RectF::new(0.0, 86.0 * s, 1000.0 * s, 700.0 * s), s, &data, 0.0);
            let near = |a: f32, dips: f32| (a - dips * s).abs() <= 1.5;
            let at = |n: usize| geom.rect_of(PageHit::Start(Section::Favorites, n));
            let (first, last) = (at(0).unwrap(), at(7).unwrap());
            assert!(near(first.x, 136.0) && near(last.right(), 864.0), "{first:?} {last:?} at {s}");
            assert!(near(at(1).unwrap().x - first.x, 72.0 + 21.71));
            assert!(near(at(8).unwrap().y - first.y, 131.0) && near(first.y, 86.0 + 64.0 + 42.0));
            assert_eq!(at(16), None, "two rows until all are asked for");
            assert!(geom.rect_of(PageHit::StartMore(StartSection::Favorites)).is_some());
            assert!(geom.rect_of(PageHit::StartMore(StartSection::Suggestions)).is_none(), "nothing more of them");
            let (favorites, suggestions) = (title(&geom, StartSection::Favorites), title(&geom, StartSection::Suggestions));
            assert!(near(suggestions.y - favorites.bottom(), 37.0));
            let card = geom.rect_of(PageHit::Start(Section::Frequent, 1)).unwrap();
            assert!(near(card.x, 136.0 + 184.0) && near(card.width, 176.0) && near(card.height, 180.0));
        }
    }

    #[test]
    fn the_report_is_set_as_safaris() {
        use shell_core::Language;
        let set = |trackers: usize, wide: f32, s: f32| report_set(&report(Language::EnUs, trackers), wide, s);
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            // Measured on Safari 27.2 with these very words, its card 1096 wide.
            let safari = set(96, 1096.0, s);
            let boxes: Vec<_> = safari.boxes.iter().map(|b| (b.0.x, b.0.y, b.0.width, b.0.height)).collect();
            assert_eq!(boxes, [(552.0, 44.0, 254.5, 95.0), (821.5, 44.0, 254.5, 95.0), (552.0, 154.0, 524.0, 104.0)], "at {s}");
            assert_eq!((safari.tall, safari.more, safari.days), (278.0, 242.0, (572.0, 20.0)));
        }
        let none = set(0, 728.0, 1.0);
        assert!(none.boxes.is_empty() && none.tall == 207.0, "{}", none.tall);
        for language in shell_core::Language::ALL {
            for wide in [1096.0, 728.0, 492.0, 368.0, 240.0] {
                let set = report_set(&report(language, 96), wide, 1.0);
                let last = &set.boxes[2].0;
                assert!(set.boxes.iter().all(|b| b.0.x >= 20.0 && b.0.right() <= wide - 19.0), "{language:?} {wide}");
                assert!(last.bottom() + 20.0 <= set.tall && set.more + 36.0 <= set.tall);
                let words = WORDS_IN + SHIELD.0 + SHIELD.2 + WORDS * set.told.len() as f32;
                assert!(words <= set.more, "{language:?} {wide}");
                assert!(wide > NARROW || set.more + SMALL <= set.days.1, "one under the other");
            }
        }
    }

    #[test]
    fn it_has_the_widths_safari_has() {
        for (page_wide, favorites, width) in [(1920.0, 12, 1096.0), (1920.0, 5, 728.0), (1300.0, 12, 728.0), (840.0, 12, 728.0), (700.0, 12, 492.0), (400.0, 12, 368.0)] {
            let geom = start_geometry(RectF::new(0.0, 0.0, page_wide, 900.0), 1.0, &page(favorites, 0, 0, 0), 0.0);
            assert_eq!(geom.panels[0].rect.width, width, "{page_wide} with {favorites}");
            assert!(geom.spots.iter().all(|spot| spot.rect.x >= 0.0 && spot.rect.right() <= page_wide));
        }
    }

    #[test]
    fn what_fits_is_in_the_middle_and_the_rest_scrolls() {
        let few = page(4, 0, 0, 0);
        let area = RectF::new(0.0, 52.0, 1200.0, 900.0);
        let geom = start_geometry(area, 1.0, &few, 0.0);
        let (over, under) = (geom.panels[0].rect.y - area.y, area.bottom() - geom.panels[1].rect.bottom());
        assert!((over - under).abs() <= 1.0 && geom.height <= area.height + 1.0, "{over} over, {under} under");
        let many = start_geometry(area, 1.0, &page(20, 12, 9, 9), 0.0);
        assert_eq!(many.panels[0].rect.y - area.y, 64.0);
        assert_eq!(many.height, many.panels.last().unwrap().rect.bottom() - area.y + 80.0);
    }

    #[test]
    fn asked_for_all_a_section_pushes_down_those_under_it() {
        let area = RectF::new(0.0, 0.0, 1000.0, 700.0);
        let mut data = page(20, 3, 0, 0);
        let before = start_geometry(area, 1.0, &data, 0.0);
        let View::Section(view) = &mut data.items[0].view else {
            panic!("a section");
        };
        view.whole = true;
        let after = start_geometry(area, 1.0, &data, 0.0);
        assert!(after.rect_of(PageHit::Start(Section::Favorites, 19)).is_some());
        assert_eq!(title(&after, StartSection::Suggestions).y - title(&before, StartSection::Suggestions).y, 131.0);
        assert!(after.rect_of(PageHit::StartMore(StartSection::Favorites)).is_some(), "and back");
    }

    #[test]
    fn what_is_pressed_is_over_the_section_it_is_in() {
        let geom = start_geometry(RectF::new(0.0, 0.0, 1400.0, 2000.0), 1.0, &page(14, 7, 4, 4), 0.0);
        for spot in geom.spots.iter().filter(|spot| !matches!(spot.hit, PageHit::StartSection(_))) {
            assert_eq!(geom.hit(spot.rect.center_x(), spot.rect.center_y()), Some(spot.hit));
        }
        let title = title(&geom, StartSection::Favorites);
        assert_eq!(geom.hit(title.x + 4.0, title.y + 4.0), Some(PageHit::StartSection(StartSection::Favorites)));
        assert_eq!(geom.hit(geom.customize.center_x(), geom.customize.center_y()), Some(PageHit::StartCustomize));
        assert_eq!((1400.0 - geom.customize.right(), 2000.0 - geom.customize.bottom()), (20.0, 20.0));
        assert_eq!(geom.pieces(&page(14, 7, 4, 4)), Vec::new(), "no glass on it");
    }

    #[test]
    fn the_words_of_a_title_come_with_the_pointer_and_settle() {
        let geom = start_geometry(RectF::new(0.0, 0.0, 1400.0, 2000.0), 1.0, &page(14, 7, 0, 0), 0.0);
        let mut links = Links::default();
        assert!(!links.moving(None, false));
        let over = geom.section_under(PageHit::Start(Section::Favorites, 2));
        assert_eq!(over, Some(StartSection::Favorites));
        assert_eq!(geom.section_under(PageHit::StartSection(StartSection::Favorites)), over);
        assert_eq!(geom.section_under(PageHit::StartCustomize), None);
        let mut steps = 0;
        while links.moving(over, false) {
            links.step(1.0 / 120.0, over, false);
            steps += 1;
            assert!(steps < 60, "it never settles");
        }
        assert!((29..=32).contains(&steps), "a quarter of a second: {steps}");
        assert_eq!(links.shown(), [1.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(geom.title_lines(links.shown(), 1.0).count(), 1);
        // With motion reduced they are always there.
        links.step(0.0, None, true);
        assert!(!links.moving(None, true));
        assert_eq!(links.shown(), [1.0; 5]);
    }

    #[test]
    fn sections_go_from_where_they_were_and_end_where_they_are_laid() {
        let area = RectF::new(0.0, 0.0, 1000.0, 700.0);
        let mut data = page(20, 3, 0, 0);
        let before = start_geometry(area, 1.0, &data, 0.0);
        let View::Section(view) = &mut data.items[0].view else {
            panic!("a section");
        };
        view.whole = true;
        let after = start_geometry(area, 1.0, &data, 0.0);
        let moves = Moves::from(&data, &before);
        let at = |secs: f32| {
            let mut geom = after.clone();
            moves.put(&mut geom, &data, moves.since + std::time::Duration::from_secs_f32(secs));
            geom
        };
        let (first, last) = (at(0.0), at(MOVES));
        assert_eq!(first.panels.iter().map(|p| p.rect).collect::<Vec<_>>(), before.panels.iter().map(|p| p.rect).collect::<Vec<_>>());
        assert_eq!(first.rect_of(PageHit::Start(Section::Favorites, 19)), None, "its last line is not out yet");
        assert_eq!(last, after);
        let half = title(&at(MOVES * 0.5), StartSection::Suggestions).y - title(&before, StartSection::Suggestions).y;
        assert!((half - 65.5).abs() <= 1.0, "{half}");
        assert!(!moves.over(moves.since) && moves.over(moves.since + std::time::Duration::from_secs_f32(MOVES)));
    }

    #[test]
    fn tiles_go_to_their_new_places_from_where_they_are() {
        let area = RectF::new(0.0, 0.0, 1000.0, 700.0);
        let mut data = page(9, 0, 0, 0);
        for (n, entry) in data.favorites.iter_mut().enumerate() {
            entry.favorite = n as u64 + 1;
        }
        let before = start_geometry(area, 1.0, &data, 0.0);
        let moves = Moves::from(&data, &before);
        let first = data.favorites.remove(0);
        data.favorites.push(first);
        let after = start_geometry(area, 1.0, &data, 0.0);
        let at = |secs: f32| {
            let mut geom = after.clone();
            moves.put(&mut geom, &data, moves.since + std::time::Duration::from_secs_f32(secs));
            geom
        };
        let tile = |geom: &StartGeom, n: usize| geom.rect_of(PageHit::Start(Section::Favorites, n)).unwrap();
        // The second is the first now, and starts where it was; so does the one that went to the last line.
        assert_eq!((tile(&at(0.0), 0), tile(&at(0.0), 8)), (tile(&before, 1), tile(&before, 0)));
        assert_eq!(at(MOVES), after);
        // Nothing else of the page is touched by it.
        assert_eq!(at(0.0).panels, before.panels);
    }
}
