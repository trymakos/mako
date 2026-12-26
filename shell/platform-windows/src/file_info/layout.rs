//! Where everything in the window goes. The sizes are in DIPs; what they come to on this display is
//! in pixels.
//!
//! At the top is what the window is about, with its picture, and at the bottom the tabs. Between
//! them is the page of one tab, in cards.

use finder_core::TagColor;
use mako_ui::{FontFace, RectF, TextEngine};
use shell_core::i18n::{fill, finder_strings};

use super::facts::{Fact, Info, Tile};
use super::permissions::Rule;

pub(super) const WIDTH: f32 = 400.0;
/// The least it can be made, which has room for every tab.
pub(super) const NARROW: f32 = 340.0;
pub(super) const CORNER: f32 = 26.0;
/// The band the Marbles are in.
pub(super) const BAR: f32 = 48.0;
/// The picture, and the name over its end.
pub(super) const HERO: f32 = 250.0;
/// An icon, where there is no picture.
pub(super) const ICON: f32 = 128.0;
/// The tabs, and how far they are from the window's edges.
pub(super) const TABS: f32 = 62.0;
pub(super) const TABS_AWAY: f32 = 14.0;
/// Between the end of a page and the tabs.
const OVER_TABS: f32 = 22.0;
/// Between the tabs' edge and the one that is chosen.
const TABS_INSIDE: f32 = 5.0;

/// From the window's sides to the cards, from one to the next, and from their sides to what they
/// say.
pub(super) const SIDE: f32 = 16.0;
const GAP: f32 = 10.0;
pub(super) const PAD: f32 = 15.0;
/// The corner of a card.
pub(super) const CARD: f32 = 18.0;

pub(super) const NAME: f32 = 23.0;
pub(super) const VALUE: f32 = 19.0;
pub(super) const BODY: f32 = 14.0;
pub(super) const NOTE: f32 = 13.0;
pub(super) const LABEL: f32 = 12.5;

/// From a line of a text that takes several to the next.
pub(super) const LINE: f32 = 19.0;
/// Something told in one row of a card, and the icon of one.
pub(super) const ROW: f32 = 44.0;
pub(super) const SIGN: f32 = 30.0;
/// A tag, and what is around the one that is on.
pub(super) const TAG: f32 = 30.0;
/// A folder of the place it is in, and what is between two of them.
const FOLDER: f32 = 26.0;
pub(super) const FOLDER_PAD: f32 = 7.0;
pub(super) const ARROW: f32 = 14.0;
/// The most lines of something told among the details.
const MOST_LINES: usize = 4;
/// The most programs that are told, and the rest is for Windows' own list.
pub(super) const MOST_PROGRAMS: usize = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    General,
    Details,
    Programs,
    Access,
}

impl Tab {
    pub(super) const ALL: [Self; 4] = [Self::General, Self::Details, Self::Programs, Self::Access];

    pub(super) fn title(self) -> &'static str {
        let t = finder_strings();
        match self {
            Self::General => t.info_general,
            Self::Details => t.info_details,
            Self::Programs => t.info_open_with,
            Self::Access => t.info_access,
        }
    }

    /// What it goes by where it is kept.
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Details => "details",
            Self::Programs => "programs",
            Self::Access => "access",
        }
    }

    /// Those that have something to say of what the window is about.
    pub(super) fn of(info: &Info) -> Vec<Self> {
        Self::ALL.into_iter().filter(|tab| *tab != Self::Programs || info.one_kind()).collect()
    }
}

/// What a press or a key is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Deed {
    Tab(Tab),
    Icon,
    Name,
    /// One of the folders it is in, from the disk on.
    Folder(usize),
    Tag(TagColor),
    Comments,
    Lock,
    Hide,
    /// One of the programs that open it.
    Program(usize),
    OtherProgram,
    Always,
    /// What someone may do with it.
    Person(usize),
    Add,
    Rights,
}

impl Deed {
    /// Whether text is written there.
    pub(super) fn is_field(self) -> bool {
        matches!(self, Self::Name | Self::Comments)
    }

    /// Whether the two are choices of one kind: Tab stops at one of them, and the arrows go from it
    /// to the others.
    pub(super) fn is_kin(self, other: Self) -> bool {
        let kind = |deed: Self| match deed {
            Self::Tab(_) => 1,
            Self::Folder(_) => 2,
            Self::Tag(_) => 3,
            Self::Program(_) | Self::OtherProgram => 4,
            Self::Person(_) => 5,
            _ => 0,
        };
        kind(self) != 0 && kind(self) == kind(other)
    }
}

/// A line of a text that takes several, and how many characters come before it.
pub(super) type Line = (usize, String);

#[derive(Debug, Clone, PartialEq)]
pub(super) enum What {
    /// The pane under what comes after it.
    Card,
    Tile(Tile),
    /// What is told of a disk's room, and how much of it is used, 0 to 1.
    Space(String, f32),
    /// Each folder's name where it goes.
    Place(Vec<(String, RectF)>),
    Tags(Vec<(TagColor, RectF)>),
    /// Something told beside its name, or under it in several lines.
    Fact(&'static str, Vec<String>),
    /// What a card says while what it tells is being read.
    Getting,
    Comments(Vec<Line>),
    Flag(Deed, &'static str, Option<bool>),
    Program(usize),
    OtherProgram,
    Always(String),
    /// What the person themself may do, or that nobody can tell.
    Mine,
    Person(usize),
    Add,
    /// A line between two rows.
    Rule,
    /// What went wrong.
    Trouble(Vec<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Item {
    pub(super) what: What,
    pub(super) rect: RectF,
}

/// One tab's page. Places in it are from its top.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Page {
    pub(super) items: Vec<Item>,
    pub(super) deeds: Vec<(Deed, RectF)>,
    /// What can be copied, whole, and where it is told.
    pub(super) texts: Vec<(RectF, String)>,
    pub(super) height: f32,
}

/// What of the window is not of the file: what is being written, what went wrong.
pub(super) struct Shown<'a> {
    pub(super) comment: &'a str,
    pub(super) rules: &'a [Rule],
    /// Whether who may do what was read by now.
    pub(super) knows_access: bool,
    pub(super) trouble: Option<&'a String>,
}

/// DIPs in whole pixels.
pub(super) fn whole(dip: f32, s: f32) -> f32 {
    (dip * s).round()
}

/// The size of a text, which the engine takes by the half.
pub(super) fn letters(dip: f32, s: f32) -> f32 {
    (dip * s * 2.0).round() * 0.5
}

/// `value` in lines no wider than `room`, broken at spaces and after what parts a place or an
/// address, or in a word too long. No character is lost, so that a place in the text is a place in
/// its line.
pub(super) fn wrap(text: &mut TextEngine, value: &str, room: f32, px: f32) -> Vec<Line> {
    let mut lines: Vec<Line> = vec![(0, String::new())];
    let mut count = 0;
    for piece in value.split_inclusive([' ', '\\', '/', '\n']) {
        let line = &mut lines.last_mut().expect("there is always a line").1;
        let end = piece.trim_end_matches(['\n', ' ']);
        if text.measure_width(&format!("{line}{end}"), FontFace::Regular, px) <= room {
            line.push_str(piece.trim_end_matches('\n'));
            count += piece.chars().count();
        } else {
            if !line.is_empty() {
                lines.push((count, String::new()));
            }
            for letter in piece.chars().filter(|letter| *letter != '\n') {
                let line = &mut lines.last_mut().expect("there is always a line").1;
                line.push(letter);
                if letter != ' ' && text.measure_width(line, FontFace::Regular, px) > room && line.chars().count() > 1 {
                    line.pop();
                    lines.push((count, letter.to_string()));
                }
                count += 1;
            }
            count += usize::from(piece.ends_with('\n'));
        }
        if piece.ends_with('\n') {
            lines.push((count, String::new()));
        }
    }
    lines
}

/// The icon at the top, from the top of what the window says.
pub(super) fn icon_rect(width: f32, s: f32) -> RectF {
    let side = whole(ICON, s);
    RectF::new(((width - side) * 0.5).round(), (HERO * 0.46 * s - side * 0.5).round(), side, side)
}

/// Where the name is written. Its letters stand [`FOLDER_PAD`] from its side, in line with the
/// cards' own.
pub(super) fn name_rect(width: f32, s: f32) -> RectF {
    let (x, height) = (whole(SIDE + 6.0 - FOLDER_PAD, s), whole(32.0, s));
    RectF::new(x, whole(HERO - 56.0, s), width - x * 2.0, height)
}

/// The tabs' own pane and each of them in it, in a window of this size.
pub(super) fn tab_rects(size: (f32, f32), tabs: usize, s: f32) -> (RectF, Vec<RectF>) {
    let (away, inside) = (whole(TABS_AWAY, s), whole(TABS_INSIDE, s));
    let pane = RectF::new(away, size.1 - away - whole(TABS, s), size.0 - away * 2.0, whole(TABS, s));
    let each = (pane.width - inside * 2.0) / tabs.max(1) as f32;
    let tab = |n: usize| RectF::new(pane.x + inside + each * n as f32, pane.y + inside, each, pane.height - inside * 2.0);
    (pane, (0..tabs).map(tab).collect())
}

/// Where a page starts, and how tall the window is with one `page` tall.
pub(super) fn page_top(s: f32) -> f32 {
    whole(HERO, s) + whole(12.0, s)
}

pub(super) fn window_height(page: f32, s: f32) -> f32 {
    page_top(s) + page + under_page(s)
}

/// Where the page is seen whole, in a window of this size: under the Marbles and over the tabs.
pub(super) fn seen_rect((w, h): (f32, f32), s: f32) -> RectF {
    let bar = whole(BAR, s);
    RectF::new(0.0, bar, w, h - bar - under_page(s))
}

pub(super) fn under_page(s: f32) -> f32 {
    whole(OVER_TABS, s) + whole(TABS, s) + whole(TABS_AWAY, s)
}

/// Puts a page together, from its top down.
struct Maker<'a> {
    text: &'a mut TextEngine,
    width: f32,
    s: f32,
    page: Page,
    y: f32,
}

impl Maker<'_> {
    fn add(&mut self, what: What, rect: RectF) {
        self.page.items.push(Item { what, rect });
    }

    fn deed(&mut self, deed: Deed, rect: RectF) {
        self.page.deeds.push((deed, rect));
    }

    /// The whole width of a card, `height` pixels tall, at `y`.
    fn across(&self, height: f32) -> RectF {
        let side = whole(SIDE, self.s);
        RectF::new(side, self.y, self.width - side * 2.0, height)
    }

    /// Two beside each other.
    fn halves(&self, height: f32) -> [RectF; 2] {
        let (all, gap) = (self.across(height), whole(GAP, self.s));
        let half = ((all.width - gap) * 0.5).floor();
        [RectF { width: half, ..all }, RectF::new(all.right() - half, all.y, half, height)]
    }

    /// A card `height` tall: what goes in it comes after it.
    fn card(&mut self, height: f32) -> RectF {
        let rect = self.across(height);
        self.add(What::Card, rect);
        rect
    }

    /// Under a card that ends at `rect`'s end.
    fn under(&mut self, rect: RectF) {
        self.y = rect.bottom() + whole(GAP, self.s);
    }

    fn lines(&mut self, words: &str, room: f32, size: f32) -> Vec<String> {
        let lines = wrap(self.text, words, room, letters(size, self.s));
        lines.into_iter().map(|(_, line)| line.trim_end().to_owned()).collect()
    }

    fn tiles(&mut self, tiles: Vec<Tile>) {
        let height = whole(90.0, self.s);
        for two in tiles.chunks(2) {
            let halves = self.halves(height);
            // One by itself has all the width.
            let places = if two.len() == 2 { halves.to_vec() } else { vec![self.across(height)] };
            for (tile, rect) in two.iter().zip(places) {
                self.add(What::Card, rect);
                self.page.texts.push((rect, tile.whole.clone()));
                self.add(What::Tile(tile.clone()), rect);
            }
            self.under(halves[0]);
        }
    }

    fn place(&mut self, info: &Info) {
        if info.place.is_empty() || info.home().is_none() {
            return;
        }
        let s = self.s;
        let (tall, pad, arrow) = (whole(FOLDER, s), whole(FOLDER_PAD, s), whole(ARROW, s));
        let left = whole(SIDE + PAD, s) - pad;
        let right = self.width - whole(SIDE + PAD, s) + pad;
        let (mut x, mut y) = (left, self.y + whole(33.0, s));
        let mut folders = Vec::new();
        for name in &info.place {
            let wide = self.text.measure_width(name, FontFace::Semibold, letters(BODY, s)).ceil() + pad * 2.0;
            let wide = wide.min(right - left - arrow);
            // What is after it goes along to the next line, so that none starts with an arrow.
            if x > left && x + wide > right - arrow {
                (x, y) = (left, y + tall + whole(2.0, s));
            }
            folders.push((name.clone(), RectF::new(x, y, wide, tall)));
            x += wide + arrow;
        }
        let card = self.card(y + tall + whole(8.0, s) - self.y);
        for (n, (_, rect)) in folders.iter().enumerate() {
            self.deed(Deed::Folder(n), *rect);
        }
        let home = info.home().map(|home| home.to_string_lossy().into_owned()).unwrap_or_default();
        self.page.texts.push((card, home));
        self.add(What::Place(folders), card);
        self.under(card);
    }

    fn tags(&mut self) {
        let s = self.s;
        let card = self.card(whole(82.0, s));
        let (side, pad) = (whole(TAG, s), whole(PAD, s));
        let step = (card.width - pad * 2.0 - side) / (TagColor::ALL.len() - 1) as f32;
        let at = |n: usize| RectF::new((card.x + pad + step * n as f32).round(), card.y + whole(38.0, s), side, side);
        let tags: Vec<_> = TagColor::ALL.into_iter().enumerate().map(|(n, tag)| (tag, at(n))).collect();
        for (tag, rect) in &tags {
            self.deed(Deed::Tag(*tag), *rect);
        }
        self.add(What::Tags(tags), card);
        self.under(card);
    }

    fn general(&mut self, info: &Info) {
        if let Some((told, used)) = info.space() {
            let card = self.card(whole(92.0, self.s));
            self.page.texts.push((card, told.clone()));
            self.add(What::Space(told, used), card);
            self.under(card);
        }
        self.tiles(info.tiles());
        self.place(info);
        if info.disk.is_none() {
            self.tags();
        }
    }

    /// Rows in one card, with a line between each two. `row` puts one at a rectangle as wide as the
    /// card, and says how tall it is.
    fn rows<T>(&mut self, rows: impl IntoIterator<Item = T>, mut row: impl FnMut(&mut Self, T, RectF) -> f32) {
        let s = self.s;
        // The card is made once it is known how tall it is, and goes under them.
        let (first, top) = (self.page.items.len(), self.y);
        self.y += whole(4.0, s);
        let start = self.y;
        for one in rows {
            if self.y > start {
                let line = self.across(s.round().max(1.0));
                let pad = whole(PAD, s);
                self.add(What::Rule, RectF { x: line.x + pad, width: line.width - pad * 2.0, ..line });
            }
            let height = row(self, one, self.across(whole(ROW, s)));
            self.y += height;
        }
        if self.y > start {
            let height = self.y + whole(4.0, s) - top;
            self.y = top;
            let card = self.across(height);
            self.page.items.insert(first, Item { what: What::Card, rect: card });
            self.under(card);
        } else {
            self.y = top;
        }
    }

    fn facts(&mut self, facts: Vec<Fact>) {
        self.rows(facts, |maker, (label, value), rect| {
            let s = maker.s;
            let (px, pad) = (letters(BODY, s), whole(PAD, s));
            let name = maker.text.measure_width(label, FontFace::Regular, px);
            let told = maker.text.measure_width(&value, FontFace::Semibold, px);
            let beside = !value.contains('\n') && name + told + 18.0 * s <= rect.width - pad * 2.0;
            let mut lines = if beside {
                vec![value.clone()]
            } else {
                maker.lines(&value, rect.width - pad * 2.0, BODY)
            };
            if lines.len() > MOST_LINES {
                lines.truncate(MOST_LINES);
                let last = lines.last_mut().expect("there are some");
                last.pop();
                last.push('\u{2026}');
            }
            let tall = whole(33.0, s) + whole(LINE, s) * lines.len() as f32 + whole(9.0, s);
            let rect = if beside { rect } else { RectF { height: tall, ..rect } };
            maker.page.texts.push((rect, value));
            maker.add(What::Fact(label, lines), rect);
            rect.height
        });
    }

    fn comments(&mut self, comment: &str) {
        let s = self.s;
        let room = self.across(0.0).width - whole(PAD, s) * 2.0;
        let lines = wrap(self.text, comment, room, letters(BODY, s));
        let tall = whole(LINE, s) * lines.len().max(2) as f32;
        let card = self.card(whole(34.0, s) + tall + whole(12.0, s));
        self.deed(Deed::Comments, card);
        self.add(What::Comments(lines), card);
        self.under(card);
    }

    fn flags(&mut self, info: &Info) {
        if info.disk.is_some() {
            return;
        }
        let t = finder_strings();
        let mut flags = vec![(Deed::Hide, t.info_hidden, info.hidden)];
        if info.entries.iter().all(|entry| !entry.is_dir) {
            flags.insert(0, (Deed::Lock, t.info_locked, info.locked));
        }
        let height = whole(62.0, self.s);
        let places = if flags.len() == 2 { self.halves(height).to_vec() } else { vec![self.across(height)] };
        for ((deed, label, on), rect) in flags.into_iter().zip(places) {
            self.deed(deed, rect);
            self.add(What::Flag(deed, label, on), rect);
        }
        let last = self.across(height);
        self.under(last);
    }

    fn details(&mut self, info: &Info, comment: &str) {
        self.facts(info.details());
        if info.reading {
            self.rows([()], |maker, (), rect| {
                maker.add(What::Getting, rect);
                rect.height
            });
        }
        if info.only().is_some() {
            self.comments(comment);
        }
        self.flags(info);
    }

    fn programs(&mut self, info: &Info) {
        let shown = info.programs_shown();
        self.rows(shown.into_iter().map(Some).chain([None]), |maker, program, rect| {
            let (deed, what) = match program {
                Some(n) => (Deed::Program(n), What::Program(n)),
                None => (Deed::OtherProgram, What::OtherProgram),
            };
            maker.deed(deed, rect);
            maker.add(what, rect);
            rect.height
        });
        let kind = info.entries[0].extension.to_uppercase();
        if !kind.is_empty() && info.programs.iter().any(|name| Some(name) != info.programs.usual()) {
            let button = self.across(whole(44.0, self.s));
            self.deed(Deed::Always, button);
            self.add(What::Always(fill(finder_strings().info_always, &[&kind])), button);
            self.under(button);
        }
    }

    fn access(&mut self, info: &Info, people: usize, known: bool) {
        if !known {
            return self.rows([()], |maker, (), rect| {
                maker.add(What::Getting, rect);
                rect.height
            });
        }
        let mine = self.card(whole(62.0, self.s));
        self.add(What::Mine, mine);
        self.under(mine);
        if info.access.is_none() {
            return;
        }
        self.rows(0..people, |maker, n, rect| {
            maker.add(What::Person(n), rect);
            maker.deed(Deed::Person(n), rect);
            rect.height
        });
        let add = self.card(whole(62.0, self.s));
        let more = whole(34.0, self.s);
        let rights = RectF::new(add.right() - whole(14.0, self.s) - more, add.center_y() - more * 0.5, more, more);
        self.add(What::Add, add);
        self.deed(Deed::Rights, RectF { y: rights.y.round(), ..rights });
        self.deed(Deed::Add, add);
        self.under(add);
    }
}

impl Page {
    pub(super) fn of(tab: Tab, info: &Info, shown: &Shown<'_>, text: &mut TextEngine, width: f32, s: f32) -> Self {
        let mut maker = Maker { text, width, s, page: Self::default(), y: 0.0 };
        if let Some(trouble) = shown.trouble {
            let room = maker.across(0.0).width - whole(PAD, s) * 2.0;
            let lines = maker.lines(trouble, room, BODY);
            let card = maker.card(whole(24.0, s) + whole(LINE, s) * lines.len() as f32);
            maker.add(What::Trouble(lines), card);
            maker.under(card);
        }
        match tab {
            Tab::General => maker.general(info),
            Tab::Details => maker.details(info, shown.comment),
            Tab::Programs => maker.programs(info),
            Tab::Access => maker.access(info, shown.rules.len(), shown.knows_access),
        }
        let height = (maker.y - whole(GAP, s)).max(0.0);
        Self { height, ..maker.page }
    }

    /// Where each row of cards starts, from the top.
    pub(super) fn bands(&self) -> Vec<f32> {
        let starts = |item: &&Item| matches!(item.what, What::Card | What::Flag(..) | What::Always(_) | What::Trouble(_));
        let mut bands: Vec<f32> = self.items.iter().filter(starts).map(|item| item.rect.y).collect();
        bands.sort_unstable_by(f32::total_cmp);
        bands.dedup();
        bands
    }
}
