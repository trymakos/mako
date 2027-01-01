//! The Privacy Report as a widget on a panel: what was kept from following the user, and the rest of the
//! report's figures where there is room for them. Without a panel it is Safari's section
//! ([`super::sections`]).

use mako_ui::canvas::Canvas;
use mako_ui::geom::RectF;
use mako_ui::text::FontFace;
use shell_core::SonariStrings;

use super::draw::{Along, Ink};
use super::sections::Report;
use crate::sonari::dialog::wrap;
use crate::sonari::marks;
use crate::sonari::scene::Scene;

/// From the panel's edges to what is on it, in DIPs.
const IN: f32 = 16.0;
/// The shield, and between it and its name.
const SHIELD: (f32, f32) = (23.0, 28.0);
const APART: f32 = 10.0;
/// As wide as this it tells more than one figure, and as tall all of them one under the other.
const WIDE: f32 = 300.0;
const TALL: f32 = 250.0;
/// The lines of what a figure counts.
const SMALL: f32 = 14.0;

impl Scene {
    pub(super) fn draw_privacy(&mut self, canvas: &mut Canvas<'_>, rect: RectF, title: bool, report: &Report, ink: &Ink, t: &SonariStrings) {
        let s = ink.s;
        let (wide, tall) = (rect.width >= WIDE * s, rect.height >= TALL * s);
        let inside = RectF::new(rect.x + IN * s, rect.y + IN * s, rect.width - IN * s * 2.0, rect.height - IN * s * 2.0);
        let shield = RectF::new(inside.x, inside.y, SHIELD.0 * s, SHIELD.1 * s);
        marks::bright_shield(canvas, shield, 2.2 * s);
        if title && rect.width >= 220.0 * s {
            let x = shield.right() + APART * s;
            self.say_whole(canvas, ink, t.privacy_report, RectF::new(x, shield.y, inside.right() - x, shield.height), Along::Left, FontFace::Semibold, 15.0, ink.main());
        }
        let under = shield.bottom() + 10.0 * s;
        let room = RectF::new(inside.x, under, inside.width, (inside.bottom() - under).max(0.0));
        let Some(figures) = &report.figures else {
            // Nothing was met yet: what it does, in words.
            let lines = ((room.height / (17.0 * s)) as usize).clamp(1, 6);
            let text = &mut self.text;
            let told = wrap(report.told, room.width, lines, &mut |words| text.measure_width(words, FontFace::Regular, ink.px(13.0)));
            for (n, words) in told.iter().enumerate() {
                self.say(canvas, ink, words, RectF::new(room.x, room.y + 17.0 * s * n as f32, room.width + 2.0, 17.0 * s), Along::Left, FontFace::Regular, 13.0, ink.soft());
            }
            return;
        };
        let [first, second, most] = figures;
        if tall {
            let each = room.height / 3.0;
            for (n, figure) in figures.iter().enumerate() {
                let at = RectF::new(room.x, room.y + each * n as f32, room.width, each - 8.0 * s);
                self.draw_figure(canvas, at, figure, if n == 0 { 34.0 } else { 21.0 }, ink);
            }
        } else if wide {
            let half = (room.width - IN * s) * 0.5;
            self.draw_figure(canvas, RectF { width: half, ..room }, first, 34.0, ink);
            // The other two beside it, one under the other.
            let (x, each) = (room.x + half + IN * s, room.height * 0.5);
            for (n, figure) in [second, most].into_iter().enumerate() {
                self.draw_figure(canvas, RectF::new(x, room.y + each * n as f32, half, each - 4.0 * s), figure, 13.0, ink);
            }
        } else {
            self.draw_figure(canvas, room, first, 34.0, ink);
        }
    }

    /// A figure, up to `size` DIPs large, by the foot of `rect`, and what it counts under it.
    fn draw_figure(&mut self, canvas: &mut Canvas<'_>, rect: RectF, (label, figure): &(&'static str, String), size: f32, ink: &Ink) {
        let s = ink.s;
        let line = SMALL * s;
        let tall = size * 1.15 * s;
        let lines = (((rect.height - tall) / line) as usize).clamp(1, 3);
        let text = &mut self.text;
        let label = wrap(label, rect.width, lines, &mut |words| text.measure_width(words, FontFace::Regular, ink.px(11.0)));
        let top = rect.bottom() - line * label.len() as f32;
        // One that is words may take two lines, where there is room for them.
        let small = (size * 0.8).max(11.0);
        let each = (small * 1.25 * s).round();
        let long = self.text.measure_width(figure, FontFace::Semibold, ink.px(small)) > rect.width;
        if long && top - each * 2.0 >= rect.y - 1.0 {
            let at = RectF::new(rect.x, top - each * 2.0, rect.width, each);
            self.say_in_two(canvas, ink, figure, at, Along::Left, FontFace::Semibold, small, ink.main());
        } else {
            self.say_whole(canvas, ink, figure, RectF::new(rect.x, top - tall, rect.width, tall), Along::Left, FontFace::Semibold, size, ink.main());
        }
        for (n, words) in label.iter().enumerate() {
            self.say(canvas, ink, words, RectF::new(rect.x, top + line * n as f32, rect.width + 2.0, line), Along::Left, FontFace::Regular, 11.0, ink.soft());
        }
    }
}
