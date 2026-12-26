//! The store's menus, in the window and on the menu bar, and the questions it asks.

use shell_core::DockTheme;
use shell_core::app_menus::{AppMenuRow, text_rows};
use shell_core::i18n::{app_menu_strings, fill, short_name, ui_strings};
use shell_ui::{AnchorPlacement, GlassMenuEntry, GlassMenuIcon};
use store_core::tidy_name;
use store_winget::Agreement;

use super::held::Held;
use super::*;
use crate::finder_window::{start_menu_capture, wait_for_menu_capture};
use crate::glass_menu::{GlassBackdropContext, show_glass_menu};
use crate::glass_panels::show_confirm_dialog;

/// What a row of a menu does, or the answer to a question.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Command {
    Go(Route),
    Press(AppId),
    /// Opens the app, though its button would update it.
    Open(AppId),
    CopyLink(AppId),
    /// Copies what gets the app when typed in a terminal.
    CopyTyped(AppId),
    OpenSource(AppId),
    /// Asks whether to take the app out.
    AskRemove(AppId),
    Remove(AppId),
    /// What the maker wants accepted was accepted.
    Accepted(AppId, Deed),
    Show(Filter),
    UpdateAll,
}

/// What goes over the window and waits for the user.
pub(super) enum Modal {
    Menu { entries: Vec<GlassMenuEntry>, commands: Vec<Command>, at: (f32, f32), placement: AnchorPlacement },
    /// With no `then`, it only tells something.
    Question { title: String, text: String, yes: String, no: String, undoes: bool, then: Option<Command> },
}

/// As many letters of names as the two lines have that a question gives to each paragraph.
pub(crate) const ROW: usize = 72;

/// `names` in a row, as many as there is room for.
fn row_of<'a>(names: impl Iterator<Item = &'a String>) -> String {
    let mut row = String::new();
    for name in names.map(|name| short_name(name)) {
        if row.is_empty() {
            row = name;
        } else if row.chars().count() + name.chars().count() + ", , …".chars().count() > ROW {
            return row + ", …";
        } else {
            row = row + ", " + &name;
        }
    }
    row
}

/// Opens an app, a page of the Store or a site.
pub(super) fn open(target: &str) {
    let target = target.to_string();
    let _ = std::thread::Builder::new().name("mako-store-open".into()).spawn(move || {
        let _com = crate::tracker::ComStaGuard::init();
        crate::system_status::open_shell_target(&target);
    });
}

/// Where an app's own source shows it.
pub(super) fn source_url(id: &AppId) -> String {
    match id.source {
        Source::Store if id.id.contains('_') => format!("ms-windows-store://pdp/?PFN={}", id.id),
        Source::Store => format!("ms-windows-store://pdp/?ProductId={}", id.id),
        Source::Winget => link(id),
    }
}

/// The address to give to others.
fn link(id: &AppId) -> String {
    match id.source {
        Source::Store => format!("https://apps.microsoft.com/detail/{}", id.id.to_lowercase()),
        Source::Winget => {
            // Its description, where winget keeps them all.
            let first = id.id.chars().next().unwrap_or('_').to_lowercase();
            format!("https://github.com/microsoft/winget-pkgs/tree/master/manifests/{first}/{}", id.id.replace('.', "/"))
        }
    }
}

/// The rows of a menu being made, and what each does.
#[derive(Default)]
struct Rows {
    entries: Vec<GlassMenuEntry>,
    commands: Vec<Command>,
}

impl Rows {
    fn row(&mut self, label: &str, icon: GlassMenuIcon, command: Command) -> &mut GlassMenuEntry {
        self.commands.push(command);
        self.entries.push(GlassMenuEntry::Item {
            id: self.commands.len() as u32,
            label: label.to_string(),
            icon,
            shortcut_text: None,
            checked: false,
            destructive: false,
            enabled: true,
        });
        self.entries.last_mut().expect("just put")
    }

    fn line(&mut self) {
        self.entries.push(GlassMenuEntry::Separator);
    }

    fn at(self, at: (f32, f32), placement: AnchorPlacement) -> Modal {
        Modal::Menu { entries: self.entries, commands: self.commands, at, placement }
    }
}

impl StoreApp {
    /// The menu of an app: of its page, or of a right click on it.
    pub(super) fn app_menu(&self, id: &AppId, at: (f32, f32), placement: AnchorPlacement) -> Modal {
        let words = self.words;
        let mut rows = Rows::default();
        let face = self.shop.button(id);
        let first = match &face {
            ButtonFace::Get => Some((words.get, GlassMenuIcon::Downloads)),
            ButtonFace::Update => Some((words.update, GlassMenuIcon::Downloads)),
            ButtonFace::Open => Some((words.open, GlassMenuIcon::Open)),
            ButtonFace::Busy(Work::Waiting | Work::Coming(_)) => Some((words.stop, GlassMenuIcon::Close)),
            _ => None,
        };
        if let Some((label, icon)) = first {
            rows.row(label, icon, Command::Press(id.clone()));
        }
        if face == ButtonFace::Update && self.shop.opens(id).is_some() {
            rows.row(words.open, GlassMenuIcon::Open, Command::Open(id.clone()));
        }
        if !rows.entries.is_empty() {
            rows.line();
        }
        rows.row(words.copy_link, GlassMenuIcon::CopyPath, Command::CopyLink(id.clone()));
        let winget = self.shop.as_winget(id).filter(|id| !id.id.contains('\\'));
        if winget.is_some() {
            rows.row(words.copy_command, GlassMenuIcon::Terminal, Command::CopyTyped(id.clone()));
        }
        if id.source == Source::Store {
            rows.row(words.open_source, GlassMenuIcon::Server, Command::OpenSource(id.clone()));
        }
        let removable = self.shop.here(id).is_some() && self.shop.work(id).is_none() && self.shop.as_winget(id).is_some();
        if removable {
            rows.line();
            if let GlassMenuEntry::Item { destructive, .. } =
                rows.row(words.remove, GlassMenuIcon::Trash, Command::AskRemove(id.clone()))
            {
                *destructive = true;
            }
        }
        rows.at(at, placement)
    }

    pub(super) fn filter_menu(&self, at: (f32, f32)) -> Modal {
        let words = self.words;
        let mut rows = Rows::default();
        for (label, filter) in [
            (words.filter_all, Filter::All),
            (STORE, Filter::Store),
            (WINGET, Filter::Winget),
            (words.filter_free, Filter::Free),
        ] {
            if filter == Filter::Free {
                rows.line();
            }
            if let GlassMenuEntry::Item { checked, .. } = rows.row(label, GlassMenuIcon::None, Command::Show(filter)) {
                *checked = self.filter == filter;
            }
        }
        rows.at(at, AnchorPlacement::BelowRight)
    }

    fn name(&self, id: &AppId) -> String {
        self.shop.app(id).map_or_else(|| id.id.clone(), |app| tidy_name(&app.name).to_string())
    }

    /// What the maker wants accepted, in its own words.
    pub(super) fn ask_terms(&self, id: &AppId, deed: Deed, wanted: &[Agreement]) -> Modal {
        let words = self.words;
        let mut text = words.ask_terms_hint.to_string();
        for one in wanted {
            for part in [&one.label, &one.text, &one.url] {
                if !part.trim().is_empty() {
                    text.push_str("\n\n");
                    text.push_str(part.trim());
                }
            }
        }
        Modal::Question {
            title: fill(words.ask_terms, &[&self.name(id)]),
            text,
            yes: words.accept.to_string(),
            no: ui_strings(self.language()).cancel_btn.to_string(),
            undoes: false,
            then: Some(Command::Accepted(id.clone(), deed)),
        }
    }

    pub(super) fn tell_failure(&self, id: &AppId, deed: Deed, why: &Failure, held: &Held) -> Modal {
        let words = self.words;
        let title = if deed == Deed::Remove { words.failed_remove } else { words.failed_get };
        let text = match why {
            Failure::Missing => words.why_missing.to_string(),
            Failure::Unreachable => words.unreachable_hint.to_string(),
            Failure::Forbidden => words.why_forbidden.to_string(),
            Failure::Installer(code) => match (held.itself, held.others.as_slice()) {
                (false, []) => fill(words.why_installer, &[code]),
                (true, []) => words.why_open.to_string(),
                (false, [one]) => fill(words.why_held, &[&short_name(one)]),
                (itself, others) => {
                    let own = itself.then(|| self.name(id));
                    fill(words.why_held_by_many, &[&row_of(own.iter().chain(others))])
                }
            },
            Failure::NotFound => words.nothing_found_hint.to_string(),
            Failure::Other(code) => fill(words.why_code, &[code]),
            Failure::Stopped | Failure::Agreements(_) => String::new(),
        };
        Modal::Question {
            title: fill(title, &[&self.name(id)]),
            text,
            yes: ui_strings(self.language()).ok_btn.to_string(),
            no: String::new(),
            undoes: false,
            then: None,
        }
    }

    pub(super) fn run(&mut self, command: Command) {
        match command {
            Command::Go(route) => self.go(route),
            Command::Press(id) => self.press(&id),
            Command::Open(id) => self.open_app(&id),
            Command::CopyLink(id) => SystemClipboard.set_text(&link(&id)),
            Command::CopyTyped(id) => {
                if let Some(winget) = self.shop.as_winget(&id) {
                    SystemClipboard.set_text(&store_winget::typed(&winget.id));
                }
            }
            Command::OpenSource(id) => self.open_source(&id),
            Command::AskRemove(id) => {
                let words = self.words;
                self.modals.push_back(Modal::Question {
                    title: fill(words.ask_remove, &[&self.name(&id)]),
                    text: words.ask_remove_hint.to_string(),
                    yes: words.remove_now.to_string(),
                    no: ui_strings(self.language()).cancel_btn.to_string(),
                    undoes: true,
                    then: Some(Command::Remove(id)),
                });
            }
            Command::Remove(id) => self.begin(&id, Deed::Remove, false),
            Command::Accepted(id, deed) => self.begin(&id, deed, true),
            Command::Show(filter) => {
                self.filter = filter;
                self.scroller.jump_to(0.0);
                self.rebuild();
                self.fetch_near();
            }
            Command::UpdateAll => self.update_all(),
        }
    }

    /// Shows the next menu or question, out of the window's own messages.
    pub(super) fn next_modal(&mut self, window: &mut MakoAppWindow) -> Option<ModalTask> {
        if let Some(command) = self.chosen.take() {
            self.run(command);
            self.settle_window(window);
        }
        if self.out_of_sight {
            // Nobody is there to answer.
            self.modals.clear();
        }
        let modal = self.modals.pop_front()?;
        window.release_pointer();
        let display = window.monitor_rect();
        let theme = DockTheme::from_mode(self.appearance.glass_mode(self.os_dark)).with_appearance(self.appearance, self.os_dark);
        let scale = self.scale;
        let dcomp = window.ensure_dcomp_ctx();
        if self.menu_capture.is_none() {
            self.menu_capture = dcomp.as_deref().map(start_menu_capture);
        }
        let capture = self.menu_capture.clone();
        let chosen = Rc::clone(&self.chosen);
        let anchor = match &modal {
            Modal::Menu { at, .. } => window.client_to_screen(at.0, at.1),
            Modal::Question { .. } => (0, 0),
        };
        Some(Box::new(move || {
            let capture = capture.as_ref().and_then(wait_for_menu_capture);
            let backdrop = GlassBackdropContext {
                dcomp_ctx: dcomp.as_deref(),
                capture_source: capture.as_ref(),
                dock_material: true,
                ..Default::default()
            };
            chosen.set(match modal {
                Modal::Menu { entries, commands, placement, .. } => {
                    show_glass_menu(anchor, display, placement, &theme, scale, &entries, backdrop)
                        .and_then(|id| commands.into_iter().nth((id as usize).checked_sub(1)?))
                }
                Modal::Question { title, text, yes, no, undoes, then } => {
                    let said = show_confirm_dialog(display, &theme, scale, &title, &text, &yes, &no, undoes, backdrop);
                    then.filter(|_| said)
                }
            });
            // It is asked again out of here: for what was chosen, and for what comes after it.
            Some(Box::new(|window: &mut MakoAppWindow, _: &mut dyn AppWindowHandler| window.wake_handle().wake()))
        }))
    }

    /// What the store says to the menu bar.
    pub(super) fn app_menus(&mut self) -> Vec<AppMenu> {
        let lang = self.language();
        let (words, ui, bar) = (self.words, ui_strings(lang), app_menu_strings(lang));
        let here = self.page.app.clone();
        let updates = self.shop.updates().iter().any(|id| self.shop.button(id) == ButtonFace::Update);
        let removable = here
            .as_ref()
            .is_some_and(|id| self.shop.here(id).is_some() && self.shop.work(id).is_none() && self.shop.as_winget(id).is_some());
        let (back, forward) = (self.histories[self.tab].can_back(), self.histories[self.tab].can_forward());
        let actions = &mut self.menu_actions;
        let mut store = Vec::new();
        if let Some(id) = &here {
            let label = match self.shop.button(id) {
                ButtonFace::Get => words.get,
                ButtonFace::Update => words.update,
                ButtonFace::Open => words.open,
                _ => "",
            };
            if !label.is_empty() {
                store.push(actions.row(label, &Command::Press(id.clone())));
            }
            store.push(actions.row(words.copy_link, &Command::CopyLink(id.clone())));
            store.push(actions.row(words.remove, &Command::AskRemove(id.clone())).enabled_if(removable));
            store.push(AppMenuRow::Separator);
        }
        store.push(actions.row(words.update_all, &Command::UpdateAll).enabled_if(updates));
        store.push(AppMenuRow::Separator);
        store.push(AppMenuRow::on_keys(ui.close_window, "Alt+F4"));
        let mut edit = text_rows(ui, self.typing);
        edit.extend([AppMenuRow::Separator, AppMenuRow::on_keys(ui.find, "Ctrl+F")]);
        let mut view: Vec<AppMenuRow> = (0..TABS)
            .map(|tab| AppMenuRow::on_keys(words.tabs[tab], &format!("Ctrl+{}", tab + 1)).checked_if(self.tab == tab))
            .collect();
        view.push(self.menu_actions.row(words.mine, &Command::Go(Route::Mine)).checked_if(self.tab == MINE));
        view.extend([AppMenuRow::Separator, AppMenuRow::on_keys(words.refresh, "Ctrl+R")]);
        let go = vec![
            AppMenuRow::on_keys(bar.back, "Alt+Left").enabled_if(back),
            AppMenuRow::on_keys(bar.forward, "Alt+Right").enabled_if(forward),
        ];
        vec![
            AppMenu::new(ui.menu_file, store),
            AppMenu::new(ui.menu_edit, edit),
            AppMenu::new(ui.menu_view, view),
            AppMenu::new(ui.menu_go, go),
        ]
    }
}
