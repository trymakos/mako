//! Two pages side by side in one window.
//!
//! A pair is of two tabs of the window: with either in front, both are seen, each in its half of
//! where a page goes. The one in front is the window's as ever, with the field, the toolbar and the
//! keys, and [`Layout::page`] is its half. The other goes on beside it until it is clicked: then it
//! is the one in front, and nothing moves.
//!
//! A pair is made by dragging a tab to a side of the page (which makes room for it before it is let
//! go), from the menu of a tab or of a link, or by keys. It ends when it is asked to, or when one of
//! the two closes, leaves the window or goes to another group.

use std::time::{Duration, Instant};

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::with_alpha;
use mako_ui::geom::RectF;
use mako_ui::sdf::rounded_rect_sdf;
use mako_ui::text::{FontFace, TextEngine};
use mako_ui::tokens::{ThemeTokens as Palette, Typography};
use shell_core::IconBitmap;
use shell_core::sonari::is_own_page;

use super::layout::Layout;
use super::web::Bounds;
use super::{Damage, SonariApp, Surface, TabDrag};
use crate::app_window::MakoAppWindow;

/// Around the pages and between them, in DIPs.
const MARGIN: f32 = 6.0;
const GAP: f32 = 10.0;
/// How round the corners of a page are.
pub(super) const CORNER: f32 = 9.0;
/// The line around the page in front, and the one around the other.
const RING: f32 = 2.0;
const HAIR: f32 = 1.0;
/// How far these go on under a page of the engine's, whose round corners are cut a little short.
const UNDER: f32 = 1.5;
/// Each page is at least this wide where there is room for it.
const LEAST: f32 = 280.0;
/// The handle on the line between them.
const HANDLE: (f32, f32) = (4.0, 36.0);
/// Near the middle, the line stays in it.
const MIDDLE: f32 = 10.0;
/// How much of the page's width, at each side, is where a tab let go is beside the other, and the
/// most that is.
const SIDE: f32 = 0.22;
const SIDE_MOST: f32 = 220.0;
/// How long a tab is held at a side before the page makes room for it: it may be on its way out.
const LOOK: Duration = Duration::from_millis(140);

/// Two tabs side by side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pair {
    pub(super) left: u64,
    pub(super) right: u64,
    /// How much of the width the left one has.
    pub(super) share: f32,
}

impl Pair {
    fn other(&self, id: u64) -> Option<u64> {
        if self.left == id {
            Some(self.right)
        } else {
            (self.right == id).then_some(self.left)
        }
    }
}

/// What a menu asks of two pages side by side.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Halving {
    /// A new tab beside the one in front.
    Divide,
    /// This tab beside the one in front.
    Beside(u64),
    /// Those of this tab change sides, or are each alone again.
    Swap(u64),
    Part(u64),
    /// This link beside the page it is in.
    Link(String),
}

/// How a tab stands with having another beside it, for its menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Halved {
    #[default]
    Never,
    /// Alone in front.
    Front,
    /// Alone, behind the one in front.
    Back,
    Paired,
}

/// Where the two go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Cut {
    /// All a page would have alone.
    pub(super) whole: RectF,
    pub(super) left: RectF,
    pub(super) right: RectF,
    /// What is between them, where they are made wider and narrower.
    pub(super) gap: RectF,
    /// The one in front is the right one.
    pub(super) front_right: bool,
    /// The place of the other's tab in its row.
    pub(super) other: usize,
}

/// The width there is for the two, and the least each has of it.
fn room(whole: RectF, s: f32) -> (f32, f32) {
    let room = (whole.width - 2.0 * (MARGIN * s).round() - (GAP * s).round()).max(0.0);
    (room, (LEAST * s).min(room * 0.4))
}

pub(super) fn cut(whole: RectF, share: f32, front_right: bool, s: f32) -> Cut {
    let (margin, gap) = ((MARGIN * s).round(), (GAP * s).round());
    let (room, least) = room(whole, s);
    let first = (room * share).clamp(least, (room - least).max(least)).round();
    let (y, h) = (whole.y + margin, (whole.height - 2.0 * margin).max(0.0));
    let left = RectF::new(whole.x + margin, y, first, h);
    let gap = RectF::new(left.right(), y, gap, h);
    Cut { whole, left, right: RectF::new(gap.right(), y, (room - first).max(0.0), h), gap, front_right, other: 0 }
}

/// The share of the left one with the line's middle at `x`.
fn share_at(whole: RectF, x: f32, s: f32) -> f32 {
    let (room, least) = room(whole, s);
    let first = x - whole.x - (MARGIN * s).round() - (GAP * s).round() * 0.5;
    if room <= 0.0 || (first - room * 0.5).abs() <= MIDDLE * s {
        return 0.5;
    }
    first.clamp(least, (room - least).max(least)) / room
}

/// The side of `whole` that `(x, y)` is at, the right one being `true`.
fn side_at(whole: RectF, x: f32, y: f32, s: f32) -> Option<bool> {
    let wide = (whole.width * SIDE).min(SIDE_MOST * s);
    if !whole.contains(x, y) || x >= whole.x + wide && x < whole.right() - wide {
        return None;
    }
    Some(x >= whole.right() - wide)
}

/// Where the tab at `from` goes to be next to the one at `other`, after it or before.
fn place_by(from: usize, other: usize, after: bool) -> usize {
    match after {
        true => other + usize::from(from > other),
        false => other - usize::from(from < other),
    }
}

impl Cut {
    fn front(&self) -> RectF {
        if self.front_right { self.right } else { self.left }
    }

    pub(super) fn beside(&self) -> RectF {
        if self.front_right { self.left } else { self.right }
    }
}

impl Layout {
    /// The page in front has its half of where a page goes. While a bar slides the pages stay as big
    /// as they are `held`.
    pub(super) fn divide(&mut self, share: f32, front_right: bool, other: usize, held: Option<(i32, i32)>) {
        let whole = self.page;
        let room = held.map_or(whole, |(w, h)| RectF::new(whole.x, whole.y, w as f32, h as f32));
        let cut = Cut { whole, other, ..cut(room, share, front_right, self.scale) };
        self.page = cut.front();
        self.cut = Some(cut);
    }

    /// All a page has when it is alone.
    pub(super) fn whole(&self) -> RectF {
        self.cut.map_or(self.page, |cut| cut.whole)
    }

    /// The half of the page that is not in front.
    pub(super) fn beside(&self) -> Option<RectF> {
        self.cut.map(|cut| cut.beside())
    }
}

/// A tab held at a side of the page.
#[derive(Debug)]
struct Tried {
    right: bool,
    since: Instant,
    /// The pairs there were, once the page made room.
    before: Option<Vec<Pair>>,
}

/// The pairs of a window.
#[derive(Default)]
pub(super) struct Halves {
    pairs: Vec<Pair>,
    /// The line between the two is held, this far from its middle.
    held: Option<f32>,
    /// The pointer is on it.
    lit: bool,
    tried: Option<Tried>,
    /// One of Sonari's own pages as it was last seen in front, for while it is beside the other.
    shot: Option<(u64, bool, IconBitmap)>,
}

impl Halves {
    pub(super) fn of(&self, id: u64) -> Option<Pair> {
        self.pairs.iter().copied().find(|pair| pair.other(id).is_some())
    }

    /// The tab beside tab `id`, when it is of a pair.
    pub(super) fn partner(&self, id: u64) -> Option<u64> {
        self.of(id)?.other(id)
    }

    /// The side of tab `id` another goes to, the right one being `true`: `id` stays where it is, and the
    /// other takes the place of the one there.
    fn free_side(&self, id: u64) -> bool {
        self.of(id).is_none_or(|pair| pair.left == id)
    }

    /// `left` and `right` are side by side from now on, and no longer beside any other. The line stays
    /// where `keep`, one of the two, had it.
    fn join(&mut self, left: u64, right: u64, keep: u64) {
        let share = self.of(keep).map_or(0.5, |pair| pair.share);
        self.pairs.retain(|pair| [left, right].iter().all(|&id| pair.other(id).is_none()));
        self.pairs.push(Pair { left, right, share });
    }

    fn part(&mut self, id: u64) -> bool {
        let before = self.pairs.len();
        self.pairs.retain(|pair| pair.other(id).is_none());
        self.pairs.len() != before
    }

    fn swap(&mut self, id: u64) {
        if let Some(pair) = self.pairs.iter_mut().find(|pair| pair.other(id).is_some()) {
            (pair.left, pair.right, pair.share) = (pair.right, pair.left, 1.0 - pair.share);
        }
    }

    pub(super) fn is_held(&self) -> bool {
        self.held.is_some()
    }

    /// Whether the pointer moves the line between the two, or could.
    pub(super) fn on_line(&self) -> bool {
        self.lit || self.is_held()
    }

    /// Whether a tab waits at a side for the page to make room.
    pub(super) fn waits(&self) -> bool {
        self.tried.as_ref().is_some_and(|tried| tried.before.is_none())
    }

    /// What is around the two and between them.
    pub(super) fn draw_floor(&self, canvas: &mut Canvas<'_>, cut: &Cut, floor: u32, palette: &Palette, s: f32) {
        for rect in around(cut) {
            canvas.fill_rect(rect, floor);
        }
        let (w, h) = ((HANDLE.0 * s).round(), (HANDLE.1 * s).round().min(cut.gap.height));
        let handle = RectF::new((cut.gap.center_x() - w * 0.5).round(), (cut.gap.center_y() - h * 0.5).round(), w, h);
        let ink = with_alpha(palette.primary | 0xFF00_0000, if self.on_line() { 0.55 } else { 0.22 });
        canvas.fill_rounded_rect(handle, w * 0.5, ink);
    }

    /// The page beside, when it is one of Sonari's own: as it was last seen, or only its name.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_beside(&self, canvas: &mut Canvas<'_>, text: &mut TextEngine, rect: RectF, tab: u64, name: &str, dark: bool, palette: &Palette, s: f32) {
        canvas.fill_rect(rect, palette.background | 0xFF00_0000);
        // While the line between them moves it stays as big as it was; one of the whole window is no
        // picture of a half.
        let near = |shot: &IconBitmap| (shot.width as f32 - rect.width).abs() <= rect.width * 0.4;
        if let Some((_, _, shot)) = self.shot.as_ref().filter(|(id, was_dark, shot)| *id == tab && *was_dark == dark && near(shot)) {
            let mut half = canvas.with_clip(ClipRect::from_rect_f(rect));
            return half.blit_bitmap(shot, RectF::new(rect.x, rect.y, shot.width as f32, shot.height as f32), 1.0);
        }
        let size = (Typography::PAGE_TITLE * s).round();
        let line = RectF::new(rect.x, rect.center_y() - size, rect.width, size * 2.0);
        text.draw_text_centered(canvas, name, line, FontFace::Semibold, size, palette.secondary);
    }

    /// The round corners of the two, and the line around each. `engines` says whether the one in
    /// front, and the one beside, are pages of the engine's, which lie over what is drawn here.
    pub(super) fn draw_edges(canvas: &mut Canvas<'_>, cut: &Cut, engines: (bool, bool), floor: u32, palette: &Palette, s: f32) {
        let radius = CORNER * s;
        for (rect, engines, wide, ink) in [
            (cut.beside(), engines.1, HAIR, palette.separator),
            (cut.front(), engines.0, RING, palette.blue | 0xFF00_0000),
        ] {
            canvas.round_corners(rect, radius, floor);
            ring(canvas, rect, radius, (wide * s).round().max(1.0), if engines { UNDER * s } else { 0.5 }, ink);
        }
    }
}

/// What the two leave of the whole.
fn around(cut: &Cut) -> [RectF; 5] {
    let (whole, left, right) = (cut.whole, cut.left, cut.right);
    let between = |x: f32, to: f32| RectF::new(x, left.y, (to - x).max(0.0), left.height);
    [
        RectF::new(whole.x, whole.y, whole.width, left.y - whole.y),
        RectF::new(whole.x, left.bottom(), whole.width, (whole.bottom() - left.bottom()).max(0.0)),
        between(whole.x, left.x),
        between(left.right(), right.x),
        between(right.right(), whole.right()),
    ]
}

/// A line `wide` around `rect`, whose corners are `radius` round, outside it but for `under` at the
/// corners.
fn ring(canvas: &mut Canvas<'_>, rect: RectF, radius: f32, wide: f32, under: f32, argb: u32) {
    let corner = radius.ceil();
    let (across, down) = ((rect.width - 2.0 * corner).max(0.0), (rect.height - 2.0 * corner).max(0.0));
    for y in [rect.y - wide, rect.bottom()] {
        canvas.fill_rect(RectF::new(rect.x + corner, y, across, wide), argb);
    }
    for x in [rect.x - wide, rect.right()] {
        canvas.fill_rect(RectF::new(x, rect.y + corner, wide, down), argb);
    }
    let side = corner + wide;
    for (x, y) in [
        (rect.x - wide, rect.y - wide),
        (rect.right() - corner, rect.y - wide),
        (rect.x - wide, rect.bottom() - corner),
        (rect.right() - corner, rect.bottom() - corner),
    ] {
        canvas.fill_sdf(RectF::new(x, y, side, side), argb, |px, py| {
            let out = rounded_rect_sdf(px, py, rect, radius).0;
            (out - wide).max(-out - under)
        });
    }
}

pub(super) fn as_bounds(rect: RectF) -> Bounds {
    Bounds { x: rect.x as i32, y: rect.y as i32, width: rect.width as i32, height: rect.height as i32 }
}

impl SonariApp {
    /// The two tabs seen now, and whether the one in front is the right one.
    pub(super) fn pair_shown(&self) -> Option<(Pair, bool)> {
        if self.full_screen.is_some() || self.overview || self.is_app() || self.is_settings() || self.is_locked() {
            return None;
        }
        let id = self.tabs.active_id()?;
        let pair = self.halves.of(id)?;
        self.tabs.index_of(pair.other(id)?)?;
        Some((pair, pair.right == id))
    }

    /// The tab seen beside the one in front.
    pub(super) fn beside_tab(&self) -> Option<u64> {
        self.pair_shown().map(|(pair, right)| if right { pair.left } else { pair.right })
    }

    /// The engine's page seen beside the one in front.
    pub(super) fn beside_page(&self) -> Option<u64> {
        self.beside_tab().filter(|&id| self.surface_of(id) == Surface::Web)
    }

    /// Where each page of a pair goes, in what a page has now.
    pub(super) fn half_bounds(&self, whole: Bounds) -> Vec<(u64, Bounds)> {
        if self.full_screen.is_some() {
            return Vec::new();
        }
        let whole = RectF::new(whole.x as f32, whole.y as f32, whole.width as f32, whole.height as f32);
        let of = |pair: &Pair| {
            let cut = cut(whole, pair.share, false, self.scale);
            [(pair.left, as_bounds(cut.left)), (pair.right, as_bounds(cut.right))]
        };
        self.halves.pairs.iter().flat_map(of).collect()
    }

    /// Pairs whose tabs are no longer together are none. Called before everything is laid out.
    pub(super) fn keep_pairs(&mut self) {
        let mut pairs = std::mem::take(&mut self.halves.pairs);
        pairs.retain(|pair| self.tabs.group_of(pair.left).is_some_and(|group| self.tabs.group_of(pair.right) == Some(group)));
        self.halves.pairs = pairs;
        // The page that was in front is one of Sonari's own, and is beside the other now.
        let beside = self.beside_tab().filter(|&id| self.surface_of(id) != Surface::Web);
        if self.halves.shot.as_ref().is_some_and(|(id, ..)| beside != Some(*id)) {
            self.halves.shot = None;
        }
        if let Some((id, page)) = self.front_drawn.filter(|&(id, _)| beside == Some(id)) {
            let width = self.width as usize;
            let (x, y, w, h) = (page.x as usize, page.y as usize, page.width as usize, page.height as usize);
            if x + w <= width && self.frame.len() >= width * (y + h) {
                let rows = (y..y + h).flat_map(|row| &self.frame[row * width + x..row * width + x + w]).copied().collect();
                self.halves.shot = Some((id, self.dark(), IconBitmap::new(w as u32, h as u32, rows)));
            }
        }
    }

    /// The other of the two is the one in front.
    pub(super) fn turn_to_beside(&mut self, window: &mut MakoAppWindow) {
        if let Some(n) = self.beside_tab().and_then(|id| self.tabs.index_of(id)) {
            self.select_tab(window, n);
        }
    }

    /// Tab `id` goes beside tab `other`, to its right or its left. `front` is the one in front then.
    pub(super) fn put_beside(&mut self, window: &mut MakoAppWindow, id: u64, other: u64, right: bool, front: u64) {
        let (left, right) = if right { (other, id) } else { (id, other) };
        self.halves.join(left, right, other);
        self.stand_together(id);
        if let Some(n) = self.tabs.index_of(front) {
            self.tabs.select(n);
        }
        self.show_pairs(window);
        self.after_switch(window);
    }

    /// The two of tab `id` are each on its own again.
    pub(super) fn part_pair(&mut self, window: &mut MakoAppWindow, id: u64) {
        if self.halves.part(id) {
            self.show_pairs(window);
        }
    }

    pub(super) fn swap_pair(&mut self, window: &mut MakoAppWindow, id: u64) {
        self.halves.swap(id);
        self.stand_together(id);
        self.show_pairs(window);
    }

    /// The tab of `id` goes by the other's in their row, in the order of their pages.
    fn stand_together(&mut self, id: u64) {
        let Some(pair) = self.halves.of(id) else {
            return;
        };
        if let Some((from, other)) = pair.other(id).and_then(|other| Some((self.tabs.index_of(id)?, self.tabs.index_of(other)?)))
            && self.tabs.all()[from].pinned == self.tabs.all()[other].pinned
        {
            self.animate_next |= self.tabs.move_tab(from, place_by(from, other, pair.right == id));
        }
    }

    fn show_pairs(&mut self, window: &mut MakoAppWindow) {
        self.close_card();
        self.overview = false;
        self.relayout();
        self.show_active(window);
        self.persist(window);
    }

    /// Divides the window between the page in front and a new tab, or gives it back to the one in
    /// front.
    pub(super) fn divide_or_join(&mut self, window: &mut MakoAppWindow) {
        let Some(id) = self.tabs.active_id() else {
            return;
        };
        if self.halves.partner(id).is_some() {
            return self.part_pair(window, id);
        }
        let url = self.settings().new_page_url(self.opens_with(true), None);
        let new = self.open_tab(window, &url, true);
        if new != id {
            self.put_beside(window, new, id, true, new);
        }
    }

    /// Opens `url`, a link of the page in front, beside it.
    fn link_beside(&mut self, window: &mut MakoAppWindow, url: &str) {
        let Some(id) = self.tabs.active_id() else {
            return;
        };
        let new = self.open_linked(window, url, false);
        if new != id && !self.is_app() {
            self.put_beside(window, new, id, self.halves.free_side(id), id);
        }
    }

    /// Does what a menu asked of the two.
    pub(super) fn halve(&mut self, window: &mut MakoAppWindow, asked: Halving) {
        match asked {
            Halving::Divide => self.divide_or_join(window),
            Halving::Beside(id) => {
                if let Some(front) = self.tabs.active_id().filter(|&front| front != id && self.tabs.index_of(id).is_some()) {
                    self.put_beside(window, id, front, self.halves.free_side(front), front);
                }
            }
            Halving::Swap(id) => self.swap_pair(window, id),
            Halving::Part(id) => self.part_pair(window, id),
            Halving::Link(url) => self.link_beside(window, &url),
        }
    }

    /// What tab `id`'s menu offers about two pages side by side.
    pub(super) fn halves_for(&self, id: u64) -> Halved {
        if self.is_app() || self.tabs.index_of(id).is_none() {
            Halved::Never
        } else if self.halves.partner(id).is_some() {
            Halved::Paired
        } else if self.tabs.active_id() == Some(id) {
            Halved::Front
        } else {
            Halved::Back
        }
    }

    /// Of the tabs that go, `going`, one may be the one in front with another beside it, which has
    /// the window then.
    pub(super) fn stays_seen(&self, going: &[u64]) -> Option<u64> {
        let front = self.tabs.active_id().filter(|id| going.contains(id))?;
        self.halves.partner(front).filter(|id| !going.contains(id))
    }

    pub(super) fn bring_seen(&mut self, id: Option<u64>) {
        if let Some(n) = id.and_then(|id| self.tabs.index_of(id)) {
            self.tabs.select(n);
        }
    }

    /// A press at `(x, y)` over the page beside: it is the one in front from now on.
    pub(super) fn turn_at(&mut self, window: &mut MakoAppWindow, x: f32, y: f32) -> bool {
        let there = self.layout.beside().is_some_and(|half| half.contains(x, y)) && !self.is_covered(x, y);
        if there {
            self.turn_to_beside(window);
        }
        there
    }

    // The line between them.

    /// Whether `(x, y)` is on the line between the two.
    fn is_on_line(&self, x: f32, y: f32) -> bool {
        self.layout.cut.is_some_and(|cut| cut.gap.contains(x, y)) && !self.is_covered(x, y)
    }

    pub(super) fn line_hover(&mut self, x: f32, y: f32) {
        let lit = self.is_on_line(x, y);
        if lit != self.halves.lit {
            self.halves.lit = lit;
            self.damage.mark(Damage::Full);
        }
    }

    /// Takes the line between the two; pressed twice, it goes to the middle.
    pub(super) fn line_press(&mut self, window: &mut MakoAppWindow, x: f32, y: f32, double: bool) -> bool {
        let Some(cut) = self.layout.cut.filter(|_| self.is_on_line(x, y)) else {
            return false;
        };
        self.halves.held = Some(x - cut.gap.center_x());
        window.capture_pointer();
        if double {
            self.line_to(0.5);
        }
        self.damage.mark(Damage::Full);
        true
    }

    /// The pointer moved with the line held. False when it is not.
    pub(super) fn line_drag(&mut self, x: f32) -> bool {
        let (Some(from), Some(cut)) = (self.halves.held, self.layout.cut) else {
            return self.halves.is_held();
        };
        self.line_to(share_at(cut.whole, x - from, self.scale));
        true
    }

    fn line_to(&mut self, share: f32) {
        let Some((shown, _)) = self.pair_shown() else {
            return;
        };
        if let Some(pair) = self.halves.pairs.iter_mut().find(|pair| **pair == shown).filter(|pair| pair.share != share) {
            pair.share = share;
            self.relayout();
        }
    }

    pub(super) fn line_release(&mut self, window: &mut MakoAppWindow) -> bool {
        if self.halves.held.take().is_none() {
            return false;
        }
        window.release_pointer();
        self.persist(window);
        self.damage.mark(Damage::Full);
        true
    }

    // A tab dragged to a side.

    /// The tab that is beside `id` when it is dragged to a side: the one in front, or the one that was
    /// before the press brought `id` there.
    fn partner_for(&self, id: u64) -> Option<u64> {
        let others = || self.tabs.all().iter().map(|tab| tab.id).filter(|&other| other != id);
        self.tabs
            .active_id()
            .filter(|&front| front != id)
            .or_else(|| self.halves.partner(id))
            .or_else(|| others().filter(|other| self.last_front.contains_key(other)).max_by_key(|other| self.last_front[other]))
            .or_else(|| others().next())
    }

    /// The side of the page a tab held by `drag` is at.
    pub(super) fn side_held(&self, drag: TabDrag) -> Option<bool> {
        let free = drag.moved && self.over.is_none() && self.groups.onto.is_none() && !self.overview && !self.is_app();
        if !free || self.tabs.len() < 2 || self.held_tabs(drag).len() != 1 {
            return None;
        }
        side_at(self.layout.whole(), drag.x, drag.y, self.scale)
    }

    /// A held tab moved: at a side of the page it waits there a moment for room, and what was made is
    /// taken back once it is elsewhere.
    pub(super) fn look_at_halves(&mut self) {
        let side = self.drag.and_then(|drag| self.side_held(drag));
        if self.halves.tried.as_ref().map(|tried| tried.right) == side {
            return;
        }
        self.forget_half();
        self.halves.tried = side.map(|right| Tried { right, since: Instant::now(), before: None });
    }

    /// The tab held at a side is there no longer: everything is as it was.
    pub(super) fn forget_half(&mut self) {
        if let Some(before) = self.halves.tried.take().and_then(|tried| tried.before) {
            self.halves.pairs = before;
            self.relayout();
        }
    }

    /// The page makes room for the tab that waited long enough at a side.
    pub(super) fn step_half(&mut self) {
        let Some(tried) = self.halves.tried.as_ref() else {
            return;
        };
        let Some(id) = self.drag.and_then(|drag| self.held_tabs(drag).first().copied()) else {
            return self.forget_half();
        };
        if tried.before.is_some() || tried.since.elapsed() < LOOK {
            return;
        }
        let right = tried.right;
        let before = self.halves.pairs.clone();
        self.join_held(id, right);
        if let Some(tried) = self.halves.tried.as_mut() {
            tried.before = Some(before);
        }
        self.relayout();
    }

    fn join_held(&mut self, id: u64, right: bool) {
        if let Some(other) = self.partner_for(id) {
            let (left, right) = if right { (other, id) } else { (id, other) };
            self.halves.join(left, right, other);
        }
    }

    /// Tab `id`, let go at a side of the page, is beside the other for good, and in front.
    pub(super) fn land_in_half(&mut self, window: &mut MakoAppWindow, id: u64, right: bool) {
        if self.halves.tried.take().is_none_or(|tried| tried.before.is_none()) {
            self.join_held(id, right);
        }
        self.stand_together(id);
        if let Some(n) = self.tabs.index_of(id) {
            self.tabs.select(n);
        }
        self.show_pairs(window);
        self.after_switch(window);
    }

    // Kept for the next time.

    /// The pairs among `tabs`, by their places there.
    pub(super) fn pairs_among(&self, tabs: &[u64]) -> Vec<(usize, usize, f32)> {
        let place = |id: u64| tabs.iter().position(|&tab| tab == id);
        self.halves.pairs.iter().filter_map(|pair| Some((place(pair.left)?, place(pair.right)?, pair.share))).collect()
    }

    /// The pairs of a window that comes back. The tabs from the `from`th on come `by` later now.
    pub(super) fn pairs_back(&mut self, pairs: &[(usize, usize, f32)], from: usize, by: usize) {
        for &(left, right, share) in pairs {
            let id = |n: usize| self.tabs.all().get(if n >= from { n + by } else { n }).map(|tab| tab.id);
            if let (Some(left), Some(right)) = (id(left), id(right))
                && left != right
            {
                self.halves.join(left, right, left);
                if let Some(pair) = self.halves.pairs.last_mut().filter(|_| share > 0.0 && share < 1.0) {
                    pair.share = share;
                }
            }
        }
    }

    /// What tab `id` is called, where only its name is shown.
    pub(super) fn beside_name(&self, id: u64) -> String {
        let t = self.strings();
        self.tabs.get(id).map(|tab| if is_own_page(&tab.url) && tab.title.is_empty() { t.page_start.to_string() } else { tab.label(t.page_start).into_owned() }).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: RectF = RectF { x: 0.0, y: 52.0, width: 1200.0, height: 700.0 };

    #[test]
    fn the_two_and_the_line_fill_the_page_with_the_same_margin_around() {
        for s in [1.0, 1.25, 1.5, 2.0] {
            for width in [900.0, 1201.0, 1920.0] {
                let whole = RectF::new(240.0, 52.0, width * s, 700.0);
                let cut = cut(whole, 0.5, true, s);
                let margin = (MARGIN * s).round();
                assert_eq!((cut.left.x, cut.right.right()), (whole.x + margin, (whole.right() - margin)), "{s} {width}");
                assert_eq!((cut.left.right(), cut.gap.right()), (cut.gap.x, cut.right.x));
                assert_eq!((cut.left.y, cut.left.bottom()), (whole.y + margin, whole.bottom() - margin));
                assert!((cut.left.width - cut.right.width).abs() <= 1.0);
                assert_eq!((cut.front(), cut.beside()), (cut.right, cut.left));
                // A page is never between two pixels.
                assert!([cut.left.x, cut.left.width, cut.right.x].iter().all(|v| v.fract() == 0.0), "{s} {width} {cut:?}");
            }
        }
    }

    #[test]
    fn the_line_goes_where_it_is_taken_and_leaves_each_page_its_least() {
        for x in [400.0, 520.0, 800.0] {
            let cut = cut(WHOLE, share_at(WHOLE, x, 1.0), false, 1.0);
            assert!((cut.gap.center_x() - x).abs() <= 1.0, "{x} {}", cut.gap.center_x());
        }
        assert_eq!(share_at(WHOLE, 607.0, 1.0), 0.5, "it stays in the middle when near it");
        for x in [-300.0, 20.0, 1190.0, 4000.0] {
            let cut = cut(WHOLE, share_at(WHOLE, x, 1.0), false, 1.0);
            assert!(cut.left.width >= LEAST && cut.right.width >= LEAST, "{x} {cut:?}");
        }
        // Where there is no room for that, each has its part of what there is.
        let narrow = cut(RectF::new(0.0, 52.0, 400.0, 300.0), 0.05, false, 1.0);
        assert!(narrow.left.width > 100.0 && narrow.right.width > narrow.left.width);
    }

    #[test]
    fn a_tab_lands_beside_the_page_only_near_its_sides() {
        assert_eq!(side_at(WHOLE, 1.0, 400.0, 1.0), Some(false));
        assert_eq!(side_at(WHOLE, 1199.0, 400.0, 1.0), Some(true));
        assert_eq!(side_at(WHOLE, 600.0, 400.0, 1.0), None);
        assert_eq!(side_at(WHOLE, 1199.0, 20.0, 1.0), None, "that is the toolbar");
        assert_eq!(side_at(WHOLE, 1300.0, 400.0, 1.0), None, "that is another window's place");
    }

    #[test]
    fn the_tabs_of_two_pages_stand_together_in_their_order() {
        for from in 0..5 {
            for other in (0..5).filter(|&other| other != from) {
                for after in [true, false] {
                    let mut row: Vec<usize> = (0..5).collect();
                    let tab = row.remove(from);
                    row.insert(place_by(from, other, after), tab);
                    let at = |tab: usize| row.iter().position(|&t| t == tab).unwrap() as isize;
                    assert_eq!(at(from) - at(other), if after { 1 } else { -1 }, "{from} {other} {after}: {row:?}");
                }
            }
        }
    }

    #[test]
    fn a_tab_is_beside_one_other_at_a_time() {
        let mut halves = Halves::default();
        halves.join(1, 2, 1);
        halves.join(3, 4, 3);
        assert_eq!((halves.partner(1), halves.partner(2), halves.partner(5)), (Some(2), Some(1), None));
        assert_eq!([1, 2, 5].map(|id| halves.free_side(id)), [true, false, true], "the one looked at stays where it is");
        halves.pairs[0].share = 0.3;
        // A third takes the place of one of the two, and the line stays.
        halves.join(1, 5, 1);
        assert_eq!((halves.partner(1), halves.partner(2)), (Some(5), None));
        assert_eq!(halves.of(5).unwrap().share, 0.3);
        halves.swap(5);
        assert_eq!(halves.of(1), Some(Pair { left: 5, right: 1, share: 0.7 }));
        assert!(halves.part(1) && !halves.part(1));
        assert_eq!(halves.partner(3), Some(4), "the others stay");
    }
}
