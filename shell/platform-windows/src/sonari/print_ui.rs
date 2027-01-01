//! The print sheet at work: it opens, asks Windows for the printers and the engine for the page's PDF,
//! hears the mouse and the keys, and sends what was chosen. Nothing slow is done here: the printers,
//! the pages of the preview and the files each have a thread of theirs, and the engine answers later.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use mako_ui::canvas::Canvas;
use mako_ui::geom::RectF;
use mako_ui::widgets::switch::SwitchPhysics;
use mako_ui::widgets::text_field::FieldEvent;
use shell_core::i18n::fill;
use shell_core::sonari::printing::{PER_SHEET, Pages, Paper, Printing, Sides, Which};
use shell_core::sonari_strings_in;
use shell_ui::GlassMenuIcon;

use super::dialog::{Answer, Ask, AskKind};
use super::dialogs::{self, Reply};
use super::glass_layer::{Manner, Place as Spot};
use super::glide::Scrolls;
use super::menus::{Action, Builder};
use super::print_choice::{Grip, Job, Part, Sheet, Stage};
use super::print_preview::Preview;
use super::print_printers::{self as printers, Asked, Listing, Sent, Spooler, Winspool};
use super::print_sheet::{self as paper, Look, paper_words, per_sheet_word, sides_word, which_word};
use super::print_windows::{self, Told};
use super::web::print::Came;
use super::whole_page::{self, Kind};
use super::{Command, SonariApp, choosing, opener};
use crate::app_kit::clipboard::SystemClipboard;
use crate::app_kit::input::{to_ui_key, to_ui_modifiers};
use crate::app_window::{AppWakeHandle, MakoAppWindow, WinCursor, WinModifiers, vk};

/// What is typed is shown on the pages once the keys rest for so long.
const TYPED_RESTS: Duration = Duration::from_millis(280);
/// An arrow held down goes on by itself after so long, and then once in so long.
const HELD_AFTER: Duration = Duration::from_millis(420);
const HELD_EACH: Duration = Duration::from_millis(70);
/// How fast the sheet goes to another height: so much of the way in a second.
const GROWS: f32 = 16.0;

/// Something chosen in one of the sheet's menus.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Pick {
    Printer(usize),
    /// Windows' settings, where one is added.
    Another,
    /// Windows' own dialog.
    Windows,
    /// As the printer has them, or as they were the last time.
    Choices(bool),
    Sides(Sides),
    Paper(Paper),
    PerSheet(u8),
    Which(Which),
    Save,
    /// The page whole, on one sheet.
    Whole,
}

/// What the engine was asked for.
enum Work {
    Show(Job),
    Send(Job),
    Keep(Job, PathBuf),
}

struct Lane {
    tab: u64,
    work: Work,
    reply: Reply<Came>,
}

/// Everything about printing, the sheet open or not.
pub(super) struct Press {
    pub sheet: Option<Sheet>,
    preview: Option<Preview>,
    spooler: Arc<dyn Spooler>,
    list: Listing,
    asked: Asked,
    /// The printer whose ways were asked about last.
    asking: Option<String>,
    /// The engine does one thing at a time; the next one waits here.
    lane: Option<Lane>,
    next: Option<Work>,
    /// What the pages shown are made of.
    shown: Option<Job>,
    typed_at: Option<Instant>,
    /// Where the file goes, being asked, and that it is written.
    place: Option<Reply<Option<String>>>,
    written: Option<(Reply<Option<u64>>, PathBuf)>,
    system: Option<Reply<Option<Told>>>,
    /// Windows' dialog was answered: it is sent once what the printer can do is known.
    goes: bool,
    /// The pages that already asked to be printed since they loaded, and those that wait behind others.
    once: HashSet<u64>,
    waits: HashSet<u64>,
    /// The page closes itself as soon as it is printed.
    closes: bool,
    by_keys: bool,
    held: Option<(bool, bool, Instant)>,
    /// The switch on its way from one side to the other.
    knob: SwitchPhysics<Part>,
}

impl Default for Press {
    fn default() -> Self {
        Self {
            sheet: None,
            preview: None,
            spooler: spooler(),
            list: Listing::default(),
            asked: Asked::default(),
            asking: None,
            lane: None,
            next: None,
            shown: None,
            typed_at: None,
            place: None,
            written: None,
            system: None,
            goes: false,
            once: HashSet::new(),
            waits: HashSet::new(),
            closes: false,
            by_keys: false,
            held: None,
            knob: SwitchPhysics::default(),
        }
    }
}

/// Windows' printers; in a trial, the trial's.
fn spooler() -> Arc<dyn Spooler> {
    #[cfg(debug_assertions)]
    if let Some(folder) = printers::trial::folder() {
        return Arc::new(printers::trial::Made(folder));
    }
    Arc::new(Winspool)
}

impl Press {
    pub(super) fn open(&self) -> bool {
        self.sheet.is_some()
    }

    /// Whether something of it goes on by itself.
    pub(super) fn moving(&self) -> bool {
        let Some(sheet) = &self.sheet else {
            return false;
        };
        self.held.is_some() || self.typed_at.is_some() || self.knob.is_moving() || sheet.geom.as_ref().is_some_and(|geom| sheet.tall > 0.0 && (geom.wants - sheet.tall).abs() > 0.25)
    }

    pub(super) fn field_mut(&mut self) -> Option<&mut mako_ui::widgets::text_field::TextField> {
        self.sheet.as_mut()?.typed_in()
    }

    /// Page `id` is gone, with what the engine was doing for it.
    pub(super) fn forget(&mut self, id: u64) {
        self.once.remove(&id);
        self.waits.remove(&id);
        if self.lane.as_ref().is_some_and(|lane| lane.tab == id) {
            self.lane = None;
        }
    }

    /// What of the sheet is at `(x, y)`.
    fn part_at(&self, x: f32, y: f32) -> Option<Part> {
        self.sheet.as_ref()?.geom.as_ref()?.part_at(x, y)
    }

    /// How far the choices or the pages are scrolled, and how far they go.
    pub(super) fn scrolled(&self, pages: bool) -> Option<(f32, f32)> {
        let sheet = self.sheet.as_ref()?;
        let geom = sheet.geom.as_ref()?;
        Some(if pages { (sheet.seen, geom.most_seen) } else { (sheet.scroll, geom.most_scroll) })
    }

    fn corner(&self) -> Option<(f32, f32)> {
        self.sheet.as_ref()?.geom.as_ref().map(|geom| (geom.panel.x, geom.panel.y))
    }
}

impl SonariApp {
    /// The page in front is to be printed: what every way to it that is the user's comes to.
    pub(super) fn print_page(&mut self, window: &mut MakoAppWindow) {
        let Some(tab) = self.page_in_front().filter(|_| self.has_real_page() && !self.print.open()) else {
            return;
        };
        if self.errors.contains_key(&tab) || self.is_page_taken() {
            return self.say(self.strings().print_cannot);
        }
        self.open_print(window, tab);
    }

    fn open_print(&mut self, window: &mut MakoAppWindow, tab: u64) {
        self.end_hiding(window, true);
        self.close_popovers();
        self.blur_address();
        window.take_keyboard_focus();
        self.leave_controls();
        self.leave_field();
        self.rest_pointer();
        let (t, still) = (self.strings(), self.reduced_motion());
        let usual = match whole_page::Paper::here() {
            whole_page::Paper::A4 => Paper::A4,
            whole_page::Paper::Letter => Paper::LETTER,
        };
        let press = &mut self.print;
        press.sheet = Some(Sheet::new(tab, &self.prefs.settings.printing, usual, t));
        press.preview = Some(Preview::new(window.wake_handle()));
        (press.list, press.asked, press.asking) = (Listing::default(), Asked::default(), None);
        (press.shown, press.typed_at, press.place, press.written, press.system) = (None, None, None, None, None);
        (press.next, press.goes, press.closes, press.by_keys, press.held) = (None, false, false, false, None);
        press.knob = SwitchPhysics::default();
        press.knob.set_reduced_motion(still);
        press.once.insert(tab);
        printers::ask_list(&press.spooler, &press.list, window.wake_handle());
        self.web.print_begins(tab);
        self.print_changed();
        self.drive_print(window.wake_handle());
    }

    fn print_changed(&mut self) {
        self.list_dirty = true;
        self.mark_chrome();
    }

    /// The sheet goes, with `why` told when it is not by the user's hand.
    fn end_print(&mut self, window: &mut MakoAppWindow, why: Option<&'static str>) {
        let Some(sheet) = self.print.sheet.take() else {
            return;
        };
        let press = &mut self.print;
        (press.preview, press.place, press.written, press.system, press.held, press.typed_at) = (None, None, None, None, None, None);
        // What was sent goes on; what only waited does not.
        press.next = None;
        let closes = std::mem::take(&mut press.closes);
        self.web.print_ends(sheet.tab);
        if let Some(why) = why {
            self.say(why);
        }
        self.print_changed();
        self.focus_page(window);
        if closes {
            self.close_tab(window, sheet.tab);
        }
    }

    /// `window.print()` in page `id`.
    pub(super) fn print_asked(&mut self, window: &mut MakoAppWindow, id: u64) {
        if self.print.sheet.as_ref().is_some_and(|sheet| sheet.tab == id) {
            return;
        }
        if self.page_in_front() != Some(id) || self.is_locked() || self.print.open() || self.is_page_taken() {
            // As it comes to the front.
            self.print.waits.insert(id);
            return;
        }
        if self.print.once.insert(id) {
            return self.open_print(window, id);
        }
        if self.sheets.iter().any(|sheet| sheet.ask.tab == id && sheet.ask.kind == AskKind::PrintAgain) {
            return;
        }
        let url = self.tabs.get(id).map(|tab| tab.url.clone()).unwrap_or_default();
        let origin = shell_core::sonari::settings::site_key(&url).unwrap_or_else(|| url.clone());
        self.ask(window, Ask { request: 0, tab: id, url, origin, kind: AskKind::PrintAgain, message: String::new() });
    }

    pub(super) fn print_again_answered(&mut self, window: &mut MakoAppWindow, id: u64, answer: &Answer) {
        if *answer == Answer::Allow && self.page_in_front() == Some(id) {
            self.open_print(window, id);
        } else {
            self.web.print_ends(id);
        }
    }

    /// Page `id` wants to be closed. True when that waits for the sheet.
    pub(super) fn print_holds(&mut self, id: u64) -> bool {
        let its = self.print.sheet.as_ref().is_some_and(|sheet| sheet.tab == id);
        self.print.closes |= its;
        its
    }

    /// Page `id` gave way to another, or is gone.
    pub(super) fn print_page_gone(&mut self, window: &mut MakoAppWindow, id: u64) {
        self.print.forget(id);
        if self.print.sheet.as_ref().is_some_and(|sheet| sheet.tab == id) {
            self.end_print(window, Some(self.strings().print_gone));
        }
    }

    /// Goes on with it as far as it can: called as the window hears of anything.
    pub(super) fn print_goes_on(&mut self, window: &mut MakoAppWindow) {
        self.hear_engine(window);
        let front = self.page_in_front();
        if self.print.sheet.as_ref().is_some_and(|sheet| Some(sheet.tab) != front) {
            self.end_print(window, Some(self.strings().print_gone));
        }
        if !self.print.open() {
            if let Some(tab) = front.filter(|tab| !self.is_locked() && self.print.waits.remove(tab)) {
                self.print_asked(window, tab);
            }
            return;
        }
        self.hear_printers(window.wake_handle());
        self.hear_windows();
        self.hear_file(window);
        if let Some((sheet, preview)) = self.print.sheet.as_mut().zip(self.print.preview.as_mut())
            && preview.hear()
        {
            (sheet.count, sheet.broken) = (preview.sizes.len() as u32, preview.broken);
            if matches!(sheet.pages, Pages::All) && sheet.focus != Some(Part::To) {
                sheet.say_last();
            }
            self.print_changed();
        }
        let known = self.print.sheet.as_ref().is_some_and(|sheet| sheet.printers.is_some() && sheet.unknown().is_none());
        if self.print.goes && known {
            self.print.goes = false;
            self.send_print(window);
        }
        self.drive_print(window.wake_handle());
    }

    fn hear_printers(&mut self, wake: AppWakeHandle) {
        let press = &mut self.print;
        let Some(sheet) = press.sheet.as_mut() else {
            return;
        };
        let mut heard = false;
        if let Some((list, usual)) = press.list.take() {
            sheet.printers_came(list, usual);
            heard = true;
        }
        if let Some((name, able)) = press.asked.take() {
            sheet.able.insert(name, able);
            heard = true;
        }
        if let Some(name) = sheet.unknown().filter(|name| press.asking.as_ref() != Some(*name)).cloned() {
            press.asked = Asked::default();
            printers::ask_able(&press.spooler, &name, &press.asked, wake);
            press.asking = Some(name);
        }
        if heard {
            self.print_changed();
        }
    }

    /// Windows' dialog was answered.
    fn hear_windows(&mut self) {
        let Some(answer) = self.print.system.as_ref().and_then(Reply::take) else {
            return;
        };
        self.print.system = None;
        let Some((sheet, told)) = self.print.sheet.as_mut().zip(answer) else {
            return;
        };
        sheet.take(told.printer, &told.set, told.pages, sonari_strings_in(self.lang));
        self.print.goes = true;
        self.print_changed();
    }

    /// Where the file goes was said, or it is written.
    fn hear_file(&mut self, window: &mut MakoAppWindow) {
        if let Some(answer) = self.print.place.as_ref().and_then(Reply::take) {
            self.print.place = None;
            if let Some(path) = answer {
                self.keep_print(PathBuf::from(path));
            }
        }
        let Some((size, path)) = self.print.written.as_ref().and_then(|(done, path)| Some((done.take()?, path.clone()))) else {
            return;
        };
        self.print.written = None;
        let Some(size) = size else {
            return self.print_stands(Stage::Unsaved);
        };
        let url = self.print.sheet.as_ref().and_then(|sheet| self.tabs.get(sheet.tab)).map(|tab| tab.url.clone()).unwrap_or_default();
        self.remember_print(window);
        self.end_print(window, Some(self.strings().print_saved));
        self.file_made(window, &url, &path, size);
    }

    /// What the engine made came.
    fn hear_engine(&mut self, window: &mut MakoAppWindow) {
        let Some(came) = self.print.lane.as_ref().and_then(|lane| lane.reply.take()) else {
            return;
        };
        let Some(Lane { tab, work, .. }) = self.print.lane.take() else {
            return;
        };
        let its = self.print.sheet.as_ref().is_some_and(|sheet| sheet.tab == tab);
        match (work, came) {
            (Work::Show(job), Came::Pdf(pdf)) if its && self.print.shown.as_ref() == Some(&job) => {
                if let Some((preview, pdf)) = self.print.preview.as_mut().zip(pdf) {
                    return preview.read(pdf);
                }
                if let Some(sheet) = self.print.sheet.as_mut() {
                    sheet.broken = true;
                }
                self.print_changed();
            }
            (Work::Keep(_, path), Came::Pdf(Some(pdf))) if its => {
                let (done, wake) = (Reply::default(), window.wake_handle());
                self.print.written = Some((done.clone(), path.clone()));
                let _ = std::thread::Builder::new().name("sonari-print-file".into()).spawn(move || {
                    done.set(write(&path, &pdf));
                    wake.wake();
                });
            }
            (Work::Keep(..), _) if its => self.print_stands(Stage::Unsaved),
            (Work::Send(_), Came::Sent(sent)) => {
                let t = self.strings();
                match sent {
                    Sent::Done if its => {
                        self.remember_print(window);
                        self.end_print(window, Some(t.print_sent));
                    }
                    Sent::Done => {}
                    Sent::Unavailable if its => self.print_stands(Stage::Unavailable),
                    Sent::Failed if its => self.print_stands(Stage::Failed),
                    // The sheet is gone, but not that it was to be printed.
                    Sent::Unavailable => self.say(t.print_unavailable),
                    Sent::Failed => self.say(t.print_failed),
                }
            }
            _ => {}
        }
    }

    fn print_stands(&mut self, stage: Stage) {
        if let Some(sheet) = self.print.sheet.as_mut() {
            sheet.stage = stage;
        }
        self.print_changed();
    }

    /// Hands the engine what is next: what was sent, and then the pages as they are to be seen.
    fn drive_print(&mut self, wake: AppWakeHandle) {
        let press = &mut self.print;
        let Some(sheet) = press.sheet.as_ref().filter(|_| press.lane.is_none()) else {
            return;
        };
        let work = match press.next.take() {
            Some(work) => work,
            None => {
                let job = sheet.shown();
                if press.shown.as_ref() == Some(&job) || press.typed_at.is_some() || !sheet.rests() {
                    return;
                }
                press.shown = Some(job.clone());
                Work::Show(job)
            }
        };
        let (tab, reply) = (sheet.tab, Reply::default());
        let (Work::Show(job) | Work::Send(job) | Work::Keep(job, _)) = &work;
        match press.spooler.takes(job).filter(|_| matches!(work, Work::Send(_))) {
            Some(sent) => {
                reply.set(Came::Sent(sent));
                wake.wake();
            }
            None => self.web.print_job(tab, job, &reply),
        }
        self.print.lane = Some(Lane { tab, work, reply });
    }

    /// The button in blue.
    fn send_print(&mut self, window: &mut MakoAppWindow) {
        let Some(sheet) = self.print.sheet.as_mut().filter(|sheet| sheet.can_print()) else {
            return;
        };
        if sheet.able().is_some_and(|able| able.makes_files) {
            return self.save_print(window);
        }
        let job = sheet.job(&sheet.printer.clone().unwrap_or_default());
        sheet.stage = Stage::Sending;
        self.print.next = Some(Work::Send(job));
        self.print_changed();
        self.drive_print(window.wake_handle());
    }

    /// Asks where the PDF goes.
    fn save_print(&mut self, window: &MakoAppWindow) {
        let Some(tab) = self.print.sheet.as_ref().filter(|sheet| sheet.can_save() && self.print.place.is_none()).and_then(|sheet| self.tabs.get(sheet.tab)) else {
            return;
        };
        let name = whole_page::file_name(&tab.title, &tab.url, self.strings().app_title, Kind::Pdf);
        let home = || std::env::var("USERPROFILE").map(|home| format!(r"{home}\Downloads")).unwrap_or_default();
        let folder = Some(self.settings().download_folder.clone()).filter(|folder| !folder.is_empty()).or_else(|| self.web.downloads_folder(tab.id)).unwrap_or_else(home);
        let suggested = Path::new(&folder).join(name).to_string_lossy().into_owned();
        let place: Reply<Option<String>> = Reply::default();
        self.print.place = Some(place.clone());
        if let Some(path) = self.print.spooler.place() {
            place.set(Some(path));
            return window.wake_handle().wake();
        }
        dialogs::ask(window.hwnd(), window.wake_handle(), move |owner| place.set(dialogs::save_file(owner, &suggested)));
    }

    fn keep_print(&mut self, path: PathBuf) {
        let path = if path.extension().is_some_and(|end| end.eq_ignore_ascii_case(Kind::Pdf.ending())) { path } else { PathBuf::from(format!("{}.{}", path.display(), Kind::Pdf.ending())) };
        if let Some(sheet) = self.print.sheet.as_mut() {
            sheet.stage = Stage::Saving;
            self.print.next = Some(Work::Keep(sheet.job(""), path));
            self.print_changed();
        }
    }

    /// The printer and the choices are kept for the next time.
    fn remember_print(&mut self, window: &mut MakoAppWindow) {
        let Some(sheet) = &self.print.sheet else {
            return;
        };
        let kept = Printing { printer: sheet.printer.clone().unwrap_or_default(), backgrounds: sheet.backgrounds, headers: sheet.headers, last: Some(sheet.set()) };
        if self.prefs.settings.printing != kept {
            self.prefs.settings.printing = kept;
            self.settings_changed(window);
        }
    }

    /// Whether the sheet has the mouse and the keys: a question that came over it has them first.
    fn print_answers(&self) -> bool {
        self.print.open() && !self.is_locked() && self.front_sheet().is_none() && !self.privacy.report_open() && !self.welcome.open()
    }

    /// Draws the sheet in the layer over the page. False when it is not open.
    pub(super) fn show_print_sheet(&mut self) -> bool {
        if !self.print.open() || self.is_locked() {
            return false;
        }
        let (s, t) = (self.scale, sonari_strings_in(self.lang));
        let palette = self.tokens_on(self.top_layer.as_ref());
        let glass = self.appearance.glass;
        let window = (self.width as f32, self.height as f32);
        let below = self.layout.page.y;
        let press = &mut self.print;
        let (Some(sheet), Some(preview)) = (press.sheet.as_mut(), press.preview.as_mut()) else {
            return false;
        };
        let geom = paper::geometry(&mut self.scene.text, &paper::Ask { sheet, t, sizes: &preview.sizes, window, below, s });
        if sheet.tall <= 0.0 {
            sheet.tall = geom.wants;
        }
        (sheet.scroll, sheet.seen) = (sheet.scroll.min(geom.most_scroll), sheet.seen.min(geom.most_seen));
        preview.want(&geom.wants_of(!sheet.in_colour()));
        let (w, h) = (geom.panel.width.max(1.0) as usize, geom.panel.height.max(1.0) as usize);
        self.list_pixels.clear();
        self.list_pixels.resize(w * h, 0);
        let knob = press.knob.motion();
        let look = Look { sheet, t, palette: &palette, glass, by_keys: press.by_keys, knob, s };
        self.scene.draw_print(&mut Canvas::new(&mut self.list_pixels, w, h), &geom, &look, &|want| preview.picture(want));
        if let Some(layer) = self.top_layer.as_mut() {
            let glass = super::glass::panel_glass(geom.panel, geom.panel, paper::RADIUS * s);
            let place = Spot { x: geom.panel.x as i32, y: geom.panel.y as i32, width: w as u32, height: h as u32 };
            let _ = layer.show_as(Manner::Sheet, place, &self.list_pixels, glass);
        }
        sheet.geom = Some(geom);
        self.list = None;
        // Nothing else of the window answers.
        self.popover_panel = Some(RectF::new(0.0, 0.0, window.0, window.1));
        true
    }

    /// Goes on with what moves by itself.
    pub(super) fn step_print(&mut self, dt: f32) {
        if !self.print.moving() {
            return;
        }
        let still = self.reduced_motion();
        let t = sonari_strings_in(self.lang);
        let press = &mut self.print;
        let Some(sheet) = press.sheet.as_mut() else {
            return;
        };
        if let Some((copies, up, next)) = press.held.as_mut()
            && Instant::now() >= *next
        {
            *next = Instant::now() + HELD_EACH;
            if sheet.lit == Some(Part::Arrow(*copies, *up)) {
                sheet.step(*copies, *up, t);
                press.typed_at = Some(Instant::now());
            }
        }
        if press.typed_at.is_some_and(|at| at.elapsed() >= TYPED_RESTS) && press.held.is_none() {
            press.typed_at = None;
        }
        let on = press.knob.control.map(|part| if part == Part::Colour { sheet.in_colour() } else { sheet.collate });
        press.knob.step(Instant::now(), on);
        if let Some(wants) = sheet.geom.as_ref().map(|geom| geom.wants) {
            let far = wants - sheet.tall;
            sheet.tall = if still || far.abs() <= 0.5 { wants } else { sheet.tall + far * (1.0 - (-dt * GROWS).exp()) };
        }
        self.print_changed();
    }

    /// Something that the pages are made of changed by typing or an arrow: they wait for the last of it.
    fn print_typed(&mut self) {
        self.print.typed_at = Some(Instant::now());
        self.print_changed();
    }

    pub(super) fn print_hover(&mut self, x: f32, y: f32) -> bool {
        if !self.print_answers() {
            return false;
        }
        self.over_list = true;
        self.leave_controls();
        let s = self.scale;
        let part = self.print.part_at(x, y);
        let Some(sheet) = self.print.sheet.as_mut() else {
            return true;
        };
        if let Some((grip, to)) = sheet.grip.zip(sheet.geom.as_ref()).map(|(grip, geom)| (grip.0, geom.dragged(grip, y, s))) {
            let at = if grip == Grip::Pages { &mut sheet.seen } else { &mut sheet.scroll };
            if *at != to {
                *at = to;
                self.print_changed();
            }
            return true;
        }
        // What is pressed is let go of when the pointer leaves it, and nothing else lights up then.
        let part = part.filter(|part| sheet.pressed.is_none_or(|pressed| pressed == *part));
        if sheet.lit != part {
            sheet.lit = part;
            self.print_changed();
        }
        true
    }

    /// The pointer went out of the window. What is held stays held.
    pub(super) fn print_left(&mut self) {
        if self.print.sheet.as_ref().is_some_and(|sheet| sheet.grip.is_none()) {
            self.print_hover(-1.0, -1.0);
        }
    }

    /// The left button went down with the sheet open. False when it was on the window's own buttons.
    pub(super) fn print_press(&mut self, window: &mut MakoAppWindow, (x, y): (f32, f32), extend: bool, double: bool) -> bool {
        if !self.print_answers() || self.layout.lights.hit_button(x, y).is_some() {
            return false;
        }
        window.capture_pointer();
        let (s, t) = (self.scale, sonari_strings_in(self.lang));
        let part = self.print.part_at(x, y);
        let press = &mut self.print;
        press.by_keys = false;
        let Some(sheet) = press.sheet.as_mut() else {
            return true;
        };
        // While it is on its way there is only Cancel.
        let part = part.filter(|part| sheet.rests() || *part == Part::Cancel);
        sheet.grip = sheet.geom.as_ref().and_then(|geom| geom.grip_at(x, y, (sheet.scroll, sheet.seen), s));
        if sheet.grip.is_some() {
            // On the rail, away from the thumb, it comes under the pointer.
            self.print_hover(x, y);
            return true;
        }
        if let Some(field) = part.filter(|part| part.is_field()) {
            sheet.focus_on(Some(field), t);
            if matches!(field, Part::From | Part::To) {
                sheet.pages = sheet.range();
            }
            self.print_changed();
            self.press_field(window, choosing::Place::Print, (x, y), extend, double);
            return true;
        }
        (sheet.pressed, sheet.lit) = (part, part);
        if let Some(part @ (Part::Colour | Part::Collate)) = part {
            press.knob.press(part, if part == Part::Colour { sheet.in_colour() } else { sheet.collate }, None);
        }
        if let Some(Part::Arrow(copies, up)) = part {
            sheet.focus_on(Some(if copies { Part::Copies } else { Part::Scale }), t);
            sheet.step(copies, up, t);
            press.held = Some((copies, up, Instant::now() + HELD_AFTER));
            self.print_typed();
        }
        self.print_changed();
        true
    }

    /// The button came up. True when the sheet had it.
    pub(super) fn print_release(&mut self, window: &mut MakoAppWindow, x: f32, y: f32) -> bool {
        if !self.print.open() {
            return false;
        }
        if self.hand.holds() {
            self.choose_release(window);
            return true;
        }
        let over = self.print.part_at(x, y);
        self.print.held = None;
        self.print.knob.release();
        let Some(sheet) = self.print.sheet.as_mut() else {
            return false;
        };
        window.release_pointer();
        sheet.grip = None;
        let pressed = sheet.pressed.take();
        sheet.lit = over;
        self.print_changed();
        if let Some(part) = pressed.filter(|part| over == Some(*part) && self.print_answers()) {
            self.use_print(window, part);
        }
        true
    }

    pub(super) fn print_wheel(&mut self, x: f32, y: f32, by: f32) -> bool {
        if !self.print_answers() {
            return false;
        }
        // Not while what is under it is held.
        let over = self.print.sheet.as_ref().filter(|sheet| sheet.grip.is_none() && sheet.pressed.is_none() && !self.hand.holds()).and_then(|sheet| sheet.geom.as_ref());
        if let Some(pages) = over.map(|geom| geom.is_over_pages(x, y)) {
            self.glide_by(if pages { Scrolls::PrintPages } else { Scrolls::Print }, by);
        }
        true
    }

    pub(super) fn print_scroll_to(&mut self, pages: bool, to: f32, over: Option<(f32, f32)>) {
        if let Some(sheet) = self.print.sheet.as_mut() {
            *(if pages { &mut sheet.seen } else { &mut sheet.scroll }) = to;
        }
        self.print_changed();
        if let Some((x, y)) = over {
            self.print_hover(x, y);
        }
    }

    /// The mouse is no longer the sheet's.
    pub(super) fn print_let_go(&mut self) {
        self.print.held = None;
        self.print.knob.cancel();
        if let Some(sheet) = self.print.sheet.as_mut()
            && (sheet.pressed.take().is_some() | sheet.grip.take().is_some())
        {
            self.print_changed();
        }
    }

    pub(super) fn print_cursor(&self) -> Option<WinCursor> {
        let sheet = self.print.sheet.as_ref().filter(|_| self.print_answers())?;
        Some(if sheet.lit.is_some_and(Part::is_field) && sheet.pressed.is_none() { WinCursor::Text } else { WinCursor::Arrow })
    }

    /// `x` of the window in the pixels the sheet is drawn in.
    pub(super) fn in_print(&self, x: f32) -> f32 {
        x - self.print.corner().map_or(0.0, |corner| corner.0)
    }

    /// Something of the sheet was clicked, or the keys used it.
    fn use_print(&mut self, window: &mut MakoAppWindow, part: Part) {
        let t = sonari_strings_in(self.lang);
        let Some(sheet) = self.print.sheet.as_mut() else {
            return;
        };
        if part == Part::Cancel {
            return self.end_print(window, None);
        }
        if !sheet.rests() {
            return;
        }
        match part {
            Part::Print => return self.send_print(window),
            Part::Pdf => return self.save_print(window),
            Part::Page(page) => sheet.mark(page),
            // A side with more of them goes or not by its pages: there it only comes in sight.
            Part::Side(_) => {}
            Part::All => sheet.pages = Pages::All,
            Part::Range => {
                sheet.pages = sheet.range();
                sheet.focus_on(Some(Part::From), t);
            }
            Part::Marked => sheet.mark_all(),
            Part::Colour => {
                self.print.knob.begin(part, sheet.in_colour());
                sheet.colour = Some(!sheet.in_colour());
            }
            Part::Upright | Part::Sideways => sheet.landscape = Some(part == Part::Sideways),
            Part::Fold(section) => {
                let open = &mut sheet.open[section as usize];
                *open = !*open;
            }
            Part::Backgrounds => sheet.backgrounds = !sheet.backgrounds,
            Part::Headers => sheet.headers = !sheet.headers,
            Part::Collate => {
                self.print.knob.begin(part, sheet.collate);
                sheet.collate = !sheet.collate;
            }
            Part::Printer | Part::Choices | Part::Sides | Part::Paper | Part::PerSheet | Part::Which | Part::PdfMore => return self.open_print_menu(part),
            Part::Copies | Part::From | Part::To | Part::Scale | Part::Arrow(..) | Part::Cancel => {}
        }
        if !matches!(part, Part::Fold(_)) {
            sheet.stage = Stage::Choosing;
        }
        self.print_changed();
    }

    fn open_print_menu(&mut self, part: Part) {
        let t = sonari_strings_in(self.lang);
        let last = self.prefs.settings.printing.last.is_some();
        let Some(sheet) = &self.print.sheet else {
            return;
        };
        let Some(at) = sheet.geom.as_ref().and_then(|geom| geom.in_window(part)) else {
            return;
        };
        let mut menu = Builder::default();
        let mut choice = |words: &str, pick: Pick, on: bool, can: bool| {
            menu.item_with(words, GlassMenuIcon::None, None, Action::Printing(pick), on, can);
        };
        match part {
            Part::Printer => {
                for (n, printer) in sheet.printers.iter().flatten().enumerate() {
                    let words = if printer.offline { fill(t.print_offline, &[&printer.name]) } else { printer.name.clone() };
                    choice(&words, Pick::Printer(n), sheet.printer.as_ref() == Some(&printer.name), true);
                }
                menu.separator().item(t.print_add_printer, GlassMenuIcon::None, None, Action::Printing(Pick::Another)).item(t.print_system, GlassMenuIcon::None, None, Action::Printing(Pick::Windows));
            }
            Part::Choices => {
                choice(t.print_usual, Pick::Choices(false), !sheet.as_last, true);
                choice(t.print_last, Pick::Choices(true), sheet.as_last, last);
            }
            Part::Sides => {
                for sides in [Sides::One, Sides::Book, Sides::Notepad] {
                    choice(sides_word(sides, t), Pick::Sides(sides), sheet.on_sides() == sides, true);
                }
            }
            Part::Paper => {
                let on = sheet.on_paper();
                for (paper, name) in sheet.papers() {
                    let (name, size) = paper_words(paper, name.as_deref(), t);
                    choice(&format!("{name}\u{2003}{size}"), Pick::Paper(paper), paper == on, true);
                }
            }
            Part::PerSheet => {
                for pages in PER_SHEET {
                    choice(&per_sheet_word(pages, t), Pick::PerSheet(pages), sheet.per_sheet == pages, true);
                }
            }
            Part::Which => {
                for which in [Which::All, Which::Odd, Which::Even] {
                    choice(which_word(which, t), Pick::Which(which), sheet.which == which, true);
                }
            }
            Part::PdfMore => {
                menu.item(t.print_save_pdf, GlassMenuIcon::None, None, Action::Printing(Pick::Save)).item(t.page_pdf, GlassMenuIcon::None, None, Action::Printing(Pick::Whole));
            }
            _ => return,
        }
        self.menu_below(at, menu);
    }

    pub(super) fn print_picked(&mut self, window: &mut MakoAppWindow, pick: Pick) {
        let t = sonari_strings_in(self.lang);
        let last = self.prefs.settings.printing.last.clone();
        let Some(sheet) = self.print.sheet.as_mut().filter(|sheet| sheet.rests()) else {
            return;
        };
        sheet.stage = Stage::Choosing;
        match pick {
            Pick::Printer(n) => {
                if let Some(printer) = sheet.printers.as_ref().and_then(|list| list.get(n)) {
                    sheet.printer = Some(printer.name.clone());
                    // One that did not answer before is asked again.
                    sheet.able.retain(|_, able| able.is_some());
                    self.print.asking = None;
                }
                self.hear_printers(window.wake_handle());
            }
            Pick::Another => opener::open("ms-settings:printers"),
            Pick::Windows => {
                let (told, printer, count) = (Reply::default(), sheet.printer.clone(), sheet.count);
                self.print.system = Some(told.clone());
                dialogs::ask(window.hwnd(), window.wake_handle(), move |owner| told.set(print_windows::show(owner, printer.as_deref(), count)));
            }
            Pick::Choices(again) => sheet.choose_all(last.as_ref().filter(|_| again), t),
            Pick::Sides(sides) => sheet.sides = Some(sides),
            Pick::Paper(paper) => sheet.paper = Some(paper),
            Pick::PerSheet(pages) => {
                (sheet.per_sheet, sheet.seen) = (pages, 0.0);
            }
            Pick::Which(which) => sheet.which = which,
            Pick::Save => self.save_print(window),
            Pick::Whole => {
                self.end_print(window, None);
                self.take_page(window, Kind::Pdf);
            }
        }
        self.print_changed();
    }

    /// A key with the sheet open. False for a command that is not about this window.
    pub(super) fn print_key(&mut self, window: &mut MakoAppWindow, key: u16, mods: WinModifiers) -> bool {
        if !self.print_answers() {
            return false;
        }
        let t = sonari_strings_in(self.lang);
        let Some(sheet) = self.print.sheet.as_mut() else {
            return false;
        };
        match key {
            vk::ESCAPE => {
                self.end_print(window, None);
                return true;
            }
            vk::ENTER => {
                self.send_print(window);
                return true;
            }
            vk::TAB if !mods.ctrl => {
                let stops = sheet.geom.as_ref().map(|geom| geom.stops(sheet)).unwrap_or_default();
                let now = sheet.focus.and_then(|part| stops.iter().position(|stop| *stop == part || is_page(part) && is_page(*stop)));
                let count = stops.len().max(1);
                let to = match (now, mods.shift) {
                    (Some(at), false) => (at + 1) % count,
                    (Some(at), true) => (at + count - 1) % count,
                    (None, false) => 0,
                    (None, true) => count - 1,
                };
                self.focus_print(stops.get(to).copied());
                return true;
            }
            _ => {}
        }
        let focus = sheet.focus;
        if let Some(part) = focus.filter(|part| part.is_field() && sheet.rests()) {
            if matches!(key, vk::UP | vk::DOWN) && matches!(part, Part::Copies | Part::Scale) {
                sheet.step(part == Part::Copies, key == vk::UP, t);
                self.print_typed();
                return true;
            }
            let event = sheet.typed_in().map(|field| field.key(to_ui_key(key), to_ui_modifiers(mods), &mut SystemClipboard));
            if event.is_some_and(|event| event != FieldEvent::Ignored) {
                if event == Some(FieldEvent::Edited) {
                    sheet.typed();
                    self.print_typed();
                }
                self.print_changed();
                return true;
            }
        }
        if let Some(command) = super::command_for(key, mods) {
            // The window waits for the sheet, as on a Mac; other windows do not.
            return !matches!(command, Command::NewWindow | Command::NewPrivateWindow);
        }
        let tall = sheet.geom.as_ref().map_or(0.0, |geom| geom.preview.height * 0.9);
        match (key, focus) {
            (vk::SPACE, Some(part)) => self.use_print(window, part),
            (vk::UP | vk::DOWN | vk::LEFT | vk::RIGHT, Some(part)) => self.print_arrow(window, part, matches!(key, vk::DOWN | vk::RIGHT)),
            (vk::PAGE_UP, _) => self.see_print(-tall),
            (vk::PAGE_DOWN, _) => self.see_print(tall),
            (vk::HOME, _) => self.see_print(f32::MIN),
            (vk::END, _) => self.see_print(f32::MAX),
            _ => {}
        }
        true
    }

    /// The pages of the preview go by so much.
    fn see_print(&mut self, by: f32) {
        self.glide_by(Scrolls::PrintPages, by);
    }

    /// An arrow key on something that is no field.
    fn print_arrow(&mut self, window: &mut MakoAppWindow, part: Part, on: bool) {
        let count = self.print.sheet.as_ref().map_or(0, |sheet| sheet.geom.as_ref().map_or(0, |geom| geom.sides.len() as u32));
        let beside = |n: u32| if on { (n + 1).min(count) } else { n.saturating_sub(1).max(1) };
        let to = match part {
            Part::Page(n) => Part::Page(beside(n)),
            Part::Side(n) => Part::Side(beside(n)),
            // The next of the round marks is the one that is on.
            Part::All | Part::Range | Part::Marked => {
                let group = [Part::All, Part::Range, Part::Marked];
                let at = group.iter().position(|other| *other == part).unwrap_or(0);
                group[(at + if on { 1 } else { 2 }) % 3]
            }
            Part::Upright => Part::Sideways,
            Part::Sideways => Part::Upright,
            Part::Printer | Part::Choices | Part::Sides | Part::Paper | Part::PerSheet | Part::Which | Part::PdfMore => return self.use_print(window, part),
            Part::Fold(section) => {
                let is_open = self.print.sheet.as_ref().is_some_and(|sheet| sheet.open[section as usize]);
                if is_open != on {
                    self.use_print(window, part);
                }
                return;
            }
            _ => return,
        };
        if !is_page(to) {
            self.use_print(window, to);
        }
        self.focus_print(Some(to));
    }

    /// The keys go to `part`, which comes in sight.
    fn focus_print(&mut self, part: Option<Part>) {
        let (s, t) = (self.scale, sonari_strings_in(self.lang));
        self.print.by_keys = true;
        if let Some(sheet) = self.print.sheet.as_mut() {
            sheet.focus_on(part, t);
            if let Some((scroll, seen)) = part.zip(sheet.geom.as_ref()).map(|(part, geom)| geom.scroll_to(part, (sheet.scroll, sheet.seen), s)) {
                (sheet.scroll, sheet.seen) = (scroll, seen);
            }
        }
        self.print_changed();
    }

    /// A letter with the sheet open. True when it is the sheet's.
    pub(super) fn print_char(&mut self, ch: char) -> bool {
        if !self.print_answers() {
            return false;
        }
        // A number has no letters; with the sign of a scale it is the same number.
        if ch.is_ascii_digit() || ch == '%' {
            let Some(sheet) = self.print.sheet.as_mut().filter(|sheet| sheet.rests()) else {
                return true;
            };
            if sheet.typed_in().is_some_and(|field| field.char(ch) == FieldEvent::Edited) {
                sheet.typed();
                self.print_typed();
            }
        }
        true
    }
}

fn is_page(part: Part) -> bool {
    matches!(part, Part::Page(_) | Part::Side(_))
}

/// Writes the file whole or not at all. How large it is.
fn write(path: &Path, pdf: &[u8]) -> Option<u64> {
    let unfinished = whole_page::unfinished(path);
    let done = std::fs::write(&unfinished, pdf).and_then(|()| std::fs::rename(&unfinished, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&unfinished);
    }
    done.ok().map(|()| pdf.len() as u64)
}

#[cfg(test)]
mod tests {
    use shell_core::i18n::Language;

    use super::*;

    #[test]
    fn at_rest_the_sheet_asks_for_no_frames() {
        let mut press = Press::default();
        assert!(!press.moving(), "it is closed");
        press.sheet = Some(Sheet::new(1, &Printing::default(), Paper::A4, sonari_strings_in(Language::EnUs)));
        assert!(!press.moving());
        press.typed_at = Some(Instant::now());
        assert!(press.moving(), "the pages wait for the rest of the number");
        press.typed_at = None;
        press.knob.begin(Part::Colour, true);
        assert!(press.moving());
        let mut now = Instant::now();
        for _ in 0..400 {
            now += std::time::Duration::from_millis(8);
            press.knob.step(now, Some(false));
        }
        assert!(!press.moving(), "the switch got there");
    }

    #[test]
    fn a_file_is_there_whole_or_not_at_all() {
        let folder = std::env::temp_dir().join(format!("sonari-print-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        let path = folder.join("a page.pdf");
        std::fs::write(&path, b"old").expect("the one before");
        assert_eq!(write(&path, b"%PDF-new"), Some(8));
        assert_eq!(std::fs::read(&path).expect("there"), b"%PDF-new");
        assert_eq!(write(&folder.join("nowhere").join("a.pdf"), b"x"), None);
        assert_eq!(std::fs::read_dir(&folder).expect("listed").count(), 1, "nothing is left of it");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
