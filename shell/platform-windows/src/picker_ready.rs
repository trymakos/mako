//! What passes between Mako and a Finder that stands ready to pick files, unseen: a message to its
//! window with all that is known of who asks ([`PickerTold`]), as often as more is. The answer goes
//! to a file, as that of a Finder that was opened for it does.
//!
//! It is a message, and nothing that both hold: Mako may run as an administrator, and the Finder
//! never does. Windows lets what has more rights send to what has less.

use finder_core::PickerTold;
use shell_core::ScreenRect;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    SMTO_ABORTIFHUNG, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageTimeoutW, SetWindowPos, WM_COPYDATA,
};

use crate::dpi::dialog_rect;

/// What the window answers when it took what it was told.
pub(crate) const TAKEN: isize = 1;
/// Tells these messages from what others may send a window: "Mako", in letters.
const TOLD: usize = 0x4D61_6B6F;
/// The most that one is waited for. The Finder that stands ready has nothing else to do.
const TAKES_WITHIN_MS: u32 = 500;
/// The size of its window, in DIPs.
pub(crate) const SIZE: (i32, i32) = (940, 620);

/// Tells `window` what is known. `false` when it did not take it, as before it is all there.
pub(crate) fn tell(window: HWND, told: &PickerTold) -> bool {
    let Ok(mut text) = serde_json::to_vec(told) else {
        return false;
    };
    let data = COPYDATASTRUCT {
        dwData: TOLD,
        cbData: text.len() as u32,
        lpData: text.as_mut_ptr().cast(),
    };
    let mut answer = 0usize;
    // SAFETY: Both outlive the call, which waits for the window to have read them.
    unsafe {
        SendMessageTimeoutW(
            window,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&raw const data as isize),
            SMTO_ABORTIFHUNG,
            TAKES_WITHIN_MS,
            Some(&raw mut answer),
        );
    }
    answer as isize == TAKEN
}

/// What a message tells, if it is one of these.
pub(crate) fn told_in(msg: u32, lparam: isize) -> Option<PickerTold> {
    if msg != WM_COPYDATA {
        return None;
    }
    // SAFETY: Windows has copied both the message's data and what it points to into this process.
    let text = unsafe {
        let data = (lparam as *const COPYDATASTRUCT).as_ref()?;
        if data.dwData != TOLD || data.lpData.is_null() {
            return None;
        }
        std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize)
    };
    serde_json::from_slice(text).ok()
}

/// Puts the window, which nobody sees yet, over who asks.
pub(crate) fn put_over(window: HWND, over: Option<ScreenRect>) {
    let rect = dialog_rect(over, SIZE.0, SIZE.1);
    // Twice: on a display of another scale Windows changes its size on the way there.
    for _ in 0..2 {
        // SAFETY: Moves a window of the caller's own.
        let _ = unsafe {
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            SetWindowPos(window, None, rect.x, rect.y, rect.width, rect.height, flags)
        };
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use finder_core::{PickerMode, PickerRequest};

    use super::*;

    #[test]
    fn what_is_told_arrives_as_it_left_and_nothing_else_is_taken_for_it() {
        let initial_dir = Some(PathBuf::from(r"C:\A folder\ção"));
        let request = PickerRequest { mode: PickerMode::SaveFile, initial_dir, ..Default::default() };
        let told = PickerTold { request, result: PathBuf::from(r"C:\Temp\a.json"), is_all: true };
        let mut text = serde_json::to_vec(&told).unwrap();
        let mut data = |what, length| COPYDATASTRUCT {
            dwData: what,
            cbData: length,
            lpData: text.as_mut_ptr().cast(),
        };
        let whole = serde_json::to_vec(&told).unwrap().len() as u32;
        let read = |msg, data: &COPYDATASTRUCT| told_in(msg, &raw const *data as isize);
        assert_eq!(read(WM_COPYDATA, &data(TOLD, whole)), Some(told));
        assert_eq!(read(WM_COPYDATA, &data(1, whole)), None, "another program's");
        assert_eq!(read(WM_COPYDATA, &data(TOLD, whole / 2)), None, "only half of it came");
        assert_eq!(read(WM_COPYDATA + 1, &data(TOLD, whole)), None);
        assert_eq!(told_in(WM_COPYDATA, 0), None);
    }

    #[test]
    fn a_window_that_is_not_there_took_nothing() {
        assert!(!tell(HWND(3 as *mut _), &PickerTold::default()));
    }
}
