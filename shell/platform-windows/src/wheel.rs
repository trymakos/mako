//! How far a turn of the wheel goes: what Windows sends and what the user set there, made into the
//! distance the Mac would go ([`mako_ui::scroll`]).
//!
//! Every window of Mako asks here, once for each `WM_MOUSEWHEEL` and `WM_MOUSEHWHEEL` it gets. The
//! direction needs nothing: with it reversed in Settings, Windows sends the message reversed.

use std::cell::{Cell, RefCell};
use std::time::Instant;

use mako_ui::RectF;
use mako_ui::scroll::{SmoothScroller, Travel, WheelPace};
use windows::Win32::Foundation::WPARAM;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::{GetCurrentInputMessageSource, IMDT_TOUCHPAD, INPUT_MESSAGE_SOURCE};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageTime, SPI_GETWHEELSCROLLCHARS, SPI_GETWHEELSCROLLLINES, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SystemParametersInfoW, WM_MOUSEHWHEEL,
};

use crate::app_window::AppWindowEvent;

/// What Windows gives for the lines of a notch when the user asked for a page.
const WHEEL_PAGESCROLL: u32 = u32::MAX;

/// The lines a notch goes, for who never changed it in Windows. The Mac's distances are for these.
const USUAL_LINES: f32 = 3.0;
/// The DIPs that fingers went, for what Windows sends as one notch of a touchpad.
const TOUCHPAD_NOTCH: f32 = 100.0;
/// The clock of [`GetTickCount`] goes in steps of up to this many milliseconds.
const TICK: u32 = 16;

/// What the user set in Windows for a notch.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Notch {
    Lines(f32),
    Page,
}

impl Notch {
    fn set_by_user(across: bool) -> Self {
        let mut lines = USUAL_LINES as u32;
        let asked = if across { SPI_GETWHEELSCROLLCHARS } else { SPI_GETWHEELSCROLLLINES };
        let _ = unsafe {
            SystemParametersInfoW(asked, 0, Some((&raw mut lines).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
        };
        if lines == WHEEL_PAGESCROLL { Self::Page } else { Self::Lines(lines as f32) }
    }

    /// `notches` that came at `at` milliseconds, down and right being more than 0.
    fn travel(self, notches: f32, fingers: bool, at: f64, pace: &mut WheelPace) -> Travel {
        match self {
            Self::Lines(lines) if fingers => Travel::Dips(notches * TOUCHPAD_NOTCH * lines / USUAL_LINES),
            Self::Page if fingers => Travel::Dips(notches * TOUCHPAD_NOTCH),
            Self::Lines(lines) => Travel::Lines(pace.lines(at, notches) * lines / USUAL_LINES),
            Self::Page => Travel::Pages(notches),
        }
    }
}

thread_local! {
    /// How fast the wheel turns, up and down and across. One hand turns it, whatever is under it.
    static PACES: RefCell<[WheelPace; 2]> = RefCell::default();
    static BEGAN: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// The milliseconds at which the message that is being handled was sent. Windows' own time for it
/// goes in steps of 16 ms, the length of a whole notch of a fast wheel. So it is the time now,
/// unless the message had to wait.
fn sent_at() -> f64 {
    let began = BEGAN.get().unwrap_or_else(|| {
        let now = Instant::now();
        BEGAN.set(Some(now));
        now
    });
    let now = began.elapsed().as_secs_f64() * 1000.0;
    let waited = unsafe { GetTickCount().wrapping_sub(GetMessageTime() as u32) };
    if (TICK + 1..10_000).contains(&waited) { now - f64::from(waited) } else { now }
}

/// How far the wheel message `msg` that is being handled goes. Down and right are more than 0.
pub(crate) fn travel(msg: u32, wparam: WPARAM) -> Travel {
    let across = msg == WM_MOUSEHWHEEL;
    let turned = f32::from((wparam.0 >> 16) as i16) / 120.0;
    let mut source = INPUT_MESSAGE_SOURCE::default();
    let known = unsafe { GetCurrentInputMessageSource(&mut source) }.is_ok();
    PACES.with_borrow_mut(|paces| {
        Notch::set_by_user(across).travel(
            if across { turned } else { -turned },
            known && source.deviceType == IMDT_TOUCHPAD,
            sent_at(),
            &mut paces[usize::from(across)],
        )
    })
}

/// Lets the scrollbar of what is seen in `view` have `event` first. What comes back is for the rest
/// of the window: nothing when the bar took it, and a pointer that left while it is on the bar.
pub(crate) fn past_bar(
    scroller: &mut SmoothScroller,
    view: RectF,
    scale: f32,
    event: AppWindowEvent,
) -> Option<AppWindowEvent> {
    match event {
        AppWindowEvent::MouseMove { x, y, .. } if scroller.bar_hover(view, (x, y), scale) => {
            return (!scroller.bar_is_held()).then_some(AppWindowEvent::MouseLeave);
        }
        AppWindowEvent::MouseDown { x, y, button: 0, .. } | AppWindowEvent::DoubleClick { x, y, .. }
            if scroller.bar_press(view, (x, y), scale) =>
        {
            return None;
        }
        AppWindowEvent::MouseUp { x, y, button: 0, .. } if scroller.bar_let_go(view, (x, y), scale) => {
            return None;
        }
        AppWindowEvent::MouseLeave => scroller.bar_leave(),
        AppWindowEvent::CaptureLost => scroller.bar_drop(),
        _ => {}
    }
    Some(event)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn last_of(notch: Notch, notches: f32, fingers: bool, gap: f64) -> Travel {
        let mut pace = WheelPace::default();
        (0..12).map(|turn| notch.travel(notches, fingers, turn as f64 * gap, &mut pace)).last().unwrap()
    }

    #[test]
    fn a_wheel_goes_by_what_windows_was_told() {
        let lines = |notch| match last_of(notch, 1.0, false, 20.0) {
            Travel::Lines(lines) => lines,
            other => panic!("{other:?}"),
        };
        let usual = lines(Notch::Lines(3.0));
        assert!((usual - 8.95).abs() < 0.01, "{usual}");
        assert_eq!(lines(Notch::Lines(6.0)), usual * 2.0);
        assert_eq!(lines(Notch::Lines(1.0)), usual / 3.0);
        assert_eq!(lines(Notch::Lines(0.0)), 0.0);
        assert_eq!(last_of(Notch::Page, -1.0, false, 20.0), Travel::Pages(-1.0));
    }

    #[test]
    fn a_touchpad_goes_as_far_as_the_fingers_however_fast() {
        for gap in [4.0, 300.0] {
            assert_eq!(last_of(Notch::Lines(3.0), 0.25, true, gap), Travel::Dips(25.0));
            assert_eq!(last_of(Notch::Lines(6.0), -0.25, true, gap), Travel::Dips(-50.0));
            assert_eq!(last_of(Notch::Page, 0.25, true, gap), Travel::Dips(25.0));
        }
    }

    /// The rest of a window hears nothing of a pointer that is on the scrollbar.
    #[test]
    fn a_window_hears_of_what_the_scrollbar_leaves() {
        let view = RectF::new(0.0, 100.0, 300.0, 400.0);
        let mut list = SmoothScroller::new();
        list.set_bounds(4000.0, 400.0);
        let mods = crate::app_window::WinModifiers::default();
        let mut hears = |event| past_bar(&mut list, view, 1.0, event);
        let moves = |x, y| AppWindowEvent::MouseMove { x, y, mods };
        let down = |x, y| AppWindowEvent::MouseDown { x, y, button: 0, mods };
        let up = |x, y| AppWindowEvent::MouseUp { x, y, button: 0, mods };
        assert!(matches!(hears(moves(50.0, 110.0)), Some(AppWindowEvent::MouseMove { .. })));
        assert!(matches!(hears(moves(295.0, 110.0)), Some(AppWindowEvent::MouseLeave)));
        assert!(hears(down(295.0, 110.0)).is_none());
        assert!(hears(moves(50.0, 200.0)).is_none(), "held, it has the pointer wherever it goes");
        assert!(hears(up(50.0, 200.0)).is_none());
        assert!(hears(up(50.0, 200.0)).is_some());

        // What began elsewhere passes over it.
        assert!(hears(down(50.0, 110.0)).is_some());
        assert!(matches!(hears(moves(295.0, 110.0)), Some(AppWindowEvent::MouseMove { .. })));
        assert!(hears(up(295.0, 110.0)).is_some());
        assert!(hears(AppWindowEvent::MouseDown { x: 295.0, y: 110.0, button: 1, mods }).is_some());
    }
}
