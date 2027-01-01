//! What the Start Page's widgets do when they are used.

use shell_core::sonari::start::{StartPages, WidgetId, WidgetKind};

use super::live::{timer_left, today, unix_ms};
use super::panel::Command;
use super::tools::press;
use super::{Part, View};
use crate::app_window::MakoAppWindow;
use crate::sonari::downloads_view::{self, DownloadHit};
use crate::sonari::extensions_ui::Pick;
use crate::sonari::favorites::favorite_menu;
use crate::sonari::favorites_menu::Hung;
use crate::sonari::menus::Builder;
use crate::sonari::pages::{Entry, PageHit};
use crate::sonari::input::ctrl_held;
use crate::sonari::tab_groups::GroupAction;
use crate::sonari::{Damage, SonariApp};
use crate::system_status::{MediaCommand, send_media_command};

impl SonariApp {
    /// The page or folder that `part` of widget `id` is.
    pub(in crate::sonari) fn widget_entry(&self, id: WidgetId, part: Part) -> Option<Entry> {
        let (data, _) = self.surfaces.start.as_ref()?;
        match (&data.items.iter().find(|i| i.id == id)?.view, part) {
            (View::Tiles { entries, .. } | View::Rows { entries, .. }, Part::Row(n)) => entries.get(n).cloned(),
            (View::Shortcut(entry), Part::Body) => entry.clone(),
            _ => None,
        }
        .filter(|entry| !entry.url.is_empty() || entry.folder.is_some())
    }

    /// The favorite that `hit` is, on a folder that is a widget.
    pub(in crate::sonari) fn widget_favorite(&self, hit: PageHit) -> Option<u64> {
        let PageHit::Widget(id, _) = hit else {
            return None;
        };
        let (data, _) = self.surfaces.start.as_ref()?;
        let item = data.items.iter().find(|item| item.id == id)?;
        data.favorite_at(item, hit).map(|entry| entry.favorite).filter(|id| *id != 0)
    }

    /// The menu of what is under the pointer on a folder that is a widget: that favorite's own.
    pub(in crate::sonari) fn widget_row_menu(&self, x: f32, y: f32) -> Option<Builder> {
        let hit = self.surfaces.start.as_ref()?.1.hit(x, y)?;
        favorite_menu(self.strings(), &self.library, self.widget_favorite(hit)?, self.around())
    }

    /// What widget `id` lists goes `by` DIPs up.
    pub(in crate::sonari) fn scroll_widget(&mut self, id: WidgetId, by: f32) {
        let Some(over) = self.surfaces.start.as_ref().and_then(|(_, geom)| geom.panels.iter().find(|panel| panel.id == id)).map(|panel| panel.over) else {
            return;
        };
        let now = self.live.scroll.get(&id).copied().unwrap_or(0.0);
        let to = (now + by).clamp(0.0, over / self.scale);
        if to != now {
            self.live.scroll.insert(id, to);
            self.damage.mark(Damage::Full);
        }
    }

    /// The widgets' own states (a timer's, a note's) changed: they are kept, and shown.
    pub(in crate::sonari) fn widgets_changed(&mut self, window: &MakoAppWindow) {
        self.pages_dirty = true;
        self.persist(window);
        self.mark_widgets();
    }

    /// Changes what widget `id` is, by `change`.
    pub(in crate::sonari) fn change_widget(&mut self, window: &MakoAppWindow, id: WidgetId, change: impl FnOnce(&mut WidgetKind)) {
        let Some(mut kind) = self.board().and_then(|b| b.widget(id)).map(|w| w.kind.clone()) else {
            return;
        };
        let before = kind.clone();
        change(&mut kind);
        if kind != before {
            self.each_pages(|pages| {
                if let Some(widget) = pages.widget_mut(id).filter(|w| w.kind.kind() == kind.kind()) {
                    widget.kind.clone_from(&kind);
                }
            });
            self.widgets_changed(window);
        }
    }

    pub(in crate::sonari) fn widget_pressed(&mut self, window: &mut MakoAppWindow, id: WidgetId, part: Part) {
        let Some(kind) = self.board().and_then(|b| b.widget(id)).map(|w| w.kind.clone()) else {
            return;
        };
        match (kind, part) {
            (WidgetKind::Tabs, Part::Row(n)) => self.select_tab(window, n),
            (WidgetKind::Downloads, Part::Row(n)) => {
                if let Some(id) = self.library.downloads.items.get(n).map(|d| d.id) {
                    self.download_action(window, DownloadHit::Item(id, downloads_view::Part::Body));
                }
            }
            (WidgetKind::Folder { .. } | WidgetKind::Shortcut { .. }, _) => match self.widget_entry(id, part) {
                Some(entry) if entry.folder.is_some() && !ctrl_held() => self.toggle_favorites_menu(window, Hung::Tile(entry.favorite)),
                Some(entry) if entry.folder.is_some() => self.open_favorite(window, entry.favorite, true),
                Some(entry) => self.open_entry(window, &entry.url, ctrl_held()),
                // One that says nothing yet is asked about.
                None if part == Part::Body => self.widget_command(window, Command::Edit(id)),
                None => {}
            },
            // And so is one with nothing to tell yet; the others only tell it.
            (WidgetKind::World { cities }, Part::Body) if cities.is_empty() => self.widget_command(window, Command::Edit(id)),
            (WidgetKind::Weather { city: said, .. } | WidgetKind::Sun { city: said, .. } | WidgetKind::Feed { address: said }, Part::Body) if said.is_empty() => self.widget_command(window, Command::Edit(id)),
            (WidgetKind::History | WidgetKind::Feed { .. }, Part::Row(_)) => {
                if let Some(entry) = self.widget_entry(id, part) {
                    self.open_entry(window, &entry.url, ctrl_held());
                }
            }
            (WidgetKind::Groups, Part::Row(n)) => {
                if let Some((group, _)) = self.all_groups().into_iter().nth(n) {
                    self.group_act(window, GroupAction::Show(Some(group)));
                }
            }
            (WidgetKind::Focus { .. }, Part::Play | Part::Reset | Part::Next) => {
                crate::alerts::hush();
                let (now, day) = (unix_ms(), today().to_days());
                self.change_widget(window, id, |kind| {
                    if let WidgetKind::Focus { focus } = kind {
                        match part {
                            Part::Play => focus.turn(now),
                            Part::Reset => focus.reset(),
                            _ => focus.skip(now, day),
                        }
                    }
                });
            }
            (WidgetKind::Convert { .. } | WidgetKind::Currency { .. }, Part::Previous | Part::Next) => self.told_menu(id, part),
            (WidgetKind::Convert { .. } | WidgetKind::Currency { .. }, Part::Play) => self.change_widget(window, id, |kind| {
                if let WidgetKind::Convert { from, to, .. } | WidgetKind::Currency { from, to, .. } = kind {
                    std::mem::swap(from, to);
                }
            }),
            (WidgetKind::Calculator { .. }, Part::Key(n)) => {
                let mark = self.strings().decimal_mark;
                self.change_widget(window, id, |kind| {
                    if let WidgetKind::Calculator { asked } = kind {
                        *asked = press(asked, n, mark);
                    }
                });
            }
            (WidgetKind::Photo { path }, Part::Body) if path.is_empty() => self.pick_for(Some(id), Pick::Photo),
            (WidgetKind::Slides { folder, .. }, Part::Body) if folder.is_empty() => self.pick_for(Some(id), Pick::Pictures),
            (WidgetKind::Calendar, Part::Previous) => self.turn_calendar(id, -1),
            (WidgetKind::Calendar, Part::Next) => self.turn_calendar(id, 1),
            (WidgetKind::Slides { folder, .. }, Part::Body) if !folder.is_empty() => {
                self.live.next_slide(id);
                self.mark_widgets();
            }
            (WidgetKind::Timer { .. }, Part::Play) => self.change_widget(window, id, |kind| play_timer(kind, unix_ms())),
            (WidgetKind::Timer { .. }, Part::Reset) => {
                crate::alerts::hush();
                self.change_widget(window, id, |kind| {
                    if let WidgetKind::Timer { ends, left, .. } = kind {
                        (*ends, *left) = (None, None);
                    }
                });
            }
            (WidgetKind::Stopwatch { .. }, Part::Play) => self.change_widget(window, id, |kind| play_stopwatch(kind, unix_ms())),
            (WidgetKind::Stopwatch { .. }, Part::Reset) => self.change_widget(window, id, |kind| *kind = WidgetKind::Stopwatch { since: None, gathered: 0 }),
            // A private window leaves nothing behind: its lists are only read.
            (WidgetKind::Todos { .. } | WidgetKind::Habits { .. }, _) if self.private => {}
            (WidgetKind::Habits { .. }, Part::Tick(n)) => {
                let day = today().to_days();
                self.change_widget(window, id, |kind| {
                    if let WidgetKind::Habits { habits } = kind
                        && let Some(habit) = habits.get_mut(n)
                    {
                        habit.turn(day);
                    }
                });
            }
            (WidgetKind::Habits { .. }, Part::Drop(n)) => self.change_widget(window, id, |kind| {
                if let WidgetKind::Habits { habits } = kind
                    && n < habits.len()
                {
                    habits.remove(n);
                }
            }),
            (WidgetKind::Todos { .. }, Part::Tick(n)) => self.change_widget(window, id, |kind| {
                if let WidgetKind::Todos { items } = kind
                    && let Some(item) = items.get_mut(n)
                {
                    item.done = !item.done;
                }
            }),
            (WidgetKind::Todos { .. }, Part::Drop(n)) => self.change_widget(window, id, |kind| {
                if let WidgetKind::Todos { items } = kind
                    && n < items.len()
                {
                    items.remove(n);
                }
            }),
            (WidgetKind::Media, Part::Play | Part::Previous | Part::Next) => send_media_command(match part {
                Part::Previous => MediaCommand::Previous,
                Part::Next => MediaCommand::Next,
                _ => MediaCommand::PlayPause,
            }),
            _ => {}
        }
    }

    fn turn_calendar(&mut self, id: WidgetId, by: i64) {
        self.live.turn_month(id, by);
        self.mark_widgets();
    }

    /// Shows the `n`th of the Start Page's pages.
    pub(in crate::sonari) fn show_start_page(&mut self, window: &mut MakoAppWindow, n: usize) {
        let StartPages { pages, current } = &mut self.prefs.settings.start_pages;
        if n >= pages.len() || n == *current {
            return;
        }
        *current = n;
        self.pages_dirty = true;
        self.start_scroll = 0.0;
        self.page_hover = None;
        self.persist(window);
        self.damage.mark(Damage::Full);
    }
}

/// Starts a timer, or stops it; one that is over starts again.
fn play_timer(kind: &mut WidgetKind, now: u64) {
    if let WidgetKind::Timer { seconds, ends, left } = kind {
        let rest = timer_left(*seconds, *ends, *left, now).unwrap_or(u64::from(*seconds) * 1000);
        (*ends, *left) = if ends.is_some() { (None, Some(rest)) } else { (Some(now + rest), None) };
    }
}

fn play_stopwatch(kind: &mut WidgetKind, now: u64) {
    if let WidgetKind::Stopwatch { since, gathered } = kind {
        match since.take() {
            Some(began) => *gathered += now.saturating_sub(began),
            None => *since = Some(now),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timer_stops_with_what_is_left_and_goes_on_from_there() {
        let mut timer = WidgetKind::Timer { seconds: 60, ends: None, left: None };
        play_timer(&mut timer, 1_000);
        assert_eq!(timer, WidgetKind::Timer { seconds: 60, ends: Some(61_000), left: None });
        play_timer(&mut timer, 21_000);
        assert_eq!(timer, WidgetKind::Timer { seconds: 60, ends: None, left: Some(40_000) });
        play_timer(&mut timer, 100_000);
        assert_eq!(timer, WidgetKind::Timer { seconds: 60, ends: Some(140_000), left: None });
        let mut over = WidgetKind::Timer { seconds: 60, ends: None, left: Some(0) };
        play_timer(&mut over, 0);
        assert_eq!(over, WidgetKind::Timer { seconds: 60, ends: Some(60_000), left: None }, "over, it starts again");
    }

    #[test]
    fn a_stopwatch_gathers_what_it_ran() {
        let mut watch = WidgetKind::Stopwatch { since: None, gathered: 0 };
        for now in [1_000, 4_000, 10_000, 11_500] {
            play_stopwatch(&mut watch, now);
        }
        assert_eq!(watch, WidgetKind::Stopwatch { since: None, gathered: 4_500 });
    }
}
