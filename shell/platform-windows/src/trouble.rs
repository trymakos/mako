//! What went wrong with Sonari, written down as it happens: a break of its own, an end of the
//! engine's, a window that lost its glass. With what this PC is, it makes the report that the settings
//! copy, for whoever wants to send it to who can help.
//!
//! Nothing there says what the person does: no address, no title, no name of theirs or of a folder.
//! What a break says of itself may have one of them in it, so only where in the program it was is kept.
//!
//! A break is written by a program that is no longer sound, so nothing is asked of its memory: the file
//! is open from the start, and a line is made in place.

use std::cell::Cell;
use std::ffi::c_void;
use std::fmt::{self, Write as _};
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HMODULE};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIDevice, IDXGIFactory1};
use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, HMONITOR, MONITORINFO, MONITORINFOEXW};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE};
use windows::Win32::System::LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::SystemInformation::{GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::{Interface, PCWSTR, w};

use shell_ports::PortError;

use crate::probe_dwm_visual::{current_windows_build_key, dwm_visual_capture_supported};
use crate::windows_ten::told_of_the_glass;

/// Where it is kept, beside Sonari's settings.
const FILE: &str = "sonari-problems.txt";
/// Past this it starts again, with the one before kept beside it.
const MOST_BYTES: u64 = 64 * 1024;
/// How many of its lines go into the report, the newest.
const MOST_LINES: usize = 80;
/// How long a line gets.
const LONGEST: usize = 240;

/// What a line begins with, after its time.
const STARTED: &str = "start";
const BROKE: &str = "broke";
const ASKED: &str = "asked";

static LOG: OnceLock<File> = OnceLock::new();

/// A line, made where it is.
struct Line {
    bytes: [u8; LONGEST],
    len: usize,
}

impl fmt::Write for Line {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        // The last one is for the line break. What does not fit is left out.
        let room = LONGEST - 1 - self.len;
        let part = &text.as_bytes()[..text.len().min(room)];
        self.bytes[self.len..self.len + part.len()].copy_from_slice(part);
        self.len += part.len();
        Ok(())
    }
}

/// Writes a line, at once. Nothing before [`begin`].
fn write(what: fmt::Arguments<'_>) {
    let Some(mut file) = LOG.get() else {
        return;
    };
    let mut line = Line { bytes: [0; LONGEST], len: 0 };
    let _ = write!(line, "{} {what}", Stamp::now());
    line.bytes[line.len] = b'\n';
    let _ = file.write_all(&line.bytes[..=line.len]);
}

/// Which of the engine's processes ended, why and with what number.
type End = (i32, i32, i32);

/// A process of the engine's ended: which, why and with what number, as WebView2 has them. Every page
/// tells of the same end, which is written once.
pub(crate) fn engine_ended(kind: i32, why: i32, number: i32) {
    const KINDS: [&str; 9] = ["engine", "page", "page, not answering", "frame", "helper", "sandbox", "graphics", "plugin", "broker"];
    const REASONS: [&str; 7] = ["unexpected", "not answering", "ended from outside", "crashed", "did not start", "out of memory", "profile deleted"];
    thread_local! {
        static LAST: Cell<Option<(End, Instant)>> = const { Cell::new(None) };
    }
    let end: End = (kind, why, number);
    let told = LAST.replace(Some((end, Instant::now())));
    if told.is_some_and(|(last, at)| last == end && at.elapsed() < Duration::from_millis(500)) {
        return;
    }
    let of = |list: &[&'static str], n: i32| usize::try_from(n).ok().and_then(|n| list.get(n).copied()).unwrap_or("other");
    write(format_args!("engine's process: {}, {}, {number:x}", of(&KINDS, kind), of(&REASONS, why)));
}

/// The pages go on without the graphics card: the engine ended twice in a row.
pub(crate) fn left_the_card() {
    write(format_args!("the engine goes without the graphics card"));
}

/// A page, or the engine, was left as it was: it broke each time it came back.
pub(crate) fn left_alone(engine: bool) {
    write(format_args!("{} broke again and again: not loaded again", if engine { "the engine" } else { "a page" }));
}

/// A window could not be shown any more, and was made again without its glass.
pub(crate) fn window_made_again() {
    write(format_args!("a window was made again, without glass"));
}

/// None could be made in its place.
pub(crate) fn window_lost() {
    write(format_args!("{BROKE} a window was lost: none could be made in its place"));
}

/// Sonari could not open, for `error`: only what was asked of Windows is kept of it.
pub(crate) fn did_not_open(error: &PortError) {
    let op = if let PortError::OsError { op, .. } = error { op } else { "?" };
    write(format_args!("{BROKE} it did not open: {op}"));
}

/// The day and the time here.
struct Stamp([u16; 6]);

impl Stamp {
    fn now() -> Self {
        // SAFETY: It only reads the clock.
        let t = unsafe { GetLocalTime() };
        Self([t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond])
    }

    fn day(&self) -> String {
        self.to_string().chars().take(10).collect()
    }
}

impl fmt::Display for Stamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [y, mo, d, h, mi, s] = self.0;
        write!(f, "{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
    }
}

fn path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("MakoShell").join(FILE))
}

/// Begins to write down what goes wrong with this Sonari, of `version`. Whether the one before it broke
/// and that is to be told: once a day at most.
pub(crate) fn begin(version: &str) -> bool {
    let Some(path) = path() else {
        return false;
    };
    let before = std::fs::read_to_string(&path).unwrap_or_default();
    if before.len() as u64 > MOST_BYTES {
        let _ = std::fs::rename(&path, path.with_extension("old.txt"));
    }
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let Ok(file) = OpenOptions::new().create(true).append(true).open(&path) else {
        return false;
    };
    if LOG.set(file).is_err() {
        return false;
    }
    write(format_args!("{STARTED} {version}"));
    watch();
    is_to_be_told(&before, &Stamp::now().day())
}

/// The person was told that Sonari broke.
pub(crate) fn asked() {
    write(format_args!("{ASKED}"));
}

/// Sonari ends as it should.
pub(crate) fn end() {
    write(format_args!("end, {}", FRAMES.get()));
}

/// Whether what `log` has of the last Sonari is a break, not told yet on `day`.
fn is_to_be_told(log: &str, day: &str) -> bool {
    let lines = || log.lines().rev().filter_map(|line| Some((line.get(..10)?, line.get(20..)?)));
    let broke = lines().take_while(|(_, what)| !what.starts_with(STARTED)).any(|(_, what)| what.starts_with(BROKE));
    broke && !lines().any(|(on, what)| on == day && what == ASKED)
}

/// Has the breaks of this program write where they were before it ends.
fn watch() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |about| {
        let (file, line) = about.location().map_or(("", 0), |at| (at.file(), at.line()));
        write(format_args!("{BROKE} panic {}:{line}", within(file)));
        before(about);
    }));
    // SAFETY: The function lives as long as the program, and lets Windows go on with the break.
    unsafe { SetUnhandledExceptionFilter(on_exception) };
}

/// A source file by its name and its folder's: the rest is of the PC it was built on.
fn within(file: &str) -> &str {
    let cut = file.rmatch_indices(['/', '\\']).nth(1).map_or(0, |(at, _)| at + 1);
    &file[cut..]
}

/// What Windows says of a break: the beginning of its `EXCEPTION_RECORD`.
#[repr(C)]
struct Record {
    code: u32,
    flags: u32,
    inner: *const Record,
    address: *const c_void,
}

#[repr(C)]
struct Pointers {
    record: *const Record,
    context: *const c_void,
}

windows::core::link!("kernel32.dll" "system" fn SetUnhandledExceptionFilter(filter: unsafe extern "system" fn(*const Pointers) -> i32) -> *const c_void);

/// Windows goes on looking for who answers for the break, and writes it down on its own.
const GO_ON: i32 = 0;

unsafe extern "system" fn on_exception(about: *const Pointers) -> i32 {
    // SAFETY: Windows gives both, for as long as this runs.
    let Some(record) = (unsafe { about.as_ref().and_then(|about| about.record.as_ref()) }) else {
        return GO_ON;
    };
    let (mut name, mut base) = ([0u16; 260], HMODULE::default());
    let of_it = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    // SAFETY: Asks whose code an address is of; it is not read.
    let found = unsafe { GetModuleHandleExW(of_it, PCWSTR(record.address.cast()), &mut base) }.is_ok();
    // SAFETY: A module of this program, and room for its name.
    let len = if found { unsafe { GetModuleFileNameW(Some(base), &mut name) as usize }.min(name.len()) } else { 0 };
    let from = name[..len].iter().rposition(|&c| c == u16::from(b'\\')).map_or(0, |at| at + 1);
    let offset = (record.address as usize).wrapping_sub(base.0 as usize);
    write(format_args!("{BROKE} {:08x} in {}+{offset:x}", record.code, Plain(&name[from..len])));
    GO_ON
}

/// The name of a file, for a line that is made in place.
struct Plain<'a>(&'a [u16]);

impl fmt::Display for Plain<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|&c| f.write_char(u8::try_from(c).ok().filter(u8::is_ascii_graphic).map_or('_', char::from)))
    }
}

/// How what moves came out in this Sonari: how many frames, how many of them late, and the worst.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Frames {
    all: u32,
    late: u32,
    worst: u32,
    /// The longest a window took to be drawn.
    drawn: u32,
}

/// A frame that comes after so long is seen to be late, on any screen.
const LATE_MS: u32 = 50;

thread_local! {
    static FRAMES: Cell<Frames> = const { Cell::new(Frames { all: 0, late: 0, worst: 0, drawn: 0 }) };
}

impl Frames {
    fn after(self, gap: Duration) -> Self {
        let ms = u32::try_from(gap.as_millis()).unwrap_or(u32::MAX);
        Self { all: self.all.saturating_add(1), late: self.late.saturating_add(u32::from(ms >= LATE_MS)), worst: self.worst.max(ms), ..self }
    }
}

impl fmt::Display for Frames {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} frames, {} late, the worst after {} ms, a window drawn in {} ms at most", self.all, self.late, self.worst, self.drawn)
    }
}

/// A frame of something that moves came `gap` after the one before.
pub(crate) fn moved(gap: Duration) {
    FRAMES.set(FRAMES.get().after(gap));
}

/// A window was drawn, in `took`.
pub(crate) fn drew(took: Duration) {
    let frames = FRAMES.get();
    FRAMES.set(Frames { drawn: frames.drawn.max(u32::try_from(took.as_millis()).unwrap_or(u32::MAX)), ..frames });
}

/// What the report needs of the thread with the windows.
pub(crate) struct Facts {
    version: String,
    engine: String,
    /// Whether the pages may use the graphics card.
    card: bool,
    frames: Frames,
}

impl Facts {
    pub(crate) fn new(version: &str, engine: &str, card: bool) -> Self {
        Self { version: version.to_string(), engine: engine.to_string(), card, frames: FRAMES.get() }
    }
}

/// The report. It asks a few things of Windows, which takes a moment: not for a thread that draws.
pub(crate) fn report(facts: &Facts) -> String {
    let mut out = String::new();
    let (glass, why) = dwm_visual_capture_supported();
    let _ = writeln!(out, "Sonari {}", facts.version);
    let _ = writeln!(out, "windows: {}", current_windows_build_key());
    let _ = writeln!(out, "engine: {}, graphics card {}", facts.engine, if facts.card { "used" } else { "not used" });
    let _ = writeln!(out, "processor: {}", processor());
    let _ = writeln!(out, "memory: {}", memory());
    let mut cards = cards();
    // Windows may have the same one more than once.
    cards.dedup();
    for card in cards {
        let _ = writeln!(out, "graphics: {card}");
    }
    for screen in screens() {
        let _ = writeln!(out, "screen: {screen}");
    }
    let _ = writeln!(out, "real glass: {} ({why})", if glass { "yes" } else { "no" });
    let _ = writeln!(out, "now: {}", facts.frames);
    let _ = writeln!(out, "from other programs, inside Sonari: {}", or_none(&others()));
    let _ = writeln!(out, "\n-- what went wrong --\n{}", or_none(&newest(&path().and_then(|path| std::fs::read_to_string(path).ok()).unwrap_or_default())));
    let _ = writeln!(out, "\n-- what Windows wrote down, 14 days --\n{}", or_none(&windows_kept()));
    let _ = writeln!(out, "\n-- the glass --\n{}", or_none(&told_of_the_glass().join("\n")));
    out
}

fn or_none(text: &str) -> &str {
    if text.trim().is_empty() { "nothing" } else { text.trim_end() }
}

/// The last lines of `log`.
fn newest(log: &str) -> String {
    let lines: Vec<&str> = log.lines().collect();
    lines[lines.len().saturating_sub(MOST_LINES)..].join("\n")
}

fn processor() -> String {
    let mut name = [0u16; 128];
    let mut bytes = size_of_val(&name) as u32;
    // SAFETY: Reads a text everyone may, into a buffer of the size said.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"),
            w!("ProcessorNameString"),
            RRF_RT_REG_SZ,
            None,
            Some(name.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    let name = if read.is_ok() { text_of(&name) } else { String::new() };
    let threads = std::thread::available_parallelism().map_or(0, usize::from);
    format!("{} ({threads} threads)", name.trim())
}

fn memory() -> String {
    let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: Reads the state of the memory, into a structure that says its size.
    let _ = unsafe { GlobalMemoryStatusEx(&mut memory) };
    let gb = |bytes: u64| bytes as f64 / f64::from(1u32 << 30);
    format!("{:.1} GB, {:.1} GB free", gb(memory.ullTotalPhys), gb(memory.ullAvailPhys))
}

/// A text that ends where its first nought is.
fn text_of(wide: &[u16]) -> String {
    String::from_utf16_lossy(&wide[..wide.iter().position(|&c| c == 0).unwrap_or(wide.len())])
}

/// The graphics cards, each with its driver and its own memory.
fn cards() -> Vec<String> {
    // SAFETY: Asks for the list of cards, and only reads it.
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return Vec::new();
    };
    (0..)
        // SAFETY: As above; past the last one it fails.
        .map_while(|n| unsafe { factory.EnumAdapters1(n) }.ok())
        .filter_map(|card| {
            // SAFETY: As above.
            let about = unsafe { card.GetDesc1() }.ok()?;
            // Windows' own, which has no card.
            if about.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                return None;
            }
            // SAFETY: As above.
            let driver = unsafe { card.CheckInterfaceSupport(&IDXGIDevice::IID) }.unwrap_or_default();
            let [a, b, c, d] = [48, 32, 16, 0].map(|by| (driver >> by) & 0xFFFF);
            Some(format!("{}, driver {a}.{b}.{c}.{d}, {} MB of its own", text_of(&about.Description), about.DedicatedVideoMemory >> 20))
        })
        .collect()
}

fn screens() -> Vec<String> {
    crate::dpi::all_monitors_metrics().iter().filter_map(|screen| screen_of(HMONITOR(screen.hmon_raw as *mut c_void), screen.metrics.dpi_scale)).collect()
}

fn screen_of(monitor: HMONITOR, scale: f32) -> Option<String> {
    let mut about = MONITORINFOEXW { monitorInfo: MONITORINFO { cbSize: size_of::<MONITORINFOEXW>() as u32, ..Default::default() }, ..Default::default() };
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    // SAFETY: Reads what a screen is, into structures that say their sizes.
    unsafe {
        GetMonitorInfoW(monitor, (&raw mut about).cast()).ok().ok()?;
        EnumDisplaySettingsW(PCWSTR(about.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode).ok().ok()?;
    }
    Some(format!("{}x{} at {} Hz, {:.0}%", mode.dmPelsWidth, mode.dmPelsHeight, mode.dmDisplayFrequency, scale * 100.0))
}

/// The files with code inside this program that are neither Windows' nor Sonari's nor the engine's:
/// what other programs put there, by name alone.
fn others() -> String {
    // SAFETY: Asks for the list of this program's own modules.
    let Ok(list) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, 0) }) else {
        return String::new();
    };
    let mut module = MODULEENTRY32W { dwSize: size_of::<MODULEENTRY32W>() as u32, ..Default::default() };
    let windows = std::env::var("SystemRoot").unwrap_or_default();
    let own = std::env::current_exe().unwrap_or_default();
    let mut names = Vec::new();
    // SAFETY: Goes through that list, into a structure that says its size.
    let mut more = unsafe { Module32FirstW(list, &mut module) }.is_ok();
    while more {
        let path = PathBuf::from(text_of(&module.szExePath));
        if is_of_another(&path, Path::new(&windows), &own) {
            names.extend(path.file_name().map(|name| name.to_string_lossy().into_owned()));
        }
        // SAFETY: As above.
        more = unsafe { Module32NextW(list, &mut module) }.is_ok();
    }
    // SAFETY: Opened above.
    let _ = unsafe { CloseHandle(list) };
    names.sort();
    names.dedup();
    names.join(", ")
}

fn is_of_another(path: &Path, windows: &Path, own: &Path) -> bool {
    let of = |path: &Path| path.to_string_lossy().to_lowercase();
    let file = of(path);
    let engine = file.contains(r"\edgewebview\") || file.contains(r"\edgecore\");
    file != of(own) && !engine && !file.starts_with(&format!("{}\\", of(windows)))
}

/// The breaks and the freezes of Sonari and of the engine that Windows wrote down by itself.
fn windows_kept() -> String {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const ASKS: &str = "/q:*[System[(EventID=1000 or EventID=1002) and TimeCreated[timediff(@SystemTime) <= 1209600000]]]";
    let said = std::process::Command::new("wevtutil.exe")
        .args(["qe", "Application", ASKS, "/f:xml", "/c:400", "/rd:true"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    said.map(|said| read_events(&String::from_utf8_lossy(&said.stdout))).unwrap_or_default()
}

/// The programs whose breaks count.
const PROGRAMS: [&str; 2] = ["sonari", "msedgewebview2"];

/// A line for each of the events of `xml` that is about Sonari, the newest first.
fn read_events(xml: &str) -> String {
    /// How many of them.
    const MOST: usize = 30;
    let lines = xml.split("<Event ").filter_map(|event| {
        let time = event.split_once("SystemTime=")?.1.get(1..20)?;
        let data: Vec<&str> = event.split("<Data").skip(1).filter_map(|part| part.split_once('>')?.1.split_once("</Data>").map(|cut| cut.0)).collect();
        let (&program, &version) = (data.first()?, data.get(1)?);
        let name = program.to_lowercase();
        if !PROGRAMS.iter().any(|known| name.contains(known)) || program.contains(['\\', '/']) {
            return None;
        }
        // One that froze says nothing of where.
        let place = if event.contains(">1000</EventID>") { [3, 6, 7].map(|n| data.get(n).copied().unwrap_or("?")).join(" ") } else { "froze".into() };
        Some(format!("{time} UTC {program} {version} {place}"))
    });
    lines.take(MOST).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_break_is_told_once_a_day_and_only_of_the_last_sonari() {
        let day = "2026-12-27";
        let log = |lines: &[&str]| lines.iter().map(|line| format!("2026-12-27 10:00:00 {line}\n")).collect::<String>();
        assert!(!is_to_be_told("", day) && !is_to_be_told("rubbish\n\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\n", day));
        assert!(is_to_be_told(&log(&["start 1.0.7", "broke c0000005 in a.dll+1"]), day));
        assert!(!is_to_be_told(&log(&["start 1.0.7", "end, 0 frames"]), day));
        assert!(!is_to_be_told(&log(&["start 1.0.7"]), day), "turned off with the PC, as far as anyone knows");
        assert!(!is_to_be_told(&log(&["start 1.0.7", "broke panic a.rs:1", "start 1.0.7", "end, 0 frames"]), day), "an older one");
        let told = log(&["start 1.0.7", "broke panic a.rs:1", "start 1.0.7", "asked", "broke panic a.rs:1"]);
        assert!(!is_to_be_told(&told, day) && is_to_be_told(&told, "2026-12-28"));
    }

    #[test]
    fn a_source_file_is_known_by_its_last_two_names() {
        assert_eq!(within(r"C:\Users\someone\src\sonari\mod.rs"), r"sonari\mod.rs");
        assert_eq!(within("shell/platform-windows/src/gpu.rs"), "src/gpu.rs");
        assert_eq!((within("main.rs"), within("")), ("main.rs", ""));
    }

    #[test]
    fn a_line_too_long_is_cut_and_still_ends() {
        let mut line = Line { bytes: [0; LONGEST], len: 0 };
        let _ = write!(line, "{}", "x".repeat(LONGEST * 2));
        assert_eq!(line.len, LONGEST - 1, "with room for its end");
    }

    #[test]
    fn only_what_is_of_another_program_is_named() {
        let (windows, own) = (Path::new(r"C:\Windows"), Path::new(r"C:\Users\a\Programs\Sonari\mako-sonari.exe"));
        let of = |path: &str| is_of_another(Path::new(path), windows, own);
        assert!(!of(r"c:\windows\System32\d3d11.dll") && !of(r"C:\Users\A\Programs\Sonari\mako-sonari.exe"));
        assert!(!of(r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application\159.0\EBWebView\x64\EmbeddedBrowserWebView.dll"));
        assert!(of(r"C:\Program Files\Some Dock\hook64.dll") && of(r"C:\WindowsApps\x.dll"));
    }

    #[test]
    fn what_windows_wrote_of_sonari_is_read_with_no_path_and_nothing_of_the_others() {
        let event = |id: u32, data: &[&str]| {
            let data: String = data.iter().map(|text| format!("<Data Name='X'>{text}</Data>")).collect();
            format!("<Event xmlns='x'><System><EventID>{id}</EventID><TimeCreated SystemTime='2026-12-24T14:22:01.123Z'/></System><EventData>{data}</EventData></Event>")
        };
        let whole = [
            "mako-sonari.exe", "1.0.1.0", "aa", "EmbeddedBrowserWebView.dll", "159.0.1.2", "bb", "c0000005", "5e64fb", "0x1", "0x2", r"C:\Users\someone\mako-sonari.exe",
        ];
        let xml = [event(1000, &whole), event(1002, &["mako-sonari.exe", "1.0.7.0", "0x1", r"C:\Users\someone"]), event(1000, &["game.exe", "1", "a", "b", "c", "d", "e", "f"])].concat();
        assert_eq!(
            read_events(&xml),
            "2026-12-24T14:22:01 UTC mako-sonari.exe 1.0.1.0 EmbeddedBrowserWebView.dll c0000005 5e64fb\n2026-12-24T14:22:01 UTC mako-sonari.exe 1.0.7.0 froze"
        );
        assert_eq!((read_events(""), read_events("<Event ><Data>x</Data>")), (String::new(), String::new()));
    }

    #[test]
    fn frames_are_counted_with_the_late_ones() {
        let ms = Duration::from_millis;
        let frames = [ms(8), ms(8), ms(70), ms(16)].into_iter().fold(Frames::default(), Frames::after);
        assert_eq!(frames, Frames { all: 4, late: 1, worst: 70, drawn: 0 });
    }

    /// `cargo test -p platform-windows the_report_of_this_pc -- --ignored --nocapture`
    #[test]
    #[ignore = "reads this PC, to look at"]
    fn the_report_of_this_pc() {
        println!("{}", report(&Facts::new("0.0.0", "none", true)));
    }
}
