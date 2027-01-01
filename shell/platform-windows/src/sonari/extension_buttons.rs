//! The extensions' buttons in the toolbar, as Safari's: one for each that is on, which comes right
//! before the address field. A click opens the extension's popup under its button. Each is an item of
//! the toolbar like any other (`toolbar_edit.rs`): it goes where it is dragged, and out of the toolbar
//! it is gone and the extension stays on. Those there is no room for are under a "»" at the end.

use std::collections::HashMap;

use mako_ui::Canvas;
use mako_ui::motion::{DampedSpring, MotionPreference, SpringSpec};
use shell_core::i18n::SonariStrings;
use shell_core::sonari::extension_bar::{self as bar, Face};
use shell_core::sonari::toolbar::extension_id;
use shell_core::window::IconBitmap;
use shell_ui::RectF;
use shell_ui::glass_menu::GlassMenuIcon;

use super::bar_buttons::customize_row;
use super::bar_place::Cell;
use super::customize_sheet::Ext;
use super::extensions;
use super::layout::Hit;
use super::menus::{self, Action};
use super::prefs_places::Place;
use super::{Damage, SonariApp};
use crate::app_window::MakoAppWindow;

/// The side of the picture on a button, measured on Safari 26's.
pub(super) const PICTURE: f32 = 19.0;
/// How much of its colours a picture keeps while the window is behind: as much as the symbols
/// beside it keep of theirs.
const BEHIND: f32 = 0.30;
/// From the toolbar to a popup.
const UNDER: f32 = 6.0;
/// A button on its way to its place, and one that comes: the tabs' own pace.
const GLIDE: SpringSpec = SpringSpec {
    stiffness: 729.0,
    zeta: 1.0,
    pos_eps: 0.05,
    vel_eps: 0.5,
};
const COMES: SpringSpec = SpringSpec {
    stiffness: 260.0,
    zeta: 1.0,
    pos_eps: 0.005,
    vel_eps: 0.02,
};

/// What is done with an extension from its button or from a menu, by the engine's id for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ExtAction {
    /// As a click on its button.
    Open(String),
    Manage(String),
    /// Its button goes; the extension stays on.
    TakeOut(String),
    /// The settings' section with all of them.
    All,
}

/// What an extension's files say of its button.
#[derive(Clone, Debug, Default)]
struct Known {
    face: Option<Face>,
    title: Option<String>,
    hosts: Vec<String>,
    popup: Option<String>,
    options: Option<String>,
    worker: bool,
}

/// Where a button is on its way: how far from its place, and how much of it is there.
#[derive(Clone, Copy, Debug)]
struct Way {
    off: DampedSpring,
    seen: DampedSpring,
}

impl Way {
    const HERE: Self = Self { off: DampedSpring::new(0.0, GLIDE), seen: DampedSpring::new(1.0, COMES) };

    fn moving(&self) -> bool {
        self.off.is_moving() || self.seen.is_moving()
    }
}

/// The buttons of a window.
#[derive(Default)]
pub(super) struct ExtButtons {
    /// The extensions with a button, wherever the toolbar has it.
    row: Vec<&'static str>,
    known: HashMap<String, Known>,
    ways: HashMap<&'static str, Way>,
    /// The one whose popup hangs over the page, and the button it hangs from.
    open: Option<(String, Hit)>,
    /// The popup there is a line round, on a dark theme or not, and the scale of it.
    framed: Option<(super::web::Bounds, bool, f32)>,
}

impl ExtButtons {
    pub(super) fn ids(&self) -> &[&'static str] {
        &self.row
    }

    /// What was round the popup was lost: it is drawn again.
    pub(super) fn unframe(&mut self) {
        self.framed = None;
    }

    pub(super) fn moving(&self) -> bool {
        self.ways.values().any(Way::moving)
    }

    /// The buttons are those of `row`, now at `now`; they were at `before`. Each goes from where it was,
    /// and a new one comes.
    fn go(&mut self, row: Vec<&'static str>, before: &[Cell], now: &[Cell], animate: bool) {
        self.row = row;
        let ways = std::mem::take(&mut self.ways);
        let at = |cells: &[Cell], id: &'static str| cells.iter().find(|cell| cell.hit == Hit::Extension(id)).map(|cell| cell.rect.x);
        for &id in self.row.iter().filter(|_| animate) {
            let Some(to) = at(now, id) else {
                continue;
            };
            let mut way = ways.get(id).copied().unwrap_or(Way::HERE);
            match at(before, id) {
                Some(from) => way.off.value += from - to,
                None => way = Way { seen: DampedSpring { value: 0.0, ..Way::HERE.seen }, ..Way::HERE },
            }
            if way.moving() {
                self.ways.insert(id, way);
            }
        }
    }

    fn step(&mut self, dt: f32, motion: MotionPreference) {
        for way in self.ways.values_mut() {
            way.off.step_with_motion(dt, motion);
            way.seen.step_with_motion(dt, motion);
        }
        self.ways.retain(|_, way| way.moving());
    }

    /// The buttons at `cells` as they are drawn over the page at `url`.
    pub(super) fn shown(&self, cells: &[Cell], url: &str, behind: bool) -> Shown<'_> {
        let buttons = cells.iter().filter_map(|cell| {
            let Hit::Extension(id) = cell.hit else {
                return None;
            };
            let known = self.known.get(id);
            let way = self.ways.get(id).copied().unwrap_or(Way::HERE);
            Some(Button {
                face: known.and_then(|k| k.face.as_ref()),
                reads: known.is_some_and(|k| bar::reaches(&k.hosts, url)),
                open: self.open.as_ref().is_some_and(|(open, _)| open == id),
                off: way.off.value,
                seen: way.seen.value,
            })
        });
        Shown {
            buttons: buttons.collect(),
            behind,
            more: self.open.as_ref().is_some_and(|(_, from)| *from == Hit::MoreExtensions),
        }
    }

    /// The extensions of `on` that are on, as Customize Toolbar shows them.
    pub(super) fn to_offer<'a>(&'a self, on: &'a [super::web::ExtensionInfo]) -> Vec<Ext<'a>> {
        let one = |ext: &'a super::web::ExtensionInfo| {
            let face = self.known.get(&ext.id).and_then(|known| known.face.as_ref());
            Some(Ext { id: extension_id(&ext.id)?, name: &ext.name, face })
        };
        on.iter().filter(|ext| ext.enabled).filter_map(one).collect()
    }
}

/// A button, as the toolbar shows it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Button<'a> {
    /// Its picture; without one it has the sign of an extension.
    pub face: Option<&'a Face>,
    /// It may read the page in front.
    pub reads: bool,
    /// Its popup is open.
    pub open: bool,
    pub off: f32,
    pub seen: f32,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Shown<'a> {
    pub buttons: Vec<Button<'a>>,
    /// The window is behind another.
    pub behind: bool,
    /// The "»" has a popup under it.
    pub more: bool,
}

/// An extension's picture in the middle of `rect`: one of a single colour is `ink`, or `accent`
/// where it may read the page; another has its own colours there, and is grey elsewhere. `by` is how
/// large it is beside the toolbar's. A picture that carries its own opaque tile (a dark square
/// behind a white swirl, a light plate behind dark letters) is read as a template of the toolbar's
/// ink instead: its hard square would otherwise stand out as a block on the glass.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_face(canvas: &mut Canvas<'_>, rect: RectF, by: f32, face: &Face, (ink, accent): (u32, u32), reads: bool, behind: bool, seen: f32) {
    let side = (face.picture.width as f32 * by).round();
    let at = RectF::new((rect.center_x() - side * 0.5).round(), (rect.center_y() - side * 0.5).round(), side, side);
    let lit = reads && !behind;
    if face.plain {
        canvas.blit_bitmap(&bar::tinted(&face.picture, if lit { accent } else { ink }), at, seen);
    } else {
        let seen = if behind { seen * BEHIND } else { seen };
        if let Some(tile) = flat_tile(&face.picture) {
            let glyph = bar::tinted(&as_template(&face.picture, tile), if lit { accent } else { ink });
            canvas.blit_bitmap(&glyph, at, seen);
        } else if reads {
            canvas.blit_bitmap(&face.picture, at, seen);
        } else {
            canvas.blit_bitmap(&bar::greyed(&face.picture), at, seen);
        }
    }
}

/// The red, green and blue of a premultiplied pixel, as they were.
fn colour(p: u32) -> [u32; 3] {
    let a = (p >> 24).max(1);
    [16, 8, 0].map(|at| (((p >> at & 0xFF) * 255 + a / 2) / a).min(255))
}

/// How light a pixel is, the way `extension_bar` weighs its colours: 0 black, 255 white.
fn tone(p: u32) -> u32 {
    let [r, g, b] = colour(p);
    (r * 77 + g * 150 + b * 29) >> 8
}

/// The flat tone that fills all four corners of `picture`, when it is an icon that comes with its
/// own opaque tile (dark, or light) rather than a logo on transparency. None for a transparent
/// logo and for a coloured tile: those keep their own colours.
fn flat_tile(picture: &IconBitmap) -> Option<u32> {
    let (w, h) = (picture.width as usize, picture.height as usize);
    if w < 3 || h < 3 || picture.bgra_premul.len() != w * h {
        return None;
    }
    let (mut sum, mut least, mut most) = (0u32, 255u32, 0u32);
    for (x0, y0) in [(0, 0), (w - 2, 0), (0, h - 2), (w - 2, h - 2)] {
        let mut corner = 0u32;
        for y in y0..y0 + 2 {
            for x in x0..x0 + 2 {
                let p = picture.bgra_premul[y * w + x];
                if p >> 24 < 0xCC {
                    return None;
                }
                corner += tone(p);
            }
        }
        let corner = corner / 4;
        least = least.min(corner);
        most = most.max(corner);
        sum += corner;
    }
    if most - least > 24 {
        return None;
    }
    let bg = sum / 4;
    (bg <= 48 || bg >= 208).then_some(bg)
}

/// `picture` as ink: what is not its tile's tone is its alpha, as light as it was. A soft curve
/// keeps a mid-tone plate quiet so that the bright glyph is what reads; the square itself goes.
fn as_template(picture: &IconBitmap, bg: u32) -> IconBitmap {
    let dark = bg <= 127;
    let span = (if dark { 255 - bg } else { bg }).max(1) as f32;
    let pixels = picture.bgra_premul.iter().map(|&p| {
        let level = tone(p);
        let far = if dark { level.saturating_sub(bg) } else { bg.saturating_sub(level) };
        let level = (far as f32 / span).clamp(0.0, 1.0).powf(1.6);
        let covered = (p >> 24) as f32 / 255.0 * level;
        ((covered * 255.0).round() as u32) << 24
    });
    IconBitmap::new(picture.width, picture.height, pixels.collect())
}

/// The menu of an extension's button.
fn button_menu(t: &SonariStrings, id: &str) -> menus::Builder {
    let mut b = menus::Builder::default();
    let none = GlassMenuIcon::None;
    b.item(t.ext_manage, none, None, Action::Extension(ExtAction::Manage(id.to_string())))
        .separator()
        .item(t.ext_from_bar, none, None, Action::Extension(ExtAction::TakeOut(id.to_string())));
    customize_row(&mut b, t);
    b
}

/// What is round a popup at `rect`; nothing of it is over the popup but the line at its edge.
fn draw_frame(canvas: &mut Canvas<'_>, rect: RectF, dark: bool, s: f32) {
    let radius = super::web::OVERLAY_RADIUS * s;
    super::glass::panel_shadow(canvas, rect, radius, dark, s);
    canvas.clear_rounded_rect(rect, radius);
    super::glass::panel_edge(canvas, rect, radius, dark, s);
}

impl SonariApp {
    /// The extensions that have a button here: those that are on and were not taken out. A private
    /// window has none.
    fn extension_row(&self) -> Vec<&'static str> {
        if self.private || self.is_settings() {
            return Vec::new();
        }
        let on = self.engine_extensions.iter().filter(|e| e.enabled).map(|e| e.id.as_str());
        self.prefs.settings.extension_bar.row(on).into_iter().filter_map(extension_id).collect()
    }

    /// The extensions, or the settings, changed: the buttons are what they say.
    pub(super) fn follow_extensions(&mut self) {
        let bar = &self.prefs.settings.extension_bar;
        for ext in &mut self.about.extensions {
            ext.shown = bar.shows(&ext.id);
        }
        let row = self.extension_row();
        if row == self.ext_buttons.row {
            return;
        }
        // While the whole toolbar glides they go with it.
        let animate = !self.ext_buttons.row.is_empty() && !self.reduced_motion() && self.bar_edit.glide().is_none();
        let before = std::mem::take(&mut self.layout.extensions);
        self.ext_buttons.row.clone_from(&row);
        self.relayout();
        self.damage.mark(Damage::Full);
        self.ext_buttons.go(row, &before, &self.layout.extensions, animate);
        self.mark_chrome();
    }

    /// Reads the buttons' pictures and what else they need from the extensions' files, once each.
    pub(super) fn read_extension_buttons(&mut self) {
        let side = (PICTURE * self.scale).round() as u32;
        let ids: Vec<String> = self.engine_extensions.iter().map(|e| e.id.clone()).collect();
        self.ext_buttons.known.retain(|id, _| ids.contains(id));
        for id in ids {
            if self.ext_buttons.known.get(&id).is_some_and(|k| k.face.as_ref().is_none_or(|f| f.picture.width == side)) {
                continue;
            }
            let Some(folder) = extensions::folder_of(&id) else {
                continue;
            };
            let Some(manifest) = extensions::read_manifest(&folder) else {
                continue;
            };
            let read = |path: &String| {
                let bytes = std::fs::read(folder.join(path)).ok()?;
                bar::face(&super::image::decode_bytes(&bytes, 256)?, side)
            };
            let face = manifest.button_icon.as_ref().and_then(read).or_else(|| manifest.icon.as_ref().and_then(read));
            let known = Known { face, title: manifest.title, hosts: manifest.hosts, popup: manifest.popup, options: manifest.options, worker: manifest.worker };
            self.ext_buttons.known.insert(id, known);
        }
    }

    /// An extension's files changed, or it is gone: they are read again.
    pub(super) fn forget_extension_button(&mut self, id: &str) {
        self.ext_buttons.known.remove(id);
    }

    pub(super) fn step_extension_buttons(&mut self, dt: f32) {
        if self.ext_buttons.moving() {
            let motion = MotionPreference::from_reduced(self.reduced_motion());
            self.ext_buttons.step(dt, motion);
            self.mark_chrome();
        }
    }

    /// What the tooltip of the button of `id` says.
    pub(super) fn extension_tip(&self, id: &str) -> Option<String> {
        let title = self.ext_buttons.known.get(id).and_then(|k| k.title.clone());
        title.or_else(|| self.engine_extensions.iter().find(|e| e.id == id).map(|e| e.name.clone()))
    }

    /// The menu of the button of `id`.
    pub(super) fn extension_menu(&self, id: &str) -> menus::Builder {
        button_menu(self.strings(), id)
    }

    /// The name of extension `id`, and what opens it.
    pub(super) fn extension_named(&self, id: &str) -> Option<(String, ExtAction)> {
        let ext = self.engine_extensions.iter().find(|ext| ext.id == id)?;
        Some((ext.name.clone(), ExtAction::Open(ext.id.clone())))
    }

    /// The "»": what has no room, each as its button would be.
    pub(super) fn open_more_extensions(&mut self) {
        let Some(from) = self.layout.extensions_more else {
            return;
        };
        let mut menu = menus::Builder::default();
        self.bar_rest(&mut menu);
        self.menu_below(from, menu);
    }

    pub(super) fn extension_act(&mut self, window: &mut MakoAppWindow, action: ExtAction) {
        match action {
            ExtAction::Open(id) => self.click_extension(window, &id),
            ExtAction::Manage(id) => self.open_settings_at(window, Some(Place::Extension(id))),
            ExtAction::TakeOut(id) => self.show_extension(window, &id, false),
            ExtAction::All => self.open_settings(window, super::prefs::Pane::Extensions),
        }
    }

    /// Puts the button of an extension in the toolbar, or takes it out, in every window.
    pub(super) fn show_extension(&mut self, window: &mut MakoAppWindow, id: &str, on: bool) {
        self.prefs.settings.extension_bar.show(id, on);
        self.settings_changed(window);
    }

    /// Opens the popup of extension `id` under its button. One with no popup is told of the click, and
    /// one that listens for none opens its options.
    pub(super) fn click_extension(&mut self, window: &mut MakoAppWindow, id: &str) {
        let shown = self.layout.extensions.iter().find(|cell| matches!(cell.hit, Hit::Extension(here) if here == id)).map(|cell| (cell.hit, cell.rect));
        let Some((from, button)) = shown.or_else(|| Some((Hit::MoreExtensions, self.layout.extensions_more?))) else {
            return;
        };
        let Some(known) = self.ext_buttons.known.get(id).cloned() else {
            return;
        };
        self.close_popovers();
        self.list_dirty = true;
        if let Some(popup) = known.popup {
            let top = (self.layout.chrome.bottom() + UNDER * self.scale) as i32;
            let page = self.tabs.active().map(|t| t.url.clone());
            self.web.open_overlay(&format!("chrome-extension://{id}/{popup}"), (button.center_x().round() as i32, top), page.as_deref());
            self.ext_buttons.open = Some((id.to_string(), from));
        } else if known.worker {
            let page = self.tabs.active().map(|t| t.url.clone()).filter(|url| url.starts_with("http"));
            self.web.click_extension(id, page.as_deref());
        } else {
            self.open_extension_options(window, id);
        }
        self.mark_chrome();
    }

    /// The options of an extension whose button has nothing else to do.
    pub(super) fn open_extension_options(&mut self, window: &mut MakoAppWindow, id: &str) {
        if let Some(options) = self.ext_buttons.known.get(id).and_then(|known| known.options.clone()) {
            self.open_tab(window, &format!("chrome-extension://{id}/{options}"), true);
        }
    }

    /// A press with an extension's popup open. True when it was on the button the popup hangs from,
    /// which only closes it.
    pub(super) fn popup_press(&mut self, window: &mut MakoAppWindow, x: f32, y: f32) -> bool {
        if self.web.overlay().is_none_or(|popup| popup.contains(x as i32, y as i32)) {
            return false;
        }
        self.web.close_overlay();
        let own = self.ext_buttons.open.take().is_some_and(|(_, from)| self.chrome_at(x, y) == Some(from));
        self.mark_chrome();
        if own {
            self.focus_page(window);
        }
        own
    }

    /// The popup may have closed by itself, or with what was done elsewhere: its button knows.
    pub(super) fn follow_popup(&mut self) {
        if self.ext_buttons.open.is_some() && self.web.overlay().is_none() {
            self.ext_buttons.open = None;
            self.mark_chrome();
        }
        self.frame_popup();
    }

    /// The engine draws no line and no shadow round the popup: they are the other panels', shown
    /// and gone with it.
    fn frame_popup(&mut self) {
        let (dark, s) = (self.palette().dark, self.scale);
        let framed = self.web.popup_shown().map(|at| (at, dark, s));
        if framed == self.ext_buttons.framed {
            return;
        }
        self.ext_buttons.framed = framed;
        let Some(layer) = self.popup_layer.as_mut() else {
            return;
        };
        layer.set_animated(false);
        let Some((at, ..)) = framed else {
            return layer.hide();
        };
        let pad = (super::glass::SHADOW_PAD * s).round() as i32;
        let (w, h) = ((at.width + pad * 2) as usize, (at.height + pad * 2) as usize);
        let mut pixels = vec![0u32; w * h];
        draw_frame(&mut Canvas::new(&mut pixels, w, h), RectF::new(pad as f32, pad as f32, at.width as f32, at.height as f32), dark, s);
        let _ = layer.show(at.x - pad, at.y - pad, w as u32, h as u32, &pixels);
    }

    /// Escape closes the popup. False when there is none.
    pub(super) fn close_popup(&mut self) -> bool {
        let open = self.web.overlay().is_some();
        if open {
            self.web.close_overlay();
            self.follow_popup();
        }
        open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The buttons of `ids` at `at`.
    fn cells(ids: &[&'static str], at: &[f32]) -> Vec<Cell> {
        ids.iter().zip(at).map(|(id, x)| Cell { hit: Hit::Extension(id), rect: RectF::new(*x, 0.0, 36.0, 36.0) }).collect()
    }

    fn settle(buttons: &mut ExtButtons) -> usize {
        (0..600).find(|_| {
            buttons.step(1.0 / 120.0, MotionPreference::Full);
            !buttons.moving()
        })
        .expect("it settles")
    }

    #[test]
    fn a_button_moved_glides_and_then_nothing_moves() {
        let mut b = ExtButtons::default();
        let at = [100.0, 136.0, 172.0];
        let (one, other) = (cells(&["a", "b", "c"], &at), cells(&["b", "a", "c"], &at));
        b.go(vec!["a", "b", "c"], &[], &one, false);
        assert!(!b.moving(), "the first ones are there at once");
        b.go(vec!["b", "a", "c"], &one, &other, true);
        let off = |b: &ExtButtons, at: &[Cell]| b.shown(at, "", false).buttons.iter().map(|b| b.off).collect::<Vec<_>>();
        assert_eq!(off(&b, &other), [36.0, -36.0, 0.0], "each still where it was");
        // Moved again on the way, it goes on from where it is.
        b.step(0.02, MotionPreference::Full);
        let mid = off(&b, &other);
        b.go(vec!["a", "b", "c"], &other, &one, true);
        let now = off(&b, &one);
        assert!((now[0] - (mid[1] + 36.0)).abs() < 0.01 && now[0].abs() < 36.0);
        assert!(settle(&mut b) < 200);
        assert!(b.ways.is_empty() && off(&b, &one) == [0.0; 3], "0% at rest");
    }

    #[test]
    fn a_new_button_comes_and_without_motion_it_is_there() {
        let mut b = ExtButtons::default();
        let (one, two, three) = (cells(&["a"], &[136.0]), cells(&["a", "b"], &[100.0, 136.0]), cells(&["a", "b", "c"], &[64.0, 100.0]));
        b.go(vec!["a"], &[], &one, false);
        b.go(vec!["a", "b"], &one, &two, true);
        let seen = b.shown(&two, "", false).buttons.iter().map(|b| b.seen).collect::<Vec<_>>();
        assert_eq!(seen, [1.0, 0.0]);
        b.step(0.008, MotionPreference::Reduced);
        assert!(!b.moving());
        b.go(vec!["a", "b", "c"], &two, &three, false);
        assert!(!b.moving());
        b.go(vec!["a", "b", "c"], &two, &three, true);
        assert!(b.ways.contains_key("a") && !b.ways.contains_key("c"), "one under the » is nowhere");
    }

    #[test]
    fn a_picture_says_whether_the_page_may_be_read() {
        let plain = Face { picture: IconBitmap::new(4, 4, vec![0xFF00_0000; 16]), plain: true };
        let coloured = Face { picture: IconBitmap::new(4, 4, vec![0xFFFF_0000; 16]), plain: false };
        let show = |face: &Face, reads: bool, behind: bool| {
            let mut px = vec![0xFFFF_FFFFu32; 64];
            let mut canvas = Canvas::new(&mut px, 8, 8);
            draw_face(&mut canvas, RectF::new(0.0, 0.0, 8.0, 8.0), 1.0, face, (0xFF20_2020, 0xFF00_7AFF), reads, behind, 1.0);
            px[4 * 8 + 4]
        };
        assert_eq!((show(&plain, true, false), show(&plain, false, false)), (0xFF00_7AFF, 0xFF20_2020));
        assert_eq!(show(&plain, true, true), 0xFF20_2020, "no accent in a window behind");
        assert_eq!(show(&coloured, true, false), 0xFFFF_0000);
        let grey = show(&coloured, false, false);
        assert!(grey >> 16 & 0xFF == grey & 0xFF && grey != 0xFFFF_FFFF);
        let faint = show(&coloured, true, true);
        assert!(faint & 0xFF > 150 && faint >> 16 & 0xFF == 0xFF, "fainter, and still red");
    }

    /// What `draw_face` leaves in a 16×16 canvas of the toolbar's dark fill, `0xFF262626`.
    fn face_shown(face: &Face, reads: bool) -> Vec<u32> {
        let mut px = vec![0xFF26_2626u32; 16 * 16];
        draw_face(&mut Canvas::new(&mut px, 16, 16), RectF::new(0.0, 0.0, 16.0, 16.0), 1.0, face, (0xD9FF_FFFF, 0xFF00_7AFF), reads, false, 1.0);
        px
    }

    #[test]
    fn an_icon_with_its_own_dark_tile_becomes_a_template_without_the_square() {
        // A black 8×8 tile with a dark grey plate (76) and a white glyph (254) in it, as the
        // toolbar's extension pictures often come.
        let mut px = vec![0xFF00_0000u32; 64];
        for y in 1..7 {
            for x in 1..7 {
                px[y * 8 + x] = 0xFF4C_4C4C;
            }
        }
        for at in [3 * 8 + 4, 4 * 8 + 4, 4 * 8 + 3] {
            px[at] = 0xFFFE_FEFE;
        }
        let tile = Face { picture: IconBitmap::new(8, 8, px), plain: false };
        let dark = face_shown(&tile, false);
        assert_eq!(dark[4 * 16 + 4], 0xFF26_2626, "the black corner is gone");
        let glyph = dark[8 * 16 + 8] >> 16 & 0xFF;
        assert!(glyph >= 0xDC, "the white glyph is drawn in the toolbar's ink: {glyph:#x}");
        let plate = dark[5 * 16 + 5] >> 16 & 0xFF;
        assert!(plate > 0x2C && plate < glyph, "the plate stays quiet between glass and glyph: {plate:#x}");
        // Where it may read the page the glyph takes the accent, as a plain one does.
        let lit = face_shown(&tile, true);
        let accent = lit[8 * 16 + 8];
        assert_eq!(accent >> 24, 0xFF, "opaque");
        assert_eq!(accent >> 16 & 0xFF, 0, "no red in the accent");
        assert!((((accent >> 8) & 0xFF) as i32 - 0x7A).abs() <= 2 && ((accent & 0xFF) as i32 - 0xFF).abs() <= 2, "accent where it may read: {accent:#x}");
        assert_eq!(lit[4 * 16 + 4], 0xFF26_2626, "still no square");

        // A light plate with a dark glyph is a tile too: the plate goes, the glyph is ink.
        let mut lp = vec![0xFFFF_FFFFu32; 64];
        for at in [3 * 8 + 4, 4 * 8 + 4, 4 * 8 + 3] {
            lp[at] = 0xFF00_0000;
        }
        let light = Face { picture: IconBitmap::new(8, 8, lp), plain: false };
        let shown = face_shown(&light, false);
        assert_eq!(shown[4 * 16 + 4], 0xFF26_2626, "the white plate is gone");
        assert!(shown[8 * 16 + 8] >> 16 & 0xFF >= 0xDC, "the dark glyph is ink");
    }

    #[test]
    fn a_coloured_logo_or_tile_keeps_its_own_picture() {
        // A logo on transparency: an orange square on nothing.
        let mut logo = vec![0u32; 64];
        for y in 1..7 {
            for x in 1..7 {
                logo[y * 8 + x] = 0xFFE0_7020;
            }
        }
        let logo = Face { picture: IconBitmap::new(8, 8, logo), plain: false };
        assert_eq!(face_shown(&logo, true)[8 * 16 + 8], 0xFFE0_7020, "brand colour kept when it may read");
        // An opaque mid-tone tile (red) is neither a dark nor a light plate: it keeps its colour.
        let red = Face { picture: IconBitmap::new(8, 8, vec![0xFFFF_0000; 64]), plain: false };
        assert_eq!(face_shown(&red, true)[8 * 16 + 8], 0xFFFF_0000);
        assert_ne!(face_shown(&red, false)[8 * 16 + 8], 0xFFFF_0000, "and still greys when it may not");
    }

    #[test]
    fn a_buttons_menu_manages_it_or_takes_it_out() {
        let t = super::super::sonari_strings_in(shell_core::i18n::Language::PtBr);
        let menu = button_menu(t, "abc").pending((0.0, 0.0), crate::glass_menu::AnchorPlacement::Cursor);
        let actions: Vec<_> = menu.actions.iter().map(|(_, a)| a.clone()).collect();
        assert_eq!(actions, [Action::Extension(ExtAction::Manage("abc".into())), Action::Extension(ExtAction::TakeOut("abc".into())), Action::CustomizeBar]);
    }

    #[test]
    fn a_popup_has_a_line_and_a_shadow_round_it_and_nothing_over_it() {
        for dark in [false, true] {
            for s in [1.0f32, 1.5, 2.0] {
                let pad = super::super::glass::SHADOW_PAD * s;
                let (w, h) = ((120.0 * s + pad * 2.0) as usize, (90.0 * s + pad * 2.0) as usize);
                let mut pixels = vec![0u32; w * h];
                draw_frame(&mut Canvas::new(&mut pixels, w, h), RectF::new(pad, pad, 120.0 * s, 90.0 * s), dark, s);
                let at = |x: f32, y: f32| pixels[(y * s + pad) as usize * w + (x * s + pad) as usize] >> 24;
                assert_eq!((at(60.0, 45.0), at(60.0, 5.0), at(5.0, 45.0)), (0, 0, 0), "what the page draws is not dimmed");
                assert!(at(60.0, 92.0) > 0, "a shadow under it");
                assert_eq!((pixels[0] >> 24, pixels[w * h - 1] >> 24), (0, 0), "which ends in its layer");
            }
        }
    }
}
