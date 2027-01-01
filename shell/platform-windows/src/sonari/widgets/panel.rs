//! The panel the Start Page is arranged from, and the bar over the page: what is on them, where
//! each part goes and what is under the pointer. Nothing here draws or knows of a window.

use mako_ui::geom::RectF;
use mako_ui::widgets::slider::SliderMotion;
use mako_ui::widgets::switch::SwitchMotion;
use mako_ui::widgets::text_field::TextField;
use shell_core::sonari::start::layout::Align;
use shell_core::sonari::start::presets::Preset;
use shell_core::sonari::start::templates::Template;
use shell_core::sonari::start::{Kind, Size, WidgetId};

use super::gallery;

/// What the panel shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::sonari) enum Tab {
    /// The gallery.
    #[default]
    Widgets,
    /// What is chosen on the page.
    Selected,
    Page,
}

/// A part of the panel that is folded until it is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::sonari) enum Section {
    /// All a look is made of, under those that are ready made.
    Fine(Whose),
    Ready,
    Layout,
    Pages,
    Window,
    File,
}

/// Whose looks a control sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::sonari) enum Whose {
    /// The widgets chosen.
    Widgets,
    /// What a widget that says nothing follows.
    Page,
}

/// What a control of the panel sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::sonari) enum Field {
    Search,
    Group,
    /// How large the gallery's widgets are: each as suits it, or all the same.
    CardSize,
    Size,
    Material(Whose),
    Depth(Whose),
    Corner(Whose),
    Tint(Whose),
    Accent(Whose),
    Title,
    Locked,
    Grows,
    Face,
    Seconds,
    /// A city to look for, of a world clock's or the weather's.
    City,
    Name,
    Day,
    Minutes,
    Every,
    Folder,
    Address,
    Unit,
    /// Of a focus timer: how long its rest is, in minutes.
    Rest,
    /// Of a converter: what is measured, and the units or the moneys told.
    Measure,
    From,
    To,
    /// What a QR code says.
    Words,
    /// Of what it shows: the words over it, its icons and their names, and how many.
    Heading,
    Icons,
    Listed,
    Names,
    Most,
    /// Of a clock and of a calendar.
    Hours,
    Weekday,
    /// Of a note, of what there is to do, and of photos.
    Letters,
    Middle,
    Undone,
    Whole,
    Shuffled,
    PageName,
    Background,
    Blur,
    Dim,
    Top,
    Foot,
    Grid,
    Margin,
    /// Sonari's own, here too: whose the window's buttons are, and where downloads go.
    WindowButtons,
    Downloads,
}

/// Something done to the page or to what is chosen on it, from a key, the bar, the panel or a menu.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::sonari) enum Command {
    /// Arranges the page, the panel showing this.
    Show(Tab),
    /// Arranges it, this one chosen.
    Edit(WidgetId),
    /// Does this to that widget, arranging the page or not.
    With(WidgetId, Box<Command>),
    /// Changes what that widget has on it, the page not being arranged for it.
    On(WidgetId, Box<Command>),
    Done,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Duplicate,
    Remove,
    SelectAll,
    Size(Size),
    SameSize,
    Align(Align),
    /// The same room between them, across or down.
    Distribute(bool),
    Tidy,
    Lock(bool),
    Title(bool),
    /// Follows the page's looks again.
    PlainLook,
    /// Gives them, or the page, looks that are ready made.
    Dress(Whose, Preset),
    /// Gives every page the looks of the one in front.
    LookEverywhere,
    MoveToPage(usize),
    /// Opens or folds a part of the panel.
    Fold(Section),
    /// Leaves the page arranged as it is, and writes on the widget chosen.
    Write,
    /// A choice from the menu of a control.
    Pick(Field, usize),
    Folder(u64),
    /// The unit or the money an amount is told in, by its sign: the first, or the other.
    Told(bool, &'static str),
    AddCity(usize),
    RemoveCity(usize),
    FindCity,
    /// Takes away the lines that are done.
    ClearDone,
    ChoosePhoto,
    ChoosePictures,
    GoTo(usize),
    NewPage,
    DuplicatePage,
    RemovePage,
    /// Before the page before it, or after the next.
    MovePage(bool),
    Template(Template),
    Reset,
    Export,
    Import,
}

/// A small drawing in place of words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::sonari) enum Sign {
    Align(Align),
    Distribute(bool),
}

/// What a card has a picture of, as it would be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::sonari) enum Shown {
    Widget(Kind, Size),
    Look(Whose, Preset),
    Page(Template),
}

/// Something ready made, chosen by its picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::sonari) struct Card {
    pub shown: Shown,
    pub name: &'static str,
    /// The page has the only one it can have.
    pub there: bool,
    /// It is the one there is now.
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::sonari) struct Push {
    pub label: String,
    pub command: Command,
    pub enabled: bool,
    pub strong: bool,
}

/// A row of the panel.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::sonari) enum Row {
    Heading(String),
    /// The name of a part that opens, over what is in it.
    Fold { section: Section, name: String, open: bool },
    /// Words, already in lines.
    Words(Vec<String>),
    Search,
    Segments { field: Field, name: String, names: Vec<String>, at: Option<usize> },
    Slider { field: Field, name: String, value: String, at: usize, steps: usize },
    Switch { field: Field, name: String, on: bool },
    /// Colours: none first, then [`COLORS`], then one of the user's own, written.
    Colors { field: Field, name: String, value: Option<u32> },
    Text { field: Field, name: String, value: String, hint: String, wrong: bool },
    /// Opens a menu.
    Choice { field: Field, name: String, value: String },
    Buttons(Vec<Push>),
    Signs(Vec<(Sign, bool)>),
    /// A line that is pressed, with a cross to take it away; ticked when it is the one.
    Line { name: String, detail: String, command: Option<Command>, remove: Option<Command>, on: bool },
    Cards(Vec<Card>),
    /// One of the gallery's groups, down its side.
    Group { glyph: char, name: String, command: Command, on: bool },
}

/// The colours offered.
pub(in crate::sonari) const COLORS: [u32; 8] = [0xFF453A, 0xFF9F0A, 0xFFD60A, 0x30D158, 0x64D2FF, 0x0A84FF, 0xBF5AF2, 0xFF6AA8];

/// How wide the panel is, and how far from the page's edges it and the bar stay, in DIPs.
pub(in crate::sonari) const WIDTH: f32 = 316.0;
pub(in crate::sonari) const MARGIN: f32 = 14.0;
/// Of its corners.
pub(in crate::sonari) const RADIUS: f32 = 26.0;
const PAD: f32 = 16.0;
/// Of what is over the rows: what the panel is about, and its cross.
const TOP: f32 = 52.0;
pub(super) const BAR: f32 = 44.0;
/// Between the options and what they are about.
const APART: f32 = 12.0;
const LINE: f32 = 17.0;

/// Something of the panel that is pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::sonari) enum PanelHit {
    Close,
    Part { row: usize, part: usize },
    /// The panel itself.
    Body,
}

/// Where everything of the panel goes.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::sonari) struct PanelGeom {
    pub rect: RectF,
    /// What it is about is written there.
    pub title: RectF,
    pub close: RectF,
    /// Where the rows are seen, but the first so many, which are always seen.
    pub list: RectF,
    pub aside: usize,
    pub rows: Vec<RectF>,
    /// How tall all the rows are.
    pub height: f32,
}

impl Row {
    /// What the row's control sets.
    pub(super) fn field(&self) -> Option<Field> {
        match self {
            Self::Search => Some(Field::Search),
            Self::Segments { field, .. }
            | Self::Slider { field, .. }
            | Self::Switch { field, .. }
            | Self::Colors { field, .. }
            | Self::Text { field, .. }
            | Self::Choice { field, .. } => Some(*field),
            _ => None,
        }
    }

    /// In DIPs.
    pub(super) fn height(&self) -> f32 {
        match self {
            Self::Heading(_) => 32.0,
            Self::Fold { .. } => 36.0,
            Self::Words(lines) => lines.len() as f32 * LINE + 8.0,
            Self::Search => 38.0,
            Self::Segments { name, .. } => if name.is_empty() { 38.0 } else { 58.0 },
            Self::Slider { .. } => 50.0,
            Self::Switch { .. } | Self::Choice { .. } => 38.0,
            Self::Colors { .. } => 56.0,
            Self::Text { name, .. } => if name.is_empty() { 38.0 } else { 58.0 },
            Self::Buttons(_) => 40.0,
            Self::Signs(_) => 40.0,
            Self::Line { detail, .. } => if detail.is_empty() { 34.0 } else { 42.0 },
            Self::Cards(cards) => gallery::line_height(cards),
            Self::Group { .. } => 30.0,
        }
    }

    /// The parts of the row that are pressed, each by its number, on `rect`.
    pub(super) fn parts(&self, rect: RectF, s: f32) -> Vec<RectF> {
        let across = |count: usize, top: f32, tall: f32, gap: f32| -> Vec<RectF> {
            let n = count.max(1) as f32;
            let wide = (rect.width - gap * s * (n - 1.0)) / n;
            (0..count).map(|k| RectF::new((rect.x + (wide + gap * s) * k as f32).round(), (rect.y + top * s).round(), wide.floor(), (tall * s).round())).collect()
        };
        match self {
            Self::Heading(_) | Self::Words(_) => Vec::new(),
            Self::Search => across(1, 2.0, 30.0, 0.0),
            Self::Segments { name, names, .. } => {
                let track = self.well(rect, s);
                let _ = name;
                let wide = track.width / names.len().max(1) as f32;
                (0..names.len()).map(|n| RectF::new(track.x + wide * n as f32, track.y, wide, track.height)).collect()
            }
            Self::Slider { .. } | Self::Text { .. } => vec![self.well(rect, s)],
            Self::Switch { .. } | Self::Choice { .. } | Self::Group { .. } | Self::Fold { .. } => vec![rect],
            Self::Colors { .. } => {
                let count = COLORS.len() + 2;
                let (side, step) = (22.0 * s, (rect.width - 22.0 * s) / (count - 1) as f32);
                (0..count).map(|n| RectF::new((rect.x + step * n as f32).round(), (rect.y + 24.0 * s).round(), side.round(), side.round())).collect()
            }
            Self::Buttons(buttons) => across(buttons.len(), 4.0, 30.0, 8.0),
            Self::Signs(signs) => across(signs.len(), 4.0, 30.0, 4.0),
            Self::Line { remove, .. } => {
                let mut parts = vec![rect];
                if remove.is_some() {
                    let side = (26.0 * s).round();
                    parts.push(RectF::new(rect.right() - side, (rect.center_y() - side * 0.5).round(), side, side));
                }
                parts
            }
            Self::Cards(cards) => gallery::places(cards, rect, s),
        }
    }

    /// Where the control of a row with its name over it is.
    pub(super) fn well(&self, rect: RectF, s: f32) -> RectF {
        let at = |top: f32, tall: f32| RectF::new(rect.x, (rect.y + top * s).round(), rect.width, (tall * s).round());
        match self {
            Self::Segments { name, .. } if name.is_empty() => at(4.0, 28.0),
            Self::Segments { .. } => at(24.0, 28.0),
            Self::Slider { .. } => at(20.0, 26.0),
            Self::Text { name, .. } if name.is_empty() => at(2.0, 30.0),
            Self::Text { .. } => at(22.0, 30.0),
            _ => rect,
        }
    }

    /// Where the rail of a slider is.
    pub(super) fn rail(&self, rect: RectF, s: f32) -> RectF {
        let well = self.well(rect, s);
        let (h, by) = ((4.0 * s).round(), 10.0 * s);
        RectF::new(well.x + by, (well.center_y() - h * 0.5).round(), well.width - by * 2.0, h)
    }

    /// Which of a row's parts the keyboard stops at.
    fn stops(&self) -> Vec<usize> {
        match self {
            Self::Heading(_) | Self::Words(_) => Vec::new(),
            Self::Search | Self::Slider { .. } | Self::Switch { .. } | Self::Choice { .. } | Self::Text { .. } | Self::Fold { .. } => vec![0],
            // One of a list: the arrows go to the others.
            Self::Group { on, .. } => if *on { vec![0] } else { Vec::new() },
            Self::Segments { at, .. } => vec![at.unwrap_or(0)],
            Self::Colors { value, .. } => vec![color_at(*value)],
            Self::Buttons(buttons) => (0..buttons.len()).filter(|&n| buttons[n].enabled).collect(),
            Self::Signs(signs) => (0..signs.len()).filter(|&n| signs[n].1).collect(),
            Self::Line { command, remove, .. } => (0..2).filter(|&n| if n == 0 { command.is_some() } else { remove.is_some() }).collect(),
            Self::Cards(cards) => cards.iter().position(|c| c.on && !c.there).or_else(|| cards.iter().position(|c| !c.there)).into_iter().collect(),
        }
    }
}

/// Which of the colours offered `value` is: none, one of them, or another.
pub(in crate::sonari) fn color_at(value: Option<u32>) -> usize {
    match value {
        None => 0,
        Some(rgb) => COLORS.iter().position(|&c| c == rgb).map_or(COLORS.len() + 1, |n| n + 1),
    }
}

/// `#RRGGBB`, or without its mark, or with three digits.
pub(in crate::sonari) fn read_color(text: &str) -> Option<u32> {
    let digits = text.trim().trim_start_matches('#');
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match digits.len() {
        6 => u32::from_str_radix(digits, 16).ok(),
        3 => u32::from_str_radix(&digits.chars().flat_map(|c| [c, c]).collect::<String>(), 16).ok(),
        _ => None,
    }
}

pub(in crate::sonari) fn written_color(rgb: u32) -> String {
    format!("#{rgb:06X}")
}

/// Where the panel is on `page` when it is open, as tall as its rows ask and the page lets it.
pub(in crate::sonari) fn panel_rect(page: RectF, rows: &[Row], s: f32) -> RectF {
    let (wide, by) = ((WIDTH * s).round(), (MARGIN * s).round());
    let all: f32 = rows.iter().map(Row::height).sum::<f32>() + TOP + PAD;
    let tall = (all * s).round().min(page.height - by * 2.0).max(120.0 * s);
    let x = page.right() - by - wide;
    RectF::new(x.round(), (page.y + by).round(), wide.min(page.width - by * 2.0), tall.round())
}

/// How much of `a` is over `b`, in pixels.
fn covers(a: RectF, b: RectF) -> f32 {
    super::meet(a, b).map_or(0.0, |r| r.width * r.height)
}

/// Where a panel as large as `size` stands on `page` for what is at `of`: beside that, or by a side of
/// the page, wherever it is over the least of it and of `others`.
pub(super) fn beside(page: RectF, of: RectF, others: &[RectF], size: (f32, f32), s: f32) -> RectF {
    let (by, gap) = ((MARGIN * s).round(), (APART * s).round());
    let (first, last) = (page.x + by, (page.right() - by - size.0).max(page.x + by));
    let y = within(page, of.y, size.1, s);
    let cost = |x: f32| {
        let at = RectF::new(x, y, size.0, size.1);
        let far = (of.x - at.right()).max(at.x - of.right()).max(gap) - gap;
        // Never over what it is about if there is room, and by that: what else it hides is seen again
        // once it is closed.
        covers(at, of) * 1000.0 + others.iter().map(|&o| covers(at, o)).sum::<f32>() + far * 1200.0 * s
    };
    // To its left first: a widget that is made larger grows to its right.
    let these = [of.x - gap - size.0, of.right() + gap, last, first];
    let x = these.into_iter().filter(|x| (first..=last).contains(x)).min_by(|a, b| cost(*a).total_cmp(&cost(*b))).unwrap_or(last);
    RectF::new(x.round(), y, size.0, size.1)
}

/// The top of a panel so tall that is to be at `y`, all of it on `page`.
pub(super) fn within(page: RectF, y: f32, tall: f32, s: f32) -> f32 {
    let by = (MARGIN * s).round();
    y.min(page.bottom() - by - tall).max(page.y + by).round()
}

/// The panel of `rows` at `rect`, scrolled by so many pixels.
pub(in crate::sonari) fn panel_geometry(rect: RectF, rows: &[Row], scroll: f32, s: f32) -> PanelGeom {
    let pad = (PAD * s).round();
    let side = (28.0 * s).round();
    let close = RectF::new(rect.right() - pad - side + 4.0 * s, rect.y + (14.0 * s).round(), side, side);
    let list = RectF::new(rect.x, rect.y + (TOP - 6.0) * s, rect.width, rect.height - (TOP - 6.0) * s);
    let mut y = rect.y + TOP * s - scroll;
    let mut heights = 0.0;
    let rows = rows
        .iter()
        .map(|row| {
            let tall = (row.height() * s).round();
            let at = RectF::new(rect.x + pad, y.round(), rect.width - pad * 2.0, tall);
            y += tall;
            heights += tall;
            at
        })
        .collect();
    PanelGeom {
        rect,
        title: RectF::new(rect.x + pad, close.y, close.x - 8.0 * s - rect.x - pad, side),
        close,
        list,
        aside: 0,
        rows,
        height: heights + PAD * s + 6.0 * s,
    }
}

impl PanelGeom {
    /// All of it so much further on the page.
    pub(super) fn moved(mut self, dx: f32, dy: f32) -> Self {
        for rect in [&mut self.rect, &mut self.title, &mut self.close, &mut self.list].into_iter().chain(&mut self.rows) {
            (rect.x, rect.y) = (rect.x + dx, rect.y + dy);
        }
        self
    }

    pub(in crate::sonari) fn hit(&self, rows: &[Row], x: f32, y: f32, s: f32) -> Option<PanelHit> {
        if !self.rect.contains(x, y) {
            return None;
        }
        if self.close.contains(x, y) {
            return Some(PanelHit::Close);
        }
        for (n, (row, rect)) in rows.iter().zip(&self.rows).enumerate() {
            if rect.y > y || rect.bottom() < y || n >= self.aside && !self.list.contains(x, y) {
                continue;
            }
            // The last is over the others: a line's cross on the line.
            if let Some(part) = row.parts(*rect, s).iter().rposition(|p| p.contains(x, y)) {
                return Some(PanelHit::Part { row: n, part });
            }
        }
        Some(PanelHit::Body)
    }

    /// Where a part is, seen or not.
    pub(in crate::sonari) fn part(&self, rows: &[Row], row: usize, part: usize, s: f32) -> Option<RectF> {
        rows.get(row)?.parts(*self.rows.get(row)?, s).get(part).copied()
    }
}

/// What the keyboard goes to after `from` (before it, `back`): each control, and the cross.
pub(in crate::sonari) fn next_stop(rows: &[Row], from: Option<PanelHit>, back: bool) -> PanelHit {
    let mut stops: Vec<PanelHit> = rows.iter().enumerate().flat_map(|(row, r)| r.stops().into_iter().map(move |part| PanelHit::Part { row, part })).collect();
    stops.push(PanelHit::Close);
    let same = |a: PanelHit, b: PanelHit| match (a, b) {
        // Another part of a control that is one stop.
        (PanelHit::Part { row: r, part: p }, PanelHit::Part { row: q, part: o }) => r == q && (p == o || rows.get(r).is_some_and(|row| row.stops().len() == 1)),
        _ => a == b,
    };
    let at = from.and_then(|from| stops.iter().position(|&stop| same(stop, from)));
    let n = match (at, back) {
        (None, false) => 0,
        (None, true) => stops.len() - 1,
        (Some(n), false) => (n + 1) % stops.len(),
        (Some(n), true) => (n + stops.len() - 1) % stops.len(),
    };
    stops[n]
}

/// All the panel is drawn from.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::sonari) struct PanelView {
    pub geom: PanelGeom,
    pub rows: Vec<Row>,
    pub tab: Tab,
    /// What it is about: the widget, how many of them, or the page.
    pub title: String,
    pub scroll: f32,
    pub hover: Option<PanelHit>,
    pub pressed: Option<PanelHit>,
    pub focus: Option<PanelHit>,
    pub search: TextField,
    /// What is looked for is being written.
    pub searching: bool,
    pub typing: Option<(Field, TextField)>,
    pub knob: Option<SliderMotion<Field>>,
    pub switch: Option<SwitchMotion<Field>>,
    /// Counts the previews made: with another number some may look different.
    pub previews: u64,
}

/// A button of the bar over the page.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::sonari) struct BarButton {
    pub rect: RectF,
    pub glyph: Option<char>,
    pub label: &'static str,
    pub command: Command,
    pub enabled: bool,
    /// What it shows is open.
    pub on: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::sonari) struct BarView {
    pub rect: RectF,
    pub buttons: Vec<BarButton>,
    pub hover: Option<usize>,
    pub pressed: Option<usize>,
}

/// Puts `buttons` (each with how wide its words are, in pixels) in the middle of `page`, by its foot:
/// what is searched and read most is at the top of a page.
pub(in crate::sonari) fn bar_rects(page: RectF, widths: &[f32], glyphs: &[bool], s: f32) -> (RectF, Vec<RectF>) {
    let (tall, pad, gap) = ((BAR * s).round(), 6.0 * s, 2.0 * s);
    let wide: Vec<f32> = widths
        .iter()
        .zip(glyphs)
        .map(|(&w, &glyph)| match (w > 0.0, glyph) {
            (false, _) => 34.0 * s,
            (true, true) => w + 44.0 * s,
            (true, false) => w + 28.0 * s,
        })
        .map(f32::round)
        .collect();
    let all = wide.iter().sum::<f32>() + gap * wide.len().saturating_sub(1) as f32 + pad * 2.0;
    let rect = RectF::new((page.x + (page.width - all) * 0.5).round(), (page.bottom() - MARGIN * s - tall).round(), all.round(), tall);
    let mut x = rect.x + pad;
    let inside = wide
        .into_iter()
        .map(|w| {
            let button = RectF::new(x.round(), (rect.y + 6.0 * s).round(), w, tall - (6.0 * s).round() * 2.0);
            x += w + gap;
            button
        })
        .collect();
    (rect, inside)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<Row> {
        vec![
            Row::Heading("Look".into()),
            Row::Segments { field: Field::Size, name: String::new(), names: vec!["S".into(), "M".into()], at: Some(1) },
            Row::Slider { field: Field::Blur, name: "Blur".into(), value: "20%".into(), at: 4, steps: 21 },
            Row::Colors { field: Field::Tint(Whose::Page), name: "Tint".into(), value: Some(0x123456) },
            Row::Buttons(vec![
                Push { label: "A".into(), command: Command::Undo, enabled: false, strong: false },
                Push { label: "B".into(), command: Command::Redo, enabled: true, strong: false },
            ]),
            Row::Line { name: "Tokyo".into(), detail: String::new(), command: None, remove: Some(Command::RemoveCity(0)), on: false },
            Row::Cards([Preset::Glass, Preset::Ink].map(|one| Card { shown: Shown::Look(Whose::Page, one), name: "", there: false, on: false }).to_vec()),
        ]
    }

    #[test]
    fn everything_pressed_is_found_where_it_is_and_only_there() {
        for s in [1.0f32, 1.5, 2.0] {
            let rows = rows();
            let page = RectF::new(0.0, 80.0 * s, 1200.0 * s, 900.0 * s);
            let rect = panel_rect(page, &rows, s);
            assert!(rect.right() <= page.right() && rect.bottom() <= page.bottom());
            let geom = panel_geometry(rect, &rows, 0.0, s);
            for (n, (row, at)) in rows.iter().zip(&geom.rows).enumerate() {
                for (k, part) in row.parts(*at, s).iter().enumerate() {
                    assert!(part.x >= rect.x && part.right() <= rect.right() && part.y >= at.y && part.bottom() <= at.bottom() + 0.5, "{row:?} {part:?} in {at:?}");
                    let hit = geom.hit(&rows, part.center_x(), part.center_y(), s);
                    assert_eq!(hit, Some(PanelHit::Part { row: n, part: k }));
                }
            }
            assert_eq!(geom.hit(&rows, geom.title.center_x(), geom.title.center_y(), s), Some(PanelHit::Body));
            assert!(geom.title.right() < geom.close.x && geom.title.bottom() <= geom.rows[0].y);
            let away = geom.clone().moved(30.0, -7.0);
            assert_eq!(away.hit(&rows, geom.close.center_x() + 30.0, geom.close.center_y() - 7.0, s), Some(PanelHit::Close), "all of it moves together");
            assert_eq!((away.rows[6].x, away.rows[6].y), (geom.rows[6].x + 30.0, geom.rows[6].y - 7.0));
            assert_eq!(geom.hit(&rows, geom.close.center_x(), geom.close.center_y(), s), Some(PanelHit::Close));
            assert_eq!(geom.hit(&rows, rect.x - 1.0, rect.y + 5.0, s), None);
        }
    }

    #[test]
    fn the_options_stand_where_they_hide_the_least() {
        for s in [1.0f32, 1.5, 2.0] {
            let at = |x: f32, y: f32, w: f32, h: f32| RectF::new(x * s, y * s, w * s, h * s);
            let (page, size) = (at(240.0, 80.0, 1400.0, 800.0), ((WIDTH * s).round(), (420.0 * s).round()));
            let stands = |of: RectF, others: &[RectF]| beside(page, of, others, size, s);
            let one = at(900.0, 200.0, 164.0, 164.0);
            let left = stands(one, &[]);
            assert_eq!((left.right() + (APART * s).round(), left.y), (one.x, one.y), "beside it, from its top");
            // Another is where it would be: on the other side.
            assert_eq!(stands(one, &[at(720.0, 200.0, 164.0, 164.0)]).x, one.right() + (APART * s).round());
            // And by it, however much is there.
            let full = [at(560.0, 90.0, 330.0, 700.0), at(1080.0, 90.0, 330.0, 700.0)];
            let x = stands(one, &full).x;
            assert!(x == left.x || x == one.right() + (APART * s).round(), "{x}");
            // There is not all the room it asks for to its left: not over it for that.
            let near = at(240.0 + 278.0, 200.0, 164.0, 164.0);
            assert_eq!(stands(near, &[at(700.0, 90.0, 344.0, 700.0)]).x, near.right() + (APART * s).round());
            // By the page's edge there is room on one side only.
            assert!(stands(at(250.0, 200.0, 164.0, 164.0), &[]).x > 250.0 * s);
            assert!(stands(at(1460.0, 200.0, 164.0, 164.0), &[]).right() < 1460.0 * s);
            // As wide as the page: over it, but all on the page; and so for one near its foot.
            for of in [at(260.0, 90.0, 1360.0, 300.0), at(900.0, 860.0, 164.0, 164.0), at(900.0, -400.0, 164.0, 164.0)] {
                let on = stands(of, &[one]);
                assert!(on.x >= page.x && on.right() <= page.right() && on.y >= page.y && on.bottom() <= page.bottom(), "{on:?}");
            }
        }
        // Narrower than the panel, the page has it at its edge.
        let narrow = RectF::new(0.0, 0.0, 300.0, 400.0);
        assert_eq!(beside(narrow, RectF::new(20.0, 20.0, 200.0, 100.0), &[], (316.0, 300.0), 1.0).x, MARGIN);
    }

    #[test]
    fn rows_scrolled_out_of_sight_are_not_pressed() {
        let rows = rows();
        let geom = panel_geometry(RectF::new(0.0, 0.0, 316.0, 160.0), &rows, 60.0, 1.0);
        assert_eq!(geom.hit(&rows, 40.0, 30.0, 1.0), Some(PanelHit::Body), "what it is about stays over them");
        assert!(geom.height > 160.0);
    }

    #[test]
    fn the_keyboard_goes_round_what_can_be_pressed() {
        let rows = rows();
        let (mut at, mut seen) = (None, Vec::new());
        for _ in 0..6 {
            let next = next_stop(&rows, at, false);
            seen.push(next);
            at = Some(next);
        }
        let part = |row, part| PanelHit::Part { row, part };
        // Not the button that does nothing now.
        assert_eq!(seen, [part(1, 1), part(2, 0), part(3, COLORS.len() + 1), part(4, 1), part(5, 1), part(6, 0)]);
        assert_eq!(next_stop(&rows, at, false), PanelHit::Close);
        assert_eq!(next_stop(&rows, Some(part(6, 1)), false), PanelHit::Close, "a line of cards is one stop");
        assert_eq!(next_stop(&rows, Some(part(1, 1)), true), PanelHit::Close);
        assert_eq!(next_stop(&rows, Some(part(1, 0)), false), part(2, 0));
    }

    #[test]
    fn colours_are_read_as_they_are_written() {
        for rgb in [0u32, 0x0A84FF, 0xFFFFFF, 0x00000F] {
            assert_eq!(read_color(&written_color(rgb)), Some(rgb));
        }
        assert_eq!(read_color("fa0"), Some(0xFFAA00));
        assert_eq!((read_color("#12345"), read_color("#GGGGGG"), read_color("")), (None, None, None));
        assert_eq!((color_at(None), color_at(Some(COLORS[0])), color_at(Some(1))), (0, 1, COLORS.len() + 1));
    }

    #[test]
    fn the_bar_is_in_the_middle_and_holds_its_buttons() {
        let page = RectF::new(240.0, 86.0, 1200.0, 800.0);
        let (rect, buttons) = bar_rects(page, &[60.0, 0.0, 0.0, 50.0], &[true, true, true, false], 1.0);
        assert!((rect.center_x() - page.center_x()).abs() <= 1.0);
        assert_eq!(rect.bottom(), page.bottom() - MARGIN);
        assert!(buttons.iter().all(|b| b.x >= rect.x && b.right() <= rect.right() && b.y > rect.y && b.bottom() < rect.bottom()));
        assert!(buttons.windows(2).all(|p| p[0].right() <= p[1].x));
    }
}
