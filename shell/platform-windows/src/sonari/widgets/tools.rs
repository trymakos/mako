//! The widgets that work something out: a calculator, units and money told in others, and a QR code.
//! What each shows, where it is pressed and written on, and how it is drawn.

use std::rc::Rc;

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::with_alpha;
use mako_ui::cupertino as cup;
use mako_ui::geom::RectF;
use mako_ui::text::FontFace;
use mako_ui::tokens::Typography;
use mako_ui::widgets::text_field::{FieldStyle, TextField};
use shell_core::SonariStrings;
use shell_core::menu_bar::evaluate_calculator_expr;
use shell_core::sonari::start::qr::Code;
use shell_core::sonari::start::rates::{Rates, money};
use shell_core::sonari::start::units::{number, read_amount, told_in, unit_of};

use super::Part;
use super::draw::{Along, Ink, inset};
use super::writing::todo_style;
use crate::sonari::scene::Scene;

/// The calculator's keys, by rows, as they are read; what each writes is in [`press`].
pub(super) const KEYS: [&str; 20] =
    ["C", "(", ")", "\u{00F7}", "7", "8", "9", "\u{00D7}", "4", "5", "6", "\u{2212}", "1", "2", "3", "+", "0", ",", "%", "="];

#[derive(Clone, Debug, PartialEq)]
pub(in crate::sonari) enum ToolView {
    Sum { asked: String, came: String, hint: String, writing: Option<TextField> },
    Turned(TurnedView),
    Qr { code: Option<Rc<Code>>, text: String, hint: String, writing: Option<TextField> },
}

/// An amount told in another unit or money.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::sonari) struct TurnedView {
    pub amount: String,
    pub from: String,
    pub to: String,
    pub came: String,
    /// The same of round amounts, on one with room for them.
    pub table: Vec<(String, String)>,
    /// Whose the figures are and of when, or what is waited for.
    pub note: String,
    pub hint: String,
    pub writing: Option<TextField>,
}

/// The round amounts a large one tells.
const ROUND: [f64; 8] = [1.0, 5.0, 10.0, 20.0, 50.0, 100.0, 500.0, 1000.0];

/// What `asked` comes to, while it can be worked out.
pub(super) fn sum(asked: &str, mark: &str) -> String {
    let came = evaluate_calculator_expr(asked).unwrap_or_default();
    if mark == "," { came.replace('.', ",") } else { came }
}

/// `asked` with the `n`th key pressed after it.
pub(super) fn press(asked: &str, n: usize, mark: &str) -> String {
    match KEYS.get(n).copied().unwrap_or_default() {
        "C" => String::new(),
        "=" => match sum(asked, mark) {
            came if came.is_empty() => asked.to_string(),
            came => came,
        },
        "," => asked.to_string() + mark,
        "\u{2212}" => asked.to_string() + "-",
        key => asked.to_string() + key,
    }
}

pub(super) fn units_view(amount: &str, from: &str, to: &str, mark: &str, hint: String, writing: Option<TextField>) -> TurnedView {
    let units = unit_of(from).zip(unit_of(to));
    let told = |amount: f64| units.and_then(|(from, to)| told_in(amount, from, to)).map(|came| number(came, mark));
    TurnedView {
        amount: amount.to_string(),
        from: from.to_string(),
        to: to.to_string(),
        came: read_amount(amount).and_then(told).unwrap_or_default(),
        table: ROUND.iter().filter_map(|&n| Some((number(n, mark), told(n)?))).collect(),
        note: String::new(),
        hint,
        writing,
    }
}

/// `rates` is none while they are not known; `note` says why, or of when they are.
#[allow(clippy::too_many_arguments)]
pub(super) fn money_view(rates: Option<&Rates>, amount: &str, from: &str, to: &str, mark: &str, note: String, hint: String, writing: Option<TextField>) -> TurnedView {
    let rate = rates.and_then(|rates| rates.rate(from, to));
    TurnedView {
        amount: amount.to_string(),
        from: from.to_string(),
        to: to.to_string(),
        came: read_amount(amount).zip(rate).map(|(amount, rate)| money(amount * rate, mark)).unwrap_or_default(),
        table: rate.map(|rate| ROUND.iter().map(|&n| (number(n, mark), money(n * rate, mark))).collect()).unwrap_or_default(),
        note,
        hint,
        writing,
    }
}

/// How one of a tool's texts is written: where, and how large.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Line {
    pub rect: RectF,
    /// In DIPs.
    pub size: f32,
}

impl Line {
    pub fn style(&self, ink: &Ink) -> FieldStyle {
        FieldStyle { size_px: (self.size * ink.s).round(), ..todo_style(ink.accent(), ink.name(), ink.main(), ink.s) }
    }

    pub fn plain_style(&self, s: f32) -> FieldStyle {
        FieldStyle { size_px: (self.size * s).round(), ..todo_style(0, 0, 0, s) }
    }
}

/// Where everything of a converter at `rect` goes: the two sides, each with its amount and its unit's
/// button, the button that turns them round, and the table where there is room for one.
pub(super) struct TurnedGeom {
    pub amount: Line,
    pub came: Line,
    pub from: RectF,
    pub to: RectF,
    pub turn: RectF,
    pub table: RectF,
    pub note: RectF,
}

pub(super) fn turned_geom(rect: RectF, noted: bool, s: f32) -> TurnedGeom {
    let inside = inset(rect, (16.0 * s).round());
    let foot = if noted { 17.0 * s } else { 0.0 };
    let note = RectF::new(inside.x, inside.bottom() - foot, inside.width, foot);
    let (chip, turn) = ((26.0 * s).round(), (26.0 * s).round());
    if rect.width > rect.height * 1.5 && inside.width > 260.0 * s {
        // Side by side, the button that turns them between.
        let large = inside.height > 230.0 * s;
        let k = if large { 1.4 } else { (inside.height / (132.0 * s)).clamp(1.0, 1.4) };
        let half = (inside.width - turn - 28.0 * s) * 0.5;
        let tall = (44.0 * k * s).round();
        let top = if large { inside.y } else { inside.y + ((inside.height - foot - tall - chip - 8.0 * s) * 0.5).max(0.0) };
        let side = |x: f32| (RectF::new(x, top + chip + 8.0 * s, half, tall), RectF::new(x, top, half.min(96.0 * s), chip));
        let (amount, from) = side(inside.x);
        let (came, to) = side(inside.right() - half);
        let turn = RectF::new((inside.center_x() - turn * 0.5).round(), (amount.center_y() - turn * 0.5).round(), turn, turn);
        // What round amounts come to, under them.
        let under = amount.bottom() + 14.0 * s;
        let table = if large { RectF::new(inside.x, under, inside.width, inside.bottom() - foot - 4.0 * s - under) } else { RectF::default() };
        return TurnedGeom { amount: Line { rect: amount, size: 28.0 * k }, came: Line { rect: came, size: 28.0 * k }, from, to, turn, table, note };
    }
    // One over the other.
    let large = inside.height > 230.0 * s;
    let head = if large { 132.0 * s } else { inside.height - foot - if noted { 4.0 * s } else { 0.0 } };
    let line = head * 0.5;
    let wide = (72.0 * s).min(inside.width * 0.42);
    let side = |y: f32| (RectF::new(inside.x, y, inside.width - wide - 8.0 * s, line), RectF::new(inside.right() - wide, (y + (line - chip) * 0.5).round(), wide, chip));
    let (amount, from) = side(inside.y);
    let (came, to) = side(inside.y + line);
    let size = if large { 32.0 } else { (line / s * 0.5).clamp(16.0, 24.0) };
    // Between the two buttons, where they leave room for it.
    let turn = if line - chip >= turn { RectF::new((from.center_x() - turn * 0.5).round(), (inside.y + line - turn * 0.5).round(), turn, turn) } else { RectF::default() };
    let table = if large { RectF::new(inside.x, inside.y + head + 10.0 * s, inside.width, inside.height - foot - head - 14.0 * s) } else { RectF::default() };
    TurnedGeom { amount: Line { rect: amount, size }, came: Line { rect: came, size }, from, to, turn, table, note }
}

/// The keys of a calculator at `rect`; none on one too small for them.
pub(super) fn keys(rect: RectF, s: f32) -> Vec<RectF> {
    if rect.height < 240.0 * s || rect.width < 150.0 * s {
        return Vec::new();
    }
    let inside = inset(rect, (12.0 * s).round());
    let head = (inside.height * 0.24).clamp(66.0 * s, 110.0 * s);
    let gap = 6.0 * s;
    let (wide, tall) = ((inside.width - gap * 3.0) / 4.0, (inside.height - head - gap * 4.0) / 5.0);
    (0..KEYS.len())
        .map(|n| RectF::new((inside.x + (wide + gap) * (n % 4) as f32).round(), (inside.y + head + (tall + gap) * (n / 4) as f32).round(), wide.floor(), tall.floor()))
        .collect()
}

/// Where what is asked of a calculator is written, and what it came to.
fn sum_lines(rect: RectF, s: f32) -> (Line, Line) {
    let inside = inset(rect, (16.0 * s).round());
    let tall = keys(rect, s).first().map_or(inside.height, |key| key.y - 6.0 * s - inside.y);
    let k = (tall / (132.0 * s)).clamp(0.62, 1.5);
    let first = (tall * 0.42).round();
    (
        Line { rect: RectF::new(inside.x, inside.y, inside.width, first), size: 18.0 * k.max(0.9) },
        Line { rect: RectF::new(inside.x, inside.y + first, inside.width, tall - first), size: 40.0 * k },
    )
}

/// Where the code of a widget at `rect` goes, and the line it is written on: beside it, under it, or
/// over its foot while it is written on one that is too small for both.
fn code_room(rect: RectF, writing: bool, s: f32) -> (RectF, Line) {
    let pad = (12.0 * s).round();
    let inside = inset(rect, pad);
    let line = 28.0 * s;
    if rect.width > rect.height * 1.4 {
        let side = inside.height.min(inside.width * 0.6).floor();
        let x = inside.x + side + 14.0 * s;
        let wide = inside.right() - x;
        return (RectF::new(inside.x, (inside.center_y() - side * 0.5).round(), side, side), Line { rect: RectF::new(x, inside.center_y() - line * 0.5, wide, line), size: 14.0 });
    }
    let under = writing || rect.height > 210.0 * s;
    let side = (inside.height - if under { line + 6.0 * s } else { 0.0 }).min(inside.width).floor();
    let code = RectF::new((inside.center_x() - side * 0.5).round(), inside.y, side, side);
    (code, Line { rect: RectF::new(inside.x, inside.bottom() - line, inside.width, line), size: 14.0 })
}

/// The line of `view`, at `rect`, that the user writes.
pub(super) fn written(view: &ToolView, rect: RectF, s: f32) -> Line {
    match view {
        ToolView::Sum { .. } => sum_lines(rect, s).0,
        ToolView::Turned(turned) => turned_geom(rect, !turned.note.is_empty(), s).amount,
        ToolView::Qr { writing, .. } => code_room(rect, writing.is_some(), s).1,
    }
}

/// What is pressed on `view` at `rect`. One that is only read, as in a private window, is not written.
pub(super) fn spots(view: &ToolView, rect: RectF, s: f32) -> Vec<(Part, RectF)> {
    let mut all = Vec::new();
    match view {
        ToolView::Sum { .. } => {
            let (asked, came) = sum_lines(rect, s);
            all.push((Part::Write, RectF::new(asked.rect.x, asked.rect.y, asked.rect.width, came.rect.bottom() - asked.rect.y)));
            all.extend(keys(rect, s).into_iter().enumerate().map(|(n, key)| (Part::Key(n), key)));
        }
        ToolView::Turned(turned) => {
            let geom = turned_geom(rect, !turned.note.is_empty(), s);
            all.push((Part::Write, geom.amount.rect));
            all.extend([(Part::Previous, geom.from), (Part::Next, geom.to)]);
            if geom.turn.width > 0.0 {
                all.push((Part::Play, geom.turn));
            }
        }
        ToolView::Qr { .. } => all.push((Part::Write, rect)),
    }
    all
}

impl Scene {
    /// A line that is written, or what it has; or what to do for some.
    #[allow(clippy::too_many_arguments)]
    fn written_line(&mut self, canvas: &mut Canvas<'_>, line: Line, text: &str, hint: &str, writing: Option<&TextField>, along: Along, ink: &Ink) {
        let s = ink.s;
        if let Some(field) = writing {
            let mut canvas = canvas.with_clip(ClipRect::from_rect_f(line.rect));
            field.draw(&mut self.text, &mut canvas, line.rect, &line.style(ink), true, "");
            return;
        }
        // Where a field has its words.
        let words = RectF::new(line.rect.x + 4.0, line.rect.y, line.rect.width - 8.0, line.rect.height);
        let (text, face, argb, size) = if text.is_empty() { (hint, FontFace::Regular, ink.soft(), line.size.min(15.0)) } else { (text, FontFace::Regular, ink.main(), line.size) };
        let fits = self.text.measure_width(text, face, (size * s).round()).ceil();
        // The end of a long one is what was last written.
        let size = if fits > words.width { (size * (words.width / fits)).max(size * 0.6) } else { size };
        self.say(canvas, ink, text, words, along, face, size, argb);
    }

    pub(super) fn draw_tool(&mut self, canvas: &mut Canvas<'_>, rect: RectF, view: &ToolView, over: Option<Part>, ink: &Ink, t: &SonariStrings) {
        match view {
            ToolView::Sum { asked, came, hint, writing } => self.draw_sum(canvas, rect, (asked, came, hint), writing.as_ref(), over, ink, t),
            ToolView::Turned(turned) => self.draw_turned(canvas, rect, turned, over, ink),
            ToolView::Qr { code, text, hint, writing } => self.draw_qr(canvas, rect, code.as_deref(), (text, hint), writing.as_ref(), over, ink),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_sum(&mut self, canvas: &mut Canvas<'_>, rect: RectF, (asked, came, hint): (&str, &str, &str), writing: Option<&TextField>, over: Option<Part>, ink: &Ink, t: &SonariStrings) {
        let (first, second) = sum_lines(rect, ink.s);
        self.written_line(canvas, first, asked, hint, writing, Along::Left, ink);
        if !came.is_empty() {
            let words = RectF::new(second.rect.x + 4.0, second.rect.y, second.rect.width - 8.0, second.rect.height);
            self.digits(canvas, ink, came, words, Along::Right, FontFace::Semibold, second.size, ink.main());
        }
        for (n, key) in keys(rect, ink.s).into_iter().enumerate() {
            let word = KEYS[n];
            let (strong, side) = (word == "=", n % 4 == 3 || n < 3);
            let lit = over == Some(Part::Key(n));
            let (face, argb) = if strong {
                (with_alpha(ink.accent(), if lit { 1.0 } else { 0.88 }), 0xFF_FFFFFF)
            } else {
                (with_alpha(ink.main(), if side { 0.17 } else { 0.09 } + if lit { 0.09 } else { 0.0 }), ink.main())
            };
            canvas.fill_rounded_rect(key, (key.height * 0.5).min(12.0 * ink.s).round(), face);
            let word = if word == "," { t.decimal_mark } else { word };
            self.say(canvas, &Ink { bare: false, ..*ink }, word, key, Along::Middle, FontFace::Semibold, (key.height / ink.s * 0.5).clamp(12.0, 20.0), argb);
        }
    }

    /// A unit's or a money's button: its sign, and that there are others.
    fn draw_sign(&mut self, canvas: &mut Canvas<'_>, rect: RectF, sign: &str, over: bool, ink: &Ink) {
        let s = ink.s;
        canvas.fill_rounded_rect(rect, (rect.height * 0.5).round(), with_alpha(ink.main(), if over { 0.20 } else { 0.11 }));
        let words = RectF::new(rect.x + 10.0 * s, rect.y, rect.width - 28.0 * s, rect.height);
        let flat = Ink { bare: false, ..*ink };
        self.say_whole(canvas, &flat, sign, words, Along::Left, FontFace::Semibold, Typography::BODY, ink.main());
        self.mark(canvas, &flat, cup::CHEVRON_DOWN, 9.0, (rect.right() - 13.0 * s, rect.center_y()), ink.soft());
    }

    fn draw_turned(&mut self, canvas: &mut Canvas<'_>, rect: RectF, view: &TurnedView, over: Option<Part>, ink: &Ink) {
        let s = ink.s;
        let geom = turned_geom(rect, !view.note.is_empty(), s);
        self.written_line(canvas, geom.amount, &view.amount, &view.hint, view.writing.as_ref(), Along::Left, ink);
        let came = RectF::new(geom.came.rect.x + 4.0, geom.came.rect.y, geom.came.rect.width - 8.0, geom.came.rect.height);
        let told = if view.came.is_empty() { "\u{2014}" } else { &view.came };
        self.digits(canvas, ink, told, came, Along::Left, FontFace::Semibold, geom.came.size, if view.came.is_empty() { ink.soft() } else { ink.main() });
        for (at, sign, part) in [(geom.from, &view.from, Part::Previous), (geom.to, &view.to, Part::Next)] {
            self.draw_sign(canvas, at, sign, over == Some(part), ink);
        }
        if geom.turn.width > 0.0 {
            let at = geom.turn;
            if geom.amount.rect.bottom() <= geom.came.rect.y {
                canvas.fill_rect(RectF::new(geom.came.rect.x, at.center_y().round(), geom.came.rect.width, s.max(1.0).round()), with_alpha(ink.main(), 0.13));
            }
            canvas.fill_circle(at.center_x(), at.center_y(), at.width * 0.5, with_alpha(ink.main(), if over == Some(Part::Play) { 0.22 } else { 0.12 }));
            self.mark(canvas, &Ink { bare: false, ..*ink }, cup::ARROW_RIGHT_ARROW_LEFT, 13.0, (at.center_x(), at.center_y()), ink.main());
        }
        if geom.table.height > 0.0 && !view.table.is_empty() {
            let columns = if geom.table.width > 460.0 * s { 2 } else { 1 };
            let shown = view.table.len().min(((geom.table.height / (22.0 * s)) as usize).max(1) * columns);
            let down = shown.div_ceil(columns);
            let (tall, wide) = ((geom.table.height / down as f32).min(34.0 * s), (geom.table.width - 24.0 * s * (columns - 1) as f32) / columns as f32);
            for (n, (amount, came)) in view.table.iter().take(shown).enumerate() {
                let row = RectF::new(geom.table.x + (wide + 24.0 * s) * (n / down) as f32, geom.table.y + tall * (n % down) as f32, wide, tall);
                if n % down > 0 {
                    canvas.fill_rect(RectF::new(row.x, row.y.round(), row.width, s.max(1.0).round()), with_alpha(ink.main(), 0.09));
                }
                self.say(canvas, ink, &format!("{amount} {}", view.from), RectF { width: row.width * 0.5, ..row }, Along::Left, FontFace::Regular, Typography::BODY, ink.soft());
                self.say(canvas, ink, &format!("{came} {}", view.to), RectF::new(row.x + row.width * 0.4, row.y, row.width * 0.6, row.height), Along::Right, FontFace::Semibold, Typography::BODY, ink.main());
            }
        }
        self.say_whole(canvas, ink, &view.note, geom.note, Along::Left, FontFace::Regular, Typography::CAPTION, ink.soft());
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_qr(&mut self, canvas: &mut Canvas<'_>, rect: RectF, code: Option<&Code>, (text, hint): (&str, &str), writing: Option<&TextField>, over: Option<Part>, ink: &Ink) {
        let s = ink.s;
        let (plate, line) = code_room(rect, writing.is_some(), s);
        let radius = ink.px(10.0);
        match code {
            Some(code) => {
                // Dark on light whatever the theme, as every reader has it; four squares of quiet round it.
                let each = (plate.width / (code.side + 8) as f32).floor().max(1.0);
                let side = each * code.side as f32;
                canvas.fill_rounded_rect(plate, radius, 0xFF_FFFFFF);
                let (left, top) = ((plate.center_x() - side * 0.5).round(), (plate.center_y() - side * 0.5).round());
                for y in 0..code.side {
                    // Each run of dark squares in one go.
                    let mut x = 0;
                    while x < code.side {
                        let run = (x..code.side).take_while(|&x| code.is_dark(x, y)).count();
                        if run > 0 {
                            canvas.fill_rect(RectF::new(left + each * x as f32, top + each * y as f32, each * run as f32, each), 0xFF_101114);
                        }
                        x += run.max(1);
                    }
                }
            }
            None => {
                canvas.fill_rounded_rect(plate, radius, with_alpha(ink.main(), if over == Some(Part::Write) { 0.12 } else { 0.07 }));
                self.mark(canvas, &Ink { bare: false, ..*ink }, cup::VIEWFINDER, plate.width / s * 0.34, (plate.center_x(), plate.center_y() - if line.rect.y > plate.bottom() || line.rect.x > plate.right() { 0.0 } else { 10.0 * s }), ink.soft());
            }
        }
        let small = rect.width <= rect.height * 1.4 && rect.height <= 210.0 * s;
        if small && writing.is_none() {
            if code.is_none() {
                let words = RectF::new(plate.x + 6.0 * s, plate.bottom() - 40.0 * s, plate.width - 12.0 * s, 34.0 * s);
                self.text.draw_text_two_lines_centered(canvas, hint, words, FontFace::Regular, ink.px(Typography::CAPTION), ink.soft(), None);
            }
            return;
        }
        // Beside the code, or in the middle under it.
        let along = if line.rect.y >= plate.bottom() { Along::Middle } else { Along::Left };
        self.written_line(canvas, line, text, hint, writing, along, ink);
    }
}

#[cfg(test)]
mod tests {
    use shell_core::sonari::start::Kind;

    use super::*;

    #[test]
    fn the_keys_write_what_is_worked_out() {
        let after = |keys: &[&str], mark: &str| keys.iter().fold(String::new(), |asked, key| press(&asked, KEYS.iter().position(|k| k == key).unwrap(), mark));
        assert_eq!(after(&["1", "2", "\u{00D7}", "4"], ","), "12\u{00D7}4");
        assert_eq!(after(&["1", "2", "\u{00D7}", "4", "="], ","), "48");
        assert_eq!(after(&["5", "\u{00F7}", "2", "="], ","), "2,5");
        assert_eq!(after(&["1", ",", "5", "+", "1", "="], "."), "2.5");
        assert_eq!(after(&["7", "\u{2212}", "9", "="], ","), "-2");
        assert_eq!(after(&["7", "+"], ","), "7+", "nothing to work out yet");
        assert_eq!(after(&["7", "+", "="], ","), "7+");
        assert_eq!(after(&["7", "C"], ","), "");
    }

    #[test]
    fn an_amount_is_told_in_the_other_unit() {
        let view = units_view("2,5", "km", "m", ",", String::new(), None);
        assert_eq!((view.came.as_str(), &view.table[0]), ("2.500", &("1".to_string(), "1.000".to_string())));
        assert_eq!(units_view("x", "km", "m", ",", String::new(), None).came, "");
        assert!(units_view("1", "km", "kg", ",", String::new(), None).table.is_empty());
    }

    /// What is pressed is inside the widget, and no two are at the same spot, at each size.
    #[test]
    fn each_button_has_a_place_of_its_own() {
        let turned = |note: &str| ToolView::Turned(TurnedView { note: note.into(), ..TurnedView::default() });
        let sum = ToolView::Sum { asked: String::new(), came: String::new(), hint: String::new(), writing: None };
        for s in [1.0, 1.5, 2.0] {
            for (view, kind) in [(turned(""), Kind::Convert), (turned("x"), Kind::Currency), (sum.clone(), Kind::Calculator)] {
                let (wide, high) = kind.least();
                for (w, h) in [(164.0, 164.0), (344.0, 164.0), (344.0, 344.0), (704.0, 344.0), (wide as f32, high as f32)] {
                    let rect = RectF::new(10.0, 20.0, w * s, h * s);
                    let all = spots(&view, rect, s);
                    for (n, (part, a)) in all.iter().enumerate() {
                        assert!(a.x >= rect.x && a.y >= rect.y && a.right() <= rect.right() + 0.5 && a.bottom() <= rect.bottom() + 0.5, "{part:?} of {w}x{h}: {a:?}");
                        for (other, b) in &all[n + 1..] {
                            let over = a.x + 1.0 < b.right() && b.x + 1.0 < a.right() && a.y + 1.0 < b.bottom() && b.y + 1.0 < a.bottom();
                            assert!(!over, "{part:?} and {other:?} of {w}x{h} at {s}: {a:?} {b:?}");
                        }
                    }
                }
            }
        }
    }
}
