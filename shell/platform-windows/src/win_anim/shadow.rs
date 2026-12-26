//! The shadow of a Mako window, drawn along with it as it opens, closes, goes into the Dock and
//! comes back.
//!
//! A Mako app draws its window's shadow on another window, right beneath it (`settings_shadow`),
//! where Windows draws every other app's. The overlay used to animate the window alone. As it opens
//! that shadow is under the copy of the screen the window grows over, so it was seen only once the
//! overlay went: all of it, in one frame. As it closes it went in one frame too, before the window.
//!
//! So the overlay draws the shadow itself, worked out as the app does (`shadow_ps`) from what the
//! app left on its window ([`Cast`]). There must never be two of them, nor none:
//!
//! - Over a copy of the screen the app's own is not seen, and the overlay's is drawn. With the
//!   window at its place the two are the same to the pixel, and one takes over from the other.
//! - With nothing drawn behind the window, the overlay's is drawn only once the app's own is gone.
//!   It goes at a moment only the app knows, so the first frame of a window that is about to go is
//!   held over a copy of the screen around it ([`Behind`]): the app's own goes under that, and the
//!   overlay's is in its place as the window sets off. One that comes back has such a copy behind it
//!   for the end of its way, before it is told to show.
//!
//! The windows of other apps say nothing of a shadow, and keep the one Windows draws for them.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use shell_core::ScreenRect;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};

use super::capture::{
    GpuTexture, capture_screen_crop_gpu, monitor_bounds_for_rect, screen_crop_to_gpu,
    work_area_for_rect,
};
use super::renderer::AnimKind;
use crate::dcomp::DCompAlone;
use crate::dock_capture::{CaptureSource, intersection};
use crate::settings_shadow::{Cast, cast_by};

/// The longest the copy of the screen around a window is waited for (it takes about 1 ms).
const COPY_WAIT: Duration = Duration::from_millis(8);
/// The same in the middle of a motion, which has to fit in a refresh.
const COPY_WAIT_MOVING: Duration = Duration::from_millis(3);
/// How fast it follows a window that comes to the front, or leaves it: some 0.1 s in all.
const FOLLOW: f32 = 0.03;

/// The shadow drawn with a window that moves.
#[derive(Clone)]
pub(crate) struct MovingShadow {
    pub(crate) cast: Cast,
    /// How dark its two parts are now, on their way to what the window says (`Cast::strengths`).
    pub(crate) strengths: [f32; 2],
    /// Where it may be drawn when nothing is behind the window on the overlay: not on the menu bar,
    /// which is over the windows and their shadows.
    pub(crate) area: ScreenRect,
    /// Whether the app's own is on screen, seen or not.
    pub(crate) own_shown: bool,
    /// What was around the place of a window that comes back as it set off, for when there is no
    /// newer copy at the end of its way.
    pub(super) before: Option<Behind>,
    /// When it was last brought up to date.
    last: Option<Instant>,
}

/// A copy of the screen around a window.
#[derive(Clone)]
pub(super) struct Behind {
    pub(super) tex: GpuTexture,
    pub(super) rect: ScreenRect,
    /// Whether the Dock is left out of it.
    pub(super) without_dock: bool,
}

impl MovingShadow {
    /// The shadow of `hwnd`, whose place is `window`, for an animation of `kind`. `None`: it says
    /// nothing of one, or it is not what moves.
    pub(crate) fn of(hwnd: isize, kind: AnimKind, window: ScreenRect) -> Option<Self> {
        if matches!(kind, AnimKind::ScaleMaximize | AnimKind::ScaleUnmaximize) {
            return None;
        }
        let mut cast = cast_by(HWND(hwnd as *mut c_void))?;
        // It says how it was as it was minimized, which another window coming to the front may have
        // told it already; it comes back to be the one in front.
        cast.active |= kind == AnimKind::GenieRestore;
        Some(Self::new(cast, work_area_for_rect(window)))
    }

    pub(crate) fn new(cast: Cast, area: ScreenRect) -> Self {
        Self {
            cast,
            strengths: cast.strengths(),
            area,
            own_shown: own_shown(cast),
            before: None,
            last: None,
        }
    }

    /// Looks at the window again, once a frame. `lands`: it ends as the window itself, which may
    /// have come to the front, or changed its look, since.
    pub(crate) fn follow(&mut self, hwnd: isize, lands: bool, now: Instant) {
        let hwnd = HWND(hwnd as *mut c_void);
        // SAFETY: Read-only state queries on a window that may be gone.
        let there = unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() };
        if lands && there {
            let says = cast_by(hwnd);
            self.cast = says.unwrap_or(self.cast);
            self.lean_to(says.map_or([0.0; 2], Cast::strengths), now);
        }
        self.own_shown = own_shown(self.cast);
    }

    fn lean_to(&mut self, to: [f32; 2], now: Instant) {
        let since = now.saturating_duration_since(self.last.replace(now).unwrap_or(now));
        let left = (-since.as_secs_f32() / FOLLOW).exp();
        for (is, to) in self.strengths.iter_mut().zip(to) {
            let off = (*is - to) * left;
            // Closer than it can be seen.
            *is = if off.abs() < 1.0 / 512.0 { to } else { to + off };
        }
    }

    /// The window's place with all of the shadow around it.
    pub(crate) fn around(&self, window: ScreenRect) -> ScreenRect {
        let margin = self.cast.margin();
        ScreenRect::new(
            window.x - margin,
            window.y - margin,
            window.width + 2 * margin,
            window.height + 2 * margin,
        )
    }
}

fn own_shown(cast: Cast) -> bool {
    // SAFETY: Read-only state query on a window that may be gone.
    unsafe { IsWindowVisible(HWND(cast.window as *mut c_void)) }.as_bool()
}

impl Behind {
    /// The screen where `window` and its `shadow` are, as it is now, without the Dock, the menu bar
    /// and the overlay. `None` when it is not there at once, or would lack a window that showed or
    /// moved just now, whose shadow it is for.
    pub(super) fn at_once(
        dcomp: &DCompAlone,
        sources: &[CaptureSource],
        shadow: &MovingShadow,
        window: ScreenRect,
        moving: bool,
    ) -> Option<Self> {
        let rect = Self::place(shadow, window);
        let wait = if moving { COPY_WAIT_MOVING } else { COPY_WAIT };
        let (device, context) = (dcomp.device(), dcomp.immediate_context());
        let tex = capture_screen_crop_gpu(device, context, sources, rect, true, wait)?;
        Some(Self { tex, rect, without_dock: true })
    }

    /// The same, from Windows, with all that is on the screen in it: some 10 ms, so never in the
    /// middle of a motion, nor with one on the overlay.
    pub(super) fn from_screen(
        dcomp: &DCompAlone,
        shadow: &MovingShadow,
        window: ScreenRect,
    ) -> Option<Self> {
        let rect = Self::place(shadow, window);
        let tex = screen_crop_to_gpu(dcomp.device(), rect)?;
        Some(Self { tex, rect, without_dock: false })
    }

    fn place(shadow: &MovingShadow, window: ScreenRect) -> ScreenRect {
        let display = intersection(shadow.around(window), monitor_bounds_for_rect(window));
        intersection(display, shadow.area)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cast(active: bool, dark: bool) -> Cast {
        Cast { window: 0, radius: 26.0, dpi: 1.0, active, dark }
    }

    #[test]
    fn a_window_that_says_nothing_of_a_shadow_has_none_drawn() {
        let place = ScreenRect::new(100, 100, 400, 300);
        for kind in [AnimKind::ScaleActivate, AnimKind::ScaleClose, AnimKind::GenieMinimize] {
            assert!(MovingShadow::of(0x10, kind, place).is_none());
        }
    }

    #[test]
    fn it_goes_to_the_look_of_the_window_without_a_jump() {
        let area = ScreenRect::new(0, 28, 1920, 1052);
        let mut shadow = MovingShadow::new(cast(false, true), area);
        assert_eq!(shadow.strengths, cast(false, true).strengths());
        let (from, to) = (shadow.strengths, cast(true, true).strengths());
        let mut now = Instant::now();
        shadow.lean_to(to, now);
        assert_eq!(shadow.strengths, from, "nothing in no time");
        for _ in 0..24 {
            let before = shadow.strengths[0];
            now += Duration::from_micros(8333);
            shadow.lean_to(to, now);
            let step = shadow.strengths[0] - before;
            assert!((0.0..0.06).contains(&step), "{step}");
        }
        assert_eq!(shadow.strengths, to, "there by the end of an opening");
    }

    #[test]
    fn it_takes_its_margin_on_every_side() {
        let shadow = MovingShadow::new(Cast { dpi: 1.5, ..cast(true, false) }, ScreenRect::default());
        let around = shadow.around(ScreenRect::new(200, 150, 640, 400));
        assert_eq!(around, ScreenRect::new(110, 60, 820, 580));
    }
}
