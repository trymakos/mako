//! The picture behind the Start Page with the glass of its widgets on it, made on a thread of its
//! own: decoded, cut to the window, softened and seen through the glass, it takes longer than a
//! frame has, and is made before the page is asked for. A widget that moves is then drawn again
//! where it was and where it is, on the window's own thread, which takes a millisecond or two.
//!
//! There is no such picture without its glass: nothing is shown in its place, not even for a frame.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use mako_ui::canvas::Canvas;
use mako_ui::geom::RectF;
use shell_core::sonari::settings::StartBackground;
use shell_core::sonari::start::{Material, WidgetLook};
use shell_core::{IconBitmap, ScreenRect};

use super::profile_marks;
use super::start_work::{Pattern, SourceKey};
use crate::app_kit::wallpaper::WallpaperProbe;
use crate::app_window::AppWakeHandle;
use crate::glass_plate::{self, GlassPlate, PlateLook, Slab};
use crate::mac_menu::Access;

/// The largest the picture is decoded, on a side.
const MOST_SIDE: u32 = 3840;
/// How far a page may outgrow the picture that stands in for its own, on each side, in DIPs.
const OUTGROWN: f32 = 64.0;
/// How long the decoded picture is kept for another size of the window, and the glass's pictures
/// once the page is no longer shown.
const SOURCE_KEPT: Duration = Duration::from_secs(10);

/// All the page's background is made from, without the glass on it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct CoverKey {
    pub source: SourceKey,
    /// How large the picture is made: the page at its largest.
    pub width: u32,
    pub height: u32,
    /// The page it is put on, in its middle across and from its top.
    pub page: (u32, u32),
    pub dark: bool,
    /// It is the darker dark look.
    pub deeper: bool,
    /// How far out of focus it is and how much it is dimmed, in hundredths.
    pub blur: u8,
    pub dim: u8,
}

/// A piece of glass on the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Piece {
    pub rect: RectF,
    /// Its corners' radius, in pixels.
    pub radius: f32,
    pub look: WidgetLook,
    /// Over those before it, which are seen through it.
    pub over: bool,
}

/// The glass on the page.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Glass {
    pub pieces: Vec<Piece>,
    pub scale: f32,
    /// What Windows asks of glass.
    pub access: Access,
}

/// All the backdrop is made from: with the same it would be the same again.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct BackdropKey {
    pub cover: CoverKey,
    pub glass: Glass,
}

/// The page's background with the glass of its widgets on it.
pub(super) struct Backdrop {
    pub picture: IconBitmap,
}

/// What came of a key: `None` when its picture is not known yet (the wallpaper is still read).
type Made = (BackdropKey, Option<Backdrop>);

#[derive(Default)]
struct State {
    wanted: Option<BackdropKey>,
    /// What the thread is making now.
    making: Option<BackdropKey>,
    made: Option<Made>,
    /// The page is shown: its widgets may move, so what is behind them is kept at hand.
    shown: bool,
    /// What is to be put behind the glass again, let go of while the page was not shown.
    warm: Option<CoverKey>,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    /// What draws the glass, and what it has behind it.
    studio: Mutex<Studio>,
}

#[derive(Default)]
struct Studio {
    plate: GlassPlate,
    behind: Option<CoverKey>,
    /// Pixels a DIP, of the page whose glass it was last.
    scale: f32,
}

pub(super) struct Maker {
    shared: Arc<Shared>,
    started: bool,
    wallpaper: WallpaperProbe,
    wake: AppWakeHandle,
}

impl Maker {
    pub(super) fn new(wallpaper: WallpaperProbe, wake: AppWakeHandle) -> Self {
        // Every window's glass is drawn with the same: this is for the first of them.
        glass_plate::warm();
        Self { shared: Arc::default(), started: false, wallpaper, wake }
    }

    fn start(&mut self) {
        if !self.started {
            let (shared, wallpaper, wake) = (self.shared.clone(), self.wallpaper.clone(), self.wake);
            self.started = std::thread::Builder::new()
                .name("sonari-backdrop".into())
                .spawn(move || work(&shared, |source, key| source_of(&wallpaper, source, key), || wake.wake()))
                .is_ok();
        }
    }

    /// Has the backdrop of `key` made, unless it is already; the window is woken when it is there.
    pub(super) fn ask(&mut self, key: &BackdropKey) {
        self.start();
        self.shared.ask(key);
    }

    /// Whether that of `key` is there to be taken.
    pub(super) fn has(&self, key: &BackdropKey) -> bool {
        self.shared.lock().made.as_ref().is_some_and(|(k, _)| k == key)
    }

    /// The backdrop of `key`, once it is made; with `wait`, as soon as it is.
    pub(super) fn take(&self, key: &BackdropKey, wait: bool) -> Option<Option<Backdrop>> {
        self.shared.take(key, wait && self.started)
    }

    /// One that was made for a page other than that of `key`, if any was.
    pub(super) fn take_other(&self, key: &BackdropKey) -> Option<(BackdropKey, Backdrop)> {
        self.shared.take_other(key)
    }

    /// The page is shown, on `cover`, or not any more: what its glass is drawn with is kept at
    /// hand while it is, and let go of a while after.
    pub(super) fn set_shown(&mut self, cover: Option<&CoverKey>) {
        let mut state = self.shared.lock();
        if state.shown == cover.is_some() {
            return;
        }
        state.shown = cover.is_some();
        state.warm = cover.cloned();
        drop(state);
        self.shared.changed.notify_all();
        if cover.is_some() {
            self.start();
        }
    }

    /// Has a page with the glass `was` on it drawn with `now`: only where they differ, which is told.
    /// `None` when what is behind is not at hand. It is had with [`take_redrawn`](Self::take_redrawn),
    /// after what can be done in the meantime.
    pub(super) fn redraw(&self, cover: &CoverKey, was: &Glass, now: &Glass) -> Option<Vec<RectF>> {
        let mut studio = self.shared.studio();
        if studio.behind.as_ref() != Some(cover) || (was.scale, was.access) != (now.scale, now.access) {
            return None;
        }
        let parts = apart(&was.pieces, &now.pieces, now.scale);
        let rects: Vec<ScreenRect> = parts.iter().map(|r| whole_pixels(*r)).collect();
        let (look, slabs) = slabs(now, cover.dark);
        if studio.plate.ask(&look, &slabs, &rects).is_err() {
            // The display is gone: all is made again, with another.
            studio.behind = None;
            return None;
        }
        Some(parts)
    }

    /// Puts what [`redraw`](Self::redraw) had drawn in `picture`, the page of `cover`. Not when another
    /// was drawn since, or the display went: `picture` is as it was then.
    pub(super) fn take_redrawn(&self, picture: &mut IconBitmap, cover: &CoverKey) -> bool {
        let mut studio = self.shared.studio();
        if studio.behind.as_ref() != Some(cover) {
            return false;
        }
        let done = studio.plate.take(&mut picture.bgra_premul);
        if done.is_err() {
            studio.behind = None;
        }
        done.is_ok_and(|done| done)
    }

    /// `part` of the page's background with `glass` over it: for a picture of widgets apart from the
    /// page. `None` when what is behind is not at hand.
    pub(super) fn alone(&self, cover: &CoverKey, glass: &Glass, part: RectF) -> Option<IconBitmap> {
        let mut studio = self.shared.studio();
        if studio.behind.as_ref() != Some(cover) {
            return None;
        }
        let part = whole_pixels(part);
        let (wide, high) = (cover.page.0 as i32, cover.page.1 as i32);
        if part.x < 0 || part.y < 0 || part.right() > wide || part.bottom() > high || part.is_empty() {
            return None;
        }
        let mut page = vec![0u32; wide as usize * high as usize];
        let (look, slabs) = slabs(glass, cover.dark);
        if studio.plate.draw(&mut page, &look, &slabs, &[part]).is_err() {
            studio.behind = None;
            return None;
        }
        let row = |y: i32| (y * wide + part.x) as usize..(y * wide + part.right()) as usize;
        let pixels = (part.y..part.bottom()).flat_map(|y| page[row(y)].iter().copied()).collect();
        Some(IconBitmap::new(part.width as u32, part.height as u32, pixels))
    }
}

impl Drop for Maker {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.changed.notify_all();
    }
}

fn whole_pixels(r: RectF) -> ScreenRect {
    let (x, y) = (r.x.floor() as i32, r.y.floor() as i32);
    ScreenRect::new(x, y, r.right().ceil() as i32 - x, r.bottom().ceil() as i32 - y)
}

/// Where a page with the pieces `was` is not one with `now`, each part once.
fn apart(was: &[Piece], now: &[Piece], scale: f32) -> Vec<RectF> {
    let mut parts: Vec<RectF> = Vec::new();
    let differ = was.iter().filter(|p| !now.contains(p)).chain(now.iter().filter(|p| !was.contains(p)));
    for piece in differ.filter(|p| p.look.material().is_glass()) {
        let by = GlassPlate::REACH * scale;
        let r = piece.rect;
        let mut part = RectF::new(r.x - by, r.y - by, r.width + by * 2.0, r.height + by * 2.0);
        // Those that touch are drawn as one.
        while let Some(n) = parts.iter().position(|p| p.x < part.right() && part.x < p.right() && p.y < part.bottom() && part.y < p.bottom()) {
            part = both(parts.swap_remove(n), part);
        }
        parts.push(part);
    }
    parts
}

/// The pieces as the plate draws them, those over the others last.
pub(super) fn slabs(glass: &Glass, dark: bool) -> (PlateLook, Vec<Slab>) {
    let of = |over: bool| glass.pieces.iter().filter(move |p| p.over == over).filter_map(|p| slab(p, dark));
    (PlateLook { scale: glass.scale, dark, access: glass.access }, of(false).chain(of(true)).collect())
}

/// A widget's glass; `None` for one without a panel. It is a menu's, and what makes a material of it is
/// how clear it is or what is laid over its face.
pub(super) fn slab(piece: &Piece, dark: bool) -> Option<Slab> {
    let look = piece.look;
    let dyed = |much: f32| {
        look.tint.map(|c| {
            let part = |shift: u32| ((c >> shift) & 0xFF) as f32 / 255.0;
            [part(16), part(8), part(0), much]
        })
    };
    let own = |much: f32| if dark { [0.11, 0.11, 0.12, much] } else { [1.0, 1.0, 1.0, much] };
    let (clear, coat) = match look.material() {
        Material::Glass => (0.0, dyed(0.34)),
        Material::Clear => (CLEAR, dyed(0.18)),
        Material::Tinted => (0.0, Some(dyed(0.66).unwrap_or(own(0.6)))),
        Material::Solid => (0.0, Some(dyed(1.0).unwrap_or(own(1.0)))),
        Material::Flat | Material::Bare => return None,
    };
    let r = piece.rect;
    Some(Slab { center: [r.center_x(), r.center_y()], half_size: [r.width * 0.5, r.height * 0.5], radius: piece.radius, depth: look.depth(), clear, coat })
}

/// How clear clear glass is: enough is left of a menu's for words to be read on it.
const CLEAR: f32 = 0.7;

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn studio(&self) -> MutexGuard<'_, Studio> {
        self.studio.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ask(&self, key: &BackdropKey) {
        let mut state = self.lock();
        let there = state.made.as_ref().is_some_and(|(k, _)| k == key);
        let coming = match &state.wanted {
            Some(wanted) => wanted == key,
            None => state.making.as_ref() == Some(key),
        };
        if !there && !coming {
            state.wanted = Some(key.clone());
            self.changed.notify_all();
        }
    }

    fn take_other(&self, key: &BackdropKey) -> Option<(BackdropKey, Backdrop)> {
        let made = &mut self.lock().made;
        if made.as_ref().is_none_or(|(k, made)| k == key || made.is_none()) {
            return None;
        }
        made.take().and_then(|(k, made)| Some((k, made?)))
    }

    fn take(&self, key: &BackdropKey, wait: bool) -> Option<Option<Backdrop>> {
        let mut state = self.lock();
        loop {
            if state.made.as_ref().is_some_and(|(k, _)| k == key) {
                return state.made.take().map(|(_, picture)| picture);
            }
            let coming = state.wanted.as_ref() == Some(key) || state.making.as_ref() == Some(key);
            if !wait || !coming {
                return None;
            }
            state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// `made`, of a page a little larger or smaller than that of `key`, on that page: the middle of its
/// top stays where it is, as what is on the page does, and past its edges it is mirrored. It is for
/// the moment its own takes to be made, while the window is dragged to another size. `None` when it
/// would be seen: another picture, the glass elsewhere, or a page much larger.
pub(super) fn stand_in(had: &BackdropKey, made: &Backdrop, key: &BackdropKey) -> Option<Backdrop> {
    let (was, now) = (&had.cover, &key.cover);
    let alike = was.source.is_same_picture(&now.source)
        && (was.dark, was.deeper, was.blur, was.dim) == (now.dark, now.deeper, now.blur, now.dim)
        && (had.glass.scale, had.glass.access) == (key.glass.scale, key.glass.access)
        && had.glass.pieces.len() == key.glass.pieces.len();
    // Two colours are over in no time, and end where the page does.
    if !alike || now.source.colors.is_some() {
        return None;
    }
    let (w, h) = (was.page.0 as i32, was.page.1 as i32);
    let (wide, tall) = (now.page.0 as i32, now.page.1 as i32);
    let along = (wide - w) as f32 * 0.5;
    let by = had.glass.pieces.first().zip(key.glass.pieces.first()).map_or(along, |(a, b)| b.rect.x - a.rect.x);
    let left = by.round() as i32;
    let (right, below) = (wide - w - left, tall - h);
    let most = (OUTGROWN * key.glass.scale) as i32;
    if (by - along).abs() > 1.0 || left.max(right).max(below) > most.min(w / 2).min(h / 2) {
        return None;
    }
    // Where it is mirrored there is no glass.
    let reach = GlassPlate::REACH * key.glass.scale;
    let clear = |r: RectF| {
        (left <= 0 || r.x - reach >= (left * 2) as f32)
            && (right <= 0 || r.right() + reach <= (wide - right * 2) as f32)
            && (below <= 0 || r.bottom() + reach <= (tall - below * 2) as f32)
    };
    let stays = had.glass.pieces.iter().zip(&key.glass.pieces).all(|(a, b)| {
        let there = RectF::new(a.rect.x + by, a.rect.y, a.rect.width, a.rect.height);
        let near = |p: f32, q: f32| (p - q).abs() < 0.6;
        (a.radius, a.look, a.over) == (b.radius, b.look, b.over)
            && near(there.x, b.rect.x)
            && near(there.y, b.rect.y)
            && near(there.width, b.rect.width)
            && near(there.height, b.rect.height)
            && (!b.look.material().is_glass() || clear(b.rect))
    });
    if !stays || made.picture.bgra_premul.len() < (w * h) as usize {
        return None;
    }
    let mirrored = |at: i32, len: i32| if at < 0 { -at - 1 } else if at >= len { 2 * len - 1 - at } else { at };
    let mut pixels = Vec::with_capacity((wide * tall) as usize);
    // The columns that are there, and those mirrored on each side.
    let (first, last) = ((-left).max(0), (wide - left).min(w));
    for y in 0..tall {
        let at = (mirrored(y, h) * w) as usize;
        let row = &made.picture.bgra_premul[at..at + w as usize];
        pixels.extend((0..left.max(0)).map(|x| row[mirrored(x - left, w) as usize]));
        pixels.extend_from_slice(&row[first as usize..last as usize]);
        pixels.extend((left + last..wide).map(|x| row[mirrored(x - left, w) as usize]));
    }
    Some(Backdrop { picture: IconBitmap::new(wide as u32, tall as u32, pixels) })
}

/// What the thread has to do next.
enum Task {
    Make(Box<BackdropKey>),
    /// Puts what is behind the glass there again.
    Warm(CoverKey),
}

/// Makes the last backdrop asked for, asleep in between.
fn work(shared: &Shared, source_of: impl Fn(Option<Source>, &CoverKey) -> Option<Source>, tell: impl Fn()) {
    let mut source: Option<Source> = None;
    let mut kept: Option<(CoverKey, IconBitmap)> = None;
    // The glass has pictures as large as the page.
    let mut laden = false;
    loop {
        let task = {
            let mut state = shared.lock();
            loop {
                if state.closed {
                    return;
                }
                if let Some(key) = state.wanted.take() {
                    state.making = Some(key.clone());
                    break Task::Make(Box::new(key));
                }
                if let Some(cover) = state.warm.take() {
                    break Task::Warm(cover);
                }
                let shown = state.shown;
                state = if source.is_some() || kept.is_some() || (laden && !shown) {
                    let (state, slept) = shared.changed.wait_timeout(state, SOURCE_KEPT).unwrap_or_else(PoisonError::into_inner);
                    if slept.timed_out() {
                        (source, kept) = (None, None);
                        if !state.shown && laden {
                            drop(state);
                            let mut studio = shared.studio();
                            studio.behind = None;
                            studio.plate.rest();
                            laden = false;
                            drop(studio);
                            shared.lock()
                        } else {
                            state
                        }
                    } else {
                        state
                    }
                } else {
                    shared.changed.wait(state).unwrap_or_else(PoisonError::into_inner)
                };
            }
        };
        let cover_key = match &task {
            Task::Make(key) => &key.cover,
            Task::Warm(cover) => cover,
        };
        if matches!(task, Task::Warm(_)) && shared.studio().behind.as_ref() == Some(cover_key) {
            continue;
        }
        if kept.as_ref().is_none_or(|(k, _)| k != cover_key) {
            source = source_of(source.take(), cover_key);
            kept = source.as_ref().map(|s| (cover_key.clone(), on_page(&cover(&s.picture, cover_key), cover_key)));
        }
        let glass = match &task {
            Task::Make(key) => Some(&key.glass),
            Task::Warm(_) => None,
        };
        let made = kept.as_ref().map(|(_, page)| seen_through(page, cover_key, glass, &mut shared.studio()));
        laden |= made.is_some();
        let Task::Make(key) = task else {
            continue;
        };
        let key = *key;
        let there = made.is_some();
        let mut state = shared.lock();
        state.making = None;
        state.made = Some((key, made));
        drop(state);
        shared.changed.notify_all();
        // One not known yet is asked for again when the wallpaper comes, which wakes the window.
        if there {
            tell();
        }
    }
}

/// The rectangle round the two.
pub(super) fn both(a: RectF, b: RectF) -> RectF {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    RectF::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}

/// `picture` on the page of `key`.
fn on_page(picture: &IconBitmap, key: &CoverKey) -> IconBitmap {
    let (w, h) = key.page;
    let mut pixels = vec![0u32; w as usize * h as usize];
    let area = RectF::new(0.0, 0.0, w as f32, h as f32);
    let mut canvas = Canvas::new(&mut pixels, w as usize, h as usize);
    match key.source.colors {
        Some((top, bottom)) => {
            canvas.fill_rounded_gradient(area, 0.0, 0xFF00_0000 | top, 0xFF00_0000 | bottom);
            canvas.fill_rect(area, veil(key));
            if let Some(pattern) = key.source.pattern {
                strew(&mut canvas, (w as f32, h as f32), pattern);
            }
        }
        None => super::start_slide::backdrop(&mut canvas, area, Some(picture), key.dark),
    }
    IconBitmap::new(w, h, pixels)
}

/// How far apart the symbols on a profile's page are, across and down, how far from its top the
/// first of them, and how tall. Safari's, measured.
const APART: (f32, f32) = (120.0, 80.0);
const FIRST_AT: f32 = 30.0;
const TALL: f32 = 40.0;

/// The symbol of a profile all over a page of that size: every other row is moved by half, and one
/// is fainter than the next. A symbol is in the page's middle, where it stays as it grows wider.
fn strew(canvas: &mut Canvas<'_>, (w, h): (f32, f32), pattern: Pattern) {
    let s = pattern.scale as f32 / 100.0;
    let mark = profile_marks::drawn(pattern.symbol, TALL * s / profile_marks::INK);
    let inks = if pattern.dark { [0x0D_000000, 0x05_000000] } else { [0x2E_FFFFFF, 0x16_FFFFFF] };
    let (across, down) = (APART.0 * s, APART.1 * s);
    let half = (w * 0.5 / across).ceil() as i32 + 1;
    for row in 0..=(h / down).ceil() as i32 {
        let shift = if row % 2 == 0 { 0.0 } else { across * 0.5 };
        for n in -half..=half {
            let at = (w * 0.5 + n as f32 * across + shift, FIRST_AT * s + row as f32 * down);
            let faint = (n + row / 2).rem_euclid(2) == 0;
            profile_marks::put(canvas, &mark, at, inks[usize::from(faint)]);
        }
    }
}

/// `page` behind the glass of `studio`, and `glass` drawn over it.
fn seen_through(page: &IconBitmap, key: &CoverKey, glass: Option<&Glass>, studio: &mut Studio) -> Backdrop {
    let mut picture = page.clone();
    // A second time, with another: the display it was drawn with may just have gone (its driver was
    // changed, or began again).
    let drawn = (0..2).any(|_| {
        if studio.behind.as_ref() != Some(key) {
            studio.behind = glass_behind(studio, page, key, glass).then(|| key.clone());
        }
        let done = studio.behind.is_some()
            && glass.is_none_or(|glass| {
                let parts: Vec<ScreenRect> = apart(&[], &glass.pieces, glass.scale).into_iter().map(whole_pixels).collect();
                let (look, slabs) = slabs(glass, key.dark);
                studio.plate.draw(&mut picture.bgra_premul, &look, &slabs, &parts).is_ok()
            });
        if !done {
            studio.behind = None;
        }
        done
    });
    if let Some(glass) = glass.filter(|_| !drawn) {
        // Neither the display nor the processor draws glass here: cards as the page's own are.
        let mut canvas = Canvas::new(&mut picture.bgra_premul, page.width as usize, page.height as usize);
        for piece in glass.pieces.iter().filter(|p| p.look.material().is_glass()) {
            canvas.fill_rounded_rect(piece.rect, piece.radius, super::widgets::sections::plate(key.dark));
        }
    }
    Backdrop { picture }
}

fn glass_behind(studio: &mut Studio, page: &IconBitmap, key: &CoverKey, glass: Option<&Glass>) -> bool {
    // Put there again for a page that is shown again: at the scale it had.
    let scale = glass.map_or(studio.scale, |g| g.scale);
    studio.scale = scale;
    debug_assert_eq!((page.width, page.height), key.page);
    studio.plate.put_behind(&page.bgra_premul, page.width as usize, scale).is_ok()
}

/// A picture decoded, where it came from, and the longest side it was decoded for.
struct Source {
    key: SourceKey,
    most: u32,
    picture: IconBitmap,
}

/// The picture `key` is made from: `kept` when that is it.
fn source_of(wallpaper: &WallpaperProbe, kept: Option<Source>, key: &CoverKey) -> Option<Source> {
    let most = key.width.max(key.height).clamp(320, MOST_SIDE);
    if let Some(kept) = kept.filter(|s| s.key == key.source && s.most == most) {
        return Some(kept);
    }
    let picture = match key.source.background {
        // Soft, a small picture is enough: it is blurred anyway.
        Some(StartBackground::Wallpaper) if key.blur >= SOFT => Some(wallpaper.thumbnail(160, 90)?),
        Some(StartBackground::Wallpaper) => Some(wallpaper.thumbnail(key.width, key.height)?),
        Some(StartBackground::Space | StartBackground::Picture) if !key.source.path.is_empty() => {
            std::fs::read(&key.source.path).ok().and_then(|bytes| super::image::decode_away(&bytes, most))
        }
        _ => None,
    };
    // No picture to be had: the page's own colours.
    let picture = picture.unwrap_or_else(|| IconBitmap::new(1, 1, vec![0]));
    Some(Source { key: key.source.clone(), most, picture })
}

/// How far out of focus the background is when it is soft, as Safari's is behind its Start Page.
pub(super) const SOFT: u8 = 50;

/// How much of the sheet Safari lays over the desktop behind its Start Page there is, in hundredths,
/// and what it is in the dark; it is white in the light. From the Mac's own pictures in the light:
/// (150,120,80) behind it is (230,220,214) and (54,66,79) is (208,214,218). In the dark (18,20,22) is
/// (35,35,36), and with nothing behind it the page is the sheet itself.
pub(super) const SHEET: u8 = 77;
const DARK_SHEET: u32 = 0xFF_282828;

/// What dims the background, so much of it: Safari's sheet over the desktop out of focus, else the
/// theme's black or white.
fn veil(key: &CoverKey) -> u32 {
    let much = (f32::from(key.dim.min(100)) * 2.55).round() as u32;
    let desktop = key.source.background == Some(StartBackground::Wallpaper) && key.blur >= SOFT;
    let sheet = match (key.dark, desktop) {
        (false, _) => 0xFF_FFFFFF,
        (true, false) => 0,
        (true, true) if key.deeper => super::night::darker(DARK_SHEET),
        (true, true) => DARK_SHEET,
    };
    much << 24 | (sheet & 0xFF_FFFF)
}

/// `picture` over the whole of the page, its middle in its middle, out of focus as far as `key`
/// says, under a veil of the theme. A picture of one pixel (there is none) stays that.
fn cover(picture: &IconBitmap, key: &CoverKey) -> IconBitmap {
    if picture.width <= 1 {
        return IconBitmap::new(1, 1, vec![0]);
    }
    let (w, h) = (key.width as usize, key.height as usize);
    let (fw, fh) = (w as f32, h as f32);
    let mut pixels = vec![0u32; w * h];
    let k = (fw / picture.width as f32).max(fh / picture.height as f32);
    let (cw, ch) = (picture.width as f32 * k, picture.height as f32 * k);
    Canvas::new(&mut pixels, w, h).blit_bitmap(picture, RectF::new((fw - cw) * 0.5, (fh - ch) * 0.5, cw, ch), 1.0);
    if key.blur > 0 {
        let radius = (fw.max(fh) / 60.0 * f32::from(key.blur) / f32::from(SOFT)).max(1.0) as usize;
        super::soften(&mut pixels, w, h, radius);
        super::soften(&mut pixels, w, h, radius);
    }
    if key.dim > 0 {
        Canvas::new(&mut pixels, w, h).fill_rect(RectF::new(0.0, 0.0, fw, fh), veil(key));
    }
    IconBitmap::new(key.width, key.height, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(width: u32) -> BackdropKey {
        let cover = CoverKey { source: SourceKey::default(), width, height: 4, page: (width, 4), dark: true, deeper: false, blur: 0, dim: 0 };
        BackdropKey { cover, glass: Glass { scale: 1.0, ..Glass::default() } }
    }

    #[test]
    fn a_profiles_symbol_is_all_over_its_page() {
        use shell_core::sonari::profiles::Symbol;
        for (scale, s) in [(100, 1.0f32), (150, 1.5)] {
            let (w, h) = ((600.0 * s) as u32, (320.0 * s) as u32);
            let pattern = Pattern { symbol: Symbol::Badge, dark: false, scale };
            let source = SourceKey { background: Some(StartBackground::Plain), colors: Some((0xED_709E, 0xED_709E)), pattern: Some(pattern), ..SourceKey::default() };
            let cover = CoverKey { source, width: w, height: h, page: (w, h), dark: true, deeper: false, blur: 0, dim: 0 };
            let page = on_page(&IconBitmap::new(1, 1, vec![0]), &cover);
            let inked = |cx: f32, cy: f32| {
                let near = |x: f32, y: f32| page.bgra_premul[(y * s) as usize * w as usize + (x * s) as usize];
                (0..400).map(|n| near(cx - 20.0 + (n % 20) as f32 * 2.0, cy - 20.0 + (n / 20) as f32 * 2.0)).max().unwrap()
            };
            // One in the middle, those of the next row between them, and one fainter than the next.
            let (here, beside, below, between) = (inked(300.0, 30.0), inked(420.0, 30.0), inked(360.0, 110.0), inked(360.0, 30.0));
            assert_eq!(between, 0xFF_ED709E);
            assert!(here > between && beside > here && below > between, "{here:X} {beside:X} {below:X}");
        }
    }

    /// A thread that makes a flat picture, slowly enough for more to be asked meanwhile.
    fn maker() -> Arc<Shared> {
        let shared = Arc::new(Shared::default());
        let theirs = shared.clone();
        std::thread::spawn(move || {
            let flat = |_: Option<Source>, key: &CoverKey| {
                std::thread::sleep(Duration::from_millis(20));
                Some(Source { key: key.source.clone(), most: 0, picture: IconBitmap::new(2, 2, vec![0xFF_808080; 4]) })
            };
            work(&theirs, flat, || {});
        });
        shared
    }

    #[test]
    fn waiting_gives_the_backdrop_asked_for_last() {
        let shared = maker();
        for width in [4, 5, 6] {
            shared.ask(&key(width));
        }
        let made = shared.take(&key(6), true).flatten().expect("made");
        assert_eq!((made.picture.width, made.picture.height), (6, 4));
        assert!(shared.take(&key(6), true).is_none(), "given once, and nothing is coming: no wait");
        shared.lock().closed = true;
        shared.changed.notify_all();
    }

    /// A page `wide` by `tall` with one widget, whose left edge is `x` from the middle.
    fn page_of(wide: u32, tall: u32, x: f32) -> BackdropKey {
        let source = SourceKey { background: Some(StartBackground::Wallpaper), stamp: i64::from(wide), ..SourceKey::default() };
        let cover = CoverKey { source, width: wide, height: tall, page: (wide, tall), dark: true, deeper: false, blur: 0, dim: 0 };
        let rect = RectF::new((wide as f32 * 0.5).round() + x, 90.0, 40.0, 30.0);
        let piece = Piece { rect, radius: 8.0, look: WidgetLook::default(), over: false };
        BackdropKey { cover, glass: Glass { pieces: vec![piece], scale: 1.0, access: Access::default() } }
    }

    fn drawn(key: &BackdropKey) -> Backdrop {
        let (w, h) = key.cover.page;
        // Each pixel says where it is, from the middle of the top.
        let at = |n: u32| 0xFF00_0000 | (n / w) << 12 | (n % w + 1000 - w / 2);
        Backdrop { picture: IconBitmap::new(w, h, (0..w * h).map(at).collect()) }
    }

    #[test]
    fn while_the_window_is_dragged_the_picture_before_stands_in() {
        let had = page_of(600, 400, -20.0);
        let made = drawn(&had);
        for (wide, tall) in [(620, 410), (580, 390), (640, 380), (600, 400)] {
            let key = page_of(wide, tall, -20.0);
            let got = stand_in(&had, &made, &key).expect("as near as that it does");
            assert_eq!((got.picture.width, got.picture.height), (wide, tall));
            let own = drawn(&key).picture.bgra_premul;
            let (left, foot) = ((wide.max(600) - 600) as usize / 2, tall.min(400) as usize);
            for y in 0..tall as usize {
                let row = |of: &[u32]| of[y * wide as usize..(y + 1) * wide as usize].to_vec();
                let (have, want) = (row(&got.picture.bgra_premul), row(&own));
                if y < foot {
                    assert_eq!(have[left..wide as usize - left], want[left..wide as usize - left], "{wide}x{tall}, row {y}");
                }
                // Past its edges it goes back over itself: no seam.
                (0..left).for_each(|n| assert_eq!(have[n], have[2 * left - 1 - n]));
            }
            if tall > 400 {
                assert_eq!(got.picture.bgra_premul[400 * wide as usize + 300], got.picture.bgra_premul[399 * wide as usize + 300]);
            }
        }
    }

    #[test]
    fn nothing_stands_in_where_it_would_be_seen() {
        let had = page_of(600, 400, -20.0);
        let made = drawn(&had);
        let none = |key: &BackdropKey| stand_in(&had, &made, key).is_none();
        assert!(none(&page_of(600 + 2 * OUTGROWN as u32 + 2, 400, -20.0)), "a page much larger");
        assert!(none(&page_of(620, 400, 30.0)), "a widget elsewhere");
        assert!(none(&page_of(600, 400 + OUTGROWN as u32 + 1, -20.0)));
        let mut other = page_of(620, 400, -20.0);
        other.cover.dark = false;
        assert!(none(&other), "the other theme");
        // One whose glass would be mirrored at the foot.
        let (mut low, mut lower) = (page_of(600, 400, -20.0), page_of(600, 420, -20.0));
        low.glass.pieces[0].rect.y = 350.0;
        lower.glass.pieces[0].rect.y = 350.0;
        assert!(stand_in(&low, &made, &lower).is_none());
    }

    #[test]
    fn one_made_for_another_size_is_there_to_stand_in() {
        let shared = maker();
        shared.ask(&key(4));
        while shared.lock().made.is_none() {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(shared.take_other(&key(4)).is_none(), "its own is taken as such");
        assert_eq!(shared.take_other(&key(5)).map(|(k, _)| k), Some(key(4)));
        assert!(shared.take_other(&key(5)).is_none());
        shared.lock().closed = true;
        shared.changed.notify_all();
    }

    #[test]
    fn what_was_not_asked_for_is_not_waited_for() {
        let shared = Shared::default();
        assert!(shared.take(&key(4), true).is_none());
    }

    #[test]
    fn a_picture_not_known_yet_can_be_asked_for_again() {
        let shared = Arc::new(Shared::default());
        let theirs = shared.clone();
        std::thread::spawn(move || work(&theirs, |_, _| None, || {}));
        for _ in 0..2 {
            shared.ask(&key(4));
            assert!(matches!(shared.take(&key(4), true), Some(None)));
        }
        shared.lock().closed = true;
        shared.changed.notify_all();
    }

    #[test]
    fn the_veil_darkens_the_picture_and_no_picture_stays_none() {
        let white = IconBitmap::new(2, 2, vec![0xFF_FFFFFF; 4]);
        let key = CoverKey { dim: 31, ..key(8).cover };
        let made = cover(&white, &key);
        assert_eq!((made.width, made.height), (8, 4));
        assert!(made.bgra_premul.iter().all(|p| p & 0xFF < 0xC0 && p >> 24 == 0xFF));
        assert_eq!(cover(&IconBitmap::new(1, 1, vec![0]), &key).width, 1);
    }

    #[test]
    fn the_desktop_out_of_focus_is_under_safaris_sheet() {
        let over = |behind: u32, dark: bool, deeper: bool| {
            let source = SourceKey { background: Some(StartBackground::Wallpaper), ..SourceKey::default() };
            let key = CoverKey { source, dark, deeper, blur: SOFT, dim: SHEET, ..key(8).cover };
            let made = cover(&IconBitmap::new(2, 2, vec![0xFF00_0000 | behind; 4]), &key);
            [16, 8, 0].map(|shift| ((made.bgra_premul[9] >> shift) & 0xFF) as i32)
        };
        for (behind, dark, theirs) in [(0x96_7850, false, [230, 220, 214]), (0x36_424F, false, [208, 214, 218]), (0x12_1416, true, [35, 35, 36])] {
            let ours = over(behind, dark, false);
            assert!(ours.iter().zip(theirs).all(|(a, b)| (a - b).abs() <= 4), "{behind:06X}: {ours:?}, not {theirs:?}");
        }
        assert!(over(0x12_1416, true, true)[0] < 24, "the darker dark look");
    }

    /// A page `w` by `h`, what is behind given by the column, with one widget of `material` on it, from 40
    /// to 384 across and from 40 to 204 down.
    fn widget_on(material: Material, dark: bool, behind: impl Fn(usize) -> u32) -> Vec<u32> {
        const W: usize = 424;
        let page: Vec<u32> = (0..W * 244).map(|n| 0xFF00_0000 | (behind(n % W) * 0x01_0101)).collect();
        let look = WidgetLook { material: Some(material), ..WidgetLook::default() };
        let piece = Piece { rect: RectF::new(40.0, 40.0, 344.0, 164.0), radius: 20.0, look, over: false };
        let (told, laid) = slabs(&Glass { pieces: vec![piece], scale: 1.0, access: Access::default() }, dark);
        let (mut plate, mut drawn) = (GlassPlate::default(), page.clone());
        plate.put_behind(&page, W, 1.0).expect("a page");
        plate.draw(&mut drawn, &told, &laid, &[ScreenRect::new(0, 0, W as i32, 244)]).expect("glass");
        drawn.iter().map(|p| (p >> 8) & 0xFF).collect()
    }

    /// How much what is behind a widget is told in its middle, from black to white.
    fn told_through(material: Material, dark: bool) -> i32 {
        let middle = |grey: u32| widget_on(material, dark, |_| grey)[122 * 424 + 212] as i32;
        middle(255) - middle(0)
    }

    #[test]
    fn each_material_shows_as_much_as_it_says() {
        for dark in [true, false] {
            let [glass, clear, tinted, solid] = [Material::Glass, Material::Clear, Material::Tinted, Material::Solid].map(|m| told_through(m, dark));
            assert!(solid.abs() <= 1, "nothing is seen through a solid one: {solid} dark {dark}");
            assert!(solid < tinted && tinted < glass && glass < clear, "dark {dark}: {solid}, {tinted}, {glass}, {clear}");
        }
    }

    /// The words on glass are the theme's, whatever is behind: so is the glass.
    #[test]
    fn glass_is_as_the_theme_over_anything() {
        for grey in [0u32, 128, 255] {
            let of = |dark: bool| widget_on(Material::Glass, dark, |_| grey)[122 * 424 + 212];
            assert!(of(true) < 0x80 && of(false) > 0x80, "over {grey}: {} and {}", of(true), of(false));
        }
    }
}
