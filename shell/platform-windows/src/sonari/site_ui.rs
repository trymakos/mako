//! What the window does for the site panel: opening it from the lock, its clicks and keys, the
//! permissions it changes and the data it clears.

use mako_ui::canvas::Canvas;
use mako_ui::geom::RectF;
use shell_core::i18n::sonari_strings_in;
use shell_core::sonari::bar_buttons::BarButton;
use shell_core::sonari::settings::{Permission, PermissionKind, file_key, place_key, place_name};
use shell_core::sonari::{is_own_page, is_secure};
use shell_ui::{AnchorPlacement, GlassMenuIcon};

use super::bar_buttons::BarPart;
use super::devices;
use super::glass_layer::Hung;
use super::glide::Scrolls;
use super::layout::Hit;
use super::menus::{self, Action};
use super::prefs::Pane;
use super::prefs_places::Place;
use super::site_panel::{self, CHOICES, Door, Part, Pens, SitePanel};
use super::web::Closed;
use super::{Command, Damage, SonariApp, Surface, command_for};
use crate::app_window::{MakoAppWindow, WinModifiers, vk};
use crate::mac_popover;

impl SonariApp {
    /// The panel opens for the page in front, hung from the `door` it was opened by, or closes.
    pub(super) fn toggle_site_panel(&mut self, window: &mut MakoAppWindow, door: Door) {
        if self.site_panel.is_some() {
            self.close_site_panel();
            return self.focus_page(window);
        }
        let Some(tab) = self.tabs.active().filter(|t| !is_own_page(&t.url) && (t.url.starts_with("http") || file_key(&t.url).is_some())) else {
            return;
        };
        let (id, url) = (tab.id, tab.url.clone());
        let file = file_key(&url).is_some();
        self.end_hiding(window, true);
        self.downloads_open = false;
        self.close_translate_card();
        self.site_panel = Some(SitePanel {
            tab: id,
            door,
            from: None,
            site: place_name(&place_key(&url).unwrap_or_else(|| url.clone())),
            secure: is_secure(&url) && !self.is_doubted(&url),
            file,
            stale: false,
            devices: None,
            url: url.clone(),
            cookies: None,
            expanded: false,
            hover: None,
            focus: None,
            scroll: 0.0,
            said: None,
            reads: (!self.private).then(|| self.settings().reader_for(&url)),
            blocks: self.guards(&url).then(|| !self.trackers_let(&url)),
            notices: (!self.private && !file && self.settings().close_notices).then(|| self.settings().closes_notices(&url)),
            closed: None,
            flip: Default::default(),
        });
        self.rest_pointer();
        if !file {
            self.web.ask_notice(id);
            self.web.count_cookies(id, &url);
        }
        self.web.look_for_devices();
        // Its keys are the panel's while it is open, and not the page's.
        self.blur_address();
        window.take_keyboard_focus();
        self.list_dirty = true;
        self.mark_chrome();
    }

    pub(super) fn close_site_panel(&mut self) {
        if self.site_panel.take().is_some() {
            self.site_geom = None;
            self.list_dirty = true;
            self.mark_chrome();
        }
    }

    /// What the page in front asked for.
    fn asked_here(&self) -> Vec<PermissionKind> {
        self.site_panel
            .as_ref()
            .and_then(|p| self.asked.get(&p.tab))
            .cloned()
            .unwrap_or_default()
    }

    /// The lock or a permission's own mark at `(x, y)` in the address field: the panel opens from any
    /// of them.
    pub(super) fn site_door(&self, x: f32, y: f32) -> Option<Door> {
        if self.scene.site_chip.is_some_and(|r| r.contains(x, y)) {
            return Some(Door::Lock);
        }
        self.scene.permit_chips.iter().position(|r| r.contains(x, y)).map(Door::Permit)
    }

    /// The toolbar's own button for it, or the "»" that has it.
    fn site_button(&self) -> Option<RectF> {
        let part = BarPart::One(BarButton::SiteSettings);
        let button = self.layout.bar_buttons.iter().find(|(there, _)| *there == part).map(|(_, rect)| *rect);
        self.layout.hangs(Hit::Bar(part), button)
    }

    /// Whether `(x, y)` is on what the open panel was opened by: a click there closes it.
    pub(super) fn on_site_door(&self, x: f32, y: f32) -> bool {
        self.site_panel.as_ref().is_some_and(|panel| match panel.door {
            Door::Button => self.site_button().is_some_and(|r| r.contains(x, y)),
            door => self.site_door(x, y) == Some(door),
        })
    }

    /// Where the panel hangs from: what opened it, or where that was last seen.
    fn site_from(&mut self) -> RectF {
        let field = self.layout.address;
        let first = super::reader_ui::segment(field);
        let button = self.site_button();
        let Some(panel) = self.site_panel.as_mut() else {
            return first;
        };
        panel.from = panel.door.place(self.scene.site_chip, &self.scene.permit_chips, button, field).or(panel.from);
        panel.from.unwrap_or(first)
    }

    /// A press while the panel is open. True when it was on the panel (or closed it).
    pub(super) fn site_press(&mut self, window: &mut MakoAppWindow, x: f32, y: f32) -> bool {
        let Some(geom) = self.site_geom.clone() else {
            return false;
        };
        if !geom.contains(x, y) {
            // A click anywhere else closes it, as a popover; one on what opened it does no more.
            let same = self.on_site_door(x, y);
            self.close_site_panel();
            if same {
                self.focus_page(window);
            }
            return same;
        }
        let scroll = self.site_panel.as_ref().map_or(0.0, |p| p.scroll);
        if let Some(part) = geom.part_at(x, y, scroll) {
            // The keyboard goes on from what was clicked, with no ring round it.
            if let Some(panel) = self.site_panel.as_mut() {
                panel.focus = None;
            }
            self.activate_site(window, part);
        }
        true
    }

    /// Does what `part` of the panel is for.
    fn activate_site(&mut self, window: &mut MakoAppWindow, part: Part) {
        let Some(panel) = self.site_panel.as_ref() else {
            return;
        };
        let (url, tab) = (panel.url.clone(), panel.tab);
        match part {
            Part::Choice(kind) => self.open_choices(kind),
            Part::Device(kind) => self.open_devices(kind),
            Part::Reload => {
                self.close_site_panel();
                self.focus_page(window);
                self.web.reload(tab);
            }
            Part::Reader | Part::Block | Part::Notices => {
                let still = self.reduced_motion();
                let Some(panel) = self.site_panel.as_mut() else {
                    return;
                };
                let Some(now) = panel.switch(part) else {
                    return;
                };
                panel.turn(part, !now);
                panel.flip.set_reduced_motion(still);
                panel.flip.begin(part, now);
                match part {
                    Part::Reader => self.prefs.settings.read_site(&url, !now),
                    Part::Notices => {
                        panel.closed = None;
                        self.prefs.settings.edit_site(&url, |site| site.keep_notices = now);
                    }
                    // The page loads again without them, or with them.
                    _ => self.toggle_trackers_here(window),
                }
                if part != Part::Block {
                    self.settings_changed(window);
                }
            }
            Part::ShowAll => {
                if let Some(panel) = self.site_panel.as_mut() {
                    panel.expanded = !panel.expanded;
                }
            }
            Part::Clear => self.web.clear_site_data(tab, &url),
            Part::Reset => {
                self.prefs.settings.edit_site(&url, |site| {
                    for kind in PermissionKind::ALL {
                        site.set_permission(kind, None);
                    }
                    // And the apps it was let open without asking.
                    site.apps.clear();
                });
                self.settings_changed(window);
                self.site_waits(&self.asked_here());
            }
            Part::AllSettings => {
                let site = self.site_panel.as_ref().and_then(|p| place_key(&p.url));
                self.close_site_panel();
                if let Some(layer) = self.top_layer.as_mut() {
                    layer.send_off();
                }
                self.open_settings_at(window, Some(site.map_or(Place::of(Pane::Websites), Place::Site)));
            }
        }
        self.list_dirty = true;
        self.mark_chrome();
    }

    /// The choices there are for `kind`, under the one the site has.
    fn open_choices(&mut self, kind: PermissionKind) {
        let Some((geom, panel)) = self.site_geom.as_ref().zip(self.site_panel.as_ref()) else {
            return;
        };
        let Some(at) = geom.choices_at(Part::Choice(kind), panel.scroll, self.scale) else {
            return;
        };
        let now = self.settings().permission_for(&panel.url, kind);
        let t = sonari_strings_in(self.lang);
        let mut menu = menus::Builder::default();
        for choice in CHOICES {
            menu.item_with(site_panel::choice_label(t, choice), GlassMenuIcon::None, None, Action::SitePermission(kind, choice), choice == now, true);
        }
        self.pending_menu = Some(menu.pending(at, AnchorPlacement::BelowRight));
    }

    /// The microphones or the cameras there are, under the one the pages get.
    fn open_devices(&mut self, kind: PermissionKind) {
        let Some((geom, panel)) = self.site_geom.as_ref().zip(self.site_panel.as_ref()) else {
            return;
        };
        let Some(at) = geom.choices_at(Part::Device(kind), panel.scroll, self.scale) else {
            return;
        };
        let t = sonari_strings_in(self.lang);
        let there = self.about.devices.as_ref();
        let (names, now) = devices::choices(kind, there, self.settings(), t);
        let mut menu = menus::Builder::default();
        for (n, name) in names.iter().enumerate() {
            menu.item_with(name, GlassMenuIcon::None, None, Action::Device(kind, n), n == now, true);
            if n == 0 {
                menu.separator();
            }
        }
        if names.len() == 1 && there.is_some() {
            menu.section(t.device_none);
        }
        self.pending_menu = Some(menu.pending(at, AnchorPlacement::BelowRight));
        // One plugged in meanwhile is there the next time.
        self.web.look_for_devices();
    }

    /// Every page gets device `index` of those there are from now on.
    pub(super) fn take_device(&mut self, window: &mut MakoAppWindow, kind: PermissionKind, index: usize) {
        let Some(name) = devices::picked(kind, self.about.devices.as_ref(), self.settings(), index) else {
            return;
        };
        self.prefs.settings.set_device(kind, name);
        self.settings_changed(window);
        self.site_waits(&[kind]);
        self.list_dirty = true;
        self.mark_chrome();
    }

    /// What was chosen of `kinds` is another now: a page that asked for one of them goes on with what
    /// it was given, until it loads again.
    fn site_waits(&mut self, kinds: &[PermissionKind]) {
        let asked = self.asked_here();
        if let Some(panel) = self.site_panel.as_mut() {
            panel.stale |= kinds.iter().any(|kind| asked.contains(kind));
        }
    }

    /// The microphones and the cameras of this PC were looked for.
    pub(super) fn devices_found(&mut self, there: devices::Devices) {
        if self.about.devices.as_ref() == Some(&there) {
            return;
        }
        if self.front.has_menu() {
            self.devices_late = Some(there);
            return;
        }
        self.about.devices = Some(there);
        self.list_dirty |= self.site_panel.is_some();
        self.damage.mark(Damage::Full);
    }

    /// The site of the panel may do `value` of `kind` from now on.
    pub(super) fn permit_site(&mut self, window: &mut MakoAppWindow, kind: PermissionKind, value: Permission) {
        let Some(url) = self.site_panel.as_ref().map(|p| p.url.clone()) else {
            return;
        };
        let default = self.prefs.settings.default_permission(kind);
        let own = (value != default).then_some(value);
        let before = self.prefs.settings.permission_for(&url, kind);
        self.prefs.settings.edit_site(&url, |site| site.set_permission(kind, own));
        self.settings_changed(window);
        if before != value {
            // What was answered this time gives way to it, in the marks by the address too.
            let tab = self.site_panel.as_ref().map(|p| p.tab);
            if let Some(told) = tab.and_then(|tab| self.told.get_mut(&tab)) {
                told.retain(|(k, _)| *k != kind);
            }
            if let Some(given) = tab.and_then(|tab| self.given.get_mut(&tab)) {
                given.retain(|(_, k, _)| *k != kind);
            }
            self.site_waits(&[kind]);
        }
        self.list_dirty = true;
        self.mark_chrome();
    }

    /// A key while the panel is open. True when it was its.
    pub(super) fn site_key(&mut self, window: &mut MakoAppWindow, key: u16, mods: WinModifiers) -> bool {
        let Some((geom, panel)) = self.site_geom.as_ref().zip(self.site_panel.as_mut()) else {
            return false;
        };
        match command_for(key, mods) {
            Some(Command::ZoomIn | Command::ZoomOut | Command::ActualSize) => return false,
            Some(_) => {
                self.close_site_panel();
                return false;
            }
            None => {}
        }
        // It goes on from where the mouse is.
        let from = panel.focus.or(panel.hover);
        let to = match key {
            vk::TAB => geom.beside(from, if mods.shift { -1 } else { 1 }),
            vk::DOWN => geom.beside(from, 1),
            vk::UP => geom.beside(from, -1),
            vk::HOME => geom.beside(None, 1),
            vk::END => geom.beside(None, -1),
            vk::ESCAPE => {
                self.close_site_panel();
                self.focus_page(window);
                return true;
            }
            vk::ENTER | vk::SPACE => {
                if let Some(part) = from {
                    self.activate_site(window, part);
                }
                return true;
            }
            _ => None,
        };
        if let Some(to) = to {
            panel.focus = Some(to);
            panel.hover = None;
            let shown = geom.reveal(to, panel.scroll);
            self.list_dirty = true;
            self.glide_to(Scrolls::Site, shown);
        }
        true
    }

    /// Scrolls the panel under `(x, y)` by `by`. True when it was its.
    pub(super) fn site_wheel(&mut self, x: f32, y: f32, by: f32) -> bool {
        if self.site_panel.is_none() || self.site_geom.as_ref().is_none_or(|geom| !geom.contains(x, y)) {
            return false;
        }
        self.glide_by(Scrolls::Site, by);
        true
    }

    pub(super) fn site_hover(&mut self, x: f32, y: f32) {
        let scroll = self.site_panel.as_ref().map_or(0.0, |p| p.scroll);
        let part = self.site_geom.as_ref().and_then(|g| g.part_at(x, y, scroll));
        if let Some(panel) = self.site_panel.as_mut() {
            let part = self.pointer_rest.choose(part, panel.hover);
            self.list_dirty |= std::mem::replace(&mut panel.hover, part) != part;
        }
    }

    /// The site's cookies were counted, or cleared (then its page loads again without them).
    pub(super) fn site_counted(&mut self, id: u64, count: usize) {
        if let Some(panel) = self.site_panel.as_mut().filter(|p| p.tab == id) {
            panel.cookies = Some(count);
            self.list_dirty = true;
            self.mark_chrome();
        }
    }

    /// What became of the notice about cookies of page `id`.
    pub(super) fn notice_closed(&mut self, id: u64, closed: Closed) {
        if let Some(panel) = self.site_panel.as_mut().filter(|p| p.tab == id && p.notices == Some(true)) {
            panel.closed = Some(closed);
            self.list_dirty = true;
            self.mark_chrome();
        }
    }

    pub(super) fn site_cleared(&mut self, id: u64) {
        let said = sonari_strings_in(self.lang).site_cleared;
        if let Some(panel) = self.site_panel.as_mut().filter(|p| p.tab == id) {
            panel.said = Some(said);
            panel.cookies = Some(0);
        }
        self.web.reload(id);
        self.list_dirty = true;
        self.mark_chrome();
    }

    /// Draws the panel in the layer over the page. False when it is not open.
    pub(super) fn show_site_panel(&mut self) -> bool {
        let front = self.tabs.active_id();
        let open = self.surface() == Surface::Web && self.site_panel.as_ref().is_some_and(|p| Some(p.tab) == front);
        if !open {
            self.site_panel = None;
            self.site_geom = None;
            return false;
        }
        let t = sonari_strings_in(self.lang);
        let asked = self.asked_here();
        let palette = self.tokens_on(self.top_layer.as_ref());
        let (s, room) = (self.scale, (self.layout.width, self.height as f32));
        let from = self.site_from();
        let Some(panel) = self.site_panel.as_mut() else {
            return false;
        };
        panel.devices.clone_from(&self.about.devices);
        let settings = &self.prefs.settings;
        let geom = site_panel::geometry(&mut self.scene.text, t, panel, settings, &asked, from, room, s);
        // The window may have grown, or the panel become shorter.
        panel.scroll = panel.scroll.clamp(0.0, geom.most_scroll);
        let (w, h) = (geom.layer.width as usize, geom.layer.height as usize);
        self.list_pixels.clear();
        self.list_pixels.resize(w * h, 0);
        {
            let mut canvas = Canvas::new(&mut self.list_pixels, w, h);
            let mut pens = Pens { text: &mut self.scene.text, symbols: &mut self.scene.symbols, palette: &palette, glass: self.appearance.glass };
            site_panel::draw(&mut canvas, &mut pens, t, panel, &geom, settings, &asked, s);
            let icon = RectF::new(geom.icon.x, geom.icon.y - panel.scroll, geom.icon.width, geom.icon.height);
            self.scene.draw_site_icon(&mut canvas.with_clip(site_panel::inside(&geom, s)), icon, &panel.url, &panel.site, &self.site_icons, &palette);
        }
        if let Some(layer) = self.top_layer.as_mut() {
            let glass = super::glass::panel_glass(
                RectF::new(geom.layer.x + geom.panel.x, geom.layer.y + geom.panel.y, geom.panel.width, geom.panel.height),
                geom.layer,
                mac_popover::RADIUS * self.scale,
            );
            let _ = layer.show_balloon(Hung::Site, from, super::glass_layer::Place::of(geom.layer), &self.list_pixels, glass);
        }
        self.list = None;
        self.popover_panel = Some(geom.layer);
        self.site_geom = Some(geom);
        self.damage.mark(Damage::Clean);
        true
    }
}
