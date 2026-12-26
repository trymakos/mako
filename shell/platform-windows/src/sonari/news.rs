//! What is new in this version, for the page of the welcome screen that tells it once after an
//! update: what is told, and the picture of each thing. They are photographs and what Sonari itself
//! shows over them, taken of its own windows (`news/`); what is said on them is written here, in the
//! person's language. A picture moves a little when it is first seen, and is still from then on.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::thread::JoinHandle;

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::with_alpha;
use mako_ui::cupertino as cup;
use mako_ui::geom::RectF;
use mako_ui::icons::SymbolAtlas;
use mako_ui::text::{FontFace, TextEngine};
use mako_ui::tokens::ThemeTokens;
use shell_core::i18n::sonari_strings_in;
use shell_core::sonari::update::Version;
use shell_core::{IconBitmap, Language, SonariStrings};
use shell_ui::WebIcon;

use super::glass::{SHADOW_PAD, panel_body, panel_shadow};
use super::listen_bar;
use super::menu_marks::{self, Weight};

/// The version the page tells of. One that has nothing to tell leaves it as it is.
pub(super) const OF: Version = Version { major: 1, minor: 0, patch: 6 };

/// What has a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Art {
    Halves,
    Hide,
    Under,
    Listen,
    Cookies,
    Whole,
}

impl Art {
    pub(super) const ALL: [Self; 6] = [Self::Halves, Self::Hide, Self::Under, Self::Listen, Self::Cookies, Self::Whole];

    /// What it is called, and what there is to know of it.
    pub(super) fn words(self, t: &SonariStrings) -> (&'static str, &'static str) {
        match self {
            Self::Halves => (t.news_halves, t.news_halves_text),
            // As the menu has them, which is where they are.
            Self::Hide => (t.hide_items.trim_end_matches([' ', '…']), t.news_hide_text),
            Self::Under => (t.news_under, t.news_under_text),
            Self::Listen => (t.listen, t.news_listen_text),
            Self::Cookies => (t.news_cookies, t.news_cookies_text),
            Self::Whole => (t.news_whole, t.news_whole_text),
        }
    }

    /// How large its picture was made, in DIPs. Where there is more or less room it is as much
    /// larger or smaller.
    pub(super) const fn size(self) -> (f32, f32) {
        match self {
            Self::Halves | Self::Listen => (624.0, 280.0),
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
pub(super) const STILL: f32 = 1.9;

/// The rest, each a line with a symbol before it.
pub(super) fn rest(t: &SonariStrings) -> [(Sign, &'static str); 6] {
    [
        (Sign::Mark(WebIcon::Sliders), t.news_keys),
        (Sign::Symbol(cup::RECTANGLE_DOCK), t.news_taskbar),
        (Sign::Symbol(cup::PLUS_SQUARE_ON_SQUARE), t.news_order),
        (Sign::Symbol(cup::LIST_BULLET), t.news_short),
        (Sign::Symbol(cup::PHOTO), t.news_once),
        (Sign::Symbol(cup::MACWINDOW), t.news_press),
    ]
}

/// What stands before a line of the rest: a symbol of the font's, or a mark of the browser's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Sign {
    Symbol(char),
    Mark(WebIcon),
}

impl Sign {
    pub(super) fn draw(self, canvas: &mut Canvas<'_>, glyphs: &mut SymbolAtlas, middle: (f32, f32), argb: u32, s: f32) {
        match self {
            Self::Symbol(symbol) => canvas.blit_centered_mask(glyphs.mask(symbol, (18.0 * s).round() as u32), middle.0, middle.1, argb),
            Self::Mark(icon) => mark(canvas, icon, middle, menu_marks::ROOM * s, argb),
        }
    }
}

/// A picture, or a piece of one that comes to its place by itself. Each has two pixels to a DIP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plate {
    /// A window with one page, and with another beside it.
    One,
    Two,
    /// A page, and the same with an advertisement over it.
    Bare,
    Ad,
    /// The top of a page, and what is there once it scrolled.
    Above,
    Below,
    /// A window over a wall, with room under its toolbar for the bar and in its sky for what is read.
    Cape,
    Oven,
    Reef,
    /// A window with the top of a page, and all of that page.
    Seen,
    Saved,
}

impl Plate {
    const ALL: [Self; 11] = [
        Self::One,
        Self::Two,
        Self::Bare,
        Self::Ad,
        Self::Above,
        Self::Below,
        Self::Cape,
        Self::Oven,
        Self::Reef,
        Self::Seen,
        Self::Saved,
    ];

    const fn bytes(self) -> &'static [u8] {
        match self {
            Self::One => include_bytes!("news/split-one.jpg"),
            Self::Two => include_bytes!("news/split-two.jpg"),
            Self::Bare => include_bytes!("news/hide-bare.jpg"),
            Self::Ad => include_bytes!("news/hide-ad.jpg"),
            Self::Above => include_bytes!("news/under-above.jpg"),
            Self::Below => include_bytes!("news/under-below.jpg"),
            Self::Cape => include_bytes!("news/cape.jpg"),
            Self::Oven => include_bytes!("news/cookies.jpg"),
            Self::Reef => include_bytes!("news/reef.jpg"),
            Self::Seen => include_bytes!("news/page-seen.jpg"),
            Self::Saved => include_bytes!("news/page-saved.jpg"),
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
    pub(super) fn open() -> Self {
        let all = || Plate::ALL.into_iter().map(|plate| super::image::decode_away(plate.bytes(), u32::MAX)).collect();
        let coming = std::thread::Builder::new().name("sonari-news".into()).spawn(all).ok();
        Self { coming: Cell::new(coming), ..Self::default() }
    }

    /// `plate` at `(w, h)` pixels. None where it could not be read.
    fn at(&self, plate: Plate, (w, h): (u32, u32)) -> Option<Rc<IconBitmap>> {
        let here = self.here.get_or_init(|| {
            let all = self.coming.take().and_then(|coming| coming.join().ok()).unwrap_or_default();
            all.into_iter().map(|one| one.map(Rc::new)).collect()
        });
        let whole = here.get(Plate::ALL.iter().position(|&one| one == plate)?)?.as_ref()?;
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
    pub palette: &'a ThemeTokens,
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
    let whole = match art {
        Art::Halves => Plate::One,
        Art::Hide => Plate::Bare,
        Art::Under => Plate::Above,
        Art::Listen => Plate::Cape,
        Art::Cookies => Plate::Oven,
        Art::Whole => Plate::Reef,
    };
    set.put(canvas, whole, set.all(art), 0.0, 1.0);
    match art {
        Art::Halves => halves(canvas, &set, at),
        Art::Hide => hide(canvas, pens, &set, at),
        Art::Under => under(canvas, &set, at),
        Art::Listen => listen(canvas, pens, &set, at),
        Art::Cookies => cookies(canvas, pens, &set, at),
        Art::Whole => whole_page(canvas, &set, at),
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

/// `rect` with `pad` more on each side of it, and where `rect` is on a layer of that size.
fn padded(rect: RectF, pad: f32) -> (RectF, RectF) {
    let layer = RectF::new(rect.x - pad, rect.y - pad, rect.width + pad * 2.0, rect.height + pad * 2.0);
    (layer, RectF::new(pad, pad, rect.width, rect.height))
}

fn mark(canvas: &mut Canvas<'_>, icon: WebIcon, (cx, cy): (f32, f32), size: f32, argb: u32) {
    let s = size / menu_marks::ROOM;
    let side = menu_marks::room(s);
    let corner = |middle: f32| (middle - side as f32 * 0.5).round() as i32;
    canvas.blit_alpha_mask(&menu_marks::mask(icon, Weight::Menu, s), side, side, corner(cx), corner(cy), argb);
}

/// Draws `plate` at `rect` as one of the browser's floating panels, its corners as round as `round`
/// and it drawn `size` times as large as the browser does.
fn lay(canvas: &mut Canvas<'_>, set: &Set<'_>, plate: Plate, rect: RectF, (round, size): (f32, f32), pose: &Pose) {
    let (radius, s) = (round * set.k, size * set.k);
    let (layer, inner) = padded(rect, (SHADOW_PAD * s).ceil());
    piece(canvas, layer, pose, |canvas| {
        panel_shadow(canvas, inner, radius, false, s);
        set.put(canvas, plate, inner, radius, 1.0);
    });
}

// ----- Two pages side by side -----

/// Where the page that comes in is, in the picture.
const BESIDE: (f32, f32, f32, f32) = (313.0, 81.0, 278.0, 199.0);

/// A page opens in the other half of the window, and the one there makes room.
fn halves(canvas: &mut Canvas<'_>, set: &Set<'_>, at: f32) {
    let whole = set.all(Art::Halves);
    let left = (BESIDE.2 * set.k * (1.0 - ease(along(at, 0.35, 0.65)))).round();
    // Of the one that comes only its own half, and what it did not reach yet is the page there was.
    let half = set.rect((BESIDE.0, BESIDE.1), (BESIDE.2, BESIDE.3));
    let mut inside = canvas.with_clip(ClipRect::from_rect_f(RectF::new(half.x + left, half.y, (half.width - left).max(0.0), half.height)));
    set.put(&mut inside, Plate::Two, RectF::new(whole.x + left, whole.y, whole.width, whole.height), 0.0, ease(along(at, 0.35, 0.12)));
    set.put(canvas, Plate::Two, whole, 0.0, ease(along(at, 0.8, 0.35)));
}

// ----- What is hidden goes in dust -----

/// Where the advertisement is, and how round its corners are.
const AD: (f32, f32, f32, f32) = (47.5, 51.6, 211.0, 111.4);
/// How far into going, in milliseconds, the picture stays.
const HELD: f32 = 270.0;
/// How large a bit of dust is, and what the page's points are there.
const BIT: f32 = 1.5;
const AD_SIZE: f32 = 306.0 / 522.0;

/// A number for `v` that says nothing of it, as in `hide_items.js`.
fn mixed(v: u32) -> u32 {
    let s = v.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let w = ((s >> ((s >> 28) + 4)) ^ s).wrapping_mul(277_803_737);
    (w >> 22) ^ w
}

/// It is marked, and goes in the dust it goes in for real, held half gone.
fn hide(canvas: &mut Canvas<'_>, pens: &Pens<'_>, set: &Set<'_>, at: f32) {
    let (whole, ad) = (set.all(Art::Hide), set.rect((AD.0, AD.1), (AD.2, AD.3)));
    let t = HELD * ease(along(at, 0.75, 1.1));
    if t <= 0.0 {
        set.put(canvas, Plate::Ad, whole, 0.0, 1.0);
        let (layer, inner) = padded(ad, (4.0 * set.k).ceil());
        let (line, round) = ((1.5 * set.k).round().max(1.0), 9.0 * AD_SIZE * set.k);
        let pose = Pose { seen: ease(along(at, 0.2, 0.18)), size: 1.0, from: (0.0, 0.0), off: (0.0, 0.0) };
        let blue = pens.palette.blue;
        return piece(canvas, layer, &pose, |canvas| {
            canvas.fill_rounded_rect(inner, round, blue);
            let within = RectF::new(inner.x + line, inner.y + line, inner.width - line * 2.0, inner.height - line * 2.0);
            canvas.clear_rounded_rect(within, round - line);
            canvas.fill_rounded_rect(within, round - line, with_alpha(blue, 0.16));
        });
    }
    let Some(picture) = set.plate(Plate::Ad, whole) else {
        return;
    };
    let step = (BIT * set.k).round().max(2.0);
    let (wide, tall) = ((ad.width / step).ceil() as u32, (ad.height / step).ceil() as u32);
    let k = AD_SIZE * set.k;
    let (left, top) = ((ad.x - whole.x) as i32, (ad.y - whole.y) as i32);
    for n in 0..wide * tall {
        let any = |of: u32| (mixed(n * 4 + of) >> 8) as f32 / 16_777_216.0;
        let from = ((n % wide) as f32 * step, (n / wide) as f32 * step);
        let p = ((t - from.0 / ad.width * 240.0 - any(0) * 140.0) / 480.0).clamp(0.0, 1.0);
        let gone = p * p;
        let side = (step * (1.0 - p * 0.6)).round().max(1.0) as i32;
        let x = ad.x + from.0 + k * ((14.0 + any(1) * 64.0) * gone + (any(3) * 6.0 + p * 5.0).sin() * 5.0 * p);
        let y = ad.y + from.1 - k * (8.0 + any(2) * 52.0) * gone;
        let kept = ((1.0 - gone) * 256.0) as u32;
        for (dy, dx) in (0..side).flat_map(|dy| (0..side).map(move |dx| (dy, dx))) {
            let (px, py) = (from.0 as i32 + dx * step as i32 / side, from.1 as i32 + dy * step as i32 / side);
            if px as f32 >= ad.width || py as f32 >= ad.height {
                continue;
            }
            let (px, py) = ((left + px).clamp(0, picture.width as i32 - 1), (top + py).clamp(0, picture.height as i32 - 1));
            let pixel = picture.bgra_premul[(py * picture.width as i32 + px) as usize];
            let premul = [24, 16, 8, 0].into_iter().fold(0, |all, shift| all | ((((pixel >> shift) & 0xFF) * kept) >> 8) << shift);
            canvas.blend_pixel(x.round() as i32 + dx, y.round() as i32 + dy, premul);
        }
    }
}

// ----- The page under the toolbar -----

/// Where the page begins in the picture, and how far it goes up.
const PAGE: (f32, f32) = (18.0, 60.72);
const ROLLED: f32 = 111.8;

/// The page scrolls, and is seen through the toolbar it goes under.
fn under(canvas: &mut Canvas<'_>, set: &Set<'_>, at: f32) {
    let whole = set.all(Art::Under);
    let p = along(at, 0.3, 1.3);
    let far = (ROLLED * set.k).round();
    let up = (far * p * p * (3.0 - 2.0 * p)).round();
    let (x, top) = (set.at(PAGE.0, 0.0).0.round(), set.at(0.0, PAGE.1).1.round());
    for (plate, off) in [(Plate::Above, -up), (Plate::Below, far - up)] {
        // Of the one that comes only its page, below what is still seen of the other.
        let from = top + off.max(0.0);
        let mut page = canvas.with_clip(ClipRect::from_rect_f(RectF::new(x, from, whole.right() - x, (whole.bottom() - from).max(0.0))));
        set.put(&mut page, plate, RectF::new(whole.x, whole.y + off, whole.width, whole.height), 0.0, 1.0);
    }
    let mut bar = canvas.with_clip(ClipRect::from_rect_f(RectF::new(whole.x, whole.y, whole.width, top - whole.y)));
    set.put(&mut bar, Plate::Below, whole, 0.0, ease(along(at, 0.45, 0.7)));
}

// ----- A page read out loud -----

/// How large the window of the picture is, and where its page is.
const WINDOW: f32 = 0.74;
const CAPE: (f32, f32, f32, f32) = (23.4, 58.5, 577.2, 221.5);
/// Where what is read is, a line's height, and how large its letters are.
const STORY: (f32, f32, f32, f32) = (48.0, 120.0, 416.0, 38.0);
const STORY_FONT: f32 = 32.0;

/// The bar comes, and the words are marked as they are said.
fn listen(canvas: &mut Canvas<'_>, pens: &mut Pens<'_>, set: &Set<'_>, at: f32) {
    let t = sonari_strings_in(pens.lang);
    let lines: Vec<&str> = t.news_story.split('\n').collect();
    let widest = lines.iter().map(|line| pens.text.measure_width(line, FontFace::Bold, STORY_FONT * set.k)).fold(1.0, f32::max);
    let font = STORY_FONT * set.k * (STORY.2 * set.k / widest).min(1.0);
    let words = lines.iter().map(|line| line.split(' ').count()).sum::<usize>();
    let said = (at > 0.55).then(|| ((along(at, 0.55, 1.25) * words as f32) as usize).min(words - 1));
    let mut nth = 0;
    for (n, line) in lines.iter().enumerate() {
        let (left, top) = set.at(STORY.0, STORY.1 + STORY.3 * n as f32);
        let mut from = 0;
        for word in line.split(' ') {
            if said == Some(nth) {
                let spoken = word.trim_end_matches(['.', ',']);
                let x = pens.text.measure_width(&line[..from], FontFace::Bold, font);
                let wide = pens.text.measure_width(spoken, FontFace::Bold, font);
                let mark = RectF::new((left + x - 5.0 * set.k).round(), top.round(), (wide + 10.0 * set.k).round(), (STORY.3 * set.k).round());
                canvas.fill_rounded_rect(mark, 7.0 * set.k, with_alpha(ThemeTokens::light().blue, 0.92));
            }
            from += word.len() + 1;
            nth += 1;
        }
        let rect = RectF::new(left, top, STORY.2 * set.k + 4.0, STORY.3 * set.k);
        pens.text.draw_text_in_rect(canvas, line, rect, FontFace::Bold, font, 0xFF_FFFFFF);
    }
    // The window is by day whatever the theme is.
    let (palette, s) = (ThemeTokens::light(), WINDOW * set.k);
    let geom = listen_bar::geometry(pens.text, t, set.rect((CAPE.0, CAPE.1), (CAPE.2, CAPE.3)), s);
    let top = (geom.layer.center_x(), geom.layer.y);
    piece(canvas, geom.layer, &Pose::opening(at, 0.2, top), |canvas| {
        panel_body(canvas, geom.bar, (geom.bar.height * 0.5).round(), false, s);
        listen_bar::draw(canvas, pens.text, t, (false, 100), None, &geom, &palette, s);
    });
}

// ----- A notice about cookies -----

/// Where it is, and in it its words and its two buttons.
const NOTICE: (f32, f32, f32, f32) = (87.0, 92.0, 206.0, 74.0);
const NOTICE_WORDS: (f32, f32) = (21.0, 13.0);
const NOTICE_BUTTON: (f32, f32, f32) = (38.0, 88.0, 25.0);

/// It comes up, and is refused.
fn cookies(canvas: &mut Canvas<'_>, pens: &mut Pens<'_>, set: &Set<'_>, at: f32) {
    let (t, k) = (sonari_strings_in(pens.lang), set.k);
    let rect = set.rect((NOTICE.0, NOTICE.1), (NOTICE.2, NOTICE.3));
    let (layer, inner) = padded(rect, (SHADOW_PAD * 0.5 * k).ceil());
    let pose = Pose { seen: ease(along(at, 0.15, 0.25)), size: 1.0, from: (0.0, 0.0), off: (0.0, 50.0 * k * (1.0 - spring(along(at, 0.15, 0.6)))) };
    let (palette, pressed) = (ThemeTokens::light(), ease(along(at, 1.0, 0.2)));
    // It gives a little under the press.
    let give = 1.0 - 0.05 * (along(at, 0.95, 0.35) * std::f32::consts::PI).sin();
    piece(canvas, layer, &pose, |canvas| {
        panel_shadow(canvas, inner, 16.0 * k, false, k);
        canvas.fill_rounded_rect(inner, 16.0 * k, 0xFF_FFFFFF);
        let mut words = |canvas: &mut Canvas<'_>, say: &str, middle: (f32, f32), room: f32, size: f32, ink: u32| {
            let size = size * k;
            let size = size * (room / pens.text.measure_width(say, FontFace::Semibold, size).max(1.0)).min(1.0);
            pens.text.draw_text_centered(canvas, say, RectF::new(middle.0 - room, middle.1 - size, room * 2.0, size * 2.0), FontFace::Semibold, size, ink);
        };
        words(canvas, t.news_notice, (inner.center_x(), inner.y + NOTICE_WORDS.0 * k), (NOTICE.2 - 24.0) * k, NOTICE_WORDS.1, 0xFF_1C1C1E);
        let (y, wide, high) = NOTICE_BUTTON;
        for (say, side, lit, size) in [(t.news_accept, -1.0, 0.0, 1.0), (t.news_refuse, 1.0, pressed, give)] {
            let middle = (inner.center_x() + side * (wide + 9.0) * 0.5 * k, inner.y + (y + high * 0.5) * k);
            let (w, h) = (wide * k * size, high * k * size);
            let button = RectF::new(middle.0 - w * 0.5, middle.1 - h * 0.5, w, h);
            canvas.fill_rounded_rect(button, 8.0 * k * size, 0xFF_ECECF0);
            canvas.fill_rounded_rect(button, 8.0 * k * size, with_alpha(palette.blue, lit));
            for (ink, seen) in [(0xFF_3C3C42, 1.0 - lit), (0xFF_FFFFFF, lit)] {
                if seen > 0.0 {
                    words(canvas, say, middle, (wide - 12.0) * k, 12.0 * size, with_alpha(ink, seen));
                }
            }
        }
    });
}

// ----- The whole of a page -----

/// The window with the top of a page, and the page as it is saved.
const SEEN: (f32, f32, f32, f32) = (20.0, 33.0, 172.0, 110.25);
const SAVED: (f32, f32, f32, f32) = (210.0, 5.0, 74.5, 166.0);

/// All of the page comes out from under the window that shows its top.
fn whole_page(canvas: &mut Canvas<'_>, set: &Set<'_>, at: f32) {
    let out = spring(along(at, 0.35, 0.8));
    let pose = Pose { seen: ease(along(at, 0.35, 0.2)), size: 1.0, from: (0.0, 0.0), off: ((SEEN.0 + 60.0 - SAVED.0) * set.k * (1.0 - out), 0.0) };
    lay(canvas, set, Plate::Saved, set.rect((SAVED.0, SAVED.1), (SAVED.2, SAVED.3)), (4.0, 0.7), &pose);
    let still = Pose { seen: 1.0, size: 1.0, from: (0.0, 0.0), off: (0.0, 0.0) };
    lay(canvas, set, Plate::Seen, set.rect((SEEN.0, SEEN.1), (SEEN.2, SEEN.3)), (6.5, 0.7), &still);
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
        assert_eq!((ease(0.0), ease(1.0), spring(1.0)), (0.0, 1.0, 1.0));
        assert!(spring(0.0).abs() < 1e-6 && (0..=100).all(|n| spring(n as f32 / 100.0) < 1.12), "a little past its place, no more");
    }

    /// Each picture is the same from [`STILL`] on, and draws nothing out of its stage.
    #[test]
    fn a_picture_is_still_in_the_end_and_keeps_to_its_stage() {
        let mut text = TextEngine::from_system_fonts(&shell_ports::FontSourcePort::load_ui_fonts(&crate::finder_fonts::Win32FontSource));
        let (plates, palette) = (Plates::open(), ThemeTokens::dark());
        let (w, h, stage) = (420usize, 220usize, RectF::new(30.0, 20.0, 350.0, 170.0));
        for art in Art::ALL {
            let mut of = |at: f32| {
                let mut pixels = vec![0u32; w * h];
                let mut pens = Pens { text: &mut text, palette: &palette, lang: Language::PtBr, plates: Some(&plates) };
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
        let plates = Plates::open();
        assert!(plates.at(Plate::Cape, (1, 1)).is_some());
        let here = plates.here.get().expect("they came");
        let all = [Art::Halves, Art::Halves, Art::Hide, Art::Hide, Art::Under, Art::Under, Art::Listen, Art::Cookies, Art::Whole].map(Art::size);
        let pieces = [(SEEN.2, SEEN.3), (SAVED.2, SAVED.3)];
        for ((plate, picture), (w, h)) in Plate::ALL.into_iter().zip(here).zip(all.into_iter().chain(pieces)) {
            let picture = picture.as_ref().unwrap_or_else(|| panic!("{plate:?} is not read"));
            assert!((picture.width as f32 - w * 2.0).abs() <= 17.0 && (picture.height as f32 - h * 2.0).abs() <= 17.0, "{plate:?} {} {}", picture.width, picture.height);
            assert!((picture.width as f32 / picture.height as f32 - w / h).abs() < 0.02, "{plate:?} is not drawn as it is");
        }
    }

    /// At its own size a picture is not touched, and at another it is made once.
    #[test]
    fn a_picture_is_made_once_at_each_size() {
        let plates = Plates::open();
        let own = plates.at(Plate::Reef, (612, 352)).expect("the reef");
        assert!(Rc::ptr_eq(&own, &plates.at(Plate::Reef, (612, 352)).expect("the reef")) && plates.sized.borrow().is_empty());
        let half = plates.at(Plate::Reef, (306, 176)).expect("the reef");
        assert!(Rc::ptr_eq(&half, &plates.at(Plate::Reef, (306, 176)).expect("the reef")));
        plates.at(Plate::Reef, (459, 264));
        assert_eq!(plates.sized.borrow().len(), 1);
        assert!(Plates::default().at(Plate::Reef, (1, 1)).is_none(), "none came");
    }
}
