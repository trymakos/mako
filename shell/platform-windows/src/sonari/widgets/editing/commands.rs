//! What the controls, the keys and the menus ask of the page being arranged.

use super::super::Part;
use super::*;
use crate::sonari::pages::PageHit;

/// A converter tells its amount in another unit or money: the one it is in, or the other.
pub(super) fn tell_in(kind: &mut WidgetKind, first: bool, sign: &str) {
    if let WidgetKind::Convert { from, to, .. } | WidgetKind::Currency { from, to, .. } = kind {
        // The one the other side has: they change places.
        let was = if first { std::mem::replace(from, sign.to_string()) } else { std::mem::replace(to, sign.to_string()) };
        let other = if first { to } else { from };
        if other == sign {
            *other = was;
        }
    }
}

impl SonariApp {
    /// Changes the pages by `change`, as one step.
    pub(super) fn change_pages(&mut self, window: &MakoAppWindow, change: impl FnOnce(&mut Edit, Bounds)) {
        let (at, count) = (self.start_pages().current, self.start_pages().pages.len());
        let changed = self.with_edit(|edit, shown, bounds| edit.change(shown, |edit| change(edit, bounds))) == Some(true);
        self.arranged(window, changed);
        self.turned(at, count);
    }

    /// Another page may be in front than the `at`th of `count`: it is shown from its top.
    pub(super) fn turned(&mut self, at: usize, count: usize) {
        let pages = self.start_pages();
        if (pages.current, pages.pages.len()) != (at, count) {
            self.start_scroll = 0.0;
            self.damage.mark(Damage::Full);
        }
    }

    /// Sets what a control of the panel sets, as one step.
    pub(in crate::sonari::widgets) fn set_field(&mut self, window: &MakoAppWindow, field: Field, value: &Value<'_>) {
        let (lang, wide) = (self.lang, self.wide());
        self.change_pages(window, |edit, _| {
            rows::put(edit, field, value, lang, today());
            if field == Field::Margin {
                edit.bring_inside(wide);
            }
        });
    }

    /// Something is chosen, on the page or in the panel, or written, or done to what is chosen.
    pub(in crate::sonari) fn widget_command(&mut self, window: &mut MakoAppWindow, command: Command) {
        match command {
            Command::Show(tab) if !self.arranging() => return self.arrange(window, Some(tab)),
            Command::Show(tab) => {
                let same = self.editing.as_ref().is_some_and(|e| e.open && e.tab == tab);
                if same { self.close_panel(window) } else { self.show_tab(window, tab) }
                return self.mark_editing();
            }
            Command::Edit(id) => {
                self.arrange(window, None);
                if let Some(editing) = &mut self.editing {
                    editing.edit.selected = vec![id];
                }
                self.show_tab(window, Tab::Selected);
                self.see_chosen();
                return self.mark_editing();
            }
            Command::Fold(section) => {
                if let Some(editing) = &mut self.editing {
                    match editing.unfolded.iter().position(|one| *one == section) {
                        Some(n) => {
                            editing.unfolded.remove(n);
                        }
                        None => {
                            editing.unfolded.push(section);
                            editing.reveal = Some(section);
                        }
                    }
                }
                return self.mark_editing();
            }
            // What is on it, not how it is arranged: the page stays as it is.
            Command::On(id, inner) => {
                if let Command::Told(first, sign) = *inner {
                    self.change_widget(window, id, |kind| tell_in(kind, first, sign));
                }
                return;
            }
            Command::With(id, inner) => {
                if self.begin_arranging(window, !self.arranging())
                    && let Some(editing) = &mut self.editing
                {
                    if !editing.edit.selected.contains(&id) {
                        editing.edit.selected = vec![id];
                    }
                    self.widget_command(window, *inner);
                }
                return;
            }
            _ => {}
        }
        // One command of a menu's, the page not being arranged.
        if !self.begin_arranging(window, !self.arranging()) {
            return;
        }
        if !matches!(command, Command::AddCity(_) | Command::FindCity) {
            self.commit_typing(window);
        }
        let (lang, wide) = (self.lang, self.wide());
        let (at, count) = (self.start_pages().current, self.start_pages().pages.len());
        let ids = self.editing.as_ref().map(|e| e.edit.selected.clone()).unwrap_or_default();
        match command {
            Command::Show(_) | Command::Edit(_) | Command::With(..) | Command::On(..) | Command::Fold(_) => {}
            Command::Done => self.done_arranging(window),
            Command::Write => {
                let begun = self.editing.as_ref().and_then(|e| e.edit.chosen()).map(|w| (w.id, if matches!(w.kind, WidgetKind::Note { .. }) { Part::Body } else { Part::Add }));
                self.done_arranging(window);
                if let Some((id, part)) = begun {
                    self.write_reached(window, PageHit::Widget(id, part));
                }
            }
            Command::Undo | Command::Redo => {
                let back = command == Command::Undo;
                let changed = self.with_edit(|edit, shown, _| if back { edit.undo(shown) } else { edit.redo(shown) }) == Some(true);
                self.arranged(window, changed);
                self.turned(at, count);
                // It may be from when the page was wider.
                if let Some(editing) = &mut self.editing {
                    editing.width = 0;
                }
            }
            Command::Copy | Command::Cut => {
                let copies = self.editing.as_ref().map(|e| e.edit.page().copies(&ids)).unwrap_or_default();
                if !copies.is_empty() {
                    self.copied_widgets = copies;
                }
                if command == Command::Cut {
                    self.change_pages(window, |edit, _| edit.page_mut().remove(&ids));
                }
                self.mark_editing();
            }
            Command::Paste => {
                let these = self.copied_widgets.clone();
                let changed = self.with_edit(|edit, shown, bounds| edit.put_copies(&these, bounds, shown)) == Some(true);
                self.arranged(window, changed);
                self.see_chosen();
            }
            Command::Duplicate => {
                let changed = self.with_edit(|edit, shown, bounds| edit.duplicate(bounds, shown)) == Some(true);
                self.arranged(window, changed);
                self.see_chosen();
            }
            Command::Remove => self.change_pages(window, |edit, _| edit.page_mut().remove(&ids)),
            Command::SelectAll => {
                if let Some(editing) = &mut self.editing {
                    editing.edit.selected = editing.edit.page().widgets.iter().map(|w| w.id).collect();
                }
                self.mark_editing();
            }
            Command::Size(size) => self.change_pages(window, |edit, bounds| edit.resize(size, bounds)),
            Command::SameSize => self.change_pages(window, |edit, bounds| edit.same_size(bounds)),
            Command::Align(how) => {
                let changed = self.with_edit(|edit, shown, bounds| edit.align(how, bounds, shown)) == Some(true);
                self.arranged(window, changed);
            }
            Command::Distribute(across) => self.change_pages(window, |edit, bounds| edit.page_mut().distribute(&ids, across, bounds)),
            Command::Tidy => self.change_pages(window, |edit, bounds| edit.page_mut().tidy(bounds)),
            Command::Lock(on) => self.set_field(window, Field::Locked, &Value::On(on)),
            Command::Title(on) => self.set_field(window, Field::Title, &Value::On(on)),
            Command::PlainLook => self.change_pages(window, |edit, _| {
                edit.page_mut().widgets.iter_mut().filter(|w| ids.contains(&w.id)).for_each(|w| w.look = WidgetLook::default());
            }),
            Command::Dress(whose, preset) => self.change_pages(window, |edit, _| {
                let page = edit.page_mut();
                match whose {
                    Whose::Page => page.look = preset.on(page.look),
                    Whose::Widgets => page.widgets.iter_mut().filter(|w| ids.contains(&w.id)).for_each(|w| w.look = preset.on(w.look)),
                }
            }),
            Command::LookEverywhere => self.change_pages(window, |edit, _| {
                let look = edit.page().look;
                edit.pages.pages.iter_mut().for_each(|page| page.look = look);
            }),
            Command::MoveToPage(n) => self.change_pages(window, |edit, _| edit.send_to(n, wide)),
            Command::Pick(field, n) => self.picked_choice(window, field, n),
            Command::Folder(id) => self.change_pages(window, |edit, _| {
                for widget in edit.page_mut().widgets.iter_mut().filter(|w| ids.contains(&w.id)) {
                    if let WidgetKind::Folder { folder } = &mut widget.kind {
                        *folder = id;
                    }
                }
            }),
            Command::Told(first, sign) => self.change_pages(window, |edit, _| {
                for widget in edit.page_mut().widgets.iter_mut().filter(|w| ids.contains(&w.id)) {
                    tell_in(&mut widget.kind, first, sign);
                }
            }),
            Command::AddCity(n) => self.add_city(window, n),
            Command::RemoveCity(n) => self.change_pages(window, |edit, _| {
                for widget in edit.page_mut().widgets.iter_mut().filter(|w| ids.contains(&w.id)) {
                    match &mut widget.kind {
                        WidgetKind::World { cities } if n < cities.len() => {
                            cities.remove(n);
                        }
                        // From then on nothing is asked for it.
                        WidgetKind::Weather { city, latitude, longitude, .. } | WidgetKind::Sun { city, latitude, longitude } => (*city, *latitude, *longitude) = (String::new(), 0, 0),
                        _ => {}
                    }
                }
            }),
            Command::FindCity => {
                if let Some(text) = self.editing.as_ref().and_then(|e| e.typing.as_ref()).filter(|t| t.field == Field::City).map(|t| t.text.text().to_string()) {
                    self.live.weather.look_for(&text, lang);
                }
                self.mark_editing();
            }
            Command::ClearDone => self.change_pages(window, |edit, _| {
                for widget in edit.page_mut().widgets.iter_mut().filter(|w| ids.contains(&w.id)) {
                    if let WidgetKind::Todos { items } = &mut widget.kind {
                        items.retain(|todo| !todo.done);
                    }
                }
            }),
            Command::ChoosePhoto => self.pick_for(ids.first().copied(), Pick::Photo),
            Command::ChoosePictures => self.pick_for(ids.first().copied(), Pick::Pictures),
            Command::GoTo(n) => {
                let _ = self.with_edit(|edit, shown, _| edit.turn_to(n, shown));
                self.arranged(window, n != at);
                self.turned(at, count);
            }
            Command::NewPage => self.change_pages(window, |edit, _| edit.insert_page(StartBoard::default())),
            Command::DuplicatePage => self.change_pages(window, |edit, _| {
                let copy = StartBoard { name: String::new(), ..edit.page().clone() };
                edit.insert_page(copy);
            }),
            Command::RemovePage => self.change_pages(window, |edit, _| {
                if edit.pages.pages.len() > 1 {
                    let current = edit.pages.current;
                    edit.pages.pages.remove(current);
                    edit.pages.current = current.min(edit.pages.pages.len() - 1);
                }
            }),
            Command::MovePage(up) => self.change_pages(window, |edit, _| {
                let from = edit.pages.current;
                let to = if up { from.saturating_sub(1) } else { (from + 1).min(edit.pages.pages.len() - 1) };
                edit.pages.pages.swap(from, to);
                edit.pages.current = to;
            }),
            Command::Template(template) => {
                self.change_pages(window, |edit, _| {
                    let made = template.page(edit.next_id(), today());
                    let page = edit.page_mut();
                    (page.widgets, page.grid, page.margin) = (made.widgets, made.grid, made.margin);
                    edit.bring_inside(wide);
                });
                self.start_scroll = 0.0;
            }
            // Safari's page is there again at once. What was taken from it is brought back by Undo,
            // the next time it is arranged.
            Command::Reset => {
                self.with_edit(|edit, shown, _| edit.reset(shown));
                self.stop_arranging();
                self.prefs.settings.reset_start();
                (self.start_scroll, self.pages_dirty) = (0.0, true);
                self.start_changed(window);
            }
            Command::Export => self.pending_pick = Some(Pick::SavePage),
            Command::Import => self.pending_pick = Some(Pick::OpenPage),
        }
    }

    /// One of a menu's choices, of the control that sets `field`.
    pub(super) fn picked_choice(&mut self, window: &mut MakoAppWindow, field: Field, n: usize) {
        match field {
            Field::Group => {
                if let Some(editing) = &mut self.editing {
                    editing.group = gallery::groups().nth(n).flatten();
                    editing.search.set_text("");
                    editing.scroll.jump_to(0.0);
                }
                self.mark_editing();
            }
            Field::CardSize => {
                if let Some(editing) = &mut self.editing {
                    editing.card_size = n.checked_sub(1).and_then(|n| Size::ALL.get(n)).copied();
                    editing.scroll.jump_to(0.0);
                }
                self.mark_editing();
            }
            Field::WindowButtons => self.pick_pref(window, Key::WindowButtons, n),
            Field::Downloads => self.pick_pref(window, Key::DownloadPlace, n),
            Field::Background if n == 3 => self.pending_pick = Some(Pick::PagePicture),
            Field::Background => {
                let dark = self.dark();
                let background = match n {
                    0 => None,
                    1 => Some(PageBackground::Wallpaper),
                    2 => Some(PageBackground::Space),
                    4 => Some(PageBackground::Plain),
                    _ if dark => Some(PageBackground::Colors { top: 0x2B3A67, bottom: 0x101223 }),
                    _ => Some(PageBackground::Colors { top: 0x9CC9FF, bottom: 0xF3D9FF }),
                };
                self.set_page_background(window, background);
            }
            _ => self.set_field(window, field, &Value::At(n)),
        }
    }

    pub(super) fn set_page_background(&mut self, window: &mut MakoAppWindow, background: Option<PageBackground>) {
        self.change_pages(window, |edit, _| edit.page_mut().background = background);
        self.forget_source();
        self.mark_widgets();
    }

    /// The city offered `n`th for what was written goes to the world clock or the weather chosen.
    pub(super) fn add_city(&mut self, window: &MakoAppWindow, n: usize) {
        let lang = self.lang;
        let Some(editing) = &mut self.editing else {
            return;
        };
        let text = editing.typing.as_ref().filter(|t| t.field == Field::City).map(|t| t.text.text().to_string()).unwrap_or_default();
        let found = match &self.live.weather.search {
            Search::Found(found) => found.get(n).cloned(),
            _ => None,
        };
        if let Some(typing) = &mut editing.typing {
            typing.text.set_text("");
        }
        self.change_pages(window, |edit, _| {
            let Some(id) = edit.chosen().map(|w| w.id) else {
                return;
            };
            match edit.page_mut().widget_mut(id).map(|w| &mut w.kind) {
                Some(WidgetKind::World { cities }) => {
                    if let Some(city) = offered(cities, &text, lang).get(n) {
                        cities.push(city.name_en.to_string());
                    }
                }
                Some(WidgetKind::Weather { city, latitude, longitude, .. } | WidgetKind::Sun { city, latitude, longitude }) => {
                    if let Some(found) = found {
                        *city = found.name;
                        (*latitude, *longitude) = found.place;
                    }
                }
                _ => {}
            }
        });
        self.live.weather.search = Search::Nothing;
        self.commit_typing(window);
    }

    /// Asks for a file or a folder for widget `id`.
    pub(in crate::sonari::widgets) fn pick_for(&mut self, id: Option<WidgetId>, pick: Pick) {
        self.picking = id;
        self.pending_pick = Some(pick);
    }

    /// Changes what widget `id` is, whether the page is being arranged or not.
    pub(in crate::sonari::widgets) fn set_widget(&mut self, window: &MakoAppWindow, id: WidgetId, change: impl FnOnce(&mut WidgetKind)) {
        if self.editing.is_some() {
            self.change_pages(window, |edit, _| {
                if let Some(widget) = edit.page_mut().widget_mut(id) {
                    change(&mut widget.kind);
                }
            });
        } else {
            self.change_widget(window, id, change);
        }
    }

    /// A file or a folder asked for the Start Page was chosen.
    pub(in crate::sonari) fn start_picked(&mut self, window: &mut MakoAppWindow, pick: Pick, path: String) {
        match pick {
            Pick::Photo | Pick::Pictures => {
                self.live.forget_folders();
                if let Some(id) = self.picking.take() {
                    self.set_widget(window, id, |kind| match kind {
                        WidgetKind::Photo { path: own } | WidgetKind::Slides { folder: own, .. } => *own = path,
                        _ => {}
                    });
                }
            }
            Pick::PagePicture if self.begin_arranging(window, !self.arranging()) => {
                self.set_page_background(window, Some(PageBackground::Picture { path }));
            }
            Pick::SavePage => {
                let page = self.board().and_then(|b| export_page(b, false));
                if page.is_some_and(|page| std::fs::write(&path, page).is_ok()) {
                    self.notice = Some((self.strings().page_exported, Instant::now()));
                    self.mark_chrome();
                }
            }
            Pick::OpenPage => {
                let next = self.start_pages().next_id();
                let read = std::fs::metadata(&path).ok().filter(|m| m.len() < 1 << 20).and_then(|_| std::fs::read_to_string(&path).ok());
                let wide = self.wide();
                match read.and_then(|text| import_page(&text, next)) {
                    Some(page) if self.begin_arranging(window, !self.arranging()) => self.change_pages(window, |edit, _| {
                        edit.insert_page(page);
                        edit.bring_inside(wide);
                    }),
                    Some(_) => {}
                    None => {
                        self.notice = Some((self.strings().page_import_wrong, Instant::now()));
                        self.mark_chrome();
                    }
                }
            }
            _ => {}
        }
    }
}
