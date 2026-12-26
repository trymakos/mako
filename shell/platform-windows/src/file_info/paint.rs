//! Drawing the window. The shapes are the Mac's, the colours Mako's. All sizes are in pixels.

use std::time::Instant;

use finder_core::FinderTheme;
use finder_render::MacIconAtlas;
use mako_chrome::{
    ChromeAnimation, ChromeClipRect, ChromeLayout, ChromeThemeMode, TrafficLightPalette,
    TrafficLightRasterCache, WindowChromeState, render_traffic_lights_animated,
};
use mako_ui::canvas::downscale_bitmap_exact;
use mako_ui::color::with_alpha;
use mako_ui::text::SpanDecoration;
use mako_ui::widgets::button::ButtonPhysics;
use mako_ui::widgets::scrollbar::overlay_scrollbar_thumb;
use mako_ui::widgets::text_field::{FieldStyle, TextField};
use mako_ui::{Canvas, ClipRect, FontFace, RectF, TextEngine, ThemeTokens};
use shell_core::{Appearance, IconBitmap};
use shell_core::i18n::{desktop_strings, fill, finder_strings};

use super::facts::{Info, date};
use super::glide::Folds;
use super::layout::{
    BAND, BAR, Deed, LARGE, LINE, Line, SMALL, STANDS, Section, Sheet, TABLE_HEAD, TICK, What, head_icon,
    labelled, letters, person_rect, privilege_rect, tool_rects, whole,
};
use super::permissions::{Kind, Privilege, Rule};

/// What the pointer and the keyboard are on.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Marks {
    pub(super) focused: Option<Deed>,
    /// The keyboard brought the focus there, so it shows.
    pub(super) ring: bool,
    /// The row of the table that was chosen.
    pub(super) person: Option<usize>,
    /// What is chosen of one of the facts, in characters.
    pub(super) words: Option<(&'static str, usize, usize)>,
    /// Files are held over the icon.
    pub(super) over_icon: bool,
}

/// All that a frame shows.
pub(super) struct Frame<'a> {
    pub(super) info: &'a Info,
    pub(super) sheet: &'a Sheet,
    pub(super) folds: &'a Folds,
    pub(super) now: Instant,
    /// How far down it is scrolled, how tall all of it is, and how much its scrollbar shows.
    pub(super) scroll: (f32, f32, f32),
    pub(super) marks: &'a Marks,
    pub(super) buttons: &'a ButtonPhysics<Deed>,
    pub(super) name: &'a TextField,
    pub(super) comment: &'a TextField,
    pub(super) rules: &'a [Rule],
    /// Whether this process is an administrator's, which has nothing locked to it.
    pub(super) unlocked: bool,
    /// Whether the window has the focus.
    pub(super) focused: bool,
    pub(super) chrome: (&'a ChromeLayout, &'a WindowChromeState, &'a ChromeAnimation),
}

pub(super) struct Painter {
    pub(super) text: TextEngine,
    pub(super) atlas: MacIconAtlas,
    pub(super) lights: TrafficLightRasterCache,
    pub(super) tokens: ThemeTokens,
    pub(super) appearance: Appearance,
    pub(super) scale: f32,
    /// The preview, as large as it shows.
    pub(super) preview: Option<IconBitmap>,
}

/// Where the letters of a name go in its field, and where those of a comment start in its own.
pub(super) fn name_room(rect: RectF, s: f32) -> RectF {
    RectF::new(rect.x + 4.0 * s, rect.y + 2.0 * s, rect.width - 8.0 * s, rect.height - 4.0 * s)
}

pub(super) fn comment_start(rect: RectF, s: f32) -> (f32, f32) {
    (rect.x + 6.5 * s, rect.y + whole(1.5, s))
}

/// The distance from `p` to a line with round ends, half as thick as it is drawn.
fn stroke(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    mako_ui::sdf::segment(p.0, p.1, a.0, a.1, b.0, b.1)
}

impl Painter {
    pub(super) fn new(text: TextEngine, tokens: ThemeTokens, appearance: Appearance, scale: f32) -> Self {
        let (atlas, lights) = (MacIconAtlas::new(), TrafficLightRasterCache::new());
        Self { text, atlas, lights, tokens, appearance, scale, preview: None }
    }

    /// Writes `words` from `x` on, standing on `baseline`; returns how wide they are.
    fn say(&mut self, canvas: &mut Canvas<'_>, words: &str, at: (f32, f32), look: (FontFace, f32), ink: u32) -> f32 {
        let plain = SpanDecoration::default();
        self.text.draw_decorated_span(canvas, words, at.0, at.1.round(), look.0, look.1, ink, plain)
    }

    /// The same, ending at `x`.
    fn say_until(&mut self, canvas: &mut Canvas<'_>, words: &str, at: (f32, f32), look: (FontFace, f32), ink: u32) {
        let wide = self.text.measure_width(words, look.0, look.1);
        self.say(canvas, words, (at.0 - wide, at.1), look, ink);
    }

    /// `name` with its middle left out where it does not fit, so that how it ends still shows.
    pub(super) fn shorten(&mut self, name: &str, room: f32, (face, px): (FontFace, f32)) -> String {
        if self.text.measure_width(name, face, px) <= room {
            return name.to_owned();
        }
        let letters: Vec<char> = name.chars().collect();
        let of = |kept: usize| -> String {
            let end = kept / 2;
            let (start, end) = (&letters[..kept - end], &letters[letters.len() - end..]);
            start.iter().chain(&['\u{2026}']).chain(end).collect()
        };
        let (mut fits, mut not) = (0, letters.len());
        while fits + 1 < not {
            let middle = usize::midpoint(fits, not);
            if self.text.measure_width(&of(middle), face, px) <= room { fits = middle } else { not = middle }
        }
        of(fits)
    }

    pub(super) fn name_style(&self) -> FieldStyle {
        let t = self.tokens;
        FieldStyle {
            face: FontFace::Regular,
            size_px: letters(LARGE, self.scale),
            text: t.primary,
            placeholder: t.muted,
            selection: with_alpha(t.blue, 0.32),
            caret: t.blue,
        }
    }

    /// The icon of what the window is about, by itself, to copy.
    pub(super) fn icon_of(&mut self, info: &Info, side: u32) -> IconBitmap {
        let mut dots = vec![0u32; (side * side) as usize];
        let mut canvas = Canvas::new(&mut dots, side as usize, side as usize);
        self.paint_icon(&mut canvas, info, RectF::new(0.0, 0.0, side as f32, side as f32));
        IconBitmap { width: side, height: side, bgra_premul: dots }
    }

    pub(super) fn paint(&mut self, pixels: &mut [u32], size: (usize, usize), frame: &Frame<'_>) {
        let (s, t) = (self.scale, self.tokens);
        let (w, h) = (size.0 as f32, size.1 as f32);
        let (top, line) = (whole(BAR, s), s.round().max(1.0));
        let mut canvas = Canvas::new(pixels, size.0, size.1);
        canvas.fill_rect(RectF::new(0.0, 0.0, w, h), t.background | 0xFF00_0000);
        let view = RectF::new(0.0, top, w, h - top);
        {
            let mut canvas = canvas.with_clip(ClipRect::from_rect_f(view));
            let places = frame.sheet.places(|section| frame.folds.height(section, frame.now), s);
            for (part, (y, tall)) in frame.sheet.parts.iter().zip(places) {
                let whole_part = RectF::new(0.0, y + top - frame.scroll.0.round(), w, tall);
                if !canvas.is_visible(whole_part) {
                    continue;
                }
                // What of a section does not show yet is under the one that comes after it.
                let mut canvas = canvas.with_clip(ClipRect::from_rect_f(whole_part));
                if let Some(section) = part.section {
                    canvas.fill_rect(RectF { height: line, ..whole_part }, t.separator);
                    self.paint_title(&mut canvas, frame, section, whole_part);
                }
                for item in &part.items {
                    let rect = RectF { y: item.rect.y + whole_part.y, ..item.rect };
                    if canvas.is_visible(rect) {
                        self.paint_item(&mut canvas, frame, &item.what, rect);
                    }
                }
            }
            let (offset, height, alpha) = frame.scroll;
            if let Some(thumb) = overlay_scrollbar_thumb(view, offset, height - view.height, false, s) {
                canvas.fill_rounded_rect(thumb, thumb.width * 0.5, with_alpha(t.secondary, alpha));
            }
        }
        canvas.fill_rect(RectF::new(0.0, top - line, w, line), t.separator);
        self.paint_bar(&mut canvas, frame, w);
        let (layout, state, motion) = frame.chrome;
        let mode = if t.dark { ChromeThemeMode::Dark } else { ChromeThemeMode::Light };
        render_traffic_lights_animated(
            canvas.pixels,
            size.0,
            size.1,
            ChromeClipRect { x0: 0, y0: 0, x1: size.0 as i32, y1: top as i32 },
            &layout.traffic_lights,
            state,
            &motion.snapshot(),
            &TrafficLightPalette::for_mode(mode),
            &mut self.lights,
        );
    }

    fn paint_bar(&mut self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, width: f32) {
        let s = self.scale;
        let icon = RectF::new(whole(74.0, s), whole(8.0, s), whole(16.0, s), whole(16.0, s));
        self.paint_icon(canvas, frame.info, icon);
        let (x, look) = (icon.right() + whole(5.0, s), (FontFace::Bold, letters(LARGE, s)));
        let title = self.shorten(&frame.info.title(), width - x - 10.0 * s, look);
        let ink = if frame.focused { self.tokens.primary } else { self.tokens.muted };
        self.say(canvas, &title, (x, 20.5 * s), look, ink);
    }

    fn paint_title(&mut self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, section: Section, part: RectF) {
        let (s, t) = (self.scale, self.tokens);
        let deed = Deed::Fold(section);
        let over = frame.buttons.motion(deed);
        let (cx, cy) = (13.0 * s, part.y + 11.0 * s);
        // It points to the side when closed and turns down as it opens.
        let turned = (1.0 - frame.folds.turn(section, frame.now)) * std::f32::consts::FRAC_PI_2;
        let (sin, cos) = turned.sin_cos();
        let (r, d) = (3.1 * s, 1.55 * s);
        let around = RectF::new(cx - r * 2.0, cy - r * 2.0, r * 4.0, r * 4.0);
        let ink = with_alpha(t.primary, 0.32 + 0.4 * over.hover.max(over.press).clamp(0.0, 1.0));
        canvas.fill_sdf(around, ink, |x, y| {
            let (x, y) = (x - cx, y - cy);
            let p = (x * cos - y * sin, x * sin + y * cos);
            stroke(p, (-r, -d), (0.0, d)).min(stroke(p, (r, -d), (0.0, d))) - 0.7 * s
        });
        let title = labelled(section.title());
        self.say(canvas, &title, (22.0 * s, part.y + 15.5 * s), (FontFace::Regular, letters(SMALL, s)), t.primary);
        let band = RectF { height: whole(BAND, s), ..part };
        self.ring(canvas, frame, deed, RectF::new(2.0 * s, band.y + 2.0 * s, band.width - 4.0 * s, band.height - 3.0 * s), 4.0);
    }

    fn paint_item(&mut self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, what: &What, rect: RectF) {
        let (s, t, info) = (self.scale, self.tokens, frame.info);
        let px = letters(SMALL, s);
        let small = (FontFace::Regular, px);
        let tall = whole(LINE, s);
        let stands = |n: usize| rect.y + tall * n as f32 + STANDS * s;
        match what {
            What::Head => self.paint_head(canvas, frame, rect),
            What::Tags(tags) => {
                self.well(canvas, rect, 0.0);
                if tags.is_empty() {
                    let place = (rect.x + 5.0 * s, rect.center_y() + px * 0.354);
                    self.say(canvas, finder_strings().info_add_tags, place, small, t.muted);
                }
                for (tag, place) in tags {
                    // `place` is from the top of the head, as the field's own is.
                    let place = RectF { y: place.y - whole(51.5, s) + rect.y, ..*place };
                    canvas.fill_rounded_rect(place, 3.0 * s, tag.argb());
                    // Dark letters on what is bright, white on the rest.
                    let [_, r, g, b] = tag.argb().to_be_bytes().map(f32::from);
                    let bright = (0.299 * r + 0.587 * g + 0.114 * b) > 150.0;
                    let ink = if bright { 0xD900_0000 } else { 0xFFFF_FFFF };
                    let at = (place.x + 5.0 * s, place.y + STANDS * s);
                    self.say(canvas, tag.label(), at, small, ink);
                }
                self.ring(canvas, frame, Deed::Tags, rect, 0.0);
            }
            What::Fact(label, x, lines) => {
                let ends = (x - whole(5.0, s), stands(0));
                self.say_until(canvas, &labelled(label), ends, small, t.primary);
                let chosen = frame.marks.words.filter(|(of, ..)| of == label);
                for (n, line) in lines.iter().enumerate() {
                    if let Some((_, from, to)) = chosen {
                        let place = RectF::new(*x, rect.y + tall * n as f32, rect.right() - x, tall);
                        self.paint_chosen(canvas, line, place, (from.min(to), from.max(to)));
                    }
                    self.say(canvas, line.1.trim_end(), (*x, stands(n)), small, t.primary);
                }
            }
            What::Check(deed, label, on) => self.paint_check(canvas, frame, *deed, label, *on, rect),
            What::Name => {
                self.well(canvas, rect, 5.5);
                let writes = frame.marks.focused == Some(Deed::Name);
                let mut style = self.name_style();
                if info.locked == Some(true) {
                    style.text = t.muted;
                }
                frame.name.draw(&mut self.text, canvas, name_room(rect, s), &style, writes, "");
                self.ring(canvas, frame, Deed::Name, rect, 5.5);
            }
            What::Comments(lines) => {
                self.well(canvas, rect, 0.0);
                let writes = frame.marks.focused == Some(Deed::Comments);
                let (x, y) = comment_start(rect, s);
                let caret = frame.comment.cursor();
                let on = lines.iter().rposition(|(start, _)| *start <= caret).unwrap_or(0);
                for (n, line) in lines.iter().enumerate() {
                    let place = RectF::new(x, y + tall * n as f32, rect.right() - x - 2.0 * s, tall);
                    if let Some(chosen) = frame.comment.selection().filter(|_| writes) {
                        self.paint_chosen(canvas, line, place, chosen);
                    }
                    self.say(canvas, &line.1, (x, place.y + STANDS * s), small, t.primary);
                    if writes && n == on {
                        let before: String = line.1.chars().take(caret - line.0).collect();
                        let at = (x + self.text.measure_width(&before, FontFace::Regular, px)).round();
                        canvas.fill_rect(RectF::new(at, place.y + s, 1.5 * s, tall - 2.0 * s), t.blue);
                    }
                }
                self.ring(canvas, frame, Deed::Comments, rect, 0.0);
            }
            What::Programs => self.paint_programs(canvas, frame, rect),
            What::ChangeAll => {
                let ink = self.paint_button(canvas, frame, Deed::ChangeAll, rect, info.opens_apart());
                let label = finder_strings().info_change_all;
                self.say(canvas, label, (rect.x + 10.0 * s, rect.y + 14.0 * s), small, ink);
            }
            What::Note(lines) => {
                for (n, line) in lines.iter().enumerate() {
                    self.say(canvas, line, (rect.x, stands(n)), small, t.primary);
                }
            }
            What::Trouble(lines) => {
                for (n, line) in lines.iter().enumerate() {
                    self.say(canvas, line, (rect.x, stands(n)), small, t.destructive);
                }
            }
            What::Picture => match &info.picture {
                Some(picture) => {
                    // Made small once, and not again in every frame of a window that grows.
                    let (w, h) = (rect.width.round() as u32, rect.height.round() as u32);
                    let small = self.preview.take().filter(|small| (small.width, small.height) == (w, h));
                    let small = small.unwrap_or_else(|| downscale_bitmap_exact(picture, w, h));
                    canvas.blit_bitmap_rounded(&small, rect, 5.0 * s, 1.0);
                    self.preview = Some(small);
                    canvas.stroke_rounded_rect_specular(rect, 5.0 * s, t.separator, t.separator);
                }
                None => self.paint_icon(canvas, info, rect),
            },
            What::Mine => {
                if let Some(access) = &info.access {
                    self.say(canvas, access.mine.mine(), (rect.x, stands(0)), small, t.primary);
                }
            }
            What::Table(column) => self.paint_table(canvas, frame, rect, *column),
            What::Tools => self.paint_tools(canvas, frame, rect),
        }
    }

    fn paint_head(&mut self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, rect: RectF) {
        let (s, t, info) = (self.scale, self.tokens, frame.info);
        let icon = head_icon(s);
        let icon = RectF { y: icon.y + rect.y, ..icon };
        if frame.marks.focused == Some(Deed::Icon) || frame.marks.over_icon {
            let around = RectF::new(icon.x - 2.0 * s, icon.y - 2.0 * s, icon.width + 4.0 * s, icon.height + 4.0 * s);
            canvas.fill_rounded_rect(around, 5.0 * s, with_alpha(t.blue, 0.22));
            canvas.stroke_rounded_rect_specular(around, 5.0 * s, t.blue, t.blue);
        }
        self.paint_icon(canvas, info, icon);
        let (large, small) = ((FontFace::Bold, letters(LARGE, s)), (FontFace::Regular, letters(SMALL, s)));
        let size = info.short_size();
        let (ends, stands) = (rect.right() - 9.0 * s, rect.y + 21.0 * s);
        let look = (FontFace::Regular, large.1);
        self.say_until(canvas, &size, (ends, stands), look, t.primary);
        let x = 49.0 * s;
        let room = ends - self.text.measure_width(&size, look.0, look.1) - 8.0 * s - x;
        let name = self.shorten(&info.name(), room, large);
        self.say(canvas, &name, (x, stands), large, t.primary);
        let strings = finder_strings();
        let changed = info.only().map(|entry| date(entry.modified_unix_secs)).filter(|date| !date.is_empty());
        let under = match (&info.disk, changed) {
            (None, Some(date)) => format!("{} {date}", labelled(strings.modified)),
            (Some(disk), _) => {
                let left = shell_core::i18n::format::format_bytes_compact(disk.free_bytes);
                format!("{} {left}", labelled(strings.disk_available))
            }
            (None, None) => String::new(),
        };
        let under = self.shorten(&under, ends - x, small);
        self.say(canvas, &under, (49.5 * s, rect.y + 38.5 * s), small, t.secondary);
    }

    /// The part of a line that is chosen, behind its letters.
    fn paint_chosen(&mut self, canvas: &mut Canvas<'_>, line: &Line, place: RectF, (from, to): (usize, usize)) {
        let count = line.1.chars().count();
        let (from, to) = (from.saturating_sub(line.0).min(count), to.saturating_sub(line.0).min(count));
        if from < to {
            let steps = self.text.measure_char_offsets(&line.1, FontFace::Regular, letters(SMALL, self.scale));
            let chosen = RectF::new(place.x + steps[from], place.y, steps[to] - steps[from], place.height);
            canvas.fill_rect(chosen, with_alpha(self.tokens.blue, 0.32));
        }
    }

    fn paint_check(
        &mut self,
        canvas: &mut Canvas<'_>,
        frame: &Frame<'_>,
        deed: Deed,
        label: &str,
        on: Option<bool>,
        rect: RectF,
    ) {
        let (s, t) = (self.scale, self.tokens);
        let side = whole(TICK, s);
        let tick = RectF::new(rect.x, rect.y + ((rect.height - side) * 0.5).round(), side, side);
        let motion = frame.buttons.motion(deed);
        let filled = on != Some(false);
        let base = if filled { t.blue } else { t.card };
        canvas.fill_rounded_rect(tick, 3.5 * s, base);
        if !filled {
            canvas.stroke_rounded_rect_specular(tick, 3.5 * s, with_alpha(t.primary, 0.26), with_alpha(t.primary, 0.26));
        }
        let shade = 0.05 * motion.hover.clamp(0.0, 1.0) + 0.12 * motion.press.clamp(0.0, 1.0);
        canvas.fill_rounded_rect(tick, 3.5 * s, with_alpha(if t.dark { 0xFFFF_FFFF } else { 0xFF00_0000 }, shade));
        if filled {
            let (cx, cy) = (tick.center_x(), tick.center_y());
            // It bounces a little as it is put there.
            let grown = s * (1.0 + 0.5 * motion.pop.clamp(-0.4, 0.4));
            canvas.fill_sdf(tick, 0xFFFF_FFFF, |x, y| {
                let p = ((x - cx) / grown, (y - cy) / grown);
                let mark = if on.is_none() {
                    stroke(p, (-3.0, 0.0), (3.0, 0.0))
                } else {
                    stroke(p, (-3.2, 0.2), (-1.0, 2.6)).min(stroke(p, (-1.0, 2.6), (3.2, -2.8)))
                };
                (mark - 0.85) * grown
            });
        }
        let place = (tick.x + 18.5 * s, rect.center_y() + letters(SMALL, s) * 0.354);
        self.say(canvas, label, place, (FontFace::Regular, letters(SMALL, s)), t.primary);
        self.ring(canvas, frame, deed, tick, 3.5);
    }

    /// The shape of a button or a chooser; returns the ink for what is on it.
    fn paint_button(&mut self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, deed: Deed, rect: RectF, enabled: bool) -> u32 {
        let (s, t) = (self.scale, self.tokens);
        let motion = frame.buttons.motion(deed);
        let (hover, press) = if enabled { (motion.hover, motion.press) } else { (0.0, 0.0) };
        let strength = 0.075 + 0.03 * hover.clamp(0.0, 1.0) + 0.08 * press.clamp(0.0, 1.0);
        let fill = with_alpha(t.primary, if enabled { strength + if t.dark { 0.035 } else { 0.0 } } else { 0.035 });
        canvas.fill_rounded_rect(rect, 5.0 * s, fill);
        self.ring(canvas, frame, deed, rect, 5.0);
        if enabled { t.primary } else { with_alpha(t.primary, 0.32) }
    }

    fn paint_programs(&mut self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, rect: RectF) {
        let (s, t, info) = (self.scale, self.tokens, frame.info);
        let ink = self.paint_button(canvas, frame, Deed::Programs, rect, !info.programs.is_empty());
        self.paint_arrows(canvas, (rect.right() - 11.75 * s, rect.center_y()), ink);
        let Some(program) = info.opens_with().cloned() else { return };
        let small = (FontFace::Regular, letters(SMALL, s));
        let icon = RectF::new(rect.x + whole(10.0, s), rect.y + whole(2.0, s), whole(16.0, s), whole(16.0, s));
        let x = match &info.program_icon {
            Some((of, picture)) if *of == program => {
                canvas.blit_bitmap(picture, icon, 1.0);
                rect.x + 28.5 * s
            }
            _ => rect.x + 10.0 * s,
        };
        let usual = if info.opens_apart() { None } else { Some(fill(desktop_strings().usual_program, &[&program])) };
        let after = usual.as_ref().and_then(|all| all.strip_prefix(program.as_str())).unwrap_or_default();
        let room = rect.right() - 20.0 * s - x;
        let beside = self.text.measure_width(after, small.0, small.1);
        let name = self.shorten(&program, room - beside, small);
        let stands = rect.y + 14.0 * s;
        let wide = self.say(canvas, &name, (x, stands), small, ink);
        self.say(canvas, after, (x + wide, stands), small, t.secondary);
    }

    /// The two arrows of what opens a list of choices.
    fn paint_arrows(&self, canvas: &mut Canvas<'_>, (cx, cy): (f32, f32), ink: u32) {
        let s = self.scale;
        let around = RectF::new(cx - 5.0 * s, cy - 7.0 * s, 10.0 * s, 14.0 * s);
        canvas.fill_sdf(around, ink, |x, y| {
            let p = ((x - cx) / s, (y - cy) / s);
            let p = (p.0, p.1.abs());
            (stroke(p, (-2.1, 1.8), (0.0, 3.7)).min(stroke(p, (2.1, 1.8), (0.0, 3.7))) - 0.6) * s
        });
    }

    fn paint_table(&mut self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, rect: RectF, column: f32) {
        let (s, t, strings) = (self.scale, self.tokens, finder_strings());
        let line = s.round().max(1.0);
        let small = (FontFace::Regular, letters(SMALL, s));
        self.well(canvas, rect, 0.0);
        let (head, half) = (whole(TABLE_HEAD, s), rect.right() - column);
        let stands = rect.y + head * 0.5 + small.1 * 0.354;
        self.say(canvas, strings.name, (rect.x + 10.0 * s, stands), small, t.secondary);
        self.say(canvas, strings.info_privilege, (half + 17.0 * s, stands), small, t.secondary);
        canvas.fill_rect(RectF::new(half, rect.y + 6.0 * s, line, head - 12.0 * s), t.separator);
        let may_change = frame.info.access.as_ref().is_some_and(|access| access.may_change);
        let mut inside = canvas.with_clip(ClipRect::from_rect_f(rect));
        let canvas = &mut inside;
        // The bands go on under the last person, as in any list of the Mac's.
        for n in 0.. {
            let row = person_rect(rect, n, s);
            if row.y >= rect.bottom() - line {
                break;
            }
            let row = RectF::new(row.x + line, row.y, row.width - line * 2.0, row.height.min(rect.bottom() - line - row.y));
            let chosen = frame.marks.person == Some(n) && n < frame.rules.len();
            if chosen {
                canvas.fill_rect(row, t.blue);
            } else if n % 2 == 1 {
                canvas.fill_rect(row, t.row_alt);
            }
            let Some(rule) = frame.rules.get(n) else { continue };
            let (ink, less) = if chosen { (0xFFFF_FFFF, 0xCCFF_FFFF) } else { (t.primary, t.secondary) };
            self.paint_person(canvas, (rect.x + 17.0 * s, row.center_y()), rule.kind, less);
            let name = if rule.kind == Kind::Me { fill(strings.info_me, &[&rule.name]) } else { rule.name.clone() };
            let (x, stands) = (rect.x + 32.5 * s, row.y + 12.0 * s);
            let name = self.shorten(&name, half - x - 4.0 * s, small);
            self.say(canvas, &name, (x, stands), small, ink);
            let choice = privilege_rect(rect, n, column, s);
            let (x, ends) = (choice.x + 4.5 * s, choice.right() - 15.0 * s);
            let label = self.shorten(rule.privilege.label(), ends - 4.0 * s - x, small);
            let faint = if rule.privilege == Privilege::Custom && !chosen { t.secondary } else { ink };
            self.say(canvas, &label, (x, stands), small, faint);
            let motion = frame.buttons.motion(Deed::Choose(n));
            if may_change {
                let over = with_alpha(ink, 0.55 + 0.45 * motion.hover.max(motion.press).clamp(0.0, 1.0));
                self.paint_arrows(canvas, (ends + 4.0 * s, row.center_y()), over);
            }
            self.ring(canvas, frame, Deed::Choose(n), RectF::new(choice.x + 2.0 * s, choice.y, choice.width - 4.0 * s, choice.height), 3.0);
        }
    }

    /// One person in a circle, two for a group and three for everyone.
    fn paint_person(&self, canvas: &mut Canvas<'_>, (cx, cy): (f32, f32), kind: Kind, ink: u32) {
        let s = self.scale;
        // A head over shoulders, `k` times as large as alone in its circle.
        let person = |p: (f32, f32), x: f32, k: f32| {
            let (x, y) = ((p.0 - x) / k, p.1 / k);
            let head = x.hypot(y + 1.9) - 1.65;
            let body = (x * 0.92).hypot(y - 3.6) - 3.1;
            head.min(body.max(y - 3.1)) * k
        };
        let around = RectF::new(cx - 9.0 * s, cy - 7.5 * s, 18.0 * s, 15.0 * s);
        canvas.fill_sdf(around, ink, |x, y| {
            let p = ((x - cx) / s, (y - cy) / s);
            s * match kind {
                Kind::Me | Kind::Person => {
                    let ring = (p.0.hypot(p.1) - 5.7).abs() - 0.45;
                    // Shoulders end at the circle.
                    ring.min(person((p.0, p.1 - 0.4), 0.0, 1.0).max(p.0.hypot(p.1) - 5.2))
                }
                Kind::Group => person(p, -2.9, 1.05).min(person(p, 2.9, 1.05)),
                Kind::Everyone => {
                    let sides = person((p.0, p.1 - 0.5), -4.7, 0.82).min(person((p.0, p.1 - 0.5), 4.7, 0.82));
                    let middle = person(p, 0.0, 1.1);
                    // The one in front has a little air around it.
                    middle.min(sides.max(0.7 - middle))
                }
            }
        });
    }

    fn paint_tools(&mut self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, rect: RectF) {
        let (s, t) = (self.scale, self.tokens);
        let access = frame.info.access.as_ref();
        let may_change = access.is_some_and(|access| access.may_change);
        let tools = tool_rects(rect, s);
        let group = RectF::new(rect.x, rect.y, whole(72.0, s), rect.height);
        let base = with_alpha(t.primary, if t.dark { 0.11 } else { 0.075 });
        canvas.fill_rounded_rect(group, 5.0 * s, base);
        let line = s.round().max(1.0);
        for (deed, place) in tools {
            let enabled = match deed {
                Deed::Add => may_change,
                Deed::Remove => may_change && frame.marks.person.is_some_and(|n| n < frame.rules.len()),
                _ => access.is_some(),
            };
            let motion = frame.buttons.motion(deed);
            let lit = if enabled { 0.04 * motion.hover.clamp(0.0, 1.0) + 0.09 * motion.press.clamp(0.0, 1.0) } else { 0.0 };
            let ink = with_alpha(t.primary, if enabled { 0.85 } else { 0.28 });
            let (cx, cy) = (place.center_x(), place.center_y());
            if deed == Deed::Padlock {
                let ink = with_alpha(t.primary, if enabled { 0.62 + 4.0 * lit } else { 0.28 });
                self.paint_padlock(canvas, (place.right() - 6.0 * s, cy), frame.unlocked, ink);
                self.ring(canvas, frame, deed, place, 4.0);
                continue;
            }
            if lit > 0.0 {
                let mut only = canvas.with_clip(ClipRect::from_rect_f(place));
                only.fill_rounded_rect(group, 5.0 * s, with_alpha(t.primary, lit));
            }
            if deed != Deed::Add {
                let split = RectF::new(place.x, rect.y + 4.0 * s, line, rect.height - 8.0 * s);
                canvas.fill_rect(split, with_alpha(t.primary, 0.14));
            }
            match deed {
                Deed::Rights => {
                    let (cx, dot) = (cx - 4.0 * s, 0.75 * s);
                    let around = RectF::new(cx - 7.0 * s, cy - 7.0 * s, 14.0 * s, 14.0 * s);
                    canvas.fill_sdf(around, ink, |x, y| {
                        let (x, y) = (x - cx, y - cy);
                        let dots = (x.abs() - 2.6 * s).abs().min(x.abs()).hypot(y) - dot;
                        dots.min((x.hypot(y) - 5.6 * s).abs() - 0.5 * s)
                    });
                    let arrow = (cx + 11.0 * s, cy + 0.3 * s);
                    canvas.fill_sdf(RectF::new(arrow.0 - 4.0 * s, arrow.1 - 4.0 * s, 8.0 * s, 8.0 * s), ink, |x, y| {
                        let p = (((x - arrow.0) / s).abs(), (y - arrow.1) / s);
                        (stroke(p, (0.0, 1.1), (2.0, -0.9)) - 0.6) * s
                    });
                }
                _ => {
                    let around = RectF::new(cx - 6.0 * s, cy - 6.0 * s, 12.0 * s, 12.0 * s);
                    canvas.fill_sdf(around, ink, |x, y| {
                        let p = ((x - cx) / s, (y - cy) / s);
                        let flat = stroke(p, (-3.8, 0.0), (3.8, 0.0));
                        let upright = if deed == Deed::Add { stroke(p, (0.0, -3.8), (0.0, 3.8)) } else { f32::MAX };
                        (flat.min(upright) - 0.6) * s
                    });
                }
            }
            self.ring(canvas, frame, deed, place, 5.0);
        }
    }

    /// 11 by 13.5, with its shackle up when it is open.
    fn paint_padlock(&self, canvas: &mut Canvas<'_>, (cx, cy): (f32, f32), open: bool, ink: u32) {
        let s = self.scale;
        let around = RectF::new(cx - 8.0 * s, cy - 11.0 * s, 16.0 * s, 20.0 * s);
        canvas.fill_sdf(around, ink, |x, y| {
            let (x, y) = ((x - cx) / s, (y - cy) / s);
            let body = {
                let (dx, dy) = (x.abs() - 4.0, (y - 2.75).abs() - 2.5);
                dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - 1.5
            };
            let up = if open { 2.2 } else { 0.0 };
            let (bx, by) = (x, y + 3.0 + up);
            let arch = if by < 0.0 { (bx.hypot(by) - 2.9).abs() } else { (bx.abs() - 2.9).abs().hypot(0.0) };
            // Its legs go down to the body, or one of them when it is open.
            let leg = by - if open && x > 0.0 { 1.0 } else { 3.4 + up };
            body.min((arch - 0.7).max(leg)) * s
        });
    }

    /// Where something is written: a field, the table.
    fn well(&self, canvas: &mut Canvas<'_>, rect: RectF, radius: f32) {
        let (s, t) = (self.scale, self.tokens);
        let fill = if t.dark { with_alpha(0xFFFF_FFFF, 0.05) } else { 0xFFFF_FFFF };
        let edge = with_alpha(t.primary, if t.dark { 0.14 } else { 0.12 });
        if radius > 0.0 {
            canvas.fill_rounded_rect(rect, radius * s, fill);
            return canvas.stroke_rounded_rect_specular(rect, radius * s, edge, edge);
        }
        canvas.fill_rect(rect, fill);
        let line = s.round().max(1.0);
        canvas.fill_rect(RectF { height: line, ..rect }, edge);
        canvas.fill_rect(RectF { y: rect.bottom() - line, height: line, ..rect }, edge);
        let sides = RectF::new(rect.x, rect.y + line, line, rect.height - line * 2.0);
        canvas.fill_rect(sides, edge);
        canvas.fill_rect(RectF { x: rect.right() - line, ..sides }, edge);
    }

    /// Around what the keyboard is on, and always around a field that is being written in.
    fn ring(&self, canvas: &mut Canvas<'_>, frame: &Frame<'_>, deed: Deed, rect: RectF, radius: f32) {
        if frame.marks.focused == Some(deed) && (frame.marks.ring || deed.is_field()) {
            let s = self.scale;
            canvas.focus_ring(rect, radius * s, with_alpha(self.tokens.blue, 0.75), s);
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
