//! The bar over a page that is read out loud: a paragraph back, holding it, a paragraph on, how it is
//! read, and Done. It is Find on Page's, in the middle of the page's top.

use mako_ui::canvas::Canvas;
use mako_ui::color::with_alpha;
use mako_ui::geom::RectF;
use mako_ui::text::{FontFace, TextEngine};
use mako_ui::tokens::{ThemeTokens, Typography};
use shell_core::SonariStrings;
use shell_core::sonari::reader::LISTEN_SPEEDS;
use shell_ui::{GlassMenuIcon, WebIcon};

use super::marks;
use super::media_menu::speed;
use super::menus::{Action, Builder};
use super::voice::{Voice, tongue};

const HEIGHT: f32 = 40.0;
const MARGIN: f32 = 12.0;
/// One of the buttons with a drawing, and between the last and the words.
const BUTTON: f32 = 36.0;
const GAP: f32 = 2.0;
/// Inside a button, beside its word, and what is lit of one in its height.
const ROOM: f32 = 9.0;
const LIT: f32 = 24.0;
/// From the bar's end to what is lit of its last button.
const END: f32 = 8.0;
/// Room around the bar in its layer, for its shadow.
const SHADOW: f32 = 18.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Part {
    Back,
    Hold,
    Forward,
    /// The speed and the voice.
    Manner,
    Done,
}

impl Part {
    const ALL: [Self; 5] = [Self::Back, Self::Hold, Self::Forward, Self::Manner, Self::Done];
}

/// Where the bar's parts are: the layer over the page, and each part within it.
#[derive(Clone, Debug, Default)]
pub(super) struct Geom {
    /// The layer, in the window.
    pub layer: RectF,
    pub bar: RectF,
    parts: [RectF; 5],
}

impl Geom {
    pub(super) fn part_at(&self, x: f32, y: f32) -> Option<Part> {
        let (x, y) = (x - self.layer.x, y - self.layer.y);
        Part::ALL.into_iter().find(|&part| self.of(part).contains(x, y))
    }

    pub(super) fn contains(&self, x: f32, y: f32) -> bool {
        self.bar.contains(x - self.layer.x, y - self.layer.y)
    }

    fn of(&self, part: Part) -> RectF {
        self.parts[part as usize]
    }

    /// Where `part` is in the window.
    pub(super) fn in_window(&self, part: Part) -> RectF {
        let rect = self.of(part);
        RectF::new(self.layer.x + rect.x, self.layer.y + rect.y, rect.width, rect.height)
    }
}

pub(super) fn geometry(text: &mut TextEngine, t: &SonariStrings, page: RectF, s: f32) -> Geom {
    let size = (Typography::BODY * s).round();
    let round = |v: f32| (v * s).round();
    let (height, shadow, end) = (round(HEIGHT), round(SHADOW), round(END));
    // It keeps its size as the speed changes.
    let widest = LISTEN_SPEEDS.iter().map(|&rate| text.measure_width(&speed(rate, t.decimal_mark), FontFace::Regular, size)).fold(0.0, f32::max);
    let manner = widest.ceil() + round(ROOM * 2.0);
    let done = text.measure_width(t.find_done, FontFace::Semibold, size).ceil() + round(ROOM * 2.0);
    let width = end * 2.0 + round(BUTTON) * 3.0 + round(GAP) + manner + done;
    let layer = RectF::new((page.x + (page.width - width) * 0.5).round() - shadow, page.y + round(MARGIN) - shadow, width + shadow * 2.0, height + shadow * 2.0);
    let bar = RectF::new(shadow, shadow, width, height);
    let mut x = bar.x + end;
    let mut next = |wide: f32, before: f32| {
        x += before;
        let rect = RectF::new(x, bar.y, wide, height);
        x += wide;
        rect
    };
    let parts = [next(round(BUTTON), 0.0), next(round(BUTTON), 0.0), next(round(BUTTON), 0.0), next(manner, round(GAP)), next(done, 0.0)];
    Geom { layer, bar, parts }
}

/// A triangle that points to the right, or to the left, `size` tall and as wide as it is tall by
/// `wide`, its corners a little round.
fn triangle(canvas: &mut Canvas<'_>, (cx, cy): (f32, f32), size: f32, wide: f32, left: bool, argb: u32) {
    let (half, reach) = (size * 0.5, size * wide * 0.5);
    let way = if left { -1.0 } else { 1.0 };
    let points = [(cx - reach * way, cy - half), (cx + reach * way, cy), (cx - reach * way, cy + half)];
    marks::convex(canvas, &points, argb);
}

/// Draws the bar into a layer of `geom.layer`'s size.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    canvas: &mut Canvas<'_>,
    text: &mut TextEngine,
    t: &SonariStrings,
    (held, rate): (bool, u16),
    hover: Option<Part>,
    geom: &Geom,
    palette: &ThemeTokens,
    s: f32,
) {
    let size = (Typography::BODY * s).round();
    let ink = palette.primary;
    for part in Part::ALL {
        let rect = geom.of(part);
        if hover == Some(part) {
            let lit = (LIT * s).round();
            let pill = RectF::new(rect.x, (rect.y + (rect.height - lit) * 0.5).round(), rect.width, lit);
            canvas.fill_rounded_rect(pill, (7.0 * s).round(), with_alpha(ink, 0.10));
        }
        let middle = (rect.center_x(), rect.center_y());
        match part {
            Part::Back | Part::Forward => {
                let left = part == Part::Back;
                let way = if left { -1.0 } else { 1.0 };
                triangle(canvas, (middle.0 - 1.4 * way * s, middle.1), 11.0 * s, 0.86, left, ink);
                let bar = middle.0 + 5.0 * way * s;
                marks::stroke(canvas, (bar, middle.1 - 4.6 * s), (bar, middle.1 + 4.6 * s), 1.8 * s, ink);
            }
            Part::Hold if held => triangle(canvas, (middle.0 + 1.0 * s, middle.1), 14.0 * s, 0.86, false, ink),
            Part::Hold => {
                for side in [-1.0, 1.0] {
                    let x = middle.0 + 3.1 * side * s;
                    marks::stroke(canvas, (x, middle.1 - 5.0 * s), (x, middle.1 + 5.0 * s), 3.0 * s, ink);
                }
            }
            Part::Manner => {
                text.draw_text_centered(canvas, &speed(rate, t.decimal_mark), rect, FontFace::Regular, size, with_alpha(ink, 0.72));
            }
            Part::Done => {
                text.draw_text_centered(canvas, t.find_done, rect, FontFace::Semibold, size, ink);
            }
        }
    }
}

/// What the bar's drawings say to a mouse that rests on them.
pub(super) fn words(t: &SonariStrings, part: Part, held: bool) -> Option<&'static str> {
    Some(match part {
        Part::Back => t.listen_back,
        Part::Hold if held => t.media_play,
        Part::Hold => t.media_pause,
        Part::Forward => t.listen_forward,
        Part::Manner => t.listen_manner,
        Part::Done => return None,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ListenAct {
    Stop,
    Speed(u16),
    /// The voice for the language it speaks: that one's first part, and the voice's own name.
    Voice(String, String),
    /// Where Windows has more of them.
    MoreVoices,
}

/// The speeds, and the voices that speak what is being read: `all`, of which it is `now`.
pub(super) fn manner_menu(t: &SonariStrings, rate: u16, all: &[Voice], now: &str) -> Builder {
    let mut b = Builder::default();
    for step in LISTEN_SPEEDS {
        b.item_with(&speed(step, t.decimal_mark), GlassMenuIcon::None, None, Action::Listen(ListenAct::Speed(step)), step == rate, true);
    }
    b.separator().submenu(t.listen_voice, WebIcon::Sound, |b| {
        let speaks = all.iter().find(|voice| voice.id == now).map(|voice| tongue(&voice.lang).to_string()).unwrap_or_default();
        for voice in all.iter().filter(|voice| tongue(&voice.lang) == speaks) {
            // Two of the same name are of two countries.
            let twice = all.iter().filter(|other| other.name == voice.name).count() > 1;
            let name = if twice { format!("{} ({})", voice.name, voice.lang) } else { voice.name.clone() };
            let act = Action::Listen(ListenAct::Voice(speaks.clone(), voice.id.clone()));
            b.item_with(&name, GlassMenuIcon::None, None, act, voice.id == now, true);
        }
        b.separator().item(t.listen_more_voices, WebIcon::Open, None, Action::Listen(ListenAct::MoreVoices));
    });
    b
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
                for width in [1200.0, 420.0] {
                    let page = RectF::new(200.0 * s, 52.0 * s, width * s, 700.0 * s);
                    let geom = geometry(&mut text, t, page, s);
                    let left = geom.layer.x + geom.bar.x;
                    assert!(left >= page.x && left + geom.bar.width <= page.right(), "{lang:?} at {s}: out of a page {width} wide");
                    let mut end = geom.bar.x;
                    for part in Part::ALL {
                        let rect = geom.of(part);
                        assert!(rect.x >= end && rect.right() <= geom.bar.right(), "{lang:?} {part:?}");
                        end = rect.right();
                        let own = geom.in_window(part);
                        assert_eq!(geom.part_at(own.center_x(), own.center_y()), Some(part));
                        assert!(geom.contains(own.center_x(), own.center_y()));
                    }
                }
            }
        }
    }

    /// Pictures of it, being read and held, for the eye. Run by hand with `MAKO_SETTINGS_SNAPSHOT_DIR` set.
    #[test]
    #[ignore = "writes pictures"]
    fn sonari_listen_bar_snapshot() {
        let Some(dir) = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR").map(std::path::PathBuf::from) else {
            return;
        };
        std::fs::create_dir_all(&dir).unwrap();
        let mut text = TextEngine::from_system_fonts(&shell_ports::FontSourcePort::load_ui_fonts(&crate::finder_fonts::Win32FontSource));
        let states = [(false, 100, None), (true, 125, Some(Part::Hold)), (false, 50, Some(Part::Back)), (false, 200, Some(Part::Manner)), (true, 75, Some(Part::Done))];
        for (dark, s) in [(false, 1.0f32), (true, 1.0), (false, 1.5), (true, 1.5), (false, 2.0), (true, 2.0)] {
            let palette = super::super::glass_layer::inks(super::super::tokens(&shell_core::Appearance::default(), dark));
            let ground = if dark { super::super::material::GROUND } else { 0xFF_FFFFFF };
            let mut rows: Vec<u8> = Vec::new();
            let mut wide = 0;
            for (state, lang) in states.into_iter().zip([Language::PtBr, Language::EnUs, Language::DeDe, Language::FrFr, Language::ItIt]) {
                let t = sonari_strings_in(lang);
                let geom = geometry(&mut text, t, RectF::new(0.0, 0.0, 420.0 * s, 300.0 * s), s);
                let (w, h) = ((420.0 * s) as usize, geom.layer.height as usize);
                // A page with something in it, for the glass to have what to bend.
                let mut page = vec![ground; w * h];
                let mut canvas = Canvas::new(&mut page, w, h);
                for n in 0..5 {
                    let line = RectF::new(10.0 * s, (4.0 + 15.0 * n as f32) * s, 400.0 * s, 15.0 * s);
                    text.draw_text_in_rect(&mut canvas, &"The page behind goes on. ".repeat(4), line, FontFace::Regular, (12.0 * s).round(), 0xFF_80808A);
                }
                let (lw, lh) = (geom.layer.width as usize, geom.layer.height as usize);
                let mut own = vec![0u32; lw * lh];
                draw(&mut Canvas::new(&mut own, lw, lh), &mut text, t, (state.0, state.1), state.2, &geom, &palette, s);
                let place = RectF::new(geom.layer.x, 0.0, geom.layer.width, geom.layer.height);
                let on = super::super::glass_layer::set_in(&own, place, (w, h));
                let bar = RectF::new(place.x + geom.bar.x, geom.bar.y, geom.bar.width, geom.bar.height);
                let glass = super::super::glass::panel_glass(bar, RectF::new(0.0, 0.0, w as f32, h as f32), (geom.bar.height * 0.5).round());
                rows.extend(super::super::glass_layer::picture_over(&page, &on, (w, h), glass, dark, s));
                wide = w;
            }
            let name = format!("listen-{}-{}.png", if dark { "dark" } else { "light" }, (s * 100.0) as u32);
            std::fs::write(dir.join(name), crate::test_png::encode_png(wide as u32, (rows.len() / 3 / wide) as u32, &rows)).unwrap();
        }
    }

    #[test]
    fn its_menu_has_the_voices_of_the_language_alone() {
        let voice = |name: &str, lang: &str| Voice { id: format!("{name}-{lang}"), name: name.into(), lang: lang.into() };
        let all = [voice("Maria", "pt-BR"), voice("Zira", "en-US"), voice("Maria", "pt-PT")];
        let b = manner_menu(sonari_strings_in(Language::PtBr), 125, &all, "Maria-pt-BR");
        let acts: Vec<_> = b.actions.iter().map(|(_, act)| act.clone()).collect();
        let of = |id: &str| Action::Listen(ListenAct::Voice("pt".into(), id.into()));
        assert_eq!(acts[..7], LISTEN_SPEEDS.map(|step| Action::Listen(ListenAct::Speed(step))));
        assert_eq!(acts[7..], [of("Maria-pt-BR"), of("Maria-pt-PT"), Action::Listen(ListenAct::MoreVoices)]);
    }
}
