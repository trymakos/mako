//! Mako's own apps (Finder, Settings) opening with the same animation as a window brought
//! forward from the Dock, however they were opened.
//!
//! From outside, a new window can only be seen once it is on screen, which is too late to
//! cover it without a flash. Mako's apps cooperate instead: each draws its first frame while
//! its window is still hidden, then posts [`ask_message`] to the shell's animation overlay with
//! its window, and waits (at most [`REPLY_WAIT`]) for [`reply_message`]. By then the shell has
//! put a copy of the screen on the overlay, so the window shows under it and the shell grows it
//! in over the copy. Without the shell, or with the animation off, the reply says so (or never
//! comes) and the window simply shows.
//!
//! An app says that a window is coming ([`tell_coming`]) as soon as it has made it, and its first frame
//! is still to be drawn: what the shell needs time for is begun then. The copy goes under the menus and
//! the panels that are over the apps, and has nothing of them, so they go by themselves over the window.
//! A shell that does this says so ([`MENUS_STAY_OVER`]); for one that does not, the app takes them off
//! before it asks ([`copies_menus`]).
//!
//! They ask the same way as they close ([`request_close_cover`]): what a window draws is let go of
//! while it is still on screen, so it would be seen empty, and its close animated from that.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
#[cfg(not(test))]
use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
use windows::Win32::UI::WindowsAndMessaging::{
    GetPropW, IsIconic, IsWindowVisible, MSG, MSG_WAIT_FOR_MULTIPLE_OBJECTS_EX_FLAGS,
    MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostMessageW, QS_POSTMESSAGE,
    QS_SENDMESSAGE, RegisterWindowMessageW,
};
use windows::core::{PCWSTR, w};

/// Window class of the shell's animation overlay, which takes the requests.
pub(super) const OVERLAY_CLASS: PCWSTR = w!("MakoWinAnimOverlay");

/// A property of that window: the shell puts its copy of the screen under Mako's menus and panels that
/// are over the apps, and has none of them in it. Sonari is installed by itself, so the shell it meets
/// may be from before this, and says nothing.
const MENUS_STAY_OVER: PCWSTR = w!("Mako.WinAnim.MenusStayOver.v1");

/// The longest an app holds its window back waiting for the shell. Covering takes one screen
/// copy and one composed frame, a few tens of milliseconds.
pub(crate) const REPLY_WAIT: Duration = Duration::from_millis(250);

/// What an app asks the shell to do with its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    /// To cover the screen where it is about to show.
    Opening,
    /// To put its picture over it, as it is about to go.
    Closing,
}

impl Ask {
    fn of(lparam: LPARAM) -> Self {
        if lparam.0 == 0 { Self::Opening } else { Self::Closing }
    }

    const fn lparam(self) -> LPARAM {
        LPARAM(match self {
            Self::Opening => 0,
            Self::Closing => 1,
        })
    }
}

/// How long an app that closes waits for its picture to be over it: one composed frame, and at
/// most a capture of it.
const CLOSE_REPLY_WAIT: Duration = Duration::from_millis(120);

/// App to shell: `WPARAM` is the window, `LPARAM` what is asked for it ([`Ask`]).
pub(crate) fn ask_message() -> u32 {
    static MSG_ID: OnceLock<u32> = OnceLock::new();
    // SAFETY: Registers (or looks up) a system-wide message name.
    *MSG_ID.get_or_init(|| unsafe { RegisterWindowMessageW(w!("Mako.WinAnim.WindowOpening.v1")) })
}

/// App to shell: the window in `WPARAM` is made, with the shadow in `LPARAM` if it has one of its own,
/// and is to be shown once it is drawn. A message of its own, which a shell from before it lets pass:
/// it takes no answer.
fn coming_message() -> u32 {
    static MSG_ID: OnceLock<u32> = OnceLock::new();
    // SAFETY: Registers (or looks up) a system-wide message name.
    *MSG_ID.get_or_init(|| unsafe { RegisterWindowMessageW(w!("Mako.WinAnim.WindowComing.v1")) })
}

/// App side: tells the shell that `hwnd` is made and will be shown, for [`request_cover`] to be
/// answered sooner. Nothing waits for it.
pub(crate) fn tell_coming(hwnd: HWND) {
    let coming = coming_message();
    if coming != 0
        && let Some(shell) = overlay()
    {
        let shadow =
            crate::settings_shadow::window_under(hwnd).map_or(0, |shadow| shadow.0 as isize);
        // SAFETY: Posts to the shell's window; one that is gone is only refused.
        let _ =
            unsafe { PostMessageW(Some(shell), coming, WPARAM(hwnd.0 as usize), LPARAM(shadow)) };
    }
}

/// Shell to app: `WPARAM` is 1 when the cover is up, 0 when the window should just show.
fn reply_message() -> u32 {
    static MSG_ID: OnceLock<u32> = OnceLock::new();
    // SAFETY: Registers (or looks up) a system-wide message name.
    *MSG_ID.get_or_init(|| unsafe {
        RegisterWindowMessageW(w!("Mako.WinAnim.WindowOpeningReply.v1"))
    })
}

/// App side: asks the shell to cover the screen for `hwnd`, which is hidden and has its first
/// frame drawn, and waits for the answer. Call right before showing it. Returns whether the
/// cover is up; either way the caller shows the window next.
pub(crate) fn request_cover(hwnd: HWND) -> bool {
    request(hwnd, Ask::Opening, REPLY_WAIT)
}

/// App side: asks the shell to hold `hwnd`'s picture over it, and waits for the answer. Call with
/// the window still as it was, right before letting go of what it draws and destroying it.
pub(crate) fn request_close_cover(hwnd: HWND) -> bool {
    // SAFETY: Read-only state queries of the caller's window.
    let shown = unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() };
    shown && request(hwnd, Ask::Closing, CLOSE_REPLY_WAIT)
}

/// The overlay of a test, asked instead of the shell's that runs.
#[cfg(test)]
pub(super) static TEST_OVERLAY: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

#[cfg(test)]
fn overlay() -> Option<HWND> {
    let raw = TEST_OVERLAY.load(std::sync::atomic::Ordering::Acquire);
    (raw != 0).then_some(HWND(raw as *mut c_void))
}

#[cfg(not(test))]
fn overlay() -> Option<HWND> {
    // SAFETY: Looks the shell's overlay window up by its class.
    unsafe { FindWindowW(OVERLAY_CLASS, PCWSTR::null()) }.ok()
}

/// App side: whether there is a shell, and one whose copy of the screen has the menus and the panels that
/// are still on it: they would stand still there. Without a shell there is no copy.
pub(crate) fn copies_menus() -> bool {
    overlay().is_some_and(has_menus_in_its_copy)
}

fn has_menus_in_its_copy(shell: HWND) -> bool {
    // SAFETY: Reads a mark of a window. One that cannot be read is as good as none.
    unsafe { GetPropW(shell, MENUS_STAY_OVER) }.is_invalid()
}

fn request(hwnd: HWND, what: Ask, wait: Duration) -> bool {
    let (ask, reply) = (ask_message(), reply_message());
    if ask == 0 || reply == 0 {
        return false;
    }
    // SAFETY: Posts to the shell's overlay window, if there is one.
    let posted = unsafe {
        overlay().is_some_and(|overlay| {
            PostMessageW(Some(overlay), ask, WPARAM(hwnd.0 as usize), what.lparam()).is_ok()
        })
    };
    if !posted {
        return false;
    }
    let deadline = Instant::now() + wait;
    loop {
        let mut msg = MSG::default();
        // SAFETY: Takes only the reply addressed to this window; sent messages are delivered.
        if unsafe { PeekMessageW(&mut msg, Some(hwnd), reply, reply, PM_REMOVE) }.as_bool() {
            return msg.wParam.0 != 0;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        // SAFETY: Sleeps until a message arrives for this thread or the time is up.
        unsafe {
            MsgWaitForMultipleObjectsEx(
                None,
                (left.as_millis() as u32).max(1),
                QS_POSTMESSAGE | QS_SENDMESSAGE,
                MSG_WAIT_FOR_MULTIPLE_OBJECTS_EX_FLAGS(0),
            );
        }
    }
}

thread_local! {
    /// Windows that asked for a cover, queued by the overlay's window procedure for the worker.
    static REQUESTS: RefCell<Vec<(isize, Ask)>> = const { RefCell::new(Vec::new()) };
}

/// Shell side, from the overlay's window procedure: queues a request. Returns whether `msg`
/// was one.
pub(super) fn take_overlay_message(msg: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
    let ask = ask_message();
    if ask == 0 || msg != ask {
        return false;
    }
    REQUESTS.with(|q| q.borrow_mut().push((wparam.0 as isize, Ask::of(lparam))));
    true
}

/// Shell side: the windows that asked since last time.
pub(super) fn drain_requests() -> Vec<(isize, Ask)> {
    REQUESTS.with(|q| std::mem::take(&mut *q.borrow_mut()))
}

/// Shell side: lets the app show its window, or go on closing it.
pub(super) fn reply(raw: isize, covered: bool) {
    let reply = reply_message();
    if reply == 0 {
        return;
    }
    // SAFETY: Posts to a window that may already be gone (then it simply fails).
    let _ = unsafe {
        PostMessageW(
            Some(HWND(raw as *mut c_void)),
            reply,
            WPARAM(usize::from(covered)),
            LPARAM(0),
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, HWND_MESSAGE, SetPropW, WINDOW_EX_STYLE, WINDOW_STYLE,
    };

    #[test]
    fn a_shell_from_before_menus_stayed_over_says_nothing_of_it() {
        // SAFETY: A window for messages alone, which is never on a screen, ended here.
        unsafe {
            let class = w!("STATIC");
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            );
            let shell = window.unwrap();
            assert!(has_menus_in_its_copy(shell));
            SetPropW(
                shell,
                MENUS_STAY_OVER,
                Some(HANDLE(std::ptr::without_provenance_mut(1))),
            )
            .unwrap();
            assert!(!has_menus_in_its_copy(shell));
            let _ = DestroyWindow(shell);
        }
    }

    #[test]
    fn a_window_that_is_coming_asks_for_nothing_yet() {
        let coming = coming_message();
        assert!(
            coming != 0 && coming != ask_message(),
            "a shell from before it must not take it for an ask"
        );
        assert!(!take_overlay_message(coming, WPARAM(7), LPARAM(0)));
        assert!(drain_requests().is_empty(), "there is nothing to answer");
    }

    #[test]
    fn an_app_that_opens_and_one_that_closes_are_told_apart() {
        let ask = ask_message();
        assert_ne!(ask, 0);
        assert!(!take_overlay_message(ask - 1, WPARAM(7), LPARAM(0)));
        // An app of before it could ask as it closes sends its window alone.
        assert!(take_overlay_message(ask, WPARAM(7), LPARAM(0)));
        assert!(take_overlay_message(ask, WPARAM(9), Ask::Closing.lparam()));
        assert_eq!(drain_requests(), [(7, Ask::Opening), (9, Ask::Closing)]);
        assert!(drain_requests().is_empty());
    }
}
