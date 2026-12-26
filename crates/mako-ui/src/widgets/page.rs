//! The controls that sit in a page, as macOS 27 draws them: flat, with no line round them and no
//! shade. It keeps glass for what floats over content (`widgets::toolbar`), and here only for what
//! is held or on its way: a slider's knob, the pill of a segmented control.
//!
//! The numbers are read off macOS 27.0's own System Settings in light, and off Apple's guidelines
//! in dark (a button is 55 on a page of 30, a segmented control 48 on 38).

use shell_core::GlassProfile;

use crate::canvas::{Canvas, ClipRect};
use crate::color::{mix_argb as mix, with_alpha};
use crate::geom::{RectF, inset_rect};
use crate::glass_surface::{LensSource, liquid_lens};
use crate::text::{FontFace, TextEngine};
use crate::tokens::{ThemeTokens, Typography};
use crate::widgets::button::{ButtonLook, ButtonMotion, ButtonTone, ButtonVariant, GlassButtonLook, button_ink};
use crate::widgets::popup::{self, PopupButtonLook, draw_chevrons};
use crate::widgets::segmented::{GlassSegment, PillMotion, Segment};
use crate::widgets::slider::SliderLook;

/// What each control lays over the page it is on, so that it is as clear on a card as beside it.
struct Tones {
    button: u32,
    button_hover: u32,
    button_pressed: u32,
    /// The body of a segmented control, half as strong as a button.
    track: u32,
    divider: u32,
    rail: u32,
    knob: u32,
    knob_shade: u32,
}

const DARK: Tones = Tones {
    button: 0x1C_FFFFFF,
    button_hover: 0x28_FFFFFF,
    button_pressed: 0x3A_FFFFFF,
    track: 0x0C_FFFFFF,
    divider: 0x24_FFFFFF,
    rail: 0x2D_FFFFFF,
    knob: 0xFF_E7E7E7,
    knob_shade: 0,
};

const LIGHT: Tones = Tones {
    button: 0x14_000000,
    button_hover: 0x1E_000000,
    button_pressed: 0x2E_000000,
    track: 0x0F_000000,
    divider: 0x1C_000000,
    rail: 0x18_000000,
    knob: 0xFF_FFFFFF,
    knob_shade: 0x11_000000,
};

const fn tones(dark: bool) -> &'static Tones {
    if dark { &DARK } else { &LIGHT }
}

/// The colour of a button that is `hover` lit and `press` held, each 0 to 1.
fn button_fill(tone: ButtonTone, hover: f32, press: f32, tokens: &ThemeTokens) -> u32 {
    let t = tones(tokens.dark);
    let plain = mix(mix(t.button, t.button_hover, hover), t.button_pressed, press);
    match tone {
        ButtonTone::Plain => plain,
        ButtonTone::Prominent => mix(mix(tokens.blue, tokens.blue_hover, hover), tokens.blue_row, press),
        ButtonTone::Destructive => button_fill(ButtonTone::Tinted(tokens.destructive), hover, press, tokens),
        ButtonTone::Tinted(cast) => {
            let much = (if tokens.dark { 0.22 } else { 0.13 }) + 0.07 * hover + 0.1 * press;
            mix(plain, with_alpha(cast | 0xFF00_0000, much), (cast >> 24) as f32 / 255.0)
        }
    }
}

/// Draws a button over `rect` with nothing on it, and returns `rect`, to centre a label on.
pub fn draw_push_button(
    canvas: &mut Canvas<'_>,
    rect: RectF,
    radius: f32,
    look: GlassButtonLook,
    tokens: &ThemeTokens,
    s: f32,
) -> RectF {
    let ButtonMotion { hover, press, pop } = if look.dimmed { ButtonMotion::default() } else { look.motion };
    // What a key sets off shows as a press does.
    let fill = button_fill(look.tone, hover.clamp(0.0, 1.0), press.max(pop).clamp(0.0, 1.0), tokens);
    canvas.fill_rounded_rect(rect, radius, if look.dimmed { with_alpha(fill, 0.5) } else { fill });
    if !look.dimmed && look.focused {
        canvas.focus_ring(rect, radius, with_alpha(tokens.blue, 0.75), s);
    }
    rect
}

/// Draws a capsule button with its label, whose states come and go with the springs of its look.
pub fn draw_label_button(
    canvas: &mut Canvas<'_>,
    text: &mut TextEngine,
    rect: RectF,
    label: &str,
    look: GlassButtonLook,
    tokens: &ThemeTokens,
    s: f32,
) {
    draw_push_button(canvas, rect, rect.height * 0.5, look, tokens, s);
    if label.is_empty() {
        return;
    }
    let face = if look.tone == ButtonTone::Prominent { FontFace::Semibold } else { FontFace::Regular };
    let ink = button_ink(look.tone, tokens, look.dimmed);
    text.draw_text_centered(canvas, label, rect, face, (Typography::CAPTION * s).round(), ink);
}

/// Draws a capsule button with its label, whose states change at once.
#[allow(clippy::too_many_arguments)]
pub fn draw_button(
    canvas: &mut Canvas<'_>,
    text: &mut TextEngine,
    rect: RectF,
    label: &str,
    variant: ButtonVariant,
    look: ButtonLook,
    tokens: &ThemeTokens,
    s: f32,
) {
    let look = GlassButtonLook {
        tone: match variant {
            ButtonVariant::Secondary => ButtonTone::Plain,
            ButtonVariant::Primary => ButtonTone::Prominent,
        },
        motion: ButtonMotion {
            hover: f32::from(u8::from(look.hovered)),
            press: f32::from(u8::from(look.pressed)),
            pop: 0.0,
        },
        focused: look.focused,
        dimmed: look.disabled,
    };
    draw_label_button(canvas, text, rect, label, look, tokens, s);
}

/// Draws a segmented control: `pill`, in the user's accent, fills the height of `track` and turns to
/// glass while it glides or is held.
#[allow(clippy::too_many_arguments)]
pub fn draw_segmented(
    canvas: &mut Canvas<'_>,
    text: &mut TextEngine,
    track: RectF,
    segments: &[GlassSegment<'_>],
    pill: Option<PillMotion>,
    font_dip: f32,
    glass: GlassProfile,
    tokens: &ThemeTokens,
    s: f32,
) {
    let t = tones(tokens.dark);
    let size = (font_dip * s).round();
    let mut label = |canvas: &mut Canvas<'_>, segment: &GlassSegment<'_>, ink: u32| {
        let ink = if segment.dimmed { with_alpha(ink, 0.4) } else { ink };
        text.draw_text_centered(canvas, segment.label, segment.rect, FontFace::Medium, size, ink);
    };
    canvas.fill_rounded_rect(track, track.height * 0.5, t.track);
    let (from, to) = pill.map_or((0.0, 0.0), |p| (p.center - p.width * 0.5, p.center + p.width * 0.5));
    for pair in segments.windows(2) {
        let x = pair[0].rect.right();
        if pair[0].hover.max(pair[1].hover) <= 0.0 && !(from - 1.5..=to + 1.5).contains(&x) {
            draw_divider(canvas, track, x, t.divider, s);
        }
    }
    for segment in segments {
        if !segment.dimmed && segment.hover > 0.0 {
            let lit = with_alpha(t.button, 0.7 * segment.hover.min(1.0));
            canvas.fill_rounded_rect(segment.rect, segment.rect.height * 0.5, lit);
        }
        label(canvas, segment, tokens.primary);
    }
    if let Some(pill) = pill {
        let liquid = pill.morph.clamp(0.0, 1.0);
        let stretch = pill.stretch.clamp(0.0, 0.3);
        let width = (pill.width + 8.0 * s * liquid) * (1.0 + stretch);
        let height = (track.height + 5.0 * s * liquid) / (1.0 + stretch * 0.6);
        let rect = RectF::new(pill.center - width * 0.5, track.center_y() - height * 0.5, width, height);
        let radius = width.min(height) * 0.5;
        if liquid > 0.0 {
            let source = LensSource::capture(canvas, rect);
            canvas.draw_rounded_shadow(rect, radius, 5.0 * s, s, with_alpha(tokens.button_shadow, 0.4 * liquid));
            let mut lens = glass;
            lens.refraction_strength *= 0.5;
            liquid_lens(canvas, rect, source, s, lens, tokens.dark);
        }
        let solid = (1.0 - liquid).powf(1.6);
        canvas.fill_rounded_rect(rect, radius, with_alpha(tokens.blue, solid));
        let mut on_pill = canvas.with_clip(ClipRect::from_rect_f(rect));
        if solid > 0.0 && !on_pill.clip.is_empty() {
            for segment in segments.iter().filter(|g| g.rect.right() > rect.x && g.rect.x < rect.right()) {
                label(&mut on_pill, segment, with_alpha(0xFF_FFFFFF, solid * solid));
            }
        }
        if liquid > 0.0 {
            let light = with_alpha(0xFF_FFFFFF, liquid * if tokens.dark { 0.18 } else { 0.55 });
            canvas.stroke_rounded_rect_specular(rect, radius, light, 0);
        }
    }
    for segment in segments.iter().filter(|g| g.focused && !g.dimmed) {
        canvas.focus_ring(segment.rect, segment.rect.height * 0.5, with_alpha(tokens.blue, 0.75), s);
    }
}

/// Draws a segmented control whose pill does not glide: it is at once where it was put.
pub fn draw_still_segmented(
    canvas: &mut Canvas<'_>,
    text: &mut TextEngine,
    track: RectF,
    segments: &[Segment<'_>],
    tokens: &ThemeTokens,
    s: f32,
) {
    // The segments fill the track, whatever room was left round them.
    let last = segments.len().saturating_sub(1);
    let place = |at: usize, rect: RectF| {
        let from = if at == 0 { track.x } else { rect.x };
        let to = if at == last { track.right() } else { rect.right() };
        RectF::new(from, track.y, to - from, track.height)
    };
    let filled: Vec<GlassSegment<'_>> = segments
        .iter()
        .enumerate()
        .map(|(at, segment)| GlassSegment {
            rect: place(at, segment.rect),
            label: segment.label,
            hover: f32::from(u8::from(segment.hovered && !segment.selected)),
            focused: segment.focused,
            dimmed: segment.dimmed,
        })
        .collect();
    let pill = segments.iter().position(|segment| segment.selected).map(|at| PillMotion {
        center: filled[at].rect.center_x(),
        width: filled[at].rect.width,
        morph: 0.0,
        stretch: 0.0,
    });
    draw_segmented(canvas, text, track, &filled, pill, Typography::CAPTION, GlassProfile::default(), tokens, s);
}

/// The line between two neighbours neither of which is chosen.
fn draw_divider(canvas: &mut Canvas<'_>, track: RectF, x: f32, color: u32, s: f32) {
    let (wide, tall) = (s.round().max(1.0), (track.height * 0.58).round());
    let top = (track.center_y() - tall * 0.5).round();
    canvas.fill_rect(RectF::new((x - wide * 0.5).round(), top, wide, tall), color);
}

/// How thick a slider's rail is, in DIPs.
pub const RAIL: f32 = 6.0;
/// A slider's knob at rest, and how much it grows while it is held.
const KNOB: (f32, f32) = (20.0, 16.0);
const KNOB_GROWS: (f32, f32) = (20.0, 12.0);

/// Draws a slider on `rail`: a flat rail filled up to a plain knob, which turns to glass while it is
/// held.
pub fn draw_slider(
    canvas: &mut Canvas<'_>,
    rail: RectF,
    look: SliderLook,
    glass: GlassProfile,
    tokens: &ThemeTokens,
    s: f32,
) {
    let t = tones(tokens.dark);
    let fade = |color: u32| if look.dimmed { with_alpha(color, 0.45) } else { color };
    for tick in 1..look.ticks {
        let x = rail.x + rail.width * tick as f32 / look.ticks as f32;
        let dot = fade(with_alpha(tokens.primary, 0.24));
        canvas.fill_circle(x, rail.center_y() + 6.5 * s, (0.9 * s).max(0.8), dot);
    }
    let middle = rail.x + rail.width * look.fraction.clamp(0.0, 1.0);
    canvas.fill_rounded_rect(rail, rail.height * 0.5, fade(t.rail));
    canvas.fill_rounded_rect(RectF { width: (middle - rail.x).max(0.0), ..rail }, rail.height * 0.5, fade(tokens.blue));

    let grow = look.morph.max(-0.15);
    let stretch = look.stretch.clamp(-0.15, 0.25);
    let width = ((KNOB.0 + KNOB_GROWS.0 * grow) * (1.0 + stretch) * s).max(8.0 * s);
    let height = ((KNOB.1 + KNOB_GROWS.1 * grow) / (1.0 + stretch * 0.8) * s).max(8.0 * s);
    let knob = RectF::new(middle - width * 0.5, rail.center_y() - height * 0.5, width, height);
    let radius = height.min(width) * 0.5;
    let liquid = look.morph.clamp(0.0, 1.0);
    let source = (liquid > 0.0).then(|| LensSource::capture(canvas, knob));
    if !look.dimmed && look.focused {
        canvas.focus_ring(knob, radius, with_alpha(tokens.blue, 0.75), s);
    }
    let solid = (1.0 - liquid).powf(1.6);
    canvas.draw_shadow_beside(knob, radius, 7.0 * s, 1.25 * s, with_alpha(t.knob_shade, 1.0 - 0.4 * liquid));
    if let Some(source) = source {
        liquid_lens(canvas, knob, source, s, glass, tokens.dark);
        canvas.stroke_rounded_rect_specular(knob, radius, with_alpha(0xFF_FFFFFF, 0.3 * liquid), with_alpha(0xFF_000000, 0.04 * liquid));
    }
    if solid <= 0.0 {
        return;
    }
    canvas.fill_rounded_rect(knob, radius, with_alpha(0xFF_FFFFFF, solid));
    if t.knob != 0xFF_FFFFFF {
        // In dark its edge is white and gives way to the grey of the knob in a point and a half.
        for (deep, much) in [(0.5, 0.25), (1.0, 0.61), (1.5, 0.86)] {
            let deep = deep * s;
            canvas.fill_rounded_rect(inset_rect(knob, deep), radius - deep, with_alpha(t.knob, much * solid));
        }
    }
}

/// The disc with two chevrons at the end of a pop-up button, across, and the room past it, in DIPs.
const CHIP: f32 = 20.0;
pub const CHIP_PAD: f32 = 2.0;

/// The width of a pop-up button round a label `label` pixels wide.
pub fn popup_button_width(label: f32, s: f32) -> f32 {
    popup::button_width(label, s) + ((CHIP - popup::CHEVRON_BOX + CHIP_PAD - popup::CHEVRON_PAD) * s).ceil()
}

/// Draws a pop-up button: the choice it shows and, at its end, a disc with two chevrons. The capsule
/// round them shows only under the pointer or while its list is open.
pub fn draw_popup_button(
    canvas: &mut Canvas<'_>,
    text: &mut TextEngine,
    rect: RectF,
    label: &str,
    look: PopupButtonLook,
    tokens: &ThemeTokens,
    s: f32,
) {
    let shown = 1.0 - look.covered.clamp(0.0, 1.0);
    if shown <= 0.0 {
        return;
    }
    let fade = if look.dimmed { 0.45 } else { 1.0 } * shown;
    let radius = rect.height * 0.5;
    let t = tones(tokens.dark);
    if look.open || look.hovered {
        canvas.fill_rounded_rect(rect, radius, with_alpha(t.button, if look.open { 1.0 } else { 0.6 } * shown));
    }
    if !look.dimmed && look.focused {
        canvas.focus_ring(rect, radius, with_alpha(tokens.blue, 0.75 * shown), s);
    }
    let side = (CHIP * s).round();
    let chip = RectF::new(
        (rect.right() - CHIP_PAD * s - side).round(),
        (rect.center_y() - side * 0.5).round(),
        side,
        side,
    );
    popup::draw_button_label(canvas, text, rect, chip.x, label, look.dot, tokens, fade, s);
    canvas.fill_rounded_rect(chip, side * 0.5, with_alpha(t.button, fade));
    draw_chevrons(canvas, chip, with_alpha(tokens.primary, fade), s);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `draw` leaves of a page of `page`, at twice the size, as the brightness of a pixel.
    fn on_page(page: u32, draw: impl FnOnce(&mut Canvas<'_>)) -> Box<dyn Fn(f32, f32) -> i32> {
        let (w, h) = (300usize, 120usize);
        let mut px = vec![page; w * h];
        draw(&mut Canvas::new(&mut px, w, h));
        Box::new(move |x, y| {
            let at = px[y as usize * w + x as usize];
            [(16, 0.299f32), (8, 0.587), (0, 0.114)].iter().map(|(shift, much)| (at >> shift & 0xFF) as f32 * much).sum::<f32>().round() as i32
        })
    }

    const RECT: RectF = RectF { x: 40.0, y: 30.0, width: 200.0, height: 48.0 };

    #[test]
    fn a_button_is_flat_and_as_strong_as_the_macs() {
        for (page, dark, mac) in [(0xFF_1E1E1E, true, 55), (0xFF_FFFFFF, false, 235), (0xFF_F7F7F7, false, 228)] {
            let tokens = ThemeTokens::new(dark);
            let at = on_page(page, |canvas| {
                draw_push_button(canvas, RECT, 24.0, GlassButtonLook::default(), &tokens, 2.0);
            });
            for y in 30..78 {
                assert!((at(140.0, y as f32) - mac).abs() <= 1, "row {y}: {} for {mac}", at(140.0, y as f32));
            }
            assert_eq!((at(140.0, 29.0), at(140.0, 79.0)), (at(2.0, 2.0), at(2.0, 2.0)), "nothing round it");
        }
    }

    #[test]
    fn a_button_shows_what_is_done_to_it() {
        for dark in [false, true] {
            let tokens = ThemeTokens::new(dark);
            for tone in [ButtonTone::Plain, ButtonTone::Prominent, ButtonTone::Destructive] {
                let fill = |hover, press| button_fill(tone, hover, press, &tokens);
                assert_ne!(fill(0.0, 0.0), fill(1.0, 0.0), "{tone:?} under the pointer");
                assert_ne!(fill(1.0, 0.0), fill(1.0, 1.0), "{tone:?} held");
            }
        }
    }

    #[test]
    fn the_chosen_segment_fills_the_track_and_glides_as_glass() {
        let tokens = ThemeTokens::dark();
        let mut text = TextEngine::default();
        let segment = |at: f32| GlassSegment {
            rect: RectF::new(40.0 + at * 50.0, 30.0, 50.0, 48.0),
            label: "",
            hover: 0.0,
            focused: false,
            dimmed: false,
        };
        let segments = [segment(0.0), segment(1.0), segment(2.0), segment(3.0)];
        let mut drawn = |center: f32, morph: f32| {
            let pill = PillMotion { center, width: 50.0, morph, stretch: 0.0 };
            on_page(0xFF_262626, |canvas| {
                draw_segmented(canvas, &mut text, RECT, &segments, Some(pill), 12.0, GlassProfile::default(), &tokens, 2.0);
            })
        };
        let still = drawn(65.0, 0.0);
        let blue = still(65.0, 54.0);
        assert_eq!((still(65.0, 31.0), still(65.0, 76.0)), (blue, blue), "from the top of the track to its bottom");
        assert!((still(115.0, 54.0) - 48).abs() <= 1, "the track: {}", still(115.0, 54.0));
        assert_eq!(still(115.0, 30.0), still(115.0, 54.0), "with no line along it");
        assert!(still(140.0, 54.0) > still(115.0, 54.0) + 8, "a line between two that are not chosen");
        assert_eq!(still(90.0, 54.0).max(still(92.0, 54.0)), still(115.0, 54.0), "none beside the chosen one");
        let gliding = drawn(90.0, 1.0);
        assert!((gliding(90.0, 54.0) - blue).abs() > 30, "clear on its way: {}", gliding(90.0, 54.0));
    }

    #[test]
    fn a_sliders_knob_reads_as_the_macs() {
        let rail = RectF::new(40.0, 48.0, 200.0, 12.0);
        let look = SliderLook { fraction: 0.5, ..SliderLook::default() };
        let light = on_page(0xFF_F7F7F7, |canvas| {
            draw_slider(canvas, rail, look, GlassProfile::default(), &ThemeTokens::light(), 2.0);
        });
        // System Settings: a white knob of 20 by 16 on a rail of 224, and a shade that dies out below.
        assert!((light(200.0, 54.0) - 224).abs() <= 1, "the rail: {}", light(200.0, 54.0));
        for (x, y) in [(140.0, 54.0), (122.0, 54.0), (157.0, 54.0), (140.0, 39.0), (140.0, 68.0)] {
            assert!(light(x, y) >= 253, "white to its edge at {x}, {y}: {}", light(x, y));
        }
        assert!((229..=234).contains(&light(140.0, 71.0)), "the shade under it: {}", light(140.0, 71.0));
        assert!((237..=242).contains(&light(140.0, 36.0)), "less above it: {}", light(140.0, 36.0));
        assert!(light(140.0, 82.0) >= 244, "and gone further down: {}", light(140.0, 82.0));
        let dark = on_page(0xFF_2D2D2D, |canvas| {
            draw_slider(canvas, rail, look, GlassProfile::default(), &ThemeTokens::dark(), 2.0);
        });
        assert!((dark(200.0, 54.0) - 82).abs() <= 2, "the rail: {}", dark(200.0, 54.0));
        for (row, mac) in [255, 249, 238, 232, 231].into_iter().enumerate() {
            let is = dark(140.0, 38.0 + row as f32);
            assert!((is - mac).abs() <= 2, "row {row} of the knob: {is} for {mac}");
        }
        assert_eq!(dark(140.0, 35.0), dark(2.0, 2.0), "no shade round it");
    }

    #[test]
    fn a_popup_button_has_room_for_its_label_and_a_round_disc() {
        let tokens = ThemeTokens::light();
        let mut text = TextEngine::default();
        assert_eq!(popup_button_width(60.0, 1.0) - popup::button_width(60.0, 1.0), CHIP - 16.0 + CHIP_PAD - 4.0);
        let look = PopupButtonLook::default();
        let at = on_page(0xFF_F7F7F7, |canvas| draw_popup_button(canvas, &mut text, RECT, "", look, &tokens, 2.0));
        // 20 across, 2 from the end: from 196 to 236.
        assert!((at(200.0, 54.0) - 228).abs() <= 1, "the disc: {}", at(200.0, 54.0));
        assert_eq!(at(198.0, 36.0), 247, "round, with nothing in its corners");
        assert_eq!(at(120.0, 54.0), 247, "and no capsule at rest");
    }
}
