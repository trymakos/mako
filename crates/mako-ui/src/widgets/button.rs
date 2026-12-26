//! What a button is and the springs of its states, which `widgets::page` and `widgets::toolbar` draw,
//! and the capsule Sonari's still are (`draw_button`).

use std::time::Instant;

use shell_core::GlassProfile;

use crate::canvas::Canvas;
use crate::color::with_alpha;
use crate::geom::RectF;
use crate::motion::spring_step;
use crate::text::{FontFace, TextEngine};
use crate::tokens::{ThemeTokens, Typography};

/// Visual role of a static Golden Gate capsule button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonVariant {
    /// Standard capsule button on cards/sheets (e.g., Settings "Reset", "Cancel").
    Secondary,
    /// High-emphasis accent capsule (e.g., "Save", "Try Again").
    Primary,
}

/// Interactive state flags for a static button this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ButtonLook {
    pub hovered: bool,
    pub pressed: bool,
    pub focused: bool,
    pub disabled: bool,
}

/// Semantic role of a Liquid Glass button, controlling its glass tint and label ink.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonTone {
    /// Clear glass: Cancel, Today, toolbar icons, a chooser.
    Plain,
    /// Glass filled with the user's accent colour: Save, primary action.
    Prominent,
    /// Glass with a destructive red cast: Delete, Quit Process.
    Destructive,
    /// Glass with a custom colour cast (alpha controls cast strength; 0 = clear glass).
    Tinted(u32),
}

/// Spring-driven motion state of one Liquid Glass button this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ButtonMotion {
    /// 0 = at rest, 1 = under the pointer.
    pub hover: f32,
    /// 0 = up, 1 = held down; swings slightly past 0 as it springs back.
    pub press: f32,
    /// A decaying bounce kicked on toggle or keyboard activation.
    pub pop: f32,
}

/// Visual state for drawing one Liquid Glass button this frame.
#[derive(Clone, Copy, Debug)]
pub struct GlassButtonLook {
    pub tone: ButtonTone,
    pub motion: ButtonMotion,
    /// Keyboard focus (draws the unified accent focus ring).
    pub focused: bool,
    /// Unavailable right now: drawn faint and still.
    pub dimmed: bool,
}

impl Default for GlassButtonLook {
    fn default() -> Self {
        Self {
            tone: ButtonTone::Plain,
            motion: ButtonMotion::default(),
            focused: false,
            dimmed: false,
        }
    }
}

/// Label/icon ink colour for a Liquid Glass button tone.
pub fn button_ink(tone: ButtonTone, tokens: &ThemeTokens, dimmed: bool) -> u32 {
    let ink = match tone {
        ButtonTone::Plain => tokens.primary,
        ButtonTone::Prominent => 0xFF_FFFFFF,
        ButtonTone::Destructive => tokens.destructive,
        ButtonTone::Tinted(color) => color | 0xFF00_0000,
    };
    if dimmed { with_alpha(ink, 0.4) } else { ink }
}

/// One button's springs while it moves.
#[derive(Clone, Copy, Debug)]
struct Entry<K> {
    key: K,
    hover: f32,
    hover_v: f32,
    press: f32,
    press_v: f32,
    pop: f32,
    pop_v: f32,
}

/// The springs behind a window's Liquid Glass buttons. Only moving buttons hold entries, so an
/// idle window keeps none and requests zero frames (`0%` GPU at idle).
pub struct ButtonPhysics<K> {
    entries: Vec<Entry<K>>,
    hovered: Option<K>,
    pressed: Option<K>,
    last_step: Option<Instant>,
    reduced_motion: bool,
}

impl<K> Default for ButtonPhysics<K> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            hovered: None,
            pressed: None,
            last_step: None,
            reduced_motion: false,
        }
    }
}

impl<K: Copy + PartialEq> ButtonPhysics<K> {
    /// Hover lights up quickly and fades without swinging.
    const HOVER_STIFFNESS: f32 = 520.0;
    const HOVER_ZETA: f32 = 1.0;
    /// Press is firm going down and springs back with a little give.
    const PRESS_STIFFNESS: f32 = 900.0;
    const PRESS_ZETA: f32 = 0.6;
    /// Pop wobbles twice and settles.
    const POP_STIFFNESS: f32 = 640.0;
    const POP_ZETA: f32 = 0.42;
    const POP_KICK: f32 = 11.0;
    const SETTLE: f32 = 0.004;

    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        if reduced {
            self.entries.clear();
            self.last_step = None;
        }
    }

    fn targets(&self, key: K) -> (f32, f32) {
        (
            if self.hovered == Some(key) { 1.0 } else { 0.0 },
            if self.pressed == Some(key) { 1.0 } else { 0.0 },
        )
    }

    fn entry(&mut self, key: K) -> &mut Entry<K> {
        let index = match self.entries.iter().position(|entry| entry.key == key) {
            Some(index) => index,
            None => {
                let (hover, press) = self.targets(key);
                self.entries.push(Entry {
                    key,
                    hover,
                    hover_v: 0.0,
                    press,
                    press_v: 0.0,
                    pop: 0.0,
                    pop_v: 0.0,
                });
                self.entries.len() - 1
            }
        };
        &mut self.entries[index]
    }

    /// Sets the button under the pointer; returns `true` when that changed.
    pub fn set_hovered(&mut self, key: Option<K>) -> bool {
        if self.hovered == key {
            return false;
        }
        let old = self.hovered;
        if !self.reduced_motion {
            for k in [old, key].into_iter().flatten() {
                self.entry(k);
            }
        }
        self.hovered = key;
        true
    }

    /// Sets the button held down; returns `true` when that changed.
    pub fn set_pressed(&mut self, key: Option<K>) -> bool {
        if self.pressed == key {
            return false;
        }
        let old = self.pressed;
        if !self.reduced_motion {
            for k in [old, key].into_iter().flatten() {
                self.entry(k);
            }
        }
        self.pressed = key;
        true
    }

    /// Bounces `key` (on toggle or keyboard activation); no-op under reduced motion.
    pub fn kick(&mut self, key: K) {
        if self.reduced_motion {
            return;
        }
        let entry = self.entry(key);
        entry.pop_v += Self::POP_KICK;
    }

    pub fn is_moving(&self) -> bool {
        !self.reduced_motion && !self.entries.is_empty()
    }

    pub fn moving(&self) -> impl Iterator<Item = K> + '_ {
        self.entries.iter().map(|entry| entry.key)
    }

    /// Current motion snapshot for `key`.
    pub fn motion(&self, key: K) -> ButtonMotion {
        if self.reduced_motion {
            let (hover, press) = self.targets(key);
            return ButtonMotion {
                hover,
                press,
                pop: 0.0,
            };
        }
        match self.entries.iter().find(|entry| entry.key == key) {
            Some(entry) => ButtonMotion {
                hover: entry.hover,
                press: entry.press,
                pop: entry.pop,
            },
            None => {
                let (hover, press) = self.targets(key);
                ButtonMotion {
                    hover,
                    press,
                    pop: 0.0,
                }
            }
        }
    }

    /// Advances active springs to `now`; returns `true` while anything moved.
    pub fn step(&mut self, now: Instant) -> bool {
        if self.reduced_motion || self.entries.is_empty() {
            self.entries.clear();
            self.last_step = None;
            return false;
        }
        let dt = self.last_step.map_or(1.0 / 120.0, |last| {
            now.duration_since(last).as_secs_f32().min(0.05)
        });
        self.last_step = Some(now);
        let (hovered, pressed) = (self.hovered, self.pressed);
        for entry in &mut self.entries {
            let hover_to = if hovered == Some(entry.key) { 1.0 } else { 0.0 };
            let press_to = if pressed == Some(entry.key) { 1.0 } else { 0.0 };
            let mut left = dt;
            while left > 0.0 {
                let h = left.min(1.0 / 240.0);
                spring_step(
                    &mut entry.hover,
                    &mut entry.hover_v,
                    hover_to,
                    Self::HOVER_STIFFNESS,
                    Self::HOVER_ZETA,
                    h,
                );
                spring_step(
                    &mut entry.press,
                    &mut entry.press_v,
                    press_to,
                    Self::PRESS_STIFFNESS,
                    Self::PRESS_ZETA,
                    h,
                );
                spring_step(
                    &mut entry.pop,
                    &mut entry.pop_v,
                    0.0,
                    Self::POP_STIFFNESS,
                    Self::POP_ZETA,
                    h,
                );
                left -= h;
            }
        }
        let settle = Self::SETTLE;
        self.entries.retain(|entry| {
            let hover_to = if hovered == Some(entry.key) { 1.0 } else { 0.0 };
            let press_to = if pressed == Some(entry.key) { 1.0 } else { 0.0 };
            (entry.hover - hover_to).abs() > settle
                || entry.hover_v.abs() > settle * 10.0
                || (entry.press - press_to).abs() > settle
                || entry.press_v.abs() > settle * 10.0
                || entry.pop.abs() > settle
                || entry.pop_v.abs() > settle * 10.0
        });
        if self.entries.is_empty() {
            self.last_step = None;
        }
        true
    }
}

/// Draws a complete Golden Gate capsule button with centered label across all interactive states.
#[allow(clippy::too_many_arguments)]
pub fn draw_button(
    canvas: &mut Canvas<'_>,
    text: &mut TextEngine,
    rect: RectF,
    label: &str,
    variant: ButtonVariant,
    look: ButtonLook,
    _glass: GlassProfile,
    tokens: &ThemeTokens,
    s: f32,
) {
    let radius = (rect.height * 0.5).round();
    let fade = |c: u32| {
        if look.disabled {
            with_alpha(c, 0.45)
        } else {
            c
        }
    };

    let (label_color, face) = match variant {
        ButtonVariant::Secondary => {
            canvas.draw_rounded_shadow(rect, radius, 1.5 * s, 0.5 * s, tokens.button_shadow);
            let bg = if look.disabled {
                fade(tokens.control)
            } else if look.pressed {
                tokens.control_pressed
            } else if look.hovered {
                tokens.control_hover
            } else {
                tokens.control
            };
            canvas.fill_rounded_rect(rect, radius, bg);
            canvas.stroke_rounded_rect_specular(rect, radius, tokens.button_rim, 0x10_000000);
            if !look.disabled && look.focused {
                canvas.focus_ring(rect, radius, with_alpha(tokens.blue, 0.75), s);
            }
            (fade(tokens.primary), FontFace::Regular)
        }
        ButtonVariant::Primary => {
            canvas.draw_rounded_shadow(rect, radius, 2.0 * s, 0.5 * s, tokens.button_shadow);
            let bg = if look.disabled {
                fade(tokens.blue)
            } else if look.pressed {
                tokens.blue_row
            } else if look.hovered {
                tokens.blue_hover
            } else {
                tokens.blue
            };
            canvas.fill_rounded_rect(rect, radius, bg);
            canvas.stroke_rounded_rect_specular(rect, radius, 0x38_FFFFFF, 0x14_000000);
            if !look.disabled && look.focused {
                canvas.focus_ring(rect, radius, with_alpha(tokens.blue, 0.75), s);
            }
            (fade(0xFF_FFFFFF), FontFace::Semibold)
        }
    };

    if !label.is_empty() {
        text.draw_text_centered(
            canvas,
            label,
            rect,
            face,
            (Typography::CAPTION * s).round(),
            label_color,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn run_until_still(physics: &mut ButtonPhysics<u8>, start: Instant) -> (Instant, usize) {
        let mut now = start;
        let mut frames = 0;
        while physics.is_moving() {
            now += Duration::from_millis(8);
            physics.step(now);
            frames += 1;
            assert!(frames < 600, "the buttons never came to rest");
        }
        (now, frames)
    }

    #[test]
    fn a_hovered_button_lights_up_and_then_stops_asking_for_frames() {
        let mut physics = ButtonPhysics::<u8>::default();
        let start = Instant::now();
        assert!(!physics.is_moving());
        assert!(physics.set_hovered(Some(1)));
        assert!(!physics.set_hovered(Some(1)));
        assert!(physics.is_moving());
        assert_eq!(physics.motion(1).hover, 0.0);
        physics.step(start + Duration::from_millis(16));
        let early = physics.motion(1).hover;
        assert!(early > 0.0 && early < 1.0);
        let (now, frames) = run_until_still(&mut physics, start);
        assert!(frames < 80);
        assert_eq!(physics.motion(1).hover, 1.0);
        assert!(!physics.step(now + Duration::from_millis(8)));
        physics.set_hovered(None);
        run_until_still(&mut physics, now);
        assert_eq!(physics.motion(1), ButtonMotion::default());
    }

    #[test]
    fn a_press_swells_and_springs_back_and_kick_bounces() {
        let mut physics = ButtonPhysics::<u8>::default();
        let start = Instant::now();
        physics.set_hovered(Some(3));
        physics.set_pressed(Some(3));
        let (now, _) = run_until_still(&mut physics, start);
        assert_eq!(physics.motion(3).press, 1.0);
        physics.set_pressed(None);
        let mut lowest = 1.0f32;
        let mut t = now;
        while physics.is_moving() {
            t += Duration::from_millis(4);
            physics.step(t);
            lowest = lowest.min(physics.motion(3).press);
        }
        assert!(lowest < -0.02);
        assert_eq!(physics.motion(3).press, 0.0);

        physics.kick(7);
        let mut highest = 0.0f32;
        while physics.is_moving() {
            t += Duration::from_millis(4);
            physics.step(t);
            highest = highest.max(physics.motion(7).pop);
        }
        assert!(highest > 0.15);
        assert_eq!(physics.moving().count(), 0);
    }

    #[test]
    fn button_reduced_motion_stays_idle() {
        let mut physics = ButtonPhysics::<u8>::default();
        physics.set_reduced_motion(true);
        assert!(physics.set_hovered(Some(2)));
        assert!(!physics.is_moving());
        assert_eq!(physics.motion(2).hover, 1.0);
        physics.kick(2);
        assert!(!physics.is_moving());
        assert!(!physics.step(Instant::now()));
    }

    #[test]
    fn tinted_and_destructive_ink_follow_theme_tokens() {
        let light = ThemeTokens::light();
        let dark = ThemeTokens::dark();
        assert_eq!(button_ink(ButtonTone::Destructive, &light, false), light.destructive);
        assert_eq!(button_ink(ButtonTone::Destructive, &dark, false), dark.destructive);
        let green = 0xFF_34C759u32;
        assert_eq!(
            button_ink(ButtonTone::Tinted(green & 0x80FF_FFFF), &light, false),
            green
        );
    }

    #[test]
    fn reduced_motion_preserves_instant_press_feedback() {
        let mut phys = ButtonPhysics::default();
        phys.set_reduced_motion(true);
        phys.set_pressed(Some(1u8));
        assert_eq!(phys.motion(1u8).press, 1.0);
        assert_eq!(phys.motion(2u8).press, 0.0);
        assert!(!phys.is_moving());
    }
}
