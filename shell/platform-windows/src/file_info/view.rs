//! What the window does with the pointer, the keyboard and what is found out, but for the window
//! itself: a test can have all of this without opening one.

use std::path::{Path, PathBuf};
use std::time::Instant;

use finder_core::picker::is_valid_windows_filename;
use finder_core::{FileEntry, Programs, TagColor, TagStore};
use mako_ui::scroll::{self, SmoothScroller, Travel};
use mako_ui::widgets::button::ButtonPhysics;
use mako_ui::widgets::segmented::{PillGlide, glass_tabs_inside};
use mako_ui::widgets::text_field::{Clipboard, FieldEvent, TextField};
use mako_ui::{ClipRect, RectF, inflate};
use shell_core::IconBitmap;
use shell_core::i18n::{active_language, fill, finder_strings, ui_strings};
use shell_ports::FilesystemPort;
use shell_ui::{GlassMenuEntry, GlassMenuIcon};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY, FILE_FLAGS_AND_ATTRIBUTES};

use super::facts::{FileId, Found, Info, Size, Teller, entry_of, entry_of_disk, place_of, program_side, set_flag};
use super::glide::Glide;
use super::icon;
use super::layout::{
    BAR, BODY, Deed, HERO, LINE, Line, Page, Shown, Tab, What, icon_rect, letters, name_rect, page_top, seen_rect,
    tab_rects, whole, window_height,
};
use super::paint::{AROUND, Chrome, Frame, Marks, Painter, Turn, comment_start, name_room};
use super::permissions::{self, Access, Kept, Privilege, Rule};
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
/// A [`Glide`] rests once it is less than half a pixel away, so a part of something goes to this.
const ALL_OF_IT: f32 = 100.0;

/// A menu or a question the window has to open, and what the answer is for.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Ask {
    Privilege(usize),
    People,
    Rights,
    /// Whether the file may be called so, with another extension.
    Extension(String),
    Apply,
    /// What to do with a text that is written, at this place of the window, and whether there is one
    /// to paste.
    Words { of: Deed, at: (f32, f32), paste: bool },
    /// What to do with something that is only told, at this place.
    Told { says: String, at: (f32, f32) },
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

/// What of the window has to be painted again.
#[derive(Default)]
struct Stale {
    all: bool,
    /// From where the page starts down.
    page: bool,
    parts: Vec<RectF>,
}

pub(super) struct View {
    pub(super) info: Info,
    /// The tabs there are, and the one that shows.
    pub(super) tabs: Vec<Tab>,
    pub(super) tab: Tab,
    pub(super) page: Page,
    /// From the page before to this one, and since when.
    turn: Option<(Turn, Instant)>,
    pill: PillGlide<Tab>,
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
    pub(super) rules: Vec<Rule>,
    knows_access: bool,
    /// Those who were left with no access here: they stay in sight, to be given it again.
    emptied: Vec<Rule>,
    /// How each file was before anything was changed here.
    kept: Vec<(PathBuf, Kept)>,
    people: Vec<Rule>,
    pub(super) trouble: Option<String>,
    pub(super) size: (usize, usize),
    pub(super) held: Held,
    /// How it was held before, for the green Marble to go back to.
    held_before: Held,
    /// How tall the window goes to be.
    tall: Glide,
    /// How much of the picture has come in, to [`ALL_OF_IT`], and which one was the last to.
    came: Glide,
    dressed: Option<u32>,
    reduced: bool,
    stale: Stale,
    /// How it was scrolled when it was last painted.
    shown: (f32, f32, f32, bool),
    /// How large it was then.
    painted: (usize, usize),
    pub(super) now: Instant,
    /// Since when what is waited for turns.
    since: Instant,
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

/// The tab that showed the last time.
fn tab_kept(state: &Path) -> Tab {
    let kept = std::fs::read(state).ok().and_then(|text| serde_json::from_slice::<serde_json::Value>(&text).ok());
    let is = |tab: &Tab| kept.as_ref().and_then(|kept| kept.get("tab")?.as_str()) == Some(tab.key());
    Tab::ALL.into_iter().find(is).unwrap_or(Tab::General)
}

/// All that a frame of `$view` shows, with `$turn` of one page to another. It takes only what it
/// shows of it, so that its painter is free to paint it.
macro_rules! frame {
    ($view:ident, $turn:expr) => {
        Frame {
            info: &$view.info,
            page: &$view.page,
            turn: $turn,
            tabs: &$view.tabs,
            pill: $view.pill.motion(),
            spin: if $view.reduced {
                0.0
            } else {
                $view.now.saturating_duration_since($view.since).as_secs_f32().fract()
            },
            scroll: $view.shown,
            came: $view.came.at($view.now) / ALL_OF_IT,
            marks: &$view.marks,
            buttons: &$view.buttons,
            name: &$view.name,
            comment: &$view.comment,
            rules: &$view.rules,
        }
    };
}

impl View {
    pub(super) fn new(info: Info, painter: Painter, size: (usize, usize), teller: Teller, shelf: Shelf) -> Self {
        let name = TextField::new("", if info.disk.is_some() { MOST_OF_A_DISK } else { MOST_OF_A_NAME });
        let ids = info.entries.iter().map(|entry| FileId::of(&entry.path)).collect();
        let mut view = Self {
            info,
            tabs: Vec::new(),
            tab: tab_kept(&shelf.state),
            page: Page::default(),
            turn: None,
            pill: PillGlide::default(),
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
            rules: Vec::new(),
            knows_access: false,
            emptied: Vec::new(),
            kept: Vec::new(),
            people: Vec::new(),
            trouble: None,
            size,
            held: Held::Free,
            held_before: Held::Free,
            tall: Glide::default(),
            came: Glide::at_rest(ALL_OF_IT),
            dressed: None,
            reduced: false,
            stale: Stale::default(),
            shown: (0.0, 0.0, 0.0, false),
            painted: (0, 0),
            now: Instant::now(),
            since: Instant::now(),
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
        self.reduced = reduced;
        self.scroller.set_reduced_motion(reduced);
        self.buttons.set_reduced_motion(reduced);
        self.pill.set_reduced_motion(reduced);
        if reduced {
            self.turn = None;
            self.tall.jump(self.tall.goes_to());
            self.came.jump(ALL_OF_IT);
        }
    }

    fn scale(&self) -> f32 {
        self.painter.scale
    }

    pub(super) fn bar(&self) -> f32 {
        whole(BAR, self.scale())
    }

    /// How tall all there is to say is, with the tabs under it.
    pub(super) fn all(&self) -> f32 {
        window_height(self.page.height, self.scale())
    }

    fn natural(&self, held: Held) -> f32 {
        let all = self.all();
        match held {
            Held::Free => all,
            Held::AtMost(height) => all.min(height),
            Held::AtLeast(height) => all.max(height),
        }
    }

    /// How tall the window is to be now, where there is room for it.
    pub(super) fn wanted(&self) -> f32 {
        self.tall.at(self.now)
    }

    /// Has it go to be as tall as it is held.
    fn grow(&mut self, at_once: bool) {
        let to = self.natural(self.held);
        if at_once || self.reduced { self.tall.jump(to) } else { self.tall.aim(to, self.now) }
    }

    /// The person made the window this size.
    pub(super) fn held_at(&mut self, height: f32) {
        self.held_before = Held::Free;
        let all = self.all().round();
        self.held = if height < all {
            Held::AtMost(height)
        } else if height > all {
            Held::AtLeast(height)
        } else {
            Held::Free
        };
        self.tall.jump(height);
    }

    /// The green Marble: as tall as what it says, or as the person had it.
    pub(super) fn zoom_window(&mut self) {
        std::mem::swap(&mut self.held, &mut self.held_before);
        self.grow(false);
    }

    /// Lays everything out again, after anything it says has changed. `at_once` when the window is
    /// not to be seen growing.
    pub(super) fn lay_out(&mut self, at_once: bool) {
        self.tabs = Tab::of(&self.info);
        if !self.tabs.contains(&self.tab) {
            self.tab = Tab::General;
        }
        let shown = Shown {
            comment: self.comment.text(),
            rules: &self.rules,
            knows_access: self.knows_access,
            trouble: self.trouble.as_ref(),
        };
        let (width, s) = (self.size.0 as f32, self.scale());
        self.page = Page::of(self.tab, &self.info, &shown, &mut self.painter.text, width, s);
        if let Some((turn, _)) = &mut self.turn {
            turn.is = None;
        }
        let (_, places) = self.tab_places();
        if let Some(n) = self.tabs.iter().position(|tab| *tab == self.tab) {
            self.pill.aim(self.tab, places[n]);
        }
        self.grow(at_once);
        let there = |deed: &Deed| self.is_on(*deed) && self.deeds().iter().any(|(one, _)| one == deed);
        self.marks.focused = self.marks.focused.filter(there);
        self.set_bounds();
        self.stale.all = true;
    }

    pub(super) fn set_bounds(&mut self) {
        let (seen, tall) = (self.seen().height, self.size.1 as f32);
        self.scroller.set_bounds(self.all() - (tall - seen), seen);
    }

    /// Mako looks another way now, so all of it is painted again.
    pub(super) fn dress_anew(&mut self) {
        self.painter.art += 1;
        self.dressed = None;
        self.stale.all = true;
    }

    /// What is behind it all, where that is not painted yet.
    fn dress(&mut self) {
        let tall = self.all().max(self.size.1 as f32).ceil() as usize;
        let slowly = !self.reduced && self.dressed.is_some_and(|art| art != self.painter.art);
        if self.painter.dress(&self.info, self.size.0, tall, slowly) {
            self.dressed = Some(self.painter.art);
            self.came.jump(if slowly { 0.0 } else { ALL_OF_IT });
            self.came.aim(ALL_OF_IT, self.now);
            self.stale.all = true;
        }
    }

    /// Shows the page of `tab`, which comes in from its side as the one before goes.
    pub(super) fn go_to(&mut self, tab: Tab) {
        if tab == self.tab || !self.tabs.contains(&tab) {
            return;
        }
        if self.marks.focused.is_some_and(|deed| !matches!(deed, Deed::Tab(_))) {
            self.focus(None, false);
        }
        let place = |tab: Tab| self.tabs.iter().position(|one| *one == tab);
        let side = if place(tab) > place(self.tab) { 1.0 } else { -1.0 };
        let was = (!self.reduced).then(|| self.layer());
        // What the pointer was on is no longer there.
        if self.hovered.is_some_and(|deed| !matches!(deed, Deed::Tab(_))) {
            self.hovered = None;
            self.buttons.set_hovered(None);
        }
        self.tab = tab;
        self.trouble = None;
        let _ = std::fs::write(&self.state_path, serde_json::json!({ "tab": tab.key() }).to_string());
        self.lay_out(false);
        // It starts at its top. What is over that stays where it was.
        let (before, s) = (self.scrolled(), self.scale());
        self.scroller.jump_to(before.min(page_top(s) - self.bar() - whole(14.0, s)));
        let was_down = self.scrolled() - before;
        self.turn = was.map(|was| (Turn { side, was, was_down, is: None, since: 0.0 }, self.now));
    }

    /// The page as it is now, by itself.
    pub(super) fn layer(&mut self) -> IconBitmap {
        let width = self.size.0;
        self.painter.layer(&frame!(self, self.turn.as_ref().map(|(turn, _)| turn)), width)
    }

    /// Goes on with what moves at each frame; returns whether anything still does.
    pub(super) fn step(&mut self) -> bool {
        self.dress();
        let mut moves = self.tall.step(self.now);
        if self.came.moves() {
            self.stale.all = true;
            if self.came.step(self.now) { moves = true } else { self.painter.wash.settled() }
        }
        if let Some((turn, started)) = &mut self.turn {
            turn.since = self.now.saturating_duration_since(*started).as_secs_f32();
            if turn.is_over(self.page.bands().len()) {
                self.turn = None;
            }
            self.stale.page = true;
        }
        if self.pill.is_moving() {
            self.touch(Deed::Tab(self.tab));
            moves |= self.pill.step(self.now);
        }
        let spins = self.spinner();
        if let Some(spinner) = spins {
            self.stale.parts.push(spinner);
            if let Some((turn, _)) = &mut self.turn {
                turn.is = None;
            }
        }
        moves | self.turn.is_some() | spins.is_some() | self.scroller.is_animating() | self.buttons.is_moving()
    }

    /// The buttons and the scrolling go on, by `dt` seconds.
    pub(super) fn tick(&mut self, now: Instant, dt: f32) {
        // Those that come to rest now are painted at rest.
        let moving: Vec<Deed> = self.buttons.moving().collect();
        moving.into_iter().for_each(|deed| self.touch(deed));
        self.buttons.step(now);
        self.scroller.step(dt);
    }

    /// Where something turns while it is waited for.
    fn spinner(&self) -> Option<RectF> {
        let item = self.page.items.iter().find(|item| item.what == What::Getting).filter(|_| !self.reduced)?;
        Some(self.on_page(item.rect))
    }

    /// `deed` looks different.
    fn touch(&mut self, deed: Deed) {
        let s = self.scale();
        let rect = match deed {
            Deed::Tab(_) => Some(glass_tabs_inside(self.tab_places().0)),
            // Its name is told in the card's corner.
            Deed::Tag(_) => {
                let card = self.page.items.iter().find(|item| matches!(item.what, What::Tags(_)));
                card.map(|card| self.on_page(card.rect))
            }
            _ => self.rect_of(deed),
        };
        let more = if matches!(deed, Deed::Tab(_)) { 0.0 } else { 5.0 * s };
        self.stale.parts.extend(rect.map(|rect| inflate(rect, more)));
        if let Some((turn, _)) = self.turn.as_mut().filter(|_| more > 0.0) {
            turn.is = None;
        }
    }

    /// `rect` of the window is to be painted again.
    pub(super) fn touch_rect(&mut self, rect: RectF) {
        self.stale.parts.push(rect);
    }

    pub(super) fn touch_all(&mut self) {
        self.stale.all = true;
    }

    /// The parts to paint: nothing, all of the window, or what changed in it.
    fn parts(&mut self) -> Vec<ClipRect> {
        let ((w, h), s) = (self.size, self.scale());
        let all = ClipRect { x0: 0, y0: 0, x1: w as i32, y1: h as i32 };
        let page = std::mem::take(&mut self.stale.page);
        if std::mem::take(&mut self.stale.all) {
            self.stale.parts.clear();
            return vec![all];
        }
        let track = self.tab_places().0;
        let inside = ClipRect::from_rect_f(glass_tabs_inside(track));
        let around = ClipRect::from_rect_f(inflate(track, 30.0 * s)).intersect(all);
        if page {
            // One that goes was further up where it was scrolled.
            let was = self.turn.as_ref().map_or(0.0, |(turn, _)| turn.was_down.min(0.0));
            let top = page_top(s) - self.scrolled() + was - whole(AROUND, s);
            let top = top.min(around.y0 as f32).max(0.0);
            self.stale.parts.push(RectF::new(0.0, top, w as f32, h as f32 - top));
        }
        let mut parts: Vec<ClipRect> = Vec::with_capacity(self.stale.parts.len());
        let mut under = false;
        for part in self.stale.parts.drain(..) {
            let part = ClipRect::from_rect_f(part).intersect(all);
            let within = part.x0 >= inside.x0 && part.x1 <= inside.x1 && part.y0 >= inside.y0 && part.y1 <= inside.y1;
            // What goes by under the glass has it made anew.
            under |= !within && !part.intersect(around).is_empty();
            if !part.is_empty() && !parts.contains(&part) {
                parts.push(part);
            }
        }
        if under {
            parts.push(around);
        }
        let every = parts.clone();
        let is_in_another = |part: &ClipRect| every.iter().any(|other| other != part && part.intersect(*other) == *part);
        parts.retain(|part| !is_in_another(part));
        parts
    }

    /// Paints what changed since the last time into `pixels`, which still are as they were then, and
    /// says where that is.
    pub(super) fn paint(&mut self, pixels: &mut Vec<u32>, chrome: Chrome<'_>) -> Vec<ClipRect> {
        let (w, h) = self.size;
        let (seen, wide) = self.scroller.bar();
        let shown = (self.scrolled(), self.all(), seen * 0.6, wide);
        let was = std::mem::replace(&mut self.shown, shown);
        let size = std::mem::replace(&mut self.painted, self.size);
        let there = size.0 == w && pixels.len() == w * size.1;
        pixels.resize(w * h, 0);
        if !there || shown.0 != was.0 {
            self.stale.all = true;
        } else if (h, shown.1) != (size.1, was.1) {
            // Nothing over the page goes by how tall the window is, except its scrollbar.
            self.stale.page = true;
            self.stale.all |= shown.2 > 0.0 || was.2 > 0.0;
        } else if shown != was {
            let (seen, s) = (self.seen(), self.scale());
            if let Some(thumb) = self.scroller.thumb(seen, s) {
                let strip = SmoothScroller::bar_strip(seen, s);
                self.stale.parts.push(RectF { y: thumb.y, height: thumb.height, ..strip });
            }
        }
        let parts = self.parts();
        if parts.is_empty() {
            return parts;
        }
        if self.turn.as_ref().is_some_and(|(turn, _)| turn.is.is_none()) {
            let is = self.painter.layer(&frame!(self, None), w);
            if let Some((turn, _)) = &mut self.turn {
                turn.is = Some(is);
            }
        }
        let frame = frame!(self, self.turn.as_ref().map(|(turn, _)| turn));
        self.painter.paint(pixels, self.size, &frame, chrome, &parts);
        parts
    }

    /// The pane of the tabs and each of them, in the window.
    pub(super) fn tab_places(&self) -> (RectF, Vec<RectF>) {
        tab_rects((self.size.0 as f32, self.size.1 as f32), self.tabs.len(), self.scale())
    }

    /// How far down the page is, in whole pixels. The picture stays at the top when it is pulled past it.
    fn scrolled(&self) -> f32 {
        self.scroller.offset().round().max(0.0)
    }

    /// Where the page is seen whole: under the Marbles and over the tabs.
    fn seen(&self) -> RectF {
        seen_rect((self.size.0 as f32, self.size.1 as f32), self.scale())
    }

    /// Where something on the page is in the window now.
    fn on_page(&self, rect: RectF) -> RectF {
        RectF { y: rect.y + page_top(self.scale()) - self.scrolled(), ..rect }
    }

    /// All there is to press, from the top, and where that is in the window now.
    pub(super) fn deeds(&self) -> Vec<(Deed, RectF)> {
        let (width, s, scrolled) = (self.size.0 as f32, self.scale(), self.scrolled());
        let up = |rect: RectF| RectF { y: rect.y - scrolled, ..rect };
        let top = [(Deed::Icon, up(icon_rect(width, s))), (Deed::Name, up(name_rect(width, s)))];
        let mut deeds: Vec<_> = top.into_iter().filter(|(deed, _)| self.is_on(*deed)).collect();
        deeds.extend(self.page.deeds.iter().map(|(deed, rect)| (*deed, self.on_page(*rect))));
        deeds.extend(self.tabs.iter().map(|tab| Deed::Tab(*tab)).zip(self.tab_places().1));
        deeds
    }

    pub(super) fn deed_at(&self, x: f32, y: f32) -> Option<Deed> {
        let (track, places) = self.tab_places();
        if track.contains(x, y) {
            let on = places.iter().position(|place| x < place.right()).unwrap_or(places.len() - 1);
            return Some(Deed::Tab(self.tabs[on]));
        }
        // Nothing is pressed through the glass, nor where the page goes out.
        let sees = (self.bar()..track.y).contains(&y);
        let deeds = if sees { self.deeds() } else { Vec::new() };
        deeds.into_iter().find(|(_, rect)| rect.contains(x, y)).map(|(deed, _)| deed)
    }

    /// Where `deed` is in the window now.
    pub(super) fn rect_of(&self, deed: Deed) -> Option<RectF> {
        self.deeds().into_iter().find(|(one, _)| *one == deed).map(|(_, rect)| rect)
    }

    /// What of the top the window is moved by, and what in it is for something else.
    pub(super) fn handle(&self) -> (RectF, Vec<RectF>) {
        let tall = whole(HERO, self.scale()) - self.scrolled();
        let hero = RectF::new(0.0, 0.0, self.size.0 as f32, tall.min(self.tab_places().0.y).max(0.0));
        let bar = self.bar();
        let ours = |rect: RectF| RectF { y: rect.y.max(bar), height: rect.bottom() - rect.y.max(bar), ..rect };
        let deeds = [Deed::Icon, Deed::Name].into_iter().filter_map(|deed| self.rect_of(deed));
        let strip = (self.all() > self.size.1 as f32).then(|| SmoothScroller::bar_strip(self.seen(), self.scale()));
        (hero, deeds.chain(strip).map(ours).filter(|rect| rect.height > 0.0).collect())
    }

    /// The lines of the comment, and where the first starts in the window.
    fn comment_lines(&self) -> Option<(Vec<Line>, (f32, f32))> {
        self.page.items.iter().find_map(|item| match &item.what {
            What::Comments(lines) => Some((lines.clone(), comment_start(self.on_page(item.rect), self.scale()))),
            _ => None,
        })
    }

    /// The place in the text of `field` that is nearest to a point.
    fn letter_at(&mut self, field: Deed, x: f32, y: f32) -> usize {
        let s = self.scale();
        if field == Deed::Name {
            let Some(rect) = self.rect_of(field) else { return 0 };
            let style = self.painter.name_style();
            return self.name.index_at(&mut self.painter.text, name_room(rect, s), x, &style);
        }
        let Some((lines, (left, top))) = self.comment_lines() else { return 0 };
        let n = ((y - top) / whole(LINE, s)).floor().max(0.0) as usize;
        self.letter_in(&lines[n.min(lines.len() - 1)], x - left)
    }

    /// The place in the text that is nearest to `x` in one of its lines.
    fn letter_in(&mut self, (start, line): &Line, x: f32) -> usize {
        let px = letters(BODY, self.scale());
        let edges = self.painter.text.measure_char_offsets(line, mako_ui::FontFace::Regular, px);
        let far = |n: &usize| (edges[*n] - x).abs();
        let nearest = (0..edges.len()).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(0);
        start + nearest
    }

    /// Whether it can be done now.
    fn is_on(&self, deed: Deed) -> bool {
        let access = self.info.access.as_ref();
        match deed {
            Deed::Person(_) => access.is_some_and(|access| access.may_change),
            Deed::Name => self.info.only().is_some() && self.info.locked != Some(true),
            // A picture is not an icon.
            Deed::Icon => self.info.only().is_some() && self.info.picture.is_none(),
            _ => true,
        }
    }

    /// Which of those that are choices of one kind Tab goes to first.
    fn is_chosen(&self, deed: Deed) -> bool {
        match deed {
            Deed::Tab(tab) => tab == self.tab,
            Deed::Program(n) => self.info.programs.get(n) == self.info.opens_with(),
            _ => false,
        }
    }

    /// What Tab goes through, from the top.
    pub(super) fn stops(&self) -> Vec<Deed> {
        let mut stops: Vec<Deed> = Vec::new();
        for (deed, _) in self.deeds().into_iter().filter(|(deed, _)| self.is_on(*deed)) {
            match stops.last_mut().filter(|last| last.is_kin(deed)) {
                Some(last) if self.marks.focused == Some(*last) => {}
                Some(last) if self.marks.focused == Some(deed) || self.is_chosen(deed) => *last = deed,
                Some(_) => {}
                None => stops.push(deed),
            }
        }
        stops
    }

    /// Moves the focus; what was being written where it was is kept.
    pub(super) fn focus(&mut self, deed: Option<Deed>, by_key: bool) {
        let before = std::mem::replace(&mut self.marks.focused, deed);
        self.marks.ring = by_key;
        self.stale.all = true;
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
            self.reveal(deed);
        }
    }

    /// From one of several choices to another, as the arrows do. Returns whether there are any.
    fn go_to_kin(&mut self, by: isize) -> bool {
        // With nothing else in focus, they are for the tabs.
        let focused = self.marks.focused.unwrap_or(Deed::Tab(self.tab));
        let kin: Vec<Deed> = self.deeds().into_iter().map(|(deed, _)| deed).filter(|deed| deed.is_kin(focused)).collect();
        let Some(at) = kin.iter().position(|deed| *deed == focused) else { return false };
        let next = kin[at.saturating_add_signed(by).min(kin.len() - 1)];
        if self.marks.focused.is_some() {
            self.focus(Some(next), true);
        }
        if let Deed::Tab(tab) = next {
            self.go_to(tab);
        }
        true
    }

    fn reveal(&mut self, deed: Deed) {
        let Some(rect) = self.rect_of(deed).filter(|_| !matches!(deed, Deed::Tab(_))) else { return };
        let (seen, room) = (self.seen(), 8.0 * self.scale());
        let y = rect.y - seen.y + self.scrolled();
        self.scroller.ensure_visible(y - room, y + rect.height + room, seen.height);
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

    /// Says what went wrong, over what the page says.
    fn complain(&mut self, why: String) {
        self.trouble = Some(why);
        self.scroller.jump_to(self.scrolled().min(whole(HERO, self.scale()) - self.bar()));
    }

    /// Changes what is kept of the files beside them, and lets the Finder know.
    fn keep(&mut self, change: impl FnOnce(&mut TagStore, &[PathBuf])) {
        let mut store = TagStore::load_or_default(&self.tags_path);
        change(&mut store, &self.info.paths());
        if store.save(&self.tags_path).is_ok() {
            self.info.read_tags(&store);
            (self.tell_finder)();
        } else {
            self.complain(self.denied());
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
            return self.complain(finder_strings().picker_invalid_name.to_owned());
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
                    teller.say(Found::Trouble(why));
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
            Err(why) => self.complain(why),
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
        (info.more, info.version, info.programs) = (Vec::new(), Vec::new(), Programs::default());
        info.program_icons = Vec::new();
        self.painter.art += 1;
        self.teller.look(&self.info, self.scale());
    }

    /// The window went to a display with other pixels.
    pub(super) fn scale_changed(&mut self) {
        self.dressed = None;
        self.held = Held::Free;
        if self.info.one_kind() {
            self.teller.read_programs(self.info.entries[0].path.clone(), program_side(self.scale()));
        }
    }

    /// Does what a press on `deed` does, or a key while it has the focus.
    pub(super) fn act(&mut self, deed: Deed) {
        if !self.is_on(deed) {
            return;
        }
        self.trouble = None;
        match deed {
            Deed::Tab(tab) => self.go_to(tab),
            Deed::Folder(n) => self.open_folder(n),
            Deed::Tag(tag) => self.tag(tag),
            Deed::Lock => self.set(FILE_ATTRIBUTE_READONLY, self.info.locked != Some(true)),
            Deed::Hide => self.set(FILE_ATTRIBUTE_HIDDEN, self.info.hidden != Some(true)),
            Deed::Program(n) => self.choose_program(n),
            Deed::OtherProgram | Deed::Always => self.ask_windows(),
            Deed::Person(n) => self.ask = Some(Ask::Privilege(n)),
            Deed::Add if self.info.access.as_ref().is_some_and(|access| access.may_change) => {
                self.ask = Some(Ask::People);
            }
            // Windows' own window asks an administrator.
            Deed::Add => shell_open::show_properties(&self.info.entries[0].path),
            Deed::Rights => self.ask = Some(Ask::Rights),
            Deed::Icon | Deed::Name | Deed::Comments => {}
        }
        if matches!(deed, Deed::Lock | Deed::Hide | Deed::Tag(_)) {
            self.buttons.kick(deed);
        }
        self.lay_out(false);
    }

    /// One of the folders it is in, from the disk on.
    pub(super) fn folder(&self, n: usize) -> Option<PathBuf> {
        let folders: Vec<&Path> = self.info.home()?.ancestors().collect();
        folders.iter().rev().nth(n).map(|folder| folder.to_path_buf())
    }

    fn open_folder(&self, n: usize) {
        let Some(folder) = self.folder(n) else { return };
        let use_finder = self.painter.appearance.defaults.finder_for_mako_folders;
        // It waits for the Finder.
        self.teller.aside("mako-info-open", move |_| shell_open::open_folder(&folder, use_finder));
    }

    /// Has the program `n` open these files, and no others of their kind. The one that opens all of them
    /// needs no note. Where there is no such one, the same again takes the choice back.
    fn choose_program(&mut self, n: usize) {
        let Some(name) = self.info.programs.get(n).cloned() else { return };
        let taken_back = self.info.programs.usual().is_none() && self.info.program.as_ref() == Some(&name);
        let name = Some(name).filter(|_| !self.info.programs.is_usual(n) && !taken_back);
        self.keep(|store, paths| paths.iter().for_each(|path| store.set_program(path, name.as_deref())));
    }

    /// Which program opens all files of a kind is for the person to say to Windows: no other
    /// program may set it.
    fn ask_windows(&mut self) {
        shell_open::open_with_other(&self.info.entries[0].path);
        self.asked_windows = true;
    }

    /// Then shows what is so by now, which is what Windows let be changed.
    fn set(&mut self, flag: FILE_FLAGS_AND_ATTRIBUTES, on: bool) {
        // Each of them, whatever became of the one before.
        let failed = self.info.paths().iter().filter(|path| !set_flag(path, flag, on)).count();
        self.info.refresh(&self.tags_path);
        if failed > 0 {
            self.complain(self.denied());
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
                teller.say(Found::Trouble(denied));
            }
            teller.say(Found::Access(permissions::read_all(&paths)));
        });
    }

    fn revert_access(&mut self) {
        let done = std::mem::take(&mut self.kept).iter().fold(true, |done, (path, kept)| kept.put(path) && done);
        self.emptied.clear();
        if !done {
            self.complain(self.denied());
        }
        self.teller.read_access(self.info.paths());
    }

    fn apply_access(&self) {
        let Some(folder) = self.info.only().map(|entry| entry.path.clone()) else { return };
        let denied = self.denied();
        self.teller.aside("mako-info-apply", move |teller| {
            if !permissions::apply_inside(&folder) {
                teller.say(Found::Trouble(denied));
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
                teller.say(Found::Trouble(denied));
            }
        });
    }

    fn take_icon_away(&mut self) {
        let Some(folder) = self.info.only().map(|entry| entry.path.clone()) else { return };
        if self.takes_an_icon() && self.info.icon.is_some() {
            if icon::take_away(&folder) {
                self.info.icon = None;
                self.painter.art += 1;
                (self.tell_finder)();
            } else {
                self.complain(self.denied());
            }
        }
    }

    /// Files are held over the window, or no longer.
    pub(super) fn files_over(&mut self, at: Option<(f32, f32)>) {
        let over = at.and_then(|(x, y)| self.deed_at(x, y)) == Some(Deed::Icon);
        self.marks.over_icon = over && self.takes_an_icon();
        self.stale.all = true;
    }

    pub(super) fn files_dropped(&mut self, files: Vec<PathBuf>) {
        if std::mem::take(&mut self.marks.over_icon)
            && let Some(file) = files.into_iter().next()
        {
            self.change_icon(move || std::fs::read(file).ok());
        }
    }

    pub(super) fn press(&mut self, x: f32, y: f32, shift: bool) {
        if self.scroller.bar_press(self.seen(), (x, y), self.scale()) {
            return;
        }
        let deed = self.deed_at(x, y);
        self.pressed = deed;
        if self.buttons.set_pressed(deed.filter(|deed| self.is_on(*deed))) {
            deed.into_iter().for_each(|deed| self.touch(deed));
        }
        let troubled = self.trouble.take().is_some();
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
                self.touch(field);
            }
            Some(Deed::Icon) => self.focus(deed, false),
            // The lens is under the finger from then on.
            Some(Deed::Tab(tab)) => {
                self.pill.set_held(true);
                self.focus(None, false);
                self.go_to(tab);
            }
            _ if self.marks.focused.is_some() => self.focus(None, false),
            _ => {}
        }
        if troubled || self.stale.all {
            self.lay_out(false);
        }
        // A chooser opens as soon as it is pressed.
        if let Some(chooser @ (Deed::Person(_) | Deed::Rights)) = deed {
            self.lose_pointer();
            self.act(chooser);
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
    /// word under the pointer. What is only told is copied whole.
    pub(super) fn press_for_menu(&mut self, x: f32, y: f32) {
        let deed = self.deed_at(x, y);
        let Some(field) = deed.filter(|deed| deed.is_field() && self.is_on(*deed)) else {
            let told = self.page.texts.iter().find(|(rect, _)| self.on_page(*rect).contains(x, y));
            let seen = !matches!(deed, Some(Deed::Tab(_))) && (self.bar()..self.tab_places().0.y).contains(&y);
            if let Some((_, says)) = told.filter(|(_, says)| seen && !says.is_empty()) {
                self.ask = Some(Ask::Told { says: says.clone(), at: (x, y) });
            }
            return;
        };
        let was = self.marks.focused == Some(field);
        let at = if was { self.letter_at(field, x, y) } else { 0 };
        let chosen = self.text_of(field).and_then(|text| text.selection());
        if !was || !chosen.is_some_and(|(from, to)| (from..=to).contains(&at)) {
            self.press_twice(x, y);
        }
        self.lose_pointer();
        self.ask = Some(Ask::Words { of: field, at: (x, y), paste: crate::clipboard::has_text() });
    }

    fn text_of(&mut self, field: Deed) -> Option<&mut TextField> {
        match field {
            Deed::Name => Some(&mut self.name),
            Deed::Comments => Some(&mut self.comment),
            _ => None,
        }
    }

    /// The wheel turned. Not while something is held down, which would go from under the pointer.
    pub(super) fn wheel(&mut self, travel: Travel) {
        if self.pressed.is_none() && self.dragged.is_none() && !self.scroller.bar_is_held() {
            self.scroller.wheel(travel, scroll::LINE, self.scale());
        }
    }

    /// The pointer went to a place; returns whether anything looks different.
    pub(super) fn point(&mut self, at: Option<(f32, f32)>) -> bool {
        if let (Some(field), Some((x, y))) = (self.dragged, at) {
            let letter = self.letter_at(field, x, y);
            let changed = self.text_of(field).is_some_and(|text| text.move_to(letter, true));
            if changed {
                self.touch(field);
            }
            return changed;
        }
        let bar = self.scroller.bar();
        let scrolls = match at {
            Some(at) => self.scroller.bar_hover(self.seen(), at, self.scale()),
            None if self.scroller.bar_is_held() => true,
            None => {
                self.scroller.bar_drop();
                false
            }
        };
        let over = at.filter(|_| !scrolls).and_then(|(x, y)| self.deed_at(x, y));
        // Held down on the tabs, the lens goes along with the pointer.
        if let (Some(Deed::Tab(_)), Some((x, _))) = (self.pressed, at) {
            let (track, _) = self.tab_places();
            if let Some(Deed::Tab(tab)) = self.deed_at(x.clamp(track.x, track.right() - 1.0), track.center_y())
                && tab != self.tab
            {
                self.pressed = Some(Deed::Tab(tab));
                self.go_to(tab);
                return true;
            }
        }
        let before = std::mem::replace(&mut self.hovered, over);
        let on = over.filter(|deed| self.is_on(*deed));
        // Held down, it is only pressed while the pointer is on it.
        let held = self.pressed.filter(|deed| Some(*deed) == on);
        let changed = self.buttons.set_pressed(held) | self.buttons.set_hovered(on);
        if changed {
            [before, over, self.pressed].into_iter().flatten().for_each(|deed| self.touch(deed));
        }
        changed || self.scroller.bar() != bar || self.scroller.is_animating()
    }

    pub(super) fn let_go(&mut self, x: f32, y: f32) {
        if self.scroller.bar_let_go(self.seen(), (x, y), self.scale()) {
            return;
        }
        let pressed = self.pressed;
        self.lose_pointer();
        if let Some(deed) = pressed.filter(|deed| self.deed_at(x, y) == Some(*deed)) {
            self.act(deed);
        }
    }

    pub(super) fn lose_pointer(&mut self) {
        let pressed = self.pressed.take();
        self.dragged = None;
        let changed = self.buttons.set_pressed(None);
        pressed.filter(|_| changed).into_iter().for_each(|deed| self.touch(deed));
        self.pill.set_held(false);
        self.scroller.bar_drop();
    }

    pub(super) fn letter(&mut self, letter: char) -> bool {
        let Some(field) = self.marks.focused.filter(|deed| deed.is_field()) else { return false };
        let edited = self.text_of(field).is_some_and(|text| text.char(letter) == FieldEvent::Edited);
        if edited {
            self.edited(field);
        }
        edited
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
        let Some((lines, _)) = self.comment_lines() else { return };
        let caret = self.comment.cursor();
        let on = lines.iter().rposition(|(start, _)| *start <= caret).unwrap_or(0);
        let Some(to) = on.checked_add_signed(by).filter(|to| *to < lines.len()) else {
            self.comment.move_to(if by < 0 { 0 } else { usize::MAX }, extend);
            return;
        };
        let px = letters(BODY, self.scale());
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
        self.stale.all = true;
        if let Some(field) = focused.filter(|deed| deed.is_field())
            && self.key_in_field(field, key, mods) == Step::Done
        {
            return Step::Done;
        }
        let line = 40.0 * self.scale();
        let may_change = self.info.access.as_ref().is_some_and(|access| access.may_change);
        match (key, focused) {
            (vk::ESCAPE, _) => return Step::Close,
            // Ctrl+W and Ctrl+I, which opened it.
            (0x57 | 0x49, _) if ctrl => return Step::Close,
            // Ctrl+1 on: the tabs, one by one.
            (0x31..=0x39, _) if ctrl => match self.tabs.get(usize::from(key - 0x31)) {
                Some(tab) => self.go_to(*tab),
                None => return Step::Ignored,
            },
            (vk::TAB, _) if ctrl => {
                let (at, count) = (self.tabs.iter().position(|tab| *tab == self.tab).unwrap_or(0), self.tabs.len());
                self.go_to(self.tabs[(at + if mods.shift { count - 1 } else { 1 }) % count]);
            }
            (vk::TAB, _) => {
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
                self.act(deed);
            }
            (vk::LEFT, _) if self.go_to_kin(-1) => {}
            (vk::RIGHT, _) if self.go_to_kin(1) => {}
            (vk::UP, Some(Deed::Program(_) | Deed::OtherProgram | Deed::Person(_))) => drop(self.go_to_kin(-1)),
            (vk::DOWN, Some(Deed::Program(_) | Deed::OtherProgram | Deed::Person(_))) => drop(self.go_to_kin(1)),
            (vk::DOWN, Some(deed @ (Deed::Rights | Deed::Add))) => self.act(deed),
            (vk::BACKSPACE | vk::DELETE, Some(Deed::Icon)) => {
                self.take_icon_away();
                self.lay_out(false);
            }
            (vk::BACKSPACE | vk::DELETE, Some(Deed::Person(n))) if may_change => {
                self.give(n, None);
                self.lay_out(false);
            }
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
            (vk::UP, _) => self.scroller.scroll_by(-line),
            (vk::DOWN, _) => self.scroller.scroll_by(line),
            (vk::PAGE_UP, _) => self.scroller.page_by(-1.0, self.painter.scale),
            (vk::PAGE_DOWN, _) => self.scroller.page_by(1.0, self.painter.scale),
            (vk::HOME, _) => self.scroller.scroll_to(0.0),
            (vk::END, _) => self.scroller.scroll_to(f32::MAX),
            _ => return Step::Ignored,
        }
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
        let row = |id: usize, label: &str, enabled: bool| GlassMenuEntry::Item {
            id: id as u32,
            label: label.to_owned(),
            icon: GlassMenuIcon::None,
            shortcut_text: None,
            checked: false,
            destructive: false,
            enabled,
        };
        match ask {
            Ask::Privilege(n) => {
                let now = self.rules.get(*n).map(|rule| rule.privilege);
                let mut entries: Vec<_> = Privilege::CHOICES.iter().enumerate().map(|(n, one)| row(n + 1, one.label(), true)).collect();
                for (entry, one) in entries.iter_mut().zip(Privilege::CHOICES) {
                    if let GlassMenuEntry::Item { checked, .. } = entry {
                        *checked = Some(one) == now;
                    }
                }
                entries.extend([GlassMenuEntry::Separator, row(Privilege::CHOICES.len() + 1, t.info_remove, true)]);
                if let Some(GlassMenuEntry::Item { destructive, .. }) = entries.last_mut() {
                    *destructive = true;
                }
                entries
            }
            Ask::People => self.others().iter().enumerate().map(|(n, person)| row(n + 1, &person.name, true)).collect(),
            Ask::Rights => {
                let may_change = self.info.access.as_ref().is_some_and(|access| access.may_change);
                vec![
                    row(1, t.info_revert, !self.kept.is_empty()),
                    row(2, t.info_apply, self.takes_an_icon() && may_change),
                    GlassMenuEntry::Separator,
                    row(3, t.info_windows, true),
                ]
            }
            Ask::Words { of, paste, .. } => {
                let text = if *of == Deed::Name { &self.name } else { &self.comment };
                let chosen = text.selection().is_some();
                vec![
                    row(1, t.cut, chosen),
                    row(2, t.copy, chosen),
                    row(3, t.paste, *paste),
                    GlassMenuEntry::Separator,
                    row(4, ui_strings(active_language()).select_all, !text.is_empty()),
                ]
            }
            Ask::Told { .. } => vec![row(1, t.copy, true)],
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
            (Ask::Privilege(who), Answer::Row(n)) => match Privilege::CHOICES.get(n as usize - 1).copied() {
                Some(to) if self.rules.get(*who).map(|rule| rule.privilege) != Some(to) => self.give(*who, Some(to)),
                Some(_) => {}
                None => self.give(*who, None),
            },
            (Ask::People, Answer::Row(n)) => {
                if let Some(person) = self.others().get(n as usize - 1) {
                    self.rules.push(Rule { privilege: Privilege::Read, ..person.clone() });
                    self.give(self.rules.len() - 1, Some(Privilege::Read));
                }
            }
            (Ask::Rights, Answer::Row(1)) => self.revert_access(),
            (Ask::Rights, Answer::Row(2)) => self.ask = Some(Ask::Apply),
            (Ask::Rights, Answer::Row(_)) => shell_open::show_properties(&self.info.entries[0].path),
            (Ask::Told { says, .. }, Answer::Row(_)) => SystemClipboard.set_text(says),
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

    /// Takes in what was read on the side. What it changes shows once it is laid out.
    pub(super) fn hear(&mut self, found: Found) {
        match found {
            Found::Icon(icon) => {
                self.info.icon = icon;
                self.painter.art += 1;
            }
            Found::Programs(programs) => self.info.programs = programs,
            Found::Program(name, icon) => {
                self.info.program_icons.retain(|(of, _)| *of != name);
                self.info.program_icons.extend(icon.map(|icon| (name, icon)));
            }
            Found::Picture(picture, natural) => {
                self.info.picture = Some(picture);
                self.info.natural = natural;
                self.painter.art += 1;
            }
            // The last to be told.
            Found::More(more) => (self.info.more, self.info.reading) = (more, false),
            Found::Version(version) => self.info.version = version,
            // Measured again, it says what it was until it knows better.
            Found::Size(size) => {
                if size.done || !self.info.size.is_some_and(|size| size.done) {
                    self.info.size = Some(size);
                }
            }
            Found::Access(access) => self.hear_access(access),
            Found::People(people) => self.people = people,
            Found::Trouble(why) => self.complain(why),
            Found::Around => self.look_around(),
            Found::Look => {}
        }
    }

    #[cfg(test)]
    pub(super) fn leave_empty(&mut self, rule: Rule) {
        self.emptied.push(Rule { privilege: Privilege::Nothing, ..rule });
    }

    #[cfg(test)]
    pub(super) fn is_turning(&self) -> bool {
        self.turn.is_some()
    }

    fn hear_access(&mut self, access: Option<Access>) {
        self.knows_access = true;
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
            self.info.entries = vec![entry_of_disk(&disk)];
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
            self.teller.read_programs(self.info.entries[0].path.clone(), program_side(self.scale()));
        }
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

/// How a name ends, without its dot.
fn extension(name: &str) -> String {
    Path::new(name).extension().map(|end| end.to_string_lossy().into_owned()).unwrap_or_default()
}
