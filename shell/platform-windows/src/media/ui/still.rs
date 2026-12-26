//! Looking at what does not play: a picture that fills the window, the pages of a document one
//! under the other, or words. It zooms, scrolls and turns pages; it never changes the file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::motion::{DampedSpring, MotionPreference, SmoothScroller, SpringSpec};
use mako_ui::text::TextEngine;
use mako_ui::tokens::ThemeTokens;
use mako_ui::widgets::scrollbar::{
    draw_overlay_scrollbar, draw_overlay_scrollbar_horizontal, overlay_scrollbar_offset_at,
    overlay_scrollbar_thumb,
};
use media_core::kinds::Kind;
use media_core::look::{Fit, Held, Look, Part};
use media_core::pictures::Through;
use shell_ui::RectF;

use super::words::Words;
use crate::media::WakeCallback;
use crate::media::still::{Dots, Failure, Opened, Piece, Shape, StillReader, Tile, Told, Want};

/// The zoom goes where it was sent without swinging past it.
const ZOOM: SpringSpec = SpringSpec {
    stiffness: 620.0,
    zeta: 1.0,
    pos_eps: 0.001,
    vel_eps: 0.01,
};
/// One notch of the wheel, and one push of an arrow, scroll this far.
const NOTCH_DIP: f32 = 84.0;
const ARROW_DIP: f32 = 56.0;
/// Between two pages, and around them.
const GAP_DIP: f32 = 12.0;
/// The strip at the right edge where the scrollbar is caught.
const BAR_DIP: f32 = 14.0;
/// A page is drawn whole while it has at most as many dots as this many windows.
const WHOLE_UP_TO: u64 = 2;
/// How many dots the small picture of a page has that stands in until the page is drawn.
const STANDS_IN: f32 = 90_000.0;
/// A drawing has no size of its own: it grows until it fills the window.
const FILLS: f32 = 10_000.0;
/// Only a file that takes longer than this to open says so.
const SAYS_SO_AFTER: Duration = Duration::from_millis(400);
/// The sizes that words come in, and from one to the next.
const WORDS: (f32, f32) = (0.5, 4.0);
const WORDS_STEP: f32 = 1.1;

struct Sheets {
    look: Look,
    shape: Shape,
    /// How large each is before the scale of the display.
    natural: Vec<(f32, f32)>,
    drawn: HashMap<usize, Drawn>,
    /// Asked for, and not there yet.
    pending: Vec<Want>,
    through: Through,
}

#[derive(Default)]
struct Drawn {
    whole: Option<Tile>,
    /// What shows of a sheet too large to be drawn whole.
    detail: Option<Tile>,
}

impl Sheets {
    fn new(opened: Opened, area: (f32, f32), scale: f32) -> Self {
        let shape = opened.shape;
        let natural = opened.sheets;
        let most = if shape == Shape::Drawing { FILLS } else { 1.0 };
        let (sheets, gap) = Self::measure(shape, &natural, scale);
        Self {
            look: Look::new(sheets, gap, area, Self::fits(shape), most),
            shape,
            natural,
            drawn: HashMap::new(),
            pending: Vec::new(),
            through: Through::No,
        }
    }

    /// How it shows until somebody chooses otherwise.
    const fn fits(shape: Shape) -> Fit {
        match shape {
            Shape::Pages | Shape::Comic => Fit::Width,
            _ => Fit::Whole,
        }
    }

    /// Paper and lines are as large on any display; the dots of a picture are those of the display.
    fn measure(shape: Shape, natural: &[(f32, f32)], scale: f32) -> (Vec<(f32, f32)>, f32) {
        let by = match shape {
            Shape::Pages | Shape::Drawing => scale,
            _ => 1.0,
        };
        let gap = match shape {
            Shape::Picture => 0.0,
            _ => (GAP_DIP * scale).round(),
        };
        (natural.iter().map(|s| (s.0 * by, s.1 * by)).collect(), gap)
    }

    const fn is_column(&self) -> bool {
        matches!(self.shape, Shape::Pages | Shape::Comic)
    }

    fn most(&self) -> u64 {
        let (w, h) = self.look.area();
        w as u64 * h as u64 * WHOLE_UP_TO
    }

    /// What has to be drawn for what shows now, what shows first.
    fn wants(&self) -> Vec<Want> {
        self.wants_as(&self.look)
    }

    /// What has to be drawn for it to show as `look` has it.
    fn wants_as(&self, look: &Look) -> Vec<Want> {
        let mut wants = Vec::new();
        let mut later = Vec::new();
        let most = self.most();
        let showing = look.showing();
        let beside = showing.start.saturating_sub(1)..(showing.end + 1).min(look.len());
        for sheet in beside {
            let whole = look.size(sheet);
            let drawn = self.drawn.get(&sheet);
            let fits = u64::from(whole.0) * u64::from(whole.1) <= most;
            let shows = showing.contains(&sheet) && look.seen(sheet).is_some();
            let has_whole = drawn.and_then(|d| d.whole.as_ref());
            if fits {
                if has_whole.is_none_or(|tile| tile.want.whole != whole) {
                    let part = Part::whole(whole);
                    let list = if shows { &mut wants } else { &mut later };
                    list.push(Want { sheet, whole, part });
                }
                continue;
            }
            if shows && let (Some(part), Some(seen)) = (look.part(sheet, most), look.seen(sheet)) {
                let is_there = drawn
                    .and_then(|d| d.detail.as_ref())
                    .is_some_and(|tile| tile.want.whole == whole && tile.want.part.holds(&seen));
                if !is_there {
                    wants.push(Want { sheet, whole, part });
                }
            }
            if has_whole.is_none() {
                let by = (STANDS_IN / (whole.0 as f32 * whole.1 as f32))
                    .sqrt()
                    .min(1.0);
                let small = |side: u32| ((side as f32 * by).round() as u32).max(1);
                let whole = (small(whole.0), small(whole.1));
                let part = Part::whole(whole);
                later.push(Want { sheet, whole, part });
            }
        }
        wants.append(&mut later);
        wants
    }

    /// Keeps `tile` where it is of use, and tells where that is.
    fn take(&mut self, tile: Tile) -> bool {
        let Want { sheet, whole, part } = tile.want;
        self.pending.retain(|want| *want != tile.want);
        if sheet >= self.look.len() {
            return false;
        }
        let now = self.look.size(sheet);
        let drawn = self.drawn.entry(sheet).or_default();
        if part == Part::whole(whole) {
            // The one that is as large as it shows stays.
            let has_it = drawn.whole.as_ref().is_some_and(|t| t.want.whole == now);
            if has_it && whole != now {
                return false;
            }
            self.through = tile.through;
            drawn.whole = Some(tile);
            // A sharper one stays over it on the way to another size.
            let is_sharper = |detail: &Tile| detail.want.whole.0 > whole.0;
            if whole == now || !drawn.detail.as_ref().is_some_and(is_sharper) {
                drawn.detail = None;
            }
        } else {
            drawn.detail = Some(tile);
        }
        true
    }

    /// Lets go of what is far from what shows, and of parts of a sheet that is there whole.
    fn drop_far(&mut self) {
        let showing = self.look.showing();
        let near = showing.start.saturating_sub(1)..showing.end + 1;
        self.drawn.retain(|sheet, drawn| {
            let whole = drawn.whole.as_ref().map(|tile| tile.want.whole);
            if !showing.contains(sheet) || whole == Some(self.look.size(*sheet)) {
                drawn.detail = None;
            }
            near.contains(sheet)
        });
    }

    /// Where sheet `i` is in an area at `at`.
    fn place(&self, i: usize, at: RectF) -> RectF {
        let place = self.look.place(i);
        RectF::new(at.x + place.x, at.y + place.y, place.width, place.height)
    }

    /// What shows of them in `area`, the first at the bottom.
    fn pieces(&self, area: RectF, scale: f32, dark: bool) -> Vec<Piece<'_>> {
        let mut pieces = Vec::new();
        for i in self.look.showing() {
            let Some(seen) = self.look.seen(i) else {
                continue;
            };
            let place = self.place(i, area);
            if self.is_column() {
                let edge = scale.round().max(1.0);
                let around = RectF::new(
                    place.x - edge,
                    place.y - edge,
                    place.width + edge * 2.0,
                    place.height + edge * 2.0,
                );
                let shade = if dark { 0x66_000000 } else { 0x26_000000 };
                pieces.push(Piece::Plain(around, shade));
                let paper = if dark { 0xFF_D8D8DC } else { 0xFF_FFFFFF };
                pieces.push(Piece::Plain(place, paper));
            }
            let Some(drawn) = self.drawn.get(&i) else {
                continue;
            };
            let is_seen_through = !self.is_column() && self.through != Through::No;
            if is_seen_through {
                pieces.push(Piece::Squares {
                    at: place,
                    side: (9.0 * scale).round(),
                    // Dark ones behind a light picture.
                    colours: if self.through == Through::Light {
                        (0xFF_2A2A2E, 0xFF_35353A)
                    } else {
                        (0xFF_FFFFFF, 0xFF_E9E9EC)
                    },
                });
            }
            let size = self.look.size(i);
            // The whole does alone when it is as sharp as it shows, and so does a part of the size
            // it shows in with all that is seen in it.
            let is_enough = |whole: &Tile| whole.want.whole.0 >= size.0;
            let covers = |detail: &Tile| detail.want.whole == size && detail.want.part.holds(&seen);
            let (mut whole, mut detail) = (drawn.whole.as_ref(), drawn.detail.as_ref());
            if whole.is_some_and(is_enough) {
                detail = None;
            } else if detail.is_some_and(covers) {
                whole = None;
            }
            for tile in [whole, detail].into_iter().flatten() {
                let Want { whole, part, .. } = tile.want;
                let (by_x, by_y) = (place.width / whole.0 as f32, place.height / whole.1 as f32);
                let at = RectF::new(
                    place.x + part.x as f32 * by_x,
                    place.y + part.y as f32 * by_y,
                    part.width as f32 * by_x,
                    part.height as f32 * by_y,
                );
                pieces.push(Piece::Tile(at, tile));
            }
        }
        pieces
    }
}

/// Paints `piece` as the display's card does (`still_layer.hlsl`), where there is none to do it.
fn paint_piece(canvas: &mut Canvas<'_>, piece: &Piece<'_>, area: RectF) {
    match piece {
        Piece::Plain(at, colour) => canvas.fill_rect(*at, *colour),
        Piece::Squares { at, side, colours } => squares(canvas, *at, area, *side, *colours),
        Piece::Tile(at, tile) => {
            if let Dots::Here(bitmap) = &tile.dots {
                canvas.blit_bitmap(bitmap, *at, 1.0);
            }
        }
    }
}

/// The squares behind a picture that is seen through.
fn squares(
    canvas: &mut Canvas<'_>,
    place: RectF,
    area: RectF,
    side: f32,
    (plain, other): (u32, u32),
) {
    canvas.fill_rect(place, plain);
    let mut canvas = canvas.with_clip(ClipRect::from_rect_f(place));
    let first = |from: f32, start: f32| ((start - from) / side).floor().max(0.0) as i32;
    let last = |end: f32, start: f32| ((end - start) / side).ceil() as i32;
    let columns = first(place.x, area.x)..last(place.right().min(area.right()), place.x);
    for row in first(place.y, area.y)..last(place.bottom().min(area.bottom()), place.y) {
        for column in columns.clone().filter(|column| (column + row) % 2 != 0) {
            let at = RectF::new(
                place.x + column as f32 * side,
                place.y + row as f32 * side,
                side,
                side,
            );
            if canvas.is_visible(at) {
                canvas.fill_rect(at, other);
            }
        }
    }
}

enum Body {
    Opening,
    Sheets(Box<Sheets>),
    Words(Box<Words>),
}

/// What the pointer holds.
#[derive(Clone, Copy)]
enum Hand {
    Bar { grab: f32 },
    Sheet { from: (f32, f32), at: (f32, f32) },
}

/// What the controls tell about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Shown {
    pub percent: u32,
    /// The page that is looked at, and how many there are.
    pub page: Option<(usize, usize)>,
    /// The frame that shows of a picture that moves, and how many there are.
    pub frame: Option<(usize, usize)>,
    /// The file goes on after what is shown.
    pub is_cut: bool,
    pub moves: bool,
    pub plays: bool,
}

/// What changed since it was last asked.
#[derive(Default)]
pub(crate) struct News {
    pub redraw: Option<RectF>,
    pub beside: Option<Vec<PathBuf>>,
    /// It is at rest, and what it was drawn from is gone.
    pub rests: bool,
}

pub(crate) struct StillView {
    path: PathBuf,
    reader: StillReader,
    body: Body,
    failure: Option<Failure>,
    /// What showed until now, and still does until this one is drawn.
    before: Option<Box<StillView>>,
    since: Instant,
    area: RectF,
    scale: f32,
    scroll: SmoothScroller,
    /// The logarithm of the zoom, on its way to where it was sent.
    zoom: DampedSpring,
    /// The point of the area that stays where it is, and what the size follows at the end.
    anchor: (f32, f32),
    /// What was under that point as the zoom began, or since something else moved it.
    held: Option<Held>,
    fit: Fit,
    hand: Option<Hand>,
    over_bar: bool,
    /// How many frames there are, the one that shows, and the one that was asked for.
    frames: usize,
    frame: usize,
    frame_asked: Option<usize>,
    /// Where the bar of the controls is held.
    bar_held: Option<f32>,
    plays: bool,
    /// What the reader was last told: whether it goes on.
    goes_on: bool,
    /// The size and the still point that were asked for while on the way there.
    ahead: Option<(f32, (f32, f32))>,
    /// The display's card shows it.
    on_card: bool,
}

impl StillView {
    /// Opens `path`; `before` goes on showing until there is something of it to see.
    pub(crate) fn open(
        path: PathBuf,
        kind: Kind,
        beside: bool,
        on_card: bool,
        wake: WakeCallback,
        before: Option<Self>,
    ) -> Option<Self> {
        let reader = StillReader::open(path.clone(), kind, beside, on_card, wake)?;
        let before = before.and_then(|mut view| {
            if view.is_seen() {
                view.before = None;
                view.wakes(false);
                Some(Box::new(view))
            } else {
                view.before
            }
        });
        Some(Self {
            path,
            reader,
            body: Body::Opening,
            failure: None,
            before,
            since: Instant::now(),
            area: RectF::new(0.0, 0.0, 1.0, 1.0),
            scale: 1.0,
            scroll: SmoothScroller::new(),
            zoom: DampedSpring::new(0.0, ZOOM),
            anchor: (0.0, 0.0),
            held: None,
            fit: Fit::Whole,
            hand: None,
            over_bar: false,
            frames: 0,
            frame: 0,
            frame_asked: None,
            bar_held: None,
            plays: true,
            goes_on: false,
            ahead: None,
            on_card,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) const fn failure(&self) -> Option<&Failure> {
        self.failure.as_ref()
    }

    pub(crate) const fn area(&self) -> RectF {
        self.area
    }

    /// Something of it is drawn.
    fn is_seen(&self) -> bool {
        match &self.body {
            Body::Opening => false,
            Body::Sheets(sheets) => !sheets.drawn.is_empty(),
            Body::Words(_) => true,
        }
    }

    pub(crate) const fn is_opening(&self) -> bool {
        matches!(self.body, Body::Opening) && self.failure.is_none()
    }

    /// It takes long enough to open for the window to say so.
    pub(crate) fn is_slow(&self) -> bool {
        self.is_opening() && self.since.elapsed() >= SAYS_SO_AFTER
    }

    /// Whether the window has to draw frames for it.
    pub(crate) fn is_moving(&self) -> bool {
        self.zoom.is_moving()
            || self.scroll.is_animating()
            || (self.is_opening() && !self.is_slow())
    }

    /// Whether dots are looked at, and not words.
    pub(crate) const fn is_words(&self) -> bool {
        matches!(self.body, Body::Words(_))
    }

    pub(crate) const fn is_picture(&self) -> bool {
        match &self.body {
            Body::Sheets(sheets) => !sheets.is_column(),
            _ => false,
        }
    }

    pub(crate) fn shown(&self) -> Shown {
        let (zoom, page, is_cut) = match &self.body {
            Body::Opening => (1.0, None, false),
            Body::Sheets(sheets) => (
                sheets.look.zoom(),
                (sheets.is_column() && sheets.look.len() > 1)
                    .then(|| (sheets.look.sheet_now() + 1, sheets.look.len())),
                false,
            ),
            Body::Words(words) => (words.zoom(), None, words.is_cut()),
        };
        Shown {
            percent: (zoom * 100.0).round().max(1.0) as u32,
            page,
            frame: (self.frames > 0)
                .then(|| (self.frame_asked.unwrap_or(self.frame) + 1, self.frames)),
            is_cut,
            moves: self.frames > 0,
            plays: self.plays,
        }
    }

    /// Takes what the reader has to tell.
    pub(crate) fn hear(&mut self, engine: &mut TextEngine) -> News {
        let mut news = News::default();
        while let Some(told) = self.reader.told() {
            match told {
                Told::Opened(opened) => {
                    self.frames = opened.frames;
                    self.begin(opened, engine);
                    if self.is_words() {
                        self.before = None;
                        news.redraw = Some(self.area);
                    }
                }
                Told::Failed(why) => {
                    self.failure = Some(why);
                    self.before = None;
                    news.redraw = Some(self.area);
                }
                Told::Drawn(tile) => {
                    // From before the window drew it itself.
                    if !self.on_card && matches!(tile.dots, Dots::OnCard(_)) {
                        continue;
                    }
                    let Body::Sheets(sheets) = &mut self.body else {
                        continue;
                    };
                    let sheet = tile.want.sheet;
                    self.frame = tile.frame;
                    self.frame_asked = self.frame_asked.filter(|&at| at != tile.frame);
                    if sheets.take(tile) {
                        // A picture that moves redraws itself and nothing around it.
                        let place = if self.before.take().is_some() {
                            self.area
                        } else {
                            sheets.place(sheet, self.area)
                        };
                        news.redraw = Some(news.redraw.map_or(place, |had| union(had, place)));
                    }
                }
                Told::Ended => (self.plays, self.goes_on) = (false, false),
                Told::Beside(files) => news.beside = Some(files),
                Told::Rests => news.rests = true,
            }
        }
        news
    }

    fn begin(&mut self, mut opened: Opened, engine: &mut TextEngine) {
        if let Some(text) = opened.words.take() {
            let mut words = Words::new(text, opened.in_columns, engine);
            words.lay(self.area.width, self.scale, 1.0, 0.0, engine);
            self.body = Body::Words(Box::new(words));
        } else {
            let area = (self.area.width, self.area.height);
            let sheets = Sheets::new(opened, area, self.scale);
            self.fit = sheets.look.fit();
            self.zoom.snap(sheets.look.zoom().ln());
            self.body = Body::Sheets(Box::new(sheets));
        }
        self.bound();
    }

    /// Tells the scroller how much there is to scroll through.
    fn bound(&mut self) {
        let content = match &self.body {
            Body::Opening => 0.0,
            Body::Sheets(sheets) => sheets.look.ends().1 + self.area.height,
            Body::Words(words) => words.height(),
        };
        self.scroll.set_bounds(content, self.area.height);
    }

    /// Fits it to where the window has room for it now, and asks for what is missing. Tells
    /// whether it moved.
    pub(crate) fn settle(&mut self, area: RectF, scale: f32, engine: &mut TextEngine) -> bool {
        if let Some(before) = &mut self.before {
            before.settle(area, scale, engine);
        }
        let moved = area != self.area || scale != self.scale;
        if moved {
            let is_wider = area.width != self.area.width || scale != self.scale;
            let new_scale = scale != self.scale;
            (self.area, self.scale) = (area, scale);
            self.held = None;
            match &mut self.body {
                Body::Opening => {}
                Body::Sheets(sheets) => {
                    if new_scale {
                        let (sizes, gap) = Sheets::measure(sheets.shape, &sheets.natural, scale);
                        sheets.look.set_sheets(sizes, gap);
                    }
                    sheets.look.set_area((area.width, area.height));
                    if !self.zoom.is_moving() {
                        self.zoom.snap(sheets.look.zoom().ln());
                    }
                    let y = sheets.look.at().1;
                    self.bound();
                    self.scroll.jump_to(y);
                }
                Body::Words(words) => {
                    let at = self.scroll.offset();
                    let at = if is_wider {
                        words.lay(area.width, scale, words.zoom(), at, engine)
                    } else {
                        at
                    };
                    self.bound();
                    self.scroll.jump_to(at);
                }
            }
        }
        self.ask();
        moved
    }

    /// Asks for what shows and is not drawn yet.
    fn ask(&mut self) {
        let Body::Sheets(sheets) = &mut self.body else {
            return;
        };
        if self.zoom.is_moving() {
            // Not for each size on the way, but once for the one it goes to: it is sharp as it
            // arrives, or soon after.
            let there = (self.zoom.target, self.anchor);
            if self.ahead.replace(there) != Some(there) {
                let mut look = sheets.look.clone();
                let held = self.held.unwrap_or_else(|| look.hold(there.1));
                look.choose_zoom_of(there.0.exp(), held);
                if self.fit != Fit::Free {
                    look.set_fit(self.fit);
                }
                let wants = sheets.wants_as(&look);
                sheets.pending.clone_from(&wants);
                self.reader.draw(wants);
            }
            return;
        }
        self.ahead = None;
        sheets.drop_far();
        let wants = sheets.wants();
        if wants.iter().any(|want| !sheets.pending.contains(want)) {
            sheets.pending.clone_from(&wants);
            self.reader.draw(wants);
        }
    }

    /// The display's card does not show it: the window draws it from here on.
    pub(crate) fn without_card(&mut self) {
        self.on_card = false;
        self.reader.without_card();
        self.before = None;
        self.ahead = None;
        if let Body::Sheets(sheets) = &mut self.body {
            sheets.drawn.clear();
            sheets.pending.clear();
        }
        self.ask();
    }

    /// Nobody sees it: what was drawn goes, and comes back when somebody does.
    pub(crate) fn rest(&mut self) {
        self.before = None;
        self.wakes(false);
        if let Body::Sheets(sheets) = &mut self.body {
            sheets.drawn.clear();
            sheets.pending.clear();
        }
    }

    /// A picture that moves goes on only while somebody sees it.
    pub(crate) fn wakes(&mut self, is_seen: bool) {
        let goes_on = self.frames > 0 && self.plays && is_seen && self.bar_held.is_none();
        if goes_on != self.goes_on {
            self.goes_on = goes_on;
            self.reader.play(goes_on);
        }
    }

    pub(crate) fn toggle_play(&mut self) {
        self.plays = !self.plays;
    }

    pub(crate) fn step(&mut self, dt: f32, motion: MotionPreference) -> bool {
        self.scroll.set_reduced_motion(motion.is_reduced());
        if self.zoom.is_moving() || self.scroll.is_animating() || self.hand.is_some() {
            self.reader.stir();
        }
        let mut moved = false;
        if self.zoom.is_moving()
            && let Body::Sheets(sheets) = &mut self.body
        {
            self.zoom.step_with_motion(dt, motion);
            let held = self.held.unwrap_or_else(|| sheets.look.hold(self.anchor));
            self.held = Some(held);
            if self.zoom.is_moving() {
                sheets.look.choose_zoom_of(self.zoom.value.exp(), held);
            } else {
                sheets.look.choose_zoom_of(self.zoom.target.exp(), held);
                if self.fit != Fit::Free {
                    sheets.look.set_fit(self.fit);
                    self.zoom.snap(sheets.look.zoom().ln());
                }
            }
            let y = sheets.look.at().1;
            self.bound();
            self.scroll.jump_to(y);
            moved = true;
        }
        let was = (self.scroll.offset(), self.scroll.scrollbar_alpha);
        self.scroll.step(dt);
        if was != (self.scroll.offset(), self.scroll.scrollbar_alpha) {
            moved = true;
            self.follow_scroll();
        }
        moved
    }

    fn follow_scroll(&mut self) {
        let y = self.scroll.offset().round();
        self.held = None;
        if let Body::Sheets(sheets) = &mut self.body {
            sheets.look.scroll_to(sheets.look.at().0, y);
        }
    }

    /// The middle of the area, which stays where it is when a button changes the size.
    fn middle(&self) -> (f32, f32) {
        (self.area.width * 0.5, self.area.height * 0.5)
    }

    /// Sends the size to `zoom`, and lets it follow the window from there on when it is the one
    /// that fits.
    fn send_zoom(&mut self, zoom: f32, fit: Fit, anchor: (f32, f32)) {
        let Body::Sheets(sheets) = &mut self.body else {
            return;
        };
        let natural = Sheets::fits(sheets.shape);
        let is_natural = (zoom / sheets.look.zoom_for(natural) - 1.0).abs() < 0.004;
        self.fit = if fit == Fit::Free && is_natural {
            natural
        } else {
            fit
        };
        if !self.zoom.is_moving() {
            self.zoom.snap(sheets.look.zoom().ln());
        }
        self.zoom.set_target(zoom.ln());
        (self.anchor, self.held) = (anchor, None);
        if !self.zoom.is_moving() {
            sheets.look.set_fit(self.fit);
        }
    }

    fn zoom_words(&mut self, zoom: f32, engine: &mut TextEngine) {
        if let Body::Words(words) = &mut self.body {
            let zoom = zoom.clamp(WORDS.0, WORDS.1);
            let at = words.lay(
                self.area.width,
                self.scale,
                zoom,
                self.scroll.offset(),
                engine,
            );
            self.bound();
            self.scroll.jump_to(at);
        }
    }

    /// Makes it larger by `notches`, or smaller. `at` is the point of the window that stays.
    pub(crate) fn zoom_by(
        &mut self,
        notches: f32,
        at: Option<(f32, f32)>,
        engine: &mut TextEngine,
    ) {
        let anchor = at.map_or_else(
            || self.middle(),
            |(x, y)| (x - self.area.x, y - self.area.y),
        );
        match &self.body {
            Body::Opening => {}
            Body::Words(words) => {
                let next = words.zoom() * WORDS_STEP.powf(notches);
                // On its way it stops at the size it came in.
                let next = if (next - 1.0).abs() < 0.04 { 1.0 } else { next };
                self.zoom_words(next, engine);
            }
            Body::Sheets(sheets) => {
                let from = if self.zoom.is_moving() {
                    self.zoom.target.exp()
                } else {
                    sheets.look.zoom()
                };
                let to = if notches.abs() >= 0.99 {
                    sheets.look.stepped(from, notches > 0.0)
                } else {
                    let (least, most) = sheets.look.bounds();
                    (from * 1.25f32.powf(notches)).clamp(least, most)
                };
                self.send_zoom(to, Fit::Free, anchor);
            }
        }
    }

    /// Dot for dot, or as large as in print.
    pub(crate) fn true_size(&mut self, engine: &mut TextEngine) {
        self.zoom_words(1.0, engine);
        self.send_zoom(1.0, Fit::Free, self.middle());
    }

    pub(crate) fn fit(&mut self, fit: Fit, engine: &mut TextEngine) {
        self.zoom_words(1.0, engine);
        if let Body::Sheets(sheets) = &self.body {
            let zoom = sheets.look.zoom_for(fit);
            self.send_zoom(zoom, fit, self.middle());
        }
    }

    /// The size it opened in.
    pub(crate) fn natural_size(&mut self, engine: &mut TextEngine) {
        let fit = match &self.body {
            Body::Sheets(sheets) => Sheets::fits(sheets.shape),
            _ => Fit::Whole,
        };
        self.fit(fit, engine);
    }

    /// Between the size it opened in and its true one.
    pub(crate) fn toggle_size(&mut self, engine: &mut TextEngine) {
        let is_true = self.shown().percent == 100;
        if is_true {
            self.natural_size(engine);
        } else {
            self.true_size(engine);
        }
    }

    pub(crate) fn follows(&self) -> Fit {
        self.fit
    }

    /// Where the page before or after what is on top begins.
    fn next_top(&self, forward: bool) -> Option<f32> {
        let Body::Sheets(sheets) = &self.body else {
            return None;
        };
        if !sheets.is_column() {
            return None;
        }
        let y = self.scroll.target();
        let mut tops = (0..sheets.look.len()).map(|i| sheets.look.top_of(i));
        if forward {
            tops.find(|&top| top > y + 1.0)
        } else {
            tops.take_while(|&top| top < y - 1.0).last()
        }
    }

    pub(crate) fn can_turn(&self, forward: bool) -> bool {
        self.next_top(forward).is_some()
    }

    /// Goes to the next page or to the one before. `false` when there is none.
    pub(crate) fn turn(&mut self, forward: bool) -> bool {
        let Some(top) = self.next_top(forward) else {
            return false;
        };
        self.scroll.scroll_by(top - self.scroll.target());
        true
    }

    /// Where the first dot of page `i` is, `0..=1` of the way from the first page to the last.
    fn page_now(&self, look: &Look) -> f32 {
        let last = look.len() - 1;
        let y = self.scroll.offset();
        if y >= self.scroll.max_offset - 1.0 {
            return 1.0;
        }
        let at = (0..=last).rev().find(|&i| look.top_of(i) <= y).unwrap_or(0);
        let (top, next) = (look.top_of(at), look.top_of((at + 1).min(last)));
        let gone = if next > top { (y - top) / (next - top) } else { 0.0 };
        (at as f32 + gone.clamp(0.0, 1.0)) / last as f32
    }

    /// Where the bar of the controls is, `0..=1`: at a frame of a picture that moves, at a page, or
    /// at a size between the smallest and the largest.
    pub(crate) fn bar(&self) -> f32 {
        if let Some(held) = self.bar_held {
            return held;
        }
        let Body::Sheets(sheets) = &self.body else {
            return 0.0;
        };
        if self.frames > 0 {
            let at = self.frame_asked.unwrap_or(self.frame);
            return at as f32 / (self.frames - 1).max(1) as f32;
        }
        if sheets.is_column() {
            return if sheets.look.len() > 1 { self.page_now(&sheets.look) } else { 0.0 };
        }
        let (least, most) = sheets.look.bounds();
        ((sheets.look.zoom() / least).ln() / (most / least).ln()).clamp(0.0, 1.0)
    }

    /// Takes the bar to `part` of its length and holds it there. What plays waits meanwhile.
    pub(crate) fn hold_bar(&mut self, part: f32) {
        let part = part.clamp(0.0, 1.0);
        self.bar_held = Some(part);
        let Body::Sheets(sheets) = &self.body else {
            return;
        };
        if self.frames > 0 {
            self.wakes(false);
            self.show_frame((part * (self.frames - 1) as f32).round() as usize);
        } else if sheets.is_column() {
            let page = (part * (sheets.look.len() - 1) as f32).round() as usize;
            let top = sheets.look.top_of(page).min(self.scroll.max_offset);
            if (top - self.scroll.target()).abs() > 0.5 {
                self.scroll.jump_to(top);
                self.follow_scroll();
            }
        } else {
            let (least, most) = sheets.look.bounds();
            let to = least * (most / least).powf(part);
            self.send_zoom(to, Fit::Free, self.middle());
        }
    }

    pub(crate) fn let_go_of_bar(&mut self) {
        self.bar_held = None;
    }

    /// One frame, page or size further on the bar, or back. A picture that moves is held there.
    pub(crate) fn step_bar(&mut self, forward: bool, engine: &mut TextEngine) {
        if self.frames > 0 {
            self.plays = false;
            self.wakes(false);
            let at = self.frame_asked.unwrap_or(self.frame);
            let to = if forward { at + 1 } else { at.saturating_sub(1) };
            self.show_frame(to.min(self.frames - 1));
        } else if self.is_picture() {
            self.zoom_by(if forward { 1.0 } else { -1.0 }, None, engine);
        } else {
            self.turn(forward);
        }
    }

    fn show_frame(&mut self, at: usize) {
        if self.frame_asked.unwrap_or(self.frame) != at {
            self.frame_asked = Some(at);
            self.reader.go_to(at);
        }
    }

    /// Scrolls sideways. `false` when all of it shows already.
    fn slide(&mut self, dx: f32) -> bool {
        let Body::Sheets(sheets) = &mut self.body else {
            return false;
        };
        let (x, y) = sheets.look.at();
        sheets.look.scroll_to((x + dx).round(), y);
        self.held = None;
        sheets.look.ends().0 > 0.0
    }

    /// An arrow to the side. `false` when it has nowhere to go, and means the next file.
    pub(crate) fn arrow_sideways(&mut self, forward: bool) -> bool {
        let step = ARROW_DIP * self.scale;
        self.slide(if forward { step } else { -step })
    }

    pub(crate) fn arrow_up_down(&mut self, down: bool) {
        let step = match &self.body {
            Body::Words(words) => words.row_height() * 3.0,
            _ => ARROW_DIP * self.scale,
        };
        self.scroll.scroll_by(if down { step } else { -step });
    }

    /// A window further, with a little of what was there before.
    pub(crate) fn screen(&mut self, down: bool) {
        let step = (self.area.height * 0.88).round();
        self.scroll.scroll_by(if down { step } else { -step });
    }

    pub(crate) fn go_to_end(&mut self, last: bool) {
        let to = if last { self.scroll.max_offset } else { 0.0 };
        // A long way is not flown over.
        if (to - self.scroll.offset()).abs() > self.area.height * 6.0 {
            self.scroll.jump_to(to);
            self.follow_scroll();
        } else {
            self.scroll.scroll_by(to - self.scroll.target());
        }
    }

    /// Turns the wheel over it. It zooms a picture and scrolls the rest; with Ctrl it always zooms.
    pub(crate) fn wheel(
        &mut self,
        at: (f32, f32),
        (dx, dy): (f32, f32),
        (ctrl, shift): (bool, bool),
        engine: &mut TextEngine,
    ) {
        if dy != 0.0 && (ctrl || (self.is_picture() && !shift)) {
            self.zoom_by(dy, Some(at), engine);
            return;
        }
        let notch = NOTCH_DIP * self.scale;
        let (dx, dy) = if shift { (dx - dy, 0.0) } else { (dx, dy) };
        if dx != 0.0 {
            self.slide(dx * notch);
        }
        if dy != 0.0 {
            self.scroll.scroll_by(-dy * notch);
        }
    }

    fn thumb(&self) -> Option<RectF> {
        overlay_scrollbar_thumb(
            self.area,
            self.scroll.offset(),
            self.scroll.max_offset,
            true,
            self.scale,
        )
    }

    fn is_on_bar(&self, x: f32, y: f32) -> bool {
        self.scroll.max_offset > 0.5
            && self.area.contains(x, y)
            && x >= self.area.right() - BAR_DIP * self.scale
    }

    /// The pointer goes over it. Tells whether that shows.
    pub(crate) fn hover(&mut self, x: f32, y: f32) -> bool {
        let over_bar = self.is_on_bar(x, y);
        let changed = over_bar != self.over_bar;
        if changed && !over_bar {
            // From here on it fades by itself.
            self.scroll.scrollbar_alpha = 1.0;
        }
        self.over_bar = over_bar;
        changed
    }

    /// Takes hold of the scrollbar, or of what is larger than the window. `false` when there is
    /// nothing to hold.
    pub(crate) fn press(&mut self, x: f32, y: f32) -> bool {
        if self.is_on_bar(x, y)
            && let Some(thumb) = self.thumb()
        {
            let is_on_thumb = y >= thumb.y && y < thumb.bottom();
            let grab = if is_on_thumb {
                y - thumb.y
            } else {
                thumb.height * 0.5
            };
            self.hand = Some(Hand::Bar { grab });
            self.drag(x, y);
            return true;
        }
        if self.area.contains(x, y)
            && let Body::Sheets(sheets) = &self.body
            && sheets.look.ends() != (0.0, 0.0)
        {
            self.hand = Some(Hand::Sheet {
                from: (x, y),
                at: sheets.look.at(),
            });
            return true;
        }
        false
    }

    pub(crate) fn drag(&mut self, x: f32, y: f32) {
        match self.hand {
            None => {}
            Some(Hand::Bar { grab }) => {
                let to = overlay_scrollbar_offset_at(
                    self.area.height,
                    self.scroll.max_offset,
                    y - self.area.y,
                    grab,
                    self.scale,
                );
                self.scroll.jump_to(to);
                self.follow_scroll();
            }
            Some(Hand::Sheet { from, at }) => {
                if let Body::Sheets(sheets) = &mut self.body {
                    sheets
                        .look
                        .scroll_to((at.0 + from.0 - x).round(), (at.1 + from.1 - y).round());
                    self.held = None;
                    let y = sheets.look.at().1;
                    self.scroll.jump_to(y);
                }
            }
        }
    }

    pub(crate) fn let_go(&mut self) {
        self.hand = None;
    }

    /// What the display's card has to show, the first at the bottom. `None` while there are only
    /// words, or nothing.
    pub(crate) fn pieces(&self, dark: bool) -> Option<Vec<Piece<'_>>> {
        if !self.is_seen()
            && let Some(before) = &self.before
        {
            return before.pieces(dark);
        }
        match &self.body {
            Body::Sheets(sheets) => Some(sheets.pieces(self.area, self.scale, dark)),
            _ => None,
        }
    }

    /// Where the bars that tell how far it is scrolled are. They do not meet.
    pub(crate) fn bars(&self) -> [RectF; 2] {
        let RectF {
            x,
            y,
            width,
            height,
        } = self.area;
        let bar = (BAR_DIP * self.scale).ceil().min(width).min(height);
        [
            RectF::new(x + width - bar, y, bar, height),
            RectF::new(x, y + height - bar, width - bar, bar),
        ]
    }

    /// Draws it, or only its bars when the display's card shows the rest `below`.
    pub(crate) fn paint(
        &self,
        canvas: &mut Canvas<'_>,
        engine: &mut TextEngine,
        tokens: &ThemeTokens,
        below: bool,
    ) {
        let mut canvas = canvas.with_clip(ClipRect::from_rect_f(self.area));
        if !self.is_seen()
            && let Some(before) = &self.before
        {
            before.paint(&mut canvas, engine, tokens, below);
            return;
        }
        match &self.body {
            Body::Opening => return,
            Body::Sheets(sheets) => {
                if !below {
                    for piece in sheets.pieces(self.area, self.scale, tokens.dark) {
                        paint_piece(&mut canvas, &piece, self.area);
                    }
                }
                let (ends, at) = (sheets.look.ends(), sheets.look.at());
                if ends.0 > 0.0 && self.scroll.scrollbar_alpha > 0.0 {
                    draw_overlay_scrollbar_horizontal(
                        &mut canvas,
                        self.area,
                        at.0,
                        ends.0,
                        self.scroll.scrollbar_alpha,
                        false,
                        tokens,
                        self.scale,
                    );
                }
            }
            Body::Words(words) => {
                let at = self.scroll.offset().round();
                words.paint(&mut canvas, engine, self.area, at, tokens.primary);
            }
        }
        let held = matches!(self.hand, Some(Hand::Bar { .. }));
        let is_hot = self.over_bar || held;
        let alpha = if is_hot {
            1.0
        } else {
            self.scroll.scrollbar_alpha
        };
        if self.scroll.max_offset > 0.5 && alpha > 0.0 {
            draw_overlay_scrollbar(
                &mut canvas,
                self.area,
                self.scroll.offset(),
                self.scroll.max_offset,
                alpha,
                is_hot,
                tokens,
                self.scale,
            );
        }
    }
}

fn union(a: RectF, b: RectF) -> RectF {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    RectF::new(
        x,
        y,
        a.right().max(b.right()) - x,
        a.bottom().max(b.bottom()) - y,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::IconBitmap;

    fn sheets(shape: Shape, sizes: Vec<(f32, f32)>) -> Sheets {
        let opened = Opened {
            shape,
            sheets: sizes,
            words: None,
            in_columns: false,
            frames: 0,
        };
        Sheets::new(opened, (1_000.0, 600.0), 1.0)
    }

    fn tile(want: Want) -> Tile {
        let Part { width, height, .. } = want.part;
        let dots = vec![0xFF_00FF00; (width * height) as usize];
        let dots = Dots::Here(IconBitmap::new(width, height, dots));
        Tile::new(want, dots, Through::No)
    }

    fn tiles(pieces: &[Piece<'_>]) -> usize {
        let is_tile = |piece: &&Piece<'_>| matches!(piece, Piece::Tile(..));
        pieces.iter().filter(is_tile).count()
    }

    fn draw_all(sheets: &mut Sheets) {
        for want in sheets.wants() {
            assert!(sheets.take(tile(want)));
        }
    }

    /// A view of `sheets` opened from a file that is not there, whose reader says nothing.
    fn view(
        shape: Shape,
        sizes: Vec<(f32, f32)>,
        frames: usize,
        engine: &mut TextEngine,
    ) -> StillView {
        let path = PathBuf::from("not there.gif");
        let wake: WakeCallback = std::sync::Arc::new(|| {});
        let view = StillView::open(path, Kind::Picture, false, false, wake, None);
        let mut view = view.expect("a reader");
        view.body = Body::Sheets(Box::new(sheets(shape, sizes)));
        view.frames = frames;
        view.settle(RectF::new(0.0, 0.0, 1_000.0, 600.0), 1.0, engine);
        view
    }

    #[test]
    fn the_bar_stands_where_the_file_is_and_takes_it_there() {
        let mut engine = TextEngine::default();
        let mut gif = view(Shape::Picture, vec![(480.0, 270.0)], 41, &mut engine);
        assert_eq!(gif.bar(), 0.0);
        gif.hold_bar(0.5);
        assert_eq!((gif.bar(), gif.frame_asked), (0.5, Some(20)));
        gif.let_go_of_bar();
        gif.step_bar(true, &mut engine);
        assert_eq!((gif.bar(), gif.plays), (21.0 / 40.0, false));
        // Neither end is passed.
        gif.hold_bar(2.0);
        gif.let_go_of_bar();
        gif.step_bar(true, &mut engine);
        assert_eq!(gif.bar(), 1.0);

        let mut photo = view(Shape::Picture, vec![(6_000.0, 4_000.0)], 0, &mut engine);
        let before = photo.bar();
        photo.hold_bar(0.9);
        assert_eq!(photo.bar(), 0.9);
        photo.let_go_of_bar();
        photo.step_bar(false, &mut engine);
        assert!(before < 0.9 && photo.bar() < 0.95);

        let mut book = view(Shape::Pages, vec![(600.0, 800.0); 24], 0, &mut engine);
        assert_eq!(book.bar(), 0.0);
        book.hold_bar(1.0);
        assert_eq!(book.shown().page, Some((24, 24)));
    }

    #[test]
    fn a_large_picture_is_asked_for_once_and_as_small_as_it_shows() {
        let mut photo = sheets(Shape::Picture, vec![(6_000.0, 4_000.0)]);
        let wants = photo.wants();
        assert_eq!(wants.len(), 1);
        assert_eq!(wants[0].whole, (900, 600));
        draw_all(&mut photo);
        assert!(
            photo.wants().is_empty(),
            "nothing more is asked for at rest"
        );
    }

    #[test]
    fn zoomed_in_only_what_shows_is_asked_for_and_the_whole_stays_behind_it() {
        let mut photo = sheets(Shape::Picture, vec![(6_000.0, 4_000.0)]);
        draw_all(&mut photo);
        photo.look.choose_zoom(1.0, (500.0, 300.0));
        let wants = photo.wants();
        assert_eq!(wants.len(), 1);
        assert_eq!(wants[0].whole, (6_000, 4_000));
        let Part { width, height, .. } = wants[0].part;
        assert!(width < 2_000 && height < 1_500, "{width}x{height}");
        draw_all(&mut photo);
        assert!(photo.drawn[&0].whole.is_some());
        // A little to the side needs nothing new.
        let (x, y) = photo.look.at();
        photo.look.scroll_to(x + 40.0, y);
        assert!(photo.wants().is_empty());
    }

    #[test]
    fn on_the_way_to_a_zoom_the_sharp_part_is_asked_for_where_it_ends() {
        let mut photo = sheets(Shape::Picture, vec![(6_000.0, 4_000.0)]);
        draw_all(&mut photo);
        let mut there = photo.look.clone();
        there.choose_zoom(1.0, (500.0, 300.0));
        let wants = photo.wants_as(&there);
        assert_eq!(wants.len(), 1);
        assert_eq!(wants[0].whole, (6_000, 4_000));
        // It comes half way there, and shows over the one that is there already.
        photo.look.choose_zoom(0.5, (500.0, 300.0));
        assert!(photo.take(tile(wants[0])));
        let area = RectF::new(0.0, 0.0, 1_000.0, 600.0);
        assert_eq!(tiles(&photo.pieces(area, 1.0, true)), 2);
        // As it arrives nothing is missing, and only the sharp one is drawn.
        photo.look.choose_zoom(1.0, (500.0, 300.0));
        photo.drop_far();
        assert!(photo.wants().is_empty());
        assert_eq!(tiles(&photo.pieces(area, 1.0, true)), 1);
    }

    #[test]
    fn a_sharp_part_goes_when_the_whole_is_as_sharp() {
        let mut photo = sheets(Shape::Picture, vec![(6_000.0, 4_000.0)]);
        draw_all(&mut photo);
        let fits = photo.look.zoom();
        photo.look.choose_zoom(1.0, (500.0, 300.0));
        draw_all(&mut photo);
        assert!(photo.drawn[&0].detail.is_some());
        photo.look.choose_zoom(fits, (500.0, 300.0));
        let area = RectF::new(0.0, 0.0, 1_000.0, 600.0);
        assert_eq!(tiles(&photo.pieces(area, 1.0, true)), 1);
        photo.drop_far();
        assert!(photo.drawn[&0].detail.is_none());
        assert!(photo.wants().is_empty());
    }

    #[test]
    fn what_is_far_from_the_page_in_view_does_not_stay_in_memory() {
        let mut pages = sheets(Shape::Pages, vec![(794.0, 1_123.0); 300]);
        draw_all(&mut pages);
        for i in [40, 41, 120, 299] {
            let y = pages.look.top_of(i);
            pages.look.scroll_to(0.0, y);
            pages.drop_far();
            draw_all(&mut pages);
            assert!(pages.drawn.len() <= 4, "{} pages", pages.drawn.len());
            assert!(pages.wants().is_empty());
        }
    }

    #[test]
    fn a_smaller_drawing_that_comes_late_does_not_take_the_place_of_the_right_one() {
        let mut pages = sheets(Shape::Pages, vec![(794.0, 1_123.0); 2]);
        draw_all(&mut pages);
        let whole = (100, 141);
        let late = Want {
            sheet: 0,
            whole,
            part: Part::whole(whole),
        };
        assert!(!pages.take(tile(late)));
        assert_eq!(
            pages.drawn[&0].whole.as_ref().unwrap().want.whole,
            (794, 1_123)
        );
    }

    #[test]
    fn a_page_is_drawn_where_it_stands_and_nothing_next_to_it() {
        let mut pages = sheets(Shape::Pages, vec![(400.0, 300.0)]);
        draw_all(&mut pages);
        let mut pixels = vec![0u32; 1_000 * 600];
        let area = RectF::new(0.0, 0.0, 1_000.0, 600.0);
        let mut canvas = Canvas::new(&mut pixels, 1_000, 600);
        for piece in pages.pieces(area, 1.0, true) {
            paint_piece(&mut canvas, &piece, area);
        }
        let dot = |x: usize, y: usize| pixels[y * 1_000 + x];
        assert_eq!(dot(500, 300), 0xFF_00FF00);
        assert_eq!(dot(280, 300), 0);
        assert_eq!(dot(500, 140), 0);
    }

    #[test]
    fn squares_show_behind_a_picture_that_is_seen_through() {
        let mut pixels = vec![0u32; 200 * 100];
        let area = RectF::new(0.0, 0.0, 200.0, 100.0);
        let place = RectF::new(20.0, 10.0, 100.0, 50.0);
        squares(
            &mut Canvas::new(&mut pixels, 200, 100),
            place,
            area,
            9.0,
            (0xFF_FFFFFF, 0xFF_E9E9EC),
        );
        let dot = |x: usize, y: usize| pixels[y * 200 + x];
        assert_eq!(dot(24, 14), 0xFF_FFFFFF);
        assert_eq!(dot(33, 14), 0xFF_E9E9EC);
        assert_eq!(dot(19, 14), 0);
        assert_eq!(dot(121, 14), 0);
    }

    /// Paints the window with each of the files `MAKO_MEDIA_SNAPSHOT` names, one from the other by
    /// `;`, light and dark, at 100% and 200%, into `MAKO_MEDIA_SNAPSHOT_DIR`.
    #[test]
    #[ignore = "asks for files of its own and writes pictures"]
    fn how_it_looks() {
        use mako_ui::widgets::chrome::Lights;
        use shell_ports::FontSourcePort;

        use crate::media::ui::layout::{Control, Layout, LayoutInput, StillControls, StillKind};
        use crate::media::ui::scene::tests::view;
        use crate::media::ui::scene::{MediaScene, MediaView};

        let files = std::env::var("MAKO_MEDIA_SNAPSHOT").unwrap();
        let to = PathBuf::from(std::env::var_os("MAKO_MEDIA_SNAPSHOT_DIR").unwrap());
        let mut scene = MediaScene::new(&crate::finder_fonts::Win32FontSource.load_ui_fonts());
        for file in files.split(';').map(PathBuf::from) {
            for (dark, scale) in [(true, 1.0f32), (false, 1.0), (false, 2.0)] {
                let kind = crate::media::still::kind_of_file(&file);
                let wake: crate::media::WakeCallback = std::sync::Arc::new(|| {});
                let mut still =
                    StillView::open(file.clone(), kind, false, false, wake, None).unwrap();
                let (width, height) = ((900.0 * scale) as u32, (560.0 * scale) as u32);
                let layout = Layout::compute(LayoutInput {
                    width,
                    height,
                    dpi_scale: scale,
                    full_screen: false,
                    has_media: false,
                    has_video: false,
                    still: Some(StillControls {
                        can_previous: false,
                        can_next: true,
                        kind: StillKind::Picture,
                    }),
                    hud_alpha: 1.0,
                    playlist_progress: 0.0,
                    playlist_len: 1,
                    playlist_scroll_px: 0.0,
                });
                let mut quiet = 0;
                while quiet < 40 {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    let news = still.hear(scene.engine());
                    still.settle(layout.still_area(false), scale, scene.engine());
                    let waits = news.redraw.is_some() || still.is_opening();
                    quiet = if waits { 0 } else { quiet + 1 };
                }
                let (tokens, lights) = (ThemeTokens::new(dark), Lights::default());
                let mut pixels = vec![0u32; (width * height) as usize];
                let title = file.file_name().unwrap().to_string_lossy();
                let view = MediaView {
                    title: &title,
                    still: Some(&still),
                    hovered: Some(Control::ZoomIn),
                    ..view(&tokens, &lights)
                };
                let size = (width as usize, height as usize);
                scene.paint(&mut pixels, size, &layout, &view);
                // The glass behind the window, as one colour.
                let behind = if dark { 40 } else { 225 };
                let rgb: Vec<u8> = pixels
                    .iter()
                    .flat_map(|p| {
                        let [b, g, r, a] = p.to_le_bytes().map(u32::from);
                        [r, g, b].map(|v| (v + behind * (255 - a) / 255).min(255) as u8)
                    })
                    .collect();
                let theme = if dark { "dark" } else { "light" };
                let name = format!("{title}-{theme}-{scale}.png");
                let png = crate::test_png::encode_png(width, height, &rgb);
                std::fs::write(to.join(name), png).unwrap();
            }
        }
    }
}
