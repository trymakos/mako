//! Draws the Start Page: its widgets, each with what it shows now, and what stays by its edges.

mod lists;
mod show;
mod time;
mod write;

use std::borrow::Cow;
use std::collections::HashMap;
use std::f32::consts::TAU;

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::{mix_argb, with_alpha};
use mako_ui::cupertino as cup;
use mako_ui::geom::RectF;
use mako_ui::text::FontFace;
use mako_ui::tokens::{ThemeTokens as Palette, Typography};
use mako_ui::widgets::text_field::TextField;
use shell_core::calendar::date::{Date, month_grid};
use shell_core::sonari::start::{Kind, Material, Shows, Todo, WidgetId, WidgetLook};
use shell_core::{IconBitmap, SonariStrings};

use super::days::DayView;
use super::sections::plate;
use super::sky::sky;
use super::writing;
use super::{
    CalendarShape, ClockView, ICON, Item, MediaView, PAD, Panel, Part, StartData, StartGeom, View, WeatherView, calendar_shape, calendar_steps, heading, media_buttons,
    media_centred, media_cover, media_text, roomy, section_of, tile_size, timer_buttons, with_shadow, world_wide,
};
use crate::sonari::pages::{Entry, PageHit, Section, StartLayer};
use crate::sonari::scene::Scene;

/// What the Start Page is drawn with besides what it shows.
pub(in crate::sonari) struct PageLook<'a> {
    pub strings: &'a SonariStrings,
    pub palette: &'a Palette,
    pub scale: f32,
    pub icons: &'a HashMap<String, IconBitmap>,
    /// The pictures of the photo widgets, by number.
    pub pictures: &'a HashMap<u64, IconBitmap>,
    /// The cover of what is playing.
    pub cover: Option<&'a IconBitmap>,
    /// The picture's title and credit, when it is the Space picture.
    pub credit: Option<&'a str>,
    /// What is behind each widget that is seen through, for the words on it; as the theme where it is
    /// not said. The panels themselves are in the picture behind the page.
    pub inks: Option<&'a HashMap<WidgetId, Under>>,
    /// What is held down on it.
    pub pressed: Option<PageHit>,
    /// How much is seen of the words at the right of each of Safari's sections.
    pub links: [f32; 5],
}

/// What is behind a widget, for the words on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::sonari) struct Under {
    /// The words are light.
    pub light: bool,
    /// How much light it gives, `0..=1`.
    pub level: f32,
}

/// How what is on a widget is drawn.
#[derive(Clone, Copy)]
pub(super) struct Ink {
    pub palette: Palette,
    /// Its accent is one that was chosen.
    pub(super) chosen: bool,
    /// Straight over the picture: the words have a shadow, to be read on any.
    pub(super) bare: bool,
    /// How much light what is behind gives, where that is known.
    pub(super) level: Option<f32>,
    /// Nothing is behind but the page's own colour.
    pub(super) plain: bool,
    /// The colour chosen for its flat cards, and their corners' radius.
    pub(super) tint: Option<u32>,
    pub corner: f32,
    pub s: f32,
}

impl Ink {
    /// The same on a card, which needs no shadow under its words.
    pub fn on_card(&self) -> Self {
        let mut ink = Self { bare: false, ..*self };
        if let Some(tint) = self.tint {
            on_colour(&mut ink.palette, tint);
        }
        ink
    }

    /// What a flat card is painted with.
    pub fn card(&self) -> u32 {
        match self.tint {
            Some(tint) => 0xC0_000000 | tint & 0xFF_FFFF,
            None => plate(self.palette.dark),
        }
    }

    pub fn main(&self) -> u32 {
        self.palette.primary
    }

    pub fn soft(&self) -> u32 {
        self.palette.secondary
    }

    /// Of a section's title, and of the names under its icons.
    pub fn title(&self) -> u32 {
        if self.plain { page_words(self.palette.dark).0 } else { with_alpha(self.main(), 0.85) }
    }

    pub fn named(&self) -> Self {
        let mut ink = *self;
        if self.plain {
            ink.palette.primary = page_words(self.palette.dark).1;
        }
        ink
    }

    pub fn accent(&self) -> u32 {
        self.palette.blue
    }

    /// Of words that stand out: Mako's own blue is lost on a picture's, one that was chosen is not.
    pub(super) fn name(&self) -> u32 {
        if self.chosen { self.palette.blue } else { self.palette.primary }
    }

    pub fn px(&self, dips: f32) -> f32 {
        (dips * self.s).round()
    }
}

/// The colours of a section's title and of the names under its icons, on the page's own plain ground
/// and on the address field's card: Safari's, measured there (233 and 255 in the dark, 71 and 46 in
/// the light).
pub(in crate::sonari) const fn page_words(dark: bool) -> (u32, u32) {
    if dark { (0xE6_FFFFFF, 0xFF_FFFFFF) } else { (0xB0_000000, 0xCC_000000) }
}

/// How bright a colour looks, `0..=1`.
pub(super) fn brightness(rgb: u32) -> f32 {
    let part = |shift: u32| ((rgb >> shift) & 0xFF) as f32 / 255.0;
    part(16) * 0.2126 + part(8) * 0.7152 + part(0) * 0.0722
}

/// How much light a colour gives back, `0..=1`, as contrast is reckoned.
fn light_of(rgb: u32) -> f32 {
    let part = |shift: u32| (((rgb >> shift) & 0xFF) as f32 / 255.0).powf(2.2);
    part(16) * 0.2126 + part(8) * 0.7152 + part(0) * 0.0722
}

/// How well a colour is told from what gives `level` of light, from 1.
fn told_from(rgb: u32, level: f32) -> f32 {
    let own = light_of(rgb);
    (own.max(level) + 0.05) / (own.min(level) + 0.05)
}

/// How much light `picture` gives at `rect`, `0..=1`; `None` when that is out of it.
fn level_at(picture: &IconBitmap, rect: RectF) -> Option<f32> {
    const SIDE: usize = 10;
    let (w, h) = (picture.width as usize, picture.height as usize);
    let (mut all, mut count) = (0.0, 0u32);
    for n in 0..SIDE * SIDE {
        let at = |from: f32, long: f32, n: usize| from + long * (n as f32 + 0.5) / SIDE as f32;
        let (x, y) = (at(rect.x, rect.width, n % SIDE), at(rect.y, rect.height, n / SIDE));
        if x >= 0.0 && y >= 0.0 && (x as usize) < w && (y as usize) < h {
            all += light_of(picture.bgra_premul[y as usize * w + x as usize]);
            count += 1;
        }
    }
    (count > 0).then(|| all / count as f32)
}

/// How much light a page gives for its words to be dark, in the dark and in the light: white words
/// are let go of sooner in the light, and dark ones in the dark.
pub(in crate::sonari) const DARK_EDGE: f32 = 0.40;
pub(in crate::sonari) const LIGHT_EDGE: f32 = 0.28;

/// What each of a page's widgets, at `rects` of `picture`, has behind it. Their words are all light
/// or all dark, as the theme is or the other way where most of the page is better read so; but for
/// those that could not be read then. Each comes with whether its words were light before: they
/// stay so until the other way is clearly better.
pub(in crate::sonari) fn unders(picture: &IconBitmap, rects: &[(RectF, Option<bool>)], dark: bool, edge: f32) -> Vec<Under> {
    const STAYS: f32 = 0.03;
    let levels: Vec<Option<f32>> = rects.iter().map(|&(rect, _)| level_at(picture, rect)).collect();
    let (mut light, mut area) = (0.0, 0.0);
    for ((rect, _), level) in rects.iter().zip(&levels) {
        if let Some(level) = level {
            light += level * rect.width * rect.height;
            area += rect.width * rect.height;
        }
    }
    let kept = |light: bool| if light { STAYS } else { -STAYS };
    let most: i32 = rects.iter().filter_map(|r| r.1).map(|light| if light { 1 } else { -1 }).sum();
    let edge = edge + if most == 0 { 0.0 } else { kept(most > 0) };
    let page = if area > 0.0 { light / area <= edge } else { dark };
    let edge = if page { 0.35 } else { 0.24 };
    rects
        .iter()
        .zip(levels)
        .map(|(&(_, were), level)| match level {
            Some(level) => Under { light: level <= edge + were.map_or(0.0, kept), level },
            None => Under { light: page, level: if page { 0.0 } else { 1.0 } },
        })
        .collect()
}

/// Whether what is behind a widget of `material` is what the words on it are read against.
pub(in crate::sonari) const fn is_seen_through(material: Material) -> bool {
    matches!(material, Material::Clear | Material::Flat | Material::Bare)
}

/// Has the words of `palette` be read on `colour`.
fn on_colour(palette: &mut Palette, colour: u32) {
    let bright = brightness(colour) > 0.55;
    palette.primary = if bright { 0xF2_000000 } else { 0xFF_FFFFFF };
    palette.dark = !bright;
    palette.secondary = with_alpha(palette.primary, 0.74);
    palette.muted = with_alpha(palette.primary, 0.5);
}

/// The colours of what is on a widget of `look`.
pub(super) fn ink_of(look: WidgetLook, page: &Palette, under: Option<Under>, s: f32) -> Ink {
    let mut palette = *page;
    let material = look.material();
    // On glass they are the theme's, as the glass is: nothing behind it turns them.
    let under = under.filter(|_| is_seen_through(material));
    if let Some(light) = under.map(|u| u.light).filter(|light| *light != page.dark) {
        palette = super::super::material::dress(Palette::new(light));
        palette.blue = page.blue;
    }
    if let (Material::Solid | Material::Tinted, Some(tint)) = (material, look.tint) {
        on_colour(&mut palette, tint);
    }
    // A picture shows through: the grey of a page would be lost on it.
    palette.secondary = with_alpha(palette.primary, 0.74);
    palette.muted = with_alpha(palette.primary, 0.5);
    if let Some(accent) = look.accent {
        palette.blue = 0xFF00_0000 | accent;
    } else if palette.dark {
        // Lighter over a picture, which may be as blue as it is.
        palette.blue = mix_argb(palette.blue, 0xFF_FFFFFF, 0.24);
    }
    palette.blue_hover = palette.blue;
    Ink {
        palette,
        chosen: look.accent.is_some(),
        bare: matches!(material, Material::Flat | Material::Bare),
        level: under.map(|u| u.level),
        plain: false,
        tint: look.tint.filter(|_| material == Material::Flat),
        corner: look.corner(),
        s,
    }
}

/// The size digits are measured at.
const DIGITS_AT: f32 = 100.0;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Along {
    Left,
    Middle,
    Right,
}

/// How far a point is from the line of two others, less `half` its width (negative on it).
fn off_line((x, y): (f32, f32), a: (f32, f32), b: (f32, f32), half: f32) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
    (x - a.0 - dx * t).hypot(y - a.1 - dy * t) - half
}

/// Part of a ring round `(cx, cy)`, clockwise from the top: `part` of it (`0..=1`), its ends round.
pub(super) fn ring(canvas: &mut Canvas<'_>, (cx, cy): (f32, f32), radius: f32, wide: f32, part: f32, argb: u32) {
    let half = wide * 0.5;
    let all = radius + half + 1.0;
    let bounds = RectF::new(cx - all, cy - all, all * 2.0, all * 2.0);
    if part >= 0.999 {
        canvas.fill_sdf(bounds, argb, |x, y| ((x - cx).hypot(y - cy) - radius).abs() - half);
    } else if part > 0.0 {
        let sweep = part * TAU;
        let tip = |angle: f32| (cx + angle.sin() * radius, cy - angle.cos() * radius);
        let (from, to) = (tip(0.0), tip(sweep));
        canvas.fill_sdf(bounds, argb, |x, y| {
            let angle = (x - cx).atan2(cy - y).rem_euclid(TAU);
            if angle <= sweep {
                ((x - cx).hypot(y - cy) - radius).abs() - half
            } else {
                (x - from.0).hypot(y - from.1).min((x - to.0).hypot(y - to.1)) - half
            }
        });
    }
}

/// The ring of a timer on a widget at `rect` that has its buttons in the corners under it, `play`
/// the one on the right: its middle and its radius, as large as leaves them clear.
pub(super) fn ring_over(rect: RectF, play: RectF, s: f32) -> ((f32, f32), f32) {
    let pad = 13.0 * s;
    let (cx, across) = (rect.center_x(), play.center_x() - rect.center_x());
    let mut radius = rect.width.min(rect.height) * 0.5 - pad;
    loop {
        let clear = radius + play.width * 0.5 + 7.0 * s;
        let top = rect.y + pad + radius;
        let low = if clear > across { play.center_y() - (clear * clear - across * across).sqrt() } else { rect.bottom() - pad - radius };
        if top <= low || radius <= 12.0 * s {
            return ((cx, rect.center_y().clamp(top.min(low), low)), radius.max(8.0 * s));
        }
        radius -= 1.0;
    }
}

/// The heading of a widget that has one.
fn title_of<'a>(item: &'a Item, data: &'a StartData, t: &'a SonariStrings) -> &'a str {
    match (&item.view, item.kind) {
        (_, kind) if kind.has_name() && !item.shows.name.is_empty() => &item.shows.name,
        (_, Kind::Favorites) => data.favorites_title.as_deref().unwrap_or(t.start_favorites),
        (_, Kind::Frequent) => t.start_frequent,
        (_, Kind::Reading) => t.start_reading_list,
        (_, Kind::Closed) => t.start_recently_closed,
        (View::Tiles { title, .. } | View::Rows { title, .. }, _) => title,
        (View::Todos { .. }, _) => t.widget_todos,
        (_, Kind::Habits) => t.widget_name_habits,
        _ => "",
    }
}

impl Scene {
    /// One line of words in `rect`, over the picture itself with a shadow.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn say(&mut self, canvas: &mut Canvas<'_>, ink: &Ink, text: &str, rect: RectF, along: Along, face: FontFace, size: f32, argb: u32) {
        let size = (size * ink.s).round().max(6.0);
        let mut put = |scene: &mut Self, rect: RectF, argb: u32| match along {
            Along::Left => scene.text.draw_text_in_rect(canvas, text, rect, face, size, argb),
            Along::Middle => scene.text.draw_text_centered(canvas, text, rect, face, size, argb),
            Along::Right => scene.text.draw_text_right(canvas, text, rect, face, size, argb),
        };
        if ink.bare {
            let shade = if ink.palette.dark { 0x66_000000 } else { 0x59_FFFFFF };
            for (dx, dy) in [(0.0, 1.0), (0.0, 2.0), (1.0, 1.0), (-1.0, 1.0)] {
                put(self, RectF::new(rect.x + dx * ink.s, rect.y + dy * ink.s, rect.width, rect.height), with_alpha(shade, 0.6));
            }
        }
        put(self, rect, argb);
    }

    /// `say`, in letters a little smaller where that is what it takes for the words to be whole.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn say_whole(&mut self, canvas: &mut Canvas<'_>, ink: &Ink, text: &str, rect: RectF, along: Along, face: FontFace, size: f32, argb: u32) {
        let px = (size * ink.s).round();
        let wide = self.text.measure_width(text, face, px).ceil();
        let px = if wide > rect.width { (px * (rect.width / wide).max(0.8)).floor() } else { px };
        self.say(canvas, ink, text, rect, along, face, px / ink.s, argb);
    }

    /// `text` on a line at `rect`, or on two where one is too short for it, the second under the first.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn say_in_two(&mut self, canvas: &mut Canvas<'_>, ink: &Ink, text: &str, rect: RectF, along: Along, face: FontFace, size: f32, argb: u32) {
        let (first, second) = self.text.two_lines(text, face, (size * ink.s).round(), rect.width);
        self.say(canvas, ink, &first, rect, along, face, size, argb);
        if !second.is_empty() {
            self.say(canvas, ink, &second, RectF { y: rect.y + (size * 1.36 * ink.s).round(), ..rect }, along, face, size, argb);
        }
    }

    /// How large digits are in `rect`, up to `most` pixels, and how wide that makes them.
    fn digits_fit(&mut self, text: &str, rect: RectF, face: FontFace, most: f32) -> (f32, f32) {
        let mut wide = |c: char| self.text.measure_width(c.encode_utf8(&mut [0; 4]), face, DIGITS_AT);
        let cell = ('0'..='9').map(&mut wide).fold(0.0, f32::max);
        let all: f32 = text.chars().map(|c| if c.is_ascii_digit() { cell } else { wide(c) }).sum();
        // The largest text there is, in pixels.
        let size = (rect.width / all.max(1.0) * DIGITS_AT).min(most).min(rect.height / 0.86).min(476.0).floor().max(8.0);
        (size, all * size / DIGITS_AT)
    }

    /// A time in `rect`, every digit as wide as any other so that it does not dance as it runs;
    /// as large as fits, up to `most` DIPs.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn digits(&mut self, canvas: &mut Canvas<'_>, ink: &Ink, text: &str, rect: RectF, along: Along, face: FontFace, most: f32, argb: u32) -> RectF {
        const AT: f32 = DIGITS_AT;
        let cell = ('0'..='9').map(|c| self.text.measure_width(c.encode_utf8(&mut [0; 4]), face, AT)).fold(0.0, f32::max);
        let wide = |scene: &mut Self, c: char| if c.is_ascii_digit() { cell } else { scene.text.measure_width(c.encode_utf8(&mut [0; 4]), face, AT) };
        let (size, used) = self.digits_fit(text, rect, face, most * ink.s);
        let k = size / AT;
        let mut x = match along {
            Along::Left => rect.x,
            Along::Middle => rect.x + (rect.width - used) * 0.5,
            Along::Right => rect.right() - used,
        };
        let line = RectF::new(x, rect.center_y() - size * 0.5, used, size);
        for c in text.chars() {
            let own = wide(self, c) * k;
            if c == ':' {
                // Between the digits, not on their foot.
                let (r, cx) = (size * 0.055, x + own * 0.5);
                for up in [0.10, -0.14] {
                    let cy = line.center_y() - size * up + size * 0.02;
                    if ink.bare {
                        canvas.fill_circle(cx, cy + ink.s * 1.5, r * 1.15, 0x40_000000);
                    }
                    canvas.fill_circle(cx, cy, r, argb);
                }
            } else {
                let glyph = c.encode_utf8(&mut [0; 4]).to_string();
                let at = RectF::new(x - own * 0.2, line.y - size * 0.1, own * 1.4, size * 1.2);
                self.say(canvas, ink, &glyph, at, Along::Middle, face, size / ink.s, argb);
            }
            x += own;
        }
        line
    }

    pub(super) fn mark(&mut self, canvas: &mut Canvas<'_>, ink: &Ink, glyph: char, size: f32, (x, y): (f32, f32), argb: u32) {
        let side = (size * ink.s).round().max(4.0) as u32;
        let mask = self.glyphs.mask(glyph, side);
        if ink.bare {
            canvas.blit_centered_mask(mask, x, y + ink.s * 1.5, 0x50_000000);
        }
        canvas.blit_centered_mask(mask, x, y, argb);
    }

    /// The Start Page on `area`, laid out as `geom`: the parts of `layer`, what is under the
    /// pointer lit.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::sonari) fn draw_start(
        &mut self,
        canvas: &mut Canvas<'_>,
        area: RectF,
        geom: &StartGeom,
        data: &StartData,
        hovered: Option<PageHit>,
        look: &PageLook<'_>,
        layer: StartLayer,
    ) {
        let mut canvas = canvas.with_clip(ClipRect::from_rect_f(area));
        for (n, (panel, item)) in geom.panels.iter().zip(&data.items).enumerate() {
            let here = layer != StartLayer::Middle || !item.lifted;
            if here && canvas.is_visible(with_shadow(panel.rect, look.scale)) {
                self.draw_widget(&mut canvas, geom, n, item, panel, data, hovered, look);
            }
        }
        if layer != StartLayer::Middle {
            self.draw_edges(&mut canvas, geom, data, hovered, look);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_widget(&mut self, canvas: &mut Canvas<'_>, geom: &StartGeom, n: usize, item: &Item, panel: &Panel, data: &StartData, hovered: Option<PageHit>, look: &PageLook<'_>) {
        let s = look.scale;
        let rect = panel.rect;
        let under = look.inks.and_then(|inks| inks.get(&item.id)).copied();
        let ink = ink_of(item.look, look.palette, under, s);
        // Safari's sections know what is behind the page; what else has nothing under it is read on any.
        let flat = item.look.material() == Material::Flat;
        let mut ink = Ink { bare: ink.bare && !(flat && data.veiled), plain: flat && data.plain, ..ink };
        let own = hovered.filter(|hit| geom.spots.iter().any(|spot| spot.panel == n && spot.hit == *hit));
        let part = match own {
            Some(PageHit::Widget(_, part)) => Some(part),
            _ => None,
        };
        let mut canvas = canvas.with_clip(ClipRect::from_rect_f(rect));
        if matches!(item.view, View::Section(_)) {
            return self.draw_section(&mut canvas, geom, n, item, data, &ink, look);
        }
        if flat {
            canvas.fill_rounded_rect(rect, panel.radius, ink.card());
            ink = ink.on_card();
        }
        let t = look.strings;
        let title = title_of(item, data, t);
        if item.title && !title.is_empty() {
            self.say_whole(&mut canvas, &ink, title, heading(rect, s), Along::Left, FontFace::Semibold, 17.0, ink.main());
        }
        match &item.view {
            View::Plain => match item.kind {
                Kind::Search => self.draw_search(&mut canvas, panel, own.is_some(), &ink, look),
                _ => self.draw_listed(&mut canvas, geom, n, item, data, hovered, &ink, look),
            },
            View::Monitor(cells) => self.draw_monitor(&mut canvas, rect, item.title.then_some(t.monitor_title), cells, &ink),
            View::Tiles { .. } | View::Rows { .. } => self.draw_listed(&mut canvas, geom, n, item, data, hovered, &ink, look),
            View::Shortcut(entry) => self.draw_shortcut(&mut canvas, rect, entry.as_ref(), part.is_some(), &ink, look),
            View::Clock { hands: true, now } => self.draw_dial(&mut canvas, rect, now, &ink),
            View::Clock { hands: false, now } => self.draw_digital(&mut canvas, rect, now, &ink),
            View::World(cities) => self.draw_world(&mut canvas, geom, n, cities, &ink, look),
            View::Date { weekday, day, month } => self.draw_date(&mut canvas, rect, [weekday, day, month], &ink),
            View::Calendar { title, then, days, grid, month, today } => self.draw_calendar(&mut canvas, rect, [title, then], days, grid, *month, *today, part, &ink),
            View::Countdown { name, number, unit, date } => self.draw_countdown(&mut canvas, rect, [name, number, unit, date], &ink),
            View::Timer { text, gone, running, over } => self.draw_timer(&mut canvas, rect, text, *gone, *running, *over, part, &ink),
            View::Stopwatch { text, running, fresh } => self.draw_stopwatch(&mut canvas, rect, text, *running, *fresh, part, &ink, look),
            View::Note { text, hint, at } => self.draw_note(&mut canvas, panel, item, (text, hint), *at, &ink),
            View::Todos { items, hint, writing } => {
                self.draw_todos(&mut canvas, geom, n, items, hint, writing.as_ref(), part, &ink);
                if panel.over > 0.0 {
                    scroll_mark(&mut canvas, panel, item.scroll * s, &ink);
                }
            }
            View::Photo { picture, hint } => self.draw_photo(&mut canvas, panel, (picture.and_then(|n| look.pictures.get(&n)), item.shows.whole), hint, &ink),
            View::Computer { cells } => self.draw_computer(&mut canvas, rect, cells, &ink),
            View::Media(media) => self.draw_media(&mut canvas, rect, media, part, &ink, look),
            View::Weather(weather) => self.draw_weather(&mut canvas, rect, weather, &ink),
            View::Day(DayView::Habits(habits)) => {
                let spots: Vec<_> = geom.spots.iter().filter(|spot| spot.panel == n).map(|spot| (spot.hit, spot.rect)).collect();
                self.draw_habits(&mut canvas, panel.inside, (&spots, geom.held), habits, part, &ink);
                if panel.over > 0.0 {
                    scroll_mark(&mut canvas, panel, item.scroll * s, &ink);
                }
            }
            View::Day(view) => self.draw_day(&mut canvas, rect, view, part, &ink, t),
            View::Tool(view) => self.draw_tool(&mut canvas, rect, view, part, &ink, t),
            View::Machine(view) => self.draw_machine(&mut canvas, rect, view, item.title, &ink),
            View::Privacy(report) => self.draw_privacy(&mut canvas, rect, item.title, report, &ink, t),
            View::Section(_) => {}
        }
    }

    /// A round button with a symbol; `strong` in the accent's colour.
    pub(super) fn round_button(&mut self, canvas: &mut Canvas<'_>, rect: RectF, glyph: char, over: bool, strong: bool, ink: &Ink) {
        let radius = rect.width * 0.5;
        let (face, sign) = if strong {
            (with_alpha(ink.accent(), if over { 1.0 } else { 0.88 }), 0xFF_FFFFFF)
        } else {
            (with_alpha(ink.main(), if over { 0.22 } else { 0.13 }), ink.main())
        };
        canvas.fill_circle(rect.center_x(), rect.center_y(), radius, face);
        // What points to the right looks off its middle there.
        let nudge = if glyph == cup::PLAY_FILL { rect.width * 0.03 } else { 0.0 };
        self.mark(canvas, &Ink { bare: false, ..*ink }, glyph, rect.width / ink.s * 0.46, (rect.center_x() + nudge, rect.center_y()), sign);
    }

    /// What stays by the page's edges: Settings and Customize, the picture's credit and the dots
    /// of the pages.
    fn draw_edges(&mut self, canvas: &mut Canvas<'_>, geom: &StartGeom, data: &StartData, hovered: Option<PageHit>, look: &PageLook<'_>) {
        let (s, palette) = (look.scale, look.palette);
        let dark = palette.dark;
        self.draw_edit(canvas, geom.customize, look.pressed == Some(PageHit::StartCustomize), look);
        if let (Some(rect), Some(credit)) = (geom.credit, look.credit) {
            // Over the picture: a soft shadow under the words so they read on any sky.
            let size = (Typography::CAPTION * s).round();
            let wide = self.text.measure_width(credit, FontFace::Regular, size).min(rect.width);
            let pill = RectF::new(rect.x - 8.0 * s, rect.y, wide + 16.0 * s, rect.height);
            canvas.fill_rounded_rect(pill, (pill.height * 0.5).round(), if dark { 0x66_000000 } else { 0x80_FFFFFF });
            self.text.draw_text_in_rect(canvas, credit, RectF::new(rect.x, rect.y, wide + 2.0, rect.height), FontFace::Regular, size, palette.primary);
        }
        if let (Some((current, _)), Some(first), Some(last)) = (data.pages, geom.dots.first(), geom.dots.last()) {
            let pill = RectF::new(first.x - 5.0 * s, first.y, last.right() - first.x + 10.0 * s, first.height);
            canvas.fill_rounded_rect(pill, (pill.height * 0.5).round(), if dark { 0x59_000000 } else { 0x73_FFFFFF });
            for (n, dot) in geom.dots.iter().enumerate() {
                let much = match (n == current, hovered == Some(PageHit::StartPage(n))) {
                    (true, _) => 1.0,
                    (false, true) => 0.65,
                    _ => 0.35,
                };
                canvas.fill_circle(dot.center_x(), dot.center_y(), if n == current { 4.0 * s } else { 3.4 * s }, with_alpha(palette.primary, much));
            }
        }
    }
}

pub(super) fn inset(rect: RectF, by: f32) -> RectF {
    RectF::new(rect.x + by, rect.y + by, (rect.width - by * 2.0).max(0.0), (rect.height - by * 2.0).max(0.0))
}

/// Where a widget's list is, when there is more of it than is seen.
pub(super) fn scroll_mark(canvas: &mut Canvas<'_>, panel: &Panel, scroll: f32, ink: &Ink) {
    let track = RectF::new(panel.rect.right() - 7.0 * ink.s, panel.inside.y + 4.0 * ink.s, 3.0 * ink.s, panel.inside.height - 14.0 * ink.s);
    let all = track.height + panel.over;
    let tall = (track.height * track.height / all.max(1.0)).max(14.0 * ink.s);
    let y = track.y + (track.height - tall) * (scroll / panel.over).clamp(0.0, 1.0);
    canvas.fill_rounded_rect(RectF::new(track.x, y, track.width, tall), track.width * 0.5, with_alpha(ink.main(), 0.28));
}

/// `picture` at `at`, what of it is in `inside` only, that with round corners.
fn rounded_picture(canvas: &mut Canvas<'_>, picture: &IconBitmap, at: RectF, inside: RectF, radius: f32) {
    let clip = ClipRect::from_rect_f(inside).intersect(canvas.clip);
    let (w, h) = ((clip.x1 - clip.x0).max(0) as usize, (clip.y1 - clip.y0).max(0) as usize);
    if w == 0 || h == 0 {
        return;
    }
    let (ox, oy) = (clip.x0 as f32, clip.y0 as f32);
    let mut pixels = vec![0u32; w * h];
    Canvas::new(&mut pixels, w, h).blit_bitmap(picture, RectF::new(at.x - ox, at.y - oy, at.width, at.height), 1.0);
    let (hw, hh) = (inside.width * 0.5 - radius, inside.height * 0.5 - radius);
    let (cx, cy) = (inside.center_x(), inside.center_y());
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = (((ox + x as f32 + 0.5) - cx).abs() - hw, ((oy + y as f32 + 0.5) - cy).abs() - hh);
            let off = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
            let cover = (0.5 - off).clamp(0.0, 1.0);
            if cover <= 0.0 {
                continue;
            }
            let pixel = pixels[y * w + x];
            canvas.blend_pixel(clip.x0 + x as i32, clip.y0 + y as i32, if cover >= 1.0 { pixel } else { faded(pixel, cover) });
        }
    }
}

/// A premultiplied pixel with so much of itself.
pub(super) fn faded(pixel: u32, much: f32) -> u32 {
    let m = (much * 256.0) as u32;
    let part = |shift: u32| ((((pixel >> shift) & 0xFF) * m) >> 8) << shift;
    part(24) | part(16) | part(8) | part(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture whose columns are as light as `grey` says, out of 255.
    fn picture(w: u32, h: u32, grey: impl Fn(u32) -> u32) -> IconBitmap {
        let pixels = (0..w * h).map(|n| 0xFF00_0000 | (grey(n % w) * 0x01_0101)).collect();
        IconBitmap::new(w, h, pixels)
    }

    fn inks(picture: &IconBitmap, rects: &[RectF], dark: bool, were: Option<bool>) -> Vec<bool> {
        let rects: Vec<_> = rects.iter().map(|&r| (r, were)).collect();
        unders(picture, &rects, dark, if dark { DARK_EDGE } else { LIGHT_EDGE }).iter().map(|u| u.light).collect()
    }

    const LEFT: RectF = RectF { x: 0.0, y: 0.0, width: 70.0, height: 40.0 };
    const RIGHT: RectF = RectF { x: 80.0, y: 0.0, width: 20.0, height: 40.0 };

    #[test]
    fn words_are_as_the_theme_says_where_they_can_be_read() {
        for (grey, of_light, of_dark) in [(20, true, true), (150, false, true), (240, false, false)] {
            let page = picture(100, 40, |_| grey);
            assert_eq!(inks(&page, &[LEFT, RIGHT], false, None), [of_light; 2], "{grey}");
            assert_eq!(inks(&page, &[LEFT, RIGHT], true, None), [of_dark; 2], "{grey}");
        }
    }

    #[test]
    fn a_page_is_of_one_ink_but_for_what_could_not_be_read_so() {
        // A little lighter on the right: the light theme alone would have dark words there.
        let near = picture(100, 40, |x| if x < 75 { 100 } else { 155 });
        assert_eq!(inks(&near, &[RIGHT], false, None), [false]);
        assert_eq!(inks(&near, &[LEFT, RIGHT], false, None), [true, true]);
        let far = picture(100, 40, |x| if x < 75 { 100 } else { 240 });
        assert_eq!(inks(&far, &[LEFT, RIGHT], false, None), [true, false]);
    }

    #[test]
    fn words_do_not_turn_and_turn_back_at_the_edge() {
        let level = |grey| level_at(&picture(100, 40, |_| grey), LEFT).unwrap();
        let grey = (0..256).find(|&g| level(g) > 0.28).unwrap();
        let page = picture(100, 40, |_| grey);
        assert_eq!(inks(&page, &[LEFT], false, Some(true)), [true]);
        assert_eq!(inks(&page, &[LEFT], false, Some(false)), [false]);
    }

    #[test]
    fn what_is_out_of_sight_has_no_say() {
        let page = picture(100, 40, |_| 240);
        let away = RectF { y: 400.0, ..LEFT };
        assert_eq!(inks(&page, &[away, RIGHT], true, None), [false, false]);
        assert_eq!(inks(&page, &[away], true, None), [true]);
    }

    #[test]
    fn a_timers_ring_is_on_the_widget_and_clear_of_its_buttons() {
        for s in [1.0f32, 1.5, 2.0] {
            for (w, h) in [(160.0, 160.0), (254.0, 254.0), (332.0, 332.0), (200.0, 260.0), (110.0, 110.0)] {
                let rect = RectF::new(20.0, 30.0, w * s, h * s);
                let (play, _) = timer_buttons(rect, s);
                let ((x, y), radius) = ring_over(rect, play, s);
                assert!(x - radius >= rect.x && x + radius <= rect.right() && y - radius >= rect.y, "{w}x{h} at {s}");
                let apart = (play.center_x() - x).hypot(play.center_y() - y);
                assert!(apart >= radius + play.width * 0.5, "{w}x{h} at {s}");
            }
        }
    }
}
