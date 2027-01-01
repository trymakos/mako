//! Sonari's own surfaces, drawn by Sonari rather than by the engine: the Start Page and the sidebar
//! (Bookmarks, Reading List, History). Geometry and hit testing live here with the drawing, so a
//! click always lands on what was drawn.

use std::collections::HashMap;

use mako_ui::canvas::Canvas;
use mako_ui::color::with_alpha;
use mako_ui::cupertino as cup;
use mako_ui::geom::RectF;
use mako_ui::text::FontFace;
use mako_ui::tokens::{ThemeTokens as Palette, Typography};
use shell_core::IconBitmap;
use shell_core::sonari::display_address;
use shell_core::sonari::groups::GroupId;
use shell_core::sonari::settings::site_key;
use shell_core::sonari::start::WidgetId;
use shell_core::sonari::start::sections::StartSection;

use super::icon_ground;
use super::side_panel;
use super::scene::Scene;
use super::toolbar_marks::{Icon, ROOM};
use super::widgets::Part;

/// A page or place listed somewhere: what it is called and where it goes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Entry {
    pub title: String,
    pub url: String,
    /// A second line (a Reading List item's site), when there is one.
    pub detail: String,
    pub dimmed: bool,
    /// Its number, when it is a favorite.
    pub favorite: u64,
    /// A folder of Favorites, with the first pages in it (address and title) for its tile; and how
    /// many it has.
    pub folder: Option<Vec<(String, String)>>,
    pub count: usize,
}

impl Entry {
    pub(super) fn new(title: &str, url: &str) -> Self {
        let title = if title.trim().is_empty() {
            display_address(url)
        } else {
            title.trim().to_string()
        };
        Self {
            title,
            url: url.to_string(),
            ..Self::default()
        }
    }
}

/// Which section of the Start Page a tile or row belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Section {
    Favorites,
    Frequent,
    Reading,
    Closed,
}

/// The sidebar's lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SidebarList {
    #[default]
    Bookmarks,
    ReadingList,
    History,
}

/// Something clickable on one of Sonari's own surfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PageHit {
    Start(Section, usize),
    /// The tile of a tab in the overview, what closes it and its speaker; the tile for a new tab; and
    /// the search field, and what clears it.
    OverviewTab(usize),
    OverviewClose(usize),
    OverviewSound(usize),
    OverviewNew,
    OverviewSearch,
    OverviewClear,
    /// A line of the sidebar.
    Side(usize),
    /// The buttons of one: a Tab Group's menu, the chevron of a set's tabs, and what closes a tab.
    SideMore(usize),
    SideOpen(usize),
    SideClose(usize),
    /// The speaker of a tab there.
    SideSound(usize),
    /// The search of the list that is open there, and the halves under the Reading List's: all of
    /// it, or what was not read yet (`true`).
    SideFind,
    SideShow(bool),
    /// Something of the Downloads page.
    Download(super::downloads_page::PageItem),
    History(super::history_page::HistoryItem),
    /// Something of the Favorites page.
    Favorites(super::favorites_page::FavItem),
    /// The Start Page's search field (it hands over to the Smart Search field).
    StartSearch,
    /// The Start Page's Customize button, its Settings button, and its Add Shortcut tile.
    StartCustomize,
    StartAddShortcut,
    /// Something of a widget of the Start Page's; the dot of another of its pages.
    Widget(WidgetId, Part),
    StartPage(usize),
    /// On the page that is Safari's: a section, under all that is pressed in it; the words at the right
    /// of its title; and the Privacy Report in short.
    StartSection(StartSection),
    StartMore(StartSection),
    StartHistory,
    StartForget,
    StartReport,
    /// A button of the page that stands for one that did not come.
    Failure(super::errors::Press),
    /// What shows a locked private window's tabs again.
    Unlock,
}

impl PageHit {
    pub(super) const fn of_overview(self) -> bool {
        matches!(
            self,
            Self::OverviewTab(_) | Self::OverviewClose(_) | Self::OverviewSound(_) | Self::OverviewNew | Self::OverviewSearch | Self::OverviewClear
        )
    }
}

/// Which of the Start Page's parts are drawn: all of them, or only those that move with the page's
/// middle (kept as one picture while a bar slides), without the ones by its edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StartLayer {
    Whole,
    Middle,
}

/// The headings of the sidebar that close over what is under them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fold {
    Groups,
    Saved,
}

/// What a line of the sidebar is, as in Safari: the window's own tabs, the Tab Groups, and the
/// saved lists, each of which opens in the place of all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SideRow {
    Header,
    Fold(Fold),
    /// The name of the list that is open, with the way back, which stays at the top; and its search.
    Panel(SidebarList),
    Find,
    /// All of the Reading List, or what was not read yet.
    Which,
    /// The line of a set of tabs: a Tab Group's, or that of the window's own.
    Set(Option<GroupId>),
    /// A tab, by its number, in any of them.
    Tab { id: u64, pinned: bool, sound: Option<bool> },
    Saved(SidebarList),
    Item(SidebarList, usize),
    /// A favorite, by its number: a page, or a folder.
    Favorite(u64),
    /// Said under an open list, or folder, that holds nothing; in the middle when there is more to say.
    Nothing,
}

/// The symbol of a line of the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sign {
    Mark(Icon),
    /// The star of the Start Page's tab, smaller than a list's symbol.
    Star,
    /// One of the symbol font's.
    Letter(char),
    /// A profile's.
    Profile(shell_core::sonari::profiles::Symbol),
}

/// The lines of the sidebar as Safari has them, in DIPs: how far they are from its sides, how
/// high they are, and how far from their start the words, the middle of a symbol and the middle of
/// a site's icon inside a list are.
pub(super) const LINE_INSET: f32 = 10.0;
pub(super) const LINE: f32 = 32.0;
const LINE_WORDS: f32 = 40.0;
const LINE_SIGN: f32 = 21.0;
const LINE_SITE: f32 = 15.75;
/// Where the words of a line of an open list start.
const LIST_WORDS: f32 = 34.0;
/// From the end of a line to the start of the room its small chevron is in.
pub(super) const LINE_CHEVRON: f32 = 39.0;
/// From the end of a folder's line to the middle of its own, which is after how many are in it.
const FOLDER_CHEVRON: f32 = 10.3;

/// The line under the sidebar's buttons, or under a page's title: how much white there is in it, or
/// black in the light.
const HEADER_LINE: f32 = 0.07;

/// Where that line is: 52 points down as Safari has it, or 91 under a page's title.
fn header_line(area: RectF, geom: &SidebarGeom, lines: &[SideLine], s: f32) -> RectF {
    let wide = side_line(s);
    let up = if lines.first().is_some_and(|line| stays(line.row)) { wide } else { 0.0 };
    RectF::new(area.x, geom.list.y - up, area.width - wide, wide)
}

/// A line of the sidebar with what it shows.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SideLine {
    pub row: SideRow,
    pub entry: Entry,
    /// A symbol in place of the site's icon.
    pub glyph: Option<Sign>,
    pub selected: bool,
    pub expanded: bool,
    /// How many folders a favorite is inside.
    pub depth: usize,
    /// In DIPs.
    pub height: f32,
    /// A page with its picture: in how many lines its title is, and what it says of itself.
    pub large: Option<(u8, u8)>,
}

/// How far a line starts from the sidebar's own edge, in pixels at scale `s`.
/// The sidebar's colour, over what is seen through it: its own `tone`, or the one every sidebar has.
pub(super) fn side_sheet(tone: Option<u32>, dark: bool) -> u32 {
    tone.unwrap_or(if dark { super::night::dusk(super::material::tune().sidebar_sheet()) } else { 0xB4_E2E3E7 })
}

/// What is under the line that is chosen, when the sidebar has no keyboard.
pub(super) fn side_chosen(palette: &Palette) -> u32 {
    if palette.dark { with_alpha(0xFF_FFFFFF, 0.13) } else { with_alpha(palette.primary, 0.08) }
}

/// The ink of a heading, and of how many are in a folder.
pub(super) fn side_faint(palette: &Palette) -> u32 {
    if palette.dark { with_alpha(0xFF_FFFFFF, 0.35) } else { with_alpha(0xFF_000000, 0.42) }
}

/// How wide the line at the sidebar's edge is.
pub(super) fn side_line(s: f32) -> f32 {
    s.round().max(1.0)
}

pub(super) fn indent(line: &SideLine, s: f32) -> f32 {
    let dips = match line.row {
        // Past the sixth folder they stay in line: there would be no room left for the name.
        SideRow::Favorite(_) | SideRow::Nothing => 14.0 * line.depth.min(6) as f32,
        _ => 0.0,
    };
    dips * s
}

#[derive(Clone, Debug, Default)]
pub(super) struct SidebarGeom {
    pub rows: Vec<RectF>,
    pub list: RectF,
    pub height: f32,
    /// Where the first half under the Reading List's search ends: its words are as wide as they are.
    pub split: f32,
    s: f32,
}

/// The lines of `area` from `top` (under the marbles), scrolled by `scroll`.
pub(super) fn sidebar_geometry(area: RectF, top: f32, s: f32, lines: &[SideLine], scroll: f32) -> SidebarGeom {
    let whole = RectF::new(area.x, top, area.width, (area.bottom() - top).max(0.0));
    let mut list = whole;
    let mut y = top;
    let mut rows = Vec::with_capacity(lines.len());
    for (n, line) in lines.iter().enumerate() {
        // What stays at the top is not in what scrolls under it.
        if n > 0 && !stays(line.row) && stays(lines[n - 1].row) || n == 0 && !stays(line.row) {
            list = RectF { y, height: (whole.bottom() - y).max(0.0), ..whole };
            y -= scroll;
            if line.row == SideRow::Find {
                y += (side_panel::FIND_LEAD * s).round();
            }
        }
        // What is said in the middle of an empty list has all that is left of it.
        let rest = if side_panel::in_the_middle(line) { (whole.bottom() - y - scroll) / s - LAST } else { 0.0 };
        let h = line.height.max(rest) * s;
        let inset = (LINE_INSET * s).round();
        rows.push(RectF::new(area.x + inset, y, area.width - inset * 2.0, h.round()));
        y += h.round();
    }
    SidebarGeom {
        rows,
        list,
        height: y + scroll - list.y + LAST * s,
        split: area.center_x(),
        s,
    }
}

/// What is under the last line, in DIPs.
const LAST: f32 = 12.0;

/// Whether a line stays where it is as the others scroll.
fn stays(row: SideRow) -> bool {
    matches!(row, SideRow::Panel(_))
}

impl SidebarGeom {
    pub(super) fn hit(&self, x: f32, y: f32, lines: &[SideLine]) -> Option<PageHit> {
        if !self.list.contains(x, y) {
            let top = lines.iter().zip(&self.rows).enumerate().take_while(|(_, (line, _))| stays(line.row));
            return top.filter(|(_, (_, rect))| rect.contains(x, y)).find_map(|(n, (line, rect))| side_panel::top_part(line.row, n, *rect, (x, y), self.s));
        }
        let n = self.rows.iter().zip(lines).position(|(r, line)| r.contains(x, y) && !stays(line.row))?;
        let row = lines.get(n)?.row;
        if matches!(row, SideRow::Find | SideRow::Which) {
            return side_panel::find_part(row, self.rows[n], self.split, (x, y), self.s);
        }
        (!matches!(row, SideRow::Header | SideRow::Nothing)).then(|| super::group_side::part_at(row, n, self.rows[n], x))
    }
}

/// The first letter of a site's name, for its monogram.
pub(super) fn monogram(url: &str, title: &str) -> String {
    let site = site_key(url).unwrap_or_default();
    site.chars()
        .chain(title.chars())
        .find(|ch| ch.is_alphanumeric())
        .map(|ch| ch.to_uppercase().collect())
        .unwrap_or_default()
}

/// The corners of a favorite's tile, of its side: 20 of 72 in Safari 27.2.
const ENTRY_ROUND: f32 = 20.0 / 72.0;

impl Scene {
    /// A site's icon in `rect`, as on the Start Page.
    pub(super) fn draw_site_icon(
        &mut self,
        canvas: &mut Canvas<'_>,
        rect: RectF,
        url: &str,
        title: &str,
        icons: &HashMap<String, IconBitmap>,
        palette: &Palette,
    ) {
        self.draw_site_icon_round(canvas, rect, 0.22, (url, title), icons, palette);
    }

    /// The same with corners that are `round` of its side.
    fn draw_site_icon_round(
        &mut self,
        canvas: &mut Canvas<'_>,
        rect: RectF,
        round: f32,
        (url, title): (&str, &str),
        icons: &HashMap<String, IconBitmap>,
        palette: &Palette,
    ) {
        self.draw_site_tile_round(canvas, rect, (rect.height * round).round(), (url, title), icons, palette.dark);
    }

    /// The icon of `entry` beside its name, in a line or in the bar: too small for a plate, a
    /// site's fills `rect`.
    pub(super) fn draw_line_icon(&mut self, canvas: &mut Canvas<'_>, rect: RectF, entry: &Entry, icons: &HashMap<String, IconBitmap>, palette: &Palette) {
        if entry.folder.is_some() {
            let mask = self.glyphs.mask(cup::FOLDER, rect.height.round() as u32);
            canvas.blit_centered_mask(mask, rect.center_x(), rect.center_y(), palette.blue);
        } else if let Some(icon) = site_key(&entry.url).and_then(|key| icons.get(&key)) {
            icon_ground::draw(canvas, icon, rect, palette.dark, 1.0, false);
        } else {
            self.draw_site_icon(canvas, rect, &entry.url, &entry.title, icons, palette);
        }
    }

    /// The tile of `entry` in `rect`: its site's icon, or a folder's, which holds the icons of its
    /// first pages, as the Start Page of Safari shows them.
    pub(super) fn draw_entry_icon(&mut self, canvas: &mut Canvas<'_>, rect: RectF, entry: &Entry, icons: &HashMap<String, IconBitmap>, palette: &Palette) {
        let Some(pages) = &entry.folder else {
            return self.draw_site_icon_round(canvas, rect, ENTRY_ROUND, (&entry.url, &entry.title), icons, palette);
        };
        let side = rect.height;
        if pages.is_empty() {
            canvas.fill_rounded_rect(rect, (side * ENTRY_ROUND).round(), with_alpha(palette.primary, 0.08));
            let mask = self.glyphs.mask(cup::FOLDER, (side * 0.5).round() as u32);
            canvas.blit_centered_mask(mask, rect.center_x(), rect.center_y(), palette.blue);
            return;
        }
        let radius = (side * ENTRY_ROUND).round();
        canvas.fill_rounded_rect(rect, radius, with_alpha(palette.primary, if palette.dark { 0.12 } else { 0.08 }));
        canvas.stroke_rounded_rect_specular(rect, radius, palette.card_rim, palette.card_rim_low);
        let (pad, gap) = ((side * 0.13).round(), (side * 0.08).round());
        let small = ((side - pad * 2.0 - gap) * 0.5).floor();
        for (n, (url, title)) in pages.iter().take(4).enumerate() {
            let at = RectF::new(rect.x + pad + (n % 2) as f32 * (small + gap), rect.y + pad + (n / 2) as f32 * (small + gap), small, small);
            self.draw_site_icon(canvas, at, url, title, icons, palette);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_sidebar(
        &mut self,
        canvas: &mut Canvas<'_>,
        area: RectF,
        geom: &SidebarGeom,
        lines: &[SideLine],
        icons: &HashMap<String, IconBitmap>,
        hovered: Option<PageHit>,
        look: &super::group_side::SideLook<'_>,
        palette: &Palette,
        dark: bool,
        s: f32,
    ) {
        let mut canvas = canvas.with_clip(mako_ui::canvas::ClipRect::from_rect_f(area));
        // Glass: what is behind the window shows through, blurred, as in Safari's sidebar. Nothing else
        // of the window may be seen through: there is no glass behind it (`Layout::seen_through`).
        canvas.clear_rect(area);
        canvas.fill_rect(area, side_sheet(look.tone, dark));
        let line_w = side_line(s);
        let divider = if dark { palette.separator } else { with_alpha(palette.primary, 0.22) };
        canvas.fill_rect(RectF::new(area.right() - line_w, area.y, line_w, area.height), divider);
        for (n, (line, &rect)) in lines.iter().zip(&geom.rows).enumerate().take_while(|(_, (line, _))| stays(line.row)) {
            self.draw_side_top(&mut canvas, n, line, rect, hovered, palette, s);
        }
        let mut inside = canvas.with_clip(mako_ui::canvas::ClipRect::from_rect_f(geom.list));
        let size = (Typography::BODY * s).round();
        for (n, line) in lines.iter().enumerate().take(geom.rows.len()) {
            let (rect, under) = look.shift.map_or((geom.rows[n], None), |shift| shift.place(n, &geom.rows));
            let mut inside = inside.with_clip(mako_ui::canvas::ClipRect::from_rect_f(match under {
                Some(y) => RectF { y, height: (geom.list.bottom() - y).max(0.0), ..geom.list },
                None => geom.list,
            }));
            if !inside.is_visible(rect) || stays(line.row) {
                continue;
            }
            if self.draw_group_line(&mut inside, n, line, rect, icons, hovered, look, palette, dark) {
                continue;
            }
            if matches!(line.row, SideRow::Find | SideRow::Which) {
                self.draw_side_find(&mut inside, line, rect, geom.split, look, palette, dark, s);
                continue;
            }
            if side_panel::in_the_middle(line) {
                self.draw_side_middle(&mut inside, line, area, palette, s);
                continue;
            }
            if let Some(large) = line.large {
                self.draw_side_page(&mut inside, line, large, rect, icons, palette, s);
                continue;
            }
            if matches!(line.row, SideRow::Header | SideRow::Fold(_)) {
                self.draw_side_heading(&mut inside, line, rect, hovered == Some(PageHit::Side(n)), palette, dark, s);
                continue;
            }
            if line.row == SideRow::Nothing {
                let x = rect.x + (LINE_SITE - 8.0) * s + indent(line, s);
                self.text.draw_text_in_rect(&mut inside, &line.entry.title, RectF::new(x, rect.y, (rect.right() - x).max(4.0), rect.height), FontFace::Regular, size, palette.secondary);
                continue;
            }
            // Safari's lines say nothing of the pointer being on them.
            if line.selected {
                inside.fill_rounded_rect(rect, (8.0 * s).round(), side_chosen(palette));
            }
            let indent = indent(line, s);
            let listed = !matches!(line.row, SideRow::Saved(_));
            let side = (16.0 * s).round();
            let first = rect.height.min((LINE * s).round());
            let cx = rect.x + if listed { LINE_SITE } else { LINE_SIGN } * s + indent;
            let cy = rect.y + first * 0.5;
            match line.glyph {
                Some(sign) => self.side_sign(&mut inside, sign, cx, cy, palette.blue, s),
                None if line.entry.folder.is_some() => self.draw_side_folder(&mut inside, (cx, cy), palette, s),
                None => {
                    let icon = RectF::new((cx - side * 0.5).round(), (cy - side * 0.5).round(), side, side);
                    self.draw_line_icon(&mut inside, icon, &line.entry, icons, palette);
                }
            }
            let x = rect.x + if listed { LIST_WORDS } else { LINE_WORDS } * s + indent;
            let chevron = line.entry.folder.is_some();
            let mut right = rect.right() - if chevron { 30.0 * s } else { 8.0 * s };
            // The words of an open list are a little lighter than those of the first lines.
            let color = if line.entry.dimmed { palette.secondary } else { with_alpha(super::glass::word_ink(palette), if listed && !line.selected { 0.85 } else { 1.0 }) };
            let face = if line.selected { FontFace::Semibold } else { FontFace::Regular };
            if chevron {
                // How many are in it, before its chevron.
                let count = line.entry.count.to_string();
                let wide = self.text.measure_width(&count, FontFace::Regular, size);
                right = rect.right() - 24.0 * s - wide;
                self.text.draw_text_in_rect(&mut inside, &count, RectF::new(right, rect.y, wide + 2.0, first), FontFace::Regular, size, side_faint(palette));
                right -= 6.0 * s;
            }
            self.text.draw_text_in_rect(&mut inside, &line.entry.title, RectF::new(x, rect.y, (right - x).max(4.0), first), face, size, color);
            if chevron {
                let at = (rect.right() - FOLDER_CHEVRON * s, (cy - 1.0).floor() + 0.5);
                super::group_marks::folder(&mut inside, at, line.expanded, super::glass::side_ink(dark), s);
            }
        }
        self.draw_side_landing(&mut inside, look, palette, s);
        // Under what stays at the top, over what goes under it.
        canvas.fill_rect(header_line(area, geom, lines, s), with_alpha(if dark { 0xFF_FFFFFF } else { 0xFF_000000 }, HEADER_LINE));
    }

    /// The symbol of a line of the sidebar, the middle of its place at `(cx, cy)`.
    pub(super) fn side_sign(&mut self, canvas: &mut Canvas<'_>, sign: Sign, cx: f32, cy: f32, ink: u32, s: f32) {
        match sign {
            Sign::Mark(mark) => self.marks.draw(canvas, mark, cx - ROOM * 0.5 * s, cy - ROOM * 0.5 * s, ink, s),
            Sign::Star => super::marks::star(canvas, cx, cy + 0.3 * s, 6.6 * s, 0.9 * s, 0.0, ink, |_, _| 0.0),
            Sign::Letter(letter) => self.sign(canvas, letter, 19.0 * s, cx, cy, ink),
            Sign::Profile(symbol) => self.profile_marks.draw(canvas, symbol, (cx, cy), 18.0 * s, ink),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sidebar_lines_go_down_under_the_marbles_and_headers_are_not_hit() {
        let line = |row| SideLine {
            row,
            entry: Entry::new("x", "https://x.com"),
            glyph: None,
            selected: false,
            expanded: false,
            depth: 0,
            height: LINE,
            large: None,
        };
        let lines = vec![
            line(SideRow::Set(None)),
            line(SideRow::Header),
            line(SideRow::Tab { id: 1, pinned: false, sound: None }),
            line(SideRow::Saved(SidebarList::Bookmarks)),
            line(SideRow::Favorite(7)),
        ];
        let area = RectF::new(0.0, 0.0, 264.0, 700.0);
        let g = sidebar_geometry(area, 52.0, 1.0, &lines, 0.0);
        assert!(g.rows[0].y >= 52.0);
        for pair in g.rows.windows(2) {
            assert!(pair[0].bottom() <= pair[1].y);
        }
        let header = g.rows[1];
        assert_eq!(g.hit(header.center_x(), header.center_y(), &lines), None);
        let item = g.rows[4];
        assert_eq!(g.hit(item.center_x(), item.center_y(), &lines), Some(PageHit::Side(4)));
        for (s, scroll) in [(1.0, 0.0), (1.5, 40.0), (2.0, 0.0)] {
            let area = RectF::new(0.0, 0.0, 264.0 * s, 700.0 * s);
            let line_of = |lines: &[SideLine]| header_line(area, &sidebar_geometry(area, 52.0 * s, s, lines, scroll), lines, s);
            let first = line_of(&lines);
            assert_eq!((first.y, first.height), (52.0 * s, side_line(s)), "under the marbles, wherever the lines are");
            let mut open = vec![SideLine { height: side_panel::TITLE_H, ..line(SideRow::Panel(SidebarList::Bookmarks)) }];
            open.extend(lines.iter().cloned());
            assert!((line_of(&open).y / s - 91.0).abs() <= 1.0, "under a page's title");
        }
        let deeper = SideLine { depth: 2, ..lines[4].clone() };
        assert!(indent(&deeper, 1.0) > indent(&lines[4], 1.0));
        assert_eq!(monogram("https://www.github.com", ""), "G");
    }
}
