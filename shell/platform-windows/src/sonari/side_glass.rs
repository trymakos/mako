//! The glass of a capsule on the open sidebar. The sidebar is seen through, and only the compositor
//! knows what is behind the window: so the glass is worked out twice, over the sidebar with something
//! light behind it and with something dark. How far apart the two are is how much of what is behind
//! passes at each pixel, in the glass as in the sidebar round it.

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::geom::RectF;
use shell_core::GlassProfile;

use super::material::CapsuleKind;

/// What is behind the window in the two, light and dark: on each side of what most wallpapers are.
const BEHIND: [[u32; 2]; 2] = [[0xF0, 0x70], [0x90, 0x10]];

/// What a capsule's glass is drawn from: with the same it is the same, wherever on the sidebar it is.
#[derive(Clone, Copy, PartialEq)]
struct Key {
    /// Its size, and where in a pixel it starts.
    rect: RectF,
    sheet: u32,
    glass: GlassProfile,
    dark: bool,
    scale: f32,
}

/// A capsule's glass on the sidebar, with its margin round it. What is as the sidebar is 0.
pub(super) struct SideGlass {
    key: Key,
    margin: usize,
    width: usize,
    height: usize,
    pixels: Vec<u32>,
}

/// `sheet`, the sidebar's colour, over a grey of `behind`.
fn over(sheet: u32, behind: u32) -> u32 {
    let a = sheet >> 24;
    [16, 8, 0].iter().fold(0xFF00_0000, |all, &at| all | (((sheet >> at & 0xFF) * a + behind * (255 - a) + 127) / 255) << at)
}

/// The premultiplied pixel that is `light` over a grey of `behind[0]` and `dark` over one of `behind[1]`.
fn between(light: u32, dark: u32, behind: [u32; 2]) -> u32 {
    let channel = |c: u32, at: u32| (c >> at & 0xFF) as f32;
    let [far, near] = behind.map(|b| b as f32);
    let apart = [16, 8, 0].iter().map(|&at| channel(light, at) - channel(dark, at)).sum::<f32>() / 3.0;
    let passes = (apart / (far - near)).clamp(0.0, 1.0);
    let alpha = (255.0 * (1.0 - passes)).round();
    [16, 8, 0].iter().fold((alpha as u32) << 24, |all, &at| {
        let own = (channel(light, at) + channel(dark, at) - passes * (far + near)) * 0.5;
        all | (own.round().clamp(0.0, alpha) as u32) << at
    })
}

impl SideGlass {
    /// The glass of `rect` on a sidebar of colour `sheet`: `kept`, if it is of the same.
    pub(super) fn of(kept: &mut Option<Self>, rect: RectF, sheet: u32, glass: GlassProfile, dark: bool, s: f32) -> &Self {
        let key = Key { rect: RectF::new(rect.x.fract(), rect.y.fract(), rect.width, rect.height), sheet, glass, dark, scale: s };
        if kept.as_ref().is_some_and(|kept| kept.key != key) {
            *kept = None;
        }
        kept.get_or_insert_with(|| {
            let margin = (12.0 * s).ceil() as usize;
            let [width, height] = [rect.width, rect.height].map(|side| side.ceil() as usize + 1 + margin * 2);
            let at = RectF { x: key.rect.x + margin as f32, y: key.rect.y + margin as f32, ..key.rect };
            let behind = BEHIND[dark as usize];
            let grounds = behind.map(|behind| over(sheet, behind));
            let [light, mut pixels] = grounds.map(|ground| {
                let mut pixels = vec![ground; width * height];
                super::glass::capsule_over(&mut Canvas::new(&mut pixels, width, height), at, glass, dark, s, ground, CapsuleKind::Glass);
                pixels
            });
            for (own, &light) in pixels.iter_mut().zip(&light) {
                *own = if [light, *own] == grounds { 0 } else { between(light, *own, behind) };
            }
            Self { key, margin, width, height, pixels }
        })
    }

    /// Puts it on the sidebar where `rect` is, `shown` as much as that.
    pub(super) fn put(&self, canvas: &mut Canvas<'_>, rect: RectF, shown: f32) {
        let (left, top) = (rect.x.floor() as i32 - self.margin as i32, rect.y.floor() as i32 - self.margin as i32);
        let all = ClipRect { x0: left, y0: top, x1: left + self.width as i32, y1: top + self.height as i32 };
        let seen = canvas.clip.intersect(all).intersect(ClipRect::from_size(canvas.width, canvas.height));
        for y in seen.y0..seen.y1 {
            let from = (y - top) as usize * self.width;
            for x in seen.x0..seen.x1 {
                let own = self.pixels[from + (x - left) as usize];
                if own != 0 {
                    let at = &mut canvas.pixels[y as usize * canvas.width + x as usize];
                    *at = if shown >= 1.0 { own } else { super::scene::faded(*at, own, shown) };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mako_ui::color::straight_to_premul;

    /// How far the glass on a sidebar of `sheet` over a grey of `behind` is from the same glass drawn over
    /// what is seen there: in levels at the worst, and how much of it is more than 3 away.
    fn apart(sheet: u32, dark: bool, behind: u32, s: f32) -> (u32, f32) {
        let (w, h) = ((120.0 * s) as usize, (60.0 * s) as usize);
        let rect = RectF::new(24.0 * s, 12.0 * s, 72.0 * s, 36.0 * s);
        let glass = GlassProfile::default();
        let mut side = vec![straight_to_premul(sheet); w * h];
        SideGlass::of(&mut None, rect, sheet, glass, dark, s).put(&mut Canvas::new(&mut side, w, h), rect, 1.0);
        let ground = over(sheet, behind);
        let mut own = vec![ground; w * h];
        super::super::glass::capsule_over(&mut Canvas::new(&mut own, w, h), rect, glass, dark, s, ground, CapsuleKind::Glass);
        let off = side.iter().zip(&own).map(|(&p, &q)| {
            let through = behind * (255 - (p >> 24)) / 255;
            [16, 8, 0].map(|at| ((p >> at & 0xFF) + through).abs_diff(q >> at & 0xFF)).into_iter().max().unwrap()
        });
        let more = off.clone().filter(|&off| off > 3).count();
        (off.max().unwrap(), more as f32 / (72.0 * 36.0 * s * s))
    }

    #[test]
    fn what_is_behind_the_window_passes_through_the_glass_as_through_the_sidebar() {
        let mut wrong = Vec::new();
        for s in [1.0, 1.5, 2.0] {
            for (sheet, dark, behinds) in [(0xB4_E2E3E7, false, [0x90, 0xC0, 0xF0]), (0xB4_262627, true, [0x18, 0x40, 0x80])] {
                for behind in behinds {
                    // Only where the light at its edge is as white as can be is it not a straight line.
                    let (most, more) = apart(sheet, dark, behind, s);
                    if most > 12 || more > 0.08 {
                        wrong.push(format!("{sheet:08X} over {behind:02X} at {s}: {most} levels off, {more:.3} of it"));
                    }
                }
            }
            // One that is not seen through has the glass as it is.
            assert!(apart(0xFF_E6E8EC, false, 0x80, s).0 <= 1 && apart(0xFF_262627, true, 0x80, s).0 <= 1);
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn it_is_drawn_once_wherever_on_the_sidebar_it_is() {
        let mut kept = None;
        let of = |kept: &mut Option<SideGlass>, x: f32| SideGlass::of(kept, RectF::new(x, 8.0, 72.0, 36.0), 0xB4_E2E3E7, GlassProfile::default(), false, 1.0).pixels.as_ptr();
        let first = of(&mut kept, 96.0);
        assert_eq!(first, of(&mut kept, 184.0));
        assert_ne!(kept.as_ref().unwrap().pixels.iter().filter(|&&p| p == 0).count(), 0, "what is as the sidebar stays as it is");
    }
}
