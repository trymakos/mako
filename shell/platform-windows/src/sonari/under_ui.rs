//! Shows what of the page went out at its top under the toolbar (see `under_bar.rs`), and has the
//! engine give what that takes.

use std::collections::HashMap;

use super::under_bar::{Band, GRAIN, Past, Scrolled, Seen, Shot, Work};
use super::web::Note;
use super::*;
use crate::comp_backdrop::{Discs, Wash};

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
    shown: Option<Shown>,
    /// Whether there was anything of it to be seen.
    seen: bool,
    /// The tab whose page was last asked for a picture as it came to the front or changed its size.
    asked: Option<(u64, u32)>,
    pixels: Vec<u32>,
    work: Work,
}

impl Under {
    pub(super) fn new(window: &MakoAppWindow) -> Self {
        Self { wash: window.wash(), ..Self::default() }
    }

    /// What was drawn is gone with its device.
    pub(super) fn draw_again(&mut self) {
        self.shown = None;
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

/// The marbles, whose colours say what each does. `None` for Windows' own buttons.
fn marbles(lights: &mako_chrome::TrafficLightsLayout) -> Option<Discs> {
    let across = [lights.close, lights.minimize, lights.maximize].map(|disc| disc.x.round() as i32);
    (!super::win_buttons::are_windows(lights)).then(|| (across, lights.close.y.round() as i32, lights.close.width.round() as i32))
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
                let hides = said.solid || said.pinched || self.reader.is_open(id);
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

    /// Shows the page as it is now under the toolbar.
    pub(super) fn show_under(&mut self) {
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
        let (Some(wash), Some(there)) = (under.wash.as_mut(), under.pages.get(&id)) else {
            return;
        };
        let now = &there.now;
        let plain = reading || now.pinched || now.solid;
        let band = Band {
            down: now.down as f32 / self.scale,
            across: now.across as f32 / self.scale,
            tall: page.y / self.scale,
            colour: under.band.0,
            dark: under.band.1,
            back: now.back.unwrap_or(0xFF_FFFFFF),
        };
        let shown = (id, band, (page.x.round() as i32, page.width.round() as i32, page.y.round() as i32));
        if plain {
            // What is there fades away, or comes back, as a heading does.
            wash.show(false, animated && under.shown.is_some_and(|(tab, ..)| tab == id));
            return;
        }
        if under.shown == Some(shown) {
            wash.show(under.seen, animated);
            return;
        }
        let same = under.shown.is_some_and(|(tab, ..)| tab == id);
        under.shown = Some(shown);
        let drawn = there.past.through(band, &mut under.work, &mut under.pixels);
        let put = drawn.is_some_and(|size| {
            let there = wash.set_dark(under.band.1).and_then(|()| wash.keep(marbles(&self.layout.lights)));
            there.and_then(|()| wash.put(page.x, page.width, page.y, GRAIN * self.scale, size, &under.pixels)).is_ok()
        });
        under.seen = put;
        wash.show(put, animated && same);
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
