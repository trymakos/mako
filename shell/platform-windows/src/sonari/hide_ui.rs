//! What the window does while the person chooses what to hide in a page: it keeps the mouse from the
//! page, asks it what is under the pointer, and remembers what went for the site.

use mako_ui::canvas::Canvas;
use mako_ui::geom::RectF;
use shell_core::i18n::sonari_strings_in;
use shell_core::sonari::settings::site_key;

use super::hide_items::{self, HideBar, Part};
use super::web::Hiding;
use super::{Damage, SonariApp, VK_Z};
use crate::app_window::{MakoAppWindow, WinCursor, WinModifiers, vk};

/// The hand, over what a press does something to.
const IDC_HAND: u16 = 32649;

impl SonariApp {
    /// Whether something can be hidden in the page in front, for good: it is a site's, as it is.
    pub(super) fn can_hide(&self) -> bool {
        let Some(id) = self.page_in_front() else {
            return false;
        };
        self.page_url(id).and_then(site_key).is_some() && !self.is_responsive() && !self.reader.is_open(id) && !self.errors.contains_key(&id)
    }

    /// How many things are hidden in the site of the page in front; none where nothing can be.
    pub(super) fn hides(&self) -> Option<usize> {
        let url = self.page_in_front().filter(|_| self.can_hide()).and_then(|id| self.page_url(id))?;
        Some(self.settings().hidden_at(url).len())
    }

    /// The bar opens, and the page is Sonari's until it closes.
    pub(super) fn start_hiding(&mut self, window: &mut MakoAppWindow) {
        if !self.can_hide() || self.hiding.is_some() {
            return;
        }
        let Some((tab, url)) = self.page_in_front().and_then(|id| Some((id, self.page_url(id)?.to_string()))) else {
            return;
        };
        if self.find.is_some() {
            self.close_find(window, false);
        }
        let Some(chooser) = self.web.choose_hidden(tab, self.palette().blue, self.reduced_motion()) else {
            return;
        };
        // The page has the mouse no more.
        self.web.mouse(0x02A3, 0, 0);
        self.hiding = Some(HideBar { tab, url, chooser, items: Vec::new(), busy: false, inside: false, over: false, hover: None });
        self.commit_side(window);
        self.blur_address();
        window.take_keyboard_focus();
        self.list_dirty = true;
        self.mark_chrome();
    }

    /// The bar closes. What went is remembered for the site, or comes back.
    pub(super) fn end_hiding(&mut self, window: &mut MakoAppWindow, keep: bool) {
        let Some(bar) = self.hiding.take() else {
            return;
        };
        bar.chooser.end(keep);
        if keep && !bar.items.is_empty() {
            self.prefs.settings.hide_at(&bar.url, bar.items);
            self.settings_changed(window);
        }
        self.hide_geom = None;
        self.list_dirty = true;
        if self.page_in_front() == Some(bar.tab) && !self.field_focused {
            self.focus_page(window);
        }
        self.mark_chrome();
    }

    /// Everything hidden in the site in front is there again.
    pub(super) fn show_hidden(&mut self, window: &mut MakoAppWindow) {
        self.end_hiding(window, false);
        if let Some(url) = self.page_in_front().and_then(|id| self.page_url(id)).map(str::to_string) {
            self.prefs.settings.show_hidden_at(&url);
            self.settings_changed(window);
        }
    }

    /// The choosing ends with the page it is of out of sight.
    pub(super) fn watch_hiding(&mut self, window: &mut MakoAppWindow) {
        if self.hiding.as_ref().is_some_and(|bar| self.page_in_front() != Some(bar.tab)) || (self.hiding.is_some() && !self.can_hide()) {
            self.end_hiding(window, true);
        }
    }

    /// Page `id` is another one now: what went from the one before is kept.
    pub(super) fn hiding_page_began(&mut self, window: &mut MakoAppWindow, id: u64) {
        if self.hiding.as_ref().is_some_and(|bar| bar.tab == id) {
            self.end_hiding(window, true);
        }
    }

    /// Page `id` says `what` of what is chosen in it.
    pub(super) fn hiding_said(&mut self, window: &MakoAppWindow, id: u64, what: Hiding) {
        let Some(bar) = self.hiding.as_mut().filter(|bar| bar.tab == id) else {
            return;
        };
        match what {
            Hiding::Over(over) => {
                if bar.over != over {
                    bar.over = over;
                    window.show_cursor(<Self as crate::app_window::AppWindowHandler>::cursor_shape(self));
                }
                return;
            }
            Hiding::Gone(Some(item)) => bar.items.push(item),
            Hiding::Gone(None) | Hiding::Settled => bar.busy = false,
        }
        self.list_dirty = true;
        self.mark_chrome();
    }

    fn undo_hidden(&mut self) {
        if let Some(bar) = self.hiding.as_mut().filter(|bar| !bar.busy)
            && bar.items.pop().is_some()
        {
            bar.chooser.undo();
            self.list_dirty = true;
        }
    }

    /// A mouse message over the page: the page does not hear of it. The wheel is still the page's.
    pub(super) fn hide_mouse(&mut self, msg: u32, lparam: isize) -> Option<isize> {
        const MOVE: u32 = 0x0200;
        const PRESS: u32 = 0x0201;
        const DOUBLE: u32 = 0x0203;
        const WHEEL: u32 = 0x020A;
        const LEAVE: u32 = 0x02A3;
        let bar = self.hiding.as_mut()?;
        if msg == LEAVE {
            bar.inside = false;
            bar.chooser.leave();
            return None;
        }
        if !(MOVE..=0x020D).contains(&msg) || msg == WHEEL {
            return None;
        }
        let (x, y) = (f32::from((lparam & 0xFFFF) as u16 as i16), f32::from(((lparam >> 16) & 0xFFFF) as u16 as i16));
        let at = self.web.page_point(x, y);
        if std::mem::replace(&mut bar.inside, at.is_some()) && at.is_none() {
            bar.chooser.leave();
        }
        let (x, y) = at?;
        match msg {
            MOVE => bar.chooser.over(x, y),
            PRESS | DOUBLE if !bar.busy => {
                bar.busy = true;
                bar.chooser.take(x, y);
            }
            _ => {}
        }
        if bar.hover.take().is_some() {
            self.list_dirty = true;
        }
        Some(0)
    }

    /// Whether the mouse message at `(x, y)` is on the bar, which is Sonari's.
    pub(super) fn on_hide_bar(&mut self, x: f32, y: f32) -> bool {
        let on = self.hide_geom.as_ref().is_some_and(|geom| geom.contains(x, y));
        if let Some(bar) = self.hiding.as_mut().filter(|_| on)
            && std::mem::take(&mut bar.inside)
        {
            bar.chooser.leave();
        }
        on
    }

    /// The hand over what can go; none out of the page.
    pub(super) fn hide_cursor(&self) -> Option<WinCursor> {
        let bar = self.hiding.as_ref().filter(|bar| bar.inside)?;
        Some(if bar.over { WinCursor::System(IDC_HAND) } else { WinCursor::Arrow })
    }

    pub(super) fn hide_hover(&mut self, x: f32, y: f32) {
        let part = self.hide_geom.as_ref().and_then(|geom| geom.part_at(x, y));
        if let Some(bar) = self.hiding.as_mut()
            && bar.hover != part
        {
            bar.hover = part;
            self.list_dirty = true;
        }
    }

    /// A press on the bar. True when it was on it.
    pub(super) fn hide_press(&mut self, window: &mut MakoAppWindow, x: f32, y: f32) -> bool {
        let Some(geom) = self.hide_geom.as_ref().filter(|geom| geom.contains(x, y)) else {
            return false;
        };
        match geom.part_at(x, y) {
            Some(Part::Undo) => self.undo_hidden(),
            Some(Part::Cancel) => self.end_hiding(window, false),
            Some(Part::Done) => self.end_hiding(window, true),
            None => {
                self.blur_address();
                window.take_keyboard_focus();
            }
        }
        true
    }

    /// A key while something is being chosen. False for the ones that work anywhere.
    pub(super) fn hide_key(&mut self, window: &mut MakoAppWindow, key: u16, mods: WinModifiers) -> bool {
        let Some(bar) = self.hiding.as_ref() else {
            return false;
        };
        match key {
            vk::ESCAPE => self.end_hiding(window, false),
            vk::ENTER => self.end_hiding(window, true),
            vk::UP | vk::DOWN if !mods.ctrl && !mods.alt => bar.chooser.step(key == vk::UP),
            VK_Z if mods.ctrl && !mods.shift && !mods.alt => self.undo_hidden(),
            _ => return super::command_for(key, mods).is_none(),
        }
        true
    }

    /// Draws the bar in Find on Page's layer, which never has both. False when there is none.
    pub(super) fn show_hiding(&mut self) -> bool {
        let covered = self.privacy.report_open() || self.welcome.open() || self.bar_edit.open() || self.print.open();
        let front = self.page_in_front();
        let Some(bar) = self.hiding.as_ref().filter(|bar| !covered && Some(bar.tab) == front) else {
            self.hide_geom = None;
            return false;
        };
        let (count, hover) = (bar.items.len(), bar.hover);
        let palette = self.tokens_on(self.find_layer.as_ref());
        let Some(layer) = self.find_layer.as_mut() else {
            return false;
        };
        let t = sonari_strings_in(self.lang);
        let geom = hide_items::geometry(&mut self.scene.text, t, self.layout.page, self.scale);
        let (w, h) = (geom.layer.width as usize, geom.layer.height as usize);
        self.find_pixels.clear();
        self.find_pixels.resize(w * h, 0);
        let mut canvas = Canvas::new(&mut self.find_pixels, w, h);
        hide_items::draw(&mut canvas, &mut self.scene.text, t, count, hover, &geom, &palette, self.scale);
        let bar = RectF::new(geom.layer.x + geom.bar.x, geom.layer.y + geom.bar.y, geom.bar.width, geom.bar.height);
        let glass = super::glass::panel_glass(bar, geom.layer, (geom.bar.height * 0.5).round());
        let _ = layer.show_panel(geom.layer.x as i32, geom.layer.y as i32, w as u32, h as u32, &self.find_pixels, Some(glass));
        self.hide_geom = Some(geom);
        self.damage.mark(Damage::Clean);
        true
    }
}
