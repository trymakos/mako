//! The tab bar of the Separate and Vertical layouts, as Safari 27.2 live: one rounded track the
//! tabs share, dark or tinted from the page, with the one in front a light inset pill carrying a
//! crisp rim and light ink; pinned tabs are a circle each before it.
//!
//! Sizes and motion were read from Safari 27.2 (live captures in WSM and the older 4K still); the
//! dark colours now come from the shared adaptive model (`material::tab_chrome`), the light ones
//! from the live light capture. A tab's rectangle here is its whole share of the bar; the active
//! capsule drawn in it is inset 2 DIP. A tab's place and its width go together on the spring Safari
//! gives them, between pixels while they move; in Compact only the place glides.
//!
//! The Compact layout has its own address field in the toolbar (`tab_compact`) and Drops its glass
//! island; both keep their measured rendering through `Look::of` and `side_capsule`.

use std::borrow::Cow;
use std::collections::HashMap;

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::{mix_rgb, straight_to_premul, with_alpha};
use mako_ui::cupertino as cup;
use mako_ui::geom::RectF;
use mako_ui::glass_surface::box_blur;
use mako_ui::motion::{DampedSpring, MotionPreference, SpringSpec};
use mako_ui::sdf::{apple_pill_coverage, apple_pill_eligible, apple_pill_sdf, apple_pill_span, rounded_rect_sdf};
use mako_ui::text::FontFace;
use mako_ui::tokens::{ThemeTokens as Palette, Typography};
use shell_core::sonari::settings::TabLayout;
use shell_core::sonari::{OwnPage, Tab, display_address, is_own_page, own_page};
use shell_core::{IconBitmap, SonariStrings};

use super::glide::Scrolls;
use super::layout::{Hit, Layout};
use super::scene::{Scene, View, band_colours};
use super::tab_card::Cards;
use super::tab_compact;
use super::{SonariApp, marks};
use crate::app_window::MakoAppWindow;

/// Sizes in DIPs. The row under the toolbar, and the bar in it.
pub(super) const STRIP_H: f32 = 40.0;
/// The tab capsules sit one DIP under the strip's top and are 31 DIP tall, leaving the strip's
/// lower band showing beneath them (Safari 27.2 live light capture: 40-DIP strip, 31-DIP tabs,
/// 1 DIP above and 8 below).
const TRACK_H: f32 = 31.0;
const TRACK_TOP: f32 = 1.0;
/// From the bar to the window's sides (Safari's live 1324-DIP window leaves 15–17 DIP).
const EDGE: f32 = 16.0;
/// Between the last pinned tab and the bar.
const AFTER_PINS: f32 = 4.0;
/// The tab in front is never narrower than this, nor the others than that: past it the bar scrolls.
const FRONT_LEAST: f32 = 196.0;
const LEAST: f32 = 32.0;
/// A narrower tab shows its icon alone.
const TITLE_LEAST: f32 = 90.0;
/// From a tab's share to the capsule in it.
const INSET: f32 = 2.0;
const LINE_H: f32 = 16.0;
const ICON: f32 = 16.0;
const ICON_GAP: f32 = 5.0;
/// The plate under an icon in a dark bar.
pub(super) const PLATE: f32 = 18.0;
/// An icon darker than this gets a white plate on a dark bar. In Safari 0.220 has one and 0.237 has not.
/// Kept for the × at a tab's start, and free at its end.
const START_ROOM: f32 = 28.0;
const END_ROOM: f32 = 8.0;
/// From a tab's end to the middle of its speaker.
const SPEAKER_IN: f32 = 15.5;
/// How far from the bar's middle the pointer takes a held tab out of it.
const PULL: f32 = 100.0;
/// How far a notch of the wheel moves a bar with more tabs than fit.
const WHEEL: f32 = 96.0;

/// A tab on its way to its place and its width: the spring Safari 27.2 gives the tabs of its bar, of
/// mass 1, stiffness 322.27 and damping 32.31.
const GLIDE: SpringSpec = SpringSpec {
    stiffness: 322.27,
    zeta: 0.9,
    pos_eps: 0.12,
    vel_eps: 3.0,
};
/// What is on a tab that has just come: the same spring, from none of it to all.
const COMES: SpringSpec = SpringSpec { pos_eps: 0.004, vel_eps: 0.06, ..GLIDE };
/// How blurred what is on a tab opened behind is at first, in DIPs.
const COMES_BLURRED: f32 = 10.0;
/// How long the × takes to come and to go, in seconds.
const CROSS_FADE: f32 = 0.25;

/// The widths of the tab in front and of each other one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Widths {
    pub front: f32,
    pub other: f32,
}

/// What the tabs' places depend on.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Ask {
    pub tabs: usize,
    pub pinned: usize,
    pub front: usize,
    /// How far the bar is scrolled, when they do not all fit.
    pub scroll: f32,
    /// The widths kept while tabs are closed one after another.
    pub keep: Option<Widths>,
    /// The tab pulled off the bar: the others close the gap.
    pub out: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Row {
    /// The bar the tabs that are not pinned share.
    pub track: RectF,
    pub tabs: Vec<RectF>,
    pub widths: Widths,
    /// How far the bar scrolls: 0 when all fit.
    pub most: f32,
}

/// `count` tabs sharing `room`, one of them in front or not.
fn share(room: f32, count: usize, front: bool, s: f32) -> Widths {
    let each = room / count.max(1) as f32;
    let least = LEAST * s;
    if count == 1 || !front || each >= FRONT_LEAST * s {
        let each = each.max(least);
        return Widths { front: each, other: each };
    }
    let front = (FRONT_LEAST * s).min(room);
    Widths {
        front,
        other: ((room - front) / (count - 1) as f32).max(least),
    }
}

/// Where the tabs go in the row `strip`.
pub(super) fn place(ask: &Ask, strip: RectF, s: f32) -> Row {
    let line = s.round().max(1.0);
    let (y, h) = (strip.y + (TRACK_TOP * s).round(), (TRACK_H * s).round());
    let left = strip.x + (EDGE * s).round();
    let end = (strip.right() - (EDGE * s).round()).max(left);
    let pinned = ask.pinned.min(ask.tabs);
    let there = |n: usize| ask.out != Some(n);
    let mut tabs = Vec::with_capacity(ask.tabs);
    let mut x = left;
    for n in 0..pinned {
        let wide = if there(n) { h } else { 0.0 };
        tabs.push(RectF::new(x, y, wide, h));
        if there(n) {
            x += h + line;
        }
    }
    let start = if x > left { x - line + (AFTER_PINS * s).round() } else { left };
    let count = (pinned..ask.tabs).filter(|&n| there(n)).count();
    if count == 0 {
        tabs.extend((pinned..ask.tabs).map(|_| RectF::new(start, y, 0.0, h)));
        return Row { track: RectF::new(start, y, 0.0, h), tabs, ..Default::default() };
    }
    let room = (end - start).max(0.0);
    let lines = line * (count - 1) as f32;
    let front = (pinned..ask.tabs).contains(&ask.front) && there(ask.front);
    let widths = ask.keep.unwrap_or_else(|| share(room - lines, count, front, s));
    let total = lines + widths.other * (count - usize::from(front)) as f32 + if front { widths.front } else { 0.0 };
    let most = if total > room + 0.5 { total - room } else { 0.0 };
    let track = RectF::new(start, y, total.min(room).round(), h);
    let mut at = start - ask.scroll.clamp(0.0, most).round();
    for n in pinned..ask.tabs {
        let wide = match n {
            _ if !there(n) => 0.0,
            _ if front && n == ask.front => widths.front,
            _ => widths.other,
        };
        // As Safari's: the lines between tabs fall on the pixel after, the one in front on the
        // nearest.
        let on = |x: f32| if front && n == ask.front { x.round() } else { (x - 0.05).ceil() };
        let (from, to) = (on(at), on(at + wide));
        tabs.push(RectF::new(from, y, to - from, h));
        if there(n) {
            at += wide + line;
        }
    }
    // The one in front never scrolls away: it waits at the bar's end.
    if most > 0.0 && front {
        let r = &mut tabs[ask.front];
        r.x = r.x.clamp(track.x, (track.right() - r.width).max(track.x));
    }
    Row { track, tabs, widths, most }
}

/// The place a held tab takes with the pointer at `x`: the one the pointer is over, among those
/// of its own kind. `rest` is where the tabs rest.
pub(super) fn slot_under(rest: &[RectF], held: usize, pinned: usize, x: f32) -> usize {
    let (from, to) = if held < pinned { (0, pinned) } else { (pinned, rest.len()) };
    (from + 1..to).take_while(|&n| x >= rest[n].x).count() + from
}

/// Whether a held tab is off the bar with the pointer at `y`: it takes a pull to leave it, and
/// coming over it again to return.
pub(super) fn pulled_off(out: bool, y: f32, strip: RectF, s: f32) -> bool {
    let middle = strip.y + (TRACK_TOP + TRACK_H * 0.5) * s;
    let below = if out { strip.bottom() } else { middle + PULL * s };
    y > below || y < middle - PULL * s
}

pub(super) use mako_ui::motion::bezier;

/// Something that comes in slowly at both ends, and goes with Core Animation's own curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Fade {
    from: f32,
    to: f32,
    t: f32,
    pub takes: f32,
}

impl Fade {
    pub(super) const fn gone(takes: f32) -> Self {
        Self { from: 0.0, to: 0.0, t: takes, takes }
    }

    pub(super) fn now(&self) -> f32 {
        let u = (self.t / self.takes).clamp(0.0, 1.0);
        let eased = if self.to > self.from { bezier(0.42, 0.0, 0.58, 1.0, u) } else { bezier(0.25, 0.1, 0.25, 1.0, u) };
        self.from + (self.to - self.from) * eased
    }

    pub(super) fn aim(&mut self, to: f32) {
        if self.to != to {
            (self.from, self.to, self.t) = (self.now(), to, 0.0);
        }
    }

    pub(super) fn target(&self) -> f32 {
        self.to
    }

    pub(super) fn moving(&self) -> bool {
        self.t < self.takes && self.from != self.to
    }

    pub(super) fn step(&mut self, dt: f32, motion: MotionPreference) {
        self.t = if motion.is_reduced() { self.takes } else { self.t + dt };
    }
}

/// A tab on its way: its place from the row's start, its width, and how much of what is on it is
/// there. The place is its start's, or in Compact its middle's.
#[derive(Clone, Copy, Debug)]
struct Glide {
    x: DampedSpring,
    width: DampedSpring,
    here: DampedSpring,
}

impl Glide {
    /// One that is there, `width` wide.
    fn at(x: f32, width: f32) -> Self {
        Self { x: DampedSpring::new(x, GLIDE), width: DampedSpring::new(width, GLIDE), here: DampedSpring::new(1.0, COMES) }
    }

    /// One that grows from nothing at `x`, as Safari's new tabs do.
    fn coming(x: f32) -> Self {
        let mut here = DampedSpring::new(0.0, COMES);
        here.set_target(1.0);
        Self { here, ..Self::at(x, 0.0) }
    }

    fn moves(&self) -> bool {
        self.x.is_moving() || self.width.is_moving()
    }
}

/// What of the bar moves or is remembered between frames.
#[derive(Default)]
pub(super) struct TabBar {
    glides: HashMap<u64, Glide>,
    crosses: HashMap<u64, Fade>,
    widths: Widths,
    keep: Option<Widths>,
    strip_w: f32,
    scroll: f32,
    most: f32,
    front: Option<u64>,
    /// The tab pulled off the bar, and for how long it has been, in seconds.
    out: Option<u64>,
    pub(super) lifted: f32,
    /// How wide its capsule was on the bar.
    pub(super) lifted_w: f32,
    /// The picture of its page is there: until then it stays its capsule.
    pictured: bool,
    /// It looks other than it was last drawn.
    lift_due: bool,
    /// Where the pointer is, while it is on the bar.
    pointer: Option<(f32, f32)>,
    /// Frames since the tabs set off.
    frames: u8,
    /// The press under way brought its tab to the front: the page gets the keyboard on release.
    brought: bool,
    /// How much of a tab lies before the point of it that glides.
    hold: f32,
    /// Seconds since the tab in front came there, for what is on it to open (Compact only).
    open: f32,
    pub(super) cards: Cards,
}

impl TabBar {
    /// Puts `layout`'s tabs where they are now, on their way when they `animate`. Returns where
    /// they rest.
    pub(super) fn settle(&mut self, layout: &mut Layout, ids: &[u64], animate: bool) -> Vec<RectF> {
        let Some(strip) = layout.bar_row() else {
            // The bar comes and goes at once, its tabs in place.
            self.glides.clear();
            self.crosses.clear();
            (self.keep, self.front, self.scroll, self.most) = (None, None, 0.0, 0.0);
            return Vec::new();
        };
        let s = layout.scale;
        let line = s.round().max(1.0);
        let compact = layout.mode == TabLayout::Compact;
        let hold = if compact { 0.5 } else { 0.0 };
        if hold != self.hold {
            (self.hold, self.keep, self.scroll) = (hold, None, 0.0);
            self.glides.clear();
        }
        let middle = layout.width * 0.5;
        let place = |ask: &Ask| if compact { tab_compact::place(ask, strip, middle, s) } else { place(ask, strip, s) };
        let first = self.glides.is_empty();
        if strip.width != self.strip_w || ids.iter().any(|id| !self.glides.contains_key(id)) {
            self.keep = None;
        }
        let mut ask = Ask {
            tabs: ids.len(),
            pinned: layout.pinned,
            front: layout.front,
            scroll: self.scroll,
            keep: self.keep,
            out: self.out.and_then(|out| ids.iter().position(|&id| id == out)),
        };
        let mut row = place(&ask);
        let front = ids.get(layout.front).copied();
        if front != self.front {
            self.front = front;
            self.open = if compact && animate && !first { 0.0 } else { tab_compact::OPENS };
            // A tab that comes to the front is brought in sight.
            if row.most > 0.0 && layout.front >= layout.pinned {
                let from = (layout.front - layout.pinned) as f32 * (row.widths.other + line);
                ask.scroll = ask.scroll.min(from).max(from + row.widths.front - row.track.width);
                row = place(&ask);
            }
        }
        (self.widths, self.most, self.scroll) = (row.widths, row.most, ask.scroll.clamp(0.0, row.most));
        // While the row's own width changes (the sidebar, the window) the tabs stay on it.
        let carried = !first && strip.width != self.strip_w;
        self.strip_w = strip.width;
        self.glides.retain(|id, _| ids.contains(id));
        self.crosses.retain(|id, _| ids.contains(id));
        let rest = row.tabs.clone();
        let mut before = None;
        for (n, (&id, rect)) in ids.iter().zip(row.tabs.iter_mut()).enumerate() {
            let kept = rect.width * hold;
            let to = rect.x - strip.x + kept;
            let last = n + 1 == ids.len();
            let glides = animate && !first;
            let glide = self.glides.entry(id).or_insert_with(|| match before.filter(|_| glides && n > layout.pinned) {
                // In Compact a new tab comes as wide as it will be, and the last one over the
                // toolbar's buttons.
                Some(_) if compact && last => Glide::at(row.track.right() - strip.x + tab_compact::NEW_FROM * s + kept, rect.width),
                Some(end) if compact => Glide::at(end + line + kept, rect.width),
                // On the bar it grows where the last one ended, or between the two it comes between.
                Some(end) => Glide::coming(if last { end } else { end + line * 0.5 }),
                None if glides && !compact && n == layout.pinned => Glide::coming(to),
                None => Glide::at(to, rect.width),
            });
            before = Some(glide.x.value + glide.width.value * (1.0 - hold));
            if carried && glide.moves() {
                for (spring, to) in [(&mut glide.x, to), (&mut glide.width, rect.width)] {
                    spring.value += to - spring.target;
                    spring.target = to;
                }
            } else {
                super::transitions::head_for(&mut glide.x, to, glides && !carried);
                super::transitions::head_for(&mut glide.width, rect.width, glides && !carried && !compact);
            }
            // On its way it is between pixels: from one to the next it would go in jerks.
            let moves = glide.moves();
            if !moves {
                glide.here.snap(1.0);
            }
            let x = strip.x + glide.x.value - kept;
            rect.x = if moves && !compact { x } else { x.round() };
            rect.width = glide.width.value.max(0.0);
        }
        if self.keep.is_some() {
            // The bar ends where its last tab does.
            let end = row.tabs[layout.pinned.min(row.tabs.len())..].iter().map(|r| r.right()).fold(row.track.x, f32::max);
            row.track.width = (end - row.track.x).min(strip.right() - (EDGE * s).round() - row.track.x);
        }
        layout.track = (row.track.width > 0.0).then_some(row.track);
        layout.tabs = row.tabs;
        rest
    }

    /// Tab `id`, let go at `x` of the row, glides home from there.
    pub(super) fn put(&mut self, id: u64, x: f32) {
        if let Some(glide) = self.glides.get_mut(&id) {
            glide.x.value = x + glide.width.value * self.hold;
            glide.x.velocity = 0.0;
        }
    }

    /// The pointer is on tab `over`: its × comes, any other's goes.
    fn cross(&mut self, over: Option<u64>) {
        for (id, fade) in &mut self.crosses {
            if Some(*id) != over {
                fade.aim(0.0);
            }
        }
        if let Some(id) = over {
            self.crosses.entry(id).or_insert(Fade::gone(CROSS_FADE)).aim(1.0);
        }
    }

    /// Where the tabs are, and how far they go.
    pub(super) const fn scrolled(&self) -> (f32, f32) {
        (self.scroll, self.most)
    }

    pub(super) fn scroll_to(&mut self, to: f32) {
        self.scroll = to;
        self.cards.hide();
    }

    pub(super) fn is_out(&self) -> bool {
        self.out.is_some()
    }

    pub(super) fn gliding(&self) -> bool {
        self.glides.values().any(Glide::moves)
    }

    /// Goes `dt` seconds on. What set the tabs off (a tab made, or let go) often holds the first
    /// frames up: they do not leap over the start to catch up.
    fn glide(&mut self, dt: f32, motion: MotionPreference) {
        let dt = if self.frames < 3 { dt.min(1.0 / 60.0) } else { dt };
        for glide in self.glides.values_mut() {
            for spring in [&mut glide.x, &mut glide.width, &mut glide.here] {
                spring.step_with_motion(dt, motion);
            }
        }
        self.frames = if self.gliding() { self.frames.saturating_add(1) } else { 0 };
    }

    /// Whether what is on the tab in front is still opening.
    fn opening(&self) -> bool {
        self.open < tab_compact::OPENS && self.front.is_some() && self.hold > 0.0
    }

    fn crossing(&self) -> bool {
        self.crosses.values().any(Fade::moving)
    }

    /// Whether the tab off the bar is still turning into the picture of its page.
    pub(super) fn lifting(&self) -> bool {
        self.out.is_some() && self.pictured && self.lifted < super::tab_card::LIFT
    }

    /// Whether the tab off the bar is to be drawn again.
    pub(super) fn lift_due(&mut self) -> bool {
        std::mem::take(&mut self.lift_due) && self.out.is_some()
    }

    /// The tab whose card is under the bar.
    pub(super) fn cards_open(&self) -> Option<u64> {
        self.cards.shown()
    }

    /// What the card says changed.
    pub(super) fn card_changed(&mut self) {
        self.cards.changed();
    }

    /// The picture of tab `id`'s page came.
    pub(super) fn picture_came(&mut self, id: u64) {
        self.cards.picture_came(id);
        if self.out == Some(id) {
            (self.pictured, self.lift_due) = (true, true);
        }
    }

    pub(super) fn moving(&self) -> bool {
        self.gliding() || self.crossing() || self.opening() || self.lifting() || self.lift_due || self.cards.moving()
    }

    /// What the drawing needs of it.
    pub(super) fn shown(&self, pressed: Option<Hit>) -> Shown {
        Shown {
            crosses: self.crosses.iter().map(|(&id, fade)| (id, fade.now())).collect(),
            going: self.glides.iter().filter(|(_, glide)| glide.moves()).map(|(&id, glide)| (id, Going { here: glide.here.value.clamp(0.0, 1.0), width: glide.width.target })).collect(),
            pressed,
            open: if self.opening() { self.open } else { tab_compact::OPENS },
        }
    }
}

/// A tab on its way, for a frame.
#[derive(Clone, Copy, Debug)]
pub(super) struct Going {
    /// How much of what is on it is there.
    here: f32,
    /// Its width once it is in its place.
    width: f32,
}

/// The bar's moving parts, for a frame.
#[derive(Clone, Debug)]
pub(super) struct Shown {
    /// How far in the × of each tab is.
    pub crosses: HashMap<u64, f32>,
    /// The tabs that move.
    pub going: HashMap<u64, Going>,
    pub pressed: Option<Hit>,
    /// Seconds since the tab in front came there (Compact only).
    pub open: f32,
}

impl Default for Shown {
    fn default() -> Self {
        Self { crosses: HashMap::new(), going: HashMap::new(), pressed: None, open: tab_compact::OPENS }
    }
}

impl Layout {
    /// The tab at `(x, y)` of the bar: the one in front lies over the others, and the lines
    /// between two are the second's.
    pub(super) fn bar_tab_at(&self, x: f32, y: f32) -> Option<usize> {
        if self.tabs.get(self.front).is_some_and(|r| r.contains(x, y)) {
            return Some(self.front);
        }
        let line = self.scale.round().max(1.0);
        self.tabs.iter().enumerate().position(|(n, r)| {
            let on = RectF::new(r.x - line, r.y, r.width + line, r.height);
            r.width > 0.0 && on.contains(x, y) && (n < self.pinned || self.track.is_some_and(|t| t.contains(x, y)))
        })
    }

    /// The × of tab `index`: none on a pinned tab, nor on one too narrow for its title.
    pub(super) fn bar_close(&self, index: usize) -> Option<RectF> {
        let s = self.scale;
        let tab = self.tabs.get(index).filter(|r| index >= self.pinned && r.width >= TITLE_LEAST * s)?;
        let front = index == self.front;
        // How far in from the tab's own end it is, that end being in the bar.
        let (start, end, within, down) = if self.mode == TabLayout::Compact {
            // It stays in the bar while the tab in front comes from past its start.
            let bar = self.track.filter(|_| front).unwrap_or(*tab);
            let inset = if front { tab_compact::INSET } else { 0.0 };
            (tab.x.max(bar.x), tab.right().min(bar.right()), tab_compact::CROSS_IN + inset, s)
        } else {
            (tab.x, tab.right(), 14.0 + if front { INSET } else { 0.0 }, 0.0)
        };
        let (middle, from) = if self.close_right { (end - within * s, end) } else { (start + within * s, start) };
        Some(square_on(from, middle, tab.center_y() + down, 16.0 * s))
    }

    /// The speaker of tab `index`.
    pub(super) fn bar_audio(&self, index: usize) -> Option<RectF> {
        let s = self.scale;
        let tab = self.tabs.get(index).filter(|r| index >= self.pinned && r.width >= TITLE_LEAST * s)?;
        let (middle, from) = match self.mode {
            TabLayout::Compact if index == self.front => (self.field_speaker(), 0.0),
            _ if self.close_right => (tab.x + SPEAKER_IN * s, tab.x),
            _ => (tab.right() - SPEAKER_IN * s, tab.right()),
        };
        Some(square_on(from, middle, tab.center_y(), 16.0 * s))
    }
}

/// [`square`] on a tab whose end is at `from`: as far from it while it is between two pixels as when
/// it is still.
fn square_on(from: f32, cx: f32, cy: f32, side: f32) -> RectF {
    let part = from - from.floor();
    let at = square(cx - part, cy, side);
    RectF::new(at.x + part, at.y, at.width, at.height)
}

pub(super) fn square(cx: f32, cy: f32, side: f32) -> RectF {
    let side = side.round();
    RectF::new((cx - side * 0.5).round(), (cy - side * 0.5).round(), side, side)
}

fn light(rgb: u32) -> f32 {
    0.2126 * ((rgb >> 16) & 255) as f32 + 0.7152 * ((rgb >> 8) & 255) as f32 + 0.0722 * (rgb & 255) as f32
}

/// `rgb` lighter by `by` levels, its hue kept.
fn raise(rgb: u32, by: f32) -> u32 {
    let up = |shift: u32| ((((rgb >> shift) & 255) as f32 + by).round().clamp(0.0, 255.0) as u32) << shift;
    0xFF00_0000 | up(16) | up(8) | up(0)
}

fn opaque_mix(rgb: u32, toward: u32, t: f32) -> u32 {
    mix_rgb(rgb & 0x00FF_FFFF, toward & 0x00FF_FFFF, t) | 0xFF00_0000
}

/// The bar's colours over a toolbar of one colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Look {
    pub dark: bool,
    pub focused: bool,
    /// The Compact layout's bar; and in it, what is on the tab in front, the field.
    compact: bool,
    pub field: bool,
    /// Whether this is one of the shared bar's tabs (Separate, Vertical): they get the adaptive
    /// Safari 27.2 pill inset in the track and the page-derived palette. The Compact address field
    /// and Drops' island keep their own measured rendering.
    tabbar: bool,
    pub track: u32,
    /// The capsule in front: its face, and the two lines of light inside its edge.
    pub front: u32,
    rim: u32,
    rim_in: u32,
    /// Dark capsules: the light at the foot and the hairline at the sides (the top is `rim`).
    rim_bottom: u32,
    rim_side: u32,
    /// The shade round it, kept in the bar: over it, beside it and under it.
    ring: (u32, [f32; 3]),
    /// Under the pointer: a tab behind, and the one in front.
    over: u32,
    pub over_front: u32,
    line: u32,
    pub ink: u32,
    /// The ink of a tab behind the one in front: nearly as bright as the front, as Safari's is.
    ink_rest: u32,
    cross: u32,
    disc: u32,
    speaker: [f32; 3],
    /// The width of the lines on the dark capsule, in DIPs (1.0 is the measured material).
    border: f32,
}

impl Look {
    /// Over `bar`, in a window with the focus or behind others.
    pub(super) fn of(bar: u32, dark: bool, focused: bool) -> Self {
        const BLACK: u32 = 0xFF_000000;
        const WHITE: u32 = 0xFF_FFFFFF;
        if dark {
            // Safari dark, as measured on macOS 27: the track is 68 over a ground of 43 and the
            // capsule in front only 71–72; the light is at the top and the foot, the dark line at
            // the sides; no 7 px glow and no second light line inside.
            let tune = super::material::tune();
            let track = opaque_mix(bar, WHITE, tune.track_mix());
            // The front stands out less over a coloured page than over a grey one.
            let parts = [16, 8, 0].map(|shift| (bar >> shift) & 255);
            let vivid = parts.iter().max() > parts.iter().min().map(|low| low + 24).as_ref();
            let front = opaque_mix(
                track,
                WHITE,
                if !focused { tune.front_mix() * 0.5 } else if vivid { tune.front_vivid_mix() } else { tune.front_mix() },
            );
            return Self {
                dark,
                focused,
                compact: false,
                field: false,
                tabbar: false,
                track,
                front,
                rim: with_alpha(WHITE, 0.23),
                rim_in: 0x00_FFFFFF,
                rim_bottom: with_alpha(WHITE, 0.27),
                rim_side: with_alpha(BLACK, 0.50),
                ring: (WHITE, [0.0; 3]),
                over: with_alpha(WHITE, 0.04),
                over_front: with_alpha(WHITE, 0.04),
                line: with_alpha(WHITE, 0.10),
                ink: with_alpha(WHITE, if focused { 0.90 } else { 0.27 }),
                ink_rest: with_alpha(WHITE, if focused { 0.88 } else { 0.25 }),
                cross: with_alpha(WHITE, 0.60),
                disc: with_alpha(WHITE, 0.11),
                speaker: [0.50, 0.65, 0.95],
                border: tune.border(),
            };
        }
        let track = opaque_mix(bar, BLACK, 0.076);
        // The capsule in front is pure white when the window has the focus, whatever the page's
        // tint behind the bar: as in the light toolbar, white is what gives the tab its volume.
        let front = if focused { WHITE } else { raise(track, (255.0 - light(track)) * 0.29) };
        // Fainter over white than over anything darker.
        let strong = (0.5 + (255.0 - light(bar)) / 50.0).clamp(0.5, 1.0) * if focused { 1.0 } else { 0.25 };
        Self {
            dark,
            focused,
            compact: false,
            field: false,
            tabbar: false,
            track,
            front,
            rim: raise(front, if focused { 10.0 } else { 8.0 }),
            rim_in: raise(front, 4.0),
            rim_bottom: raise(front, if focused { 10.0 } else { 8.0 }),
            rim_side: 0,
            // Safari's live light front tab has a visible 1-pixel top edge (~219) and foot (~229)
            // against the white strip. The old 0.025–0.03 alphas gave only 249–250.
            ring: (BLACK, [0.25 * strong, 0.18 * strong, 0.18 * strong]),
            over: with_alpha(BLACK, 0.045),
            over_front: with_alpha(BLACK, 0.045),
            line: with_alpha(BLACK, 0.12),
            ink: with_alpha(BLACK, if focused { 0.70 } else { 0.27 }),
            ink_rest: with_alpha(BLACK, if focused { 0.68 } else { 0.25 }),
            cross: with_alpha(BLACK, 0.55),
            disc: with_alpha(BLACK, 0.067),
            speaker: [0.43, 0.60, 0.90],
            border: 1.0,
        }
    }

    /// The tab bar's own palette (Separate and Vertical), settled: `bar` is both the page's band
    /// and the colour the light pill is derived from.
    ///
    /// In the dark, live Safari 27.2 takes its tabs from the page's colour: the track is the band
    /// lifted by 25 levels a channel (a red page keeps a saturated red track, a neutral one a
    /// charcoal track) and the tab in front is a light pill derived from the page (146 gray over
    /// band 29, 208,140,140 over red) with light ink and no dark outline. That model lives in
    /// `material::tab_chrome`; this maps it into the renderer. Light keeps its measured white
    /// material until the live light captures are in. The Compact layout's address field and Drops
    /// keep `Look::of`.
    #[cfg(test)]
    pub(super) fn tabs(bar: u32, dark: bool, focused: bool) -> Self {
        Self::tabs_moving(bar, bar, dark, focused)
    }

    /// The bar while Safari's own spring moves the tab in front: `bar` is the page's real band,
    /// which the track follows at once (`band + 25`, instant as Safari's is), while `material` is
    /// the colour the spring has reached so far, from which the light pill and its rim are derived.
    /// Light ignores `material` and keeps the settled look until the live light captures are in.
    pub(super) fn tabs_moving(bar: u32, material: u32, dark: bool, focused: bool) -> Self {
        let mut look = Self::of(bar, dark, focused);
        look.tabbar = true;
        if !dark {
            // The light front is white on a track of 235: Safari's live capture has a thin dark
            // border inside its capsule and a slightly quieter ink on the tabs behind.
            // Over a stronger colour the names of the tabs behind are blacker, to be read as well.
            let strong = ((200.0 - light(bar)) / 90.0).clamp(0.0, 1.0);
            look.ink = with_alpha(0xFF_000000, if focused { 0.72 } else { 0.27 });
            look.ink_rest = with_alpha(0xFF_000000, if focused { 0.68 + 0.22 * strong } else { 0.25 });
            look.ring = (0xFF_000000, light_ring(bar, focused));
            // The light capsule has no light inside its edge: its white face is as bright as it
            // gets; the dark border is its only edge.
            look.rim = 0;
            look.rim_bottom = 0;
            return look;
        }
        // One call when the material is the band itself (the settled bar); while the spring runs
        // the pill and its rim come from the animated colour and the track from the true band.
        let band = super::material::tab_chrome(bar, focused);
        let chrome = if material == bar { band } else { super::material::tab_chrome(material, focused) };
        // `outline` is straight ARGB while the ring takes an opaque colour and its weights.
        let outline = (chrome.outline >> 24) as f32 / 255.0;
        look.track = band.track;
        look.front = chrome.front;
        // The light inside the top and the foot of the light pill: its RGB is the measured peak
        // colour (174 neutral, 247,168,168 red) and its alpha the strength at the edge (255).
        look.rim = chrome.rim_top;
        look.rim_bottom = chrome.rim_bottom;
        look.rim_in = 0;
        look.rim_side = 0;
        // Live 27.2 has no dark outline round the light pill: the track runs straight into its AA.
        look.ring = (chrome.outline | 0xFF_000000, chrome.outline_weights.map(|weight| weight * outline));
        look.line = chrome.divider;
        look.ink = chrome.ink_front;
        look.ink_rest = chrome.ink_track;
        look.over = chrome.over_track;
        look.over_front = chrome.over_front;
        look.cross = with_alpha(0xFF_FFFFFF, 0.60);
        look.disc = with_alpha(0xFF_FFFFFF, 0.11);
        look.speaker = [0.50, 0.65, 0.95];
        look
    }

    /// The ink of a tab. Dark live 27.2 uses the same light 90% white on both; the light theme
    /// keeps a little difference between the tab in front and the ones behind.
    pub(super) fn tab_ink(&self, lit: bool) -> u32 {
        if lit { self.ink } else { self.ink_rest }
    }

    /// The same on the Compact layout's bar: its lines are fainter, and its × a disc of its own.
    fn compact(self) -> Self {
        let line = with_alpha(self.line | 0xFF00_0000, if self.dark { 0.06 } else { 0.054 });
        let (rim, over_front) = if self.dark { (self.rim, with_alpha(0xFF_FFFFFF, 0.04)) } else { (self.rim, self.over_front) };
        Self { compact: true, line, rim, over_front, ..self }
    }

    /// The light inside the edge of a capsule with the keyboard's `ring` round it.
    pub(super) fn ringed(&mut self, ring: u32) {
        self.rim = raise(ring, 34.0);
        self.rim_bottom = self.rim;
        self.rim_side = self.rim;
    }
}

/// Fills `rect` with the same continuous squircle corners as the toolbar glass.
pub(super) fn pill(canvas: &mut Canvas<'_>, rect: RectF, argb: u32) {
    if rect.width <= 0.0 || !canvas.is_visible(rect) {
        return;
    }
    let apple = apple_pill_eligible(rect);
    let radius = super::glass::squircle_radius(rect);
    // Apple's continuous corner reaches E·r along the straight edge; the ordinary continuous
    // rectangle reaches at most half its height.
    let span = if apple { apple_pill_span(rect) } else { rect.height * 0.5 };
    let from = (rect.x + span).ceil().min(rect.right());
    let to = (rect.right() - span).floor().max(from);
    canvas.fill_rect(RectF::new(from, rect.y, to - from, rect.height), argb);
    let around = |x: f32, y: f32| {
        if apple {
            0.5 - apple_pill_coverage(x, y, rect)
        } else {
            rounded_rect_sdf(x, y, rect, radius).0
        }
    };
    canvas.fill_sdf(RectF::new(rect.x - 1.0, rect.y - 1.0, from - rect.x + 1.0, rect.height + 2.0), argb, around);
    canvas.fill_sdf(RectF::new(to, rect.y - 1.0, rect.right() - to + 1.0, rect.height + 2.0), argb, around);
}

/// The dark border round the light tab in front: it sits on the track and is a touch stronger on
/// a darker band, as Safari's white capsule is.
fn light_ring(bar: u32, focused: bool) -> [f32; 3] {
    let strong = (0.5 + (255.0 - light(bar)) / 50.0).clamp(0.5, 1.0) * if focused { 1.0 } else { 0.25 };
    [0.04 + 0.05 * strong, 0.045 + 0.05 * strong, 0.05 + 0.05 * strong]
}

/// The light inside the top and the foot of the tab in front, as a fraction of its rim, against
/// depth in DIPs, from the final fit of the live 27.2 captures: a crisp one-pixel line at the edge
/// and a short tail, not the broad glow of the older still. The rows under the top edge are 1.0,
/// 0.214, 0.130, 0.077, 0.038, 0.035 and 0.0 of the way from the face to the rim, symmetric at
/// the foot (neutral face 146 -> rim 175: 175, 152, 150, 148, 147, 147, 146; red face 208,140,140
/// -> rim 247,165,165: 247, 216, 213, 211, 210, 209, 208).
const TAB_RIM: [(f32, f32); 14] = [
    (0.0, 1.0),
    (0.5, 1.0),
    (1.0, 0.55),
    (1.5, 0.214),
    (2.0, 0.17),
    (2.5, 0.130),
    (3.0, 0.10),
    (3.5, 0.077),
    (4.0, 0.058),
    (4.5, 0.038),
    (5.0, 0.0365),
    (5.5, 0.035),
    (6.0, 0.015),
    (6.5, 0.0),
];

fn tab_rim(depth: f32) -> f32 {
    if depth <= 0.0 {
        return TAB_RIM[0].1;
    }
    for pair in TAB_RIM.windows(2) {
        let ((d0, a0), (d1, a1)) = (pair[0], pair[1]);
        if depth <= d1 {
            let t = (depth - d0) / (d1 - d0).max(1e-6);
            return a0 + (a1 - a0) * t;
        }
    }
    0.0
}

/// The rim's angular falloff around the rounded ends: the fraction of the flat rim's brightness
/// against the cosine of the angle from the top (or the foot, symmetrically) of the pill.
///
/// Real-Mac 4K arcs (`dark-rims-backgrounds.md` §9.1) measure 0.80 / 0.60 / 0.40 / 0.25 / 0.10 /
/// 0.02 / 0 at 0 / 15 / 30 / 45 / 60 / 75 / 90°, normalised here so the flat top stays 1.0 (the
/// foot's arcs, 0.70 / 0.52 / 0.39 / 0.20 / 0.10 / 0.03 / 0, normalise to nearly the same curve).
/// The live 27.2 light pill follows it too: about a fifth of the top lift at 45° and nothing by
/// 70°, where a plain normal (cosine) would still be at 0.71 and 0.34. Only the rounded ends are
/// shaped; the flat top and foot keep the full rim measured in `TAB_RIM`.
const RIM_ARC: [(f32, f32); 7] = [
    (0.0, 0.0),
    (0.259, 0.03),
    (0.5, 0.13),
    (0.707, 0.30),
    (0.866, 0.52),
    (0.966, 0.75),
    (1.0, 1.0),
];

/// The rim's share at `c`, the cosine of the angle from the top or the foot of the pill.
fn rim_arc(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    for pair in RIM_ARC.windows(2) {
        let ((c0, a0), (c1, a1)) = (pair[0], pair[1]);
        if c <= c1 {
            let t = (c - c0) / (c1 - c0).max(1e-6);
            return a0 + (a1 - a0) * t;
        }
    }
    1.0
}

/// A soft separator between two plain tabs that share the bar: 1.5 DIP wide, 19 DIP tall, with
/// round caps, as Safari 27.2's dark still shows it (72/80/63 over a track of 53).
fn separator(canvas: &mut Canvas<'_>, cx: f32, cy: f32, color: u32, s: f32) {
    let w = 1.5 * s;
    let h = 19.0 * s;
    let rect = RectF::new(cx - w * 0.5, cy - h * 0.5, w, h);
    let radius = w * 0.5;
    canvas.fill_sdf(RectF::new(rect.x - 1.0, rect.y - 1.0, rect.width + 2.0, rect.height + 2.0), color, |x, y| {
        rounded_rect_sdf(x, y, rect, radius).0
    });
}

/// The coverage of the dark tab bar's feathered glass edge at the rounded ends: live Safari 27.2's
/// active capsule ramps over about 1.4 DIP at the flank apex and 2.5 DIP across the shoulders. Fit
/// of the live capture (`restored_after_validation.png`, coverage against the `apple_pill_sdf`
/// distance): `cov = 0.5 + (o - d)/w` with `o = +0.35`, `w = 1.4` at the apex (`|nx| = 1`) and
/// `o = -0.10`, `w = 2.5` at the top of the shoulder (`|nx| = 0`); RMSE 0.089 against the live
/// pixels versus 0.175 for a one-pixel analytic cut. The flat top and foot never take it: they
/// keep the exact analytic coverage, and with it the measured rim in `TAB_RIM`.
fn cap_coverage(d: f32, side: f32, s: f32) -> f32 {
    let t = ((side - 0.2) / 0.75).clamp(0.0, 1.0);
    let t = t * t * (3.0 - 2.0 * t);
    let w = (2.5 - 1.1 * t) * s;
    let o = (-0.10 + 0.45 * t) * s;
    (0.5 + (o - d) / w).clamp(0.0, 1.0)
}

/// The dark bar's active pill: the face and its rim composited with the feathered cap coverage,
/// over whatever lies beneath (the track, or another tab while this one is dragged).
///
/// The feathered coverage is what makes Safari's active tab read as a soft glass pill instead of a
/// hard grey slab: the face and the rim are both weighted by it, so the rim tapers into the track
/// around the shoulders and the cap no longer steps one pixel at a time. The flat top and foot
/// stay exact (the measured `TAB_RIM` rows). There is deliberately no dark end-cap edge on this
/// pill: live Safari 27.2's active tab is the light page-derived pill, whose caps have no dark
/// contour (WSM capture); the dark corner belongs to the dark glass material (`glass.rs`) and was
/// measured on the 4K dark capsules, not on this pill. The old outside `flank_dark_edge` read as
/// a black ring around the light pill at 1x. `look.ring` stays as the hook for a model-supplied
/// outline (zero in dark 27.2) and draws just outside the cap by the boundary normal.
fn dark_front_capsule(canvas: &mut Canvas<'_>, rect: RectF, look: &Look, s: f32) {
    let face = [
        ((look.front >> 16) & 0xFF) as f32,
        ((look.front >> 8) & 0xFF) as f32,
        (look.front & 0xFF) as f32,
    ];
    let border = look.border.max(0.25);
    let rim_top = (look.rim >> 24) as f32 / 255.0;
    let rim_bottom = (look.rim_bottom >> 24) as f32 / 255.0;
    let rimmed = rim_top > 0.002 || rim_bottom > 0.002;
    let rim_top_rgb = [((look.rim >> 16) & 255) as f32, ((look.rim >> 8) & 255) as f32, (look.rim & 255) as f32];
    let rim_bottom_rgb = [
        ((look.rim_bottom >> 16) & 255) as f32,
        ((look.rim_bottom >> 8) & 255) as f32,
        (look.rim_bottom & 255) as f32,
    ];
    let ring_rgb = [((look.ring.0 >> 16) & 0xFF) as f32, ((look.ring.0 >> 8) & 0xFF) as f32, (look.ring.0 & 0xFF) as f32];
    let [over, beside, under] = look.ring.1;
    let radius = super::glass::squircle_radius(rect);
    let apple = apple_pill_eligible(rect);
    let end_span = if apple { apple_pill_span(rect) } else { rect.height * 0.5 };
    let flat_half = if apple { (rect.width * 0.5 - end_span).max(0.0) } else { 0.0 };
    let shade = (INSET * s).round().max(1.0);
    // The farthest any of the rim, the feather or the ring reaches outside the rect.
    let reach = shade.max(2.0 * s) + 1.5;
    let area = ClipRect::from_rect_f(RectF::new(rect.x - reach, rect.y - reach, rect.width + reach * 2.0, rect.height + reach * 2.0))
        .intersect(canvas.clip);
    if area.is_empty() {
        return;
    }
    let cx = rect.center_x();
    // The straight middle deeper than the rim reaches is plain face: fill it once, not pixel by pixel.
    let deep = if rimmed { (8.0 * s * border).min(rect.height * 0.5) } else { 0.0 };
    let deep_y0 = (rect.y + deep).ceil() as i32;
    let deep_y1 = (rect.bottom() - deep).floor() as i32;
    let filled = deep_y1 > deep_y0 && flat_half > 1.5;
    if filled {
        canvas.fill_rect(RectF::new(rect.x + end_span, deep_y0 as f32, rect.width - end_span * 2.0, (deep_y1 - deep_y0) as f32), look.front);
    }
    for y in area.y0..area.y1 {
        let py = y as f32 + 0.5;
        let deep_row = filled && y >= deep_y0 && y < deep_y1;
        for x in area.x0..area.x1 {
            let px = x as f32 + 0.5;
            let offset = (px - cx).abs();
            if deep_row && offset <= flat_half - 1.5 {
                continue;
            }
            let (d, nx, ny) = if apple {
                apple_pill_sdf(px, py, rect)
            } else {
                rounded_rect_sdf(px, py, rect, radius)
            };
            let index = y as usize * canvas.width + x as usize;
            let mut pixel = canvas.pixels[index];
            // The flat top and foot are pixel-exact: analytic coverage there keeps the measured rim.
            let sharp = (0.5 - d).clamp(0.0, 1.0);
            let cov = if apple && offset <= flat_half {
                sharp
            } else {
                // Ease the feathered cap into the exact flat rows near the shoulder's start.
                let side = nx.abs();
                let k = ((side - 0.08) / 0.37).clamp(0.0, 1.0);
                let k = k * k * (3.0 - 2.0 * k);
                sharp + (cap_coverage(d, side, s) - sharp) * k
            };
            if cov > 0.001 {
                let mut inside = face;
                if rimmed && d < 0.5 * s {
                    let fall = tab_rim((-d).max(0.0) / (s * border));
                    let a_top = fall * rim_top * rim_arc((-ny).max(0.0));
                    let a_bottom = fall * rim_bottom * rim_arc(ny.max(0.0));
                    let light = a_top + a_bottom;
                    if light > 0.002 {
                        for c in 0..3 {
                            inside[c] = inside[c] * (1.0 - light) + a_top * rim_top_rgb[c] + a_bottom * rim_bottom_rgb[c];
                        }
                    }
                }
                let base = [((pixel >> 16) & 0xFF) as f32, ((pixel >> 8) & 0xFF) as f32, (pixel & 0xFF) as f32];
                let ch = |c: usize| (base[c] * (1.0 - cov) + inside[c] * cov).round().clamp(0.0, 255.0) as u32;
                pixel = 0xFF00_0000 | ch(0) << 16 | ch(1) << 8 | ch(2);
            }
            // The model's own outline, when there is one, sits just outside the cap by the normal.
            if d > 0.0 {
                let t = (d / shade).clamp(0.0, 1.0);
                let up = (-ny).max(0.0);
                let down = ny.max(0.0);
                let weight = nx * nx * beside + up * up * over + down * down * under;
                let a = weight * (1.0 - t) * (1.0 - 0.35 * t);
                if a > 0.002 {
                    let base = [((pixel >> 16) & 0xFF) as f32, ((pixel >> 8) & 0xFF) as f32, (pixel & 0xFF) as f32];
                    let ch = |c: usize| (base[c] * (1.0 - a) + ring_rgb[c] * a).round().clamp(0.0, 255.0) as u32;
                    pixel = 0xFF00_0000 | ch(0) << 16 | ch(1) << 8 | ch(2);
                }
            }
            canvas.pixels[index] = pixel;
        }
    }
}

/// The hover light over the active pill, with the same feathered coverage as its face so the faint
/// 4% wash ends where the pill does: softly around the caps and exactly on the flat rows.
fn front_over(canvas: &mut Canvas<'_>, rect: RectF, argb: u32, s: f32) {
    let alpha = (argb >> 24) as f32 / 255.0;
    if alpha <= 0.001 {
        return;
    }
    let radius = super::glass::squircle_radius(rect);
    let apple = apple_pill_eligible(rect);
    let end_span = if apple { apple_pill_span(rect) } else { rect.height * 0.5 };
    let flat_half = if apple { (rect.width * 0.5 - end_span).max(0.0) } else { 0.0 };
    let reach = 2.0 * s + 2.0;
    let area = ClipRect::from_rect_f(RectF::new(rect.x - reach, rect.y - reach, rect.width + reach * 2.0, rect.height + reach * 2.0))
        .intersect(canvas.clip);
    let cx = rect.center_x();
    for y in area.y0..area.y1 {
        let py = y as f32 + 0.5;
        for x in area.x0..area.x1 {
            let px = x as f32 + 0.5;
            let (d, nx, _ny) = if apple {
                apple_pill_sdf(px, py, rect)
            } else {
                rounded_rect_sdf(px, py, rect, radius)
            };
            let sharp = (0.5 - d).clamp(0.0, 1.0);
            let cov = if apple && (px - cx).abs() <= flat_half {
                sharp
            } else {
                let side = nx.abs();
                let k = ((side - 0.08) / 0.37).clamp(0.0, 1.0);
                let k = k * k * (3.0 - 2.0 * k);
                sharp + (cap_coverage(d, side, s) - sharp) * k
            };
            if cov > 0.001 {
                canvas.blend_pixel(x, y, straight_to_premul(with_alpha(argb, alpha * cov)));
            }
        }
    }
}

/// The capsule in front, `rect`: its face and the lines of light inside its edge.
///
/// The dark bar's active pill uses the feathered cap coverage (`dark_front_capsule`) so its glass
/// edge and rim match live Safari 27.2; the light theme's white pill keeps its thin dark contour
/// (`light_front_capsule`). The Compact layout's address field and Drops arrive already shaped and
/// keep the measured rendering of the glass field (`field_capsule`).
pub(super) fn front_capsule(canvas: &mut Canvas<'_>, rect: RectF, look: &Look, s: f32) {
    if look.field || !look.tabbar {
        field_capsule(canvas, rect, look, s);
        return;
    }
    if !look.dark {
        light_front_capsule(canvas, rect, look, s);
        return;
    }
    dark_front_capsule(canvas, rect, look, s);
}

/// The light theme's white pill: the measured white face, the thin dark contour all round it and
/// the light lines inside an edge (which the light tab palette leaves off).
fn light_front_capsule(canvas: &mut Canvas<'_>, rect: RectF, look: &Look, s: f32) {
    pill(canvas, rect, look.front);
    let shade = (INSET * s).round().max(1.0);
    let radius = super::glass::squircle_radius(rect);
    let apple = apple_pill_eligible(rect);
    let end_span = if apple { apple_pill_span(rect) } else { rect.height * 0.5 };
    let area = ClipRect::from_rect_f(RectF::new(rect.x - shade, rect.y - shade, rect.width + shade * 2.0, rect.height + shade * 2.0)).intersect(canvas.clip);
    let straight = (rect.x + end_span, rect.right() - end_span);
    let (ring, [over, beside, under]) = look.ring;
    let border = look.border.max(0.25);
    let rim_len = 8.0 * s * border;
    let rim_top = (look.rim >> 24) as f32 / 255.0;
    let rim_bottom = (look.rim_bottom >> 24) as f32 / 255.0;
    let rimmed = rim_top > 0.002 || rim_bottom > 0.002;
    let rim_top_rgb = [((look.rim >> 16) & 255) as f32, ((look.rim >> 8) & 255) as f32, (look.rim & 255) as f32];
    let rim_bottom_rgb = [((look.rim_bottom >> 16) & 255) as f32, ((look.rim_bottom >> 8) & 255) as f32, (look.rim_bottom & 255) as f32];
    for y in area.y0..area.y1 {
        let py = y as f32 + 0.5;
        // Inside the straight run the light is axis-aligned, so the face and the ring there are
        // plain fills: skip them to keep the per-frame cost to the rims, the caps and the ring.
        let deep = if rimmed {
            py > rect.y + rim_len && py < rect.bottom() - rim_len
        } else {
            py > rect.y + shade && py < rect.bottom() - shade
        };
        for x in area.x0..area.x1 {
            let px = x as f32 + 0.5;
            if deep && px > straight.0 && px < straight.1 {
                continue;
            }
            let (d, nx, ny) = if apple {
                apple_pill_sdf(px, py, rect)
            } else {
                rounded_rect_sdf(px, py, rect, radius)
            };
            if d > 0.0 {
                // The ring falls away over the two DIPs of track between the pill and its share.
                // Weighted by the normal; `TabChrome.outline` is zero in dark and the light theme
                // keeps its thin dark edge here.
                let t = (d / shade).clamp(0.0, 1.0);
                let side = nx.abs();
                let up = (-ny).max(0.0);
                let down = ny.max(0.0);
                let weight = side * side * beside + up * up * over + down * down * under;
                let a = weight * (1.0 - t) * (1.0 - 0.35 * t);
                if a > 0.002 {
                    canvas.blend_pixel(x, y, straight_to_premul(with_alpha(ring, a)));
                }
            }
            if rimmed && d < 0.5 {
                // A soft light inside the top and the foot only; around the rounded ends it
                // follows the boundary and falls away with Safari's measured arc, so the shoulders
                // dim instead of staying bright where the flat top turns into the cap.
                let (top, bottom) = (rim_arc((-ny).max(0.0)), rim_arc(ny.max(0.0)));
                let fall = tab_rim((-d) / (s * border));
                let (a_top, a_bottom) = (fall * rim_top * top, fall * rim_bottom * bottom);
                let light = a_top + a_bottom;
                if light > 0.002 {
                    let index = y as usize * canvas.width + x as usize;
                    let pixel = &mut canvas.pixels[index];
                    // The light tends to its own colour, top and foot separately: white on the
                    // neutral bar, page-tinted on a coloured one.
                    let lift = |shift: u32, top_c: f32, bottom_c: f32| {
                        let base = ((*pixel >> shift) & 0xFF) as f32;
                        let c = base * (1.0 - light) + a_top * top_c + a_bottom * bottom_c;
                        c.round().clamp(0.0, 255.0) as u32
                    };
                    *pixel = 0xFF00_0000
                        | lift(16, rim_top_rgb[0], rim_bottom_rgb[0]) << 16
                        | lift(8, rim_top_rgb[1], rim_bottom_rgb[1]) << 8
                        | lift(0, rim_top_rgb[2], rim_bottom_rgb[2]);
                }
            }
        }
    }
}

/// The Compact layout's address field, which is also the tab in front there: the measured glass
/// capsule (its light inside, the shade round it and the dark hairline at its sides).
fn field_capsule(canvas: &mut Canvas<'_>, rect: RectF, look: &Look, s: f32) {
    pill(canvas, rect, look.front);
    let wide = if look.dark { (s * look.border).max(0.25) } else { s.round().max(1.0) };
    let shade = (INSET * s).round();
    let radius = super::glass::squircle_radius(rect);
    let apple = apple_pill_eligible(rect);
    let end_span = if apple { apple_pill_span(rect) } else { rect.height * 0.5 };
    let area = ClipRect::from_rect_f(RectF::new(rect.x - shade, rect.y - shade, rect.width + shade * 2.0, rect.height + shade * 2.0)).intersect(canvas.clip);
    // How much of the pixel whose middle is `d` out lies between `a` and `b`.
    let band = |d: f32, a: f32, b: f32| ((d + 0.5).min(b) - (d - 0.5).max(a)).clamp(0.0, 1.0);
    let straight = (rect.x + end_span, rect.right() - end_span);
    let (ring, [over, beside, under]) = look.ring;
    let border = look.border.max(0.25);
    let rim_len = 10.5 * s * border;
    let top_scale = ((look.rim >> 24) as f32 / 255.0) / 0.29;
    let bottom_scale = ((look.rim_bottom >> 24) as f32 / 255.0) / 0.32;
    for y in area.y0..area.y1 {
        let py = y as f32 + 0.5;
        let deep = py > rect.y + rim_len && py < rect.bottom() - rim_len;
        for x in area.x0..area.x1 {
            let px = x as f32 + 0.5;
            if deep && px > straight.0 && px < straight.1 {
                continue;
            }
            let (d, nx, ny) = if apple {
                apple_pill_sdf(px, py, rect)
            } else {
                rounded_rect_sdf(px, py, rect, radius)
            };
            let outside = band(d, 0.0, shade);
            if outside > 0.0 {
                let up = if ny < 0.0 { over } else { under };
                let a = beside * nx * nx + up * ny * ny;
                canvas.blend_pixel(x, y, straight_to_premul(with_alpha(ring, a * outside)));
                // On the dark bar the front tab's dark hairline lies on the track outside it, a
                // full pixel and then a half one, as Safari's: 39 -> 19 -> 30 -> 52 -> 57.
                if look.dark {
                    let dark = (look.rim_side >> 24) as f32 / 255.0 * nx.abs();
                    let a = dark * band(d, 0.0, wide);
                    if a > 0.002 {
                        canvas.blend_pixel(x, y, straight_to_premul(with_alpha(0xFF_000000, a)));
                    }
                }
            }
            if look.dark {
                // A soft light inside the top and the foot only: the dark side hairline is on the
                // track outside it.
                if d < 0.5 {
                    let (top, bottom) = ((-ny).max(0.0), ny.max(0.0));
                    let (r_top, r_bottom) = super::glass::front_rim((-d) / (s * border));
                    // Not divided by their sum: around the round ends the light tapers with the
                    // square of the normal instead of wrapping a bright ring round the cap.
                    let light = r_top * top_scale * top + r_bottom * bottom_scale * bottom;
                    if light > 0.002 {
                        let index = y as usize * canvas.width + x as usize;
                        let pixel = &mut canvas.pixels[index];
                        let lift = |channel: u32| {
                            let c = (channel as f32) * (1.0 - light) + 255.0 * light;
                            c.round().clamp(0.0, 255.0) as u32
                        };
                        *pixel = 0xFF00_0000 | lift((*pixel >> 16) & 0xFF) << 16 | lift((*pixel >> 8) & 0xFF) << 8 | lift(*pixel & 0xFF);
                    }
                }
            } else {
                for (color, a) in [(look.rim, band(-d, 0.0, wide)), (look.rim_in, band(-d, wide, wide * 2.0))] {
                    if a > 0.002 {
                        canvas.blend_pixel(x, y, straight_to_premul(with_alpha(color, a)));
                    }
                }
            }
        }
    }
}

/// Whether `tab` makes a sound, or was silenced.
pub(super) fn sounds(tab: &Tab) -> bool {
    tab.playing_audio || tab.muted
}

/// Whether `tab` has its speaker on it: the one in front has it in the address field, which in
/// Compact is that tab.
pub(super) fn has_speaker(tab: &Tab, front: Option<u64>, mode: TabLayout) -> bool {
    sounds(tab) && (mode == TabLayout::Compact || front != Some(tab.id))
}

/// The speaker of a tab, its middle at `x`: silenced, nothing comes out of it.
pub(super) fn tab_speaker(canvas: &mut Canvas<'_>, x: f32, cy: f32, muted: bool, argb: u32, s: f32) {
    let (left, waves) = if muted { (x - 3.4 * s, 0) } else { (x - 7.6 * s, 3) };
    speaker(canvas, left, cy, waves, argb, s);
}

/// The address field's, its middle at `x`: two waves, 12 points high, as Safari's.
pub(super) fn field_speaker(canvas: &mut Canvas<'_>, x: f32, cy: f32, muted: bool, argb: u32, s: f32) {
    let s = s * 1.07;
    let (left, waves) = if muted { (x - 3.4 * s, 0) } else { (x - 6.4 * s, 2) };
    speaker(canvas, left, cy, waves, argb, s);
}

/// A speaker with its left end at `x`, `waves` coming out of it.
fn speaker(canvas: &mut Canvas<'_>, x: f32, cy: f32, waves: usize, argb: u32, s: f32) {
    let cone = [
        (x + 2.2 * s, cy - 2.3 * s),
        (x + 6.8 * s, cy - 5.6 * s),
        (x + 6.8 * s, cy + 5.6 * s),
        (x + 2.2 * s, cy + 2.3 * s),
    ];
    let body = RectF::new(x, cy - 2.4 * s, 4.4 * s, 4.8 * s);
    let (ox, half, reach) = (x + 5.2 * s, 0.65 * s, 0.70f32);
    let bounds = RectF::new(x - 1.0, cy - 7.0 * s, 17.0 * s + 2.0, 14.0 * s);
    canvas.fill_sdf(bounds, argb, |px, py| {
        let mut d = marks::convex_edge(&cone, px, py).min(rounded_rect_sdf(px, py, body, s).0);
        let (dx, dy) = (px - ox, py - cy);
        let far = (dx * dx + dy * dy).sqrt();
        for n in 0..waves {
            let r = (4.2 + 2.75 * n as f32) * s;
            // Along the arc, its thickness; past its ends, how far they are.
            let arc = if dy.atan2(dx).abs() <= reach {
                (far - r).abs()
            } else {
                ((dx - r * reach.cos()).powi(2) + (dy.abs() - r * reach.sin()).powi(2)).sqrt()
            };
            d = d.min(arc - half);
        }
        d
    });
}

/// `icon` without its colours.
fn greyed(icon: &IconBitmap) -> IconBitmap {
    let grey = |&p: &u32| {
        let v = light(p).round().min(255.0) as u32;
        (p & 0xFF00_0000) | (v << 16) | (v << 8) | v
    };
    IconBitmap::new(icon.width, icon.height, icon.bgra_premul.iter().map(grey).collect())
}

/// A tab's name on the bar: a page that has not said its own yet has none.
pub(super) fn name<'a>(tab: &'a Tab, strings: &'a SonariStrings) -> Cow<'a, str> {
    if tab.loading && tab.title.trim().is_empty() && !is_own_page(&tab.url) {
        return strings.tab_untitled.into();
    }
    tab.label(strings.page_start)
}

impl Scene {
    pub(super) fn draw_tab_bar(&mut self, canvas: &mut Canvas<'_>, layout: &Layout, view: &View<'_>, palette: &Palette, dark: bool) {
        if layout.bar_row().is_none() {
            return;
        }
        let s = layout.scale;
        let compact = layout.mode == TabLayout::Compact;
        // Only Separate and Vertical share the tab bar (the track of pills); Compact draws its
        // address field and Drops its glass island, and both keep their own measured rendering.
        let shared = matches!(layout.mode, TabLayout::Separate | TabLayout::Vertical);
        let bar = band_colours(view, palette).1;
        // While Safari's spring moves the tab in front the track keeps the true band; only the
        // light pill (and its rim) follows the animated colour (`View::chrome_tint`).
        let material = view.chrome_tint.unwrap_or(bar);
        let look = if shared { Look::tabs_moving(bar, material, dark, view.lights.state.focused) } else { Look::of(bar, dark, view.lights.state.focused) };
        let look = if compact { look.compact() } else { look };
        if !compact {
            // The strip itself is the toolbar's band; only the tab capsules sit on it.
            if let Some(strip) = layout.tab_strip {
                let line = s.round().max(1.0);
                canvas.fill_rect(
                    RectF::new(strip.x, strip.y, strip.width, (strip.height - line).max(0.0)),
                    bar | 0xFF00_0000,
                );
            }
        }
        let (inset, line_h) = if compact { (tab_compact::INSET, tab_compact::LINE_H) } else { (INSET, LINE_H) };
        let line = s.round().max(1.0);
        let tabs = view.tabs.all();
        let front = view.tabs.active_index();
        let held = view.drag.map(|(n, _)| n);
        // The page beside the one in front is seen too: its tab is half as raised.
        let other = layout.cut.map(|cut| cut.other);
        let over = layout.tab_of(view.hovered).filter(|_| held.is_none());
        // Pinned tabs have a circle each before the bar; in Compact they are on it.
        let pinned = if compact { 0 } else { layout.pinned.min(layout.tabs.len()) };
        for &pin in layout.tabs[..pinned].iter().filter(|r| r.width > 0.0) {
            pill(canvas, pin, look.track);
        }
        let track = layout.track.filter(|track| track.width > 0.0);
        if let Some(track) = track {
            pill(canvas, track, look.track);
        } else if shared {
            // A bar without a shared track: each tab is a pill of its own, inset like the front.
            for &rect in layout.tabs.iter().skip(pinned).filter(|rect| rect.width > 0.0) {
                pill(canvas, capsule(rect, inset, s), look.track);
            }
        }
        // A soft line between two tabs that share the bar and are both plain; a gap of its own
        // between tabs (a layout with separate pills) needs no line.
        let mut last: Option<usize> = None;
        for (n, r) in layout.tabs.iter().enumerate().skip(pinned).filter(|(_, r)| r.width > 0.0) {
            let plain = |k: usize| k != front && Some(k) != other && Some(k) != over && Some(k) != held;
            if let Some(prev) = last.replace(n)
                && let Some(before) = layout.tabs.get(prev)
                && plain(prev)
                && plain(n)
                && r.x - before.right() <= 2.0 * s
            {
                let boundary = (before.right() + r.x) * 0.5;
                if track.is_some_and(|t| boundary > t.x + 2.0 * s && boundary < t.right() - 2.0 * s) {
                    if compact {
                        let x = r.x - line;
                        let h = (line_h * s).round();
                        canvas.fill_rect(RectF::new(x, (r.center_y() - h * 0.5).round(), line, h), look.line);
                    } else {
                        separator(canvas, boundary, r.center_y(), look.line, s);
                    }
                }
            }
        }
        // Whether the bar is scrolled: tabs go under its ends, and under the one in front.
        let scrolled = layout.track.filter(|track| layout.tabs[pinned..].iter().any(|r| r.width > 0.0 && (r.x < track.x - 0.5 || r.right() > track.right() + 0.5)));
        let wall = layout.tabs.get(front).filter(|r| front >= pinned && r.width > 0.0 && scrolled.is_some() && held.is_none());
        for (n, (tab, &rect)) in tabs.iter().zip(&layout.tabs).enumerate() {
            if n == front || Some(n) == held || rect.width <= 0.0 {
                continue;
            }
            let mut room = if n < pinned || track.is_none() { rect } else { track.unwrap_or_default() };
            if let Some(wall) = wall.filter(|_| n >= pinned) {
                let (from, to) = if n < front { (room.x, wall.x) } else { (wall.right(), room.right()) };
                room = RectF::new(from, room.y, (to - from).max(0.0), room.height);
            }
            let mut inner = canvas.with_clip(ClipRect::from_rect_f(room));
            if !inner.is_visible(rect) {
                continue;
            }
            let raised = |clear: bool| if shared { capsule(rect, inset, s) } else { side_capsule(rect, clear, inset, s) };
            if other == Some(n) {
                pill(&mut inner, raised(true), opaque_mix(look.track, look.front, 0.5));
            }
            if over == Some(n) {
                let clear = shared || other == Some(n) || n < pinned || compact && rect.width < TITLE_LEAST * s;
                pill(&mut inner, raised(clear), look.over);
            }
            self.bar_tab(&mut inner, layout, view, palette, &look, n, tab, rect, other == Some(n));
        }
        // Tabs cut by the bar's round ends, while it is scrolled.
        if let Some(track) = scrolled {
            canvas.round_corners(track, track.height * 0.5, bar);
        }
        // The one in front, and the one held, over the others.
        for n in [Some(front), held.filter(|&h| h != front)].into_iter().flatten() {
            let (Some(tab), Some(&rect)) = (tabs.get(n), layout.tabs.get(n)) else {
                continue;
            };
            if rect.width <= 0.0 || held == Some(n) && view.drag_torn {
                continue;
            }
            let dx = view.drag.filter(|d| d.0 == n).map_or(0.0, |d| d.1).round();
            let rect = RectF::new(rect.x + dx, rect.y, rect.width, rect.height);
            if compact && n == front {
                self.draw_field_tab(canvas, layout, view, palette, &look, bar, tab, rect, over == Some(n));
                continue;
            }
            let shape = if shared { capsule(rect, inset, s) } else { side_capsule(rect, true, inset, s) };
            front_capsule(canvas, shape, &look, s);
            if over == Some(n) {
                if shared && look.dark {
                    front_over(canvas, shape, look.over_front, s);
                } else {
                    pill(canvas, shape, look.over_front);
                }
            }
            self.bar_tab(canvas, layout, view, palette, &look, n, tab, rect, true);
        }
    }

    /// What is on tab `index`, in its share `rect` of the bar. `lit` is whether it is the one in
    /// front (or the one sliding in beside it); its ink comes from `Look::tab_ink`.
    #[allow(clippy::too_many_arguments)]
    fn bar_tab(&mut self, canvas: &mut Canvas<'_>, layout: &Layout, view: &View<'_>, palette: &Palette, look: &Look, index: usize, tab: &Tab, rect: RectF, lit: bool) {
        let coming = view.bar.going.get(&tab.id).filter(|going| going.here < 1.0);
        if let Some(going) = coming {
            self.bar_tab_coming(canvas, layout, view, palette, look, index, tab, rect, lit, going.here);
        } else if self.bar_tab_face(canvas, layout, view, palette, look, index, tab, rect, lit) {
            self.bar_extras(canvas, layout, view, look, index, tab, rect);
        }
    }

    /// What is on tab `index` while it comes, `here` of it there: in the tab in front it shows little
    /// by little, and on one opened behind out of a blur too, as in Safari.
    #[allow(clippy::too_many_arguments)]
    fn bar_tab_coming(&mut self, canvas: &mut Canvas<'_>, layout: &Layout, view: &View<'_>, palette: &Palette, look: &Look, index: usize, tab: &Tab, rect: RectF, lit: bool, here: f32) {
        let x = rect.x.floor();
        let (w, h) = ((rect.right() - x).ceil().max(0.0) as usize, rect.height.ceil().max(0.0) as usize);
        if w == 0 || h == 0 {
            return;
        }
        let Coming { mut pixels, mut planes } = std::mem::take(&mut self.coming);
        pixels.clear();
        pixels.resize(w * h, 0);
        let own = RectF::new(rect.x - x, 0.0, rect.width, rect.height);
        self.bar_tab_face(&mut Canvas::new(&mut pixels, w, h), layout, view, palette, look, index, tab, own, lit);
        if !lit {
            blur(&mut pixels, &mut planes, (w, h), (COMES_BLURRED * layout.scale * (1.0 - here)).round() as usize);
        }
        // What does not fit yet ends where the tab does, round as it is.
        keep_within(&mut pixels, w, if lit { capsule(own, INSET, layout.scale) } else { own });
        let face = IconBitmap::new(w as u32, h as u32, pixels);
        canvas.blit_bitmap(&face, RectF::new(x, rect.y, w as f32, h as f32), here);
        self.coming = Coming { pixels: face.bgra_premul, planes };
    }

    /// The icon and the title of tab `index`, in its share `rect` of the bar. Whether there is room for
    /// more than its icon.
    #[allow(clippy::too_many_arguments)]
    fn bar_tab_face(&mut self, canvas: &mut Canvas<'_>, layout: &Layout, view: &View<'_>, palette: &Palette, look: &Look, index: usize, tab: &Tab, rect: RectF, lit: bool) -> bool {
        let s = layout.scale;
        let ink = look.tab_ink(lit);
        let (icon, cy) = (ICON * s, rect.center_y());
        let going = view.bar.going.get(&tab.id).filter(|_| !look.compact);
        // One that comes has what is on it laid out as it will be, and shows as much as it is wide.
        let share = going.filter(|going| going.here < 1.0).map_or(rect.width, |going| going.width);
        let narrow = share < TITLE_LEAST * s;
        if index < layout.pinned || narrow && !view.always_titles {
            self.bar_icon_ink(canvas, tab, view, palette, look, rect.center_x(), cy, s, ink, going.is_some());
            return false;
        }
        let sounds = has_speaker(tab, view.tabs.active_id(), layout.mode);
        let label = name(tab, view.strings);
        let size = (Typography::BODY * s).round();
        // Safari 27.2 live sets the titles of the tabs in front and behind in the same weight (the
        // 6x zooms of the baseline and red captures show identical strokes): the hierarchy is the
        // light pill of the tab in front, not a heavier title.
        let face = FontFace::Regular;
        // Room for the × at one end, and at the other for the speaker, when there is one.
        let (cross, other) = (if narrow { END_ROOM } else { START_ROOM }, if sounds { START_ROOM } else { END_ROOM });
        let (start, end) = if layout.close_right { (other, cross) } else { (cross, other) };
        // In Compact the words keep clear of the icon's plate.
        let (ahead, gap) = if look.compact { ((PLATE - ICON) * 0.5 * s, tab_compact::ICON_GAP + (PLATE - ICON) * 0.5) } else { (0.0, ICON_GAP) };
        let before = if view.show_icons { ahead + icon + gap * s } else { 0.0 };
        let full = self.text.measure_width(&label, face, size);
        // In a share `share` wide, how far from its middle the icon starts, and the title's width.
        let laid = |share: f32| {
            let (left, right) = (start * s - share * 0.5, share * 0.5 - end * s);
            let wide = full.min((right - left - before).max(0.0));
            let group = before + wide;
            ((-group * 0.5).clamp(left, (right - group).max(left)), wide)
        };
        let (from, wide) = laid(share);
        let x = rect.center_x() + from;
        let x = match going {
            None => x.round(),
            // It ends on a whole pixel: all the way it is off by as much as it will be there.
            Some(going) => {
                let home = going.width * 0.5 + laid(going.width).0;
                x + home.round() - home
            }
        };
        if view.show_icons {
            self.bar_icon_ink(canvas, tab, view, palette, look, x + ahead + icon * 0.5, cy, s, ink, going.is_some());
        }
        // Safari's line of text stands 21 px under the bar's top.
        let down = if look.compact { tab_compact::TEXT_UP } else { 0.6 };
        let text = RectF::new(x + before, rect.y + down * s, wide + 2.0, rect.height);
        self.text.draw_text_in_rect(canvas, &label, text, face, size, ink);
        true
    }

    /// The × and the speaker of tab `index`, now at `rect`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn bar_extras(&mut self, canvas: &mut Canvas<'_>, layout: &Layout, view: &View<'_>, look: &Look, index: usize, tab: &Tab, rect: RectF) {
        let s = layout.scale;
        let dx = rect.x - layout.tabs.get(index).map_or(rect.x, |r| r.x);
        let held = view.drag.is_some_and(|(n, _)| n == index);
        let lit = index == view.tabs.active_index()
            || held
            || layout.cut.is_some_and(|cut| cut.other == index);
        let ink = look.tab_ink(lit);
        let cross = view.bar.crosses.get(&tab.id).copied().unwrap_or(0.0);
        if cross > 0.004
            && !held
            && let Some(close) = layout.bar_close(index)
        {
            let (cx, cy) = (close.center_x() + dx, close.center_y());
            if look.compact {
                let ink = with_alpha(ink | 0xFF00_0000, cross * if !look.dark { 0.55 } else if look.field { 0.85 } else { 0.945 });
                tab_compact::closer(canvas, cx, cy, ink, s);
                return self.bar_speaker(canvas, layout, view, look, index, tab, dx, lit);
            }
            let on = view.hovered == Some(Hit::TabClose(index));
            if on {
                canvas.fill_circle(cx, cy, close.height * 0.5, with_alpha(look.disc, cross));
            }
            let ink = if on { look.cross | 0xFF00_0000 } else { look.cross };
            self.fitted.draw(canvas, cup::XMARK, 8.0, cx, cy, with_alpha(ink, cross), s);
        }
        self.bar_speaker(canvas, layout, view, look, index, tab, dx, lit);
    }

    /// The speaker of tab `index`, drawn `dx` from its place.
    #[allow(clippy::too_many_arguments)]
    fn bar_speaker(&mut self, canvas: &mut Canvas<'_>, layout: &Layout, view: &View<'_>, look: &Look, index: usize, tab: &Tab, dx: f32, lit: bool) {
        let s = layout.scale;
        if has_speaker(tab, view.tabs.active_id(), layout.mode)
            && let Some(audio) = layout.bar_audio(index)
        {
            let on = view.hovered == Some(Hit::TabAudio(index));
            let [plain, over, down] = look.speaker;
            let much = if view.bar.pressed == Some(Hit::TabAudio(index)) { down } else if on { over } else { plain };
            let base = look.tab_ink(lit);
            let ink = if look.focused {
                let full = ((look.ink >> 24) as f32 / 255.0).max(0.01);
                let scale = ((base >> 24) as f32 / 255.0) / full;
                with_alpha(base | 0xFF00_0000, (much * scale).min(0.97))
            } else {
                with_alpha(base | 0xFF00_0000, 0.27)
            };
            tab_speaker(canvas, audio.center_x() + dx, audio.center_y(), tab.muted, ink, s);
        }
    }

    /// A tab's icon: its site's favicon, drawn straight on the bar as Safari does, or a tile with
    /// the site's letter; a sign for Sonari's own pages. Nothing turns while a page loads.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn bar_icon(&mut self, canvas: &mut Canvas<'_>, tab: &Tab, view: &View<'_>, palette: &Palette, look: &Look, cx: f32, cy: f32, s: f32) {
        self.bar_icon_ink(canvas, tab, view, palette, look, cx, cy, s, look.ink, false);
    }

    /// The icon of a tab, with `ink` for the marks drawn in the bar's own colour. Safari keeps
    /// every tab's favicon at full colour, behind the front as well as in it. One that `moves` is put
    /// between pixels.
    #[allow(clippy::too_many_arguments)]
    fn bar_icon_ink(&mut self, canvas: &mut Canvas<'_>, tab: &Tab, view: &View<'_>, palette: &Palette, look: &Look, cx: f32, cy: f32, s: f32, ink: u32, moves: bool) {
        let much = if look.focused { 1.0 } else { 0.6 };
        let mut at = square(cx, cy, ICON * s);
        if moves {
            at.x = cx - at.width * 0.5;
        }
        if let Some(icon) = view.icons.get(&tab.id) {
            // Live Safari 27.2 draws every favicon straight on the track, dark ones included
            // (X's black tile, GitHub's white mark, macOSicons' blue tile); there is no plate. The
            // old 18-DIP white plate behind a 16-DIP dark icon left a one-pixel white halo that
            // read as a ring around the neighbouring tab (the user's character.ai icon).
            let grey = (!look.focused).then(|| greyed(icon));
            let icon = grey.as_ref().unwrap_or(icon);
            if moves {
                canvas.blit_bitmap_between(icon, at, much);
            } else {
                canvas.blit_bitmap(icon, at, much);
            }
            return;
        }
        match own_page(&tab.url) {
            Some(OwnPage::NewTab) => self.sign(canvas, marks::STAR, ICON * 0.9 * s, cx, cy, ink),
            Some(_) => self.tab_icon(canvas, tab, view, palette, cx, cy, ICON * s),
            None if look.field => self.fitted.draw(canvas, cup::GLOBE, 13.0, cx, cy, with_alpha(ink | 0xFF00_0000, 0.5 * much), s),
            None => {
                let site = display_address(&tab.url);
                let letter = site.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string());
                let Some(letter) = letter else {
                    self.sign(canvas, marks::STAR, ICON * 0.9 * s, cx, cy, ink);
                    return;
                };
                canvas.fill_rounded_rect(at, 3.5 * s, with_alpha(0xFF_9395A1, much));
                self.text.draw_text_centered(canvas, &letter, at, FontFace::Semibold, (Typography::FOOTNOTE * s).round(), with_alpha(0xFF_FFFFFF, much));
            }
        }
    }
}

/// The capsule of a shared bar's tab, in its share: inset from its sides, its top and its foot.
/// Safari's active tab is a pill inside the track (the live captures have a 28-px face in a 32-px
/// track, the light one a 28-px face in 31), not a full-height block.
fn capsule(rect: RectF, inset: f32, s: f32) -> RectF {
    let inset = (inset * s).round();
    RectF::new(rect.x + inset, rect.y + inset, (rect.width - inset * 2.0).max(0.0), (rect.height - inset * 2.0).max(0.0))
}

/// The pill of the tab in front on the bar that tabs share, where it is now: glass, as the toolbar's
/// capsules are.
pub(super) fn front_glass(layout: &Layout, view: &View<'_>) -> Option<RectF> {
    if !matches!(layout.mode, TabLayout::Separate | TabLayout::Vertical) || layout.tab_strip.is_none() {
        return None;
    }
    let front = view.tabs.active_index();
    let rect = *layout.tabs.get(front).filter(|rect| rect.width > 0.0)?;
    let held = view.drag.filter(|(n, _)| *n == front);
    if held.is_some() && view.drag_torn {
        return None;
    }
    let dx = held.map_or(0.0, |(_, dx)| dx).round();
    Some(capsule(RectF::new(rect.x + dx, rect.y, rect.width, rect.height), INSET, layout.scale)).filter(|glass| glass.width > 0.0)
}

/// What a tab that comes has on it, made apart from the bar: kept from frame to frame.
#[derive(Default)]
pub(super) struct Coming {
    pixels: Vec<u32>,
    planes: Vec<[f32; 4]>,
}

/// Blurs a picture `w` by `h` as a Gaussian of `radius` pixels would.
fn blur(pixels: &mut [u32], planes: &mut Vec<[f32; 4]>, (w, h): (usize, usize), radius: usize) {
    if radius == 0 {
        return;
    }
    planes.clear();
    planes.extend(pixels.iter().map(|&p| [24, 16, 8, 0].map(|at| (p >> at & 0xFF) as f32)));
    for _ in 0..3 {
        box_blur(planes, w, h, radius, true);
        box_blur(planes, w, h, radius, false);
    }
    for (p, plane) in pixels.iter_mut().zip(planes.iter()) {
        *p = plane.iter().fold(0, |all, v| all << 8 | v.round().clamp(0.0, 255.0) as u32);
    }
}

/// Leaves of a picture `w` wide only what is within the capsule that fills `rect`.
fn keep_within(pixels: &mut [u32], w: usize, rect: RectF) {
    let r = rect.width.min(rect.height) * 0.5;
    for (y, row) in pixels.chunks_exact_mut(w).enumerate() {
        let dy = (y as f32 + 0.5 - rect.center_y()).abs() - (rect.height * 0.5 - r);
        for (x, p) in row.iter_mut().enumerate().filter(|(_, p)| **p != 0) {
            let dx = (x as f32 + 0.5 - rect.center_x()).abs() - (rect.width * 0.5 - r);
            let kept = (0.5 + r - dx.max(0.0).hypot(dy.max(0.0))).clamp(0.0, 1.0);
            if kept < 1.0 {
                *p = [24, 16, 8, 0].iter().fold(0, |all, at| all << 8 | ((*p >> at & 0xFF) as f32 * kept).round() as u32);
            }
        }
    }
}

/// The capsule inset at its sides only, as Drops' island and the Compact row have always drawn
/// their active pill and hover fill.
fn side_capsule(rect: RectF, clear: bool, inset: f32, s: f32) -> RectF {
    let inset = (inset * s).round();
    let side = if clear { inset } else { 0.0 };
    RectF::new(rect.x + side, rect.y, (rect.width - side * 2.0).max(0.0), rect.height)
}

impl SonariApp {
    pub(super) fn separate(&self) -> bool {
        matches!(self.layout.mode, TabLayout::Separate | TabLayout::Vertical)
    }

    /// Lays the bar's tabs out in `layout`, where they are now.
    pub(super) fn lay_bar(&mut self, layout: &mut Layout, ids: &[u64], animate: bool) {
        if self.drag.is_none() {
            self.bar.out = None;
        }
        if layout.mode == TabLayout::Compact {
            layout.compact_has(self.field_has());
        }
        self.tab_rest = self.bar.settle(layout, ids, animate);
        if layout.mode == TabLayout::Compact {
            layout.field_on_front();
        }
    }

    /// The pointer moved, with `hit` of the chrome under it.
    pub(super) fn bar_hover(&mut self, x: f32, y: f32, hit: Option<Hit>) {
        if !self.layout.bar_row().is_some_and(|strip| strip.contains(x, y)) {
            self.bar_left();
            return;
        }
        if self.bar.pointer.replace((x, y)).is_none()
            && let Some(front) = self.tabs.active_id()
        {
            self.card_picture(front);
        }
        let over = self.tab_under(hit);
        self.bar.cross(over);
        // Safari's Compact has no card of a tab's page.
        self.bar.cards.rest_on(over.filter(|_| self.separate()));
    }

    /// Page `id` is there. The engine gives no picture of a page in the back, and waking one could
    /// set it playing: each is taken while it is in front, for its card later.
    pub(super) fn page_done(&mut self, id: u64) {
        if self.on_bar() && self.tabs.active_id() == Some(id) {
            self.card_picture(id);
        }
    }

    fn tab_under(&self, hit: Option<Hit>) -> Option<u64> {
        self.layout.tab_of(hit).and_then(|n| self.tabs.all().get(n)).map(|t| t.id)
    }

    /// The pointer is not on the bar: nothing on it stays lit, and tabs kept narrow while others
    /// closed take their widths.
    pub(super) fn bar_left(&mut self) {
        if self.bar.pointer.take().is_none() {
            return;
        }
        self.bar.cross(None);
        self.bar.cards.hide();
        if self.bar.keep.take().is_some() {
            let animate = !self.reduced_motion();
            self.lay_out(animate);
        }
        self.mark_chrome();
    }

    /// Tabs moved under a still pointer: what is under it now lights up.
    pub(super) fn follow_pointer(&mut self) {
        let Some((x, y)) = self.bar.pointer.filter(|_| self.drag.is_none() && self.pressed.is_none()) else {
            return;
        };
        let hit = self.chrome_at(x, y);
        if hit != self.hovered {
            self.hovered = hit;
            let over = self.tab_under(hit);
            self.bar.cross(over);
            self.mark_chrome();
        }
    }

    /// Tab `index` is about to be closed with the pointer on it: the others keep their widths, so
    /// the next one's × comes under the pointer. The last has none after it.
    pub(super) fn keep_widths(&mut self, index: usize) {
        // With one left the bar goes, and that one takes its width as it does.
        if self.separate() && self.tabs.len() > 2 && index >= self.tabs.pinned_count() && index + 1 < self.tabs.len() {
            self.bar.keep = Some(self.bar.widths);
        }
    }

    /// A press on tab `index` brings it to the front at once, as on the Mac.
    pub(super) fn bring_on_press(&mut self, window: &mut MakoAppWindow, index: usize) {
        self.bar.brought = false;
        self.bar.cards.hide();
        if self.on_bar() && self.tabs.select(index) {
            self.bar.brought = true;
            // In Compact it widens, and the others make room.
            self.animate_next = self.compact();
            self.relayout();
            self.show_active(window);
        }
    }

    /// The press that brought a tab forward is over: its page gets the keyboard.
    pub(super) fn after_bring(&mut self, window: &mut MakoAppWindow, id: Option<u64>) {
        if std::mem::take(&mut self.bar.brought) && id.is_some() && self.tabs.active_id() == id {
            self.after_switch(window);
        }
    }

    /// A held tab leaves the bar, or comes back to it: the others close the gap, or make room.
    pub(super) fn pull(&mut self, index: usize) {
        let off = self.torn_off();
        if !self.on_bar() || off == self.bar.is_out() {
            return;
        }
        self.bar.out = self.tabs.all().get(index).map(|t| t.id).filter(|_| off);
        self.bar.lifted = 0.0;
        self.bar.lifted_w = self.layout.tabs.get(index).map_or(0.0, |r| r.width - INSET * 2.0 * self.scale);
        if let Some(id) = self.bar.out {
            let own = self.tabs.get(id).is_none_or(|t| is_own_page(&t.url));
            self.bar.pictured = !own && self.previews.contains_key(&id);
            self.card_picture(id);
        }
        self.animate_next = true;
        self.relayout();
    }

    /// A sideways turn of the wheel over a bar with more tabs than fit. False when it is not that.
    pub(super) fn scroll_bar(&mut self, x: f32, y: f32, delta: f32) -> bool {
        let on = self.on_bar() && self.layout.bar_row().is_some_and(|strip| strip.contains(x, y));
        if !on || self.bar.most <= 0.0 || delta == 0.0 {
            return on;
        }
        self.glide_by(Scrolls::Tabs, delta * WHEEL * self.scale);
        true
    }

    /// Moves what moves on the bar `dt` seconds on.
    pub(super) fn step_bar(&mut self, dt: f32) {
        if !self.bar.moving() {
            return;
        }
        let motion = MotionPreference::from_reduced(self.reduced_motion());
        if self.bar.crossing() {
            for fade in self.bar.crosses.values_mut() {
                fade.step(dt, motion);
            }
            self.bar.crosses.retain(|_, fade| fade.moving() || fade.to > 0.0);
            self.mark_chrome();
        }
        if self.bar.opening() {
            self.bar.open = if motion.is_reduced() { tab_compact::OPENS } else { self.bar.open + dt };
            self.mark_chrome();
        }
        if self.bar.gliding() {
            self.ahead.get_or_insert_with(crate::glass_menu::ThreadPriorityGuard::boost_above_normal);
            self.bar.glide(dt, motion);
            self.lay_out(true);
            self.follow_pointer();
            self.mark_chrome();
        }
        if self.bar.lifting() {
            self.bar.lift_due = true;
            self.bar.lifted = if motion.is_reduced() { super::tab_card::LIFT } else { self.bar.lifted + dt };
        }
        if let Some(id) = self.bar.cards.step(dt, motion) {
            self.card_picture(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mako_ui::widgets::button::ButtonPhysics;
    use mako_ui::widgets::text_field::TextField;
    use shell_core::sonari::Tabs;

    /// Safari's window in the pictures the numbers come from.
    fn row(ask: Ask, s: f32) -> Row {
        place(&ask, RectF::new(0.0, 52.0 * s, 1251.0 * s, STRIP_H * s), s)
    }

    fn ask(tabs: usize, pinned: usize, front: usize) -> Ask {
        Ask { tabs, pinned, front, ..Default::default() }
    }

    #[test]
    fn the_tab_in_front_has_its_speaker_in_the_address_field() {
        let mut tabs = shell_core::sonari::Tabs::new();
        let (behind, front) = (tabs.open("https://a.example/", true), tabs.open("https://b.example/", true));
        for id in [behind, front] {
            assert!(!sounds(tabs.get(id).unwrap()));
            tabs.get_mut(id).unwrap().playing_audio = true;
        }
        let on_it = |id, mode| has_speaker(tabs.get(id).unwrap(), tabs.active_id(), mode);
        for mode in [TabLayout::Separate, TabLayout::Drops] {
            assert!(on_it(behind, mode) && !on_it(front, mode), "{mode:?}");
        }
        // Compact's field is the tab itself.
        assert!(on_it(behind, TabLayout::Compact) && on_it(front, TabLayout::Compact));
    }

    #[test]
    fn a_few_tabs_share_the_bar_equally_a_line_apart() {
        for s in [1.0f32, 1.5, 2.0] {
            let row = row(ask(4, 0, 1), s);
            let line = s.round();
            let track = RectF::new((EDGE * s).round(), (52.0 * s).round() + (TRACK_TOP * s).round(), (1219.0 * s).round(), (TRACK_H * s).round());
            assert_eq!(row.track, track, "the bar at {s}");
            for (n, pair) in row.tabs.windows(2).enumerate() {
                let gap = pair[1].x - pair[0].right();
                let slack = if n <= 1 { 1.0 } else { 0.0 };
                assert!((gap - line).abs() <= slack, "between {n} and the next at {s}: {gap}");
                assert!((pair[1].width - pair[0].width).abs() <= 1.0);
            }
            assert_eq!(row.tabs[0].x, row.track.x);
            assert!((row.tabs[3].right() - row.track.right()).abs() <= 1.0);
            assert!((row.tabs[0].width / s - 304.0).abs() <= 1.0, "Safari's equal share of 1219: {}", row.tabs[0].width / s);
        }
    }

    #[test]
    fn many_tabs_leave_the_one_in_front_its_196() {
        // Six still share alike; from seven on the one in front is wider.
        assert!((row(ask(6, 0, 0), 1.0).widths.other - (1219.0 - 5.0) / 6.0).abs() < 0.5);
        for tabs in [7usize, 9, 13, 20, 30] {
            let row = row(ask(tabs, 0, 2), 1.0);
            assert_eq!(row.tabs[2].width, 196.0, "{tabs} tabs");
            let other = (1219.0 - (tabs - 1) as f32 - 196.0) / (tabs - 1) as f32;
            assert!((row.widths.other - other).abs() < 0.01, "{tabs}: {}", row.widths.other);
            assert_eq!(row.most, 0.0);
        }
    }

    /// The active pill's glass edge is feathered as live Safari 27.2's: 1.4 DIP at the flank apex
    /// and 2.5 DIP across the shoulder, with the flat top and foot keeping exact coverage. The
    /// numbers come from the coverage fit of the live capture against the Apple pill SDF.
    #[test]
    fn the_active_pill_edge_is_feathered_like_safaris() {
        // At the apex (|nx| = 1): half coverage at d = +0.35 DIP, full 0.5 DIP in, gone 1.05 out.
        assert!((cap_coverage(0.0, 1.0, 1.0) - (0.5 + 0.35 / 1.4)).abs() < 0.01);
        assert_eq!(cap_coverage(-0.5, 1.0, 1.0), 1.0);
        assert_eq!(cap_coverage(1.1, 1.0, 1.0), 0.0);
        // At the shoulder's start (|nx| = 0): the ramp is 2.5 DIP wide and centred 0.1 DIP inside.
        assert!((cap_coverage(0.0, 0.0, 1.0) - (0.5 - 0.1 / 2.5)).abs() < 0.01);
        assert!(cap_coverage(-0.5, 0.0, 1.0) > 0.6 && cap_coverage(-0.5, 0.0, 1.0) < 0.75, "still partial one pixel in");
        assert_eq!(cap_coverage(1.2, 0.0, 1.0), 0.0);
        // It scales with the display: at 2x the same ramp is twice as wide in pixels.
        assert!((cap_coverage(0.0, 1.0, 2.0) - 0.75).abs() < 0.01);
        assert!((cap_coverage(0.7, 1.0, 2.0) - 0.5).abs() < 0.01);
    }

    #[test]
    fn past_the_least_width_the_bar_scrolls_and_the_front_tab_waits_at_its_end() {
        let mut a = ask(50, 0, 49);
        let row0 = row(a, 1.0);
        assert_eq!(row0.widths.other, 32.0);
        assert_eq!(row0.tabs[1].x - row0.tabs[0].x, 33.0);
        assert!(row0.most > 0.0);
        assert_eq!(row0.tabs[49].right(), row0.track.right(), "seen before its place is");
        a.scroll = 1e6;
        let end = row(a, 1.0);
        assert_eq!(end.tabs[49].right().round(), end.track.right().round());
        a.front = 0;
        assert_eq!(row(a, 1.0).tabs[0].x, 16.0, "at the other end when it is first");
    }

    #[test]
    fn pinned_tabs_are_circles_before_the_bar() {
        let row = row(ask(5, 2, 3), 1.0);
        assert_eq!(row.tabs[0], RectF::new(16.0, 53.0, 31.0, 31.0));
        assert_eq!(row.tabs[1].x, 48.0, "a line apart");
        assert_eq!(row.track.x, 83.0, "then 4");
        assert_eq!(row.tabs[2].x, 83.0);
        assert_eq!(row.track.right(), 1235.0);
        // Only pinned ones: no bar.
        assert_eq!(super::tests::row(ask(2, 2, 0), 1.0).track.width, 0.0);
    }

    #[test]
    fn a_tab_pulled_off_leaves_no_gap() {
        let mut a = ask(3, 0, 1);
        a.out = Some(1);
        let row = row(a, 1.0);
        assert_eq!(row.tabs[1].width, 0.0);
        assert_eq!(row.tabs[2].x - row.tabs[0].right(), 1.0);
        assert!((row.tabs[0].width - 609.0).abs() <= 1.0);
    }

    #[test]
    fn a_held_tab_takes_the_place_under_the_pointer() {
        let rest = row(ask(4, 1, 2), 1.0).tabs;
        let line = rest[2].right();
        assert_eq!(slot_under(&rest, 2, 1, line - 2.0), 2);
        assert_eq!(slot_under(&rest, 2, 1, line + 2.0), 3, "as the pointer crosses the line");
        assert_eq!(slot_under(&rest, 2, 1, rest[2].x - 3.0), 1);
        assert_eq!(slot_under(&rest, 2, 1, -500.0), 1, "never among the pinned");
        assert_eq!(slot_under(&rest, 0, 1, 900.0), 0, "nor out of them");
        assert_eq!(slot_under(&rest, 3, 1, 9000.0), 3);
    }

    #[test]
    fn a_tab_leaves_the_bar_with_a_pull_and_returns_over_it() {
        let strip = RectF::new(0.0, 52.0, 1251.0, 38.0);
        // Safari's window was at 30 of the screen: 190 kept it, 205 did not; 125 did not bring it
        // back, 112 did.
        assert!(!pulled_off(false, 160.0, strip, 1.0));
        assert!(pulled_off(false, 175.0, strip, 1.0));
        assert!(pulled_off(true, 95.0, strip, 1.0));
        assert!(!pulled_off(true, 82.0, strip, 1.0));
    }

    fn layout(tabs: usize, front: usize, width: u32) -> Layout {
        Layout::compute(super::super::layout::LayoutInput {
            width,
            height: 655,
            scale: 1.0,
            mode: TabLayout::Separate,
            tabs,
            pinned: 0,
            active: front,
            favorites: None,
            sidebar: false,
            sidebar_width: 240.0,
            full_screen: false,
            close_right: false,
            downloads: false,
            extensions: &[],
            bar: super::super::layout::plain_bar(),
            trackers: 0.0,
            glide: None,
            buttons: Default::default(),
            slide: None,
            drops: &[],
        })
    }

    fn run(bar: &mut TabBar, seconds: f32) {
        for _ in 0..(seconds * 240.0) as usize {
            bar.glide(1.0 / 240.0, MotionPreference::Full);
        }
    }

    #[test]
    fn a_new_tab_grows_from_the_end_as_the_others_make_room() {
        let mut bar = TabBar::default();
        let mut two = layout(2, 1, 1251);
        bar.settle(&mut two, &[1, 2], true);
        assert!(!bar.moving(), "in place: it is the bar that slides in");
        let was = two.tabs.clone();
        let rest = bar.settle(&mut layout(3, 2, 1251), &[1, 2, 3], true);
        assert!(bar.moving());
        let mut before: Option<Vec<RectF>> = None;
        for frame in 0..36 {
            let mut three = layout(3, 2, 1251);
            bar.settle(&mut three, &[1, 2, 3], true);
            if frame == 0 {
                assert_eq!((three.tabs[2].x, three.tabs[2].width), (1235.0, 0.0), "where the last one ended");
                assert_eq!(three.tabs[..2], was[..], "and theirs from what they were");
            }
            // They stay side by side, a line apart, and none of them leaps.
            for pair in three.tabs.windows(2) {
                let apart = pair[1].x - pair[0].right();
                assert!((-0.01..=1.01).contains(&apart), "frame {frame}: {apart}");
            }
            if let Some(before) = before.replace(three.tabs.clone()) {
                for (now, was) in three.tabs.iter().zip(&before) {
                    assert!((now.x - was.x).abs() < 31.0 && (now.width - was.width).abs() < 31.0, "frame {frame}: {was:?} to {now:?}");
                }
            }
            bar.glide(1.0 / 120.0, MotionPreference::Full);
        }
        // Three tenths of a second on it is all but home.
        let mut three = layout(3, 2, 1251);
        bar.settle(&mut three, &[1, 2, 3], true);
        assert!((three.tabs[2].x - rest[2].x).abs() <= 5.0, "a hundredth of its way: {}", three.tabs[2].x - rest[2].x);
        run(&mut bar, 0.5);
        bar.settle(&mut three, &[1, 2, 3], true);
        assert!(!bar.moving(), "and still soon after");
        assert_eq!(three.tabs, rest, "on whole pixels");
    }

    #[test]
    fn a_closed_tab_leaves_its_room_to_the_others_little_by_little() {
        let mut bar = TabBar::default();
        let mut three = layout(3, 0, 1251);
        bar.settle(&mut three, &[1, 2, 3], false);
        let mut two = layout(2, 0, 1251);
        let rest = bar.settle(&mut two, &[1, 3], true);
        assert_eq!(two.tabs, [three.tabs[0], three.tabs[2]], "from where they were");
        run(&mut bar, 0.06);
        bar.settle(&mut two, &[1, 3], true);
        assert!(two.tabs[0].width > three.tabs[0].width + 20.0 && two.tabs[0].width < rest[0].width - 20.0, "{}", two.tabs[0].width);
        // What is on a tab is laid out for where it goes from the first frame on.
        let shown = bar.shown(None);
        assert_eq!(shown.going[&1].width, rest[0].width);
        assert!(shown.going.values().all(|going| going.here == 1.0), "nothing of theirs comes or goes");
        run(&mut bar, 1.0);
        bar.settle(&mut two, &[1, 3], true);
        assert_eq!(two.tabs, rest);
        assert!(bar.shown(None).going.is_empty());
    }

    #[test]
    fn a_tab_opened_between_two_grows_there_and_clears() {
        let mut bar = TabBar::default();
        let mut two = layout(2, 0, 1251);
        bar.settle(&mut two, &[1, 2], false);
        let mut three = layout(3, 0, 1251);
        bar.settle(&mut three, &[1, 9, 2], true);
        assert_eq!((three.tabs[1].x, three.tabs[1].width), (two.tabs[0].right() + 0.5, 0.0));
        assert_eq!(bar.shown(None).going[&9].here, 0.0);
        run(&mut bar, 0.1);
        let here = bar.shown(None).going[&9].here;
        assert!(here > 0.3 && here < 0.9, "{here}");
    }

    /// A name longer than the tab is yet does not come out at its round ends.
    #[test]
    fn what_does_not_fit_a_tab_that_grows_stays_within_it() {
        let (w, h) = (80usize, 31usize);
        for rect in [RectF::new(2.3, 0.0, 70.4, 31.0), RectF::new(3.3, 1.0, 68.4, 29.0), RectF::new(0.4, 0.0, 9.0, 31.0), RectF::new(5.2, 0.0, 2.0, 31.0)] {
            let mut pixels = vec![0xFFFF_FFFFu32; w * h];
            keep_within(&mut pixels, w, rect);
            let ink = pixels.iter().map(|p| (p >> 24) as f32 / 255.0).sum::<f32>();
            let r = rect.width.min(rect.height) * 0.5;
            let area = rect.width * rect.height - (4.0 - std::f32::consts::PI) * r * r;
            assert!((ink - area).abs() < 0.03 * area + 8.0, "{rect:?}: {ink} of {area}");
            assert!(pixels.iter().enumerate().all(|(k, p)| *p == 0 || ((k % w) as f32) < rect.right() + 0.5), "{rect:?}");
        }
    }

    #[test]
    fn what_comes_out_of_a_blur_keeps_its_ink() {
        let (w, h) = (80usize, 31usize);
        let mut pixels = vec![0u32; w * h];
        for y in 12..20 {
            pixels[y * w + 36..y * w + 44].fill(0xFF80_4020);
        }
        let ink = |pixels: &[u32]| pixels.iter().map(|p| (p >> 24) as f32).sum::<f32>();
        let (sharp, mut planes) = (pixels.clone(), Vec::new());
        blur(&mut pixels, &mut planes, (w, h), 0);
        assert_eq!(pixels, sharp);
        blur(&mut pixels, &mut planes, (w, h), 2);
        assert!((ink(&pixels) / ink(&sharp) - 1.0).abs() < 0.06, "{}", ink(&pixels) / ink(&sharp));
        assert!(pixels[15 * w + 40] >> 24 < 0xFF && pixels[15 * w + 32] >> 24 > 0);
    }

    /// What a window that only has tabs shows of them, for the pictures of the film below.
    fn view<'a>(tabs: &'a Tabs, field: &'a TextField, icons: &'a HashMap<u64, IconBitmap>, buttons: &'a ButtonPhysics<Hit>, rest: (&'a std::collections::HashSet<u64>, &'a HashMap<String, IconBitmap>), bar: Shown) -> View<'a> {
        let mut lights = mako_ui::widgets::chrome::Lights::default();
        lights.state.focused = true;
        View {
            lights,
            strings: shell_core::i18n::sonari_strings_in(shell_core::Language::PtBr),
            tabs,
            field,
            field_focused: false,
            slide: super::super::field_slide::Shown::still(false),
            said: None,
            hovered: None,
            progress: None,
            app: None,
            spin: 0.0,
            reload_turn: 0.0,
            private: false,
            icons,
            show_icons: true,
            always_titles: false,
            full_address: false,
            doubted: false,
            add_extension: false,
            site_door: None,
            translate_open: false,
            permits: Vec::new(),
            star: None,
            star_pop: 0.0,
            history: (false, false),
            favorites_menu: None,
            fav_drop: None,
            landing: None,
            extensions: Default::default(),
            privacy: (false, true),
            drag: None,
            favorites: &[],
            site_icons: rest.1,
            notice: None,
            reader: Default::default(),
            translate: Default::default(),
            adder: Default::default(),
            overview: false,
            downloads: None,
            tint: None,
            chrome_tint: None,
            buttons,
            glass: shell_core::GlassProfile::default(),
            asleep: rest.0,
            drop_list: &[],
            lens: None,
            drop_drag: None,
            drag_torn: false,
            sliding: false,
            toolbar: Default::default(),
            bar,
            start: Default::default(),
        }
    }

    /// What is on the tabs goes with them: no icon stops, leaps or goes in jerks of a pixel. With
    /// `MAKO_SETTINGS_SNAPSHOT_DIR` the film is written there too.
    #[test]
    fn what_is_on_the_tabs_moves_as_smoothly_as_they_do() {
        use crate::finder_fonts::Win32FontSource;
        use shell_ports::FontSourcePort;
        let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
        let (field, buttons) = (TextField::new("", 100), ButtonPhysics::default());
        let (asleep, site_icons) = (std::collections::HashSet::new(), HashMap::new());
        let palette = super::super::material::dress(Palette::from_appearance(&shell_core::Appearance::default(), true));
        let (w, h) = (1251usize, 96usize);
        // Red, green and blue, for each icon to be told from the rest of the picture.
        let inks = [0xFF_E00000u32, 0xFF_00C000, 0xFF_0000F0];
        for (name, was, now, front) in [("open", &[1, 2][..], &[1, 2, 3][..], 2), ("close", &[1, 3, 2][..], &[1, 2][..], 0), ("behind", &[1, 2][..], &[1, 3, 2][..], 0)] {
            // The tabs are numbered as they are opened: what stands where is told by its name.
            let mut tabs = Tabs::new();
            let ids: Vec<u64> = now
                .iter()
                .map(|n| {
                    let id = tabs.open(&format!("https://example.com/{n}"), true);
                    tabs.get_mut(id).unwrap().title = format!("Página {n}, com um título que às vezes não cabe na aba em que está e é cortado no fim dela");
                    id
                })
                .collect();
            tabs.select(front);
            let of = |n: u64| now.iter().position(|&k| k == n).map_or(900 + n, |at| ids[at]);
            let icons: HashMap<u64, IconBitmap> = now.iter().map(|&n| (of(n), IconBitmap::new(16, 16, vec![inks[n as usize - 1]; 256]))).collect();
            let mut bar = TabBar::default();
            bar.settle(&mut layout(was.len(), 0, w as u32), &was.iter().map(|&n| of(n)).collect::<Vec<_>>(), false);
            let mut film = Vec::new();
            let mut at: HashMap<u64, Vec<[f32; 3]>> = HashMap::new();
            for frame in 0..60 {
                let mut layout = layout(now.len(), front, w as u32);
                bar.settle(&mut layout, &ids, true);
                let mut pixels = vec![0xFF_202020u32; w * h];
                let view = view(&tabs, &field, &icons, &buttons, (&asleep, &site_icons), bar.shown(None));
                scene.draw_tab_bar(&mut Canvas::new(&mut pixels, w, h), &layout, &view, &palette, true);
                // The rows the icons are on.
                let rows = (layout.tabs[0].center_y() as usize - 9) * w..(layout.tabs[0].center_y() as usize + 9) * w;
                for &n in now.iter().filter(|n| was.contains(n)) {
                    let (mut sum, mut all) = (0.0f32, 0.0f32);
                    for (k, &p) in pixels[rows.clone()].iter().enumerate() {
                        let part = [16, 8, 0].map(|at| (p >> at & 0xFF) as f32);
                        let own = part[n as usize - 1];
                        let much = (own - part[n as usize % 3].max(part[(n as usize + 1) % 3]) - 24.0).max(0.0);
                        (sum, all) = (sum + much * (k % w) as f32, all + much);
                    }
                    assert!(all > 0.0, "{name}: the icon of {n} is there in frame {frame}");
                    let tab = layout.tabs[now.iter().position(|&k| k == n).unwrap()];
                    at.entry(n).or_default().push([sum / all, tab.x, tab.width]);
                }
                if frame % 3 == 0 && frame < 48 {
                    film.extend_from_slice(&pixels[52 * w..(52 + 36) * w]);
                }
                bar.glide(1.0 / 120.0, MotionPreference::Full);
            }
            assert!(!bar.moving(), "{name}: still in half a second");
            if let Some(dir) = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR") {
                let rgb: Vec<u8> = film.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
                std::fs::write(std::path::PathBuf::from(dir).join(format!("sonari-tab-film-{name}.png")), crate::test_png::encode_png(w as u32, (film.len() / w) as u32, &rgb)).unwrap();
            }
            for (n, at) in &at {
                let mut turns = 0;
                for (k, three) in at.windows(3).enumerate() {
                    // An icon's pace changes no more than that of its tab. Only once may it change
                    // more: where the name comes to fill the tab, or no longer does.
                    let change = |what: usize| (three[2][what] - 2.0 * three[1][what] + three[0][what]).abs();
                    let over = change(0) - change(1) - change(2) * 0.5 - 0.6;
                    turns += usize::from(over > 0.0);
                    assert!(over <= (three[2][2] - three[1][2]).abs() * 0.5, "{name}, icon {n}, frame {k}: {three:?}");
                }
                assert!(turns <= 2, "{name}, icon {n}: {turns} jerks in {at:?}");
            }
        }
    }

    /// A tab that is only starting to grow is narrower than it is tall.
    #[test]
    fn the_glass_of_a_tab_that_grows_is_drawn_from_its_first_pixel() {
        for dark in [true, false] {
            let look = Look::tabs(0xFF_2C2C2C, dark, true);
            for tenth in 0..600 {
                let mut pixels = vec![0xFF_202020u32; 90 * 40];
                front_capsule(&mut Canvas::new(&mut pixels, 90, 40), RectF::new(10.3, 4.0, tenth as f32 * 0.1, 27.0), &look, 1.0);
                let out = pixels.iter().enumerate().filter(|(k, p)| **p != 0xFF_202020 && ((k % 90) as f32) > 10.3 + tenth as f32 * 0.1 + 6.0).count();
                assert_eq!(out, 0, "{tenth} tenths wide, dark {dark}");
            }
        }
    }

    #[test]
    fn a_layout_in_passing_does_not_cut_a_glide_short() {
        let mut bar = TabBar::default();
        bar.settle(&mut layout(2, 1, 1251), &[1, 2], true);
        let mut three = layout(3, 2, 1251);
        bar.settle(&mut three, &[1, 2, 3], true);
        run(&mut bar, 0.05);
        // A page's news, a file's or another window's had the window laid out again.
        let rest = bar.settle(&mut three, &[1, 2, 3], false);
        assert!(bar.moving());
        assert!(three.tabs[2].x > rest[2].x + 20.0, "{} against {}", three.tabs[2].x, rest[2].x);
        // One that moves the tabs, and not for the eye, puts them there.
        let mut two = layout(2, 1, 1251);
        let rest = bar.settle(&mut two, &[1, 3], false);
        assert!(!bar.moving());
        assert_eq!(two.tabs, rest);
    }

    #[test]
    fn a_tab_off_the_bar_keeps_its_capsule_until_its_page_is_there() {
        let mut bar = TabBar { out: Some(7), ..Default::default() };
        assert!(!bar.moving(), "nothing to draw while the picture comes");
        bar.picture_came(3);
        assert!(!bar.moving(), "another page's");
        bar.picture_came(7);
        assert!(bar.lifting() && bar.lift_due());
        bar.lifted = super::super::tab_card::LIFT;
        assert!(!bar.moving(), "then still");
    }

    #[test]
    fn a_glide_is_the_one_filmed_at_any_rate() {
        // ω 17.95, ζ 0.9, as in Safari's own code: what is left of the way swings a little past its end.
        for rate in [60.0f32, 75.0, 165.0, 240.0] {
            // A frame held up at the start is not made up for.
            let mut bar = TabBar::default();
            let mut x = DampedSpring::new(0.0, GLIDE);
            x.set_target(400.0);
            bar.glides.insert(1, Glide { x, ..Glide::at(0.0, 200.0) });
            bar.glide(0.05, MotionPreference::Full);
            assert!(bar.glides[&1].x.value < 50.0);
            let mut bar = TabBar::default();
            let mut x = DampedSpring::new(0.0, GLIDE);
            x.set_target(400.0);
            bar.glides.insert(1, Glide { x, ..Glide::at(0.0, 200.0) });
            for k in 1..=(rate * 0.25) as usize {
                bar.glide(1.0 / rate, MotionPreference::Full);
                let t = k as f32 / rate;
                let (decay, turns) = (0.9 * 322.27f32.sqrt(), (322.27f32 * (1.0 - 0.81)).sqrt());
                let left = |t: f32| 400.0 * (-decay * t).exp() * ((turns * t).cos() + decay / turns * (turns * t).sin());
                let ours = 400.0 - bar.glides[&1].x.value;
                assert!(ours < left((t - 0.006).max(0.0)) + 2.0 && ours > left(t + 0.006) - 2.0, "{rate} Hz at {t}: {ours} for {}", left(t));
            }
        }
    }

    #[test]
    fn closing_with_the_pointer_there_keeps_the_widths() {
        let mut bar = TabBar::default();
        let mut four = layout(4, 0, 1251);
        bar.settle(&mut four, &[1, 2, 3, 4], false);
        bar.keep = Some(bar.widths);
        let mut three = layout(3, 0, 1251);
        let rest = bar.settle(&mut three, &[1, 3, 4], true);
        assert_eq!(rest[1].x, four.tabs[1].x, "the next goes where the closed one was");
        assert_eq!(rest[1].width, four.tabs[1].width);
        assert_eq!(three.track.unwrap().right(), four.track.unwrap().right(), "the bar ends with its last tab");
        run(&mut bar, 1.0);
        bar.settle(&mut three, &[1, 3, 4], true);
        assert_eq!(three.track.unwrap().right(), rest[2].right());
        bar.keep = None;
        bar.settle(&mut three, &[1, 3, 4], true);
        assert_eq!(three.track.unwrap().right(), 1235.0, "then all of it at once");
    }

    #[test]
    fn a_window_that_grows_carries_its_tabs() {
        let mut bar = TabBar::default();
        bar.settle(&mut layout(3, 0, 1251), &[1, 2, 3], false);
        let mut wide = layout(3, 0, 1500);
        let rest = bar.settle(&mut wide, &[1, 2, 3], true);
        assert_eq!(wide.tabs, rest);
        assert!(!bar.moving());
    }

    #[test]
    fn the_cross_comes_and_goes_and_then_asks_for_nothing() {
        let mut fade = Fade::gone(CROSS_FADE);
        assert!(!fade.moving());
        fade.aim(1.0);
        fade.step(0.125, MotionPreference::Full);
        assert!((fade.now() - 0.5).abs() < 0.01, "even at both ends: {}", fade.now());
        fade.aim(0.0);
        assert!((fade.now() - 0.5).abs() < 0.01, "back from where it was");
        fade.step(0.125, MotionPreference::Full);
        assert!(fade.now() < 0.12, "quicker at first: {}", fade.now());
        fade.step(0.2, MotionPreference::Full);
        assert!(!fade.moving() && fade.now() == 0.0);
        fade.aim(1.0);
        fade.step(0.001, MotionPreference::Reduced);
        assert_eq!(fade.now(), 1.0);
    }

    /// The bar's colours over the page colours live Safari 27.2 was captured on.
    ///
    /// Light keeps the measured white material. Dark tabs follow the page through the shared
    /// model (`material::tab_chrome`): the track is the band lifted 25 levels a channel, the tab
    /// in front a light pill derived from the page, both with light ink. These tests pin the
    /// live anchors and check that `Look::tabs` is only that model mapped into the renderer.
    #[test]
    fn the_colours_are_safaris() {
        let near = |ours: u32, theirs: u32, most: i32, what: &str| {
            for shift in [16, 8, 0] {
                let (a, b) = (((ours >> shift) & 255) as i32, ((theirs >> shift) & 255) as i32);
                assert!((a - b).abs() <= most, "{what}: {:06x} for {theirs:06x}", ours & 0xFF_FFFF);
            }
        };
        for (bar, dark, track, front) in [
            (0xFF_E6E6E6, false, 0xD5D5D5, 0xFFFFFF),
            (0xFF_FFFFFF, false, 0xECECEC, 0xFFFFFF),
        ] {
            let look = Look::tabs(bar, dark, true);
            near(look.track, track, 1, "bar");
            near(look.front, front, 1, "front");
        }
        // Light coloured pages go through the Mac's screen profile: white front over a milk row.
        for (bar, dark, track, front) in [
            (0xFF_FFE9A0, false, 0xEDD994, 0xFFFFFF),
            (0xFF_9FCFFC, false, 0x94C1EA, 0xFFFFFF),
        ] {
            let look = Look::tabs(bar, dark, true);
            near(look.track, track, 11, "bar");
            near(look.front, front, 2, "front");
        }
        // Exact macOS 27.2 (26B123 RT=0) dark tab bar: `track = band + 25` per channel and
        // `active = apple_glass_face(band)` (0-error match to Safari 27.2: bg5 -> 30/37,
        // navy -> 46,55,67 / 50,62,78, red -> 249,57,57 / 255,51,51, blue -> 56,110,249 / 47,117,255).
        for (band, track, face) in [
            (0xFF_050505, 0x1E1E1E, 0x252525),
            (0xFF_171717, 0x303030, 0x373737),
            (0xFF_1D1D1D, 0x363636, 0x3D3D3D),
            (0xFF_151E2A, 0x2E3743, 0x323E4E),
            (0xFF_E02020, 0xF93939, 0xFF3333),
            (0xFF_0FA36B, 0x28BC84, 0x0DCD85),
            (0xFF_1F55E0, 0x386EF9, 0x2F75FF),
            (0xFF_4636D8, 0x5F4FF1, 0x6651FF),
        ] {
            let look = Look::tabs(band, true, true);
            near(look.track, track, 2, "dark track");
            near(look.front, face, 3, "dark front");
        }
        // Every dark ramp comes from the one shared model, with no private colour formula here.
        for band in [
            0xFF_050505, 0xFF_171717, 0xFF_1D1D1D, 0xFF_2B2B2B, 0xFF_555555, 0xFF_E02020, 0xFF_0FA36B, 0xFF_1F55E0, 0xFF_4636D8, 0xFF_7A3FE0,
            0xFF_8A5A2B, 0xFF_777C85, 0xFF_FF0000, 0xFF_FF2BD6, 0xFF_0000FF,
        ] {
            let look = Look::tabs(band, true, true);
            let chrome = super::super::material::tab_chrome(band, true);
            assert_eq!((look.track, look.front), (chrome.track, chrome.front), "{band:06x}");
            assert_eq!((look.rim, look.rim_bottom, look.line), (chrome.rim_top, chrome.rim_bottom, chrome.divider), "{band:06x}");
            assert_eq!((look.ink, look.ink_rest), (chrome.ink_front, chrome.ink_track), "{band:06x}");
            let outline = (chrome.outline >> 24) as f32 / 255.0;
            assert_eq!(look.ring.1, chrome.outline_weights.map(|weight| weight * outline), "{band:06x}");
        }
        // A red page keeps a saturated red track and a red glass pill, not a grey or pale pink one;
        // a neutral page keeps its neutral track and pill.
        let red = Look::tabs(0xFF_E02020, true, true);
        let grey = Look::tabs(0xFF_1D1D1D, true, true);
        assert!(((red.track >> 16) & 0xFF) - (red.track & 0xFF) > 150, "red track: {:06x}", red.track);
        assert!(((red.front >> 16) & 0xFF) - (red.front & 0xFF) > 140, "red glass front: {:06x}", red.front);
        assert!(((grey.track >> 16) & 0xFF) == (grey.track & 0xFF), "grey track: {:06x}", grey.track);
    }

    /// The Compact layout's address field is not one of the bar's tabs: it is drawn by `Look::of`
    /// and keeps the measured dark material (track 72 and field 79 over ground 43).
    #[test]
    fn the_compact_field_keeps_its_measured_palette() {
        let dark = Look::of(0xFF_2B2B2B, true, true);
        assert_eq!((dark.track, dark.front), (0xFF_484848, 0xFF_4F4F4F));
        let light = Look::of(0xFF_E6E6E6, false, true);
        assert_eq!(light.track, 0xFF_D5D5D5);
    }

    /// Live 27.2 keeps light ink on both tabs in the dark: active glyphs peak 244-250 over the
    /// light pill and inactive 234-255 over the dark track, all 90% white. The light theme keeps
    /// its measured dark ink, a little quieter behind. (The shared model does not dim the ink of
    /// a background window yet; only its pill falls half-way to the track.)
    #[test]
    fn the_dark_tabs_keep_their_light_ink_in_front_and_behind() {
        let alpha = |c: u32| (c >> 24) as f32 / 255.0;
        let dark = Look::tabs(0xFF_1D1D1D, true, true);
        assert!((alpha(dark.ink) - 0.90).abs() < 0.01, "front ink: {}", alpha(dark.ink));
        assert!((alpha(dark.ink_rest) - 0.90).abs() < 0.01, "behind ink: {}", alpha(dark.ink_rest));
        assert_eq!(dark.ink, dark.ink_rest, "one light ink on the pill and on the track");
        assert_eq!(dark.tab_ink(true), dark.ink);
        assert_eq!(dark.tab_ink(false), dark.ink_rest);
        let light = Look::tabs(0xFF_ECECEC, false, true);
        assert!((alpha(light.ink) - 0.72).abs() < 0.01);
        assert!((alpha(light.ink_rest) - 0.68).abs() < 0.01);
        assert!(alpha(light.ink_rest) < alpha(light.ink));
        let away = Look::tabs(0xFF_1D1D1D, true, false);
        assert_ne!(away.front, dark.front, "a background window's pill falls half-way to its track");
        assert_eq!(away.ink, dark.ink, "the ink stays as measured while the model has none for unfocused");
    }

    /// While Safari's spring moves the tab in front, the track follows the true band at once
    /// (band + 25) and only the light pill and its rim follow the colour the spring has reached.
    /// Light ignores the material and keeps its settled look.
    #[test]
    fn the_track_follows_the_band_while_the_pill_follows_the_material() {
        let neutral = Look::tabs(0xFF_1D1D1D, true, true);
        let red = Look::tabs(0xFF_E02020, true, true);
        let moving = Look::tabs_moving(0xFF_1D1D1D, 0xFF_E02020, true, true);
        // The track is the true neutral band's (54), not the red material's (249)…
        assert_eq!(moving.track, neutral.track);
        assert_eq!(moving.track & 0xFF_FFFF, 0x363636);
        // …while the pill, its rim and the ink follow the red material.
        assert_eq!((moving.front, moving.rim, moving.rim_bottom), (red.front, red.rim, red.rim_bottom));
        assert_eq!((moving.ink, moving.ink_rest, moving.line), (red.ink, red.ink_rest, red.line));
        // At rest (material = band) both ends are the settled bars.
        assert_eq!(Look::tabs_moving(0xFF_1D1D1D, 0xFF_1D1D1D, true, true), neutral);
        assert_eq!(Look::tabs_moving(0xFF_E02020, 0xFF_E02020, true, true), red);
        // The spring's base state (black material) gives the base pill on the same true track.
        let base = Look::tabs_moving(0xFF_1D1D1D, 0xFF_000000, true, true);
        assert_eq!(base.track, neutral.track);
        assert!(base.front != neutral.front && base.front != red.front, "the pill follows the material: {:06x}", base.front);
        // Over a colour light text would not be read on either, dark text is firmer than over white.
        let alpha = |bar: u32| Look::tabs(bar, false, true).ink_rest >> 24;
        assert!(alpha(0xFF_2F6FED) > alpha(0xFF_FFFFFF) + 40 && alpha(0xFF_F4C6D7) == alpha(0xFF_FFFFFF));
        // Light ignores the material.
        let light = Look::tabs(0xFF_ECECEC, false, true);
        assert_eq!(Look::tabs_moving(0xFF_ECECEC, 0xFF_E02020, false, true), light);
    }

    /// The glass tune still moves the Compact layout's field (`Look::of`); the shared bar's tabs
    /// no longer read it: they follow the page's colour through `material::tab_chrome`.
    #[test]
    fn the_glass_tune_moves_the_compact_field_colours_apart() {
        use super::super::material::{set_tune, Tune};
        let at = |opacity: f32| {
            set_tune(Tune::from_settings(opacity, 1.0));
            let look = Look::of(0x2B2B2B, true, true);
            (look.track, look.front)
        };
        let (clear, usual, frosted) = (at(0.15), at(0.5), at(0.85));
        set_tune(Tune::DEFAULT);
        assert!(clear.0 < usual.0 && usual.0 < frosted.0, "track: {clear:?} {usual:?} {frosted:?}");
        assert!(clear.1 < usual.1 && usual.1 < frosted.1, "front: {clear:?} {usual:?} {frosted:?}");
    }

    /// The capsule in front is a pill inset in its share (face 27 DIP in a 31-DIP track), not a
    /// full-height block; a pinned tab's active circle is inset the same way.
    #[test]
    fn the_tab_in_front_is_inset_inside_its_share() {
        let share = RectF::new(100.0, 53.0, 200.0, 31.0);
        assert_eq!(capsule(share, INSET, 1.0), RectF::new(102.0, 55.0, 196.0, 27.0));
        let pinned = RectF::new(16.0, 53.0, 31.0, 31.0);
        assert_eq!(capsule(pinned, INSET, 1.0), RectF::new(18.0, 55.0, 27.0, 27.0));
        // At 2× everything doubles.
        let double = RectF::new(200.0, 106.0, 400.0, 62.0);
        assert_eq!(capsule(double, INSET, 2.0), RectF::new(204.0, 110.0, 392.0, 54.0));
    }

    /// The default dark pill of a neutral page, in pixels: the translucent State A face (band 29
    /// → face 65) inset in the track (61), a soft light rim on the crown and foot, feathered caps
    /// and no dark halo around the pill.
    #[test]
    fn the_dark_front_tab_is_a_glass_pill_inset_in_the_track() {
        let look = Look::tabs(0xFF_1D1D1D, true, true);
        let r = |c: u32| ((c >> 16) & 0xFF) as i32;
        let (track, face, rim) = (r(look.track), r(look.front), r(look.rim));
        let rim_b = r(look.rim_bottom);
        assert!(rim > face + 20 && face > track, "a glass pill on a dark track: {track}/{face}/{rim}");
        let (w, h) = (360usize, 60usize);
        let mut px = vec![look.track; w * h];
        {
            let mut canvas = Canvas::new(&mut px, w, h);
            let share = RectF::new(30.0, 10.0, 300.0, 31.0);
            front_capsule(&mut canvas, capsule(share, INSET, 1.0), &look, 1.0);
        }
        let red = |x: usize, y: usize| ((px[y * w + x] >> 16) & 0xFF) as i32;
        assert_eq!((red(20, 25), red(100, 25)), (track, face), "track and face");
        // The cap is a feathered glass edge, not a hard outline: the face fades into the track
        // through a partial pixel at the apex (Safari live: x=973 is 85 between track 48 and face
        // 145), several partial pixels make the shoulder ramp, and nothing around the cap is
        // darker than the track (the old outside dark edge made a black ring at 1x).
        assert_eq!(red(30, 25), track, "clear of the cap");
        assert!(red(31, 25) > track && red(31, 25) < face, "the cap's partial pixel: {}", red(31, 25));
        assert!(red(32, 25) >= face - 1, "and the face right behind it: {}", red(32, 25));
        let mut ramp = 0;
        for y in 17..34 {
            for x in 26..42 {
                let v = red(x, y);
                if v > face && v < rim - 4 {
                    ramp += 1;
                }
            }
        }
        assert!(ramp >= 4, "the cap's shoulder ramp takes several pixels: {ramp} partial");
        for y in 8..44 {
            for x in 24..60 {
                assert!(red(x, y) >= track, "no dark halo around the glass pill: ({x},{y}) = {} < {track}", red(x, y));
            }
        }
        // The crown and foot keep the bright rim on their first row; it fades monotonically into
        // the fill underneath and ends at the face.
        assert_eq!(red(100, 12), rim, "top edge");
        assert!(red(100, 13) > face && red(100, 13) < rim, "top tail starts above the face: {}", red(100, 13));
        let mut prev = rim;
        for y in 13..=18 {
            let v = red(100, y);
            assert!(v <= prev + 1 && v >= face, "top tail row {y}: {v} after {prev}, face {face}");
            prev = v;
        }
        assert!((face..=face + 1).contains(&red(100, 22)), "the middle is the face: {}", red(100, 22));
        assert_eq!(red(100, 38), rim_b, "foot edge");
        let mut next = rim_b;
        for y in (32..=37).rev() {
            let v = red(100, y);
            assert!(v <= next + 1 && v >= face, "foot tail row {y}: {v} after {next}, face {face}");
            next = v;
        }
        // Above and below the pill there are two DIPs of track.
        assert_eq!((red(100, 9), red(100, 10), red(100, 11)), (track, track, track));
        assert_eq!((red(100, 39), red(100, 40), red(100, 41)), (track, track, track));
    }

    /// Over a red page the default dark pill is a saturated red glass (Apple YCC: band 224,32,32 ->
    /// track 228,63,63 and face ~237,50,50), with a lighter red rim and white ink; the track stays red.
    #[test]
    fn the_red_page_gets_a_red_track_and_a_red_glass_pill() {
        let look = Look::tabs(0xFF_E02020, true, true);
        let near = |c: u32, to: [i32; 3], most: i32, what: &str| {
            let got = [((c >> 16) & 0xFF) as i32, ((c >> 8) & 0xFF) as i32, (c & 0xFF) as i32];
            for k in 0..3 {
                assert!((got[k] - to[k]).abs() <= most, "{what}: {got:?} for {to:?}");
            }
        };
        near(look.track, [249, 57, 57], 2, "track");
        near(look.front, [255, 51, 51], 2, "front");
        assert_eq!(look.ink, look.ink_rest, "one white ink on the red glass pill and track");
        assert_eq!(look.ink >> 24, 0xE6, "ink 90%");
        let (w, h) = (360usize, 60usize);
        let mut px = vec![look.track; w * h];
        {
            let mut canvas = Canvas::new(&mut px, w, h);
            let share = RectF::new(30.0, 10.0, 300.0, 31.0);
            front_capsule(&mut canvas, capsule(share, INSET, 1.0), &look, 1.0);
        }
        let rgb = |x: usize, y: usize| {
            let p = px[y * w + x];
            [((p >> 16) & 0xFF) as i32, ((p >> 8) & 0xFF) as i32, (p & 0xFF) as i32]
        };
        let track = [((look.track >> 16) & 0xFF) as i32, ((look.track >> 8) & 0xFF) as i32, (look.track & 0xFF) as i32];
        let face = [((look.front >> 16) & 0xFF) as i32, ((look.front >> 8) & 0xFF) as i32, (look.front & 0xFF) as i32];
        let rim = [((look.rim >> 16) & 0xFF) as i32, ((look.rim >> 8) & 0xFF) as i32, (look.rim & 0xFF) as i32];
        let rim_b = [((look.rim_bottom >> 16) & 0xFF) as i32, ((look.rim_bottom >> 8) & 0xFF) as i32, (look.rim_bottom & 0xFF) as i32];
        assert_eq!(rgb(20, 25), track, "the track keeps the page's red");
        assert_eq!(rgb(100, 25), face, "the pill is the red glass face");
        assert!(rim[0] >= face[0] && rim[1] > face[1] && rim[2] > face[2], "the red rim is lighter than the face: {rim:?} over {face:?}");
        assert_eq!(rgb(100, 12), rim, "top edge is the rim colour");
        let _step = |t: f32| -> [i32; 3] { [0, 1, 2].map(|k| ((face[k] as f32) * (1.0 - t) + (rim[k] as f32) * t).round() as i32) };
        assert!(
            rgb(100, 13)[1] < rim[1] && rgb(100, 13)[1] > face[1] && rgb(100, 13)[0] >= face[0],
            "row 13 feathers between rim and face: {:?} vs rim {:?} face {:?}",
            rgb(100, 13),
            rim,
            face
        );
        assert_eq!(rgb(100, 38), rim_b, "foot edge");
        // The cap feathers the pink face into the red track with no dark edge: every channel of
        // the partial pixels stays between the two (red falls towards the pink, green and blue
        // rise), so the red track keeps its hue and nothing darkens it.
        let cap = rgb(31, 25);
        assert!(
            cap[0] >= track[0].min(face[0]) - 1 && cap[0] <= track[0].max(face[0]) + 1,
            "the cap blends the face into the red track: {cap:?}"
        );
        for k in 0..3 {
            let (lo, hi) = (track[k].min(face[k]) - 1, track[k].max(face[k]) + 1);
            assert!((lo..=hi).contains(&cap[k]), "cap channel {k}: {cap:?} outside {track:?}..{face:?}");
        }
        assert_eq!(rgb(30, 25), track, "clear of the cap");
    }

    /// The bright rim follows the boundary around the pill's end caps and falls away with Safari's
    /// measured arc, about 0.30 of the flat rim at 45° and nothing at the flank. The shoulders
    /// must not stay as bright as a plain normal-weighted rim would make them, and at the flank
    /// the bright rim gives way to the dark end-cap edge (not to a bright ring).
    #[test]
    fn the_rim_wraps_the_end_caps_with_safaris_arc() {
        // The arc curve itself: full at the flat, 0.30 at 45°, 0.13 at 60°, nothing at the flank.
        assert_eq!((rim_arc(1.0), rim_arc(0.0)), (1.0, 0.0));
        assert!((rim_arc(0.707) - 0.30).abs() < 0.01 && (rim_arc(0.5) - 0.13).abs() < 0.01);
        assert!(rim_arc(0.866) < 0.60 && rim_arc(0.707) < 0.45, "the arc falls well inside the normal");
        let look = Look::tabs(0xFF_1D1D1D, true, true);
        let r = |c: u32| ((c >> 16) & 0xFF) as i32;
        let (track, face, rim) = (r(look.track), r(look.front), r(look.rim));
        let (w, h) = (360usize, 60usize);
        let mut px = vec![look.track; w * h];
        let pill = capsule(RectF::new(30.0, 10.0, 300.0, 31.0), INSET, 1.0);
        {
            let mut canvas = Canvas::new(&mut px, w, h);
            front_capsule(&mut canvas, pill, &look, 1.0);
        }
        let red = |x: usize, y: usize| ((px[y * w + x] >> 16) & 0xFF) as i32;
        assert_eq!(red(100, 12), rim, "the flat top keeps the full rim");
        // A fully covered pixel on the top shoulder of the cap (about 43° from the top): its rim
        // is dimmed by `rim_arc` instead of the plain normal, and the measured falloff applies.
        let (d, nx, ny) = apple_pill_sdf(36.5, 17.5, pill);
        assert!(d < -1.2 && d > -2.2, "on the fully covered rim band of the cap: {d}");
        assert_eq!(cap_coverage(d, nx.abs(), 1.0), 1.0, "the shoulder pixel is fully covered");
        let fall = tab_rim(-d / look.border.max(0.25));
        let expected = |weight: f32| ((face as f32) * (1.0 - fall * weight) + (rim as f32) * fall * weight).round() as i32;
        let got = red(36, 17);
        assert_eq!(got, expected(rim_arc((-ny).max(0.0))), "the cap rim follows the measured arc (ny = {ny})");
        let plain = expected((-ny).max(0.0));
        assert!(got <= plain - 2, "the shoulder is dimmer than a plain normal-weighted rim: {got} vs {plain}");
        // At the flank the bright rim has gone and the cap feathers the face into the track:
        // a partial pixel between the track and the face; the flat top's outside stays track.
        assert!(red(31, 25) > track && red(31, 25) < face, "the flank is the feathered cap: {} (track {track}, face {face})", red(31, 25));
        assert_eq!((red(30, 25), red(29, 25), red(100, 11)), (track, track, track), "plain track beyond the cap and flat");
    }

    /// The ring is the hook for an extra outline from the model: it lands on the flanks by the
    /// boundary normal and never on the top or foot flats. The light theme's white pill keeps its
    /// contour all round, flanks included.
    #[test]
    fn a_flank_outline_hook_lands_on_the_end_flanks_only() {
        let mut look = Look::tabs(0xFF_1D1D1D, true, true);
        assert_eq!(look.ring.1, [0.0; 3], "TabChrome.outline is zero in dark");
        let track = ((look.track >> 16) & 0xFF) as i32;
        let (w, h) = (360usize, 60usize);
        let pill = capsule(RectF::new(30.0, 10.0, 300.0, 31.0), INSET, 1.0);
        let draw = |look: &Look| {
            let mut px = vec![look.track; w * h];
            {
                let mut canvas = Canvas::new(&mut px, w, h);
                front_capsule(&mut canvas, pill, look, 1.0);
            }
            px
        };
        let base = draw(&look);
        look.ring = (0xFF_000000, [0.0, 0.6, 0.0]); // a model-supplied side (flank) outline
        let hooked = draw(&look);
        let r = |px: &[u32], x: usize, y: usize| ((px[y * w + x] >> 16) & 0xFF) as i32;
        // The ring follows the normal: `base * (1 - a)` over the feathered face, so the top and
        // foot flats stay untouched while the flanks are darkened outside the silhouette.
        for y in 10..42 {
            for x in 30..52 {
                let (d, nx, _ny) = apple_pill_sdf(x as f32 + 0.5, y as f32 + 0.5, pill);
                if !(0.6..1.95).contains(&d) {
                    continue;
                }
                let t = (d / 2.0).clamp(0.0, 1.0);
                let a = nx * nx * 0.6 * (1.0 - t) * (1.0 - 0.35 * t);
                let expected = (r(&base, x, y) as f32 * (1.0 - a)).round() as i32;
                assert!((r(&hooked, x, y) - expected).abs() <= 2, "ring pixel ({x},{y}): {} for {expected} (d {d}, nx {nx})", r(&hooked, x, y));
            }
        }
        assert_eq!((r(&hooked, 100, 10), r(&hooked, 100, 11), r(&hooked, 100, 40)), (track, track, track), "nothing on the flats");
        // At the apex the ring only deepens the feathered cap; one pixel out (d ~ 1.5) it adds to
        // the track.
        assert!(r(&hooked, 31, 25) < r(&base, 31, 25), "the outline darkens the cap: {} vs {}", r(&hooked, 31, 25), r(&base, 31, 25));
        assert!(r(&hooked, 30, 25) < r(&base, 30, 25) - 2, "one pixel out the outline darkens the track: {} vs {}", r(&hooked, 30, 25), r(&base, 30, 25));
        let light = Look::tabs(0xFF_ECECEC, false, true);
        assert!(light.ring.1[0] > 0.02 && light.ring.1[1] > 0.02, "the light contour wraps the pill: {:?}", light.ring.1);
    }

    /// The default dark glass pill keeps a clean feathered cap and no dark halo: the active tab
    /// has no dark end-cap edge (that belongs to the dark glass capsules in `glass.rs`), and the
    /// old outside `flank_dark_edge` read as a black ring at 1x. Every pixel around the cap stays
    /// between the track and the rim, the shoulder ramp takes several pixels, and the flat top and
    /// foot keep their measured rim rows.
    #[test]
    fn the_dark_pill_has_a_feathered_cap_and_no_dark_halo() {
        let (w, h) = (360usize, 60usize);
        let pill = capsule(RectF::new(30.0, 10.0, 300.0, 31.0), INSET, 1.0);
        let draw = |look: &Look| {
            let mut px = vec![look.track; w * h];
            {
                let mut canvas = Canvas::new(&mut px, w, h);
                front_capsule(&mut canvas, pill, look, 1.0);
            }
            px
        };
        let rgb = |px: &[u32], x: usize, y: usize| {
            let p = px[y * w + x];
            [((p >> 16) & 0xFF) as i32, ((p >> 8) & 0xFF) as i32, (p & 0xFF) as i32]
        };
        for band in [0xFF_1D1D1D, 0xFF_2B2F36, 0xFF_E02020, 0xFF_1F55E0, 0xFF_0FA36B] {
            let look = Look::tabs(band, true, true);
            let px = draw(&look);
            let track = rgb(&px, 20, 25);
            let face = rgb(&px, 100, 25);
            // Nothing darker than the track on any channel (no black halo), and nothing above
            // the rim by more than the feather can overshoot.
            let rim = [((look.rim >> 16) & 0xFF) as i32, ((look.rim >> 8) & 0xFF) as i32, (look.rim & 0xFF) as i32];
            let rim_b = [((look.rim_bottom >> 16) & 0xFF) as i32, ((look.rim_bottom >> 8) & 0xFF) as i32, (look.rim_bottom & 0xFF) as i32];
            for y in 8..44 {
                for x in 24..60 {
                    let p = rgb(&px, x, y);
                    for k in 0..3 {
                        assert!(
                            p[k] >= track[k].min(face[k]) - 1 && p[k] <= rim[k].max(rim_b[k]).max(face[k]).max(track[k]) + 8,
                            "{band:06x}: ({x},{y}) = {p:?} outside track {track:?} / face {face:?} / rim {rim:?}"
                        );
                    }
                }
            }
            // The apex sits between the track and the face; the shoulder ramp is built from
            // several pixels above the face; the pixel clear of the cap is plain track.
            let apex = rgb(&px, 31, 25);
            let sum = |c: [i32; 3]| c[0] + c[1] + c[2];
            let lo = sum(track).min(sum(face));
            let hi = sum(track).max(sum(face));
            assert!(sum(apex) >= lo - 3 && sum(apex) <= hi + 3, "{band:06x}: the apex's partial pixel {apex:?}");
            assert_eq!(rgb(&px, 30, 25), track, "{band:06x}: clear of the cap");
            let mut partial = 0;
            for y in 17..34 {
                for x in 26..42 {
                    let p = rgb(&px, x, y);
                    if sum(p) > sum(face) + 6 && sum(p) < sum(rim) - 6 {
                        partial += 1;
                    }
                }
            }
            assert!(partial >= 4, "{band:06x}: the shoulder ramp takes several pixels: {partial} partial");
            // The flat top and foot are untouched: the measured rim rows stay exact.
            assert_eq!(rgb(&px, 100, 12), rim, "{band:06x}: the flat top rim");
            assert_eq!(rgb(&px, 100, 38), rim_b, "{band:06x}: the foot rim");
            assert_eq!(rgb(&px, 100, 11), track, "{band:06x}: the flat top stays track");
        }
        // Light: the white pill keeps its thin contour, not a dark end-cap edge.
        let light = Look::tabs(0xFF_ECECEC, false, true);
        let lpx = draw(&light);
        let track = rgb(&lpx, 20, 25);
        let flank = rgb(&lpx, 31, 25);
        assert!(flank[0] > track[0] - 20 && flank[0] < track[0], "light flank is the contour only: {flank:?} vs {track:?}");
    }

    /// A separator between two plain tabs is a 1.5-DIP hairline with round, anti-aliased ends and
    /// a 19-DIP height; live 27.2's is a whisper of white 6% over the track ((249,69,69) over
    /// (249,57,57) on the red capture), never the hard 1-px wire of the old bar.
    #[test]
    fn a_separator_between_plain_tabs_is_soft_and_short() {
        let look = Look::tabs(0xFF_1D1D1D, true, true);
        let (w, h) = (20usize, 40usize);
        let mut px = vec![look.track; w * h];
        {
            let mut canvas = Canvas::new(&mut px, w, h);
            separator(&mut canvas, 10.0, 20.0, look.line, 1.0);
        }
        let red = |x: usize, y: usize| ((px[y * w + x] >> 16) & 0xFF) as i32;
        let track = ((look.track >> 16) & 0xFF) as i32;
        let edge = (8..12).map(|x| red(x, 20)).max().unwrap();
        assert!(edge > track + 4 && edge < track + 14, "whisper of a line: {edge} over {track}");
        assert_eq!(red(2, 20), track, "clear of the line");
        assert!(red(10, 12) > track, "still lit 8 DIP above the middle");
        assert!(red(10, 30) >= track, "the line ends by the 19-DIP mark");
        assert_eq!(red(10, 31), track, "clear below it");
        assert_eq!(red(10, 8), track, "clear above it");
    }
}
