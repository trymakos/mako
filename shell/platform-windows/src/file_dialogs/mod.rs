//! The Finder in the place of Windows' dialogs to open and save, in every app.
//!
//! Nothing of Mako's goes into the app that asks. Its dialog is a window like any other: Mako hears
//! of it as the first of its fields is made, some tenths of a second before it shows, and makes it
//! clear, as it does with a window that is dragged. A Finder that stood ready for this ([`ready`])
//! is told what is known as it comes, and opens in its place once that is all, so nothing in it
//! changes before the eyes of who asked. That is just after the dialog itself is up, and not before:
//! as it comes, it brings the app before all else. What is chosen in the Finder is typed into the
//! dialog ([`theirs`]). So the app gets the answer from the dialog it opened, with the rights it had.
//!
//! The program that asks is busy making its dialog, and answers nothing until that is done but in a
//! moment here and there. So nothing here waits for it but on a thread of its own: to be made clear
//! (which takes effect in the first of those moments), to say what is in its fields. All else is
//! read from Windows, which knows it without asking.
//!
//! What cannot be done this way stays with Windows: a dialog that is not understood, the Finder that
//! does not start or no longer answers, an answer that is not taken. Then the dialog is seen again,
//! as if Mako were not there. One left clear by a Mako that is gone is brought back by
//! `shell-recovery.exe`, with every other window marked so.

mod places;
mod ready;
#[cfg(test)]
mod tests;
mod theirs;

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use finder_core::{PickerFilter, PickerMode, PickerRequest, PickerResult};
use shell_core::WindowId;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY,
    THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_NORMAL, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows::Win32::UI::Accessibility::{
    HWINEVENTHOOK, NotifyWinEvent, SetWinEventHook, UnhookWinEvent,
};
use windows::Win32::UI::Controls::TDM_CLICK_BUTTON;
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, DispatchMessageW, EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, GA_ROOT, GW_ENABLEDPOPUP,
    GW_HWNDPREV, GW_OWNER, GWL_EXSTYLE, GetAncestor, GetForegroundWindow, GetLayeredWindowAttributes,
    GetMessageW, GetParent, GetWindow,
    GetWindowLongPtrW, IDYES, IsWindow, IsWindowVisible, MSG, OBJID_WINDOW,
    PM_NOREMOVE, PeekMessageW, PostMessageW, PostThreadMessageW, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT,
    WS_EX_LAYERED, WS_EX_TOPMOST,
};

use crate::app_kit::file_dialog::{StaGuard, rect_of};
use crate::foreign_window::bring_window_forward;
use crate::probe_dwm_visual::capture_log;
use crate::title_strip::{clear_marked, is_clear, mark_clear, show_clear};
use crate::window_query::{class_name, window_pid};
use ready::Picker;
use theirs::{Dialog, Glance};

const DIALOG: &str = "#32770";
/// What a dialog to open or save has in it, and no other dialog of Windows' does. It comes late: it
/// is for those that are not told by their first field.
const VIEW: &str = "DUIViewWndClassName";
/// From the first of its fields to when a dialog shows and was read, and to when the Finder is seen,
/// on a computer that is busy.
const OPENS_WITHIN: Duration = Duration::from_secs(10);
/// Its address is filled in as it shows, or a moment after.
const FILLS_WITHIN: Duration = Duration::from_millis(400);
/// How long the fields of one that is known to open or save may take, from when it shows.
const IS_FULL_WITHIN: Duration = Duration::from_secs(2);
/// From the answer to when the dialog is gone.
const GOES_WITHIN: Duration = Duration::from_secs(3);
/// How often the dialog is looked at while the Finder is open: whether the app closed it, or was
/// clicked and brought it forward.
const LOOKS_EVERY: Duration = Duration::from_millis(30);
/// The same while both open: what is known goes to the Finder as it comes.
const OPENS_EVERY: Duration = Duration::from_millis(4);

/// How often to look at a dialog that opens `since` then. One that waits for a disk that sleeps is
/// not to keep the computer busy meanwhile.
fn opens_every(since: Instant) -> Duration {
    if since.elapsed() < OPENS_WITHIN { OPENS_EVERY } else { LOOKS_EVERY }
}

/// How often the Finder is asked whether it still answers, and how long it may not.
const ASKS_EVERY: Duration = Duration::from_secs(1);
const HANGS_FOR: Duration = Duration::from_secs(10);
/// How long one that stood ready may take to hear who asks. Every program gets slow when the memory
/// is full, and this is well over that.
const HEARS_WITHIN: Duration = Duration::from_secs(3);

static WATCH: Mutex<Option<Watch>> = Mutex::new(None);
/// The dialogs that are clear now. Never held while another program is asked something: the rest of
/// Mako looks here for every window it hears of.
static CLEAR: Mutex<Vec<Clear>> = Mutex::new(Vec::new());
/// How many windows are being made clear, each on a thread that waits for the window's program.
static CLEARING: AtomicUsize = AtomicUsize::new(0);

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A window made clear, or on its way to be.
#[derive(Clone, Copy)]
struct Clear {
    hwnd: isize,
    /// It was made so. Until then it is for who makes it clear to see that it still has to be.
    is_done: bool,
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
        ready::keep(watch.is_some());
    }
}

/// Mako goes: whatever it has clear is seen again.
pub fn end() {
    follow(false);
    let clear = std::mem::take(&mut *lock(&CLEAR));
    clear.into_iter().for_each(show_again);
    // Those that were only being made clear are given back by who was making them.
    let until = Instant::now() + Duration::from_millis(500);
    while CLEARING.load(Ordering::Acquire) > 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The window is seen again, and those who follow windows hear of it as of one that just showed.
fn show_again(clear: Clear) {
    let hwnd = HWND(clear.hwnd as *mut c_void);
    // SAFETY: A plain query, where a stale HWND is no window, and an event with no pointer in it.
    unsafe {
        if IsWindow(Some(hwnd)).as_bool() {
            if clear.is_done {
                give_back(hwnd);
            }
            if IsWindowVisible(hwnd).as_bool() {
                NotifyWinEvent(EVENT_OBJECT_SHOW, hwnd, OBJID_WINDOW.0, CHILDID_SELF as i32);
            }
        }
    }
}

/// Leaves the window with the style it has by now, but for what made it clear.
fn give_back(hwnd: HWND) {
    // SAFETY: A plain style read.
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    show_clear(hwnd, style & !(WS_EX_LAYERED.0 as isize));
}

/// Has this thread go before the programs that keep the computer busy, or as any other again.
fn hurry(as_much_as: THREAD_PRIORITY) {
    // SAFETY: Of the calling thread alone.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), as_much_as) };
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

/// It does next to nothing, and all of it before anything else runs: a dialog takes its first
/// messages once or twice before it shows, and it has to be asked by then.
fn hear(ready: &Sender<u32>) {
    hurry(THREAD_PRIORITY_TIME_CRITICAL);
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
        theirs::FIRST_FIELD => {
            // SAFETY: A plain query of a window.
            let dialog = unsafe { GetParent(hwnd) }.unwrap_or_default();
            if class_name(dialog) == DIALOG && theirs::begins_with(dialog, hwnd) {
                take(dialog);
            }
        }
        VIEW => {
            // SAFETY: A plain query of a window.
            let dialog = unsafe { GetAncestor(hwnd, GA_ROOT) };
            if class_name(dialog) == DIALOG {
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

/// Has `dialog` answered from a thread of its own.
fn take(dialog: HWND) {
    let raw = dialog.0 as isize;
    {
        let mut clear = lock(&CLEAR);
        if clear.iter().any(|clear| clear.hwnd == raw) {
            return;
        }
        clear.push(Clear { hwnd: raw, is_done: false, over: None, saves_over: false });
    }
    let unseen = Unseen(raw);
    let _ = std::thread::Builder::new().name("mako-file-dialog".into()).spawn(move || {
        hurry(THREAD_PRIORITY_HIGHEST);
        serve(&unseen);
    });
}

/// The question whether to save over a file, which the Finder already asked.
fn hide_question(question: HWND) {
    // SAFETY: A plain query of a window.
    let owner = unsafe { GetWindow(question, GW_OWNER) }.map_or(0, |owner| owner.0 as isize);
    let hwnd = question.0 as isize;
    {
        let mut clear = lock(&CLEAR);
        if !clear.iter().any(|dialog| dialog.hwnd == owner && dialog.saves_over) {
            return;
        }
        clear.push(Clear { hwnd, is_done: false, over: Some(owner), saves_over: false });
    }
    if !make_clear(question) {
        lock(&CLEAR).retain(|clear| clear.hwnd != hwnd);
    }
}

/// Has `window`, which is in the list, made clear as soon as its program has a moment. `false` for
/// one that already is see-through, or of a program with more rights than Mako has.
fn make_clear(window: HWND) -> bool {
    let Some(style) = mark_clear(window) else {
        return false;
    };
    let raw = window.0 as isize;
    CLEARING.fetch_add(1, Ordering::AcqRel);
    let clears = std::thread::Builder::new().name("mako-file-dialog-clear".into()).spawn(move || {
        hurry(THREAD_PRIORITY_HIGHEST);
        let window = HWND(raw as *mut c_void);
        clear_marked(window, style);
        let is_wanted = match lock(&CLEAR).iter_mut().find(|clear| clear.hwnd == raw) {
            Some(clear) => {
                clear.is_done = true;
                true
            }
            None => false,
        };
        // It was given back while its program was waited for.
        if !is_wanted {
            give_back(window);
        }
        CLEARING.fetch_sub(1, Ordering::AcqRel);
    });
    if clears.is_err() {
        CLEARING.fetch_sub(1, Ordering::AcqRel);
        give_back(window);
    }
    clears.is_ok()
}

/// Makes it clear once more when its program, making it, wrote its own style over that.
fn keep_clear(window: HWND) {
    let raw = window.0 as isize;
    let was_undone = {
        let mut clear = lock(&CLEAR);
        let undone = clear.iter_mut().find(|it| it.hwnd == raw && it.is_done && !is_clear(window));
        undone.map(|clear| clear.is_done = false).is_some()
    };
    if was_undone {
        make_clear(window);
    }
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
    Answered(PickerResult, Box<Dialog>),
    /// The app closed its dialog meanwhile.
    Gone,
    /// It is for Windows, and why.
    Left(&'static str),
}

/// When each was seen, and when the Finder was told all, from the first of the dialog's fields.
#[derive(Default)]
struct Seen {
    finder: Option<Duration>,
    dialog: Option<Duration>,
    told_all: Option<Duration>,
    in_sight: InSight,
}

/// How long something of Windows' own was in sight meanwhile, and what: nobody is to see any of it,
/// and what flashes by on somebody's computer is told by nothing else.
#[derive(Default)]
struct InSight {
    since: Option<Instant>,
    in_all: Duration,
    what: String,
}

impl InSight {
    fn look(&mut self, dialog: HWND) {
        let what = in_sight_of(dialog);
        self.note(what, Instant::now());
    }

    fn note(&mut self, what: Option<String>, now: Instant) {
        if let Some(before) = self.since.take() {
            self.in_all += now.saturating_duration_since(before);
        }
        if let Some(what) = what {
            self.since = Some(now);
            self.what = what;
        }
    }

    /// For the log, and nothing when nothing was.
    fn told(&self) -> String {
        if self.what.is_empty() {
            return String::new();
        }
        format!(", {} in sight for {} ms", self.what, self.in_all.as_millis())
    }
}

/// The class of what is seen of `dialog`: itself, or what it asks over itself.
fn in_sight_of(dialog: HWND) -> Option<String> {
    let is_seen = |window: HWND| {
        let mut alpha = 255;
        // SAFETY: Plain queries of a window, into a local; a stale HWND is not visible.
        unsafe {
            IsWindowVisible(window).as_bool()
                && !(is_clear(window)
                    && GetLayeredWindowAttributes(window, None, Some(&raw mut alpha), None).is_ok()
                    && alpha == 0)
        }
    };
    // SAFETY: A plain query of a window.
    let over = unsafe { GetWindow(dialog, GW_ENABLEDPOPUP) }.ok().filter(|over| *over != dialog);
    [Some(dialog), over].into_iter().flatten().find(|window| is_seen(*window)).map(class_name)
}

fn serve(unseen: &Unseen) {
    let since = Instant::now();
    let window = HWND(unseen.0 as *mut c_void);
    if is_of_mako(window) || crate::default_apps::finder_exe_path().is_none() {
        return;
    }
    // Before anything else: from here on it only takes a moment of its program's.
    let is_ours_to_clear = make_clear(window);
    let app = crate::win_anim::app_of_window(window);
    let log = |what: &str| capture_log(&format!("file dialogs: app={app} {what}"));
    if !is_ours_to_clear {
        return log("left to Windows: Mako may not touch its dialog");
    }
    let Some(picker) = ready::take() else {
        return log("left to Windows: the Finder does not start");
    };
    let mut seen = Seen::default();
    let outcome = ask_the_finder(window, &picker, since, &mut seen);
    ready::get_another();
    let ms = |at: Option<Duration>| at.map_or(-1, |at| at.as_millis() as i64);
    let (finder, theirs, told_all) = (ms(seen.finder), ms(seen.dialog), ms(seen.told_all));
    let (result, dialog) = match outcome {
        Outcome::Answered(result, dialog) => (result, dialog),
        Outcome::Gone => {
            picker.end();
            return log("closed by the app");
        }
        Outcome::Left(why) => {
            picker.end();
            return log(&format!("left to Windows: {why}"));
        }
    };
    let (mode, filter) = (dialog.asks.mode, result.filter);
    let paths = result.all();
    let done = if paths.is_empty() {
        dialog.cancel() && dialog.goes(GOES_WITHIN, || seen.in_sight.look(window))
    } else {
        let saves_over = mode == PickerMode::SaveFile && paths.iter().any(|path| path.exists());
        if saves_over && let Some(clear) = lock(&CLEAR).iter_mut().find(|it| it.hwnd == unseen.0) {
            clear.saves_over = true;
        }
        dialog.answer(&paths, filter)
            && dialog.goes(GOES_WITHIN, || {
                say_yes(unseen.0);
                seen.in_sight.look(window);
            })
    };
    let took = since.elapsed().as_millis();
    if done {
        log(&format!(
            "{mode:?} answered by the Finder in {took} ms (told all after {told_all} ms, seen after {finder} ms, Windows' after {theirs} ms{})",
            seen.in_sight.told()
        ));
    } else {
        log(&format!("{mode:?} did not go as it was answered: it is seen again"));
    }
}

/// What the threads that wait for the dialog's program find out.
enum News {
    Kinds(Vec<PickerFilter>, usize),
    Place(PathBuf),
    /// All of it, as it shows. `None` when it is no dialog to open or save after all.
    Read(Option<Dialog>),
    /// More than one file may be chosen in it.
    Several,
}

/// What is known of who asks, as it comes.
#[derive(Default)]
struct Known {
    asks: PickerRequest,
    address: Option<String>,
    /// What it asks for is known, which is when the Finder can open.
    is_enough: bool,
    is_all: bool,
    /// The Finder was not told of the last of it.
    is_news: bool,
}

impl Known {
    /// Takes what is seen of a dialog that is still being made. Gives its address when that is new.
    fn see(&mut self, glance: &Glance) -> Option<String> {
        if !self.is_enough || self.asks.mode != glance.mode || self.asks.title != glance.title {
            self.asks.mode = glance.mode;
            self.asks.title.clone_from(&glance.title);
            (self.is_enough, self.is_news) = (true, true);
        }
        let is_new = glance.address.is_some() && glance.address != self.address;
        is_new.then(|| self.address.clone_from(&glance.address))?;
        self.address.clone()
    }

    /// Takes what a thread found out, unless the dialog itself has said it all by now.
    fn hear(&mut self, news: News) -> Option<Dialog> {
        match news {
            News::Kinds(filters, chosen) if !self.is_all => {
                (self.asks.filters, self.asks.active_filter) = (filters, chosen);
            }
            News::Place(place) if self.asks.initial_dir.is_none() => {
                self.asks.initial_dir = Some(place);
            }
            News::Several => self.asks.multiple = true,
            News::Read(Some(dialog)) => {
                self.learn_all(&dialog.asks);
                return Some(dialog);
            }
            _ => return None,
        }
        self.is_news = true;
        None
    }

    fn learn_all(&mut self, asks: &PickerRequest) {
        let (over, place) = (self.asks.over, self.asks.initial_dir.take());
        self.asks = PickerRequest {
            over,
            initial_dir: asks.initial_dir.clone().or(place),
            multiple: self.asks.multiple,
            ..asks.clone()
        };
        (self.is_enough, self.is_all, self.is_news) = (true, true, true);
    }
}

/// Reads all that only the dialog's program can say: the kinds of file as soon as it has a moment,
/// and everything once it shows.
fn read(window: isize, is_known: bool, kinds: Option<isize>, news: &Sender<News>) {
    let _com = StaGuard::init();
    let began = Instant::now();
    if let Some((filters, chosen)) = kinds.and_then(theirs::filters_in) {
        let _ = news.send(News::Kinds(filters, chosen));
    }
    let window = HWND(window as *mut c_void);
    // SAFETY: Plain queries; a stale HWND is neither.
    while !unsafe { IsWindowVisible(window) }.as_bool() {
        // SAFETY: As above.
        if !unsafe { IsWindow(Some(window)) }.as_bool() {
            return;
        }
        std::thread::sleep(opens_every(began));
    }
    let shown = Instant::now();
    let dialog = loop {
        let dialog = Dialog::read(window);
        let is_full = dialog.as_ref().is_some_and(|dialog| dialog.asks.initial_dir.is_some());
        let within = if dialog.is_none() && is_known { IS_FULL_WITHIN } else { FILLS_WITHIN };
        if is_full || shown.elapsed() >= within {
            break dialog;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let opens_files = dialog.as_ref().is_some_and(|dialog| dialog.asks.mode == PickerMode::OpenFile);
    let _ = news.send(News::Read(dialog));
    // The slowest to ask, and the last to be needed.
    if opens_files && theirs::takes_several(window) {
        let _ = news.send(News::Several);
    }
}

/// Finds where the address of the dialog is, on a thread of its own: that may be a disk that sleeps
/// or a computer far away.
fn find_place(address: String, news: Sender<News>) {
    let _ = std::thread::Builder::new().name("mako-file-dialog-place".into()).spawn(move || {
        let _com = StaGuard::init();
        if let Some(place) = places::folder_of(&address) {
            let _ = news.send(News::Place(place));
        }
    });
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

/// Where the Finder goes as it or the dialog opens (`is_new`), and each time the app is clicked:
/// Windows then brings its dialog forward, which nobody sees.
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

/// Puts the Finder in its place, whenever that may have changed.
struct Placing {
    window: HWND,
    owner: HWND,
    /// Whether the Finder and the dialog were seen, when last looked at.
    before: (bool, bool),
    /// Brings it forward meanwhile, which takes as long as Windows does.
    brings: Option<JoinHandle<()>>,
}

impl Placing {
    fn look(&mut self, picker: &Picker, dialog_shows: bool) {
        let finder = picker.seen();
        let now = (finder.is_some(), dialog_shows);
        let is_new = std::mem::replace(&mut self.before, now) != now;
        let Some(finder) = finder else {
            // It shows where it is by then, which is behind all else when its program is not the one
            // in front: its glass would have the desktop behind it, and the app would be before it.
            if is_new && dialog_shows && let Some(waits) = picker.window() {
                put_after(waits, Some(self.window));
            }
            return;
        };
        // SAFETY: A plain query.
        let front = unsafe { GetForegroundWindow() };
        let place = place_of(finder, front, self.window, self.owner, is_new);
        if place == Place::AsItIs {
            return;
        }
        // At once and whatever comes of the focus, which Windows takes its time to give, or does not:
        // the app would be seen before the Finder until then. Before the dialog shows it may be
        // anywhere: then right over the app itself.
        let after = if dialog_shows { Some(self.window) } else { above(self.owner) };
        if (dialog_shows || !self.owner.is_invalid()) && after != Some(finder) {
            put_after(finder, after);
        }
        if place == Place::Front && self.brings.as_ref().is_none_or(JoinHandle::is_finished) {
            let id = WindowId(finder.0 as u64);
            let brings = std::thread::Builder::new().name("mako-file-dialog-front".into());
            self.brings = brings
                .spawn(move || {
                    bring_window_forward(id);
                })
                .ok();
        }
    }
}

/// Moves `window` among the others, to right under `after`, and leaves the focus where it is.
fn put_after(window: HWND, after: Option<HWND>) {
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    // SAFETY: Only the order of the windows changes; a stale HWND is refused.
    let _ = unsafe { SetWindowPos(window, after, 0, 0, 0, 0, flags) };
}

/// The window that one right over `owner` goes after. `None` for the first of all but those that are
/// always over the others, as the Dock: after one of these it would be one more of them.
fn above(owner: HWND) -> Option<HWND> {
    // SAFETY: Plain queries of windows.
    unsafe {
        let is_always_over =
            |window| GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
        let above = GetWindow(owner, GW_HWNDPREV).ok()?;
        (!is_always_over(above) || is_always_over(owner)).then_some(above)
    }
}

/// The window that the Finder opens over: the one that asks, when it is seen. A dialog that is still
/// being made has no place yet, so it is over what the user has in front, if that is of the same app.
fn over_of(window: HWND, owner: HWND) -> HWND {
    // SAFETY: Plain queries of windows.
    unsafe {
        if IsWindowVisible(owner).as_bool() {
            return owner;
        }
        let front = GetForegroundWindow();
        let is_same = !front.is_invalid() && window_pid(front) == window_pid(window);
        if is_same { front } else { HWND::default() }
    }
}

/// Tells the Finder what the dialog asks as that comes to be known, and waits for what is chosen.
fn ask_the_finder(window: HWND, picker: &Picker, since: Instant, seen: &mut Seen) -> Outcome {
    // SAFETY: Plain queries of a window.
    let owner = unsafe { GetWindow(window, GW_OWNER) }.unwrap_or_default();
    let mut known = Known::default();
    known.asks.over = rect_of(over_of(window, owner));
    let mut placing = Placing { window, owner, before: (false, false), brings: None };
    let (tells, hears) = channel();
    let (mut reads, mut opens) = (false, true);
    let (mut dialog, mut chosen): (Option<Dialog>, Option<PickerResult>) = (None, None);
    let (mut hung_since, mut waits_since): (Option<Instant>, Option<Instant>) = (None, None);
    let (mut told_since, mut was_heard, mut asked) = (None, false, Instant::now());
    loop {
        let heard = if opens {
            hears.recv_timeout(opens_every(since)).ok()
        } else {
            picker.wait(LOOKS_EVERY);
            None
        };
        // SAFETY: Plain queries; a stale HWND is neither.
        let (is_there, shows) =
            unsafe { (IsWindow(Some(window)).as_bool(), IsWindowVisible(window).as_bool()) };
        if !is_there {
            return Outcome::Gone;
        }
        for news in heard.into_iter().chain(hears.try_iter()) {
            if matches!(news, News::Read(None)) {
                return Outcome::Left("it does not ask as its dialogs do");
            }
            dialog = known.hear(news).or(dialog);
        }
        seen.in_sight.look(window);
        keep_clear(window);
        if dialog.is_none() {
            let glance = Glance::of(window);
            if let Some(address) = glance.as_ref().and_then(|glance| known.see(glance)) {
                find_place(address, tells.clone());
            }
            // One of before Vista says what it asks only as it shows.
            if !reads && (glance.is_some() || shows) {
                let (raw, news) = (window.0 as isize, tells.clone());
                let (is_known, kinds) = (glance.is_some(), glance.and_then(|glance| glance.kinds));
                let reader = std::thread::Builder::new().name("mako-file-dialog-read".into());
                reads = reader.spawn(move || read(raw, is_known, kinds, &news)).is_ok();
            }
        }
        if chosen.is_none() {
            if known.is_news {
                let told_since = *told_since.get_or_insert_with(Instant::now);
                if picker.tell(&known.asks, known.is_all) {
                    (known.is_news, was_heard) = (false, true);
                    if known.is_all {
                        seen.told_all.get_or_insert_with(|| since.elapsed());
                    }
                } else if !was_heard && picker.was_ready() && told_since.elapsed() >= HEARS_WITHIN {
                    return Outcome::Left("the Finder that stood ready does not hear");
                }
            }
            let finder = picker.seen();
            placing.look(picker, shows);
            if seen.finder.is_none() && finder.is_some() {
                seen.finder = Some(since.elapsed());
            }
            // It answers before its window goes, and what is left of it may take seconds to end: the
            // app does not wait for that.
            if picker.is_gone() {
                chosen = picker.answer();
                if chosen.is_none() && !picker.is_there() {
                    return Outcome::Left("the Finder did not answer");
                }
            }
            if !opens && finder.is_some() && asked.elapsed() >= ASKS_EVERY {
                asked = Instant::now();
                hung_since = if picker.answers() { None } else { hung_since.or(Some(asked)) };
            }
            if hung_since.is_some_and(|since| since.elapsed() >= HANGS_FOR) {
                return Outcome::Left("the Finder hangs");
            }
        }
        if shows {
            seen.dialog.get_or_insert_with(|| since.elapsed());
        }
        (chosen, dialog) = match (chosen, dialog) {
            (Some(chosen), Some(dialog)) => return Outcome::Answered(chosen, Box::new(dialog)),
            waiting => waiting,
        };
        let still_opens = dialog.is_none() || (seen.finder.is_none() && chosen.is_none());
        if opens && !still_opens {
            opens = false;
            picker.hurry(false);
            hurry(THREAD_PRIORITY_NORMAL);
            ready::get_another();
        }
        // While the user is in the Finder the dialog may take its time, as with a disk that sleeps.
        // Once they chose, the app waits for it.
        if chosen.is_some() {
            waits_since = waits_since.or_else(|| Some(Instant::now()));
        }
        let is_waited_for = seen.finder.is_none() || chosen.is_some();
        if opens && is_waited_for && waits_since.unwrap_or(since).elapsed() >= OPENS_WITHIN {
            return Outcome::Left("it took too long to open");
        }
    }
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
