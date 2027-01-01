//! What the person did in a page a moment ago.
//!
//! The engine says of each window a page opens whether a click was behind it (`IsUserInitiated`), and
//! cannot be taken at its word: a script that Sonari itself runs in a page (`ExecuteScript`) counts as a
//! click there, and Sonari runs some in every page. One that nobody touched could so open windows, those
//! of the installed apps too.
//!
//! So Sonari keeps the last press in each page itself: the mouse, which it hands to the page
//! (`Web::mouse`), and the keys, which pass through its own thread on their way to the window that the
//! engine has there for each page.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use webview2_com::ContentLoadingEventHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use windows::Win32::UI::WindowsAndMessaging::{GWL_STYLE, GetWindowLongW, MSG, WM_KEYDOWN, WM_SYSKEYDOWN, WS_CHILD};

/// For how long what a page opens may still be the doing of a click in it, or of Enter or Space: as
/// long as the engine gives them, so that the page may ask its server something first.
const LASTS: Duration = Duration::from_secs(5);
/// The same of a letter or a digit. It may be a shortcut of the page's, which opens at once; most often
/// it is only written.
const LETTER_LASTS: Duration = Duration::from_secs(1);

thread_local! {
    /// The page that has the keyboard, or had it last.
    static KEYBOARD: RefCell<Option<Touch>> = const { RefCell::new(None) };
    /// What is pressed of the extensions: a button of theirs, their popup, a row of a page's menu. The
    /// engine has the page in front ask for the window that one opens, and does not say whose it is.
    static EXTENSIONS: Touch = Touch::default();
}

/// The person pressed something of an extension's.
pub(in super::super) fn extension_pressed() {
    EXTENSIONS.with(Touch::chosen);
}

/// Hears a message of this thread's before the window it is for: a key pressed in a page is a press there.
pub(in super::super) fn hear_key(msg: &MSG) {
    if !matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN) {
        return;
    }
    let Some(lasts) = key_lasts(msg.wParam.0, msg.lParam.0) else {
        return;
    };
    // The engine's window for a page is inside Sonari's. A key for Sonari's own is no page's.
    // SAFETY: Reads the style of a window of this thread's.
    if unsafe { GetWindowLongW(msg.hwnd, GWL_STYLE) } as u32 & WS_CHILD.0 == 0 {
        return;
    }
    KEYBOARD.with_borrow(|page| {
        if let Some(touch) = page {
            touch.press(Instant::now(), lasts);
        }
    });
}

/// For how long the page may open something for key `vk`; `None` when it opens nothing. A key held
/// comes again and again, and was pressed once.
fn key_lasts(vk: usize, lparam: isize) -> Option<Duration> {
    const ENTER: usize = 0x0D;
    const SPACE: usize = 0x20;
    const WAS_DOWN: isize = 1 << 30;
    match vk {
        _ if lparam & WAS_DOWN != 0 => None,
        ENTER | SPACE => Some(LASTS),
        0x30..=0x39 | 0x41..=0x5A => Some(LETTER_LASTS),
        _ => None,
    }
}

/// Until when what a page opens may be the person's doing. The page's handlers and its window share it.
#[derive(Clone, Debug, Default)]
pub(super) struct Touch(Rc<Cell<Option<Instant>>>);

impl Touch {
    /// That of the extensions' popup.
    pub(super) fn of_extensions() -> Self {
        EXTENSIONS.with(Self::clone)
    }

    /// Has what was pressed in a document of `view` forgotten once another takes its place: nobody
    /// touched that one.
    pub(super) fn follow(&self, view: &ICoreWebView2) {
        let touch = self.clone();
        let mut token = 0i64;
        // SAFETY: An event registration on this thread's page.
        let _ = unsafe {
            view.add_ContentLoading(
                &ContentLoadingEventHandler::create(Box::new(move |_, _| {
                    touch.forget();
                    Ok(())
                })),
                &mut token,
            )
        };
    }

    /// The page has the keyboard from now on.
    pub(super) fn has_keyboard(&self) {
        KEYBOARD.set(Some(self.clone()));
    }

    /// Mouse message `msg` went to the page. The right button asks for a menu, and opens nothing.
    pub(super) fn heard(&self, msg: u32, now: Instant) {
        const LEFT: [u32; 2] = [0x0201, 0x0203];
        const MIDDLE: [u32; 2] = [0x0207, 0x0209];
        const LET_GO: [u32; 2] = [0x0202, 0x0208];
        // What is let go here may have been pressed in the document before this one.
        if LEFT.contains(&msg) || MIDDLE.contains(&msg) || LET_GO.contains(&msg) && self.0.get().is_some() {
            self.press(now, LASTS);
        }
    }

    /// The person pressed something of Sonari's or of Windows' that stands for the page, which hears of
    /// it: a list of its own, a notice.
    pub(super) fn chosen(&self) {
        self.press(Instant::now(), LASTS);
    }

    fn press(&self, now: Instant, lasts: Duration) {
        self.0.set(self.0.get().max(Some(now + lasts)));
    }

    fn forget(&self) {
        self.0.set(None);
    }

    /// Whether the person clicked in it, or pressed Enter or Space, after `then`.
    pub(super) fn is_after(&self, then: Instant) -> bool {
        self.0.get().is_some_and(|until| until > then + LASTS)
    }

    /// Whether what the page does now may be the person's doing.
    pub(super) fn is_fresh(&self, now: Instant) -> bool {
        self.0.get().is_some_and(|until| now < until)
    }

    /// Whether a window that the page asks for now, or an extension in its name, may be the person's
    /// doing: one of its own, or that of the app whose address it goes to.
    pub(super) fn opens(&self, now: Instant) -> bool {
        self.is_fresh(now) || EXTENSIONS.with(|extensions| extensions.is_fresh(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT_DOWN: u32 = 0x0201;
    const LEFT_UP: u32 = 0x0202;
    const MIDDLE_UP: u32 = 0x0208;

    #[test]
    fn a_page_nobody_touched_opens_nothing() {
        let (touch, now) = (Touch::default(), Instant::now());
        assert!(!touch.is_fresh(now));
        // Nor one the mouse only went over, turned the wheel on or asked a menu of.
        for msg in [0x0200, 0x0204, 0x0205, 0x0206, 0x020A, 0x020B, 0x020C, 0x020E, 0x02A3] {
            touch.heard(msg, now);
            assert!(!touch.is_fresh(now), "{msg:x}");
        }
    }

    #[test]
    fn a_click_lasts_long_enough_to_ask_the_server_and_no_longer() {
        let now = Instant::now();
        for down in [LEFT_DOWN, 0x0203, 0x0207, 0x0209] {
            let touch = Touch::default();
            touch.heard(down, now);
            assert!(touch.is_fresh(now) && touch.is_fresh(now + Duration::from_secs(4)), "{down:x}");
            assert!(!touch.is_fresh(now + LASTS), "{down:x}");
        }
    }

    #[test]
    fn a_button_held_long_counts_from_when_it_is_let_go() {
        let (touch, now) = (Touch::default(), Instant::now());
        touch.heard(LEFT_DOWN, now);
        let later = now + Duration::from_secs(8);
        assert!(!touch.is_fresh(later));
        touch.heard(LEFT_UP, later);
        assert!(touch.is_fresh(later));
    }

    #[test]
    fn a_document_has_only_the_clicks_made_in_it() {
        let (touch, now) = (Touch::default(), Instant::now());
        touch.heard(LEFT_DOWN, now);
        touch.forget();
        assert!(!touch.is_fresh(now), "the click on the link that led here");
        // The button came up in the new one.
        for up in [LEFT_UP, MIDDLE_UP] {
            touch.heard(up, now);
            assert!(!touch.is_fresh(now), "{up:x}");
        }
        touch.heard(LEFT_DOWN, now);
        assert!(touch.is_fresh(now));
    }

    #[test]
    fn enter_and_space_are_clicks_and_a_letter_is_a_shortcut_for_a_moment() {
        const REPEATED: isize = 1 << 30;
        for vk in [0x0D, 0x20] {
            assert_eq!(key_lasts(vk, 0x1C_0001), Some(LASTS));
            assert_eq!(key_lasts(vk, 0x1C_0001 | REPEATED), None, "held, it was pressed once");
        }
        assert_eq!([usize::from(b'O'), usize::from(b'7')].map(|vk| key_lasts(vk, 1)), [Some(LETTER_LASTS); 2]);
        // Tab, Shift, Ctrl, Alt, Esc, Page Down, an arrow, F5.
        for vk in [0x09, 0x10, 0x11, 0x12, 0x1B, 0x22, 0x28, 0x74] {
            assert_eq!(key_lasts(vk, 1), None, "{vk:x}");
        }
        // What is written after a click takes nothing from it.
        let (touch, now) = (Touch::default(), Instant::now());
        touch.press(now, LASTS);
        touch.press(now, LETTER_LASTS);
        assert!(touch.is_fresh(now + LETTER_LASTS));
    }

    #[test]
    fn a_click_from_before_says_nothing_of_after() {
        let (touch, now) = (Touch::default(), Instant::now());
        touch.press(now, LASTS);
        assert!(touch.is_after(now.checked_sub(Duration::from_millis(1)).unwrap()) && !touch.is_after(now));
        touch.press(now + Duration::from_secs(1), LETTER_LASTS);
        assert!(!touch.is_after(now), "nor does a letter");
    }

    #[test]
    fn what_an_extension_opens_for_a_press_of_its_own_comes() {
        let (page, now) = (Touch::default(), Instant::now());
        assert!(!page.opens(now));
        // Its button, which has no page; then its popup.
        extension_pressed();
        assert!(page.opens(now) && !page.is_fresh(now));
        EXTENSIONS.with(Touch::forget);
        Touch::of_extensions().heard(LEFT_DOWN, now);
        assert!(page.opens(now) && !page.opens(now + LASTS));
    }

    #[test]
    fn a_key_is_only_of_the_page_that_has_the_keyboard() {
        let (one, other, now) = (Touch::default(), Touch::default(), Instant::now());
        one.has_keyboard();
        other.has_keyboard();
        // For no window of the engine's: Sonari's own field has the keyboard.
        hear_key(&MSG { message: WM_KEYDOWN, wParam: windows::Win32::Foundation::WPARAM(0x0D), ..MSG::default() });
        assert!(!one.is_fresh(now) && !other.is_fresh(now));
        KEYBOARD.with_borrow(|page| page.as_ref().unwrap().press(now, LASTS));
        assert!(other.is_fresh(now) && !one.is_fresh(now));
    }
}
