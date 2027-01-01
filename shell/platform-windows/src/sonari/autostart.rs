//! Starting Sonari with Windows: one value of our own in the current user's `Run` key, written only
//! when the setting in Ajustes → Geral is on. The setting is off by default, and Windows' own switch
//! for it (Task Manager's Startup apps) is over ours: turned off there, it is off here too.

use std::path::Path;

use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SAM_FLAGS, REG_SZ, RegCloseKey, RegDeleteValueW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW,
};
use windows::core::{PCWSTR, w};

use crate::tracker::to_wide_null;

const RUN_SUBKEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
/// Where Windows keeps which of them the person turned off.
const APPROVED_SUBKEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
const VALUE_NAME: PCWSTR = w!("Sonari");

struct OwnedRegKey(HKEY);

impl OwnedRegKey {
    fn open(subkey: PCWSTR, access: REG_SAM_FLAGS) -> Option<Self> {
        let mut key = HKEY::default();
        // SAFETY: Opens a key of the current user's own.
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey, Some(0), access, &mut key) }.is_ok().then_some(Self(key))
    }

    /// Our value there.
    fn read(&self) -> Option<Vec<u8>> {
        let mut size = 0u32;
        // SAFETY: Asks for the size of our own value.
        unsafe { RegQueryValueExW(self.0, VALUE_NAME, None, None, None, Some(&mut size)) }.ok().ok()?;
        let mut bytes = vec![0u8; size as usize];
        // SAFETY: `bytes` has as many as `size` says, which outlive the call.
        unsafe { RegQueryValueExW(self.0, VALUE_NAME, None, None, Some(bytes.as_mut_ptr()), Some(&mut size)) }.ok().ok()?;
        bytes.truncate(size as usize);
        Some(bytes)
    }

    fn forget(&self) {
        // SAFETY: Deletes only our own value; absent is the wanted state too.
        let _ = unsafe { RegDeleteValueW(self.0, VALUE_NAME) };
    }
}

impl Drop for OwnedRegKey {
    fn drop(&mut self) {
        // SAFETY: The key was opened by `RegOpenKeyExW` and is owned only here.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

/// The command line of the startup entry: the executable's path, quoted so spaces stay in it.
fn command_line(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// Whether Windows' mark on an entry says that the person turned it off: its first byte is odd then.
fn is_turned_off(mark: &[u8]) -> bool {
    mark.first().is_some_and(|first| first % 2 == 1)
}

/// What is done to the entry as Sonari opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Do {
    Nothing,
    Write,
    Remove,
}

/// With the setting `wanted` or not, the command in the entry, if there is one, and the one this
/// program would write; `off`: turned off in Windows. And whether it starts with Windows from then
/// on. The entry follows the program where it goes, and one that is not wanted is taken out only by
/// the Sonari it opens: another copy, with settings of its own, leaves it alone.
fn settled(wanted: bool, entry: Option<&str>, own: &str, off: bool) -> (Do, bool) {
    let ours = entry.is_some_and(|entry| entry.eq_ignore_ascii_case(own));
    match (wanted, ours) {
        (true, _) if off => (Do::Nothing, false),
        (true, false) => (Do::Write, true),
        (true, true) => (Do::Nothing, true),
        (false, true) => (Do::Remove, false),
        (false, false) => (Do::Nothing, false),
    }
}

fn own_command() -> Option<String> {
    std::env::current_exe().ok().map(|exe| command_line(&exe))
}

/// Whether the entry is there now, with `command`.
fn write(command: &str) -> bool {
    let Some(key) = OwnedRegKey::open(RUN_SUBKEY, KEY_SET_VALUE) else {
        return false;
    };
    let bytes: Vec<u8> = to_wide_null(command).iter().flat_map(|unit| unit.to_le_bytes()).collect();
    // SAFETY: The value is a NUL-terminated UTF-16 `REG_SZ` string.
    unsafe { RegSetValueExW(key.0, VALUE_NAME, Some(0), REG_SZ, Some(&bytes)) }.is_ok()
}

/// Has the entry be as the setting says, as Sonari opens. Whether it starts with Windows.
pub(super) fn settle(wanted: bool) -> bool {
    let Some(own) = own_command() else {
        return wanted;
    };
    let read = |subkey: PCWSTR| OwnedRegKey::open(subkey, KEY_QUERY_VALUE)?.read();
    let entry = read(RUN_SUBKEY).map(|bytes| {
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).take_while(|unit| *unit != 0).collect();
        String::from_utf16_lossy(&units)
    });
    let off = entry.is_some() && read(APPROVED_SUBKEY).is_some_and(|mark| is_turned_off(&mark));
    let (what, starts) = settled(wanted, entry.as_deref(), &own, off);
    match what {
        Do::Nothing => starts,
        Do::Write => write(&own),
        Do::Remove => {
            remove();
            false
        }
    }
}

/// The person chose it, or no longer: whether it starts with Windows from now on. No administrator
/// rights are needed.
pub(super) fn choose(wanted: bool) -> bool {
    if !wanted {
        remove();
        return false;
    }
    if !own_command().is_some_and(|own| write(&own)) {
        return false;
    }
    // Turned off in Windows once, it would stay so.
    if let Some(key) = OwnedRegKey::open(APPROVED_SUBKEY, KEY_SET_VALUE) {
        key.forget();
    }
    true
}

/// Takes the entry out, whatever it opens.
pub(super) fn remove() {
    if let Some(key) = OwnedRegKey::open(RUN_SUBKEY, KEY_SET_VALUE) {
        key.forget();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_startup_command_quotes_a_path_with_spaces() {
        assert_eq!(command_line(Path::new(r"C:\Program Files\Sonari\mako-sonari.exe")), r#""C:\Program Files\Sonari\mako-sonari.exe""#);
        assert_eq!(command_line(Path::new(r"C:\Sonari\mako-sonari.exe")), r#""C:\Sonari\mako-sonari.exe""#);
    }

    #[test]
    fn a_copy_leaves_the_entry_of_another_alone_and_windows_switch_is_over_ours() {
        let (own, old) = (r#""C:\Sonari\mako-sonari.exe""#, r#""D:\Old\mako-sonari.exe""#);
        assert_eq!(settled(true, None, own, false), (Do::Write, true));
        assert_eq!(settled(true, Some(old), own, false), (Do::Write, true), "it moved");
        assert_eq!(settled(true, Some(&own.to_uppercase()), own, false), (Do::Nothing, true));
        assert_eq!(settled(false, Some(own), own, false), (Do::Remove, false));
        assert_eq!(settled(false, Some(old), own, false), (Do::Nothing, false), "that one is another's");
        assert_eq!(settled(false, None, own, false), (Do::Nothing, false));
        assert_eq!(settled(true, Some(own), own, true), (Do::Nothing, false), "turned off in Task Manager");
    }

    #[test]
    fn windows_marks_with_an_odd_byte_what_was_turned_off() {
        assert!(is_turned_off(&[3, 0, 0, 0]) && is_turned_off(&[7]));
        assert!(!is_turned_off(&[2, 0, 0, 0]) && !is_turned_off(&[6]) && !is_turned_off(&[]));
    }
}
