//! What the tab overview shows: each tile is drawn again only when something of it changed, and its
//! page's picture is asked for only when the one that is there is old or too small.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::geom::RectF;
use mako_ui::widgets::text_field::SearchFieldLook;
use shell_core::IconBitmap;
use shell_core::sonari::settings::site_key;

use super::overview::{NEW, Tiles};
use super::overview_draw::{Tile, Touch};
use super::overview_layout::{self as place, BAR};
use super::pages::PageHit;
use super::start_slide::page_ground;
use super::tab_bar::sounds;
use super::{Damage, SonariApp, Surface};
use crate::app_window::MakoAppWindow;

/// Scrolled so far, the tiles go under a line.
const UNDER: f32 = 20.0;
/// So many pictures are asked for at once, on the way and at rest, and one that does not come gives
/// its place after so long.
const AT_ONCE: (usize, usize) = (2, 6);
const LOST: Duration = Duration::from_secs(4);
/// So much of a turn goes to the tiles that are out of sight.
const TURN: Duration = Duration::from_millis(6);

/// A tile as it was drawn last.
#[derive(Default)]
pub(super) struct Plate {
    stamp: u64,
    /// Where the tile begins in its picture, and where the picture is.
    from: (f32, f32),
    at: (f32, f32),
    /// The picture itself, where the window draws it.
    flat: Option<IconBitmap>,
}

/// When a page's picture came, and of what address.
pub(super) struct Taken {
    pub at: Instant,
    url: String,
    /// Which one it is of all that came.
    turn: u64,
}

impl SonariApp {
    /// What the tiles lie on: the Start Page's own colour, in a private window too.
    pub(super) fn overview_ground(&self) -> u32 {
        page_ground(self.dark())
    }

    /// The icon of tab `id`: its page's, or its site's from another time.
    fn overview_icon(&self, id: u64, url: &str) -> Option<&IconBitmap> {
        self.icons.get(&id).or_else(|| self.site_icons.get(&site_key(url)?))
    }

    /// What the window drew last of the page in front, one of Sonari's own, and where.
    pub(super) fn front_sheet_picture(&self) -> Option<(RectF, IconBitmap)> {
        let (id, page) = self.front_drawn.filter(|(id, _)| self.tabs.active_id() == Some(*id))?;
        self.tabs.get(id)?;
        self.cut_out(page).map(|picture| (page, picture))
    }

    /// Part of what the window drew last.
    fn cut_out(&self, page: RectF) -> Option<IconBitmap> {
        let width = self.width as usize;
        let (x, y, w, h) = (page.x as usize, page.y as usize, page.width as usize, page.height as usize);
        if w == 0 || h == 0 || x + w > width || self.frame.len() < width * (y + h) {
            return None;
        }
        let rows = (y..y + h).flat_map(|row| &self.frame[row * width + x..row * width + x + w]).copied().collect();
        Some(IconBitmap::new(w as u32, h as u32, rows))
    }

    /// One of Sonari's own pages leaves its picture as it goes to the back: the engine has none of it.
    pub(super) fn keep_own_picture(&mut self) {
        let Some((id, page)) = self.front_drawn else {
            return;
        };
        if self.tabs.active_id() == Some(id) && !self.overview || self.tabs.get(id).is_none() {
            return;
        }
        if let Some(picture) = self.cut_out(page) {
            // As large as any tile is but with a tab or two, and those have the one in front.
            let wide = (page.width * if self.overview { 0.5 } else { 0.3 }).round().max(1.0);
            self.keep_own(id, &picture, wide);
        }
        self.tiles.own.retain(|id, _| self.tabs.get(*id).is_some());
    }

    fn keep_own(&mut self, id: u64, picture: &IconBitmap, wide: f32) {
        let tall = (picture.height as f32 * wide / picture.width as f32).round().max(1.0);
        let mut pixels = vec![0u32; wide as usize * tall as usize];
        Canvas::new(&mut pixels, wide as usize, tall as usize).blit_bitmap(picture, RectF::new(0.0, 0.0, wide, tall), 1.0);
        self.tiles.turn += 1;
        let (turn, dark) = (self.tiles.turn, self.dark());
        self.tiles.own.insert(id, (dark, IconBitmap::new(wide as u32, tall as u32, pixels)));
        let url = self.tabs.get(id).map(|tab| tab.url.clone()).unwrap_or_default();
        self.tiles.taken.insert(id, Taken { at: Instant::now(), url, turn });
    }

    /// A picture of page `id` came.
    pub(super) fn picture_came(&mut self, id: u64) {
        let Some(url) = self.tabs.get(id).map(|tab| tab.url.clone()) else {
            return;
        };
        self.tiles.asked.retain(|(asked, _)| *asked != id);
        self.tiles.turn += 1;
        self.tiles.taken.insert(id, Taken { at: Instant::now(), url, turn: self.tiles.turn });
        self.tiles.taken.retain(|id, _| self.tabs.get(*id).is_some());
    }

    /// The pictures that are missing, or old, or too small for a tile now, are to be asked for. Of a
    /// page that sleeps there is the one it left.
    pub(super) fn picture_all(&mut self) {
        let Some(tile) = self.tiles.grid.tile(0) else {
            return;
        };
        let page = self.layout.whole();
        let hole = place::picture(tile, self.scale);
        self.web.picture_for_tiles(Some(hole.width * (page.height / page.width.max(1.0)).max(1.0)));
        let held = self.tiles.held();
        if let Some(id) = held {
            self.web.capture_seen(id);
        }
        let wide = hole.width.min(page.width) as u32;
        let old = |id: u64| {
            let (Some(picture), Some(taken), Some(tab)) = (self.previews.get(&id), self.tiles.taken.get(&id), self.tabs.get(id)) else {
                return true;
            };
            taken.url != tab.url || picture.width + 2 < wide || self.last_front.get(&id).is_some_and(|last| *last > taken.at)
        };
        let wanted = self.tiles.listed.iter().copied();
        let wanted = wanted.filter(|&id| held != Some(id) && self.surface_of(id) == Surface::Web && self.web.has_made_page(id) && old(id)).collect();
        self.tiles.wanted = wanted;
    }

    /// The next to ask for: the first of those in sight, or else the nearest to them.
    fn next_wanted(&mut self) -> Option<u64> {
        let (tiles, scroll) = (&self.tiles, self.overview_scroll);
        let (top, foot) = (tiles.grid.area.y + scroll, tiles.grid.area.bottom() + scroll);
        let far = |id: u64| tiles.place_of(id).and_then(|n| tiles.grid.tile(n)).map_or(f32::MAX, |tile| (top - tile.bottom()).max(tile.y - foot).max(0.0));
        let n = (0..tiles.wanted.len()).min_by(|&a, &b| far(tiles.wanted[a]).total_cmp(&far(tiles.wanted[b])))?;
        Some(self.tiles.wanted.remove(n))
    }

    /// Asks for the next of them, while few are on their way.
    pub(super) fn take_pictures(&mut self, window: &MakoAppWindow) {
        let now = Instant::now();
        let Tiles { asked, wanted, lost, .. } = &mut self.tiles;
        asked.retain(|(id, since)| {
            let waits = now.duration_since(*since) < LOST;
            // One that never came is asked for once more.
            if !waits && !lost.contains(id) {
                lost.push(*id);
                wanted.push(*id);
            }
            waits
        });
        // A few at a time while everything moves: a page that draws itself takes of the same card.
        let most = if self.tiles.motion.moving() || self.tiles.pinched() { AT_ONCE.0 } else { AT_ONCE.1 };
        while self.tiles.asked.len() < most {
            let Some(id) = self.next_wanted() else {
                return;
            };
            if self.web.has_made_page(id) {
                self.web.capture(id);
                self.tiles.asked.push((id, now));
                super::tab_groups::wake_in(LOST, window.wake_handle());
            }
        }
    }

    /// All that the tile of tab `id` says, as a number: another one, and it is drawn again.
    fn tile_stamp(&self, n: usize, id: u64, tile: RectF) -> u64 {
        let mut all = DefaultHasher::new();
        let touch = |hit: PageHit| Touch { over: self.page_hover == Some(hit), down: self.page_pressed == Some(hit) };
        (tile.width as u32, tile.height as u32, self.scale.to_bits(), self.dark(), self.tiles.ring == Some(n)).hash(&mut all);
        match self.tabs.index_of(id).and_then(|index| Some((index, self.tabs.all().get(index)?))) {
            Some((index, tab)) => {
                (tab.label(self.strings().page_start), &tab.url, self.settings().close_at_end).hash(&mut all);
                self.tiles.taken.get(&id).map(|taken| taken.turn).hash(&mut all);
                if let Some(icon) = self.overview_icon(id, &tab.url) {
                    icon.width.hash(&mut all);
                    // Some of it tells it from another.
                    icon.bgra_premul.iter().step_by(37).for_each(|pixel| pixel.hash(&mut all));
                }
                self.overview_closes(tab).then(|| touch(PageHit::OverviewClose(index))).hash(&mut all);
                sounds(tab).then(|| (tab.muted, touch(PageHit::OverviewSound(index)))).hash(&mut all);
            }
            None => touch(PageHit::OverviewNew).hash(&mut all),
        }
        all.finish()
    }

    /// Draws the tiles that changed and puts all where they go: those in sight now, the others as there
    /// is time.
    pub(super) fn show_tiles(&mut self, window: &MakoAppWindow) {
        let began = Instant::now();
        let (s, scroll) = (self.scale, self.overview_scroll);
        let area = self.tiles.grid.area;
        let sight = (area.y + scroll, area.bottom() + scroll);
        let mut stale: Vec<(usize, u64, RectF, bool)> = Vec::new();
        for n in 0..self.tiles.grid.len() {
            let Some(tile) = self.tiles.grid.tile(n) else {
                continue;
            };
            let id = self.tiles.listed.get(n).copied().unwrap_or(NEW);
            let stamp = self.tile_stamp(n, id, tile);
            match self.tiles.drawn.get_mut(&id).filter(|plate| plate.stamp == stamp) {
                Some(plate) => {
                    let at = (tile.x - plate.from.0, tile.y - plate.from.1);
                    if at != plate.at {
                        plate.at = at;
                        if let Some(stage) = self.tiles.stage.as_mut() {
                            let _ = stage.tile(id, at, None);
                        }
                    }
                }
                None => stale.push((n, id, tile, tile.bottom() > sight.0 && tile.y < sight.1)),
            }
        }
        let changed = !stale.is_empty();
        stale.sort_by_key(|(_, _, _, seen)| !seen);
        let palette = self.palette();
        for (n, id, tile, seen) in stale {
            if !seen && began.elapsed() > TURN {
                window.wake_handle().wake();
                break;
            }
            self.draw_tile(n, id, tile, &palette, s);
        }
        let Tiles { stage, drawn, listed, grid, .. } = &mut self.tiles;
        let stays = |id: u64| if id == NEW { grid.new_tab.is_some() } else { listed.contains(&id) };
        if drawn.keys().any(|id| !stays(*id)) {
            drawn.retain(|id, _| stays(*id));
            if let Some(stage) = stage {
                stage.keep(stays);
            }
        }
        let barred = self.show_overview_bar(&palette, s);
        if self.tiles.stage.is_none() && (changed || barred) {
            self.damage.mark(Damage::Full);
        }
    }

    fn draw_tile(&mut self, n: usize, id: u64, tile: RectF, palette: &mako_ui::tokens::ThemeTokens, s: f32) {
        if let Some(url) = self.tabs.get(id).map(|tab| tab.url.clone()) {
            self.seek_icon(&url);
        }
        // Its icon may have come just now.
        let stamp = self.tile_stamp(n, id, tile);
        let (hover, press) = (self.page_hover, self.page_pressed);
        let touch = |hit: PageHit| Touch { over: hover == Some(hit), down: press == Some(hit) };
        let ring = self.tiles.ring == Some(n);
        let drawn = match self.tabs.index_of(id).and_then(|index| Some((index, self.tabs.all().get(index)?))) {
            Some((index, tab)) => {
                let title = tab.label(self.strings().page_start);
                let dark = self.dark();
                let own = self.tiles.own.get(&id).filter(|(was, _)| *was == dark).map(|(_, picture)| picture);
                let web = self.surface_of(id) == Surface::Web;
                let look = Tile {
                    title: &title,
                    url: &tab.url,
                    icon: self.icons.get(&id).or_else(|| self.site_icons.get(&site_key(&tab.url)?)),
                    picture: if web { self.previews.get(&id) } else { own },
                    close: self.overview_closes(tab).then(|| touch(PageHit::OverviewClose(index))),
                    sound: sounds(tab).then(|| (tab.muted, touch(PageHit::OverviewSound(index)))),
                    close_at_end: self.settings().close_at_end,
                    ring,
                };
                self.scene.overview_tile(tile, &look, &self.site_icons, palette, s)
            }
            None => self.scene.overview_new_tile(tile, touch(PageHit::OverviewNew), ring, palette, s),
        };
        let at = (tile.x - drawn.from.0, tile.y - drawn.from.1);
        let mut plate = Plate { stamp, from: drawn.from, at, flat: None };
        match self.tiles.stage.as_mut() {
            Some(stage) => drop(stage.tile(id, at, Some((drawn.size, &drawn.pixels)))),
            None => plate.flat = Some(IconBitmap::new(drawn.size.0 as u32, drawn.size.1 as u32, drawn.pixels)),
        }
        self.tiles.drawn.insert(id, plate);
    }

    /// Draws the row at the top when something of it changed. Whether it did.
    fn show_overview_bar(&mut self, palette: &mako_ui::tokens::ThemeTokens, s: f32) -> bool {
        let (area, field) = (self.tiles.grid.area, self.tiles.grid.field);
        let under = self.overview_scroll >= UNDER * s;
        let look = SearchFieldLook {
            focused: !self.field_focused,
            clear_hovered: self.page_hover == Some(PageHit::OverviewClear),
            clear_pressed: self.page_pressed == Some(PageHit::OverviewClear),
            dimmed: false,
        };
        let mut all = DefaultHasher::new();
        let search = &self.tiles.search;
        (search.text(), search.cursor(), search.selection(), look.focused, look.clear_hovered, look.clear_pressed, under).hash(&mut all);
        (palette.dark, s.to_bits(), area.x as i32, area.y as i32, area.width as i32, self.strings().overview_search).hash(&mut all);
        let stamp = all.finish();
        if self.tiles.bar == Some(stamp) {
            return false;
        }
        self.tiles.bar = Some(stamp);
        // From the window's own side: the field keeps where its letters are, for the mouse.
        let size = (area.right().max(1.0) as usize, (BAR * s).round().max(1.0) as usize);
        let mut pixels = vec![0u32; size.0 * size.1];
        let down = |rect: RectF| RectF { y: rect.y - area.y, ..rect };
        let hint = self.strings().overview_search;
        self.scene.overview_bar(&mut Canvas::new(&mut pixels, size.0, size.1), down(area), down(field), &self.tiles.search, hint, look, under, palette, s);
        match self.tiles.stage.as_mut() {
            Some(stage) => drop(stage.bar((0.0, area.y), size, &pixels)),
            None => self.tiles.flat_bar = Some(IconBitmap::new(size.0 as u32, size.1 as u32, pixels)),
        }
        true
    }
}

impl Tiles {
    /// Draws the overview in the window itself, where there is no stage for it.
    pub(super) fn draw_flat(&self, canvas: &mut Canvas<'_>, scroll: f32, ground: u32) {
        if self.stage.is_some() {
            return;
        }
        let area = self.grid.area;
        canvas.fill_rect(area, ground);
        let bar = self.flat_bar.as_ref().map_or(0.0, |bar| bar.height as f32);
        let mut under = canvas.with_clip(ClipRect::from_rect_f(RectF::new(area.x, area.y + bar, area.width, area.height - bar)));
        let size = |picture: &IconBitmap| (picture.width as f32, picture.height as f32);
        for plate in self.drawn.values() {
            if let Some(picture) = &plate.flat {
                let (w, h) = size(picture);
                under.blit_bitmap(picture, RectF::new(plate.at.0, plate.at.1 - scroll, w, h), 1.0);
            }
        }
        if let Some(picture) = &self.flat_bar {
            let (w, h) = size(picture);
            canvas.blit_bitmap(picture, RectF::new(0.0, area.y, w, h), 1.0);
        }
    }
}
