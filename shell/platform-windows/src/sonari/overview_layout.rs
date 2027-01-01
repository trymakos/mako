//! Where everything of the tab overview is, as Safari has it: a tile for each tab and one for a new
//! tab, in rows of four at most, large when they are few, and the search field over them.

use mako_ui::geom::RectF;

/// The row at the top that has the search field, in DIPs as all here.
pub(super) const BAR: f32 = 38.0;
/// The room over the first row, under that one.
const TOP: f32 = 25.0;
/// Between a row and the next, and under the last.
const ROW_GAP: f32 = 45.0;
/// The part of a tile over its page's picture: the site's icon and the title.
pub(super) const HEADER: f32 = 25.0;
pub(super) const CORNER: f32 = 13.0;
/// From the sides to the first and the last of a row, besides what is between two of them.
const SIDE: f32 = 30.0;
/// Between two, from four on.
const GAP: f32 = 20.0;
/// So much room for each, before there are fewer of them in a row.
const LEAST: f32 = 180.0;
const MOST_IN_ROW: usize = 4;
/// The search field: how wide, how high, and how far from the end.
const FIELD: (f32, f32) = (182.0, 26.0);
const FIELD_END: f32 = 9.0;

/// The overview laid out, in pixels of the window, its rows not scrolled.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Grid {
    /// All it has.
    pub area: RectF,
    pub tiles: Vec<RectF>,
    /// None while something is searched for.
    pub new_tab: Option<RectF>,
    /// Down to the end of the last row, from the top of the area.
    pub height: f32,
    pub field: RectF,
    /// How many there are in a row.
    pub columns: usize,
}

/// What of the overview is somewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Spot {
    Tile(usize),
    New,
    Field,
}

/// How much of the width goes between `n` tiles: with one or two they stand well apart.
fn margin(width: f32, n: usize) -> f32 {
    match n {
        0 => 0.0,
        1 => 0.4 * width / 2.0,
        2 => 0.2 * width / 3.0,
        3 => 0.1 * width / 4.0,
        _ => GAP,
    }
}

/// Lays out `count` tabs in `area`, each tile as high for its width as the page that is `page` in
/// size. `searching`, there is none for a new tab.
pub(super) fn grid(area: RectF, page: (f32, f32), s: f32, count: usize, searching: bool) -> Grid {
    let width = area.width / s;
    let n = count + usize::from(!searching);
    let most = ((width / LEAST).floor() as usize).clamp(1, MOST_IN_ROW);
    let columns = n.clamp(1, most);
    let gap = margin(width, n);
    let inset = gap + SIDE;
    let wide = ((width - inset * 2.0 - (columns - 1) as f32 * gap) / columns as f32).max(1.0);
    let tall = wide * page.1.max(1.0) / page.0.max(1.0) + HEADER;
    let place = |n: usize| {
        let (row, column) = ((n / columns) as f32, (n % columns) as f32);
        let (x, y) = (inset + column * (wide + gap), BAR + TOP + row * (tall + ROW_GAP));
        // On whole pixels, as far as it reaches.
        let (left, top) = ((area.x + x * s).round(), (area.y + y * s).round());
        RectF::new(left, top, (wide * s).round(), (tall * s).round())
    };
    let rows = n.div_ceil(columns) as f32;
    let (field_w, field_h) = ((FIELD.0 * s).round(), (FIELD.1 * s).round());
    Grid {
        area,
        tiles: (0..count).map(place).collect(),
        new_tab: (!searching).then(|| place(count)),
        height: ((BAR + TOP + rows * (tall + ROW_GAP)) * s).round(),
        field: RectF::new((area.right() - FIELD_END * s).round() - field_w, (area.y + BAR * 0.5 * s - field_h * 0.5).round(), field_w, field_h),
        columns,
    }
}

impl Grid {
    /// How far it can be scrolled.
    pub(super) fn most(&self) -> f32 {
        (self.height - self.area.height).max(0.0)
    }

    /// The `n`th tile, the one for a new tab after those of the tabs.
    pub(super) fn tile(&self, n: usize) -> Option<RectF> {
        self.tiles.get(n).copied().or(self.new_tab.filter(|_| n == self.tiles.len()))
    }

    pub(super) fn len(&self) -> usize {
        self.tiles.len() + usize::from(self.new_tab.is_some())
    }

    /// How far it is scrolled for the `n`th to be half way down.
    pub(super) fn centred(&self, n: usize) -> f32 {
        self.tile(n).map_or(0.0, |tile| (tile.center_y() - self.area.y - self.area.height * 0.5).round().clamp(0.0, self.most()))
    }

    /// How far it is scrolled for the `n`th to be all in sight, being at `scroll` now.
    pub(super) fn revealed(&self, n: usize, scroll: f32, s: f32) -> f32 {
        let Some(tile) = self.tile(n) else {
            return scroll;
        };
        let (bar, room) = (BAR * s, TOP * s);
        let top = tile.y - self.area.y - bar - room;
        let bottom = tile.bottom() - self.area.y + room - self.area.height;
        scroll.max(bottom).min(top).clamp(0.0, self.most()).round()
    }

    /// What is at `(x, y)` of the window, scrolled by `scroll`.
    pub(super) fn at(&self, x: f32, y: f32, scroll: f32, s: f32) -> Option<Spot> {
        if !self.area.contains(x, y) {
            return None;
        }
        if self.field.contains(x, y) {
            return Some(Spot::Field);
        }
        // The rows go under what is at the top.
        if y < self.area.y + BAR * s {
            return None;
        }
        self.on_grid(x, y + scroll)
    }

    /// The tile at a point of the rows themselves.
    pub(super) fn on_grid(&self, x: f32, y: f32) -> Option<Spot> {
        if let Some(n) = self.tiles.iter().position(|tile| tile.contains(x, y)) {
            return Some(Spot::Tile(n));
        }
        self.new_tab.filter(|tile| tile.contains(x, y)).map(|_| Spot::New)
    }

    /// The one that an arrow goes to from the `n`th. None from the first row up.
    pub(super) fn beside(&self, n: usize, (across, down): (i32, i32)) -> Option<usize> {
        let (last, n) = (self.len().checked_sub(1)? as i32, n as i32);
        let columns = self.columns as i32;
        let to = n + across + down * columns;
        if down > 0 && to > last {
            // To the last row, when it is shorter than where it comes from.
            return Some(if n / columns < last / columns { last } else { n } as usize);
        }
        if down < 0 && to < 0 {
            return None;
        }
        Some(to.clamp(0, last) as usize)
    }
}

/// What a tile has of its page, under its header.
pub(super) fn picture(tile: RectF, s: f32) -> RectF {
    let header = (HEADER * s).round();
    RectF::new(tile.x, tile.y + header, tile.width, (tile.height - header).max(1.0))
}

/// What closes a tab, in its tile's first upper corner, or in the other (`at_end`).
pub(super) fn close(tile: RectF, at_end: bool, s: f32) -> RectF {
    corner(tile, at_end, s)
}

/// Its speaker, in the corner across from that.
pub(super) fn speaker(tile: RectF, at_end: bool, s: f32) -> RectF {
    corner(tile, !at_end, s)
}

fn corner(tile: RectF, at_end: bool, s: f32) -> RectF {
    let (side, from) = ((19.0 * s).round(), (5.0 * s).round());
    let x = if at_end { tile.right() - from - side } else { tile.x + from };
    RectF::new(x, tile.y + (2.0 * s).round(), side, side)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Safari's window in its pictures: 1324 by 728, 52 of them the toolbar's.
    fn safaris(count: usize, strip: f32) -> Grid {
        grid(RectF::new(0.0, 52.0, 1324.0, 676.0), (1324.0, 676.0 - strip), 1.0, count, false)
    }

    #[test]
    fn the_tiles_are_where_safaris_are() {
        // Read off its own pictures, one tab, two and five: where the first begins, how wide it is and
        // where the next one is.
        for (count, strip, left, wide, next) in [(1, 0.0, 118.0, 500.0, 707.0), (2, 33.0, 63.0, 377.0, 473.0), (5, 33.0, 50.0, 291.0, 361.0)] {
            let g = safaris(count, strip);
            let second = g.tile(1).expect("there is always another");
            assert!((g.tiles[0].x - left).abs() <= 1.0, "{count}: {:?}", g.tiles[0]);
            assert!((g.tiles[0].width - wide).abs() <= 1.5, "{count}: {:?}", g.tiles[0]);
            assert!((second.x - next).abs() <= 1.5, "{count}: {second:?}");
            assert_eq!(g.tiles[0].y, 115.0);
        }
        let g = safaris(1, 0.0);
        assert!((g.tiles[0].bottom() - 396.0).abs() <= 1.0, "{:?}", g.tiles[0]);
        assert_eq!((g.field.x, g.field.right(), g.field.y, g.field.height), (1133.0, 1315.0, 58.0, 26.0));
    }

    #[test]
    fn there_are_four_in_a_row_at_most_and_fewer_in_a_narrow_window() {
        let columns = |width: f32, count: usize| grid(RectF::new(0.0, 0.0, width, 600.0), (width, 600.0), 1.0, count, false).columns;
        assert_eq!([1, 2, 3, 4, 12, 40].map(|n| columns(1920.0, n)), [2, 3, 4, 4, 4, 4]);
        assert_eq!([500.0, 700.0, 300.0, 100.0].map(|w| columns(w, 12)), [2, 3, 1, 1]);
    }

    #[test]
    fn all_of_it_is_reached_and_nothing_lies_on_anything_at_every_scale() {
        for s in [1.0, 1.25, 1.5, 2.0] {
            for count in [0, 1, 2, 3, 5, 12, 40] {
                for searching in [false, true] {
                    let area = RectF::new(264.0 * s, 52.0 * s, 1100.0 * s, 700.0 * s);
                    let g = grid(area, (1100.0, 667.0), s, count, searching);
                    assert_eq!(g.len(), count + usize::from(!searching));
                    let all: Vec<RectF> = (0..g.len()).filter_map(|n| g.tile(n)).collect();
                    for (n, tile) in all.iter().enumerate() {
                        assert!(tile.x >= area.x && tile.right() <= area.right(), "{s} {count} {n}");
                        assert!(tile.bottom() - area.y <= g.height);
                        assert!([tile.x, tile.y, tile.width, tile.height].iter().all(|v| v.fract() == 0.0));
                        assert!(all[n + 1..].iter().all(|next| next.x >= tile.right() || next.y >= tile.bottom()));
                        for scroll in [g.centred(n), g.revealed(n, 0.0, s), g.revealed(n, g.most(), s)] {
                            assert!((0.0..=g.most()).contains(&scroll));
                            assert!(tile.bottom() - scroll <= area.bottom() && tile.y - scroll >= area.y + BAR * s, "{s} {count} {n}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn what_is_under_the_search_field_is_not_hit_through_it() {
        let g = safaris(12, 33.0);
        let (s, far) = (1.0, g.most());
        assert_eq!(g.at(g.field.center_x(), g.field.center_y(), far, s), Some(Spot::Field));
        assert_eq!(g.at(g.tiles[0].center_x(), 60.0, 80.0, s), None, "its row went under the top");
        assert_eq!(g.at(g.tiles[0].center_x(), g.tiles[0].center_y(), 0.0, s), Some(Spot::Tile(0)));
        let new = g.new_tab.expect("nothing is searched for");
        assert_eq!(g.at(new.center_x(), new.center_y() - far, far, s), Some(Spot::New));
        assert_eq!(g.at(-1.0, 300.0, 0.0, s), None);
    }

    #[test]
    fn the_arrows_go_by_rows_and_up_out_of_the_first() {
        // Two rows of four and one of two, the last of them for a new tab.
        let g = safaris(9, 33.0);
        assert_eq!(g.beside(0, (1, 0)), Some(1));
        assert_eq!(g.beside(3, (1, 0)), Some(4));
        assert_eq!(g.beside(0, (-1, 0)), Some(0));
        assert_eq!(g.beside(1, (0, 1)), Some(5));
        assert_eq!(g.beside(7, (0, 1)), Some(9), "to the end of a shorter row");
        assert_eq!(g.beside(9, (0, 1)), Some(9));
        assert_eq!(g.beside(2, (0, -1)), None, "to the search field");
        assert_eq!(g.beside(9, (0, -1)), Some(5));
        let none = grid(RectF::new(0.0, 0.0, 900.0, 600.0), (900.0, 600.0), 1.0, 0, true);
        assert_eq!((none.beside(0, (1, 0)), none.most()), (None, 0.0));
    }

    #[test]
    fn what_closes_a_tab_and_its_speaker_are_across_from_each_other() {
        let tile = RectF::new(100.0, 50.0, 300.0, 200.0);
        let (first, last) = (close(tile, false, 1.0), close(tile, true, 1.0));
        assert_eq!((first.x, first.y, first.width), (105.0, 52.0, 19.0));
        assert_eq!(last.right(), 395.0);
        assert_eq!((speaker(tile, false, 1.0), speaker(tile, true, 1.0)), (last, first));
        assert_eq!(picture(tile, 2.0).y, 100.0);
    }
}
