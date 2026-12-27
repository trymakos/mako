//! The engine of the Sonari before this one, which ends a little after it does. Asked for pages
//! meanwhile it refuses them, or makes them and takes them with it: this one waits for its end, and
//! asks again for what was refused.
//!
//! Now and then it does not end: with no page and no Sonari it goes on, and whoever asks it for one
//! waits for ever, with an empty window. That one is given a while, and ended.

use std::io::ErrorKind;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject};

use crate::app_window::AppWakeHandle;

use super::monitor;

/// How long a Sonari that starts again waits for the engine of the one before.
const ENDS_WITHIN: Duration = Duration::from_secs(5);
const LOOKS_EVERY: Duration = Duration::from_millis(20);
/// And one that the person opened, with its window already there.
const LEFT_FOR: Duration = Duration::from_secs(4);
/// Most are gone by then, and nobody asks whose they were.
const SOON: Duration = Duration::from_millis(300);
/// How long the end of one takes, once it is ended.
const GOES_WITHIN: Duration = Duration::from_secs(2);
/// How often what the engine refused is asked for again: for some ten seconds, less and less often.
const MOST: u32 = 9;
const STEP: Duration = Duration::from_millis(250);
const LONGEST: Duration = Duration::from_millis(1500);

/// Waits for the engine of `folder`, whose Sonari has ended, to end too.
pub(super) fn for_end(folder: &Path) {
    see_off(&lock_of(folder), ENDS_WITHIN);
}

/// The file an engine holds for as long as it runs in `folder`.
fn lock_of(folder: &Path) -> PathBuf {
    folder.join("EBWebView").join("lockfile")
}

/// An engine that was in the folder before this Sonari asked for one. No window asks until it is
/// gone.
pub(super) struct Leaving {
    gone: AtomicBool,
    windows: Mutex<Vec<AppWakeHandle>>,
}

impl Leaving {
    /// The one in `folder`, seen off on a thread of its own; `None` with nobody there.
    pub(super) fn of(folder: &Path) -> Option<Arc<Self>> {
        let lock = lock_of(folder);
        if !is_held(&lock) {
            return None;
        }
        let leaving = Arc::new(Self { gone: AtomicBool::new(false), windows: Mutex::default() });
        let told = leaving.clone();
        std::thread::Builder::new()
            .name("sonari-engine-left".into())
            .spawn(move || {
                see_off(&lock, LEFT_FOR);
                told.end();
            })
            .ok()?;
        Some(leaving)
    }

    pub(super) fn is_gone(&self) -> bool {
        self.gone.load(Ordering::Acquire)
    }

    /// Has `window` woken once it is gone.
    pub(super) fn tell(&self, window: AppWakeHandle) {
        let mut windows = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_gone() {
            window.wake();
        } else {
            windows.push(window);
        }
    }

    fn end(&self) {
        let mut windows = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        self.gone.store(true, Ordering::Release);
        windows.drain(..).for_each(AppWakeHandle::wake);
    }
}

/// Waits for `within` for the engine that holds `lock` to end, and ends it when no Sonari has it
/// any more. One that another Sonari still has is shared with it, as two windows do.
fn see_off(lock: &Path, within: Duration) {
    if ends(lock, SOON) {
        return;
    }
    let Some(holder) = holder_of(lock) else {
        ends(lock, within.saturating_sub(SOON));
        return;
    };
    if !monitor::is_engine_left(holder.process) || ends(lock, within.saturating_sub(SOON)) {
        return;
    }
    if holder.end() {
        ends(lock, GOES_WITHIN);
    }
}

/// A process, by its number and when it began: the number alone may be given to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Holder {
    process: u32,
    began: u64,
}

impl Holder {
    /// Ends it, and waits for that.
    fn end(self) -> bool {
        if monitor::born(self.process) != Some(self.began) {
            return false;
        }
        // SAFETY: The handle is of the process just looked at, and closed here.
        unsafe {
            let access = PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
            let Ok(handle) = OpenProcess(access, false, self.process) else {
                return false;
            };
            let ended = TerminateProcess(handle, 1).is_ok();
            if ended {
                WaitForSingleObject(handle, GOES_WITHIN.as_millis() as u32);
            }
            let _ = CloseHandle(handle);
            ended
        }
    }
}

/// Windows' Restart Manager, which says who has a file open.
mod restart {
    use super::FILETIME;

    pub(super) const KEY: usize = 33;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct Process {
        pub(super) id: u32,
        pub(super) began: FILETIME,
        pub(super) app: [u16; 256],
        pub(super) service: [u16; 64],
        pub(super) kind: i32,
        pub(super) status: u32,
        pub(super) session: u32,
        pub(super) restartable: i32,
    }

    windows::core::link!("rstrtmgr.dll" "system" fn RmStartSession(session: *mut u32, flags: u32, key: *mut u16) -> u32);
    windows::core::link!("rstrtmgr.dll" "system" fn RmRegisterResources(session: u32, files: u32, names: *const *const u16, apps: u32, processes: *const core::ffi::c_void, services: u32, service_names: *const *const u16) -> u32);
    windows::core::link!("rstrtmgr.dll" "system" fn RmGetList(session: u32, needed: *mut u32, count: *mut u32, list: *mut Process, reasons: *mut u32) -> u32);
    windows::core::link!("rstrtmgr.dll" "system" fn RmEndSession(session: u32) -> u32);
}

/// Who has `file` open, when it is one process alone.
fn holder_of(file: &Path) -> Option<Holder> {
    let name: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    let (mut session, mut key) = (0u32, [0u16; restart::KEY]);
    // SAFETY: The key has the length asked for, and the session is ended below.
    if unsafe { restart::RmStartSession(&mut session, 0, key.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: `Process` is numbers alone, all of them good as zero.
    let mut list: [restart::Process; 2] = unsafe { std::mem::zeroed() };
    let (mut needed, mut count, mut reasons) = (0u32, list.len() as u32, 0u32);
    // SAFETY: One name, ended by a zero, and a list with room for as many as `count` says; all of
    // them outlive the calls. Nothing is asked to close or to start again.
    let listed = unsafe {
        let names = [name.as_ptr()];
        let listed = restart::RmRegisterResources(session, 1, names.as_ptr(), 0, std::ptr::null(), 0, std::ptr::null()) == 0
            && restart::RmGetList(session, &mut needed, &mut count, list.as_mut_ptr(), &mut reasons) == 0;
        restart::RmEndSession(session);
        listed
    };
    (listed && count == 1).then(|| Holder { process: list[0].id, began: monitor::ticks(list[0].began) })
}

/// Whether nobody holds `lock` any more, looked at for `within`.
fn ends(lock: &Path, within: Duration) -> bool {
    let since = Instant::now();
    while is_held(lock) {
        if since.elapsed() >= within {
            return false;
        }
        std::thread::sleep(LOOKS_EVERY);
    }
    true
}

/// An engine that runs lets others read the file, not write it, and the file goes with it. One that
/// can be written was left by a PC that went off.
fn is_held(lock: &Path) -> bool {
    let opened = std::fs::OpenOptions::new().write(true).open(lock);
    opened.is_err_and(|error| error.kind() != ErrorKind::NotFound)
}

/// The times in a row that the engine refused.
#[derive(Debug, Default)]
pub(super) struct Refusals(u32);

impl Refusals {
    /// Refused once more: how long until it is asked again, or `None` to give up. The count then
    /// begins anew, for when the person asks.
    pub(super) fn another(&mut self) -> Option<Duration> {
        self.0 += 1;
        if self.0 > MOST {
            self.0 = 0;
            return None;
        }
        Some((STEP * self.0).min(LONGEST))
    }

    /// It gave what was asked.
    pub(super) fn end(&mut self) {
        self.0 = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;

    #[test]
    fn it_asks_again_for_a_while_and_then_gives_up() {
        let mut refusals = Refusals::default();
        let waits: Vec<Duration> = std::iter::from_fn(|| refusals.another()).collect();
        assert_eq!(waits.len(), MOST as usize);
        assert_eq!((waits[0], *waits.last().unwrap()), (STEP, LONGEST));
        assert!(waits.is_sorted());
        let all: Duration = waits.iter().sum();
        assert!((Duration::from_secs(8)..Duration::from_secs(15)).contains(&all), "{all:?}");
        assert_eq!(refusals.another(), Some(STEP), "asked by the person, it begins anew");
        refusals.end();
        assert_eq!(refusals.another(), Some(STEP));
    }

    #[test]
    fn an_engine_that_ends_is_waited_for_and_one_long_gone_is_not() {
        let folder = std::env::temp_dir().join(format!("sonari-engine-wait-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let lock = folder.join("lockfile");
        assert!(ends(&lock, Duration::ZERO), "there is none");
        std::fs::write(&lock, "").unwrap();
        assert!(ends(&lock, Duration::ZERO), "left behind, nobody has it");
        // As the engine has it.
        let held = std::fs::OpenOptions::new().write(true).share_mode(FILE_SHARE_READ.0).open(&lock).unwrap();
        assert!(std::fs::read(&lock).is_ok());
        assert!(!ends(&lock, Duration::from_millis(60)), "it still runs");
        let engine = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            drop(held);
        });
        assert!(ends(&lock, Duration::from_secs(20)));
        engine.join().unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn who_has_a_file_open_is_known_and_a_program_that_is_no_engine_is_left_alone() {
        let folder = std::env::temp_dir().join(format!("sonari-engine-left-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("EBWebView")).unwrap();
        let lock = lock_of(&folder);
        assert!(Leaving::of(&folder).is_none(), "nobody is there");
        let held = std::fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(FILE_SHARE_READ.0).open(&lock).unwrap();
        let me = std::process::id();
        assert_eq!(holder_of(&lock), Some(Holder { process: me, began: monitor::born(me).unwrap() }));
        // It is no engine: nobody waits the whole while for it, and it goes on.
        let since = Instant::now();
        see_off(&lock, Duration::from_secs(30));
        assert!(since.elapsed() < Duration::from_secs(10));
        assert!(is_held(&lock));
        // One whose number was given to another process is not ended.
        assert!(!Holder { process: me, began: 1 }.end());
        drop(held);
        assert_eq!(holder_of(&lock), None);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_window_is_told_once_the_engine_is_gone_also_when_it_asks_late() {
        let leaving = Leaving { gone: AtomicBool::new(false), windows: Mutex::default() };
        leaving.tell(AppWakeHandle::noop_for_test());
        assert!(!leaving.is_gone());
        assert_eq!(leaving.windows.lock().unwrap().len(), 1);
        leaving.end();
        assert!(leaving.is_gone());
        leaving.tell(AppWakeHandle::noop_for_test());
        assert!(leaving.windows.lock().unwrap().is_empty(), "told at once, and nobody waits");
    }
}
