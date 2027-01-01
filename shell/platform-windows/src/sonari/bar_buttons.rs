//! The buttons Safari's toolbar may have and does not come with: what each looks like, what it is
//! called and what it does. The user puts them there, from the toolbar's own menu or in Settings.

use mako_ui::canvas::Canvas;
use mako_ui::geom::RectF;
use mako_ui::text::FontFace;
use serde_json::json;
use shell_core::SonariStrings;
use shell_core::sonari::bar_buttons::BarButton;
use shell_core::sonari::toolbar::BarItem;
use shell_core::sonari::{START_URL, is_own_page};
use shell_ui::{GlassMenuIcon, WebIcon};

use super::bar_place::hits_of;
use super::customize_sheet::title_of;
use super::menus::{Action, Builder};
use super::prefs::{Key, Row, group, info, leads, toggle};
use super::prefs_lists::{Facts, Page};
use super::prefs_places::Place;
use super::layout::Hit;
use super::scene::Scene;
use super::toolbar_marks::Icon;
use super::{Command, SonariApp, marks};
use crate::app_window::MakoAppWindow;

/// How much larger a mark of a menu is in the toolbar: its strokes are then as thick as the others'.
const LARGER: f32 = 1.38;
/// The same for Reload, whose mark is the field's.
const RELOAD_LARGER: f32 = 1.42;

/// One of them as it stands in the toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum BarPart {
    One(BarButton),
    Smaller,
    Larger,
}

/// Every part of `buttons`, one after another.
pub(super) fn parts_of(buttons: &[BarButton]) -> impl Iterator<Item = BarPart> + '_ {
    buttons.iter().flat_map(|button| match button {
        BarButton::Zoom => &[BarPart::Smaller, BarPart::Larger][..],
        BarButton::StartPage => &[BarPart::One(BarButton::StartPage)],
        BarButton::History => &[BarPart::One(BarButton::History)],
        BarButton::FavoritesBar => &[BarPart::One(BarButton::FavoritesBar)],
        BarButton::AutoFill => &[BarPart::One(BarButton::AutoFill)],
        BarButton::SiteSettings => &[BarPart::One(BarButton::SiteSettings)],
        BarButton::CopyLink => &[BarPart::One(BarButton::CopyLink)],
        BarButton::Mail => &[BarPart::One(BarButton::Mail)],
        BarButton::Reload => &[BarPart::One(BarButton::Reload)],
        BarButton::Print => &[BarPart::One(BarButton::Print)],
        BarButton::Inspector => &[BarPart::One(BarButton::Inspector)],
    }.iter().copied())
}

pub(super) fn name_of(button: BarButton, t: &SonariStrings) -> &'static str {
    match button {
        BarButton::StartPage => t.page_start,
        BarButton::History => t.history_title,
        BarButton::FavoritesBar => t.fav_top,
        BarButton::AutoFill => t.bar_autofill,
        BarButton::Zoom => t.bar_zoom,
        BarButton::SiteSettings => t.bar_site,
        BarButton::CopyLink => t.menu_copy_link,
        BarButton::Mail => t.bar_mail,
        BarButton::Reload => t.menu_reload,
        BarButton::Print => t.bar_print,
        BarButton::Inspector => t.inspector_name,
    }
}

fn sign_of(button: BarButton) -> WebIcon {
    match button {
        BarButton::StartPage => WebIcon::Grid,
        BarButton::History => WebIcon::Clock,
        BarButton::FavoritesBar => WebIcon::Star,
        BarButton::AutoFill => WebIcon::Pencil,
        BarButton::Zoom => WebIcon::Letters,
        BarButton::SiteSettings => WebIcon::Gear,
        BarButton::CopyLink => WebIcon::Link,
        BarButton::Mail => WebIcon::Mail,
        BarButton::Reload => WebIcon::Reload,
        BarButton::Print => WebIcon::Print,
        BarButton::Inspector => WebIcon::Code,
    }
}

/// Whether it does something for the page in front, and so nothing where there is none.
pub(super) fn needs_page(part: BarPart) -> bool {
    !matches!(part, BarPart::One(BarButton::StartPage | BarButton::History | BarButton::FavoritesBar))
}

impl Scene {
    /// `loading` and `turned` are Reload's: whether a page is loading, and how far its arrow has gone round.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_bar_sign(&mut self, canvas: &mut Canvas<'_>, part: BarPart, rect: RectF, ink: u32, (loading, turned): (bool, f32), s: f32) {
        let letter = |size: f32| ((size * s).round(), "A");
        let (size, letter) = match part {
            BarPart::One(BarButton::AutoFill) => return self.marks.draw(canvas, Icon::Fill, rect.x, rect.y, ink, s),
            BarPart::One(BarButton::StartPage) => return self.marks.draw(canvas, Icon::Tiles, rect.x, rect.y, ink, s),
            BarPart::One(BarButton::History) => return self.marks.draw(canvas, Icon::Clock, rect.x, rect.y, ink, s),
            BarPart::One(BarButton::Mail) => return self.marks.draw(canvas, Icon::Mail, rect.x, rect.y, ink, s),
            BarPart::One(BarButton::Inspector) => return self.marks.draw(canvas, Icon::About, rect.x, rect.y, ink, s),
            BarPart::One(BarButton::FavoritesBar) => return marks::star(canvas, rect.center_x(), rect.center_y() + 0.45 * s, 9.42 * s, 1.33 * s, 0.0, ink, |_, _| 0.0),
            // While a page loads it is what stops it.
            BarPart::One(BarButton::Reload) if loading => return marks::stop(canvas, rect.center_x(), rect.center_y(), s * RELOAD_LARGER, ink),
            BarPart::One(BarButton::Reload) => return marks::reload(canvas, rect.center_x(), rect.center_y() + 0.6 * s, s * RELOAD_LARGER, turned, ink),
            BarPart::One(button) => {
                let larger = match button {
                    BarButton::Print => LARGER * 1.18,
                    BarButton::SiteSettings => LARGER * 1.04,
                    _ => LARGER,
                };
                return self.bar_marks.draw(canvas, sign_of(button), (rect.center_x(), rect.center_y()), ink, s * larger);
            }
            BarPart::Smaller => letter(12.5),
            BarPart::Larger => letter(18.0),
        };
        self.text.draw_text_centered(canvas, letter, rect, FontFace::Regular, size, ink);
    }
}

/// What the toolbar may have: the settings' page of it.
pub(super) fn page(facts: &Facts<'_>) -> Page {
    let (t, set) = (facts.t, facts.set);
    // Safari's inspector is offered only with the features for web developers on.
    let rows = BarButton::ALL.into_iter().filter(|button| *button != BarButton::Inspector || set.show_develop);
    let rows = rows.map(|button| toggle(Key::Bar(button), name_of(button, t), set.toolbar_has(BarItem::Button(button)))).collect();
    Page { title: t.form_toolbar.to_string(), about: t.bar_about.to_string(), groups: vec![group("", rows)], ..Page::default() }
}

/// The row that leads there.
pub(super) fn row(t: &SonariStrings) -> Row {
    leads(info(t.bar_more, ""), Place::Toolbar, t.keys_customize.to_string())
}

pub(super) fn found<'a>(facts: &'a Facts<'_>) -> impl Iterator<Item = (Place, String, String)> + 'a {
    let here = |button: &BarButton| *button != BarButton::Inspector || facts.set.show_develop;
    BarButton::ALL.into_iter().filter(here).map(|button| (Place::Toolbar, name_of(button, facts.t).to_string(), facts.t.form_toolbar.to_string()))
}

/// What stands before an item in a menu.
fn menu_sign(item: BarItem) -> GlassMenuIcon {
    let sign = match item {
        BarItem::Sidebar => WebIcon::SideBar,
        BarItem::Groups => WebIcon::Layers,
        BarItem::Privacy => WebIcon::Shield,
        BarItem::Favorites => WebIcon::Star,
        BarItem::Share => WebIcon::Share,
        BarItem::NewTab => WebIcon::NewTab,
        BarItem::Overview => WebIcon::Overview,
        BarItem::Extensions | BarItem::Extension(_) => WebIcon::Puzzle,
        BarItem::Button(button) => sign_of(button),
        _ => return GlassMenuIcon::None,
    };
    sign.into()
}

/// The row that opens the settings of the toolbar's buttons.
pub(super) fn customize_row(b: &mut Builder, t: &SonariStrings) {
    b.item(t.bar_customize, WebIcon::Wrench, None, Action::CustomizeBar);
}

impl SonariApp {
    /// The toolbar's own menu, as Safari's.
    pub(super) fn bar_menu(&self) -> Builder {
        let mut b = Builder::default();
        customize_row(&mut b, self.strings());
        b
    }

    /// The rows of those with no room, for the menu under the "»".
    pub(super) fn bar_rest(&self, menu: &mut Builder) {
        let (t, off, history) = (self.strings(), self.bar_off(), self.can_step());
        let real = self.has_real_page();
        let on = |hit: Hit| match hit {
            Hit::Back => history.0,
            Hit::Forward => history.1,
            Hit::Share => real && !self.overview,
            Hit::Sidebar => !self.overview,
            hit => !off.contains(&hit),
        };
        let hidden = &self.layout.placed.hidden;
        let mut parted = false;
        let mut any = false;
        for &item in self.toolbar_now().items() {
            if item.repeats() {
                // As between their capsules.
                parted = any;
                continue;
            }
            let hits = hits_of(item);
            if !hits.iter().any(|hit| hidden.contains(hit)) {
                continue;
            }
            if std::mem::take(&mut parted) {
                menu.separator();
            }
            any = true;
            if let BarItem::Extension(id) = item {
                if let Some((name, act)) = self.extension_named(id) {
                    menu.item(&name, menu_sign(item), None, Action::Extension(act));
                }
                continue;
            }
            let name = title_of(item, t);
            if let [hit] = hits[..] {
                menu.item_with(name, menu_sign(item), None, Action::Press(hit), false, on(hit));
                continue;
            }
            menu.submenu(name, menu_sign(item), |menu| {
                for hit in hits {
                    let (name, sign): (_, GlassMenuIcon) = match hit {
                        Hit::Back => (t.ctx_back, WebIcon::Back.into()),
                        Hit::Forward => (t.ctx_forward, WebIcon::Forward.into()),
                        Hit::Bar(BarPart::Smaller) => (t.do_zoom_out, GlassMenuIcon::None),
                        _ => (t.do_zoom_in, GlassMenuIcon::None),
                    };
                    menu.item_with(name, sign, None, Action::Press(hit), false, on(hit));
                }
            });
        }
    }

    /// Whether the page in front is one of the web's, or of a file.
    pub(super) fn has_real_page(&self) -> bool {
        self.tabs.active().is_some_and(|tab| !is_own_page(&tab.url))
    }

    /// What the tooltip of one says.
    pub(super) fn bar_tip(&self, part: BarPart) -> &'static str {
        let t = self.strings();
        match part {
            BarPart::Smaller => t.do_zoom_out,
            BarPart::Larger => t.do_zoom_in,
            BarPart::One(BarButton::Reload) if self.tabs.active().is_some_and(|tab| tab.loading) => t.tip_stop,
            BarPart::One(BarButton::Reload) => t.tip_reload,
            BarPart::One(BarButton::FavoritesBar) if self.settings().favorites_bar => t.menu_hide_favorites_bar,
            BarPart::One(BarButton::FavoritesBar) => t.menu_show_favorites_bar,
            BarPart::One(button) => name_of(button, t),
        }
    }

    pub(super) fn press_bar_button(&mut self, window: &mut MakoAppWindow, part: BarPart) {
        if needs_page(part) && !self.has_real_page() {
            return;
        }
        let button = match part {
            BarPart::Smaller => return self.run(window, Command::ZoomOut),
            BarPart::Larger => return self.run(window, Command::ZoomIn),
            BarPart::One(button) => button,
        };
        match button {
            BarButton::StartPage => {
                if let Some(id) = self.tabs.active_id() {
                    self.navigate(window, id, START_URL);
                }
            }
            BarButton::History => self.run(window, Command::OpenHistory),
            BarButton::FavoritesBar => self.run(window, Command::ToggleFavoritesBar),
            BarButton::AutoFill => self.fill_form(window),
            BarButton::Zoom => {}
            BarButton::SiteSettings => self.toggle_site_panel(window, super::site_panel::Door::Button),
            BarButton::CopyLink => {
                self.copy_link(0);
                self.say(self.strings().bar_copied);
            }
            BarButton::Mail => self.email_link(),
            BarButton::Print => self.run(window, Command::Print),
            BarButton::Reload => self.click_bar(window, Hit::Reload),
            BarButton::Inspector => self.run(window, Command::WebInspector),
        }
    }

    /// Has the page go to the field to be filled in, whose list then opens.
    fn fill_form(&mut self, window: &mut MakoAppWindow) {
        let Some(id) = self.tabs.active_id() else {
            return;
        };
        self.focus_page(window);
        self.web.post_json(id, &json!({"sonari": "af", "k": "ask"}).to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_button_has_a_name_and_a_sign_of_its_own() {
        for lang in shell_core::Language::ALL {
            let t = shell_core::sonari_strings_in(lang);
            let names: std::collections::HashSet<_> = BarButton::ALL.map(|b| name_of(b, t)).into();
            assert_eq!(names.len(), BarButton::ALL.len(), "{lang:?}");
        }
        let signs: std::collections::HashSet<_> = BarButton::ALL.map(sign_of).into();
        assert_eq!(signs.len(), BarButton::ALL.len());
    }

    #[test]
    fn what_is_for_no_page_is_always_there() {
        let free: Vec<_> = parts_of(&BarButton::ALL).filter(|part| !needs_page(*part)).collect();
        assert_eq!(free, [BarButton::StartPage, BarButton::History, BarButton::FavoritesBar].map(BarPart::One));
    }
}
