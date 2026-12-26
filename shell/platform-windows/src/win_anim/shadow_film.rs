//! Films the second display as a window with Mako's shadow opens, goes into the Dock, comes back
//! and closes, and measures its shadow in every frame. Without what the app leaves on the window
//! (`settings_shadow::Cast`) the overlay draws none, as it did before: the first film of each.

use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use shell_core::ScreenRect;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::DXGI_OUTDUPL_FRAME_INFO;
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, RGN_OR, SetWindowRgn};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::core::{Interface, w};

use super::blink_tests::{anim, colour_window, play, pump, second_display, show};
use super::capture::{GpuTexture, SnapshotCache, create_winrt_d3d_device, extended_frame_bounds};
use super::renderer::{ActiveAnimation, AnimKind, Hold, HoldWatch, OverlayRenderer};
use super::{launch, look_before_activation};
use crate::app_window::apply_golden_gate_frame;
use crate::dock_capture::{DockCapture, adapter_for_rect};
use crate::dwm_capture::WakeEvent;
use crate::settings_shadow::{self, cast_by};

const DESK: u32 = 0x00C8_C8C8;
const PAPER: u32 = 0x0030_60A0;

/// What the app is told to do with its window, as `WM_APP`'s `wparam`.
#[derive(Clone, Copy)]
enum Do {
    Show = 1,
    Minimize,
    Close,
}

unsafe extern "system" fn app_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    settings_shadow::observe(h, m, w.0);
    // SAFETY: The test's own window, on its own thread. None of it takes the focus.
    unsafe {
        match m {
            WM_ACTIVATE => {}
            // As Mako's apps: it has a title bar, which nobody sees.
            WM_NCCALCSIZE if w.0 != 0 => {}
            WM_APP if w.0 == Do::Show as usize => {
                in_front(h);
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            }
            WM_APP if w.0 == Do::Minimize as usize => {
                let _ = ShowWindow(h, SW_SHOWMINNOACTIVE);
            }
            WM_APP if w.0 == Do::Close as usize => {
                let _ = DestroyWindow(h);
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(h, m, w, l),
        }
    }
    LRESULT(0)
}

/// In front of the windows that are not always on top, as an app's window is and no further: the
/// overlay goes over it. Of one that does not show now: for a moment it is on top of all.
pub(super) fn in_front(window: HWND) {
    // SAFETY: Moves a window of the test's own, which never takes the focus.
    unsafe {
        for place in [HWND_TOPMOST, HWND_NOTOPMOST] {
            let _ = SetWindowPos(window, Some(place), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

/// Gives the window the round corners an app of Mako's draws, which its shadow goes around.
fn round(window: HWND, size: (i32, i32), radius: f32) {
    let (half_x, half_y) = (size.0 as f32 / 2.0, size.1 as f32 / 2.0);
    // SAFETY: The window is the test's own, and has the whole region from here on.
    unsafe {
        let all = CreateRectRgn(0, 0, 0, 0);
        for y in 0..size.1 {
            let from_middle = (y as f32 + 0.5 - half_y).abs();
            let half = tidal_glass::math::continuous_corner_half_span(half_x, half_y, radius, from_middle);
            let row = CreateRectRgn((half_x - half).round() as i32, y, (half_x + half).round() as i32, y + 1);
            CombineRgn(Some(all), Some(all), Some(row), RGN_OR);
            let _ = DeleteObject(row.into());
        }
        SetWindowRgn(window, Some(all), false);
    }
}

/// A window with Mako's shadow, on a thread of its own as an app's is.
struct App {
    window: isize,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl App {
    fn start(place: ScreenRect, active: bool, dark: bool) -> Self {
        let (tell, told) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            let window = colour_window(w!("MakoFilmApp"), PAPER, place);
            // SAFETY: The test's own window and this thread's own messages.
            unsafe {
                SetWindowLongPtrW(window, GWLP_WNDPROC, app_proc as *const () as isize);
                SetWindowLongPtrW(window, GWL_STYLE, (WS_POPUP | WS_CAPTION).0 as isize);
                let frame = SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
                SetWindowPos(window, None, 0, 0, 0, 0, frame).unwrap();
                in_front(window);
                apply_golden_gate_frame(window, 26.0, dark);
                let scale = GetDpiForWindow(window) as f32 / 96.0;
                round(window, (place.width, place.height), 26.0 * scale);
                // It is only told that it is in front: nothing takes the focus.
                SendMessageW(window, WM_ACTIVATE, Some(WPARAM(active.into())), None);
                tell.send(window.0 as isize).unwrap();
                let mut m = MSG::default();
                while GetMessageW(&raw mut m, None, 0, 0).as_bool() {
                    DispatchMessageW(&raw const m);
                }
            }
        });
        Self { window: told.recv().unwrap(), thread: Some(thread) }
    }

    fn hwnd(&self) -> HWND {
        HWND(self.window as *mut c_void)
    }

    fn tell(window: isize, what: Do) {
        let window = HWND(window as *mut c_void);
        // SAFETY: A message to the test's own window.
        let _ = unsafe { PostMessageW(Some(window), WM_APP, WPARAM(what as usize), LPARAM(0)) };
    }

    /// Shows it and waits until its shadow is there as well.
    fn show(&self, own_shadow_only: bool) {
        Self::tell(self.window, Do::Show);
        let until = Instant::now() + Duration::from_secs(1);
        while Instant::now() < until && cast_by(self.hwnd()).is_none() {
            wait(2);
        }
        let cast = cast_by(self.hwnd()).expect("the app says how its shadow looks");
        // SAFETY: Read-only state query.
        while !unsafe { IsWindowVisible(HWND(cast.window as *mut c_void)) }.as_bool() {
            assert!(Instant::now() < until, "the app's own shadow never showed");
            wait(2);
        }
        if own_shadow_only {
            self.forget_cast();
        }
        wait(30);
        let mut real = RECT::default();
        // SAFETY: Read-only query of the test's own window.
        unsafe { GetWindowRect(self.hwnd(), &raw mut real) }.unwrap();
        let real = ScreenRect::new(real.left, real.top, real.right - real.left, real.bottom - real.top);
        assert_eq!(extended_frame_bounds(self.hwnd()), Some(real), "where the shadow is drawn around");
    }

    /// As an app from before this, or of someone else, which says nothing.
    fn forget_cast(&self) {
        // SAFETY: A property of the test's own window.
        let _ = unsafe { RemovePropW(self.hwnd(), w!("Mako.WindowShadow.v1")) };
        assert!(cast_by(self.hwnd()).is_none());
    }
}

impl Drop for App {
    fn drop(&mut self) {
        Self::tell(self.window, Do::Close);
        let _ = self.thread.take().map(std::thread::JoinHandle::join);
    }
}

pub(super) fn wait(ms: u64) {
    pump();
    std::thread::sleep(Duration::from_millis(ms));
}

pub(super) struct Frame {
    pub(super) at: Instant,
    pub(super) pixels: Vec<u32>,
}

/// Every frame the display showed of `stage` until `stop`.
pub(super) fn film(stage: ScreenRect, stop: &AtomicBool, ready: &AtomicBool) -> Vec<Frame> {
    let (adapter, output, display) = second_display().expect("display");
    let mut frames = Vec::new();
    let (mut device, mut context) = (None, None);
    // SAFETY: Test-owned device; the mapped rows are read within bounds.
    unsafe {
        D3D11CreateDevice(
            &adapter,
            windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
            Default::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&raw mut device),
            None,
            Some(&raw mut context),
        )
        .expect("device");
        let (device, context) = (device.unwrap(), context.unwrap());
        let screen = output.DuplicateOutput(&device).expect("duplication");
        let (w, h) = (stage.width as usize, stage.height as usize);
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w as u32,
            Height: h as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging = None;
        device.CreateTexture2D(&raw const desc, None, Some(&raw mut staging)).expect("staging");
        let staging = staging.unwrap();
        let (left, top) = ((stage.x - display.x) as u32, (stage.y - display.y) as u32);
        let part = D3D11_BOX {
            left,
            top,
            front: 0,
            right: left + w as u32,
            bottom: top + h as u32,
            back: 1,
        };
        ready.store(true, Ordering::Release);
        while !stop.load(Ordering::Acquire) {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut frame = None;
            if screen.AcquireNextFrame(50, &raw mut info, &raw mut frame).is_err() {
                continue;
            }
            if info.LastPresentTime != 0
                && let Some(tex) = frame.and_then(|f| f.cast::<ID3D11Texture2D>().ok())
            {
                // When it was put on screen, not when this thread got to it.
                let at = presented_at(info.LastPresentTime);
                context.CopySubresourceRegion(&staging, 0, 0, 0, 0, &tex, 0, Some(&raw const part));
                let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&raw mut map)).expect("map");
                let mut pixels = Vec::with_capacity(w * h);
                for y in 0..h {
                    let row = map.pData.cast::<u8>().add(y * map.RowPitch as usize).cast::<u32>();
                    pixels.extend_from_slice(std::slice::from_raw_parts(row, w));
                }
                context.Unmap(&staging, 0);
                if frames.last().is_none_or(|last: &Frame| last.pixels != pixels) {
                    frames.push(Frame { at, pixels });
                }
            }
            let _ = screen.ReleaseFrame();
        }
    }
    frames
}

/// The `Instant` of a time on the performance counter, which `Instant` counts in too.
fn presented_at(ticks: i64) -> Instant {
    let (mut now, mut each_second) = (0i64, 0i64);
    // SAFETY: Both only write to the number given.
    unsafe {
        QueryPerformanceCounter(&raw mut now).expect("a performance counter");
        QueryPerformanceFrequency(&raw mut each_second).expect("its rate");
    }
    let ago = now.saturating_sub(ticks).max(0) as u64;
    Instant::now() - Duration::from_micros(ago.saturating_mul(1_000_000) / each_second.max(1) as u64)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scene {
    Open,
    Minimize,
    Restore,
    Close,
    /// Closed by its app, with the close drawn ahead.
    CloseAhead,
}

struct Film {
    stage: ScreenRect,
    window: ScreenRect,
    /// Each one different from the one before it.
    frames: Vec<Frame>,
}

impl Film {
    /// The most any pixel around the window changed as the last frame came, of 255. Of a window that
    /// comes, that is where the app's own shadow takes over, unless it is the very same: then this
    /// is the last of the motion.
    fn last_change(&self) -> u32 {
        let [.., from, frame] = &self.frames[..] else { return 0 };
        self.around()
            .map(|i| {
                [0, 8, 16]
                    .map(|c| (frame.pixels[i] >> c & 0xFF).abs_diff(from.pixels[i] >> c & 0xFF))
                    .into_iter()
                    .max()
                    .unwrap_or(0)
            })
            .max()
            .unwrap_or(0)
    }

    /// Whether some other window came over the desk meanwhile: its corners are out of all this.
    fn disturbed(&self) -> bool {
        let (w, h) = (self.stage.width as usize, self.stage.height as usize);
        let corners = [0, w - 1, (h - 1) * w, h * w - 1];
        self.frames.iter().any(|f| corners.iter().any(|i| f.pixels[*i] & 0xFF_FFFF != DESK))
    }

    /// How opaque the window is in `frame`, of 100, where it is all along but in a genie.
    fn solid(&self, frame: &Frame) -> i32 {
        let at = (self.stage.height / 2 * self.stage.width + self.stage.width / 2) as usize;
        let [desk, paper, seen] = [DESK, PAPER, frame.pixels[at]].map(|p| (p >> 16 & 0xFF) as i32);
        (desk - seen) * 100 / (desk - paper)
    }

    /// How dark the desk is on both sides of the window, where only its shadow falls.
    fn dark(&self, frame: &Frame) -> f64 {
        self.around().map(|i| f64::from((DESK & 0xFF).saturating_sub(frame.pixels[i] & 0xFF))).sum()
    }

    /// The pixels beside the window, all along it: a genie narrows, and never comes there.
    fn around(&self) -> impl Iterator<Item = usize> {
        let (stage, window) = (self.stage, self.window);
        (0..(stage.width * stage.height) as usize).filter(move |i| {
            let (x, y) = (*i as i32 % stage.width + stage.x, *i as i32 / stage.width + stage.y);
            (x < window.x || x >= window.right()) && y >= window.y - 40 && y < window.bottom()
        })
    }

    fn save(&self, name: &str) {
        let Some(dir) = std::env::var_os("MAKO_SHADOW_FILM_DIR") else { return };
        let dir = std::path::PathBuf::from(dir).join(name);
        std::fs::create_dir_all(&dir).unwrap();
        for (n, frame) in self.frames.iter().enumerate() {
            let ms = frame.at.saturating_duration_since(self.frames[0].at).as_millis();
            let mut out = format!("P6 {} {} 255\n", self.stage.width, self.stage.height).into_bytes();
            out.extend(frame.pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
            std::fs::write(dir.join(format!("{n:03}-{ms:04}ms.ppm")), out).unwrap();
        }
    }
}

/// Has the capture take in what opened or closed, as the window tracker does, and waits until it
/// did.
pub(super) fn settle(capture: &DockCapture, stage: ScreenRect) {
    capture.source().request_visual_refresh();
    let until = Instant::now() + Duration::from_secs(3);
    wait(60);
    while capture.source().snapshot_rect(stage, true, Duration::from_millis(50)).is_none() {
        assert!(Instant::now() < until, "the capture never took the window in");
        wait(20);
    }
}

/// What the shadow is drawn from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum With {
    /// The window says nothing of it.
    Nothing,
    /// The window says how it is, but the glass has no capture of the display to copy from.
    NoCapture,
    All,
}

fn act(scene: Scene, active: bool, dark: bool, with: With) -> Option<Film> {
    let before = with == With::Nothing;
    let (_, _, display) = second_display()?;
    let window = ScreenRect::new(display.x + 460, display.y + 160, 420, 280);
    let stage = ScreenRect::new(window.x - 90, window.y - 80, window.width + 180, window.height + 180);
    let desk = colour_window(w!("MakoFilmDesk"), DESK, stage);
    in_front(desk);
    show(desk, true);
    // The Dock whose glass sees the screen.
    let dock_at = ScreenRect::new(display.x + 500, display.bottom() - 70, 300, 50);
    let dock = colour_window(w!("MakoFilmDock"), 0x0040_4040, dock_at);
    show(dock, true);
    let capture = DockCapture::start_dwm_visual(dock, &[], adapter_for_rect(dock_at)?).ok()?;
    // Its glass sees all of the stage, so that nothing there is left for later (`Elsewhere`).
    capture.request(stage, (300, 50));

    let mut r = OverlayRenderer::new().expect("renderer");
    if with != With::NoCapture {
        r.set_glass_captures(vec![capture.source()]);
    }
    r.prewarm_surface(display);
    let winrt = create_winrt_d3d_device(&r.dcomp().dxgi_device().unwrap()).unwrap();
    let wake = Arc::new(WakeEvent::new().unwrap());
    let (mut cache, cached) = (SnapshotCache::default(), Default::default());
    let app = App::start(window, active, dark);
    let raw = app.window;
    let mut picture = |r: &OverlayRenderer| -> GpuTexture {
        let until = Instant::now() + Duration::from_secs(2);
        loop {
            look_before_activation(raw, window, None, &winrt, &wake, &mut cache, &cached, r);
            if let Some(seen) = cache.peek(raw) {
                return seen.texture.clone();
            }
            assert!(Instant::now() < until, "no picture of the window");
            wait(20);
        }
    };
    let seen = (scene != Scene::Open).then(|| {
        app.show(before);
        picture(&r)
    });
    if scene == Scene::Restore {
        App::tell(raw, Do::Minimize);
        wait(60);
    }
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
    let held = |kind, watch, tex| ActiveAnimation {
        hold: Some(Hold {
            watch,
            bounds: window,
            deadline: Instant::now() + Duration::from_millis(400),
            enabled: true,
        }),
        ..anim(kind, raw, tex, display, window)
    };
    let mut began = Instant::now();
    match (scene, seen) {
        (Scene::Open, _) => {
            assert_eq!(launch::put_cover(raw, &mut r), Ok(true));
            app.show(before);
            let first = picture(&r);
            let cover = r.take_launch_cover(raw).expect("the cover");
            assert!(launch::animate(raw, window, first, cover, &mut r));
        }
        (Scene::Minimize, Some(tex)) => {
            assert!(r.present_frame_zero_and_flush(held(AnimKind::GenieMinimize, HoldWatch::Minimize, tex)).is_some());
            App::tell(raw, Do::Minimize);
        }
        (Scene::Close, Some(tex)) => {
            assert!(r.present_frame_zero_and_flush(held(AnimKind::ScaleClose, HoldWatch::Close, tex)).is_some());
            App::tell(raw, Do::Close);
        }
        (Scene::CloseAhead, Some(tex)) => {
            let ahead = held(AnimKind::ScaleClose, HoldWatch::Close, tex);
            let hold = ahead.hold;
            assert!(r.arm_close(ahead));
            wait(50);
            began = Instant::now();
            assert!(r.reveal_close(hold, Duration::from_millis(40)));
            // SAFETY: Waits for a composition, as the app is held to.
            let _ = unsafe { DwmFlush() };
            App::tell(raw, Do::Close);
        }
        (_, Some(tex)) => {
            let mut a = anim(AnimKind::GenieRestore, raw, tex, display, window);
            a.on_restore = Some(Box::new(move || App::tell(raw, Do::Show)));
            r.push_animation(a);
        }
        _ => unreachable!(),
    }
    let covered = began.elapsed().as_secs_f64() * 1000.0;
    play(&mut r, Duration::from_secs(2));
    assert!(!r.has_active(), "{scene:?} never ended");
    eprintln!("{scene:?} {with:?}: {covered:.1} ms to its first frame");
    wait(250);
    stop.store(true, Ordering::Release);
    let frames = camera.join().unwrap();
    r.cancel_all();
    drop(app);
    drop(capture);
    for window in [dock, desk] {
        // SAFETY: Test-owned windows.
        let _ = unsafe { DestroyWindow(window) };
    }
    // SAFETY: The screen without them, for the next one.
    let _ = unsafe { DwmFlush() };
    Some(Film { stage, window, frames })
}

#[test]
#[ignore = "draws on the second display"]
fn the_shadow_goes_with_its_window_in_every_frame() {
    let mut wrong = Vec::new();
    for (active, dark) in [(true, true), (true, false), (false, true), (false, false)] {
        // As dark as the shadow of the window at rest is.
        let mut full = 0.0f64;
        for scene in [Scene::Open, Scene::Minimize, Scene::Restore, Scene::Close, Scene::CloseAhead] {
            for with in [With::Nothing, With::NoCapture, With::All] {
                // What is there to compare with is filmed once. A window that comes back is in front.
                let one_look = with != With::All || scene == Scene::CloseAhead;
                if (one_look && !(active && dark)) || (scene == Scene::Restore && !active) {
                    continue;
                }
                let mut film = None;
                for _ in 0..6 {
                    film = act(scene, active, dark, with);
                    if film.as_ref().is_none_or(|film| !film.disturbed()) {
                        break;
                    }
                    eprintln!("something else is on the second display: again");
                    wait(1000);
                }
                let Some(film) = film else { return };
                assert!(!film.disturbed(), "the second display is in use");
                let name = format!(
                    "{scene:?}-{}-{}-{with:?}",
                    if dark { "dark" } else { "light" },
                    if active { "active" } else { "inactive" },
                );
                film.save(&name);
                let darks: Vec<f64> = film.frames.iter().map(|f| film.dark(f)).collect();
                if scene == Scene::Open {
                    full = full.max(*darks.last().unwrap());
                }
                let shares: Vec<i32> = darks.iter().map(|d| (d / full * 100.0).round() as i32).collect();
                let solid: Vec<i32> = film.frames.iter().map(|f| film.solid(f)).collect();
                // How much more it changes in one frame than the window itself.
                let step = shares
                    .windows(2)
                    .zip(solid.windows(2))
                    .map(|(s, w)| (s[1] - s[0]).abs() - (w[1] - w[0]).abs())
                    .max()
                    .unwrap_or(0);
                let last = film.last_change();
                eprintln!("{name}: {} frames, biggest step {step}%, last change {last}/255", shares.len());
                eprintln!("    {shares:?}");
                let comes = matches!(scene, Scene::Open | Scene::Restore);
                // Never back: no frame without it as it goes, none with two of them.
                let one_way = shares.windows(2).all(|s| if comes { s[1] + 1 >= s[0] } else { s[1] <= s[0] + 1 });
                let ends = shares.last() == Some(&if comes { 100 } else { 0 });
                if with != With::Nothing && (step > 45 || !one_way || !ends || comes && last > 6) {
                    wrong.push(name);
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}
