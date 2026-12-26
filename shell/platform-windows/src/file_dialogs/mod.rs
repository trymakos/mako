//! The Finder in the place of Windows' dialogs to open and save, in every app.
//!
//! Nothing of Mako's goes into the app that asks. Its dialog is a window like any other: Mako hears
//! of it as it is made, some tenths of a second before it shows, and makes it clear
//! ([`hide_clear`]), as it does with a window that is dragged. The Finder opens in its place with
//! what it asks for, and what is chosen there is typed into it ([`theirs`]). So the app gets the
//! answer from the dialog it opened, with the rights it had.
//!
//! What cannot be done this way stays with Windows: a dialog that is not understood, the Finder that
//! does not start, an answer that is not taken. Then the dialog is seen again, as if Mako were not
//! there. One left clear by a Mako that is gone is brought back by `shell-recovery.exe`, with every
//! other window marked so.

mod places;
#[cfg(test)]
mod tests;
mod theirs;

use std::ffi::{OsString, c_void};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use finder_core::PickerMode;
use shell_core::WindowId;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Threading::{
    GetCurrentThreadId, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Accessibility::{
    HWINEVENTHOOK, NotifyWinEvent, SetWinEventHook, UnhookWinEvent,
};
use windows::Win32::UI::Controls::TDM_CLICK_BUTTON;
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, DispatchMessageW, EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, EnumWindows, GA_ROOT, GW_OWNER, GetAncestor,
    GetForegroundWindow, GetMessageW, GetWindow, IDYES, IsWindow, IsWindowVisible, MSG, OBJID_WINDOW,
    PM_NOREMOVE, PeekMessageW, PostMessageW, PostThreadMessageW, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT,
};
use windows::core::BOOL;

use crate::app_kit::file_dialog::{Exchange, StaGuard, rect_of};
use crate::elevation::{UserProcess, is_elevated, spawn_as_user};
use crate::foreign_window::bring_window_forward;
use crate::probe_dwm_visual::capture_log;
use crate::title_strip::{hide_clear, show_clear};
use crate::window_query::{class_name, window_pid};
use theirs::Dialog;

const DIALOG: &str = "#32770";
/// What a dialog to open or save has in it, and no other dialog of Windows' does.
const VIEW: &str = "DUIViewWndClassName";
/// From when its view is made to when a dialog shows, on a computer that is busy.
const SHOWS_WITHIN: Duration = Duration::from_secs(8);
/// Its address is filled in as it shows, or a moment after.
const FILLS_WITHIN: Duration = Duration::from_millis(400);
/// From the answer to when the dialog is gone.
const GOES_WITHIN: Duration = Duration::from_secs(3);
/// How often the dialog is looked at while the Finder is open: whether the app closed it, or was
/// clicked and brought it forward.
const LOOKS_EVERY: Duration = Duration::from_millis(100);
/// The same until the Finder's window is there: it has its place before it is done growing in.
const OPENS_EVERY: Duration = Duration::from_millis(15);

static WATCH: Mutex<Option<Watch>> = Mutex::new(None);
/// The dialogs that are clear now. Never held while another program is asked something: the rest of
/// Mako looks here for every window it hears of.
static CLEAR: Mutex<Vec<Clear>> = Mutex::new(Vec::new());

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A window made clear, and how it was.
#[derive(Clone, Copy)]
struct Clear {
    hwnd: isize,
    /// `None` until it is clear.
    style: Option<isize>,
    /// The dialog it asks something over. `None` for a dialog itself.
    over: Option<isize>,
    /// The user already said, in the Finder, to save over the file that is there.
    saves_over: bool,
}

/// Whether `window` is one of Windows' dialogs that the Finder is there for. Nobody sees it, so to
/// the rest of Mako it is no window: no Marbles go on it, nothing animates it, and no list has it.
pub(crate) fn is_answered(window: HWND) -> bool {
    let raw = window.0 as isize;
    lock(&CLEAR).iter().any(|clear| clear.hwnd == raw)
}

/// From now on the Finder takes the place of Windows' dialogs, or no longer does. One that is open
/// goes on as it began.
pub fn follow(on: bool) {
    let mut watch = lock(&WATCH);
    if on != watch.is_some() {
        // Before another begins: each is told of every window.
        drop(watch.take());
        *watch = on.then(Watch::start).flatten();
    }
}

/// Mako goes: whatever it has clear is seen again.
pub fn end() {
    follow(false);
    let clear = std::mem::take(&mut *lock(&CLEAR));
    clear.into_iter().for_each(show_again);
}

/// The window is seen again, and those who follow windows hear of it as of one that just showed.
fn show_again(clear: Clear) {
    let hwnd = HWND(clear.hwnd as *mut c_void);
    // SAFETY: A plain query, where a stale HWND is no window, and an event with no pointer in it.
    unsafe {
        if IsWindow(Some(hwnd)).as_bool() {
            if let Some(style) = clear.style {
                show_clear(hwnd, style);
            }
            if IsWindowVisible(hwnd).as_bool() {
                NotifyWinEvent(EVENT_OBJECT_SHOW, hwnd, OBJID_WINDOW.0, CHILDID_SELF as i32);
            }
        }
    }
}

/// Hears of windows on a thread of its own, which sleeps until there is one.
struct Watch {
    thread: u32,
    hears: Option<JoinHandle<()>>,
}

impl Watch {
    fn start() -> Option<Self> {
        let (ready, is_ready) = channel();
        let hears = std::thread::Builder::new()
            .name("mako-file-dialogs".into())
            .spawn(move || hear(&ready))
            .ok()?;
        let thread = is_ready.recv().ok()?;
        Some(Self { thread, hears: Some(hears) })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: Posts to the thread of `hear`, which is there until it is told this.
        let told = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(hears) = self.hears.take().filter(|_| told.is_ok()) {
            let _ = hears.join();
        }
    }
}

fn hear(ready: &Sender<u32>) {
    let mut msg = MSG::default();
    // Not this process's own: the Dock opens none, and its programs ask the Finder themselves.
    let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
    // SAFETY: An out-of-context hook, called by this thread's own message loop and undone after it.
    unsafe {
        // Makes the queue, for `WM_QUIT` not to be lost.
        let _ = PeekMessageW(&raw mut msg, None, 0, 0, PM_NOREMOVE);
        let hook =
            SetWinEventHook(EVENT_OBJECT_CREATE, EVENT_OBJECT_CREATE, None, Some(made), 0, 0, flags);
        if hook.is_invalid() {
            capture_log("file dialogs: Windows does not tell of new windows");
            return;
        }
        let _ = ready.send(GetCurrentThreadId());
        while GetMessageW(&raw mut msg, None, 0, 0).0 > 0 {
            DispatchMessageW(&raw const msg);
        }
        let _ = UnhookWinEvent(hook);
    }
}

unsafe extern "system" fn made(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    if object != OBJID_WINDOW.0 || hwnd.is_invalid() {
        return;
    }
    match class_name(hwnd).as_str() {
        VIEW => {
            // SAFETY: A plain query of a window.
            let dialog = unsafe { GetAncestor(hwnd, GA_ROOT) };
            if class_name(dialog) == DIALOG && !is_of_mako(dialog) {
                take(dialog);
            }
        }
        DIALOG => hide_question(hwnd),
        _ => {}
    }
}

/// Mako's own programs open the Finder themselves, and Windows' dialog only when that failed.
fn is_of_mako(window: HWND) -> bool {
    let theirs = crate::tracker::query_process_exe_path(window_pid(window));
    let ours = std::env::current_exe().ok();
    match (theirs, ours) {
        (Some(theirs), Some(ours)) => is_in_the_folder_of(Path::new(&theirs), &ours),
        _ => false,
    }
}

fn is_in_the_folder_of(exe: &Path, ours: &Path) -> bool {
    let folder = |path: &Path| path.parent().map(|folder| folder.as_os_str().to_ascii_lowercase());
    folder(exe).is_some_and(|theirs| Some(theirs) == folder(ours))
}

/// Makes `dialog` clear before it shows, and answers it from a thread of its own.
fn take(dialog: HWND) {
    let raw = dialog.0 as isize;
    if lock(&CLEAR).iter().any(|clear| clear.hwnd == raw) {
        return;
    }
    if crate::default_apps::finder_exe_path().is_none() {
        return;
    }
    // One that already is see-through, or of a program with more rights than Mako has.
    if !take_away(dialog, None) {
        return;
    }
    let unseen = Unseen(raw);
    let _ = std::thread::Builder::new()
        .name("mako-file-dialog".into())
        .spawn(move || serve(&unseen));
}

/// The question whether to save over a file, which the Finder already asked.
fn hide_question(question: HWND) {
    // SAFETY: A plain query of a window.
    let owner = unsafe { GetWindow(question, GW_OWNER) }.map_or(0, |owner| owner.0 as isize);
    let was_asked = lock(&CLEAR).iter().any(|dialog| dialog.hwnd == owner && dialog.saves_over);
    if was_asked {
        take_away(question, Some(owner));
    }
}

/// Makes `window` clear. It is in the list before it is clear: the program it is of goes on
/// meanwhile, and could show it to the rest of Mako in between.
fn take_away(window: HWND, over: Option<isize>) -> bool {
    let hwnd = window.0 as isize;
    lock(&CLEAR).push(Clear { hwnd, style: None, over, saves_over: false });
    let style = hide_clear(window);
    let mut clear = lock(&CLEAR);
    if style.is_some() {
        if let Some(taken) = clear.iter_mut().find(|clear| clear.hwnd == hwnd) {
            taken.style = style;
        }
        return true;
    }
    let refused: Vec<Clear> = clear.extract_if(.., |clear| clear.hwnd == hwnd).collect();
    drop(clear);
    refused.into_iter().for_each(show_again);
    false
}

/// A dialog nobody sees, and what it asks over itself: they show again when this goes, unless they
/// are gone by then.
struct Unseen(isize);

impl Drop for Unseen {
    fn drop(&mut self) {
        let is_mine = |clear: &Clear| clear.hwnd == self.0 || clear.over == Some(self.0);
        let mine: Vec<Clear> = lock(&CLEAR).extract_if(.., |clear| is_mine(clear)).collect();
        mine.into_iter().for_each(show_again);
    }
}

/// What came of the Finder.
enum Outcome {
    Chosen(Vec<PathBuf>, usize),
    Nothing,
    /// The app closed its dialog meanwhile.
    Gone,
}

fn serve(unseen: &Unseen) {
    let _com = StaGuard::init();
    let window = HWND(unseen.0 as *mut c_void);
    let app = crate::win_anim::app_of_window(window);
    let log = |what: &str| capture_log(&format!("file dialogs: app={app} {what}"));
    let Some(dialog) = understood(window) else {
        return log("left to Windows: it does not ask as its dialogs do");
    };
    let mode = dialog.asks.mode;
    let since = Instant::now();
    let done = match ask_the_finder(window, &dialog) {
        None => return log("left to Windows: the Finder did not answer"),
        Some(Outcome::Gone) => return log("closed by the app"),
        Some(Outcome::Nothing) => dialog.cancel() && dialog.goes(GOES_WITHIN, || {}),
        Some(Outcome::Chosen(paths, filter)) => {
            let saves_over = mode == PickerMode::SaveFile && paths.iter().any(|path| path.exists());
            if saves_over && let Some(clear) = lock(&CLEAR).iter_mut().find(|it| it.hwnd == unseen.0) {
                clear.saves_over = true;
            }
            dialog.answer(&paths, filter) && dialog.goes(GOES_WITHIN, || say_yes(unseen.0))
        }
    };
    let took = since.elapsed().as_millis();
    if done {
        log(&format!("{mode:?} answered by the Finder in {took} ms"));
    } else {
        log(&format!("{mode:?} did not go as it was answered: it is seen again"));
    }
}

/// `window` once it shows and says all it has to. `None` when it is no dialog to open or save.
fn understood(window: HWND) -> Option<Dialog> {
    let is_there = || {
        // SAFETY: Plain queries; a stale HWND is neither.
        unsafe { (IsWindow(Some(window)).as_bool(), IsWindowVisible(window).as_bool()) }
    };
    let made = Instant::now();
    loop {
        match is_there() {
            (true, true) => break,
            (true, false) if made.elapsed() < SHOWS_WITHIN => {
                std::thread::sleep(Duration::from_millis(5));
            }
            _ => return None,
        }
    }
    let shown = Instant::now();
    loop {
        let dialog = Dialog::read(window);
        let is_full = dialog.as_ref().is_some_and(|dialog| dialog.asks.initial_dir.is_some());
        if is_full || shown.elapsed() >= FILLS_WITHIN {
            return dialog;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Where the Finder's window goes among the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// Before all, with the focus: Windows' dialog has it, or was about to.
    Front,
    /// Where Windows' dialog is, just over the app that asked. Windows puts the window of a program
    /// that may not take the focus under that app, so it would open and be seen no more.
    OverTheApp,
    AsItIs,
}

/// Where the Finder goes as it opens (`is_new`), and each time the app is clicked: Windows then
/// brings its dialog forward, which nobody sees.
fn place_of(finder: HWND, front: HWND, dialog: HWND, owner: HWND, is_new: bool) -> Place {
    if finder == front {
        Place::AsItIs
    } else if front == dialog || (is_new && (front == owner || front.is_invalid())) {
        Place::Front
    } else if is_new {
        Place::OverTheApp
    } else {
        Place::AsItIs
    }
}

/// Opens the Finder over the window that asked, and waits for what is chosen in it.
fn ask_the_finder(window: HWND, dialog: &Dialog) -> Option<Outcome> {
    let exe = crate::default_apps::finder_exe_path()?;
    let mut asks = dialog.asks.clone();
    // SAFETY: Plain queries of a window.
    let owner = unsafe { GetWindow(window, GW_OWNER) }.unwrap_or_default();
    // SAFETY: As above.
    let over = if unsafe { IsWindowVisible(owner) }.as_bool() { owner } else { window };
    asks.over = rect_of(over);
    let exchange = Exchange::new(&asks)?;
    let picker = Picker::start(&exe, &exchange.args())?;
    let mut shown: Option<HWND> = None;
    loop {
        let every = if shown.is_none() { OPENS_EVERY } else { LOOKS_EVERY };
        // SAFETY: The handle is owned by `picker`, which outlives the wait.
        let ended = unsafe { WaitForSingleObject(picker.handle(), every.as_millis() as u32) };
        if ended == WAIT_OBJECT_0 {
            break;
        }
        // SAFETY: A plain query; a stale HWND is no window.
        if !unsafe { IsWindow(Some(window)) }.as_bool() {
            // SAFETY: The program that was started above, which has nothing left to do.
            let _ = unsafe { TerminateProcess(picker.handle(), 1) };
            return Some(Outcome::Gone);
        }
        // SAFETY: A plain query.
        let front = unsafe { GetForegroundWindow() };
        // Its window goes a moment after it answered, and what is left of it may take seconds to end:
        // the app does not wait for that.
        // SAFETY: A plain query.
        if shown.is_some_and(|finder| !unsafe { IsWindow(Some(finder)) }.as_bool()) {
            if exchange.answer().is_some() {
                break;
            }
            continue;
        }
        let is_new = shown.is_none();
        shown = shown.or_else(|| window_of(picker.id()));
        let Some(finder) = shown else {
            continue;
        };
        match place_of(finder, front, window, owner, is_new) {
            Place::Front => {
                bring_window_forward(WindowId(finder.0 as u64));
            }
            Place::OverTheApp => {
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
                // SAFETY: Moves a window among the others, and leaves the focus where it is.
                let _ = unsafe { SetWindowPos(finder, Some(window), 0, 0, 0, 0, flags) };
            }
            Place::AsItIs => {}
        }
    }
    let result = exchange.answer()?;
    let filter = result.filter;
    let paths = result.all();
    Some(if paths.is_empty() { Outcome::Nothing } else { Outcome::Chosen(paths, filter) })
}

/// Says yes to the question whether to save over the file, once.
fn say_yes(dialog: isize) {
    let mut clear = lock(&CLEAR);
    let question = clear.iter_mut().find(|it| it.over == Some(dialog) && !it.saves_over);
    if let Some(question) = question {
        let hwnd = HWND(question.hwnd as *mut c_void);
        // SAFETY: A plain query, then a message with no pointer in it.
        unsafe {
            if IsWindowVisible(hwnd).as_bool() {
                // Any other question has no such button: it stays, and is seen in the end.
                let yes = WPARAM(IDYES.0 as usize);
                question.saves_over =
                    PostMessageW(Some(hwnd), TDM_CLICK_BUTTON.0 as u32, yes, LPARAM(0)).is_ok();
            }
        }
    }
}

/// The Finder that was opened to choose, with the user's rights even when Mako has more.
enum Picker {
    Own(Child),
    AsUser(UserProcess),
}

impl Picker {
    fn start(exe: &Path, args: &[OsString]) -> Option<Self> {
        if is_elevated() {
            return spawn_as_user(exe, args).map(Self::AsUser);
        }
        Command::new(exe).args(args).spawn().ok().map(Self::Own)
    }

    fn handle(&self) -> HANDLE {
        match self {
            Self::Own(child) => HANDLE(child.as_raw_handle()),
            Self::AsUser(process) => process.handle(),
        }
    }

    fn id(&self) -> u32 {
        match self {
            Self::Own(child) => child.id(),
            Self::AsUser(process) => process.id(),
        }
    }
}

/// The window that the program `pid` shows.
fn window_of(pid: u32) -> Option<HWND> {
    struct Sought {
        pid: u32,
        found: Option<HWND>,
    }
    unsafe extern "system" fn each(hwnd: HWND, sought: LPARAM) -> BOOL {
        // SAFETY: `sought` is the local of `window_of`, which outlives the call; reads of a window.
        unsafe {
            let sought = &mut *(sought.0 as *mut Sought);
            let is_it = window_pid(hwnd) == sought.pid
                && IsWindowVisible(hwnd).as_bool()
                && GetWindow(hwnd, GW_OWNER).is_err();
            if is_it {
                sought.found = Some(hwnd);
            }
            (!is_it).into()
        }
    }
    let mut sought = Sought { pid, found: None };
    // SAFETY: The local outlives the enumeration, which ends with the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut sought as isize)) };
    sought.found
}
