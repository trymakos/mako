//! The Start Page as it was last drawn: its middle (the widgets, without the picture behind them)
//! is kept on a clear sheet taller than the page, and each frame, a bar sliding, the page scrolling
//! or neither, only moves it over the picture and draws what is live over it (the edges, what is
//! under the pointer). Drawn whole it costs more than a frame has at 120 Hz: it is drawn ahead, a
//! few rows at a time, while another page is in front, and after that only where a widget changed
//! and what a scroll brings in.

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::blend_premul_over;
use mako_ui::geom::RectF;
use shell_core::i18n::Language;
use shell_core::{Appearance, IconBitmap};

use super::pages::{PageHit, StartLayer};
use super::scene::Scene;
use super::widgets::draw::PageLook;
use super::widgets::line_drag::LineDrag;
use super::widgets::{StartData, StartGeom, start_geometry};

/// All the middle of the Start Page is drawn from besides what it shows: with the same it would
/// look the same.
#[derive(Clone, PartialEq)]
pub(super) struct ShotKey {
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub dark: bool,
    /// It is the darker dark look.
    pub deeper: bool,
    pub look: Appearance,
    pub lang: Language,
    /// Counts the pictures behind it (words are light or dark as they are read on them), and the
    /// sites' icons.
    pub picture: u64,
    pub icons: u64,
}

/// The rows of the sheet that are drawn at once.
pub(super) const BAND: usize = 64;
/// How many times as tall as the page the sheet is at most: past it, it is drawn further down.
const KEPT: usize = 3;

/// The Start Page's middle as last drawn, what it showed and how it was laid out.
pub(super) struct StartShot {
    pub key: ShotKey,
    data: StartData,
    /// Laid out on the sheet.
    geom: StartGeom,
    /// What is over the picture, premultiplied.
    sheet: Vec<u32>,
    /// From which column to which there is anything in each row of it.
    spans: Vec<(u32, u32)>,
    /// How far down what the page shows the sheet begins.
    top: usize,
    /// Which of its bands are drawn.
    drawn: Vec<bool>,
    /// From which column to which there was ever anything on it.
    across: (u32, u32),
}

impl StartShot {
    /// One to be drawn, on the memory of the one before it. `geom` is that of a page that is not
    /// scrolled.
    pub(super) fn new(key: ShotKey, data: StartData, geom: StartGeom, before: Option<Self>) -> Self {
        let bands = Self::bands_for(&key, geom.height);
        let (rows, wide) = (bands * BAND, key.width as usize);
        let across = before.as_ref().filter(|b| b.key.width == key.width).map_or((0, 0), |b| b.across);
        let mut sheet = before.map(|b| b.sheet).unwrap_or_default();
        // Each band is cleared as it is drawn.
        super::resize_picture(&mut sheet, wide * rows);
        Self { key, data, geom, sheet, spans: vec![(0, 0); rows], top: 0, drawn: vec![false; bands], across }
    }

    /// One more than the page has: wherever the page is scrolled to, it lies on whole bands.
    fn bands_for(key: &ShotKey, content: f32) -> usize {
        let page = key.height as usize;
        (content.max(0.0).ceil() as usize).clamp(page, page * KEPT).div_ceil(BAND) + 1
    }

    /// Whether a page `content` pixels tall has room on it.
    pub(super) fn has_room(&self, content: f32) -> bool {
        self.drawn.len() >= Self::bands_for(&self.key, content)
    }

    fn rows(&self) -> usize {
        self.drawn.len() * BAND
    }

    fn area(&self) -> RectF {
        RectF::new(0.0, 0.0, self.key.width, self.rows() as f32)
    }

    /// Where the sheet goes on a page scrolled by `scroll`, from its top.
    pub(super) fn lies_at(&self, scroll: f32) -> f32 {
        self.top as f32 - scroll.round()
    }

    /// The bands that a page scrolled by `scroll` shows. The sheet goes on from elsewhere when it
    /// does not reach there, as when widgets are moved past the last of what there is.
    fn bands_at(&mut self, scroll: f32) -> std::ops::Range<usize> {
        let (page, rows) = (self.key.height as usize, self.rows());
        let from = scroll.round().max(0.0) as usize;
        if from < self.top || from + page > self.top + rows {
            // With as much of it above the page as below, and never so much that the page's foot is
            // past its own: it would be put elsewhere, and drawn anew, for ever.
            let spare = rows - page;
            let top = from.saturating_sub((spare / 2).min(spare - (BAND - 1))) / BAND * BAND;
            self.geom.raise(top as f32 - self.top as f32);
            self.top = top;
            self.drawn.fill(false);
        }
        let from = from - self.top;
        from / BAND..(from + page).div_ceil(BAND).min(self.drawn.len())
    }

    /// The first band to draw of those that a page scrolled by `scroll` shows.
    pub(super) fn lacks(&mut self, scroll: f32) -> Option<usize> {
        self.bands_at(scroll).find(|&n| !self.drawn[n])
    }

    /// How many of them are still to be drawn, of how many.
    pub(super) fn left(&mut self, scroll: f32) -> (usize, usize) {
        let bands = self.bands_at(scroll);
        (bands.clone().filter(|&n| !self.drawn[n]).count(), bands.len())
    }

    /// It is to show `data`, laid out as `geom` where it is not scrolled, from now on: where it does
    /// not yet, on the sheet.
    pub(super) fn take(&mut self, data: &StartData, mut geom: StartGeom) -> Vec<RectF> {
        geom.raise(self.top as f32);
        if self.geom == geom && self.data == *data {
            return Vec::new();
        }
        let parts = self.geom.differs(&self.data, &geom, data, self.key.scale);
        if self.data != *data {
            self.data = data.clone();
        }
        self.geom = geom;
        parts
    }

    /// How `data` is laid out on a page of `area` that is not scrolled, when it is what this shows.
    fn laid(&self, area: RectF, data: &StartData, s: f32) -> Option<StartGeom> {
        let of = (self.key.width, self.key.height, self.key.scale) == (area.width, area.height, s) && self.data == *data;
        of.then(|| {
            let mut geom = self.geom.clone();
            geom.raise(-geom.raised);
            geom
        })
    }

    /// From where to where across a page moved by `by` there is anything that scrolls, laid out on it
    /// as `geom`.
    pub(super) fn across(&self, by: f32, geom: &StartGeom) -> (f32, f32) {
        let own = (self.across.1 > self.across.0).then_some((self.across.0 as f32 + by, self.across.1 as f32 + by));
        let panels = geom.panels.iter().map(|p| super::widgets::with_shadow(p.rect, self.key.scale));
        let all = panels.chain(geom.spots.iter().map(|spot| spot.rect)).map(|r| (r.x, r.right()));
        all.chain(own).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))).unwrap_or_default()
    }
}

/// What the Start Page is painted with, wherever it is painted.
pub(super) struct Painter<'a> {
    pub scene: &'a mut Scene,
    pub picture: Option<&'a IconBitmap>,
    pub look: PageLook<'a>,
    /// How wide the picture's credit is.
    pub credit: f32,
}

impl Painter<'_> {
    /// Draws `layer` of the page on `area`, laid out as `geom`, its picture's top left at `at`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint(&mut self, canvas: &mut Canvas<'_>, area: RectF, at: (f32, f32), geom: &StartGeom, data: &StartData, hovered: Option<PageHit>, layer: StartLayer) {
        self.behind(canvas, area, at);
        self.scene.draw_start(canvas, area, geom, data, hovered, &self.look, layer);
    }

    /// Draws what is behind the page on `area`, the picture's top left at `at`.
    fn behind(&self, canvas: &mut Canvas<'_>, area: RectF, at: (f32, f32)) {
        match self.picture {
            Some(p) => copy(canvas, area, &p.bgra_premul, p.width as usize, at),
            None => backdrop(canvas, area, None, self.look.palette.dark),
        }
    }

    /// Draws `part` of the sheet of `shot`.
    fn draw_part(&mut self, shot: &mut StartShot, part: RectF) {
        let area = shot.area();
        let wide = area.width as usize;
        let mut canvas = Canvas::new(&mut shot.sheet, wide, area.height as usize);
        let mut canvas = canvas.with_clip(ClipRect::from_rect_f(part));
        let rows = canvas.clip.y0 as usize..canvas.clip.y1.max(canvas.clip.y0) as usize;
        let columns = canvas.clip.x0 as usize..canvas.clip.x1.max(canvas.clip.x0) as usize;
        canvas.clear_rect(part);
        self.scene.draw_start(&mut canvas, area, &shot.geom, &shot.data, None, &self.look, StartLayer::Middle);
        for row in rows {
            let (from, to) = span(&shot.sheet[row * wide..(row + 1) * wide], shot.spans[row], columns.clone());
            shot.spans[row] = (from, to);
            if from < to {
                let (left, right) = if shot.across.1 > shot.across.0 { shot.across } else { (from, to) };
                shot.across = (left.min(from), right.max(to));
            }
        }
    }

    /// Draws `part` of the sheet of `shot` again, but what of it was not drawn yet: that will be with
    /// the rest of its band.
    pub(super) fn draw_again(&mut self, shot: &mut StartShot, part: RectF) {
        let mut from = 0;
        while from < shot.drawn.len() {
            // Those under each other are drawn as one, and not each widget once for each.
            let many = shot.drawn[from..].iter().take_while(|&&drawn| drawn).count();
            let bands = RectF::new(0.0, (from * BAND) as f32, shot.key.width, (many * BAND) as f32);
            if let Some(part) = super::widgets::meet(part, bands).filter(|_| many > 0) {
                self.draw_part(shot, part);
            }
            from += many + 1;
        }
    }

    /// Draws the next band of `shot` that a page scrolled by `scroll` shows and it has not. Whether
    /// there was one.
    pub(super) fn draw_band(&mut self, shot: &mut StartShot, scroll: f32) -> bool {
        let next = shot.lacks(scroll);
        if let Some(n) = next {
            shot.drawn[n] = true;
            self.draw_part(shot, RectF::new(0.0, (n * BAND) as f32, shot.key.width, BAND as f32));
        }
        next.is_some()
    }

    /// Puts `shot` on `page`, scrolled by `scroll`, moved by `by`, with all that is live over it: the
    /// parts that stay by the page's edges, and what is under the pointer.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn show(&mut self, canvas: &mut Canvas<'_>, page: RectF, geom: &StartGeom, shot: &StartShot, by: (f32, f32), scroll: f32, hovered: Option<PageHit>) {
        let (picture, dark, down) = (self.picture, self.look.palette.dark, by.1 + shot.lies_at(scroll));
        let (sheet, spans) = (&shot.sheet[..], &shot.spans[..]);
        in_bands(canvas, page, |canvas, up| {
            let page = RectF { y: page.y - up, ..page };
            match picture {
                Some(p) => copy(canvas, page, &p.bgra_premul, p.width as usize, (by.0, by.1 - up)),
                None => backdrop(canvas, page, None, dark),
            }
            lay_over(canvas, page, (sheet, spans), (by.0, down - up));
        });
        let lit = hovered.into_iter().chain(self.look.pressed.filter(|_| hovered != self.look.pressed)).filter_map(|hit| geom.lit(hit));
        for part in geom.edges(self.credit, self.look.scale).chain(lit).chain(geom.title_lines(self.look.links, self.look.scale)) {
            let clip = ClipRect::from_rect_f(part).intersect(ClipRect::from_rect_f(page));
            self.paint(&mut canvas.with_clip(clip), page, by, geom, &shot.data, hovered, StartLayer::Whole);
        }
    }
}

/// Where the middle of a page is drawn.
pub(super) struct Drawn {
    pub area: RectF,
    /// How it is laid out there, not scrolled and as it is.
    pub laid: StartGeom,
    pub there: StartGeom,
    /// How far it moves from there to the page.
    pub by: (f32, f32),
}

/// The page to draw `geom`'s middle on so that it is only moved from there: the largest it gets
/// (`whole`), else (a narrow window) `page` itself. `had` is what was drawn last, and `line` the line
/// that is dragged on it.
pub(super) fn drawn_on(whole: RectF, page: RectF, geom: &StartGeom, (data, had, line): (&StartData, Option<&StartShot>, Option<&LineDrag>), scroll: f32, s: f32) -> Option<Drawn> {
    let own = RectF::new(0.0, 0.0, page.width.ceil(), page.height.ceil());
    [whole, own].into_iter().find_map(|area| {
        let kept = had.filter(|_| line.is_none()).and_then(|shot| shot.laid(area, data, s)).filter(|laid| laid.held.is_none());
        let mut laid = kept.unwrap_or_else(|| start_geometry(area, s, data, 0.0));
        if let Some(line) = line {
            line.put(&mut laid);
        }
        let mut there = laid.clone();
        there.raise(scroll);
        // One with nothing on it to go by is moved as its middle and its top are.
        let empty = ((page.x + page.width * 0.5).round() - (area.width * 0.5).round(), page.y);
        let by = if there.panels.is_empty() && geom.panels.is_empty() { empty } else { there.moved_to(geom)? };
        Some(Drawn { area, laid, there, by })
    })
}

/// From which column to which there is anything in a row of `pixels`, which `had` something from one to
/// another before its `drawn` columns were drawn again. Only those are looked at, and what is past
/// them where they are empty by now.
fn span(pixels: &[u32], had: (u32, u32), drawn: std::ops::Range<usize>) -> (u32, u32) {
    let (left, right) = if had.0 < had.1 { (had.0 as usize, had.1 as usize) } else { (drawn.start, drawn.start) };
    let on = |many: &[u32]| many.iter().fold(0, |all, &px| all | px) != 0;
    let first = || {
        let mut at = drawn.start;
        let many = pixels[at..right.max(drawn.end)].chunks(32).find(|many| {
            let found = on(many);
            at += if found { 0 } else { many.len() };
            found
        })?;
        many.iter().position(|&px| px != 0).map(|n| at + n)
    };
    let from = if left < drawn.start { Some(left) } else { first() };
    let Some(from) = from else {
        return (0, 0);
    };
    if right > drawn.end {
        return (from as u32, right as u32);
    }
    let mut to = drawn.end;
    for many in pixels[from..drawn.end].rchunks(32) {
        if on(many) {
            to -= many.iter().rev().take_while(|&&px| px == 0).count();
            break;
        }
        to -= many.len();
    }
    (from as u32, to as u32)
}

/// Draws `area` of `canvas` in bands of rows, each on a thread of its own where there is much of it:
/// `draw` is given a canvas that begins so many rows down.
fn in_bands(canvas: &mut Canvas<'_>, area: RectF, draw: impl Fn(&mut Canvas<'_>, f32) + Sync) {
    /// The pixels for which a thread is worth starting.
    const EACH: usize = 400_000;
    static MOST: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let clip = ClipRect::from_rect_f(area).intersect(canvas.clip);
    let (y0, y1) = (clip.y0.max(0) as usize, clip.y1.clamp(0, canvas.height as i32) as usize);
    if clip.is_empty() || y0 >= y1 {
        return;
    }
    let most = *MOST.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 4)));
    let count = ((clip.x1 - clip.x0) as usize * (y1 - y0) / EACH).clamp(1, most);
    if count == 1 {
        return draw(canvas, 0.0);
    }
    let (wide, each, own) = (canvas.width, (y1 - y0).div_ceil(count), canvas.clip);
    let draw = &draw;
    let all = std::thread::scope(|scope| {
        let (mut rest, mut down, mut all) = (&mut canvas.pixels[y0 * wide..y1 * wide], y0, true);
        while !rest.is_empty() {
            let long = (each * wide).min(rest.len());
            let (band, after) = std::mem::take(&mut rest).split_at_mut(long);
            let (high, top) = (long / wide, down);
            (rest, down) = (after, down + high);
            let mut go = move || {
                let mut canvas = Canvas::new(band, wide, high);
                canvas.clip = ClipRect { x0: own.x0, y0: 0, x1: own.x1, y1: high as i32 };
                draw(&mut canvas, top as f32);
            };
            if rest.is_empty() {
                go();
            } else {
                all &= std::thread::Builder::new().name("sonari-page".into()).spawn_scoped(scope, go).is_ok();
            }
        }
        all
    });
    // No thread to be had: all of it here.
    if !all {
        draw(canvas, 0.0);
    }
}

/// Lays what is on `sheet`, from which column to which of each row its `spans` say, over what is on
/// `area`, its top left at `at`.
fn lay_over(canvas: &mut Canvas<'_>, area: RectF, (sheet, spans): (&[u32], &[(u32, u32)]), at: (f32, f32)) {
    let wide = sheet.len() / spans.len().max(1);
    let (ox, oy) = (at.0.round() as i32, at.1.round() as i32);
    let clip = ClipRect::from_rect_f(area).intersect(canvas.clip);
    let (y0, y1) = (clip.y0.max(oy).max(0), clip.y1.min(oy + spans.len() as i32).min(canvas.height as i32));
    for y in y0..y1 {
        let row = (y - oy) as usize;
        let (from, to) = spans[row];
        let (x0, x1) = ((from as i32 + ox).max(clip.x0).max(0), (to as i32 + ox).min(clip.x1).min(canvas.width as i32));
        if x0 >= x1 {
            continue;
        }
        let start = row * wide + (x0 - ox) as usize;
        let over = &sheet[start..start + (x1 - x0) as usize];
        let to = y as usize * canvas.width;
        let under = &mut canvas.pixels[to + x0 as usize..to + x1 as usize];
        // Between two things there is nothing, and inside a picture nothing shows through.
        for (under, over) in under.chunks_mut(8).zip(over.chunks(8)) {
            if over.iter().all(|&px| px == 0) {
                continue;
            }
            if over.iter().all(|&px| px >> 24 == 0xFF) {
                under.copy_from_slice(over);
                continue;
            }
            for (under, &over) in under.iter_mut().zip(over) {
                *under = blend_premul_over(*under, over);
            }
        }
    }
}

/// Copies the opaque `pixels` (`width` across), their top left at `at`, onto what they cover of
/// `area`.
pub(super) fn copy(canvas: &mut Canvas<'_>, area: RectF, pixels: &[u32], width: usize, at: (f32, f32)) {
    if width == 0 {
        return;
    }
    let height = pixels.len() / width;
    let (ox, oy) = (at.0.round() as i32, at.1.round() as i32);
    let clip = ClipRect::from_rect_f(area).intersect(canvas.clip);
    let (x0, x1) = (clip.x0.max(ox).max(0), clip.x1.min(ox + width as i32).min(canvas.width as i32));
    let (y0, y1) = (clip.y0.max(oy).max(0), clip.y1.min(oy + height as i32).min(canvas.height as i32));
    if x0 >= x1 {
        return;
    }
    for y in y0..y1 {
        let from = (y - oy) as usize * width;
        let to = y as usize * canvas.width;
        canvas.pixels[to + x0 as usize..to + x1 as usize]
            .copy_from_slice(&pixels[from + (x0 - ox) as usize..from + (x1 - ox) as usize]);
    }
}

/// The Start Page's own colour, with no picture behind it: Safari's, one and the same all over. The
/// dark one is what Safari 27.2 shows here, the light one is from a picture of a Mac's own.
pub(super) fn page_ground(dark: bool) -> u32 {
    if dark { super::night::dusk(0xFF_232324) } else { 0xFF_E5E5E5 }
}

/// What is behind the Start Page on `area`: `picture`, made once for the page at its largest (no
/// sidebar, no bars) and centred across, so it moves with the panels over it and is never made
/// again for a bar; the page's own colour where there is none.
pub(super) fn backdrop(canvas: &mut Canvas<'_>, area: RectF, picture: Option<&IconBitmap>, dark: bool) {
    if picture.is_none_or(|p| (p.width as f32) < area.width || (p.height as f32) < area.height) {
        canvas.fill_rect(area, page_ground(dark));
    }
    if let Some(p) = picture.filter(|p| p.width > 1) {
        copy(canvas, area, &p.bgra_premul, p.width as usize, (area.x + (area.width - p.width as f32) * 0.5, area.y));
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::collections::HashMap;

    use mako_ui::tokens::ThemeTokens as Palette;
    use shell_ports::FontSourcePort;

    use super::super::pages::Section;
    use super::super::widgets::View;
    use super::super::widgets::sections::tests::page as safaris;
    use super::super::widgets::tests::page;
    use super::*;
    use crate::finder_fonts::Win32FontSource;

    #[test]
    fn a_row_is_looked_at_only_where_it_was_drawn() {
        let row = |on: &[usize]| {
            let mut pixels = vec![0u32; 200];
            on.iter().for_each(|&n| pixels[n] = 1);
            pixels
        };
        // Drawn between 60 and 120 each time.
        for (on, had, now) in [
            (&[60usize, 119][..], (0, 0), (60, 120)),
            (&[10, 70, 180], (10, 181), (10, 181)),
            (&[10, 70], (10, 110), (10, 71)),
            (&[10], (10, 110), (10, 11)),
            (&[180], (65, 181), (180, 181)),
            (&[100, 180], (65, 181), (100, 181)),
            (&[], (65, 110), (0, 0)),
            (&[], (0, 0), (0, 0)),
        ] {
            assert_eq!(span(&row(on), had, 60..120), now, "{on:?} from {had:?}");
        }
    }

    #[test]
    fn a_page_drawn_in_bands_is_the_same() {
        let (w, h) = (1700usize, 1000usize);
        let draw = |canvas: &mut Canvas<'_>, up: f32| {
            for y in canvas.clip.y0..canvas.clip.y1 {
                for x in canvas.clip.x0..canvas.clip.x1 {
                    canvas.blend_pixel(x, y, 0xFF00_0000 | (y as u32 + up as u32) << 11 | x as u32);
                }
            }
        };
        let page = RectF::new(3.0, 41.0, 1690.0, 950.0);
        let clip = ClipRect::from_rect_f(page);
        let (mut bands, mut whole) = (vec![7u32; w * h], vec![7u32; w * h]);
        in_bands(&mut Canvas::new(&mut bands, w, h).with_clip(clip), page, draw);
        draw(&mut Canvas::new(&mut whole, w, h).with_clip(clip), 0.0);
        assert!(bands == whole);
    }

    fn data(measured: &str) -> StartData {
        let mut data = page(12, 0, 0, 6);
        data.credit = true;
        data.items[1].view = View::Monitor(std::array::from_fn(|_| ("n".into(), measured.into())));
        data
    }

    /// A picture with a different colour in every pixel, so one out of place shows.
    fn picture(w: u32, h: u32) -> IconBitmap {
        IconBitmap::new(w, h, (0..w * h).map(|n| 0xFF00_0000 | (((n % w) * 7) & 0xFF) << 16 | (((n / w) * 5) & 0xFF) << 8 | 0x40).collect())
    }

    pub(in crate::sonari) fn key(area: RectF, scale: f32, dark: bool) -> ShotKey {
        ShotKey {
            width: area.width,
            height: area.height,
            scale,
            dark,
            deeper: false,
            look: Appearance::default(),
            lang: Language::default(),
            picture: 0,
            icons: 0,
        }
    }

    /// How many pixels of the two are not the same: more than a level or two apart, which is what is
    /// lost where what is half seen is laid on in one go and not in several.
    fn apart(a: &[u32], b: &[u32]) -> usize {
        let far = |a: u32, b: u32| (0..3).any(|n| ((a >> (n * 8)) as u8).abs_diff((b >> (n * 8)) as u8) > 2);
        a.iter().zip(b).filter(|(a, b)| far(**a, **b)).count()
    }

    #[test]
    fn a_page_that_is_scrolled_is_only_moved_and_draws_what_comes_in() {
        let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
        let (icons, pictures) = (HashMap::new(), HashMap::new());
        let strings = shell_core::sonari_strings_in(Language::default());
        for (data, dark, s) in [(page(12, 12, 9, 30), true, 1.0f32), (safaris(20, 12, 9, 9), false, 1.0), (safaris(20, 12, 9, 9), true, 1.5)] {
            let (w, h) = ((900.0 * s) as usize, (520.0 * s) as usize);
            let whole = RectF::new(0.0, 0.0, w as f32, h as f32);
            let picture = picture(w as u32, h as u32);
            let palette = super::super::material::dress(Palette::from_appearance(&Appearance::default(), dark));
            let laid = start_geometry(whole, s, &data, 0.0);
            let most = laid.height - whole.height;
            assert!(most > BAND as f32 * 3.0, "there is somewhere to go: {most}");
            let mut shot = StartShot::new(key(whole, s, dark), data.clone(), laid, None);
            let look = PageLook {
                strings,
                palette: &palette,
                scale: s,
                icons: &icons,
                pictures: &pictures,
                cover: None,
                credit: None,
                inks: None,
                pressed: None,
                links: [0.0; 5],
            };
            let mut painter = Painter { scene: &mut scene, picture: Some(&picture), look, credit: 0.0 };
            // Down to its end a little at a time, between two pixels as a glide goes, and back at once.
            for (n, scroll) in [0.0, 7.4, 40.0, 133.6, BAND as f32 * 3.0, most, 0.0].into_iter().enumerate() {
                let (left, of) = shot.left(scroll);
                assert!(if n == 0 { left == of } else if n < 5 { left <= 3 } else { true }, "{scroll} draws {left} of {of}");
                while painter.draw_band(&mut shot, scroll) {}
                assert_eq!(shot.left(scroll).0, 0, "once");
                let geom = start_geometry(whole, s, &data, scroll);
                let (mut again, mut kept) = (vec![0u32; w * h], vec![0u32; w * h]);
                painter.paint(&mut Canvas::new(&mut again, w, h), whole, (0.0, 0.0), &geom, &data, None, StartLayer::Whole);
                painter.show(&mut Canvas::new(&mut kept, w, h), whole, &geom, &shot, (0.0, 0.0), scroll, None);
                assert_eq!(apart(&again, &kept), 0, "at {scroll} dark {dark} at {s}");
            }
            // One with more on it than is kept: it goes on from further down.
            let far = StartData { ..data.clone() };
            assert!(shot.take(&far, start_geometry(whole, s, &far, 0.0)).is_empty(), "nothing changed");
        }
    }

    #[test]
    fn wherever_a_page_is_scrolled_to_the_sheet_reaches_it_and_stays() {
        let data = page(12, 0, 0, 6);
        for (high, content) in [(520.0, 300.0), (520.0, 540.0), (512.0, 512.0), (808.0, 812.0), (808.0, 1500.0), (700.0, 9000.0)] {
            let whole = RectF::new(0.0, 0.0, 300.0, high);
            let mut laid = start_geometry(whole, 1.0, &data, 0.0);
            laid.height = content;
            let mut shot = StartShot::new(key(whole, 1.0, true), data.clone(), laid, None);
            // Past its end too: the page is taller while its widgets are moved.
            for scroll in (0..content as usize + 400).step_by(7).map(|n| n as f32) {
                let bands = shot.bands_at(scroll);
                shot.drawn[bands].fill(true);
                assert_eq!(shot.lacks(scroll), None, "{high} of {content} at {scroll}: drawn, it is drawn");
                let at = shot.lies_at(scroll);
                assert!(at <= 0.0 && at + shot.rows() as f32 >= high, "{high} of {content} at {scroll}: {at}");
            }
        }
    }

    #[test]
    fn a_long_page_is_kept_where_it_is_seen() {
        let whole = RectF::new(0.0, 0.0, 900.0, 520.0);
        let data = safaris(20, 12, 9, 9);
        let mut laid = start_geometry(whole, 1.0, &data, 0.0);
        laid.height = 9000.0;
        let mut shot = StartShot::new(key(whole, 1.0, true), data, laid, None);
        assert!(shot.sheet.len() <= 900 * (520 * KEPT + BAND * 2), "no more than so many of its pages");
        let first = shot.geom.panels[0].rect.y;
        for scroll in [0.0f32, 900.0, 4000.0, 8480.0, 300.0, 0.0] {
            shot.drawn.fill(true);
            let (left, of) = shot.left(scroll);
            assert!(left == 0 || left == of);
            assert!((0.0..=(shot.rows() - 520) as f32).contains(&-shot.lies_at(scroll)), "it reaches there: {scroll}");
            assert_eq!(shot.geom.panels[0].rect.y + shot.top as f32, first, "and is laid out from there");
        }
    }

    #[test]
    fn kept_the_page_looks_as_it_does_drawn_again() {
        let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
        let (icons, pictures) = (HashMap::new(), HashMap::new());
        let strings = shell_core::sonari_strings_in(Language::default());
        // Long enough to run under the panels.
        let credit = "P".repeat(48);
        for (dark, s) in [(false, 1.0f32), (true, 1.0), (true, 1.5)] {
            let px = |dips: f32| (dips * s).round();
            let (w, h, tall) = (px(1340.0) as usize, px(678.0) as usize, px(730.0) as usize);
            let whole = RectF::new(0.0, 0.0, w as f32, h as f32);
            let picture = picture(w as u32, h as u32);
    let palette = super::super::material::dress(Palette::from_appearance(&Appearance::default(), dark));
            let (before, data) = (data("1"), data("22"));
            let mut shot = StartShot::new(key(whole, s, dark), before.clone(), start_geometry(whole, s, &before, 0.0), None);
            let mut with = |act: &mut dyn FnMut(&mut Painter<'_>)| {
                let look = PageLook {
                    strings,
                    palette: &palette,
                    scale: s,
                    icons: &icons,
                    pictures: &pictures,
                    cover: None,
                    credit: Some(&credit),
                    inks: None,
                    pressed: None,
                    links: [0.0; 5],
                };
                act(&mut Painter { scene: &mut scene, picture: Some(&picture), look, credit: 420.0 * s });
            };
            // Drawn a few rows at a time, then the monitor measured something else.
            with(&mut |p| while p.draw_band(&mut shot, 0.0) {});
            assert_eq!(shot.lacks(0.0), None);
            let parts = shot.take(&data, start_geometry(whole, s, &data, 0.0));
            assert!(!parts.is_empty() && parts.iter().all(|r| r.height < 200.0 * s), "only the monitor: {parts:?}");
            with(&mut |p| parts.iter().for_each(|&part| p.draw_again(&mut shot, part)));
            assert!(shot.take(&data, start_geometry(whole, s, &data, 0.0)).is_empty(), "once");
            // The tab row coming down, then the sidebar part of the way open.
            for (left, top) in [(0.0, 52.0), (0.0, 69.0), (0.0, 86.0), (120.0, 86.0), (240.0, 52.0)] {
                let page = RectF::new(px(left), px(top), w as f32 - px(left), tall as f32 - px(top));
                let geom = start_geometry(page, s, &data, 0.0);
                let Drawn { area, by, .. } = drawn_on(whole, page, &geom, (&data, None, None), 0.0, s).expect("only moved");
                assert_eq!(area, whole);
                let credit = geom.credit.expect("a credit");
                assert!(geom.panels.iter().any(|p| p.rect.bottom() > credit.y && p.rect.x < 420.0 * s), "the credit runs under a panel");
                for hovered in [
                    None,
                    Some(PageHit::StartSearch),
                    Some(PageHit::StartAddShortcut),
                    Some(PageHit::StartCustomize),
                    Some(PageHit::Start(Section::Favorites, 3)),
                    Some(PageHit::Start(Section::Closed, 1)),
                ] {
                    let (mut again, mut kept) = (vec![0u32; w * tall], vec![0u32; w * tall]);
                    with(&mut |p| {
                        p.paint(&mut Canvas::new(&mut again, w, tall), page, by, &geom, &data, hovered, StartLayer::Whole);
                        p.show(&mut Canvas::new(&mut kept, w, tall), page, &geom, &shot, by, 0.0, hovered);
                    });
                    assert_eq!(apart(&again, &kept), 0, "{page:?} {hovered:?} dark {dark} at {s}");
                }
            }
        }
    }

    #[test]
    fn a_narrow_page_is_drawn_on_its_own_size() {
        let data = data("1");
        let whole = RectF::new(0.0, 0.0, 900.0, 678.0);
        // The sidebar leaves it no room for the same column.
        let page = RectF::new(240.0, 52.0, 660.0, 626.0);
        let geom = start_geometry(page, 1.0, &data, 0.0);
        let Drawn { area, by, .. } = drawn_on(whole, page, &geom, (&data, None, None), 0.0, 1.0).expect("drawn as it is");
        assert_eq!((area.width, area.height, by), (660.0, 626.0, (240.0, 52.0)));
    }

    #[test]
    fn a_page_laid_out_differently_is_not_only_moved() {
        let data = data("1");
        let whole = start_geometry(RectF::new(0.0, 0.0, 900.0, 678.0), 1.0, &data, 0.0);
        // The sidebar leaves a narrow window no room for the same column.
        let narrow = start_geometry(RectF::new(240.0, 52.0, 660.0, 678.0), 1.0, &data, 0.0);
        assert!(whole.moved_to(&narrow).is_none());
    }

    #[test]
    fn an_empty_page_is_moved_by_its_middle_and_its_top() {
        let data = StartData::default();
        let (whole, page) = (RectF::new(0.0, 0.0, 900.0, 678.0), RectF::new(240.0, 52.0, 660.0, 626.0));
        let geom = start_geometry(page, 1.0, &data, 0.0);
        let Drawn { area, by, .. } = drawn_on(whole, page, &geom, (&data, None, None), 0.0, 1.0).expect("moved");
        assert_eq!((area, by), (whole, (120.0, 52.0)));
    }
}
