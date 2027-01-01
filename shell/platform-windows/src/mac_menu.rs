//! The context menus of macOS 27.2 (26B123): their shape, colours, timing and glass, as its code
//! builds them. A point there is a DIP here.
//!
//! AppKit has the geometry, colours and timing; DesignLibrary the glass of the menu variant, which
//! changes with a menu's height; QuartzCore how it is drawn. `mac_menu.hlsl` draws it.

use std::time::Duration;

use crate::mac_popover::Tail;

use windows::UI::ViewManagement::UISettings;
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};

// Geometry, in points: `-[NSPopupMenuWindow initWithContextMenuImpl:]` (the corners),
// `-[NSContextMenuImpl lineHeight]`, `_paddingOnEdge:`, `_selectionLayerFrameForView:`,
// `_themeStateOuterPadding` and the hairline measured on a Mac.
pub(crate) const CORNER_RADIUS: f32 = 12.0;
pub(crate) const ROW_HEIGHT: f32 = 24.0;
/// Above the first row and under the last, and of the highlight from the sides.
pub(crate) const PADDING: f32 = 5.0;
pub(crate) const HIGHLIGHT_RADIUS: f32 = 7.0;
/// A title from the menu's edge; one with a check mark before it, that much further.
pub(crate) const TITLE_INSET: f32 = 16.0;
pub(crate) const STATE_COLUMN: f32 = 13.0;
/// An icon and the gap after it, before a title: where a Mac has titles with one, at 38.
pub(crate) const ICON_COLUMN: f32 = 22.0;
/// After the widest icon of a menu where some rows have none.
pub(crate) const ICON_GAP: f32 = 8.0;
pub(crate) const SEPARATOR_HEIGHT: f32 = 11.0;
/// Where a separator's line ends, from the right edge; it starts where the titles do.
pub(crate) const SEPARATOR_END: f32 = 16.0;
/// `+[NSContextMenuItemView menuItemFont]`, and the same for the shortcuts.
pub(crate) const FONT_SIZE: f32 = 13.0;
/// How far a submenu lies over the menu it is of: `_positionSubmenuHorizontally:`.
pub(crate) const SUBMENU_OVERLAP: f32 = 5.0;

// Time: `presentAsSubmenu`, `-[NSCocoaMenuImpl performDefaultAction:completion:]`,
// `_NSMenuWillSendActionNotificationDelay` and `_NSMenuThemeCloseAnimationLength`. A context menu
// opens with no animation (`_commonPresentFromView:animated:`, type 0).
pub(crate) const SUBMENU_DELAY: Duration = Duration::from_millis(200);
/// A chosen row: its highlight goes, comes back, and then the menus fade. 60 ms into that the command
/// runs on the Mac, and clicks are for others again. Here it runs at the click, by the user's word:
/// the blink and the fade go beside it.
pub(crate) const BLINK_OFF: f32 = 0.034;
pub(crate) const BLINK_ON: f32 = 0.067;
pub(crate) const ACTION_DELAY: Duration = Duration::from_millis(60);
pub(crate) const CLOSE_FADE: f32 = 0.236;

// The column after the titles: `-[NSContextMenuImpl _optimalSizeForMenuItemAtIndex:]` keeps 22
// points between the longest title and it, and it is as wide as the longest shortcut, or as the
// submenu's arrow, `max(9, point size - 4)`. `layoutTrailingContents` ends a shortcut 19 from the
// edge. The arrow is the one photographed on a Mac: its middle, its size and its stroke.
pub(crate) const TRAILING_GAP: f32 = 22.0;
pub(crate) const ARROW_COLUMN: f32 = 9.0;
pub(crate) const SHORTCUT_END: f32 = 19.0;
pub(crate) const CHEVRON_CENTER: f32 = 23.0;
pub(crate) const CHEVRON_SIZE: [f32; 2] = [5.2, 9.0];
pub(crate) const CHEVRON_STROKE: f32 = 1.7;

// Colours: `-[NSMenuItemView _updateAttributesFromItemIncludingFont:includingColor:]`, asked of
// `NSColor` in each appearance. The selected row is opaque accent
// (`-[NSVisualEffectViewColorMatrixImpl _fillColorWithParameters:appearance:]`).
/// The blue a Mac lights a row with when no accent is chosen: `systemBlueColor`. Photographed on
/// macOS 27 it is (0, 133, 255); `controlAccentColor` asked with no app running says 0x007AFF.
pub(crate) const fn accent(dark: bool) -> u32 {
    if dark { 0x0091FF } else { 0x0088FF }
}
/// `labelColor`: titles, check marks and the submenu chevron.
pub(crate) const LABEL_ALPHA: f32 = 0.847;
/// `tertiaryLabelColor`: shortcuts, headers and commands that cannot be used.
pub(crate) const fn tertiary_alpha(dark: bool) -> f32 {
    if dark { 0.247 } else { 0.259 }
}
/// `secondaryLabelColor`: the line under a title.
pub(crate) const fn secondary_alpha(dark: bool) -> f32 {
    if dark { 0.549 } else { 0.498 }
}
pub(crate) const fn separator_alpha(dark: bool) -> f32 {
    if dark { 0.12 } else { 0.10 }
}
/// `quaternaryLabelColor`: the row of a submenu that has the pointer in it.
pub(crate) const PARENT_ALPHA: f32 = 0.098;
/// What is drawn over glass in those colours is vibrant (`vibrantColorMatrixSourceOver`): it is
/// this much of what is behind, plus [`vibrancy_bias`], and then laid over it.
pub(crate) const VIBRANCY: f32 = 0.3125;
pub(crate) const fn vibrancy_bias(dark: bool) -> f32 {
    if dark { 0.9375 } else { -0.25 }
}

// The glass, `resolvedParameters` of DesignLibrary's menu variant (dumped at several sizes).
pub(crate) const BLUR_RADIUS: f32 = 10.0;
pub(crate) const INNER_LENS: [f32; 2] = [20.0, -60.0];
pub(crate) const OUTER_LENS_OPACITY: f32 = 0.6;
pub(crate) const BLUR_FILL_EXTREME: f32 = 0.9;
pub(crate) const BLUR_FILL_NORMAL: f32 = 0.5;
pub(crate) const RING_OFFSET: f32 = 8.0;
pub(crate) const RING_STROKE: f32 = 4.0;
pub(crate) const RING_BLUR: f32 = 5.0;
pub(crate) const RING_OPACITY: f32 = 0.06;
// Outside a menu there is only what its window is given by the window server: what the glass would
// draw there itself (its shadow, `darkSpecular`) is cut off at the window. From the table
// `__NSWindowDefaultShadowSpec`, the way `_NSWindowConstructShadowParameters` reads it for a menu.
// Photographed on a Mac, the shade round a light menu is this one, not the glass's.
pub(crate) const SHADOW_OFFSET: f32 = 4.0;
/// Its blur's deviation, in points.
pub(crate) const SHADOW_RADIUS: f32 = 8.0;
pub(crate) const fn shadow_density(dark: bool) -> f32 {
    if dark { 0.3 } else { 0.22 }
}
/// The window server's rim, a black line just outside the edge and a white one just inside it:
/// `[outer width, outer density, inner width, inner density]`, widths in points.
pub(crate) const fn window_rim(dark: bool) -> [f32; 4] {
    if dark { [0.5, 0.85, 1.0, 0.08] } else { [1.0, 0.55, 0.5, 0.1] }
}
/// The light menu's outer line is a soft one. How much of its density darkens its first pixel and
/// its second, as photographed: the table does not say how the window server softens it.
pub(crate) const SOFT_RIM: [f32; 2] = [0.25, 0.09];
/// A rim's width in pixels, as AppKit rounds it: two once it comes to more than two, else one.
pub(crate) fn rim_pixels(width: f32, scale: f32) -> f32 {
    if width * scale + 1.0 / 256.0 > 2.0 { 2.0 } else { 1.0 }
}
/// The rim in pixels at `scale`: the black of the first pixel outside the edge and of the second,
/// the white inside it and how many pixels that is wide.
pub(crate) fn edge_of(dark: bool, scale: f32) -> [f32; 4] {
    let [outer_width, outer, inner_width, inner] = window_rim(dark);
    let [first, second] = if dark { [1.0, 1.0] } else { SOFT_RIM };
    let wide = rim_pixels(outer_width, scale) > 1.0;
    [outer * first, if wide { outer * second } else { 0.0 }, inner, rim_pixels(inner_width, scale)]
}
/// How much of a pixel lies up to `s` pixels past its middle, along `way` (of length 1): the exact
/// area, as `mac_menu.hlsl` has it.
pub(crate) fn share_of(s: f32, way: [f32; 2]) -> f32 {
    let [x, y] = way.map(f32::abs);
    let (a, b) = (x.max(y).max(0.0001), x.min(y).max(0.0001));
    let t = ((a + b) * 0.5 - s.abs()).max(0.0);
    let most = if s.abs() <= (a - b) * 0.5 { 0.5 + s.abs() / a } else { 1.0 - t * t / (2.0 * a * b) };
    if s < 0.0 { 1.0 - most } else { most }
}

/// The black round a menu in a pixel `d` pixels outside its edge, which faces `way` there, and `low`
/// points outside the edge of its shadow: what `mac_menu.hlsl` draws there, for a menu it cannot
/// draw. As there, a pixel of several things shows the light of each by its share.
pub(crate) fn window_shade(d: f32, way: [f32; 2], low: f32, dark: bool, scale: f32) -> f32 {
    const LIGHT: f32 = 2.2;
    let [first, second, ..] = edge_of(dark, scale);
    let cast = shadow_density(dark) * 0.5 * erfc(low / (std::f32::consts::SQRT_2 * SHADOW_RADIUS));
    let [inside, to_first, to_second] = [0.0, 1.0, 2.0].map(|at| share_of(at - d, way));
    let through = |line: f32| ((1.0 - cast) * (1.0 - line)).powf(LIGHT);
    let light = inside
        + (to_first - inside) * through(first)
        + (to_second - to_first) * through(second)
        + (1.0 - to_second) * through(0.0);
    1.0 - light.clamp(0.0, 1.0).powf(1.0 / LIGHT)
}
/// `erfc`, as Abramowitz and Stegun give it (7.1.27): close enough for a shadow.
fn erfc(x: f32) -> f32 {
    let a = x.abs();
    let t = 1.0 + a * (0.278_393 + a * (0.230_389 + a * (0.000_972 + a * 0.078_108)));
    let y = 1.0 / (t * t * t * t);
    if x >= 0.0 { y } else { 2.0 - y }
}

// The glass of a sheet that hangs from a toolbar: DesignLibrary's window variant, read from the filter
// of an `NSToolbarConfigPanel` open on macOS 27.2, in both appearances. All else is a menu's. The
// window server gives such a window neither a shadow nor a rim: both are the glass's own.
pub(crate) const SHEET_RADIUS: f32 = 16.0;
pub(crate) const SHEET_BLUR: f32 = 5.0;
pub(crate) const SHEET_SHADOW_OFFSET: f32 = 10.0;
/// Its blur's deviation, in points, of a radius of 24: photographed there, both ways out of the glass.
pub(crate) const SHEET_SHADOW_RADIUS: f32 = 16.3;
pub(crate) const fn sheet_shadow_density(dark: bool) -> f32 {
    if dark { 0.21 } else { 0.18 }
}
/// The dark light at its sides (`darkSpecular`), a point wide just outside the edge: how far round it
/// goes to each side, in degrees, how strong it is, and how much of what is behind it takes.
pub(crate) const fn flank_spread(dark: bool) -> f32 {
    if dark { 75.0 } else { 96.0 }
}
pub(crate) const FLANK_AMOUNT: f32 = 0.4;
pub(crate) const FLANK_TAKES: f32 = 0.25;
/// How far out of a sheet, in points, anything of it is drawn, also while it comes from above.
pub(crate) const SHEET_REACH: f32 = 60.0;
/// How far round a sheet `width` by `height` points the backdrop is read: as far as the colour that
/// runs in comes from.
pub(crate) fn sheet_margin(width: f32, height: f32) -> f32 {
    (0.35 * width.min(height)).clamp(BACKDROP_MARGIN, 200.0)
}

/// The light on the top and bottom edges: a line a point wide and a soft one eight wide.
pub(crate) const RIM_AMOUNT: f32 = 0.5;
pub(crate) const RIM_DIFFUSE: [f32; 3] = [8.0, 0.65, 0.15];
pub(crate) const RIM_DODGE: f32 = 0.15;

/// The height from which a menu's glass grows thicker, and where it is whole.
const THICKER: [f32; 2] = [64.0, 160.0];

/// What the system asks of glass: Windows' transparency effects off, a contrast theme, and
/// animation effects off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Access {
    pub(crate) reduce_transparency: bool,
    pub(crate) increase_contrast: bool,
    pub(crate) reduce_motion: bool,
}

impl Access {
    /// As Windows has it now.
    pub(crate) fn of_system() -> Self {
        let transparent = UISettings::new().and_then(|settings| settings.AdvancedEffectsEnabled()).unwrap_or(true);
        let mut contrast = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
        // SAFETY: Queries one structure whose size it is told.
        let high = unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                contrast.cbSize,
                Some((&raw mut contrast).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .is_ok()
            && contrast.dwFlags.contains(HCF_HIGHCONTRASTON);
        Self {
            reduce_transparency: !transparent,
            increase_contrast: high,
            reduce_motion: crate::app_kit::input::system_prefers_reduced_motion(),
        }
    }
}

/// The glass of a menu of some size, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Glass {
    pub(crate) blur_radius: f32,
    /// How much of the blur each depth has, and the depths (negative inside).
    pub(crate) blur_opacity: [f32; 4],
    pub(crate) blur_at: [f32; 4],
    /// Height and amount of the inner and the outer lens.
    pub(crate) lens: [f32; 4],
    pub(crate) outer_at: [f32; 2],
    pub(crate) outer_opacity: f32,
    /// Lighten, darken and normal of the wide blur filled back in.
    pub(crate) fill: [f32; 3],
    /// Black, white and saturation of the face (in YCbCr), and the most light it lets through.
    pub(crate) face: [f32; 3],
    pub(crate) max_luminance: f32,
    /// Its fill, straight alpha.
    pub(crate) face_fill: [f32; 4],
    /// How far in the colour around runs in, how much of it, and its own black, white and
    /// saturation.
    pub(crate) bleed_reach: f32,
    pub(crate) bleed_opacity: f32,
    pub(crate) bleed_face: [f32; 3],
    /// Whether it only darkens (light menus).
    pub(crate) bleed_darkens: bool,
    pub(crate) rim_spread: f32,
    pub(crate) ring_opacity: f32,
}

/// How far round the glass the backdrop is read, in points (the recipe's
/// `derived.backdropMarginWidth` for the menu variant).
pub(crate) const BACKDROP_MARGIN: f32 = 70.0;

/// What a blur radius of the recipe is in our pyramid's texels (one a point). macOS multiplies
/// every radius by 1.6 and by the capture's scale (`compute_variable_blur_parameters`,
/// `GlassBackgroundFilter::render`); in points, on the Mac's two pixels a point, that is 0.8.
pub(crate) const RADIUS_IN_TEXELS: f32 = 0.8;

/// The wide blur filled back in, in the pyramid's texels. The recipe says 16 points, which read
/// as the other radii are would be 12.8; the Mac's own menu shows the level of 8, measured on its
/// recording at the menu's foot, not found in its code.
pub(crate) const FILL_IN_TEXELS: f32 = 8.0;

/// The radius of the blur the colour around is taken from: half of as far as it reaches, to 160
/// points (`get_glass_filter_bleed_blur_radius`).
pub(crate) fn bleed_radius(reach: f32) -> f32 {
    reach.min(160.0) * 0.5
}

/// `0..=1`: how far a menu `height` points tall has gone from a small one's glass to a menu's.
fn thickness(height: f32) -> f32 {
    ((height - THICKER[0]) / (THICKER[1] - THICKER[0])).clamp(0.0, 1.0)
}

impl Glass {
    /// The glass of a menu `width` by `height` points.
    pub(crate) fn of(width: f32, height: f32, dark: bool, access: Access) -> Self {
        let thick = thickness(height);
        let mut glass = Self {
            blur_radius: BLUR_RADIUS,
            blur_opacity: [0.8 * thick, 0.4 * thick, 0.5, 1.0],
            blur_at: [-width * 0.5, -1.0, 0.0, 0.0],
            lens: [INNER_LENS[0], INNER_LENS[1], (0.2 * height).max(16.0), (0.25 * height).max(16.0)],
            outer_at: [-1.0, 0.0],
            outer_opacity: OUTER_LENS_OPACITY,
            fill: if dark {
                [0.0, BLUR_FILL_EXTREME, BLUR_FILL_NORMAL]
            } else {
                [BLUR_FILL_EXTREME, 0.0, BLUR_FILL_NORMAL]
            },
            face: if dark { [0.125, 1.125, 1.3] } else { [0.4, 1.03, 1.2] },
            // Dark: less of it lets through the taller the menu. Light: the standard-range value.
            max_luminance: if dark {
                (0.6 - 0.25 * ((height - 64.0) / 40.0).clamp(0.0, 1.0)).max(TALL_LUMINANCE)
            } else {
                0.94
            },
            face_fill: if dark { [0.0; 4] } else { [1.0, 1.0, 1.0, 0.2] },
            bleed_reach: 0.35 * height,
            bleed_opacity: if dark { 0.8 } else { 0.5 } * thick,
            bleed_face: if dark { [0.125, 0.5, 1.0] } else { [0.9, 1.0, 1.2] },
            bleed_darkens: !dark,
            rim_spread: 80.0 + 10.0 * ((height - 96.0) / 96.0).clamp(0.0, 1.0),
            ring_opacity: RING_OPACITY,
        };
        if access.reduce_motion {
            glass.blur_radius = 16.0;
            glass.blur_opacity = [thick, 0.5 * thick, 0.3125, 0.625];
            glass.lens[0] = 0.0;
        }
        if access.increase_contrast {
            if dark {
                glass.face = [0.1, 0.3, 0.8];
                glass.face_fill = [0.12, 0.12, 0.12, 0.4];
            } else {
                glass.face = [0.5, 1.03, 0.8];
                glass.face_fill = [1.0, 1.0, 1.0, 0.45];
            }
        }
        if access.reduce_transparency {
            glass.blur_radius = 100.0;
            glass.blur_opacity = [1.0, 1.0, 0.1, 0.1];
            glass.lens = [0.0; 4];
            glass.outer_opacity = 0.0;
            glass.bleed_opacity = 0.0;
            glass.ring_opacity = 0.0;
            if dark {
                glass.face = [0.2, 0.2, 0.7];
                glass.face_fill = [0.0, 0.0, 0.0, 0.6];
            } else {
                glass.face = [0.9, 1.03, 0.9];
                glass.face_fill = [1.0, 1.0, 1.0, 0.8];
            }
        }
        glass
    }

    /// The glass of a sheet `width` by `height` points: how deep all of it goes is told by the shorter
    /// side.
    pub(crate) fn of_sheet(width: f32, height: f32, dark: bool, access: Access) -> Self {
        let least = width.min(height);
        let mut glass = Self::of(least, least, dark, access);
        if !access.reduce_motion && !access.reduce_transparency {
            glass.blur_radius = SHEET_BLUR;
        }
        glass
    }

    /// The face over `behind` (sRGB, `0..=1`), as `face_of` in `mac_menu.hlsl`.
    #[cfg(test)]
    pub(crate) fn face_over(&self, behind: [f32; 3]) -> [f32; 3] {
        let y = luminance(behind);
        let scale = (1.0 - y * (1.0 - self.max_luminance)).clamp(0.0, 1.0);
        let boost = 1.0 + 0.3 * (1.0 - scale);
        let pre = behind.map(|c| scale * y + (scale * c - scale * y) * boost);
        let graded = ycc(pre, self.face);
        let [r, g, b, a] = self.face_fill;
        std::array::from_fn(|i| graded[i].clamp(0.0, 1.0) * (1.0 - a) + [r, g, b][i] * a)
    }
}

#[cfg(test)]
fn luminance([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// `CA::ColorMatrix::set_ycc_composite`: lightness from `black` to `white`, colour times `sat`.
#[cfg(test)]
fn ycc(c: [f32; 3], [black, white, sat]: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = c;
    let y = black + (white - black) * luminance(c);
    let cb = (-0.1146 * r - 0.3854 * g + 0.5 * b) * sat;
    let cr = (0.5 * r - 0.4542 * g - 0.0458 * b) * sat;
    [y + 1.5748 * cr, y - 0.187_324 * cb - 0.468_124 * cr, y + 1.8556 * cb]
}

/// Schlick's bias, as the shade and the light on an edge are shaped by: `x / ((1/b - 2)(1-x) + 1)`.
fn bias_of(amount: f32) -> f32 {
    1.0 / amount - 2.0
}

/// What `mac_menu.hlsl` is told: see its `cbuffer`.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Constants {
    pub(crate) body: [f32; 4],
    pub(crate) place: [f32; 4],
    pub(crate) hover: [f32; 4],
    pub(crate) pill: [f32; 4],
    pub(crate) accent: [f32; 4],
    pub(crate) crop: [f32; 4],
    pub(crate) sampling: [f32; 4],
    pub(crate) frost: [f32; 4],
    /// The blur's radius and the colour around's, whether what is behind is there softened, and how
    /// many pixels a point of that is: as many as at rest, however small the glass still is.
    pub(crate) blurs: [f32; 4],
    pub(crate) depth_opacity: [f32; 4],
    pub(crate) depth_at: [f32; 4],
    pub(crate) lens: [f32; 4],
    pub(crate) lens_out: [f32; 4],
    pub(crate) fill: [f32; 4],
    pub(crate) face: [f32; 4],
    pub(crate) face_fill: [f32; 4],
    pub(crate) bleed: [f32; 4],
    pub(crate) bleed_face: [f32; 4],
    pub(crate) shadow: [f32; 4],
    pub(crate) ring: [f32; 4],
    /// The window's rim: the black of the first pixel outside and of the second, the white
    /// inside and how many pixels wide.
    pub(crate) edge: [f32; 4],
    pub(crate) rim: [f32; 4],
    pub(crate) text: [f32; 4],
    /// Of a balloon (`mac_popover`): how far along its edge from the middle its tail is, where: up or to
    /// the left (-1), down or to the right (1) or none (0), and whether it is at a side (1).
    pub(crate) tail: [f32; 4],
    /// While it grows: from where, how many pixels at rest one is, and that it does (1).
    pub(crate) zoom: [f32; 4],
    /// The dark light at a sheet's sides: the cosine of its spread, its bias, how much it takes; and
    /// how many pixels lower than its place all of it is, while it slides there.
    pub(crate) flank: [f32; 4],
}

/// The light dark glass lets through at most, from about 104 points of height on.
const TALL_LUMINANCE: f32 = 0.35;

/// Where a menu is in its window, in pixels, and what of it is lit.
pub(crate) struct Frame {
    /// Center and half size of its glass.
    pub(crate) body: [f32; 4],
    pub(crate) scale: f32,
    pub(crate) radius: f32,
    pub(crate) dark: bool,
    /// How much of it is there, `0..=1`.
    pub(crate) shown: f32,
    /// Center and half size of the highlighted row, its corners, and how much of it is there.
    pub(crate) hover: [f32; 4],
    pub(crate) hover_radius: f32,
    pub(crate) hover_amount: f32,
    /// The highlight is the grey of a row whose submenu has the pointer.
    pub(crate) parent: bool,
    pub(crate) accent: [f32; 3],
    pub(crate) access: Access,
}

impl Constants {
    pub(crate) fn new(frame: &Frame) -> Self {
        Self::with(frame, Glass::of)
    }

    /// A sheet that hangs from a toolbar.
    pub(crate) fn sheet(frame: &Frame) -> Self {
        Self {
            shadow: [SHEET_SHADOW_OFFSET, SHEET_SHADOW_RADIUS, sheet_shadow_density(frame.dark), 0.0],
            edge: [0.0, 0.0, 0.0, 1.0],
            flank: [flank_spread(frame.dark).to_radians().cos(), bias_of(FLANK_AMOUNT), FLANK_TAKES, 0.0],
            ..Self::with(frame, Glass::of_sheet)
        }
    }

    fn with(frame: &Frame, glass: fn(f32, f32, bool, Access) -> Glass) -> Self {
        let dpi = frame.scale.max(0.25);
        let [_, _, half_w, half_h] = frame.body;
        let (width, height) = (2.0 * half_w / dpi, 2.0 * half_h / dpi);
        let glass = glass(width, height, frame.dark, frame.access);
        let cos = |degrees: f32| degrees.to_radians().cos();
        let [fill_l, fill_d, fill_n] = glass.fill;
        let [black, white, sat] = glass.face;
        let [bleed_black, bleed_white, bleed_sat] = glass.bleed_face;
        let [r, g, b] = frame.accent;
        Self {
            body: frame.body,
            place: [dpi, frame.radius, f32::from(u8::from(frame.dark)), frame.shown],
            hover: frame.hover,
            pill: [frame.hover_radius, frame.hover_amount, f32::from(u8::from(frame.parent)), PARENT_ALPHA],
            accent: [r, g, b, 1.0],
            blurs: [
                glass.blur_radius * RADIUS_IN_TEXELS,
                bleed_radius(glass.bleed_reach) * RADIUS_IN_TEXELS,
                0.0,
                dpi,
            ],
            depth_opacity: glass.blur_opacity,
            depth_at: glass.blur_at,
            lens: glass.lens,
            lens_out: [glass.outer_at[0], glass.outer_at[1], glass.outer_opacity, 0.0],
            fill: [FILL_IN_TEXELS, fill_l, fill_d, fill_n],
            face: [black, white, sat, 1.0 - glass.max_luminance],
            face_fill: glass.face_fill,
            bleed: [
                glass.bleed_reach,
                glass.bleed_opacity,
                f32::from(u8::from(glass.bleed_darkens)),
                f32::from(u8::from(!glass.bleed_darkens)),
            ],
            bleed_face: [bleed_black, bleed_white, bleed_sat, 0.0],
            shadow: [SHADOW_OFFSET, SHADOW_RADIUS, shadow_density(frame.dark), 0.0],
            ring: [RING_OFFSET, RING_STROKE, RING_BLUR, glass.ring_opacity],
            edge: edge_of(frame.dark, dpi),
            rim: [
                cos(glass.rim_spread),
                cos(glass.rim_spread * RIM_DIFFUSE[1]),
                bias_of(RIM_AMOUNT * RIM_DIFFUSE[2]),
                RIM_DIFFUSE[0],
            ],
            text: [
                vibrancy_bias(frame.dark),
                VIBRANCY,
                f32::from(u8::from(frame.dark)),
                RIM_DODGE,
            ],
            ..Self::default()
        }
    }

    /// A low panel of ours: dark glass this low lets more through on a Mac, whose words then turn
    /// dark. Ours stay white, so it holds back as much as a tall menu does.
    pub(crate) fn held_back(mut self) -> Self {
        if self.place[2] > 0.5 {
            self.face[3] = self.face[3].max(1.0 - TALL_LUMINANCE);
        }
        self
    }

    /// A balloon, with its tail.
    pub(crate) fn with_tail(mut self, tail: Tail) -> Self {
        let along = usize::from(tail.edge.is_side());
        self.tail = [tail.tip[along] - self.body[along], tail.edge.way(), along as f32, 0.0];
        self.lens[0] = self.lens[0].min(crate::mac_popover::LENS);
        self
    }

    /// All of it as one picture so many times its size, from the point `about`, which stays. Its glass
    /// is that of its size at rest, so nothing of it jumps as it grows.
    pub(crate) fn grown(mut self, about: [f32; 2], size: f32) -> Self {
        let size = size.max(0.001);
        for place in [&mut self.body, &mut self.hover] {
            place[0] = about[0] + (place[0] - about[0]) * size;
            place[1] = about[1] + (place[1] - about[1]) * size;
            place[2] *= size;
            place[3] *= size;
        }
        self.place[0] *= size;
        self.place[1] *= size;
        self.pill[0] *= size;
        self.tail[0] *= size;
        // Less than a pixel of it is that much of one.
        self.place[3] *= (2.0 * self.body[2].min(self.body[3])).min(1.0);
        self.zoom = [about[0], about[1], 1.0 / size, 1.0];
        self
    }

    /// All of it `by` pixels lower than its place, on its way there.
    pub(crate) fn slid(mut self, by: f32) -> Self {
        self.body[1] += by;
        self.hover[1] += by;
        self.zoom = [0.0, 0.0, 1.0, 1.0];
        self.flank[3] = by;
        self
    }

    /// A panel that floats lower than a menu: so much of a menu's shadow.
    pub(crate) fn with_cast(mut self, cast: f32) -> Self {
        self.shadow[2] *= cast.clamp(0.0, 1.0);
        self
    }
}

/// How far out of a menu, in points, anything of it is drawn: its shadow, and that lower than the
/// rest of it.
pub(crate) const SHADOW_REACH: f32 = 28.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mac_popover::Edge;

    fn near(one: f32, other: f32) -> bool {
        (one - other).abs() < 0.0015
    }

    #[test]
    fn a_pixels_share_is_the_area_past_its_edge() {
        const FINE: usize = 200;
        for turn in [0.0f32, 10.0, 33.0, 45.0, 71.0, 90.0, 200.0] {
            let (sin, cos) = turn.to_radians().sin_cos();
            for s in [-0.8f32, -0.5, -0.2, 0.0, 0.1, 0.45, 0.6, 0.9] {
                let at = |k: usize| (k as f32 + 0.5) / FINE as f32 - 0.5;
                let within = (0..FINE * FINE).filter(|k| at(k % FINE) * cos + at(k / FINE) * sin <= s).count();
                let want = within as f32 / (FINE * FINE) as f32;
                let got = share_of(s, [cos, sin]);
                assert!((got - want).abs() < 0.01, "{turn} degrees, {s}: {got} for {want}");
            }
        }
        // Where the edge faces nowhere, in the middle of the glass, it is a number still.
        assert_eq!((share_of(9.0, [0.0; 2]), share_of(-9.0, [0.0; 2])), (1.0, 0.0));
    }

    #[test]
    fn a_menu_without_its_shader_has_the_same_black_round_it() {
        for (dark, scale) in [(true, 1.0), (false, 1.0), (true, 2.0), (false, 2.0)] {
            let [first, ..] = edge_of(dark, scale);
            let far = 1000.0;
            // Along a side the line is whole in its pixel, and none of it is in the glass.
            let side = window_shade(0.5, [0.0, -1.0], far, dark, scale);
            assert!(near(side, first), "{dark} {scale}: {side}");
            assert!(near(window_shade(-0.5, [0.0, -1.0], far, dark, scale), 0.0));
            // A pixel half in the glass has less than half of the line's black.
            let half = window_shade(0.0, [0.0, -1.0], far, dark, scale);
            assert!(half > 0.0 && half < first * 0.5, "{dark} {scale}: {half} of {first}");
        }
    }

    // `resolvedParameters` of the menu variant, asked of macOS 27.2 at these sizes.
    #[test]
    fn the_glass_is_what_macos_resolves_at_each_height() {
        let access = Access::default();
        for (height, blur, edge, outer, max_luma, spread) in [
            (60.0, [0.0, 0.0], 0.0, [16.0, 16.0], 0.6, 80.0),
            (82.0, [0.15, 0.075], 0.15, [16.4, 20.5], 0.4875, 80.0),
            (96.0, [0.267, 0.133], 0.267, [19.2, 24.0], 0.4, 80.0),
            (110.0, [0.383, 0.192], 0.383, [22.0, 27.5], 0.35, 81.458),
            (140.0, [0.633, 0.317], 0.633, [28.0, 35.0], 0.35, 84.583),
            (200.0, [0.8, 0.4], 0.8, [40.0, 50.0], 0.35, 90.0),
            (480.0, [0.8, 0.4], 0.8, [96.0, 120.0], 0.35, 90.0),
        ] {
            let dark = Glass::of(250.0, height, true, access);
            assert!(near(dark.blur_opacity[0], blur[0]) && near(dark.blur_opacity[1], blur[1]), "{height}: {dark:?}");
            assert!(near(dark.bleed_opacity, edge), "{height}: {}", dark.bleed_opacity);
            assert!(near(dark.lens[2], outer[0]) && near(dark.lens[3], outer[1]), "{height}: {dark:?}");
            assert!(near(dark.max_luminance, max_luma), "{height}: {}", dark.max_luminance);
            assert!(near(dark.rim_spread, spread), "{height}: {}", dark.rim_spread);
            let light = Glass::of(250.0, height, false, access);
            assert!(near(light.bleed_opacity, edge * 0.5 / 0.8), "{height}: {}", light.bleed_opacity);
            assert_eq!((light.max_luminance, light.face, light.face_fill), (0.94, [0.4, 1.03, 1.2], [1.0, 1.0, 1.0, 0.2]));
        }
        let menu = Glass::of(250.0, 200.0, true, access);
        assert_eq!((menu.blur_radius, menu.blur_at), (10.0, [-125.0, -1.0, 0.0, 0.0]));
        assert_eq!((menu.lens[0], menu.lens[1], menu.outer_at, menu.outer_opacity), (20.0, -60.0, [-1.0, 0.0], 0.6));
        assert_eq!((menu.face, menu.fill, menu.bleed_face), ([0.125, 1.125, 1.3], [0.0, 0.9, 0.5], [0.125, 0.5, 1.0]));
        assert!(near(menu.bleed_reach, 70.0));
    }

    // `glassBackground` of the glass under an `NSToolbarConfigPanel` 630 by 564 points, asked of
    // macOS 27.2 while it was open. (Its tint was set to 0.475 there; these are for the middle, 0.5.)
    #[test]
    fn a_sheets_glass_is_the_one_of_the_macs_own() {
        for dark in [true, false] {
            let glass = Glass::of_sheet(630.0, 564.0, dark, Access::default());
            assert_eq!((glass.blur_radius, glass.blur_at), (5.0, [-282.0, -1.0, 0.0, 0.0]));
            assert_eq!(glass.blur_opacity, [0.8, 0.4, 0.5, 1.0]);
            assert!(near(glass.lens[2], 112.8) && near(glass.lens[3], 141.0) && near(glass.bleed_reach, 197.4), "{glass:?}");
            assert_eq!(glass.lens[..2], [20.0, -60.0]);
            assert_eq!(glass.bleed_opacity, if dark { 0.8 } else { 0.5 });
            assert!(near(glass.max_luminance, if dark { 0.35 } else { 0.94 }));
            // A wide one is told by its height, as that one was.
            assert_eq!(Glass::of_sheet(1254.0, 564.0, dark, Access::default()), glass);
        }
        assert_eq!(sheet_margin(1254.0, 500.0), 175.0);
        let still = Glass::of_sheet(630.0, 564.0, true, Access { reduce_motion: true, ..Default::default() });
        assert_eq!(still.blur_radius, 16.0);
    }

    #[test]
    fn a_sheet_has_the_shadow_and_the_edge_of_the_glass_itself() {
        let frame = |dark| Frame {
            body: [400.0, 300.0, 315.0, 250.0],
            scale: 1.0,
            radius: SHEET_RADIUS,
            dark,
            shown: 1.0,
            hover: [0.0; 4],
            hover_radius: 0.0,
            hover_amount: 0.0,
            parent: false,
            accent: [0.0; 3],
            access: Access::default(),
        };
        let sheet = Constants::sheet(&frame(true));
        assert_eq!(sheet.shadow[..3], [10.0, 16.3, 0.21]);
        assert_eq!(Constants::sheet(&frame(false)).shadow[2], 0.18);
        assert_eq!(sheet.edge[..3], [0.0; 3], "nothing of the window server's");
        assert!(near(sheet.flank[0], 0.2588) && near(sheet.flank[1], 0.5) && sheet.flank[2] == 0.25);
        assert_eq!(Constants::new(&frame(true)).flank, [0.0; 4], "a menu has none of it");
        // On its way it is lower, or higher, as one picture.
        let slid = sheet.slid(-32.0);
        assert_eq!((slid.body, slid.flank[3], slid.zoom[3]), ([400.0, 268.0, 315.0, 250.0], -32.0, 1.0));
    }

    #[test]
    fn the_system_settings_change_the_glass_as_on_a_mac() {
        let with = |access| Glass::of(250.0, 200.0, false, access);
        let still = with(Access { reduce_motion: true, ..Default::default() });
        assert_eq!((still.blur_radius, still.blur_opacity, still.lens[0]), (16.0, [1.0, 0.5, 0.3125, 0.625], 0.0));
        let contrast = with(Access { increase_contrast: true, ..Default::default() });
        assert_eq!((contrast.face, contrast.face_fill), ([0.5, 1.03, 0.8], [1.0, 1.0, 1.0, 0.45]));
        let solid = with(Access { reduce_transparency: true, ..Default::default() });
        assert_eq!((solid.blur_radius, solid.blur_opacity), (100.0, [1.0, 1.0, 0.1, 0.1]));
        assert_eq!((solid.lens, solid.bleed_opacity, solid.ring_opacity), ([0.0; 4], 0.0, 0.0));
        assert_eq!((solid.face, solid.face_fill), ([0.9, 1.03, 0.9], [1.0, 1.0, 1.0, 0.8]));
        let dark = Glass::of(250.0, 200.0, true, Access { increase_contrast: true, ..Default::default() });
        assert_eq!((dark.face, dark.face_fill), ([0.1, 0.3, 0.8], [0.12, 0.12, 0.12, 0.4]));
    }

    // Measured on a video of a Mac: a light menu over a page of 237 is 245.
    /// The shape, times and inks of a macOS 27 menu, as its code has them.
    #[test]
    fn the_shape_times_and_inks_are_the_macs() {
        assert_eq!([CORNER_RADIUS, ROW_HEIGHT, PADDING, HIGHLIGHT_RADIUS], [12.0, 24.0, 5.0, 7.0]);
        assert_eq!([TITLE_INSET, STATE_COLUMN, SEPARATOR_HEIGHT, SEPARATOR_END], [16.0, 13.0, 11.0, 16.0]);
        assert_eq!([FONT_SIZE, SUBMENU_OVERLAP], [13.0, 5.0]);
        assert_eq!((SUBMENU_DELAY.as_millis(), ACTION_DELAY.as_millis()), (200, 60));
        assert_eq!([BLINK_OFF, BLINK_ON, CLOSE_FADE], [0.034, 0.067, 0.236]);
        assert_eq!((accent(false), accent(true)), (0x0088FF, 0x0091FF));
        assert_eq!([LABEL_ALPHA, tertiary_alpha(false), tertiary_alpha(true)], [0.847, 0.259, 0.247]);
        assert_eq!([separator_alpha(false), separator_alpha(true), PARENT_ALPHA], [0.10, 0.12, 0.098]);
        assert_eq!((VIBRANCY, vibrancy_bias(false), vibrancy_bias(true)), (0.3125, -0.25, 0.9375));
    }

    #[test]
    fn a_light_menu_over_a_page_is_as_light_as_on_a_mac() {
        let glass = Glass::of(194.0, 163.0, false, Access::default());
        let page = 237.0 / 255.0;
        let face = glass.face_over([page; 3]);
        assert!((face[0] * 255.0 - 245.0).abs() < 1.5, "{}", face[0] * 255.0);
    }

    #[test]
    fn the_constants_are_in_the_points_and_colours_of_the_mac() {
        let frame = Frame {
            body: [250.0, 200.0, 250.0, 200.0],
            scale: 2.0,
            radius: CORNER_RADIUS * 2.0,
            dark: false,
            shown: 1.0,
            hover: [250.0, 100.0, 240.0, 24.0],
            hover_radius: HIGHLIGHT_RADIUS * 2.0,
            hover_amount: 1.0,
            parent: false,
            accent: [0.0, 136.0 / 255.0, 1.0],
            access: Access::default(),
        };
        let constants = Constants::new(&frame);
        assert_eq!(constants.shadow[..3], [4.0, 8.0, 0.22]);
        // At twice the pixels the light menu's soft line is two of them, its white one a single one.
        assert!(near(constants.edge[0], 0.1375) && near(constants.edge[1], 0.0495), "{:?}", constants.edge);
        assert_eq!(constants.edge[2..], [0.1, 1.0]);
        let dark = Constants::new(&Frame { dark: true, ..frame });
        assert_eq!((dark.shadow[2], dark.edge), (0.3, [0.85, 0.0, 0.08, 2.0]));
        assert_eq!(constants.ring, [8.0, 4.0, 5.0, 0.06]);
        assert!(near(constants.rim[2], 11.333), "{:?}", constants.rim);
        assert_eq!(constants.text[..2], [-0.25, 0.3125]);
        assert_eq!(constants.depth_at, [-125.0, -1.0, 0.0, 0.0]);
        // The blur's own radius, and the colour around's: half of 0.35 of its 200 points.
        assert_eq!(constants.blurs, [8.0, 28.0, 0.0, 2.0]);
        assert_eq!(constants.fill[0], FILL_IN_TEXELS);
        assert_eq!(size_of::<Constants>(), 26 * 16);
        assert!(near(constants.with_cast(0.5).shadow[2], 0.11));
        // One that grows is the same all along, about the point it grows from.
        let tail = Tail { tip: [200.0, 40.0], edge: Edge::Top };
        let balloon = constants.with_tail(tail);
        assert_eq!((balloon.tail, balloon.zoom), ([-50.0, -1.0, 0.0, 0.0], [0.0; 4]));
        let half = balloon.grown(tail.tip, 0.5);
        assert_eq!((half.body, half.hover), ([225.0, 120.0, 125.0, 100.0], [225.0, 70.0, 120.0, 12.0]));
        assert_eq!((half.place[0], half.place[1], half.pill[0], half.tail[0]), (1.0, CORNER_RADIUS, HIGHLIGHT_RADIUS, -25.0));
        assert_eq!((half.zoom, half.face, half.lens, half.blurs), ([200.0, 40.0, 2.0, 1.0], balloon.face, balloon.lens, balloon.blurs));
        assert!(balloon.grown(tail.tip, 0.0).zoom[2].is_finite());
        let beside = constants.with_tail(Tail { tip: [-13.0, 130.0], edge: Edge::Left });
        assert_eq!((beside.tail, beside.grown([-13.0, 130.0], 0.5).tail), ([-70.0, -1.0, 1.0, 0.0], [-35.0, -1.0, 1.0, 0.0]));
        // A low panel of ours lets no more light through than a tall menu; in light it is as it was.
        let low = |dark| Constants::new(&Frame { body: [250.0, 40.0, 250.0, 40.0], dark, ..frame });
        assert!(near(low(true).face[3], 0.4) && near(low(true).held_back().face[3], 0.65), "{:?}", low(true).face);
        assert_eq!(low(false).held_back().face, low(false).face);
    }
}
