//! The dark glass's two sliders: the same Golden Gate slider as Mako's Settings — a capsule rail
//! with inner ticks, the filled accent and the solid / liquid-lens knob, a label and value on its
//! line and the meanings of its ends under the rail.
//!
//! Their numbers, faces and sizes are Settings' (`SLIDER_ROW_HEIGHT = 54`, rail at 21 DIP, label
//! 13 pt, value 12.5 pt and captions 11 pt), so the update page and Sonari's own Appearance pane
//! move and look exactly like the glass parameters of Settings.

use mako_ui::canvas::Canvas;
use mako_ui::color::with_alpha;
use mako_ui::geom::RectF;
use mako_ui::text::{FontFace, TextEngine};
use mako_ui::tokens::ThemeTokens;
use mako_ui::widgets::slider::{SliderLook, draw_slider_track_and_knob};
use shell_core::GlassProfile;
use shell_core::SonariStrings;
use shell_core::sonari::settings::{
    GLASS_BORDER_MAX, GLASS_BORDER_MIN, GLASS_OPACITY_MAX, GLASS_OPACITY_MIN, SonariSettings,
};

/// The range of the dark glass's opacity, and its measured default in the middle.
pub(super) const OPACITY_MIN: f32 = GLASS_OPACITY_MIN;
pub(super) const OPACITY_MAX: f32 = GLASS_OPACITY_MAX;
/// The range of the dark glass's lines, in DIPs, and its measured default.
pub(super) const BORDER_MIN: f32 = GLASS_BORDER_MIN;
pub(super) const BORDER_MAX: f32 = GLASS_BORDER_MAX;

/// Settings' slider row: `SLIDER_ROW_HEIGHT`, the rail's centre down from the top of the row, its
/// thickness and the number of equal intervals of its tick dots.
pub(super) const ROW_HEIGHT: f32 = 54.0;
/// A narrow row stacks its label, value and rail instead of sharing one line.
pub(super) const ROW_HEIGHT_STACKED: f32 = 64.0;
/// Below this width the row stacks, so the label never runs into the rail.
const STACK_BELOW: f32 = 440.0;
const RAIL_DOWN: f32 = 21.0;
const RAIL_THICK: f32 = 4.0;
/// How far the knob goes past the rail at its ends.
const KNOB_HALF: f32 = 10.0;
const TICKS: u32 = 8;

/// Which of the two sliders it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum At {
    Opacity,
    Border,
}

impl At {
    pub(super) const ALL: [Self; 2] = [Self::Opacity, Self::Border];

    /// Where the knob sits, 0..=1.
    pub(super) fn fraction(self, opacity: f32, border: f32) -> f32 {
        let fraction = match self {
            Self::Opacity => (opacity - OPACITY_MIN) / (OPACITY_MAX - OPACITY_MIN),
            Self::Border => (border - BORDER_MIN) / (BORDER_MAX - BORDER_MIN),
        };
        if fraction.is_finite() { fraction.clamp(0.0, 1.0) } else { 0.0 }
    }

    pub(super) fn fraction_in(self, set: &SonariSettings) -> f32 {
        self.fraction(set.glass_opacity, set.glass_border)
    }

    /// Puts the knob at `fraction`, in the value's own units.
    pub(super) fn set_fraction(self, opacity: &mut f32, border: &mut f32, fraction: f32) {
        let fraction = if fraction.is_finite() { fraction.clamp(0.0, 1.0) } else { 0.0 };
        match self {
            Self::Opacity => *opacity = OPACITY_MIN + fraction * (OPACITY_MAX - OPACITY_MIN),
            Self::Border => *border = BORDER_MIN + fraction * (BORDER_MAX - BORDER_MIN),
        }
    }

    pub(super) fn set_in(self, set: &mut SonariSettings, fraction: f32) {
        self.set_fraction(&mut set.glass_opacity, &mut set.glass_border, fraction);
    }

    pub(super) fn value_text(self, opacity: f32, border: f32) -> String {
        match self {
            Self::Opacity => format!("{:.0}%", opacity * 100.0),
            Self::Border => format!("{:.1} pt", border),
        }
    }

    pub(super) fn value_in(self, set: &SonariSettings) -> String {
        self.value_text(set.glass_opacity, set.glass_border)
    }

    pub(super) fn label(self, t: &SonariStrings) -> &'static str {
        match self {
            Self::Opacity => t.glass_opacity,
            Self::Border => t.glass_border,
        }
    }

    /// What the two ends of the rail mean, under it, as Settings writes them.
    pub(super) fn captions(self, t: &SonariStrings) -> (&'static str, &'static str) {
        match self {
            Self::Opacity => (t.glass_transparent, t.glass_frosted),
            Self::Border => (t.glass_thin, t.glass_thick),
        }
    }
}

/// One slider row, placed: its whole hit area, the rail, and its label, value and captions.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Place {
    pub at: At,
    pub rect: RectF,
    pub track: RectF,
    pub label: RectF,
    pub value: RectF,
    pub caption: RectF,
}

impl Place {
    /// The height a row of `row_width` needs: Settings' 54 DIP, or a taller stacked row when the
    /// panel is too narrow for the label and the rail to share a line.
    pub(super) fn height_for(row_width: f32, s: f32) -> f32 {
        if row_width < STACK_BELOW * s { ROW_HEIGHT_STACKED } else { ROW_HEIGHT }
    }

    /// The row in `row`, in pixels, laid out as Settings' `slider_track` and `draw_slider` do.
    /// A row too narrow for that stacks its label and value over a full-width rail.
    pub(super) fn new(at: At, row: RectF, s: f32) -> Self {
        if row.width < STACK_BELOW * s {
            let value_width = (60.0 * s).min(row.width * 0.35).max(1.0);
            let line = RectF::new(row.x, row.y + 2.0 * s, row.width, 18.0 * s);
            let label = RectF::new(row.x, line.y, (row.width - value_width - 8.0 * s).max(1.0), line.height);
            let value = RectF::new(row.right() - value_width, line.y, value_width, line.height);
            let thick = (RAIL_THICK * s).round().max(2.0);
            let center_y = (row.y + 28.0 * s).round();
            let track = RectF::new(row.x, (center_y - thick * 0.5).round(), row.width, thick);
            let caption = RectF::new(track.x, track.bottom() + 8.0 * s, track.width, 15.0 * s);
            return Self { at, rect: row, track, label, value, caption };
        }
        let x = (row.x + (row.width * 0.42).min(190.0 * s)).round();
        let available = row.right() - x;
        let value_width = (60.0 * s).min(available * 0.35).max(1.0);
        let track_w = (available - value_width).max(1.0).round();
        let thick = (RAIL_THICK * s).round().max(2.0);
        let center_y = (row.y + RAIL_DOWN * s).round();
        let track = RectF::new(x, (center_y - thick * 0.5).round(), track_w, thick);
        let line = RectF::new(row.x, center_y - 10.0 * s, row.width, 20.0 * s);
        let label = RectF::new(row.x, line.y, (track.x - row.x - 10.0 * s).max(1.0), line.height);
        let value = RectF::new(track.right(), line.y, (row.right() - track.right()).max(1.0), line.height);
        let caption = RectF::new(track.x, track.bottom() + 9.0 * s, track.width, 15.0 * s);
        Self { at, rect: row, track, label, value, caption }
    }

    /// How tall one is in a form, whose name is with the others' before the axis.
    pub(super) const IN_FORM: f32 = 42.0;

    /// The one of a form in `row`, which starts where the pop-ups do and ends where they end: the
    /// rail on the line of its name, the value at the end of it and the meanings of the ends under
    /// it. The knob at either end is within the row.
    pub(super) fn in_form(at: At, row: RectF, s: f32) -> Self {
        let value_width = (52.0 * s).min(row.width * 0.35).max(1.0);
        let knob = (KNOB_HALF * s).round();
        let thick = (RAIL_THICK * s).round().max(2.0);
        let center_y = (row.y + 12.0 * s).round();
        let track = RectF::new(row.x + knob, (center_y - thick * 0.5).round(), (row.width - value_width - knob * 2.0).max(1.0).round(), thick);
        let value = RectF::new(row.right() - value_width, center_y - 10.0 * s, value_width, 20.0 * s);
        let caption = RectF::new(row.x, track.bottom() + 9.0 * s, track.right() + knob - row.x, 15.0 * s);
        Self { at, rect: row, track, label: RectF::default(), value, caption }
    }

    /// The one that was laid out in `row`, with its name at `label`: nowhere when it is of a form.
    pub(super) fn again(at: At, row: RectF, label: RectF, s: f32) -> Self {
        if label.width > 0.0 { Self::new(at, row, s) } else { Self::in_form(at, row, s) }
    }

    pub(super) fn shift_y(&mut self, by: f32) {
        for rect in [&mut self.rect, &mut self.track, &mut self.label, &mut self.value, &mut self.caption] {
            rect.y += by;
        }
    }

    /// The fraction at `x` on the rail, as the pointer drags across it.
    pub(super) fn fraction_at(&self, x: f32) -> f32 {
        if self.track.width <= 0.0 {
            0.0
        } else {
            ((x - self.track.x) / self.track.width).clamp(0.0, 1.0)
        }
    }

    /// Whether a press at `x` takes the knob: the rail and 7 DIP on either side, as Settings does.
    pub(super) fn in_reach(&self, x: f32, s: f32) -> bool {
        x >= self.track.x - 7.0 * s && x <= self.track.right() + 7.0 * s
    }
}

/// How a slider row is drawn this frame.
pub(super) struct Look<'a> {
    pub palette: &'a ThemeTokens,
    pub glass: GlassProfile,
    pub s: f32,
    pub hovered: bool,
    pub focused: bool,
    pub dimmed: bool,
    pub morph: f32,
    pub stretch: f32,
    /// A hairline at the top, between two rows in the same card.
    pub divider: bool,
}

/// Draws a slider row exactly as Settings draws its glass parameters.
pub(super) fn draw(
    canvas: &mut Canvas<'_>,
    text: &mut TextEngine,
    place: &Place,
    fraction: f32,
    value: &str,
    t: &SonariStrings,
    look: &Look<'_>,
) {
    let (palette, s) = (look.palette, look.s);
    let fade = |color: u32| if look.dimmed { with_alpha(color, 0.45) } else { color };
    if look.divider {
        canvas.fill_rect(RectF::new(place.rect.x, place.rect.y, place.rect.width, s.round().max(1.0)), palette.separator);
    }
    if place.label.width > 0.0 {
        text.draw_text_in_rect(canvas, place.at.label(t), place.label, FontFace::Regular, (13.0 * s).round(), fade(palette.primary));
    }
    let (low, high) = place.at.captions(t);
    let caption_ink = fade(with_alpha(palette.secondary, 0.9));
    text.draw_text_in_rect(canvas, low, place.caption, FontFace::Regular, (11.0 * s).round(), caption_ink);
    text.draw_text_right(canvas, high, place.caption, FontFace::Regular, (11.0 * s).round(), caption_ink);
    draw_slider_track_and_knob(
        canvas,
        place.track,
        SliderLook {
            fraction: fraction.clamp(0.0, 1.0),
            morph: look.morph,
            stretch: look.stretch,
            hovered: !look.dimmed && look.hovered,
            focused: !look.dimmed && look.focused,
            dimmed: look.dimmed,
            ticks: TICKS,
        },
        look.glass,
        palette,
        s,
    );
    text.draw_text_right(canvas, value, place.value, FontFace::Regular, (12.5 * s).round(), fade(palette.secondary));
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::sonari::settings::{GLASS_BORDER_DEFAULT, GLASS_OPACITY_DEFAULT};

    #[test]
    fn the_glasses_ends_and_default_map_to_the_measured_values() {
        assert_eq!(At::Opacity.fraction(GLASS_OPACITY_DEFAULT, GLASS_BORDER_DEFAULT), 0.5);
        assert!((At::Border.fraction(GLASS_OPACITY_DEFAULT, GLASS_BORDER_DEFAULT) - (0.75 / 2.75)).abs() < 1e-6);
        for at in At::ALL {
            let (min, max) = match at {
                At::Opacity => (OPACITY_MIN, OPACITY_MAX),
                At::Border => (BORDER_MIN, BORDER_MAX),
            };
            let mut set = SonariSettings::default();
            at.set_in(&mut set, 0.0);
            assert_eq!(at.fraction_in(&set), 0.0);
            assert_eq!(match at {
                At::Opacity => set.glass_opacity,
                At::Border => set.glass_border,
            }, min);
            at.set_in(&mut set, 1.0);
            assert_eq!(at.fraction_in(&set), 1.0);
            assert_eq!(match at {
                At::Opacity => set.glass_opacity,
                At::Border => set.glass_border,
            }, max);
            at.set_in(&mut set, 1.5);
            assert_eq!(at.fraction_in(&set), 1.0, "past the end it stays put");
            at.set_in(&mut set, -0.5);
            assert_eq!(at.fraction_in(&set), 0.0, "before the start it stays put");
            at.set_in(&mut set, 0.5);
            assert_eq!(at.fraction_in(&set), 0.5);
            let value = at.value_in(&set);
            assert!(value.ends_with('%') || value.ends_with("pt"), "{value}");
        }
        assert_eq!(At::Opacity.value_text(0.5, 1.0), "50%");
        assert_eq!(At::Opacity.value_text(1.0, 1.0), "100%");
        assert_eq!(At::Border.value_text(0.5, 1.0), "1.0 pt");
        assert_eq!(At::Border.value_text(0.5, 2.26), "2.3 pt");
    }

    #[test]
    fn a_row_has_settings_geometry_at_every_scale() {
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            let row = RectF::new(20.0 * s, 40.0 * s, 500.0 * s, ROW_HEIGHT * s);
            let place = Place::new(At::Opacity, row, s);
            assert_eq!(place.rect, row);
            assert_eq!(place.track.x, (20.0 * s + 190.0 * s).round());
            let available = row.right() - place.track.x;
            let value_width = (60.0 * s).min(available * 0.35).max(1.0);
            assert_eq!(place.track.width, (available - value_width).max(1.0).round());
            assert_eq!(place.track.height, (RAIL_THICK * s).round().max(2.0));
            let center = (row.y + RAIL_DOWN * s).round();
            assert_eq!(place.track.y, (center - place.track.height * 0.5).round());
            assert_eq!(place.label.x, row.x);
            assert_eq!(place.label.width, place.track.x - row.x - 10.0 * s);
            assert_eq!(place.value.x, place.track.right());
            assert_eq!(place.caption.x, place.track.x);
            assert_eq!(place.caption.y, place.track.bottom() + 9.0 * s);
            assert!(place.in_reach(place.track.x - 7.0 * s, s));
            assert!(place.in_reach(place.track.right() + 7.0 * s, s));
            assert!(!place.in_reach(place.track.x - 8.0 * s, s));
            assert_eq!(place.fraction_at(place.track.x), 0.0);
            assert_eq!(place.fraction_at(place.track.right()), 1.0);
            assert_eq!(place.fraction_at(place.track.center_x()), 0.5);
            assert_eq!(place.fraction_at(place.track.x - 100.0), 0.0);
            assert_eq!(place.fraction_at(place.track.right() + 100.0), 1.0);
        }
    }

    #[test]
    fn one_of_a_form_keeps_to_the_controls_of_it() {
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            let row = RectF::new(300.0 * s, 40.0 * s, 340.0 * s, Place::IN_FORM * s);
            let place = Place::in_form(At::Border, row, s);
            assert!(place.track.x >= row.x && place.value.right() <= row.right() + 0.01);
            assert!(place.track.right() < place.value.x, "the value is after the rail");
            assert!((place.track.center_y() - (row.y + 12.0 * s)).abs() <= 1.0, "on the line of its name");
            assert!(place.caption.y > place.track.bottom() && place.caption.bottom() <= row.bottom(), "{:?} in {row:?}", place.caption);
            assert!(place.track.width > row.width * 0.6);
            assert_eq!(Place::again(At::Border, row, RectF::default(), s), place);
            let card = Place::new(At::Border, row, s);
            assert_eq!(Place::again(At::Border, row, card.label, s), card);
        }
    }

    #[test]
    fn a_row_moves_with_the_scroll() {
        let mut place = Place::new(At::Border, RectF::new(20.0, 40.0, 500.0, ROW_HEIGHT), 1.0);
        let before = place.track.y;
        place.shift_y(-12.0);
        assert_eq!(place.track.y, before - 12.0);
        assert_eq!(place.rect.y, 28.0);
        assert_eq!(place.caption.y, place.track.bottom() + 9.0);
    }

    #[test]
    fn a_narrow_row_stacks_its_label_and_value_over_the_full_rail() {
        for s in [1.0f32, 1.5, 2.0] {
            let row = RectF::new(40.0 * s, 20.0 * s, 316.0 * s, ROW_HEIGHT_STACKED * s);
            assert_eq!(Place::height_for(row.width, s), ROW_HEIGHT_STACKED);
            let place = Place::new(At::Opacity, row, s);
            assert_eq!(place.track.x, row.x);
            assert_eq!(place.track.width, row.width);
            assert!(place.label.right() <= place.value.x);
            assert!(place.label.width > row.width * 0.6, "the label takes the freed width");
            assert!(place.caption.right() <= row.right());
            assert!(place.value.x > place.track.x + place.track.width * 0.5);
            assert!(place.rect.height >= place.caption.bottom() - row.y);
        }
    }
}
