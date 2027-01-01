//! Sonari, opened from wherever it was downloaded to, makes itself at home on this PC: its program in
//! a folder of this person's, a shortcut in the Start menu and a line in Windows' list of apps, all as
//! its installer (`installer/sonari.nsi`) leaves them, so that either can come after the other. It
//! offers to once, and in the settings after that; and it leaves when that list asks it to.

use std::io;
use std::path::{Path, PathBuf};

use shell_core::i18n::fill;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{HSTRING, Interface};

use super::app_identity::{self, set_hkcu_dword};
use super::dialog::{Answer, Ask, AskKind};
use super::together::Order;
use super::update::{again, beside, clear_old, take_place};
use super::welcome_ui::Greet;
use super::{SonariApp, engine_wait, web};
use crate::app_window::MakoAppWindow;
use crate::default_apps::{SONARI_APP_NAME, SONARI_ENTRY, delete_hkcu_tree, hkcu_str, set_hkcu_str, unregister_sonari_browser};
use crate::probe_dwm_visual::capture_log;
use crate::tracker::ComStaGuard;

/// What Windows' list of apps starts to have Sonari leave: it asks first.
const LEAVE_ARG: &str = "--uninstall-sonari";
const PROGRAM: &str = "mako-sonari.exe";
/// Where this is beside it, Sonari came with Mako.
const SHELL: &str = "mako-shell.exe";
const SITE: &str = "https://github.com/trymakos/sonari";
/// The side of Sonari's icon in its questions, in DIPs.
const ICON: f32 = super::dialog::ASIDE_ICON;

/// Where Sonari lives on this PC, and what Windows knows of it.
pub(super) struct Home {
    folder: PathBuf,
    /// The Start menu of this person.
    menu: PathBuf,
    /// The key of its line in Windows' list of apps, below `HKCU`.
    entry: String,
}

impl Home {
    pub(super) fn mine() -> Self {
        let local = std::env::var_os("LOCALAPPDATA").map_or_else(|| PathBuf::from("."), PathBuf::from);
        // One being tried out has a line of its own there.
        Self { folder: local.join("Programs").join("Sonari"), menu: app_identity::menu(), entry: format!("{SONARI_ENTRY}{}", app_identity::mark()) }
    }

    fn shortcut(&self) -> PathBuf {
        self.menu.join(format!("{SONARI_APP_NAME}.lnk"))
    }

    /// The program of the Sonari that is installed, by itself or by its installer.
    fn installed(&self) -> Option<PathBuf> {
        let folder = hkcu_str(&self.entry, Some("InstallLocation")).filter(|folder| !folder.is_empty())?;
        Some(PathBuf::from(folder).join(PROGRAM)).filter(|exe| exe.is_file())
    }

    /// The same when it was installed by itself: one that its installer brought has a program of its
    /// own to take it away.
    fn removable(&self) -> Option<PathBuf> {
        self.installed().filter(|_| hkcu_str(&self.entry, Some("UninstallString")).is_some_and(|line| line.ends_with(LEAVE_ARG)))
    }

    /// Whether the Sonari at `exe` is just a file somewhere, on a PC that has no other installed.
    fn wants(&self, exe: &Path) -> bool {
        !exe.with_file_name(SHELL).exists() && self.installed().is_none()
    }

    /// Installs the Sonari at `exe`, of `version`: the program it is to be started from now on. What
    /// was begun is undone when it cannot be.
    pub(super) fn settle(&self, exe: &Path, version: &str) -> io::Result<PathBuf> {
        let home = self.folder.join(PROGRAM);
        let settled = std::fs::create_dir_all(&self.folder)
            .and_then(|()| if is_same(exe, &home) { Ok(()) } else { bring(exe, &home) })
            .and_then(|()| self.write_entry(&home, version).map_err(io::Error::other));
        if let Err(error) = settled {
            self.undo(exe, &home);
            return Err(error);
        }
        // It is installed all the same without one.
        if let Err(error) = self.make_shortcut(&home) {
            capture_log(&format!("settle: no shortcut, {error}"));
        }
        Ok(home)
    }

    fn write_entry(&self, home: &Path, version: &str) -> Result<(), String> {
        let (shown, folder) = (home.display(), self.folder.display());
        for (name, value) in [
            ("DisplayName", SONARI_APP_NAME.to_string()),
            ("DisplayVersion", version.to_string()),
            ("DisplayIcon", format!("{shown},0")),
            ("Publisher", "Mako".to_string()),
            ("InstallLocation", folder.to_string()),
            ("UninstallString", format!("\"{shown}\" {LEAVE_ARG}")),
            ("URLInfoAbout", SITE.to_string()),
            ("HelpLink", format!("{SITE}/issues")),
        ] {
            set_hkcu_str(&self.entry, Some(name), &value)?;
        }
        let size = std::fs::metadata(home).map_or(0, |file| (file.len() / 1024) as u32);
        for (name, value) in [("NoModify", 1), ("NoRepair", 1), ("EstimatedSize", size)] {
            set_hkcu_dword(&self.entry, name, value)?;
        }
        Ok(())
    }

    fn make_shortcut(&self, home: &Path) -> windows::core::Result<()> {
        let _com = ComStaGuard::init();
        let _ = std::fs::create_dir_all(&self.menu);
        let wide = |path: &Path| HSTRING::from(path.as_os_str());
        // SAFETY: The shell's own object, used on this COM thread; the strings outlive the calls.
        unsafe {
            let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            shortcut.SetPath(&wide(home))?;
            shortcut.SetWorkingDirectory(&wide(&self.folder))?;
            shortcut.cast::<IPersistFile>()?.Save(&wide(&self.shortcut()), true)
        }
    }

    /// Has Windows know nothing of the Sonari at `home`.
    fn forget(&self, home: &Path) {
        let shortcut = self.shortcut();
        if leads_to(&shortcut).is_some_and(|program| is_same(&program, home)) {
            let _ = std::fs::remove_file(shortcut);
        }
        delete_hkcu_tree(&self.entry);
    }

    /// Takes back that the Sonari at `exe` was installed at `home`: it is where it was.
    pub(super) fn undo(&self, exe: &Path, home: &Path) {
        if is_same(exe, home) {
            self.forget(home);
        } else {
            self.clear(home);
        }
    }

    /// Takes the Sonari at `home` out of this PC, and nothing that someone else put in its folder.
    fn clear(&self, home: &Path) {
        self.forget(home);
        if home.exists() && std::fs::remove_file(home).is_err() {
            // A program that runs can be moved and not deleted: it goes where Windows clears things
            // away by itself.
            let _ = again(|| std::fs::rename(home, std::env::temp_dir().join(format!("sonari-gone-{}.exe", std::process::id()))));
        }
        clear_old(home);
        let _ = std::fs::remove_file(beside(home, ".new"));
        let _ = std::fs::remove_dir(&self.folder);
    }
}

/// Puts the program of `exe` at `home`. It is written anew, not copied: that it came from the internet
/// is said of the file that was downloaded, which was opened knowing it.
fn bring(exe: &Path, home: &Path) -> io::Result<()> {
    let part = beside(home, ".part");
    let brought = std::fs::read(exe).and_then(|program| std::fs::write(&part, program)).and_then(|()| take_place(&part, home));
    if brought.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    brought.map(|_| ())
}

fn is_same(one: &Path, other: &Path) -> bool {
    one.as_os_str().eq_ignore_ascii_case(other.as_os_str())
}

/// The program the shortcut at `path` starts.
fn leads_to(path: &Path) -> Option<PathBuf> {
    if !path.exists() {
        return None;
    }
    let _com = ComStaGuard::init();
    let mut program = [0u16; 1024];
    // SAFETY: Reads a file of the user's through the shell's own object, on this COM thread, into a
    // buffer whose length it is given.
    unsafe {
        let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        shortcut.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(path.as_os_str()), STGM_READ).ok()?;
        shortcut.GetPath(&mut program, std::ptr::null_mut(), 0).ok()?;
    }
    let long = program.iter().position(|&unit| unit == 0)?;
    (long > 0).then(|| PathBuf::from(String::from_utf16_lossy(&program[..long])))
}

/// Whether the Sonari that runs is installed nowhere, and no other is.
pub(super) fn is_loose() -> bool {
    std::env::current_exe().is_ok_and(|exe| Home::mine().wants(&exe))
}

/// Whether Sonari was started only for it to leave this PC.
pub(super) fn is_to_leave(args: &[String]) -> bool {
    matches!(args, [only] if only == LEAVE_ARG)
}

/// Has the installed Sonari leave this PC, with no window open any more. `erase` when what the person
/// kept in it goes too.
pub(super) fn leave(erase: bool) {
    let home = Home::mine();
    let Some(exe) = home.removable() else {
        return;
    };
    // A Sonari that is going away must not be asked to start with Windows.
    super::autostart::remove();
    unregister_sonari_browser(&exe);
    // The sites that were apps have no Sonari to open them.
    app_identity::unregister_all();
    if erase {
        // It holds its files until it ends.
        engine_wait::for_end(&web::data_folder());
        if let Some(local) = web::data_folder().parent() {
            erase_in(&super::data_dir(), local);
        }
    }
    home.clear(&exe);
}

/// Deletes all that Sonari keeps in Mako's two folders. Mako's own things in them stay.
fn erase_in(roaming: &Path, local: &Path) {
    let mut ours = vec![roaming.join("favicons"), roaming.join("start")];
    for file in [roaming, local].into_iter().flat_map(|folder| std::fs::read_dir(folder).into_iter().flatten().flatten()) {
        if file.file_name().to_string_lossy().to_lowercase().starts_with("sonari") {
            ours.push(file.path());
        }
    }
    for path in ours {
        let gone = |done: io::Result<()>| done.or_else(|error| if error.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(error) });
        let _ = again(|| gone(if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) }));
    }
    // Gone too when Mako has nothing in them.
    let _ = std::fs::remove_dir(roaming);
    let _ = std::fs::remove_dir(local);
}

impl SonariApp {
    /// Whether this window is to offer that Sonari be installed: once, to who opened it from where it
    /// was downloaded to.
    pub(super) fn offers_to_settle(&self) -> bool {
        !self.private && !self.settings().install_offered && is_loose()
    }

    /// Offers to install Sonari, saying what is lost when it starts again: files still coming, private
    /// windows.
    pub(super) fn ask_to_settle(&mut self, window: &mut MakoAppWindow) {
        let (files, private) = (self.has_files_coming(), self.shared.has_private());
        self.ask_of_sonari(window, AskKind::Settle { files, private });
    }

    /// Asks whether Sonari is to leave this PC, when it is there to.
    pub(super) fn ask_to_leave(&mut self, window: &mut MakoAppWindow) {
        if Home::mine().removable().is_some() {
            // The welcome screen would be over the question.
            self.welcome.lose_layer();
            let files = self.has_files_coming();
            self.ask_of_sonari(window, AskKind::Unsettle { files });
        }
    }

    pub(super) fn has_files_coming(&self) -> bool {
        self.library.downloads.items.iter().any(|d| d.live && d.is_active())
    }

    /// Says that Sonari broke the last time it was open, and offers a report of it.
    pub(super) fn tell_of_break(&mut self, window: &mut MakoAppWindow) {
        self.ask_of_sonari(window, AskKind::Broke);
        if self.sheets.iter().any(|sheet| sheet.ask.kind == AskKind::Broke) {
            crate::trouble::asked();
        }
    }

    /// Copies the report of what went wrong. It takes a moment to make, which nothing waits for.
    pub(super) fn copy_report(&self) {
        let facts = crate::trouble::Facts::new(&self.about.sonari, &self.about.engine, self.web.uses_the_card());
        let _ = std::thread::Builder::new().name("sonari-report".into()).spawn(move || {
            use mako_ui::widgets::text_field::Clipboard;
            crate::app_kit::clipboard::SystemClipboard.set_text(&crate::trouble::report(&facts));
        });
    }

    fn ask_of_sonari(&mut self, window: &mut MakoAppWindow, kind: AskKind) {
        let asked = |kind: &AskKind| matches!(kind, AskKind::Settle { .. } | AskKind::Unsettle { .. } | AskKind::Broke);
        let Some(tab) = self.tabs.active_id().filter(|_| !self.sheets.iter().any(|s| asked(&s.ask.kind))) else {
            return;
        };
        if self.own_icon.is_none() {
            self.own_icon = std::env::current_exe().ok().map(|exe| exe.to_string_lossy().into_owned());
        }
        self.file_icons.ask(self.own_icon.clone(), (ICON * self.scale).round() as u32);
        self.overview = false;
        self.ask(window, Ask { request: 0, tab, url: String::new(), origin: String::new(), kind, message: String::new() });
    }

    /// What was answered to it. It is not offered again; what else there was to tell comes after.
    pub(super) fn settle_answered(&mut self, window: &mut MakoAppWindow, yes: bool) {
        if !self.settings().install_offered {
            self.prefs.settings.install_offered = true;
            self.settings_changed(window);
        }
        if yes {
            self.shared.order(Order::Settle { from: window.hwnd() });
        } else if !self.is_settings() {
            self.greet(window);
        }
    }

    /// What there is to tell someone who opens Sonari: all of it, or what is new.
    pub(super) fn greet(&mut self, window: &mut MakoAppWindow) {
        if self.settings().welcomed {
            self.tell_news(window);
        } else {
            self.open_welcome(window, Greet::New);
        }
    }

    pub(super) fn leave_answered(&self, answer: &Answer) {
        match answer {
            Answer::Allow => self.shared.order(Order::Leave { erase: false }),
            Answer::Block => self.shared.order(Order::Leave { erase: true }),
            _ => {}
        }
    }

    /// Sonari could not be installed: it goes on as it was.
    pub(super) fn settle_failed(&mut self, window: &mut MakoAppWindow) {
        let Some(tab) = self.tabs.active_id() else {
            return;
        };
        let t = self.strings();
        let message = fill(t.settle_failed_detail, &[&Home::mine().folder.display()]);
        self.ask(window, Ask { request: 0, tab, url: String::new(), origin: t.settle_failed.to_string(), kind: AskKind::Help, message });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder and a key of this test's own, gone when it ends.
    struct Trial {
        root: PathBuf,
        home: Home,
    }

    impl Trial {
        fn new(name: &str) -> Self {
            let name = format!("sonari-settle-{name}-{}", std::process::id());
            let root = std::env::temp_dir().join(&name);
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("downloads")).unwrap();
            let home = Home { folder: root.join("Programs").join("Sonari"), menu: root.join("menu"), entry: format!(r"Software\MakoShell-test-{name}") };
            Self { root, home }
        }

        /// Sonari as it was downloaded.
        fn download(&self, program: &[u8]) -> PathBuf {
            let exe = self.root.join("downloads").join("mako-sonari (1).exe");
            std::fs::write(&exe, program).unwrap();
            exe
        }

        fn said(&self, name: &str) -> Option<String> {
            hkcu_str(&self.home.entry, Some(name))
        }
    }

    impl Drop for Trial {
        fn drop(&mut self) {
            delete_hkcu_tree(&self.home.entry);
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn names(folder: &Path) -> Vec<String> {
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let mut names: Vec<String> = files.map(|file| file.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn one_that_was_downloaded_is_installed_and_leaves_as_it_came() {
        let trial = Trial::new("whole");
        let (home, exe) = (&trial.home, trial.download(b"a program"));
        // As a browser writes on what it brought.
        let mark = PathBuf::from(format!("{}:Zone.Identifier", exe.display()));
        std::fs::write(&mark, b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        assert!(home.wants(&exe), "it is a file and no more");

        let installed = home.settle(&exe, "1.2.3").unwrap();
        assert_eq!(installed, home.folder.join(PROGRAM));
        assert_eq!(std::fs::read(&installed).unwrap(), b"a program");
        assert!(!PathBuf::from(format!("{}:Zone.Identifier", installed.display())).exists());
        assert_eq!(names(&home.folder), [PROGRAM], "and nothing half brought beside it");
        assert!(exe.exists(), "what the person downloaded is theirs to delete");
        assert_eq!(home.installed().as_deref(), Some(installed.as_path()));
        assert!(!home.wants(&exe) && !home.wants(&installed), "neither is offered it again");
        assert_eq!(trial.said("DisplayVersion").as_deref(), Some("1.2.3"));
        assert_eq!(trial.said("UninstallString"), Some(format!("\"{}\" {LEAVE_ARG}", installed.display())));
        assert!(leads_to(&home.shortcut()).is_some_and(|program| is_same(&program, &installed)));

        std::fs::write(home.folder.join("mine.txt"), b"of the person's").unwrap();
        std::fs::write(home.folder.join("mako-sonari.exe.old"), b"stepped aside").unwrap();
        home.clear(&installed);
        assert_eq!(names(&home.folder), ["mine.txt"]);
        assert!(names(&home.menu).is_empty() && trial.said("DisplayName").is_none() && home.installed().is_none());
        assert!(home.wants(&exe));
    }

    #[test]
    fn only_the_one_that_installed_itself_is_taken_away_by_itself() {
        let trial = Trial::new("whose");
        let (home, exe) = (&trial.home, trial.download(b"a program"));
        assert_eq!(home.removable(), None);
        let installed = home.settle(&exe, "1.2.3").unwrap();
        assert_eq!(home.removable(), Some(installed.clone()));
        // The installer ran over it.
        set_hkcu_str(&home.entry, Some("UninstallString"), &format!("\"{}\"", home.folder.join("uninstall.exe").display())).unwrap();
        assert_eq!(home.removable(), None);
        assert_eq!(home.installed(), Some(installed.clone()));
        // One opened from the folder itself is only made known, and taken back it is still there.
        home.forget(&installed);
        assert_eq!(home.settle(&installed, "1.2.3").unwrap(), installed);
        home.undo(&installed, &installed);
        assert!(installed.exists() && trial.said("DisplayName").is_none());
    }

    #[test]
    fn it_takes_the_place_of_one_left_there_and_keeps_a_shortcut_that_is_not_its_own() {
        let trial = Trial::new("left");
        let (home, exe) = (&trial.home, trial.download(b"newer"));
        std::fs::create_dir_all(&home.folder).unwrap();
        std::fs::write(home.folder.join(PROGRAM), b"older").unwrap();
        assert!(home.wants(&exe), "nothing in the list says that it is installed");
        let installed = home.settle(&exe, "1.2.3").unwrap();
        assert_eq!(std::fs::read(&installed).unwrap(), b"newer");

        let other = Home { folder: trial.root.join("other"), menu: home.menu.clone(), entry: home.entry.clone() };
        other.make_shortcut(&trial.root.join("other").join(PROGRAM)).unwrap();
        home.clear(&installed);
        assert_eq!(names(&home.menu), ["Sonari.lnk"]);
    }

    #[test]
    fn it_is_not_offered_to_the_one_that_came_with_mako_and_one_that_cannot_be_leaves_nothing() {
        let trial = Trial::new("not");
        let (home, exe) = (&trial.home, trial.download(b"a program"));
        std::fs::write(exe.with_file_name(SHELL), b"").unwrap();
        assert!(!home.wants(&exe));
        assert!(home.settle(&trial.root.join("none.exe"), "1.2.3").is_err());
        assert!(!home.folder.exists() && trial.said("DisplayName").is_none());
        // The folder's name is a file's.
        std::fs::remove_dir_all(trial.root.join("Programs")).unwrap();
        std::fs::write(trial.root.join("Programs"), b"").unwrap();
        assert!(home.settle(&exe, "1.2.3").is_err());
        assert!(trial.said("DisplayName").is_none());
    }

    #[test]
    fn what_was_kept_in_sonari_goes_and_what_is_of_mako_stays() {
        let trial = Trial::new("erase");
        let (roaming, local) = (trial.root.join("roaming"), trial.root.join("local"));
        for file in ["sonari.json", "sonari-library.json", "SonariExtensions/a/b.js", "favicons/a.png", "start/b.png", "settings.json", "store/x"] {
            let path = roaming.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        }
        for file in ["Sonari/EBWebView/Cookies", "SonariReading/a", "SonariTranslate/pt", "mako-shell.log"] {
            let path = local.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        }
        erase_in(&roaming, &local);
        assert_eq!((names(&roaming), names(&local)), (vec!["settings.json".to_string(), "store".into()], vec!["mako-shell.log".to_string()]));
        std::fs::remove_file(local.join("mako-shell.log")).unwrap();
        erase_in(&roaming, &local);
        assert!(!local.exists() && roaming.exists());
    }

    #[test]
    fn it_leaves_only_when_that_is_all_it_was_started_for() {
        let args = |args: &[&str]| args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
        assert!(is_to_leave(&args(&[LEAVE_ARG])));
        assert!(!is_to_leave(&args(&[])) && !is_to_leave(&args(&["https://a.com/", LEAVE_ARG])));
    }
}
