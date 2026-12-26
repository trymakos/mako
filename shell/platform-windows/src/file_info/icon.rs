//! A folder's own icon. Windows keeps it as an `.ico` that the folder's `desktop.ini` names, so
//! it shows in every app; a file has none of its own to change, only that of its kind.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use shell_core::IconBitmap;
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_SYSTEM, GetFileAttributesW, INVALID_FILE_ATTRIBUTES,
};
use windows::Win32::UI::Shell::{
    FCS_FORCEWRITE, FCS_READ, FCSM_ICONFILE, SHCNE_UPDATEITEM, SHCNF_PATHW, SHChangeNotify,
    SHFOLDERCUSTOMSETTINGS, SHGetSetFolderCustomSettings,
};
use windows::core::{HSTRING, PWSTR};

use crate::clipboard::png_of_icon;
use crate::icons::icon_in_file;

/// How the pictures Mako puts in a folder are called: only those are its to delete.
const OURS: &str = "mako-icon-";
const SIDES: [u32; 5] = [256, 64, 48, 32, 16];

/// The file with the icon `folder` was given, and which one in it. Those Windows gives its own
/// folders do not count: Mako draws them.
fn named_by(folder: &Path) -> Option<(PathBuf, i32)> {
    let name = HSTRING::from(folder.as_os_str());
    // SAFETY: Asks about a path that ends in a zero.
    let bits = unsafe { GetFileAttributesW(&name) };
    // Windows itself looks no further when a folder has neither.
    if bits == INVALID_FILE_ATTRIBUTES || bits & (FILE_ATTRIBUTE_READONLY.0 | FILE_ATTRIBUTE_SYSTEM.0) == 0 {
        return None;
    }
    let mut file = [0u16; 1024];
    let mut settings = SHFOLDERCUSTOMSETTINGS {
        dwSize: size_of::<SHFOLDERCUSTOMSETTINGS>() as u32,
        dwMask: FCSM_ICONFILE,
        pszIconFile: PWSTR(file.as_mut_ptr()),
        cchIconFile: file.len() as u32,
        ..Default::default()
    };
    // SAFETY: `file` is as long as told and outlives the call.
    unsafe { SHGetSetFolderCustomSettings(&raw mut settings, &name, FCS_READ) }.ok()?;
    let length = file.iter().position(|&letter| letter == 0)?;
    let file = String::from_utf16_lossy(&file[..length]);
    let windows = std::env::var("SystemRoot").unwrap_or_default().to_ascii_lowercase();
    let lower = file.to_ascii_lowercase();
    let theirs = lower.starts_with("%systemroot%") || (!windows.is_empty() && lower.starts_with(&windows));
    (!file.is_empty() && !theirs).then(|| (folder.join(file), settings.iIconIndex))
}

/// The icon `folder` was given, if it was.
pub fn of_folder(folder: &Path, size: u32) -> Option<IconBitmap> {
    let (file, index) = named_by(folder)?;
    icon_in_file(&file.to_string_lossy(), index, size)
}

/// `icon` as the bytes of an `.ico`, at every size it is asked for in.
fn ico(icon: &IconBitmap) -> Option<Vec<u8>> {
    let side = icon.width.max(icon.height);
    let sides: Vec<u32> = SIDES.into_iter().filter(|&one| one <= side.max(SIDES[SIDES.len() - 1])).collect();
    let pictures: Vec<Vec<u8>> = sides
        .iter()
        .map(|&side| png_of_icon(&mako_ui::canvas::downscale_bitmap_exact(icon, side, side)))
        .collect::<Option<_>>()?;
    let mut file = vec![0, 0, 1, 0];
    file.extend((sides.len() as u16).to_le_bytes());
    let mut at = 6 + 16 * sides.len();
    for (side, picture) in sides.iter().zip(&pictures) {
        // 256 is written as 0.
        let side = (side % 256) as u8;
        file.extend([side, side, 0, 0, 1, 0, 32, 0]);
        file.extend((picture.len() as u32).to_le_bytes());
        file.extend((at as u32).to_le_bytes());
        at += picture.len();
    }
    file.extend(pictures.concat());
    Some(file)
}

fn write(folder: &Path, file: Option<&str>) -> bool {
    let mut file: Option<Vec<u16>> = file.map(|file| file.encode_utf16().chain([0]).collect());
    let mut settings = SHFOLDERCUSTOMSETTINGS {
        dwSize: size_of::<SHFOLDERCUSTOMSETTINGS>() as u32,
        dwMask: FCSM_ICONFILE,
        pszIconFile: file.as_mut().map_or(PWSTR::null(), |file| PWSTR(file.as_mut_ptr())),
        ..Default::default()
    };
    let name = HSTRING::from(folder.as_os_str());
    // SAFETY: The names end in a zero and outlive the calls.
    unsafe {
        let done = SHGetSetFolderCustomSettings(&raw mut settings, &name, FCS_FORCEWRITE).is_ok();
        SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW, Some(name.as_ptr().cast()), None);
        done
    }
}

/// Gives `folder` this icon in place of the one it has. Pictures are made by Windows, so COM is to
/// be started on this thread.
pub(super) fn give(folder: &Path, icon: &IconBitmap) -> bool {
    let before = named_by(folder);
    let Some(bytes) = ico(icon) else { return false };
    // A new name each time: a file that is written over keeps its old look wherever it was read.
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis());
    let name = format!("{OURS}{stamp:x}.ico");
    let file = folder.join(&name);
    if std::fs::write(&file, bytes).is_err() {
        return false;
    }
    super::facts::set_flag(&file, windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_HIDDEN, true);
    if !write(folder, Some(&name)) {
        let _ = std::fs::remove_file(&file);
        return false;
    }
    forget(before);
    true
}

/// Has `folder` look like any other again.
pub(super) fn take_away(folder: &Path) -> bool {
    let before = named_by(folder);
    let done = write(folder, None);
    if done {
        forget(before);
    }
    done
}

fn forget(icon: Option<(PathBuf, i32)>) {
    let ours = |file: &Path| file.file_name().is_some_and(|name| name.to_string_lossy().starts_with(OURS));
    if let Some((file, _)) = icon.filter(|(file, _)| ours(file)) {
        let _ = std::fs::remove_file(file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracker::ComStaGuard;

    #[test]
    fn a_folder_takes_an_icon_and_another_and_none() {
        let _com = ComStaGuard::init();
        let folder = std::env::temp_dir().join(format!("mako-info-icon-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert!(of_folder(&folder, 32).is_none());
        let plain = |color: u32| IconBitmap { width: 256, height: 256, bgra_premul: vec![color; 256 * 256] };
        let middle = |icon: IconBitmap| icon.bgra_premul[(icon.width * icon.height / 2 + icon.width / 2) as usize];
        for color in [0xFF20_60C0, 0xFFC0_3010] {
            assert!(give(&folder, &plain(color)));
            for size in [16, 32, 256] {
                assert_eq!(of_folder(&folder, size).map(middle), Some(color), "at {size}");
            }
            let left = std::fs::read_dir(&folder).unwrap().flatten().filter(|file| file.path().extension().is_some_and(|ext| ext == "ico"));
            assert_eq!(left.count(), 1, "the one before it is not left there");
        }
        assert!(take_away(&folder));
        assert!(of_folder(&folder, 32).is_none());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn an_icon_windows_gave_one_of_its_folders_is_not_the_folders_own() {
        let folder = std::env::temp_dir().join(format!("mako-info-theirs-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert!(write(&folder, Some(r"%SystemRoot%\system32\imageres.dll")));
        assert!(named_by(&folder).is_none());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
