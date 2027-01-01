//! The menus of a widget, of the page and of what is chosen from a list.

use super::super::Part;
use super::*;
use crate::sonari::favorites::sort_menu;
use crate::sonari::pages::PageHit;
use rows::most_name;
use shell_core::sonari::start::shows::MOST;

/// The units of what `kind` measures, or the moneys, each doing what `does` says of it.
pub(super) fn signs(b: &mut Builder, kind: &WidgetKind, first: bool, does: impl Fn(Command) -> Action) {
    let icon = shell_ui::GlassMenuIcon::None;
    match kind {
        WidgetKind::Convert { from, to, .. } => {
            let now = if first { from } else { to };
            for unit in units_of(unit_of(from).map(|unit| unit.measure).unwrap_or_default()) {
                b.item_with(unit.sign, icon, None, does(Command::Told(first, unit.sign)), unit.sign == now, true);
            }
        }
        WidgetKind::Currency { from, to, .. } => {
            let now = if first { from } else { to };
            for (sign, name) in CURRENCIES {
                b.item_with(&format!("{sign}\u{2003}{name}"), icon, None, does(Command::Told(first, sign)), sign == now, true);
            }
        }
        _ => {}
    }
}

impl SonariApp {
    /// The menu of a control that has one, under it.
    pub(in crate::sonari::widgets) fn choice_menu(&mut self, field: Field, under: RectF) {
        let t = self.strings();
        let icon = shell_ui::GlassMenuIcon::None;
        let Some(editing) = &self.editing else {
            return;
        };
        let mut b = Builder::default();
        let mut choice = |label: &str, command: Command, on: bool| {
            b.item_with(label, icon, None, Action::Widgets(command), on, true);
        };
        match field {
            Field::Background => {
                let at = rows::background_at(editing.edit.page());
                for (n, label) in backgrounds(t).into_iter().enumerate() {
                    choice(label, Command::Pick(field, n), n == at);
                }
            }
            Field::Material(whose) => {
                let page = editing.edit.page();
                let mut worn = match whose {
                    Whose::Page => vec![page.look.material()],
                    Whose::Widgets => page.widgets.iter().filter(|w| editing.edit.selected.contains(&w.id)).map(|w| w.look.over(page.look).material()).collect(),
                };
                worn.dedup();
                for (n, material) in Material::ALL.into_iter().enumerate() {
                    choice(rows::material_name(t, material), Command::Pick(field, n), worn == [material]);
                }
            }
            Field::WindowButtons | Field::Downloads => {
                let set = &self.prefs.settings;
                let (names, at) = if field == Field::Downloads { prefs::download_places(set, t) } else { prefs::window_buttons(set, t) };
                for (n, name) in names.iter().enumerate() {
                    choice(name, Command::Pick(field, n), n == at);
                }
            }
            Field::Every => {
                let now = editing.edit.chosen().and_then(|w| if let WidgetKind::Slides { every, .. } = w.kind { Some(every) } else { None });
                for (n, secs) in EVERY.into_iter().enumerate() {
                    choice(&every_name(t, secs), Command::Pick(field, n), Some(secs) == now);
                }
            }
            Field::Most => {
                let now = editing.edit.chosen().map(|w| w.shows.most);
                for (n, most) in std::iter::once(None).chain(MOST.map(Some)).enumerate() {
                    choice(&most_name(t, most), Command::Pick(field, n), now == Some(most));
                }
            }
            Field::Folder => {
                let now = editing.edit.chosen().and_then(|w| if let WidgetKind::Folder { folder } = w.kind { Some(folder) } else { None });
                let mut found = Vec::new();
                folders(&self.library.favorites, 0, &mut found);
                for (folder, deep) in &found {
                    let label = format!("{}{}", "\u{2003}".repeat(*deep), folder.label());
                    choice(&label, Command::Folder(folder.id), Some(folder.id) == now);
                }
                if found.is_empty() {
                    b.item_with(t.widget_nothing_yet, icon, None, Action::Widgets(Command::Folder(0)), false, false);
                }
            }
            Field::Measure => {
                let now = editing.edit.chosen().and_then(|w| if let WidgetKind::Convert { from, .. } = &w.kind { unit_of(from) } else { None });
                for (n, measure) in Measure::ALL.into_iter().enumerate() {
                    choice(measure_name(t, measure), Command::Pick(field, n), now.is_some_and(|unit| unit.measure == measure));
                }
            }
            Field::From | Field::To => {
                if let Some(widget) = editing.edit.chosen() {
                    signs(&mut b, &widget.kind, field == Field::From, Action::Widgets);
                }
            }
            _ => return,
        }
        self.menu_below(under, b);
    }

    /// The units or the moneys that converter `id` may tell the amount in, under the button of `part`,
    /// the page being arranged or not.
    pub(in crate::sonari::widgets) fn told_menu(&mut self, id: WidgetId, part: Part) {
        let Some(kind) = self.board().and_then(|b| b.widget(id)).map(|w| w.kind.clone()) else {
            return;
        };
        let spot = self.surfaces.start.as_ref().and_then(|(_, geom)| geom.spots.iter().find(|spot| spot.hit == PageHit::Widget(id, part)));
        if let Some(rect) = spot.map(|spot| spot.rect) {
            let mut b = Builder::default();
            signs(&mut b, &kind, part == Part::Previous, |told| Action::Widgets(Command::On(id, Box::new(told))));
            self.menu_below(rect, b);
        }
    }

    /// A page of the menus: what can be done with widget `id`.
    pub(in crate::sonari) fn widget_menu(&self, id: WidgetId) -> Option<Builder> {
        if self.private {
            return None;
        }
        let t = self.strings();
        let pages = self.start_pages();
        let kind = self.widget_kind(id)?;
        let users = self.board().and_then(|b| b.widget(id));
        let (locked, title) = (users.is_some_and(|w| w.locked), users.is_none_or(|w| w.title));
        let now = self.shown_size(id);
        let with = |command: Command| Action::Widgets(Command::With(id, Box::new(command)));
        let icon = shell_ui::GlassMenuIcon::None;
        let mut b = Builder::default();
        b.item(t.arrange_edit, WebIcon::Sliders, None, Action::Widgets(Command::Edit(id)));
        match kind {
            Kind::Photo => {
                b.item(t.option_choose_photo, icon, None, with(Command::ChoosePhoto));
            }
            Kind::Slides => {
                b.item(t.option_choose_pictures, icon, None, with(Command::ChoosePictures));
            }
            Kind::Favorites | Kind::Folder => {
                let folder = match users.map(|w| &w.kind) {
                    Some(&WidgetKind::Folder { folder }) => folder,
                    _ => self.start_folder(),
                };
                let count = self.library.favorites_in(folder).map_or(0, <[_]>::len);
                if kind == Kind::Favorites || folder != 0 {
                    sort_menu(&mut b, t, folder, count > 1);
                }
            }
            Kind::Todos => {
                let done = users.is_some_and(|w| matches!(&w.kind, WidgetKind::Todos { items } if items.iter().any(|todo| todo.done)));
                b.item_with(t.option_clear_done, icon, None, with(Command::ClearDone), false, done);
            }
            _ => {}
        }
        b.separator();
        for (size, name) in Size::ALL.into_iter().zip([t.widget_size_small, t.widget_size_medium, t.widget_size_large, t.widget_size_extra]) {
            b.item_with(name, icon, None, with(Command::Size(size)), now == Some(size), !locked);
        }
        b.separator();
        if kind.has_title() {
            b.item_with(t.look_title, icon, None, with(Command::Title(!title)), title, true);
        }
        b.item(if locked { t.arrange_unlock } else { t.arrange_lock }, if locked { WebIcon::Unlock } else { WebIcon::Lock }, None, with(Command::Lock(!locked)));
        if !kind.only_once() {
            b.item(t.arrange_duplicate, WebIcon::Duplicate, None, with(Command::Duplicate));
        }
        if pages.pages.len() > 1 {
            b.submenu(t.arrange_move_to, WebIcon::Open, |b| {
                for (n, page) in pages.pages.iter().enumerate() {
                    b.item_with(&page_name(t, page, n), icon, None, with(Command::MoveToPage(n)), n == pages.current, n != pages.current && page.takes(kind));
                }
            });
        }
        b.separator();
        b.item_with(t.arrange_remove, WebIcon::Trash, None, with(Command::Remove), false, !locked);
        Some(b)
    }

    /// The menu of the page itself, where no widget is.
    pub(in crate::sonari) fn board_menu(&self) -> Option<Builder> {
        if self.private {
            return None;
        }
        let t = self.strings();
        let does = |command: Command| Action::Widgets(command);
        let icon = shell_ui::GlassMenuIcon::None;
        let pages = self.start_pages();
        let mut b = Builder::default();
        b.item(t.arrange_add, WebIcon::NewTab, None, does(Command::Show(Tab::Widgets)));
        b.item(t.arrange_page_edit, WebIcon::Sliders, None, does(Command::Show(Tab::Page)));
        b.item_with(t.arrange_paste, WebIcon::Paste, None, does(Command::Paste), false, !self.copied_widgets.is_empty());
        b.item_with(t.arrange_undo, WebIcon::Undo, Some("Ctrl+Z"), does(Command::Undo), false, self.can_step_pages(true));
        b.separator();
        let at = pages.page().map_or(0, rows::background_at);
        b.submenu(t.page_background, WebIcon::Picture, |b| {
            for (n, label) in backgrounds(t).into_iter().enumerate() {
                b.item_with(label, icon, None, does(Command::Pick(Field::Background, n)), n == at, true);
            }
        });
        b.submenu(t.page_templates, WebIcon::Overview, |b| {
            for template in shell_core::sonari::start::templates::Template::ALL {
                b.item(rows::template_name(t, template), icon, None, does(Command::Template(template)));
            }
        });
        b.item(t.arrange_tidy, WebIcon::Grid, None, does(Command::Tidy));
        b.separator();
        let set = &self.prefs.settings;
        for (field, label, sign, (names, at)) in [
            (Field::WindowButtons, t.caption_buttons, WebIcon::Overview, prefs::window_buttons(set, t)),
            (Field::Downloads, t.page_downloads, WebIcon::Down, prefs::download_places(set, t)),
        ] {
            b.submenu(label, sign, |b| {
                for (n, name) in names.iter().enumerate() {
                    b.item_with(name, icon, None, does(Command::Pick(field, n)), n == at, true);
                }
            });
        }
        b.separator();
        for (n, page) in pages.pages.iter().enumerate().filter(|_| pages.pages.len() > 1) {
            b.item_with(&page_name(t, page, n), icon, None, does(Command::GoTo(n)), n == pages.current, true);
        }
        b.item(t.page_new, WebIcon::Add, None, does(Command::NewPage));
        Some(b)
    }

    pub(super) fn shown_size(&self, id: WidgetId) -> Option<Size> {
        let (data, geom) = self.surfaces.start.as_ref()?;
        let (item, panel) = data.items.iter().zip(&geom.panels).find(|(i, _)| i.id == id)?;
        let place = place_of(panel.rect, self.layout.page, self.scale);
        item.kind.size_of((place.w, place.h))
    }
}
