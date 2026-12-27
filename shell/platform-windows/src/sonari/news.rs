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
use super::menu_marks::{self, Weight};

/// The version the page tells of. One that has nothing to tell leaves it as it is.
pub(super) const OF: Version = Version { major: 1, minor: 0, patch: 7 };

/// What has a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Art {
    Lighter,
    Warnings,
    Passwords,
    Devices,
    Select,
    Scripts,
}

impl Art {
    pub(super) const ALL: [Self; 6] = [
        Self::Lighter,
        Self::Warnings,
        Self::Passwords,
        Self::Devices,
        Self::Select,
        Self::Scripts,
    ];

    /// What it is called, and what there is to know of it.
    pub(super) fn words(self, t: &SonariStrings) -> (&'static str, &'static str) {
        match self {
            Self::Lighter => (t.news_lighter, t.news_lighter_text),
            Self::Warnings => (t.news_warnings, t.news_warnings_text),
            Self::Passwords => (t.news_passwords, t.news_passwords_text),
            Self::Devices => (t.news_devices, t.news_devices_text),
            Self::Select => (t.news_select, t.news_select_text),
            Self::Scripts => (t.news_scripts, t.news_scripts_text),
        }
    }

    /// How large its picture was made, in DIPs. Where there is more or less room it is as much
    /// larger or smaller.
    pub(super) const fn size(self) -> (f32, f32) {
        match self {
            Self::Lighter | Self::Devices => (624.0, 280.0),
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
        (Sign::Symbol(cup::ARROW_DOWN_CIRCLE), t.news_install),
        (Sign::Symbol(cup::MACWINDOW), t.news_empty),
        (Sign::Symbol(cup::ARROW_CLOCKWISE), t.news_crash),
        (Sign::Symbol(cup::DOC_ON_CLIPBOARD), t.news_report),
        (Sign::Symbol(cup::LIST_BULLET), t.news_lists),
        (Sign::Mark(WebIcon::Sliders), t.news_files),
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
    /// A narrower window, and the same window resized smoothly wider.
    LightNarrow,
    LightWide,
    /// A real toolbar over sunlit sailboats, for the security warning card.
    WarnBg,
    /// A real toolbar over sunlit succulents, for the saved passwords card.
    PassBg,
    /// A window with a studio microphone over a warm backdrop, for mic & camera selection.
    Studio,
    /// A real toolbar over the Amalfi coast, for mouse text selection.
    SelectBg,
    /// A real window with Arabic and styled Unicode tabs over a Moroccan courtyard, plus the shaped card.
    ScriptsBg,
    ScriptsCard,
}

impl Plate {
    const ALL: [Self; 8] = [
        Self::LightNarrow,
        Self::LightWide,
        Self::WarnBg,
        Self::PassBg,
        Self::Studio,
        Self::SelectBg,
        Self::ScriptsBg,
        Self::ScriptsCard,
    ];

    const fn bytes(self) -> &'static [u8] {
        match self {
            Self::LightNarrow => include_bytes!("news/lighter-narrow.jpg"),
            Self::LightWide => include_bytes!("news/lighter-wide.jpg"),
            Self::WarnBg => include_bytes!("news/warn-bg.jpg"),
            Self::PassBg => include_bytes!("news/pass-bg.jpg"),
            Self::Studio => include_bytes!("news/studio.jpg"),
            Self::SelectBg => include_bytes!("news/select-bg.jpg"),
            Self::ScriptsBg => include_bytes!("news/scripts-bg.jpg"),
            Self::ScriptsCard => include_bytes!("news/scripts-card.jpg"),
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
        Art::Lighter => Plate::LightNarrow,
        Art::Warnings => Plate::WarnBg,
        Art::Passwords => Plate::PassBg,
        Art::Devices => Plate::Studio,
        Art::Select => Plate::SelectBg,
        Art::Scripts => Plate::ScriptsBg,
    };
    set.put(canvas, whole, set.all(art), 0.0, 1.0);
    match art {
        Art::Lighter => lighter(canvas, &set, at),
        Art::Warnings => warnings(canvas, pens, &set, at),
        Art::Passwords => passwords(canvas, pens, &set, at),
        Art::Devices => devices(canvas, pens, &set, at),
        Art::Select => select_text(canvas, pens, &set, at),
        Art::Scripts => scripts(canvas, &set, at),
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

fn fit_centered(canvas: &mut Canvas<'_>, text: &mut TextEngine, say: &str, middle: (f32, f32), (room, size): (f32, f32), (face, ink): (FontFace, u32)) {
    let scaled = size * (room / text.measure_width(say, face, size).max(1.0)).min(1.0);
    text.draw_text_centered(canvas, say, RectF::new(middle.0 - room, middle.1 - scaled, room * 2.0, scaled * 2.0), face, scaled, ink);
}

// ----- Lighter and smoother resizing -----

/// Where the window grows from (narrow right edge -> wide right edge), in DIPs.
const GROW_FROM: f32 = 434.0;
const GROW_TO: f32 = 602.0;

/// The window glides smoothly wider from its narrower size into its full width.
fn lighter(canvas: &mut Canvas<'_>, set: &Set<'_>, at: f32) {
    let whole = set.all(Art::Lighter);
    let p = ease(along(at, 0.30, 0.78));
    let edge = set.at(mix(GROW_FROM, GROW_TO, p), 0.0).0.round();
    let shift = ((GROW_TO - GROW_FROM) * set.k * (1.0 - p)).round();
    let clip = RectF::new(whole.x, whole.y, (edge - whole.x).max(0.0), whole.height);
    let mut inside = canvas.with_clip(ClipRect::from_rect_f(clip));
    set.put(&mut inside, Plate::LightWide, RectF::new(whole.x - shift, whole.y, whole.width, whole.height), 0.0, ease(along(at, 0.30, 0.14)));
    set.put(canvas, Plate::LightWide, whole, 0.0, ease(along(at, 0.85, 0.35)));
}

// ----- Own security warning page -----

const WARN_CARD: (f32, f32, f32, f32) = (44.0, 58.0, 218.0, 96.0);

/// Sonari's own security warning card rises in and highlights Go Back.
fn warnings(canvas: &mut Canvas<'_>, pens: &mut Pens<'_>, set: &Set<'_>, at: f32) {
    let (t, k) = (sonari_strings_in(pens.lang), set.k);
    let rect = set.rect((WARN_CARD.0, WARN_CARD.1), (WARN_CARD.2, WARN_CARD.3));
    let (layer, inner) = padded(rect, (SHADOW_PAD * 0.5 * k).ceil());
    let pose = Pose {
        seen: ease(along(at, 0.15, 0.25)),
        size: 1.0,
        from: (0.0, 0.0),
        off: (0.0, 44.0 * k * (1.0 - spring(along(at, 0.15, 0.58)))),
    };
    let blue = pens.palette.blue;
    let give = 1.0 - 0.05 * (along(at, 0.95, 0.35) * std::f32::consts::PI).sin();
    let lit = ease(along(at, 0.90, 0.25));
    piece(canvas, layer, &pose, |canvas| {
        panel_shadow(canvas, inner, 16.0 * k, false, k);
        canvas.fill_rounded_rect(inner, 16.0 * k, 0xFF_FFFFFF);
        // Amber warning circle badge at top center
        let badge = RectF::new(inner.center_x() - 12.0 * k, inner.y + 11.0 * k, 24.0 * k, 24.0 * k);
        canvas.fill_rounded_rect(badge, 12.0 * k, 0xFF_FF9500);
        fit_centered(canvas, pens.text, "!", (badge.center_x(), badge.center_y() + 0.5 * k), (16.0 * k, 15.0 * k), (FontFace::Bold, 0xFF_FFFFFF));
        fit_centered(canvas, pens.text, t.news_warn_card, (inner.center_x(), inner.y + 49.0 * k), ((WARN_CARD.2 - 24.0) * k, 12.5 * k), (FontFace::Semibold, 0xFF_1C1C1E));
        // Prominent Go Back button
        let (bw, bh) = (116.0 * k * give, 25.0 * k * give);
        let btn = RectF::new(inner.center_x() - bw * 0.5, inner.y + 74.0 * k - bh * 0.5, bw, bh);
        let bg = if lit > 0.0 { blue } else { 0xFF_ECECF0 };
        canvas.fill_rounded_rect(btn, 8.0 * k * give, 0xFF_E6E8EE);
        canvas.fill_rounded_rect(btn, 8.0 * k * give, with_alpha(bg, 0.72 + 0.28 * lit));
        fit_centered(canvas, pens.text, t.news_warn_back, (btn.center_x(), btn.center_y()), ((bw - 14.0 * k).max(1.0), 11.5 * k * give), (FontFace::Semibold, 0xFF_FFFFFF));
    });
}

// ----- Saved passwords, one by one -----

const PASS_CARD: (f32, f32, f32, f32) = (40.0, 58.0, 226.0, 96.0);

/// A saved-password card opens, reveals the password cleanly, and highlights Copy.
fn passwords(canvas: &mut Canvas<'_>, pens: &mut Pens<'_>, set: &Set<'_>, at: f32) {
    let (t, k) = (sonari_strings_in(pens.lang), set.k);
    let rect = set.rect((PASS_CARD.0, PASS_CARD.1), (PASS_CARD.2, PASS_CARD.3));
    let (layer, inner) = padded(rect, (SHADOW_PAD * 0.5 * k).ceil());
    let pose = Pose {
        seen: ease(along(at, 0.18, 0.25)),
        size: 1.0,
        from: (0.0, 0.0),
        off: (0.0, 42.0 * k * (1.0 - spring(along(at, 0.18, 0.58)))),
    };
    let blue = pens.palette.blue;
    let reveal = ease(along(at, 0.78, 0.34));
    let give = 1.0 - 0.05 * (along(at, 1.05, 0.35) * std::f32::consts::PI).sin();
    piece(canvas, layer, &pose, |canvas| {
        panel_shadow(canvas, inner, 16.0 * k, false, k);
        canvas.fill_rounded_rect(inner, 16.0 * k, 0xFF_FFFFFF);
        // Header row: colored icon tile + site name
        let tile = RectF::new(inner.x + 14.0 * k, inner.y + 13.0 * k, 22.0 * k, 22.0 * k);
        canvas.fill_rounded_rect(tile, 6.0 * k, blue);
        fit_centered(canvas, pens.text, "C", (tile.center_x(), tile.center_y()), (16.0 * k, 12.0 * k), (FontFace::Bold, 0xFF_FFFFFF));
        let site_r = RectF::new(tile.right() + 9.0 * k, inner.y + 13.0 * k, (PASS_CARD.2 - 58.0) * k, 22.0 * k);
        pens.text.draw_text_in_rect(canvas, t.news_pass_site, site_r, FontFace::Semibold, 12.5 * k, 0xFF_1C1C1E);
        // Password field + Copy pill
        let field = RectF::new(inner.x + 14.0 * k, inner.y + 48.0 * k, 124.0 * k, 32.0 * k);
        canvas.fill_rounded_rect(field, 9.0 * k, 0xFF_F2F3F7);
        if reveal < 1.0 {
            fit_centered(canvas, pens.text, t.news_pass_dots, (field.center_x(), field.center_y()), (108.0 * k, 13.0 * k), (FontFace::Semibold, with_alpha(0xFF_3C3C42, 1.0 - reveal)));
        }
        if reveal > 0.0 {
            fit_centered(canvas, pens.text, t.news_pass_sample, (field.center_x(), field.center_y()), (108.0 * k, 12.0 * k), (FontFace::Semibold, with_alpha(0xFF_1C1C1E, reveal)));
        }
        let (bw, bh) = (66.0 * k * give, 32.0 * k * give);
        let btn = RectF::new(field.right() + 8.0 * k + (66.0 * k - bw) * 0.5, field.center_y() - bh * 0.5, bw, bh);
        canvas.fill_rounded_rect(btn, 9.0 * k * give, 0xFF_ECECF0);
        canvas.fill_rounded_rect(btn, 9.0 * k * give, with_alpha(blue, reveal));
        for (ink, a) in [(0xFF_3C3C42, 1.0 - reveal), (0xFF_FFFFFF, reveal)] {
            if a > 0.0 {
                fit_centered(canvas, pens.text, t.news_pass_copy, (btn.center_x(), btn.center_y()), ((bw - 10.0 * k).max(1.0), 11.5 * k * give), (FontFace::Semibold, with_alpha(ink, a)));
            }
        }
    });
}

// ----- Microphone and Camera chooser -----

const DEV_PANEL: (f32, f32, f32, f32) = (156.0, 62.0, 266.0, 148.0);

/// Floating Sonari site panel opens from the button before the address and selects the studio mic.
fn devices(canvas: &mut Canvas<'_>, pens: &mut Pens<'_>, set: &Set<'_>, at: f32) {
    let (t, k) = (sonari_strings_in(pens.lang), set.k);
    let rect = set.rect((DEV_PANEL.0, DEV_PANEL.1), (DEV_PANEL.2, DEV_PANEL.3));
    let (layer, inner) = padded(rect, (SHADOW_PAD * 0.74 * k).ceil());
    let anchor = set.at(198.0, 56.0);
    let blue = pens.palette.blue;
    let pick = ease(along(at, 0.78, 0.42));
    piece(canvas, layer, &Pose::opening(at, 0.22, anchor), |canvas| {
        panel_body(canvas, inner, 16.0 * k, false, 0.74 * k);
        let pad = 16.0 * k;
        let row_w = inner.width - pad * 2.0;
        // Row 1: Microphone + selectable device pill
        let mic_lbl = RectF::new(inner.x + pad, inner.y + 14.0 * k, row_w, 16.0 * k);
        pens.text.draw_text_in_rect(canvas, t.news_mic_label, mic_lbl, FontFace::Semibold, 11.5 * k, 0xFF_6E6E73);
        let r1 = RectF::new(inner.x + pad, inner.y + 34.0 * k, row_w, 34.0 * k);
        canvas.fill_rounded_rect(r1, 10.0 * k, 0xFF_F0F1F5);
        canvas.fill_rounded_rect(r1, 10.0 * k, with_alpha(blue, 0.14 * pick));
        let dot1 = RectF::new(r1.x + 11.0 * k, r1.center_y() - 5.0 * k, 10.0 * k, 10.0 * k);
        canvas.fill_rounded_rect(dot1, 5.0 * k, if pick > 0.4 { blue } else { 0xFF_AEAEB2 });
        let txt1 = RectF::new(dot1.right() + 9.0 * k, r1.y + 8.0 * k, row_w - 58.0 * k, 18.0 * k);
        pens.text.draw_text_in_rect(canvas, t.news_dev_studio, txt1, FontFace::Semibold, 12.5 * k, 0xFF_1C1C1E);
        if pick > 0.0 {
            let chk = RectF::new(r1.right() - 28.0 * k, r1.center_y() - 9.0 * k, 18.0 * k, 18.0 * k);
            canvas.fill_rounded_rect(chk, 9.0 * k, with_alpha(blue, pick));
            fit_centered(canvas, pens.text, "✓", (chk.center_x(), chk.center_y()), (14.0 * k, 11.0 * k), (FontFace::Bold, with_alpha(0xFF_FFFFFF, pick)));
        }
        // Row 2: Camera + device pill
        let cam_lbl = RectF::new(inner.x + pad, inner.y + 80.0 * k, row_w, 16.0 * k);
        pens.text.draw_text_in_rect(canvas, t.news_cam_label, cam_lbl, FontFace::Semibold, 11.5 * k, 0xFF_6E6E73);
        let r2 = RectF::new(inner.x + pad, inner.y + 100.0 * k, row_w, 34.0 * k);
        canvas.fill_rounded_rect(r2, 10.0 * k, 0xFF_F0F1F5);
        let dot2 = RectF::new(r2.x + 11.0 * k, r2.center_y() - 5.0 * k, 10.0 * k, 10.0 * k);
        canvas.fill_rounded_rect(dot2, 5.0 * k, 0xFF_34C759);
        let txt2 = RectF::new(dot2.right() + 9.0 * k, r2.y + 8.0 * k, row_w - 40.0 * k, 18.0 * k);
        pens.text.draw_text_in_rect(canvas, t.news_dev_cam, txt2, FontFace::Semibold, 12.5 * k, 0xFF_1C1C1E);
    });
}

// ----- Select text with the mouse -----

const SEL_PILL: (f32, f32, f32, f32) = (34.0, 74.0, 238.0, 44.0);

/// Sweeps a crisp selection across the address text in the toolbar and a close-up floating address pill.
fn select_text(canvas: &mut Canvas<'_>, pens: &mut Pens<'_>, set: &Set<'_>, at: f32) {
    let (t, k) = (sonari_strings_in(pens.lang), set.k);
    let blue = pens.palette.blue;
    let sweep = ease(along(at, 0.42, 0.85));
    // Highlight on the real toolbar address (`amalfi.example` at 157..215 DIPs)
    if sweep > 0.0 {
        let tb = set.rect((157.0, 10.0), (58.0 * sweep, 13.0));
        canvas.fill_rounded_rect(tb, 3.0 * k, with_alpha(blue, 0.28));
    }
    // Floating close-up address pill over the sunlit town
    let rect = set.rect((SEL_PILL.0, SEL_PILL.1), (SEL_PILL.2, SEL_PILL.3));
    let (layer, inner) = padded(rect, (SHADOW_PAD * 0.5 * k).ceil());
    piece(canvas, layer, &Pose::opening(at, 0.16, set.at(186.0, 28.0)), |canvas| {
        panel_shadow(canvas, inner, 22.0 * k, false, k);
        canvas.fill_rounded_rect(inner, 22.0 * k, 0xFF_FFFFFF);
        let say = t.news_select_addr;
        let font = 13.5 * k;
        let tw = pens.text.measure_width(say, FontFace::Semibold, font).min((SEL_PILL.2 - 36.0) * k);
        let tx = inner.center_x() - tw * 0.5;
        if sweep > 0.0 {
            let sw = (tw * sweep).max(2.0 * k);
            let sel = RectF::new(tx - 3.0 * k, inner.center_y() - 10.5 * k, sw + 6.0 * k, 21.0 * k);
            canvas.fill_rounded_rect(sel, 5.0 * k, with_alpha(blue, 0.24));
            let caret = RectF::new(tx + sw + 2.0 * k, inner.center_y() - 10.5 * k, (1.8 * k).max(1.5), 21.0 * k);
            canvas.fill_rounded_rect(caret, 1.0 * k, blue);
        }
        fit_centered(canvas, pens.text, say, (inner.center_x(), inner.center_y()), ((SEL_PILL.2 - 34.0) * k, 13.5 * k), (FontFace::Semibold, 0xFF_1C1C1E));
    });
}

// ----- Arabic, Hebrew, Hindi, Thai & styled titles -----

const RTL_CARD: (f32, f32, f32, f32) = (43.0, 74.0, 220.0, 82.0);

/// Floating shaped-script card glides smoothly over the Moroccan courtyard window.
fn scripts(canvas: &mut Canvas<'_>, set: &Set<'_>, at: f32) {
    let up = spring(along(at, 0.25, 0.72));
    let pose = Pose {
        seen: ease(along(at, 0.25, 0.22)),
        size: 1.0,
        from: (0.0, 0.0),
        off: (0.0, 44.0 * set.k * (1.0 - up)),
    };
    lay(canvas, set, Plate::ScriptsCard, set.rect((RTL_CARD.0, RTL_CARD.1), (RTL_CARD.2, RTL_CARD.3)), (12.0, 0.7), &pose);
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
        assert!(plates.at(Plate::Studio, (1, 1)).is_some());
        let here = plates.here.get().expect("they came");
        let all = [
            Art::Lighter.size(),
            Art::Lighter.size(),
            Art::Warnings.size(),
            Art::Passwords.size(),
            Art::Devices.size(),
            Art::Select.size(),
            Art::Scripts.size(),
            (RTL_CARD.2, RTL_CARD.3),
        ];
        for ((plate, picture), (w, h)) in Plate::ALL.into_iter().zip(here).zip(all) {
            let picture = picture.as_ref().unwrap_or_else(|| panic!("{plate:?} is not read"));
            assert!((picture.width as f32 - w * 2.0).abs() <= 17.0 && (picture.height as f32 - h * 2.0).abs() <= 17.0, "{plate:?} {} {}", picture.width, picture.height);
            assert!((picture.width as f32 / picture.height as f32 - w / h).abs() < 0.02, "{plate:?} is not drawn as it is");
        }
    }

    /// At its own size a picture is not touched, and at another it is made once.
    #[test]
    fn a_picture_is_made_once_at_each_size() {
        let plates = Plates::open();
        let own = plates.at(Plate::SelectBg, (612, 352)).expect("select-bg");
        assert!(Rc::ptr_eq(&own, &plates.at(Plate::SelectBg, (612, 352)).expect("select-bg")) && plates.sized.borrow().is_empty());
        let half = plates.at(Plate::SelectBg, (306, 176)).expect("select-bg");
        assert!(Rc::ptr_eq(&half, &plates.at(Plate::SelectBg, (306, 176)).expect("select-bg")));
        plates.at(Plate::SelectBg, (459, 264));
        assert_eq!(plates.sized.borrow().len(), 1);
        assert!(Plates::default().at(Plate::SelectBg, (1, 1)).is_none(), "none came");
    }
}
