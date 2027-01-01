//! The zoom of the page, said for a moment as it changes: a step down, the percentage, which goes
//! back to the actual size, and a step up, as Safari's menu of the page has them. It is a balloon
//! that hangs from the button of that menu, or from the toolbar's own zoom buttons where they are;
//! its number rolls to the next one, and it goes back by itself once the mouse is not on it. With no
//! toolbar it is in the page's top right corner, where Find on Page is.

use mako_ui::canvas::Canvas;
use mako_ui::color::with_alpha;
use mako_ui::geom::RectF;
use mako_ui::text::{FontFace, TextEngine};
use mako_ui::tokens::{ThemeTokens, Typography};
use shell_core::sonari::reader::READER_ZOOM;
use shell_core::sonari::settings::ZOOM_STEPS;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use super::bar_buttons::BarPart;
use super::glass_layer::{Hung, Manner, Place, SPRING_RESTS, sprung};
use super::reader_ui::segment;
use super::{Command, Damage, SonariApp, marks};
use crate::app_window::MakoAppWindow;
use crate::mac_popover;

const HEIGHT: f32 = 40.0;
const MARGIN: f32 = 12.0;
/// From the sides of the window, at least, when it hangs from a button.
const ASIDE: f32 = 8.0;
/// Between it and another bar that is there already.
const APART: f32 = 8.0;
/// From the bar's edge to its buttons, which are round and lie in its ends.
const EDGE: f32 = 4.0;
/// Beside the percentage.
const ROOM: f32 = 8.0;
/// How far a number comes from, and goes to, as it rolls: so much of its size.
const ROLLS: f32 = 0.85;
/// Room around the bar in its layer, for its shadow.
const SHADOW: f32 = 18.0;

const ZOOM_TIMER: usize = 0x50_5A;
const WM_TIMER: u32 = 0x0113;
/// How long it stays after the last change, or after the mouse left it, in milliseconds.
const STAYS_FOR: u32 = 2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Smaller,
    Larger,
    Actual,
}

/// What it says, and of which tab.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Told {
    tab: u64,
    /// In hundredths.
    percent: i32,
    /// What it said before, and how long ago that was, in seconds.
    was: i32,
    since: f32,
    /// Whether there is a step further down, and up.
    ends: (bool, bool),
    hover: Option<Part>,
    /// The mouse is on it.
    over: bool,
}

impl Told {
    fn can(&self, part: Part) -> bool {
        match part {
            Part::Smaller => self.ends.0,
            Part::Larger => self.ends.1,
            Part::Actual => self.percent != 100,
        }
    }

    /// What it says changed: the number rolls there from the one it says now.
    fn say(&mut self, percent: i32, still: bool) {
        if percent != self.percent {
            (self.was, self.percent, self.since) = (self.percent, percent, 0.0);
        }
        if still {
            self.since = SPRING_RESTS;
        }
    }

    pub(super) fn rolls(&self) -> bool {
        self.since < SPRING_RESTS
    }

    pub(super) fn step(&mut self, dt: f32) {
        self.since = (self.since + dt).min(SPRING_RESTS);
    }

    /// How much of the way there it has rolled.
    fn rolled(&self) -> f32 {
        if self.rolls() { sprung(self.since) } else { 1.0 }
    }
}

/// Where the bar's parts are: the layer over the page, and each part within it.
#[derive(Clone, Debug, Default)]
pub(super) struct Geom {
    /// The layer, in the window.
    pub layer: RectF,
    pub bar: RectF,
    smaller: RectF,
    larger: RectF,
    actual: RectF,
}

impl Geom {
    pub(super) fn part_at(&self, x: f32, y: f32) -> Option<Part> {
        let (x, y) = (x - self.layer.x, y - self.layer.y);
        let parts = [(self.smaller, Part::Smaller), (self.larger, Part::Larger), (self.actual, Part::Actual)];
        parts.into_iter().find(|(rect, _)| rect.contains(x, y)).map(|(_, part)| part)
    }

    pub(super) fn contains(&self, x: f32, y: f32) -> bool {
        self.bar.contains(x - self.layer.x, y - self.layer.y)
    }

    fn in_window(&self) -> RectF {
        RectF::new(self.layer.x + self.bar.x, self.layer.y + self.bar.y, self.bar.width, self.bar.height)
    }
}

/// Where the bar is.
#[derive(Clone, Copy, Debug)]
enum From<'a> {
    /// Under this button of the toolbar, in a window so wide.
    Button(RectF, f32),
    /// At the top right corner of the page, under the bars that are over it already.
    Corner(RectF, &'a [RectF]),
}

fn geometry(text: &mut TextEngine, from: From<'_>, s: f32) -> Geom {
    let size = (Typography::BODY * s).round();
    let round = |v: f32| (v * s).round();
    let (height, shadow, margin) = (round(HEIGHT), round(SHADOW), round(MARGIN));
    // It keeps its size as the number changes.
    let said = text.measure_width("500%", FontFace::Semibold, size).ceil() + round(ROOM * 2.0);
    let edge = round(EDGE);
    let side = height - edge * 2.0;
    let width = edge * 2.0 + side * 2.0 + said;
    let place = match from {
        From::Button(button, window) => {
            let aside = round(ASIDE);
            let x = (button.center_x() - width * 0.5).clamp(aside, (window - width - aside).max(aside));
            RectF::new(x.round(), (button.bottom() + mac_popover::TAIL * s).round(), width, height)
        }
        From::Corner(page, others) => {
            let right = (page.right() - margin).max(page.x + margin + width);
            let mut place = RectF::new((right - width).round(), page.y + margin, width, height);
            for other in others {
                if other.x < place.right() && place.x < other.right() && other.y < place.bottom() && place.y < other.bottom() {
                    place.y = other.bottom() + round(APART);
                }
            }
            place
        }
    };
    let bar = RectF::new(shadow, shadow, width, height);
    let layer = RectF::new(place.x - shadow, place.y - shadow, width + shadow * 2.0, height + shadow * 2.0);
    let smaller = RectF::new(bar.x + edge, bar.y + edge, side, side);
    let actual = RectF::new(smaller.right(), smaller.y, said, side);
    let larger = RectF::new(actual.right(), smaller.y, side, side);
    Geom { layer, bar, smaller, larger, actual }
}

/// A character of what is said, how far right of its start, and the one that was as far from its end.
type Rolling = (Option<(char, f32)>, Option<(char, f32)>);

/// `now` and `was`, each character of one with that of the other in its place from the end: what
/// stays the same between the two does not roll.
fn columns(now: &str, was: &str, mut width_of: impl FnMut(&str) -> f32) -> Vec<Rolling> {
    let mut placed = |words: &str| -> Vec<(char, f32)> { words.char_indices().map(|(at, c)| (c, width_of(&words[..at]))).rev().collect() };
    let (now, was) = (placed(now), placed(was));
    (0..now.len().max(was.len())).map(|n| (now.get(n).copied(), was.get(n).copied())).collect()
}

/// The percentage in the middle of `rect`, rolled so much of the way from the one before.
fn draw_said(canvas: &mut Canvas<'_>, text: &mut TextEngine, told: &Told, rect: RectF, size: f32, ink: u32) {
    let face = FontFace::Semibold;
    let (now, rolled) = (format!("{}%", told.percent), told.rolled());
    if rolled >= 1.0 {
        return text.draw_text_centered(canvas, &now, rect, face, size, ink);
    }
    let was = format!("{}%", told.was);
    let (wide, before) = (text.measure_width(&now, face, size), text.measure_width(&was, face, size));
    let (start, began) = (rect.center_x() - wide * 0.5, rect.center_x() - before * 0.5);
    // A larger number comes from under the one there was.
    let way = if told.percent > told.was { 1.0 } else { -1.0 } * size * ROLLS;
    let columns = columns(&now, &was, |words| if words.is_empty() { 0.0 } else { text.measure_width(words, face, size) });
    let mut put = |c: char, x: f32, down: f32, much: f32| {
        let mut one = [0u8; 4];
        text.draw_text_in_rect(canvas, c.encode_utf8(&mut one), RectF::new(x, rect.y + down, size * 2.0, rect.height), face, size, with_alpha(ink, (ink >> 24) as f32 / 255.0 * much));
    };
    for (to, from) in columns {
        let (to, from) = (to.map(|(c, x)| (c, start + x)), from.map(|(c, x)| (c, began + x)));
        match (to, from) {
            (Some((c, x)), Some((old, was))) if c == old => put(c, was + (x - was) * rolled, 0.0, 1.0),
            (to, from) => {
                let place = |x: f32| match (to, from) {
                    (Some((_, to)), Some((_, from))) => from + (to - from) * rolled,
                    _ => x,
                };
                if let Some((c, x)) = from {
                    put(c, place(x), -way * rolled, 1.0 - rolled);
                }
                if let Some((c, x)) = to {
                    put(c, place(x), way * (1.0 - rolled), rolled);
                }
            }
        }
    }
}

/// Draws the bar into a layer of `geom.layer`'s size.
fn draw(canvas: &mut Canvas<'_>, text: &mut TextEngine, told: &Told, geom: &Geom, palette: &ThemeTokens, s: f32) {
    let ink = palette.primary;
    for (rect, part) in [(geom.smaller, Part::Smaller), (geom.larger, Part::Larger), (geom.actual, Part::Actual)] {
        let can = told.can(part);
        if told.hover == Some(part) && can {
            canvas.fill_rounded_rect(rect, rect.height * 0.5, with_alpha(ink, 0.10));
        }
        if part == Part::Actual {
            draw_said(canvas, text, told, rect, (Typography::BODY * s).round(), ink);
            continue;
        }
        let ink = if can { ink } else { with_alpha(ink, 0.30) };
        let (x, y, arm, thick) = (rect.center_x(), rect.center_y(), 5.5 * s, 1.8 * s);
        marks::stroke(canvas, (x - arm, y), (x + arm, y), thick, ink);
        if part == Part::Larger {
            // The two meet without the crossing being drawn twice.
            marks::stroke(canvas, (x, y - arm), (x, y - thick), thick, ink);
            marks::stroke(canvas, (x, y + thick), (x, y + arm), thick, ink);
        }
    }
}

impl SonariApp {
    /// The zoom of the page in front changed, or was asked to: what it is now is said.
    pub(super) fn tell_zoom(&mut self, window: &MakoAppWindow) {
        let Some(tab) = self.page_in_front() else {
            return;
        };
        let reading = self.reading_now().is_some();
        let percent = if reading {
            i32::from(self.settings().reader.zoom)
        } else {
            let Some(url) = self.tabs.get(tab).map(|tab| tab.url.clone()) else {
                return;
            };
            (self.zoom_of(&url) * 100.0).round() as i32
        };
        let (least, most) = if reading {
            (i32::from(READER_ZOOM[0].0), i32::from(READER_ZOOM[READER_ZOOM.len() - 1].0))
        } else {
            ((ZOOM_STEPS[0] * 100.0) as i32, (ZOOM_STEPS[ZOOM_STEPS.len() - 1] * 100.0) as i32)
        };
        let still = self.reduced_motion();
        let mut told = self.zoom_told.filter(|told| told.tab == tab).unwrap_or(Told {
            tab,
            percent,
            was: percent,
            since: SPRING_RESTS,
            ends: (true, true),
            hover: None,
            over: false,
        });
        told.say(percent, still);
        told.ends = (percent > least, percent < most);
        self.zoom_told = Some(told);
        self.list_dirty = true;
        self.zoom_stays(window);
    }

    fn zoom_stays(&self, window: &MakoAppWindow) {
        // SAFETY: A timer of this thread's window; set again, it begins again.
        unsafe { SetTimer(Some(window.hwnd()), ZOOM_TIMER, STAYS_FOR, None) };
    }

    /// Whether the message was the bar's: it has been there long enough.
    pub(super) fn zoom_message(&mut self, window: &mut MakoAppWindow, msg: u32, wparam: usize) -> bool {
        if (msg, wparam) != (WM_TIMER, ZOOM_TIMER) {
            return false;
        }
        // Under the mouse it stays, and is looked at again as long after.
        if self.zoom_told.is_some_and(|told| told.over) {
            return true;
        }
        // SAFETY: As above.
        let _ = unsafe { KillTimer(Some(window.hwnd()), ZOOM_TIMER) };
        if self.zoom_told.take().is_some() {
            self.list_dirty = true;
            self.paint(window);
        }
        true
    }

    /// Whether `(x, y)` is on the bar, which is Sonari's.
    pub(super) fn on_zoom_bar(&self, x: f32, y: f32) -> bool {
        self.zoom_geom.as_ref().is_some_and(|geom| geom.contains(x, y))
    }

    pub(super) fn zoom_hover(&mut self, x: f32, y: f32) {
        let (over, part) = self.zoom_geom.as_ref().map_or((false, None), |geom| (geom.contains(x, y), geom.part_at(x, y)));
        if let Some(told) = self.zoom_told.as_mut()
            && (told.over, told.hover) != (over, part)
        {
            (told.over, told.hover) = (over, part);
            self.list_dirty = true;
        }
    }

    /// The button of the bar under the mouse.
    pub(super) fn zoom_over(&self) -> Option<Part> {
        self.zoom_told.filter(|_| self.zoom_geom.is_some())?.hover
    }

    pub(super) fn zoom_words(&self, part: Part) -> Option<&'static str> {
        let t = self.strings();
        match part {
            Part::Smaller => Some(t.do_zoom_out),
            Part::Larger => Some(t.do_zoom_in),
            Part::Actual => Some(t.menu_actual_size),
        }
    }

    /// A press on the bar. True when it was on it.
    pub(super) fn zoom_press(&mut self, window: &mut MakoAppWindow, x: f32, y: f32) -> bool {
        let Some(geom) = self.zoom_geom.as_ref().filter(|geom| geom.contains(x, y)) else {
            return false;
        };
        let part = geom.part_at(x, y).filter(|&part| self.zoom_told.is_some_and(|told| told.can(part)));
        match part {
            Some(Part::Smaller) => self.run(window, Command::ZoomOut),
            Some(Part::Larger) => self.run(window, Command::ZoomIn),
            Some(Part::Actual) => self.run(window, Command::ActualSize),
            None => self.zoom_stays(window),
        }
        true
    }

    /// The button the bar hangs from: the toolbar's own two for the zoom, taken together, or the one
    /// whose menu has it. None while the toolbar is not there.
    fn zoom_button(&self, reading: bool) -> Option<RectF> {
        if self.full_screen.is_some() || self.is_bare() {
            return None;
        }
        let part = |wanted: BarPart| self.layout.bar_buttons.iter().find(|(part, _)| *part == wanted).map(|(_, rect)| *rect);
        let button = match (part(BarPart::Smaller), part(BarPart::Larger)) {
            (Some(one), Some(other)) => RectF::new(one.x, one.y, other.right() - one.x, one.height),
            _ if reading && !self.is_app() => segment(self.layout.address),
            _ => self.layout.page_menu,
        };
        (button.width > 0.0).then_some(button)
    }

    /// Draws the bar in its layer, or hides it. The other bars have been drawn.
    pub(super) fn show_zoom(&mut self) {
        let covered = self.privacy.report_open() || self.welcome.open() || self.bar_edit.open() || self.print.open();
        let front = self.page_in_front();
        // Of another tab it is over.
        self.zoom_told = self.zoom_told.filter(|told| Some(told.tab) == front);
        let palette = self.tokens_on(self.zoom_layer.as_ref());
        let button = self.zoom_button(self.reading_now().is_some());
        let Some(layer) = self.zoom_layer.as_mut() else {
            return;
        };
        let Some(told) = self.zoom_told.filter(|_| !covered) else {
            layer.hide();
            self.zoom_geom = None;
            return;
        };
        let placed = |layer: RectF, bar: RectF| RectF::new(layer.x + bar.x, layer.y + bar.y, bar.width, bar.height);
        let others: Vec<RectF> = [
            self.find_geom.as_ref().map(|geom| placed(geom.layer, geom.bar)),
            self.hide_geom.as_ref().map(|geom| placed(geom.layer, geom.bar)),
            self.listen_geom.as_ref().map(|geom| placed(geom.layer, geom.bar)),
        ]
        .into_iter()
        .flatten()
        .collect();
        let from = button.map_or(From::Corner(self.layout.page, &others), |button| From::Button(button, self.layout.width));
        let geom = geometry(&mut self.scene.text, from, self.scale);
        let (w, h) = (geom.layer.width as usize, geom.layer.height as usize);
        self.find_pixels.clear();
        self.find_pixels.resize(w * h, 0);
        draw(&mut Canvas::new(&mut self.find_pixels, w, h), &mut self.scene.text, &told, &geom, &palette, self.scale);
        let glass = super::glass::panel_glass(geom.in_window(), geom.layer, (geom.bar.height * 0.5).round());
        let place = Place::of(geom.layer);
        let _ = match button {
            Some(button) => layer.show_balloon(Hung::Zoom, button, place, &self.find_pixels, glass),
            None => layer.show_as(Manner::Sprung, place, &self.find_pixels, glass),
        };
        self.zoom_geom = Some(geom);
        self.damage.mark(Damage::Clean);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text() -> TextEngine {
        TextEngine::from_system_fonts(&shell_ports::FontSourcePort::load_ui_fonts(&crate::finder_fonts::Win32FontSource))
    }

    fn told(percent: i32, ends: (bool, bool)) -> Told {
        Told { tab: 1, percent, was: percent, since: SPRING_RESTS, ends, hover: None, over: false }
    }

    #[test]
    fn it_is_in_the_corner_of_the_page_with_its_parts_side_by_side() {
        let mut text = text();
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            for width in [1200.0, 420.0, 200.0] {
                let page = RectF::new(200.0 * s, 52.0 * s, width * s, 700.0 * s);
                let geom = geometry(&mut text, From::Corner(page, &[]), s);
                let bar = geom.in_window();
                assert_eq!((bar.right(), bar.y), ((page.right() - (MARGIN * s).round()).round(), page.y + (MARGIN * s).round()), "at {s}, {width} wide");
                assert!(bar.x >= page.x);
                assert_eq!((geom.smaller.right(), geom.actual.right()), (geom.actual.x, geom.larger.x));
                let edge = (EDGE * s).round();
                assert_eq!((geom.smaller.x - geom.bar.x, geom.bar.right() - geom.larger.right()), (edge, edge), "round in its round ends");
                for (rect, part) in [(geom.smaller, Part::Smaller), (geom.larger, Part::Larger), (geom.actual, Part::Actual)] {
                    let (x, y) = (geom.layer.x + rect.center_x(), geom.layer.y + rect.center_y());
                    assert!(geom.contains(x, y) && geom.part_at(x, y) == Some(part));
                }
                let widest = ZOOM_STEPS.iter().map(|step| text.measure_width(&format!("{}%", (step * 100.0).round()), FontFace::Semibold, (Typography::BODY * s).round()));
                assert!(widest.fold(0.0, f32::max) <= geom.actual.width);
            }
        }
    }

    #[test]
    fn it_goes_under_the_bar_that_is_there() {
        let mut text = text();
        let page = RectF::new(0.0, 52.0, 1200.0, 700.0);
        let alone = geometry(&mut text, From::Corner(page, &[]), 1.0).in_window();
        assert_eq!((alone.right(), alone.y), (1188.0, 64.0));
        let find = RectF::new(758.0, 64.0, 430.0, 40.0);
        let under = geometry(&mut text, From::Corner(page, &[find]), 1.0).in_window();
        assert_eq!((under.x, under.y), (alone.x, find.bottom() + 8.0));
        let far = RectF::new(20.0, 64.0, 200.0, 40.0);
        assert_eq!(geometry(&mut text, From::Corner(page, &[far]), 1.0).in_window(), alone);
    }

    #[test]
    fn it_hangs_from_the_middle_of_its_button_and_stays_in_the_window() {
        let mut text = text();
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            let window = 900.0 * s;
            let button = |x: f32| RectF::new((x * s).round(), (14.0 * s).round(), (24.0 * s).round(), (24.0 * s).round());
            for x in [300.0, 2.0, 870.0] {
                let button = button(x);
                let bar = geometry(&mut text, From::Button(button, window), s).in_window();
                assert_eq!(bar.y, (button.bottom() + mac_popover::TAIL * s).round(), "the tail goes from one to the other");
                assert!(bar.x >= (ASIDE * s).round() && bar.right() <= window - (ASIDE * s).round(), "{x} at {s}");
                let tail = mac_popover::Tail::from(button, bar, s);
                if x == 300.0 {
                    assert!((bar.center_x() - button.center_x()).abs() <= 1.0 && (tail.tip[0] - button.center_x()).abs() < 0.01);
                }
                // Its foot is on the flat of the bar, whose ends are round.
                let room = (mac_popover::RADIUS + mac_popover::TAIL_FOOT) * s;
                assert!(tail.edge == mac_popover::Edge::Top && tail.tip[0] >= bar.x + room - 0.01 && tail.tip[0] <= bar.right() - room + 0.01);
            }
        }
    }

    #[test]
    fn a_step_that_there_is_not_is_dimmed_and_does_nothing() {
        let can = |told: Told| [Part::Smaller, Part::Larger, Part::Actual].map(|part| told.can(part));
        assert_eq!(can(told(100, (true, true))), [true, true, false]);
        assert_eq!(can(told(500, (true, false))), [true, false, true]);
        assert_eq!(can(told(50, (false, true))), [false, true, true]);
    }

    #[test]
    fn the_number_rolls_to_the_next_and_rests() {
        let mut said = told(100, (true, true));
        assert!(!said.rolls());
        said.say(110, false);
        assert!(said.rolls() && (said.was, said.percent, said.rolled()) == (100, 110, 0.0));
        let mut frames = 0;
        while said.rolls() {
            said.step(1.0 / 120.0);
            frames += 1;
        }
        assert_eq!((frames, said.rolled()), (50, 1.0), "0.413 s, and nothing to draw after");
        // Said again, as at the end of its steps, it stays.
        said.say(110, false);
        assert!(!said.rolls());
        said.say(125, true);
        assert!(!said.rolls() && said.percent == 125, "reduced motion");
        // Only what is not the same in the two rolls, counted from the end.
        let pairs: Vec<_> = columns("110%", "95%", |words| words.len() as f32).into_iter().map(|(to, from)| (to.map(|c| c.0), from.map(|c| c.0))).collect();
        assert_eq!(pairs, [(Some('%'), Some('%')), (Some('0'), Some('5')), (Some('1'), Some('9')), (Some('1'), None)]);
    }

    /// Between two numbers there is some of both, one over the other, and at the end what is drawn at
    /// rest.
    #[test]
    fn it_rolls_up_to_a_larger_number_and_down_to_a_smaller() {
        let mut text = text();
        let geom = geometry(&mut text, From::Corner(RectF::new(0.0, 0.0, 800.0, 600.0), &[]), 2.0);
        let (w, h) = (geom.layer.width as usize, geom.layer.height as usize);
        let palette = ThemeTokens::new(true);
        let mut drawn = |told: &Told| {
            let mut pixels = vec![0u32; w * h];
            draw(&mut Canvas::new(&mut pixels, w, h), &mut text, told, &geom, &palette, 2.0);
            pixels
        };
        // The middle of what is written of the first digit from the left, which is the one to change.
        let middle = |pixels: &[u32]| {
            let (mut sum, mut ink) = (0.0f64, 0.0f64);
            for y in geom.actual.y as usize..geom.actual.bottom() as usize {
                for x in geom.actual.x as usize..geom.actual.center_x() as usize {
                    // By the stronger of the two: they balance each other.
                    let a = f64::from(pixels[y * w + x] >> 24).powi(2);
                    (sum, ink) = (sum + a * y as f64, ink + a);
                }
            }
            sum / ink
        };
        for (was, percent, way) in [(100, 200, 1.0), (200, 100, -1.0)] {
            let (began, rest) = (middle(&drawn(&told(was, (true, true)))), middle(&drawn(&told(percent, (true, true)))));
            let mut said = told(was, (true, true));
            said.say(percent, false);
            said.step(0.045);
            let early = middle(&drawn(&said));
            assert!((early - began) * way < -0.5, "{was} goes: {early}, from {began}");
            said.since = 0.12;
            let late = middle(&drawn(&said));
            assert!((late - rest) * way > 0.5, "{percent} comes: {late}, to {rest}");
            said.since = SPRING_RESTS;
            assert_eq!(drawn(&said), drawn(&told(percent, (true, true))));
        }
    }
}
