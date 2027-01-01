//! The gallery: a wide sheet over the page's foot, the groups of widgets down its side and each of
//! them once, as large as is asked for. What is on it and where that goes; nothing here draws.

use mako_ui::cupertino as cup;
use mako_ui::geom::RectF;
use shell_core::SonariStrings;
use shell_core::sonari::start::{Group, Kind, Size};

use super::panel::{BAR, Card, Command, Field, MARGIN, PanelGeom, Row, Shown};
use super::rows::{Told, group_name, kind_name};

/// The most the sheet takes, in DIPs, and the least of its height worth opening.
const WIDEST: f32 = 1040.0;
const TALLEST: f32 = 452.0;
const LEAST: f32 = 320.0;
/// Of the column down its side, and round all of it.
const ASIDE: f32 = 196.0;
const PAD: f32 = 16.0;
/// Between two of its cards, and between two in the narrow panel.
const GAP: f32 = 16.0;
const NEAR: f32 = 10.0;
/// So many looks, and pages, are side by side in the narrow panel, and how large each is.
pub(super) const LOOKS: usize = 3;
pub(super) const PAGES: usize = 2;
const LOOK: (f32, f32) = (88.0, 54.0);
const PAGE: (f32, f32) = (137.0, 96.0);
/// How large a widget is in the gallery, of what it is on the page, and the most a card takes.
const PART: f32 = 0.52;
/// The least width a card has for its name.
const NAMED: f32 = 92.0;
const MOST: (f32, f32) = (360.0, 176.0);
/// A card's name under it.
const UNDER: f32 = 22.0;

/// The groups as they are offered: all of them, then each.
pub(super) fn groups() -> impl Iterator<Item = Option<Group>> {
    std::iter::once(None).chain(Group::ALL.into_iter().map(Some))
}

/// What a group is told by in the column.
fn sign(group: Option<Group>) -> char {
    match group {
        None => cup::SQUARE_GRID_2X2,
        Some(Group::Browsing) => cup::GLOBE,
        Some(Group::Time) => cup::CLOCK,
        Some(Group::Writing) => cup::PENCIL,
        Some(Group::Pictures) => cup::PHOTO,
        Some(Group::Tools) => cup::EQUAL,
        Some(Group::Computer) => cup::DESKTOPCOMPUTER,
    }
}

/// How much smaller than on the page a widget is on its card.
pub(super) fn part(kind: Kind, size: Size) -> f32 {
    let (w, h) = kind.size(size);
    PART.min(MOST.0 / w as f32).min(MOST.1 / h as f32)
}

/// How large a card's picture is, in DIPs.
pub(super) fn seen(shown: Shown) -> (f32, f32) {
    match shown {
        Shown::Widget(kind, size) => {
            let ((w, h), part) = (kind.size(size), part(kind, size));
            ((w as f32 * part).round(), (h as f32 * part).round())
        }
        Shown::Look(..) => LOOK,
        Shown::Page(_) => PAGE,
    }
}

/// How wide a card is, its name with it.
fn slot(shown: Shown) -> f32 {
    let wide = seen(shown).0;
    if matches!(shown, Shown::Widget(..)) { wide.max(NAMED) } else { wide }
}

const fn gap(shown: Shown) -> f32 {
    if matches!(shown, Shown::Widget(..)) { GAP } else { NEAR }
}

/// How tall a line of cards is, their names with them.
pub(super) fn line_height(cards: &[Card]) -> f32 {
    cards.iter().map(|c| seen(c.shown).1).fold(0.0, f32::max) + UNDER + 10.0
}

/// Where each of a line's cards is, its name with it, on `rect`: their names are in one line.
pub(super) fn places(cards: &[Card], rect: RectF, s: f32) -> Vec<RectF> {
    let mut x = rect.x;
    let tallest = cards.iter().map(|c| seen(c.shown).1).fold(0.0, f32::max);
    let place = |card: &Card| {
        let (w, h) = (slot(card.shown), seen(card.shown).1);
        let at = RectF::new(x.round(), rect.y + ((tallest - h) * s).round(), (w * s).round(), ((h + UNDER) * s).round());
        x += (w + gap(card.shown)) * s;
        at
    };
    cards.iter().map(place).collect()
}

/// `cards` in as many lines as it takes for none to be wider than `wide` DIPs.
fn lines(cards: Vec<Card>, wide: f32) -> Vec<Vec<Card>> {
    let mut lines: Vec<Vec<Card>> = Vec::new();
    let mut x = 0.0;
    for card in cards {
        let w = slot(card.shown);
        match lines.last_mut() {
            Some(line) if x + w <= wide => line.push(card),
            _ => {
                lines.push(vec![card]);
                x = 0.0;
            }
        }
        x += w + GAP;
    }
    lines
}

/// Whether what is written in `text` is in `name`, whatever the case and the accents.
fn names(name: &str, text: &str) -> bool {
    let plain = |s: &str| shell_core::menu_bar::fold_latin_lower(s);
    text.split_whitespace().all(|word| plain(name).contains(&plain(word)))
}

/// The widgets there are for what is looked for, in `group` or, looked for by name, in all.
pub(super) fn found(t: &SonariStrings, group: Option<Group>, search: &str) -> Vec<Kind> {
    let looking = !search.trim().is_empty();
    let of = |kind: Kind| match looking {
        true => names(kind_name(t, kind), search) || names(group_name(t, Some(kind.group())), search),
        false => group.is_none_or(|g| kind.group() == g),
    };
    Kind::ALL.into_iter().filter(|&kind| of(kind)).collect()
}

impl Told<'_> {
    /// The gallery's rows, and how many of them are down its side: `wide` DIPs are for the others.
    pub(super) fn gallery(&self, wide: f32, wrap: &mut dyn FnMut(&str) -> Vec<String>) -> (Vec<Row>, usize) {
        let t = self.t;
        let looking = !self.search.trim().is_empty();
        let sizes = [t.widget_size_auto, t.widget_size_s, t.widget_size_m, t.widget_size_l, t.widget_size_xl];
        let at = self.size.and_then(|size| Size::ALL.iter().position(|&one| one == size)).map_or(0, |n| n + 1);
        let mut rows = vec![Row::Search, Row::Segments { field: Field::CardSize, name: String::new(), names: sizes.map(str::to_string).to_vec(), at: Some(at) }];
        rows.extend(groups().enumerate().map(|(n, group)| Row::Group {
            glyph: sign(group),
            name: group_name(t, group).to_string(),
            command: Command::Pick(Field::Group, n),
            on: !looking && group == self.group,
        }));
        let aside = rows.len();
        let page = self.edit.page();
        let kinds = found(t, self.group, self.search);
        if kinds.is_empty() {
            rows.push(Row::Words(wrap(t.arrange_none_found)));
        }
        for group in Group::ALL {
            let mut these: Vec<Kind> = kinds.iter().copied().filter(|kind| kind.group() == group).collect();
            if these.is_empty() {
                continue;
            }
            these.sort_by_key(|kind| self.had.contains(kind));
            rows.push(Row::Heading(group_name(t, Some(group)).to_string()));
            let card = |kind: Kind| Card { shown: Shown::Widget(kind, self.size.unwrap_or_else(|| kind.first_size())), name: kind_name(t, kind), there: !page.takes(kind), on: false };
            rows.extend(lines(these.into_iter().map(card).collect(), wide).into_iter().map(Row::Cards));
        }
        (rows, aside)
    }
}

/// Where the sheet is on `page` when it is open, over the bar.
pub(super) fn sheet_rect(page: RectF, s: f32) -> RectF {
    let by = MARGIN * s;
    let foot = page.bottom() - by * 2.0 - BAR * s;
    let wide = (page.width - by * 2.0).min(WIDEST * s).round();
    // As tall as there is room for, some of the page being seen over it.
    let tall = (TALLEST * s).min((page.height * 0.62).max(LEAST * s)).min(foot - page.y - by).round();
    RectF::new((page.center_x() - wide * 0.5).round(), (foot - tall).round(), wide, tall)
}

/// How much of the sheet's width its cards have, in DIPs.
pub(super) fn cards_wide(rect: RectF, s: f32) -> f32 {
    rect.width / s - ASIDE - PAD * 2.0 - 28.0
}

/// The sheet at `rect` with `rows`, the first `aside` of them down its side, the others scrolled by
/// so many pixels.
pub(super) fn sheet_geometry(rect: RectF, rows: &[Row], aside: usize, scroll: f32, s: f32) -> PanelGeom {
    let pad = (PAD * s).round();
    let side = (28.0 * s).round();
    let column = RectF::new(rect.x + pad, rect.y + pad, ((ASIDE - PAD) * s).round(), rect.height - pad * 2.0);
    let list = RectF::new(column.right() + pad, rect.y, rect.right() - column.right() - pad, rect.height);
    // In a low window the groups are closer together: none is out of reach.
    let (groups, others): (Vec<&Row>, Vec<&Row>) = rows.iter().take(aside).partition(|row| matches!(row, Row::Group { .. }));
    let left = column.height / s - others.iter().map(|row| row.height()).sum::<f32>();
    let of = |x: f32, y: &mut f32, wide: f32, row: &Row| {
        let tall = if matches!(row, Row::Group { .. }) { row.height().min(left / groups.len() as f32) } else { row.height() };
        let tall = (tall * s).floor().max(1.0);
        let at = RectF::new(x, y.round(), wide, tall);
        *y += tall;
        at
    };
    let (mut down, mut y) = (column.y, list.y + (6.0 * s).round() - scroll);
    let from = y;
    let all = rows.iter().enumerate();
    let rows = all.map(|(n, row)| if n < aside { of(column.x, &mut down, column.width, row) } else { of(list.x, &mut y, list.width - pad - side, row) }).collect();
    PanelGeom {
        rect,
        title: RectF::default(),
        close: RectF::new(rect.right() - pad - side + 4.0 * s, rect.y + (14.0 * s).round(), side, side),
        list,
        rows,
        aside,
        height: y - from + pad,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sonari::widgets::panel::PanelHit;

    fn cards(kind: Kind) -> Vec<Card> {
        Size::ALL.iter().map(|&size| Card { shown: Shown::Widget(kind, size), name: "", there: false, on: false }).collect()
    }

    /// Nothing is over another or out of the sheet, however narrow the window.
    #[test]
    fn every_card_has_its_place_on_the_sheet() {
        for (w, h, s) in [(1600.0, 1000.0, 1.0), (760.0, 620.0, 1.0), (1700.0, 1100.0, 1.5), (2600.0, 1700.0, 2.0)] {
            let page = RectF::new(0.0, 80.0, w, h);
            let rect = sheet_rect(page, s);
            assert!(rect.x >= 0.0 && rect.right() <= w && rect.y > page.y && rect.bottom() < page.bottom() - BAR * s);
            let wide = cards_wide(rect, s);
            let mut rows = vec![Row::Search];
            for kind in Kind::ALL {
                rows.push(Row::Heading(String::new()));
                rows.extend(lines(cards(kind), wide).into_iter().map(Row::Cards));
            }
            let geom = sheet_geometry(rect, &rows, 1, 0.0, s);
            let mut last = 0.0;
            for (row, at) in rows.iter().zip(&geom.rows).skip(1) {
                assert!(at.y >= last - 1.0);
                last = at.bottom();
                let Row::Cards(cards) = row else { continue };
                let places = places(cards, *at, s);
                assert!(places.windows(2).all(|two| two[1].x > two[0].right()));
                assert!(places.iter().all(|p| p.bottom() <= at.bottom()), "{cards:?}");
                assert!(places.last().unwrap().right() <= geom.close.x + 4.0 * s || cards.len() == 1, "{cards:?} {w}");
            }
        }
    }

    /// Each of the groups is pressed where it is seen, in the lowest window too.
    #[test]
    fn no_group_is_out_of_the_sheet() {
        for high in [330.0, 420.0, 900.0] {
            let rect = sheet_rect(RectF::new(0.0, 80.0, 1200.0, high), 1.0);
            let mut rows = vec![Row::Search];
            rows.extend(groups().map(|group| Row::Group { glyph: sign(group), name: String::new(), command: Command::Undo, on: false }));
            let geom = sheet_geometry(rect, &rows, rows.len(), 0.0, 1.0);
            assert!(geom.rows.last().unwrap().bottom() <= rect.bottom() && geom.rows.iter().all(|row| row.height >= 20.0), "{high} {:?}", geom.rows);
        }
    }

    #[test]
    fn the_column_stays_while_the_cards_go_by() {
        let page = RectF::new(0.0, 0.0, 1400.0, 900.0);
        let rows = vec![Row::Search, Row::Heading(String::new()), Row::Cards(cards(Kind::Clock)), Row::Cards(cards(Kind::Calendar))];
        let rect = sheet_rect(page, 1.0);
        let (still, moved) = (sheet_geometry(rect, &rows, 1, 0.0, 1.0), sheet_geometry(rect, &rows, 1, 60.0, 1.0));
        assert_eq!(still.rows[0], moved.rows[0]);
        assert_eq!(still.rows[2].y - 60.0, moved.rows[2].y);
        assert_eq!(still.height, moved.height);
        let first = places(&cards(Kind::Clock), still.rows[2], 1.0)[0];
        assert_eq!(still.hit(&rows, first.center_x(), first.center_y(), 1.0), Some(PanelHit::Part { row: 2, part: 0 }));
        // The search field is hit wherever the cards are.
        let field = still.rows[0];
        assert_eq!(moved.hit(&rows, field.center_x(), field.y + 10.0, 1.0), Some(PanelHit::Part { row: 0, part: 0 }));
    }

    #[test]
    fn a_name_finds_its_widget_in_any_group() {
        let t = shell_core::sonari_strings_in(shell_core::i18n::Language::PtBr);
        assert_eq!(found(t, Some(Group::Pictures), "relogio mun"), vec![Kind::World]);
        assert!(found(t, Some(Group::Pictures), "").iter().all(|k| k.group() == Group::Pictures));
        assert_eq!(found(t, None, "  ").len(), Kind::ALL.len());
        assert!(found(t, None, "xyzxyz").is_empty());
    }
}
