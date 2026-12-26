//! Who has files of an app open: its installer cannot write over them, and gives up.

use std::collections::{BTreeSet, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use store_winget::{Place, Winget};
use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use windows::Win32::System::RestartManager::{
    CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmExplorer, RmGetList, RmRegisterResources,
    RmService, RmStartSession,
};
use windows::core::{PCWSTR, PWSTR};

use crate::clipboard::name_of;
use crate::tracker::{query_process_exe_path, to_wide_null};

/// What a program keeps open for as long as it runs: programs, and what they load.
const LOADED: [&str; 7] = ["exe", "dll", "ocx", "ax", "node", "pyd", "cpl"];
/// Windows takes some 25 ms to tell who has a file open.
const MOST: usize = 400;
const AT_ONCE: usize = 40;
const WAIT: Duration = Duration::from_secs(6);
/// The most entries of folders that are gone through for those files.
const LOOKED_AT: usize = 20_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Held {
    /// The app itself is open.
    pub itself: bool,
    /// The other programs, by name.
    pub others: Vec<String>,
}

/// Who has files open of the app that winget has here by the name `id`.
pub(super) fn held(id: &str) -> Held {
    let Ok(place) = Winget::start().and_then(|mut winget| winget.place(id)) else {
        return Held::default();
    };
    let shared = Shared::here();
    let Some(home) = home(&place, &shared) else {
        return Held::default();
    };
    let mut open = users_of_all(&programs_in(&home));
    open.remove(&std::process::id());
    told(
        open.into_iter().filter_map(query_process_exe_path),
        &home,
        &shared.windows,
    )
}

/// The folders that are of no app alone.
struct Shared {
    windows: PathBuf,
    others: Vec<PathBuf>,
}

impl Shared {
    fn here() -> Self {
        const NAMED: [&str; 10] = [
            "ProgramFiles",
            "ProgramFiles(x86)",
            "CommonProgramFiles",
            "CommonProgramFiles(x86)",
            "ProgramData",
            "PUBLIC",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "TEMP",
        ];
        let named = |name: &str| std::env::var_os(name).map(PathBuf::from);
        let programs = named("LOCALAPPDATA").map(|folder| folder.join("Programs"));
        let own = named("USERPROFILE").into_iter().flat_map(|own| {
            [
                own.join("Desktop"),
                own.join("Downloads"),
                own.join("Documents"),
            ]
        });
        Self {
            windows: named("SystemRoot").unwrap_or_else(|| PathBuf::from(r"C:\Windows")),
            others: NAMED
                .into_iter()
                .filter_map(named)
                .chain(programs)
                .chain(own)
                .collect(),
        }
    }

    /// Whether `folder` can be one app's: none of these, nothing they are in, and not Windows'.
    fn leaves(&self, folder: &Path) -> bool {
        let plain = folder.is_absolute()
            && !folder.to_string_lossy().starts_with(r"\\")
            && !folder.components().any(|part| part == Component::ParentDir);
        plain
            && !is_in(folder, &self.windows)
            && !self
                .others
                .iter()
                .chain([&self.windows])
                .any(|one| is_in(one, folder))
    }
}

/// Whether `path` is `folder` or in it; Windows tells no capitals from small letters.
fn is_in(path: &Path, folder: &Path) -> bool {
    let low = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    low(path).starts_with(low(folder))
}

/// The folder of an app: the one its installer told, or else the one its remover is in. That one may
/// be a launcher's, which takes out what others made.
fn home(place: &Place, shared: &Shared) -> Option<PathBuf> {
    let told = Path::new(place.folder.trim().trim_matches('"'));
    let remover = Path::new(program_of(&place.remover)).parent();
    let home = std::iter::once(told)
        .chain(remover)
        .find(|folder| shared.leaves(folder))?;
    Some(home.to_path_buf())
}

/// The program of a command: `"C:\A b\c.exe" /S`, or `C:\A b\c.exe /S`.
fn program_of(command: &str) -> &str {
    let command = command.trim();
    if let Some(quoted) = command.strip_prefix('"') {
        return quoted.split('"').next().unwrap_or_default();
    }
    let end = command
        .to_ascii_lowercase()
        .find(".exe")
        .map_or(command.len(), |at| at + ".exe".len());
    &command[..end]
}

/// The programs in `home`, and what programs load: the nearest first.
fn programs_in(home: &Path) -> Vec<PathBuf> {
    let mut folders = VecDeque::from([home.to_path_buf()]);
    let (mut programs, mut seen) = (Vec::new(), 0);
    while let Some(folder) = folders.pop_front() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            seen += 1;
            if seen > LOOKED_AT || programs.len() == MOST {
                return programs;
            }
            // A link is neither: what it leads to is somewhere else.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            let loaded = || {
                path.extension()
                    .is_some_and(|end| LOADED.iter().any(|one| end.eq_ignore_ascii_case(one)))
            };
            if kind.is_dir() {
                folders.push_back(path);
            } else if kind.is_file() && loaded() {
                programs.push(path);
            }
        }
    }
    programs
}

/// The processes that have any of `files` open, as far as can be told in a few seconds.
fn users_of_all(files: &[PathBuf]) -> BTreeSet<u32> {
    let until = Instant::now() + WAIT;
    files
        .chunks(AT_ONCE)
        .take_while(|_| Instant::now() < until)
        .flat_map(users_of)
        .collect()
}

struct Session(u32);

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: Begun by `RmStartSession` and owned here alone.
        let _ = unsafe { RmEndSession(self.0) };
    }
}

/// Asks Windows which processes have any of `files` open, but for the services and what shows its
/// desktop: nobody closes those.
fn users_of(files: &[PathBuf]) -> Vec<u32> {
    let files: Vec<Vec<u16>> = files
        .iter()
        .map(|file| to_wide_null(&file.to_string_lossy()))
        .collect();
    let names: Vec<PCWSTR> = files.iter().map(|file| PCWSTR(file.as_ptr())).collect();
    let (mut session, mut key) = (0, [0u16; CCH_RM_SESSION_KEY as usize + 1]);
    // SAFETY: The key has the room that is asked for, and the names outlive the call they are in.
    let session = unsafe {
        if RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr())) != ERROR_SUCCESS {
            return Vec::new();
        }
        let session = Session(session);
        if RmRegisterResources(session.0, Some(&names), None, None) != ERROR_SUCCESS {
            return Vec::new();
        }
        session
    };
    let mut found = vec![RM_PROCESS_INFO::default(); 32];
    // Others may open them between being counted and being told.
    for _ in 0..4 {
        let (mut needed, mut told, mut why) = (0, found.len() as u32, 0);
        // SAFETY: `found` is as long as is said, and written up to there.
        let answer = unsafe {
            RmGetList(
                session.0,
                &mut needed,
                &mut told,
                Some(found.as_mut_ptr()),
                &mut why,
            )
        };
        if answer == ERROR_SUCCESS {
            let closes = |one: &&RM_PROCESS_INFO| {
                one.ApplicationType != RmService && one.ApplicationType != RmExplorer
            };
            return found
                .iter()
                .take(told as usize)
                .filter(closes)
                .map(|one| one.Process.dwProcessId)
                .collect();
        }
        if answer != ERROR_MORE_DATA {
            break;
        }
        found.resize(needed as usize + 8, RM_PROCESS_INFO::default());
    }
    Vec::new()
}

/// Who the `programs` are that have files of the app in `home` open. Those of Windows' own folder
/// work for others, and are not closed either.
fn told(programs: impl Iterator<Item = String>, home: &Path, windows: &Path) -> Held {
    let mut held = Held::default();
    for program in programs.filter(|program| !is_in(Path::new(program), windows)) {
        if is_in(Path::new(&program), home) {
            held.itself = true;
            continue;
        }
        let name = name_of(&program);
        if !held.others.contains(&name) {
            held.others.push(name);
        }
    }
    held
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::FreeLibrary;
    use windows::Win32::System::LibraryLoader::LoadLibraryW;

    use super::*;

    fn shared() -> Shared {
        let folders = [
            r"C:\Program Files",
            r"C:\Users\Ana",
            r"C:\Users\Ana\AppData\Local\Programs",
        ];
        Shared {
            windows: PathBuf::from(r"C:\Windows"),
            others: folders.map(PathBuf::from).to_vec(),
        }
    }

    fn found(folder: &str, remover: &str) -> String {
        let place = Place {
            folder: folder.into(),
            remover: remover.into(),
        };
        home(&place, &shared())
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn an_app_is_found_by_what_its_installer_told() {
        let studio = r"C:\Program Files\studio";
        assert_eq!(
            found("", r#""C:\Program Files\studio\uninstall.exe" /S"#),
            studio
        );
        assert_eq!(
            found("", r"C:\Program Files\studio\Uninstall.EXE /S"),
            studio
        );
        assert_eq!(
            found(r"C:\Program Files", r"C:\Program Files\studio\out.exe"),
            studio
        );
        assert_eq!(
            found(
                r"D:\Games\Chess",
                r#""C:\Program Files\seller\seller.exe" --out chess"#
            ),
            r"D:\Games\Chess"
        );
        assert!(found("", "").is_empty());
    }

    #[test]
    fn a_folder_of_many_apps_is_nobodys() {
        for folder in [
            r"C:\",
            r"C:\Program Files",
            r"c:\program files\",
            r"C:\Users",
            r"C:\Windows\Installer\{1}",
            r"\\server\apps\one",
            "one",
        ] {
            assert!(found(folder, "").is_empty(), "{folder}");
        }
        assert!(found("", "MsiExec.exe /X{1}").is_empty());
        assert!(
            found(
                r"C:\Program Files\one\..",
                r"C:\Windows\System32\msiexec.exe /X{1}"
            )
            .is_empty()
        );
    }

    #[test]
    fn an_app_that_is_open_is_told_from_the_others() {
        let home = Path::new(r"C:\Program Files\studio");
        let run = |programs: &[&str]| {
            told(
                programs.iter().map(|one| one.to_string()),
                home,
                Path::new(r"C:\Windows"),
            )
        };
        assert_eq!(run(&[]), Held::default());
        assert_eq!(run(&[r"C:\WINDOWS\System32\dllhost.exe"]), Held::default());
        assert_eq!(
            run(&[r"c:\program files\Studio\bin\studio.exe"]),
            Held {
                itself: true,
                others: Vec::new()
            }
        );
        let others = run(&[
            r"C:\nowhere\discord.exe",
            r"C:\nowhere\discord.exe",
            r"C:\Program Files\studio two\spotify.exe",
        ]);
        assert_eq!(
            others,
            Held {
                itself: false,
                others: vec!["Discord".into(), "Spotify".into()]
            }
        );
    }

    #[test]
    fn who_has_a_file_open_is_told_by_windows() {
        let home = std::env::temp_dir().join(format!("mako-store-held-{}", std::process::id()));
        let deep = home.join("data").join("plugins");
        std::fs::create_dir_all(&deep).expect("a folder");
        let file = deep.join("camera.DLL");
        std::fs::copy(Shared::here().windows.join(r"System32\version.dll"), &file)
            .expect("a library");
        std::fs::write(home.join("readme.txt"), "nothing to load").expect("a file");
        let files = programs_in(&home);
        assert_eq!(files, std::slice::from_ref(&file));
        let nobody = users_of_all(&files);
        let name = to_wide_null(&file.to_string_lossy());
        // SAFETY: A copy of a library of Windows', let go before its file goes.
        let library = unsafe { LoadLibraryW(PCWSTR(name.as_ptr())) }.expect("it loads");
        let me = users_of_all(&files);
        // SAFETY: Loaded just now, and nothing of it is used.
        let _ = unsafe { FreeLibrary(library) };
        let _ = std::fs::remove_dir_all(&home);
        assert!(nobody.is_empty(), "{nobody:?}");
        assert_eq!(me.into_iter().collect::<Vec<_>>(), [std::process::id()]);
    }

    /// Who has open the files of the apps in `MAKO_STORE_WINGET_IDS`. It closes nothing.
    #[test]
    #[ignore = "asks winget itself"]
    fn who_holds_the_apps_here() {
        let ids = std::env::var("MAKO_STORE_WINGET_IDS").unwrap_or_default();
        for id in ids.split(',').filter(|id| !id.is_empty()) {
            let place = Winget::start().and_then(|mut winget| winget.place(id));
            let home = place
                .as_ref()
                .ok()
                .and_then(|place| home(place, &Shared::here()))
                .unwrap_or_default();
            println!(
                "{id} is at {place:?}, {home:?}: {} programs",
                programs_in(&home).len()
            );
            let began = Instant::now();
            println!("{id}: {:?} in {:?}", held(id), began.elapsed());
        }
    }
}
