//! Unified damped springs with deterministic 0%-idle settling.

pub use crate::scroll::SmoothScroller;

/// Motion accessibility preference for springs and liquid morph transitions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MotionPreference {
    /// Full spring physics and Liquid Glass morphs.
    #[default]
    Full,
    /// Replaces springs and liquid morphs with immediate settles to respect reduced-motion
    /// preferences (OS `SPI_GETCLIENTAREAANIMATION` or `Appearance::reduce_motion`).
    Reduced,
}

impl MotionPreference {
    #[inline]
    pub const fn from_reduced(reduced: bool) -> Self {
        if reduced { Self::Reduced } else { Self::Full }
    }

    #[inline]
    pub const fn is_reduced(self) -> bool {
        matches!(self, Self::Reduced)
    }
}

/// The curve through `(x1, y1)` and `(x2, y2)` that CSS and Core Animation time with, at `u`.
pub fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, u: f32) -> f32 {
    if u <= 0.0 || u >= 1.0 {
        return u.clamp(0.0, 1.0);
    }
    let at = |a: f32, b: f32, t: f32| 3.0 * (1.0 - t).powi(2) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t;
    let (mut low, mut high) = (0.0f32, 1.0f32);
    for _ in 0..20 {
        let mid = (low + high) * 0.5;
        if at(x1, x2, mid) < u { low = mid } else { high = mid }
    }
    at(y1, y2, (low + high) * 0.5)
}

/// Parameters for a damped second-order spring (`zeta < 1.0` overshoots).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringSpec {
    pub stiffness: f32,
    pub zeta: f32,
    pub pos_eps: f32,
    pub vel_eps: f32,
}

impl SpringSpec {
    /// Switch track/knob slide (slight playful overshoot).
    pub const SWITCH_POSITION: Self = Self {
        stiffness: 260.0,
        zeta: 0.68,
        pos_eps: 0.004,
        vel_eps: 0.01,
    };
    /// Liquid Glass knob morph (solid ↔ refracting lens).
    pub const LIQUID_MORPH: Self = Self {
        stiffness: 420.0,
        zeta: 0.62,
        pos_eps: 0.002,
        vel_eps: 0.01,
    };
    /// Drag-velocity squash/stretch (near critically damped).
    pub const LIQUID_STRETCH: Self = Self {
        stiffness: 320.0,
        zeta: 0.80,
        pos_eps: 0.002,
        vel_eps: 0.01,
    };
    /// Gliding sidebar & menu hover/selection pills (matches `glass_menu` feel).
    pub const SIDEBAR_PILL: Self = Self {
        stiffness: 880.0,
        zeta: 0.978,
        pos_eps: 0.3,
        vel_eps: 2.0,
    };
    /// Standard interactive UI hover / press / toggle pop.
    pub const CONTROL_POP: Self = Self {
        stiffness: 520.0,
        zeta: 0.78,
        pos_eps: 0.002,
        vel_eps: 0.01,
    };
    /// Critically-damped desktop icon/label glide (no overshoot).
    pub const DESKTOP_GLIDE: Self = Self {
        stiffness: 225.0,
        zeta: 1.0,
        pos_eps: 0.04,
        vel_eps: 1.0,
    };
}

/// One semi-implicit Euler step of a damped spring (`zeta < 1` overshoots).
#[inline]
pub fn spring_step(x: &mut f32, v: &mut f32, target: f32, stiffness: f32, zeta: f32, dt: f32) {
    let damping = 2.0 * zeta * stiffness.sqrt();
    *v += (stiffness * (target - *x) - damping * *v) * dt;
    *x += *v * dt;
}

/// Advances a damped spring across `dt` using `1/240s` sub-steps (clamped at `1/30s`) so it
/// stays unconditionally stable across 60 Hz, 120 Hz, and 240 Hz displays.
#[inline]
pub fn spring_substep(x: &mut f32, v: &mut f32, target: f32, stiffness: f32, zeta: f32, dt: f32) {
    let mut left = dt.clamp(0.0, 1.0 / 30.0);
    while left > 0.0 {
        let h = left.min(1.0 / 240.0);
        left -= h;
        spring_step(x, v, target, stiffness, zeta, h);
    }
}

/// Self-contained 1D damped spring that snaps cleanly to `target` once settled (0% idle cost).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DampedSpring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub spec: SpringSpec,
}

impl DampedSpring {
    pub const fn new(initial: f32, spec: SpringSpec) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            spec,
        }
    }

    #[inline]
    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    #[inline]
    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    #[inline]
    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() <= self.spec.pos_eps
            && self.velocity.abs() <= self.spec.vel_eps
    }

    #[inline]
    pub fn is_moving(&self) -> bool {
        !self.is_settled()
    }

    /// Steps by `dt` seconds. Returns `true` if the value changed (caller should repaint).
    pub fn step(&mut self, dt: f32) -> bool {
        self.step_with_motion(dt, MotionPreference::Full)
    }

    /// Steps by `dt` seconds honoring `motion`. Under [`MotionPreference::Reduced`], snaps
    /// immediately to `target` with zero velocity and settles to 0% idle.
    pub fn step_with_motion(&mut self, dt: f32, motion: MotionPreference) -> bool {
        if motion.is_reduced() {
            let changed = self.value != self.target || self.velocity != 0.0;
            self.value = self.target;
            self.velocity = 0.0;
            return changed;
        }
        if self.is_settled() {
            let changed = self.value != self.target || self.velocity != 0.0;
            self.value = self.target;
            self.velocity = 0.0;
            return changed;
        }
        let before = self.value;
        spring_substep(
            &mut self.value,
            &mut self.velocity,
            self.target,
            self.spec.stiffness,
            self.spec.zeta,
            dt,
        );
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return true;
        }
        (self.value - before).abs() > 1e-6 || self.is_moving()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damped_spring_converges_and_reaches_zero_idle() {
        let mut s = DampedSpring::new(0.0, SpringSpec::SWITCH_POSITION);
        s.set_target(1.0);
        assert!(s.is_moving());
        for _ in 0..240 {
            s.step(1.0 / 120.0);
        }
        assert!(s.is_settled());
        assert_eq!(s.value, 1.0);
        assert_eq!(s.velocity, 0.0);
        assert!(!s.step(1.0 / 120.0));
    }

    #[test]
    fn reduced_motion_snaps_springs_immediately() {
        let mut s = DampedSpring::new(0.0, SpringSpec::CONTROL_POP);
        s.set_target(1.0);
        assert!(s.step_with_motion(1.0 / 120.0, MotionPreference::Reduced));
        assert_eq!(s.value, 1.0);
        assert_eq!(s.velocity, 0.0);
        assert!(s.is_settled());
        assert!(!s.step_with_motion(1.0 / 120.0, MotionPreference::Reduced));
    }
}
