//! Drawing the window. All sizes are in pixels.
//!
//! A frame paints only the parts of the window that changed. What is behind is copied from what was
//! painted once, and the glass of the tabs is blurred again only when something under it moved.

use finder_core::{FileKind, FinderTheme};
use finder_render::MacIconAtlas;
use mako_chrome::{
    ChromeAnimation, ChromeClipRect, ChromeLayout, ChromeThemeMode, TrafficLightPalette,
    TrafficLightRasterCache, WindowChromeState, render_traffic_lights_animated,
};
use mako_ui::color::with_alpha;
use mako_ui::glass_pane::GlassPane;
use mako_ui::text::SpanDecoration;
use mako_ui::widgets::button::{ButtonMotion, ButtonPhysics};
use mako_ui::widgets::scrollbar::overlay_scrollbar_thumb;
use mako_ui::widgets::segmented::{GlassTab, PillMotion, draw_glass_tabs};
use mako_ui::widgets::text_field::{FieldStyle, TextField};
use mako_ui::{Canvas, ClipRect, FontFace, RectF, TextEngine, ThemeTokens, inset_rect};
use shell_core::i18n::{active_language, desktop_strings, fill, finder_strings, space_strings};
use shell_core::{Appearance, IconBitmap};

use super::facts::Info;
use super::layout::{
    ARROW, BAR, BODY, CARD, Deed, FOLDER_PAD, HERO, ICON, Item, LABEL, LINE, Line, NAME, NOTE, PAD, Page, ROW, SIGN,
    TAG, Tab, VALUE, What, icon_rect, letters, name_rect, page_top, seen_rect, tab_rects, under_page,
    whole,
};
use super::permissions::{Kind, Privilege, Rule};
use super::signs::{Sign, Signs};
use super::wash::{self, Art, Of, Wash};

/// How far a page comes from as it comes in, in DIPs.
const COMES_FROM: f32 = 26.0;
/// Room around a page on a layer of its own, for the ring of what the keyboard is on.
pub(super) const AROUND: f32 = 8.0;

/// What the pointer and the keyboard are on.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Marks {
    pub(super) focused: Option<Deed>,
    /// The keyboard brought the focus there, so it shows.
    pub(super) ring: bool,
    /// Files are held over the icon.
    pub(super) over_icon: bool,
}

/// One page going and another coming, each on a layer of its own.
pub(super) struct Turn {
    /// Which side the new one comes from: 1 is the right.
    pub(super) side: f32,
    pub(super) was: IconBitmap,
    /// How much further down the old one is than the new one would have it.
    pub(super) was_down: f32,
    /// `None` while it has to be drawn again.
    pub(super) is: Option<IconBitmap>,
    /// For how long, in seconds.
    pub(super) since: f32,
}

/// How much of its way something has gone after `t` seconds: a spring that does not go past its end.
fn arrived(t: f32, pull: f32) -> f32 {
    let t = t.max(0.0) * pull;
    1.0 - (1.0 + t) * (-t).exp()
}

impl Turn {
    /// How much of the old one has gone.
    fn gone(&self) -> f32 {
        arrived(self.since, 26.0)
    }

    /// How much of the way the row of cards `n` of the new one has come: each a little after the
    /// one over it.
    fn came(&self, n: usize) -> f32 {
        arrived(self.since - 0.03 - 0.025 * n.min(5) as f32, 21.0)
    }

    pub(super) fn is_over(&self, rows: usize) -> bool {
        self.came(rows) > 0.994
    }
}

/// All that a frame shows.
pub(super) struct Frame<'a> {
    pub(super) info: &'a Info,
    pub(super) page: &'a Page,
    pub(super) turn: Option<&'a Turn>,
    pub(super) tabs: &'a [Tab],
    pub(super) pill: Option<PillMotion>,
    /// How much of its turn what is waited for has gone, 0 to 1.
    pub(super) spin: f32,
    /// How far down it is scrolled, how tall all of it is, how much its scrollbar shows, and whether that is wide.
    pub(super) scroll: (f32, f32, f32, bool),
    /// How much of the picture has come in over the one before.
    pub(super) came: f32,
    pub(super) marks: &'a Marks,
    pub(super) buttons: &'a ButtonPhysics<Deed>,
    pub(super) name: &'a TextField,
    pub(super) comment: &'a TextField,
    pub(super) rules: &'a [Rule],
}

pub(super) type Chrome<'a> = (&'a ChromeLayout, &'a WindowChromeState, &'a ChromeAnimation);

pub(super) struct Painter {
    pub(super) text: TextEngine,
    atlas: MacIconAtlas,
    lights: TrafficLightRasterCache,
    signs: Signs,
    pub(super) wash: Wash,
    glass: GlassPane,
    pub(super) tokens: ThemeTokens,
    pub(super) appearance: Appearance,
    pub(super) scale: f32,
    /// Counts the pictures and icons there were at the top.
    pub(super) art: u32,
}

/// Where the letters of a name go in its field.
pub(super) fn name_room(rect: RectF, s: f32) -> RectF {
    // The field itself starts a little further in.
    let pad = whole(FOLDER_PAD, s) - 4.0;
    RectF::new(rect.x + pad, rect.y, rect.width - pad * 2.0, rect.height)
}

/// Where the first letter of a comment is in its card.
pub(super) fn comment_start(card: RectF, s: f32) -> (f32, f32) {
    (card.x + whole(PAD, s), card.y + whole(34.0, s))
}

impl Painter {
    pub(super) fn new(text: TextEngine, tokens: ThemeTokens, appearance: Appearance, scale: f32) -> Self {
        Self {
            text,
            atlas: MacIconAtlas::new(),
            lights: TrafficLightRasterCache::new(),
            signs: Signs::default(),
            wash: Wash::default(),
            glass: GlassPane::default(),
            tokens,
            appearance,
            scale,
            art: 0,
        }
    }

    /// Writes `words` from `x` on, standing on the second of `at`; returns how wide they are.
    fn say(&mut self, canvas: &mut Canvas<'_>, words: &str, at: (f32, f32), look: (FontFace, f32), ink: u32) -> f32 {
        let plain = SpanDecoration::default();
        self.text.draw_decorated_span(canvas, words, at.0, at.1.round(), look.0, look.1, ink, plain)
    }

    /// The same, ending at `x`.
    fn say_until(&mut self, canvas: &mut Canvas<'_>, words: &str, at: (f32, f32), look: (FontFace, f32), ink: u32) {
        let wide = self.text.measure_width(words, look.0, look.1);
        self.say(canvas, words, (at.0 - wide, at.1), look, ink);
    }

    /// The same, cut where it does not fit in `room`.
    fn say_in(
        &mut self,
        canvas: &mut Canvas<'_>,
        words: &str,
        at: (f32, f32),
        room: f32,
        look: (FontFace, f32),
        ink: u32,
    ) -> f32 {
        let words = self.cut(words, room, look);
        self.say(canvas, &words, at, look, ink)
    }

    /// `words` with their end left out where they do not fit.
    pub(super) fn cut(&mut self, words: &str, room: f32, (face, px): (FontFace, f32)) -> String {
        if self.text.measure_width(words, face, px) <= room {
            return words.to_owned();
        }
        let letters: Vec<char> = words.chars().collect();
        let of = |kept: usize| -> String {
            let kept: String = letters[..kept].iter().collect();
            format!("{}\u{2026}", kept.trim_end())
        };
        let (mut fits, mut not) = (0, letters.len());
        while fits + 1 < not {
            let middle = usize::midpoint(fits, not);
            if self.text.measure_width(&of(middle), face, px) <= room { fits = middle } else { not = middle }
        }
        of(fits)
    }

    /// What is told less loudly. Over a picture's colours it takes more than on a plain window.
    fn dim(&self) -> u32 {
        if self.tokens.dark { 0xB3FF_FFFF } else { 0xFF56_5963 }
    }

    /// White on the dark, black on the light, `part` of it.
    fn veil(&self, part: f32) -> u32 {
        with_alpha(if self.tokens.dark { 0xFFFF_FFFF } else { 0xFF00_0000 }, part)
    }

    pub(super) fn name_style(&self) -> FieldStyle {
        let t = self.tokens;
        FieldStyle {
            face: FontFace::Bold,
            size_px: letters(NAME, self.scale),
            text: t.primary,
            placeholder: t.muted,
            selection: with_alpha(t.blue, 0.32),
            caret: t.blue,
        }
    }

    /// The icon of what the window is about, by itself.
    pub(super) fn icon_of(&mut self, info: &Info, side: u32) -> IconBitmap {
        let mut dots = vec![0u32; (side * side) as usize];
        let mut canvas = Canvas::new(&mut dots, side as usize, side as usize);
        self.paint_icon(&mut canvas, info, RectF::new(0.0, 0.0, side as f32, side as f32));
        IconBitmap { width: side, height: side, bgra_premul: dots }
    }

    /// Paints what is behind it all, down to `tall`, where that is not done yet. Returns whether
    /// there is another picture, which comes in over the one before where that is to be seen.
    pub(super) fn dress(&mut self, info: &Info, width: usize, tall: usize, slowly: bool) -> bool {
        let of = Of {
            width,
            scale: self.scale,
            background: self.tokens.background | 0xFF00_0000,
            dark: self.tokens.dark,
            art: self.art,
        };
        if self.wash.is(of, tall) {
            return false;
        }
        let another = !self.wash.is(of, 0);
        let icon = (another && info.picture.is_none()).then(|| self.icon_of(info, whole(ICON, self.scale) as u32));
        let art = match (&info.picture, &icon) {
            (Some(picture), _) if covers(info, picture) => Some(Art::Cover(picture)),
            (Some(picture), _) => Some(Art::Sheet(picture)),
            (None, icon) => icon.as_ref().map(Art::Icon),
        };
        self.wash.paint(of, tall, art, slowly);
        another
    }

    /// Paints again the `parts` of the window that changed, on what `pixels` had before.
    pub(super) fn paint(
        &mut self,
        pixels: &mut [u32],
        size: (usize, usize),
        frame: &Frame<'_>,
        chrome: Chrome<'_>,
        parts: &[ClipRect],
    ) {
        for part in parts {
            let mut canvas = Canvas::new(pixels, size.0, size.1);
            let mut canvas = canvas.with_clip(*part);
            if !canvas.clip.is_empty() {
                self.paint_part(&mut canvas, frame, chrome);
            }
        }
    }

    fn paint_part(&mut self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, chrome: Chrome<'_>) {
        let s = self.scale;
        let (w, h) = (canvas.width as f32, canvas.height as f32);
        let scrolled = frame.scroll.0.round().max(0.0);
        self.wash.show(canvas, scrolled as usize, frame.came);
        self.paint_name(canvas, frame, RectF { y: name_rect(w, s).y - scrolled, ..name_rect(w, s) });
        let top = page_top(s) - scrolled;
        match frame.turn {
            Some(turn) => self.paint_turn(canvas, frame.page, turn, top),
            None => self.paint_page(canvas, frame, top),
        }
        // What is scrolled goes out before it is under the tabs or the Marbles.
        let left = frame.scroll.1 - scrolled - h;
        let (under, bar) = (under_page(s), whole(BAR, s));
        if left > 0.5 || frame.turn.is_some() {
            let much = if frame.turn.is_some() { 1.0 } else { (left / (18.0 * s)).min(1.0) };
            let area = RectF::new(0.0, h - under - 6.0 * s, w, under + 6.0 * s);
            self.wash.veil(canvas, area, scrolled as usize, much, false);
        }
        let past = scrolled - (whole(HERO, s) - whole(64.0, s) - bar);
        if past > 0.0 {
            let area = RectF::new(0.0, 0.0, w, bar + 14.0 * s);
            self.wash.veil(canvas, area, scrolled as usize, (past / (18.0 * s)).min(1.0), true);
        }
        let (seen, wide) = (seen_rect((w, h), s), frame.scroll.3);
        if let Some(thumb) = overlay_scrollbar_thumb(seen, frame.scroll.0, frame.scroll.1 - h, wide, s) {
            canvas.fill_rounded_rect(thumb, thumb.width * 0.5, with_alpha(self.dim(), frame.scroll.2));
        }
        self.paint_tabs(canvas, frame, (w, h));
        let (layout, state, motion) = chrome;
        let clip = canvas.clip;
        render_traffic_lights_animated(
            canvas.pixels,
            canvas.width,
            canvas.height,
            ChromeClipRect { x0: clip.x0, y0: clip.y0, x1: clip.x1, y1: clip.y1 },
            &layout.traffic_lights,
            state,
            &motion.snapshot(),
            &TrafficLightPalette::for_mode(if self.tokens.dark { ChromeThemeMode::Dark } else { ChromeThemeMode::Light }),
            &mut self.lights,
        );
    }

    fn paint_name(&mut self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, rect: RectF) {
        let s = self.scale;
        let around = RectF::new(rect.x, rect.y - 4.0 * s, rect.width, rect.height + 30.0 * s);
        if !canvas.is_visible(around) {
            return;
        }
        if frame.marks.over_icon || frame.marks.focused == Some(Deed::Icon) {
            let icon = icon_rect(canvas.width as f32, s);
            let icon = RectF { y: icon.y - frame.scroll.0.round(), ..icon };
            let blue = with_alpha(self.tokens.blue, if frame.marks.over_icon { 1.0 } else { 0.75 });
            canvas.focus_ring(icon, 20.0 * s, blue, s);
        }
        let style = self.name_style();
        let (writes, room) = (frame.marks.focused == Some(Deed::Name), name_room(rect, s));
        if writes {
            canvas.fill_rounded_rect(rect, 9.0 * s, self.veil(if self.tokens.dark { 0.1 } else { 0.05 }));
            frame.name.draw(&mut self.text, canvas, room, &style, true, "");
            canvas.focus_ring(rect, 9.0 * s, with_alpha(self.tokens.blue, 0.75), s);
        } else {
            let hover = frame.buttons.motion(Deed::Name).hover.clamp(0.0, 1.0);
            canvas.fill_rounded_rect(rect, 9.0 * s, self.veil(0.08 * hover));
            let at = (rect.x + whole(FOLDER_PAD, s), rect.center_y() + style.size_px * 0.354);
            let room = rect.width - whole(FOLDER_PAD, s) * 2.0;
            self.say_in(canvas, &frame.info.name(), at, room, (style.face, style.size_px), style.text);
        }
        let at = (rect.x + whole(FOLDER_PAD, s), rect.bottom() + 15.0 * s);
        let room = rect.width - whole(FOLDER_PAD, s) * 2.0;
        let ink = self.dim();
        self.say_in(canvas, &frame.info.under_name(), at, room, (FontFace::Regular, letters(BODY, s)), ink);
    }

    /// The page at rest, or on its way on layers.
    fn paint_page(&mut self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, top: f32) {
        for Item { what, rect } in &frame.page.items {
            let rect = RectF { y: rect.y + top, ..*rect };
            if canvas.is_visible(rect) {
                self.paint_item(canvas, frame, what, rect, top);
            }
        }
    }

    /// `frame`'s page on a layer of its own, with [`AROUND`] over and under it.
    pub(super) fn layer(&mut self, frame: &Frame<'_>, width: usize) -> IconBitmap {
        let around = whole(AROUND, self.scale);
        let tall = |down: f32| (down + around * 2.0).ceil().max(1.0) as usize;
        let was = frame.turn.map_or(0.0, |turn| turn.was_down + turn.was.height as f32 - around * 2.0);
        let height = tall(frame.page.height.max(was));
        let mut dots = vec![0u32; width * height];
        let mut canvas = Canvas::new(&mut dots, width, height);
        match frame.turn {
            Some(turn) => self.paint_turn(&mut canvas, frame.page, turn, around),
            None => self.paint_page(&mut canvas, frame, around),
        }
        IconBitmap { width: width as u32, height: height as u32, bgra_premul: dots }
    }

    fn paint_turn(&self, canvas: &mut Canvas<'_>, page: &Page, turn: &Turn, top: f32) {
        let (around, far) = (whole(AROUND, self.scale), turn.side * COMES_FROM * self.scale);
        let y = (top - around).round() as i32;
        let gone = turn.gone();
        let was_at = ((-far * gone).round() as i32, y + turn.was_down.round() as i32);
        wash::lay(canvas, &turn.was, was_at, (1.0 - gone * 1.6).max(0.0));
        let Some(is) = &turn.is else { return };
        let bands = page.bands();
        for n in 0..bands.len().max(1) {
            let start = |n: usize| bands.get(n).map(|band| band - whole(5.0, self.scale) + around);
            let from = if n == 0 { 0.0 } else { start(n).unwrap_or_default() };
            let to = start(n + 1).unwrap_or(is.height as f32);
            let band = ClipRect { x0: 0, y0: y + from as i32, x1: canvas.width as i32, y1: y + to as i32 };
            let mut canvas = canvas.with_clip(band);
            let came = turn.came(n);
            wash::lay(&mut canvas, is, ((far * (1.0 - came)).round() as i32, y), came);
        }
    }

    fn paint_tabs(&mut self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, size: (f32, f32)) {
        let (s, t) = (self.scale, self.tokens);
        let (track, places) = tab_rects(size, frame.tabs.len(), s);
        let reach = 30.0 * s;
        if !canvas.is_visible(RectF::new(track.x - reach, track.y - reach, track.width + reach * 2.0, track.height + reach * 2.0)) {
            return;
        }
        let side = whole(21.0, s) as u32;
        let icons: Vec<Vec<u8>> = frame.tabs.iter().map(|tab| self.signs.get(Sign::of_tab(*tab), side).to_vec()).collect();
        let tabs: Vec<GlassTab<'_>> = frame
            .tabs
            .iter()
            .zip(places)
            .zip(&icons)
            .map(|((tab, rect), icon)| GlassTab {
                rect,
                label: tab.title(),
                icon,
                hover: frame.buttons.motion(Deed::Tab(*tab)).hover,
                focused: frame.marks.ring && frame.marks.focused == Some(Deed::Tab(*tab)),
            })
            .collect();
        let glass = self.appearance.glass;
        draw_glass_tabs(canvas, &mut self.glass, &mut self.text, track, &tabs, frame.pill, glass, &t, s);
    }

    /// The pane under something told.
    fn paint_card(&self, canvas: &mut Canvas<'_>, rect: RectF, radius: f32) {
        let (s, dark) = (self.scale, self.tokens.dark);
        let (fill, top, low) =
            if dark { (0x14FF_FFFF, 0x20FF_FFFF, 0x0CFF_FFFF) } else { (0xBAFF_FFFF, 0xD0FF_FFFF, 0x12_00_00_00) };
        canvas.fill_rounded_rect(rect, radius * s, fill);
        canvas.stroke_rounded_rect_specular(rect, radius * s, top, low);
    }

    /// The light on something the pointer is on or presses.
    fn paint_light(&self, canvas: &mut Canvas<'_>, rect: RectF, radius: f32, motion: ButtonMotion) {
        let part = 0.05 * motion.hover.clamp(0.0, 1.0) + 0.06 * motion.press.clamp(0.0, 1.0);
        if part > 0.002 {
            canvas.fill_rounded_rect(rect, radius, self.veil(part));
        }
    }

    /// `sign` in a circle.
    fn paint_sign(&mut self, canvas: &mut Canvas<'_>, sign: Sign, (cx, cy): (f32, f32), size: f32, inks: (u32, u32)) {
        let side = (size * self.scale).round();
        // On whole pixels, so that every one of them looks the same.
        let (x, y) = ((cx - side * 0.5).round(), (cy - side * 0.5).round());
        canvas.fill_circle(x + side * 0.5, y + side * 0.5, side * 0.5, inks.0);
        let icon = (side * 0.6 * 0.5).round() * 2.0 + side % 2.0;
        self.paint_plain_sign(canvas, sign, (x + side * 0.5, y + side * 0.5), icon, inks.1);
    }

    fn paint_plain_sign(&mut self, canvas: &mut Canvas<'_>, sign: Sign, (cx, cy): (f32, f32), side: f32, ink: u32) {
        canvas.blit_centered_mask(self.signs.get(sign, side.max(1.0) as u32), cx, cy, ink);
    }

    /// What a card of `rect` is called.
    fn paint_label(&mut self, canvas: &mut Canvas<'_>, rect: RectF, label: &str) -> f32 {
        let s = self.scale;
        let (at, ink) = ((rect.x + whole(PAD, s), rect.y + 26.0 * s), self.dim());
        self.say(canvas, label, at, (FontFace::Regular, letters(LABEL, s)), ink)
    }

    /// A title over a note, beside a sign, in the middle of `rect`.
    fn paint_two_lines(&mut self, canvas: &mut Canvas<'_>, rect: RectF, room: f32, title: &str, note: &str) {
        let s = self.scale;
        let (x, cy, ink) = (rect.x + whole(14.0 + 34.0 + 11.0, s), rect.center_y(), self.dim());
        let room = room - (x - rect.x);
        self.say_in(canvas, title, (x, cy - 2.5 * s), room, (FontFace::Semibold, letters(BODY, s)), self.tokens.primary);
        self.say_in(canvas, note, (x, cy + 14.5 * s), room, (FontFace::Regular, letters(LABEL, s)), ink);
    }

    /// `rect` is where it goes, and `top` is where its page starts.
    fn paint_item(&mut self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, what: &What, rect: RectF, top: f32) {
        let (s, t, info, strings) = (self.scale, self.tokens, frame.info, finder_strings());
        let (dim, pad, cy) = (self.dim(), whole(PAD, s), rect.center_y());
        let body = (FontFace::Regular, letters(BODY, s));
        let strong = (FontFace::Semibold, body.1);
        let stands = cy + body.1 * 0.354;
        let sign_at = (rect.x + whole(14.0 + 17.0, s), cy);
        match what {
            What::Card => self.paint_card(canvas, rect, CARD),
            What::Rule => canvas.fill_rect(rect, self.veil(if t.dark { 0.09 } else { 0.07 })),
            What::Tile(tile) => {
                self.paint_label(canvas, rect, tile.label);
                let (x, room) = (rect.x + pad, rect.width - pad * 2.0);
                self.say_in(canvas, &tile.value, (x, rect.y + 51.0 * s), room, (FontFace::Semibold, letters(VALUE, s)), t.primary);
                self.say_in(canvas, &tile.note, (x, rect.y + 71.5 * s), room, (FontFace::Regular, letters(NOTE, s)), dim);
            }
            What::Space(told, used) => {
                self.paint_label(canvas, rect, strings.info_space);
                let (x, room) = (rect.x + pad, rect.width - pad * 2.0);
                self.say_in(canvas, told, (x, rect.y + 51.0 * s), room, (FontFace::Semibold, letters(VALUE, s)), t.primary);
                let track = RectF::new(x, rect.y + whole(65.0, s), room, whole(9.0, s));
                canvas.fill_rounded_rect(track, track.height * 0.5, self.veil(if t.dark { 0.14 } else { 0.09 }));
                let full = RectF { width: (room * used.clamp(0.0, 1.0)).max(track.height), ..track };
                // A disk with hardly any room left says so.
                let ink = if *used > 0.92 { t.destructive } else { t.blue };
                canvas.fill_rounded_rect(full, full.height * 0.5, ink);
            }
            What::Place(folders) => {
                self.paint_label(canvas, rect, strings.preview_where);
                for (n, (name, place)) in folders.iter().enumerate() {
                    let place = RectF { y: place.y + top, ..*place };
                    let motion = frame.buttons.motion(Deed::Folder(n));
                    self.paint_light(canvas, place, 8.0 * s, ButtonMotion { hover: motion.hover * 1.5, ..motion });
                    let inner = whole(FOLDER_PAD, s);
                    let at = (place.x + inner, place.center_y() + strong.1 * 0.354);
                    let name = self.cut(name, place.width - inner * 2.0 + 1.0, strong);
                    self.say(canvas, &name, at, strong, t.primary);
                    if n + 1 < folders.len() {
                        let at = (place.right() + ARROW * 0.5 * s, place.center_y());
                        self.paint_plain_sign(canvas, Sign::Inside, at, whole(11.0, s), with_alpha(dim, 0.8));
                    }
                    self.ring(canvas, frame, Deed::Folder(n), place, 8.0);
                }
            }
            What::Tags(tags) => {
                let wide = self.paint_label(canvas, rect, strings.tags);
                // The one under the pointer, or those it has.
                let over = tags.iter().find(|(tag, _)| frame.buttons.motion(Deed::Tag(*tag)).hover > 0.5);
                let over = over.or_else(|| tags.iter().find(|(tag, _)| self.is_marked(frame, Deed::Tag(*tag))));
                let names = match over {
                    Some((tag, _)) => tag.label().to_owned(),
                    None => info.tags.iter().map(|tag| tag.label()).collect::<Vec<_>>().join(", "),
                };
                let look = (FontFace::Regular, letters(LABEL, s));
                let names = self.cut(&names, rect.width - pad * 2.0 - wide - 14.0 * s, look);
                self.say_until(canvas, &names, (rect.right() - pad, rect.y + 26.0 * s), look, t.primary);
                for (tag, place) in tags {
                    let place = RectF { y: place.y + top, ..*place };
                    let motion = frame.buttons.motion(Deed::Tag(*tag));
                    let grown = s * (1.0 + 0.08 * motion.hover - 0.08 * motion.press + 0.12 * motion.pop.clamp(-1.0, 1.0));
                    let (cx, cy) = (place.center_x(), place.center_y());
                    let on = info.tags.contains(tag);
                    canvas.fill_circle(cx, cy, if on { 9.5 } else { 12.5 } * grown, tag.argb());
                    if on {
                        let r = (TAG * 0.5 - 0.9) * grown;
                        canvas.fill_sdf(inset_rect(place, -3.0 * s), tag.argb(), |x, y| ((x - cx).hypot(y - cy) - r).abs() - 1.1 * s);
                    }
                    self.ring(canvas, frame, Deed::Tag(*tag), place, TAG * 0.5);
                }
            }
            What::Fact(label, lines) => {
                if let [line] = lines.as_slice()
                    && rect.height <= whole(ROW, s)
                {
                    self.say(canvas, label, (rect.x + pad, stands), body, dim);
                    return self.say_until(canvas, line, (rect.right() - pad, stands), strong, t.primary);
                }
                self.say(canvas, label, (rect.x + pad, rect.y + 24.0 * s), body, dim);
                for (n, line) in lines.iter().enumerate() {
                    let y = rect.y + whole(33.0, s) + whole(LINE, s) * n as f32 + 14.0 * s;
                    self.say(canvas, line, (rect.x + pad, y), body, t.primary);
                }
            }
            What::Getting => {
                self.paint_spinner(canvas, frame.spin, (rect.x + pad + 8.0 * s, cy));
                self.say(canvas, strings.info_getting, (rect.x + pad + 26.0 * s, stands), body, dim);
            }
            What::Comments(lines) => self.paint_comments(canvas, frame, lines, rect),
            What::Flag(deed, label, on) => {
                let motion = frame.buttons.motion(*deed);
                let less = 2.0 * s * motion.press.clamp(-0.5, 1.2);
                let rect = inset_rect(rect, less);
                self.paint_card(canvas, rect, CARD);
                self.paint_light(canvas, rect, CARD * s, motion);
                let sign = if *deed == Deed::Lock { Sign::Lock } else { Sign::Unseen };
                let lit = *on != Some(false);
                let inks = if lit { (t.blue, 0xFFFF_FFFF) } else { (self.veil(0.1), t.primary) };
                self.paint_sign(canvas, sign, sign_at, 34.0 + 3.0 * motion.pop.clamp(-1.0, 1.0), inks);
                let words = space_strings(active_language());
                let state = on.map_or("\u{2013}", |on| if on { words.yes } else { words.no });
                self.paint_two_lines(canvas, rect, rect.width - 8.0 * s, label, state);
                self.ring(canvas, frame, *deed, rect, CARD);
            }
            What::Program(n) => {
                let Some(program) = info.programs.get(*n) else { return };
                self.paint_row(canvas, frame, Deed::Program(*n), rect);
                let side = whole(SIGN, s);
                let icon = RectF::new(rect.x + pad, (cy - side * 0.5).round(), side, side);
                match info.program_icons.iter().find(|(of, _)| of == program) {
                    Some((_, picture)) => canvas.blit_bitmap(picture, icon, 1.0),
                    None => canvas.fill_rounded_rect(icon, 6.5 * s, self.veil(0.1)),
                }
                let (x, ends) = (icon.right() + 11.0 * s, rect.right() - pad - 26.0 * s);
                let is_usual = info.programs.is_usual(*n);
                let usual = if is_usual { strings.info_usual } else { "" };
                let look = (FontFace::Regular, letters(LABEL, s));
                let beside = self.text.measure_width(usual, look.0, look.1) + if is_usual { 9.0 * s } else { 0.0 };
                let wide = self.say_in(canvas, program, (x, stands), ends - x - beside, strong, t.primary);
                self.say(canvas, usual, (x + wide + 9.0 * s, stands), look, dim);
                if info.opens_with() == Some(program) {
                    let at = (rect.right() - pad - 8.0 * s, cy);
                    self.paint_plain_sign(canvas, Sign::Tick, at, whole(18.0, s), t.blue);
                }
            }
            What::OtherProgram => {
                self.paint_row(canvas, frame, Deed::OtherProgram, rect);
                let at = (rect.x + pad + whole(SIGN, s) * 0.5, cy);
                self.paint_sign(canvas, Sign::More, at, SIGN, (self.veil(0.1), t.primary));
                let x = rect.x + pad + whole(SIGN, s) + 11.0 * s;
                self.say(canvas, desktop_strings().other_program, (x, stands), strong, t.primary);
            }
            What::Always(label) => {
                let motion = frame.buttons.motion(Deed::Always);
                let rect = inset_rect(rect, 1.6 * s * motion.press.clamp(-0.5, 1.2));
                let radius = rect.height * 0.5;
                canvas.fill_rounded_rect(rect, radius, t.blue);
                canvas.fill_rounded_rect(rect, radius, with_alpha(0xFFFF_FFFF, 0.1 * motion.hover.clamp(0.0, 1.0)));
                canvas.stroke_rounded_rect_specular(rect, radius, 0x52FF_FFFF, 0x14_00_00_00);
                let label = self.cut(label, rect.width - 28.0 * s, strong);
                let wide = self.text.measure_width(&label, strong.0, strong.1);
                self.say(canvas, &label, (rect.center_x() - wide * 0.5, stands), strong, 0xFFFF_FFFF);
                self.ring(canvas, frame, Deed::Always, rect, 22.0);
            }
            What::Mine => {
                let access = info.access.as_ref();
                let (sign, ink) = match access.map(|access| access.mine) {
                    Some(Privilege::Both) => (Sign::Tick, t.success),
                    Some(Privilege::Nothing) => (Sign::Cross, t.destructive),
                    Some(_) => (Sign::Warning, t.warning),
                    None => (Sign::Lock, t.muted),
                };
                self.paint_sign(canvas, sign, sign_at, 34.0, (ink, 0xFFFF_FFFF));
                match access {
                    Some(access) => {
                        let note = if access.may_change { strings.info_may_change } else { strings.info_may_not_change };
                        self.paint_two_lines(canvas, rect, rect.width - pad, access.mine.mine(), note);
                    }
                    None => {
                        let at = (rect.x + whole(14.0 + 34.0 + 11.0, s), stands);
                        self.say(canvas, strings.info_no_rules, at, strong, t.primary);
                    }
                }
            }
            What::Person(n) => self.paint_person(canvas, frame, *n, rect),
            What::Add => self.paint_add(canvas, frame, rect),
            What::Trouble(lines) => {
                canvas.fill_rounded_rect(rect, CARD * s, with_alpha(t.destructive, if t.dark { 0.2 } else { 0.1 }));
                for (n, line) in lines.iter().enumerate() {
                    let y = rect.y + whole(12.0, s) + whole(LINE, s) * n as f32 + 14.0 * s;
                    self.say(canvas, line, (rect.x + pad, y), body, t.primary);
                }
            }
        }
    }

    /// The light on a row of a card, with the card's own corners.
    fn paint_row(&self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, deed: Deed, rect: RectF) {
        let inner = inset_rect(rect, 4.0 * self.scale);
        let inner = RectF { y: rect.y, height: rect.height, ..inner };
        self.paint_light(canvas, inner, 14.0 * self.scale, frame.buttons.motion(deed));
        self.ring(canvas, frame, deed, inset_rect(inner, 2.0 * self.scale), 12.0);
    }

    fn paint_comments(&mut self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, lines: &[Line], rect: RectF) {
        let (s, t) = (self.scale, self.tokens);
        let (px, tall) = (letters(BODY, s), whole(LINE, s));
        self.paint_label(canvas, rect, finder_strings().info_comments);
        let writes = frame.marks.focused == Some(Deed::Comments);
        let (x, y) = comment_start(rect, s);
        if frame.comment.is_empty() {
            let ink = with_alpha(self.dim(), 0.75);
            self.say(canvas, finder_strings().info_comment_hint, (x, y + 14.0 * s), (FontFace::Regular, px), ink);
        }
        let caret = frame.comment.cursor();
        let on = lines.iter().rposition(|(start, _)| *start <= caret).unwrap_or(0);
        for (n, line) in lines.iter().enumerate() {
            let place = RectF::new(x, y + tall * n as f32, rect.right() - x - 2.0 * s, tall);
            if let Some(chosen) = frame.comment.selection().filter(|_| writes) {
                self.paint_chosen(canvas, line, place, chosen);
            }
            self.say(canvas, &line.1, (x, place.y + 14.0 * s), (FontFace::Regular, px), t.primary);
            if writes && n == on {
                let before: String = line.1.chars().take(caret - line.0).collect();
                let at = (x + self.text.measure_width(&before, FontFace::Regular, px)).round();
                canvas.fill_rect(RectF::new(at, place.y + s, 1.5 * s, tall - 2.0 * s), t.blue);
            }
        }
        self.ring(canvas, frame, Deed::Comments, rect, CARD);
    }

    /// The part of a line that is chosen, behind its letters.
    fn paint_chosen(&mut self, canvas: &mut Canvas<'_>, line: &Line, place: RectF, (from, to): (usize, usize)) {
        let count = line.1.chars().count();
        let (from, to) = (from.saturating_sub(line.0).min(count), to.saturating_sub(line.0).min(count));
        if from < to {
            let steps = self.text.measure_char_offsets(&line.1, FontFace::Regular, letters(BODY, self.scale));
            let chosen = RectF::new(place.x + steps[from], place.y, steps[to] - steps[from], place.height);
            canvas.fill_rect(chosen, with_alpha(self.tokens.blue, 0.32));
        }
    }

    fn paint_person(&mut self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, n: usize, rect: RectF) {
        let (s, t) = (self.scale, self.tokens);
        let Some(rule) = frame.rules.get(n) else { return };
        let may_change = frame.info.access.as_ref().is_some_and(|access| access.may_change);
        let deed = Deed::Person(n);
        let motion = if may_change { frame.buttons.motion(deed) } else { ButtonMotion::default() };
        if may_change {
            self.paint_row(canvas, frame, deed, rect);
        }
        let (pad, cy) = (whole(PAD, s), rect.center_y());
        self.paint_sign(canvas, Sign::of_person(rule.kind), (rect.x + pad + 13.0 * s, cy), SIGN, (self.veil(0.1), t.primary));
        let look = (FontFace::Semibold, letters(NOTE, s));
        let label = rule.privilege.label();
        let (arrows, inner) = (if may_change { 15.0 * s } else { 0.0 }, 11.0 * s);
        let wide = self.text.measure_width(label, look.0, look.1).ceil() + inner * 2.0 + arrows;
        let pill = RectF::new(rect.right() - whole(12.0, s) - wide, (cy - 13.0 * s).round(), wide, whole(26.0, s));
        let part = 0.1 + 0.05 * motion.hover.clamp(0.0, 1.0) + 0.06 * motion.press.clamp(0.0, 1.0);
        canvas.fill_rounded_rect(pill, pill.height * 0.5, self.veil(if t.dark { part } else { part * 0.7 }));
        let ink = if rule.privilege == Privilege::Custom { self.dim() } else { t.primary };
        self.say(canvas, label, (pill.x + inner, cy + look.1 * 0.354), look, ink);
        if may_change {
            let at = (pill.right() - 13.0 * s, cy);
            self.paint_plain_sign(canvas, Sign::Choices, at, whole(13.0, s), self.dim());
        }
        let name = if rule.kind == Kind::Me { fill(finder_strings().info_me, &[&rule.name]) } else { rule.name.clone() };
        let (x, px) = (rect.x + pad + whole(SIGN, s) + 11.0 * s, letters(BODY, s));
        self.say_in(canvas, &name, (x, cy + px * 0.354), pill.x - 10.0 * s - x, (FontFace::Regular, px), t.primary);
    }

    fn paint_add(&mut self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, rect: RectF) {
        let (s, t, strings) = (self.scale, self.tokens, finder_strings());
        let may_change = frame.info.access.as_ref().is_some_and(|access| access.may_change);
        self.paint_light(canvas, rect, CARD * s, frame.buttons.motion(Deed::Add));
        let cy = rect.center_y();
        let (sign, label) = if may_change {
            (Sign::Plus, strings.info_add_person)
        } else {
            (Sign::Lock, strings.info_windows)
        };
        let inks = if may_change { (t.blue, 0xFFFF_FFFF) } else { (self.veil(0.1), t.primary) };
        self.paint_sign(canvas, sign, (rect.x + whole(14.0 + 17.0, s), cy), 34.0, inks);
        let look = (FontFace::Semibold, letters(BODY, s));
        let more = whole(34.0, s);
        let more = RectF::new(rect.right() - whole(14.0, s) - more, (cy - more * 0.5).round(), more, more);
        let x = rect.x + whole(14.0 + 34.0 + 11.0, s);
        self.say_in(canvas, label, (x, cy + look.1 * 0.354), more.x - 8.0 * s - x, look, t.primary);
        let motion = frame.buttons.motion(Deed::Rights);
        let part = 0.1 + 0.05 * motion.hover.clamp(0.0, 1.0) + 0.06 * motion.press.clamp(0.0, 1.0);
        self.paint_sign(canvas, Sign::More, (more.center_x(), cy), 34.0, (self.veil(part), t.primary));
        self.ring(canvas, frame, Deed::Rights, more, 17.0);
        self.ring(canvas, frame, Deed::Add, rect, CARD);
    }

    /// Eight spokes around a point, the brightest going round once a second.
    fn paint_spinner(&self, canvas: &mut Canvas<'_>, spin: f32, (cx, cy): (f32, f32)) {
        const SPOKES: u8 = 8;
        let s = self.scale;
        let around = RectF::new(cx - 8.0 * s, cy - 8.0 * s, 16.0 * s, 16.0 * s);
        for spoke in 0..SPOKES {
            let part = f32::from(spoke) / f32::from(SPOKES);
            let (sin, cos) = (part * std::f32::consts::TAU).sin_cos();
            // How long ago it was the brightest, of a turn.
            let ago = (spin - part).rem_euclid(1.0);
            let ink = with_alpha(self.tokens.primary, 0.75 - 0.6 * ago);
            canvas.fill_sdf(around, ink, |x, y| {
                let p = ((x - cx) / s, (y - cy) / s);
                (mako_ui::sdf::segment(p.0, p.1, sin * 3.6, -cos * 3.6, sin * 6.4, -cos * 6.4) - 0.95) * s
            });
        }
    }

    fn is_marked(&self, frame: &Frame<'_>, deed: Deed) -> bool {
        frame.marks.focused == Some(deed) && (frame.marks.ring || deed.is_field())
    }

    /// Around what the keyboard is on, and always around a field that is being written in.
    fn ring(&self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, deed: Deed, rect: RectF, radius: f32) {
        if self.is_marked(frame, deed) {
            canvas.focus_ring(rect, radius * self.scale, with_alpha(self.tokens.blue, 0.75), self.scale);
        }
    }

    /// The icon of what the window is about, or those of the first few, one over the other.
    fn paint_icon(&mut self, canvas: &mut Canvas<'_>, info: &Info, rect: RectF) {
        if let Some(icon) = &info.icon {
            return canvas.blit_bitmap(icon, rect, 1.0);
        }
        let few = &info.entries[..info.entries.len().min(3)];
        let step = if few.len() > 1 { (rect.width * 0.12).round() } else { 0.0 };
        let side = rect.width - step * (few.len() as f32 - 1.0);
        for (n, entry) in few.iter().enumerate().rev() {
            let at = RectF::new(rect.x + step * n as f32, rect.y + step * n as f32, side, side);
            let bitmap = if entry.is_dir && info.disk.is_none() {
                let theme = FinderTheme::from_tokens(&self.tokens);
                self.atlas.folder_icon(entry.folder_glyph, side as u32, &theme)
            } else {
                self.atlas.file_icon(entry.kind, &entry.extension, side as u32)
            };
            canvas.blit_bitmap(bitmap, at, 1.0);
        }
    }
}

/// Whether `picture` can go from side to side: a page cannot, nor what is seen through, what is too
/// small for it or too long for more than a strip of it to show.
fn covers(info: &Info, picture: &IconBitmap) -> bool {
    let (w, h) = info.natural.unwrap_or((picture.width, picture.height));
    let (short, long) = (w.min(h), w.max(h));
    !FileKind::is_previewable_pdf(&info.entries[0].extension)
        && short >= 160
        && long <= short * 4
        && picture.bgra_premul.iter().all(|dot| dot >> 24 == 0xFF)
}
