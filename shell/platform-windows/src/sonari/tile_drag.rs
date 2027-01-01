//! Favorites put in another order by hand on the Start Page: among themselves, in a folder that is a
//! widget, and from one to the other. The one dragged goes with the pointer as its own tile; the others
//! make room for it where it would land, and a folder's middle takes it in.

use mako_ui::canvas::Canvas;
use mako_ui::geom::RectF;
use shell_core::sonari::library::Place;
use shell_core::sonari::start::{Kind, WidgetId, WidgetKind};

use super::favorites::{Drop, Held};
use super::pages::{Entry, PageHit};
use super::widgets::sections::Moves;
use super::widgets::{StartData, StartGeom, View, start_geometry, tile_size};
use super::{Damage, SonariApp, Surface};

/// How far past the tiles they still make room for what is dragged, across and down, in DIPs.
const PAST: (f32, f32) = (28.0, 14.0);
/// Of an icon 72 across, its corners' radius.
const CORNER: f32 = 20.0 / 72.0;
/// The room of its shadow, round it.
const PAD: f32 = 18.0;

/// A tile as it shows now.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tile {
    rect: RectF,
    id: u64,
    folder: bool,
    hit: PageHit,
}

/// The favorites of a folder where they are on the page.
struct Tiles {
    id: WidgetId,
    folder: u64,
    tiles: Vec<Tile>,
    /// They are lines, one under the other.
    lines: bool,
    /// The panel they are on, which takes what is over any of it.
    panel: Option<RectF>,
}

/// Where what is dragged goes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Goes {
    /// In this place among the tiles.
    Slot(usize),
    Into(u64, RectF),
}

/// Where on a tile it was taken: how far from its icon's corner, how large that is in pixels, and whether
/// it is one of Safari's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Grab {
    at: (f32, f32),
    side: f32,
    flat: bool,
}

/// The lists of favorites of `data` as they are laid out in `geom`: the page's own, which are those of
/// folder `own`, and of each widget that is a folder, which `folder_of` tells.
fn lists(data: &StartData, geom: &StartGeom, own: u64, folder_of: impl Fn(WidgetId) -> Option<u64>) -> Vec<Tiles> {
    let on = data.items.iter().enumerate().filter_map(|(n, item)| {
        let folder = match item.kind {
            Kind::Favorites => own,
            Kind::Folder => folder_of(item.id).filter(|folder| *folder != 0)?,
            _ => return None,
        };
        let spots = geom.spots.iter().filter(|spot| spot.panel == n).filter_map(|spot| Some((data.favorite_at(item, spot.hit)?, spot)));
        let tiles = spots.map(|(entry, spot)| Tile { rect: spot.rect, id: entry.favorite, folder: entry.folder.is_some(), hit: spot.hit }).collect();
        let panel = (!matches!(item.view, View::Section(_))).then(|| geom.panels[n].rect);
        Some(Tiles { id: item.id, folder, tiles, lines: item.shows.lines, panel })
    });
    on.collect()
}

/// Where favorite `held` goes with the pointer at `(x, y)`; `None` away from the tiles.
fn goes(list: &Tiles, held: u64, (x, y): (f32, f32), s: f32) -> Option<Goes> {
    let tiles = &list.tiles;
    if !list.panel.is_some_and(|panel| panel.contains(x, y)) {
        let all = tiles.iter().map(|tile| tile.rect).reduce(super::start_backdrop::both).filter(|_| list.panel.is_none())?;
        let (across, down) = (PAST.0 * s, PAST.1 * s);
        if x < all.x - across || x > all.right() + across || y < all.y - down || y > all.bottom() + down {
            return None;
        }
    }
    // The nearest of the nearest line.
    let away = |tile: &Tile| ((tile.rect.center_y() - y).abs(), (tile.rect.center_x() - x).abs());
    let near = (0..tiles.len()).min_by(|&a, &b| {
        let (a, b) = (away(&tiles[a]), away(&tiles[b]));
        a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
    });
    // An empty folder takes its first.
    let Some(near) = near else {
        return Some(Goes::Slot(0));
    };
    // One of another folder comes in from past the last.
    let now = tiles.iter().position(|tile| tile.id == held);
    let tile = tiles[near];
    if !tile.folder || now == Some(near) {
        return Some(Goes::Slot(near));
    }
    let along = if list.lines { (y - tile.rect.y) / tile.rect.height.max(1.0) } else { (x - tile.rect.x) / tile.rect.width.max(1.0) };
    if (0.25..=0.75).contains(&along) {
        return Some(Goes::Into(tile.id, tile.rect));
    }
    // A folder only gives its place to what went past its middle, or it would never be reached.
    let after = now.is_some_and(|now| now < near);
    match (after == (along > 0.75), now) {
        (true, _) => Some(Goes::Slot(near)),
        (false, Some(now)) => Some(Goes::Slot(now)),
        (false, None) => Some(Goes::Slot((near + 1).min(tiles.len()))),
    }
}

/// Where in its folder the favorite that was `from`th in it, or in another one, is to be put for it
/// to be `slot`th: the place is told as the list is before.
fn place_for(slot: usize, from: Option<usize>) -> usize {
    slot + usize::from(from.is_some_and(|from| slot > from))
}

/// Has `shown` keep a place at `slot` for favorite `held`, which goes with the pointer; without one,
/// where it was. One that is not among them is `own`.
fn make_room(shown: &mut Vec<Entry>, held: u64, slot: Option<usize>, own: Option<Entry>) {
    let was = shown.iter().position(|entry| entry.favorite == held);
    let tile = match was {
        Some(n) => Some(shown.remove(n)),
        None => own.filter(|_| slot.is_some()),
    };
    if let (Some(mut tile), Some(at)) = (tile, slot.or(was)) {
        tile.dimmed = true;
        shown.insert(at.min(shown.len()), tile);
    }
}

impl SonariApp {
    /// The Start Page's favorites with the place of the one that is dragged left empty.
    pub(super) fn with_room(&self, shown: Vec<Entry>) -> Vec<Entry> {
        self.with_room_in(self.start_folder(), shown)
    }

    /// The same of those of `folder`, wherever they are shown.
    pub(super) fn with_room_in(&self, folder: u64, mut shown: Vec<Entry>) -> Vec<Entry> {
        if let Some(held) = self.fav_held.filter(|held| held.moved) {
            let slot = held.slot.filter(|slot| slot.0 == folder).map(|slot| slot.1);
            make_room(&mut shown, held.id, slot, self.library.favorite(held.id).map(super::favorites::entry_of));
        }
        shown
    }

    /// The favorites on the page in front, laid out as `geom`.
    fn tile_lists(&self, data: &StartData, geom: &StartGeom) -> Vec<Tiles> {
        lists(data, geom, self.start_folder(), |id| match self.board()?.widget(id)?.kind {
            WidgetKind::Folder { folder } => Some(folder),
            _ => None,
        })
    }

    /// Where on its tile favorite `id` was taken, the button having gone down at `from`.
    pub(super) fn tile_grab(&self, id: u64, from: (f32, f32)) -> Option<Grab> {
        let (data, geom) = self.surfaces.start.as_ref().filter(|_| self.surface() == Surface::Start)?;
        if !self.layout.page.contains(from.0, from.1) {
            return None;
        }
        let lists = self.tile_lists(data, geom);
        let (list, tile) = lists.iter().find_map(|list| Some((list, list.tiles.iter().find(|tile| tile.id == id && tile.rect.contains(from.0, from.1))?)))?;
        // A line goes as what comes from the bar does.
        if list.lines {
            return None;
        }
        let (s, rect) = (self.scale, tile.rect);
        let shows = &data.items.iter().find(|item| item.id == list.id)?.shows;
        let (corner, side) = match list.panel {
            None => ((rect.x, rect.y), rect.width),
            Some(_) => {
                let side = (tile_size(shows).2 * s).round();
                ((rect.center_x() - side * 0.5, rect.y + 6.0 * s), side)
            }
        };
        Some(Grab { at: (from.0 - corner.0, from.1 - corner.1), side, flat: list.panel.is_none() })
    }

    /// Where `held` would land at `(x, y)` among the tiles, and the place it has there meanwhile, in its
    /// folder.
    pub(super) fn among_tiles(&self, held: &Held, x: f32, y: f32) -> Option<(Drop, Option<(u64, usize)>)> {
        let on_page = self.surface() == Surface::Start && self.editing.is_none() && self.layout.page.contains(x, y);
        if !on_page || self.is_covered(x, y) {
            return None;
        }
        let (data, _) = self.surfaces.start.as_ref()?;
        // Where they come to rest, whatever is still on its way.
        let geom = start_geometry(self.layout.page, self.scale, data, self.start_scroll);
        let lists = self.tile_lists(data, &geom);
        let (list, goes) = lists.iter().find_map(|list| Some((list, goes(list, held.id, (x, y), self.scale)?)))?;
        let inside = |folder: u64| folder == held.id || self.library.favorite_path(folder).contains(&held.id);
        match goes {
            Goes::Into(into, rect) if !inside(into) => Some((Drop::Into(into, rect), held.slot)),
            Goes::Into(..) => Some((held.over?, held.slot)),
            // A folder does not go into itself, nor into one that is no more.
            Goes::Slot(_) if inside(list.folder) || self.library.favorites_in(list.folder).is_none() => None,
            Goes::Slot(slot) => {
                let from = self.library.favorite_place(held.id).filter(|place| place.folder == list.folder).map(|place| place.at);
                let rect = list.tiles.get(slot).map_or_else(RectF::default, |tile| tile.rect);
                Some((Drop::Between(Place { folder: list.folder, at: place_for(slot, from) }, rect), Some((list.folder, slot))))
            }
        }
    }

    /// The tiles are about to be in another order: they go to it from where they are now.
    pub(super) fn tiles_go(&mut self) {
        let still = self.reduced_motion();
        if self.surface() == Surface::Start && self.editing.is_none() {
            self.start_moves = self.surfaces.start.as_ref().filter(|_| !still).map(|(data, geom)| Moves::from(data, geom));
        }
        self.damage.mark(Damage::Full);
    }

    /// The folder's tile that would take in what is dragged, which is lit.
    pub(super) fn tile_taking(&self) -> Option<PageHit> {
        let Some(Drop::Into(folder, rect)) = self.fav_held.filter(|held| held.moved)?.over else {
            return None;
        };
        let (data, geom) = self.surfaces.start.as_ref()?;
        let lists = self.tile_lists(data, geom);
        let all = || lists.iter().flat_map(|list| &list.tiles).filter(|tile| tile.id == folder);
        // It may be on two widgets: the one under the pointer.
        all().find(|tile| tile.rect.contains(rect.center_x(), rect.center_y())).or_else(|| all().next()).map(|tile| tile.hit)
    }

    /// The widget whose favorites are under `(x, y)` and go on past it, with the part of it they are
    /// seen in.
    pub(super) fn tiles_over(&self, x: f32, y: f32) -> Option<(WidgetId, RectF)> {
        let (data, geom) = self.surfaces.start.as_ref()?;
        let panel = &geom.panels[geom.panel_at(x, y)?];
        let of = data.items.iter().find(|item| item.id == panel.id).filter(|item| matches!(item.kind, Kind::Favorites | Kind::Folder));
        of.filter(|_| panel.over > 0.0).map(|_| (panel.id, panel.inside))
    }

    /// The tile taken at `grab`, under the pointer at `at`.
    pub(super) fn show_tile_ghost(&mut self, entry: &Entry, grab: Grab, at: (f32, f32)) {
        let s = self.scale;
        let (side, pad) = (grab.side.round(), (PAD * s).round());
        let whole = (side + pad * 2.0) as usize;
        self.ghost_pixels.clear();
        self.ghost_pixels.resize(whole * whole, 0);
        let dark = self.dark();
        let icon = RectF::new(pad, pad, side, side);
        let palette = self.palette();
        let mut canvas = Canvas::new(&mut self.ghost_pixels, whole, whole);
        // Over the others, by a soft shadow.
        for n in (1..=5u8).rev() {
            let by = f32::from(n) * 2.0 * s;
            let under = RectF::new(icon.x - by, icon.y - by + 3.0 * s, side + by * 2.0, side + by * 2.0);
            canvas.fill_rounded_rect(under, side * CORNER + by, 0x0D_000000);
        }
        if grab.flat {
            self.scene.draw_start_icon(&mut canvas, icon, entry, &self.site_icons, dark);
        } else {
            self.scene.draw_entry_icon(&mut canvas, icon, entry, &self.site_icons, &palette);
        }
        let to = ((at.0 - grab.at.0 - pad).round(), (at.1 - grab.at.1 - pad).round());
        if let Some(layer) = self.ghost_layer.as_mut() {
            layer.set_animated(false);
            let _ = layer.show_panel(to.0 as i32, to.1 as i32, whole as u32, whole as u32, &self.ghost_pixels, None);
            self.ghost_shown = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::pages::Section;
    use super::super::widgets::tests::{item, page};
    use super::*;

    fn goes(tiles: &[Tile], held: u64, at: (f32, f32), s: f32) -> Option<Goes> {
        super::goes(&Tiles { id: 1, folder: 0, tiles: tiles.to_vec(), lines: false, panel: None }, held, at, s)
    }

    /// Two lines of four, a folder the third.
    fn eight() -> Vec<Tile> {
        let at = |n: usize| RectF::new(100.0 + 94.0 * (n % 4) as f32, 50.0 + 131.0 * (n / 4) as f32, 72.0, 119.0);
        (0..8).map(|n| Tile { rect: at(n), id: n as u64 + 1, folder: n == 2, hit: PageHit::Start(Section::Favorites, n) }).collect()
    }

    /// The tiles after the one held went to a place.
    fn moved(tiles: &[Tile], held: u64, slot: usize) -> Vec<Tile> {
        let mut order: Vec<(u64, bool)> = tiles.iter().map(|t| (t.id, t.folder)).collect();
        let from = order.iter().position(|o| o.0 == held).unwrap();
        let own = order.remove(from);
        order.insert(slot, own);
        order.into_iter().zip(tiles).map(|((id, folder), t)| Tile { rect: t.rect, id, folder, hit: t.hit }).collect()
    }

    #[test]
    fn it_goes_to_the_place_under_the_pointer_and_stays_there() {
        let tiles = eight();
        let over = |n: usize| (tiles[n].rect.center_x(), tiles[n].rect.center_y());
        assert_eq!(goes(&tiles, 1, over(1), 1.0), Some(Goes::Slot(1)));
        assert_eq!(goes(&tiles, 1, over(6), 1.0), Some(Goes::Slot(6)));
        // Once it is there, the same pointer leaves it there.
        assert_eq!(goes(&moved(&tiles, 1, 6), 1, over(6), 1.0), Some(Goes::Slot(6)));
        // Between two, the nearest; past the last of a line, the last.
        assert_eq!(goes(&tiles, 1, (tiles[3].rect.right() + 20.0, 60.0), 1.0), Some(Goes::Slot(3)));
        // Far from all of them, nowhere.
        assert_eq!(goes(&tiles, 1, (20.0, 60.0), 1.0), None);
        assert_eq!(goes(&tiles, 1, (150.0, 400.0), 1.0), None);
        assert_eq!(goes(&[], 1, (150.0, 100.0), 1.0), None);
    }

    #[test]
    fn a_folder_takes_it_in_its_middle_and_gives_way_past_it() {
        let tiles = eight();
        let folder = tiles[2].rect;
        let at = |along: f32| (folder.x + folder.width * along, folder.center_y());
        let into = Some(Goes::Into(3, folder));
        // Coming from its left, it waits before the middle and gives its place after it.
        assert_eq!([goes(&tiles, 1, at(0.1), 1.0), goes(&tiles, 1, at(0.5), 1.0), goes(&tiles, 1, at(0.9), 1.0)], [Some(Goes::Slot(0)), into, Some(Goes::Slot(2))]);
        // From its right, the other way round.
        assert_eq!([goes(&tiles, 7, at(0.9), 1.0), goes(&tiles, 7, at(0.5), 1.0), goes(&tiles, 7, at(0.1), 1.0)], [Some(Goes::Slot(6)), into, Some(Goes::Slot(2))]);
        // The folder itself goes anywhere, over its own place too.
        assert_eq!(goes(&tiles, 3, at(0.5), 1.0), Some(Goes::Slot(2)));
    }

    #[test]
    fn where_it_shows_is_where_it_is_put() {
        // Every move there is among five: what is asked of the library puts it where it was seen.
        for from in 0..5usize {
            for slot in 0..5usize {
                let mut list: Vec<usize> = (0..5).collect();
                let mut at = place_for(slot, Some(from));
                let own = list.remove(from);
                if from < at {
                    at -= 1;
                }
                list.insert(at, own);
                assert_eq!(list.iter().position(|n| *n == from), Some(slot), "{from} to {slot}");
            }
        }
        assert_eq!(place_for(2, None), 2);
    }

    #[test]
    fn the_others_make_room_and_nothing_is_lost() {
        let entry = |n: u64| Entry { favorite: n, ..Entry::new(&n.to_string(), "https://a.example/") };
        let list = || (1..=4).map(entry).collect::<Vec<_>>();
        let order = |list: &[Entry]| list.iter().map(|e| (e.favorite, e.dimmed)).collect::<Vec<_>>();
        let mut shown = list();
        make_room(&mut shown, 1, Some(2), None);
        assert_eq!(order(&shown), [(2, false), (3, false), (1, true), (4, false)]);
        // Away from them its own place is left empty.
        let mut shown = list();
        make_room(&mut shown, 3, None, None);
        assert_eq!(order(&shown), [(1, false), (2, false), (3, true), (4, false)]);
        // One of another folder has a place while it is over them, and none after.
        let mut shown = list();
        make_room(&mut shown, 9, Some(9), Some(entry(9)));
        assert_eq!(order(&shown)[4], (9, true));
        let mut shown = list();
        make_room(&mut shown, 9, None, Some(entry(9)));
        assert_eq!(shown, list());
    }

    #[test]
    fn a_panel_takes_it_anywhere_and_an_empty_one_its_first() {
        let panel = Some(RectF::new(80.0, 20.0, 500.0, 400.0));
        let mut list = Tiles { id: 1, folder: 7, tiles: eight(), lines: false, panel };
        assert_eq!(super::goes(&list, 1, (560.0, 410.0), 1.0), Some(Goes::Slot(7)));
        assert_eq!(super::goes(&list, 1, (590.0, 200.0), 1.0), None, "past it is another's");
        list.tiles.clear();
        assert_eq!(super::goes(&list, 1, (300.0, 200.0), 1.0), Some(Goes::Slot(0)));
    }

    #[test]
    fn a_folder_among_lines_takes_it_in_its_middle_from_over_and_under() {
        let line = |n: usize| Tile { rect: RectF::new(100.0, 50.0 + 32.0 * n as f32, 300.0, 30.0), id: n as u64 + 1, folder: n == 1, hit: PageHit::Start(Section::Favorites, n) };
        let list = Tiles { id: 1, folder: 0, tiles: (0..4).map(line).collect(), lines: true, panel: Some(RectF::new(80.0, 20.0, 400.0, 300.0)) };
        let at = |along: f32| (120.0, 82.0 + 30.0 * along);
        let over = |along: f32| super::goes(&list, 1, at(along), 1.0);
        assert_eq!([over(0.1), over(0.5), over(0.9)], [Some(Goes::Slot(0)), Some(Goes::Into(2, list.tiles[1].rect)), Some(Goes::Slot(1))]);
    }

    #[test]
    fn each_folder_on_the_page_has_its_own() {
        let mut data = page(3, 0, 0, 0);
        for (n, entry) in data.favorites.iter_mut().enumerate() {
            entry.favorite = n as u64 + 1;
        }
        let inside = (11..=12).map(|n| Entry { favorite: n, ..Entry::new("a", "https://a.example/") }).collect();
        let folder = |id: u64, entries: Vec<Entry>| item(id, Kind::Folder, View::Tiles { title: String::new(), entries, nothing: String::new() });
        data.items.push(folder(90, inside));
        data.items.push(folder(91, Vec::new()));
        let geom = start_geometry(RectF::new(0.0, 0.0, 1400.0, 900.0), 1.0, &data, 0.0);
        let found = lists(&data, &geom, 0, |id| Some(if id == 90 { 40 } else { 0 }));
        let told: Vec<_> = found.iter().map(|list| (list.folder, list.tiles.iter().map(|tile| tile.id).collect::<Vec<_>>(), list.panel.is_some())).collect();
        assert_eq!(told, [(0, vec![1, 2, 3], true), (40, vec![11, 12], true)], "one that no folder was chosen for takes nothing");
    }
}
