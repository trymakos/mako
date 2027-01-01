//! The card of words chosen in a page, read in another language: beside them, as Safari's. What they
//! say is at the top under the language they are in, and what that is in the other under a line, each
//! language a pop-up; at the foot is what can be done with it.
//!
//! Nothing here asks anything of the window. What it does for the card is `words_card_ui.rs`.

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::with_alpha;
use mako_ui::geom::RectF;
use mako_ui::motion::{DampedSpring, MotionPreference, SpringSpec};
use mako_ui::text::{FontFace, TextEngine};
use mako_ui::widgets::button::{ButtonLook, ButtonVariant, draw_button};
use mako_ui::widgets::scrollbar::draw_overlay_scrollbar;
use shell_core::SonariStrings;
use shell_core::i18n::fill;
use shell_core::sonari::translate as tongues;
use shell_ui::WebIcon;

use super::dialog::wrap;
use super::glass::SHADOW_PAD;
use super::translate_card::Pens;
use super::translate_ui::Trouble;
use crate::mac_popover::TAIL;

/// As wide as Safari's.
const WIDTH: f32 = 375.0;
const PAD: f32 = 16.0;
const TOP: f32 = 12.0;
/// From the sides of the window, and from the toolbar.
const MARGIN: f32 = 8.0;
/// The name of a language, as large as it is written, and its line.
const TONGUE: (f32, f32) = (11.0, 20.0);
/// The same of what is read.
const LINE: (f32, f32) = (13.0, 18.0);
/// How many lines of the words there are at most, and of what they are in the other language before
/// the rest is scrolled to.
const ORIGINAL: usize = 3;
const READ: usize = 6;
/// As many letters as can be in the first lines.
const FIRST: usize = 600;
const BUTTON_H: f32 = 30.0;
const BAR: f32 = 4.0;
/// From the side of a language that is lit to its name, and its arrows.
const INSIDE: f32 = 7.0;
const ARROWS: f32 = 14.0;
/// How long the arc that turns is, how many turns it makes in a second, and for how many seconds.
const ARC: f32 = 0.28;
const TURNS: f32 = 1.1;
const LONGEST: f32 = 30.0;
const FILL: SpringSpec = SpringSpec { stiffness: 120.0, zeta: 1.0, pos_eps: 0.002, vel_eps: 0.01 };
/// How many pieces are asked for at a time at most. It begins with one, for the first to be there
/// soon.
const MOST_AT_A_TIME: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    /// What language the words are in.
    From,
    /// What they are read in.
    Into,
    Copy,
    /// Writes the translation where the words are.
    Replace,
    /// Tries once more what did not come, or was given up.
    Again,
    /// Brings no more of the language.
    Cancel,
}

const PARTS: [Part; 6] = [Part::From, Part::Into, Part::Copy, Part::Replace, Part::Again, Part::Cancel];

/// How far it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Stage {
    /// Nobody could tell what language the words are in.
    Unknown,
    /// So much of what it takes is here, from 0 to 1.
    Fetching(f32),
    /// The person wants none of that, which is so many megabytes.
    Stopped(u32),
    Working,
    Done,
    Failed(Trouble),
}

/// The words in lines, for one width.
#[derive(Debug, Default)]
struct Lines {
    /// The width, and how much there was to put in lines.
    of: Option<(u32, u64, usize)>,
    original: Vec<String>,
    read: Vec<String>,
    /// As many as the translation is likely to have.
    likely: usize,
}

/// The card while it is open.
#[derive(Debug)]
pub(super) struct Card {
    pub tab: u64,
    pub text: String,
    /// They are in a field, and can be written over.
    pub editable: bool,
    /// The words in the window, and where they were clicked.
    pub words: RectF,
    pub click: (f32, f32),
    /// The page's part of the window then: the words are elsewhere once it is another.
    pub page: RectF,
    pub from: Option<&'static str>,
    pub into: &'static str,
    pub stage: Stage,
    /// The number of what was asked last: an answer to another is of no use any more.
    pub ask: u64,
    pieces: Vec<(usize, String)>,
    read: Vec<String>,
    asked: usize,
    pub hover: Option<Part>,
    pub pressed: Option<Part>,
    pub focus: Option<Part>,
    pub scroll: f32,
    lines: Lines,
    fill: DampedSpring,
    arc: f32,
    turned_for: f32,
}

impl Card {
    pub(super) fn new(tab: u64, text: &str, editable: bool, page: RectF) -> Self {
        Self {
            tab,
            text: text.trim().to_string(),
            editable,
            words: RectF::default(),
            click: (0.0, 0.0),
            page,
            from: None,
            into: tongues::HUB,
            stage: Stage::Unknown,
            ask: 0,
            pieces: tongues::pieces(text),
            read: Vec::new(),
            asked: 0,
            hover: None,
            pressed: None,
            focus: None,
            scroll: 0.0,
            lines: Lines::default(),
            fill: DampedSpring::new(0.0, FILL),
            arc: 0.0,
            turned_for: 0.0,
        }
    }

    /// It begins anew, with nothing read yet.
    pub(super) fn begin(&mut self, stage: Stage) {
        self.read.clear();
        (self.asked, self.scroll, self.turned_for) = (0, 0.0, 0.0);
        self.lines.of = None;
        self.put(stage);
    }

    pub(super) fn put(&mut self, stage: Stage) {
        self.stage = stage;
        match stage {
            Stage::Fetching(here) => self.fill.set_target(here),
            _ => self.fill.snap(0.0),
        }
        let answers = PARTS.map(|part| (part, self.answers(part)));
        for part in [&mut self.hover, &mut self.pressed, &mut self.focus] {
            *part = part.filter(|part| answers.contains(&(*part, true)));
        }
    }

    /// The next pieces to be read, by their number; none once all are.
    pub(super) fn next(&mut self) -> Vec<(usize, &str)> {
        let from = self.read.len();
        self.asked = (self.asked * 2).clamp(1, MOST_AT_A_TIME).min(self.pieces.len() - from);
        self.pieces.iter().enumerate().skip(from).take(self.asked).map(|(number, (_, words))| (number, words.as_str())).collect()
    }

    /// Those pieces came. A piece the translator said nothing of stays as it was.
    pub(super) fn came(&mut self, mut texts: Vec<(usize, String)>) {
        let from = self.read.len();
        for (number, (_, words)) in self.pieces.iter().enumerate().skip(from).take(self.asked) {
            let read = texts.iter_mut().find(|(of, _)| *of == number).map(|(_, read)| std::mem::take(read));
            self.read.push(read.unwrap_or_else(|| words.clone()));
        }
        self.turned_for = 0.0;
        if self.read.len() == self.pieces.len() {
            self.put(Stage::Done);
        }
    }

    /// What is read so far.
    pub(super) fn translation(&self) -> String {
        tongues::joined(self.pieces.iter().zip(&self.read).map(|((line, _), read)| (*line, read.as_str())), self.into)
    }

    pub(super) fn answers(&self, part: Part) -> bool {
        match part {
            Part::From | Part::Into => true,
            Part::Copy => self.stage == Stage::Done,
            Part::Replace => self.editable && self.stage == Stage::Done,
            Part::Again => self.can_again(),
            Part::Cancel => matches!(self.stage, Stage::Fetching(_)),
        }
    }

    fn can_again(&self) -> bool {
        matches!(self.stage, Stage::Failed(_) | Stage::Stopped(_))
    }

    /// What Enter does, with the keyboard on nothing.
    pub(super) fn lit(&self) -> Option<Part> {
        [Part::Again, Part::Replace, Part::Copy].into_iter().find(|part| self.answers(*part))
    }

    /// The part `step` places from the one the keyboard is on, round and round.
    pub(super) fn beside(&self, step: i32) -> Option<Part> {
        let parts: Vec<Part> = PARTS.into_iter().filter(|part| self.answers(*part)).collect();
        let now = self.focus.or(self.hover).and_then(|from| parts.iter().position(|part| *part == from));
        let next = now.map_or(if step > 0 { 0 } else { parts.len() as i32 - 1 }, |now| (now as i32 + step).rem_euclid(parts.len() as i32));
        parts.get(next as usize).copied()
    }

    fn turns(&self) -> bool {
        self.stage == Stage::Working && self.turned_for < LONGEST
    }

    pub(super) fn moving(&self) -> bool {
        self.turns() || self.fill.is_moving()
    }

    /// Goes on by `dt` seconds. Whether it is to be drawn again.
    pub(super) fn step(&mut self, dt: f32, motion: MotionPreference) -> bool {
        let mut moved = self.fill.is_moving() && self.fill.step_with_motion(dt, motion);
        if self.turns() {
            if motion.is_reduced() {
                // It stays where it is, and asks for no more frames.
                self.turned_for = LONGEST;
            } else {
                self.turned_for += dt;
                self.arc = (self.arc + dt * TURNS).fract();
                moved = true;
            }
        }
        moved
    }

    /// Puts what it says in lines, where that is not done yet.
    fn lay(&mut self, text: &mut TextEngine, s: f32) {
        let width = inner(s);
        let of = (width as u32, self.ask, self.read.len());
        if self.lines.of == Some(of) {
            return;
        }
        let mut measure = |line: &str| text.measure_width(line, FontFace::Regular, LINE.0 * s);
        // The first of them in one go, whatever lines they were in.
        let mut start = String::new();
        for word in self.text.split_whitespace().take_while({
            let mut letters = 0;
            move |word| {
                let fits = letters < FIRST;
                letters += word.chars().count() + 1;
                fits
            }
        }) {
            if !start.is_empty() {
                start.push(' ');
            }
            start.push_str(word);
        }
        self.lines.original = wrap(&start, width, ORIGINAL, &mut measure);
        self.lines.likely = wrap(&self.text, width, READ, &mut measure).len();
        self.lines.read = wrap(&self.translation(), width, usize::MAX - 1, &mut measure);
        self.lines.of = Some(of);
    }

    /// What there is to say where the translation goes, while there is none.
    fn note(&self, t: &'static SonariStrings) -> String {
        match self.stage {
            Stage::Unknown => t.tr_words_unknown.to_string(),
            Stage::Fetching(_) => fill(t.tr_fetching, &[&self.from.map_or("", |from| tongues::name_of(t.tongues, from))]),
            Stage::Stopped(megabytes) => fill(t.tr_once, &[&megabytes]),
            Stage::Failed(Trouble::Page) => t.tr_words_failed.to_string(),
            Stage::Failed(Trouble::Fetching) => t.tr_fetch_failed.to_string(),
            Stage::Working => t.tip_translating.to_string(),
            Stage::Done => String::new(),
        }
    }

    /// The buttons at its foot, the last at its right.
    fn buttons(&self, t: &'static SonariStrings) -> Vec<(Part, &'static str, ButtonVariant)> {
        match self.stage {
            Stage::Fetching(_) => Vec::new(),
            Stage::Stopped(_) => vec![(Part::Again, t.tr_get, ButtonVariant::Primary)],
            Stage::Failed(_) => vec![(Part::Again, t.download_retry, ButtonVariant::Primary)],
            _ if self.editable => vec![(Part::Copy, t.tr_copy, ButtonVariant::Secondary), (Part::Replace, t.tr_replace, ButtonVariant::Primary)],
            _ => vec![(Part::Copy, t.tr_copy, ButtonVariant::Secondary)],
        }
    }
}

/// How far a line of it is, for the keys.
pub(super) fn line(s: f32) -> f32 {
    (LINE.1 * s).round()
}

/// How far a page of it is: one line of the last stays.
pub(super) fn page(s: f32) -> f32 {
    line(s) * (READ - 1) as f32
}

fn inner(s: f32) -> f32 {
    (WIDTH * s).round() - (PAD * s).round() * 2.0
}

/// Where a card so large goes: beside `words`, on their right if `right`, else on the other side,
/// under them or over them. None where there is room nowhere. It may come to be as tall as `most`.
fn place(words: RectF, right: bool, (w, h, most): (f32, f32, f32), room: RectF, gap: f32) -> Option<RectF> {
    let within = |at: f32, long: f32, start: f32, end: f32| at.min(end - long).max(start).round();
    let side = |right: bool| {
        let x = if right { words.right() + gap } else { words.x - gap - w }.round();
        (x >= room.x && x + w <= room.right()).then(|| RectF::new(x, within(words.center_y() - h * 0.5, h, room.y, room.bottom()), w, h))
    };
    let stacked = |under: bool| {
        let fits = if under { words.bottom() + gap + most <= room.bottom() } else { words.y - gap - most >= room.y };
        let y = if under { words.bottom() + gap } else { words.y - gap - h };
        fits.then(|| RectF::new(within(words.center_x() - w * 0.5, w, room.x, room.right()), y.round(), w, h))
    };
    side(right).or_else(|| side(!right)).or_else(|| stacked(true)).or_else(|| stacked(false))
}

/// Where its parts are: the layer in the window, the rest in the layer.
#[derive(Clone, Debug, Default)]
pub(super) struct Geom {
    pub layer: RectF,
    pub panel: RectF,
    /// What its tail points at, in the window; none where it is over the words.
    pub hangs: Option<RectF>,
    from: RectF,
    original: RectF,
    line: RectF,
    into: RectF,
    read: RectF,
    note: Vec<String>,
    buttons: Vec<(Part, RectF)>,
    bar: RectF,
    cancel: RectF,
    pub most_scroll: f32,
}

impl Geom {
    /// The card, in the window.
    pub(super) fn in_window(&self) -> RectF {
        RectF::new(self.layer.x + self.panel.x, self.layer.y + self.panel.y, self.panel.width, self.panel.height)
    }

    fn part(&self, part: Part) -> Option<RectF> {
        match part {
            Part::From => Some(self.from),
            Part::Into => Some(self.into),
            Part::Cancel => Some(self.cancel),
            _ => self.buttons.iter().find(|(of, _)| *of == part).map(|(_, at)| *at),
        }
    }

    /// `part` in the window, for what opens from it.
    pub(super) fn part_in_window(&self, part: Part) -> Option<RectF> {
        self.part(part).map(|at| RectF::new(self.layer.x + at.x, self.layer.y + at.y, at.width, at.height))
    }

    /// What of it is at `(x, y)` of the window and answers there.
    pub(super) fn part_at(&self, card: &Card, x: f32, y: f32) -> Option<Part> {
        let (x, y) = (x - self.layer.x, y - self.layer.y);
        PARTS.into_iter().find(|part| card.answers(*part) && self.part(*part).is_some_and(|at| at.contains(x, y)))
    }
}

/// The name on a language's pop-up.
fn named(t: &'static SonariStrings, code: Option<&str>) -> String {
    code.map_or_else(|| t.tr_choose.to_string(), |code| tongues::name_alone(t.tongues, code))
}

/// Lays it out beside its words, in the part `room` of the window that is under the toolbar.
pub(super) fn geometry(text: &mut TextEngine, t: &'static SonariStrings, card: &mut Card, room: RectF, s: f32) -> Geom {
    card.lay(text, s);
    let r = |v: f32| (v * s).round();
    let shadow = r(SHADOW_PAD);
    let (w, pad) = (r(WIDTH), r(PAD));
    let inner = inner(s);
    let at = |x: f32, y: f32, w: f32, h: f32| RectF::new(shadow + x, shadow + y, w, h);
    let mut geom = Geom { note: wrap(&card.note(t), inner, 2, &mut |line| text.measure_width(line, FontFace::Regular, LINE.0 * s)), ..Geom::default() };
    let mut tongue = |code: Option<&str>, y: f32| {
        let long = text.measure_width(&named(t, code), FontFace::Semibold, TONGUE.0 * s).ceil();
        at(pad - r(INSIDE), y, (long + r(ARROWS) + r(INSIDE) * 2.0).min(inner + r(INSIDE)), r(TONGUE.1))
    };
    let line = line(s);
    let mut y = r(TOP);
    geom.from = tongue(card.from, y);
    y += r(TONGUE.1) + r(2.0);
    geom.original = at(pad, y, inner, line * card.lines.original.len().max(1) as f32);
    y += geom.original.height + r(11.0);
    geom.line = at(pad, y, inner, s.round().max(1.0));
    y += geom.line.height + r(8.0);
    geom.into = tongue(Some(card.into), y);
    y += r(TONGUE.1) + r(2.0);
    // As tall as it is likely to be from the start, and not another with each piece that comes.
    let rows = card.lines.read.len().max(card.lines.likely).max(geom.note.len()).clamp(1, READ);
    geom.read = at(pad, y, inner, line * rows as f32);
    geom.most_scroll = (line * card.lines.read.len() as f32 - geom.read.height).max(0.0);
    y += geom.read.height + r(12.0);

    let foot = r(BUTTON_H);
    let mut end = w - pad;
    for (part, words, _) in card.buttons(t).into_iter().rev() {
        let wide = (text.measure_width(words, FontFace::Semibold, LINE.0 * s) + 32.0 * s).ceil();
        geom.buttons.insert(0, (part, at(end - wide, y, wide, foot)));
        end -= wide + r(8.0);
    }
    let ring = r(26.0);
    geom.cancel = at(w - pad - ring, y + ((foot - ring) * 0.5).round(), ring, ring);
    geom.bar = at(pad, y + ((foot - r(BAR)) * 0.5).round(), inner - ring - r(12.0), r(BAR).max(2.0));
    let h = y + foot + pad;

    let margin = r(MARGIN);
    let room = RectF::new(room.x + margin, room.y + margin, room.width - margin * 2.0, room.height - margin * 2.0);
    let size = (w, h, h + line * (READ - rows) as f32);
    let right = card.click.0 >= card.words.center_x();
    let click = RectF::new(card.click.0, card.click.1, 1.0, 1.0);
    let hung = [card.words, click].into_iter().find_map(|words| Some((words, place(words, right, size, room, r(TAIL))?)));
    geom.hangs = hung.map(|(words, _)| words);
    let body = hung.map_or_else(
        || {
            let inside = |at: f32, long: f32, start: f32, end: f32| at.min(end - long).max(start).round();
            RectF::new(inside(card.click.0 - w * 0.5, w, room.x, room.right()), inside(card.click.1 - h * 0.5, h, room.y, room.bottom()), w, h)
        },
        |(_, body)| body,
    );
    geom.panel = at(0.0, 0.0, w, h);
    geom.layer = RectF::new(body.x - shadow, body.y - shadow, w + shadow * 2.0, h + shadow * 2.0);
    geom
}

pub(super) fn draw(canvas: &mut Canvas<'_>, pens: &mut Pens<'_>, t: &'static SonariStrings, card: &Card, geom: &Geom, s: f32) {
    let Pens { text, symbols, palette, glass } = pens;
    let r = |v: f32| (v * s).round();
    let (ink, quiet) = (palette.primary, palette.secondary);
    let ring = with_alpha(palette.blue, 0.75);
    let over = |part: Part| card.hover == Some(part) && card.pressed.is_none_or(|held| held == part);
    let held = |part: Part| card.pressed == Some(part) && card.hover == Some(part);
    let lift = |part: Part| if held(part) { 0.14 } else if over(part) { 0.08 } else { 0.0 };

    // ----- The languages -----
    for (part, at, code) in [(Part::From, geom.from, card.from), (Part::Into, geom.into, Some(card.into))] {
        let corner = r(6.0);
        canvas.fill_rounded_rect(at, corner, with_alpha(ink, lift(part)));
        let name = named(t, code);
        let room = at.width - r(INSIDE) * 2.0 - r(ARROWS);
        text.draw_text_in_rect(canvas, &name, RectF::new(at.x + r(INSIDE), at.y, room + 1.0, at.height), FontFace::Semibold, TONGUE.0 * s, quiet);
        symbols.draw(canvas, WebIcon::Choose, (at.right() - r(INSIDE) - 4.0 * s, at.center_y() - s), quiet, s);
        if card.focus == Some(part) {
            canvas.focus_ring(at, corner, ring, s);
        }
    }

    // ----- The words, and what they are in the other -----
    let line = line(s);
    let mut write = |canvas: &mut Canvas<'_>, words: &str, at: RectF, code: Option<&str>, tone: u32| {
        // One that is written from the right begins there.
        let short = if code.is_some_and(tongues::right_to_left) { at.width - text.measure_width(words, FontFace::Regular, LINE.0 * s).ceil() } else { 0.0 };
        let short = short.max(0.0);
        text.draw_text_in_rect(canvas, words, RectF::new(at.x + short, at.y, at.width - short + 1.0, at.height), FontFace::Regular, LINE.0 * s, tone);
    };
    for (n, words) in card.lines.original.iter().enumerate() {
        let at = RectF::new(geom.original.x, geom.original.y + line * n as f32, geom.original.width, line);
        write(canvas, words, at, card.from, ink);
    }
    canvas.fill_rounded_rect(geom.line, 0.0, with_alpha(ink, 0.12));
    if card.read.is_empty() {
        for (n, words) in geom.note.iter().enumerate() {
            write(canvas, words, RectF::new(geom.read.x, geom.read.y + line * n as f32, geom.read.width, line), None, quiet);
        }
    } else {
        let mut inside = canvas.with_clip(ClipRect::from_rect_f(RectF::new(geom.read.x, geom.read.y, geom.panel.right() - geom.read.x, geom.read.height)));
        let scroll = card.scroll.clamp(0.0, geom.most_scroll);
        let first = (scroll / line) as usize;
        for (n, words) in card.lines.read.iter().enumerate().skip(first).take(READ + 1) {
            write(&mut inside, words, RectF::new(geom.read.x, geom.read.y + line * n as f32 - scroll, geom.read.width, line), Some(card.into), ink);
        }
        if geom.most_scroll > 0.0 {
            let whole = RectF::new(geom.panel.x, geom.read.y, geom.panel.width, geom.read.height);
            draw_overlay_scrollbar(&mut inside, whole, scroll, geom.most_scroll, 1.0, false, palette, s);
        }
    }

    // ----- What can be done -----
    for ((part, words, variant), (_, at)) in card.buttons(t).into_iter().zip(&geom.buttons) {
        let look = ButtonLook { hovered: over(part), pressed: held(part), focused: card.focus == Some(part), disabled: !card.answers(part) };
        draw_button(canvas, text, *at, words, variant, look, *glass, palette, s);
    }
    if card.stage == Stage::Working {
        let (radius, thick) = (6.5 * s, 1.8 * s);
        let (x, y) = (geom.bar.x + radius + thick, geom.cancel.center_y());
        super::marks::ring(canvas, x, y, radius, thick, 0.0, 1.0, with_alpha(ink, 0.13));
        super::marks::ring(canvas, x, y, radius, thick, card.arc, card.arc + ARC, quiet);
    }
    if matches!(card.stage, Stage::Fetching(_)) {
        let (bar, half) = (geom.bar, geom.bar.height * 0.5);
        canvas.fill_rounded_rect(bar, half, with_alpha(ink, 0.13));
        let far = (bar.width * card.fill.value.clamp(0.0, 1.0)).max(bar.height);
        canvas.fill_rounded_rect(RectF::new(bar.x, bar.y, far, bar.height), half, palette.blue);
        let (x, y) = (geom.cancel.center_x(), geom.cancel.center_y());
        canvas.fill_circle(x, y, geom.cancel.width * 0.5, with_alpha(ink, lift(Part::Cancel).max(0.06)));
        for way in [-1.0, 1.0] {
            super::marks::stroke(canvas, (x - 3.2 * s, y - 3.2 * way * s), (x + 3.2 * s, y + 3.2 * way * s), 1.4 * s, with_alpha(ink, 0.65));
        }
        if card.focus == Some(Part::Cancel) {
            canvas.focus_ring(geom.cancel, geom.cancel.width * 0.5, ring, s);
        }
    }
}

#[cfg(test)]
#[path = "words_card_tests.rs"]
mod tests;
#[cfg(test)]
pub(super) use tests::every as every_card;
