//! What Mako Media (`mako-media.exe`) draws itself, into `MakoAppWindow`'s premultiplied BGRA buffer.
//!
//! The controls lie on loose pieces of Liquid Glass (`plates`) over what plays or is looked at. The
//! display's card draws that glass over a film or a picture, which it shows under this; over the
//! rest it is drawn here. What lies on it is drawn here always.
//!
//! Every user-visible string comes strictly from [`shell_core::i18n::MediaStrings`].

use mako_chrome::TrafficLightRasterCache;
use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::{lerp_premul, mix_argb, with_alpha};
use mako_ui::glass_pane::{GlassPane, PaneLook};
use mako_ui::sdf::rounded_rect_sdf;
use mako_ui::text::{FontFace, TextEngine};
use mako_ui::tokens::{ThemeTokens, Typography};
use mako_ui::widgets::button::{ButtonLook, ButtonVariant};
use mako_ui::widgets::chrome::{Lights, draw_traffic_lights};
use mako_ui::widgets::page;
use media_core::{
    Chapter, PlaybackSpeed, PlaybackState, RepeatMode, SubtitleStyle, ThumbnailImage, Volume,
};
use shell_core::i18n::{MediaStrings, fill};
use shell_core::{GlassProfile, ScreenRect};
use shell_ports::SystemFonts;
use shell_ui::RectF;

use super::layout::{Control, ControlRect, Layout, PLAYLIST_RADIUS, Slab, format_speed, format_time_us};
use super::plates::{Of, Plate, There, plates};
use super::signs::Sign;
use super::still::StillView;
use crate::media::cover::Cover;
use crate::media::subtitles::{SubtitleCompositor, SubtitleRenderContent};

/// Read-only view snapshot passed to [`MediaScene::paint_rects`].
pub(crate) struct MediaView<'a> {
    pub strings: &'a MediaStrings,
    pub tokens: &'a ThemeTokens,
    pub glass: GlassProfile,
    pub lights: &'a Lights,
    pub title: &'a str,
    pub subtitle_caption: Option<&'a str>,
    pub state: &'a PlaybackState,
    pub has_media: bool,
    /// A film, or what is being opened as one.
    pub has_video: bool,
    /// The film shows, under this.
    pub film_below: bool,
    /// What shows and does not play.
    pub still: Option<&'a StillView>,
    /// The display's card shows it, under this: what is drawn here leaves its place free.
    pub still_below: bool,
    /// The card also draws the glass, over what it shows.
    pub glass_below: bool,
    pub position_us: i64,
    pub duration_us: Option<i64>,
    pub volume: Volume,
    pub muted: bool,
    pub speed: PlaybackSpeed,
    pub full_screen: bool,
    pub subtitles_active: bool,
    pub repeat: RepeatMode,
    pub shuffle: bool,
    pub there: There,
    pub seek_knob_scale: f32,
    pub vol_knob_scale: f32,
    pub still_knob_scale: f32,
    pub playlist_titles: &'a [String],
    pub playlist_current: Option<usize>,
    pub chapters: &'a [Chapter],
    pub hovered: Option<Control>,
    pub pressed: Option<Control>,
    pub focused: Option<Control>,
    pub scrub: Option<Preview<'a>>,
    pub status_banner: Option<&'a str>,
    pub audio_artist_album: Option<&'a str>,
    pub audio_codec_badge: Option<&'a str>,
    pub cover: Option<&'a Cover>,
    pub subtitle_style: &'a SubtitleStyle,
    pub subtitle_content: &'a SubtitleRenderContent<'a>,
}

/// What shows over a place of the timeline.
#[derive(Clone, Copy)]
pub(crate) struct Preview<'a> {
    pub pts_us: i64,
    pub chapter: Option<&'a str>,
    pub picture: Option<&'a ThumbnailImage>,
    /// What the pictures of this film measure, known before the first of them is there.
    pub size: (u32, u32),
}

/// Who draws the glass of the controls.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Glass {
    /// The display's card, under this.
    Card,
    /// The window, over what it drew itself.
    Window,
    /// Nobody can: what is behind is not in the window, and the card does not do it, or not yet.
    Nobody,
}

impl MediaView<'_> {
    /// A picture or pages on all of the display: nothing of the desktop shows through.
    fn is_on_black(&self) -> bool {
        self.full_screen && self.still.is_some_and(|still| !still.is_words())
    }

    fn is_film(&self) -> bool {
        self.still.is_none() && self.has_media && self.has_video
    }

    fn ground(&self) -> (u32, u32) {
        if self.is_film() {
            return (0xFF_000000, 0xFF_000000);
        }
        ground(self.tokens.dark, self.is_on_black())
    }

    /// The controls go when nobody needs them.
    fn hides(&self) -> bool {
        self.is_film() || self.still.is_some()
    }

    fn glass(&self) -> Glass {
        if self.is_film() || self.still_below {
            if self.glass_below { Glass::Card } else { Glass::Nobody }
        } else if self.is_on_black() {
            Glass::Nobody
        } else {
            Glass::Window
        }
    }

    /// Whether what lies on the glass is light.
    fn is_dark(&self) -> bool {
        is_glass_dark(self.tokens.dark, self.is_film(), self.is_on_black())
    }
}

/// Over a film, and a picture on all of the display, the glass is the dark one.
pub(crate) const fn is_glass_dark(dark: bool, film: bool, on_black: bool) -> bool {
    dark || film || on_black
}

/// The colours behind everything, at the top of the window and at its bottom. The alpha is that of
/// the first.
pub(crate) const fn ground(dark: bool, on_black: bool) -> (u32, u32) {
    match (on_black, dark) {
        (true, _) => (0xFF_000000, 0xFF_000000),
        (_, true) => (0xDA_18181B, 0xE6_121215),
        _ => (0xDC_F5F5F7, 0xE8_EAEAEE),
    }
}

/// The colours of what lies on the glass.
#[derive(Clone, Copy)]
struct Inks {
    main: u32,
    soft: u32,
    /// The rail of a slider, what is under the pointer and what is held.
    rail: u32,
    lit: u32,
    held: u32,
    /// What is on.
    on: u32,
    focus: u32,
}

impl Inks {
    fn of(dark: bool, tokens: &ThemeTokens) -> Self {
        let blue = tokens.blue;
        if dark {
            Self {
                main: 0xF2_FFFFFF,
                soft: 0xB8_FFFFFF,
                rail: 0x3D_FFFFFF,
                lit: 0x22_FFFFFF,
                held: 0x3C_FFFFFF,
                on: mix_argb(blue, 0xFF_FFFFFF, 0.5),
                focus: with_alpha(blue, 0.9),
            }
        } else {
            Self {
                main: with_alpha(0xFF_000000, 0.80),
                soft: with_alpha(0xFF_000000, 0.56),
                rail: 0x24_000000,
                lit: 0x14_000000,
                held: 0x28_000000,
                on: mix_argb(blue, 0xFF_000000, 0.12),
                focus: with_alpha(blue, 0.9),
            }
        }
    }
}

/// How far from a pane of glass what it shows bent and blurred may be, with the glass turned all
/// the way up.
const SEEN_DIP: f32 = 40.0;

/// Room around a piece of glass that its shadow, or the ring of what has the focus, may take.
const ROUND_DIP: f32 = 31.0;

/// Stateful CPU canvas renderer holding cached font glyphs, traffic-light rasters and glass.
pub(crate) struct MediaScene {
    text: TextEngine,
    lights_cache: TrafficLightRasterCache,
    subtitles: SubtitleCompositor,
    /// The glass the window draws, each piece of it with what it keeps.
    panes: Vec<(Of, GlassPane)>,
    /// What was there under something of which only a part shows.
    before: Vec<u32>,
}

impl MediaScene {
    pub(crate) fn new(fonts: &SystemFonts) -> Self {
        Self {
            text: TextEngine::from_system_fonts(fonts),
            lights_cache: TrafficLightRasterCache::default(),
            subtitles: SubtitleCompositor::new_shared(),
            panes: Vec::new(),
            before: Vec::new(),
        }
    }

    pub(crate) fn engine(&mut self) -> &mut TextEngine {
        &mut self.text
    }

    pub(crate) fn invalidate_subtitles(&mut self) {
        self.subtitles.invalidate();
    }

    /// How wide a message is.
    pub(crate) fn message_width(&mut self, message: &str, scale: f32) -> f32 {
        self.text.measure_width(message, FontFace::Medium, (Typography::CAPTION * scale).round())
    }

    /// Lets go of what is kept of the glass and of what faded.
    pub(crate) fn rest(&mut self) {
        (self.panes, self.before) = (Vec::new(), Vec::new());
    }

    /// Paints the complete overlay into `pixels` (`width x height` premultiplied BGRA).
    #[cfg(test)]
    pub(crate) fn paint(
        &mut self,
        pixels: &mut [u32],
        (width, height): (usize, usize),
        layout: &Layout,
        view: &MediaView<'_>,
    ) {
        let full = [ScreenRect::new(0, 0, width as i32, height as i32)];
        self.paint_rects(pixels, width, height, layout, view, &full);
    }

    /// Paints only the requested `dirty_rects` into `pixels`, clipping every layer and skipping
    /// sections outside each dirty rect while keeping pixel output identical to a full repaint.
    pub(crate) fn paint_rects(
        &mut self,
        pixels: &mut [u32],
        width: usize,
        height: usize,
        layout: &Layout,
        view: &MediaView<'_>,
        dirty_rects: &[ScreenRect],
    ) {
        if width == 0 || height == 0 || pixels.len() < width.saturating_mul(height) {
            return;
        }
        let pixels = &mut pixels[..width * height];
        let plates = plates(layout, &view.there);
        if view.glass() != Glass::Window {
            self.panes = Vec::new();
        }
        for dirty in dirty_rects {
            let clip = ClipRect {
                x0: dirty.x,
                y0: dirty.y,
                x1: dirty.x.saturating_add(dirty.width),
                y1: dirty.y.saturating_add(dirty.height),
            }
            .intersect(ClipRect::from_size(width, height));
            if clip.is_empty() {
                continue;
            }
            for y in clip.y0..clip.y1 {
                let row = (y as usize) * width;
                pixels[row + clip.x0 as usize..row + clip.x1 as usize].fill(0);
            }
            self.paint_ground(&mut Canvas::new(pixels, width, height).with_clip(clip), layout, view);
            // Subtitles are on the film, before the controls, and clipped like all the rest so that
            // no part of them is blended twice.
            if view.is_film() && !matches!(view.subtitle_content, SubtitleRenderContent::Empty) {
                self.paint_subtitles(pixels, (width, height), layout, view, clip, &plates);
            }
            let mut full = Canvas::new(pixels, width, height);
            let mut canvas = full.with_clip(clip);
            self.paint_stage(&mut canvas, layout, view);
            self.paint_top(&mut canvas, layout, view);
            for plate in &plates {
                self.paint_plate(&mut canvas, layout, view, plate);
            }
        }
    }

    /// What is behind everything, unless the display's card shows it.
    fn paint_ground(&self, canvas: &mut Canvas<'_>, layout: &Layout, view: &MediaView<'_>) {
        if view.still_below || (view.is_film() && view.film_below) {
            return;
        }
        let all = RectF::new(0.0, 0.0, layout.width, layout.height);
        let (top, bottom) = view.ground();
        match view.cover.filter(|_| view.has_media && view.still.is_none() && !view.has_video) {
            Some(cover) => {
                let much = if view.tokens.dark { 0.46 } else { 0.42 };
                cover.wash.fill(canvas, all, with_alpha(top | 0xFF00_0000, 0.94), much);
            }
            None => canvas.fill_rounded_gradient(all, 0.0, top, bottom),
        }
    }

    fn paint_subtitles(
        &mut self,
        pixels: &mut [u32],
        (width, height): (usize, usize),
        layout: &Layout,
        view: &MediaView<'_>,
        clip: ClipRect,
        plates: &[Plate],
    ) {
        let place = layout.subtitle_viewport();
        let place = RectF::new(place.x, place.y, place.width, place.height);
        if ClipRect::from_rect_f(place).intersect(clip).is_empty() {
            return;
        }
        self.subtitles.paint_clipped_with_text(
            &mut self.text,
            pixels,
            width,
            height,
            layout.subtitle_place(view.subtitle_content),
            layout.scale,
            view.subtitle_style,
            view.subtitle_content,
            clip,
        );
        // Those with a place of their own do not make way: they would lie on the glass.
        let mut full = Canvas::new(pixels, width, height);
        let mut canvas = full.with_clip(clip);
        for plate in plates.iter().filter(|plate| plate.shown > 0.5) {
            canvas.clear_rounded_rect(plate.rect, plate.radius);
        }
    }

    fn paint_stage(&mut self, canvas: &mut Canvas<'_>, layout: &Layout, view: &MediaView<'_>) {
        if let Some(still) = view.still {
            if canvas.is_visible(still.area()) {
                still.paint(canvas, &mut self.text, view.tokens, view.still_below);
            }
        } else if !view.has_media {
            self.paint_empty(canvas, layout, view);
        } else if !view.has_video {
            self.paint_song(canvas, layout, view);
        }
    }

    fn paint_empty(&mut self, canvas: &mut Canvas<'_>, layout: &Layout, view: &MediaView<'_>) {
        let (s, tokens, card) = (layout.scale, view.tokens, layout.empty_card);
        if !canvas.is_visible(card) {
            return;
        }
        let snap = |dip: f32| (dip * s).round();
        let middle = (card.center_x(), card.y + snap(48.0));
        canvas.fill_circle(middle.0, middle.1, snap(34.0), with_alpha(tokens.primary, 0.07));
        Sign::Play.draw(canvas, middle, snap(28.0), with_alpha(tokens.primary, 0.62));
        let line = |y: f32, high: f32| {
            RectF::new(card.x, (middle.1 + snap(y)).round(), card.width, snap(high))
        };
        let (title, hint) = (view.strings.empty_title, view.strings.empty_hint);
        let size = snap(Typography::PAGE_TITLE);
        let face = FontFace::Semibold;
        self.text.draw_text_centered(canvas, title, line(48.0, 24.0), face, size, tokens.primary);
        let size = snap(Typography::CAPTION);
        let face = FontFace::Regular;
        self.text.draw_text_centered(canvas, hint, line(74.0, 20.0), face, size, tokens.secondary);
        if let Some(open) = layout.rect_of(Control::OpenFile) {
            let is = |control: Option<Control>| control == Some(Control::OpenFile);
            let look = ButtonLook {
                hovered: is(view.hovered),
                pressed: is(view.pressed),
                focused: is(view.focused),
                disabled: false,
            };
            page::draw_button(
                canvas,
                &mut self.text,
                open.rect,
                view.strings.open_file,
                ButtonVariant::Primary,
                look,
                tokens,
                s,
            );
        }
    }

    fn paint_song(&mut self, canvas: &mut Canvas<'_>, layout: &Layout, view: &MediaView<'_>) {
        let (s, tokens) = (layout.scale, view.tokens);
        let snap = |dip: f32| (dip * s).round();
        let place = layout.cover;
        // As the cover is, which not always is a square.
        let at = view.cover.map_or(place, |cover| {
            let (w, h) = (cover.art.width as f32, cover.art.height as f32);
            let by = place.width / w.max(h).max(1.0);
            let (w, h) = ((w * by).round(), (h * by).round());
            RectF::new(
                (place.center_x() - w * 0.5).round(),
                (place.bottom() - h).round(),
                w,
                h,
            )
        });
        let radius = snap(14.0).min(at.height * 0.2);
        let shade = with_alpha(0xFF_000000, if tokens.dark { 0.42 } else { 0.22 });
        canvas.drop_shadow(at, radius, snap(30.0), snap(10.0), shade);
        if let Some(cover) = view.cover {
            canvas.blit_bitmap_rounded(&cover.art, at, radius, 1.0);
            let (light, low) = if tokens.dark { (0x24_FFFFFF, 0x0E_FFFFFF) } else { (0x30_FFFFFF, 0x14_000000) };
            canvas.stroke_rounded_rect_specular(at, radius, light, low);
        } else {
            let (top, bottom) = if tokens.dark {
                (mix_argb(0xFF_3A3A42, tokens.blue, 0.34), mix_argb(0xFF_202026, tokens.blue, 0.14))
            } else {
                (mix_argb(0xFF_FFFFFF, tokens.blue, 0.10), mix_argb(0xFF_E2E4EC, tokens.blue, 0.16))
            };
            canvas.fill_rounded_gradient(at, radius, top, bottom);
            let ink = if tokens.dark { 0xD8_FFFFFF } else { with_alpha(tokens.blue, 0.86) };
            Sign::Note.draw(canvas, (at.center_x(), at.center_y()), (at.width * 0.42).round(), ink);
        }

        let meta = layout.audio_meta_rect;
        let mut y = meta.y;
        let mut line = |canvas: &mut Canvas<'_>, words: &str, face, dip: f32, high: f32, ink| {
            let rect = RectF::new(meta.x, y, meta.width, snap(high));
            self.text.draw_text_centered(canvas, words, rect, face, snap(dip), ink);
            y += snap(high);
        };
        line(canvas, view.title, FontFace::Semibold, Typography::PAGE_TITLE, 26.0, tokens.primary);
        if let Some(words) = view.audio_artist_album {
            let ink = with_alpha(tokens.primary, 0.7);
            line(canvas, words, FontFace::Regular, Typography::BODY, 20.0, ink);
        }
        if let Some(words) = view.audio_codec_badge {
            line(canvas, words, FontFace::Regular, Typography::MICRO, 18.0, tokens.muted);
        }
    }

    /// The title and the Marbles.
    fn paint_top(&mut self, canvas: &mut Canvas<'_>, layout: &Layout, view: &MediaView<'_>) {
        // Over what does not play, the title stays unless it fills the display.
        let stays = !view.hides() || (view.still.is_some() && !view.full_screen);
        let shown = if stays { 1.0 } else { view.there.controls };
        let bounds = top_bar_bounds(layout);
        let mut before = std::mem::take(&mut self.before);
        faded(canvas, bounds, shown, &mut before, |canvas| self.paint_title(canvas, layout, view));
        self.before = before;
    }

    fn paint_title(&mut self, canvas: &mut Canvas<'_>, layout: &Layout, view: &MediaView<'_>) {
        let s = layout.scale;
        let bar = top_bar_bounds(layout);
        if view.full_screen && view.still.is_some_and(StillView::is_words) {
            let paper = if view.tokens.dark { 0xF0_18181B } else { 0xF0_F5F5F7 };
            canvas.fill_rect(layout.top_bar, paper);
        } else if view.is_film() || view.is_on_black() {
            // The title is read on it, whatever the film is there: darkest at the top and gone at
            // the bottom. Row by row, for a gradient of the canvas keeps the top's alpha.
            let rows = bar.height.ceil() as i32;
            for row in 0..rows {
                // Held where the title is, then let go: it is read over a white film too.
                let down = (row as f32 + 0.5) / rows as f32;
                let line = RectF::new(bar.x, bar.y + row as f32, bar.width, 1.0);
                canvas.fill_rect(line, with_alpha(0xFF_000000, 0.6 * (1.0 - down * down)));
            }
        }
        if !view.full_screen {
            draw_traffic_lights(
                canvas,
                &layout.chrome.traffic_lights,
                view.lights,
                view.tokens,
                &mut self.lights_cache,
            );
        }
        let inks = Inks::of(view.is_dark(), view.tokens);
        let title = layout.title_rect;
        let size = (Typography::BODY * s).round();
        let Some(caption) = view.subtitle_caption else {
            let face = FontFace::Semibold;
            self.text.draw_text_centered(canvas, view.title, title, face, size, inks.main);
            return;
        };
        let name = RectF::new(title.x, title.y + (4.0 * s).round(), title.width, (20.0 * s).round());
        let under = RectF::new(title.x, name.bottom(), title.width, (16.0 * s).round());
        self.text.draw_text_centered(canvas, view.title, name, FontFace::Semibold, size, inks.main);
        let size = (Typography::FOOTNOTE * s).round();
        self.text.draw_text_centered(canvas, caption, under, FontFace::Regular, size, inks.soft);
    }

    /// Draws a piece of glass, unless the display's card does, and what lies on it.
    fn paint_plate(
        &mut self,
        canvas: &mut Canvas<'_>,
        layout: &Layout,
        view: &MediaView<'_>,
        plate: &Plate,
    ) {
        let bounds = plate_bounds(plate.rect, layout.scale);
        if !canvas.is_visible(bounds) {
            return;
        }
        let mut before = std::mem::take(&mut self.before);
        faded(canvas, bounds, plate.shown, &mut before, |canvas| {
            self.paint_glass(canvas, layout.scale, view, plate);
            match plate.of {
                Of::Controls(i) => self.paint_slab(canvas, layout, view, &layout.slabs[i]),
                Of::List => self.paint_list(canvas, layout, view),
                Of::Preview => self.paint_preview(canvas, layout.scale, view, plate.rect),
                Of::Message => self.paint_message(canvas, layout.scale, view, plate.rect),
            }
        });
        self.before = before;
    }

    fn paint_glass(&mut self, canvas: &mut Canvas<'_>, s: f32, view: &MediaView<'_>, plate: &Plate) {
        let Plate { of, rect, radius, .. } = *plate;
        let tokens = view.tokens;
        match view.glass() {
            Glass::Card => {}
            Glass::Window => {
                let at = self.panes.iter().position(|(pane, _)| *pane == of).unwrap_or_else(|| {
                    self.panes.push((of, GlassPane::default()));
                    self.panes.len() - 1
                });
                // Words go by under it, which have to be no more than colours there.
                let blur = Some(view.glass.blur_radius.unwrap_or(1.2).max(2.6));
                let shade = with_alpha(0xFF_000000, if tokens.dark { 0.34 } else { 0.15 });
                let look = PaneLook {
                    radius,
                    scale: s,
                    glass: GlassProfile { blur_radius: blur, ..view.glass },
                    tint: tokens.glass_tint,
                    shadows: (shade, tokens.panel_shadow),
                    rim: (tokens.panel_rim, tokens.panel_rim_low),
                };
                self.panes[at].1.draw(canvas, rect, look);
            }
            Glass::Nobody => {
                let dark = view.is_dark();
                let shade = with_alpha(0xFF_000000, if dark { 0.40 } else { 0.16 });
                canvas.drop_shadow(rect, radius, (20.0 * s).round(), (6.0 * s).round(), shade);
                let (top, bottom, light, low) = if dark {
                    (0xC8_26262B, 0xD2_1B1B20, 0x34_FFFFFF, 0x14_FFFFFF)
                } else {
                    (0xDB_FFFFFF, 0xE4_F0F0F4, 0xD8_FFFFFF, 0x1E_000000)
                };
                canvas.fill_rounded_gradient(rect, radius, top, bottom);
                canvas.stroke_rounded_rect_specular(rect, radius, light, low);
            }
        }
    }

    /// The controls on `slab`.
    fn paint_slab(&mut self, canvas: &mut Canvas<'_>, layout: &Layout, view: &MediaView<'_>, slab: &Slab) {
        let inks = Inks::of(view.is_dark(), view.tokens);
        for entry in &layout.controls {
            let (x, y) = (entry.rect.center_x(), entry.rect.center_y());
            let is_of_list = matches!(
                entry.control,
                Control::PlaylistRow(_)
                    | Control::PlaylistAdd
                    | Control::PlaylistRepeat
                    | Control::PlaylistShuffle
            );
            if is_of_list || !slab.rect.contains(x, y) {
                continue;
            }
            match entry.control {
                Control::SeekBar => self.paint_timeline(canvas, layout, view, &inks),
                Control::VolumeSlider => {
                    let part = if view.muted { 0.0 } else { view.volume.as_f32() };
                    let look = Slide { part, grown: view.vol_knob_scale, dimmed: false };
                    paint_slider(canvas, layout.volume_track, look, &inks, layout.scale);
                    paint_slider_focus(canvas, layout.volume_hit, view, entry.control, &inks, layout.scale);
                }
                Control::StillBar => {
                    let part = view.still.map_or(0.0, StillView::bar);
                    let look = Slide { part, grown: view.still_knob_scale, dimmed: false };
                    paint_slider(canvas, layout.still_track, look, &inks, layout.scale);
                    paint_slider_focus(canvas, entry.rect, view, entry.control, &inks, layout.scale);
                }
                _ => self.paint_button(canvas, layout.scale, view, entry, Some(slab), &inks),
            }
        }
        if slab.rect.contains(layout.still_text.center_x(), layout.still_text.center_y())
            && let Some(still) = view.still
        {
            let shown = still.shown();
            let words = match (shown.frame, shown.page) {
                (Some((frame, of)), _) => fill(view.strings.frame_of, &[&frame, &of]),
                (None, Some((page, of))) => fill(view.strings.number_of, &[&page, &of]),
                _ => return,
            };
            let size = (Typography::CAPTION * layout.scale).round();
            let rect = layout.still_text;
            self.text.draw_tabular(canvas, &words, rect, FontFace::Regular, size, inks.main, 0.5);
        }
    }

    fn paint_timeline(&mut self, canvas: &mut Canvas<'_>, layout: &Layout, view: &MediaView<'_>, inks: &Inks) {
        let s = layout.scale;
        let long = view.duration_us.unwrap_or(0).max(0);
        let part = if long > 0 {
            (view.position_us as f64 / long as f64).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let rail = layout.seek_track;
        let look = Slide { part, grown: view.seek_knob_scale, dimmed: long == 0 };
        paint_rail(canvas, rail, part, inks);
        // Where a chapter begins the rail is cut.
        for chapter in view.chapters.iter().filter(|c| c.start_us > 0 && c.start_us < long) {
            let x = rail.x + rail.width * (chapter.start_us as f64 / long as f64) as f32;
            let wide = (2.0 * s).round();
            let cut = RectF::new((x - wide * 0.5).round(), rail.y, wide, rail.height);
            canvas.fill_rect(cut, if view.is_dark() { 0x99_000000 } else { 0xCC_FFFFFF });
        }
        paint_knob(canvas, rail, look, s);
        paint_slider_focus(canvas, layout.seek_hit, view, Control::SeekBar, inks, s);

        let size = (Typography::FOOTNOTE * s).round();
        let face = FontFace::Medium;
        let gone = format_time_us(view.position_us);
        let place = layout.time_elapsed_rect;
        self.text.draw_tabular(canvas, &gone, place, face, size, inks.main, 0.0);
        if long > 0 {
            let left = format!("\u{2212}{}", format_time_us(long - view.position_us));
            let place = layout.time_total_rect;
            self.text.draw_tabular(canvas, &left, place, face, size, inks.main, 1.0);
        }
    }

    /// A button with its sign, and the light on it while the pointer is there.
    fn paint_button(
        &mut self,
        canvas: &mut Canvas<'_>,
        s: f32,
        view: &MediaView<'_>,
        entry: &ControlRect,
        slab: Option<&Slab>,
        inks: &Inks,
    ) {
        let (control, rect) = (entry.control, entry.rect);
        let is = |other: Option<Control>| entry.enabled && other == Some(control);
        // All of a round one, a pill in a capsule, and a circle elsewhere.
        let (place, radius) = match slab {
            Some(slab) if slab.button.is_some() => (slab.rect, slab.radius),
            Some(slab) if rect.height >= slab.rect.height => {
                let (x, y) = ((1.0 * s).round(), (4.0 * s).round());
                let pill = RectF::new(rect.x + x, rect.y + y, rect.width - x * 2.0, rect.height - y * 2.0);
                (pill, pill.height * 0.5)
            }
            _ => (rect, rect.width.min(rect.height) * 0.5),
        };
        let light = if is(view.pressed) {
            inks.held
        } else if is(view.hovered) {
            inks.lit
        } else {
            0
        };
        if light != 0 {
            canvas.fill_rounded_rect(place, radius, light);
        }
        let is_on = match control {
            Control::SubtitlesMenu => view.subtitles_active,
            Control::SpeedMenu => !view.speed.is_normal(),
            Control::PlaylistToggle => view.there.list > 0.5,
            Control::Shuffle | Control::PlaylistShuffle => view.shuffle,
            Control::PlaylistRepeat => view.repeat != RepeatMode::Off,
            _ => false,
        };
        let ink = if is_on { inks.on } else { inks.main };
        let ink = if entry.enabled { ink } else { with_alpha(ink, 0.34) };
        let words = |scene: &mut Self, canvas: &mut Canvas<'_>, words: &str, rect: RectF, dip: f32| {
            let size = (dip * s * 2.0).round() * 0.5;
            scene.text.draw_text_centered(canvas, words, rect, FontFace::Semibold, size, ink);
        };
        let middle = (rect.center_x(), rect.center_y());
        let sign = |canvas: &mut Canvas<'_>, sign: Sign, side: f32| {
            sign.draw(canvas, middle, (side * s).round(), ink);
        };
        let high = rect.height / s;
        let is_still = view.still.is_some();
        match control {
            Control::PlayPause => {
                let plays = view.still.map_or_else(
                    || matches!(view.state, PlaybackState::Playing),
                    |still| still.shown().plays,
                );
                let side = if high > 60.0 {
                    32.0
                } else if high > 40.0 {
                    23.0
                } else {
                    14.0
                };
                sign(canvas, if plays { Sign::Pause } else { Sign::Play }, side);
            }
            Control::Previous | Control::Next if is_still => {
                let back = control == Control::Previous;
                let side = if slab.is_some_and(|slab| slab.button.is_some()) { 19.0 } else { 15.0 };
                sign(canvas, if back { Sign::PageBack } else { Sign::PageOn }, side);
            }
            Control::Previous => sign(canvas, Sign::Previous, 21.0),
            Control::Next => sign(canvas, Sign::Next, 21.0),
            Control::BackTen | Control::ForwardTen => {
                let back = control == Control::BackTen;
                sign(canvas, if back { Sign::Back } else { Sign::Forward }, 29.0);
                let inside = RectF::new(rect.x, rect.y + (1.0 * s).round(), rect.width, rect.height);
                words(self, canvas, "10", inside, 9.5);
            }
            Control::Mute => {
                let is_silent = view.muted || view.volume.as_f32() < 0.01;
                let loud = Sign::Volume(view.volume.as_f32());
                sign(canvas, if is_silent { Sign::Muted } else { loud }, 18.0);
            }
            Control::SpeedMenu if is_on => words(self, canvas, &format_speed(view.speed), rect, 11.0),
            Control::SpeedMenu => sign(canvas, Sign::Speed, 17.0),
            Control::SubtitlesMenu => sign(canvas, Sign::Subtitles, 18.0),
            Control::Fullscreen => {
                sign(canvas, if view.full_screen { Sign::Shrink } else { Sign::Enlarge }, 15.0);
            }
            Control::PlaylistToggle => sign(canvas, Sign::List, 17.0),
            Control::OptionsMenu => sign(canvas, Sign::More, 17.0),
            Control::Shuffle => sign(canvas, Sign::Shuffle, 18.0),
            Control::PlaylistShuffle => sign(canvas, Sign::Shuffle, 16.0),
            Control::PlaylistRepeat => {
                let one = view.repeat == RepeatMode::One;
                sign(canvas, if one { Sign::RepeatOne } else { Sign::Repeat }, 16.0);
            }
            Control::PlaylistAdd => sign(canvas, Sign::Plus, 15.0),
            // Of words, the letters are made larger or smaller.
            Control::ZoomOut if view.still.is_some_and(StillView::is_words) => {
                words(self, canvas, "A", rect, 11.0);
            }
            Control::ZoomIn if view.still.is_some_and(StillView::is_words) => {
                words(self, canvas, "A", rect, 17.0);
            }
            Control::ZoomOut => sign(canvas, Sign::Minus, 15.0),
            Control::ZoomIn => sign(canvas, Sign::Plus, 15.0),
            Control::ZoomMenu => sign(canvas, Sign::Magnifier, 16.0),
            Control::ZoomLevel => {
                let percent = view.still.map_or(100, |still| still.shown().percent);
                words(self, canvas, &format!("{percent}%"), rect, Typography::CAPTION);
            }
            Control::OpenFile
            | Control::SeekBar
            | Control::VolumeSlider
            | Control::StillBar
            | Control::PlaylistRow(_) => {}
        }
        if is(view.focused) {
            canvas.focus_ring(place, radius, inks.focus, s);
        }
    }

    /// What is on the preview over the timeline: a picture of the film, the time and the chapter.
    fn paint_preview(&mut self, canvas: &mut Canvas<'_>, s: f32, view: &MediaView<'_>, at: RectF) {
        let Some(scrub) = view.scrub.as_ref() else {
            return;
        };
        let snap = |dip: f32| (dip * s).round();
        let inks = Inks::of(view.is_dark(), view.tokens);
        let pad = snap(6.0);
        let label = snap(if scrub.chapter.is_some() { 36.0 } else { 22.0 });
        let mut y = at.y + ((at.height - label) * 0.5).round() + snap(2.0);
        if view.is_film() {
            let high = (at.height - label - pad * 2.0).max(8.0);
            let wide = if scrub.size.0 > 0 { scrub.size.0 as f32 } else { at.width - pad * 2.0 };
            let x = (at.x + (at.width - wide) * 0.5).round();
            let picture = RectF::new(x, at.y + pad, wide.max(8.0), high);
            let round = snap(9.0);
            match scrub.picture {
                Some(thumb) => blit_thumbnail(canvas, thumb, picture, round),
                None => canvas.fill_rounded_rect(picture, round, inks.lit),
            }
            y = picture.bottom() + snap(3.0);
        } else if scrub.chapter.is_none() {
            y = at.y + ((at.height - snap(16.0)) * 0.5).round();
        }
        let line = |y: f32, high: f32| RectF::new(at.x + pad, y, at.width - pad * 2.0, snap(high));
        let size = snap(Typography::FOOTNOTE);
        let time = format_time_us(scrub.pts_us);
        self.text.draw_tabular(canvas, &time, line(y, 16.0), FontFace::Medium, size, inks.main, 0.5);
        if let Some(chapter) = scrub.chapter {
            let (rect, size) = (line(y + snap(16.0), 15.0), snap(Typography::MICRO));
            self.text.draw_text_centered(canvas, chapter, rect, FontFace::Regular, size, inks.soft);
        }
    }

    fn paint_list(&mut self, canvas: &mut Canvas<'_>, layout: &Layout, view: &MediaView<'_>) {
        let s = layout.scale;
        let snap = |dip: f32| (dip * s).round();
        let inks = Inks::of(view.is_dark(), view.tokens);
        let drawer = layout.playlist_drawer;
        let head = RectF::new(
            drawer.x + snap(18.0),
            drawer.y,
            (drawer.width - snap(130.0)).max(40.0),
            layout.playlist_list_rect.y - drawer.y,
        );
        let (name, size) = (view.strings.menu_playlist, snap(Typography::BODY));
        self.text.draw_text_in_rect(canvas, name, head, FontFace::Semibold, size, inks.main);
        for control in [Control::PlaylistRepeat, Control::PlaylistShuffle, Control::PlaylistAdd] {
            if let Some(entry) = layout.rect_of(control) {
                self.paint_button(canvas, s, view, &entry, None, &inks);
            }
        }

        let list = ClipRect::from_rect_f(layout.playlist_list_rect);
        let mut canvas = canvas.with_clip(list);
        // Its last row goes round the panel's corners with it.
        let round = snap(PLAYLIST_RADIUS - 8.0);
        for (idx, title) in view.playlist_titles.iter().enumerate() {
            let row = Control::PlaylistRow(idx);
            let Some(entry) = layout.rect_of(row) else {
                continue;
            };
            if !canvas.is_visible(entry.rect) {
                continue;
            }
            let is_current = view.playlist_current == Some(idx);
            let light = if view.pressed == Some(row) {
                inks.held
            } else if is_current {
                with_alpha(view.tokens.blue, 0.85)
            } else if view.hovered == Some(row) {
                inks.lit
            } else {
                0
            };
            if light != 0 {
                canvas.fill_rounded_rect(entry.rect, round, light);
            }
            let words = RectF::new(
                entry.rect.x + snap(12.0),
                entry.rect.y,
                (entry.rect.width - snap(24.0)).max(20.0),
                entry.rect.height,
            );
            let (face, ink) = if is_current {
                (FontFace::Medium, 0xFF_FFFFFF)
            } else {
                (FontFace::Regular, inks.main)
            };
            let size = snap(Typography::CAPTION);
            self.text.draw_text_in_rect(&mut canvas, title, words, face, size, ink);
            if view.focused == Some(row) {
                canvas.focus_ring(entry.rect, round, inks.focus, s);
            }
        }
    }

    fn paint_message(&mut self, canvas: &mut Canvas<'_>, s: f32, view: &MediaView<'_>, at: RectF) {
        let words = view.status_banner.unwrap_or_default();
        let is_error = matches!(view.state, PlaybackState::Error(_))
            || view.still.is_some_and(|still| still.failure().is_some());
        let mut ink = Inks::of(view.is_dark(), view.tokens).main;
        if is_error {
            canvas.fill_rounded_rect(at, at.height * 0.5, with_alpha(view.tokens.destructive, 0.82));
            ink = 0xFF_FFFFFF;
        }
        let size = (Typography::CAPTION * s).round();
        self.text.draw_text_centered(canvas, words, at, FontFace::Medium, size, ink);
    }
}

/// How a slider is now.
#[derive(Clone, Copy)]
struct Slide {
    part: f32,
    /// How far its knob has grown, under the pointer or held.
    grown: f32,
    /// There is nothing to move through.
    dimmed: bool,
}

fn paint_slider(canvas: &mut Canvas<'_>, rail: RectF, look: Slide, inks: &Inks, s: f32) {
    paint_rail(canvas, rail, look.part, inks);
    paint_knob(canvas, rail, look, s);
}

fn paint_rail(canvas: &mut Canvas<'_>, rail: RectF, part: f32, inks: &Inks) {
    let radius = rail.height * 0.5;
    canvas.fill_rounded_rect(rail, radius, inks.rail);
    let gone = rail.width * part.clamp(0.0, 1.0);
    if gone >= 1.0 {
        let gone = RectF::new(rail.x, rail.y, gone.max(rail.height), rail.height);
        canvas.fill_rounded_rect(gone, radius, inks.main);
    }
}

fn paint_knob(canvas: &mut Canvas<'_>, rail: RectF, look: Slide, s: f32) {
    if look.dimmed {
        return;
    }
    let grown = look.grown.clamp(0.0, 1.2);
    let (wide, high) = ((20.0 + 4.0 * grown) * s, (14.0 + 3.0 * grown) * s);
    let x = rail.x + rail.width * look.part.clamp(0.0, 1.0);
    let knob = RectF::new(x - wide * 0.5, rail.center_y() - high * 0.5, wide, high);
    canvas.draw_rounded_shadow(knob, high * 0.5, 4.0 * s, s, 0x3C_000000);
    canvas.fill_rounded_rect(knob, high * 0.5, 0xFF_FFFFFF);
}

fn paint_slider_focus(
    canvas: &mut Canvas<'_>,
    hit: RectF,
    view: &MediaView<'_>,
    control: Control,
    inks: &Inks,
    s: f32,
) {
    if view.focused == Some(control) {
        let high = (22.0 * s).round().min(hit.height);
        let ring = RectF::new(hit.x, (hit.center_y() - high * 0.5).round(), hit.width, high);
        canvas.focus_ring(ring, high * 0.5, inks.focus, s);
    }
}

/// Has `draw` draw in `area`, and leaves `shown` of that over what was there.
fn faded(
    canvas: &mut Canvas<'_>,
    area: RectF,
    shown: f32,
    before: &mut Vec<u32>,
    draw: impl FnOnce(&mut Canvas<'_>),
) {
    let mut part = canvas.with_clip(ClipRect::from_rect_f(area));
    let clip = part.clip;
    if shown <= 0.01 || clip.is_empty() {
        return;
    }
    if shown >= 0.996 {
        draw(&mut part);
        return;
    }
    let (width, long) = (part.width, (clip.x1 - clip.x0) as usize);
    let rows = (clip.y0..clip.y1).map(move |y| y as usize * width + clip.x0 as usize);
    before.clear();
    for row in rows.clone() {
        before.extend_from_slice(&part.pixels[row..row + long]);
    }
    draw(&mut part);
    for (row, was) in rows.zip(before.chunks_exact(long)) {
        for (now, &was) in part.pixels[row..row + long].iter_mut().zip(was) {
            if *now != was {
                *now = lerp_premul(was, *now, shown);
            }
        }
    }
}

/// All that a piece of glass at `rect` may draw on.
pub(crate) fn plate_bounds(rect: RectF, s: f32) -> RectF {
    let more = (ROUND_DIP * s).ceil();
    RectF::new(rect.x - more, rect.y - more, rect.width + more * 2.0, rect.height + more * 2.0)
}

pub(crate) fn top_bar_bounds(layout: &Layout) -> RectF {
    let bar = layout.top_bar;
    let low = layout.title_rect.bottom().max(bar.bottom()) + (4.0 * layout.scale).ceil();
    RectF::new(bar.x, bar.y, bar.width, low - bar.y)
}

/// The glass that comes and goes, each with its shadow.
pub(crate) fn controls_bounds(layout: &Layout) -> impl Iterator<Item = RectF> + '_ {
    layout.slabs.iter().map(|slab| plate_bounds(slab.rect, layout.scale))
}

pub(crate) fn hud_capsule_bounds(layout: &Layout) -> RectF {
    plate_bounds(layout.hud_capsule, layout.scale)
}

pub(crate) fn list_bounds(layout: &Layout) -> RectF {
    plate_bounds(layout.playlist_drawer, layout.scale)
}

/// All that a control draws on: its piece of glass, the list or the button on the empty window.
pub(crate) fn control_bounds(layout: &Layout, control: Control) -> RectF {
    match control {
        Control::OpenFile => plate_bounds(layout.empty_card, layout.scale),
        Control::PlaylistRepeat
        | Control::PlaylistShuffle
        | Control::PlaylistAdd
        | Control::PlaylistRow(_) => list_bounds(layout),
        _ => layout
            .slab_of(control)
            .map_or(RectF::default(), |slab| plate_bounds(slab.rect, layout.scale)),
    }
}

/// Where a message shows, however wide it is.
pub(crate) fn status_banner_band(layout: &Layout) -> RectF {
    let any = plate_bounds(layout.banner_rect(f32::MAX), layout.scale);
    RectF::new(0.0, any.y, layout.room.width, any.height)
}

/// Where the glass is that the window draws, with all round it that it shows bent and blurred: a part
/// of it is not drawn without the rest.
pub(crate) fn whole_glass(layout: &Layout, view: &MediaView<'_>) -> Vec<RectF> {
    if view.glass() != Glass::Window {
        return Vec::new();
    }
    let by = SEEN_DIP * layout.scale;
    let seen = |r: RectF| RectF::new(r.x - by, r.y - by, r.width + by * 2.0, r.height + by * 2.0);
    plates(layout, &view.there).iter().map(|plate| seen(plate.rect)).collect()
}

fn blit_thumbnail(canvas: &mut Canvas<'_>, thumb: &ThumbnailImage, dst: RectF, radius: f32) {
    let (sw, sh) = (thumb.width as usize, thumb.height as usize);
    if sw == 0 || sh == 0 || dst.width < 1.0 || dst.height < 1.0 {
        return;
    }
    let area = ClipRect::from_rect_f(dst).intersect(canvas.clip);
    let from = |at: i32, start: f32, long: f32, count: usize| {
        let at = (at as f32 + 0.5 - start) / long * count as f32;
        at.floor().clamp(0.0, (count - 1) as f32) as usize
    };
    for y in area.y0..area.y1 {
        let row = from(y, dst.y, dst.height, sh) * sw;
        for x in area.x0..area.x1 {
            let (outside, _, _) = rounded_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, dst, radius);
            let cover = ((0.5 - outside).clamp(0.0, 1.0) * 255.0).round() as u32;
            let at = (row + from(x, dst.x, dst.width, sw)) * 4;
            let dot = &thumb.pixels_bgra[at..at + 4];
            let part = |i: usize| u32::from(dot[i]) * cover / 255;
            canvas.blend_pixel(x, y, part(3) << 24 | part(2) << 16 | part(1) << 8 | part(0));
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::LazyLock;

    use shell_core::IconBitmap;
    use shell_core::i18n::{Language, media_strings_in};
    use shell_ports::FontSourcePort;

    use super::super::layout::LayoutInput;
    use super::super::layout::tests::{film, window};
    use super::*;

    static STYLE: LazyLock<SubtitleStyle> = LazyLock::new(SubtitleStyle::default);
    static IDLE: LazyLock<PlaybackState> = LazyLock::new(|| PlaybackState::Idle);

    const ALL: There = There { controls: 1.0, list: 0.0, preview: None, message: None };

    /// A window with nothing open, which a test changes what it is about in.
    pub(in crate::media::ui) fn view<'a>(tokens: &'a ThemeTokens, lights: &'a Lights) -> MediaView<'a> {
        MediaView {
            strings: media_strings_in(Language::EnUs),
            tokens,
            glass: GlassProfile::default(),
            lights,
            title: "Lumen",
            subtitle_caption: None,
            state: &IDLE,
            has_media: false,
            has_video: false,
            film_below: false,
            still: None,
            still_below: false,
            glass_below: false,
            position_us: 754_000_000,
            duration_us: Some(3_078_000_000),
            volume: Volume::FULL,
            muted: false,
            speed: PlaybackSpeed::NORMAL,
            full_screen: false,
            subtitles_active: false,
            repeat: RepeatMode::Off,
            shuffle: false,
            there: ALL,
            seek_knob_scale: 0.0,
            vol_knob_scale: 0.0,
            still_knob_scale: 0.0,
            playlist_titles: &[],
            playlist_current: None,
            chapters: &[],
            hovered: None,
            pressed: None,
            focused: None,
            scrub: None,
            status_banner: None,
            audio_artist_album: None,
            audio_codec_badge: None,
            cover: None,
            subtitle_style: &STYLE,
            subtitle_content: &SubtitleRenderContent::Empty,
        }
    }

    fn scene() -> MediaScene {
        MediaScene::new(&crate::finder_fonts::Win32FontSource.load_ui_fonts())
    }

    fn painted(scene: &mut MediaScene, layout: &Layout, view: &MediaView<'_>) -> Vec<u32> {
        let size = (layout.width as usize, layout.height as usize);
        let mut dots = vec![0xFF_FF00FF; size.0 * size.1];
        scene.paint(&mut dots, size, layout, view);
        dots
    }

    fn cover() -> Cover {
        let dots = (0..80 * 80).map(|i| if i % 80 < 40 { 0xFF_B04020 } else { 0xFF_2050B0 });
        Cover::new(IconBitmap::new(80, 80, dots.collect()))
    }

    #[test]
    fn over_a_film_nothing_is_drawn_but_what_lies_on_the_glass() {
        let (tokens, lights) = (ThemeTokens::new(true), Lights::default());
        let layout = Layout::compute(film((1040.0, 640.0), 1.0));
        let on_card = MediaView {
            has_media: true,
            has_video: true,
            film_below: true,
            glass_below: true,
            ..view(&tokens, &lights)
        };
        let mut scene = scene();
        let dots = painted(&mut scene, &layout, &on_card);
        let at = |dots: &[u32], x: f32, y: f32| dots[y as usize * 1040 + x as usize];
        assert_eq!(at(&dots, 200.0, 300.0), 0);
        // The glass of the card, beside the sign of the button, and the sign.
        let play = layout.slab_of(Control::PlayPause).unwrap().rect;
        assert_eq!(at(&dots, play.x + 8.0, play.center_y()), 0);
        assert!(at(&dots, play.center_x(), play.center_y()) >> 24 > 0xC0);

        // Until the card can, the piece is painted.
        let alone = MediaView { glass_below: false, ..on_card };
        let dots = painted(&mut scene, &layout, &alone);
        assert_eq!(at(&dots, 200.0, 300.0), 0);
        assert!(at(&dots, play.x + 8.0, play.center_y()) >> 24 > 0x80);

        // And without a picture of the film yet, the window is black and not seen through.
        let opening = MediaView { film_below: false, ..alone };
        let dots = painted(&mut scene, &layout, &opening);
        assert_eq!(at(&dots, 200.0, 300.0), 0xFF_000000);
    }

    #[test]
    fn a_part_drawn_anew_is_as_when_all_of_it_is_drawn() {
        use crate::app_kit::damage::Damage;
        let lights = Lights::default();
        let cover = cover();
        let titles: Vec<String> = (1..=5).map(|i| format!("Song {i}")).collect();
        let mut scene = scene();
        for dark in [true, false] {
            let tokens = ThemeTokens::new(dark);
            let base = view(&tokens, &lights);
            let preview = Preview {
                pts_us: 2_400_000_000,
                chapter: Some("The storm"),
                picture: None,
                size: (160, 90),
            };
            let place = |input, is_film| {
                Layout::compute(input).scrub_popover_rect(0.8, is_film, 160, 90, true)
            };
            let film_input = film((900.0, 560.0), 1.0);
            let song = LayoutInput {
                has_video: false,
                playlist_len: 5,
                playlist_progress: 1.0,
                ..film_input
            };
            let on_film = MediaView {
                has_media: true,
                has_video: true,
                film_below: true,
                scrub: Some(preview),
                there: There {
                    controls: 0.5,
                    preview: Some((place(film_input, true), 0.6)),
                    ..ALL
                },
                ..view(&tokens, &lights)
            };
            let cases = [
                (window((900.0, 560.0), 1.0), base),
                (film_input, on_film),
                (
                    song,
                    MediaView {
                        has_media: true,
                        cover: Some(&cover),
                        audio_artist_album: Some("Mako, Reef"),
                        playlist_titles: &titles,
                        playlist_current: Some(1),
                        hovered: Some(Control::PlaylistRow(2)),
                        focused: Some(Control::PlayPause),
                        scrub: Some(preview),
                        status_banner: Some("Volume 40%"),
                        there: There {
                            controls: 1.0,
                            list: 1.0,
                            preview: Some((place(song, false), 1.0)),
                            message: Some(Layout::compute(song).banner_rect(90.0)),
                        },
                        ..view(&tokens, &lights)
                    },
                ),
            ];
            for (i, (input, view)) in cases.iter().enumerate() {
                let layout = Layout::compute(*input);
                let whole = painted(&mut scene, &layout, view);
                let mut again = whole.clone();
                let bar = layout.hud_capsule;
                let glass = ScreenRect::new(
                    bar.x as i32,
                    bar.y as i32,
                    bar.width as i32,
                    bar.height as i32,
                );
                for part in [glass, ScreenRect::new(37, 8, 311, 190), ScreenRect::new(0, 260, 420, 77)] {
                    // As the window does: a piece of glass it touches is drawn whole.
                    let mut damage = Damage::CLEAN;
                    let ScreenRect { x, y, width, height } = part;
                    damage.mark(RectF::new(x as f32, y as f32, width as f32, height as f32));
                    let parts = damage.take_rects((900, 560), &whole_glass(&layout, view));
                    scene.paint_rects(&mut again, 900, 560, &layout, view, &parts);
                }
                let apart = whole.iter().zip(&again).filter(|(a, b)| a != b).count();
                assert_eq!(apart, 0, "case {i}, dark {dark}");
            }
        }
    }

    #[test]
    fn what_fades_is_between_nothing_and_all_of_it() {
        let (tokens, lights) = (ThemeTokens::new(true), Lights::default());
        let layout = Layout::compute(film((900.0, 560.0), 1.0));
        let mut scene = scene();
        let mut at = |controls: f32| {
            let view = MediaView {
                has_media: true,
                has_video: true,
                film_below: true,
                glass_below: true,
                there: There { controls, ..ALL },
                ..view(&tokens, &lights)
            };
            let play = layout.slab_of(Control::PlayPause).unwrap().rect;
            let dots = painted(&mut scene, &layout, &view);
            dots[play.center_y() as usize * 900 + play.center_x() as usize] >> 24
        };
        let (none, half, all) = (at(0.0), at(0.5), at(1.0));
        assert_eq!(none, 0);
        assert!(half.abs_diff(all / 2) <= 2, "{half} of {all}");
    }

    #[test]
    fn every_control_shows_something_and_is_seen_when_it_is_pressed() {
        let (tokens, lights) = (ThemeTokens::new(true), Lights::default());
        let mut scene = scene();
        let film_input = film((1040.0, 640.0), 1.0);
        for (input, has_video) in
            [(film_input, true), (LayoutInput { has_video: false, playlist_len: 3, ..film_input }, false)]
        {
            let layout = Layout::compute(LayoutInput { playlist_progress: 1.0, ..input });
            let look = |pressed| MediaView {
                has_media: true,
                has_video,
                film_below: has_video,
                glass_below: true,
                there: There { list: 1.0, ..ALL },
                pressed,
                ..view(&tokens, &lights)
            };
            let calm = painted(&mut scene, &layout, &look(None));
            for entry in layout.controls.iter().filter(|entry| {
                entry.enabled
                    && !entry.control.is_slider()
                    && !matches!(entry.control, Control::PlaylistRow(_))
            }) {
                let held = painted(&mut scene, &layout, &look(Some(entry.control)));
                let ScreenRect { x, y, width, height } = ScreenRect::new(
                    entry.rect.x as i32,
                    entry.rect.y as i32,
                    entry.rect.width as i32,
                    entry.rect.height as i32,
                );
                let dots = |of: &[u32]| -> Vec<u32> {
                    let rows = y as usize..(y + height) as usize;
                    rows.flat_map(|y| {
                        let from = y * 1040 + x as usize;
                        of[from..from + width as usize].to_vec()
                    })
                    .collect()
                };
                let (calm, held) = (dots(&calm), dots(&held));
                assert_ne!(calm, held, "{:?}", entry.control);
                // Over a film the window has nothing but the signs: enough of one to be seen.
                let drawn = calm.iter().filter(|&&dot| dot != calm[0]).count();
                assert!(drawn > 8, "{:?} shows nothing", entry.control);
            }
        }
    }
}
