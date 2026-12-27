//! The Windows clipboard: plain text, for the text field's copy, cut and paste, and a picture to be
//! pasted elsewhere.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use shell_core::IconBitmap;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::core::w;

use mako_ui::widgets::text_field::Clipboard;
use crate::tracker::to_wide_null;

/// Longest text taken from the clipboard for single-line fields, in UTF-16 units.
const MAX_PASTE_UNITS: usize = 16 * 1024;
/// Longest multi-line text taken from the clipboard for rich editors (e.g. Mako Notes).
const MAX_EDITOR_PASTE_UNITS: usize = 256 * 1024;

pub(crate) struct SystemClipboard;

impl SystemClipboard {
    /// Reads multi-line clipboard text up to 512 KiB UTF-16 (normalizing nothing).
    pub(crate) fn editor_text(&mut self) -> Option<String> {
        read_clipboard_text(MAX_EDITOR_PASTE_UNITS)
    }
}

fn read_clipboard_text(max_units: usize) -> Option<String> {
    // SAFETY: Standard Win32 clipboard read: the handle stays the clipboard's, and the
    // locked block is read no further than its own size.
    unsafe {
        OpenClipboard(None).ok()?;
        let text = GetClipboardData(u32::from(CF_UNICODETEXT.0)).ok().and_then(|data| {
            let block = HGLOBAL(data.0);
            let units = (GlobalSize(block) / 2).min(max_units);
            let ptr = GlobalLock(block).cast::<u16>();
            if ptr.is_null() {
                return None;
            }
            let wide = std::slice::from_raw_parts(ptr, units);
            let end = wide.iter().position(|&unit| unit == 0).unwrap_or(units);
            let text = String::from_utf16_lossy(&wide[..end]);
            let _ = GlobalUnlock(block);
            Some(text)
        });
        let _ = CloseClipboard();
        text
    }
}

/// Gives the clipboard `bytes` as `format`.
///
/// # Safety
/// The clipboard is open on this thread, and was emptied by it.
unsafe fn put(format: u32, bytes: &[u8]) -> bool {
    // SAFETY: The block is ours until the clipboard takes it, and as long as what is written in it.
    unsafe {
        let Ok(block) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else {
            return false;
        };
        let ptr = GlobalLock(block);
        if !ptr.is_null() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast::<u8>(), bytes.len());
            let _ = GlobalUnlock(block);
            if SetClipboardData(format, Some(HANDLE(block.0))).is_ok() {
                return true;
            }
        }
        let _ = GlobalFree(Some(block));
        false
    }
}

/// A picture as the clipboard's plain bitmap, which every program takes: its rows from the last to
/// the first, three bytes a pixel, on white where it can be seen through.
fn plain_bitmap(picture: &IconBitmap) -> Vec<u8> {
    const HEAD: u32 = 40;
    let (width, height) = (picture.width as usize, picture.height as usize);
    let row = (width * 3).next_multiple_of(4);
    let mut out = Vec::with_capacity(HEAD as usize + row * height);
    for part in [HEAD, picture.width, picture.height, 1 | 24 << 16, 0, (row * height) as u32, 0, 0, 0, 0] {
        out.extend_from_slice(&part.to_le_bytes());
    }
    for line in picture.bgra_premul.chunks_exact(width.max(1)).rev() {
        let start = out.len();
        for pixel in line {
            let [b, g, r, a] = pixel.to_le_bytes();
            out.extend([b, g, r].map(|c| c.saturating_add(255 - a)));
        }
        out.resize(start + row, 0);
    }
    out
}

/// Opens the clipboard for this thread, waiting a little for another program that has it.
fn open() -> bool {
    /// How many times it is tried.
    const TRIES: u32 = 10;
    (0..TRIES).any(|n| {
        std::thread::sleep(Duration::from_millis(20) * n.min(1));
        // SAFETY: Closed by who asked.
        unsafe { OpenClipboard(None) }.is_ok()
    })
}

/// What the password on the clipboard is known by while it is there, so it is cleared only if
/// nothing else was copied since. Zero when there is none.
static SECRET: AtomicU32 = AtomicU32::new(0);

/// Puts `text`, a password, on the clipboard: kept out of Windows' clipboard history, of the cloud
/// clipboard and of what watches it, and cleared after `kept` if it is still there.
pub(crate) fn set_secret(text: &str, kept: Duration) -> bool {
    let Some(sequence) = put_secret(text) else {
        return false;
    };
    SECRET.store(sequence, Ordering::Release);
    // Asleep until then: nothing is drawn nor polled.
    std::thread::spawn(move || {
        std::thread::sleep(kept);
        clear_secret(sequence);
    });
    true
}

/// The number the clipboard is at with `text` on it, told to keep it to itself.
fn put_secret(text: &str) -> Option<u32> {
    let mut bytes: Vec<u8> = to_wide_null(text).iter().flat_map(|unit| unit.to_le_bytes()).collect();
    if !open() {
        return None;
    }
    // SAFETY: The clipboard is open on this thread until `CloseClipboard`.
    unsafe {
        let _ = EmptyClipboard();
        // Said first: what watches the clipboard reads it once it is closed.
        put(RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")), &[0]);
        put(RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")), &0u32.to_le_bytes());
        put(RegisterClipboardFormatW(w!("CanUploadToCloudClipboard")), &0u32.to_le_bytes());
        let kept = put(u32::from(CF_UNICODETEXT.0), &bytes);
        let _ = CloseClipboard();
        bytes.fill(0);
        // SAFETY: It only reads a number.
        kept.then(|| GetClipboardSequenceNumber())
    }
}

/// Empties the clipboard if it is still at `sequence`, the number it had with the password on it.
pub(crate) fn clear_secret(sequence: u32) {
    // SAFETY: As above.
    if sequence == 0 || unsafe { GetClipboardSequenceNumber() } != sequence || !open() {
        return;
    }
    // SAFETY: Open on this thread until `CloseClipboard`; looked at again, now that no other
    // program can copy in between.
    unsafe {
        if GetClipboardSequenceNumber() == sequence {
            let _ = EmptyClipboard();
        }
        let _ = CloseClipboard();
    }
    let _ = SECRET.compare_exchange(sequence, 0, Ordering::AcqRel, Ordering::Relaxed);
}

/// Empties the clipboard of a password still on it: asked as the program closes, when nothing is
/// left to do it later.
pub(crate) fn clear_secret_left() {
    clear_secret(SECRET.load(Ordering::Acquire));
}

/// The file at `path` as Windows tells of files that are copied: a head, and its name after it.
fn dropped_file(path: &Path) -> Vec<u8> {
    const HEAD: u32 = 20;
    // Where the names begin, no point, and that they are in wide letters.
    let head = [HEAD, 0, 0, 0, 1].into_iter().flat_map(u32::to_le_bytes);
    head.chain(path.as_os_str().encode_wide().chain([0, 0]).flat_map(u16::to_le_bytes)).collect()
}

/// Puts the file at `path` on the clipboard, as one copied in a folder.
pub(crate) fn set_file(path: &Path) -> bool {
    /// It is copied, and not taken from where it is.
    const COPY: u32 = 1;
    if !open() {
        return false;
    }
    // SAFETY: The clipboard is open on this thread until `CloseClipboard`.
    unsafe {
        let _ = EmptyClipboard();
        let kept = put(u32::from(CF_HDROP.0), &dropped_file(path));
        put(RegisterClipboardFormatW(w!("Preferred DropEffect")), &COPY.to_le_bytes());
        let _ = CloseClipboard();
        kept
    }
}

/// Puts the picture of a PNG on the clipboard, as that and as a plain bitmap.
pub(crate) fn set_picture(png: &[u8]) -> bool {
    let bitmap = super::image::decode_bytes(png, u32::MAX).map(|picture| plain_bitmap(&picture));
    if !open() {
        return false;
    }
    // SAFETY: The clipboard is open on this thread until `CloseClipboard`.
    unsafe {
        let _ = EmptyClipboard();
        let mut kept = put(RegisterClipboardFormatW(w!("PNG")), png);
        kept |= bitmap.is_some_and(|bitmap| put(u32::from(CF_DIB.0), &bitmap));
        let _ = CloseClipboard();
        kept
    }
}

impl Clipboard for SystemClipboard {
    fn text(&mut self) -> Option<String> {
        read_clipboard_text(MAX_PASTE_UNITS)
    }

    fn set_text(&mut self, text: &str) {
        let wide = to_wide_null(text);
        let bytes: Vec<u8> = wide.iter().flat_map(|unit| unit.to_le_bytes()).collect();
        // SAFETY: Standard Win32 clipboard write: opened and closed here.
        unsafe {
            if OpenClipboard(None).is_err() {
                return;
            }
            let _ = EmptyClipboard();
            put(u32::from(CF_UNICODETEXT.0), &bytes);
            let _ = CloseClipboard();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_a_bitmap_from_its_last_row_to_its_first() {
        // Red and half a blue over green and nothing: three bytes each, and a row of six is padded to eight.
        let picture = IconBitmap::new(2, 2, vec![0xFF_FF0000, 0x80_000080, 0xFF_00FF00, 0]);
        let out = plain_bitmap(&picture);
        assert_eq!(out.len(), 40 + 16);
        assert_eq!(out[..16], [40, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0, 1, 0, 24, 0]);
        assert_eq!(out[40..48], [0, 255, 0, 255, 255, 255, 0, 0], "green, then white where there is nothing");
        assert_eq!(out[48..56], [0, 0, 255, 255, 127, 127, 0, 0], "red, then the blue on white");
    }

    #[test]
    fn a_file_is_told_as_windows_does() {
        let out = dropped_file(Path::new("C:\\é.pdf"));
        assert_eq!(out[..20], [20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0]);
        let name: Vec<u16> = out[20..].as_chunks().0.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
        assert_eq!(String::from_utf16(&name).unwrap(), "C:\\é.pdf\0\0");
    }

    /// Puts this process on a window station of its own, with a clipboard that is not the user's.
    /// Only for a test run alone: it is the whole process that moves.
    fn own_window_station() {
        use std::ffi::c_void;
        // By hand: a feature of the `windows` crate for this test alone has all of it compiled again.
        #[link(name = "user32")]
        unsafe extern "system" {
            fn CreateWindowStationW(name: *const u16, flags: u32, access: u32, security: *const c_void) -> *mut c_void;
            fn SetProcessWindowStation(station: *mut c_void) -> i32;
            fn GetProcessWindowStation() -> *mut c_void;
            fn GetUserObjectInformationW(of: *mut c_void, what: i32, to: *mut c_void, size: u32, needed: *mut u32) -> i32;
        }
        const UOI_NAME: i32 = 2;
        // SAFETY: A station with no name, left when the process ends.
        unsafe {
            let station = CreateWindowStationW(std::ptr::null(), 0, 0x037F, std::ptr::null());
            assert!(!station.is_null(), "a window station of its own");
            assert_ne!(SetProcessWindowStation(station), 0, "moved to it");
            // Nothing is written unless this is not the user's station.
            let mut name = [0u16; 128];
            assert_ne!(GetUserObjectInformationW(GetProcessWindowStation(), UOI_NAME, name.as_mut_ptr().cast(), 256, std::ptr::null_mut()), 0, "its name");
            let name = String::from_utf16_lossy(&name);
            assert!(!name.trim_end_matches('\0').eq_ignore_ascii_case("WinSta0"), "still on the user's station: {name}");
        }
    }

    /// `cargo test -p platform-windows a_password_copied -- --ignored --test-threads=1`, alone.
    #[test]
    #[ignore = "moves the whole test process to a window station of its own; run alone"]
    fn a_password_copied_keeps_to_itself_and_is_cleared() {
        use windows::Win32::System::DataExchange::IsClipboardFormatAvailable;
        own_window_station();
        let has = |name: windows::core::PCWSTR| {
            // SAFETY: Asks whether a format is there.
            unsafe { IsClipboardFormatAvailable(RegisterClipboardFormatW(name)).is_ok() }
        };
        let number = |name: windows::core::PCWSTR| {
            // SAFETY: Reads a block of the clipboard this thread opened.
            unsafe {
                OpenClipboard(None).unwrap();
                let block = HGLOBAL(GetClipboardData(RegisterClipboardFormatW(name)).unwrap().0);
                let number = GlobalLock(block).cast::<u32>().read_unaligned();
                let _ = GlobalUnlock(block);
                let _ = CloseClipboard();
                number
            }
        };
        let sequence = put_secret("s3nha").unwrap();
        assert_eq!(SystemClipboard.text().as_deref(), Some("s3nha"));
        assert!(has(w!("ExcludeClipboardContentFromMonitorProcessing")));
        assert_eq!(number(w!("CanIncludeInClipboardHistory")), 0);
        assert_eq!(number(w!("CanUploadToCloudClipboard")), 0);
        clear_secret(sequence + 1);
        assert_eq!(SystemClipboard.text().as_deref(), Some("s3nha"), "only what was copied then");
        SystemClipboard.set_text("outra coisa");
        clear_secret(sequence);
        assert_eq!(SystemClipboard.text().as_deref(), Some("outra coisa"), "something copied since is kept");
        assert!(set_secret("s3nha", Duration::from_millis(100)));
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(SystemClipboard.text().as_deref().unwrap_or_default(), "", "cleared after its time");
    }

    /// Run by hand, by a program that starts it on a window station of its own and says so: there the
    /// clipboard is not the user's.
    #[test]
    #[ignore = "writes on the clipboard"]
    fn a_picture_goes_to_the_clipboard_as_itself_and_as_a_bitmap() {
        let Some(png) = std::env::var_os("MAKO_OWN_CLIPBOARD_PNG") else {
            return;
        };
        let png = std::fs::read(png).unwrap();
        // SAFETY: COM for the pictures, on this test's thread.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        assert!(set_picture(&png));
        let kept = |format: u32| {
            // SAFETY: Reads a block of the clipboard this thread opened, no further than its size.
            unsafe {
                OpenClipboard(None).unwrap();
                let block = HGLOBAL(GetClipboardData(format).unwrap().0);
                let bytes = std::slice::from_raw_parts(GlobalLock(block).cast::<u8>(), GlobalSize(block)).to_vec();
                let _ = GlobalUnlock(block);
                let _ = CloseClipboard();
                bytes
            }
        };
        // SAFETY: A name for a format.
        assert!(kept(unsafe { RegisterClipboardFormatW(w!("PNG")) }).starts_with(&png));
        let picture = super::super::image::decode_bytes(&png, u32::MAX).unwrap();
        assert!(kept(u32::from(CF_DIB.0)).starts_with(&plain_bitmap(&picture)));
        let file = std::env::temp_dir().join("a page.pdf");
        assert!(set_file(&file));
        assert!(kept(u32::from(CF_HDROP.0)).starts_with(&dropped_file(&file)));
        // SAFETY: Asks whether there is a bitmap.
        assert!(unsafe { windows::Win32::System::DataExchange::IsClipboardFormatAvailable(u32::from(CF_DIB.0)) }.is_err(), "the picture gave way");
    }
}
