//! Google's emojis in the place of Windows' in every app (`Settings → Default Apps`).
//!
//! Windows has a list of its fonts in the registry, by name, with the file each is in. A font made
//! on this PC (`emoji-font`) goes next to Windows' own, as a file of its own, and that one line of
//! the list is pointed at it. Windows' file is never opened to be written, moved or deleted: to go
//! back is to point the line at it again, which Settings, `shell-recovery.exe` and the file left in
//! Mako's folder ([`way_back`]) all do.
//!
//! The list and the folder are an administrator's, who the user is asked for by Windows. Windows
//! reads the list as it starts, so the PC has to restart. An update of Windows may write its line
//! again: that is told apart, and never undone without the user.

use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use mako_ui::ipanema;
use shell_ports::FontFaceSlot;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_VOLATILE, REG_SZ,
    RRF_RT_REG_MULTI_SZ, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegGetValueW, RegOpenKeyExW,
    RegSetKeyValueW,
};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::core::PCWSTR;

use super::pack;
use crate::default_apps::{Helper, run_elevated};
use crate::probe_dwm_visual::capture_log;
use crate::tracker::to_wide_null;

/// Windows' list of fonts, the line of its emojis and the file it is about when nobody touched it.
const LIST: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts";
const LINE: &str = "Segoe UI Emoji (TrueType)";
const WINDOWS_OWN: &str = "seguiemj.ttf";
/// What the line said before, there for as long as ours is wanted.
const KEPT: &str = r"SOFTWARE\Mako\EmojiFont";
const BEFORE: &str = "Before";
/// There until Windows starts again, when it forgets this by itself.
const RESTART: &str = r"SOFTWARE\Mako\EmojiFontRestart";
/// The files that Windows deletes as it starts again.
const SESSION: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager";
const LEAVING: &str = "PendingFileRenameOperations";
/// Ours are `mako-emoji.ttf`, `mako-emoji-2.ttf`…: one in use can be neither written nor deleted.
const OURS: &str = "mako-emoji";

const FLAG: &str = "--apply-emoji-font";
const PACK_FLAG: &str = "--emoji-pack";
/// To make the font takes a few seconds, on a slow disk some more.
const HELPER_TIMEOUT_MS: u32 = 180_000;

/// Whose emojis the apps of this PC show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Everywhere {
    Off,
    On,
    /// On, or off, from the next time Windows starts.
    RestartToShow,
    RestartToHide,
    /// They were on, and something else, an update of Windows for one, changed the line.
    Undone,
}

/// Why they were not turned on or off. Nothing changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NotDone {
    /// The user, or whoever keeps this PC, said no.
    Refused,
    Failed,
}

/// Where all of it is: Windows' own places, or a test's.
struct Places {
    root: HKEY,
    fonts: PathBuf,
}

impl Places {
    /// `None` when Windows does not say where it is. The environment is not asked: any program of
    /// the user's can change what an administrator's reads there.
    fn windows() -> Option<Self> {
        Some(Self {
            root: HKEY_LOCAL_MACHINE,
            fonts: windows_fonts()?,
        })
    }

    fn line(&self) -> Option<String> {
        read(self.root, LIST, LINE)
    }

    fn has(&self, file: &str) -> bool {
        fs::metadata(self.fonts.join(file)).is_ok_and(|about| about.is_file() && about.len() > 0)
    }

    fn state(&self) -> Everywhere {
        let ours = self.line().is_some_and(|file| is_ours(&file) && self.has(&file));
        match (ours, exists(self.root, KEPT), exists(self.root, RESTART)) {
            (true, _, true) => Everywhere::RestartToShow,
            (true, _, false) => Everywhere::On,
            (false, true, _) => Everywhere::Undone,
            (false, false, true) => Everywhere::RestartToHide,
            (false, false, false) => Everywhere::Off,
        }
    }

    /// Has every app take the emojis from `font`. When it fails all is as it was.
    fn turn_on(&self, font: &[u8]) -> Result<(), String> {
        // Without the way back there is no way in.
        let own = fs::read(self.fonts.join(WINDOWS_OWN)).map_err(|e| format!("Windows' own: {e}"))?;
        if emoji_font::family(&own).as_deref() != Some(emoji_font::FAMILY) || emoji_font::is_ours(&own) {
            return Err("Windows' own font is not what it should be".to_string());
        }
        if emoji_font::family(font).as_deref() != Some(emoji_font::FAMILY) || !emoji_font::is_ours(font) {
            return Err("the font that was made is not what it should be".to_string());
        }
        let line = self.line();
        let before = line.clone().filter(|file| !is_ours(file));
        let name = self.put(font)?;
        let (kept, marked) = (exists(self.root, KEPT), exists(self.root, RESTART));
        let done = (kept && before.is_none()
            || write(self.root, KEPT, BEFORE, before.as_deref().unwrap_or(WINDOWS_OWN)))
            && mark(self.root, RESTART)
            && write(self.root, LIST, LINE, &name)
            && self.line().as_deref() == Some(&name);
        if !done {
            // The line first: it never names a file that is gone.
            if self.line() != line {
                write(self.root, LIST, LINE, line.as_deref().unwrap_or(WINDOWS_OWN));
            }
            if !kept {
                forget(self.root, KEPT);
            }
            if !marked {
                forget(self.root, RESTART);
            }
            discard(&self.fonts.join(&name));
            return Err("the list of fonts was not written".to_string());
        }
        self.tidy(&name);
        Ok(())
    }

    /// Has every app take them from Windows' font again, or from whichever it was before.
    fn turn_off(&self) -> Result<(), String> {
        let line = self.line();
        if line.as_deref().is_none_or(|file| is_ours(file) || !self.has(file)) {
            let before = read(self.root, KEPT, BEFORE)
                .filter(|file| !is_ours(file) && self.has(file))
                .unwrap_or_else(|| WINDOWS_OWN.to_string());
            if !self.has(&before) {
                return Err(format!("{before} is not here"));
            }
            if !write(self.root, LIST, LINE, &before) || self.line().as_deref() != Some(&before) {
                return Err("the list of fonts was not written".to_string());
            }
            mark(self.root, RESTART);
        }
        forget(self.root, KEPT);
        self.tidy("");
        Ok(())
    }

    /// Writes `font` to a file that was not there, and reads it back. Its name, which is never one
    /// that Windows is about to delete: it would take the new one for the old.
    fn put(&self, font: &[u8]) -> Result<String, String> {
        let leaving = leaving(self.root);
        let (name, mut file) = (1..=99)
            .filter(|nth| !leaving.contains(&format!("\\{}\0", our_name(*nth))))
            .find_map(|nth| {
                let name = our_name(nth);
                let new = OpenOptions::new().write(true).create_new(true).open(self.fonts.join(&name));
                match new {
                    Ok(file) => Some(Ok((name, file))),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => None,
                    Err(error) => Some(Err(format!("{name}: {error}"))),
                }
            })
            .unwrap_or_else(|| Err("too many fonts of ours".to_string()))?;
        let written = file.write_all(font).and_then(|()| file.sync_all());
        drop(file);
        let path = self.fonts.join(&name);
        if written.is_ok() && fs::read(&path).is_ok_and(|back| back == font) {
            return Ok(name);
        }
        discard(&path);
        Err(format!("{name} was not written"))
    }

    /// Deletes the fonts of ours but `used`: those in use, as Windows starts again.
    fn tidy(&self, used: &str) {
        let Ok(files) = fs::read_dir(&self.fonts) else { return };
        for file in files.flatten() {
            let name = file.file_name();
            if name.to_str().is_some_and(|name| is_ours(name) && !name.eq_ignore_ascii_case(used)) {
                discard(&file.path());
            }
        }
    }
}

fn our_name(nth: u32) -> String {
    match nth {
        1 => format!("{OURS}.ttf"),
        nth => format!("{OURS}-{nth}.ttf"),
    }
}

/// Whether a file of the list is one of ours, by its name.
fn is_ours(file: &str) -> bool {
    (1..=99).any(|nth| file.eq_ignore_ascii_case(&our_name(nth)))
}

fn discard(file: &Path) {
    if fs::remove_file(file).is_err() {
        let name = to_wide_null(&file.to_string_lossy());
        // SAFETY: The name ends in NUL; there is no other to move it to, so it is deleted.
        let _ = unsafe { MoveFileExW(PCWSTR(name.as_ptr()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT) };
    }
}

fn windows_fonts() -> Option<PathBuf> {
    let mut folder = [0u16; 260];
    // SAFETY: Fills the buffer it is given, and says how much of it.
    let length = unsafe { GetSystemWindowsDirectoryW(Some(&mut folder)) } as usize;
    let folder = folder.get(..length).filter(|folder| !folder.is_empty())?;
    Some(PathBuf::from(String::from_utf16(folder).ok()?).join("Fonts"))
}

/// Windows' own font of emojis, whatever the apps are told to use.
pub(super) fn windows_own() -> Option<PathBuf> {
    windows_fonts().map(|fonts| fonts.join(WINDOWS_OWN)).filter(|file| file.is_file())
}

/// Whose emojis the apps show now. Asks for no administrator.
pub(crate) fn state() -> Everywhere {
    Places::windows().map_or(Everywhere::Off, |places| places.state())
}

/// Whether there is anything of this to take back.
pub(crate) fn is_wanted() -> bool {
    matches!(state(), Everywhere::On | Everywhere::RestartToShow | Everywhere::Undone)
}

/// Turns them on or off, for which Windows asks the user. Takes seconds.
pub(crate) fn set(on: bool) -> Result<(), NotDone> {
    let pack = if on { Some(pack::font().ok_or(NotDone::Failed)?) } else { None };
    if on {
        way_back(&mako_folder(), true);
    }
    let done = if crate::elevation::is_elevated() {
        apply(pack.as_deref()).map_err(|why| {
            capture_log(&format!("emojis everywhere: {why}"));
            NotDone::Failed
        })
    } else {
        run_elevated(&helper_args(pack.as_deref()), HELPER_TIMEOUT_MS).map_err(|why| {
            capture_log(&format!("emojis everywhere: {why:?}"));
            match why {
                Helper::Declined(_) => NotDone::Refused,
                Helper::Failed(_) => NotDone::Failed,
            }
        })
    };
    tidy_way_back();
    done
}

/// Takes the way back away once there is nothing to go back from.
pub(crate) fn tidy_way_back() {
    if !is_wanted() {
        way_back(&mako_folder(), false);
    }
}

/// What the administrator's half is started with.
pub(crate) fn helper_args(pack: Option<&Path>) -> Vec<String> {
    match pack {
        Some(pack) => [FLAG, "on", PACK_FLAG, &pack.to_string_lossy()].map(str::to_string).to_vec(),
        None => [FLAG, "off"].map(str::to_string).to_vec(),
    }
}

/// The administrator's half, when `args` ask for it.
pub(crate) fn handle_cli(args: &[String]) -> Option<Result<(), String>> {
    let after = |flag| args.iter().position(|arg| arg == flag).and_then(|at| args.get(at + 1));
    match after(FLAG)?.as_str() {
        "on" => Some(match after(PACK_FLAG) {
            Some(pack) => apply(Some(Path::new(pack))),
            None => Err(format!("{PACK_FLAG} is missing")),
        }),
        "off" => Some(apply(None)),
        _ => None,
    }
}

/// Turns them on, from the pictures in `pack`, or off. An administrator's to do.
///
/// Whoever asked is not trusted with what goes in Windows' folder: the pictures are used only when
/// they are Google's, byte for byte, and the font is made here.
fn apply(pack: Option<&Path>) -> Result<(), String> {
    let places = Places::windows().ok_or("Windows' folder was not found")?;
    let Some(pack) = pack else {
        return places.turn_off();
    };
    let pictures = pack::whole(pack).ok_or("Google's emojis are not what they should be")?;
    let letters = ipanema(FontFaceSlot::Regular).ok_or("Mako's letters are missing")?;
    let font = emoji_font::make(&pictures, letters).map_err(|why| why.to_string())?;
    places.turn_on(&font)
}

fn mako_folder() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default().join("MakoShell")
}

/// Leaves in Mako's folder a file that puts Windows' emojis back with two clicks, Mako or not; or
/// takes it away.
fn way_back(folder: &Path, there: bool) {
    let file = folder.join("windows-emojis.reg");
    if there {
        let _ = fs::create_dir_all(folder);
        let _ = File::create(file).and_then(|mut file| file.write_all(back_in_two_clicks().as_bytes()));
    } else {
        let _ = fs::remove_file(file);
    }
}

fn back_in_two_clicks() -> String {
    [
        "Windows Registry Editor Version 5.00",
        "",
        &format!(r"[HKEY_LOCAL_MACHINE\{LIST}]"),
        &format!(r#""{LINE}"="{WINDOWS_OWN}""#),
        "",
        &format!(r"[-HKEY_LOCAL_MACHINE\{KEPT}]"),
        "",
    ]
    .join("\r\n")
}

fn read(root: HKEY, key: &str, name: &str) -> Option<String> {
    let (key, name) = (to_wide_null(key), to_wide_null(name));
    let mut said = [0u16; 520];
    let mut size = size_of_val(&said) as u32;
    // SAFETY: The names end in NUL, and `said` is of the size given.
    let read = unsafe {
        RegGetValueW(
            root,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(said.as_mut_ptr().cast::<c_void>()),
            Some(&raw mut size),
        )
    };
    let length = said.iter().position(|unit| *unit == 0)?;
    (read == ERROR_SUCCESS && length > 0).then(|| String::from_utf16(&said[..length]).ok())?
}

/// What Windows deletes as it starts again, in one text and in lower case, a NUL after each file.
fn leaving(root: HKEY) -> String {
    let (key, name) = (to_wide_null(SESSION), to_wide_null(LEAVING));
    let mut size = 0;
    let mut ask = |to: Option<*mut c_void>| {
        // SAFETY: The names end in NUL; `to` is of the size said the time before, or nothing.
        let read = unsafe {
            RegGetValueW(
                root,
                PCWSTR(key.as_ptr()),
                PCWSTR(name.as_ptr()),
                RRF_RT_REG_MULTI_SZ,
                None,
                to,
                Some(&raw mut size),
            )
        };
        (read == ERROR_SUCCESS).then_some(size as usize)
    };
    let Some(needed) = ask(None) else { return String::new() };
    let mut said = vec![0u16; needed.div_ceil(2)];
    match ask(Some(said.as_mut_ptr().cast::<c_void>())) {
        Some(_) => String::from_utf16_lossy(&said).to_lowercase(),
        None => String::new(),
    }
}

fn write(root: HKEY, key: &str, name: &str, value: &str) -> bool {
    let (key, name, value) = (to_wide_null(key), to_wide_null(name), to_wide_null(value));
    // SAFETY: The names end in NUL and outlive the call; the value is of the size given.
    let written = unsafe {
        RegSetKeyValueW(
            root,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            REG_SZ.0,
            Some(value.as_ptr().cast::<c_void>()),
            (value.len() * 2) as u32,
        )
    };
    written == ERROR_SUCCESS
}

fn exists(root: HKEY, key: &str) -> bool {
    let (key, mut open) = (to_wide_null(key), HKEY::default());
    // SAFETY: The name ends in NUL; the key is closed at once.
    unsafe {
        let there = RegOpenKeyExW(root, PCWSTR(key.as_ptr()), None, KEY_QUERY_VALUE, &raw mut open);
        there == ERROR_SUCCESS && RegCloseKey(open) == ERROR_SUCCESS
    }
}

/// Makes a key that is gone when Windows starts again.
fn mark(root: HKEY, key: &str) -> bool {
    let (key, mut open) = (to_wide_null(key), HKEY::default());
    // SAFETY: The name ends in NUL; the key is closed at once.
    unsafe {
        let made = RegCreateKeyExW(
            root,
            PCWSTR(key.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_VOLATILE,
            KEY_SET_VALUE,
            None,
            &raw mut open,
            None,
        );
        made == ERROR_SUCCESS && RegCloseKey(open) == ERROR_SUCCESS
    }
}

fn forget(root: HKEY, key: &str) -> bool {
    let key = to_wide_null(key);
    // SAFETY: The name ends in NUL; a key with others in it is not deleted.
    let gone = unsafe { RegDeleteKeyW(root, PCWSTR(key.as_ptr())) };
    matches!(gone, ERROR_SUCCESS | ERROR_FILE_NOT_FOUND)
}

#[cfg(test)]
mod tests;
