//! The print sheet, as a Mac has it under Safari's toolbar: the pages on one side, what they are
//! printed with on the other. Where all of it is, and how it is drawn; what is done with it is
//! `print_ui.rs`'s.
//!
//! The measures and the inks are of the panel open on macOS 27, by itself and in Safari 27.2. The words
//! and the signs are Sonari's own.

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::with_alpha;
use mako_ui::geom::RectF;
use mako_ui::text::{FontFace, TextEngine};
use mako_ui::tokens::{ThemeTokens, Typography};
use mako_ui::widgets::scrollbar::{draw_overlay_scrollbar, overlay_scrollbar_offset_at, overlay_scrollbar_thumb};
use mako_ui::widgets::switch::{self, SwitchLook, SwitchMotion, draw_switch};
use mako_ui::widgets::text_field::FieldStyle;
use shell_core::i18n::fill;
use shell_core::sonari::printing::{Pages, Paper, Sides, Which, across};
use shell_core::{GlassProfile, IconBitmap, SonariStrings};

use super::dialog::draw_tick;
use super::marks;
use super::print_choice::{Grip, Part, Section, Sheet};
use super::print_preview::Want;
use super::scene::Scene;

/// The whole of it, and the side with the pages.
const WIDE: f32 = 780.0;
const PAGES_W: f32 = 247.0;
const TALL: f32 = 605.0;
/// As narrow as the choices can be, and the pages beside them.
const CHOICES_LEAST: f32 = 430.0;
const PAGES_LEAST: f32 = 150.0;
const SHEET_LEAST: f32 = 300.0;
const SHORTEST: f32 = 260.0;
/// Clear around it in a small window.
const AROUND: f32 = 12.0;
pub(super) const RADIUS: f32 = crate::mac_menu::SHEET_RADIUS;
/// From the edge of the choices to their boxes, and what the scroller has of those that scroll.
const PAD: f32 = 20.0;
const SCROLLER: f32 = 17.0;
/// From a box's edge to its words and to its controls.
const WORDS: f32 = 11.0;
const ENDS: f32 = 13.0;
/// Where the choices that scroll start, and how much of the foot they leave to the buttons.
const TOP: f32 = 123.0;
const FOOT: f32 = 64.0;
const PITCH: f32 = 43.0;
const LINE: f32 = 16.0;
const SMALL_LINE: f32 = 14.0;
const CONTROL: f32 = 24.0;
const NUMBER_W: f32 = 60.0;
const ARROWS_W: f32 = 20.0;
const DISC: f32 = 20.0;
const MARK: f32 = 16.0;
const SWITCH: (f32, f32) = (36.0, 16.0);
const BOX_ROUND: f32 = 12.0;
const BUTTON_ROUND: f32 = 6.0;
const BUTTON_W: f32 = 70.0;
/// A page of the preview.
const PAGE_X: f32 = 12.0;
const PAGE_GAP: f32 = 10.0;
const PILL: (f32, f32) = (118.0, 30.0);
const PILL_UNDER: f32 = 14.0;
/// The little paper by how it lies, with what is clear after it.
const LEAF: f32 = 20.0;
/// The sign by a printer that is not there.
const WARNING: f32 = 13.0;
/// How near the edge the scrollers are held by.
const GRIP: f32 = 13.0;

/// Something drawn.
#[derive(Clone, Debug, PartialEq)]
enum What {
    Box,
    /// A line between two things, or from edge to edge over what scrolls.
    Line(bool),
    /// Words, of this size, strong or soft.
    Words(String, f32, bool),
    /// What is chosen in a menu, and what there is to know of it; with a sign that it will not do.
    Popup(String, String, bool),
    Number,
    Arrows(bool),
    Radio(bool),
    Check(bool),
    Switch(bool),
    /// A sheet of paper, upright or not.
    Leaf(bool),
    Fold(bool),
    /// A button, with its words or an arrow; in blue.
    Button(String, bool),
    More,
}

#[derive(Clone, Debug)]
struct Item {
    what: What,
    rect: RectF,
    part: Option<Part>,
    /// Where a click is on it.
    hit: RectF,
}

/// A side of paper in the preview, by the pages on it.
#[derive(Clone, Debug)]
pub(super) struct Side {
    pub number: u32,
    pub pages: Vec<u32>,
    /// It goes on paper.
    pub goes: bool,
    /// How many of them are across and down.
    grid: (u8, u8),
    pub rect: RectF,
    pill: RectF,
}

impl Side {
    /// The picture of a page on it.
    fn want(&self, page: u32, grey: bool) -> Want {
        Want { page, wide: (self.rect.width / f32::from(self.grid.0)).ceil() as u32, grey }
    }
}

/// Where all of it is: the panel in the window, the rest from the panel's corner, in pixels.
#[derive(Clone, Debug, Default)]
pub(super) struct Geom {
    pub panel: RectF,
    /// The side with the pages; empty where there is no room for it.
    pub preview: RectF,
    /// What of the choices is seen.
    pub view: RectF,
    fixed: Vec<Item>,
    rows: Vec<Item>,
    pub sides: Vec<Side>,
    pub most_scroll: f32,
    pub most_seen: f32,
    /// How tall it wants to be, in DIPs.
    pub wants: f32,
    word: Option<RectF>,
}

impl Geom {
    /// What is at `(x, y)` of the window.
    pub(super) fn part_at(&self, x: f32, y: f32) -> Option<Part> {
        let (x, y) = (x - self.panel.x, y - self.panel.y);
        let of = |items: &[Item]| items.iter().rev().find(|item| item.part.is_some() && item.hit.contains(x, y)).and_then(|item| item.part);
        if let Some(part) = of(&self.fixed) {
            return Some(part);
        }
        if self.view.contains(x, y) {
            return of(&self.rows);
        }
        let side = self.sides.iter().find(|side| self.preview.contains(x, y) && side.rect.contains(x, y))?;
        Some(part_of(side))
    }

    /// Where `part` is in the window: what a menu of it hangs from.
    pub(super) fn in_window(&self, part: Part) -> Option<RectF> {
        let rect = self.rect_of(part)?;
        Some(RectF { x: rect.x + self.panel.x, y: rect.y + self.panel.y, ..rect })
    }

    fn rect_of(&self, part: Part) -> Option<RectF> {
        let item = self.fixed.iter().chain(&self.rows).find(|item| item.part == Some(part));
        item.map(|item| item.rect).or_else(|| self.sides.iter().find(|side| part_of(side) == part).map(|side| side.rect))
    }

    /// Everything Tab goes through, in order: of a group of round marks only the one that is on.
    pub(super) fn stops(&self, sheet: &Sheet) -> Vec<Part> {
        let at = |items: &[Item]| -> Vec<Part> {
            let on = |item: &&Item| match &item.what {
                What::Radio(on) => *on,
                What::Arrows(_) | What::Words(..) => false,
                _ => true,
            };
            items.iter().filter(on).filter_map(|item| item.part).collect()
        };
        let fixed = at(&self.fixed);
        let (head, foot): (Vec<Part>, Vec<Part>) = fixed.into_iter().partition(|part| matches!(part, Part::Printer | Part::Choices));
        let usable = |part: &Part| match part {
            Part::Print => sheet.can_print(),
            Part::Pdf | Part::PdfMore => sheet.can_save(),
            _ => true,
        };
        let page = self.sides.first().filter(|_| self.preview.width > 0.0).map(part_of);
        head.into_iter().chain(at(&self.rows)).chain(foot.into_iter().filter(usable)).chain(page).collect()
    }

    /// Where the choices and the pages have to be scrolled to for `part` to be seen.
    pub(super) fn scroll_to(&self, part: Part, (scroll, seen): (f32, f32), s: f32) -> (f32, f32) {
        let toward = |from: f32, rect: RectF, view: RectF, most: f32, clear: f32| {
            let over = rect.y - clear - view.y;
            let under = rect.bottom() + clear - view.bottom();
            let by = if over < 0.0 { over } else { under.clamp(0.0, over.max(0.0)) };
            (from + by).clamp(0.0, most)
        };
        if let Some(item) = self.rows.iter().find(|item| item.part == Some(part)) {
            return (toward(scroll, item.rect, self.view, self.most_scroll, 16.0 * s), seen);
        }
        match self.sides.iter().find(|side| part_of(side) == part) {
            Some(side) => (scroll, toward(seen, side.rect, self.preview, self.most_seen, PAGE_GAP * s)),
            None => (scroll, seen),
        }
    }

    fn held(&self, grip: Grip) -> (RectF, f32) {
        match grip {
            Grip::Pages => (self.preview, self.most_seen),
            Grip::Choices => (self.rail(), self.most_scroll),
        }
    }

    /// The choices with the room of their scroller, which is at the edge of the sheet.
    fn rail(&self) -> RectF {
        RectF { width: self.panel.width - self.view.x, ..self.view }
    }

    /// The scroller at `(x, y)` of the window, and how far in its thumb that is.
    pub(super) fn grip_at(&self, x: f32, y: f32, (scroll, seen): (f32, f32), s: f32) -> Option<(Grip, f32)> {
        let (x, y) = (x - self.panel.x, y - self.panel.y);
        [(Grip::Pages, seen), (Grip::Choices, scroll)].into_iter().find_map(|(grip, at)| {
            let (view, most) = self.held(grip);
            let thumb = overlay_scrollbar_thumb(view, at, most, true, s)?;
            let near = view.contains(x, y) && x >= view.right() - GRIP * s;
            near.then(|| (grip, if (thumb.y..thumb.bottom()).contains(&y) { y - thumb.y } else { thumb.height * 0.5 }))
        })
    }

    /// How far it is scrolled with the thumb held at `y` of the window.
    pub(super) fn dragged(&self, (grip, hold): (Grip, f32), y: f32, s: f32) -> f32 {
        let (view, most) = self.held(grip);
        overlay_scrollbar_offset_at(view.height, most, y - self.panel.y - view.y, hold, s)
    }

    pub(super) fn is_over_pages(&self, x: f32, y: f32) -> bool {
        self.preview.contains(x - self.panel.x, y - self.panel.y)
    }

    /// The pictures of the pages in sight, and of those just before and after them.
    pub(super) fn wants_of(&self, grey: bool) -> Vec<Want> {
        let near = self.preview.height * 0.5;
        let seen = |side: &&Side| side.rect.bottom() > self.preview.y - near && side.rect.y < self.preview.bottom() + near;
        let of = |side: &Side| {
            side.pages.iter().map(|page| side.want(*page, grey)).collect::<Vec<_>>()
        };
        self.sides.iter().filter(seen).flat_map(of).collect()
    }
}

fn part_of(side: &Side) -> Part {
    match side.pages.as_slice() {
        [page] if side.number == *page => Part::Page(*page),
        _ => Part::Side(side.number),
    }
}

/// What a paper is called, and its size.
pub(super) fn paper_words(paper: Paper, name: Option<&str>, t: &SonariStrings) -> (String, String) {
    let own = [
        (Paper::A4, t.capture_a4.to_string()),
        (Paper::LETTER, t.capture_letter.to_string()),
        (Paper::LEGAL, t.print_legal.to_string()),
        (Paper::TABLOID, t.print_tabloid.to_string()),
    ];
    let series = [3u8, 5, 6].map(|n| (Paper::a(n), fill(t.print_paper_a, &[&n])));
    let name = name.map(str::to_string).or_else(|| own.into_iter().chain(series).find(|(other, _)| other.is(paper)).map(|(_, name)| name));
    let inches = [Paper::LETTER, Paper::LEGAL, Paper::TABLOID].into_iter().any(|other| other.is(paper));
    let size = if inches {
        let (width, height) = paper.inches();
        let side = |side: f64| ((side * 10.0).round() / 10.0).to_string().replace('.', t.decimal_mark);
        fill(t.print_inches, &[&side(width), &side(height)])
    } else {
        let side = |side: u16| (f32::from(side) / 10.0).round() as u32;
        fill(t.print_mm, &[&side(paper.width), &side(paper.height)])
    };
    (name.unwrap_or_default(), size)
}

pub(super) fn sides_word(sides: Sides, t: &SonariStrings) -> &'static str {
    match sides {
        Sides::One => t.print_sides_no,
        Sides::Book => t.print_sides_book,
        Sides::Notepad => t.print_sides_notepad,
    }
}

pub(super) fn which_word(which: Which, t: &SonariStrings) -> &'static str {
    match which {
        Which::All => t.print_which_all,
        Which::Odd => t.print_which_odd,
        Which::Even => t.print_which_even,
    }
}

pub(super) fn per_sheet_word(pages: u8, t: &SonariStrings) -> String {
    if pages == 1 { t.print_one_per_sheet.to_string() } else { fill(t.print_many_per_sheet, &[&pages]) }
}

/// What the sheet is laid out for.
pub(super) struct Ask<'a> {
    pub sheet: &'a Sheet,
    pub t: &'a SonariStrings,
    /// The size of each page, in any unit; empty until there are any.
    pub sizes: &'a [(f32, f32)],
    /// The window, and where its toolbar ends.
    pub window: (f32, f32),
    pub below: f32,
    pub s: f32,
}

/// Lays things out in DIPs from the panel's corner, and keeps them in pixels.
struct Lay<'a> {
    text: &'a mut TextEngine,
    s: f32,
    /// What everything is moved up by, in pixels.
    up: f32,
    /// The printer is not there.
    warns: bool,
    items: Vec<Item>,
}

impl Lay<'_> {
    fn px(&self, rect: RectF) -> RectF {
        let at = |v: f32| (v * self.s).round();
        let (x, y) = (at(rect.x), at(rect.y));
        RectF::new(x, y - self.up, at(rect.right()) - x, at(rect.bottom()) - y)
    }

    fn put(&mut self, what: What, rect: RectF, part: Option<Part>) {
        self.put_in(what, rect, part, rect);
    }

    fn put_in(&mut self, what: What, rect: RectF, part: Option<Part>, hit: RectF) {
        let (rect, hit) = (self.px(rect), self.px(hit));
        self.items.push(Item { what, rect, part, hit });
    }

    /// How wide `words` are, in DIPs.
    fn wide(&mut self, words: &str, size: f32) -> f32 {
        (self.text.measure_width(words, FontFace::Regular, (size * self.s).round()) / self.s).ceil() + 1.0
    }

    fn line(&mut self, from: f32, to: f32, y: f32) {
        self.rule(from, to, y, false);
    }

    fn rule(&mut self, from: f32, to: f32, y: f32, edge: bool) {
        // One pixel, wherever it falls.
        let rect = self.px(RectF::new(from, y, to - from, 1.0));
        let rect = RectF { height: self.s.floor().max(1.0), ..rect };
        self.items.push(Item { what: What::Line(edge), rect, part: None, hit: rect });
    }

    fn label(&mut self, words: &str, x: f32, middle: f32, most: f32) -> f32 {
        let wide = self.wide(words, Typography::BODY).min(most);
        self.put(What::Words(words.to_string(), Typography::BODY, true), RectF::new(x, middle - LINE * 0.5, wide, LINE), None);
        wide
    }

    fn small(&mut self, words: &str, x: f32, y: f32, most: f32) {
        self.put(What::Words(words.to_string(), Typography::FOOTNOTE, false), RectF::new(x, y, most.max(0.0), SMALL_LINE), None);
    }

    /// A label and what is chosen in its menu, which ends at `right`.
    fn popup(&mut self, label: &str, (value, note): (&str, &str), part: Part, (x, right, middle): (f32, f32, f32)) {
        let of = self.label(label, x, middle, (right - x) * 0.55);
        // Only of a printer is there anything to warn of.
        let warns = part == Part::Printer && self.warns;
        let sign = if warns { WARNING + 5.0 } else { 0.0 };
        let room = right - 37.0 - (x + of + 16.0) - sign;
        let note_w = if note.is_empty() { 0.0 } else { self.wide(note, Typography::FOOTNOTE) + 7.0 };
        let value_w = self.wide(value, Typography::BODY);
        // What is to know of it goes first where there is no room.
        let (note, note_w) = if value_w + note_w > room { ("", 0.0) } else { (note, note_w) };
        let wide = (value_w + note_w).min(room).max(0.0) + sign + 37.0 + 8.0;
        self.put(What::Popup(value.to_string(), note.to_string(), warns), RectF::new(right - wide, middle - CONTROL * 0.5, wide, CONTROL), Some(part));
    }

    /// A number between `x` and its arrows, which end at `right`.
    fn number(&mut self, part: Part, x: f32, right: f32, middle: f32) {
        self.put(What::Number, RectF::new(x, middle - CONTROL * 0.5, NUMBER_W, CONTROL), Some(part));
        for up in [true, false] {
            let top = if up { middle - CONTROL * 0.5 } else { middle };
            self.put(What::Arrows(up), RectF::new(right - ARROWS_W, top, ARROWS_W, CONTROL * 0.5), Some(Part::Arrow(part == Part::Copies, up)));
        }
    }

    /// A round or a square mark with its words, which end before `most`.
    fn mark(&mut self, what: What, words: &str, part: Part, (x, middle): (f32, f32), most: f32) -> f32 {
        let wide = self.wide(words, Typography::BODY).min((most - x - MARK - 4.0).max(0.0));
        let hit = RectF::new(x - 2.0, middle - 10.0, MARK + 8.0 + wide, 20.0);
        self.put_in(what, RectF::new(x, middle - MARK * 0.5, MARK, MARK), Some(part), hit);
        self.put(What::Words(words.to_string(), Typography::BODY, true), RectF::new(x + MARK + 6.0, middle - LINE * 0.5, wide, LINE), None);
        x + MARK + 6.0 + wide
    }
}

/// How wide the sheet is and the pages in it, in DIPs, in a window so wide.
fn widths(window: f32) -> (f32, f32) {
    let wide = WIDE.min(window - AROUND * 2.0).max(SHEET_LEAST);
    let pages = (wide - CHOICES_LEAST).min(PAGES_W);
    if pages < PAGES_LEAST { (wide.min(WIDE - PAGES_W), 0.0) } else { (wide, pages) }
}

pub(super) fn geometry(text: &mut TextEngine, ask: &Ask<'_>) -> Geom {
    let (sheet, t, s) = (ask.sheet, ask.t, ask.s);
    let (wide, pages_w) = widths(ask.window.0 / s);
    let room = ((ask.window.1 - ask.below) / s - AROUND).max(SHORTEST);
    let warns = sheet.printers.is_some() && sheet.printer.as_ref().is_none_or(|name| sheet.printers.iter().flatten().any(|printer| printer.name == *name && printer.offline));
    let mut lay = Lay { text, s, up: 0.0, warns, items: Vec::new() };
    let left = pages_w + PAD;
    // What is chosen first, in a box that stays.
    let right = wide - PAD;
    lay.put(What::Box, RectF::new(left, 20.0, right - left, 91.0), None);
    let in_box = |right: f32, middle: f32| (left + WORDS, right - ENDS, middle);
    let printer = match (&sheet.printers, &sheet.printer) {
        (None, _) => t.print_looking.to_string(),
        (Some(_), None) => t.print_no_printer.to_string(),
        (Some(list), Some(name)) => {
            let offline = list.iter().any(|printer| printer.name == *name && printer.offline);
            if offline { fill(t.print_offline, &[name]) } else { name.clone() }
        }
    };
    lay.popup(t.print_printer, (&printer, ""), Part::Printer, in_box(right, 44.0));
    lay.line(left + ENDS, right - ENDS, 64.0);
    lay.popup(t.print_choices, (if sheet.as_last { t.print_last } else { t.print_usual }, ""), Part::Choices, in_box(right, 87.0));
    let fixed = std::mem::take(&mut lay.items);

    // The others, which scroll under it.
    lay.up = sheet.scroll.round();
    let right = right - SCROLLER;
    let end = right - ENDS;
    let x = left + WORDS;
    let box_at = lay.items.len();
    lay.label(t.print_copies, x, 147.0, end - 100.0 - x);
    lay.number(Part::Copies, end - 88.0, end, 147.0);
    lay.line(left + ENDS, end, 167.0);
    lay.label(t.print_pages, x, 187.0, end - x);
    let mark = left + ENDS;
    lay.mark(What::Radio(sheet.pages == Pages::All), t.print_all, Part::All, (mark, 211.0), end);
    let ranged = matches!(sheet.pages, Pages::Range(..));
    let after = lay.mark(What::Radio(ranged), t.print_from, Part::Range, (mark, 239.0), end - NUMBER_W * 2.0 - 40.0) + 8.0;
    lay.put(What::Number, RectF::new(after, 227.0, NUMBER_W, CONTROL), Some(Part::From));
    let to_w = lay.label(t.print_to, after + NUMBER_W + 7.0, 239.0, 40.0);
    lay.put(What::Number, RectF::new(after + NUMBER_W + 14.0 + to_w, 227.0, NUMBER_W, CONTROL), Some(Part::To));
    lay.mark(What::Radio(matches!(sheet.pages, Pages::Marked(_))), t.print_marked, Part::Marked, (mark, 267.0), end);
    lay.small(t.print_marked_how, mark + MARK + 6.0, 277.0, end - mark - MARK - 6.0);
    let mut y = 300.0;
    lay.line(left + ENDS, end, y);
    // Each of these is a row with a line under it.
    let row = |y: &mut f32| {
        let middle = *y + 23.0;
        *y += PITCH;
        middle
    };
    if sheet.has_colour() {
        let middle = row(&mut y);
        lay.label(t.print_color, x, middle, end - 50.0 - x);
        let track = RectF::new(end - SWITCH.0, middle - SWITCH.1 * 0.5, SWITCH.0, SWITCH.1);
        lay.put(What::Switch(sheet.in_colour()), track, Some(Part::Colour));
        lay.line(left + ENDS, end, y);
    }
    if sheet.has_sides() {
        let middle = row(&mut y);
        lay.popup(t.print_sides, (sides_word(sheet.on_sides(), t), ""), Part::Sides, (x, end, middle));
        lay.line(left + ENDS, end, y);
    }
    let middle = row(&mut y);
    let paper = sheet.on_paper();
    let papers = sheet.papers();
    let name = papers.iter().find(|(other, _)| *other == paper).and_then(|(_, name)| name.as_deref());
    let (name, size) = paper_words(paper, name, t);
    lay.popup(t.print_paper, (&name, &size), Part::Paper, (x, end, middle));
    lay.line(left + ENDS, end, y);
    let mut middle = row(&mut y);
    let label_w = lay.label(t.print_orientation, x, middle, end - x);
    let wides = [t.print_landscape, t.print_portrait].map(|words| lay.wide(words, Typography::BODY));
    let (marks_w, leaves_w) = (wides[0] + wides[1] + (MARK + 6.0) * 2.0 + 8.0, LEAF * 2.0);
    // With no room beside its name they go under it, and without the little papers if it has to be.
    if label_w + 12.0 + marks_w + leaves_w > end - x {
        middle += LINE + 6.0;
        y += LINE + 6.0;
    }
    let leaf = if marks_w + leaves_w > end - x { 0.0 } else { LEAF };
    // From its end back: the words, the little paper, the round mark.
    let mut at = end;
    for (part, words, landscape, wide) in [(Part::Sideways, t.print_landscape, true, wides[0]), (Part::Upright, t.print_portrait, false, wides[1])] {
        let from = at - wide - leaf - MARK - 6.0;
        lay.put(What::Words(words.to_string(), Typography::BODY, true), RectF::new(at - wide, middle - LINE * 0.5, wide, LINE), None);
        if leaf > 0.0 {
            lay.put(What::Leaf(landscape), RectF::new(at - wide - leaf, middle - 8.0, 16.0, 16.0), None);
        }
        let hit = RectF::new(from - 2.0, middle - 10.0, at - from + 4.0, 20.0);
        lay.put_in(What::Radio(sheet.is_landscape() == landscape), RectF::new(from, middle - MARK * 0.5, MARK, MARK), Some(part), hit);
        at = from - 8.0;
    }
    lay.line(left + ENDS, end, y);
    let middle = row(&mut y);
    lay.label(t.print_scale, x, middle, end - 100.0 - x);
    lay.number(Part::Scale, end - 84.0, end, middle);
    y += 4.0;
    let rect = lay.px(RectF::new(left, TOP, right - left, y - TOP));
    lay.items.insert(box_at, Item { what: What::Box, rect, part: None, hit: rect });

    for (section, title, sum) in [
        (Section::Page, t.print_of_page, String::new()),
        (Section::Layout, t.print_layout, per_sheet_word(sheet.per_sheet, t)),
        (Section::Sheets, t.print_sheets, which_word(sheet.which, t).to_string()),
    ] {
        y += 16.0;
        let open = sheet.open[section as usize];
        let title_w = lay.wide(title, Typography::BODY);
        lay.put_in(What::Fold(open), RectF::new(left + 4.0, y + 5.5, 13.0, 13.0), Some(Part::Fold(section)), RectF::new(left, y, title_w + 26.0, 24.0));
        lay.label(title, left + 18.0, y + 12.0, right - left - 18.0);
        if !open {
            lay.small(&sum, left + 18.0, y + 24.0, right - left - 18.0);
            y += if sum.is_empty() { 22.0 } else { 38.0 };
            continue;
        }
        let (from, top) = (left + 12.0, y + 27.0);
        let (x, at) = (from + WORDS, lay.items.len());
        let mut foot = top;
        match section {
            Section::Page => {
                // As far in as the longer of the two lets them be.
                let most = [t.print_backgrounds, t.print_headers].map(|words| lay.wide(words, Typography::BODY)).into_iter().fold(0.0, f32::max) + MARK + 6.0;
                let x = (from + 144.0).min(end - most).max(x);
                lay.mark(What::Check(sheet.backgrounds), t.print_backgrounds, Part::Backgrounds, (x, top + 37.0), end);
                lay.mark(What::Check(sheet.headers), t.print_headers, Part::Headers, (x, top + 57.0), end);
                foot += 90.0;
            }
            Section::Layout => {
                lay.popup(t.print_per_sheet, (&sheet.per_sheet.to_string(), ""), Part::PerSheet, (x, end, top + 22.0));
                foot += 44.0;
            }
            Section::Sheets => {
                lay.label(t.print_collate, x, top + 22.0, end - 50.0 - x);
                lay.put(What::Switch(sheet.collate), RectF::new(end - SWITCH.0, top + 22.0 - SWITCH.1 * 0.5, SWITCH.0, SWITCH.1), Some(Part::Collate));
                lay.line(from + ENDS, end, top + 43.0);
                lay.popup(t.print_which, (which_word(sheet.which, t), ""), Part::Which, (x, end, top + 65.0));
                foot += 87.0;
            }
        }
        let rect = lay.px(RectF::new(from, top, right - from, foot - top));
        lay.items.insert(at, Item { what: What::Box, rect, part: None, hit: rect });
        y = foot;
    }
    let all = y + 20.0;
    let rows = std::mem::take(&mut lay.items);

    // As tall as a Mac's is, or as what the user opened needs.
    let usual = sheet.open == [true, false, false];
    let wants = if usual { TALL } else { (all + FOOT).max(TALL) }.min(room);
    let tall = if sheet.tall > 0.0 { sheet.tall.min(room) } else { wants };
    let panel = RectF::new(((ask.window.0 - wide * s) * 0.5).round(), ask.below.round(), (wide * s).round(), (tall * s).round());
    lay.up = 0.0;
    lay.items = fixed;
    let foot = tall - FOOT;
    let view = lay.px(RectF::new(left, TOP, right - left, (foot - TOP).max(0.0)));
    lay.rule(left, wide, foot, true);
    if sheet.scroll > 0.5 {
        lay.rule(left, wide, TOP, true);
    }
    let middle = tall - FOOT * 0.5;
    let button = |words: &str, lay: &mut Lay<'_>| (lay.wide(words, Typography::BODY) + 26.0).max(BUTTON_W);
    let edge = wide - PAD;
    let print_w = button(t.bar_print, &mut lay);
    let cancel_w = button(t.ask_cancel, &mut lay);
    lay.put(What::Button(t.capture_pdf.to_string(), false), RectF::new(left, middle - 12.0, 48.0, CONTROL), Some(Part::Pdf));
    lay.put(What::More, RectF::new(left + 48.0, middle - 12.0, 18.0, CONTROL), Some(Part::PdfMore));
    lay.put(What::Button(t.ask_cancel.to_string(), false), RectF::new(edge - print_w - 12.0 - cancel_w, middle - 12.0, cancel_w, CONTROL), Some(Part::Cancel));
    lay.put(What::Button(t.bar_print.to_string(), true), RectF::new(edge - print_w, middle - 12.0, print_w, CONTROL), Some(Part::Print));
    let word = RectF::new(left + 78.0, middle - 15.0, edge - print_w - cancel_w - 24.0 - left - 78.0, 30.0);
    let word = (word.width > 60.0).then(|| lay.px(word));
    let most_scroll = ((all - foot) * s).round().max(0.0);
    let mut geom = Geom { panel, view, rows, most_scroll, wants, word, ..Geom::default() };
    if pages_w > 0.0 {
        geom.preview = lay.px(RectF::new(0.0, 0.0, pages_w, tall));
        lay_pages(&mut lay, &mut geom, ask, pages_w);
    }
    geom.fixed = lay.items;
    geom
}

/// Puts the sides of paper one under the other.
fn lay_pages(lay: &mut Lay<'_>, geom: &mut Geom, ask: &Ask<'_>, pages_w: f32) {
    let (sheet, t, s) = (ask.sheet, ask.t, ask.s);
    let wide = pages_w - PAGE_X * 2.0;
    let made = sheet.sides_made();
    // One page on a side is there even if it does not go; with more, only what goes has a side.
    let sides: Vec<(Vec<u32>, bool)> = if sheet.per_sheet == 1 {
        (1..=ask.sizes.len() as u32).map(|n| (vec![n], made.iter().any(|side| side.contains(&n)))).collect()
    } else {
        made.into_iter().map(|side| (side, true)).collect()
    };
    let count = sides.len();
    let mut y = PAGE_GAP;
    for (n, (pages, goes)) in sides.into_iter().enumerate() {
        let number = n as u32 + 1;
        let (width, height) = pages.first().and_then(|page| ask.sizes.get(*page as usize - 1)).copied().unwrap_or((210.0, 297.0));
        let (columns, lines, turned) = across(sheet.per_sheet, width > height);
        let (long, short) = (width.max(height), width.min(height));
        let tall = wide * if turned { short / long } else { long / short };
        // A page is upright or not by itself, whatever the paper of the others.
        let tall = if sheet.per_sheet == 1 { wide * height / width } else { tall };
        let rect = lay.px(RectF::new(PAGE_X, y, wide, tall));
        let rect = RectF { y: rect.y - sheet.seen.round(), ..rect };
        let pill = if count > 1 {
            let words = fill(if sheet.per_sheet == 1 { t.print_page_of } else { t.print_side_of }, &[&number, &count]);
            let pill_w = (lay.wide(&words, Typography::BODY) + 46.0).clamp(PILL.0.min(wide), wide);
            let pill = lay.px(RectF::new(PAGE_X + (wide - pill_w) * 0.5, y + tall - PILL_UNDER - PILL.1, pill_w, PILL.1));
            RectF { y: pill.y - sheet.seen.round(), ..pill }
        } else {
            RectF::default()
        };
        geom.sides.push(Side { number, pages, goes, grid: (columns, lines), rect, pill });
        y += tall + PAGE_GAP;
    }
    geom.most_seen = (y * s - geom.preview.height).round().max(0.0);
}

/// What it is drawn with.
pub(super) struct Look<'a> {
    pub sheet: &'a Sheet,
    pub t: &'a SonariStrings,
    pub palette: &'a ThemeTokens,
    pub glass: GlassProfile,
    /// The ring of what the keys are on is seen.
    pub by_keys: bool,
    /// The switch that moves, and where it is.
    pub knob: Option<SwitchMotion<Part>>,
    pub s: f32,
}

/// A triangle with a mark in it, as large as `rect`.
fn draw_warning(canvas: &mut Canvas<'_>, rect: RectF, ink: u32, mark: u32) {
    let side = rect.width;
    let round = side * 0.11;
    let (cx, foot) = (rect.center_x(), rect.bottom() - side * 0.07 - round);
    // Each side by how far it is from a point, the corners rounded by what they are drawn in by.
    let (wide, tall) = (side * 0.5 - round, side * 0.86 - round * 2.0);
    let long = wide.hypot(tall);
    canvas.fill_sdf(rect, ink, |x, y| {
        let slope = ((x - cx).abs() * tall + (foot - y - tall) * wide) / long;
        slope.max(y - foot) - round
    });
    let thick = side * 0.12;
    marks::stroke(canvas, (cx, rect.y + side * 0.38), (cx, rect.y + side * 0.60), thick, mark);
    canvas.fill_circle(cx, rect.y + side * 0.76, thick * 0.55, mark);
}

/// The sheet's own colours, light and dark.
struct Inks {
    ground: u32,
    beside: u32,
    fill: u32,
    edge: u32,
    line: u32,
    pocket: u32,
    well: u32,
    well_edge: u32,
    button: u32,
    button_off: u32,
    strong: u32,
    soft: u32,
    off: u32,
}

impl Inks {
    fn of(dark: bool) -> Self {
        let ink = |alpha: f32| with_alpha(if dark { 0xFFFF_FFFF } else { 0xFF00_0000 }, alpha);
        Self {
            ground: if dark { 0xFF1D_1D1D } else { 0xFFFF_FFFF },
            beside: if dark { 0xFF24_2424 } else { 0xFFF8_F8F8 },
            fill: ink(0.03),
            edge: ink(if dark { 0.05 } else { 0.03 }),
            line: ink(if dark { 0.12 } else { 0.10 }),
            pocket: ink(if dark { 0.12 } else { 0.15 }),
            well: if dark { 0xFF18_1818 } else { 0xFFFE_FEFE },
            well_edge: if dark { 0xFF2D_2D2D } else { 0xFFE5_E5E5 },
            button: ink(0.08),
            button_off: ink(0.04),
            strong: ink(0.85),
            soft: ink(0.55),
            off: ink(0.30),
        }
    }
}

/// Where the pages' pictures come from.
type Pictures<'a> = dyn Fn(Want) -> Option<&'a IconBitmap> + 'a;

impl Scene {
    pub(super) fn draw_print(&mut self, canvas: &mut Canvas<'_>, geom: &Geom, look: &Look<'_>, picture: &Pictures<'_>) {
        let (s, sheet) = (look.s, look.sheet);
        let inks = Inks::of(look.palette.dark);
        let whole = RectF::new(0.0, 0.0, geom.panel.width, geom.panel.height);
        canvas.fill_rect(whole, inks.ground);
        if geom.preview.width > 0.0 {
            canvas.fill_rect(geom.preview, inks.beside);
            let mut inside = canvas.with_clip(ClipRect::from_rect_f(geom.preview));
            self.draw_print_pages(&mut inside, geom, look, picture);
            let held = sheet.grip.is_some_and(|(grip, _)| grip == Grip::Pages);
            draw_overlay_scrollbar(&mut inside, geom.preview, sheet.seen, geom.most_seen, 1.0, held, look.palette, s);
        }
        {
            let mut inside = canvas.with_clip(ClipRect::from_rect_f(RectF { x: geom.view.x - 4.0 * s, width: geom.view.width + 8.0 * s, ..geom.view }));
            for item in geom.rows.iter().filter(|item| item.rect.bottom() >= geom.view.y && item.rect.y <= geom.view.bottom()) {
                self.draw_print_item(&mut inside, item, look, &inks);
            }
        }
        let held = sheet.grip.is_some_and(|(grip, _)| grip == Grip::Choices);
        draw_overlay_scrollbar(canvas, geom.rail(), sheet.scroll, geom.most_scroll, 1.0, held, look.palette, s);
        for item in &geom.fixed {
            self.draw_print_item(canvas, item, look, &inks);
        }
        if let (Some(at), Some(word)) = (geom.word, sheet.word(look.t)) {
            let small = (Typography::FOOTNOTE * s).round();
            let (first, second) = self.text.two_lines(&word, FontFace::Regular, small, at.width);
            let ink = if sheet.is_alarming() { inks.strong } else { inks.soft };
            let half = (at.height * 0.5).round();
            let lines: &[String] = if second.is_empty() { &[first] } else { &[first, second] };
            let top = at.y + (at.height - half * lines.len() as f32) * 0.5;
            for (n, words) in lines.iter().enumerate() {
                self.text.draw_text_in_rect(canvas, words, RectF::new(at.x, top + half * n as f32, at.width, half), FontFace::Regular, small, ink);
            }
        }
        canvas.round_corners(whole, RADIUS * s, 0);
    }

    fn draw_print_pages(&mut self, canvas: &mut Canvas<'_>, geom: &Geom, look: &Look<'_>, picture: &Pictures<'_>) {
        let (s, sheet, t) = (look.s, look.sheet, look.t);
        let body = (Typography::BODY * s).round();
        let grey = !sheet.in_colour();
        let inks = Inks::of(look.palette.dark);
        if geom.sides.is_empty() {
            let said = if sheet.broken || sheet.count > 0 { "" } else { t.print_making };
            let at = RectF { x: geom.preview.x + 8.0 * s, width: geom.preview.width - 16.0 * s, ..geom.preview };
            self.text.draw_text_two_lines_centered(canvas, said, at, FontFace::Regular, body, inks.soft, None);
            return;
        }
        let count = geom.sides.len();
        for side in geom.sides.iter().filter(|side| side.rect.bottom() > geom.preview.y - 8.0 * s && side.rect.y < geom.preview.bottom()) {
            let rect = side.rect;
            canvas.drop_shadow(rect, 0.0, 4.0 * s, 2.0 * s, with_alpha(0xFF00_0000, 0.10));
            canvas.fill_rect(rect, 0xFFFF_FFFF);
            let (columns, lines) = side.grid;
            let (cell_w, cell_h) = (rect.width / f32::from(columns), rect.height / f32::from(lines));
            for (n, page) in side.pages.iter().enumerate() {
                let (column, line) = (n % usize::from(columns), n / usize::from(columns));
                let cell = RectF::new(rect.x + cell_w * column as f32, rect.y + cell_h * line as f32, cell_w, cell_h);
                let Some(drawn) = picture(side.want(*page, grey)) else {
                    continue;
                };
                let fit = (cell.width / drawn.width as f32).min(cell.height / drawn.height as f32);
                let (w, h) = ((drawn.width as f32 * fit).round(), (drawn.height as f32 * fit).round());
                canvas.blit_bitmap(drawn, RectF::new((cell.center_x() - w * 0.5).round(), (cell.center_y() - h * 0.5).round(), w, h), 1.0);
            }
            if !side.goes {
                canvas.fill_rect(rect, with_alpha(0xFF8E_8E93, 0.45));
            }
            if side.pill.width > 0.0 {
                let pill = side.pill;
                canvas.fill_rounded_rect(pill, pill.height * 0.5, 0xFFE9_E9E9);
                let (r, cx) = (7.5 * s, pill.x + 15.5 * s);
                if side.goes {
                    canvas.fill_circle(cx, pill.center_y(), r, look.palette.blue);
                    draw_tick(canvas, RectF::new(cx - r, pill.center_y() - r, r * 2.0, r * 2.0), 0xFFFF_FFFF, s * 0.8);
                } else {
                    canvas.fill_circle(cx, pill.center_y(), r, with_alpha(0xFF00_0000, 0.16));
                }
                let words = fill(if sheet.per_sheet == 1 { t.print_page_of } else { t.print_side_of }, &[&side.number, &count]);
                let at = RectF::new(pill.x + 29.0 * s, pill.y, pill.width - 36.0 * s, pill.height);
                self.text.draw_text_in_rect(canvas, &words, at, FontFace::Regular, body, with_alpha(0xFF00_0000, 0.85));
            }
            if look.by_keys && sheet.focus == Some(part_of(side)) {
                canvas.focus_ring(rect, 1.0, with_alpha(look.palette.blue, 0.75), s);
            }
        }
    }

    fn draw_print_item(&mut self, canvas: &mut Canvas<'_>, item: &Item, look: &Look<'_>, inks: &Inks) {
        let (s, sheet, palette) = (look.s, look.sheet, look.palette);
        let rect = item.rect;
        let body = (Typography::BODY * s).round();
        let held = item.part.is_some() && sheet.pressed == item.part && sheet.lit == item.part;
        let over = item.part.is_some() && sheet.lit == item.part && sheet.pressed.is_none();
        let darker = with_alpha(if palette.dark { 0xFFFF_FFFF } else { 0xFF00_0000 }, if held { 0.10 } else if over { 0.04 } else { 0.0 });
        let off = match item.part {
            Some(Part::Print) => !sheet.can_print(),
            Some(Part::Pdf | Part::PdfMore) => !sheet.can_save(),
            _ => false,
        };
        let round = (BUTTON_ROUND * s).round();
        let mut ring = (rect, round);
        match &item.what {
            What::Box => {
                let hair = s.floor().max(1.0);
                canvas.fill_rounded_rect(rect, BOX_ROUND * s, inks.edge);
                let inner = RectF::new(rect.x + hair, rect.y + hair, rect.width - hair * 2.0, rect.height - hair * 2.0);
                canvas.fill_rounded_rect(inner, BOX_ROUND * s - hair, inks.ground);
                canvas.fill_rounded_rect(inner, BOX_ROUND * s - hair, inks.fill);
            }
            What::Line(edge) => canvas.fill_rect(rect, if *edge { inks.pocket } else { inks.line }),
            What::Words(words, size, strong) => {
                self.text.draw_text_in_rect(canvas, words, rect, FontFace::Regular, (size * s).round(), if *strong { inks.strong } else { inks.soft });
            }
            What::Popup(value, note, warns) => {
                let disc = RectF::new(rect.right() - (DISC + 3.0) * s, rect.center_y() - DISC * 0.5 * s, DISC * s, DISC * s);
                canvas.fill_rounded_rect(disc, disc.height * 0.5, inks.button);
                canvas.fill_rounded_rect(disc, disc.height * 0.5, darker);
                let (cx, cy, arm) = (disc.center_x(), disc.center_y(), 2.6 * s);
                for way in [-1.0, 1.0] {
                    marks::stroke(canvas, (cx - arm, cy + way * 2.3 * s), (cx, cy + way * 4.9 * s), 1.4 * s, inks.strong);
                    marks::stroke(canvas, (cx, cy + way * 4.9 * s), (cx + arm, cy + way * 2.3 * s), 1.4 * s, inks.strong);
                }
                let end = disc.x - 14.0 * s;
                let small = (Typography::FOOTNOTE * s).round();
                let note_w = if note.is_empty() { 0.0 } else { self.text.measure_width(note, FontFace::Regular, small).ceil() };
                if note_w > 0.0 {
                    self.text.draw_text_in_rect(canvas, note, RectF::new(end - note_w, rect.y + s.round(), note_w + 2.0, rect.height), FontFace::Regular, small, inks.soft);
                }
                let end = if note_w > 0.0 { end - note_w - (7.0 * s).round() } else { end };
                let clear = if *warns { WARNING + 13.0 } else { 8.0 };
                let room = end - rect.x - clear * s;
                let value = self.text.ellipsize(value, FontFace::Regular, body, room + 1.0);
                let wide = self.text.measure_width(&value, FontFace::Regular, body).ceil();
                self.text.draw_text_in_rect(canvas, &value, RectF::new(end - wide, rect.y, wide + 2.0, rect.height), FontFace::Regular, body, inks.strong);
                if *warns {
                    let side = WARNING * s;
                    draw_warning(canvas, RectF::new((end - wide - side - 5.0 * s).round(), (rect.center_y() - side * 0.5).round(), side, side), inks.strong, inks.ground);
                }
            }
            What::Number => self.draw_number(canvas, item, look, inks),
            What::Arrows(up) => {
                // The two are one button: the upper has its ground, before either has its sign.
                if *up {
                    canvas.fill_rounded_rect(RectF { height: rect.height * 2.0, ..rect }, round, inks.button);
                }
                if held || over {
                    let mut half = canvas.with_clip(ClipRect::from_rect_f(rect));
                    let both = if *up { RectF { height: rect.height * 2.0, ..rect } } else { RectF { y: rect.y - rect.height, height: rect.height * 2.0, ..rect } };
                    half.fill_rounded_rect(both, round, darker);
                }
                let (cx, cy, arm, way) = (rect.center_x(), rect.center_y(), 4.0 * s, if *up { -1.0 } else { 1.0 });
                marks::stroke(canvas, (cx - arm, cy - way * 2.0 * s), (cx, cy + way * 2.0 * s), 1.5 * s, inks.strong);
                marks::stroke(canvas, (cx, cy + way * 2.0 * s), (cx + arm, cy - way * 2.0 * s), 1.5 * s, inks.strong);
            }
            What::Radio(on) | What::Check(on) => {
                let is_round = matches!(item.what, What::Radio(_));
                let radius = if is_round { rect.height * 0.5 } else { 4.5 * s };
                canvas.fill_rounded_rect(rect, radius, if *on { palette.blue } else { with_alpha(inks.strong | 0xFF00_0000, 0.16) });
                canvas.fill_rounded_rect(rect, radius, darker);
                if *on && is_round {
                    canvas.fill_circle(rect.center_x(), rect.center_y(), 3.0 * s, 0xFFFF_FFFF);
                } else if *on {
                    draw_tick(canvas, rect, 0xFFFF_FFFF, s);
                }
                ring.1 = radius;
            }
            What::Switch(on) => {
                // The browser's own switch, as small as this one is.
                let small = s * SWITCH.1 / switch::TRACK_HEIGHT;
                let track = RectF::new(rect.right() - switch::TRACK_WIDTH * small, rect.y, switch::TRACK_WIDTH * small, rect.height);
                let rest = SwitchLook { position: f32::from(u8::from(*on)), ..SwitchLook::default() };
                let moves = look.knob.filter(|knob| Some(knob.control) == item.part).map_or(rest, |knob| SwitchLook { position: knob.position, morph: knob.morph, stretch: knob.stretch, ..rest });
                draw_switch(canvas, track, SwitchLook { hovered: over, ..moves }, look.glass, palette, small);
                ring = (track, track.height * 0.5);
            }
            What::Leaf(landscape) => {
                let (w, h) = if *landscape { (13.0, 9.5) } else { (9.5, 13.0) };
                let leaf = RectF::new(rect.center_x() - w * 0.5 * s, rect.center_y() - h * 0.5 * s, w * s, h * s);
                let line = 1.1 * s;
                canvas.fill_rounded_rect(leaf, 2.0 * s, inks.strong);
                let inner = RectF::new(leaf.x + line, leaf.y + line, leaf.width - line * 2.0, leaf.height - line * 2.0);
                canvas.fill_rounded_rect(inner, 1.2 * s, inks.ground);
                // Two lines of what is written on it.
                for (n, long) in [(0.0f32, 0.62), (1.0, 0.42)] {
                    let y = leaf.y + leaf.height * 0.34 + n * 2.6 * s;
                    marks::stroke(canvas, (leaf.x + 2.6 * s, y), (leaf.x + 2.6 * s + (leaf.width - 5.2 * s) * long / 0.62, y), 1.0 * s, inks.strong);
                }
            }
            What::Fold(open) => {
                let (cx, cy, arm) = (rect.center_x(), rect.center_y(), 3.4 * s);
                let tips = if *open { [(-arm, -arm * 0.5), (0.0, arm * 0.5), (arm, -arm * 0.5)] } else { [(-arm * 0.5, -arm), (arm * 0.5, 0.0), (-arm * 0.5, arm)] };
                let ink = if held || over { inks.strong } else { inks.soft };
                marks::stroke(canvas, (cx + tips[0].0, cy + tips[0].1), (cx + tips[1].0, cy + tips[1].1), 1.5 * s, ink);
                marks::stroke(canvas, (cx + tips[1].0, cy + tips[1].1), (cx + tips[2].0, cy + tips[2].1), 1.5 * s, ink);
            }
            What::Button(words, main) => {
                let split = item.part == Some(Part::Pdf);
                // The button for the PDF goes on under the arrow beside it.
                let ground = if split { RectF { width: rect.width + 18.0 * s, ..rect } } else { rect };
                let blue = *main && !off;
                canvas.fill_rounded_rect(ground, round, if off { inks.button_off } else if blue { super::customize_sheet::done_of(palette) } else { inks.button });
                if !off {
                    let mut part = canvas.with_clip(ClipRect::from_rect_f(rect));
                    part.fill_rounded_rect(ground, round, if blue && held { with_alpha(0xFF00_0000, 0.12) } else if blue { 0 } else { darker });
                }
                let ink = if off { inks.off } else if blue { 0xFFFF_FFFF } else { inks.strong };
                self.text.draw_text_centered(canvas, words, rect, FontFace::Regular, body, ink);
            }
            What::More => {
                let ink = if off { inks.off } else { inks.strong };
                if !off {
                    let mut part = canvas.with_clip(ClipRect::from_rect_f(rect));
                    part.fill_rounded_rect(RectF { x: rect.x - 48.0 * s, width: rect.width + 48.0 * s, ..rect }, round, darker);
                }
                let hair = s.floor().max(1.0);
                canvas.fill_rect(RectF::new(rect.x, rect.y + (4.0 * s).round(), hair, rect.height - (8.0 * s).round()), inks.line);
                let (cx, cy, arm) = (rect.center_x(), rect.center_y(), 3.4 * s);
                marks::stroke(canvas, (cx - arm, cy - arm * 0.5), (cx, cy + arm * 0.5), 1.4 * s, ink);
                marks::stroke(canvas, (cx, cy + arm * 0.5), (cx + arm, cy - arm * 0.5), 1.4 * s, ink);
            }
        }
        if look.by_keys && item.part.is_some() && sheet.focus == item.part && !matches!(item.what, What::Number) {
            canvas.focus_ring(ring.0, ring.1, with_alpha(palette.blue, 0.75), s);
        }
    }

    /// A field with a number, which ends where the field does.
    fn draw_number(&mut self, canvas: &mut Canvas<'_>, item: &Item, look: &Look<'_>, inks: &Inks) {
        let (s, sheet, palette, rect) = (look.s, look.sheet, look.palette, item.rect);
        let field = match item.part {
            Some(Part::Copies) => &sheet.fields.copies,
            Some(Part::From) => &sheet.fields.from,
            Some(Part::To) => &sheet.fields.to,
            _ => &sheet.fields.scale,
        };
        let round = (BUTTON_ROUND * s).round();
        let hair = s.floor().max(1.0);
        canvas.fill_rounded_rect(rect, round, inks.well_edge);
        canvas.fill_rounded_rect(RectF::new(rect.x + hair, rect.y + hair, rect.width - hair * 2.0, rect.height - hair * 2.0), round - hair, inks.well);
        let focused = sheet.focus == item.part;
        if focused {
            canvas.focus_ring(rect, round, with_alpha(palette.blue, 0.75), s);
        }
        // One of the two of a range says nothing while all of the pages go.
        let idle = matches!(item.part, Some(Part::From | Part::To)) && !matches!(sheet.pages, Pages::Range(..));
        let style = FieldStyle {
            face: FontFace::Regular,
            size_px: (Typography::BODY * s).round(),
            text: if idle && !focused { inks.soft } else { inks.strong },
            placeholder: inks.soft,
            selection: with_alpha(palette.blue, 0.32),
            caret: palette.blue,
        };
        let wide = self.text.measure_width(field.text(), FontFace::Regular, style.size_px).ceil();
        let most = rect.width - 6.0 * s;
        let room = (wide + 10.0 * s).min(most);
        field.draw(&mut self.text, canvas, RectF::new(rect.right() - 3.0 * s - room, rect.y, room, rect.height), &style, focused, "");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sonari::print_printers::{Able, Printer};
    use shell_core::Language;
    use shell_core::sonari::printing::Printing;
    use shell_ports::FontSourcePort;

    fn text() -> TextEngine {
        TextEngine::from_system_fonts(&crate::finder_fonts::Win32FontSource.load_ui_fonts())
    }

    fn sheet(lang: Language, pages: u32) -> Sheet {
        let mut sheet = Sheet::new(1, &Printing::default(), Paper::A4, shell_core::sonari_strings_in(lang));
        sheet.printers_came(vec![Printer { name: "Laser da Sala".into(), offline: false }], None);
        let papers = vec![(Paper::A4, "A4".to_string()), (Paper::LETTER, "Letter".to_string())];
        sheet.able.insert("Laser da Sala".into(), Some(Able { colour: true, both_sides: true, papers, ..Able::default() }));
        sheet.count = pages;
        sheet
    }

    fn laid(text: &mut TextEngine, sheet: &Sheet, lang: Language, window: (f32, f32), s: f32) -> Geom {
        let sizes = vec![(595.0, 842.0); sheet.count as usize];
        geometry(text, &Ask { sheet, t: shell_core::sonari_strings_in(lang), sizes: &sizes, window: (window.0 * s, window.1 * s), below: 84.0 * s, s })
    }

    #[test]
    fn it_is_as_large_as_a_macs_and_in_the_middle() {
        let mut text = text();
        let sheet = sheet(Language::EnUs, 3);
        let geom = laid(&mut text, &sheet, Language::EnUs, (1280.0, 800.0), 1.0);
        assert_eq!((geom.panel.width, geom.panel.height), (780.0, 605.0));
        assert_eq!((geom.panel.x, geom.panel.y), (250.0, 84.0));
        assert_eq!((geom.preview.width, geom.view.y), (247.0, 123.0));
        let print = geom.rect_of(Part::Print).expect("there");
        assert_eq!((print.right(), print.height), (760.0, 24.0));
        // One page after the other, with the same between them.
        assert_eq!(geom.sides[1].rect.y - geom.sides[0].rect.bottom(), 10.0);
    }

    #[test]
    fn it_fits_any_window_and_every_language_with_nothing_over_something_else() {
        let mut text = text();
        for lang in Language::ALL {
            for s in [1.0, 1.25, 1.5, 2.0] {
                for window in [(1280.0, 800.0), (900.0, 560.0), (560.0, 420.0), (400.0, 360.0)] {
                    let mut sheet = sheet(lang, 12);
                    sheet.open = [true; 3];
                    let geom = laid(&mut text, &sheet, lang, window, s);
                    assert!(geom.panel.x >= 0.0 && geom.panel.right() <= window.0 * s, "{lang:?} {s} {window:?}");
                    let (floor, tall) = (window.1 * s, geom.panel.bottom());
                    assert!(tall <= floor.max((84.0 + SHORTEST) * s + 1.0), "{lang:?} {s} {window:?}: {tall} of {floor}");
                    for items in [&geom.fixed, &geom.rows] {
                        let solid: Vec<&Item> = items.iter().filter(|item| !matches!(item.what, What::Box | What::Line(_))).collect();
                        for (n, one) in solid.iter().enumerate() {
                            assert!(one.rect.width >= 0.0 && one.rect.right() <= geom.panel.width, "{lang:?} {s} {window:?}: {:?}", one.what);
                            for other in &solid[n + 1..] {
                                let over = one.rect.x.max(other.rect.x) < one.rect.right().min(other.rect.right()) - 1.5 && one.rect.y.max(other.rect.y) < one.rect.bottom().min(other.rect.bottom()) - 1.5;
                                assert!(!over, "{lang:?} {s} {window:?}: {:?} over {:?}", one.what, other.what);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn no_name_of_a_choice_is_cut_in_a_window_that_is_not_small() {
        let mut text = text();
        for lang in Language::ALL {
            let mut sheet = sheet(lang, 3);
            sheet.open = [true; 3];
            let geom = laid(&mut text, &sheet, lang, (1280.0, 800.0), 1.0);
            for item in geom.rows.iter().chain(&geom.fixed) {
                let (words, size, room) = match &item.what {
                    What::Words(words, size, _) => (words, *size, item.rect.width),
                    What::Popup(value, ..) => (value, Typography::BODY, item.rect.width - 45.0),
                    What::Button(words, _) => (words, Typography::BODY, item.rect.width - 8.0),
                    _ => continue,
                };
                let wide = text.measure_width(words, FontFace::Regular, size);
                assert!(wide <= room + 0.5, "{lang:?}: {words:?} is {wide} in {room}");
            }
        }
    }

    #[test]
    fn what_is_out_of_sight_hears_no_click_and_scrolls_there_by_the_keys() {
        let mut text = text();
        let mut sheet = sheet(Language::EnUs, 3);
        sheet.open = [true; 3];
        let window = (1000.0, 520.0);
        let geom = laid(&mut text, &sheet, Language::EnUs, window, 1.0);
        let hidden = geom.rect_of(Part::Which).expect("there");
        assert!(hidden.y > geom.view.bottom());
        let at = geom.in_window(Part::Which).expect("there");
        assert_ne!(geom.part_at(at.center_x(), at.center_y()), Some(Part::Which));
        (sheet.scroll, sheet.seen) = geom.scroll_to(Part::Which, (0.0, 0.0), 1.0);
        let geom = laid(&mut text, &sheet, Language::EnUs, window, 1.0);
        let at = geom.in_window(Part::Which).expect("there");
        assert_eq!(geom.part_at(at.center_x(), at.center_y()), Some(Part::Which));
    }

    #[test]
    fn tab_goes_from_the_printer_to_print_and_then_to_the_pages() {
        let mut text = text();
        let sheet = sheet(Language::EnUs, 3);
        let geom = laid(&mut text, &sheet, Language::EnUs, (1280.0, 800.0), 1.0);
        let stops = geom.stops(&sheet);
        let fixed = [Part::Printer, Part::Choices, Part::Copies, Part::All, Part::From, Part::To, Part::Colour, Part::Sides, Part::Paper, Part::Upright, Part::Scale];
        assert_eq!(stops[..fixed.len()], fixed);
        assert_eq!(stops[stops.len() - 3..], [Part::Cancel, Part::Print, Part::Page(1)]);
    }

    #[test]
    fn two_pages_to_a_side_lie_beside_each_other_on_its_paper_turned() {
        let mut text = text();
        let mut sheet = sheet(Language::EnUs, 5);
        sheet.per_sheet = 2;
        let geom = laid(&mut text, &sheet, Language::EnUs, (1280.0, 800.0), 1.0);
        assert_eq!(geom.sides.iter().map(|side| side.pages.clone()).collect::<Vec<_>>(), [vec![1, 2], vec![3, 4], vec![5]]);
        assert!(geom.sides[0].rect.width > geom.sides[0].rect.height);
        assert_eq!(geom.sides[0].grid, (2, 1));
    }

    /// Writes what it looks like in `MAKO_SETTINGS_SNAPSHOT_DIR`:
    /// `cargo test -p platform-windows --lib sonari_print_snapshot -- --ignored`
    #[test]
    #[ignore = "writes PNGs to look at"]
    fn sonari_print_snapshot() {
        let dir = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let mut scene = Scene::new(&crate::finder_fonts::Win32FontSource.load_ui_fonts());
        for (name, dark, s, lang, window) in [
            ("a", true, 1.0f32, Language::EnUs, (1280.0, 800.0)),
            ("a", false, 1.0, Language::EnUs, (1280.0, 800.0)),
            ("b", true, 1.25, Language::PtBr, (1280.0, 800.0)),
            ("b", false, 1.5, Language::PtBr, (1280.0, 1000.0)),
            ("b", true, 2.0, Language::DeDe, (1280.0, 1000.0)),
            ("c", false, 1.0, Language::FrFr, (560.0, 420.0)),
            ("d", true, 1.0, Language::PtBr, (1280.0, 800.0)),
            ("d", false, 1.0, Language::PtBr, (1280.0, 800.0)),
        ] {
            let palette = super::super::glass_layer::inks(super::super::material::dress(ThemeTokens::from_appearance(&shell_core::Appearance::default(), dark)));
            let mut sheet = sheet(lang, 3);
            if name == "b" {
                sheet.open = [true; 3];
                sheet.mark(2);
            }
            if name == "d" {
                sheet.printers_came(Vec::new(), None);
                sheet.printer = None;
                sheet.count = 2;
                (sheet.focus, sheet.stage) = (Some(Part::Headers), super::super::print_choice::Stage::Unsaved);
            }
            let geom = laid(&mut scene.text, &sheet, lang, window, s);
            let (w, h) = (geom.panel.width as usize, geom.panel.height as usize);
            let mut px = vec![0u32; w * h];
            let look = Look { sheet: &sheet, t: shell_core::sonari_strings_in(lang), palette: &palette, glass: GlassProfile::default(), by_keys: name == "d", knob: None, s };
            scene.draw_print(&mut Canvas::new(&mut px, w, h), &geom, &look, &|_| None);
            let under = if dark { 0x40 } else { 0xC0 };
            let rgb: Vec<u8> = px.iter().flat_map(|p| {
                let clear = 255 - (p >> 24);
                [16, 8, 0].map(|at| ((p >> at & 255) + under * clear / 255).min(255) as u8)
            }).collect();
            let file = format!("sonari-print-{name}-{lang:?}-{}-{}.png", if dark { "dark" } else { "light" }, (s * 100.0) as u32);
            std::fs::write(dir.join(file), crate::test_png::encode_png(w as u32, h as u32, &rgb)).unwrap();
        }
    }
}
