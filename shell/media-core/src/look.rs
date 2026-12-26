//! Where what is looked at stands: its sheets in a column, how large they are and which part of
//! them shows. A picture is one sheet; a document has as many as it has pages.

use std::ops::Range;

/// A part of a sheet, in the dots the sheet is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Part {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Part {
    pub const fn whole(size: (u32, u32)) -> Self {
        Self {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
        }
    }

    pub const fn holds(&self, other: &Self) -> bool {
        self.x <= other.x
            && self.y <= other.y
            && self.x + self.width >= other.x + other.width
            && self.y + self.height >= other.y + other.height
    }
}

/// What the size follows while the window changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// All of it shows.
    Whole,
    /// It is as wide as the window.
    Width,
    /// The size somebody chose stays.
    Free,
}

/// A place on the screen, in dots of the area where the sheets show.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The parts a sheet is drawn in begin and end at a multiple of this, so that a small move asks for
/// nothing new.
const GRID: u32 = 256;
/// Each push of a button, or notch of the wheel, makes it this much larger.
const STEP: f32 = 1.25;

/// A point of a sheet that stays under a point of the area while the size changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Held {
    at: (f32, f32),
    sheet: usize,
    /// How far across the sheet it is, and how far down.
    part: (f32, f32),
    top: f32,
}

#[derive(Debug, Clone)]
pub struct Look {
    /// How large each is at a zoom of one.
    sheets: Vec<(f32, f32)>,
    /// How far the top of each is from the top of all, and where the last one ends.
    tops: Vec<f32>,
    widest: f32,
    /// Between two sheets, and around them.
    gap: f32,
    area: (f32, f32),
    fit: Fit,
    /// It is never made larger than this only to fit.
    fits_up_to: f32,
    zoom: f32,
    x: f32,
    y: f32,
}

impl Look {
    pub fn new(sheets: Vec<(f32, f32)>, gap: f32, area: (f32, f32), fit: Fit, most: f32) -> Self {
        let mut look = Self {
            sheets: Vec::new(),
            tops: Vec::new(),
            widest: 1.0,
            gap,
            area,
            fit,
            fits_up_to: most,
            zoom: 1.0,
            x: 0.0,
            y: 0.0,
        };
        look.set_sheets(sheets, gap);
        look
    }

    /// The sheets measure something else now: the display changed.
    pub fn set_sheets(&mut self, sheets: Vec<(f32, f32)>, gap: f32) {
        self.widest = sheets.iter().fold(1.0, |most, s| s.0.max(most));
        self.sheets = sheets;
        self.gap = gap;
        self.lay(self.zoom);
        self.follow();
    }

    pub fn len(&self) -> usize {
        self.sheets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sheets.is_empty()
    }

    pub const fn zoom(&self) -> f32 {
        self.zoom
    }

    pub const fn fit(&self) -> Fit {
        self.fit
    }

    pub const fn area(&self) -> (f32, f32) {
        self.area
    }

    /// How far it is scrolled.
    pub const fn at(&self) -> (f32, f32) {
        (self.x, self.y)
    }

    fn lay(&mut self, zoom: f32) {
        self.zoom = zoom;
        self.tops.clear();
        let mut y = self.gap;
        for &(_, high) in &self.sheets {
            self.tops.push(y);
            y += (high * zoom).round().max(1.0) + self.gap;
        }
        self.tops.push(y);
        self.scroll_to(self.x, self.y);
    }

    fn content(&self) -> (f32, f32) {
        let wide = (self.widest * self.zoom).round() + self.gap * 2.0;
        (wide, self.tops.last().copied().unwrap_or(0.0))
    }

    /// The farthest it can be scrolled.
    pub fn ends(&self) -> (f32, f32) {
        let (wide, high) = self.content();
        (
            (wide - self.area.0).max(0.0).round(),
            (high - self.area.1).max(0.0).round(),
        )
    }

    pub fn scroll_to(&mut self, x: f32, y: f32) {
        let ends = self.ends();
        self.x = x.clamp(0.0, ends.0);
        self.y = y.clamp(0.0, ends.1);
    }

    /// The zoom at which it fits as `fit` says.
    pub fn zoom_for(&self, fit: Fit) -> f32 {
        let (w, h) = self.area;
        let wide = (w - self.gap * 2.0).max(1.0) / self.widest;
        let zoom = match fit {
            Fit::Free => return self.zoom,
            Fit::Width => wide,
            Fit::Whole => {
                let high = self.sheets.get(self.sheet_now()).map_or(1.0, |s| s.1);
                wide.min((h - self.gap * 2.0).max(1.0) / high.max(1.0))
            }
        };
        zoom.min(self.fits_up_to)
    }

    /// The smallest and the largest zoom somebody can choose.
    pub fn bounds(&self) -> (f32, f32) {
        let whole = self.zoom_for(Fit::Whole);
        (whole.min(0.1), whole.max(1.0) * 32.0)
    }

    fn follow(&mut self) {
        if self.fit != Fit::Free {
            let zoom = self.zoom_for(self.fit);
            self.zoom_about(zoom, self.hold((self.area.0 * 0.5, 0.0)));
        }
    }

    pub fn set_fit(&mut self, fit: Fit) {
        self.fit = fit;
        self.follow();
    }

    /// The window has another size.
    pub fn set_area(&mut self, area: (f32, f32)) {
        if area == self.area {
            return;
        }
        let (dx, dy) = (area.0 - self.area.0, area.1 - self.area.1);
        self.area = area;
        if self.fit == Fit::Free {
            // What was in the middle stays there; a column of pages keeps its top.
            let dy = if self.sheets.len() > 1 { 0.0 } else { dy };
            self.scroll_to(self.x - dx * 0.5, self.y - dy * 0.5);
        } else {
            self.follow();
        }
    }

    /// Somebody made it `zoom` large, and what is under `at` stays under it.
    pub fn choose_zoom(&mut self, zoom: f32, at: (f32, f32)) {
        self.choose_zoom_of(zoom, self.hold(at));
    }

    /// [`Self::choose_zoom`] with what was under the point some sizes before. On the way from one
    /// size to another each step is rounded to whole dots, and from step to step that adds up: the
    /// sheet would wander off.
    pub fn choose_zoom_of(&mut self, zoom: f32, held: Held) {
        self.fit = Fit::Free;
        self.zoom_about(zoom, held);
    }

    /// What is under `at` now.
    pub fn hold(&self, at: (f32, f32)) -> Held {
        let sheet = self.sheet_at(at.1);
        let place = self.place(sheet);
        let part = |from: f32, start: f32, side: f32| (from - start) / side.max(1.0);
        Held {
            at,
            sheet,
            part: (
                part(at.0, place.x, place.width),
                part(at.1, place.y, place.height),
            ),
            top: place.y,
        }
    }

    fn zoom_about(&mut self, zoom: f32, held: Held) {
        if self.sheets.is_empty() {
            return;
        }
        let Held {
            at,
            sheet,
            part,
            top,
        } = held;
        self.lay(zoom);
        (self.x, self.y) = (0.0, 0.0);
        let now = self.place(sheet);
        // Above the first sheet, and between two, the empty space does not grow.
        let y = if (0.0..=1.0).contains(&part.1) {
            now.y + part.1 * now.height - at.1
        } else {
            now.y - top
        };
        let x = now.x + part.0 * now.width - at.0;
        self.scroll_to(x.round(), y.round());
    }

    /// The next zoom up or down from `from`, which stops at its true size on the way.
    pub fn stepped(&self, from: f32, up: bool) -> f32 {
        let next = if up { from * STEP } else { from / STEP };
        let crosses = |stop: f32| {
            (from < stop * 0.999 && next > stop * 1.001)
                || (from > stop * 1.001 && next < stop * 0.999)
        };
        let next = if crosses(1.0) { 1.0 } else { next };
        let (least, most) = self.bounds();
        next.clamp(least, most)
    }

    /// Where sheet `i` is, which may be out of the area.
    pub fn place(&self, i: usize) -> Place {
        let (Some(&(w, h)), Some(&top)) = (self.sheets.get(i), self.tops.get(i)) else {
            return Place::default();
        };
        let (width, height) = (
            (w * self.zoom).round().max(1.0),
            (h * self.zoom).round().max(1.0),
        );
        let content = self.content();
        let x = (content.0.max(self.area.0) - width) * 0.5 - self.x;
        let y = (self.area.1 - content.1).max(0.0) * 0.5 + top - self.y;
        Place {
            x: x.round(),
            y: y.round(),
            width,
            height,
        }
    }

    /// How many dots sheet `i` is drawn in.
    pub fn size(&self, i: usize) -> (u32, u32) {
        let place = self.place(i);
        (place.width as u32, place.height as u32)
    }

    /// The sheet at height `y` of the area, or the nearest one above it.
    fn sheet_at(&self, y: f32) -> usize {
        let blank = (self.area.1 - self.content().1).max(0.0) * 0.5;
        let y = y + self.y - blank;
        self.tops[..self.sheets.len()]
            .partition_point(|&top| top <= y)
            .saturating_sub(1)
    }

    /// The sheet that is being looked at.
    pub fn sheet_now(&self) -> usize {
        if self.tops.len() < 2 {
            return 0;
        }
        let ends = self.ends();
        if ends.1 > 0.0 && self.y >= ends.1 - 0.5 {
            return self.sheets.len() - 1;
        }
        self.sheet_at(self.area.1 * 0.4)
    }

    /// How far to scroll for sheet `i` to be at the top.
    pub fn top_of(&self, i: usize) -> f32 {
        let i = i.min(self.sheets.len().saturating_sub(1));
        (self.tops.get(i).copied().unwrap_or(0.0) - self.gap).clamp(0.0, self.ends().1)
    }

    /// The sheets of which something shows.
    pub fn showing(&self) -> Range<usize> {
        if self.sheets.is_empty() {
            return 0..0;
        }
        self.sheet_at(0.0)..self.sheet_at(self.area.1) + 1
    }

    /// What to draw of sheet `i`: all of it while it has at most `most` dots, and otherwise what
    /// shows and a little around it. `None` when it does not show.
    pub fn part(&self, i: usize, most: u64) -> Option<Part> {
        let place = self.place(i);
        let size = (place.width as u32, place.height as u32);
        if u64::from(size.0) * u64::from(size.1) <= most {
            return Some(Part::whole(size));
        }
        let span = |from: f32, len: f32, side: u32| {
            let start = (-from).max(0.0) as u32;
            let end = (len - from).clamp(0.0, side as f32).ceil() as u32;
            if end <= start {
                return None;
            }
            let start = (start / GRID).saturating_sub(1) * GRID;
            let end = ((end / GRID + 2) * GRID).min(side);
            Some((start, end - start))
        };
        let (x, width) = span(place.x, self.area.0, size.0)?;
        let (y, height) = span(place.y, self.area.1, size.1)?;
        Some(Part {
            x,
            y,
            width,
            height,
        })
    }

    /// What shows of sheet `i`, in its own dots.
    pub fn seen(&self, i: usize) -> Option<Part> {
        let place = self.place(i);
        let span = |from: f32, len: f32, side: f32| {
            let start = (-from).max(0.0);
            let end = (len - from).min(side);
            (end > start).then_some((start as u32, (end - start) as u32))
        };
        let (x, width) = span(place.x, self.area.0, place.width)?;
        let (y, height) = span(place.y, self.area.1, place.height)?;
        Some(Part {
            x,
            y,
            width,
            height,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: f32, h: f32) -> Look {
        Look::new(vec![(w, h)], 0.0, (1000.0, 500.0), Fit::Whole, 1.0)
    }

    fn pages(n: usize) -> Look {
        Look::new(
            vec![(800.0, 1100.0); n],
            10.0,
            (1000.0, 500.0),
            Fit::Width,
            1.0,
        )
    }

    #[test]
    fn a_picture_fits_and_a_small_one_keeps_its_size() {
        let large = picture(4000.0, 1000.0);
        assert_eq!(large.zoom(), 0.25);
        let place = Place {
            x: 0.0,
            y: 125.0,
            width: 1000.0,
            height: 250.0,
        };
        assert_eq!(large.place(0), place);
        let small = picture(100.0, 50.0);
        assert_eq!((small.zoom(), small.place(0).x), (1.0, 450.0));
        // A drawing has no size of its own, and fills the window.
        let drawing = Look::new(vec![(10.0, 10.0)], 0.0, (1000.0, 500.0), Fit::Whole, 1e6);
        assert_eq!(drawing.size(0), (500, 500));
    }

    #[test]
    fn what_is_under_the_pointer_stays_under_it() {
        let mut look = picture(4000.0, 2000.0);
        let at = (300.0, 200.0);
        let was = look.place(0);
        let part = ((at.0 - was.x) / was.width, (at.1 - was.y) / was.height);
        look.choose_zoom(1.0, at);
        let now = look.place(0);
        assert!((now.x + part.0 * now.width - at.0).abs() <= 1.0);
        assert!((now.y + part.1 * now.height - at.1).abs() <= 1.0);
        assert_eq!(look.fit(), Fit::Free);
        look.choose_zoom(0.1, at);
        assert_eq!(look.at(), (0.0, 0.0));
    }

    #[test]
    fn many_small_steps_to_a_size_end_where_one_does() {
        let mut look = picture(6000.0, 4000.0);
        let mut at_once = look.clone();
        let at = (500.0, 250.0);
        let held = look.hold(at);
        let (from, to) = (look.zoom(), look.zoom() * 1.953);
        for step in 1..=120 {
            look.choose_zoom_of(from + (to - from) * step as f32 / 120.0, held);
            let now = look.place(0);
            assert!((now.x + now.width * 0.5 - at.0).abs() <= 1.0, "{now:?}");
            assert!((now.y + now.height * 0.5 - at.1).abs() <= 1.0, "{now:?}");
        }
        at_once.choose_zoom(to, at);
        assert_eq!(look.at(), at_once.at());
    }

    #[test]
    fn the_window_grows_and_the_picture_with_it_unless_somebody_chose_its_size() {
        let mut look = picture(4000.0, 2000.0);
        look.set_area((2000.0, 1000.0));
        assert_eq!(look.zoom(), 0.5);
        look.choose_zoom(2.0, (0.0, 0.0));
        look.set_area((500.0, 500.0));
        assert_eq!(look.zoom(), 2.0);
        look.set_fit(Fit::Whole);
        assert_eq!(look.zoom(), 0.125);
    }

    #[test]
    fn pages_go_one_under_the_other() {
        let mut look = pages(5);
        assert_eq!((look.zoom(), look.place(1).y), (1.0, 1120.0));
        assert_eq!((look.showing(), look.sheet_now()), (0..1, 0));
        look.scroll_to(0.0, 1000.0);
        assert_eq!((look.showing(), look.sheet_now()), (0..2, 1));
        look.scroll_to(0.0, 1e9);
        assert_eq!((look.showing(), look.sheet_now()), (4..5, 4));
        assert_eq!(look.top_of(2), 2220.0);
        assert_eq!(look.top_of(99), 4440.0);
        assert_eq!(look.top_of(4), look.top_of(99));
        let none = pages(0);
        assert_eq!((none.showing(), none.sheet_now()), (0..0, 0));
    }

    #[test]
    fn a_page_keeps_its_place_when_the_window_narrows() {
        let mut look = pages(50);
        look.scroll_to(0.0, look.top_of(30));
        look.set_area((500.0, 500.0));
        assert_eq!(look.zoom(), 0.6);
        assert_eq!(look.sheet_now(), 30);
    }

    #[test]
    fn only_what_shows_of_a_large_sheet_is_drawn() {
        let mut look = picture(4000.0, 2000.0);
        assert_eq!(look.part(0, 1 << 20), Some(Part::whole((1000, 500))));
        look.choose_zoom(4.0, (500.0, 250.0));
        let part = look.part(0, 1 << 20).unwrap();
        let seen = look.seen(0).unwrap();
        assert!(part.holds(&seen), "{part:?} {seen:?}");
        assert!(u64::from(part.width) * u64::from(part.height) < 3 << 20);
        // A small move asks for the same.
        let (x, y) = look.at();
        look.scroll_to(x + 3.0, y + 3.0);
        assert_eq!(look.part(0, 1 << 20), Some(part));
    }

    #[test]
    fn steps_stop_at_the_true_size() {
        let look = picture(4000.0, 2000.0);
        assert_eq!(look.stepped(0.9, true), 1.0);
        assert_eq!(look.stepped(1.0, true), 1.25);
        assert_eq!(look.stepped(1.1, false), 1.0);
        assert_eq!(look.stepped(100.0, true), look.bounds().1);
        assert_eq!(look.stepped(0.01, false), look.bounds().0);
    }
}
