//! Editing what is in the address field: its own menu, and what it says past what was typed becoming
//! written as soon as it is touched.

use mako_ui::widgets::text_field::{Clipboard, TextField};
use shell_core::i18n::SonariStrings;
use shell_core::sonari::suggest::SuggestionKind;
use shell_core::sonari::{Tab, editable_address, is_own_page, is_typed_address};
use shell_ui::{AnchorPlacement, GlassMenuIcon, WebIcon};

use super::SonariApp;
use super::menus::{Action, Around, Builder, tab_rows};
use crate::app_kit::clipboard::SystemClipboard;
use crate::app_window::{MakoAppWindow, WinModifiers, vk};

/// Something done to the words in the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FieldEdit {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    /// Pastes over all of it, and opens that or looks for it.
    PasteAndGo,
    Delete,
    SelectAll,
}

const INSERT: u16 = 0x2D;
const KEY_Y: u16 = b'Y' as u16;
const KEY_Z: u16 = b'Z' as u16;

/// Whether a key works on the words as they are read, those that were only offered too. Any other
/// that edits refuses these, or has its own way with them.
pub(super) fn takes_in(key: u16, mods: WinModifiers) -> bool {
    const LETTERS: [u16; 3] = [b'A' as u16, b'C' as u16, b'X' as u16];
    if mods.alt {
        return false;
    }
    match key {
        vk::LEFT | vk::HOME => true,
        vk::RIGHT | vk::END | vk::DELETE => mods.shift,
        INSERT => mods.ctrl,
        _ => mods.ctrl && !mods.shift && LETTERS.contains(&key),
    }
}

/// Whether the key goes back in what was typed, or forward again.
pub(super) fn turns_back(key: u16, mods: WinModifiers) -> bool {
    mods.ctrl && !mods.alt && matches!(key, KEY_Z | KEY_Y)
}

/// The menu of the field, with `pasted` to paste.
fn menu(t: &SonariStrings, field: &TextField, pasted: Option<&str>) -> Builder {
    let chosen = field.selection().is_some();
    let all = field.selected_text().len() == field.text().len();
    let goes = if pasted.is_some_and(is_typed_address) { t.ctx_paste_go } else { t.ctx_paste_search };
    let mut b = Builder::default();
    let mut row = |label: &str, edit: FieldEdit, can: bool| {
        b.item_with(label, GlassMenuIcon::None, None, Action::Edit(edit), false, can);
    };
    row(t.ctx_cut, FieldEdit::Cut, chosen);
    row(t.ctx_copy, FieldEdit::Copy, chosen);
    row(t.ctx_paste, FieldEdit::Paste, pasted.is_some());
    row(goes, FieldEdit::PasteAndGo, pasted.is_some());
    row(t.ctx_delete, FieldEdit::Delete, chosen);
    row(t.ctx_select_all, FieldEdit::SelectAll, !all);
    // On the Mac these are in the menu bar, which a window here does not have.
    b.separator();
    for (label, edit, can) in [(t.ctx_undo, FieldEdit::Undo, field.can_undo()), (t.ctx_redo, FieldEdit::Redo, field.can_redo())] {
        if can {
            b.item(label, GlassMenuIcon::None, None, Action::Edit(edit));
        }
    }
    b
}

/// The menu of the field while no one types in it, as Safari's: what is done with the address, then
/// the menu of its tab, and the settings of its site when it has some.
fn resting_menu(t: &SonariStrings, tab: &Tab, around: &Around, pasted: Option<&str>, of_site: bool) -> Builder {
    let goes = if pasted.is_some_and(is_typed_address) { t.ctx_paste_go } else { t.ctx_paste_search };
    let mut b = Builder::default();
    b.item_with(t.ctx_copy, WebIcon::Copy, None, Action::CopyLink(tab.id), false, !is_own_page(&tab.url)).keep();
    b.item_with(goes, WebIcon::Paste, None, Action::Edit(FieldEdit::PasteAndGo), false, pasted.is_some()).keep();
    tab_rows(b.separator(), t, tab, around);
    if of_site {
        b.separator().item(t.reader_site, WebIcon::Gear, None, Action::SiteSettings);
    }
    b
}

impl SonariApp {
    /// What the field says past what was typed is written in it from now on, as in Safari: the rest
    /// of the Top Hit's address, chosen, or the words of the `chosen` line of the list.
    pub(super) fn take_said(&mut self, chosen: Option<usize>) {
        let line = chosen.and_then(|n| self.lines.get(n));
        let words = line.map(|line| if line.kind == SuggestionKind::Search { line.target.clone() } else { editable_address(&line.target) });
        let rest = self.completion.take();
        if let Some(words) = words {
            self.field.rewrite(&words);
        } else if let Some(rest) = rest {
            let typed = self.field.text().chars().count();
            let whole = format!("{}{rest}", self.field.text());
            self.field.rewrite(&whole);
            self.field.select_range(typed, usize::MAX);
        } else {
            return;
        }
        self.typed();
        self.mark_chrome();
    }

    /// A press on the field with the other button: the menu of what is typed there, or of the address
    /// it shows, which stays as it is.
    pub(super) fn address_menu(&mut self, x: f32, y: f32) {
        if self.field_focused {
            self.take_said(self.selected);
        }
        let (t, pasted) = (self.strings(), SystemClipboard.text().filter(|text| !text.trim().is_empty()));
        let builder = match self.tabs.active() {
            Some(tab) if !self.field_focused => resting_menu(t, tab, &self.around_tab(tab.id), pasted.as_deref(), self.has_real_page()),
            _ => menu(t, &self.field, pasted.as_deref()),
        };
        self.pending_menu = Some(builder.pending((x, y), AnchorPlacement::Cursor));
        self.mark_chrome();
    }

    pub(super) fn edit_address(&mut self, window: &mut MakoAppWindow, edit: FieldEdit) {
        // What is pasted to be opened needs no one typing.
        if !self.field_focused && edit != FieldEdit::PasteAndGo {
            return;
        }
        let clipboard = &mut SystemClipboard;
        let changed = match edit {
            FieldEdit::Undo => self.field.undo(),
            FieldEdit::Redo => self.field.redo(),
            FieldEdit::Cut => self.field.cut(clipboard),
            FieldEdit::Copy => {
                self.field.copy(clipboard);
                false
            }
            FieldEdit::Paste => self.field.paste(clipboard),
            FieldEdit::Delete => self.field.delete_selection(),
            FieldEdit::SelectAll => {
                self.select_address();
                false
            }
            FieldEdit::PasteAndGo => {
                if let Some(pasted) = clipboard.text() {
                    self.completion = None;
                    self.field.rewrite(&pasted);
                    self.commit_address(window, false);
                }
                return;
            }
        };
        if changed {
            self.typed();
            if matches!(edit, FieldEdit::Undo | FieldEdit::Redo) {
                self.refuse_completion();
            }
        }
        self.mark_chrome();
    }
}

#[cfg(test)]
mod tests {
    use shell_core::i18n::{Language, sonari_strings_in};

    use super::*;
    use crate::glass_menu::GlassMenuEntry;

    const fn mods(ctrl: bool, shift: bool, alt: bool) -> WinModifiers {
        WinModifiers { ctrl, shift, alt }
    }

    #[test]
    fn a_key_that_works_on_what_is_read_takes_in_what_was_offered() {
        let (none, ctrl, shift) = (mods(false, false, false), mods(true, false, false), mods(false, true, false));
        let letter = u16::from;
        for (key, held) in [(vk::LEFT, none), (vk::HOME, none), (vk::LEFT, shift), (vk::END, shift), (vk::DELETE, shift), (letter(b'A'), ctrl), (letter(b'C'), ctrl), (letter(b'X'), ctrl), (INSERT, ctrl)] {
            assert!(takes_in(key, held), "{key:#x}");
        }
        // Delete refuses it, Right and End have their own way, and a letter goes on typing.
        for (key, held) in [(vk::DELETE, none), (vk::RIGHT, none), (vk::END, none), (letter(b'A'), none), (letter(b'V'), ctrl), (KEY_Z, ctrl)] {
            assert!(!takes_in(key, held), "{key:#x}");
        }
        assert!(turns_back(KEY_Z, ctrl) && turns_back(KEY_Z, mods(true, true, false)) && turns_back(KEY_Y, ctrl));
        assert!(!turns_back(KEY_Z, none) && !turns_back(KEY_Z, mods(true, false, true)));
    }

    #[test]
    fn the_menu_offers_what_can_be_done_now() {
        let t = sonari_strings_in(Language::EnUs);
        let can = |field: &TextField, pasted: Option<&str>| -> Vec<String> {
            let rows = menu(t, field, pasted).entries;
            rows.iter()
                .filter_map(|row| match row {
                    GlassMenuEntry::Item { label, enabled: true, .. } => Some(label.clone()),
                    _ => None,
                })
                .collect()
        };
        let mut field = TextField::new("https://example.com/", 0);
        assert_eq!(can(&field, None), [t.ctx_select_all]);
        field.select_all();
        assert_eq!(can(&field, None), [t.ctx_cut, t.ctx_copy, t.ctx_delete]);
        field.char('x');
        assert_eq!(can(&field, Some("two words")), [t.ctx_paste, t.ctx_paste_search, t.ctx_select_all, t.ctx_undo]);
        assert!(can(&field, Some("example.com")).contains(&t.ctx_paste_go.to_string()));
        field.undo();
        assert!(can(&field, None).contains(&t.ctx_redo.to_string()));
    }

    #[test]
    fn at_rest_the_field_has_the_menu_of_its_address_and_its_tab() {
        let t = sonari_strings_in(Language::PtBr);
        let mut tabs = shell_core::sonari::Tabs::new();
        let id = tabs.open("https://example.com/", true);
        let made = |pasted, of_site| resting_menu(t, tabs.get(id).unwrap(), &Around::default(), pasted, of_site).pending((0.0, 0.0), AnchorPlacement::Cursor);
        let menu = made(Some("example.com"), true);
        let shown: Vec<&str> = menu.entries.iter().filter_map(GlassMenuEntry::label).collect();
        assert_eq!(shown[..4], [t.ctx_copy, t.ctx_paste_go, t.menu_pin, t.menu_duplicate]);
        assert_eq!(shown.last(), Some(&t.reader_site));
        let icon = |label: &str| {
            menu.entries.iter().find_map(|entry| match entry {
                GlassMenuEntry::Item { label: it, icon, .. } if it == label => Some(*icon),
                _ => None,
            })
        };
        // As Safari's: these two have a symbol here, and the tab's have none but its link's.
        assert_eq!([icon(t.ctx_copy), icon(t.ctx_paste_go), icon(t.reader_site)], [WebIcon::Copy, WebIcon::Paste, WebIcon::Gear].map(|icon| Some(icon.into())));
        assert_eq!([icon(t.menu_pin), icon(t.menu_copy_link)], [Some(GlassMenuIcon::None), Some(WebIcon::Link.into())]);
        assert!(menu.actions.iter().any(|(_, a)| *a == Action::CopyLink(id)));
        // A page of Sonari's own has no settings, and with nothing to paste that is off.
        let menu = made(None, false);
        assert!(menu.entries.iter().any(|entry| matches!(entry, GlassMenuEntry::Item { label, enabled: false, .. } if label == t.ctx_paste_search)));
        assert_ne!(menu.entries.iter().filter_map(GlassMenuEntry::label).next_back(), Some(t.reader_site));
    }
}
