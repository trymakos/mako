//! What Sonari's panels lie on: the glass of its menus (`mac_menu`), one and the same whatever is
//! drawn over it.
//!
//! Glass bends and blurs what is behind it, and a panel in the window's own compositor would see
//! itself there. So each layer has a window of its own over Sonari's ([`Pane`]), left out of what
//! glass is seen through, as a menu has. It lets every click through: the pointer and the keys stay
//! Sonari's. Where there is no view of the desktop to be had, the panel is drawn in the window
//! instead, over the system's blur ([`TopLayer`]).
//!
//! At rest nothing is drawn; it draws itself while it comes, goes or changes tone, and when what is
//! behind it changes. A while after it is gone its window and its surfaces go too.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use mako_ui::canvas::Canvas;
use mako_ui::color::with_alpha;
use mako_ui::geom::RectF;
use mako_ui::motion::bezier;
use mako_ui::tokens::ThemeTokens;
use shell_core::{DockTheme, ScreenRect};
use shell_ui::{CLOSE_FADE_DURATION, close_fade_alpha};
use tidal_glass::math::Vec2;
use tidal_glass::tidal_glass::GlassShape;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GW_HWNDPREV, GWL_EXSTYLE, GetClientRect,
    GetWindow, GetWindowLongW, GetWindowRect, HWND_TOP, HWND_TOPMOST, IDC_ARROW, IsIconic,
    KillTimer, LWA_ALPHA, LoadCursorW, MA_NOACTIVATE, RegisterClassExW, SW_HIDE, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SetLayeredWindowAttributes, SetTimer, SetWindowPos, ShowWindow, WM_DESTROY, WM_ENTERSIZEMOVE,
    WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_MOUSEACTIVATE, WM_PAINT, WM_TIMER, WM_WINDOWPOSCHANGED,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

use super::start_card;
use super::together::Shared;
use crate::app_window::{AppWakeHandle, MakoAppWindow};
use crate::comp_backdrop::{PanelGlass, TopLayer};
use crate::dcomp::DCompContext;
use crate::finder_window::MenuCapture;
use crate::glass_menu::{BLINK, FIRST_BACKDROP, is_ready_by};
use crate::glass_menu::gpu::{GlassText, MenuMaterial, MenuShader};
use crate::live_backdrop::WM_APP_LIVE_FRAME;
use crate::mac_menu;
use crate::mac_popover::{self, Tail};
use crate::menu_styler::MenuPalette;
use crate::window::DwmVsyncPacer;
use crate::window_moves::WindowMove;

/// A refresh of the display, while there is something moving.
const WM_APP_PANE_FRAME: u32 = 0x8000 + 0x5F;
/// Around the glass, for its shadow and what it reads there: a menu's.
const PAD: f32 = 32.0;
/// After so long with nothing to show, its window goes with its surfaces.
const RESTS_AFTER_MS: u32 = 60_000;
const REST: usize = 1;
/// Its window is made this much at a time, or a list that grows as one types would have a new one
/// with each letter.
const STEP: i32 = 128;
/// The glass that could not be made is not tried for again and again.
const ATTEMPTS: u8 = 3;

/// Which of the layers of a window lies over which, from the lowest up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Rank {
    /// AutoFill's list.
    Forms,
    /// Find on Page.
    Find,
    /// The page's zoom.
    Zoom,
    /// A tab's card.
    Card,
    /// The line and the shadow round an extension's popup.
    Popup,
    /// The popovers and the questions.
    Top,
    /// The balloons of a profile's symbol and colour, which come out of a question too.
    Picks,
    /// Signing in.
    Identity,
    /// What is dragged.
    Ghost,
    Tip,
}

impl Rank {
    /// So small a thing floats low: how much of a menu's shadow it casts (the Dock's names too).
    fn cast(self) -> f32 {
        match self {
            Self::Tip | Self::Ghost => 0.45,
            _ => 1.0,
        }
    }
}

/// A popover that hangs from a button: none of them is another that moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hung {
    Downloads,
    Privacy,
    Site,
    StartEdit,
    Translate,
    Words,
    Zoom,
}

/// How a panel comes and goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Manner {
    /// There at once, and it fades out: what hangs from nothing. A Mac fades one in too; ours does
    /// not, as the page shows through glass that is half there, and the blur seems to come late.
    #[default]
    Popover,
    /// As a Mac's popover: whole from the start, it grows out of the button its tail points at, and
    /// goes back into it as it fades.
    Balloon(Hung),
    /// As a balloon with no button to come out of: from the middle of its top, and back there.
    Sprung,
    /// As a menu: there at once, and it fades out.
    Menu,
    /// As the card under Safari's address field: whole from the start, it grows the last bit from its
    /// top on a spring. It is gone at once.
    Card,
    /// As Safari's suggestions: there at once, and gone at once.
    AtOnce,
    /// As the sheet a Mac hangs from a toolbar, on the glass of one: it slides down to its place, whole
    /// from the start, and back up as it fades.
    Sheet,
}

impl Manner {
    /// What hangs from the address field: it is gone at once.
    const fn is_the_fields(self) -> bool {
        matches!(self, Self::Card | Self::AtOnce)
    }

    const fn springs(self) -> bool {
        matches!(self, Self::Balloon(_) | Self::Sprung)
    }

    /// How far around its glass there is something of it, in points.
    const fn reach(self) -> f32 {
        if matches!(self, Self::Sheet) { mac_menu::SHEET_REACH } else { PAD }
    }

    /// How far around a `body` its glass reads what is behind, in points.
    fn margin(self, body: RectF, s: f32) -> f32 {
        if self == Self::Sheet { mac_menu::sheet_margin(body.width / s, body.height / s) } else { mac_menu::BACKDROP_MARGIN }
    }
}

/// How long a sheet slides, in seconds, and from how far above its place, in points: AppKit's own
/// (`NSSheetMoveHelper`).
const SLIDES_IN: f32 = 0.26;
const SLIDES_FROM: f32 = 32.0;

/// What it has around its glass: a question dims the page.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Veil {
    area: ScreenRect,
    argb: u32,
}

/// A layer over the page, for a panel at a time.
pub(super) struct GlassLayer {
    /// In the window itself: what has no glass, and the panels where there is none to be had.
    plain: TopLayer,
    pane: Rc<RefCell<Pane>>,
    animated: bool,
    /// How what it shows came, and so goes.
    manner: Manner,
    veil: Option<Veil>,
    mixed: Vec<u32>,
}

impl GlassLayer {
    /// One of `window`, seen through what the menus of `shared` are. `None` while the window has no
    /// compositor.
    pub(super) fn new(window: &mut MakoAppWindow, shared: &Rc<Shared>, rank: Rank) -> Option<Self> {
        let plain = window.top_layer()?;
        let number = Rc::new(Cell::new(0));
        let pane = Rc::new(RefCell::new(Pane {
            owner: window.hwnd(),
            wake: window.wake_handle(),
            rank,
            ctx: window.ensure_dcomp_ctx(),
            shared: Rc::clone(shared),
            theme: DockTheme::default(),
            scale: 1.0,
            body: RectF::default(),
            height: Height::default(),
            window: (0, 0),
            radius: 0.0,
            fade: Fade::default(),
            light: None,
            turned: false,
            drawn: None,
            before: None,
            number: Rc::clone(&number),
            failed: 0,
            tail: None,
            access: mac_menu::Access::default(),
            waited: false,
            late: None,
        }));
        PANES.with_borrow_mut(|panes| {
            panes.retain(|known| known.pane.strong_count() > 0);
            panes.push(Known { owner: window.hwnd(), rank, number, pane: Rc::downgrade(&pane) });
        });
        Some(Self { plain, pane, animated: true, manner: Manner::default(), veil: None, mixed: Vec::new() })
    }

    /// The layer in the window, for what goes under it there.
    pub(super) fn plain(&self) -> &TopLayer {
        &self.plain
    }

    /// The device it was drawn with is gone, and what was on it: from now on it is with `ctx`. It
    /// shows again what it is given next.
    pub(super) fn renew(&mut self, ctx: Option<Arc<DCompContext>>) {
        self.veil = None;
        let mut pane = self.pane.borrow_mut();
        pane.let_go();
        pane.ctx = ctx;
        // What failed did for want of a device.
        (pane.failed, pane.waited, pane.late) = (0, false, None);
    }

    /// Opening and closing move (off for reduced motion).
    pub(super) fn set_animated(&mut self, animated: bool) {
        self.animated = animated;
        self.plain.set_animated(animated);
    }

    /// What its glass is as: the menus' (`menus::theme`), at the window's scale.
    pub(super) fn dress(&mut self, theme: &DockTheme, scale: f32) {
        let mut pane = self.pane.borrow_mut();
        if pane.theme != *theme || pane.scale != scale {
            pane.theme = theme.clone();
            pane.scale = scale;
            pane.light = None;
            pane.go_on();
        }
    }

    /// Whether the text over it is to be light, once that is known: on glass set clear it is what is
    /// behind that says so.
    pub(super) fn light(&self) -> Option<bool> {
        self.pane.borrow().light
    }

    /// Whether that changed since it was asked last, or the glass that was late is there: what is on
    /// it is to be drawn again.
    pub(super) fn turned(&self) -> bool {
        let mut pane = self.pane.borrow_mut();
        let Pane { late, waited, .. } = &mut *pane;
        let came = has_news(late, waited);
        std::mem::take(&mut pane.turned) || came
    }

    /// Shows premultiplied-BGRA `pixels` (`width` × `height`) at `(x, y)` of the window, with no
    /// glass.
    pub(super) fn show(&mut self, x: i32, y: i32, width: u32, height: u32, pixels: &[u32]) -> windows::core::Result<()> {
        self.pane.borrow_mut().leave(self.animated);
        self.veil = None;
        self.manner = Manner::Popover;
        self.plain.set_grows(true);
        self.plain.show(x, y, width, height, pixels)
    }

    /// Shows what `pixels` has over `panel`, on the glass there. Nothing else of them is seen.
    pub(super) fn show_panel(
        &mut self,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        pixels: &[u32],
        panel: Option<PanelGlass>,
    ) -> windows::core::Result<()> {
        let Some(panel) = panel else {
            return self.show(x, y, width, height, pixels);
        };
        self.show_as(Manner::Popover, Place { x, y, width, height }, pixels, panel)
    }

    /// Shows what `pixels` has over `panel` as a balloon that hangs from the button `from`, or
    /// stands on it. The panel is [`mac_popover::TAIL`] away from that.
    pub(super) fn show_balloon(&mut self, hung: Hung, from: RectF, place: Place, pixels: &[u32], panel: PanelGlass) -> windows::core::Result<()> {
        let body = RectF::new(place.x as f32 + panel.x, place.y as f32 + panel.y, panel.width, panel.height);
        let tail = Tail::from(from, body, self.pane.borrow().scale);
        self.show_with(Manner::Balloon(hung), Some(tail), place, pixels, panel)
    }

    /// Shows a panel as [`show_panel`](Self::show_panel) does, coming and going in this `manner`.
    pub(super) fn show_as(&mut self, manner: Manner, place: Place, pixels: &[u32], panel: PanelGlass) -> windows::core::Result<()> {
        self.show_with(manner, None, place, pixels, panel)
    }

    fn show_with(&mut self, manner: Manner, tail: Option<Tail>, place: Place, pixels: &[u32], panel: PanelGlass) -> windows::core::Result<()> {
        self.manner = manner;
        self.pane.borrow_mut().tail = tail;
        let shown = self.pane.borrow_mut().show(place, pixels, panel, manner, self.animated);
        self.veil = None;
        if shown {
            self.plain.hide();
            return Ok(());
        }
        self.pane.borrow_mut().leave(false);
        self.mix(place, pixels, panel, 0);
        self.plain.set_grows(true);
        // Whole from the start here too: the system's blur half there lets the page through as well.
        self.plain.set_animated(false);
        let done = self.plain.show_panel(place.x, place.y, place.width, place.height, &self.mixed, Some(panel));
        self.plain.set_animated(self.animated);
        done
    }

    /// Shows a panel as [`show_panel`](Self::show_panel) does, with all of the rest under `veil`.
    pub(super) fn show_veiled(&mut self, area: ScreenRect, veil: u32, pixels: &[u32], panel: PanelGlass) -> windows::core::Result<()> {
        let (width, height) = (area.width.max(1) as u32, area.height.max(1) as u32);
        let place = Place { x: area.x, y: area.y, width, height };
        self.plain.set_grows(false);
        self.manner = Manner::Popover;
        self.pane.borrow_mut().tail = None;
        if self.pane.borrow_mut().show(place, pixels, panel, self.manner, self.animated) {
            let veil = Veil { area, argb: veil };
            if self.veil == Some(veil) {
                return Ok(());
            }
            self.mixed.clear();
            self.mixed.resize(width as usize * height as usize, mako_ui::color::straight_to_premul(veil.argb));
            self.plain.show(area.x, area.y, width, height, &self.mixed)?;
            self.veil = Some(veil);
            return Ok(());
        }
        self.pane.borrow_mut().leave(false);
        self.veil = None;
        self.mix(place, pixels, panel, veil);
        self.plain.set_animated(false);
        let done = self.plain.show_panel(area.x, area.y, width, height, &self.mixed, Some(panel));
        self.plain.set_animated(self.animated);
        done
    }

    /// `pixels` over a panel of their own, for the system's blur: what the glass would be.
    fn mix(&mut self, place: Place, pixels: &[u32], panel: PanelGlass, veil: u32) {
        let (w, h) = (place.width as usize, place.height as usize);
        let (dark, s) = {
            let pane = self.pane.borrow();
            (pane.theme.mode.is_dark(), pane.scale)
        };
        self.mixed.clear();
        self.mixed.resize(w * h, mako_ui::color::straight_to_premul(veil));
        let mut canvas = Canvas::new(&mut self.mixed, w, h);
        super::glass::panel_body(&mut canvas, RectF::new(panel.x, panel.y, panel.width, panel.height), panel.radius, dark, s);
        for (under, &over) in self.mixed.iter_mut().zip(pixels) {
            *under = laid_over(over, *under);
        }
    }

    /// Hides the layer: it goes as what it shows does, then shows nothing.
    pub(super) fn hide(&mut self) {
        self.veil = None;
        self.plain.set_animated(self.animated && !self.manner.is_the_fields());
        self.plain.hide();
        self.plain.set_animated(self.animated);
        self.pane.borrow_mut().leave(self.animated);
    }

    /// Hides the layer as a window is about to open from it, which takes this thread for as long as it
    /// is made: the compositor alone has what it shows go, and over that window. The shell leaves a
    /// panel that is over the apps out of the copy it puts under the window (`win_anim`). An older one
    /// does not, and it would stand still there: then it is gone at once.
    pub(super) fn send_off(&mut self) {
        if crate::win_anim::opening::copies_menus() {
            self.pane.borrow_mut().leave(false);
        } else {
            self.pane.borrow_mut().send_off(self.animated);
        }
        self.hide();
    }

    /// Hides the layer at once to the eye, as what turns from it comes over it.
    pub(super) fn give_way(&mut self) {
        self.veil = None;
        self.plain.give_way();
        self.pane.borrow_mut().leave(false);
    }
}

/// `palette` with the inks a menu has on its glass: greys made for a plain sheet are lost over what
/// shows through.
pub(super) fn inks(mut palette: ThemeTokens) -> ThemeTokens {
    let ink = if palette.dark { 0xFFFF_FFFF } else { 0xFF00_0000 };
    palette.primary = with_alpha(ink, mac_menu::LABEL_ALPHA);
    palette.secondary = with_alpha(ink, 0.62);
    palette.separator = with_alpha(ink, mac_menu::separator_alpha(palette.dark));
    // Blue where no accent of the user's is set: theirs is as they set it.
    if palette.blue == ThemeTokens::new(palette.dark).blue {
        palette.blue = 0xFF00_0000 | mac_menu::accent(palette.dark);
    }
    palette
}

/// Premultiplied `over` on premultiplied `under`.
fn laid_over(over: u32, under: u32) -> u32 {
    let keep = 255 - (over >> 24);
    if keep == 0 {
        return over;
    }
    [24u32, 16, 8, 0].iter().fold(0, |all, &shift| {
        let (a, b) = ((over >> shift) & 0xFF, (under >> shift) & 0xFF);
        all | ((a + (b * keep + 127) / 255).min(255) << shift)
    })
}

/// Where pixels go in the window.
#[derive(Clone, Copy, Debug)]
pub(super) struct Place {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) width: u32,
    pub(super) height: u32,
}

impl Place {
    /// All of `layer`, which is on whole pixels.
    pub(super) fn of(layer: RectF) -> Self {
        Self { x: layer.x as i32, y: layer.y as i32, width: layer.width as u32, height: layer.height as u32 }
    }
}

/// The spring Safari's card comes on, and how large it is as that starts.
const SPRING_MASS: f32 = 3.0;
const SPRING_STIFFNESS: f32 = 1500.0;
const COMES_FROM: f32 = 0.98;
/// When it is within a thousandth of its place, in seconds: it stops there, as Safari's does.
pub(super) const SPRING_RESTS: f32 = 0.413;

/// How much of the card there is `elapsed` seconds into its coming. Safari damps the spring (by 500)
/// beyond where it would swing, and takes any such for one that only just does not: it comes to rest
/// as soon as it can without going past its place.
pub(super) fn sprung(elapsed: f32) -> f32 {
    let wound = (SPRING_STIFFNESS / SPRING_MASS).sqrt() * elapsed.max(0.0);
    1.0 - (1.0 + wound) * (-wound).exp()
}

/// The first moment of `lasts` seconds from which on `there` holds.
fn first_at(lasts: f32, there: impl Fn(f32) -> bool) -> f32 {
    let (mut before, mut after) = (0.0, lasts);
    for _ in 0..12 {
        let half = (before + after) * 0.5;
        if there(half) { after = half } else { before = half }
    }
    before
}

/// How much of it there is, on its way in or out.
#[derive(Clone, Copy, Debug, Default)]
struct Fade {
    manner: Manner,
    comes: bool,
    /// How far into it, in seconds.
    at: f32,
    since: Option<Instant>,
}

impl Fade {
    fn shown(&self) -> f32 {
        match (self.manner, self.comes) {
            (_, comes) if !self.moves() => f32::from(u8::from(comes)),
            (Manner::Popover, false) => close_fade_alpha(self.at),
            (Manner::Menu, false) => {
                let gone = (self.at / mac_menu::CLOSE_FADE).clamp(0.0, 1.0);
                1.0 - gone * gone * (3.0 - 2.0 * gone)
            }
            (Manner::Card, true) => sprung(self.at),
            (Manner::Sheet, true) => (self.at / SLIDES_IN).clamp(0.0, 1.0),
            (Manner::Sheet, false) => 1.0 - (self.at / SLIDES_IN).clamp(0.0, 1.0),
            (Manner::Balloon(_) | Manner::Sprung, true) => mac_popover::OPENS.at(self.at),
            (Manner::Balloon(_) | Manner::Sprung, false) => 1.0 - mac_popover::CLOSES.at(self.at),
            (_, comes) => f32::from(u8::from(comes)),
        }
    }

    /// How much of it is seen: all of it as it comes, whatever else it does on its way. Glass half
    /// there lets what is behind it through as it is, unblurred.
    fn opacity(&self) -> f32 {
        if self.comes { 1.0 } else { self.shown().clamp(0.0, 1.0) }
    }

    /// Of what size it is, of its own.
    fn zoom(&self) -> f32 {
        match self.manner {
            Manner::Card if self.moves() => COMES_FROM + (1.0 - COMES_FROM) * self.shown(),
            Manner::Balloon(_) | Manner::Sprung if self.moves() => self.shown().max(0.0),
            _ => 1.0,
        }
    }

    /// How far from its place it is, down, in points.
    fn slide(&self) -> f32 {
        if self.manner == Manner::Sheet && self.moves() {
            let there = (self.shown() * std::f32::consts::FRAC_PI_2).sin();
            return -SLIDES_FROM * (1.0 - there * there);
        }
        0.0
    }

    /// How long all of it takes, in seconds.
    fn lasts(&self) -> f32 {
        match (self.manner, self.comes) {
            (Manner::Popover, false) => CLOSE_FADE_DURATION,
            (Manner::Menu, false) => mac_menu::CLOSE_FADE,
            (Manner::Card, true) => SPRING_RESTS,
            (Manner::Sheet, _) => SLIDES_IN,
            (Manner::Balloon(_) | Manner::Sprung, true) => mac_popover::OPENS.lasts,
            (Manner::Balloon(_) | Manner::Sprung, false) => mac_popover::CLOSES.lasts,
            _ => 0.0,
        }
    }

    /// How far into it there is so much of it.
    fn when(&self, shown: f32) -> f32 {
        match (self.manner, self.comes) {
            (Manner::Popover, false) => (1.0 - shown.cbrt()) * CLOSE_FADE_DURATION,
            (Manner::Menu, false) => (0.5 - ((2.0 * shown - 1.0).asin() / 3.0).sin()) * mac_menu::CLOSE_FADE,
            (Manner::Card, true) => first_at(SPRING_RESTS, |at| sprung(at) >= shown),
            (Manner::Sheet, true) => shown * SLIDES_IN,
            (Manner::Sheet, false) => (1.0 - shown) * SLIDES_IN,
            (Manner::Balloon(_) | Manner::Sprung, true) => first_at(mac_popover::OPENS.lasts, |at| mac_popover::OPENS.at(at) >= shown),
            (Manner::Balloon(_) | Manner::Sprung, false) => first_at(mac_popover::CLOSES.lasts, |at| 1.0 - mac_popover::CLOSES.at(at) <= shown),
            _ => 0.0,
        }
    }

    fn moves(&self) -> bool {
        self.since.is_some()
    }

    /// From now on it comes, or goes, in this `manner`, from as much of it as there is.
    fn turn(&mut self, comes: bool, manner: Manner, animated: bool, now: Instant) {
        if comes && manner.springs() && manner != self.manner {
            // One in the place of another comes out of a button of its own.
            *self = Self { manner, comes, at: 0.0, since: Some(now) };
        } else if comes != self.comes || (manner != self.manner && self.moves()) {
            let shown = self.shown().clamp(0.0, 1.0);
            (self.comes, self.manner) = (comes, manner);
            self.at = self.when(shown);
            self.since = Some(now);
        }
        self.manner = manner;
        if !animated || self.at >= self.lasts() {
            self.end();
        }
    }

    fn end(&mut self) {
        self.at = self.lasts();
        self.since = None;
    }

    fn step(&mut self, now: Instant) {
        let Some(since) = self.since.replace(now) else {
            self.since = None;
            return;
        };
        // What held the thread meanwhile is no part of it: it would come in one jump.
        self.at += now.duration_since(since).as_secs_f32().min(0.025);
        if self.at >= self.lasts() {
            self.end();
        }
    }
}

/// How long the field's glass takes from one height to the next, on Core Animation's own curve: what
/// Safari gives the window of its suggestions.
const RESIZES_IN: f32 = 0.25;

/// One change of [`Height`]: what it was, and how far into it, in seconds.
#[derive(Clone, Copy, Debug)]
struct Change {
    was: f32,
    to: f32,
    at: f32,
}

impl Change {
    /// How much of it is still to come.
    fn left(&self) -> f32 {
        1.0 - bezier(0.25, 0.1, 0.25, 1.0, self.at / RESIZES_IN)
    }
}

/// How tall a glass is. Each change is added to those still on their way, as Core Animation adds
/// them: with a letter typed before the last one's is over, it goes on from where it is and as fast
/// as it was, and never past a height it was to have.
#[derive(Clone, Debug, Default)]
struct Height {
    to: f32,
    changes: Vec<Change>,
    since: Option<Instant>,
}

impl Height {
    /// It is `to` from now on; on its way there where it `moves`.
    fn turn(&mut self, to: f32, moves: bool, now: Instant) {
        if !moves {
            self.changes.clear();
            self.since = None;
        } else if to != self.to {
            self.changes.push(Change { was: self.to, to, at: 0.0 });
            self.since.get_or_insert(now);
        }
        self.to = to;
    }

    fn now(&self) -> f32 {
        self.changes.iter().fold(self.to, |all, change| all + (change.was - change.to) * change.left())
    }

    /// The most it is until it rests.
    fn most(&self) -> f32 {
        self.changes.iter().fold(self.to, |most, change| most.max(change.was))
    }

    fn moves(&self) -> bool {
        !self.changes.is_empty()
    }

    fn step(&mut self, now: Instant) {
        let Some(since) = self.since else {
            return;
        };
        // As in `Fade::step`.
        let by = now.duration_since(since).as_secs_f32().min(0.025);
        self.changes.iter_mut().for_each(|change| change.at += by);
        self.changes.retain(|change| change.at < RESIZES_IN);
        self.since = self.moves().then_some(now);
    }
}

/// A piece of the Dock's glass over Sonari's window, with something drawn on it.
struct Pane {
    owner: HWND,
    wake: AppWakeHandle,
    rank: Rank,
    ctx: Option<Arc<DCompContext>>,
    shared: Rc<Shared>,
    theme: DockTheme,
    scale: f32,
    /// The glass, in the window it is over: as it is once at rest.
    body: RectF,
    height: Height,
    /// How large the window it is over was when that was told.
    window: (i32, i32),
    radius: f32,
    fade: Fade,
    light: Option<bool>,
    turned: bool,
    drawn: Option<Drawn>,
    /// The one before, smaller, on the screen until that is.
    before: Option<Drawn>,
    /// Its window, for what is told that window.
    number: Rc<Cell<isize>>,
    failed: u8,
    /// Of a balloon, in the window it is over.
    tail: Option<Tail>,
    /// What Windows asked of glass when it last came.
    access: mac_menu::Access,
    /// Whether the glass was waited for already, and did not come soon.
    waited: bool,
    /// The glass there is none of yet, for a panel that is up without it or is to come with it.
    late: Option<Arc<Late>>,
}

/// The window it is drawn in.
struct Drawn {
    // Lets go of the window before it goes.
    shader: Box<MenuShader>,
    pacer: DwmVsyncPacer,
    /// What is on the glass, as large as the window.
    ink: Vec<u32>,
    /// Where on it there is any.
    inked: ScreenRect,
    size: (i32, i32),
    /// Its corner, in the window it is over.
    at: (i32, i32),
    shown: bool,
    /// It comes once there is a picture of what is behind it, or then without.
    due: Option<Instant>,
    /// What changed on it and was not drawn meanwhile.
    owed: ScreenRect,
    /// Gone with the window it is over, which was minimized.
    away: bool,
    hwnd: OwnWindow,
}

struct OwnWindow(HWND);

impl Drop for OwnWindow {
    fn drop(&mut self) {
        // SAFETY: This thread's own window; one that went with its owner is only refused.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// Why there is no glass for a panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    /// The view of the desktop is still starting, or the display's driver is still making its own of
    /// the glass: seconds, the first time a new program runs.
    Late,
    NoCompositor,
    NoCapture,
    NoWindow,
    NoShader,
}

/// The longest a panel is held back for its glass: no longer, or it would seem that nothing came.
const GLASS_WITHIN: Duration = Duration::from_millis(250);

/// How long a panel waits for the picture of what is behind it there and then: a capture that is
/// ready (`CaptureSource::be_ready`) has it sooner. Any other goes on meanwhile (`Pane::come`).
const AT_HAND: Duration = Duration::from_millis(8);

/// How it goes with glass that is on its way, as told from the thread that waits for it.
#[derive(Debug, Default)]
struct Late {
    /// It is not there soon: a panel comes without it for now.
    slow: AtomicBool,
    there: AtomicBool,
}

impl Late {
    /// Waits for `started` and for the driver on a thread of its own, and has `tell` called when the
    /// panel is to be drawn.
    fn of(started: MenuCapture, tell: impl Fn() + Send + 'static) -> Arc<Self> {
        let late = Arc::new(Self::default());
        let told = Arc::clone(&late);
        let waits = std::thread::Builder::new().name("sonari-late-glass".into()).spawn(move || {
            let until = Instant::now() + GLASS_WITHIN;
            while started.get().is_none() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(2));
            }
            if started.get().is_none() || !is_ready_by(until) {
                told.slow.store(true, Ordering::Release);
                tell();
                started.wait();
                while !is_ready_by(Instant::now() + Duration::from_secs(10)) {}
            }
            told.there.store(true, Ordering::Release);
            tell();
        });
        if waits.is_err() {
            late.slow.store(true, Ordering::Release);
        }
        late
    }
}

/// Whether the glass that was `late` is there now, or is known not to come soon (`waited`), each told
/// once.
fn has_news(late: &mut Option<Arc<Late>>, waited: &mut bool) -> bool {
    if late.take_if(|late| late.there.load(Ordering::Acquire)).is_some() {
        return true;
    }
    let slow = late.as_ref().is_some_and(|late| late.slow.load(Ordering::Acquire));
    slow && !std::mem::replace(waited, true)
}

/// How large a window is made for a surface of `size`.
fn room_for(size: (i32, i32)) -> (i32, i32) {
    let up = |n: i32| (n.max(1) + STEP - 1) / STEP * STEP;
    (up(size.0), up(size.1))
}

/// How much a panel has to have around its corner, `body` with `pad` around it. The field's has room
/// for the tallest at once: its list is of another height with each letter, and a new window for it
/// is one more thing that would change under the eye.
fn needs_of(body: RectF, pad: i32, manner: Manner, scale: f32) -> (i32, i32) {
    let across = body.right().ceil() as i32 - body.x.floor() as i32;
    let mut down = body.bottom().ceil() as i32 - body.y.floor() as i32;
    if manner.is_the_fields() {
        down = down.max((start_card::MOST_H * scale).ceil() as i32);
    }
    (across + pad * 2, down + pad * 2)
}

/// The whole pixels `part` is on, of a surface of `size`.
fn pixels_of(part: RectF, size: (i32, i32)) -> ScreenRect {
    let (x0, y0) = (part.x.floor().max(0.0) as i32, part.y.floor().max(0.0) as i32);
    let (x1, y1) = ((part.right().ceil() as i32).min(size.0), (part.bottom().ceil() as i32).min(size.1));
    ScreenRect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
}

fn around(a: ScreenRect, b: ScreenRect) -> ScreenRect {
    if a.is_empty() || b.is_empty() {
        return if a.is_empty() { b } else { a };
    }
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    ScreenRect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}

impl Drawn {
    /// Takes what `pixels` have over `body` (both as `place` has them in the window), and says what
    /// of its own changed.
    fn take(&mut self, place: Place, pixels: &[u32], body: RectF) -> ScreenRect {
        let was = std::mem::take(&mut self.inked);
        let row = self.size.0 as usize;
        for y in was.y..was.bottom() {
            let from = y as usize * row;
            self.ink[from + was.x as usize..from + was.right() as usize].fill(0);
        }
        let on = RectF::new(body.x - self.at.0 as f32, body.y - self.at.1 as f32, body.width, body.height);
        let mut part = pixels_of(on, self.size);
        // From its own pixels to those given.
        let (dx, dy) = (self.at.0 - place.x, self.at.1 - place.y);
        let (x0, y0) = (part.x.max(-dx), part.y.max(-dy));
        let (x1, y1) = (part.right().min(place.width as i32 - dx), part.bottom().min(place.height as i32 - dy));
        part = ScreenRect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0));
        if !part.is_empty() {
            for y in part.y..part.bottom() {
                let (to, from) = (y as usize * row + part.x as usize, (y + dy) as usize * place.width as usize + (part.x + dx) as usize);
                let long = part.width as usize;
                self.ink[to..to + long].copy_from_slice(&pixels[from..from + long]);
            }
            self.inked = part;
        }
        around(was, part)
    }
}

impl Pane {
    /// Puts a panel up, or changes the one there. False when there is no glass for it.
    fn show(&mut self, place: Place, pixels: &[u32], panel: PanelGlass, manner: Manner, animated: bool) -> bool {
        if self.failed >= ATTEMPTS || pixels.len() < place.width as usize * place.height as usize {
            return false;
        }
        let now = Instant::now();
        let was = self.body;
        self.body = RectF::new(place.x as f32 + panel.x, place.y as f32 + panel.y, panel.width, panel.height);
        // From the card to the list, and from one list to the next. In a window that changes size it
        // stays with that.
        let window = std::mem::replace(&mut self.window, size_of_window(self.owner));
        let stays = window == self.window && (was.x, was.y, was.width) == (self.body.x, self.body.y, self.body.width);
        let up = self.fade.comes && self.drawn.as_ref().is_some_and(|drawn| drawn.shown);
        let same = manner.is_the_fields() && self.fade.manner.is_the_fields();
        self.height.turn(self.body.height, animated && up && same && stays, now);
        self.radius = panel.radius;
        let pad = (manner.reach() * self.scale).ceil() as i32;
        let at = (self.body.x.floor() as i32 - pad, self.body.y.floor() as i32 - pad);
        let needs = needs_of(self.body, pad, manner, self.scale);
        if self.drawn.as_ref().is_none_or(|d| d.size.0 < needs.0 || d.size.1 < needs.1) {
            let had = self.drawn.as_ref().map_or((0, 0), |d| d.size);
            let size = room_for((needs.0.max(had.0), needs.1.max(had.1)));
            let new = match self.make(at, size) {
                Ok(new) => new,
                Err(why) => {
                    let late = why == Why::Late;
                    if late {
                        self.tell_when_there();
                        // In a moment, and with its glass: the window is told, and has it shown again.
                        if !self.waited {
                            return true;
                        }
                    } else {
                        self.failed += 1;
                    }
                    crate::shell_diag(&format!("sonari panel: {why:?}: drawn over the system's blur"));
                    self.let_go();
                    return false;
                }
            };
            // What it had is there until the new one is.
            if let Some(old) = self.drawn.replace(new).filter(|old| old.shown) {
                self.before = Some(old);
            }
        }
        self.fade.turn(true, manner, animated, now);
        let Some(drawn) = &mut self.drawn else {
            return false;
        };
        drawn.at = at;
        // Its window may be larger by far: it was for the largest panel there was on it.
        let on_it = RectF::new(self.body.x - at.0 as f32, self.body.y - at.1 as f32, self.body.width, self.body.height);
        drawn.shader.show_in(pixels_of(on_it, drawn.size));
        self.follow();
        let Some(drawn) = &mut self.drawn else {
            return false;
        };
        let asks = !drawn.shown && drawn.due.is_none();
        if asks {
            // SAFETY: A timer of this thread's own window.
            let _ = unsafe { KillTimer(Some(drawn.hwnd.0), REST) };
            drawn.shader.set_seen(true);
            drawn.due = Some(now + FIRST_BACKDROP);
            self.access = mac_menu::Access::of_system();
        }
        let changed = drawn.take(place, pixels, self.body);
        if asks {
            drawn.shader.wait_for_backdrop(AT_HAND);
        }
        self.come(changed)
    }

    /// Draws it with what is on it anew where it is `changed`, and has it on the screen. The picture
    /// of what is behind it comes some frames after it is asked for, more of them the slower the
    /// display's card: the window goes on meanwhile, and the panel is seen once that is there. False
    /// when it could not be drawn.
    fn come(&mut self, changed: ScreenRect) -> bool {
        let Some(drawn) = &mut self.drawn else {
            return false;
        };
        let changed = around(std::mem::take(&mut drawn.owed), changed);
        if let Some(due) = drawn.due {
            if Instant::now() < due && !drawn.shader.has_backdrop() {
                drawn.owed = changed;
                drawn.pacer.set_active(true);
                return true;
            }
            if !drawn.shader.has_backdrop() {
                crate::shell_diag("sonari panel: shown before there was a picture of what is behind it");
            }
            drawn.due = None;
            // The time that took is no part of its coming.
            if let Some(since) = &mut self.fade.since {
                *since = Instant::now();
            }
        }
        if !self.frame(Some(changed)) {
            return false;
        }
        self.raise();
        self.before = None;
        self.failed = 0;
        true
    }

    /// Draws the next frame of what is on the screen, or on its way there.
    fn go_on(&mut self) {
        if self.drawn.as_ref().is_none_or(|drawn| drawn.due.is_none()) {
            self.frame(None);
        } else if !self.come(ScreenRect::default()) {
            // The window has it on the system's blur in its place.
            self.turned = true;
            self.wake.wake();
        }
    }

    /// A question asked as Sonari opens is up before the view of the desktop is: the window is told
    /// once it is there, or its glass would only come when the pointer next moved.
    fn tell_when_there(&mut self) {
        if self.late.is_some() {
            return;
        }
        let Some(started) = self.shared.menu_glass(self.ctx.as_deref()) else {
            return;
        };
        let wake = self.wake;
        self.late = Some(Late::of(started, move || wake.wake()));
    }

    /// It goes, from as much of it as there is.
    fn leave(&mut self, animated: bool) {
        if self.fade.comes {
            self.fade.turn(false, self.fade.manner, animated, Instant::now());
            self.frame(None);
        }
    }

    /// It goes as [`leave`](Self::leave) has it go, with no frame of this thread's, over whatever comes
    /// over the window it belongs to, once a menu's row would have blinked: until then the copy of the
    /// screen under the new window may still have it, and it has to be over that as it was. What is shown
    /// next has a window of its own. Where the compositor cannot, it is left as it was.
    fn send_off(&mut self, animated: bool) {
        let goes = Fade {
            comes: false,
            ..self.fade
        };
        if !animated || !self.fade.comes || goes.lasts() <= 0.0 {
            return;
        }
        let about = self.about();
        let Some(mut drawn) = self.drawn.take_if(|drawn| drawn.shown && !drawn.away) else {
            return;
        };
        let (surface, stays) = (drawn.shader.surface(), BLINK.as_secs_f32());
        let gone = if goes.manner.springs() {
            surface.shrink_out(
                stays,
                [about[0] - drawn.at.0 as f32, about[1] - drawn.at.1 as f32],
                mac_popover::CLOSES,
            )
        } else {
            surface.fade_out(stays, goes.lasts())
        };
        if gone.is_err() {
            self.drawn = Some(drawn);
            return;
        }
        drawn.pacer.set_active(false);
        drawn.shader.rest();
        let after = BLINK + Duration::from_secs_f32(goes.lasts());
        // SAFETY: This thread's own window, and a timer that its procedure ends.
        unsafe {
            let order = SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(drawn.hwnd.0, Some(HWND_TOPMOST), 0, 0, 0, 0, order);
            SetTimer(None, 0, after.as_millis() as u32 + 16, Some(is_gone));
        }
        GOING.with_borrow_mut(|going| going.push((Instant::now() + after, drawn)));
        self.let_go();
    }

    /// The point of the window it is over that it grows out of and goes into: where a balloon's tail
    /// points, and of any other the middle of its top.
    fn about(&self) -> [f32; 2] {
        self.tail
            .map_or([self.body.center_x(), self.body.y], |tail| tail.tip)
    }

    /// Its window and surfaces are given up.
    fn let_go(&mut self) {
        self.number.set(0);
        self.drawn = None;
        self.before = None;
        self.light = None;
        self.fade = Fade::default();
        self.height = Height::default();
    }

    fn make(&self, at: (i32, i32), size: (i32, i32)) -> Result<Drawn, Why> {
        let ctx = self.ctx.as_deref().ok_or(Why::NoCompositor)?;
        let started = self.shared.menu_glass(Some(ctx)).ok_or(Why::NoCapture)?;
        let capture = started.get().ok_or(Why::Late)?.clone().ok_or(Why::NoCapture)?;
        // Asked for before it is ready, the glass would hold the window until it is.
        if !is_ready_by(Instant::now()) {
            return Err(Why::Late);
        }
        let corner = on_screen(self.owner, at);
        let rect = ScreenRect::new(corner.0, corner.1, size.0, size.1);
        let hwnd = OwnWindow(make_window(self.owner, rect).ok_or(Why::NoWindow)?);
        crate::glass_popup::configure_capture_visible(hwnd.0);
        let shader = crate::glass_popup::try_create_dwm_shader(Some(ctx), hwnd.0, rect, Some(&capture), "sonari_panel").ok_or(Why::NoShader)?;
        self.number.set(hwnd.0.0 as isize);
        Ok(Drawn {
            shader,
            pacer: DwmVsyncPacer::new(hwnd.0, WM_APP_PANE_FRAME, 0, None),
            ink: vec![0; size.0 as usize * size.1 as usize],
            inked: ScreenRect::default(),
            size,
            at,
            shown: false,
            due: None,
            owed: ScreenRect::default(),
            away: false,
            hwnd,
        })
    }

    /// Goes where the window it is over went.
    fn follow(&mut self) {
        let Some(drawn) = &mut self.drawn else {
            return;
        };
        // SAFETY: Reads the state of this thread's own window.
        let away = unsafe { IsIconic(self.owner) }.as_bool();
        if away != drawn.away {
            // Windows hides it with its owner: it needs nothing of what is behind it meanwhile.
            drawn.away = away;
            if drawn.shown {
                drawn.shader.set_seen(!away);
            }
        }
        if away {
            return;
        }
        let (x, y) = on_screen(self.owner, drawn.at);
        drawn.shader.move_to(x, y);
        // SAFETY: This thread's own window, moved with neither the focus nor its order changed.
        let _ = unsafe {
            SetWindowPos(drawn.hwnd.0, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE)
        };
    }

    /// Has it on the screen: over the window it belongs to and the panes that go under it, and
    /// under all else that is over that window.
    fn raise(&mut self) {
        let Some(drawn) = self.drawn.as_mut().filter(|d| !d.shown) else {
            return;
        };
        drawn.shown = true;
        let mut under = self.owner;
        let after = loop {
            // SAFETY: Reads the order of the windows.
            let Ok(next) = (unsafe { GetWindow(under, GW_HWNDPREV) }) else {
                break HWND_TOP;
            };
            if next != drawn.hwnd.0 && rank_of(next, self.owner).is_none_or(|rank| rank > self.rank) {
                // SAFETY: Reads a window's style. After one that is always on top it would be too.
                let topmost = unsafe { GetWindowLongW(next, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0;
                break if topmost { HWND_TOP } else { next };
            }
            under = next;
        };
        // SAFETY: This thread's own window, shown without taking the focus.
        let _ = unsafe {
            SetWindowPos(
                drawn.hwnd.0,
                Some(after),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        };
    }

    /// Draws a frame, with what is on the glass anew where it is `changed`. False when it could not
    /// be drawn: there is nothing of it then.
    fn frame(&mut self, changed: Option<ScreenRect>) -> bool {
        let about = self.about();
        let Some(drawn) = &mut self.drawn else {
            return false;
        };
        if drawn.away && changed.is_none() {
            drawn.pacer.set_active(false);
            return true;
        }
        let was = (self.fade, self.height.clone());
        let now = Instant::now();
        self.fade.step(now);
        self.height.step(now);
        let shown = self.fade.opacity();
        if !self.fade.comes && !self.fade.moves() {
            self.put_away();
            return true;
        }
        // SAFETY: The live swap chain's own event.
        let ready = drawn.shader.waitable_handle().is_none_or(|turn| unsafe { WaitForSingleObject(turn, 0) } == WAIT_OBJECT_0);
        if !ready && changed.is_none() {
            // The last one is still on its way to the screen: the first ones take long, and what is
            // not seen of its coming is not to be missed.
            (self.fade, self.height) = was;
            drawn.pacer.set_active(true);
            return true;
        }
        let s = self.scale;
        let tall = |height: f32| RectF::new(self.body.x - drawn.at.0 as f32, self.body.y - drawn.at.1 as f32, self.body.width, height);
        let (body, most) = (tall(self.height.now()), tall(self.height.most()));
        let grown = |body: RectF, by: f32| RectF::new(body.x - by, body.y - by, body.width + by * 2.0, body.height + by * 2.0);
        let dark = self.theme.mode.is_dark();
        let manner = self.fade.manner;
        let pad = manner.reach();
        // The menus' glass, and where its program cannot be made the Dock's, at its size at once.
        let made = if manner == Manner::Sheet { mac_menu::Constants::sheet } else { mac_menu::Constants::new };
        let mut mac = made(&mac_menu::Frame {
            body: [body.center_x(), body.center_y(), body.width * 0.5, body.height * 0.5],
            scale: s,
            radius: self.radius,
            dark,
            shown: shown.clamp(0.0, 1.0),
            hover: [0.0; 4],
            hover_radius: 0.0,
            hover_amount: 0.0,
            parent: false,
            accent: [0.0; 3],
            access: self.access,
        })
        .held_back()
        .with_cast(self.rank.cast());
        // All of it as one picture: a balloon from its tail, the card from the middle of its top.
        let about = [about[0] - drawn.at.0 as f32, about[1] - drawn.at.1 as f32];
        if let Some(tail) = self.tail {
            mac = mac.with_tail(Tail { tip: about, ..tail });
        }
        if self.fade.moves() {
            mac = if manner == Manner::Sheet { mac.slid(self.fade.slide() * s) } else { mac.grown(about, self.fade.zoom()) };
        }
        let as_menus = drawn.shader.mac_menu(mac);
        let text = if as_menus {
            GlassText::of_theme(&self.theme)
        } else {
            drawn.shader.no_mac_menu();
            drawn.shader.text_over([body.center_x(), body.center_y(), body.width * 0.5, body.height * 0.5], &self.theme)
        };
        let material = material(body, self.radius, shown, s, &self.theme, text).with_cast(self.rank.cast());
        let (far, reads) = if as_menus {
            (((manner.margin(body, s) - pad) * s).ceil() as i32, pad * s)
        } else {
            (0, material.reads_around(s))
        };
        drawn.shader.look_around(far);
        drawn.shader.draw_only_on(pixels_of(grown(body, (pad * s).ceil()), drawn.size));
        let mut near = pixels_of(grown(most, reads), drawn.size);
        if far > 0 {
            near = ScreenRect::new(near.x - far, near.y - far, near.width + far * 2, near.height + far * 2);
        }
        drawn.shader.watch_only(near);
        let ink = changed.filter(|part| !part.is_empty()).map(|part| (&drawn.ink[..], Some(part)));
        let Ok(done) = drawn.shader.present_region(ink, material, false) else {
            crate::shell_diag("sonari panel: not presented");
            self.failed += 1;
            self.let_go();
            return false;
        };
        drawn.pacer.set_active(self.fade.moves() || self.height.moves() || text.moving || !done);
        if self.light != Some(text.light) {
            let told = self.light.replace(text.light);
            if told.unwrap_or(self.theme.mode.is_dark()) != text.light {
                self.turned = true;
                self.wake.wake();
            }
        }
        true
    }

    /// It is gone: nothing of it is seen or drawn until the next time.
    fn put_away(&mut self) {
        let Some(drawn) = &mut self.drawn else {
            return;
        };
        drawn.pacer.set_active(false);
        self.light = None;
        self.before = None;
        let came = drawn.due.take().is_none();
        if std::mem::take(&mut drawn.shown) || !came {
            // It would come up the next time with the last it showed.
            let _ = drawn.shader.present_nothing();
            // SAFETY: This thread's own window, and a timer of it.
            unsafe {
                let _ = ShowWindow(drawn.hwnd.0, SW_HIDE);
                SetTimer(Some(drawn.hwnd.0), REST, RESTS_AFTER_MS, None);
            }
            drawn.shader.set_seen(false);
        }
    }

    /// What its window is told.
    fn told(&mut self, msg: u32) {
        match msg {
            WM_APP_PANE_FRAME => {
                if let Some(drawn) = &self.drawn {
                    drawn.pacer.clear_pending();
                }
                self.go_on();
            }
            WM_APP_LIVE_FRAME if self.fade.comes => {
                self.go_on();
            }
            WM_TIMER if self.drawn.as_ref().is_some_and(|d| !d.shown && d.due.is_none()) => self.let_go(),
            _ => {}
        }
    }
}

/// The glass of a menu, as `body`, so much of it `shown`.
fn material(body: RectF, radius: f32, shown: f32, s: f32, theme: &DockTheme, text: GlassText) -> MenuMaterial {
    let shape = GlassShape::rounded(
        Vec2::new(body.center_x(), body.center_y()),
        Vec2::new(body.width * 0.5, body.height * 0.5),
        radius,
        4.0,
    );
    MenuMaterial::new(
        shape,
        [0.0; 4],
        [shown.clamp(0.001, 1.0), 1.0, 0.0, 0.0],
        [0.0; 4],
        [0.0; 4],
        [0.0; 2],
        s,
        theme,
        &MenuPalette::for_dock_theme(theme),
    )
    .with_text(text, theme)
}

/// `at` in the window `owner`, on the screen.
fn on_screen(owner: HWND, at: (i32, i32)) -> (i32, i32) {
    let mut point = POINT { x: at.0, y: at.1 };
    // SAFETY: Turns a point of this thread's own window into one of the screen.
    let _ = unsafe { ClientToScreen(owner, &mut point) };
    (point.x, point.y)
}

/// How large `owner` is inside.
fn size_of_window(owner: HWND) -> (i32, i32) {
    let mut inside = RECT::default();
    // SAFETY: Reads the size of this thread's own window.
    let _ = unsafe { GetClientRect(owner, &mut inside) };
    (inside.right, inside.bottom)
}

struct Known {
    owner: HWND,
    rank: Rank,
    number: Rc<Cell<isize>>,
    pane: Weak<RefCell<Pane>>,
}

thread_local! {
    /// The panes of this thread's windows.
    static PANES: RefCell<Vec<Known>> = const { RefCell::new(Vec::new()) };
    /// What is done with and still on the screen as the compositor has it go, and until when.
    static GOING: RefCell<Vec<(Instant, Drawn)>> = const { RefCell::new(Vec::new()) };
    /// Where each of this thread's windows was last, and whether the capture was told the user
    /// holds it.
    static PLACES: RefCell<Vec<(isize, ScreenRect, bool)>> = const { RefCell::new(Vec::new()) };
}

/// What the capture is to be told of `window` at `msg`, `place` being where it is now: what moves
/// in this process is told by nobody else (`window_moves`), and behind a panel is Sonari's own
/// window. `places` is what was known of each.
fn news_of(
    places: &mut Vec<(isize, ScreenRect, bool)>,
    window: HWND,
    msg: u32,
    place: impl FnOnce() -> ScreenRect,
) -> Option<WindowMove> {
    let raw = window.0 as isize;
    if msg == WM_DESTROY {
        places.retain(|(known, ..)| *known != raw);
        return None;
    }
    let at = places.iter().position(|(known, ..)| *known == raw).unwrap_or_else(|| {
        places.push((raw, ScreenRect::default(), false));
        places.len() - 1
    });
    let (_, was, held) = &mut places[at];
    match msg {
        WM_ENTERSIZEMOVE => {
            *held = true;
            Some(WindowMove::DragStarted(window))
        }
        WM_EXITSIZEMOVE if std::mem::take(held) => Some(WindowMove::DragEnded(window)),
        WM_WINDOWPOSCHANGED => {
            let now = place();
            (std::mem::replace(was, now) != now).then_some(WindowMove::Moved(window))
        }
        _ => None,
    }
}

/// Tells the capture what `window` did, while there is glass on the screen for it: what is hidden
/// looks where all is when it comes back.
fn tell_capture(window: HWND, msg: u32) {
    let place = || {
        let mut r = RECT::default();
        // SAFETY: Reads where this thread's own window is.
        let _ = unsafe { GetWindowRect(window, &mut r) };
        ScreenRect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
    };
    let news = PLACES.try_with(|places| news_of(&mut *places.try_borrow_mut().ok()?, window, msg, place)).ok().flatten();
    let Some(news) = news else {
        return;
    };
    let seen: Vec<Rc<RefCell<Pane>>> = PANES
        .try_with(|panes| panes.try_borrow().map_or_else(|_| Vec::new(), |panes| panes.iter().filter_map(|p| p.pane.upgrade()).collect()))
        .unwrap_or_default();
    // One capture for them all.
    let ends = matches!(news, WindowMove::DragEnded(_));
    for pane in seen {
        if let Ok(pane) = pane.try_borrow()
            && let Some(drawn) = pane.drawn.as_ref().filter(|drawn| drawn.shown || ends)
        {
            drawn.shader.hear(news);
            return;
        }
    }
}

/// The rank of the pane `hwnd` is the window of, when it is one over `owner`.
fn rank_of(hwnd: HWND, owner: HWND) -> Option<Rank> {
    PANES.with_borrow(|panes| panes.iter().find(|p| p.owner == owner && p.number.get() == hwnd.0 as isize).map(|p| p.rank))
}

/// Called with every message of a Mako window, before it does anything: the panes over it stay where
/// they are on it. It borrows nothing of that window's.
pub(crate) fn observe(owner: HWND, msg: u32) {
    if !matches!(msg, WM_WINDOWPOSCHANGED | WM_DESTROY | WM_ENTERSIZEMOVE | WM_EXITSIZEMOVE) {
        return;
    }
    tell_capture(owner, msg);
    if !matches!(msg, WM_WINDOWPOSCHANGED | WM_DESTROY) {
        return;
    }
    let over: Vec<Rc<RefCell<Pane>>> = PANES
        .try_with(|panes| {
            let Ok(panes) = panes.try_borrow() else {
                return Vec::new();
            };
            panes.iter().filter(|p| p.owner == owner).filter_map(|p| p.pane.upgrade()).collect()
        })
        .unwrap_or_default();
    for pane in over {
        // One that is being put in its place needs no telling.
        if let Ok(mut pane) = pane.try_borrow_mut() {
            if msg == WM_DESTROY { pane.let_go() } else { pane.follow() }
        }
    }
}

/// Takes off what the compositor is done with.
unsafe extern "system" fn is_gone(_: HWND, _: u32, timer: usize, _: u32) {
    // SAFETY: This thread's timer, which has done its work.
    let _ = unsafe { KillTimer(None, timer) };
    let now = Instant::now();
    // Taken out before any goes: a window's end may bring this thread here again.
    let over: Vec<_> =
        GOING.with_borrow_mut(|going| going.extract_if(.., |(until, _)| *until <= now).collect());
    drop(over);
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            // SAFETY: This thread's own window, which draws through DirectComposition.
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            return LRESULT(0);
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_APP_LIVE_FRAME | WM_APP_PANE_FRAME | WM_TIMER => {
            let pane = PANES.with_borrow(|panes| {
                panes.iter().find(|p| p.number.get() == hwnd.0 as isize).and_then(|p| p.pane.upgrade())
            });
            if let Some(pane) = pane
                && let Ok(mut pane) = pane.try_borrow_mut()
            {
                pane.told(msg);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: Default processing of this thread's own window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn make_window(owner: HWND, r: ScreenRect) -> Option<HWND> {
    static CLASS_THERE: OnceLock<()> = OnceLock::new();
    // SAFETY: The class is registered once, and its windows belong to the thread that makes them.
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        CLASS_THERE.get_or_init(|| {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: module.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: w!("MakoSonariPanel"),
                ..Default::default()
            };
            RegisterClassExW(&class);
        });
        // Only with both of layered and transparent does the pointer go on to the window below it.
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW,
            w!("MakoSonariPanel"),
            w!("Sonari Panel"),
            WS_POPUP,
            r.x,
            r.y,
            r.width,
            r.height,
            Some(owner),
            None,
            Some(module.into()),
            None,
        )
        .ok()?;
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
        Some(hwnd)
    }
}

/// A page to look at glass over: lines of words, and a picture from side to side.
#[cfg(test)]
fn page((w, h): (usize, usize), dark: bool, s: f32) -> Vec<u32> {
    let (ground, ink) = if dark { (super::material::GROUND, 0xFF_B8B8BE) } else { (0xFF_FFFFFF, 0xFF_3A3A3E) };
    (0..w * h)
        .map(|n| {
            let (x, y) = ((n % w) as f32 / s, (n / w) as f32 / s);
            if (90.0..170.0).contains(&y) {
                let t = x / (w as f32 / s);
                let (r, g, b) = (230.0 - 200.0 * t, 90.0 + 90.0 * t, 60.0 + 180.0 * t);
                return 0xFF00_0000 | (r as u32) << 16 | (g as u32) << 8 | b as u32;
            }
            let word = (x * 0.13 + (y / 20.0).floor() * 2.7).sin() > -0.55 && (x * 0.9).sin() > -0.5;
            if y % 20.0 > 7.0 && y % 20.0 < 15.0 && word { ink } else { ground }
        })
        .collect()
}

/// `pixels` of a layer at `at`, in a picture of `size`.
#[cfg(test)]
pub(super) fn set_in(pixels: &[u32], at: RectF, (w, h): (usize, usize)) -> Vec<u32> {
    let mut out = vec![0; w * h];
    let wide = at.width as usize;
    for (n, &p) in pixels.iter().enumerate() {
        let (x, y) = (at.x as i32 + (n % wide) as i32, at.y as i32 + (n / wide) as i32);
        if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
            out[y as usize * w + x as usize] = p;
        }
    }
    out
}

/// What a panel looks like over `behind`, on the true glass: the RGB of a picture.
#[cfg(test)]
pub(super) fn picture_over(behind: &[u32], pixels: &[u32], (w, h): (usize, usize), panel: PanelGlass, dark: bool, s: f32) -> Vec<u8> {
    use crate::glass_menu::gpu::tests::HeadlessMenuGpu;
    let theme = super::menus::theme(shell_core::Appearance::default(), dark);
    let text = GlassText { busy: 0.8, ..GlassText::of_theme(&theme) };
    let body = RectF::new(panel.x, panel.y, panel.width, panel.height);
    let glass = material(body, panel.radius, 1.0, s, &theme, text);
    let gpu = HeadlessMenuGpu::new().expect("a D3D11 device");
    let out = gpu.render((w as u32, h as u32), behind, pixels, glass).expect("a picture");
    out.iter().zip(behind).flat_map(|(&over, &under)| {
        let p = laid_over(over, under);
        [(p >> 16) as u8, (p >> 8) as u8, p as u8]
    }).collect()
}

/// The same over a page.
#[cfg(test)]
pub(super) fn picture(pixels: &[u32], size: (usize, usize), panel: PanelGlass, dark: bool, s: f32) -> Vec<u8> {
    picture_over(&page(size, dark, s), pixels, size, panel, dark, s)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn its_greys_are_the_menus_not_a_sheets() {
        for dark in [false, true] {
            let plain = ThemeTokens::new(dark);
            let on = inks(plain);
            assert_eq!((on.primary >> 24, on.secondary >> 24), (216, 158), "a menu's titles, and what is said of them");
            assert_eq!(on.primary & 0xFF_FFFF, if dark { 0xFF_FFFF } else { 0 }, "as what is written on that glass is told by");
            assert_eq!((on.secondary & 0xFF_FFFF, on.separator & 0xFF_FFFF), (on.primary & 0xFF_FFFF, on.primary & 0xFF_FFFF));
            assert_eq!((on.blue & 0xFF_FFFF, on.destructive), (mac_menu::accent(dark) & 0xFF_FFFF, plain.destructive), "a menu's blue; the rest stays");
            let theirs = ThemeTokens { blue: 0xFF_E04090, ..plain };
            assert_eq!(inks(theirs).blue, 0xFF_E04090, "an accent of the user's is theirs");
        }
    }

    #[test]
    fn the_capture_is_told_of_sonaris_own_window_only_as_it_moves() {
        let (window, mut places) = (HWND(7 as *mut _), Vec::new());
        let here = ScreenRect::new(288, 109, 1296, 816);
        let all = ScreenRect::new(0, 0, 1920, 1040);
        let mut told = |msg, at: ScreenRect| news_of(&mut places, window, msg, || at);
        assert_eq!(told(WM_WINDOWPOSCHANGED, here), Some(WindowMove::Moved(window)));
        assert_eq!(told(WM_WINDOWPOSCHANGED, here), None, "it came forward, no more");
        assert_eq!(told(WM_WINDOWPOSCHANGED, all), Some(WindowMove::Moved(window)), "maximized");
        assert_eq!(told(WM_EXITSIZEMOVE, all), None, "nobody had hold of it");
        assert_eq!(told(WM_ENTERSIZEMOVE, all), Some(WindowMove::DragStarted(window)));
        assert_eq!(told(WM_EXITSIZEMOVE, all), Some(WindowMove::DragEnded(window)));
        assert_eq!(told(WM_DESTROY, all), None);
        assert!(places.is_empty(), "one that is gone is forgotten");
    }

    #[test]
    fn glass_that_is_late_is_told_of_once_and_again_when_it_is_there() {
        let news = Arc::new(Late::default());
        let (mut late, mut waited) = (Some(Arc::clone(&news)), false);
        assert!(!has_news(&mut late, &mut waited) && late.is_some(), "it is still starting");
        news.slow.store(true, Ordering::Release);
        assert!(has_news(&mut late, &mut waited) && waited, "the panel comes without it");
        assert!(!has_news(&mut late, &mut waited) && late.is_some());
        news.there.store(true, Ordering::Release);
        assert!(has_news(&mut late, &mut waited) && late.is_none(), "and has it now");
        assert!(!has_news(&mut late, &mut waited));
    }

    #[test]
    fn a_view_that_does_not_start_holds_nobody() {
        let started = MenuCapture::default();
        let (tell, told) = std::sync::mpsc::channel();
        let asked = Instant::now();
        let late = Late::of(Arc::clone(&started), move || { let _ = tell.send(()); });
        assert!(asked.elapsed() < GLASS_WITHIN, "it is waited for elsewhere");
        told.recv_timeout(Duration::from_secs(5)).expect("told that it is slow");
        assert!(late.slow.load(Ordering::Acquire) && !late.there.load(Ordering::Acquire));
        // There may be none in the end: that is known then too, and the driver's own is ready.
        assert!(started.set(None).is_ok());
        told.recv_timeout(Duration::from_secs(60)).expect("told that it is there");
        assert!(late.there.load(Ordering::Acquire));
    }

    /// Glass half there lets the page through as it is, and the blur seems to come late.
    #[test]
    fn nothing_comes_half_there() {
        let start = Instant::now();
        for manner in [Manner::Popover, Manner::Menu, Manner::Card, Manner::AtOnce, Manner::Balloon(Hung::Privacy), Manner::Sprung] {
            let mut fade = Fade::default();
            fade.turn(true, manner, true, start);
            let mut now = start;
            loop {
                assert_eq!(fade.opacity(), 1.0, "{manner:?} after {:?}", now - start);
                if !fade.moves() {
                    break;
                }
                now += Duration::from_millis(8);
                fade.step(now);
            }
        }
    }

    /// Told by AppKit's own numbers.
    #[test]
    fn a_balloon_grows_out_of_its_button_and_goes_back_into_it() {
        let start = Instant::now();
        let mut now = start;
        let play = |fade: &mut Fade, now: &mut Instant| {
            let mut seen = Vec::new();
            while fade.moves() {
                *now += Duration::from_millis(8);
                fade.step(*now);
                seen.push((fade.zoom(), fade.opacity()));
                assert!(seen.len() < 80, "it settles: nothing to draw at rest");
            }
            seen
        };
        let mut fade = Fade::default();
        fade.turn(true, Manner::Balloon(Hung::Privacy), true, now);
        assert_eq!((fade.zoom(), fade.opacity()), (0.0, 1.0));
        let came = play(&mut fade, &mut now);
        assert_eq!(came.len(), 62, "0.494 s");
        let most = came.iter().map(|(zoom, _)| *zoom).fold(0.0, f32::max);
        assert!((1.01..1.02).contains(&most), "a little past its size: {most}");
        assert_eq!((fade.zoom(), fade.opacity()), (1.0, 1.0));
        // Drawn again as it is up, it stays.
        fade.turn(true, Manner::Balloon(Hung::Privacy), true, now);
        assert!(!fade.moves());
        // Another button's comes out of that one.
        fade.turn(true, Manner::Balloon(Hung::Downloads), true, now);
        assert_eq!((fade.zoom(), fade.moves()), (0.0, true));
        play(&mut fade, &mut now);
        fade.turn(false, Manner::Balloon(Hung::Downloads), true, now);
        assert_eq!((fade.zoom(), fade.opacity()), (1.0, 1.0));
        for _ in 0..10 {
            now += Duration::from_millis(8);
            fade.step(now);
        }
        let (zoom, opacity) = (fade.zoom(), fade.opacity());
        assert!(zoom > 0.2 && zoom < 0.8 && opacity == zoom, "{zoom}, {opacity}");
        // Asked for again on its way, it turns back from there.
        fade.turn(true, Manner::Balloon(Hung::Downloads), true, now);
        assert!((fade.zoom() - zoom).abs() < 0.01 && fade.opacity() == 1.0);
        play(&mut fade, &mut now);
        fade.turn(false, Manner::Balloon(Hung::Downloads), true, now);
        let went = play(&mut fade, &mut now);
        assert_eq!(went.len(), 65, "0.516 s");
        assert_eq!(fade.shown(), 0.0);
        // Reduced motion: it is there, and gone.
        fade.turn(true, Manner::Balloon(Hung::Site), false, now);
        assert_eq!((fade.zoom(), fade.shown(), fade.moves()), (1.0, 1.0, false));
        fade.turn(false, Manner::Balloon(Hung::Site), false, now);
        assert_eq!((fade.shown(), fade.moves()), (0.0, false));
    }

    #[test]
    fn it_goes_by_fading_and_comes_back_whole() {
        let start = Instant::now();
        let mut fade = Fade::default();
        assert_eq!((fade.shown(), fade.moves()), (0.0, false));
        fade.turn(true, Manner::Popover, true, start);
        assert_eq!((fade.shown(), fade.moves()), (1.0, false), "nothing to draw at rest");
        fade.turn(false, Manner::Popover, true, start);
        let mut now = start;
        for _ in 0..4 {
            now += Duration::from_millis(8);
            fade.step(now);
        }
        let going = fade.shown();
        assert!(going > 0.0 && going < 1.0 && fade.opacity() == going, "{going}");
        fade.turn(true, Manner::Popover, true, now);
        assert_eq!((fade.shown(), fade.moves()), (1.0, false), "asked for again on its way out");
        fade.turn(false, Manner::Popover, false, now);
        assert_eq!((fade.shown(), fade.moves()), (0.0, false), "reduced motion: it is simply gone");
    }

    /// Told by Safari 27's own numbers, and seen in a film of it.
    #[test]
    fn the_card_comes_on_safaris_spring() {
        let start = Instant::now();
        let mut fade = Fade::default();
        fade.turn(true, Manner::Card, true, start);
        assert!(fade.shown() < 0.001 && (fade.zoom() - 0.98).abs() < 0.0001 && fade.moves());
        let mut now = start;
        let (mut most, mut seen) = (0.0, Vec::new());
        while fade.moves() {
            now += Duration::from_millis(10);
            fade.step(now);
            assert!(fade.shown() >= most && fade.shown() <= 1.0, "it goes past nothing");
            most = fade.shown();
            seen.push((fade.shown(), fade.zoom()));
            assert!(seen.len() < 60, "it settles: nothing to draw at rest");
        }
        assert_eq!(seen.len(), 42, "0.413 s");
        for (ms, shown) in [(50, 0.308), (100, 0.654), (150, 0.848), (200, 0.937), (300, 0.991)] {
            let (is, zoom) = seen[ms / 10 - 1];
            assert!((is - shown).abs() < 0.002, "{is} of it after {ms} ms");
            assert!((zoom - (0.98 + 0.02 * is)).abs() < 0.0001, "it grows as it is seen");
        }
        assert_eq!((fade.shown(), fade.zoom()), (1.0, 1.0));
    }

    #[test]
    fn the_card_and_the_suggestions_are_gone_at_once() {
        let start = Instant::now();
        let mut fade = Fade::default();
        fade.turn(true, Manner::Card, true, start);
        fade.step(start + Duration::from_millis(20));
        let some = fade.shown();
        fade.turn(true, Manner::Card, true, start);
        assert!(fade.moves() && fade.shown() == some, "drawn again, it goes on");
        fade.turn(true, Manner::AtOnce, true, start);
        assert_eq!((fade.shown(), fade.zoom(), fade.moves()), (1.0, 1.0, false), "one typed as it came");
        fade.turn(false, Manner::AtOnce, true, start);
        assert_eq!((fade.shown(), fade.moves()), (0.0, false));
        fade.turn(true, Manner::Card, true, start);
        fade.turn(false, Manner::Card, true, start);
        assert_eq!((fade.shown(), fade.moves()), (0.0, false));
        fade.turn(true, Manner::Card, false, start);
        assert_eq!((fade.shown(), fade.zoom(), fade.moves()), (1.0, 1.0, false), "reduced motion");
    }

    #[test]
    fn what_a_popover_becomes_takes_nothing_away() {
        let start = Instant::now();
        let mut fade = Fade::default();
        fade.turn(true, Manner::Popover, true, start);
        fade.turn(false, Manner::Popover, true, start);
        let mut now = start;
        for _ in 0..4 {
            now += Duration::from_millis(8);
            fade.step(now);
        }
        let going = fade.shown();
        fade.turn(true, Manner::Card, true, now);
        assert!(fade.moves() && (fade.shown() - going).abs() < 0.01, "from as much as there was of the other");
        while fade.moves() {
            now += Duration::from_millis(8);
            fade.step(now);
        }
        fade.turn(true, Manner::Popover, true, now);
        assert_eq!((fade.shown(), fade.moves()), (1.0, false), "a popover in its place is up already");
        fade.turn(false, Manner::Popover, true, now);
        assert!(fade.moves() && fade.shown() > 0.99, "and goes as one");
    }

    /// A folder of favorites, or AutoFill's list, is a menu.
    /// AppKit's: 0.26 s, from 32 points above, slow at both ends. A Mac's fades in; ours is whole.
    #[test]
    fn a_sheet_slides_down_whole_and_goes_up_as_it_fades() {
        let mut now = Instant::now();
        let mut fade = Fade::default();
        fade.turn(true, Manner::Sheet, true, now);
        assert_eq!((fade.opacity(), fade.slide()), (1.0, -32.0), "whole on its first frame");
        let mut seen = vec![fade.slide()];
        while fade.moves() {
            now += Duration::from_millis(10);
            fade.step(now);
            seen.push(fade.slide());
            assert_eq!((fade.opacity(), fade.zoom()), (1.0, 1.0));
        }
        assert!((27..=28).contains(&seen.len()), "{seen:?}");
        assert!(seen.windows(2).all(|two| two[1] >= two[0]) && seen.last() == Some(&0.0), "{seen:?}");
        assert!((seen[13] + 16.0).abs() < 0.1, "half way at half time: {seen:?}");
        // Let go half way out, it comes back from where it is.
        fade.turn(false, Manner::Sheet, true, now);
        for _ in 0..13 {
            now += Duration::from_millis(10);
            fade.step(now);
        }
        let (at, seen) = (fade.slide(), fade.opacity());
        assert!((at + 16.0).abs() < 0.1 && (seen - 0.5).abs() < 0.01, "{at} {seen}");
        fade.turn(true, Manner::Sheet, true, now);
        assert!((fade.slide() - at).abs() < 0.1 && fade.opacity() == 1.0);
        // With no motion it is there, and gone, at once.
        let mut still = Fade::default();
        still.turn(true, Manner::Sheet, false, now);
        assert_eq!((still.opacity(), still.slide(), still.moves()), (1.0, 0.0, false));
        still.turn(false, Manner::Sheet, false, now);
        assert_eq!((still.opacity(), still.slide(), still.moves()), (0.0, 0.0, false));
    }

    #[test]
    fn a_sheet_has_room_for_its_shadow_where_it_comes_from() {
        let body = RectF::new(0.0, 0.0, 1254.0, 500.0);
        assert!(Manner::Sheet.reach() >= SLIDES_FROM + 1.7 * mac_menu::SHEET_SHADOW_RADIUS);
        assert!(Manner::Sheet.margin(body, 1.0) > Manner::Sheet.reach());
        assert_eq!(Manner::Sheet.margin(RectF { width: 2508.0, height: 1000.0, ..body }, 2.0), Manner::Sheet.margin(body, 1.0));
        assert_eq!((Manner::Popover.reach(), Manner::Popover.margin(body, 1.0)), (PAD, mac_menu::BACKDROP_MARGIN));
    }

    #[test]
    fn a_menu_is_there_at_once_and_fades_out() {
        let start = Instant::now();
        let mut fade = Fade::default();
        fade.turn(true, Manner::Menu, true, start);
        assert_eq!((fade.shown(), fade.moves()), (1.0, false));
        fade.turn(false, Manner::Menu, true, start);
        let (mut now, mut before) = (start, 1.0);
        while fade.moves() {
            now += Duration::from_millis(8);
            fade.step(now);
            assert!(fade.shown() <= before);
            before = fade.shown();
        }
        assert!((now - start).as_secs_f32() < mac_menu::CLOSE_FADE + 0.01);
        assert_eq!(fade.shown(), 0.0);
    }

    #[test]
    fn a_thread_that_was_held_does_not_bring_it_in_one_jump() {
        let start = Instant::now();
        let mut fade = Fade::default();
        fade.turn(true, Manner::Card, true, start);
        fade.step(start + Duration::from_secs(1));
        assert!(fade.moves() && fade.shown() < 0.15, "{}", fade.shown());
    }

    fn heights(height: &mut Height, now: &mut Instant, until: f32) -> Vec<f32> {
        let mut seen = Vec::new();
        for _ in 0..(until / 0.008).round() as usize {
            *now += Duration::from_millis(8);
            height.step(*now);
            seen.push(height.now());
        }
        seen
    }

    /// It jumped twice with each letter (2026-12-31).
    #[test]
    fn the_list_goes_from_one_height_to_the_next_as_safaris_window() {
        let mut now = Instant::now();
        let mut height = Height::default();
        height.turn(441.0, false, now);
        assert_eq!((height.now(), height.moves()), (441.0, false), "the first time it is there at once");
        height.turn(121.0, true, now);
        assert_eq!((height.now(), height.most()), (441.0, 441.0), "nothing jumps, and all it passes is looked through");
        let seen = heights(&mut height, &mut now, 0.264);
        assert!(seen.windows(2).all(|two| two[1] <= two[0] && two[0] - two[1] < 40.0), "{seen:?}");
        // Core Animation's curve is 0.80 of the way there at half the time.
        assert!((seen[15] - 121.0 - 320.0 * 0.186).abs() < 8.0, "{}", seen[15]);
        assert_eq!((height.now(), height.most(), height.moves()), (121.0, 121.0, false), "it settles: nothing to draw at rest");
        height.turn(121.0, true, now);
        assert!(!height.moves(), "drawn again as tall, it rests");
        height.turn(281.0, false, now);
        assert_eq!((height.now(), height.moves()), (281.0, false), "reduced motion");
    }

    #[test]
    fn letters_typed_fast_take_the_height_on_as_it_was_going() {
        let mut now = Instant::now();
        let mut height = Height::default();
        height.turn(81.0, false, now);
        let mut seen = vec![81.0];
        for to in [441.0, 161.0, 441.0, 121.0, 281.0, 281.0] {
            height.turn(to, true, now);
            seen.extend(heights(&mut height, &mut now, 0.064));
        }
        seen.extend(heights(&mut height, &mut now, 0.264));
        assert!(seen.iter().all(|h| (81.0..=441.0).contains(h)), "never past what it was to be: {seen:?}");
        let speeds: Vec<f32> = seen.windows(2).map(|two| two[1] - two[0]).collect();
        assert!(speeds.windows(2).all(|two| (two[1] - two[0]).abs() < 24.0), "nor does it stop or start at once: {speeds:?}");
        assert_eq!((height.now(), height.moves()), (281.0, false));
    }

    #[test]
    fn a_thread_that_was_held_does_not_bring_the_height_in_one_jump() {
        let now = Instant::now();
        let mut height = Height::default();
        height.turn(441.0, false, now);
        height.turn(121.0, true, now);
        height.step(now + Duration::from_secs(1));
        assert!(height.moves() && height.now() > 400.0, "{}", height.now());
    }

    #[test]
    fn whatever_is_typed_the_field_keeps_its_window() {
        for s in [1.0, 1.25, 1.5, 2.0] {
            let pad = (PAD * s).ceil() as i32;
            let of = |h: f32, manner| room_for(needs_of(RectF::new(100.0, 60.0, 704.0 * s, h * s), pad, manner, s));
            let card = of(start_card::MOST_H, Manner::Card);
            assert!([41.0, 81.0, 281.0, 441.0].iter().all(|&h| of(h, Manner::AtOnce) == card), "at {s}");
            assert!(of(81.0, Manner::Menu).1 < card.1, "another panel has its own size");
        }
    }

    #[test]
    fn a_list_that_grows_a_line_keeps_its_window() {
        assert_eq!(room_for((300, 200)), room_for((300, 230)));
        let (w, h) = room_for((300, 260));
        assert!(w >= 300 && h >= 260 && w % STEP == 0 && h % STEP == 0);
        assert_eq!(room_for((0, 0)), (STEP, STEP));
    }

    #[test]
    fn what_is_drawn_lies_over_the_panel() {
        assert_eq!(laid_over(0, 0x80_102030), 0x80_102030);
        assert_eq!(laid_over(0xFF_405060, 0x80_102030), 0xFF_405060);
        let half = laid_over(0x80_404040, 0xFF_808080);
        assert_eq!(half >> 24, 0xFF);
        assert!(((half & 0xFF) as i32 - 0x80).abs() <= 1, "{half:08X}");
    }

    #[test]
    fn tooltips_lie_over_all_and_what_is_dragged_over_the_popovers() {
        assert!(Rank::Tip > Rank::Ghost && Rank::Ghost > Rank::Top && Rank::Top > Rank::Find && Rank::Find > Rank::Forms);
    }

    #[test]
    fn two_parts_are_drawn_as_the_one_round_them() {
        let (a, b) = (ScreenRect::new(2, 3, 4, 5), ScreenRect::new(10, 1, 2, 2));
        assert_eq!(around(a, b), ScreenRect::new(2, 1, 10, 7));
        assert_eq!(around(a, ScreenRect::default()), a);
        assert_eq!(around(ScreenRect::default(), b), b);
    }
}
