//! What the window does with the pointer, the keyboard and what is found out, but for the window
//! itself: a test can have all of this without opening one.

use std::path::{Path, PathBuf};
use std::time::Instant;

use finder_core::picker::is_valid_windows_filename;
use finder_core::{FileEntry, TagColor, TagStore};
use mako_ui::RectF;
use mako_ui::motion::SmoothScroller;
use mako_ui::widgets::button::ButtonPhysics;
use mako_ui::widgets::text_field::{FieldEvent, TextField};
use shell_core::i18n::{active_language, desktop_strings, fill, finder_strings, ui_strings};
use shell_ports::FilesystemPort;
use shell_ui::{GlassMenuEntry, GlassMenuIcon};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY, FILE_FLAGS_AND_ATTRIBUTES};

use super::facts::{FileId, Found, Info, Size, Teller, entry_of, place_of, set_flag};
use super::glide::{Folds, Glide};
use super::layout::{BAR, Deed, LINE, Line, SMALL, Section, Sheet, Shown, What, letters, whole};
use super::paint::{Marks, Painter, comment_start, name_room};
use super::permissions::{self, Access, Kept, Privilege, Rule};
use super::icon;
use crate::app_kit::clipboard::SystemClipboard;
use crate::app_kit::input::{to_ui_key, to_ui_modifiers};
use crate::app_window::{WinModifiers, vk};
use crate::desktop::shell_open;
use crate::finder_fs::Win32Filesystem;

/// More than any comment.
const MOST_LETTERS: usize = 4000;
/// Of a file's name, and of a disk's.
const MOST_OF_A_NAME: usize = 255;
const MOST_OF_A_DISK: usize = 32;
/// The pixels of the small icon that is copied.
const ICON_COPIED: u32 = 256;

/// A menu or a question the window has to open, and what the answer is for.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Ask {
    Tags,
    Programs,
    Privilege(usize),
    People,
    Rights,
    /// Whether the file may be called so, with another extension.
    Extension(String),
    Apply,
    /// What to do with a text, at this place of the window, and whether there is one to paste.
    Words { of: Deed, at: (f32, f32), paste: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Answer {
    /// A row of the menu, from 1.
    Row(u32),
    Yes(bool),
}

/// What a question says: its title, its text, and its two buttons.
pub(super) type Question = [String; 4];

/// What became of a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Ignored,
    Done,
    Close,
}

/// How tall the person has the window.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) enum Held {
    /// As tall as what it says.
    #[default]
    Free,
    /// No taller than this, so it scrolls.
    AtMost(f32),
    AtLeast(f32),
}

pub(super) struct View {
    pub(super) info: Info,
    pub(super) sheet: Sheet,
    pub(super) folds: Folds,
    pub(super) open: [bool; Section::ALL.len()],
    pub(super) painter: Painter,
    pub(super) scroller: SmoothScroller,
    pub(super) marks: Marks,
    pub(super) buttons: ButtonPhysics<Deed>,
    pub(super) hovered: Option<Deed>,
    pressed: Option<Deed>,
    /// The text the pointer is held down in.
    dragged: Option<Deed>,
    pub(super) name: TextField,
    pub(super) comment: TextField,
    /// Whether the comment was changed since it was kept.
    comment_changed: bool,
    /// One of the facts being selected, and what it says.
    words: Option<(&'static str, TextField)>,
    pub(super) rules: Vec<Rule>,
    /// Those who were left with no access here: they stay in sight, to be given it again.
    emptied: Vec<Rule>,
    /// How each file was before anything was changed here.
    kept: Vec<(PathBuf, Kept)>,
    people: Vec<Rule>,
    pub(super) trouble: Option<(Section, String)>,
    pub(super) size: (usize, usize),
    pub(super) held: Held,
    /// How it was held before, for the green Marble to go back to.
    held_before: Held,
    /// From one of those to the other.
    zoom: Glide,
    pub(super) now: Instant,
    pub(super) teller: Teller,
    ids: Vec<Option<FileId>>,
    tags_path: PathBuf,
    state_path: PathBuf,
    /// Lets the Finder know that something of a file was changed.
    tell_finder: fn(),
    pub(super) ask: Option<Ask>,
    /// There is nothing left to tell of.
    pub(super) gone: bool,
    /// Windows was asked what opens the file, and may have another answer now.
    pub(super) asked_windows: bool,
}

/// Where what outlives the window is kept.
pub(super) struct Shelf {
    pub(super) tags: PathBuf,
    pub(super) state: PathBuf,
    pub(super) tell_finder: fn(),
}

/// The sections that were open the last time: all but two, the first.
fn sections_open(state: &Path) -> [bool; Section::ALL.len()] {
    let closed = std::fs::read(state).ok().and_then(|text| serde_json::from_slice::<serde_json::Value>(&text).ok());
    let closed: Option<Vec<String>> = closed
        .and_then(|value| Some(value.get("closed")?.as_array()?.iter().filter_map(|one| Some(one.as_str()?.to_owned())).collect()));
    let closed = closed.unwrap_or_else(|| [Section::Comments, Section::Sharing].map(|one| one.key().to_owned()).to_vec());
    Section::ALL.map(|section| !closed.iter().any(|one| one == section.key()))
}

impl View {
    pub(super) fn new(info: Info, painter: Painter, size: (usize, usize), teller: Teller, shelf: Shelf) -> Self {
        let name = TextField::new("", if info.disk.is_some() { MOST_OF_A_DISK } else { MOST_OF_A_NAME });
        let ids = info.entries.iter().map(|entry| FileId::of(&entry.path)).collect();
        let mut view = Self {
            info,
            sheet: Sheet::default(),
            folds: Folds::default(),
            open: sections_open(&shelf.state),
            painter,
            scroller: SmoothScroller::new(),
            marks: Marks::default(),
            buttons: ButtonPhysics::default(),
            hovered: None,
            pressed: None,
            dragged: None,
            name,
            comment: TextField::with_lines("", MOST_LETTERS),
            comment_changed: false,
            words: None,
            rules: Vec::new(),
            emptied: Vec::new(),
            kept: Vec::new(),
            people: Vec::new(),
            trouble: None,
            size,
            held: Held::Free,
            held_before: Held::Free,
            zoom: Glide::default(),
            now: Instant::now(),
            teller,
            ids,
            tags_path: shelf.tags,
            state_path: shelf.state,
            tell_finder: shelf.tell_finder,
            ask: None,
            gone: false,
            asked_windows: false,
        };
        view.name.set_text(&view.name_now());
        view.comment.set_text(&view.comment_kept());
        view.lay_out(true);
        view
    }

    pub(super) fn set_reduced_motion(&mut self, reduced: bool) {
        self.folds.reduced = reduced;
        self.scroller.set_reduced_motion(reduced);
        self.buttons.set_reduced_motion(reduced);
    }

    fn scale(&self) -> f32 {
        self.painter.scale
    }

    pub(super) fn bar(&self) -> f32 {
        whole(BAR, self.scale())
    }

    /// How tall all there is to say is now, with its sections on their way.
    pub(super) fn content(&self) -> f32 {
        self.sheet.height(|section| self.folds.height(section, self.now), self.scale())
    }

    fn natural(&self, held: Held) -> f32 {
        let all = self.bar() + self.content();
        match held {
            Held::Free => all,
            Held::AtMost(height) => all.min(height),
            Held::AtLeast(height) => all.max(height),
        }
    }

    /// How tall the window is to be now, where there is room for it.
    pub(super) fn wanted(&self) -> f32 {
        self.natural(self.held) + self.zoom.at(self.now)
    }

    /// The person made the window this size.
    pub(super) fn held_at(&mut self, height: f32) {
        self.zoom.jump(0.0);
        self.held_before = Held::Free;
        let all = self.natural(Held::Free).round();
        self.held = if height < all {
            Held::AtMost(height)
        } else if height > all {
            Held::AtLeast(height)
        } else {
            Held::Free
        };
    }

    /// The green Marble: as tall as what it says, or as the person had it.
    pub(super) fn zoom_window(&mut self) {
        let before = self.wanted();
        std::mem::swap(&mut self.held, &mut self.held_before);
        let from = before - self.natural(self.held);
        self.zoom.jump(from);
        if self.folds.reduced {
            self.zoom.jump(0.0);
        } else {
            self.zoom.move_to(0.0, self.scale(), self.now);
        }
    }

    /// Lays everything out again, after anything it says has changed. `at_once` when the sections
    /// are not to be seen growing.
    pub(super) fn lay_out(&mut self, at_once: bool) {
        let shown = Shown {
            open: &self.open,
            comment: self.comment.text(),
            rules: &self.rules,
            trouble: self.trouble.as_ref(),
        };
        let (width, s) = (self.size.0 as f32, self.scale());
        self.sheet = Sheet::of(&self.info, &shown, &mut self.painter.text, width, s);
        self.folds.aim(&self.sheet.targets(), s, self.now, at_once);
        let there = |deed: Deed| self.stops().contains(&deed);
        self.marks.focused = self.marks.focused.filter(|deed| there(*deed) || matches!(deed, Deed::Icon));
        self.marks.person = self.marks.person.filter(|n| *n < self.rules.len());
        self.set_bounds();
    }

    pub(super) fn set_bounds(&mut self) {
        let view = (self.size.1 as f32 - self.bar()).max(1.0);
        self.scroller.set_bounds(self.content(), view);
    }

    /// Goes on with what moves; returns whether anything still does.
    pub(super) fn step(&mut self) -> bool {
        let folds = self.folds.step(self.now);
        folds | self.zoom.step(self.now) | self.scroller.is_animating() | self.buttons.is_moving()
    }

    fn place_of_part(&self, n: usize) -> (f32, f32) {
        let places = self.sheet.places(|section| self.folds.height(section, self.now), self.scale());
        let (y, tall) = places[n];
        (y + self.bar() - self.scroller.offset().round(), tall)
    }

    pub(super) fn deed_at(&self, x: f32, y: f32) -> Option<Deed> {
        if y < self.bar() {
            return None;
        }
        self.sheet.parts.iter().enumerate().find_map(|(n, part)| {
            let (top, tall) = self.place_of_part(n);
            let inside = y >= top && y < top + tall;
            let hit = |(_, rect): &&(Deed, RectF)| rect.contains(x, y - top);
            part.deeds.iter().filter(|_| inside).find(hit).map(|(deed, _)| *deed)
        })
    }

    /// Where `deed` is in the window now.
    pub(super) fn rect_of(&self, deed: Deed) -> Option<RectF> {
        self.sheet.parts.iter().enumerate().find_map(|(n, part)| {
            let (_, rect) = part.deeds.iter().find(|(one, _)| *one == deed)?;
            Some(RectF { y: rect.y + self.place_of_part(n).0, ..*rect })
        })
    }

    /// The lines of a text, and where the first starts in the window.
    fn lines_of(&self, deed: Deed) -> Option<(Vec<Line>, (f32, f32))> {
        self.sheet.parts.iter().enumerate().find_map(|(n, part)| {
            part.items.iter().find_map(|item| {
                let rect = RectF { y: item.rect.y + self.place_of_part(n).0, ..item.rect };
                match (&item.what, deed) {
                    (What::Fact(label, x, lines), Deed::Value(of)) if *label == of => {
                        Some((lines.clone(), (*x, rect.y)))
                    }
                    (What::Comments(lines), Deed::Comments) => {
                        Some((lines.clone(), comment_start(rect, self.scale())))
                    }
                    _ => None,
                }
            })
        })
    }

    /// The place in the text of `deed` that is nearest to a point.
    fn letter_at(&mut self, deed: Deed, x: f32, y: f32) -> usize {
        let s = self.scale();
        if deed == Deed::Name {
            let Some(rect) = self.rect_of(deed) else { return 0 };
            let style = self.painter.name_style();
            return self.name.index_at(&mut self.painter.text, name_room(rect, s), x, &style);
        }
        let Some((lines, (left, top))) = self.lines_of(deed) else { return 0 };
        let n = ((y - top) / whole(LINE, s)).floor().max(0.0) as usize;
        self.letter_in(&lines[n.min(lines.len() - 1)], x - left)
    }

    /// The place in the text that is nearest to `x` in one of its lines.
    fn letter_in(&mut self, (start, line): &Line, x: f32) -> usize {
        let px = letters(SMALL, self.scale());
        let edges = self.painter.text.measure_char_offsets(line, mako_ui::FontFace::Regular, px);
        let far = |n: &usize| (edges[*n] - x).abs();
        let nearest = (0..edges.len()).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(0);
        start + nearest
    }

    /// Whether it can be done now.
    fn is_on(&self, deed: Deed) -> bool {
        let access = self.info.access.as_ref();
        let may_change = access.is_some_and(|access| access.may_change);
        match deed {
            Deed::ChangeAll => self.info.opens_apart(),
            Deed::Programs => !self.info.programs.is_empty(),
            Deed::Add | Deed::Choose(_) => may_change,
            Deed::Remove => may_change && self.marks.person.is_some(),
            Deed::Rights | Deed::Padlock => access.is_some(),
            Deed::Name => self.info.locked != Some(true),
            Deed::Icon => self.info.only().is_some(),
            _ => true,
        }
    }

    /// What Tab goes through, from the top.
    fn stops(&self) -> Vec<Deed> {
        let open = |part: &&super::layout::Part| part.open;
        let mut stops = Vec::new();
        for part in &self.sheet.parts {
            let shut = !open(&part);
            let these = part.deeds.iter().map(|(deed, _)| *deed);
            stops.extend(these.filter(|deed| {
                deed.takes_keys() && self.is_on(*deed) && (!shut || matches!(deed, Deed::Fold(_)))
            }));
        }
        stops
    }

    /// Moves the focus; what was being written where it was is kept.
    pub(super) fn focus(&mut self, deed: Option<Deed>, by_key: bool) {
        let before = std::mem::replace(&mut self.marks.focused, deed);
        self.marks.ring = by_key;
        if before != deed {
            match before {
                Some(Deed::Name) => self.keep_name(),
                Some(Deed::Comments) => self.keep_comment(),
                _ => {}
            }
            if let Some(Deed::Name) = deed {
                // All of it but how it ends, as when a file is renamed.
                let stem = self.name.text().rfind('.').filter(|_| self.is_file()).filter(|at| *at > 0);
                let stem = stem.map_or(self.name.len(), |at| self.name.text()[..at].chars().count());
                self.name.select_range(0, stem);
            }
        }
        if let (Some(deed), true) = (deed, by_key) {
            self.words = None;
            if let Deed::Choose(n) = deed {
                self.marks.person = Some(n);
            }
            self.reveal(deed);
        }
    }

    fn reveal(&mut self, deed: Deed) {
        let Some(rect) = self.rect_of(deed) else { return };
        let (view, s) = (self.size.1 as f32 - self.bar(), self.scale());
        let y = rect.y - self.bar() + self.scroller.offset().round();
        self.scroller.ensure_visible(y - 8.0 * s, y + rect.height + 8.0 * s, view);
    }

    fn is_file(&self) -> bool {
        self.info.only().is_some_and(|entry| !entry.is_dir)
    }

    /// What the field of the name says when nothing is being written.
    fn name_now(&self) -> String {
        match (&self.info.disk, self.info.only()) {
            (Some(disk), _) => disk.label.clone(),
            (None, Some(entry)) => entry.name.clone(),
            (None, None) => String::new(),
        }
    }

    fn comment_kept(&self) -> String {
        let store = TagStore::load_or_default(&self.tags_path);
        self.info.only().map(|entry| store.comment_for(&entry.path).to_owned()).unwrap_or_default()
    }

    fn denied(&self) -> String {
        fill(finder_strings().access_denied, &[&self.info.name()])
    }

    /// Says what went wrong, in the section it is of.
    fn complain(&mut self, section: Section, why: String) {
        self.open[section as usize] = true;
        self.trouble = Some((section, why));
    }

    /// Changes what is kept of the files beside them, and lets the Finder know.
    fn keep(&mut self, change: impl FnOnce(&mut TagStore, &[PathBuf])) {
        let mut store = TagStore::load_or_default(&self.tags_path);
        change(&mut store, &self.info.paths());
        if store.save(&self.tags_path).is_ok() {
            self.info.read_tags(&store);
            (self.tell_finder)();
        } else {
            self.complain(Section::General, self.denied());
        }
    }

    pub(super) fn keep_comment(&mut self) {
        if std::mem::take(&mut self.comment_changed) {
            let comment = self.comment.text().to_owned();
            self.keep(|store, paths| paths.iter().for_each(|path| store.set_comment(path, &comment)));
        }
    }

    fn keep_name(&mut self) {
        let (old, new) = (self.name_now(), self.name.text().trim().to_owned());
        if new == old {
            return self.name.set_text(&old);
        }
        let is_disk = self.info.disk.is_some();
        // A disk may have no name; what a file cannot be called, a disk cannot either.
        if !(is_valid_windows_filename(&new) || is_disk && new.is_empty()) {
            self.name.set_text(&old);
            return self.complain(Section::Name, finder_strings().picker_invalid_name.to_owned());
        }
        let (was, is) = (extension(&old), extension(&new));
        if self.is_file() && !was.is_empty() && !was.eq_ignore_ascii_case(&is) {
            self.ask = Some(Ask::Extension(new));
        } else {
            self.rename(&new);
        }
    }

    fn rename(&mut self, new: &str) {
        let Some(from) = self.info.only().map(|entry| entry.path.clone()) else { return };
        if self.info.disk.is_some() {
            let (new, Some(wake)) = (new.to_owned(), self.teller.window.get().copied()) else { return };
            // Windows may ask an administrator first.
            return self.teller.aside("mako-info-name", move |teller| {
                if let Err(why) = crate::disks::rename(&from, &new, wake) {
                    teller.say(Found::Trouble(Section::Name, why));
                }
                teller.say(Found::Around);
            });
        }
        let to = from.with_file_name(new);
        match crate::desktop::files::give_name(&from, &to) {
            Ok(()) => {
                self.keep(|store, _| store.update_path(&from, &to));
                self.is_now(vec![to]);
            }
            Err(why) => self.complain(Section::Name, why),
        }
        self.name.set_text(&self.name_now());
    }

    /// The files are at `paths` now.
    fn is_now(&mut self, paths: Vec<PathBuf>) {
        let kinds = |info: &Info| info.entries.iter().map(|entry| entry.extension.clone()).collect::<Vec<_>>();
        let before = (kinds(&self.info), self.info.entries[0].path.parent().map(Path::to_path_buf));
        self.info.entries = paths.iter().map(|path| entry_of(path)).collect();
        self.info.refresh(&self.tags_path);
        if before.1.as_deref() != self.info.entries[0].path.parent() {
            let disks = Win32Filesystem.list_drives().unwrap_or_default();
            self.info.place = place_of(&self.info.entries[0].path, &disks);
        }
        if before.0 != kinds(&self.info) {
            self.look_anew();
        }
    }

    /// Reads all that takes time again: it is of another kind now, or told in another language.
    pub(super) fn look_anew(&mut self) {
        let info = &mut self.info;
        (info.icon, info.picture, info.natural) = (None, None, None);
        (info.more, info.version, info.programs) = (Vec::new(), Vec::new(), Vec::new());
        info.program_icon = None;
        self.teller.look(&self.info, picture_side(self.scale()));
    }

    /// Does what a press on `deed` does, or a key while it has the focus.
    pub(super) fn act(&mut self, deed: Deed, all: bool) {
        if !self.is_on(deed) {
            return;
        }
        self.trouble = None;
        let first = self.info.entries[0].path.clone();
        match deed {
            Deed::Fold(section) => {
                let open = !self.open[section as usize];
                if all {
                    self.open = [open; Section::ALL.len()];
                } else {
                    self.open[section as usize] = open;
                }
                self.keep_open();
            }
            Deed::Lock => self.set(FILE_ATTRIBUTE_READONLY, self.info.locked != Some(true)),
            Deed::Hide => self.set(FILE_ATTRIBUTE_HIDDEN, self.info.hidden != Some(true)),
            Deed::Tags => self.ask = Some(Ask::Tags),
            Deed::Programs => self.ask = Some(Ask::Programs),
            Deed::ChangeAll => self.ask_windows(),
            Deed::Choose(n) => {
                self.marks.person = Some(n);
                self.ask = Some(Ask::Privilege(n));
            }
            Deed::Add => self.ask = Some(Ask::People),
            Deed::Remove => {
                if let Some(n) = self.marks.person {
                    self.give(n, None);
                }
            }
            Deed::Rights => self.ask = Some(Ask::Rights),
            Deed::Padlock => shell_open::show_properties(&first),
            Deed::Icon | Deed::Name | Deed::Comments | Deed::Value(_) | Deed::Person(_) => {}
        }
        if matches!(deed, Deed::Lock | Deed::Hide) {
            self.buttons.kick(deed);
        }
        self.lay_out(false);
    }

    /// Which program opens all files of a kind is for the person to say to Windows: no other
    /// program may set it.
    fn ask_windows(&mut self) {
        shell_open::open_with_other(&self.info.entries[0].path);
        self.asked_windows = true;
    }

    fn keep_open(&self) {
        let closed = Section::ALL.into_iter().filter(|section| !self.open[*section as usize]);
        let closed: Vec<&str> = closed.map(Section::key).collect();
        let _ = std::fs::write(&self.state_path, serde_json::json!({ "closed": closed }).to_string());
    }

    /// Then shows what is so by now, which is what Windows let be changed.
    fn set(&mut self, flag: FILE_FLAGS_AND_ATTRIBUTES, on: bool) {
        // Each of them, whatever became of the one before.
        let failed = self.info.paths().iter().filter(|path| !set_flag(path, flag, on)).count();
        self.info.refresh(&self.tags_path);
        if failed > 0 {
            self.complain(Section::General, self.denied());
        }
        (self.tell_finder)();
    }

    /// Gives someone of the table another privilege, or takes them off it.
    fn give(&mut self, n: usize, to: Option<Privilege>) {
        let Some(rule) = self.rules.get_mut(n) else { return };
        let who = rule.who.clone();
        self.emptied.retain(|one| one.who != who);
        match to {
            Some(privilege) => {
                rule.privilege = privilege;
                if privilege == Privilege::Nothing {
                    self.emptied.push(rule.clone());
                }
            }
            None => drop(self.rules.remove(n)),
        }
        self.change_access(who, to);
    }

    fn change_access(&mut self, who: permissions::Sid, to: Option<Privilege>) {
        let paths = self.info.paths();
        if self.kept.is_empty() {
            self.kept = paths.iter().filter_map(|path| Some((path.clone(), Kept::of(path)?))).collect();
        }
        let denied = self.denied();
        self.teller.aside("mako-info-access", move |teller| {
            if !permissions::change(&paths, &who, to) {
                teller.say(Found::Trouble(Section::Sharing, denied));
            }
            teller.say(Found::Access(permissions::read_all(&paths)));
        });
    }

    fn revert_access(&mut self) {
        let done = std::mem::take(&mut self.kept).iter().fold(true, |done, (path, kept)| kept.put(path) && done);
        self.emptied.clear();
        if !done {
            self.complain(Section::Sharing, self.denied());
        }
        self.teller.read_access(self.info.paths());
    }

    fn apply_access(&self) {
        let Some(folder) = self.info.only().map(|entry| entry.path.clone()) else { return };
        let denied = self.denied();
        self.teller.aside("mako-info-apply", move |teller| {
            if !permissions::apply_inside(&folder) {
                teller.say(Found::Trouble(Section::Sharing, denied));
            }
        });
    }

    /// Whether what it is about can be given an icon: Windows keeps one only for a folder.
    fn takes_an_icon(&self) -> bool {
        self.info.disk.is_none() && self.info.only().is_some_and(|entry| entry.is_dir)
    }

    /// Makes the picture that `read` finds, if it does, the folder's icon.
    fn change_icon(&mut self, read: impl FnOnce() -> Option<Vec<u8>> + Send + 'static) {
        let Some(folder) = self.info.only().map(|entry| entry.path.clone()).filter(|_| self.takes_an_icon()) else {
            return;
        };
        let (denied, tell_finder) = (self.denied(), self.tell_finder);
        self.teller.aside("mako-info-icon", move |teller| {
            let picture = read().and_then(|bytes| crate::custom_icons::read_picture(&bytes));
            let Some(picture) = picture else { return };
            if icon::give(&folder, &picture) {
                teller.say(Found::Icon(Some(picture)));
                tell_finder();
            } else {
                teller.say(Found::Trouble(Section::General, denied));
            }
        });
    }

    fn take_icon_away(&mut self) {
        let Some(folder) = self.info.only().map(|entry| entry.path.clone()) else { return };
        if self.takes_an_icon() && self.info.icon.is_some() {
            if icon::take_away(&folder) {
                self.info.icon = None;
                (self.tell_finder)();
            } else {
                self.complain(Section::General, self.denied());
            }
        }
    }

    /// Files are held over the window, or no longer.
    pub(super) fn files_over(&mut self, at: Option<(f32, f32)>) {
        let over = at.and_then(|(x, y)| self.deed_at(x, y)) == Some(Deed::Icon);
        self.marks.over_icon = over && self.takes_an_icon();
    }

    pub(super) fn files_dropped(&mut self, files: Vec<PathBuf>) {
        if std::mem::take(&mut self.marks.over_icon)
            && let Some(file) = files.into_iter().next()
        {
            self.change_icon(move || std::fs::read(file).ok());
        }
    }

    pub(super) fn press(&mut self, x: f32, y: f32, shift: bool) {
        let deed = self.deed_at(x, y);
        self.pressed = deed;
        self.buttons.set_pressed(deed.filter(|deed| self.is_on(*deed)));
        self.words = None;
        self.trouble = None;
        match deed {
            Some(field @ (Deed::Name | Deed::Comments)) if self.is_on(field) => {
                let was = self.marks.focused == Some(field);
                if !was {
                    self.focus(Some(field), false);
                }
                let at = self.letter_at(field, x, y);
                if let Some(text) = self.text_of(field) {
                    text.move_to(at, shift && was);
                }
                self.dragged = Some(field);
            }
            Some(value @ Deed::Value(label)) => {
                self.focus(None, false);
                let facts = self.info.general().into_iter().chain(self.info.details());
                let says = facts.into_iter().find(|(one, _)| *one == label).map(|(_, says)| says);
                self.words = Some((label, TextField::new(&says.unwrap_or_default(), usize::MAX)));
                let at = self.letter_at(value, x, y);
                if let Some(text) = self.text_of(value) {
                    text.move_to(at, false);
                }
                self.dragged = Some(value);
            }
            Some(Deed::Person(n) | Deed::Choose(n)) => {
                self.focus(None, false);
                self.marks.person = Some(n);
            }
            Some(deed @ (Deed::Tags | Deed::Icon)) if self.is_on(deed) => self.focus(Some(deed), false),
            _ => self.focus(None, false),
        }
        self.lay_out(false);
        // A chooser opens as soon as it is pressed.
        if let Some(chooser @ (Deed::Programs | Deed::Choose(_) | Deed::Rights)) = deed {
            self.lose_pointer();
            self.act(chooser, false);
        }
    }

    /// A second press in the same place: a word of a text, and another press of anything else.
    pub(super) fn press_twice(&mut self, x: f32, y: f32) {
        self.press(x, y, false);
        if let Some(deed) = self.dragged.take() {
            let at = self.letter_at(deed, x, y);
            if let Some(text) = self.text_of(deed) {
                text.select_word(at);
            }
        }
    }

    /// A press of the right button: the menu of the text there, for what is chosen in it or for the
    /// word under the pointer.
    pub(super) fn press_for_menu(&mut self, x: f32, y: f32) {
        let is_text = |deed: &Deed| deed.is_field() || matches!(deed, Deed::Value(_));
        let Some(deed) = self.deed_at(x, y).filter(|deed| is_text(deed) && self.is_on(*deed)) else { return };
        let was = match deed {
            Deed::Value(label) => self.words.as_ref().is_some_and(|(one, _)| *one == label),
            _ => self.marks.focused == Some(deed),
        };
        let at = if was { self.letter_at(deed, x, y) } else { 0 };
        let chosen = self.text_of(deed).and_then(|text| text.selection());
        if !was || !chosen.is_some_and(|(from, to)| (from..=to).contains(&at)) {
            self.press_twice(x, y);
        }
        self.lose_pointer();
        self.ask = Some(Ask::Words { of: deed, at: (x, y), paste: crate::clipboard::has_text() });
    }

    fn text_of(&mut self, deed: Deed) -> Option<&mut TextField> {
        match deed {
            Deed::Name => Some(&mut self.name),
            Deed::Comments => Some(&mut self.comment),
            Deed::Value(_) => self.words.as_mut().map(|(_, text)| text),
            _ => None,
        }
    }

    /// The pointer went to a place; returns whether anything looks different.
    pub(super) fn point(&mut self, at: Option<(f32, f32)>) -> bool {
        if let (Some(deed), Some((x, y))) = (self.dragged, at) {
            let letter = self.letter_at(deed, x, y);
            return self.text_of(deed).is_some_and(|text| text.move_to(letter, true));
        }
        self.hovered = at.and_then(|(x, y)| self.deed_at(x, y));
        let on = self.hovered.filter(|deed| self.is_on(*deed));
        // Held down, it is only pressed while the pointer is on it.
        let held = self.pressed.filter(|deed| Some(*deed) == on);
        self.buttons.set_pressed(held) | self.buttons.set_hovered(on)
    }

    pub(super) fn let_go(&mut self, x: f32, y: f32, all: bool) {
        self.dragged = None;
        self.buttons.set_pressed(None);
        let pressed = self.pressed.take();
        if let Some(deed) = pressed.filter(|deed| self.deed_at(x, y) == Some(*deed)) {
            self.act(deed, all);
        }
    }

    pub(super) fn lose_pointer(&mut self) {
        (self.pressed, self.dragged) = (None, None);
        self.buttons.set_pressed(None);
    }

    pub(super) fn letter(&mut self, letter: char) -> bool {
        match self.marks.focused {
            Some(field @ (Deed::Name | Deed::Comments)) => {
                let edited = self.text_of(field).is_some_and(|text| text.char(letter) == FieldEvent::Edited);
                if edited {
                    self.edited(field);
                }
                edited
            }
            // Writing in the field of the tags has them told, to choose from.
            Some(Deed::Tags) if !letter.is_control() && letter != ' ' => {
                self.act(Deed::Tags, false);
                true
            }
            _ => false,
        }
    }

    fn edited(&mut self, field: Deed) {
        self.trouble = None;
        if field == Deed::Comments {
            self.comment_changed = true;
        }
        self.lay_out(true);
        if field == Deed::Comments {
            self.reveal(field);
        }
    }

    /// Up and down between the lines of the comment.
    fn change_line(&mut self, by: isize, extend: bool) {
        let Some((lines, _)) = self.lines_of(Deed::Comments) else { return };
        let caret = self.comment.cursor();
        let on = lines.iter().rposition(|(start, _)| *start <= caret).unwrap_or(0);
        let Some(to) = on.checked_add_signed(by).filter(|to| *to < lines.len()) else {
            self.comment.move_to(if by < 0 { 0 } else { usize::MAX }, extend);
            return;
        };
        let px = letters(SMALL, self.scale());
        let before: String = lines[on].1.chars().take(caret - lines[on].0).collect();
        let x = self.painter.text.measure_width(&before, mako_ui::FontFace::Regular, px);
        let letter = self.letter_in(&lines[to], x);
        self.comment.move_to(letter, extend);
    }

    /// A key for the field that is being written in, when it is one.
    fn key_in_field(&mut self, field: Deed, key: u16, mods: WinModifiers) -> Step {
        match key {
            vk::ESCAPE => {
                let (name, comment) = (self.name_now(), self.comment_kept());
                match field {
                    Deed::Name => self.name.set_text(&name),
                    _ => self.comment.set_text(&comment),
                }
                self.comment_changed = false;
                self.focus(None, false);
                self.lay_out(true);
            }
            vk::ENTER if field == Deed::Name => {
                self.focus(None, false);
                self.lay_out(false);
            }
            vk::ENTER => {
                if self.comment.insert("\n") {
                    self.edited(field);
                }
            }
            vk::UP if field == Deed::Comments => self.change_line(-1, mods.shift),
            vk::DOWN if field == Deed::Comments => self.change_line(1, mods.shift),
            _ => {
                let mut clipboard = SystemClipboard;
                let (key, mods) = (to_ui_key(key), to_ui_modifiers(mods));
                let event = self.text_of(field).map(|text| text.key(key, mods, &mut clipboard));
                match event {
                    None | Some(FieldEvent::Ignored) => return Step::Ignored,
                    Some(FieldEvent::Edited) => self.edited(field),
                    Some(FieldEvent::Kept | FieldEvent::Moved) => {}
                }
            }
        }
        Step::Done
    }

    pub(super) fn key(&mut self, key: u16, mods: WinModifiers) -> Step {
        let (ctrl, focused) = (mods.ctrl, self.marks.focused);
        if let Some(field) = focused.filter(|deed| deed.is_field())
            && self.key_in_field(field, key, mods) == Step::Done
        {
            return Step::Done;
        }
        let (view, line) = (self.size.1 as f32 - self.bar(), 40.0 * self.scale());
        let opens = |deed: &Deed| matches!(deed, Deed::Programs | Deed::Choose(_) | Deed::Tags | Deed::Rights | Deed::Add);
        match (key, focused) {
            (vk::ESCAPE, _) => return Step::Close,
            // Ctrl+W and Ctrl+I, which opened it.
            (0x57 | 0x49, _) if ctrl => return Step::Close,
            (vk::TAB, _) if !ctrl => {
                let stops = self.stops();
                let now = stops.iter().position(|deed| Some(*deed) == focused);
                let next = match (now, mods.shift) {
                    (None, false) => 0,
                    (None, true) => stops.len() - 1,
                    (Some(at), false) => (at + 1) % stops.len(),
                    (Some(at), true) => (at + stops.len() - 1) % stops.len(),
                };
                self.focus(Some(stops[next]), true);
                self.lay_out(false);
            }
            (vk::SPACE | vk::ENTER, Some(deed)) => {
                self.marks.ring = true;
                self.act(deed, mods.alt);
            }
            (vk::DOWN, Some(deed)) if opens(&deed) => self.act(deed, false),
            (vk::LEFT | vk::RIGHT, Some(deed @ Deed::Fold(section))) => {
                if self.open[section as usize] != (key == vk::RIGHT) {
                    self.act(deed, mods.alt);
                }
            }
            (vk::BACKSPACE | vk::DELETE, Some(Deed::Tags)) => {
                if let Some(last) = self.info.tags.last().copied() {
                    self.tag(last);
                }
            }
            (vk::BACKSPACE | vk::DELETE, Some(Deed::Icon)) => {
                self.take_icon_away();
                self.lay_out(false);
            }
            (vk::BACKSPACE | vk::DELETE, Some(Deed::Choose(_))) => self.act(Deed::Remove, false),
            // Ctrl+C and Ctrl+V of the icon.
            (0x43, Some(Deed::Icon)) if ctrl => {
                let picture = self.painter.icon_of(&self.info, ICON_COPIED);
                self.teller.aside("mako-info-icon", move |teller| {
                    if let Some(window) = teller.window.get() {
                        crate::clipboard::copy_picture(window.hwnd(), &picture);
                    }
                });
            }
            (0x56, Some(Deed::Icon)) if ctrl => self.change_icon(crate::clipboard::copied_picture),
            (0x43, _) if ctrl => return self.copy_words(),
            (0x41, _) if ctrl => match &mut self.words {
                Some((_, text)) => text.select_all(),
                None => return Step::Ignored,
            },
            (vk::UP, _) => self.scroller.scroll_by(-line),
            (vk::DOWN, _) => self.scroller.scroll_by(line),
            (vk::PAGE_UP, _) => self.scroller.scroll_by(-view * 0.9),
            (vk::PAGE_DOWN, _) => self.scroller.scroll_by(view * 0.9),
            (vk::HOME, _) => self.scroller.scroll_by(-self.content()),
            (vk::END, _) => self.scroller.scroll_by(self.content()),
            _ => return Step::Ignored,
        }
        Step::Done
    }

    fn copy_words(&self) -> Step {
        use mako_ui::widgets::text_field::Clipboard;
        let Some((label, text)) = self.words.as_ref().filter(|(_, text)| text.selection().is_some()) else {
            return Step::Ignored;
        };
        // All of a place is copied as Windows writes it.
        let home = self.info.entries[0].path.parent().map(|home| home.to_string_lossy().into_owned());
        let whole = text.selected_text() == text.text() && *label == finder_strings().preview_where;
        let copied = home.filter(|_| whole).unwrap_or_else(|| text.selected_text().to_owned());
        SystemClipboard.set_text(&copied);
        Step::Done
    }

    /// Puts a tag on all of them, or takes it off when all have it.
    fn tag(&mut self, tag: TagColor) {
        let on = !self.info.tags.contains(&tag);
        self.keep(|store, paths| {
            for path in paths {
                if store.tags_for(path).contains(&tag) != on {
                    store.toggle_tag(path, tag);
                }
            }
        });
        self.lay_out(false);
    }

    /// The rows of the menu that `ask` opens, numbered from 1.
    pub(super) fn menu(&self, ask: &Ask) -> Vec<GlassMenuEntry> {
        let t = finder_strings();
        let row = |id: usize, label: &str, checked: bool| GlassMenuEntry::Item {
            id: id as u32,
            label: label.to_owned(),
            icon: GlassMenuIcon::None,
            shortcut_text: None,
            checked,
            destructive: false,
            enabled: true,
        };
        match ask {
            Ask::Tags => {
                let tag = |(n, tag): (usize, &TagColor)| {
                    let mut entry = row(n + 1, tag.label(), self.info.tags.contains(tag));
                    if let GlassMenuEntry::Item { icon, .. } = &mut entry {
                        *icon = GlassMenuIcon::Dot(tag.rgb());
                    }
                    entry
                };
                TagColor::ALL.iter().enumerate().map(tag).collect()
            }
            Ask::Programs => {
                let (strings, now) = (desktop_strings(), self.info.opens_with());
                let mut entries = Vec::new();
                for (n, name) in self.info.programs.iter().enumerate() {
                    let label = if n == 0 { fill(strings.usual_program, &[name]) } else { name.clone() };
                    entries.push(row(n + 1, &label, Some(name) == now));
                    if n == 0 {
                        entries.push(GlassMenuEntry::Separator);
                    }
                }
                if self.info.programs.len() > 1 {
                    entries.push(GlassMenuEntry::Separator);
                }
                entries.push(row(self.info.programs.len() + 1, strings.other_program, false));
                entries
            }
            Ask::Privilege(n) => {
                let now = self.rules.get(*n).map(|rule| rule.privilege);
                let choice = |(n, one): (usize, Privilege)| row(n + 1, one.label(), Some(one) == now);
                Privilege::CHOICES.into_iter().enumerate().map(choice).collect()
            }
            Ask::People => {
                let people = self.others().into_iter().enumerate();
                people.map(|(n, person)| row(n + 1, &person.name, false)).collect()
            }
            Ask::Rights => {
                let mut entries = vec![row(1, t.info_revert, false), row(2, t.info_apply, false)];
                let may_change = self.info.access.as_ref().is_some_and(|access| access.may_change);
                let can = [!self.kept.is_empty(), self.takes_an_icon() && may_change];
                for (entry, can) in entries.iter_mut().zip(can) {
                    if let GlassMenuEntry::Item { enabled, .. } = entry {
                        *enabled = can;
                    }
                }
                entries.extend([GlassMenuEntry::Separator, row(3, t.info_windows, false)]);
                entries
            }
            Ask::Words { of, paste, .. } => {
                let text = match of {
                    Deed::Name => Some(&self.name),
                    Deed::Comments => Some(&self.comment),
                    _ => self.words.as_ref().map(|(_, text)| text),
                };
                let chosen = text.is_some_and(|text| text.selection().is_some());
                let all = ui_strings(active_language()).select_all;
                let mut entries = vec![
                    row(1, t.cut, false),
                    row(2, t.copy, false),
                    row(3, t.paste, false),
                    GlassMenuEntry::Separator,
                    row(4, all, false),
                ];
                let can = [chosen, chosen, *paste, true, text.is_some_and(|text| !text.is_empty())];
                for (entry, can) in entries.iter_mut().zip(can) {
                    if let GlassMenuEntry::Item { enabled, .. } = entry {
                        *enabled = can;
                    }
                }
                if !of.is_field() {
                    // What is only read is only copied.
                    entries.remove(2);
                    entries.remove(0);
                }
                entries
            }
            Ask::Extension(_) | Ask::Apply => Vec::new(),
        }
    }

    /// Those who are not in the table.
    fn others(&self) -> Vec<Rule> {
        let there = |one: &&Rule| self.rules.iter().any(|rule| rule.who == one.who);
        self.people.iter().filter(|one| !there(one)).cloned().collect()
    }

    /// What `ask` asks, when it is a question. Going ahead is the first of its buttons.
    pub(super) fn question(&self, ask: &Ask) -> Option<Question> {
        let t = finder_strings();
        match ask {
            Ask::Extension(new) => {
                let (was, is) = (format!(".{}", extension(&self.name_now())), extension(new));
                let keep = fill(t.info_extension_keep, &[&was]);
                Some(if is.is_empty() {
                    let ask = fill(t.info_extension_drop_ask, &[&was]);
                    [ask, t.info_extension_body.to_owned(), t.info_extension_drop.to_owned(), keep]
                } else {
                    let is = format!(".{is}");
                    let ask = fill(t.info_extension_ask, &[&was, &is]);
                    [ask, t.info_extension_body.to_owned(), fill(t.info_extension_use, &[&is]), keep]
                })
            }
            Ask::Apply => {
                let body = fill(t.info_apply_body, &[&self.info.name()]);
                Some([t.info_apply_ask.to_owned(), body, t.info_apply_yes.to_owned(), t.cancel.to_owned()])
            }
            _ => None,
        }
    }

    pub(super) fn answered(&mut self, ask: &Ask, answer: Answer) {
        match (ask, answer) {
            (Ask::Tags, Answer::Row(n)) => {
                if let Some(tag) = TagColor::ALL.get(n as usize - 1) {
                    self.tag(*tag);
                }
            }
            (Ask::Programs, Answer::Row(n)) => match self.info.programs.get(n as usize - 1).cloned() {
                Some(name) => {
                    let name = Some(name).filter(|_| n > 1);
                    self.keep(|store, paths| {
                        paths.iter().for_each(|path| store.set_program(path, name.as_deref()));
                    });
                    self.read_program_icon();
                }
                None => self.ask_windows(),
            },
            (Ask::Privilege(who), Answer::Row(n)) => {
                let to = Privilege::CHOICES.get(n as usize - 1).copied();
                if to.is_some() && self.rules.get(*who).map(|rule| rule.privilege) != to {
                    self.give(*who, to);
                }
            }
            (Ask::People, Answer::Row(n)) => {
                if let Some(person) = self.others().get(n as usize - 1) {
                    self.rules.push(Rule { privilege: Privilege::Read, ..person.clone() });
                    self.marks.person = Some(self.rules.len() - 1);
                    self.give(self.rules.len() - 1, Some(Privilege::Read));
                }
            }
            (Ask::Rights, Answer::Row(1)) => self.revert_access(),
            (Ask::Rights, Answer::Row(2)) => self.ask = Some(Ask::Apply),
            (Ask::Rights, Answer::Row(_)) => shell_open::show_properties(&self.info.entries[0].path),
            (Ask::Extension(new), Answer::Yes(true)) => self.rename(new),
            (Ask::Extension(new), Answer::Yes(false)) => {
                // The rest of the new name stays.
                let was = extension(&self.name_now());
                let stem = new.strip_suffix(&extension(new)).filter(|_| new.contains('.')).unwrap_or(new);
                let kept = format!("{}.{was}", stem.trim_end_matches('.'));
                if kept == self.name_now() {
                    self.name.set_text(&kept);
                } else {
                    self.rename(&kept);
                }
            }
            (Ask::Apply, Answer::Yes(true)) => self.apply_access(),
            (Ask::Words { .. }, Answer::Row(n)) => {
                // As Ctrl and X, C, V or A do it.
                let key = [0x58, 0x43, 0x56, 0x41][n as usize - 1];
                self.key(key, WinModifiers { ctrl: true, ..WinModifiers::default() });
            }
            _ => {}
        }
        self.lay_out(false);
    }

    fn read_program_icon(&mut self) {
        let Some(name) = self.info.opens_with().cloned() else { return };
        if self.info.program_icon.as_ref().is_some_and(|(of, _)| *of == name) {
            return;
        }
        let (path, side) = (self.info.entries[0].path.clone(), whole(16.0, self.scale()) as u32);
        self.teller.aside("mako-info-program", move |teller| {
            let icon = shell_open::program_icon(&path, &name, side);
            teller.say(Found::Program(name, icon));
        });
    }

    /// Takes in what was read on the side. What it changes shows once it is laid out.
    pub(super) fn hear(&mut self, found: Found) {
        match found {
            Found::Icon(icon) => self.info.icon = icon,
            Found::Programs(programs) => {
                self.info.programs = programs;
                self.read_program_icon();
            }
            Found::Program(name, icon) => self.info.program_icon = icon.map(|icon| (name, icon)),
            Found::Picture(picture, natural) => {
                self.painter.preview = None;
                self.info.picture = Some(picture);
                self.info.natural = natural;
            }
            Found::More(more) => self.info.more = more,
            Found::Version(version) => self.info.version = version,
            // Measured again, it says what it was until it knows better.
            Found::Size(size) => {
                if size.done || !self.info.size.is_some_and(|size| size.done) {
                    self.info.size = Some(size);
                }
            }
            Found::Access(access) => self.hear_access(access),
            Found::People(people) => self.people = people,
            Found::Trouble(section, why) => self.complain(section, why),
            Found::Around => self.look_around(),
            Found::Look => {}
        }
    }

    #[cfg(test)]
    pub(super) fn leave_empty(&mut self, rule: Rule) {
        self.emptied.push(Rule { privilege: Privilege::Nothing, ..rule });
    }

    fn hear_access(&mut self, access: Option<Access>) {
        self.rules = access.as_ref().map(|access| access.rules.clone()).unwrap_or_default();
        let rules = &self.rules;
        self.emptied.retain(|one| !rules.iter().any(|rule| rule.who == one.who));
        self.rules.extend(self.emptied.iter().cloned());
        self.info.access = access;
    }

    /// Something changed where the files are: follows those that went elsewhere, and leaves out
    /// those that are no more.
    fn look_around(&mut self) {
        if let Some(root) = self.info.disk.as_ref().map(|disk| disk.root_path.clone()) {
            let disks = Win32Filesystem.list_drives().unwrap_or_default();
            let Some(disk) = disks.into_iter().find(|disk| disk.root_path == root) else {
                self.gone = true;
                return;
            };
            self.info.entries = vec![FileEntry::from_drive(&disk)];
            self.info.disk = Some(disk);
        } else {
            let gone = |path: &Path| {
                std::fs::symlink_metadata(path).is_err_and(|why| why.kind() == std::io::ErrorKind::NotFound)
            };
            let (mut paths, mut ids) = (Vec::new(), Vec::new());
            for (path, id) in self.info.paths().into_iter().zip(&self.ids) {
                // Its disk knows it by a number, whatever it is called.
                let disk = path.ancestors().last().map(Path::to_path_buf).unwrap_or_default();
                let now = if gone(&path) { id.and_then(|id| id.find(&disk)) } else { Some(path) };
                if let Some(now) = now {
                    paths.push(now);
                    ids.push(*id);
                }
            }
            if paths.is_empty() {
                self.gone = true;
                return;
            }
            let looks = |info: &Info| {
                let look = |entry: &FileEntry| (entry.modified_unix_secs, entry.size_bytes);
                info.entries.iter().map(look).collect::<Vec<_>>()
            };
            let before = looks(&self.info);
            self.ids = ids;
            if paths == self.info.paths() {
                self.info.refresh(&self.tags_path);
            } else {
                self.is_now(paths);
            }
            if looks(&self.info) != before {
                self.teller.measure(&self.info.entries);
            }
        }
        if self.marks.focused != Some(Deed::Name) {
            self.name.set_text(&self.name_now());
        }
        if !self.comment_changed && self.marks.focused != Some(Deed::Comments) {
            self.comment.set_text(&self.comment_kept());
        }
    }

    /// The window was opened again after another had the focus.
    pub(super) fn came_back(&mut self) {
        if std::mem::take(&mut self.asked_windows) && self.info.one_kind() {
            self.teller.read_programs(self.info.entries[0].path.clone());
        }
    }

    /// What is chosen of a fact, for the frame.
    pub(super) fn mark_words(&mut self) {
        let words = self.words.as_ref();
        self.marks.words = words.and_then(|(label, text)| text.selection().map(|(from, to)| (*label, from, to)));
    }

    /// Files are measured before the window shows; a folder takes longer than that.
    pub(super) fn measure_files(info: &mut Info) {
        if info.disk.is_none() && info.entries.iter().all(|entry| !entry.is_dir) && info.entries.len() <= 64 {
            super::facts::measure(&info.paths(), |size: Size| {
                info.size = Some(size);
                true
            });
        }
    }
}

/// The most a preview is ever wide: twice what it is in a new window.
pub(super) fn picture_side(scale: f32) -> u32 {
    (super::layout::WIDTH * 2.0 * scale) as u32
}

/// How a name ends, without its dot.
fn extension(name: &str) -> String {
    Path::new(name).extension().map(|end| end.to_string_lossy().into_owned()).unwrap_or_default()
}
