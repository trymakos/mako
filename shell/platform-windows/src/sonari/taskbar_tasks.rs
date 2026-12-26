//! What Windows shows on a right click on Sonari's icon in its taskbar and in the Start menu: a new
//! window, a private one, a new tab, and a window of each other profile. Windows keeps the list and
//! starts Sonari with what a line asks for, so it works with no Sonari open too; the one that runs
//! takes it from there.
//!
//! The list is of the program at its own path, which is how Windows knows the windows and the icons
//! of one that gives itself no other name.

use std::cell::RefCell;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use shell_core::i18n::{Language, SonariStrings, fill, sonari_strings_in};
use shell_core::sonari::profiles::{Profile, Profiles};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, ShellLink};
use windows::core::{GUID, HSTRING, Interface, PCWSTR};

use super::app_identity::{exe, mark};
use super::prefs_lists::profile_name;
use super::{PRIVATE_ARG, together::Shared};
use crate::tracker::ComStaGuard;

/// What starts Sonari with a window that is not private, whatever the settings say it opens with.
pub(super) const WINDOW_ARG: &str = "--new-window";
/// With a new tab in the window used last, or a window when there is none.
pub(super) const TAB_ARG: &str = "--new-tab";
/// With a window of this profile.
pub(super) const PROFILE_ARG: &str = "--profile=";

/// What a line says (`PKEY_Title`).
const TITLE: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xF29F_85E0_4FF9_1068_AB91_0800_2B27_B3D9), pid: 2 };
/// It is a line between two others (`PKEY_AppUserModel_IsDestListSeparator`).
const PARTS: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9F4C_2855_9F79_4B39_A8D0_E1D4_2DE1_D5F3), pid: 6 };

/// The icons in the program, in the order its `build.rs` puts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Icon {
    Sonari = 0,
    Private = 1,
    NewTab = 2,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    Task { says: String, asks: String, icon: Icon },
    Separator,
}

/// The lines for who has `profiles`. The first profile's window is the plain one.
fn lines(profiles: &Profiles, t: &SonariStrings) -> Vec<Line> {
    let task = |says: &str, asks: &str, icon| Line::Task { says: says.to_string(), asks: asks.to_string(), icon };
    let mut lines = vec![
        task(t.menu_new_window, WINDOW_ARG, Icon::Sonari),
        task(t.menu_new_private_window, PRIVATE_ARG, Icon::Private),
        task(t.menu_new_tab, TAB_ARG, Icon::NewTab),
    ];
    if profiles.several() {
        lines.push(Line::Separator);
    }
    let of = |profile: &Profile| task(&fill(t.menu_profile_window, &[&profile_name(profile, t)]), &format!("{PROFILE_ARG}{}", profile.id), Icon::Sonari);
    lines.extend(profiles.others.iter().map(of));
    lines
}

/// What Windows was told, so that it is told again only when that changes.
#[derive(Default)]
pub(super) struct Told(RefCell<Option<(Language, Names)>>);

/// The profiles after the first, each by its id and its name.
type Names = Vec<(String, String)>;

impl Told {
    /// Whether the list for `language` and `profiles` is another than the last one, which it is now.
    fn changes(&self, language: Language, profiles: &Profiles) -> bool {
        let mut told = self.0.borrow_mut();
        let named = || profiles.others.iter().map(|profile| (profile.id.as_str(), profile.name.as_str()));
        if told.as_ref().is_some_and(|(before, names)| *before == language && names.iter().map(|(id, name)| (id.as_str(), name.as_str())).eq(named())) {
            return false;
        }
        *told = Some((language, named().map(|(id, name)| (id.to_string(), name.to_string())).collect()));
        true
    }
}

impl Shared {
    /// Windows shows the list as it is now. A Sonari being tried out has none.
    pub(super) fn keep_tasks(&self, profiles: &Profiles) {
        /// The last list wanted: an older one, late, is not written over it.
        static LAST: AtomicU64 = AtomicU64::new(0);
        static WRITES: Mutex<()> = Mutex::new(());
        let language = shell_core::active_language();
        if !mark().is_empty() || !self.tasks.changes(language, profiles) {
            return;
        }
        let lines = lines(profiles, sonari_strings_in(language));
        let mine = LAST.fetch_add(1, Ordering::Relaxed) + 1;
        // Windows takes its time, and no window waits for it.
        let _ = std::thread::Builder::new().name("sonari-taskbar-tasks".into()).spawn(move || {
            let _one = WRITES.lock();
            if LAST.load(Ordering::Relaxed) != mine {
                return;
            }
            let _com = ComStaGuard::init();
            if let Err(error) = write(&lines, &exe(), None) {
                crate::probe_dwm_visual::capture_log(&format!("no tasks in the taskbar, {error}"));
            }
        });
    }
}

/// Windows forgets the list, for when Sonari itself goes. COM is to be started on this thread.
pub(super) fn forget() {
    if mark().is_empty() {
        let _ = delete(None);
    }
}

fn delete(id: Option<&HSTRING>) -> windows::core::Result<()> {
    // SAFETY: The shell's own object, used on this COM thread; the string outlives the call.
    unsafe {
        let list: ICustomDestinationList = CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
        list.DeleteList(id.map_or(PCWSTR::null(), |id| PCWSTR(id.as_ptr())))
    }
}

fn write(lines: &[Line], exe: &Path, id: Option<&HSTRING>) -> windows::core::Result<()> {
    let links = lines.iter().map(|line| match line {
        Line::Task { says, asks, icon } => task(exe, asks, says, Some((exe, *icon as i32))),
        Line::Separator => separator(),
    });
    tell(id, links)
}

/// Has Windows show `links` for the program it calls `id`, or for this one by its path. COM is to be
/// started on this thread.
pub(super) fn tell(id: Option<&HSTRING>, links: impl Iterator<Item = windows::core::Result<IShellLinkW>>) -> windows::core::Result<()> {
    // SAFETY: The shell's own objects, used on this COM thread; the string outlives the calls.
    unsafe {
        let list: ICustomDestinationList = CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
        if let Some(id) = id {
            list.SetAppID(id)?;
        }
        let mut room = 0;
        let _: IObjectArray = list.BeginList(&raw mut room)?;
        let lines: IObjectCollection = CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
        for link in links {
            lines.AddObject(&link?)?;
        }
        list.AddUserTasks(&lines.cast::<IObjectArray>()?)?;
        list.CommitList()
    }
}

/// A line that says `says` and starts `exe` with `asks`; its icon is that one of a file.
pub(super) fn task(exe: &Path, asks: &str, says: &str, icon: Option<(&Path, i32)>) -> windows::core::Result<IShellLinkW> {
    // SAFETY: As above.
    unsafe {
        let line: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        line.SetPath(&HSTRING::from(exe.as_os_str()))?;
        line.SetArguments(&HSTRING::from(asks))?;
        if let Some((file, at)) = icon {
            line.SetIconLocation(&HSTRING::from(file.as_os_str()), at)?;
        }
        say(&line, &TITLE, &PROPVARIANT::from(says))?;
        Ok(line)
    }
}

fn separator() -> windows::core::Result<IShellLinkW> {
    // SAFETY: As above.
    let line: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)? };
    say(&line, &PARTS, &PROPVARIANT::from(true))?;
    Ok(line)
}

fn say(line: &IShellLinkW, key: &PROPERTYKEY, value: &PROPVARIANT) -> windows::core::Result<()> {
    let says: IPropertyStore = line.cast()?;
    // SAFETY: As above.
    unsafe {
        says.SetValue(key, value)?;
        says.Commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::i18n::pt_br;

    fn with(names: &[(&str, &str)]) -> Profiles {
        let others = names.iter().map(|(id, name)| Profile { id: id.to_string(), name: name.to_string(), ..Profile::default() }).collect();
        Profiles { others, ..Profiles::default() }
    }

    fn said(lines: &[Line]) -> Vec<(&str, &str)> {
        fn of(line: &Line) -> (&str, &str) {
            match line {
                Line::Task { says, asks, .. } => (says, asks),
                Line::Separator => ("-", ""),
            }
        }
        lines.iter().map(of).collect()
    }

    #[test]
    fn a_window_a_private_one_a_tab_and_then_the_other_profiles() {
        let t = &pt_br::SONARI;
        let own = [("Nova Janela", "--new-window"), ("Nova Janela Privada", "--private"), ("Nova Aba", "--new-tab")];
        assert_eq!(said(&lines(&with(&[]), t)), own);
        let all = lines(&with(&[("p1", "Trabalho"), ("p3", "Escola")]), t);
        assert_eq!(said(&all)[..3], own);
        assert_eq!(said(&all)[3..], [("-", ""), ("Nova Janela de Trabalho", "--profile=p1"), ("Nova Janela de Escola", "--profile=p3")]);
    }

    #[test]
    fn windows_is_told_again_only_when_something_it_shows_changes() {
        let told = Told::default();
        assert!(told.changes(Language::PtBr, &with(&[])), "the first time, always");
        assert!(!told.changes(Language::PtBr, &with(&[])));
        assert!(told.changes(Language::EnUs, &with(&[])));
        assert!(told.changes(Language::EnUs, &with(&[("p1", "Work")])));
        assert!(told.changes(Language::EnUs, &with(&[("p1", "Job")])));
        assert!(!told.changes(Language::EnUs, &with(&[("p1", "Job")])));
        assert!(told.changes(Language::EnUs, &with(&[])));
    }

    /// Writes a list for a program that is not there in this user's own folder, reads it back, and
    /// takes it away: `cargo test -p platform-windows sonari::taskbar_tasks -- --ignored`.
    #[test]
    #[ignore = "writes in the user's own folder, and takes it away"]
    fn windows_keeps_the_list_and_lets_it_go() {
        let _com = ComStaGuard::init();
        let folder = std::path::PathBuf::from(std::env::var_os("APPDATA").unwrap()).join(r"Microsoft\Windows\Recent\CustomDestinations");
        let files = || -> std::collections::BTreeSet<std::path::PathBuf> { std::fs::read_dir(&folder).unwrap().flatten().map(|file| file.path()).collect() };
        for id in [Some(HSTRING::from(format!("MakoSonari-test-{}", std::process::id()))), None] {
            let before = files();
            write(&lines(&with(&[("p1", "Trabalho")]), &pt_br::SONARI), Path::new(r"C:\Windows\notepad.exe"), id.as_ref()).unwrap();
            let new: Vec<_> = files().difference(&before).cloned().collect();
            assert_eq!(new.len(), 1, "one list, of its own");
            let kept = std::fs::read(&new[0]).unwrap();
            for part in ["Nova Janela Privada", "--private", "--new-tab", "Nova Janela de Trabalho", "--profile=p1", r"C:\Windows\notepad.exe"] {
                let wide: Vec<u8> = part.encode_utf16().flat_map(u16::to_le_bytes).collect();
                assert!(kept.windows(wide.len()).any(|bytes| bytes == wide), "{part}");
            }
            delete(id.as_ref()).unwrap();
            assert_eq!(files(), before, "and nothing is left");
        }
    }
}
