//! The Start Page being arranged in Sonari's window: the bar over it, the panel beside it, and what
//! their controls, the keys and the menus do to the page. How a page is arranged is [`edit`]'s;
//! what the pointer and the keys come to is [`hands`]'s.
//!
//! [`edit`]: super::edit
//! [`hands`]: super::hands

mod commands;
mod menus;

use std::time::Instant;

use mako_ui::cupertino as cup;
use mako_ui::geom::RectF;
use mako_ui::motion::{DampedSpring, MotionPreference, SmoothScroller, SpringSpec};
use mako_ui::text::FontFace;
use mako_ui::tokens::Typography;
use mako_ui::widgets::slider::KnobPhysics;
use mako_ui::widgets::switch::SwitchPhysics;
use mako_ui::widgets::text_field::TextField;
use shell_core::sonari::favorites::Bookmark;
use shell_core::sonari::start::change::sized;
use shell_core::sonari::start::layout::Bounds;
use shell_core::sonari::start::rates::CURRENCIES;
use shell_core::sonari::start::units::{Measure, unit_of, units_of};
use shell_core::sonari::start::{
    Group, Kind, Material, PageBackground, Place, Size, StartBoard, StartPages, Widget, WidgetId, WidgetKind, WidgetLook, export_page, import_page,
};
use shell_ui::WebIcon;

use super::edit::Edit;
use super::live::{place_of, today};
use super::cards::Previews;
use super::over::Over;
use super::gallery::{self, cards_wide, sheet_geometry, sheet_rect};
use super::panel::{
    BAR, BarButton, BarView, Command, Field, MARGIN, PanelGeom, PanelHit, PanelView, Row, Section, Tab, WIDTH, Whose, bar_rects, beside, panel_geometry, panel_rect, within,
};
use super::rows::{self, EVERY, Told, Value, backgrounds, every_name, measure_name, offered, page_name};
use super::weather::Search;
use super::{Laid, StartData, StartGeom, View, meet, on_page, own_height, sections, start_geometry};
use crate::app_window::{MakoAppWindow, WinCursor};
use crate::sonari::extensions_ui::Pick;
use crate::sonari::menus::{Action, Builder};
use crate::sonari::prefs::{self, Key};
use crate::sonari::{Damage, SonariApp, Surface};

/// Of the bar and the panel as they come and go, and of the panel's place and size.
const COME: SpringSpec = SpringSpec { stiffness: 380.0, zeta: 0.92, pos_eps: 0.001, vel_eps: 0.02 };
const SHAPE: SpringSpec = SpringSpec { stiffness: 520.0, zeta: 1.0, pos_eps: 0.4, vel_eps: 6.0 };
/// The room left under the page's last widget while it is arranged, in DIPs.
pub(super) const ROOM: f32 = 120.0;
/// How long the names of a page can be, and what is written in the panel.
const LONGEST: usize = 200;

/// Something being written in the panel. What it changes goes on until it is done: one step.
pub(super) struct Typing {
    pub field: Field,
    pub text: TextField,
    pub before: StartPages,
}

/// A panel on its way out while another comes: as it was where it stood, and how much of it is seen.
pub(super) struct Leaving {
    view: PanelView,
    seen: DampedSpring,
}

/// Where the options stand: for which widgets, where these were, and the panel's corner then, from the
/// page's middle and its top, in DIPs. They stay there while what they are about does.
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    ids: Vec<WidgetId>,
    of: Place,
    at: (f32, f32),
    /// The page's width then.
    wide: i32,
    /// How far the page was scrolled when they were last placed, their top then, and how tall they were.
    stood: (f32, f32, f32),
}

/// How far from its place a panel is, `seen` so much: the gallery comes from under the page, what the
/// page is from its side, and the options are there or are not.
fn slid(tab: Tab, whole: RectF, page: RectF, seen: f32, s: f32) -> (f32, f32) {
    let out = 1.0 - seen;
    match tab {
        Tab::Widgets => (0.0, (out * (page.bottom() - whole.y + 12.0 * s)).round()),
        Tab::Page => ((out * (WIDTH + MARGIN * 2.0) * s).round(), 0.0),
        Tab::Selected => (0.0, 0.0),
    }
}

/// The Start Page being arranged in the window.
pub(in crate::sonari) struct Editing {
    pub edit: Edit,
    /// It is over, or was only one command of a menu's: what moves gets to its place, and that is
    /// all.
    pub over: bool,
    /// The panel is open, and out of the way of what is carried.
    pub(super) open: bool,
    pub(super) away: bool,
    pub(super) tab: Tab,
    /// What the panel is about, as it is called.
    title: String,
    /// The one there was before it.
    pub(super) leaving: Option<Leaving>,
    /// It is another than in the last frame, or about something else: it is at its place at once.
    fresh: bool,
    spot: Option<Spot>,
    /// The options are held by their name, so far from their corner.
    pub(super) hauled: Option<(f32, f32)>,
    /// How far the page was scrolled when it was last laid out.
    scrolled: f32,
    /// The parts of the panel that are open, and the one just opened, to be brought in sight.
    pub(super) unfolded: Vec<Section>,
    pub(super) reveal: Option<Section>,
    /// How much of the bar and of the panel is on the page.
    pub(super) bar_in: DampedSpring,
    pub(super) panel_in: DampedSpring,
    /// Where the panel's glass is: it gets taller and shorter with what is on it.
    shape: [DampedSpring; 4],
    /// The page it was last laid out on, and its scale.
    laid: (RectF, f32),
    pub(super) rows: Vec<Row>,
    /// So many of the rows are always seen.
    aside: usize,
    /// What the rows say may have changed.
    pub(super) rows_due: bool,
    /// What the widgets show may have changed.
    pub(in crate::sonari) views_due: bool,
    pub(super) geom: PanelGeom,
    pub(super) bar: BarView,
    pub(super) scroll: SmoothScroller,
    pub(super) hover: Option<PanelHit>,
    pub(super) pressed: Option<PanelHit>,
    pub(super) focus: Option<PanelHit>,
    /// The widget under the pointer.
    pub(super) over_widget: Option<WidgetId>,
    pub(super) group: Option<Group>,
    pub(super) card_size: Option<Size>,
    /// What the page had the only one of when the gallery was opened: these come last in it.
    had: Vec<Kind>,
    /// What is looked for in the gallery, and whether it is being written.
    pub(super) search: TextField,
    pub(super) searching: bool,
    pub(super) typing: Option<Typing>,
    /// The pointer chooses words in a field.
    pub(super) wording: bool,
    /// The slider held, and the pages before it was.
    pub(super) slider: Option<(Field, StartPages)>,
    pub(super) knob: KnobPhysics<Field>,
    pub(super) switch: SwitchPhysics<Field>,
    /// Where the pointer is, and that what it holds has yet to follow it there.
    pub(super) pointer: (f32, f32),
    pub(super) drag_due: bool,
    /// Where the pointer last went by with what is carried, and for how long it has been there.
    pub(super) still: ((f32, f32), f32),
    /// How fast the page goes by under what is held at its edge, in pixels a second.
    pub(super) edge: f32,
    pub(super) cursor: WinCursor,
    pub(in crate::sonari) previews: Previews,
    /// What is over the page as last drawn.
    pub(in crate::sonari) shown: Vec<Over>,
    /// How wide the page was when all was brought inside it, and the pages before and after that.
    width: i32,
    fitted: Option<(StartPages, StartPages)>,
}

/// For how long, in seconds, what is carried is over another before that one makes way, and how far
/// the pointer goes, in DIPs, without going on.
const STAYS: f32 = 0.18;
pub(super) const STILL: f32 = 5.0;

impl Editing {
    fn new(edit: Edit, over: bool, width: i32) -> Self {
        Self {
            edit,
            over,
            open: false,
            away: false,
            tab: Tab::default(),
            title: String::new(),
            leaving: None,
            fresh: false,
            spot: None,
            hauled: None,
            scrolled: 0.0,
            unfolded: Vec::new(),
            reveal: None,
            bar_in: DampedSpring::new(0.0, COME),
            panel_in: DampedSpring::new(0.0, COME),
            shape: std::array::from_fn(|_| DampedSpring::new(0.0, SHAPE)),
            laid: (RectF::default(), 0.0),
            rows: Vec::new(),
            aside: 0,
            rows_due: true,
            views_due: true,
            geom: PanelGeom::default(),
            bar: BarView::default(),
            scroll: SmoothScroller::new(),
            hover: None,
            pressed: None,
            focus: None,
            over_widget: None,
            group: None,
            card_size: None,
            had: Vec::new(),
            search: TextField::new("", LONGEST),
            searching: false,
            typing: None,
            wording: false,
            slider: None,
            knob: KnobPhysics::default(),
            switch: SwitchPhysics::default(),
            pointer: (0.0, 0.0),
            drag_due: false,
            still: ((0.0, 0.0), 0.0),
            edge: 0.0,
            cursor: WinCursor::Arrow,
            previews: Previews::default(),
            shown: Vec::new(),
            width,
            fitted: None,
        }
    }

    /// Has `change` done to the pages as they are and as they were, wherever they are kept.
    fn each(&mut self, change: impl FnMut(&mut StartPages)) {
        let Self { edit, typing, slider, fitted, .. } = self;
        let written = typing.iter_mut().map(|t| &mut t.before).chain(slider.iter_mut().map(|s| &mut s.1));
        edit.each(written.chain(fitted.iter_mut().flat_map(|(before, after)| [before, after])), change);
    }

    /// Something of it moves, or is still to be drawn.
    pub(in crate::sonari) fn moving(&self) -> bool {
        self.over || self.sliding() || self.edit.moving() || self.scroll.is_animating() || self.knob.is_moving() || self.switch.is_moving() || self.drag_due || self.edit.is_over() || self.edge != 0.0 || self.previews.due
    }

    fn sliding(&self) -> bool {
        self.bar_in.is_moving() || self.panel_in.is_moving() || self.leaving.is_some() || self.shape.iter().any(DampedSpring::is_moving)
    }

    /// Where the bar and the panel are to be.
    pub(super) fn aim(&mut self) {
        let on = |yes: bool| if yes { 1.0 } else { 0.0 };
        self.bar_in.set_target(on(!self.over));
        let to = on(!self.over && self.open && !self.away);
        // The options are there at once, and gone at once: they are asked for with each click.
        if self.tab == Tab::Selected { self.panel_in.snap(to) } else { self.panel_in.set_target(to) }
    }

    /// The panel goes.
    pub(super) fn shut(&mut self) {
        (self.open, self.focus, self.searching) = (false, None, false);
        self.aim();
    }

    /// What is chosen is no longer what the options are about: they go until it is known what is.
    pub(super) fn shut_options(&mut self) {
        if self.open && self.tab == Tab::Selected && self.spot.as_ref().is_some_and(|spot| spot.ids != self.edit.selected) {
            self.shut();
        }
    }

    /// The panel goes on to be `tab`; the one there is leaves as it came, if it did.
    fn turn(&mut self, tab: Tab, page: RectF, s: f32) {
        if self.tab == tab {
            return;
        }
        // One on its way out comes back from there.
        let back = self.leaving.take_if(|l| l.view.tab == tab).map(|l| l.seen);
        if self.panel_there() && self.tab != Tab::Selected {
            let mut view = PanelView { hover: None, pressed: None, focus: None, searching: false, ..self.panel_view() };
            let (dx, dy) = slid(self.tab, view.geom.rect, page, self.panel_in.value, s);
            view.geom = view.geom.moved(-dx, -dy);
            let mut seen = self.panel_in;
            seen.set_target(0.0);
            self.leaving = Some(Leaving { view, seen });
        }
        self.panel_in = back.unwrap_or_else(|| DampedSpring::new(0.0, COME));
        (self.tab, self.fresh, self.hover, self.pressed) = (tab, true, None, None);
    }

    /// The panel on its way out, where it is by now.
    pub(super) fn leaving_view(&self, page: RectF, s: f32) -> Option<PanelView> {
        let Leaving { view, seen } = self.leaving.as_ref()?;
        let (dx, dy) = slid(view.tab, view.geom.rect, page, seen.value, s);
        Some(PanelView { geom: view.geom.clone().moved(dx, dy), ..view.clone() })
    }

    /// Where the options of what is chosen are on `page`, scrolled by so many pixels. They stand where
    /// they did while that is another size, or elsewhere, unless they came to be over it.
    fn options_rect(&mut self, page: RectF, scroll: f32, s: f32) -> RectF {
        let asked = panel_rect(page, &self.rows, s);
        let board = self.edit.page();
        let chosen = || board.widgets.iter().filter(|w| self.edit.selected.contains(&w.id));
        let Some(of) = chosen().map(|w| w.place).reduce(Place::around) else {
            return asked;
        };
        let on = |p: Place| on_page(RectF::new(p.x as f32, p.y as f32, p.w as f32, p.h as f32), page, s, scroll);
        let (size, wide) = ((asked.width, asked.height), (page.width / s) as i32);
        let middle = (page.x + page.width * 0.5).round();
        let stands = |spot: &Spot| {
            let top = page.y + (spot.at.1 * s).round() - scroll.round();
            RectF::new((middle + spot.at.0 * s).round(), within(page, top, size.1, s), size.0, size.1)
        };
        if let Some(spot) = self.spot.as_mut().filter(|spot| spot.ids == self.edit.selected && spot.wide == wide) {
            // Taller or shorter with what was pressed on them, the rows over it are still where they were.
            let (then, top, tall) = spot.stood;
            if then == scroll && tall != size.1 {
                spot.at.1 = (top - page.y + scroll.round()) / s;
            }
            let at = stands(spot);
            let clear = |of: Place| meet(at, on(of)).is_none();
            if spot.of == of || clear(of) || !clear(spot.of) {
                (spot.of, spot.stood) = (of, (scroll, at.y, size.1));
                return at;
            }
        } else {
            self.fresh = true;
        }
        let others: Vec<RectF> = board.widgets.iter().filter(|w| !self.edit.selected.contains(&w.id)).map(|w| on(w.place)).collect();
        let at = beside(page, on(of), &others, size, s);
        // What holds it on the page is not where it is to be: scrolled, the page takes it along.
        self.spot = Some(Spot { ids: self.edit.selected.clone(), of, at: ((at.x - middle) / s, of.y as f32), wide, stood: (scroll, at.y, size.1) });
        at
    }

    /// The options are taken by their name, to be out of the way of what they hide.
    pub(super) fn take_options(&mut self, x: f32, y: f32) {
        if self.tab == Tab::Selected && self.spot.is_some() && y < self.geom.list.y {
            self.hauled = Some((x - self.geom.rect.x, y - self.geom.rect.y));
        }
    }

    /// And go where the pointer does, all of them on the page.
    pub(super) fn haul_options(&mut self, (x, y): (f32, f32), page: RectF, scroll: f32, s: f32) {
        let (Some((dx, dy)), Some(spot)) = (self.hauled, self.spot.as_mut()) else {
            return;
        };
        let (rect, by) = (self.geom.rect, MARGIN * s);
        let left = (x - dx).min(page.right() - by - rect.width).max(page.x + by);
        let top = within(page, y - dy, rect.height, s);
        spot.at = ((left - (page.x + page.width * 0.5).round()) / s, (top - page.y + scroll.round()) / s);
        self.fresh = true;
    }

    /// Whether the panel is on the page, some of it at least.
    pub(super) fn panel_there(&self) -> bool {
        self.panel_in.value > 0.002
    }

    /// The panel as it is to be drawn.
    pub(super) fn panel_view(&self) -> PanelView {
        PanelView {
            geom: self.geom.clone(),
            rows: self.rows.clone(),
            tab: self.tab,
            title: self.title.clone(),
            scroll: self.scroll.offset(),
            hover: self.hover,
            pressed: self.pressed,
            focus: self.focus,
            search: self.search.clone(),
            searching: self.searching,
            typing: self.typing.as_ref().map(|t| (t.field, t.text.clone())),
            knob: self.knob.motion(),
            switch: self.switch.motion(),
            previews: self.previews.made,
        }
    }

    /// The field that is written in.
    pub(super) fn field(&mut self) -> Option<&mut TextField> {
        match &mut self.typing {
            Some(typing) => Some(&mut typing.text),
            None => self.searching.then_some(&mut self.search),
        }
    }

    /// The row that sets `field`: its last, where a field to write in is under its colours.
    pub(super) fn row_of(&self, field: Field) -> Option<usize> {
        self.rows.iter().rposition(|row| row.field() == Some(field))
    }
}

/// The folders of `these` and of the folders in them, each with how deep it is.
pub(in crate::sonari) fn folders<'a>(these: &'a [Bookmark], deep: usize, found: &mut Vec<(&'a Bookmark, usize)>) {
    for one in these {
        if let Some(items) = &one.items {
            found.push((one, deep));
            folders(items, deep + 1, found);
        }
    }
}

/// Where one of Safari's sections is: in whole DIPs, as a widget of the user's is kept, and to the pixel,
/// as it is shown until it is moved.
#[derive(Clone, Copy, Debug)]
pub(super) struct Own {
    pub id: WidgetId,
    pub place: Place,
    pub exact: RectF,
}

/// Where the sections of `data` are on a page of `area`, laid out as `geom` with nothing scrolled.
pub(super) fn places_of(data: &StartData, geom: &StartGeom, area: RectF, s: f32) -> Vec<Own> {
    let middle = (area.x + area.width * 0.5).round();
    let these = data.items.iter().zip(&geom.panels);
    these
        .map(|(item, panel)| {
            let rect = panel.rect;
            let exact = RectF::new((rect.x - middle) / s, (rect.y - area.y) / s, rect.width / s, rect.height / s);
            let mut place = place_of(rect, area, s);
            place.w = exact.width.round() as i32;
            if let View::Section(view) = &item.view {
                // As tall as it is found to be while it is arranged.
                place.h = sections::own_height(view, item, data, place.w, s);
            }
            Own { id: item.id, place, exact }
        })
        .collect()
}

impl SonariApp {
    /// The Start Page is being arranged, the bar over it.
    pub(in crate::sonari) fn arranging(&self) -> bool {
        self.editing.as_ref().is_some_and(|e| !e.over) && self.surface() == Surface::Start
    }

    /// The Start Page's pages, as they are being arranged when they are.
    pub(in crate::sonari) fn start_pages(&self) -> &StartPages {
        self.editing.as_ref().map_or(&self.prefs.settings.start_pages, |e| &e.edit.pages)
    }

    /// How wide the page is, in DIPs.
    pub(super) fn wide(&self) -> i32 {
        (self.layout.page.width / self.scale) as i32
    }

    /// How far the page in front goes, at this width.
    pub(super) fn bounds(&self) -> Bounds {
        let margin = self.board().map_or(StartBoard::default().margin, |b| b.margin);
        Bounds::of(self.wide(), i32::from(margin))
    }

    /// A point of the window in DIPs from the page's middle and its top.
    pub(super) fn on_board(&self, x: f32, y: f32) -> (f32, f32) {
        let (page, s) = (self.layout.page, self.scale);
        let middle = (page.x + page.width * 0.5).round();
        ((x - middle) / s, (y - page.y + self.start_scroll) / s)
    }

    /// The page Sonari lays out by itself, written as one of the user's: Safari's sections, each a
    /// widget where it is and as it is. Nobody sees it become one.
    fn own_pages(&self) -> (StartPages, Vec<Own>) {
        let data = self.sections_data();
        let (page, s) = (self.layout.page, self.scale);
        let own = places_of(&data, &start_geometry(page, s, &data, 0.0), page, s);
        let widgets = own
            .iter()
            .zip(&data.items)
            .map(|(own, item)| {
                let mut widget = Widget::new(own.id, WidgetKind::new(item.kind, today()), own.place);
                (widget.grows, widget.look.material) = (true, Some(Material::Flat));
                widget.shows.clone_from(&item.shows);
                widget
            })
            .collect();
        (StartPages { pages: vec![StartBoard { widgets, ..StartBoard::default() }], current: 0 }, own)
    }

    /// Begins to arrange the page, with the bar and the panel or, `over`, for one command only.
    fn begin_arranging(&mut self, window: &MakoAppWindow, over: bool) -> bool {
        // A private window leaves nothing behind.
        if self.private || self.surface() != Surface::Start {
            return false;
        }
        if let Some(editing) = &mut self.editing {
            editing.over &= over;
            return true;
        }
        self.end_writing(window);
        // A world clock may be put on it.
        crate::calendar::read_zones_ahead();
        let (page, s) = (self.layout.page, self.scale);
        let (own, exact) = self.own_pages();
        let data = self.start_data();
        let geom = start_geometry(page, s, &data, 0.0);
        let places: Vec<(WidgetId, Place)> = data.items.iter().zip(&geom.panels).map(|(i, p)| (i.id, place_of(p.rect, page, s))).collect();
        let users = self.board().is_some();
        let mut edit = Edit::new(self.settings().start_pages.clone(), own).with_exact(&exact).with_steps(std::mem::take(&mut self.page_steps));
        if users {
            edit.take_places(&places);
        }
        self.page_hover = None;
        self.editing = Some(Editing::new(edit, over, (page.width / s) as i32));
        self.damage.mark(Damage::Full);
        true
    }

    /// Arranges the page, with the panel showing `tab`.
    pub(in crate::sonari) fn arrange(&mut self, window: &mut MakoAppWindow, tab: Option<Tab>) {
        if !self.begin_arranging(window, false) {
            return;
        }
        self.close_favorites_menu();
        self.blur_address();
        window.take_keyboard_focus();
        if let Some(tab) = tab {
            self.show_tab(window, tab);
        }
        self.mark_editing();
    }

    /// Opens the panel at `tab`.
    pub(super) fn show_tab(&mut self, window: &MakoAppWindow, tab: Tab) {
        self.commit_typing(window);
        let (page, s) = (self.layout.page, self.scale);
        let Some(editing) = &mut self.editing else {
            return;
        };
        if editing.tab != tab || !editing.open {
            editing.scroll.jump_to(0.0);
            editing.focus = None;
            editing.had = Kind::ALL.into_iter().filter(|&kind| !editing.edit.page().takes(kind)).collect();
        }
        editing.turn(tab, page, s);
        (editing.open, editing.rows_due) = (true, true);
        editing.aim();
    }

    /// What was chosen can be told its options: they are shown, or are no longer when nothing is.
    pub(super) fn show_options(&mut self, window: &MakoAppWindow) {
        match self.editing.as_ref().map(|e| (e.edit.selected.is_empty(), e.tab)) {
            Some((false, _)) => self.show_tab(window, Tab::Selected),
            Some((true, Tab::Selected)) => self.close_panel(window),
            _ => {}
        }
        self.mark_editing();
    }

    /// The page is as it is wanted.
    pub(in crate::sonari) fn done_arranging(&mut self, window: &MakoAppWindow) {
        self.commit_typing(window);
        let _ = self.with_edit(|edit, shown, _| edit.cancel(shown));
        if let Some(editing) = &mut self.editing {
            editing.over = true;
            (editing.open, editing.away, editing.edge) = (false, false, 0.0);
            (editing.hover, editing.focus, editing.pressed, editing.over_widget) = (None, None, None, None);
            editing.edit.selected.clear();
            editing.aim();
        }
        // The buttons at the page's edge are there again.
        self.damage.mark(Damage::Full);
        self.mark_editing();
    }

    /// Something of what is arranged, or of the panel, is to be drawn again.
    pub(in crate::sonari) fn mark_editing(&mut self) {
        if let Some(editing) = &mut self.editing {
            editing.rows_due = true;
        }
        self.mark_widgets();
    }

    /// Has `act` arrange the page, told what is shown of it and how far it goes.
    pub(super) fn with_edit<R>(&mut self, act: impl FnOnce(&mut Edit, &StartData, Bounds) -> R) -> Option<R> {
        let bounds = self.bounds();
        let shown = self.surfaces.start.take();
        let nothing = StartData::default();
        let did = self.editing.as_mut().map(|e| act(&mut e.edit, shown.as_ref().map_or(&nothing, |s| &s.0), bounds));
        self.surfaces.start = shown;
        did
    }

    /// The pages were arranged: they are kept, when that changed them, and shown.
    pub(super) fn arranged(&mut self, window: &MakoAppWindow, changed: bool) {
        self.regrow();
        if let Some(editing) = self.editing.as_ref().filter(|_| changed) {
            self.prefs.settings.start_pages = editing.edit.written();
            self.pages_dirty = true;
            self.persist(window);
        }
        self.mark_editing();
    }

    /// Widgets that are as tall as what they list are made so.
    fn regrow(&mut self) {
        let Some(editing) = self.editing.as_ref().filter(|e| !e.edit.is_holding()) else {
            return;
        };
        let growing: Vec<(WidgetId, i32)> = editing.edit.page().widgets.iter().filter(|w| w.grows).map(|w| (w.id, w.place.w)).collect();
        if growing.is_empty() {
            return;
        }
        let (data, s) = (self.start_data(), self.scale);
        let tall: Vec<(WidgetId, i32)> = growing
            .into_iter()
            .filter_map(|(id, wide)| {
                let item = data.items.iter().find(|i| i.id == id)?;
                let own = own_height(item, &data, wide, s);
                Some((id, sized(item.kind, Place::new(0, 0, wide, own)).h))
            })
            .collect();
        let _ = self.with_edit(|edit, shown, bounds| edit.grow(&tall, bounds, shown));
    }

    /// The page is as wide as it was, or all is brought inside it; from what was there before the
    /// last time that was done, so that a sidebar that comes and goes leaves all as it was.
    fn refit(&mut self, shown: &StartData) {
        let wide = self.wide();
        if self.transitions.moving() {
            return;
        }
        let Some(editing) = self.editing.as_mut().filter(|e| e.width != wide && !e.edit.is_holding()) else {
            return;
        };
        editing.width = wide;
        // Nobody arranged it yet: it is laid out for this width, as it would be if it were not taken up.
        if editing.edit.is_own() {
            let (own, exact) = self.own_pages();
            if let Some(editing) = &mut self.editing {
                editing.edit.renew(own, &exact);
            }
            return;
        }
        let before = match editing.fitted.take() {
            Some((before, after)) if after == editing.edit.pages => before,
            _ => editing.edit.pages.clone(),
        };
        editing.edit.pages.clone_from(&before);
        editing.edit.refit(wide, shown);
        editing.fitted = Some((before, editing.edit.pages.clone()));
    }

    /// Has `data` show the page as it is being arranged, and lays out what is over it.
    pub(in crate::sonari) fn rearrange(&mut self, data: &mut StartData) {
        self.refit(data);
        let changed = self.editing.as_mut().is_some_and(|e| std::mem::take(&mut e.views_due));
        let Some(editing) = &self.editing else {
            return;
        };
        let page = editing.edit.page();
        // What they show takes longer to work out than where they are.
        let mut had = if changed { Vec::new() } else { std::mem::take(&mut data.items) };
        let items = page.widgets.iter().map(|w| {
            let n = had.iter().position(|i| i.id == w.id && i.kind == w.kind.kind() && i.shows == w.shows && i.look.material() == w.look.over(page.look).material());
            self.item_with(w, page.look, n.map(|n| had.swap_remove(n).view))
        });
        data.items = items.collect();
        data.laid = Laid::Exactly;
        let pages = &editing.edit.pages;
        data.pages = (pages.pages.len() > 1).then_some((pages.current, pages.pages.len()));
        editing.edit.arrange(data);
        self.lay_over(data);
    }

    /// Lays the bar and the panel out, with what they say now.
    pub(in crate::sonari) fn lay_over(&mut self, data: &StartData) {
        let background = self.background_now();
        let (page, s, t, lang) = (self.layout.page, self.scale, self.strings(), self.lang);
        let folder = match self.editing.as_ref().and_then(|e| e.edit.chosen()).map(|w| &w.kind) {
            Some(WidgetKind::Folder { folder }) => self.library.favorite(*folder).map_or_else(|| t.ext_choose.to_string(), Bookmark::label),
            _ => String::new(),
        };
        let size = (Typography::BODY * s).round();
        let mut buttons = self.bar_buttons(size);
        let widths: Vec<f32> = buttons.iter().map(|b| b.1).collect();
        let glyphs: Vec<bool> = buttons.iter().map(|b| b.0.glyph.is_some()).collect();
        let (bar, rects) = bar_rects(page, &widths, &glyphs, s);
        let by = 8.0 * s;
        let scroll = self.start_scroll;
        let Some(editing) = &mut self.editing else {
            return;
        };
        // What the options were about is gone, or nobody's now.
        if editing.open && editing.tab == Tab::Selected && editing.edit.selected.is_empty() {
            editing.typing = None;
            editing.shut();
        }
        // On its way out it says what it said.
        if std::mem::take(&mut editing.rows_due) && !editing.over && editing.open {
            let told = Told {
                t,
                lang,
                today: today(),
                edit: &editing.edit,
                background,
                folder,
                weather: &self.live.weather.search,
                typing: editing.typing.as_ref().map(|t| (t.field, t.text.text())),
                search: editing.search.text(),
                group: editing.group,
                size: editing.card_size,
                had: &editing.had,
                unfolded: &editing.unfolded,
                own: prefs::own_names(&self.prefs.settings, t),
                as_new: self.prefs.settings.start_is_new(),
            };
            let (scene, wide, size) = (&mut self.scene, (WIDTH - 34.0) * s, (Typography::FOOTNOTE * s).round());
            let cards = cards_wide(sheet_rect(page, s), s);
            let (rows, aside) = told.rows(editing.tab, cards, &mut |text| scene.wrapped(text, wide, size, FontFace::Regular));
            let title = told.title(editing.tab);
            (editing.rows, editing.aside, editing.title) = (rows, aside, title);
        }
        let sheet = editing.tab == Tab::Widgets;
        // What ends over the bar.
        let over_bar = RectF { height: page.height - (BAR + MARGIN) * s, ..page };
        let whole = match editing.tab {
            Tab::Widgets => sheet_rect(page, s),
            Tab::Page => {
                let rect = panel_rect(page, &editing.rows, s);
                if bar.right() + by <= rect.x { rect } else { panel_rect(over_bar, &editing.rows, s) }
            }
            Tab::Selected => editing.options_rect(over_bar, scroll, s),
        };
        let still = std::mem::take(&mut editing.fresh) || !editing.panel_there() || editing.laid != (page, s);
        // The options go with the page under them.
        let went = editing.tab == Tab::Selected && editing.scrolled != scroll;
        (editing.laid, editing.scrolled) = ((page, s), scroll);
        for (n, (spring, to)) in editing.shape.iter_mut().zip([whole.x, whole.y, whole.width, whole.height]).enumerate() {
            if still || went && n < 2 {
                spring.snap(to);
            } else {
                spring.set_target(to);
            }
        }
        let (dx, dy) = slid(editing.tab, whole, page, editing.panel_in.value, s);
        // It goes elsewhere whole. Of another height, what is on it has its place at once, and its glass
        // comes to be round that.
        let [x, y, w, h] = editing.shape.each_ref().map(|spring| spring.value.round());
        let rect = RectF { x: x + dx, y: y + dy, ..whole };
        let laid = |editing: &Editing, scroll: f32| {
            if sheet { sheet_geometry(rect, &editing.rows, editing.aside, scroll, s) } else { panel_geometry(rect, &editing.rows, scroll, s) }
        };
        let geom = laid(editing, 0.0);
        editing.scroll.set_bounds(geom.height, geom.list.height);
        if let Some(section) = editing.reveal.take()
            && let Some(at) = editing.rows.iter().position(|row| matches!(row, Row::Fold { section: one, .. } if *one == section))
        {
            // Its name and as much of what is in it as can be seen.
            let next = (at + 1..editing.rows.len()).find(|&n| matches!(editing.rows[n], Row::Fold { .. })).unwrap_or(editing.rows.len());
            let (top, foot) = (geom.rows[at].y - geom.list.y, geom.rows[next - 1].bottom() - geom.list.y + 8.0 * s);
            editing.scroll.ensure_visible(top, foot.min(top + geom.list.height), geom.list.height);
        }
        editing.geom = laid(editing, editing.scroll.offset().round());
        editing.geom.rect = RectF::new(rect.x, rect.y, w, h);
        // The bar, from under the page.
        let down = ((1.0 - editing.bar_in.value) * (page.bottom() - bar.y + 12.0 * s)).round();
        for ((button, _), rect) in buttons.iter_mut().zip(rects) {
            button.rect = RectF { y: rect.y + down, ..rect };
        }
        editing.bar.rect = RectF { y: bar.y + down, ..bar };
        editing.bar.buttons = buttons.into_iter().map(|b| b.0).collect();
        self.picture_cards(data);
    }

    /// The bar's buttons, each with how wide its words are.
    fn bar_buttons(&mut self, size: f32) -> Vec<(BarButton, f32)> {
        let t = self.strings();
        let Some(editing) = &self.editing else {
            return Vec::new();
        };
        let open = |tab: Tab| editing.open && editing.tab == tab;
        let button = |glyph: Option<char>, label: &'static str, command: Command, enabled: bool, on: bool| BarButton { rect: RectF::default(), glyph, label, command, enabled, on };
        let these = [
            button(Some(cup::PLUS), t.arrange_widgets, Command::Show(Tab::Widgets), true, open(Tab::Widgets)),
            button(Some(cup::SLIDER_HORIZONTAL_3), t.arrange_page, Command::Show(Tab::Page), true, open(Tab::Page)),
            button(Some(cup::ARROW_UTURN_LEFT), "", Command::Undo, editing.edit.can_undo(), false),
            button(Some(cup::ARROW_UTURN_RIGHT), "", Command::Redo, editing.edit.can_redo(), false),
            button(None, t.arrange_done, Command::Done, true, true),
        ];
        let text = &mut self.scene.text;
        these.into_iter().map(|b| if b.label.is_empty() { (b, 0.0) } else { let wide = text.measure_width(b.label, FontFace::Semibold, size); (b, wide) }).collect()
    }

    /// One frame of what moves while the page is arranged.
    pub(in crate::sonari) fn step_editing(&mut self, dt: f32, now: Instant) {
        if !self.editing.as_ref().is_some_and(Editing::moving) {
            return;
        }
        let reduced = self.reduced_motion();
        let (motion, scale) = (MotionPreference::from_reduced(reduced), self.scale);
        self.pull_page(dt);
        if let Some(editing) = self.editing.as_mut().filter(|e| e.edit.is_over()) {
            editing.still.1 += dt;
            if editing.still.1 >= STAYS {
                editing.edit.stay(true);
                editing.drag_due = true;
            }
        }
        if self.editing.as_mut().is_some_and(|e| std::mem::take(&mut e.drag_due)) {
            self.carry();
        }
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.edit.step(dt, motion);
        for spring in [&mut editing.bar_in, &mut editing.panel_in].into_iter().chain(&mut editing.shape) {
            spring.step_with_motion(dt, motion);
        }
        if let Some(leaving) = &mut editing.leaving {
            leaving.seen.step_with_motion(dt, motion);
            if !leaving.seen.is_moving() || leaving.seen.value <= 0.002 {
                editing.leaving = None;
            }
        }
        editing.scroll.set_reduced_motion(reduced);
        editing.scroll.step(dt);
        editing.knob.step(now, editing.slider.as_ref().map(|s| s.0), scale);
        let on = editing.switch.control.and_then(|field| {
            editing.rows.iter().find_map(|row| match row {
                Row::Switch { field: f, on, .. } if *f == field => Some(*on),
                _ => None,
            })
        });
        editing.switch.step(now, on);
        if editing.over && !editing.sliding() && !editing.edit.moving() {
            self.stop_arranging();
            return;
        }
        self.mark_moved();
    }

    /// The page is no longer arranged, all being in its place.
    pub(in crate::sonari) fn stop_arranging(&mut self) {
        self.start_panes = super::lens::Panes::default();
        if let Some(editing) = self.editing.take() {
            self.page_steps = editing.edit.into_steps();
            self.start_due = true;
            self.damage.mark(Damage::Full);
        }
    }

    /// How much of the page's foot the gallery is over, in pixels.
    pub(super) fn taken_below(&self) -> f32 {
        let (page, s) = (self.layout.page, self.scale);
        let open = self.editing.as_ref().is_some_and(|e| e.open && !e.over && e.tab == Tab::Widgets);
        if open { page.bottom() - sheet_rect(page, s).y - (BAR + MARGIN) * s } else { 0.0 }
    }

    pub(super) fn close_panel(&mut self, window: &MakoAppWindow) {
        self.commit_typing(window);
        if let Some(editing) = &mut self.editing {
            editing.shut();
        }
        self.mark_editing();
    }

    /// Changes something of the pages wherever they are: those kept, those being arranged, and as
    /// they were before what can be undone.
    pub(in crate::sonari) fn each_pages(&mut self, mut change: impl FnMut(&mut StartPages)) {
        change(&mut self.prefs.settings.start_pages);
        match &mut self.editing {
            Some(editing) => editing.each(change),
            None => self.page_steps.each(change),
        }
    }

    /// Whether something done to the pages can be undone (or done again), arranging them or not.
    pub(super) fn can_step_pages(&self, back: bool) -> bool {
        let steps = |undo: bool, redo: bool| if back { undo } else { redo };
        !self.private
            && match &self.editing {
                Some(editing) => steps(editing.edit.can_undo(), editing.edit.can_redo()),
                None => steps(self.page_steps.can_undo(), self.page_steps.can_redo()),
            }
    }

    /// The pages were changed elsewhere: they are shown as they are now.
    pub(in crate::sonari) fn pages_came(&mut self) {
        let _ = self.with_edit(|edit, shown, _| edit.came(shown));
        self.mark_editing();
        self.damage.mark(Damage::Full);
    }

    /// What widget `id` of the page shown is, whoever laid it out.
    pub(super) fn widget_kind(&self, id: WidgetId) -> Option<Kind> {
        self.surfaces.start.as_ref()?.0.items.iter().find(|i| i.id == id).map(|i| i.kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: RectF = RectF { x: 0.0, y: 80.0, width: 1400.0, height: 740.0 };

    /// A page with notes at `places`, the first of them chosen, and a panel of some height for it.
    fn arranged(places: &[(i32, i32, i32, i32)]) -> Editing {
        let note = |(n, &(x, y, w, h)): (usize, &(i32, i32, i32, i32))| Widget::new(n as u64 + 1, WidgetKind::new(Kind::Note, today()), Place::new(x, y, w, h));
        let page = StartBoard { widgets: places.iter().enumerate().map(note).collect(), ..StartBoard::default() };
        let mut editing = Editing::new(Edit::new(StartPages { pages: vec![page], current: 0 }, StartPages::default()), false, 1400);
        editing.rows = vec![Row::Heading(String::new()); 10];
        editing.edit.selected = vec![1];
        editing
    }

    fn put(editing: &mut Editing, x: i32, y: i32, w: i32, h: i32) -> RectF {
        editing.edit.page_mut().widget_mut(1).unwrap().place = Place::new(x, y, w, h);
        on_page(RectF::new(x as f32, y as f32, w as f32, h as f32), PAGE, 1.0, 0.0)
    }

    #[test]
    fn the_options_stand_still_while_what_they_are_about_changes() {
        let mut editing = arranged(&[(-82, 100, 164, 164), (420, 100, 164, 164)]);
        let first = editing.options_rect(PAGE, 0.0, 1.0);
        assert!(editing.fresh && first.right() < 618.0 && first.y == 180.0, "beside it: {first:?}");
        // Made larger from the options: they are still under the pointer.
        put(&mut editing, -82, 100, 344, 344);
        editing.fresh = false;
        assert_eq!((editing.options_rect(PAGE, 0.0, 1.0), editing.fresh), (first, false));
        // Scrolled, they go with it as long as all of them is on the page.
        assert_eq!(editing.options_rect(PAGE, 40.0, 1.0).y, first.y - 40.0);
        assert_eq!(editing.options_rect(PAGE, 900.0, 1.0).y, PAGE.y + MARGIN);
        assert_eq!(editing.options_rect(PAGE, 0.0, 1.0), first);
        // Moved under them, it is not hidden by them.
        let under = put(&mut editing, -300, 100, 164, 164);
        assert!(meet(first, under).is_some());
        let moved = editing.options_rect(PAGE, 0.0, 1.0);
        assert!(meet(moved, under).is_none() && !editing.fresh, "{moved:?}");
        // Another has its own, at once where they are.
        editing.edit.selected = vec![2];
        let other = editing.options_rect(PAGE, 0.0, 1.0);
        assert!(editing.fresh && meet(other, on_page(RectF::new(420.0, 100.0, 164.0, 164.0), PAGE, 1.0, 0.0)).is_none());
        // Taken by their name they go where they are put, and no further than the page.
        editing.tab = Tab::Selected;
        editing.geom.rect = other;
        editing.geom.list = RectF { y: other.y + 40.0, ..other };
        editing.take_options(other.x + 30.0, other.y + 60.0);
        assert!(editing.hauled.is_none(), "not by what is on them");
        editing.take_options(other.x + 30.0, other.y + 10.0);
        editing.haul_options((PAGE.x + 430.0, PAGE.y + 90.0), PAGE, 0.0, 1.0);
        let put = editing.options_rect(PAGE, 0.0, 1.0);
        assert_eq!((put.x, put.y), (PAGE.x + 400.0, PAGE.y + 80.0));
        editing.haul_options((PAGE.x - 900.0, PAGE.y + 9000.0), PAGE, 0.0, 1.0);
        let put = editing.options_rect(PAGE, 0.0, 1.0);
        assert_eq!((put.x, put.bottom()), (PAGE.x + MARGIN, PAGE.bottom() - MARGIN));
    }

    #[test]
    fn options_that_get_shorter_keep_their_rows_under_the_pointer() {
        let mut editing = arranged(&[(-82, 100, 164, 164)]);
        editing.rows = vec![Row::Heading(String::new()); 40];
        let tall = editing.options_rect(PAGE, 0.0, 1.0);
        assert_eq!(tall.y, PAGE.y + MARGIN, "as high as they have to be");
        editing.rows.truncate(8);
        let short = editing.options_rect(PAGE, 0.0, 1.0);
        assert!(short.height < tall.height && (short.x, short.y) == (tall.x, tall.y), "{short:?}");
        // And taller again, or with the page scrolled and back.
        editing.rows = vec![Row::Heading(String::new()); 40];
        assert_eq!(editing.options_rect(PAGE, 0.0, 1.0), tall);
        editing.rows.truncate(8);
        let _ = editing.options_rect(PAGE, 30.0, 1.0);
        assert_eq!(editing.options_rect(PAGE, 0.0, 1.0), short);
    }

    #[test]
    fn a_panel_leaves_as_it_came_and_the_options_are_there_at_once() {
        let mut editing = arranged(&[(-82, 100, 164, 164)]);
        (editing.open, editing.geom.rect) = (true, RectF::new(200.0, 320.0, 1000.0, 400.0));
        editing.aim();
        assert!(editing.panel_in.value == 0.0 && editing.sliding(), "the gallery slides in");
        editing.panel_in.snap(1.0);
        editing.turn(Tab::Selected, PAGE, 1.0);
        editing.aim();
        assert!(editing.panel_in.value == 1.0 && editing.fresh && editing.moving());
        assert_eq!(editing.leaving_view(PAGE, 1.0).map(|view| (view.tab, view.geom.rect.y)), Some((Tab::Widgets, 320.0)));
        // Asked for again on its way out, it comes back from there; the options are just gone.
        editing.leaving.as_mut().unwrap().seen.snap(0.6);
        assert!(editing.leaving_view(PAGE, 1.0).unwrap().geom.rect.y > 320.0);
        editing.turn(Tab::Widgets, PAGE, 1.0);
        editing.aim();
        assert!(editing.panel_in.value == 0.6 && editing.panel_in.is_moving() && editing.leaving.is_none());
        // Chosen anew, something else is not what the options are about.
        editing.turn(Tab::Selected, PAGE, 1.0);
        editing.aim();
        let _ = editing.options_rect(PAGE, 0.0, 1.0);
        editing.shut_options();
        assert!(editing.open && editing.panel_there());
        editing.edit.selected.clear();
        editing.shut_options();
        assert!(!editing.open && !editing.panel_there());
    }
}
