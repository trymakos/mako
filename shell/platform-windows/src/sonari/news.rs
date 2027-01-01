//! What is new in this version, for the page of the welcome screen that tells it once after an
//! update: what is told, and the picture of each thing. They are photographs and what Sonari itself
//! shows over them, taken of its own windows (`news/`); what is said on them is written here, in the
//! person's language. A picture moves a little when it is first seen, and is still from then on.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::thread::JoinHandle;

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::with_alpha;
use mako_ui::geom::RectF;
use mako_ui::text::{FontFace, TextEngine};
use shell_core::i18n::sonari_strings_in;
use shell_core::sonari::update::Version;
use shell_core::{IconBitmap, Language, SonariStrings};
use shell_ui::WebIcon;

use super::menu_marks::{self, Weight};

/// The version the page tells of. One that has nothing to tell leaves it as it is.
pub(super) const OF: Version = Version { major: 1, minor: 0, patch: 8 };

/// What has a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Art {
    Year,
    Glass,
    Widgets,
    Arrange,
    Tabs,
    Typing,
    Torrents,
    Words,
    Toolbar,
}

impl Art {
    pub(super) const ALL: [Self; 9] = [
        Self::Year,
        Self::Glass,
        Self::Widgets,
        Self::Arrange,
        Self::Tabs,
        Self::Typing,
        Self::Torrents,
        Self::Words,
        Self::Toolbar,
    ];

    /// What it is called, and what there is to know of it.
    pub(super) fn words(self, t: &SonariStrings) -> (&'static str, &'static str) {
        match self {
            Self::Year => (t.news_year, t.news_year_text),
            Self::Glass => (t.news_glass, t.news_glass_text),
            Self::Widgets => (t.news_widgets, t.news_widgets_text),
            Self::Arrange => (t.news_arrange, t.news_arrange_text),
            Self::Tabs => (t.news_tabs, t.news_tabs_text),
            Self::Typing => (t.news_typing, t.news_typing_text),
            Self::Torrents => (t.news_torrents, t.news_torrents_text),
            Self::Words => (t.news_words, t.news_words_text),
            Self::Toolbar => (t.news_toolbar, t.news_toolbar_text),
        }
    }

    /// How large its picture was made, in DIPs. Where there is more or less room it is as much
    /// larger or smaller.
    pub(super) const fn size(self) -> (f32, f32) {
        match self {
            Self::Year | Self::Glass | Self::Widgets => (624.0, 280.0),
            _ => (306.0, 176.0),
        }
    }

    /// Whether it takes all of the page's width. The others are two by two.
    pub(super) const fn is_wide(self) -> bool {
        self.size().0 > 400.0
    }
}

/// How long each picture has been on its way, in seconds, in the order of [`Art::ALL`].
pub(super) type Played = [f32; Art::ALL.len()];
/// When all of a picture is where it stays.
pub(super) const STILL: f32 = 2.6;

/// The rest, each a line with a symbol before it.
pub(super) fn rest(t: &SonariStrings) -> [(WebIcon, &'static str); 8] {
    [
        (WebIcon::Print, t.news_printing),
        (WebIcon::Letters, t.news_spelling),
        (WebIcon::Zoom, t.news_zoom),
        (WebIcon::Reader, t.news_reader),
        (WebIcon::SideBar, t.news_sidebar),
        (WebIcon::Clock, t.news_history),
        (WebIcon::Speed, t.news_menus),
        (WebIcon::Star, t.news_logo),
    ]
}

/// Draws the mark that stands before a line of the rest.
pub(super) fn sign(canvas: &mut Canvas<'_>, icon: WebIcon, middle: (f32, f32), argb: u32, s: f32) {
    mark(canvas, icon, middle, menu_marks::ROOM * s, argb);
}

/// The file of a picture with words on it, in Portuguese or else in English.
macro_rules! told {
    ($portuguese:expr, $name:literal) => {
        if $portuguese { include_bytes!(concat!("news/", $name, "-pt.jpg")) } else { include_bytes!(concat!("news/", $name, "-en.jpg")) }
    };
}

/// A picture, or a piece of one that comes to its place by itself. Each has two pixels to a DIP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plate {
    /// A lake under the mountains at night, and the same night with the year's fireworks.
    YearNight,
    YearFireworks,
    /// One window over poppies with the page menu open, in light and in dark.
    GlassLight,
    GlassDark,
    /// The Start Page with nothing on it, and with widgets.
    StartBare,
    Start,
    /// The glass of a folder of favorites over a reef, and what is put in order on it.
    Folder,
    FavSea,
    FavHills,
    FavSun,
    /// The page in front, and the Tab Overview it goes into.
    TabsPage,
    Tabs,
    /// A page, and the address field with three letters typed.
    TypingBefore,
    Typing,
    /// A torrent on its way, before the list of downloads is opened and after.
    TorrentBefore,
    Torrent,
    /// Words chosen in a page, and the card with their translation.
    WordsBefore,
    Words,
    /// The sheet the toolbar is arranged from.
    Toolbar,
    Pointer,
}

impl Plate {
    const ALL: [Self; 20] = [
        Self::YearNight,
        Self::YearFireworks,
        Self::GlassLight,
        Self::GlassDark,
        Self::StartBare,
        Self::Start,
        Self::Folder,
        Self::FavSea,
        Self::FavHills,
        Self::FavSun,
        Self::TabsPage,
        Self::Tabs,
        Self::TypingBefore,
        Self::Typing,
        Self::TorrentBefore,
        Self::Torrent,
        Self::WordsBefore,
        Self::Words,
        Self::Toolbar,
        Self::Pointer,
    ];

    /// Its file, for who reads `lang`.
    fn bytes(self, lang: Language) -> &'static [u8] {
        let pt = lang == Language::PtBr;
        match self {
            Self::YearNight => include_bytes!("news/year-night.jpg"),
            Self::YearFireworks => include_bytes!("news/year-fireworks.jpg"),
            Self::GlassLight => told!(pt, "glass-light"),
            Self::GlassDark => told!(pt, "glass-dark"),
            Self::StartBare => include_bytes!("news/start-bare.jpg"),
            Self::Start => told!(pt, "start"),
            Self::Folder => include_bytes!("news/folder.jpg"),
            Self::FavSea => include_bytes!("news/fav-sea.jpg"),
            Self::FavHills => include_bytes!("news/fav-hills.jpg"),
            Self::FavSun => include_bytes!("news/fav-sun.jpg"),
            Self::TabsPage => include_bytes!("news/tabs-page.jpg"),
            Self::Tabs => told!(pt, "tabs"),
            Self::TypingBefore => told!(pt, "typing-before"),
            Self::Typing => told!(pt, "typing"),
            Self::TorrentBefore => told!(pt, "torrent-before"),
            Self::Torrent => told!(pt, "torrent"),
            Self::WordsBefore => include_bytes!("news/words-before.jpg"),
            Self::Words => told!(pt, "words"),
            Self::Toolbar => told!(pt, "toolbar"),
            Self::Pointer => include_bytes!("news/pointer.png"),
        }
    }
}

/// The pictures while the page is open: decoded on a thread of their own, so that the window does
/// not wait, and each kept at the size it is drawn. They go with the page.
#[derive(Default)]
pub(super) struct Plates {
    coming: Cell<Option<JoinHandle<Vec<Option<IconBitmap>>>>>,
    here: OnceCell<Vec<Option<Rc<IconBitmap>>>>,
    sized: RefCell<Vec<(Plate, Rc<IconBitmap>)>>,
}

impl Plates {
    pub(super) fn open(lang: Language) -> Self {
        let all = move || Plate::ALL.into_iter().map(|plate| super::image::decode_away(plate.bytes(lang), u32::MAX)).collect();
        let coming = std::thread::Builder::new().name("sonari-news".into()).spawn(all).ok();
        Self { coming: Cell::new(coming), ..Self::default() }
    }

    /// `plate` as it was made. None where it could not be read.
    fn whole(&self, plate: Plate) -> Option<&Rc<IconBitmap>> {
        let here = self.here.get_or_init(|| {
            let all = self.coming.take().and_then(|coming| coming.join().ok()).unwrap_or_default();
            all.into_iter().map(|one| one.map(Rc::new)).collect()
        });
        here.get(Plate::ALL.iter().position(|&one| one == plate)?)?.as_ref()
    }

    /// `plate` at `(w, h)` pixels.
    fn at(&self, plate: Plate, (w, h): (u32, u32)) -> Option<Rc<IconBitmap>> {
        let whole = self.whole(plate)?;
        let fits = |one: &IconBitmap| (one.width, one.height) == (w, h);
        if fits(whole) {
            return Some(whole.clone());
        }
        let mut sized = self.sized.borrow_mut();
        if let Some((_, one)) = sized.iter().find(|(of, one)| *of == plate && fits(one)) {
            return Some(one.clone());
        }
        let mut pixels = vec![0u32; w as usize * h as usize];
        Canvas::new(&mut pixels, w as usize, h as usize).blit_bitmap(whole, RectF::new(0.0, 0.0, w as f32, h as f32), 1.0);
        let one = Rc::new(IconBitmap::new(w, h, pixels));
        // One size of each is enough: another is of another scale, and the first is not asked for again.
        sized.retain(|(of, _)| *of != plate);
        sized.push((plate, one.clone()));
        Some(one)
    }
}

/// What the pictures are drawn with.
pub(super) struct Pens<'a> {
    pub text: &'a mut TextEngine,
    pub lang: Language,
    pub plates: Option<&'a Plates>,
}

/// A stage with its picture over all of it: a point of the picture's own is `k` pixels.
struct Set<'a> {
    x: f32,
    y: f32,
    k: f32,
    plates: Option<&'a Plates>,
}

impl Set<'_> {
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (self.x + x * self.k, self.y + y * self.k)
    }

    /// All of the picture of `art`.
    fn all(&self, art: Art) -> RectF {
        let (w, h) = art.size();
        RectF::new(self.x.floor(), self.y.floor(), (w * self.k).ceil(), (h * self.k).ceil())
    }

    /// A box of the picture's, on whole pixels.
    fn rect(&self, (x, y): (f32, f32), (w, h): (f32, f32)) -> RectF {
        let (x, y) = self.at(x, y);
        RectF::new(x.round(), y.round(), (w * self.k).round().max(1.0), (h * self.k).round().max(1.0))
    }

    fn plate(&self, plate: Plate, rect: RectF) -> Option<Rc<IconBitmap>> {
        self.plates?.at(plate, (rect.width as u32, rect.height as u32))
    }

    /// Draws `plate` at `rect`, `seen` of it, its corners as round as `radius`.
    fn put(&self, canvas: &mut Canvas<'_>, plate: Plate, rect: RectF, radius: f32, seen: f32) {
        if seen > 0.0
            && let Some(picture) = self.plate(plate, rect)
        {
            canvas.blit_bitmap_rounded(&picture, rect, radius, seen);
        }
    }
}

/// Draws the picture of `art` on `stage`, `at` seconds after it began.
pub(super) fn draw(canvas: &mut Canvas<'_>, pens: &mut Pens<'_>, art: Art, stage: RectF, at: f32) {
    let mut inside = canvas.with_clip(ClipRect::from_rect_f(stage));
    let canvas = &mut inside;
    let (w, h) = art.size();
    let k = (stage.width / w).max(stage.height / h);
    let (w, h) = (w * k, h * k);
    let set = Set { x: stage.center_x() - w * 0.5, y: stage.center_y() - h * 0.5, k, plates: pens.plates };
    // Under a picture that could not be read, a clear sky.
    canvas.fill_rect(stage, SKY);
    let under = match art {
        Art::Year => None,
        Art::Glass => Some(Plate::GlassLight),
        Art::Widgets => Some(Plate::StartBare),
        Art::Arrange => Some(Plate::Folder),
        Art::Tabs => Some(Plate::Tabs),
        Art::Typing => Some(Plate::TypingBefore),
        Art::Torrents => Some(Plate::TorrentBefore),
        Art::Words => Some(Plate::WordsBefore),
        Art::Toolbar => Some(Plate::Toolbar),
    };
    if let Some(under) = under {
        set.put(canvas, under, set.all(art), 0.0, 1.0);
    }
    match art {
        Art::Year => year(canvas, &set, at),
        Art::Glass => glass(canvas, &set, at),
        Art::Widgets => widgets(canvas, &set, at),
        Art::Arrange => arrange(canvas, pens, &set, at),
        Art::Tabs => tabs(canvas, &set, at),
        Art::Typing => typing(canvas, &set, at),
        Art::Torrents => torrents(canvas, &set, at),
        Art::Words => words(canvas, &set, at),
        Art::Toolbar => toolbar(canvas, &set, at),
    }
}

const SKY: u32 = 0xFF_4FA8F5;

/// How far (0..1) what begins at `from` and takes `long` seconds is `at` seconds in.
fn along(at: f32, from: f32, long: f32) -> f32 {
    ((at - from) / long).clamp(0.0, 1.0)
}

/// Quick at first, and slower as it comes to its place.
fn ease(p: f32) -> f32 {
    1.0 - (1.0 - p).powi(3)
}

/// The same, a little past its place and back.
fn spring(p: f32) -> f32 {
    let q = p - 1.0;
    1.0 + 2.4 * q * q * q + 1.4 * q * q
}

/// Slow at both ends, as a hand that carries something.
fn carried(p: f32) -> f32 {
    p * p * (3.0 - 2.0 * p)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// How a piece is on its way: how much of it is seen, how large it is, the point it grows from, and
/// how far from its place it is.
struct Pose {
    seen: f32,
    size: f32,
    from: (f32, f32),
    off: (f32, f32),
}

impl Pose {
    /// Opens from `from`, as a menu does.
    fn opening(at: f32, begins: f32, from: (f32, f32)) -> Self {
        let size = mix(0.86, 1.0, spring(along(at, begins, 0.42)));
        Self { seen: ease(along(at, begins, 0.2)), size, from, off: (0.0, 0.0) }
    }
}

/// Draws a piece on a layer of its own, which lies at `rect` once it is in its place.
fn piece(canvas: &mut Canvas<'_>, rect: RectF, pose: &Pose, draw: impl FnOnce(&mut Canvas<'_>)) {
    if pose.seen <= 0.0 {
        return;
    }
    let (w, h) = (rect.width.ceil(), rect.height.ceil());
    let mut pixels = vec![0u32; w as usize * h as usize];
    draw(&mut Canvas::new(&mut pixels, w as usize, h as usize));
    let picture = IconBitmap::new(w as u32, h as u32, pixels);
    let place = |at: f32, from: f32, off: f32| from + (at - from) * pose.size + off;
    let seen = RectF::new(place(rect.x, pose.from.0, pose.off.0), place(rect.y, pose.from.1, pose.off.1), w * pose.size, h * pose.size);
    canvas.blit_bitmap_between(&picture, seen, pose.seen);
}

fn mark(canvas: &mut Canvas<'_>, icon: WebIcon, (cx, cy): (f32, f32), size: f32, argb: u32) {
    let s = size / menu_marks::ROOM;
    let side = menu_marks::room(s);
    let corner = |middle: f32| (middle - side as f32 * 0.5).round() as i32;
    canvas.blit_alpha_mask(&menu_marks::mask(icon, Weight::Menu, s), side, side, corner(cx), corner(cy), argb);
}

fn fit_centered(canvas: &mut Canvas<'_>, text: &mut TextEngine, say: &str, middle: (f32, f32), (room, size): (f32, f32), (face, ink): (FontFace, u32)) {
    let scaled = size * (room / text.measure_width(say, face, size).max(1.0)).min(1.0);
    text.draw_text_centered(canvas, say, RectF::new(middle.0 - room, middle.1 - scaled, room * 2.0, scaled * 2.0), face, scaled, ink);
}

/// What of a picture is a piece by itself: where it is on the stage, in DIPs, and how round.
struct Chip {
    at: (f32, f32),
    size: (f32, f32),
    round: f32,
}

/// Draws the part `chip` of `plate`, which lies over all of `art`.
fn cut(canvas: &mut Canvas<'_>, set: &Set<'_>, (plate, art): (Plate, Art), chip: &Chip, pose: &Pose) {
    let (whole, rect) = (set.all(art), set.rect(chip.at, chip.size));
    let Some(picture) = set.plate(plate, whole) else { return };
    piece(canvas, rect, pose, |canvas| {
        canvas.blit_bitmap(&picture, RectF::new(whole.x - rect.x, whole.y - rect.y, whole.width, whole.height), 1.0);
        canvas.round_corners(RectF::new(0.0, 0.0, rect.width, rect.height), chip.round * set.k, 0);
    });
}

/// `part` of `over` laid on `under`, both as large: 0 is none of it and 256 all.
fn blend(under: u32, over: u32, part: u32) -> u32 {
    let of = |mask: u32| (((under & mask) * (256 - part) + (over & mask) * part) >> 8) & mask;
    0xFF00_0000 | of(0x00FF_00FF) | of(0x0000_FF00)
}

/// The pointer with its tip at `(x, y)`, `seen` of it.
fn point(canvas: &mut Canvas<'_>, set: &Set<'_>, (x, y): (f32, f32), seen: f32) {
    let rect = set.rect((0.0, 0.0), (20.0, 26.0));
    if let Some(picture) = set.plate(Plate::Pointer, rect) {
        let (x, y) = set.at(x - 3.0, y - 2.5);
        canvas.blit_bitmap_between(&picture, RectF::new(x, y, rect.width, rect.height), seen);
    }
}

// ----- Happy New Year -----

/// Where each firework opens in the picture, how far it reaches, and when.
const FIREWORKS: [(f32, f32, f32, f32); 6] =
    [(161.0, 107.0, 75.0, 0.42), (469.0, 88.0, 64.0, 0.66), (310.0, 59.0, 46.0, 0.92), (64.0, 59.0, 42.0, 1.02), (554.0, 150.0, 38.0, 1.10), (391.0, 129.0, 29.0, 1.22)];
/// How tall the picture is, and how much of its top is left out once it is where it stays.
const NIGHT: (f32, f32) = (372.0, 8.0);

/// From the lake up to the sky, where the fireworks open one by one and the year lights up.
fn year(canvas: &mut Canvas<'_>, set: &Set<'_>, at: f32) {
    let (wide, tall) = Art::Year.size();
    let (size, k) = (set.rect((0.0, 0.0), (wide, NIGHT.0)), set.k);
    let (Some(night), Some(lit)) = (set.plate(Plate::YearNight, size), set.plate(Plate::YearFireworks, size)) else { return };
    let up = along(at, 0.1, 1.7);
    let y = set.y - mix(NIGHT.0 - tall, NIGHT.1, carried(up)) * k;
    let place = RectF::new(size.x, if up < 1.0 { y } else { y.round() }, size.width, size.height);
    let all = along(at, 1.5, 0.9);
    if all >= 1.0 {
        return canvas.blit_bitmap_between(&lit, place, 1.0);
    }
    let (w, h) = (night.width as usize, night.height as usize);
    let mut parts = vec![(carried(all) * 256.0) as u16; w * h];
    for (n, (x, y, reach, begins)) in FIREWORKS.into_iter().enumerate() {
        // It opens past what is drawn of it, and what is beyond is the sky it lights.
        let r = reach * 1.3 * ease(along(at, begins, 0.8));
        let span = |middle: f32, most: usize| (((middle - r) * k).max(0.0) as usize).min(most)..(((middle + r) * k + 1.0).max(0.0) as usize).min(most);
        for row in span(y, h) {
            for column in span(x, w) {
                let here = ((column as f32 + 0.5) / k, (row as f32 + 0.5) / k);
                let from = |x: f32, y: f32| (here.0 - x).hypot(here.1 - y);
                let far = from(x, y);
                // What is another's waits for it: between two, each has its side.
                let own = FIREWORKS.iter().enumerate().filter(|&(other, _)| other != n).fold(1.0f32, |own, (_, &(x, y, other, _))| own.min((from(x, y) / other - far / reach) * 4.0 + 0.5));
                let part = ((r - far) / 16.0).clamp(0.0, 1.0) * own.clamp(0.0, 1.0);
                let at = &mut parts[row * w + column];
                *at = (*at + (part * 256.0) as u16).min(256);
            }
        }
    }
    let pixels = night.bgra_premul.iter().zip(lit.bgra_premul.iter()).zip(&parts).map(|((&under, &over), &part)| blend(under, over, u32::from(part))).collect();
    canvas.blit_bitmap_between(&IconBitmap::new(night.width, night.height, pixels), place, 1.0);
}

// ----- The glass, in light and in dark -----

/// Where the dark comes from and where it stops, in the middle of the menu, and how far the line
/// between them leans for each DIP down.
const DARK: (f32, f32) = (690.0, 240.0);
const LEANS: f32 = 0.2;

/// Dark comes over the window from the right, and stops halfway through the menu.
fn glass(canvas: &mut Canvas<'_>, set: &Set<'_>, at: f32) {
    let whole = set.all(Art::Glass);
    let (Some(light), Some(dark)) = (set.plate(Plate::GlassLight, whole), set.plate(Plate::GlassDark, whole)) else { return };
    let edge = mix(DARK.0, DARK.1, carried(along(at, 0.45, 1.5)));
    let w = light.width as usize;
    let mut pixels = light.bgra_premul.to_vec();
    for (n, (row, over)) in pixels.chunks_exact_mut(w).zip(dark.bgra_premul.chunks_exact(w)).enumerate() {
        let x = ((edge + LEANS * 120.0) * set.k - LEANS * n as f32).clamp(0.0, w as f32);
        let first = x.ceil() as usize;
        row[first..].copy_from_slice(&over[first..]);
        if let Some(last) = first.checked_sub(1) {
            row[last] = blend(row[last], over[last], ((first as f32 - x) * 256.0) as u32);
        }
    }
    canvas.blit_bitmap(&IconBitmap::new(light.width, light.height, pixels), whole, 1.0);
}

// ----- The Start Page's widgets -----

/// Each widget of the picture, and when it comes.
const WIDGETS: [(f32, f32, f32, f32); 6] =
    [(35.5, 46.0, 103.0, 0.35), (148.0, 46.0, 328.0, 0.47), (485.5, 46.0, 103.0, 0.61), (35.5, 158.5, 216.0, 0.70), (260.5, 158.5, 216.0, 0.84), (485.5, 158.5, 103.0, 0.98)];

/// The widgets come to the empty page one after another.
fn widgets(canvas: &mut Canvas<'_>, set: &Set<'_>, at: f32) {
    let whole = set.all(Art::Widgets);
    {
        // The toolbar says it in the person's language.
        let bar = set.rect((0.0, 0.0), (624.0, 32.0));
        set.put(&mut canvas.with_clip(ClipRect::from_rect_f(bar)), Plate::Start, whole, 0.0, 1.0);
    }
    let seated = along(at, 1.5, 0.35);
    if seated < 1.0 {
        for (x, y, wide, begins) in WIDGETS {
            let chip = Chip { at: (x, y), size: (wide, 103.0), round: 14.0 };
            let pose = Pose {
                seen: ease(along(at, begins, 0.18)),
                size: mix(0.8, 1.0, spring(along(at, begins, 0.5))),
                from: set.at(x + wide * 0.5, y + 51.5),
                off: (0.0, 0.0),
            };
            cut(canvas, set, (Plate::Start, Art::Widgets), &chip, &pose);
        }
    }
    set.put(canvas, Plate::Start, whole, 0.0, ease(seated));
}

// ----- Favorites put in order -----

/// The middles of the three places, and the height of the icons' and of the names'.
const PLACES: [f32; 3] = [72.0, 141.0, 210.0];
const ICONS_Y: f32 = 92.0;
const NAMES_Y: f32 = 124.0;
const ICON: f32 = 45.0;

/// The first favorite is carried to the last place, and the others make room as it passes.
fn arrange(canvas: &mut Canvas<'_>, pens: &mut Pens<'_>, set: &Set<'_>, at: f32) {
    let (t, k) = (sonari_strings_in(pens.lang), set.k);
    let (x, y) = set.at(38.0, 41.0);
    pens.text.draw_text_in_rect(canvas, t.start_favorites, RectF::new(x, y, 220.0 * k, 17.0 * k), FontFace::Semibold, 12.5 * k, INK);
    let moved = carried(along(at, 0.62, 0.8));
    let lift = ease(along(at, 0.46, 0.16)) * (1.0 - ease(along(at, 1.42, 0.26)));
    let carried_to = mix(PLACES[0], PLACES[2], moved);
    let back = |from: usize, begins: f32| {
        let p = along(at, begins, 0.3);
        (mix(PLACES[from], PLACES[from - 1], spring(p)), p > 0.0 && p < 1.0)
    };
    for (plate, name, (middle, moves)) in [(Plate::FavHills, t.news_fav_hills, back(1, 0.84)), (Plate::FavSun, t.news_fav_sun, back(2, 1.08))] {
        favorite(canvas, pens, set, (plate, name), (middle, 0.0, moves));
    }
    favorite(canvas, pens, set, (Plate::FavSea, t.news_fav_sea), (carried_to, lift, at > 0.46 && at < 1.68));
    let come = ease(along(at, 0.1, 0.34));
    point(canvas, set, (mix(128.0, carried_to + 7.0, come), mix(168.0, ICONS_Y - 3.0 - 3.0 * lift, come)), ease(along(at, 0.1, 0.12)));
}

const INK: u32 = 0xFF_1C1C1E;

/// A favorite with its name, in the `middle` of its place, `lift` of the way up from the glass.
fn favorite(canvas: &mut Canvas<'_>, pens: &mut Pens<'_>, set: &Set<'_>, (plate, name): (Plate, &str), (middle, lift, moves): (f32, f32, bool)) {
    let (k, half, top) = (set.k, 40.0, 58.0);
    let (x, y) = set.at(middle - half, top);
    // Between two pixels only while it moves.
    let (x, y) = if moves { (x, y) } else { (x.round(), y.round()) };
    let layer = RectF::new(x, y, (half * 2.0 * k).round(), (80.0 * k).round());
    let pose = Pose { seen: 1.0, size: 1.0 + 0.09 * lift, from: (x + half * k, y + (ICONS_Y - top) * k), off: (0.0, -3.0 * lift * k) };
    piece(canvas, layer, &pose, |canvas| {
        let side = (ICON * k).round();
        let icon = RectF::new((half * k - side * 0.5).round(), ((ICONS_Y - top) * k - side * 0.5).round(), side, side);
        if lift > 0.0 {
            canvas.drop_shadow(icon, 10.0 * k, 9.0 * k, 4.0 * k, with_alpha(0xFF_000000, 0.34 * lift));
        }
        set.put(canvas, plate, icon, 10.2 * k, 1.0);
        fit_centered(canvas, pens.text, name, (half * k, (NAMES_Y - top) * k), (66.0 * k, 9.0 * k), (FontFace::Regular, INK));
    });
}

// ----- The Tab Overview -----

/// Where the page is at first, over all of the stage, and where its tile is.
const PAGE_FROM: (f32, f32, f32, f32) = (-51.0, -5.0, 408.0, 185.0);
const PAGE_TO: (f32, f32, f32, f32) = (102.0, 41.0, 82.0, 37.2);

/// The page in front shrinks into its own tile, and all the others are around it.
fn tabs(canvas: &mut Canvas<'_>, set: &Set<'_>, at: f32) {
    let p = along(at, 0.5, 0.75);
    if p >= 1.0 {
        return;
    }
    let (a, b, q) = (PAGE_FROM, PAGE_TO, 1.0 - (1.0 - carried(p)).powi(2));
    let (x, y) = set.at(mix(a.0, b.0, q), mix(a.1, b.1, q));
    let rect = RectF::new(x, y, mix(a.2, b.2, q) * set.k, mix(a.3, b.3, q) * set.k);
    if let Some(page) = set.plates.and_then(|plates| plates.whole(Plate::TabsPage)) {
        canvas.blit_bitmap_rounded(page, rect, 4.0 * set.k * q, 1.0);
    }
}

// ----- What is typed in the address field -----

/// The height of the toolbar, where the words begin in the field and where they end.
const BAR: f32 = 38.5;
const TYPED: (f32, f32) = (94.5, 233.0);

/// The field is clicked, the address is completed as it is typed, and the list opens under it.
fn typing(canvas: &mut Canvas<'_>, set: &Set<'_>, at: f32) {
    let (whole, (wide, tall)) = (set.all(Art::Typing), Art::Typing.size());
    let focus = ease(along(at, 0.35, 0.2));
    {
        let mut bar = canvas.with_clip(ClipRect::from_rect_f(set.rect((0.0, 0.0), (wide, BAR))));
        set.put(&mut bar, Plate::Typing, whole, 0.0, focus);
        let typed = along(at, 0.62, 0.42);
        if focus > 0.0 && typed < 1.0 {
            let from = mix(TYPED.0, TYPED.1, typed);
            bar.fill_rect(set.rect((from, 9.0), (wide - from, 21.0)), with_alpha(0xFF_FFFFFF, focus));
        }
    }
    // The list grows the last bit from its top, as the browser's own.
    let chip = Chip { at: (0.0, BAR), size: (wide, tall - BAR), round: 0.0 };
    let pose = Pose { seen: ease(along(at, 0.72, 0.16)), size: mix(0.95, 1.0, spring(along(at, 0.72, 0.5))), from: set.at(wide, BAR), off: (0.0, 0.0) };
    cut(canvas, set, (Plate::Typing, Art::Typing), &chip, &pose);
}

// ----- Torrents -----

/// The balloon of the downloads with its shadow, and the point of the button it opens from.
const BALLOON: ((f32, f32), (f32, f32)) = ((50.0, 35.0), (256.0, 104.0));
const DOWNLOADS: (f32, f32) = (204.0, 36.0);
/// Where the bar begins, where what came of it ends, and its height.
const CAME: (f32, f32, f32, f32) = (111.0, 197.5, 97.5, 3.0);

/// The list of the downloads opens, and the torrent's bar goes on.
fn torrents(canvas: &mut Canvas<'_>, set: &Set<'_>, at: f32) {
    let chip = Chip { at: BALLOON.0, size: BALLOON.1, round: 0.0 };
    let open = along(at, 0.62, 0.15);
    if open < 1.0 {
        cut(canvas, set, (Plate::Torrent, Art::Torrents), &chip, &Pose::opening(at, 0.3, set.at(DOWNLOADS.0, DOWNLOADS.1)));
    }
    set.put(canvas, Plate::Torrent, set.all(Art::Torrents), 0.0, open);
    let came = ease(along(at, 0.85, 1.3));
    if open > 0.0 && came < 1.0 {
        let (from, to, y, tall) = CAME;
        let from = mix(from + 6.0, to, came);
        canvas.fill_rect(set.rect((from, y), (to - from + 0.5, tall)), with_alpha(0xFF_829090, open));
    }
}

// ----- A few words translated -----

const CARD: ((f32, f32), (f32, f32)) = ((72.0, 54.0), (232.0, 112.0));
/// Where the translation is said on the card.
const SAID: ((f32, f32), (f32, f32)) = ((92.0, 107.5), (196.0, 13.5));

/// The card opens from the words that were chosen, and the translation comes to it.
fn words(canvas: &mut Canvas<'_>, set: &Set<'_>, at: f32) {
    let chip = Chip { at: CARD.0, size: CARD.1, round: 0.0 };
    let open = along(at, 0.72, 0.16);
    if open < 1.0 {
        cut(canvas, set, (Plate::Words, Art::Words), &chip, &Pose::opening(at, 0.4, set.at(78.0, 104.0)));
    }
    set.put(canvas, Plate::Words, set.all(Art::Words), 0.0, open);
    let waits = (1.0 - ease(along(at, 1.15, 0.4))) * ease(along(at, 0.4, 0.2));
    canvas.fill_rect(set.rect(SAID.0, SAID.1), with_alpha(0xFF_FDFDFD, waits));
}

// ----- A toolbar of one's own -----

/// The middle of the button on the sheet and of its place in the toolbar, and that place.
const PICKED: (f32, f32) = (158.0, 136.0);
const SEAT: (f32, f32) = (249.0, 17.0);
const GAP: ((f32, f32), (f32, f32)) = ((228.5, 5.5), (41.0, 23.5));

/// The button of the favorites is carried from the sheet to the toolbar.
fn toolbar(canvas: &mut Canvas<'_>, set: &Set<'_>, at: f32) {
    let moved = carried(along(at, 0.62, 0.8));
    let lift = ease(along(at, 0.46, 0.16)) * (1.0 - ease(along(at, 1.42, 0.26)));
    let (x, y) = (mix(PICKED.0, SEAT.0, moved), mix(PICKED.1, SEAT.1, moved));
    // Its place is no longer an empty one.
    canvas.fill_rect(set.rect(GAP.0, GAP.1), with_alpha(0xFF_FFFFFF, ease(along(at, 1.42, 0.3))));
    if moved > 0.0 {
        let (half, k) = (11.8, set.k);
        let chip = Chip { at: (PICKED.0 - half, PICKED.1 - half), size: (half * 2.0, half * 2.0), round: half };
        let pose = Pose { seen: 1.0, size: 1.0 + 0.16 * lift, from: set.at(PICKED.0, PICKED.1), off: ((x - PICKED.0) * k, (y - PICKED.1) * k) };
        if lift > 0.0 {
            let (cx, cy) = set.at(x, y);
            let r = half * k * pose.size;
            canvas.drop_shadow(RectF::new(cx - r, cy - r, r * 2.0, r * 2.0), r, 9.0 * k, 4.0 * k, with_alpha(0xFF_000000, 0.3 * lift));
        }
        cut(canvas, set, (Plate::Toolbar, Art::Toolbar), &chip, &pose);
    }
    let come = ease(along(at, 0.1, 0.34));
    point(canvas, set, (mix(206.0, x + 6.5, come), mix(170.0, y + 6.0, come)), ease(along(at, 0.1, 0.12)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_news_are_of_this_version_or_of_one_before_it() {
        let own = include_str!("../../../sonari-bin/Cargo.toml");
        let own = own.lines().find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"')).and_then(Version::parse);
        assert!(own.is_some_and(|own| OF <= own), "{OF} {own:?}");
    }

    #[test]
    fn what_moves_ends_where_it_stays() {
        assert_eq!((ease(0.0), ease(1.0), spring(1.0), carried(0.0), carried(1.0)), (0.0, 1.0, 1.0, 0.0, 1.0));
        assert!(spring(0.0).abs() < 1e-6 && (0..=100).all(|n| spring(n as f32 / 100.0) < 1.12), "a little past its place, no more");
    }

    #[test]
    fn one_picture_is_laid_on_another_in_part() {
        assert_eq!((blend(0xFF_102030, 0xFF_C0B0A0, 0), blend(0xFF_102030, 0xFF_C0B0A0, 256)), (0xFF_102030, 0xFF_C0B0A0));
        assert_eq!(blend(0xFF_000000, 0xFF_FFFFFF, 128), 0xFF_7F7F7F);
    }

    /// Each picture is the same from [`STILL`] on, and draws nothing out of its stage.
    #[test]
    fn a_picture_is_still_in_the_end_and_keeps_to_its_stage() {
        let mut text = TextEngine::from_system_fonts(&shell_ports::FontSourcePort::load_ui_fonts(&crate::finder_fonts::Win32FontSource));
        let plates = Plates::open(Language::PtBr);
        let (w, h, stage) = (420usize, 220usize, RectF::new(30.0, 20.0, 350.0, 170.0));
        for art in Art::ALL {
            let mut of = |at: f32| {
                let mut pixels = vec![0u32; w * h];
                let mut pens = Pens { text: &mut text, lang: Language::PtBr, plates: Some(&plates) };
                draw(&mut Canvas::new(&mut pixels, w, h), &mut pens, art, stage, at);
                pixels
            };
            let still = of(STILL);
            assert!(still == of(STILL + 5.0), "{art:?} goes on");
            assert!(still != of(0.0), "{art:?} does not move");
            let out = still.iter().enumerate().find(|&(n, &p)| p != 0 && !stage.contains((n % w) as f32 + 0.5, (n / w) as f32 + 0.5));
            assert!(out.is_none(), "{art:?} {out:?}");
        }
    }

    /// Every picture can be read, and is as large as what it is drawn for: twice, at most.
    #[test]
    fn the_pictures_are_read_and_have_two_pixels_to_a_dip() {
        for lang in [Language::PtBr, Language::FrFr] {
            let plates = Plates::open(lang);
            for plate in Plate::ALL {
                let (w, h) = match plate {
                    Plate::YearNight | Plate::YearFireworks => (Art::Year.size().0, NIGHT.0),
                    Plate::GlassLight | Plate::GlassDark | Plate::StartBare | Plate::Start => Art::Glass.size(),
                    Plate::FavSea | Plate::FavHills | Plate::FavSun => (ICON, ICON),
                    Plate::TabsPage => (PAGE_FROM.2, PAGE_FROM.3),
                    Plate::Pointer => (20.0, 26.0),
                    _ => Art::Words.size(),
                };
                let picture = plates.whole(plate).unwrap_or_else(|| panic!("{plate:?} is not read"));
                assert!((picture.width as f32 - w * 2.0).abs() <= 6.0 && (picture.height as f32 - h * 2.0).abs() <= 6.0, "{plate:?} {} {}", picture.width, picture.height);
                assert!((picture.width as f32 / picture.height as f32 - w / h).abs() < 0.02, "{plate:?} is not drawn as it is");
            }
        }
    }

    /// At its own size a picture is not touched, and at another it is made once.
    #[test]
    fn a_picture_is_made_once_at_each_size() {
        let plates = Plates::open(Language::EnUs);
        let own = plates.at(Plate::Words, (612, 352)).expect("words");
        assert!(Rc::ptr_eq(&own, &plates.at(Plate::Words, (612, 352)).expect("words")) && plates.sized.borrow().is_empty());
        let half = plates.at(Plate::Words, (306, 176)).expect("words");
        assert!(Rc::ptr_eq(&half, &plates.at(Plate::Words, (306, 176)).expect("words")));
        plates.at(Plate::Words, (459, 264));
        assert_eq!(plates.sized.borrow().len(), 1);
        assert!(Plates::default().at(Plate::Words, (1, 1)).is_none(), "none came");
    }
}
