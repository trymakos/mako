//! What the panel has on it for what is chosen and for the page, and what each control of it does
//! to them. Pure: the words are measured by whom asks for them.

use shell_core::calendar::cities::{City, find_city, search_cities};
use shell_core::calendar::date::Date;
use shell_core::calendar::text::{format_date, parse_date};
use shell_core::i18n::format::format_percent;
use shell_core::i18n::{Language, fill, ui_strings};
use shell_core::sonari::settings::StartBackground;
use shell_core::sonari::start::feed::asked;
use shell_core::sonari::start::focus;
use shell_core::sonari::start::layout::Align;
use shell_core::sonari::start::presets::Preset;
use shell_core::sonari::start::templates::Template;
use shell_core::sonari::start::units::{Measure, unit_of};
use shell_core::sonari::start::weather::Found;
use shell_core::sonari::start::{
    CORNER, ClockFace, DEEPEST, Grid, Group, Kind, MOST_MARGIN, MOST_PAGES, Material, PageBackground, ROUNDEST, Size, StartBoard, Step, Widget, WidgetKind, WidgetLook,
};
use shell_core::sonari::start::shows::MOST;
use shell_core::SonariStrings;

use super::edit::Edit;
use super::live::FASTEST_SLIDES;
use super::gallery;
use super::panel::{Card, Command, Field, Push, Row, Section, Shown, Sign, Tab, Whose, read_color, written_color};
use super::weather::Search;
use crate::sonari::start_work::Background;

/// How far apart a slider's steps are.
const DEPTH_STEP: u16 = 5;
const BLUR_STEP: u8 = 2;
const MARGIN_STEP: u16 = 4;
/// How long a slide show may leave a picture, in seconds.
pub(super) const EVERY: [u32; 7] = [10, 30, 60, 300, 900, 1800, 3600];
/// The longest the words over a widget are, in letters.
const LONGEST_NAME: usize = 60;
/// The longest timer, in minutes.
const LONGEST: u32 = 24 * 60;
/// The most cities offered for what is typed, and shown by a world clock.
const OFFERED: usize = 5;
const MOST_CITIES: usize = 8;

/// All the rows are made from.
pub(super) struct Told<'a> {
    pub t: &'a SonariStrings,
    pub lang: Language,
    pub today: Date,
    pub edit: &'a Edit,
    /// What is behind the page now, whoever says it.
    pub background: Background,
    /// The name of the folder of Favorites the widget chosen shows.
    pub folder: String,
    pub weather: &'a Search,
    /// What is being typed in the panel.
    pub typing: Option<(Field, &'a str)>,
    pub search: &'a str,
    pub group: Option<Group>,
    /// How large the gallery has them, when not as suits each.
    pub size: Option<Size>,
    /// What the gallery has last: the page has the only one it can have.
    pub had: &'a [Kind],
    /// The parts of the panel that are open.
    pub unfolded: &'a [Section],
    /// Whose the window's buttons are and where downloads go, as they are called.
    pub own: [String; 2],
    /// The Start Page is as Sonari comes with it, behind it too.
    pub as_new: bool,
}

/// What a control was set to.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Value<'a> {
    /// One of its choices, or a slider's step.
    At(usize),
    On(bool),
    Color(Option<u32>),
    Said(&'a str),
}

pub(in crate::sonari) fn kind_name(t: &SonariStrings, kind: Kind) -> &'static str {
    match kind {
        Kind::Search => t.widget_name_search,
        Kind::Favorites => t.start_favorites,
        Kind::Folder => t.widget_name_folder,
        Kind::Shortcut => t.widget_name_shortcut,
        Kind::Frequent => t.start_frequent,
        Kind::Closed => t.start_recently_closed,
        Kind::Reading => t.start_reading_list,
        Kind::Tabs => t.widget_tabs,
        Kind::Downloads => t.downloads_title,
        Kind::Monitor => t.monitor_title,
        Kind::Privacy => t.privacy_report,
        Kind::Clock => t.widget_name_clock,
        Kind::World => t.widget_name_world,
        Kind::Date => t.widget_name_date,
        Kind::Calendar => t.widget_name_calendar,
        Kind::Countdown => t.widget_name_countdown,
        Kind::Timer => t.widget_name_timer,
        Kind::Stopwatch => t.widget_stopwatch,
        Kind::Note => t.widget_name_note,
        Kind::Todos => t.widget_todos,
        Kind::Photo => t.widget_name_photo,
        Kind::Slides => t.widget_name_slides,
        Kind::Computer => t.widget_name_computer,
        Kind::Media => t.widget_name_media,
        Kind::Weather => t.widget_name_weather,
        Kind::History => t.widget_name_history,
        Kind::Activity => t.widget_name_activity,
        Kind::Groups => t.groups_title,
        Kind::Feed => t.widget_name_feed,
        Kind::Sun => t.widget_name_sun,
        Kind::Moon => t.widget_name_moon,
        Kind::Year => t.widget_name_year,
        Kind::Focus => t.widget_name_focus,
        Kind::Habits => t.widget_name_habits,
        Kind::Calculator => t.widget_name_calculator,
        Kind::Convert => t.widget_name_convert,
        Kind::Currency => t.widget_name_currency,
        Kind::Qr => t.widget_name_qr,
        Kind::Battery => t.widget_name_battery,
        Kind::Storage => t.widget_name_storage,
    }
}

pub(super) fn group_name(t: &SonariStrings, group: Option<Group>) -> &'static str {
    match group {
        None => t.widget_group_all,
        Some(Group::Browsing) => t.widget_group_browsing,
        Some(Group::Time) => t.widget_group_time,
        Some(Group::Writing) => t.widget_group_writing,
        Some(Group::Pictures) => t.widget_group_pictures,
        Some(Group::Tools) => t.widget_group_tools,
        Some(Group::Computer) => t.widget_group_computer,
    }
}

pub(super) fn template_name(t: &SonariStrings, template: Template) -> &'static str {
    match template {
        Template::Classic => t.page_template_classic,
        Template::Minimal => t.page_template_minimal,
        Template::Focus => t.page_template_focus,
        Template::Dashboard => t.page_template_dashboard,
        Template::Reader => t.page_template_reader,
        Template::Study => t.page_template_study,
        Template::News => t.page_template_news,
        Template::Travel => t.page_template_travel,
        Template::Photos => t.page_template_photos,
        Template::Tools => t.page_template_tools,
    }
}

fn preset_name(t: &SonariStrings, preset: Preset) -> &'static str {
    match preset {
        Preset::Glass => t.look_glass,
        Preset::Clear => t.look_clear,
        Preset::Sea => t.look_preset_sea,
        Preset::Leaf => t.look_preset_leaf,
        Preset::Dusk => t.look_preset_dusk,
        Preset::Paper => t.look_preset_paper,
        Preset::Ink => t.look_preset_ink,
        Preset::Flat => t.look_flat,
        Preset::Bare => t.look_bare,
    }
}

pub(super) fn material_name(t: &SonariStrings, material: Material) -> &'static str {
    match material {
        Material::Glass => t.look_glass,
        Material::Clear => t.look_clear,
        Material::Tinted => t.look_tinted,
        Material::Solid => t.look_solid,
        Material::Flat => t.look_flat,
        Material::Bare => t.look_bare,
    }
}

pub(super) fn page_name(t: &SonariStrings, page: &StartBoard, n: usize) -> String {
    if page.name.is_empty() { fill(t.page_number, &[&(n + 1)]) } else { page.name.clone() }
}

/// What is behind the page as it is offered: as Settings has it, then each; the last is colours.
pub(super) fn backgrounds(t: &SonariStrings) -> [&'static str; 6] {
    [t.page_bg_settings, t.page_bg_wallpaper, t.page_bg_space, t.page_bg_picture, t.page_bg_plain, t.page_bg_colors]
}

/// Which of [`backgrounds`] the page has.
pub(super) fn background_at(page: &StartBoard) -> usize {
    match page.background {
        None => 0,
        Some(PageBackground::Wallpaper) => 1,
        Some(PageBackground::Space) => 2,
        Some(PageBackground::Picture { .. }) => 3,
        Some(PageBackground::Plain) => 4,
        Some(PageBackground::Colors { .. }) => 5,
    }
}

pub(super) fn every_name(t: &SonariStrings, secs: u32) -> String {
    match secs {
        3600 => t.option_every_hour.to_string(),
        60 => t.option_every_minute.to_string(),
        s if s >= 60 => fill(t.option_every_minutes, &[&(s / 60)]),
        s => fill(t.option_every_seconds, &[&s]),
    }
}

/// How many of what it lists a widget shows at most, in words.
pub(super) fn most_name(t: &SonariStrings, most: Option<u16>) -> String {
    most.map_or_else(|| t.option_all.to_string(), |most| most.to_string())
}

/// What all of `these` have in common.
fn common<T: PartialEq>(mut these: impl Iterator<Item = T>) -> Option<T> {
    let first = these.next()?;
    these.all(|other| other == first).then_some(first)
}

fn strings<const N: usize>(names: [&str; N]) -> Vec<String> {
    names.map(str::to_string).to_vec()
}

fn push(label: &str, command: Command, enabled: bool) -> Push {
    Push { label: label.to_string(), command, enabled, strong: false }
}

impl Told<'_> {
    /// The panel's rows, and how many of them are always seen; `wide` DIPs are for the gallery's
    /// cards. `wrap` puts words in lines.
    pub(super) fn rows(&self, tab: Tab, wide: f32, wrap: &mut dyn FnMut(&str) -> Vec<String>) -> (Vec<Row>, usize) {
        match tab {
            Tab::Widgets => self.gallery(wide, wrap),
            Tab::Selected => (self.selected(wrap), 0),
            Tab::Page => (self.page(wrap), 0),
        }
    }

    /// What the panel is about.
    pub(super) fn title(&self, tab: Tab) -> String {
        match (tab, self.chosen().as_slice()) {
            (Tab::Selected, [one]) => kind_name(self.t, one.kind.kind()).to_string(),
            (Tab::Selected, many) => fill(self.t.arrange_many, &[&many.len()]),
            _ => self.t.arrange_page.to_string(),
        }
    }

    /// The name of `section`, which opens it. Whether it is open.
    fn fold(&self, section: Section, name: &str, rows: &mut Vec<Row>) -> bool {
        let open = self.unfolded.contains(&section);
        rows.push(Row::Fold { section, name: name.to_string(), open });
        open
    }

    fn chosen(&self) -> Vec<&Widget> {
        let page = self.edit.page();
        self.edit.selected.iter().filter_map(|&id| page.widget(id)).collect()
    }

    fn selected(&self, wrap: &mut dyn FnMut(&str) -> Vec<String>) -> Vec<Row> {
        let t = self.t;
        let chosen = self.chosen();
        if chosen.is_empty() {
            return Vec::new();
        }
        let mut rows = vec![self.size_row(&chosen)];
        match chosen.as_slice() {
            [one] => {
                self.options(&one.kind, wrap, &mut rows);
                self.shown(one, wrap, &mut rows);
            }
            many => {
                let loose = many.iter().filter(|w| !w.locked).count();
                rows.push(Row::Heading(t.arrange_heading.to_string()));
                rows.push(Row::Signs([Align::Left, Align::Middle, Align::Right, Align::Top, Align::Center, Align::Bottom].map(|how| (Sign::Align(how), loose > 1)).to_vec()));
                rows.push(Row::Signs([true, false].map(|across| (Sign::Distribute(across), loose > 2)).to_vec()));
                rows.push(Row::Buttons(vec![push(t.arrange_same_size, Command::SameSize, loose > 1)]));
            }
        }
        self.looks(Whose::Widgets, wrap, &mut rows);
        if chosen.iter().any(|w| w.kind.kind().has_title()) {
            rows.push(Row::Switch { field: Field::Title, name: t.look_title.to_string(), on: chosen.iter().filter(|w| w.kind.kind().has_title()).all(|w| w.title) });
        }
        if let [one] = chosen.as_slice()
            && one.title
            && one.kind.kind().has_name()
        {
            rows.push(self.text(Field::Heading, t.option_heading, one.shows.name.clone(), kind_name(t, one.kind.kind()), |_| true));
        }
        if chosen.iter().any(|w| w.kind.kind().grows()) {
            rows.push(Row::Switch { field: Field::Grows, name: t.look_grows.to_string(), on: chosen.iter().filter(|w| w.kind.kind().grows()).all(|w| w.grows) });
        }
        rows.push(Row::Switch { field: Field::Locked, name: t.look_locked.to_string(), on: chosen.iter().all(|w| w.locked) });
        let twice = chosen.iter().any(|w| !w.kind.kind().only_once());
        let mut buttons = vec![push(t.arrange_remove, Command::Remove, true)];
        // One the page can have only once has no such button: dead, it would say nothing of why.
        if twice {
            buttons.insert(0, push(t.arrange_duplicate, Command::Duplicate, true));
        }
        rows.push(Row::Buttons(buttons));
        rows
    }

    fn size_row(&self, chosen: &[&Widget]) -> Row {
        let t = self.t;
        let size = |w: &&Widget| w.kind.kind().size_of((w.place.w, w.place.h));
        Row::Segments {
            field: Field::Size,
            name: t.widget_size.to_string(),
            names: strings([t.widget_size_s, t.widget_size_m, t.widget_size_l, t.widget_size_xl]),
            at: common(chosen.iter().map(size)).flatten().and_then(|s| Size::ALL.iter().position(|&o| o == s)),
        }
    }

    fn text(&self, field: Field, name: &str, kept: String, hint: &str, right: impl Fn(&str) -> bool) -> Row {
        let typed = self.typing.filter(|(f, _)| *f == field).map(|(_, text)| text);
        Row::Text { field, name: name.to_string(), wrong: typed.is_some_and(|text| !text.trim().is_empty() && !right(text)), value: kept, hint: hint.to_string() }
    }

    /// Colours to choose from; the user's own is written in a field under them.
    fn colors(&self, field: Field, name: &str, value: Option<u32>, rows: &mut Vec<Row>) {
        rows.push(Row::Colors { field, name: name.to_string(), value });
        if self.typing.is_some_and(|(f, _)| f == field) {
            rows.push(self.text(field, "", value.map(written_color).unwrap_or_default(), self.t.look_code, |text| read_color(text).is_some()));
        }
    }

    /// What this kind of widget alone has to be set.
    fn options(&self, kind: &WidgetKind, wrap: &mut dyn FnMut(&str) -> Vec<String>, rows: &mut Vec<Row>) {
        let t = self.t;
        let typed = |field: Field| self.typing.filter(|(f, _)| *f == field).map_or("", |(_, text)| text);
        let mut own = Vec::new();
        match kind {
            WidgetKind::Clock { face, seconds } => {
                own.push(Row::Segments {
                    field: Field::Face,
                    name: t.option_face.to_string(),
                    names: strings([t.option_digital, t.option_hands]),
                    at: Some(usize::from(*face == ClockFace::Hands)),
                });
                own.push(Row::Switch { field: Field::Seconds, name: t.option_seconds.to_string(), on: *seconds });
            }
            WidgetKind::World { cities } => {
                for (n, name) in cities.iter().enumerate() {
                    let city = find_city(name);
                    own.push(Row::Line {
                        name: city.map_or(name.as_str(), |c| c.name(self.lang)).to_string(),
                        detail: city.map(|c| c.country(self.lang).to_string()).unwrap_or_default(),
                        command: None,
                        remove: Some(Command::RemoveCity(n)),
                        on: false,
                    });
                }
                if cities.len() < MOST_CITIES {
                    own.push(self.text(Field::City, t.option_add_city, String::new(), t.option_city, |_| true));
                    let text = typed(Field::City);
                    let found = offered(cities, text, self.lang);
                    if found.is_empty() && !text.trim().is_empty() {
                        own.push(Row::Words(wrap(t.option_no_city)));
                    }
                    own.extend(found.into_iter().enumerate().map(|(n, city)| Row::Line {
                        name: city.name(self.lang).to_string(),
                        detail: city.country(self.lang).to_string(),
                        command: Some(Command::AddCity(n)),
                        remove: None,
                        on: false,
                    }));
                }
            }
            WidgetKind::Countdown { name, day } => {
                own.push(self.text(Field::Name, t.option_name, name.clone(), t.option_name, |_| true));
                own.push(self.text(Field::Day, t.option_day, format_date(*day, self.lang), &format_date(*day, self.lang), |text| parse_date(text, self.lang, self.today).is_some()));
            }
            WidgetKind::Timer { seconds, .. } => own.push(self.text(Field::Minutes, t.option_minutes, minutes(*seconds, t), "5", |text| read_minutes(text).is_some())),
            WidgetKind::Note { .. } => own.push(Row::Buttons(vec![push(t.option_write, Command::Write, true)])),
            WidgetKind::Todos { .. } => own.push(Row::Buttons(vec![push(t.widget_add_todo, Command::Write, true)])),
            WidgetKind::Photo { .. } => own.push(Row::Buttons(vec![push(t.option_choose_photo, Command::ChoosePhoto, true)])),
            WidgetKind::Slides { every, .. } => {
                own.push(Row::Buttons(vec![push(t.option_choose_pictures, Command::ChoosePictures, true)]));
                own.push(Row::Choice { field: Field::Every, name: t.option_every.to_string(), value: every_name(t, *every) });
            }
            WidgetKind::Folder { .. } => own.push(Row::Choice { field: Field::Folder, name: t.option_folder.to_string(), value: self.folder.clone() }),
            WidgetKind::Shortcut { url, name } => {
                own.push(self.text(Field::Address, t.shortcut_address, url.clone(), t.shortcut_address, |_| true));
                own.push(self.text(Field::Name, t.shortcut_name, name.clone(), t.shortcut_name, |_| true));
            }
            WidgetKind::Weather { city, .. } | WidgetKind::Sun { city, .. } => {
                if !city.is_empty() {
                    own.push(Row::Line { name: city.clone(), detail: String::new(), command: None, remove: Some(Command::RemoveCity(0)), on: true });
                }
                own.push(self.text(Field::City, t.option_city, String::new(), t.option_city, |_| true));
                own.push(Row::Buttons(vec![push(t.option_find_city, Command::FindCity, typed(Field::City).trim().chars().count() > 1)]));
                match self.weather {
                    Search::Nothing => {}
                    Search::Busy => own.push(Row::Words(wrap(t.option_looking))),
                    Search::Failed => own.push(Row::Words(wrap(t.widget_weather_none))),
                    Search::Found(found) if found.is_empty() => own.push(Row::Words(wrap(t.option_no_city))),
                    Search::Found(found) => own.extend(found.iter().take(OFFERED).enumerate().map(|(n, Found { name, detail, .. })| Row::Line {
                        name: name.clone(),
                        detail: detail.clone(),
                        command: Some(Command::AddCity(n)),
                        remove: None,
                        on: false,
                    })),
                }
                let WidgetKind::Weather { fahrenheit, .. } = kind else {
                    own.push(Row::Words(wrap(t.option_sun_note)));
                    return rows.append(&mut own);
                };
                own.push(Row::Words(wrap(t.option_weather_note)));
                own.push(Row::Segments {
                    field: Field::Unit,
                    name: t.option_unit.to_string(),
                    names: strings([t.option_celsius, t.option_fahrenheit]),
                    at: Some(usize::from(*fahrenheit)),
                });
            }
            WidgetKind::Feed { address } => {
                own.push(self.text(Field::Address, t.option_feed, address.clone(), t.shortcut_address, |text| asked(text).is_some()));
                own.push(Row::Words(wrap(t.option_feed_note)));
            }
            WidgetKind::Focus { focus } => {
                own.push(self.text(Field::Minutes, t.option_focus_work, focus.work.to_string(), "25", |text| read_part(text).is_some()));
                own.push(self.text(Field::Rest, t.option_focus_rest, focus.rest.to_string(), "5", |text| read_part(text).is_some()));
            }
            WidgetKind::Habits { .. } => own.push(Row::Buttons(vec![push(t.habit_add, Command::Write, true)])),
            WidgetKind::Convert { from, to, .. } => {
                let measure = unit_of(from).map(|unit| unit.measure).unwrap_or_default();
                own.push(Row::Choice { field: Field::Measure, name: t.option_measure.to_string(), value: measure_name(t, measure).to_string() });
                own.push(Row::Choice { field: Field::From, name: t.option_from.to_string(), value: from.clone() });
                own.push(Row::Choice { field: Field::To, name: t.option_to.to_string(), value: to.clone() });
            }
            WidgetKind::Currency { from, to, .. } => {
                own.push(Row::Choice { field: Field::From, name: t.option_from.to_string(), value: from.clone() });
                own.push(Row::Choice { field: Field::To, name: t.option_to.to_string(), value: to.clone() });
                own.push(Row::Words(wrap(t.option_rates_note)));
            }
            WidgetKind::Qr { text } => {
                own.push(self.text(Field::Words, t.option_qr, text.clone(), t.qr_hint, |_| true));
                own.push(Row::Words(wrap(t.option_qr_note)));
            }
            _ => {}
        }
        rows.append(&mut own);
    }

    /// What is chosen of what this widget shows.
    fn shown(&self, one: &Widget, wrap: &mut dyn FnMut(&str) -> Vec<String>, rows: &mut Vec<Row>) {
        let (t, shows, kind) = (self.t, &one.shows, one.kind.kind());
        let switch = |field: Field, name: &str, on: bool| Row::Switch { field, name: name.to_string(), on };
        let choose = |field: Field, name: &str, names: Vec<String>, at: usize| Row::Segments { field, name: name.to_string(), names, at: Some(at) };
        let steps = || strings([t.widget_size_s, t.widget_size_m, t.widget_size_l]);
        let step = |step: Step| Step::ALL.iter().position(|&one| one == step).unwrap_or(1);
        // Safari's own cards of what is visited often are of one size.
        let cards = kind == Kind::Frequent && one.look.over(self.edit.page().look).material() == Material::Flat;
        if kind.has_icons() {
            rows.push(choose(Field::Listed, t.option_as, strings([t.option_as_icons, t.option_as_list]), usize::from(shows.lines)));
            if !shows.lines && !cards {
                rows.push(choose(Field::Icons, t.option_icons, steps(), step(shows.icons)));
                rows.push(switch(Field::Names, t.option_names, !shows.nameless));
            }
        }
        if kind.has_most() {
            rows.push(Row::Choice { field: Field::Most, name: t.option_most.to_string(), value: most_name(t, shows.most) });
        }
        match &one.kind {
            WidgetKind::Clock { .. } | WidgetKind::World { .. } => {
                if kind == Kind::Clock {
                    rows.push(switch(Field::Day, t.option_show_day, !shows.dayless));
                }
                let at = shows.h24.map_or(0, |h24| if h24 { 1 } else { 2 });
                rows.push(choose(Field::Hours, t.option_hours, strings([t.page_windows, t.option_hours_24, t.option_hours_12]), at));
            }
            WidgetKind::Calendar => {
                let [sunday, monday, ..] = ui_strings(self.lang).weekdays_short;
                rows.push(choose(Field::Weekday, t.option_week, strings([sunday, monday]), usize::from(shows.monday)));
            }
            WidgetKind::Note { .. } => {
                rows.push(choose(Field::Letters, t.option_letters, steps(), step(shows.letters)));
                rows.push(switch(Field::Middle, t.option_middle, shows.middle));
            }
            WidgetKind::Todos { items } => {
                rows.push(switch(Field::Undone, t.option_undone, shows.undone));
                rows.push(Row::Buttons(vec![push(t.option_clear_done, Command::ClearDone, items.iter().any(|todo| todo.done))]));
            }
            WidgetKind::Photo { .. } => rows.push(switch(Field::Whole, t.option_whole, shows.whole)),
            WidgetKind::Slides { .. } => {
                rows.push(switch(Field::Whole, t.option_whole, shows.whole));
                rows.push(switch(Field::Shuffled, t.option_shuffled, shows.shuffled));
            }
            _ => {}
        }
        if kind.has_order() || matches!(kind, Kind::Favorites | Kind::Folder) {
            rows.push(Row::Words(wrap(t.option_drag_note)));
        }
    }

    /// The looks that are ready made and, under them, what each is made of.
    fn looks(&self, whose: Whose, wrap: &mut dyn FnMut(&str) -> Vec<String>, rows: &mut Vec<Row>) {
        let t = self.t;
        let page = self.edit.page();
        let looks: Vec<WidgetLook> = match whose {
            Whose::Page => vec![page.look],
            Whose::Widgets => self.chosen().iter().map(|w| w.look.over(page.look)).collect(),
        };
        let name = if whose == Whose::Page { t.page_look } else { t.look_heading };
        rows.push(Row::Heading(name.to_string()));
        let worn = common(looks.iter().map(|&look| Preset::of(look))).flatten();
        let card = |&one: &Preset| Card { shown: Shown::Look(whose, one), name: preset_name(t, one), there: false, on: worn == Some(one) };
        rows.extend(Preset::ALL.chunks(gallery::LOOKS).map(|line| Row::Cards(line.iter().map(card).collect())));
        if !self.fold(Section::Fine(whose), t.look_fine, rows) {
            return;
        }
        let material = common(looks.iter().map(|l| l.material()));
        // Of several that are not the same, none is told.
        let worn = material.map_or("\u{2014}", |m| material_name(t, m));
        rows.push(Row::Choice { field: Field::Material(whose), name: t.look_material.to_string(), value: worn.to_string() });
        let first = looks.first().copied().unwrap_or_default();
        // Neither has a glass to bend.
        if material.is_none_or(|m| m.is_glass() && m != Material::Solid) {
            let depth = (first.depth() * 100.0).round() as u16;
            rows.push(Row::Slider {
                field: Field::Depth(whose),
                name: t.look_depth.to_string(),
                value: format_percent(&depth.to_string(), self.lang),
                at: usize::from(depth / DEPTH_STEP),
                steps: usize::from(DEEPEST / DEPTH_STEP) + 1,
            });
        }
        if material != Some(Material::Bare) {
            let corner = first.corner().round() as u16;
            rows.push(Row::Slider { field: Field::Corner(whose), name: t.look_corner.to_string(), value: corner.to_string(), at: usize::from(corner), steps: usize::from(ROUNDEST) + 1 });
            self.colors(Field::Tint(whose), t.look_tint, common(looks.iter().map(|l| l.tint)).flatten(), rows);
        }
        self.colors(Field::Accent(whose), t.look_accent, common(looks.iter().map(|l| l.accent)).flatten(), rows);
        match whose {
            Whose::Widgets => rows.push(Row::Buttons(vec![push(t.look_same, Command::PlainLook, self.chosen().iter().any(|w| w.look != WidgetLook::default()))])),
            Whose::Page => {
                rows.push(Row::Words(wrap(t.page_look_note)));
                let pages = &self.edit.pages.pages;
                if pages.len() > 1 {
                    rows.push(Row::Buttons(vec![push(t.look_everywhere, Command::LookEverywhere, pages.iter().any(|p| p.look != page.look))]));
                }
            }
        }
    }

    fn page(&self, wrap: &mut dyn FnMut(&str) -> Vec<String>) -> Vec<Row> {
        let t = self.t;
        let page = self.edit.page();
        let pages = &self.edit.pages.pages;
        let behind = &self.background;
        let mut rows = vec![
            Row::Choice { field: Field::Background, name: t.page_background.to_string(), value: backgrounds(t)[background_at(page)].to_string() },
        ];
        if let Some(PageBackground::Colors { top, bottom }) = page.background {
            self.colors(Field::Top, t.page_top, Some(top), &mut rows);
            self.colors(Field::Foot, t.page_foot, Some(bottom), &mut rows);
        }
        if behind.from != StartBackground::Plain {
            rows.push(Row::Slider {
                field: Field::Blur,
                name: t.page_blur.to_string(),
                value: format_percent(&behind.blur.to_string(), self.lang),
                at: usize::from(behind.blur / BLUR_STEP),
                steps: usize::from(100 / BLUR_STEP) + 1,
            });
            rows.push(Row::Slider { field: Field::Dim, name: t.page_dim.to_string(), value: format_percent(&behind.dim.to_string(), self.lang), at: usize::from(behind.dim), steps: 101 });
        }
        self.looks(Whose::Page, wrap, &mut rows);

        if self.fold(Section::Ready, t.page_templates, &mut rows) {
            rows.push(Row::Words(wrap(t.page_template_note)));
            let card = |&one: &Template| Card { shown: Shown::Page(one), name: template_name(t, one), there: false, on: false };
            rows.extend(Template::ALL.chunks(gallery::PAGES).map(|line| Row::Cards(line.iter().map(card).collect())));
        }

        if self.fold(Section::Layout, t.page_layout, &mut rows) {
            rows.push(Row::Segments {
                field: Field::Grid,
                name: t.page_grid.to_string(),
                names: strings([t.page_grid_free, t.page_grid_fine, t.page_grid_medium, t.page_grid_wide]),
                at: Grid::ALL.iter().position(|&g| g == page.grid),
            });
            rows.push(Row::Slider {
                field: Field::Margin,
                name: t.page_margin.to_string(),
                value: page.margin.to_string(),
                at: usize::from(page.margin / MARGIN_STEP),
                steps: usize::from(MOST_MARGIN / MARGIN_STEP) + 1,
            });
            rows.push(Row::Buttons(vec![push(t.arrange_tidy, Command::Tidy, page.widgets.len() > 1)]));
        }

        let (at, count) = (self.edit.pages.current, pages.len());
        if self.fold(Section::Pages, t.page_pages, &mut rows) {
            if count > 1 {
                rows.extend(pages.iter().enumerate().map(|(n, p)| Row::Line { name: page_name(t, p, n), detail: String::new(), command: Some(Command::GoTo(n)), remove: None, on: n == at }));
                rows.push(self.text(Field::PageName, t.option_name, page.name.clone(), &fill(t.page_number, &[&(at + 1)]), |_| true));
                rows.push(Row::Buttons(vec![push(t.page_up, Command::MovePage(true), at > 0), push(t.page_down, Command::MovePage(false), at + 1 < count)]));
            }
            rows.push(Row::Buttons(vec![push(t.page_new, Command::NewPage, count < MOST_PAGES), push(t.page_duplicate, Command::DuplicatePage, count < MOST_PAGES)]));
            if count > 1 {
                rows.push(Row::Buttons(vec![push(t.page_remove, Command::RemovePage, true)]));
            }
        }

        if self.fold(Section::Window, t.page_window, &mut rows) {
            let [buttons, downloads] = &self.own;
            rows.push(Row::Choice { field: Field::WindowButtons, name: t.caption_buttons.to_string(), value: buttons.clone() });
            rows.push(Row::Choice { field: Field::Downloads, name: t.page_save_to.to_string(), value: downloads.clone() });
        }

        if self.fold(Section::File, t.page_file, &mut rows) {
            rows.push(Row::Words(wrap(t.page_file_note)));
            rows.push(Row::Buttons(vec![push(t.page_export, Command::Export, true), push(t.page_import, Command::Import, count < MOST_PAGES)]));
        }
        rows.push(Row::Buttons(vec![push(t.page_reset, Command::Reset, !self.edit.is_own() || !self.as_new)]));
        rows
    }
}

/// The cities offered for `text`, but those there already.
pub(super) fn offered(there: &[String], text: &str, lang: Language) -> Vec<&'static City> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    search_cities(text, lang).into_iter().filter(|city| !there.iter().any(|t| t == city.name_en)).take(OFFERED).collect()
}

/// A timer's time in minutes, with what is over them.
fn minutes(seconds: u32, t: &SonariStrings) -> String {
    match seconds % 60 {
        0 => (seconds / 60).to_string(),
        _ => format!("{:.2}", f64::from(seconds) / 60.0).trim_end_matches('0').replace('.', t.decimal_mark),
    }
}

/// `5`, `1,5` or `1:30` as seconds.
fn read_minutes(text: &str) -> Option<u32> {
    let text = text.trim();
    let seconds = match text.split_once(':') {
        Some((m, s)) => m.trim().parse::<u32>().ok()?.checked_mul(60)?.checked_add(s.trim().parse::<u32>().ok().filter(|s| *s < 60)?)?,
        None => {
            let minutes = text.replace(',', ".").parse::<f64>().ok().filter(|m| (0.0..=f64::from(LONGEST)).contains(m))?;
            (minutes * 60.0).round() as u32
        }
    };
    (1..=LONGEST * 60).contains(&seconds).then_some(seconds)
}

/// How long a part of a focus timer is, in minutes.
fn read_part(text: &str) -> Option<u16> {
    text.trim().parse().ok().filter(|minutes| (1..=focus::LONGEST).contains(minutes))
}

pub(super) fn measure_name(t: &SonariStrings, measure: Measure) -> &'static str {
    match measure {
        Measure::Length => t.measure_length,
        Measure::Weight => t.measure_weight,
        Measure::Warmth => t.measure_warmth,
        Measure::Volume => t.measure_volume,
        Measure::Speed => t.measure_speed,
        Measure::Area => t.measure_area,
        Measure::Time => t.measure_time,
        Measure::Data => t.measure_data,
        Measure::Pressure => t.measure_pressure,
        Measure::Energy => t.measure_energy,
    }
}

/// What the field for `field` holds when it is begun to be typed in.
pub(super) fn text_of(edit: &Edit, field: Field, lang: Language, t: &SonariStrings) -> String {
    let look = |whose: Whose| match whose {
        Whose::Page => edit.page().look,
        Whose::Widgets => edit.chosen().map(|w| w.look).unwrap_or_default(),
    };
    let color = |rgb: Option<u32>| rgb.map(written_color).unwrap_or_default();
    match field {
        Field::PageName => return edit.page().name.clone(),
        Field::Heading => return edit.chosen().map(|w| w.shows.name.clone()).unwrap_or_default(),
        Field::Tint(whose) => return color(look(whose).tint),
        Field::Accent(whose) => return color(look(whose).accent),
        Field::Top | Field::Foot => {
            return match edit.page().background {
                Some(PageBackground::Colors { top, bottom }) => written_color(if field == Field::Top { top } else { bottom }),
                _ => String::new(),
            };
        }
        _ => {}
    }
    match (edit.chosen().map(|w| &w.kind), field) {
        (Some(WidgetKind::Countdown { name, .. } | WidgetKind::Shortcut { name, .. }), Field::Name) => name.clone(),
        (Some(WidgetKind::Countdown { day, .. }), Field::Day) => format_date(*day, lang),
        (Some(WidgetKind::Timer { seconds, .. }), Field::Minutes) => minutes(*seconds, t),
        (Some(WidgetKind::Shortcut { url, .. } | WidgetKind::Feed { address: url }), Field::Address) => url.clone(),
        (Some(WidgetKind::Focus { focus }), Field::Minutes) => focus.work.to_string(),
        (Some(WidgetKind::Focus { focus }), Field::Rest) => focus.rest.to_string(),
        (Some(WidgetKind::Qr { text }), Field::Words) => text.clone(),
        _ => String::new(),
    }
}

/// Sets `field` of what is chosen on the page, or of the page. Whether there was such a thing to
/// set, to such a value.
pub(super) fn put(edit: &mut Edit, field: Field, value: &Value<'_>, lang: Language, today: Date) -> bool {
    let ids = edit.selected.clone();
    let page = edit.page_mut();
    let look = |page: &mut StartBoard, whose: Whose, set: &dyn Fn(&mut WidgetLook)| {
        match whose {
            Whose::Page => set(&mut page.look),
            Whose::Widgets => page.widgets.iter_mut().filter(|w| ids.contains(&w.id)).for_each(|w| set(&mut w.look)),
        }
        true
    };
    match (field, value) {
        (Field::Material(whose), &Value::At(n)) => Material::ALL.get(n).is_some_and(|&m| look(page, whose, &|l| l.material = Some(m))),
        (Field::Depth(whose), &Value::At(n)) => look(page, whose, &|l| l.depth = Some((n as u16 * DEPTH_STEP).min(DEEPEST))),
        (Field::Corner(whose), &Value::At(n)) => look(page, whose, &|l| l.corner = Some((n as u16).min(ROUNDEST)).filter(|&c| whose == Whose::Widgets || c != CORNER)),
        (Field::Tint(whose), &Value::Color(rgb)) => look(page, whose, &|l| l.tint = rgb),
        (Field::Accent(whose), &Value::Color(rgb)) => look(page, whose, &|l| l.accent = rgb),
        (Field::Tint(_) | Field::Accent(_) | Field::Top | Field::Foot, &Value::Said(text)) => read_color(text).is_some_and(|rgb| put(edit, field, &Value::Color(Some(rgb)), lang, today)),
        (Field::Top | Field::Foot, &Value::Color(Some(rgb))) => match &mut page.background {
            Some(PageBackground::Colors { top, bottom }) => {
                *(if field == Field::Top { top } else { bottom }) = rgb;
                true
            }
            _ => false,
        },
        (Field::PageName, &Value::Said(text)) => {
            page.name = text.trim().to_string();
            true
        }
        (Field::Blur, &Value::At(n)) => {
            page.blur = Some((n as u8 * BLUR_STEP).min(100));
            true
        }
        (Field::Dim, &Value::At(n)) => {
            page.dim = Some((n as u8).min(100));
            true
        }
        (Field::Grid, &Value::At(n)) => Grid::ALL.get(n).is_some_and(|&g| {
            page.grid = g;
            true
        }),
        (Field::Margin, &Value::At(n)) => {
            page.margin = (n as u16 * MARGIN_STEP).min(MOST_MARGIN);
            true
        }
        _ => {
            let mut any = false;
            for widget in page.widgets.iter_mut().filter(|w| ids.contains(&w.id)) {
                any |= put_own(widget, field, value, lang, today);
            }
            any
        }
    }
}

/// Sets an option of one widget.
fn put_own(widget: &mut Widget, field: Field, value: &Value<'_>, lang: Language, today: Date) -> bool {
    let kind = widget.kind.kind();
    match (field, value) {
        (Field::Title, &Value::On(on)) if kind.has_title() => widget.title = on,
        (Field::Locked, &Value::On(on)) => widget.locked = on,
        (Field::Grows, &Value::On(on)) if kind.grows() => widget.grows = on,
        (Field::Heading, &Value::Said(text)) if kind.has_name() => widget.shows.name = text.trim().chars().take(LONGEST_NAME).collect(),
        (Field::Listed, &Value::At(n)) if kind.has_icons() => widget.shows.lines = n == 1,
        (Field::Icons | Field::Letters, &Value::At(n)) if kind == Kind::Note || kind.has_icons() => {
            let Some(&step) = Step::ALL.get(n) else {
                return false;
            };
            *(if field == Field::Icons { &mut widget.shows.icons } else { &mut widget.shows.letters }) = step;
        }
        (Field::Names, &Value::On(on)) if kind.has_icons() => widget.shows.nameless = !on,
        // All of them first, and then so many.
        (Field::Most, &Value::At(n)) if kind.has_most() && n <= MOST.len() => widget.shows.most = n.checked_sub(1).map(|n| MOST[n]),
        (Field::Day, &Value::On(on)) if kind == Kind::Clock => widget.shows.dayless = !on,
        (Field::Hours, &Value::At(n)) if matches!(kind, Kind::Clock | Kind::World) => widget.shows.h24 = [None, Some(true), Some(false)].get(n).copied().flatten(),
        (Field::Weekday, &Value::At(n)) if kind == Kind::Calendar => widget.shows.monday = n == 1,
        (Field::Middle, &Value::On(on)) if kind == Kind::Note => widget.shows.middle = on,
        (Field::Undone, &Value::On(on)) if kind == Kind::Todos => widget.shows.undone = on,
        (Field::Whole, &Value::On(on)) if matches!(kind, Kind::Photo | Kind::Slides) => widget.shows.whole = on,
        (Field::Shuffled, &Value::On(on)) if kind == Kind::Slides => widget.shows.shuffled = on,
        _ => match (&mut widget.kind, field, value) {
            (WidgetKind::Clock { face, .. }, Field::Face, &Value::At(n)) => *face = if n == 0 { ClockFace::Digital } else { ClockFace::Hands },
            (WidgetKind::Clock { seconds, .. }, Field::Seconds, &Value::On(on)) => *seconds = on,
            (WidgetKind::Countdown { name, .. } | WidgetKind::Shortcut { name, .. }, Field::Name, &Value::Said(text)) => *name = text.trim().to_string(),
            (WidgetKind::Countdown { day, .. }, Field::Day, &Value::Said(text)) => match parse_date(text, lang, today) {
                Some(date) => *day = date,
                None => return false,
            },
            (WidgetKind::Timer { seconds, ends, left }, Field::Minutes, &Value::Said(text)) => match read_minutes(text) {
                Some(secs) if secs != *seconds => (*seconds, *ends, *left) = (secs, None, None),
                Some(_) => {}
                None => return false,
            },
            (WidgetKind::Shortcut { url, .. }, Field::Address, &Value::Said(text)) => *url = text.trim().to_string(),
            (WidgetKind::Feed { address }, Field::Address, &Value::Said(text)) => match text.trim() {
                "" => address.clear(),
                text if asked(text).is_some() => *address = text.to_string(),
                _ => return false,
            },
            (WidgetKind::Focus { focus }, Field::Minutes | Field::Rest, &Value::Said(text)) => {
                let Some(minutes) = read_part(text) else {
                    return false;
                };
                let part = if field == Field::Rest { &mut focus.rest } else { &mut focus.work };
                if *part != minutes {
                    *part = minutes;
                    focus.reset();
                }
            }
            (WidgetKind::Qr { text: kept }, Field::Words, &Value::Said(text)) => *kept = text.trim().to_string(),
            (WidgetKind::Convert { from, to, .. }, Field::Measure, &Value::At(n)) => {
                let Some(measure) = Measure::ALL.get(n) else {
                    return false;
                };
                if unit_of(from).is_none_or(|unit| unit.measure != *measure) {
                    let (first, other) = measure.first();
                    (*from, *to) = (first.to_string(), other.to_string());
                }
            }
            (WidgetKind::Slides { every, .. }, Field::Every, &Value::At(n)) => match EVERY.get(n) {
                Some(&secs) => *every = secs.max(FASTEST_SLIDES),
                None => return false,
            },
            (WidgetKind::Weather { fahrenheit, .. }, Field::Unit, &Value::At(n)) => *fahrenheit = n == 1,
            _ => return false,
        },
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::sonari::start::{Place, StartPages};
    use shell_core::sonari::settings::{SonariSettings, WindowButtons};
    use shell_core::sonari_strings_in;

    const TODAY: Date = Date::new(2026, 12, 22);
    const OPEN: [Section; 7] =
        [Section::Fine(Whose::Widgets), Section::Fine(Whose::Page), Section::Ready, Section::Layout, Section::Pages, Section::Window, Section::File];

    fn edit(kinds: &[Kind]) -> Edit {
        let widgets = kinds.iter().enumerate().map(|(n, &kind)| Widget::new(n as u64 + 1, WidgetKind::new(kind, TODAY), Place::new(-300, 24 + 400 * n as i32, 164, 164))).collect();
        let page = StartBoard { widgets, ..StartBoard::default() };
        Edit::new(StartPages { pages: vec![page], current: 0 }, StartPages { pages: vec![StartBoard::default()], current: 0 })
    }

    fn told<'a>(edit: &'a Edit, lang: Language, search: &'a str) -> Told<'a> {
        Told {
            t: sonari_strings_in(lang),
            lang,
            today: TODAY,
            edit,
            background: Background { from: StartBackground::Wallpaper, path: String::new(), colors: None, blur: 0, dim: 31, pattern: None },
            folder: String::new(),
            weather: &Search::Nothing,
            typing: None,
            search,
            group: None,
            size: None,
            had: &[],
            unfolded: &OPEN,
            own: crate::sonari::prefs::own_names(&SonariSettings::default(), sonari_strings_in(lang)),
            as_new: true,
        }
    }

    fn rows(told: &Told<'_>, tab: Tab) -> Vec<Row> {
        told.rows(tab, 800.0, &mut |text| vec![text.to_string()]).0
    }

    #[test]
    fn the_gallery_finds_by_name_in_the_users_language_and_by_group() {
        let edit = edit(&[Kind::Search]);
        let of = |told: &Told<'_>| {
            let mut kinds: Vec<Kind> = Vec::new();
            for row in rows(told, Tab::Widgets) {
                let Row::Cards(cards) = row else { continue };
                for card in cards {
                    let Shown::Widget(kind, _) = card.shown else { panic!("only widgets are in the gallery") };
                    assert_eq!(card.there, kind == Kind::Search, "one page has one search field");
                    if kinds.last() != Some(&kind) {
                        kinds.push(kind);
                    }
                }
            }
            kinds
        };
        let found = |lang, text| of(&told(&edit, lang, text));
        assert_eq!(found(Language::PtBr, "relogio mundial"), [Kind::World]);
        assert!(found(Language::EnUs, "clock").contains(&Kind::Clock));
        assert_eq!(found(Language::PtBr, ""), Kind::ALL);
        assert!(found(Language::PtBr, "xyz").is_empty());
        assert_eq!(of(&Told { group: Some(Group::Writing), ..told(&edit, Language::PtBr, "") }), [Kind::Note, Kind::Todos, Kind::Habits]);
    }

    /// What a translation made too long for the panel, of all the languages at once.
    #[test]
    fn no_words_of_the_panel_are_cut_short() {
        use mako_ui::canvas::Canvas;
        use mako_ui::geom::RectF;
        use mako_ui::text::FontFace;
        use mako_ui::tokens::{ThemeTokens, Typography};
        use mako_ui::widgets::text_field::TextField;
        use shell_ports::FontSourcePort;
        use std::collections::HashMap;

        use super::super::draw::PageLook;
        use super::super::cards::Previews;
        use super::super::gallery::sheet_geometry;
        use super::super::panel::{PanelView, WIDTH, panel_geometry};

        let mut scene = crate::sonari::scene::Scene::new(&crate::finder_fonts::Win32FontSource.load_ui_fonts());
        let palette = ThemeTokens::light();
        let (icons, pictures) = (HashMap::new(), HashMap::new());
        let mut all = Vec::new();
        let chosen = |kinds: &[Kind], n: u64| {
            let mut edit = edit(kinds);
            edit.selected = (1..=n).collect();
            edit
        };
        let mut edits: Vec<(String, Tab, Edit)> = Kind::ALL.iter().map(|&kind| (format!("{kind:?}"), Tab::Selected, chosen(&[kind], 1))).collect();
        edits.extend([
            ("many".into(), Tab::Selected, chosen(&[Kind::Clock, Kind::Note, Kind::Date], 3)),
            ("page".into(), Tab::Page, chosen(&[Kind::Clock], 0)),
            ("the other choices".into(), Tab::Page, chosen(&[Kind::Clock], 0)),
            ("gallery".into(), Tab::Widgets, chosen(&[Kind::Clock], 0)),
        ]);
        for (lang, (what, tab, edit)) in Language::ALL.into_iter().flat_map(|lang| edits.iter().map(move |edit| (lang, edit))) {
            let mut told = Told { background: Background { from: StartBackground::Space, ..told(edit, lang, "").background }, ..told(edit, lang, "") };
            if what == "the other choices" {
                let set = SonariSettings { window_buttons: WindowButtons::Windows, downloads_ask: true, ..Default::default() };
                told.own = crate::sonari::prefs::own_names(&set, told.t);
            }
            let (rows, aside) = told.rows(*tab, 760.0, &mut |text| scene.wrapped(text, WIDTH - 34.0, Typography::FOOTNOTE, FontFace::Regular));
            let wide = if *tab == Tab::Widgets { 1040.0 } else { WIDTH };
            let area = RectF::new(0.0, 0.0, wide, 3000.0);
            let view = PanelView {
                geom: if *tab == Tab::Widgets { sheet_geometry(area, &rows, aside, 0.0, 1.0) } else { panel_geometry(area, &rows, 0.0, 1.0) },
                rows,
                tab: *tab,
                title: told.title(*tab),
                scroll: 0.0,
                hover: None,
                pressed: None,
                focus: None,
                search: TextField::new("", 64),
                searching: false,
                typing: None,
                knob: None,
                switch: None,
                previews: 0,
            };
            let look = PageLook { strings: told.t, palette: &palette, scale: 1.0, icons: &icons, pictures: &pictures, cover: None, credit: None, inks: None, pressed: None, links: [0.0; 5] };
            let mut px = vec![0u32; wide as usize * 3000];
            scene.text.watch_cut();
            scene.draw_panel(&mut Canvas::new(&mut px, wide as usize, 3000), &view, &look, &palette, &Previews::default(), shell_core::GlassProfile::default());
            all.extend(scene.text.take_cut().into_iter().map(|words| format!("{lang:?} {what}: {words}")));
        }
        all.dedup();
        assert!(all.is_empty(), "{}", all.join("\n"));
    }

    #[test]
    fn every_kind_has_its_rows_in_every_language() {
        for lang in Language::ALL {
            for kind in Kind::ALL {
                let mut edit = edit(&[kind]);
                edit.selected = vec![1];
                let rows = rows(&told(&edit, lang, ""), Tab::Selected);
                let has = |f: Field| rows.iter().any(|r| r.field() == Some(f));
                assert!(has(Field::Size) && has(Field::Material(Whose::Widgets)) && has(Field::Locked), "{kind:?}");
                assert_eq!(has(Field::Title), kind.has_title(), "{kind:?}");
                assert_eq!(has(Field::Grows), kind.grows(), "{kind:?}");
                assert_eq!((has(Field::Heading), has(Field::Most), has(Field::Listed)), (kind.has_name(), kind.has_most(), kind.has_icons()), "{kind:?}");
            }
        }
    }

    #[test]
    fn what_a_widget_shows_is_set_on_it_and_is_what_its_rows_say() {
        let sets: [(Kind, Field, Value<'static>); 16] = [
            (Kind::Favorites, Field::Heading, Value::Said("  Meus sites ")),
            (Kind::Favorites, Field::Icons, Value::At(2)),
            (Kind::Favorites, Field::Names, Value::On(false)),
            (Kind::Folder, Field::Listed, Value::At(1)),
            (Kind::Frequent, Field::Most, Value::At(3)),
            (Kind::Clock, Field::Day, Value::On(false)),
            (Kind::Clock, Field::Hours, Value::At(2)),
            (Kind::World, Field::Hours, Value::At(1)),
            (Kind::Calendar, Field::Weekday, Value::At(1)),
            (Kind::Note, Field::Letters, Value::At(0)),
            (Kind::Note, Field::Middle, Value::On(true)),
            (Kind::Todos, Field::Undone, Value::On(true)),
            (Kind::Photo, Field::Whole, Value::On(true)),
            (Kind::Slides, Field::Whole, Value::On(true)),
            (Kind::Slides, Field::Shuffled, Value::On(true)),
            (Kind::Reading, Field::Most, Value::At(MOST.len())),
        ];
        for (kind, field, value) in sets {
            let mut edit = edit(&[kind]);
            edit.selected = vec![1];
            assert!(edit.page().widgets[0].shows.comes());
            assert!(put(&mut edit, field, &value, Language::PtBr, TODAY), "{kind:?} {field:?}");
            assert!(!edit.page().widgets[0].shows.comes(), "{kind:?} {field:?}");
            let rows = rows(&told(&edit, Language::PtBr, ""), Tab::Selected);
            let row = rows.iter().find(|row| row.field() == Some(field)).unwrap_or_else(|| panic!("{kind:?} {field:?}"));
            let said = match row {
                Row::Text { value, .. } => Value::Said(value),
                Row::Switch { on, .. } => Value::On(*on),
                Row::Segments { at, .. } => Value::At(at.unwrap()),
                Row::Choice { value, .. } => Value::At(MOST.iter().position(|most| most.to_string() == *value).unwrap() + 1),
                _ => panic!("{kind:?} {field:?}"),
            };
            let meant = if let Value::Said(text) = value { Value::Said(text.trim()) } else { value };
            assert_eq!(said, meant, "{kind:?} {field:?}");
            // And back.
            let back = match field {
                Field::Heading => Value::Said(""),
                Field::Icons | Field::Letters => Value::At(1),
                _ => match meant {
                    Value::On(on) => Value::On(!on),
                    _ => Value::At(0),
                },
            };
            assert!(put(&mut edit, field, &back, Language::PtBr, TODAY));
            assert!(edit.page().widgets[0].shows.comes(), "{kind:?} {field:?}");
        }
        let mut clock = edit(&[Kind::Clock]);
        clock.selected = vec![1];
        for (field, value) in [(Field::Icons, Value::At(2)), (Field::Most, Value::At(1)), (Field::Undone, Value::On(true)), (Field::Heading, Value::Said("a"))] {
            assert!(!put(&mut clock, field, &value, Language::PtBr, TODAY), "a clock has no {field:?}");
        }
    }

    #[test]
    fn a_look_goes_to_all_that_are_chosen_and_to_no_other() {
        let mut edit = edit(&[Kind::Clock, Kind::Note, Kind::Date]);
        edit.selected = vec![1, 2];
        assert!(put(&mut edit, Field::Material(Whose::Widgets), &Value::At(3), Language::EnUs, TODAY));
        assert!(put(&mut edit, Field::Tint(Whose::Widgets), &Value::Said("#112233"), Language::EnUs, TODAY));
        assert!(!put(&mut edit, Field::Tint(Whose::Widgets), &Value::Said("#1122"), Language::EnUs, TODAY));
        let looks: Vec<_> = edit.page().widgets.iter().map(|w| (w.look.material, w.look.tint)).collect();
        assert_eq!(looks, [(Some(Material::Solid), Some(0x112233)), (Some(Material::Solid), Some(0x112233)), (None, None)]);
        // The page's is what those that say nothing follow.
        assert!(put(&mut edit, Field::Depth(Whose::Page), &Value::At(40), Language::EnUs, TODAY));
        assert_eq!(edit.page().look.depth(), 2.0);
        edit.selected = vec![1, 3];
        let rows = rows(&told(&edit, Language::EnUs, ""), Tab::Selected);
        let worn = rows.iter().find_map(|r| if let Row::Choice { field: Field::Material(_), value, .. } = r { Some(value.as_str()) } else { None });
        assert_eq!(worn, Some("\u{2014}"), "they are not the same");
    }

    #[test]
    fn a_part_that_is_folded_has_only_its_name() {
        let mut edit = edit(&[Kind::Clock]);
        edit.selected = vec![1];
        for (tab, folds) in [(Tab::Selected, 1), (Tab::Page, 6)] {
            let open = rows(&told(&edit, Language::EnUs, ""), tab);
            let shut = rows(&Told { unfolded: &[], ..told(&edit, Language::EnUs, "") }, tab);
            let names = |rows: &[Row]| rows.iter().filter_map(|r| if let Row::Fold { name, .. } = r { Some(name.clone()) } else { None }).collect::<Vec<_>>();
            assert_eq!(names(&shut).len(), folds, "{tab:?}");
            assert_eq!(names(&shut), names(&open), "they stay where they are");
            assert!(shut.len() < open.len() && shut.iter().filter(|r| !matches!(r, Row::Fold { .. })).all(|r| open.contains(r)));
        }
        assert_eq!(told(&edit, Language::PtBr, "").title(Tab::Selected), kind_name(sonari_strings_in(Language::PtBr), Kind::Clock));
    }

    #[test]
    fn options_are_set_from_what_is_written() {
        let mut edit = edit(&[Kind::Countdown, Kind::Timer, Kind::Shortcut]);
        let mut say = |id: u64, field: Field, text: &str| {
            edit.selected = vec![id];
            (put(&mut edit, field, &Value::Said(text), Language::PtBr, TODAY), edit.chosen().unwrap().kind.clone())
        };
        assert_eq!(say(1, Field::Day, "02/02/2027"), (true, WidgetKind::Countdown { name: String::new(), day: Date::new(2027, 2, 2) }));
        assert!(!say(1, Field::Day, "31/31").0);
        assert_eq!(say(1, Field::Name, " Praia ").1, WidgetKind::Countdown { name: "Praia".into(), day: Date::new(2027, 2, 2) });
        for (text, secs) in [("1,5", 90), ("1:30", 90), ("25", 1500)] {
            assert_eq!(say(2, Field::Minutes, text), (true, WidgetKind::Timer { seconds: secs, ends: None, left: None }));
        }
        for wrong in ["", "0", "-3", "abc", "1:75", "99999999999"] {
            assert!(!say(2, Field::Minutes, wrong).0, "{wrong}");
        }
        assert!(!say(2, Field::Address, "a.com").0, "a timer has no address");
        assert_eq!(minutes(90, sonari_strings_in(Language::PtBr)), "1,5");
    }

    #[test]
    fn the_page_tab_offers_what_can_be_done_with_so_many_pages() {
        let mut edit = edit(&[Kind::Clock]);
        let labels = |edit: &Edit| {
            let rows = rows(&told(edit, Language::EnUs, ""), Tab::Page);
            rows.into_iter().filter_map(|r| if let Row::Buttons(b) = r { Some(b) } else { None }).flatten().filter(|b| b.enabled).map(|b| b.command).collect::<Vec<_>>()
        };
        assert!(labels(&edit).contains(&Command::NewPage) && !labels(&edit).contains(&Command::RemovePage));
        edit.pages.pages.push(StartBoard::default());
        assert!(labels(&edit).contains(&Command::RemovePage) && labels(&edit).contains(&Command::MovePage(false)) && !labels(&edit).contains(&Command::MovePage(true)));
    }
}
