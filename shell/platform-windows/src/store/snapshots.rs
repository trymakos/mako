//! Pictures of the store without a window, to put beside the Mac's.
//!
//! `MAKO_STORE_SNAPSHOT_DIR` says where they go, `MAKO_STORE_PAGES` which ones (all by default).

use std::time::Duration;

use super::*;
use crate::test_png::encode_png;

/// A store with no window and nobody to wake: what its threads say is taken in here.
pub(super) fn store(width: u32, height: u32, scale: f32, dark: bool, lang: Language) -> StoreApp {
    let mut appearance = Appearance::default();
    appearance.menu_bar.language = shell_core::LanguagePreference::Auto;
    appearance.interface = if dark { shell_core::InterfaceTheme::Dark } else { shell_core::InterfaceTheme::Light };
    let (_, heard) = mpsc::channel();
    let fonts = super::fonts();
    let mut store = StoreApp::new(&fonts, appearance, dark, lang, (width, height, scale), heard);
    // The tests are about how things move, whatever the machine that runs them has set.
    store.reduced = false;
    store.scroller.set_reduced_motion(false);
    store
}

/// Runs the store in a window at `rect` that takes no focus and asks nobody for apps.
pub(crate) fn run_filmed(rect: ScreenRect, dark: bool, made: impl FnOnce(windows::Win32::Foundation::HWND)) {
    let mut window = MakoAppWindow::create(&AppWindowConfig::store(rect, dark, true)).unwrap();
    window.open_quietly();
    let (width, height, scale) = window.client_size_and_dpi();
    let mut app = store(width, height, scale, dark, Language::EnUs);
    app.glass_behind = window.has_glass_backdrop();
    app.wallpaper_asked = true;
    app.wallpaper.load(window.window_rect(), window.wake_handle());
    app.focused = true;
    app.lights.state.on_focus_changed(true);
    app.lights_changed(true);
    app.fit_window(&mut window);
    app.paint(&mut window);
    made(window.hwnd());
    window.run_event_loop(&mut app);
}

impl StoreApp {
    /// Takes in what the threads say until they have been quiet for a while.
    fn wait(&mut self, quiet: Duration, most: Duration) {
        let began = Instant::now();
        let mut last = Instant::now();
        while began.elapsed() < most && last.elapsed() < quiet {
            let told: Vec<Told> = self.worker.iter().flat_map(|worker| worker.told.try_iter()).collect();
            if told.is_empty() {
                std::thread::sleep(Duration::from_millis(30));
                continue;
            }
            last = Instant::now();
            let mut again = false;
            for told in told {
                again |= self.learn(told);
            }
            if again {
                self.rebuild();
                self.fetch_near();
            }
        }
    }

    /// A frame of the page that goes over another, which does not get any further.
    fn frame_of_passing(&mut self) {
        self.draw_passing();
    }

    pub(super) fn drawn(&mut self) -> &[u32] {
        let (width, height) = (self.width as usize, self.height as usize);
        self.pixels = vec![0; width * height];
        self.damage = Damage::FULL;
        self.slid = 0;
        self.draw_page();
        &self.pixels
    }

    /// The picture over a plain colour, as glass has none of its own without a window.
    fn save(&mut self, name: &str) {
        let Some(dir) = std::env::var_os("MAKO_STORE_SNAPSHOT_DIR").map(PathBuf::from) else { return };
        let _ = std::fs::create_dir_all(&dir);
        let behind = if self.is_dark() { 0x1E_u32 } else { 0xEC };
        let (width, height) = (self.width, self.height);
        let solid: Vec<u8> = self
            .drawn()
            .iter()
            .flat_map(|&pixel| {
                let left = 255 - (pixel >> 24);
                [16, 8, 0].map(|shift| (((pixel >> shift) & 255) + behind * left / 255).min(255) as u8)
            })
            .collect();
        std::fs::write(dir.join(format!("{name}.png")), encode_png(width, height, &solid)).expect("the picture is written");
    }
}

#[test]
#[ignore = "asks the Microsoft Store and winget, and writes pictures"]
fn store_snapshot() {
    let only = std::env::var("MAKO_STORE_PAGES").unwrap_or_default();
    let wanted = |name: &str| only.is_empty() || only.split(',').any(|one| name.contains(one));
    let word = |name: &str| std::env::var(name).ok();
    let side = |name: &str, or: u32| word(name).and_then(|text| text.parse().ok()).unwrap_or(or);
    let scale = word("MAKO_STORE_SCALE").and_then(|text| text.parse().ok()).unwrap_or(1.0_f32);
    let (width, height) = (side("MAKO_STORE_WIDTH", 1081), side("MAKO_STORE_HEIGHT", 663));
    let (quiet, most) = (Duration::from_secs(side("MAKO_STORE_QUIET", 6).into()), Duration::from_secs(50));
    let com = crate::tracker::ComStaGuard::init();
    let mut store = store(width, height, scale, true, Language::PtBr);
    store.worker = Some(Worker::start(AppWakeHandle::noop_for_test()));
    if let Some(worker) = &store.worker {
        worker.look(store.language());
    }
    let app = |source, id: &str| Route::App(AppId { source, id: id.to_string() });
    let pages: Vec<(&str, Route, f32)> = vec![
        ("descubra", Route::Tab(0), 0.0),
        ("descubra-2", Route::Tab(0), 560.0),
        ("descubra-3", Route::Tab(0), 1100.0),
        ("jogue", Route::Tab(1), 0.0),
        ("crie", Route::Tab(2), 0.0),
        ("trabalhe", Route::Tab(3), 0.0),
        ("historia", Route::Story("codigo".into()), 0.0),
        ("categoria", Route::Category(0), 0.0),
        ("genero", Route::Genre(0), 0.0),
        ("categorias", Route::Tab(6), 0.0),
        ("atualizacoes", Route::Tab(7), 0.0),
        ("conta", Route::Mine, 0.0),
        ("busca", Route::Search("spotify".into()), 0.0),
        ("app", app(Source::Store, "9NCBCSZSJRSB"), 0.0),
        ("app-2", app(Source::Store, "9NCBCSZSJRSB"), 560.0),
        ("app-3", app(Source::Store, "9NCBCSZSJRSB"), 1200.0),
        ("app-winget", app(Source::Winget, "VideoLAN.VLC"), 0.0),
    ];
    for (name, route, down) in pages {
        if !wanted(name) {
            continue;
        }
        if store.place().route != route {
            match route {
                Route::Tab(_) | Route::Mine | Route::Search(_) => store.go(route),
                route => {
                    store.show_tab(0);
                    store.go(route);
                }
            }
            store.passing = None;
        }
        for _ in 0..2 {
            store.scroller.jump_to(down * scale);
            store.scrolled();
            store.fetch_near();
            store.wait(quiet, most);
        }
        if !store.failed.is_empty() {
            println!("{name}: nobody answered {:?}", store.failed);
        }
        store.named = if store.is_named() { 1.0 } else { 0.0 };
        for dark in [true, false] {
            store.os_dark = dark;
            store.appearance.interface = if dark { shell_core::InterfaceTheme::Dark } else { shell_core::InterfaceTheme::Light };
            store.save(&format!("{}-{name}", if dark { "escuro" } else { "claro" }));
        }
    }
    drop(com);
}

/// How long the window's thread is busy with each kind of frame, without the time to show it.
#[test]
#[ignore = "asks the Microsoft Store and winget, and is about time"]
fn how_long_frames_take() {
    fn told(name: &str, mut times: Vec<f32>) {
        times.sort_by(f32::total_cmp);
        println!("  {name:<34} {:>7.1} ms, at most {:>7.1}", times[times.len() / 2], times[times.len() - 1]);
    }
    fn timed(times: usize, mut work: impl FnMut()) -> Vec<f32> {
        let time = |work: &mut dyn FnMut()| {
            let began = Instant::now();
            work();
            began.elapsed().as_secs_f32() * 1000.0
        };
        (0..times).map(|_| time(&mut work)).collect()
    }
    let com = crate::tracker::ComStaGuard::init();
    let (quiet, most) = (Duration::from_secs(2), Duration::from_secs(20));
    for (width, height) in [(1081, 663), (1920, 1052)] {
        println!("{width} x {height}");
        let mut store = store(width, height, 1.0, true, Language::PtBr);
        store.worker = Some(Worker::start(AppWakeHandle::noop_for_test()));
        store.reduced = false;
        for tab in [0, 2] {
            store.show_tab(tab);
            store.wait(quiet, most);
        }
        store.show_tab(0);
        store.wait(quiet, most);
        store.drawn();
        told("the page is laid out", timed(9, || store.rebuild()));
        let whole = timed(9, || {
            store.damage = Damage::FULL;
            store.draw_page();
        });
        told("the whole page is drawn", whole);
        let page = store.page.clone();
        type Kind = (&'static str, fn(&What) -> bool);
        let kinds: [Kind; 5] = [
            ("  nothing of the page", |_| false),
            ("  its pictures", |what| matches!(what, What::Picture { .. })),
            ("  its icons", |what| matches!(what, What::Logo(_))),
            ("  its words", |what| matches!(what, What::Words { .. } | What::Tag { .. })),
            ("  its cards and buttons", |what| matches!(what, What::Card { .. } | What::Button { .. })),
        ];
        for (name, of) in kinds {
            store.page.pieces.retain(|piece| of(&piece.what));
            told(name, timed(5, || drop(store.layer())));
            store.page = page.clone();
        }
        store.damage = Damage::default();
        let steps = timed(24, || {
            store.scroller.jump_to(store.scroll + 14.0);
            store.scrolled();
            store.draw_page();
        });
        told("the page scrolls", steps);
        let story = Route::Story("codigo".into());
        for route in [story, Route::Category(0)] {
            println!("  {route:?}");
            told("the click", timed(1, || store.go(route.clone())));
            told("the first frame", timed(1, || store.frame_of_passing()));
            told("a frame", timed(9, || store.frame_of_passing()));
            let scrolled = timed(9, || {
                store.scroller.jump_to(store.scroll + 14.0);
                store.scrolled();
                store.frame_of_passing();
            });
            told("a frame while it scrolls", scrolled);
            store.damage = Damage::default();
            store.passing = None;
            told("something is learned", timed(3, || {
                let faces = store.faces();
                store.renew(&faces);
                store.draw_page();
            }));
            store.passing = None;
            store.wait(quiet, most);
            store.drawn();
            told("Back", timed(1, || store.step_pages(NavButton::Back)));
            store.passing = None;
            store.drawn();
        }
    }
    drop(com);
}
