//! Lines put in another order by hand where they are: what there is to do, habits, the cities of a world
//! clock and the Reading List. The one dragged goes with the pointer over the others, which make room
//! for it at once, and stays in its list; a page of the Reading List taken out of it goes on as a link.

use std::collections::HashMap;

use mako_ui::canvas::Canvas;
use mako_ui::geom::{RectF, inset_rect};
use shell_core::sonari::start::{Kind, WidgetKind};

use super::{Part, StartGeom, start_geometry};
use crate::app_window::MakoAppWindow;
use crate::sonari::pages::{PageHit, Section};
use crate::sonari::scene::Scene;
use crate::sonari::{SonariApp, Surface};

/// How far the pointer goes before what it holds does, and how far out of its list before a page leaves
/// it, in DIPs.
const SLACK: f32 = 5.0;
const OUT: f32 = 36.0;
/// How near the top or the foot of a list that goes on it scrolls, and how fast, in DIPs.
const EDGE: f32 = 26.0;
const PULL: f32 = 420.0;
/// How much of its way a line has left after a second, by its logarithm.
const SETTLES: f32 = 17.0;

/// A line held, or on its way to its place once it was let go.
pub(in crate::sonari) struct LineDrag {
    hit: PageHit,
    /// Its number, and that of the line whose place it has.
    from: usize,
    to: usize,
    /// It is written on when it is only pressed: with the Shift key, or twice.
    writes: Option<(bool, bool)>,
    start: (f32, f32),
    at: (f32, f32),
    /// Where on it it was taken, and how far from its place it is.
    grab: (f32, f32),
    shift: (f32, f32),
    moved: bool,
    landed: bool,
    /// How far each line still is from its place, by its number.
    off: HashMap<usize, (f32, f32)>,
    /// How much the list is pulled up or down, held near one of its ends.
    pull: f32,
}

/// The number of the line `hit` is of, when it is of a list that is put in order on the page.
fn line_of(hit: PageHit) -> Option<usize> {
    match hit {
        PageHit::Widget(_, Part::Row(n) | Part::Tick(n) | Part::Drop(n)) | PageHit::Start(Section::Reading, n) => Some(n),
        _ => None,
    }
}

fn is_line(hit: PageHit) -> bool {
    matches!(hit, PageHit::Widget(_, Part::Row(_)) | PageHit::Start(Section::Reading, _))
}

/// The `hit` of line `n` in the list of another.
fn renumbered(hit: PageHit, n: usize) -> PageHit {
    match hit {
        PageHit::Widget(id, _) => PageHit::Widget(id, Part::Row(n)),
        PageHit::Start(section, _) => PageHit::Start(section, n),
        other => other,
    }
}

/// The place the `n`th of a list has once its `from`th is put `to`th.
fn place_of(n: usize, from: usize, to: usize) -> usize {
    if n == from {
        to
    } else if (from + 1..=to).contains(&n) {
        n - 1
    } else if (to..from).contains(&n) {
        n + 1
    } else {
        n
    }
}

/// The lines of the list that `hit` is in, where they rest: the number of each and its place.
fn lines(geom: &StartGeom, hit: PageHit) -> (Option<usize>, Vec<(usize, RectF)>) {
    let panel = geom.spots.iter().find(|spot| spot.hit == hit).map(|spot| spot.panel);
    let own = geom.spots.iter().filter(|spot| Some(spot.panel) == panel && is_line(spot.hit));
    (panel, own.filter_map(|spot| Some((line_of(spot.hit)?, spot.rect))).collect())
}

fn index(lines: &[(usize, RectF)], number: usize) -> Option<usize> {
    lines.iter().position(|line| line.0 == number)
}

impl LineDrag {
    fn new(hit: PageHit, n: usize, rect: RectF, at: (f32, f32), writes: Option<(bool, bool)>) -> Self {
        Self { hit, from: n, to: n, writes, start: at, at, grab: (at.0 - rect.x, at.1 - rect.y), shift: (0.0, 0.0), moved: false, landed: false, off: HashMap::new(), pull: 0.0 }
    }

    pub(in crate::sonari) fn moving(&self) -> bool {
        self.moved && (self.pull != 0.0 || !self.off.is_empty() || self.landed)
    }

    /// Where the one held is, with the pointer where it is: no further than its list goes.
    fn held(&self, lines: &[(usize, RectF)]) -> Option<RectF> {
        let own = lines[index(lines, self.from)?].1;
        let all = lines.iter().map(|line| line.1).reduce(crate::sonari::start_backdrop::both)?;
        let within = |to: f32, from: f32, most: f32| to.clamp(from, most.max(from));
        let (x, y) = (self.at.0 - self.grab.0, self.at.1 - self.grab.1);
        Some(RectF { x: within(x, all.x, all.right() - own.width).round(), y: within(y, all.y, all.bottom() - own.height).round(), ..own })
    }

    /// The one held is where it is now: the others go to the places that leaves them, from where they are.
    fn over(&mut self, lines: &[(usize, RectF)]) {
        let (Some(held), Some(from), Some(was)) = (self.held(lines), index(lines, self.from), index(lines, self.to)) else {
            return;
        };
        self.shift = (held.x - lines[from].1.x, held.y - lines[from].1.y);
        let away = |rect: &RectF| ((rect.center_y() - held.center_y()).abs(), (rect.center_x() - held.center_x()).abs());
        let near = (0..lines.len()).min_by(|&a, &b| {
            let (a, b) = (away(&lines[a].1), away(&lines[b].1));
            (a.0 + a.1).total_cmp(&(b.0 + b.1))
        });
        let Some(now) = near.filter(|&now| now != was) else {
            return;
        };
        for (n, line) in lines.iter().enumerate().filter(|(n, _)| *n != from) {
            let (then, there) = (lines[place_of(n, from, was)].1, lines[place_of(n, from, now)].1);
            let off = self.off.entry(line.0).or_default();
            *off = (off.0 + then.x - there.x, off.1 + then.y - there.y);
        }
        self.off.retain(|_, off| *off != (0.0, 0.0));
        self.to = lines[now].0;
    }

    /// It was let go and its list is in that order by now, or it goes back: it is on its way there.
    fn land(&mut self, lines: &[(usize, RectF)], kept: bool) {
        let (Some(held), Some(from), Some(to)) = (self.held(lines), index(lines, self.from), index(lines, self.to)) else {
            return;
        };
        (self.landed, self.pull) = (true, 0.0);
        if kept {
            let there = lines[to].1;
            self.off = self.off.drain().map(|(n, off)| (place_of(n, self.from, self.to), off)).collect();
            self.off.insert(self.to, (held.x - there.x, held.y - there.y));
            self.hit = renumbered(self.hit, self.to);
            self.from = self.to;
            return;
        }
        for (n, line) in lines.iter().enumerate().filter(|(n, _)| *n != from) {
            let (then, there) = (lines[place_of(n, from, to)].1, line.1);
            let off = self.off.entry(line.0).or_default();
            *off = (off.0 + then.x - there.x, off.1 + then.y - there.y);
        }
        let there = lines[from].1;
        self.off.insert(self.from, (held.x - there.x, held.y - there.y));
        self.to = self.from;
    }

    /// Nearer to their places. Whether all are there.
    fn settle(&mut self, dt: f32) -> bool {
        let left = (-SETTLES * dt).exp();
        for off in self.off.values_mut() {
            *off = (off.0 * left, off.1 * left);
        }
        self.off.retain(|_, off| off.0.abs() > 0.4 || off.1.abs() > 0.4);
        self.off.is_empty()
    }

    /// Puts the lines of `geom`, laid out at rest, where they are now: the one held over the others.
    pub(in crate::sonari) fn put(&self, geom: &mut StartGeom) {
        if !self.moved {
            return;
        }
        let (Some(panel), lines) = lines(geom, self.hit) else {
            return;
        };
        let (Some(from), Some(to)) = (index(&lines, self.from), index(&lines, self.to)) else {
            return;
        };
        let by = |n: usize| -> (f32, f32) {
            let own = lines[n].1;
            if n == from && !self.landed {
                return self.shift;
            }
            let (there, off) = (lines[place_of(n, from, to)].1, self.off.get(&lines[n].0).copied().unwrap_or_default());
            ((there.x - own.x + off.0).round(), (there.y - own.y + off.1).round())
        };
        for spot in geom.spots.iter_mut().filter(|spot| spot.panel == panel) {
            if let Some(n) = line_of(spot.hit).and_then(|number| index(&lines, number)) {
                let (x, y) = by(n);
                (spot.rect.x, spot.rect.y) = (spot.rect.x + x, spot.rect.y + y);
            }
        }
        // Drawn last, and found first.
        let (held, mut rest): (Vec<_>, Vec<_>) = geom.spots.drain(..).partition(|spot| spot.panel == panel && line_of(spot.hit) == Some(self.from));
        rest.extend(held);
        geom.spots = rest;
        geom.held = Some(self.hit);
    }
}

impl SonariApp {
    /// Whether `hit` is a line that is put in order by dragging it.
    fn is_ordered(&self, hit: PageHit) -> bool {
        let free = self.surface() == Surface::Start && self.editing.is_none() && !self.private;
        free && match hit {
            PageHit::Start(Section::Reading, _) => true,
            PageHit::Widget(id, Part::Row(_)) => self.board().and_then(|b| b.widget(id)).is_some_and(|w| matches!(w.kind.kind(), Kind::Todos | Kind::Habits | Kind::World)),
            _ => false,
        }
    }

    /// The lines of the list of `hit` as they rest, and the widget they are on.
    fn lines_at_rest(&self, hit: PageHit) -> Option<(super::Panel, Vec<(usize, RectF)>)> {
        let (data, _) = self.surfaces.start.as_ref()?;
        let geom = start_geometry(self.layout.page, self.scale, data, self.start_scroll);
        let (panel, lines) = lines(&geom, hit);
        Some((geom.panels[panel?], lines))
    }

    /// The button went down on `hit`. True when it is a line to be written on, which waits for the button
    /// to come up: it may be dragged.
    pub(in crate::sonari) fn hold_line(&mut self, window: &MakoAppWindow, hit: Option<PageHit>, at: (f32, f32), extend: bool, double: bool) -> bool {
        self.line_drag = None;
        let Some((mut hit, mut n)) = hit.filter(|&hit| self.is_ordered(hit)).and_then(|hit| Some((hit, line_of(hit)?))) else {
            return false;
        };
        let writes = self.is_written(hit);
        if let PageHit::Widget(id, _) = hit
            && writes
        {
            let on = self.writing.as_ref().filter(|w| w.id == id).and_then(|w| w.todo(id)).map(|(line, _)| line);
            if on == Some(n) {
                return false;
            }
            // One left with nothing in it goes, and those after it are one less.
            let count = |app: &Self| app.board().and_then(|b| b.widget(id)).map_or(0, |w| lines_of(&w.kind));
            let before = count(self);
            self.end_writing(window);
            if count(self) < before && on.is_some_and(|on| on < n) {
                n -= 1;
                hit = renumbered(hit, n);
            }
        }
        let rect = self.surfaces.start.as_ref().and_then(|(_, geom)| geom.spots.iter().find(|spot| spot.rect.contains(at.0, at.1) && is_line(spot.hit))).map(|spot| spot.rect);
        let Some(rect) = rect else {
            return false;
        };
        self.line_drag = Some(LineDrag::new(hit, n, rect, at, writes.then_some((extend, double))));
        writes
    }

    /// The pointer moved with a line held. True while it is dragged.
    pub(in crate::sonari) fn drag_line(&mut self, window: &MakoAppWindow, x: f32, y: f32) -> bool {
        let s = self.scale;
        let Some(mut drag) = self.line_drag.take_if(|drag| !drag.landed) else {
            return false;
        };
        if !drag.moved && (x - drag.start.0).abs() <= SLACK * s && (y - drag.start.1).abs() <= SLACK * s {
            self.line_drag = Some(drag);
            return false;
        }
        let Some((panel, lines)) = self.lines_at_rest(drag.hit).filter(|(_, lines)| index(lines, drag.from).is_some()) else {
            return false;
        };
        let out = !inset_rect(panel.rect, -OUT * s).contains(x, y);
        if out && matches!(drag.hit, PageHit::Start(..)) {
            // It goes on as a link, which others take too.
            let (hit, start) = (drag.hit, drag.start);
            if drag.moved {
                drag.land(&lines, false);
                self.line_drag = Some(drag);
                self.line_shown();
            }
            self.lift_from_page(window, hit, start.0, start.1);
            return false;
        }
        if !drag.moved {
            drag.moved = true;
            self.carry.let_go();
            (self.pressed, self.page_pressed, self.hovered, self.page_hover) = (None, None, None, None);
            self.buttons.set_pressed(None);
        }
        drag.at = (x, y);
        drag.over(&lines);
        let (top, foot, edge) = (panel.inside.y, panel.inside.bottom(), EDGE * s);
        drag.pull = if panel.over <= 0.0 { 0.0 } else if y < top + edge { -1.0 } else if y > foot - edge { 1.0 } else { 0.0 };
        if self.reduced_motion() {
            drag.off.clear();
        }
        self.line_drag = Some(drag);
        self.line_shown();
        true
    }

    /// The button came up. True when it was for a line that was held.
    pub(in crate::sonari) fn let_go_line(&mut self, window: &MakoAppWindow) -> bool {
        let Some(mut drag) = self.line_drag.take_if(|drag| !drag.landed) else {
            return false;
        };
        if !drag.moved {
            let Some((extend, double)) = drag.writes else {
                return false;
            };
            self.write_press(window, drag.start, Some(drag.hit), extend, double);
            self.write_release();
            return true;
        }
        if let Some((_, lines)) = self.lines_at_rest(drag.hit) {
            let kept = drag.from != drag.to && self.put_line(window, drag.hit, drag.from, drag.to);
            drag.land(&lines, kept);
            self.line_drag = (!self.reduced_motion()).then_some(drag);
        }
        self.line_shown();
        true
    }

    /// Escape, or the mouse taken away: the line goes back to where it was.
    pub(in crate::sonari) fn drop_line(&mut self) -> bool {
        let Some(mut drag) = self.line_drag.take_if(|drag| !drag.landed) else {
            return false;
        };
        if !drag.moved {
            return false;
        }
        if let Some((_, lines)) = self.lines_at_rest(drag.hit) {
            drag.land(&lines, false);
            self.line_drag = (!self.reduced_motion()).then_some(drag);
        }
        self.line_shown();
        true
    }

    /// Line `hit` goes one place down its list, or up, by the keyboard. Where it is then, when it is one
    /// that can.
    pub(super) fn line_goes(&mut self, window: &MakoAppWindow, hit: PageHit, down: bool) -> Option<PageHit> {
        let n = line_of(hit).filter(|_| self.is_ordered(hit))?;
        let (_, lines) = self.lines_at_rest(hit)?;
        let at = index(&lines, n)?;
        let Some(&(to, there)) = at.checked_add_signed(if down { 1 } else { -1 }).and_then(|at| lines.get(at)) else {
            return Some(hit);
        };
        let own = lines[at].1;
        let mut drag = LineDrag::new(hit, n, own, (own.x, own.y), None);
        drag.moved = true;
        // As if it had been taken there by hand.
        drag.at = (there.x, there.y);
        drag.over(&lines);
        drag.at = (own.x, own.y);
        if self.put_line(window, hit, n, to) {
            drag.land(&lines, true);
            self.line_drag = (!self.reduced_motion()).then_some(drag);
            self.line_shown();
        }
        Some(renumbered(hit, to))
    }

    /// Puts line `from` of the list of `hit` where line `to` is. Whether that changed it.
    fn put_line(&mut self, window: &MakoAppWindow, hit: PageHit, from: usize, to: usize) -> bool {
        match hit {
            PageHit::Widget(id, _) => {
                // A city nothing is known of is not on the widget.
                let known: Option<Vec<usize>> = self.board().and_then(|b| b.widget(id)).and_then(|w| match &w.kind {
                    WidgetKind::World { cities } => Some(cities.iter().enumerate().filter(|(_, city)| self.city_known(city)).map(|(n, _)| n).collect()),
                    _ => None,
                });
                let real = |n: usize| known.as_ref().map_or(Some(n), |known| known.get(n).copied());
                let (Some(from), Some(to)) = (real(from), real(to)) else {
                    return false;
                };
                let mut moved = false;
                self.change_widget(window, id, |kind| moved = kind.put_line(from, to));
                moved
            }
            PageHit::Start(Section::Reading, _) => {
                let Some(mut pages) = self.surfaces.start.as_ref().map(|(data, _)| data.reading.iter().map(|entry| entry.url.clone()).collect::<Vec<_>>()) else {
                    return false;
                };
                if from.max(to) >= pages.len() {
                    return false;
                }
                let page = pages.remove(from);
                let before = pages.get(to).cloned();
                self.change_reading_list(|library| {
                    library.put_to_read(&page, before.as_deref());
                });
                true
            }
            _ => false,
        }
    }

    fn line_shown(&mut self) {
        self.mark_widgets();
    }

    pub(in crate::sonari) fn step_line(&mut self, dt: f32) {
        let here = self.surface() == Surface::Start;
        let Some(drag) = self.line_drag.as_mut().filter(|drag| drag.moving()) else {
            return;
        };
        if !here {
            self.line_drag = None;
            return;
        }
        let there = drag.settle(dt);
        let (landed, pull, hit) = (drag.landed, drag.pull, drag.hit);
        if landed && there {
            self.line_drag = None;
        } else if pull != 0.0 {
            self.pull_list(hit, pull * PULL * dt);
        }
        self.line_shown();
    }

    /// The list of `hit` scrolls by so many DIPs under the line that is held.
    fn pull_list(&mut self, hit: PageHit, by: f32) {
        let Some((panel, _)) = self.lines_at_rest(hit) else {
            return;
        };
        let now = self.live.scroll.get(&panel.id).copied().unwrap_or(0.0);
        let to = (now + by).clamp(0.0, panel.over / self.scale);
        self.live.scroll.insert(panel.id, to);
        if let Some(item) = self.surfaces.start.as_mut().and_then(|(data, _)| data.items.iter_mut().find(|item| item.id == panel.id)) {
            item.scroll = to;
        }
        let lines = self.lines_at_rest(hit).map(|(_, lines)| lines);
        if let (Some(drag), Some(lines)) = (self.line_drag.as_mut(), lines) {
            if to == now {
                drag.pull = 0.0;
            }
            drag.over(&lines);
        }
    }
}

/// How many lines of its own a widget has.
fn lines_of(kind: &WidgetKind) -> usize {
    match kind {
        WidgetKind::Todos { items } => items.len(),
        WidgetKind::Habits { habits } => habits.len(),
        _ => 0,
    }
}

impl Scene {
    /// What the line that is dragged, at `rect`, lies on over the others, with corners of `radius` DIPs:
    /// with a soft shadow, and nothing through it.
    pub(super) fn under_held(&self, canvas: &mut Canvas<'_>, rect: RectF, radius: f32, ink: &super::draw::Ink) {
        let radius = ink.px(radius);
        for n in (1..=4u8).rev() {
            let by = f32::from(n) * 1.5 * ink.s;
            let under = inset_rect(rect, -by);
            canvas.fill_rounded_rect(RectF { y: under.y + 2.0 * ink.s, ..under }, radius + by, 0x10_000000);
        }
        canvas.fill_rounded_rect(rect, radius, if ink.palette.dark { 0xFF_4A4A4D } else { 0xFF_FFFFFF });
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Panel, Spot};
    use super::*;

    const HIT: PageHit = PageHit::Widget(7, Part::Row(1));

    /// A list of five lines, 32 apart, each with its box, the third not shown.
    fn list() -> StartGeom {
        let rect = RectF::new(100.0, 50.0, 260.0, 200.0);
        let mut geom = StartGeom { panels: vec![Panel { id: 7, rect, radius: 20.0, inside: rect, over: 0.0 }], ..StartGeom::default() };
        for (at, n) in [0, 1, 3, 4, 5].into_iter().enumerate() {
            let row = RectF::new(118.0, 60.0 + 32.0 * at as f32, 224.0, 30.0);
            geom.spots.push(Spot { hit: PageHit::Widget(7, Part::Row(n)), rect: row, panel: 0 });
            geom.spots.push(Spot { hit: PageHit::Widget(7, Part::Tick(n)), rect: RectF { width: 30.0, ..row }, panel: 0 });
        }
        geom.spots.push(Spot { hit: PageHit::Widget(7, Part::Add), rect: RectF::new(118.0, 220.0, 224.0, 30.0), panel: 0 });
        geom
    }

    fn held(at: (f32, f32)) -> LineDrag {
        let (_, lines) = lines(&list(), HIT);
        let mut drag = LineDrag::new(HIT, 1, lines[1].1, (150.0, 100.0), None);
        (drag.moved, drag.at) = (true, at);
        drag.over(&lines);
        drag
    }

    fn top(geom: &StartGeom, part: Part) -> f32 {
        geom.spots.iter().find(|spot| spot.hit == PageHit::Widget(7, part)).unwrap().rect.y
    }

    #[test]
    fn a_line_has_the_place_it_is_put_in() {
        let order = |from: usize, to: usize| (0..5).map(|n| place_of(n, from, to)).collect::<Vec<_>>();
        assert_eq!(order(1, 3), [0, 3, 1, 2, 4]);
        assert_eq!(order(3, 0), [1, 2, 3, 0, 4]);
        assert_eq!(order(2, 2), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn the_others_make_room_and_what_is_held_is_over_them() {
        let mut drag = held((150.0, 100.0 + 64.0));
        assert_eq!((drag.from, drag.to), (1, 4), "the numbers are the list's own");
        let mut geom = list();
        drag.put(&mut geom);
        // They are still where they were, and it is where the pointer is, with its box.
        assert_eq!([0, 1, 3, 4, 5].map(|n| top(&geom, Part::Row(n))), [60.0, 156.0, 124.0, 156.0, 188.0]);
        assert_eq!((top(&geom, Part::Tick(1)), top(&geom, Part::Add)), (156.0, 220.0));
        assert_eq!(geom.spots.last().map(|spot| spot.hit), Some(PageHit::Widget(7, Part::Tick(1))));
        assert_eq!(geom.held, Some(HIT));
        while !drag.settle(0.016) {}
        let mut geom = list();
        drag.put(&mut geom);
        assert_eq!([0, 1, 3, 4, 5].map(|n| top(&geom, Part::Row(n))), [60.0, 156.0, 92.0, 124.0, 188.0]);
    }

    #[test]
    fn it_does_not_leave_its_list() {
        let (_, lines) = lines(&list(), HIT);
        for (at, y) in [((-900.0, -900.0), 60.0), ((900.0, 900.0), 188.0)] {
            let drag = held(at);
            assert_eq!(drag.held(&lines).map(|r| (r.x, r.y)), Some((118.0, y)));
        }
    }

    #[test]
    fn let_go_it_lands_from_where_it_was_in_either_order() {
        let (_, rows) = lines(&list(), HIT);
        // Kept: by then the list is numbered in its new order.
        let mut drag = held((150.0, 170.0));
        drag.land(&rows, true);
        let mut geom = list();
        drag.put(&mut geom);
        assert_eq!((drag.from, geom.held), (4, Some(PageHit::Widget(7, Part::Row(4)))));
        assert_eq!(top(&geom, Part::Row(4)), 162.0, "it goes on from under the pointer");
        assert_eq!(top(&geom, Part::Row(3)), 156.0, "and the one that was after it from where that was");
        while !drag.settle(0.016) {}
        let (mut geom, rest) = (list(), list());
        drag.put(&mut geom);
        assert!([0, 1, 3, 4, 5].iter().all(|&n| top(&geom, Part::Row(n)) == top(&rest, Part::Row(n))));
        // Put back.
        let mut drag = held((150.0, 170.0));
        while !drag.settle(0.016) {}
        drag.land(&rows, false);
        let mut geom = list();
        drag.put(&mut geom);
        assert_eq!([1, 3, 4].map(|n| top(&geom, Part::Row(n))), [162.0, 92.0, 124.0]);
        while !drag.settle(0.016) {}
        assert!(drag.moving(), "one more frame, for it to be drawn on the page again");
    }
}
