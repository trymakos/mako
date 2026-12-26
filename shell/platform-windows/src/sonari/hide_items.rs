//! The bar over a page while the person chooses what to hide in it: what to do or how many went,
//! Undo, Cancel and Done. It is Find on Page's, in the middle of the page's top.

use mako_ui::canvas::Canvas;
use mako_ui::color::with_alpha;
use mako_ui::geom::RectF;
use mako_ui::text::{FontFace, TextEngine};
use mako_ui::tokens::{ThemeTokens, Typography};
use shell_core::SonariStrings;
use shell_core::i18n::fill;
use shell_core::sonari::settings::HiddenItem;

use super::web::Chooser;

const HEIGHT: f32 = 40.0;
const MARGIN: f32 = 12.0;
const PAD: f32 = 16.0;
/// Inside a button, beside its word.
const ROOM: f32 = 9.0;
/// Between what is said and the buttons.
const GAP: f32 = 18.0;
/// Room around the bar in its layer, for its shadow.
const SHADOW: f32 = 18.0;

/// What is being chosen, and where.
pub(super) struct HideBar {
    pub tab: u64,
    /// The address it began at: the site what goes is kept for.
    pub url: String,
    pub chooser: Chooser,
    /// What went, the last one last.
    pub items: Vec<HiddenItem>,
    /// Something is going: the next waits.
    pub busy: bool,
    /// The pointer is in the page, and what it is over can go.
    pub inside: bool,
    pub over: bool,
    pub hover: Option<Part>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Undo,
    Cancel,
    Done,
}

/// How many went, in words.
pub(super) fn counted(t: &SonariStrings, count: usize) -> String {
    if count == 1 { t.hide_one.to_string() } else { fill(t.hide_many, &[&count]) }
}

/// Where the bar's parts are: the layer over the page, and each part within it.
#[derive(Clone, Debug, Default)]
pub(super) struct Geom {
    /// The layer, in the window.
    pub layer: RectF,
    pub bar: RectF,
    pub said: RectF,
    pub undo: RectF,
    pub cancel: RectF,
    pub done: RectF,
}

impl Geom {
    /// The part under `(x, y)` of the window.
    pub(super) fn part_at(&self, x: f32, y: f32) -> Option<Part> {
        let (x, y) = (x - self.layer.x, y - self.layer.y);
        let parts = [(self.undo, Part::Undo), (self.cancel, Part::Cancel), (self.done, Part::Done)];
        parts.into_iter().find(|(rect, _)| rect.contains(x, y)).map(|(_, part)| part)
    }

    /// Whether `(x, y)` of the window is on the bar.
    pub(super) fn contains(&self, x: f32, y: f32) -> bool {
        self.bar.contains(x - self.layer.x, y - self.layer.y)
    }
}

pub(super) fn geometry(text: &mut TextEngine, t: &SonariStrings, page: RectF, s: f32) -> Geom {
    let size = (Typography::BODY * s).round();
    let (height, pad, gap, shadow) = ((HEIGHT * s).round(), (PAD * s).round(), (GAP * s).round(), (SHADOW * s).round());
    let mut wide = |words: &str, face| text.measure_width(words, face, size).ceil();
    // It keeps its size as things go.
    let said = wide(t.hide_tip, FontFace::Regular).max(wide(&counted(t, 88), FontFace::Regular)) + 2.0;
    let mut button = |words: &str, face| wide(words, face) + (ROOM * 2.0 * s).round();
    let (undo, cancel, done) = (button(t.ctx_undo, FontFace::Regular), button(t.ask_cancel, FontFace::Regular), button(t.find_done, FontFace::Semibold));
    // The last word is as far from the bar's end as the first is from its start.
    let end = pad - (ROOM * s).round();
    let width = (pad + said + gap + undo + cancel + done + end).min(page.width - (MARGIN * 2.0 * s).round());
    let bar = RectF::new(shadow, shadow, width, height);
    let layer = RectF::new(
        (page.x + (page.width - width) * 0.5).round() - shadow,
        page.y + (MARGIN * s).round() - shadow,
        width + shadow * 2.0,
        height + shadow * 2.0,
    );
    let done = RectF::new(bar.right() - end - done, bar.y, done, height);
    let cancel = RectF::new(done.x - cancel, bar.y, cancel, height);
    let undo = RectF::new(cancel.x - undo, bar.y, undo, height);
    let said = RectF::new(bar.x + pad, bar.y, (undo.x - gap - bar.x - pad).max(0.0), height);
    Geom { layer, bar, said, undo, cancel, done }
}

/// Draws the bar, with `count` gone, into a layer of `geom.layer`'s size.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    canvas: &mut Canvas<'_>,
    text: &mut TextEngine,
    t: &SonariStrings,
    count: usize,
    hover: Option<Part>,
    geom: &Geom,
    palette: &ThemeTokens,
    s: f32,
) {
    let size = (Typography::BODY * s).round();
    let ink = palette.primary;
    let said = if count == 0 { t.hide_tip.to_string() } else { counted(t, count) };
    text.draw_text_in_rect(canvas, &said, geom.said, FontFace::Regular, size, with_alpha(ink, 0.72));
    for (rect, words, part, face) in [
        (geom.undo, t.ctx_undo, Part::Undo, FontFace::Regular),
        (geom.cancel, t.ask_cancel, Part::Cancel, FontFace::Regular),
        (geom.done, t.find_done, Part::Done, FontFace::Semibold),
    ] {
        let can = part != Part::Undo || count > 0;
        if can && hover == Some(part) {
            let pill = RectF::new(rect.x, rect.y + 8.0 * s, rect.width, rect.height - 16.0 * s);
            canvas.fill_rounded_rect(pill, (7.0 * s).round(), with_alpha(ink, 0.10));
        }
        text.draw_text_centered(canvas, words, rect, face, size, if can { ink } else { with_alpha(ink, 0.30) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::Language;
    use shell_core::i18n::sonari_strings_in;

    #[test]
    fn its_parts_are_beside_each_other_and_in_the_page_in_every_language() {
        let mut text = TextEngine::default();
        for lang in Language::ALL {
            let t = sonari_strings_in(lang);
            for s in [1.0, 1.25, 1.5, 2.0] {
                for width in [1200.0, 640.0, 420.0] {
                    let page = RectF::new(200.0 * s, 52.0 * s, width * s, 700.0 * s);
                    let geom = geometry(&mut text, t, page, s);
                    let left = geom.layer.x + geom.bar.x;
                    assert!(left >= page.x && left + geom.bar.width <= page.right(), "{lang:?} at {s}: out of a page {width} wide");
                    assert!(geom.said.width > 40.0 * s, "{lang:?} at {s}: no room to say anything in {width}");
                    assert!(geom.said.right() < geom.undo.x && geom.undo.right() <= geom.cancel.x && geom.cancel.right() <= geom.done.x);
                    assert!(geom.done.right() <= geom.bar.right());
                    for (rect, part) in [(geom.undo, Part::Undo), (geom.cancel, Part::Cancel), (geom.done, Part::Done)] {
                        let (x, y) = (geom.layer.x + rect.center_x(), geom.layer.y + rect.center_y());
                        assert_eq!(geom.part_at(x, y), Some(part));
                        assert!(geom.contains(x, y));
                    }
                }
                // With the room for it, all of what it says is there.
                let geom = geometry(&mut text, t, RectF::new(0.0, 0.0, 1200.0 * s, 700.0 * s), s);
                for said in [t.hide_tip.to_string(), counted(t, 1), counted(t, 12)] {
                    assert!(text.measure_width(&said, FontFace::Regular, (Typography::BODY * s).round()) <= geom.said.width, "{lang:?}: {said}");
                }
            }
        }
    }
}
