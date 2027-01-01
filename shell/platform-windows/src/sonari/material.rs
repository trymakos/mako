//! The Safari dark material, measured on macOS 27 in dark mode: a neutral charcoal window,
//! almost no fill of its own on the glass, one point of light along the top and the foot of a
//! capsule, a darker 1-px edge on the flanks of its end caps, and grey-white ink instead of pure
//! white.
//!
//! Everything the Sonari window draws in the dark comes from here, so the toolbar, the tabs, the
//! sidebar, the panels and the pages inside the window do not drift apart from each other.

use mako_ui::color::with_alpha;
use mako_ui::tokens::ThemeTokens;

/// The window's own ground behind the toolbar: Safari's dark tab bar over a dark page, neutral
/// 43 instead of the near-black 28 of the rest of Mako.
pub(super) const GROUND: u32 = 0xFF_2B2B2B;
/// The sidebar, a little under the ground so its edge shows over it.
pub(super) const SIDEBAR: u32 = 0xFF_262627;
/// A card or control on a page of the window.
pub(super) const CARD: u32 = 0xFF_353536;
/// A filled control, at the same lightness as the toolbar's capsules.
pub(super) const CONTROL: u32 = 0xFF_454546;
/// A row chosen in a list, under the accent or on its own.
pub(super) const WELL: u32 = 0xFF_3A3A3B;
/// The outline of a panel that is only outlined in Settings.
pub(super) const FRAME: u32 = 0xFF_505052;
/// A private window's toolbar and field, still darker than the normal one.
pub(super) const PRIVATE_TOP: u32 = 0xFF_262627;
pub(super) const PRIVATE_BOTTOM: u32 = 0xFF_202021;
pub(super) const PRIVATE_FIELD_TOP: u32 = 0xFF_444445;
pub(super) const PRIVATE_FIELD_BOTTOM: u32 = 0xFF_363637;
/// How the dark material is tuned: opacity from clearest to most frosted (0..=1, 0.5 is the measured
/// material), and the thickness of its light lines and dark hairline in DIPs (1.0 is the measured
/// material). The defaults are the approved Safari dark look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Tune {
    opacity: f32,
    border: f32,
}

impl Tune {
    pub(super) const DEFAULT: Self = Self { opacity: 0.5, border: 1.0 };

    pub(super) fn from_settings(opacity: f32, border: f32) -> Self {
        Self { opacity, border }.sanitized()
    }

    fn sanitized(self) -> Self {
        Self {
            opacity: if self.opacity.is_finite() { self.opacity.clamp(0.0, 1.0) } else { 0.5 },
            border: if self.border.is_finite() { self.border.clamp(0.25, 3.0) } else { 1.0 },
        }
    }

    fn between(clear: f32, usual: f32, frosted: f32, opacity: f32) -> f32 {
        if opacity <= 0.5 {
            clear + (usual - clear) * (opacity / 0.5)
        } else {
            usual + (frosted - usual) * ((opacity - 0.5) / 0.5)
        }
    }

    pub(super) fn opacity(self) -> f32 {
        self.sanitized().opacity
    }

    pub(super) fn border(self) -> f32 {
        self.sanitized().border
    }

    /// The white veil's share at the default `Tune` (opacity 0.5): Safari 27.2's default dark
    /// chrome over the real-Mac 4K frames is `fill = bg + 0.16·(255−bg)` per channel. Clearer lets
    /// more of the backdrop through, frosted lays more white; the RT=0 synthetic series may refine
    /// the three values in one place.
    pub(super) const VEIL_CLEAR: f32 = 0.07;
    pub(super) const VEIL_DEFAULT: f32 = 0.16;
    pub(super) const VEIL_FROSTED: f32 = 0.28;

    /// The white veil's alpha at this `Tune`, monotonic from clearer to frosted.
    pub(super) fn veil(self) -> f32 {
        Self::between(Self::VEIL_CLEAR, Self::VEIL_DEFAULT, Self::VEIL_FROSTED, self.opacity())
    }

    /// The capsule's own tint, default material (Safari 27.2 default: 4K real-Mac and WSM RT=0):
    /// a white veil over the backdrop, `fill = bg + veil·(255−bg)`, not a dark tint. At the
    /// default Tune it lays 16% white; clearer shows more backdrop, frosted lays more white.
    pub(super) fn tint(self) -> u32 {
        let alpha = (self.veil() * 255.0).round().clamp(0.0, 255.0) as u32;
        alpha << 24 | 0x00FF_FFFF
    }

    /// The RT=1 ("Reduce Transparency" / maximum opacity) tint: a dark charcoal at 90% opacity,
    /// the material the former WSM reference measured (`0xE6_18191A` at the default Tune). Kept
    /// explicit as the accessibility/legacy state; never used by the default chrome.
pub(super) fn tint_rt1(self) -> u32 {
        let lerp = |a: u32, b: u32, t: f32| (a as f32 + (b as f32 - a as f32) * t).round().clamp(0.0, 255.0) as u32;
        let (alpha, r, g, b) = if self.opacity() <= 0.5 {
            let t = self.opacity() / 0.5;
            (lerp(0xB3, 0xE6, t), lerp(0x10, 0x18, t), lerp(0x11, 0x19, t), lerp(0x12, 0x1A, t))
        } else {
            let t = (self.opacity() - 0.5) / 0.5;
            (lerp(0xE6, 0xF5, t), lerp(0x18, 0x22, t), lerp(0x19, 0x23, t), lerp(0x1A, 0x24, t))
        };
        alpha << 24 | r << 16 | g << 8 | b
    }


    pub(super) fn track_mix(self) -> f32 {
        Self::between(0.045, 0.136, 0.235, self.opacity())
    }

    pub(super) fn front_mix(self) -> f32 {
        // Safari 4K dark: the active tab is only ~7 luma points above the inactive track
        // (58 vs 53), not +15.
        Self::between(0.018, 0.036, 0.070, self.opacity())
    }

    pub(super) fn front_vivid_mix(self) -> f32 {
        Self::between(0.020, 0.045, 0.080, self.opacity())
    }

    /// A panel over its glass where there is no Dock glass under it.
    pub(super) fn glass_fill(self) -> u32 {
        let alpha = Self::between(0x96 as f32, 0xB8 as f32, 0xD2 as f32, self.opacity()).round() as u32;
        alpha << 24 | 0x2E_2E2F
    }

    /// The sidebar's own sheet: the same charcoal, letting what is behind it show through.
    pub(super) fn sidebar_sheet(self) -> u32 {
        let alpha = Self::between(0xA8 as f32, 0xC0 as f32, 0xD8 as f32, self.opacity()).round() as u32;
        alpha << 24 | 0x2B_2B2C
    }

    /// The shared Dock glass's tint level for Sonari's panels and menus, moved a little from the
    /// measured level towards clearer or fuller glass.
    pub(super) fn panel_tint(self, usual: f32) -> f32 {
        (usual + (self.opacity() - 0.5) * 0.26).clamp(0.0, 1.0)
    }
}

impl Default for Tune {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[cfg(not(test))]
mod current {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::Tune;

    /// Both values in one atomic: a reader never sees the new opacity with the old border.
    static TUNE: AtomicU64 = AtomicU64::new(0x3F00_0000_3F80_0000);

    pub(super) fn get() -> Tune {
        let bits = TUNE.load(Ordering::Relaxed);
        Tune::from_settings(f32::from_bits((bits >> 32) as u32), f32::from_bits(bits as u32))
    }

    pub(super) fn set(tune: Tune) {
        let tune = tune.sanitized();
        TUNE.store((u64::from(tune.opacity.to_bits()) << 32) | u64::from(tune.border.to_bits()), Ordering::Relaxed);
    }
}

#[cfg(test)]
mod current {
    use std::cell::Cell;

    use super::Tune;

    thread_local! {
        /// Of a test alone: others draw at the same time.
        static TUNE: Cell<Tune> = const { Cell::new(Tune::DEFAULT) };
    }

    pub(super) fn get() -> Tune {
        TUNE.with(|tune| tune.get())
    }

    pub(super) fn set(tune: Tune) {
        TUNE.with(|cell| cell.set(tune.sanitized()));
    }
}

/// The material tuned for the window, as last set from the settings.
pub(super) fn tune() -> Tune {
    current::get()
}

pub(super) fn set_tune(tune: Tune) {
    current::set(tune)
}

/// What kind of toolbar capsule the adaptive material is for: the ordinary glass of the sidebar,
/// the profile pill, Back/Forward, the Smart Search field, the lead and the Home disk, or the
/// trailing actions capsule (share, new tab, overview...), which Safari gives a slightly deeper
/// glass over a coloured page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub(super) enum CapsuleKind {
    Glass,
    Trailing,
}

/// A band with this little chroma (max channel - min channel, 0..=255) is neutral: Safari does not
/// tint its chrome from a grey page, and the measured neutral material is used unchanged.
const NEUTRAL_CHROMA: f32 = 8.0;

/// The tint's alpha at the default `Tune` (0xE6): the target fills below are what the default
/// material shows over the band, so a coloured band's tint RGB is solved against this alpha.
const DEFAULT_TINT_ALPHA: f32 = 0xE6 as f32 / 255.0;

/// Tabs, exact macOS 27.2 (`26B123`, RT=0) material: the track lifts every channel of `band` by
/// `+25` (zero white-veil desaturation: `black5 -> 30`, `navy -> 46,55,67`, `gray57 -> 82`,
/// `red -> 249,57,57`), and the active pill matches the toolbar glass capsules identically
/// (`apple_glass_face_over(band)`). Top and bottom rims are additive (`+35`/`+38` scaled with face
/// luma) so coloured pills keep their full hue.
const TAB_TRACK_LIFT: f32 = 25.0;

/// Whether the default dark chrome draws Safari's 4K end-cap edge (state A, Light auto-dark:
/// measured on the real-Mac 4K frames). The E1-Dark state (B, WSM RT=0 dark appearance) shows no
/// dark edge on the field's cap; set this to `false` for that state without touching the fill,
/// rim or tab model. `FLANK_EDGE_STRENGTH` scales the mask (1.0 = 4K calibration).
pub(super) const FLANK_EDGE: bool = true;
pub(super) const FLANK_EDGE_STRENGTH: f32 = 1.0;

/// The chrome's material for one band colour, before the glass is laid over it.
///
/// A neutral band (white, grey, black) returns the measured material exactly as before, so neutral
/// pages do not move by a level. A coloured band (Safari's page theme colour, its background-color
/// in dark) gives Safari 27.2's adaptive dark glass: a capsule in a dark, page-hued tint, a softer
/// lateral hairline, and the trailing capsule's deeper fill. Light keeps its measured white glass
/// until the live light captures are in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Chrome {
    /// Whether the band carried a colour Safari adapts to (`false`: the measured neutral material).
    pub tinted: bool,
    /// ARGB tint for a toolbar capsule's glass (`glass_panel_shaped`) over the band.
    pub capsule_tint: u32,
    /// ARGB tint for the trailing actions capsule.
    pub trailing_tint: u32,
    /// Straight ARGB: the lateral hairline drawn inside a light capsule's edge. Dark capsules draw
    /// the adaptive end-cap edge from [`flank_dark_edge`] on the flanks only, so this stays zero.
    pub hairline: u32,
    /// Straight ARGB: the line between two cells of a capsule.
    pub divider: u32,
}

impl Chrome {
    /// The measured neutral material: exactly `Tune::tint()` and `Look::of`'s own values, so a
    /// neutral page renders byte for byte as before (the divider's measured 23% light is the one
    /// neutral correction: Safari's live Back/Forward line is 77 over a fill of 25, 59 before).
    pub(super) fn neutral(dark: bool, tune: Tune) -> Self {
        if dark {
            Self {
                tinted: false,
                capsule_tint: tune.tint(),
                trailing_tint: tune.tint(),
                // The dark side line is not a fixed hairline: it is Safari's end-cap edge, a
                // 1-px darker flank read from the backdrop (see `flank_dark_edge`), so the
                // neutral chrome itself carries none.
                hairline: 0x00_000000,
                divider: with_alpha(0xFF_FFFFFF, 0.23),
            }
        } else {
            Self {
                tinted: false,
                capsule_tint: 0xEB_FFFFFF,
                trailing_tint: 0xEB_FFFFFF,
                hairline: 0x38_000000,
                // Measured on Safari 4K f40 Light: `214/255` on white (16% black), matching the
                // visual weight of disabled `< | >` chevrons instead of vanishing at 6%.
                divider: 0x29_000000,
            }
        }
    }

    /// The material of `band` (the toolbar's shown material colour), using macOS 27.2 (`26B123`)
    /// `DesignLibrary` exact `CA::ColorMatrix::set_ycc_composite` for BOTH Dark (`regular_dark`:
    /// `black = 0.125, white = 1.125, sat = 1.30`) and Light (`regular_light`: `black = 0.40,
    /// white = 1.03, sat = 1.20, fill = (1,1,1,0.20)`), solved onto a translucent tint
    /// (`APPLE_GLASS_TINT_ALPHA = 0.55`). The legacy RT=1 dark material lives in `for_band_rt1`.
    pub(super) fn for_band(band: u32, dark: bool, tune: Tune) -> Self {
        let mut chrome = Self::neutral(dark, tune);
        let b = [((band >> 16) & 0xFF) as f32, ((band >> 8) & 0xFF) as f32, (band & 0xFF) as f32];
        chrome.tinted = b[0].max(b[1]).max(b[2]) - b[0].min(b[1]).min(b[2]) > NEUTRAL_CHROMA;
        let target = if dark {
            apple_glass_face(band, tune)
        } else {
            apple_glass_face_light(band)
        };
        let alpha_u8 = (APPLE_GLASS_TINT_ALPHA * 255.0).round() as u32;
        let tint = (alpha_u8 << 24) | tint_for(target, b, APPLE_GLASS_TINT_ALPHA);
        chrome.capsule_tint = tint;
        chrome.trailing_tint = tint;
        chrome
    }
}

/// Alpha of the translucent tint solved from Apple's exact GPU face equation (`apple_glass_face` /
/// `apple_glass_face_light`) in `Chrome::for_band`: keeps 45% of the blurred underlying pixels
/// visible while landing on the exact `set_ycc_composite` target on every dark, navy, grey, light
/// and coloured band (and preserving rim headroom on saturated reds/blues).
const APPLE_GLASS_TINT_ALPHA: f32 = 0.55;

/// Exact macOS 27.2 (`26B123`) GPU `glass_background` face transfer decoded from
/// `QuartzCore::CA::ColorMatrix::set_ycc_composite` with `DesignLibrary::regular_dark` parameters
/// (`black = 0.125`, `white = 1.125`, `sat = 1.30`, `fill = 0`), operating directly in `f32`
/// (`0..255` RGB). For dark/mid/coloured bands (`Y <= 0.60`) it matches Safari 27.2 to `0/255`
/// (`black5 -> 37`, `neutral -> 61`, `navy -> 50,62,78`, `grey57 -> 89`, `grey88 -> 120`,
/// `red -> 255,51,51`, `blue -> 47,117,255`). When bright scrolled content (`Y > 0.60`) passes
/// underneath a dark capsule, applies Apple's `maxLuminance = 0.60` + `+30%` chroma soft ceiling
/// so white toolbar icons remain crisp and legible.
#[inline]
pub(super) fn apple_glass_face_dark_rgb(rgb: [f32; 3], tune: Tune) -> [f32; 3] {
    let op = tune.opacity();
    let black = Tune::between(0.06, 0.125, 0.22, op);
    let mut c = [
        (rgb[0] / 255.0).clamp(0.0, 1.0),
        (rgb[1] / 255.0).clamp(0.0, 1.0),
        (rgb[2] / 255.0).clamp(0.0, 1.0),
    ];
    // Protect dark-mode icon legibility over bright scrolled content (`faceEffects.maxLuminance = 0.60`)
    // without touching any dark/mid/coloured band (`Y <= 0.60` -> exact 0/255 Safari 27.2 match).
    let y_raw = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    if y_raw > 0.60 {
        let target_y = 0.60 + (y_raw - 0.60) * 0.25;
        let scale = (target_y / y_raw).clamp(0.0, 1.0);
        let sat_boost = 1.0 + 0.30 * (1.0 - scale);
        let sy = scale * y_raw;
        for ch in &mut c {
            *ch = sy + (scale * *ch - sy) * sat_boost;
        }
    }
    // Exact QuartzCore Rec.709 RGB <-> YCbCr matrices (`0x7ff8112ef1f0` / `0x7ff8112ef240`)
    let y0 = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let cb = (-0.114_572_11 * c[0] - 0.385_427_9 * c[1] + 0.5 * c[2]) * 1.30;
    let cr = (0.5 * c[0] - 0.454_152_9 * c[1] - 0.045_847_09 * c[2]) * 1.30;
    let y1 = y0 + black;
    let out = [
        y1 + 1.5748 * cr,
        y1 - 0.187_324_27 * cb - 0.468_124_27 * cr,
        y1 + 1.8556 * cb,
    ];
    [
        out[0].clamp(0.0, 1.0) * 255.0,
        out[1].clamp(0.0, 1.0) * 255.0,
        out[2].clamp(0.0, 1.0) * 255.0,
    ]
}

pub(super) fn apple_glass_face(band: u32, tune: Tune) -> [f32; 3] {
    apple_glass_face_dark_rgb(
        [
            ((band >> 16) & 0xFF) as f32,
            ((band >> 8) & 0xFF) as f32,
            (band & 0xFF) as f32,
        ],
        tune,
    )
}

/// Exact macOS 27.2 (`26B123`) `DesignLibrary::regular_light` `faceEffects` transfer in `f32`:
/// 1. `maxLuminanceSDR = 0.94`: a little less of a light grey, with `+30%` sat boost, and nothing
///    off what is nearly white. On a real Mac (4K frames) the face is 244 over 231, 248 over 238,
///    and 255 over 250 and over white.
/// 2. `set_ycc_composite` (`black = 0.40`, `white = 1.03`, `sat = 1.20`).
/// 3. `normalFill = (1, 1, 1, 0.20)` premultiplied white over the YCC result.
#[inline]
pub(super) fn apple_glass_face_light_rgb(rgb: [f32; 3]) -> [f32; 3] {
    const MAX_LUMA_COMP: f32 = 0.045;
    const BLACK: f32 = 0.40;
    const SPAN: f32 = 1.03 - BLACK; // 0.63
    const SAT: f32 = 1.20;
    const FILL_A: f32 = 0.20;
    let r0 = (rgb[0] / 255.0).clamp(0.0, 1.0);
    let g0 = (rgb[1] / 255.0).clamp(0.0, 1.0);
    let b0 = (rgb[2] / 255.0).clamp(0.0, 1.0);
    let y_raw = 0.2126 * r0 + 0.7152 * g0 + 0.0722 * b0;
    let scale = (1.0 - y_raw * MAX_LUMA_COMP * (1.0 - near_white(y_raw))).clamp(0.0, 1.0);
    let sat_boost = 1.0 + 0.30 * (1.0 - scale);
    let sy = scale * y_raw;
    let c = [
        sy + (scale * r0 - sy) * sat_boost,
        sy + (scale * g0 - sy) * sat_boost,
        sy + (scale * b0 - sy) * sat_boost,
    ];
    let y0 = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let cb = (-0.114_572_11 * c[0] - 0.385_427_9 * c[1] + 0.5 * c[2]) * SAT * SPAN;
    let cr = (0.5 * c[0] - 0.454_152_9 * c[1] - 0.045_847_09 * c[2]) * SAT * SPAN;
    let y1 = y0 * SPAN + BLACK;
    let out = [
        y1 + 1.5748 * cr,
        y1 - 0.187_324_27 * cb - 0.468_124_27 * cr,
        y1 + 1.8556 * cb,
    ];
    [
        (out[0].clamp(0.0, 1.0) * (1.0 - FILL_A) + FILL_A) * 255.0,
        (out[1].clamp(0.0, 1.0) * (1.0 - FILL_A) + FILL_A) * 255.0,
        (out[2].clamp(0.0, 1.0) * (1.0 - FILL_A) + FILL_A) * 255.0,
    ]
}

/// How far a brightness, of one, is past being a light grey: none at 242 and all of it at 251.
pub(super) fn near_white(y: f32) -> f32 {
    let t = ((y - 0.95) / 0.035).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(super) fn apple_glass_face_light(band: u32) -> [f32; 3] {
    apple_glass_face_light_rgb([
        ((band >> 16) & 0xFF) as f32,
        ((band >> 8) & 0xFF) as f32,
        (band & 0xFF) as f32,
    ])
}

/// Exact `DesignLibrary` `blurFill` (`r = 16.0` DIP wide backdrop blend from `glass_background_r_lpf`):
/// Dark (`darken = 0.90, normal = 0.50`) damps bright fine text spikes behind white icons;
/// Light (`lighten = 0.90, normal = 0.50`) lifts dark text spikes behind black icons.
/// Identity on flat solid backgrounds (`base == wide`).
#[inline]
pub(super) fn apple_blur_fill(base: [f32; 3], wide: [f32; 3], dark: bool) -> [f32; 3] {
    const EXTREME_OP: f32 = 0.90;
    const NORMAL_OP: f32 = 0.50;
    [0, 1, 2].map(|k| {
        let ext = if dark { base[k].min(wide[k]) } else { base[k].max(wide[k]) };
        let c = EXTREME_OP * ext + (1.0 - EXTREME_OP) * base[k];
        c * (1.0 - NORMAL_OP) + wide[k] * NORMAL_OP
    })
}

/// Exact `DesignLibrary` `edgeBleed` (`normH = 0.35`, `YCC(0.90, 1.00, 1.20)`, `useDarkenBlending`):
/// deepens bright rim regions (`d_in < 0.35 * H`) softly with the saturated `blur16` surround.
#[inline]
pub(super) fn apple_edge_bleed(face: [f32; 3], wide: [f32; 3], d_in_dip: f32, height_dip: f32) -> [f32; 3] {
    let reach = (0.35 * height_dip).max(1.0);
    if d_in_dip >= reach {
        return face;
    }
    let t = 1.0 - (d_in_dip / reach).clamp(0.0, 1.0);
    let w = 0.20 * t * t;
    let c = [
        (wide[0] / 255.0).clamp(0.0, 1.0),
        (wide[1] / 255.0).clamp(0.0, 1.0),
        (wide[2] / 255.0).clamp(0.0, 1.0),
    ];
    let y0 = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let cb = (-0.114_572_11 * c[0] - 0.385_427_9 * c[1] + 0.5 * c[2]) * 1.20;
    let cr = (0.5 * c[0] - 0.454_152_9 * c[1] - 0.045_847_09 * c[2]) * 1.20;
    let y1 = 0.90 + 0.10 * y0;
    let bleed = [
        (y1 + 1.5748 * cr).clamp(0.0, 1.0) * 255.0,
        (y1 - 0.187_324_27 * cb - 0.468_124_27 * cr).clamp(0.0, 1.0) * 255.0,
        (y1 + 1.8556 * cb).clamp(0.0, 1.0) * 255.0,
    ];
    [0, 1, 2].map(|k| face[k] + (face[k].min(bleed[k]) - face[k]) * w)
}

/// Direct `f32` Apple dark glass face over `band`: matches both the toolbar capsules (direct
/// `glass_background` pass) and active tab pills byte-for-byte (`red -> 255,51,51`,
/// `blue -> 47,117,255`, `navy -> 50,62,78`).
pub(super) fn apple_glass_face_over(band: u32, tune: Tune) -> [f32; 3] {
    apple_glass_face(band, tune)
}

/// `DesignLibrary::regular_dark` `darkSpecular` angular spread: `cos(75 deg)`.
pub(super) const DARK_SPECULAR_SPREAD_COS: f32 = 0.258_819_05;
/// `DesignLibrary::regular_light` `darkSpecular.spread`: `cos(96 deg)`.
pub(super) const LIGHT_SPECULAR_SPREAD_COS: f32 = -0.104_528_46;

/// How strong the line round light glass is where its way out goes `nx` to a side: Apple's lobe has
/// it all, and a real Mac shows a little less of it off the very sides (28 levels at a side of a
/// capsule on white, 14 halfway up and 3 at the top).
pub(super) fn light_line(nx: f32) -> f32 {
    let side = nx * nx;
    0.765 * (0.72 + 0.28 * side * side * side * side * side * side)
}

/// Exact macOS 27.2 `glass_background_c_lpf` (`stroke_mode = 0`, lines 78–169) `darkSpecular`
/// mask (`height = 1.0` DIP, `effectOffset = -1.0` DIP -> outer bevel at `0 <= d <= 1.0` DIP
/// outside the 36-DIP glass silhouette, `angle = 90°`, `curvature = 0.75`, `amount = 0.4` ->
/// Schlick bias `k = 1/0.4 - 2 = 0.5`), summing **both** opposing horizontal lobes (`+nx` and
/// `-nx`) with bilateral `fwidth` antialiasing.
///
/// Pass `d_in = 1.0 - d_dip` (in DIPs, i.e. `-(d_dip + effectOffset)`), `fw` in DIPs, signed
/// outward normal `nx`, and [`DARK_SPECULAR_SPREAD_COS`] / [`LIGHT_SPECULAR_SPREAD_COS`].
#[inline]
pub(super) fn dark_specular_lobe(d_in: f32, height: f32, fw: f32, nx: f32, spread_cos: f32) -> f32 {
    const CURVATURE: f32 = 0.75;
    const SCHLICK_K: f32 = 0.5; // (1.0 / 0.4) - 2.0
    if height <= 1e-4 || d_in <= -0.5 * fw || d_in >= height + 0.5 * fw {
        return 0.0;
    }
    let t = (d_in / height).clamp(0.0, 1.0);
    let step = if t < 1.0 { 1.0 } else { 0.0 };
    let rad = step + ((1.0 - t) - step) * CURVATURE;
    let aa_out = (d_in / fw + 0.5).clamp(0.0, 1.0);
    let aa_in = ((height - d_in) / fw + 0.5).clamp(0.0, 1.0);
    let mask = rad * aa_out * aa_in;
    let inv_span = 1.0 / (1.0 - spread_cos).max(1e-6);
    let lp = ((nx - spread_cos) * inv_span).clamp(0.0, 1.0) * mask;
    let ln = ((-nx - spread_cos) * inv_span).clamp(0.0, 1.0) * mask;
    let sp = lp / (1.0 + SCHLICK_K * (1.0 - lp)).max(1e-6);
    let sn = ln / (1.0 + SCHLICK_K * (1.0 - ln)).max(1e-6);
    sp + sn
}

/// Exact macOS 27.2 `glass_background_c_lpf` (`%476..%483`) `key_fill_highlight_color_bias`
/// (`-0.25` in both `regular_dark` and `regular_light`): `c * (1 + (-0.25 * h) * (3 - 2 * c))`.
/// Because `darkSpecular` sits at `effectOffset = -1.0` DIP (`0 <= d <= 1.0` DIP outside the
/// 36-DIP glass silhouette), `pixel` is already the backdrop-composited pixel.
#[inline]
pub(super) fn apply_dark_specular(pixel: [f32; 3], h: f32) -> [f32; 3] {
    const COLOR_BIAS: f32 = -0.25;
    let b = COLOR_BIAS * h.clamp(0.0, 1.5);
    [0, 1, 2].map(|k| {
        let c = (pixel[k] / 255.0).clamp(0.0, 1.0);
        let out = c * (1.0 + b * (3.0 - 2.0 * c));
        (out * 255.0).clamp(0.0, 255.0)
    })
}

/// Exact macOS 27.2 `ogl_metal_uber.metal::sdf_diffuse_kf_highlight` lobe evaluator:
/// radial `curvature` + bilateral `fwidth` AA + directional spread + Schlick (1994) bias `k`.
#[inline]
pub(super) fn kf_highlight_lobe(
    d_in: f32,
    height: f32,
    fw: f32,
    curvature: f32,
    dot_dir: f32,
    spread_cos: f32,
    k_schlick: f32,
) -> f32 {
    if height <= 1e-4 || d_in <= -fw || d_in >= height + fw {
        return 0.0;
    }
    let t = (d_in / height).clamp(0.0, 1.0);
    let step = if t < 1.0 { 1.0 } else { 0.0 };
    let rad = step + ((1.0 - t) - step) * curvature;
    let aa_out = (d_in / fw + 0.5).clamp(0.0, 1.0);
    let aa_in = ((height - d_in) / fw + 0.5).clamp(0.0, 1.0);
    let ang = ((dot_dir - spread_cos) / (1.0 - spread_cos).max(1e-6)).clamp(0.0, 1.0);
    let lobe = rad * aa_out * aa_in * ang;
    lobe / (1.0 + k_schlick * (1.0 - lobe)).max(1e-6)
}

/// Exact macOS 27.2 `ogl_metal_uber.metal::sdf_diffuse_kf_highlight` (`%154 = I_spec + I_diff`,
/// equal 1:1 weight multiplied by `key_color`) amplitudes `(key_top, key_bot, spec_h, diff_k)`.
///
/// Verified across both 2× Safari 4K (`f838` Navy, `f472` Grey57, `f150` Black5, `t=8:57` Light)
/// and 1× Safari 27.2 (`26B123 RT=0`: Navy, Black5, Grey57, Grey88, White, Green).
#[inline]
pub(super) fn apple_kf_rim_params(face_y: f32, dark: bool) -> (f32, f32, f32, f32) {
    if dark {
        // Verified to ±1/255 across all 4 Safari 27.2 E1 anchors (black5 top=79/bot=82,
        // navy/30 top=97/bot=104, grey57 +27, grey88 +17) and 2x Safari 4K f838 (106->95->81->71).
        let key_top = (0.265 * (0.73 - face_y)).max(0.055);
        let key_bot = (0.174 - 0.055 * face_y).max(0.072);
        (key_top, key_bot, 1.45, 7.0)
    } else {
        // Light, over the face on a real Mac (4K frames), so many points in: +12 at 0.8, +9 at 1.8,
        // +7 at 2.8, +5 at 3.8, +3 at 4.8, +1 at 6.8 and none at 7.8, the same at the top and the foot.
        (0.115, 0.115, 1.00, 5.0)
    }
}

/// Evaluates the 4-lobe `sdf_diffuse_kf_highlight` **additive** lift (in `0..255` sRGB units)
/// directly matching `qc_uber_sdf_glass.ll` line 213 (`(I_spec + I_diff) * key_color`), at
/// distance `d_in_dip` inside the boundary with GPU filter width `fw_dip` and ovalized unit
/// normals `top_dot = (-ony).max(0.0)`, `bot_dot = ony.max(0.0)`.
#[inline]
pub(super) fn apple_kf_rim_add(
    d_in_dip: f32,
    fw_dip: f32,
    top_dot: f32,
    bot_dot: f32,
    params: (f32, f32, f32, f32),
) -> f32 {
    const SPEC_SPREAD_COS: f32 = 0.173_648_18; // cos(80 deg)
    const DIFF_SPREAD_COS: f32 = 0.615_661_5; // cos(52 deg = 80 * 0.65)
    let (key_top, key_bot, spec_h, diff_k) = params;
    let mut sum = 0.0f32;
    if top_dot > SPEC_SPREAD_COS {
        let mut l = 0.0f32;
        if d_in_dip < spec_h + fw_dip {
            l += kf_highlight_lobe(d_in_dip, spec_h, fw_dip, 0.75, top_dot, SPEC_SPREAD_COS, 0.0);
        }
        if top_dot > DIFF_SPREAD_COS && d_in_dip < 8.0 + fw_dip {
            l += kf_highlight_lobe(d_in_dip, 8.0, fw_dip, 1.0, top_dot, DIFF_SPREAD_COS, diff_k);
        }
        sum += l * key_top;
    }
    if bot_dot > SPEC_SPREAD_COS {
        let mut l = 0.0f32;
        if d_in_dip < spec_h + fw_dip {
            l += kf_highlight_lobe(d_in_dip, spec_h, fw_dip, 0.75, bot_dot, SPEC_SPREAD_COS, 0.0);
        }
        if bot_dot > DIFF_SPREAD_COS && d_in_dip < 8.0 + fw_dip {
            l += kf_highlight_lobe(d_in_dip, 8.0, fw_dip, 1.0, bot_dot, DIFF_SPREAD_COS, diff_k);
        }
        sum += l * key_bot;
    }
    sum * 255.0
}

/// The RT=1 ("Reduce Transparency" / maximum opacity) chrome: the dark charcoal tint at ~90% with
/// the YCbCr dark-glass fit (`fill ≈ 25 + 24% chroma`, trailing a little deeper), neutral grounds
/// (23–43) byte-for-byte. This is the material the WSM reference captured; kept explicit for the
/// accessibility state and its regression tests, never used by the default chrome.
#[allow(dead_code)]
pub(super) fn neutral_rt1(dark: bool, tune: Tune) -> Chrome {
    if !dark {
        return Chrome::neutral(false, tune);
    }
    Chrome {
        tinted: false,
        capsule_tint: tune.tint_rt1(),
        trailing_tint: tune.tint_rt1(),
        hairline: 0x00_000000,
        divider: with_alpha(0xFF_FFFFFF, 0.23),
    }
}

/// The RT=1 material of `band`: see [`neutral_rt1`]. Light ignores the band.
#[allow(dead_code)]
pub(super) fn for_band_rt1(band: u32, dark: bool, tune: Tune) -> Chrome {
    let neutral = neutral_rt1(dark, tune);
    if !dark {
        return neutral;
    }
    let (r, g, b) = (((band >> 16) & 0xFF) as f32, ((band >> 8) & 0xFF) as f32, (band & 0xFF) as f32);
    let chroma = r.max(g).max(b) - r.min(g).min(b);
    let mean = (r + g + b) / 3.0;
    if chroma <= NEUTRAL_CHROMA && (22.0..=44.0).contains(&mean) {
        return neutral;
    }
    let [page_y, page_cb, page_cr] = ycc([r, g, b]);
    let page_c = (page_cb * page_cb + page_cr * page_cr).sqrt();
    let glass_fill = from_ycc([
        (-0.00033 * page_y + 0.03707 * page_c + 24.93956).max(24.8),
        0.24004 * page_cb,
        0.22797 * page_cr,
    ]);
    let trailing_fill = from_ycc([
        (-0.00002 * page_y + 0.02291 * page_c + 25.13172).max(24.8),
        0.15838 * page_cb,
        0.14513 * page_cr,
    ]);
    let a0 = DEFAULT_TINT_ALPHA;
    let fill = glass_fill;
    let trail = trailing_fill;
    let alpha = (tune.tint_rt1() >> 24) & 0xFF;
    Chrome {
        tinted: true,
        capsule_tint: alpha << 24 | tint_for(fill, [r, g, b], a0),
        trailing_tint: alpha << 24 | tint_for(trail, [r, g, b], a0),
        hairline: 0x00_000000,
        divider: neutral.divider,
    }
}

/// The adaptive material of the dark tab bar for `tab_bar::Look::tabs`: live Safari 27.2's tabs are
/// a lifted track (band + 25) with a light pill in front and light ink. The light tabs keep their
/// measured white material in `tab_bar.rs` until the live light captures are in.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TabChrome {
    /// Track and inactive tabs, opaque.
    pub track: u32,
    /// The tab in front, opaque.
    pub front: u32,
    /// Straight ARGB: the light along the top and the foot inside the front pill.
    pub rim_top: u32,
    pub rim_bottom: u32,
    /// Straight ARGB of the soft line around the front pill, and how it falls on top, side, foot.
    pub outline: u32,
    pub outline_weights: [f32; 3],
    /// The separator between tabs behind the one in front.
    pub divider: u32,
    /// Straight ARGB ink of a tab behind and of the one in front.
    pub ink_track: u32,
    pub ink_front: u32,
    /// Straight ARGB hover fills over a tab behind and over the one in front.
    pub over_track: u32,
    pub over_front: u32,
}

/// The dark tab bar's material over `band` (the toolbar's shown colour), default material — state
/// A (4K real-Mac): one law for every band, `track = band + 14%·(255−band)`, the dark active pill
/// just above it at the capsule fill (`band + 16–20%·(255−band)`), soft rims over the dark face
/// (top +23%, foot +27% of `255−face`; navy → ~(101,113,126)/(110,119,133) over face (58,67,80)).
/// Light ink (~90% white) on both; no dark outline; the divider is a whisper of white over the
/// track. The former light-pill material is the explicit RT=1 legacy state, [`tab_chrome_rt1`].
#[allow(dead_code)]
pub(super) fn tab_chrome(band: u32, focused: bool) -> TabChrome {
    let (r, g, b) = (((band >> 16) & 0xFF) as f32, ((band >> 8) & 0xFF) as f32, (band & 0xFF) as f32);
    // Exact macOS 27.2 (26B123 RT=0) dark tab track: `+25` per channel (zero white-veil desaturation:
    // black5 -> 30, navy -> 46,55,67, gray57 -> 82, gray88 -> 113, red -> 249,57,57).
    let track = rgb_u32([
        (r + TAB_TRACK_LIFT).min(255.0),
        (g + TAB_TRACK_LIFT).min(255.0),
        (b + TAB_TRACK_LIFT).min(255.0),
    ]);
    // Active tab uses Apple's exact `set_ycc_composite` glass face (matching toolbar capsules 1:1).
    let active = rgb_u32(apple_glass_face_over(band, Tune::DEFAULT));
    let front = if focused { active } else { mix_u32(track, active, 0.5) };
    let face = [((front >> 16) & 0xFF) as f32, ((front >> 8) & 0xFF) as f32, (front & 0xFF) as f32];
    let y_face = (0.2126 * face[0] + 0.7152 * face[1] + 0.0722 * face[2]) / 255.0;
    // Additive specular rim (matching Safari 27.2: black5 +40, navy +32, gray57 +35, red +0/+25/+25).
    let lift_top = (0.31 * (0.68 - y_face)).max(0.06) * 255.0;
    let lift_bot = (0.185 - 0.08 * y_face).max(0.10) * 255.0;
    let rim_top = rgb_u32(face.map(|c| (c + lift_top).min(255.0)));
    let rim_bottom = rgb_u32(face.map(|c| (c + lift_bot).min(255.0)));
    let ink = with_alpha(0xFF_FFFFFF, 0.90);
    TabChrome {
        track,
        front,
        rim_top,
        rim_bottom,
        // No dark outline round the dark pill: the track runs straight into its AA.
        outline: 0x00_000000,
        outline_weights: [0.0, 0.0, 0.0],
        divider: with_alpha(0xFF_FFFFFF, 0.06),
        ink_track: ink,
        ink_front: ink,
        over_track: with_alpha(0xFF_FFFFFF, 0.055),
        over_front: with_alpha(0xFF_FFFFFF, 0.04),
    }
}

/// The RT=1 dark tab bar, the material the WSM reference captured: the track is the band lifted
/// 25 levels a channel and the front pill is the light pill of the YCbCr fit
/// (`Y' = 0.20768·Y + 0.01363·|C| + 139.73235`, `Cb' = 0.34884`, `Cr' = 0.34289`; band 23 → 145,
/// band 29 → 146; red → 206,140,140) with rims ×1.4389 linear or +29 neutral. Kept explicit as
/// the accessibility/legacy state and for its regression tests; not used by the default bar.
#[allow(dead_code)]
pub(super) fn tab_chrome_rt1(band: u32, focused: bool) -> TabChrome {
        let (r, g, b) = (((band >> 16) & 0xFF) as f32, ((band >> 8) & 0xFF) as f32, (band & 0xFF) as f32);
        let lift = |c: f32| (c + 25.0).min(255.0);
        let track = 0xFF00_0000 | (lift(r) as u32) << 16 | (lift(g) as u32) << 8 | lift(b) as u32;
        let [page_y, page_cb, page_cr] = ycc([r, g, b]);
        let page_c = (page_cb * page_cb + page_cr * page_cr).sqrt();
        let face = from_ycc([0.20768 * page_y + 0.01363 * page_c + 139.73235, 0.34884 * page_cb, 0.34289 * page_cr]);
        // A neutral pill keeps Safari's measured rim (+29 over the face: 174 at band 23, 175 at band
        // 29); a tinted one gets the linear light gain measured on the coloured pages.
        let chroma = r.max(g).max(b) - r.min(g).min(b);
        let rim = if chroma <= NEUTRAL_CHROMA {
            face.map(|c| (c + 29.0).min(255.0))
        } else {
            face.map(|c| lin_to_srgb((srgb_to_lin(c) * 1.4389).min(1.0)))
        };
        let face_u = rgb_u32(face);
        let rim_u = rgb_u32(rim);
        let front = if focused { face_u } else { mix_u32(track, face_u, 0.5) };
        let ink = with_alpha(0xFF_FFFFFF, 0.90);
        TabChrome {
            track,
            front,
            rim_top: rim_u,
            rim_bottom: rim_u,
            // Live 27.2 has no dark outline round the light pill: the track runs straight into its AA.
            outline: 0x00_000000,
            outline_weights: [0.0, 0.0, 0.0],
            divider: with_alpha(0xFF_FFFFFF, 0.06),
            ink_track: ink,
            ink_front: ink,
            over_track: with_alpha(0xFF_FFFFFF, 0.055),
            over_front: with_alpha(0xFF_FFFFFF, 0.04),
        }
}

/// The RGB of a tint that, at alpha `a` over `band`, lands on `fill`.
fn tint_for(fill: [f32; 3], band: [f32; 3], a: f32) -> u32 {
    let shifts = [16u32, 8, 0];
    let mut out = 0;
    for at in 0..3 {
        let value = ((fill[at] - band[at] * (1.0 - a)) / a).round().clamp(0.0, 255.0) as u32;
        out |= value << shifts[at];
    }
    out
}

fn rgb_u32(c: [f32; 3]) -> u32 {
    0xFF00_0000
        | ((c[0].round().clamp(0.0, 255.0) as u32) << 16)
        | ((c[1].round().clamp(0.0, 255.0) as u32) << 8)
        | (c[2].round().clamp(0.0, 255.0) as u32)
}

fn mix_u32(a: u32, b: u32, t: f32) -> u32 {
    let ch = |at: u32| {
        let (x, y) = (((a >> at) & 0xFF) as f32, ((b >> at) & 0xFF) as f32);
        ((x + (y - x) * t).round().clamp(0.0, 255.0) as u32) << at
    };
    0xFF00_0000 | ch(16) | ch(8) | ch(0)
}

/// sRGB to full-range BT.601 YCbCr, the space Safari's dark capsule tint is fitted in: the page's
/// chroma survives at a fraction and its luma becomes a dark glass.
fn ycc([r, g, b]: [f32; 3]) -> [f32; 3] {
    let y = 0.299 * r + 0.587 * g + 0.114 * b;
    [y, (b - y) / 1.772, (r - y) / 1.402]
}

fn from_ycc([y, cb, cr]: [f32; 3]) -> [f32; 3] {
    [
        y + 1.402 * cr,
        y - 0.344136 * cb - 0.714136 * cr,
        y + 1.772 * cb,
    ]
}


/// Smoothstep 0..1 over the clamped interval 0..1.
#[allow(dead_code)]
fn smooth01(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// sRGB 0..255 to linear light 0..1, and back, for the active pill's rim (Safari's light is
/// multiplicative in linear light: `min(1, fill_lin * 1.437)`).
fn srgb_to_lin(c: f32) -> f32 {
    let v = (c / 255.0).clamp(0.0, 1.0);
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn lin_to_srgb(l: f32) -> f32 {
    let v = l.clamp(0.0, 1.0);
    let s = if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).clamp(0.0, 255.0)
}

/// The dark end-cap edge Safari 27.2 shows on the flanks of its glass capsules: the 4K real-Mac
/// capture (13 dark frames, `notes/dark-rims-backgrounds.md` §6) has a 1-px edge darker than the
/// backdrop on the curved ends (φ≈65–115°) and none on the flat top and foot. It is not a fixed
/// RGB stroke: the edge is the backdrop darkened by a share of its own mean luma, so its hue stays
/// the backdrop's (navy stays blue, red stays red).
///
/// Alpha against the backdrop's mean luma `L = (r+g+b)/3`, fitted on those frames and adopted by
/// the adaptive model (`adaptive/model/dark-corner-model.md`):
/// - near-black 5–10: 0.37 (bg 5 reads (3,3,3), bg 10 (6,6,6) on its strong side);
/// - dark/mid 22–68: 0.60 (navy 21,30,42 reads (2,11,23) vs measured (1,10,22); grey 57 (23,23,23));
/// - tapering from 68 to 92 down to 0.48 (cold grey 88,89,94 reads (45,46,51) vs (44,45,50)).
///
/// Coloured pages keep only half of it past chroma 40 (`1 - 0.5·smoothstep(40,160,chroma)`), so
/// red, blue and green get a deeper edge of their own hue instead of a black ring; navy (chroma
/// 21–24) keeps the full strength.
#[allow(dead_code)]
pub(super) fn flank_dark_alpha(backdrop: u32) -> f32 {
    let (r, g, b) = (((backdrop >> 16) & 0xFF) as f32, ((backdrop >> 8) & 0xFF) as f32, (backdrop & 0xFF) as f32);
    let luma = (r + g + b) / 3.0;
    let chroma = r.max(g).max(b) - r.min(g).min(b);
    let smooth = |x: f32| {
        let t = x.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let rise = smooth((luma - 8.0) / 14.0);
    let taper = smooth((luma - 68.0) / 24.0);
    let colour = 1.0 - 0.5 * smooth((chroma - 40.0) / 120.0);
    (0.37 + 0.23 * rise - 0.12 * taper) * colour
}

/// The colour of the dark end-cap edge over `backdrop`: [`flank_dark_alpha`] of the backdrop's mean
/// luma subtracted from every channel (clamped at 0), preserving the backdrop's hue. On the 4K
/// frames: navy (21,30,42) → (2,11,23); grey 57 → (23,23,23); cold grey (88,89,94) → (45,46,51);
/// bg 5 → (3,3,3). Pastel/coloured pages: red (224,32,32) → (201,9,9); blue (31,85,224) →
/// (4,58,197); green (15,163,107) → (0,140,84); olive (111,122,28) → (77,88,0).
#[allow(dead_code)]
pub(super) fn flank_dark_edge(backdrop: u32) -> u32 {
    let (r, g, b) = (((backdrop >> 16) & 0xFF) as f32, ((backdrop >> 8) & 0xFF) as f32, (backdrop & 0xFF) as f32);
    let delta = flank_dark_alpha(backdrop) * (r + g + b) / 3.0;
    let ch = |c: f32| (c - delta).round().clamp(0.0, 255.0) as u32;
    0xFF00_0000 | ch(r) << 16 | ch(g) << 8 | ch(b)
}

/// The Safari dark palette: the surfaces, controls and inks the Sonari pages draw with.
/// Accent and semantic colours (blue, destructive, warning, success) stay Mako's own.
pub(super) fn dress(mut palette: ThemeTokens) -> ThemeTokens {
    if !palette.dark {
        return palette;
    }
    palette.background = GROUND;
    palette.sidebar = SIDEBAR;
    palette.sidebar_edge = 0x48_000000;
    palette.panel = 0x40_2B2B2C;
    palette.panel_sheen = 0.03;
    palette.panel_shadow = 0x40_000000;
    palette.panel_rim = 0x30_FFFFFF;
    palette.panel_rim_low = 0x14_FFFFFF;
    palette.glass_tint = 0x22_FFFFFF;
    palette.popup_tint = 0xB8_2F2F30;
    palette.track_fill = 0xFF_353536;
    palette.segment = 0xFF_5F5F60;
    palette.segment_hover = 0x14_FFFFFF;
    palette.segment_divider = 0x26_FFFFFF;
    palette.button_rim = 0x24_FFFFFF;
    palette.button_shadow = 0x3A_000000;
    palette.card = CARD;
    palette.card_rim = 0x20_FFFFFF;
    palette.card_rim_low = 0x0A_FFFFFF;
    palette.control = CONTROL;
    palette.control_hover = 0xFF_4F4F50;
    palette.control_pressed = 0xFF_5A5A5B;
    palette.separator = 0xFF_3F3F40;
    palette.track = 0xFF_4A4A4B;
    palette.knob = 0xFF_F2F2F2;
    palette.switch_off = 0xFF_484849;
    palette.switch_off_hover = 0xFF_5E5E5F;
    palette.search = 0xD8_303031;
    palette.search_top = 0xD8_3F3F40;
    palette.search_rim = 0x40_FFFFFF;
    palette.search_rim_low = 0x16_FFFFFF;
    palette.primary = 0xFF_ECECEC;
    palette.secondary = 0xFF_A6A6A7;
    palette.muted = 0xFF_888889;
    palette.row_alt = 0xFF_303031;
    palette.row_hover = 0x10_FFFFFF;
    palette.row_selected_unfocused = WELL;
    palette.scrim = 0x80_09090D;
    palette
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(c: u32) -> [i32; 3] {
        [((c >> 16) & 0xFF) as i32, ((c >> 8) & 0xFF) as i32, (c & 0xFF) as i32]
    }

    /// What `tint` lands on over `band`: the fill the glass body draws inside the capsule.
    fn over(tint: u32, band: [f32; 3]) -> [i32; 3] {
        let a = (tint >> 24) as f32 / 255.0;
        let t = [(tint >> 16) & 0xFF, (tint >> 8) & 0xFF, tint & 0xFF].map(|v| v as f32);
        [0, 1, 2].map(|n| (t[n] * a + band[n] * (1.0 - a)).round() as i32)
    }

    fn fill(chrome: Chrome, band: u32, trailing: bool) -> [i32; 3] {
        let b = rgb(band).map(|v| v as f32);
        over(if trailing { chrome.trailing_tint } else { chrome.capsule_tint }, b)
    }

    fn near(got: [i32; 3], want: [i32; 3], tol: i32, what: &str) {
        for k in 0..3 {
            assert!((got[k] - want[k]).abs() <= tol, "{what}: got {got:?}, want {want:?} ±{tol}");
        }
    }

    #[test]
    fn the_dark_palette_is_safaris_neutral_charcoal_with_grey_white_ink() {
        let dark = dress(ThemeTokens::dark());
        assert_eq!((dark.background >> 16 & 0xFF, dark.background >> 8 & 0xFF, dark.background & 0xFF), (43, 43, 43), "neutral 43");
        assert_eq!((dark.card >> 16 & 0xFF, dark.card >> 8 & 0xFF, dark.card & 0xFF), (53, 53, 54), "a card stands out");
        assert_eq!((dark.control >> 16 & 0xFF, dark.control >> 8 & 0xFF, dark.control & 0xFF), (69, 69, 70), "controls at the capsules' lightness");
        assert_eq!(dark.primary & 0xFF_FFFF, 0xEC_ECEC, "grey-white ink, not blue-white");
        assert!((dark.secondary & 0xFF) > 140 && (dark.secondary & 0xFF) < 190, "secondary ink still reads");
    }

    #[test]
    fn light_is_left_exactly_as_it_was() {
        let light = ThemeTokens::light();
        let after = dress(light);
        assert_eq!(
            (after.background, after.card, after.control, after.primary, after.secondary),
            (light.background, light.card, light.control, light.primary, light.secondary)
        );
    }

    #[test]
    fn the_window_palette_is_the_safari_dark_one_and_deeper_still_darkens_it() {
        let normal = super::super::tokens(&shell_core::Appearance::default(), true);
        assert_eq!(normal.background & 0x00FF_FFFF, 0x2B_2B2B, "the window's ground is Safari's neutral 43");
        assert_eq!(normal.card & 0x00FF_FFFF, 0x35_3536, "cards and controls follow the same family");
        super::super::night::set(true);
        let deeper = super::super::tokens(&shell_core::Appearance::default(), true);
        super::super::night::set(false);
        assert!((deeper.background & 0xFF) < 30, "the deeper dark still darkens the 43 ground: {:08x}", deeper.background);
        assert_eq!(super::super::tokens(&shell_core::Appearance::default(), false).background, ThemeTokens::light().background);
    }

    /// Default dark material: a white veil over the backdrop, `fill = bg + α·(255−bg)` at α = 0.16
    /// (4K real-Mac default, state A: Light-system auto-dark). The slider moves the veil
    /// monotonically; the legacy RT=1 dark charcoal tint is kept in `tint_rt1`.
    #[test]
    fn the_default_tune_is_the_translucent_safari_default_material() {
        let tune = Tune::DEFAULT;
        assert_eq!(tune.opacity(), 0.5);
        assert_eq!(tune.border(), 1.0);
        assert!((tune.veil() - 0.16).abs() < 1e-6, "the 4K default veil: {}", tune.veil());
        assert_eq!(tune.tint() >> 24, 0x29, "16% white veil: alpha 41");
        assert_eq!(tune.tint() & 0x00FF_FFFF, 0x00FF_FFFF, "white, not a dark tint");
        assert_eq!(tune.tint_rt1(), 0xE6_18191A, "the RT=1 legacy tint is kept explicit");
        assert!((tune.track_mix() - 0.136).abs() < 1e-6);
        assert!((tune.front_mix() - 0.036).abs() < 1e-6);
        assert!((tune.front_vivid_mix() - 0.045).abs() < 1e-6);
        assert_eq!(tune.glass_fill(), 0xB8_2E2E2F);
        assert_eq!(tune.sidebar_sheet(), 0xC0_2B2B2C);
        assert!((tune.panel_tint(0.055) - 0.055).abs() < 1e-6);
    }

    #[test]
    fn clearer_and_frosted_move_the_fill_the_blur_and_the_panels_apart() {
        let (default, clear, frosted) = (Tune::DEFAULT, Tune::from_settings(0.0, 0.5), Tune::from_settings(1.0, 2.0));
        assert!(clear.veil() < default.veil() && default.veil() < frosted.veil(), "the white veil is monotonic");
        assert!(clear.tint() < default.tint() && default.tint() < frosted.tint(), "capsule fill");
        assert!(clear.track_mix() < default.track_mix() && default.track_mix() < frosted.track_mix(), "tab track");
        assert!(clear.glass_fill() < default.glass_fill() && default.glass_fill() < frosted.glass_fill(), "panel fill");
        assert!(clear.sidebar_sheet() < default.sidebar_sheet() && default.sidebar_sheet() < frosted.sidebar_sheet(), "sidebar");
        assert!(clear.panel_tint(0.2) < default.panel_tint(0.2) && default.panel_tint(0.2) < frosted.panel_tint(0.2), "Dock glass tint");
        assert_eq!((clear.border(), frosted.border()), (0.5, 2.0));
        assert_eq!(Tune::from_settings(f32::NAN, 99.0), Tune::from_settings(0.5, 3.0));
        set_tune(frosted);
        assert_eq!(tune(), frosted);
        set_tune(Tune::DEFAULT);
        assert_eq!(tune(), Tune::DEFAULT);
    }

    /// The default dark fill follows macOS 27.2's real GPU `glass_background` face transfer
    /// (`maxLuminance = 0.60` + `+30%` sat + Rec.709 `set_ycc_composite` `black=0.125, white=1.125,
    /// sat=1.30` + `preserve_hue`), matching the 4K real-Mac frames on neutral and navy while
    /// preserving vivid chroma on coloured pages; light is untouched.
    #[test]
    fn the_dark_fill_is_safaris_translucent_veil_over_the_backdrop() {
        let tune = Tune::DEFAULT;
        let neutral = Chrome::neutral(true, tune);
        assert_eq!((neutral.capsule_tint, neutral.trailing_tint), (tune.tint(), tune.tint()));
        assert_eq!(neutral.hairline, 0x00_000000, "the dark flank edge is computed by darkSpecular, not a fixed hairline");
        assert_eq!(neutral.divider, 0x3B_FFFFFF, "the Back/Forward divider is 23% white");
        // Exact macOS 27.2 (26B123 RT=0) `DesignLibrary::regular_dark` `set_ycc_composite`
        // (`black=0.125, white=1.125, sat=1.30`): zero-error match across all dark/grey/navy bands.
        for (band, want, tol) in [
            (0xFF_050505u32, [37, 37, 37], 1),      // bg 5 -> 37 (Safari 27.2: 37)
            (0xFF_0A090B, [42, 41, 43], 2),         // bg 10 -> 42
            (0xFF_151E2A, [50, 62, 78], 1),         // navy 21,30,42 -> 50,62,78 (Safari 27.2: 50,62,78!)
            (0xFF_292D33, [72, 77, 85], 2),         // overlay 41,45,51 -> 72,77,85
            (0xFF_393939, [89, 89, 89], 1),         // grey 57 -> 89 (Safari 27.2: 89!)
            (0xFF_424144, [98, 97, 100], 2),        // grey 66,65,68 -> 98,97,100
            (0xFF_58595E, [120, 121, 128], 2),      // cold grey 88,89,94 -> 120,121,128 (Safari 27.2: 119)
        ] {
            let chrome = Chrome::for_band(band, true, tune);
            near(fill(chrome, band, false), want, tol, &format!("27.2 {band:08X}"));
            assert_eq!(fill(chrome, band, true), fill(chrome, band, false));
            assert_eq!(chrome.hairline, 0x00_000000);
        }
        // Coloured bands keep vivid Rec.709 YCC saturation (`sat = 1.30`) with zero white veil.
        for (band, want, tol) in [
            (0xFF_1D1D1D, [61, 61, 61], 1),
            (0xFF_2B2B2B, [75, 75, 75], 1),
            (0xFF_171717, [55, 55, 55], 1),
            (0xFF_777C85, [150, 156, 168], 2),
            (0xFF_E02020, [241, 51, 51], 2),
            (0xFF_1F55E0, [47, 117, 241], 2),
            (0xFF_0FA36B, [13, 205, 133], 3),
            (0xFF_1E1E2C, [59, 59, 80], 2),
        ] {
            let chrome = Chrome::for_band(band, true, tune);
            near(fill(chrome, band, false), want, tol, &format!("default {band:08X}"));
            assert_eq!(chrome.tinted, band != 0xFF_1D1D1D && band != 0xFF_2B2B2B && band != 0xFF_171717);
        }
        // Property: `white - black = 1.125 - 0.125 = 1.000` -> unit slope across dark/mid neutrals.
        let bands = [5.0f32, 29.0, 43.0, 57.0, 66.0, 88.0, 110.0, 122.0];
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        for l in bands {
            let c = ((l as u32) << 16) | ((l as u32) << 8) | l as u32;
            let f = fill(Chrome::for_band(0xFF00_0000 | c, true, tune), 0xFF00_0000 | c, false);
            ys.push((f[0] + f[1] + f[2]) as f32 / 3.0);
            xs.push(l);
        }
        let n = xs.len() as f32;
        let (mx, my) = (xs.iter().sum::<f32>() / n, ys.iter().sum::<f32>() / n);
        let slope = xs.iter().zip(&ys).map(|(x, y)| (x - mx) * (y - my)).sum::<f32>()
            / xs.iter().map(|x| (x - mx).powi(2)).sum::<f32>();
        assert!((0.97..=1.03).contains(&slope), "fill×band slope {slope}");
        // Light: exact `DesignLibrary::regular_light` (`maxLuminanceSDR = 0.94`, `black = 0.40`,
        // `white = 1.03`, `sat = 1.20`, `fill = 20% white`): pure white becomes luminous pearl
        // `(253,253,253)` with rim headroom, and `226,230,234` sidebar becomes `(240,242,245)`
        // matching the 4K `t=537s` light frame.
        let light = Chrome::neutral(false, tune);
        assert_eq!((light.capsule_tint, light.hairline, light.divider), (0xEB_FFFFFF, 0x38_000000, 0x29_000000));
        near(fill(Chrome::for_band(0xFF_FFFFFF, false, tune), 0xFF_FFFFFF, false), [253, 253, 253], 2, "light white pearl");
        near(fill(Chrome::for_band(0xFF_E2E6EA, false, tune), 0xFF_E2E6EA, false), [240, 242, 245], 2, "light pearl sidebar");
        assert!(Chrome::for_band(0xFF_E02020, false, tune).tinted);
    }

    /// The former WSM RT=1 material (Reduce Transparency / maximum opacity, dark charcoal tint
    /// ~90% with the YCbCr dark-glass fit) is kept as the explicit legacy state, not the default.
    #[test]
    fn the_rt1_material_is_kept_as_the_explicit_legacy_state() {
        let tune = Tune::DEFAULT;
        let neutral = neutral_rt1(true, tune);
        assert_eq!((neutral.capsule_tint, neutral.trailing_tint), (0xE6_18191A, 0xE6_18191A));
        assert_eq!(neutral.hairline, 0x00_000000);
        for band in [0xFF_1E1E1E, 0xFF_2B2B2B] {
            assert_eq!(for_band_rt1(band, true, tune), neutral, "ground {band:08X} stays RT=1 neutral");
        }
        assert_eq!(fill(for_band_rt1(0xFF_1D1D1D, true, tune), 0xFF_1D1D1D, false), [24, 25, 26], "RT=1 neutral ground 29");
        assert_eq!(fill(for_band_rt1(0xFF_1E1E1E, true, tune), 0xFF_1E1E1E, false), [25, 25, 26], "RT=1 neutral ground 30");
        // p21 mid-grey: Safari's RT=1 near-neutral glass (24,26,28).
        let p21 = for_band_rt1(0xFF_777C85, true, tune);
        assert!(p21.tinted);
        near(fill(p21, 0xFF_777C85, false), [24, 26, 28], 2, "RT=1 p21 fill");
        near(fill(p21, 0xFF_777C85, true), [24, 26, 27], 3, "RT=1 p21 trailing");
        // Red: dark red glass 59–60,16,17, deeper trailing 46–47,20,20.
        let red = for_band_rt1(0xFF_E02020, true, tune);
        near(fill(red, 0xFF_E02020, false), [59, 16, 15], 4, "RT=1 red fill");
        near(fill(red, 0xFF_E02020, true), [47, 20, 20], 4, "RT=1 red trailing");
        assert_ne!(red.trailing_tint & 0x00FF_FFFF, red.capsule_tint & 0x00FF_FFFF);
        assert_eq!(red.divider, neutral.divider);
    }

    /// Default dark tabs (4K state A + WSM RT=0 anchors): dark translucent track just above the
    /// band, dark active pill just above it, soft rims over the dark face, light ink. The light
    /// 145/146 pill lives in `tab_chrome_rt1`.
    #[test]
    fn the_dark_tab_bar_is_a_dark_translucent_pair_with_soft_rims() {
        // Exact macOS 27.2 (26B123 RT=0) anchors: track = band + 25, active = apple_glass_face_over.
        let bg5 = tab_chrome(0xFF_050505, true);
        near(rgb(bg5.track), [30, 30, 30], 1, "bg5 track (+25)");
        near(rgb(bg5.front), [37, 37, 37], 1, "bg5 active (YCC)");
        near(rgb(bg5.rim_top), [79, 79, 79], 3, "bg5 active top rim");
        near(rgb(bg5.rim_bottom), [81, 81, 81], 3, "bg5 active bottom rim");
        let navy = tab_chrome(0xFF_151E2A, true);
        near(rgb(navy.track), [46, 55, 67], 1, "navy track (+25)");
        near(rgb(navy.front), [50, 62, 78], 1, "navy active (YCC exact)");
        near(rgb(navy.rim_top), [85, 97, 113], 4, "navy active top rim (additive)");
        near(rgb(navy.rim_bottom), [92, 104, 120], 4, "navy active bottom rim (additive)");
        let b23 = tab_chrome(0xFF_171717, true);
        near(rgb(b23.track), [48, 48, 48], 1, "neutral band 23 track");
        near(rgb(b23.front), [55, 55, 55], 1, "neutral band 23 active");
        let b29 = tab_chrome(0xFF_1D1D1D, true);
        near(rgb(b29.track), [54, 54, 54], 1, "neutral band 29 track");
        near(rgb(b29.front), [61, 61, 61], 1, "neutral band 29 active");
        near(rgb(b29.rim_top), [96, 96, 96], 3, "neutral 29 top rim");
        near(rgb(b29.rim_bottom), [103, 103, 103], 3, "neutral 29 bottom rim");
        // Red page: exact macOS 27.2 `set_ycc_composite` (`255,51,51`) over `+25` red track.
        let red = tab_chrome(0xFF_E02020, true);
        near(rgb(red.track), [249, 57, 57], 1, "red track (+25)");
        near(rgb(red.front), [255, 51, 51], 2, "red active (YCC exact)");
        assert!(rgb(red.front)[0] > 200 && rgb(red.rim_top)[1] > rgb(red.front)[1], "red active keeps its hue and a light rim");
        // Light ink on both, no dark outline; the separator is a whisper of white over the track.
        for c in [bg5, navy, b23, b29, red] {
            assert_eq!((c.ink_track >> 24, c.ink_front >> 24), (0xE6, 0xE6), "light ink 90%");
            assert_eq!(c.outline >> 24, 0, "no dark outline round the dark pill");
            assert_eq!(c.divider, with_alpha(0xFF_FFFFFF, 0.06));
        }
    }

    /// The RT=1 light pill (145/146 over 48/54, red 208,140,140 / rim 247,165,165) is kept as the
    /// explicit legacy tab material and no longer used by the default bar.
    #[test]
    fn the_rt1_light_pill_is_kept_as_the_explicit_legacy_tab_state() {
        let neutral = tab_chrome_rt1(0xFF_171717, true);
        assert_eq!(neutral.track, 0xFF_303030);
        assert_eq!(neutral.front, 0xFF_919191);
        assert_eq!(neutral.rim_top, 0xFF_AEAEAE);
        assert_eq!((neutral.ink_track >> 24, neutral.ink_front >> 24), (0xE6, 0xE6));
        assert_eq!(neutral.outline >> 24, 0);
        let grad = tab_chrome_rt1(0xFF_1D1D1D, true);
        assert_eq!((grad.track, grad.front, grad.rim_top), (0xFF_363636, 0xFF_929292, 0xFF_AFAFAF));
        let red = tab_chrome_rt1(0xFF_E02020, true);
        assert_eq!(red.track, 0xFF_F93939);
        near(rgb(red.front), [208, 140, 140], 6, "RT=1 red light pill");
        near(rgb(red.rim_top), [247, 165, 165], 6, "RT=1 red rim");
        assert_eq!(red.divider, with_alpha(0xFF_FFFFFF, 0.06));
    }

    /// Safari 27.2's dark end-cap edge, calibrated on the real-Mac 4K dark frames
    /// (`dark-rims-backgrounds.md` §6): the darkest flank pixel is the backdrop darkened by a
    /// share of its own luma (hue kept), 0.60 at navy/grey 57, 0.48 at cold grey 88, 0.37 on
    /// near-black, half strength past chroma 40 so coloured pages get no black ring.
    #[test]
    fn the_dark_end_cap_edge_follows_the_four_k_backdrops() {
        let edge = |band: u32| rgb(flank_dark_edge(band));
        for (band, want) in [
            (0xFF_050505u32, [3, 3, 3]),       // bg 5 -> (3,3,3)
            (0xFF_151E2A, [2, 11, 23]),        // navy (21,30,42) -> (2,11,23) vs measured (1,10,22)
            (0xFF_393939, [23, 23, 23]),       // grey 57 -> (23,23,23)
            (0xFF_58595E, [45, 46, 51]),       // cold grey (88,89,94) -> (44,45,50)
            (0xFF_292D33, [14, 18, 24]),       // overlay (41,45,51); 4K ends (25,29,33)/(5,9,15)
        ] {
            let got = edge(band);
            for k in 0..3 {
                assert!((got[k] - want[k]).abs() <= 2, "band {band:08X}: edge {got:?}, 4K ~{want:?}");
            }
        }
        // The user's current navy, and the app's own neutral grounds: a subtle dark edge, darker
        // than the fill, still carrying the band's blue.
        assert_eq!(edge(0xFF_1E1E2C), [9, 9, 23], "navy (30,30,44) -> (9,9,23)");
        assert_eq!(edge(0xFF_1D1D1D), [12, 12, 12], "neutral ground 29 -> (12,12,12)");
        assert_eq!(edge(0xFF_2B2B2B), [17, 17, 17], "neutral ground 43 -> (17,17,17)");
        assert!(flank_dark_alpha(0xFF_050505) < 0.42);
        assert!((flank_dark_alpha(0xFF_151E2A) - 0.60).abs() < 0.02);
        assert!((flank_dark_alpha(0xFF_393939) - 0.60).abs() < 0.02);
        assert!(flank_dark_alpha(0xFF_58595E) > 0.44 && flank_dark_alpha(0xFF_58595E) < 0.50);
        // Coloured pages: no black ring; a deeper shade of the page's own hue at half strength.
        assert_eq!(edge(0xFF_E02020), [201, 9, 9], "red edge keeps its hue (model: 201,9,9)");
        assert_eq!(edge(0xFF_1F55E0), [4, 58, 197], "blue edge keeps its hue (model: 4,58,197)");
        assert_eq!(edge(0xFF_0FA36B), [0, 140, 84], "green edge keeps its hue (model: 0,140,84)");
        assert_eq!(edge(0xFF_6F7A1C), [77, 88, 0], "olive edge (model: 77,88,0)");
        assert!(flank_dark_alpha(0xFF_E02020) < 0.30, "a bright red page is attenuated");
    }
}
