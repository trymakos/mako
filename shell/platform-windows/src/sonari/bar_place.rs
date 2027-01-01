//! Where the toolbar's items go, from the list the window has of them ([`BarItem`]).
//!
//! As Safari's: the Smart Search field in the middle, what stands before it from the start and what
//! stands after it to the end, with the room that is left in the spaces that stretch. Buttons side by
//! side share one capsule of glass, and a space between two parts them. When not all fit, those of
//! least priority go under the "»" at the end, the last of them first.

use shell_core::sonari::bar_buttons::BarButton;
use shell_core::sonari::toolbar::BarItem;
use shell_ui::RectF;

use super::bar_buttons::{BarPart, parts_of};
use super::glass::{EDGE, GAP, ITEM, NAV_W};
use super::layout::{Hit, snap};

/// The least of Safari's field, and of Compact's bar of tabs, that a button is worth, in DIPs.
pub(super) const FIELD_LEAST: f32 = 248.0;
pub(super) const TABS_LEAST: f32 = 276.0;
/// What Back and Forward, New Tab and the like leave it: a window has them at any width.
pub(super) const FIELD_FLOOR: f32 = 180.0;
const FIELD_MOST: f32 = 640.0;
/// How much of the window the field takes.
const FIELD_SHARE: f32 = 0.41;
/// From what stands before Compact's bar to it, when that is no button's capsule.
const TABS_AFTER: f32 = 8.0;
/// A space that does not stretch.
const SPACE: f32 = 8.0;
/// Left clear at each end of a capsule of three and more, whose symbols are the widest: Safari's stand
/// 10.5 to 11 points in from its glass. One alone is a circle.
const ENDS: f32 = 3.0;

/// What they are placed in, in pixels.
#[derive(Clone, Copy, Debug)]
pub(super) struct Room {
    pub s: f32,
    /// Where the capsules start, down from the window's top.
    pub top: f32,
    /// Where the first item may stand, after the window's buttons and the sidebar's.
    pub from: f32,
    /// Where the last has to end.
    pub end: f32,
    /// The middle of the toolbar.
    pub middle: f32,
    /// How wide the window is.
    pub window: f32,
    /// The field is Compact's bar of tabs, which takes all there is.
    pub tabs: bool,
    /// How much wider the shield is with the number beside it.
    pub count: f32,
    /// How wide the groups' picker is where it stands apart from the sidebar's button, and the least of
    /// it. None when there is none, or it is beside that button.
    pub picker: Option<(f32, f32)>,
}

impl Room {
    /// The least of the field while any button is there that can go.
    fn least(&self) -> f32 {
        if self.tabs { TABS_LEAST * self.s } else { FIELD_LEAST * self.s }
    }

    /// Where the items have to end, with the "»" there or not.
    fn end_with(&self, more: bool) -> f32 {
        if more { self.end - (ITEM * self.s).round() - (GAP * self.s).round() } else { self.end }
    }
}

/// A button, or the field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Cell {
    pub hit: Hit,
    pub rect: RectF,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Placed {
    /// The buttons in their capsules, from the start.
    pub cells: Vec<Cell>,
    pub capsules: Vec<RectF>,
    /// The cells of each capsule: the first, and the one past the last.
    runs: Vec<(usize, usize)>,
    /// Back and Forward's capsule. Empty without them.
    pub nav: RectF,
    /// The groups' picker, where it stands apart from the sidebar's button.
    pub picker: Option<RectF>,
    /// The field, or all the room Compact's tabs have.
    pub field: RectF,
    pub more: Option<RectF>,
    /// Those with no room, in their order.
    pub hidden: Vec<Hit>,
    /// Every item that is seen, spaces too, by its place in the list.
    pub items: Vec<(usize, RectF)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Button,
    Nav,
    Picker,
    Field,
}

/// Things that stand together and go together.
#[derive(Clone, Debug)]
struct Piece {
    at: usize,
    item: BarItem,
    kind: Kind,
    hits: Vec<Hit>,
}

impl Piece {
    /// How wide one of its buttons is.
    fn button(&self, room: &Room) -> f32 {
        let more = if self.item == BarItem::Privacy { room.count } else { 0.0 };
        (ITEM * room.s).round() + more
    }
}

/// The items as pieces and spaces.
#[derive(Clone, Debug)]
enum Thing {
    Piece(Piece),
    Space(usize),
    Stretch(usize),
}

impl Thing {
    /// How long it stays as the window gets narrower. None for what never goes under the "»".
    fn priority(&self) -> Option<u16> {
        match self {
            Self::Piece(piece) if piece.kind != Kind::Field => Some(piece.item.priority()),
            _ => None,
        }
    }
}

/// Pieces in one capsule, and what is before it: fixed room, and the spaces there.
struct Block {
    pieces: Vec<Piece>,
    before: f32,
    spaces: Vec<(usize, bool)>,
    wide: f32,
}

/// What `item` is made of.
pub(super) fn hits_of(item: BarItem) -> Vec<Hit> {
    match item {
        BarItem::Sidebar => vec![Hit::Sidebar],
        BarItem::Groups => vec![Hit::TabGroups],
        BarItem::BackForward => vec![Hit::Back, Hit::Forward],
        BarItem::Privacy => vec![Hit::Privacy],
        BarItem::Extension(id) => vec![Hit::Extension(id)],
        BarItem::Field => vec![Hit::Address],
        BarItem::Home => vec![Hit::Home],
        BarItem::Downloads => vec![Hit::Downloads],
        BarItem::Favorites => vec![Hit::Favorites],
        BarItem::Share => vec![Hit::Share],
        BarItem::NewTab => vec![Hit::NewTab],
        BarItem::Overview => vec![Hit::Overview],
        BarItem::Button(button) => parts_of(&[button]).map(Hit::Bar).collect(),
        BarItem::Extensions | BarItem::FlexibleSpace | BarItem::Space => Vec::new(),
    }
}

/// The item of the toolbar that `hit` is, or is part of.
pub(super) fn item_of(hit: Hit) -> Option<BarItem> {
    match hit {
        Hit::Extension(id) => Some(BarItem::Extension(id)),
        Hit::Bar(BarPart::Smaller | BarPart::Larger) => Some(BarItem::Button(BarButton::Zoom)),
        Hit::Bar(BarPart::One(button)) => Some(BarItem::Button(button)),
        _ => BarItem::PALETTE.into_iter().filter(|item| !matches!(item, BarItem::Button(_))).find(|item| hits_of(*item).contains(&hit)),
    }
}

fn things(items: &[BarItem], room: &Room) -> Vec<Thing> {
    let mut out = Vec::with_capacity(items.len());
    for (at, &item) in items.iter().enumerate() {
        let mut put = |kind: Kind, hits: Vec<Hit>| out.push(Thing::Piece(Piece { at, item, kind, hits }));
        match item {
            // The one beside it was placed with it.
            BarItem::Sidebar => {}
            BarItem::Groups if room.picker.is_none() => {}
            BarItem::Groups => put(Kind::Picker, hits_of(item)),
            BarItem::BackForward => put(Kind::Nav, hits_of(item)),
            BarItem::Field => put(Kind::Field, hits_of(item)),
            // Only the place where they come: each of them is an item.
            BarItem::Extensions => {}
            BarItem::Space => out.push(Thing::Space(at)),
            BarItem::FlexibleSpace => out.push(Thing::Stretch(at)),
            _ => put(Kind::Button, hits_of(item)),
        }
    }
    out
}

/// How far in from its capsule's glass the first of `pieces` is.
fn ends(pieces: &[Piece], s: f32) -> f32 {
    // The shield and the extensions, before the field, stand as close as one alone.
    let slim = pieces.iter().all(|piece| matches!(piece.item, BarItem::Privacy | BarItem::Extension(_)));
    let count: usize = pieces.iter().map(|piece| piece.hits.len()).sum();
    match count {
        _ if slim => 0.0,
        0 | 1 => 0.0,
        2 => (ENDS * 0.5 * s).round(),
        _ => (ENDS * s).round(),
    }
}

/// `things` in blocks, with what is between them. The last has what follows the last piece.
fn blocks(things: &[Thing], room: &Room) -> (Vec<Block>, Block) {
    let s = room.s;
    let gap = (GAP * s).round();
    let mut out: Vec<Block> = Vec::new();
    let mut spaces: Vec<(usize, bool)> = Vec::new();
    let mut past_field = false;
    for thing in things {
        let piece = match thing {
            Thing::Space(at) => {
                spaces.push((*at, false));
                continue;
            }
            Thing::Stretch(at) => {
                spaces.push((*at, true));
                continue;
            }
            Thing::Piece(piece) => piece,
        };
        let last = out.last().and_then(|block| block.pieces.first()).map(|piece| piece.kind);
        if spaces.is_empty() && last == Some(Kind::Button) && piece.kind == Kind::Button {
            if let Some(block) = out.last_mut() {
                block.pieces.push(piece.clone());
            }
            continue;
        }
        let still = spaces.iter().filter(|(_, stretches)| !stretches).count() as f32;
        let stretches = spaces.iter().any(|(_, stretches)| *stretches);
        // A space between two buttons is what parts them; any other adds to what is between them.
        let parts = f32::from(u8::from(still > 0.0 && !stretches && last == Some(Kind::Button) && piece.kind == Kind::Button));
        let natural = match (last, piece.kind) {
            (None, _) => 0.0,
            (Some(kind), Kind::Field) if room.tabs && kind != Kind::Button => TABS_AFTER * s,
            (Some(Kind::Field), _) if room.tabs || stretches => EDGE * s,
            _ if past_field && stretches => EDGE * s,
            _ => gap,
        };
        past_field |= piece.kind == Kind::Field;
        out.push(Block { pieces: vec![piece.clone()], before: natural + SPACE * s * (still - parts), spaces: std::mem::take(&mut spaces), wide: 0.0 });
    }
    for block in &mut out {
        block.wide = match block.pieces[0].kind {
            Kind::Button => block.pieces.iter().map(|piece| piece.button(room) * piece.hits.len() as f32).sum::<f32>() + ends(&block.pieces, s) * 2.0,
            Kind::Nav => (NAV_W * s).round(),
            Kind::Picker => room.picker.map_or(0.0, |(wide, _)| wide),
            Kind::Field => 0.0,
        };
    }
    let still = spaces.iter().filter(|(_, stretches)| !stretches).count() as f32;
    (out, Block { pieces: Vec::new(), before: SPACE * s * still, spaces, wide: 0.0 })
}

/// What `things` take without the field and what stretches. The groups' picker counts for its least.
fn taken(things: &[Thing], room: &Room) -> f32 {
    let (blocks, rest) = blocks(things, room);
    let slack = room.picker.filter(|_| blocks.iter().any(|b| b.pieces[0].kind == Kind::Picker)).map_or(0.0, |(wide, least)| (wide - least).max(0.0));
    blocks.iter().map(|block| block.before + block.wide).sum::<f32>() + rest.before - slack
}

/// What was chosen to be seen: [`placed`](Self::placed) says where.
pub(super) struct Chosen {
    things: Vec<Thing>,
    hidden: Vec<(usize, Vec<Hit>)>,
}

/// Which of `items` there is room for.
pub(super) fn choose(items: &[BarItem], room: &Room) -> Chosen {
    let s = room.s;
    let mut things = things(items, room);
    let mut hidden: Vec<(usize, Vec<Hit>)> = Vec::new();
    loop {
        let lowest = things.iter().filter_map(Thing::priority).min();
        let least = if lowest == Some(0) { room.least() } else { FIELD_FLOOR * s };
        if room.from + taken(&things, room) + least <= room.end_with(!hidden.is_empty()) + 0.5 {
            break;
        }
        // A space that does not stretch goes before what a window has at any width.
        let space = things.iter().rposition(|thing| matches!(thing, Thing::Space(_))).filter(|_| lowest != Some(0));
        let Some(n) = space.or_else(|| things.iter().rposition(|thing| lowest.is_some() && thing.priority() == lowest)) else {
            break;
        };
        if let Thing::Piece(piece) = things.remove(n) {
            hidden.push((piece.at, piece.hits));
        }
    }
    hidden.sort_by_key(|(at, _)| *at);
    Chosen { things, hidden }
}

impl Chosen {
    /// What is left for what stands at the start, which gives its name up before a button goes.
    pub(super) fn spare(&self, room: &Room) -> f32 {
        (self.end(room) - room.from - taken(&self.things, room) - room.least()).max(0.0)
    }

    fn end(&self, room: &Room) -> f32 {
        room.end_with(!self.hidden.is_empty())
    }

    pub(super) fn placed(&self, room: &Room) -> Placed {
        let s = room.s;
        let item = (ITEM * s).round();
        let mut out = Placed::default();
        let end = self.end(room);
        if !self.hidden.is_empty() {
            out.more = Some(snap(RectF::new(room.end - item, room.top, item, item)));
            out.hidden = self.hidden.iter().flat_map(|(_, hits)| hits.iter().copied()).collect();
        }
        // The picker gives way first.
        let full = room.picker.map_or(0.0, |(wide, _)| taken(&self.things, &Room { picker: Some((wide, wide)), ..*room }));
        let over = (room.from + full + room.least() - end).max(0.0);
        let mut room = *room;
        if let Some((wide, least)) = room.picker.as_mut().map(|(wide, least)| (wide, *least)) {
            *wide = (*wide - over).max(least);
        }
        let (blocks, rest) = blocks(&self.things, &room);
        let Some(middle) = blocks.iter().position(|block| block.pieces[0].kind == Kind::Field) else {
            return out;
        };
        let before: f32 = room.from + blocks[..middle].iter().map(|b| b.before + b.wide).sum::<f32>() + blocks[middle].before;
        let after: f32 = blocks[middle + 1..].iter().map(|b| b.before + b.wide).sum::<f32>() + rest.before;
        let space = (end - after - before).max(0.0);
        let field = if room.tabs {
            RectF::new(before, room.top, space, item)
        } else {
            let least = FIELD_FLOOR * s;
            let wide = space.min(FIELD_MOST * s).min((room.window * FIELD_SHARE).max(least));
            // In the middle while there is room for it there; a long start moves it on.
            let x = if wide >= least { (room.middle - wide * 0.5).round().clamp(before, (end - after - wide).max(before)) } else { before };
            RectF::new(x, room.top, wide, item)
        };
        out.field = snap(field);

        let count = |blocks: &[Block], last: &Block| blocks.iter().chain([last]).flat_map(|b| &b.spaces).filter(|(_, stretches)| *stretches).count().max(1) as f32;
        // Every space that stretches before the field has an equal part of what is left there.
        let share = (field.x - before) / count(&blocks[..middle], &blocks[middle]);
        let mut x = room.from;
        for block in &blocks[..middle] {
            x = out.put(block, x, share, &room);
        }
        out.spaces(&blocks[middle], x, share, field.x);
        out.items.push((blocks[middle].pieces[0].at, out.field));
        let share = (end - after - field.right()).max(0.0) / count(&blocks[middle + 1..], &rest);
        let mut x = field.right();
        for block in &blocks[middle + 1..] {
            x = out.put(block, x, share, &room);
        }
        out.spaces(&rest, x, share, end);
        out.items.sort_by_key(|(at, _)| *at);
        out
    }
}

impl Placed {
    /// The spaces before `block`, from `x` to `to`.
    fn spaces(&mut self, block: &Block, x: f32, share: f32, to: f32) {
        let stretching = block.spaces.iter().filter(|(_, stretches)| *stretches).count();
        if block.spaces.is_empty() {
            return;
        }
        // What is between two capsules anyway goes to the spaces there.
        let each = (to - x - share * stretching as f32) / block.spaces.len() as f32;
        let mut x = x;
        for &(at, stretches) in &block.spaces {
            let wide = (each + if stretches { share } else { 0.0 }).max(0.0);
            self.items.push((at, RectF::new(x, self.top_of(), wide, self.tall_of())));
            x += wide;
        }
    }

    fn top_of(&self) -> f32 {
        self.field.y
    }

    fn tall_of(&self) -> f32 {
        self.field.height
    }

    /// Puts `block` after `x`; where it ends.
    fn put(&mut self, block: &Block, x: f32, share: f32, room: &Room) -> f32 {
        let s = room.s;
        let item = (ITEM * s).round();
        let stretching = block.spaces.iter().filter(|(_, stretches)| *stretches).count() as f32;
        let at = x + block.before + share * stretching;
        self.spaces(block, x, share, at);
        let rect = snap(RectF::new(at, room.top, block.wide, item));
        let first = &block.pieces[0];
        match first.kind {
            Kind::Nav => {
                // The two cells keep a button's width; the rest is the air under the rounded ends.
                let pad = ((rect.width - item * 2.0) * 0.5).floor().max(0.0);
                self.nav = rect;
                self.cells.push(Cell { hit: Hit::Back, rect: RectF::new(rect.x + pad, room.top, item, item) });
                self.cells.push(Cell { hit: Hit::Forward, rect: RectF::new(rect.right() - pad - item, room.top, item, item) });
                self.items.push((first.at, rect));
            }
            Kind::Picker => {
                self.picker = Some(rect);
                self.items.push((first.at, rect));
            }
            Kind::Field => {}
            Kind::Button => {
                self.capsules.push(rect);
                let first = self.cells.len();
                let mut next = rect.x + ends(&block.pieces, s);
                for piece in &block.pieces {
                    let (start, wide) = (next, piece.button(room));
                    for &hit in &piece.hits {
                        self.cells.push(Cell { hit, rect: snap(RectF::new(next, room.top, wide, item)) });
                        next += wide;
                    }
                    self.items.push((piece.at, snap(RectF::new(start, room.top, next - start, item))));
                }
                self.runs.push((first, self.cells.len()));
            }
        }
        at + block.wide
    }

    /// Has everything on its way from where it `was`: as `far` as 0 to 1. What was not there is in its
    /// place at once, and the glass goes with what is in it.
    pub(super) fn come_from(&mut self, was: &Self, far: f32) {
        let way = |from: f32, to: f32| from + (to - from) * far;
        let on_the_way = |from: RectF, to: RectF| snap(RectF { x: way(from.x, to.x), width: way(from.width, to.width), ..to });
        let rest: Vec<RectF> = self.cells.iter().map(|cell| cell.rect).collect();
        for cell in &mut self.cells {
            if let Some(from) = was.cell(cell.hit) {
                cell.rect = on_the_way(from, cell.rect);
            }
        }
        for (capsule, &(first, past)) in self.capsules.iter_mut().zip(&self.runs) {
            let pad = rest[first].x - capsule.x;
            let cells = &self.cells[first..past];
            let from = cells.iter().map(|cell| cell.rect.x).fold(f32::MAX, f32::min) - pad;
            let to = cells.iter().map(|cell| cell.rect.right()).fold(f32::MIN, f32::max) + pad;
            (capsule.x, capsule.width) = (from, to - from);
        }
        if self.nav.width > 0.0 && was.nav.width > 0.0 {
            self.nav = on_the_way(was.nav, self.nav);
        }
        self.field = on_the_way(was.field, self.field);
        if let (Some(from), Some(to)) = (was.picker, self.picker.as_mut()) {
            *to = on_the_way(from, *to);
        }
    }

    /// Compact's arrows go while they lead nowhere. What is between them and the tabs moves over to where
    /// they were, and the tabs have the room. `start` is where what stands before all of this ends.
    pub(super) fn without_nav(&mut self, start: f32) {
        let nav = self.nav;
        if nav.width <= 0.0 {
            return;
        }
        let ahead = nav.x < self.field.x;
        let shells = self.capsules.iter().chain(&self.picker).chain([&self.field]);
        let before = shells.filter(|shell| shell.width > 0.0 && shell.right() <= nav.x + 0.5).map(|shell| shell.right()).fold(start, f32::max);
        let gone = nav.right() - before;
        let (from, to, by) = if ahead { (nav.right(), self.field.x, -gone) } else { (self.field.right(), nav.x, gone) };
        self.cells.retain(|cell| !matches!(cell.hit, Hit::Back | Hit::Forward));
        self.items.retain(|(_, rect)| *rect != nav);
        let cells = self.cells.iter_mut().map(|cell| &mut cell.rect);
        let items = self.items.iter_mut().map(|(_, rect)| rect);
        for rect in cells.chain(items).chain(&mut self.capsules).chain(&mut self.picker) {
            if rect.x >= from - 0.5 && rect.right() <= to + 0.5 {
                rect.x += by;
            }
        }
        if ahead {
            self.field.x -= gone;
        }
        self.field.width += gone;
        self.nav = RectF { x: before, width: 0.0, ..nav };
    }

    pub(super) fn cell(&self, hit: Hit) -> Option<RectF> {
        self.cells.iter().find(|cell| cell.hit == hit).map(|cell| cell.rect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::sonari::toolbar::{Asked, BarItem::*, Kind as Window, Toolbar};

    fn room(width: f32, s: f32) -> Room {
        Room { s, top: (8.0 * s).round(), from: 180.0 * s, end: (width - EDGE) * s, middle: width * 0.5 * s, window: width * s, tabs: false, count: 0.0, picker: None }
    }

    fn placed(items: &[BarItem], room: &Room) -> Placed {
        choose(items, room).placed(room)
    }

    #[test]
    fn the_number_beside_the_shield_has_room_of_its_own() {
        for s in [1.0, 1.5, 2.0] {
            let without = placed(&standard(), &room(1400.0, s));
            let with = placed(&standard(), &Room { count: 14.0 * s, ..room(1400.0, s) });
            let (a, b) = (without.cell(Hit::Privacy).unwrap(), with.cell(Hit::Privacy).unwrap());
            assert_eq!(b.width - a.width, 14.0 * s);
            let capsule = with.capsules.iter().find(|c| c.contains(b.center_x(), b.center_y())).unwrap();
            assert!(capsule.x <= b.x && capsule.right() >= b.right());
            for (n, one) in with.cells.iter().enumerate() {
                for other in &with.cells[n + 1..] {
                    assert!(one.rect.right() <= other.rect.x + 0.5 || other.rect.right() <= one.rect.x + 0.5, "{:?} over {:?}", one.hit, other.hit);
                }
            }
        }
    }

    fn standard() -> Vec<BarItem> {
        Toolbar::standard(&Window::default()).spread(&["a", "b"]).items().to_vec()
    }

    #[test]
    fn neighbours_share_a_capsule_and_a_space_parts_them() {
        for s in [1.0, 1.25, 1.5, 2.0] {
            let of = |items: &[BarItem]| placed(items, &room(1600.0, s));
            let whole = of(&[Field, Share, NewTab, Overview]);
            assert_eq!(whole.capsules.len(), 1);
            assert_eq!(whole.capsules[0].width, (36.0 * s).round() * 3.0 + (3.0 * s).round() * 2.0);
            let parted = of(&[Field, Share, Space, NewTab, Overview]);
            assert_eq!(parted.capsules.len(), 2);
            assert_eq!(parted.capsules[0].width, (36.0 * s).round(), "one alone is a circle");
            assert!((parted.capsules[1].x - parted.capsules[0].right() - 9.0 * s).abs() <= 1.0);
            let far = of(&[Field, Share, FlexibleSpace, NewTab, Overview]);
            assert!((far.capsules[1].right() - (1600.0 - EDGE) * s).abs() <= 1.0, "to the end");
            // Back and Forward's, and the field, are their own whatever is beside them.
            let mixed = of(&[Home, BackForward, Share, Field, NewTab]);
            assert_eq!(mixed.capsules.len(), 3);
            assert!((mixed.nav.width - NAV_W * s).abs() <= 1.0);
        }
    }

    #[test]
    fn nothing_lies_over_anything_whatever_the_toolbar_has() {
        let all: Vec<BarItem> = Toolbar::with(&Window::default(), Asked { home: true, privacy: true, favorites: true, buttons: &BarButton::ALL }).spread(&["a", "b"]).items().to_vec();
        let mut odd = all.clone();
        odd.reverse();
        let spaced: Vec<BarItem> = all.iter().flat_map(|item| [Space, *item, FlexibleSpace]).collect();
        for items in [standard(), all, odd, spaced, vec![Field], vec![Overview, Field]] {
            for s in [1.0, 1.5, 2.0] {
                for tabs in [false, true] {
                    for width in (560..2400).step_by(61) {
                        let room = Room { tabs, from: 250.0 * s, picker: Some((107.0 * s, 36.0 * s)), ..room(width as f32, s) };
                        let l = placed(&items, &room);
                        let tells = format!("{width} {s} {tabs} {items:?}");
                        let mut shells: Vec<RectF> = l.capsules.iter().copied().chain([l.nav, l.field]).chain(l.picker).chain(l.more).filter(|r| r.width > 0.0).collect();
                        shells.sort_by(|a, b| a.x.total_cmp(&b.x));
                        for pair in shells.windows(2) {
                            assert!(pair[0].right() + 3.0 * s <= pair[1].x, "{tells}: {pair:?}");
                        }
                        assert!(shells[0].x >= room.from - 1.0 && shells.last().unwrap().right() <= room.end + 1.0, "{tells}: {shells:?}");
                        assert!(l.field.width >= FIELD_FLOOR * s - 1.0, "{tells}: {:?}", l.field);
                        for cell in l.cells.iter().filter(|cell| !matches!(cell.hit, Hit::Back | Hit::Forward)) {
                            assert!(l.capsules.iter().any(|c| c.x <= cell.rect.x && cell.rect.right() <= c.right() + 0.5), "{tells}: {cell:?}");
                        }
                        // What is not seen is under the »: nothing is lost.
                        let buttons: usize = items.iter().map(|item| match item {
                            BackForward | Button(BarButton::Zoom) => 2,
                            Field | Space | FlexibleSpace | Sidebar => 0,
                            _ => 1,
                        }).sum();
                        assert_eq!(l.cells.len() + usize::from(l.picker.is_some()) + l.hidden.len(), buttons, "{tells}");
                        assert_eq!(l.more.is_some(), !l.hidden.is_empty(), "{tells}");
                        for pair in l.items.windows(2) {
                            assert!(pair[0].0 < pair[1].0 && pair[0].1.x <= pair[1].1.x + 0.5, "{tells}: {pair:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn without_the_arrows_what_is_by_them_moves_over_and_the_tabs_have_the_room() {
        for s in [1.0, 1.5, 2.0] {
            let room = Room { tabs: true, ..room(1400.0, s) };
            let of = |items: &[BarItem]| {
                let with = placed(items, &room);
                let mut l = with.clone();
                l.without_nav(room.from - GAP * s);
                assert!(l.nav.width == 0.0 && l.cell(Hit::Back).is_none() && l.items.len() + 1 == with.items.len());
                for cell in &l.cells {
                    assert!(l.capsules.iter().any(|c| c.x <= cell.rect.x && cell.rect.right() <= c.right() + 0.5), "{cell:?}");
                }
                (with, l)
            };
            let (with, l) = of(&[BackForward, Privacy, Field, NewTab]);
            assert!((l.cell(Hit::Privacy).unwrap().x - with.nav.x).abs() <= 1.0, "where the arrows were");
            assert!((l.field.right() - with.field.right()).abs() <= 0.5 && l.cell(Hit::NewTab) == with.cell(Hit::NewTab));
            assert!((l.field.x - l.cell(Hit::Privacy).unwrap().right() - (with.field.x - with.cell(Hit::Privacy).unwrap().right())).abs() <= 0.5);
            // After the tabs, it is their end that moves.
            let (with, l) = of(&[Field, Share, BackForward, NewTab]);
            assert!(l.field.x == with.field.x && l.field.width > with.field.width && l.cell(Hit::NewTab) == with.cell(Hit::NewTab));
            assert!((l.cell(Hit::Share).unwrap().right() - with.nav.right()).abs() <= 1.0);
        }
    }

    #[test]
    fn the_last_of_the_least_wanted_goes_first() {
        let items = standard();
        let mut went: Vec<Hit> = Vec::new();
        for width in (560..1300).rev() {
            for hit in placed(&items, &room(width as f32, 1.0)).hidden {
                if !went.contains(&hit) {
                    went.push(hit);
                }
            }
        }
        // The "»" takes the room of the first of them: two go at once.
        let order = [Hit::Share, Hit::Overview, Hit::Home, Hit::Extension("b"), Hit::Extension("a"), Hit::Privacy];
        assert_eq!(went, order, "Back, Forward and New Tab stay to the end");
        let zoom = [Field, Button(BarButton::Zoom)];
        for width in 400..700 {
            assert_ne!(placed(&zoom, &room(width as f32, 1.0)).hidden.len(), 1, "a pair goes whole or not at all");
        }
    }

    #[test]
    fn the_field_is_in_the_middle_and_the_spaces_share_what_is_left() {
        let l = placed(&standard(), &room(1600.0, 1.0));
        assert_eq!((l.field.x, l.field.width), (480.0, 640.0));
        let shield = l.cell(Hit::Privacy).unwrap();
        assert_eq!(shield.right() + 72.0 + 9.0, l.field.x, "right before the field, past the space");
        assert_eq!(l.cell(Hit::Home).unwrap().x, l.field.right() + 9.0);
        // Two that stretch have as much each.
        let l = placed(&[BackForward, FlexibleSpace, Share, FlexibleSpace, Field], &room(1600.0, 1.0));
        let share = l.cell(Hit::Share).unwrap();
        assert!(((share.x - l.nav.right()) - (l.field.x - share.right())).abs() <= 1.0, "{share:?} {:?} {:?}", l.nav, l.field);
        // With none they stand at the start, and right after the field.
        let l = placed(&[BackForward, Share, Field, NewTab], &room(1600.0, 1.0));
        assert_eq!(l.cell(Hit::Share).unwrap().x, l.nav.right() + 9.0);
        assert_eq!(l.cell(Hit::NewTab).unwrap().x, l.field.right() + 9.0);
    }

    #[test]
    fn on_their_way_the_glass_goes_with_the_buttons_and_ends_where_they_do() {
        let room = room(1600.0, 1.0);
        let was = placed(&standard(), &room);
        let to = placed(&[BackForward, Overview, Extension("b"), FlexibleSpace, Privacy, Extension("a"), Field, Home, FlexibleSpace, Share, NewTab], &room);
        for far in [0.0, 0.4, 1.0] {
            let mut now = to.clone();
            now.come_from(&was, far);
            for (capsule, &(first, past)) in now.capsules.iter().zip(&now.runs) {
                assert!(now.cells[first..past].iter().all(|cell| cell.rect.x >= capsule.x && cell.rect.right() <= capsule.right()), "{far}: {capsule:?}");
            }
            let (from, end) = (was.cell(Hit::Overview).unwrap(), to.cell(Hit::Overview).unwrap());
            assert!((now.cell(Hit::Overview).unwrap().x - (from.x + (end.x - from.x) * far)).abs() <= 1.0);
        }
        let mut now = to.clone();
        now.come_from(&was, 1.0);
        assert_eq!((now.capsules, now.cells, now.field), (to.capsules, to.cells, to.field));
    }
}
