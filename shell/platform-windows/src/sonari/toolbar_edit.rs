//! Customizing the toolbar, as on a Mac. The sheet of `customize_sheet.rs` hangs under it, and what is
//! dragged from there goes in where it is let go; what is dragged out of the toolbar is gone from it.
//! With Ctrl the same is done at any time, with no sheet. While something is held the toolbar shows how
//! it would be, with the room of what is held left open, and the others glide to make it.

use std::time::{Duration, Instant};

use mako_ui::canvas::Canvas;
use mako_ui::geom::RectF;
use shell_core::sonari::bar_buttons::BarButton;
use shell_core::sonari::SonariPreferences;
use shell_core::sonari::settings::{SonariSettings, TabLayout, site_key};
use shell_core::sonari::toolbar::{BarItem, Kind, Toolbar};
use shell_core::sonari_strings_in;

use super::bar_buttons::BarPart;
use super::bar_place::{Placed, item_of};
use super::customize_sheet::{self as sheet, Ask, Geom, Look, Part, Told};
use super::glass_layer::{Manner, Place as Spot};
use super::glide::Scrolls;
use super::layout::{Hit, Layout, LayoutInput};
use super::prefs_places::Place;
use super::together::Order;
use super::SonariApp;
use crate::app_window::{MakoAppWindow, WinModifiers, vk};

/// How long the buttons take to make room, in seconds.
const GLIDE: f32 = 0.24;
/// How far the pointer goes, in DIPs, before what is under it is held.
const SLACK: f32 = 4.0;
/// Over the toolbar, and so far under it, is in it.
const NEAR: f32 = 14.0;

/// What is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    One(BarItem),
    /// The whole set a toolbar comes with.
    Set,
}

#[derive(Clone, Debug)]
struct Held {
    what: What,
    /// Where on the sheet it was taken from; None from the toolbar, which it leaves when it is let go
    /// anywhere else.
    part: Option<Part>,
    /// The toolbar as it was, without what is held, and what it comes with.
    was: Toolbar,
    rest: Toolbar,
    set: Toolbar,
    /// The middle of each item of `rest`, by its place.
    middles: Vec<(usize, f32)>,
    start: (f32, f32),
    at: (f32, f32),
    /// From the pointer to the corner of its picture, and that one's size.
    grab: (f32, f32),
    size: (f32, f32),
    moved: bool,
    /// Where in `rest` it would go. None out of the toolbar.
    target: Option<usize>,
    /// What it does when it is let go without having moved.
    click: Option<Hit>,
}

impl Held {
    /// The toolbar were it let go now.
    fn bar(&self) -> Toolbar {
        match (self.what, self.target) {
            _ if !self.moved => self.was.clone(),
            (What::Set, Some(_)) => self.set.clone(),
            (What::One(item), Some(at)) => {
                let mut bar = self.rest.clone();
                bar.insert(item, at);
                bar
            }
            (_, None) if self.part.is_none() => self.rest.clone(),
            (_, None) => self.was.clone(),
        }
    }

    /// Where it would go with the pointer at `(x, y)`: before the first whose middle is past that.
    fn aim(&mut self, (x, y): (f32, f32), toolbar: RectF, near: f32) {
        self.at = (x, y);
        let inside = y >= toolbar.y - near && y <= toolbar.bottom() + near && x >= -near && x <= toolbar.right() + near;
        self.target = inside.then(|| self.middles.iter().find(|(_, middle)| x < *middle).map_or(self.rest.items().len(), |(at, _)| *at));
    }
}

/// The sheet while it is open.
#[derive(Default)]
struct Sheet {
    scroll: f32,
    lit: Option<Part>,
    pressed: Option<Part>,
    focus: Option<Part>,
    geom: Option<Geom>,
}

#[derive(Default)]
pub(super) struct BarEdit {
    /// Where the buttons were, and how far from there they are.
    glide: Option<(Placed, f32)>,
    held: Option<Held>,
    sheet: Option<Sheet>,
    /// A button with a menu under it is being pressed, since when.
    waits: Option<(Hit, Instant)>,
}

/// How long one is pressed until its menu opens, as Safari's.
const LONG: Duration = Duration::from_millis(500);

impl BarEdit {
    /// What the toolbar shows: how it would be with what is held let go, else what is `kept`.
    pub(super) fn shown(&self, kept: impl FnOnce() -> Toolbar) -> Toolbar {
        self.held.as_ref().filter(|held| held.moved).map_or_else(kept, Held::bar)
    }

    pub(super) fn glide(&self) -> Option<(&Placed, f32)> {
        self.glide.as_ref().map(|(was, far)| (was, 1.0 - (1.0 - far).powi(3)))
    }

    pub(super) fn moving(&self) -> bool {
        self.glide.is_some() || self.waits.is_some()
    }

    /// `hit` is being pressed: Back's and Forward's pages, and what New Tab can open again, show when
    /// it is pressed for long.
    pub(super) fn wait(&mut self, hit: Hit) {
        self.waits = matches!(hit, Hit::Back | Hit::Forward | Hit::NewTab).then(|| (hit, Instant::now()));
    }

    pub(super) fn let_wait_go(&mut self) {
        self.waits = None;
    }

    pub(super) fn open(&self) -> bool {
        self.sheet.is_some()
    }

    pub(super) fn holds(&self) -> bool {
        self.held.is_some()
    }

    /// The toolbar is being changed: everything of it is seen as it is when it can be used.
    pub(super) fn editing(&self) -> bool {
        self.open() || self.held.as_ref().is_some_and(|held| held.moved)
    }

    /// What is held over the toolbar: its room there is left open.
    pub(super) fn hole(&self) -> Option<BarItem> {
        match self.held.as_ref().filter(|held| held.moved && held.target.is_some())?.what {
            What::One(item) => Some(item),
            What::Set => None,
        }
    }

    pub(super) fn scroll(&self) -> Option<(f32, f32)> {
        self.sheet.as_ref().map(|sheet| (sheet.scroll, sheet.geom.as_ref().map_or(0.0, |geom| geom.most_scroll)))
    }

    pub(super) fn scroll_to(&mut self, to: f32) {
        if let Some(sheet) = self.sheet.as_mut() {
            sheet.scroll = to;
        }
    }
}

/// What the drawing of the toolbar's buttons has to know of them.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct BarView<'a> {
    /// Those that would do nothing for the page in front.
    pub off: &'a [Hit],
    /// The toolbar's items while it is being changed: its spaces are then seen too.
    pub editing: Option<&'a Toolbar>,
    pub hole: Option<BarItem>,
    /// The number of trackers beside the shield, if it says one.
    pub count: &'a str,
    /// Only the other tabs sound: whether all of them are silenced.
    pub others: Option<bool>,
    /// How many windows the page in front was kept from opening.
    pub popups: usize,
}

impl BarView<'_> {
    pub(super) fn is_on(&self, hit: Hit) -> bool {
        self.editing.is_some() || !self.off.contains(&hit)
    }

    /// Whether `hit` is held, and so not in its place.
    pub(super) fn is_away(&self, hit: Hit) -> bool {
        self.hole.is_some_and(|item| item_of(hit) == Some(item))
    }
}

impl SonariApp {
    pub(super) fn bar_kind(&self) -> Kind {
        Kind { compact: self.settings().tab_layout == TabLayout::Compact, private: self.private, profile: self.profile.clone() }
    }

    /// This window's toolbar: what is kept of it, with the extensions' buttons.
    pub(super) fn toolbar_now(&self) -> Toolbar {
        let bar = self.settings().toolbar(&self.bar_kind()).with_extensions(self.ext_buttons.ids());
        let inspector = BarItem::Button(BarButton::Inspector);
        if self.settings().show_develop || !bar.has(inspector) {
            return bar;
        }
        // Safari takes the inspector's button away with the features for web developers.
        Toolbar::of(bar.items().iter().copied().filter(|item| *item != inspector))
    }

    /// The set the toolbar comes with, and the button of every extension that is on.
    fn whole_set(&self) -> Toolbar {
        Toolbar::standard(&self.bar_kind()).with_extensions(&self.extensions_on())
    }

    fn extensions_on(&self) -> Vec<&'static str> {
        if self.private { Vec::new() } else { self.ext_buttons.to_offer(&self.engine_extensions).iter().map(|ext| ext.id).collect() }
    }

    fn keep_toolbar(&mut self, window: &mut MakoAppWindow, bar: Toolbar) {
        let kind = self.bar_kind();
        if !self.private {
            // An extension whose button was put in has one in every window, and so has none one whose
            // button was taken out. Where they are is this toolbar's own.
            let here: Vec<String> = bar.items().iter().filter_map(|item| if let BarItem::Extension(id) = item { Some(id.to_string()) } else { None }).collect();
            let shows = &mut self.prefs.settings.extension_bar;
            for id in self.ext_buttons.ids().iter().filter(|id| !bar.has(BarItem::Extension(id))) {
                shows.show(id, false);
            }
            here.iter().for_each(|id| shows.show(id, true));
            shows.arrange(&here);
        }
        let kept = self.prefs.settings.toolbar(&kind).changed_to(&bar, self.ext_buttons.ids());
        self.prefs.settings.toolbars.keep(&kind, kept);
        self.settings_changed(window);
    }

    /// What a private window writes: how its toolbar was made, over what the file has. Nothing else that
    /// was changed there, which may tell where it was.
    pub(super) fn persist_private_bar(&mut self, window: &MakoAppWindow) {
        if !take_bar(&mut self.settings_known, &self.prefs.settings) {
            return;
        }
        // With no file there is nothing to write over, and one with only this would not be a first start.
        let raw = std::fs::read_to_string(&self.prefs_path).ok();
        let Some(mut kept) = raw.and_then(|raw| SonariPreferences::from_json(&raw)) else {
            return;
        };
        take_bar(&mut kept.settings, &self.prefs.settings);
        if let Some(json) = kept.to_json_pretty() {
            super::write_atomically(&self.prefs_path, &json);
        }
        self.prefs_seen = super::file_stamp(&self.prefs_path);
        self.shared.order(Order::Follow { from: window.hwnd(), settings: Box::new(kept.settings), pins: (kept.pinned, kept.other_pins) });
    }

    /// The buttons are laid out again, gliding from where they are.
    fn glide_bar(&mut self) {
        if !self.reduced_motion() {
            self.bar_edit.glide = Some((self.layout.placed.clone(), 0.0));
        }
        self.lay_out(false);
        self.mark_chrome();
    }

    /// Moves them on.
    pub(super) fn step_bar_edit(&mut self, dt: f32) {
        let Some((_, far)) = self.bar_edit.glide.as_mut() else {
            return;
        };
        *far += dt / GLIDE;
        if *far >= 1.0 {
            self.bar_edit.glide = None;
        }
        self.lay_out(false);
        // What hangs from a button, or lists what the toolbar has.
        self.list_dirty = true;
        self.mark_chrome();
    }

    /// The buttons that would do nothing now, as Safari dims them.
    pub(super) fn bar_off(&self) -> Vec<Hit> {
        let one = |button: BarButton| Hit::Bar(BarPart::One(button));
        let mut off = Vec::new();
        let Some(tab) = self.tabs.active().filter(|_| self.has_real_page()) else {
            off.extend([BarButton::AutoFill, BarButton::SiteSettings, BarButton::CopyLink, BarButton::Mail, BarButton::Reload, BarButton::Print, BarButton::Inspector].map(one));
            off.extend([BarPart::Smaller, BarPart::Larger].map(Hit::Bar));
            return off;
        };
        let zoom = self.zoom_of(&tab.url);
        for (part, up) in [(BarPart::Smaller, false), (BarPart::Larger, true)] {
            if (super::zoom_step(zoom, up) - zoom).abs() < 0.001 {
                off.push(Hit::Bar(part));
            }
        }
        if site_key(&tab.url).is_none() {
            off.push(one(BarButton::SiteSettings));
        }
        off
    }

    // ----- The sheet -----

    /// Customize Toolbar was chosen.
    pub(super) fn open_bar_sheet(&mut self, window: &mut MakoAppWindow) {
        if self.is_app() || self.is_settings() || !self.layout.has_chrome() {
            return self.open_settings_at(window, Some(Place::Toolbar));
        }
        if self.bar_edit.open() {
            return;
        }
        self.close_popovers();
        self.blur_address();
        window.take_keyboard_focus();
        self.leave_controls();
        self.leave_field();
        self.rest_pointer();
        self.bar_edit.sheet = Some(Sheet::default());
        self.list_dirty = true;
        self.mark_chrome();
    }

    pub(super) fn close_bar_sheet(&mut self, window: &mut MakoAppWindow) {
        if self.bar_edit.sheet.is_none() {
            return;
        }
        self.drop_bar_item();
        self.bar_edit.sheet = None;
        self.list_dirty = true;
        self.mark_chrome();
        self.focus_page(window);
    }

    /// Whether the sheet has the mouse and the keys: a question that came over it has them first.
    fn bar_sheet_answers(&self) -> bool {
        self.bar_edit.open() && self.front_sheet().is_none() && !self.privacy.report_open() && !self.welcome.open()
    }

    /// Draws the sheet in the layer over the page. False when it is not open.
    pub(super) fn show_bar_sheet(&mut self) -> bool {
        if !self.bar_edit.open() {
            return false;
        }
        if !self.layout.has_chrome() {
            // The toolbar went, with the window filling the screen.
            self.drop_bar_item();
            self.bar_edit.sheet = None;
            return false;
        }
        let (s, t, kind) = (self.scale, sonari_strings_in(self.lang), self.bar_kind());
        let exts = self.ext_buttons.to_offer(&self.engine_extensions);
        let told = Told { t, exts: &exts };
        let offers = sheet::offered(self.private, self.prefs.settings.show_develop, &exts);
        let there = self.bar_edit.shown(|| self.toolbar_now());
        let palette = self.tokens_on(self.top_layer.as_ref());
        let window = (self.width as f32, self.height as f32);
        let away = self.bar_edit.held.as_ref().filter(|held| held.moved).and_then(|held| held.part).filter(|part| {
            // Of the spaces there are as many as one wants.
            !matches!(part, Part::Item(n) if offers.get(*n).is_some_and(|item| item.repeats()))
        });
        let Some(state) = self.bar_edit.sheet.as_mut() else {
            return false;
        };
        let geom = sheet::geometry(&mut self.scene.text, &Ask { told, offers: &offers, kind: &kind, scroll: state.scroll, window, below: self.layout.toolbar.bottom(), s });
        state.scroll = state.scroll.min(geom.most_scroll);
        let (w, h) = (geom.panel.width.max(1.0) as usize, geom.panel.height.max(1.0) as usize);
        self.list_pixels.clear();
        self.list_pixels.resize(w * h, 0);
        let pressed = state.pressed == Some(Part::Done) && state.lit == Some(Part::Done);
        let look = Look { told, palette: &palette, there: &there, pressed, focus: state.focus, away, s };
        self.scene.draw_customize(&mut Canvas::new(&mut self.list_pixels, w, h), &geom, &look);
        if let Some(layer) = self.top_layer.as_mut() {
            let glass = super::glass::panel_glass(geom.panel, geom.panel, sheet::RADIUS * s);
            let place = Spot { x: geom.panel.x as i32, y: geom.panel.y as i32, width: w as u32, height: h as u32 };
            let _ = layer.show_as(Manner::Sheet, place, &self.list_pixels, glass);
        }
        state.geom = Some(geom);
        self.list = None;
        // Nothing of the window answers but the toolbar, which is asked first.
        self.popover_panel = Some(RectF::new(0.0, 0.0, window.0, window.1));
        true
    }

    /// What the sheet offers this window.
    fn bar_offers(&self) -> Vec<BarItem> {
        sheet::offered(self.private, self.settings().show_develop, &self.ext_buttons.to_offer(&self.engine_extensions))
    }

    fn sheet_part_at(&self, x: f32, y: f32) -> Option<Part> {
        self.bar_edit.sheet.as_ref()?.geom.as_ref()?.part_at(x, y)
    }

    pub(super) fn bar_sheet_hover(&mut self, x: f32, y: f32) -> bool {
        if !self.bar_sheet_answers() {
            return false;
        }
        let part = self.sheet_part_at(x, y);
        if let Some(sheet) = self.bar_edit.sheet.as_mut()
            && sheet.lit != part
        {
            sheet.lit = part;
            // As on a Mac nothing lights up under the pointer: only the button lets go of what it shows.
            if sheet.pressed == Some(Part::Done) {
                self.list_dirty = true;
                self.mark_chrome();
            }
        }
        self.over_list = true;
        self.leave_controls();
        true
    }

    /// The left button went down with the sheet open. False when it was on the window's own buttons.
    pub(super) fn bar_sheet_press(&mut self, window: &mut MakoAppWindow, x: f32, y: f32) -> bool {
        if !self.bar_sheet_answers() || self.layout.lights.hit_button(x, y).is_some() {
            return false;
        }
        window.capture_pointer();
        if self.layout.toolbar.contains(x, y) || self.layout.start.hit(x, y).is_some() {
            self.hold_from_bar((x, y), None);
            return true;
        }
        let part = self.sheet_part_at(x, y);
        let offers = self.bar_offers();
        let what = match part {
            // The field is only shown there: it never leaves the toolbar.
            Some(Part::Item(n)) => offers.get(n).filter(|item| item.leaves()).map(|item| What::One(*item)),
            Some(Part::Default) => Some(What::Set),
            Some(Part::Done) | None => None,
        };
        let Some(state) = self.bar_edit.sheet.as_mut() else {
            return true;
        };
        (state.pressed, state.lit, state.focus) = (part, part, None);
        let picture = part.and_then(|part| state.geom.as_ref()?.in_window(part));
        if let Some((what, picture)) = what.zip(picture) {
            self.hold_bar(what, part, None, picture, (x, y), None);
        }
        self.list_dirty = true;
        self.mark_chrome();
        true
    }

    /// The button came up. True when the sheet had it.
    pub(super) fn bar_sheet_release(&mut self, window: &mut MakoAppWindow, x: f32, y: f32) -> bool {
        let over = self.sheet_part_at(x, y);
        let Some(pressed) = self.bar_edit.sheet.as_mut().and_then(|sheet| sheet.pressed.take()) else {
            return false;
        };
        window.release_pointer();
        self.list_dirty = true;
        self.mark_chrome();
        if pressed == Part::Done && over == Some(Part::Done) {
            self.close_bar_sheet(window);
        }
        true
    }

    pub(super) fn bar_sheet_wheel(&mut self, by: f32) -> bool {
        if !self.bar_sheet_answers() {
            return false;
        }
        // What is held was taken from where it still is.
        if !self.bar_edit.holds() {
            self.glide_by(Scrolls::Customize, by);
        }
        true
    }

    /// A key with the sheet open. False for a command, which closes it.
    pub(super) fn bar_sheet_key(&mut self, window: &mut MakoAppWindow, key: u16, mods: WinModifiers) -> bool {
        if !self.bar_sheet_answers() {
            return false;
        }
        if key == vk::ESCAPE {
            if !self.drop_bar_item() {
                self.close_bar_sheet(window);
            }
            return true;
        }
        let Some(sheet) = self.bar_edit.sheet.as_ref() else {
            return false;
        };
        let focus = sheet.focus;
        let offers = self.bar_offers();
        let item = match focus {
            Some(Part::Item(n)) => offers.get(n).copied().filter(|item| item.leaves()),
            _ => None,
        };
        // With Ctrl it goes one place along the toolbar.
        if mods.ctrl && matches!(key, vk::LEFT | vk::RIGHT) {
            if let Some(item) = item {
                self.nudge_bar_item(window, item, key == vk::RIGHT);
            }
            return true;
        }
        if super::command_for(key, mods).is_some() {
            self.close_bar_sheet(window);
            return false;
        }
        let Some(geom) = sheet.geom.as_ref() else {
            return true;
        };
        let parts = geom.parts();
        let count = parts.len();
        let now = focus.and_then(|part| parts.iter().position(|p| *p == part));
        let by = |n: isize| now.map_or(if n > 0 { 0 } else { count - 1 }, |at| (at as isize + n).clamp(0, count as isize - 1) as usize);
        let round = |n: isize| now.map_or(if n > 0 { 0 } else { count - 1 }, |at| (at as isize + n).rem_euclid(count as isize) as usize);
        // Up from the first row stays there; down from the last goes to what is under all of them.
        let to = match key {
            vk::TAB if mods.shift => round(-1),
            vk::TAB => round(1),
            vk::LEFT => by(-1),
            vk::RIGHT => by(1),
            vk::UP => match now {
                Some(at) if at >= offers.len() => at - 1,
                Some(at) => geom.beside(at, false).unwrap_or(at),
                None => count - 1,
            },
            vk::DOWN => match now {
                Some(at) if at >= offers.len() => (at + 1).min(count - 1),
                Some(at) => geom.beside(at, true).unwrap_or(offers.len()),
                None => 0,
            },
            vk::HOME => 0,
            vk::END => count - 1,
            vk::PAGE_DOWN | vk::PAGE_UP => {
                let page = if key == vk::PAGE_DOWN { geom.grid.height } else { -geom.grid.height };
                self.glide_by(Scrolls::Customize, page);
                return true;
            }
            vk::ENTER | vk::SPACE => {
                match (focus, item) {
                    (_, Some(item)) => self.turn_bar_item(window, item),
                    (Some(Part::Default), _) => {
                        let set = self.whole_set();
                        self.change_toolbar(window, set);
                    }
                    (Some(Part::Done), _) => self.close_bar_sheet(window),
                    // As on a Mac: Enter is the button in blue.
                    (None, _) if key == vk::ENTER => self.close_bar_sheet(window),
                    _ => {}
                }
                return true;
            }
            vk::DELETE | vk::BACKSPACE => {
                let bar = self.toolbar_now();
                if let Some(item) = item.filter(|item| bar.has(*item)) {
                    self.turn_bar_item(window, item);
                }
                return true;
            }
            _ => return true,
        };
        let scroll = geom.scroll_to(parts[to], sheet.scroll);
        if let Some(sheet) = self.bar_edit.sheet.as_mut() {
            (sheet.focus, sheet.scroll) = (Some(parts[to]), scroll);
        }
        self.list_dirty = true;
        self.mark_chrome();
        true
    }

    /// The toolbar is `bar` from now on.
    fn change_toolbar(&mut self, window: &mut MakoAppWindow, bar: Toolbar) {
        if bar == self.toolbar_now() {
            return;
        }
        if !self.reduced_motion() {
            self.bar_edit.glide = Some((self.layout.placed.clone(), 0.0));
        }
        self.keep_toolbar(window, bar);
        self.list_dirty = true;
        self.mark_chrome();
    }

    /// Puts `item` in its usual place, or takes it out. Another space comes with each time.
    fn turn_bar_item(&mut self, window: &mut MakoAppWindow, item: BarItem) {
        let mut bar = self.toolbar_now();
        if item.repeats() {
            let end = bar.items().len();
            bar.insert(item, end);
        } else {
            let on = !bar.has(item);
            bar.set(item, on, self.bar_kind().compact);
        }
        self.change_toolbar(window, bar);
    }

    fn nudge_bar_item(&mut self, window: &mut MakoAppWindow, item: BarItem, on: bool) {
        let mut bar = self.toolbar_now();
        // Of the spaces, the last: the one that came last.
        let Some(at) = bar.items().iter().rposition(|here| *here == item) else {
            return;
        };
        bar.move_to(at, if on { at + 2 } else { at.saturating_sub(1) });
        self.change_toolbar(window, bar);
    }

    // ----- What is held -----

    /// With Ctrl a button of the toolbar goes with the pointer, as with a Mac's Command. True when it
    /// was one that can.
    pub(super) fn hold_with_ctrl(&mut self, window: &MakoAppWindow, x: f32, y: f32) -> bool {
        let busy = self.is_app() || self.is_settings() || !self.layout.has_chrome() || self.popover_panel.is_some() || self.front_sheet().is_some() || self.privacy.report_open() || self.welcome.open();
        let Some(hit) = (!busy).then(|| self.chrome_at(x, y)).flatten() else {
            return false;
        };
        // As on the Mac with its Command: an extension is to be moved, not opened.
        let click = Some(hit).filter(|hit| !matches!(hit, Hit::Extension(_)));
        if !item_of(hit).is_some_and(BarItem::leaves) || !self.hold_from_bar((x, y), click) {
            return false;
        }
        self.blur_address();
        self.pressed = Some(hit);
        self.buttons.set_pressed(Some(hit));
        window.capture_pointer();
        self.mark_chrome();
        true
    }

    /// A button pressed for long opens what is under it.
    pub(super) fn long_press(&mut self, window: &MakoAppWindow) {
        let Some((hit, since)) = self.bar_edit.waits else {
            return;
        };
        if self.pressed != Some(hit) {
            self.bar_edit.waits = None;
        } else if since.elapsed() >= LONG {
            self.bar_edit.waits = None;
            let there = match hit {
                Hit::Back => self.can_step().0,
                Hit::Forward => self.can_step().1,
                _ => true,
            };
            if !there {
                return;
            }
            self.pressed = None;
            self.buttons.set_pressed(None);
            window.release_pointer();
            match hit {
                Hit::NewTab => {
                    let menu = self.new_tab_menu();
                    self.menu_below(self.layout.new_tab, menu);
                }
                hit => self.trail_asked(hit == Hit::Forward),
            }
            self.mark_chrome();
        }
    }

    /// Whether what is at `(x, y)` of the toolbar can be taken: it is, and goes with the pointer once
    /// that moves. `click` is what it does if it does not.
    pub(super) fn hold_from_bar(&mut self, (x, y): (f32, f32), click: Option<Hit>) -> bool {
        let found = self.layout.placed.items.iter().find(|(_, rect)| rect.contains(x, y)).copied();
        let bar = self.toolbar_now();
        let Some((at, rect, item)) = found.and_then(|(at, rect)| Some((at, rect, *bar.items().get(at)?))).filter(|(.., item)| item.leaves()) else {
            return false;
        };
        // A space has no more of a picture than its outline.
        let side = sheet::width_of(item) * self.scale;
        let picture = if item == BarItem::FlexibleSpace { RectF { x: x - side * 0.5, width: side, ..rect } } else { rect };
        self.hold_bar(What::One(item), None, Some(at), picture, (x, y), click);
        true
    }

    fn hold_bar(&mut self, what: What, part: Option<Part>, from: Option<usize>, picture: RectF, (x, y): (f32, f32), click: Option<Hit>) {
        let was = self.toolbar_now();
        let mut rest = was.clone();
        let from = match what {
            What::One(item) if !item.repeats() => was.place(item),
            _ => from,
        };
        if let Some(at) = from {
            rest.remove(at);
        }
        let set = self.whole_set();
        self.bar_edit.held = Some(Held {
            what,
            part,
            was,
            rest,
            set,
            middles: Vec::new(),
            start: (x, y),
            at: (x, y),
            grab: (picture.x - x, picture.y - y),
            size: (picture.width, picture.height),
            moved: false,
            target: None,
            click,
        });
    }

    /// The middle of each item `bar` would have, by its place, from the start.
    fn middles_of(&self, bar: &Toolbar) -> Vec<(usize, f32)> {
        let input = LayoutInput { bar: bar.clone(), glide: None, ..self.layout_input(None) };
        let layout = Layout::compute_with(input, self.beside());
        layout.placed.items.iter().map(|(at, rect)| (*at, rect.center_x())).collect()
    }

    /// The pointer moved. True while something of the toolbar goes with it.
    pub(super) fn drag_bar_item(&mut self, window: &MakoAppWindow, x: f32, y: f32) -> bool {
        let Some(mut held) = self.bar_edit.held.take() else {
            return false;
        };
        let was = held.bar();
        if !held.moved {
            let slack = SLACK * self.scale;
            if (x - held.start.0).abs() <= slack && (y - held.start.1).abs() <= slack {
                self.bar_edit.held = Some(held);
                return true;
            }
            held.moved = true;
            held.middles = self.middles_of(&held.rest);
            self.pressed = None;
            self.buttons.set_pressed(None);
            self.buttons.set_hovered(None);
            self.hovered = None;
            self.list_dirty = true;
        }
        held.aim((x, y), self.layout.toolbar, NEAR * self.scale);
        let changed = held.bar() != was;
        self.bar_edit.held = Some(held);
        if changed {
            self.list_dirty = true;
            self.glide_bar();
        }
        self.mark_chrome();
        self.show_held_bar_item(window);
        true
    }

    /// The picture that goes with the pointer.
    fn show_held_bar_item(&mut self, window: &MakoAppWindow) {
        let s = self.scale;
        let palette = self.palette();
        let exts = self.ext_buttons.to_offer(&self.engine_extensions);
        let told = Told { t: sonari_strings_in(self.lang), exts: &exts };
        let Some(held) = self.bar_edit.held.as_ref().filter(|held| held.moved) else {
            return;
        };
        let pad = (super::glass::SHADOW_PAD * s * 0.5).round();
        let (w, h) = (held.size.0.round().max(1.0), held.size.1.round().max(1.0));
        let (cw, ch) = ((w + pad * 2.0) as usize, (h + pad * 2.0) as usize);
        self.ghost_pixels.clear();
        self.ghost_pixels.resize(cw * ch, 0);
        let mut canvas = Canvas::new(&mut self.ghost_pixels, cw, ch);
        let rect = RectF::new(pad, pad, w, h);
        let radius = h * 0.5;
        // It may be over anything: nothing of that shows through. An item has a ground of its own.
        let solid = |canvas: &mut Canvas<'_>, radius: f32| {
            super::glass::panel_shadow(canvas, rect, radius, palette.dark, s);
            canvas.fill_rounded_rect(rect, radius, super::glass::popover_fill(palette.dark) | 0xFF00_0000);
            super::glass::panel_edge(canvas, rect, radius, palette.dark, s);
        };
        match held.what {
            What::One(item) => {
                if item.repeats() {
                    solid(&mut canvas, 8.0 * s);
                } else {
                    super::glass::panel_shadow(&mut canvas, rect, radius, palette.dark, s);
                }
                self.scene.draw_bar_item(&mut canvas, item, rect, told, palette.dark, s);
            }
            What::Set => {
                solid(&mut canvas, sheet::STRIP_ROUND * s);
                if let Some(geom) = self.bar_edit.sheet.as_ref().and_then(|sheet| sheet.geom.as_ref()) {
                    self.scene.draw_bar_set(&mut canvas, geom, (geom.strip.x - pad, geom.strip.y - pad), &palette, told, s);
                }
            }
        }
        let at = (held.at.0 + held.grab.0 - pad, held.at.1 + held.grab.1 - pad);
        self.show_aloft(window, at, (cw as u32, ch as u32));
    }

    /// The button came up. True when something of the toolbar was held: it is where it was let go, or
    /// out of the toolbar.
    pub(super) fn let_go_bar_item(&mut self, window: &mut MakoAppWindow) -> bool {
        let Some(held) = self.bar_edit.held.take() else {
            return false;
        };
        if let Some(sheet) = self.bar_edit.sheet.as_mut() {
            sheet.pressed = None;
        }
        self.pressed = None;
        self.buttons.set_pressed(None);
        self.list_dirty = true;
        self.mark_chrome();
        if !held.moved {
            if let Some(hit) = held.click {
                self.click_bar(window, hit);
            }
            return true;
        }
        self.hide_ghost();
        let bar = held.bar();
        if bar == held.was {
            self.glide_bar();
        } else {
            self.keep_toolbar(window, bar);
        }
        true
    }

    /// Escape, or the mouse taken away: the toolbar is as it was. False when nothing was held.
    pub(super) fn drop_bar_item(&mut self) -> bool {
        let Some(held) = self.bar_edit.held.take() else {
            return false;
        };
        if let Some(sheet) = self.bar_edit.sheet.as_mut() {
            sheet.pressed = None;
        }
        if held.moved {
            self.hide_ghost();
            self.list_dirty = true;
            self.glide_bar();
        }
        true
    }
}

/// Has `kept` with the toolbars of `here`, and nothing else of it. True when they were others.
fn take_bar(kept: &mut SonariSettings, here: &SonariSettings) -> bool {
    let same = kept.toolbars == here.toolbars && kept.tracker_count == here.tracker_count;
    kept.toolbars.clone_from(&here.toolbars);
    kept.tracker_count = here.tracker_count;
    !same
}

#[cfg(test)]
mod tests {
    use super::*;
    use BarItem::*;

    fn held(what: What, part: Option<Part>, from: Option<usize>) -> Held {
        let was = Toolbar::standard(&Kind::default());
        let mut rest = was.clone();
        if let Some(at) = from {
            rest.remove(at);
        }
        let middles = (0..rest.items().len()).map(|n| (n, 100.0 * n as f32 + 50.0)).collect();
        let set = Toolbar::of([Sidebar, Field]);
        Held { what, part, was, rest, set, middles, start: (0.0, 0.0), at: (0.0, 0.0), grab: (0.0, 0.0), size: (36.0, 36.0), moved: true, target: None, click: None }
    }

    const BAR: RectF = RectF { x: 0.0, y: 0.0, width: 2000.0, height: 52.0 };

    #[test]
    fn of_a_private_window_only_the_toolbar_is_kept() {
        let mut kept = SonariSettings::default();
        let mut here = SonariSettings { tracker_count: Some(false), ..kept.clone() };
        here.read_site("https://private.example/", true);
        let kind = Kind { private: true, ..Kind::default() };
        here.toolbars.keep(&kind, Toolbar::of([BarItem::Sidebar, BarItem::Field, BarItem::Button(BarButton::History)]));
        assert!(take_bar(&mut kept, &here));
        assert_eq!((&kept.toolbars, kept.tracker_count), (&here.toolbars, Some(false)));
        let rest = SonariSettings { toolbars: Default::default(), tracker_count: None, ..kept.clone() };
        assert!(here != kept && rest == SonariSettings::default(), "where it was is not told");
        assert!(!take_bar(&mut kept, &here), "written once");
    }

    #[test]
    fn what_leaves_the_toolbar_is_gone_and_back_over_it_is_where_the_pointer_is() {
        let was = Toolbar::standard(&Kind::default());
        let share = was.place(Share).unwrap();
        let mut held = held(What::One(Share), None, Some(share));
        held.aim((300.0, 400.0), BAR, 14.0);
        assert!(held.target.is_none() && !held.bar().has(Share));
        held.aim((210.0, 20.0), BAR, 14.0);
        assert_eq!(held.bar().place(Share), Some(2), "before the first whose middle is past it");
        held.aim((5000.0, 20.0), BAR, 14.0);
        assert!(held.target.is_none(), "past the end of the window is out of it");
        held.aim((1990.0, 20.0), BAR, 14.0);
        assert_eq!(held.bar().items().last(), Some(&Share));
        held.moved = false;
        assert_eq!(held.bar(), was, "until it moves nothing changes");
    }

    #[test]
    fn what_comes_from_the_sheet_changes_nothing_until_it_is_over_the_toolbar() {
        let print = Button(BarButton::Print);
        let mut held = held(What::One(print), Some(Part::Item(3)), None);
        held.aim((400.0, 300.0), BAR, 14.0);
        assert_eq!(held.bar(), held.was);
        held.aim((400.0, 60.0), BAR, 14.0);
        assert!(held.bar().has(print), "a little under the toolbar is still over it");
        let mut space = super::tests::held(What::One(FlexibleSpace), Some(Part::Item(20)), None);
        space.aim((500.0, 20.0), BAR, 14.0);
        let count = |bar: &Toolbar| bar.items().iter().filter(|item| **item == FlexibleSpace).count();
        assert_eq!(count(&space.bar()), count(&space.was) + 1);
    }

    #[test]
    fn the_whole_set_takes_the_place_of_what_is_there() {
        let mut held = held(What::Set, Some(Part::Default), None);
        held.aim((500.0, 300.0), BAR, 14.0);
        assert_eq!(held.bar(), held.was);
        held.aim((500.0, 30.0), BAR, 14.0);
        assert_eq!(held.bar(), held.set);
    }

    #[test]
    fn what_is_held_leaves_its_room_open_and_nothing_else_does() {
        let mut edit = BarEdit::default();
        assert!(edit.hole().is_none() && !edit.editing());
        let mut held = held(What::One(Share), None, Some(9));
        held.aim((300.0, 20.0), BAR, 14.0);
        edit.held = Some(held.clone());
        assert_eq!(edit.hole(), Some(Share));
        let view = BarView { hole: edit.hole(), ..BarView::default() };
        assert!(view.is_away(Hit::Share) && !view.is_away(Hit::NewTab));
        held.aim((300.0, 400.0), BAR, 14.0);
        edit.held = Some(held);
        assert!(edit.hole().is_none() && edit.editing());
    }

    #[test]
    fn what_does_nothing_is_dim_but_while_the_toolbar_is_changed() {
        let off = [Hit::Bar(BarPart::Larger)];
        let view = BarView { off: &off, ..BarView::default() };
        assert!(!view.is_on(Hit::Bar(BarPart::Larger)) && view.is_on(Hit::Bar(BarPart::Smaller)));
        let bar = Toolbar::standard(&Kind::default());
        assert!(BarView { editing: Some(&bar), ..view }.is_on(Hit::Bar(BarPart::Larger)));
    }
}
