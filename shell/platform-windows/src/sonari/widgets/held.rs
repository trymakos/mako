//! The Start Page pressed for long: it begins to be arranged, and the widget under the pointer is
//! picked up with it.

use std::time::{Duration, Instant};

use super::Part;
use super::hands::Under;
use crate::app_window::MakoAppWindow;
use crate::sonari::pages::PageHit;
use crate::sonari::{SonariApp, Surface};

/// How long that is, and how far the pointer may stray, in DIPs.
const LONG: Duration = Duration::from_millis(500);
const STRAY: f32 = 4.0;

/// Where and since when the page is pressed.
#[derive(Debug, Default)]
pub(in crate::sonari) struct Held(Option<(Instant, (f32, f32))>);

impl Held {
    fn press(&mut self, now: Instant, at: (f32, f32)) {
        self.0 = Some((now, at));
    }

    pub(in crate::sonari) fn moved(&mut self, (x, y): (f32, f32), s: f32) {
        self.0 = self.0.filter(|(_, (a, b))| (x - a).hypot(y - b) <= STRAY * s);
    }

    pub(in crate::sonari) fn let_go(&mut self) {
        self.0 = None;
    }

    /// It is waited for: frames are asked for meanwhile, and no longer.
    pub(in crate::sonari) fn waits(&self) -> bool {
        self.0.is_some()
    }

    /// Where it was pressed, once it has been for long.
    fn long(&mut self, now: Instant) -> Option<(f32, f32)> {
        self.0.take_if(|(since, _)| now.duration_since(*since) >= LONG).map(|(_, at)| at)
    }
}

/// Whether what is pressed may be pressed for long: a button does what it does, and words are chosen.
fn may_be_held(hit: Option<PageHit>) -> bool {
    match hit {
        Some(PageHit::StartSearch | PageHit::StartCustomize | PageHit::StartAddShortcut) => false,
        Some(PageHit::Widget(_, part)) => matches!(part, Part::Body | Part::Row(_)),
        _ => true,
    }
}

impl SonariApp {
    /// The Start Page is pressed at a point, on `hit`.
    pub(in crate::sonari) fn hold_page(&mut self, hit: Option<PageHit>, at: (f32, f32)) {
        // A private window's is never arranged.
        if !self.private && self.surface() == Surface::Start && may_be_held(hit) {
            self.held.press(Instant::now(), at);
        }
    }

    /// Once it has been pressed for long the page is arranged, and what is there is held.
    pub(in crate::sonari) fn page_held(&mut self, window: &mut MakoAppWindow) {
        let Some((x, y)) = self.held.long(Instant::now()) else {
            return;
        };
        if self.surface() != Surface::Start || self.arranging() {
            return;
        }
        // It is no click any more, nor something to be dragged out of the page.
        self.page_pressed = None;
        self.drop_nothing();
        self.carry.let_go();
        self.arrange(window, None);
        let (under, at) = (self.under(x, y), self.on_board(x, y));
        if let Some(editing) = &mut self.editing
            && let Under::Widget(id) = under
        {
            editing.pointer = (x, y);
            editing.edit.press_widget(id, at, false);
            window.capture_pointer();
        }
        self.mark_editing();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_pointer_that_stays_presses_for_long() {
        let now = Instant::now();
        let mut held = Held::default();
        assert!(!held.waits() && held.long(now).is_none());
        held.press(now, (100.0, 50.0));
        held.moved((103.0, 50.0), 1.0);
        assert!(held.waits() && held.long(now + LONG / 2).is_none());
        assert_eq!(held.long(now + LONG), Some((100.0, 50.0)));
        assert!(!held.waits(), "it is asked for once");
        held.press(now, (100.0, 50.0));
        held.moved((108.0, 50.0), 1.0);
        assert!(!held.waits());
        held.press(now, (100.0, 50.0));
        held.moved((107.0, 50.0), 2.0);
        assert!(held.waits(), "as far on any display");
    }

    #[test]
    fn a_button_of_a_widget_is_no_place_to_hold_it_by() {
        assert!(may_be_held(None) && may_be_held(Some(PageHit::Widget(3, Part::Body))) && may_be_held(Some(PageHit::Widget(3, Part::Row(0)))));
        assert!(!may_be_held(Some(PageHit::Widget(3, Part::Add))) && !may_be_held(Some(PageHit::StartSearch)));
    }
}
