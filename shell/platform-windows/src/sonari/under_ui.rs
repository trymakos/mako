//! Shows what of the page went out at its top under the toolbar (see `under_bar.rs`), and has the
//! engine give what that takes.

use std::collections::HashMap;

use super::glass::UnderBackdrop;
use super::side_glow::{Glow, Side};
use super::under_bar::{Band, GRAIN, Past, Scrolled, Seen, Shot, Work};
use super::under_glass::{self, Shape};
use super::web::Note;
use super::*;
use crate::comp_backdrop::{Wash, WashPlace};

/// A page, as far as its scrolling goes.
#[derive(Default)]
struct Page {
    now: Scrolled,
    past: Past,
    seen: Option<Seen>,
}

/// What the toolbar shows of the page: its tab, the band and the room it is in, in pixels.
type Shown = (u64, Band, (i32, i32, i32));

#[derive(Default)]
pub(super) struct Under {
    wash: Option<Wash>,
    pages: HashMap<u64, Page>,
    /// The toolbar's colour as last drawn, and whether what is on it is light.
    pub(super) band: (u32, bool),
    /// The same of the sidebar.
    pub(super) side: (u32, bool),
    /// What of the page is on the sidebar beside it.
    glow: Glow,
    shown: Option<Shown>,
    /// Whether there was anything of it to be seen.
    seen: bool,
    /// The tab whose page was last asked for a picture as it came to the front or changed its size.
    asked: Option<(u64, u32)>,
    /// What of the page is behind the toolbar, and what that adds to the bar and to its glass.
    behind: UnderBackdrop,
    bar: Vec<u32>,
    glass: Vec<u32>,
    /// What of the toolbar is glass, and the toolbar's size, as the wash last had them.
    shapes: Vec<Shape>,
    size: (usize, usize),
    mask: Vec<u32>,
    work: Work,
}

impl Under {
    pub(super) fn new(window: &MakoAppWindow) -> Self {
        Self { wash: window.wash(), glow: Glow::new(window.wash()), ..Self::default() }
    }

    /// What was drawn is gone with its device.
    pub(super) fn draw_again(&mut self) {
        self.shown = None;
        self.glow.draw_again();
        self.size = (0, 0);
    }

    /// Has the wash know where the toolbar's glass is, when that changed. Whether it did.
    fn mark(&mut self, shapes: &[Shape], size: (usize, usize)) -> bool {
        if self.shapes == shapes && self.size == size {
            return false;
        }
        self.shapes.clear();
        self.shapes.extend_from_slice(shapes);
        under_glass::mask(shapes, size, &mut self.mask);
        let marked = self.wash.as_mut().is_some_and(|wash| wash.mask(size, &self.mask).is_ok());
        self.size = if marked { size } else { (0, 0) };
        true
    }

    pub(super) fn forget_tab(&mut self, id: u64) {
        self.pages.remove(&id);
        self.asked.take_if(|(tab, _)| *tab == id);
    }
}

/// How many pixels across the pictures of a page of `width` at `scale` are.
fn columns(width: f32, scale: f32) -> u32 {
    (width / scale / GRAIN).ceil().max(1.0) as u32
}

impl SonariApp {
    /// The page in front, when it is seen through the toolbar.
    fn page_under(&self) -> Option<u64> {
        let on = self.under.wash.as_ref().is_some_and(Wash::is_clear) && self.settings().page_under_toolbar;
        let there = on && self.surface() == Surface::Web && self.full_screen.is_none() && self.layout.cut.is_none() && self.layout.page.y > 0.0;
        self.tabs.active_id().filter(|_| there && !self.minimized)
    }

    /// Hears `notes`, when all of them are of a page that scrolls. False for any other.
    pub(super) fn heard_scrolls(&mut self) -> bool {
        let notes = self.web.take_scrolls();
        if notes.is_empty() {
            return false;
        }
        for note in notes {
            self.heard_scroll(note);
        }
        self.show_under();
        true
    }

    pub(super) fn heard_scroll(&mut self, note: Note) {
        let front = self.page_under();
        let wide = columns(self.layout.page.width, self.scale);
        match note {
            Note::Scrolled { id, said } => {
                let page = self.under.pages.entry(id).or_default();
                if said.begun {
                    page.past.forget();
                    page.seen = None;
                } else if said.wide > 0.0 && page.now.wide > 0.0 && said.wide != page.now.wide {
                    // Laid out anew: a picture made larger, or as large as its window again.
                    page.past.outdate();
                    page.seen = None;
                }
                let place = (said.across as f32 / self.scale, said.down as f32 / self.scale);
                let again = said.still || page.seen.is_none_or(|seen| seen.is_past(place, Instant::now()));
                let (begun, still) = (said.begun, said.still);
                // What a solid heading hides of it is still beside the sidebar.
                let hides = said.solid && self.layout.sidebar.is_none() || said.pinched || self.reader.is_open(id);
                page.now = said;
                if Some(id) == front && (begun || hides) {
                    // It says when it is all there, or that it is scrolled before that; and what is
                    // not to be seen is not asked for.
                    self.under.asked = Some((id, wide));
                    self.web.end_cast();
                } else if Some(id) == front {
                    self.under.asked = Some((id, wide));
                    if again {
                        self.web.cast(id, wide, still);
                    }
                }
            }
            Note::Shot { id, shot } => {
                if Some(id) != front {
                    return;
                }
                // One of a page laid out for a print, or for another size, is not what is seen.
                let bounds = self.web.front_bounds();
                if (shot.width * self.scale - bounds.width as f32).abs() > 2.0 * self.scale || (shot.height * self.scale - bounds.height as f32).abs() > 2.0 * self.scale {
                    return;
                }
                let scale = self.scale;
                let page = self.under.pages.entry(id).or_insert_with(|| {
                    // It came from another window, or was there before all this: this says where it is.
                    let now = Scrolled { down: f64::from(shot.down * scale), across: f64::from(shot.across * scale), ..Scrolled::default() };
                    Page { now, ..Page::default() }
                });
                page.seen = Some(Seen { down: shot.down, across: shot.across, width: shot.width, height: shot.height, at: Instant::now() });
                page.past.take(Shot {
                    wide: shot.picture.width as usize,
                    tall: shot.picture.height as usize,
                    pixels: &shot.picture.bgra_premul,
                    down: shot.down,
                    across: shot.across,
                    width: shot.width,
                    height: shot.height,
                    head: page.now.head / scale,
                    bar: page.now.bar / scale,
                });
                self.under.shown = None;
                self.under.glow.draw_again();
            }
            _ => {}
        }
    }

    /// Page `id` goes to another place of its own, or shows something else there.
    pub(super) fn under_moved(&mut self, id: u64) {
        if let Some(page) = self.under.pages.get_mut(&id) {
            page.past.outdate();
            page.seen = None;
            self.under.asked.take_if(|(tab, _)| *tab == id);
        }
    }

    /// Light became dark, or dark light: nothing that was seen of any page looks like that now.
    pub(super) fn under_turned(&mut self) {
        for page in self.under.pages.values_mut() {
            page.past.forget();
            page.seen = None;
        }
        (self.under.shown, self.under.asked) = (None, None);
        self.under.glow.draw_again();
    }

    /// Page `id` has the colours of the other theme now, and is seen once more.
    pub(super) fn under_repainted(&mut self, id: u64) {
        if let Some(page) = self.under.pages.get_mut(&id) {
            page.past.forget();
            page.seen = None;
            self.under.shown = None;
            self.under.glow.draw_again();
            self.under.asked.take_if(|(tab, _)| *tab == id);
        }
    }

    /// Shows the page as it is now under the toolbar and on the sidebar. Nothing of the window is drawn
    /// again for it.
    pub(super) fn show_under(&mut self) {
        self.show_on_bar();
        self.show_beside();
    }

    fn show_beside(&mut self) {
        let animated = !self.reduced_motion();
        let (page, scale) = (self.layout.page, self.scale);
        let front = self.page_under().filter(|&id| !self.reader.is_open(id));
        let side = self.layout.sidebar.filter(|side| side.right() > 0.0);
        let Under { glow, pages, side: (sheet, dark), .. } = &mut self.under;
        let there = front.and_then(|id| Some((id, pages.get(&id).filter(|page| !page.now.pinched)?)));
        let (Some((id, there)), Some(side)) = (there, side) else {
            glow.hide(animated && side.is_some());
            return;
        };
        let at = Side {
            down: there.now.down as f32 / scale,
            across: there.now.across as f32 / scale,
            top: page.y / scale,
            seen: page.height / scale,
            wide: side.width / scale,
            tall: side.height / scale,
            sheet: *sheet,
            dark: *dark,
        };
        glow.show(id, &there.past, at, side, scale, animated);
    }

    fn show_on_bar(&mut self) {
        let animated = !self.reduced_motion();
        let Some(id) = self.page_under() else {
            if self.under.shown.take().is_some() {
                self.web.end_cast();
            }
            self.under.asked = None;
            if let Some(wash) = self.under.wash.as_mut() {
                wash.show(false, false);
            }
            return;
        };
        let page = self.layout.page;
        let wide = columns(page.width, self.scale);
        // Come to the front, or of another width: it is seen once where it is.
        if self.under.asked != Some((id, wide)) && !self.transitions.sliding() {
            let turned = self.under.asked.is_some_and(|(tab, _)| tab != id);
            self.under.asked = Some((id, wide));
            if turned {
                for (_, page) in self.under.pages.iter_mut().filter(|(tab, _)| **tab != id) {
                    page.past.shrink(page.now.down as f32 / self.scale);
                }
            }
            self.web.cast(id, wide, true);
        }
        let reading = self.reader.is_open(id);
        let under = &mut self.under;
        let Some(now) = under.pages.get(&id).map(|page| &page.now) else {
            return;
        };
        let band = Band {
            down: now.down as f32 / self.scale,
            across: now.across as f32 / self.scale,
            tall: page.y / self.scale,
            colour: under.band.0,
            dark: under.band.1,
            back: now.back.unwrap_or(0xFF_FFFFFF),
        };
        let same = under.shown.is_some_and(|(tab, ..)| tab == id);
        // A solid heading hides what goes under the toolbar, but at the page's top is what it has there.
        if reading || now.pinched || (now.solid && band.down > 0.0) {
            // What is there fades away, or comes back, as a heading does.
            if let Some(wash) = under.wash.as_mut() {
                wash.show(false, animated && same);
            }
            return;
        }
        let marked = under.mark(&self.scene.shapes, (self.layout.width.max(1.0) as usize, page.y.max(1.0) as usize));
        let shown = (id, band, (page.x.round() as i32, page.width.round() as i32, page.y.round() as i32));
        if marked || under.shown != Some(shown) {
            under.shown = Some(shown);
            under.seen = under.put(id, band, page, self.scale);
        }
        let seen = under.seen;
        if let Some(wash) = under.wash.as_mut() {
            wash.show(seen, animated && same);
        }
    }
}

impl Under {
    /// Gives the wash what of page `id`, which is at `page`, is seen through `band`. Whether anything is.
    fn put(&mut self, id: u64, band: Band, page: RectF, scale: f32) -> bool {
        let (Some(wash), Some(there)) = (self.wash.as_mut(), self.pages.get(&id)) else {
            return false;
        };
        let behind = &mut self.behind;
        let Some((cols, rows)) = there.past.backdrop(band, &mut self.work, &mut behind.blur10, &mut behind.blur16) else {
            return false;
        };
        let grain = GRAIN * scale;
        (behind.cols, behind.rows) = (cols, rows);
        (behind.x, behind.width) = (page.x, page.width);
        (behind.y, behind.height) = (page.y - rows as f32 * grain, rows as f32 * grain);
        let size = under_glass::bar(behind, band.colour, band.dark, &mut self.bar);
        under_glass::glass(behind, band.colour, band.dark, &self.shapes, scale, &mut self.glass);
        let place = WashPlace { x: page.x, width: page.width, bottom: page.y, grain };
        wash.set_dark(band.dark).and_then(|()| wash.put(place, size, &self.bar, &self.glass)).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_as_wide_as_what_is_kept_of_it() {
        assert_eq!(columns(1200.0, 1.0), 300);
        assert_eq!(columns(1201.0, 1.0), 301);
        assert_eq!(columns(3840.0, 2.0), 480);
        assert_eq!(columns(0.0, 1.0), 1);
    }
}
