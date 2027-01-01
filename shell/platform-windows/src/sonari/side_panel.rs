//! What the sidebar has besides its tabs, as Safari has it: a saved list in the place of all the
//! lines, with a way back and a search, each folder of it a page of its own; the headings that close
//! over what is under them; and the edge it is dragged by.

use std::collections::HashMap;
use std::time::Instant;

use mako_ui::canvas::Canvas;
use mako_ui::color::with_alpha;
use mako_ui::geom::RectF;
use mako_ui::text::{FontFace, TextEngine};
use mako_ui::tokens::{ThemeTokens as Palette, Typography};
use mako_ui::icons::{ToolbarIconKind, blit_toolbar_icon};
use mako_ui::widgets::text_field::{FieldEvent, FieldStyle, TextField, search_clear_rect, search_text_rect};
use shell_core::calendar::cities::fold;
use shell_core::IconBitmap;
use shell_core::i18n::fill;
use shell_core::sonari::display_address;
use shell_core::sonari::library::{Library, TOP};
use shell_core::sonari::settings::{SIDEBAR_WIDTHS, site_key};
use shell_ui::GlassMenuIcon;

use super::group_side::{SideLook, plain_line};
use super::favorites::FavAction;
use super::menus::{self, Action, Builder};
use super::pages::{Entry, Fold, LINE_INSET, PageHit, SideLine, SideRow, SidebarList, Sign, side_chosen, side_faint};
use super::scene::Scene;
use super::toolbar_marks::Icon;
use super::{Damage, SonariApp, favorites, group_marks, now_secs};
use crate::app_kit::clipboard::SystemClipboard;
use crate::app_kit::input::{to_ui_key, to_ui_modifiers};
use crate::app_window::{MakoAppWindow, WinModifiers, vk};

/// In DIPs: how high the name of an open list is, with the way back before it; how far under that its
/// search is, and how much of the list it takes with what follows it, a line, a heading or the halves
/// of the Reading List; and how much those take.
pub(super) const TITLE_H: f32 = 40.0;
pub(super) const FIND_LEAD: f32 = 3.0;
pub(super) const FIND_H: f32 = 48.0;
pub(super) const FIND_NEAR: f32 = 34.0;
pub(super) const WHICH_H: f32 = 42.0;
/// A line of the Favorites that are one line each.
pub(super) const COMPACT: f32 = 26.0;
/// A page with its picture: the picture's side, its corners and how far it is from the line's start
/// and its top; where the words start and how far from the end they stop; and how high a line of the
/// title is, the site's, and one of what the page says of itself, with what is between them.
const PICTURE: f32 = 36.0;
const PICTURE_ROUND: f32 = 8.0;
const PICTURE_IN: f32 = 6.0;
const BESIDE: f32 = 51.0;
const BESIDE_END: f32 = 8.0;
const NAME_H: f32 = 15.0;
const SITE_H: f32 = 14.0;
const SAID_H: f32 = 14.0;
const BETWEEN: f32 = 4.0;
/// The least a page of the Reading List takes that says something of itself.
const READING_LEAST: f32 = 72.0;
/// The tile a folder's sign is on.
const FOLDER: f32 = 20.0;
/// The disks at the ends of the name.
const DISK: f32 = 28.0;
const FIND_FIELD_H: f32 = 28.0;
/// The words in the middle of an empty list: how wide they may be, a line's height, and how far they
/// are under their title.
const MIDDLE_W: f32 = 205.0;
const MIDDLE_H: f32 = 15.0;
const MIDDLE_GAP: f32 = 16.0;
/// How far from the sidebar's edge it is taken by it.
const EDGE_REACH: f32 = 4.0;
/// Of a long history, the last pages.
const MOST_VISITS: usize = 200;

/// How long the lines take to make room for those of one that opens, or to take it.
const SHIFT: f32 = 0.2;

/// Lines on their way: from which on, how many of them are new, and how far they still are, in
/// pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shift {
    pub from: usize,
    pub new: usize,
    pub by: f32,
}

/// How the Favorites are listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SideView {
    /// In lines of one height, the folders opening in place; else with each page's picture, and a page
    /// for each folder.
    Compact(bool),
    /// The folders before the pages, or each where it is.
    FoldersFirst,
}

/// The way through the folders of the Favorites, a page each: the one that is open, and how far each
/// page before it was scrolled.
#[derive(Debug, Default)]
struct Way {
    folder: u64,
    came: Vec<f32>,
}

impl Way {
    /// The folder whose page is open: the first level, when that one is gone.
    fn here(&self, library: &Library) -> u64 {
        if library.favorites_in(self.folder).is_some() { self.folder } else { TOP }
    }

    /// Goes to the page of `folder`, from one scrolled by `scroll`.
    fn open(&mut self, library: &Library, folder: u64, scroll: f32) {
        if self.here(library) == TOP {
            self.came.clear();
        }
        self.came.push(scroll);
        self.folder = folder;
    }

    /// Goes back to the page of the folder this one is in, and says how far it was scrolled. None from
    /// the first one: there is no page before it.
    fn back(&mut self, library: &Library) -> Option<f32> {
        let here = self.here(library);
        if here == TOP {
            return None;
        }
        self.folder = library.favorite_path(here).last().copied().unwrap_or(TOP);
        Some(self.came.pop().unwrap_or(0.0))
    }
}

/// The search of the list that is open, and the sidebar's edge as it is dragged.
#[derive(Default)]
pub(super) struct SidePanel {
    pub find: TextField,
    pub finds: bool,
    way: Way,
    /// Of the Reading List, only what was not read yet.
    unread: bool,
    /// How far from the edge it was taken.
    held: Option<f32>,
    over_edge: bool,
    shift: Option<(Shift, Instant)>,
}

impl SidePanel {
    pub(super) fn on_edge(&self) -> bool {
        self.over_edge || self.held.is_some()
    }

    pub(super) fn holds(&self) -> bool {
        self.held.is_some()
    }

    pub(super) fn moving(&self) -> bool {
        self.shift.is_some()
    }

    /// True while there is something to draw again.
    pub(super) fn step(&mut self, now: Instant) -> bool {
        let moved = self.shift.is_some();
        self.shift = self.shift.filter(|(_, since)| now.duration_since(*since).as_secs_f32() < SHIFT);
        moved
    }

    /// The lines as they are at `now`.
    pub(super) fn shifted(&self, now: Instant) -> Option<Shift> {
        let (shift, since) = self.shift?;
        let t = (now.duration_since(since).as_secs_f32() / SHIFT).clamp(0.0, 1.0);
        Some(Shift { by: shift.by * (1.0 - t * t * (3.0 - 2.0 * t)), ..shift })
    }
}

impl Shift {
    /// Where line `n` is seen, and what it is seen under: a new one comes from behind the line that
    /// opened.
    pub(super) fn place(&self, n: usize, rows: &[RectF]) -> (RectF, Option<f32>) {
        let rect = rows[n];
        if n < self.from {
            return (rect, None);
        }
        let under = (n < self.from + self.new).then(|| rows[self.from - 1].bottom());
        (RectF { y: rect.y + self.by, ..rect }, under)
    }
}

/// Where the way back, and the menu's button, are in the line of the name.
fn disks(rect: RectF, s: f32) -> (RectF, RectF) {
    let side = (DISK * s).round();
    (RectF::new(rect.x, rect.y, side, side), RectF::new(rect.right() - side - (3.0 * s).round(), rect.y, side, side))
}

/// The search's own field, in its line; the halves under the Reading List's are the same.
fn find_rect(rect: RectF, s: f32) -> RectF {
    let less = (2.0 * s).round();
    RectF::new(rect.x + less, rect.y, rect.width - less * 2.0, (FIND_FIELD_H * s).round())
}

/// What is under the pointer in the line that stays at the top.
pub(super) fn top_part(row: SideRow, n: usize, rect: RectF, (x, y): (f32, f32), s: f32) -> Option<PageHit> {
    let SideRow::Panel(list) = row else {
        return None;
    };
    let (back, more) = disks(rect, s);
    if back.contains(x, y) {
        Some(PageHit::SideOpen(n))
    } else {
        (list != SidebarList::ReadingList && more.contains(x, y)).then_some(PageHit::SideMore(n))
    }
}

/// The same in the line of the search, and in that of the halves, the first of which ends at `split`.
pub(super) fn find_part(row: SideRow, rect: RectF, split: f32, (x, y): (f32, f32), s: f32) -> Option<PageHit> {
    let hit = if row == SideRow::Find { PageHit::SideFind } else { PageHit::SideShow(x >= split) };
    find_rect(rect, s).contains(x, y).then_some(hit)
}

/// Whether `line` is said in the middle of a list that has nothing.
pub(super) fn in_the_middle(line: &SideLine) -> bool {
    line.row == SideRow::Nothing && !line.entry.detail.is_empty()
}

/// How high a page with its picture is, with its title and what it says of itself in so many lines.
fn large_height((name, said): (u8, u8), reading: bool) -> f32 {
    let words = NAME_H * f32::from(name) + BETWEEN + SITE_H + if said > 0 { BETWEEN + SAID_H * f32::from(said) } else { 0.0 };
    let least = if reading && said > 0 { READING_LEAST } else { 0.0 };
    (words.max(PICTURE) + PICTURE_IN * 2.0).max(least)
}

/// Counts the lines of the words of each page that has its picture, in a sidebar `width` wide.
pub(super) fn measure(text: &mut TextEngine, lines: &mut [SideLine], width: f32, s: f32) {
    let room = width - (LINE_INSET * s).round() * 2.0 - (BESIDE + BESIDE_END) * s;
    let mut count = |words: &str, face: FontFace, size: f32| match words {
        "" => 0,
        words => 1 + u8::from(text.measure_width(words, face, size) > room),
    };
    for line in lines {
        if let Some(large) = &mut line.large {
            let name = count(&line.entry.title, FontFace::Bold, (Typography::CAPTION * s).round());
            *large = (name.max(1), count(&line.entry.detail, FontFace::Regular, (Typography::FOOTNOTE * s).round()));
            line.height = large_height(*large, matches!(line.row, SideRow::Item(..)));
        }
    }
}

/// Where the first half ends in the line `rect`: each has its words and as much around them.
pub(super) fn split_at(text: &mut TextEngine, line: &SideLine, rect: RectF, s: f32) -> f32 {
    let at = find_rect(rect, s);
    let mut wide = |words: &str| text.measure_width(words, FontFace::Semibold, (Typography::FOOTNOTE * s).round());
    let (first, second) = (wide(&line.entry.title), wide(&line.entry.detail));
    (at.x + first + (at.width - first - second) * 0.5).round().clamp(at.x, at.right())
}

/// The words looked for, each as it is compared.
fn words_of(typed: &str) -> Vec<String> {
    typed.split_whitespace().map(fold).collect()
}

fn found(words: &[String], title: &str, url: &str) -> bool {
    let (title, url) = (fold(title), fold(url));
    words.iter().all(|word| title.contains(word.as_str()) || url.contains(word.as_str()))
}

impl Scene {
    /// The line that stays at the top of an open list: its name, and the way back.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_side_top(&mut self, canvas: &mut Canvas<'_>, n: usize, line: &SideLine, rect: RectF, hovered: Option<PageHit>, palette: &Palette, s: f32) {
        let SideRow::Panel(list) = line.row else {
            return;
        };
        let ink = super::glass::word_ink(palette);
        let (back, more) = disks(rect, s);
        let mut disk = |at: RectF, hit: PageHit, arrow: bool| {
            let over = hovered == Some(hit);
            canvas.fill_circle(at.center_x(), at.center_y(), at.height * 0.5, with_alpha(ink, if over { 0.13 } else { 0.073 }));
            // On the middle of a pixel, where the tip of the arrow and the dots are sharp.
            let (cx, cy) = (at.center_x(), at.center_y().floor() + 0.5);
            let ink = with_alpha(ink, 0.9);
            if arrow { group_marks::back(canvas, cx, cy, ink, s) } else { group_marks::dots(canvas, cx, cy, ink, s) }
        };
        disk(back, PageHit::SideOpen(n), true);
        let mut end = rect.right();
        if list != SidebarList::ReadingList {
            disk(more, PageHit::SideMore(n), false);
            end = more.x - 6.0 * s;
        }
        let x = back.right() + 10.0 * s;
        let name = RectF::new(x, back.y, (end - x).max(4.0), back.height);
        self.text.draw_text_in_rect(canvas, &line.entry.title, name, FontFace::Bold, (15.0 * s).round(), with_alpha(ink, 0.9));
    }

    /// The search of an open list, or the halves under the Reading List's: the one chosen has the
    /// accent's colour.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_side_find(&mut self, canvas: &mut Canvas<'_>, line: &SideLine, rect: RectF, split: f32, look: &SideLook<'_>, palette: &Palette, dark: bool, s: f32) {
        let at = find_rect(rect, s);
        let round = at.height * 0.5;
        if line.row == SideRow::Which {
            canvas.fill_rounded_rect(at, round, with_alpha(palette.primary, if dark { 0.12 } else { 0.08 }));
            let halves = [RectF { width: split - at.x, ..at }, RectF { x: split, width: at.right() - split, ..at }];
            canvas.fill_rounded_rect(halves[usize::from(line.selected)], round, palette.blue);
            for (n, (half, words)) in halves.into_iter().zip([&line.entry.title, &line.entry.detail]).enumerate() {
                let ink = if n == usize::from(line.selected) { 0xFF_FFFFFF } else { super::glass::word_ink(palette) };
                self.text.draw_text_centered(canvas, words, half, FontFace::Semibold, (Typography::FOOTNOTE * s).round(), ink);
            }
            return;
        }
        let Some((field, focused)) = look.find else {
            return;
        };
        canvas.fill_rounded_rect(at, round, with_alpha(palette.primary, if dark { 0.06 } else { 0.05 }));
        if focused {
            canvas.focus_ring(at, round, with_alpha(palette.blue, 0.75), s);
        }
        // The address field's own lens and hint, a little nearer to the edge.
        let ink = super::glass::word_ink(palette);
        let hint = with_alpha(ink, super::glass::HINT);
        let room = super::toolbar_marks::ROOM;
        self.marks.draw(canvas, Icon::Search, at.x, at.center_y() - room * 0.5 * s, hint, s);
        let style = FieldStyle { text: ink, placeholder: hint, ..super::scene::field_style(palette, s) };
        let line_of = super::tab_compact::typing_line(search_text_rect(at, !field.is_empty(), s), at.center_y(), s);
        field.draw(&mut self.text, canvas, line_of, &style, focused, &line.entry.title);
        if !field.is_empty() {
            let clear = search_clear_rect(at, s);
            canvas.fill_circle(clear.center_x(), clear.center_y(), clear.height * 0.5, with_alpha(ink, 0.09));
            blit_toolbar_icon(canvas, &mut self.icons, ToolbarIconKind::CloseSmall, (9.0 * s).round() as u32, clear.center_x(), clear.center_y(), with_alpha(ink, 0.78));
        }
    }

    /// What is said in the middle of an empty list: what it is, and what would be there.
    pub(super) fn draw_side_middle(&mut self, canvas: &mut Canvas<'_>, line: &SideLine, area: RectF, palette: &Palette, s: f32) {
        let ink = if palette.dark { with_alpha(0xFF_FFFFFF, 0.25) } else { with_alpha(0xFF_000000, 0.26) };
        let (name, size) = ((15.0 * s).round(), (Typography::CAPTION * s).round());
        let width = (MIDDLE_W * s).min(area.width - LINE_INSET * 2.0 * s);
        let said = super::dialog::wrap(&line.entry.detail, width, 5, &mut |words| self.text.measure_width(words, FontFace::Regular, size));
        let step = (MIDDLE_H * s).round();
        let head = (NAME_H * s).round();
        let mut y = (area.center_y() - (head + MIDDLE_GAP * s + step * said.len() as f32) * 0.5).round();
        self.text.draw_text_centered(canvas, &line.entry.title, RectF::new(area.x, y - 4.0 * s, area.width, head + 8.0 * s), FontFace::Regular, name, ink);
        y += head + (MIDDLE_GAP * s).round();
        for words in &said {
            self.text.draw_text_centered(canvas, words, RectF::new(area.x, y, area.width, step), FontFace::Regular, size, ink);
            y += step;
        }
    }

    /// The sign of a folder, in the accent's colour on a tile of it.
    pub(super) fn draw_side_folder(&mut self, canvas: &mut Canvas<'_>, (cx, cy): (f32, f32), palette: &Palette, s: f32) {
        let side = (FOLDER * s).round();
        let tile = RectF::new((cx - side * 0.5).round(), (cy - side * 0.5).round(), side, side);
        canvas.fill_rounded_rect(tile, (5.0 * s).round(), with_alpha(palette.blue, 0.12));
        let mask = self.glyphs.mask(mako_ui::cupertino::FOLDER, (13.0 * s).round() as u32);
        canvas.blit_centered_mask(mask, tile.center_x(), tile.center_y(), palette.blue);
    }

    /// A page with its picture: its title, its site, and what it says of itself, in so many lines.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_side_page(&mut self, canvas: &mut Canvas<'_>, line: &SideLine, (_, said): (u8, u8), rect: RectF, icons: &HashMap<String, IconBitmap>, palette: &Palette, s: f32) {
        if line.selected {
            canvas.fill_rounded_rect(rect, (8.0 * s).round(), side_chosen(palette));
        }
        let entry = &line.entry;
        let (side, less) = ((PICTURE * s).round(), (PICTURE_IN * s).round());
        let picture = RectF::new(rect.x + less, rect.y + less, side, side);
        self.draw_site_tile_round(canvas, picture, PICTURE_ROUND * s, (&entry.url, &entry.title), icons, palette.dark);
        let x = rect.x + BESIDE * s;
        let width = (rect.right() - BESIDE_END * s - x).max(4.0);
        let mut y = rect.y + less;
        let ink = if entry.dimmed { palette.secondary } else { with_alpha(super::glass::word_ink(palette), 0.85) };
        let (size, small) = ((Typography::CAPTION * s).round(), (Typography::FOOTNOTE * s).round());
        let mut words = |scene: &mut Self, words: &str, high: f32, face: FontFace, size: f32, ink: u32| {
            if !words.is_empty() {
                scene.text.draw_text_in_rect(canvas, words, RectF::new(x, y, width, high * s), face, size, ink);
                y += high * s;
            }
            y
        };
        let (first, second) = self.text.two_lines(&entry.title, FontFace::Bold, size, width);
        words(self, &first, NAME_H, FontFace::Bold, size, ink);
        let under = words(self, &second, NAME_H, FontFace::Bold, size, ink) + BETWEEN * s;
        let icon = (SITE_H * s).round();
        self.draw_line_icon(canvas, RectF::new(x.round(), under.round(), icon, icon), entry, icons, palette);
        let site = site_key(&entry.url).unwrap_or_else(|| display_address(&entry.url));
        let after = (SITE_H + BETWEEN) * s;
        self.text.draw_text_in_rect(canvas, &site, RectF::new(x + after, under, (width - after).max(4.0), SITE_H * s), FontFace::Regular, small, palette.secondary);
        if said > 0 {
            let (first, second) = self.text.two_lines(&entry.detail, FontFace::Regular, small, width);
            let mut at = under + after;
            for words in [first, second].iter().filter(|words| !words.is_empty()) {
                self.text.draw_text_in_rect(canvas, words, RectF::new(x, at, width, SAID_H * s), FontFace::Regular, small, palette.secondary);
                at += SAID_H * s;
            }
        }
    }

    /// A heading that closes over what is under it: the pointer brings its chevron.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_side_heading(&mut self, canvas: &mut Canvas<'_>, line: &SideLine, rect: RectF, over: bool, palette: &Palette, dark: bool, s: f32) {
        // Nearer to what it is over than to what is above it.
        let words = RectF::new(rect.x + 8.0 * s, rect.y + 12.0 * s, rect.width - 34.0 * s, rect.height - 12.0 * s);
        self.text.draw_text_in_rect(canvas, &line.entry.title, words, FontFace::Semibold, (Typography::FOOTNOTE * s).round(), side_faint(palette));
        if over && matches!(line.row, SideRow::Fold(_)) {
            let icon = if line.expanded { Icon::Opened } else { Icon::Closed };
            let half = super::toolbar_marks::ROOM * 0.5 * s;
            let x = rect.right() - super::pages::LINE_CHEVRON * s - super::toolbar_marks::centring(s) * s;
            self.marks.draw(canvas, icon, x, words.center_y() - half, super::glass::side_ink(dark), s);
        }
    }
}

impl SonariApp {
    /// The saved lists under their heading.
    pub(super) fn saved_lines(&self, lines: &mut Vec<SideLine>) {
        let t = self.strings();
        let closed = self.settings().sidebar_saved_closed;
        lines.push(SideLine { expanded: !closed, ..plain_line(SideRow::Fold(Fold::Saved), Entry::new(t.sidebar_saved, "")) });
        if closed {
            return;
        }
        for (list, title, mark) in [
            (SidebarList::Bookmarks, t.sidebar_bookmarks, Icon::Book),
            (SidebarList::ReadingList, t.sidebar_reading_list, Icon::Glasses),
        ] {
            lines.push(SideLine { glyph: Some(Sign::Mark(mark)), ..plain_line(SideRow::Saved(list), Entry::new(title, "")) });
        }
    }

    /// `list` in the place of the sidebar's lines, or what of it has the words looked for.
    pub(super) fn panel_lines(&self, list: SidebarList) -> Vec<SideLine> {
        let t = self.strings();
        // A folder's page has its name, and looks only in it.
        let folder = self.library.favorite(self.side_folder());
        let inside = folder.map(|folder| (folder.label(), fill(t.fav_search_in, &[&folder.label()])));
        let (title, hint) = match (list, &inside) {
            (SidebarList::Bookmarks, Some((name, hint))) => (name.as_str(), hint.as_str()),
            (SidebarList::Bookmarks, None) => (t.sidebar_bookmarks, t.fav_search),
            (SidebarList::ReadingList, _) => (t.sidebar_reading_list, t.reading_search),
            (SidebarList::History, _) => (t.sidebar_history, t.history_search),
        };
        let find_h = if list == SidebarList::Bookmarks { FIND_H } else { FIND_NEAR };
        let mut lines = vec![
            SideLine { height: TITLE_H, ..plain_line(SideRow::Panel(list), Entry::new(title, "")) },
            SideLine { height: find_h, ..plain_line(SideRow::Find, Entry::new(hint, "")) },
        ];
        if list == SidebarList::ReadingList {
            let halves = Entry { detail: t.reading_unread.to_string(), ..Entry::new(t.reading_all, "") };
            lines.push(SideLine { height: WHICH_H, selected: self.side_panel.unread, ..plain_line(SideRow::Which, halves) });
        }
        let words = words_of(self.side_panel.find.text());
        let top = lines.len();
        match list {
            SidebarList::Bookmarks if words.is_empty() => self.favorite_lines(self.library.favorites_in(self.side_folder()).unwrap_or_default(), 0, &mut lines),
            SidebarList::Bookmarks => {
                let pages = folder.map_or_else(|| self.library.favorite_pages(), |folder| folder.pages());
                lines.extend(pages.into_iter().filter(|b| found(&words, &b.title, &b.url)).map(|b| self.favorite_line(b, 0)));
            }
            SidebarList::ReadingList => {
                let unread = self.side_panel.unread;
                for (n, r) in self.library.reading_list.iter().enumerate().filter(|(_, r)| !(unread && r.read) && found(&words, &r.title, &r.url)) {
                    let entry = Entry { detail: r.summary.clone(), dimmed: r.read, ..Entry::new(&r.title, &r.url) };
                    lines.push(SideLine { large: Some((1, 0)), ..plain_line(SideRow::Item(list, n), entry) });
                }
            }
            SidebarList::History => {
                let day = 24 * 60 * 60;
                let now = now_secs();
                let today = now - now.rem_euclid(day);
                let mut last = "";
                for (n, visit) in self.library.history.iter().enumerate().filter(|(_, v)| found(&words, &v.title, &v.url)).take(MOST_VISITS) {
                    let heading = if visit.last >= today {
                        t.history_today
                    } else if visit.last >= today - day {
                        t.history_yesterday
                    } else {
                        t.history_earlier
                    };
                    if heading != last {
                        lines.push(plain_line(SideRow::Header, Entry::new(heading, "")));
                        last = heading;
                    }
                    lines.push(plain_line(SideRow::Item(list, n), Entry::new(&visit.title, &visit.url)));
                }
            }
        }
        if lines.len() == top {
            let (said, more) = match list {
                _ if !words.is_empty() => (t.sidebar_no_match, ""),
                SidebarList::ReadingList if self.library.reading_list.is_empty() => (t.reading_none, t.reading_none_text),
                SidebarList::ReadingList => (t.reading_all_read, t.reading_all_read_text),
                _ => (t.sidebar_empty, ""),
            };
            lines.push(plain_line(SideRow::Nothing, Entry { detail: more.to_string(), ..Entry::new(said, "") }));
        }
        lines
    }

    /// The folder of the Favorites whose page is open in the sidebar. The first level, when that one
    /// is gone, and when folders open in place.
    pub(super) fn side_folder(&self) -> u64 {
        if self.settings().sidebar_compact { TOP } else { self.side_panel.way.here(&self.library) }
    }

    /// The way back: to the page of the folder this one is in, as it was left, and from the first
    /// one to the sidebar's lines.
    pub(super) fn side_back(&mut self) {
        let folders = self.sidebar_list == Some(SidebarList::Bookmarks) && !self.settings().sidebar_compact;
        let Some(was) = folders.then(|| self.side_panel.way.back(&self.library)).flatten() else {
            return self.show_side_list(None);
        };
        self.start_side_page();
        // What was there may be shorter now.
        let most = self.sidebar_geom().map_or(0.0, |(geom, _)| geom.height - geom.list.height);
        self.sidebar_scroll = was.min(most).max(0.0);
    }

    /// The page of `folder` takes the place of the one it is on, at once and from its top.
    pub(super) fn open_side_folder(&mut self, folder: u64) {
        self.side_panel.way.open(&self.library, folder, self.sidebar_scroll);
        self.start_side_page();
    }

    /// Another page is there: from its top, and with nothing looked for.
    fn start_side_page(&mut self) {
        self.side_panel.shift = None;
        self.side_panel.finds = false;
        self.side_panel.find.set_text("");
        self.side_found();
    }

    /// `list` takes the place of the lines, or they come back in the place of the one that was open:
    /// from the top, and with nothing looked for.
    pub(super) fn show_side_list(&mut self, list: Option<SidebarList>) {
        self.sidebar_list = list;
        self.side_panel.way = Way::default();
        self.start_side_page();
    }

    /// All of the Reading List, or only what was not read yet.
    pub(super) fn show_unread(&mut self, only: bool) {
        if std::mem::replace(&mut self.side_panel.unread, only) != only {
            self.side_found();
        }
    }

    /// How the Favorites are listed in the sidebar, chosen in its menu.
    pub(super) fn set_side_view(&mut self, window: &MakoAppWindow, view: SideView) {
        let set = &mut self.prefs.settings;
        match view {
            SideView::Compact(compact) => set.sidebar_compact = compact,
            SideView::FoldersFirst => set.sidebar_folders_first = !set.sidebar_folders_first,
        }
        if matches!(view, SideView::Compact(_)) {
            self.side_panel.way = Way::default();
            self.start_side_page();
        }
        self.persist(window);
        self.damage.mark(Damage::Full);
    }

    /// The menu of the button of the list that is open: Safari's, for the Favorites.
    fn side_view_menu(&self, list: SidebarList) -> Option<Builder> {
        if list != SidebarList::Bookmarks {
            return self.side_panel_menu(list);
        }
        let (t, set) = (self.strings(), self.settings());
        let mut b = Builder::default();
        let mut row = |label: &'static str, view: SideView, on: bool| {
            b.item_with(label, GlassMenuIcon::None, None, Action::SideView(view), on, true);
        };
        row(t.sidebar_large, SideView::Compact(false), !set.sidebar_compact);
        row(t.sidebar_compact, SideView::Compact(true), set.sidebar_compact);
        b.separator();
        b.item_with(t.sidebar_folders_first, GlassMenuIcon::None, None, Action::SideView(SideView::FoldersFirst), set.sidebar_folders_first, true);
        b.separator();
        let new = FavAction::NewFolder { folder: self.side_folder(), takes: None };
        b.item(t.fav_new_folder_menu, GlassMenuIcon::None, None, Action::Favorite(new));
        Some(b)
    }

    /// What may be done to one of the saved lists as a whole.
    pub(super) fn side_panel_menu(&self, list: SidebarList) -> Option<Builder> {
        let t = self.strings();
        match list {
            SidebarList::Bookmarks => Some(favorites::folder_menu(t, &self.library, self.side_folder(), self.around())),
            SidebarList::ReadingList => None,
            SidebarList::History => {
                let mut b = Builder::default();
                b.item(t.history_show_all, shell_ui::WebIcon::Clock, None, Action::Run(super::Command::OpenHistory));
                b.separator();
                menus::clear_history(&mut b, t, self.today());
                Some(b)
            }
        }
    }

    pub(super) fn turn_fold(&mut self, window: &MakoAppWindow, fold: Fold) {
        self.slide_lines(SideRow::Fold(fold), |me| {
            let set = &mut me.prefs.settings;
            let closed = match fold {
                Fold::Groups => &mut set.sidebar_groups_closed,
                Fold::Saved => &mut set.sidebar_saved_closed,
            };
            *closed = !*closed;
        });
        self.persist(window);
        self.damage.mark(Damage::Full);
    }

    /// Opens or closes what is under the line `parent`: the lines after it go there.
    pub(super) fn slide_lines(&mut self, parent: SideRow, work: impl FnOnce(&mut Self)) {
        let before = self.sidebar_geom().map(|(geom, lines)| (geom.height, lines.len()));
        work(self);
        self.side_panel.shift = None;
        if self.reduced_motion() || self.transitions.sidebar_sliding() {
            return;
        }
        let (Some((height, count)), Some((geom, lines))) = (before, self.sidebar_geom()) else {
            return;
        };
        let by = height - geom.height;
        if let Some(at) = lines.iter().position(|line| line.row == parent).filter(|_| by != 0.0) {
            let shift = Shift { from: at + 1, new: lines.len().saturating_sub(count), by };
            self.side_panel.shift = Some((shift, Instant::now()));
        }
    }

    /// The menu of the list that is open, under its button. False when line `n` is not its name.
    pub(super) fn open_panel_menu(&mut self, n: usize) -> bool {
        let (Some(SideRow::Panel(list)), Some(rect)) = (self.side_row(n), self.side_rect(n)) else {
            return false;
        };
        if let Some(builder) = self.side_view_menu(list) {
            self.menu_below(disks(rect, self.scale).1, builder);
        }
        true
    }

    /// A key while the search of the open list has the keyboard.
    pub(super) fn side_find_key(&mut self, window: &mut MakoAppWindow, key: u16, mods: WinModifiers) -> bool {
        if !self.side_panel.finds || self.field_focused || self.layout.sidebar.is_none() {
            return false;
        }
        match key {
            vk::ENTER => self.open_first_found(window, mods.ctrl),
            vk::ESCAPE if self.side_panel.find.is_empty() => self.focus_page(window),
            vk::ESCAPE => {
                self.side_panel.find.set_text("");
                self.side_found();
            }
            vk::TAB => self.focus_page(window),
            _ => {
                if self.side_panel.find.key(to_ui_key(key), to_ui_modifiers(mods), &mut SystemClipboard) == FieldEvent::Ignored {
                    return false;
                }
                self.side_found();
            }
        }
        true
    }

    /// The search changed: what is found starts from its top.
    pub(super) fn side_found(&mut self) {
        self.glide.stop();
        self.sidebar_scroll = 0.0;
        self.damage.mark(Damage::Full);
    }

    /// Enter in the search: the first that was found opens.
    pub(super) fn open_first_found(&mut self, window: &mut MakoAppWindow, new_tab: bool) {
        let lines = self.sidebar_lines();
        let first = lines.iter().find_map(|line| match line.row {
            SideRow::Favorite(id) if line.entry.folder.is_none() => Some((Some(id), String::new())),
            SideRow::Item(list, n) => Some((None, self.side_url(list, n)?)),
            _ => None,
        });
        self.side_panel.finds = false;
        match first {
            Some((Some(id), _)) => self.open_favorite(window, id, new_tab),
            Some((None, url)) => self.open_entry(window, &url, new_tab),
            None => {}
        }
    }

    // Its edge.

    pub(super) fn at_side_edge(&self, x: f32, y: f32) -> bool {
        let Some(side) = self.layout.sidebar.filter(|_| !self.transitions.sidebar_sliding()) else {
            return false;
        };
        y >= self.layout.toolbar.bottom() && (x - side.right()).abs() <= EDGE_REACH * self.scale && !self.is_covered(x, y)
    }

    pub(super) fn side_edge_hover(&mut self, x: f32, y: f32) {
        self.side_panel.over_edge = self.at_side_edge(x, y);
    }

    /// Takes the sidebar by its edge.
    pub(super) fn side_edge_press(&mut self, window: &mut MakoAppWindow, x: f32, y: f32) -> bool {
        let Some(side) = self.layout.sidebar.filter(|_| self.at_side_edge(x, y)) else {
            return false;
        };
        self.side_panel.held = Some(x - side.right());
        window.capture_pointer();
        true
    }

    /// The pointer moved with the edge held. False when it is not.
    pub(super) fn side_edge_drag(&mut self, x: f32) -> bool {
        let Some(from) = self.side_panel.held else {
            return false;
        };
        let wide = width_at(x - from, self.scale);
        if wide != self.settings().sidebar_width {
            self.prefs.settings.sidebar_width = wide;
            self.relayout();
        }
        true
    }

    pub(super) fn side_edge_release(&mut self, window: &mut MakoAppWindow) -> bool {
        if self.side_panel.held.take().is_none() {
            return false;
        }
        window.release_pointer();
        self.persist(window);
        true
    }
}

/// How wide the sidebar is with its edge at `x`, in DIPs.
fn width_at(x: f32, scale: f32) -> u16 {
    let (least, most) = SIDEBAR_WIDTHS;
    (x / scale).round().clamp(f32::from(least), f32::from(most)) as u16
}

#[cfg(test)]
mod tests {
    use shell_core::sonari::library::{Bookmark, Place};

    use super::super::pages::sidebar_geometry;
    use super::*;

    #[test]
    fn an_open_list_keeps_its_name_at_the_top_and_its_search_goes_with_the_lines() {
        for s in [1.0, 1.25, 1.5, 2.0] {
            let mut lines = head(SidebarList::Bookmarks, FIND_H);
            lines.extend((0..40).map(|n| plain_line(SideRow::Favorite(n), Entry::new("x", "https://example.com/"))));
            let area = RectF::new(0.0, 0.0, 240.0 * s, 500.0 * s);
            let still = sidebar_geometry(area, 52.0 * s, s, &lines, 0.0);
            let moved = sidebar_geometry(area, 52.0 * s, s, &lines, 300.0);
            assert_eq!((still.rows[0], still.list), (moved.rows[0], moved.list));
            assert_eq!((still.rows[1].y - moved.rows[1].y, still.rows[2].y - moved.rows[2].y), (300.0, 300.0));
            assert!(still.list.y >= still.rows[0].bottom() && still.rows[1].y >= still.list.y);
            // Safari's places, in a sidebar of 240: the way back at 10, 52, the search at 12, 95 and the
            // first line at 143.
            let near = |a: f32, b: f32| assert!((a / s - b).abs() <= 1.0, "{} is not {b} at {s}", a / s);
            let (back, more) = disks(still.rows[0], s);
            near(back.x, 10.0);
            near(back.y, 52.0);
            near(area.right() - more.right(), 13.0);
            near(still.rows[2].y, 143.0);
            let find = find_rect(still.rows[1], s);
            near(find.x, 12.0);
            near(find.y, 95.0);
            near(find.height, 28.0);
            // What slid under them is not pressed through them.
            let hit = |x: f32, y: f32| moved.hit(x, y, &lines);
            assert_eq!(hit(back.center_x(), back.center_y()), Some(PageHit::SideOpen(0)));
            assert_eq!(hit(more.center_x(), more.center_y()), Some(PageHit::SideMore(0)));
            assert!(matches!(hit(find.center_x(), find.center_y()), Some(PageHit::Side(_))), "the search went up with the lines");
            assert_eq!(still.hit(find.center_x(), find.center_y(), &lines), Some(PageHit::SideFind));
            assert_eq!(still.hit(find.center_x(), find.bottom() + 4.0 * s, &lines), None);
            assert_eq!(hit(area.center_x(), back.center_y()), None);
            assert!(matches!(hit(area.center_x(), moved.list.y + 60.0 * s), Some(PageHit::Side(n)) if n > 2));
        }
    }

    fn head(list: SidebarList, find: f32) -> Vec<SideLine> {
        let line = |row, height| SideLine { height, ..plain_line(row, Entry::new("x", "")) };
        vec![line(SideRow::Panel(list), TITLE_H), line(SideRow::Find, find)]
    }

    #[test]
    fn the_reading_lists_halves_are_under_its_search_and_an_empty_list_does_not_scroll() {
        for s in [1.0, 1.25, 1.5, 2.0] {
            let mut lines = head(SidebarList::ReadingList, FIND_NEAR);
            lines.push(SideLine { height: WHICH_H, ..plain_line(SideRow::Which, Entry::new("All", "")) });
            lines.push(plain_line(SideRow::Nothing, Entry { detail: "What would be here.".into(), ..Entry::new("Nothing", "") }));
            let area = RectF::new(0.0, 0.0, 240.0 * s, 500.0 * s);
            let mut geom = sidebar_geometry(area, 52.0 * s, s, &lines, 0.0);
            geom.split = 98.0 * s;
            let at = find_rect(geom.rows[2], s);
            assert!((at.y / s - 129.0).abs() <= 1.0 && (at.height / s - 28.0).abs() <= 0.5, "{at:?} at {s}");
            assert_eq!(geom.hit(40.0 * s, at.center_y(), &lines), Some(PageHit::SideShow(false)));
            assert_eq!(geom.hit(150.0 * s, at.center_y(), &lines), Some(PageHit::SideShow(true)));
            assert_eq!(geom.hit(at.x - 3.0 * s, at.center_y(), &lines), None);
            assert!(in_the_middle(&lines[3]) && geom.height <= geom.list.height + 0.5, "{} in {}", geom.height, geom.list.height);
        }
    }

    #[test]
    fn a_page_with_its_picture_is_as_high_as_safaris() {
        let of = |name, said| (large_height((name, said), false), large_height((name, said), true));
        assert_eq!(of(1, 0), (48.0, 48.0), "no lower than the picture");
        assert_eq!(of(2, 0), (60.0, 60.0));
        assert_eq!(of(1, 1), (63.0, 72.0));
        assert_eq!(of(2, 2), (92.0, 92.0));
    }

    #[test]
    fn each_folder_is_a_page_and_the_way_back_is_the_one_that_was_taken() {
        let mut library = Library::default();
        let folder = |title: &str| Bookmark { title: title.into(), items: Some(Vec::new()), ..Bookmark::default() };
        let outer = library.add_favorite(folder("outer"), Place { folder: TOP, at: 0 }).unwrap();
        let inner = library.add_favorite(folder("inner"), Place { folder: outer, at: 0 }).unwrap();
        let mut way = Way::default();
        assert_eq!((way.here(&library), way.back(&library)), (TOP, None), "nothing is before the first page");
        way.open(&library, outer, 120.0);
        way.open(&library, inner, 40.0);
        assert_eq!(way.here(&library), inner);
        assert_eq!((way.back(&library), way.here(&library)), (Some(40.0), outer));
        assert_eq!((way.back(&library), way.here(&library)), (Some(120.0), TOP));
        // The folder that is open is deleted: the first page is there, and nothing of the way.
        way.open(&library, outer, 120.0);
        way.open(&library, inner, 40.0);
        library.remove_favorite(outer);
        assert_eq!((way.here(&library), way.back(&library)), (TOP, None));
        let other = library.add_favorite(folder("other"), Place { folder: TOP, at: 0 }).unwrap();
        way.open(&library, other, 7.0);
        assert_eq!((way.back(&library), way.back(&library)), (Some(7.0), None));
    }

    #[test]
    fn what_opens_comes_from_behind_its_line() {
        let rows: Vec<RectF> = (0..6).map(|n| RectF::new(0.0, n as f32 * 32.0, 200.0, 32.0)).collect();
        let opening = Shift { from: 2, new: 2, by: -64.0 };
        assert_eq!(opening.place(1, &rows), (rows[1], None));
        assert_eq!(opening.place(3, &rows), (RectF { y: 32.0, ..rows[3] }, Some(64.0)));
        // The line after them is where it was before they came.
        assert_eq!(opening.place(4, &rows), (RectF { y: 64.0, ..rows[4] }, None));
        let since = Instant::now();
        let mut panel = SidePanel { shift: Some((opening, since)), ..SidePanel::default() };
        let at = |ms: u64| since + std::time::Duration::from_millis(ms);
        assert_eq!(panel.shifted(at(0)).unwrap().by, -64.0);
        assert!((panel.shifted(at(100)).unwrap().by + 32.0).abs() < 0.1);
        assert!(panel.step(at(150)) && panel.moving());
        // The last step draws them where they stay, and then nothing asks for a frame.
        assert!(panel.step(at(210)) && !panel.moving());
        assert!(!panel.step(at(220)));
    }

    #[test]
    fn words_are_found_whatever_their_case_and_accents() {
        let words = words_of("  CAFE sao ");
        assert!(found(&words, "Café em São Paulo", "https://example.com/"));
        assert!(found(&words_of("example cafe"), "Café", "https://example.com/"));
        assert!(!found(&words, "Café", "https://example.com/"));
        assert!(found(&[], "", ""));
    }

    #[test]
    fn the_edge_goes_from_safaris_least_to_its_most() {
        assert_eq!((width_at(10.0, 1.0), width_at(900.0, 1.0)), SIDEBAR_WIDTHS);
        assert_eq!((width_at(300.0, 1.0), width_at(450.0, 1.5)), (300, 300));
    }
}
