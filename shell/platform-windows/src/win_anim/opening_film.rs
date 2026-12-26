//! Films the second display as Mako's own programs open, each in its real window with its real glass,
//! by the same way the worker opens them, and measures what changes as the animation hands over to
//! the window: nothing may. The desk behind is striped, so that glass without its blur is seen.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use finder_core::{FinderThemeMode, LocalDateTime, ViewMode};
use finder_render::{FinderRenderContext, FinderRenderer};
use finder_ui::{DirtyRegion, FinderController, KeyCode, UiInput};
use shell_core::ScreenRect;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{CreateBitmap, CreatePatternBrush};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use super::blink_tests::{colour_window, pump, second_display, show};
use super::capture::{BackdropCapturer, CoverageProbe, SnapshotCache, create_winrt_d3d_device};
use super::hooks::KnownWindowRegistry;
use super::renderer::OverlayRenderer;
use super::shadow_film::{Frame, film, in_front, settle, wait};
use super::{
    activate_window, follow_opening, launch, monitor_bounds_for_hwnd, opening, poll_in_flight_captures,
    show_launched_window,
};
use mako_chrome::ChromeHitTarget;
use crate::dock_capture::{DockCapture, adapter_for_rect};
use crate::dwm_capture::WakeEvent;
use crate::app_window::WinCursor;
use crate::tracker::{RESTORE_SIGNAL_PENDING, RESTORE_SIGNAL_READY};
use crate::finder_window::{
    FinderBarMenu, FinderWindow, FinderWindowCtx, FinderWindowEvent, FinderWindowHandler,
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Program {
    Finder,
    Settings,
    Store,
}

/// The Finder's window with its own drawing and made-up files.
struct Files {
    controller: FinderController,
    renderer: FinderRenderer,
    pixels: Vec<u32>,
    glass: f32,
}

impl Files {
    fn paint(&mut self, window: &mut FinderWindowCtx<'_>) {
        let (width, height, _) = window.client_size_and_dpi();
        let glass = self.controller.layout.sidebar_rect.right();
        if (glass - self.glass).abs() > 0.5 {
            self.glass = glass;
            window.set_glass_width(glass);
        }
        let dirty = self.controller.take_dirty();
        if dirty.is_empty() {
            return;
        }
        self.pixels.resize((width * height) as usize, 0);
        let now_local = LocalDateTime { year: 2026, month: 12, day: 4, hour: 18, minute: 0, second: 0 };
        let ctx = FinderRenderContext {
            controller: &self.controller,
            os_icons: &HashMap::new(),
            now_local,
            glass_backdrop: window.has_glass_backdrop(),
            film: None,
        };
        let painted =
            self.renderer.paint(&ctx, dirty, width as usize, height as usize, &mut self.pixels);
        window.present_moved(width, height, &self.pixels, &painted.moved, &painted.rects).unwrap();
    }
}

impl FinderWindowHandler for Files {
    fn chrome_hit_test(&self, x: f32, y: f32) -> ChromeHitTarget {
        self.controller.chrome_hit_test(x, y)
    }

    fn cursor_shape(&self) -> WinCursor {
        WinCursor::Arrow
    }

    fn on_event(&mut self, window: &mut FinderWindowCtx<'_>, event: FinderWindowEvent) {
        if let FinderWindowEvent::FocusChanged(focused) = event {
            self.controller.handle_input(UiInput::FocusChanged(focused));
        }
        // Only so that it changes while it grows: the first row is chosen.
        if let FinderWindowEvent::KeyDown { .. } = event {
            let mods = Default::default();
            self.controller.handle_input(UiInput::KeyDown { key: KeyCode::Down, mods });
        }
        self.paint(window);
    }

    fn menus(&mut self) -> Vec<FinderBarMenu> {
        Vec::new()
    }
}

/// Runs `program` on this thread until it is told to end, and says which window it has.
fn run(program: Program, place: ScreenRect, dark: bool, made: impl FnOnce(HWND)) {
    match program {
        Program::Settings => crate::settings::run_filmed(place, dark, made),
        Program::Store => crate::store::run_filmed(place, dark, made),
        Program::Finder => {
            use shell_ports::FontSourcePort;
            let mut window = FinderWindow::create(place, "Finder", dark).unwrap();
            window.open_quietly();
            let theme = if dark { FinderThemeMode::Dark } else { FinderThemeMode::Light };
            let model = crate::finder_snapshot::model(ViewMode::List, crate::finder_snapshot::files(), theme);
            let (width, height, scale) = window.client_size_and_dpi();
            let mut controller = FinderController::new(model, width as f32, height as f32, scale);
            controller.mark_dirty(DirtyRegion::FULL);
            let fonts = crate::finder_fonts::Win32FontSource.load_ui_fonts();
            let mut files =
                Files { controller, renderer: FinderRenderer::new(&fonts), pixels: Vec::new(), glass: 0.0 };
            made(window.hwnd());
            window.run_event_loop(&mut files);
        }
    }
}

/// A desk of stripes, 24 pixels each of three colours far apart.
fn striped_desk(place: ScreenRect) -> HWND {
    const SIDE: usize = 72;
    let stripes: Vec<u32> = (0..SIDE * SIDE)
        .map(|i| [0x00E0_4040, 0x0040_C060, 0x0040_60E0][(i % SIDE + i / SIDE) / 24 % 3])
        .collect();
    let desk = colour_window(w!("MakoOpeningDesk"), 0, place);
    // SAFETY: The class is this test's own; its brush lives as long as the process.
    unsafe {
        let bitmap = CreateBitmap(SIDE as i32, SIDE as i32, 1, 32, Some(stripes.as_ptr().cast()));
        SetClassLongPtrW(desk, GCLP_HBRBACKGROUND, CreatePatternBrush(bitmap).0 as isize);
    }
    in_front(desk);
    show(desk, true);
    desk
}

struct Opening {
    stage: ScreenRect,
    window: ScreenRect,
    frames: Vec<Frame>,
    /// When the animation left the window to itself.
    over: Instant,
}

/// How far apart two pictures are in a part of them: the most any colour of a pixel is, of 255, how
/// many pixels are more than 2 apart, and the mean over the part.
#[derive(Clone, Copy, Default)]
struct Apart {
    most: u32,
    pixels: usize,
    mean: f64,
}

impl std::fmt::Display for Apart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:3}/255 in {:6} (mean {:5.2})", self.most, self.pixels, self.mean)
    }
}

/// The parts of the picture that are told apart.
const PARTS: [&str; 4] = ["left", "rest", "edge", "shadow"];

impl Opening {
    fn part_of(&self, i: usize) -> usize {
        let (x, y) = (
            i as i32 % self.stage.width + self.stage.x - self.window.x,
            i as i32 / self.stage.width + self.stage.y - self.window.y,
        );
        let inside = x.min(y).min(self.window.width - 1 - x).min(self.window.height - 1 - y);
        match inside {
            ..-2 => 3,
            -2..3 => 2,
            _ if x < 200 => 0,
            _ => 1,
        }
    }

    fn apart(&self, a: &Frame, b: &Frame) -> [Apart; 4] {
        let mut parts = [Apart::default(); 4];
        let mut size = [0usize; 4];
        for (i, (a, b)) in a.pixels.iter().zip(&b.pixels).enumerate() {
            let part = self.part_of(i);
            let by = [0, 8, 16].map(|c| (a >> c & 0xFF).abs_diff(b >> c & 0xFF)).into_iter().max().unwrap_or(0);
            size[part] += 1;
            parts[part].most = parts[part].most.max(by);
            parts[part].pixels += usize::from(by > 2);
            parts[part].mean += f64::from(by);
        }
        for (part, size) in parts.iter_mut().zip(size) {
            part.mean /= size.max(1) as f64;
        }
        parts
    }

    /// The most any pixel inside the window differs, its rounded corners left out. A window brought
    /// forward is in the copy behind it, so the soft edge of its corners is drawn twice until the
    /// animation goes.
    fn inside(&self, a: &Frame, b: &Frame) -> u32 {
        const CORNER: i32 = 32;
        (0..a.pixels.len())
            .filter(|&i| {
                let x = i as i32 % self.stage.width + self.stage.x - self.window.x;
                let y = i as i32 / self.stage.width + self.stage.y - self.window.y;
                let (side, end) = (x.min(self.window.width - 1 - x), y.min(self.window.height - 1 - y));
                side >= 2 && end >= 2 && !(side < CORNER && end < CORNER)
            })
            .map(|i| {
                let (a, b) = (a.pixels[i], b.pixels[i]);
                [0, 8, 16].map(|c| (a >> c & 0xFF).abs_diff(b >> c & 0xFF)).into_iter().max().unwrap_or(0)
            })
            .max()
            .unwrap_or(0)
    }

    /// Whether the desk in the corners of the stage is not the same as it ends as at rest: something
    /// else drew over the display, as a screen that dims does.
    fn covered_from_outside(&self) -> bool {
        let (w, h) = (self.stage.width as usize, self.stage.height as usize);
        let (ending, rest) = (&self.frames[self.last_of_motion()], &self.frames[self.frames.len() - 1]);
        [2 * w + 2, 3 * w - 3, (h - 3) * w + 2, (h - 2) * w - 3].into_iter().any(|at| {
            let (a, b) = (ending.pixels[at], rest.pixels[at]);
            [0, 8, 16].iter().any(|c| (a >> c & 0xFF).abs_diff(b >> c & 0xFF) > 40)
        })
    }

    /// The last frame of the animation, among [`Self::frames`].
    fn last_of_motion(&self) -> usize {
        self.frames.iter().rposition(|f| f.at <= self.over).expect("a frame of the animation")
    }

    fn save(&self, name: &str) {
        let Some(dir) = std::env::var_os("MAKO_SHADOW_FILM_DIR") else { return };
        let dir = std::path::PathBuf::from(dir).join(name);
        std::fs::create_dir_all(&dir).unwrap();
        for (n, frame) in self.frames.iter().enumerate() {
            let ms = frame.at.saturating_duration_since(self.frames[0].at).as_millis();
            let last = if n == self.last_of_motion() { "-last" } else { "" };
            let mut out = format!("P6 {} {} 255\n", self.stage.width, self.stage.height).into_bytes();
            out.extend(frame.pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
            std::fs::write(dir.join(format!("{n:03}-{ms:04}ms{last}.ppm")), out).unwrap();
        }
    }
}

/// A program that runs in a window of the test's.
struct Running {
    raw: isize,
    ends: u32,
    thread: std::thread::JoinHandle<()>,
}

impl Running {
    fn start(program: Program, place: ScreenRect, dark: bool) -> Self {
        let (tell, told) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            run(program, place, dark, move |hwnd| {
                // SAFETY: Read-only query of this thread.
                let thread = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
                tell.send((hwnd.0 as isize, thread)).unwrap();
            });
        });
        let until = Instant::now() + Duration::from_secs(8);
        loop {
            assert!(Instant::now() < until, "{program:?} never made its window");
            match told.try_recv() {
                Ok((raw, ends)) => return Self { raw, ends, thread },
                Err(_) => wait(1),
            }
        }
    }

    fn end(self) {
        // SAFETY: The test's own thread.
        unsafe { PostThreadMessageW(self.ends, WM_QUIT, WPARAM(0), LPARAM(0)) }.unwrap();
        self.thread.join().unwrap();
    }
}

/// Starts `program` at `place` and waits for it to be on screen.
fn shown(program: Program, place: ScreenRect, dark: bool) -> Running {
    let running = Running::start(program, place, dark);
    let until = Instant::now() + Duration::from_secs(3);
    // The cover it asks for is not for it: it is there already as the film begins.
    while Instant::now() < until {
        for (asker, _) in opening::drain_requests() {
            opening::reply(asker, false);
        }
        // SAFETY: Read-only state query.
        if unsafe { IsWindowVisible(HWND(running.raw as *mut _)) }.as_bool() {
            break;
        }
        wait(2);
    }
    wait(700);
    running
}

/// What a click on the Dock does with a window that is behind: it comes to the front, and has the
/// focus as far as it is told (nothing takes the real one).
fn bring_forward(raw: isize, ready: Arc<AtomicU8>) -> Box<dyn FnOnce() + Send> {
    Box::new(move || {
        in_front(HWND(raw as *mut _));
        let before = opening::FILMED_IN_FRONT.swap(raw, Ordering::AcqRel);
        for (window, active) in [(before, 0), (raw, 1)] {
            // SAFETY: The test's own windows, only posted to.
            unsafe { PostMessageW(Some(HWND(window as *mut _)), WM_ACTIVATE, WPARAM(active), LPARAM(0)) }
                .unwrap();
        }
        ready.store(RESTORE_SIGNAL_READY, Ordering::Release);
    })
}

/// Films `program` opening, over `behind` where one is: it was in front until then. With `clicked`,
/// `program` is there already, under `behind`, and is brought forward as from the Dock. With
/// `changes`, it draws something else as it grows, as a window whose content arrives late does.
fn open(
    program: Program,
    behind: Option<Program>,
    clicked: bool,
    changes: bool,
    dark: bool,
) -> Option<Opening> {
    let (_, _, display) = second_display()?;
    let window = ScreenRect::new(display.x + 300, display.y + 150, 880, 480);
    let below = ScreenRect::new(display.x + 200, display.y + 80, 880, 480);
    let stage = ScreenRect::new(below.x - 70, below.y - 45, 1120, 655);
    let desk = striped_desk(stage);
    let dock_at = ScreenRect::new(display.x + 500, display.bottom() - 60, 300, 40);
    let dock = colour_window(w!("MakoFilmDock"), 0x0040_4040, dock_at);
    show(dock, true);
    let adapter = adapter_for_rect(dock_at).expect("the second display's adapter");
    let capture = DockCapture::start_dwm_visual(dock, &[], adapter).expect("a capture for the glass");
    capture.request(stage, (300, 40));

    let mut r = OverlayRenderer::new().expect("renderer");
    r.set_glass_captures(vec![capture.source()]);
    r.prewarm_surface(display);
    let winrt = create_winrt_d3d_device(&r.dcomp().dxgi_device().unwrap()).unwrap();
    let wake = Arc::new(WakeEvent::new().unwrap());
    let mut cache = SnapshotCache::default();
    let cached = Arc::new(RwLock::new(HashSet::new()));
    // Of a shell in some other process, as the windows here are not of it.
    let mut registry = KnownWindowRegistry::new(4);
    let mut coverage = CoverageProbe::default();
    let dxgi = r.dcomp().dxgi_device().unwrap();
    let mut backdrop = BackdropCapturer::try_new(r.dcomp().device(), &dxgi, Arc::clone(&wake));
    assert!(backdrop.is_some(), "no live capture on this PC");
    let (mut in_flight, mut minimized) = (Vec::new(), HashMap::new());
    let (mut next_frame_at, mut immediate) = (None, false);
    opening::TEST_OVERLAY.store(r.overlay_hwnd().0 as isize, Ordering::Release);
    let clicked_app = clicked.then(|| shown(program, window, dark));
    let behind = behind.map(|behind| shown(behind, below, dark));
    settle(&capture, stage);
    wait(100);

    let (stop, ready) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let camera = std::thread::spawn({
        let (stop, ready) = (Arc::clone(&stop), Arc::clone(&ready));
        move || film(stage, &stop, &ready)
    });
    while !ready.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(1));
    }
    wait(60);

    let app = clicked_app.unwrap_or_else(|| Running::start(program, window, dark));
    let raw = app.raw;
    let until = Instant::now() + Duration::from_secs(8);
    let hwnd = HWND(raw as *mut _);
    let (mut pending, mut grew, mut over) = (None, false, None);
    if clicked {
        let ready = Arc::new(AtomicU8::new(RESTORE_SIGNAL_PENDING));
        let bring = bring_forward(raw, Arc::clone(&ready));
        grew = activate_window(
            raw, ready, bring, None, &winrt, &wake, &mut registry, &mut in_flight, &mut cache, &cached,
            &mut r,
        )
        .is_some();
        assert!(grew, "{program:?} came forward plain");
    }
    while over.is_none() {
        assert!(Instant::now() < until, "{program:?} never opened");
        pump();
        for (asker, ask) in opening::drain_requests() {
            // Under load the window behind may have given up waiting, and its ask be heard only now.
            if asker != raw {
                opening::reply(asker, false);
                continue;
            }
            assert_eq!(ask, opening::Ask::Opening);
            let asked = launch::PendingLaunch::new(raw, "mako-film".into(), Instant::now());
            // As the shell does on an ask.
            backdrop.as_mut().unwrap().prepare(monitor_bounds_for_hwnd(hwnd));
            let covered = launch::cover(raw, &asked, &mut r);
            assert!(covered, "{program:?} was not covered");
            pending = Some(asked);
            opening::reply(asker, covered);
        }
        // SAFETY: Read-only state query.
        if unsafe { IsWindowVisible(hwnd) }.as_bool()
            && let Some(asked) = pending.take()
        {
            grew = show_launched_window(
                raw, &asked, &winrt, &wake, &mut registry, &mut in_flight, &mut cache, &cached,
                &mut coverage, &mut r,
            );
            assert!(grew, "{program:?} opened plain");
            follow_opening(raw, &winrt, &wake, &mut backdrop, &mut in_flight, &r);
            if changes {
                // Posted to the test's own window, which needs no focus to hear it.
                // SAFETY: Posts a key to a window of this test.
                unsafe {
                    PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(0x28), LPARAM(0)).unwrap();
                }
            }
        }
        backdrop.as_mut().unwrap().poll_wallpaper(r.dcomp().device());
        poll_in_flight_captures(
            Instant::now(), Duration::from_micros(16_667), &winrt, &wake, None, &mut in_flight,
            &mut backdrop, &mut cache, &cached, &mut registry, &mut minimized, &mut r,
            &mut next_frame_at, &mut immediate,
        );
        let _ = r.render_frame(Instant::now());
        if grew && !r.has_active() {
            over = Some(Instant::now());
        }
        // SAFETY: Waits for the next composed frame.
        let _ = unsafe { DwmFlush() };
    }
    wait(900);
    stop.store(true, Ordering::Release);
    let frames = camera.join().unwrap();
    opening::TEST_OVERLAY.store(0, Ordering::Release);
    opening::FILMED_IN_FRONT.store(0, Ordering::Release);
    app.end();
    if let Some(behind) = behind {
        behind.end();
    }
    r.cancel_all();
    drop(capture);
    for window in [dock, desk] {
        // SAFETY: Test-owned windows.
        let _ = unsafe { DestroyWindow(window) };
    }
    // SAFETY: The screen without them, for the next one.
    let _ = unsafe { DwmFlush() };
    Some(Opening { stage, window, frames, over: over.unwrap() })
}

#[test]
#[ignore = "draws on the second display"]
fn nothing_changes_as_an_opening_hands_over_to_its_window() {
    let only = std::env::var("MAKO_FILM_ONLY").ok();
    let mut wrong = Vec::new();
    let scenes = [
        (Program::Finder, None),
        (Program::Settings, None),
        (Program::Store, None),
        (Program::Settings, Some(Program::Finder)),
        (Program::Finder, Some(Program::Settings)),
        (Program::Finder, Some(Program::Finder)),
    ]
    .map(|(program, behind)| (program, behind, false, false));
    // A click on the Dock, with the window behind another.
    let clicks = [(Program::Finder, Program::Settings), (Program::Settings, Program::Finder)]
        .map(|(program, front)| (program, Some(front), true, false));
    let changing = [(Program::Finder, None, false, true)];
    for (program, behind, clicked, changes) in scenes.into_iter().chain(clicks).chain(changing) {
        for dark in [true, false] {
            let over = behind.map_or_else(
                || if changes { "changing".into() } else { "alone".to_string() },
                |behind| format!("{}{behind:?}", if clicked { "clickedUnder" } else { "over" }),
            );
            let name = format!("{program:?}-{over}-{}", if dark { "dark" } else { "light" });
            if only.as_ref().is_some_and(|only| !name.contains(only.as_str())) {
                continue;
            }
            // Under load frames are missed, by the camera or by the animation itself: the last one of
            // it on film is then from the middle of it, which says nothing of how it ended.
            let mut film = None;
            for _ in 0..4 {
                let Some(taken) = open(program, behind, clicked, changes, dark) else { return };
                let last = taken.last_of_motion();
                let at = |n: usize| taken.frames[n].at;
                let near = taken.over.saturating_duration_since(at(last)) <= Duration::from_millis(40)
                    && at(last).saturating_duration_since(at(last.saturating_sub(1)))
                        <= Duration::from_millis(35);
                let clean = near && !taken.covered_from_outside();
                film = Some(taken);
                if clean {
                    break;
                }
                eprintln!("{name}: frames missed or the display covered as it ended, filmed again");
            }
            let film = film.expect("a film");
            film.save(&name);
            let last = film.last_of_motion();
            let rest = film.frames.len() - 1;
            eprintln!("{name}: {} frames, {} of them after the animation", film.frames.len(), rest - last);
            for n in last.saturating_sub(5)..rest {
                let at = film.frames[n].at;
                let from_over = if at > film.over {
                    (at - film.over).as_secs_f64() * 1e3
                } else {
                    -(film.over - at).as_secs_f64() * 1e3
                };
                let sign = if n == last { "last" } else { "    " };
                eprint!("  {n:3} {from_over:7.1} ms {sign} against rest:");
                for (part, apart) in PARTS.iter().zip(film.apart(&film.frames[n], &film.frames[rest])) {
                    eprint!("  {part} {apart}");
                }
                eprintln!();
            }
            if clicked {
                // Marbles coming on have gone most of the way by then; one still grey where it ends
                // up red is some 170 apart.
                let most = film.inside(&film.frames[last], &film.frames[rest]);
                eprintln!("  inside the window, at the last frame: {most}/255");
                if most > 80 {
                    wrong.push(name);
                }
            } else if film.apart(&film.frames[last], &film.frames[rest]).iter().any(|part| part.most > 8) {
                wrong.push(name);
            }
        }
    }
    assert!(wrong.is_empty(), "it is seen as the animation ends: {wrong:?}");
}
