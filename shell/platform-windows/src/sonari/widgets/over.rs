//! What is over the Start Page while it is arranged: the lines and the marks of what is chosen, the
//! widgets that are carried, the bar and the panel. It is drawn on each frame over the page as it
//! is kept, and only where it changed.

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::with_alpha;
use mako_ui::cupertino as cup;
use mako_ui::geom::RectF;
use mako_ui::text::FontFace;
use mako_ui::tokens::{ThemeTokens as Palette, Typography};
use mako_ui::widgets::button::{ButtonLook, ButtonVariant, draw_button};
use mako_ui::widgets::segmented::{Segment, draw_segmented_sized};
use mako_ui::widgets::slider::{SliderLook, draw_slider_track_and_knob};
use mako_ui::widgets::switch::{SwitchLook, TRACK_HEIGHT, TRACK_WIDTH, draw_switch};
use mako_ui::widgets::text_field::{SearchFieldLook, TextInputLook, draw_search_field, draw_text_input};
use shell_core::sonari::start::layout::{Align, Guide};
use shell_core::sonari::start::{Kind, Place, WidgetLook};
use shell_core::IconBitmap;

use super::cards::{CORNER, Previews};
use super::draw::{PageLook, ink_of};
use super::gallery;
use super::lens::{Pane, Panes, TAKES};
use super::panel::{BarView, COLORS, Card, PanelHit, PanelView, RADIUS, Row, Shown, Sign, Tab, color_at};
use super::{Item, Laid, Panel, StartData, StartGeom, frame, meet, on_page, scaled, start_geometry};
use crate::glass_plate::{PlateLook, Slab};
use crate::sonari::SonariApp;
use crate::sonari::scene::Scene;
use crate::sonari::start_backdrop::{Piece, slab};
use crate::sonari::start_slide::ShotKey;

/// How far from a widget the grid is seen while it is carried, in DIPs.
const SEEN: f32 = 132.0;
/// The room its marks take round a widget.
const MARKS: f32 = 16.0;

/// Something over the page, in the window's pixels.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::sonari) enum Over {
    /// The grid's points round what is carried: a step apart, one of them at `at`.
    Points { round: RectF, step: f32, at: (f32, f32) },
    /// A widget that is carried, or comes, or goes: the page's `n`th.
    Lifted { n: usize, panel: Panel, item: Box<Item> },
    /// What a widget is marked with, chosen or only under the pointer.
    Marks { rect: RectF, radius: f32, chosen: bool, badge: bool, grip: bool, locked: bool },
    /// Where what is carried lands.
    Slot { rect: RectF, radius: f32 },
    /// A line what is carried was drawn to.
    Line(RectF),
    Choosing(RectF),
    Bar(BarView),
    Panel(Box<PanelView>),
    /// The panel there was before that, on its way out.
    Leaving(Box<PanelView>),
}

/// The rectangle round the two.
fn round(a: RectF, b: RectF) -> RectF {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    RectF::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}

fn grown(rect: RectF, by: f32) -> RectF {
    RectF::new(rect.x - by, rect.y - by, rect.width + by * 2.0, rect.height + by * 2.0)
}

/// A focus ring round `rect`, looked for only by its sides and its corners: a page being arranged has
/// one round each of its widgets, drawn as they move.
fn outline(canvas: &mut Canvas<'_>, rect: RectF, radius: f32, argb: u32, s: f32) {
    let out = 3.0 * s + 3.0;
    // The curve begins before the corner's radius does.
    let turn = (radius * 1.7 + 2.0).min(rect.width.min(rect.height) * 0.5);
    let along = |from: f32, to: f32| {
        let (a, d) = ((from - out).floor(), (to + out).ceil());
        let b = (from + turn).ceil();
        [a, (from + 2.0).ceil(), b, (to - turn).floor().max(b), (to - 2.0).floor(), d]
    };
    let ([x0, near_x, x1, x2, far_x, x3], [y0, near_y, y1, y2, far_y, y3]) = (along(rect.x, rect.right()), along(rect.y, rect.bottom()));
    let corners = [(x0, y0, x1, y1), (x2, y0, x3, y1), (x0, y2, x1, y3), (x2, y2, x3, y3)];
    let sides = [(x1, y0, x2, near_y), (x1, far_y, x2, y3), (x0, y1, near_x, y2), (far_x, y1, x3, y2)];
    for (x0, y0, x1, y1) in corners.into_iter().chain(sides) {
        if x0 < x1 && y0 < y1 {
            let clip = ClipRect::from_rect_f(RectF::new(x0, y0, x1 - x0, y1 - y0)).intersect(canvas.clip);
            canvas.with_clip(clip).focus_ring(rect, radius, argb, s);
        }
    }
}

/// Where the badge that takes a widget away is.
pub(super) fn badge(rect: RectF, s: f32) -> RectF {
    let side = (22.0 * s).round();
    RectF::new((rect.x - 7.0 * s).round(), (rect.y - 7.0 * s).round(), side, side)
}

impl Over {
    /// All the window it is drawn on.
    pub(in crate::sonari) fn covers(&self, s: f32) -> RectF {
        match self {
            Self::Points { round, .. } => *round,
            // All that is seen through it is drawn anew under it.
            Self::Lifted { panel, item, .. } => grown(scaled(panel.rect, item.pop), TAKES * s),
            Self::Marks { rect, .. } => grown(*rect, MARKS * s),
            Self::Line(rect) | Self::Choosing(rect) | Self::Slot { rect, .. } => grown(*rect, 2.0),
            Self::Bar(bar) => grown(bar.rect, TAKES * s),
            Self::Panel(panel) | Self::Leaving(panel) => grown(panel.geom.rect, TAKES * s),
        }
    }

    /// The glass it is on, when it is on some.
    fn piece(&self, s: f32) -> Option<Piece> {
        // Words are read on the bar and the panel as on a menu.
        let menus = |rect: RectF, radius: f32| Piece { rect, radius, look: WidgetLook::default(), over: true };
        match self {
            Self::Lifted { panel, item, .. } => {
                Some(Piece { rect: scaled(panel.rect, item.pop), radius: panel.radius * item.pop, look: item.look, over: true }).filter(|p| p.look.material().is_glass())
            }
            Self::Bar(bar) => Some(menus(bar.rect, (bar.rect.height * 0.5).round())),
            Self::Panel(view) | Self::Leaving(view) => Some(menus(view.geom.rect, (RADIUS * s).round())),
            _ => None,
        }
    }
}

/// Where the window is not as it was, `parts` of the page being drawn again, with `now` over it in
/// place of `was`, and all of it that is drawn for that, at once. What is on glass is drawn again
/// wherever what is behind that is.
pub(in crate::sonari) fn changed(mut parts: Vec<RectF>, was: &[Over], now: &[Over], s: f32) -> (Vec<RectF>, Option<RectF>) {
    let gone = was.iter().filter(|o| !now.contains(o));
    parts.extend(gone.chain(now.iter().filter(|o| !was.contains(o))).map(|o| o.covers(s)));
    let mut on_glass: Vec<RectF> = now.iter().filter(|o| o.piece(s).is_some()).map(|o| o.covers(s)).collect();
    while let Some(n) = on_glass.iter().position(|r| parts.iter().any(|p| meet(*p, *r).is_some())) {
        parts.push(on_glass.swap_remove(n));
    }
    // What lies between them is drawn too, and a glass it reaches with it: one drawn in part would be
    // seen through itself.
    let mut drawn = parts.iter().copied().reduce(round);
    while let Some(n) = on_glass.iter().position(|r| drawn.is_some_and(|all| meet(all, *r).is_some())) {
        drawn = drawn.map(|all| round(all, on_glass.swap_remove(n)));
    }
    (parts, drawn)
}

/// What is on the widgets that are carried: drawn once, and only moved from then on.
#[derive(Default)]
pub(in crate::sonari) struct Carried {
    /// What they were drawn from besides what they show; nothing is kept while that is not known.
    of: Option<ShotKey>,
    made: Vec<Made>,
}

/// One of them alone on a page, and its picture.
struct Made {
    one: StartData,
    /// What was behind it, for its words: whether they are light, and of how much light.
    under: Option<(bool, f32)>,
    picture: IconBitmap,
}

impl Carried {
    /// They are drawn on a page of `key` from now on.
    pub(in crate::sonari) fn is_of(&mut self, key: Option<&ShotKey>) {
        if self.of.as_ref() != key {
            *self = Self { of: key.cloned(), made: Vec::new() };
        }
    }

    /// Lets go of those that `shown` has not.
    fn keep(&mut self, shown: &[Over]) {
        self.made.retain(|made| shown.iter().any(|over| matches!(over, Over::Lifted { item, .. } if item.id == made.one.items[0].id)));
    }

    /// What is on `item`, drawn by `scene` unless it is as it was.
    fn picture(&mut self, scene: &mut Scene, item: &Item, data: &StartData, look: &PageLook<'_>) -> &IconBitmap {
        let one = alone(item, data);
        // Only a date's colours go by how much light there is.
        let under = look.inks.and_then(|inks| inks.get(&item.id)).map(|u| (u.light, if item.kind == Kind::Date { u.level } else { 0.0 }));
        let had = self.of.as_ref().and_then(|_| self.made.iter().position(|made| made.one == one && made.under == under));
        let n = had.unwrap_or_else(|| {
            self.made.retain(|made| made.one.items[0].id != item.id);
            let picture = scene.picture_alone(&one, look);
            self.made.push(Made { one, under, picture });
            self.made.len() - 1
        });
        &self.made[n].picture
    }
}

/// A page with nothing on it but `item`, of the page of `data`, in its middle and at its top.
fn alone(item: &Item, data: &StartData) -> StartData {
    let has = |kind: Kind| item.kind == kind;
    let (w, h) = (item.place.width, item.place.height);
    StartData {
        favorites: if has(Kind::Favorites) { data.favorites.clone() } else { Vec::new() },
        favorites_title: data.favorites_title.clone().filter(|_| has(Kind::Favorites)),
        frequent: if has(Kind::Frequent) { data.frequent.clone() } else { Vec::new() },
        reading: if has(Kind::Reading) { data.reading.clone() } else { Vec::new() },
        closed: if has(Kind::Closed) { data.closed.clone() } else { Vec::new() },
        shortcut: data.shortcut,
        laid: Laid::Exactly,
        items: vec![Item { place: RectF::new(-w * 0.5, 0.0, w, h), pop: 1.0, lifted: false, ..item.clone() }],
        veiled: data.veiled,
        plain: data.plain,
        ..StartData::default()
    }
}

impl SonariApp {
    /// What is over the page as it is now, the page showing `data` laid out as `geom`.
    pub(in crate::sonari) fn overlay(&self, data: &StartData, geom: &StartGeom) -> Vec<Over> {
        let Some(editing) = &self.editing else {
            return Vec::new();
        };
        let (page, s, edit) = (self.layout.page, self.scale, &editing.edit);
        let mut over = Vec::new();
        let on_top = || geom.panels.iter().zip(&data.items).enumerate().filter(|(_, (_, item))| item.lifted);
        let step = edit.page().grid.step();
        if edit.is_carrying()
            && step > 1
            && let Some(round) = on_top().filter(|(_, (_, i))| edit.selected.contains(&i.id)).map(|(_, (p, _))| p.rect).reduce(round)
        {
            // As close as they can be told apart.
            let step = step as f32 * if step < 16 { 2.0 } else { 1.0 } * s;
            over.push(Over::Points { round: grown(round, SEEN * s), step, at: ((page.x + page.width * 0.5).round(), page.y - self.start_scroll.round()) });
        }
        // Where what is carried lands, under it.
        over.extend(on_top().filter_map(|(_, (panel, item))| {
            let Place { x, y, w, h } = edit.slot(item.id)?;
            let rect = on_page(RectF::new(x as f32, y as f32, w as f32, h as f32), page, s, self.start_scroll);
            Some(Over::Slot { rect, radius: panel.radius.min(rect.height * 0.5) })
        }));
        over.extend(on_top().map(|(n, (panel, item))| Over::Lifted { n, panel: *panel, item: Box::new(item.clone()) }));
        if !editing.over {
            let carrying = edit.is_holding() && edit.is_carrying();
            for (panel, item) in geom.panels.iter().zip(&data.items) {
                let chosen = edit.selected.contains(&item.id);
                let hovered = editing.over_widget == Some(item.id) && !edit.is_holding();
                let Some(widget) = edit.page().widget(item.id).filter(|_| chosen || hovered) else {
                    continue;
                };
                let alone = chosen && edit.selected.len() == 1;
                let marked = !carrying && item.pop > 0.9;
                let (rect, radius) = frame(panel, item, s);
                over.push(Over::Marks {
                    rect,
                    radius,
                    chosen,
                    badge: marked && (alone || hovered) && !widget.locked,
                    grip: marked && alone && !widget.locked,
                    locked: marked && widget.locked,
                });
            }
            let at = |x: f32, y: f32, w: f32, h: f32| on_page(RectF::new(x, y, w, h), page, s, self.start_scroll);
            let thin = s.round().max(1.0);
            over.extend(edit.guides.iter().map(|guide| {
                Over::Line(match *guide {
                    Guide::Down { x, from, to } => RectF { width: thin, ..at(x as f32, from as f32, 0.0, (to - from) as f32) },
                    Guide::Across { y, from, to } => RectF { height: thin, ..at(from as f32, y as f32, (to - from) as f32, 0.0) },
                })
            }));
            over.extend(edit.choosing.map(|r| Over::Choosing(at(r.x, r.y, r.width, r.height))));
        }
        // What comes from under the page goes by behind the bar.
        over.extend(editing.leaving_view(page, s).map(|view| Over::Leaving(Box::new(view))));
        if editing.panel_there() {
            over.push(Over::Panel(Box::new(editing.panel_view())));
        }
        if editing.bar_in.value > 0.002 {
            over.push(Over::Bar(editing.bar.clone()));
        }
        over
    }
}

/// Draws `sign` in the middle of `rect`: two bars by a line, or between two.
fn draw_sign(canvas: &mut Canvas<'_>, rect: RectF, sign: Sign, argb: u32, s: f32) {
    let px = |v: f32| (v * s).round();
    let (cx, cy) = (rect.center_x().round(), rect.center_y().round());
    // Drawn as for what goes across, and turned for what goes down.
    let mut bar = |x: f32, y: f32, w: f32, h: f32, turned: bool, soft: bool| {
        let (x, y, w, h) = if turned { (y, x, h, w) } else { (x, y, w, h) };
        let argb = if soft { with_alpha(argb, 0.55) } else { argb };
        canvas.fill_rounded_rect(RectF::new(cx + px(x), cy + px(y), px(w).max(1.0), px(h).max(1.0)), px(1.0), argb);
    };
    match sign {
        Sign::Align(how) => {
            let (place, turned) = match how {
                Align::Left => (0, false),
                Align::Middle => (1, false),
                Align::Right => (2, false),
                Align::Top => (0, true),
                Align::Center => (1, true),
                Align::Bottom => (2, true),
            };
            let line = [-8.0, -0.75, 6.5][place];
            bar(line, -8.0, 1.5, 16.0, turned, false);
            for (y, long) in [(-5.0, 12.0), (1.5, 8.0)] {
                let x = [-5.5, -long * 0.5, 5.5 - long][place];
                bar(x, y, long, 3.5, turned, true);
            }
        }
        Sign::Distribute(across) => {
            for x in [-8.0, 6.5] {
                bar(x, -8.0, 1.5, 16.0, !across, false);
            }
            bar(-2.0, -5.0, 4.0, 10.0, !across, true);
        }
    }
}

impl Scene {
    /// What is on `item` alone, on a picture as large as it is.
    pub(super) fn picture_of(&mut self, item: &Item, data: &StartData, look: &PageLook<'_>) -> IconBitmap {
        self.picture_alone(&alone(item, data), look)
    }

    /// What is on the one widget of `one`.
    fn picture_alone(&mut self, one: &StartData, look: &PageLook<'_>) -> IconBitmap {
        let s = look.scale;
        let place = one.items[0].place;
        let (pw, ph) = ((place.width * s).round().max(1.0), (place.height * s).round().max(1.0));
        let area = RectF::new(0.0, 0.0, pw, ph);
        let geom = start_geometry(area, s, one, 0.0);
        let mut pixels = vec![0u32; pw as usize * ph as usize];
        let mut canvas = Canvas::new(&mut pixels, pw as usize, ph as usize);
        let panel = geom.panels[0];
        self.draw_widget(&mut canvas, &geom, 0, &one.items[0], &panel, one, None, look);
        IconBitmap::new(pw as u32, ph as u32, pixels)
    }

    /// Draws `shown` over a page of `data` laid out as `geom`, its glass with `panes`.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::sonari) fn draw_over(
        &mut self,
        canvas: &mut Canvas<'_>,
        page: RectF,
        (data, geom): (&StartData, &StartGeom),
        (panes, plate): (&mut Panes, &PlateLook),
        look: &PageLook<'_>,
        shown: &[Over],
        previews: &Previews,
        glass: shell_core::GlassProfile,
    ) {
        let s = look.scale;
        let palette = look.palette;
        let mut canvas = canvas.with_clip(ClipRect::from_rect_f(page).intersect(canvas.clip));
        let words = ink_of(WidgetLook::default(), palette, None, s).palette;
        // Without a display or a processor to draw it with, a card of one colour.
        let lay = |canvas: &mut Canvas<'_>, pane: &mut Pane, pieces: &[Piece]| {
            let slabs: Vec<Slab> = pieces.iter().filter_map(|p| slab(p, plate.dark)).collect();
            let laid = pane.lay(canvas, page, plate, &slabs);
            if !laid {
                pieces.iter().for_each(|p| canvas.fill_rounded_rect(p.rect, p.radius, if plate.dark { 0xFF_2C2C2E } else { 0xFF_F2F2F4 }));
            }
        };
        panes.carried.keep(shown);
        // Those carried together have their glass laid at once, up to one that is over another.
        let mut glazed = 0;
        for (at, over) in shown.iter().enumerate() {
            if let Over::Lifted { .. } = over
                && at >= glazed
            {
                let mut pieces: Vec<Piece> = Vec::new();
                let mut taken: Vec<RectF> = Vec::new();
                for other in &shown[at..] {
                    let Over::Lifted { panel, item, .. } = other else {
                        break;
                    };
                    let rect = scaled(panel.rect, item.pop);
                    if taken.iter().any(|r| meet(*r, rect).is_some()) {
                        break;
                    }
                    taken.push(rect);
                    pieces.extend(other.piece(s).filter(|p| canvas.is_visible(p.rect)));
                }
                glazed = at + taken.len();
                if !pieces.is_empty() {
                    lay(&mut canvas, &mut panes.lifted, &pieces);
                }
            }
            if !canvas.is_visible(over.covers(s)) {
                continue;
            }
            match over {
                Over::Points { round, step, at } => {
                    let (cx, cy) = (round.center_x(), round.center_y());
                    let (hw, hh) = (round.width * 0.5, round.height * 0.5);
                    let side = (1.5 * s).round().max(1.0);
                    let first = |from: f32, at: f32| ((from - at) / step).ceil() * step + at;
                    let mut y = first(round.y, at.1);
                    while y < round.bottom() {
                        let mut x = first(round.x, at.0);
                        while x < round.right() {
                            let far = ((x - cx).abs() / hw).max((y - cy).abs() / hh);
                            let on = geom.panels.iter().zip(&data.items).any(|(p, i)| !i.lifted && p.rect.contains(x, y));
                            if !on {
                                let argb = with_alpha(palette.primary, 0.34 * (1.0 - far).clamp(0.0, 0.5) * 2.0);
                                canvas.fill_rect(RectF::new((x - side * 0.5).round(), (y - side * 0.5).round(), side, side), argb);
                            }
                            x += step;
                        }
                        y += step;
                    }
                }
                Over::Lifted { n, panel, item } => {
                    let own = panes.carried.picture(self, item, data, look);
                    let same = (own.width as f32, own.height as f32) == (panel.rect.width, panel.rect.height);
                    if item.pop == 1.0 && !same {
                        // Another size than its own: it would not be sharp.
                        self.draw_widget(&mut canvas, geom, *n, item, panel, data, None, look);
                    } else {
                        canvas.blit_bitmap(own, scaled(panel.rect, item.pop), item.pop.clamp(0.0, 1.0));
                    }
                }
                Over::Marks { rect, radius, chosen, badge: cross, grip, locked } => {
                    let line = if *chosen { palette.blue } else { with_alpha(palette.primary, 0.45) };
                    outline(&mut canvas, grown(*rect, 1.0 * s), radius + s, line, s);
                    if *grip {
                        self.draw_grip(&mut canvas, *rect, *radius, s);
                    }
                    if *cross || *locked {
                        let at = badge(*rect, s);
                        let r = at.width * 0.5;
                        canvas.drop_shadow(at, r, 5.0 * s, 1.0 * s, 0x40_000000);
                        canvas.fill_circle(at.center_x(), at.center_y(), r, if palette.dark { super::super::material::FRAME } else { 0xFF_F4F4F6 });
                        let ink = if palette.dark { 0xFF_FFFFFF } else { 0xD9_000000 };
                        if *locked {
                            let mask = self.glyphs.mask(cup::LOCK_FILL, (11.0 * s).round() as u32);
                            canvas.blit_centered_mask(mask, at.center_x(), at.center_y(), ink);
                        } else {
                            let (w, h) = ((10.0 * s).round(), (2.0 * s).round());
                            canvas.fill_rounded_rect(RectF::new((at.center_x() - w * 0.5).round(), (at.center_y() - h * 0.5).round(), w, h), h * 0.5, ink);
                        }
                    }
                }
                Over::Line(rect) => canvas.fill_rect(*rect, palette.blue),
                Over::Slot { rect, radius } => {
                    canvas.fill_rounded_rect(*rect, *radius, with_alpha(palette.blue, 0.18));
                    outline(&mut canvas, grown(*rect, -3.0 * s), (*radius - 3.0 * s).max(0.0), with_alpha(palette.blue, 0.9), s);
                }
                Over::Choosing(rect) => {
                    canvas.fill_rect(*rect, with_alpha(palette.blue, 0.16));
                    let w = s.round().max(1.0);
                    for side in [
                        RectF { height: w, ..*rect },
                        RectF { y: rect.bottom() - w, height: w, ..*rect },
                        RectF { width: w, ..*rect },
                        RectF { x: rect.right() - w, width: w, ..*rect },
                    ] {
                        canvas.fill_rect(side, with_alpha(palette.blue, 0.8));
                    }
                }
                Over::Bar(bar) => {
                    lay(&mut canvas, &mut panes.bar, over.piece(s).as_slice());
                    self.draw_bar(&mut canvas, bar, &words, s);
                }
                Over::Panel(view) => {
                    lay(&mut canvas, &mut panes.panel, over.piece(s).as_slice());
                    self.draw_panel(&mut canvas, view, look, &words, previews, glass);
                }
                Over::Leaving(view) => {
                    lay(&mut canvas, &mut panes.leaving, over.piece(s).as_slice());
                    self.draw_panel(&mut canvas, view, look, &words, previews, glass);
                }
            }
        }
    }

    /// The mark at a widget's corner that makes it larger or smaller.
    fn draw_grip(&mut self, canvas: &mut Canvas<'_>, rect: RectF, radius: f32, s: f32) {
        let r = radius.max(12.0 * s);
        let (cx, cy) = (rect.right() - r, rect.bottom() - r);
        let (far, half) = (r + 2.5 * s, 2.5 * s);
        let turn = (16.0 * s / far).min(0.7);
        let tip = |angle: f32| (cx + angle.cos() * far, cy + angle.sin() * far);
        let mid = std::f32::consts::FRAC_PI_4;
        let (a, b) = (tip(mid - turn), tip(mid + turn));
        let bounds = RectF::new(b.0.min(a.0) - 8.0 * s, a.1.min(b.1) - 8.0 * s, 0.0, 0.0);
        let bounds = RectF::new(bounds.x, bounds.y, cx + far + 6.0 * s - bounds.x, cy + far + 6.0 * s - bounds.y);
        let off = |x: f32, y: f32| {
            let angle = (y - cy).atan2(x - cx);
            if (angle - mid).abs() <= turn { ((x - cx).hypot(y - cy) - far).abs() - half } else { (x - a.0).hypot(y - a.1).min((x - b.0).hypot(y - b.1)) - half }
        };
        canvas.fill_sdf(bounds, 0x50_000000, |x, y| off(x, y) - s);
        canvas.fill_sdf(bounds, 0xFF_FFFFFF, off);
    }

    fn draw_bar(&mut self, canvas: &mut Canvas<'_>, bar: &BarView, palette: &Palette, s: f32) {
        let size = (Typography::BODY * s).round();
        for (n, button) in bar.buttons.iter().enumerate() {
            let rect = button.rect;
            let r = (rect.height * 0.5).round();
            let last = n + 1 == bar.buttons.len();
            let (hover, pressed) = (bar.hover == Some(n) && button.enabled, bar.pressed == Some(n));
            let mut ink = with_alpha(palette.primary, if button.enabled { 1.0 } else { 0.32 });
            if last {
                canvas.fill_rounded_rect(rect, r, if hover { palette.blue_hover } else { palette.blue });
                ink = 0xFF_FFFFFF;
            } else if button.on || hover {
                canvas.fill_rounded_rect(rect, r, with_alpha(palette.primary, if button.on { 0.16 } else { 0.09 }));
            }
            if pressed {
                canvas.fill_rounded_rect(rect, r, with_alpha(palette.primary, 0.10));
            }
            let mut words = rect;
            if let Some(glyph) = button.glyph {
                let mask = self.glyphs.mask(glyph, (15.0 * s).round() as u32);
                let x = if button.label.is_empty() { rect.center_x() } else { rect.x + 18.0 * s };
                canvas.blit_centered_mask(mask, x, rect.center_y(), ink);
                words = RectF::new(rect.x + 31.0 * s, rect.y, rect.width - 40.0 * s, rect.height);
            }
            if button.label.is_empty() {
                continue;
            }
            // Room is measured; a rounding must not cut a word.
            let words = RectF { width: words.width + 6.0 * s, ..words };
            match button.glyph {
                Some(_) => self.text.draw_text_in_rect(canvas, button.label, words, FontFace::Semibold, size, ink),
                None => self.text.draw_text_centered(canvas, button.label, rect, FontFace::Semibold, size, ink),
            }
        }
    }

    pub(super) fn draw_panel(&mut self, canvas: &mut Canvas<'_>, view: &PanelView, look: &PageLook<'_>, palette: &Palette, previews: &Previews, glass: shell_core::GlassProfile) {
        let (s, geom) = (look.scale, &view.geom);
        let mut canvas = canvas.with_clip(ClipRect::from_rect_f(geom.rect).intersect(canvas.clip));
        if view.tab != Tab::Widgets {
            let size = (Typography::CARD_TITLE * s).round();
            self.text.draw_text_in_rect(&mut canvas, &view.title, geom.title, FontFace::Semibold, size, palette.primary);
        }
        let list = RectF { height: geom.list.height - 6.0 * s, ..geom.list };
        // A card's badge and the ring round it go past its side.
        let round = RectF::new(list.x - 8.0 * s, list.y, list.width + 16.0 * s, list.height);
        let mut inside = canvas.with_clip(ClipRect::from_rect_f(round).intersect(canvas.clip));
        for (n, (row, rect)) in view.rows.iter().zip(&geom.rows).enumerate().skip(geom.aside) {
            if rect.bottom() > list.y && rect.y < list.bottom() && inside.is_visible(*rect) {
                self.draw_row(&mut inside, view, n, row, *rect, look, palette, previews, glass);
            }
        }
        for (n, (row, rect)) in view.rows.iter().zip(&geom.rows).enumerate().take(geom.aside) {
            self.draw_row(&mut canvas, view, n, row, *rect, look, palette, previews, glass);
        }
        let most = (geom.height - geom.list.height).max(0.0);
        if most > 1.0 {
            // Along the side, between its round corners.
            let (top, foot) = ((geom.list.y + 4.0 * s).max(geom.rect.y + RADIUS * s), geom.rect.bottom() - RADIUS * s);
            let track = RectF::new(geom.rect.right() - 7.0 * s, top, 3.0 * s, foot - top);
            let tall = (track.height * track.height / (track.height + most)).max(18.0 * s);
            let y = track.y + (track.height - tall) * (view.scroll / most).clamp(0.0, 1.0);
            canvas.fill_rounded_rect(RectF::new(track.x, y, track.width, tall), track.width * 0.5, with_alpha(palette.primary, 0.30));
        }
        let close = geom.close;
        let r = (close.width * 0.5).round();
        let much = if view.hover == Some(PanelHit::Close) { 0.18 } else { 0.10 };
        canvas.fill_rounded_rect(close, r, with_alpha(palette.primary, much));
        if view.focus == Some(PanelHit::Close) {
            canvas.focus_ring(close, r, with_alpha(palette.blue, 0.75), s);
        }
        let mask = self.glyphs.mask(cup::XMARK, (11.0 * s).round() as u32);
        canvas.blit_centered_mask(mask, close.center_x(), close.center_y(), with_alpha(palette.primary, 0.85));
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_row(&mut self, canvas: &mut Canvas<'_>, view: &PanelView, n: usize, row: &Row, rect: RectF, look: &PageLook<'_>, palette: &Palette, previews: &Previews, glass: shell_core::GlassProfile) {
        let (s, t) = (look.scale, look.strings);
        let is = |hit: Option<PanelHit>, part: usize| hit == Some(PanelHit::Part { row: n, part });
        let ring = with_alpha(palette.blue, 0.75);
        let small = (Typography::FOOTNOTE * s).round();
        let body = (Typography::BODY * s).round();
        let parts = row.parts(rect, s);
        // The name over a control, and what it says at the other end.
        let named = |scene: &mut Self, canvas: &mut Canvas<'_>, name: &str, value: &str| {
            let line = RectF::new(rect.x, rect.y + 3.0 * s, rect.width, 18.0 * s);
            scene.text.draw_text_in_rect(canvas, name, line, FontFace::Regular, small, palette.secondary);
            if !value.is_empty() {
                scene.text.draw_text_right(canvas, value, line, FontFace::Regular, small, palette.primary);
            }
        };
        match row {
            Row::Heading(name) => {
                let line = RectF::new(rect.x, rect.bottom() - 24.0 * s, rect.width, 20.0 * s);
                self.text.draw_text_in_rect(canvas, name, line, FontFace::Semibold, body, palette.primary);
            }
            Row::Fold { name, open, .. } => {
                let well = RectF::new(rect.x - 8.0 * s, rect.y + 2.0 * s, rect.width + 16.0 * s, rect.height - 4.0 * s);
                let r = (8.0 * s).round();
                if is(view.hover, 0) || is(view.pressed, 0) {
                    canvas.fill_rounded_rect(well, r, with_alpha(palette.primary, if is(view.pressed, 0) { 0.13 } else { 0.08 }));
                }
                if is(view.focus, 0) {
                    canvas.focus_ring(well, r, ring, s);
                }
                let words = RectF::new(rect.x, rect.y, rect.width - 20.0 * s, rect.height);
                self.text.draw_text_in_rect(canvas, name, words, FontFace::Semibold, body, palette.primary);
                let mask = self.glyphs.mask(if *open { cup::CHEVRON_DOWN } else { cup::CHEVRON_RIGHT }, (11.0 * s).round() as u32);
                canvas.blit_centered_mask(mask, rect.right() - 7.0 * s, rect.center_y(), palette.secondary);
            }
            Row::Words(lines) => {
                for (k, line) in lines.iter().enumerate() {
                    let at = RectF::new(rect.x, rect.y + (2.0 + 17.0 * k as f32) * s, rect.width + 6.0 * s, 17.0 * s);
                    self.text.draw_text_in_rect(canvas, line, at, FontFace::Regular, small, palette.secondary);
                }
            }
            Row::Search => {
                draw_search_field(
                    canvas,
                    &mut self.text,
                    &mut self.icons,
                    parts[0],
                    &view.search,
                    t.arrange_search,
                    SearchFieldLook { focused: view.searching, ..SearchFieldLook::default() },
                    palette,
                    s,
                );
            }
            Row::Segments { name, names, at, .. } => {
                if !name.is_empty() {
                    named(self, canvas, name, "");
                }
                let segments: Vec<Segment<'_>> = names
                    .iter()
                    .zip(&parts)
                    .enumerate()
                    .map(|(k, (label, &rect))| Segment { rect, label, selected: *at == Some(k), hovered: is(view.hover, k), focused: is(view.focus, k), dimmed: false })
                    .collect();
                let font = if names.len() > 4 { 11.0 } else { 12.0 };
                draw_segmented_sized(canvas, &mut self.text, row.well(rect, s), &segments, font, palette, s);
            }
            Row::Slider { field, name, value, at, steps } => {
                named(self, canvas, name, value);
                let motion = view.knob.filter(|k| k.id == *field);
                draw_slider_track_and_knob(
                    canvas,
                    row.rail(rect, s),
                    SliderLook {
                        fraction: *at as f32 / (steps.saturating_sub(1)).max(1) as f32,
                        morph: motion.map_or(0.0, |m| m.morph),
                        stretch: motion.map_or(0.0, |m| m.stretch),
                        focused: is(view.focus, 0),
                        hovered: is(view.hover, 0),
                        ..SliderLook::default()
                    },
                    glass,
                    palette,
                    s,
                );
            }
            Row::Switch { field, name, on } => {
                let words = RectF::new(rect.x, rect.y, rect.width - (TRACK_WIDTH + 10.0) * s, rect.height);
                self.text.draw_text_in_rect(canvas, name, words, FontFace::Regular, body, palette.primary);
                let (w, h) = ((TRACK_WIDTH * s).round(), (TRACK_HEIGHT * s).round());
                let track = RectF::new(rect.right() - w, (rect.center_y() - h * 0.5).round(), w, h);
                let motion = view.switch.filter(|m| m.control == *field);
                draw_switch(
                    canvas,
                    track,
                    SwitchLook {
                        position: motion.map_or(if *on { 1.0 } else { 0.0 }, |m| m.position),
                        morph: motion.map_or(0.0, |m| m.morph),
                        stretch: motion.map_or(0.0, |m| m.stretch),
                        hovered: is(view.hover, 0),
                        focused: is(view.focus, 0),
                        dimmed: false,
                    },
                    glass,
                    palette,
                    s,
                );
            }
            Row::Colors { name, value, .. } => {
                named(self, canvas, name, "");
                let chosen = color_at(*value);
                for (k, at) in parts.iter().enumerate() {
                    let (x, y, r) = (at.center_x(), at.center_y(), at.width * 0.5);
                    if k == chosen {
                        canvas.focus_ring(*at, r, palette.primary, s);
                    } else if is(view.focus, k) || is(view.hover, k) {
                        canvas.focus_ring(*at, r, if is(view.focus, k) { ring } else { with_alpha(palette.primary, 0.3) }, s);
                    }
                    if k == 0 {
                        // None: a slash across it.
                        canvas.fill_circle(x, y, r, with_alpha(palette.primary, 0.14));
                        let half = 1.0 * s;
                        let bounds = *at;
                        let d = std::f32::consts::FRAC_1_SQRT_2;
                        canvas.fill_sdf(bounds, palette.destructive, |px, py| {
                            let along = (px - x) * d - (py - y) * d;
                            let off = ((px - x) * d + (py - y) * d).abs();
                            (off - half).max(along.abs() - r + 1.0)
                        });
                    } else if let Some(&rgb) = COLORS.get(k - 1) {
                        canvas.fill_circle(x, y, r, 0xFF00_0000 | rgb);
                    } else {
                        let own = value.filter(|_| k == chosen);
                        canvas.fill_circle(x, y, r, own.map_or(with_alpha(palette.primary, 0.14), |rgb| 0xFF00_0000 | rgb));
                        let light = own.is_some_and(|rgb| super::draw::brightness(rgb) > 0.6);
                        let ink = if own.is_none() { palette.primary } else if light { 0xCC_000000 } else { 0xFF_FFFFFF };
                        let mask = self.glyphs.mask(cup::PENCIL, (12.0 * s).round() as u32);
                        canvas.blit_centered_mask(mask, x, y, ink);
                    }
                }
            }
            Row::Text { field, name, value, hint, wrong } => {
                if !name.is_empty() {
                    named(self, canvas, name, "");
                }
                let typed = view.typing.as_ref().filter(|(f, _)| f == field).map(|(_, text)| text);
                let kept;
                let shown = match typed {
                    Some(text) => text,
                    None => {
                        kept = mako_ui::widgets::text_field::TextField::new(value, 2048);
                        &kept
                    }
                };
                let input = TextInputLook { focused: typed.is_some(), invalid: *wrong, ..TextInputLook::default() };
                draw_text_input(canvas, &mut self.text, parts[0], shown, hint, input, palette, s);
                if typed.is_none() && is(view.focus, 0) {
                    canvas.focus_ring(parts[0], 7.0 * s, ring, s);
                }
            }
            Row::Choice { name, value, .. } => {
                let wide = (self.text.measure_width(value, FontFace::Regular, body) + 38.0 * s).min(rect.width * 0.66).round();
                let pill = RectF::new(rect.right() - wide, (rect.center_y() - 14.0 * s).round(), wide, (28.0 * s).round());
                let words = RectF::new(rect.x, rect.y, rect.width - wide - 8.0 * s, rect.height);
                self.text.draw_text_in_rect(canvas, name, words, FontFace::Regular, body, palette.primary);
                let r = (pill.height * 0.5).round();
                canvas.fill_rounded_rect(pill, r, with_alpha(palette.primary, if is(view.hover, 0) { 0.18 } else { 0.11 }));
                if is(view.focus, 0) {
                    canvas.focus_ring(pill, r, ring, s);
                }
                let words = RectF::new(pill.x + 12.0 * s, pill.y, pill.width - 34.0 * s, pill.height);
                self.text.draw_text_in_rect(canvas, value, words, FontFace::Regular, body, palette.primary);
                for (glyph, dy) in [(cup::CHEVRON_UP, -4.0), (cup::CHEVRON_DOWN, 4.0)] {
                    let mask = self.glyphs.mask(glyph, (8.0 * s).round() as u32);
                    canvas.blit_centered_mask(mask, pill.right() - 14.0 * s, pill.center_y() + dy * s, palette.secondary);
                }
            }
            Row::Buttons(buttons) => {
                for (k, (button, &at)) in buttons.iter().zip(&parts).enumerate() {
                    let state = ButtonLook { hovered: is(view.hover, k), pressed: is(view.pressed, k), focused: is(view.focus, k), disabled: !button.enabled };
                    let variant = if button.strong { ButtonVariant::Primary } else { ButtonVariant::Secondary };
                    draw_button(canvas, &mut self.text, at, &button.label, variant, state, glass, palette, s);
                }
            }
            Row::Signs(signs) => {
                for (k, ((sign, enabled), &at)) in signs.iter().zip(&parts).enumerate() {
                    let state = ButtonLook { hovered: is(view.hover, k), pressed: is(view.pressed, k), focused: is(view.focus, k), disabled: !enabled };
                    draw_button(canvas, &mut self.text, at, "", ButtonVariant::Secondary, state, glass, palette, s);
                    draw_sign(canvas, at, *sign, with_alpha(palette.primary, if *enabled { 0.95 } else { 0.35 }), s);
                }
            }
            Row::Line { name, detail, command, remove, on } => {
                if command.is_some() && (is(view.hover, 0) || is(view.pressed, 0)) || *on {
                    canvas.fill_rounded_rect(rect, (8.0 * s).round(), with_alpha(palette.primary, if is(view.hover, 0) && command.is_some() { 0.13 } else { 0.08 }));
                }
                if is(view.focus, 0) {
                    canvas.focus_ring(rect, 8.0 * s, ring, s);
                }
                let wide = rect.width - if remove.is_some() || *on { 46.0 } else { 20.0 } * s;
                let (x, half) = (rect.x + 10.0 * s, rect.height * 0.5);
                if detail.is_empty() {
                    self.text.draw_text_in_rect(canvas, name, RectF::new(x, rect.y, wide, rect.height), FontFace::Regular, body, palette.primary);
                } else {
                    self.text.draw_text_in_rect(canvas, name, RectF::new(x, rect.y + 3.0 * s, wide, half - 2.0 * s), FontFace::Regular, body, palette.primary);
                    self.text.draw_text_in_rect(canvas, detail, RectF::new(x, rect.y + half, wide, half - 4.0 * s), FontFace::Regular, small, palette.secondary);
                }
                if let Some(&at) = parts.get(1) {
                    if is(view.hover, 1) || is(view.focus, 1) {
                        canvas.fill_circle(at.center_x(), at.center_y(), at.width * 0.42, with_alpha(palette.primary, 0.16));
                    }
                    let mask = self.glyphs.mask(cup::XMARK, (10.0 * s).round() as u32);
                    canvas.blit_centered_mask(mask, at.center_x(), at.center_y(), palette.secondary);
                } else if *on {
                    let mask = self.glyphs.mask(cup::CHECKMARK, (12.0 * s).round() as u32);
                    canvas.blit_centered_mask(mask, rect.right() - 16.0 * s, rect.center_y(), palette.blue);
                }
            }
            Row::Group { glyph, name, on, .. } => {
                let r = (8.0 * s).round();
                if *on || is(view.hover, 0) {
                    canvas.fill_rounded_rect(rect, r, with_alpha(palette.primary, if *on { 0.14 } else { 0.07 }));
                }
                if is(view.focus, 0) {
                    canvas.focus_ring(rect, r, ring, s);
                }
                let mask = self.glyphs.mask(*glyph, (14.0 * s).round() as u32);
                canvas.blit_centered_mask(mask, rect.x + 17.0 * s, rect.center_y(), palette.blue);
                let words = RectF::new(rect.x + 33.0 * s, rect.y, rect.width - 37.0 * s, rect.height);
                self.text.draw_text_in_rect(canvas, name, words, FontFace::Regular, body, palette.primary);
            }
            Row::Cards(cards) => {
                for (k, (card, &at)) in cards.iter().zip(&parts).enumerate() {
                    self.draw_card_of(canvas, card, at, (is(view.hover, k), is(view.pressed, k), is(view.focus, k)), look, palette, previews);
                }
            }
        }
    }

    /// Something ready made, over its name.
    #[allow(clippy::too_many_arguments)]
    fn draw_card_of(&mut self, canvas: &mut Canvas<'_>, card: &Card, rect: RectF, (hover, pressed, focus): (bool, bool, bool), look: &PageLook<'_>, palette: &Palette, previews: &Previews) {
        let s = look.scale;
        let (w, h) = gallery::seen(card.shown);
        let at = RectF::new(rect.x + ((rect.width - w * s) * 0.5).round(), rect.y, (w * s).round(), (h * s).round());
        let picture = previews.picture(card.shown);
        if let Some(picture) = picture {
            let much = match (card.there, pressed) {
                (true, _) => 0.4,
                (_, true) => 0.72,
                _ => 1.0,
            };
            canvas.blit_bitmap(picture, RectF { width: picture.width as f32, height: picture.height as f32, ..at }, much);
        }
        let widget = matches!(card.shown, Shown::Widget(..));
        let r = if widget { (16.0 * s).min(at.height * 0.5) } else { CORNER * s };
        if picture.is_none() {
            canvas.fill_rounded_rect(at, r, with_alpha(palette.primary, 0.07));
        }
        if focus || card.on {
            canvas.focus_ring(at, r, with_alpha(palette.blue, if card.on { 1.0 } else { 0.75 }), s);
        } else if hover && !widget && !card.there {
            canvas.focus_ring(at, r, with_alpha(palette.primary, 0.35), s);
        }
        let size = (Typography::FOOTNOTE * s).round();
        // What it is called may be wider than a small one is.
        let by = if widget { 12.0 * s } else { 3.0 * s };
        let name = RectF::new(rect.x - by, at.bottom() + 3.0 * s, rect.width + by * 2.0, 16.0 * s);
        let words = if card.there && hover { look.strings.arrange_on_page } else { card.name };
        let ink = if card.on || hover && !card.there { palette.primary } else { palette.secondary };
        // A long name is written smaller rather than cut.
        let sizes = [1.0, 0.95, 0.9, 0.85, 0.8, 0.75].map(|part| size * part);
        let size = sizes.into_iter().find(|&size| self.text.measure_width(words, FontFace::Regular, size) <= name.width).unwrap_or(size);
        self.text.draw_text_centered(canvas, words, name, FontFace::Regular, size, ink);
        if widget && (card.there || hover) {
            let (x, y) = (at.x + 4.0 * s, at.y + 4.0 * s);
            let (glyph, fill) = if card.there { (cup::CHECKMARK, palette.blue) } else { (cup::PLUS, 0xFF00_0000 | COLORS[3]) };
            canvas.fill_circle(x, y, 9.0 * s, fill);
            let mask = self.glyphs.mask(glyph, (11.0 * s).round() as u32);
            canvas.blit_centered_mask(mask, x, y, 0xFF_FFFFFF);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use shell_core::Appearance;
    use shell_core::i18n::Language;
    use shell_ports::FontSourcePort;

    use super::super::tests::item;
    use super::super::{ClockView, View};
    use super::*;
    use crate::finder_fonts::Win32FontSource;
    use crate::sonari::start_slide::tests::key;

    fn clock(second: u8) -> Item {
        item(1, Kind::Clock, View::Clock { hands: true, now: ClockView { hour: 10, minute: 10, second: Some(second), ..ClockView::default() } })
    }

    fn carried(n: usize, x: f32, y: f32, item: Item) -> Over {
        let rect = RectF::new(x, y, item.place.width, item.place.height);
        Over::Lifted { n, panel: Panel { id: item.id, rect, radius: 23.0, inside: rect, over: 0.0 }, item: Box::new(item) }
    }

    #[test]
    fn a_glass_that_is_reached_is_drawn_whole() {
        let [a, b, c] = [(0, 100.0, 100.0), (1, 600.0, 300.0), (2, 1400.0, 1400.0)].map(|(n, x, y)| carried(n, x, y, clock(n as u8)));
        let all = [a, b.clone(), c];
        // Nothing of theirs changed, but on either side of the second the page did.
        let parts = vec![RectF::new(300.0, 380.0, 40.0, 20.0), RectF::new(1100.0, 400.0, 40.0, 20.0)];
        let (sent, drawn) = changed(parts.clone(), &all, &all, 1.0);
        assert_eq!(sent, parts, "what is on it is as it was");
        let (drawn, whole) = (drawn.expect("there is something to draw"), b.covers(1.0));
        assert_eq!(meet(drawn, whole), Some(whole), "no glass is seen through itself");
        assert_eq!((drawn.x, drawn.right()), (100.0 - TAKES, 1140.0), "nor is that of the first, which that reaches");
        // One that is over what changed is another too.
        let (sent, _) = changed(vec![RectF::new(620.0, 320.0, 9.0, 9.0)], &all, &all, 1.0);
        assert!(sent.contains(&whole));
        assert_eq!(changed(Vec::new(), &all, &all, 1.0), (Vec::new(), None));
    }

    #[test]
    fn a_widget_that_is_carried_is_drawn_once() {
        let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
        let (icons, pictures) = (HashMap::new(), HashMap::new());
        let palette = crate::sonari::material::dress(Palette::from_appearance(&Appearance::default(), true));
        let strings = shell_core::sonari_strings_in(Language::default());
        let look = PageLook { strings, palette: &palette, scale: 1.0, icons: &icons, pictures: &pictures, cover: None, credit: None, inks: None, pressed: None, links: [0.0; 5] };
        let data = StartData::default();
        let moved = |second: u8, x: f32| Item { place: RectF { x, ..clock(second).place }, lifted: true, ..clock(second) };
        let mut kept = Carried::default();
        let mut at = |kept: &mut Carried, item: &Item| {
            let picture = kept.picture(&mut scene, item, &data, &look);
            (picture.bgra_premul.as_ptr(), picture.bgra_premul.clone())
        };
        let key = key(RectF::new(0.0, 0.0, 900.0, 500.0), 1.0, true);
        kept.is_of(Some(&key));
        let (first, drawn) = at(&mut kept, &moved(5, 0.0));
        assert!(drawn.iter().any(|&px| px != 0), "there is a clock on it");
        assert_eq!(at(&mut kept, &moved(5, 300.0)).0, first, "it is only moved");
        let (_, later) = at(&mut kept, &moved(6, 300.0));
        assert!(later != drawn, "a second later its hand is elsewhere");
        assert_eq!(kept.made.len(), 1, "in place of what it was");
        kept.is_of(Some(&key));
        assert_eq!(kept.made.len(), 1);
        kept.keep(&[carried(0, 0.0, 0.0, clock(6))]);
        assert_eq!(kept.made.len(), 1, "it is still there");
        kept.keep(&[]);
        assert!(kept.made.is_empty(), "put down, it is let go of");
        at(&mut kept, &moved(6, 0.0));
        kept.is_of(Some(&ShotKey { icons: 1, ..key }));
        assert!(kept.made.is_empty(), "nor is it kept when what it was drawn from is another");
    }

    #[test]
    fn an_outline_is_a_focus_ring() {
        for (rect, radius, s) in [
            (RectF::new(20.5, 18.0, 164.0, 164.0), 23.0, 1.0),
            (RectF::new(17.0, 21.3, 340.0, 120.0), 60.0, 1.0),
            (RectF::new(24.0, 24.0, 300.0, 300.0), 46.0, 2.0),
            (RectF::new(30.0, 30.0, 12.0, 9.0), 2.0, 1.5),
        ] {
            let drawn = |by_parts: bool| {
                let mut pixels = vec![0xFF_204060u32; 400 * 400];
                let mut canvas = Canvas::new(&mut pixels, 400, 400);
                if by_parts {
                    outline(&mut canvas, rect, radius, 0x90_FFFFFF, s);
                } else {
                    canvas.focus_ring(rect, radius, 0x90_FFFFFF, s);
                }
                pixels
            };
            assert!(drawn(true) == drawn(false), "{rect:?} at {s}");
        }
    }
}
