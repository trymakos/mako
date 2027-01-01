//! Sonari's menus, as Safari has them: a tab's, the page menu at the start of the Smart Search
//! field, Share, New Tab's, the sidebar's rows and the settings' pop-ups. They are Mako's glass
//! menus; what is chosen comes back as an [`Action`].

use super::listen_bar::ListenAct;
use super::downloads_view::Part;
use super::favorites::FavAction;
use super::halves::{Halved, Halving};
use super::{media, media_menu};
use super::picture::Want;
use super::shortcuts::of as keys;
use super::tab_groups::{GroupAction, Places};
use super::Command;
use super::translate_ui::{TranslateAct, TranslateNow};
use super::web_apps::AppAct;
use super::web::{MenuTarget, PageMenuItem, TargetKind};
use shell_core::i18n::fill;
use shell_core::sonari::Tab;
use shell_core::sonari::reader::{READER_ZOOM, ReaderFont, ReaderTheme};
use shell_core::sonari::settings::{CaptureKeys, ZOOM_STEPS};
use shell_core::sonari::downloads::{Download, DownloadState};
use shell_core::sonari::settings::{Permission, PermissionKind, UserAgent};
use shell_core::sonari::web_apps::WebApp;
use shell_core::{Appearance, DockTheme, DockThemeMode, ScreenRect, SonariStrings, sonari::is_own_page};
use shell_ui::{AnchorPlacement, GlassMenuEntry, GlassMenuIcon, MenuPicture, WebIcon};

/// What a menu item does.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Action {
    /// The settings of the toolbar's buttons, and one that has no room there.
    CustomizeBar,
    /// What a click on one of its buttons does.
    Press(super::layout::Hit),
    /// The number of trackers beside the shield, there or not.
    CountTrackers(bool),
    /// Every tab but the one in front, silenced or not.
    MuteOthers(bool),
    /// The tab of this id comes to the front.
    BringTab(u64),
    /// Something of the Start Page's sections.
    Start(super::start_edit::StartAct),
    /// Something about the Tab Groups.
    Groups(GroupAction),
    /// Something about an extension.
    Extension(super::extension_buttons::ExtAction),
    NewTab,
    NewWindow,
    NewPrivateWindow,
    /// A window of the profile of this id.
    ProfileWindow(String),
    /// This window gives its place to one of that profile.
    SwitchProfile(String),
    ReopenTab,
    /// The tab closed so many before the last one.
    ReopenNth(usize),
    /// A page the tab was at, by its number in the engine's history of it.
    GoTo(u64, i64),
    Reload(u64),
    Duplicate(u64),
    Pin(u64, bool),
    /// Takes the tab out of its stack (Drops).
    Unstack(u64),
    MoveToNewWindow(u64),
    /// Two pages side by side.
    Halves(Halving),
    /// The other windows' tabs come to this one.
    MergeWindows,
    Mute(u64, bool),
    CopyLink(u64),
    CloseTab(u64),
    CloseOthers(u64),
    CloseRight(u64),
    ShowAllTabs,
    /// Something done to a file of the Downloads, by its number.
    Download(u64, Part),
    /// The zoom of the page, or of the Reader in it, in hundredths.
    ZoomTo(u16),
    /// What a key does too.
    Run(Command),
    /// The Reader's paper and its letters.
    ReadOn(ReaderTheme),
    ReadIn(ReaderFont),
    /// How it is read out loud, or that it ends.
    Listen(ListenAct),
    /// What the site in front may do, and what was kept off the pages.
    SiteSettings,
    PrivacyReport,
    /// What the site of the panel that is open may do of one kind.
    SitePermission(PermissionKind, Permission),
    /// Which of the microphones or cameras there are the pages get, as the panel lists them.
    Device(PermissionKind, usize),
    Settings,
    ToggleSidebar,
    /// How the Favorites are listed in it.
    SideView(super::side_panel::SideView),
    ToggleFavoritesBar,
    ToggleStatusBar,
    /// The site in front let load trackers, or not.
    TrackersHere,
    ClearHistory,
    /// Clear the history from a time on (seconds since 1970).
    ClearHistorySince(i64),
    /// Something done to the Start Page's widgets.
    Widgets(super::widgets::panel::Command),
    ToggleFavorite,
    AddToReadingList,
    EmailLink,
    /// An address of a page's (a picture's) by e-mail.
    EmailAddress(String),
    /// The picture at this address of the page's, looked up with Google Lens or put on the
    /// desktop.
    VaultSetup(String),
    UsePicture(String, Want),
    Open { url: String, new_tab: bool },
    /// Something done to the words in the address field.
    Edit(super::address_edit::FieldEdit),
    /// Something done to a favorite, or to all of them.
    Favorite(FavAction),
    /// Something done to a line of a list of the settings, known by its id.
    Line(super::prefs_work::LineAct, String),
    /// A choice of a pop-up of the settings, by its place there.
    Pref(super::prefs::Key, usize),
    /// A folder of Favorites for the profile being made, by its place in the menu.
    SheetFolder(usize),
    /// Whose login the app being made uses, by its place in the menu.
    SheetLogin(usize),
    /// Where the torrent of the sheet goes.
    TorrentFolder(usize),
    /// Something of the print sheet.
    Printing(super::print_ui::Pick),
    ShowFavorites,
    RemoveReading(usize),
    MarkRead(usize, bool),
    RemoveVisit(String),
    /// An item of the page's own context menu.
    PageCommand(i32),
    /// The Web Inspector, opened on what is at this point of the page, in pixels.
    Inspect(i32, i32),
    /// An item of a menu of the Web Inspector's, by its number there.
    InspectorItem(i64),
    /// What was kept of every page to load it faster goes.
    EmptyCaches,
    /// The engine's own developer tools, for what the Web Inspector does not show yet.
    EngineTools,
    /// The viewport of the page in front.
    Viewport(super::responsive::Change),
    /// What sites are told the browser is.
    SayItIs(UserAgent),
    /// From a page's context menu: an address in a new tab (in the back, as Safari's), in a new
    /// window, kept for later, or copied; words searched; a page's source shown.
    OpenLinkInTab(String),
    OpenLinkInWindow(String),
    ReadLater { url: String, title: String },
    CopyText(String),
    /// Words chosen in the page, to be read in another language.
    TranslateWords { text: String, editable: bool },
    SearchFor(String),
    /// The misspelt word chosen in a field becomes this one.
    Respell(String),
    ViewSource(String),
    /// An option of a page's `<select>`, by its index there.
    PickOption(i32),
    /// Back, Forward and Reload of the page under the pointer.
    PageBack,
    PageForward,
    PageReload,
    /// Start again, as the new version that is ready.
    RestartToUpdate,
    /// Something done to a film or sound of a tab's page.
    Media(u64, media::Spot, media::Act),
    /// Something of the sites that are apps.
    App(AppAct),
    /// Something about the language of the page in front.
    Translate(TranslateAct),
    /// What is in the way in the page in front, chosen and hidden, or all of it back.
    HideItems,
    ShowHidden,
}

/// A menu waiting to be shown once the window is free (outside the message being handled).
pub(super) struct PendingMenu {
    pub anchor: (f32, f32),
    pub placement: AnchorPlacement,
    pub entries: Vec<GlassMenuEntry>,
    pub actions: Vec<(u32, Action)>,
    /// Where it goes on the screen, when `anchor` is not in this window.
    pub elsewhere: Option<Elsewhere>,
}

/// A point of the screen that a menu hangs from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Elsewhere {
    pub anchor: (i32, i32),
    /// The display it is on, and that one's scale.
    pub display: ScreenRect,
    pub scale: f32,
    /// It is over another window of Sonari's.
    pub apart: bool,
}

impl PendingMenu {
    pub(super) fn at(self, elsewhere: Elsewhere) -> Self {
        Self { elsewhere: Some(elsewhere), ..self }
    }

    pub(super) fn resolve(&self, id: u32) -> Option<Action> {
        self.actions
            .iter()
            .find(|(n, _)| *n == id)
            .map(|(_, a)| a.clone())
    }
}

/// The symbols a context menu keeps. macOS 27 took them from its menus' rows, and Safari puts these
/// back: a link's, a search's, Translate's, Print's, the toolbar's and a site's settings.
const fn keeps(icon: GlassMenuIcon) -> bool {
    matches!(icon, GlassMenuIcon::Web(WebIcon::Link | WebIcon::Lens | WebIcon::Translate | WebIcon::Print | WebIcon::Wrench | WebIcon::Gear))
}

#[derive(Default)]
pub(super) struct Builder {
    next: u32,
    /// Rows whose symbol stays in a context menu though others' alike do not.
    kept: Vec<u32>,
    pub actions: Vec<(u32, Action)>,
    pub entries: Vec<GlassMenuEntry>,
}

impl Builder {
    pub(super) fn item(&mut self, label: &str, icon: impl Into<GlassMenuIcon>, shortcut: Option<&str>, action: Action) -> &mut Self {
        self.item_with(label, icon, shortcut, action, false, true)
    }

    pub(super) fn item_with(
        &mut self,
        label: &str,
        icon: impl Into<GlassMenuIcon>,
        shortcut: Option<&str>,
        action: Action,
        checked: bool,
        enabled: bool,
    ) -> &mut Self {
        self.next += 1;
        self.actions.push((self.next, action));
        self.entries.push(GlassMenuEntry::Item {
            id: self.next,
            label: label.to_string(),
            icon: icon.into(),
            shortcut_text: shortcut.map(str::to_string),
            checked,
            destructive: false,
            enabled,
        });
        self
    }

    /// A submenu made by `fill`; nothing when it adds no items.
    pub(super) fn submenu(&mut self, label: &str, icon: impl Into<GlassMenuIcon>, fill: impl FnOnce(&mut Self)) -> &mut Self {
        let outer = std::mem::take(&mut self.entries);
        fill(self);
        let items = std::mem::replace(&mut self.entries, outer);
        if !items.is_empty() {
            self.entries.push(GlassMenuEntry::Submenu {
                label: label.to_string(),
                icon: icon.into(),
                items,
            });
        }
        self
    }

    /// The command most looked for, on a wide button over the rows of a balloon.
    pub(super) fn button(&mut self, label: &str, icon: impl Into<GlassMenuIcon>, action: Action) -> &mut Self {
        self.next += 1;
        self.actions.push((self.next, action));
        self.entries.push(GlassMenuEntry::Button { id: self.next, label: label.to_string(), icon: icon.into() });
        self
    }

    /// A submenu, made by `fill`, of which one is chosen: `value`, which its row says.
    pub(super) fn choice(&mut self, label: &str, icon: impl Into<GlassMenuIcon>, value: &str, fill: impl FnOnce(&mut Self)) -> &mut Self {
        let outer = std::mem::take(&mut self.entries);
        fill(self);
        let items = std::mem::replace(&mut self.entries, outer);
        self.entries.push(GlassMenuEntry::Choice { label: label.to_string(), icon: icon.into(), value: value.to_string(), items });
        self
    }

    /// As Safari's balloons are: no keys beside its rows, though a menu that opens from one has them.
    fn with_no_keys(mut self) -> Self {
        for entry in &mut self.entries {
            if let GlassMenuEntry::Item { shortcut_text, .. } = entry {
                *shortcut_text = None;
            }
        }
        self
    }

    /// A small heading over the rows that come.
    pub(super) fn section(&mut self, label: &str) -> &mut Self {
        self.entries.push(GlassMenuEntry::section(label));
        self
    }

    /// What the menu is about, over all its rows.
    pub(super) fn about(&mut self, picture: MenuPicture, title: String, detail: String) -> &mut Self {
        self.entries.splice(..0, [GlassMenuEntry::Heading { picture, title, detail }, GlassMenuEntry::Separator]);
        self
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(super) fn separator(&mut self) -> &mut Self {
        // Nor is there a line right under the button.
        if !matches!(self.entries.last(), None | Some(GlassMenuEntry::Separator | GlassMenuEntry::Button { .. })) {
            self.entries.push(GlassMenuEntry::Separator);
        }
        self
    }

    /// The symbol of the last row stays in a context menu.
    pub(super) fn keep(&mut self) -> &mut Self {
        self.kept.push(self.next);
        self
    }

    /// As Safari's context menus are: with no keys beside the rows, and no symbols but a few.
    pub(super) fn bare(mut self) -> Self {
        fn strip(entries: &mut [GlassMenuEntry], kept: &[u32]) {
            for entry in entries {
                // A button is a balloon's: here it is a row like the others.
                if let GlassMenuEntry::Button { id, label, icon } = entry {
                    let (id, label, icon) = (*id, std::mem::take(label), *icon);
                    *entry = GlassMenuEntry::Item { id, label, icon, shortcut_text: None, checked: false, destructive: false, enabled: true };
                }
                let icon = match entry {
                    GlassMenuEntry::Item { id, icon, shortcut_text, .. } => {
                        *shortcut_text = None;
                        if kept.contains(id) {
                            continue;
                        }
                        icon
                    }
                    GlassMenuEntry::Submenu { icon, items, .. } | GlassMenuEntry::Choice { icon, items, .. } => {
                        strip(items, kept);
                        icon
                    }
                    _ => continue,
                };
                if !keeps(*icon) {
                    *icon = GlassMenuIcon::None;
                }
            }
        }
        strip(&mut self.entries, &self.kept);
        self
    }

    pub(super) fn pending(self, anchor: (f32, f32), placement: AnchorPlacement) -> PendingMenu {
        // Every right click's menu comes through here.
        let menu = if matches!(placement, AnchorPlacement::Cursor) { self.bare() } else { self };
        PendingMenu {
            anchor,
            placement,
            entries: menu.entries,
            actions: menu.actions,
            elsewhere: None,
        }
    }
}

/// When Clear History is chosen: now, and where the user's day began, in seconds since 1970.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Today {
    pub now: i64,
    pub began: i64,
}

/// Clear History's choices, as Safari offers them: the last hour, today, today and yesterday, or
/// all of it.
pub(super) fn clear_history_menu(t: &SonariStrings, today: Today) -> Builder {
    let mut b = Builder::default();
    clear_history(&mut b, t, today);
    b
}

pub(super) fn clear_history(b: &mut Builder, t: &SonariStrings, today: Today) {
    b.item(t.history_clear_hour, WebIcon::Clock, None, Action::ClearHistorySince(today.now - 3600))
        .item(t.history_today, WebIcon::Clock, None, Action::ClearHistorySince(today.began))
        .item(t.history_clear_two_days, WebIcon::Clock, None, Action::ClearHistorySince(today.began - 86_400))
        .separator()
        .item(t.history_clear_all, WebIcon::Trash, None, Action::ClearHistory);
}

/// How the page in front stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Page {
    /// One of Sonari's own, which none of what is done to a page is for.
    #[default]
    Own,
    /// There is no article in it.
    Plain,
    Can,
    /// It is being read.
    Open,
}

/// What the page's menu shows of the page and of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct PageNow {
    pub page: Page,
    pub paper: ReaderTheme,
    pub letters: ReaderFont,
    /// The Reader's zoom in it, the page's out of it, in hundredths.
    pub zoom: i32,
    pub favorite: bool,
    /// It is in the Reading List.
    pub kept: bool,
    /// What keeping ads and trackers off this site is called, and whether they are; none where
    /// they are kept off no site.
    pub block: Option<(&'static str, bool)>,
    pub sidebar: bool,
    pub favorites_bar: bool,
    pub status_bar: bool,
    /// The tools for who makes pages are on.
    pub develop: bool,
    /// The Web Inspector is on the page, and what sites are told the browser is.
    pub inspected: bool,
    /// Its Timelines are recording.
    pub recorded: bool,
    /// It is in Responsive Design Mode.
    pub responsive: bool,
    pub agent: UserAgent,
    /// A new version of Sonari is ready.
    pub update: bool,
    pub today: Today,
    /// How it stands with being read in another language; none for one of Sonari's own.
    pub translate: Option<TranslateNow>,
    /// How many things are hidden in its site; none where nothing can be.
    pub hides: Option<usize>,
    /// What the keys for the whole page do.
    pub capture: CaptureKeys,
    /// It is being read out loud.
    pub listens: bool,
}

/// The menu of the button at the start of the Smart Search field, as Safari's: the Reader on a wide
/// button over all of it where the page can be read, hiding what is in the way by itself, then the
/// zoom, a search in the page, its language and the settings of its site. What is done now and then
/// waits in the last submenu, and a version that is ready comes first of the rows. One of Sonari's
/// own pages has only the window's. `film` is the film or sound the page is most about.
pub(super) fn page_menu(t: &'static SonariStrings, now: &PageNow, film: Option<&media_menu::Subject>, apps: &Option<Vec<WebApp>>) -> Builder {
    let mut b = Builder::default();
    reader_button(&mut b, t, now.page);
    if now.update {
        b.item(t.update_menu, WebIcon::Reload, None, Action::RestartToUpdate).separator();
    }
    match now.page {
        Page::Own => {
            b.submenu(t.menu_look, WebIcon::SideBar, |b| looks(b, t, now));
            places(&mut b, t);
            clear_history_line(&mut b, t, now);
            b.separator();
            develop(&mut b, t, now);
            settings_lines(&mut b, t);
            return b.with_no_keys();
        }
        Page::Open => paper_and_letters(&mut b, t, now),
        // By itself at the top, as in Safari.
        Page::Plain | Page::Can => hiding(&mut b, t, now.hides),
    }
    b.separator();
    zooms(&mut b, t, now);
    b.item(t.reader_find, WebIcon::Find, None, Action::Run(Command::Find));
    translation(&mut b, t, now);
    b.item(t.reader_site, WebIcon::Gear, None, Action::SiteSettings).submenu(t.reader_more, WebIcon::More, |b| {
        if now.page != Page::Plain {
            listening(b, t, now);
        }
        if let Some(film) = film.filter(|_| now.page != Page::Open) {
            media_menu::beside(b, t, film);
        }
        let (star, words) = if now.favorite { (WebIcon::StarFull, t.menu_remove_favorite) } else { (WebIcon::Star, t.menu_add_favorite) };
        b.item(words, star, keys(t, Command::AddFavorite).as_deref(), Action::ToggleFavorite)
            .item_with(t.menu_add_reading_list, WebIcon::Glasses, keys(t, Command::AddReadingList).as_deref(), Action::AddToReadingList, false, !now.kept)
            .submenu(t.menu_save_print, WebIcon::Save, |b| {
                b.item(t.menu_print, WebIcon::Print, keys(t, Command::Print).as_deref(), Action::Run(Command::Print))
                    .item(t.menu_save_as, WebIcon::Save, keys(t, Command::SaveAs).as_deref(), Action::Run(Command::SaveAs));
                whole_page(b, t, now.capture);
                if let Some(apps) = apps {
                    app_rows(b, t, apps);
                }
            })
            .separator()
            .submenu(t.menu_look, WebIcon::SideBar, |b| {
                looks(b, t, now);
                b.separator();
                places(b, t);
            });
        clear_history_line(b, t, now);
        develop(b, t, now);
        b.separator();
        settings_lines(b, t);
    });
    b.with_no_keys()
}

/// Into the Reader, or out of it, over the rows; nothing where there is no article.
fn reader_button(b: &mut Builder, t: &SonariStrings, page: Page) {
    match page {
        Page::Can => b.button(t.reader_show, WebIcon::Reader, Action::Run(Command::Reader)),
        Page::Open => b.button(t.reader_hide, WebIcon::ReaderOff, Action::Run(Command::Reader)),
        Page::Own | Page::Plain => b,
    };
}

/// The paper and the letters of one that is being read.
fn paper_and_letters(b: &mut Builder, t: &SonariStrings, now: &PageNow) {
    let paper = |theme: ReaderTheme| match theme {
        ReaderTheme::White => t.reader_white,
        ReaderTheme::Sepia => t.reader_sepia,
        ReaderTheme::Gray => t.reader_gray,
        ReaderTheme::Night => t.reader_night,
    };
    b.choice(t.reader_theme, WebIcon::Contrast, paper(now.paper), |b| {
        for theme in ReaderTheme::ALL {
            b.item_with(paper(theme), GlassMenuIcon::None, None, Action::ReadOn(theme), theme == now.paper, true);
        }
    })
    .choice(t.reader_font, WebIcon::Letters, now.letters.name(), |b| {
        for font in ReaderFont::ALL {
            b.item_with(font.name(), GlassMenuIcon::None, None, Action::ReadIn(font), font == now.letters, true);
        }
    });
}

/// The page read out loud, or that ended.
fn listening(b: &mut Builder, t: &SonariStrings, now: &PageNow) {
    if now.listens {
        b.item(t.listen_stop, WebIcon::Mute, None, Action::Listen(ListenAct::Stop));
    } else {
        b.item(t.listen, WebIcon::Sound, keys(t, Command::Listen).as_deref(), Action::Run(Command::Listen));
    }
}

/// The zooms there are, the one it has ticked.
fn zooms(b: &mut Builder, t: &SonariStrings, now: &PageNow) {
    let steps: Vec<u16> = match now.page {
        Page::Open => READER_ZOOM.iter().map(|step| step.0).collect(),
        _ => ZOOM_STEPS.iter().map(|zoom| (zoom * 100.0).round() as u16).collect(),
    };
    b.choice(t.bar_zoom, WebIcon::Zoom, &fill(t.zoom_percent, &[&now.zoom]), |b| {
        for percent in steps {
            let keys = (percent == 100).then(|| keys(t, Command::ActualSize)).flatten();
            b.item_with(&fill(t.zoom_percent, &[&percent]), GlassMenuIcon::None, keys.as_deref(), Action::ZoomTo(percent), i32::from(percent) == now.zoom, true);
        }
    });
}

/// The page in another language, or as it was.
fn translation(b: &mut Builder, t: &'static SonariStrings, now: &PageNow) {
    if let Some(translate) = &now.translate {
        translate.first_line(b, t, true);
    }
}

/// Hiding what is in the way in the page, and all that was hidden in its site back.
fn hiding(b: &mut Builder, t: &SonariStrings, hides: Option<usize>) {
    let Some(count) = hides else {
        return;
    };
    b.item(t.hide_items, WebIcon::Hide, keys(t, Command::HideItems).as_deref(), Action::HideItems);
    if count > 0 {
        b.item(&fill(t.hide_show, &[&count]), WebIcon::Show, None, Action::ShowHidden);
    }
}

/// The whole page in a file, down to its end.
fn whole_page(b: &mut Builder, t: &SonariStrings, had: CaptureKeys) {
    let told = |kind: CaptureKeys| (had == kind).then(|| keys(t, Command::TakePage)).flatten();
    b.item(t.page_image, WebIcon::Picture, told(CaptureKeys::Image).as_deref(), Action::Run(Command::PageImage))
        .item(t.page_pdf, WebIcon::Document, told(CaptureKeys::Pdf).as_deref(), Action::Run(Command::PagePdf));
}

/// Which file the whole page goes in, where its keys ask.
pub(super) fn page_kinds(t: &SonariStrings) -> Builder {
    let mut b = Builder::default();
    whole_page(&mut b, t, CaptureKeys::Ask);
    b
}

/// How much of the history goes, beside its line. The dots would say that it asks something more.
fn clear_history_line(b: &mut Builder, t: &SonariStrings, now: &PageNow) {
    let words = t.menu_clear_history.trim_end_matches(['…', '\u{a0}', ' ']);
    b.submenu(words, WebIcon::Trash, |b| clear_history(b, t, now.today));
}

/// What the window shows around the page.
fn looks(b: &mut Builder, t: &SonariStrings, now: &PageNow) {
    b.item(if now.sidebar { t.menu_hide_sidebar } else { t.menu_show_sidebar }, WebIcon::SideBar, keys(t, Command::ToggleSidebar).as_deref(), Action::ToggleSidebar)
        .item(if now.favorites_bar { t.menu_hide_favorites_bar } else { t.menu_show_favorites_bar }, WebIcon::TopBar, keys(t, Command::ToggleFavoritesBar).as_deref(), Action::ToggleFavoritesBar)
        .item(if now.status_bar { t.menu_hide_status_bar } else { t.menu_show_status_bar }, WebIcon::FootBar, keys(t, Command::ToggleStatusBar).as_deref(), Action::ToggleStatusBar);
}

/// Sonari's own places.
fn places(b: &mut Builder, t: &SonariStrings) {
    b.item(t.fav_show_all, WebIcon::Book, keys(t, Command::ShowFavorites).as_deref(), Action::ShowFavorites)
        .item(t.menu_show_downloads, WebIcon::Down, keys(t, Command::ShowDownloads).as_deref(), Action::Run(Command::ShowDownloads))
        .item(t.privacy_report_menu, WebIcon::Report, None, Action::PrivacyReport);
}

fn settings_lines(b: &mut Builder, t: &SonariStrings) {
    b.item(t.menu_extensions, WebIcon::Puzzle, None, Action::Extension(super::extension_buttons::ExtAction::All))
        .item(t.menu_settings, WebIcon::Gear, keys(t, Command::Settings).as_deref(), Action::Settings);
}

/// Safari's Develop menu, once it is turned on in the settings: what is for who makes sites.
fn develop(b: &mut Builder, t: &SonariStrings, now: &PageNow) {
    if now.develop {
        b.submenu(t.menu_develop, WebIcon::Code, |b| develop_lines(b, t, now));
    }
}

fn develop_lines(b: &mut Builder, t: &SonariStrings, now: &PageNow) {
    b.submenu(t.user_agent, WebIcon::Windows, |b| {
        for agent in UserAgent::ALL {
            let name = agent.name().unwrap_or(if agent == UserAgent::Engine { t.ua_engine } else { t.ua_default });
            b.item_with(name, GlassMenuIcon::None, None, Action::SayItIs(agent), agent == now.agent, true);
        }
    });
    if now.page != Page::Own {
        let words = if now.responsive { t.menu_responsive_exit } else { t.menu_responsive_enter };
        b.item(words, WebIcon::Devices, keys(t, Command::Responsive).as_deref(), Action::Run(Command::Responsive));
    }
    b.separator().item(t.menu_empty_caches, WebIcon::Layers, None, Action::EmptyCaches);
    // There is nothing to look into in a page of Sonari's own.
    if now.page != Page::Own {
        let inspector = if now.inspected { t.menu_close_inspector } else { t.menu_web_inspector };
        let record = if now.recorded { t.menu_record_stop } else { t.menu_record_start };
        b.separator()
            .item(inspector, WebIcon::Code, keys(t, Command::WebInspector).as_deref(), Action::Run(Command::WebInspector))
            .item(t.menu_console, WebIcon::Console, keys(t, Command::Console).as_deref(), Action::Run(Command::Console))
            .item(t.ctx_view_source, WebIcon::Document, keys(t, Command::PageSource).as_deref(), Action::Run(Command::PageSource))
            .item(t.menu_page_resources, WebIcon::Folder, None, Action::Run(Command::PageResources))
            .separator()
            .item(record, WebIcon::Record, None, Action::Run(Command::RecordTimeline))
            .item(t.menu_pick_element, WebIcon::Find, keys(t, Command::PickElement).as_deref(), Action::Run(Command::PickElement))
            .separator()
            .item(t.menu_engine_tools, WebIcon::Sliders, None, Action::EngineTools);
    }
}

/// What there is around a tab, for what its menu offers.
#[derive(Clone, Debug, Default)]
pub(super) struct Around {
    /// Tabs that Close Other Tabs closes, and those after it: below it in the sidebar.
    pub(super) others: bool,
    pub(super) right: bool,
    pub(super) below: bool,
    /// It is in a stack (Drops).
    pub(super) stacked: bool,
    /// Its window has more tabs, and there are more windows like it.
    pub(super) can_leave: bool,
    pub(super) can_merge: bool,
    /// How it stands with having another beside it.
    pub(super) halves: Halved,
    /// The Tab Groups it can go to.
    pub(super) places: Places,
    /// The film or sound its page is most about.
    pub(super) film: Option<media_menu::Subject>,
}

/// A tab's menu (a right click on it).
pub(super) fn tab_menu(t: &SonariStrings, tab: &Tab, around: &Around) -> Builder {
    let mut b = Builder::default();
    tab_rows(&mut b, t, tab, around);
    b
}

/// What is done to a tab, in Safari's order, then what only Sonari has and the rest under "More".
pub(super) fn tab_rows(b: &mut Builder, t: &SonariStrings, tab: &Tab, around: &Around) {
    let (id, none) = (tab.id, GlassMenuIcon::None);
    let pin = if tab.pinned { t.menu_unpin } else { t.menu_pin };
    let after = if around.below { t.menu_close_below } else { t.menu_close_right };
    b.item(pin, none, None, Action::Pin(id, !tab.pinned))
        .item(t.menu_duplicate, none, None, Action::Duplicate(id))
        .separator()
        .item(t.menu_close_tab, none, None, Action::CloseTab(id))
        .item_with(t.menu_close_others, none, None, Action::CloseOthers(id), false, around.others)
        .item_with(after, none, None, Action::CloseRight(id), false, around.right)
        .item_with(t.menu_tab_to_window, none, None, Action::MoveToNewWindow(id), false, around.can_leave);
    around.places.add_to(b, t, id);
    b.separator().item_with(t.menu_copy_link, WebIcon::Link, None, Action::CopyLink(id), false, !is_own_page(&tab.url)).separator();
    // Only while there is something of the kind.
    if tab.playing_audio || tab.muted {
        let label = if tab.muted { t.menu_unmute } else { t.menu_mute };
        b.item(label, none, None, Action::Mute(id, !tab.muted));
    }
    if let Some(film) = &around.film {
        media_menu::beside(b, t, film);
    }
    b.separator();
    match around.halves {
        Halved::Never => {}
        Halved::Front => {
            b.item(t.split_screen, none, None, Action::Halves(Halving::Divide));
        }
        Halved::Back => {
            b.item(t.split_open, none, None, Action::Halves(Halving::Beside(id)));
        }
        Halved::Paired => {
            b.item(t.split_swap, none, None, Action::Halves(Halving::Swap(id))).item(t.split_end, none, None, Action::Halves(Halving::Part(id)));
        }
    }
    if around.stacked {
        b.item(t.menu_unstack, none, None, Action::Unstack(id));
    }
    b.submenu(t.reader_more, none, |b| {
        b.item(t.menu_new_tab, none, None, Action::NewTab)
            .item(t.menu_reload, none, None, Action::Reload(id))
            .separator()
            .item_with(t.menu_merge_windows, none, None, Action::MergeWindows, false, around.can_merge)
            .item(t.menu_show_all_tabs, none, None, Action::ShowAllTabs)
            .item(t.fav_add_tabs, none, None, Action::Favorite(FavAction::AddTabs));
    });
}

/// What Sonari's menus are drawn with: as light or as dark as its window, whatever Mako's own glass
/// is fixed to, and dynamic where that is.
pub(super) fn theme(appearance: Appearance, dark: bool) -> DockTheme {
    let mode = match (appearance.glass_mode(dark).is_dynamic(), dark) {
        (false, false) => DockThemeMode::Light,
        (false, true) => DockThemeMode::Dark,
        (true, false) => DockThemeMode::DynamicLight,
        (true, true) => DockThemeMode::DynamicDark,
    };
    let theme = DockTheme::from_mode(mode).with_appearance(appearance, dark).with_mode(mode);
    let level = if dark {
        super::material::tune().panel_tint(super::night::tone(theme.tint_level, mode.default_tint_level()))
    } else {
        theme.tint_level
    };
    theme.with_tint_level(Some(level))
}

/// `text` in one line, no longer than `most` letters.
pub(super) fn short(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > most { format!("{}…", line.chars().take(most).collect::<String>().trim_end()) } else { line }
}

/// The address of `page` that goes to `words` there and lights them, as Chrome and Safari make it:
/// the words themselves, or the first and the last of them when they are many or in several lines.
fn highlight_link(page: &str, words: &str) -> Option<String> {
    let all: Vec<&str> = words.split_whitespace().collect();
    if !page.starts_with("http") || all.is_empty() {
        return None;
    }
    // A comma and a dash say something in it, so they are written as numbers too.
    let part = |words: &[&str]| shell_core::sonari::encode_query(&words.join(" ")).replace('+', "%20").replace('-', "%2D");
    let several = all.len() > 8 || (all.len() > 1 && words.trim().contains(['\n', '\r']));
    let asked = if several {
        let ends = (all.len() / 2).min(4);
        format!("{},{}", part(&all[..ends]), part(&all[all.len() - ends..]))
    } else {
        part(&all)
    };
    let (address, place) = page.split_once('#').map_or((page, ""), |(address, place)| (address, place.split(":~:").next().unwrap_or_default()));
    Some(format!("{address}#{place}:~:text={asked}"))
}

/// The page's context menu, as Safari's: for a link, a picture, a sound or film, words chosen, a
/// field, or the page itself. Sonari does what it can itself (new tabs, searching, copying an
/// address); the rest is the engine's own command for it, when it offers one.
pub(super) fn page_context_menu(t: &'static SonariStrings, target: &MenuTarget, items: &[PageMenuItem], engine: &str, develop: bool, history: (bool, bool)) -> Builder {
    let mut b = Builder::default();
    // The engine's item `name`, wherever it sits in its menu.
    fn find<'a>(items: &'a [PageMenuItem], name: &str) -> Option<&'a PageMenuItem> {
        items.iter().find_map(|i| if i.name == name { Some(i) } else { find(&i.children, name) })
    }
    let none = GlassMenuIcon::None;
    let engine_item = |b: &mut Builder, label: &str, name: &str| {
        if let Some(item) = find(items, name) {
            b.item_with(label, none, None, Action::PageCommand(item.command), item.checked, item.enabled);
        }
    };
    let words = target.selection.as_deref().filter(|words| !words.trim().is_empty());
    let search = |b: &mut Builder, icon: GlassMenuIcon| {
        if let Some(words) = words {
            let line = words.split_whitespace().collect::<Vec<_>>().join(" ");
            // Numbers and signs are the same in every language.
            if words.chars().any(char::is_alphabetic) {
                let icon = if icon == none { none } else { WebIcon::Translate.into() };
                let text = Action::TranslateWords { text: words.to_string(), editable: target.editable };
                b.item(&fill(t.ctx_translate_words, &[&short(words, 24)]), icon, None, text);
            }
            b.item(&fill(t.ctx_search_with, &[&engine]), icon, None, Action::SearchFor(line)).separator();
        }
    };
    if target.editable {
        // What the engine puts before its editing items: a misspelt word's suggestions and
        // Add to Dictionary, in its own words.
        const EDITING: [&str; 8] = ["emoji", "undo", "redo", "cut", "copy", "paste", "pasteAndMatchStyle", "selectAll"];
        for item in items.iter().take_while(|i| !EDITING.contains(&i.name.as_str())) {
            if item.separator {
                b.separator();
            } else if !item.label.is_empty() && item.children.is_empty() {
                b.item_with(&item.label, GlassMenuIcon::None, None, Action::PageCommand(item.command), item.checked, item.enabled);
            }
        }
        // Where it hands none over, Windows' own.
        if let Some(words) = &target.spelt {
            for word in words {
                b.item(word, GlassMenuIcon::None, None, Action::Respell(word.clone()));
            }
            if words.is_empty() {
                b.item_with(t.ctx_no_guesses, GlassMenuIcon::None, None, Action::Respell(String::new()), false, false);
            }
        }
        b.separator();
        search(&mut b, none);
        engine_item(&mut b, t.ctx_cut, "cut");
        engine_item(&mut b, t.ctx_copy, "copy");
        engine_item(&mut b, t.ctx_paste, "paste");
        engine_item(&mut b, t.ctx_paste_plain, "pasteAndMatchStyle");
        engine_item(&mut b, t.ctx_select_all, "selectAll");
        b.separator();
        // On the Mac these are in the menu bar, which a window here does not have.
        for (label, name) in [(t.ctx_undo, "undo"), (t.ctx_redo, "redo")] {
            if find(items, name).is_some_and(|item| item.enabled) {
                engine_item(&mut b, label, name);
            }
        }
        b.separator();
        engine_item(&mut b, t.ctx_emoji, "emoji");
        b.separator();
    }
    if let Some(link) = &target.link {
        b.item(t.ctx_open_link_tab, none, None, Action::OpenLinkInTab(link.clone()))
            .item(t.ctx_open_link_window, none, None, Action::OpenLinkInWindow(link.clone()));
        target.places.open_in(&mut b, t, t.ctx_open_link_group, std::slice::from_ref(link));
        if target.halves {
            b.item(t.split_link, none, None, Action::Halves(Halving::Link(link.clone())));
        }
        b.separator();
        engine_item(&mut b, t.ctx_download_link, "saveLinkAs");
        b.item(t.fav_add_link, none, None, Action::Favorite(FavAction::AddLink { url: link.clone(), title: target.link_text.clone() }))
            .item(t.ctx_read_later, none, None, Action::ReadLater { url: link.clone(), title: target.link_text.clone() })
            .separator()
            .item(t.menu_copy_link, WebIcon::Link, None, Action::CopyText(link.clone()))
            .separator();
    }
    let covered = target.film.as_ref().is_some_and(|film| film.found.media.covered);
    if let Some(film) = &target.film {
        if covered {
            media_menu::beside(&mut b, t, film);
        } else {
            media_menu::lines(&mut b, t, film, |b| engine_item(b, t.ctx_save_media, "saveMediaAs"));
        }
        b.separator();
    }
    let source = target.source.as_ref();
    // An address that says something outside this page (not a `data:` or a `blob:` one).
    let hosted = source.filter(|s| s.starts_with("http"));
    match target.kind {
        TargetKind::Image => {
            if let Some(source) = source {
                b.item(t.ctx_open_image_tab, none, None, Action::OpenLinkInTab(source.clone()))
                    .item(t.ctx_open_image_window, none, None, Action::OpenLinkInWindow(source.clone()))
                    .separator();
            }
            engine_item(&mut b, t.ctx_save_image, "saveImageAs");
            if let Some(source) = source {
                b.item(t.ctx_desktop_image, none, None, Action::UsePicture(source.clone(), Want::Background))
                    .separator()
                    .item(t.ctx_copy_image_address, none, None, Action::CopyText(source.clone()));
            }
            engine_item(&mut b, t.ctx_copy_image, "copyImage");
            b.separator();
            if let Some(source) = source {
                b.item(t.ctx_lens, none, None, Action::UsePicture(source.clone(), Want::Lens));
            }
            if let Some(source) = hosted {
                b.item(t.ctx_email_image, none, None, Action::EmailAddress(source.clone()));
            }
            b.separator();
        }
        // One the page could not be asked about: what the engine can do itself.
        TargetKind::Media if target.film.is_none() => {
            engine_item(&mut b, t.ctx_loop, "loop");
            engine_item(&mut b, t.ctx_show_controls, "showAllControls");
            engine_item(&mut b, t.ctx_pip, "pictureInPicture");
            b.separator();
            engine_item(&mut b, t.ctx_save_media, "saveMediaAs");
            if let Some(source) = hosted {
                b.item(t.ctx_copy_media_address, none, None, Action::CopyText(source.clone()));
            }
            b.separator();
        }
        _ => {}
    }
    if let Some(words) = words.filter(|_| !target.editable) {
        search(&mut b, WebIcon::Lens.into());
        engine_item(&mut b, t.ctx_copy, "copy");
        if let Some(link) = highlight_link(&target.page, words) {
            b.item(t.ctx_copy_highlight, none, None, Action::CopyText(link));
        }
        b.separator();
    }
    // The page itself, when the click was on nothing else of it.
    let plain = target.link.is_none() && target.selection.is_none() && !target.editable && target.kind == TargetKind::Page && (covered || target.film.is_none());
    if plain {
        // Each is there only while there is somewhere to go.
        if history.0 {
            b.item(t.ctx_back, none, None, Action::PageBack);
        }
        if history.1 {
            b.item(t.ctx_forward, none, None, Action::PageForward);
        }
        if target.loading {
            b.item(t.do_stop, none, None, Action::Run(Command::Stop));
        } else {
            b.item(t.ctx_reload, none, None, Action::PageReload);
        }
        b.separator();
        if develop && !target.page.is_empty() {
            b.item(t.ctx_view_source, none, None, Action::ViewSource(target.page.clone()));
        }
        engine_item(&mut b, t.ctx_save_page, "saveAs");
        b.separator();
        // Where the engine can print there is Sonari's own sheet.
        if find(items, "print").is_some() {
            b.item(t.menu_print, WebIcon::Print, None, Action::Run(Command::Print));
        }
        // What Safari has in the page's own menu, or not at all.
        b.separator();
        if let Some(now) = &target.translate {
            now.first_line(&mut b, t, false);
        }
        if !target.page.is_empty() {
            whole_page(&mut b, t, target.capture);
        }
        hiding(&mut b, t, target.hides);
    }
    // Extensions' own items (an ad blocker's Block Element), under each one's name.
    b.separator();
    for item in items.iter().filter(|i| i.name == "extension" && !i.label.is_empty()) {
        if item.children.is_empty() {
            b.item_with(&item.label, GlassMenuIcon::None, None, Action::PageCommand(item.command), item.checked, item.enabled);
        } else {
            b.submenu(&item.label, GlassMenuIcon::None, |b| {
                for child in item.children.iter().filter(|c| !c.label.is_empty() || c.separator) {
                    if child.separator {
                        b.separator();
                    } else {
                        b.item_with(&child.label, GlassMenuIcon::None, None, Action::PageCommand(child.command), child.checked, child.enabled);
                    }
                }
            });
        }
    }
    if develop {
        b.separator();
        b.item(t.ctx_inspect, none, None, Action::Inspect(target.at.0, target.at.1));
    }
    // No doubled lines, none first or last.
    let mut tidy: Vec<GlassMenuEntry> = Vec::with_capacity(b.entries.len());
    for entry in b.entries.drain(..) {
        let line = matches!(entry, GlassMenuEntry::Separator);
        if line && (tidy.is_empty() || matches!(tidy.last(), Some(GlassMenuEntry::Separator))) {
            continue;
        }
        tidy.push(entry);
    }
    while matches!(tidy.last(), Some(GlassMenuEntry::Separator)) {
        tidy.pop();
    }
    b.entries = tidy;
    b
}

/// The menu of a field of Sonari's own, or of what is selected in it: its editing, and no more.
pub(super) fn own_field_menu(t: &SonariStrings, target: &MenuTarget, items: &[PageMenuItem]) -> Builder {
    let mut b = Builder::default();
    let rows: &[(&str, &str, WebIcon)] = if target.editable {
        &[
            (t.ctx_undo, "undo", WebIcon::Undo),
            (t.ctx_redo, "redo", WebIcon::Redo),
            ("", "", WebIcon::Undo),
            (t.ctx_cut, "cut", WebIcon::Cut),
            (t.ctx_copy, "copy", WebIcon::Copy),
            (t.ctx_paste, "paste", WebIcon::Paste),
            (t.ctx_select_all, "selectAll", WebIcon::SelectAll),
        ]
    } else if target.selection.is_some() {
        &[(t.ctx_copy, "copy", WebIcon::Copy)]
    } else {
        &[]
    };
    for (label, name, icon) in rows {
        if name.is_empty() {
            b.separator();
        } else if let Some(item) = items.iter().find(|item| item.name == *name) {
            let keys = (!item.shortcut.is_empty()).then_some(item.shortcut.as_str());
            b.item_with(label, *icon, keys, Action::PageCommand(item.command), false, item.enabled);
        }
    }
    b
}

/// A row of a page's `<select>` list: an option (with its index there), a group's name, or a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SelectRow {
    Option { label: String, index: i32, enabled: bool },
    Group(String),
    Line,
}

/// A page's `<select>` list, its chosen option ticked, as a menu of Sonari's own.
pub(super) fn select_menu(rows: &[SelectRow], chosen: i32) -> Builder {
    let mut b = Builder::default();
    for row in rows {
        match row {
            SelectRow::Option { label, index, enabled } => {
                let label = if label.trim().is_empty() { "\u{00A0}" } else { label.as_str() };
                b.item_with(label, GlassMenuIcon::None, None, Action::PickOption(*index), *index == chosen, *enabled);
            }
            SelectRow::Group(label) => b.entries.push(GlassMenuEntry::section(label.clone())),
            SelectRow::Line => {
                b.separator();
            }
        }
    }
    b
}

/// The menu of an app, on its bar: what is done to its page, and to it.
pub(super) fn app_menu(t: &'static SonariStrings, app: &WebApp, now: &PageNow, film: Option<&media_menu::Subject>) -> Builder {
    let mut b = Builder::default();
    let act = Action::App;
    reader_button(&mut b, t, now.page);
    b.item(t.menu_reload, WebIcon::Reload, keys(t, Command::Reload).as_deref(), Action::PageReload).item(t.app_home, WebIcon::Desktop, keys(t, Command::Home).as_deref(), act(AppAct::Home)).separator();
    for shortcut in &app.shortcuts {
        b.item(&shortcut.name, GlassMenuIcon::None, None, act(AppAct::At(shortcut.url.clone())));
    }
    b.separator();
    if matches!(now.page, Page::Can | Page::Open) {
        listening(&mut b, t, now);
    }
    if let Some(film) = film {
        media_menu::beside(&mut b, t, film);
        b.separator();
    }
    zooms(&mut b, t, now);
    b.item(t.reader_find, WebIcon::Find, keys(t, Command::Find).as_deref(), Action::Run(Command::Find)).item(t.menu_print, WebIcon::Print, keys(t, Command::Print).as_deref(), Action::Run(Command::Print));
    whole_page(&mut b, t, now.capture);
    translation(&mut b, t, now);
    hiding(&mut b, t, now.hides);
    if let Some((words, on)) = now.block {
        b.item_with(words, WebIcon::Shield, None, Action::TrackersHere, on, true);
    }
    b.item(t.reader_site, WebIcon::Sliders, None, Action::SiteSettings)
        .separator()
        .item(t.app_in_sonari, WebIcon::Open, None, act(AppAct::InSonari))
        .item(t.app_to_tab, WebIcon::TabsAdd, None, act(AppAct::ToTab))
        .separator()
        .item_with(t.app_on_top, WebIcon::Pin, None, act(AppAct::OnTop(!app.on_top)), app.on_top, true)
        .submenu(t.app_this, WebIcon::Gear, |b| {
            b.item_with(t.app_goes_on, WebIcon::Play, None, act(AppAct::GoesOn(!app.goes_on)), app.goes_on, true)
                .item_with(t.app_with_windows, WebIcon::Desktop, None, act(AppAct::WithWindows(!app.with_windows)), app.with_windows, true)
                .item_with(t.app_hide_bar, WebIcon::TopBar, None, act(AppAct::HidesBar(!app.hides_bar)), app.hides_bar, true)
                .separator()
                .item(t.app_options, WebIcon::Gear, None, act(AppAct::Options))
                .item(t.app_remove, WebIcon::Trash, None, act(AppAct::Remove));
        });
    if app.goes_on {
        // Closing it only takes its window away.
        b.separator().item(&fill(t.app_quit, &[&app.name]), WebIcon::Close, None, act(AppAct::Quit));
    }
    b
}

/// The rows of a page that may be an app: the ones there are of it, and one that makes another.
pub(super) fn app_rows(b: &mut Builder, t: &SonariStrings, apps: &[WebApp]) {
    for app in apps {
        b.item(&fill(t.app_open_in, &[&app.name]), WebIcon::Open, None, Action::App(AppAct::Open(app.id.clone())));
    }
    b.item(t.app_add, WebIcon::Desktop, None, Action::App(AppAct::Add));
}

/// The Share button's menu, in the window of an app with only what is of its page.
pub(super) fn share_menu(t: &SonariStrings, favorite: bool, in_reading_list: bool, apps: Option<&[WebApp]>) -> Builder {
    let mut b = Builder::default();
    if let Some(apps) = apps {
        app_rows(&mut b, t, apps);
        b.separator();
    }
    let fav = if favorite { t.menu_remove_favorite } else { t.menu_add_favorite };
    b.item(fav, if favorite { WebIcon::Trash } else { WebIcon::BookAdd }, keys(t, Command::AddFavorite).as_deref(), Action::ToggleFavorite)
        .item_with(t.menu_add_reading_list, WebIcon::Glasses, keys(t, Command::AddReadingList).as_deref(), Action::AddToReadingList, false, !in_reading_list)
        .separator()
        .item(t.menu_copy_link, WebIcon::Link, None, Action::CopyLink(0))
        .item(t.menu_email_link, WebIcon::Mail, None, Action::EmailLink);
    b
}

/// New Tab's menu (a right click on +): what the pages `closed` lately are called, the last one
/// first, to be opened again. Then the windows it can open, which on the Mac are in the menu bar.
pub(super) fn new_menu(t: &SonariStrings, closed: &[String], window_closed: bool) -> Builder {
    let (mut b, none) = (Builder::default(), GlassMenuIcon::None);
    b.section(if closed.is_empty() { t.menu_none_closed } else { t.start_recently_closed });
    for (n, title) in closed.iter().enumerate() {
        b.item(&short(title, 48), none, None, Action::ReopenNth(n));
    }
    b.separator();
    if window_closed {
        b.item(t.menu_reopen_window, none, None, Action::ReopenTab);
    }
    b.item(t.menu_new_window, none, None, Action::NewWindow).item(t.menu_new_private_window, none, None, Action::NewPrivateWindow);
    b
}

/// What can be done to a row of the sidebar or the Start Page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowKind {
    /// Where it is in the Reading List, and whether it was read.
    Reading(usize, bool),
    History,
    Other,
}

/// A file's menu, in the Downloads popover and on its page: what can be done with it as it is now.
pub(super) fn download_menu(t: &SonariStrings, d: &Download) -> Builder {
    let (mut b, none) = (Builder::default(), GlassMenuIcon::None);
    let there = d.state == DownloadState::Completed && !d.missing;
    let act = |part: Part| Action::Download(d.id, part);
    if there {
        b.item(t.download_open, none, None, act(Part::Open)).item(t.download_show, none, None, act(Part::Show));
    }
    if d.is_shared() {
        b.item(t.download_stop_sharing, none, None, act(Part::StopSharing));
    }
    if d.state == DownloadState::InProgress {
        b.item(t.download_pause, none, None, act(Part::Pause));
    } else if d.can_go_on() {
        b.item(t.download_resume, none, None, act(Part::Resume));
    }
    if !there && !d.is_active() && d.can_retry() {
        b.item(t.download_retry, none, None, act(Part::Retry));
    }
    if d.is_active() {
        b.item(t.download_cancel, none, None, act(Part::Cancel));
    }
    b.item_with(t.menu_copy_link, none, None, act(Part::Copy), false, d.can_retry());
    if d.is_active() {
        b.separator().item_with(t.download_open_done, none, None, act(Part::OpenDone), d.open_done, true);
    } else {
        b.item(t.download_remove, none, None, act(Part::Remove));
        if there {
            b.separator().item(t.download_trash, none, None, act(Part::Trash));
        }
    }
    b
}

/// The menu of a page in a list, as Safari's for each of its lists: a click opens it already, so
/// that is not in it.
pub(super) fn row_menu(t: &SonariStrings, url: &str, kind: RowKind, places: &Places) -> Builder {
    let (mut b, none) = (Builder::default(), GlassMenuIcon::None);
    let page = url.to_string();
    b.item(t.menu_open_new_tab, none, None, Action::Open { url: page.clone(), new_tab: true }).item(t.fav_open_window, none, None, Action::OpenLinkInWindow(page.clone()));
    if kind != RowKind::History {
        places.open_in(&mut b, t, t.open_in_group, std::slice::from_ref(&page));
    }
    b.separator();
    match kind {
        RowKind::Reading(n, read) => {
            b.item(if read { t.menu_mark_unread } else { t.menu_mark_read }, none, None, Action::MarkRead(n, !read))
                .item(t.menu_remove, none, None, Action::RemoveReading(n))
                .separator()
                .item(t.reading_clear, none, None, Action::Favorite(FavAction::ClearReading));
        }
        RowKind::History => {
            b.item(t.ctx_copy, none, None, Action::CopyText(page.clone())).item(t.menu_delete, none, None, Action::RemoveVisit(page));
        }
        RowKind::Other => {
            b.item(t.ctx_copy, none, None, Action::CopyText(page));
        }
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::Language;
    use shell_core::i18n::sonari_strings_in;
    use shell_core::sonari::Tabs;
    use shell_core::sonari::web_apps::Shortcut;

    #[test]
    fn menus_are_as_dark_as_the_window_whatever_makos_glass_is_fixed_to() {
        use shell_core::GlassMode;
        for style in GlassMode::ALL {
            let mut mako = Appearance::default();
            mako.glass.style = style;
            for dark in [false, true] {
                let theme = theme(mako, dark);
                assert_eq!(theme.mode.is_dark(), dark, "{style:?}");
                assert_eq!(theme.mode.is_dynamic(), matches!(style, GlassMode::DynamicLight | GlassMode::DynamicDark));
                assert_eq!(theme.accent, mako.accent);
            }
        }
    }

    #[test]
    fn a_row_opens_in_every_way_and_ends_in_no_line() {
        let t = sonari_strings_in(Language::PtBr);
        let page = || "https://a.com/".to_string();
        for (kind, rest) in [
            (RowKind::Other, vec![Action::CopyText(page())]),
            (RowKind::History, vec![Action::CopyText(page()), Action::RemoveVisit(page())]),
            (RowKind::Reading(3, false), vec![Action::MarkRead(3, true), Action::RemoveReading(3), Action::Favorite(FavAction::ClearReading)]),
            (RowKind::Reading(3, true), vec![Action::MarkRead(3, false), Action::RemoveReading(3), Action::Favorite(FavAction::ClearReading)]),
        ] {
            let menu = row_menu(t, &page(), kind, &Places::default());
            let mut wanted = vec![Action::Open { url: page(), new_tab: true }, Action::OpenLinkInWindow(page())];
            wanted.extend(rest);
            assert_eq!(menu.actions.iter().map(|(_, a)| a.clone()).collect::<Vec<_>>(), wanted, "{kind:?}");
            tidy(&menu);
        }
    }

    #[test]
    fn a_right_clicks_menu_has_no_keys_and_few_symbols_and_a_buttons_has_them_all() {
        let made = || {
            let mut b = Builder::default();
            b.item("a", WebIcon::Link, Some("Ctrl+L"), Action::NewTab)
                .item("b", WebIcon::Trash, Some("Del"), Action::NewWindow)
                .item("c", WebIcon::Copy, None, Action::NewPrivateWindow)
                .keep()
                .submenu("d", WebIcon::Folder, |b| {
                    b.item("e", WebIcon::Print, Some("Ctrl+P"), Action::CustomizeBar).item("f", WebIcon::Pin, None, Action::ShowFavorites);
                });
            b
        };
        fn told(entries: &[GlassMenuEntry]) -> Vec<(GlassMenuIcon, bool)> {
            entries
                .iter()
                .flat_map(|entry| match entry {
                    GlassMenuEntry::Item { icon, shortcut_text, .. } => vec![(*icon, shortcut_text.is_some())],
                    GlassMenuEntry::Submenu { icon, items, .. } => std::iter::once((*icon, false)).chain(told(items)).collect(),
                    _ => Vec::new(),
                })
                .collect()
        }
        let (web, none) = (GlassMenuIcon::Web, (GlassMenuIcon::None, false));
        let right = made().pending((0.0, 0.0), AnchorPlacement::Cursor);
        assert_eq!(told(&right.entries), [(web(WebIcon::Link), false), none, (web(WebIcon::Copy), false), none, (web(WebIcon::Print), false), none]);
        let button = made().pending((0.0, 0.0), AnchorPlacement::Balloon);
        let all = [(WebIcon::Link, true), (WebIcon::Trash, true), (WebIcon::Copy, false), (WebIcon::Folder, false), (WebIcon::Print, true), (WebIcon::Pin, false)];
        assert_eq!(told(&button.entries), all.map(|(icon, keys)| (web(icon), keys)));
    }

    #[test]
    fn the_plus_opens_again_what_was_closed_the_last_one_first() {
        let t = sonari_strings_in(Language::PtBr);
        let none = new_menu(t, &[], false);
        assert_eq!(labels(&none), [format!("[{}]", t.menu_none_closed), t.menu_new_window.into(), t.menu_new_private_window.into()]);
        let long = "Uma página com um nome bem comprido, que não cabe numa linha de menu".to_string();
        let menu = new_menu(t, &["Última".into(), long], true);
        let shown = labels(&menu);
        assert_eq!(shown[..2], [format!("[{}]", t.start_recently_closed), "Última".into()]);
        assert!(shown[2].ends_with('…') && shown[2].chars().count() <= 49, "{}", shown[2]);
        assert_eq!(menu.actions[..3].iter().map(|(_, a)| a.clone()).collect::<Vec<_>>(), [Action::ReopenNth(0), Action::ReopenNth(1), Action::ReopenTab]);
        tidy(&menu);
    }

    #[test]
    fn a_link_with_highlight_says_where_the_words_are() {
        let link = |page: &str, words: &str| highlight_link(page, words);
        assert_eq!(link("https://a.com/x", "  duas  palavras ").as_deref(), Some("https://a.com/x#:~:text=duas%20palavras"));
        assert_eq!(link("https://a.com/x#fim", "bem-vindo").as_deref(), Some("https://a.com/x#fim:~:text=bem%2Dvindo"));
        assert_eq!(link("https://a.com/x#:~:text=velho", "novo").as_deref(), Some("https://a.com/x#:~:text=novo"));
        let many = link("https://a.com/", "um dois três quatro cinco seis sete oito nove").unwrap();
        assert!(many.starts_with("https://a.com/#:~:text=um%20dois%20") && many.ends_with(",seis%20sete%20oito%20nove"), "{many}");
        assert_eq!(link("https://a.com/", "fim\ncomeço").as_deref().map(|l| l.matches(',').count()), Some(1), "two lines are told by their ends");
        assert_eq!((link("mako://start", "x"), link("https://a.com/", "  ")), (None, None));
    }

    #[test]
    fn a_files_menu_offers_what_it_can_do_now() {
        use shell_core::sonari::downloads::{Downloads, Stopped};
        use shell_core::sonari::settings::DownloadsKept;
        let t = sonari_strings_in(Language::PtBr);
        let mut list = Downloads::default();
        let id = list.start("https://a.com/a.dmg", "C:/dl/a.dmg", Some(100), 1);
        let parts = |list: &Downloads| {
            let menu = download_menu(t, list.get(id).unwrap());
            assert!(!matches!(menu.entries.first(), Some(GlassMenuEntry::Separator)) && !matches!(menu.entries.last(), Some(GlassMenuEntry::Separator)));
            menu.actions.iter().map(|(_, a)| if let Action::Download(n, part) = a { assert_eq!(*n, id); *part } else { panic!("{a:?}") }).collect::<Vec<_>>()
        };
        assert_eq!(parts(&list), [Part::Pause, Part::Cancel, Part::Copy, Part::OpenDone]);
        list.pause(id);
        assert_eq!(parts(&list), [Part::Resume, Part::Cancel, Part::Copy, Part::OpenDone]);
        list.interrupt(id, Stopped::Connection, true, 2);
        assert_eq!(parts(&list), [Part::Resume, Part::Retry, Part::Copy, Part::Remove]);
        list.finish(id, DownloadState::Canceled, 3, DownloadsKept::Manually);
        assert_eq!(parts(&list), [Part::Retry, Part::Copy, Part::Remove]);
        list.finish(id, DownloadState::Completed, 3, DownloadsKept::Manually);
        assert_eq!(parts(&list), [Part::Open, Part::Show, Part::Copy, Part::Remove, Part::Trash]);
        list.look_for_files(|_| false);
        assert_eq!(parts(&list), [Part::Retry, Part::Copy, Part::Remove]);
    }

    fn engine(name: &str, command: i32) -> PageMenuItem {
        PageMenuItem {
            name: name.into(),
            label: name.into(),
            command,
            enabled: true,
            checked: false,
            separator: false,
            shortcut: String::new(),
            children: Vec::new(),
        }
    }

    /// What the engine offers on any page: its own items, an extension's, More Tools.
    fn engine_menu(extra: &[(&str, i32)]) -> Vec<PageMenuItem> {
        let mut items: Vec<PageMenuItem> = extra.iter().map(|&(n, c)| engine(n, c)).collect();
        let mut blocker = engine("extension", 49000);
        blocker.label = "AdBlock".into();
        blocker.children = vec![engine("extension", 49001)];
        let mut more = engine("moreTools", 52890);
        more.children = vec![engine("share", 50460)];
        items.extend([blocker, more]);
        items
    }

    fn rows(b: &Builder) -> Vec<(String, bool, bool)> {
        b.entries
            .iter()
            .filter_map(|e| match e {
                GlassMenuEntry::Item { label, enabled, checked, .. } => Some((label.clone(), *enabled, *checked)),
                GlassMenuEntry::Submenu { label, .. } => Some((format!("{label} >"), true, false)),
                GlassMenuEntry::Choice { label, value, .. } => Some((format!("{label}: {value} >"), true, false)),
                GlassMenuEntry::Button { label, .. } => Some((format!("({label})"), true, false)),
                GlassMenuEntry::Section { label } | GlassMenuEntry::Heading { title: label, .. } => Some((format!("[{label}]"), false, false)),
                GlassMenuEntry::Separator => None,
            })
            .collect()
    }

    fn labels(b: &Builder) -> Vec<String> {
        rows(b).into_iter().map(|(l, _, _)| l).collect()
    }

    fn tidy(b: &Builder) {
        fn check(entries: &[GlassMenuEntry]) {
            let lines: Vec<bool> = entries.iter().map(|e| matches!(e, GlassMenuEntry::Separator)).collect();
            assert!(!lines.first().copied().unwrap_or(false) && !lines.last().copied().unwrap_or(false), "no line first or last");
            assert!(!lines.windows(2).any(|w| w[0] && w[1]), "no doubled line");
            entries.iter().filter_map(GlassMenuEntry::items).for_each(check);
        }
        check(&b.entries);
    }

    /// The rows of the submenu `label`, or of the menu itself.
    fn within<'a>(b: &'a Builder, label: Option<&str>) -> Vec<(&'a str, &'a Action, bool, bool)> {
        fn find<'a>(entries: &'a [GlassMenuEntry], name: &str) -> Option<&'a [GlassMenuEntry]> {
            entries.iter().find_map(|e| if e.label() == Some(name) { e.items() } else { find(e.items()?, name) })
        }
        let entries = match label {
            None => b.entries.as_slice(),
            Some(name) => find(&b.entries, name).unwrap_or_else(|| panic!("no {name}")),
        };
        let action = |id: u32| &b.actions.iter().find(|(n, _)| *n == id).expect("an action").1;
        entries
            .iter()
            .filter_map(|e| match e {
                GlassMenuEntry::Item { id, label, checked, enabled, .. } => Some((label.as_str(), action(*id), *checked, *enabled)),
                _ => None,
            })
            .collect()
    }

    /// What the lines of the submenu `label` say, or those of the menu itself.
    fn names(entries: &[GlassMenuEntry], label: Option<&str>) -> Vec<String> {
        let find = |name: &str| entries.iter().find(|e| e.label() == Some(name))?.items();
        let of = label.map_or(Some(entries), find).unwrap_or_else(|| panic!("no {label:?}"));
        of.iter()
            .filter_map(|e| match e {
                GlassMenuEntry::Item { label, .. } | GlassMenuEntry::Submenu { label, .. } | GlassMenuEntry::Choice { label, .. } => Some(label.clone()),
                _ => None,
            })
            .collect()
    }

    /// The menu was too long twice: whatever there is to do, it has Safari's few rows, and none of
    /// what is over is lost.
    #[test]
    fn the_pages_menu_has_safaris_few_rows() {
        let t = sonari_strings_in(Language::PtBr);
        let film = media_menu::sample_film();
        for page in [Page::Plain, Page::Can, Page::Open] {
            for (hides, film) in [(None, None), (Some(0), None), (Some(4), Some(&film))] {
                let now = PageNow { hides, ..page_now(page) };
                let b = page_menu(t, &now, film, &Some(Vec::new()));
                tidy(&b);
                let all = names(&b.entries, None);
                assert!(all.len() <= 7, "{page:?}: {all:?}");
                assert_eq!(all[all.len() - 4..], [t.bar_zoom, t.reader_find, t.reader_site, t.reader_more], "{page:?}");
                let button = match page {
                    Page::Can => Some(t.reader_show),
                    Page::Open => Some(t.reader_hide),
                    _ => None,
                };
                let first = b.entries.first().filter(|entry| matches!(entry, GlassMenuEntry::Button { .. }));
                assert_eq!(first.and_then(GlassMenuEntry::label), button, "the Reader is over all of it");
                assert!(!b.entries.iter().any(|entry| matches!(entry, GlassMenuEntry::Item { shortcut_text: Some(_), .. })), "no keys");
                let more = names(&b.entries, Some(t.reader_more));
                assert!(more.len() <= 11, "{page:?}: {more:?}");
                if hides.is_some() && page != Page::Open {
                    assert_eq!(all[0], t.hide_items, "it is the first, as in Safari");
                    let own = 1 + usize::from(hides > Some(0)) + usize::from(button.is_some());
                    assert_eq!(b.entries.iter().position(|entry| *entry == GlassMenuEntry::Separator), Some(own), "with a division of its own");
                }
                for action in [Action::Run(Command::Find), Action::Run(Command::Print), Action::Settings] {
                    assert_eq!(b.actions.iter().filter(|(_, a)| *a == action).count(), 1, "{page:?} {action:?}");
                }
            }
        }
        let own = names(&page_menu(t, &PageNow { develop: false, ..page_now(Page::Own) }, None, &None).entries, None);
        assert_eq!(own.len(), 7, "{own:?}");
    }

    fn page_now(page: Page) -> PageNow {
        let today = Today { now: 1_000_000, began: 900_000 };
        PageNow { page, zoom: 115, block: Some(("Block", true)), develop: true, today, ..PageNow::default() }
    }

    #[test]
    fn the_menu_of_an_app_ends_it_only_when_closing_it_does_not() {
        let t = sonari_strings_in(Language::EnUs);
        let mut app = super::super::app_prefs::sample().remove(1);
        app.shortcuts = vec![Shortcut { name: "New chat".into(), url: "https://conversas.example/new".into() }];
        let quits = |b: &Builder| b.actions.iter().any(|(_, action)| *action == Action::App(AppAct::Quit));
        for goes_on in [false, true] {
            app.goes_on = goes_on;
            let b = app_menu(t, &app, &page_now(Page::Can), None);
            tidy(&b);
            assert_eq!(quits(&b), goes_on);
            let said = labels(&b);
            assert!(said.iter().any(|row| row == "New chat"), "the site's own shortcuts are in it");
            assert_eq!(said.iter().any(|row| row == "Quit Conversas 2"), goes_on);
            assert!(!said.iter().any(|row| [t.menu_add_favorite, t.menu_new_tab, t.app_add].contains(&row.as_str())), "an app has no tabs and no Favorites");
        }
    }

    #[test]
    fn only_a_page_of_a_site_can_be_an_app() {
        let t = sonari_strings_in(Language::EnUs);
        let adds = |b: &Builder| b.actions.iter().any(|(_, action)| *action == Action::App(AppAct::Add));
        for (apps, can) in [(Some(Vec::new()), true), (Some(super::super::app_prefs::sample()), true), (None, false)] {
            for menu in [page_menu(t, &page_now(Page::Plain), None, &apps), share_menu(t, false, false, apps.as_deref())] {
                tidy(&menu);
                assert_eq!(adds(&menu), can);
            }
        }
    }

    #[test]
    fn the_pages_menu_is_one_menu_with_the_windows_own_in_a_submenu() {
        let t = sonari_strings_in(Language::EnUs);
        let b = page_menu(t, &page_now(Page::Plain), None, &Some(Vec::new()));
        tidy(&b);
        assert_eq!(
            labels(&b),
            [
                "Zoom: 115% >",
                t.reader_find,
                t.reader_site,
                "More Options >",
            ]
        );
        // What is for who makes sites is there for them alone.
        let common = page_menu(t, &PageNow { develop: false, ..page_now(Page::Plain) }, None, &Some(Vec::new()));
        assert!(!names(&common.entries, Some(t.reader_more)).contains(&t.menu_develop.to_string()));
        assert_eq!(names(&b.entries, Some(t.reader_more)), [t.menu_add_favorite, t.menu_add_reading_list, t.menu_save_print, t.menu_look, "Clear History", t.menu_develop, t.menu_extensions, t.menu_settings]);
        let acts = |label: &str| within(&b, Some(label)).iter().map(|row| row.1.clone()).collect::<Vec<_>>();
        assert_eq!(
            acts(t.menu_save_print),
            [Action::Run(Command::Print), Action::Run(Command::SaveAs), Action::Run(Command::PageImage), Action::Run(Command::PagePdf), Action::App(AppAct::Add)]
        );
        assert_eq!(
            acts(t.menu_look),
            [Action::ToggleSidebar, Action::ToggleFavoritesBar, Action::ToggleStatusBar, Action::ShowFavorites, Action::Run(Command::ShowDownloads), Action::PrivacyReport]
        );
        let develop = within(&b, Some(t.menu_develop));
        assert_eq!(
            develop.iter().map(|row| (row.0, row.1.clone())).collect::<Vec<_>>(),
            [
                ("Enter Responsive Design Mode", Action::Run(Command::Responsive)),
                ("Empty Caches", Action::EmptyCaches),
                ("Show Web Inspector", Action::Run(Command::WebInspector)),
                ("Show JavaScript Console", Action::Run(Command::Console)),
                ("Show Page Source", Action::Run(Command::PageSource)),
                ("Show Page Resources", Action::Run(Command::PageResources)),
                ("Start Timeline Recording", Action::Run(Command::RecordTimeline)),
                ("Start Element Selection", Action::Run(Command::PickElement)),
                ("Show Chromium Developer Tools", Action::EngineTools),
            ]
        );
        let agents = within(&b, Some(t.user_agent));
        assert_eq!(agents.iter().filter(|row| row.2).map(|row| row.1.clone()).collect::<Vec<_>>(), [Action::SayItIs(UserAgent::Default)]);
        assert_eq!(agents.len(), UserAgent::ALL.len());
        let open = page_menu(t, &PageNow { inspected: true, ..page_now(Page::Plain) }, None, &None);
        assert_eq!(within(&open, Some(t.menu_develop))[2].0, "Close Web Inspector");
        let recording = page_menu(t, &PageNow { recorded: true, ..page_now(Page::Plain) }, None, &None);
        assert_eq!(within(&recording, Some(t.menu_develop))[6].0, "Stop Timeline Recording");
        let small = page_menu(t, &PageNow { responsive: true, ..page_now(Page::Plain) }, None, &None);
        assert_eq!(within(&small, Some(t.menu_develop))[0].0, "Exit Responsive Design Mode");
        // How much goes is chosen there and then, and all of it is the last.
        let history: Vec<Action> = within(&b, Some("Clear History")).iter().map(|row| row.1.clone()).collect();
        assert_eq!(history, [Action::ClearHistorySince(996_400), Action::ClearHistorySince(900_000), Action::ClearHistorySince(813_600), Action::ClearHistory]);
        // Only the zoom it has is ticked.
        let zooms = within(&b, Some(t.bar_zoom));
        assert_eq!(zooms.iter().filter(|row| row.2).map(|row| row.1).collect::<Vec<_>>(), [&Action::ZoomTo(115)]);
        assert_eq!(zooms.len(), ZOOM_STEPS.len());
    }

    #[test]
    fn the_pages_menu_offers_what_there_is_to_do_now() {
        let t = sonari_strings_in(Language::PtBr);
        let has = |now: &PageNow, action: Action| page_menu(t, now, None, &Some(Vec::new())).actions.iter().any(|(_, a)| *a == action);
        let of_a_page = [Action::Run(Command::Find), Action::Run(Command::Print), Action::ToggleFavorite, Action::SiteSettings];
        for action in of_a_page {
            assert!(has(&page_now(Page::Plain), action.clone()) && has(&page_now(Page::Can), action.clone()) && !has(&page_now(Page::Own), action.clone()), "{action:?}");
        }
        // The Reader only where there is an article, and out of it again.
        let reader = Action::Run(Command::Reader);
        assert!(!has(&page_now(Page::Plain), reader.clone()) && !has(&page_now(Page::Own), reader.clone()));
        assert!(has(&page_now(Page::Can), reader.clone()) && has(&page_now(Page::Open), reader));
        for page in [Page::Own, Page::Plain, Page::Can, Page::Open] {
            for action in [Action::ToggleSidebar, Action::ShowFavorites, Action::ClearHistory, Action::PrivacyReport, Action::Settings] {
                assert!(has(&page_now(page), action.clone()), "{page:?} {action:?}");
            }
        }
        for page in [Page::Own, Page::Plain, Page::Can, Page::Open] {
            let now = page_now(page);
            tidy(&page_menu(t, &now, None, &Some(Vec::new())));
            // A new version is offered first, and only once it is ready.
            assert!(!has(&now, Action::RestartToUpdate));
            let ready = page_menu(t, &PageNow { update: true, ..now }, None, &Some(Vec::new()));
            let first = usize::from(matches!(page, Page::Can | Page::Open));
            assert_eq!(ready.actions[first].1, Action::RestartToUpdate, "right under the button");
        }
        let less = PageNow { develop: false, kept: true, favorite: true, ..page_now(Page::Plain) };
        assert!(!has(&less, Action::Run(Command::WebInspector)));
        // It is in the Reading List already, and can leave the favorites.
        let rows = page_menu(t, &less, None, &Some(Vec::new()));
        let rows = within(&rows, Some(t.reader_more));
        assert!(rows.iter().any(|row| *row.1 == Action::AddToReadingList && !row.3));
        assert!(rows.iter().any(|row| *row.1 == Action::ToggleFavorite && row.0 == t.menu_remove_favorite));
    }

    #[test]
    fn what_is_in_the_way_can_be_hidden_where_it_can_and_shown_again_once_something_is() {
        let t = sonari_strings_in(Language::PtBr);
        let app = super::super::app_prefs::sample().remove(0);
        let target = |hides| MenuTarget { page: "https://a.com/".into(), hides, ..MenuTarget::default() };
        for (hides, hide, show) in [(None, false, false), (Some(0), true, false), (Some(3), true, true)] {
            let now = PageNow { hides, ..page_now(Page::Plain) };
            let menus = [page_menu(t, &now, None, &None), app_menu(t, &app, &now, None), page_context_menu(t, &target(hides), &[], "Google", false, (true, true))];
            for menu in menus {
                tidy(&menu);
                let has = |wanted: Action| menu.actions.iter().any(|(_, action)| *action == wanted);
                assert_eq!((has(Action::HideItems), has(Action::ShowHidden)), (hide, show), "{hides:?}");
                assert_eq!(labels(&menu).contains(&"Mostrar Itens Escondidos (3)".to_string()), show);
            }
        }
        // On a link or a picture the menu is about that.
        let link = MenuTarget { link: Some("https://a.com/x".into()), ..target(Some(3)) };
        assert!(!page_context_menu(t, &link, &[], "Google", false, (true, true)).actions.iter().any(|(_, action)| *action == Action::HideItems));
    }

    #[test]
    fn a_page_being_read_has_the_readers_paper_letters_and_zoom_in_every_language() {
        for lang in Language::ALL {
            let t = sonari_strings_in(lang);
            let now = PageNow { paper: ReaderTheme::Gray, letters: ReaderFont::Georgia, ..page_now(Page::Open) };
            let b = page_menu(t, &now, None, &Some(Vec::new()));
            let ticked = |label: &str| within(&b, Some(label)).iter().filter(|row| row.2).map(|row| row.1.clone()).collect::<Vec<_>>();
            assert_eq!(ticked(t.reader_theme), [Action::ReadOn(ReaderTheme::Gray)]);
            assert_eq!(ticked(t.reader_font), [Action::ReadIn(ReaderFont::Georgia)]);
            assert_eq!(ticked(t.bar_zoom), [Action::ZoomTo(115)]);
            assert_eq!(within(&b, Some(t.reader_theme)).len(), 4);
            // A submenu does not say that it asks something more.
            let page = page_menu(t, &page_now(Page::Plain), None, &Some(Vec::new()));
            let submenus = page.entries.iter().filter(|e| e.items().is_some());
            assert!(submenus.filter_map(GlassMenuEntry::label).all(|label| !label.ends_with(['…', ' ', '\u{a0}'])), "{lang:?}");
        }
    }

    #[test]
    fn a_link_opens_in_a_new_tab_or_window_and_is_kept_or_copied() {
        let t = sonari_strings_in(Language::PtBr);
        let target = MenuTarget {
            link: Some("https://a.com/x".into()),
            link_text: "X".into(),
            page: "https://a.com/".into(),
            ..MenuTarget::default()
        };
        let items = engine_menu(&[("openLinkInNewWindow", 50101), ("saveLinkAs", 50103), ("copyLinkLocation", 50104)]);
        let b = page_context_menu(t, &target, &items, "Google", false, (true, false));
        let shown = labels(&b);
        for want in [t.ctx_open_link_tab, t.ctx_open_link_window, t.ctx_download_link, t.ctx_read_later, t.menu_copy_link] {
            assert!(shown.iter().any(|l| l == want), "{want} in {shown:?}");
        }
        assert!(shown.contains(&"AdBlock >".to_string()), "an extension's items stay, under its name");
        assert!(!shown.iter().any(|l| l == t.ctx_back || l == "moreTools >"), "no page items, no More Tools: {shown:?}");
        let menu = b.pending((0.0, 0.0), AnchorPlacement::Cursor);
        assert!(menu.actions.iter().any(|(_, a)| *a == Action::OpenLinkInTab("https://a.com/x".into())));
        assert!(menu.actions.iter().any(|(_, a)| *a == Action::PageCommand(50103)), "Download Linked File is the engine's");
    }

    #[test]
    fn the_page_itself_goes_back_reloads_saves_prints_and_shows_its_source() {
        let t = sonari_strings_in(Language::EnUs);
        let target = MenuTarget { page: "https://a.com/".into(), ..MenuTarget::default() };
        let items = engine_menu(&[("back", 33000), ("forward", 33001), ("reload", 33002), ("saveAs", 35004), ("print", 35003), ("inspectElement", 1)]);
        let b = page_context_menu(t, &target, &items, "Google", false, (true, false));
        let r = rows(&b);
        assert_eq!(r[0], (t.ctx_back.to_string(), true, false));
        assert_eq!(r[1], (t.ctx_reload.to_string(), true, false), "nothing ahead: there is no Forward");
        let shown = labels(&b);
        assert_eq!(shown[2..6], [t.ctx_save_page, t.menu_print, t.page_image, t.page_pdf]);
        assert!(!shown.iter().any(|l| l == t.ctx_inspect || l == t.ctx_view_source), "only with Develop shown");
        let develop = page_context_menu(t, &target, &items, "Google", true, (true, true));
        assert_eq!(labels(&develop)[..5], [t.ctx_back, t.ctx_forward, t.ctx_reload, t.ctx_view_source, t.ctx_save_page]);
        assert!(labels(&develop).iter().any(|l| l == t.ctx_inspect));
        let loading = MenuTarget { loading: true, ..target };
        let loading = page_context_menu(t, &loading, &items, "Google", false, (false, false));
        assert_eq!((labels(&loading)[0].as_str(), &loading.actions[0].1), (t.do_stop, &Action::Run(Command::Stop)));
        tidy(&b);
        tidy(&develop);
    }

    #[test]
    fn a_picture_can_be_opened_kept_copied_looked_up_and_put_on_the_desktop() {
        let t = sonari_strings_in(Language::EnUs);
        let items = engine_menu(&[("saveImageAs", 50120), ("copyImage", 50122), ("copyImageLocation", 50121)]);
        let inline = MenuTarget { kind: TargetKind::Image, source: Some("data:image/png;base64,AAAA".into()), ..MenuTarget::default() };
        let menu = page_context_menu(t, &inline, &items, "Google", false, (false, false));
        tidy(&menu);
        let shown = labels(&menu);
        // A search's pictures come as `data:` ones: they have everything but the e-mail.
        assert_eq!(
            shown[..7],
            [t.ctx_open_image_tab, t.ctx_open_image_window, t.ctx_save_image, t.ctx_desktop_image, t.ctx_copy_image_address, t.ctx_copy_image, t.ctx_lens]
        );
        assert!(!shown.iter().any(|l| l == t.ctx_email_image), "{shown:?}");
        let hosted = MenuTarget { source: Some("https://a.com/p.png".into()), ..inline };
        let menu = page_context_menu(t, &hosted, &items, "Google", false, (false, false));
        assert!(labels(&menu).iter().any(|l| l == t.ctx_email_image));
        let menu = menu.pending((0.0, 0.0), AnchorPlacement::Cursor);
        assert!(menu.actions.iter().any(|(_, a)| *a == Action::UsePicture("https://a.com/p.png".into(), Want::Lens)));
    }

    #[test]
    fn chosen_words_are_copied_or_searched_with_the_engine_in_use() {
        let t = sonari_strings_in(Language::EnUs);
        let words = "Palavras   escolhidas para buscar na web pelo menu";
        let target = MenuTarget { kind: TargetKind::Text, selection: Some(words.into()), page: "https://a.com/".into(), ..MenuTarget::default() };
        let b = page_context_menu(t, &target, &engine_menu(&[("copy", 50150)]), "DuckDuckGo", false, (false, false));
        let shown = labels(&b);
        assert_eq!(shown[..2], [fill(t.ctx_translate_words, &[&"Palavras escolhidas para…"]), fill(t.ctx_search_with, &[&"DuckDuckGo"])]);
        assert_eq!(shown[2..4], [t.ctx_copy, t.ctx_copy_highlight]);
        let menu = b.pending((0.0, 0.0), AnchorPlacement::Cursor);
        let whole = "Palavras escolhidas para buscar na web pelo menu".to_string();
        assert!(menu.actions.iter().any(|(_, a)| *a == Action::SearchFor(whole.clone())), "the whole words are searched");
        assert!(menu.actions.iter().any(|(_, a)| *a == Action::TranslateWords { text: words.into(), editable: false }), "and translated as they are");
        let numbers = MenuTarget { selection: Some("1 234,50 %".into()), ..target };
        let b = page_context_menu(t, &numbers, &[], "Google", false, (false, false));
        assert!(labels(&b)[0].contains("Google"), "a number is one in every language");
    }

    #[test]
    fn a_misspelt_word_has_what_it_could_be_first() {
        let t = sonari_strings_in(Language::PtBr);
        let target = |spelt| MenuTarget { editable: true, selection: Some("incrivel".into()), spelt, ..MenuTarget::default() };
        let items = engine_menu(&[("emoji", 50220), ("cut", 50151), ("copy", 50150), ("paste", 50152)]);
        let menu = |spelt| page_context_menu(t, &target(spelt), &items, "Google", false, (false, false));
        let b = menu(Some(vec!["incrível".into(), "incríveis".into()]));
        tidy(&b);
        assert_eq!(labels(&b)[..2], ["incrível".to_string(), "incríveis".into()]);
        assert!(labels(&b)[2].contains("incrivel") && labels(&b)[3].contains("Google") && labels(&b)[4] == t.ctx_cut);
        let b = b.pending((0.0, 0.0), AnchorPlacement::Cursor);
        assert!(b.actions.iter().any(|(_, a)| *a == Action::Respell("incrível".into())));
        assert_eq!(rows(&menu(Some(Vec::new())))[0], (t.ctx_no_guesses.to_string(), false, false), "said, and not to be chosen");
        assert!(labels(&menu(None))[0].contains("incrivel"), "a word that is right has none");
    }

    #[test]
    fn a_field_puts_the_spelling_first_then_editing() {
        let t = sonari_strings_in(Language::EnUs);
        let target = MenuTarget { editable: true, ..MenuTarget::default() };
        let mut suggestion = engine("other", 41000);
        suggestion.label = "Gato".into();
        let mut items = vec![suggestion];
        items.extend(engine_menu(&[("emoji", 50220), ("undo", 50154), ("redo", 50155), ("cut", 50151), ("copy", 50150), ("paste", 50152), ("selectAll", 50156)]));
        let b = page_context_menu(t, &target, &items, "Google", false, (false, false));
        let shown = labels(&b);
        assert_eq!(shown[0], "Gato");
        assert_eq!(shown[1..8], [t.ctx_cut, t.ctx_copy, t.ctx_paste, t.ctx_select_all, t.ctx_undo, t.ctx_redo, t.ctx_emoji]);
        tidy(&b);
        items.iter_mut().filter(|item| item.name == "undo" || item.name == "redo").for_each(|item| item.enabled = false);
        let shown = labels(&page_context_menu(t, &target, &items, "Google", false, (false, false)));
        assert!(!shown.iter().any(|l| l == t.ctx_undo || l == t.ctx_redo), "nothing to undo: they are not there");
    }

    #[test]
    fn a_select_list_ticks_its_choice_and_keeps_groups_and_lines() {
        let rows_in = vec![
            SelectRow::Option { label: "Maçã".into(), index: 0, enabled: true },
            SelectRow::Option { label: "Banana".into(), index: 1, enabled: true },
            SelectRow::Option { label: "Caju".into(), index: 2, enabled: false },
            SelectRow::Line,
            SelectRow::Group("Cítricas".into()),
            SelectRow::Option { label: " ".into(), index: 3, enabled: true },
        ];
        let b = select_menu(&rows_in, 1);
        assert_eq!(
            rows(&b),
            vec![
                ("Maçã".to_string(), true, false),
                ("Banana".to_string(), true, true),
                ("Caju".to_string(), false, false),
                ("[Cítricas]".to_string(), false, false),
                ("\u{00A0}".to_string(), true, false),
            ]
        );
        let menu = b.pending((0.0, 0.0), AnchorPlacement::BelowLeft);
        assert!(menu.actions.iter().any(|(_, a)| *a == Action::PickOption(3)));
    }

    #[test]
    fn a_tab_menu_offers_what_the_tab_can_do() {
        let t = sonari_strings_in(Language::EnUs);
        let mut tabs = Tabs::new();
        let id = tabs.open("https://a.com", true);
        let tab = tabs.get(id).unwrap();
        let menu = tab_menu(t, tab, &Around::default()).pending((0.0, 0.0), AnchorPlacement::Cursor);
        // Every line, those under "More" too.
        fn flat(entries: &[GlassMenuEntry]) -> Vec<&GlassMenuEntry> {
            entries.iter().flat_map(|e| if let GlassMenuEntry::Submenu { items, .. } = e { flat(items) } else { vec![e] }).collect()
        }
        // Safari's own, what has to do with two pages, and "More".
        let glance = |halves: Halved| {
            let menu = tab_menu(t, tab, &Around { halves, ..Around::default() }).pending((0.0, 0.0), AnchorPlacement::Cursor);
            menu.entries.iter().filter(|e| !matches!(e, GlassMenuEntry::Separator)).count()
        };
        assert_eq!([Halved::Never, Halved::Front, Halved::Back, Halved::Paired].map(glance), [8, 9, 9, 10]);
        let first: Vec<&str> = menu.entries.iter().filter_map(GlassMenuEntry::label).take(7).collect();
        assert_eq!(first, [t.menu_pin, t.menu_duplicate, t.menu_close_tab, t.menu_close_others, t.menu_close_right, t.menu_tab_to_window, t.menu_copy_link]);
        let below = tab_menu(t, tab, &Around { below: true, ..Around::default() });
        assert!(super::tests::labels(&below).contains(&t.menu_close_below.to_string()), "in the sidebar the next ones are below");
        let labels: Vec<&str> = flat(&menu.entries)
            .into_iter()
            .filter_map(|e| match e {
                GlassMenuEntry::Item { label, .. } => Some(label.as_str()),
                _ => None,
            })
            .collect();
        assert!(labels.contains(&t.menu_pin));
        let enabled = |around: &Around, action: Action| {
            let menu = tab_menu(t, tab, around).pending((0.0, 0.0), AnchorPlacement::Cursor);
            let id = menu.actions.iter().find(|(_, a)| *a == action).unwrap().0;
            flat(&menu.entries).into_iter().any(|e| matches!(e, GlassMenuEntry::Item { id: i, enabled: true, .. } if *i == id))
        };
        // Alone in the only window, it has nowhere to go and nothing to call.
        assert!(!enabled(&Around::default(), Action::MoveToNewWindow(id)) && !enabled(&Around::default(), Action::MergeWindows));
        let around = Around { can_leave: true, can_merge: true, ..Around::default() };
        assert!(enabled(&around, Action::MoveToNewWindow(id)) && enabled(&around, Action::MergeWindows));
        assert!(!labels.contains(&t.menu_mute), "no sound, nothing to mute");
        // What there is to do about two pages side by side goes by how the tab stands.
        let halves = |halves: Halved| {
            let menu = tab_menu(t, tab, &Around { halves, ..Around::default() }).pending((0.0, 0.0), AnchorPlacement::Cursor);
            menu.actions.into_iter().filter_map(|(_, action)| if let Action::Halves(asked) = action { Some(asked) } else { None }).collect::<Vec<_>>()
        };
        assert_eq!(halves(Halved::Never), []);
        assert_eq!(halves(Halved::Front), [Halving::Divide]);
        assert_eq!(halves(Halved::Back), [Halving::Beside(id)]);
        assert_eq!(halves(Halved::Paired), [Halving::Swap(id), Halving::Part(id)]);
        let close = menu.actions.iter().find(|(_, a)| *a == Action::CloseTab(id)).unwrap().0;
        assert_eq!(menu.resolve(close), Some(Action::CloseTab(id)));
        assert_eq!(menu.resolve(999), None);
        assert!(
            !matches!(menu.entries.first(), Some(GlassMenuEntry::Separator)),
            "no separator first"
        );
    }

    /// Pictures of the menus' lines with their symbols, for the eye: the glass is not there. Run by
    /// hand with `MAKO_SETTINGS_SNAPSHOT_DIR` set.
    #[test]
    #[ignore = "writes pictures"]
    fn sonari_menus_snapshot() {
        use crate::sonari::menu_marks::{Weight, mask, room};
        use mako_ui::canvas::Canvas;
        use mako_ui::color::with_alpha;
        use mako_ui::geom::RectF;
        use mako_ui::text::{FontFace, TextEngine};
        use shell_core::sonari::downloads::Downloads;
        let Some(dir) = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR").map(std::path::PathBuf::from) else {
            return;
        };
        let t = sonari_strings_in(Language::PtBr);
        let mut tabs = Tabs::new();
        let id = tabs.open("https://a.com", true);
        let around = Around { others: true, right: true, stacked: true, can_leave: true, can_merge: true, halves: Halved::Paired, ..Default::default() };
        let page = || "https://a.com/".to_string();
        let link = MenuTarget { link: Some("https://a.com/x".into()), link_text: "X".into(), page: page(), ..Default::default() };
        let picture = MenuTarget { source: Some("https://a.com/x.png".into()), kind: TargetKind::Image, page: page(), ..Default::default() };
        let plain = MenuTarget { page: page(), hides: Some(0), ..Default::default() };
        let words = MenuTarget { editable: true, selection: Some("uma busca".into()), page: page(), ..Default::default() };
        let mut list = Downloads::default();
        let file = list.start("https://a.com/a.dmg", "C:/dl/a.dmg", Some(100), 1);
        let edits = engine_menu(&[("emoji", 1), ("undo", 2), ("redo", 3), ("cut", 4), ("copy", 5), ("paste", 6), ("selectAll", 7)]);
        let now = |page: Page| PageNow { page, zoom: 100, block: Some((t.privacy_block_here, true)), update: true, develop: true, hides: Some(2), ..Default::default() };
        let menus = [
            page_menu(t, &now(Page::Can), None, &Some(Vec::new())),
            page_menu(t, &now(Page::Open), None, &Some(Vec::new())),
            page_menu(t, &now(Page::Own), None, &Some(Vec::new())),
            tab_menu(t, tabs.get(id).unwrap(), &around),
            new_menu(t, &["Exemplo".into(), "Outra página".into()], true),
            share_menu(t, false, false, Some(&super::super::app_prefs::sample()[..2])),
            page_context_menu(t, &link, &engine_menu(&[("saveLinkAs", 1)]), "Google", false, (true, false)),
            page_context_menu(t, &picture, &engine_menu(&[("saveImageAs", 1), ("copyImage", 2)]), "Google", false, (true, false)),
            page_context_menu(t, &plain, &engine_menu(&[("saveAs", 1), ("print", 2), ("inspectElement", 3)]), "Google", true, (true, false)),
            page_context_menu(t, &words, &edits, "Google", false, (true, false)),
            download_menu(t, list.get(file).unwrap()),
            row_menu(t, "https://a.com/", RowKind::Reading(0, false), &Places::default()),
            app_menu(t, &WebApp { shortcuts: vec![Shortcut { name: "Nova conversa".into(), url: page() }], ..super::super::app_prefs::sample().remove(0) }, &now(Page::Can), None),
        ];
        let fonts = shell_ports::FontSourcePort::load_ui_fonts(&crate::finder_fonts::Win32FontSource);
        let mut text = TextEngine::from_system_fonts(&fonts);
        for (name, dark, s) in [("light", false, 1.0f32), ("dark", true, 1.0), ("light2x", false, 2.0)] {
            let (ink, paper, behind) = if dark { (0xFF_ECECECu32, super::super::material::CARD, super::super::material::GROUND) } else { (0xFF_252525, 0xFF_F6F6F6, 0xFF_C9D5D3) };
            let (across, down) = (318.0 * s, 470.0 * s);
            let (w, h) = ((across * 3.0) as usize, (down * 5.0) as usize);
            let mut px = vec![behind; w * h];
            let mut canvas = Canvas::new(&mut px, w, h);
            for (n, menu) in menus.iter().enumerate() {
                let (left, top) = ((n % 3) as f32 * across + 8.0 * s, (n / 3) as f32 * down + 8.0 * s);
                let tall = |entry: &GlassMenuEntry| if matches!(entry, GlassMenuEntry::Separator) { 11.0 * s } else { 28.0 * s };
                let height: f32 = menu.entries.iter().map(tall).sum();
                canvas.fill_rounded_rect(RectF::new(left, top, across - 16.0 * s, height + 10.0 * s), 14.0 * s, paper);
                let mut y = top + 5.0 * s;
                for entry in &menu.entries {
                    let (label, icon, keys, enabled) = match entry {
                        GlassMenuEntry::Item { label, icon, shortcut_text, enabled, .. } => (label, *icon, shortcut_text.clone(), *enabled),
                        GlassMenuEntry::Submenu { label, icon, .. } => (label, *icon, Some("›".to_string()), true),
                        GlassMenuEntry::Choice { label, icon, value, .. } => (label, *icon, Some(value.clone()), true),
                        GlassMenuEntry::Button { label, icon, .. } => (label, *icon, None, true),
                        GlassMenuEntry::Section { label } | GlassMenuEntry::Heading { title: label, .. } => (label, GlassMenuIcon::None, None, false),
                        GlassMenuEntry::Separator => {
                            canvas.fill_rect(RectF::new(left + 14.0 * s, y + 5.0 * s, across - 44.0 * s, s), with_alpha(ink, 0.15));
                            y += tall(entry);
                            continue;
                        }
                    };
                    let ink = if enabled { ink } else { with_alpha(ink, 0.35) };
                    if let GlassMenuIcon::Web(icon) = icon {
                        let side = room(s);
                        let at = |middle: f32| (middle - side as f32 * 0.5).round() as i32;
                        canvas.blit_alpha_mask(&mask(icon, Weight::Menu, s), side, side, at(left + 20.0 * s), at(y + 14.0 * s), ink);
                    }
                    text.draw_text_in_rect(&mut canvas, label, RectF::new(left + 34.0 * s, y, across - 60.0 * s, 28.0 * s), FontFace::Regular, 13.0 * s, ink);
                    if let Some(keys) = keys {
                        let wide = text.measure_width(&keys, FontFace::Regular, 12.0 * s);
                        let at = RectF::new(left + across - 30.0 * s - wide, y, wide + 8.0 * s, 28.0 * s);
                        text.draw_text_in_rect(&mut canvas, &keys, at, FontFace::Regular, 12.0 * s, with_alpha(ink, 0.45));
                    }
                    y += tall(entry);
                }
            }
            let rgb: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            std::fs::write(dir.join(format!("menus-{name}.png")), crate::test_png::encode_png(w as u32, h as u32, &rgb)).unwrap();
        }
    }
}
