//! The toolbar's colour on its way from one page's colour to the next, as Safari blends it.

/// The material's spring: Safari 27.2 changes the band and the track at once, while the
/// capsule/tab materials follow with a visible overshoot (a red page goes through 75,12,12
/// before settling at 60,16,17) over roughly 0.6–1.0 s. A damped spring at 19 rad/s, zeta 0.36
/// peaks around 0.18 s with ~30% overshoot and settles in ~0.6–0.7 s.
const SPRING_OMEGA: f32 = 19.0;
const SPRING_ZETA: f32 = 0.36;

/// Safari 27.2's neutral dark chrome band over a page that gives no usable colour (light page,
/// gradient, photo, canvas): measured (29,29,29) on the WSM across the 40 solid and special pages.
pub(super) const NEUTRAL_BAND: u32 = 0xFF_1D1D1D;

/// From this on a page is a light one to Safari 27.2's toolbar, of 0 for black to 1 for white.
const PAGE_LIGHT_FROM: f64 = 0.5;

/// Whether a page of this colour is a dark one to the toolbar, by the sum Safari 27.2 itself does:
/// Rec. 709's weights over the sRGB values as they are, **not** made linear first. It is not what
/// ink reads best over (`is_dark_color`): pure red (.213) and the emerald #0FA36B (.49996) are
/// dark pages here, #7E7E7E too, and #808080 (.502) is a light one. All of them were seen in it.
/// Used where dark takes a page's colour or leaves it, and where a dark page keeps the dark
/// toolbar in light.
pub(super) fn page_is_dark(page: u32) -> bool {
    let c = |shift: u32| f64::from((page >> shift) & 0xFF) / 255.0;
    0.2126 * c(16) + 0.7152 * c(8) + 0.0722 * c(0) < PAGE_LIGHT_FROM
}

/// The toolbar's colour for a page of colour `page` in an interface that is `dark` (whose own
/// colour is `base`). In dark appearance Safari takes the page's colour only below its dark cut
/// and keeps the interface's neutral above it. In light appearance Safari takes the page's colour
/// for every page (a dark page keeps its dark band and receives the dark glass), and only a page
/// with no usable colour at all falls back to the interface's own.
pub(super) fn toolbar_tint(base: u32, page: u32, dark: bool) -> u32 {
    if !dark || page_is_dark(page) {
        page | 0xFF00_0000
    } else {
        base | 0xFF00_0000
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Fade {
    /// The colour the band and the track show: Safari changes them at once.
    to: u32,
    /// The colour the capsules and the active tab are built from: a spring on its way to `to`.
    mat: [f32; 3],
    vel: [f32; 3],
    /// Nothing shown yet: the first colour comes at once.
    started: bool,
}

fn channels(argb: u32) -> [f32; 3] {
    [((argb >> 16) & 0xFF) as f32, ((argb >> 8) & 0xFF) as f32, (argb & 0xFF) as f32]
}

fn colour(rgb: [f32; 3]) -> u32 {
    let c = |v: f32| v.round().clamp(0.0, 255.0) as u32;
    0xFF00_0000 | c(rgb[0]) << 16 | c(rgb[1]) << 8 | c(rgb[2])
}

impl Fade {
    /// Heads for `to` from what is shown now.
    pub(super) fn aim(&mut self, to: u32) {
        if !self.started {
            *self = Self {
                to,
                mat: channels(to),
                vel: [0.0; 3],
                started: true,
            };
        } else if to != self.to {
            self.to = to;
        }
    }

    /// The colour the band and the track show: the page's, at once, as Safari's do.
    pub(super) fn now(&self) -> u32 {
        self.to
    }

    /// The colour the capsules and the active tab are built from: on its way to the band's own,
    /// overshooting as Safari's material does. At rest it is exactly the band.
    pub(super) fn material(&self) -> u32 {
        colour(self.mat)
    }

    /// All of it is there at once. The spring is for going from one page to another: when light
    /// becomes dark the page, the band and the glass are one, and change as one.
    pub(super) fn settle(&mut self) {
        self.mat = channels(self.to);
        self.vel = [0.0; 3];
    }

    pub(super) fn moving(&self) -> bool {
        if !self.started {
            return false;
        }
        let target = channels(self.to);
        (0..3).any(|i| (self.mat[i] - target[i]).abs() > 0.05 || self.vel[i].abs() > 0.05)
    }

    pub(super) fn step(&mut self, dt: f32, reduced: bool) {
        if !self.started {
            return;
        }
        let target = channels(self.to);
        if reduced {
            self.settle();
            return;
        }
        let dt = dt.clamp(0.0, 0.05);
        if dt <= 0.0 {
            return;
        }
        // Sub-step so a slow frame (or a test calling step with a coarse dt) integrates the same.
        let steps = ((dt / 0.008).ceil() as usize).clamp(1, 8);
        let h = dt / steps as f32;
        for _ in 0..steps {
            for ((mat, vel), target) in self.mat.iter_mut().zip(&mut self.vel).zip(target) {
                let accel = -SPRING_OMEGA * SPRING_OMEGA * (*mat - target) - 2.0 * SPRING_ZETA * SPRING_OMEGA * *vel;
                *vel += accel * h;
                *mat = (*mat + *vel * h).clamp(-64.0, 319.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_theme_is_there_at_once() {
        let mut fade = Fade::default();
        fade.aim(0xFF_1D1D1D);
        fade.aim(0xFF_FFFFFF);
        fade.step(0.05, false);
        assert!(fade.moving() && fade.material() != fade.now());
        fade.settle();
        assert!(!fade.moving());
        assert_eq!((fade.now(), fade.material()), (0xFF_FFFFFF, 0xFF_FFFFFF));
    }

    #[test]
    fn a_page_against_the_interface_only_tints_it() {
        let dark_base = 0xFF_1C1C1E;
        assert_eq!(toolbar_tint(dark_base, 0xFF_202830, true), 0xFF_202830, "a dark page in dark");
        // Each of these was seen in Safari 27.2 itself, in dark.
        for page in [0xFF_FF0000, 0xFF_E02020, 0xFF_CC2222, 0xFF_0066FF, 0xFF_0FA36B, 0xFF_777C85, 0xFF_7E7E7E] {
            assert_eq!(toolbar_tint(dark_base, page, true), page, "{page:08X} is a dark page");
        }
        for page in [0xFF_808080, 0xFF_00C040, 0xFF_FFFFFF] {
            assert_eq!(toolbar_tint(dark_base, page, true), dark_base, "{page:08X} is a light page");
        }
        assert_eq!(toolbar_tint(dark_base, 0xFF_17C7E6, true), dark_base, "cyan is too bright to tint in dark");
        assert_eq!(toolbar_tint(dark_base, 0xFF_1FAE4A, true), dark_base, "green (.541) stays neutral in dark");
        assert_eq!(toolbar_tint(dark_base, 0xFF_F07818, true), dark_base, "orange leaves no hint in dark");
        let white = toolbar_tint(dark_base, 0xFF_FFFFFF, true);
        assert!((white >> 16 & 0xFF) < 0x40, "white stays dark: {white:08X}");
        let light_base = 0xFF_FBFBFB;
        let black = toolbar_tint(light_base, 0xFF_000000, false);
        assert_eq!(black, 0xFF_000000, "in light appearance a black page keeps its dark band and dark glass");
        assert_eq!(toolbar_tint(light_base, 0xFF_17C7E6, false), 0xFF_17C7E6, "a bright page tints the light chrome");
        assert_eq!(toolbar_tint(light_base, 0xFF_E02020, false), 0xFF_E02020, "a dark-red page tints the light appearance too");
    }

    #[test]
    fn the_colour_blends_and_stops() {
        let mut fade = Fade::default();
        fade.aim(0xFF_000000);
        assert!(!fade.moving(), "the first comes at once");
        assert_eq!(fade.material(), 0xFF_000000);
        // The band changes at once; the material springs after it.
        fade.aim(0xFF_C80000);
        assert_eq!(fade.now(), 0xFF_C80000, "band and track are immediate");
        assert_eq!(fade.material(), 0xFF_000000, "the material starts from what it showed");
        assert!(fade.moving());
        fade.step(0.04, false);
        let early = (fade.material() >> 16) & 0xFF;
        assert!(early > 20 && early < 200, "on its way: {early}");
        // A damped spring overshoots the target, as Safari's capsules do (60,16,17 -> 75,12,12).
        let mut peak = 0;
        let mut peak_red = 0;
        for _ in 0..30 {
            fade.step(0.01, false);
            let red = (fade.material() >> 16) & 0xFF;
            peak = peak.max(red);
            if red > 200 {
                peak_red = red;
            }
        }
        assert!(peak > 200, "the spring overshoots the 200 target: {peak}");
        let _ = peak_red;
        // It settles exactly on the target and stops asking for frames.
        for _ in 0..300 {
            fade.step(0.01, false);
        }
        assert_eq!(fade.material(), 0xFF_C80000);
        assert_eq!(fade.now(), 0xFF_C80000);
        assert!(!fade.moving());
        // Turning back mid-flight aims the band at once and pulls the material from where it is.
        fade.aim(0xFF_000000);
        fade.step(0.10, false);
        fade.aim(0xFF_FFFFFF);
        assert_eq!(fade.now(), 0xFF_FFFFFF);
        let before = fade.material();
        assert!((before >> 16) & 0xFF < 255, "the material is still on its way: {before:08X}");
        fade.aim(0xFF_123456);
        fade.step(0.0, true);
        assert_eq!(fade.material(), 0xFF_123456, "reduced motion jumps");
        assert_eq!(fade.now(), 0xFF_123456);
        assert!(!fade.moving());
    }
}
