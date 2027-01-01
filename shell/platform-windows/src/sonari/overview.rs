//! The tab overview of a window, as Safari's: every tab is a tile with its page's picture, the page in
//! front goes into its own, and comes out of the one that is chosen. Here is how it comes and goes, and
//! what is done in it; what it shows is drawn in `overview_tiles.rs`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use mako_ui::geom::RectF;
use mako_ui::widgets::text_field::{FieldEvent, TextField, search_clear_rect};
use shell_core::IconBitmap;
use shell_core::sonari::Tab;

use super::glide::Scrolls;
use super::layout::Layout;
use super::overview_layout::{self as place, BAR, CORNER, Grid, Spot, grid};
use super::overview_motion::{Motion, Path, Pinch, SHARP};
use super::overview_tiles::{Plate, Taken};
use super::pages::PageHit;
use super::shortcuts::command_for;
use super::tab_groups::wake_in;
use super::{Damage, Leaving, SonariApp, Surface};
use crate::app_kit::clipboard::SystemClipboard;
use crate::app_kit::input::{to_ui_key, to_ui_modifiers};
use crate::app_window::{MakoAppWindow, WinModifiers, vk};
use crate::comp_backdrop::{StageLayer, Travel};

/// The tile for a new tab, among those of the tabs.
pub(super) const NEW: u64 = u64::MAX;
/// How the search field comes: so long after the rest sets off, and in so long. And how it goes.
const FIELD_COMES: (f32, f32) = (0.18, 0.16);
const FIELD_GOES: f32 = 0.11;
/// How long the page waits over its tile for the picture that takes its place.
const PATIENCE: Duration = Duration::from_millis(1500);
/// So many places of the motion are told a second. Between two of them it goes straight.
const PLACES: f32 = 120.0;
/// A page that is not there yet is not seen while its tile grows: this is before the way begins.
const UNSEEN: (f32, f32) = (-2.0, -1.0);
/// What is typed to search for.
const SEARCH_MOST: usize = 200;

/// What the tiles' places come from: where the overview is, how large a page is, the scale, how many
/// tabs there are, and whether something is searched for.
type Laid = (RectF, (f32, f32), f32, usize, bool);

/// The overview of a window.
pub(super) struct Tiles {
    /// Where it is drawn, over the window and under the pages. None without a compositor: the window
    /// draws it then, and nothing moves.
    pub stage: Option<StageLayer>,
    /// Whether the window was told of it as it is now.
    open: bool,
    /// Whether any of it is on screen: on its way out it still is.
    pub seen: bool,
    pub motion: Motion,
    pinch: Option<Pinch>,
    /// The fingers let go of it, and it goes to this end.
    let_go: Option<f32>,
    path: Option<Path>,
    /// The tile that the page goes to or comes from.
    goes: u64,
    /// The engine's page that is over its tile, until the tile has its picture. Since when.
    held: Option<(u64, Instant)>,
    /// Whether that page already goes out of sight by itself.
    fades: bool,
    /// Everything is at rest on the stage.
    still: bool,
    /// The way back is to begin once what is under it is drawn.
    due: bool,
    /// Its tabs, in the order of their tiles.
    pub listed: Vec<u64>,
    pub grid: Grid,
    /// What that was laid out for.
    laid: Option<Laid>,
    pub drawn: HashMap<u64, Plate>,
    /// What the row at the top was drawn from, and the row itself where the window draws it.
    pub bar: Option<u64>,
    pub flat_bar: Option<IconBitmap>,
    pub search: TextField,
    /// The tile that the arrows are on, once any was used.
    pub ring: Option<usize>,
    /// The pictures of Sonari's own pages, and whether they are of its dark ones.
    pub own: HashMap<u64, (bool, IconBitmap)>,
    pub taken: HashMap<u64, Taken>,
    pub turn: u64,
    /// The pages whose pictures are to be asked for, those asked, and those that never came once.
    pub wanted: Vec<u64>,
    pub asked: Vec<(u64, Instant)>,
    pub lost: Vec<u64>,
}

impl Default for Tiles {
    fn default() -> Self {
        Self {
            stage: None,
            open: false,
            seen: false,
            motion: Motion::default(),
            pinch: None,
            let_go: None,
            path: None,
            goes: NEW,
            held: None,
            fades: false,
            still: false,
            due: false,
            listed: Vec::new(),
            grid: Grid::default(),
            laid: None,
            drawn: HashMap::new(),
            bar: None,
            flat_bar: None,
            search: TextField::new("", SEARCH_MOST),
            ring: None,
            own: HashMap::new(),
            taken: HashMap::new(),
            turn: 0,
            wanted: Vec::new(),
            asked: Vec::new(),
            lost: Vec::new(),
        }
    }
}

impl Tiles {
    /// The engine's page that stays in the window over the overview.
    pub(super) fn held(&self) -> Option<u64> {
        self.held.map(|(id, _)| id)
    }

    /// Whether the fingers hold it, so that it goes on by itself once they let go.
    pub(super) fn pinched(&self) -> bool {
        self.pinch.is_some()
    }

    pub(super) fn place_of(&self, id: u64) -> Option<usize> {
        if id == NEW { self.grid.new_tab.map(|_| self.listed.len()) } else { self.listed.iter().position(|&tab| tab == id) }
    }
}

/// Whether `tab` is one of those searched for: every one of `words` is in its title or its address.
fn found(tab: &Tab, label: &str, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let all = format!("{label} {}", tab.url).to_lowercase();
    words.iter().all(|word| all.contains(word.as_str()))
}

/// The tabs' row gives its place to the tiles, as with a single tab; the page stays where it is, or the
/// engine would lay it out again for nothing. In Compact the row is the toolbar itself.
pub(super) fn strip_gives_way(layout: &mut Layout) {
    if layout.tab_strip.take().is_none() {
        return;
    }
    (layout.track, layout.island, layout.more, layout.divider) = (None, None, None, None);
    layout.tabs.clear();
    layout.drops.clear();
    layout.chrome.height = layout.strip_clip - layout.chrome.y;
}

impl SonariApp {
    pub(super) fn toggle_overview(&mut self, window: &mut MakoAppWindow) {
        if self.is_app() || self.is_settings() || self.is_locked() {
            return;
        }
        self.overview = !self.overview;
        if self.overview {
            self.end_naming(true);
            self.side_leaves_keyboard();
            self.blur_address();
            self.searches_leave_keyboard();
            window.take_keyboard_focus();
            // Its page stays in the window, and goes into its tile.
            let there = self.web.host().is_some();
            self.tiles.held = self.tabs.active_id().filter(|&id| there && self.surface_of(id) == Surface::Web).map(|id| (id, Instant::now()));
        }
        self.sync_front();
        self.damage.mark(Damage::Full);
    }

    /// Where the overview is: beside the sidebar, under the toolbar and the Favorites bar.
    fn overview_area(&self) -> RectF {
        let (left, top) = (self.layout.whole().x, self.layout.chrome.bottom());
        RectF::new(left, top, (self.width as f32 - left).max(0.0), (self.height as f32 - top).max(0.0))
    }

    /// Puts the tabs that are to be seen where they go. Whether there are other places for them.
    pub(super) fn lay_overview(&mut self) -> bool {
        let words: Vec<String> = self.tiles.search.text().split_whitespace().map(str::to_lowercase).collect();
        let untitled = self.strings().page_start;
        // In the room there is: this is done at each frame of a scroll.
        let mut listed = std::mem::take(&mut self.tiles.listed);
        listed.clear();
        listed.extend(self.tabs.all().iter().filter(|tab| found(tab, &tab.label(untitled), &words)).map(|tab| tab.id));
        self.tiles.listed = listed;
        let page = self.layout.whole();
        let laid = (self.overview_area(), (page.width, page.height), self.scale, self.tiles.listed.len(), !words.is_empty());
        let anew = self.tiles.laid != Some(laid);
        if anew {
            self.tiles.laid = Some(laid);
            self.tiles.grid = grid(laid.0, laid.1, laid.2, laid.3, laid.4);
        }
        self.overview_scroll = self.overview_scroll.min(self.tiles.grid.most());
        anew
    }

    /// Where the page in front is.
    fn front_page(&self) -> RectF {
        let web = self.tabs.active_id().is_some_and(|id| self.surface_of(id) == Surface::Web);
        if web {
            let at = self.web.front_bounds();
            RectF::new(at.x as f32, at.y as f32, at.width as f32, at.height as f32)
        } else {
            self.layout.page
        }
    }

    /// Before the window is drawn: the overview that was asked for, or left, whatever did it, sets off.
    pub(super) fn meet_overview(&mut self, window: &mut MakoAppWindow) {
        if self.tiles.seen && window.renewals() != self.renewals {
            // Its pictures were of a device that is gone: it is there again, at rest.
            self.tiles.stage = None;
            self.overview_gone();
            self.tiles.open = false;
        }
        self.keep_own_picture();
        if self.overview != self.tiles.open {
            self.tiles.open = self.overview;
            if self.overview { self.overview_comes(window) } else { self.overview_leaves(window) }
        }
        if self.tiles.open {
            let wide = |grid: &Grid| grid.tile(0).map_or(0.0, |tile| tile.width);
            let was = wide(&self.tiles.grid);
            if self.lay_overview() {
                self.stage_again();
                // Larger tiles are for larger pictures.
                if wide(&self.tiles.grid) > was + 1.0 {
                    self.picture_all();
                }
            }
            self.show_tiles(window);
            self.take_pictures(window);
        } else if self.tiles.seen && (self.tiles.grid.area.right(), self.tiles.grid.area.bottom()) != (self.width as f32, self.height as f32) {
            // The window was made another size under it.
            self.overview_gone();
        }
    }

    fn overview_comes(&mut self, window: &MakoAppWindow) {
        let again = self.tiles.seen;
        let sheet = self.front_sheet_picture();
        self.glide.stop();
        self.relayout();
        self.lay_overview();
        let front = self.tabs.active_id().unwrap_or(NEW);
        let n = self.tiles.place_of(front).unwrap_or_default();
        if !again {
            self.overview_scroll = self.tiles.grid.centred(n);
            self.tiles.motion = Motion::still(0.0);
        }
        self.tiles.seen = true;
        if self.tiles.stage.is_none() {
            self.tiles.stage = self.web.host().and_then(|pages| window.stage_layer(pages));
        }
        if self.tiles.stage.is_none() {
            self.tiles.motion = Motion::still(1.0);
            self.let_page_go();
            self.picture_all();
            return;
        }
        (self.tiles.fades, self.tiles.still, self.tiles.due) = (false, false, false);
        self.tiles.goes = front;
        self.raise_stage(self.tiles.grid.area);
        let page = self.front_page();
        self.set_path(page, false);
        let goes = !self.reduced_motion();
        if let Some(stage) = self.tiles.stage.as_mut() {
            let shown = sheet.as_ref().map(|(at, picture)| ((at.x, at.y), (picture.width as usize, picture.height as usize), picture.bgra_premul.as_slice()));
            let _ = stage.sheet(shown);
            // Its own page's tile has its picture at once.
            let _ = stage.fade_page(sheet.is_some().then_some(SHARP));
            if !again {
                let _ = stage.put(self.tiles.motion.place(Instant::now()));
                let _ = stage.fade_bar(false, 0.0, 0.0);
            }
            let (late, long) = if goes { FIELD_COMES } else { (0.0, 0.0) };
            let _ = stage.fade_bar(true, late, long);
        }
        self.picture_all();
        if self.tiles.pinch.is_none() {
            self.set_off(window, 1.0, goes);
        }
        if self.tiles.held.is_some() {
            wake_in(PATIENCE, window.wake_handle());
        }
    }

    fn overview_leaves(&mut self, window: &MakoAppWindow) {
        self.glide.stop();
        self.tiles.held = None;
        self.tiles.wanted.clear();
        self.web.picture_for_tiles(None);
        self.relayout();
        let plain = self.is_locked() || self.closing || window.is_minimized();
        if !self.tiles.seen || self.tiles.stage.is_none() || plain || self.reduced_motion() {
            return self.overview_gone();
        }
        let front = self.tabs.active_id().filter(|id| self.tiles.listed.contains(id));
        self.tiles.goes = front.unwrap_or(NEW);
        // A page that is not there yet, or is being brought, would be a white one: the tile grows
        // to its place, and the page is seen then.
        let id = self.tabs.active_id().unwrap_or_default();
        let web = self.surface_of(id) == Surface::Web;
        let there = !web || self.web.has_made_page(id) && self.tabs.get(id).is_some_and(|tab| !tab.loading);
        // The tabs' row is back, and the tiles go under it.
        let page = self.front_page();
        self.raise_stage(self.layout.whole());
        self.set_path(page, self.tiles.motion.moving() || self.tiles.pinch.is_some());
        (self.tiles.still, self.tiles.due) = (false, true);
        if let Some(stage) = self.tiles.stage.as_mut() {
            let _ = stage.sheet(None);
            let _ = stage.fade_page(Some(if there { SHARP } else { UNSEEN }));
            let _ = stage.fade_bar(false, 0.0, FIELD_GOES);
        }
    }

    /// The stage is in `area` of the window as it is now.
    fn raise_stage(&mut self, area: RectF) {
        let (size, ground, scroll) = ((self.width as f32, self.height as f32), self.overview_ground(), self.overview_scroll);
        if let Some(stage) = self.tiles.stage.as_mut() {
            let _ = stage.show(size, area, ground);
            let _ = stage.scroll(scroll);
        }
    }

    /// The way between `page` and the tile it is of. `on`, it goes on from wherever everything is.
    fn set_path(&mut self, page: RectF, on: bool) {
        let (s, scroll) = (self.scale, self.overview_scroll);
        let area = self.tiles.grid.area;
        let middle = RectF::new(area.center_x() - area.width * 0.15, area.center_y() - area.height * 0.15, area.width * 0.3, area.height * 0.3);
        // With no tile of its own it is in the middle: a search left it out.
        let tile = self.tiles.place_of(self.tiles.goes).and_then(|n| self.tiles.grid.tile(n)).map_or(middle, |tile| {
            let picture = place::picture(tile, s);
            RectF { y: picture.y - scroll, ..picture }
        });
        let at = self.tiles.motion.place(Instant::now());
        let mut path = Path::new(tile, page);
        if let Some(was) = self.tiles.path.filter(|_| on) {
            path = path.on_from(was.fit(at), at);
        }
        self.tiles.path = Some(path);
        let travel = Travel { page, tile, corner: CORNER * s, rest: (path.rest.grown, path.rest.moved) };
        let fades = (!self.tiles.open && self.tiles.goes == NEW).then_some(NEW);
        if let Some(stage) = self.tiles.stage.as_mut() {
            let _ = stage.travel(&travel, fades);
        }
    }

    /// Everything goes to `to` from where it is, or is there at once.
    fn set_off(&mut self, window: &MakoAppWindow, to: f32, goes: bool) {
        let now = Instant::now();
        let tiles = &mut self.tiles;
        let Some(stage) = tiles.stage.as_ref() else {
            return;
        };
        if !goes {
            tiles.motion = Motion::still(to);
            let _ = stage.put(to);
            return window.wake_handle().wake();
        }
        tiles.motion.aim(to, now);
        let (long, places) = tiles.motion.frames(now, PLACES);
        let _ = stage.run(&places[1..], long);
        wake_in(Duration::from_secs_f32(long + 0.005), window.wake_handle());
    }

    /// The window is another size, or the tabs are others: the tiles are where they go now, at once.
    fn stage_again(&mut self) {
        self.raise_stage(self.tiles.grid.area);
        if self.tiles.still {
            self.tiles.still = false;
        } else if self.tiles.stage.is_some() {
            let page = self.front_page();
            self.set_path(page, false);
        }
    }

    /// After the window was drawn, and a page that left it is gone: what waited for that goes on.
    pub(super) fn overview_goes_on(&mut self, window: &MakoAppWindow) {
        if !self.tiles.seen || self.tiles.stage.is_none() {
            return;
        }
        if std::mem::take(&mut self.tiles.due) {
            self.lay_page_under();
            self.tiles.pinch = None;
            self.set_off(window, 0.0, true);
        }
        let now = Instant::now();
        self.tiles.motion.settle(now);
        if self.tiles.open {
            self.page_lands(now);
        } else if !self.tiles.motion.moving() {
            self.overview_gone();
        }
    }

    /// After a page that leaves the window is out of it: the overview is at rest, its tiles under the
    /// row at the top, and where the page was is ready for the next.
    pub(super) fn overview_rests(&mut self) {
        let tiles = &mut self.tiles;
        let goes = tiles.motion.moving() || tiles.pinch.is_some() || tiles.held.is_some();
        if !tiles.open || !tiles.seen || tiles.still || goes || self.leaving == Leaving::Asked {
            return;
        }
        tiles.still = true;
        if let Some(stage) = tiles.stage.as_mut() {
            let _ = stage.still((BAR * self.scale).round());
        }
    }

    /// One of Sonari's own pages comes out of its tile: what was drawn of it under the stage is on it.
    fn lay_page_under(&mut self) {
        let Some(id) = self.tabs.active_id().filter(|&id| self.surface_of(id) != Surface::Web) else {
            return;
        };
        // A new tab's is seen once it is there, as Safari's, unless it has more than a plain ground.
        let plain = self.tiles.goes == NEW && self.surface_of(id) == Surface::Start && self.background_now().is_one_colour();
        if let Some((at, picture)) = self.front_sheet_picture().filter(|_| !plain)
            && let Some(stage) = self.tiles.stage.as_mut()
        {
            let _ = stage.sheet(Some(((at.x, at.y), (picture.width as usize, picture.height as usize), &picture.bgra_premul)));
        }
    }

    /// The page over its tile goes out of sight once the tile has its picture, and out of the window
    /// once nothing moves.
    fn page_lands(&mut self, now: Instant) {
        let Some((id, since)) = self.tiles.held else {
            return;
        };
        let pictured = self.tiles.taken.get(&id).is_some_and(|taken| taken.at >= since);
        if pictured && !self.tiles.fades {
            self.tiles.fades = true;
            let at = self.tiles.motion.place(now);
            // Past where it would have begun to go it goes from there, and near the end at the end.
            let sharp = if at < SHARP.0 { Some(SHARP) } else { (at < 0.9).then_some((at, at + 0.09)) };
            if let Some(stage) = self.tiles.stage.as_ref().filter(|_| sharp.is_some()) {
                let _ = stage.fade_page(sharp);
            }
        }
        let waits = !pictured && now.duration_since(since) < PATIENCE && self.tabs.get(id).is_some();
        if !waits && !self.tiles.motion.moving() && self.tiles.pinch.is_none() {
            self.let_page_go();
        }
    }

    fn let_page_go(&mut self) {
        if self.tiles.held.take().is_some() {
            self.sync_front();
        }
    }

    /// Nothing of it is on screen any more, and nothing of it is kept but what its pages looked like.
    fn overview_gone(&mut self) {
        if let Some(stage) = self.tiles.stage.as_mut() {
            stage.hide();
        }
        let Tiles { stage, open, own, taken, turn, .. } = std::mem::take(&mut self.tiles);
        self.tiles = Tiles { stage, open, own, taken, turn, ..Tiles::default() };
        self.web.picture_for_tiles(None);
    }

    /// The tiles are where `self.overview_scroll` says. False when the window is to draw them.
    pub(super) fn overview_scrolled(&mut self) -> bool {
        let (scroll, page) = (self.overview_scroll, self.front_page());
        let Some(stage) = self.tiles.stage.as_mut() else {
            return false;
        };
        let _ = stage.scroll(scroll);
        if !self.tiles.still {
            self.set_path(page, false);
        }
        if let Some((x, y)) = self.glide.over {
            self.page_hover = self.overview_hit(x, y);
        }
        true
    }


    /// What of the overview is at `(x, y)` of the window.
    pub(super) fn overview_hit(&self, x: f32, y: f32) -> Option<PageHit> {
        let (tiles, s, scroll) = (&self.tiles, self.scale, self.overview_scroll);
        let (mut at, mut spot) = ((x, y + scroll), tiles.grid.at(x, y, scroll, s));
        // On its way, a tile is pressed where it is seen.
        if let Some(path) = tiles.path.filter(|_| !tiles.still && tiles.stage.is_some())
            && spot != Some(Spot::Field)
            && tiles.grid.area.contains(x, y)
        {
            let back = path.back((x, y), tiles.motion.place(Instant::now()));
            at = (back.0, back.1 + scroll);
            spot = tiles.grid.on_grid(at.0, at.1);
        }
        let n = match spot? {
            Spot::New => return Some(PageHit::OverviewNew),
            Spot::Field => {
                let clears = !tiles.search.is_empty() && search_clear_rect(tiles.grid.field, s).contains(x, y);
                return Some(if clears { PageHit::OverviewClear } else { PageHit::OverviewSearch });
            }
            Spot::Tile(n) => n,
        };
        let (tile, index) = (tiles.grid.tile(n)?, self.tabs.index_of(*tiles.listed.get(n)?)?);
        let (tab, at_end) = (self.tabs.all().get(index)?, self.settings().close_at_end);
        if self.overview_closes(tab) && place::close(tile, at_end, s).contains(at.0, at.1) {
            return Some(PageHit::OverviewClose(index));
        }
        if super::tab_bar::sounds(tab) && place::speaker(tile, at_end, s).contains(at.0, at.1) {
            return Some(PageHit::OverviewSound(index));
        }
        Some(PageHit::OverviewTab(index))
    }

    /// Whether `tab` can be closed from its tile: not a pinned one, nor the only one.
    pub(super) fn overview_closes(&self, tab: &Tab) -> bool {
        !tab.pinned && self.tabs.len() > 1
    }

    /// A click on `hit`, of the overview.
    pub(super) fn overview_pressed(&mut self, window: &mut MakoAppWindow, hit: PageHit) {
        match hit {
            PageHit::OverviewTab(n) => {
                self.overview = false;
                if !self.tabs.select(n) {
                    self.sync_front();
                }
                self.relayout();
                self.show_active(window);
                self.after_switch(window);
            }
            // The overview stays.
            PageHit::OverviewClose(n) => {
                if let Some(id) = self.tabs.all().get(n).map(|tab| tab.id) {
                    self.close_tab(window, id);
                }
            }
            PageHit::OverviewSound(n) => {
                if let Some((id, muted)) = self.tabs.all().get(n).map(|tab| (tab.id, tab.muted)) {
                    self.act(window, super::Action::Mute(id, !muted));
                }
            }
            PageHit::OverviewNew => self.new_tab(window),
            PageHit::OverviewClear => {
                self.tiles.search.set_text("");
                self.overview_searched();
            }
            _ => {}
        }
    }

    /// Something else is searched for: its tiles are there at once, from the top.
    pub(super) fn overview_searched(&mut self) {
        self.glide.stop();
        self.overview_scroll = 0.0;
        self.tiles.ring = None;
        self.page_hover = None;
        if self.tiles.stage.is_none() {
            self.damage.mark(Damage::Full);
        }
    }

    /// The search has the keyboard, all of it chosen.
    pub(super) fn search_overview(&mut self) {
        self.tiles.search.select_all();
    }

    /// A key in the overview. False for what is a command of the window's, or nothing here.
    pub(super) fn overview_key(&mut self, window: &mut MakoAppWindow, key: u16, mods: WinModifiers) -> bool {
        if self.surface() != Surface::Overview || self.field_focused || self.side_panel.finds || command_for(key, mods).is_some() {
            return false;
        }
        let empty = self.tiles.search.is_empty();
        let plain = !mods.ctrl && !mods.alt;
        let page = self.tiles.grid.area.height - BAR * self.scale;
        match key {
            vk::ESCAPE if empty => self.toggle_overview(window),
            vk::ESCAPE => self.overview_pressed(window, PageHit::OverviewClear),
            vk::ENTER => match self.tiles.ring {
                Some(n) => {
                    let index = self.tiles.listed.get(n).and_then(|&id| self.tabs.index_of(id));
                    self.overview_pressed(window, index.map_or(PageHit::OverviewNew, PageHit::OverviewTab));
                }
                None if empty => self.toggle_overview(window),
                None => self.search_overview(),
            },
            vk::DOWN if plain => self.move_ring((0, 1)),
            vk::UP if plain => self.move_ring((0, -1)),
            vk::TAB if plain => self.move_ring((if mods.shift { -1 } else { 1 }, 0)),
            vk::LEFT | vk::RIGHT if plain && !mods.shift && (empty || self.tiles.ring.is_some()) => self.move_ring((if key == vk::LEFT { -1 } else { 1 }, 0)),
            vk::PAGE_UP => drop(self.glide_by(Scrolls::Overview, -page)),
            vk::PAGE_DOWN => drop(self.glide_by(Scrolls::Overview, page)),
            _ => {
                let mut clipboard = SystemClipboard;
                match self.tiles.search.key(to_ui_key(key), to_ui_modifiers(mods), &mut clipboard) {
                    FieldEvent::Ignored => return false,
                    FieldEvent::Edited => self.overview_searched(),
                    FieldEvent::Moved | FieldEvent::Kept => {
                        if self.tiles.stage.is_none() {
                            self.damage.mark(Damage::Full);
                        }
                    }
                }
            }
        }
        true
    }

    /// The arrows go from tile to tile, from the one of the tab in front.
    fn move_ring(&mut self, way: (i32, i32)) {
        let to = match self.tiles.ring {
            Some(n) => self.tiles.grid.beside(n, way),
            None => self.tabs.active_id().and_then(|id| self.tiles.place_of(id)).or((self.tiles.grid.len() > 0).then_some(0)),
        };
        // Up from the first row is back to the search.
        self.tiles.ring = to;
        if let Some(n) = to {
            let scroll = self.tiles.grid.revealed(n, self.overview_scroll, self.scale);
            self.glide_to(Scrolls::Overview, scroll);
        }
        if self.tiles.stage.is_none() {
            self.damage.mark(Damage::Full);
        }
    }

    /// Two fingers on the trackpad made what is under them larger by `by` (smaller, below zero), at
    /// `(x, y)`: the page goes into the overview with them, or the tile they are on comes out of it.
    pub(super) fn pinch_overview(&mut self, window: &mut MakoAppWindow, by: f32, (x, y): (f32, f32)) {
        let now = Instant::now();
        if self.tiles.pinch.is_none() {
            let begins = if self.overview { by > 0.0 } else { by < 0.0 };
            if !begins || self.reduced_motion() || self.web.host().is_none() {
                return;
            }
            // Fingers that stood still were taken for gone, and go on from where everything is.
            let (from, on) = (f32::from(u8::from(self.overview)), self.tiles.seen && self.tiles.motion.moving());
            if self.overview && !on {
                let Some(id) = self.overview_hit(x, y).and_then(|hit| match hit {
                    PageHit::OverviewTab(n) => self.tabs.all().get(n).map(|tab| tab.id),
                    _ => None,
                }) else {
                    return;
                };
                self.tiles.goes = id;
                let page = self.layout.whole();
                self.tiles.still = false;
                self.set_path(page, false);
            }
            let at = if on { self.tiles.motion.place(now) } else { from };
            self.tiles.pinch = Some(Pinch::begin(from, at, now));
            if !self.overview {
                self.toggle_overview(window);
            }
        }
        if let Some(pinch) = self.tiles.pinch.as_mut() {
            pinch.turn(by, now);
        }
    }

    /// One frame of it, while the fingers hold it.
    pub(super) fn step_overview(&mut self, dt: f32, now: Instant) {
        let Some(pinch) = self.tiles.pinch.as_mut().filter(|_| self.tiles.open && !self.tiles.due) else {
            return;
        };
        let at = pinch.step(dt);
        self.tiles.motion.held(at, pinch.speed());
        if let Some(stage) = self.tiles.stage.as_ref() {
            let _ = stage.put(at);
        }
        if pinch.over(now) {
            self.tiles.let_go = Some(pinch.end());
        }
    }

    /// The fingers let go: it goes on by itself, the way it was going.
    pub(super) fn end_pinch(&mut self, window: &mut MakoAppWindow) {
        let Some(to) = self.tiles.let_go.take() else {
            return;
        };
        if to > 0.5 {
            self.tiles.pinch = None;
            self.set_off(window, 1.0, true);
        } else if self.tiles.pinch.is_some_and(|pinch| pinch.from < 0.5) {
            self.toggle_overview(window);
        } else if let Some(n) = self.tabs.index_of(self.tiles.goes) {
            self.overview_pressed(window, PageHit::OverviewTab(n));
        } else {
            // Its tab was closed meanwhile.
            self.tiles.pinch = None;
            self.set_off(window, 1.0, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use shell_core::sonari::Tabs;

    use super::*;

    #[test]
    fn a_search_finds_words_in_any_order_in_titles_and_addresses() {
        let mut tabs = Tabs::default();
        tabs.open("https://recipes.example/garlic-bread", true);
        let tab = tabs.active().unwrap();
        let words = |typed: &str| typed.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>();
        for typed in ["", "gar", "BREAD garlic", "recipes", "warm"] {
            assert!(found(tab, "Warm Bread", &words(typed)), "{typed}");
        }
        for typed in ["garlix", "garlic soup"] {
            assert!(!found(tab, "Warm Bread", &words(typed)), "{typed}");
        }
    }
}
