//! The look of Mako's menus, for Sonari's popovers: `mac_menu`'s sizes, and the accent under the row
//! the pointer is on, which lights at once. Text turns white over it.

use mako_ui::canvas::Canvas;
use mako_ui::color::with_alpha;
use mako_ui::geom::RectF;

use crate::mac_menu;

/// A menu row's height, in DIPs.
pub(super) const ROW: f32 = mac_menu::ROW_HEIGHT;
/// A section heading's height, in DIPs.
pub(super) const HEADING: f32 = 22.0;
/// The room a separator's rule has the middle of, in DIPs.
pub(super) const SEPARATOR: f32 = mac_menu::SEPARATOR_HEIGHT;
/// From a row's sides to what is written on it, in DIPs, and from the start of its icon to its title.
pub(super) const INSIDE: f32 = mac_menu::TITLE_INSET - mac_menu::PADDING;
pub(super) const ICON: f32 = mac_menu::ICON_COLUMN;

/// `(corner radius, inset, pill radius)` in pixels at `scale`, as Mako's menus have them.
pub(super) fn radii(scale: f32) -> (f32, f32, f32) {
    let points = |v: f32| (v * scale).round();
    (mac_menu::CORNER_RADIUS * scale, points(mac_menu::PADDING), mac_menu::HIGHLIGHT_RADIUS * scale)
}

/// The same of a popover, which has more on it than rows and is rounder: its corners go round those
/// of what is inside it.
pub(super) fn popover_radii(scale: f32) -> (f32, f32, f32) {
    shell_ui::concentric_menu_radii(scale)
}

/// The accent under the row the pointer is on.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Pill(Option<RectF>);

impl Pill {
    /// Lights `row` (in the layer's pixels), or none.
    pub(super) fn aim(&mut self, row: Option<RectF>) {
        self.0 = row;
    }

    pub(super) fn draw(&self, canvas: &mut Canvas<'_>, radius: f32, accent: u32) {
        if let Some(row) = self.0 {
            canvas.fill_rounded_rect(row, radius.min(row.height * 0.5), accent);
        }
    }

    /// Whether `row` is the one that is lit.
    pub(super) fn is_on(&self, row: RectF) -> bool {
        self.0.is_some_and(|lit| lit.y < row.bottom() && lit.bottom() > row.y)
    }

    /// `ink` on `row`: white where it is lit.
    pub(super) fn ink(&self, row: RectF, ink: u32) -> u32 {
        if self.is_on(row) { with_alpha(0xFF_FFFFFF, ((ink >> 24) as f32 / 255.0).max(0.82)) } else { ink }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_lights_at_once_and_its_words_turn_white() {
        let mut pill = Pill::default();
        let (first, second) = (RectF::new(5.0, 40.0, 200.0, 24.0), RectF::new(5.0, 64.0, 200.0, 24.0));
        pill.aim(Some(first));
        assert!(pill.is_on(first) && !pill.is_on(second), "the next one is not touched");
        pill.aim(Some(second));
        assert!(pill.is_on(second) && !pill.is_on(first), "nothing slides: there is no frame to wait for");
        assert_eq!((pill.ink(second, 0xFF_000000), pill.ink(first, 0xFF_000000)), (0xFF_FFFFFF, 0xFF_000000));
        pill.aim(None);
        assert!(!pill.is_on(second));
    }

    #[test]
    fn a_popover_with_rows_is_as_a_menu_is() {
        assert_eq!(radii(1.0), (12.0, 5.0, 7.0));
        assert_eq!(radii(1.5), (18.0, 8.0, 10.5));
        assert_eq!((ROW, INSIDE + 5.0, INSIDE + 5.0 + ICON), (24.0, 16.0, 38.0));
    }
}
