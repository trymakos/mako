//! What the keys do to the Start Page while it is arranged.

use super::*;

impl SonariApp {
    pub(in crate::sonari) fn arrange_char(&mut self, ch: char) -> bool {
        if !self.arranging() || self.field_focused {
            return false;
        }
        let Some(field) = self.editing.as_mut().and_then(|e| e.field()) else {
            return false;
        };
        if field.char(ch) == FieldEvent::Edited {
            self.typed_in_panel();
        }
        true
    }

    /// The keyboard goes to a part of the panel: it is brought in sight, and written in if it is a
    /// field.
    pub(super) fn focus_part(&mut self, hit: PanelHit) {
        let s = self.scale;
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.focus = Some(hit);
        editing.searching = false;
        if let PanelHit::Part { row, .. } = hit
            && let Some(rect) = editing.geom.rows.get(row)
        {
            if row >= editing.geom.aside {
                let top = rect.y - editing.geom.list.y + editing.scroll.offset().round();
                editing.scroll.ensure_visible(top - 34.0 * s, top + rect.height + 24.0 * s, editing.geom.list.height);
            }
            match &editing.rows[row] {
                Row::Text { field, .. } => {
                    let field = *field;
                    self.begin_typing(field);
                }
                Row::Search => {
                    editing.searching = true;
                    editing.search.select_all();
                }
                _ => {}
            }
        }
        self.mark_editing();
    }

    /// The keyboard goes on from where it is in the panel.
    pub(super) fn focus_next(&mut self, window: &MakoAppWindow, back: bool) {
        self.commit_typing(window);
        let Some(editing) = &self.editing else {
            return;
        };
        let next = next_stop(&editing.rows, editing.focus, back);
        self.focus_part(next);
    }

    /// Ctrl+Z and Ctrl+Y on the page, not being arranged: what a menu did to it is undone. Where
    /// something is written, they are for that.
    pub(super) fn step_pages(&mut self, window: &mut MakoAppWindow, key: u16, mods: WinModifiers) -> bool {
        let command = match (key, mods.ctrl, mods.shift) {
            (0x5A, true, false) => Command::Undo,
            (0x59, true, false) | (0x5A, true, true) => Command::Redo,
            _ => return false,
        };
        let written = self.writing.is_some() || (self.field_focused && !self.field.text().is_empty());
        if written || mods.alt || self.surface() != Surface::Start || !self.can_step_pages(command == Command::Undo) {
            return false;
        }
        self.widget_command(window, command);
        true
    }

    /// A key while the page is arranged. Whether it was for that.
    pub(in crate::sonari) fn arrange_key(&mut self, window: &mut MakoAppWindow, key: u16, mods: WinModifiers) -> bool {
        if !self.arranging() {
            return self.step_pages(window, key, mods);
        }
        if self.field_focused {
            return false;
        }
        let Some(editing) = &mut self.editing else {
            return false;
        };
        if key == vk::ESCAPE {
            self.step_back(window);
            return true;
        }
        if key == VK_F6 {
            if editing.focus.is_some() {
                (editing.focus, editing.searching) = (None, false);
                self.commit_typing(window);
            } else {
                if !editing.open {
                    let tab = match editing.tab {
                        _ if !editing.edit.selected.is_empty() => Tab::Selected,
                        Tab::Selected => Tab::Page,
                        other => other,
                    };
                    self.show_tab(window, tab);
                }
                self.focus_next(window, false);
            }
            self.mark_editing();
            return true;
        }
        // Written in, a field has the keys but those that leave it.
        if editing.field().is_some() {
            match key {
                vk::TAB if !mods.ctrl => {
                    if editing.focus.is_none() {
                        editing.focus = editing.typing.as_ref().and_then(|t| editing.row_of(t.field)).or_else(|| editing.row_of(Field::Search)).map(|row| PanelHit::Part { row, part: 0 });
                    }
                    self.focus_next(window, mods.shift);
                    return true;
                }
                vk::ENTER => {
                    self.enter_typed(window);
                    return true;
                }
                _ => {}
            }
            let mut clipboard = SystemClipboard;
            let event = editing.field().map(|f| f.key(to_ui_key(key), to_ui_modifiers(mods), &mut clipboard));
            return match event {
                Some(FieldEvent::Edited) => {
                    self.typed_in_panel();
                    true
                }
                Some(FieldEvent::Moved | FieldEvent::Kept) => {
                    self.mark_editing();
                    true
                }
                // Undoing goes on under it, once it is done.
                _ if mods.ctrl && matches!(key, 0x5A | 0x59) => {
                    self.commit_typing(window);
                    self.arrange_shortcut(window, key, mods)
                }
                _ => !mods.ctrl && !mods.alt,
            };
        }
        if let Some(focus) = editing.focus {
            match key {
                vk::TAB if !mods.ctrl => {
                    self.focus_next(window, mods.shift);
                    return true;
                }
                vk::ENTER | vk::SPACE => {
                    self.press_part(window, focus);
                    return true;
                }
                vk::LEFT | vk::RIGHT | vk::UP | vk::DOWN | vk::HOME | vk::END if !mods.ctrl && !mods.alt => {
                    self.turn_control(window, focus, key);
                    return true;
                }
                _ => {}
            }
        }
        self.arrange_shortcut(window, key, mods)
    }

    /// The keys of the page itself: those that move what is chosen, and the usual commands.
    pub(super) fn arrange_shortcut(&mut self, window: &mut MakoAppWindow, key: u16, mods: WinModifiers) -> bool {
        let Some(editing) = &mut self.editing else {
            return false;
        };
        let nothing = editing.edit.selected.is_empty();
        let command = match (key, mods.ctrl, mods.shift) {
            (vk::DELETE | vk::BACKSPACE, false, _) => Command::Remove,
            (0x41, true, false) => Command::SelectAll,
            (0x43, true, false) => Command::Copy,
            (0x44, true, false) => Command::Duplicate,
            (0x56, true, false) => Command::Paste,
            (0x58, true, false) => Command::Cut,
            (0x59, true, false) | (0x5A, true, true) => Command::Redo,
            (0x5A, true, false) => Command::Undo,
            (vk::TAB, false, back) => {
                editing.edit.choose_next(back);
                self.see_chosen();
                self.mark_editing();
                return true;
            }
            (vk::ENTER, false, _) if !nothing => {
                self.show_tab(window, Tab::Selected);
                self.focus_next(window, false);
                return true;
            }
            (vk::LEFT | vk::RIGHT | vk::UP | vk::DOWN, false, long) if !nothing => {
                let step = editing.edit.page().grid.step();
                let step = if long { if step == 1 { 10 } else { step * LONG_STEPS } } else { step };
                let by = match key {
                    vk::LEFT => (-step, 0),
                    vk::RIGHT => (step, 0),
                    vk::UP => (0, -step),
                    _ => (0, step),
                };
                let ids = editing.edit.selected.clone();
                let changed = self.with_edit(|edit, shown, bounds| {
                    edit.change(shown, |edit| {
                        let page = edit.page_mut();
                        if mods.alt { page.stretch(&ids, by, bounds) } else { page.nudge(&ids, by, bounds) }
                    })
                }) == Some(true);
                self.arranged(window, changed);
                self.see_chosen();
                return true;
            }
            (vk::PAGE_DOWN | vk::PAGE_UP, false, false) => {
                let (count, at) = (editing.edit.pages.pages.len(), editing.edit.pages.current);
                let to = if key == vk::PAGE_DOWN { at + 1 } else { at.wrapping_sub(1) };
                if to < count {
                    self.widget_command(window, Command::GoTo(to));
                }
                return true;
            }
            _ => return false,
        };
        self.widget_command(window, command);
        true
    }

    /// Enter in a field: what is written is kept, or looked for.
    pub(super) fn enter_typed(&mut self, window: &mut MakoAppWindow) {
        let lang = self.lang;
        let Some(editing) = &mut self.editing else {
            return;
        };
        let Some(typing) = &editing.typing else {
            // In the gallery's search, the first that was found has the keyboard.
            let row = editing.rows.iter().position(|r| matches!(r, Row::Cards(_)));
            if let Some(row) = row {
                self.focus_part(PanelHit::Part { row, part: 0 });
            }
            return;
        };
        if typing.field != Field::City {
            return self.commit_typing(window);
        }
        let text = typing.text.text().to_string();
        let command = match editing.edit.chosen().map(|w| &w.kind) {
            Some(WidgetKind::World { cities }) => (!offered(cities, &text, lang).is_empty()).then_some(Command::AddCity(0)),
            Some(WidgetKind::Weather { .. } | WidgetKind::Sun { .. }) => match &self.live.weather.search {
                Search::Found(found) if !found.is_empty() => Some(Command::AddCity(0)),
                Search::Busy => None,
                _ => Some(Command::FindCity),
            },
            _ => None,
        };
        if let Some(command) = command {
            self.widget_command(window, command);
        }
    }

    /// An arrow on a control that has the keyboard.
    pub(super) fn turn_control(&mut self, window: &mut MakoAppWindow, focus: PanelHit, key: u16) {
        let on = matches!(key, vk::RIGHT | vk::DOWN);
        let (wide, lang) = ((self.layout.page.width / self.scale) as i32, self.lang);
        let Some(editing) = &self.editing else {
            return;
        };
        let turned = |at: usize, count: usize| match key {
            vk::HOME => 0,
            vk::END => count.saturating_sub(1),
            _ if on => (at + 1).min(count.saturating_sub(1)),
            _ => at.saturating_sub(1),
        };
        let (row, part) = match focus {
            PanelHit::Part { row, part } => (row, part),
            _ => return,
        };
        match editing.rows.get(row) {
            Some(Row::Slider { field, at, steps, .. }) => {
                let (field, to) = (*field, turned(*at, *steps));
                if to != *at {
                    let before = editing.edit.pages.clone();
                    self.set_step(field, to, wide, lang);
                    let changed = self.editing.as_mut().is_some_and(|e| e.edit.changed_since(before));
                    self.arranged(window, changed);
                }
            }
            Some(Row::Segments { names, .. }) => {
                let hit = PanelHit::Part { row, part: turned(part, names.len()) };
                self.press_part(window, hit);
                if let Some(editing) = &mut self.editing {
                    editing.focus = Some(hit);
                }
            }
            Some(Row::Colors { .. }) => {
                // The last begins to be written only when it is pressed.
                let hit = PanelHit::Part { row, part: turned(part, COLORS.len() + 2) };
                if hit != (PanelHit::Part { row, part: COLORS.len() + 1 }) {
                    self.press_part(window, hit);
                }
                if let Some(editing) = &mut self.editing {
                    editing.focus = Some(hit);
                }
            }
            Some(Row::Group { .. }) => {
                let these: Vec<usize> = (0..editing.rows.len()).filter(|&n| matches!(editing.rows[n], Row::Group { .. })).collect();
                let at = these.iter().position(|&n| n == row).unwrap_or(0);
                let hit = PanelHit::Part { row: these[turned(at, these.len())], part: 0 };
                self.press_part(window, hit);
                self.focus_part(hit);
            }
            // To its side it opens and folds; once it is so, and up and down, the keyboard goes on.
            Some(&Row::Fold { section, open, .. }) if matches!(key, vk::LEFT | vk::RIGHT) && open != on => {
                self.widget_command(window, Command::Fold(section));
            }
            // Along a line of them, and to the one over or under it.
            Some(Row::Cards(cards)) => {
                let free = |cards: &[Card], n: usize| cards.get(n).is_some_and(|c| !c.there);
                let next = if matches!(key, vk::UP | vk::DOWN) {
                    let lines = editing.rows.iter().enumerate().filter_map(|(n, r)| if let Row::Cards(cards) = r { Some((n, cards)) } else { None });
                    let near = |cards: &[Card]| (0..=part.min(cards.len().saturating_sub(1))).rev().find(|&n| free(cards, n));
                    let mut other = lines.filter(|(n, _)| if on { *n > row } else { *n < row }).filter_map(|(n, cards)| Some((n, near(cards)?)));
                    if on { other.next() } else { other.next_back() }
                } else {
                    Some((row, turned(part, cards.len()))).filter(|&(_, n)| free(cards, n))
                };
                if let Some((row, part)) = next {
                    self.focus_part(PanelHit::Part { row, part });
                }
            }
            Some(_) => {
                let next = next_stop(&editing.rows, Some(focus), !on);
                self.focus_part(next);
            }
            None => {}
        }
        self.mark_editing();
    }

    /// Escape: out of the last thing gone into.
    pub(super) fn step_back(&mut self, window: &MakoAppWindow) {
        if self.with_edit(|edit, shown, _| edit.cancel(shown)) == Some(true) {
            window.release_pointer();
            if let Some(editing) = &mut self.editing {
                (editing.away, editing.pressed, editing.edge, editing.drag_due) = (false, None, 0.0, false);
                editing.aim();
            }
            return self.mark_editing();
        }
        let Some(editing) = &mut self.editing else {
            return;
        };
        if let Some(typing) = editing.typing.take() {
            // As it was before it was written.
            let background = matches!(typing.field, Field::Top | Field::Foot);
            let _ = self.with_edit(|edit, shown, _| edit.put_back(typing.before, shown));
            self.live.weather.search = Search::Nothing;
            if background {
                self.forget_source();
            }
        } else if editing.searching && !editing.search.is_empty() {
            editing.search.set_text("");
            editing.scroll.jump_to(0.0);
        } else if editing.open {
            // The options go with what they are about.
            if editing.tab == Tab::Selected {
                editing.edit.selected.clear();
            }
            return self.close_panel(window);
        } else if !editing.edit.selected.is_empty() {
            editing.edit.selected.clear();
        } else {
            return self.done_arranging(window);
        }
        self.mark_editing();
    }
}
