//! *Get Info*: a window with what is known of a file, a folder, a disk or several of them, and
//! what can be changed right there: its name, its tags, a comment, whether it is locked or hidden,
//! what opens it, who may do what with it.
//!
//! At its top is the picture, whose colours the rest of the window takes a little of, and at its end
//! the tabs, on glass. All of it stands still but for what the person moves, and then only what
//! changed is painted again.
//!
//! It runs in a process of its own, as Quick Look does, so it stays when the Finder is closed and a
//! file that cannot be read takes nothing else with it.

mod facts;
mod glide;
mod icon;
mod layout;
mod paint;
mod permissions;
mod signs;
mod view;
mod wash;

use std::cell::Cell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime};

use mako_chrome::{
    ChromeAction, ChromeAnimation, ChromeHitTarget, ChromeLayout, ChromeRect, ChromeStyle, TrafficLightMetrics,
    TrafficLightSide, WindowCapabilities, WindowChromeState,
};
use mako_ui::{RectF, TextEngine, ThemeTokens, inflate};
use shell_core::{Appearance, DockConfig, DockTheme, ScreenRect, set_active_language};
use shell_ports::{FilesystemPort, FontSourcePort};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, HTCAPTION, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_NCLBUTTONDBLCLK,
    WM_NCLBUTTONDOWN,
};

pub(crate) use facts::entry_of;
pub use icon::of_folder as folder_icon;
use facts::{Found, Info, Teller, entry_of_disk, place_of};
use layout::{BAR, CORNER, Deed, NARROW, WIDTH, whole};
use paint::Painter;
use view::{Answer, Ask, Shelf, Step, View};

use crate::app_window::{
    AppWindowConfig, AppWindowEvent, AppWindowHandler, MakoAppWindow, ModalTask, WinCursor,
    windows_apps_use_dark_theme,
};
use crate::desktop::shell_open;
use crate::dpi::{monitor_metrics_near, system_ui_language};
use crate::finder_fonts::Win32FontSource;
use crate::finder_fs::{Win32DirWatcher, Win32Filesystem};
use crate::finder_window::{MenuCapture, start_menu_capture, wait_for_menu_capture};
use crate::glass_menu::{AnchorPlacement, GlassBackdropContext, show_glass_menu};
use crate::glass_panels::show_confirm_dialog;

const ARG: &str = "--get-info";
/// Before the place of the window it is asked for in.
const NEAR: &str = "--near=";
/// The most windows one press opens; more items than that are told of together.
const MOST_WINDOWS: usize = 8;
/// The least the window can be made, in DIPs.
const LEAST: (i32, i32) = (NARROW as i32, 320);
/// How long the window waits to open with what is read on the side already in it.
const PATIENCE: Duration = Duration::from_millis(120);

/// The window itself is never as large as the display, but its green Marble is there: it makes the
/// window as tall as what it says.
const CAPABILITIES: WindowCapabilities = WindowCapabilities {
    closable: true,
    minimizable: true,
    maximizable: true,
    resizable: true,
};

/// Opens a window for each of `paths`, or one for all where they are many or `together`.
pub fn show(paths: &[PathBuf], together: bool, asked_in: Option<ScreenRect>) {
    let here = std::env::current_exe().ok();
    let finder = crate::default_apps::sibling_mako_exe("mako-finder.exe").or(here);
    let Some(finder) = finder.filter(|_| !paths.is_empty()) else {
        return;
    };
    // SAFETY: Hands on the right to come to the front, which the key pressed gave.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let each = if together || paths.len() > MOST_WINDOWS { paths.len() } else { 1 };
    let near = asked_in.map(|rect| format!("{NEAR}{},{},{},{}", rect.x, rect.y, rect.width, rect.height));
    for some in paths.chunks(each) {
        let _ = std::process::Command::new(&finder).arg(ARG).args(&near).args(some).spawn();
    }
}

struct InfoWindow {
    view: View,
    chrome_layout: ChromeLayout,
    chrome_state: WindowChromeState,
    chrome_anim: ChromeAnimation,
    frame: Vec<u32>,
    system_reduce_motion: bool,
    os_dark: bool,
    last_tick: Instant,
    found: Receiver<Found>,
    title: String,
    /// Its height is on its way: its shadow is not made anew for each frame.
    grows: bool,
    /// It closes once what it asks is answered.
    closing: bool,
    asked: Option<Ask>,
    answer: Rc<Cell<Option<Answer>>>,
    menu_capture: Option<MenuCapture>,
    /// Of the folders the files are in, and of the one Mako keeps things in.
    _watchers: Vec<Win32DirWatcher>,
}

/// The Marbles of a small window whose bar is `bar` tall.
pub(crate) fn chrome_layout(
    size: (usize, usize),
    scale: f32,
    bar: f32,
    capabilities: WindowCapabilities,
) -> ChromeLayout {
    chrome_layout_from(size, scale, (14.0, bar), capabilities)
}

/// The same, `from.0` from the window's side.
fn chrome_layout_from(
    size: (usize, usize),
    scale: f32,
    from: (f32, f32),
    capabilities: WindowCapabilities,
) -> ChromeLayout {
    let style = ChromeStyle::UnifiedTitlebar {
        height_dip: from.1,
        side: TrafficLightSide::Left,
        margin_x_dip: from.0,
    };
    let metrics = TrafficLightMetrics::MACOS_STANDARD;
    ChromeLayout::compute(size.0 as f32, size.1 as f32, scale, style, capabilities, false, metrics)
}

/// Those of this window, further in than others': its corners are rounder.
fn marbles(size: (usize, usize), scale: f32) -> ChromeLayout {
    chrome_layout_from(size, scale, (18.0, BAR), CAPABILITIES)
}

impl InfoWindow {
    /// How tall the window goes to be now: what it says, down to the end of the display.
    fn height_now(&self, window: &MakoAppWindow) -> usize {
        let height = self.view.wanted().round();
        if height as usize == self.view.size.1 {
            return self.view.size.1;
        }
        let rect = window.window_rect();
        let work = monitor_metrics_near(Some(rect)).work_area;
        // One that was dragged past the end is not cut there.
        let most = (work.y + work.height - rect.y).max(rect.height) as f32;
        let least = (LEAST.1 as f32 * self.view.painter.scale).ceil();
        height.min(most).max(least) as usize
    }

    fn draw(&mut self, window: &mut MakoAppWindow) {
        let moves = self.view.step() | self.chrome_anim.is_animating();
        let (width, before) = self.view.size;
        if width == 0 || before == 0 {
            return;
        }
        let height = self.height_now(window);
        if height != before {
            if !std::mem::replace(&mut self.grows, true) {
                crate::settings_shadow::observe(window.hwnd(), WM_ENTERSIZEMOVE, 0);
            }
            self.view.size.1 = height;
            self.chrome_layout = marbles(self.view.size, self.view.painter.scale);
        }
        self.view.set_bounds();
        if height < before {
            window.set_height(height as i32);
        }
        self.paint(window);
        // What it says is there before the room for it is, so nothing empty ever shows.
        if height > before {
            window.set_height(height as i32);
        }
        if !moves && std::mem::take(&mut self.grows) {
            crate::settings_shadow::observe(window.hwnd(), WM_EXITSIZEMOVE, 0);
        }
        let title = self.view.info.title();
        if title != self.title {
            window.set_title(&title);
            self.title = title;
        }
        window.set_animating(moves);
    }

    /// Paints what changed since the last frame, and has the window show no more than that again.
    fn paint(&mut self, window: &mut MakoAppWindow) {
        let (w, h) = self.view.size;
        let parts = self.view.paint(&mut self.frame, (&self.chrome_layout, &self.chrome_state, &self.chrome_anim));
        let parts: Vec<ScreenRect> =
            parts.iter().map(|part| ScreenRect::new(part.x0, part.y0, part.x1 - part.x0, part.y1 - part.y0)).collect();
        let _ = window.present_rects(w as u32, h as u32, &self.frame, &parts);
    }

    /// The Marbles go where they are to be from how they are.
    fn marbles_change(&mut self) {
        self.chrome_anim.sync_targets(&self.chrome_state);
        self.touch_marbles();
    }

    fn touch_marbles(&mut self) {
        let at = self.chrome_layout.traffic_lights.group_rect;
        let at = RectF::new(at.x, at.y, at.width, at.height);
        self.view.touch_rect(inflate(at, 6.0 * self.view.painter.scale));
    }

    /// Keeps what was being written, and closes unless there is something to ask first.
    fn close(&mut self, window: &mut MakoAppWindow) {
        self.view.focus(None, false);
        self.view.keep_comment();
        self.closing = self.view.ask.is_some();
        if self.closing {
            self.view.lay_out(false);
            self.draw(window);
        } else {
            window.request_close();
        }
    }

    /// Takes in all that was found by now. Returns whether there was anything.
    fn hear(&mut self, window: Option<&mut MakoAppWindow>) -> bool {
        let mut heard = Vec::new();
        while let Ok(found) = self.found.try_recv() {
            heard.push(found);
        }
        let any = !heard.is_empty();
        let looks = heard.iter().any(|found| matches!(found, Found::Look));
        heard.into_iter().for_each(|found| self.view.hear(found));
        if let Some(window) = window.filter(|_| looks) {
            self.look_as_mako_does(window);
        }
        any
    }

    /// The person changed how Mako looks, or its language.
    fn look_as_mako_does(&mut self, window: &mut MakoAppWindow) {
        let language = shell_core::i18n::active_language();
        let appearance = take_appearance();
        self.view.painter.appearance = appearance;
        self.view.painter.tokens = ThemeTokens::from_appearance(&appearance, self.os_dark);
        self.view.dress_anew();
        window.set_dark_mode(appearance.interface.dark(self.os_dark));
        self.reduce_motion();
        if shell_core::i18n::active_language() != language {
            self.view.look_anew();
        }
    }

    fn reduce_motion(&mut self) {
        let reduced = self.view.painter.appearance.reduce_motion || self.system_reduce_motion;
        self.view.set_reduced_motion(reduced);
        self.chrome_anim.set_reduced_motion(reduced);
    }
}

impl AppWindowHandler for InfoWindow {
    fn chrome_hit_test(&self, x: f32, y: f32) -> ChromeHitTarget {
        let rect = |rect: RectF| ChromeRect::new(rect.x, rect.y, rect.width, rect.height);
        // The window is moved by its picture too.
        let (hero, ours) = self.view.handle();
        let ours: Vec<ChromeRect> = ours.into_iter().map(rect).collect();
        self.chrome_layout.hit_test(x, y, &ours, &[rect(hero)])
    }

    fn cursor_shape(&self) -> WinCursor {
        match self.view.hovered {
            Some(Deed::Name | Deed::Comments) => WinCursor::Text,
            _ => WinCursor::Arrow,
        }
    }

    fn on_event(&mut self, window: &mut MakoAppWindow, event: AppWindowEvent) {
        let before = self.view.now;
        self.view.now = Instant::now().max(self.view.now);
        let ticks = matches!(event, AppWindowEvent::AnimationTick);
        match event {
            AppWindowEvent::KeyDown { vk, mods } => match self.view.key(vk, mods) {
                Step::Close => return self.close(window),
                Step::Done => {}
                Step::Ignored => return,
            },
            AppWindowEvent::Char(letter) => {
                if !self.view.letter(letter) {
                    return;
                }
            }
            AppWindowEvent::Wheel { delta_y, travel, .. } if delta_y != 0.0 => {
                self.view.wheel(travel);
            }
            AppWindowEvent::MouseMove { x, y, .. } => {
                let lights = self.chrome_state.on_pointer_move(&self.chrome_layout.traffic_lights, x, y);
                if lights {
                    self.marbles_change();
                }
                if !(self.view.point(Some((x, y))) | lights) {
                    return;
                }
            }
            AppWindowEvent::MouseLeave => {
                if self.chrome_state.on_pointer_leave() {
                    self.marbles_change();
                }
                self.view.point(None);
            }
            AppWindowEvent::MouseDown { x, y, button: 0, mods } => {
                if self.chrome_state.on_pointer_down(&self.chrome_layout.traffic_lights, x, y) {
                    self.marbles_change();
                } else {
                    self.view.press(x, y, mods.shift);
                }
            }
            AppWindowEvent::MouseDown { x, y, button: 1, .. } => self.view.press_for_menu(x, y),
            AppWindowEvent::DoubleClick { x, y, .. } => {
                if self.chrome_state.on_pointer_down(&self.chrome_layout.traffic_lights, x, y) {
                    self.marbles_change();
                } else {
                    self.view.press_twice(x, y);
                }
            }
            AppWindowEvent::MouseUp { x, y, button: 0, .. } => {
                let update = self.chrome_state.on_pointer_up(&self.chrome_layout.traffic_lights, x, y);
                self.marbles_change();
                match update.action {
                    Some(ChromeAction::Close) => return self.close(window),
                    Some(ChromeAction::Minimize) => window.minimize(),
                    Some(ChromeAction::ToggleMaximize) => self.view.zoom_window(),
                    None => {}
                }
                self.view.let_go(x, y);
                self.view.point(Some((x, y)));
            }
            AppWindowEvent::FocusChanged(focused) => {
                if focused {
                    self.view.came_back();
                } else {
                    self.view.keep_comment();
                }
                self.chrome_state.on_focus_changed(focused);
                self.marbles_change();
            }
            AppWindowEvent::AnimationTick => {
                let now = Instant::now();
                let dt = now.duration_since(self.last_tick).as_secs_f32().clamp(0.001, 0.05);
                self.last_tick = now;
                // A little ago, but never before what was already shown.
                self.view.now = window.refreshed_at().max(before);
                self.view.tick(now, dt);
                if self.chrome_anim.is_animating() {
                    self.touch_marbles();
                }
                self.chrome_anim.step(dt);
            }
            AppWindowEvent::FilesOver(at) => self.view.files_over(at),
            AppWindowEvent::ExternalDrop(files) => self.view.files_dropped(files),
            AppWindowEvent::DisksChanged if self.view.info.disk.is_some() => self.view.hear(Found::Around),
            AppWindowEvent::WorkerWake => {
                let heard = self.hear(Some(window));
                if let (Some(ask), Some(answer)) = (self.asked.take(), self.answer.take()) {
                    self.view.answered(&ask, answer);
                } else if !heard {
                    return;
                }
                if self.view.gone || self.closing && self.view.ask.is_none() {
                    return window.request_close();
                }
                self.view.lay_out(false);
            }
            AppWindowEvent::Resized { width, height, dpi_scale, .. } => {
                let size = (width as usize, height as usize);
                let scale = std::mem::replace(&mut self.view.painter.scale, dpi_scale);
                if size == self.view.size && scale == dpi_scale {
                    return;
                }
                self.view.size = size;
                self.chrome_layout = marbles(size, dpi_scale);
                if scale != dpi_scale {
                    // There it goes back to being as tall as what it says.
                    self.view.scale_changed();
                }
                self.view.lay_out(true);
                if scale == dpi_scale {
                    self.view.held_at(size.1 as f32);
                }
            }
            AppWindowEvent::SystemThemeChanged(dark) => {
                self.os_dark = dark;
                self.view.painter.tokens = ThemeTokens::from_appearance(&self.view.painter.appearance, dark);
                self.view.dress_anew();
                window.set_dark_mode(self.view.painter.appearance.interface.dark(dark));
            }
            AppWindowEvent::SystemMotionChanged(reduced) => {
                self.system_reduce_motion = reduced;
                self.reduce_motion();
            }
            AppWindowEvent::CaptureLost => self.view.lose_pointer(),
            AppWindowEvent::CloseRequested => return self.close(window),
            // Windows asks for it at each new height, and the next frame is on its way.
            AppWindowEvent::PaintRequested if self.grows => return,
            AppWindowEvent::PaintRequested => self.view.touch_all(),
            _ => return,
        }
        if !ticks {
            self.last_tick = Instant::now();
        }
        self.draw(window);
    }

    /// Two presses on the title bar are the green Marble, as on the Mac. Windows does nothing with
    /// them where a window cannot be maximized. One is outside of whatever is being written.
    fn raw_message(&mut self, window: &mut MakoAppWindow, msg: u32, on: usize, _at: isize) -> Option<isize> {
        if on != HTCAPTION as usize || !matches!(msg, WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK) {
            return None;
        }
        self.view.now = Instant::now().max(self.view.now);
        if msg == WM_NCLBUTTONDOWN {
            if self.view.marks.focused.is_some() {
                self.view.focus(None, false);
                self.view.lay_out(false);
                self.draw(window);
            }
            // Windows goes on to move the window.
            return None;
        }
        self.view.zoom_window();
        self.draw(window);
        Some(0)
    }

    /// The menu or the question that something in the window asked for.
    fn take_deferred_modal(&mut self, window: &mut MakoAppWindow) -> Option<ModalTask> {
        let ask = self.view.ask.take()?;
        window.release_pointer();
        let rect = |deed: Deed| self.view.rect_of(deed).unwrap_or_default();
        let end = whole(12.0, self.view.painter.scale);
        // Under what opens it, and that of a text where the pointer is, as the Finder's own are.
        let (at, placement) = match ask {
            Ask::Words { at, .. } | Ask::Told { at, .. } => (at, AnchorPlacement::Above),
            Ask::Privilege(n) => {
                let row = rect(Deed::Person(n));
                ((row.right() - end, row.bottom() - end * 0.5), AnchorPlacement::BelowRight)
            }
            Ask::People => {
                let row = rect(Deed::Add);
                ((row.x + end, row.bottom() - end * 0.5), AnchorPlacement::BelowLeft)
            }
            Ask::Rights | Ask::Extension(_) | Ask::Apply => {
                let more = rect(Deed::Rights);
                ((more.right(), more.bottom()), AnchorPlacement::BelowRight)
            }
        };
        let (entries, question) = (self.view.menu(&ask), self.view.question(&ask));
        let anchor = window.client_to_screen(at.0, at.1);
        let (monitor, scale) = (window.monitor_rect(), self.view.painter.scale);
        let appearance = self.view.painter.appearance;
        let theme = DockTheme::from_mode(appearance.glass_mode(self.os_dark)).with_appearance(appearance, self.os_dark);
        let dcomp = window.ensure_dcomp_ctx();
        if self.menu_capture.is_none() {
            self.menu_capture = dcomp.as_deref().map(start_menu_capture);
        }
        let (capture, answer) = (self.menu_capture.clone(), Rc::clone(&self.answer));
        self.asked = Some(ask);
        Some(Box::new(move || {
            let capture = capture.as_ref().and_then(wait_for_menu_capture);
            let backdrop = GlassBackdropContext {
                dcomp_ctx: dcomp.as_deref(),
                capture_source: capture.as_ref(),
                dock_material: true,
                liquid_droplet: placement == AnchorPlacement::Above,
                ..Default::default()
            };
            answer.set(match question {
                Some([title, body, yes, no]) => {
                    let yes = show_confirm_dialog(monitor, &theme, scale, &title, &body, &yes, &no, false, backdrop);
                    Some(Answer::Yes(yes))
                }
                None => show_glass_menu(anchor, monitor, placement, &theme, scale, &entries, backdrop)
                    .map(Answer::Row),
            });
            Some(Box::new(|window, handler| handler.on_event(window, AppWindowEvent::WorkerWake)))
        }))
    }
}

/// What [`show`] says of a place.
pub(crate) fn rect_of(told: &str) -> Option<ScreenRect> {
    let numbers: Vec<i32> = told.split(',').map(|number| number.parse().ok()).collect::<Option<_>>()?;
    let [x, y, width, height] = numbers[..] else { return None };
    Some(ScreenRect::new(x, y, width, height))
}

/// How Mako looks, and its language, which is this process's from then on.
pub(crate) fn take_appearance() -> Appearance {
    let config = std::fs::read_to_string(crate::settings::dock_config_path()).ok();
    let config = config.and_then(|text| DockConfig::from_json_str(&text).ok());
    let appearance = config.map_or_else(Appearance::default, |config| config.appearance());
    set_active_language(appearance.menu_bar.language.resolve(system_ui_language()));
    appearance
}

/// Has the window look again when something changes in the folders the files are in, in what Mako
/// keeps of them at `tags`, or in how Mako looks.
fn watch(paths: &[PathBuf], tags: &Path, teller: &Teller) -> Vec<Win32DirWatcher> {
    let mut homes: Vec<&Path> = paths.iter().filter_map(|path| path.parent()).collect();
    homes.sort_unstable();
    homes.dedup();
    // Items that a search found may be anywhere; a watcher each is for those that are together.
    homes.truncate(MOST_WINDOWS);
    let around = homes.into_iter().map(|home| {
        let teller = teller.clone();
        Win32DirWatcher::start(home.to_path_buf(), move |_| {
            teller.say(Found::Around);
        })
    });
    let (tags, config, teller) = (tags.to_path_buf(), crate::settings::dock_config_path(), teller.clone());
    let changed = |path: &Path| std::fs::metadata(path).and_then(|meta| meta.modified()).ok();
    let mut before: (Option<SystemTime>, Option<SystemTime>) = (changed(&tags), changed(&config));
    let ours = config.parent().map(Path::to_path_buf);
    let kept = ours.and_then(|folder| {
        // Much else is kept in that folder, and says nothing here.
        Win32DirWatcher::start(folder, move |_| {
            let now = (changed(&tags), changed(&config));
            if now.0 != before.0 {
                teller.say(Found::Around);
            }
            if now.1 != before.1 {
                teller.say(Found::Look);
            }
            before = now;
        })
    });
    around.chain([kept]).flatten().collect()
}

/// The whole life of the window's process, or of a box of Windows' it opens. Returns whether `args`
/// were for either.
pub fn run(args: &[OsString]) -> bool {
    if args.first().and_then(|arg| arg.to_str()) != Some(ARG) {
        return shell_open::run_helper(args);
    }
    crate::dpi::enable_per_monitor_v2();
    let near = args.get(1).and_then(|arg| rect_of(arg.to_str()?.strip_prefix(NEAR)?));
    let paths = &args[1 + usize::from(near.is_some())..];
    let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).filter(|path| path.exists()).collect();
    if paths.is_empty() {
        return true;
    }
    let appearance = take_appearance();
    let os_dark = windows_apps_use_dark_theme();

    let drives = Win32Filesystem.list_drives().unwrap_or_default();
    let place = place_of(&paths[0], &drives);
    let disk = paths.first().filter(|path| paths.len() == 1 && path.parent().is_none());
    let disk = disk.and_then(|path| drives.into_iter().find(|drive| drive.root_path == **path));
    let entries = match &disk {
        Some(disk) => vec![entry_of_disk(disk)],
        None => paths.iter().map(|path| entry_of(path)).collect(),
    };
    let config = crate::settings::dock_config_path();
    let shelf = Shelf {
        tags: config.with_file_name("finder_tags.json"),
        state: config.with_file_name("finder_info.json"),
        tell_finder: crate::desktop::files::tell_finder,
    };
    let tags = shelf.tags.clone();
    let mut info = Info::new(entries, disk);
    info.place = place;
    info.refresh(&tags);
    View::measure_files(&mut info);
    info.reading = info.only().is_some() && info.disk.is_none();

    let monitor = monitor_metrics_near(near);
    let (work, scale) = (monitor.work_area, monitor.dpi_scale);
    let (tell, found) = channel();
    let teller = Teller { tell, window: Arc::default() };
    teller.look(&info, scale);
    let width = (WIDTH * scale).round() as i32;
    let step = (std::process::id() % 8) as i32 * (22.0 * scale) as i32;
    let window = MakoAppWindow::create(&AppWindowConfig {
        class_name: "MakoFileInfo".into(),
        title: info.title(),
        // Each a little below the last. How tall it is is known once it is laid out.
        initial_rect: ScreenRect::new(work.x + (work.width - width) / 2 + step, work.y + step, width, work.height / 2),
        min_size: LEAST,
        dark_mode: appearance.interface.dark(os_dark),
        enable_glass_backdrop: true,
        golden_gate_frame: true,
        accept_drops: true,
        auto_capture_on_lbutton: true,
        capabilities: WindowCapabilities { maximizable: false, ..CAPABILITIES },
    });
    let Ok(mut window) = window else {
        return true;
    };
    window.set_corner(CORNER);
    let (w, h, scale) = window.client_size_and_dpi();
    let _ = teller.window.set(window.wake_handle());
    let text = TextEngine::from_system_fonts(&Win32FontSource.load_ui_fonts());
    let painter = Painter::new(text, ThemeTokens::from_appearance(&appearance, os_dark), appearance, scale);
    let title = info.title();
    let view = View::new(info, painter, (w as usize, h as usize), teller.clone(), shelf);
    let chrome_state = WindowChromeState::new(CAPABILITIES);
    let mut app = InfoWindow {
        chrome_layout: marbles(view.size, scale),
        chrome_anim: ChromeAnimation::from_state(&chrome_state),
        chrome_state,
        frame: Vec::new(),
        system_reduce_motion: crate::app_kit::input::system_prefers_reduced_motion(),
        os_dark,
        last_tick: Instant::now(),
        found,
        title,
        grows: false,
        closing: false,
        asked: None,
        answer: Rc::default(),
        menu_capture: None,
        _watchers: watch(&paths, &tags, &teller),
        view,
    };
    app.reduce_motion();
    // Most of it takes no time to read: the window opens with it, and does not grow under the eyes.
    let until = Instant::now() + PATIENCE;
    // The kind's own facts, which are the last thing read of a file, and what opens it.
    let one = app.view.info.only().is_some() && app.view.info.disk.is_none();
    let mut due = usize::from(one) + usize::from(app.view.info.one_kind());
    while due > 0
        && let Ok(found) = app.found.recv_timeout(until.saturating_duration_since(Instant::now()))
    {
        due -= usize::from(matches!(found, Found::More(_) | Found::Programs(_)));
        app.view.hear(found);
    }
    // What came before there was a window to wake.
    app.hear(None);
    app.view.lay_out(true);
    // Nearer the top than the middle, and always whole where the display has room for it.
    let (rect, tall) = (window.window_rect(), app.view.wanted().round() as i32);
    let tall = tall.min(work.height - 16);
    let y = (work.y + work.height / 8 + step).min(work.y + work.height - tall - 8).max(work.y);
    window.place(ScreenRect::new(rect.x, y, rect.width, tall));
    app.view.size.1 = tall as usize;
    app.chrome_layout = marbles(app.view.size, scale);
    app.draw(&mut window);
    window.focus_and_restore();
    window.run_event_loop(&mut app);
    true
}

#[cfg(test)]
mod tests;
