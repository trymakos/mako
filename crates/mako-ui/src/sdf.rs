//! Canonical signed-distance primitives and bounded glyph mask cache.

use std::collections::HashMap;
use std::hash::Hash;

use tidal_glass::math::{Vec2, sdf_continuous_rect, sdf_continuous_rect_with_grad};

use crate::geom::RectF;

/// Signed distance from `(px, py)` to a continuous rounded rectangle (negative inside) with the
/// outward unit normal of the nearest edge. Full capsules and circles automatically keep exact
/// circular arcs.
#[inline]
pub fn rounded_rect_sdf(px: f32, py: f32, rect: RectF, radius: f32) -> (f32, f32, f32) {
    let (distance, normal) = sdf_continuous_rect_with_grad(
        Vec2::new(px - rect.center_x(), py - rect.center_y()),
        Vec2::new(rect.width * 0.5, rect.height * 0.5),
        radius,
    );
    (distance, normal.x, normal.y)
}

/// The Apple continuous-corner extension (`CoreGraphics` + `QuartzCore::supercircle_sdf`): a corner
/// leaves the straight edge at `E * r` instead of `r`.
pub const APPLE_CONTINUOUS_E: f32 = 1.528_665;
const APPLE_INV_E: f32 = 0.654_166;
const APPLE_ONE_MINUS_INV_E: f32 = 0.345_834;
const APPLE_E_MINUS_1: f32 = 0.528_665;

/// Exact macOS 27.2 `QuartzCore::supercircle_sdf` distance in the first quadrant (`ax, ay >= 0`),
/// with independent horizontal (`kx`) and vertical (`ky`) circularity weights.
///
/// Verified against both CPU `CA::OGL::SW::supercircle_sdf_sampler` and GPU Metal AIR 2.9
/// `CA::OGL::Metal::ShaderUtils_<float>::supercircle_sdf`:
/// - On a capsule (`r = H/2`, `W >= E*H`): `ky = 1` (pure circular ends, zero flat vertical wall)
///   and `kx = 0` (G2 continuous shoulders departing the top/bottom at `E * r`).
/// - On a circle (`W = H = 2*r`): `kx = ky = 1` (exact circle to `< 0.0001 px`).
/// - On narrow pills (`H < W < E*H`): smooth continuous morph `kx ∈ (0, 1)`, `ky = 1`.
#[inline]
fn apple_supercircle_dist_q1(
    ax: f32,
    ay: f32,
    half_x: f32,
    half_y: f32,
    r: f32,
    kx: f32,
    ky: f32,
) -> f32 {
    if r <= 1e-4 {
        let dx = ax - half_x;
        let dy = ay - half_y;
        return dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0);
    }
    let er = APPLE_CONTINUOUS_E * r;
    let eff_r = er + (r - er) * kx.max(ky);
    let inner_x = ax - half_x + eff_r;
    let inner_y = ay - half_y + eff_r;
    let d_core = inner_x.max(inner_y).min(0.0);

    let qx = ((ax - half_x + er) / er).max(0.0);
    let qy = ((ay - half_y + er) / er).max(0.0);
    let len = length(qx, qy);
    let qmax = qx.max(qy);
    let t = if qmax == 0.0 {
        0.0
    } else {
        (qx.min(qy) / qmax).clamp(0.0, 1.0)
    };
    let p_t = (((-0.926_054 * t + 3.156_01) * t - 3.641_22) * t + 1.268_03) * t + 0.268_531;
    let d_cont = len + 1.0 - 1.0 / (1.0 - len.clamp(0.0, 1.0) * t * t * p_t);

    let cx = (APPLE_CONTINUOUS_E * qx - APPLE_E_MINUS_1).max(0.0);
    let cy = (APPLE_CONTINUOUS_E * qy - APPLE_E_MINUS_1).max(0.0);
    let d_circ = APPLE_INV_E * length(cx, cy) + APPLE_ONE_MINUS_INV_E;

    let s = if qy > qx { 1.0 } else { -1.0 };
    let w = (0.5 - s + s * t).clamp(0.0, 1.0);
    let dx_mix = d_cont + (d_circ - d_cont) * kx;
    let dy_mix = d_cont + (d_circ - d_cont) * ky;
    let d_mix = dx_mix + (dy_mix - dx_mix) * w;

    d_core + er * (d_mix - 1.0)
}

/// `x.hypot(y)` for lengths of a few thousand pixels at most, which cannot overflow: the library's
/// call took a seventh of the time of a frame of Sonari's toolbar.
#[inline]
fn length(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

/// Signed distance to Apple's exact `QuartzCore::supercircle_sdf` continuous rounded rectangle
/// (negative inside), with independent X and Y circularity weights.
#[inline]
pub fn apple_supercircle_dist(px: f32, py: f32, rect: RectF, radius: f32) -> f32 {
    let half_x = (rect.width * 0.5).max(0.0);
    let half_y = (rect.height * 0.5).max(0.0);
    let r = radius.clamp(0.0, half_x.min(half_y));
    let (kx, ky) = if r > 1e-4 {
        (
            ((APPLE_CONTINUOUS_E - half_x / r) / APPLE_E_MINUS_1).clamp(0.0, 1.0),
            ((APPLE_CONTINUOUS_E - half_y / r) / APPLE_E_MINUS_1).clamp(0.0, 1.0),
        )
    } else {
        (0.0, 0.0)
    };
    apple_supercircle_dist_q1(
        (px - rect.center_x()).abs(),
        (py - rect.center_y()).abs(),
        half_x,
        half_y,
        r,
        kx,
        ky,
    )
}

/// Signed distance and outward unit normal to Apple's exact `QuartzCore::supercircle_sdf`
/// continuous rounded rectangle (negative inside).
#[inline]
pub fn apple_supercircle_sdf(px: f32, py: f32, rect: RectF, radius: f32) -> (f32, f32, f32) {
    let half_x = (rect.width * 0.5).max(0.0);
    let half_y = (rect.height * 0.5).max(0.0);
    let r = radius.clamp(0.0, half_x.min(half_y));
    let x = px - rect.center_x();
    let y = py - rect.center_y();
    let (ax, ay) = (x.abs(), y.abs());
    let (sx, sy) = (if x < 0.0 { -1.0 } else { 1.0 }, if y < 0.0 { -1.0 } else { 1.0 });

    if r <= 1e-4 {
        let dx = ax - half_x;
        let dy = ay - half_y;
        let d = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0);
        let (nx, ny) = if dx > 0.0 || dy > 0.0 {
            let ox = dx.max(0.0);
            let oy = dy.max(0.0);
            let l = ox.hypot(oy).max(1e-6);
            (sx * ox / l, sy * oy / l)
        } else if dx > dy {
            (sx, 0.0)
        } else {
            (0.0, sy)
        };
        return (d, nx, ny);
    }

    let kx = ((APPLE_CONTINUOUS_E - half_x / r) / APPLE_E_MINUS_1).clamp(0.0, 1.0);
    let ky = ((APPLE_CONTINUOUS_E - half_y / r) / APPLE_E_MINUS_1).clamp(0.0, 1.0);
    let er = APPLE_CONTINUOUS_E * r;

    // Fast path along the flat top/bottom core (outside both corner spans horizontally).
    if half_x - ax >= er && ky >= 0.9999 {
        return (ay - half_y, 0.0, sy);
    }
    if half_x - ax >= er && half_y - ay < er && (half_y - ay) <= (half_x - ax) {
        return (ay - half_y, 0.0, sy);
    }

    let d = apple_supercircle_dist_q1(ax, ay, half_x, half_y, r, kx, ky);
    // Smooth outward unit normal via signed central difference (mirrors QuartzCore's SDF gradient
    // pass without texture quantization or seam kinks at `|x| = half_x - r`).
    let eps = (0.002 * r).max(1e-3);
    let gx = apple_supercircle_dist_q1((x + eps).abs(), ay, half_x, half_y, r, kx, ky)
        - apple_supercircle_dist_q1((x - eps).abs(), ay, half_x, half_y, r, kx, ky);
    let gy = apple_supercircle_dist_q1(ax, (y + eps).abs(), half_x, half_y, r, kx, ky)
        - apple_supercircle_dist_q1(ax, (y - eps).abs(), half_x, half_y, r, kx, ky);
    let gl = length(gx, gy);
    if gl > 1e-6 {
        (d, gx / gl, gy / gl)
    } else if half_x - ax < half_y - ay {
        (d, sx, 0.0)
    } else {
        (d, 0.0, sy)
    }
}

/// Blends an SDF outward unit normal with the inscribed oval radial normal, matching
/// `QuartzCore::supercircle_sdf` and `RenderBox::ovalizeGradient_v1`.
#[inline]
pub fn ovalize_gradient(
    nx: f32,
    ny: f32,
    px: f32,
    py: f32,
    rect: RectF,
    ovalization: f32,
) -> (f32, f32) {
    let k = ovalization.clamp(0.0, 1.0);
    if k <= 1e-5 {
        return (nx, ny);
    }
    let half_x = (rect.width * 0.5).max(1e-4);
    let half_y = (rect.height * 0.5).max(1e-4);
    let ox = px - rect.center_x();
    let oy = (py - rect.center_y()) * (half_x / half_y);
    let ol = ox.hypot(oy);
    if ol <= 1e-6 {
        return (nx, ny);
    }
    let mx = nx + (ox / ol - nx) * k;
    let my = ny + (oy / ol - ny) * k;
    let ml = mx.hypot(my);
    if ml > 1e-6 { (mx / ml, my / ml) } else { (nx, ny) }
}

/// Whether `rect` is a pill (wider than a disk) that takes Apple's continuous-shoulder capsule SDF.
/// Square/round buttons (`width <= 1.1 * height`) keep the disk path (`is_disk`); narrower pills
/// (`height * 1.1 < width < E * height`) smoothly interpolate `kx` from `1 -> 0` with zero pop.
pub fn apple_pill_eligible(rect: RectF) -> bool {
    rect.height > 0.0 && rect.width > rect.height * 1.1
}

/// Horizontal reach of one continuous-corner shoulder on an Apple pill, in DIPs.
pub fn apple_pill_span(rect: RectF) -> f32 {
    (APPLE_CONTINUOUS_E * rect.height * 0.5).min(rect.width * 0.5)
}

/// Signed distance and outward unit normal to Apple's continuous-corner pill (negative inside),
/// using `QuartzCore::supercircle_sdf` with `r = height / 2`: pure circular end caps (`ky = 1`)
/// joined smoothly to G2 continuous shoulders (`E = 1.528665`).
#[inline]
pub fn apple_pill_sdf(px: f32, py: f32, rect: RectF) -> (f32, f32, f32) {
    apple_supercircle_sdf(px, py, rect, rect.height * 0.5)
}

/// The distance of [`apple_pill_sdf`] alone: a fifth of its cost, as the normal takes four more.
#[inline]
pub fn apple_pill_dist(px: f32, py: f32, rect: RectF) -> f32 {
    let (half_x, half_y) = (rect.width * 0.5, rect.height * 0.5);
    let r = half_y.min(half_x);
    if r <= 1e-4 {
        return apple_pill_sdf(px, py, rect).0;
    }
    let (ax, ay) = ((px - rect.center_x()).abs(), (py - rect.center_y()).abs());
    let (kx, ky) = (
        ((APPLE_CONTINUOUS_E - half_x / r) / APPLE_E_MINUS_1).clamp(0.0, 1.0),
        ((APPLE_CONTINUOUS_E - half_y / r) / APPLE_E_MINUS_1).clamp(0.0, 1.0),
    );
    // Along the flat top and foot, as there.
    let er = APPLE_CONTINUOUS_E * r;
    if half_x - ax >= er && (ky >= 0.9999 || half_y - ay < er && half_y - ay <= half_x - ax) {
        return ay - half_y;
    }
    apple_supercircle_dist_q1(ax, ay, half_x, half_y, r, kx, ky)
}

/// How much of the pixel whose middle is given is within the pill, from 0 to 1: what
/// [`apple_pill_dist`] says of it, not worked out for what is well inside or well outside.
#[inline]
pub fn apple_pill_coverage(px: f32, py: f32, rect: RectF) -> f32 {
    // The pill lies within the one with round ends and comes nowhere further from it than a tenth of
    // its radius.
    let r = rect.height * 0.5;
    let (dx, dy) = (((px - rect.center_x()).abs() - (rect.width * 0.5 - r)).max(0.0), (py - rect.center_y()).abs());
    let (far, inner) = (dx * dx + dy * dy, (r * 0.9 - 1.0).max(0.0));
    if far <= inner * inner {
        return 1.0;
    }
    if far >= (r + 1.0) * (r + 1.0) {
        return 0.0;
    }
    (0.5 - apple_pill_dist(px, py, rect)).clamp(0.0, 1.0)
}

/// Rasterizes a white alpha mask, `size` pixels a side (`8..=64`), from `distance(x, y, stroke)`:
/// the signed distance to the glyph at a point of the square `-1..=1`, with stroke half-width in
/// the same units.
pub fn glyph_mask(size: u32, distance: impl Fn(f32, f32, f32) -> f32) -> Vec<u8> {
    let side = size.clamp(8, 64) as f32;
    let mut mask = vec![0u8; side as usize * side as usize];
    let stroke = (side * 0.085).clamp(1.0, 2.1) / (side * 0.5);

    for y in 0..side as usize {
        let ny = ((y as f32 + 0.5) / side) * 2.0 - 1.0;
        for x in 0..side as usize {
            let nx = ((x as f32 + 0.5) / side) * 2.0 - 1.0;
            let distance = distance(nx, ny, stroke);
            let coverage = (0.5 - distance * (side * 0.5)).clamp(0.0, 1.0);
            mask[y * side as usize + x] = (coverage * 255.0 + 0.5) as u8;
        }
    }
    mask
}

/// Signed distance to a line segment `[(ax, ay), (bx, by)]`.
#[inline]
pub fn segment(x: f32, y: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = x - ax;
    let pay = y - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let len = (bax * bax + bay * bay).max(1e-6);
    let h = ((pax * bax + pay * bay) / len).clamp(0.0, 1.0);
    ((pax - bax * h).powi(2) + (pay - bay * h).powi(2)).sqrt()
}

/// Signed distance to a circle centered at the origin.
#[inline]
pub fn circle(x: f32, y: f32, radius: f32) -> f32 {
    (x * x + y * y).sqrt() - radius
}

/// Signed distance to an outline ring centered at the origin.
#[inline]
pub fn ring(x: f32, y: f32, radius: f32, stroke: f32) -> f32 {
    ((x * x + y * y).sqrt() - radius).abs() - stroke
}

/// Signed distance to a centered continuous squircle rounded box.
#[inline]
pub fn rounded_box(x: f32, y: f32, half_x: f32, half_y: f32, radius: f32) -> f32 {
    sdf_continuous_rect(Vec2::new(x, y), Vec2::new(half_x, half_y), radius)
}

/// Signed distance to a centered rounded box outline.
#[inline]
pub fn rounded_box_outline(
    x: f32,
    y: f32,
    half_x: f32,
    half_y: f32,
    radius: f32,
    stroke: f32,
) -> f32 {
    rounded_box(x, y, half_x, half_y, radius).abs() - stroke
}

/// Signed distance to a simple closed polygon (negative inside, positive outside).
pub fn polygon(x: f32, y: f32, vertices: &[(f32, f32)]) -> f32 {
    if vertices.len() < 3 {
        return 1.0;
    }
    let mut dist = f32::MAX;
    let mut inside = false;
    let mut prev = *vertices.last().unwrap();
    for &curr in vertices {
        dist = dist.min(segment(x, y, prev.0, prev.1, curr.0, curr.1));
        if (curr.1 > y) != (prev.1 > y) {
            let hit_x = prev.0 + (y - prev.1) * (curr.0 - prev.0) / (curr.1 - prev.1);
            if x < hit_x {
                inside = !inside;
            }
        }
        prev = curr;
    }
    if inside { -dist } else { dist }
}

/// Bounded cache of procedural alpha masks keyed by `(K, size_px)`.
pub struct GlyphCache<K> {
    entries: HashMap<(K, u32), Vec<u8>>,
    max_entries: usize,
}

impl<K> Default for GlyphCache<K> {
    fn default() -> Self {
        Self::new(256)
    }
}

impl<K> GlyphCache<K> {
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: HashMap::new(),
            max_entries: max_entries.max(16),
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

impl<K: Eq + Hash + Copy> GlyphCache<K> {
    pub fn get_or_insert_with(
        &mut self,
        key: K,
        size: u32,
        rasterize: impl FnOnce(K, u32) -> Vec<u8>,
    ) -> &[u8] {
        let clamped = size.clamp(6, 128);
        let cache_key = (key, clamped);
        if !self.entries.contains_key(&cache_key) {
            if self.entries.len() >= self.max_entries {
                self.entries.clear();
            }
            let mask = rasterize(key, clamped);
            self.entries.insert(cache_key, mask);
        }
        &self.entries[&cache_key]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is had for less is what the whole of it says, in pills short and long, small and large,
    /// on whole pixels and between them.
    #[test]
    fn the_distance_and_the_coverage_alone_are_those_of_the_whole() {
        for height in [12.0f32, 27.0, 31.0, 36.5, 72.0] {
            for wide in [1.11f32, 1.3, 1.6, 2.2, 5.0] {
                let rect = RectF::new(4.3, 5.0, height * wide, height);
                for y in 0..(height * 2.0) as usize + 20 {
                    for x in 0..(rect.width * 2.0) as usize + 20 {
                        let (px, py) = (x as f32 * 0.5 + 0.25, y as f32 * 0.5 + 0.25);
                        let whole = apple_pill_sdf(px, py, rect).0;
                        assert_eq!(apple_pill_dist(px, py, rect), whole, "{px}, {py} of {rect:?}");
                        let much = (0.5 - whole).clamp(0.0, 1.0);
                        assert_eq!(apple_pill_coverage(px, py, rect), much, "{px}, {py} of {rect:?}: {whole}");
                    }
                }
            }
        }
    }

    #[test]
    fn glyph_cache_reuses_and_bounds_entries() {
        let mut cache = GlyphCache::new(16);
        let mut calls = 0u32;
        let m1 = cache
            .get_or_insert_with(1u8, 16, |_, sz| {
                calls += 1;
                glyph_mask(sz, |x, y, _| circle(x, y, 0.5))
            })
            .to_vec();
        let m2 = cache
            .get_or_insert_with(1u8, 16, |_, sz| {
                calls += 1;
                glyph_mask(sz, |x, y, _| circle(x, y, 0.5))
            })
            .to_vec();
        assert_eq!(calls, 1);
        assert_eq!(m1, m2);
        assert!(m1.iter().any(|&a| a > 200));
    }

    #[test]
    fn polygon_sign_is_negative_inside_triangle() {
        let tri = [(0.0, -0.5), (0.5, 0.5), (-0.5, 0.5)];
        assert!(polygon(0.0, 0.1, &tri) < 0.0);
        assert!(polygon(0.9, 0.9, &tri) > 0.0);
    }

    #[test]
    fn apple_pill_has_continuous_shoulders_and_a_tapered_top() {
        let rect = RectF::new(0.0, 0.0, 72.0, 36.0);
        assert!(apple_pill_eligible(rect));
        assert!((apple_pill_sdf(36.0, 18.0, rect).0 + 18.0).abs() < 0.01);
        // Near the crown Apple's continuous corner curves in earlier than a stadium (`kx = 0`,
        // `E = 1.528665`), while keeping a true semicircle at the vertical end cap (`ky = 1`).
        assert!(rounded_rect_sdf(36.0 + 20.5, 0.25, rect, 18.0).0 < 0.0);
        assert!(rounded_rect_sdf(36.0 + 20.5, 0.25, rect, 16.92).0 < 0.0);
        assert!(apple_pill_sdf(36.0 + 20.5, 0.25, rect).0 > 0.0);
        assert!(apple_pill_sdf(36.0 + 10.0, 0.25, rect).0 < 0.0);
        let (_, nx, ny) = apple_pill_sdf(36.0, 0.0, rect);
        assert!(ny < -0.99 && nx.abs() < 0.02);
        let (_, _, ny) = apple_pill_sdf(36.0, 36.0, rect);
        assert!(ny > 0.99);
        // Side apex sits at exact `d == 0` with horizontal outward normal (no -0.37 px shrink).
        let (tip_d, tip_nx, tip_ny) = apple_pill_sdf(72.0, 18.0, rect);
        assert!(tip_d.abs() < 1e-3, "exact right tip: d={tip_d}");
        assert!(tip_nx > 0.99 && tip_ny.abs() < 0.02, "outward right normal: ({tip_nx}, {tip_ny})");
        // Pure semicircle end cap (`ky = 1`): no straight vertical side wall! At `y = 14` (4 DIP
        // above mid-line), a true circle of r=18 is inset by `18 - sqrt(18^2 - 4^2) ≈ 0.450 px`.
        let (d_near_tip, _, _) = apple_pill_sdf(72.0, 14.0, rect);
        assert!(d_near_tip > 0.35 && d_near_tip < 0.55, "true circular cap (not flat vertical wall): d={d_near_tip}");
        // Above the flat top outside the straight span, the nearest point is the shoulder.
        assert!(apple_pill_sdf(62.0, -1.0, rect).0 > 0.5, "above the right shoulder is outside");
        assert!(apple_pill_sdf(10.0, -1.0, rect).0 > 0.5, "above the left shoulder is outside");
        assert!(apple_pill_sdf(36.0, -1.0, rect).0 > 0.99, "above the flat top is one DIP out");
        assert!(apple_pill_sdf(36.0, 37.0, rect).0 > 0.99, "below the flat foot is one DIP out");
        // Exact circle on a 36x36 disk (`kx = ky = 1`).
        let disk = RectF::new(0.0, 0.0, 36.0, 36.0);
        assert!(!apple_pill_eligible(disk), "a square disk stays on the disk path");
        let diag = 18.0 + 18.0 * std::f32::consts::FRAC_1_SQRT_2;
        let (d_circ, cnx, cny) = apple_supercircle_sdf(diag, diag, disk, 18.0);
        assert!(d_circ.abs() < 0.01, "exact 45-deg circle: d={d_circ}");
        assert!((cnx - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.01 && (cny - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.01);
        // Narrow animating pill (`48x36`) smoothly interpolates `kx` without falling back to squircle.
        let narrow = RectF::new(0.0, 0.0, 48.0, 36.0);
        assert!(apple_pill_eligible(narrow));
        assert!(apple_pill_sdf(48.0, 18.0, narrow).0.abs() < 1e-3);
    }
}
