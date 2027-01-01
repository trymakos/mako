//! What the tab overview is drawn with: a tab's tile, the one for a new tab, and the row at the top
//! with the search field. Each is a picture of its own, drawn once and then only moved.

use std::collections::HashMap;

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::with_alpha;
use mako_ui::cupertino as cup;
use mako_ui::geom::{RectF, inflate};
use mako_ui::icons::{ToolbarIconKind, blit_toolbar_icon};
use mako_ui::text::FontFace;
use mako_ui::tokens::{ThemeTokens as Palette, Typography};
use mako_ui::widgets::text_field::{FieldStyle, SearchFieldLook, TextField};
use shell_core::IconBitmap;
use shell_core::sonari::{OwnPage, own_page};

use super::marks;
use super::overview_layout::{self as layout, BAR, CORNER, HEADER};
use super::scene::Scene;

/// The site's icon in its room, and that room.
const ICON: (f32, f32) = (16.0, 18.0);
/// From that room to the title.
const TITLE_FROM: f32 = 2.0;
const TITLE: f32 = 11.0;
/// Neither goes nearer to an end of the tile than this: what closes it is there, and its speaker.
const ENDS: f32 = 33.0;
const CROSS: f32 = 10.0;
const SPEAKER: f32 = 11.0;
/// A tile's shadow, as Safari's: how dark, how soft (the blur's deviation), and how far down.
const SHADOW: (f32, f32, f32) = (0.21, 9.0, 7.0);
/// As far from it as that is seen.
const REACH: f32 = 22.0;
/// The plus of the tile for a new tab, for its width, and how thick it is for that.
const PLUS: (f32, f32) = (0.132, 0.1);
/// What is round the tile that the arrows are on.
const RING: f32 = 3.0;
/// The line under the row at the top, once the tiles go under it.
const LINE: f32 = 0.07;

/// Whether the mouse is on something, and whether it is pressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Touch {
    pub over: bool,
    pub down: bool,
}

impl Touch {
    /// How much light it gives.
    fn light(self) -> f32 {
        match (self.over, self.down) {
            (true, true) => 0.18,
            (true, false) => 0.10,
            _ => 0.0,
        }
    }
}

/// What a tab's tile says.
#[derive(Clone, Copy, Debug)]
pub(super) struct Tile<'a> {
    pub title: &'a str,
    pub url: &'a str,
    /// Its page's icon, and the picture of its page.
    pub icon: Option<&'a IconBitmap>,
    pub picture: Option<&'a IconBitmap>,
    /// What closes it, when it can be closed here.
    pub close: Option<Touch>,
    /// Its speaker, when it is heard or was hushed (`true`).
    pub sound: Option<(bool, Touch)>,
    pub close_at_end: bool,
    /// The arrows are on it.
    pub ring: bool,
}

/// A picture, and where what it is of begins in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Drawn {
    pub size: (usize, usize),
    pub from: (f32, f32),
    pub pixels: Vec<u32>,
}

/// The colours of a tile's header and of the tile for a new tab, over `palette`'s page.
fn grounds(palette: &Palette) -> (u32, u32) {
    if palette.dark { (0xFF_1D1D1D, 0x23_FFFFFF) } else { (0xFF_FFFFFF, 0x17_000000) }
}

/// What stands for one of Sonari's own pages, as in the tabs' row.
fn sign_of(page: OwnPage) -> char {
    match page {
        OwnPage::NewTab | OwnPage::Favorites(_) => marks::STAR,
        OwnPage::Settings(_) => cup::GEAR_ALT,
        OwnPage::Downloads => cup::ARROW_DOWN_CIRCLE,
        OwnPage::History => cup::CLOCK,
    }
}

/// What a tile is drawn in: itself, and the room its shadow takes around it.
fn room(tile: RectF, s: f32) -> (RectF, (usize, usize)) {
    let (side, down) = ((REACH * s).ceil(), ((REACH + SHADOW.2) * s).ceil());
    let size = ((tile.width + side * 2.0) as usize, (tile.height + side + down) as usize);
    (RectF::new(side, side, tile.width, tile.height), size)
}

/// The shadow of `tile` on `pixels`, `width` across, with nothing on them yet.
fn shadow(pixels: &mut [u32], width: usize, tile: RectF, s: f32) {
    let (round, soft) = (CORNER * s, 1.7 / (SHADOW.1 * s));
    let (x, y) = (tile.center_x(), tile.center_y() + SHADOW.2 * s);
    let (half_w, half_h) = (tile.width * 0.5 - round, tile.height * 0.5 - round);
    for (row, line) in pixels.chunks_exact_mut(width).enumerate() {
        let cy = row as f32 + 0.5;
        // Under the tile nothing of it is seen, but for the corners.
        let hides = cy > tile.y + round && cy < tile.bottom() - round;
        for (column, pixel) in line.iter_mut().enumerate() {
            let cx = column as f32 + 0.5;
            if hides && cx > tile.x + 2.0 && cx < tile.right() - 2.0 {
                continue;
            }
            let (dx, dy) = ((cx - x).abs() - half_w, (cy - y).abs() - half_h);
            let out = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - round;
            // What a Gaussian blur leaves that far from an edge, within a hundredth.
            let left = 1.0 / (1.0 + (soft * out).exp());
            *pixel = ((SHADOW.0 * left * 255.0) as u32) << 24;
        }
    }
}

impl Scene {
    /// Draws a tab's tile as large as `tile`.
    pub(super) fn overview_tile(&mut self, tile: RectF, look: &Tile<'_>, icons: &HashMap<String, IconBitmap>, palette: &Palette, s: f32) -> Drawn {
        let (at, size) = room(tile, s);
        let radius = CORNER * s;
        let mut body = vec![0u32; size.0 * size.1];
        {
            let mut canvas = Canvas::new(&mut body, size.0, size.1);
            canvas.fill_rect(at, grounds(palette).0);
            if let Some(picture) = look.picture {
                let hole = layout::picture(at, s);
                // All of its width and the top of it, or the middle of its width when it is too low.
                let k = (hole.width / picture.width.max(1) as f32).max(hole.height / picture.height.max(1) as f32);
                let (w, h) = (picture.width as f32 * k, picture.height as f32 * k);
                // One that was taken for this tile goes in as it is.
                let (w, h) = if (w - picture.width as f32).abs() < 1.5 { (picture.width as f32, picture.height as f32) } else { (w, h) };
                let mut inside = canvas.with_clip(ClipRect::from_rect_f(hole));
                inside.blit_bitmap(picture, RectF::new((hole.center_x() - w * 0.5).round(), hole.y, w, h), 1.0);
            }
            self.overview_header(&mut canvas, at, look, icons, palette, s);
            canvas.round_corners(at, radius, 0);
        }
        let mut pixels = vec![0u32; size.0 * size.1];
        shadow(&mut pixels, size.0, at, s);
        let mut canvas = Canvas::new(&mut pixels, size.0, size.1);
        if look.ring {
            canvas.fill_rounded_rect(inflate(at, RING * s), radius + RING * s, palette.blue);
        }
        canvas.blit_bitmap(&IconBitmap::new(size.0 as u32, size.1 as u32, body), RectF::new(0.0, 0.0, size.0 as f32, size.1 as f32), 1.0);
        Drawn { size, from: (at.x, at.y), pixels }
    }

    fn overview_header(&mut self, canvas: &mut Canvas<'_>, tile: RectF, look: &Tile<'_>, icons: &HashMap<String, IconBitmap>, palette: &Palette, s: f32) {
        let header = RectF::new(tile.x, tile.y, tile.width, (HEADER * s).round());
        let size = (TITLE * s).round();
        let (icon, icon_room) = ((ICON.0 * s).round(), (ICON.1 * s).round());
        let most = (tile.width - ENDS * 2.0 * s - icon_room - TITLE_FROM * s).max(0.0);
        let wide = self.text.measure_width(look.title, FontFace::Regular, size).ceil().min(most);
        // The icon and the title are in the middle as one.
        let from = (tile.center_x() - (icon_room + TITLE_FROM * s + wide) * 0.5).round();
        let middle = header.center_y();
        let at = RectF::new(from + ((icon_room - icon) * 0.5).round(), (middle - icon * 0.5).round(), icon, icon);
        match (look.icon, own_page(look.url)) {
            // As it is, with nothing under it, as in the tabs' row.
            (Some(icon), _) => canvas.blit_bitmap(icon, at, 1.0),
            (None, Some(page)) => self.sign(canvas, sign_of(page), icon, at.center_x(), at.center_y(), with_alpha(palette.primary, 0.85)),
            (None, None) => self.draw_site_icon(canvas, at, look.url, look.title, icons, palette),
        }
        // A little more room than it takes, or its last letter would be thought not to fit.
        let words = RectF::new(from + icon_room + TITLE_FROM * s, header.y, wide + 2.0 * s, header.height);
        self.text.draw_text_in_rect(canvas, look.title, words, FontFace::Regular, size, with_alpha(palette.primary, 0.82));
        if let Some(touch) = look.close {
            self.overview_sign(canvas, layout::close(tile, look.close_at_end, s), (cup::XMARK, CROSS), touch, palette, s);
        }
        if let Some((hushed, touch)) = look.sound {
            let glyph = if hushed { cup::SPEAKER_SLASH_FILL } else { cup::SPEAKER_2_FILL };
            self.overview_sign(canvas, layout::speaker(tile, look.close_at_end, s), (glyph, SPEAKER), touch, palette, s);
        }
    }

    /// A small sign of a tile's header, lit under the mouse.
    fn overview_sign(&mut self, canvas: &mut Canvas<'_>, at: RectF, (glyph, size): (char, f32), touch: Touch, palette: &Palette, s: f32) {
        let light = touch.light();
        if light > 0.0 {
            canvas.fill_circle(at.center_x(), at.center_y(), at.height * 0.5, with_alpha(palette.primary, light));
        }
        let ink = if touch.over { palette.primary } else { palette.secondary };
        self.fitted.draw(canvas, glyph, size, at.center_x(), at.center_y(), ink, s);
    }

    /// Draws the tile for a new tab.
    pub(super) fn overview_new_tile(&mut self, tile: RectF, touch: Touch, ring: bool, palette: &Palette, s: f32) -> Drawn {
        let (at, size) = room(tile, s);
        let mut pixels = vec![0u32; size.0 * size.1];
        let mut canvas = Canvas::new(&mut pixels, size.0, size.1);
        let (radius, ground) = (CORNER * s, grounds(palette).1);
        if ring {
            canvas.fill_rounded_rect(inflate(at, RING * s), radius + RING * s, palette.blue);
            canvas.clear_rounded_rect(at, radius);
        }
        canvas.fill_rounded_rect(at, radius, ground);
        if touch.over {
            canvas.fill_rounded_rect(at, radius, with_alpha(palette.primary, touch.light() * 0.4));
        }
        let arm = (at.width * PLUS.0).round().max(8.0);
        // Both strokes are as thick, and stand on whole pixels.
        let thick = (arm * PLUS.1).round().max(1.0);
        let arm = arm + (arm - thick) % 2.0;
        let (x, y) = ((at.center_x() - arm * 0.5).round(), (at.center_y() - arm * 0.5).round());
        let off = ((arm - thick) * 0.5).round();
        let ink = if palette.dark { 0xFF_A0A0A0 } else { 0xFF_5A5A5A };
        canvas.fill_rounded_rect(RectF::new(x, y + off, arm, thick), thick * 0.5, ink);
        canvas.fill_rounded_rect(RectF::new(x + off, y, thick, arm), thick * 0.5, ink);
        Drawn { size, from: (at.x, at.y), pixels }
    }

    /// Draws the row at the top of `area`, on nothing: the search field at `field` and, when the
    /// tiles go `under` it, the line they go under.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn overview_bar(&mut self, canvas: &mut Canvas<'_>, area: RectF, field: RectF, search: &TextField, hint: &str, look: SearchFieldLook, under: bool, palette: &Palette, s: f32) {
        let radius = field.height * 0.5;
        let (fill, edge) = if palette.dark { (0xFF_181818, 0xFF_303031) } else { (0xFF_F7F7F7, 0xFF_AFAFAF) };
        let line = s.floor().max(1.0);
        canvas.fill_rounded_rect(field, radius, edge);
        let inner = RectF::new(field.x + line, field.y + line, field.width - line * 2.0, field.height - line * 2.0);
        canvas.fill_rounded_rect(inner, radius - line, fill);
        let (ink, cy) = (with_alpha(palette.primary, 0.52), field.center_y());
        blit_toolbar_icon(canvas, &mut self.icons, ToolbarIconKind::Search, (16.0 * s).round() as u32, field.x + 13.6 * s, cy, ink);
        let (clear, has) = (field.right() - 12.5 * s, !search.is_empty());
        // The field keeps some room before its words, and its caret is a little lower than it.
        let (x, off) = (field.x + (20.0 * s).round(), (3.0 * s).round());
        let end = if has { clear - 5.0 * s } else { field.right() - 6.0 * s };
        let room = RectF::new(x, field.y + off, end - x, field.height - off * 2.0);
        let style = FieldStyle {
            face: FontFace::Regular,
            size_px: (Typography::BODY * s).round(),
            text: with_alpha(palette.primary, 0.85),
            placeholder: with_alpha(palette.primary, 0.55),
            selection: with_alpha(palette.blue, 0.32),
            caret: palette.blue,
        };
        search.draw(&mut self.text, canvas, room, &style, look.focused, hint);
        if has {
            let ink = if look.clear_pressed { 0.85 } else if look.clear_hovered { 0.70 } else { 0.60 };
            canvas.fill_circle(clear, cy, 6.5 * s, with_alpha(palette.primary, ink));
            blit_toolbar_icon(canvas, &mut self.icons, ToolbarIconKind::CloseSmall, (6.0 * s).round() as u32, clear, cy, fill);
        }
        if under {
            let y = area.y + (BAR * s).round() - line;
            canvas.fill_rect(RectF::new(area.x, y, area.width, line), with_alpha(palette.primary, LINE));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Half of it at its own edge, most of it right under the tile, and nothing where it is cut off.
    #[test]
    fn the_shadow_has_no_gap_under_the_tile_and_no_edge_of_its_own() {
        for s in [1.0, 1.5, 2.0] {
            let (tile, size) = room(RectF::new(0.0, 0.0, 200.0 * s, 150.0 * s), s);
            let mut pixels = vec![0u32; size.0 * size.1];
            shadow(&mut pixels, size.0, tile, s);
            let at = |x: f32, y: f32| pixels[y as usize * size.0 + x as usize] >> 24;
            let (x, foot) = (tile.center_x(), tile.bottom());
            assert!((40..=43).contains(&at(x, foot)), "{}", at(x, foot));
            assert!((25..=27).contains(&at(x, foot + SHADOW.2 * s)), "{}", at(x, foot + SHADOW.2 * s));
            assert!((0..(REACH * s) as usize).all(|n| at(x, foot + n as f32) >= at(x, foot + n as f32 + 1.0)), "it grows again below");
            assert!(at(x, tile.y - 1.0) < at(tile.x - 1.0, tile.center_y()));
            let (w, h) = (size.0 as f32 - 1.0, size.1 as f32 - 1.0);
            assert!([at(x, 0.0), at(x, h), at(0.0, tile.center_y()), at(w, tile.center_y())].iter().all(|a| *a <= 1));
        }
    }
}
