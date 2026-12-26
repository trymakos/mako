//! Draws the store's window: the page under everything, the toolbar over it, the sidebar beside it.

use std::collections::HashMap;

use mako_chrome::{
    ChromeLayout, ChromeRect, ChromeStyle, TrafficLightMetrics, TrafficLightRasterCache, TrafficLightsLayout,
    WindowCapabilities,
};
use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::{mix_argb, with_alpha};
use mako_ui::geom::{RectF, inflate};
use mako_ui::text::{FontFace, TextEngine};
use mako_ui::tokens::ThemeTokens;
use mako_ui::widgets::button::{ButtonMotion, GlassButtonLook};
use mako_ui::widgets::chrome::{Lights, draw_traffic_lights};
use mako_ui::widgets::sidebar::draw_sidebar_material;
use mako_ui::widgets::text_field::{FieldStyle, TextField};
use mako_ui::widgets::toolbar::{draw_toolbar_button, toolbar_ink};
use shell_core::GlassProfile;
use shell_core::i18n::StoreStrings;
use shell_ports::SystemFonts;
use store_core::{AppId, ButtonFace, Shop, Work, tidy_name};

use super::icons::Icons;
use super::page::{Act, Ink, Page, Piece, SIDEBAR, Side, What};
use super::pictures::{Pictures, Want};

pub(super) const TOOLBAR: f32 = 52.0;
/// Rows of the sidebar: where they begin, and how high each is.
const ROWS: (f32, f32) = (106.0, 38.0);
pub(super) const TABS: usize = 8;

/// A place of the window that answers the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Spot {
    Tab(usize),
    Mine,
    Search,
    SearchClear,
    Back,
    Share,
    /// The button of the app whose name is in the toolbar.
    BarButton,
    Piece(usize),
    Turn { shelf: usize, next: bool },
    Thumb,
    Track,
}

/// The window's measures, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Frame {
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    /// A story is open: it has no sidebar.
    pub story: bool,
}

impl Frame {
    fn px(&self, dips: f32) -> f32 {
        (dips * self.scale).round()
    }

    /// A rectangle in DIPs, on whole pixels.
    pub(super) fn rect(&self, at: RectF) -> RectF {
        let (x, y) = (self.px(at.x), self.px(at.y));
        RectF::new(x, y, (self.px(at.right()) - x).max(1.0), (self.px(at.bottom()) - y).max(1.0))
    }

    pub(super) fn sidebar(&self) -> RectF {
        RectF::new(0.0, 0.0, self.px(SIDEBAR), self.height)
    }

    /// Where pages go: under the toolbar too.
    pub(super) fn body(&self) -> RectF {
        let left = if self.story { 0.0 } else { self.px(SIDEBAR) };
        RectF::new(left, 0.0, self.width - left, self.height)
    }

    pub(super) fn row(&self, at: usize) -> RectF {
        self.rect(RectF::new(18.0, ROWS.0 + ROWS.1 * at as f32, 200.0, ROWS.1))
    }

    pub(super) fn mine(&self) -> RectF {
        let bottom = self.height / self.scale;
        self.rect(RectF::new(18.0, bottom - 72.0, 200.0, 56.0))
    }

    pub(super) fn search(&self) -> RectF {
        self.rect(RectF::new(18.0, 60.0, 200.0, 28.0))
    }

    pub(super) fn search_clear(&self) -> RectF {
        self.rect(RectF::new(194.0, 67.0, 14.0, 14.0))
    }

    /// The text's place in the search field, on the line of the rows' names.
    pub(super) fn search_text(&self) -> RectF {
        let field = self.search();
        let left = self.px(56.0) - 4.0;
        RectF::new(left, field.y, self.px(190.0) - left, field.height)
    }

    pub(super) fn back(&self) -> RectF {
        self.rect(RectF::new(if self.story { 96.0 } else { SIDEBAR + 8.0 }, 8.0, 36.0, 36.0))
    }

    pub(super) fn share(&self) -> RectF {
        let right = self.width / self.scale;
        self.rect(RectF::new(right - 44.0, 8.0, 36.0, 36.0))
    }

    /// The toolbar's button of an app, `wide` DIPs of it.
    pub(super) fn bar_button(&self, wide: f32) -> RectF {
        let right = self.width / self.scale;
        self.rect(RectF::new(right - 52.0 - wide, 8.0, wide, 36.0))
    }

    /// Where the scroll bar goes, whether there is something to scroll or not.
    pub(super) fn track(&self, page: &Page) -> RectF {
        RectF::new(self.width - self.px(14.0), self.px(page.track), self.px(11.0), self.height - self.px(page.track + 21.0))
    }

    /// The scroll bar's track and its thumb, when there is more than the window shows.
    pub(super) fn scroll_bar(&self, page: &Page, scroll: f32) -> Option<(RectF, RectF)> {
        let end = self.end(page);
        if end <= 0.5 {
            return None;
        }
        let track = self.track(page);
        let long = (track.height * self.height / (self.height + end)).clamp(self.px(36.0), track.height.max(self.px(36.0))).round();
        let y = track.y + ((track.height - long) * (scroll / end).clamp(0.0, 1.0)).round();
        Some((track, RectF::new(track.x, y, track.width, long)))
    }

    /// How far the page scrolls, in pixels.
    pub(super) fn end(&self, page: &Page) -> f32 {
        (self.px(page.height) - self.height).max(0.0)
    }

    pub(super) fn lights(&self) -> TrafficLightsLayout {
        let sidebar = RectF::new(0.0, 0.0, self.px(SIDEBAR), self.height);
        let chrome = |at: RectF| ChromeRect::new(at.x, at.y, at.width, at.height);
        ChromeLayout::compute(
            self.width,
            self.height,
            self.scale,
            ChromeStyle::SidebarIntegrated {
                sidebar_rect: chrome(sidebar),
                inset_x_dip: 20.0,
                inset_y_dip: 20.0,
                titlebar_rect: chrome(RectF::new(0.0, 0.0, self.width, self.px(TOOLBAR))),
            },
            WindowCapabilities::STANDARD,
            false,
            TrafficLightMetrics::MACOS_STANDARD,
        )
        .traffic_lights
    }

    /// Where a piece is on the window, in pixels.
    pub(super) fn piece(&self, piece: &Piece, scroll: f32, shelves: &[f32]) -> RectF {
        let mut at = self.rect(piece.at);
        at.y -= scroll;
        if let Some(shelf) = piece.shelf {
            at.x -= shelves.get(shelf).map_or(0.0, |dips| self.px(*dips));
        }
        at
    }

    /// The two arrows of a shelf, in the margins beside it.
    pub(super) fn turns(&self, page: &Page, shelf: usize, scroll: f32) -> [RectF; 2] {
        let view = page.shelves[shelf].view;
        let mut at = [RectF::new(view.x - 40.0, view.y, 40.0, view.height), RectF::new(view.right(), view.y, 40.0, view.height)]
            .map(|at| self.rect(at));
        at.iter_mut().for_each(|at| at.y -= scroll);
        at
    }
}

/// What is drawn of the window this time.
pub(super) struct View<'a> {
    pub frame: Frame,
    pub tokens: ThemeTokens,
    pub glass: GlassProfile,
    /// How light it is behind the window, when the sidebar is glass.
    pub backdrop: Option<Option<f32>>,
    pub words: &'static StoreStrings,
    pub focused: bool,
    /// `None`: a page that moves has none.
    pub lights: Option<Lights>,
    /// The row of the sidebar that is chosen; [`TABS`] is "Your Apps".
    pub row: Option<usize>,
    pub updates: usize,
    pub field: &'a TextField,
    pub typing: bool,
    pub page: &'a Page,
    pub scroll: f32,
    pub shelves: &'a [f32],
    pub shop: &'a Shop,
    pub pictures: &'a Pictures,
    pub hovered: Option<Spot>,
    pub pressed: Option<Spot>,
    /// What the keyboard is on.
    pub ring: Option<Spot>,
    /// The shelf under the pointer.
    pub over: Option<usize>,
    pub can_back: bool,
    /// How much of the page's name the toolbar shows, and how much of its own ground.
    pub named: f32,
    /// How far each button that is changing has got from a pill to a ring.
    pub turning: &'a HashMap<AppId, f32>,
    /// Seconds, for what goes round.
    pub clock: f32,
}

/// Draws an app's icon with its square on `at`: the picture has its shadow around it.
/// A picture made for its place, with round corners. What is far from a corner goes there as it is: to
/// work out each of its pixels takes most of the time that a page takes to draw.
fn blit_picture(canvas: &mut Canvas<'_>, picture: &shell_core::IconBitmap, at: RectF, round: f32) {
    let (wide, high) = (picture.width as f32, picture.height as f32);
    // Two sides of a place are each on a whole pixel, which can leave it one wider or narrower.
    if (at.width - wide).abs() > 1.01 || (at.height - high).abs() > 1.01 {
        return canvas.blit_bitmap_rounded(picture, at, round, 1.0);
    }
    let at = RectF::new(at.x.round(), at.y.round(), wide, high);
    // Corners like the Mac's begin to bend well before a circle's would.
    let corner = (round * 2.0).ceil().min((wide / 2.0).floor()).min((high / 2.0).floor());
    let within = canvas.clip;
    let mut part = |x: f32, y: f32, wide: f32, high: f32, bent: bool| {
        let clip = ClipRect::from_rect_f(RectF::new(x, y, wide, high)).intersect(within);
        if wide <= 0.0 || high <= 0.0 || clip.is_empty() {
            return;
        }
        let mut canvas = canvas.with_clip(clip);
        if bent { canvas.blit_bitmap_rounded(picture, at, round, 1.0) } else { canvas.blit_bitmap(picture, at, 1.0) }
    };
    for y in [at.y, at.bottom() - corner] {
        part(at.x, y, corner, corner, true);
        part(at.x + corner, y, wide - 2.0 * corner, corner, false);
        part(at.right() - corner, y, corner, corner, true);
    }
    part(at.x, at.y + corner, wide, high - 2.0 * corner, false);
}

fn blit_around(canvas: &mut Canvas<'_>, icon: &shell_core::IconBitmap, at: RectF, opacity: f32) {
    let (wide, high) = (icon.width as f32, icon.height as f32);
    let x = (at.x + (at.width - wide) / 2.0).round();
    let y = (at.y + (at.height - high) / 2.0).round();
    canvas.blit_bitmap(icon, RectF::new(x, y, wide, high), opacity);
}

pub(super) struct Scene {
    pub text: TextEngine,
    icons: Icons,
    marbles: TrafficLightRasterCache,
}

impl Scene {
    pub(super) fn new(fonts: &SystemFonts) -> Self {
        Self { text: TextEngine::from_system_fonts(fonts), icons: Icons::new(), marbles: TrafficLightRasterCache::default() }
    }

    /// The whole window, or what of it is in `clip`.
    pub(super) fn draw(&mut self, pixels: &mut [u32], clip: ClipRect, view: &View<'_>) {
        let (width, height) = (view.frame.width as usize, view.frame.height as usize);
        let mut root = Canvas::new(pixels, width, height);
        let clip = clip.intersect(ClipRect::from_size(width, height));
        if clip.is_empty() {
            return;
        }
        let mut canvas = root.with_clip(clip);
        self.body(&mut canvas, view);
        self.over(&mut canvas, view);
    }

    /// The page alone.
    pub(super) fn body(&mut self, canvas: &mut Canvas<'_>, view: &View<'_>) {
        let body = view.frame.body();
        if !canvas.is_visible(body) {
            return;
        }
        let mut canvas = canvas.with_clip(ClipRect::from_rect_f(body).intersect(canvas.clip));
        canvas.fill_rect(body, view.tokens.background);
        for piece in &view.page.still {
            let at = view.frame.rect(piece.at);
            self.piece(&mut canvas, view, piece, at, None);
        }
        for (index, piece) in view.page.pieces.iter().enumerate() {
            let at = view.frame.piece(piece, view.scroll, view.shelves);
            // A little more than its place: shadows and rings.
            if at.y > canvas.clip.y1 as f32 + 8.0 || at.bottom() < canvas.clip.y0 as f32 - 8.0 {
                continue;
            }
            match piece.shelf.and_then(|shelf| view.page.shelves.get(shelf)) {
                Some(shelf) => {
                    let mut window = view.frame.rect(shelf.view);
                    window.y -= view.scroll + 8.0;
                    window.height += 16.0;
                    let mut canvas = canvas.with_clip(ClipRect::from_rect_f(window).intersect(canvas.clip));
                    if !canvas.clip.is_empty() {
                        self.piece(&mut canvas, view, piece, at, Some(index));
                    }
                }
                None => self.piece(&mut canvas, view, piece, at, Some(index)),
            }
        }
        self.arrows(&mut canvas, view);
    }

    /// What is over the page: the toolbar, the scroll bar and the sidebar.
    pub(super) fn over(&mut self, canvas: &mut Canvas<'_>, view: &View<'_>) {
        let track = view.frame.track(view.page);
        canvas.fill_rounded_rect(track, track.width / 2.0, with_alpha(view.tokens.primary, 0.045));
        if let Some((_, thumb)) = view.frame.scroll_bar(view.page, view.scroll) {
            let held = view.pressed == Some(Spot::Thumb) || view.hovered == Some(Spot::Thumb);
            // Over the page's own colour, as opaque as the Mac's.
            let strong = if held { 0.68 } else { 0.54 };
            canvas.fill_rounded_rect(thumb, thumb.width / 2.0, mix_argb(view.tokens.background, view.tokens.primary, strong));
        }
        // Its buttons are over the end of the scroll bar.
        self.toolbar(canvas, view);
        if !view.frame.story && canvas.is_visible(view.frame.sidebar()) {
            self.sidebar(canvas, view);
        }
        self.marbles(canvas, view);
    }

    pub(super) fn marbles(&mut self, canvas: &mut Canvas<'_>, view: &View<'_>) {
        if let Some(lights) = &view.lights {
            draw_traffic_lights(canvas, &view.frame.lights(), lights, &view.tokens, &mut self.marbles);
        }
    }

    /// How the text of the search field looks.
    pub(super) fn field_style(tokens: &ThemeTokens, s: f32, focused: bool) -> FieldStyle {
        let strong = if focused { 1.0 } else { 0.5 };
        FieldStyle {
            face: FontFace::Regular,
            size_px: 13.0 * s,
            text: with_alpha(tokens.primary, strong),
            placeholder: with_alpha(tokens.secondary, strong),
            selection: with_alpha(tokens.blue, 0.32),
            caret: tokens.blue,
        }
    }

    fn accent(view: &View<'_>) -> u32 {
        if view.focused { view.tokens.blue } else { mix_argb(view.tokens.blue, view.tokens.background, 0.35) }
    }

    fn ink(view: &View<'_>, ink: Ink) -> u32 {
        match ink {
            Ink::First => view.tokens.primary,
            Ink::Second => view.tokens.secondary,
            Ink::Third => view.tokens.muted,
            Ink::Accent => Self::accent(view),
            Ink::White(much) => with_alpha(0xFF_FFFFFF, much),
        }
    }

    fn icon(&mut self, canvas: &mut Canvas<'_>, name: &str, at: RectF, ink: u32, opacity: f32) {
        if canvas.is_visible(at)
            && let Some(icon) = self.icons.get(name, at.width.round().max(1.0) as u32, ink)
        {
            canvas.blit_bitmap(icon, at, opacity);
        }
    }

    fn piece(&mut self, canvas: &mut Canvas<'_>, view: &View<'_>, piece: &Piece, at: RectF, index: Option<usize>) {
        let s = view.frame.scale;
        let held = index.is_some() && view.pressed == index.map(Spot::Piece) && view.hovered == view.pressed;
        let ring = index.is_some() && view.ring == index.map(Spot::Piece);
        let mut round = 6.0;
        // An icon has its shadow around it.
        let reach = if matches!(piece.what, What::Logo(_)) { (9.0 * s).round() } else { 0.0 };
        if canvas.is_visible(inflate(at, reach)) {
            round = self.what(canvas, view, piece, at, held);
        }
        if ring {
            canvas.focus_ring(at, round * s, with_alpha(view.tokens.blue, 0.75), s);
        }
    }

    /// Draws `text` with its letters `apart` from each other, as a part of their size.
    fn spaced(&mut self, canvas: &mut Canvas<'_>, text: &str, at: RectF, (face, size, apart): (FontFace, f32, f32), ink: u32) {
        let apart = size * apart;
        let text = self.text.ellipsize(text, face, size, at.width - apart * text.chars().count() as f32);
        let ends = self.text.measure_char_offsets(&text, face, size);
        for (index, letter) in text.chars().enumerate() {
            let x = at.x + ends[index] + apart * index as f32;
            // Room past the letter's own for its edge.
            let slot = RectF::new(x, at.y, ends[index + 1] - ends[index] + size, at.height);
            self.text.draw_text_in_rect(canvas, letter.encode_utf8(&mut [0; 4]), slot, face, size, ink);
        }
    }

    /// Draws a piece, and tells how round its corners are, in DIPs.
    fn what(&mut self, canvas: &mut Canvas<'_>, view: &View<'_>, piece: &Piece, at: RectF, held: bool) -> f32 {
        let tokens = &view.tokens;
        let s = view.frame.scale;
        // What leads somewhere goes a little darker under the finger, a word lighter.
        let shade = |canvas: &mut Canvas<'_>, round: f32| {
            if held {
                canvas.fill_rounded_rect(at, round * s, with_alpha(0xFF_000000, if tokens.dark { 0.28 } else { 0.10 }));
            }
        };
        match &piece.what {
            What::Area => {}
            What::Words { lines, face, size, step, ink, side } => {
                let ink = with_alpha(Self::ink(view, *ink), if held && piece.act.is_some() { 0.5 } else { 1.0 });
                let step = step * s;
                for (line, text) in lines.iter().enumerate() {
                    let line = RectF::new(at.x, (at.y + line as f32 * step).round(), at.width, step.round());
                    match side {
                        // The Mac's own letters are closer to each other in a title.
                        Side::Left if *face == FontFace::Medium && *size >= 20.0 => {
                            self.spaced(canvas, text, line, (*face, size * s, -0.024), ink);
                        }
                        Side::Left => self.text.draw_text_in_rect(canvas, text, line, *face, size * s, ink),
                        Side::Middle => self.text.draw_text_centered(canvas, text, line, *face, size * s, ink),
                        Side::Right => self.text.draw_text_right(canvas, text, line, *face, size * s, ink),
                    }
                }
            }
            What::Rule => {
                let thin = s.round().max(1.0);
                let upright = piece.at.height > piece.at.width;
                let line = if upright { RectF::new(at.x, at.y, thin, at.height) } else { RectF::new(at.x, at.y, at.width, thin) };
                canvas.fill_rect(line, tokens.separator);
            }
            What::Card { round } => {
                canvas.fill_rounded_rect(at, round * s, tokens.card);
                if piece.act.is_some() {
                    shade(canvas, *round);
                }
                return *round;
            }
            What::Picture { round, whole, .. } => {
                match Want::of(piece, s).and_then(|want| view.pictures.get(&want)) {
                    Some(Some(picture)) if *whole => {
                        let (w, h) = (picture.width as f32, picture.height as f32);
                        let inside = RectF::new((at.center_x() - w / 2.0).round(), (at.center_y() - h / 2.0).round(), w, h);
                        blit_picture(canvas, picture, inside, round * s);
                    }
                    Some(Some(picture)) => blit_picture(canvas, picture, at, round * s),
                    _ => canvas.fill_rounded_rect(at, round * s, tokens.card),
                }
                shade(canvas, *round);
                return *round;
            }
            What::Logo(app) => {
                let round = piece.at.width * 0.225;
                let known = Want::of(piece, s).and_then(|want| view.pictures.get(&want));
                self.logo(canvas, view, app, at, known);
                return round;
            }
            What::Button { app, wide, end } => {
                self.button(canvas, view, app, at, *wide, *end, held);
                return piece.at.height / 2.0;
            }
            What::Tag { text, face, size, ink } => {
                self.spaced(canvas, text, at, (*face, size * s, 0.028), Self::ink(view, *ink));
            }
            What::Badge(text, colour) => {
                canvas.fill_rounded_rect(at, 3.0 * s, *colour);
                // Yellow is the only one too light for white letters.
                let ink = if colour >> 8 & 0xFF > 0xC0 { 0xFF_1C1C1E } else { 0xFF_FFFFFF };
                self.text.draw_text_centered(canvas, text, at, FontFace::Bold, 14.0 * s, ink);
            }
            What::Filled(label) => {
                let fill = if held { tokens.blue_hover } else { Self::accent(view) };
                canvas.fill_rounded_rect(at, at.height / 2.0, fill);
                let size = if piece.at.height > 32.0 { 17.0 } else { 15.0 };
                self.text.draw_text_centered(canvas, label, at, FontFace::Semibold, size * s, 0xFF_FFFFFF);
                return piece.at.height / 2.0;
            }
            What::Pill { icon, name } => {
                canvas.fill_rounded_rect(at, at.height / 2.0, if held { tokens.control_hover } else { tokens.card });
                let side = (20.0 * s).round();
                let mark = RectF::new(at.x + (11.0 * s).round(), (at.center_y() - side / 2.0).round(), side, side);
                self.icon(canvas, icon, mark, tokens.primary, 1.0);
                let x = mark.right() + (9.0 * s).round();
                let words = RectF::new(x, at.y, at.right() - x, at.height);
                self.text.draw_text_in_rect(canvas, name, words, FontFace::Semibold, 11.5 * s, tokens.primary);
                return piece.at.height / 2.0;
            }
            What::Icon { name, size, ink } => {
                let side = (size * s).round();
                self.icon(canvas, name, RectF::new(at.x, at.y, side, side), Self::ink(view, *ink), 1.0);
            }
            What::Stars { average, size } => self.stars(canvas, view, at, *average, size * s),
            What::Bars(shares) => {
                let step = 8.0 * s;
                for (row, share) in shares.iter().enumerate() {
                    let middle = at.y + row as f32 * step + 4.0 * s;
                    let small = (9.0 * s).round();
                    for star in 0..5 - row {
                        let x = at.x + 48.5 * s - star as f32 * 12.0 * s;
                        let mark = RectF::new(x.round(), (middle - small / 2.0).round(), small, small);
                        self.icon(canvas, "star", mark, tokens.secondary, 1.0);
                    }
                    let left = (at.x + 66.0 * s).round();
                    let bar = RectF::new(left, (middle - 1.5 * s).round(), at.right() - left, (3.0 * s).round());
                    canvas.fill_rounded_rect(bar, bar.height / 2.0, tokens.separator);
                    if *share > 0.0 {
                        let full = RectF::new(bar.x, bar.y, (bar.width * share).max(bar.height), bar.height);
                        canvas.fill_rounded_rect(full, bar.height / 2.0, tokens.secondary);
                    }
                }
            }
        }
        6.0
    }

    fn logo(
        &mut self,
        canvas: &mut Canvas<'_>,
        view: &View<'_>,
        app: &AppId,
        at: RectF,
        picture: Option<Option<&shell_core::IconBitmap>>,
    ) {
        let round = at.width * 0.225;
        match picture {
            Some(Some(icon)) => blit_around(canvas, icon, at, 1.0),
            Some(None) => {
                // Nobody has one: its first letter.
                canvas.fill_rounded_gradient(at, round, view.tokens.control_pressed, view.tokens.control);
                let name = view.shop.app(app).map_or("", |app| tidy_name(&app.name));
                let first: String = name.chars().next().unwrap_or_default().to_uppercase().collect();
                self.text.draw_text_centered(canvas, &first, at, FontFace::Semibold, at.height * 0.5, view.tokens.secondary);
            }
            None => canvas.fill_rounded_rect(at, round, view.tokens.card),
        }
    }

    fn stars(&mut self, canvas: &mut Canvas<'_>, view: &View<'_>, at: RectF, average: f32, side: f32) {
        let side = side.round();
        let step = side + (2.0 * view.frame.scale).round();
        for star in 0..5 {
            let mark = RectF::new(at.x + star as f32 * step, at.y, side, side);
            self.icon(canvas, "hollow", mark, view.tokens.secondary, 1.0);
            let full = (average - star as f32).clamp(0.0, 1.0);
            if full > 0.05 {
                let part = RectF::new(mark.x, mark.y, (side * full).round(), side);
                let mut canvas = canvas.with_clip(ClipRect::from_rect_f(part).intersect(canvas.clip));
                self.icon(&mut canvas, "star", mark, view.tokens.secondary, 1.0);
            }
        }
    }

    /// An app's button: a pill with a word, or the ring it turns into while the app comes.
    #[allow(clippy::too_many_arguments)]
    fn button(&mut self, canvas: &mut Canvas<'_>, view: &View<'_>, app: &AppId, at: RectF, wide: bool, end: bool, held: bool) {
        let tokens = &view.tokens;
        let s = view.frame.scale;
        let face = view.shop.button(app);
        let work = match &face {
            ButtonFace::Busy(work) => Some(*work),
            _ => None,
        };
        let turned = view.turning.get(app).copied().unwrap_or(if work.is_some() { 1.0 } else { 0.0 });
        let turned = turned * turned * (3.0 - 2.0 * turned);
        let accent = Self::accent(view);
        let (ground, ink) = if wide {
            (if held { tokens.blue_hover } else { accent }, 0xFF_FFFFFF)
        } else {
            let pale = if tokens.dark { tokens.knob } else { tokens.card };
            (if held { mix_argb(pale, accent, 0.18) } else { pale }, accent)
        };
        let kept = face == ButtonFace::Kept;
        if turned < 0.98 {
            let width = (at.width + (at.height - at.width) * turned).round();
            let pill = RectF::new(if end { at.right() - width } else { at.x }, at.y, width, at.height);
            let seen = 1.0 - turned * turned;
            if !kept {
                canvas.fill_rounded_rect(pill, pill.height / 2.0, with_alpha(ground, seen));
            }
            let label = super::label(&face, view.words);
            if !label.is_empty() && turned < 0.5 {
                let (face, size) = if wide { (FontFace::Semibold, 15.0) } else { (FontFace::Bold, 13.0) };
                let ink = if kept { tokens.secondary } else { ink };
                let mut canvas = canvas.with_clip(ClipRect::from_rect_f(pill).intersect(canvas.clip));
                self.text.draw_text_centered(&mut canvas, &label, at, face, size * s, with_alpha(ink, 1.0 - turned * 2.0));
            }
        }
        if turned > 0.02 {
            let middle = if end { at.right() - at.height / 2.0 } else { at.x + at.height / 2.0 };
            ring(canvas, (middle, at.center_y()), at.height, work, view, turned, held);
        }
    }

    fn arrows(&mut self, canvas: &mut Canvas<'_>, view: &View<'_>) {
        let Some(shelf) = view.over.filter(|&shelf| view.page.shelves.get(shelf).is_some_and(|shelf| shelf.end() > 0.5)) else {
            return;
        };
        let at = view.shelves.get(shelf).copied().unwrap_or_default();
        let ends = [at <= 0.5, at >= view.page.shelves[shelf].end() - 0.5];
        for ((name, place), ended) in ["prev", "next"].into_iter().zip(view.frame.turns(view.page, shelf, view.scroll)).zip(ends) {
            let side = (44.0 * view.frame.scale).round();
            let mark = RectF::new((place.center_x() - side / 2.0).round(), (place.center_y() - side / 2.0).round(), side, side);
            let held = view.pressed == Some(Spot::Turn { shelf, next: name == "next" });
            let strong = if ended { 0.15 } else if held { 0.5 } else { 1.0 };
            self.icon(canvas, name, mark, Self::accent(view), strong);
        }
    }

    fn toolbar(&mut self, canvas: &mut Canvas<'_>, view: &View<'_>) {
        let frame = &view.frame;
        let s = frame.scale;
        let body = frame.body();
        let bar = RectF::new(body.x, 0.0, body.width, (66.0 * s).round());
        if !canvas.is_visible(bar) {
            return;
        }
        let left = if frame.story { (super::page::story_side(frame.width / s) * s).round() } else { body.x };
        // The page fades under the toolbar once it is scrolled.
        let fade = (view.scroll / (12.0 * s)).clamp(0.0, 1.0);
        if fade > 0.0 {
            for row in 0..bar.height as i32 {
                let t = (row as f32 + 0.5) / bar.height;
                let cover = 1.0 - ((t - 0.45) / 0.55).clamp(0.0, 1.0);
                let cover = cover * cover * (3.0 - 2.0 * cover) * fade;
                // The scroll bar stays clear of it.
                let line = RectF::new(left, row as f32, frame.width - left - 14.0 * s, 1.0);
                canvas.fill_rect(line, with_alpha(view.tokens.background, cover * 0.97));
            }
        }
        if view.named > 0.01 && !view.page.name.is_empty() {
            self.bar_name(canvas, view, left);
        }
        if view.can_back {
            self.round_button(canvas, view, Spot::Back, frame.back(), ("back", 18.0));
        }
        if view.page.app.is_some() {
            self.round_button(canvas, view, Spot::Share, frame.share(), ("share", 22.0));
        }
    }

    fn round_button(&mut self, canvas: &mut Canvas<'_>, view: &View<'_>, spot: Spot, at: RectF, (icon, side): (&str, f32)) {
        let held = view.pressed == Some(spot) && view.hovered == view.pressed;
        let look = GlassButtonLook {
            motion: ButtonMotion { press: if held { 1.0 } else { 0.0 }, ..ButtonMotion::default() },
            focused: view.ring == Some(spot),
            ..GlassButtonLook::default()
        };
        let drawn = draw_toolbar_button(canvas, at, look, view.glass, &view.tokens, view.frame.scale);
        let side = (side * view.frame.scale).round();
        let mark = RectF::new((drawn.center_x() - side / 2.0).round(), (drawn.center_y() - side / 2.0).round(), side, side);
        let ink = with_alpha(toolbar_ink(&view.tokens, true), if view.focused { 1.0 } else { 0.45 });
        self.icon(canvas, icon, mark, ink, 1.0);
    }

    /// How wide the toolbar's button of the page's app is, in DIPs.
    pub(super) fn bar_button_width(&mut self, view: &View<'_>) -> Option<f32> {
        let app = view.page.app.as_ref()?;
        view.shop.app(app)?;
        let label = super::label(&view.shop.button(app), view.words);
        let wide = self.text.measure_width(&label, FontFace::Semibold, 15.0 * view.frame.scale) / view.frame.scale;
        Some((wide + 34.0).max(78.0).ceil())
    }

    /// The page's name in the middle of the toolbar, and its app's icon and button.
    fn bar_name(&mut self, canvas: &mut Canvas<'_>, view: &View<'_>, left: f32) {
        let frame = &view.frame;
        let s = frame.scale;
        let seen = view.named;
        let drop = ((1.0 - seen) * 5.0 * s).round();
        let button = self.bar_button_width(view);
        let ink = with_alpha(view.tokens.primary, seen);
        let long = self.text.measure_width(&view.page.name, FontFace::Semibold, 15.0 * s);
        let icon = if view.page.app.is_some() { 26.0 * s } else { 0.0 };
        let room = frame.width - left - (button.map_or(120.0, |wide| wide * 2.0 + 140.0)) * s;
        let wide = (long + icon + 2.0).min(room.max(60.0 * s));
        let x = ((left + frame.width) / 2.0 - wide / 2.0).round();
        let high = (TOOLBAR * s).round();
        if let Some(app) = &view.page.app {
            let side = (18.0 * s).round();
            let at = RectF::new(x, ((high - side) / 2.0).round() + drop, side, side);
            if let Some(Some(logo)) = view.pictures.get(&Want::Logo(app.clone(), super::pictures::icon_side(18.0 * s))) {
                blit_around(canvas, logo, at, seen);
            }
        }
        let at = RectF::new(x + icon, drop, wide - icon, high);
        self.text.draw_text_in_rect(canvas, &view.page.name, at, FontFace::Semibold, 15.0 * s, ink);
        if let (Some(app), Some(wide)) = (view.page.app.clone(), button)
            && seen > 0.3
        {
            let mut at = frame.bar_button(wide);
            at.y += drop;
            let held = view.pressed == Some(Spot::BarButton) && view.hovered == view.pressed;
            self.button(canvas, view, &app, at, true, true, held);
            if view.ring == Some(Spot::BarButton) {
                canvas.focus_ring(at, at.height / 2.0, with_alpha(view.tokens.blue, 0.75), s);
            }
        }
    }

    fn sidebar(&mut self, canvas: &mut Canvas<'_>, view: &View<'_>) {
        let frame = &view.frame;
        let tokens = &view.tokens;
        let s = frame.scale;
        let column = frame.sidebar();
        let mut canvas = canvas.with_clip(ClipRect::from_rect_f(column).intersect(canvas.clip));
        canvas.clear_rect(column);
        draw_sidebar_material(&mut canvas, column, tokens, view.backdrop, s);
        let strong = if view.focused { 1.0 } else { 0.5 };
        let ink = with_alpha(tokens.primary, strong);
        let chosen = Self::accent(view);
        let ground = with_alpha(tokens.primary, if tokens.dark { 0.09 } else { 0.07 });
        let ring = |canvas: &mut Canvas<'_>, spot: Spot, at: RectF, round: f32| {
            if view.ring == Some(spot) {
                canvas.focus_ring(at, round * s, with_alpha(tokens.blue, 0.75), s);
            }
        };

        // The search.
        let field = frame.search();
        canvas.fill_rounded_rect(field, field.height / 2.0, with_alpha(tokens.primary, if tokens.dark { 0.12 } else { 0.08 }));
        if view.typing {
            canvas.focus_ring(field, field.height / 2.0, with_alpha(tokens.blue, 0.6), s);
        }
        let side = (15.0 * s).round();
        let mark = RectF::new(field.x + (12.0 * s).round(), (field.center_y() - side / 2.0).round(), side, side);
        self.icon(&mut canvas, "search", mark, with_alpha(tokens.secondary, strong), 1.0);
        let style = Self::field_style(tokens, s, view.focused);
        view.field.draw(&mut self.text, &mut canvas, frame.search_text(), &style, view.typing, view.words.search);
        if !view.field.is_empty() {
            let clear = frame.search_clear();
            let held = view.pressed == Some(Spot::SearchClear);
            canvas.fill_rounded_rect(clear, clear.height / 2.0, if held { tokens.primary } else { tokens.secondary });
            let side = (8.0 * s).round();
            let mark = RectF::new((clear.center_x() - side / 2.0).round(), (clear.center_y() - side / 2.0).round(), side, side);
            self.icon(&mut canvas, "close", mark, tokens.background, 1.0);
        }

        for (tab, name) in view.words.tabs.iter().enumerate() {
            let at = frame.row(tab);
            let here = view.row == Some(tab);
            if here {
                canvas.fill_rounded_rect(at, 9.0 * s, ground);
            }
            ring(&mut canvas, Spot::Tab(tab), at, 9.0);
            let ink = if here { chosen } else { ink };
            let side = (21.0 * s).round();
            let mark = RectF::new((37.0 * s - side / 2.0).round(), (at.center_y() - side / 2.0).round(), side, side);
            self.icon(&mut canvas, &format!("tab{tab}"), mark, ink, 1.0);
            let x = (56.0 * s).round();
            let mut room = at.right() - x - 8.0 * s;
            if tab == super::page::UPDATES_TAB && view.updates > 0 {
                let count = view.updates.min(999).to_string();
                let high = (18.0 * s).round();
                let wide = (self.text.measure_width(&count, FontFace::Semibold, 11.0 * s) + 12.0 * s).max(high).round();
                let pill = RectF::new(at.right() - wide - (9.0 * s).round(), (at.center_y() - high / 2.0).round(), wide, high);
                canvas.fill_rounded_rect(pill, high / 2.0, with_alpha(tokens.primary, if tokens.dark { 0.12 } else { 0.08 }));
                self.text.draw_text_centered(&mut canvas, &count, pill, FontFace::Semibold, 11.0 * s, with_alpha(tokens.secondary, strong));
                room -= wide + 8.0 * s;
            }
            let words = RectF::new(x, at.y, room, at.height);
            self.text.draw_text_in_rect(&mut canvas, name, words, FontFace::Regular, 13.0 * s, ink);
        }

        let mine = frame.mine();
        let here = view.row == Some(TABS);
        if here {
            canvas.fill_rounded_rect(mine, 12.0 * s, ground);
        }
        ring(&mut canvas, Spot::Mine, mine, 12.0);
        let side = (36.0 * s).round();
        let round = RectF::new(mine.x + (8.0 * s).round(), (mine.center_y() - side / 2.0).round(), side, side);
        canvas.fill_rounded_rect(round, side / 2.0, with_alpha(tokens.primary, if tokens.dark { 0.14 } else { 0.10 }));
        let small = (21.0 * s).round();
        let mark = RectF::new((round.center_x() - small / 2.0).round(), (round.center_y() - small / 2.0).round(), small, small);
        self.icon(&mut canvas, "person", mark, ink, 1.0);
        let x = round.right() + (8.0 * s).round();
        let words = RectF::new(x, mine.y, mine.right() - x, mine.height);
        self.text.draw_text_in_rect(&mut canvas, view.words.mine, words, FontFace::Semibold, 13.0 * s, if here { chosen } else { ink });
    }

    /// What is at a point of the window.
    pub(super) fn hit(&mut self, view: &View<'_>, x: f32, y: f32) -> Option<Spot> {
        let frame = &view.frame;
        if !frame.story && frame.sidebar().contains(x, y) {
            if !view.field.is_empty() && frame.search_clear().contains(x, y) {
                return Some(Spot::SearchClear);
            }
            if frame.search().contains(x, y) {
                return Some(Spot::Search);
            }
            let row = (0..TABS).find(|&row| frame.row(row).contains(x, y)).map(Spot::Tab);
            return row.or_else(|| frame.mine().contains(x, y).then_some(Spot::Mine));
        }
        if view.can_back && frame.back().contains(x, y) {
            return Some(Spot::Back);
        }
        if view.page.app.is_some() && frame.share().contains(x, y) {
            return Some(Spot::Share);
        }
        if view.named > 0.5
            && let Some(wide) = self.bar_button_width(view)
            && frame.bar_button(wide).contains(x, y)
        {
            return Some(Spot::BarButton);
        }
        if let Some((track, thumb)) = frame.scroll_bar(view.page, view.scroll)
            && x >= track.x - 2.0
        {
            if thumb.y <= y && y < thumb.bottom() {
                return Some(Spot::Thumb);
            }
            if track.y <= y && y < track.bottom() {
                return Some(Spot::Track);
            }
        }
        if let Some(shelf) = view.over.filter(|&shelf| view.page.shelves.get(shelf).is_some_and(|shelf| shelf.end() > 0.5)) {
            let at = frame.turns(view.page, shelf, view.scroll).iter().position(|arrow| arrow.contains(x, y));
            if let Some(at) = at {
                return Some(Spot::Turn { shelf, next: at == 1 });
            }
        }
        if y < TOOLBAR * frame.scale {
            return None;
        }
        view.page.pieces.iter().enumerate().rev().find_map(|(index, piece)| {
            piece.act.as_ref()?;
            let inside = piece.shelf.and_then(|shelf| view.page.shelves.get(shelf)).is_none_or(|shelf| {
                let window = frame.rect(shelf.view);
                window.x <= x && x < window.right()
            });
            let mut at = frame.piece(piece, view.scroll, view.shelves);
            if let Some(Act::Press(app)) = &piece.act {
                // A little easier to hit than it looks; and as wide as it is now.
                if view.shop.work(app).is_some() {
                    let end = matches!(piece.what, What::Button { end: true, .. });
                    at = RectF::new(if end { at.right() - at.height } else { at.x }, at.y, at.height, at.height);
                }
                at = mako_ui::geom::inflate(at, 3.0 * frame.scale);
            }
            (inside && at.contains(x, y)).then_some(Spot::Piece(index))
        })
    }

    /// The shelf at a point, its margins included.
    pub(super) fn shelf_at(frame: &Frame, page: &Page, scroll: f32, x: f32, y: f32) -> Option<usize> {
        if !frame.body().contains(x, y) {
            return None;
        }
        (0..page.shelves.len()).find(|&shelf| {
            let [left, right] = frame.turns(page, shelf, scroll);
            left.y <= y && y < left.bottom() && left.x <= x && x < right.right()
        })
    }
}

/// The ring of an app that comes: how much of it did, and a square to stop it with.
fn ring(canvas: &mut Canvas<'_>, middle: (f32, f32), size: f32, work: Option<Work>, view: &View<'_>, seen: f32, held: bool) {
    use std::f32::consts::TAU;
    let s = view.frame.scale;
    let thick = 2.4 * s;
    let radius = size / 2.0 - thick / 2.0 - 0.5 * s;
    let bounds = RectF::new(middle.0 - size / 2.0, middle.1 - size / 2.0, size, size);
    let accent = Scene::accent(view);
    let away = |x: f32, y: f32| ((x - middle.0).hypot(y - middle.1) - radius).abs() - thick / 2.0;
    canvas.fill_sdf(bounds, with_alpha(view.tokens.separator, seen), away);
    let (from, share) = match work {
        Some(Work::Coming(done)) => (0.0, done.clamp(0.02, 1.0)),
        // Nothing to measure by: a piece that goes round.
        Some(_) => (view.clock.rem_euclid(1.0), 0.28),
        None => (0.0, 1.0),
    };
    let ends = [from, from + share].map(|at| {
        let angle = at * TAU;
        (middle.0 + radius * angle.sin(), middle.1 - radius * angle.cos())
    });
    canvas.fill_sdf(bounds, with_alpha(accent, seen), |x, y| {
        let at = ((x - middle.0).atan2(middle.1 - y) / TAU - from).rem_euclid(1.0);
        let along = away(x, y);
        if share >= 1.0 || at <= share {
            along
        } else {
            // Round ends.
            ends.iter().map(|end| (x - end.0).hypot(y - end.1) - thick / 2.0).fold(f32::MAX, f32::min)
        }
    });
    if matches!(work, Some(Work::Coming(_) | Work::Waiting)) {
        let side = (size * 0.27).round();
        let stop = RectF::new((middle.0 - side / 2.0).round(), (middle.1 - side / 2.0).round(), side, side);
        canvas.fill_rounded_rect(stop, 1.5 * s, with_alpha(accent, if held { seen * 0.5 } else { seen }));
    }
}

#[cfg(test)]
mod tests {
    use shell_core::IconBitmap;

    use super::*;

    #[test]
    fn a_picture_is_the_same_as_when_each_of_its_pixels_is_worked_out() {
        let (wide, high) = (90_usize, 70_usize);
        let one = |at: usize| 0xFF00_0000 | (at as u32).wrapping_mul(0x9E37_79B1) >> 8;
        let picture = IconBitmap::new(wide as u32, high as u32, (0..wide * high).map(one).collect());
        for round in [0.0, 5.0, 12.0, 35.0] {
            let at = RectF::new(7.0, 4.0, wide as f32, high as f32);
            let mut drawn = [vec![0xFF20_2020_u32; 110 * 80], vec![0xFF20_2020_u32; 110 * 80]];
            let [quick, slow] = &mut drawn;
            blit_picture(&mut Canvas::new(quick, 110, 80), &picture, at, round);
            Canvas::new(slow, 110, 80).blit_bitmap_rounded(&picture, at, round, 1.0);
            assert_eq!(drawn[0], drawn[1], "corners of {round}");
        }
    }
}
