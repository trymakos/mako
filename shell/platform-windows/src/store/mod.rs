//! Mako Store (`mako-store.exe`): the apps of the Microsoft Store and of winget in one window, to
//! get, to update, to open and to take out.

mod held;
mod icons;
mod menus;
mod page;
mod parcel;
mod passing;
mod pictures;
mod scene;
#[cfg(test)]
mod snapshots;
#[cfg(test)]
pub(crate) use snapshots::run_filmed;
mod sources;
#[cfg(test)]
mod tests;
mod worker;

use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use mako_chrome::{ChromeAction, ChromeAnimation, ChromeHitTarget};
use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::geom::{RectF, inflate};
use mako_ui::motion::{SmoothScroller, bezier};
use mako_ui::tokens::ThemeTokens;
use mako_ui::widgets::chrome::{Lights, NavButton};
use mako_ui::widgets::state::{Key, PageHistory};
use mako_ui::widgets::text_field::{Clipboard, FieldEvent, TextField};
use shell_core::app_menus::AppMenu;
use shell_core::i18n::{Language, StoreStrings, store_strings};
use shell_core::{Appearance, DockConfig, MonitorMetrics, MovedPixels, ScreenRect};
use shell_ipc::StoreMessage;
use shell_ports::{FontFaceSlot, FontSourcePort, PortError, SystemFonts};
use store_core::{AppId, ButtonFace, Price, Shelves, Shop, Source, Work};
use store_winget::Failure;

#[cfg(test)]
pub(crate) use self::menus::ROW;
use self::menus::{Command, Modal};
use self::page::{Act, Ask, Found, Inputs, Page, Piece, Route, SIDEBAR, What, story_side};
use self::passing::Passing;
use self::pictures::{Pictures, Want};
use self::scene::{Frame, Scene, Spot, TABS, TOOLBAR, View};
use self::sources::Answer;
use self::worker::{Deed, Fetch, Job, Told, Worker};
use crate::app_kit::clipboard::SystemClipboard;
use crate::app_kit::damage::Damage;
use crate::app_kit::input::{system_prefers_reduced_motion, to_ui_key, to_ui_modifiers};
use crate::app_kit::wallpaper::WallpaperProbe;
use crate::app_menus::Actions;
use crate::app_window::{
    AppWakeHandle, AppWindowConfig, AppWindowEvent, AppWindowHandler, MakoAppWindow, ModalTask, WinCursor, WinModifiers,
    windows_apps_use_dark_theme,
};
use crate::dpi::pointer_monitor_metrics;
use crate::finder_fonts::Win32FontSource;
use crate::finder_ipc::StoreIpcServer;
use crate::finder_window::MenuCapture;
use crate::settings::{default_dock_config_path, dock_config_path};
use crate::{all_monitors_metrics, system_ui_language};

const DEFAULT_SIZE: (f32, f32) = (1081.0, 663.0);
const PREFS: &str = "mako_store.json";
const PRESENT_ATTEMPTS: u8 = 3;
/// One question may ask for an app that is gone; so many in a row are the internet.
const UNREACHABLE: usize = 4;
const WHEEL_STEP: f32 = 90.0;
/// After the sidebar's rows and "Your Apps": what was searched for.
const MINE: usize = TABS;
const SEARCH: usize = TABS + 1;
/// How long a shelf takes to turn, the toolbar's name to come, and a button to become a ring.
const TURN: f32 = 0.4;
const NAMING: f32 = 0.22;
const RINGING: f32 = 0.25;
/// Once round.
const ROUND: f32 = 0.9;

/// The sources' own names, the same in every language.
const STORE: &str = "Microsoft Store";
const WINGET: &str = "winget";

/// What an app's button says.
fn label(face: &ButtonFace, words: &StoreStrings) -> String {
    match face {
        ButtonFace::Get => words.get.to_string(),
        ButtonFace::Costs(price) => price.clone(),
        ButtonFace::SeePrice => words.see_price.to_string(),
        ButtonFace::Open => words.open.to_string(),
        ButtonFace::Kept => words.kept.to_string(),
        ButtonFace::Update => words.update.to_string(),
        ButtonFace::Busy(_) => String::new(),
    }
}

/// A page as it was left.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    route: Route,
    /// In DIPs, so that another scale finds it again.
    scroll: f32,
    shelves: Vec<f32>,
    /// All of the app's text is shown.
    open: bool,
}

impl Place {
    fn new(route: Route) -> Self {
        Self { route, scroll: 0.0, shelves: Vec::new(), open: false }
    }

    fn is_story(&self) -> bool {
        matches!(self.route, Route::Story(_))
    }
}

/// A shelf on its way.
struct Turn {
    shelf: usize,
    from: f32,
    to: f32,
    gone: f32,
}

/// What a search shows of what it found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Store,
    Winget,
    Free,
}

fn load_shell_appearance() -> Appearance {
    DockConfig::load_or_create(&dock_config_path()).map(|config| config.appearance()).unwrap_or_default()
}

fn prefs_path() -> PathBuf {
    default_dock_config_path().with_file_name(PREFS)
}

fn kept_rect() -> Option<ScreenRect> {
    let text = std::fs::read_to_string(prefs_path()).ok()?;
    let [x, y, w, h] = serde_json::from_str::<[i32; 4]>(&text).ok()?;
    Some(ScreenRect::new(x, y, w, h))
}

fn opening_rect(kept: Option<ScreenRect>, areas: &[ScreenRect], here: MonitorMetrics) -> ScreenRect {
    let reachable = |rect: &ScreenRect| {
        areas.iter().any(|area| {
            rect.x < area.right() - 80 && rect.right() > area.x + 80 && rect.y < area.bottom() - 60 && rect.y >= area.y - 8
        })
    };
    if let Some(rect) = kept.filter(|rect| rect.width >= 400 && rect.height >= 300).filter(reachable) {
        return rect;
    }
    let (s, area) = (here.dpi_scale.max(1.0), here.work_area);
    let width = ((DEFAULT_SIZE.0 * s) as i32).min(area.width - 40);
    let height = ((DEFAULT_SIZE.1 * s) as i32).min(area.height - 40);
    ScreenRect::new(area.x + (area.width - width) / 2, area.y + (area.height - height) / 2, width, height)
}

/// The faces the store draws with: Mako's own, and the medium one, which only it has.
fn fonts() -> SystemFonts {
    let load_face = |slot| match slot {
        FontFaceSlot::Medium => mako_ui::typeface::medium().into(),
        _ => Win32FontSource::load_face_bytes(slot),
    };
    SystemFonts { load_face: Some(load_face), ..Win32FontSource.load_ui_fonts() }
}

/// Runs Mako Store (`mako-store.exe`) until its window closes.
pub fn run_store_app() -> Result<(), PortError> {
    let appearance = load_shell_appearance();
    let os_dark = windows_apps_use_dark_theme();
    let areas: Vec<ScreenRect> = all_monitors_metrics().iter().map(|one| one.metrics.work_area).collect();
    let rect = opening_rect(kept_rect(), &areas, pointer_monitor_metrics());
    let fonts = fonts();
    let mut window = MakoAppWindow::create(&AppWindowConfig::store(rect, appearance.interface.dark(os_dark), true))?;
    let (ipc, heard) = mpsc::channel();
    let mut app = StoreApp::new(&fonts, appearance, os_dark, system_ui_language(), window.client_size_and_dpi(), heard);
    loop {
        let wake = window.wake_handle();
        let _ipc = StoreIpcServer::start(ipc.clone(), wake);
        app.start(&window, wake);
        let opening = !window.is_visible();
        if !opening {
            window.focus_and_restore();
        }
        app.focused = opening || window.is_active();
        let changed = app.lights.state.on_focus_changed(app.focused)
            | app.lights.state.on_maximized_changed(window.is_maximized());
        app.lights_changed(changed);
        app.fit_window(&mut window);
        app.paint(&mut window);
        window.run_event_loop(&mut app);
        if app.closing || !window.has_glass_backdrop() || app.failures < PRESENT_ATTEMPTS {
            return Ok(());
        }
        // The glass gave up on this PC: once more, without it.
        let rect = window.window_rect();
        drop(window);
        window = MakoAppWindow::create(&AppWindowConfig::store(rect, app.is_dark(), false))?;
        app.failures = 0;
        app.damage = Damage::FULL;
    }
}

struct StoreApp {
    scene: Scene,
    pixels: Vec<u32>,
    words: &'static StoreStrings,
    appearance: Appearance,
    os_dark: bool,
    system_lang: Language,
    width: u32,
    height: u32,
    scale: f32,
    maximized: bool,
    focused: bool,
    closing: bool,
    /// Closed while an app was on its way: it goes on unseen until that is done.
    out_of_sight: bool,
    reduced: bool,
    lights: Lights,
    chrome_anim: ChromeAnimation,
    menu_actions: Actions<Command>,

    shelves: Shelves,
    shop: Shop,
    /// How many apps have a newer version.
    updates: usize,
    page: Page,
    tab: usize,
    places: Vec<Place>,
    histories: Vec<PageHistory<Place>>,
    scroller: SmoothScroller,
    /// How far the page is scrolled, in whole pixels, and how much of it the window does not show yet.
    scroll: f32,
    slid: i32,
    turns: Vec<Turn>,
    passing: Option<Passing>,
    /// A page has just come to its place: all of the window is to be shown again.
    arrived: bool,
    /// What happens is the next frame, and not something else between two of them.
    ticked: bool,

    field: TextField,
    typing: bool,
    /// The pointer is choosing text in the field.
    choosing: bool,
    found: HashMap<String, Option<Vec<AppId>>>,
    filter: Filter,

    asked: HashSet<Ask>,
    failed: HashSet<Ask>,
    /// How many questions in a row nobody answered, and whether that means that nobody can be reached.
    unanswered: usize,
    cut_off: bool,
    pictures: Pictures,
    /// Where the page was when what is near was last asked for.
    fetched_at: f32,
    worker: Option<Worker>,
    jobs: HashMap<AppId, Job>,
    /// Done, and not yet found among this PC's apps.
    settling: HashSet<AppId>,

    pointer: Option<(f32, f32)>,
    hovered: Option<Spot>,
    pressed: Option<Spot>,
    ring: Option<Spot>,
    over: Option<usize>,
    /// Where on the scroll bar's thumb it is held.
    grab: Option<f32>,
    cursor: WinCursor,
    /// 0 to 1: how much of the toolbar's name is there.
    named: f32,
    bar_button: Option<RectF>,
    turning: HashMap<AppId, f32>,
    began: Instant,
    last_tick: Option<Instant>,

    modals: VecDeque<Modal>,
    chosen: Rc<Cell<Option<Command>>>,
    menu_capture: Option<MenuCapture>,
    heard: Receiver<StoreMessage>,
    wallpaper: WallpaperProbe,
    wallpaper_asked: bool,
    behind: Option<f32>,
    glass_behind: bool,
    damage: Damage,
    failures: u8,
}

/// What is drawn: from every field but the scene and the pixels, which draw it.
macro_rules! view {
    ($app:expr) => {{
        let (frame, tokens) = ($app.frame(), $app.tokens());
        View {
            frame,
            tokens,
            glass: $app.appearance.glass,
            backdrop: $app.glass_behind.then_some($app.behind),
            words: $app.words,
            focused: $app.focused,
            lights: Some($app.lights),
            row: ($app.tab != SEARCH).then_some($app.tab),
            updates: $app.updates,
            field: &$app.field,
            typing: $app.typing && $app.focused,
            page: &$app.page,
            scroll: $app.scroll,
            shelves: &$app.places[$app.tab].shelves,
            shop: &$app.shop,
            pictures: &$app.pictures,
            hovered: $app.hovered,
            pressed: $app.pressed,
            ring: $app.ring,
            over: $app.over,
            can_back: $app.histories[$app.tab].can_back(),
            named: bezier(0.25, 0.1, 0.25, 1.0, $app.named),
            turning: &$app.turning,
            clock: if $app.reduced { 0.0 } else { $app.began.elapsed().as_secs_f32() / ROUND },
        }
    }};
}

impl StoreApp {
    fn new(
        fonts: &SystemFonts,
        appearance: Appearance,
        os_dark: bool,
        system_lang: Language,
        (width, height, scale): (u32, u32, f32),
        heard: Receiver<StoreMessage>,
    ) -> Self {
        let lights = Lights::default();
        crate::app_icons::show(appearance.dock.app_icons);
        let places: Vec<Place> = (0..TABS)
            .map(Route::Tab)
            .chain([Route::Mine, Route::Search(String::new())])
            .map(Place::new)
            .collect();
        let mut app = Self {
            scene: Scene::new(fonts),
            pixels: Vec::new(),
            words: store_strings(Language::default()),
            appearance,
            os_dark,
            system_lang,
            width: width.max(1),
            height: height.max(1),
            scale: scale.max(1.0),
            maximized: false,
            focused: true,
            closing: false,
            out_of_sight: false,
            reduced: false,
            chrome_anim: ChromeAnimation::from_state(&lights.state),
            lights,
            menu_actions: Actions::default(),
            shelves: Shelves::read(),
            shop: Shop::default(),
            updates: 0,
            page: Page::default(),
            tab: 0,
            histories: places.iter().map(|_| PageHistory::default()).collect(),
            places,
            scroller: SmoothScroller::new(),
            scroll: 0.0,
            slid: 0,
            turns: Vec::new(),
            passing: None,
            arrived: false,
            ticked: false,
            field: TextField::new("", 120),
            typing: false,
            choosing: false,
            found: HashMap::new(),
            filter: Filter::All,
            asked: HashSet::new(),
            failed: HashSet::new(),
            unanswered: 0,
            cut_off: false,
            pictures: Pictures::default(),
            fetched_at: 0.0,
            worker: None,
            jobs: HashMap::new(),
            settling: HashSet::new(),
            pointer: None,
            hovered: None,
            pressed: None,
            ring: None,
            over: None,
            grab: None,
            cursor: WinCursor::Arrow,
            named: 0.0,
            bar_button: None,
            turning: HashMap::new(),
            began: Instant::now(),
            last_tick: None,
            modals: VecDeque::new(),
            chosen: Rc::default(),
            menu_capture: None,
            heard,
            wallpaper: WallpaperProbe::default(),
            wallpaper_asked: true,
            behind: None,
            glass_behind: false,
            damage: Damage::FULL,
            failures: 0,
        };
        app.speak();
        app.still_or_not();
        app.enter();
        app
    }

    fn start(&mut self, window: &MakoAppWindow, wake: AppWakeHandle) {
        if self.worker.is_none() {
            let worker = Worker::start(wake);
            worker.look(self.language());
            self.worker = Some(worker);
        }
        self.glass_behind = window.has_glass_backdrop();
        self.wallpaper_asked = true;
        self.wallpaper.load(window.window_rect(), wake);
        self.fetch_near();
    }

    fn language(&self) -> Language {
        self.appearance.menu_bar.language.resolve(self.system_lang)
    }

    /// Takes the user's language.
    fn speak(&mut self) {
        let lang = self.language();
        shell_core::set_active_language(lang);
        self.words = store_strings(lang);
    }

    /// Whether the user would rather have things go to their place at once.
    fn still_or_not(&mut self) {
        self.reduced = self.appearance.reduce_motion || system_prefers_reduced_motion();
        self.scroller.set_reduced_motion(self.reduced);
    }

    fn is_dark(&self) -> bool {
        self.appearance.interface.dark(self.os_dark)
    }

    fn tokens(&self) -> ThemeTokens {
        ThemeTokens::from_appearance(&self.appearance, self.os_dark)
    }

    fn frame(&self) -> Frame {
        Frame { width: self.width as f32, height: self.height as f32, scale: self.scale, story: self.place().is_story() }
    }

    fn place(&self) -> &Place {
        &self.places[self.tab]
    }

    fn fit_window(&mut self, window: &mut MakoAppWindow) {
        let (width, height, scale) = window.client_size_and_dpi();
        self.glass_behind = window.has_glass_backdrop();
        window.set_glass(self.appearance.glass, self.is_dark());
        self.set_size(width, height, scale);
        self.tell_window(window);
    }

    /// The title, for Windows and the menu bar, and how wide the glass behind the window is.
    fn tell_window(&mut self, window: &mut MakoAppWindow) {
        let name = page::title(&self.place().route, self.words, &self.shop);
        let app = self.words.app_name;
        window.set_title(&if name.is_empty() { app.to_string() } else { format!("{name} — {app}") });
        window.set_glass_width((SIDEBAR * self.scale).round());
    }

    fn set_size(&mut self, width: u32, height: u32, scale: f32) {
        (self.width, self.height, self.scale) = (width.max(1), height.max(1), scale.max(1.0));
        self.passing = None;
        self.rebuild();
        self.scroller.jump_to(self.place().scroll * self.scale);
        self.scroll = self.scroller.offset().round();
        self.damage.mark_full();
        self.fetch_near();
    }

    fn lights_changed(&mut self, changed: bool) {
        if changed {
            self.chrome_anim.sync_targets(&self.lights.state);
            self.lights.anim = self.chrome_anim.snapshot();
            self.mark_lights();
        }
    }

    fn lights_area(&self) -> RectF {
        RectF::new(0.0, 0.0, 96.0 * self.scale, TOOLBAR * self.scale)
    }

    fn mark_lights(&mut self) {
        self.damage.mark(self.lights_area());
    }

    // ---- The page ----------------------------------------------------------------------------

    /// Lays the page out again: another page, or the window or the language changed.
    fn rebuild(&mut self) {
        self.lay_out();
        self.damage.mark_full();
    }

    /// Lays the page out again for what was learned since. Only what is another by now is drawn.
    fn renew(&mut self, faces: &[(AppId, ButtonFace)]) {
        let (scroll, updates) = (self.scroll, self.updates);
        let old = self.lay_out();
        if self.updates != updates {
            self.damage.mark(self.frame().sidebar());
        }
        self.mark_new(&old, scroll);
        let others: Vec<&AppId> = faces.iter().filter(|(id, face)| *face != self.shop.button(id)).map(|(id, _)| id).collect();
        self.mark_buttons(|id| others.contains(&id));
    }

    /// What each button on the window says.
    fn faces(&self) -> Vec<(AppId, ButtonFace)> {
        let on_the_bar = self.page.app.iter().filter(|_| self.named > 0.0);
        let ids = self.seen().filter_map(|(piece, _)| match &piece.what {
            What::Button { app, .. } => Some(app),
            _ => None,
        });
        ids.chain(on_the_bar).map(|id| (id.clone(), self.shop.button(id))).collect()
    }

    /// Marks what is not as it was in `old`, the page before this one, which was scrolled to `scroll`.
    fn mark_new(&mut self, old: &Page, scroll: f32) {
        let new = &self.page;
        if self.slid != 0 || self.scroll != scroll || old.still != new.still || old.shelves.len() != new.shelves.len() {
            return self.damage.mark_full();
        }
        let frame = self.frame();
        let around = (9.0 * self.scale).round();
        let mut parts: Vec<RectF> = Vec::new();
        let shelves = &self.places[self.tab].shelves;
        let mut add = |piece: &Piece| {
            let at = inflate(frame.piece(piece, scroll, shelves), around);
            if at.bottom() > 0.0 && at.y < frame.height && at.right() > frame.body().x && at.x < frame.width {
                parts.push(at);
            }
        };
        if old.pieces.len() == new.pieces.len() {
            for (was, is) in old.pieces.iter().zip(&new.pieces).filter(|(was, is)| was != is) {
                add(was);
                add(is);
            }
        } else {
            // Something more or less in the middle: what is before it and after it is the same.
            let least = old.pieces.len().min(new.pieces.len());
            let first = old.pieces.iter().zip(&new.pieces).take_while(|(was, is)| was == is).count();
            let ends = old.pieces.iter().rev().zip(new.pieces.iter().rev()).take(least - first);
            let last = ends.take_while(|(was, is)| was == is).count();
            for page in [old, new] {
                page.pieces[first..page.pieces.len() - last].iter().for_each(&mut add);
            }
        }
        // A letter in place of an icon is that of a name that may only have come now.
        for piece in new.pieces.iter().filter(|piece| matches!(piece.what, What::Logo(_))) {
            if Want::of(piece, self.scale).is_some_and(|want| matches!(self.pictures.get(&want), Some(None))) {
                add(piece);
            }
        }
        let bar_changed = (&old.name, &old.app, old.named_from) != (&new.name, &new.app, new.named_from);
        let column_changed = (old.height, old.track) != (new.height, new.track);
        let moved: Vec<usize> = (0..new.shelves.len()).filter(|&at| old.shelves[at] != new.shelves[at]).collect();
        // Many small parts take longer to send than what is between them.
        if parts.len() > 16 {
            let all = parts.iter().copied().reduce(|all, part| {
                let (x, y) = (all.x.min(part.x), all.y.min(part.y));
                RectF::new(x, y, all.right().max(part.right()) - x, all.bottom().max(part.bottom()) - y)
            });
            parts = all.into_iter().collect();
        }
        let body = self.frame().body();
        for part in parts {
            let x = part.x.max(body.x);
            self.damage.mark(RectF::new(x, part.y, part.right() - x, part.height));
        }
        moved.into_iter().for_each(|shelf| self.mark_shelf(shelf));
        let [bar, column] = self.over_the_page();
        if bar_changed {
            self.damage.mark(bar);
        }
        if column_changed {
            self.damage.mark(column);
        }
    }

    /// The page as it is now, in place of the one before it, which is given back.
    fn lay_out(&mut self) -> Page {
        let lang = self.language();
        self.updates = self.shop.updates().len();
        let place = &self.places[self.tab];
        let listed: Option<Vec<AppId>> = match &place.route {
            Route::Search(words) => self.found.get(words).cloned().flatten().map(|apps| self.filtered(apps)),
            _ => None,
        };
        let place = &self.places[self.tab];
        let found = match (&place.route, &listed) {
            (_, Some(apps)) => Found::Apps(apps),
            (Route::Search(words), None) if self.found.contains_key(words) => Found::Unreachable,
            _ => Found::Waiting,
        };
        let inputs = Inputs {
            shop: &self.shop,
            shelves: &self.shelves,
            words: self.words,
            decimal: if lang == Language::EnUs { "." } else { "," },
            width: self.width as f32 / self.scale,
            height: self.height as f32 / self.scale,
            scale: self.scale,
            open: place.open,
            found,
            failed: &self.failed,
            cut_off: self.cut_off,
        };
        let page = page::build(&place.route, &mut self.scene.text, inputs);
        let old = std::mem::replace(&mut self.page, page);
        let again = |spot: Option<Spot>, page: &Page| match spot {
            Some(Spot::Piece(at)) => same_piece(&old, page, at).map(Spot::Piece),
            Some(Spot::Turn { shelf, .. }) if shelf >= page.shelves.len() => None,
            spot => spot,
        };
        self.pressed = again(self.pressed, &self.page);
        self.ring = again(self.ring, &self.page);
        self.hovered = again(self.hovered, &self.page);
        self.over = self.over.filter(|&shelf| shelf < self.page.shelves.len());
        self.turns.retain(|turn| turn.shelf < self.page.shelves.len());
        let place = &mut self.places[self.tab];
        place.shelves.resize(self.page.shelves.len(), 0.0);
        for (at, shelf) in place.shelves.iter_mut().zip(&self.page.shelves) {
            *at = at.clamp(0.0, shelf.end());
        }
        self.scroller.set_bounds((self.page.height * self.scale).round(), self.height as f32);
        self.scroll = self.scroller.offset().round();
        self.place_bar_button();
        old
    }

    fn filtered(&self, apps: Vec<AppId>) -> Vec<AppId> {
        let shown = |id: &AppId| {
            let Some(app) = self.shop.app(id) else { return false };
            let from = |source| id.source == source || app.also.as_ref().is_some_and(|also| also.source == source);
            match self.filter {
                Filter::All => true,
                Filter::Store => from(Source::Store),
                Filter::Winget => from(Source::Winget),
                Filter::Free => app.price == Price::Free,
            }
        };
        apps.into_iter().filter(shown).collect()
    }

    fn place_bar_button(&mut self) {
        let view = view!(self);
        let wide = self.scene.bar_button_width(&view);
        self.bar_button = wide.map(|wide| self.frame().bar_button(wide));
    }

    /// Shows the place that is the tab's now.
    fn enter(&mut self) {
        self.turns.clear();
        (self.hovered, self.pressed, self.ring, self.over, self.grab) = (None, None, None, None, None);
        self.rebuild();
        self.scroller.jump_to(self.place().scroll * self.scale);
        self.scroll = self.scroller.offset().round();
        self.named = if self.is_named() { 1.0 } else { 0.0 };
        self.fetch_near();
    }

    /// Whether the page's name belongs in the toolbar.
    fn is_named(&self) -> bool {
        self.scroll > self.page.named_from * self.scale
    }

    /// Goes to a page; Back comes back from it.
    fn go(&mut self, route: Route) {
        self.typing = false;
        match route {
            Route::Tab(tab) => self.show_tab(tab.min(TABS - 1)),
            Route::Mine => self.show_tab(MINE),
            Route::Search(words) => self.search(&words),
            route => {
                if self.place().route == route {
                    return;
                }
                let passing = self.begin_passing(true, matches!(route, Route::Story(_)));
                let leaving = std::mem::replace(&mut self.places[self.tab], Place::new(route));
                self.histories[self.tab].visit(leaving);
                self.enter();
                self.passing = passing;
            }
        }
    }

    /// A row of the sidebar: where its pages were left, or its first page if it is there already.
    fn show_tab(&mut self, tab: usize) {
        if self.tab == tab
            && let Some(first) = self.first_of(tab)
        {
            self.histories[tab] = PageHistory::default();
            self.places[tab] = first;
        }
        self.passing = None;
        self.tab = tab;
        self.enter();
        self.damage.mark_full();
    }

    fn first_of(&self, tab: usize) -> Option<Place> {
        self.histories[tab].can_back().then(|| {
            let mut pages = self.histories[tab].clone();
            let mut first = self.places[tab].clone();
            while let Some(page) = pages.step(NavButton::Back, first.clone()) {
                first = page;
            }
            first
        })
    }

    fn step_pages(&mut self, way: NavButton) {
        if !self.histories[self.tab].can(way) {
            return;
        }
        let story = self.place().is_story();
        let mut passing = self.begin_passing(way == NavButton::Forward, story);
        let leaving = self.place().clone();
        if let Some(page) = self.histories[self.tab].step(way, leaving) {
            self.places[self.tab] = page;
            if let Some(passing) = &mut passing {
                passing.whole |= self.place().is_story();
            }
            self.enter();
            self.passing = passing;
        }
    }

    /// Keeps what is on the window, for a page to go over it or away from it.
    fn begin_passing(&mut self, opening: bool, story: bool) -> Option<Passing> {
        let moving = self.passing.take();
        if self.reduced || self.pixels.is_empty() {
            return None;
        }
        let whole = story || self.place().is_story();
        let page = match moving {
            Some(passing) => self.live(passing.live),
            None => self.kept(),
        };
        Some(Passing::new(page, opening, whole))
    }

    /// The same as [`layer`](Self::layer), from what is on the window already.
    fn kept(&mut self) -> Vec<u32> {
        let (width, height) = (self.width as usize, self.height as usize);
        if self.pixels.len() != width * height {
            return self.layer();
        }
        if self.damage.is_dirty() || self.slid != 0 {
            self.draw_page();
        }
        let mut pixels = self.pixels.clone();
        let marbles = self.lights_area();
        let view = View { lights: None, ..view!(self) };
        self.scene.draw(&mut pixels, ClipRect::from_rect_f(marbles), &view);
        pixels
    }

    /// The whole window as a page that moves has it: without the marbles, which stay.
    fn layer(&mut self) -> Vec<u32> {
        let (width, height) = (self.width as usize, self.height as usize);
        let mut pixels = vec![0; width * height];
        let view = View { lights: None, ..view!(self) };
        self.scene.draw(&mut pixels, ClipRect::from_size(width, height), &view);
        pixels
    }

    fn search(&mut self, words: &str) {
        let words = words.trim();
        if words.is_empty() {
            return;
        }
        self.passing = None;
        self.tab = SEARCH;
        self.histories[SEARCH] = PageHistory::default();
        self.places[SEARCH] = Place::new(Route::Search(words.to_string()));
        self.filter = Filter::All;
        if self.field.text() != words {
            self.field.set_text(words);
        }
        if !matches!(self.found.get(words), Some(Some(_))) {
            self.found.remove(words);
            if let Some(worker) = &self.worker {
                worker.search(words, self.language());
            }
        }
        self.enter();
    }

    /// Asks for what is on the window, or nearly, and is not known yet.
    fn fetch_near(&mut self) {
        self.fetched_at = self.scroll;
        let s = self.scale;
        let (height, shelves) = (self.height as f32, &self.places[self.tab].shelves);
        let frame = self.frame();
        let near = |piece: &Piece| {
            let at = frame.piece(piece, self.scroll, shelves);
            let along = piece.shelf.and_then(|shelf| self.page.shelves.get(shelf)).is_none_or(|shelf| {
                let window = frame.rect(shelf.view);
                at.x < window.right() + window.width && at.right() > window.x - window.width
            });
            along && at.y < height + 420.0 * s && at.bottom() > -200.0 * s
        };
        let mut asks: Vec<Ask> = Vec::new();
        let mut wants: Vec<Want> = Vec::new();
        let want_page = |id: &AppId| {
            // Where winget's icon is, only the app's page says.
            let ask = Ask::Page(id.clone());
            (id.source == Source::Winget && self.shop.details(id).is_none() && !self.failed.contains(&ask)).then_some(ask)
        };
        for piece in self.page.still.iter().chain(self.page.pieces.iter().filter(|piece| near(piece))) {
            asks.extend(piece.ask.clone());
            match &piece.what {
                What::Logo(id) if want_page(id).is_some() => asks.extend(want_page(id)),
                _ => wants.extend(Want::of(piece, s)),
            }
        }
        // Nobody knows where its icon is before what it is has come.
        if let Some(app) = self.page.app.clone().filter(|id| self.shop.app(id).is_some() && want_page(id).is_none()) {
            wants.push(Want::Logo(app, pictures::icon_side(18.0 * s)));
        }
        let Some(worker) = &self.worker else { return };
        let lang = self.appearance.menu_bar.language.resolve(self.system_lang);
        asks.retain(|ask| self.asked.insert(ask.clone()));
        worker.ask(asks, lang, true);
        let fetch = |want: Want| {
            let app = match &want {
                Want::Logo(app, _) => Some(app.clone()),
                Want::Shot { of: page::Picture::Ours(_, instead), .. } => instead.clone(),
                Want::Shot { .. } => None,
            };
            let app = app.as_ref();
            Fetch {
                app: app.and_then(|id| self.shop.app(id)).cloned(),
                details: app.and_then(|id| self.shop.details(id)).cloned(),
                opens: app.and_then(|id| self.shop.opens(id)).map(str::to_string),
                want,
            }
        };
        let missing = self.pictures.missing(wants);
        worker.fetch(missing.into_iter().map(fetch).collect());
    }

    fn retry(&mut self) {
        for ask in self.failed.drain() {
            self.asked.remove(&ask);
        }
        (self.unanswered, self.cut_off) = (0, false);
        self.pictures.try_again();
        if let Route::Search(words) = &self.place().route {
            let words = words.clone();
            self.found.remove(&words);
            if let Some(worker) = &self.worker {
                worker.search(&words, self.language());
            }
        }
        self.rebuild();
        self.fetch_near();
    }

    /// Asks again for all that is known, and looks through this PC.
    fn refresh(&mut self) {
        self.asked.clear();
        self.retry();
        if let Some(worker) = &self.worker {
            worker.look(self.language());
        }
    }

    // ---- Scrolling ---------------------------------------------------------------------------

    /// The page follows the scroller, a whole pixel at a time.
    fn scrolled(&mut self) {
        let next = self.scroller.offset().round();
        let by = (next - self.scroll) as i32;
        if by == 0 {
            return;
        }
        self.scroll = next;
        self.places[self.tab].scroll = next / self.scale;
        if !self.damage.full {
            // What waits to be drawn again goes along with the page.
            let body = self.frame().body();
            let along: Vec<RectF> = self.damage.parts.iter().filter(|part| part.right() > body.x).copied().collect();
            for part in along {
                self.damage.mark(RectF::new(part.x, part.y - by as f32, part.width, part.height));
            }
        }
        self.slid += by;
        let [bar, column] = self.over_the_page();
        self.damage.mark(bar);
        self.damage.mark(column);
        if (self.scroll - self.fetched_at).abs() > 160.0 * self.scale {
            self.fetch_near();
        }
        if let Some((x, y)) = self.pointer {
            self.point(x, y);
        }
    }

    /// What stays while the page scrolls under it: the toolbar, and the scroll bar's column below it.
    fn over_the_page(&self) -> [RectF; 2] {
        let s = self.scale;
        let (width, height) = (self.width as f32, self.height as f32);
        let left = if self.place().is_story() { (story_side(self.width as f32 / s) * s).round() } else { self.frame().body().x };
        let bar = (68.0 * s).round();
        let column = (16.0 * s).round();
        [RectF::new(left, 0.0, width - left, bar), RectF::new(width - column, bar, column, height - bar)]
    }

    fn scroll_by(&mut self, dips: f32) {
        self.scroller.scroll_by(dips * self.scale);
        self.scrolled();
    }

    /// Turns a shelf by a page.
    fn turn(&mut self, shelf: usize, next: bool) {
        let Some(known) = self.page.shelves.get(shelf) else { return };
        let (step, end) = (known.step.max(1.0), known.end());
        let now = self.places[self.tab].shelves[shelf];
        let aim = self.turns.iter().find(|turn| turn.shelf == shelf).map_or(now, |turn| turn.to);
        let to = if next { ((aim + 1.0) / step).floor() * step + step } else { ((aim - 1.0) / step).ceil() * step - step };
        // From the end, which is where no whole page ends, back to the page before it.
        let to = if !next && aim >= end - 1.0 { ((aim - 1.0) / step).floor() * step } else { to };
        self.turn_to(shelf, to.clamp(0.0, end));
    }

    fn turn_to(&mut self, shelf: usize, to: f32) {
        let from = self.places[self.tab].shelves[shelf];
        self.turns.retain(|turn| turn.shelf != shelf);
        if (to - from).abs() < 0.5 {
            return;
        }
        if self.reduced {
            self.places[self.tab].shelves[shelf] = to;
            self.mark_shelf(shelf);
            self.fetch_near();
        } else {
            self.turns.push(Turn { shelf, from, to, gone: 0.0 });
        }
    }

    // ---- Damage ------------------------------------------------------------------------------

    fn mark_shelf(&mut self, shelf: usize) {
        let frame = self.frame();
        let Some(view) = self.page.shelves.get(shelf).map(|shelf| shelf.view) else { return };
        let mut at = frame.rect(RectF::new(view.x - 40.0, view.y - 8.0, view.width + 80.0, view.height + 16.0));
        at.y -= self.scroll;
        self.damage.mark(at);
    }

    fn mark_spot(&mut self, spot: Option<Spot>) {
        let frame = self.frame();
        let at = match spot {
            None => return,
            Some(Spot::Tab(row)) => frame.row(row),
            Some(Spot::Mine) => frame.mine(),
            Some(Spot::Search | Spot::SearchClear) => frame.search(),
            Some(Spot::Back) => inflate(frame.back(), 10.0 * self.scale),
            Some(Spot::Share) => inflate(frame.share(), 10.0 * self.scale),
            Some(Spot::BarButton) => self.over_the_page()[0],
            Some(Spot::Thumb | Spot::Track) => self.over_the_page()[1],
            Some(Spot::Turn { shelf, .. }) => return self.mark_shelf(shelf),
            Some(Spot::Piece(at)) => match self.page.pieces.get(at) {
                Some(piece) => frame.piece(piece, self.scroll, &self.place().shelves),
                None => return,
            },
        };
        self.damage.mark(inflate(at, 5.0 * self.scale));
        if matches!(spot, Some(Spot::Thumb)) {
            self.damage.mark(self.over_the_page()[0]);
        }
    }

    /// The pieces of the page that are on the window now, with their places.
    fn seen(&self) -> impl Iterator<Item = (&Piece, RectF)> {
        let frame = self.frame();
        let shelves = &self.place().shelves;
        self.page.pieces.iter().filter_map(move |piece| {
            let at = frame.piece(piece, self.scroll, shelves);
            (at.bottom() > 0.0 && at.y < frame.height && at.right() > frame.body().x && at.x < frame.width).then_some((piece, at))
        })
    }

    /// The buttons on the window of the apps that `which` says.
    fn mark_buttons(&mut self, which: impl Fn(&AppId) -> bool) {
        let at: Vec<RectF> = self
            .seen()
            .filter(|(piece, _)| matches!(&piece.what, What::Button { app, .. } if which(app)))
            .map(|(_, at)| inflate(at, 2.0))
            .collect();
        at.into_iter().for_each(|at| self.damage.mark(at));
        if self.named > 0.0 && self.page.app.as_ref().is_some_and(&which) {
            self.damage.mark(self.over_the_page()[0]);
        }
    }

    /// Whether something that goes round is on the window.
    fn goes_round(&self) -> bool {
        let round = |id: &AppId| matches!(self.shop.work(id), Some(Work::Waiting | Work::Placing | Work::Leaving));
        !self.reduced
            && self.shop.working().next().is_some()
            && (self.seen().any(|(piece, _)| matches!(&piece.what, What::Button { app, .. } if round(app)))
                || self.named > 0.0 && self.page.app.as_ref().is_some_and(round))
    }

    // ---- Apps --------------------------------------------------------------------------------

    /// What an app's button does.
    fn press(&mut self, id: &AppId) {
        match self.shop.button(id) {
            ButtonFace::Get => self.begin(id, Deed::Get, false),
            ButtonFace::Update => self.begin(id, Deed::Update, false),
            ButtonFace::Open => self.open_app(id),
            ButtonFace::Kept => {}
            // What costs money is bought at the Store itself, by the user.
            ButtonFace::Costs(_) | ButtonFace::SeePrice => self.open_source(id),
            ButtonFace::Busy(Work::Waiting | Work::Coming(_)) => {
                if self.worker.as_ref().is_some_and(|worker| worker.withdraw(id)) {
                    self.jobs.remove(id);
                    self.set_work(id, None);
                } else if let Some(job) = self.jobs.get(id) {
                    job.stop.store(true, Ordering::Relaxed);
                }
            }
            ButtonFace::Busy(_) => {}
        }
    }

    fn begin(&mut self, id: &AppId, deed: Deed, accepted: bool) {
        if self.jobs.contains_key(id) {
            return;
        }
        let by_winget = self.shop.as_winget(id);
        let (named, by) = match deed {
            Deed::Get if id.source == Source::Store => (id.id.clone(), Source::Store),
            Deed::Update if id.source == Source::Store && self.shop.package(id).is_some() => {
                (self.shop.package(id).unwrap_or_default().to_string(), Source::Store)
            }
            _ => match by_winget {
                Some(winget) => (winget.id, Source::Winget),
                None => return,
            },
        };
        let job = Job { app: id.clone(), deed, named, by, accepted, stop: Arc::new(AtomicBool::new(false)) };
        self.jobs.insert(id.clone(), job.clone());
        self.set_work(id, Some(if deed == Deed::Remove { Work::Leaving } else { Work::Waiting }));
        if let Some(worker) = &self.worker {
            worker.run(job);
        }
    }

    fn update_all(&mut self) {
        for id in self.shop.updates() {
            if self.shop.button(&id) == ButtonFace::Update {
                self.begin(&id, Deed::Update, false);
            }
        }
    }

    fn set_work(&mut self, id: &AppId, work: Option<Work>) {
        let was = self.shop.work(id);
        let faces = self.faces();
        self.shop.set_work(id, work);
        if was.is_some() != work.is_some() {
            let from = if was.is_some() { 1.0 } else { 0.0 };
            if !self.reduced {
                self.turning.entry(id.clone()).or_insert(from);
            }
            self.renew(&faces);
        } else if was != work {
            let id = id.clone();
            self.mark_buttons(|one| *one == id);
        }
    }

    fn open_app(&mut self, id: &AppId) {
        if let Some(target) = self.shop.opens(id).map(str::to_string) {
            menus::open(&target);
        }
    }

    fn open_source(&self, id: &AppId) {
        menus::open(&menus::source_url(id));
    }

    // ---- What the threads and the other programs say -------------------------------------------

    fn hear(&mut self, window: &mut MakoAppWindow) {
        if self.wallpaper_asked
            && let Some(light) = self.wallpaper.luminance(window.window_rect())
        {
            self.wallpaper_asked = false;
            if self.behind != Some(light) {
                self.behind = Some(light);
                self.damage.mark(self.frame().sidebar());
            }
        }
        while let Ok(message) = self.heard.try_recv() {
            match message {
                StoreMessage::Focus => {
                    self.out_of_sight = false;
                    window.focus_and_restore();
                }
                StoreMessage::AppearanceChanged { appearance } => {
                    if self.appearance.dock.app_icons != appearance.dock.app_icons {
                        crate::app_icons::show(appearance.dock.app_icons);
                        self.pictures.forget_logos();
                    }
                    self.appearance = appearance;
                    self.still_or_not();
                    self.speak();
                    window.set_dark_mode(self.is_dark());
                    window.set_glass(self.appearance.glass, self.is_dark());
                    self.rebuild();
                    self.fetch_near();
                    self.tell_window(window);
                }
            }
        }
        if self.passing.as_ref().is_some_and(Passing::holds) {
            return;
        }
        let told: Vec<Told> = self.worker.iter().flat_map(|worker| worker.told.try_iter()).collect();
        if told.is_empty() {
            return;
        }
        let faces = self.faces();
        let mut again = false;
        for told in told {
            again |= self.learn(told);
        }
        if again {
            self.renew(&faces);
            self.fetch_near();
            self.tell_window(window);
        }
        if self.out_of_sight && self.jobs.is_empty() {
            self.closing = true;
            window.request_close();
        }
    }

    /// Takes in what a thread says. Returns whether the page may be another now.
    fn learn(&mut self, told: Told) -> bool {
        match told {
            Told::Answer(ask, None) => {
                // A package that came with Windows may be in no store, whatever the connection.
                if !matches!(&ask, Ask::Page(id) if id.source == Source::Store && id.id.contains('_')) {
                    self.unanswered += 1;
                    self.cut_off |= self.unanswered >= UNREACHABLE;
                }
                self.failed.insert(ask);
                true
            }
            Told::Answer(ask, Some(answer)) => {
                self.failed.remove(&ask);
                (self.unanswered, self.cut_off) = (0, false);
                match (ask, answer) {
                    (Ask::Chart(key), Answer::Apps(apps)) => self.shop.learn_chart(key, apps),
                    (Ask::Alike(id), Answer::Apps(apps)) => self.shop.learn_alike(id, apps),
                    (Ask::Page(asked), Answer::Page(page)) => {
                        let (app, details) = *page;
                        let id = app.id.clone();
                        self.shop.learn_page(&asked, app, details);
                        self.asked.insert(Ask::Page(id.clone()));
                        // By its package until now: the page that is open is the same one.
                        for place in self.places.iter_mut().filter(|place| place.route == Route::App(asked.clone())) {
                            place.route = Route::App(id.clone());
                        }
                    }
                    _ => {}
                }
                true
            }
            Told::Found { words, apps, last } => {
                if let Some(apps) = apps {
                    let ids: Vec<AppId> = apps.iter().map(|app| app.id.clone()).collect();
                    self.shop.learn(apps);
                    if last || !ids.is_empty() {
                        self.found.insert(words, Some(ids));
                    }
                } else {
                    self.found.insert(words, None);
                }
                true
            }
            Told::Here(locals, opens) => {
                self.shop.learn_here(locals, opens);
                for id in std::mem::take(&mut self.settling) {
                    if !self.jobs.contains_key(&id) {
                        self.set_work(&id, None);
                    }
                }
                self.name_packages();
                true
            }
            Told::Picture(want, picture) => {
                let at: Vec<RectF> =
                    self.seen().filter(|(piece, _)| Want::of(piece, self.scale).as_ref() == Some(&want)).map(|(_, at)| at).collect();
                // An icon's shadow is around its place.
                let around = if matches!(want, Want::Logo(..)) { (9.0 * self.scale).round() } else { 0.0 };
                for at in at {
                    self.damage.mark(inflate(at, around));
                }
                if self.page.still.iter().any(|piece| Want::of(piece, self.scale).as_ref() == Some(&want)) {
                    self.damage.mark_full();
                }
                if self.named > 0.0 && matches!(&want, Want::Logo(id, _) if self.page.app.as_ref() == Some(id)) {
                    self.damage.mark(self.over_the_page()[0]);
                }
                self.pictures.came(want, picture);
                false
            }
            Told::Work(id, work) => {
                if self.jobs.contains_key(&id) {
                    self.set_work(&id, Some(work));
                }
                false
            }
            Told::Done { app, deed, failure, held } => {
                let job = self.jobs.remove(&app);
                match failure {
                    None => {
                        // Until this PC is looked through again, it goes round.
                        self.set_work(&app, Some(if deed == Deed::Remove { Work::Leaving } else { Work::Placing }));
                        self.settling.insert(app);
                        if let Some(worker) = &self.worker {
                            worker.look(self.language());
                        }
                    }
                    Some(Failure::Stopped) => self.set_work(&app, None),
                    Some(Failure::Agreements(wanted)) => {
                        self.set_work(&app, None);
                        self.modals.push_back(self.ask_terms(&app, deed, &wanted));
                    }
                    Some(why) => {
                        self.set_work(&app, None);
                        self.modals.push_back(self.tell_failure(&app, job.map_or(deed, |job| job.deed), &why, &held));
                    }
                }
                true
            }
        }
    }

    /// The packages of this PC are known by their family: asks which app of the Store each is.
    fn name_packages(&mut self) {
        let lang = self.language();
        let mut ids = self.shop.updates();
        ids.extend(self.shop.mine());
        let asks: Vec<Ask> = ids
            .into_iter()
            .filter(|id| id.source == Source::Store && id.id.contains('_'))
            .map(Ask::Page)
            .filter(|ask| self.asked.insert(ask.clone()))
            .collect();
        if let Some(worker) = &self.worker {
            worker.ask(asks, lang, false);
        }
    }

    // ---- The pointer -------------------------------------------------------------------------

    fn hit(&mut self, x: f32, y: f32) -> Option<Spot> {
        let view = view!(self);
        self.scene.hit(&view, x, y)
    }

    /// Sees what the pointer is on.
    fn point(&mut self, x: f32, y: f32) {
        self.pointer = Some((x, y));
        let hit = self.hit(x, y);
        self.cursor = if hit == Some(Spot::Search) || self.choosing { WinCursor::Text } else { WinCursor::Arrow };
        if hit != self.hovered {
            let was = std::mem::replace(&mut self.hovered, hit);
            // Being over something changes nothing, unless it is held, or is the scroll bar.
            for spot in [was, hit] {
                if (self.pressed.is_some() && spot == self.pressed) || spot == Some(Spot::Thumb) {
                    self.mark_spot(spot);
                }
            }
        }
        let over = Scene::shelf_at(&self.frame(), &self.page, self.scroll, x, y).filter(|_| y >= TOOLBAR * self.scale);
        if over != self.over {
            let was = std::mem::replace(&mut self.over, over);
            [was, over].into_iter().flatten().for_each(|shelf| self.mark_shelf(shelf));
        }
    }

    fn pointer_down(&mut self, window: &mut MakoAppWindow, x: f32, y: f32, mods: WinModifiers) {
        let lights = self.frame().lights();
        if self.lights.state.on_pointer_down(&lights, x, y) {
            return self.lights_changed(true);
        }
        let hit = self.hit(x, y);
        let ring = self.ring.take();
        self.mark_spot(ring);
        if self.typing && !matches!(hit, Some(Spot::Search | Spot::SearchClear)) {
            self.typing = false;
            self.mark_spot(Some(Spot::Search));
        }
        match hit {
            Some(Spot::Search) => {
                self.typing = true;
                self.choosing = true;
                self.choose(x, mods.shift);
                window.capture_pointer();
            }
            // Rows of the sidebar answer the press, as on the Mac.
            Some(Spot::Tab(tab)) => self.show_tab(tab),
            Some(Spot::Mine) => self.show_tab(MINE),
            Some(Spot::Thumb) => {
                self.pressed = hit;
                self.grab = self.frame().scroll_bar(&self.page, self.scroll).map(|(_, thumb)| y - thumb.y);
                window.capture_pointer();
                self.mark_spot(hit);
            }
            Some(Spot::Track) => {
                if let Some((_, thumb)) = self.frame().scroll_bar(&self.page, self.scroll) {
                    let page = self.height as f32 / self.scale - TOOLBAR - 40.0;
                    self.scroll_by(if y < thumb.y { -page } else { page });
                }
            }
            hit => {
                self.pressed = hit;
                self.hovered = hit;
                self.mark_spot(hit);
            }
        }
    }

    fn choose(&mut self, x: f32, extend: bool) {
        let at = self.frame().search_text();
        let style = Scene::field_style(&self.tokens(), self.scale, self.focused);
        let index = self.field.index_at(&mut self.scene.text, at, x, &style);
        self.field.move_to(index, extend);
        self.mark_spot(Some(Spot::Search));
    }

    fn drag_thumb(&mut self, y: f32, held: f32) {
        if let Some((track, thumb)) = self.frame().scroll_bar(&self.page, self.scroll) {
            let room = (track.height - thumb.height).max(1.0);
            let end = self.frame().end(&self.page);
            self.scroller.jump_to(((y - held - track.y) / room).clamp(0.0, 1.0) * end);
            self.scrolled();
        }
    }

    fn pointer_up(&mut self, window: &mut MakoAppWindow, x: f32, y: f32) {
        self.choosing = false;
        self.grab = None;
        if self.lights.state.pressed.is_some() {
            let lights = self.frame().lights();
            let update = self.lights.state.on_pointer_up(&lights, x, y);
            self.lights_changed(update.dirty);
            match update.action {
                Some(ChromeAction::Close) => self.close(window),
                Some(ChromeAction::Minimize) => window.minimize(),
                Some(ChromeAction::ToggleMaximize) => window.toggle_maximize(),
                _ => {}
            }
            return;
        }
        if let Some(pressed) = self.pressed.take() {
            self.mark_spot(Some(pressed));
            if self.hit(x, y) == Some(pressed) {
                self.activate(pressed);
            }
        }
    }

    fn activate(&mut self, spot: Spot) {
        match spot {
            Spot::Tab(tab) => self.show_tab(tab),
            Spot::Mine => self.show_tab(MINE),
            Spot::Search => {
                self.typing = true;
                self.field.select_all();
                self.mark_spot(Some(Spot::Search));
            }
            Spot::SearchClear => {
                self.field.set_text("");
                self.typing = true;
                self.mark_spot(Some(Spot::Search));
            }
            Spot::Back => self.step_pages(NavButton::Back),
            Spot::Share => {
                if let Some(id) = self.page.app.clone() {
                    let at = self.frame().share();
                    self.modals.push_back(self.app_menu(&id, (at.right(), at.bottom()), shell_ui::AnchorPlacement::BelowRight));
                }
            }
            Spot::BarButton => {
                if let Some(id) = self.page.app.clone() {
                    self.press(&id);
                }
            }
            Spot::Turn { shelf, next } => self.turn(shelf, next),
            Spot::Piece(at) => {
                if let Some(act) = self.page.pieces.get(at).and_then(|piece| piece.act.clone()) {
                    self.act(act, at);
                }
            }
            Spot::Thumb | Spot::Track => {}
        }
    }

    fn act(&mut self, act: Act, piece: usize) {
        match act {
            Act::Go(route) => self.go(route),
            Act::Press(id) => self.press(&id),
            Act::More => {
                self.places[self.tab].open = true;
                self.rebuild();
            }
            Act::Site(url) => menus::open(&url),
            Act::UpdateAll => self.update_all(),
            Act::Retry => self.retry(),
            Act::Filter => {
                if let Some(piece) = self.page.pieces.get(piece) {
                    let at = self.frame().piece(piece, self.scroll, &self.place().shelves);
                    self.modals.push_back(self.filter_menu((at.right(), at.bottom())));
                }
            }
        }
    }

    /// The menu of the app at a place, if one is there and nothing is being held.
    fn ask_menu(&mut self, x: f32, y: f32) {
        if self.grab.is_some() || self.pressed.is_some() || self.choosing {
            return;
        }
        if let Some(id) = self.app_at(x, y) {
            self.modals.push_back(self.app_menu(&id, (x, y), shell_ui::AnchorPlacement::Cursor));
        }
    }

    /// The app of what is at a point, for its menu.
    fn app_at(&mut self, x: f32, y: f32) -> Option<AppId> {
        let of = |act: &Act| match act {
            Act::Go(Route::App(id)) | Act::Press(id) => Some(id.clone()),
            _ => None,
        };
        match self.hit(x, y)? {
            Spot::Piece(at) => of(self.page.pieces[at].act.as_ref()?),
            Spot::BarButton | Spot::Share => self.page.app.clone(),
            _ => None,
        }
    }

    fn close(&mut self, window: &mut MakoAppWindow) {
        self.keep_rect(window);
        if self.jobs.is_empty() {
            self.closing = true;
            window.request_close();
        } else {
            // An app is on its way: the window goes, and the rest when it is in place.
            self.out_of_sight = true;
            window.hide();
        }
    }

    fn keep_rect(&self, window: &MakoAppWindow) {
        let rect = window.window_rect();
        if !window.is_maximized()
            && !window.is_minimized()
            && rect.width >= 400
            && let Ok(text) = serde_json::to_string(&[rect.x, rect.y, rect.width, rect.height])
        {
            let _ = std::fs::write(prefs_path(), text);
        }
    }

    // ---- The keyboard ------------------------------------------------------------------------

    fn find(&mut self) {
        if self.place().is_story() {
            self.step_pages(NavButton::Back);
        }
        self.activate(Spot::Search);
        self.ring = None;
    }

    fn key(&mut self, vk: u16, mods: WinModifiers) {
        const F5: u16 = 0x74;
        const LEFT_BRACKET: u16 = 0xDB;
        const RIGHT_BRACKET: u16 = 0xDD;
        const BROWSER_BACK: u16 = 0xA6;
        const BROWSER_FORWARD: u16 = 0xA7;
        const APPS: u16 = 0x5D;
        const F10: u16 = 0x79;
        let key = to_ui_key(vk);
        match (key, vk) {
            (Key::Left, _) if mods.alt => return self.step_pages(NavButton::Back),
            (Key::Right, _) if mods.alt => return self.step_pages(NavButton::Forward),
            (_, BROWSER_BACK) => return self.step_pages(NavButton::Back),
            (_, BROWSER_FORWARD) => return self.step_pages(NavButton::Forward),
            (_, LEFT_BRACKET) if mods.ctrl => return self.step_pages(NavButton::Back),
            (_, RIGHT_BRACKET) if mods.ctrl => return self.step_pages(NavButton::Forward),
            (_, vk) if mods.ctrl && !mods.alt && vk == u16::from(b'F') => return self.find(),
            (_, vk) if vk == F5 || mods.ctrl && !mods.alt && vk == u16::from(b'R') => return self.refresh(),
            (_, vk) if mods.ctrl && !mods.alt && (u16::from(b'1')..=u16::from(b'8')).contains(&vk) => {
                return self.show_tab(usize::from(vk - u16::from(b'1')));
            }
            _ => {}
        }
        if self.typing {
            match self.field.key(key, to_ui_modifiers(mods), &mut SystemClipboard) {
                FieldEvent::Ignored => {}
                FieldEvent::Kept => return,
                FieldEvent::Moved | FieldEvent::Edited => return self.mark_spot(Some(Spot::Search)),
            }
        }
        match key {
            Key::Enter if self.typing => {
                let words = self.field.text().to_string();
                self.search(&words);
            }
            Key::Escape => {
                if self.typing || !self.field.is_empty() {
                    self.typing = false;
                    self.field.set_text("");
                    self.mark_spot(Some(Spot::Search));
                } else {
                    self.step_pages(NavButton::Back);
                }
            }
            Key::Tab => self.move_ring(!mods.shift),
            Key::Enter | Key::Space if !self.typing => {
                if let Some(spot) = self.ring {
                    self.activate(spot);
                }
            }
            Key::Up | Key::Down if matches!(self.ring, Some(Spot::Tab(_) | Spot::Mine)) => {
                let row = match self.ring {
                    Some(Spot::Tab(row)) => row,
                    _ => MINE,
                };
                let row = if key == Key::Up { row.saturating_sub(1) } else { (row + 1).min(MINE) };
                self.show_tab(row);
                self.ring = Some(if row == MINE { Spot::Mine } else { Spot::Tab(row) });
            }
            Key::Left | Key::Right if matches!(self.ring, Some(Spot::Piece(_))) => self.move_along(key == Key::Right),
            Key::Up => self.scroll_by(-WHEEL_STEP),
            Key::Down => self.scroll_by(WHEEL_STEP),
            Key::PageUp | Key::PageDown => {
                let page = self.height as f32 / self.scale - TOOLBAR - 40.0;
                self.scroll_by(if key == Key::PageUp { -page } else { page });
            }
            Key::Home if !self.typing => self.scroll_by(-self.page.height),
            Key::End if !self.typing => self.scroll_by(self.page.height),
            _ => {
                let menu = vk == APPS || vk == F10 && mods.shift;
                if let (true, Some(spot @ Spot::Piece(at))) = (menu, self.ring) {
                    let piece = &self.page.pieces[at];
                    let place = self.frame().piece(piece, self.scroll, &self.place().shelves);
                    if let Some(id) = self.app_at(place.center_x(), place.center_y()).filter(|_| self.ring == Some(spot)) {
                        let menu = self.app_menu(&id, (place.x, place.bottom()), shell_ui::AnchorPlacement::BelowLeft);
                        self.modals.push_back(menu);
                    }
                }
            }
        }
    }

    /// Everything the keyboard goes to, in its order.
    fn stops(&self) -> Vec<Spot> {
        let mut stops = Vec::new();
        if !self.place().is_story() {
            stops.push(Spot::Search);
            stops.extend((0..TABS).map(Spot::Tab));
            stops.push(Spot::Mine);
        }
        if self.histories[self.tab].can_back() {
            stops.push(Spot::Back);
        }
        if self.page.app.is_some() {
            stops.push(Spot::Share);
            if self.is_named() {
                stops.push(Spot::BarButton);
            }
        }
        stops.extend(self.page.pieces.iter().enumerate().filter(|(_, piece)| piece.act.is_some()).map(|(at, _)| Spot::Piece(at)));
        stops
    }

    fn move_ring(&mut self, forward: bool) {
        let stops = self.stops();
        let from = if self.typing { Some(Spot::Search) } else { self.ring };
        let at = from.and_then(|spot| stops.iter().position(|&stop| stop == spot));
        let many = stops.len();
        let next = match (at, forward) {
            (Some(at), true) => (at + 1) % many,
            (Some(at), false) => (at + many - 1) % many,
            // The first Tab is on the row of the page that is open.
            (None, true) => stops.iter().position(|&stop| stop == Spot::Tab(self.tab)).unwrap_or(0),
            (None, false) => many - 1,
        };
        self.put_ring(stops[next]);
    }

    /// To the next piece of the shelf the ring is on.
    fn move_along(&mut self, forward: bool) {
        let Some(Spot::Piece(at)) = self.ring else { return };
        let Some(shelf) = self.page.pieces[at].shelf else { return };
        let along = |piece: &Piece| piece.act.is_some() && piece.shelf == Some(shelf);
        let next = if forward {
            (at + 1..self.page.pieces.len()).find(|&at| along(&self.page.pieces[at]))
        } else {
            (0..at).rev().find(|&at| along(&self.page.pieces[at]))
        };
        if let Some(next) = next {
            self.put_ring(Spot::Piece(next));
        }
    }

    fn put_ring(&mut self, spot: Spot) {
        let was = self.ring.replace(spot);
        self.mark_spot(was);
        self.typing = spot == Spot::Search;
        if self.typing {
            self.field.select_all();
            self.ring = None;
            self.mark_spot(Some(Spot::Search));
            return;
        }
        self.mark_spot(Some(Spot::Search));
        if let Spot::Piece(at) = spot {
            let piece = self.page.pieces[at].clone();
            if let Some((shelf, place)) = piece.shelf.and_then(|shelf| Some((shelf, self.page.shelves.get(shelf)?.clone()))) {
                let (x, now) = (piece.at.x - place.view.x, self.places[self.tab].shelves[shelf]);
                if x < now - 1.0 || x + piece.at.width > now + place.view.width + 1.0 {
                    let page = (x / place.step.max(1.0) + 0.001).floor() * place.step;
                    self.turn_to(shelf, page.clamp(0.0, place.end()));
                }
            }
            let s = self.scale;
            let (from, to) = ((piece.at.y - TOOLBAR - 16.0) * s, (piece.at.bottom() + 16.0) * s);
            self.scroller.ensure_visible(from.max(0.0), to, self.height as f32);
            self.scrolled();
        }
        self.mark_spot(Some(spot));
    }

    // ---- Motion ------------------------------------------------------------------------------

    fn moves(&self) -> bool {
        self.chrome_anim.is_animating()
            || self.scroller.is_scrolling()
            || !self.turns.is_empty()
            || self.passing.is_some()
            || !self.turning.is_empty()
            || self.named != if self.is_named() { 1.0 } else { 0.0 }
            || self.goes_round()
    }

    fn step(&mut self, now: Instant) {
        let gone = self.last_tick.map_or(1.0 / 60.0, |last| now.saturating_duration_since(last).as_secs_f32());
        let dt = gone.clamp(0.001, 0.05);
        self.last_tick = Some(now);
        if self.chrome_anim.step(dt) {
            self.lights.anim = self.chrome_anim.snapshot();
            self.mark_lights();
        }
        if self.scroller.is_scrolling() {
            self.scroller.step(dt);
            self.scrolled();
        }
        if !self.turns.is_empty() {
            let mut ended = false;
            for at in 0..self.turns.len() {
                let turn = &mut self.turns[at];
                turn.gone = (turn.gone + dt / TURN).min(1.0);
                ended |= turn.gone >= 1.0;
                let (shelf, x) = (turn.shelf, turn.from + (turn.to - turn.from) * bezier(0.25, 0.1, 0.25, 1.0, turn.gone));
                self.places[self.tab].shelves[shelf] = x;
                self.mark_shelf(shelf);
            }
            self.turns.retain(|turn| turn.gone < 1.0);
            if ended {
                self.fetch_near();
                if let Some((x, y)) = self.pointer {
                    self.point(x, y);
                }
            }
        }
        let aim = if self.is_named() { 1.0 } else { 0.0 };
        if self.named != aim {
            let by = if self.reduced { 1.0 } else { dt / NAMING };
            self.named = if aim > self.named { (self.named + by).min(1.0) } else { (self.named - by).max(0.0) };
            self.damage.mark(self.over_the_page()[0]);
        }
        if !self.turning.is_empty() {
            let shop = &self.shop;
            let mut moved = Vec::new();
            self.turning.retain(|id, turned| {
                moved.push(id.clone());
                let aim = if shop.work(id).is_some() { 1.0 } else { 0.0 };
                *turned = if aim > *turned { (*turned + dt / RINGING).min(1.0) } else { (*turned - dt / RINGING).max(0.0) };
                *turned != aim
            });
            self.mark_buttons(|id| moved.contains(id));
        }
        if self.passing.as_mut().is_some_and(|passing| passing.step(dt))
            && let Some(passing) = self.passing.take()
        {
            // The page is drawn already: it is the window from here on, under the marbles.
            if passing.live.len() == self.pixels.len() {
                self.pixels = passing.live;
                self.arrived = true;
                self.mark_lights();
            } else {
                self.damage.mark_full();
            }
        }
        if self.goes_round() {
            let round: Vec<AppId> = self.shop.working().map(|(id, _)| id.clone()).collect();
            self.mark_buttons(|id| round.contains(id));
        }
    }

    // ---- Painting ----------------------------------------------------------------------------

    fn paint(&mut self, window: &mut MakoAppWindow) {
        if self.closing || self.out_of_sight || window.is_minimized() {
            return;
        }
        let (width, height) = (self.width as usize, self.height as usize);
        if self.pixels.len() != width * height {
            self.pixels = vec![0; width * height];
            self.damage.mark_full();
        }
        let (moved, rects) = if self.passing.is_some() {
            (Vec::new(), self.draw_passing())
        } else if self.damage.is_dirty() || self.slid != 0 {
            self.draw_page()
        } else {
            return;
        };
        let shown = window.present_moved(self.width, self.height, &self.pixels, &moved, &rects);
        self.failures = if shown.is_err() { self.failures.saturating_add(1) } else { 0 };
    }

    /// Draws what changed. What only went elsewhere is moved there.
    fn draw_page(&mut self) -> (Vec<MovedPixels>, Vec<ScreenRect>) {
        let mut pixels = std::mem::take(&mut self.pixels);
        let drawn = self.draw_into(&mut pixels, true);
        self.pixels = pixels;
        if std::mem::take(&mut self.arrived) {
            // What the window shows is still the last frame of two pages.
            return (Vec::new(), vec![ScreenRect::new(0, 0, self.width as i32, self.height as i32)]);
        }
        drawn
    }

    /// The page that moves as it is now, from `pixels`, which have it as it was.
    fn live(&mut self, mut pixels: Vec<u32>) -> Vec<u32> {
        if pixels.len() != self.width as usize * self.height as usize {
            (self.damage, self.slid) = (Damage::default(), 0);
            return self.layer();
        }
        if self.damage.is_dirty() || self.slid != 0 {
            self.draw_into(&mut pixels, false);
        }
        pixels
    }

    fn draw_into(&mut self, pixels: &mut [u32], marbles: bool) -> (Vec<MovedPixels>, Vec<ScreenRect>) {
        let (width, height) = (self.width as usize, self.height as usize);
        let mut moved = Vec::new();
        let by = std::mem::take(&mut self.slid);
        if by != 0 && !self.damage.full {
            let [bar, column] = self.over_the_page();
            let (x0, y0, x1, y1) = (bar.x as i32, bar.bottom() as i32, column.x as i32, height as i32);
            let new = by.abs();
            if new >= y1 - y0 {
                self.damage.mark(RectF::new(x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32));
            } else {
                Canvas::new(pixels, width, height).slide(ClipRect { x0, y0, x1, y1 }, 0, -by);
                moved.push(MovedPixels { area: ScreenRect::new(x0, y0, x1 - x0, y1 - y0), dx: 0, dy: -by });
                let from = if by > 0 { y1 - new } else { y0 };
                self.damage.mark(RectF::new(x0 as f32, from as f32, (x1 - x0) as f32, new as f32));
            }
        }
        let frame = self.frame();
        // Glass is drawn whole or not at all.
        let glass = [frame.back(), frame.share()].map(|at| inflate(at, 9.0 * self.scale));
        let rects = self.damage.take_rects((width as i32, height as i32), &glass);
        let mut view = view!(self);
        view.lights = view.lights.filter(|_| marbles);
        for rect in &rects {
            let clip = ClipRect { x0: rect.x, y0: rect.y, x1: rect.right(), y1: rect.bottom() };
            self.scene.draw(pixels, clip, &view);
        }
        (moved, rects)
    }

    /// Two pages at once: one goes over the other, or away from it. The one that stays scrolls and
    /// changes meanwhile as if it was there already.
    fn draw_passing(&mut self) -> Vec<ScreenRect> {
        let Some(mut passing) = self.passing.take() else { return Vec::new() };
        passing.live = self.live(std::mem::take(&mut passing.live));
        let (width, height) = (self.width as usize, self.height as usize);
        let left = if passing.whole { 0 } else { (SIDEBAR * self.scale).round() as usize };
        passing.compose(&mut self.pixels, width, height, left);
        let view = view!(self);
        self.scene.marbles(&mut Canvas::new(&mut self.pixels, width, height), &view);
        self.passing = Some(passing);
        vec![ScreenRect::new(0, 0, width as i32, height as i32)]
    }
}

/// The place in `new` of the piece `at` in `old`: the one that does the same.
fn same_piece(old: &Page, new: &Page, at: usize) -> Option<usize> {
    let was = old.pieces.get(at)?;
    let same = |piece: &Piece| piece.act.is_some() && piece.act == was.act && piece.shelf == was.shelf;
    if new.pieces.get(at).is_some_and(same) { Some(at) } else { new.pieces.iter().position(same) }
}

impl AppWindowHandler for StoreApp {
    fn menus(&mut self) -> Vec<AppMenu> {
        self.app_menus()
    }

    fn menu_command(&mut self, window: &mut MakoAppWindow, command: u32) {
        if let Some(command) = self.menu_actions.get(command) {
            self.run(command);
        }
        self.settle_window(window);
    }

    fn chrome_hit_test(&self, x: f32, y: f32) -> ChromeHitTarget {
        let frame = self.frame();
        let has = [
            self.histories[self.tab].can_back().then(|| frame.back()),
            self.page.app.as_ref().map(|_| frame.share()),
            self.bar_button.filter(|_| self.named > 0.5),
        ];
        let drags = y < TOOLBAR * self.scale && !has.into_iter().flatten().any(|at| at.contains(x, y));
        crate::app_window::standard_chrome_hit_test(
            frame.width,
            frame.height,
            self.scale,
            true,
            self.maximized,
            x,
            y,
            frame.lights().hit_button(x, y),
            drags,
        )
    }

    fn cursor_shape(&self) -> WinCursor {
        self.cursor
    }

    fn on_event(&mut self, window: &mut MakoAppWindow, event: AppWindowEvent) {
        self.ticked = matches!(event, AppWindowEvent::AnimationTick);
        match event {
            AppWindowEvent::MouseMove { x, y, .. } => {
                let lights = self.frame().lights();
                let changed = self.lights.state.on_pointer_move(&lights, x, y);
                self.lights_changed(changed);
                match self.grab {
                    Some(held) => self.drag_thumb(y, held),
                    None if self.choosing => self.choose(x, true),
                    None => self.point(x, y),
                }
            }
            AppWindowEvent::MouseLeave => {
                let changed = self.lights.state.on_pointer_leave();
                self.lights_changed(changed);
                self.pointer = None;
                let was = self.hovered.take();
                self.mark_spot(was.filter(|&spot| spot == Spot::Thumb || self.pressed == Some(spot)));
                if let Some(shelf) = self.over.take() {
                    self.mark_shelf(shelf);
                }
                self.cursor = WinCursor::Arrow;
            }
            AppWindowEvent::CaptureLost => self.let_go(),
            AppWindowEvent::MouseDown { button: 3, .. } => self.step_pages(NavButton::Back),
            AppWindowEvent::MouseDown { button: 4, .. } => self.step_pages(NavButton::Forward),
            AppWindowEvent::MouseDown { x, y, button: 0, mods } => self.pointer_down(window, x, y, mods),
            AppWindowEvent::MouseDown { x, y, button: 1, .. } => self.ask_menu(x, y),
            AppWindowEvent::MouseDown { .. } => {}
            AppWindowEvent::MouseUp { x, y, button: 0, .. } => {
                self.pointer_up(window, x, y);
                if self.closing || self.out_of_sight {
                    return;
                }
            }
            AppWindowEvent::MouseUp { .. } => {}
            AppWindowEvent::DoubleClick { x, y, mods } => match self.hit(x, y) {
                Some(Spot::Search) => {
                    self.typing = true;
                    self.choose(x, false);
                    self.field.select_word(self.field.cursor());
                    self.mark_spot(Some(Spot::Search));
                }
                Some(_) => self.pointer_down(window, x, y, mods),
                None if y < TOOLBAR * self.scale => window.toggle_maximize(),
                None => {}
            },
            AppWindowEvent::Wheel { x, y, delta_x, delta_y, travel, mods } => {
                let along = if mods.shift && delta_x == 0.0 { -delta_y } else { delta_x };
                if along != 0.0 {
                    if let Some(shelf) = Scene::shelf_at(&self.frame(), &self.page, self.scroll, x, y)
                        && self.turns.iter().all(|turn| turn.shelf != shelf)
                    {
                        self.turn(shelf, along > 0.0);
                    }
                } else if self.grab.is_none() && self.frame().body().contains(x, y) {
                    self.scroller.wheel(travel, mako_ui::scroll::LINE, self.scale);
                    self.scrolled();
                }
            }
            AppWindowEvent::KeyDown { vk, mods } => self.key(vk, mods),
            AppWindowEvent::Char(ch) => {
                if self.typing && self.field.char(ch) != FieldEvent::Ignored {
                    self.mark_spot(Some(Spot::Search));
                }
            }
            AppWindowEvent::Resized { width, height, dpi_scale, maximized } => {
                self.maximized = maximized;
                let changed = self.lights.state.on_maximized_changed(window.is_maximized());
                self.lights_changed(changed);
                self.set_size(width, height, dpi_scale);
                window.set_glass_width((SIDEBAR * self.scale).round());
            }
            AppWindowEvent::FocusChanged(focused) => {
                self.focused = focused;
                let changed = self.lights.state.on_focus_changed(focused);
                self.lights_changed(changed);
                self.damage.mark_full();
                if !focused {
                    self.let_go();
                } else if self.cut_off || !self.failed.is_empty() {
                    self.retry();
                }
            }
            AppWindowEvent::SystemThemeChanged(dark) => {
                self.os_dark = dark;
                window.set_dark_mode(self.is_dark());
                window.set_glass(self.appearance.glass, self.is_dark());
                self.damage.mark_full();
            }
            AppWindowEvent::SystemMotionChanged(_) => self.still_or_not(),
            AppWindowEvent::MoveFinished => {
                self.keep_rect(window);
                self.wallpaper_asked = true;
                self.wallpaper.follow(window.window_rect(), window.wake_handle());
                self.hear(window);
            }
            AppWindowEvent::WallpaperChanged => {
                self.wallpaper_asked = true;
                self.wallpaper.load(window.window_rect(), window.wake_handle());
                if let Some(capture) = &self.menu_capture {
                    crate::finder_window::refresh_menu_capture_wallpaper(capture);
                }
            }
            AppWindowEvent::WorkerWake => self.hear(window),
            AppWindowEvent::AnimationTick => {
                let passing = self.passing.is_some();
                self.step(window.refreshed_at());
                // What came meanwhile waited for the page.
                if passing && !self.passing.as_ref().is_some_and(Passing::holds) {
                    self.hear(window);
                }
            }
            AppWindowEvent::PaintRequested => self.damage.mark_full(),
            AppWindowEvent::Minimized => {
                self.pixels = Vec::new();
                self.passing = None;
                self.hear(window);
            }
            AppWindowEvent::CloseRequested | AppWindowEvent::SmokeTimeout => {
                self.close(window);
                return;
            }
            AppWindowEvent::DisksChanged
            | AppWindowEvent::FilesOver(_)
            | AppWindowEvent::ExternalDrop(_)
            | AppWindowEvent::KeyUp { .. } => {}
        }
        self.settle_window(window);
    }

    fn take_deferred_modal(&mut self, window: &mut MakoAppWindow) -> Option<ModalTask> {
        self.next_modal(window)
    }
}

impl StoreApp {
    /// The press is over, wherever it was.
    fn let_go(&mut self) {
        self.choosing = false;
        self.grab = None;
        let was = self.pressed.take();
        self.mark_spot(was);
        if self.lights.state.pressed.take().is_some() {
            self.lights_changed(true);
        }
    }

    /// While something moves, what else happens is drawn with its next frame. A page full of pictures
    /// that come one by one would otherwise be shown once for each, and the frames would wait.
    /// `moves`: there is a next frame.
    fn waits_for_its_frame(&self, moves: bool) -> bool {
        moves && !self.ticked && self.last_tick.is_some() && (self.passing.is_some() || !self.damage.full)
    }

    fn settle_window(&mut self, window: &mut MakoAppWindow) {
        if self.passing.is_none() && !self.damage.is_dirty() && self.slid == 0 && !self.moves() {
            window.set_animating(false);
            self.last_tick = None;
            return;
        }
        let shown = !(self.closing || self.out_of_sight || window.is_minimized());
        let moves = shown && self.moves();
        if self.damage.full {
            self.tell_window(window);
        }
        if self.waits_for_its_frame(moves) {
            window.set_animating(true);
            return;
        }
        self.paint(window);
        if !moves {
            self.last_tick = None;
        }
        window.set_animating(moves);
    }
}
