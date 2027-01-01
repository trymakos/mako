//! Windows' own print dialog, over Sonari's window: for what only a printer's driver knows. It only
//! asks: what was chosen in it goes the same way as what the sheet chooses.

use std::collections::BTreeSet;
use std::ffi::c_void;

use shell_core::sonari::printing::{Choices, MOST_COPIES, Pages};
use windows::Win32::Foundation::{GlobalFree, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{DEVMODEW, DM_COLLATE, DM_COPIES};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};

use super::print_printers::usual_of;

const PAGE_NUMBERS: u32 = 0x2;
const NO_SELECTION: u32 = 0x4;
const COPIES_IN_MODE: u32 = 0x4_0000;
const NO_CURRENT_PAGE: u32 = 0x80_0000;
const FIRST_TAB: u32 = 0xFFFF_FFFF;
const PRINTS: u32 = 1;
/// So many ranges of pages may be typed in it.
const MOST_RANGES: usize = 24;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Range {
    from: u32,
    to: u32,
}

/// `PRINTDLGEXW`.
#[repr(C)]
struct Dialog {
    size: u32,
    owner: HWND,
    mode: HGLOBAL,
    names: HGLOBAL,
    context: *mut c_void,
    flags: u32,
    flags2: u32,
    excluded: u32,
    ranges: u32,
    most_ranges: u32,
    page_ranges: *mut Range,
    least_page: u32,
    most_page: u32,
    copies: u32,
    instance: *mut c_void,
    template: *const u16,
    callback: *mut c_void,
    tabs: u32,
    tab_pages: *mut c_void,
    first_tab: u32,
    result: u32,
}

windows::core::link!("comdlg32.dll" "system" fn PrintDlgExW(dialog: *mut Dialog) -> windows::core::HRESULT);

/// What was chosen in it.
pub(super) struct Told {
    pub printer: String,
    pub set: Choices,
    pub pages: Pages,
}

/// Shows it over `owner`, with `printer` chosen, for `count` pages. None when it was closed.
pub(super) fn show(owner: HWND, printer: Option<&str>, count: u32) -> Option<Told> {
    let mut ranges = [Range::default(); MOST_RANGES];
    let mut dialog = Dialog {
        size: size_of::<Dialog>() as u32,
        owner,
        mode: HGLOBAL::default(),
        names: printer.and_then(names_of).unwrap_or_default(),
        context: std::ptr::null_mut(),
        flags: NO_SELECTION | NO_CURRENT_PAGE | COPIES_IN_MODE,
        flags2: 0,
        excluded: 0,
        ranges: 0,
        most_ranges: MOST_RANGES as u32,
        page_ranges: ranges.as_mut_ptr(),
        least_page: 1,
        most_page: count.max(1),
        copies: 1,
        instance: std::ptr::null_mut(),
        template: std::ptr::null(),
        callback: std::ptr::null_mut(),
        tabs: 0,
        tab_pages: std::ptr::null_mut(),
        first_tab: FIRST_TAB,
        result: 0,
    };
    // SAFETY: A modal dialog of this thread's, over the window that asked; all it points to outlives it.
    let shown = unsafe { PrintDlgExW(&raw mut dialog) };
    let told = (shown.is_ok() && dialog.result == PRINTS).then(|| {
        let mode = read_mode(dialog.mode);
        let mut set = mode.as_ref().map(usual_of).unwrap_or_default();
        if let Some(mode) = &mode {
            // SAFETY: The union is a printer's in a printer's mode.
            let copies = unsafe { mode.Anonymous1.Anonymous1.dmCopies };
            if mode.dmFields.contains(DM_COPIES) {
                set.copies = u16::try_from(copies).unwrap_or(1).clamp(1, MOST_COPIES);
            }
            if mode.dmFields.contains(DM_COLLATE) {
                set.collate = mode.dmCollate.0 != 0;
            }
        }
        let typed = &ranges[..(dialog.ranges as usize).min(MOST_RANGES)];
        let pages = if dialog.flags & PAGE_NUMBERS == 0 { Pages::All } else { pages_of(typed.iter().map(|range| (range.from, range.to)), count) };
        Some(Told { printer: read_printer(dialog.names)?, set, pages })
    });
    for held in [dialog.mode, dialog.names] {
        if !held.is_invalid() {
            // SAFETY: Handed over by the dialog, or made here for it; nothing reads them any more.
            let _ = unsafe { GlobalFree(Some(held)) };
        }
    }
    told.flatten()
}

fn pages_of(ranges: impl Iterator<Item = (u32, u32)>, count: u32) -> Pages {
    let ranges: Vec<(u32, u32)> = ranges.map(|(from, to)| (from.min(to), from.max(to))).collect();
    match ranges.as_slice() {
        [] => Pages::All,
        [(from, to)] => Pages::Range(Some(*from), Some(*to)),
        _ => Pages::Marked(ranges.iter().flat_map(|(from, to)| *from..=(*to).min(count)).filter(|page| *page > 0).collect::<BTreeSet<_>>()),
    }
}

/// A `DEVNAMES` with the printer `name` alone.
fn names_of(name: &str) -> Option<HGLOBAL> {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // Four offsets, counted in letters, and the words: no driver and no port.
    let at = 4u16;
    let mut words = vec![at, at + 1, at + 1 + u16::try_from(name.len()).ok()?, 0, 0];
    words.extend(&name);
    words.push(0);
    // SAFETY: What is made has room for all of `words`, which are copied while it is locked.
    unsafe {
        let held = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, words.len() * 2).ok()?;
        let to = GlobalLock(held).cast::<u16>();
        if to.is_null() {
            let _ = GlobalFree(Some(held));
            return None;
        }
        std::ptr::copy_nonoverlapping(words.as_ptr(), to, words.len());
        let _ = GlobalUnlock(held);
        Some(held)
    }
}

/// The bytes of `held`.
fn read_all(held: HGLOBAL) -> Option<Vec<u8>> {
    if held.is_invalid() {
        return None;
    }
    // SAFETY: Read within its size while it is locked.
    unsafe {
        let from = GlobalLock(held).cast::<u8>();
        if from.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(from, GlobalSize(held)).to_vec();
        let _ = GlobalUnlock(held);
        Some(bytes)
    }
}

fn read_mode(held: HGLOBAL) -> Option<DEVMODEW> {
    let bytes = read_all(held)?;
    let mut mode = DEVMODEW::default();
    let room = size_of::<DEVMODEW>().min(bytes.len());
    // SAFETY: Plain numbers and letters, with no more of them than either has; an old driver's is short.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), (&raw mut mode).cast::<u8>(), room) };
    Some(mode)
}

fn read_printer(held: HGLOBAL) -> Option<String> {
    let words: Vec<u16> = read_all(held)?.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    let name = words.get(usize::from(*words.get(1)?)..)?;
    let end = name.iter().position(|letter| *letter == 0).unwrap_or(name.len());
    Some(String::from_utf16_lossy(&name[..end])).filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_printer_handed_to_it_is_read_back_the_same() {
        let held = names_of("Laser da Sala (cópia 2)").expect("made");
        assert_eq!(read_printer(held).as_deref(), Some("Laser da Sala (cópia 2)"));
        // SAFETY: Made above, and not read again.
        let _ = unsafe { GlobalFree(Some(held)) };
        assert_eq!(read_printer(HGLOBAL::default()), None);
    }

    #[test]
    fn what_was_typed_in_it_are_the_pages() {
        assert_eq!(pages_of([].into_iter(), 9), Pages::All);
        assert_eq!(pages_of([(5, 2)].into_iter(), 9), Pages::Range(Some(2), Some(5)));
        assert_eq!(pages_of([(1, 2), (8, 400)].into_iter(), 9), Pages::Marked([1, 2, 8, 9].into()));
    }

    #[test]
    fn the_dialog_is_as_windows_has_it() {
        // `sizeof(PRINTDLGEXW)` of 64 bits.
        assert_eq!(size_of::<Dialog>(), 136);
    }
}
