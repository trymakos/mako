//! The keys of Sonari's commands: those each has from the start ([`super::usual_command`]), those the
//! user chose in their place, how both are written, and the page of the settings where they are
//! chosen.
//!
//! What was chosen takes the place of the first keys of a command, the ones it is told by; the others
//! it has (F5 beside Ctrl + R) go on. Keys another command had are that one's no longer.

use std::cell::RefCell;
use std::collections::BTreeMap;

use mako_ui::cupertino as cup;
use shell_core::SonariStrings;
use shell_core::i18n::{counted, fill};
use shell_core::sonari::web_apps::CallKeys;
use windows::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_CHAR, MAPVK_VK_TO_VSC, MapVirtualKeyW, ToUnicode, VK_CONTROL, VK_MENU, VK_SHIFT};

use super::prefs::{Control, Key, KeysAsk, button, group};
use super::prefs_list::{Entry, List, Mark, Names, Order};
use super::prefs_lists::{Facts, Page};
use super::prefs_places::Place;
use super::{Command, Damage, SonariApp, usual_command};
use crate::app_window::{MakoAppWindow, WinModifiers, vk};

type Chosen = BTreeMap<String, Option<CallKeys>>;

/// The parts of the page, in order.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Tabs,
    Go,
    Page,
    Show,
    Develop,
}

/// A command keys can be chosen for.
struct Line {
    command: Command,
    /// What its keys are kept under.
    id: &'static str,
    part: Part,
    label: fn(&SonariStrings) -> &'static str,
    /// The keys it has from the start: the ones it is told by, and others that do the same.
    usual: &'static [CallKeys],
}

const fn keys(ctrl: bool, alt: bool, shift: bool, key: u16) -> CallKeys {
    CallKeys { ctrl, alt, shift, key }
}

const fn bare(key: u16) -> CallKeys {
    keys(false, false, false, key)
}

const fn ctrl(key: u8) -> CallKeys {
    keys(true, false, false, key as u16)
}

const fn ctrl_shift(key: u8) -> CallKeys {
    keys(true, false, true, key as u16)
}

const fn alt(key: u16) -> CallKeys {
    keys(false, true, false, key)
}

const fn alt_shift(key: u8) -> CallKeys {
    keys(false, true, true, key as u16)
}

const fn line(command: Command, id: &'static str, part: Part, label: fn(&SonariStrings) -> &'static str, usual: &'static [CallKeys]) -> Line {
    Line { command, id, part, label, usual }
}

const TAB: u8 = vk::TAB as u8;
const PAGE_UP: u8 = vk::PAGE_UP as u8;
const PAGE_DOWN: u8 = vk::PAGE_DOWN as u8;
const OPEN: u8 = vk::OEM_OPEN_BRACKET as u8;
const CLOSE: u8 = vk::OEM_CLOSE_BRACKET as u8;
const F4: u8 = 0x73;
const F5: u8 = 0x74;

/// Every command there are keys to choose for, as the page lists them.
const LINES: [Line; 45] = [
    line(Command::NewTab, "new-tab", Part::Tabs, |t| t.menu_new_tab, &[ctrl(b'T')]),
    line(Command::NewWindow, "new-window", Part::Tabs, |t| t.menu_new_window, &[ctrl(b'N')]),
    line(Command::NewPrivateWindow, "new-private-window", Part::Tabs, |t| t.menu_new_private_window, &[ctrl_shift(b'N')]),
    line(Command::CloseTab, "close-tab", Part::Tabs, |t| t.menu_close_tab, &[ctrl(b'W'), ctrl(F4)]),
    line(Command::ReopenTab, "reopen-tab", Part::Tabs, |t| t.menu_reopen_tab, &[ctrl_shift(b'T')]),
    line(Command::NextTab, "next-tab", Part::Tabs, |t| t.do_next_tab, &[ctrl(TAB), ctrl(PAGE_DOWN), ctrl_shift(CLOSE)]),
    line(Command::PreviousTab, "previous-tab", Part::Tabs, |t| t.do_previous_tab, &[ctrl_shift(TAB), ctrl(PAGE_UP), ctrl_shift(OPEN)]),
    line(Command::Overview, "all-tabs", Part::Tabs, |t| t.menu_show_all_tabs, &[ctrl_shift(0xDC)]),
    line(Command::Split, "split", Part::Tabs, |t| t.split_screen, &[alt_shift(b'S')]),
    line(Command::OtherHalf, "other-half", Part::Tabs, |t| t.do_other_half, &[alt_shift(b'A')]),
    line(Command::NewGroup, "new-group", Part::Tabs, |t| t.group_new_empty, &[alt_shift(b'N')]),
    line(Command::NextGroup, "next-group", Part::Tabs, |t| t.do_next_group, &[alt_shift(b'X')]),
    line(Command::PreviousGroup, "previous-group", Part::Tabs, |t| t.do_previous_group, &[alt_shift(b'Z')]),
    line(Command::DeleteGroup, "delete-group", Part::Tabs, |t| t.do_delete_group, &[alt_shift(b'W')]),
    line(Command::FocusAddress, "address", Part::Go, |t| t.do_address, &[ctrl(b'L'), alt(b'D' as u16), bare(0x75)]),
    line(Command::Back, "back", Part::Go, |t| t.ctx_back, &[alt(vk::LEFT), ctrl(OPEN)]),
    line(Command::Forward, "forward", Part::Go, |t| t.ctx_forward, &[alt(vk::RIGHT), ctrl(CLOSE)]),
    line(Command::Reload, "reload", Part::Go, |t| t.menu_reload, &[ctrl(b'R'), bare(vk::F5)]),
    line(Command::ReloadAnew, "reload-anew", Part::Go, |t| t.do_reload_anew, &[ctrl(F5), keys(false, false, true, vk::F5)]),
    line(Command::Stop, "stop", Part::Go, |t| t.do_stop, &[ctrl(0xBE)]),
    line(Command::Home, "home", Part::Go, |t| t.do_home, &[alt(vk::HOME), ctrl_shift(b'H')]),
    line(Command::Find, "find", Part::Page, |t| t.reader_find, &[ctrl(b'F')]),
    line(Command::FindNext, "find-next", Part::Page, |t| t.do_find_next, &[ctrl(b'G')]),
    line(Command::FindPrevious, "find-previous", Part::Page, |t| t.do_find_previous, &[ctrl_shift(b'G')]),
    line(Command::ZoomIn, "zoom-in", Part::Page, |t| t.do_zoom_in, &[ctrl(0xBB)]),
    line(Command::ZoomOut, "zoom-out", Part::Page, |t| t.do_zoom_out, &[ctrl(0xBD)]),
    line(Command::ActualSize, "actual-size", Part::Page, |t| t.menu_actual_size, &[ctrl(b'0')]),
    line(Command::AddFavorite, "favorite", Part::Page, |t| t.menu_add_favorite, &[ctrl(b'D')]),
    line(Command::AddReadingList, "reading-list", Part::Page, |t| t.menu_add_reading_list, &[ctrl_shift(b'D')]),
    line(Command::Reader, "reader", Part::Page, |t| t.reader_show, &[ctrl_shift(b'R')]),
    line(Command::Listen, "listen", Part::Page, |t| t.listen, &[ctrl_shift(b'U')]),
    line(Command::Translate, "translate", Part::Page, |t| t.do_translate, &[]),
    line(Command::HideItems, "hide-items", Part::Page, |t| t.hide_items, &[]),
    line(Command::TakePage, "take-page", Part::Page, |t| t.capture_title, &[ctrl_shift(b'S')]),
    line(Command::Print, "print", Part::Page, |t| t.menu_print, &[ctrl(b'P')]),
    line(Command::SaveAs, "save", Part::Page, |t| t.menu_save_as, &[ctrl(b'S')]),
    line(Command::ToggleSidebar, "sidebar", Part::Show, |t| t.menu_show_sidebar, &[ctrl_shift(b'L')]),
    line(Command::ToggleFavoritesBar, "favorites-bar", Part::Show, |t| t.menu_show_favorites_bar, &[ctrl_shift(b'B')]),
    line(Command::ToggleStatusBar, "status-bar", Part::Show, |t| t.menu_show_status_bar, &[ctrl(0xBF)]),
    line(Command::ShowFavorites, "favorites", Part::Show, |t| t.fav_show_all, &[ctrl_shift(b'O')]),
    line(Command::OpenHistory, "history", Part::Show, |t| t.history_show_all, &[ctrl(b'H')]),
    line(Command::ShowHistory, "history-aside", Part::Show, |t| t.do_history, &[ctrl(b'Y')]),
    line(Command::ShowDownloads, "downloads", Part::Show, |t| t.menu_show_downloads, &[ctrl(b'J')]),
    line(Command::Settings, "settings", Part::Show, |t| t.menu_settings, &[ctrl(0xBC)]),
    line(Command::PageSource, "page-source", Part::Develop, |t| t.ctx_view_source, &[ctrl(b'U')]),
];

/// Those of the Web Inspector, there once it is turned on.
const DEVELOP: [Line; 4] = [
    line(Command::WebInspector, "web-inspector", Part::Develop, |t| t.menu_web_inspector, &[ctrl_shift(b'I'), bare(0x7B)]),
    line(Command::Console, "console", Part::Develop, |t| t.menu_console, &[ctrl_shift(b'J')]),
    line(Command::PickElement, "pick-element", Part::Develop, |t| t.menu_pick_element, &[ctrl_shift(b'C')]),
    line(Command::Responsive, "responsive", Part::Develop, |t| t.menu_responsive_enter, &[ctrl_shift(b'M')]),
];

fn lines() -> impl Iterator<Item = &'static Line> {
    LINES.iter().chain(&DEVELOP)
}

fn line_of(command: Command) -> Option<&'static Line> {
    lines().find(|line| line.command == command)
}

fn mods_of(keys: CallKeys) -> WinModifiers {
    WinModifiers { ctrl: keys.ctrl, shift: keys.shift, alt: keys.alt }
}

/// What the user chose, by the command.
#[derive(Default)]
struct Table(Vec<(Command, Option<CallKeys>)>);

impl Table {
    const fn empty() -> Self {
        Self(Vec::new())
    }

    fn new(chosen: &Chosen) -> Self {
        Self(lines().filter_map(|line| Some((line.command, *chosen.get(line.id)?))).collect())
    }

    fn chosen(&self, command: Command) -> Option<Option<CallKeys>> {
        self.0.iter().find(|(of, _)| *of == command).map(|(_, keys)| *keys)
    }

    /// The command that was given `keys`.
    fn given(&self, keys: CallKeys) -> Option<Command> {
        self.0.iter().find(|(_, chosen)| *chosen == Some(keys)).map(|(command, _)| *command)
    }

    fn command(&self, pressed: CallKeys) -> Option<Command> {
        self.given(pressed).or_else(|| {
            let usual = usual_command(pressed.key, mods_of(pressed))?;
            match self.chosen(usual) {
                None => Some(usual),
                Some(None) => None,
                // Shift makes no other of some of them: Ctrl with 0 is the same with it.
                Some(Some(_)) => {
                    let first = line_of(usual).and_then(|line| line.usual.first())?;
                    let replaced = CallKeys { shift: pressed.shift, ..*first } == pressed;
                    (!replaced).then_some(usual)
                }
            }
        })
    }

    /// The keys `command` is told by; none when it has none, or another was given them.
    fn of(&self, command: Command) -> Option<CallKeys> {
        match self.chosen(command) {
            Some(keys) => keys,
            None => line_of(command)?.usual.first().copied().filter(|&keys| self.command(keys) == Some(command)),
        }
    }

    /// The others that do the same.
    fn others(&self, line: &Line) -> Vec<CallKeys> {
        line.usual.iter().skip(1).copied().filter(|&keys| self.command(keys) == Some(line.command)).collect()
    }
}

thread_local! {
    /// Those of every window: they all are on this thread, and so is what the pages ask.
    static TABLE: RefCell<Table> = const { RefCell::new(Table::empty()) };
}

/// The keys chosen are these from now on, in every window.
pub(super) fn set(chosen: &Chosen) {
    TABLE.set(Table::new(chosen));
}

/// What the keys do in Sonari, wherever the keyboard is.
pub(super) fn command_for(key: u16, mods: WinModifiers) -> Option<Command> {
    TABLE.with_borrow(|table| table.command(CallKeys { ctrl: mods.ctrl, alt: mods.alt, shift: mods.shift, key }))
}

/// Whether the keys do what they do because the user chose them for it.
pub(super) fn is_chosen(key: u16, mods: WinModifiers) -> bool {
    TABLE.with_borrow(|table| table.given(CallKeys { ctrl: mods.ctrl, alt: mods.alt, shift: mods.shift, key }).is_some())
}

/// Whether the keys had a command that the user took them from. The engine, which does by itself some
/// of what they did, is not to do it either.
pub(super) fn is_freed(key: u16, mods: WinModifiers) -> bool {
    command_for(key, mods).is_none() && usual_command(key, mods).is_some()
}

/// The keys of `command` as a menu has them; none when it has none.
pub(super) fn of(t: &SonariStrings, command: Command) -> Option<String> {
    TABLE.with_borrow(|table| table.of(command)).map(|keys| written(keys, t, "+"))
}

/// `text`, which tells the keys of `command`. Those it came with stand for none.
pub(super) fn told(text: &str, t: &SonariStrings, command: Command) -> String {
    let keys = of(t, command).or_else(|| Some(written(*line_of(command)?.usual.first()?, t, "+")));
    fill(text, &[&keys.unwrap_or_default()])
}

fn written(keys: CallKeys, t: &SonariStrings, between: &str) -> String {
    let held = [(keys.ctrl, t.key_ctrl), (keys.alt, t.key_alt), (keys.shift, t.key_shift)];
    let mut said: Vec<String> = held.into_iter().filter(|(on, _)| *on).map(|(_, name)| name.to_string()).collect();
    said.push(key_name(keys, t));
    said.join(between)
}

/// The key's name, as it is on the user's keyboard.
fn key_name(keys: CallKeys, t: &SonariStrings) -> String {
    let own = keys.key_name();
    if !own.is_empty() {
        return own;
    }
    let named = match keys.key {
        vk::LEFT => "\u{2190}",
        vk::UP => "\u{2191}",
        vk::RIGHT => "\u{2192}",
        vk::DOWN => "\u{2193}",
        vk::TAB => t.key_tab,
        vk::SPACE => t.key_space,
        vk::PAGE_UP => t.key_page_up,
        vk::PAGE_DOWN => t.key_page_down,
        vk::HOME => t.key_home,
        vk::END => t.key_end,
        0x2D => t.key_insert,
        vk::DELETE => t.key_delete,
        // The same key in every country, says Windows.
        0xBB => "+",
        0xBC => ",",
        0xBD => "-",
        0xBE => ".",
        0x6A => return fill(t.key_number_pad, &[&'*']),
        0x6B => return fill(t.key_number_pad, &[&'+']),
        0x6D => return fill(t.key_number_pad, &[&'-']),
        0x6E => return fill(t.key_number_pad, &[&'.']),
        0x6F => return fill(t.key_number_pad, &[&'/']),
        key @ 0x60..=0x69 => return fill(t.key_number_pad, &[&(key - 0x60)]),
        key => return on_keyboard(key).unwrap_or_else(|| format!("#{key:X}")),
    };
    named.to_string()
}

/// What is printed on a key that is another in each country.
fn on_keyboard(key: u16) -> Option<String> {
    // SAFETY: Asks the keyboard's layout; nothing is changed.
    let printed = if cfg!(test) { 0_u32 } else { unsafe { MapVirtualKeyW(u32::from(key), MAPVK_VK_TO_CHAR) & 0x7FFF } };
    let us = || Some(match key {
        0xBA => ';',
        0xBF => '/',
        0xC0 => '`',
        0xDB => '[',
        0xDC => '\\',
        0xDD => ']',
        0xDE => '\'',
        _ => return None,
    });
    char::from_u32(printed).filter(|c| !c.is_control() && !c.is_whitespace()).or_else(us).map(|c| c.to_uppercase().to_string())
}

/// Whether the keys type something on this keyboard, as AltGr with a letter does on many.
fn types(keys: CallKeys) -> bool {
    if !(keys.ctrl && keys.alt) || cfg!(test) {
        return false;
    }
    /// Leaves what the keyboard is in the middle of as it is.
    const LOOKS_ONLY: u32 = 1 << 2;
    let mut held = [0u8; 256];
    for (on, key) in [(true, VK_CONTROL), (true, VK_MENU), (keys.shift, VK_SHIFT)] {
        held[usize::from(key.0)] = u8::from(on) << 7;
    }
    let mut typed = [0u16; 8];
    // SAFETY: Asks the keyboard's layout what these keys would write, into a buffer of this call's.
    let count = unsafe { ToUnicode(u32::from(keys.key), MapVirtualKeyW(u32::from(keys.key), MAPVK_VK_TO_VSC), Some(&held), &mut typed, LOOKS_ONLY) };
    count != 0 && typed[0] >= u16::from(b' ')
}

fn name_of(command: Command, t: &SonariStrings) -> String {
    match command {
        Command::Tab(n) => fill(t.do_tab, &[&(n + 1)]),
        Command::LastTab => t.do_last_tab.to_string(),
        _ => line_of(command).map(|line| label(line, t).to_string()).unwrap_or_default(),
    }
}

/// What the line of a command says: a menu's dots tell of a question, which no key is asked.
fn label(line: &Line, t: &SonariStrings) -> &'static str {
    (line.label)(t).trim_end_matches(['…', '\u{a0}', ' '])
}

/// The keys of one command being chosen: whose, how it goes, and those pressed that another has.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Asked {
    pub id: String,
    pub ask: KeysAsk,
    pub pressed: Option<CallKeys>,
}

impl Asked {
    fn new(id: &str) -> Self {
        Self { id: id.to_string(), ask: KeysAsk::Asking, pressed: None }
    }
}

fn entry(line: &Line, table: &Table, asked: Option<&Asked>, t: &SonariStrings) -> Entry {
    let said = |keys: CallKeys| written(keys, t, " + ");
    let has = table.of(line.command).map(said);
    let first = line.usual.first().copied().map(said);
    let changed = table.chosen(line.command).is_some();
    let asked = asked.filter(|asked| asked.id == line.id);
    let detail = match asked.map(|asked| &asked.ask) {
        Some(KeysAsk::Others(name)) => fill(t.keys_taken, &[name]),
        Some(KeysAsk::Unfit) => t.keys_unfit.to_string(),
        Some(_) => {
            let back = first.filter(|_| changed).map(|first| fill(t.keys_back, &[&first]));
            std::iter::once(t.apps_keys_esc.to_string()).chain(back).collect::<Vec<_>>().join(" ")
        }
        None => {
            let usual = first.filter(|first| has.as_ref() != Some(first)).map(|first| fill(t.keys_usual, &[&first]));
            let others: Vec<String> = table.others(line).into_iter().map(said).collect();
            let also = (!others.is_empty()).then(|| fill(t.keys_also, &[&others.join(", ")]));
            usual.into_iter().chain(also).collect::<Vec<_>>().join(" \u{b7} ")
        }
    };
    // Looked for by its keys too, with or without what is between them.
    let words = has.as_ref().map(|keys| format!("{keys} {}", keys.replace(' ', ""))).unwrap_or_default();
    let caption = if asked.is_some() { t.apps_keys_press.to_string() } else { has.unwrap_or_else(|| t.apps_keys_set.to_string()) };
    Entry { detail, words, control: Some(Control::Button(caption)), part: line.part as usize, ..Entry::new(line.id, Mark::Nothing, label(line, t)) }
}

fn there(facts: &Facts<'_>) -> impl Iterator<Item = &'static Line> {
    LINES.iter().chain(DEVELOP.iter().filter(|_| facts.set.show_develop))
}

pub(super) fn page(facts: &Facts<'_>) -> Page {
    let t = facts.t;
    let table = Table::new(&facts.set.keys);
    let mut entries: Vec<Entry> = there(facts).map(|line| entry(line, &table, facts.about.keys_asked.as_ref(), t)).collect();
    // As they are listed here, and not by name.
    for (n, one) in entries.iter_mut().enumerate() {
        one.last = -(n as i64);
    }
    let names = Names { one: t.keys_count_one, many: t.keys_count, search: t.keys_search, empty: "", empty_detail: "", glyph: cup::SEARCH };
    let mut list = List::new(names, entries);
    list.parts = [t.keys_part_tabs, t.keys_part_go, t.keys_part_page, t.keys_part_show, t.keys_part_develop].map(str::to_string).into();
    list.orders = vec![Order::Recent];
    let changed = table.0.len();
    let yours = if changed == 0 { t.keys_yours_none.to_string() } else { counted(changed, t.keys_yours_one, t.keys_yours) };
    let mut back = button(Key::KeysBack, &yours, t.site_restore_now);
    back.off = changed == 0;
    Page { title: t.keys_title.to_string(), about: t.keys_about.to_string(), groups: vec![group("", vec![back])], list: Some(list), ..Page::default() }
}

/// The commands and their keys, for the search of the settings.
pub(super) fn found<'a>(facts: &'a Facts<'_>) -> impl Iterator<Item = (Place, String, String)> + 'a {
    let table = Table::new(&facts.set.keys);
    there(facts).map(move |line| {
        let keys = table.of(line.command).map(|keys| written(keys, facts.t, " + "));
        (Place::Keys, label(line, facts.t).to_string(), keys.unwrap_or_default())
    })
}

/// What a key pressed while those of a command are being chosen makes of it.
#[derive(Debug, PartialEq)]
enum Answer {
    /// One that is only held with others.
    Wait,
    /// Left as it was; the key goes on to do what it does when told so.
    Leave { on: bool },
    Take(Option<CallKeys>),
    /// The ones it came with.
    Back,
    Unfit,
    /// Another command has them.
    Others(Command, CallKeys),
}

fn answer(asked: &Asked, line: &Line, table: &Table, develop: bool, pressed: CallKeys) -> Answer {
    let alone = !(pressed.ctrl || pressed.alt || pressed.shift);
    match pressed.key {
        0x10..=0x12 | 0xA0..=0xA5 => Answer::Wait,
        vk::ESCAPE => Answer::Leave { on: false },
        vk::TAB if !pressed.ctrl && !pressed.alt => Answer::Leave { on: true },
        vk::DELETE | vk::BACKSPACE if alone => Answer::Take(None),
        vk::ENTER if alone => Answer::Back,
        _ if !pressed.is_fit_inside() || types(pressed) => Answer::Unfit,
        // Those of the Web Inspector do nothing until it is turned on.
        _ => match table.command(pressed).filter(|other| develop || DEVELOP.iter().all(|line| line.command != *other)) {
            Some(other) if other != line.command && asked.pressed != Some(pressed) => Answer::Others(other, pressed),
            _ => Answer::Take(Some(pressed)),
        },
    }
}

/// `line` has `keys` in `chosen` from now on, and whichever was given them before is as it came.
fn take(chosen: &mut Chosen, line: &Line, keys: Option<CallKeys>) {
    if keys.is_some() {
        chosen.retain(|_, had| *had != keys);
    }
    if keys == line.usual.first().copied() {
        chosen.remove(line.id);
    } else {
        chosen.insert(line.id.to_string(), keys);
    }
}

impl SonariApp {
    /// The button of the `n`th line of the page: the keys pressed next are its command's, or no longer.
    pub(super) fn press_shortcut(&mut self, n: usize) {
        let page = self.prefs_page();
        let Some(id) = page.list.as_ref().and_then(|list| list.entries.get(n)).map(|entry| entry.id.clone()) else {
            return;
        };
        let again = self.about.keys_asked.as_ref().is_some_and(|asked| asked.id == id);
        self.stop_calls();
        if !again {
            self.about.keys_asked = Some(Asked::new(&id));
            // Pressed here, those of an app would call it.
            self.shared.common.apps.let_keys_go();
            self.prefs_changed();
        }
        self.damage.mark(Damage::Full);
    }

    /// A key while those of a command are being chosen. False when none are, or when it goes on to do
    /// what it does.
    pub(super) fn shortcut_key(&mut self, window: &mut MakoAppWindow, key: u16, mods: WinModifiers) -> bool {
        let Some((asked, line)) = self.about.keys_asked.clone().and_then(|asked| lines().find(|line| line.id == asked.id).map(|line| (asked, line))) else {
            return false;
        };
        let pressed = CallKeys { ctrl: mods.ctrl, alt: mods.alt, shift: mods.shift, key };
        let app = self.about.apps.iter().find(|app| app.keys == Some(pressed)).map(|app| app.name.clone());
        let ask = match answer(&asked, line, &Table::new(&self.prefs.settings.keys), self.prefs.settings.show_develop, pressed) {
            Answer::Wait => return true,
            Answer::Leave { on } => {
                self.stop_calls();
                return !on;
            }
            Answer::Unfit => (KeysAsk::Unfit, None),
            // Those call the app from anywhere in Windows: Sonari would never have them.
            _ if let Some(app) = app => (KeysAsk::Others(app), None),
            Answer::Others(other, keys) => (KeysAsk::Others(name_of(other, self.strings())), Some(keys)),
            Answer::Take(keys) => {
                take(&mut self.prefs.settings.keys, line, keys);
                return self.keys_chosen(window);
            }
            Answer::Back => {
                self.prefs.settings.keys.remove(line.id);
                return self.keys_chosen(window);
            }
        };
        self.about.keys_asked = Some(Asked { ask: ask.0, pressed: ask.1, ..asked });
        self.prefs_changed();
        self.damage.mark(Damage::Full);
        true
    }

    fn keys_chosen(&mut self, window: &mut MakoAppWindow) -> bool {
        self.stop_calls();
        self.settings_changed(window);
        self.prefs_changed();
        self.damage.mark(Damage::Full);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::prefs_lists::tests::Sample;
    use super::*;
    use shell_core::Language;
    use shell_core::i18n::sonari_strings_in;

    fn t() -> &'static SonariStrings {
        sonari_strings_in(Language::EnUs)
    }

    fn table(chosen: &[(&str, Option<CallKeys>)]) -> Table {
        Table::new(&chosen.iter().map(|(id, keys)| (id.to_string(), *keys)).collect())
    }

    #[test]
    fn every_line_has_the_keys_its_command_answers_to_and_a_name_of_its_own() {
        let none = Table::empty();
        for line in lines() {
            for &keys in line.usual {
                assert_eq!(none.command(keys), Some(line.command), "{} {keys:?}", line.id);
                assert!(keys.is_fit_inside(), "{} {keys:?}", line.id);
            }
            assert_eq!(none.of(line.command), line.usual.first().copied(), "{}", line.id);
            assert!(!label(line, t()).is_empty());
            assert_eq!(lines().filter(|other| other.id == line.id || label(other, t()) == label(line, t())).count(), 1, "{}", line.id);
        }
    }

    #[test]
    fn the_keys_chosen_take_the_place_of_the_first_ones_and_the_others_go_on() {
        let own = table(&[("reload", Some(ctrl(b'E')))]);
        assert_eq!(own.command(ctrl(b'E')), Some(Command::Reload));
        assert_eq!(own.command(ctrl(b'R')), None);
        assert_eq!(own.command(bare(vk::F5)), Some(Command::Reload));
        assert_eq!(own.command(ctrl_shift(b'R')), Some(Command::Reader));
        // With none, neither.
        let none = table(&[("reload", None)]);
        assert_eq!((none.command(ctrl(b'R')), none.command(bare(vk::F5)), none.of(Command::Reload)), (None, None, None));
        // Where Shift makes no difference, it makes none here.
        let size = table(&[("actual-size", Some(ctrl(b'E')))]);
        assert_eq!((size.command(ctrl(b'0')), size.command(ctrl_shift(b'0'))), (None, None));
    }

    #[test]
    fn the_keys_of_the_number_pad_are_told_from_the_others() {
        for lang in Language::ALL {
            let said = |key: u16| key_name(bare(key), sonari_strings_in(lang));
            assert_eq!([0x60, 0x65, 0x69, 0x6A, 0x6B, 0x6D, 0x6E, 0x6F].map(said), ["Num 0", "Num 5", "Num 9", "Num *", "Num +", "Num -", "Num .", "Num /"], "{lang:?}");
            assert_eq!(said(vk::TAB), "Tab", "{lang:?}");
        }
    }

    #[test]
    fn keys_given_to_another_command_are_that_ones_only() {
        let taken = table(&[("listen", Some(ctrl(b'T')))]);
        assert_eq!(taken.command(ctrl(b'T')), Some(Command::Listen));
        assert_eq!((taken.of(Command::NewTab), taken.of(Command::Listen)), (None, Some(ctrl(b'T'))));
        let mut chosen = Chosen::new();
        let line = |id: &str| lines().find(|line| line.id == id).unwrap();
        take(&mut chosen, line("listen"), Some(ctrl(b'E')));
        take(&mut chosen, line("translate"), Some(ctrl(b'E')));
        assert_eq!(chosen, Chosen::from([("translate".to_string(), Some(ctrl(b'E')))]), "the one that had them is as it came");
        take(&mut chosen, line("translate"), None);
        assert_eq!(chosen, Chosen::new(), "it never had any");
        take(&mut chosen, line("reload"), None);
        take(&mut chosen, line("listen"), Some(ctrl_shift(b'U')));
        assert_eq!(chosen, Chosen::from([("reload".to_string(), None)]), "its own again is no choice");
    }

    #[test]
    fn what_is_pressed_is_taken_refused_or_asked_about_once_more() {
        let line = lines().find(|line| line.id == "listen").unwrap();
        let none = Table::empty();
        let asked = Asked::new(line.id);
        let press = |keys: CallKeys| answer(&asked, line, &none, false, keys);
        assert_eq!(press(keys(true, false, false, 0x11)), Answer::Wait);
        assert_eq!(press(bare(vk::ESCAPE)), Answer::Leave { on: false });
        assert_eq!(press(bare(vk::TAB)), Answer::Leave { on: true });
        assert_eq!(press(bare(vk::DELETE)), Answer::Take(None));
        assert_eq!(press(bare(vk::ENTER)), Answer::Back);
        for unfit in [bare(b'K' as u16), ctrl(b'C'), ctrl(b'V'), alt(0x73), alt(vk::TAB), ctrl(vk::LEFT as u8), bare(vk::F11)] {
            assert_eq!(press(unfit), Answer::Unfit, "{unfit:?}");
        }
        assert_eq!(press(ctrl(b'K')), Answer::Take(Some(ctrl(b'K'))));
        assert_eq!(press(ctrl_shift(b'U')), Answer::Take(Some(ctrl_shift(b'U'))), "its own");
        assert_eq!(press(ctrl(b'T')), Answer::Others(Command::NewTab, ctrl(b'T')));
        assert_eq!(press(ctrl(b'3')), Answer::Others(Command::Tab(2), ctrl(b'3')));
        let twice = Asked { pressed: Some(ctrl(b'T')), ..asked.clone() };
        assert_eq!(answer(&twice, line, &none, false, ctrl(b'T')), Answer::Take(Some(ctrl(b'T'))));
        assert_eq!(answer(&twice, line, &none, false, ctrl(b'R')), Answer::Others(Command::Reload, ctrl(b'R')));
        assert_eq!(press(ctrl_shift(b'J')), Answer::Take(Some(ctrl_shift(b'J'))), "the Web Inspector is off");
        assert_eq!(answer(&asked, line, &none, true, ctrl_shift(b'J')), Answer::Others(Command::Console, ctrl_shift(b'J')));
    }

    #[test]
    fn keys_are_written_as_the_language_has_them() {
        let said = |keys| written(keys, t(), "+");
        assert_eq!(said(ctrl_shift(b'S')), "Ctrl+Shift+S");
        assert_eq!(said(alt(vk::LEFT)), "Alt+\u{2190}");
        assert_eq!(said(ctrl(0xBC)), "Ctrl+,");
        assert_eq!(said(ctrl(0xBB)), "Ctrl++");
        assert_eq!(said(ctrl(PAGE_DOWN)), "Ctrl+Page Down");
        assert_eq!(said(bare(vk::F5)), "F5");
        assert_eq!(written(ctrl_shift(b'S'), sonari_strings_in(Language::DeDe), "+"), "Strg+Umschalt+S");
    }

    #[test]
    fn the_page_says_what_was_changed_and_what_to_do_while_keys_are_pressed() {
        let mut sample = Sample::default();
        let read = |sample: &Sample, id: &str| {
            let page = page(&sample.facts(t()));
            let list = page.list.unwrap();
            let entry = list.entries.iter().find(|entry| entry.id == id).cloned();
            let back = page.groups[0].rows[0].clone();
            (entry.map(|entry| (entry.control, entry.detail)), back.label, back.off)
        };
        let button = |words: &str| Some(Control::Button(words.to_string()));
        assert_eq!(read(&sample, "reload"), (Some((button("Ctrl + R"), "Also F5".into())), "All as they came".into(), true));
        assert_eq!(read(&sample, "translate").0, Some((button("Set…"), String::new())));
        assert_eq!(read(&sample, "console").0, None, "the Web Inspector is off");
        sample.set.keys.insert("reload".into(), Some(ctrl(b'E')));
        assert_eq!(read(&sample, "reload"), (Some((button("Ctrl + E"), "Default: Ctrl + R \u{b7} Also F5".into())), "1 changed".into(), false));
        sample.about.keys_asked = Some(Asked::new("reload"));
        assert_eq!(read(&sample, "reload").0, Some((button("Press the keys"), "Esc cancels. Delete takes the shortcut away. Enter goes back to Ctrl + R.".into())));
        sample.about.keys_asked = Some(Asked { ask: KeysAsk::Others("New Tab".into()), ..Asked::new("reload") });
        assert_eq!(read(&sample, "reload").0.unwrap().1, "“New Tab” has these keys. Press them again to use them here.");
        // Its first keys given to another, it has none to be told by.
        sample.about.keys_asked = None;
        sample.set.keys = Chosen::from([("listen".to_string(), Some(ctrl(b'R')))]);
        assert_eq!(read(&sample, "reload").0, Some((button("Set…"), "Default: Ctrl + R \u{b7} Also F5".into())));
    }

    #[test]
    fn the_pages_are_told_of_the_keys_chosen() {
        set(&Chosen::from([("print".to_string(), Some(ctrl(b'E')))]));
        let held = |ctrl: bool| WinModifiers { ctrl, shift: false, alt: false };
        assert_eq!(command_for(u16::from(b'E'), held(true)), Some(Command::Print));
        assert!(is_chosen(u16::from(b'E'), held(true)));
        // The engine prints with these by itself, and is not to.
        assert!(is_freed(u16::from(b'P'), held(true)));
        assert!(!is_freed(u16::from(b'T'), held(true)) && !is_freed(u16::from(b'C'), held(true)));
        assert_eq!(of(t(), Command::Print).as_deref(), Some("Ctrl+E"));
        set(&Chosen::new());
        assert_eq!(of(t(), Command::Print).as_deref(), Some("Ctrl+P"));
        assert!(!is_freed(u16::from(b'P'), held(true)));
    }
}
