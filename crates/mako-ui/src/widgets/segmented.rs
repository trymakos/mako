//! Golden Gate segmented control: both Liquid Glass gliding-lens controls (`PillGlide`,
//! `draw_glass_segmented`, `draw_glass_icon_segmented`) and static capsule tracks.

use std::time::Instant;

use shell_core::GlassProfile;

use crate::canvas::{Canvas, ClipRect as RenderClip};
use crate::color::{mix_rgb, with_alpha};
use crate::geom::{RectF, inset_rect};
use crate::glass_pane::{GlassPane, PaneLook};
use crate::glass_surface::{LensSource, glass_capsule, glass_rim, liquid_lens};
use crate::icons::{ToolbarIconAtlas, ToolbarIconKind, blit_toolbar_icon};
use crate::motion::spring_step;
use crate::text::{FontFace, TextEngine};
use crate::tokens::{ThemeTokens, Typography};

/// One text segment in a static segmented control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment<'a> {
    pub rect: RectF,
    pub label: &'a str,
    pub selected: bool,
    pub hovered: bool,
    /// Has keyboard focus (draws outer focus ring).
    pub focused: bool,
    /// Recedes when the option does not apply right now.
    pub dimmed: bool,
}

/// One text segment in a Liquid Glass segmented control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassSegment<'a> {
    pub rect: RectF,
    pub label: &'a str,
    /// `0..=1`: how lit the segment is under the pointer.
    pub hover: f32,
    /// Keyboard focus (draws unified outer focus ring).
    pub focused: bool,
    /// Unavailable right now.
    pub dimmed: bool,
}

/// One monochrome icon segment in a Liquid Glass segmented control (e.g. Finder view switcher).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassIconSegment {
    pub rect: RectF,
    pub icon: ToolbarIconKind,
    /// `0..=1`: how lit the segment is under the pointer.
    pub hover: f32,
    pub focused: bool,
    pub dimmed: bool,
}

/// One tab of a Liquid Glass tab bar: an icon over its name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassTab<'a> {
    pub rect: RectF,
    pub label: &'a str,
    /// A square alpha mask, as [`crate::line_icons::mask`] makes it.
    pub icon: &'a [u8],
    /// `0..=1`: how lit the tab is under the pointer.
    pub hover: f32,
    pub focused: bool,
}

/// Position and liquid-lens morph state of the gliding selection pill this frame, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PillMotion {
    pub center: f32,
    pub width: f32,
    /// `0` = solid pill, `1` = clear refracting liquid lens.
    pub morph: f32,
    /// Squash and stretch along travel: positive is wider and flatter.
    pub stretch: f32,
}

/// Spring physics driving a Liquid Glass segmented control's selection pill.
pub struct PillGlide<K> {
    key: Option<K>,
    center: f32,
    velocity: f32,
    width: f32,
    width_velocity: f32,
    morph: f32,
    morph_velocity: f32,
    target: (f32, f32),
    held: bool,
    moving: bool,
    last_step: Option<Instant>,
    reduced_motion: bool,
}

impl<K> Default for PillGlide<K> {
    fn default() -> Self {
        Self {
            key: None,
            center: 0.0,
            velocity: 0.0,
            width: 0.0,
            width_velocity: 0.0,
            morph: 0.0,
            morph_velocity: 0.0,
            target: (0.0, 0.0),
            held: false,
            moving: false,
            last_step: None,
            reduced_motion: false,
        }
    }
}

impl<K: Copy + PartialEq> PillGlide<K> {
    const STIFFNESS: f32 = 430.0;
    const ZETA: f32 = 0.86;
    const MORPH_STIFFNESS: f32 = 560.0;
    const MORPH_ZETA: f32 = 0.78;

    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        if reduced {
            (self.center, self.width) = self.target;
            self.velocity = 0.0;
            self.width_velocity = 0.0;
            self.morph = 0.0;
            self.morph_velocity = 0.0;
            self.moving = false;
            self.last_step = None;
        }
    }

    /// Aims the pill at segment `key` laid out at `rect`. Switching to a new segment starts a
    /// liquid glide (or snaps immediately under reduced motion); resizing follows without gliding.
    pub fn aim(&mut self, key: K, rect: RectF) {
        let target = (rect.center_x(), rect.width);
        if self.reduced_motion {
            self.key = Some(key);
            self.target = target;
            (self.center, self.width) = target;
            self.morph = 0.0;
            self.velocity = 0.0;
            self.width_velocity = 0.0;
            self.morph_velocity = 0.0;
            self.moving = false;
            self.last_step = None;
            return;
        }
        match self.key {
            Some(current) if current == key => {
                if target != self.target {
                    self.target = target;
                    if !self.moving {
                        self.center = target.0;
                        self.width = target.1;
                    }
                }
            }
            Some(_) => {
                self.key = Some(key);
                self.target = target;
                self.moving = true;
            }
            None => {
                self.key = Some(key);
                self.target = target;
                self.center = target.0;
                self.width = target.1;
            }
        }
    }

    /// Sets whether the pointer is held on the control; returns `true` when changed.
    pub fn set_held(&mut self, held: bool) -> bool {
        if self.held == held {
            return false;
        }
        self.held = held;
        if !self.reduced_motion {
            self.moving = true;
        }
        true
    }

    pub fn is_moving(&self) -> bool {
        !self.reduced_motion && self.moving
    }

    pub fn motion(&self) -> Option<PillMotion> {
        self.key?;
        Some(PillMotion {
            center: self.center,
            width: self.width,
            morph: if self.reduced_motion { 0.0 } else { self.morph },
            stretch: if self.reduced_motion {
                0.0
            } else {
                (self.velocity.abs() / (self.width.max(1.0) * 25.0)).min(0.28)
            },
        })
    }

    fn morph_target(&self) -> f32 {
        if self.held {
            return 1.0;
        }
        ((self.center - self.target.0).abs() / (self.target.1.max(1.0) * 0.45)).min(1.0)
    }

    /// Advances springs to `now`; returns `true` while moving and settles cleanly to 0% idle.
    pub fn step(&mut self, now: Instant) -> bool {
        if self.reduced_motion || !self.moving {
            self.moving = false;
            self.last_step = None;
            return false;
        }
        let dt = self.last_step.map_or(1.0 / 120.0, |last| {
            now.duration_since(last).as_secs_f32().min(0.05)
        });
        self.last_step = Some(now);
        self.step_dt(dt)
    }

    /// Advances springs by an explicit `dt` seconds; returns `true` while moving and settles to 0% idle.
    pub fn step_dt(&mut self, dt: f32) -> bool {
        if self.reduced_motion || !self.moving {
            self.moving = false;
            self.last_step = None;
            return false;
        }
        let mut left = dt.clamp(0.0, 0.05);
        while left > 0.0 {
            let h = left.min(1.0 / 240.0);
            let (center, width) = self.target;
            spring_step(
                &mut self.center,
                &mut self.velocity,
                center,
                Self::STIFFNESS,
                Self::ZETA,
                h,
            );
            spring_step(
                &mut self.width,
                &mut self.width_velocity,
                width,
                Self::STIFFNESS,
                0.95,
                h,
            );
            let morph_to = self.morph_target();
            spring_step(
                &mut self.morph,
                &mut self.morph_velocity,
                morph_to,
                Self::MORPH_STIFFNESS,
                Self::MORPH_ZETA,
                h,
            );
            left -= h;
        }
        let morph_to = if self.held { 1.0 } else { 0.0 };
        let settled = (self.center - self.target.0).abs() < 0.05
            && self.velocity.abs() < 2.0
            && (self.width - self.target.1).abs() < 0.05
            && self.width_velocity.abs() < 2.0
            && (self.morph - morph_to).abs() < 0.004
            && self.morph_velocity.abs() < 0.05;
        if settled {
            (self.center, self.width) = self.target;
            self.morph = morph_to;
            self.velocity = 0.0;
            self.width_velocity = 0.0;
            self.morph_velocity = 0.0;
            self.moving = false;
            self.last_step = None;
        }
        true
    }
}

fn draw_glass_track(
    canvas: &mut Canvas<'_>,
    track: RectF,
    glass: GlassProfile,
    tokens: &ThemeTokens,
    s: f32,
) {
    let radius = track.height * 0.5;
    canvas.draw_rounded_shadow(track, radius, 4.0 * s, 1.0 * s, tokens.panel_shadow);
    glass_capsule(canvas, track, s, glass, tokens.glass_tint);
    glass_rim(canvas, track, radius, tokens.panel_rim, tokens.panel_rim_low);
}

#[allow(clippy::too_many_arguments)]
fn draw_gliding_pill<F: FnOnce(&mut Canvas<'_>, RectF, f32)>(
    canvas: &mut Canvas<'_>,
    first_rect: RectF,
    pill: PillMotion,
    glass: GlassProfile,
    tokens: &ThemeTokens,
    s: f32,
    draw_selected_content: F,
) {
    let liquid = pill.morph.clamp(0.0, 1.0);
    let stretch = pill.stretch.clamp(0.0, 0.3);
    let width = (pill.width + 8.0 * s * liquid) * (1.0 + stretch);
    let height = (first_rect.height + 7.0 * s * liquid) / (1.0 + stretch * 0.6);
    let rect = RectF::new(
        pill.center - width * 0.5,
        first_rect.center_y() - height * 0.5,
        width,
        height,
    );
    let pill_radius = width.min(height) * 0.5;
    let source = (liquid > 0.0).then(|| LensSource::capture(canvas, rect));
    canvas.draw_rounded_shadow(
        rect,
        pill_radius,
        (2.0 + 3.0 * liquid) * s,
        (0.5 + 0.5 * liquid) * s,
        with_alpha(tokens.button_shadow, 1.0 - 0.6 * liquid),
    );
    if let Some(source) = source {
        let mut lens = glass;
        lens.refraction_strength *= 0.5;
        liquid_lens(canvas, rect, source, s, lens, tokens.dark);
    }
    let solid = (1.0 - liquid).powf(1.6);
    if solid > 0.0 {
        canvas.fill_rounded_rect(rect, pill_radius, with_alpha(tokens.segment, solid));
        let mut on_pill = canvas.with_clip(RenderClip::from_rect_f(rect));
        if !on_pill.clip.is_empty() {
            draw_selected_content(&mut on_pill, rect, solid);
        }
    }
    canvas.stroke_rounded_rect_specular(
        rect,
        pill_radius,
        with_alpha(0xFF_FFFFFF, if tokens.dark { 0.18 } else { 0.55 }),
        with_alpha(0xFF_000000, 0.06 * solid),
    );
}

/// Draws a Liquid Glass text segmented control at standard 12pt caption size.
#[allow(clippy::too_many_arguments)]
pub fn draw_glass_segmented(
    canvas: &mut Canvas<'_>,
    text: &mut TextEngine,
    track: RectF,
    segments: &[GlassSegment<'_>],
    pill: Option<PillMotion>,
    glass: GlassProfile,
    tokens: &ThemeTokens,
    s: f32,
) {
    draw_glass_segmented_sized(
        canvas,
        text,
        track,
        segments,
        pill,
        Typography::CAPTION,
        glass,
        tokens,
        s,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_glass_segments_core(
    canvas: &mut Canvas<'_>,
    track: RectF,
    pill: Option<PillMotion>,
    glass: GlassProfile,
    tokens: &ThemeTokens,
    s: f32,
    count: usize,
    meta: impl Fn(usize) -> (RectF, f32, bool, bool),
    draw_item: impl FnMut(&mut Canvas<'_>, usize, bool, f32),
) {
    draw_glass_track(canvas, track, glass, tokens, s);
    draw_segments_on_track(canvas, pill, glass, tokens, s, count, meta, draw_item);
}

/// What is on the glass: the segments, the pill gliding over them, and the ring of the keyboard.
#[allow(clippy::too_many_arguments)]
fn draw_segments_on_track(
    canvas: &mut Canvas<'_>,
    pill: Option<PillMotion>,
    glass: GlassProfile,
    tokens: &ThemeTokens,
    s: f32,
    count: usize,
    meta: impl Fn(usize) -> (RectF, f32, bool, bool),
    mut draw_item: impl FnMut(&mut Canvas<'_>, usize, bool, f32),
) {
    let well = if tokens.dark {
        0xFF_FFFFFF
    } else {
        tokens.primary
    };
    for i in 0..count {
        let (rect, hover, _, dimmed) = meta(i);
        if !dimmed && hover > 0.0 {
            canvas.fill_rounded_rect(
                rect,
                rect.height * 0.5,
                with_alpha(well, 0.08 * hover.min(1.0)),
            );
        }
        draw_item(canvas, i, false, if dimmed { 0.4 } else { 1.0 });
    }
    if let Some(pill) = pill
        && count > 0
    {
        let first_rect = meta(0).0;
        draw_gliding_pill(canvas, first_rect, pill, glass, tokens, s, |on_pill, rect, solid| {
            for i in 0..count {
                let (seg_rect, _, _, dimmed) = meta(i);
                if seg_rect.right() > rect.x && seg_rect.x < rect.right() {
                    let alpha = solid * solid * if dimmed { 0.45 } else { 1.0 };
                    draw_item(on_pill, i, true, alpha);
                }
            }
        });
    }
    for i in 0..count {
        let (rect, _, focused, dimmed) = meta(i);
        if !dimmed && focused {
            canvas.focus_ring(rect, rect.height * 0.5, with_alpha(tokens.blue, 0.75), s);
        }
    }
}

/// Draws a Liquid Glass text segmented control with an explicit DIP font size.
#[allow(clippy::too_many_arguments)]
pub fn draw_glass_segmented_sized(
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
    let size = (font_dip * s).round();
    draw_glass_segments_core(
        canvas,
        track,
        pill,
        glass,
        tokens,
        s,
        segments.len(),
        |i| {
            let seg = segments[i];
            (seg.rect, seg.hover, seg.focused, seg.dimmed)
        },
        |dst, i, on_pill, alpha| {
            let seg = segments[i];
            let face = if on_pill { FontFace::Semibold } else { FontFace::Regular };
            let fg = if on_pill { alpha } else { alpha.min(0.88) };
            text.draw_text_centered(dst, seg.label, seg.rect, face, size, with_alpha(tokens.primary, fg));
        },
    );
}

/// Draws a Liquid Glass icon segmented control with gliding lens pill and focus rings.
#[allow(clippy::too_many_arguments)]
pub fn draw_glass_icon_segmented(
    canvas: &mut Canvas<'_>,
    icons: &mut ToolbarIconAtlas,
    track: RectF,
    segments: &[GlassIconSegment],
    pill: Option<PillMotion>,
    icon_dip: f32,
    glass: GlassProfile,
    tokens: &ThemeTokens,
    s: f32,
) {
    let icon_px = (icon_dip * s).round().max(10.0) as u32;
    draw_glass_segments_core(
        canvas,
        track,
        pill,
        glass,
        tokens,
        s,
        segments.len(),
        |i| {
            let seg = segments[i];
            (seg.rect, seg.hover, seg.focused, seg.dimmed)
        },
        |dst, i, on_pill, alpha| {
            let seg = segments[i];
            let fg = if on_pill {
                alpha
            } else if seg.dimmed {
                0.35
            } else {
                0.72
            };
            blit_toolbar_icon(
                dst,
                icons,
                seg.icon,
                icon_px,
                seg.rect.center_x(),
                seg.rect.center_y(),
                with_alpha(tokens.primary, fg),
            );
        },
    );
}

/// The part of a tab bar on `track` that changes while only its pill or a light under the pointer
/// moves. Repainting no more than this costs no blur: the glass is the one kept.
pub fn glass_tabs_inside(track: RectF) -> RectF {
    inset_rect(track, 1.0)
}

/// Draws a Liquid Glass tab bar over what goes by under it: icons over names, with a lens that glides
/// to the one chosen. `pane` keeps the glass, which is made again only when the whole bar is repainted.
#[allow(clippy::too_many_arguments)]
pub fn draw_glass_tabs(
    canvas: &mut Canvas<'_>,
    pane: &mut GlassPane,
    text: &mut TextEngine,
    track: RectF,
    tabs: &[GlassTab<'_>],
    pill: Option<PillMotion>,
    glass: GlassProfile,
    tokens: &ThemeTokens,
    s: f32,
) {
    // Words go by under it, which have to be no more than colours there.
    let under = GlassProfile { blur_radius: Some(glass.blur_radius.unwrap_or(1.2).max(2.6)), ..glass };
    let look = PaneLook {
        radius: track.height * 0.5,
        scale: s,
        glass: under,
        tint: tokens.glass_tint,
        shadows: (with_alpha(0xFF_000000, if tokens.dark { 0.34 } else { 0.15 }), tokens.panel_shadow),
        rim: (tokens.panel_rim, tokens.panel_rim_low),
    };
    pane.draw(canvas, track, look);
    let mut inside = canvas.with_clip(RenderClip::from_rect_f(glass_tabs_inside(track)));
    if inside.clip.is_empty() {
        return;
    }
    // On dark glass the pill is a light on it: a solid grey would leave the accent unread.
    let mut on_glass = *tokens;
    if tokens.dark {
        on_glass.segment = 0x26_FFFFFF;
    }
    let chosen = if tokens.dark { mix_rgb(tokens.blue, 0xFF_FFFFFF, 0.36) } else { mix_rgb(tokens.blue, 0xFF_000000, 0.12) };
    let size = (Typography::CAPTION * s * 2.0).round() * 0.5;
    draw_segments_on_track(
        &mut inside,
        pill,
        glass,
        &on_glass,
        s,
        tabs.len(),
        |i| (tabs[i].rect, tabs[i].hover, tabs[i].focused, false),
        |dst, i, on_pill, alpha| {
            let GlassTab { rect, label, icon, .. } = tabs[i];
            let ink = if on_pill {
                with_alpha(chosen, alpha)
            } else {
                // What the pill shows in its own colour is not under it too.
                let hidden = pill.map_or(0.0, |pill| {
                    let (from, to) = (pill.center - pill.width * 0.5, pill.center + pill.width * 0.5);
                    let shared = (rect.right().min(to) - rect.x.max(from)).max(0.0) / rect.width.max(1.0);
                    shared * (1.0 - pill.morph.clamp(0.0, 1.0)).powf(3.2)
                });
                with_alpha(tokens.primary, 0.82 * (1.0 - hidden))
            };
            let middle = rect.center_y();
            dst.blit_centered_mask(icon, rect.center_x(), middle - 8.0 * s, ink);
            let under = RectF::new(rect.x, middle + 5.0 * s, rect.width, 15.0 * s);
            text.draw_text_centered(dst, label, under, FontFace::Semibold, size, ink);
        },
    );
}

/// Draws a Golden Gate static text segmented control at the standard 12pt caption size.
pub fn draw_segmented(
    canvas: &mut Canvas<'_>,
    text: &mut TextEngine,
    track: RectF,
    segments: &[Segment<'_>],
    tokens: &ThemeTokens,
    s: f32,
) {
    draw_segmented_sized(
        canvas,
        text,
        track,
        segments,
        Typography::CAPTION,
        tokens,
        s,
    );
}

/// Draws a Golden Gate static text segmented control with an explicit DIP font size.
#[allow(clippy::too_many_arguments)]
pub fn draw_segmented_sized(
    canvas: &mut Canvas<'_>,
    text: &mut TextEngine,
    track: RectF,
    segments: &[Segment<'_>],
    font_dip: f32,
    tokens: &ThemeTokens,
    s: f32,
) {
    let fade = |color: u32, dimmed: bool| {
        if dimmed {
            with_alpha(color, 0.45)
        } else {
            color
        }
    };
    canvas.fill_rounded_rect(track, track.height * 0.5, tokens.track_fill);
    for pair in segments.windows(2) {
        let (left, right) = (pair[0], pair[1]);
        if !left.selected && !right.selected {
            let a = left.rect;
            canvas.fill_rect(
                RectF::new(
                    a.right().round(),
                    a.y + 5.0 * s,
                    s.round().max(1.0),
                    (a.height - 10.0 * s).max(1.0),
                ),
                tokens.segment_divider,
            );
        }
    }
    for segment in segments {
        let rect = segment.rect;
        let radius = rect.height * 0.5;
        if segment.selected {
            canvas.draw_rounded_shadow(rect, radius, 2.0 * s, 0.5 * s, tokens.button_shadow);
            canvas.fill_rounded_rect(rect, radius, fade(tokens.segment, segment.dimmed));
            canvas.stroke_rounded_rect_specular(rect, radius, tokens.button_rim, 0x0C_000000);
        } else if segment.hovered {
            canvas.fill_rounded_rect(rect, radius, tokens.segment_hover);
        }
        if !segment.dimmed && segment.focused {
            canvas.focus_ring(rect, radius, with_alpha(tokens.blue, 0.75), s);
        }
        text.draw_text_centered(
            canvas,
            segment.label,
            rect,
            if segment.selected {
                FontFace::Semibold
            } else {
                FontFace::Regular
            },
            (font_dip * s).round(),
            fade(tokens.primary, segment.dimmed),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn segment_rect(index: usize) -> RectF {
        RectF::new(10.0 + index as f32 * 60.0, 4.0, 60.0, 24.0)
    }

    #[test]
    fn pill_glides_liquid_to_chosen_segment_and_settles_idle() {
        let mut glide = PillGlide::<usize>::default();
        assert!(glide.motion().is_none());
        glide.aim(0, segment_rect(0));
        assert!(!glide.is_moving());
        glide.aim(3, segment_rect(3));
        assert!(glide.is_moving());
        let mut now = Instant::now();
        let (mut most_liquid, mut most_stretched, mut frames) = (0.0f32, 0.0f32, 0);
        while glide.is_moving() {
            now += Duration::from_millis(8);
            glide.step(now);
            let motion = glide.motion().unwrap();
            most_liquid = most_liquid.max(motion.morph);
            most_stretched = most_stretched.max(motion.stretch);
            frames += 1;
            assert!(frames < 200);
        }
        assert!(most_liquid > 0.5);
        assert!(most_stretched > 0.05);
        let rest = glide.motion().unwrap();
        assert_eq!(rest.center, segment_rect(3).center_x());
        assert_eq!((rest.morph, rest.stretch), (0.0, 0.0));
        assert!(!glide.step(now + Duration::from_millis(8)));
    }

    #[test]
    fn pill_reduced_motion_snaps_without_requesting_frames() {
        let mut glide = PillGlide::<usize>::default();
        glide.set_reduced_motion(true);
        glide.aim(0, segment_rect(0));
        glide.aim(2, segment_rect(2));
        assert!(!glide.is_moving());
        let rest = glide.motion().unwrap();
        assert_eq!(rest.center, segment_rect(2).center_x());
        assert_eq!(rest.morph, 0.0);
        assert!(!glide.step(Instant::now()));
    }

    #[test]
    fn a_tab_bar_repainted_inside_is_as_it_was_painted_whole() {
        let mut text = TextEngine::from_system_fonts(&shell_ports::SystemFonts::default());
        let icon = crate::line_icons::mask(&[crate::line_icons::Shape::Circle(12.0, 12.0, 8.0)], 20);
        let track = RectF::new(12.0, 20.0, 296.0, 62.0);
        let tab = |i: usize, hover: f32| GlassTab {
            rect: RectF::new(17.0 + 143.0 * i as f32, 25.0, 143.0, 52.0),
            label: "",
            icon: &icon,
            hover,
            focused: false,
        };
        // Something under it that a blur would change: stripes.
        let page: Vec<u32> = (0..320 * 100).map(|i| if i / 320 % 8 < 4 { 0xFF_203040 } else { 0xFF_E0C080 }).collect();
        for tokens in [ThemeTokens::dark(), ThemeTokens::light()] {
            let mut pane = GlassPane::default();
            let mut paint = |pixels: &mut Vec<u32>, clip: RectF, center: f32, hover: f32| {
                let clip = RenderClip::from_rect_f(clip);
                let mut canvas = Canvas::new(pixels, 320, 100);
                let mut canvas = canvas.with_clip(clip);
                for y in clip.y0..clip.y1 {
                    let row = (y * 320 + clip.x0) as usize..(y * 320 + clip.x1) as usize;
                    canvas.pixels[row.clone()].copy_from_slice(&page[row]);
                }
                let pill = Some(PillMotion { center, width: 143.0, morph: 0.0, stretch: 0.0 });
                let tabs = [tab(0, hover), tab(1, 0.0)];
                draw_glass_tabs(&mut canvas, &mut pane, &mut text, track, &tabs, pill, GlassProfile::default(), &tokens, 1.0);
            };
            let all = RectF::new(0.0, 0.0, 320.0, 100.0);
            let (mut parts, mut whole) = (page.clone(), page.clone());
            paint(&mut parts, all, 88.5, 0.0);
            assert_ne!(parts, page);
            paint(&mut parts, glass_tabs_inside(track), 160.0, 1.0);
            paint(&mut whole, all, 160.0, 1.0);
            assert!(parts == whole);
        }
    }

    #[test]
    fn glass_icon_segmented_renders_icons_pill_and_focus_ring() {
        let (w, h) = (140usize, 48usize);
        let mut pixels = vec![0xFF_FBFBFBu32; w * h];
        let mut canvas = Canvas::new(&mut pixels, w, h);
        let mut icons = ToolbarIconAtlas::new();
        let tokens = ThemeTokens::light();
        let track = RectF::new(10.0, 10.0, 120.0, 28.0);
        let segments = [
            GlassIconSegment {
                rect: RectF::new(13.0, 13.0, 38.0, 22.0),
                icon: ToolbarIconKind::ViewIcons,
                hover: 0.0,
                focused: false,
                dimmed: false,
            },
            GlassIconSegment {
                rect: RectF::new(51.0, 13.0, 38.0, 22.0),
                icon: ToolbarIconKind::ViewList,
                hover: 0.5,
                focused: true,
                dimmed: false,
            },
            GlassIconSegment {
                rect: RectF::new(89.0, 13.0, 38.0, 22.0),
                icon: ToolbarIconKind::ViewColumns,
                hover: 0.0,
                focused: false,
                dimmed: false,
            },
        ];
        let pill = Some(PillMotion {
            center: segments[0].rect.center_x(),
            width: segments[0].rect.width,
            morph: 0.0,
            stretch: 0.0,
        });
        draw_glass_icon_segmented(
            &mut canvas,
            &mut icons,
            track,
            &segments,
            pill,
            13.0,
            GlassProfile::default(),
            &tokens,
            1.0,
        );
        // Focus ring right above middle segment should carry accent blue.
        let sample = pixels[11 * w + 70];
        let b = (sample & 0xFF) as i32;
        let r = ((sample >> 16) & 0xFF) as i32;
        assert!(b - r > 20, "expected focus ring blue over middle icon segment: {sample:08X}");
    }
}
