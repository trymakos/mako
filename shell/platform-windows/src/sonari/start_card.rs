//! What the Smart Search field opens before anything is typed in it: the Start Page's own sections
//! on a card under the field, as in Safari. Measured on Safari 27.3 (2026-12-30): the card is 156
//! points wider than the field and never under 576, centred on it, and has six tiles a row.

use std::collections::HashMap;

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::with_alpha;
use mako_ui::cupertino as cup;
use mako_ui::geom::RectF;
use mako_ui::text::FontFace;
use mako_ui::tokens::ThemeTokens as Palette;
use shell_core::IconBitmap;
use shell_core::i18n::{SonariStrings, sonari_strings_in};
use shell_core::sonari::display_address;
use shell_ui::AnchorPlacement;

use super::favorites::{entry_of, favorite_menu};
use super::glass_layer::{Manner, Place};
use super::glide::Scrolls;
use super::menus::{self, RowKind};
use super::pages::{Entry, Section};
use super::scene::Scene;
use super::widgets::draw::page_words;
use super::{SonariApp, Surface, glass};
use crate::app_window::MakoAppWindow;

// The sizes are the ones Safari 27.2 is built with.
/// Past the field, both sides together, and the least the card is.
const WIDER: f32 = 164.0;
const LEAST_W: f32 = 576.0;
/// It is as tall as it is wide, less this, and never taller than this, however much is on it.
const LESS_TALL: f32 = 16.0;
pub(super) const MOST_H: f32 = 626.0;
pub(super) const RADIUS: f32 = 20.0;
/// Between the field and the card, and between the card and the window's edges.
pub(super) const UNDER: f32 = 8.0;
pub(super) const EDGE: f32 = 8.0;
/// Over and under what is on it, once that is more than fits. What fits is in the middle.
const MARGINS: (f32, f32) = (32.0, 16.0);
/// A tile's icon, what is between two, and from one row to the next.
const ICON: f32 = 72.0;
const APART: f32 = 12.0;
const ROW: f32 = 117.0;
/// How tall a tile is with the two lines of its name.
const TILE_H: f32 = 105.0;
const PER_ROW: usize = 6;
/// A heading with the air under it, and between two sections.
const HEADING: f32 = 42.0;
const SECTIONS_APART: f32 = 37.0;
/// A page of the Reading List.
const CARD: (f32, f32) = (242.0, 112.0);
const CARDS_APART: f32 = 8.0;
const CARD_PAD: f32 = 16.0;
const CARD_ICON: f32 = 80.0;
const LABEL: f32 = 11.0;
const TITLE: f32 = 22.0;
/// What there is of each: two rows of favorites until all are asked for.
const FEW_FAVORITES: usize = PER_ROW * 2;
const MOST_FREQUENT: usize = PER_ROW;
const MOST_READING: usize = 4;

/// Something on it that is pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Spot {
    Page(Section, usize),
    /// All of the favorites, or only the first ones.
    More,
    /// Out of the folder that is shown.
    Back,
}

/// The card as it is open.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct StartCard {
    pub sections: Vec<(Section, Vec<Entry>)>,
    /// The folder of Favorites that is shown alone, and its name.
    folder: Option<(u64, String)>,
    /// How many favorites there are, and whether all of them are shown.
    favorites: usize,
    whole: bool,
    pub scroll: f32,
    lit: Option<Spot>,
}

impl StartCard {
    fn entry(&self, section: Section, n: usize) -> Option<&Entry> {
        self.sections.iter().find(|(of, _)| *of == section)?.1.get(n)
    }

    fn has_more(&self) -> bool {
        self.folder.is_none() && self.favorites > FEW_FAVORITES
    }

    fn title<'a>(&'a self, section: Section, t: &'a SonariStrings) -> &'a str {
        match (section, &self.folder) {
            (Section::Favorites, Some((_, name))) => name,
            (Section::Favorites, None) => t.start_favorites,
            (Section::Frequent, _) => t.start_frequent,
            (Section::Reading | Section::Closed, _) => t.start_reading_list,
        }
    }
}

/// Where it and all that is on it go, in the window's pixels.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Geom {
    pub panel: RectF,
    /// The pixels drawn: the panel with room for its shadow.
    pub canvas: RectF,
    headings: Vec<(Section, RectF)>,
    /// In the order they are read.
    spots: Vec<(Spot, RectF)>,
    pub most_scroll: f32,
}

impl Geom {
    fn at(&self, x: f32, y: f32) -> Option<Spot> {
        self.spots.iter().find(|(_, r)| self.panel.contains(x, y) && r.contains(x, y)).map(|(spot, _)| *spot)
    }

    fn rect(&self, spot: Spot) -> Option<RectF> {
        self.spots.iter().find(|(of, _)| *of == spot).map(|(_, r)| *r)
    }

    /// The page the arrows go to from `from`: the one before or after it, or the nearest of the row
    /// above or below. None above the first row, where the field is.
    fn beside(&self, from: Option<Spot>, (across, down): (i32, i32)) -> Option<Spot> {
        let pages: Vec<(Spot, RectF)> = self.spots.iter().copied().filter(|(spot, _)| matches!(spot, Spot::Page(..))).collect();
        let Some(n) = from.and_then(|from| pages.iter().position(|(spot, _)| *spot == from)) else {
            return (down > 0).then(|| pages.first().map(|p| p.0)).flatten();
        };
        if across != 0 {
            let to = n.saturating_add_signed(across as isize).min(pages.len() - 1);
            return Some(pages[to].0);
        }
        let here = pages[n].1;
        let rows = pages.iter().filter(|(_, r)| if down > 0 { r.y > here.y + 1.0 } else { r.y < here.y - 1.0 });
        let far = |r: &RectF| ((r.y - here.y).abs(), (r.center_x() - here.center_x()).abs());
        let to = rows.min_by(|a, b| far(&a.1).partial_cmp(&far(&b.1)).unwrap_or(std::cmp::Ordering::Equal));
        match to {
            Some((spot, _)) => Some(*spot),
            None => (down > 0).then_some(pages[n].0),
        }
    }
}

/// Where it starts across the window, and how wide it is, `least` or more. What is typed has its
/// suggestions on a card in the same place.
pub(super) fn across(field: RectF, window_w: f32, s: f32, least: f32) -> (f32, f32) {
    let edge = EDGE * s;
    let width = (field.width + WIDER * s).max(least * s).min(window_w - edge * 2.0).max(ICON * 2.0 * s).round();
    ((field.center_x() - width * 0.5).min(window_w - width - edge).max(edge).round(), width)
}

pub(super) fn geometry(field: RectF, window: (f32, f32), s: f32, card: &StartCard) -> Geom {
    let edge = EDGE * s;
    let (x, width) = across(field, window.0, s, LEAST_W);
    let top = (field.bottom() + UNDER * s).round();
    let step = (ICON + APART) * s;
    let columns = (((width - edge * 4.0 + APART * s) / step).floor() as usize).clamp(1, PER_ROW);
    let inside = step * columns as f32 - APART * s;
    let left = (x + (width - inside) * 0.5).round();
    // Laid out from its own top, and then put where it goes on the card.
    let mut y = 0.0_f32;
    let mut headings = Vec::new();
    let mut spots = Vec::new();
    for (n, (section, entries)) in card.sections.iter().enumerate() {
        if n > 0 {
            y += SECTIONS_APART * s;
        }
        let line = |x: f32, w: f32| RectF::new(x, y, w, (28.0 * s).round());
        headings.push((*section, line(left, inside)));
        if *section == Section::Favorites {
            if card.folder.is_some() {
                spots.push((Spot::Back, line(left, inside)));
            } else if card.has_more() {
                let wide = (120.0 * s).min(inside * 0.5);
                spots.push((Spot::More, line(left + inside - wide, wide)));
            }
        }
        y += HEADING * s;
        let place = |n: usize| {
            if *section == Section::Reading {
                let (wide, per) = if inside >= (CARD.0 * 2.0 + CARDS_APART) * s - 1.0 { (CARD.0 * s, 2) } else { (inside, 1) };
                let (col, row) = ((n % per) as f32, (n / per) as f32);
                RectF::new(col * (wide + CARDS_APART * s), row * (CARD.1 + CARDS_APART) * s, wide, CARD.1 * s)
            } else {
                RectF::new((n % columns) as f32 * step, (n / columns) as f32 * ROW * s, ICON * s, TILE_H * s)
            }
        };
        let mut tall = 0.0_f32;
        for n in 0..entries.len() {
            let r = place(n);
            tall = tall.max(r.bottom());
            spots.push((Spot::Page(*section, n), RectF::new((left + r.x).round(), y + r.y, r.width.round(), r.height.round())));
        }
        y += tall;
    }
    let height = (width - LESS_TALL * s).min(MOST_H * s).min(window.1 - top - edge).max(HEADING * s).round();
    let (over, below) = (MARGINS.0 * s, MARGINS.1 * s);
    let most_scroll = (over + y + below - height).max(0.0).round();
    let from = if most_scroll > 0.0 { top + over - card.scroll } else { top + (height - y) * 0.5 };
    let down = |r: &mut RectF| r.y = (r.y + from).round();
    headings.iter_mut().for_each(|(_, r)| down(r));
    spots.iter_mut().for_each(|(_, r)| down(r));
    let panel = RectF::new(x, top, width, height);
    let shade = (glass::SHADOW_PAD * s).round();
    Geom {
        panel,
        canvas: RectF::new(panel.x - shade, panel.y - shade * 0.5, panel.width + shade * 2.0, panel.height + shade * 1.5),
        headings,
        spots,
        most_scroll,
    }
}

impl Scene {
    /// Draws the card into `pixels`, a buffer the size of `geom.canvas`.
    #[allow(clippy::too_many_arguments)]
    fn draw_start_card(&mut self, pixels: &mut [u32], geom: &Geom, card: &StartCard, t: &SonariStrings, icons: &HashMap<String, IconBitmap>, palette: &Palette, s: f32) {
        pixels.fill(0);
        let mut canvas = Canvas::new(pixels, geom.canvas.width as usize, geom.canvas.height as usize);
        let shift = |r: RectF| RectF::new(r.x - geom.canvas.x, r.y - geom.canvas.y, r.width, r.height);
        let panel = shift(geom.panel);
        let mut canvas = canvas.with_clip(ClipRect::from_rect_f(panel));
        let title = (TITLE * s).round();
        let (titled, named) = page_words(palette.dark);
        for &(section, rect) in &geom.headings {
            let mut rect = shift(rect);
            let own = section == Section::Favorites;
            if own && card.folder.is_some() {
                let ink = if card.lit == Some(Spot::Back) { palette.primary } else { palette.secondary };
                let mask = self.glyphs.mask(cup::CHEVRON_LEFT, (17.0 * s).round() as u32);
                canvas.blit_centered_mask(mask, rect.x + 6.0 * s, rect.center_y(), ink);
                (rect.x, rect.width) = (rect.x + 20.0 * s, rect.width - 20.0 * s);
            } else if let Some(more) = geom.rect(Spot::More).filter(|_| own) {
                let ink = if card.lit == Some(Spot::More) { palette.primary } else { palette.secondary };
                let words = if card.whole { t.privacy_show_less } else { t.privacy_show_more };
                self.text.draw_text_right(&mut canvas, words, shift(more), FontFace::Regular, (13.0 * s).round(), ink);
                rect.width -= more.width;
            }
            self.text.draw_text_in_rect(&mut canvas, card.title(section, t), rect, FontFace::Bold, title, titled);
        }
        for &(spot, rect) in &geom.spots {
            let Spot::Page(section, n) = spot else {
                continue;
            };
            let rect = shift(rect);
            let Some(entry) = card.entry(section, n).filter(|_| canvas.is_visible(rect)) else {
                continue;
            };
            let over = card.lit == Some(spot);
            if section == Section::Reading {
                self.draw_reading_card(&mut canvas, rect, entry, over, icons, palette, s);
                continue;
            }
            if over {
                let by = 6.0 * s;
                let plate = RectF::new(rect.x - by + 1.0, rect.y - by, rect.width + by * 2.0 - 2.0, rect.height + by * 1.5);
                canvas.fill_rounded_rect(plate, (26.0 * s).round(), with_alpha(palette.primary, 0.10));
            }
            let icon = RectF::new(rect.x, rect.y, rect.width, rect.width);
            self.draw_start_icon(&mut canvas, icon, entry, icons, palette.dark);
            let label = RectF::new(rect.x, icon.bottom() + 7.0 * s, rect.width, rect.bottom() - icon.bottom() - 6.0 * s);
            self.text.draw_text_two_lines_centered(&mut canvas, &entry.title, label, FontFace::Regular, (LABEL * s).round(), named, None);
        }
        if geom.most_scroll > 0.0 {
            // How much there is, and where in it this is.
            let track = RectF::new(panel.x, panel.y + 16.0 * s, panel.width, panel.height - 32.0 * s);
            let tall = (track.height * track.height / (track.height + geom.most_scroll)).max(24.0 * s);
            let at = track.y + (track.height - tall) * (card.scroll / geom.most_scroll).clamp(0.0, 1.0);
            let wide = (3.0 * s).round().max(2.0);
            canvas.fill_rounded_rect(RectF::new(track.right() - wide - 4.0 * s, at, wide, tall), wide * 0.5, with_alpha(palette.primary, 0.28));
        }
    }

    /// A page of the Reading List: its icon, its title on two lines, and its site at the foot.
    #[allow(clippy::too_many_arguments)]
    fn draw_reading_card(&mut self, canvas: &mut Canvas<'_>, rect: RectF, entry: &Entry, over: bool, icons: &HashMap<String, IconBitmap>, palette: &Palette, s: f32) {
        let fill = match (palette.dark, over) {
            (true, false) => with_alpha(0xFF_FFFFFF, 0.07),
            (true, true) => with_alpha(0xFF_FFFFFF, 0.13),
            (false, false) => with_alpha(0xFF_FFFFFF, 0.45),
            (false, true) => with_alpha(0xFF_FFFFFF, 0.75),
        };
        canvas.fill_rounded_rect(rect, (16.0 * s).round(), fill);
        let side = (CARD_ICON * s).round();
        let icon = RectF::new((rect.x + CARD_PAD * s).round(), (rect.y + CARD_PAD * s).round(), side, side);
        self.draw_start_icon(canvas, icon, entry, icons, palette.dark);
        let x = icon.right() + CARD_PAD * s;
        let wide = rect.right() - x - 14.0 * s;
        let (size, line) = ((LABEL * s).round(), (14.0 * s).round());
        let text = &mut self.text;
        let title = super::dialog::wrap(&entry.title, wide, 3, &mut |words| text.measure_width(words, FontFace::Semibold, size));
        for (n, words) in title.iter().enumerate() {
            self.text.draw_text_in_rect(canvas, words, RectF::new(x, icon.y + line * n as f32, wide + 2.0, line), FontFace::Semibold, size, palette.primary);
        }
        self.text.draw_text_in_rect(canvas, &entry.detail, RectF::new(x, icon.bottom() - line, wide, line), FontFace::Regular, size, palette.secondary);
    }
}

impl SonariApp {
    /// With the page's own address still in the field, or nothing, the card has what the Start Page
    /// would. On the Start Page itself it is there already.
    pub(super) fn offer_start(&mut self) {
        if !self.settings().show_favorites_in_search || !self.field_focused || self.surface() != Surface::Web {
            return;
        }
        self.lines.clear();
        self.selected = None;
        self.say_line(None);
        self.open_start_card(StartCard::default());
        self.rest_pointer();
    }

    /// The card with what `was` says of it (its folder, all of its favorites) and what there is now.
    fn open_start_card(&mut self, was: StartCard) {
        let folder = was.folder.filter(|(id, _)| self.library.favorites_in(*id).is_some());
        let of = folder.as_ref().map_or_else(|| self.start_folder(), |(id, _)| *id);
        let kept = self.library.favorites_in(of).unwrap_or_default();
        let most = if was.whole || folder.is_some() { usize::MAX } else { FEW_FAVORITES };
        let favorites = kept.len();
        let mut sections = vec![(Section::Favorites, kept.iter().take(most).map(entry_of).collect::<Vec<_>>())];
        // A private window tells of nothing that was visited or kept to read.
        if folder.is_none() && !self.private {
            if self.settings().history_suggestions {
                let visits = self.library.frequently_visited(MOST_FREQUENT);
                sections.push((Section::Frequent, visits.iter().map(|v| Entry::new(&v.title, &v.url)).collect()));
            }
            let unread = self.library.reading_list.iter().filter(|r| !r.read).take(MOST_READING);
            sections.push((Section::Reading, unread.map(|r| Entry { detail: display_address(&r.url), ..Entry::new(&r.title, &r.url) }).collect()));
        }
        // An empty folder still has the way out of it.
        sections.retain(|(section, entries)| !entries.is_empty() || folder.is_some() && *section == Section::Favorites);
        for (_, entries) in &sections {
            for entry in entries {
                self.seek_start_icon(&entry.url);
                for (url, _) in entry.folder.iter().flatten() {
                    self.seek_start_icon(url);
                }
            }
        }
        self.start_card = (!sections.is_empty()).then_some(StartCard { sections, folder, favorites, lit: None, ..was });
        self.list_dirty = true;
    }

    /// What it shows changed while it is open.
    pub(super) fn refresh_start_card(&mut self) {
        if let Some(was) = self.start_card.take() {
            self.open_start_card(was);
        }
    }

    pub(super) fn close_start_card(&mut self) {
        if self.start_card.take().is_some() {
            self.list_dirty = true;
        }
    }

    /// Draws it into the layer above the page. True when it is the one shown there.
    pub(super) fn show_start_card(&mut self) -> bool {
        let Some(card) = self.start_card.as_mut().filter(|_| self.field_focused && self.layout.has_chrome()) else {
            return false;
        };
        let (s, window) = (self.scale, (self.layout.width, self.height as f32));
        let mut geom = geometry(self.layout.address, window, s, card);
        if card.scroll > geom.most_scroll {
            // Less of it than there was, or a taller window.
            card.scroll = geom.most_scroll;
            geom = geometry(self.layout.address, window, s, card);
        }
        let (w, h) = (geom.canvas.width.max(1.0) as usize, geom.canvas.height.max(1.0) as usize);
        self.list_pixels.resize(w * h, 0);
        let palette = self.tokens_on(self.top_layer.as_ref());
        let Some(card) = self.start_card.as_ref() else {
            return false;
        };
        self.scene.draw_start_card(&mut self.list_pixels, &geom, card, sonari_strings_in(self.lang), &self.site_icons, &palette, s);
        let on = glass::panel_glass(geom.panel, geom.canvas, RADIUS * s);
        let Some(layer) = self.top_layer.as_mut() else {
            return false;
        };
        let place = Place { x: geom.canvas.x as i32, y: geom.canvas.y as i32, width: w as u32, height: h as u32 };
        let _ = layer.show_as(Manner::Card, place, &self.list_pixels, on);
        self.list = None;
        self.popover_panel = Some(geom.panel);
        self.start_card_geom = Some(geom);
        true
    }

    fn on_start_card(&self, x: f32, y: f32) -> bool {
        self.start_card.is_some() && self.start_card_geom.as_ref().is_some_and(|geom| geom.panel.contains(x, y))
    }

    fn light_start_card(&mut self, spot: Option<Spot>) {
        if let Some(card) = self.start_card.as_mut().filter(|card| card.lit != spot) {
            card.lit = spot;
            self.list_dirty = true;
        }
    }

    /// The pointer moved. True when it is over the card, and nothing else answers it.
    pub(super) fn start_card_hover(&mut self, x: f32, y: f32) -> bool {
        let over = self.on_start_card(x, y);
        let was = self.start_card.as_ref().and_then(|card| card.lit);
        let at = self.start_card_geom.as_ref().and_then(|geom| geom.at(x, y));
        // What the arrows chose stays until the mouse is on something.
        if over || was.is_some_and(|_| self.pointed) {
            let to = self.pointer_rest.choose(at.filter(|_| over), was);
            if to != was {
                self.pointed = to.is_some();
                self.light_start_card(to);
            }
        }
        over
    }

    /// The wheel over it. True when it was.
    pub(super) fn start_card_wheel(&mut self, x: f32, y: f32, by: f32) -> bool {
        let over = self.on_start_card(x, y);
        if over {
            self.glide_by(Scrolls::StartCard, by);
        }
        over
    }

    /// A press with the card open. True when it was on it; anywhere but there and the field closes it.
    pub(super) fn start_card_press(&mut self, window: &mut MakoAppWindow, x: f32, y: f32, new_tab: bool) -> bool {
        if self.start_card.is_none() {
            return false;
        }
        if !self.on_start_card(x, y) {
            if !self.layout.address.contains(x, y) {
                self.blur_address();
            }
            return false;
        }
        if let Some(spot) = self.start_card_geom.as_ref().and_then(|geom| geom.at(x, y)) {
            self.use_start_card(window, spot, new_tab);
        }
        true
    }

    fn use_start_card(&mut self, window: &mut MakoAppWindow, spot: Spot, new_tab: bool) {
        let Some(card) = self.start_card.as_ref() else {
            return;
        };
        let to = match spot {
            Spot::More => StartCard { whole: !card.whole, ..card.clone() },
            Spot::Back => {
                let Some((id, _)) = card.folder.as_ref() else {
                    return;
                };
                // The folder it is in, but for the one the Start Page has.
                let up = self.library.favorite_path(*id).last().copied().filter(|up| *up != self.start_folder());
                let up = up.and_then(|up| self.library.favorite(up)).map(|item| (item.id, item.label()));
                StartCard { folder: up, scroll: 0.0, ..card.clone() }
            }
            Spot::Page(section, n) => {
                let Some(entry) = card.entry(section, n).cloned() else {
                    return;
                };
                match (&entry.folder, new_tab) {
                    (None, _) => return self.open_entry(window, &entry.url, new_tab),
                    (Some(_), true) => return self.open_favorite(window, entry.favorite, true),
                    (Some(_), false) => StartCard { folder: Some((entry.favorite, entry.title)), scroll: 0.0, ..card.clone() },
                }
            }
        };
        self.open_start_card(to);
        self.rest_pointer();
    }

    /// The middle button. True when it was on the card.
    pub(super) fn start_card_middle(&mut self, window: &mut MakoAppWindow, x: f32, y: f32, front: bool) -> bool {
        if !self.on_start_card(x, y) {
            return false;
        }
        if let Some(entry) = self.start_card_entry(x, y).map(|(_, entry)| entry) {
            if entry.folder.is_some() {
                self.open_favorite_beside(window, entry.favorite, front);
            } else {
                self.open_beside(window, &entry.url, front);
            }
        }
        true
    }

    fn start_card_entry(&self, x: f32, y: f32) -> Option<(Section, Entry)> {
        match self.start_card_geom.as_ref()?.at(x, y)? {
            Spot::Page(section, n) => Some((section, self.start_card.as_ref()?.entry(section, n)?.clone())),
            Spot::More | Spot::Back => None,
        }
    }

    /// The right button on one of its pages.
    pub(super) fn start_card_menu_at(&self, x: f32, y: f32) -> Option<menus::PendingMenu> {
        let (section, entry) = self.start_card_entry(x, y).filter(|_| self.on_start_card(x, y))?;
        let t = self.strings();
        let menu = match section {
            Section::Favorites => favorite_menu(t, &self.library, entry.favorite, self.around())?,
            Section::Reading => menus::row_menu(t, &entry.url, self.reading_row(&entry.url), &self.open_places()),
            _ => menus::row_menu(t, &entry.url, RowKind::Other, &self.open_places()),
        };
        Some(menu.pending((x, y), AnchorPlacement::Cursor))
    }

    /// The arrows go from the field into the card; left and right only once they are there, for
    /// they move the caret. False when the key is not the card's.
    pub(super) fn start_card_arrow(&mut self, way: (i32, i32)) -> bool {
        let Some((card, geom)) = self.start_card.as_ref().zip(self.start_card_geom.as_ref()) else {
            return false;
        };
        let from = card.lit;
        if way.0 != 0 && !matches!(from, Some(Spot::Page(..))) {
            return false;
        }
        let to = geom.beside(from, way);
        let (panel, at, now) = (geom.panel, to.and_then(|to| geom.rect(to)), card.scroll);
        self.pointed = false;
        self.light_start_card(to);
        // Brought into sight, with some air round it.
        if let Some(r) = at {
            let air = 24.0 * self.scale;
            let by = (r.bottom() + air - panel.bottom()).max(0.0) - (panel.y + air + HEADING * self.scale - r.y).max(0.0);
            if by != 0.0 {
                self.glide_to(Scrolls::StartCard, now + by);
            }
        }
        true
    }

    /// Enter, with the arrows or the mouse on one of its pages. False when on none.
    pub(super) fn start_card_enter(&mut self, window: &mut MakoAppWindow, new_tab: bool) -> bool {
        let Some(spot) = self.start_card.as_ref().and_then(|card| card.lit) else {
            return false;
        };
        self.use_start_card(window, spot, new_tab);
        true
    }

    /// The keyboard is back in the field: nothing of the card is chosen.
    pub(super) fn leave_start_card(&mut self) {
        self.light_start_card(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(count: usize) -> Vec<Entry> {
        (0..count).map(|n| Entry::new(&format!("Page {n}"), &format!("https://site{n}.example"))).collect()
    }

    fn card(favorites: usize, reading: usize) -> StartCard {
        let mut sections = vec![(Section::Favorites, entries(favorites))];
        if reading > 0 {
            sections.push((Section::Reading, entries(reading)));
        }
        StartCard { sections, favorites, ..StartCard::default() }
    }

    #[test]
    fn it_is_where_safaris_is() {
        // Windows of 1251 and of 900 points: the field, and the card with its first tile.
        for s in [1.0, 1.5, 2.0] {
            for (field, window, x, width, tile, height) in [
                ((369.0, 513.0), 1251.0, 287.0, 677.0, 380.0, 626.0),
                ((265.0, 369.0), 900.0, 162.0, 576.0, 204.0, 560.0),
            ] {
                let g = geometry(RectF::new(field.0 * s, 9.0 * s, field.1 * s, 36.0 * s), (window * s, 2000.0 * s), s, &card(12, 2));
                let near = |a: f32, b: f32| (a / s - b).abs() <= 1.6;
                assert!(near(g.panel.x, x) && near(g.panel.width, width) && near(g.panel.height, height), "{s}: {:?}", g.panel);
                assert!(near(g.panel.y, 53.0), "{s}: 8 under the field");
                let first = g.rect(Spot::Page(Section::Favorites, 0)).unwrap();
                assert!(near(first.x, tile) && near(first.width, 72.0), "{s}: {first:?}");
                let below = g.rect(Spot::Page(Section::Favorites, 6)).unwrap();
                assert!(near(below.x, tile) && near(below.y - first.y, 117.0), "{s}: six a row");
                let reading = g.rect(Spot::Page(Section::Reading, 1)).unwrap();
                assert!(near(reading.x - first.x, 250.0) && near(reading.y - first.y, 301.0) && near(reading.width, 242.0), "{s}: {reading:?}");
                assert_eq!(g.most_scroll, 0.0);
                let (over, under) = (first.y - HEADING * s - g.panel.y, g.panel.bottom() - reading.bottom());
                assert!((over - under).abs() <= 2.0, "{s}: in the middle, with {over} over it and {under} under it");
            }
        }
        // With a few pages, or with all of them, it is as tall as before.
        let tall = |card: &StartCard| geometry(RectF::new(369.0, 9.0, 513.0, 36.0), (1251.0, 2000.0), 1.0, card).panel.height;
        assert_eq!([tall(&card(2, 0)), tall(&card(60, 4))], [626.0, 626.0]);
    }

    #[test]
    fn it_stays_in_the_window_and_scrolls_there() {
        for (field, window) in [((10.0, 200.0), (420.0, 400.0)), ((700.0, 400.0), (1120.0, 300.0)), ((60.0, 120.0), (260.0, 240.0))] {
            let mut card = card(30, 4);
            let g = geometry(RectF::new(field.0, 9.0, field.1, 36.0), window, 1.0, &card);
            assert!(g.panel.x >= 8.0 && g.panel.right() <= window.0 - 7.0 && g.panel.bottom() <= window.1 - 7.0, "{:?} in {window:?}", g.panel);
            assert!(g.spots.iter().all(|(_, r)| r.x >= g.panel.x && r.right() <= g.panel.right()), "nothing past its sides");
            assert!(g.most_scroll > 0.0);
            card.scroll = g.most_scroll;
            let end = geometry(RectF::new(field.0, 9.0, field.1, 36.0), window, 1.0, &card);
            assert!(end.rect(Spot::Page(Section::Reading, 3)).unwrap().bottom() <= end.panel.bottom(), "all of it is reached");
            assert_eq!(end.at(end.panel.center_x(), end.panel.y - 20.0), None, "what scrolled away is not pressed");
        }
    }

    #[test]
    fn the_arrows_go_through_it_by_rows() {
        let g = geometry(RectF::new(369.0, 9.0, 513.0, 36.0), (1251.0, 900.0), 1.0, &card(12, 2));
        let page = |section, n| Some(Spot::Page(section, n));
        let (fav, read) = (Section::Favorites, Section::Reading);
        assert_eq!(g.beside(None, (0, 1)), page(fav, 0));
        assert_eq!(g.beside(None, (0, -1)), None, "up from the field goes nowhere");
        assert_eq!(g.beside(page(fav, 0), (1, 0)), page(fav, 1));
        assert_eq!(g.beside(page(fav, 4), (0, 1)), page(fav, 10));
        assert_eq!(g.beside(page(fav, 11), (0, 1)), page(read, 1));
        assert_eq!(g.beside(page(read, 0), (0, 1)), page(read, 0), "the last row is the end");
        assert_eq!(g.beside(page(read, 0), (0, -1)).map(|s| matches!(s, Spot::Page(Section::Favorites, 6..=8))), Some(true));
        assert_eq!(g.beside(page(fav, 3), (0, -1)), None, "back to the field");
    }

    #[test]
    fn more_favorites_than_two_rows_are_asked_for() {
        let field = RectF::new(369.0, 9.0, 513.0, 36.0);
        assert!(geometry(field, (1251.0, 900.0), 1.0, &card(12, 0)).rect(Spot::More).is_none());
        let many = geometry(field, (1251.0, 900.0), 1.0, &card(13, 0));
        let more = many.rect(Spot::More).unwrap();
        assert_eq!(many.at(more.center_x(), more.center_y()), Some(Spot::More));
        let folder = StartCard { folder: Some((7, "Receitas".into())), ..card(0, 0) };
        let g = geometry(field, (1251.0, 900.0), 1.0, &folder);
        assert!(g.rect(Spot::Back).is_some() && g.rect(Spot::More).is_none(), "an empty folder has the way out");
    }
}
