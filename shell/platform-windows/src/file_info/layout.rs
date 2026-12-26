//! Where everything in the window goes. The sizes are those of the Mac's *Get Info*, measured on
//! pictures of it in points, which here are DIPs; what they come to on this display is in pixels.

use finder_core::TagColor;
use mako_ui::{FontFace, RectF, TextEngine};
use shell_core::i18n::{Language, active_language, desktop_strings, finder_strings};

use super::facts::{Fact, Info};
use super::permissions::{Privilege, Rule};

pub(super) const WIDTH: f32 = 265.0;
/// The bar with the Marbles, and the line that ends it.
pub(super) const BAR: f32 = 32.0;
pub(super) const CORNER: f32 = 16.0;
/// A section's title: the whole of it when it is closed.
pub(super) const BAND: f32 = 20.0;
/// From a line of text to the next.
pub(super) const LINE: f32 = 14.0;
/// Where letters stand in such a line.
pub(super) const STANDS: f32 = 10.5;
pub(super) const SMALL: f32 = 11.0;
pub(super) const LARGE: f32 = 13.0;
/// A box to tick.
pub(super) const TICK: f32 = 14.0;
/// Of the table of who may do what.
pub(super) const TABLE_HEAD: f32 = 28.0;
pub(super) const TABLE_ROW: f32 = 16.0;
const TABLE: f32 = 112.0;
/// What is beside the name of a privilege in its column: the arrows, and the space around both.
const PRIVILEGE_ROOM: f32 = 24.5;
/// A button or a chooser.
const BUTTON: f32 = 20.0;
/// The picture of what has no other.
const ICON_SHOWN: f32 = 128.0;
/// The least room between the sides and the text.
const SIDE: f32 = 15.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Section {
    General,
    More,
    Name,
    Comments,
    OpenWith,
    Preview,
    Sharing,
}

impl Section {
    /// In the Mac's order.
    pub(super) const ALL: [Self; 7] =
        [Self::General, Self::More, Self::Name, Self::Comments, Self::OpenWith, Self::Preview, Self::Sharing];

    pub(super) fn title(self) -> &'static str {
        let t = finder_strings();
        match self {
            Self::General => t.info_general,
            Self::More => t.info_more,
            Self::Name => t.info_name,
            Self::Comments => t.info_comments,
            Self::OpenWith => desktop_strings().open_with,
            Self::Preview => t.info_preview,
            Self::Sharing => t.info_sharing,
        }
    }

    /// What it is kept by between one window and the next.
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::More => "more",
            Self::Name => "name",
            Self::Comments => "comments",
            Self::OpenWith => "open-with",
            Self::Preview => "preview",
            Self::Sharing => "sharing",
        }
    }
}

/// What a press or a key is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Deed {
    Icon,
    Tags,
    Fold(Section),
    Lock,
    Hide,
    /// One of the facts, by its name, to select what it says.
    Value(&'static str),
    Name,
    Comments,
    Programs,
    ChangeAll,
    /// A row of the table, and the privilege in it.
    Person(usize),
    Choose(usize),
    Add,
    Remove,
    Rights,
    Padlock,
}

impl Deed {
    /// Whether Tab stops at it.
    pub(super) fn takes_keys(self) -> bool {
        !matches!(self, Self::Value(_) | Self::Person(_))
    }

    /// Whether text is written there.
    pub(super) fn is_field(self) -> bool {
        matches!(self, Self::Name | Self::Comments)
    }
}

/// A line of a text that takes several, and how many characters come before it.
pub(super) type Line = (usize, String);

#[derive(Debug, Clone, PartialEq)]
pub(super) enum What {
    Head,
    /// Each tag and where it is.
    Tags(Vec<(TagColor, RectF)>),
    /// Where what it says starts, and its lines.
    Fact(&'static str, f32, Vec<Line>),
    Check(Deed, &'static str, Option<bool>),
    Name,
    Comments(Vec<Line>),
    Programs,
    ChangeAll,
    Note(Vec<String>),
    /// What went wrong.
    Trouble(Vec<String>),
    Picture,
    Mine,
    /// The people, and how wide the column of their privileges is.
    Table(f32),
    Tools,
}

/// Its place is from the top of its part.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Item {
    pub(super) what: What,
    pub(super) rect: RectF,
}

/// The head of the window, or one of its sections, whole: how much of it shows is for
/// [`Folds`](super::glide::Folds).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Part {
    pub(super) section: Option<Section>,
    pub(super) open: bool,
    pub(super) items: Vec<Item>,
    pub(super) deeds: Vec<(Deed, RectF)>,
    /// How tall it is under its title.
    pub(super) body: f32,
}

/// Everything under the bar.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Sheet {
    pub(super) parts: Vec<Part>,
}

/// What of the window is not of the file: what is open, what is being written, what went wrong.
pub(super) struct Shown<'a> {
    pub(super) open: &'a [bool; Section::ALL.len()],
    pub(super) comment: &'a str,
    pub(super) rules: &'a [Rule],
    pub(super) trouble: Option<&'a (Section, String)>,
}

/// DIPs in whole pixels.
pub(super) fn whole(dip: f32, s: f32) -> f32 {
    (dip * s).round()
}

/// The size of a text, which the engine takes by the half.
pub(super) fn letters(dip: f32, s: f32) -> f32 {
    (dip * s * 2.0).round() * 0.5
}

/// `label` before what it is of, as the active language writes it.
pub(super) fn labelled(label: &str) -> String {
    let before = if active_language() == Language::FrFr { "\u{A0}" } else { "" };
    format!("{label}{before}:")
}

/// `value` in lines no wider than `room`, broken at spaces and after what parts a place or an
/// address, or in a word too long. No character is lost, so that a place in the text is a place in
/// its line.
pub(super) fn wrap(text: &mut TextEngine, value: &str, room: f32, px: f32) -> Vec<Line> {
    let mut lines: Vec<Line> = vec![(0, String::new())];
    let mut count = 0;
    for piece in value.split_inclusive([' ', '\\', '/', '\n']) {
        let line = &mut lines.last_mut().expect("there is always a line").1;
        let end = piece.trim_end_matches(['\n', ' ']);
        if text.measure_width(&format!("{line}{end}"), FontFace::Regular, px) <= room {
            line.push_str(piece.trim_end_matches('\n'));
            count += piece.chars().count();
        } else {
            if !line.is_empty() {
                lines.push((count, String::new()));
            }
            for letter in piece.chars().filter(|letter| *letter != '\n') {
                let line = &mut lines.last_mut().expect("there is always a line").1;
                line.push(letter);
                if letter != ' ' && text.measure_width(line, FontFace::Regular, px) > room && line.chars().count() > 1 {
                    line.pop();
                    lines.push((count, letter.to_string()));
                }
                count += 1;
            }
            count += usize::from(piece.ends_with('\n'));
        }
        if piece.ends_with('\n') {
            lines.push((count, String::new()));
        }
    }
    lines
}

/// The rows of the table, and what each has in the column of privileges, `column` wide.
pub(super) fn person_rect(table: RectF, n: usize, s: f32) -> RectF {
    let (head, row) = (whole(TABLE_HEAD, s), whole(TABLE_ROW, s));
    RectF::new(table.x, table.y + head + row * n as f32, table.width, row)
}

pub(super) fn privilege_rect(table: RectF, n: usize, column: f32, s: f32) -> RectF {
    let row = person_rect(table, n, s);
    RectF::new(row.right() - column, row.y, column, row.height)
}

/// Where the three buttons under the table and the padlock are.
pub(super) fn tool_rects(tools: RectF, s: f32) -> [(Deed, RectF); 4] {
    let at = |from: f32, to: f32| RectF::new(tools.x + whole(from, s), tools.y, whole(to, s) - whole(from, s), tools.height);
    let lock = whole(18.0, s);
    [
        (Deed::Add, at(0.0, 20.5)),
        (Deed::Remove, at(20.5, 41.5)),
        (Deed::Rights, at(41.5, 72.0)),
        (Deed::Padlock, RectF::new(tools.right() - lock, tools.y, lock, tools.height)),
    ]
}

/// Puts one part together.
struct Maker<'a> {
    text: &'a mut TextEngine,
    width: f32,
    s: f32,
    part: Part,
    /// Where the next thing goes.
    y: f32,
}

impl Maker<'_> {
    fn add(&mut self, what: What, rect: RectF) {
        self.part.items.push(Item { what, rect });
    }

    fn deed(&mut self, deed: Deed, rect: RectF) {
        self.part.deeds.push((deed, rect));
    }

    /// `x` and the room up to `right` from the window's other side, `height` tall, at `y`.
    fn across(&self, x: f32, right: f32, height: f32) -> RectF {
        let x = whole(x, self.s);
        RectF::new(x, self.y, self.width - x - whole(right, self.s), whole(height, self.s))
    }

    fn down(&mut self, dip: f32) {
        self.y += whole(dip, self.s);
    }

    fn lines(&mut self, words: &str) -> (Vec<String>, RectF) {
        let room = self.across(SIDE, SIDE, LINE);
        let lines = wrap(self.text, words, room.width, letters(SMALL, self.s));
        let lines: Vec<String> = lines.into_iter().map(|(_, line)| line.trim_end().to_owned()).collect();
        let rect = RectF { height: whole(LINE, self.s) * lines.len() as f32, ..room };
        (lines, rect)
    }

    fn facts(&mut self, facts: Vec<Fact>) -> f32 {
        let (s, px) = (self.s, letters(SMALL, self.s));
        let mut widest = |facts: &[Fact]| {
            let wide = |(label, _): &Fact| self.text.measure_width(&labelled(label), FontFace::Regular, px);
            facts.iter().map(wide).fold(0.0f32, f32::max)
        };
        // The names end together, where the Mac has them end or as far as the longest reaches.
        let ends = (12.5 * s + widest(&facts)).max(67.0 * s).ceil();
        let x = ends + whole(5.0, s);
        for (label, value) in facts {
            let room = self.width - x - whole(9.0, s);
            let lines = wrap(self.text, &value, room, px);
            let height = whole(LINE, s) * lines.len() as f32;
            self.deed(Deed::Value(label), RectF::new(x - whole(2.0, s), self.y, room + whole(4.0, s), height));
            self.add(What::Fact(label, x, lines), RectF::new(0.0, self.y, self.width, height));
            self.y += height;
        }
        x
    }

    fn check(&mut self, deed: Deed, label: &'static str, on: Option<bool>, x: f32) {
        let height = whole(BUTTON, self.s);
        let rect = RectF::new(x, self.y, self.width - x - whole(9.0, self.s), height);
        self.deed(deed, rect);
        self.add(What::Check(deed, label, on), rect);
        self.y += height;
    }

    fn general(&mut self, info: &Info) {
        self.down(26.0 - BAND);
        let x = self.facts(info.general());
        if info.disk.is_some() {
            return self.down(7.5);
        }
        // The first box is a little further down than a line, and each has 3 over and under it.
        self.down(11.0);
        let (t, x) = (finder_strings(), x - whole(17.0, self.s));
        if info.entries.iter().all(|entry| !entry.is_dir) {
            self.check(Deed::Lock, t.info_locked, info.locked, x);
        }
        self.check(Deed::Hide, t.info_hidden, info.hidden, x);
        self.down(5.0);
    }

    fn comments(&mut self, comment: &str) {
        let s = self.s;
        self.down(26.0 - BAND);
        let room = self.across(4.0, 4.0, 45.0);
        let lines = wrap(self.text, comment, room.width - whole(13.0, s), letters(SMALL, s));
        let height = (whole(LINE, s) * lines.len() as f32 + whole(3.0, s)).max(room.height);
        let rect = RectF { height, ..room };
        self.deed(Deed::Comments, rect);
        self.add(What::Comments(lines), rect);
        self.y += height;
        self.down(5.0);
    }

    fn open_with(&mut self) {
        let t = finder_strings();
        self.down(26.0 - BAND);
        let chooser = self.across(SIDE, 14.5, BUTTON);
        self.deed(Deed::Programs, chooser);
        self.add(What::Programs, chooser);
        self.y += chooser.height;
        self.down(4.0);
        let (lines, rect) = self.lines(t.info_open_note);
        self.add(What::Note(lines), rect);
        self.y += rect.height;
        self.down(8.0);
        let label = self.text.measure_width(t.info_change_all, FontFace::Regular, letters(SMALL, self.s));
        let button = RectF { width: (label + 20.0 * self.s).round(), ..self.across(SIDE, SIDE, BUTTON) };
        self.deed(Deed::ChangeAll, button);
        self.add(What::ChangeAll, button);
        self.y += button.height;
        self.down(7.5);
    }

    fn preview(&mut self, info: &Info) {
        self.down(25.0 - BAND);
        let room = self.across(SIDE, 14.5, ICON_SHOWN);
        let rect = match &info.picture {
            // As wide as the window lets it be, or as tall as that is wide; and no larger than
            // it is.
            Some(picture) => {
                let (w, h) = (picture.width.max(1) as f32, picture.height.max(1) as f32);
                let natural = info.natural.map_or(f32::MAX, |(w, _)| w as f32 * self.s);
                let wide = room.width.min(natural).min(room.width * w / h);
                let (wide, tall) = (wide.round().max(1.0), (wide * h / w).round().max(1.0));
                RectF::new(room.x + ((room.width - wide) * 0.5).round(), room.y, wide, tall)
            }
            None => {
                let side = room.height;
                RectF::new(room.x + ((room.width - side) * 0.5).round(), room.y, side, side)
            }
        };
        self.add(What::Picture, rect);
        self.y += rect.height;
        self.down(8.0);
    }

    fn sharing(&mut self, people: usize) {
        let s = self.s;
        self.down(26.0 - BAND);
        let mine = self.across(SIDE, SIDE, LINE);
        self.add(What::Mine, mine);
        self.down(48.0 - 26.0);
        let rows = whole(TABLE_HEAD, s) + whole(TABLE_ROW, s) * people as f32 + whole(4.0, s);
        let table = self.across(14.0, 14.5, TABLE);
        let table = RectF { height: table.height.max(rows), ..table };
        // Half of the table, or as much as the longest privilege takes in this language.
        let text = &mut self.text;
        let widths = Privilege::CHOICES.map(|one| text.measure_width(one.label(), FontFace::Regular, letters(SMALL, s)));
        let least = widths.into_iter().fold(0.0, f32::max) + PRIVILEGE_ROOM * s;
        let column = least.max(table.width * 0.5).round();
        self.add(What::Table(column), table);
        for n in 0..people {
            self.deed(Deed::Choose(n), privilege_rect(table, n, column, s));
            self.deed(Deed::Person(n), person_rect(table, n, s));
        }
        self.y += table.height;
        self.down(4.5);
        let tools = self.across(SIDE, 13.5, BUTTON);
        self.add(What::Tools, tools);
        self.part.deeds.extend(tool_rects(tools, s));
        self.y += tools.height;
        self.down(10.5);
    }
}

fn head(info: &Info, text: &mut TextEngine, width: f32, s: f32) -> Part {
    let part = Part { section: None, open: true, items: Vec::new(), deeds: Vec::new(), body: 0.0 };
    let mut maker = Maker { text, width, s, part, y: 0.0 };
    maker.add(What::Head, RectF::new(0.0, 0.0, width, whole(51.5, s)));
    maker.deed(Deed::Icon, head_icon(s));
    maker.down(51.5);
    if info.disk.is_none() {
        // Tags go on in a second line where they do not fit in one.
        let field = maker.across(4.0, 4.5, 32.0);
        let (px, tall) = (letters(SMALL, s), whole(LINE, s));
        let (mut x, mut y) = (field.x + whole(3.0, s), field.y + ((field.height - tall) * 0.5).round());
        let start = x;
        let mut tags = Vec::new();
        for tag in &info.tags {
            let wide = maker.text.measure_width(tag.label(), FontFace::Regular, px).ceil() + whole(10.0, s);
            if x > start && x + wide > field.right() - whole(3.0, s) {
                (x, y) = (start, y + tall + whole(4.0, s));
            }
            tags.push((*tag, RectF::new(x, y, wide, tall)));
            x += wide + whole(3.0, s);
        }
        let last = tags.last().map_or(0.0, |(_, rect)| rect.bottom() + whole(9.0, s) - field.y);
        let field = RectF { height: field.height.max(last), ..field };
        maker.deed(Deed::Tags, field);
        maker.add(What::Tags(tags), field);
        maker.y += field.height;
        maker.down(4.5);
    }
    Part { body: maker.y, ..maker.part }
}

/// The small icon beside the name, from the top of the head.
pub(super) fn head_icon(s: f32) -> RectF {
    RectF::new(whole(10.0, s), whole(11.0, s), whole(32.0, s), whole(32.0, s))
}

impl Sheet {
    pub(super) fn of(info: &Info, shown: &Shown<'_>, text: &mut TextEngine, width: f32, s: f32) -> Self {
        let mut parts = vec![head(info, text, width, s)];
        let one = info.only().is_some();
        for section in Section::ALL {
            let there = match section {
                Section::General | Section::Sharing => true,
                Section::More => one && info.disk.is_none(),
                Section::Name | Section::Comments | Section::Preview => one,
                Section::OpenWith => info.one_kind(),
            };
            if !there {
                continue;
            }
            let open = shown.open[section as usize];
            let part = Part { section: Some(section), open, items: Vec::new(), deeds: Vec::new(), body: 0.0 };
            let mut maker = Maker { text, width, s, part, y: whole(BAND, s) };
            maker.deed(Deed::Fold(section), RectF::new(0.0, 0.0, width, whole(BAND, s)));
            match section {
                Section::General => maker.general(info),
                Section::More => {
                    maker.down(26.0 - BAND);
                    maker.facts(info.details());
                    maker.down(7.5);
                }
                Section::Name => {
                    maker.down(25.0 - BAND);
                    let field = maker.across(11.0, 10.5, 26.0);
                    maker.deed(Deed::Name, field);
                    maker.add(What::Name, field);
                    maker.y += field.height;
                    maker.down(8.0);
                }
                Section::Comments => maker.comments(shown.comment),
                Section::OpenWith => maker.open_with(),
                Section::Preview => maker.preview(info),
                Section::Sharing => maker.sharing(shown.rules.len()),
            }
            if let Some((_, trouble)) = shown.trouble.filter(|(where_, _)| *where_ == section) {
                let (lines, rect) = maker.lines(trouble);
                maker.add(What::Trouble(lines), rect);
                maker.y += rect.height;
                maker.down(8.0);
            }
            let body = maker.y - whole(BAND, s);
            parts.push(Part { body, ..maker.part });
        }
        Self { parts }
    }

    /// What [`Folds`](super::glide::Folds) goes by.
    pub(super) fn targets(&self) -> Vec<(Section, bool, f32)> {
        self.parts.iter().filter_map(|part| Some((part.section?, part.open, part.body))).collect()
    }

    /// Where each part starts and how tall it is, with each section as `height` says.
    pub(super) fn places(&self, height: impl Fn(Section) -> f32, s: f32) -> Vec<(f32, f32)> {
        let mut y = 0.0;
        let place = |part: &Part| {
            let tall = part.section.map_or(part.body, |section| whole(BAND, s) + height(section).round());
            y += tall;
            (y - tall, tall)
        };
        self.parts.iter().map(place).collect()
    }

    /// How tall all of it is with each section as `height` says.
    pub(super) fn height(&self, height: impl Fn(Section) -> f32, s: f32) -> f32 {
        self.places(height, s).last().map_or(0.0, |(y, tall)| y + tall) + s.round()
    }
}
