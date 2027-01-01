//! The toolbar's Liquid Glass, as Safari's toolbar draws it on macOS 27: what is behind, blurred
//! and tinted, a light line along the top and the bottom, and — in dark — a darker edge on the
//! flanks of the end caps, the backdrop darkened by a share of its own luma, inside the silhouette
//! (a 36-DIP disk stays 36 DIP). The sizes are the Finder's (`ToolbarMetrics`).
//!
//! Default dark material (Safari 27.2, the real-Mac 4K frames, state A "Light auto-dark"): a
//! translucent white veil over the backdrop, `fill = bg + 0.16·(255−bg)` per channel, with the
//! crown/foot light proportional to the fill (`+0.29·(255−fill)` crown peak, `+0.35` foot) and a
//! dark end-cap edge from the backdrop. The former WSM RT=1 charcoal capsule (~25 fill, a 1-DIP
//! line at 66) is the explicit legacy state (`material::tint_rt1`, `for_band_rt1`). Light keeps
//! Safari's white glass; over a coloured band the band is milky (93% white, `scene.rs`) and the
//! capsule nearly white.

use std::collections::HashMap;

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::{blend_premul_over, straight_to_premul, with_alpha};
use mako_ui::geom::RectF;
use mako_ui::sdf::{apple_pill_coverage, apple_pill_dist, apple_pill_eligible, apple_pill_sdf, apple_pill_span, ovalize_gradient, rounded_rect_sdf};
use mako_ui::tokens::ThemeTokens;
use shell_core::GlassProfile;
use tidal_glass::math::Vec2;

use super::material::CapsuleKind;

/// What is behind the glass, blurred twice, `cols` by `rows` cells of it over an area of the window
/// in pixels (`under_bar.rs` has it for the page that goes under the toolbar):
/// - `blur10`: `r ≈ 10 DIP` (Apple `blur.radius = 10.0`), primary refraction & 7-tap chromatic
///   aberration source.
/// - `blur16`: `r ≈ 16 DIP` (Apple `blurFill.blurRadius = 16.0`), `blurFill` & `edgeBleed` source.
#[derive(Clone, Debug, Default)]
pub(super) struct UnderBackdrop {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub cols: usize,
    pub rows: usize,
    pub blur10: Vec<u32>,
    pub blur16: Vec<u32>,
}

impl UnderBackdrop {
    #[inline]
    fn sample_grid(grid: &[u32], cols: usize, rows: usize, fx: f32, fy: f32) -> [f32; 3] {
        let u = fx.clamp(0.0, (cols - 1) as f32);
        let v = fy.clamp(0.0, (rows - 1) as f32);
        let x0 = u as usize;
        let y0 = v as usize;
        let x1 = (x0 + 1).min(cols - 1);
        let y1 = (y0 + 1).min(rows - 1);
        let tx = u - x0 as f32;
        let ty = v - y0 as f32;
        let w00 = (1.0 - tx) * (1.0 - ty);
        let w10 = tx * (1.0 - ty);
        let w01 = (1.0 - tx) * ty;
        let w11 = tx * ty;
        let r0 = y0 * cols;
        let r1 = y1 * cols;
        let (p00, p10, p01, p11) = (grid[r0 + x0], grid[r0 + x1], grid[r1 + x0], grid[r1 + x1]);
        [
            ((p00 >> 16) & 0xFF) as f32 * w00
                + ((p10 >> 16) & 0xFF) as f32 * w10
                + ((p01 >> 16) & 0xFF) as f32 * w01
                + ((p11 >> 16) & 0xFF) as f32 * w11,
            ((p00 >> 8) & 0xFF) as f32 * w00
                + ((p10 >> 8) & 0xFF) as f32 * w10
                + ((p01 >> 8) & 0xFF) as f32 * w01
                + ((p11 >> 8) & 0xFF) as f32 * w11,
            (p00 & 0xFF) as f32 * w00
                + (p10 & 0xFF) as f32 * w10
                + (p01 & 0xFF) as f32 * w01
                + (p11 & 0xFF) as f32 * w11,
        ]
    }

    #[inline]
    fn sample_both_uv(&self, fx: f32, fy: f32) -> ([f32; 3], [f32; 3]) {
        let cols = self.cols;
        let rows = self.rows;
        let u = fx.clamp(0.0, (cols - 1) as f32);
        let v = fy.clamp(0.0, (rows - 1) as f32);
        let x0 = u as usize;
        let y0 = v as usize;
        let x1 = (x0 + 1).min(cols - 1);
        let y1 = (y0 + 1).min(rows - 1);
        let tx = u - x0 as f32;
        let ty = v - y0 as f32;
        let w00 = (1.0 - tx) * (1.0 - ty);
        let w10 = tx * (1.0 - ty);
        let w01 = (1.0 - tx) * ty;
        let w11 = tx * ty;
        let r0 = y0 * cols;
        let r1 = y1 * cols;
        let blend = |grid: &[u32]| {
            let (p00, p10, p01, p11) = (grid[r0 + x0], grid[r0 + x1], grid[r1 + x0], grid[r1 + x1]);
            [
                ((p00 >> 16) & 0xFF) as f32 * w00
                    + ((p10 >> 16) & 0xFF) as f32 * w10
                    + ((p01 >> 16) & 0xFF) as f32 * w01
                    + ((p11 >> 16) & 0xFF) as f32 * w11,
                ((p00 >> 8) & 0xFF) as f32 * w00
                    + ((p10 >> 8) & 0xFF) as f32 * w10
                    + ((p01 >> 8) & 0xFF) as f32 * w01
                    + ((p11 >> 8) & 0xFF) as f32 * w11,
                (p00 & 0xFF) as f32 * w00
                    + (p10 & 0xFF) as f32 * w10
                    + (p01 & 0xFF) as f32 * w01
                    + (p11 & 0xFF) as f32 * w11,
            ]
        };
        (blend(&self.blur10), blend(&self.blur16))
    }
}

/// An item's height and a lone button's width, in DIPs.
pub(super) const ITEM: f32 = 36.0;
/// Back and Forward share Safari's 75-DIP capsule (live Safari 27.2: 75×36; the 4K still's
/// 72.3 is an older capture). Two 36-DIP cells sit inside it with a 1-DIP margin each side.
pub(super) const NAV_W: f32 = 75.0;
/// Whether `rect` is one of Safari's round buttons: sidebar, Home, Tab Groups' own arrow, pinned
/// tabs and hover wells. Their sides are equal, so the right shape is a true disc, not the
/// chubbier rounded square the pill curvature would give them.
pub(super) fn is_disk(rect: RectF) -> bool {
    let short = rect.width.min(rect.height).max(1.0);
    rect.width.max(rect.height) <= short * 1.1
}

/// The fallback curvature for narrow pills and non-toolbar controls: round buttons are true
/// circles (half their side), while other rectangles use the continuous corner at 0.94 of the
/// half-side. Safari toolbar capsules wider than `1.52866 × height` use [`apple_pill_sdf`].
pub(super) fn squircle_radius(rect: RectF) -> f32 {
    let short = rect.width.min(rect.height).max(1.0);
    if is_disk(rect) { short * 0.5 } else { short * 0.47 }
}
/// Between two groups.
pub(super) const GAP: f32 = 9.0;
/// From the last item to the window's edge (Safari's live light toolbar leaves 5 DIP).
pub(super) const EDGE: f32 = 5.0;
/// The line between neighbouring cells (balanced inside a 36-DIP capsule, matching Safari 4K).
const DIVIDER: f32 = 18.5;
/// The room round the light under a button, in its cell of 36: Safari's is 30 by 28.
const WELL_X: f32 = 3.0;
const WELL_Y: f32 = 4.0;
/// How much light that is under the pointer and while the button is held, in levels of 255. They are
/// macOS 27's `quinary` and `quaternary` over glass, where a colour is not painted over what is
/// there: it is added to it in dark (0.0784 and 0.1373) and taken from it in light (0.949, 0.902).
const LIT_DARK: (f32, f32) = (20.0, 35.0);
const LIT_LIGHT: (f32, f32) = (-13.0, -25.0);
/// Reach of Apple's two-layer floating glass shadow (`ringShadow`: dy=8, stroke=4, blur=5 +
/// `shadow`: dy=8, r=4), in DIPs.
const SHADOW_REACH: f32 = 17.0;

/// The colours of the toolbar's glass.
#[derive(Clone, Copy)]
struct Look {
    dark: bool,
    tint: u32,
    /// The backdrop band under the capsule, for Apple's `darkSpecular` bevel and face luminance.
    flank: Option<u32>,
    divider: u32,
    /// The width of the light lines and the dark hairline, in DIPs (1.0 is the measured material).
    border: f32,
}

impl Look {
    fn of(dark: bool) -> Self {
        let neutral = super::material::Chrome::neutral(dark, super::material::tune());
        if dark {
            let tune = super::material::tune();
            Self {
                dark: true,
                tint: neutral.capsule_tint,
                flank: None,
                divider: neutral.divider,
                border: tune.border(),
            }
        } else {
            Self {
                dark: false,
                tint: neutral.capsule_tint,
                flank: None,
                // Ultra-soft diffuse downward floating shadow calibrated to Safari 4K f40 (`-2`:
                // `#FAFAFA` 250 -> 248, `#E7E8ED` 231 -> 229, `#FFFFFF` 255 -> 253) — never a heavy
                // concentrated dark bar beneath the pill.
                divider: neutral.divider,
                border: 1.0,
            }
        }
    }

    fn for_band(dark: bool, band: u32, kind: CapsuleKind) -> Self {
        let mut look = Self::of(dark);
        let chrome = super::material::Chrome::for_band(band, dark, super::material::tune());
        look.tint = match kind {
            CapsuleKind::Glass => chrome.capsule_tint,
            CapsuleKind::Trailing => chrome.trailing_tint,
        };
        look.divider = chrome.divider;
        look
    }
}

/// How strong a toolbar symbol is. Safari has two: the sidebar's, Back, Forward and New Tab are not
/// as strong as the others in light, and a little stronger in dark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Weight {
    /// Share, the tab overview, the downloads, Home: a little of the glass comes through.
    Full,
    /// Back, Forward, the new tab and the sidebar's: all of it, in macOS 27.
    Strong,
}

/// The ink of a toolbar symbol, which lets a little of the glass through: Safari's own for a button
/// that is `enabled` or not, in a window that is in `front` or behind.
pub(super) fn ink(dark: bool, weight: Weight, enabled: bool, front: bool) -> u32 {
    let much = match (dark, front, enabled) {
        (false, true, true) if weight == Weight::Full => 0.843,
        (false, true, true) => 1.0,
        (false, true, false) => 0.28,
        (false, false, true) => 0.26,
        (false, false, false) => 0.10,
        (true, true, true) if weight == Weight::Full => 0.877,
        (true, true, true) => 1.0,
        (true, true, false) => 0.27,
        (true, false, true) if weight == Weight::Full => 0.26,
        (true, false, true) => 0.32,
        (true, false, false) => 0.19,
    };
    with_alpha(if dark { 0xFF_FFFFFF } else { 0xFF_000000 }, much)
}

/// The ink of the symbols in the address field, Safari's own too. They stay as they are while the
/// window is behind.
pub(super) fn field_ink(dark: bool) -> u32 {
    if dark { with_alpha(0xFF_FFFFFF, 0.865) } else { with_alpha(0xFF_000000, 0.49) }
}

/// The ink of an address at rest and of the words of the sidebar: Safari's are pure white in dark.
pub(super) fn word_ink(palette: &ThemeTokens) -> u32 {
    if palette.dark { 0xFF_FFFFFF } else { palette.primary }
}

/// How much of that has what the field is waiting for, and the sign before it: half, at rest and as it
/// is typed in, in light and in dark.
pub(super) const HINT: f32 = 0.5;

/// The ink of the small chevron at the end of a line of the sidebar.
pub(super) fn side_ink(dark: bool) -> u32 {
    with_alpha(if dark { 0xFF_FFFFFF } else { 0xFF_000000 }, 0.53)
}

/// The glass of a toolbar item over `rect`, with the squircle corner radius.
#[cfg(test)]
pub(super) fn draw(canvas: &mut Canvas<'_>, rect: RectF, radius: f32, glass: GlassProfile, dark: bool, s: f32) {
    draw_kind(canvas, rect, radius, glass, dark, s, None, CapsuleKind::Glass, None);
}

/// The same glass, tinted from the band colour `band` that lies under it (the toolbar's shown
/// colour, after the fade): a coloured band gives Safari 27.2's dark, page-hued capsule, and
/// `CapsuleKind::Trailing` gives the trailing actions capsule its deeper glass; a neutral band
/// renders exactly as [`draw`]. Geometry, blur, the rim's AA and the hairline are untouched.
#[allow(dead_code, clippy::too_many_arguments)]
pub(super) fn draw_over(
    canvas: &mut Canvas<'_>,
    rect: RectF,
    radius: f32,
    glass: GlassProfile,
    dark: bool,
    s: f32,
    band: u32,
    kind: CapsuleKind,
) {
    draw_kind(canvas, rect, radius, glass, dark, s, Some(band), kind, None);
}

#[allow(clippy::too_many_arguments)]
fn draw_kind(
    canvas: &mut Canvas<'_>,
    rect: RectF,
    radius: f32,
    _glass: GlassProfile,
    dark: bool,
    s: f32,
    band: Option<u32>,
    kind: CapsuleKind,
    under: Option<&UnderBackdrop>,
) {
    let backdrop = band.unwrap_or_else(|| sample_backdrop(canvas, rect, s));
    let mut look = Look::for_band(dark, backdrop, kind);
    look.flank = Some(backdrop);
    let local_owned;
    let optical = match under.filter(|ub| ub.cols > 0 && ub.rows > 0 && rect.right() > ub.x) {
        Some(ub) => Some(ub),
        None if uniform_canvas_colour(canvas, rect).is_none() => {
            local_owned = local_backdrop_from_canvas(canvas, rect, s);
            Some(&local_owned)
        }
        None => None,
    };
    draw_apple_body(canvas, rect, radius, dark, s, band, optical);
    if !dark {
        shade_below(canvas, rect, radius, backdrop, s);
    }
    edges(canvas, rect, radius, &look, s);
}

/// Checks whether the clipped canvas region under `rect` is a single uniform colour (within ±3/255
/// tolerance so a neighbouring capsule's 1-level outer shadow feather never disables the O(1)
/// uniform fast path on solid toolbars).
fn uniform_canvas_colour(canvas: &Canvas<'_>, rect: RectF) -> Option<u32> {
    if canvas.width == 0 || canvas.height == 0 {
        return None;
    }
    let clip = canvas.clip.intersect(ClipRect::from_size(canvas.width, canvas.height));
    if clip.is_empty() {
        return None;
    }
    let x0 = rect.x.max(clip.x0 as f32);
    let x1 = (rect.right() - 1.0).min((clip.x1 - 1) as f32);
    let y0 = rect.y.max(clip.y0 as f32);
    let y1 = (rect.bottom() - 1.0).min((clip.y1 - 1) as f32);
    if x0 > x1 || y0 > y1 {
        return None;
    }
    let xm = (x0 + x1) * 0.5;
    let ym = (y0 + y1) * 0.5;
    let lx = (canvas.width - 1) as f32;
    let ly = (canvas.height - 1) as f32;
    let at = |x: f32, y: f32| {
        let xi = x.round().clamp(0.0, lx) as usize;
        let yi = y.round().clamp(0.0, ly) as usize;
        canvas.pixels[yi * canvas.width + xi]
    };
    let first = at(xm, ym);
    for (x, y) in [(x0, y0), (xm, y0), (x1, y0), (x0, ym), (x1, ym), (x0, y1), (xm, y1), (x1, y1)] {
        let px = at(x, y);
        if [16u32, 8, 0].into_iter().any(|at_sh| ((px >> at_sh) & 0xFF).abs_diff((first >> at_sh) & 0xFF) > 3) {
            return None;
        }
    }
    Some(first)
}

/// Builds a tiny local `blur10` + `blur16` [`UnderBackdrop`] directly from `canvas` around `rect`
/// (padded by `16 DIP`) when the canvas carries a gradient or Start Page wallpaper with no live
/// web `UnderBackdrop` attached.
fn local_backdrop_from_canvas(canvas: &Canvas<'_>, rect: RectF, s: f32) -> UnderBackdrop {
    let pad = (16.0 * s).ceil();
    let x0 = (rect.x - pad).floor().max(0.0);
    let y0 = (rect.y - pad).floor().max(0.0);
    let x1 = (rect.right() + pad).ceil().min(canvas.width as f32);
    let y1 = (rect.bottom() + pad).ceil().min(canvas.height as f32);
    let span_w = (x1 - x0).max(1.0);
    let span_h = (y1 - y0).max(1.0);
    let step = (4.0 * s).max(2.0);
    let cols = ((span_w / step).ceil() as usize).clamp(2, 256);
    let rows = ((span_h / step).ceil() as usize).clamp(2, 64);

    let mut grid = vec![[0.0f32; 3]; cols * rows];
    let mut tmp = vec![[0.0f32; 3]; cols * rows];
    let lx = (canvas.width.saturating_sub(1)) as f32;
    let ly = (canvas.height.saturating_sub(1)) as f32;
    let step_x = span_w / cols as f32;
    let step_y = span_h / rows as f32;
    for ry in 0..rows {
        let yi = (y0 + (ry as f32 + 0.5) * step_y).clamp(0.0, ly) as usize;
        let row_off = yi * canvas.width;
        let dst = &mut grid[ry * cols..(ry + 1) * cols];
        for (rx, slot) in dst.iter_mut().enumerate() {
            let xi = (x0 + (rx as f32 + 0.5) * step_x).clamp(0.0, lx) as usize;
            let p = canvas.pixels[row_off + xi];
            *slot = [((p >> 16) & 0xFF) as f32, ((p >> 8) & 0xFF) as f32, (p & 0xFF) as f32];
        }
    }
    let blur_box = |buf: &mut [[f32; 3]], scratch: &mut [[f32; 3]], reach: usize, passes: usize| {
        let r = reach as isize;
        let inv = 1.0 / (2 * reach + 1) as f32;
        let max_x = cols as isize - 1;
        let max_y = rows as isize - 1;
        for _ in 0..passes {
            for y in 0..rows {
                let row = &buf[y * cols..(y + 1) * cols];
                let dst = &mut scratch[y * cols..(y + 1) * cols];
                let mut acc = [0.0f32; 3];
                for k in -r..=r {
                    let p = row[k.clamp(0, max_x) as usize];
                    acc[0] += p[0];
                    acc[1] += p[1];
                    acc[2] += p[2];
                }
                dst[0] = [acc[0] * inv, acc[1] * inv, acc[2] * inv];
                for x in 1..cols {
                    let old = row[(x as isize - 1 - r).clamp(0, max_x) as usize];
                    let add = row[(x as isize + r).clamp(0, max_x) as usize];
                    acc[0] += add[0] - old[0];
                    acc[1] += add[1] - old[1];
                    acc[2] += add[2] - old[2];
                    dst[x] = [acc[0] * inv, acc[1] * inv, acc[2] * inv];
                }
            }
            for x in 0..cols {
                let mut acc = [0.0f32; 3];
                for k in -r..=r {
                    let p = scratch[k.clamp(0, max_y) as usize * cols + x];
                    acc[0] += p[0];
                    acc[1] += p[1];
                    acc[2] += p[2];
                }
                buf[x] = [acc[0] * inv, acc[1] * inv, acc[2] * inv];
                for y in 1..rows {
                    let old = scratch[(y as isize - 1 - r).clamp(0, max_y) as usize * cols + x];
                    let add = scratch[(y as isize + r).clamp(0, max_y) as usize * cols + x];
                    acc[0] += add[0] - old[0];
                    acc[1] += add[1] - old[1];
                    acc[2] += add[2] - old[2];
                    buf[y * cols + x] = [acc[0] * inv, acc[1] * inv, acc[2] * inv];
                }
            }
        }
    };
    let pack = |buf: &[[f32; 3]]| -> Vec<u32> {
        buf.iter()
            .map(|c| {
                0xFF00_0000
                    | ((c[0].round().clamp(0.0, 255.0) as u32) << 16)
                    | ((c[1].round().clamp(0.0, 255.0) as u32) << 8)
                    | (c[2].round().clamp(0.0, 255.0) as u32)
            })
            .collect()
    };
    blur_box(&mut grid, &mut tmp, 2, 2);
    let blur10 = pack(&grid);
    blur_box(&mut grid, &mut tmp, 3, 1);
    let blur16 = pack(&grid);
    UnderBackdrop { x: x0, y: y0, width: span_w, height: span_h, cols, rows, blur10, blur16 }
}

/// Exact macOS 27.2 (`26B123`) Metal `glass_background` body pass in direct `f32`:
/// - **Uniform fast path** (flat solid band, no live backdrop): evaluates `set_ycc_composite`
///   (`apple_glass_face_dark_rgb` / `apple_glass_face_light_rgb`) once with zero `u8` tint
///   quantization, composited inside Apple's exact continuous-corner SDF with smooth boundary AA.
/// - **Full 6-stage optical path** (live scrolled page content or canvas gradient/wallpaper):
///   1. Primary `blur10` (`r = 10` DIP) + 16-DIP quarter-circle outer meniscus refraction
///      (`glass_background_r_lpf`: `H = 16, A = 16, outerOpacity = 0.60`) along `ovalize_gradient`.
///   2. 7-tap spectral chromatic aberration (`backgroundAberrationLensing` / `glass_foreground_lpf`:
///      `normAberrH = 0.1944, normAberrA = -0.4167, angle = -147.87°`) in the curved outer rim.
///   3. `blurFill` (`r = 16` DIP wide backdrop: Dark `darken = 0.90` / Light `lighten = 0.90`,
///      `normal = 0.50`).
///   4. Direct `f32` `faceEffects` (`set_ycc_composite` + Light `maxLuminanceSDR = 0.94` / Dark
///      bright-content ceiling `0.60`) + `edgeBleed` (`normH = 0.35`, `YCC(0.90, 1.00, 1.20)`).
#[allow(clippy::too_many_arguments)]
fn draw_apple_body(
    canvas: &mut Canvas<'_>,
    rect: RectF,
    radius: f32,
    dark: bool,
    s: f32,
    band: Option<u32>,
    live: Option<&UnderBackdrop>,
) {
    let bounds = ClipRect::from_rect_f(RectF::new(
        rect.x - 1.0,
        rect.y - 1.0,
        rect.width + 2.0,
        rect.height + 2.0,
    ))
    .intersect(canvas.clip);
    if bounds.is_empty() {
        return;
    }
    let apple = apple_pill_eligible(rect);
    let tune = super::material::tune();

    // Fast O(1) uniform path when there is no live scrolled backdrop and the canvas under `rect`
    // is flat (ordinary solid toolbar band, colour fade, cold sidebar slide).
    if live.is_none()
        && let Some(flat_px) = uniform_canvas_colour(canvas, rect)
    {
        let src = band.unwrap_or(flat_px);
        let src_rgb = [((src >> 16) & 0xFF) as f32, ((src >> 8) & 0xFF) as f32, (src & 0xFF) as f32];
        let face = if dark {
            super::material::apple_glass_face_dark_rgb(src_rgb, tune)
        } else {
            super::material::apple_glass_face_light_rgb(src_rgb)
        };
        let solid = 0xFF00_0000
            | ((face[0].round().clamp(0.0, 255.0) as u32) << 16)
            | ((face[1].round().clamp(0.0, 255.0) as u32) << 8)
            | (face[2].round().clamp(0.0, 255.0) as u32);
        let half_w = rect.width * 0.5;
        let half_h = rect.height * 0.5;
        let cx = rect.center_x();
        let cy = rect.center_y();
        let corner_reach = if apple { apple_pill_span(rect) } else { radius.min(half_w).min(half_h) };
        let inner_hx = (half_w - corner_reach - 1.5).max(0.0);
        let inner_hy = (half_h - 1.5).max(0.0);

        for y in bounds.y0..bounds.y1 {
            let py = y as f32 + 0.5;
            let row = y as usize * canvas.width;
            let deep_y = (py - cy).abs() < inner_hy;
            for x in bounds.x0..bounds.x1 {
                let px = x as f32 + 0.5;
                if deep_y && (px - cx).abs() < inner_hx {
                    canvas.pixels[row + x as usize] = solid;
                    continue;
                }
                let cov = if apple {
                    apple_pill_coverage(px, py, rect)
                } else {
                    (0.5 - rounded_rect_sdf(px, py, rect, radius).0).clamp(0.0, 1.0)
                };
                if cov >= 0.999 {
                    canvas.pixels[row + x as usize] = solid;
                } else if cov > 0.002 {
                    let dst = canvas.pixels[row + x as usize];
                    let dr = ((dst >> 16) & 0xFF) as f32;
                    let dg = ((dst >> 8) & 0xFF) as f32;
                    let db = (dst & 0xFF) as f32;
                    let out = 0xFF00_0000
                        | (((dr + (face[0] - dr) * cov).round().clamp(0.0, 255.0) as u32) << 16)
                        | (((dg + (face[1] - dg) * cov).round().clamp(0.0, 255.0) as u32) << 8)
                        | ((db + (face[2] - db) * cov).round().clamp(0.0, 255.0) as u32);
                    canvas.pixels[row + x as usize] = out;
                }
            }
        }
        return;
    }

    // Full 6-stage Apple Metal optical path: real refracted backdrop (`blur10` + `blur16`).
    let local_owned;
    let ub = match live {
        Some(ub) => ub,
        None => {
            local_owned = local_backdrop_from_canvas(canvas, rect, s);
            &local_owned
        }
    };

    let lens = Lens::new(ub, rect, radius, dark, s);
    for y in bounds.y0..bounds.y1 {
        let row = y as usize * canvas.width;
        for x in bounds.x0..bounds.x1 {
            let at = (x as f32 + 0.5, y as f32 + 0.5);
            let edge = lens.edge(at);
            let cov = (0.5 - edge.0).clamp(0.0, 1.0);
            if cov <= 0.002 {
                continue;
            }
            let face = lens.face(at, edge);
            let idx = row + x as usize;
            if cov >= 0.999 {
                canvas.pixels[idx] = 0xFF00_0000
                    | ((face[0].round().clamp(0.0, 255.0) as u32) << 16)
                    | ((face[1].round().clamp(0.0, 255.0) as u32) << 8)
                    | (face[2].round().clamp(0.0, 255.0) as u32);
            } else {
                let dst = canvas.pixels[idx];
                let dr = ((dst >> 16) & 0xFF) as f32;
                let dg = ((dst >> 8) & 0xFF) as f32;
                let db = (dst & 0xFF) as f32;
                canvas.pixels[idx] = 0xFF00_0000
                    | (((dr + (face[0] - dr) * cov).round().clamp(0.0, 255.0) as u32) << 16)
                    | (((dg + (face[1] - dg) * cov).round().clamp(0.0, 255.0) as u32) << 8)
                    | ((db + (face[2] - db) * cov).round().clamp(0.0, 255.0) as u32);
            }
        }
    }
}

/// The lens of one capsule over what is behind it: what its glass shows at any point, before its
/// light and its edge. The numbers are DesignLibrary's (see [`draw_apple_body`]).
pub(super) struct Lens<'a> {
    behind: &'a UnderBackdrop,
    rect: RectF,
    dark: bool,
    tune: super::material::Tune,
    s: f32,
    inv_s: f32,
    /// How many cells of `behind` there are to a pixel.
    cells: (f32, f32),
    height: f32,
    aberr_h: f32,
    aberr_a: f32,
    apple: bool,
    radius: f32,
    /// How far from the middle its sides run straight, and from where on its ends bend the light.
    straight_half: f32,
    flat_half: f32,
    inv_end: f32,
}

/// How far a point is from a capsule's edge (outside of it is more than nothing), and which way out is.
pub(super) type Edge = (f32, f32, f32);

impl<'a> Lens<'a> {
    pub(super) fn new(behind: &'a UnderBackdrop, rect: RectF, radius: f32, dark: bool, s: f32) -> Self {
        let inv_s = 1.0 / s.max(0.25);
        let height = (rect.height * inv_s).max(1.0);
        let apple = apple_pill_eligible(rect);
        let half_w = rect.width * 0.5;
        let corner_reach = if apple { apple_pill_span(rect) } else { radius.min(half_w).min(rect.height * 0.5) };
        let end_zone = (rect.height * 1.8).min(half_w);
        let per = |cells: usize, length: f32| if length > 0.0 { cells as f32 / length } else { 0.0 };
        Self {
            behind,
            rect,
            dark,
            tune: super::material::tune(),
            s,
            inv_s,
            cells: (per(behind.cols, behind.width), per(behind.rows, behind.height)),
            height,
            aberr_h: 0.1944 * height,             // RegularBase normAberrationHeight
            aberr_a: -0.4167 * height * s * 0.45, // normAberrationAmount (a prism one hardly sees)
            apple,
            radius,
            straight_half: (half_w - corner_reach - 0.5).max(0.0),
            flat_half: (half_w - end_zone).max(0.0),
            inv_end: 1.0 / end_zone.max(1.0),
        }
    }

    /// Whether at `px` the glass bends what is behind up and down only, each column as the next.
    pub(super) fn is_straight(&self, px: f32) -> bool {
        self.apple && (px - self.rect.center_x()).abs() <= self.straight_half
    }

    pub(super) fn edge(&self, (px, py): (f32, f32)) -> Edge {
        if self.is_straight(px) {
            let cy = self.rect.center_y();
            ((py - cy).abs() - self.rect.height * 0.5, 0.0, if py < cy { -1.0 } else { 1.0 })
        } else if self.apple {
            apple_pill_sdf(px, py, self.rect)
        } else {
            rounded_rect_sdf(px, py, self.rect, self.radius)
        }
    }

    /// What it shows at a point whose [`Lens::edge`] is `edge`: as at its edge from there out.
    pub(super) fn face(&self, (px, py): (f32, f32), (d, nx, ny): Edge) -> [f32; 3] {
        const ABERR_COS: f32 = -0.846_840_9; // cos(-147.87 deg)
        const ABERR_SIN: f32 = -0.531_846_4; // sin(-147.87 deg)
        // Centroid of Apple's 7-tap triangular spectral kernel on a smooth `blur10`:
        // `(1*1 + 2/3*2/3 + 1/3*1/3) / (1 + 2/3 + 1/3) = 7/9`.
        const ABERR_CENTROID: f32 = 7.0 / 9.0;
        const OUTER_H_DIP: f32 = 16.0;
        const OUTER_A_DIP: f32 = 16.0;
        const OUTER_OPACITY: f32 = 0.60;
        let behind = self.behind;
        let (sx, sy) = self.cells;
        let d_in = (-d).max(0.0) * self.inv_s;
        let end_t = if self.apple { (((px - self.rect.center_x()).abs() - self.flat_half) * self.inv_end).clamp(0.0, 1.0) } else { 1.0 };
        let (onx, ony) = if end_t > 0.0 && !self.is_straight(px) { ovalize_gradient(nx, ny, px, py, self.rect, 0.30 * end_t) } else { (nx, ny) };
        // The quarter circle of the lens' edge: how much of its reach is left at `x` of it.
        let bent = |x: f32| 1.0 - (x * (2.0 - x)).clamp(0.0, 1.0).sqrt();

        // Stages 1 and 3 in one look: `blur10` and `blur16` at the same point.
        let (fx, fy) = ((px - behind.x) * sx - 0.5, (py - behind.y) * sy - 0.5);
        let (flat, wide) = behind.sample_both_uv(fx, fy);
        let mut base = flat;
        let shift = if d_in < OUTER_H_DIP { bent(d_in / OUTER_H_DIP) * OUTER_A_DIP * self.s } else { 0.0 };
        let sample = |x: f32, y: f32| UnderBackdrop::sample_grid(&behind.blur10, behind.cols, behind.rows, x, y);
        if shift > 0.25 {
            let refracted = sample(fx + onx * shift * sx, fy + ony * shift * sy);
            base = [0, 1, 2].map(|c| flat[c] + (refracted[c] - flat[c]) * OUTER_OPACITY);
        }
        // Stage 2: the prism, red one way and blue the other.
        let prism = if d_in < self.aberr_h { self.aberr_a * bent(d_in / self.aberr_h) * ABERR_CENTROID } else { 0.0 };
        if prism.abs() > 0.35 {
            let (vx, vy) = ((onx * ABERR_COS - ony * ABERR_SIN) * prism * sx, (onx * ABERR_SIN + ony * ABERR_COS) * prism * sy);
            let (bx, by) = (fx + onx * (shift * OUTER_OPACITY * sx), fy + ony * (shift * OUTER_OPACITY * sy));
            base[0] += (sample(bx + vx, by + vy)[0] - base[0]) * OUTER_OPACITY;
            base[2] += (sample(bx - vx, by - vy)[2] - base[2]) * OUTER_OPACITY;
        }
        self.lit(super::material::apple_blur_fill(base, wide, self.dark), wide, d_in)
    }

    /// What it shows there over the same colour everywhere.
    pub(super) fn over(&self, colour: [f32; 3], d: f32) -> [f32; 3] {
        self.lit(colour, colour, (-d).max(0.0) * self.inv_s)
    }

    /// The light along its edge, in levels, at a point whose [`Lens::edge`] is `edge`: what [`edges`]
    /// adds to light glass. Over white there is no room for it, and there is over a page.
    pub(super) fn rim(&self, (d, _, ny): Edge) -> f32 {
        let params = super::material::apple_kf_rim_params(0.95, false);
        super::material::apple_kf_rim_add((-d).max(0.0) * self.inv_s, self.inv_s.max(0.48), (-ny).max(0.0), ny.max(0.0), params)
    }

    /// Stage 4: the face's own colour, and what the edge takes from round about.
    fn lit(&self, base: [f32; 3], wide: [f32; 3], d_in: f32) -> [f32; 3] {
        let face = if self.dark { super::material::apple_glass_face_dark_rgb(base, self.tune) } else { super::material::apple_glass_face_light_rgb(base) };
        super::material::apple_edge_bleed(face, wide, d_in, self.height)
    }
}

/// The band colour just outside a capsule: read above it when there is room (Safari's toolbar has
/// the band above its capsules), else below it. Used by the neutral dark wrappers (`draw`,
/// `capsule`), which are not handed the shown band, so their end-cap edge still follows the
/// backdrop they stand on instead of a fixed hairline.
fn sample_backdrop(canvas: &Canvas<'_>, rect: RectF, s: f32) -> u32 {
    if canvas.width == 0 || canvas.height == 0 {
        return 0xFF_1D1D1D;
    }
    let last_x = canvas.width as f32 - 1.0;
    let last_y = canvas.height as f32 - 1.0;
    let x = rect.center_x().round().clamp(0.0, last_x) as usize;
    let reach = (2.0 * s).max(1.0);
    let above = (rect.y - reach).round();
    let below = (rect.bottom() + reach).round();
    let y = if above >= 0.0 {
        above
    } else if below <= last_y {
        below
    } else {
        rect.center_y().round()
    };
    let y = y.clamp(0.0, last_y) as usize;
    canvas.pixels[y * canvas.width + x]
}

/// The same glass on the capsule `rect`, over colours that are the same all across, as the toolbar's
/// are. Clear of its ends each column is as the next one, so one is drawn for them all: the Smart
/// Search field costs what a small button does, in the frames of a slide too.
#[cfg(test)]
pub(super) fn capsule(canvas: &mut Canvas<'_>, rect: RectF, glass: GlassProfile, dark: bool, s: f32) {
    capsule_kind(canvas, rect, glass, dark, s, None, CapsuleKind::Glass, None);
}

/// [`capsule`] over a band colour: see [`draw_over`].
pub(super) fn capsule_over(canvas: &mut Canvas<'_>, rect: RectF, glass: GlassProfile, dark: bool, s: f32, band: u32, kind: CapsuleKind) {
    capsule_kind(canvas, rect, glass, dark, s, Some(band), kind, None);
}

/// [`capsule_over`] with what is behind it given, drawn point by point: what the toolbar's glass is to
/// look like over a page, which it gets there another way (`under_glass.rs`).
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn capsule_over_backdrop(
    canvas: &mut Canvas<'_>,
    rect: RectF,
    glass: GlassProfile,
    dark: bool,
    s: f32,
    band: u32,
    kind: CapsuleKind,
    under: Option<&UnderBackdrop>,
) {
    capsule_kind(canvas, rect, glass, dark, s, Some(band), kind, under);
}

#[allow(clippy::too_many_arguments)]
fn capsule_kind(
    canvas: &mut Canvas<'_>,
    rect: RectF,
    glass: GlassProfile,
    dark: bool,
    s: f32,
    band: Option<u32>,
    kind: CapsuleKind,
    under: Option<&UnderBackdrop>,
) {
    let radius = squircle_radius(rect);
    if under.is_some() {
        return draw_kind(canvas, rect, radius, glass, dark, s, band, kind, under);
    }
    // Past the rounding, the bevel, the shadow and what the blur takes in.
    let end = rect.height * 2.0;
    let (from, to) = ((rect.x + end).ceil() as i32, (rect.right() - end).floor() as i32);
    let clip = canvas.clip.intersect(ClipRect::from_size(canvas.width, canvas.height));
    if from + 1 >= to || from < clip.x0 || to > clip.x1 {
        return draw_kind(canvas, rect, radius, glass, dark, s, band, kind, None);
    }
    // If the canvas carries a vertical gradient (not flat uniform colour), snapshot its untouched
    // `blur10` + `blur16` once BEFORE drawing either end so the left pass never leaks into the right.
    let local_snap = uniform_canvas_colour(canvas, rect)
        .is_none()
        .then(|| local_backdrop_from_canvas(canvas, rect, s));
    let opt = local_snap.as_ref();
    draw_kind(&mut canvas.with_clip(ClipRect { x1: from + 1, ..clip }), rect, radius, glass, dark, s, band, kind, opt);
    draw_kind(&mut canvas.with_clip(ClipRect { x0: to, ..clip }), rect, radius, glass, dark, s, band, kind, opt);
    let reach = SHADOW_REACH * s + 1.0;
    let rows = ((rect.y - reach).floor() as i32).max(clip.y0)..((rect.bottom() + reach).ceil() as i32).min(clip.y1);
    for y in rows {
        let row = y as usize * canvas.width;
        let own = canvas.pixels[row + from as usize];
        canvas.pixels[row + from as usize + 1..row + to as usize].fill(own);
    }
}

/// Radial falloff of the front tab's top/bottom rim using Apple's exact `sdf_diffuse_kf_highlight`
/// profile (`H = 1.0 DIP, curv = 0.75, k = 0` specular + `H = 8.0 DIP, curv = 1.0, k = 11.33`
/// diffuse), normalized to peak `0.29` at `depth = 0` to match `tab_bar.rs`'s scale factor.
pub(super) fn front_rim(depth: f32) -> (f32, f32) {
    let d = depth.max(0.0);
    let spec = super::material::kf_highlight_lobe(d, 1.0, 0.25, 0.75, 1.0, 0.173_648_18, 0.0);
    let diff = super::material::kf_highlight_lobe(d, 8.0, 0.25, 1.0, 1.0, 0.615_661_5, 11.333_333);
    // Peak at d=0.5 (1x edge pixel center) is ~0.625*0.21 + 0.586*0.135 ≈ 0.21 -> normalize so
    // `front_rim(0.0)` peaks at 0.29 and row 1 (`d=1.5`) drops cleanly to ~0.06 (matching Safari).
    let v = (spec * 0.21 + diff * 0.08).clamp(0.0, 0.29);
    (v, v)
}

/// The blue focus ring of the Smart Search field in Safari 27: an outside ring four DIPs wide,
/// touching the field, in place of the thinner ring of Safari 26. In the dark it is the system's
/// blue for the keyboard, half of it, from half a point inside the field.
pub(super) fn focus(canvas: &mut Canvas<'_>, rect: RectF, dark: bool, s: f32) {
    let ring = 4.0 * s;
    let (colour, much, inside) = if dark { (0xFF_1AA9FF, 0.5, 0.5 * s) } else { (0xFF_96B7F8, 1.0, 0.0) };
    let radius = squircle_radius(rect);
    let apple = apple_pill_eligible(rect);
    let area = ClipRect::from_rect_f(RectF::new(
        rect.x - ring - 1.0,
        rect.y - ring - 1.0,
        rect.width + (ring + 1.0) * 2.0,
        rect.height + (ring + 1.0) * 2.0,
    ))
    .intersect(canvas.clip);
    for y in area.y0..area.y1 {
        for x in area.x0..area.x1 {
            let (d, _, _) = if apple {
                apple_pill_sdf(x as f32 + 0.5, y as f32 + 0.5, rect)
            } else {
                rounded_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, rect, radius)
            };
            let d = d + inside;
            let a = ((d + 0.5).min(ring) - (d - 0.5).max(0.0)).clamp(0.0, 1.0) * much;
            if a > 0.0 {
                canvas.blend_pixel(x, y, straight_to_premul(with_alpha(colour, a)));
            }
        }
    }
}

/// Fast Abramowitz & Stegun `erf(x)` approximation (`max error < 5e-4`), for analytic Gaussian
/// convolution of Apple's `ringShadow` (`strokeWidth = 4, blurRadius = 5`) and `shadow` (`r = 4`).
#[inline]
fn fast_erf(x: f32) -> f32 {
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let ax = x.abs();
    let t = 1.0 + 0.278_393 * ax + 0.230_389 * ax * ax + 0.000_972 * ax * ax * ax + 0.078_108 * ax * ax * ax * ax;
    let t2 = t * t;
    sign * (1.0 - 1.0 / (t2 * t2))
}

/// The shade light glass has under it on a real Mac: two levels of a light grey for six points down,
/// none beside it or over it, and none at all on white. DesignLibrary's own two shadows come to no
/// more than this once the bar behind them is as light.
fn shade_below(canvas: &mut Canvas<'_>, rect: RectF, radius: f32, bar: u32, s: f32) {
    let [r, g, b] = [16, 8, 0].map(|at| (bar >> at & 0xFF) as f32 / 255.0);
    let much = 0.0087 * (1.0 - super::material::near_white(0.2126 * r + 0.7152 * g + 0.0722 * b));
    if much < 0.002 {
        return;
    }
    let apple = apple_pill_eligible(rect);
    let foot = RectF::new(rect.x, rect.center_y(), rect.width, rect.height * 0.5 + 9.0 * s);
    let bounds = ClipRect::from_rect_f(foot).intersect(canvas.clip);
    let of = |px: f32, py: f32| {
        let (d, _, ny) = if apple { apple_pill_sdf(px, py, rect) } else { rounded_rect_sdf(px, py, rect, radius) };
        let down = d / s;
        if (0.0..9.0).contains(&down) && ny > 0.0 { much * ny * ny * down.min(1.0) * ((9.0 - down) / 3.0).min(1.0) } else { 0.0 }
    };
    // Between the two ends every column is the same.
    let flat = rect.width * 0.5 - if apple { apple_pill_span(rect) } else { radius } - 0.5;
    for y in bounds.y0..bounds.y1 {
        let py = y as f32 + 0.5;
        let middle = of(rect.center_x(), py);
        for x in bounds.x0..bounds.x1 {
            let px = x as f32 + 0.5;
            let a = if (px - rect.center_x()).abs() < flat { middle } else { of(px, py) };
            if a <= 0.0 {
                continue;
            }
            let pixel = &mut canvas.pixels[y as usize * canvas.width + x as usize];
            *pixel = [16, 8, 0].iter().fold(0xFF, |all, at| all << 8 | ((*pixel >> at & 0xFF) as f32 * (1.0 - a)).round() as u32);
        }
    }
}

/// Exact macOS 27.2 `DesignLibrary` two-layer floating glass shadow strictly outside `rect`:
/// 1. `ringShadow`: `verticalOffset = 8.0` DIP, `strokeWidth = 4.0` DIP, `blurRadius = 5.0` DIP,
///    `opacity = 0.06` (analytic Gaussian convolution of the 4-DIP ring).
/// 2. `shadow`: `offset = [0, 8.0]` DIP, `shadowRadius = 4.0` DIP, `opacity = 0.04`,
///    `normalFill = [0, 0, 0, 0.30]` (effective alpha `0.012`).
///
/// Scaled linearly by `colour`'s alpha relative to the nominal sum `0.072` (`0x12`), producing
/// Safari's exact `-4..-7` soft pillow beneath Light capsules with zero shadow inside the glass.
fn shadow(canvas: &mut Canvas<'_>, rect: RectF, radius: f32, colour: u32, s: f32) {
    let much = (colour >> 24) as f32 / 255.0;
    if much <= 0.0 {
        return;
    }
    let scale_op = much / 0.072;
    let inv_s = 1.0 / s.max(0.25);
    let drop_px = 8.0 * s;
    let pad_side = 10.0 * s;
    let pad_top = 8.0 * s;
    let pad_bot = SHADOW_REACH * s;
    let apple = apple_pill_eligible(rect);
    let low = RectF::new(rect.x, rect.y + drop_px, rect.width, rect.height);
    let reach = RectF::new(
        rect.x - pad_side,
        rect.y - pad_top,
        rect.width + pad_side * 2.0,
        rect.height + pad_top + pad_bot,
    );
    let bounds = ClipRect::from_rect_f(reach).intersect(canvas.clip);
    if bounds.is_empty() {
        return;
    }
    let rgb = colour | 0xFF00_0000;
    let (cx, cy) = (rect.center_x(), rect.center_y());
    let (half_w, half_h) = (rect.width * 0.5, rect.height * 0.5);
    let skip_hx = (half_w - (if apple { apple_pill_span(rect) } else { radius.min(half_w).min(half_h) }) - 1.0).max(0.0);
    let skip_hy = (half_h - 1.0).max(0.0);
    const INV_RING_SIGMA: f32 = 1.0 / (std::f32::consts::SQRT_2 * 5.0);
    const INV_SHAD_SIGMA: f32 = 1.0 / (std::f32::consts::SQRT_2 * 4.0);

    for y in bounds.y0..bounds.y1 {
        let py = y as f32 + 0.5;
        let inside_y = (py - cy).abs() < skip_hy;
        let row = y as usize * canvas.width;
        for x in bounds.x0..bounds.x1 {
            let px = x as f32 + 0.5;
            if inside_y && (px - cx).abs() < skip_hx {
                continue;
            }
            let d = if apple {
                apple_pill_dist(px, py, rect)
            } else {
                rounded_rect_sdf(px, py, rect, radius).0
            };
            let outside = (d + 0.5).clamp(0.0, 1.0);
            if outside <= 0.0 {
                continue;
            }
            let d_low_dip = (if apple {
                apple_pill_dist(px, py, low)
            } else {
                rounded_rect_sdf(px, py, low, radius).0
            }) * inv_s;
            let ring_cov = 0.5 * (fast_erf((d_low_dip + 2.0) * INV_RING_SIGMA) - fast_erf((d_low_dip - 2.0) * INV_RING_SIGMA));
            let ring_a = (0.06 * ring_cov).max(0.0);
            let shad_cov = 0.5 * (1.0 - fast_erf(d_low_dip * INV_SHAD_SIGMA));
            let shad_a = (0.012 * shad_cov).max(0.0);
            let a = ((ring_a + shad_a * (1.0 - ring_a)) * scale_op * outside).clamp(0.0, 1.0);
            if a > 1e-3 {
                let index = row + x as usize;
                canvas.pixels[index] = blend_premul_over(canvas.pixels[index], straight_to_premul(with_alpha(rgb, a)));
            }
        }
    }
}

/// Unified macOS 27.2 (`26B123`) Metal GPU edge & highlight pass for BOTH Dark (`regular_dark`)
/// and Light (`regular_light`), ported literally from `QuartzCore/default.metallib` AIR 2.9:
///
/// 1. **`glass_background_c_lpf` `darkSpecular` (`stroke_mode = 0`, `effectOffset = -1.0` DIP,
///    `H = 1.0` DIP):** sits at `0 <= d_dip <= 1.0` DIP strictly outside the 36-DIP glass body
///    (verified on real 4K Safari `f838` 76×76 circles and `t=8:57` light capsules), summing both
///    opposing horizontal Schlick lobes (`spread = 75°` Dark / `96°` Light) with `colorBias = -0.25`.
///    Because it is spatially disjoint from the interior specular rim, the `30°–60°` shoulders in
///    Dark and the inner pure-white ring in Light stay 100% undisturbed!
/// 2. **`ogl_metal_uber.metal::sdf_diffuse_kf_highlight` (ON TOP, inside `d_dip <= 0`):** 4
///    additive lobes (`Key/Fill Specular` + `Key/Fill Diffuse`, equal 1:1 weight × `key_color`)
///    evaluated along `ovalize_gradient` with Apple's real GPU `fwidth` (`inv_unit.max(0.48)`).
fn edges(canvas: &mut Canvas<'_>, rect: RectF, radius: f32, look: &Look, s: f32) {
    let border = look.border.clamp(0.25, 3.0);
    let unit = (s * border).max(0.25); // 1.0 DIP in physical pixels
    let inv_unit = 1.0 / unit;
    // Real QuartzCore GPU `fwidth(d)` in DIPs: 1 physical pixel (min 0.48 DIP at 2x Retina so rims
    // have Apple's silky glassy width instead of a laser-sharp 0.12-DIP subpixel wire).
    let fw_gpu = inv_unit.max(0.48);
    let round = is_disk(rect);
    let reach = ((1.0 + 0.5 * fw_gpu) * unit + 1.5).ceil();
    let bounds = ClipRect::from_rect_f(RectF::new(
        rect.x - reach,
        rect.y - reach,
        rect.width + reach * 2.0,
        rect.height + reach * 2.0,
    ))
    .intersect(canvas.clip);
    if bounds.is_empty() {
        return;
    }
    let apple = apple_pill_eligible(rect);
    // 8.0 DIP diffuse reach + 1 px margin.
    let deep = (8.0 * unit + 1.0).max(unit + 1.0);
    let (cx, cy) = (rect.center_x(), rect.center_y());
    let (half_w, half_h) = (rect.width * 0.5, rect.height * 0.5);
    let r = radius.min(half_w).min(half_h);
    let corner_reach = if apple { apple_pill_span(rect) } else { r };
    let flat_half = if apple { (half_w - corner_reach).max(0.0) } else { 0.0 };
    let end_zone = (rect.height * 1.8).min(half_w);
    let end_flat_half = (half_w - end_zone).max(0.0);
    let inv_end = 1.0 / end_zone.max(1.0);

    let has_dark_spec = super::material::FLANK_EDGE && look.flank.is_some();
    let spread_cos = if look.dark {
        super::material::DARK_SPECULAR_SPREAD_COS
    } else {
        super::material::LIGHT_SPECULAR_SPREAD_COS
    };
    // As on the Mac's own screen, of two pixels to a point: a crisp line, and one that is not spread
    // over three where there is one pixel to a point.
    let line_fw = if look.dark { fw_gpu } else { 0.5 };
    let line = |ds_dip: f32, nx: f32| {
        let lobe = super::material::dark_specular_lobe(1.0 - ds_dip, 1.0, line_fw, nx, spread_cos);
        if look.dark { lobe } else { lobe * super::material::light_line(nx) }
    };
    let ds_scale = if look.dark && round { 0.90 } else { 1.0 } * super::material::FLANK_EDGE_STRENGTH;
    let oval_k = if look.dark { 0.50 } else { 0.35 };
    let face_y = if look.dark {
        let face_rgb = look
            .flank
            .map(|b| super::material::apple_glass_face_over(b, super::material::tune()))
            .unwrap_or([61.0, 61.0, 61.0]);
        (0.2126 * face_rgb[0] + 0.7152 * face_rgb[1] + 0.0722 * face_rgb[2]) / 255.0
    } else {
        0.95
    };
    let rim_params = super::material::apple_kf_rim_params(face_y, look.dark);
    let max_out_dip = 1.0 + 0.5 * fw_gpu + 0.5 * inv_unit;
    let max_out_px = max_out_dip * unit;
    let aa_in_px = 1.25 * unit + 0.5;

    for y in bounds.y0..bounds.y1 {
        let py = y as f32 + 0.5;
        let skip = if (py - cy).abs() < half_h - deep {
            (half_w - corner_reach.max(deep)).max(0.0) - 1.0
        } else {
            0.0
        };
        // Precompute the straight horizontal middle `(h_ds, rim_add)` ONCE per row `y` (exact
        // bit-identical match to evaluating each flat column, ~20x faster on the wide URL bar!).
        let flat_row = if apple && flat_half > 0.5 {
            let d_f = (py - cy).abs() - half_h;
            if d_f >= max_out_px || -d_f >= deep {
                Some((0.0f32, 0.0f32))
            } else {
                let ny_f = if py < cy { -1.0f32 } else { 1.0f32 };
                let (td, bd) = ((-ny_f).max(0.0), ny_f.max(0.0));
                if d_f > -aa_in_px && d_f < max_out_px {
                    let (mut h_acc, mut r_acc) = (0.0f32, 0.0f32);
                    for sy_i in 0..2 {
                        let sy = y as f32 + (sy_i as f32 * 0.5 + 0.25);
                        let ds = d_f + (sy - py) * ny_f;
                        let ds_dip = ds * inv_unit;
                        let cov = (0.5 - ds * 2.0).clamp(0.0, 1.0);
                        if has_dark_spec && !look.dark && ds_dip > -0.5 * fw_gpu && ds_dip < 1.0 + 0.5 * fw_gpu {
                            h_acc += line(ds_dip, 0.0);
                        }
                        if cov > 0.0 && ds < 0.5 * fw_gpu * unit {
                            r_acc += cov * super::material::apple_kf_rim_add(-ds_dip, fw_gpu, td, bd, rim_params);
                        }
                    }
                    let h = (h_acc * 0.5 * ds_scale).clamp(0.0, 1.5);
                    Some((h, r_acc * 0.5))
                } else {
                    let cov = (0.5 - d_f).clamp(0.0, 1.0);
                    let r = if cov > 0.0 && d_f < 0.5 * fw_gpu * unit {
                        cov * super::material::apple_kf_rim_add(-d_f * inv_unit, fw_gpu, td, bd, rim_params)
                    } else {
                        0.0
                    };
                    Some((0.0, r))
                }
            }
        } else {
            None
        };
        let row = y as usize * canvas.width;
        for x in bounds.x0..bounds.x1 {
            let px = x as f32 + 0.5;
            if skip > 0.0 && (px - cx).abs() < skip {
                continue;
            }
            let flat_middle = apple && (px - cx).abs() <= flat_half - 0.5;
            let (h_ds, rim_add) = if let (true, Some(vals)) = (flat_middle, flat_row) {
                if vals.0 <= 0.002 && vals.1 <= 0.25 {
                    continue;
                }
                vals
            } else {
                // The normal is worked out only where there is light to lay by it.
                let d = if apple {
                    apple_pill_dist(px, py, rect)
                } else {
                    rounded_rect_sdf(px, py, rect, radius).0
                };
                if d >= max_out_px || -d >= deep {
                    continue;
                }
                let d_dip = d * inv_unit;
                let in_spec_ring = d > -aa_in_px && d < max_out_px;
                if in_spec_ring {
                    // Lightweight 2×2 supersampling on curved corners/flanks for silky 1× (1080p)
                    // and 2× arcs while keeping Apple's exact GPU `fw_gpu` rim width!
                    let (mut h_acc, mut r_acc) = (0.0f32, 0.0f32);
                    for sy_i in 0..2 {
                        let sy = y as f32 + (sy_i as f32 * 0.5 + 0.25);
                        for sx_i in 0..2 {
                            let sx = x as f32 + (sx_i as f32 * 0.5 + 0.25);
                            let (ds, nxs, nys) = if apple {
                                apple_pill_sdf(sx, sy, rect)
                            } else {
                                rounded_rect_sdf(sx, sy, rect, radius)
                            };
                            let ds_dip = ds * inv_unit;
                            let cov = (0.5 - ds * 2.0).clamp(0.0, 1.0);
                            if has_dark_spec && ds_dip > -0.5 * fw_gpu && ds_dip < 1.0 + 0.5 * fw_gpu {
                                h_acc += line(ds_dip, nxs);
                            }
                            if cov > 0.0 && ds < 0.5 * fw_gpu * unit {
                                let end_t = if apple {
                                    (((sx - cx).abs() - end_flat_half) * inv_end).clamp(0.0, 1.0)
                                } else {
                                    1.0
                                };
                                let (_, ony) = ovalize_gradient(nxs, nys, sx, sy, rect, oval_k * end_t);
                                let (td, bd) = ((-ony).max(0.0), ony.max(0.0));
                                r_acc += cov * super::material::apple_kf_rim_add(-ds_dip, fw_gpu, td, bd, rim_params);
                            }
                        }
                    }
                    let h = (h_acc * 0.25 * ds_scale).clamp(0.0, 1.5);
                    (h, r_acc * 0.25)
                } else {
                    // Smooth 8-DIP diffuse interior (past specular ring): single analytic sample.
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    let r = if cov > 0.0 && d < 0.5 * fw_gpu * unit {
                        let (_, nx, ny) = if apple { apple_pill_sdf(px, py, rect) } else { rounded_rect_sdf(px, py, rect, radius) };
                        let end_t = if apple {
                            (((px - cx).abs() - end_flat_half) * inv_end).clamp(0.0, 1.0)
                        } else {
                            1.0
                        };
                        let (_, ony) = ovalize_gradient(nx, ny, px, py, rect, oval_k * end_t);
                        let (td, bd) = ((-ony).max(0.0), ony.max(0.0));
                        cov * super::material::apple_kf_rim_add(-d_dip, fw_gpu, td, bd, rim_params)
                    } else {
                        0.0
                    };
                    (0.0, r)
                }
            };
            let index = row + x as usize;
            let pixel = &mut canvas.pixels[index];

            // Layer 1: Literal Apple `glass_background_c_lpf` `darkSpecular` (`colorBias = -0.25`).
            if h_ds > 0.002 {
                let cur = [((*pixel >> 16) & 0xFF) as f32, ((*pixel >> 8) & 0xFF) as f32, (*pixel & 0xFF) as f32];
                let out = super::material::apply_dark_specular(cur, h_ds);
                *pixel = 0xFF00_0000
                    | (out[0].round() as u32) << 16
                    | (out[1].round() as u32) << 8
                    | (out[2].round() as u32);
            }
            // Layer 2 (ON TOP): Literal Apple `sdf_diffuse_kf_highlight` (additive in Dark & Light).
            if rim_add > 0.25 {
                let lift = |at: u32| (((*pixel >> at & 0xFF) as f32 + rim_add).min(255.0) + 0.5) as u32;
                *pixel = 0xFF00_0000 | lift(16) << 16 | lift(8) << 8 | lift(0);
            }
        }
    }
}

/// The light under a hovered or pressed cell of a capsule: `hover` and `press` are its springs.
pub(super) fn well(canvas: &mut Canvas<'_>, cell: RectF, hover: f32, press: f32, dark: bool, s: f32) {
    let (x, y) = ((WELL_X * s).round(), (WELL_Y * s).round());
    let rect = RectF::new(cell.x + x, cell.y + y, (cell.width - x * 2.0).max(1.0), (cell.height - y * 2.0).max(1.0));
    light(canvas, rect, rect.width.min(rect.height) * 0.5, lit(hover, press, dark));
}

/// The light under one of the two controls that share a capsule: all of `cell`, with no room left
/// round it, as Safari has them.
pub(super) fn whole_well(canvas: &mut Canvas<'_>, cell: RectF, hover: f32, press: f32, dark: bool) {
    light(canvas, cell, squircle_radius(cell), lit(hover, press, dark));
}

/// The levels a button's light adds (or takes, in light): one held down has no more for the pointer
/// being on it.
fn lit(hover: f32, press: f32, dark: bool) -> f32 {
    let (under, held) = if dark { LIT_DARK } else { LIT_LIGHT };
    let under = under * hover.clamp(0.0, 1.0);
    under + (held - under) * press.clamp(0.0, 1.0)
}

/// Adds `levels` to every colour inside `rect`, or takes them when negative.
fn light(canvas: &mut Canvas<'_>, rect: RectF, radius: f32, levels: f32) {
    if levels.abs() < 0.25 {
        return;
    }
    let around = RectF::new(rect.x - 1.0, rect.y - 1.0, rect.width + 2.0, rect.height + 2.0);
    let area = ClipRect::from_rect_f(around).intersect(canvas.clip);
    if area.is_empty() {
        return;
    }
    for y in area.y0..area.y1 {
        let row = y as usize * canvas.width;
        for x in area.x0..area.x1 {
            let cover = (0.5 - rounded_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, rect, radius).0).clamp(0.0, 1.0);
            if cover <= 0.0 {
                continue;
            }
            let by = levels * cover;
            let pixel = &mut canvas.pixels[row + x as usize];
            let alpha = *pixel & 0xFF00_0000;
            // Where what is behind still comes through there is nothing yet to take it from.
            *pixel = if by < 0.0 && alpha != 0xFF00_0000 {
                blend_premul_over(*pixel, straight_to_premul(with_alpha(0xFF_000000, -by / 255.0)))
            } else {
                let moved = |at: u32| ((*pixel >> at & 0xFF) as f32 + by).round().clamp(0.0, 255.0) as u32;
                alpha | moved(16) << 16 | moved(8) << 8 | moved(0)
            };
        }
    }
}

/// A capsule full of one colour (such as a coloured Profile pill), `shown` as much as that,
/// finished with macOS 27 tinted Liquid Glass 3D specular + diffuse edge lighting along its
/// continuous silhouette (matching Safari 4K `f40`'s blue `Personal` glass pill instead of a flat
/// solid fill).
pub(super) fn full(canvas: &mut Canvas<'_>, rect: RectF, fill: u32, shown: f32) {
    let radius = squircle_radius(rect);
    let alpha_eff = shown * (fill >> 24) as f32 / 255.0;
    if alpha_eff <= 0.002 {
        return;
    }
    if apple_pill_eligible(rect) {
        let s = (rect.height / ITEM).max(0.5);
        shadow(canvas, rect, radius, with_alpha(0x06_000000, alpha_eff), s);
        canvas.fill_sdf(rect, with_alpha(fill, shown), |x, y| apple_pill_dist(x, y, rect));
        // 3D additive Liquid Glass specular + diffuse rim wrapping top, bottom, and rounded ends.
        let bounds = ClipRect::from_rect_f(RectF::new(
            rect.x - 1.0,
            rect.y - 1.0,
            rect.width + 2.0,
            rect.height + 2.0,
        ))
        .intersect(canvas.clip);
        if bounds.is_empty() {
            return;
        }
        let inv_s = 1.0 / s;
        let fw_gpu = inv_s.max(0.48);
        let deep = (8.0 * s + 1.0).max(2.0);
        let cx = rect.center_x();
        let half_w = rect.width * 0.5;
        let end_zone = (rect.height * 1.8).min(half_w);
        let end_flat_half = (half_w - end_zone).max(0.0);
        let inv_end = 1.0 / end_zone.max(1.0);
        let params = (0.19 * alpha_eff, 0.14 * alpha_eff, 1.35, 7.0);
        for y in bounds.y0..bounds.y1 {
            let py = y as f32 + 0.5;
            let row = y as usize * canvas.width;
            for x in bounds.x0..bounds.x1 {
                let px = x as f32 + 0.5;
                let (d, nx, ny) = apple_pill_sdf(px, py, rect);
                if d >= 0.5 || -d >= deep {
                    continue;
                }
                let cov = (0.5 - d).clamp(0.0, 1.0);
                let d_in = (-d).max(0.0) * inv_s;
                let end_t = (((px - cx).abs() - end_flat_half) * inv_end).clamp(0.0, 1.0);
                let (_, ony) = ovalize_gradient(nx, ny, px, py, rect, 0.45 * end_t);
                // Subtle lateral glass bevel on the curved ends + top/bottom specular + 8-DIP diffuse.
                let side_rim = if d_in < 1.35 + fw_gpu {
                    let s_dot = nx.abs();
                    super::material::kf_highlight_lobe(d_in, 1.35, fw_gpu, 0.75, s_dot, 0.25, 0.0) * 0.16 * alpha_eff * 255.0
                } else {
                    0.0
                };
                let rim_add = cov
                    * (super::material::apple_kf_rim_add(d_in, fw_gpu, (-ony).max(0.0), ony.max(0.0), params)
                        + side_rim);
                if rim_add > 0.25 {
                    let pixel = &mut canvas.pixels[row + x as usize];
                    let lift = |at: u32| (((*pixel >> at & 0xFF) as f32 + rim_add).min(255.0) + 0.5) as u32;
                    *pixel = 0xFF00_0000 | lift(16) << 16 | lift(8) << 8 | lift(0);
                }
            }
        }
    } else {
        let line = with_alpha(0x4D_FFFFFF, alpha_eff);
        canvas.fill_rounded_rect(rect, radius, with_alpha(fill, shown));
        canvas.stroke_rounded_rect_specular(rect, radius, line, line);
    }
}

/// The line between two cells, at `x`, centred on `cy`: soft antialiased `1.2 DIP` rounded bar
/// matching Safari 4K's Back/Forward central divider.
pub(super) fn divider(canvas: &mut Canvas<'_>, x: f32, cy: f32, dark: bool, s: f32) {
    let h = (DIVIDER * s).round();
    let w = (1.15 * s).max(1.0);
    canvas.fill_rounded_rect(RectF::new(x - w * 0.5, cy - h * 0.5, w, h), w * 0.5, Look::of(dark).divider);
}

/// A floating panel's own colour over its glass: what is behind shows through, blurred.
pub(super) fn popover_fill(dark: bool) -> u32 {
    if dark { super::night::dusk(super::material::tune().glass_fill()) } else { 0xC4_FAFAFC }
}

/// A floating panel with no glass of the Dock's under it (`GlassLayer`), over the system's blur.
pub(super) fn panel_body(canvas: &mut Canvas<'_>, rect: RectF, radius: f32, dark: bool, s: f32) {
    panel_shadow(canvas, rect, radius, dark, s);
    canvas.clear_rounded_rect(rect, radius);
    canvas.fill_rounded_rect(rect, radius, popover_fill(dark));
    panel_edge(canvas, rect, radius, dark, s);
}

/// The glass under `panel` (in the window) of a layer drawn at `layer` (in the window).
pub(super) fn panel_glass(panel: RectF, layer: RectF, radius: f32) -> crate::comp_backdrop::PanelGlass {
    crate::comp_backdrop::PanelGlass {
        x: panel.x - layer.x,
        y: panel.y - layer.y,
        width: panel.width,
        height: panel.height,
        radius,
    }
}

/// The margin a floating panel's layer keeps around it for its shadow, in DIPs.
pub(super) const SHADOW_PAD: f32 = 44.0;

/// The shadow under a floating panel (an alert, a popover): on a dark one what Mako's own pop-up
/// lists cast, on a light one what Safari's popovers do, light enough for the line round them to
/// be seen.
pub(super) fn panel_shadow(canvas: &mut Canvas<'_>, rect: RectF, radius: f32, dark: bool, s: f32) {
    if dark {
        canvas.drop_shadow(rect, radius, 26.0 * s, 8.0 * s, 0x58_000000);
        canvas.drop_shadow(rect, radius, 5.0 * s, 1.0 * s, 0x40_000000);
        return;
    }
    let half = Vec2::new(rect.width * 0.5, rect.height * 0.5);
    let radius = radius.clamp(0.0, half.x.min(half.y));
    let (reach, drop) = (LIGHT_REACH * s, LIGHT_DROP * s);
    let room = RectF::new(rect.x - reach, rect.y - reach, rect.width + reach * 2.0, rect.height + reach * 2.0 + drop);
    let clip = ClipRect::from_rect_f(room).intersect(canvas.clip);
    let away = |x: f32, y: f32| tidal_glass::math::sdf_continuous_rect_with_grad(Vec2::new(x, y), half, radius).0;
    for y in clip.y0..clip.y1 {
        let py = y as f32 + 0.5 - rect.center_y();
        let mut x = clip.x0;
        while x < clip.x1 {
            let px = x as f32 + 0.5 - rect.center_x();
            // None under the glass itself, which it would darken.
            if px.abs() < half.x - radius * 2.0 - 1.0 && py.abs() < half.y - 1.0 {
                x = ((rect.center_x() + half.x - radius * 2.0 - 1.0).floor() as i32).max(x + 1);
                continue;
            }
            let outside = (away(px, py) + 0.5).clamp(0.0, 1.0);
            if outside > 0.0 {
                let near = (1.0 - away(px, py - drop) / reach).clamp(0.0, 1.0 + LIGHT_DROP / LIGHT_REACH);
                let much = LIGHT_SHADE * near * near * outside;
                if much > 0.002 {
                    canvas.blend_pixel(x, y, straight_to_premul(with_alpha(0xFF_000000, much)));
                }
            }
            x += 1;
        }
    }
}

/// How dark a light panel's shadow is at its sides, how far it reaches and how much lower than the
/// panel it lies, in DIPs.
const LIGHT_SHADE: f32 = 0.115;
const LIGHT_REACH: f32 = 17.0;
const LIGHT_DROP: f32 = 3.9;

/// What the edge of a floating panel lays on a pixel `d` out from it, as measured on Safari's
/// popovers and macOS 27's menus: how much black, in one fine line all round it, and how much
/// white, in the light just inside.
pub(super) fn edge_at(d: f32, dark: bool, s: f32) -> (f32, f32) {
    let band = |from: f32, to: f32| ((d + 0.5).min(to) - (d - 0.5).max(from)).clamp(0.0, 1.0);
    let k = if dark { super::material::tune().border() } else { 1.0 };
    let fine = ((0.5 * s).round().max(1.0) * k).max(0.25);
    let line = band(0.0, fine) * if dark { 0.80 } else { 0.29 };
    // One bright pixel and a softer one on light glass; one fainter on dark glass.
    let one = (s.round().max(1.0) * k).max(0.25);
    let lit = if dark { 0.30 * band(-one, 0.0) } else { 0.45 * band(-one, 0.0) + 0.22 * band(-2.0 * one, -one) };
    (line, lit)
}

/// The edge of a floating panel, over its fill: a dark line around it and light inside it, which
/// set it off from whatever is behind, white or black.
pub(super) fn panel_edge(canvas: &mut Canvas<'_>, rect: RectF, radius: f32, dark: bool, s: f32) {
    let half = Vec2::new(rect.width * 0.5, rect.height * 0.5);
    let radius = radius.clamp(0.0, half.x.min(half.y));
    let k = if dark { super::material::tune().border() } else { 1.0 };
    let near = 2.0 * (s.round().max(1.0) * k).max(0.25) + 1.0;
    let span = tidal_glass::math::continuous_corner_span(half, radius).max(near);
    let clip = ClipRect::from_rect_f(RectF::new(rect.x - near, rect.y - near, rect.width + near * 2.0, rect.height + near * 2.0)).intersect(canvas.clip);
    for y in clip.y0..clip.y1 {
        let py = y as f32 + 0.5 - rect.center_y();
        // Past its corners its sides run straight: nothing of them is further in than `near`.
        let side = if py.abs() < half.y - span { near } else { span };
        let mut x = clip.x0;
        while x < clip.x1 {
            let px = x as f32 + 0.5 - rect.center_x();
            // Nothing lies on the middle of it: on to where its other side begins.
            if px.abs() < half.x - side && py.abs() < half.y - near {
                x = ((rect.center_x() + half.x - side).floor() as i32).max(x + 1);
                continue;
            }
            let (d, _) = tidal_glass::math::sdf_continuous_rect_with_grad(Vec2::new(px, py), half, radius);
            lay_edge(canvas, x, y, d, dark, s);
            x += 1;
        }
    }
}

/// The edge of a panel at one pixel, `d` out from it.
pub(super) fn lay_edge(canvas: &mut Canvas<'_>, x: i32, y: i32, d: f32, dark: bool, s: f32) {
    let (line, lit) = edge_at(d, dark, s);
    for (rgb, much) in [(0xFF_000000, line), (0xFF_FFFFFF, lit)] {
        if much > 0.002 {
            canvas.blend_pixel(x, y, straight_to_premul(with_alpha(rgb, much)));
        }
    }
}

/// Toolbar symbols drawn with their ink a set size, as the Finder measures them.
#[derive(Default)]
pub(super) struct Fitted(HashMap<(char, u32), Vec<u8>>);

impl Fitted {
    /// `symbol` centred on `(cx, cy)`, its ink `ink_dip` DIPs along its longer side.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(&mut self, canvas: &mut Canvas<'_>, symbol: char, ink_dip: f32, cx: f32, cy: f32, argb: u32, s: f32) {
        let side = ((ink_dip * s).round() as u32).clamp(6, 96) + 1;
        // An em well past the square: `mask_at` shrinks it until the ink fills the room.
        let mask = self
            .0
            .entry((symbol, side))
            .or_insert_with(|| mako_ui::cupertino::mask_at(symbol, side, side as f32 * 4.0));
        canvas.blit_centered_mask(mask, cx, cy, argb);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panels_edge_is_as_if_every_pixel_was_worked_out() {
        let (w, h) = (150usize, 130usize);
        for (rect, radius, dark, s) in [
            (RectF::new(12.0, 11.0, 120.0, 100.0), 20.0, true, 1.0),
            (RectF::new(12.5, 11.25, 120.0, 100.0), 26.0, false, 1.0),
            (RectF::new(20.0, 9.0, 60.0, 110.0), 30.0, true, 1.5),
            (RectF::new(20.0, 9.0, 110.0, 60.0), 8.0, false, 2.0),
        ] {
            let mut drawn = vec![0xFF_406080u32; w * h];
            let mut plain = drawn.clone();
            panel_edge(&mut Canvas::new(&mut drawn, w, h), rect, radius, dark, s);
            let half = Vec2::new(rect.width * 0.5, rect.height * 0.5);
            let mut canvas = Canvas::new(&mut plain, w, h);
            for n in 0..w * h {
                let (x, y) = (n % w, n / w);
                let at = Vec2::new(x as f32 + 0.5 - rect.center_x(), y as f32 + 0.5 - rect.center_y());
                let (d, _) = tidal_glass::math::sdf_continuous_rect_with_grad(at, half, radius);
                lay_edge(&mut canvas, x as i32, y as i32, d, dark, s);
            }
            let other = drawn.iter().zip(&plain).position(|(a, b)| a != b);
            assert_eq!(other.map(|n| (n % w, n / w)), None, "{rect:?} {radius} {dark} {s}");
        }
    }

    /// Safari 27.2's light under a toolbar button: 20 levels more over its dark glass (60 becomes 80,
    /// 35 more held down), 13 and 25 less in light, flat, 30 by 28 in a cell of 36.
    #[test]
    fn a_button_lights_as_much_as_safaris() {
        let (w, h) = (60usize, 60usize);
        let cell = RectF::new(12.0, 12.0, ITEM, ITEM);
        let drawn = |ground: u32, hover: f32, press: f32, dark: bool| {
            let mut pixels = vec![ground; w * h];
            well(&mut Canvas::new(&mut pixels, w, h), cell, hover, press, dark, 1.0);
            pixels
        };
        for (ground, dark, under, held) in [(0xFF3C_3C3Cu32, true, 0xFF50_5050u32, 0xFF5F_5F5Fu32), (0xFFFA_FAFA, false, 0xFFED_EDED, 0xFFE1_E1E1)] {
            assert!(drawn(ground, 0.0, 0.0, dark).iter().all(|&p| p == ground), "nothing at rest");
            for (hover, press, want) in [(1.0, 0.0, under), (1.0, 1.0, held), (0.0, 1.0, held)] {
                let pixels = drawn(ground, hover, press, dark);
                // Flat from its first row to its last, and from side to side.
                for y in 16..44 {
                    assert_eq!(pixels[y * w + 30], want, "row {y}, dark {dark}");
                }
                for x in 15..45 {
                    assert_eq!(pixels[30 * w + x], want, "column {x}, dark {dark}");
                }
                for (x, y) in [(30, 15), (30, 44), (14, 30), (45, 30)] {
                    assert_eq!(pixels[y * w + x], ground, "past its edge at {x}, {y}");
                }
            }
        }
        // Bright colours stay inside what a pixel holds, and light still shows with nothing behind.
        assert_eq!(drawn(0xFFFF_F0F8, 1.0, 1.0, true)[30 * w + 30], 0xFFFF_FFFF);
        assert_eq!(drawn(0, 1.0, 0.0, false)[30 * w + 30], 0x0D00_0000);
    }

    /// It falls lower than the glass is: on the glass itself it would be a strip along the top.
    #[test]
    fn the_shadow_of_a_capsule_lies_around_it_and_never_on_it() {
        for s in [1.0f32, 1.5, 2.0] {
            let (w, h) = ((160.0 * s) as usize, (64.0 * s) as usize);
            let rect = RectF::new(20.0 * s, 12.0 * s, 120.0 * s, ITEM * s);
            let mut pixels = vec![0xFFFF_FFFFu32; w * h];
            shadow(&mut Canvas::new(&mut pixels, w, h), rect, rect.height * 0.5, 0x4000_0000, s);
            let at = |y: f32| pixels[y as usize * w + w / 2] & 0xFF;
            for y in rect.y as usize + 1..rect.bottom() as usize - 1 {
                assert_eq!(at(y as f32), 0xFF, "row {y} at {s}");
            }
            assert!(at(rect.bottom() + 1.0) < at(rect.y - 2.0), "it is darker under it, at {s}");
        }
    }

    /// What a capsule's glass costs with its middle drawn once is only worth it if nobody can tell.
    #[test]
    fn a_long_capsule_is_the_same_with_its_middle_drawn_once() {
        let strong = GlassProfile { blur_radius: Some(3.0), bevel_width: 40.0, refraction_strength: 2.0, ..GlassProfile::default() };
        for (s, dark, glass) in [(1.0, false, GlassProfile::default()), (1.0, true, strong), (1.5, false, strong), (2.0, true, GlassProfile::default())] {
            let (w, h) = ((460.0 * s) as usize, (52.0 * s) as usize);
            for (x, width) in [(20.0, 412.0), (31.5, 300.25), (40.0, 150.0), (40.0, 72.0)] {
                let rect = RectF::new(x * s, 8.0 * s, width * s, ITEM * s);
                let drawn = |once: bool| {
                    let mut pixels = vec![0u32; w * h];
                    let mut c = Canvas::new(&mut pixels, w, h);
                    c.fill_rounded_gradient(RectF::new(0.0, 0.0, w as f32, h as f32), 0.0, 0xFF_4060A0, 0xFF_202838);
                    if once { capsule(&mut c, rect, glass, dark, s) } else { draw(&mut c, rect, squircle_radius(rect), glass, dark, s) }
                    pixels
                };
                let (whole, once) = (drawn(false), drawn(true));
                let off = |a: u32, b: u32| [24, 16, 8, 0].map(|at| (a >> at & 0xFF).abs_diff(b >> at & 0xFF)).into_iter().max().unwrap_or(0);
                let most = whole.iter().zip(&once).map(|(&a, &b)| off(a, b)).max();
                assert!(most <= Some(1), "{s}x, dark {dark}, {width} wide: {most:?} levels");
            }
        }
    }

    #[test]
    fn a_toolbar_symbol_fades_when_it_is_disabled_or_the_window_is_behind() {
        for dark in [false, true] {
            for weight in [Weight::Full, Weight::Strong] {
                let much = |enabled, front| ink(dark, weight, enabled, front) >> 24;
                assert!(much(true, true) > much(false, true) * 2, "disabled: {dark} {weight:?}");
                assert!(much(true, true) > much(true, false) * 2, "behind: {dark} {weight:?}");
                assert!(much(true, false) > much(false, false), "both: {dark} {weight:?}");
            }
        }
        // Safari 27 on a Mac, in 4K: 40 and black on white, 228 and white on the glass of a black page.
        let over = |ink: u32, under: f32| {
            let a = (ink >> 24) as f32 / 255.0;
            (ink & 0xFF) as f32 * a + under * (1.0 - a)
        };
        for (dark, weight, under, safari) in [
            (false, Weight::Full, 255.0, 40.0),
            (false, Weight::Strong, 255.0, 0.0),
            (true, Weight::Full, 36.0, 228.0),
            (true, Weight::Strong, 36.0, 255.0),
        ] {
            let ours = over(ink(dark, weight, true, true), under);
            assert!((ours - safari).abs() <= 3.0, "{dark} {weight:?}: {ours} for {safari}");
        }
        for (dark, under, safari) in [(false, 255.0, 184.0), (true, 36.0, 94.0)] {
            let ours = over(ink(dark, Weight::Strong, false, true), under);
            assert!((ours - safari).abs() <= 3.0, "Forward with nowhere to go, {dark}: {ours} for {safari}");
        }
    }

    #[test]
    fn a_panels_shadow_fades_smoothly_and_reaches_no_further() {
        let (w, h) = (200usize, 200usize);
        let mut px = vec![0u32; w * h];
        {
            let mut canvas = Canvas::new(&mut px, w, h);
            panel_shadow(&mut canvas, RectF::new(60.0, 60.0, 80.0, 60.0), 12.0, true, 1.0);
        }
        let alpha = |x: usize, y: usize| (px[y * w + x] >> 24) as i32;
        // Straight down from the panel's foot: each pixel no darker than the one above it, and
        // no jump between neighbours.
        for y in 122..190 {
            assert!(alpha(100, y + 1) <= alpha(100, y), "fading at {y}");
            assert!(alpha(100, y) - alpha(100, y + 1) <= 24, "no band ending in a step at {y}");
        }
        assert!(alpha(100, 122) > 40, "dark by the panel: {}", alpha(100, 122));
        assert!(alpha(100, 190) < 8, "gone by the margin: {}", alpha(100, 190));
    }

    #[test]
    fn a_light_panels_shadow_is_safaris() {
        let (w, h) = (300usize, 300usize);
        let mut px = vec![0u32; w * h];
        let rect = RectF::new(60.0, 60.0, 180.0, 180.0);
        {
            let mut canvas = Canvas::new(&mut px, w, h);
            panel_shadow(&mut canvas, rect, 20.0, false, 1.0);
        }
        let dark = |x: usize, y: usize| (px[y * w + x] >> 24) as f32 / 255.0;
        // What Safari's leaves of a light page 1, 5 and 10 points out: at its side, over it and
        // under it (where the line is, the first is a point further).
        for (at, want) in [
            ([dark(59, 150), dark(55, 150), dark(50, 150)], [0.103, 0.062, 0.021]),
            ([dark(150, 59), dark(150, 55), dark(150, 50)], [0.063, 0.027, 0.008]),
            ([dark(150, 240), dark(150, 244), dark(150, 249)], [0.158, 0.112, 0.051]),
        ] {
            for (at, want) in at.into_iter().zip(want) {
                assert!((at - want).abs() < 0.012, "{at} for {want}");
            }
        }
        assert_eq!(dark(150, 150), 0.0, "and none under the glass");
        assert_eq!(dark(150, 238), 0.0);
    }

    #[test]
    fn a_panel_stands_out_on_white_and_on_black_as_safaris_do() {
        // What Safari's popover reads across its left side over a light page: the line, then the
        // light inside; and the same on each of the four sides.
        for (dark, page, line) in [(false, 0xFF_D9D8CDu32, 0x9A), (true, 0xFF_3A3A3Cu32, 0x0C)] {
            let (w, h) = (120usize, 100usize);
            let mut px = vec![page; w * h];
            let rect = RectF::new(20.0, 20.0, 80.0, 60.0);
            let fill = if dark { 0xFF_2A2A2E } else { 0xFF_EFF5F3 };
            {
                let mut canvas = Canvas::new(&mut px, w, h);
                canvas.fill_rounded_rect(rect, 16.0, fill);
                panel_edge(&mut canvas, rect, 16.0, dark, 1.0);
            }
            let red = |x: usize, y: usize| ((px[y * w + x] >> 16) & 0xFF) as i32;
            let inside = (fill >> 16 & 0xFF) as i32;
            for (out, first, second) in [
                (red(19, 50), red(20, 50), red(23, 50)),
                (red(100, 50), red(99, 50), red(96, 50)),
                (red(60, 19), red(60, 20), red(60, 23)),
                (red(60, 80), red(60, 79), red(60, 76)),
            ] {
                assert!((out - line).abs() <= 3, "the dark line: {out} for {line}");
                assert!(first > inside + 5, "light inside it: {first} on {inside}");
                assert_eq!(second, inside, "and nothing further in");
            }
            assert_eq!(px[50 * w + 17], page, "nor further out");
        }
    }

    #[test]
    fn a_dark_capsule_is_the_measured_safari_dark_material() {
        // Safari 27.2 live dark toolbar (Start Page, 1920 capture): over a ground of 30 the
        // capsule fill is 25, with a sharp one-DIP edge at 66 and 34/30/28/27/26/25 inside. The
        // native NSGlassEffectView interior (backdrop 41,48,61) shows the same darkening fill
        // (23–30) and the same edge-bright, short rim. On the flanks of the end caps Safari's 4K
        // real-Mac frames also show a 1-px dark edge: the ground darkened by 0.6 of its luma
        // (30 -> 12, 5 -> 3) at the apex, a short tail over the fill, and nothing on the flats.
        for (backdrop, fill, top_edge, foot_edge) in [
            (0xFF_1E1E1E, 62, 97, 104),
            (0xFF_050505, 37, 79, 81),
        ] {
            let (w, h) = (200usize, 104usize);
            let mut px = vec![backdrop; w * h];
            {
                let mut canvas = Canvas::new(&mut px, w, h);
                draw(&mut canvas, RectF::new(28.0, 16.0, 144.0, 72.0), 36.0, GlassProfile::default(), true, 1.0);
            }
            let red = |x: usize, y: usize| ((px[y * w + x] >> 16) & 0xFF) as i32;
            let ground = (backdrop >> 16 & 0xFF) as i32;
            assert_eq!(red(100, 15), ground, "nothing above it on {ground}");
            assert!((red(100, 16) - top_edge).abs() <= 2, "top edge on {ground}: {}", red(100, 16));
            assert!(red(100, 17) < top_edge - 10, "the edge light drops sharply on {ground}: {}", red(100, 17));
            assert!(red(100, 17) > fill + 3 && red(100, 18) >= fill && red(100, 18) <= red(100, 17), "the top light fades on {ground}: {} {}", red(100, 17), red(100, 18));
            assert!((red(100, 52) - fill).abs() <= 1, "the fill on {ground}: {}", red(100, 52));
            assert!(red(100, 86) > fill + 3 && red(100, 86) < foot_edge - 3, "the foot light rises on {ground}: {}", red(100, 86));
            assert!((red(100, 87) - foot_edge).abs() <= 2, "foot light on {ground}: {}", red(100, 87));
            assert_eq!(red(100, 88), ground, "nothing below it on {ground}");
            // The flank at mid-height (phi=90 deg): Apple's 4x4 supersampled `darkSpecular`
            // (`height=1 DIP, spread=75 deg, Schlick k=0.5, colorBias=-0.25`) darkens the flank
            // smoothly below the face without harsh 1-px black clipping; 12 px in is pure face.
            let left = (23..35).map(|x| red(x, 52)).min().unwrap();
            let right = (165..177).map(|x| red(x, 52)).min().unwrap();
            assert!(left < fill - 15 && left >= ground / 2, "left end-cap darkSpecular on {ground}: {left} (fill {fill})");
            assert!((left - right).abs() <= 1, "symmetric flanks on {ground}: {left} vs {right}");
            assert!((red(40, 52) - fill).abs() <= 1, "fill inside the left edge on {ground}: {}", red(40, 52));
            assert!((red(160, 52) - fill).abs() <= 1, "fill inside the right edge on {ground}: {}", red(160, 52));
            let shoulder_left = (23..35).map(|x| red(x, 24)).min().unwrap();
            let shoulder_right = (165..177).map(|x| red(x, 80)).min().unwrap();
            assert!(
                shoulder_left > left
                    && shoulder_right > left
                    && shoulder_left >= ground.min(fill) - 2
                    && shoulder_right >= ground.min(fill) - 2,
                "the darkSpecular peaks on the flank, not the shoulders: {shoulder_left}/{shoulder_right} vs flank {left}"
            );
        }
    }

    #[test]
    fn the_back_and_forward_pill_keeps_the_same_light_as_the_field_at_safaris_size() {
        // Live Safari 27.2 gives the 75×36 Back/Forward capsule the same rim as the field and the
        // trailing capsule; the softer rim of the older 4K still is not the target any more.
        let shot = |width: f32| {
            let (w, h) = (260usize, 64usize);
            let mut px = vec![0xFF_2B2B2Bu32; w * h];
            {
                let mut canvas = Canvas::new(&mut px, w, h);
                draw(&mut canvas, RectF::new(20.0, 14.0, width, ITEM), ITEM * 0.5, GlassProfile::default(), true, 1.0);
            }
            let g = |x: usize, y: usize| ((px[y * w + x] >> 16) & 0xFF) as i32;
            let centre = (20.0 + width * 0.5) as usize;
            (g(centre, 14), g(centre, 15), g(centre, 14 + ITEM as usize - 1), g(centre, 30))
        };
        let nav = shot(NAV_W);
        let field = shot(180.0);
        assert!((nav.0 - field.0).abs() <= 1 && (nav.1 - field.1).abs() <= 1, "top light of the nav: {nav:?} vs field {field:?}");
        assert!((nav.2 - field.2).abs() <= 1, "foot light of the nav: {nav:?} vs field {field:?}");
        assert!((nav.3 - field.3).abs() <= 1, "the fill stays the same: {nav:?} vs {field:?}");
    }

    #[test]
    fn round_buttons_are_true_circles_and_pills_use_the_apple_continuous_corner() {
        use mako_ui::sdf::{apple_pill_eligible, apple_pill_sdf, rounded_rect_sdf};
        // Sidebar/Home, Tab Groups' own arrow, pinned tabs and their hover wells are true circles.
        let round = RectF::new(0.0, 0.0, ITEM, ITEM);
        let radius = squircle_radius(round);
        assert!(is_disk(round), "a 36×36 item is a disk");
        assert!((radius - ITEM * 0.5).abs() <= 0.01, "round radius: {radius}");
        let (button, _, _) = rounded_rect_sdf(ITEM - 3.0, ITEM - 3.0, round, radius);
        let (circle, _, _) = rounded_rect_sdf(ITEM - 3.0, ITEM - 3.0, round, ITEM * 0.5);
        assert!((button - circle).abs() < 1e-4, "a round button traces the circle: {button} vs {circle}");
        // Pills use Apple's continuous corner (E=1.52866), not the old 0.47·h stadium.
        let long = RectF::new(0.0, 0.0, 625.0, ITEM);
        assert!(!is_disk(long), "the field is a pill");
        assert!(apple_pill_eligible(long));
        assert!(apple_pill_sdf(15.5, 0.25, long).0 > 0.0, "Apple's crown starts its curve earlier than a stadium");
        assert!(rounded_rect_sdf(15.5, 0.25, long, ITEM * 0.47).0 < 0.0, "the old rounded rectangle is fuller at the crown");
    }

    /// Safari 27.2's field with the keyboard over its dark Start Page, from the picture of it: four
    /// rows of the ring, half of the first, and half of one more over the field's own edge.
    #[test]
    fn the_ring_in_the_dark_is_safaris() {
        let (w, h) = (200usize, 60usize);
        let mut px = vec![0xFF_232324u32; w * h];
        let field = RectF::new(20.0, 12.0, 160.0, 36.0);
        focus(&mut Canvas::new(&mut px, w, h), field, true, 1.0);
        let at = |y: usize| [16, 8, 0].map(|n| (px[y * w + 100] >> n & 0xFF) as i32);
        for (y, safari) in [(7, [35, 35, 36]), (8, [32, 68, 89]), (9, [30, 101, 144]), (10, [31, 103, 145]), (11, [31, 103, 145]), (13, [35, 35, 36])] {
            let ours = at(y);
            assert!((0..3).all(|n| (ours[n] - safari[n]).abs() <= 3), "row {y}: {ours:?}, Safari's {safari:?}");
        }
        assert!(at(12)[2] > 80, "and it goes half a point into the field: {:?}", at(12));
    }

    #[test]
    fn the_glass_tune_moves_fill_and_border_as_asked() {
        use super::super::material::{set_tune, Tune};
        let shot = |opacity: f32, border: f32| {
            set_tune(Tune::from_settings(opacity, border));
            let (w, h) = (200usize, 104usize);
            let mut px = vec![0xFF_2B2B2B; w * h];
            {
                let mut canvas = Canvas::new(&mut px, w, h);
                draw(&mut canvas, RectF::new(28.0, 16.0, 144.0, 72.0), 36.0, GlassProfile::default(), true, 1.0);
            }
            let g = |x: usize, y: usize| (px[y * w + x] >> 16) & 0xFF;
            (g(100, 52), g(100, 16), g(100, 17), g(100, 18), g(28, 52), g(29, 52))
        };
        let clear = shot(0.15, 1.0);
        let usual = shot(0.5, 1.0);
        let frosted = shot(0.85, 1.0);
        let thin = shot(0.5, 0.5);
        let thick = shot(0.5, 2.0);
        set_tune(Tune::DEFAULT);
        assert!(clear.0 < usual.0 && usual.0 < frosted.0, "fill: {clear:?} {usual:?} {frosted:?}");
        assert!(thin.1 < usual.1 && usual.1 < thick.1, "a thicker border lifts the edge light: {thin:?} {usual:?} {thick:?}");
        assert!(thin.3 < usual.3 && usual.3 < thick.3, "a thicker border reaches further down: {thin:?} {usual:?} {thick:?}");
        // Live 27.2 pages have no lateral dark hairline, so the border no longer darkens the
        // side inside the silhouette (it still sets the top/foot rim depth above).
        assert!(
            (thin.0 as i32 - usual.0 as i32).abs() <= 1 && (thick.0 as i32 - usual.0 as i32).abs() <= 1,
            "the border thickness leaves the fill alone"
        );
    }

    /// Light capsules at a real Mac's scale, to be measured beside its frames:
    /// `MAKO_SONARI_COMPARE_DIR=<dir> cargo test -p platform-windows --lib light_glass_for_the_mac -- --ignored`
    #[test]
    #[ignore = "writes PNGs to look at"]
    fn light_glass_for_the_mac() {
        let dir = std::path::PathBuf::from(std::env::var_os("MAKO_SONARI_COMPARE_DIR").expect("where to write"));
        super::super::material::set_tune(super::super::material::Tune::DEFAULT);
        for (name, band, s, width) in [
            ("branco", 0xFF_FFFFFF, 2.0f32, 72.5),
            ("quase", 0xFF_FAFAFA, 2.0, 72.5),
            ("cinza", 0xFF_E7E8ED, 2.0, 72.5),
            ("lado", 0xFF_E6E6E6, 2.0, 72.5),
            ("branco1x", 0xFF_FFFFFF, 1.0, 72.0),
            ("cinza1x", 0xFF_E7E8ED, 1.0, 72.0),
        ] {
            let (w, h) = (((width + 48.0) * s) as usize, (60.0 * s) as usize);
            let mut px = vec![band; w * h];
            capsule_over(&mut Canvas::new(&mut px, w, h), RectF::new(24.0 * s, 12.0 * s, width * s, 36.0 * s), GlassProfile::default(), false, s, band, CapsuleKind::Glass);
            let rgb: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            std::fs::write(dir.join(format!("claro-{name}.png")), crate::test_png::encode_png(w as u32, h as u32, &rgb)).unwrap();
        }
    }

    #[test]
    fn a_light_capsule_over_a_milky_coloured_band_is_soft_and_nearly_its_own_white() {
        // A purple page under the light chrome's 7% veil; the capsule over it is 92% white of
        // that, with only a soft outline instead of the dark hairline of a neutral toolbar.
        let shot = |band: u32| {
            let (w, h) = (200usize, 80usize);
            let mut px = vec![band; w * h];
            {
                let mut canvas = Canvas::new(&mut px, w, h);
                draw(&mut canvas, RectF::new(28.0, 20.0, 144.0, 40.0), 20.0, GlassProfile::default(), false, 1.0);
            }
            let at = |x: usize, y: usize| ((px[y * w + x] >> 16) & 0xFF) as i32;
            ((24..35).map(|x| at(x, 40)).min().unwrap(), at(100, 40), at(100, 20))
        };
        let (soft, fill, top) = shot(0xFF_FEF6FF);
        let (neutral, white, _) = shot(0xFF_FAFAFA);
        assert!(fill >= 250 && top >= 250, "the milky capsule stays nearly white: {fill} {top}");
        assert!(soft >= 205, "its crystal flank bevel stays soft over light tint: {soft}");
        assert!((196..=234).contains(&neutral), "a neutral #FAFAFA toolbar keeps Safari 4K f40's delicate crystal bevel (~220-232 at 1x): {neutral}");
        assert!(white >= 250, "and the capsule itself is white there: {white}");
    }

    /// A capsule's crown ramps up to the flat top's light instead of spiking above it, and a
    /// 36-DIP disk keeps its exact 36-DIP glass body (`x=40..75, y=20..55`) while Apple's literal
    /// `glass_background_c_lpf` `darkSpecular` (`effectOffset = -1.0` DIP, `H = 1.0` DIP) lays its
    /// velvety 1-DIP outer flank bezel at `x = 39` and `x = 76` (matching real Safari 4K `f838`
    /// 76×76 circles, with zero dark pixels above `y = 20` or below `y = 55`).
    #[test]
    fn a_capsules_crown_ramps_and_a_disk_keeps_its_36_dip() {
        let (w, h) = (160usize, 80usize);
        let backdrop = 0xFF_1E1E1Eu32;
        let red = |px: &[u32], x: usize, y: usize| ((px[y * w + x] >> 16) & 0xFF) as i32;
        let ground = (backdrop >> 16 & 0xFF) as i32;
        // A 36-DIP disk at x = 40..76, y = 20..56: glass body fills 40..=75 × 20..=55; outer 1-DIP
        // `darkSpecular` flank bezel sits at x = 39 and x = 76 (nothing at 38/77 or above/below).
        let mut px = vec![backdrop; w * h];
        {
            let mut canvas = Canvas::new(&mut px, w, h);
            draw(&mut canvas, RectF::new(40.0, 20.0, 36.0, 36.0), 18.0, GlassProfile::default(), true, 1.0);
        }
        assert_eq!(red(&px, 37, 38), ground, "nothing beyond the darkSpecular bilateral AA feather on the left");
        assert_eq!(red(&px, 78, 38), ground, "nothing beyond it on the right");
        assert!(red(&px, 38, 38) >= ground - 3 && red(&px, 77, 38) >= ground - 3, "only a gentle bilateral fwidth AA tail at d=1.5 DIP");
        assert_eq!(red(&px, 58, 19), ground, "zero dark halo above the 36-DIP disk");
        assert_eq!(red(&px, 58, 56), ground, "zero dark halo below it");
        assert!(red(&px, 39, 38) < ground && red(&px, 39, 38) > 8, "left darkSpecular flank (effectOffset=-1 DIP) stays subtle: {}", red(&px, 39, 38));
        assert!(red(&px, 76, 38) < ground && red(&px, 76, 38) > 8, "right darkSpecular flank stays subtle: {}", red(&px, 76, 38));
        assert!(red(&px, 40, 38) > ground + 20 && red(&px, 75, 38) > ground + 20, "36-DIP glass interior stays full and uncrushed");
        assert!(red(&px, 58, 20) > ground + 10, "its light sits on top");
        // A 107-DIP pill's crown: the top row runs from the ground up to the flat top's light and
        // never overshoots it (the old unweighted rim jumped 27 -> 74 before the flat 64).
        let mut px = vec![backdrop; w * h];
        {
            let mut canvas = Canvas::new(&mut px, w, h);
            draw(&mut canvas, RectF::new(20.0, 16.0, 107.0, 36.0), 18.0, GlassProfile::default(), true, 1.0);
        }
        let flat = red(&px, 73, 16);
        assert!(flat >= 64, "the flat top keeps Safari's light: {flat}");
        let crown: Vec<i32> = (32..=46).map(|x| red(&px, x, 16)).collect();
        assert!(crown.iter().all(|&v| v <= flat + 1 && v >= ground - 1), "the crown never spikes: {crown:?}");
        let climb: Vec<i32> = crown.iter().copied().skip_while(|&v| v <= ground + 1).collect();
        assert!(climb.len() >= 6, "the crown is a multi-pixel ramp: {crown:?}");
        for pair in climb.windows(2) {
            assert!(pair[1] + 2 >= pair[0], "no step backwards in the crown ramp: {crown:?}");
        }
        assert!(*climb.last().unwrap() >= flat - 2, "the ramp reaches the flat top: {crown:?}");
    }

    /// Timing probe for one toolbar's worth of glass, cold (as during a sidebar slide or a
    /// resize). Run with `cargo test --release -p platform-windows --lib glass_edges_cost_probe -- --ignored --nocapture`.
    #[test]
    #[ignore = "timing probe"]
    fn glass_edges_cost_probe() {
        let (w, h) = (1371usize, 52usize);
        let rects = [
            RectF::new(96.0, 8.0, 36.0, 36.0),
            RectF::new(140.0, 8.0, 107.0, 36.0),
            RectF::new(256.0, 8.0, 75.0, 36.0),
            RectF::new(340.0, 8.0, 72.0, 36.0),
            RectF::new(421.0, 8.0, 562.0, 36.0),
            RectF::new(1252.0, 8.0, 114.0, 36.0),
        ];
        let mut px = vec![0xFF_1E1E1E; w * h];
        {
            let mut canvas = Canvas::new(&mut px, w, h);
            for r in rects {
                draw(&mut canvas, r, r.height * 0.5, GlassProfile::default(), true, 1.0);
            }
        }
        let n = 40usize;
        let began = std::time::Instant::now();
        for _ in 0..n {
            let mut canvas = Canvas::new(&mut px, w, h);
            for r in rects {
                draw(&mut canvas, r, r.height * 0.5, GlassProfile::default(), true, 1.0);
            }
        }
        let per = began.elapsed().as_secs_f64() * 1000.0 / n as f64;
        println!("toolbar glass (disk+profile+nav+lead+field+trailing): {per:.3} ms cold per redraw");
        assert!(per < 8.0, "a cold toolbar redraw must fit a 120 Hz frame: {per:.3} ms");
    }

    /// Safari 27.2 live: a solid #e02020 page tints the dark chrome. The capsule becomes a dark
    /// red glass (fill 58,17,17; its top light on that fill), its flank at mid-height carries
    /// Safari's dark end-cap edge at the page's hue (half strength: band − α·mean → ~201,9,9) and
    /// the trailing capsule is a deeper glass (46,20,20).
    #[test]
    fn a_red_band_gives_the_capsules_safaris_dark_red_glass() {
        let (w, h) = (180usize, 64usize);
        let red = |px: &[u32], x: usize, y: usize| {
            let p = px[y * w + x];
            (((p >> 16) & 0xFF) as i32, ((p >> 8) & 0xFF) as i32, (p & 0xFF) as i32)
        };
        let band = 0xFF_E02020u32;
        let mut px = vec![band; w * h];
        {
            let mut c = Canvas::new(&mut px, w, h);
            draw_over(&mut c, RectF::new(24.0, 12.0, 107.0, 36.0), 18.0, GlassProfile::default(), true, 1.0, band, CapsuleKind::Glass);
        }
        let fill = red(&px, 80, 34);
        // Exact macOS 27.2 `set_ycc_composite` (`black=0.125, sat=1.30`): saturated crimson glass
        // (`255,51,51`, 0/255 match to real Safari 27.2).
        assert!((fill.0 - 255).abs() <= 2 && (fill.1 - 51).abs() <= 2 && (fill.2 - 51).abs() <= 2, "Apple YCC red glass fill (255,51,51): {fill:?}");
        // Additive `sdf_diffuse_kf_highlight` lifts the red cleanly without turning into a white line.
        let row1 = red(&px, 80, 13);
        assert!(row1.0 >= fill.0 && row1.1 > fill.1 + 5 && row1.2 > fill.2 + 5, "the top diffuse lifts the red: {row1:?}");
        let top = red(&px, 80, 12);
        assert!(top.0 >= row1.0 && top.1 > row1.1 + 12, "the 1-DIP specular edge lifts the red: {top:?} vs {row1:?}");
        assert!(top.0 > top.1 && top.0 >= 250, "a red glass edge, not a white line: {top:?}");
        // The flank at mid-height (phi=90 deg): Apple's `darkSpecular` (`effectOffset=-1.0` DIP,
        // `colorBias=-0.25`) darkens the 1-DIP outer bevel (`x=23`) while preserving crimson hue;
        // `x=21` outside stays pure band and the 36-DIP interior (`x=24..`) stays pure crimson glass.
        assert_eq!(red(&px, 21, 30), (224, 32, 32), "nothing beyond the 1-DIP darkSpecular flank");
        let edge = red(&px, 23, 30);
        assert!(edge.0 < fill.0 - 40 && edge.0 > edge.1 + 100 && edge.1 < 32, "Apple red darkSpecular flank (effectOffset=-1 DIP): {edge:?}");
        assert_eq!(red(&px, 26, 30), fill, "the fill just inside the flank keeps its colour: {:?}", red(&px, 26, 30));
        // The long-capsule fast path stays exact with the adaptive tint too.
        let (w2, h2) = (400usize, 64usize);
        let (mut whole, mut ends) = (vec![band; w2 * h2], vec![band; w2 * h2]);
        {
            let mut c = Canvas::new(&mut whole, w2, h2);
            draw_over(&mut c, RectF::new(20.0, 12.0, 300.0, 36.0), 18.0, GlassProfile::default(), true, 1.0, band, CapsuleKind::Glass);
        }
        {
            let mut c = Canvas::new(&mut ends, w2, h2);
            capsule_over(&mut c, RectF::new(20.0, 12.0, 300.0, 36.0), GlassProfile::default(), true, 1.0, band, CapsuleKind::Glass);
        }
        let off = |a: u32, b: u32| [24, 16, 8, 0].map(|at| (a >> at & 0xFF).abs_diff(b >> at & 0xFF)).into_iter().max().unwrap_or(0);
        let most = whole.iter().zip(&ends).map(|(&a, &b)| off(a, b)).max();
        assert!(most <= Some(1), "adaptive capsule fast path: {most:?}");
        // The trailing actions capsule is a deeper glass over the same band.
        let mut px = vec![band; w * h];
        {
            let mut c = Canvas::new(&mut px, w, h);
            draw_over(&mut c, RectF::new(24.0, 12.0, 107.0, 36.0), 18.0, GlassProfile::default(), true, 1.0, band, CapsuleKind::Trailing);
        }
        let trail = red(&px, 80, 34);
        assert!((trail.0 - fill.0).abs() <= 2 && (trail.1 - fill.1).abs() <= 2 && (trail.2 - fill.2).abs() <= 2, "the default trailing capsule has the same veil fill as the field: {trail:?} vs {fill:?}");
    }

    /// The app's own neutral grounds (the palette's 29/32/38/43) render exactly as `draw` did
    /// before the adaptive layer, and in light every band keeps its measured white glass. A
    /// neutral *page* band outside those grounds (black, near-black, a grey, white) now takes the
    /// fitted fill like any other eligible page, so it deliberately differs from the neutral tint.
    #[test]
    fn a_neutral_band_draws_exactly_as_before_through_draw_over() {
        for dark in [false, true] {
            let bands: &[u32] = if dark {
                &[0xFF_2B2B2B, 0xFF_1E1E1E, 0xFF_1D1D1D, 0xFF_202020, 0xFF_262627]
            } else {
                &[0xFF_2B2B2B, 0xFF_FAFAFA, 0xFF_FFFFFF, 0xFF_FEF6FF]
            };
            for &band in bands {
                let (w, h) = (160usize, 64usize);
                let (mut plain, mut over) = (vec![band; w * h], vec![band; w * h]);
                {
                    let mut c = Canvas::new(&mut plain, w, h);
                    draw(&mut c, RectF::new(20.0, 12.0, 107.0, 36.0), 18.0, GlassProfile::default(), dark, 1.0);
                }
                {
                    let mut c = Canvas::new(&mut over, w, h);
                    draw_over(&mut c, RectF::new(20.0, 12.0, 107.0, 36.0), 18.0, GlassProfile::default(), dark, 1.0, band, CapsuleKind::Glass);
                }
                assert_eq!(plain, over, "dark {dark} band {band:08X}");
            }
        }
    }

    /// Default State A: every capsule's fill is the 16% white veil over its band and its crown and
    /// foot rims are light laid on that fill, never the old RT=1 band bleed. The foot stays
    /// brighter than the fill and keeps the fill's hue on coloured pages.
    #[test]
    fn the_default_capsules_veil_and_rims_follow_each_backdrop() {
        let (w, h) = (180usize, 64usize);
        let at = |px: &[u32], y: usize| {
            let p = px[y * w + 80];
            [((p >> 16) & 0xFF) as i32, ((p >> 8) & 0xFF) as i32, (p & 0xFF) as i32]
        };
        for band in [0xFF_E02020u32, 0xFF_1F55E0, 0xFF_4636D8, 0xFF_8A5A2B, 0xFF_1D1D1D, 0xFF_050505] {
            let mut px = vec![band; w * h];
            {
                let mut c = Canvas::new(&mut px, w, h);
                draw_over(&mut c, RectF::new(24.0, 12.0, 107.0, 36.0), 18.0, GlassProfile::default(), true, 1.0, band, CapsuleKind::Glass);
            }
            let want_rgb = super::super::material::apple_glass_face_over(band, super::super::material::Tune::DEFAULT);
            let fill = at(&px, 34);
            for k in 0..3 {
                let want = want_rgb[k].round() as i32;
                assert!((fill[k] - want).abs() <= 2, "band {band:08X} fill {fill:?}, want ~{want}");
            }
            let top = at(&px, 12);
            let foot = at(&px, 47);
            assert!(top.iter().zip(fill).any(|(&t, f)| t > f + 12), "band {band:08X} crown rim over fill {fill:?}: {top:?}");
            assert!(foot.iter().zip(fill).any(|(&t, f)| t > f + 12), "band {band:08X} foot rim over fill {fill:?}: {foot:?}");
            // The foot is light over the fill, not a raw band bleed: its channels stay at or above
            // the fill's in the dominant direction (a tinted glass foot is never darker than the fill).
            let lighter = (0..3).filter(|&k| foot[k] >= fill[k] - 2).count();
            assert!(lighter >= 2, "band {band:08X} foot stays light over the fill: {foot:?} vs {fill:?}");
        }
    }

    /// Safari 27.2's dark end-cap edge over every backdrop the corner captures cover: the
    /// outermost flank pixel is the backdrop darkened by `α·mean(backdrop)` (the 4K law, hue
    /// kept; half strength past chroma 40 on coloured pages), the pixel just outside stays the
    /// band, the fill just inside is untouched, and the darkening lives on the flank (mid-height),
    /// not on the upper/lower shoulders. Neutral pages (white, light grey, amber) fall back to
    /// the neutral ground 29 in dark appearance and take its edge.
    #[test]
    fn dark_flanks_follow_every_backdrop_without_a_black_ring() {
        let (w, h) = (140usize, 52usize);
        let cases: [(&str, u32); 12] = [
            ("black5", 0xFF_050505),
            ("navy021", 0xFF_151E2A),
            ("navy_current", 0xFF_1E1E2C),
            ("grey57", 0xFF_393939),
            ("grey88", 0xFF_58595E),
            ("red224", 0xFF_E02020),
            ("blue31", 0xFF_1F55E0),
            ("green15", 0xFF_0FA36B),
            ("neutral29", 0xFF_1D1D1D),
            ("white", 0xFF_1D1D1D),
            ("lightgray", 0xFF_1D1D1D),
            ("amber240", 0xFF_1D1D1D),
        ];
        for (name, band) in cases {
            let mut px = vec![band; w * h];
            {
                let mut c = Canvas::new(&mut px, w, h);
                // The Back/Forward capsule at its live 75×36 size; row 26 is its mid-height.
                draw_over(&mut c, RectF::new(24.0, 8.0, 75.0, 36.0), 18.0, GlassProfile::default(), true, 1.0, band, CapsuleKind::Glass);
            }
            let at = |x: usize, y: usize| {
                let p = px[y * w + x];
                [((p >> 16) & 0xFF) as i32, ((p >> 8) & 0xFF) as i32, (p & 0xFF) as i32]
            };
            // Apple `darkSpecular` (`effectOffset=-1.0` DIP -> `x = 23` outer 1-DIP bevel,
            // `colorBias=-0.25`): smoothly darkens the flank below the band while preserving hue.
            let edge = at(23, 26);
            let band_rgb = [((band >> 16) & 0xFF) as i32, ((band >> 8) & 0xFF) as i32, (band & 0xFF) as i32];
            let fill = at(30, 26);
            let luma = |c: [i32; 3]| c[0] + c[1] + c[2];
            assert!(
                luma(edge) < luma(band_rgb) && luma(edge) < luma(fill) - 40,
                "{name}: flank {edge:?} must darken below band {band_rgb:?} and face {fill:?}"
            );
            // Coloured pages preserve their dominant channel (no harsh black ring on red/blue/green).
            if band_rgb[0] > 200 {
                assert!(edge[0] > edge[1] + 100, "{name}: red flank keeps red hue: {edge:?}");
            }
            if band_rgb[2] > 200 {
                assert!(edge[2] > edge[0] + 100, "{name}: blue flank keeps blue hue: {edge:?}");
            }
            // Beyond the 1-DIP outer bevel stays pure band; the flat top keeps its bright rim.
            assert_eq!(at(21, 26), band_rgb, "{name}: beyond the 1-DIP flank");
            let top = at(61, 8)[1].max(at(61, 43)[1]);
            assert!(top > 20, "{name}: the rim stays on the flat top/foot: {top}");
        }
        // Apple `darkSpecular` angular lobe (`angle=90 deg, spread=75 deg, Schlick k=0.5`):
        // peaks at the side apex (90 deg), falls smoothly toward the shoulders, zero on the flats.
        let at_phi = |deg: f32| {
            let side = deg.to_radians().sin().abs();
            super::super::material::dark_specular_lobe(0.25, 1.0, 0.25, side, super::super::material::DARK_SPECULAR_SPREAD_COS)
        };
        assert!(at_phi(90.0) > 0.70, "apex: {}", at_phi(90.0));
        assert!(at_phi(75.0) > at_phi(60.0) && at_phi(60.0) > at_phi(30.0), "monotonic falloff");
        assert_eq!(at_phi(0.0), 0.0, "zero on flat top");
        assert_eq!(at_phi(180.0), 0.0, "zero on flat foot");
        assert!((at_phi(75.0) - at_phi(105.0)).abs() < 1e-4, "symmetric upper/lower flank");
        // Light keeps its measured white glass: the lateral outline there is a light contour,
        // never a dark end-cap edge.
        for band in [0xFF_FFFFFFu32, 0xFF_FAFAFA, 0xFF_FEF6FF] {
            let mut px = vec![band; w * h];
            {
                let mut c = Canvas::new(&mut px, w, h);
                draw_over(&mut c, RectF::new(24.0, 8.0, 75.0, 36.0), 18.0, GlassProfile::default(), false, 1.0, band, CapsuleKind::Glass);
            }
            let p = px[26 * w + 24];
            assert!(((p >> 16) & 0xFF) > 190, "light flank stays light on {band:08X}: {p:08X}");
        }
    }

    /// Renders the 12 corner-capture backdrops as 1371×52 PPM strips (same layout as the before
    /// captures: Back/Forward 75×36 at x=168 y=8, field 562×36 at x=404, trailing 114×36 at
    /// x=1252) for the before/after board. Run with
    /// `cargo test -p platform-windows --lib dark_flank_board_frames -- --ignored --nocapture`.
    #[test]
    #[ignore = "dark flank board frames"]
    fn dark_flank_board_frames() {
        let dir = std::env::temp_dir().join("mako-quality").join("dark-flank").join("frames");
        std::fs::create_dir_all(&dir).unwrap();
        let cases: [(&str, u32); 12] = [
            ("black5", 0xFF_050505),
            ("navy021", 0xFF_151E2A),
            ("navy_current", 0xFF_1E1E2C),
            ("grey57", 0xFF_393939),
            ("grey88", 0xFF_58595E),
            ("red224", 0xFF_E02020),
            ("blue31", 0xFF_1F55E0),
            ("green15", 0xFF_0FA36B),
            ("neutral29", 0xFF_1D1D1D),
            ("white", 0xFF_1D1D1D),
            ("lightgray", 0xFF_1D1D1D),
            ("amber240", 0xFF_1D1D1D),
        ];
        let (w, h) = (1371usize, 52usize);
        for (name, band) in cases {
            let mut px = vec![band; w * h];
            {
                let mut c = Canvas::new(&mut px, w, h);
                let g = GlassProfile::default();
                draw_over(&mut c, RectF::new(168.0, 8.0, 75.0, 36.0), 18.0, g, true, 1.0, band, CapsuleKind::Glass);
                draw_over(&mut c, RectF::new(404.0, 8.0, 562.0, 36.0), 18.0, g, true, 1.0, band, CapsuleKind::Glass);
                draw_over(&mut c, RectF::new(1252.0, 8.0, 114.0, 36.0), 18.0, g, true, 1.0, band, CapsuleKind::Trailing);
            }
            let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
            for p in &px {
                out.extend_from_slice(&[((p >> 16) & 0xFF) as u8, ((p >> 8) & 0xFF) as u8, (p & 0xFF) as u8]);
            }
            std::fs::write(dir.join(format!("{name}.ppm")), out).unwrap();
            println!("wrote {}", dir.join(format!("{name}.ppm")).display());
        }
    }

}
