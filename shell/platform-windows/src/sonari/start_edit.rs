//! What the Edit button of the Start Page opens, as Safari's: its sections, each shown or not and
//! dragged to its place, and what is behind them. All of it is seen on the page at once.

use std::time::Instant;

use mako_ui::canvas::Canvas;
use mako_ui::color::with_alpha;
use mako_ui::geom::RectF;
use mako_ui::text::FontFace;
use mako_ui::tokens::ThemeTokens;
use shell_core::SonariStrings;
use shell_core::sonari::settings::StartBackground;
use shell_core::sonari::start::Step;
use shell_core::sonari::start::sections::{StartSection, StartSections};
use shell_ui::{GlassMenuIcon, WebIcon};

use super::favorites::sort_menu;
use super::glass_layer::{Hung, Place};
use super::menus::{Action, Builder};
use super::pages::PageHit;
use super::scene::Scene;
use super::start_signs::StartSign;
use super::toolbar_marks::{Icon, ROOM};
use super::widgets::panel::Tab;
use super::widgets::sections::{Moves, name_of};
use super::widgets::{StartData, View};
use super::{Command, Damage, SonariApp, Surface, marks, reader_marks};
use crate::app_window::{MakoAppWindow, WinModifiers, vk};
use crate::mac_popover;

// Safari's own sizes, but for the width, which follows the words where they need more.
const WIDTH: f32 = 230.0;
/// Over the first line and under the last.
const TOP: f32 = 6.0;
const FOOT: f32 = 7.0;
/// Beside a line, and inside it before what it says.
const SIDE: f32 = 4.0;
const INSIDE: f32 = 6.0;
const ROW: f32 = 25.0;
const RULE: f32 = 6.0;
const CHECK: f32 = 16.0;
/// From where a line's box begins to the middle of its sign, and to its words.
const SIGN: f32 = 32.0;
const WORDS: f32 = 45.0;
const SHADOW: f32 = 44.0;
const MARGIN: f32 = 8.0;
/// Between the button and the popover.
const OVER: f32 = mac_popover::TAIL;
/// How far a line is pulled before it goes with the pointer.
const PULL: f32 = 4.0;
/// What may be behind the page, when it is a picture.
const PICTURES: [StartBackground; 3] = [StartBackground::Wallpaper, StartBackground::Space, StartBackground::Picture];

/// What the page is told to do, from here or from its menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StartAct {
    /// Shows a section, or no more.
    Turn(StartSection),
    /// A picture behind the page, or only its own colour.
    Image(bool),
    /// The desktop behind it, far out of focus.
    Desktop,
    Behind(StartBackground),
    /// How large the favorites' icons are, and whether their names are under them.
    Icons(Step),
    Names,
    /// Widgets in the place of the sections.
    Widgets,
}

/// A line of the popover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Section(StartSection),
    Image,
    Behind(StartBackground),
    Widgets,
}

impl Part {
    fn act(self) -> StartAct {
        match self {
            Self::Section(of) => StartAct::Turn(of),
            Self::Behind(background) => StartAct::Behind(background),
            Self::Widgets => StartAct::Widgets,
            Self::Image => StartAct::Image(true),
        }
    }
}

/// A section held by the pointer: where it was taken, and where the pointer is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    of: StartSection,
    from: f32,
    at: f32,
    moved: bool,
}

#[derive(Default)]
pub(super) struct StartEdit {
    lit: Option<Part>,
    pressed: Option<Part>,
    held: Option<Held>,
    geom: Option<Geom>,
}

/// Where everything of it goes, on its layer.
#[derive(Clone, Debug, PartialEq)]
struct Geom {
    layer: RectF,
    panel: RectF,
    caption: RectF,
    rows: Vec<(Part, RectF)>,
    rules: Vec<f32>,
}

impl Geom {
    fn holds(&self, x: f32, y: f32) -> bool {
        self.panel.contains(x - self.layer.x, y - self.layer.y)
    }

    fn part_at(&self, x: f32, y: f32) -> Option<Part> {
        self.rows.iter().find(|(_, r)| r.contains(x - self.layer.x, y - self.layer.y)).map(|r| r.0)
    }

    /// Among the sections, the place of one whose middle is `y` down its layer.
    fn place_at(&self, y: f32) -> usize {
        let sections = self.rows.iter().filter(|(part, _)| matches!(part, Part::Section(_)));
        let last = sections.clone().count().saturating_sub(1);
        sections.filter(|(_, r)| y > r.bottom()).count().min(last)
    }
}

/// Lays it out over `button`, `wide` DIPs across where the words need that, in a window of `room`.
fn geometry(sections: &StartSections, pictures: bool, wide: f32, button: RectF, room: (f32, f32), s: f32) -> Geom {
    let px = |dips: f32| (dips * s).round();
    let shadow = px(SHADOW);
    let margin = px(MARGIN);
    let width = px(wide.max(WIDTH)).min(room.0 - margin * 2.0);
    let mut y = shadow + px(TOP);
    let (left, inside) = (shadow + px(SIDE), width - px(SIDE) * 2.0);
    let caption = RectF::new(left, y, inside, px(ROW));
    y = caption.bottom();
    let mut rows = Vec::new();
    let mut rules = Vec::new();
    let mut put = |parts: Vec<Part>, y: &mut f32| {
        for part in parts {
            rows.push((part, RectF::new(left, *y, inside, px(ROW))));
            *y += px(ROW);
        }
    };
    put(sections.order().into_iter().map(Part::Section).collect(), &mut y);
    let mut rule = |y: &mut f32| {
        rules.push((*y + (px(RULE) - s.round().max(1.0)) * 0.5).floor());
        *y += px(RULE);
    };
    rule(&mut y);
    let behind = PICTURES.into_iter().filter(|_| pictures).map(Part::Behind);
    put(std::iter::once(Part::Image).chain(behind).collect(), &mut y);
    rule(&mut y);
    put(vec![Part::Widgets], &mut y);
    let panel = RectF::new(shadow, shadow, width, y + px(FOOT) - shadow);
    // Over the middle of the button, all of it in the window.
    let x = (button.center_x() - width * 0.5).min(room.0 - margin - width).max(margin).round();
    let top = (button.y - px(OVER) - panel.height).max(margin).round();
    Geom { layer: RectF::new(x - shadow, top - shadow, width + shadow * 2.0, panel.height + shadow * 2.0), panel, caption, rows, rules }
}

fn behind_name(background: StartBackground, t: &SonariStrings) -> &'static str {
    match background {
        StartBackground::Wallpaper => t.start_bg_wallpaper,
        StartBackground::Space => t.start_bg_space,
        StartBackground::Picture => t.start_bg_picture,
        StartBackground::Plain => t.start_bg_plain,
    }
}

/// What a line says.
fn words(part: Part, t: &SonariStrings) -> &'static str {
    match part {
        Part::Section(of) => name_of(of, t),
        Part::Image => t.start_bg_image,
        Part::Behind(background) => behind_name(background, t),
        Part::Widgets => t.start_with_widgets,
    }
}

/// What it is drawn from.
struct Look<'a> {
    t: &'a SonariStrings,
    palette: &'a ThemeTokens,
    sections: &'a StartSections,
    /// What is behind the page, when that is a picture.
    behind: Option<StartBackground>,
    lit: Option<Part>,
    held: Option<Held>,
    s: f32,
}

impl Scene {
    fn draw_start_edit(&mut self, canvas: &mut Canvas<'_>, geom: &Geom, look: &Look<'_>) {
        let (s, palette) = (look.s, look.palette);
        self.text.draw_text_in_rect(canvas, look.t.start_reorder, RectF { x: geom.caption.x + INSIDE * s, ..geom.caption }, FontFace::Semibold, (13.0 * s).round(), palette.secondary);
        let ends = (SIDE + INSIDE) * s;
        for y in &geom.rules {
            canvas.fill_rect(RectF::new(geom.panel.x + ends, *y, geom.panel.width - ends * 2.0, s.round().max(1.0)), with_alpha(palette.primary, 0.12));
        }
        let held = look.held.filter(|held| held.moved);
        for &(part, rect) in &geom.rows {
            if held.is_none_or(|held| Part::Section(held.of) != part) {
                self.draw_start_edit_row(canvas, part, rect, look, look.lit == Some(part) && held.is_none());
            }
        }
        // The one that is held goes over the others, with the pointer.
        if let Some(held) = held
            && let Some(&(part, rect)) = geom.rows.iter().find(|r| r.0 == Part::Section(held.of))
        {
            let y = (held.at - geom.layer.y - rect.height * 0.5).clamp(geom.caption.bottom(), geom.rules[0] - rect.height);
            self.draw_start_edit_row(canvas, part, RectF { y: y.round(), ..rect }, look, true);
        }
    }

    fn draw_start_edit_row(&mut self, canvas: &mut Canvas<'_>, part: Part, rect: RectF, look: &Look<'_>, lit: bool) {
        let (s, palette) = (look.s, look.palette);
        if lit {
            canvas.fill_rounded_rect(rect, (6.0 * s).round(), with_alpha(palette.primary, 0.09));
        }
        let mid = rect.center_y();
        let x = rect.x + INSIDE * s;
        let on = match part {
            Part::Section(of) => Some(look.sections.shows(of)),
            Part::Image => Some(look.behind.is_some()),
            _ => None,
        };
        if let Some(on) = on {
            let side = (CHECK * s).round();
            let at = RectF::new(x.round(), (mid - side * 0.5).round(), side, side);
            let radius = 4.5 * s;
            canvas.fill_rounded_rect(at, radius, if on { palette.blue } else { with_alpha(palette.primary, if palette.dark { 0.14 } else { 0.1 }) });
            if on {
                reader_marks::check(canvas, at.center_x(), at.center_y(), 8.6 * s, 1.8 * s, 0xFF_FFFFFF);
            }
        } else if let Part::Behind(background) = part
            && look.behind == Some(background)
        {
            reader_marks::check(canvas, x + SIGN * s, mid, 8.0 * s, 1.5 * s, palette.primary);
        }
        let middle = (x + SIGN * s, mid);
        match part {
            Part::Section(of) => self.draw_section_sign(canvas, of, middle, palette.primary, s),
            Part::Image => self.start_signs.draw(canvas, StartSign::Behind, middle, palette.primary, s),
            _ => {}
        }
        let x = if part == Part::Widgets { x } else { x + WORDS * s };
        let line = RectF::new(x, rect.y, rect.right() - x - 4.0 * s, rect.height);
        self.text.draw_text_in_rect(canvas, words(part, look.t), line, FontFace::Regular, (13.0 * s).round(), palette.primary);
    }

    fn draw_section_sign(&mut self, canvas: &mut Canvas<'_>, of: StartSection, (cx, cy): (f32, f32), ink: u32, s: f32) {
        match of {
            StartSection::Favorites => marks::star(canvas, cx, cy + 0.3 * s, 6.6 * s, 0.9 * s, 0.0, ink, |_, _| 0.0),
            StartSection::Privacy => marks::shield(canvas, cx, cy, 11.0 * s, 13.4 * s, 1.0 * s, ink),
            StartSection::Reading => self.marks.draw(canvas, Icon::Glasses, cx - ROOM * 0.5 * s, cy - ROOM * 0.5 * s, ink, s),
            StartSection::Suggestions => self.start_signs.draw(canvas, StartSign::Suggested, (cx, cy), ink, s),
            StartSection::Closed => self.start_signs.draw(canvas, StartSign::Closed, (cx, cy), ink, s),
        }
    }
}

impl SonariApp {
    pub(super) fn start_edit_open(&self) -> bool {
        self.start_edit.is_some()
    }

    /// The Edit button was pressed: its popover opens, or closes.
    pub(super) fn turn_start_edit(&mut self, window: &mut MakoAppWindow) {
        if self.start_edit.is_some() {
            return self.close_start_edit();
        }
        self.close_popovers();
        self.start_edit = Some(StartEdit::default());
        self.rest_pointer();
        // The arrows, Space and Escape are its own while it is open.
        self.blur_address();
        window.take_keyboard_focus();
        self.list_dirty = true;
        self.mark_chrome();
    }

    pub(super) fn close_start_edit(&mut self) {
        if self.start_edit.take().is_some() {
            self.list_dirty = true;
            self.mark_chrome();
        }
    }

    /// Whether `(x, y)` is on the button it hangs from.
    pub(super) fn on_start_edit_button(&self, x: f32, y: f32) -> bool {
        self.start_edit.is_some() && self.surfaces.start.as_ref().is_some_and(|(_, geom)| geom.customize.contains(x, y))
    }

    /// Draws it in the layer over the page. False when it is not open.
    pub(super) fn show_start_edit(&mut self) -> bool {
        let button = self.surfaces.start.as_ref().map(|(_, geom)| geom.customize).filter(|r| r.width > 0.0);
        let there = self.surface() == Surface::Start && self.board().is_none() && self.editing.is_none();
        let (Some(edit), Some(button), true) = (self.start_edit.as_ref(), button, there) else {
            self.start_edit = None;
            return false;
        };
        let (lit, held) = (edit.lit, edit.held);
        let (s, t) = (self.scale, self.strings());
        let set = self.settings();
        let sections = set.start_sections.clone();
        let behind = Some(set.start_background).filter(|b| *b != StartBackground::Plain);
        let size = (13.0 * s).round();
        let mut wide = |words: &str, before: f32| self.scene.text.measure_width(words, FontFace::Semibold, size) / s + before + SIDE + INSIDE + 16.0;
        let widest = StartSection::ALL.into_iter().map(|of| (name_of(of, t), WORDS)).chain([(t.start_bg_image, WORDS), (t.start_with_widgets, 0.0), (t.start_reorder, 0.0)]);
        let widest = widest.chain(PICTURES.into_iter().filter(|_| behind.is_some()).map(|b| (behind_name(b, t), WORDS)));
        let widest = widest.map(|(words, before)| wide(words, before)).fold(0.0, f32::max);
        let geom = geometry(&sections, behind.is_some(), widest.min(320.0), button, (self.layout.width, self.height as f32), s);
        let palette = self.tokens_on(self.top_layer.as_ref());
        let (w, h) = (geom.layer.width.max(1.0) as usize, geom.layer.height.max(1.0) as usize);
        self.list_pixels.clear();
        self.list_pixels.resize(w * h, 0);
        let look = Look { t, palette: &palette, sections: &sections, behind, lit, held, s };
        self.scene.draw_start_edit(&mut Canvas::new(&mut self.list_pixels, w, h), &geom, &look);
        let panel = RectF::new(geom.layer.x + geom.panel.x, geom.layer.y + geom.panel.y, geom.panel.width, geom.panel.height);
        if let Some(layer) = self.top_layer.as_mut() {
            let glass = super::glass::panel_glass(panel, geom.layer, mac_popover::RADIUS * s);
            let _ = layer.show_balloon(Hung::StartEdit, button, Place::of(geom.layer), &self.list_pixels, glass);
        }
        self.list = None;
        self.popover_panel = Some(panel);
        if let Some(edit) = self.start_edit.as_mut() {
            edit.geom = Some(geom);
        }
        true
    }

    /// The pointer is at `(x, y)`: the line there is lit, or the one held goes with it.
    pub(super) fn start_edit_hover(&mut self, x: f32, y: f32) -> bool {
        let Some(edit) = self.start_edit.as_mut() else {
            return false;
        };
        let Some(geom) = edit.geom.as_ref() else {
            return false;
        };
        if let Some(held) = edit.held.as_mut() {
            held.at = y;
            held.moved |= (y - held.from).abs() > PULL * self.scale;
            if held.moved {
                let (of, at) = (held.of, geom.place_at(y - geom.layer.y));
                self.list_dirty = true;
                self.change_sections(|sections| sections.put(of, at));
            }
            return true;
        }
        let part = geom.part_at(x, y);
        if edit.lit != part {
            edit.lit = part;
            self.list_dirty = true;
        }
        geom_holds(self.start_edit.as_ref(), x, y)
    }

    /// The button went down. True when it was the popover's, or on what it hangs from, which then
    /// only closes it.
    pub(super) fn start_edit_press(&mut self, x: f32, y: f32) -> bool {
        let on_button = self.on_start_edit_button(x, y);
        let Some(edit) = self.start_edit.as_mut() else {
            return false;
        };
        let Some(geom) = edit.geom.as_ref().filter(|geom| geom.holds(x, y)) else {
            self.close_start_edit();
            return on_button;
        };
        let part = geom.part_at(x, y);
        (edit.pressed, edit.lit) = (part, part);
        edit.held = part.and_then(|part| if let Part::Section(of) = part { Some(Held { of, from: y, at: y, moved: false }) } else { None });
        self.list_dirty = true;
        true
    }

    /// The button came up. True when it had gone down on the popover.
    pub(super) fn start_edit_release(&mut self, window: &mut MakoAppWindow, x: f32, y: f32) -> bool {
        let Some(edit) = self.start_edit.as_mut() else {
            return false;
        };
        let (pressed, held) = (edit.pressed.take(), edit.held.take());
        let over = edit.geom.as_ref().and_then(|geom| geom.part_at(x, y));
        let Some(pressed) = pressed else {
            return false;
        };
        self.list_dirty = true;
        if held.is_some_and(|held| held.moved) {
            self.settings_changed(window);
        } else if over == Some(pressed) {
            self.start_edit_do(window, pressed);
        }
        true
    }

    /// The pointer was taken away: what was held stays where it got to.
    pub(super) fn start_edit_let_go(&mut self, window: &mut MakoAppWindow) {
        let held = self.start_edit.as_mut().and_then(|edit| {
            edit.pressed = None;
            edit.held.take()
        });
        if held.is_some_and(|held| held.moved) {
            self.list_dirty = true;
            self.settings_changed(window);
        }
    }

    /// A key with the popover open. True when it was the popover's.
    pub(super) fn start_edit_key(&mut self, window: &mut MakoAppWindow, key: u16, mods: WinModifiers) -> bool {
        let Some((edit, rows)) = self.start_edit.as_mut().and_then(|edit| Some(edit.geom.as_ref()?.rows.iter().map(|r| r.0).collect::<Vec<_>>()).map(|rows| (edit, rows))) else {
            return false;
        };
        let now = edit.lit.and_then(|part| rows.iter().position(|p| *p == part));
        let count = rows.len();
        let to = match key {
            vk::ESCAPE => {
                self.close_start_edit();
                self.focus_page(window);
                return true;
            }
            vk::ENTER | vk::SPACE => {
                if let Some(part) = now.map(|n| rows[n]) {
                    self.start_edit_do(window, part);
                }
                return true;
            }
            // With Alt a section goes up or down.
            vk::UP | vk::DOWN if mods.ctrl => {
                if let Some((n, Part::Section(of))) = now.map(|n| (n, rows[n])) {
                    let at = if key == vk::UP { n.saturating_sub(1) } else { (n + 1).min(StartSection::ALL.len() - 1) };
                    self.change_sections(|sections| sections.put(of, at));
                    self.settings_changed(window);
                }
                return true;
            }
            vk::DOWN => now.map_or(0, |n| (n + 1) % count),
            vk::UP => now.map_or(count - 1, |n| (n + count - 1) % count),
            vk::TAB if mods.shift => now.map_or(count - 1, |n| (n + count - 1) % count),
            vk::TAB => now.map_or(0, |n| (n + 1) % count),
            vk::HOME => 0,
            vk::END => count - 1,
            _ => return false,
        };
        edit.lit = Some(rows[to]);
        self.list_dirty = true;
        self.damage.mark(Damage::Chrome);
        true
    }

    fn start_edit_do(&mut self, window: &mut MakoAppWindow, part: Part) {
        let act = match part {
            Part::Image => StartAct::Image(self.settings().start_background == StartBackground::Plain),
            part => part.act(),
        };
        if act == StartAct::Widgets {
            self.close_start_edit();
        }
        self.start_act(window, act);
    }

    pub(super) fn start_act(&mut self, window: &mut MakoAppWindow, act: StartAct) {
        match act {
            StartAct::Turn(of) => {
                self.change_sections(|sections| {
                    sections.show(of, !sections.shows(of));
                    true
                });
                self.settings_changed(window);
            }
            StartAct::Image(on) => {
                self.prefs.settings.start_soft = !on;
                // The picture of the user's own comes back, where there is one.
                let picture = if self.settings().start_picture.is_empty() { StartBackground::Wallpaper } else { StartBackground::Picture };
                self.set_start_background(window, if on { picture } else { StartBackground::Plain });
            }
            StartAct::Desktop => {
                self.prefs.settings.start_soft = true;
                self.set_start_background(window, StartBackground::Wallpaper);
            }
            StartAct::Behind(background) => {
                self.prefs.settings.start_soft = false;
                self.set_start_background(window, background);
            }
            StartAct::Icons(_) | StartAct::Names => {
                self.change_sections(|sections| {
                    match act {
                        StartAct::Icons(step) => sections.favorites.icons = step,
                        _ => sections.favorites.nameless = !sections.favorites.nameless,
                    }
                    true
                });
                self.settings_changed(window);
            }
            StartAct::Widgets => self.arrange(window, Some(Tab::Widgets)),
        }
        self.list_dirty = true;
        self.mark_chrome();
    }

    /// Changes the page's sections, which go to their new places from where they are.
    pub(super) fn change_sections(&mut self, change: impl FnOnce(&mut StartSections) -> bool) {
        if !change(&mut self.prefs.settings.start_sections) {
            return;
        }
        let still = self.reduced_motion();
        self.start_moves = self.surfaces.start.as_ref().filter(|_| !still && self.surface() == Surface::Start).map(|(data, geom)| Moves::from(data, geom));
        // A page that is shorter now is not left scrolled past its end.
        let most = self.start_geom(&self.start_data()).height - self.layout.page.height;
        self.start_scroll = self.start_scroll.min(most.max(0.0));
        self.damage.mark(Damage::Full);
    }

    /// The words at the right of a section's title were pressed.
    pub(super) fn section_words(&mut self, window: &mut MakoAppWindow, hit: PageHit) {
        match hit {
            PageHit::StartMore(of) => {
                self.change_sections(|sections| {
                    sections.turn_whole(of);
                    true
                });
                self.settings_changed(window);
            }
            PageHit::StartHistory => self.run(window, Command::OpenHistory),
            PageHit::StartForget => {
                self.tabs.forget_closed_since(None);
                self.change_sections(|_| true);
                self.persist(window);
            }
            _ => {}
        }
    }

    /// The menu of the page, where nothing is pressed.
    pub(super) fn sections_menu(&self) -> Option<Builder> {
        let (t, set) = (self.strings(), self.settings());
        let mut b = Builder::default();
        for of in set.start_sections.order() {
            b.item_with(name_of(of, t), GlassMenuIcon::None, None, Action::Start(StartAct::Turn(of)), set.start_sections.shows(of), true);
        }
        b.separator();
        b.submenu(t.start_icons_menu, WebIcon::Grid, |b| {
            let shows = &set.start_sections.favorites;
            for (step, name) in Step::ALL.into_iter().zip([t.widget_size_small, t.widget_size_medium, t.widget_size_large]) {
                b.item_with(name, GlassMenuIcon::None, None, Action::Start(StartAct::Icons(step)), shows.icons == step, true);
            }
            b.separator();
            b.item_with(t.option_names, GlassMenuIcon::None, None, Action::Start(StartAct::Names), !shows.nameless, true);
            b.separator();
            let folder = self.start_folder();
            sort_menu(b, t, folder, self.library.favorites_in(folder).is_some_and(|list| list.len() > 1));
        });
        b.submenu(t.page_background, WebIcon::Picture, |b| {
            let soft = set.start_background == StartBackground::Wallpaper && set.start_soft;
            b.item_with(behind_name(StartBackground::Plain, t), GlassMenuIcon::None, None, Action::Start(StartAct::Image(false)), set.start_background == StartBackground::Plain, true);
            for background in PICTURES {
                b.item_with(behind_name(background, t), GlassMenuIcon::None, None, Action::Start(StartAct::Behind(background)), set.start_background == background && !soft, true);
            }
            b.item_with(t.start_soft_row, GlassMenuIcon::None, None, Action::Start(StartAct::Desktop), soft, true);
        });
        b.item(t.start_with_widgets, WebIcon::Sliders, None, Action::Start(StartAct::Widgets));
        Some(b)
    }

    /// The section under the pointer.
    fn section_over(&self) -> Option<StartSection> {
        let (_, geom) = self.surfaces.start.as_ref()?;
        geom.section_under(self.page_hover?)
    }

    /// Whether the page shown has any of Safari's sections, whoever laid it out.
    fn on_sections(&self) -> bool {
        let any = |data: &StartData| data.items.iter().any(|item| matches!(item.view, View::Section(_)));
        self.surface() == Surface::Start && self.surfaces.start.as_ref().is_some_and(|(data, _)| any(data))
    }

    /// Whether anything of Safari's page is on its way.
    pub(super) fn sections_moving(&self) -> bool {
        self.start_moves.is_some() || (self.on_sections() && self.start_links.moving(self.section_over(), self.reduced_motion()))
    }

    pub(super) fn step_sections(&mut self, now: Instant, dt: f32) {
        if self.surface() != Surface::Start {
            self.start_moves = None;
            return;
        }
        if let Some(moves) = &self.start_moves {
            if moves.over(now) {
                self.start_moves = None;
            }
            self.damage.mark(Damage::Full);
        }
        if !self.on_sections() {
            return;
        }
        let (over, still) = (self.section_over(), self.reduced_motion());
        if self.start_links.moving(over, still) {
            self.start_links.step(dt, over, still);
            self.damage.mark(Damage::Redraw);
        }
    }
}

fn geom_holds(edit: Option<&StartEdit>, x: f32, y: f32) -> bool {
    edit.and_then(|edit| edit.geom.as_ref()).is_some_and(|geom| geom.holds(x, y))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUTTON: RectF = RectF { x: 1200.0, y: 860.0, width: 60.0, height: 26.0 };

    fn laid(pictures: bool, s: f32) -> Geom {
        geometry(&StartSections::default(), pictures, 0.0, BUTTON, (1280.0, 906.0), s)
    }

    #[test]
    fn it_hangs_over_its_button_and_stays_in_the_window() {
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            let geom = laid(true, s);
            let panel = RectF::new(geom.layer.x + geom.panel.x, geom.layer.y + geom.panel.y, geom.panel.width, geom.panel.height);
            assert_eq!(panel.bottom(), 860.0 - (OVER * s).round(), "at {s}");
            assert!((panel.center_x() - BUTTON.center_x()).abs() <= 0.5 || panel.right() == 1280.0 - (MARGIN * s).round(), "at {s}");
            assert_eq!(panel.width, (WIDTH * s).round());
            assert!(geom.rows.iter().all(|(_, r)| r.x >= geom.panel.x && r.right() <= geom.panel.right() && r.bottom() <= geom.panel.bottom()));
        }
        // By the window's foot and its edge, with little room.
        let geom = geometry(&StartSections::default(), true, 400.0, RectF::new(10.0, 60.0, 50.0, 26.0), (360.0, 300.0), 1.0);
        assert!(geom.layer.x + geom.panel.x >= MARGIN && geom.layer.y + geom.panel.y >= MARGIN);
    }

    #[test]
    fn every_line_is_pressed_where_it_is() {
        let geom = laid(true, 1.0);
        let parts: Vec<Part> = geom.rows.iter().map(|r| r.0).collect();
        assert_eq!(parts.len(), 5 + 4 + 1);
        assert_eq!(laid(false, 1.0).rows.len(), 5 + 1 + 1, "no pictures to choose from");
        for &(part, r) in &geom.rows {
            assert_eq!(geom.part_at(geom.layer.x + r.center_x(), geom.layer.y + r.center_y()), Some(part));
        }
        assert_eq!(geom.part_at(geom.layer.x + 2.0, geom.layer.y + 2.0), None);
    }

    #[test]
    fn a_section_held_goes_to_the_line_the_pointer_is_on() {
        let geom = laid(false, 1.0);
        let middle = |n: usize| geom.rows[n].1.center_y();
        for n in 0..5 {
            assert_eq!(geom.place_at(middle(n)), n);
        }
        assert_eq!((geom.place_at(0.0), geom.place_at(9999.0)), (0, 4), "no further than the sections go");
    }

    /// The popover in both themes, for the eye:
    /// `MAKO_SETTINGS_SNAPSHOT_DIR=<dir> cargo test -p platform-windows --lib sonari_start_edit_snapshot -- --ignored`
    #[test]
    #[ignore = "writes PNG snapshots for manual review"]
    fn sonari_start_edit_snapshot() {
        use shell_ports::FontSourcePort;
        let dir = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let mut scene = Scene::new(&crate::finder_fonts::Win32FontSource.load_ui_fonts());
        for (name, dark, s) in [("light", false, 1.0f32), ("dark", true, 1.0), ("dark-20", true, 2.0)] {
            let palette = super::super::glass_layer::inks(super::super::material::dress(ThemeTokens::from_appearance(&shell_core::Appearance::default(), dark)));
            let (geom, mut sections) = (laid(true, s), StartSections::default());
            sections.show(StartSection::Reading, false);
            let (w, h) = (geom.layer.width as usize, geom.layer.height as usize);
            let mut pixels = vec![if dark { 0xFF_2C2C30 } else { 0xFF_ECECF0 }; w * h];
            let look = Look { t: shell_core::sonari_strings_in(shell_core::Language::PtBr), palette: &palette, sections: &sections, behind: Some(StartBackground::Wallpaper), lit: Some(geom.rows[1].0), held: None, s };
            scene.draw_start_edit(&mut Canvas::new(&mut pixels, w, h), &geom, &look);
            let rgb: Vec<u8> = pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            std::fs::write(dir.join(format!("start-edit-{name}.png")), crate::test_png::encode_png(w as u32, h as u32, &rgb)).unwrap();
        }
    }

    #[test]
    fn it_is_drawn_whole_in_both_themes() {
        use shell_ports::FontSourcePort;
        let mut scene = Scene::new(&crate::finder_fonts::Win32FontSource.load_ui_fonts());
        for (lang, dark) in shell_core::Language::ALL.into_iter().flat_map(|lang| [(lang, true), (lang, false)]) {
            let t = shell_core::sonari_strings_in(lang);
            let palette = super::super::glass_layer::inks(super::super::material::dress(ThemeTokens::from_appearance(&shell_core::Appearance::default(), dark)));
            let (geom, sections) = (laid(true, 1.0), StartSections::default());
            let (w, h) = (geom.layer.width as usize, geom.layer.height as usize);
            let mut pixels = vec![0u32; w * h];
            let look = Look { t, palette: &palette, sections: &sections, behind: Some(StartBackground::Space), lit: Some(Part::Image), held: None, s: 1.0 };
            scene.draw_start_edit(&mut Canvas::new(&mut pixels, w, h), &geom, &look);
            for (part, r) in &geom.rows {
                let seen = (r.y as usize..r.bottom() as usize).any(|y| (r.x as usize..r.right() as usize).any(|x| pixels[y * w + x] >> 24 > 0x80));
                assert!(seen, "{part:?} in {lang:?}");
            }
        }
    }
}
