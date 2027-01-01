//! What a site's icon needs under it to be seen: many are a white sign on nothing, which is lost on
//! a white tile, or a black one, lost on a dark bar.

use mako_ui::canvas::Canvas;
use mako_ui::color::with_alpha;
use mako_ui::geom::RectF;
use shell_core::IconBitmap;

/// The plates such a sign is put on.
pub(super) const PALE: u32 = 0xFF_FFFFFF;
pub(super) const DEEP: u32 = 0xFF_1C1C1E;

/// What an icon is made of, as far as what is under it matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Made {
    /// Drawn to its corners, or to round ones of its own: it is a tile by itself.
    Whole,
    /// A sign on nothing, nearly all of it white.
    White,
    /// The same, nearly black.
    Black,
    /// Any other, which is seen on both.
    Coloured,
}

/// Up to this many points each way are looked at: enough for a sign, whatever its size.
const LOOKED_AT: usize = 24;
/// How much of a sign is of one tone when it is said to be.
const NEARLY_ALL: f32 = 0.92;

pub(super) fn made(icon: &IconBitmap) -> Made {
    let (w, h) = (icon.width as usize, icon.height as usize);
    if w == 0 || h == 0 || icon.bgra_premul.len() < w * h {
        return Made::Coloured;
    }
    let is_there = |x: usize, y: usize| icon.bgra_premul[y * w + x] >> 24 > 0xF0;
    let (right, foot) = (w - 1, h - 1);
    let corners = [(0, 0), (right, 0), (0, foot), (right, foot)].map(|(x, y)| is_there(x, y));
    // With round corners the sides are there at a third and at two, which those of a circle are not
    // (`safari_transparencyAnalysisResult` of Safari 27.2).
    let sides = || [right / 3, right * 2 / 3].iter().all(|&x| is_there(x, 0) && is_there(x, foot)) && [foot / 3, foot * 2 / 3].iter().all(|&y| is_there(0, y) && is_there(right, y));
    if corners == [true; 4] || (corners == [false; 4] && w > 16 && h > 16 && sides()) {
        return Made::Whole;
    }
    let (mut seen, mut white, mut black) = (0.0f32, 0.0f32, 0.0f32);
    for y in (0..h).step_by(h.div_ceil(LOOKED_AT)) {
        for x in (0..w).step_by(w.div_ceil(LOOKED_AT)) {
            let argb = icon.bgra_premul[y * w + x];
            let alpha = (argb >> 24) as f32;
            if alpha < 24.0 {
                continue;
            }
            let channel = |at: u32| ((argb >> at) & 255) as f32 / alpha;
            let (r, g, b) = (channel(16), channel(8), channel(0));
            seen += alpha;
            if r.min(g).min(b) > 0.86 {
                white += alpha;
            } else if r.max(g).max(b) < 0.2 {
                black += alpha;
            }
        }
    }
    if seen <= 0.0 {
        Made::Coloured
    } else if white >= seen * NEARLY_ALL {
        Made::White
    } else if black >= seen * NEARLY_ALL {
        Made::Black
    } else {
        Made::Coloured
    }
}

/// The plate a sign needs where all is `dark`, or light; none when it is seen as it is.
pub(super) fn plate(icon: &IconBitmap, dark: bool) -> Option<u32> {
    match made(icon) {
        Made::White if !dark => Some(DEEP),
        Made::Black if dark => Some(PALE),
        _ => None,
    }
}

/// The colour an icon is known by, that of a site's letter when its icon is too small to be shown: of
/// the eight shades of each of red, green and blue, the ones that most of its points have, and their
/// average. Black and white do not count (`WBSSiteIconKeyColorExtractor` of Safari 27.2). None when
/// it has no other.
pub(super) fn key_colour(icon: &IconBitmap) -> Option<u32> {
    let mut shades = vec![(0u32, [0.0f32; 4]); 512];
    for &argb in &icon.bgra_premul {
        let alpha = argb >> 24;
        if alpha < 10 {
            continue;
        }
        let of = |at: u32| (((argb >> at) & 255) as f32 * 255.0 / alpha as f32).min(255.0);
        let (r, g, b) = (of(16), of(8), of(0));
        let (count, sum) = &mut shades[(r as usize >> 5) * 64 + (g as usize >> 5) * 8 + (b as usize >> 5)];
        *count += 1;
        for (all, one) in sum.iter_mut().zip([r, g, b, alpha as f32]) {
            *all += one;
        }
    }
    let none = (0, [0.0; 4]);
    let (count, sum) = shades[1..511].iter().fold(none, |most, one| if one.0 > most.0 { *one } else { most });
    if count == 0 {
        return None;
    }
    let [r, g, b, a] = sum.map(|all| all / (count as f32 * 255.0));
    let of = |channel: f32, at: u32| ((channel * a * 255.0).round() as u32) << at;
    Some(0xFF00_0000 | of(r, 16) | of(g, 8) | of(b, 0))
}

/// Draws `icon` in `rect` on what is `dark` or light, on a plate of its own when it needs one.
/// `moves`: it is on its way, between two pixels.
pub(super) fn draw(canvas: &mut Canvas<'_>, icon: &IconBitmap, rect: RectF, dark: bool, opacity: f32, moves: bool) {
    let inner = match plate(icon, dark) {
        Some(plate) => {
            canvas.fill_rounded_rect(rect, rect.height * 0.22, with_alpha(plate, opacity));
            let less = rect.width * 0.14;
            RectF::new(rect.x + less, rect.y + less, rect.width - less * 2.0, rect.height - less * 2.0)
        }
        None => rect,
    };
    if moves {
        canvas.blit_bitmap_between(icon, inner, opacity);
    } else {
        canvas.blit_bitmap(icon, inner, opacity);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sign of `argb` in the middle of `side` by `side` pixels of nothing.
    fn sign(side: u32, argb: u32) -> IconBitmap {
        let inside = side / 4..side * 3 / 4;
        let bgra_premul = (0..side * side).map(|at| if inside.contains(&(at % side)) && inside.contains(&(at / side)) { argb } else { 0 }).collect();
        IconBitmap { width: side, height: side, bgra_premul }
    }

    #[test]
    fn a_white_sign_is_told_from_the_others_at_any_size() {
        for side in [16, 32, 64, 256] {
            assert_eq!(made(&sign(side, 0xFF_FFFFFF)), Made::White, "{side}");
            // Half of it seen: premultiplied, white is no lighter than a grey.
            assert_eq!(made(&sign(side, 0x80_808080)), Made::White, "{side}");
            assert_eq!(made(&sign(side, 0xFF_181717)), Made::Black, "{side}");
            assert_eq!(made(&sign(side, 0xFF_E01020)), Made::Coloured, "{side}");
        }
        let mut whole = sign(16, 0xFF_000000);
        whole.bgra_premul.fill(0xFF_FFFFFF);
        assert_eq!(made(&whole), Made::Whole, "a white tile with corners stays as its site drew it");
        assert_eq!(made(&IconBitmap { width: 0, height: 0, bgra_premul: Vec::new() }), Made::Coloured);
    }

    #[test]
    fn a_tile_with_round_corners_is_whole_and_a_circle_is_not() {
        let round = |side: u32, radius: f32| {
            let half = side as f32 * 0.5;
            let off = |at: u32| ((at as f32 + 0.5 - half).abs() - (half - radius)).max(0.0);
            let bgra_premul = (0..side * side).map(|at| if off(at % side).hypot(off(at / side)) <= radius { 0xFF_2050C0 } else { 0 }).collect();
            IconBitmap { width: side, height: side, bgra_premul }
        };
        assert_eq!(made(&round(144, 32.0)), Made::Whole);
        assert_eq!(made(&round(144, 72.0)), Made::Coloured);
        assert_eq!(made(&round(16, 3.0)), Made::Coloured, "too small to tell");
    }

    #[test]
    fn an_icon_is_known_by_the_colour_most_of_it_has() {
        assert_eq!(key_colour(&sign(16, 0xFF_E01020)), Some(0xFF_E01020));
        // Of two, the one there is more of; what is next to it in shade is part of it.
        let mut two = sign(16, 0xFF_E01020);
        two.bgra_premul[..3 * 16].fill(0xFF_2050C0);
        assert_eq!(key_colour(&two), Some(0xFF_E01020));
        two.bgra_premul[..5 * 16].fill(0xFF_2050C0);
        assert_eq!(key_colour(&two), Some(0xFF_2050C0));
        // Half there it is that much darker, as Safari has it.
        assert_eq!(key_colour(&sign(16, 0x80_700810)), Some(0xFF_700810));
        // Black, white and nothing are no colour.
        for ink in [0xFF_FFFFFF, 0xFF_000000, 0] {
            assert_eq!(key_colour(&sign(16, ink)), None);
        }
    }

    #[test]
    fn a_sign_is_seen_on_what_it_is_drawn_on() {
        for (ink, ground, dark) in [(0xFF_FFFFFF_u32, 0xFF_FFFFFF_u32, false), (0xFF_101010, 0xFF_141414, true)] {
            let mut pixels = vec![ground; 24 * 24];
            draw(&mut Canvas::new(&mut pixels, 24, 24), &sign(16, ink), RectF::new(4.0, 4.0, 16.0, 16.0), dark, 1.0, false);
            let light = |argb: u32| i32::try_from((argb >> 8) & 255).unwrap_or_default();
            let (middle, beside) = (pixels[12 * 24 + 12], pixels[12 * 24 + 6]);
            assert!((light(middle) - light(beside)).abs() > 150, "{middle:08x} on {beside:08x}");
        }
        assert_eq!(plate(&sign(16, 0xFF_FFFFFF), true), None, "white is seen in the dark as it is");
    }
}
