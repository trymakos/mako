//! Choosing with the mouse what is written in a field, the same in all of Sonari's: the address,
//! the searches, the settings, what a question asks for, the name of a group and the sides of the
//! viewport. A press puts the caret, a drag chooses, two clicks choose a word (in the address, as
//! three anywhere, all of it), and with Shift it goes on from the caret. Past an end of the field
//! the words come from under it.

use std::time::{Duration, Instant};

use mako_ui::text::TextEngine;
use mako_ui::widgets::text_field::{Choosing, TextField};
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;

use super::{Damage, SonariApp};
use crate::app_window::MakoAppWindow;

/// How far the pointer goes, in DIPs, before a press is a drag.
const SLACK: f32 = 2.0;
/// How far from the last click another one still goes with it.
const NEAR: f32 = 4.0;

/// A field that is being typed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Address,
    Find,
    /// Of the question in front.
    Sheet,
    /// The search of Sonari's own page, or the address to add to a list of the settings.
    Page,
    Pref,
    GroupName,
    Side,
    /// A number of the print sheet.
    Print,
}

#[derive(Clone, Copy)]
struct Held {
    place: Place,
    /// Where the button went down, in the pixels the field is drawn in.
    from: f32,
    /// None while the field was not drawn yet: it chose all of it as it was pressed.
    choosing: Option<Choosing>,
    moved: bool,
}

#[derive(Clone, Copy)]
struct Click {
    place: Place,
    at: (f32, f32),
    when: Instant,
    /// How many in a row.
    nth: u8,
}

#[derive(Default)]
pub(super) struct Hand {
    held: Option<Held>,
    last: Option<Click>,
}

impl Hand {
    pub(super) fn holds(&self) -> bool {
        self.held.is_some()
    }

    /// Whether words are coming from under an end of the field.
    pub(super) fn pulls(&self) -> bool {
        self.held.and_then(|held| held.choosing).is_some_and(|choosing| choosing.pulls())
    }

    pub(super) fn let_go(&mut self) {
        self.held = None;
    }

    /// How many clicks this press makes in a row, three at most. Windows says which is the second
    /// of two, and the one after it as if it were the first.
    fn clicks(&mut self, place: Place, at: (f32, f32), double: bool, when: Instant, within: Duration, near: f32) -> u8 {
        let before = self.last.filter(|last| {
            let close = (last.at.0 - at.0).abs() <= near && (last.at.1 - at.1).abs() <= near;
            last.place == place && close && when.duration_since(last.when) <= within
        });
        let nth = match before {
            Some(Click { nth: 2.., .. }) => 3,
            _ if double => 2,
            _ => 1,
        };
        self.last = Some(Click { place, at, when, nth });
        nth
    }
}

impl SonariApp {
    fn field_at(&mut self, place: Place) -> Option<&mut TextField> {
        match place {
            Place::Address => self.field_focused.then_some(&mut self.field),
            Place::Find => self.find.as_mut().map(|bar| &mut bar.field),
            Place::Sheet => {
                let n = self.front_sheet()?;
                self.sheets[n].field_mut()
            }
            Place::Page => self.page_search(),
            Place::Pref => self.pref_field.as_mut().map(|(_, field)| field),
            Place::GroupName => self.groups.naming.as_mut().map(|(_, field)| field),
            Place::Side => self.responsive.field_mut(),
            Place::Print => self.print.field_mut(),
        }
    }

    /// Does `work` to the field at `place`, when it is there.
    fn with_field<R>(&mut self, place: Place, work: impl FnOnce(&mut TextField, &mut TextEngine) -> R) -> Option<R> {
        let mut field = std::mem::take(self.field_at(place)?);
        let done = work(&mut field, &mut self.scene.text);
        *self.field_at(place)? = field;
        Some(done)
    }

    /// `x` of the window in the pixels the field is drawn in: two of them are in layers of their own.
    fn inside(&self, place: Place, x: f32) -> f32 {
        match place {
            Place::Find => x - self.find_geom.as_ref().map_or(0.0, |geom| geom.layer.x),
            Place::Sheet => x - self.layout.page.x,
            Place::Print => self.in_print(x),
            _ => x,
        }
    }

    /// The button went down on the words of `place`, which has the keyboard.
    pub(super) fn press_field(&mut self, window: &MakoAppWindow, place: Place, (x, y): (f32, f32), extend: bool, double: bool) {
        // SAFETY: It only reads a setting of Windows'.
        let within = Duration::from_millis(u64::from(unsafe { GetDoubleClickTime() }));
        let clicks = self.hand.clicks(place, (x, y), double, Instant::now(), within, NEAR * self.scale);
        self.field_changed(place);
        let from = self.inside(place, x);
        let choosing = self.with_field(place, |field, text| field.press_at(text, from, clicks, extend)).flatten();
        self.hand.held = Some(Held { place, from, choosing, moved: false });
        window.capture_pointer();
    }

    /// The button went down on a field that begins to be typed in, all of it chosen: a drag
    /// chooses from where it is.
    pub(super) fn hold_field(&mut self, window: &MakoAppWindow, place: Place, x: f32) {
        self.hand.held = Some(Held { place, from: self.inside(place, x), choosing: None, moved: false });
        window.capture_pointer();
    }

    /// The pointer moved. True while it is choosing in a field, and nothing else answers it.
    pub(super) fn choose_moved(&mut self, x: f32) -> bool {
        let Some(mut held) = self.hand.held else {
            return false;
        };
        let at = self.inside(held.place, x);
        if !held.moved && (at - held.from).abs() <= SLACK * self.scale {
            return true;
        }
        held.moved = true;
        let changed = self.with_field(held.place, |field, text| {
            if held.choosing.is_none() {
                held.choosing = field.press_at(text, held.from, 1, false);
            }
            held.choosing.as_mut().is_some_and(|choosing| field.choose_at(text, at, choosing))
        });
        // The field may be gone, with the button still down.
        self.hand.held = changed.is_some().then_some(held);
        if changed == Some(true) {
            self.field_changed(held.place);
        }
        changed.is_some()
    }

    /// The words come from under an end of the field while the pointer is held past it.
    pub(super) fn step_choosing(&mut self, dt: f32) {
        let Some((place, mut choosing)) = self.hand.held.and_then(|held| Some((held.place, held.choosing?))) else {
            return;
        };
        if !choosing.pulls() {
            return;
        }
        let moved = self.with_field(place, |field, text| field.pull(text, &mut choosing, dt));
        match &mut self.hand.held {
            Some(held) if moved.is_some() => held.choosing = Some(choosing),
            held => *held = None,
        }
        if moved == Some(true) {
            self.field_changed(place);
        }
    }

    /// The button came up. True when it chose something: it was no click on what is there.
    pub(super) fn choose_release(&mut self, window: &MakoAppWindow) -> bool {
        let Some(held) = self.hand.held.take() else {
            return false;
        };
        window.release_pointer();
        if held.moved {
            self.pressed = None;
            self.page_pressed = None;
            self.prefs_nav.pressed = None;
        }
        held.moved
    }

    fn field_changed(&mut self, place: Place) {
        match place {
            Place::Address => self.mark_chrome(),
            Place::Find | Place::Sheet | Place::Print => {
                self.list_dirty = true;
                self.mark_chrome();
            }
            Place::Page | Place::Pref | Place::GroupName => self.damage.mark(Damage::Full),
            Place::Side => self.damage.mark(Damage::Redraw),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_third_click_goes_with_the_two_before_it_and_a_late_one_begins_again() {
        let (mut hand, start) = (Hand::default(), Instant::now());
        let mut click = |place, x: f32, double, ms: u64| {
            hand.clicks(place, (x, 10.0), double, start + Duration::from_millis(ms), Duration::from_millis(500), 4.0)
        };
        assert_eq!(click(Place::Find, 50.0, false, 0), 1);
        assert_eq!(click(Place::Find, 51.0, true, 150), 2);
        // Windows takes the third for a first, and the fourth for a second.
        assert_eq!(click(Place::Find, 50.0, false, 300), 3);
        assert_eq!(click(Place::Find, 50.0, true, 450), 3);
        assert_eq!(click(Place::Find, 50.0, false, 1200), 1, "too late");
        assert_eq!(click(Place::Find, 50.0, true, 1300), 2);
        assert_eq!(click(Place::Find, 90.0, false, 1400), 1, "too far");
        assert_eq!(click(Place::Find, 90.0, true, 1500), 2);
        assert_eq!(click(Place::Page, 90.0, false, 1600), 1, "another field");
    }
}
