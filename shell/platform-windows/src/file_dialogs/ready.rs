//! The Finders that are asked for files. One stands ready before anybody asks: its program started,
//! its window made and drawn once, and not seen. Starting one is a third of a second of nothing but
//! computing, which on a busy computer takes several times that and loses to Windows' dialog. One
//! that only has to hear who asks and show itself does not.
//!
//! At rest it draws nothing and moves nothing. It goes with Mako, however Mako goes.

use std::cell::Cell;
use std::ffi::OsString;
use std::os::windows::io::AsRawHandle;
use std::process::{Child, Command};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use finder_core::{PICKER_STANDBY, PickerRequest, PickerResult, PickerTold};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, SetPriorityClass, TerminateProcess,
    WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, IsWindow, IsWindowVisible, SMTO_NORMAL, SendMessageTimeoutW, WM_NULL,
};
use windows::core::{PCWSTR, w};

use super::lock;
use crate::app_kit::file_dialog::AnswerFile;
use crate::elevation::{UserProcess, is_elevated, spawn_as_user};
use crate::picker_ready::tell;
use crate::probe_dwm_visual::capture_log;
use crate::window_query::window_pid;

/// The class of the Finder's window.
const WINDOW: PCWSTR = w!("MakoFinderWindow");
/// How long after Mako begins, or after one was used, the next one starts: what the user is doing
/// then goes first.
const STARTS_AFTER: Duration = Duration::from_secs(1);
/// How many in a row may be gone when they are needed, before none is kept ready any more.
const LOST_AT_MOST: u32 = 3;

static KEPT: Mutex<Kept> = Mutex::new(Kept::new());

struct Kept {
    is_wanted: bool,
    ready: Option<Picker>,
    /// The next one is about to start, or starts.
    is_coming: bool,
    lost: u32,
}

impl Kept {
    const fn new() -> Self {
        Self { is_wanted: false, ready: None, is_coming: false, lost: 0 }
    }

    /// Whether the next one has to start now, which is then up to who asked.
    fn wants_another(&mut self) -> bool {
        let wants =
            self.is_wanted && self.ready.is_none() && !self.is_coming && self.lost < LOST_AT_MOST;
        self.is_coming |= wants;
        wants
    }

    /// The next one did start, or did not. Gives it back when nobody wants it any more.
    fn has_come(&mut self, picker: Option<Picker>) -> Option<Picker> {
        self.is_coming = false;
        if self.is_wanted { std::mem::replace(&mut self.ready, picker) } else { picker }
    }

    /// The one that is ready, unless it `is_there` no more: its program was closed or failed.
    fn hand_over(&mut self, is_there: impl FnOnce(&Picker) -> bool) -> Option<Picker> {
        let ready = self.ready.take()?;
        let is_there = is_there(&ready);
        self.lost = if is_there { 0 } else { self.lost + 1 };
        is_there.then_some(Picker { was_ready: true, ..ready })
    }
}

/// From now on one is kept ready, or no longer is.
pub(super) fn keep(on: bool) {
    let before = {
        let mut kept = lock(&KEPT);
        kept.is_wanted = on;
        kept.lost = 0;
        if on { None } else { kept.ready.take() }
    };
    if let Some(before) = before {
        before.end();
    }
    if on {
        get_another();
    }
}

/// Has the next one get ready, in a moment.
pub(super) fn get_another() {
    if !lock(&KEPT).wants_another() {
        return;
    }
    let starts = std::thread::Builder::new().name("mako-finder-ready".into()).spawn(|| {
        std::thread::sleep(STARTS_AFTER);
        let is_wanted = lock(&KEPT).is_wanted;
        let picker = is_wanted.then(Picker::start).flatten();
        let unwanted = lock(&KEPT).has_come(picker);
        if let Some(unwanted) = unwanted {
            unwanted.end();
        }
    });
    if starts.is_err() {
        lock(&KEPT).has_come(None);
    }
}

/// The one that is ready, or one that only starts now.
pub(super) fn take() -> Option<Picker> {
    let ready = lock(&KEPT).hand_over(Picker::is_there);
    let picker = ready.or_else(Picker::start)?;
    picker.hurry(true);
    Some(picker)
}

/// A Finder to choose in, with the user's rights even when Mako has more.
pub(super) struct Picker {
    process: Process,
    window: Cell<isize>,
    answer: AnswerFile,
    was_ready: bool,
}

enum Process {
    Own(Child),
    AsUser(UserProcess),
}

// SAFETY: A process is waited for and ended from any thread; the handle is this one's own.
unsafe impl Send for Picker {}

impl Picker {
    fn start() -> Option<Self> {
        let exe = crate::default_apps::finder_exe_path()?;
        let args = [OsString::from(PICKER_STANDBY)];
        let process = if is_elevated() {
            Process::AsUser(spawn_as_user(&exe, &args)?)
        } else {
            Process::Own(Command::new(exe).args(args).spawn().ok()?)
        };
        let (window, answer) = (Cell::new(0), AnswerFile::new());
        let picker = Self { process, window, answer, was_ready: false };
        if !goes_with_mako(picker.handle()) {
            capture_log("file dialogs: the Finder that stands ready would outlive Mako");
        }
        Some(picker)
    }

    fn handle(&self) -> HANDLE {
        match &self.process {
            Process::Own(child) => HANDLE(child.as_raw_handle()),
            Process::AsUser(process) => process.handle(),
        }
    }

    fn id(&self) -> u32 {
        match &self.process {
            Process::Own(child) => child.id(),
            Process::AsUser(process) => process.id(),
        }
    }

    /// Its program runs.
    pub fn is_there(&self) -> bool {
        // SAFETY: The handle is owned by `self`; this does not wait.
        unsafe { WaitForSingleObject(self.handle(), 0) != WAIT_OBJECT_0 }
    }

    /// Waits until its program ends, and no longer than `at_most`.
    pub fn wait(&self, at_most: Duration) {
        // SAFETY: The handle is owned by `self`, which outlives the wait.
        unsafe { WaitForSingleObject(self.handle(), at_most.as_millis() as u32) };
    }

    /// Its window, once it is made.
    pub fn window(&self) -> Option<HWND> {
        if self.window.get() == 0 {
            let mut last = None;
            // SAFETY: Goes through the windows of one class; one that goes meanwhile ends it.
            while let Ok(window) = unsafe { FindWindowExW(None, last, WINDOW, PCWSTR::null()) } {
                if window_pid(window) == self.id() {
                    self.window.set(window.0 as isize);
                    break;
                }
                last = Some(window);
            }
        }
        let window = HWND(self.window.get() as *mut _);
        (!window.is_invalid()).then_some(window)
    }

    /// Its window, while the user sees it.
    pub fn seen(&self) -> Option<HWND> {
        // SAFETY: A plain query; a stale HWND is not visible.
        self.window().filter(|window| unsafe { IsWindowVisible(*window) }.as_bool())
    }

    /// Its window was there and is not any more: it answered, or it failed.
    pub fn is_gone(&self) -> bool {
        // SAFETY: A plain query; a stale HWND is no window.
        let left = self.window().is_some_and(|window| !unsafe { IsWindow(Some(window)) }.as_bool());
        left || !self.is_there()
    }

    /// It stood ready, and did not only start as it was needed.
    pub fn was_ready(&self) -> bool {
        self.was_ready
    }

    /// Whether it hears what Windows has for it. One that works at something still does.
    pub fn answers(&self) -> bool {
        let Some(window) = self.window() else { return true };
        let (nothing, at_most) = ((WPARAM(0), LPARAM(0)), 500);
        // SAFETY: A message that asks for nothing, and a wait that ends.
        let answer = unsafe {
            SendMessageTimeoutW(window, WM_NULL, nothing.0, nothing.1, SMTO_NORMAL, at_most, None)
        };
        answer.0 != 0
    }

    /// Tells it who asks, and what is known of that. `false` when it did not hear, as before its
    /// window is there.
    pub fn tell(&self, request: &PickerRequest, is_all: bool) -> bool {
        let told = PickerTold { request: request.clone(), result: self.answer.path().into(), is_all };
        self.window().is_some_and(|window| tell(window, &told))
    }

    /// What was chosen in it. `None` when it ended with no answer.
    pub fn answer(&self) -> Option<PickerResult> {
        self.answer.read()
    }

    /// Whether it goes before the programs that keep the computer busy: as it opens, and no longer.
    pub fn hurry(&self, on: bool) {
        let class = if on { ABOVE_NORMAL_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS };
        // SAFETY: The program that was started here.
        let _ = unsafe { SetPriorityClass(self.handle(), class) };
    }

    /// Nobody needs it any more.
    pub fn end(&self) {
        // SAFETY: The program that was started here, which has nothing of the user's to keep.
        let _ = unsafe { TerminateProcess(self.handle(), 1) };
    }
}

/// Has Windows end `process` when Mako does, and leave alone what was opened from it.
fn goes_with_mako(process: HANDLE) -> bool {
    static JOB: OnceLock<Option<isize>> = OnceLock::new();
    let job = JOB.get_or_init(|| {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
        // SAFETY: The limits outlive the call. The handle is never closed: that is for Windows to
        // do as Mako ends, and what ends the programs in it.
        unsafe {
            let job = CreateJobObjectW(None, PCWSTR::null()).ok()?;
            let limits = (&raw const limits, size_of_val(&limits) as u32);
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, limits.0.cast(), limits.1)
                .ok()?;
            Some(job.0 as isize)
        }
    });
    // SAFETY: Both handles are open: the one of the job for good, and the one of the caller's.
    job.is_some_and(|job| unsafe { AssignProcessToJobObject(HANDLE(job as *mut _), process) }.is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stands for a Finder, and is only this test's own process: it is asked nothing and never ended.
    fn no_finder() -> Picker {
        // SAFETY: A handle that stands for the calling process and needs no closing.
        let process = UserProcess::of(unsafe { windows::Win32::System::Threading::GetCurrentProcess() });
        let (window, answer) = (Cell::new(0), AnswerFile::new());
        Picker { process: Process::AsUser(process), window, answer, was_ready: false }
    }

    #[test]
    fn one_that_keeps_failing_is_not_started_for_ever() {
        let mut kept = Kept { is_wanted: true, ..Kept::new() };
        for _ in 0..LOST_AT_MOST {
            assert!(kept.wants_another());
            assert!(!kept.wants_another(), "one is already on its way");
            assert!(kept.has_come(Some(no_finder())).is_none());
            assert!(!kept.wants_another(), "one is enough");
            assert!(kept.hand_over(|_| false).is_none());
        }
        assert!(!kept.wants_another());

        let ready = Some(no_finder());
        kept = Kept { is_wanted: true, ready, lost: LOST_AT_MOST - 1, ..Kept::new() };
        assert!(kept.hand_over(|_| true).is_some_and(|picker| picker.was_ready()));
        assert!(kept.hand_over(|_| true).is_none(), "it is used once");
        assert!(kept.wants_another(), "it was there when it was needed: the count begins again");
        kept.is_wanted = false;
        assert!(kept.has_come(Some(no_finder())).is_some(), "nobody wants it by now");
        assert!(!kept.wants_another());
    }

    #[test]
    fn it_says_nothing_before_it_has_a_window_and_an_answer() {
        let picker = no_finder();
        assert!(picker.is_there() && !picker.is_gone());
        assert_eq!(picker.seen(), None);
        assert!(!picker.tell(&PickerRequest::default(), true));
        assert!(picker.answer().is_none());
    }
}
