//! The printers of this PC, and what each of them can do, as Windows has it. One on the network may
//! take seconds to answer, or never do, so all of it is asked on threads of their own.

use std::ffi::c_void;
use std::sync::Arc;

use shell_core::sonari::printing::{Choices, Paper, Sides};
use windows::Win32::Graphics::Gdi::{DEVMODEW, DM_COLOR, DM_DUPLEX, DM_ORIENTATION, DM_PAPERLENGTH, DM_PAPERSIZE, DM_PAPERWIDTH};
use windows::Win32::Storage::Xps::{DC_COLORDEVICE, DC_DUPLEX, DC_PAPERNAMES, DC_PAPERS, DC_PAPERSIZE, DeviceCapabilitiesW, PRINTER_DEVICE_CAPABILITIES};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR};

use super::dialogs::Reply;
use super::print_choice::Job;
use crate::app_window::AppWakeHandle;

/// Winspool's own numbers.
const LOCAL: u32 = 0x2;
const CONNECTIONS: u32 = 0x4;
const WORKS_OFFLINE: u32 = 0x400;
const PAUSED: u32 = 0x1;
const NOT_THERE: u32 = 0x80 | 0x1000;
/// An error, a jam, no paper, its door open, no ink, or somebody has to go and see.
const STUCK: u32 = 0x2 | 0x8 | 0x10 | 0x40 | 0x0004_0000 | 0x0010_0000 | 0x0040_0000;
const OUT_BUFFER: u32 = 2;
/// A paper's name is so long at most, and there are so many papers.
const NAME: usize = 64;
const MOST_PAPERS: usize = 200;
const LANDSCAPE: i16 = 2;
const IN_COLOUR: i16 = 2;
const BY_LONG_EDGE: i16 = 2;
const BY_SHORT_EDGE: i16 = 3;

#[repr(C)]
struct Listed {
    name: PWSTR,
    server: PWSTR,
    attributes: u32,
}

#[repr(C)]
struct Told {
    server: PWSTR,
    name: PWSTR,
    share: PWSTR,
    port: PWSTR,
    driver: PWSTR,
    comment: PWSTR,
    place: PWSTR,
    mode: *mut DEVMODEW,
    separator: PWSTR,
    processor: PWSTR,
    datatype: PWSTR,
    parameters: PWSTR,
    security: *mut c_void,
    attributes: u32,
    priority: u32,
    usual_priority: u32,
    from: u32,
    until: u32,
    status: u32,
    jobs: u32,
    speed: u32,
}

windows::core::link!("winspool.drv" "system" fn EnumPrintersW(flags: u32, name: PCWSTR, level: u32, out: *mut u8, size: u32, needed: *mut u32, count: *mut u32) -> BOOL);
windows::core::link!("winspool.drv" "system" fn GetDefaultPrinterW(name: PWSTR, size: *mut u32) -> BOOL);
windows::core::link!("winspool.drv" "system" fn OpenPrinterW(name: PCWSTR, printer: *mut *mut c_void, defaults: *const c_void) -> BOOL);
windows::core::link!("winspool.drv" "system" fn GetPrinterW(printer: *mut c_void, level: u32, out: *mut u8, size: u32, needed: *mut u32) -> BOOL);
windows::core::link!("winspool.drv" "system" fn DocumentPropertiesW(owner: *mut c_void, printer: *mut c_void, name: PCWSTR, out: *mut DEVMODEW, given: *const DEVMODEW, mode: u32) -> i32);
windows::core::link!("winspool.drv" "system" fn ClosePrinter(printer: *mut c_void) -> BOOL);

/// Whether what is sent to a printer comes out of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum State {
    #[default]
    Ready,
    Offline,
    Paused,
    /// Somebody has to go and see.
    Stuck,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Printer {
    pub name: String,
    /// Windows knows already that it is not there.
    pub offline: bool,
}

/// What one of them can do, and how it comes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Able {
    pub colour: bool,
    pub both_sides: bool,
    /// Each with the name its driver gives it.
    pub papers: Vec<(Paper, String)>,
    /// What the user chose for it in Windows.
    pub usual: Choices,
    pub state: State,
    /// It is a file that it makes, and it asks where: that is done by the sheet itself.
    pub makes_files: bool,
}

/// What came of what was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sent {
    Done,
    /// The printer was not there.
    Unavailable,
    Failed,
}

/// Who knows of printers: Windows, or a trial's own.
pub(super) trait Spooler: Send + Sync {
    /// All of them, by name, and the one that is used where none is chosen.
    fn list(&self) -> (Vec<Printer>, Option<String>);
    /// None when it is not there any more.
    fn able(&self, name: &str) -> Option<Able>;
    /// Takes what is printed itself, and says what came of it. None leaves it to the engine, which is
    /// what reaches a real printer.
    fn takes(&self, _job: &Job) -> Option<Sent> {
        None
    }
    /// Where a PDF goes, without the user being asked. None asks.
    fn place(&self) -> Option<String> {
        None
    }
}

/// What the threads hand over.
pub(super) type Listing = Reply<(Vec<Printer>, Option<String>)>;
pub(super) type Asked = Reply<(String, Option<Able>)>;

pub(super) fn ask_list(spooler: &Arc<dyn Spooler>, reply: &Listing, wake: AppWakeHandle) {
    let (spooler, reply) = (spooler.clone(), reply.clone());
    let _ = std::thread::Builder::new().name("sonari-printers".into()).spawn(move || {
        reply.set(spooler.list());
        wake.wake();
    });
}

pub(super) fn ask_able(spooler: &Arc<dyn Spooler>, name: &str, reply: &Asked, wake: AppWakeHandle) {
    let (spooler, reply, name) = (spooler.clone(), reply.clone(), name.to_string());
    let _ = std::thread::Builder::new().name("sonari-printer".into()).spawn(move || {
        // Some drivers want it.
        let _ole = crate::ole_drag::OleInitGuard::init();
        let able = spooler.able(&name);
        reply.set((name, able));
        wake.wake();
    });
}

/// Windows' own.
pub(super) struct Winspool;

/// Room for what winspool writes, where its structures may lie.
fn room(bytes: u32) -> Vec<u64> {
    vec![0u64; (bytes as usize).div_ceil(8)]
}

fn words(text: PWSTR) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: Winspool ends its texts with a zero, in the room they came in.
    unsafe { text.to_string() }.unwrap_or_default()
}

/// A printer that is open for as long as this is.
struct Open(*mut c_void);

impl Open {
    fn new(name: &HSTRING) -> Option<Self> {
        let mut printer = std::ptr::null_mut();
        // SAFETY: The name and the handle's place live through the call.
        unsafe { OpenPrinterW(PCWSTR(name.as_ptr()), &mut printer, std::ptr::null()) }.as_bool().then_some(Self(printer))
    }

    /// Its port, its attributes and its status.
    fn told(&self) -> Option<(String, u32, u32)> {
        let mut needed = 0;
        // SAFETY: Asks how much room it takes, then has it written there.
        unsafe {
            let _ = GetPrinterW(self.0, 2, std::ptr::null_mut(), 0, &mut needed);
            if (needed as usize) < size_of::<Told>() {
                return None;
            }
            let mut out = room(needed);
            if !GetPrinterW(self.0, 2, out.as_mut_ptr().cast(), needed, &mut needed).as_bool() {
                return None;
            }
            let told = &*out.as_ptr().cast::<Told>();
            Some((words(told.port), told.attributes, told.status))
        }
    }

    /// How it prints where nothing else is said, as the user has it in Windows.
    fn mode(&self, name: &HSTRING) -> Option<DEVMODEW> {
        // SAFETY: Asks for the size first; a driver's own part follows the structure, in the same room.
        unsafe {
            let name = PCWSTR(name.as_ptr());
            let size = DocumentPropertiesW(std::ptr::null_mut(), self.0, name, std::ptr::null_mut(), std::ptr::null(), 0);
            if size < 0 {
                return None;
            }
            let mut out = room((size as u32).max(size_of::<DEVMODEW>() as u32));
            let done = DocumentPropertiesW(std::ptr::null_mut(), self.0, name, out.as_mut_ptr().cast(), std::ptr::null(), OUT_BUFFER);
            (done >= 0).then(|| out.as_ptr().cast::<DEVMODEW>().read())
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: It was opened in `new`, and is closed once.
        let _ = unsafe { ClosePrinter(self.0) };
    }
}

impl Spooler for Winspool {
    fn list(&self) -> (Vec<Printer>, Option<String>) {
        let mut out = Vec::new();
        let (mut needed, mut count) = (0, 0);
        // SAFETY: The first call says how much room the second needs; what it writes there is read
        // while that room is.
        unsafe {
            let _ = EnumPrintersW(LOCAL | CONNECTIONS, PCWSTR::null(), 4, std::ptr::null_mut(), 0, &mut needed, &mut count);
            let mut held = room(needed);
            if needed > 0 && EnumPrintersW(LOCAL | CONNECTIONS, PCWSTR::null(), 4, held.as_mut_ptr().cast(), needed, &mut needed, &mut count).as_bool() {
                for printer in std::slice::from_raw_parts(held.as_ptr().cast::<Listed>(), count as usize) {
                    out.push(Printer { name: words(printer.name), offline: printer.attributes & WORKS_OFFLINE != 0 });
                }
            }
        }
        out.retain(|printer| !printer.name.is_empty());
        out.sort_by_key(|printer| printer.name.to_lowercase());
        let mut name = [0u16; 512];
        let mut size = name.len() as u32;
        // SAFETY: The name is written within the size given, its zero counted.
        let has = unsafe { GetDefaultPrinterW(PWSTR(name.as_mut_ptr()), &mut size) }.as_bool();
        let usual = has.then(|| String::from_utf16_lossy(&name[..(size as usize).clamp(1, name.len()) - 1]));
        (out, usual)
    }

    fn able(&self, name: &str) -> Option<Able> {
        let wide = HSTRING::from(name);
        let open = Open::new(&wide)?;
        let (port, attributes, status) = open.told()?;
        let mode = open.mode(&wide);
        let port_name = HSTRING::from(port.as_str());
        let ask = |what: PRINTER_DEVICE_CAPABILITIES, out: Option<PWSTR>| {
            // SAFETY: The names live through the call, and `out` has the room this asks to be filled.
            unsafe { DeviceCapabilitiesW(PCWSTR(wide.as_ptr()), PCWSTR(port_name.as_ptr()), what, out, None) }
        };
        let usual = mode.as_ref().map(usual_of).unwrap_or_default();
        Some(Able {
            colour: ask(DC_COLORDEVICE, None) == 1,
            both_sides: ask(DC_DUPLEX, None) == 1,
            papers: papers(&ask),
            usual,
            state: state_of(attributes, status),
            makes_files: makes_files(&port),
        })
    }
}

/// Whether Windows asks for a file when something is sent there.
fn makes_files(port: &str) -> bool {
    port.split(',').any(|port| matches!(port.trim().to_ascii_uppercase().trim_end_matches(':'), "PORTPROMPT" | "FILE"))
}

fn state_of(attributes: u32, status: u32) -> State {
    if attributes & WORKS_OFFLINE != 0 || status & NOT_THERE != 0 {
        State::Offline
    } else if status & STUCK != 0 {
        State::Stuck
    } else if status & PAUSED != 0 {
        State::Paused
    } else {
        State::Ready
    }
}

/// The papers a driver knows, each once, in its order.
fn papers(ask: &dyn Fn(PRINTER_DEVICE_CAPABILITIES, Option<PWSTR>) -> i32) -> Vec<(Paper, String)> {
    let count = ask(DC_PAPERS, None).min(ask(DC_PAPERSIZE, None)).min(ask(DC_PAPERNAMES, None));
    let Some(count) = usize::try_from(count).ok().filter(|count| *count > 0) else {
        return Vec::new();
    };
    // A driver may have one more the next time it is asked.
    let spare = count + 16;
    let mut sizes = vec![[0i32; 2]; spare];
    let mut names = vec![0u16; spare * NAME];
    let sized = ask(DC_PAPERSIZE, Some(PWSTR(sizes.as_mut_ptr().cast())));
    let named = ask(DC_PAPERNAMES, Some(PWSTR(names.as_mut_ptr())));
    let count = usize::try_from(sized.min(named)).unwrap_or(0).min(spare).min(MOST_PAPERS);
    let mut out: Vec<(Paper, String)> = Vec::with_capacity(count);
    for (size, name) in sizes.iter().zip(names.chunks(NAME)).take(count) {
        let end = name.iter().position(|unit| *unit == 0).unwrap_or(NAME);
        let name = String::from_utf16_lossy(&name[..end]).trim().to_string();
        let side = |at: usize| u16::try_from(size[at]).unwrap_or(0);
        let paper = Paper { width: side(0), height: side(1) };
        if paper.is_usable() && !name.is_empty() && !out.iter().any(|(other, _)| other.is(paper)) {
            out.push((paper, name));
        }
    }
    out
}

/// What of a printer's own way the sheet has a choice for.
pub(super) fn usual_of(mode: &DEVMODEW) -> Choices {
    let has = |field| mode.dmFields.contains(field);
    // SAFETY: The union is a printer's in a printer's mode.
    let paper = unsafe { mode.Anonymous1.Anonymous1 };
    let own = (has(DM_PAPERWIDTH) && has(DM_PAPERLENGTH)).then(|| Paper { width: paper.dmPaperWidth.max(0) as u16, height: paper.dmPaperLength.max(0) as u16 });
    let landscape = has(DM_ORIENTATION) && paper.dmOrientation == LANDSCAPE;
    Choices {
        colour: !has(DM_COLOR) || mode.dmColor.0 == IN_COLOUR,
        // A page on its side is bound as a book by the paper's short edge.
        sides: match (mode.dmDuplex.0, landscape) {
            (BY_LONG_EDGE, false) | (BY_SHORT_EDGE, true) if has(DM_DUPLEX) => Sides::Book,
            (BY_LONG_EDGE, true) | (BY_SHORT_EDGE, false) if has(DM_DUPLEX) => Sides::Notepad,
            _ => Sides::One,
        },
        paper: own.filter(|paper| paper.is_usable()).or_else(|| paper_of(paper.dmPaperSize).filter(|_| has(DM_PAPERSIZE))),
        landscape,
        ..Choices::default()
    }
    .sound()
}

/// The papers Windows has a number for, those an ordinary printer has.
fn paper_of(number: i16) -> Option<Paper> {
    Some(match number {
        1 => Paper::LETTER,
        3 => Paper::TABLOID,
        5 => Paper::LEGAL,
        8 => Paper::a(3),
        9 => Paper::A4,
        11 => Paper::a(5),
        70 => Paper::a(6),
        _ => return None,
    })
}

/// The printers of a trial, from a file, so that nothing it does gets to a real one. Only in a build
/// that is not for anybody's use.
#[cfg(debug_assertions)]
pub(super) mod trial {
    use super::*;
    use std::path::PathBuf;

    /// The folder with the trial's printers, where what is sent to them is written too.
    pub(in super::super) fn folder() -> Option<PathBuf> {
        std::env::var_os("MAKO_SONARI_PRINTS").map(PathBuf::from)
    }

    pub(in super::super) struct Made(pub PathBuf);

    impl Made {
        fn told(&self) -> serde_json::Value {
            std::fs::read_to_string(self.0.join("printers.json")).ok().and_then(|told| serde_json::from_str(&told).ok()).unwrap_or_default()
        }
    }

    impl Spooler for Made {
        fn list(&self) -> (Vec<Printer>, Option<String>) {
            let told = self.told();
            std::thread::sleep(std::time::Duration::from_millis(told["slow"].as_u64().unwrap_or(0)));
            let printers = told["printers"].as_array().into_iter().flatten();
            let list = printers.map(|p| Printer { name: p["name"].as_str().unwrap_or_default().to_string(), offline: p["offline"].as_bool().unwrap_or(false) }).collect();
            (list, told["usual"].as_str().map(str::to_string))
        }

        fn able(&self, name: &str) -> Option<Able> {
            let told = self.told();
            let printer = told["printers"].as_array()?.iter().find(|p| p["name"].as_str() == Some(name))?.clone();
            std::thread::sleep(std::time::Duration::from_millis(printer["slow"].as_u64().unwrap_or(0)));
            let on = |key: &str| printer[key].as_bool().unwrap_or(false);
            let papers = printer["papers"].as_array().into_iter().flatten();
            Some(Able {
                colour: on("colour"),
                both_sides: on("both"),
                papers: papers.filter_map(|p| Some((Paper { width: p[1].as_u64()? as u16, height: p[2].as_u64()? as u16 }, p[0].as_str()?.to_string()))).collect(),
                usual: Choices { paper: Some(Paper::A4), ..Choices::default() },
                state: if on("offline") { State::Offline } else { State::Ready },
                makes_files: on("files"),
            })
        }

        fn takes(&self, job: &Job) -> Option<Sent> {
            let told = self.told();
            let said = told["printers"].as_array().and_then(|list| list.iter().find(|p| p["name"].as_str() == Some(&job.printer))?["sent"].as_str());
            let text = serde_json::to_string(job).unwrap_or_default();
            if !job.printer.is_empty() {
                let _ = std::fs::write(self.0.join("sent.json"), text);
            }
            Some(match said {
                Some("unavailable") => Sent::Unavailable,
                Some("failed") => Sent::Failed,
                _ => Sent::Done,
            })
        }

        fn place(&self) -> Option<String> {
            self.told()["place"].as_str().map(str::to_string)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Gdi::{DEVMODE_COLOR, DEVMODE_DUPLEX};

    #[test]
    fn a_state_is_told_by_what_is_worst() {
        assert_eq!(state_of(0, 0), State::Ready);
        assert_eq!(state_of(WORKS_OFFLINE, 0), State::Offline);
        assert_eq!(state_of(0, 0x80 | 0x8), State::Offline);
        assert_eq!(state_of(0, 0x8), State::Stuck);
        assert_eq!(state_of(0, PAUSED), State::Paused);
        // Busy, or warming up.
        assert_eq!(state_of(0, 0x200), State::Ready);
    }

    #[test]
    fn one_that_makes_files_is_known_by_its_port() {
        assert!(makes_files("PORTPROMPT:"));
        assert!(makes_files("FILE:"));
        assert!(!makes_files("USB001"));
        assert!(!makes_files("192.168.0.9"));
    }

    #[test]
    fn what_the_user_has_in_windows_is_where_the_sheet_starts() {
        let mut mode = DEVMODEW::default();
        assert_eq!(usual_of(&mode), Choices::default());
        mode.dmFields = DM_COLOR | DM_DUPLEX | DM_ORIENTATION | DM_PAPERSIZE;
        mode.dmColor = DEVMODE_COLOR(1);
        mode.dmDuplex = DEVMODE_DUPLEX(3);
        mode.Anonymous1.Anonymous1.dmOrientation = LANDSCAPE;
        mode.Anonymous1.Anonymous1.dmPaperSize = 9;
        let usual = usual_of(&mode);
        assert_eq!((usual.colour, usual.sides, usual.landscape, usual.paper), (false, Sides::Book, true, Some(Paper::A4)));
    }

    #[test]
    fn a_paper_listed_twice_is_there_once() {
        let given = [([2100, 2970], "A4"), ([2100, 2970], "A4 "), ([2159, 2794], "Letter"), ([0, 0], "Own size")];
        let list = papers(&|what, out| {
            if let Some(out) = out {
                for (n, (size, name)) in given.iter().enumerate() {
                    // SAFETY: There is room for more than these, as winspool would fill it.
                    unsafe {
                        if what == DC_PAPERSIZE {
                            out.0.cast::<[i32; 2]>().add(n).write(*size);
                        } else {
                            let at = out.0.add(n * NAME);
                            for (k, unit) in name.encode_utf16().enumerate() {
                                at.add(k).write(unit);
                            }
                        }
                    }
                }
            }
            given.len() as i32
        });
        assert_eq!(list, [(Paper::A4, "A4".to_string()), (Paper::LETTER, "Letter".to_string())]);
    }
}
