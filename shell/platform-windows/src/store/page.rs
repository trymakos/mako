//! A page of the store as pieces, each with its place: what is drawn there, and what a click on it
//! does. Everything is in DIPs from the window's corner, as if nothing were scrolled; the numbers
//! are the ones measured on the Mac's App Store.

use std::collections::HashSet;

use mako_ui::geom::RectF;
use mako_ui::text::{FontFace, TextEngine};
use shell_core::i18n::{StoreStrings, fill};
use store_core::{
    App, AppId, Block, Chart, ChartKey, Details, List, PageKind, Price, Shelves, Shop, Source, counted_short, first_line,
    tidy_name,
};

pub(super) const SIDEBAR: f32 = 228.0;
/// Where a page begins and how far from the window's right edge it ends.
const LEFT: f32 = SIDEBAR + 40.0;
const RIGHT: f32 = 57.0;
const GAP: f32 = 20.0;
/// Between two shelves.
const APART: f32 = 36.0;
/// How wide the left half of an open story is.
const STORY_SIDE: f32 = 486.0;
/// No line of a long text is wider: the eye would not find the next one.
const READ: f32 = 760.0;

/// How wide a story's picture is, in a window that wide: at the size the Mac's was measured at, 45%.
pub(super) fn story_side(window: f32) -> f32 {
    (window * 0.45).round().max(STORY_SIDE)
}

/// Which page.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Route {
    /// A row of the sidebar.
    Tab(usize),
    Mine,
    Category(usize),
    Genre(usize),
    /// All of a shelf; with the name of its title.
    List(String, List),
    App(AppId),
    Story(String),
    Search(String),
}

pub(super) const CATEGORIES_TAB: usize = 6;
pub(super) const UPDATES_TAB: usize = 7;
const TABS: [PageKind; 7] = [
    PageKind::Discover,
    PageKind::Free,
    PageKind::Create,
    PageKind::Work,
    PageKind::Play,
    PageKind::Develop,
    PageKind::Categories,
];

/// What a click on a piece does.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Act {
    Go(Route),
    /// An app's button.
    Press(AppId),
    /// The rest of the app's text.
    More,
    Site(String),
    UpdateAll,
    Filter,
    Retry,
}

/// Something a page cannot show before a source tells it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Ask {
    Chart(ChartKey),
    Page(AppId),
    Alike(AppId),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ink {
    First,
    Second,
    Third,
    Accent,
    /// White over a picture, that strong.
    White(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Picture {
    /// One of ours, by its file's name, and what stands in for it when it is not there.
    Ours(String, Option<AppId>),
    Web(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum What {
    /// Only its place and what a click does.
    Area,
    Words { lines: Vec<String>, face: FontFace, size: f32, step: f32, ink: Ink, side: Side },
    Rule,
    /// A box that waits for something, or the ground of a card.
    Card { round: f32 },
    /// A picture goes dark towards its lower edge, for the words on it.
    /// A line of capitals, a little apart from each other.
    Tag { text: String, face: FontFace, size: f32, ink: Ink },
    /// A few letters on a square of that colour.
    Badge(String, u32),
    Picture { of: Picture, round: f32, whole: bool },
    Logo(AppId),
    /// `end`: it grows and shrinks from its right side.
    Button { app: AppId, wide: bool, end: bool },
    /// A button of the page's own, filled with the accent.
    Filled(String),
    /// A pill with an icon and a name.
    Pill { icon: String, name: String },
    Icon { name: String, size: f32, ink: Ink },
    Stars { average: f32, size: f32 },
    /// The five rows of marks.
    Bars([f32; 5]),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Piece {
    pub at: RectF,
    pub what: What,
    pub act: Option<Act>,
    /// The shelf it goes along with.
    pub shelf: Option<usize>,
    pub ask: Option<Ask>,
}

/// A row that goes sideways a page at a time.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shelf {
    pub view: RectF,
    /// How long all of it is.
    pub long: f32,
    pub step: f32,
}

impl Shelf {
    pub(super) fn end(&self) -> f32 {
        (self.long - self.view.width).max(0.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Page {
    pub pieces: Vec<Piece>,
    /// What stays where it is while the rest scrolls.
    pub still: Vec<Piece>,
    pub shelves: Vec<Shelf>,
    pub height: f32,
    /// What the toolbar says once the page is scrolled past `named_from`.
    pub name: String,
    pub named_from: f32,
    /// The app whose icon and button go with that name.
    pub app: Option<AppId>,
    /// Where the scroll bar begins.
    pub track: f32,
}

/// What goes into a page besides its route.
pub(super) struct Inputs<'a> {
    pub shop: &'a Shop,
    pub shelves: &'a Shelves,
    pub words: &'static StoreStrings,
    /// The mark between a number and its decimals.
    pub decimal: &'static str,
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    /// The whole text of the app is shown.
    pub open: bool,
    pub found: Found<'a>,
    /// What nobody answered. An app nobody knows is left out of its shelf.
    pub failed: &'a HashSet<Ask>,
    /// The sources cannot be reached: a page that waits for them says so.
    pub cut_off: bool,
}

/// What a search came to so far.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Found<'a> {
    #[default]
    Waiting,
    Unreachable,
    Apps(&'a [AppId]),
}

pub(super) struct Builder<'a> {
    text: &'a mut TextEngine,
    with: Inputs<'a>,
    page: Page,
    /// The texts named in the shelves' file.
    named: Vec<(&'static str, &'static str)>,
    /// The shelf that pieces are put on.
    on: Option<usize>,
}

struct RowLook {
    rank: Option<usize>,
    /// The last of its column: no line under it.
    last: bool,
    note: Option<String>,
}

pub(super) fn build(route: &Route, text: &mut TextEngine, with: Inputs<'_>) -> Page {
    let named = with.words.entries();
    let mut builder = Builder { text, with, page: Page::default(), named, on: None };
    builder.page.track = 112.0;
    builder.page.named_from = 44.0;
    match route {
        Route::Tab(UPDATES_TAB) => builder.updates(),
        Route::Tab(tab) => builder.tab(*tab),
        Route::Mine => builder.mine(),
        Route::Category(at) => builder.kind(false, *at),
        Route::Genre(at) => builder.kind(true, *at),
        Route::List(title, list) => builder.whole_list(title, list),
        Route::App(id) => builder.app(id),
        Route::Story(name) => builder.story(name),
        Route::Search(words) => builder.search(words),
    }
    let theirs = matches!(route, Route::Tab(0..CATEGORIES_TAB) | Route::Category(_) | Route::Genre(_) | Route::List(..));
    let theirs = theirs || matches!(route, Route::App(id) if builder.with.shop.app(id).is_none());
    let asks: Vec<&Ask> = builder.page.pieces.iter().filter_map(|piece| piece.ask.as_ref()).collect();
    let nobody = !asks.is_empty() && (builder.with.cut_off || asks.iter().all(|ask| builder.with.failed.contains(ask)));
    if theirs && nobody {
        let words = builder.with.words;
        builder.page = Page { track: 112.0, named_from: f32::MAX, ..Page::default() };
        builder.nothing(words.unreachable, words.unreachable_hint, true);
    }
    builder.page
}

/// What the toolbar and the menus call a page.
pub(super) fn title(route: &Route, words: &StoreStrings, shop: &Shop) -> String {
    let said = |name: &str| words.entries().into_iter().find(|(one, _)| *one == name).map_or("", |(_, text)| text);
    match route {
        Route::Tab(tab) => words.tabs[*tab].to_string(),
        Route::Mine => words.mine.to_string(),
        Route::Category(at) => words.categories[*at].to_string(),
        Route::Genre(at) => words.genres[*at].to_string(),
        Route::List(title, _) => said(title).to_string(),
        Route::App(id) => shop.app(id).map(|app| tidy_name(&app.name).to_string()).unwrap_or_default(),
        Route::Story(name) => {
            let name = format!("story_{name}");
            words.entries().into_iter().filter(|(one, _)| *one == name).nth(1).map_or("", |(_, text)| text).to_string()
        }
        Route::Search(asked) => fill(words.results_for, &[asked]),
    }
}

impl Builder<'_> {
    // ---- Small things ------------------------------------------------------------------------

    /// How wide a page's content is.
    fn wide(&self) -> f32 {
        (self.with.width - LEFT - RIGHT).max(320.0)
    }

    /// How many cards of at least `least` go side by side, and how wide each is.
    fn columns(&self, least: f32) -> (usize, f32) {
        let wide = self.wide();
        let many = (((wide + GAP) / (least + GAP)).floor() as usize).max(1);
        // Whole: a picture is as wide as its card everywhere.
        (many, ((wide - GAP * (many - 1) as f32) / many as f32).floor())
    }

    /// Cards and shelves: two at the smallest window, three from 1366.
    fn cards(&self) -> (usize, f32) {
        let (many, wide) = self.columns(320.0);
        if many < 2 { (2, ((self.wide() - GAP) / 2.0).floor()) } else { (many, wide) }
    }

    /// The texts of that name: one, or those of a list.
    fn said(&self, name: &str) -> Vec<&'static str> {
        self.named.iter().filter(|(one, _)| *one == name).map(|(_, text)| *text).collect()
    }

    fn put(&mut self, at: RectF, what: What) -> &mut Piece {
        self.page.pieces.push(Piece { at, what, act: None, shelf: self.on, ask: None });
        self.page.pieces.last_mut().expect("just put")
    }

    fn area(&mut self, at: RectF, act: Act) -> &mut Piece {
        let piece = self.put(at, What::Area);
        piece.act = Some(act);
        piece
    }

    fn measure(&mut self, text: &str, face: FontFace, size: f32) -> f32 {
        self.text.measure_width(text, face, size * self.with.scale) / self.with.scale
    }

    /// `text` in lines no wider than `wide`, `most` of them; and whether all of it is there.
    fn lines(&mut self, text: &str, face: FontFace, size: f32, wide: f32, most: usize) -> (Vec<String>, bool) {
        let mut lines: Vec<String> = Vec::new();
        for paragraph in text.lines() {
            let mut line = String::new();
            for word in paragraph.trim().split([' ', '\t']).filter(|word| !word.is_empty()) {
                let joined = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
                if self.measure(&joined, face, size) <= wide {
                    line = joined;
                    continue;
                }
                if !line.is_empty() {
                    lines.push(std::mem::replace(&mut line, word.to_string()));
                } else {
                    line = word.to_string();
                }
                // A word wider than the column (an address) goes on in the next line.
                while line.chars().count() > 1 && self.measure(&line, face, size) > wide {
                    let mut keep = String::new();
                    let mut rest = line.chars();
                    for ch in line.chars() {
                        keep.push(ch);
                        if self.measure(&keep, face, size) > wide && keep.chars().count() > 1 {
                            keep.pop();
                            break;
                        }
                        rest.next();
                    }
                    let left = rest.as_str().to_string();
                    lines.push(keep);
                    line = left;
                }
                if lines.len() > most {
                    break;
                }
            }
            lines.push(line);
            if lines.len() > most {
                break;
            }
        }
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        let whole = lines.len() <= most;
        if !whole {
            let rest = lines.split_off(most);
            if let (Some(last), Some(next)) = (lines.last_mut(), rest.first()) {
                let joined = format!("{last} {next}…");
                *last = self.text.ellipsize(&joined, face, size * self.with.scale, wide * self.with.scale);
            }
        }
        (lines, whole)
    }

    #[allow(clippy::too_many_arguments)]
    fn say(&mut self, text: impl Into<String>, at: RectF, face: FontFace, size: f32, ink: Ink, side: Side) -> &mut Piece {
        let step = at.height;
        self.put(at, What::Words { lines: vec![text.into()], face, size, step, ink, side })
    }

    /// Several lines from `at.y` on. Returns how high they are.
    #[allow(clippy::too_many_arguments)]
    fn tell(&mut self, text: &str, at: (f32, f32, f32), face: FontFace, size: f32, step: f32, ink: Ink, most: usize) -> f32 {
        let (x, y, wide) = at;
        let (lines, _) = self.lines(text, face, size, wide, most);
        let high = lines.len() as f32 * step;
        if high > 0.0 {
            // A little wider than its lines, which were measured to fit exactly.
            let at = RectF::new(x, y, wide + 1.0, high);
            self.put(at, What::Words { lines, face, size, step, ink, side: Side::Left });
        }
        high
    }

    fn tag(&mut self, text: &str, at: RectF, face: FontFace, size: f32, ink: Ink) {
        self.put(at, What::Tag { text: text.to_uppercase(), face, size, ink });
    }

    fn rule(&mut self, x: f32, y: f32, wide: f32) {
        self.put(RectF::new(x, y, wide, 1.0), What::Rule);
    }

    fn big_title(&mut self, text: &str) {
        self.page.name = text.to_string();
        let at = RectF::new(LEFT + 2.0, 59.0, self.wide() - 2.0, 42.0);
        self.say(text, at, FontFace::Bold, 32.5, Ink::First, Side::Left);
    }

    /// The line over a shelf, its title and its "See All". Returns where the shelf begins.
    fn header(&mut self, y: f32, title: &str, all: Option<Act>) -> f32 {
        let wide = self.wide();
        self.rule(LEFT, y, wide);
        let see = self.with.words.see_all;
        let link = self.measure(see, FontFace::Regular, 15.0);
        let at = RectF::new(LEFT + 2.0, y + 1.0, wide - link - 24.0, 53.0);
        self.say(title, at, FontFace::Semibold, 21.0, Ink::First, Side::Left);
        if let Some(act) = all {
            let at = RectF::new(LEFT + wide - 4.0 - link, y + 13.0, link + 1.0, 28.0);
            self.say(see, at, FontFace::Regular, 15.0, Ink::Accent, Side::Left).act = Some(act);
        }
        y + 54.0
    }

    /// Begins a shelf: what is put until [`shut`](Self::shut) goes sideways with it.
    fn open(&mut self, y: f32, high: f32, step: f32) {
        self.on = Some(self.page.shelves.len());
        self.page.shelves.push(Shelf { view: RectF::new(LEFT, y, self.wide(), high), long: 0.0, step });
    }

    fn shut(&mut self, long: f32) {
        if let Some(shelf) = self.on.take().and_then(|at| self.page.shelves.get_mut(at)) {
            shelf.long = long;
        }
    }

    fn list(&self, list: &List) -> (Vec<AppId>, Option<Ask>) {
        match list {
            List::Of(apps) => {
                let there = |id: &&AppId| {
                    self.with.shop.app(id).is_some() || !self.with.failed.contains(&Ask::Page((*id).clone()))
                };
                (apps.iter().filter(there).cloned().collect(), None)
            }
            List::Live(key) => match self.with.shop.chart(key) {
                Some(apps) => (apps.to_vec(), None),
                None => (Vec::new(), Some(Ask::Chart(*key))),
            },
        }
    }

    // ---- Apps --------------------------------------------------------------------------------

    /// How wide an app's button is.
    fn button_width(&mut self, id: &AppId, wide: bool) -> f32 {
        let (size, face, least) = if wide { (15.0, FontFace::Semibold, 70.0) } else { (13.0, FontFace::Bold, 66.0) };
        let label = super::label(&self.with.shop.button(id), self.with.words);
        (self.measure(&label, face, size) + 26.0).max(least).ceil()
    }

    /// An app in a shelf: 64 high.
    fn row(&mut self, id: &AppId, x: f32, y: f32, wide: f32, look: RowLook) {
        let Some(app) = self.with.shop.app(id).cloned() else {
            return self.empty_row(x, y, wide, look.last, Some(Ask::Page(id.clone())));
        };
        self.area(RectF::new(x, y, wide, 64.0), Act::Go(Route::App(id.clone())));
        self.put(RectF::new(x + 6.0, y + 5.0, 52.0, 52.0), What::Logo(id.clone()));
        let mut from = x + 74.0;
        if let Some(rank) = look.rank {
            let at = RectF::new(from, y + 20.0, 24.0, 20.0);
            self.say(rank.to_string(), at, FontFace::Semibold, 15.0, Ink::First, Side::Left);
            from += 24.0;
        }
        let button = self.button_width(id, false);
        let room = x + wide - button - 15.0 - from;
        let caption = look.note.unwrap_or_else(|| if app.kind.is_empty() { app.maker.clone() } else { app.kind.clone() });
        let (name, _) = self.lines(tidy_name(&app.name), FontFace::Medium, 15.0, room, 2);
        let below = if caption.is_empty() { 0.0 } else { 19.0 };
        let high = name.len() as f32 * 19.0;
        let top = y + ((64.0 - high - below) / 2.0).round();
        self.put(
            RectF::new(from, top, room + 1.0, high),
            What::Words { lines: name, face: FontFace::Medium, size: 15.0, step: 19.0, ink: Ink::First, side: Side::Left },
        );
        if below > 0.0 {
            let at = RectF::new(from, top + high, room, below);
            self.say(caption, at, FontFace::Regular, 12.0, Ink::Second, Side::Left);
        }
        let at = RectF::new(x + wide - 1.0 - button, y + 18.0, button, 26.0);
        self.put(at, What::Button { app: id.clone(), wide: false, end: true }).act = Some(Act::Press(id.clone()));
        if !look.last {
            self.rule(from, y + 72.0, x + wide - from);
        }
    }

    /// The place of an app that nobody told of yet.
    fn empty_row(&mut self, x: f32, y: f32, wide: f32, last: bool, ask: Option<Ask>) {
        self.put(RectF::new(x + 6.0, y + 5.0, 52.0, 52.0), What::Card { round: 12.0 }).ask = ask;
        self.put(RectF::new(x + 74.0, y + 17.0, wide * 0.36, 11.0), What::Card { round: 4.0 });
        self.put(RectF::new(x + 74.0, y + 37.0, wide * 0.22, 9.0), What::Card { round: 4.0 });
        if !last {
            self.rule(x + 74.0, y + 72.0, wide - 74.0);
        }
    }

    /// A shelf of apps in columns of `rows`. Returns where it ends.
    fn apps(&mut self, y: f32, list: &List, rows: usize, ranked: bool) -> f32 {
        let (apps, ask) = self.list(list);
        let (many, wide) = self.cards();
        let rows = rows.max(1);
        let high = rows as f32 * 84.0 - 20.0;
        self.open(y, high, (wide + GAP) * many as f32);
        let count = if ask.is_some() { rows * many } else { apps.len().min(rows * many * 5) };
        for at in 0..count {
            let (x, y) = (LEFT + (at / rows) as f32 * (wide + GAP), y + (at % rows) as f32 * 84.0);
            let last = at % rows == rows - 1 || at + 1 == count;
            match apps.get(at) {
                Some(id) => {
                    let look = RowLook { rank: ranked.then_some(at + 1), last, note: None };
                    self.row(id, x, y, wide, look);
                }
                None => self.empty_row(x, y, wide, last, ask.clone().filter(|_| at == 0)),
            }
        }
        self.shut(count.div_ceil(rows) as f32 * (wide + GAP) - GAP);
        y + high
    }

    /// An app as "See All" has it, 115 high.
    fn tall_row(&mut self, id: &AppId, x: f32, y: f32, wide: f32) {
        let Some(app) = self.with.shop.app(id).cloned() else {
            self.put(RectF::new(x + 8.0, y + 9.0, 84.0, 84.0), What::Card { round: 19.0 }).ask = Some(Ask::Page(id.clone()));
            self.put(RectF::new(x + 112.0, y + 16.0, wide * 0.4, 12.0), What::Card { round: 4.0 });
            return self.rule(x + 110.0, y + 117.0, wide - 110.0);
        };
        self.area(RectF::new(x, y, wide, 109.0), Act::Go(Route::App(id.clone())));
        self.put(RectF::new(x + 8.0, y + 9.0, 84.0, 84.0), What::Logo(id.clone()));
        let room = wide - 112.0;
        let name = RectF::new(x + 112.0, y + 10.0, room, 20.0);
        self.say(tidy_name(&app.name), name, FontFace::Medium, 15.0, Ink::First, Side::Left);
        let caption = if app.kind.is_empty() { app.maker } else { app.kind };
        self.say(caption, RectF::new(x + 112.0, y + 29.0, room, 20.0), FontFace::Regular, 13.0, Ink::Second, Side::Left);
        let button = self.button_width(id, false);
        let at = RectF::new(x + 111.0, y + 74.0, button, 26.0);
        self.put(at, What::Button { app: id.clone(), wide: false, end: false }).act = Some(Act::Press(id.clone()));
        self.rule(x + 110.0, y + 117.0, wide - 110.0);
    }

    fn tall_rows(&mut self, mut y: f32, apps: &[AppId]) -> f32 {
        let (many, wide) = self.cards();
        for row in apps.chunks(many) {
            for (at, id) in row.iter().enumerate() {
                self.tall_row(id, LEFT + at as f32 * (wide + GAP), y, wide);
            }
            y += 135.0;
        }
        y
    }

    // ---- Stories and features ----------------------------------------------------------------

    fn banners(&mut self, y: f32, stories: &[String]) -> f32 {
        // Side by side where each is still as large as in a small window: the pictures are not cut.
        let (many, wide) = self.columns(660.0);
        let high = (wide * 340.0 / 756.0).round();
        self.open(y, high, (wide + GAP) * many as f32);
        for (at, name) in stories.iter().enumerate() {
            let x = LEFT + at as f32 * (wide + GAP);
            let frame = RectF::new(x, y, wide, high);
            self.put(frame, What::Picture { of: Picture::Ours(name.clone(), None), round: 12.0, whole: false }).act =
                Some(Act::Go(Route::Story(name.clone())));
            self.story_words(name, x + 27.0, y + 46.0, 310.0, (27.0, 27.0, 32.0));
        }
        self.shut(stories.len() as f32 * (wide + GAP) - GAP);
        y + high
    }

    /// A story's small line, its title and what it is about, over a picture.
    fn story_words(&mut self, name: &str, x: f32, y: f32, wide: f32, look: (f32, f32, f32)) {
        let said = self.said(&format!("story_{name}"));
        let [small, title, about, ..] = said[..] else { return };
        self.tag(small, RectF::new(x, y + 1.0, wide, 16.0), FontFace::Semibold, 13.0, Ink::White(0.78));
        // Where the title begins, its size and how far apart its lines are.
        let (from, size, step) = look;
        let high = self.tell(title, (x, y + from, wide), FontFace::Medium, size, step, Ink::White(1.0), 3);
        self.tell(about, (x, y + from + (size * 0.5).round() + high, wide), FontFace::Regular, 13.0, 18.0, Ink::White(0.85), 3);
    }

    fn stories(&mut self, y: f32, stories: &[String]) -> f32 {
        let (many, wide) = self.cards();
        let high = 230.0;
        self.open(y, high, (wide + GAP) * many as f32);
        for (at, name) in stories.iter().enumerate() {
            let x = LEFT + at as f32 * (wide + GAP);
            self.put(RectF::new(x, y, wide, high), What::Card { round: 12.0 }).act = Some(Act::Go(Route::Story(name.clone())));
            let round = RectF::new(x + wide - 185.0, y + 30.0, 170.0, 170.0);
            self.put(round, What::Picture { of: Picture::Ours(name.clone(), None), round: 85.0, whole: false });
            let said = self.said(&format!("story_{name}"));
            if let [small, title, about, ..] = said[..] {
                let room = (wide - 185.0 - 32.0 - 8.0).max(110.0);
                let small = self.lines(&small.to_uppercase(), FontFace::Semibold, 11.0, room, 2).0;
                let mut top = y + 24.0;
                for line in small {
                    self.tag(&line, RectF::new(x + 32.0, top, room + 6.0, 16.0), FontFace::Semibold, 11.0, Ink::Second);
                    top += 16.0;
                }
                top += 1.0 + self.tell(title, (x + 32.0, top + 1.0, room), FontFace::Medium, 23.0, 28.0, Ink::First, 4);
                self.tell(about, (x + 32.0, top + 11.0, room), FontFace::Regular, 13.0, 18.0, Ink::Second, 3);
            }
        }
        self.shut(stories.len() as f32 * (wide + GAP) - GAP);
        y + high
    }

    /// Three lines and a picture that lead to an app: 325 high.
    fn feature(&mut self, x: f32, y: f32, wide: f32, id: &AppId, words: [String; 3], picture: Option<Picture>) {
        let high = 88.0 + (wide * 237.0 / 368.0).round();
        let known = self.with.shop.app(id).is_some();
        let area = self.area(RectF::new(x, y, wide, high), Act::Go(Route::App(id.clone())));
        area.ask = (!known).then(|| Ask::Page(id.clone()));
        let [small, title, about] = words;
        let room = wide - 4.0;
        self.tag(&small, RectF::new(x + 2.0, y + 8.0, room, 16.0), FontFace::Bold, 11.0, Ink::Accent);
        if title.is_empty() {
            self.put(RectF::new(x + 2.0, y + 33.0, wide * 0.44, 13.0), What::Card { round: 4.0 });
        }
        self.say(title, RectF::new(x + 2.0, y + 27.0, room, 26.0), FontFace::Medium, 17.0, Ink::First, Side::Left);
        self.say(about, RectF::new(x + 2.0, y + 54.0, room, 26.0), FontFace::Regular, 17.0, Ink::Second, Side::Left);
        let frame = RectF::new(x, y + 88.0, wide, high - 88.0);
        self.put(frame, What::Card { round: 12.0 });
        if let Some(of) = picture {
            self.put(frame, What::Picture { of, round: 12.0, whole: false });
        }
    }

    fn features(&mut self, y: f32, names: &[String]) -> f32 {
        let (many, wide) = self.cards();
        let high = 88.0 + (wide * 237.0 / 368.0).round();
        self.open(y, high, (wide + GAP) * many as f32);
        // Without those that their source no longer has.
        let names: Vec<_> = names
            .iter()
            .filter_map(|name| Some((name, self.with.shelves.features.get(name)?.clone())))
            .filter(|(_, feature)| {
                self.with.shop.app(&feature.app).is_some() || !self.with.failed.contains(&Ask::Page(feature.app.clone()))
            })
            .collect();
        for (at, (name, feature)) in names.iter().enumerate() {
            let app = self.with.shop.app(&feature.app).map(|app| tidy_name(&app.name).to_string()).unwrap_or_default();
            let said = self.said(&format!("feature_{name}"));
            // Nothing in its place until the app's name has come.
            let whole = |text: &&&str| !app.is_empty() || !text.contains("{0}");
            let line = |at: usize| said.get(at).filter(whole).map(|text| fill(text, &[&app])).unwrap_or_default();
            let words = [line(0), line(1), line(2)];
            let picture = feature.art.clone().map(|art| Picture::Ours(art, Some(feature.app.clone())));
            self.feature(LEFT + at as f32 * (wide + GAP), y, wide, &feature.app, words, picture);
        }
        self.shut(names.len() as f32 * (wide + GAP) - GAP);
        y + high
    }

    /// The first apps of a list, each with the first picture of its own page.
    fn shown(&mut self, y: f32, list: &List, most: usize) -> f32 {
        let (apps, ask) = self.list(list);
        let (many, wide) = self.cards();
        let high = 88.0 + (wide * 237.0 / 368.0).round();
        self.open(y, high, (wide + GAP) * many as f32);
        let count = if ask.is_some() { many } else { apps.len().min(most) };
        for at in 0..count {
            let x = LEFT + at as f32 * (wide + GAP);
            let Some(id) = apps.get(at) else {
                self.put(RectF::new(x, y + 88.0, wide, high - 88.0), What::Card { round: 12.0 }).ask = ask.clone();
                continue;
            };
            let (kind, name, maker) = self
                .with
                .shop
                .app(id)
                .map(|app| (app.kind.clone(), tidy_name(&app.name).to_string(), app.maker.clone()))
                .unwrap_or_default();
            let details = self.with.shop.details(id);
            let shot = details.and_then(|details| details.shots.first().cloned());
            let line = details.map(|details| first_line(&details.text).to_string()).filter(|line| !line.is_empty());
            let missing = details.is_none();
            self.feature(x, y, wide, id, [kind, name, line.unwrap_or(maker)], shot.map(Picture::Web));
            if missing {
                self.put(RectF::new(x, y, 1.0, high), What::Area).ask = Some(Ask::Page(id.clone()));
            }
        }
        self.shut(count as f32 * (wide + GAP) - GAP);
        y + high
    }

    // ---- Pages -------------------------------------------------------------------------------

    fn tab(&mut self, tab: usize) {
        let title = self.with.words.tabs[tab.min(7)];
        let blocks = TABS.get(tab).and_then(|kind| self.with.shelves.pages.get(kind)).cloned().unwrap_or_default();
        let hero = blocks.first() == Some(&Block::Hero);
        let mut y = 108.0;
        if hero {
            self.page.name = title.to_string();
        } else {
            self.big_title(title);
        }
        for (at, block) in blocks.iter().enumerate() {
            y = match block {
                Block::Hero => self.hero(),
                Block::Genres => self.genres(y + APART),
                Block::Banners(stories) => self.banners(y, stories),
                Block::Stories(stories) => self.stories(y + if at == 0 { 0.0 } else { APART }, stories),
                Block::Features { title: None, of } => self.features(y + if at == 0 { 0.0 } else { APART }, of),
                Block::Features { title: Some(title), of } => {
                    let title = self.said(title).first().copied().unwrap_or_default();
                    let from = self.header(y + APART, title, None);
                    self.features(from, of)
                }
                Block::Shown { list } => {
                    let from = if at == 0 { y } else { y + APART };
                    if at > 0 {
                        self.rule(LEFT, from, self.wide());
                    }
                    self.shown(if at == 0 { from } else { from + 20.0 }, list, 6)
                }
                Block::Shelf { title, list, rows, ranked } => {
                    let all = Act::Go(Route::List(title.clone(), list.clone()));
                    let title = self.said(title).first().copied().unwrap_or_default();
                    let from = self.header(y + APART, title, Some(all));
                    self.apps(from, list, *rows, *ranked)
                }
                Block::Categories => self.categories(y),
            };
        }
        self.page.height = y + 40.0;
    }

    fn hero(&mut self) -> f32 {
        let wide = self.wide();
        // As large as it can be with the next shelf still in the window.
        let high = (wide * 425.0 / 756.0).min((self.with.height * 0.62).max(425.0)).round();
        self.page.track = 20.0;
        self.page.named_from = high - 53.0;
        let frame = RectF::new(LEFT, 0.0, wide, high);
        self.put(frame, What::Picture { of: Picture::Ours(super::sources::STAGE.into(), None), round: 12.0, whole: false });
        let words = self.with.words;
        for (at, line) in words.free_hero.iter().enumerate() {
            let at = RectF::new(LEFT, high - 178.0 + at as f32 * 40.0, wide, 40.0);
            self.say(*line, at, FontFace::Bold, 33.0, Ink::White(1.0), Side::Middle);
        }
        let label = self.measure(words.free_hero_button, FontFace::Semibold, 17.0) + 60.0;
        let button = label.clamp(266.0, wide - 40.0);
        let at = RectF::new(LEFT + (wide - button) / 2.0, high - 87.0, button, 37.0);
        self.put(at, What::Filled(words.free_hero_button.to_string())).act = Some(Act::Go(Route::Genre(0)));
        let at = RectF::new(LEFT, high - 32.0, wide, 16.0);
        self.say(words.free_hero_note, at, FontFace::Regular, 11.0, Ink::White(0.7), Side::Middle);
        high
    }

    fn genres(&mut self, y: f32) -> f32 {
        let names = self.with.words.genres;
        self.open(y, 34.0, self.wide() * 0.8);
        let mut x = LEFT;
        for (at, name) in names.iter().enumerate() {
            let wide = (self.measure(name, FontFace::Semibold, 11.5) + 56.0).ceil();
            let what = What::Pill { icon: format!("genre{at}"), name: (*name).to_string() };
            self.put(RectF::new(x, y, wide, 34.0), what).act = Some(Act::Go(Route::Genre(at)));
            x += wide + 8.0;
        }
        self.shut(x - 8.0 - LEFT);
        y + 34.0
    }

    fn categories(&mut self, y: f32) -> f32 {
        // No more side by side than there are cards on the other pages.
        let (many, wide) = self.columns(205.0_f32.max((self.wide() + GAP) / 4.0 - GAP - 1.0));
        let names = self.with.words.categories;
        let mut order: Vec<usize> = (0..names.len()).collect();
        order.sort_by_cached_key(|&at| store_core::fold(names[at]));
        for (place, &at) in order.iter().enumerate() {
            let (x, y) = (LEFT + (place % many) as f32 * (wide + GAP), y + (place / many) as f32 * 48.0);
            self.area(RectF::new(x, y, wide, 34.0), Act::Go(Route::Category(at)));
            self.put(RectF::new(x, y + 2.0, 30.0, 30.0), What::Icon { name: format!("category{at}"), size: 30.0, ink: Ink::First });
            self.say(names[at], RectF::new(x + 48.0, y + 1.0, wide - 48.0, 34.0), FontFace::Medium, 15.0, Ink::First, Side::Left);
            self.rule(x + 46.0, y + 40.0, wide - 46.0);
        }
        y + order.len().div_ceil(many) as f32 * 48.0 - 8.0
    }

    /// A category's page, or a kind of game's: its name is in the toolbar from the start.
    fn kind(&mut self, games: bool, at: usize) {
        let words = self.with.words;
        self.page.name = if games { words.genres[at.min(words.genres.len() - 1)] } else { words.categories[at.min(23)] }.to_string();
        self.page.named_from = -1.0;
        self.page.track = 56.0;
        let key = |chart| List::Live(ChartKey { chart, games, of: Some(at) });
        let (free, paid) = (key(Chart::TopFree), key(Chart::TopPaid));
        let (apps, ask) = self.list(&free);
        if apps.is_empty() && ask.is_none() {
            return self.nothing(words.nothing_found, "", false);
        }
        let mut y = self.shown(52.0, &free, 4);
        for (title, list) in [("shelf_top_here", free), ("shelf_top_paid_here", paid)] {
            let (apps, ask) = self.list(&list);
            if apps.is_empty() && ask.is_none() {
                continue;
            }
            let said = self.said(title).first().copied().unwrap_or_default();
            let from = self.header(y + APART, said, Some(Act::Go(Route::List(title.to_string(), list.clone()))));
            y = self.apps(from, &list, 3, true);
        }
        self.page.height = y + 40.0;
    }

    fn whole_list(&mut self, title: &str, list: &List) {
        let title = self.said(title).first().copied().unwrap_or_default();
        self.big_title(title);
        self.page.pieces[0].at.y += 5.0;
        let (apps, ask) = self.list(list);
        if let Some(ask) = ask {
            let (many, wide) = self.cards();
            for at in 0..many * 4 {
                let (x, y) = (LEFT + (at % many) as f32 * (wide + GAP), 116.0 + (at / many) as f32 * 135.0);
                self.put(RectF::new(x + 8.0, y + 9.0, 84.0, 84.0), What::Card { round: 19.0 }).ask = Some(ask.clone());
                self.put(RectF::new(x + 112.0, y + 16.0, wide * 0.4, 12.0), What::Card { round: 4.0 });
            }
            self.page.height = self.with.height;
            return;
        }
        let end = self.tall_rows(116.0, &apps);
        self.page.height = end + 20.0;
    }

    /// A title and a line in the middle of an empty page.
    fn nothing(&mut self, title: &str, hint: &str, retry: bool) {
        let middle = (self.with.height / 2.0 + 44.0).round();
        let (x, wide) = (SIDEBAR, self.with.width - SIDEBAR);
        self.say(title, RectF::new(x, middle - 21.0, wide, 42.0), FontFace::Bold, 32.5, Ink::First, Side::Middle);
        self.say(hint, RectF::new(x, middle + 35.0, wide, 22.0), FontFace::Regular, 17.0, Ink::Second, Side::Middle);
        if retry {
            let label = self.with.words.retry;
            let button = (self.measure(label, FontFace::Semibold, 15.0) + 36.0).max(96.0).ceil();
            let at = RectF::new(x + (wide - button) / 2.0, middle + 76.0, button, 29.0);
            self.put(at, What::Filled(label.to_string())).act = Some(Act::Retry);
        }
        self.page.height = self.with.height;
    }

    fn updates(&mut self) {
        let words = self.with.words;
        self.big_title(words.tabs[UPDATES_TAB]);
        // An empty page's title is a little lower.
        let apps = self.with.shop.updates();
        if apps.is_empty() {
            if let Some(title) = self.page.pieces.first_mut() {
                title.at.y += 5.0;
            }
            return match self.with.shop.looked() {
                true => self.nothing(words.no_updates, words.no_updates_hint, false),
                false => self.nothing(words.updates_looking, "", false),
            };
        }
        let link = self.measure(words.update_all, FontFace::Regular, 14.0);
        let at = RectF::new(LEFT + self.wide() - 4.0 - link, 66.0, link + 1.0, 28.0);
        self.say(words.update_all, at, FontFace::Regular, 14.0, Ink::Accent, Side::Left).act = Some(Act::UpdateAll);
        self.rule(LEFT, 108.0, self.wide());
        let (many, wide) = self.cards();
        let mut y = 129.0;
        for row in apps.chunks(many) {
            let mut high: f32 = 74.0;
            for (at, id) in row.iter().enumerate() {
                let x = LEFT + at as f32 * (wide + GAP);
                let newer = self.with.shop.here(id).and_then(|here| here.newer.clone()).filter(|newer| !newer.is_empty());
                let note = newer.map(|newer| fill(words.version, &[&newer]));
                self.row(id, x, y, wide, RowLook { rank: None, last: true, note });
                let notes = self.with.shop.details(id).map(|details| details.notes.clone()).filter(|notes| !notes.is_empty());
                if let Some(notes) = notes {
                    let told = self.tell(&notes, (x + 74.0, y + 66.0, wide - 74.0), FontFace::Regular, 12.0, 16.0, Ink::Second, 3);
                    high = high.max(66.0 + told + 10.0);
                } else if self.with.shop.details(id).is_none() {
                    self.put(RectF::new(x, y, 1.0, 64.0), What::Area).ask = Some(Ask::Page(id.clone()));
                }
            }
            for at in 0..row.len() {
                let x = LEFT + at as f32 * (wide + GAP) + 74.0;
                self.rule(x, y + high, wide - 74.0);
            }
            y += high + 20.0;
        }
        self.page.height = y + 20.0;
    }

    fn mine(&mut self) {
        let words = self.with.words;
        self.big_title(words.mine);
        let apps = self.with.shop.mine();
        if apps.is_empty() {
            return match self.with.shop.looked() {
                true => self.nothing(words.mine_none, words.mine_none_hint, false),
                false => self.nothing(words.mine_looking, "", false),
            };
        }
        self.rule(LEFT, 108.0, self.wide());
        let (many, wide) = self.cards();
        let end = apps.len().div_ceil(many);
        for (at, id) in apps.iter().enumerate() {
            let (x, line) = (LEFT + (at % many) as f32 * (wide + GAP), at / many);
            self.row(id, x, 129.0 + line as f32 * 84.0, wide, RowLook { rank: None, last: line + 1 == end, note: None });
        }
        self.page.height = 129.0 + end as f32 * 84.0 + 20.0;
    }

    fn search(&mut self, asked: &str) {
        let words = self.with.words;
        self.big_title(&fill(words.results_for, &[&asked]));
        let link = self.measure(words.filters, FontFace::Regular, 17.0);
        let right = LEFT + self.wide();
        let at = RectF::new(right - 28.0 - link, 66.0, link + 1.0, 28.0);
        self.say(words.filters, at, FontFace::Regular, 17.0, Ink::Accent, Side::Left);
        self.put(RectF::new(right - 23.0, 69.0, 24.0, 24.0), What::Icon { name: "filter".into(), size: 24.0, ink: Ink::Accent });
        self.area(RectF::new(right - 34.0 - link, 64.0, link + 36.0, 32.0), Act::Filter);
        if let Some(title) = self.page.pieces.first_mut() {
            title.at.width -= link + 44.0;
        }
        self.rule(LEFT, 108.0, self.wide());
        let (many, wide) = self.cards();
        let picture = (wide * 206.0 / 368.0).round();
        match self.with.found {
            Found::Unreachable => self.nothing(words.unreachable, words.unreachable_hint, true),
            Found::Apps([]) => self.nothing(words.nothing_found, words.nothing_found_hint, false),
            Found::Waiting => {
                for at in 0..many * 2 {
                    let (x, y) = (LEFT + (at % many) as f32 * (wide + GAP), 153.0 + (at / many) as f32 * (picture + 117.0));
                    self.empty_row(x - 2.0, y - 6.0, wide, true, None);
                    self.put(RectF::new(x, y + 72.0, wide, picture), What::Card { round: 5.0 });
                }
                self.page.height = self.with.height;
            }
            Found::Apps(apps) => {
                for (at, id) in apps.iter().enumerate() {
                    let (x, y) = (LEFT + (at % many) as f32 * (wide + GAP), 153.0 + (at / many) as f32 * (picture + 117.0));
                    self.result(id, x, y, wide, picture);
                }
                self.page.height = 153.0 + apps.len().div_ceil(many) as f32 * (picture + 117.0);
            }
        }
    }

    fn result(&mut self, id: &AppId, x: f32, y: f32, wide: f32, picture: f32) {
        let Some(app) = self.with.shop.app(id).cloned() else { return };
        self.area(RectF::new(x, y, wide, picture + 72.0), Act::Go(Route::App(id.clone())));
        self.put(RectF::new(x + 4.0, y, 50.0, 50.0), What::Logo(id.clone()));
        let button = self.button_width(id, false);
        let room = wide - 74.0 - button - 12.0;
        self.say(tidy_name(&app.name), RectF::new(x + 72.0, y - 5.0, room, 22.0), FontFace::Medium, 17.0, Ink::First, Side::Left);
        let caption = if app.kind.is_empty() { &app.maker } else { &app.kind };
        self.say(caption.clone(), RectF::new(x + 72.0, y + 17.0, room, 18.0), FontFace::Regular, 13.0, Ink::Second, Side::Left);
        let details = self.with.shop.details(id).cloned();
        match details.as_ref().map(|details| details.stars).filter(|stars| stars.count() > 0) {
            Some(stars) => {
                self.put(RectF::new(x + 72.0, y + 38.0, 68.0, 12.0), What::Stars { average: stars.average, size: 12.0 });
                let count = self.short(stars.count());
                self.say(count, RectF::new(x + 148.0, y + 35.0, room - 76.0, 18.0), FontFace::Regular, 12.0, Ink::First, Side::Left);
            }
            None => {
                let words = if id.source == Source::Winget { self.with.words.from_winget } else { "" };
                self.say(words, RectF::new(x + 72.0, y + 35.0, room, 18.0), FontFace::Regular, 12.0, Ink::Second, Side::Left);
            }
        }
        self.put(RectF::new(x + wide - 1.0 - button, y + 12.0, button, 26.0), What::Button { app: id.clone(), wide: false, end: true }).act =
            Some(Act::Press(id.clone()));
        let frame = RectF::new(x, y + 72.0, wide, picture);
        match details {
            None => self.put(frame, What::Card { round: 5.0 }).ask = Some(Ask::Page(id.clone())),
            Some(details) => match details.shots.into_iter().next() {
                Some(shot) => _ = self.put(frame, What::Picture { of: Picture::Web(shot), round: 5.0, whole: true }),
                None => self.without_picture(id, frame),
            },
        }
    }

    /// In place of the pictures that an app does not have: its own icon, on a card.
    fn without_picture(&mut self, id: &AppId, frame: RectF) {
        self.put(frame, What::Card { round: 5.0 });
        let side = (frame.height * 0.46).round();
        let at = RectF::new((frame.center_x() - side / 2.0).round(), (frame.center_y() - side / 2.0).round(), side, side);
        self.put(at, What::Logo(id.clone()));
    }

    fn short(&self, count: u32) -> String {
        counted_short(count, self.with.decimal, self.with.words.thousand, self.with.words.million)
    }

    // ---- An app ------------------------------------------------------------------------------

    fn app(&mut self, id: &AppId) {
        self.page.track = 20.0;
        self.page.named_from = 112.0;
        self.page.app = Some(id.clone());
        let words = self.with.words;
        let details = self.with.shop.details(id).cloned();
        let Some(app) = self.with.shop.app(id).cloned() else {
            self.put(RectF::new(277.0, 71.0, 96.0, 96.0), What::Card { round: 22.0 }).ask = Some(Ask::Page(id.clone()));
            self.put(RectF::new(414.0, 72.0, 260.0, 16.0), What::Card { round: 5.0 });
            self.put(RectF::new(414.0, 98.0, 180.0, 12.0), What::Card { round: 4.0 });
            self.page.height = self.with.height;
            return;
        };
        let name = tidy_name(&app.name).to_string();
        self.page.name.clone_from(&name);
        let wide = self.wide();
        let right = LEFT + wide;
        self.put(RectF::new(277.0, 71.0, 96.0, 96.0), What::Logo(id.clone())).ask = details.is_none().then(|| Ask::Page(id.clone()));
        self.say(name, RectF::new(414.0, 64.0, right - 414.0, 30.0), FontFace::Bold, 24.0, Ink::First, Side::Left);
        let line = if app.maker.is_empty() { app.kind.clone() } else { app.maker.clone() };
        self.say(line, RectF::new(414.0, 94.0, right - 414.0, 22.0), FontFace::Regular, 15.0, Ink::Second, Side::Left);
        let button = self.button_width(id, true);
        self.put(RectF::new(414.0, 145.0, button, 29.0), What::Button { app: id.clone(), wide: true, end: false }).act =
            Some(Act::Press(id.clone()));
        let trial = details.as_ref().is_some_and(|details| details.trial) && matches!(app.price, Price::Costs(_));
        let from = match id.source {
            _ if trial => words.trial,
            Source::Store => words.from_store,
            Source::Winget => words.from_winget,
        };
        let (from, _) = self.lines(from, FontFace::Regular, 10.0, 110.0, 2);
        let high = from.len() as f32 * 12.0;
        self.put(
            RectF::new(424.0 + button, 160.0 - high / 2.0, 112.0, high),
            What::Words { lines: from, face: FontFace::Regular, size: 10.0, step: 12.0, ink: Ink::Second, side: Side::Left },
        );
        self.facts(&app, details.as_ref());
        let details = details.unwrap_or_default();
        let mut y = 319.0;
        if !details.shots.is_empty() {
            y = self.shots(y, &details.shots) + 34.0;
            self.put(RectF::new(LEFT + 1.0, y - 9.0, 18.0, 18.0), What::Icon { name: "laptop".into(), size: 18.0, ink: Ink::Second });
            self.say(words.this_pc, RectF::new(LEFT + 27.0, y - 9.0, 300.0, 18.0), FontFace::Semibold, 13.0, Ink::Second, Side::Left);
            y += 58.0;
        } else {
            y = 303.0;
        }
        if y < 400.0 {
            self.rule(LEFT, y - 20.0, wide);
        }
        y = self.about(y, &app, &details);
        if details.stars.count() > 0 {
            y = self.marks(y + APART, &details);
        }
        if !details.notes.is_empty() {
            let from = self.header(y + APART, words.whats_new, None);
            let room = (wide - 170.0).min(READ);
            let told = self.tell(&details.notes, (LEFT + 2.0, from + 1.0, room), FontFace::Regular, 13.0, 18.0, Ink::First, 14);
            if !details.version.is_empty() {
                let at = RectF::new(right - 160.0, from + 1.0, 158.0, 18.0);
                self.say(fill(words.version, &[&details.version]), at, FontFace::Regular, 13.0, Ink::Second, Side::Right);
            }
            y = from + told.max(18.0);
        }
        y = self.information(y + APART, &app, &details);
        y = self.others(y, id);
        self.page.height = y + 40.0;
    }

    /// The place of an app among the free ones, of its category if that list is known.
    fn rank(&self, app: &App) -> Option<(usize, String)> {
        let words = self.with.words;
        let kind = words.categories.iter().position(|kind| *kind == app.kind);
        let own = kind.map(|kind| (false, Some(kind), app.kind.as_str()));
        let all = [false, true].map(|games| (games, None, words.free));
        own.into_iter().chain(all).find_map(|(games, of, among)| {
            let apps = self.with.shop.chart(&ChartKey { chart: Chart::TopFree, games, of })?;
            Some((apps.iter().position(|id| *id == app.id)? + 1, among.to_string()))
        })
    }

    /// The strip of facts: one every 114, past the edge if there are more.
    fn facts(&mut self, app: &App, details: Option<&Details>) {
        let words = self.with.words;
        let wide = self.wide();
        self.rule(LEFT, 192.0, wide);
        enum Value {
            Said(String),
            Icon(&'static str),
            Badge(String, u32),
        }
        enum Below {
            Said(String),
            Stars(f32),
        }
        let mut facts: Vec<(String, Value, Below)> = Vec::new();
        let none = Details::default();
        let details = details.unwrap_or(&none);
        if details.stars.count() > 0 {
            let average = format!("{:.1}", details.stars.average).replace('.', self.with.decimal);
            let count = fill(words.marks, &[&self.short(details.stars.count())]);
            facts.push((count, Value::Said(average), Below::Stars(details.stars.average)));
        }
        if !details.version.is_empty() {
            facts.push((words.version_word.into(), Value::Said(details.version.clone()), Below::Said(words.latest.into())));
        }
        if app.id.source == Source::Store {
            let (value, below) = match details.age {
                0..=3 => (words.all_ages.chars().take(1).collect(), words.all_ages.to_string()),
                age => (age.to_string(), words.fact_years.to_string()),
            };
            facts.push((words.fact_age.into(), Value::Badge(value, age_colour(details.age)), Below::Said(below)));
        }
        if let Some((place, among)) = self.rank(app) {
            facts.push((words.fact_rank.into(), Value::Said(fill(words.rank, &[&place])), Below::Said(among)));
        }
        if !app.kind.is_empty() {
            facts.push((words.fact_kind.into(), Value::Icon("tab6"), Below::Said(app.kind.clone())));
        }
        facts.push((words.fact_maker.into(), Value::Icon("person"), Below::Said(app.maker.clone())));
        let (icon, source) = match app.id.source {
            Source::Store => ("store", super::STORE),
            Source::Winget => ("terminal", super::WINGET),
        };
        facts.push((words.fact_source.into(), Value::Icon(icon), Below::Said(source.into())));
        let (price, below) = match &app.price {
            Price::Free => (words.free_sign.to_string(), words.free),
            Price::Costs(said) => (said.clone(), if details.trial { words.trial } else { words.paid }),
            Price::Paid => (words.paid.to_string(), words.from_store),
        };
        facts.push((words.fact_price.into(), Value::Said(price), Below::Said(below.into())));
        // Few of them share the width: the Mac's always have it full.
        let cell = (wide / facts.len() as f32).clamp(114.0, 240.0).floor();
        self.open(193.0, 90.0, cell * (wide / cell).floor().max(1.0));
        for (at, (label, value, below)) in facts.iter().enumerate() {
            let x = LEFT + at as f32 * cell;
            let line = |y: f32| RectF::new(x + 3.0, y, cell - 6.0, 16.0);
            self.say(label.to_uppercase(), line(207.0), FontFace::Semibold, 11.5, Ink::Third, Side::Middle);
            match value {
                Value::Said(value) => {
                    let mut size: f32 = 20.0;
                    while size > 12.0 && self.measure(value, FontFace::Bold, size) > cell - 14.0 {
                        size -= 1.0;
                    }
                    let at = RectF::new(x + 6.0, 226.0, cell - 12.0, 26.0);
                    self.say(value.clone(), at, FontFace::Bold, size, Ink::Second, Side::Middle);
                }
                Value::Badge(text, colour) => {
                    let at = RectF::new((x + cell / 2.0 - 13.0).round(), 225.0, 26.0, 26.0);
                    self.put(at, What::Badge(text.clone(), *colour));
                }
                Value::Icon(name) => {
                    let at = RectF::new((x + cell / 2.0 - 11.0).round(), 228.0, 22.0, 22.0);
                    self.put(at, What::Icon { name: (*name).into(), size: 22.0, ink: Ink::Second });
                }
            }
            match below {
                Below::Said(text) => {
                    self.say(text.clone(), line(253.0), FontFace::Regular, 11.0, Ink::Second, Side::Middle);
                }
                Below::Stars(average) => {
                    let at = RectF::new((x + cell / 2.0 - 34.0).round(), 255.0, 68.0, 12.0);
                    self.put(at, What::Stars { average: *average, size: 12.0 });
                }
            }
        }
        self.shut(facts.len() as f32 * cell);
    }

    /// An app's pictures. Returns where they end.
    fn shots(&mut self, y: f32, shots: &[String]) -> f32 {
        let (many, wide) = self.cards();
        let high = (wide * 230.0 / 368.0).round();
        self.open(y, high, (wide + GAP) * many as f32);
        for (at, shot) in shots.iter().enumerate() {
            let x = LEFT + at as f32 * (wide + GAP);
            self.put(RectF::new(x, y, wide, high), What::Picture { of: Picture::Web(shot.clone()), round: 5.0, whole: true });
        }
        self.shut(shots.len() as f32 * (wide + GAP) - GAP);
        y + high
    }

    /// The app's text at the left, and who made it at the right.
    fn about(&mut self, y: f32, app: &App, details: &Details) -> f32 {
        let words = self.with.words;
        let wide = self.wide();
        let right = LEFT + wide;
        let room = (wide - 196.0).clamp(300.0, READ);
        let (lines, whole) = self.lines(&details.text, FontFace::Regular, 13.0, room, if self.with.open { 400 } else { 4 });
        let high = lines.len() as f32 * 18.0;
        if !lines.is_empty() {
            let mut lines = lines;
            if !whole {
                // Room for the word that shows the rest, at the end of the last line.
                let more = self.measure(words.more, FontFace::Regular, 13.0);
                if let Some(last) = lines.last_mut() {
                    let s = self.with.scale;
                    *last = self.text.ellipsize(&format!("{}…", last.trim_end_matches('…')), FontFace::Regular, 13.0 * s, (room - more - 8.0) * s);
                }
                let at = RectF::new(LEFT + room - more, y + high - 18.0, more + 1.0, 18.0);
                self.say(words.more, at, FontFace::Regular, 13.0, Ink::Accent, Side::Left).act = Some(Act::More);
            }
            let what = What::Words { lines, face: FontFace::Regular, size: 13.0, step: 18.0, ink: Ink::First, side: Side::Left };
            self.put(RectF::new(LEFT, y, room + 1.0, high), what);
        }
        let mut side = y;
        self.say(app.maker.clone(), RectF::new(right - 180.0, side, 178.0, 18.0), FontFace::Regular, 13.0, Ink::Accent, Side::Right);
        for (name, icon, url) in [(words.site, "globe", &details.site), (words.support, "help", &details.support)] {
            if url.is_empty() {
                continue;
            }
            side += 24.0;
            let long = self.measure(name, FontFace::Regular, 13.0);
            self.area(RectF::new(right - 32.0 - long, side - 2.0, long + 32.0, 22.0), Act::Site(url.clone()));
            self.say(name, RectF::new(right - 26.0 - long, side, long + 1.0, 18.0), FontFace::Regular, 13.0, Ink::First, Side::Left);
            let at = RectF::new(right - 19.0, side + 1.0, 16.0, 16.0);
            self.put(at, What::Icon { name: icon.into(), size: 16.0, ink: Ink::Accent });
        }
        (y + high).max(side + 18.0)
    }

    fn marks(&mut self, y: f32, details: &Details) -> f32 {
        let words = self.with.words;
        let from = self.header(y, words.ratings, None);
        let wide = self.wide();
        let average = format!("{:.1}", details.stars.average).replace('.', self.with.decimal);
        let number = self.measure(&average, FontFace::Bold, 58.0);
        self.say(average, RectF::new(LEFT + 1.0, from - 7.0, number + 2.0, 62.0), FontFace::Bold, 58.0, Ink::Second, Side::Left);
        let at = RectF::new(LEFT + number + 10.0, from + 31.0, 90.0, 18.0);
        self.say(words.out_of_five, at, FontFace::Semibold, 14.0, Ink::Second, Side::Left);
        let half = LEFT + (wide - GAP) / 2.0;
        let count = fill(words.marks, &[&grouped(details.stars.count(), self.with.decimal)]);
        self.say(count, RectF::new(half - 200.0, from + 31.0, 198.0, 18.0), FontFace::Regular, 15.0, Ink::Second, Side::Right);
        let bars = RectF::new(half + GAP, from + 6.0, (wide - GAP) / 2.0, 40.0);
        self.put(bars, What::Bars(details.stars.shares()));
        from + 50.0
    }

    fn information(&mut self, y: f32, app: &App, details: &Details) -> f32 {
        let words = self.with.words;
        let from = self.header(y, words.information, None);
        let source = match app.id.source {
            Source::Store => words.from_store.to_string(),
            Source::Winget => format!("{}  {}", super::WINGET, app.id.id),
        };
        let price = match &app.price {
            Price::Free => words.free.to_string(),
            Price::Costs(said) => said.clone(),
            Price::Paid => words.paid.to_string(),
        };
        let here = self.with.shop.here(&app.id).map(|here| here.version.clone()).unwrap_or_default();
        let version = if details.version.is_empty() { here } else { details.version.clone() };
        let facts: Vec<(&str, String)> = [
            (words.fact_maker, app.maker.clone()),
            (words.fact_source, source),
            (words.fact_kind, app.kind.clone()),
            (words.version_word, version),
            (words.fact_age, details.age_said.clone()),
            (words.fact_licence, details.licence.clone()),
            (words.fact_price, price),
        ]
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .collect();
        let (many, wide) = self.cards();
        for (at, (name, value)) in facts.iter().enumerate() {
            let (x, y) = (LEFT + 2.0 + (at % many) as f32 * (wide + GAP), from + 2.0 + (at / many) as f32 * 56.0);
            self.say(*name, RectF::new(x, y, wide - 4.0, 18.0), FontFace::Regular, 13.0, Ink::Second, Side::Left);
            self.say(value.clone(), RectF::new(x, y + 18.0, wide - 4.0, 18.0), FontFace::Regular, 13.0, Ink::First, Side::Left);
        }
        from + facts.len().div_ceil(many) as f32 * 56.0 - 14.0
    }

    fn others(&mut self, y: f32, id: &AppId) -> f32 {
        let alike = self.with.shop.alike(id).map(<[AppId]>::to_vec);
        match alike {
            Some(apps) if apps.is_empty() => y,
            Some(apps) => {
                let from = self.header(y + APART, self.with.words.alike, None);
                self.apps(from, &List::Of(apps), 2, false)
            }
            None => {
                // Asked for as the page comes near it.
                self.put(RectF::new(LEFT, y, 1.0, 200.0), What::Area).ask = Some(Ask::Alike(id.clone()));
                y
            }
        }
    }

    // ---- A story -----------------------------------------------------------------------------

    /// A story takes the whole window: its picture at the left, which stays, and its text.
    fn story(&mut self, name: &str) {
        self.page.name = title(&Route::Story(name.to_string()), self.with.words, self.with.shop);
        self.page.named_from = f32::MAX;
        self.page.track = 56.0;
        let left = story_side(self.with.width);
        // What is over the picture grows with it, a little less.
        let large = (left / STORY_SIDE).sqrt();
        let side = RectF::new(0.0, 52.0, left, self.with.height - 52.0);
        self.put(side, What::Picture { of: Picture::Ours(format!("{name}-alto"), None), round: 0.0, whole: false });
        let from = (42.0 * large).round();
        let look = (24.0, (31.0 * large).round(), (38.0 * large).round());
        self.story_words(name, from, 52.0 + (24.0 * large).round(), left - 2.0 * from - 22.0, look);
        self.page.still = std::mem::take(&mut self.page.pieces);
        let said = self.said(&format!("story_{name}"));
        let lead = said.get(3).copied().unwrap_or_default();
        let text = said.get(4).copied().unwrap_or_default();
        // The text in the middle of what is left, in lines that are still easy to read; under it the
        // apps, two side by side if there is room.
        let room = (self.with.width - left - 42.0 - RIGHT).max(260.0);
        let wide = room.min(960.0);
        let x = left + 42.0 + ((room - wide) / 2.0).round();
        let many = if wide >= 2.0 * 380.0 + 2.0 * GAP { 2 } else { 1 };
        let column = (wide - 2.0 * GAP * (many - 1) as f32) / many as f32;
        let lines = wide.min(680.0);
        let mut y = 96.0;
        y += self.tell(lead, (x, y, lines), FontFace::Semibold, 19.0, 25.0, Ink::First, 6);
        y += self.tell(text, (x, y, lines), FontFace::Regular, 19.0, 25.0, Ink::Second, 20) + 46.0;
        let sections = self.with.shelves.stories.get(name).map(|story| story.sections.clone()).unwrap_or_default();
        for (title, apps) in &sections {
            self.rule(x, y, wide);
            let title = self.said(title).first().copied().unwrap_or_default();
            self.say(title, RectF::new(x, y + 42.0, wide, 26.0), FontFace::Semibold, 21.0, Ink::First, Side::Left);
            y += 84.0;
            let rows = apps.len().div_ceil(many);
            for (at, id) in apps.iter().enumerate() {
                let (x, y) = (x + (at % many) as f32 * (column + 2.0 * GAP), y + (at / many) as f32 * 81.0);
                self.row(id, x, y, column, RowLook { rank: None, last: at / many + 1 == rows, note: None });
            }
            y += rows as f32 * 81.0 + 22.0;
        }
        self.page.height = y + 20.0;
    }
}

/// The colour an age is told in: green for everybody, then blue, yellow, orange, red and black.
fn age_colour(age: u32) -> u32 {
    match age {
        0..=9 => 0xFF_23A04B,
        10..=11 => 0xFF_1E78D2,
        12..=13 => 0xFF_F5C518,
        14..=15 => 0xFF_E8731C,
        16..=17 => 0xFF_E3231B,
        _ => 0xFF_3A3A3C,
    }
}

/// A count with its thousands apart, as the language with that decimal mark has them.
fn grouped(count: u32, decimal: &str) -> String {
    let digits = count.to_string();
    let apart = if decimal == "," { '.' } else { ',' };
    let mut out = String::new();
    for (at, ch) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(apart);
        }
        out.push(ch);
    }
    out
}
