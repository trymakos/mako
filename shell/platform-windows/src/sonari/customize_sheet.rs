//! What Customize Toolbar opens under the toolbar, as macOS' own (`NSToolbarConfigPanel`): everything
//! the toolbar may have, to be dragged there, and the set it comes with, to be dragged whole. Where all
//! of it is, and how it is drawn; what is done with it is `toolbar_edit.rs`'s.
//!
//! The measures and the inks are of the sheet open on macOS 27.2, by itself and in Safari, and the rules
//! that place what is offered are AppKit's.

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::with_alpha;
use mako_ui::cupertino as cup;
use mako_ui::geom::RectF;
use mako_ui::text::{FontFace, TextEngine};
use mako_ui::tokens::{ThemeTokens, Typography};
use shell_core::SonariStrings;
use shell_core::sonari::bar_buttons::BarButton;
use shell_core::sonari::extension_bar::Face;
use shell_core::sonari::toolbar::{BarItem, Kind, Toolbar};

use super::bar_buttons::name_of;
use super::bar_place::{self, Placed, Room, hits_of};
use super::glass::{GAP, ITEM, NAV_W};
use super::layout::Hit;
use super::marks;
use super::scene::Scene;
use super::toolbar_marks::Icon;

/// From the panel's edge to what it says, to the set and to the button.
const PAD: f32 = 28.0;
/// Over the first line, and from each thing down to the next.
const OVER: f32 = 17.0;
const APART: f32 = 16.0;
/// A line of what it says.
const LINE: f32 = 16.0;
/// As narrow as it is where the window has the room, and as it can be.
const LEAST_W: f32 = 630.0;
const NARROW_W: f32 = 300.0;
/// Where the set has no names, there is no more of it to be wider for.
const BARE_W: f32 = 748.0;
/// Clear around the panel in a small window.
const AROUND: f32 = 12.0;
/// An item offered: at least so wide, wider by steps until its name fits in two lines, the name in so
/// much room under it, and so much at least between two.
const CELL_W: f32 = 100.0;
const CELL_STEP: f32 = 5.0;
const CELL_MOST: f32 = 150.0;
const NAME_H: f32 = 28.0;
const NAME_LINE: f32 = 14.0;
const BETWEEN: f32 = 4.0;
/// From the item to its name.
const OVER_NAME: f32 = 4.0;
const ROWS_APART: f32 = 10.0;
/// How wide most of the items are, by fives: by that much less than a cell the first of them is moved
/// in, for its own edge to be near where the words start.
const MOST_ARE: f32 = 45.0;
/// Over and under what is offered, where it scrolls.
const OVER_ROWS: f32 = 4.0;
const UNDER_ROWS: f32 = 20.0;
/// The set it comes with: its box, from there to the items, and to their names.
const STRIP_H: f32 = 78.0;
pub(super) const STRIP_ROUND: f32 = 12.0;
const STRIP_OVER: f32 = 14.0;
const STRIP_NAMES: f32 = 53.0;
const STRIP_ENDS: f32 = 10.0;
/// With no names, for a window with no room for them.
const BARE_H: f32 = 52.0;
/// What an item of the set has beside it, and what its name has.
const BY_ITEM: f32 = 16.0;
const BY_NAME: f32 = 18.0;
const BY_FIELD: f32 = 4.0;
/// The line after the sidebar's button.
const BY_SIDEBAR: f32 = 9.0;
const SIDEBAR_LINE: f32 = 28.0;
/// The field as it is offered, and the narrowest it is in the set, with names of one line and of two.
const FIELD_W: f32 = 344.0;
const FIELD_LEAST: f32 = 200.0;
const FIELD_SHORT: f32 = 120.0;
/// The widest the name of an extension is under the set.
const EXT_NAME_W: f32 = 76.0;
/// From the set to the line under it, and from that to the button.
const OVER_LINE: f32 = 15.0;
const UNDER_LINE: f32 = 17.0;
const DONE_H: f32 = 24.0;
const DONE_W: f32 = 72.0;
const DONE_ROUND: f32 = 6.0;
const UNDER: f32 = 20.0;
pub(super) const RADIUS: f32 = crate::mac_menu::SHEET_RADIUS;
/// A space as it is offered: in this room, a box this large from this far in.
const SPACE_W: f32 = 36.0;
const SPACE_BOX: (f32, f32, f32, f32) = (2.0, 3.0, 32.0, 29.0);
/// How much is left of one that the toolbar has.
const THERE: f32 = 0.5;

/// An extension that is on: an item of its own, as in Safari.
#[derive(Clone, Copy, Debug)]
pub(super) struct Ext<'a> {
    pub id: &'static str,
    pub name: &'a str,
    /// Its picture; without one it has the sign of an extension.
    pub face: Option<&'a Face>,
}

/// What the items are called, and how those of the extensions look.
#[derive(Clone, Copy)]
pub(super) struct Told<'a> {
    pub t: &'a SonariStrings,
    pub exts: &'a [Ext<'a>],
}

impl<'a> Told<'a> {
    fn ext(&self, item: BarItem) -> Option<&'a Ext<'a>> {
        self.exts.iter().find(|ext| item == BarItem::Extension(ext.id))
    }
}

/// Something of the sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    /// One of what is offered, by its place.
    Item(usize),
    /// The set the toolbar comes with.
    Default,
    Done,
}

/// One of what is offered.
#[derive(Clone, Debug)]
pub(super) struct Offer {
    pub item: BarItem,
    /// All of it, and the item itself.
    pub cell: RectF,
    pub art: RectF,
    pub name: Vec<String>,
}

/// One of the set: itself, and the lines of its name from this line down.
#[derive(Clone, Debug)]
struct Named {
    item: BarItem,
    art: RectF,
    name: Vec<String>,
    under: RectF,
}

/// The set the toolbar comes with, as it is shown.
#[derive(Clone, Debug)]
enum Set {
    /// Each with its name, and where the line after the sidebar's button is.
    Named(Vec<Named>, Option<f32>),
    /// As a toolbar as narrow would have it, and the sidebar's button.
    Bare(Box<Placed>, Option<RectF>),
}

impl Default for Set {
    fn default() -> Self {
        Self::Named(Vec::new(), None)
    }
}

/// Where all of it is: the panel in the window, the rest from the panel's corner.
#[derive(Clone, Debug, Default)]
pub(super) struct Geom {
    pub panel: RectF,
    above: Vec<(String, RectF)>,
    /// What of the offers is seen, and how far they go under it.
    pub grid: RectF,
    pub offers: Vec<Offer>,
    pub most_scroll: f32,
    /// Clear over the first of them and under the last.
    rims: (f32, f32),
    below: Vec<(String, RectF)>,
    pub strip: RectF,
    set: Set,
    /// The line over the button.
    line: RectF,
    pub done: RectF,
}

impl Geom {
    /// What is at `(x, y)` of the window.
    pub(super) fn part_at(&self, x: f32, y: f32) -> Option<Part> {
        let (x, y) = (x - self.panel.x, y - self.panel.y);
        if self.done.contains(x, y) {
            return Some(Part::Done);
        }
        if self.strip.contains(x, y) {
            return Some(Part::Default);
        }
        let held = self.grid.contains(x, y).then(|| self.offers.iter().position(|offer| offer.cell.contains(x, y)))?;
        held.map(Part::Item)
    }

    /// Everything the arrows and Tab go through, in order.
    pub(super) fn parts(&self) -> Vec<Part> {
        (0..self.offers.len()).map(Part::Item).chain([Part::Default, Part::Done]).collect()
    }

    /// The one above or below the `n`th of what is offered, by where they are. None past the last row.
    pub(super) fn beside(&self, n: usize, down: bool) -> Option<usize> {
        let from = self.offers.get(n)?.cell;
        let rows = self.offers.iter().map(|offer| offer.cell.y).filter(|y| if down { *y > from.y } else { *y < from.y });
        let row = if down { rows.min_by(f32::total_cmp) } else { rows.max_by(f32::total_cmp) }?;
        let far = |offer: &Offer| (offer.cell.center_x() - from.center_x()).abs();
        self.offers.iter().enumerate().filter(|(_, offer)| offer.cell.y == row).min_by(|a, b| far(a.1).total_cmp(&far(b.1))).map(|(n, _)| n)
    }

    /// Where an item offered is in the window, for the picture of it that goes with the pointer.
    pub(super) fn in_window(&self, part: Part) -> Option<RectF> {
        let rect = match part {
            Part::Item(n) => self.offers.get(n)?.art,
            Part::Default => self.strip,
            Part::Done => self.done,
        };
        Some(RectF { x: rect.x + self.panel.x, y: rect.y + self.panel.y, ..rect })
    }

    /// Where the offers have to be scrolled to for `part` to be seen, from `scroll`.
    pub(super) fn scroll_to(&self, part: Part, scroll: f32) -> f32 {
        let Part::Item(n) = part else {
            return scroll;
        };
        let Some(cell) = self.offers.get(n).map(|offer| offer.cell) else {
            return scroll;
        };
        let over = cell.y - self.rims.0 - self.grid.y;
        let under = cell.bottom() + self.rims.1 - self.grid.bottom();
        // Of the two its top is the one to be seen.
        let by = if over < 0.0 { over } else { under.clamp(0.0, over) };
        (scroll + by).clamp(0.0, self.most_scroll)
    }
}

/// What is offered to a window of this kind, with the extensions that are on.
pub(super) fn offered(private: bool, develop: bool, exts: &[Ext<'_>]) -> Vec<BarItem> {
    let here = |item: &BarItem| match item {
        // A private window has no groups.
        BarItem::Groups => !private,
        // Safari's is offered only to who has the features for web developers on.
        BarItem::Button(BarButton::Inspector) => develop,
        _ => true,
    };
    let mut out: Vec<BarItem> = BarItem::PALETTE.into_iter().filter(here).collect();
    // The field is shown among them, though it never leaves the toolbar. In Safari's own order the
    // extensions come after it, and the spaces last.
    let spaces = out.iter().position(|item| item.repeats()).unwrap_or(out.len());
    let exts = exts.iter().filter(|_| !private).map(|ext| BarItem::Extension(ext.id));
    out.splice(spaces..spaces, [BarItem::Field].into_iter().chain(exts));
    out
}

/// What an item is called there. An extension has a name of its own.
pub(super) fn title_of(item: BarItem, t: &SonariStrings) -> &'static str {
    match item {
        BarItem::Sidebar => t.bar_item_sidebar,
        BarItem::Groups => t.groups_title,
        BarItem::BackForward => t.bar_item_arrows,
        BarItem::Privacy => t.privacy_report,
        BarItem::Extensions | BarItem::Extension(_) => t.pane_extensions,
        BarItem::Field => t.bar_item_field,
        BarItem::Home => t.homepage,
        BarItem::Downloads => t.downloads_title,
        BarItem::Favorites => t.sidebar_bookmarks,
        BarItem::Share => t.bar_item_share,
        BarItem::NewTab => t.menu_new_tab,
        BarItem::Overview => t.bar_item_overview,
        BarItem::Button(button) => name_of(button, t),
        BarItem::FlexibleSpace => t.bar_stretch,
        BarItem::Space => t.bar_space,
    }
}

/// How wide an item is by itself, in DIPs.
pub(super) fn width_of(item: BarItem) -> f32 {
    match item {
        BarItem::FlexibleSpace | BarItem::Space => SPACE_W,
        BarItem::BackForward => NAV_W,
        BarItem::Field => FIELD_W,
        // These symbols are wide, and a Mac's sheet has more of a button round them.
        BarItem::Button(BarButton::AutoFill) => ITEM + 5.0,
        BarItem::Home => ITEM + 3.0,
        BarItem::Button(BarButton::Mail | BarButton::FavoritesBar) => ITEM + 2.0,
        item => match hits_of(item).len() {
            0 | 1 => ITEM,
            many => ITEM * many as f32 + 3.0,
        },
    }
}

/// The set the toolbar comes with, as it is shown: with what is only there at times, with what goes
/// before the sidebar's button, which moves with the sidebar, and with these extensions.
fn set_of(kind: &Kind, exts: &[Ext<'_>]) -> Vec<BarItem> {
    let mut out = Vec::new();
    for &item in Toolbar::standard(kind).items() {
        match item {
            BarItem::Extensions => {
                out.extend(exts.iter().filter(|_| !kind.private).map(|ext| BarItem::Extension(ext.id)));
                continue;
            }
            BarItem::Sidebar if !kind.compact => out.push(BarItem::FlexibleSpace),
            BarItem::Share => out.push(BarItem::Downloads),
            _ => {}
        }
        out.push(item);
    }
    out
}

/// Where items as wide as `widths` go in lines of `inner`, as AppKit's flow layout has them: what is
/// left of a line goes between its items, and the last line has them as far apart as a full one.
fn flow(widths: &[f32], inner: f32, least: f32, cell: f32) -> Vec<(usize, f32)> {
    let mut lines: Vec<(usize, usize, f32)> = Vec::new();
    for (n, wide) in widths.iter().enumerate() {
        match lines.last_mut() {
            Some((from, to, sum)) if *sum + wide + least * (n - *from) as f32 <= inner + 0.5 => (*to, *sum) = (n + 1, *sum + wide),
            _ => lines.push((n, n + 1, *wide)),
        }
    }
    let full = (((inner + least) / (cell + least)).floor()).max(1.0);
    let apart = if full > 1.0 { (inner - full * cell) / (full - 1.0) } else { 0.0 };
    let last = lines.len().saturating_sub(1);
    let mut out = Vec::with_capacity(widths.len());
    for (line, (from, to, sum)) in lines.into_iter().enumerate() {
        let gap = if to - from > 1 { (inner - sum) / (to - from - 1) as f32 } else { 0.0 };
        let gap = if line == last { gap.min(apart) } else { gap };
        // One by itself in a narrow window is in the middle.
        let mut x = if full > 1.0 { 0.0 } else { (inner - sum) * 0.5 };
        for wide in &widths[from..to] {
            out.push((line, x));
            x += wide + gap;
        }
    }
    out
}

/// `name` in two lines, the longer of them as short as can be.
fn halved(name: &str, measure: &mut dyn FnMut(&str) -> f32) -> Vec<String> {
    let mut best = (measure(name), vec![name.to_string()]);
    for (at, _) in name.match_indices(' ') {
        let two = [&name[..at], &name[at + 1..]];
        let wide = measure(two[0]).max(measure(two[1]));
        if wide < best.0 {
            best = (wide, two.map(str::to_string).to_vec());
        }
    }
    best.1
}

/// What the sheet is laid out for.
pub(super) struct Ask<'a> {
    pub told: Told<'a>,
    pub offers: &'a [BarItem],
    pub kind: &'a Kind,
    pub scroll: f32,
    /// The window, and where its toolbar ends.
    pub window: (f32, f32),
    pub below: f32,
    pub s: f32,
}

pub(super) fn geometry(text: &mut TextEngine, ask: &Ask<'_>) -> Geom {
    let (s, t) = (ask.s, ask.told.t);
    let round = |dips: f32| (dips * s).round();
    let around = round(AROUND);
    let small = (Typography::FOOTNOTE * s).round();
    let body = (Typography::BODY * s).round();
    let pad = round(PAD);
    let room = (ask.window.0 - around * 2.0).max(round(NARROW_W));
    let groups_w = groups_width(text, t, s);
    let own = |item: BarItem| if item == BarItem::Groups { groups_w } else { round(width_of(item)) };

    // As wide as the set is, as the toolbar would have it with a name under each.
    let laid = named_set(text, ask, room - pad * 2.0, &own);
    let width = laid.as_ref().map_or(round(BARE_W), |(wide, ..)| wide + pad * 2.0).max(round(LEAST_W)).min(room).round();
    let inner = width - pad * 2.0;

    let line = round(LINE);
    let mut words = |said: &str, y: &mut f32| -> Vec<(String, RectF)> {
        let lines = super::dialog::wrap(said, inner, 3, &mut |w| text.measure_width(w, FontFace::Regular, body));
        let at = |(n, words): (usize, String)| (words, RectF::new(pad, *y + line * n as f32, inner, line));
        let out: Vec<_> = lines.into_iter().enumerate().map(at).collect();
        *y += line * out.len() as f32;
        out
    };
    let mut y = round(OVER);
    let above = words(t.bar_drag, &mut y);
    y += round(APART);
    let mut after = 0.0;
    let mut below = words(t.bar_drag_default, &mut after);

    // Each as wide as it has to be for its name not to be cut.
    let steps = ((CELL_MOST - CELL_W) / CELL_STEP) as usize;
    let side = if width >= round(LEAST_W) { pad + ((CELL_W - MOST_ARE) * 0.5 * s).round() } else { pad };
    let across = width - side * 2.0;
    let cells: Vec<(f32, Vec<String>)> = ask
        .offers
        .iter()
        .map(|&item| {
            if let Some(ext) = ask.told.ext(item) {
                // Whatever its author called it has the room of two lines.
                let wide = round(CELL_MOST).min(across);
                let (first, second) = text.two_lines(ext.name, FontFace::Regular, small, wide);
                let lines: Vec<String> = [first, second].into_iter().filter(|line| !line.is_empty()).collect();
                let said = lines.iter().map(|line| text.measure_width(line, FontFace::Regular, small)).fold(0.0, f32::max).ceil();
                return (said.max(round(CELL_W)).min(wide), lines);
            }
            let name = title_of(item, t);
            let mut fits = |wide: f32| name_lines(name, wide, &mut |w| text.measure_width(w, FontFace::Regular, small));
            let mut wide = round(CELL_W);
            let mut lines = fits(wide);
            for n in 1..=steps {
                if lines.len() <= 2 && !cuts_a_word(&lines, name) {
                    break;
                }
                wide = round(CELL_W + CELL_STEP * n as f32);
                lines = fits(wide);
            }
            // One that is wider than that by itself has the room for more of its name.
            if own(item) > wide {
                wide = own(item).min(across);
                lines = fits(wide);
            }
            (wide.min(across), lines)
        })
        .collect();
    let widths: Vec<f32> = cells.iter().map(|(wide, _)| *wide).collect();
    let places = flow(&widths, across, round(BETWEEN), round(CELL_W));
    let item_h = round(ITEM);
    let row_h = item_h + round(OVER_NAME) + round(NAME_H);
    let step = row_h + round(ROWS_APART);
    let rows = places.last().map_or(1, |(row, _)| row + 1);
    let (over_rows, under_rows) = (round(OVER_ROWS), round(UNDER_ROWS));
    let all = over_rows + step * rows as f32 - round(ROWS_APART) + under_rows;

    let strip_h = match &laid {
        Some((_, _, lines)) => round(STRIP_H) + round(NAME_LINE) * (*lines as f32 - 1.0),
        None => round(BARE_H),
    };
    let hair = s.round().max(1.0);
    let done_h = round(DONE_H);
    let foot = round(APART) + after + round(APART) + strip_h + round(OVER_LINE) + hair + round(UNDER_LINE) + done_h + round(UNDER);
    let most_h = (ask.window.1 - ask.below - around).max(y + over_rows + row_h + foot);
    let seen = all.min(most_h - y - foot).max(over_rows + row_h);
    let most_scroll = (all - seen).max(0.0);
    let scroll = ask.scroll.clamp(0.0, most_scroll).round();
    let grid = RectF::new(0.0, y, width, seen);
    let offers = ask
        .offers
        .iter()
        .zip(cells)
        .zip(places)
        .map(|((&item, (wide, name)), (row, x))| {
            let cell = RectF::new((side + x).round(), y + over_rows + step * row as f32 - scroll, wide, row_h);
            let own = own(item).min(wide);
            Offer { item, cell, art: RectF::new((cell.center_x() - own * 0.5).round(), cell.y, own, item_h), name }
        })
        .collect();
    y += seen + round(APART);
    for (_, rect) in &mut below {
        rect.y += y;
    }
    y += after + round(APART);

    let strip = RectF::new(pad, y, inner, strip_h);
    let set = match laid {
        Some((wide, named, _)) => {
            // Where it has more room than it takes, it is in the middle of that.
            let (dx, dy) = (strip.x + ((inner - wide) * 0.5).round(), strip.y);
            let moved = |rect: RectF| RectF { x: rect.x + dx, y: rect.y + dy, ..rect };
            match named {
                Set::Named(named, line) => {
                    Set::Named(named.into_iter().map(|one| Named { art: moved(one.art), under: moved(one.under), ..one }).collect(), line.map(|x| x + dx))
                }
                bare => bare,
            }
        }
        None => bare_set(ask, strip, s),
    };
    y += strip_h + round(OVER_LINE);
    let line = RectF::new(pad, y, inner, hair);
    y += hair + round(UNDER_LINE);
    let done_w = round(DONE_W).max((text.measure_width(t.find_done, FontFace::Regular, body) + 28.0 * s).round());
    let done = RectF::new(pad + inner - done_w, y, done_w, done_h);
    let panel = RectF::new(((ask.window.0 - width) * 0.5).round(), ask.below.round(), width, y + done_h + round(UNDER));
    Geom { panel, above, grid, offers, most_scroll, rims: (over_rows, under_rows), below, strip, set, line, done }
}

/// The word on the button of the profile and its groups, and what is around it.
fn groups_width(text: &mut TextEngine, t: &SonariStrings, s: f32) -> f32 {
    (text.measure_width(t.bar_profile, FontFace::Semibold, (Typography::BODY * s).round()) + 49.0 * s).round()
}

/// The set with a name under each, from the corner of its box, in no more than `room`: how wide the box
/// is, what is in it, and how many lines the names have. Of many extensions only the first are shown,
/// as many as there is room for. None where there is no room even without them.
fn named_set(text: &mut TextEngine, ask: &Ask<'_>, room: f32, own: &dyn Fn(BarItem) -> f32) -> Option<(f32, Set, usize)> {
    let (s, t) = (ask.s, ask.told.t);
    let round = |dips: f32| (dips * s).round();
    let small = (Typography::FOOTNOTE * s).round();
    let most = if ask.kind.private { 0 } else { ask.told.exts.len() };
    for (shown, lines, least) in (0..=most).rev().flat_map(|shown| [(shown, 1, FIELD_LEAST), (shown, 2, FIELD_SHORT)]) {
        let items = set_of(ask.kind, &ask.told.exts[..shown]);
        let after_sidebar = items.iter().position(|item| *item == BarItem::Sidebar).filter(|_| !ask.kind.compact);
        let names: Vec<Vec<String>> = items
            .iter()
            .map(|item| match ask.told.ext(*item) {
                // Whatever its author called it has no more room than this.
                Some(ext) if lines == 1 => vec![text.ellipsize(ext.name, FontFace::Regular, small, round(EXT_NAME_W))],
                Some(ext) => {
                    let (first, second) = text.two_lines(ext.name, FontFace::Regular, small, round(EXT_NAME_W));
                    [first, second].into_iter().filter(|line| !line.is_empty()).collect()
                }
                None if lines == 1 => vec![title_of(*item, t).to_string()],
                None => halved(title_of(*item, t), &mut |w| text.measure_width(w, FontFace::Regular, small)),
            })
            .collect();
        let said: Vec<f32> = names.iter().map(|name| name.iter().map(|line| text.measure_width(line, FontFace::Regular, small)).fold(0.0, f32::max).ceil()).collect();
        let wide = |n: usize, field: f32| match items[n] {
            BarItem::Field => (field + round(BY_FIELD)).max(said[n] + round(BY_NAME)),
            item => (own(item) + round(BY_ITEM)).max(said[n] + round(BY_NAME)),
        };
        let all = |field: f32| (0..items.len()).map(|n| wide(n, field)).sum::<f32>() + round(STRIP_ENDS) * 2.0 + after_sidebar.map_or(0.0, |_| round(BY_SIDEBAR));
        let field = (round(FIELD_W) - (all(round(FIELD_W)) - room).max(0.0)).floor();
        if field < round(least) || all(field) > room + 0.5 {
            continue;
        }
        let (top, under) = (round(STRIP_OVER), round(STRIP_NAMES));
        let (mut x, mut line) = (round(STRIP_ENDS), None);
        let mut out = Vec::with_capacity(items.len());
        for (n, (&item, name)) in items.iter().zip(names).enumerate() {
            let cell = wide(n, field);
            let own = if item == BarItem::Field { field } else { own(item) };
            out.push(Named { item, art: RectF::new((x + (cell - own) * 0.5).round(), top, own, round(ITEM)), name, under: RectF::new(x, under, cell, round(NAME_LINE)) });
            x += cell;
            if after_sidebar == Some(n) {
                line = Some((x + round(BY_SIDEBAR) * 0.5).floor());
                x += round(BY_SIDEBAR);
            }
        }
        return Some((all(field), Set::Named(out, line), lines));
    }
    None
}

/// The set on `strip` as a toolbar as narrow would have it.
fn bare_set(ask: &Ask<'_>, strip: RectF, s: f32) -> Set {
    let round = |dips: f32| (dips * s).round();
    let set = Toolbar::standard(ask.kind);
    let (edge, item_h) = (round(8.0), round(ITEM));
    let top = strip.y + ((strip.height - item_h) * 0.5).round();
    let sidebar = set.has(BarItem::Sidebar).then(|| RectF::new(strip.x + edge, top, item_h, item_h));
    let room = Room {
        s,
        top,
        from: sidebar.map_or(strip.x + edge, |r| r.right() + round(GAP)),
        end: strip.right() - edge,
        middle: strip.center_x(),
        window: strip.width,
        tabs: ask.kind.compact,
        count: 0.0,
        picker: set.has(BarItem::Groups).then_some((item_h, item_h)),
    };
    Set::Bare(Box::new(bar_place::choose(set.items(), &room).placed(&room)), sidebar)
}

/// How the sheet is now.
pub(super) struct Look<'a> {
    pub told: Told<'a>,
    pub palette: &'a ThemeTokens,
    /// What the toolbar has.
    pub there: &'a Toolbar,
    /// The button is held down, with the pointer on it.
    pub pressed: bool,
    /// The one the keys are on.
    pub focus: Option<Part>,
    /// What goes with the pointer is not here too.
    pub away: Option<Part>,
    pub s: f32,
}

/// `ink`, black or white, as strong as `dark` or as `light` where the sheet is that.
fn ink_of(palette: &ThemeTokens, dark: f32, light: f32) -> u32 {
    if palette.dark { with_alpha(0xFFFF_FFFF, dark) } else { with_alpha(0xFF00_0000, light) }
}

/// The outline of a space in the toolbar, which has nothing else to show.
pub(super) fn draw_space(canvas: &mut Canvas<'_>, rect: RectF, dark: bool, much: f32, s: f32) {
    let line = if dark { with_alpha(0xFFFF_FFFF, 0.243 * much) } else { with_alpha(0xFF00_0000, 0.22 * much) };
    let hair = s.round().max(1.0);
    let rect = RectF::new(rect.x.round(), rect.y.round(), rect.width.round(), rect.height.round());
    canvas.fill_rect(RectF { height: hair, ..rect }, line);
    canvas.fill_rect(RectF { y: rect.bottom() - hair, height: hair, ..rect }, line);
    for x in [rect.x, rect.right() - hair] {
        canvas.fill_rect(RectF::new(x, rect.y + hair, hair, rect.height - hair * 2.0), line);
    }
}

/// A space as it is offered, in its room: its box, and the arrow of one that stretches.
fn draw_space_offered(canvas: &mut Canvas<'_>, rect: RectF, stretches: bool, dark: bool, much: f32, s: f32) {
    let left = (rect.center_x() - SPACE_W * s * 0.5).round();
    let (x, y, w, h) = SPACE_BOX;
    let within = RectF::new(left + (x * s).round(), rect.y + (y * s).round(), (w * s).round(), (h * s).round());
    draw_space(canvas, within, dark, much, s);
    if !stretches {
        return;
    }
    let ink = if dark { with_alpha(0xFFFF_FFFF, 0.376 * much) } else { with_alpha(0xFF00_0000, 0.341 * much) };
    let hair = s.round().max(1.0);
    let top = within.y + ((within.height - hair) * 0.5).round();
    let middle = top + hair * 0.5;
    let (long, half) = (6.0 * s, 2.5 * s);
    for (tip, way) in [(within.x + hair, 1.0f32), (within.right() - hair, -1.0)] {
        let base = tip + way * long;
        let head = RectF::new(tip.min(base) - 1.0, middle - half - 1.0, long + 2.0, half * 2.0 + 2.0);
        canvas.fill_sdf(head, ink, |x, y| {
            let along = (x - tip) * way;
            (((y - middle).abs() * long - along * half) / long.hypot(half)).max(along - long)
        });
        // The rest of it is whole for a little, then dots.
        let shaft = 3.0 * s;
        let from = base.min(base + way * shaft).round();
        canvas.fill_rect(RectF::new(from, top, shaft.round(), hair), ink);
    }
    let (from, to) = (within.x + hair + (long + 3.0 * s).round(), within.right() - hair - (long + 3.0 * s).round());
    let mut x = from + hair;
    while x + hair <= to {
        canvas.fill_rect(RectF::new(x, top, hair, hair), ink);
        x += hair * 2.0;
    }
}

/// How strong what is drawn on an item is: its symbol, and the line between two; and how much of a
/// symbol is laid once more, which makes its strokes as heavy as those of a Mac's set are.
#[derive(Clone, Copy)]
struct Inks {
    sign: f32,
    between: f32,
    again: f32,
}

const OFFERED: Inks = Inks { sign: crate::mac_menu::LABEL_ALPHA, between: 0.24, again: 0.0 };
const IN_THE_SET: Inks = Inks { sign: 1.0, between: 0.45, again: 0.5 };

/// What an item lies on, whatever is behind the sheet.
fn ground_of(dark: bool) -> u32 {
    if dark { 0xFF1C_1C1C } else { 0xFFFB_FBFB }
}

impl Scene {
    /// The symbol of `hit` in `rect`, as the toolbar has it.
    pub(super) fn draw_bar_hit(&mut self, canvas: &mut Canvas<'_>, hit: Hit, rect: RectF, ink: u32, s: f32) {
        let icon = match hit {
            Hit::Sidebar => Icon::Sidebar,
            Hit::TabGroups => Icon::Chevron,
            Hit::Back => Icon::Back,
            Hit::Forward => Icon::Forward,
            Hit::Home => Icon::Home,
            Hit::Share => Icon::Share,
            Hit::NewTab => Icon::NewTab,
            Hit::Overview => Icon::Overview,
            Hit::Downloads => Icon::Downloads,
            Hit::Extension(_) => Icon::Extensions,
            Hit::Bar(part) => return self.draw_bar_sign(canvas, part, rect, ink, (false, 0.0), s),
            Hit::Favorites => return marks::star_list(canvas, rect.center_x(), rect.center_y(), 18.8 * s, ink),
            Hit::Privacy => return draw_shield(canvas, rect, ink, s),
            _ => return,
        };
        self.marks.draw(canvas, icon, rect.x, rect.y, ink, s);
    }

    /// `item` in `rect` as it goes with the pointer, on a ground already there.
    pub(super) fn draw_bar_item(&mut self, canvas: &mut Canvas<'_>, item: BarItem, rect: RectF, told: Told<'_>, dark: bool, s: f32) {
        self.draw_item(canvas, item, rect, told, (dark, 1.0, OFFERED), s);
    }

    /// `item` in `rect` in the colours of the sheet, `much` of it.
    fn draw_item(&mut self, canvas: &mut Canvas<'_>, item: BarItem, rect: RectF, told: Told<'_>, (dark, much, inks): (bool, f32, Inks), s: f32) {
        if item.repeats() {
            return draw_space_offered(canvas, rect, item == BarItem::FlexibleSpace, dark, much, s);
        }
        let ink = |strong: f32| with_alpha(if dark { 0xFFFF_FFFF } else { 0xFF00_0000 }, strong * much);
        if dark {
            // A thin darker line goes round it.
            let line = s.round().max(1.0);
            let round = RectF::new(rect.x - line, rect.y - line, rect.width + line * 2.0, rect.height + line * 2.0);
            canvas.fill_rounded_rect(round, round.height * 0.5, with_alpha(0xFF00_0000, 0.4 * much));
        }
        canvas.fill_rounded_rect(rect, rect.height * 0.5, with_alpha(ground_of(dark), much));
        let side = (ITEM * s).round();
        let body = (Typography::BODY * s).round();
        let t = told.t;
        if let Some(face) = told.ext(item).and_then(|ext| ext.face) {
            // In its own colours: there is no page here that it may read or not.
            let ink = with_alpha(ink(1.0), inks.sign);
            return super::extension_buttons::draw_face(canvas, rect, 1.0, face, (ink, ink), true, false, much);
        }
        match item {
            BarItem::Field => {
                let sign = (18.0 * s).round();
                let gap = (4.0 * s).round();
                let room = rect.width - 24.0 * s - sign - gap;
                if room < 24.0 * s {
                    return;
                }
                let said = self.text.ellipsize(t.address_placeholder, FontFace::Semibold, body, room);
                let wide = self.text.measure_width(&said, FontFace::Semibold, body);
                let x = (rect.center_x() - (sign + gap + wide) * 0.5).round();
                self.sign(canvas, cup::GLOBE, sign, x + sign * 0.5, rect.center_y(), ink(0.68));
                self.text.draw_text_in_rect(canvas, &said, RectF::new(x + sign + gap, rect.y, wide + 2.0 * s, rect.height), FontFace::Semibold, body, ink(0.42));
            }
            BarItem::Groups if rect.width > side * 1.5 => {
                let words = RectF::new(rect.x + (17.5 * s).round(), rect.y, rect.width - 49.0 * s + 2.0 * s, rect.height);
                self.text.draw_text_in_rect(canvas, t.bar_profile, words, FontFace::Semibold, body, ink(inks.sign));
                let (cx, cy) = (rect.right() - 19.0 * s, rect.center_y() + 0.4 * s);
                for way in [-1.0, 1.0] {
                    marks::stroke(canvas, (cx + way * 4.1 * s, cy - 2.05 * s), (cx, cy + 2.05 * s), 1.5 * s, ink(inks.sign));
                }
            }
            _ => {
                let hits = hits_of(item);
                // Two have a line between them, and the first and the last are as far in from their ends.
                let between = rect.width - side * hits.len() as f32;
                let step = if hits.len() > 1 { side + between / (hits.len() - 1) as f32 } else { 0.0 };
                let first = if hits.len() > 1 { rect.x } else { rect.x + (between * 0.5).round() };
                let (hair, tall) = (s.round().max(1.0), (20.0 * s).round());
                for n in 1..hits.len() {
                    let x = (first + step * n as f32 - (step - side) * 0.5 - hair * 0.5).round();
                    canvas.fill_rect(RectF::new(x, (rect.center_y() - tall * 0.5).round(), hair, tall), ink(inks.between));
                }
                // Two stand a little nearer to the line than to their ends.
                let (last, nearer) = (hits.len() - 1, if hits.len() == 2 { s.round().max(1.0) } else { 0.0 });
                let again = if item == BarItem::BackForward { inks.again * 2.0 } else { inks.again };
                for (n, hit) in hits.into_iter().enumerate() {
                    let by = if n == 0 { nearer } else if n == last { -nearer } else { 0.0 };
                    let at = RectF::new((first + step * n as f32 + by).round(), rect.y, side, side);
                    self.draw_bar_hit(canvas, hit, at, ink(inks.sign), s);
                    if again > 0.0 {
                        self.draw_bar_hit(canvas, hit, at, ink(inks.sign * again), s);
                    }
                }
            }
        }
    }

    /// The set the toolbar comes with, on `strip`, from `(x, y)` of what it was laid out in.
    pub(super) fn draw_bar_set(&mut self, canvas: &mut Canvas<'_>, geom: &Geom, (x, y): (f32, f32), palette: &ThemeTokens, told: Told<'_>, s: f32) {
        let from = |rect: RectF| RectF { x: rect.x - x, y: rect.y - y, ..rect };
        let dark = palette.dark;
        canvas.fill_rounded_rect(from(geom.strip), STRIP_ROUND * s, ink_of(palette, 0.031, 0.031));
        match &geom.set {
            Set::Named(items, line) => {
                let small = (Typography::FOOTNOTE * s).round();
                let hair = s.round().max(1.0);
                if let Some(at) = line {
                    let tall = (SIDEBAR_LINE * s).round();
                    let top = geom.strip.y + ((STRIP_OVER + ITEM * 0.5) * s).round() - tall * 0.5;
                    canvas.fill_rect(from(RectF::new(*at, top.round(), hair, tall)), palette.separator);
                }
                for one in items {
                    self.draw_item(canvas, one.item, from(one.art), told, (dark, 1.0, IN_THE_SET), s);
                    self.draw_name(canvas, &one.name, from(one.under), small, name_ink(palette, 1.0));
                }
            }
            Set::Bare(set, sidebar) => {
                let ground = ground_of(dark);
                let ink = ink_of(palette, 1.0, 1.0);
                for rect in set.capsules.iter().chain([&set.nav, &set.field]).chain(sidebar).chain(&set.picker).filter(|r| r.width > 0.0) {
                    canvas.fill_rounded_rect(from(*rect), rect.height * 0.5, ground);
                }
                for cell in &set.cells {
                    self.draw_bar_hit(canvas, cell.hit, from(cell.rect), ink, s);
                }
                for (hit, rect) in [(Hit::Sidebar, *sidebar), (Hit::TabGroups, set.picker)] {
                    if let Some(rect) = rect {
                        self.draw_bar_hit(canvas, hit, from(rect), ink, s);
                    }
                }
                let field = from(set.field);
                if field.width > 60.0 * s {
                    self.draw_item(canvas, BarItem::Field, field, told, (dark, 1.0, IN_THE_SET), s);
                }
            }
        }
    }

    /// The lines of a name in the middle of `rect`, which is the first of them.
    fn draw_name(&mut self, canvas: &mut Canvas<'_>, name: &[String], rect: RectF, size: f32, ink: u32) {
        for (n, words) in name.iter().enumerate() {
            let rect = RectF { y: rect.y + rect.height * n as f32, ..rect };
            self.text.draw_text_centered(canvas, words, rect, FontFace::Regular, size, ink);
        }
    }

    pub(super) fn draw_customize(&mut self, canvas: &mut Canvas<'_>, geom: &Geom, look: &Look<'_>) {
        let (s, palette) = (look.s, look.palette);
        let body = (Typography::BODY * s).round();
        let small = (Typography::FOOTNOTE * s).round();
        for (words, rect) in geom.above.iter().chain(&geom.below) {
            self.text.draw_text_in_rect(canvas, words, *rect, FontFace::Regular, body, palette.primary);
        }
        let line = (NAME_LINE * s).round();
        let ring = with_alpha(palette.blue, 0.75);
        {
            let mut inside = canvas.with_clip(ClipRect::from_rect_f(geom.grid));
            for (n, offer) in geom.offers.iter().enumerate() {
                let part = Part::Item(n);
                if offer.cell.bottom() < geom.grid.y || offer.cell.y > geom.grid.bottom() {
                    continue;
                }
                let there = !offer.item.repeats() && (offer.item == BarItem::Field || look.there.has(offer.item));
                let much = if there { THERE } else { 1.0 };
                if look.away != Some(part) {
                    self.draw_item(&mut inside, offer.item, offer.art, look.told, (palette.dark, much, OFFERED), s);
                }
                if look.focus == Some(part) {
                    let round = if offer.item.repeats() { 4.0 * s } else { offer.art.height * 0.5 };
                    inside.focus_ring(offer.art, round, ring, s);
                }
                let under = RectF::new(offer.cell.x, offer.art.bottom() + (OVER_NAME * s).round(), offer.cell.width, line);
                self.draw_name(&mut inside, &offer.name, under, small, name_ink(palette, much));
            }
        }
        // There are more of them that way.
        let scrolled = geom.offers.first().map_or(0.0, |offer| geom.grid.y + (OVER_ROWS * s).round() - offer.cell.y);
        for (y, more) in [(geom.grid.y, scrolled > 0.5), (geom.grid.bottom(), geom.most_scroll - scrolled > 0.5)] {
            if more {
                canvas.fill_rect(RectF { y: y.round(), ..geom.line }, palette.separator);
            }
        }
        if look.away != Some(Part::Default) {
            self.draw_bar_set(canvas, geom, (0.0, 0.0), palette, look.told, s);
        }
        if look.focus == Some(Part::Default) {
            canvas.focus_ring(geom.strip, STRIP_ROUND * s, ring, s);
        }
        canvas.fill_rect(geom.line, palette.separator);
        canvas.fill_rounded_rect(geom.done, DONE_ROUND * s, done_of(palette));
        if look.pressed {
            canvas.fill_rounded_rect(geom.done, DONE_ROUND * s, with_alpha(0xFF00_0000, 0.12));
        }
        self.text.draw_text_centered(canvas, look.told.t.find_done, geom.done, FontFace::Regular, body, 0xFFFF_FFFF);
        if look.focus == Some(Part::Done) {
            canvas.focus_ring(geom.done, DONE_ROUND * s, ring, s);
        }
    }
}

/// What names are written with: a Mac's secondary label.
fn name_ink(palette: &ThemeTokens, much: f32) -> u32 {
    let dark = palette.dark;
    ink_of(palette, crate::mac_menu::secondary_alpha(dark) * much, crate::mac_menu::secondary_alpha(dark) * much)
}

/// The button's blue: a Mac's own accent, unless the user has one.
pub(super) fn done_of(palette: &ThemeTokens) -> u32 {
    if palette.blue & 0x00FF_FFFF == crate::mac_menu::accent(palette.dark) { 0xFF00_7AFF } else { palette.blue }
}

/// The Privacy Report's shield in a button's `rect`: as Safari's, its sides on whole pixels, and a
/// little lower than the middle.
pub(super) fn draw_shield(canvas: &mut Canvas<'_>, rect: RectF, ink: u32, s: f32) {
    let wide = 13.6 * s;
    let cx = (rect.center_x() - wide * 0.5).round() + wide * 0.5;
    marks::shield(canvas, cx, rect.center_y() + 0.73 * s, wide, 16.5 * s, 1.39 * s, ink);
}

/// `name` in lines no wider than `wide`. A word too long for one goes on after its hyphen, as those that
/// German makes of two.
fn name_lines(name: &str, wide: f32, measure: &mut dyn FnMut(&str) -> f32) -> Vec<String> {
    let parted: Vec<String> = name.split(' ').map(|word| if word.contains('-') && measure(word) > wide { word.replace('-', "- ") } else { word.to_string() }).collect();
    let parted = parted.join(" ");
    let lines = super::dialog::wrap(&parted, wide, 3, measure);
    if parted == name { lines } else { lines.iter().map(|line| line.replace("- ", "-")).collect() }
}

/// Whether a word of `name` goes from one of its `lines` to the next with nothing to tell it.
fn cuts_a_word(lines: &[String], name: &str) -> bool {
    let whole = lines.iter().fold(String::new(), |whole, line| if whole.is_empty() || whole.ends_with('-') { whole + line } else { whole + " " + line });
    whole != name
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::Language;

    fn text() -> TextEngine {
        use shell_ports::FontSourcePort;
        TextEngine::from_system_fonts(&crate::finder_fonts::Win32FontSource.load_ui_fonts())
    }

    const EXTS: [Ext<'static>; 3] = [
        Ext { id: "a", name: "Bitwarden", face: None },
        Ext { id: "b", name: "A Most Useful Blocker of Advertisements and Trackers for Everybody", face: None },
        Ext { id: "c", name: "Pneumonoultramicroscopicsilicovolcanoconiosis", face: None },
    ];

    fn told(lang: Language) -> Told<'static> {
        Told { t: shell_core::sonari_strings_in(lang), exts: &EXTS }
    }

    fn laid(text: &mut TextEngine, lang: Language, window: (f32, f32), scroll: f32, kind: &Kind, s: f32) -> Geom {
        let offers = offered(kind.private, true, &EXTS);
        let window = (window.0 * s, window.1 * s);
        geometry(text, &Ask { told: told(lang), offers: &offers, kind, scroll, window, below: 52.0 * s, s })
    }

    #[test]
    fn no_name_is_cut_in_the_middle_of_a_word() {
        let mut text = text();
        for lang in Language::ALL {
            let t = shell_core::sonari_strings_in(lang);
            for s in [1.0, 1.25, 1.5, 2.0] {
                let geom = laid(&mut text, lang, (1280.0, 800.0), 0.0, &Kind::default(), s);
                for offer in geom.offers.iter().filter(|offer| !matches!(offer.item, BarItem::Extension(_))) {
                    assert!(offer.name.len() <= 2 && !cuts_a_word(&offer.name, title_of(offer.item, t)), "{lang:?} {s}: {:?}", offer.name);
                }
            }
        }
        let mut measure = |text: &str| text.chars().count() as f32;
        assert_eq!(name_lines("Website-Einstellungen", 14.0, &mut measure), ["Website-", "Einstellungen"]);
        assert_eq!(name_lines("Seite per E-Mail senden", 14.0, &mut measure).join(" "), "Seite per E-Mail senden");
        assert!(cuts_a_word(&["Website-Einstellun".into(), "gen".into()], "Website-Einstellungen"));
    }

    #[test]
    fn all_of_it_is_in_the_panel_and_the_panel_in_the_window() {
        let mut text = text();
        for lang in Language::ALL {
            for (window, s) in [((1280.0, 800.0), 1.0), ((900.0, 620.0), 1.5), ((640.0, 460.0), 2.0), ((420.0, 420.0), 1.0)] {
                let geom = laid(&mut text, lang, window, 0.0, &Kind::default(), s);
                assert!(geom.panel.x >= 0.0 && geom.panel.right() <= window.0 * s, "{lang:?} {window:?}");
                assert!(geom.panel.y >= 52.0 * s && geom.panel.bottom() <= window.1 * s, "{lang:?} {window:?}: {}", geom.panel.bottom() / s);
                let inside = RectF::new(0.0, 0.0, geom.panel.width, geom.panel.height);
                for offer in &geom.offers {
                    assert!(offer.cell.x >= inside.x && offer.cell.right() <= inside.right() + 0.5);
                    assert!(offer.art.x >= offer.cell.x - 0.5 && offer.art.right() <= offer.cell.right() + 0.5, "{:?}", offer.item);
                    assert!(offer.name.len() <= 2, "{lang:?}: {:?}", offer.name);
                }
                assert!(geom.grid.bottom() < geom.strip.y && geom.strip.bottom() < geom.done.y && geom.done.bottom() < inside.bottom());
                let within = |rect: &RectF| rect.width <= 0.0 || (rect.x >= geom.strip.x && rect.right() <= geom.strip.right() + 0.5 && rect.y >= geom.strip.y && rect.bottom() <= geom.strip.bottom());
                match &geom.set {
                    Set::Named(items, line) => {
                        for one in items {
                            let all = RectF { height: one.under.height * one.name.len() as f32, ..one.under };
                            assert!(within(&one.art) && within(&all), "{lang:?} {window:?}: {one:?} in {:?}", geom.strip);
                        }
                        // Neither do two of them touch, nor the line and what is beside it.
                        assert!(items.windows(2).all(|two| two[0].under.right() <= two[1].under.x + 0.5 && two[0].art.right() < two[1].art.x));
                        assert!(line.is_none_or(|x| items.iter().all(|one| one.art.right() < x || one.art.x > x)));
                    }
                    Set::Bare(set, sidebar) => {
                        assert!(set.cells.iter().map(|cell| &cell.rect).chain(sidebar).chain([&set.field, &set.nav]).all(within), "{lang:?} {window:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn no_two_of_the_offers_touch() {
        let mut text = text();
        for s in [1.0, 1.25, 1.5, 2.0] {
            let geom = laid(&mut text, Language::PtBr, (1280.0, 800.0), 0.0, &Kind::default(), s);
            for (n, a) in geom.offers.iter().enumerate() {
                for b in &geom.offers[n + 1..] {
                    let apart = a.cell.right() <= b.cell.x || b.cell.right() <= a.cell.x || a.cell.bottom() <= b.cell.y || b.cell.bottom() <= a.cell.y;
                    assert!(apart, "{:?} and {:?} at {s}", a.item, b.item);
                }
            }
        }
    }

    #[test]
    fn in_a_low_window_the_offers_scroll_to_the_last_of_them() {
        let mut text = text();
        let kind = Kind::default();
        let geom = laid(&mut text, Language::EnUs, (700.0, 420.0), 0.0, &kind, 1.0);
        assert!(geom.most_scroll > 0.0);
        let last = Part::Item(geom.offers.len() - 1);
        let to = geom.scroll_to(last, 0.0);
        let geom = laid(&mut text, Language::EnUs, (700.0, 420.0), to, &kind, 1.0);
        let cell = geom.offers.last().unwrap().cell;
        assert!(cell.bottom() <= geom.grid.bottom() + 0.5 && cell.y >= geom.grid.y);
        assert_eq!(geom.scroll_to(Part::Item(0), to), 0.0, "and back");
        assert_eq!(geom.scroll_to(Part::Done, to), to);
        // What is scrolled out of sight is not there for the pointer.
        let first = geom.offers[0].cell;
        assert!(first.bottom() < geom.grid.y);
        assert_ne!(geom.part_at(geom.panel.x + first.center_x(), geom.panel.y + first.center_y()), Some(Part::Item(0)));
    }

    #[test]
    fn what_is_under_the_pointer_is_told_apart() {
        let mut text = text();
        let geom = laid(&mut text, Language::EnUs, (1280.0, 800.0), 0.0, &Kind::default(), 1.0);
        for part in geom.parts() {
            let rect = geom.in_window(part).unwrap();
            assert_eq!(geom.part_at(rect.center_x(), rect.center_y()), Some(part));
        }
        assert_eq!(geom.part_at(geom.panel.x + 2.0, geom.panel.y + 2.0), None);
    }

    /// The set has them too, as Safari's: as many as there is room for, and before the field.
    #[test]
    fn the_set_shows_the_extensions_it_comes_with() {
        let mut text = text();
        let shown = |geom: &Geom| match &geom.set {
            Set::Named(items, _) => items.iter().filter(|one| matches!(one.item, BarItem::Extension(_))).count(),
            Set::Bare(..) => 0,
        };
        for lang in Language::ALL {
            let wide = laid(&mut text, lang, (1900.0, 900.0), 0.0, &Kind::default(), 1.0);
            assert_eq!(shown(&wide), EXTS.len(), "{lang:?}");
            let Set::Named(items, _) = &wide.set else { panic!("{lang:?}: no room for the names") };
            let at = |item| items.iter().position(|one| one.item == item).unwrap();
            assert!(at(BarItem::Extension("c")) < at(BarItem::Field) && at(BarItem::BackForward) < at(BarItem::Extension("a")));
        }
        // As the window narrows they go one by one, and only then the names.
        let (mut last, mut fewer) = (EXTS.len(), false);
        for width in (600..=1900).rev().step_by(20) {
            let geom = laid(&mut text, Language::EnUs, (width as f32, 900.0), 0.0, &Kind::default(), 1.0);
            let now = shown(&geom);
            assert!(now <= last, "{width}: {now} after {last}");
            fewer |= now > 0 && now < EXTS.len();
            last = now;
        }
        assert!(fewer && last == 0);
        let private = Kind { private: true, ..Kind::default() };
        assert_eq!(shown(&laid(&mut text, Language::EnUs, (1900.0, 900.0), 0.0, &private, 1.0)), 0);
    }

    #[test]
    fn what_is_offered_goes_with_the_window() {
        let has = |list: &[BarItem], item| list.contains(&item);
        let plain = offered(false, false, &[]);
        assert!(!has(&plain, BarItem::Button(BarButton::Inspector)) && !plain.iter().any(|item| matches!(item, BarItem::Extension(_))));
        assert!(has(&plain, BarItem::Groups) && !has(&plain, BarItem::Downloads));
        let private = offered(true, true, &EXTS);
        assert!(!has(&private, BarItem::Groups) && has(&private, BarItem::Button(BarButton::Inspector)) && !has(&private, BarItem::Extension("a")), "no extension runs there");
        let all = offered(false, false, &EXTS);
        assert_eq!(all[all.len() - 7..], [BarItem::Privacy, BarItem::Field, BarItem::Extension("a"), BarItem::Extension("b"), BarItem::Extension("c"), BarItem::FlexibleSpace, BarItem::Space]);
        assert_eq!(plain.first(), Some(&BarItem::BackForward));
        assert_eq!(plain[plain.len() - 3..], [BarItem::Field, BarItem::FlexibleSpace, BarItem::Space], "the field and the spaces come last, as Safari's");
    }

    #[test]
    fn every_item_has_a_name_of_its_own() {
        for lang in Language::ALL {
            let t = shell_core::sonari_strings_in(lang);
            let all: Vec<BarItem> = BarItem::PALETTE.into_iter().chain([BarItem::Field, BarItem::Downloads]).collect();
            let names: std::collections::HashSet<_> = all.iter().map(|item| title_of(*item, t)).collect();
            assert_eq!(names.len(), all.len(), "{lang:?}");
        }
    }

    /// The places of the things of Safari's own on macOS 27.2, photographed at 100% with three rows of
    /// what it offers, from the sheet's top.
    /// The sheet of the Mac that was measured, which had no extensions.
    fn as_the_macs(text: &mut TextEngine, window: (f32, f32)) -> Geom {
        let (kind, offers) = (Kind::default(), offered(false, true, &[]));
        let told = Told { t: shell_core::sonari_strings_in(Language::EnUs), exts: &[] };
        geometry(text, &Ask { told, offers: &offers, kind: &kind, scroll: 0.0, window, below: 52.0, s: 1.0 })
    }

    #[test]
    fn it_is_measured_as_the_macs() {
        let mut text = text();
        let geom = as_the_macs(&mut text, (1320.0, 900.0));
        let (first, under) = (geom.above[0].1, geom.below[0].1);
        assert_eq!((first.x, first.y, first.height, geom.above.len(), geom.below.len()), (28.0, 17.0, 16.0, 1, 1));
        assert_eq!((geom.panel.y, geom.grid.y, geom.offers[0].cell.y), (52.0, 49.0, 53.0));
        // Each row is 78 under the one before, the last 20 over the end of them.
        let rows = geom.offers.iter().map(|offer| offer.cell.y as i32).collect::<std::collections::BTreeSet<_>>();
        let n = rows.len() as f32;
        assert!(rows.iter().zip(rows.iter().skip(1)).all(|(a, b)| b - a == 78), "{rows:?}");
        assert_eq!(geom.grid.height, 4.0 + 78.0 * n - 10.0 + 20.0);
        let past = geom.grid.bottom();
        assert_eq!((under.y, under.x), (past + 16.0, 28.0));
        assert_eq!((geom.strip.x, geom.strip.y, geom.strip.height), (28.0, past + 48.0, 78.0));
        assert_eq!((geom.line.y, geom.line.height), (past + 141.0, 1.0));
        assert_eq!((geom.done.y, geom.done.height, geom.done.width), (past + 159.0, 24.0, 72.0));
        assert_eq!((geom.done.right(), geom.panel.height), (geom.panel.width - 28.0, past + 203.0));
        assert_eq!(geom.strip.width + 56.0, geom.panel.width);
        // A row that is full goes from one side to the other, from 55.5 in for the edge of an item to be
        // near the words, and the last has its items under those of the first.
        let row = |y: f32| geom.offers.iter().filter(move |offer| offer.cell.y == y).collect::<Vec<_>>();
        let top = row(53.0);
        assert!((top[0].cell.x - 55.5).abs() <= 0.5 && (top.last().unwrap().cell.right() - (geom.panel.width - 55.5)).abs() <= 1.0, "{top:?}");
        assert!(geom.offers.iter().all(|offer| offer.art.height == 36.0 && offer.art.y == offer.cell.y));
        // The set is in one line, its names 53 under the top of its box. The field is as wide as there
        // where all of it has the room.
        let geom = as_the_macs(&mut text, (1700.0, 900.0));
        let Set::Named(items, Some(_)) = &geom.set else { panic!("{:?}", geom.set) };
        assert!(items.iter().all(|one| one.art.y == geom.strip.y + 14.0 && one.under.y == geom.strip.y + 53.0 && one.name.len() == 1));
        assert_eq!(items.iter().filter(|one| one.item.repeats()).count(), 3);
        assert!(items.iter().any(|one| one.item == BarItem::Field && one.art.width == 344.0));
    }

    /// AppKit's flow layout: full rows from side to side, and the last as far apart as they are.
    #[test]
    fn the_offers_flow_as_in_appkits_layout() {
        let cells = |n: usize| vec![100.0; n];
        let xs = |n: usize, inner: f32| flow(&cells(n), inner, 4.0, 100.0);
        // Safari's own: 11 in 1144, 104.4 from one to the next.
        let safari = xs(23, 1144.0);
        assert_eq!(safari.iter().filter(|(row, _)| *row == 0).count(), 11);
        assert!((safari[1].1 - 104.4).abs() < 0.01 && (safari[10].1 - 1044.0).abs() < 0.01 && safari[22] == (2, 0.0), "{safari:?}");
        // As wide as it is, one that is wider takes its room, and what is left goes between the others.
        let wide = flow(&[100.0, 344.0, 100.0], 600.0, 4.0, 100.0);
        assert_eq!(wide, [(0, 0.0), (0, 125.0), (0, 494.0)]);
        assert_eq!(flow(&[], 600.0, 4.0, 100.0), []);
        // Where only one fits it is in the middle.
        assert_eq!(xs(2, 150.0), [(0, 25.0), (1, 25.0)]);
    }

    #[test]
    fn the_keys_go_up_and_down_by_where_things_are() {
        let mut text = text();
        let geom = laid(&mut text, Language::EnUs, (1280.0, 800.0), 0.0, &Kind::default(), 1.0);
        let middle = |n: usize| geom.offers[n].cell.center_x();
        for n in 0..geom.offers.len() {
            if let Some(to) = geom.beside(n, true) {
                assert!(geom.offers[to].cell.y > geom.offers[n].cell.y);
                let nearer = geom.offers.iter().filter(|offer| offer.cell.y == geom.offers[to].cell.y).any(|offer| (offer.cell.center_x() - middle(n)).abs() + 0.5 < (middle(to) - middle(n)).abs());
                assert!(!nearer, "{n} to {to}");
            } else {
                assert_eq!(geom.offers[n].cell.y, geom.offers.last().unwrap().cell.y);
            }
            assert_eq!(geom.beside(n, false).is_none(), geom.offers[n].cell.y == geom.offers[0].cell.y);
        }
    }

    /// The colours of the photographs: what an item lies on is of one colour, whatever the glass is.
    #[test]
    fn what_is_drawn_has_the_macs_inks() {
        use shell_ports::FontSourcePort;
        let mut scene = Scene::new(&crate::finder_fonts::Win32FontSource.load_ui_fonts());
        for (dark, page, ground, box_) in [(true, 45u32, 28u32, 52u32), (false, 240, 251, 233)] {
            let palette = super::super::glass_layer::inks(super::super::material::dress(ThemeTokens::from_appearance(&shell_core::Appearance::default(), dark)));
            let geom = laid(&mut scene.text, Language::EnUs, (1320.0, 900.0), 0.0, &Kind::default(), 1.0);
            let there = Toolbar::of([]);
            let (w, h) = (geom.panel.width as usize, geom.panel.height as usize);
            let mut px = vec![0xFF00_0000 | (page * 0x0001_0101); w * h];
            let look = Look { told: told(Language::EnUs), palette: &palette, there: &there, pressed: false, focus: None, away: None, s: 1.0 };
            scene.draw_customize(&mut Canvas::new(&mut px, w, h), &geom, &look);
            let at = |x: f32, y: f32| px[y as usize * w + x as usize] >> 8 & 255;
            let near = |got: u32, want: u32| got.abs_diff(want) <= 2;
            let offer = &geom.offers[1].art;
            assert!(near(at(offer.x + 4.0, offer.center_y()), ground), "{}", at(offer.x + 4.0, offer.center_y()));
            assert!(near(at(geom.strip.x + 3.0, geom.strip.center_y()), box_), "{}", at(geom.strip.x + 3.0, geom.strip.center_y()));
            assert_eq!(at(geom.panel.width * 0.5, geom.panel.height - 6.0), page, "the glass is left as it is");
            assert_eq!(px[(geom.done.y as usize + 2) * w + geom.done.center_x() as usize] & 0x00FF_FFFF, done_of(&palette) & 0x00FF_FFFF);
        }
    }

    /// `MAKO_SETTINGS_SNAPSHOT_DIR=<dir> cargo test -p platform-windows --lib sonari_customize_snapshot -- --ignored`
    #[test]
    #[ignore = "writes PNGs to look at"]
    fn sonari_customize_snapshot() {
        use shell_ports::FontSourcePort;
        let dir = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let mut scene = Scene::new(&crate::finder_fonts::Win32FontSource.load_ui_fonts());
        for (dark, s, lang, window) in [
            (true, 1.0f32, Language::EnUs, (1320.0, 900.0)),
            (false, 1.0, Language::PtBr, (1320.0, 900.0)),
            (true, 1.0, Language::PtBr, (1251.0, 860.0)),
            (false, 1.5, Language::PtBr, (1251.0, 860.0)),
            (true, 2.0, Language::DeDe, (1251.0, 860.0)),
            (false, 1.0, Language::FrFr, (620.0, 480.0)),
            (true, 1.25, Language::EnUs, (820.0, 600.0)),
        ] {
            let palette = super::super::glass_layer::inks(super::super::material::dress(ThemeTokens::from_appearance(&shell_core::Appearance::default(), dark)));
            let geom = laid(&mut scene.text, lang, window, 0.0, &Kind::default(), s);
            let there = Toolbar::standard(&Kind::default());
            let (w, h) = (geom.panel.width as usize, geom.panel.height as usize);
            let mut px = vec![if dark { 0xFF2D_2D2D } else { 0xFFF0_F0F0 }; w * h];
            let look = Look {
                told: told(lang),
                palette: &palette,
                there: &there,
                pressed: false,
                focus: None,
                away: None,
                s,
            };
            scene.draw_customize(&mut Canvas::new(&mut px, w, h), &geom, &look);
            let rgb: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            let name = format!("sonari-customize-{lang:?}-{}-{}-{}.png", if dark { "dark" } else { "light" }, (s * 100.0) as u32, window.0 as u32);
            std::fs::write(dir.join(name), crate::test_png::encode_png(w as u32, h as u32, &rgb)).unwrap();
        }
    }
}
