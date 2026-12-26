//! Control Center's glass for pieces drawn over a picture the program already has, as the player
//! does over a film or a photo.

use shell_core::DockTheme;
use tidal_glass::math::Vec2;
use tidal_glass::tidal_glass::GlassShape;

use crate::glass_menu::gpu::{GlassText, GlassTile, MenuMaterial};
use crate::menu_styler::MenuPalette;

/// What pieces drawn together look like.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlateLook {
    pub theme: DockTheme,
    pub scale: f32,
    /// How deep the glass is: how far its edge bends what is behind, `1` as Control Center's.
    pub depth: f32,
    /// How far it blurs what is behind, in DIPs (a deviation); as Control Center's does when `None`.
    pub blur: Option<f32>,
    /// How much of the colour of `dye` it has, that being its fourth value.
    pub dye: [f32; 4],
    /// How far that is a plain coat (`1`), the same all over, and not lit as a cover's colour is.
    pub even: f32,
}

/// What the pieces drawn over a picture have in common.
pub(crate) struct GlassPlate;

impl GlassPlate {
    /// How far round a piece it draws (its shadow) or sees (what its edge bends), in DIPs.
    pub(crate) const REACH: f32 = 40.0;
}

/// The glass of `tiles` as Control Center has it, as far as `look` says.
pub(crate) fn material_of(look: &PlateLook, busy: f32, tiles: &[GlassTile]) -> MenuMaterial {
    let none = [0.0; 4];
    let whole = GlassShape { center: Vec2::new(0.0, 0.0), half_size: Vec2::new(1.0, 1.0), corner_radius: 0.0, exponent: 2.0 };
    let palette = MenuPalette::for_dock_theme(&look.theme);
    let dark = look.theme.mode.is_dark();
    let text = GlassText { light: dark, shade: f32::from(u8::from(dark)), busy, moving: false };
    let mut material = MenuMaterial::new(whole, none, [1.0, 1.0, 0.0, 0.0], none, none, [0.0; 2], look.scale, &look.theme, &palette)
        .with_tiles(tiles)
        .with_text(text, &look.theme);
    material.deepen(look.depth, look.blur);
    if look.dye[3] > 0.0 {
        for n in 0..tiles.len() {
            material = material.with_dye(n, look.dye).with_even_dye(n, look.even);
        }
    }
    material
}
