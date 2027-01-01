//! Pictures of the toolbar and of the address field with their icons in every state, to be laid
//! beside Safari's.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use mako_ui::canvas::Canvas;
use mako_ui::geom::RectF;
use mako_ui::text::FontFace;
use mako_ui::tokens::Typography;
use mako_ui::widgets::button::ButtonPhysics;
use mako_ui::widgets::chrome::Lights;
use mako_ui::widgets::text_field::TextField;
use shell_core::i18n::sonari_strings_in;
use shell_core::sonari::bar_buttons::BarButton;
use shell_core::sonari::extension_bar::Face;
use shell_core::sonari::profiles::{Symbol, Tint};
use shell_core::sonari::Tabs;
use shell_core::sonari::settings::TabLayout;
use shell_core::sonari::toolbar::{Asked, BarItem, Kind, Toolbar};
use shell_core::{Appearance, GlassProfile, Language};
use shell_ports::FontSourcePort;

use super::layout::{Hit, Layout, LayoutInput};
use super::pages::{Entry, SideLine, SideRow, SidebarList, Sign, sidebar_geometry};
use super::profile_face::Face as ProfileFace;
use super::group_side::plain_line;
use super::scene::{Scene, View};
use super::side_panel;
use super::start_buttons::Beside;
use super::toolbar_marks::Icon;
use super::translate_ui::Mark as Translated;
use crate::finder_fonts::Win32FontSource;

/// The toolbar with what is asked for turned on.
fn bar_of(mode: TabLayout, home: bool, privacy: bool, favorites: bool, buttons: &[BarButton]) -> Toolbar {
    let kind = Kind { compact: mode == TabLayout::Compact, ..Kind::default() };
    Toolbar::with(&kind, Asked { home, privacy, favorites, buttons })
}

/// What a row of the picture shows.
struct Row {
    name: &'static str,
    url: &'static str,
    /// With only the buttons Safari has as it comes, or with all of them.
    all: bool,
    loading: bool,
    typing: bool,
    behind: bool,
    private: bool,
    layout: TabLayout,
    lit: Option<Hit>,
    /// Back and Forward have where to go; the shield is on.
    on: bool,
    /// The buttons that open something have it open.
    open: bool,
    /// The page makes a sound, or (true) was silenced.
    sound: Option<bool>,
    /// How the page stands with being read in another language.
    translate: Translated,
    /// How much of the picture the window is.
    much: f32,
    /// What only some windows have.
    extra: Extra,
}

#[derive(Clone, Copy, PartialEq)]
enum Extra {
    None,
    /// This many trackers were kept off the page.
    Count(&'static str),
    /// Only other tabs sound, or are silenced.
    Others(bool),
    /// Windows it was kept from opening.
    Popups,
    /// There is no page: what is for one is dim.
    Dim,
    /// The toolbar is being changed, and Share is held.
    Editing,
}

const REST: Row = Row {
    name: "rest",
    url: "https://example.com/",
    all: false,
    loading: false,
    typing: false,
    behind: false,
    private: false,
    layout: TabLayout::Separate,
    lit: None,
    on: false,
    open: false,
    sound: None,
    translate: Translated::None,
    much: 1.0,
    extra: Extra::None,
};

const ROWS: [Row; 31] = [
    REST,
    Row { name: "all", all: true, on: true, ..REST },
    Row { name: "loading", all: true, loading: true, ..REST },
    Row { name: "typing", url: "", all: true, typing: true, ..REST },
    Row { name: "open", all: true, on: true, open: true, ..REST },
    Row { name: "behind", all: true, on: true, behind: true, ..REST },
    Row { name: "not secure, reload lit", url: "http://example.com/", all: true, on: true, lit: Some(Hit::Reload), ..REST },
    Row { name: "sidebar lit", all: true, on: true, lit: Some(Hit::Sidebar), ..REST },
    Row { name: "private", all: true, on: true, private: true, ..REST },
    Row { name: "private typing", url: "", all: true, typing: true, private: true, ..REST },
    Row { name: "compact", all: true, on: true, layout: TabLayout::Compact, ..REST },
    Row { name: "sound", all: true, on: true, sound: Some(false), ..REST },
    Row { name: "sound lit", all: true, on: true, sound: Some(false), lit: Some(Hit::Sound), ..REST },
    Row { name: "silenced", all: true, on: true, sound: Some(true), ..REST },
    Row { name: "private sound", all: true, on: true, private: true, sound: Some(false), ..REST },
    Row { name: "translate", all: true, on: true, translate: Translated::Offer, ..REST },
    Row { name: "translate lit", all: true, on: true, translate: Translated::Offer, lit: Some(Hit::Translate), ..REST },
    Row { name: "its language comes", all: true, on: true, translate: Translated::Fetching(0.4), ..REST },
    Row { name: "translated, with a sound", all: true, on: true, sound: Some(false), translate: Translated::Shown, ..REST },
    Row { name: "private translated", all: true, on: true, private: true, translate: Translated::Shown, ..REST },
    Row { name: "compact translate", all: true, on: true, layout: TabLayout::Compact, translate: Translated::Offer, ..REST },
    Row { name: "trackers", all: true, on: true, private: true, extra: Extra::Count("7"), ..REST },
    Row { name: "many trackers, shield lit", all: true, on: true, extra: Extra::Count("128"), lit: Some(Hit::Privacy), ..REST },
    Row { name: "others sound", all: true, on: true, extra: Extra::Others(false), ..REST },
    Row { name: "others silenced", all: true, on: true, extra: Extra::Others(true), ..REST },
    Row { name: "windows kept", all: true, on: true, sound: Some(false), extra: Extra::Popups, ..REST },
    Row { name: "dim", url: "", all: true, extra: Extra::Dim, ..REST },
    Row { name: "editing", all: true, on: true, extra: Extra::Editing, ..REST },
    Row { name: "narrower", all: true, on: true, much: 0.7, ..REST },
    Row { name: "narrow", all: true, on: true, much: 0.42, ..REST },
    Row { name: "compact, narrower", all: true, on: true, layout: TabLayout::Compact, much: 0.6, ..REST },
];

/// Three extensions: one in its colours, one of a single colour, and one with no picture.
fn faces<'a>(row: &Row, made: &'a [Face; 2]) -> Vec<super::extension_buttons::Button<'a>> {
    let button = |face| super::extension_buttons::Button { face, reads: row.on, open: false, off: 0.0, seen: 1.0 };
    vec![super::extension_buttons::Button { open: row.open, ..button(Some(&made[0])) }, button(Some(&made[1])), button(None)]
}

/// Their pictures at `scale`: a disc of two colours, and a ring of one.
fn pictures(scale: f32) -> [Face; 2] {
    let disc = |inner: u32, outer: u32| {
        let at = |n: u32| {
            let (x, y) = ((n % 64) as f32 - 31.5, (n / 64) as f32 - 31.5);
            match x.hypot(y) {
                r if r < 14.0 => inner,
                r if r < 30.0 => outer,
                _ => 0,
            }
        };
        let icon = shell_core::window::IconBitmap::new(64, 64, (0..64 * 64).map(at).collect());
        shell_core::sonari::extension_bar::face(&icon, (19.0 * scale).round() as u32).expect("it has something in it")
    };
    [disc(0xFF_FFFFFF, 0xFF_8C1C1C), disc(0, 0xFF_707070)]
}

/// `MAKO_SETTINGS_SNAPSHOT_DIR=<dir> cargo test -p platform-windows --lib sonari_toolbar_snapshot -- --ignored --nocapture`
#[test]
#[ignore = "writes PNGs to look at"]
fn sonari_toolbar_snapshot() {
    let dir = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
    let field = TextField::new("", 100);
    let (icons, site_icons, asleep) = (HashMap::new(), HashMap::new(), HashSet::new());
    for scale in [1.0f32, 1.25, 1.5, 2.0] {
        let (w, h) = ((1251.0 * scale).round() as u32, (700.0 * scale).round() as u32);
        let band = (super::layout::TOOLBAR_H * scale).round() as usize;
        let made = pictures(scale);
        let profile = "Personal";
        let profile_w = scene.text.measure_width(profile, FontFace::Semibold, (Typography::BODY * scale).round()).ceil();
        for (look, dark, tint) in [
            ("light", false, None),
            ("dark", true, None),
            ("white", false, Some(0xFF_FFFFFF)),
            ("grey", true, Some(0xFF_1E1E1E)),
            ("orange", false, Some(0xFFFF_7200)),
            ("purple", false, Some(0xFF_B696FB)),
            ("black", true, Some(0xFF_050505)),
        ] {
            let mut sheet = Vec::new();
            for row in &ROWS {
                // A private window is dark whatever the theme.
                let dark = dark || row.private;
                let palette = super::tokens(&Appearance::default(), dark);
                let mut tabs = Tabs::new();
                let id = tabs.open(row.url, true);
                if let Some(tab) = tabs.get_mut(id) {
                    tab.loading = row.loading;
                    (tab.playing_audio, tab.muted) = (row.sound.is_some(), row.sound == Some(true));
                }
                let bar = bar_of(row.layout, !row.private, row.all, row.all, if row.all { &BarButton::ALL } else { &[] });
                let count = if let Extra::Count(count) = row.extra { count } else { "" };
                let counted = if count.is_empty() { 0.0 } else { (scene.text.measure_width(count, FontFace::Semibold, super::scene::count_size(scale)) + 1.5 * scale).ceil() };
                let input = LayoutInput {
                    width: (w as f32 * row.much).round() as u32,
                    height: h,
                    scale,
                    mode: row.layout,
                    tabs: 1,
                    pinned: 0,
                    active: 0,
                    favorites: None,
                    sidebar: false,
                    sidebar_width: 240.0,
                    full_screen: false,
                    close_right: false,
                    downloads: row.all,
                    slide: None,
                    extensions: super::layout::some_extensions(if row.all { 2 } else { 0 }),
                    bar: bar.clone(),
                    trackers: counted,
                    glide: None,
                    buttons: Default::default(),
                    drops: &[],
                };
                let layout = if row.private { Layout::compute(input) } else { Layout::compute_with(input, Beside::Profile(profile_w)) };
                if look == "light" {
                    // Where each button is, to find its icon in the picture.
                    let places = [
                        ("sidebar", Some(layout.sidebar_button)),
                        ("back", Some(layout.back)),
                        ("forward", Some(layout.forward)),
                        ("home", layout.home),
                        ("favorites", layout.favorites_button),
                        ("extensions", layout.extensions.first().map(|cell| cell.rect)),
                        ("downloads", layout.downloads),
                        ("share", Some(layout.share)),
                        ("new_tab", Some(layout.new_tab)),
                        ("overview", Some(layout.overview)),
                        ("privacy", layout.privacy),
                        ("field", Some(layout.address)),
                        ("reload", Some(layout.reload)),
                    ];
                    for (name, r) in places.into_iter().filter_map(|(name, r)| r.map(|r| (name, r))) {
                        println!("place {} {} {name} {} {} {} {}", (scale * 100.0) as u32, row.name.replace(' ', "_"), r.x, r.y, r.width, r.height);
                    }
                }
                let mut buttons = ButtonPhysics::default();
                buttons.set_hovered(row.lit);
                let started = Instant::now();
                for n in 1..60 {
                    buttons.step(started + Duration::from_millis(n * 16));
                }
                let mut lights = Lights::default();
                lights.state.focused = !row.behind;
                let off: Vec<Hit> = super::bar_buttons::parts_of(&BarButton::ALL).filter(|part| super::bar_buttons::needs_page(*part)).map(Hit::Bar).collect();
                let view = View {
                    lights,
                    strings: sonari_strings_in(Language::PtBr),
                    tabs: &tabs,
                    field: &field,
                    field_focused: row.typing,
            slide: super::field_slide::Shown::still(row.typing),
                    said: None,
                    hovered: row.lit,
                    progress: row.loading.then_some(0.3),
                    spin: 0.0,
                    reload_turn: 0.0,
                    private: row.private,
                    icons: &icons,
                    show_icons: true,
                    always_titles: false,
                    full_address: false,
                    doubted: false,
                    add_extension: false,
                    site_door: None,
                    translate_open: false,
                    permits: Vec::new(),
                    star: row.all.then_some(row.open),
                    star_pop: 0.0,
                    translate: row.translate,
                    history: (row.on, false),
                    favorites_menu: None,
                    fav_drop: None,
                    landing: None,
                    extensions: super::extension_buttons::Shown { buttons: faces(row, &made), behind: row.behind, more: false },
                    privacy: (row.open, row.on),
                    drag: None,
                    favorites: &[],
                    site_icons: &site_icons,
                    notice: None,
                    reader: Default::default(),
                    adder: Default::default(),
                    bar: Default::default(),
                    overview: row.open,
                    downloads: row.all.then_some((row.loading, Some(0.4), 1)),
                    tint,
                    chrome_tint: None,
                    buttons: &buttons,
                    glass: GlassProfile::default(),
                    asleep: &asleep,
                    drop_list: &[],
                    lens: None,
                    drop_drag: None,
                    drag_torn: false,
                    sliding: false,
                    toolbar: super::toolbar_edit::BarView {
                        off: if row.extra == Extra::Dim { &off } else { &[] },
                        editing: (row.extra == Extra::Editing).then_some(&bar),
                        hole: (row.extra == Extra::Editing).then_some(BarItem::Share),
                        count,
                        others: if let Extra::Others(muted) = row.extra { Some(muted) } else { None },
                        popups: usize::from(row.extra == Extra::Popups) * 2,
                    },
                    start: super::start_buttons::StartView {
                        name: if row.private { "" } else { profile },
                        face: (!row.private).then_some(ProfileFace { symbol: Symbol::Person, tint: Tint::Blue, first: false, over_page: false }),
                        ..Default::default()
                    },
                    app: None,
                };
                let mut px = vec![palette.background | 0xFF00_0000; (w * h) as usize];
                let frames = 12;
                let started = Instant::now();
                for _ in 0..frames {
                    scene.draw_chrome(&mut Canvas::new(&mut px, w as usize, h as usize), &layout, &view, &palette, dark);
                }
                let each = started.elapsed().as_secs_f64() * 1000.0 / f64::from(frames);
                println!("{look} {scale}x {}: {each:.2} ms a chrome frame", row.name);
                // Before the star, inside the field, and only for a page that makes a sound.
                assert_eq!(scene.sound_chip.is_some(), row.sound.is_some() || matches!(row.extra, Extra::Others(_)), "{}", row.name);
                assert_eq!(scene.popup_chip.is_some(), row.extra == Extra::Popups, "{}", row.name);
                if let (Some(sound), Some(star)) = (scene.sound_chip, scene.star_chip) {
                    assert!(layout.address.contains(sound.x, sound.center_y()) && sound.right() <= star.x);
                }
                // The translation is between them, only where there is something to say of it.
                assert_eq!(scene.translate_chip.is_some(), row.translate != Translated::None, "{}", row.name);
                if let Some(chip) = scene.translate_chip {
                    assert!(layout.address.contains(chip.x, chip.center_y()) && chip.right() <= layout.reload.x, "{}", row.name);
                    assert!(scene.star_chip.is_none_or(|star| chip.right() <= star.x) && scene.sound_chip.is_none_or(|sound| sound.right() <= chip.x));
                }
                sheet.extend_from_slice(&px[..band * w as usize]);
            }
            let rgb: Vec<u8> = sheet.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            let name = format!("sonari-toolbar-{look}-{}.png", (scale * 100.0) as u32);
            std::fs::write(dir.join(name), crate::test_png::encode_png(w, (band * ROWS.len()) as u32, &rgb)).unwrap();
        }
    }
}

/// The toolbar as the user's window has it (1465 DIP, no Home, one extension and the shield,
/// Favorites out) at rest and with each kind of control hovered, so icons and their lights can
/// be seen together:
/// `MAKO_SETTINGS_SNAPSHOT_DIR=<dir> cargo test -p platform-windows --lib sonari_toolbar_hover_snapshot -- --ignored --nocapture`
#[test]
#[ignore = "writes PNGs to look at"]
fn sonari_toolbar_hover_snapshot() {
    let dir = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
    let field = TextField::new("https://www.roblox.com/", 100);
    let (icons, site_icons, asleep) = (HashMap::new(), HashMap::new(), HashSet::new());
    let rows: [(&str, Option<Hit>, bool); 12] = [
        ("rest", None, false),
        ("page_menu", Some(Hit::PageMenu), true),
        ("reload", Some(Hit::Reload), false),
        ("back", Some(Hit::Back), false),
        ("forward", Some(Hit::Forward), false),
        ("share", Some(Hit::Share), false),
        ("new_tab", Some(Hit::NewTab), false),
        ("overview", Some(Hit::Overview), false),
        ("sidebar", Some(Hit::Sidebar), false),
        ("profile", Some(Hit::TabGroups), false),
        ("extension", Some(Hit::Extension(super::layout::some_extensions(1)[0])), false),
        ("privacy", Some(Hit::Privacy), false),
    ];
    for scale in [1.0f32, 2.0] {
        let (w, h) = (1465.0 * scale, 700.0 * scale);
        let band = (super::layout::TOOLBAR_H * scale).round() as usize;
        let made = pictures(scale);
        let profile = "Pessoal";
        let profile_w = scene.text.measure_width(profile, FontFace::Semibold, (Typography::BODY * scale).round()).ceil();
        for (look, dark, tint) in [("light", false, None), ("dark", true, None), ("black", true, Some(0xFF_050505))] {
            let palette = super::tokens(&Appearance::default(), dark);
            let mut sheet = Vec::new();
            for (name, lit, adder) in rows {
                let input = LayoutInput {
                    width: w as u32,
                    height: h as u32,
                    scale,
                    mode: TabLayout::Separate,
                    tabs: 1,
                    pinned: 0,
                    active: 0,
                    favorites: None,
                    sidebar: false,
                    sidebar_width: 240.0,
                    full_screen: false,
                    close_right: false,
                    downloads: false,
                    slide: None,
                    extensions: super::layout::some_extensions(1),
                    bar: bar_of(TabLayout::Separate, false, true, false, &[]),
                    trackers: 0.0,
                    glide: None,
                    buttons: Default::default(),
                    drops: &[],
                };
                let layout = Layout::compute_with(input, Beside::Profile(profile_w));
                let mut buttons = ButtonPhysics::default();
                buttons.set_hovered(lit);
                let started = Instant::now();
                for n in 1..60 {
                    buttons.step(started + Duration::from_millis(n * 16));
                }
                let mut lights = Lights::default();
                lights.state.focused = true;
                let mut tabs = Tabs::new();
                let id = tabs.open("https://www.roblox.com/", true);
                if let Some(tab) = tabs.get_mut(id) {
                    tab.loading = false;
                }
                let button = super::extension_buttons::Button { face: Some(&made[0]), reads: true, open: false, off: 0.0, seen: 1.0 };
                let extension = super::extension_buttons::Shown { buttons: vec![button], behind: false, more: false };
                let view = View {
                    lights,
                    strings: sonari_strings_in(Language::PtBr),
                    tabs: &tabs,
                    field: &field,
                    field_focused: false,
                    slide: Default::default(),
                    said: None,
                    hovered: lit,
                    progress: None,
                    spin: 0.0,
                    reload_turn: 0.0,
                    private: false,
                    icons: &icons,
                    show_icons: true,
                    always_titles: false,
                    full_address: false,
                    doubted: false,
                    add_extension: false,
                    site_door: None,
                    translate_open: false,
                    permits: Vec::new(),
                    star: Some(false),
                    star_pop: 0.0,
                    translate: Translated::None,
                    history: (true, false),
                    favorites_menu: None,
                    fav_drop: None,
                    landing: None,
                    extensions: extension,
                    privacy: (false, true),
                    drag: None,
                    favorites: &[],
                    site_icons: &site_icons,
                    notice: None,
                    reader: Default::default(),
                    adder: super::adder::Shown { much: if adder { 1.0 } else { 0.0 }, over: false, pressed: false, kept: false },
                    bar: Default::default(),
                    overview: false,
                    downloads: None,
                    tint,
                    chrome_tint: None,
                    buttons: &buttons,
                    glass: GlassProfile::default(),
                    asleep: &asleep,
                    drop_list: &[],
                    lens: None,
                    drop_drag: None,
                    drag_torn: false,
                    sliding: false,
                    toolbar: Default::default(),
                    start: super::start_buttons::StartView {
                        name: profile,
                        face: Some(ProfileFace { symbol: Symbol::Building, tint: Tint::None, first: true, over_page: false }),
                        ..Default::default()
                    },
                    app: None,
                };
                let mut px = vec![palette.background | 0xFF00_0000; (w as u32 * h as u32) as usize];
                for _ in 0..10 {
                    scene.draw_chrome(&mut Canvas::new(&mut px, w as u32 as usize, h as u32 as usize), &layout, &view, &palette, dark);
                }
                if look == "light" && scale == 1.0 {
                    println!("user {} field {:?} reload {:?} sidebar {:?}", name, layout.address, layout.reload, layout.sidebar_button);
                }
                sheet.extend_from_slice(&px[..band * w as usize]);
            }
            let rgb: Vec<u8> = sheet.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            let name = format!("sonari-toolbar-user-{look}-{}.png", (scale * 100.0) as u32);
            std::fs::write(dir.join(name), crate::test_png::encode_png(w as u32, (band * rows.len()) as u32, &rgb)).unwrap();
        }
    }
}

/// The user's real window and state, with the tab bar and page: 1371×808 at 1x, `Pessoal` profile
/// pill, shield + one extension, no Home, two tabs ("Home - Roblox" and "Nova Aba"), dark with the
/// deeper-dark look and the 0.83-DIP border they chose, and light focused on the Roblox tab.
/// `MAKO_SETTINGS_SNAPSHOT_DIR=<dir> cargo test -p platform-windows --lib sonari_user_window_snapshot -- --ignored --nocapture`
#[test]
#[ignore = "writes PNGs to look at"]
fn sonari_user_window_snapshot() {
    use super::material::{set_tune, Tune};
    let dir = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
    let (w, h, scale) = (1371u32, 808u32, 1.0f32);
    let (icons, site_icons, asleep) = (HashMap::new(), HashMap::new(), HashSet::new());
    let profile = "Pessoal";
    let profile_w = scene.text.measure_width(profile, FontFace::Semibold, Typography::BODY.round()).ceil();
    set_tune(Tune::from_settings(0.5, 0.829795));
    for (look, dark, tint) in [("dark", true, Some(0xFF_151515)), ("light", false, Some(0xFF_E0E0E0))] {
        super::night::set(dark);
        let palette = super::tokens(&Appearance::default(), dark);
        let field = TextField::new(if dark { "" } else { "roblox.com" }, 100);
        let made = pictures(scale);
        let mut tabs = Tabs::new();
        let home = tabs.open("https://www.roblox.com/home", !dark);
        if let Some(tab) = tabs.get_mut(home) {
            tab.title = "Home - Roblox".into();
            tab.can_back = true;
        }
        let fresh = tabs.open("mako://newtab", dark);
        if let Some(tab) = tabs.get_mut(fresh) {
            tab.title = "Nova Aba".into();
        }
        let input = LayoutInput {
            width: w,
            height: h,
            scale,
            mode: TabLayout::Separate,
            tabs: 2,
            pinned: 0,
            active: usize::from(dark),
            favorites: None,
            sidebar: false,
            sidebar_width: 240.0,
            full_screen: false,
            close_right: false,
            downloads: false,
            slide: None,
            extensions: super::layout::some_extensions(1),
            bar: bar_of(TabLayout::Separate, false, true, false, &[]),
            trackers: 0.0,
            glide: None,
            buttons: Default::default(),
            drops: &[],
        };
        let layout = Layout::compute_with(input, Beside::Profile(profile_w));
        let buttons = ButtonPhysics::default();
        let mut lights = Lights::default();
        lights.state.focused = true;
        let button = super::extension_buttons::Button { face: Some(&made[0]), reads: true, open: false, off: 0.0, seen: 1.0 };
        let extension = super::extension_buttons::Shown { buttons: vec![button], behind: false, more: false };
        let view = View {
            lights,
            strings: sonari_strings_in(Language::PtBr),
            tabs: &tabs,
            field: &field,
            field_focused: !dark,
            slide: super::field_slide::Shown::still(!dark),
            said: None,
            hovered: None,
            progress: None,
            spin: 0.0,
            reload_turn: 0.0,
            private: false,
            icons: &icons,
            show_icons: true,
            always_titles: false,
            full_address: false,
            doubted: false,
            add_extension: false,
            site_door: None,
            translate_open: false,
            permits: Vec::new(),
            star: if dark { None } else { Some(false) },
            star_pop: 0.0,
            translate: Translated::None,
            history: (true, false),
            favorites_menu: None,
            fav_drop: None,
            landing: None,
            extensions: extension,
            privacy: (false, true),
            drag: None,
            favorites: &[],
            site_icons: &site_icons,
            notice: None,
            reader: Default::default(),
            adder: Default::default(),
            bar: Default::default(),
            overview: false,
            downloads: None,
            tint,
            chrome_tint: None,
            buttons: &buttons,
            glass: GlassProfile::default(),
            asleep: &asleep,
            drop_list: &[],
            lens: None,
            drop_drag: None,
            drag_torn: false,
            sliding: false,
            toolbar: Default::default(),
            start: super::start_buttons::StartView {
                name: profile,
                face: Some(ProfileFace { symbol: Symbol::Building, tint: Tint::None, first: true, over_page: false }),
                ..Default::default()
            },
            app: None,
        };
        let mut px = vec![palette.background | 0xFF00_0000; (w * h) as usize];
        for _ in 0..8 {
            scene.draw_chrome(&mut Canvas::new(&mut px, w as usize, h as usize), &layout, &view, &palette, dark);
        }
        let rgb: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
        std::fs::write(dir.join(format!("sonari-user-window-{look}-1371.png")), crate::test_png::encode_png(w, h, &rgb)).unwrap();
        println!("{look}: field {:?} start {:?} lead {:?} tabs {:?}", layout.address, layout.start, layout.lead, layout.tabs);
    }
    super::night::set(false);
    set_tune(Tune::DEFAULT);
}



/// The user's maximized window: 1920×900 at 1x, five tabs with the third in front, `Pessoal`,
/// shield + one extension, the real dark band of their page (29) and the 0.83 border. Used to
/// judge the toolbar, tab row and icons at the size the user actually sees.
/// `MAKO_SETTINGS_SNAPSHOT_DIR=<dir> cargo test -p platform-windows --lib sonari_user_maximized_snapshot -- --ignored --nocapture`
#[test]
#[ignore = "writes PNGs to look at"]
fn sonari_user_maximized_snapshot() {
    use super::material::{set_tune, Tune};
    let dir = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
    let (w, h, scale) = (1920u32, 900u32, 1.0f32);
    let (icons, site_icons, asleep) = (HashMap::new(), HashMap::new(), HashSet::new());
    let profile = "Pessoal";
    let profile_w = scene.text.measure_width(profile, FontFace::Semibold, Typography::BODY.round()).ceil();
    set_tune(Tune::from_settings(0.5, 0.829795));
    let titles = [
        "Nova Aba",
        "FNF - Goddess Reflux Funkin (DEMO SHOWCASE) - ...",
        "me fala um voicemod open source q minha voz fica mt grossa - Pesquisa Google",
        "Browse 30.000+ AI Voice Models for RVC",
        "Woody (Marco Ribeiro - Brazilian Portuguese) RVC ...",
    ];
    for (look, dark, tint) in [("dark", true, Some(0xFF_1D1D1D)), ("light", false, Some(0xFF_E0E0E0))] {
        super::night::set(dark);
        let palette = super::tokens(&Appearance::default(), dark);
        let field = TextField::new("voice-models.com", 100);
        let made = pictures(scale);
        let mut tabs = Tabs::new();
        let first = tabs.open("mako://newtab", true);
        if let Some(tab) = tabs.get_mut(first) {
            tab.title = titles[0].into();
        }
        let second = tabs.open("https://www.youtube.com/watch?v=funkin", false);
        if let Some(tab) = tabs.get_mut(second) {
            tab.title = titles[1].into();
        }
        let third = tabs.open("https://www.google.com/search?q=voicemod+open+source", false);
        if let Some(tab) = tabs.get_mut(third) {
            tab.title = titles[2].into();
        }
        let fourth = tabs.open("https://voice-models.com/", true);
        if let Some(tab) = tabs.get_mut(fourth) {
            tab.title = titles[3].into();
        }
        let fifth = tabs.open("https://www.youtube.com/watch?v=woody", false);
        if let Some(tab) = tabs.get_mut(fifth) {
            tab.title = titles[4].into();
        }
        let input = LayoutInput {
            width: w,
            height: h,
            scale,
            mode: TabLayout::Separate,
            tabs: 5,
            pinned: 0,
            active: 3,
            favorites: None,
            sidebar: false,
            sidebar_width: 240.0,
            full_screen: false,
            close_right: false,
            downloads: false,
            slide: None,
            extensions: super::layout::some_extensions(1),
            bar: bar_of(TabLayout::Separate, false, true, false, &[]),
            trackers: 0.0,
            glide: None,
            buttons: Default::default(),
            drops: &[],
        };
        let layout = Layout::compute_with(input, Beside::Profile(profile_w));
        let buttons = ButtonPhysics::default();
        let mut lights = Lights::default();
        lights.state.focused = true;
        let button = super::extension_buttons::Button { face: Some(&made[0]), reads: true, open: false, off: 0.0, seen: 1.0 };
        let extension = super::extension_buttons::Shown { buttons: vec![button], behind: false, more: false };
        let view = View {
            lights,
            strings: sonari_strings_in(Language::PtBr),
            tabs: &tabs,
            field: &field,
            field_focused: false,
            slide: Default::default(),
            said: None,
            hovered: None,
            progress: None,
            spin: 0.0,
            reload_turn: 0.0,
            private: false,
            icons: &icons,
            show_icons: true,
            always_titles: false,
            full_address: false,
            doubted: false,
            add_extension: false,
            site_door: None,
            translate_open: false,
            permits: Vec::new(),
            star: None,
            star_pop: 0.0,
            translate: Translated::None,
            history: (false, false),
            favorites_menu: None,
            fav_drop: None,
            landing: None,
            extensions: extension,
            privacy: (false, true),
            drag: None,
            favorites: &[],
            site_icons: &site_icons,
            notice: None,
            reader: Default::default(),
            adder: Default::default(),
            bar: Default::default(),
            overview: false,
            downloads: None,
            tint,
            chrome_tint: None,
            buttons: &buttons,
            glass: GlassProfile::default(),
            asleep: &asleep,
            drop_list: &[],
            lens: None,
            drop_drag: None,
            drag_torn: false,
            sliding: false,
            toolbar: Default::default(),
            start: super::start_buttons::StartView {
                name: profile,
                face: Some(ProfileFace { symbol: Symbol::Building, tint: Tint::None, first: true, over_page: false }),
                ..Default::default()
            },
            app: None,
        };
        let mut px = vec![palette.background | 0xFF00_0000; (w * h) as usize];
        for _ in 0..8 {
            scene.draw_chrome(&mut Canvas::new(&mut px, w as usize, h as usize), &layout, &view, &palette, dark);
        }
        let rgb: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
        std::fs::write(dir.join(format!("sonari-max-1920-{look}.png")), crate::test_png::encode_png(w, h, &rgb)).unwrap();
        println!("{look}: field {:?} start {:?} lead {:?} tabs {:?}", layout.address, layout.start, layout.lead, layout.tabs);
    }
    super::night::set(false);
    set_tune(Tune::DEFAULT);
}



/// The white toolbar at the live Mac capture's window size (1324 DIP), in the state that matches
/// Safari (no profile, no shield or extension, Start Page) and in the user's state:
/// `MAKO_SETTINGS_SNAPSHOT_DIR=<dir> cargo test -p platform-windows --lib sonari_white_reference_snapshot -- --ignored --nocapture`
#[test]
#[ignore = "writes PNGs to look at"]
fn sonari_white_reference_snapshot() {
    let dir = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
    let field = TextField::new("", 100);
    let (icons, site_icons, asleep) = (HashMap::new(), HashMap::new(), HashSet::new());
    let (w, h, scale) = (1324u32, 728u32, 1.0f32);
    let band = (super::layout::TOOLBAR_H * scale).round() as usize;
    let profile = "Pessoal";
    let profile_w = scene.text.measure_width(profile, FontFace::Semibold, Typography::BODY).ceil();
    let made = pictures(scale);
    for (name, with_profile) in [("safari-state", false), ("actual", true)] {
        let input = LayoutInput {
            width: w, height: h, scale,
            mode: TabLayout::Separate, tabs: 1, pinned: 0, active: 0, favorites: None,
            sidebar: false, sidebar_width: 240.0, full_screen: false, close_right: false, downloads: false, slide: None,
            extensions: super::layout::some_extensions(usize::from(with_profile)), bar: bar_of(TabLayout::Separate, false, with_profile, false, &[]),
            trackers: 0.0,
            glide: None, buttons: Default::default(), drops: &[],
        };
        let layout = if with_profile { Layout::compute_with(input, Beside::Profile(profile_w)) } else { Layout::compute(input) };
        let mut tabs = Tabs::new();
        let id = tabs.open(shell_core::sonari::START_URL, true);
        if let Some(t) = tabs.get_mut(id) { t.loading = false; }
        let palette = super::tokens(&Appearance::default(), false);
        let buttons = ButtonPhysics::default();
        let mut lights = Lights::default();
        lights.state.focused = true;
        let button = super::extension_buttons::Button { face: Some(&made[0]), reads: true, open: false, off: 0.0, seen: 1.0 };
        let extension = super::extension_buttons::Shown { buttons: if with_profile { vec![button] } else { Vec::new() }, behind: false, more: false };
        let view = View {
            lights, strings: sonari_strings_in(Language::PtBr), tabs: &tabs, field: &field,
            field_focused: false, slide: Default::default(), said: None, hovered: None, progress: None, spin: 0.0,
            reload_turn: 0.0, private: false, icons: &icons, show_icons: true, always_titles: false,
            full_address: false, doubted: false, add_extension: false, site_door: None,
            translate_open: false, permits: Vec::new(), star: None, star_pop: 0.0,
            translate: Translated::None, history: (false, false), favorites_menu: None, fav_drop: None,
            landing: None, extensions: extension, privacy: (false, with_profile), drag: None,
            favorites: &[], site_icons: &site_icons, notice: None, reader: Default::default(),
            adder: Default::default(), bar: Default::default(), overview: false, downloads: None,
            tint: None, chrome_tint: None, buttons: &buttons, glass: GlassProfile::default(), asleep: &asleep,
            drop_list: &[], lens: None, drop_drag: None, drag_torn: false, sliding: false,
 toolbar: Default::default(),
            start: super::start_buttons::StartView {
                name: if with_profile { profile } else { "" },
                face: with_profile.then_some(ProfileFace { symbol: Symbol::Building, tint: Tint::None, first: true, over_page: false }),
                ..Default::default()
            },
            app: None,
        };
        let mut px = vec![palette.background | 0xFF00_0000; (w * h) as usize];
        for _ in 0..8 {
            scene.draw_chrome(&mut Canvas::new(&mut px, w as usize, h as usize), &layout, &view, &palette, false);
        }
        let rgb: Vec<u8> = px[..band * w as usize].iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
        std::fs::write(dir.join(format!("sonari-toolbar-white-{name}.png")), crate::test_png::encode_png(w, band as u32, &rgb)).unwrap();
        println!("{name}: field {:?} start {:?} actions {:?}", layout.address, layout.start, layout.actions_group);
    }
}

/// The bar of a site's app: at rest, with everything it can have, behind another window, and gone:
/// `MAKO_SETTINGS_SNAPSHOT_DIR=<dir> cargo test -p platform-windows --lib sonari_app_bar_snapshot -- --ignored`
#[test]
#[ignore = "writes PNGs to look at"]
fn sonari_app_bar_snapshot() {
    let dir = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
    let field = TextField::new("", 100);
    let (icons, site_icons, asleep) = (HashMap::new(), HashMap::new(), HashSet::new());
    let long = "Reunião de planejamento do trimestre com toda a equipe do projeto e convidados de fora";
    for scale in [1.0f32, 1.5, 2.0, 3.0] {
        let (w, h) = ((560.0 * scale).round() as u32, (400.0 * scale).round() as u32);
        let band = (super::layout::TOOLBAR_H * scale).round() as usize;
        for (look, dark, tint) in [("light", false, None), ("dark", true, None), ("green", true, Some(0xFF_128C4F)), ("cream", false, Some(0xFF_FFF4D6))] {
            let palette = super::tokens(&Appearance::default(), dark);
            let mut tabs = Tabs::new();
            tabs.open("https://conversas.example/", true);
            let mut sheet = Vec::new();
            let states = [("Conversas", false, true, false, None), (long, true, true, true, Some(Hit::Share)), ("Conversas", true, false, false, None), ("Conversas", false, true, false, None)];
            for (n, (title, all, focused, loading, lit)) in states.into_iter().enumerate() {
                let input = LayoutInput {
                    width: w,
                    height: h,
                    scale,
                    mode: TabLayout::Separate,
                    tabs: 1,
                    pinned: 0,
                    active: 0,
                    favorites: None,
                    sidebar: false,
                    sidebar_width: 240.0,
                    full_screen: false,
                    close_right: false,
                    downloads: all,
                    slide: None,
                    extensions: super::layout::some_extensions(usize::from(all) * 3),
                    bar: bar_of(TabLayout::Separate, false, false, false, &[]),
                    trackers: 0.0,
                    glide: None,
                    buttons: Default::default(),
                    drops: &[],
                };
                let layout = Layout::of_app(input, n == 3);
                let mut buttons = ButtonPhysics::default();
                buttons.set_hovered(lit);
                let started = Instant::now();
                for n in 1..60 {
                    buttons.step(started + Duration::from_millis(n * 16));
                }
                let mut lights = Lights::default();
                lights.state.focused = focused;
                let view = View {
                    lights,
                    strings: sonari_strings_in(Language::PtBr),
                    tabs: &tabs,
                    field: &field,
                    field_focused: false,
                    slide: Default::default(),
                    said: None,
                    hovered: lit,
                    progress: loading.then_some(0.3),
                    spin: 0.0,
                    reload_turn: 0.0,
                    private: false,
                    icons: &icons,
                    show_icons: true,
                    always_titles: false,
                    full_address: false,
                    doubted: false,
                    add_extension: false,
                    site_door: None,
                    translate_open: false,
                    permits: Vec::new(),
                    star: None,
                    star_pop: 0.0,
                    translate: Translated::None,
                    history: (all, false),
                    favorites_menu: None,
                    fav_drop: None,
                    landing: None,
                    extensions: Default::default(),
                    privacy: (false, false),
                    drag: None,
                    favorites: &[],
                    site_icons: &site_icons,
                    notice: None,
                    reader: Default::default(),
                    adder: Default::default(),
                    bar: Default::default(),
                    overview: false,
                    downloads: all.then_some((true, Some(0.4), 1)),
                    tint,
                    chrome_tint: None,
                    buttons: &buttons,
                    glass: GlassProfile::default(),
                    asleep: &asleep,
                    drop_list: &[],
                    lens: None,
                    drop_drag: None,
                    drag_torn: false,
                    sliding: false,
                    toolbar: Default::default(),
                    start: Default::default(),
                    app: Some(title),
                };
                let mut px = vec![palette.background | 0xFF00_0000; (w * h) as usize];
                scene.draw_chrome(&mut Canvas::new(&mut px, w as usize, h as usize), &layout, &view, &palette, dark);
                sheet.extend_from_slice(&px[..band * w as usize]);
            }
            let rgb: Vec<u8> = sheet.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            let name = format!("sonari-app-bar-{look}-{}.png", (scale * 100.0) as u32);
            std::fs::write(dir.join(name), crate::test_png::encode_png(w, (band * 4) as u32, &rgb)).unwrap();
        }
    }
}

/// The new glass over strongly coloured and high-contrast pages, the raw page left visible below
/// the chrome: `MAKO_SETTINGS_SNAPSHOT_DIR=<dir> cargo test -p platform-windows --lib sonari_glass_stress_snapshot -- --ignored`
#[test]
#[ignore = "writes PNGs to look at"]
fn sonari_glass_stress_snapshot() {
    let dir = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
    let field = TextField::new("", 100);
    let (icons, site_icons, asleep) = (HashMap::new(), HashMap::new(), HashSet::new());
    let looks = [
        ("orange", 0xFFFF_7200u32),
        ("yellow", 0xFF_FFD60A),
        ("electric", 0xFF_0A84FF),
        ("red", 0xFF_C8102E),
        ("navy", 0xFF_151E2A),
        ("black", 0xFF_000000),
        ("purple", 0xFF_7B2FF7),
        ("green", 0xFF_00C853),
        ("nearblack", 0xFF_050505),
    ];
    for scale in [1.0f32, 2.0] {
        let (w, h) = ((1251.0 * scale).round() as u32, (250.0 * scale).round() as u32);
        for (name, bg) in looks {
            let dark = shell_core::sonari::is_dark_color(bg);
            let palette = super::tokens(&Appearance::default(), dark);
            let mut tabs = Tabs::new();
            for (url, title) in [
                ("https://example.com/0", "Exemplo"),
                ("https://example.com/1", "Um título de tamanho médio"),
                ("https://example.com/2", "Notas"),
            ] {
                let id = tabs.open(url, true);
                tabs.get_mut(id).unwrap().title = title.into();
            }
            tabs.select(1);
            let layout = Layout::compute(LayoutInput {
                width: w,
                height: h,
                scale,
                mode: TabLayout::Separate,
                tabs: 3,
                pinned: 0,
                active: 1,
                favorites: None,
                sidebar: false,
                sidebar_width: 240.0,
                full_screen: false,
                close_right: false,
                downloads: false,
                slide: None,
                extensions: &[],
                bar: bar_of(TabLayout::Separate, false, false, false, &[]),
                trackers: 0.0,
                glide: None,
                buttons: Default::default(),
                drops: &[],
            });
            let buttons = ButtonPhysics::default();
            let mut lights = Lights::default();
            lights.state.focused = true;
            let view = View {
                lights,
                strings: sonari_strings_in(Language::PtBr),
                tabs: &tabs,
                field: &field,
                field_focused: false,
                slide: Default::default(),
                said: None,
                hovered: None,
                progress: None,
                spin: 0.0,
                reload_turn: 0.0,
                private: false,
                icons: &icons,
                show_icons: true,
                always_titles: false,
                full_address: false,
                doubted: false,
                add_extension: false,
                site_door: None,
                translate_open: false,
                permits: Vec::new(),
                star: None,
                star_pop: 0.0,
                translate: Translated::None,
                history: (false, false),
                favorites_menu: None,
                fav_drop: None,
                landing: None,
                extensions: Default::default(),
                privacy: (false, false),
                drag: None,
                favorites: &[],
                site_icons: &site_icons,
                notice: None,
                reader: Default::default(),
                adder: Default::default(),
                bar: Default::default(),
                overview: false,
                downloads: None,
                tint: Some(bg),
                chrome_tint: Some(bg),
                buttons: &buttons,
                glass: GlassProfile::default(),
                asleep: &asleep,
                drop_list: &[],
                lens: None,
                drop_drag: None,
                drag_torn: false,
                sliding: false,
                toolbar: Default::default(),
                start: Default::default(),
                app: None,
            };
            let mut px = vec![bg; (w * h) as usize];
            scene.draw_chrome(&mut Canvas::new(&mut px, w as usize, h as usize), &layout, &view, &palette, dark);
            let rgb: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            let file = format!("sonari-contrast-{name}-{}.png", (scale * 100.0) as u32);
            std::fs::write(dir.join(file), crate::test_png::encode_png(w, h, &rgb)).unwrap();
        }
    }
}

/// The sidebar's pages, each as it is in the window: its own lines, the Favorites, a folder of them,
/// the same in one line each, the Reading List, and that list with nothing in it:
/// `MAKO_SETTINGS_SNAPSHOT_DIR=<dir> cargo test -p platform-windows --lib sonari_sidebar_snapshot -- --ignored`
#[test]
#[ignore = "writes PNGs to look at"]
fn sonari_sidebar_snapshot() {
    let dir = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
    let t = sonari_strings_in(Language::PtBr);
    let line = |row, title: &str| plain_line(row, Entry::new(title, "https://example.com/"));
    let sign = |row, title: &str, mark| SideLine { glyph: Some(Sign::Mark(mark)), ..line(row, title) };
    let folder = |id, title: &str, count, height| {
        let mut line = line(SideRow::Favorite(id), title);
        (line.entry.folder, line.entry.count, line.height) = (Some(Vec::new()), count, height);
        line
    };
    let page = |row, title: &str, said: &str| {
        let mut line = line(row, title);
        line.entry.detail = said.to_string();
        SideLine { large: Some((1, 0)), ..line }
    };
    let head = |list, name: &str, hint: &str, find| vec![SideLine { height: side_panel::TITLE_H, ..line(SideRow::Panel(list), name) }, SideLine { height: find, ..line(SideRow::Find, hint) }];
    let favorites = |name: &str, hint: &str, rest: Vec<SideLine>| {
        let mut lines = head(SidebarList::Bookmarks, name, hint, side_panel::FIND_H);
        lines.extend(rest);
        lines
    };
    let reading = |rest: Vec<SideLine>| {
        let mut lines = head(SidebarList::ReadingList, t.sidebar_reading_list, t.reading_search, side_panel::FIND_NEAR);
        let halves = Entry { detail: t.reading_unread.to_string(), ..Entry::new(t.reading_all, "") };
        lines.push(SideLine { height: side_panel::WHICH_H, ..plain_line(SideRow::Which, halves) });
        lines.extend(rest);
        lines
    };
    let tab = |id| SideRow::Tab { id, pinned: false, sound: None };
    let long = "A page whose title is long enough for a second line of it, and for more";
    let pages: [(&str, Vec<SideLine>); 6] = [
        ("lines", vec![
            SideLine { expanded: true, ..sign(SideRow::Set(None), "4 Abas", Icon::Desktop) },
            SideLine { selected: true, glyph: Some(Sign::Star), ..line(tab(0), t.page_start) },
            line(tab(1), "example.com"),
            sign(tab(2), t.sidebar_history, Icon::Clock),
            line(SideRow::Header, t.sidebar_saved),
            sign(SideRow::Saved(SidebarList::Bookmarks), t.sidebar_bookmarks, Icon::Book),
            sign(SideRow::Saved(SidebarList::ReadingList), t.sidebar_reading_list, Icon::Glasses),
        ]),
        ("favorites", favorites(t.sidebar_bookmarks, t.fav_search, vec![folder(1, "Work", 12, 32.0), folder(2, "Reading", 0, 32.0), page(SideRow::Favorite(3), "Example", ""), page(SideRow::Favorite(4), long, "")])),
        ("folder", favorites("Work", &shell_core::i18n::fill(t.fav_search_in, &[&"Work"]), vec![page(SideRow::Favorite(3), "Example", ""), line(SideRow::Nothing, t.sidebar_empty)])),
        ("compact", favorites(t.sidebar_bookmarks, t.fav_search, vec![
            SideLine { expanded: true, ..folder(1, "Work", 2, side_panel::COMPACT) },
            SideLine { depth: 1, height: side_panel::COMPACT, ..line(SideRow::Favorite(3), "Example") },
            SideLine { depth: 1, ..folder(5, "Later", 0, side_panel::COMPACT) },
            SideLine { height: side_panel::COMPACT, ..line(SideRow::Favorite(4), long) },
        ])),
        ("reading", reading(vec![page(SideRow::Item(SidebarList::ReadingList, 0), "Example", "What it is about."), page(SideRow::Item(SidebarList::ReadingList, 1), long, long)])),
        ("nothing", reading(vec![plain_line(SideRow::Nothing, Entry { detail: t.reading_none_text.to_string(), ..Entry::new(t.reading_none, "") })])),
    ];
    let field = TextField::default();
    for scale in [1.0f32, 1.5, 2.0] {
        let (w, h) = ((240.0 * scale).round() as usize, (560.0 * scale).round() as usize);
        for (look, dark) in [("light", false), ("dark", true)] {
            let palette = super::tokens(&Appearance::default(), dark);
            let area = RectF::new(0.0, 0.0, w as f32, h as f32);
            // The pages side by side, over what the glass lets through: white, or black.
            let under = if dark { 0 } else { 255 };
            let mut all = vec![0u8; w * pages.len() * h * 3];
            for (at, (_, lines)) in pages.iter().enumerate() {
                let mut lines = lines.clone();
                side_panel::measure(&mut scene.text, &mut lines, area.width, scale);
                let mut geom = sidebar_geometry(area, 52.0 * scale, scale, &lines, 0.0);
                if let Some(n) = lines.iter().position(|line| line.row == SideRow::Which) {
                    geom.split = side_panel::split_at(&mut scene.text, &lines[n], geom.rows[n], scale);
                }
                assert!(geom.height <= geom.list.height + 1.0, "every line shows: {}", geom.height);
                let mut px = vec![0u32; w * h];
                let mut side_look = super::group_side::SideLook::default();
                side_look.find = Some((&field, false));
                scene.draw_sidebar(&mut Canvas::new(&mut px, w, h), area, &geom, &lines, &HashMap::new(), None, &side_look, &palette, dark, scale);
                for (n, p) in px.iter().enumerate() {
                    let to = ((n / w) * w * pages.len() + at * w + n % w) * 3;
                    for (k, by) in [16, 8, 0].into_iter().enumerate() {
                        all[to + k] = ((p >> by & 0xFF) + under * (255 - (p >> 24)) / 255).min(255) as u8;
                    }
                }
            }
            let name = format!("sonari-sidebar-{look}-{}.png", (scale * 100.0) as u32);
            std::fs::write(dir.join(name), crate::test_png::encode_png((w * pages.len()) as u32, h as u32, &all)).unwrap();
        }
    }
}

/// Renders the exact matching pages from real Mac 4K Safari 27 (`f838`, `f472`, `f150`, `f40`),
/// macOS 27.2 (26B123 RT=0) Safari 27.2 (`au_navy`, `au_red`, `au_black5`, `macosicons`,
/// `au_white`), and the user's YouTube window for pixel-aligned side-by-side comparison.
/// `MAKO_SETTINGS_SNAPSHOT_DIR=<dir> cargo test -p platform-windows --lib sonari_safari_compare_snapshot -- --ignored --nocapture`
#[test]
#[ignore = "writes Safari side-by-side comparison PNGs"]
fn sonari_safari_compare_snapshot() {
    use super::material::{set_tune, Tune};
    let dir = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
    let (icons, site_icons, asleep) = (HashMap::new(), HashMap::new(), HashSet::new());
    set_tune(Tune::DEFAULT);

    struct Case<'a> {
        name: &'a str,
        w: u32,
        h: u32,
        scale: f32,
        dark: bool,
        band: u32,
        url: &'a str,
        tabs: &'a [&'a str],
        active: usize,
        profile: Option<(&'a str, Symbol, Tint)>,
        extensions: usize,
        privacy: bool,
        home: bool,
        downloads: bool,
        focused_field: bool,
        lang: Language,
    }

    let cases = [
        // 4K Real Mac Safari 27 matches (2x Retina, 1400 DIP -> 2800 px wide)
        Case {
            name: "cmp_4k_appleinsider_navy_2x",
            w: 2800, h: 200, scale: 2.0, dark: true, band: 0xFF_151E2A,
            url: "https://appleinsider.com/", tabs: &["iphone 18 - Google Search", "appleinsider.com"], active: 1,
            profile: Some(("Apple News", Symbol::Tools, Tint::Purple)),
            extensions: 0, privacy: false, home: false, downloads: false, focused_field: false, lang: Language::EnUs,
        },
        Case {
            name: "cmp_4k_apple_grey57_2x",
            w: 2800, h: 200, scale: 2.0, dark: true, band: 0xFF_393939,
            url: "https://apple.com/", tabs: &["iphone 18 - Google Search", "Apple"], active: 1,
            profile: Some(("Test", Symbol::Tools, Tint::Purple)),
            extensions: 1, privacy: false, home: false, downloads: false, focused_field: false, lang: Language::EnUs,
        },
        Case {
            name: "cmp_4k_cnn_black_2x",
            w: 2800, h: 200, scale: 2.0, dark: true, band: 0xFF_050505,
            url: "https://cnn.com/", tabs: &["CNN"], active: 0,
            profile: Some(("Personal", Symbol::Person, Tint::Blue)),
            extensions: 3, privacy: false, home: true, downloads: false, focused_field: false, lang: Language::EnUs,
        },
        Case {
            name: "cmp_4k_start_light_2x",
            w: 2800, h: 200, scale: 2.0, dark: false, band: 0xFF_FAFAFA,
            url: "", tabs: &["Start Page"], active: 0,
            profile: Some(("Personal", Symbol::Person, Tint::Blue)),
            extensions: 3, privacy: false, home: true, downloads: false, focused_field: true, lang: Language::EnUs,
        },
        // Light glass over cool light-grey sidebar (#E7E8ED, exact pixel color of Safari 4K t=8:57)
        Case {
            name: "cmp_light_sidebar_537_2x",
            w: 2800, h: 200, scale: 2.0, dark: false, band: 0xFF_E7E8ED,
            url: "https://youtube.com/", tabs: &["YouTube"], active: 0,
            profile: None,
            extensions: 0, privacy: false, home: false, downloads: false, focused_field: false, lang: Language::EnUs,
        },
        Case {
            name: "cmp_light_sidebar_537_1x",
            w: 1400, h: 112, scale: 1.0, dark: false, band: 0xFF_E7E8ED,
            url: "https://youtube.com/", tabs: &["YouTube"], active: 0,
            profile: None,
            extensions: 0, privacy: false, home: false, downloads: false, focused_field: false, lang: Language::EnUs,
        },
        // macOS 27.2 (26B123 RT=0) Safari 27.2 matches (1x, 1326 px wide)
        Case {
            name: "cmp_e1_navy_1x",
            w: 1326, h: 112, scale: 1.0, dark: true, band: 0xFF_151E2A,
            url: "file:///Users/wsm/adaptive/pages/au_navy.html",
            tabs: &["Roblox: Play Free Online Games - Sign Up to Play!", "macOSicons - 30,000+ free macOS icons", "AU NAVY 21,30,42"],
            active: 2, profile: None, extensions: 0, privacy: false, home: false, downloads: true, focused_field: false, lang: Language::EnUs,
        },
        Case {
            name: "cmp_e1_red_1x",
            w: 1326, h: 112, scale: 1.0, dark: true, band: 0xFF_E02020,
            url: "file:///Users/wsm/adaptive/pages/au_red.html",
            tabs: &["Roblox: Play Free Online Games - Sign Up to Play!", "macOSicons - 30,000+ free macOS icons", "AU RED"],
            active: 2, profile: None, extensions: 0, privacy: false, home: false, downloads: true, focused_field: false, lang: Language::EnUs,
        },
        Case {
            name: "cmp_e1_black5_1x",
            w: 1326, h: 112, scale: 1.0, dark: true, band: 0xFF_050505,
            url: "file:///Users/wsm/adaptive/pages/au_black5.html",
            tabs: &["Roblox: Play Free Online Games - Sign Up to Play!", "macOSicons - 30,000+ free macOS icons", "AU BLACK 5"],
            active: 2, profile: None, extensions: 0, privacy: false, home: false, downloads: true, focused_field: false, lang: Language::EnUs,
        },
        Case {
            name: "cmp_e1_macosicons_1x",
            w: 1326, h: 112, scale: 1.0, dark: true, band: 0xFF_1D1D1D,
            url: "https://macosicons.com/",
            tabs: &["Roblox: Play Free Online Games - Sign Up to Play!", "macOSicons - 30,000+ free macOS icons"],
            active: 1, profile: None, extensions: 0, privacy: false, home: false, downloads: true, focused_field: false, lang: Language::EnUs,
        },
        Case {
            name: "cmp_e1_white_light_1x",
            w: 1326, h: 112, scale: 1.0, dark: false, band: 0xFF_FFFFFF,
            url: "file:///Users/wsm/adaptive/pages/au_white.html",
            tabs: &["Roblox: Play Free Online Games - Sign Up to Play!", "macOSicons - 30,000+ free macOS icons", "AU WHITE"],
            active: 2, profile: None, extensions: 0, privacy: false, home: false, downloads: true, focused_field: false, lang: Language::EnUs,
        },
        // User's exact YouTube window match (1x, 1920 px wide)
        Case {
            name: "cmp_user_youtube_1x",
            w: 1920, h: 112, scale: 1.0, dark: true, band: 0xFF_0F0F0F,
            url: "https://www.youtube.com/",
            tabs: &["Home - Roblox", "(2) YouTube"],
            active: 1, profile: None, extensions: 1, privacy: true, home: false, downloads: false, focused_field: false, lang: Language::PtBr,
        },
    ];

    for c in &cases {
        super::night::set(c.dark);
        let palette = super::tokens(&Appearance::default(), c.dark);
        let field = TextField::new(c.url, 200);
        let made = pictures(c.scale);
        let mut tabs = Tabs::new();
        for (i, title) in c.tabs.iter().enumerate() {
            let id = tabs.open(if i == c.active { c.url } else { "https://example.com/" }, i == c.active);
            if let Some(tab) = tabs.get_mut(id) {
                tab.title = (*title).into();
                tab.can_back = i == c.active && !c.url.is_empty();
            }
        }
        let beside = if let Some((pname, _, _)) = c.profile {
            let pw = scene.text.measure_width(pname, FontFace::Semibold, (Typography::BODY * c.scale).round()).ceil();
            Beside::Profile(pw)
        } else {
            Beside::Arrow
        };
        let input = LayoutInput {
            width: c.w,
            height: c.h,
            scale: c.scale,
            mode: TabLayout::Separate,
            tabs: c.tabs.len(),
            pinned: 0,
            active: c.active,
            favorites: None,
            sidebar: false,
            sidebar_width: 240.0,
            full_screen: false,
            close_right: false,
            downloads: c.downloads,
            slide: None,
            extensions: super::layout::some_extensions(c.extensions),
            bar: bar_of(TabLayout::Separate, c.home, c.privacy, false, &[]),
            trackers: 0.0,
            glide: None,
            buttons: Default::default(),
            drops: &[],
        };
        let layout = Layout::compute_with(input, beside);
        let buttons = ButtonPhysics::default();
        let mut lights = Lights::default();
        lights.state.focused = true;
        let ext_buttons: Vec<_> = (0..c.extensions)
            .map(|i| super::extension_buttons::Button {
                face: Some(&made[i % made.len()]),
                reads: true,
                open: false,
                off: 0.0,
                seen: 1.0,
            })
            .collect();
        let extension = super::extension_buttons::Shown { buttons: ext_buttons, behind: false, more: false };
        let start = if let Some((pname, sym, tint)) = c.profile {
            super::start_buttons::StartView {
                name: pname,
                face: Some(ProfileFace { symbol: sym, tint, first: false, over_page: false }),
                ..Default::default()
            }
        } else {
            Default::default()
        };
        let view = View {
            lights,
            strings: sonari_strings_in(c.lang),
            tabs: &tabs,
            field: &field,
            field_focused: c.focused_field,
            slide: super::field_slide::Shown::still(c.focused_field),
            said: None,
            hovered: None,
            progress: None,
            spin: 0.0,
            reload_turn: 0.0,
            private: false,
            icons: &icons,
            show_icons: true,
            always_titles: false,
            full_address: c.url.starts_with("file:///"),
            doubted: false,
            add_extension: false,
            site_door: None,
            translate_open: false,
            permits: Vec::new(),
            star: if c.url.starts_with("https://") { Some(false) } else { None },
            star_pop: 0.0,
            translate: Translated::None,
            history: (!c.url.is_empty(), false),
            favorites_menu: None,
            fav_drop: None,
            landing: None,
            extensions: extension,
            privacy: (false, c.privacy),
            drag: None,
            favorites: &[],
            site_icons: &site_icons,
            notice: None,
            reader: Default::default(),
            adder: Default::default(),
            bar: Default::default(),
            overview: false,
            downloads: if c.downloads { Some((false, None, 0)) } else { None },
            tint: Some(c.band),
            chrome_tint: Some(c.band),
            buttons: &buttons,
            glass: GlassProfile::default(),
            asleep: &asleep,
            drop_list: &[],
            lens: None,
            drop_drag: None,
            drag_torn: false,
            sliding: false,
            toolbar: Default::default(),
            start,
            app: None,
        };
        let mut px = vec![c.band; (c.w * c.h) as usize];
        for _ in 0..4 {
            scene.draw_chrome(&mut Canvas::new(&mut px, c.w as usize, c.h as usize), &layout, &view, &palette, c.dark);
        }
        let rgb: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
        std::fs::write(dir.join(format!("{}.png", c.name)), crate::test_png::encode_png(c.w, c.h, &rgb)).unwrap();
        println!("wrote {}.png ({}x{}, band={:06X})", c.name, c.w, c.h, c.band & 0xFF_FFFF);
    }
    super::night::set(false);
    set_tune(Tune::DEFAULT);
}

/// The toolbar with a page under it, as the compositor shows it (`under_glass.rs`).
/// Run with:
/// `MAKO_SONARI_COMPARE_DIR=<dir> cargo test -p platform-windows --lib sonari_live_backdrop_snapshot -- --ignored --nocapture`
#[test]
#[ignore = "writes live-backdrop PNGs for visual inspection"]
fn sonari_live_backdrop_snapshot() {
    use super::material::{Tune, set_tune};
    use super::under_bar::{Band, GRAIN, Past, Shot, Work};

    let dir = std::env::var_os("MAKO_SONARI_COMPARE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("mako-re27").join("sonari-compare"));
    std::fs::create_dir_all(&dir).unwrap();
    set_tune(Tune::DEFAULT);

    let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
    let icons = HashMap::new();
    let site_icons = HashMap::new();
    let asleep = std::collections::HashSet::new();

    // Helper: synthesize a rich realistic page at GRAIN=4 DIP and feed it through `Past::backdrop`.
    let make_backdrop = |cols: usize, rows_page: usize, down: f32, band_col: u32, dark: bool, pixel_fn: &dyn Fn(usize, usize) -> u32| {
        let mut pixels = vec![0u32; cols * rows_page];
        for y in 0..rows_page {
            for x in 0..cols {
                pixels[y * cols + x] = pixel_fn(x, y);
            }
        }
        let mut past = Past::default();
        past.take(Shot {
            wide: cols,
            tall: rows_page,
            pixels: &pixels,
            down: 0.0,
            across: 0.0,
            width: cols as f32 * GRAIN,
            height: rows_page as f32 * GRAIN,
            head: 0.0,
            bar: 0.0,
        });
        let (mut b10, mut b16) = (Vec::new(), Vec::new());
        let band = Band { down, across: 0.0, tall: 96.0, colour: band_col, dark, back: band_col };
        let (bw, bh) = past.backdrop(band, &mut Work::default(), &mut b10, &mut b16).expect("live backdrop");
        (bw, bh, b10, b16)
    };

    let render_case = |scene: &mut Scene, name: &str, w: u32, h: u32, scale: f32, dark: bool, band: u32, url: &str, ub: Option<super::glass::UnderBackdrop>, page_below: &dyn Fn(u32, u32) -> u32| {
        super::night::set(dark);
        let palette = super::tokens(&Appearance::default(), dark);
        let field = TextField::new(url, 200);
        let made = pictures(scale);
        let mut tabs = Tabs::new();
        let t0 = tabs.open("https://www.apple.com/", false);
        tabs.get_mut(t0).unwrap().title = "Apple".into();
        let t1 = tabs.open(url, true);
        tabs.get_mut(t1).unwrap().title = "Live Liquid Glass".into();
        tabs.get_mut(t1).unwrap().can_back = true;
        let input = LayoutInput {
            width: w,
            height: h + (120.0 * scale) as u32,
            scale,
            mode: TabLayout::Separate,
            tabs: tabs.len(),
            pinned: 0,
            active: 1,
            favorites: None,
            sidebar: false,
            sidebar_width: 240.0,
            full_screen: false,
            close_right: false,
            downloads: false,
            slide: None,
            extensions: super::layout::some_extensions(1),
            bar: bar_of(TabLayout::Separate, false, false, false, &[]),
            trackers: 0.0,
            glide: None,
            buttons: Default::default(),
            drops: &[],
        };
        let layout = Layout::compute_with(input, Beside::Arrow);
        let buttons = ButtonPhysics::default();
        let mut lights = Lights::default();
        lights.state.focused = true;
        let extension = super::extension_buttons::Shown {
            buttons: vec![super::extension_buttons::Button {
                face: Some(&made[0]),
                reads: true,
                open: false,
                off: 0.0,
                seen: 1.0,
            }],
            behind: false,
            more: false,
        };
        let view = View {
            lights,
            strings: sonari_strings_in(Language::EnUs),
            tabs: &tabs,
            field: &field,
            field_focused: false,
            slide: Default::default(),
            said: None,
            hovered: None,
            progress: None,
            spin: 0.0,
            reload_turn: 0.0,
            private: false,
            icons: &icons,
            show_icons: true,
            always_titles: false,
            full_address: false,
            doubted: false,
            add_extension: false,
            site_door: None,
            translate_open: false,
            permits: Vec::new(),
            star: Some(false),
            star_pop: 0.0,
            translate: Translated::None,
            history: (true, false),
            favorites_menu: None,
            fav_drop: None,
            landing: None,
            extensions: extension,
            privacy: (false, false),
            drag: None,
            favorites: &[],
            site_icons: &site_icons,
            notice: None,
            reader: Default::default(),
            adder: Default::default(),
            bar: Default::default(),
            overview: false,
            downloads: None,
            tint: Some(band),
            chrome_tint: Some(band),
            buttons: &buttons,
            glass: GlassProfile::default(),
            asleep: &asleep,
            drop_list: &[],
            lens: None,
            drop_drag: None,
            drag_torn: false,
            sliding: false,
            toolbar: Default::default(),
            start: Default::default(),
            app: None,
        };
        let total_h = h + (80.0 * scale) as u32;
        let mut px = vec![band; (w * total_h) as usize];
        let chrome_h = layout.chrome.bottom().round() as u32;
        for y in chrome_h..total_h {
            for x in 0..w {
                px[(y * w + x) as usize] = page_below(x, y - chrome_h);
            }
        }
        scene.draw_chrome(&mut Canvas::new(&mut px, w as usize, total_h as usize), &layout, &view, &palette, dark);
        if let Some(ub) = ub {
            let size = (w as usize, chrome_h as usize);
            let ub = super::glass::UnderBackdrop { width: w as f32, height: chrome_h as f32, ..ub };
            let (mut bar, mut glass, mut mask) = (Vec::new(), Vec::new(), Vec::new());
            super::under_glass::bar(&ub, band, dark, &mut bar);
            super::under_glass::glass(&ub, band, dark, &scene.shapes, scale, &mut glass);
            super::under_glass::mask(&scene.shapes, size, &mut mask);
            let made = super::under_glass::composed(&px[..size.0 * size.1], size, &ub, dark, [&bar, &glass, &mask]);
            px[..made.len()].copy_from_slice(&made);
        }
        let rgb: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
        std::fs::write(dir.join(format!("{name}.png")), crate::test_png::encode_png(w, total_h, &rgb)).unwrap();
        println!("wrote {name}.png ({w}x{total_h})");
    };

    // 1. Light 2x over vivid scrolled photo/card grid + left grey sidebar (matching 4K t=537s optics)
    let light_card = |x_dip: f32, y_dip: f32| -> u32 {
        if x_dip < 260.0 {
            return 0xFF_E2E6EA;
        }
        let col = ((x_dip - 260.0) / 280.0) as i32;
        let local_x = (x_dip - 260.0) % 280.0;
        if local_x < 16.0 || local_x > 264.0 || (y_dip % 140.0) < 12.0 {
            return 0xFF_FFFFFF;
        }
        match col.rem_euclid(4) {
            0 => 0xFF_1D78D8, // cobalt ocean card
            1 => 0xFF_E87A24, // warm sunset card
            2 => 0xFF_1E9A6C, // emerald card
            _ => 0xFF_7A42D4, // deep violet card (right edge refracting into Share/+/Tabs!)
        }
    };
    let (bw, bh, b10, b16) = make_backdrop(360, 100, 120.0, 0xFF_FFFFFF, false, &|cx, cy| light_card(cx as f32 * GRAIN, cy as f32 * GRAIN));
    render_case(
        &mut scene,
        "live_light_photo_cards_2x",
        2880,
        176,
        2.0,
        false,
        0xFF_FFFFFF,
        "https://apple.com/safari/",
        Some(super::glass::UnderBackdrop { x: 0.0, y: 0.0, width: 0.0, height: 0.0, cols: bw, rows: bh, blur10: b10, blur16: b16 }),
        &|x, y| light_card(x as f32 / 2.0, 120.0 + y as f32 / 2.0),
    );

    // 2. Dark 2x over scrolled YouTube-like vibrant video thumbnails on #0F0F0F dark ground
    let dark_card = |x_dip: f32, y_dip: f32| -> u32 {
        let col = (x_dip / 290.0) as i32;
        let lx = x_dip % 290.0;
        if lx < 14.0 || lx > 276.0 || (y_dip % 150.0) < 14.0 {
            return 0xFF_0F0F0F;
        }
        match col.rem_euclid(5) {
            0 => 0xFF_D83232, // crimson YouTube thumbnail
            1 => 0xFF_2274D8, // electric blue
            2 => 0xFF_E6B020, // bright gold/amber
            3 => 0xFF_18A078, // teal emerald
            _ => 0xFF_8A38CC, // purple
        }
    };
    let (bw, bh, b10, b16) = make_backdrop(360, 100, 110.0, 0xFF_0F0F0F, true, &|cx, cy| dark_card(cx as f32 * GRAIN, cy as f32 * GRAIN));
    render_case(
        &mut scene,
        "live_dark_youtube_cards_2x",
        2880,
        176,
        2.0,
        true,
        0xFF_0F0F0F,
        "https://www.youtube.com/",
        Some(super::glass::UnderBackdrop { x: 0.0, y: 0.0, width: 0.0, height: 0.0, cols: bw, rows: bh, blur10: b10, blur16: b16 }),
        &|x, y| dark_card(x as f32 / 2.0, 110.0 + y as f32 / 2.0),
    );

    // 3. Dark 1x scrollY == 0 Amazon-like navy header (#131921) projecting over neutral #1D1D1D fallback
    let (bw, bh, b10, b16) = make_backdrop(360, 60, 0.0, 0xFF_1D1D1D, true, &|_, _| 0xFF_131921);
    render_case(
        &mut scene,
        "live_dark_amazon_top0_1x",
        1440,
        88,
        1.0,
        true,
        0xFF_1D1D1D,
        "https://www.amazon.com/",
        Some(super::glass::UnderBackdrop { x: 0.0, y: 0.0, width: 0.0, height: 0.0, cols: bw, rows: bh, blur10: b10, blur16: b16 }),
        &|_, y| if y < 48 { 0xFF_131921 } else { 0xFF_EAEDED },
    );

    // 4. Light 2x pure white + sidebar split (zero scrolled cards) proving maxLuminanceSDR=0.94 + ringShadow
    render_case(
        &mut scene,
        "live_light_white_pearl_2x",
        2880,
        176,
        2.0,
        false,
        0xFF_FFFFFF,
        "https://developer.apple.com/",
        None,
        &|x, _| if x < 520 { 0xFF_E2E6EA } else { 0xFF_FFFFFF },
    );

    super::night::set(false);
    set_tune(Tune::DEFAULT);
}
