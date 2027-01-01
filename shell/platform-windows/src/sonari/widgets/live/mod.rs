//! What the Start Page's widgets show now: their words, from Sonari's own data, the clock, the
//! computer and the files they were given; and what wakes the window when any of it changes.
//! Nothing runs while no widget that needs it is seen.

mod photos;
mod shown;
mod ticker;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use mako_ui::geom::RectF;
use mako_ui::widgets::text_field::TextField;
use shell_core::calendar::cities::find_city;
use shell_core::calendar::clocks::format_offset;
use shell_core::calendar::date::{Date, TimeOfDay, Weekday, month_grid};
use shell_core::calendar::text::{day_and_month, format_time};
use shell_core::calendar::calendar_strings;
use shell_core::i18n::format::format_percent;
use shell_core::i18n::{fill, ui_strings};
use shell_core::sonari::downloads::{DownloadState, format_size};
use shell_core::sonari::display_address;
use shell_core::sonari::settings::StartBackground;
use shell_core::sonari::groups::GroupId;
use shell_core::sonari::start::habits::MOST_HABITS;
use shell_core::sonari::start::qr::{Code, code_of};
use shell_core::sonari::start::sections::StartSection;
use shell_core::sonari::start::sun::{moon_at, sun_day};
use shell_core::sonari::start::{ClockFace, Kind, Material, Place, Shows, StartBoard, Widget, WidgetId, WidgetKind, WidgetLook};
use shell_core::{IconBitmap, MediaPlaybackState};

#[cfg(test)]
use photos::{shuffled_at, slide_at};
use photos::{Photos, slide_of};
pub(in crate::sonari) use shown::span;
use ticker::Ticker;

use super::days::{DayView, focus_view, habits_view, is_south, moon_view, sun_view, year_view};
use super::machine::{DAYS, activity_view, battery_view, pages_by_day, storage_view};
use super::online::{Now, Online};
use super::sections::{Report, SectionView, id_of, kind_of, of_kind, pages_of, words_wide};
use super::tools::{ToolView, money_view, sum, units_view};
use super::{ClockView, Item, Laid, MediaView, StartData, StartGeom, View, start_geometry};
use crate::app_window::{AppWakeHandle, MakoAppWindow};
use crate::sonari::favorites::entry_of;
use crate::sonari::pages::{Entry, PageHit};
use crate::sonari::{SonariApp, Surface};
use crate::system_status::{LocalClockNow, MediaWatcher};

/// The most pages the Reading List and the closed tabs show, and the most sites Frequently Visited does.
const MANY: usize = 40;
const FREQUENT: usize = 12;
/// How many Safari's sections have when all is asked for.
const SUGGESTED: usize = 24;
const CLOSED: usize = 30;
/// The largest a photo is decoded, on a side.
const MOST_PHOTO: u32 = 1600;
/// The files a slide show takes from its folder.
const PICTURES: [&str; 8] = ["jpg", "jpeg", "png", "webp", "bmp", "gif", "heic", "tiff"];
/// The least a slide show leaves a picture, in seconds.
pub(in crate::sonari) const FASTEST_SLIDES: u32 = 5;
/// The sound a timer ends with.
const TIMER_SOUND: u8 = 1;

/// A picture wanted: its file, and how large on a side.
type Wanted = (PathBuf, u32);

/// What the widgets have beyond the page itself.
pub(in crate::sonari) struct Live {
    /// How far each widget's list is scrolled, and how many months a calendar is from this one.
    pub scroll: HashMap<WidgetId, f32>,
    months: HashMap<WidgetId, i64>,
    /// How many pictures a slide show was moved on by hand.
    skipped: HashMap<WidgetId, usize>,
    ticker: Ticker,
    photos: Photos,
    media: Option<MediaWatcher>,
    playing: MediaPlaybackState,
    cover: u64,
    pub weather: super::weather::Weather,
    online: Online,
    /// The codes of the texts on the page, none where one is too long for one.
    codes: RefCell<HashMap<String, Option<Rc<Code>>>>,
}

impl Live {
    pub(in crate::sonari) fn new(wake: AppWakeHandle) -> Self {
        Self {
            scroll: HashMap::new(),
            months: HashMap::new(),
            skipped: HashMap::new(),
            ticker: Ticker::new(wake),
            photos: Photos::new(wake),
            media: None,
            playing: MediaPlaybackState::default(),
            cover: 0,
            weather: super::weather::Weather::new(wake),
            online: Online::new(wake),
            codes: RefCell::default(),
        }
    }

    /// The window is another one now: it is the one woken, for what is still waited for too.
    pub(in crate::sonari) fn wakes(&mut self, wake: AppWakeHandle) {
        self.ticker = Ticker::new(wake);
        self.photos.wakes(wake);
        self.weather.wakes(wake);
        self.online.wakes(wake);
        // Started again when next needed.
        self.media = None;
    }

    pub(in crate::sonari) fn pictures(&self) -> &HashMap<u64, IconBitmap> {
        &self.photos.pictures
    }

    pub(in crate::sonari) fn cover(&self) -> Option<&IconBitmap> {
        self.playing.cover()
    }

    /// Looks into a slide show's folder again when it is next shown.
    pub(in crate::sonari) fn forget_folders(&mut self) {
        for listing in self.photos.folders.values_mut() {
            listing.fresh = false;
        }
    }

    /// Turns calendar `id` by so many months; none brings it back to this one.
    pub(in crate::sonari) fn turn_month(&mut self, id: WidgetId, by: i64) {
        let months = self.months.entry(id).or_default();
        *months = if by == 0 { 0 } else { (*months + by).clamp(-1200, 1200) };
    }

    /// The code of `text`, worked out once.
    fn code(&self, text: &str) -> Option<Rc<Code>> {
        // As many as a page may have; the texts gone by as one is typed are let go of.
        const MOST: usize = 24;
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let mut codes = self.codes.borrow_mut();
        if codes.len() >= MOST && !codes.contains_key(text) {
            codes.clear();
        }
        codes.entry(text.to_string()).or_insert_with(|| code_of(text).map(Rc::new)).clone()
    }

    pub(in crate::sonari) fn next_slide(&mut self, id: WidgetId) {
        *self.skipped.entry(id).or_default() += 1;
    }
}

/// Milliseconds since 1970.
pub(in crate::sonari) fn unix_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub(in crate::sonari) fn today() -> Date {
    let now = LocalClockNow::now();
    Date::new(now.year, now.month, now.day)
}

/// What `rect` of `area` is in DIPs from the page's middle and top: what [`super::on_page`] undoes.
pub(in crate::sonari) fn place_of(rect: RectF, area: RectF, s: f32) -> Place {
    let middle = (area.x + area.width * 0.5).round();
    let dips = |px: f32| (px / s).round() as i32;
    let (x, y) = (dips(rect.x - middle), dips(rect.y - area.y));
    Place::new(x, y, dips(rect.right() - middle) - x, dips(rect.bottom() - area.y) - y)
}

/// Milliseconds left of a timer; `None` once it is over.
pub(in crate::sonari) fn timer_left(seconds: u32, ends: Option<u64>, left: Option<u64>, now: u64) -> Option<u64> {
    let all = u64::from(seconds) * 1000;
    match (ends, left) {
        (Some(ends), _) => (ends > now).then(|| (ends - now).min(all)),
        (None, Some(0)) => None,
        (None, Some(left)) => Some(left.min(all)),
        (None, None) => Some(all),
    }
}

/// The moment a widget that runs down is over, in milliseconds since 1970.
fn ends_at(kind: &WidgetKind) -> Option<u64> {
    match kind {
        WidgetKind::Timer { ends, .. } => *ends,
        WidgetKind::Focus { focus } => focus.ends,
        _ => None,
    }
}

/// When a widget next shows something else, in milliseconds from `now` (milliseconds since 1970);
/// `minute` and `day` are how far the clock's next ones are.
fn next_change(kind: &WidgetKind, now: u64, minute: u64, day: u64) -> Option<u64> {
    // A little after, so that the clock is past it for certain.
    const PAST: u64 = 15;
    match kind {
        WidgetKind::Clock { seconds: true, .. } => Some(1000 - now % 1000 + PAST),
        WidgetKind::Clock { .. } | WidgetKind::World { .. } => Some(minute + PAST),
        // The day may also change by hand, or while the computer sleeps.
        WidgetKind::Date
        | WidgetKind::Calendar
        | WidgetKind::Countdown { .. }
        | WidgetKind::Moon
        | WidgetKind::Year
        | WidgetKind::Habits { .. }
        | WidgetKind::Activity => Some(day.min(3_600_000) + PAST),
        WidgetKind::Focus { focus } => focus.ends.map(|ends| ends.saturating_sub(now) % 1000 + PAST),
        // Nothing tells of either, and to ask costs nothing.
        WidgetKind::Battery | WidgetKind::Sun { .. } => Some(minute + PAST),
        WidgetKind::Timer { ends: Some(ends), .. } => Some(ends.saturating_sub(now) % 1000 + PAST),
        WidgetKind::Stopwatch { since: Some(since), gathered } => Some(1000 - (now.saturating_sub(*since) + gathered) % 1000 + PAST),
        WidgetKind::Slides { every, folder } if !folder.is_empty() => {
            let every = u64::from((*every).max(FASTEST_SLIDES)) * 1000;
            Some(every - now % every + PAST)
        }
        _ => None,
    }
}

impl SonariApp {
    /// The Start Page's page in front, when the user has pages of their own.
    pub(in crate::sonari) fn board(&self) -> Option<&StartBoard> {
        self.start_pages().page()
    }

    /// What the Start Page shows: the user's page in front or, while they made none, Safari's sections.
    pub(in crate::sonari) fn start_data(&self) -> StartData {
        match self.board() {
            Some(board) => self.board_data(board),
            None => self.sections_data(),
        }
    }

    /// What any page of it shows, whoever laid it out.
    fn page_data(&self) -> StartData {
        let behind = self.background_now();
        StartData {
            favorites_title: self.favorites_told(),
            // While the page is arranged the bar is there.
            credit: self.space_behind() && self.editing.is_none(),
            veiled: behind.is_soft() || behind.from == StartBackground::Plain,
            plain: behind.is_one_colour(),
            edit_wide: words_wide(self.strings().start_edit),
            ..StartData::default()
        }
    }

    fn sites_shown(&self, most: usize) -> Vec<Entry> {
        self.library.frequently_visited(most).iter().map(|v| Entry::new(&v.title, &v.url)).collect()
    }

    fn unread_shown(&self) -> Vec<Entry> {
        let unread = self.library.reading_list.iter().filter(|r| !r.read).take(MANY);
        unread.map(|r| Entry { detail: display_address(&r.url), ..Entry::new(&r.title, &r.url) }).collect()
    }

    fn closed_shown(&self, most: usize) -> Vec<Entry> {
        self.tabs.closed().take(most).map(|url| Entry::new(&self.title_known(url), url)).collect()
    }

    /// The sections of Safari's page, those that have anything to show.
    pub(super) fn sections_data(&self) -> StartData {
        let sections = &self.settings().start_sections;
        let lists = |of: StartSection| sections.shows(of) && !self.private;
        let mut data = StartData { laid: Laid::AsSafari, ..self.page_data() };
        if sections.shows(StartSection::Favorites) {
            data.favorites = self.start_favorites();
        }
        if lists(StartSection::Suggestions) {
            data.frequent = self.sites_shown(SUGGESTED);
        }
        if lists(StartSection::Reading) {
            data.reading = self.unread_shown();
        }
        if sections.shows(StartSection::Closed) {
            data.closed = self.closed_shown(CLOSED);
        }
        let there = |of: &StartSection| match pages_of(*of) {
            Some(section) => !data.section(section).is_empty(),
            None => lists(*of),
        };
        let look = WidgetLook { material: Some(Material::Flat), ..WidgetLook::default() };
        let items = sections.order().into_iter().filter(there).map(|of| Item {
            id: id_of(of),
            kind: kind_of(of),
            place: RectF::default(),
            look,
            title: true,
            grows: true,
            scroll: 0.0,
            view: View::Section(self.section_view(of)),
            shows: if of == StartSection::Favorites { sections.favorites.clone() } else { Shows::default() },
            pop: 1.0,
            lifted: false,
        });
        data.items = items.collect();
        data
    }

    /// What section `of` shows besides its pages.
    fn section_view(&self, of: StartSection) -> SectionView {
        let (sections, t) = (&self.settings().start_sections, self.strings());
        let links = match of {
            StartSection::Privacy => Vec::new(),
            StartSection::Closed => vec![(PageHit::StartForget, words_wide(t.start_clear_closed)), (PageHit::StartHistory, words_wide(t.start_see_history))],
            _ => vec![(PageHit::StartMore(of), words_wide(if sections.is_whole(of) { t.privacy_show_less } else { t.start_show_all }))],
        };
        SectionView { of, whole: sections.is_whole(of), links, report: (of == StartSection::Privacy).then(|| self.report_now()) }
    }

    fn report_now(&self) -> Report {
        // A private window tells nothing of the others.
        let summary = if self.private { Default::default() } else { self.privacy.report.summary() };
        Report::new(&summary, self.strings())
    }

    /// What the widgets of `board`, the page in front, show.
    fn board_data(&self, board: &StartBoard) -> StartData {
        let mut data = StartData {
            favorites: self.start_favorites(),
            shortcut: !self.private,
            laid: Laid::ByUser { margin: i32::from(board.margin) },
            items: board.widgets.iter().map(|w| self.item_of(w, board.look)).collect(),
            ..self.page_data()
        };
        let pages = self.start_pages();
        if pages.pages.len() > 1 {
            data.pages = Some((pages.current, pages.pages.len()));
        }
        // While it is arranged any may be put on it. As a section one has as many as Safari's.
        let has = |kind: Kind| self.editing.is_some() || board.has(kind);
        let section = |kind: Kind| data.items.iter().any(|item| item.kind == kind && matches!(item.view, View::Section(_)));
        let (frequent, closed) = (if section(Kind::Frequent) { SUGGESTED } else { FREQUENT }, if section(Kind::Closed) { CLOSED } else { MANY });
        if !self.private && has(Kind::Frequent) {
            data.frequent = self.sites_shown(frequent);
        }
        if !self.private && has(Kind::Reading) {
            data.reading = self.unread_shown();
        }
        if has(Kind::Closed) {
            data.closed = self.closed_shown(closed);
        }
        data
    }

    fn item_of(&self, widget: &Widget, page: WidgetLook) -> Item {
        self.item_with(widget, page, None)
    }

    /// `widget` as it is shown, with `view` on it where that is known to be what it shows.
    pub(super) fn item_with(&self, widget: &Widget, page: WidgetLook, view: Option<View>) -> Item {
        let (place, look) = (widget.place, widget.look.over(page));
        Item {
            id: widget.id,
            kind: widget.kind.kind(),
            place: RectF::new(place.x as f32, place.y as f32, place.w as f32, place.h as f32),
            look,
            title: widget.title,
            grows: widget.grows,
            scroll: self.live.scroll.get(&widget.id).copied().unwrap_or(0.0),
            view: view.unwrap_or_else(|| self.view_in(widget.id, &widget.kind, &widget.shows, look.material())),
            shows: widget.shows.clone(),
            pop: 1.0,
            lifted: false,
        }
    }

    pub(in crate::sonari) fn start_geom(&self, data: &StartData) -> StartGeom {
        let mut geom = start_geometry(self.layout.page, self.scale, data, self.start_scroll);
        if let Some(moves) = &self.start_moves {
            moves.put(&mut geom, data, Instant::now());
        }
        if let Some(line) = &self.line_drag {
            line.put(&mut geom);
        }
        if self.editing.as_ref().is_some_and(|e| !e.over) {
            // The bar is there, and does what it does.
            geom.customize = RectF::default();
            geom.height += self.taken_below() + super::editing::ROOM * self.scale;
            // The dots stand on the bar.
            let up = ((super::panel::BAR + super::panel::MARGIN) * self.scale).round();
            for dot in &mut geom.dots {
                dot.y -= up;
            }
        }
        geom
    }

    /// What the widgets of `data` show now, their pages and files aside.
    pub(in crate::sonari) fn refresh_views(&self, data: &mut StartData) {
        let Some(board) = self.board() else {
            return;
        };
        for item in &mut data.items {
            if let Some(widget) = board.widget(item.id) {
                item.view = self.view_in(item.id, &widget.kind, &widget.shows, item.look.material());
                item.shows.clone_from(&widget.shows);
            }
        }
    }

    /// The picture behind the page in front is NASA's.
    pub(in crate::sonari) fn space_behind(&self) -> bool {
        self.background_now().from == StartBackground::Space
    }

    /// Has what the widgets on screen need, and nothing else, kept up to date.
    pub(in crate::sonari) fn sync_live(&mut self, window: &MakoAppWindow) {
        let seen = self.surface() == Surface::Start && !window.is_minimized() && !self.closing;
        let widgets: Vec<(WidgetId, WidgetKind, Place)> = match self.board() {
            Some(board) if seen => board.widgets.iter().map(|w| (w.id, w.kind.clone(), w.place)).collect(),
            _ => Vec::new(),
        };
        let shuffled: HashSet<WidgetId> = self.board().into_iter().flat_map(|b| &b.widgets).filter(|w| w.shows.shuffled).map(|w| w.id).collect();
        let has = |kind: Kind| widgets.iter().any(|(_, k, _)| k.kind() == kind);
        let monitor = has(Kind::Monitor);
        self.monitor.set_on(monitor, has(Kind::Computer));
        if !monitor && !has(Kind::Computer) {
            self.monitor_stats = None;
        }
        if !has(Kind::Media) {
            self.live.media = None;
        } else if self.live.media.is_none() {
            let watcher = MediaWatcher::start(self.live.playing.clone());
            let wake = window.wake_handle();
            watcher.on_change(move || wake.wake());
            self.live.media = Some(watcher);
        }
        self.sync_photos(&widgets, &shuffled, seen);
        // A private window asks nobody for anything of its own.
        let spots: Vec<_> = widgets
            .iter()
            .filter_map(|(_, kind, _)| match kind {
                WidgetKind::Weather { city, latitude, longitude, .. } if !city.is_empty() && !self.private => Some((*latitude, *longitude)),
                _ => None,
            })
            .collect();
        for &spot in &spots {
            self.live.weather.want(spot);
        }
        let feeds: Vec<String> = widgets
            .iter()
            .filter_map(|(_, kind, _)| match kind {
                WidgetKind::Feed { address } if !address.is_empty() && !self.private => Some(address.clone()),
                _ => None,
            })
            .collect();
        let (rates, drives) = (has(Kind::Currency) && !self.private, has(Kind::Storage));
        if seen {
            self.live.online.want(rates, &feeds, drives);
        }
        // The next thing to change, among what is seen; and the end of any timer, seen or not.
        let (now, clock) = (unix_ms(), LocalClockNow::now());
        let minute = 60_000 - (u64::from(clock.second) * 1000 + u64::from(clock.millisecond)).min(59_999);
        let day = minute + (23 * 60 + 59 - u64::from(clock.hour) * 60 - u64::from(clock.minute)) * 60_000;
        let mut next = widgets.iter().filter_map(|(_, kind, _)| next_change(kind, now, minute, day)).min();
        for widget in self.start_pages().pages.iter().flat_map(|p| &p.widgets) {
            if let Some(ends) = ends_at(&widget.kind) {
                let left = ends.checked_sub(now).map_or(0, |left| left + 15);
                next = Some(next.map_or(left, |n| n.min(left)));
            }
        }
        next = [next, self.live.weather.next_look(&spots), self.live.online.next_look(rates, &feeds, drives)].into_iter().flatten().min();
        // To the same moment while nothing changes, or the thread would be told anew each frame.
        let at = next.map(|ms| Instant::now() + Duration::from_millis(ms));
        let near = |a: Instant, b: Instant| if a > b { a - b } else { b - a } < Duration::from_millis(12);
        let set = self.live.ticker.shared.0.lock().unwrap_or_else(PoisonError::into_inner).at;
        if !matches!((set, at), (Some(a), Some(b)) if near(a, b)) {
            self.live.ticker.set(at);
        }
    }

    /// Something the widgets show may have changed: what woke the window is taken in.
    pub(in crate::sonari) fn live_arrived(&mut self) {
        let mut any = self.live.ticker.rang();
        any |= self.live.photos.take();
        any |= self.live.online.take();
        if self.live.weather.take() {
            any = true;
            // The panel lists the cities found.
            if let Some(editing) = &mut self.editing {
                editing.rows_due = true;
            }
        }
        if let Some(playing) = self.live.media.as_ref().and_then(MediaWatcher::take) {
            if playing.thumbnail != self.live.playing.thumbnail {
                self.live.cover += 1;
            }
            self.live.playing = playing;
            any = true;
        }
        if any {
            self.end_timers();
            if self.surface() == Surface::Start {
                self.mark_widgets();
            }
        }
    }

    /// More of a file came: the widget of the downloads tells how much.
    pub(in crate::sonari) fn download_came(&mut self) {
        if self.surface() == Surface::Start && self.board().is_some_and(|b| b.has(Kind::Downloads)) {
            self.mark_widgets();
        }
    }

    /// Rings for the timers whose time is up.
    fn end_timers(&mut self) {
        let (now, day, t) = (unix_ms(), today().to_days(), self.strings());
        let ended = |kind: &WidgetKind| ends_at(kind).and_then(|ends| now.checked_sub(ends));
        let mut over = self.start_pages().pages.iter().flat_map(|p| &p.widgets).filter_map(|w| Some((ended(&w.kind)?, &w.kind))).peekable();
        if over.peek().is_none() {
            return;
        }
        // One that ended long ago, with Sonari closed, only says so.
        let said = over.find(|(ago, _)| *ago < 60_000).map(|(_, kind)| match kind {
            WidgetKind::Focus { focus } if focus.resting => t.focus_go_work,
            WidgetKind::Focus { .. } => t.focus_go_rest,
            _ => t.widget_timer_over,
        });
        self.each_pages(|pages| {
            for widget in pages.pages.iter_mut().flat_map(|p| &mut p.widgets) {
                if ended(&widget.kind).is_none() {
                    continue;
                }
                match &mut widget.kind {
                    WidgetKind::Timer { ends, left, .. } => (*ends, *left) = (None, Some(0)),
                    WidgetKind::Focus { focus } => {
                        focus.go_on(now, day);
                    }
                    _ => {}
                }
            }
        });
        self.pages_dirty = true;
        if let Some(said) = said {
            crate::alerts::preview(TIMER_SOUND);
            self.notice = Some((said, Instant::now()));
            self.mark_chrome();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ticker::{Tick, tick_on};
    use super::*;

    #[test]
    fn a_place_goes_to_the_page_and_back() {
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            for width in [1366.0f32, 1919.0, 2560.0] {
                let area = RectF::new(37.0, 86.0, width, 900.0);
                for place in [Place::new(-398, 128, 796, 80), Place::new(13, 0, 165, 171)] {
                    let rect = RectF::new(place.x as f32, place.y as f32, place.w as f32, place.h as f32);
                    assert_eq!(place_of(super::super::on_page(rect, area, s, 0.0), area, s), place, "{width} at {s}");
                }
            }
        }
    }

    #[test]
    fn a_timer_counts_down_stops_and_is_over() {
        assert_eq!(timer_left(300, None, None, 5), Some(300_000));
        assert_eq!(timer_left(300, Some(10_000), None, 4_000), Some(6_000));
        assert_eq!(timer_left(300, Some(10_000), None, 10_000), None);
        assert_eq!(timer_left(300, None, Some(1_500), 0), Some(1_500));
        assert_eq!(timer_left(300, None, Some(0), 0), None);
        assert_eq!((span(5), span(300), span(3_723)), ("0:05".into(), "5:00".into(), "1:02:03".into()));
    }

    #[test]
    fn each_widget_changes_when_what_it_shows_does() {
        let (minute, day) = (30_000, 40_000_000);
        let next = |kind: WidgetKind| next_change(&kind, 1_000_250, minute, day);
        assert_eq!(next(WidgetKind::Clock { face: ClockFace::Digital, seconds: false }), Some(30_015));
        assert_eq!(next(WidgetKind::Clock { face: ClockFace::Hands, seconds: true }), Some(765));
        assert_eq!(next(WidgetKind::Date), Some(3_600_015));
        assert_eq!(next(WidgetKind::Timer { seconds: 60, ends: Some(1_005_000), left: None }), Some(765));
        assert_eq!(next(WidgetKind::Slides { folder: "f".into(), every: 60 }), Some(19_765));
        for still in [
            WidgetKind::Timer { seconds: 60, ends: None, left: None },
            WidgetKind::Stopwatch { since: None, gathered: 9 },
            WidgetKind::Note { text: String::new() },
            WidgetKind::Slides { folder: String::new(), every: 60 },
        ] {
            assert_eq!(next(still.clone()), None, "{still:?}");
        }
    }

    #[test]
    fn a_folder_is_read_away_from_the_window_and_kept_until_read_again() {
        let folder = std::env::temp_dir().join(format!("mako-slides-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["b.png", "a.JPG", "notas.txt"] {
            std::fs::write(folder.join(name), b"x").unwrap();
        }
        let path = folder.to_string_lossy().into_owned();
        let mut photos = Photos::new(AppWakeHandle::noop_for_test());
        let read = |photos: &mut Photos| {
            let until = Instant::now() + Duration::from_secs(20);
            while !photos.take() {
                assert!(Instant::now() < until, "never read");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        assert!(photos.folder(&path).is_none(), "nothing waits for the disk");
        read(&mut photos);
        let names = |files: &[PathBuf]| files.iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(names(photos.folder(&path).unwrap()), ["a.JPG", "b.png"]);
        // Read again, it shows what it had until then.
        std::fs::remove_file(folder.join("b.png")).unwrap();
        photos.folders.values_mut().for_each(|l| l.fresh = false);
        assert_eq!(photos.folder(&path).unwrap().len(), 2);
        read(&mut photos);
        assert_eq!(names(photos.folder(&path).unwrap()), ["a.JPG"]);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_slide_show_goes_round() {
        assert_eq!([0, 60, 120, 180].map(|secs| slide_at(secs, 60, 0, 3)), [0, 1, 2, 0]);
        assert_eq!(slide_at(60, 60, 1, 3), 2);
        assert_eq!(slide_at(60, 0, 0, 0), 0);
        for count in [1, 2, 3, 7, 12, 100] {
            let mut all: Vec<usize> = (0..count).map(|n| shuffled_at(n, count)).collect();
            assert!(count < 7 || all.windows(2).any(|two| two[1] != two[0] + 1), "{all:?}");
            all.sort_unstable();
            assert!(all.iter().copied().eq(0..count), "each once before any is seen again");
        }
    }

    #[test]
    fn a_window_made_again_is_woken_for_what_is_waited_for() {
        let mut live = Live::new(AppWakeHandle::noop_for_test());
        let nowhere = std::env::temp_dir().join("sonari-no-such-folder");
        live.ticker.set(Some(Instant::now() + Duration::from_secs(3600)));
        live.photos.want((nowhere.join("a.png"), 64));
        assert!(live.photos.folder(&nowhere.to_string_lossy()).is_none());
        let before = live.ticker.shared.clone();
        live.wakes(AppWakeHandle::noop_for_test());
        assert!(before.0.lock().unwrap().closed, "the thread that wakes the old window ends");
        assert!(!live.ticker.started && live.ticker.shared.0.lock().unwrap().at.is_none());
        assert!(live.photos.ask.is_none() && live.photos.asked.is_empty());
        assert!(live.photos.folders.values().all(|l| !l.fresh), "read again when next shown");
    }

    #[test]
    fn a_moment_that_came_is_not_put_off() {
        let (now, second) = (Instant::now(), Duration::from_secs(1));
        let mut tick = Tick { at: Some(now + second), ..Tick::default() };
        assert!(!tick.put(Some(now + second * 2), now) && !tick.rang, "not yet");
        assert_eq!(tick.at, Some(now + second), "and it still waits for that one");
        assert!(tick.put(Some(now + second * 3), now + second * 2) && tick.rang, "a frame was quicker than the thread");
        assert_eq!(tick.at, Some(now + second * 3), "and it goes on to the next");
        tick.rang = false;
        assert!(tick.put(None, now + second * 4) && tick.rang, "nor is the last one lost");
        assert!(!tick.put(None, now + second * 5));
    }

    #[test]
    fn the_ticker_wakes_once_at_its_moment() {
        let shared: Arc<(Mutex<Tick>, Condvar)> = Arc::default();
        shared.0.lock().unwrap().at = Some(Instant::now() + Duration::from_millis(20));
        let (say, said) = channel();
        let theirs = shared.clone();
        let thread = std::thread::spawn(move || tick_on(&theirs, || say.send(()).unwrap()));
        said.recv_timeout(Duration::from_secs(5)).expect("woken");
        assert!(said.recv_timeout(Duration::from_millis(60)).is_err(), "once");
        assert!(shared.0.lock().unwrap().rang);
        shared.0.lock().unwrap().closed = true;
        shared.1.notify_all();
        thread.join().unwrap();
    }
}
