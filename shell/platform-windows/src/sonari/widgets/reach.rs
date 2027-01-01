//! The keyboard on a page of widgets that is not being arranged: Tab goes from one thing that can be
//! pressed to the next and the arrows to the nearest, Enter and Space press it.

use mako_ui::geom::RectF;

use super::{Part, StartGeom, roomy};
use crate::app_window::{MakoAppWindow, WinModifiers, vk};
use crate::sonari::glide::Scrolls;
use crate::sonari::pages::PageHit;
use crate::sonari::{Damage, SonariApp, Surface};

/// What the keyboard is on, on the Start Page of a tab.
pub(in crate::sonari) type Reach = Option<(Option<u64>, PageHit)>;

/// Whether Tab stops at it. What a line has of its own (its box, its cross) is reached by a key on the
/// line, and a calculator is written on.
fn is_stop(hit: PageHit) -> bool {
    match hit {
        PageHit::Widget(_, part) => !matches!(part, Part::Tick(_) | Part::Drop(_) | Part::Key(_)),
        PageHit::StartSection(_) => false,
        _ => true,
    }
}

/// Where Tab stops, in the order a page is read: its widgets from the top and from the left, then what
/// is at its foot.
fn stops(geom: &StartGeom) -> Vec<(PageHit, RectF)> {
    let mut panels: Vec<usize> = (0..geom.panels.len()).collect();
    panels.sort_by(|&a, &b| {
        let (a, b) = (geom.panels[a].rect, geom.panels[b].rect);
        a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x))
    });
    let on = |n: usize| geom.spots.iter().filter(move |spot| spot.panel == n && is_stop(spot.hit)).map(|spot| (spot.hit, spot.rect));
    let mut all: Vec<_> = panels.into_iter().flat_map(on).collect();
    all.extend(geom.dots.iter().enumerate().map(|(n, &dot)| (PageHit::StartPage(n), dot)));
    if geom.customize.width > 0.0 {
        all.push((PageHit::StartCustomize, geom.customize));
    }
    all
}

/// The nearest of `all` from `from` on, `way` being across and down.
fn nearest(all: &[(PageHit, RectF)], from: RectF, way: (f32, f32)) -> Option<PageHit> {
    let far = |to: RectF| {
        let (x, y) = (to.center_x() - from.center_x(), to.center_y() - from.center_y());
        let (along, aside) = (x * way.0 + y * way.1, (x * way.1).abs() + (y * way.0).abs());
        // Nothing beside it is further on.
        (along > 1.0 && aside <= along * 3.0).then_some(along + aside * 2.0)
    };
    all.iter().filter_map(|&(hit, rect)| Some((hit, far(rect)?))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(hit, _)| hit)
}

/// The ring round `hit`, and its corners' radius.
pub(in crate::sonari) fn ring(geom: &StartGeom, hit: PageHit, s: f32) -> Option<(RectF, f32)> {
    if let PageHit::Widget(id, Part::Body) = hit {
        return geom.panels.iter().find(|p| p.id == id).map(|p| (p.rect, p.radius));
    }
    let foot = match hit {
        PageHit::StartCustomize => Some(geom.customize),
        PageHit::StartPage(n) => geom.dots.get(n).copied(),
        _ => None,
    };
    let rect = foot.or_else(|| geom.rect_of(hit))?;
    let round = if foot.is_some() || rect.height <= 48.0 * s { rect.height * 0.5 } else { 12.0 * s };
    let on = geom.spots.iter().find(|spot| spot.hit == hit).map_or(0, |spot| spot.panel);
    if matches!(hit, PageHit::StartSearch | PageHit::StartReport) {
        // All of its widget.
        return Some((rect, geom.panels.get(on)?.radius.min(rect.height * 0.5)));
    }
    // A button or a field is ringed at its edge, and so is what has a picture over its name.
    let listed = matches!(hit, PageHit::Widget(_, Part::Row(_) | Part::Add) | PageHit::Start(..) | PageHit::StartAddShortcut);
    if !listed || rect.width <= rect.height * 1.5 {
        // What is written in is no pill.
        let field = foot.is_none() && rect.width > rect.height * 1.5 && rect.height > 36.0 * s;
        return Some((rect, if field { 12.0 * s } else { round }));
    }
    let panel = geom.panels.get(on)?;
    // What a section of Safari's shows is on cards of its own, from side to side of it.
    if geom.spots.iter().any(|spot| spot.panel == on && spot.rect.x < panel.rect.x + 8.0 * s) {
        return Some((rect, panel.radius.min(rect.height * 0.5)));
    }
    let (line, by) = (roomy(rect, panel.rect, s), 3.0 * s);
    Some((RectF::new(line.x, line.y + by, line.width, (line.height - by * 2.0).max(0.0)), ((line.height * 0.5) - by).clamp(0.0, 10.0 * s)))
}

impl SonariApp {
    /// What the keyboard is on, where that is to be seen.
    pub(in crate::sonari) fn reached(&self) -> Option<PageHit> {
        let (tab, hit) = self.start_reach?;
        let here = tab == self.tabs.active_id() && self.surface() == Surface::Start;
        (here && !self.field_focused && self.editing.is_none() && self.writing.is_none()).then_some(hit)
    }

    /// The keyboard is on nothing of the page any more.
    pub(in crate::sonari) fn leave_reach(&mut self) {
        if self.start_reach.take().is_some() {
            self.damage.mark(Damage::Redraw);
        }
    }

    /// A key on a page of widgets. Whether it was for that.
    pub(in crate::sonari) fn reach_key(&mut self, window: &mut MakoAppWindow, key: u16, mods: WinModifiers) -> bool {
        let free = !self.field_focused && self.editing.is_none() && self.writing.is_none() && self.fav_menu.is_none();
        if !free || self.surface() != Surface::Start || self.board().is_none() {
            return false;
        }
        let Some(all) = self.surfaces.start.as_ref().map(|(_, geom)| stops(geom)) else {
            return false;
        };
        let now = self.reached().and_then(|hit| all.iter().position(|&(of, _)| of == hit));
        if mods.alt {
            // The line it is on goes up or down its list.
            let down = match key {
                vk::UP => false,
                vk::DOWN => true,
                _ => return false,
            };
            let Some(to) = now.and_then(|n| self.line_goes(window, all[n].0, down)) else {
                return false;
            };
            if let Some(at) = all.iter().find(|&&(hit, _)| hit == to) {
                self.reach(*at);
            }
            return true;
        }
        if key == vk::TAB && !mods.ctrl {
            let next = match now {
                Some(n) if mods.shift => n.checked_sub(1),
                Some(n) => Some(n + 1).filter(|&n| n < all.len()),
                None if mods.shift => all.len().checked_sub(1),
                None => (!all.is_empty()).then_some(0),
            };
            match next {
                Some(n) => self.reach(all[n]),
                // Out of the page at either end, to the toolbar.
                None => {
                    self.leave_reach();
                    if !mods.shift || !self.ring_start(window) {
                        self.focus_address(window);
                    }
                }
            }
            return true;
        }
        let Some((hit, rect)) = now.map(|n| all[n]) else {
            return false;
        };
        let way = match key {
            vk::LEFT => (-1.0, 0.0),
            vk::RIGHT => (1.0, 0.0),
            vk::UP => (0.0, -1.0),
            vk::DOWN => (0.0, 1.0),
            _ => return self.press_reached(window, hit, key),
        };
        if mods.ctrl {
            return false;
        }
        if let Some(to) = nearest(&all, rect, way).and_then(|to| all.iter().find(|&&(hit, _)| hit == to)) {
            self.reach(*to);
        }
        true
    }

    fn press_reached(&mut self, window: &mut MakoAppWindow, hit: PageHit, key: u16) -> bool {
        // A line that is ticked, or thrown away, not the one that adds another.
        let line = match hit {
            PageHit::Widget(id, Part::Row(n)) if self.is_written(hit) => Some((id, n)),
            _ => None,
        };
        match (key, line) {
            (vk::SPACE, Some((id, n))) => self.activate_page(window, PageHit::Widget(id, Part::Tick(n))),
            (vk::DELETE | vk::BACKSPACE, Some((id, n))) => {
                self.activate_page(window, PageHit::Widget(id, Part::Drop(n)));
                // On the one before it, or on what adds one.
                let on = if n > 0 { Part::Row(n - 1) } else { Part::Add };
                self.start_reach = Some((self.tabs.active_id(), PageHit::Widget(id, on)));
            }
            (vk::ENTER | vk::SPACE, _) if self.is_written(hit) => self.write_reached(window, hit),
            (vk::ENTER | vk::SPACE, _) => self.activate_page(window, hit),
            (vk::ESCAPE, _) => self.leave_reach(),
            _ => return false,
        }
        true
    }

    /// The keyboard goes to `hit`, which is brought in sight.
    fn reach(&mut self, (hit, rect): (PageHit, RectF)) {
        let s = self.scale;
        self.start_reach = Some((self.tabs.active_id(), hit));
        self.damage.mark(Damage::Redraw);
        let Some((data, geom)) = &self.surfaces.start else {
            return;
        };
        if !matches!(hit, PageHit::StartCustomize | PageHit::StartPage(_)) {
            let on = geom.spots.iter().find(|spot| spot.hit == hit).and_then(|spot| Some((geom.panels.get(spot.panel)?, data.items.get(spot.panel)?)));
            let mut rect = rect;
            // First on its widget, which may have more than it shows.
            if let Some((panel, item)) = on.filter(|(panel, _)| panel.over > 0.0) {
                let by = brought(rect.y, rect.bottom(), panel.inside.y, panel.inside.bottom());
                let to = (item.scroll + by / s).clamp(0.0, panel.over / s);
                rect.y -= (to - item.scroll) * s;
                self.live.scroll.insert(item.id, to);
            }
            let page = self.layout.page;
            let room = 24.0 * s;
            let ahead = self.glide.end(Scrolls::Start, self.start_scroll) - self.start_scroll;
            let by = brought(rect.y - ahead - room, rect.bottom() - ahead + room, page.y, page.bottom());
            let most = (geom.height - page.height).max(0.0);
            let to = (self.start_scroll + ahead + by).clamp(0.0, most);
            self.mark_widgets();
            if by != 0.0 {
                self.glide_to(Scrolls::Start, to);
            }
        }
    }
}

/// How far what goes from `top` to `foot` is to go up to be seen between `from` and `to`; its top first,
/// where it is taller.
fn brought(top: f32, foot: f32, from: f32, to: f32) -> f32 {
    if top < from { top - from } else if foot > to { (foot - to).min(top - from) } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sonari::widgets::{Panel, Spot};

    fn page() -> StartGeom {
        let panel = |id: u64, x: f32, y: f32| {
            let rect = RectF::new(x, y, 164.0, 164.0);
            Panel { id, rect, radius: 22.0, inside: rect, over: 0.0 }
        };
        let spot = |panel: usize, id: u64, part: Part, rect: RectF| Spot { hit: PageHit::Widget(id, part), rect, panel };
        StartGeom {
            // The second of the page is the first that is read.
            panels: vec![panel(1, 200.0, 0.0), panel(2, 0.0, 0.0), panel(3, 0.0, 200.0)],
            spots: vec![
                spot(0, 1, Part::Play, RectF::new(210.0, 100.0, 40.0, 40.0)),
                spot(0, 1, Part::Reset, RectF::new(280.0, 100.0, 40.0, 40.0)),
                spot(1, 2, Part::Body, RectF::new(0.0, 0.0, 164.0, 164.0)),
                spot(2, 3, Part::Row(0), RectF::new(0.0, 210.0, 164.0, 32.0)),
                spot(2, 3, Part::Tick(0), RectF::new(0.0, 210.0, 32.0, 32.0)),
                spot(2, 3, Part::Drop(0), RectF::new(132.0, 210.0, 32.0, 32.0)),
                spot(2, 3, Part::Add, RectF::new(0.0, 242.0, 164.0, 32.0)),
            ],
            customize: RectF::new(300.0, 400.0, 80.0, 30.0),
            ..StartGeom::default()
        }
    }

    #[test]
    fn tab_goes_as_a_page_is_read() {
        let hits: Vec<_> = stops(&page()).into_iter().map(|(hit, _)| hit).collect();
        let on = |id: u64, part: Part| PageHit::Widget(id, part);
        assert_eq!(hits, [on(2, Part::Body), on(1, Part::Play), on(1, Part::Reset), on(3, Part::Row(0)), on(3, Part::Add), PageHit::StartCustomize]);
    }

    #[test]
    fn the_ring_of_a_line_is_round_its_words_and_not_over_them() {
        let mut geom = page();
        let line = RectF::new(14.0, 210.0, 136.0, 50.0);
        let hit = PageHit::Widget(3, Part::Row(0));
        geom.spots.retain(|spot| spot.panel != 2);
        geom.spots.push(Spot { hit, rect: line, panel: 2 });
        let (rect, radius) = ring(&geom, hit, 1.0).unwrap();
        assert_eq!((rect, radius), (RectF::new(8.0, 213.0, 148.0, 44.0), 10.0), "wider than what is written");
        // Its three pixels are still on the widget, and off the lines over and under it.
        assert!(rect.x - 3.0 > 0.0 && rect.right() + 3.0 < 164.0 && rect.y - 3.0 >= line.y && rect.bottom() + 3.0 <= line.bottom());
        // A button has it at its own edge, as round as it is.
        let pill = RectF::new(20.0, 280.0, 90.0, 26.0);
        geom.spots.push(Spot { hit: PageHit::Widget(3, Part::Previous), rect: pill, panel: 2 });
        assert_eq!(ring(&geom, PageHit::Widget(3, Part::Previous), 1.0), Some((pill, 13.0)));
        // A field for an amount is higher, with corners like a box's.
        let field = RectF::new(20.0, 316.0, 130.0, 46.0);
        geom.spots.push(Spot { hit: PageHit::Widget(3, Part::Play), rect: field, panel: 2 });
        assert_eq!(ring(&geom, PageHit::Widget(3, Part::Play), 1.0), Some((field, 12.0)));
        // A card has it at its very edge, with the same corners, also one between two others.
        let card = |x: f32| RectF::new(x, 210.0, 50.0, 30.0);
        geom.spots.retain(|spot| spot.panel != 2);
        geom.spots.extend([0.0, 57.0, 114.0].into_iter().enumerate().map(|(n, x)| Spot { hit: PageHit::Widget(3, Part::Row(n)), rect: card(x), panel: 2 }));
        assert_eq!(ring(&geom, PageHit::Widget(3, Part::Row(1)), 1.0), Some((card(57.0), 15.0)));
    }

    #[test]
    fn an_arrow_goes_to_the_nearest_that_way() {
        let all = stops(&page());
        let go = |from: usize, way: (f32, f32)| nearest(&all, all[from].1, way).and_then(|hit| all.iter().position(|a| a.0 == hit));
        assert_eq!(go(0, (1.0, 0.0)), Some(1), "to the widget beside");
        assert_eq!(go(1, (1.0, 0.0)), Some(2), "to the button beside");
        assert_eq!(go(0, (0.0, 1.0)), Some(3), "down to the list");
        assert_eq!(go(3, (0.0, 1.0)), Some(4), "a line further down");
        assert_eq!(go(0, (-1.0, 0.0)), None, "nothing that way");
    }

    #[test]
    fn what_is_out_of_sight_is_brought_in() {
        assert_eq!(brought(10.0, 40.0, 0.0, 100.0), 0.0);
        assert_eq!(brought(-20.0, 10.0, 0.0, 100.0), -20.0);
        assert_eq!(brought(90.0, 130.0, 0.0, 100.0), 30.0);
        assert_eq!(brought(50.0, 300.0, 0.0, 100.0), 50.0, "its top is seen");
    }
}
