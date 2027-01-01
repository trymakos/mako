//! What each widget shows now.

use super::*;

/// A time to go or gone, in seconds: `5:00`, `1:02:03`.
pub(in crate::sonari) fn span(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// The digits alone of a time as the user reads them: a 12-hour clock's halves are left out.
pub(super) fn clock_text(time: TimeOfDay, h24: bool) -> String {
    let text = format_time(time, h24);
    text.split_once(' ').map_or(text.clone(), |(digits, _)| digits.to_string())
}

impl SonariApp {
    /// Whether the user's clock has 24 hours.
    pub(super) fn h24(&self) -> bool {
        self.appearance.menu_bar.clock_24h.unwrap_or_else(crate::system_prefers_24h_clock)
    }

    /// What widget `id`, of `kind`, shows on `material`: without a panel, Safari's section where it is
    /// one, which has no lines.
    pub(in crate::sonari::widgets) fn view_in(&self, id: WidgetId, kind: &WidgetKind, shows: &Shows, material: Material) -> View {
        match of_kind(kind.kind()).filter(|_| material == Material::Flat && !shows.lines) {
            Some(of) => View::Section(self.section_view(of)),
            None => self.view(id, kind, shows),
        }
    }

    /// What widget `id`, of `kind`, shows now.
    pub(in crate::sonari) fn view(&self, id: WidgetId, kind: &WidgetKind, shows: &Shows) -> View {
        let t = self.strings();
        let ui = ui_strings(self.lang);
        let cal = calendar_strings(self.lang);
        let month_name = |date: Date| ui.months_full[usize::from(date.month.clamp(1, 12)) - 1];
        match kind {
            WidgetKind::Search | WidgetKind::Favorites | WidgetKind::Frequent | WidgetKind::Closed | WidgetKind::Reading => View::Plain,
            WidgetKind::Folder { folder } => {
                let inside = self.library.favorites_in(*folder).filter(|_| *folder != 0);
                View::Tiles {
                    title: self.library.favorite(*folder).map_or_else(|| t.widget_folder.to_string(), |f| f.label()),
                    nothing: if inside.is_some() { t.widget_nothing_yet } else { t.widget_choose_folder }.to_string(),
                    entries: self.with_room_in(*folder, inside.unwrap_or_default().iter().map(entry_of).collect()),
                }
            }
            WidgetKind::Shortcut { url, name } => View::Shortcut((!url.is_empty()).then(|| Entry::new(name, url))),
            WidgetKind::Tabs => View::Rows {
                title: t.widget_tabs.to_string(),
                entries: self
                    .tabs
                    .all()
                    .iter()
                    .enumerate()
                    .map(|(n, tab)| Entry { dimmed: n == self.tabs.active_index(), ..Entry::new(&tab.label(t.page_start), &tab.url) })
                    .collect(),
                nothing: String::new(),
            },
            WidgetKind::Downloads => View::Rows {
                title: t.downloads_title.to_string(),
                entries: self.library.downloads.items.iter().take(MANY).map(|d| self.download_entry(d)).collect(),
                nothing: t.widget_no_downloads.to_string(),
            },
            WidgetKind::Monitor => View::Monitor(self.monitor_cells()),
            WidgetKind::Privacy => View::Privacy(self.report_now()),
            WidgetKind::Clock { face, seconds } => {
                let now = LocalClockNow::now();
                let mut text = clock_text(TimeOfDay::new(now.hour, now.minute), shows.h24.unwrap_or_else(|| self.h24()));
                if *seconds {
                    text = format!("{text}:{:02}", now.second);
                }
                let date = Date::new(now.year, now.month, now.day);
                let detail = if shows.dayless { String::new() } else { shell_core::calendar::text::long_date(date, ui, cal) };
                View::Clock {
                    hands: *face == ClockFace::Hands,
                    now: ClockView {
                        hour: now.hour,
                        minute: now.minute,
                        second: seconds.then_some(now.second),
                        text,
                        detail,
                        short: day_and_month(date, ui, cal),
                        name: String::new(),
                    },
                }
            }
            WidgetKind::World { cities } => View::World(cities.iter().filter_map(|city| self.city(city, shows.h24.unwrap_or_else(|| self.h24()))).collect()),
            WidgetKind::Date => {
                let date = today();
                View::Date {
                    weekday: ui.weekdays_full[usize::from(date.weekday().index())].to_string(),
                    day: date.day.to_string(),
                    month: month_name(date).to_string(),
                }
            }
            WidgetKind::Calendar => {
                let today = today();
                let shown = today.first_of_month().add_months(self.live.months.get(&id).copied().unwrap_or(0));
                let first = if shows.monday { Weekday::Monday } else { Weekday::Sunday };
                let titled = |date: Date| if date.year == today.year { month_name(date).to_string() } else { format!("{} {}", month_name(date), date.year) };
                View::Calendar {
                    title: titled(shown),
                    then: titled(shown.add_months(1)),
                    days: std::array::from_fn(|n| ui.weekdays_letter[(usize::from(first.index()) + n) % 7]),
                    grid: Box::new(month_grid(shown.year, shown.month, first)),
                    month: shown.month,
                    today,
                }
            }
            WidgetKind::Countdown { name, day } => {
                let left = day.to_days() - today().to_days();
                let unit = match left {
                    0 => t.widget_day_is_today,
                    1 => t.widget_day_left,
                    2.. => t.widget_days_left,
                    -1 => t.widget_day_since,
                    _ => t.widget_days_since,
                };
                View::Countdown {
                    name: if name.is_empty() { day_and_month(*day, ui, cal) } else { name.clone() },
                    number: left.abs().to_string(),
                    unit: unit.to_string(),
                    date: format!("{}, {}", day_and_month(*day, ui, cal), day.year),
                }
            }
            WidgetKind::Timer { seconds, ends, left } => {
                let now = unix_ms();
                let rest = timer_left(*seconds, *ends, *left, now);
                let all = u64::from((*seconds).max(1)) * 1000;
                View::Timer {
                    text: span(rest.unwrap_or(0).div_ceil(1000)),
                    gone: 1.0 - rest.unwrap_or(0) as f32 / all as f32,
                    running: ends.is_some() && rest.is_some(),
                    over: rest.is_none(),
                }
            }
            WidgetKind::Stopwatch { since, gathered } => {
                let ms = gathered + since.map_or(0, |since| unix_ms().saturating_sub(since));
                let mark = t.decimal_mark;
                View::Stopwatch {
                    // The tenths would have it drawn ten times a second: they are told once it stops.
                    text: if since.is_some() || ms == 0 { span(ms / 1000) } else { format!("{}{mark}{}", span(ms / 1000), ms / 100 % 10) },
                    running: since.is_some(),
                    fresh: ms == 0,
                }
            }
            WidgetKind::Note { text } => View::Note {
                text: text.clone(),
                hint: if self.private { String::new() } else { t.widget_write_here.to_string() },
                at: self.writing.as_ref().and_then(|w| w.note(id)),
            },
            WidgetKind::Todos { items } => View::Todos {
                items: items.clone(),
                hint: if self.private { String::new() } else { t.widget_add_todo.to_string() },
                writing: self.writing.as_ref().and_then(|w| w.todo(id)),
            },
            WidgetKind::Photo { path } => View::Photo { picture: self.photo(Path::new(path)), hint: t.widget_choose_photo.to_string() },
            WidgetKind::Slides { folder, every } => {
                let files = self.live.photos.folders.get(folder);
                let skipped = self.live.skipped.get(&id).copied().unwrap_or(0);
                let file = files.and_then(|l| l.files.get(slide_of(unix_ms() / 1000, *every, skipped, l.files.len(), shows.shuffled)));
                let nothing = files.is_some_and(|l| l.known && l.files.is_empty()) && !folder.is_empty();
                View::Photo {
                    picture: file.and_then(|f| self.photo(f)),
                    hint: if nothing { t.widget_no_pictures } else { t.widget_choose_pictures }.to_string(),
                }
            }
            WidgetKind::Computer => {
                let stats = self.monitor_stats.unwrap_or_default();
                let cell = |name: &str, part: f32| (name.to_string(), format_percent(&format!("{:.0}", part * 100.0), self.lang), part);
                View::Computer { cells: [cell(t.monitor_cpu, stats.busy), cell(t.monitor_memory, stats.used)] }
            }
            WidgetKind::Media => {
                let p = &self.live.playing;
                View::Media(MediaView { active: p.active, playing: p.playing, title: p.title.clone(), artist: p.artist.clone(), cover: self.live.cover })
            }
            WidgetKind::Weather { city, latitude, longitude, fahrenheit } => {
                View::Weather(self.live.weather.view(t, ui, city, (*latitude, *longitude), *fahrenheit, self.h24()))
            }
            // A private window tells nothing of what was browsed in the others.
            WidgetKind::History => View::Rows {
                title: t.widget_name_history.to_string(),
                entries: if self.private { Vec::new() } else { self.library.history.iter().take(MANY).map(|v| Entry::new(&v.title, &v.url)).collect() },
                nothing: t.widget_history_none.to_string(),
            },
            WidgetKind::Activity => {
                let offset = self.library.utc_offset;
                let days = if self.private { [0; DAYS] } else { pages_by_day(&self.library.history, unix_ms() as i64 / 1000, offset) };
                View::Machine(activity_view(t, &days, today().to_days(), &ui.weekdays_letter))
            }
            WidgetKind::Groups => View::Rows {
                title: t.groups_title.to_string(),
                entries: self.all_groups().into_iter().map(|(id, name)| self.group_entry(id, name)).collect(),
                nothing: t.widget_groups_none.to_string(),
            },
            WidgetKind::Feed { address } => {
                let now = self.live.online.feed(address);
                let feed = if let Now::Here(feed) = now { Some(feed) } else { None };
                let nothing = match now {
                    _ if address.is_empty() || self.private => t.feed_choose,
                    Now::Waiting => t.feed_loading,
                    Now::Failed => t.feed_failed,
                    Now::Here(_) => t.widget_nothing_yet,
                };
                View::Rows {
                    title: feed.map(|f| f.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| t.widget_name_feed.to_string()),
                    entries: feed.into_iter().flat_map(|f| &f.news).map(|n| Entry::new(&n.title, &n.url)).collect(),
                    nothing: nothing.to_string(),
                }
            }
            WidgetKind::Sun { city, latitude, longitude } => View::Day(DayView::Sun(if city.is_empty() {
                crate::sonari::widgets::days::SunView { said: t.sun_choose.to_string(), ..Default::default() }
            } else {
                let (now, zone) = ((unix_ms() % 86_400_000) as f64 / 3_600_000.0, self.library.utc_offset as f64 / 3600.0);
                sun_view(t, city, sun_day(today(), (*latitude, *longitude)), now, zone, self.h24())
            })),
            WidgetKind::Moon => View::Day(moon_view(t, self.lang, moon_at(unix_ms()), is_south())),
            WidgetKind::Year => View::Day(year_view(t, ui, self.lang, today())),
            WidgetKind::Focus { focus } => View::Day(focus_view(t, focus, unix_ms(), today().to_days())),
            WidgetKind::Habits { habits } => {
                let hint = if self.private || habits.len() >= MOST_HABITS { "" } else { t.habit_add };
                let writing = self.writing.as_ref().and_then(|w| w.todo(id));
                View::Day(DayView::Habits(habits_view(t, habits, today().to_days(), &ui.weekdays_letter, hint.to_string(), writing)))
            }
            WidgetKind::Calculator { asked } => View::Tool(ToolView::Sum { asked: asked.clone(), came: sum(asked, t.decimal_mark), hint: t.sum_hint.to_string(), writing: self.own_writing(id) }),
            WidgetKind::Convert { amount, from, to } => View::Tool(ToolView::Turned(units_view(amount, from, to, t.decimal_mark, t.turned_hint.to_string(), self.own_writing(id)))),
            WidgetKind::Currency { amount, from, to } => {
                let (rates, note) = match self.live.online.rates() {
                    Now::Here(rates) => (Some(rates), fill(t.rates_of, &[&rates.of().map_or_else(|| rates.day.clone(), |day| day_and_month(day, ui, cal))])),
                    Now::Failed => (None, t.rates_failed.to_string()),
                    // It asks for none of its own; those another window had are as good.
                    Now::Waiting if self.private => (None, t.rates_failed.to_string()),
                    Now::Waiting => (None, t.rates_loading.to_string()),
                };
                View::Tool(ToolView::Turned(money_view(rates, amount, from, to, t.decimal_mark, note, t.turned_hint.to_string(), self.own_writing(id))))
            }
            WidgetKind::Qr { text } => View::Tool(ToolView::Qr { code: self.live.code(text), text: text.clone(), hint: t.qr_hint.to_string(), writing: self.own_writing(id) }),
            WidgetKind::Battery => View::Machine(battery_view(t, self.lang, &crate::system_status::query_battery_status_fast(shell_core::PowerMode::Balanced))),
            WidgetKind::Storage => View::Machine(storage_view(t, self.lang, self.live.online.drives())),
        }
    }

    pub(super) fn own_writing(&self, id: WidgetId) -> Option<TextField> {
        self.writing.as_ref().and_then(|w| w.own(id))
    }

    /// A Tab Group, and how many pages it has.
    pub(super) fn group_entry(&self, id: GroupId, name: String) -> Entry {
        let t = self.strings();
        let count = self.links_of(Some(id)).len();
        let detail = if count == 1 { t.widget_group_page.to_string() } else { fill(t.widget_group_pages, &[&count]) };
        Entry { title: name, detail, ..Entry::default() }
    }

    /// Whether anything is known of the city called `name`: one that is not has no place on a widget.
    pub(in crate::sonari::widgets) fn city_known(&self, name: &str) -> bool {
        self.city(name, true).is_some()
    }

    pub(super) fn city(&self, name: &str, h24: bool) -> Option<ClockView> {
        let cal = calendar_strings(self.lang);
        let city = find_city(name)?;
        let (at, day, diff) = crate::calendar::city_now(city.zone)?;
        let day = match day {
            ..0 => cal.yesterday,
            0 => cal.today,
            _ => cal.tomorrow,
        };
        let far = if diff == 0 { cal.same_time.to_string() } else { format_offset(diff, self.lang) };
        Some(ClockView {
            short: String::new(),
            hour: at.time.hour,
            minute: at.time.minute,
            second: None,
            text: clock_text(at.time, h24),
            detail: format!("{day}, {far}"),
            name: city.name(self.lang).to_string(),
        })
    }

    pub(super) fn download_entry(&self, d: &shell_core::sonari::downloads::Download) -> Entry {
        let t = self.strings();
        let mark = t.decimal_mark.chars().next().unwrap_or('.');
        let size = format_size(d.total.unwrap_or(d.received), mark);
        let detail = match d.state {
            DownloadState::InProgress | DownloadState::Paused => match d.fraction() {
                Some(part) => format!("{:.0}% \u{00B7} {size}", part * 100.0),
                None => size,
            },
            DownloadState::Completed => size,
            _ => t.download_failed.to_string(),
        };
        Entry { title: d.name.clone(), detail, dimmed: d.state != DownloadState::Completed, ..Entry::default() }
    }

    /// Each measure of the monitor's, and what it says now.
    pub(super) fn monitor_cells(&self) -> [(String, String); 4] {
        let t = self.strings();
        let mark = t.decimal_mark.chars().next().unwrap_or('.');
        let said = |what: Option<String>| what.unwrap_or_else(|| "\u{2014}".to_string());
        let stats = self.monitor_stats;
        [
            (t.monitor_memory.to_string(), said(stats.map(|s| format_size(s.memory, mark)))),
            (t.monitor_processes.to_string(), said(stats.map(|s| s.processes.to_string()))),
            (t.monitor_cpu.to_string(), said(stats.map(|s| format_percent(&format!("{:.1}", s.cpu).replace('.', &mark.to_string()), self.lang)))),
            (t.monitor_frames.to_string(), said(stats.map(|_| fill(t.monitor_per_second, &[&self.frame_rate.round()])))),
        ]
    }
}
