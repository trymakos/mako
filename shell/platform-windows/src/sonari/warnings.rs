//! What the page that stands for one that did not come does (see `errors.rs`): what the engine says of
//! it, its buttons, and the keyboard on it.

use shell_core::sonari::{START_URL, is_secure};

use super::errors::{Failed, PageError, Press, Stands};
use super::*;

impl SonariApp {
    /// The engine's page in tab `id` said `what` it is.
    pub(super) fn failure_told(&mut self, id: u64, what: Stands) {
        let Some(failed) = self.errors.get(&id).cloned() else {
            return;
        };
        let why = match what {
            Stands::Its => return self.set_failed(id, None),
            Stands::Warning(why) => why,
            // The engine said why itself.
            Stands::Failure if failed.told => return,
            Stands::Failure => PageError::Other,
        };
        if let Stands::Warning(why) = what {
            if matches!(why, PageError::Certificate { .. }) {
                self.shared.doubted.borrow_mut().insert(failed.what.clone());
            }
            self.name_warned(id, failed.what.clone());
            self.mark_chrome();
        }
        if failed.why != Some(why) || !failed.told {
            self.set_failed(id, Some(Failed { why: Some(why), told: true, ..failed }));
        }
    }

    /// A tab with a warning is called as its site, and not as the engine calls its own page. So it is
    /// in the history.
    fn name_warned(&mut self, id: u64, site: String) {
        let apart = self.private || self.is_app();
        let Some(tab) = self.tabs.get_mut(id) else {
            return;
        };
        if !apart {
            self.library.retitle(&tab.url, &site);
            self.library_dirty = true;
        }
        tab.title = site;
    }

    /// What tab `id`, whose page says it is called `title`, is called.
    pub(super) fn title_said(&self, id: u64, title: String) -> String {
        self.errors.get(&id).filter(|failed| failed.why.is_some_and(PageError::is_warning)).map_or(title, |failed| failed.what.clone())
    }

    /// Whether the site at `url` did not prove to be who it says.
    pub(super) fn is_doubted(&self, url: &str) -> bool {
        let doubted = self.shared.doubted.borrow();
        !doubted.is_empty() && is_secure(url) && site_key(url).is_some_and(|site| doubted.contains(&site))
    }

    /// A button of the page in front was pressed.
    pub(super) fn failure_pressed(&mut self, window: &mut MakoAppWindow, press: Press) {
        let Some(id) = self.tabs.active_id() else {
            return;
        };
        match press {
            Press::Retry => self.reload_tab(id),
            Press::Leave => self.leave_warning(window, id),
            Press::GoOn => self.web.go_on(id),
            Press::Details => {
                let still = self.reduced_motion();
                if let Some(failed) = self.errors.get_mut(&id) {
                    failed.unfold(still);
                }
                self.damage.mark(Damage::Full);
            }
        }
    }

    /// Back to the page before. With none, the tab that a page opened closes, and any other goes to
    /// the Start Page.
    fn leave_warning(&mut self, window: &mut MakoAppWindow, id: u64) {
        let Some(tab) = self.tabs.get(id) else {
            return;
        };
        if tab.can_back {
            return self.run(window, Command::Back);
        }
        let opened = tab.opener().is_some_and(|by| self.tabs.get(by).is_some());
        if opened || self.is_app() {
            return self.close_tab(window, id);
        }
        self.navigate(window, id, START_URL);
    }

    /// A key on the page in front. Whether it was its.
    pub(super) fn failure_key(&mut self, window: &mut MakoAppWindow, key: u16, mods: WinModifiers) -> bool {
        if self.surface() != Surface::Error || mods.ctrl || mods.alt {
            return false;
        }
        let Some(failed) = self.tabs.active_id().and_then(|id| self.errors.get_mut(&id)) else {
            return false;
        };
        match key {
            vk::ENTER | vk::SPACE => {
                let Some(press) = failed.chosen() else {
                    return false;
                };
                self.failure_pressed(window, press);
            }
            vk::TAB => failed.turn(mods.shift),
            vk::RIGHT | vk::DOWN => failed.turn(false),
            vk::LEFT | vk::UP => failed.turn(true),
            _ => return false,
        }
        self.damage.mark(Damage::Redraw);
        true
    }

    /// Whether the details of the page in front are on their way.
    pub(super) fn failure_moving(&self) -> bool {
        self.front_error().is_some_and(Failed::moving)
    }

    pub(super) fn step_failure(&mut self, dt: f32) {
        if !self.failure_moving() {
            return;
        }
        if let Some(failed) = self.tabs.active_id().and_then(|id| self.errors.get_mut(&id)) {
            failed.step(dt);
            // Put away, they are laid out no more.
            self.damage.mark(if failed.moving() { Damage::Redraw } else { Damage::Full });
        }
    }

    /// The keyboard goes to Sonari's page as it comes over the engine's, and back with the next one.
    /// `before`: what was in front.
    pub(super) fn keyboard_after(&mut self, window: &mut MakoAppWindow, before: Surface) {
        let now = self.surface();
        let turned = before != now && matches!((before, now), (Surface::Web, Surface::Error) | (Surface::Error, Surface::Web));
        if turned && !self.field_focused && self.find.is_none() && window.has_the_keys() {
            self.focus_page(window);
        }
    }
}
