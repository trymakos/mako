//! What is chosen in the print sheet: by the user, by the printer where the user says nothing, and
//! what comes of it: the pages in the preview, the job that is sent, what is in the way of it.

use std::collections::{BTreeSet, HashMap};

use mako_ui::widgets::text_field::TextField;
use shell_core::SonariStrings;
use shell_core::i18n::fill;
use shell_core::sonari::printing::{Choices, MOST_COPIES, Pages, Paper, Printing, SCALES, Sides, Which, ranges, sheets};

use super::print_printers::{Able, Printer, State};
use super::print_sheet::Geom;

/// How far a click on the scale's arrows goes, in hundredths.
const SCALE_STEP: u16 = 5;

/// The parts of it that open and close.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Section {
    Page,
    Layout,
    Sheets,
}

/// Something of the sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Part {
    /// A page of the preview, by its number, and with more of them on a side, a side by its.
    Page(u32),
    Side(u32),
    Printer,
    Choices,
    Copies,
    All,
    Range,
    From,
    To,
    Marked,
    Colour,
    Sides,
    Paper,
    Upright,
    Sideways,
    Scale,
    /// One of the two arrows beside a number: of the copies or of the scale, up or down.
    Arrow(bool, bool),
    Fold(Section),
    Backgrounds,
    Headers,
    PerSheet,
    Collate,
    Which,
    Pdf,
    PdfMore,
    Cancel,
    Print,
}

impl Part {
    /// A number that is typed.
    pub(super) fn is_field(self) -> bool {
        matches!(self, Self::Copies | Self::From | Self::To | Self::Scale)
    }
}

/// What holds the preview or the choices while it is dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Grip {
    Pages,
    Choices,
}

/// Where it stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Stage {
    #[default]
    Choosing,
    /// It was sent, or is being saved, and nothing was heard yet.
    Sending,
    Saving,
    /// What came of it.
    Failed,
    Unavailable,
    Unsaved,
}

/// What the engine makes its PDF or its print of.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(super) struct Job {
    /// Empty for a PDF.
    pub printer: String,
    pub set: Choices,
    pub paper: Paper,
    pub backgrounds: bool,
    pub headers: bool,
    /// "1-3,5", or empty for all of them.
    pub pages: String,
}

/// The fields a number is typed in.
pub(super) struct Fields {
    pub copies: TextField,
    pub from: TextField,
    pub to: TextField,
    pub scale: TextField,
}

/// The sheet while it is open.
pub(super) struct Sheet {
    pub tab: u64,
    /// None while they are looked for.
    pub printers: Option<Vec<Printer>>,
    pub printer: Option<String>,
    /// What those asked about can do; None inside for one that is not there.
    pub able: HashMap<String, Option<Able>>,
    pub copies: u16,
    /// None is as the printer has it.
    pub colour: Option<bool>,
    pub sides: Option<Sides>,
    pub paper: Option<Paper>,
    pub landscape: Option<bool>,
    pub scale: u16,
    pub per_sheet: u8,
    pub collate: bool,
    pub which: Which,
    pub pages: Pages,
    pub backgrounds: bool,
    pub headers: bool,
    /// Those of the last time were put back.
    pub as_last: bool,
    /// The paper of the country, where no printer says another.
    pub usual_paper: Paper,
    /// How many pages there are; 0 until the first preview.
    pub count: u32,
    /// The preview could not be made.
    pub broken: bool,
    pub fields: Fields,
    pub open: [bool; 3],
    /// How tall it is now, in DIPs, on its way to what it needs.
    pub tall: f32,
    /// How far the choices and the preview are scrolled, in pixels.
    pub scroll: f32,
    pub seen: f32,
    pub lit: Option<Part>,
    pub pressed: Option<Part>,
    pub focus: Option<Part>,
    pub grip: Option<(Grip, f32)>,
    pub stage: Stage,
    pub geom: Option<Geom>,
}

impl Sheet {
    pub(super) fn new(tab: u64, kept: &Printing, usual_paper: Paper, t: &SonariStrings) -> Self {
        let number = |text: &str, most| TextField::new(text, most);
        let mut sheet = Self {
            tab,
            printers: None,
            printer: Some(kept.printer.clone()).filter(|name| !name.is_empty()),
            able: HashMap::new(),
            copies: 1,
            colour: None,
            sides: None,
            paper: None,
            landscape: None,
            scale: 100,
            per_sheet: 1,
            collate: true,
            which: Which::All,
            pages: Pages::All,
            backgrounds: kept.backgrounds,
            headers: kept.headers,
            as_last: false,
            usual_paper,
            count: 0,
            broken: false,
            fields: Fields { copies: number("1", 3), from: number("1", 5), to: number("1", 5), scale: number("", 6) },
            open: [true, false, false],
            tall: 0.0,
            scroll: 0.0,
            seen: 0.0,
            lit: None,
            pressed: None,
            focus: Some(Part::Copies),
            grip: None,
            stage: Stage::Choosing,
            geom: None,
        };
        sheet.write_fields(t);
        sheet.fields.copies.select_all();
        sheet
    }

    /// The printers came, and which of them Windows uses. The one used last is still there or not.
    pub(super) fn printers_came(&mut self, list: Vec<Printer>, usual: Option<String>) {
        let there = |name: &String| list.iter().any(|printer| printer.name == *name);
        self.printer = self.printer.take().filter(there).or_else(|| usual.filter(there)).or_else(|| list.first().map(|printer| printer.name.clone()));
        self.printers = Some(list);
    }

    /// What is known of the printer chosen.
    pub(super) fn able(&self) -> Option<&Able> {
        self.able.get(self.printer.as_ref()?)?.as_ref()
    }

    /// The printer whose ways are still to be asked about.
    pub(super) fn unknown(&self) -> Option<&String> {
        self.printers.as_ref()?;
        self.printer.as_ref().filter(|name| !self.able.contains_key(*name))
    }

    pub(super) fn has_colour(&self) -> bool {
        self.able().is_some_and(|able| able.colour)
    }

    pub(super) fn has_sides(&self) -> bool {
        self.able().is_some_and(|able| able.both_sides)
    }

    pub(super) fn in_colour(&self) -> bool {
        // With no word of a printer it is a PDF's, which has them.
        self.able().is_none_or(|able| able.colour && self.colour.unwrap_or(able.usual.colour))
    }

    pub(super) fn on_sides(&self) -> Sides {
        self.able().filter(|able| able.both_sides).map_or(Sides::One, |able| self.sides.unwrap_or(able.usual.sides))
    }

    pub(super) fn is_landscape(&self) -> bool {
        self.landscape.unwrap_or_else(|| self.able().is_some_and(|able| able.usual.landscape))
    }

    /// The papers to choose from, each with the name its driver gives it: an ordinary printer's where
    /// the one chosen says nothing.
    pub(super) fn papers(&self) -> Vec<(Paper, Option<String>)> {
        match self.able().map(|able| &able.papers).filter(|papers| !papers.is_empty()) {
            Some(papers) => papers.iter().map(|(paper, name)| (*paper, Some(name.clone()))).collect(),
            None => [Paper::a(3), Paper::A4, Paper::a(5), Paper::a(6), Paper::LETTER, Paper::LEGAL, Paper::TABLOID].map(|paper| (paper, None)).to_vec(),
        }
    }

    /// The paper it goes on: the one chosen if the printer has it, or the printer's own.
    pub(super) fn on_paper(&self) -> Paper {
        let papers = self.papers();
        let there = |paper: &Paper| papers.iter().find(|(other, _)| other.is(*paper)).map(|(other, _)| *other);
        let usual = self.able().and_then(|able| able.usual.paper).unwrap_or(self.usual_paper);
        self.paper.as_ref().and_then(there).or_else(|| there(&usual)).or_else(|| papers.first().map(|(paper, _)| *paper)).unwrap_or(usual)
    }

    /// How many copies the printer is asked for.
    fn copies_sent(&self) -> u16 {
        self.copies.min(MOST_COPIES)
    }

    /// The pages on each side of paper.
    pub(super) fn sides_made(&self) -> Vec<Vec<u32>> {
        sheets(&self.pages, self.count, self.per_sheet, self.which)
    }

    /// The choices as they are now, the printer's own among them.
    pub(super) fn set(&self) -> Choices {
        Choices {
            copies: self.copies_sent(),
            colour: self.in_colour(),
            sides: self.on_sides(),
            paper: Some(self.on_paper()),
            landscape: self.is_landscape(),
            scale: self.scale,
            per_sheet: self.per_sheet,
            collate: self.collate,
            which: self.which,
        }
    }

    /// What the preview is made of: every page, one on each side.
    pub(super) fn shown(&self) -> Job {
        let set = Choices { copies: 1, colour: true, sides: Sides::One, per_sheet: 1, collate: true, which: Which::All, ..self.set() };
        Job { printer: String::new(), paper: self.on_paper(), set, backgrounds: self.backgrounds, headers: self.headers, pages: String::new() }
    }

    /// What is sent to the printer, or kept as a PDF with no printer.
    pub(super) fn job(&self, printer: &str) -> Job {
        let pages: Vec<u32> = self.sides_made().into_iter().flatten().collect();
        Job { printer: printer.to_string(), set: self.set(), paper: self.on_paper(), backgrounds: self.backgrounds, headers: self.headers, pages: ranges(&pages, self.count) }
    }

    /// Whether nothing of it is on its way.
    pub(super) fn rests(&self) -> bool {
        !matches!(self.stage, Stage::Sending | Stage::Saving)
    }

    pub(super) fn can_save(&self) -> bool {
        self.rests() && !self.broken && !self.sides_made().is_empty()
    }

    pub(super) fn can_print(&self) -> bool {
        self.can_save() && self.able().is_some()
    }

    /// The choices of the last time are put back, or all of them go as usual.
    pub(super) fn choose_all(&mut self, last: Option<&Choices>, t: &SonariStrings) {
        let set = last.cloned().unwrap_or_default().sound();
        self.as_last = last.is_some();
        (self.copies, self.scale, self.per_sheet, self.collate, self.which) = (set.copies, set.scale, set.per_sheet, set.collate, set.which);
        self.colour = last.map(|_| set.colour);
        self.sides = last.map(|_| set.sides);
        self.landscape = last.map(|_| set.landscape);
        self.paper = set.paper.filter(|_| last.is_some());
        self.pages = Pages::All;
        self.write_fields(t);
    }

    /// What was chosen elsewhere, in Windows' own dialog.
    pub(super) fn take(&mut self, printer: String, set: &Choices, pages: Pages, t: &SonariStrings) {
        self.choose_all(Some(set), t);
        (self.as_last, self.printer) = (false, Some(printer));
        if let Pages::Range(Some(from), Some(to)) = pages {
            self.fields.from = TextField::new(&from.to_string(), 5);
            self.fields.to = TextField::new(&to.to_string(), 5);
        }
        self.pages = pages;
    }

    /// The pages were counted: where nobody says a range, the one there is goes to the last of them.
    pub(super) fn say_last(&mut self) {
        self.fields.to = TextField::new(&self.count.max(1).to_string(), 5);
    }

    /// Writes in the fields what they stand for, but for the one being typed in.
    pub(super) fn write_fields(&mut self, t: &SonariStrings) {
        let (copies, scale) = (self.copies.to_string(), fill(t.print_percent, &[&self.scale]));
        for (part, field, text) in [(Part::Copies, &mut self.fields.copies, copies), (Part::Scale, &mut self.fields.scale, scale)] {
            if field.text() != text && !(self.focus == Some(part) && number_in(field).is_none()) {
                *field = TextField::new(&text, 6);
            }
        }
    }

    pub(super) fn field(&mut self, part: Part) -> Option<&mut TextField> {
        Some(match part {
            Part::Copies => &mut self.fields.copies,
            Part::From => &mut self.fields.from,
            Part::To => &mut self.fields.to,
            Part::Scale => &mut self.fields.scale,
            _ => return None,
        })
    }

    /// The field being typed in.
    pub(super) fn typed_in(&mut self) -> Option<&mut TextField> {
        self.focus.and_then(|part| self.field(part))
    }

    /// Something was typed in the field in focus.
    pub(super) fn typed(&mut self) {
        let Some(part) = self.focus else {
            return;
        };
        let number = self.field(part).and_then(|field| number_in(field));
        match part {
            Part::Copies => self.copies = within(number, 1, MOST_COPIES).unwrap_or(1),
            Part::Scale => self.scale = within(number, SCALES.0, SCALES.1).unwrap_or(100),
            Part::From | Part::To => self.pages = self.range(),
            _ => {}
        }
        self.stage = Stage::Choosing;
    }

    /// The pages the two fields say.
    pub(super) fn range(&self) -> Pages {
        Pages::Range(number_in(&self.fields.from), number_in(&self.fields.to))
    }

    /// The focus goes to `part`: what was typed in the field it leaves is made whole.
    pub(super) fn focus_on(&mut self, part: Option<Part>, t: &SonariStrings) {
        if self.focus == part {
            return;
        }
        self.focus = part;
        self.write_fields(t);
        for (field, otherwise) in [(Part::From, 1), (Part::To, self.count.max(1))] {
            if part != Some(field)
                && let Some(text) = self.field(field)
                && number_in(text).is_none()
            {
                *text = TextField::new(&otherwise.to_string(), 5);
            }
        }
        if matches!(self.pages, Pages::Range(..)) {
            self.pages = self.range();
        }
        if let Some(field) = self.typed_in() {
            field.select_all();
        }
    }

    /// An arrow beside a number, or the key for it: the copies or the scale, up or down.
    pub(super) fn step(&mut self, copies: bool, up: bool, t: &SonariStrings) {
        if copies {
            self.copies = if up { (self.copies + 1).min(MOST_COPIES) } else { self.copies.saturating_sub(1).max(1) };
        } else {
            // From what is between two steps to the next of them.
            let now = self.scale;
            let to = if up { (now / SCALE_STEP + 1) * SCALE_STEP } else { now.div_ceil(SCALE_STEP).saturating_sub(1) * SCALE_STEP };
            self.scale = to.clamp(SCALES.0, SCALES.1);
        }
        self.stage = Stage::Choosing;
        let part = if copies { Part::Copies } else { Part::Scale };
        let text = if copies { self.copies.to_string() } else { fill(t.print_percent, &[&self.scale]) };
        if let Some(field) = self.field(part) {
            *field = TextField::new(&text, 6);
            field.select_all();
        }
    }

    /// A page of the preview was clicked.
    pub(super) fn mark(&mut self, page: u32) {
        self.pages.turn(page, self.count);
        self.stage = Stage::Choosing;
    }

    /// Only the pages marked go: all of them, until one is taken out.
    pub(super) fn mark_all(&mut self) {
        if !matches!(self.pages, Pages::Marked(_)) {
            self.pages = Pages::Marked((1..=self.count).filter(|n| self.pages.has(*n, self.count)).collect::<BTreeSet<_>>());
        }
    }

    /// What is in the way of it, or of note about it.
    pub(super) fn word(&self, t: &SonariStrings) -> Option<String> {
        let state = self.able().map_or(State::Ready, |able| able.state);
        let beyond = |n: Option<u32>| n.is_some_and(|n| n > self.count || n == 0);
        let said = match self.stage {
            Stage::Sending => t.print_sending,
            Stage::Saving => t.print_saving,
            Stage::Failed => t.print_failed,
            Stage::Unavailable => t.print_unavailable,
            Stage::Unsaved => t.print_unsaved,
            Stage::Choosing if self.broken => t.print_unmade,
            Stage::Choosing if self.count > 0 && matches!(self.pages, Pages::Range(from, to) if beyond(from) || beyond(to)) => {
                return Some(fill(t.print_no_such_page, &[&self.count]));
            }
            Stage::Choosing if self.count > 0 && self.sides_made().is_empty() => t.print_none_marked,
            Stage::Choosing if self.printer.as_ref().is_some_and(|name| matches!(self.able.get(name), Some(None))) => t.print_unavailable,
            Stage::Choosing => match state {
                State::Ready => return None,
                State::Offline => t.print_is_offline,
                State::Paused => t.print_is_paused,
                State::Stuck => t.print_is_stuck,
            },
        };
        Some(said.to_string())
    }

    /// Whether what it says is something that went wrong.
    pub(super) fn is_alarming(&self) -> bool {
        self.rests()
    }
}

fn number_in(field: &TextField) -> Option<u32> {
    let digits: String = field.text().chars().filter(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn within(number: Option<u32>, least: u16, most: u16) -> Option<u16> {
    number.map(|number| number.clamp(u32::from(least), u32::from(most)) as u16)
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::i18n::{Language, sonari_strings_in};

    fn t() -> &'static SonariStrings {
        sonari_strings_in(Language::EnUs)
    }

    fn printer(name: &str) -> Printer {
        Printer { name: name.to_string(), offline: false }
    }

    fn laser() -> Able {
        Able {
            colour: true,
            both_sides: true,
            papers: vec![(Paper::A4, "A4".into()), (Paper::a(5), "A5".into())],
            usual: Choices { paper: Some(Paper::A4), sides: Sides::Book, colour: false, ..Choices::default() },
            ..Able::default()
        }
    }

    fn open() -> Sheet {
        let mut sheet = Sheet::new(1, &Printing::default(), Paper::A4, t());
        sheet.printers_came(vec![printer("Laser"), printer("Old")], Some("Laser".into()));
        sheet.able.insert("Laser".into(), Some(laser()));
        sheet.count = 4;
        sheet
    }

    #[test]
    fn the_printer_used_last_is_chosen_while_it_is_there() {
        let kept = Printing { printer: "Old".into(), ..Printing::default() };
        let mut sheet = Sheet::new(1, &kept, Paper::A4, t());
        sheet.printers_came(vec![printer("Laser"), printer("Old")], Some("Laser".into()));
        assert_eq!(sheet.printer.as_deref(), Some("Old"));
        let mut sheet = Sheet::new(1, &kept, Paper::A4, t());
        sheet.printers_came(vec![printer("Laser")], Some("Laser".into()));
        assert_eq!(sheet.printer.as_deref(), Some("Laser"));
        let mut none = Sheet::new(1, &kept, Paper::A4, t());
        none.printers_came(Vec::new(), None);
        assert_eq!(none.printer, None);
        none.count = 2;
        assert!(none.can_save() && !none.can_print(), "with no printer there is still the PDF");
    }

    #[test]
    fn what_nobody_chose_is_as_the_printer_has_it() {
        let mut sheet = open();
        assert_eq!((sheet.in_colour(), sheet.on_sides(), sheet.on_paper()), (false, Sides::Book, Paper::A4));
        sheet.colour = Some(true);
        sheet.paper = Some(Paper::LEGAL);
        assert!(sheet.in_colour());
        assert_eq!(sheet.on_paper(), Paper::A4, "a paper it does not have");
        sheet.able.insert("Laser".into(), Some(Able { colour: false, both_sides: false, ..laser() }));
        assert_eq!((sheet.in_colour(), sheet.on_sides()), (false, Sides::One));
    }

    #[test]
    fn a_job_says_only_the_pages_that_go() {
        let mut sheet = open();
        assert_eq!(sheet.job("Laser").pages, "");
        sheet.which = Which::Odd;
        assert_eq!(sheet.job("Laser").pages, "1,3");
        sheet.which = Which::All;
        sheet.mark(2);
        assert_eq!(sheet.job("").pages, "1,3-4");
        assert_eq!(sheet.shown().pages, "", "the preview has every one");
    }

    #[test]
    fn nothing_is_sent_of_no_page_nor_twice() {
        let mut sheet = open();
        assert!(sheet.can_print());
        sheet.stage = Stage::Sending;
        assert!(!sheet.can_print() && !sheet.can_save());
        sheet.stage = Stage::Choosing;
        for page in 1..=4 {
            sheet.mark(page);
        }
        assert!(!sheet.can_print());
        assert_eq!(sheet.word(t()).as_deref(), Some(t().print_none_marked));
        sheet.pages = Pages::Range(Some(2), Some(9));
        assert!(sheet.can_print());
        assert_eq!(sheet.word(t()), Some(fill(t().print_no_such_page, &[&4])));
    }

    #[test]
    fn a_field_half_written_is_made_whole_when_it_is_left() {
        let mut sheet = open();
        for (typed, copies) in [("", 1), ("7", 7), ("0", 1), ("999", 999)] {
            sheet.fields.copies = TextField::new(typed, 3);
            sheet.typed();
            assert_eq!(sheet.copies, copies, "{typed}");
        }
        sheet.fields.copies = TextField::new("", 3);
        sheet.typed();
        sheet.focus_on(Some(Part::Scale), t());
        assert_eq!(sheet.fields.copies.text(), "1");
        sheet.fields.scale = TextField::new("4000", 6);
        sheet.typed();
        sheet.focus_on(None, t());
        assert_eq!((sheet.scale, sheet.fields.scale.text()), (200, "200%"));
    }

    #[test]
    fn the_arrows_stop_at_the_ends_and_go_by_whole_steps() {
        let mut sheet = open();
        sheet.step(true, false, t());
        assert_eq!(sheet.copies, 1);
        sheet.step(true, true, t());
        assert_eq!((sheet.copies, sheet.fields.copies.text()), (2, "2"));
        sheet.scale = 93;
        sheet.step(false, true, t());
        assert_eq!(sheet.scale, 95);
        sheet.scale = 93;
        sheet.step(false, false, t());
        assert_eq!(sheet.scale, 90);
        sheet.scale = 10;
        sheet.step(false, false, t());
        assert_eq!(sheet.scale, 10);
    }

    #[test]
    fn the_last_choices_come_back_whole_and_go_again() {
        let mut sheet = open();
        let last = Choices { copies: 3, colour: true, sides: Sides::Notepad, paper: Some(Paper::a(5)), landscape: true, scale: 80, per_sheet: 2, collate: false, which: Which::Even };
        sheet.choose_all(Some(&last), t());
        assert_eq!(sheet.set(), last);
        assert_eq!(sheet.fields.scale.text(), "80%");
        sheet.choose_all(None, t());
        assert_eq!(sheet.set(), Choices { paper: Some(Paper::A4), sides: Sides::Book, colour: false, ..Choices::default() });
    }
}
